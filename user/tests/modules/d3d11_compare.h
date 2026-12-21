namespace comparison {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_cmp_vs",d->CreateVertexShader(cmpVertex40_code,sizeof(cmpVertex40_code),&vs)==S_OK && vs);
    check("ten_cmp_gs",d->CreateGeometryShader(cmpGeometry40_code,sizeof(cmpGeometry40_code),&gs)==S_OK && gs);
    check("ten_cmp_ps",d->CreatePixelShader(cmpPairs40_code,sizeof(cmpPairs40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(cmpSample_code,sizeof(cmpSample_code),&ps);
    check("ten_cmp_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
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
    shader("cmp_pairs",cmpPairs40_code,[&](auto ps) {
        // RGBA record EQ, NE, LT and GE for the same pair of source words.
        constexpr UINT equal=0xffff0000,less=0x0000ffff,greater=0xff00ff00,unordered=0x0000ff00;
        static const UINT cases[][3]={
            {0,0x80000000,equal},{0x007fffff,0x807fffff,equal},
            {0x00800000,1,greater},{0x80800000,0x80000001,less},
            {0x3f800000,0x3f800000,equal},{0x3f800000,0x3f800001,less},
            {0x7f800000,0x7f800000,equal},{0xff800000,0x7f800000,less},
            {0x7f800000,0x7f7fffff,greater},{0x7fc00001,0,unordered},
            {0,0xffc00001,unordered},{0x7fc00001,0x7fc00001,unordered}
        };
        for (const auto &test:cases) {
            UINT words[]={test[0],test[1],0,0};
            c->UpdateSubresource(cb,0,nullptr,words,0,0);
            draw(ps);
            check("cmp_results",pixels([&](int,int) { return test[2]; }));
        }
    });
    shader("cmp_vector",cmpVector40_code,[&](auto ps) {
        const float values[]={-1,-2,2,1};
        c->UpdateSubresource(cb,0,nullptr,values,0,0);
        draw(ps);
        check("cmp_select",pixels([](int,int) { return 0x40408080u; }));
    });
    shader("cmp_gate",cmpGate40_code,[&](auto ps) {
        draw(ps);
        check("cmp_branch",pixels([](int x,int y)->UINT {
            return x==y ? 0xffff0000 : 0xff00ff00;
        }));
    });
    shader("cmp_depth_ps",cmpClip40_code,[&](auto ps) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("cmp_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            for (int pass=0;pass<2;++pass) {
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5f*(1+pass),0);
                draw(ps);
                check("cmp_depth",pixels([&](int x,int y)->UINT {
                    return x==y && (pass || x!=3) ? 0xffffff00 : 0;
                }));
            }
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    });
    shader("cmp_pixel",pixel40_code,[&](auto ps) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        if (check("cmp_vs",prev && d->CreateVertexShader(cmpVertex40_code,sizeof(cmpVertex40_code),
                                                        nullptr,&vs)==S_OK && vs)) {
            c->VSSetShader(vs,nullptr,0);
            draw(ps);
            check("cmp_vertices",pixels([&](int x,int y)->UINT {
                return 0xff408000|((255*(16+3*(2*x-3))+32)/64);
            }));
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (vs) vs->Release();
        ID3D11GeometryShader *gs=nullptr;
        if (check("cmp_gs",d->CreateGeometryShader(cmpGeometry40_code,sizeof(cmpGeometry40_code),
                                                   nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(ps);
            check("cmp_emit",pixels([&](int x,int y)->UINT {
                UINT u=(255*(2*x-3)+8)/16;
                return 0xff000000|(u<<8)|(255-u);
            }));
            c->GSSetShader(nullptr,nullptr,0);
        }
        if (gs) gs->Release();
    });
}

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back,const UINT *pixels) {
    ID3D11PixelShader *ps=nullptr;
    if (check("cmp_texture",d->CreatePixelShader(cmpTexture40_code,sizeof(cmpTexture40_code),
                                                  nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("cmp_texels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            if (!branching::inside(x,y)) return 0;
            UINT i=(x-2)/2;
            return i==1 || i==3 ? 0xff00ffff : pixels[i];
        }));
    }
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("cmp_sample",d->CreatePixelShader(cmpSample_code,sizeof(cmpSample_code),
                                                 nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xff00ff00,0xffffff00,0,0xff00ffff};
        for (UINT i=0;i<4;++i) check("cmp_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
