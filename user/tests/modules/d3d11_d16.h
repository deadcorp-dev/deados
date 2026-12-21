// Odd rows put consecutive scanlines in different halves of a word.
// Respect the mapped pitch, including when WARP pads the row.
namespace depth16 {
static constexpr DXGI_FORMAT depth=DXGI_FORMAT_D16_UNORM;

template<class Map,class Expected>
static bool pixels(const Map &map,Expected expected) {
    if (!map.pData || map.RowPitch<5*sizeof(UINT16)) return false;
    for (UINT y=0;y<3;++y) {
        auto row=(const UINT16 *)((const BYTE *)map.pData+y*map.RowPitch);
        for (UINT x=0;x<5;++x) if (row[x]!=expected(x,y)) return false;
    }
    return true;
}

static void ten(ID3D10Device *d) {
    const UINT required=D3D10_FORMAT_SUPPORT_TEXTURE2D|D3D10_FORMAT_SUPPORT_DEPTH_STENCIL;
    UINT flags=0;
    check("ten_d16_caps",d->CheckFormatSupport(depth,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *z=nullptr,*read=nullptr;
    ID3D10DepthStencilView *ds=nullptr;
    D3D10_TEXTURE2D_DESC t={5,3,1,1,depth,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_DEPTH_STENCIL};
    bool ok=check("ten_d16_target",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds);
    t.Format=DXGI_FORMAT_R16_TYPELESS;
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("ten_d16_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
    if (ok) {
        d->ClearDepthStencilView(ds,D3D10_CLEAR_DEPTH,0.75f,0);
        d->CopyResource(read,z);
        D3D10_MAPPED_TEXTURE2D map={};
        bool mapped=read->Map(0,D3D10_MAP_READ,0,&map)==S_OK;
        check("ten_d16_clear",mapped && pixels(map,[](UINT,UINT) { return 49151; }));
        if (mapped) read->Unmap(0);
    }
    if (ds) ds->Release();
    if (read) read->Release();
    if (z) z->Release();
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c) {
    UINT flags=0,quality=0;
    const UINT required=D3D11_FORMAT_SUPPORT_TEXTURE2D|D3D11_FORMAT_SUPPORT_DEPTH_STENCIL|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET;
    check("d16_caps",d->CheckFormatSupport(depth,&flags)==S_OK && (flags&required)==required &&
        !(flags&(D3D11_FORMAT_SUPPORT_RENDER_TARGET|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE)));
    check("d16_quality",d->CheckMultisampleQualityLevels(depth,4,&quality)==S_OK && quality>0);
    ID3D11Texture2D *z=nullptr,*read=nullptr,*src=nullptr;
    ID3D11DepthStencilView *ds=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ramp=nullptr;
    ID3D11RasterizerState *state=nullptr;
    D3D11_TEXTURE2D_DESC t={5,3,1,1,DXGI_FORMAT_R16_UNORM,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
    check("d16_invalid_bind",d->CreateTexture2D(&t,nullptr,nullptr)==E_INVALIDARG);
    t.Format=depth;
    bool ok=check("d16_target",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds);
    t.Format=DXGI_FORMAT_R16_TYPELESS;
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("d16_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
    D3D11_RASTERIZER_DESC rs={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,1,0,0,TRUE};
    const float params[]={0,.125f,0,0};
    auto cb=make_buffer(d,params,sizeof(params),D3D11_BIND_CONSTANT_BUFFER);
    ok &= check("d16_pipeline",cb && d->CreateRasterizerState(&rs,&state)==S_OK && state &&
        d->CreateVertexShader(rgbVertex40_code,sizeof(rgbVertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(rampDepth40_code,sizeof(rampDepth40_code),nullptr,&ramp)==S_OK && ramp);
    auto verify=[&](const char *name,ID3D11Texture2D *texture,auto expected) {
        c->CopyResource(read,texture);
        D3D11_MAPPED_SUBRESOURCE map={};
        bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
        check(name,mapped && pixels(map,expected));
        if (mapped) c->Unmap(read,0);
    };
    if (ok) {
        c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5f,0);
        verify("d16_half",z,[](UINT,UINT) { return 32768; });
        c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,0,0);
        verify("d16_low",z,[](UINT,UINT) { return 0; });
        c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
        verify("d16_high",z,[](UINT,UINT) { return 65535; });
        auto draw=[&](D3D11_VIEWPORT vp,ID3D11PixelShader *ps) {
            c->RSSetViewports(1,&vp);
            c->OMSetRenderTargets(0,nullptr,ds);
            c->PSSetShader(ps,nullptr,0);
            c->Draw(4,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        c->VSSetShader(vs,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->RSSetState(state);
        draw({1,1,3,2,.25f,1},nullptr);
        verify("d16_bias",z,[](UINT x,UINT y) { return y && x>=1 && x<4 ? 16385 : 65535; });
        c->RSSetState(nullptr);
        c->PSSetConstantBuffers(0,1,&cb);
        draw({0,0,5,3,0,1},ramp);
        verify("d16_late",z,[](UINT x,UINT y) {
            if (y && x>=2 && x<4) return 16385u;
            return x==4 ? 36863u : 4096+8192*x;
        });
        c->ClearState();
    }
    // Padding after each input row must not become part of the next row.
    const UINT16 data[][6]={{1,2,3,4,5,0xffff},{6,7,8,9,10,0xffff},{11,12,13,14,15,0xffff}};
    D3D11_SUBRESOURCE_DATA init={data,sizeof(data[0])};
    t.Format=DXGI_FORMAT_R16_UNORM;
    t.Usage=D3D11_USAGE_DEFAULT;
    t.BindFlags=D3D11_BIND_SHADER_RESOURCE;
    t.CPUAccessFlags=0;
    if (check("d16_upload",d->CreateTexture2D(&t,&init,&src)==S_OK && src) && read) {
        const UINT16 patch[][3]={{111,222,0xffff},{333,444,0xffff}};
        D3D11_BOX box={1,1,0,3,3,1};
        c->UpdateSubresource(src,0,&box,patch,sizeof(patch[0]),0);
        verify("d16_rows",src,[&](UINT x,UINT y) {
            return y && x>=1 && x<3 ? patch[y-1][x-1] : data[y][x];
        });
    }
    if (src) src->Release();
    if (cb) cb->Release();
    if (state) state->Release();
    if (vs) vs->Release();
    if (ramp) ramp->Release();
    if (ds) ds->Release();
    if (read) read->Release();
    if (z) z->Release();
}
}
