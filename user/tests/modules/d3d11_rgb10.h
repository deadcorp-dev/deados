// The ramp has distinct low bits in every channel. Inspect the packed
// words themselves, including the two alpha bits.
namespace rgb10 {
static constexpr DXGI_FORMAT format=DXGI_FORMAT_R10G10B10A2_UNORM;

static UINT word(UINT r,UINT g,UINT b,UINT a) {
    return r | (g<<10) | (b<<20) | (a<<30);
}

static UINT ramp(UINT x,UINT y) {
    return word(1+4*x,203+8*y,993-4*x-8*y,2);
}

template<class Map,class Expected>
static bool pixels(const Map &map,UINT mip,Expected expected) {
    if (!map.pData || map.RowPitch<(4u>>mip)*sizeof(UINT)) return false;
    for (UINT y=0;y<(mip ? 1u : 2u);++y) {
        auto row=(const UINT *)((const BYTE *)map.pData+y*map.RowPitch);
        for (UINT x=0;x<(4u>>mip);++x) if (row[x]!=expected(x,y)) return false;
    }
    return true;
}

static void ten(ID3D10Device *d) {
    const UINT required=D3D10_FORMAT_SUPPORT_TEXTURE2D|D3D10_FORMAT_SUPPORT_RENDER_TARGET|
                        D3D10_FORMAT_SUPPORT_BLENDABLE|D3D10_FORMAT_SUPPORT_SHADER_SAMPLE;
    UINT flags=0;
    check("ten_rgb_caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    D3D10_TEXTURE2D_DESC t={4,2,1,1,format,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    bool ok=check("ten_rgb_target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("ten_rgb_resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(rgbVertex40_code,sizeof(rgbVertex40_code),&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),&ps)==S_OK && ps);
    if (ok) {
        D3D10_VIEWPORT vp={0,0,4,2,0,1};
        d->RSSetViewports(1,&vp);
        d->VSSetShader(vs);
        d->PSSetShader(ps);
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        d->OMSetRenderTargets(1,&rt,nullptr);
        d->Draw(4,0);
        d->ClearState();
        d->CopyResource(read,image);
        D3D10_MAPPED_TEXTURE2D map={};
        bool mapped=read->Map(0,D3D10_MAP_READ,0,&map)==S_OK;
        check("ten_rgb_pixels",mapped && pixels(map,0,ramp));
        if (mapped) read->Unmap(0);
    }
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (read) read->Release();
    if (image) image->Release();
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c) {
    const UINT required=D3D11_FORMAT_SUPPORT_TEXTURE2D|D3D11_FORMAT_SUPPORT_RENDER_TARGET|
        D3D11_FORMAT_SUPPORT_BLENDABLE|D3D11_FORMAT_SUPPORT_IA_VERTEX_BUFFER|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD|D3D11_FORMAT_SUPPORT_SHADER_LOAD|
        D3D11_FORMAT_SUPPORT_SHADER_SAMPLE|D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT flags=0,quality=0;
    check("rgb_caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL));
    check("rgb_quality",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && quality>0);
    ID3D11Texture2D *image=nullptr,*other=nullptr,*read=nullptr,*multi=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*alt=nullptr,*ms=nullptr;
    ID3D11ShaderResourceView *srv=nullptr,*typed=nullptr;
    ID3D11VertexShader *vs=nullptr,*uv=nullptr;
    ID3D11PixelShader *ps=nullptr,*load=nullptr,*sample=nullptr;
    D3D11_TEXTURE2D_DESC t={4,2,1,1,DXGI_FORMAT_R10G10B10A2_TYPELESS,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    bool ok=check("rgb_typeless",d->CreateTexture2D(&t,nullptr,&other)==S_OK && other);
    if (ok) {
        D3D11_RENDER_TARGET_VIEW_DESC v={format,D3D11_RTV_DIMENSION_TEXTURE2D};
        D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D.MipLevels=1;
        check("rgb_no_infer",d->CreateRenderTargetView(other,nullptr,nullptr)==E_INVALIDARG &&
              d->CreateShaderResourceView(other,nullptr,nullptr)==E_INVALIDARG);
        ok &= check("rgb_views",d->CreateRenderTargetView(other,&v,&alt)==S_OK && alt &&
                    d->CreateShaderResourceView(other,&s,&typed)==S_OK && typed);
        v.Format=DXGI_FORMAT_R8G8B8A8_UNORM;
        s.Format=DXGI_FORMAT_R32_FLOAT;
        check("rgb_wrong_family",d->CreateRenderTargetView(other,&v,nullptr)==E_INVALIDARG &&
              d->CreateShaderResourceView(other,&s,nullptr)==E_INVALIDARG);
    }
    t.Format=format;
    auto md=t;
    md.SampleDesc.Count=4;
    t.MipLevels=3;
    t.MiscFlags=D3D11_RESOURCE_MISC_GENERATE_MIPS;
    ok &= check("rgb_target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt &&
                d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv);
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=t.MiscFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("rgb_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
    ok &= check("rgb_multi",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&ms)==S_OK && ms);
    ok &= check("rgb_shaders",d->CreateVertexShader(rgbVertex40_code,sizeof(rgbVertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreateVertexShader(rgbUV40_code,sizeof(rgbUV40_code),nullptr,&uv)==S_OK && uv &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(rgbSample40_code,sizeof(rgbSample40_code),nullptr,&sample)==S_OK && sample &&
        d->CreatePixelShader(rgbRead40_code,sizeof(rgbRead40_code),nullptr,&load)==S_OK && load);
    if (ok) {
        auto checkLevel=[&](const char *name,ID3D11Texture2D *source,UINT mip,auto expected) {
            c->CopySubresourceRegion(read,mip,0,0,0,source,mip,nullptr);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,mip,D3D11_MAP_READ,0,&map)==S_OK;
            check(name,mapped && pixels(map,mip,expected));
            if (mapped) c->Unmap(read,mip);
        };
        D3D11_VIEWPORT vp={0,0,4,2,0,1};
        c->RSSetViewports(1,&vp);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        auto draw=[&](ID3D11RenderTargetView *target,ID3D11VertexShader *vertex,ID3D11PixelShader *shader) {
            c->VSSetShader(vertex,nullptr,0);
            c->PSSetShader(shader,nullptr,0);
            c->OMSetRenderTargets(1,&target,nullptr);
            c->Draw(4,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        const float clamp[]={-1,0.5f,2,0.5f};
        c->ClearRenderTargetView(alt,clamp);
        checkLevel("rgb_clamp",other,0,[](UINT,UINT) { return word(0,512,1023,2); });
        draw(rt,vs,ps);
        checkLevel("rgb_pixels",image,0,ramp);
        c->GenerateMips(srv);
        checkLevel("rgb_mip1",image,1,[](UINT x,UINT) { return word(3+8*x,207,987-8*x,2); });
        checkLevel("rgb_mip2",image,2,[](UINT,UINT) { return word(7,207,983,2); });

        c->PSSetShaderResources(0,1,&srv);
        draw(alt,vs,load);
        checkLevel("rgb_load",other,0,ramp);
        c->PSSetShaderResources(0,1,&typed);
        float offset[4]={};
        auto cb=make_buffer(d,offset,sizeof(offset),D3D11_BIND_CONSTANT_BUFFER);
        if (check("rgb_constants",cb!=nullptr)) {
            c->VSSetConstantBuffers(0,1,&cb);
            D3D11_SAMPLER_DESC s={D3D11_FILTER_MIN_MAG_MIP_POINT,D3D11_TEXTURE_ADDRESS_CLAMP,
                D3D11_TEXTURE_ADDRESS_CLAMP,D3D11_TEXTURE_ADDRESS_CLAMP,0,1,D3D11_COMPARISON_NEVER};
            auto filter=[&](const char *name) {
                ID3D11SamplerState *sampler=nullptr;
                if (!check(name,d->CreateSamplerState(&s,&sampler)==S_OK && sampler)) return;
                c->PSSetSamplers(0,1,&sampler);
                sampler->Release();
                c->ClearRenderTargetView(rt,clamp);
                draw(rt,uv,sample);
            };
            filter("rgb_point_sampler");
            checkLevel("rgb_point",image,0,ramp);
            s.Filter=D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT;
            offset[0]=0.125f;
            c->UpdateSubresource(cb,0,nullptr,offset,0,0);
            filter("rgb_linear_sampler");
            checkLevel("rgb_linear",image,0,[](UINT x,UINT y) {
                return x==3 ? ramp(x,y) : word(3+4*x,203+8*y,991-4*x-8*y,2);
            });
            cb->Release();
        }
        ID3D11ShaderResourceView *empty=nullptr;
        c->PSSetShaderResources(0,1,&empty);

        const float clear[]={17.f/1023,415.f/1023,263.f/1023,0};
        c->ClearRenderTargetView(alt,clear);
        checkLevel("rgb_clear",other,0,[](UINT,UINT) { return word(17,415,263,0); });
        static D3D11_BLEND_DESC b;
        auto &slot=b.RenderTarget[0];
        slot.SrcBlend=slot.DestBlend=slot.SrcBlendAlpha=slot.DestBlendAlpha=D3D11_BLEND_ONE;
        slot.BlendOp=slot.BlendOpAlpha=D3D11_BLEND_OP_ADD;
        slot.BlendEnable=TRUE;
        slot.RenderTargetWriteMask=D3D11_COLOR_WRITE_ENABLE_RED|D3D11_COLOR_WRITE_ENABLE_BLUE;
        ID3D11BlendState *state=nullptr;
        if (check("rgb_add",d->CreateBlendState(&b,&state)==S_OK && state)) {
            c->OMSetBlendState(state,nullptr,~0u);
            state->Release();
            draw(alt,vs,ps);
            checkLevel("rgb_blended",other,0,[](UINT x,UINT) { return word(18+4*x,415,1023,0); });
        }
        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,vs,ps);
        c->ResolveSubresource(other,0,multi,0,format);
        checkLevel("rgb_resolve",other,0,[](UINT x,UINT y) {
            return word(9+2*x,309+4*y,628-2*x-4*y,1);
        });

        // msOffset adds (1,-1) to the supplied coordinates. Sample 2
        // at (2,1) received the ramp, while sample 1 kept the clear.
        ID3D11ShaderResourceView *samples=nullptr;
        ID3D11PixelShader *fetch=nullptr;
        UINT args[]={1,2,2,0};
        auto params=make_buffer(d,args,sizeof(args),D3D11_BIND_CONSTANT_BUFFER);
        if (check("rgb_ms_view",params && d->CreateShaderResourceView(multi,nullptr,&samples)==S_OK && samples &&
                  d->CreatePixelShader(msOffset_code,sizeof(msOffset_code),nullptr,&fetch)==S_OK && fetch)) {
            c->OMSetBlendState(nullptr,nullptr,~0u);
            c->PSSetShaderResources(5,1,&samples);
            c->PSSetConstantBuffers(0,1,&params);
            c->ClearRenderTargetView(rt,clamp);
            draw(rt,vs,fetch);
            checkLevel("rgb_ms_drawn",image,0,[](UINT,UINT) { return ramp(2,1); });
            args[2]=1;
            c->UpdateSubresource(params,0,nullptr,args,0,0);
            draw(rt,vs,fetch);
            checkLevel("rgb_ms_clear",image,0,[](UINT,UINT) { return word(17,415,263,0); });
        }
        c->ClearState();
        if (params) params->Release();
        if (fetch) fetch->Release();
        if (samples) samples->Release();
    }
    if (sample) sample->Release();
    if (load) load->Release();
    if (ps) ps->Release();
    if (uv) uv->Release();
    if (vs) vs->Release();
    if (typed) typed->Release();
    if (srv) srv->Release();
    if (ms) ms->Release();
    if (alt) alt->Release();
    if (rt) rt->Release();
    if (multi) multi->Release();
    if (other) other->Release();
    if (read) read->Release();
    if (image) image->Release();
}
}
