// Reuse the layer fixture's triangle, position transform and GS constant
// buffer. Pixel checks use coordinates relative to (8,8).
namespace viewports {
static void ten(ID3D10Device *d) {
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_vp_gs",d->CreateGeometryShader(viewportTriangle40_code,sizeof(viewportTriangle40_code),&gs)==S_OK && gs);
    check("ten_vp_ps",d->CreatePixelShader(viewportColor40_code,sizeof(viewportColor40_code),&ps)==S_OK && ps);
    if (gs) gs->Release();
    if (ps) ps->Release();
}

struct Params {
    UINT first, second, layer0, layer1;
    float delta[4];
};

static void combined(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                     ID3D11Texture2D *back, ID3D11Buffer *cb) {
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr;
    ID3D11Texture2D *color=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    bool ok=check("vp_strip",d->CreateGeometryShader(viewportStrip_code,sizeof(viewportStrip_code),nullptr,&gs)==S_OK && gs);
    ok &= check("vp_multi",d->CreatePixelShader(multiViewColor_code,sizeof(multiViewColor_code),nullptr,&ps)==S_OK && ps);
    D3D11_TEXTURE2D_DESC t={64,48,1,2,msaa::color,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    ok &= check("vp_array",d->CreateTexture2D(&t,nullptr,&color)==S_OK && color &&
                d->CreateRenderTargetView(color,nullptr,&rt)==S_OK && rt);
    // StartComponent is relative to the semantic. FXC packs the viewport
    // into the second component of the same register as the layer.
    D3D11_SO_DECLARATION_ENTRY field={0,"SV_ViewportArrayIndex",0,0,1,0};
    UINT stride=4;
    auto stream=[&]() {
        return d->CreateGeometryShaderWithStreamOutput(viewportStrip_code,sizeof(viewportStrip_code),
                                                       &field,1,&stride,1,0,nullptr,nullptr);
    };
    check("vp_stream_scalar",stream()==S_FALSE);
    field.StartComponent=1;
    check("vp_stream_lane",stream()==E_INVALIDARG);
    if (ok) {
        c->GSSetShader(gs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        Params p={1,0,0,1,{0,-.5f,0,0}};
        c->UpdateSubresource(cb,0,nullptr,&p,0,0);
        c->ClearRenderTargetView(rt,samples::black);
        c->OMSetRenderTargets(1,&rt,nullptr);
        c->Draw(3,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        c->CopySubresourceRegion(back,0,0,0,0,color,0,nullptr);
        check("vp_strip_first",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=29 && y>=2 && x+y<35 ? 0xff100000 : 0;
        }));
        c->CopySubresourceRegion(back,0,0,0,0,color,1,nullptr);
        check("vp_strip_odd",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && x<5 && y>=2 && y<10 && x+y>=11 ? 0xff001000 : 0;
        }));
    }
    if (rt) rt->Release();
    if (color) color->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, ID3D11Buffer *cb) {
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr;
    ID3D11RasterizerState *clip=nullptr,*previous=nullptr;
    D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE,TRUE};
    bool ok=check("vp_gs",d->CreateGeometryShader(viewportTriangle40_code,sizeof(viewportTriangle40_code),nullptr,&gs)==S_OK && gs);
    ok &= check("vp_ps",d->CreatePixelShader(viewportColor40_code,sizeof(viewportColor40_code),nullptr,&ps)==S_OK && ps);
    ok &= check("vp_clip",d->CreateRasterizerState(&rd,&clip)==S_OK && clip);
    D3D11_VIEWPORT old[16];
    static const D3D11_VIEWPORT vp[16]={
        {8,8,32,32,.5f,1},{32,8,32,32,0,.5f},
        {},{},{},{},{},{},{},{},{},{},{},{},{},
        {8,24,16,16,0,1}
    };
    RECT saved[16],rects[]={{10,10,13,18},{37,10,42,18}};
    UINT count=16,nr=16;
    c->RSGetState(&previous);
    c->RSGetViewports(&count,old);
    c->RSGetScissorRects(&nr,saved);
    c->RSSetViewports(2,vp);
    c->RSSetScissorRects(2,rects);
    if (ok) {
        c->GSSetShader(gs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        c->RSSetState(nullptr);
        auto draw=[&](UINT index,ID3D11DepthStencilView *depth=nullptr) {
            Params p={index};
            c->UpdateSubresource(cb,0,nullptr,&p,0,0);
            c->OMSetRenderTargets(1,&view,depth);
            c->ClearRenderTargetView(view,samples::black);
            c->Draw(3,0);
        };
        auto blank=[](int,int)->UINT { return 0; };
        auto second=[](int x,int y)->UINT { return x>=26 && y>=2 && x+y<35 ? 0xff100000 : 0; };
        draw(1);
        check("vp_shift",msaa::exact(c,dst,back,second));
        draw(2);
        check("vp_unbound",msaa::exact(c,dst,back,blank));
        draw(16);
        check("vp_fallback",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<11 ? 0xffff0000 : 0;
        }));
        c->RSSetViewports(16,vp);
        draw(15);
        check("vp_last",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=1 && y>=17 && x+y<21 ? 0xffef0000 : 0;
        }));
        c->RSSetViewports(2,vp);
        draw(15);
        check("vp_removed",msaa::exact(c,dst,back,blank));
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        if (check("vp_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5f,0);
            draw(0,ds);
            check("vp_depth_block",msaa::exact(c,dst,back,blank));
            draw(1,ds);
            check("vp_depth_pass",msaa::exact(c,dst,back,second));
        }
        if (ds) ds->Release();
        if (z) z->Release();
        c->RSSetState(clip);
        draw(1);
        check("vp_scissor",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=29 && y>=2 && x+y<35 ? 0xff100000 : 0;
        }));
        c->RSSetScissorRects(1,rects);
        draw(1);
        check("vp_missing_rect",msaa::exact(c,dst,back,blank));
        c->RSSetScissorRects(2,rects);
    }
    if (clip) {
        c->RSSetState(clip);
        combined(d,c,dst,back,cb);
        clip->Release();
    }
    c->RSSetViewports(count,old);
    c->RSSetScissorRects(nr,saved);
    c->RSSetState(previous);
    if (previous) previous->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    check("vp_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
