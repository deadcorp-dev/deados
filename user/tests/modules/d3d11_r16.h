// The same VS produces integral R16 codes on 5 by 3 and 4 by 2 targets.
namespace color16 {
static constexpr DXGI_FORMAT format=DXGI_FORMAT_R16_UNORM;

static UINT odd(UINT x,UINT y) {
    return 1002+8*x+8*y;
}

static void ten(ID3D10Device *d) {
    const UINT required=D3D10_FORMAT_SUPPORT_TEXTURE2D|D3D10_FORMAT_SUPPORT_RENDER_TARGET|
                        D3D10_FORMAT_SUPPORT_BLENDABLE|D3D10_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT flags=0;
    check("ten_r16_caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    D3D10_TEXTURE2D_DESC t={5,3,1,1,format,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    bool ok=check("ten_r16_target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("ten_r16_resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r16Vertex40_code,sizeof(r16Vertex40_code),&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),&ps)==S_OK && ps);
    if (ok) {
        D3D10_VIEWPORT vp={0,0,5,3,0,1};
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
        check("ten_r16_pixels",mapped && unorm16_pixels(map,5,3,odd));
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
        D3D11_FORMAT_SUPPORT_BLENDABLE|D3D11_FORMAT_SUPPORT_MIP_AUTOGEN|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON;
    UINT flags=0,quality=0;
    check("r16_caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL));
    check("r16_quality",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && quality>0);
    D3D11_TEXTURE2D_DESC t={5,3,1,1,DXGI_FORMAT_R16_TYPELESS,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    auto invalid=t;
    invalid.BindFlags|=D3D11_BIND_DEPTH_STENCIL;
    check("r16_conflict",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    ID3D11Texture2D *image=nullptr,*read=nullptr,*chain=nullptr,*multi=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*base=nullptr,*ms=nullptr;
    ID3D11ShaderResourceView *srv=nullptr,*mips=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr,*load=nullptr;
    bool ok=check("r16_storage",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image);
    if (ok) {
        D3D11_RENDER_TARGET_VIEW_DESC v={DXGI_FORMAT_D16_UNORM,D3D11_RTV_DIMENSION_TEXTURE2D};
        check("r16_invalid_views",d->CreateRenderTargetView(image,nullptr,nullptr)==E_INVALIDARG &&
              d->CreateRenderTargetView(image,&v,nullptr)==E_INVALIDARG);
        v.Format=format;
        D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D.MipLevels=1;
        ok &= check("r16_views",d->CreateRenderTargetView(image,&v,&rt)==S_OK && rt &&
                    d->CreateShaderResourceView(image,&s,&srv)==S_OK && srv);
    }
    t.Format=format;
    auto staging=t;
    staging.Usage=D3D11_USAGE_STAGING;
    staging.BindFlags=0;
    staging.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("r16_staging",d->CreateTexture2D(&staging,nullptr,&read)==S_OK && read);
    auto md=t;
    md.SampleDesc.Count=4;
    ok &= check("r16_multi",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&ms)==S_OK && ms);
    t.Width=4;
    t.Height=2;
    t.MipLevels=3;
    t.MiscFlags=D3D11_RESOURCE_MISC_GENERATE_MIPS;
    ok &= check("r16_chain",d->CreateTexture2D(&t,nullptr,&chain)==S_OK && chain &&
                d->CreateRenderTargetView(chain,nullptr,&base)==S_OK && base &&
                d->CreateShaderResourceView(chain,nullptr,&mips)==S_OK && mips);
    ok &= check("r16_shaders",d->CreateVertexShader(r16Vertex40_code,sizeof(r16Vertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(rgbRead40_code,sizeof(rgbRead40_code),nullptr,&load)==S_OK && load);
    if (ok) {
        auto verify=[&](const char *name,ID3D11Texture2D *src,UINT mip,UINT w,UINT h,auto expected) {
            c->CopySubresourceRegion(read,0,0,0,0,src,mip,nullptr);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
            check(name,mapped && unorm16_pixels(map,w,h,expected));
            if (mapped) c->Unmap(read,0);
        };
        c->VSSetShader(vs,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        auto draw=[&](ID3D11RenderTargetView *target,ID3D11PixelShader *shader) {
            D3D11_VIEWPORT vp={0,0,target==base?4.f:5.f,target==base?2.f:3.f,0,1};
            c->RSSetViewports(1,&vp);
            c->PSSetShader(shader,nullptr,0);
            c->OMSetRenderTargets(1,&target,nullptr);
            c->Draw(4,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        const float half[]={.5f,1,0,0};
        c->ClearRenderTargetView(rt,half);
        verify("r16_clear",image,0,5,3,[](UINT,UINT) { return 32768; });
        draw(rt,ps);
        verify("r16_pixels",image,0,5,3,odd);
        c->PSSetShaderResources(0,1,&srv);
        c->ClearRenderTargetView(base,half);
        draw(base,load);
        verify("r16_load",chain,0,4,2,odd);
        ID3D11ShaderResourceView *empty=nullptr;
        c->PSSetShaderResources(0,1,&empty);
        draw(base,ps);
        verify("r16_base",chain,0,4,2,[](UINT x,UINT y) { return 1005+10*x+12*y; });
        c->GenerateMips(mips);
        verify("r16_mip1",chain,1,2,1,[](UINT x,UINT) { return 1016+20*x; });
        verify("r16_mip2",chain,2,1,1,[](UINT,UINT) { return 1026; });

        static D3D11_BLEND_DESC b;
        auto &slot=b.RenderTarget[0];
        slot.BlendEnable=TRUE;
        slot.SrcBlend=D3D11_BLEND_SRC_ALPHA;
        slot.DestBlend=slot.SrcBlendAlpha=slot.DestBlendAlpha=D3D11_BLEND_ONE;
        slot.BlendOp=slot.BlendOpAlpha=D3D11_BLEND_OP_ADD;
        auto blend=[&](const char *name,BYTE mask) {
            slot.RenderTargetWriteMask=mask;
            ID3D11BlendState *state=nullptr;
            if (!check(name,d->CreateBlendState(&b,&state)==S_OK && state)) return;
            c->OMSetBlendState(state,nullptr,~0u);
            state->Release();
            draw(rt,ps);
            c->OMSetBlendState(nullptr,nullptr,~0u);
        };
        blend("r16_mask",D3D11_COLOR_WRITE_ENABLE_ALPHA);
        verify("r16_masked",image,0,5,3,odd);
        blend("r16_add",D3D11_COLOR_WRITE_ENABLE_RED);
        verify("r16_blended",image,0,5,3,[](UINT x,UINT y) { return 3*odd(x,y)/2; });
        const float clear[]={5000.f/65535,0,0,0};
        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,ps);
        c->ResolveSubresource(image,0,multi,0,format);
        verify("r16_resolve",image,0,5,3,[](UINT x,UINT y) { return 3001+4*x+4*y; });
        c->ClearState();
    }
    if (load) load->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (mips) mips->Release();
    if (srv) srv->Release();
    if (ms) ms->Release();
    if (base) base->Release();
    if (rt) rt->Release();
    if (multi) multi->Release();
    if (chain) chain->Release();
    if (read) read->Release();
    if (image) image->Release();
}
}
