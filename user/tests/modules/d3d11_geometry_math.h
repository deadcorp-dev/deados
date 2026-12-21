namespace geometry_math {
static void ten(ID3D10Device *d,bool newer) {
    bitwise::create(d,newer,gaVertex40_code,gaGeometryDivide40_code,gaPixel40_code,gaSample_code,
                    "ten_ga_vs","ten_ga_gs","ten_ga_ps","ten_ga_sample");
}

// Use units of 1/128 so both the vertex values and the pixel centers are exact.
static UINT color(int r,int g,int b,int a) {
    auto channel=[](int v)->UINT { return v<=0 ? 0 : v>=128 ? 255 : (255*v+64)/128; };
    return (channel(a)<<24)|(channel(r)<<16)|(channel(g)<<8)|channel(b);
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    auto draw=[&](const char *name,auto expected) {
        c->ClearRenderTargetView(view,samples::black);
        c->Draw(3,0);
        check(name,msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            return branching::inside(x,y) ? expected(8*(2*x-3),8*(2*y-3)) : 0;
        }));
    };
    ID3D11PixelShader *ps=nullptr;
    if (check("ga_pass",d->CreatePixelShader(pixel40_code,sizeof(pixel40_code),nullptr,&ps)==S_OK && ps)) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        c->PSSetShader(ps,nullptr,0);
        auto geometry=[&](const char *name,const auto &code,auto expected) {
            ID3D11GeometryShader *gs=nullptr;
            if (check(name,d->CreateGeometryShader(code,sizeof(code),nullptr,&gs)==S_OK && gs)) {
                c->GSSetShader(gs,nullptr,0);
                draw("ga_emit",expected);
                c->GSSetShader(nullptr,nullptr,0);
            }
            if (gs) gs->Release();
        };
        // pixel40 swaps red and blue after interpolating the emitted values.
        geometry("ga_divide",gaGeometryDivide40_code,[](int u,int v) {
            return color(48,32+v/2,16+u/2,128);
        });
        geometry("ga_signed",gaGeometrySigned40_code,[](int u,int v) {
            return color(0,3*v/4,3*u/4,96);
        });
        geometry("ga_unsigned",gaGeometryUnsigned40_code,[](int u,int v) {
            return color(0,5*v/8,5*u/8,80);
        });
        geometry("ga_clamp",gaGeometryClamp40_code,[](int u,int v) {
            return color(64,96-3*u/4,128-v,0);
        });
    }
    if (ps) ps->Release();
    ps=nullptr;
    ID3D11VertexShader *vs=nullptr,*prev=nullptr;
    c->VSGetShader(&prev,nullptr,nullptr);
    bool vertex=check("ga_vs",prev && d->CreateVertexShader(gaVertex40_code,sizeof(gaVertex40_code),
                                                             nullptr,&vs)==S_OK && vs);
    bool pixel=check("ga_ps",d->CreatePixelShader(gaPixel40_code,sizeof(gaPixel40_code),
                                                  nullptr,&ps)==S_OK && ps);
    if (vertex && pixel) {
        c->VSSetShader(vs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        draw("ga_interpolated",[](int u,int v) { return color(2*v-32,2*u-32,0,128); });
        c->VSSetShader(prev,nullptr,0);
    }
    if (prev) prev->Release();
    if (vs) vs->Release();
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("ga_sample",d->CreatePixelShader(gaSample_code,sizeof(gaSample_code),
                                                nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xff00ffbf,0xff40bfbf,0xffbf40bf,0xffff00bf};
        for (UINT i=0;i<4;++i) check("ga_per_sample",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
