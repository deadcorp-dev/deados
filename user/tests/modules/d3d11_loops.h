namespace shader_loops {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_loop_vs",d->CreateVertexShader(loopVertex40_code,sizeof(loopVertex40_code),&vs)==S_OK && vs);
    check("ten_loop_gs",d->CreateGeometryShader(loopGeometry40_code,sizeof(loopGeometry40_code),&gs)==S_OK && gs);
    check("ten_loop_ps",d->CreatePixelShader(loopSkip40_code,sizeof(loopSkip40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(loopSample_code,sizeof(loopSample_code),&ps);
    check("ten_loop_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static UINT quarter(UINT n) { return (255*n+2)/4; }

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    auto draw=[&](ID3D11PixelShader *ps) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
    };
    auto test=[&](const char *name,const char *label,const auto &code,auto expected) {
        ID3D11PixelShader *ps=nullptr;
        if (check(name,d->CreatePixelShader(code,sizeof(code),nullptr,&ps)==S_OK && ps)) {
            draw(ps);
            check(label,msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return branching::inside(x,y) ? expected(x,y) : 0;
            }));
        }
        if (ps) ps->Release();
    };
    // Two aligned quads span the increasing part of the four-step ramp.
    test("loop_ps","loop_break_ddx",loopColor40_code,[](int x,int)->UINT {
        return 0xff000000|(quarter(x<5 ? x-1 : 4)<<16)|(x<6 ? 0x4000 : 0);
    });
    test("loop_skip","loop_continue",loopSkip40_code,[](int x,int)->UINT {
        return 0xff000000|(quarter(x<5 ? 5-x : 0)<<8);
    });
    test("loop_nested","loop_inner_break",loopNested40_code,[](int x,int)->UINT {
        return x==2 ? 0xff006000 : 0xff00bf00;
    });
    test("loop_return","loop_return_pixels",loopReturn40_code,[](int x,int y)->UINT {
        return y<5 && y<=x ? 0xffff0000 : 0xff00ff00;
    });

    ID3D11VertexShader *vs=nullptr,*prev=nullptr;
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *pixel=nullptr;
    c->VSGetShader(&prev,nullptr,nullptr);
    if (check("loop_bindings",prev && d->CreatePixelShader(pixel40_code,sizeof(pixel40_code),
                                                         nullptr,&pixel)==S_OK && pixel)) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        auto colors=[&](UINT divisor) {
            return msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                if (!branching::inside(x,y)) return 0;
                UINT u=(255*(2*x-3)+divisor/2)/divisor;
                UINT v=(255*(2*y-3)+divisor/2)/divisor;
                return (divisor==32 ? 0x80000000 : 0xff000000)|(v<<8)|u;
            });
        };
        if (check("loop_vs",d->CreateVertexShader(loopVertex40_code,sizeof(loopVertex40_code),
                                                   nullptr,&vs)==S_OK && vs)) {
            c->VSSetShader(vs,nullptr,0);
            draw(pixel);
            check("loop_vertices",colors(32));
            c->VSSetShader(prev,nullptr,0);
        }
        if (check("loop_gs",d->CreateGeometryShader(loopGeometry40_code,sizeof(loopGeometry40_code),
                                                     nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(pixel);
            check("loop_emit",colors(16));
            c->GSSetShader(nullptr,nullptr,0);
        }
    }
    if (pixel) pixel->Release();
    if (prev) prev->Release();
    if (vs) vs->Release();
    if (gs) gs->Release();
}

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back,const UINT *pixels) {
    ID3D11PixelShader *ps=nullptr;
    if (check("loop_texture",d->CreatePixelShader(loopTexture40_code,sizeof(loopTexture40_code),
                                                  nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("loop_texels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            return branching::inside(x,y) ? pixels[x<5 ? x-2 : 3] : 0;
        }));
    }
    if (ps) ps->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("loop_sample",d->CreatePixelShader(loopSample_code,sizeof(loopSample_code),
                                                 nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        for (UINT i=0;i<4;++i) check("loop_mask",read(i,0xff000000|(quarter(i)<<16)));
    }
    if (ps) ps->Release();
}
}
