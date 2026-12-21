// The full-screen strip spans a 4 by 2 viewport. Binary fractions keep
// the expected values exactly representable through filtering and blending.
namespace float_target {
static float red(UINT x,UINT y) {
    return 2.f*x+4.f*y-2.125f;
}

template<class Map,class Expected>
static bool pixels(const Map &map,UINT mip,Expected expected) {
    if (!map.pData || map.RowPitch<(4u>>mip)*sizeof(float)) return false;
    for (UINT y=0;y<(mip ? 1u : 2u);++y) {
        auto row=(const float *)((const BYTE *)map.pData+y*map.RowPitch);
        for (UINT x=0;x<(4u>>mip);++x) if (row[x]!=expected(x,y)) return false;
    }
    return true;
}

static void ten(ID3D10Device *d) {
    const UINT required=D3D10_FORMAT_SUPPORT_RENDER_TARGET|D3D10_FORMAT_SUPPORT_BLENDABLE;
    UINT flags=0;
    check("ten_r32_caps",d->CheckFormatSupport(DXGI_FORMAT_R32_FLOAT,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    D3D10_TEXTURE2D_DESC t={4,2,1,1,DXGI_FORMAT_R32_FLOAT,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    bool ok=check("ten_r32_target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("ten_r32_resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r32Vertex40_code,sizeof(r32Vertex40_code),&vs)==S_OK && vs &&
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
        check("ten_r32_pixels",mapped && pixels(map,0,red));
        if (mapped) read->Unmap(0);
    }
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (read) read->Release();
    if (image) image->Release();
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c) {
    const UINT required=D3D11_FORMAT_SUPPORT_RENDER_TARGET|D3D11_FORMAT_SUPPORT_BLENDABLE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON|
        D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT flags=0;
    check("r32_caps",d->CheckFormatSupport(DXGI_FORMAT_R32_FLOAT,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL));
    UINT quality=0;
    check("r32_quality",d->CheckMultisampleQualityLevels(DXGI_FORMAT_R32_FLOAT,4,&quality)==S_OK && quality>0);
    D3D11_TEXTURE2D_DESC t={4,2,1,1,DXGI_FORMAT_R32_TYPELESS,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    auto invalid=t;
    invalid.BindFlags|=D3D11_BIND_DEPTH_STENCIL;
    check("r32_conflict",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    invalid.Format=DXGI_FORMAT_D32_FLOAT;
    invalid.BindFlags=D3D11_BIND_RENDER_TARGET;
    check("r32_depth_as_color",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);

    ID3D11Texture2D *image=nullptr,*read=nullptr,*other=nullptr,*multi=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*alt=nullptr,*ms=nullptr;
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr,*load=nullptr;
    D3D11_RENDER_TARGET_VIEW_DESC v={DXGI_FORMAT_R32_FLOAT,D3D11_RTV_DIMENSION_TEXTURE2D};
    bool ok=check("r32_typeless",d->CreateTexture2D(&t,nullptr,&other)==S_OK && other);
    if (ok) {
        check("r32_no_infer",d->CreateRenderTargetView(other,nullptr,nullptr)==E_INVALIDARG);
        auto bad=v;
        bad.Format=DXGI_FORMAT_D32_FLOAT;
        check("r32_wrong_view",d->CreateRenderTargetView(other,&bad,nullptr)==E_INVALIDARG);
        ok &= check("r32_typed_view",d->CreateRenderTargetView(other,&v,&alt)==S_OK && alt);
    }
    t.Format=DXGI_FORMAT_R32_FLOAT;
    auto md=t;
    md.SampleDesc.Count=4;
    t.MipLevels=3;
    t.MiscFlags=D3D11_RESOURCE_MISC_GENERATE_MIPS;
    ok &= check("r32_mips",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt &&
                d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv);
    t.Usage=D3D11_USAGE_STAGING;
    t.MiscFlags=t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("r32_resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r32Vertex40_code,sizeof(r32Vertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(r32Read40_code,sizeof(r32Read40_code),nullptr,&load)==S_OK && load);
    ok &= check("r32_multi",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&ms)==S_OK && ms);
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
        c->VSSetShader(vs,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        auto draw=[&](ID3D11RenderTargetView *target,ID3D11PixelShader *shader) {
            c->PSSetShader(shader,nullptr,0);
            c->OMSetRenderTargets(1,&target,nullptr);
            c->Draw(4,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        const float clear[]={-4.25f,1,2,3};
        c->ClearRenderTargetView(alt,clear);
        checkLevel("r32_clear",other,0,[](UINT,UINT) { return -4.25f; });
        draw(rt,ps);
        checkLevel("r32_pixels",image,0,red);
        c->GenerateMips(srv);
        checkLevel("r32_mip1",image,1,[](UINT x,UINT) { return 0.875f+4*x; });
        checkLevel("r32_mip2",image,2,[](UINT,UINT) { return 2.875f; });

        D3D11_BOX area={1,0,0,3,1,1};
        c->CopySubresourceRegion(other,0,2,1,0,image,0,&area);
        checkLevel("r32_region",other,0,[](UINT x,UINT y) {
            return y==1 && x>=2 ? red(x-1,0) : -4.25f;
        });
        c->PSSetShaderResources(0,1,&srv);
        draw(alt,load);
        checkLevel("r32_load",other,0,[](UINT x,UINT y) { return red(x,y)+1; });
        ID3D11ShaderResourceView *empty=nullptr;
        c->PSSetShaderResources(0,1,&empty);

        static D3D11_BLEND_DESC b;
        auto &slot=b.RenderTarget[0];
        slot.SrcBlend=D3D11_BLEND_SRC_ALPHA;
        slot.DestBlend=slot.SrcBlendAlpha=slot.DestBlendAlpha=D3D11_BLEND_ONE;
        slot.BlendOp=slot.BlendOpAlpha=D3D11_BLEND_OP_ADD;
        auto blend=[&](const char *name,BYTE mask) {
            slot.BlendEnable=TRUE;
            slot.RenderTargetWriteMask=mask;
            ID3D11BlendState *state=nullptr;
            if (!check(name,d->CreateBlendState(&b,&state)==S_OK && state)) return;
            c->OMSetBlendState(state,nullptr,~0u);
            state->Release();
            draw(alt,ps);
            c->OMSetBlendState(nullptr,nullptr,~0u);
        };
        blend("r32_alpha_mask",D3D11_COLOR_WRITE_ENABLE_ALPHA);
        checkLevel("r32_masked",other,0,[](UINT x,UINT y) { return red(x,y)+1; });
        blend("r32_add",D3D11_COLOR_WRITE_ENABLE_RED);
        checkLevel("r32_blended",other,0,[](UINT x,UINT y) { return 1.5f*red(x,y)+1; });

        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,ps);
        c->ResolveSubresource(other,0,multi,0,DXGI_FORMAT_R32_FLOAT);
        checkLevel("r32_resolve",other,0,[](UINT x,UINT y) { return (red(x,y)-4.25f)*0.5f; });
        c->ClearState();
    }
    if (load) load->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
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
