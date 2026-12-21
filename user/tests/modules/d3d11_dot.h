namespace dots {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_dot_vs",d->CreateVertexShader(dotVertex40_code,sizeof(dotVertex40_code),&vs)==S_OK && vs);
    check("ten_dot_gs",d->CreateGeometryShader(dotGeometry40_code,sizeof(dotGeometry40_code),&gs)==S_OK && gs);
    check("ten_dot_ps",d->CreatePixelShader(dotColor40_code,sizeof(dotColor40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(dotSample_code,sizeof(dotSample_code),&ps);
    check("ten_dot_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    auto draw=[&](ID3D11PixelShader *ps) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
    };
    auto pixels=[&](auto expected) {
        return msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            return branching::inside(x,y) ? expected(x,y) : 0;
        });
    };
    auto shader=[&](const char *name,const auto &code,auto run) {
        ID3D11PixelShader *ps=nullptr;
        if (check(name,d->CreatePixelShader(code,sizeof(code),nullptr,&ps)==S_OK && ps)) run(ps);
        if (ps) ps->Release();
    };
    auto unorm=[](UINT n) { return (255*n+64)/128; };
    shader("dot_ps",dotColor40_code,[&](auto ps) {
        draw(ps);
        check("dot_rgb",pixels([&](int x,int y)->UINT {
            UINT u=2*x-3,v=2*y-3;
            return 0xff000000|(unorm(4*u+2*v)<<16)|(unorm(32+4*v+u)<<8)|unorm(16+v+2*u);
        }));
    });
    shader("dot_lighting",dotLighting40_code,[&](auto ps) {
        struct Case { float weights[4]; UINT color; };
        static const Case cases[]={
            {{-.25f,-.5f,.5f,-1},0xff606000},{{1,.5f,-1,-.25f},0xffff0030},
            {{0,1,0,3},0xff00ff00},{{-1,2,-1,-.5f},0xffff00ff},
            {{-.25f,.5f,-.5f,.75f},0xff604030}
        };
        for (const auto &test:cases) {
            c->UpdateSubresource(cb,0,nullptr,test.weights,0,0);
            draw(ps);
            check("dot_saturate",pixels([&](int,int) { return test.color; }));
        }
        const UINT words[]={0x7fc00000,0,0,0x3f800000};
        c->UpdateSubresource(cb,0,nullptr,words,0,0);
        draw(ps);
        check("dot_nan",pixels([](int,int) { return 0xff008000u; }));
    });
    shader("dot_depth_ps",dotDepth40_code,[&](auto ps) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("dot_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            for (int pass=0;pass<3;++pass) {
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.25f+pass*.125f,0);
                draw(ps);
                check("dot_depth",pixels([&](int x,int y)->UINT {
                    int depth=8+2*(2*x-3)+(2*y-3);
                    return depth<16+pass*8 ? 0xffffff00 : 0;
                }));
            }
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    });
    shader("dot_pixel",pixel40_code,[&](auto ps) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        if (check("dot_vs",prev && d->CreateVertexShader(dotVertex40_code,sizeof(dotVertex40_code),
                                                        nullptr,&vs)==S_OK && vs)) {
            c->VSSetShader(vs,nullptr,0);
            draw(ps);
            check("dot_vertices",pixels([&](int x,int y)->UINT {
                return unorm(16+4*(2*x-3)+2*(2*y-3))*0x01010101;
            }));
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (vs) vs->Release();
        ID3D11GeometryShader *gs=nullptr;
        if (check("dot_gs",d->CreateGeometryShader(dotGeometry40_code,sizeof(dotGeometry40_code),
                                                   nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(ps);
            check("dot_emit",pixels([&](int x,int y)->UINT {
                return unorm(16+2*(2*x-3)+(2*y-3))*0x01010101;
            }));
            c->GSSetShader(nullptr,nullptr,0);
        }
        if (gs) gs->Release();
    });
}

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back) {
    ID3D11PixelShader *ps=nullptr;
    if (check("dot_texture",d->CreatePixelShader(dotTexture40_code,sizeof(dotTexture40_code),
                                                  nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("dot_texels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            if (!branching::inside(x,y)) return 0;
            const UINT colors[]={0xff800080,0xff407f40,0xff208020,0xff9fff9f};
            return colors[(x-2)/2];
        }));
    }
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("dot_sample",d->CreatePixelShader(dotSample_code,sizeof(dotSample_code),
                                                 nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xff200000,0xff600000,0xff9f0000,0xffdf0000};
        for (UINT i=0;i<4;++i) check("dot_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
