namespace bitwise {
template<class V,class G,class P,class S>
static void create(ID3D10Device *d,bool newer,const V &vertex,const G &geometry,
                   const P &pixel,const S &sample,const char *vsName,const char *gsName,
                   const char *psName,const char *sampleName) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check(vsName,d->CreateVertexShader(vertex,sizeof(vertex),&vs)==S_OK && vs);
    check(gsName,d->CreateGeometryShader(geometry,sizeof(geometry),&gs)==S_OK && gs);
    check(psName,d->CreatePixelShader(pixel,sizeof(pixel),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(sample,sizeof(sample),&ps);
    check(sampleName,newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static void ten(ID3D10Device *d,bool newer) {
    create(d,newer,bwVertex40_code,bwGeometry40_code,bwShift40_code,bwSample_code,
           "ten_bw_vs","ten_bw_gs","ten_bw_ps","ten_bw_sample");
    create(d,newer,imVertex40_code,imGeometry40_code,imProducts40_code,imSample_code,
           "ten_im_vs","ten_im_gs","ten_im_ps","ten_im_sample");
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
    static const UINT pairs[][2]={
        {0,0},{1,0},{0x80000000,0xffffffff},{0x7fffffff,0x80000000},
        {0xffffffff,0xfffffffe},{0x7fc00001,0x12345678},{0x10001,0x10001}
    };
    shader("im_products",imProducts40_code,[&]() {
        for (const auto &pair:pairs) {
            UINT x=pair[0],y=pair[1],z=0xabcd0123;
            words("im_product_bytes",x,y,z,x*y,x*z+y,z-x*y,0u-x);
        }
    });
    shader("im_bounds",imBounds40_code,[&]() {
        for (const auto &pair:pairs) {
            UINT x=pair[0],y=pair[1];
            bool less=(x^0x80000000u)<(y^0x80000000u);
            words("im_bound_bytes",x,y,0,less?x:y,less?y:x,x<y?x:y,x<y?y:x);
        }
    });
    shader("im_divide",imDivide40_code,[&]() {
        for (const auto &pair:pairs) {
            UINT x=pair[0],y=pair[1];
            words("im_divide_bytes",x,y,0,y?x/y:~0u,y?x%y:~0u,x?y/x:~0u,x?y%x:~0u);
        }
    });
    shader("im_vector",imVector40_code,[&]() {
        const UINT input[]={1,1,0x3f000000,0x3f800000};
        c->UpdateSubresource(cb,0,nullptr,input,0,0);
        draw("im_swizzle",[](int,int) { return 0xffff8080u; });
    });
    shader("bw_vector",bwVector40_code,[&]() {
        const UINT input[]={0x7f000000,1,0x7e000000,0x7d000000};
        c->UpdateSubresource(cb,0,nullptr,input,0,0);
        draw("bw_swizzle",[](int,int) { return 0xff408000u; });
    });
    auto fourIterations=[](int x,int y)->UINT {
        auto channel=[](int i) { return i>=6 ? 255 : (255*(2*i+5)+8)/16; };
        return 0xff000000|(channel(x)<<16)|(channel(y)<<8);
    };
    shader("bw_loop",bwLoop40_code,[&]() { draw("bw_iterations",fourIterations); });
    shader("im_loop",imLoop40_code,[&]() { draw("im_iterations",fourIterations); });
    auto pipeline=[&](const char *vsName,const auto &vc,const char *gsName,const auto &gc,
                      const char *label,auto expected) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        ID3D11VertexShader *vs=nullptr,*prev=nullptr;
        ID3D11GeometryShader *gs=nullptr;
        c->VSGetShader(&prev,nullptr,nullptr);
        bool vertex=check(vsName,prev && d->CreateVertexShader(vc,sizeof(vc),nullptr,&vs)==S_OK && vs);
        bool geometry=check(gsName,d->CreateGeometryShader(gc,sizeof(gc),nullptr,&gs)==S_OK && gs);
        if (vertex && geometry) {
            c->VSSetShader(vs,nullptr,0);
            c->GSSetShader(gs,nullptr,0);
            draw(label,expected);
            c->GSSetShader(nullptr,nullptr,0);
            c->VSSetShader(prev,nullptr,0);
        }
        if (prev) prev->Release();
        if (gs) gs->Release();
        if (vs) vs->Release();
    };
    shader("bw_pixel",pixel40_code,[&]() {
        // The GS expands bit 29 to a mask before the PS exchanges R and B.
        pipeline("bw_vs",bwVertex40_code,"bw_gs",bwGeometry40_code,"bw_emit",[](int x,int y)->UINT {
            UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
            return 0xffff0000|(u<<8)|(255-v);
        });
        // Signed max and min negate the colors twice, exchanging X and Y.
        pipeline("im_vs",imVertex40_code,"im_gs",imGeometry40_code,"im_emit",[](int x,int y)->UINT {
            UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
            return 0xff000000|(u<<8)|v;
        });
    });
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    auto verify=[&](const char *name,const auto &code,const char *label,UINT last) {
        ID3D11PixelShader *ps=nullptr;
        if (check(name,d->CreatePixelShader(code,sizeof(code),nullptr,&ps)==S_OK && ps)) {
            draw(ps);
            const UINT expected[]={0xffffff00,0,0xff00ffff,last};
            for (UINT i=0;i<4;++i) check(label,read(i,expected[i]));
        }
        if (ps) ps->Release();
    };
    verify("bw_sample",bwSample_code,"bw_per_sample",0);
    verify("im_sample",imSample_code,"im_per_sample",0xff00ff00);
}
}
