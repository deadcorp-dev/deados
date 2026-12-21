namespace transcendental {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_tr_vs",d->CreateVertexShader(trVertex40_code,sizeof(trVertex40_code),&vs)==S_OK && vs);
    check("ten_tr_gs",d->CreateGeometryShader(trGeometry40_code,sizeof(trGeometry40_code),&gs)==S_OK && gs);
    check("ten_tr_ps",d->CreatePixelShader(trPair40_code,sizeof(trPair40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(trSample_code,sizeof(trSample_code),&ps);
    check("ten_tr_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    auto shader=[&](const char *name,const auto &code,auto run) {
        ID3D11PixelShader *ps=nullptr;
        if (check(name,d->CreatePixelShader(code,sizeof(code),nullptr,&ps)==S_OK && ps)) {
            c->PSSetShader(ps,nullptr,0);
            run();
        }
        if (ps) ps->Release();
    };
    auto draw=[&](const char *name,auto expected) {
        c->ClearRenderTargetView(view,samples::black);
        c->Draw(3,0);
        check(name,msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            return branching::inside(x,y) ? expected(x,y) : 0;
        }));
    };
    auto uniform=[&](const char *name,const auto &code,float x,float y,float z,float w,UINT color) {
        shader(name,code,[&]() {
            const float values[]={x,y,z,w};
            c->UpdateSubresource(cb,0,nullptr,values,0,0);
            draw("tr_color",[&](int,int) { return color; });
        });
    };
    uniform("tr_exp",trExp40_code,-1.25f,-2,-3,-5,0x086b4020u);
    uniform("tr_log",trLog40_code,1,1.25f,1.5f,2,0xff005295u);
    uniform("tr_sin",trSin40_code,-1,.25f,.5f,1,0xd7003f7au);
    uniform("tr_cos",trCos40_code,-1,.25f,.5f,1,0x8a8af7e0u);
    uniform("tr_pair",trPair40_code,-1,.5f,1,2.5f,0x0f007b8eu);
    uniform("tr_modifiers",trMods40_code,-2,-4,-.75f,1,0x8a40ffaeu);
    shader("tr_power",trPower40_code,[&]() {
        draw("tr_curve",[](int x,int y)->UINT {
            // Round 255*((i+.5)/8)^1.5 for the eight pixel centers.
            static const UINT values[]={4,21,45,74,108,145,187,231};
            return 0xff000000|(values[x-2]<<16)|(values[y-2]<<8);
        });
    });
    shader("tr_depth",trDepth40_code,[&]() {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("tr_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5f,0);
            draw("tr_depth_pixels",[](int x,int)->UINT { return x<6 ? 0xffffff00 : 0; });
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    });
    shader("tr_pixel",pixel40_code,[&]() {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        ID3D11GeometryShader *gs=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        bool vertex=check("tr_vs",prev && d->CreateVertexShader(trVertex40_code,sizeof(trVertex40_code),
                                                                 nullptr,&vs)==S_OK && vs);
        bool geometry=check("tr_gs",d->CreateGeometryShader(trGeometry40_code,sizeof(trGeometry40_code),
                                                             nullptr,&gs)==S_OK && gs);
        if (vertex && geometry) {
            c->VSSetShader(vs,nullptr,0);
            c->GSSetShader(gs,nullptr,0);
            // The GS takes log2 of the swapped vertex powers before the PS exchanges R and B.
            draw("tr_emit",[](int x,int y)->UINT {
                UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
                return 0xff000000|(u<<8)|v;
            });
            c->GSSetShader(nullptr,nullptr,0);
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (gs) gs->Release();
        if (vs) vs->Release();
    });
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("tr_sample",d->CreatePixelShader(trSample_code,sizeof(trSample_code),
                                                nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xff00ff00,0xffd78a00,0xffe80000,0xff240000};
        for (UINT i=0;i<4;++i) check("tr_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
