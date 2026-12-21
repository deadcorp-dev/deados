// The two SDK descriptors and rectangles have the same layout on x64.
namespace raster {
static_assert(sizeof(D3D11_RASTERIZER_DESC) == 40 && offsetof(D3D11_RASTERIZER_DESC, ScissorEnable) == 28);
static_assert(sizeof(D3D10_RASTERIZER_DESC) == 40 && offsetof(D3D10_RASTERIZER_DESC, ScissorEnable) == 28);

template<class Context, class Viewport>
static void arrays(Context *c, Viewport first) {
    Viewport views[] = {first,{5,6,9,13,0,1}};
    RECT clips[] = {{-8,-10,25,30},{4,5,11,15}};
    c->RSSetViewports(2,views);
    c->RSSetScissorRects(2,clips);
    UINT nv = 0, nr = 0;
    c->RSGetViewports(&nv,nullptr);
    c->RSGetScissorRects(&nr,nullptr);
    check("rs_counts",nv == 2 && nr == 2);
    Viewport v[3];
    RECT r[3];
    v[1].Width = 99;
    r[1].left = 99;
    nv = nr = 1;
    c->RSGetViewports(&nv,v);
    c->RSGetScissorRects(&nr,r);
    check("rs_view_one",nv == 1 && v[0].TopLeftX == -3 && v[0].TopLeftY == -2
        && v[0].Width == 11 && v[0].Height == 13 && v[0].MinDepth == .25f && v[0].MaxDepth == .75f
        && v[1].Width == 99);
    check("rs_rect_one",nr == 1 && r[0].left == -8 && r[0].bottom == 30 && r[1].left == 99);
    v[2].Width = 99;
    r[2].left = 99;
    nv = nr = 3;
    c->RSGetViewports(&nv,v);
    c->RSGetScissorRects(&nr,r);
    check("rs_view_extra",nv == 2 && v[1].TopLeftX == 5 && v[1].Width == 9 && !v[2].Width);
    check("rs_rect_extra",nr == 2 && r[1].left == 4 && r[1].bottom == 15 && !r[2].left);
    // An invalid second entry must leave the entire previous array intact.
    views[0].TopLeftX = 1;
    views[1].MinDepth = -1;
    clips[0].left = 1;
    clips[1].right = 0;
    c->RSSetViewports(2,views);
    c->RSSetScissorRects(2,clips);
    nv = nr = 2;
    c->RSGetViewports(&nv,v);
    c->RSGetScissorRects(&nr,r);
    check("rs_invalid_view",nv == 2 && v[0].TopLeftX == -3 && v[1].MinDepth == 0);
    check("rs_invalid_rect",nr == 2 && r[0].left == -8 && r[1].right == 11);
    c->ClearState();
    nv = nr = 2;
    c->RSGetViewports(&nv,v);
    c->RSGetScissorRects(&nr,r);
    check("rs_reset",!nv && !nr && !v[0].Width && !v[1].Width && !r[0].left && !r[1].left);
}

static void bindings(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_RASTERIZER_DESC desc = {D3D11_FILL_SOLID,D3D11_CULL_NONE,TRUE,0,0,0,TRUE,TRUE};
    ID3D11RasterizerState *s = nullptr, *again = nullptr;
    check("rs_validate",d->CreateRasterizerState(&desc,nullptr) == S_FALSE);
    if (!check("rs_create",d->CreateRasterizerState(&desc,&s) == S_OK && s)) return;
    D3D11_RASTERIZER_DESC read;
    s->GetDesc(&read);
    check("rs_desc",read.FillMode == desc.FillMode && read.CullMode == desc.CullMode
        && read.FrontCounterClockwise && read.ScissorEnable && read.DepthClipEnable && !read.DepthBias);
    ID3D11Device *owner = nullptr;
    s->GetDevice(&owner);
    check("rs_owner",owner == d);
    if (owner) owner->Release();
    check("rs_interface",s->QueryInterface(IID_PPV_ARGS(&again)) == S_OK && again == s);
    if (again) again->Release();
    c->RSSetState(s);
    s->Release();
    again = nullptr;
    c->RSGetState(&again);
    check("rs_retained",again && again == s);
    ID3D11RasterizerState *duplicate = nullptr;
    check("rs_reuse",d->CreateRasterizerState(&desc,&duplicate) == S_OK && duplicate == again);
    if (duplicate) duplicate->Release();
    if (again) again->Release();
    desc.CullMode = (D3D11_CULL_MODE)0;
    s = (ID3D11RasterizerState *)1;
    check("rs_bad_cull",d->CreateRasterizerState(&desc,&s) == E_INVALIDARG && !s);
    desc.CullMode = D3D11_CULL_BACK;
    desc.FillMode = (D3D11_FILL_MODE)0;
    check("rs_bad_fill",d->CreateRasterizerState(&desc,&s) == E_INVALIDARG && !s);
    arrays(c,D3D11_VIEWPORT{-3.5f,-2.75f,11.75f,13.2f,.25f,.75f});
    c->RSGetState(&again);
    check("rs_clear_state",!again && d->GetDeviceRemovedReason() == S_OK);
    if (again) again->Release();
}

static void ten(ID3D10Device *d) {
    D3D10_RASTERIZER_DESC desc = {D3D10_FILL_SOLID,D3D10_CULL_FRONT,TRUE,0,0,0,TRUE,TRUE};
    ID3D10RasterizerState *s = nullptr, *bound = nullptr;
    if (!check("ten_rs_create",d->CreateRasterizerState(&desc,&s) == S_OK && s)) return;
    d->RSSetState(s);
    d->RSGetState(&bound);
    check("ten_rs_bound",bound == s);
    if (bound) bound->Release();
    D3D10_RASTERIZER_DESC read;
    s->GetDesc(&read);
    check("ten_rs_desc",read.CullMode == desc.CullMode && read.FrontCounterClockwise && read.ScissorEnable);
    arrays(d,D3D10_VIEWPORT{-3,-2,11,13,.25f,.75f});
    d->RSGetState(&bound);
    check("ten_rs_clear",!bound && d->GetDeviceRemovedReason() == S_OK);
    if (bound) bound->Release();
    s->Release();
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, D3D11_VIEWPORT vp, const float *orange,
                  const float *transform) {
    D3D11_RASTERIZER_DESC desc = {D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE,TRUE};
    auto bind = [&] {
        ID3D11RasterizerState *s = nullptr;
        if (d->CreateRasterizerState(&desc,&s) != S_OK || !s) return false;
        c->RSSetState(s);
        s->Release();
        return true;
    };
    if (!check("rs_scissor",bind())) return;
    RECT clips[] = {{11,13,23,29},{0,0,1,1}};
    D3D11_VIEWPORT views[] = {vp,{0,0,1,1,0,1}};
    c->RSSetViewports(2,views);
    c->RSSetScissorRects(2,clips);
    c->ClearRenderTargetView(view,orange);
    c->DrawIndexed(3,4,0);
    check("rs_reverse_scissor",pixels_match(c,dst,back,true,0,false,false,clips));
    c->RSSetScissorRects(0,nullptr);
    c->ClearRenderTargetView(view,orange);
    c->Draw(3,1);
    check("rs_empty_scissor",pixels_match(c,dst,back,true,0,true));
    desc.ScissorEnable = FALSE;
    desc.CullMode = D3D11_CULL_FRONT;
    check("rs_front_state",bind());
    c->Draw(3,1);
    check("rs_front_culled",pixels_match(c,dst,back,true,0,true));
    c->DrawIndexed(3,4,0);
    check("rs_back_drawn",pixels_match(c,dst,back,true));
    desc.FrontCounterClockwise = TRUE;
    check("rs_ccw_state",bind());
    c->ClearRenderTargetView(view,orange);
    c->DrawIndexed(3,4,0);
    check("rs_ccw_culled",pixels_match(c,dst,back,true,0,true));
    c->RSSetState(nullptr);
    views[0].TopLeftX = -8;
    c->RSSetViewports(1,views);
    c->Draw(3,1);
    check("rs_negative",pixels_match(c,dst,back,true,0,false,false,nullptr,16));
    c->RSSetViewports(0,nullptr);
    c->ClearRenderTargetView(view,orange);
    c->Draw(3,1);
    check("rs_no_view",pixels_match(c,dst,back,true,0,true));
    c->RSSetViewports(1,&vp);
    desc.CullMode = D3D11_CULL_NONE;
    desc.FrontCounterClockwise = FALSE;
    ID3D11Buffer *vc = nullptr;
    c->VSGetConstantBuffers(0,1,&vc);
    if (check("rs_clip_buffer",vc != nullptr)) {
        static const float behind[] = {2,-2,1,1, -1,1,-.5f,0};
        c->UpdateSubresource(vc,0,nullptr,behind,0,0);
        c->Draw(3,1);
        check("rs_near_clip",pixels_match(c,dst,back,true,0,true));
        desc.DepthClipEnable = FALSE;
        check("rs_clip_state",bind());
        c->Draw(3,1);
        check("rs_no_depth_clip",pixels_match(c,dst,back,true));
        c->UpdateSubresource(vc,0,nullptr,transform,0,0);
        vc->Release();
        desc.DepthClipEnable = TRUE;
    }

    D3D11_TEXTURE2D_DESC t = {64,48,1,1,DXGI_FORMAT_D24_UNORM_S8_UINT,{1,0},
                             D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
    ID3D11Texture2D *depth = nullptr;
    ID3D11DepthStencilView *dsv = nullptr;
    if (check("rs_d24",d->CreateTexture2D(&t,nullptr,&depth) == S_OK
        && d->CreateDepthStencilView(depth,nullptr,&dsv) == S_OK && dsv)) {
        c->OMSetRenderTargets(1,&view,dsv);
        c->ClearRenderTargetView(view,orange);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL,.25f,0);
        desc.DepthBias = 1 << 23;
        check("rs_bias_state",bind());
        c->Draw(3,1);
        check("rs_bias",pixels_match(c,dst,back,true,0,true));
        desc.DepthBiasClamp = .125f;
        check("rs_clamp_state",bind());
        c->Draw(3,1);
        check("rs_bias_clamp",pixels_match(c,dst,back,true));

        D3D11_DEPTH_STENCIL_DESC ds = {};
        ds.StencilEnable = TRUE;
        ds.StencilReadMask = ds.StencilWriteMask = 255;
        ds.FrontFace = {D3D11_STENCIL_OP_KEEP,D3D11_STENCIL_OP_KEEP,D3D11_STENCIL_OP_KEEP,D3D11_COMPARISON_NEVER};
        ds.BackFace = ds.FrontFace;
        ds.BackFace.StencilFunc = D3D11_COMPARISON_ALWAYS;
        ID3D11DepthStencilState *state = nullptr;
        if (check("rs_stencil",d->CreateDepthStencilState(&ds,&state) == S_OK && state)) {
            c->ClearRenderTargetView(view,orange);
            c->OMSetDepthStencilState(state,0);
            c->Draw(3,1);
            check("rs_stencil_front",pixels_match(c,dst,back,true,0,true));
            c->DrawIndexed(3,4,0);
            check("rs_stencil_back",pixels_match(c,dst,back,true));
            c->OMSetDepthStencilState(nullptr,0);
            state->Release();
        }
        c->OMSetRenderTargets(1,&view,nullptr);
        dsv->Release();
    }
    if (depth) depth->Release();
    depth = nullptr;
    dsv = nullptr;
    t.Format = DXGI_FORMAT_D32_FLOAT;
    if (check("rs_d32",d->CreateTexture2D(&t,nullptr,&depth) == S_OK
        && d->CreateDepthStencilView(depth,nullptr,&dsv) == S_OK && dsv)) {
        c->OMSetRenderTargets(1,&view,dsv);
        c->ClearRenderTargetView(view,orange);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,.625f,0);
        views[0] = vp;
        views[0].MinDepth = .5f;
        c->RSSetViewports(1,views);
        desc.DepthBias = 1 << 22;
        desc.DepthBiasClamp = 0;
        check("rs_float_bias_state",bind());
        c->Draw(3,1);
        check("rs_float_bias",pixels_match(c,dst,back,true,0,true));
        c->RSSetState(nullptr);
        c->Draw(3,1);
        check("rs_float_unbiased",pixels_match(c,dst,back,true));
        c->RSSetViewports(1,&vp);
        // A depth change of 0.5 over 32 pixels gives a bias of 0.75
        // at scale 48. All samples pass without bias and fail with it.
        static const float ramp[][8] = {
            {0,0,0,1, 1,0,0,1}, {1,0,.5f,1, 0,1,0,1}, {0,1,0,1, 0,0,1,1},
        };
        auto tilted = make_buffer(d,ramp,sizeof(ramp),D3D11_BIND_VERTEX_BUFFER);
        ID3D11Buffer *previous = nullptr;
        UINT stride = 0, offset = 0;
        c->IAGetVertexBuffers(0,1,&previous,&stride,&offset);
        if (check("rs_slope_buffers",tilted && previous && stride == sizeof(ramp[0]) && !offset)) {
            c->IASetVertexBuffers(0,1,&tilted,&stride,&offset);
            c->ClearRenderTargetView(view,orange);
            c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,.625f,0);
            desc.DepthBias = 0;
            desc.SlopeScaledDepthBias = 48;
            check("rs_slope_state",bind());
            c->Draw(3,0);
            check("rs_slope",pixels_match(c,dst,back,true,0,true));
            c->RSSetState(nullptr);
            c->Draw(3,0);
            check("rs_slope_unbiased",pixels_match(c,dst,back,true));
            c->IASetVertexBuffers(0,1,&previous,&stride,&offset);
        }
        if (tilted) tilted->Release();
        if (previous) previous->Release();
        c->OMSetRenderTargets(1,&view,nullptr);
        dsv->Release();
    }
    if (depth) depth->Release();
    c->RSSetState(nullptr);
    c->ClearRenderTargetView(view,orange);
    check("rs_healthy",d->GetDeviceRemovedReason() == S_OK);
}
}
