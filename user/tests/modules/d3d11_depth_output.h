// The first triangle in the frequency fixture has rasterized depth 1/4.
// Read the raw depth and stencil bits as well as color and occlusion.
namespace depth_output {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10PixelShader *ps=nullptr;
    HRESULT hr=d->CreatePixelShader(writeDepth40_code,sizeof(writeDepth40_code),&ps);
    check("ten_odepth_only",hr==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(rampDepth40_code,sizeof(rampDepth40_code),&ps);
    check("ten_odepth_ramp",hr==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(sampleDepth_code,sizeof(sampleDepth_code),&ps);
    check("ten_odepth_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static bool inside(int x,int y) {
    return x>=2 && y>=2 && x+y<11;
}

static void params(ID3D11DeviceContext *c,ID3D11Buffer *cb,float z,UINT mask=0) {
    struct Params { float z,slope,bias; UINT mask; };
    const Params p={z,.125f,-1.25f,mask};
    c->UpdateSubresource(cb,0,nullptr,&p,0,0);
}

struct Shaders {
    ID3D11PixelShader *only=nullptr,*color=nullptr,*ramp=nullptr,*sample=nullptr,*masked=nullptr;

    template<class Create> bool init(Create create) {
        bool ok=check("odepth_only",create(writeDepth40_code,sizeof(writeDepth40_code),&only));
        ok &= check("odepth_color",create(colorDepth40_code,sizeof(colorDepth40_code),&color));
        ok &= check("odepth_ramp",create(rampDepth40_code,sizeof(rampDepth40_code),&ramp));
        ok &= check("odepth_sample",create(sampleDepth_code,sizeof(sampleDepth_code),&sample));
        ok &= check("odepth_masked",create(maskedDepth_code,sizeof(maskedDepth_code),&masked));
        return ok;
    }

    ~Shaders() {
        if (only) only->Release();
        if (color) color->Release();
        if (ramp) ramp->Release();
        if (sample) sample->Release();
        if (masked) masked->Release();
    }

    void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
        auto pixels=[&](UINT rgba) {
            return msaa::exact(c,dst,back,[&](int x,int y)->UINT { return inside(x,y) ? rgba : 0; });
        };
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(color,nullptr,0);
        params(c,cb,.875f);
        c->Draw(3,0);
        check("odepth_no_dsv",pixels(0x00ff0000));
        for (int stencil=0;stencil<2;++stencil) {
            D3D11_TEXTURE2D_DESC t={64,48,1,1,stencil ? DXGI_FORMAT_R24G8_TYPELESS : DXGI_FORMAT_R32_TYPELESS,
                                    {1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
            D3D11_DEPTH_STENCIL_VIEW_DESC v={stencil ? DXGI_FORMAT_D24_UNORM_S8_UINT : DXGI_FORMAT_D32_FLOAT,
                                             D3D11_DSV_DIMENSION_TEXTURE2D};
            ID3D11Texture2D *z=nullptr,*read=nullptr;
            ID3D11DepthStencilView *ds=nullptr;
            bool ok=check("odepth_view",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                          d->CreateDepthStencilView(z,&v,&ds)==S_OK && ds);
            t.Usage=D3D11_USAGE_STAGING;
            t.BindFlags=0;
            t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
            ok &= check("odepth_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
            if (ok) {
                auto draw=[&](ID3D11PixelShader *ps,float clear,float value) {
                    c->OMSetRenderTargets(ps==only ? 0 : 1,ps==only ? nullptr : &view,ds);
                    c->ClearRenderTargetView(view,samples::black);
                    c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH|(stencil ? D3D11_CLEAR_STENCIL : 0),clear,0x33);
                    params(c,cb,value);
                    c->PSSetShader(ps,nullptr,0);
                    c->Draw(3,0);
                    c->OMSetRenderTargets(1,&view,nullptr);
                };
                auto stored=[&](UINT written,UINT clear) {
                    return msaa::exact(c,read,z,[&](int x,int y)->UINT {
                        return inside(x,y) ? written : clear;
                    });
                };
                UINT eighth=stencil ? 0x33200000 : 0x3e000000;
                UINT quarter=stencil ? 0x33400000 : 0x3e800000;
                UINT half=stencil ? 0x33800000 : 0x3f000000;
                UINT full=stencil ? 0x33ffffff : 0x3f800000;
                draw(only,1,.125f);
                check("odepth_no_rtv",stored(eighth,full));
                draw(color,.25f,.125f);
                check("odepth_late_pass",pixels(0x00ff0000) && stored(eighth,quarter));
                draw(color,.5f,.75f);
                check("odepth_late_fail",pixels(0) && stored(half,half));
                D3D11_DEPTH_STENCIL_DESC depth={};
                depth.DepthEnable=TRUE;
                depth.DepthFunc=D3D11_COMPARISON_LESS;
                depth.DepthWriteMask=D3D11_DEPTH_WRITE_MASK_ZERO;
                ID3D11DepthStencilState *state=nullptr;
                if (check("odepth_readonly",d->CreateDepthStencilState(&depth,&state)==S_OK && state)) {
                    c->OMSetDepthStencilState(state,0);
                    draw(color,.25f,.125f);
                    check("odepth_no_write",pixels(0x00ff0000) && stored(quarter,quarter));
                    c->OMSetDepthStencilState(nullptr,0);
                }
                if (state) state->Release();
                if (stencil) {
                    depth.StencilEnable=TRUE;
                    depth.StencilReadMask=depth.StencilWriteMask=255;
                    depth.FrontFace={D3D11_STENCIL_OP_KEEP,D3D11_STENCIL_OP_INCR_SAT,
                                     D3D11_STENCIL_OP_REPLACE,D3D11_COMPARISON_ALWAYS};
                    depth.BackFace=depth.FrontFace;
                    state=nullptr;
                    if (check("odepth_stencil",d->CreateDepthStencilState(&depth,&state)==S_OK && state)) {
                        c->OMSetDepthStencilState(state,0x87);
                        draw(color,.5f,.75f);
                        check("odepth_zfail",stored(0x34800000,half));
                        draw(color,.25f,.125f);
                        check("odepth_zpass",stored(0x87400000,quarter));
                        c->OMSetDepthStencilState(nullptr,0);
                    }
                    if (state) state->Release();
                } else {
                    D3D11_VIEWPORT vp={8,8,32,32,.25f,.75f};
                    c->RSSetViewports(1,&vp);
                    draw(only,1,-1);
                    check("odepth_min",stored(quarter,full));
                    draw(only,1,2);
                    check("odepth_max",stored(0x3f400000,full));
                    draw(only,1,.625f);
                    check("odepth_no_rescale",stored(0x3f200000,full));
                    vp.MinDepth=0;
                    vp.MaxDepth=1;
                    c->RSSetViewports(1,&vp);
                    D3D11_QUERY_DESC qd={D3D11_QUERY_OCCLUSION,0};
                    ID3D11Query *q=nullptr;
                    if (check("odepth_query",d->CreateQuery(&qd,&q)==S_OK && q)) {
                        c->Begin(q);
                        draw(ramp,.5f,0);
                        c->End(q);
                        UINT64 count=0;
                        check("odepth_count",queries::wait(c,q,&count,sizeof(count)) && count==22);
                        check("odepth_ramp_pixels",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                            return inside(x,y) && x<6 ? 0xff00ff00 : 0;
                        }));
                        check("odepth_ramp_z",msaa::exact(c,read,z,[](int x,int y)->UINT {
                            const UINT bits[]={0x3d800000,0x3e400000,0x3ea00000,0x3ee00000};
                            return inside(x,y) && x<6 ? bits[x-2] : 0x3f000000;
                        }));
                    }
                    if (q) q->Release();
                }
            }
            if (ds) ds->Release();
            if (z) z->Release();
            if (read) read->Release();
        }
    }

    template<class Read> void multisample(ID3D11DeviceContext *c,ID3D11RenderTargetView *rt,
                                         ID3D11DepthStencilView *ds,ID3D11Buffer *cb,
                                         ID3D11BlendState *alpha,ID3D11PixelShader *id,Read read) {
        auto draw=[&](ID3D11PixelShader *ps,ID3D11BlendState *blend=nullptr,UINT mask=~0u) {
            c->OMSetRenderTargets(1,&rt,ds);
            c->ClearRenderTargetView(rt,samples::black);
            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5f,0);
            params(c,cb,.125f,0xb);
            c->OMSetBlendState(blend,nullptr,mask);
            c->PSSetShader(ps,nullptr,0);
            c->Draw(3,0);
            c->OMSetBlendState(nullptr,nullptr,~0u);
            // The follow-up draw at 1/4 reveals which samples stored depth.
            c->PSSetShader(id,nullptr,0);
            c->Draw(3,0);
        };
        auto number=[](UINT i) { return 0xff000000|(((255*i+8)/16)<<16); };
        draw(sample);
        for (UINT i=0;i<4;++i)
            check("odepth_per_sample",read(i,i<2 ? 0xff0000ff : number(i)));
        draw(color);
        for (UINT i=0;i<4;++i)
            check("odepth_broadcast",read(i,0x00ff0000));
        draw(color,alpha);
        for (UINT i=0;i<4;++i)
            check("odepth_alpha",read(i,number(i)));
        draw(masked,alpha,7);
        for (UINT i=0;i<4;++i)
            check("odepth_mask",read(i,i<2 ? 0x0000ff00 : number(i)));
    }
};
}
