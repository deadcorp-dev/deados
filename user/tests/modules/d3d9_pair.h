// Exercise two nonadjacent sampler bindings with independent UVs,
// constants, addressing and alpha rejection. Inspect every pixel.
static int pair_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *source, IDirect3DSurface9 *read) {
    constexpr DWORD base[]={0x40402010,0x80208040,0xc0102040,0x20606080};
    constexpr DWORD detail[]={0x70221810,0x30145521,0x402c3108,0x90133742};
    auto bind = [&](DWORD slot, const DWORD *colors) {
        IDirect3DTexture9 *texture=nullptr;
        if (d->CreateTexture(2,2,1,0,D3DFMT_A8R8G8B8,D3DPOOL_MANAGED,&texture,nullptr)!=D3D_OK)
            return false;
        D3DLOCKED_RECT lock={};
        bool ok=texture->LockRect(0,&lock,nullptr,0)==D3D_OK;
        if (ok) {
            for (int i=0;i<4;i++) row(lock,i/2)[i%2]=colors[i];
            ok=texture->UnlockRect(0)==D3D_OK && d->SetTexture(slot,texture)==D3D_OK;
        }
        texture->Release();
        return ok;
    };
    IDirect3DPixelShader9 *ps=nullptr;
    IDirect3DVertexShader9 *vs=nullptr;
    TEST(460,bind(0,base) && bind(15,detail) &&
             d->CreatePixelShader(dual_code,&ps)==D3D_OK && ps &&
             d->CreateVertexShader(paired_code,&vs)==D3D_OK && vs);
    TEST(461,d->SetPixelShader(ps)==D3D_OK &&
             d->SetSamplerState(15,D3DSAMP_ADDRESSU,D3DTADDRESS_CLAMP)==D3D_OK &&
             d->SetRenderState(D3DRS_ALPHAREF,128)==D3D_OK &&
             d->SetRenderState(D3DRS_ALPHAFUNC,D3DCMP_GREATEREQUAL)==D3D_OK);
    ps->Release();

    struct Fixed { float x,y,z,w,u,v,s,t; };
    const Fixed quad[]={{-.5f,-.5f,.5f,1,0,0,0,0},{63.5f,-.5f,.5f,1,1,0,0,1},
                        {-.5f,63.5f,.5f,1,0,1,2,0},{63.5f,63.5f,.5f,1,1,1,2,1}};
    // Map clip space to the same integer-centered D3D9 sample positions.
    struct Vertex { float x,y,z,u,v; };
    const Vertex clip[]={{-65.f/64,65.f/64,.5f,0,0},{63.f/64,65.f/64,.5f,1,0},
                         {-65.f/64,-63.f/64,.5f,0,1},{63.f/64,-63.f/64,.5f,1,1}};
    enum class Mode { Scaled, Reorder, Weighted, Add, Multiply };
    auto draw = [&](bool programmable, bool shared, bool test, Mode mode=Mode::Scaled) {
        bool reorder=mode==Mode::Reorder, weighted=mode==Mode::Weighted;
        const float k[]={programmable ? .25f : .5f,.25f,.125f,.5f};
        const float unit[]={1,1,1,1};
        const float second[]={2,2,3,1};
        if (weighted && d->SetPixelShaderConstantF(4,second,1)!=D3D_OK) return false;
        if (d->SetPixelShaderConstantF(3,reorder ? unit : k,1)!=D3D_OK ||
            d->SetRenderState(D3DRS_ALPHATESTENABLE,test)!=D3D_OK ||
            d->Clear(0,nullptr,1,0xff152433,1,0)!=D3D_OK || d->BeginScene()!=D3D_OK)
            return false;
        HRESULT hr=programmable ? d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,clip,sizeof(Vertex))
                                : d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,quad,sizeof(Fixed));
        D3DLOCKED_RECT lock={};
        if (d->EndScene()!=D3D_OK || hr!=D3D_OK ||
            d->GetRenderTargetData(source,read)!=D3D_OK ||
            read->LockRect(&lock,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool ok=true;
        for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
            DWORD a=base[2*(y/32)+x/32];
            int column=programmable ? y/32 : int(y>=16);
            DWORD b=(shared ? base : detail)[2*(x/32)+column];
            DWORD rgb=0;
            for (int i=0;i<3;i++) {
                int shift=i*8;
                DWORD component=(((a>>shift)&255) >> (i==2 && programmable ? 2 : 3-i)) +
                                ((b>>shift)&255)*(weighted ? (i==0 ? 3 : 2) : 1);
                if (mode==Mode::Add || mode==Mode::Multiply) {
                    DWORD x=(a>>shift)&255, y=(b>>shift)&255;
                    component=mode==Mode::Add ? x+y : (x*y+127)/255;
                    if (component>255) component=255;
                } else if (reorder) {
                    // In BGR storage order the subtrahend is G,R,A.
                    const DWORD left=(a>>(16-shift))&255;
                    const DWORD right=(b>>(shift+8))&255;
                    component=left>right ? left-right : 0;
                }
                rgb|=component<<shift;
            }
            if (test && (a>>25)+(b>>24)<128) rgb=0x152433;
            ok &= (row(lock,y)[x]&0xffffff)==rgb;
        }
        return read->UnlockRect()==D3D_OK && ok;
    };
    TEST(462,d->SetFVF(D3DFVF_XYZRHW|D3DFVF_TEX2)==D3D_OK && draw(false,false,false));
    TEST(463,draw(false,false,true));
    TEST(464,d->SetFVF(D3DFVF_XYZ|D3DFVF_TEX1)==D3D_OK && d->SetVertexShader(vs)==D3D_OK);
    vs->Release();
    TEST(465,draw(true,false,false));
    ps=nullptr;
    TEST(472,d->GetPixelShader(&ps)==D3D_OK && ps);
    IDirect3DPixelShader9 *reordered=nullptr;
    HRESULT created=d->CreatePixelShader(reorder_code,&reordered);
    bool changed=created==D3D_OK && reordered && d->SetPixelShader(reordered)==D3D_OK;
    if (reordered) reordered->Release();
    bool matched=changed && draw(true,false,false,Mode::Reorder);
    IDirect3DPixelShader9 *weights=nullptr;
    bool bound=d->CreatePixelShader(weighted_code,&weights)==D3D_OK &&
               weights && d->SetPixelShader(weights)==D3D_OK;
    if (weights) weights->Release();
    bool blended=bound && draw(true,false,false,Mode::Weighted);
    auto pair = [&](const DWORD *code, Mode mode) {
        IDirect3DPixelShader9 *shader=nullptr;
        if (d->CreatePixelShader(code,&shader)!=D3D_OK) return false;
        HRESULT hr=d->SetPixelShader(shader);
        shader->Release();
        return hr==D3D_OK && draw(true,false,false,mode);
    };
    // Match both effective sampler states while keeping s0 and s15 distinct.
    TEST(474,d->SetSamplerState(0,D3DSAMP_ADDRESSU,D3DTADDRESS_CLAMP)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_ADDRESSV,D3DTADDRESS_CLAMP)==D3D_OK &&
             d->SetSamplerState(15,D3DSAMP_ADDRESSV,D3DTADDRESS_CLAMP)==D3D_OK);
    TEST(475,pair(lightmap_code,Mode::Multiply));
    TEST(476,pair(addmap_code,Mode::Add));
    HRESULT restored=d->SetPixelShader(ps);
    ps->Release();
    TEST(470,changed && restored==D3D_OK);
    TEST(471,matched);
    TEST(473,bound && blended);
    IDirect3DBaseTexture9 *first=nullptr;
    TEST(466,d->GetTexture(0,&first)==D3D_OK && first && d->SetTexture(15,first)==D3D_OK);
    first->Release();
    TEST(467,draw(true,true,true));
    TEST(468,d->SetTexture(0,nullptr)==D3D_OK && d->SetTexture(15,nullptr)==D3D_OK &&
             d->SetPixelShader(nullptr)==D3D_OK && d->SetVertexShader(nullptr)==D3D_OK &&
             d->SetRenderState(D3DRS_ALPHATESTENABLE,FALSE)==D3D_OK &&
             d->SetSamplerState(15,D3DSAMP_ADDRESSU,D3DTADDRESS_WRAP)==D3D_OK);
    IDirect3DBaseTexture9 *last=nullptr;
    TEST(469,d->GetTexture(15,&last)==D3D_OK && !last);
    return 0;
}
