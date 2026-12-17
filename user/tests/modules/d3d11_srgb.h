// The SRV selects the color space. Copy and Map always preserve bytes.
namespace srgb {
static bool pixels(ID3D11DeviceContext *c,ID3D11Texture2D *read,ID3D11Texture2D *src,UINT expected) {
    c->CopyResource(read,src);
    D3D11_MAPPED_SUBRESOURCE m={};
    if(c->Map(read,0,D3D11_MAP_READ,0,&m)!=S_OK) return false;
    bool ok=true;
    for(UINT y=0;y<48;y++) {
        auto row=(const UINT*)((const BYTE*)m.pData+y*m.RowPitch);
        for(UINT x=0;x<64;x++) ok &= row[x]==expected;
    }
    c->Unmap(read,0);
    return ok;
}

static void draw(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11DepthStencilView *depth,
                 ID3D11Texture2D *read,ID3D11Texture2D *back,ID3D11RenderTargetView *original,
                 ID3D11BlendState *blend) {
    auto render=[&](ID3D11ShaderResourceView *input) {
        c->PSSetShaderResources(0,1,&input);
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->Draw(6,0);
        input=nullptr;
        c->PSSetShaderResources(0,1,&input);
    };
    struct Family { DXGI_FORMAT storage,plain,encoded; UINT pitch; };
    static const Family families[]={
        {DXGI_FORMAT_R8G8B8A8_TYPELESS,DXGI_FORMAT_R8G8B8A8_UNORM,DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,16},
        {DXGI_FORMAT_B8G8R8A8_TYPELESS,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,16},
        {DXGI_FORMAT_BC1_TYPELESS,DXGI_FORMAT_BC1_UNORM,DXGI_FORMAT_BC1_UNORM_SRGB,8},
        {DXGI_FORMAT_BC2_TYPELESS,DXGI_FORMAT_BC2_UNORM,DXGI_FORMAT_BC2_UNORM_SRGB,16},
        {DXGI_FORMAT_BC3_TYPELESS,DXGI_FORMAT_BC3_UNORM,DXGI_FORMAT_BC3_UNORM_SRGB,16},
    };
    for(auto f:families) {
        UINT flags=0;
        UINT required=D3D11_FORMAT_SUPPORT_TEXTURE2D|D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE;
        check("srgb_support",d->CheckFormatSupport(f.encoded,&flags)==S_OK && (flags&required)==required);
        bool block=f.plain==DXGI_FORMAT_BC1_UNORM || f.plain==DXGI_FORMAT_BC2_UNORM || f.plain==DXGI_FORMAT_BC3_UNORM;
        UINT data[16]={};
        if(block) {
            bc::fill(data,f.plain,0);
            data[f.pitch/4-2]=0x8410;
        } else {
            for(auto &p:data) p=f.plain==DXGI_FORMAT_R8G8B8A8_UNORM?0x80ff4080:0x808040ff;
        }
        ID3D11Texture2D *image=nullptr;
        ID3D11ShaderResourceView *input=nullptr;
        D3D11_TEXTURE2D_DESC t={4,4,1,1,f.storage,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
        D3D11_SUBRESOURCE_DATA init={data,f.pitch};
        if(!check("srgb_storage",d->CreateTexture2D(&t,&init,&image)==S_OK && image)) continue;
        check("srgb_no_default",d->CreateShaderResourceView(image,nullptr,&input)==E_INVALIDARG && !input);
        if(input) {input->Release();input=nullptr;}
        D3D11_SHADER_RESOURCE_VIEW_DESC v={DXGI_FORMAT_R32_FLOAT,D3D11_SRV_DIMENSION_TEXTURE2D};
        v.Texture2D.MipLevels=1;
        check("srgb_family",d->CreateShaderResourceView(image,&v,&input)==E_INVALIDARG && !input);
        if(input) {input->Release();input=nullptr;}
        for(UINT i=0;i<2;++i) {
            v.Format=i?f.encoded:f.plain;
            if(check("srgb_typed",d->CreateShaderResourceView(image,&v,&input)==S_OK && input)) {
                D3D11_SHADER_RESOURCE_VIEW_DESC got={};
                input->GetDesc(&got);
                check("srgb_desc",got.Format==v.Format);
                render(input);
                UINT want=block ? (bc::alpha(f.plain)<<24)|(i?0x3b393b:0x848284)
                                : i?0x80370dff:0x808040ff;
                check(i?"srgb_decode":"srgb_plain",pixels(c,read,back,want));
                input->Release();
                input=nullptr;
            }
        }
        image->Release();
    }

    ID3D11Texture2D *target=nullptr,*image=nullptr;
    ID3D11RenderTargetView *out=nullptr;
    ID3D11ShaderResourceView *input=nullptr;
    D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_B8G8R8A8_TYPELESS,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    D3D11_RENDER_TARGET_VIEW_DESC v={DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,D3D11_RTV_DIMENSION_TEXTURE2D};
    bool ok=d->CreateTexture2D(&t,nullptr,&target)==S_OK && target && d->CreateRenderTargetView(target,&v,&out)==S_OK && out;
    UINT red=0x800000ff;
    D3D11_SUBRESOURCE_DATA init={&red,4};
    t.Width=t.Height=1;
    t.Format=DXGI_FORMAT_R8G8B8A8_UNORM;
    t.BindFlags=D3D11_BIND_SHADER_RESOURCE;
    ok &= d->CreateTexture2D(&t,&init,&image)==S_OK && image && d->CreateShaderResourceView(image,nullptr,&input)==S_OK && input;
    if(check("srgb_target",ok)) {
        const float color[]={0.5f,0.25f,0,0.5f}, blue[]={0,0,1,1};
        c->OMSetRenderTargets(1,&out,depth);
        c->ClearRenderTargetView(out,color);
        check("srgb_clear",pixels(c,read,target,0x80bc8900));
        c->ClearRenderTargetView(out,blue);
        c->OMSetBlendState(blend,nullptr,~0u);
        render(input);
        check("srgb_blend",pixels(c,read,target,0x80bc00bb));
        c->OMSetBlendState(nullptr,nullptr,~0u);
        c->OMSetRenderTargets(1,&original,depth);
    }
    if(input) input->Release();
    if(image) image->Release();
    if(out) out->Release();
    if(target) target->Release();
}

static void compute(ID3D11Device *d, ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst,
                    ID3D11ComputeShader *sm40,ID3D11ComputeShader *sm41) {
    ID3D11Texture2D *image=nullptr;
    ID3D11ShaderResourceView *array=nullptr,*input=nullptr,*none=nullptr;
    D3D11_TEXTURE2D_DESC t={8,4,2,1,DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_RENDER_TARGET,0,D3D11_RESOURCE_MISC_GENERATE_MIPS};
    D3D11_SHADER_RESOURCE_VIEW_DESC v={t.Format,D3D11_SRV_DIMENSION_TEXTURE2DARRAY};
    v.Texture2DArray={0,2,0,1};
    if(check("srgb_compute",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
          d->CreateShaderResourceView(image,nullptr,&input)==S_OK && input &&
          d->CreateShaderResourceView(image,&v,&array)==S_OK && array)) {
        UINT data[32];
        for(UINT i=0;i<32;++i) data[i]=(i&1)?0x8040bcff:0x404000ff;
        c->UpdateSubresource(image,0,nullptr,data,32,0);
        c->GenerateMips(input);
        c->CSSetShaderResources(0,1,&input);
        c->CSSetShaderResources(127,1,&array);
        for(UINT pass=0;pass<2;pass++) {
            c->CSSetShader(pass?sm41:sm40,nullptr,0);
            c->Dispatch(4,2,1);
            c->CopyResource(read,dst);
            D3D11_MAPPED_SUBRESOURCE m={};
            if(!check("srgb_compute_read",c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK)) break;
            auto p=(const Record*)m.pData+1;
            bool load=true,filter=true,mip=true;
            for(UINT i=0;i<512;i++) {
                UINT x=i%32,y=i/32;
                const UINT bgra[]={13,(x&1)?0u:128u,255,(x&1)?64u:128u};
                const UINT average[]={255,64,13,96};
                const UINT edge[]={255,128,13,128};
                for(UINT j=0;j<4;j++) {
                    load &= p[i].v[j]==(x && x<=8 && y<4?bgra[j]:0);
                    filter &= p[i+1536].v[j]==((x&7)==7?edge:average)[j];
                    mip &= p[i+2048].v[j]==average[j];
                }
            }
            check(pass?"srgb_load41":"srgb_load40",load);
            check("srgb_filter",filter);
            check("srgb_mip",mip);
            c->Unmap(read,0);
        }
        c->CSSetShaderResources(0,1,&none);
        c->CSSetShaderResources(127,1,&none);
    }
    if(array) array->Release();
    if(input) input->Release();
    if(image) image->Release();
}
}
