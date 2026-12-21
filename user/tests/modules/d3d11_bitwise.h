namespace bitwise {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_bw_vs",d->CreateVertexShader(bwVertex40_code,sizeof(bwVertex40_code),&vs)==S_OK && vs);
    check("ten_bw_gs",d->CreateGeometryShader(bwGeometry40_code,sizeof(bwGeometry40_code),&gs)==S_OK && gs);
    check("ten_bw_ps",d->CreatePixelShader(bwShift40_code,sizeof(bwShift40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(bwSample_code,sizeof(bwSample_code),&ps);
    check("ten_bw_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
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
    // Read one byte of each result per draw so that all 32 bits survive UNORM conversion.
    auto words=[&](const char *name,UINT x,UINT y,UINT z,UINT r,UINT g,UINT b,UINT a) {
        for (UINT shift=0;shift<32;shift+=8) {
            const UINT input[]={x,y,z,shift};
            c->UpdateSubresource(cb,0,nullptr,input,0,0);
            auto byte=[&](UINT v) { return (v>>shift)&255; };
            UINT color=(byte(a)<<24)|(byte(r)<<16)|(byte(g)<<8)|byte(b);
            draw(name,[&](int,int) { return color; });
        }
    };
    shader("bw_shift",bwShift40_code,[&]() {
        static const UINT cases[][3]={
            // Input, count, sign-extended right shift.
            {0xffffffff,0,0xffffffff},{0x80000003,1,0xc0000001},
            {0xfedcba98,8,0xfffedcba},{0x80000000,31,0xffffffff},
            {0x7fffffff,31,0},{0x81234567,32,0x81234567},
            {0x7fc00001,33,0x3fe00000},{0x80000001,0xffffffff,0xffffffff}
        };
        for (const auto &test:cases) {
            UINT x=test[0],k=test[1]&31,z=0x5a0ff0a5;
            words("bw_shift_bytes",x,test[1],z,test[2],x>>k,x<<k,x^z);
        }
    });
    shader("bw_logic",bwLogic40_code,[&]() {
        static const UINT cases[][2]={
            {0,0xffffffff},{0xaaaaaaaa,0x55555555},{0x80000001,0x7fc00001},{0xdeadbeef,0x12345678}
        };
        for (const auto &test:cases) {
            UINT x=test[0],y=test[1];
            words("bw_logic_bytes",x,y,0,x&y,x|y,~x,x^y);
        }
    });
    shader("bw_vector",bwVector40_code,[&]() {
        const UINT input[]={0x7f000000,1,0x7e000000,0x7d000000};
        c->UpdateSubresource(cb,0,nullptr,input,0,0);
        draw("bw_swizzle",[](int,int) { return 0xff408000u; });
    });
    shader("bw_loop",bwLoop40_code,[&]() {
        draw("bw_iterations",[](int x,int y)->UINT {
            auto channel=[](int i) { return i>=6 ? 255 : (255*(2*i+5)+8)/16; };
            return 0xff000000|(channel(x)<<16)|(channel(y)<<8);
        });
    });
    shader("bw_pixel",pixel40_code,[&]() {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        ID3D11GeometryShader *gs=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        bool vertex=check("bw_vs",prev && d->CreateVertexShader(bwVertex40_code,sizeof(bwVertex40_code),
                                                                 nullptr,&vs)==S_OK && vs);
        bool geometry=check("bw_gs",d->CreateGeometryShader(bwGeometry40_code,sizeof(bwGeometry40_code),
                                                             nullptr,&gs)==S_OK && gs);
        if (vertex && geometry) {
            c->VSSetShader(vs,nullptr,0);
            c->GSSetShader(gs,nullptr,0);
            // The GS expands bit 29 to a mask before the PS exchanges R and B.
            draw("bw_emit",[](int x,int y)->UINT {
                UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
                return 0xffff0000|(u<<8)|(255-v);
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
    if (check("bw_sample",d->CreatePixelShader(bwSample_code,sizeof(bwSample_code),
                                                nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xffffff00,0,0xff00ffff,0};
        for (UINT i=0;i<4;++i) check("bw_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
