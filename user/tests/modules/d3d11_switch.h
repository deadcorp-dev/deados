namespace switches {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_switch_vs",d->CreateVertexShader(switchVertex40_code,sizeof(switchVertex40_code),&vs)==S_OK && vs);
    check("ten_switch_gs",d->CreateGeometryShader(switchGeometry40_code,sizeof(switchGeometry40_code),&gs)==S_OK && gs);
    check("ten_switch_ps",d->CreatePixelShader(switchColor40_code,sizeof(switchColor40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(switchSample_code,sizeof(switchSample_code),&ps);
    check("ten_switch_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    auto draw=[&](ID3D11PixelShader *ps,UINT count=3) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(count,0);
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
    shader("switch_ps",switchColor40_code,[&](auto ps) {
        draw(ps);
        check("switch_labels",pixels([](int x,int)->UINT {
            // The first quad has a positive derivative, the next a negative one.
            const UINT colors[]={0xff004000,0xff404000,0xff800000,0xff400000};
            return x<6 ? colors[x-2] : 0xffff0000;
        }));
    });
    shader("switch_nested",switchNested40_code,[&](auto ps) {
        draw(ps);
        check("switch_signed",pixels([](int x,int y)->UINT {
            if (x==2) return y==2 ? 0xffff0000 : y==3 ? 0xff00ff00 : 0xffffff00;
            return x==3 ? 0xff0000ff : 0xff00ffff;
        }));
    });
    shader("switch_in_loop",switchLoop40_code,[&](auto ps) {
        draw(ps);
        check("switch_break",pixels([](int x,int)->UINT {
            return x==2 ? 0xff00df00 : x<=6 ? 0xffff0000 : 0xff008000;
        }));
    });
    shader("switch_loop_inside",switchLoopInside40_code,[&](auto ps) {
        draw(ps);
        check("switch_loop_break",pixels([](int x,int y)->UINT {
            UINT n=y==2 ? (x<5 ? x-1 : 4) : y==3 ? 4 : 0;
            return 0xff000000|(shader_loops::quarter(n)<<16);
        }));
    });
    shader("switch_clip",switchClip40_code,[&](auto ps) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("switch_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            for (int pass=0;pass<3;++pass) {
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.375f+pass*.25f,0);
                draw(ps);
                check("switch_depth",pixels([&](int x,int y)->UINT {
                    if (x==2) return 0xff00ffff;
                    if (x==3) return pass && y>2 ? 0xffffff00 : 0;
                    return pass==2 ? 0xffff0000 : 0;
                }));
            }
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    });
    shader("switch_bits",switchBits40_code,[&](auto ps) {
        static const UINT cases[][2]={{0x80000000,0xff00ff00},{0xffffffff,0xffffff00},
                                      {1,0xff0000ff},{0,0xffff0000}};
        for (const auto &test:cases) {
            UINT words[]={test[0],0,0,0};
            c->UpdateSubresource(cb,0,nullptr,words,0,0);
            draw(ps);
            check("switch_word",pixels([&](int,int) { return test[1]; }));
        }
        ID3D11GeometryShader *gs=nullptr;
        if (check("switch_gs",d->CreateGeometryShader(switchGeometry40_code,sizeof(switchGeometry40_code),
                                                      nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(ps);
            check("switch_skip",pixels([](int,int) { return 0u; }));
            draw(ps,6);
            check("switch_emit",pixels([](int,int) { return 0xffff0000u; }));
            c->GSSetShader(nullptr,nullptr,0);
        }
        if (gs) gs->Release();
    });
    shader("switch_pixel",pixel40_code,[&](auto ps) {
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        if (check("switch_vs",prev && d->CreateVertexShader(switchVertex40_code,sizeof(switchVertex40_code),
                                                           nullptr,&vs)==S_OK && vs)) {
            const float white[]={1,1,1,1};
            c->UpdateSubresource(cb,0,nullptr,white,0,0);
            c->VSSetShader(vs,nullptr,0);
            draw(ps);
            check("switch_vertices",pixels([](int x,int y)->UINT {
                UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
                return 0xff000000|(u<<16)|(v<<8);
            }));
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (vs) vs->Release();
    });
}

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back,const UINT *pixels) {
    ID3D11PixelShader *ps=nullptr;
    if (check("switch_texture",d->CreatePixelShader(switchTexture40_code,sizeof(switchTexture40_code),
                                                  nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("switch_texels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            if (!branching::inside(x,y)) return 0;
            if (x==2) return 0xff00ffff;
            return x==3 || x==5 ? pixels[(x-2)/2] : 0xffffff00;
        }));
    }
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("switch_sample",d->CreatePixelShader(switchSample_code,sizeof(switchSample_code),
                                                 nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xffff0000,0xff00ff00,0,0xffff0000};
        for (UINT i=0;i<4;++i) check("switch_mask",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
