// Sample zero and one receive half-alpha blue. A later opaque green
// triangle can only pass depth on the two samples they left untouched.
namespace samples {
static const float black[]={0,0,0,0};
static void reads(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11ShaderResourceView *srv,
                  ID3D11RenderTargetView *view, ID3D11Texture2D *dst, ID3D11Texture2D *back) {
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr;
    ID3D11Buffer *pc=nullptr;
    c->VSGetShader(&vs,nullptr,nullptr);
    c->PSGetShader(&ps,nullptr,nullptr);
    c->PSGetConstantBuffers(0,1,&pc);
    ID3D11PixelShader *fixed=nullptr,*offset=nullptr,*info=nullptr;
    ID3D11VertexShader *vertex=nullptr;
    UINT args[]={10,12,2,0};
    auto cb=make_buffer(d,args,sizeof(args),D3D11_BIND_CONSTANT_BUFFER);
    bool ok=check("samples_ps40",d->CreatePixelShader(msRead40_code,sizeof(msRead40_code),nullptr,&fixed)==S_OK && fixed);
    ok &= check("samples_offset",d->CreatePixelShader(msOffset_code,sizeof(msOffset_code),nullptr,&offset)==S_OK && offset);
    ok &= check("samples_info",d->CreatePixelShader(msInfo_code,sizeof(msInfo_code),nullptr,&info)==S_OK && info);
    ok &= check("samples_vertex",d->CreateVertexShader(msVertex_code,sizeof(msVertex_code),nullptr,&vertex)==S_OK && vertex);
    if (ok && check("samples_bindings",cb && vs && ps && pc)) {
        auto draw=[&](ID3D11PixelShader *shader,UINT value) {
            c->ClearRenderTargetView(view,black);
            c->PSSetShader(shader,nullptr,0);
            c->Draw(3,3);
            return msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return x>=2 && y>=2 && x+y<11 ? value : 0;
            });
        };
        c->PSSetShaderResources(3,1,&srv);
        c->PSSetShaderResources(5,1,&srv);
        c->PSSetConstantBuffers(0,1,&cb);
        check("samples_fixed_blue",draw(fixed,0x80ff0000));
        check("samples_offset_green",draw(offset,0xff00ff00));
        check("samples_dimensions",draw(info,0xff403004));
        args[0]=63;
        c->UpdateSubresource(cb,0,nullptr,args,0,0);
        check("samples_oob",draw(offset,0));
        ID3D11ShaderResourceView *empty=nullptr;
        c->PSSetShaderResources(3,1,&empty);
        c->PSSetShaderResources(5,1,&empty);
        check("samples_unbound",draw(fixed,0));
        c->PSSetConstantBuffers(0,1,&pc);
        c->VSSetShaderResources(5,1,&srv);
        c->VSSetShader(vertex,nullptr,0);
        check("samples_vs_green",draw(ps,0xff00ff00));
        c->VSSetShader(vs,nullptr,0);
        c->VSSetShaderResources(5,1,&empty);
        ID3D11GeometryShader *gs=nullptr;
        if (check("gt_ms",d->CreateGeometryShader(gtGeometryMS_code,sizeof(gtGeometryMS_code),
                                                 nullptr,&gs)==S_OK && gs)) {
            c->GSSetShaderResources(5,1,&srv);
            c->GSSetShader(gs,nullptr,0);
            // The restored PS tint halves red after the BGRA swizzle.
            check("gt_ms_green",draw(ps,0xff40ff00));
            c->GSSetShader(nullptr,nullptr,0);
            c->GSSetShaderResources(5,1,&empty);
        }
        if (gs) gs->Release();
    }
    if (cb) cb->Release();
    if (fixed) fixed->Release();
    if (offset) offset->Release();
    if (info) info->Release();
    if (vertex) vertex->Release();
    if (vs) vs->Release();
    if (ps) ps->Release();
    if (pc) pc->Release();
}

