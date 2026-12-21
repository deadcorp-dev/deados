namespace fractional {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_frac_vs",d->CreateVertexShader(fracVertex40_code,sizeof(fracVertex40_code),&vs)==S_OK && vs);
    check("ten_frac_gs",d->CreateGeometryShader(fracGeometry40_code,sizeof(fracGeometry40_code),&gs)==S_OK && gs);
    check("ten_frac_ps",d->CreatePixelShader(fracModes40_code,sizeof(fracModes40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(fracSample_code,sizeof(fracSample_code),&ps);
    check("ten_frac_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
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
    auto unorm=[](UINT n) { return (255*n+32)/64; };
    shader("frac_modes",fracModes40_code,[&](auto ps) {
        // Encode signed integer results in [-4,4] as UNORM color channels.
        struct Case { float input[4]; UINT color; };
        static const Case cases[]={
            {{-3.5f,-1.25f,1.25f,-2.75f},0x400040bf},
            {{2.5f,1.75f,-1.75f,.875f},0x80bf9f60},
            {{3.5f,-2.25f,2.25f,1.75f},0x9fff20df},
            {{-2.5f,-1,1,-.5f},0x8040609f},
            {{.5f,-.5f,.5f,-1.5f},0x6080609f}
        };
        for (const auto &test:cases) {
            c->UpdateSubresource(cb,0,nullptr,test.input,0,0);
            draw(ps);
            check("frac_round",pixels([&](int,int) { return test.color; }));
        }
    });
    shader("frac_wrap",fracWrap40_code,[&](auto ps) {
        draw(ps);
        check("frac_signed",pixels([&](int x,int y)->UINT {
            UINT r=(16*(2*x-3))%64,g=(8*(2*y-3))%64;
            return (unorm(64-r)<<24)|(unorm(r)<<16)|(unorm(g)<<8)|unorm(64-g);
        }));
    });
    shader("frac_mirror",fracMirror40_code,[&](auto ps) {
        const float values[]={-.25f,.875f,-1.375f,2};
        c->UpdateSubresource(cb,0,nullptr,values,0,0);
        draw(ps);
        check("frac_neg_abs",pixels([](int,int) { return 0xbf009f20u; }));
    });
    shader("frac_depth_ps",fracDepth40_code,[&](auto ps) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("frac_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            for (int pass=0;pass<3;++pass) {
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.25f*(1<<pass),0);
                draw(ps);
                check("frac_depth",pixels([&](int x,int)->UINT {
                    // Alternating .75 and .25, with a strict LESS depth test.
                    return pass==2 || (pass==1 && (x&1)) ? 0xffffff00 : 0;
                }));
            }
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    });
    shader("frac_pixel",pixel40_code,[&](auto ps) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        if (check("frac_vs",prev && d->CreateVertexShader(fracVertex40_code,sizeof(fracVertex40_code),
                                                        nullptr,&vs)==S_OK && vs)) {
            c->VSSetShader(vs,nullptr,0);
            draw(ps);
            check("frac_vertices",pixels([&](int x,int y)->UINT {
                return 0x20000000|(unorm(2*(2*y-3))<<8)|unorm(3*(2*x-3));
            }));
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (vs) vs->Release();
        ID3D11GeometryShader *gs=nullptr;
        if (check("frac_gs",d->CreateGeometryShader(fracGeometry40_code,sizeof(fracGeometry40_code),
                                                   nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(ps);
            check("frac_emit",pixels([&](int x,int y)->UINT {
                return 0xffff0000|(unorm(4*(2*x-3))<<8)|unorm(4*(2*y-3));
            }));
            c->GSSetShader(nullptr,nullptr,0);
        }
        if (gs) gs->Release();
    });
}

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back,const UINT *pixels) {
    ID3D11PixelShader *ps=nullptr;
    if (check("frac_texture",d->CreatePixelShader(fracTexture40_code,sizeof(fracTexture40_code),
                                                  nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("frac_texels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            if (!branching::inside(x,y)) return 0;
            return pixels[x&3];
        }));
    }
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("frac_sample",d->CreatePixelShader(fracSample_code,sizeof(fracSample_code),
                                                 nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xff000000,0xff9f0000,0xff400000,0xffdf0000};
        for (UINT i=0;i<4;++i) check("frac_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
