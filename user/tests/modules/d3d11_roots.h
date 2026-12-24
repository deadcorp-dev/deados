namespace roots {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_root_vs",d->CreateVertexShader(rootVertex40_code,sizeof(rootVertex40_code),&vs)==S_OK && vs);
    check("ten_root_gs",d->CreateGeometryShader(rootGeometry40_code,sizeof(rootGeometry40_code),&gs)==S_OK && gs);
    check("ten_root_ps",d->CreatePixelShader(rootNormal40_code,sizeof(rootNormal40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(rootSample_code,sizeof(rootSample_code),&ps);
    check("ten_root_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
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
    shader("root_ps",rootNormal40_code,[&](auto ps) {
        draw(ps);
        check("root_normal_length",pixels([](int x,int y)->UINT {
            // Round 255*sqrt(p/q) by comparing squared half-byte boundaries.
            auto channel=[](UINT p,UINT q) {
                UINT n=0;
                while (n<255 && (2*n+1)*(2*n+1)*q < 4*255*255*p) ++n;
                return n;
            };
            UINT u=2*x-3,v=2*y-3,r=u*u+v*v;
            return 0xff000000|(channel(u*u,r)<<16)|(channel(v*v,r)<<8)|channel(r,256);
        }));
    });
    shader("root_inverse",rootInverse40_code,[&](auto ps) {
        struct Case { UINT bits[4]; UINT color; };
        static const Case cases[]={
            {{0x3f800000,0x40800000,0x41800000,0x42800000},0xff204080},
            {{0,0x80000000,1,0x80000001},0xff00ff00},
            {{0x3f800000,0x7f800000,0x7fc00000,0xbf800000},0xff000000}
        };
        for (const auto &test:cases) {
            c->UpdateSubresource(cb,0,nullptr,test.bits,0,0);
            draw(ps);
            check("root_inverse_pixels",pixels([&](int,int) { return test.color; }));
        }
    });
    shader("root_clamp",rootClamp40_code,[&](auto ps) {
        const UINT words[]={0xc0800000,0xbf800000,0x42800000,0x7fc00000};
        c->UpdateSubresource(cb,0,nullptr,words,0,0);
        draw(ps);
        check("root_min_max",pixels([](int,int) { return 0x4080bf40u; }));
    });
    shader("root_signed",rootSigned40_code,[&](auto ps) {
        const float values[]={-.015625f,-.25f,-.0625f,-4.f};
        c->UpdateSubresource(cb,0,nullptr,values,0,0);
        draw(ps);
        check("root_negate",pixels([](int,int) { return 0x208040ffu; }));
    });
    shader("root_depth_ps",rootDepth40_code,[&](auto ps) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("root_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            for (int pass=0;pass<3;++pass) {
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.25f+pass*.25f,0);
                draw(ps);
                check("root_depth",pixels([&](int x,int)->UINT {
                    // sqrt(u) < (pass+1)/4 iff 16*u < (pass+1)^2.
                    return 2*x-3 < (pass+1)*(pass+1) ? 0xffffff00 : 0;
                }));
            }
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    });
    shader("root_pixel",pixel40_code,[&](auto ps) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        if (check("root_vs",prev && d->CreateVertexShader(rootVertex40_code,sizeof(rootVertex40_code),
                                                        nullptr,&vs)==S_OK && vs)) {
            c->VSSetShader(vs,nullptr,0);
            draw(ps);
            check("root_vertices",pixels([&](int x,int y)->UINT {
                // Interpolate half the three vertex lengths 1, sqrt(2), sqrt(2).
                float t=(x+y-3)/8.f;
                return UINT(int(127.5f*(1+.41421356f*t)+.5f))*0x01010101;
            }));
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (vs) vs->Release();
        ID3D11GeometryShader *gs=nullptr;
        if (check("root_gs",d->CreateGeometryShader(rootGeometry40_code,sizeof(rootGeometry40_code),
                                                   nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(ps);
            check("root_emit",pixels([&](int x,int y)->UINT {
                float u=(2*x-3)/16.f,v=(2*y-3)/16.f;
                constexpr float k=.70710678f;
                UINT a=UINT(int(255*(1+(k-1)*(u+v))+.5f));
                return (a<<24)|(UINT(int(255*v*k+.5f))<<8)|UINT(int(255*u*k+.5f));
            }));
            c->GSSetShader(nullptr,nullptr,0);
        }
        if (gs) gs->Release();
    });
}

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back) {
    ID3D11PixelShader *ps=nullptr;
    if (check("root_texture",d->CreatePixelShader(rootTexture40_code,sizeof(rootTexture40_code),
                                                  nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("root_texels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            if (!branching::inside(x,y)) return 0;
            const UINT colors[]={0xff00ff00,0xffb400b4,0xffb500b5,0xffffffff};
            return colors[(x-2)/2];
        }));
    }
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("root_sample",d->CreatePixelShader(rootSample_code,sizeof(rootSample_code),
                                                 nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xffff0000,0xffb40000,0xff930000,0xff800000};
        for (UINT i=0;i<4;++i) check("root_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