static void draws(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst,ID3D11Texture2D *back,const float *orange) {
    UINT flags=0;
    check("samples_support",d->CheckFormatSupport(msaa::color,&flags)==S_OK &&
          (flags&D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD));
    const primitives::Vertex vertices[]={
        {{2.f/32,2.f/32,.25f,1},{1,0,0,.5f}}, {{10.f/32,2.f/32,.25f,1},{1,0,0,.5f}},
        {{2.f/32,10.f/32,.25f,1},{1,0,0,.5f}},
        {{2.f/32,2.f/32,.75f,1},{0,1,0,1}}, {{10.f/32,2.f/32,.75f,1},{0,1,0,1}},
        {{2.f/32,10.f/32,.75f,1},{0,1,0,1}}
    };
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    ID3D11Buffer *prev=nullptr;
    UINT stride,offset,sz=sizeof(vertices[0]),zero=0;
    c->IAGetVertexBuffers(0,1,&prev,&stride,&offset);
    static D3D11_BLEND_DESC blend;
    blend.AlphaToCoverageEnable=TRUE;
    blend.RenderTarget[0].RenderTargetWriteMask=D3D11_COLOR_WRITE_ENABLE_ALL;
    ID3D11BlendState *alpha=nullptr;
    D3D11_TEXTURE2D_DESC t={64,48,1,1,msaa::color,{4,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture2D *target=nullptr,*depth=nullptr;
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    ID3D11DepthStencilView *ds=nullptr;
    bool ok=check("samples_alpha",d->CreateBlendState(&blend,&alpha)==S_OK && alpha);
    ok &= check("samples_color",d->CreateTexture2D(&t,nullptr,&target)==S_OK && target);
    t.Format=DXGI_FORMAT_D24_UNORM_S8_UINT;
    t.BindFlags=D3D11_BIND_DEPTH_STENCIL;
    ok &= check("samples_depth",d->CreateTexture2D(&t,nullptr,&depth)==S_OK && depth &&
                d->CreateDepthStencilView(depth,nullptr,&ds)==S_OK && ds);
    if (ok && check("samples_views",vb && prev && d->CreateRenderTargetView(target,nullptr,&rt)==S_OK && rt &&
                    d->CreateShaderResourceView(target,nullptr,&srv)==S_OK && srv)) {
        D3D11_SHADER_RESOURCE_VIEW_DESC desc={};
        srv->GetDesc(&desc);
        check("samples_desc",desc.ViewDimension==D3D11_SRV_DIMENSION_TEXTURE2DMS && desc.Format==msaa::color);
        check("samples_explicit",d->CreateShaderResourceView(target,&desc,nullptr)==S_FALSE);
        desc.ViewDimension=D3D11_SRV_DIMENSION_TEXTURE2D;
        desc.Texture2D.MipLevels=1;
        check("samples_dimension_error",d->CreateShaderResourceView(target,&desc,nullptr)==E_INVALIDARG);
        c->IASetVertexBuffers(0,1,&vb,&sz,&zero);
        c->OMSetBlendState(alpha,nullptr,~0u);
        c->ClearRenderTargetView(view,black);
        c->Draw(3,0);
        check("samples_dither",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<11 && (x+y)%2==0 ? 0x800000ff : 0;
        }));
        c->OMSetRenderTargets(1,&rt,ds);
        c->ClearRenderTargetView(rt,black);
        c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
        D3D11_QUERY_DESC qd={D3D11_QUERY_OCCLUSION,0};
        ID3D11Query *query=nullptr;
        if (d->CreateQuery(&qd,&query)==S_OK && query) c->Begin(query);
        c->Draw(3,0);
        UINT64 count=0;
        if (query) c->End(query);
        check("samples_occlusion",query && queries::wait(c,query,&count,sizeof(count)) && count==64);
        if (query) query->Release();
        c->ResolveSubresource(back,0,target,0,msaa::color);
        check("samples_alpha_pixels",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x<2 || y<2 || x+y>11 ? 0 : x+y<11 ? 0x40000080 : 0x20000040;
        }));
        c->OMSetBlendState(nullptr,nullptr,~0u);
        c->Draw(3,3);
        c->OMSetRenderTargets(1,&view,nullptr);
        reads(d,c,srv,view,dst,back);
        c->OMSetRenderTargets(1,&rt,ds);
        D3D11_DEPTH_STENCIL_DESC stencil={};
        stencil.StencilEnable=TRUE;
        stencil.StencilReadMask=stencil.StencilWriteMask=255;
        stencil.FrontFace=stencil.BackFace={D3D11_STENCIL_OP_KEEP,D3D11_STENCIL_OP_KEEP,
                                           D3D11_STENCIL_OP_REPLACE,D3D11_COMPARISON_ALWAYS};
        ID3D11DepthStencilState *write=nullptr,*test=nullptr;
        check("samples_stencil_write",d->CreateDepthStencilState(&stencil,&write)==S_OK && write);
        stencil.FrontFace.StencilFunc=stencil.BackFace.StencilFunc=D3D11_COMPARISON_EQUAL;
        check("samples_stencil_test",d->CreateDepthStencilState(&stencil,&test)==S_OK && test);
        c->ClearDepthStencilView(ds,D3D11_CLEAR_STENCIL,1,0);
        c->OMSetDepthStencilState(write,1);
        c->OMSetBlendState(alpha,nullptr,5);
        c->ClearRenderTargetView(rt,black);
        c->Draw(3,0);
        c->ResolveSubresource(back,0,target,0,msaa::color);
        check("samples_mask",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<=11 ? 0x20000040 : 0;
        }));
        c->OMSetBlendState(nullptr,nullptr,~0u);
        c->OMSetDepthStencilState(test,1);
        c->ClearRenderTargetView(rt,black);
        c->Draw(3,3);
        c->ResolveSubresource(back,0,target,0,msaa::color);
        check("samples_stencil",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<=11 ? 0x40004000 : 0;
        }));
        c->OMSetDepthStencilState(nullptr,0);
        if (write) write->Release();
        if (test) test->Release();
        c->OMSetRenderTargets(1,&view,nullptr);
        c->IASetVertexBuffers(0,1,&prev,&stride,&offset);
        c->ClearRenderTargetView(view,orange);
    }
    if (srv) srv->Release();
    if (rt) rt->Release();
    if (ds) ds->Release();
    if (depth) depth->Release();
    if (target) target->Release();
    if (alpha) alpha->Release();
    if (prev) prev->Release();
    if (vb) vb->Release();
    check("samples_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
