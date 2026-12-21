// The first 2x2 quad straddles both conditions of the nested pixel shader.
namespace branching {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10PixelShader *ps=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    check("ten_branch_vs",d->CreateVertexShader(branchVertex40_code,sizeof(branchVertex40_code),&vs)==S_OK && vs);
    check("ten_branch_gs",d->CreateGeometryShader(branchGeometry40_code,sizeof(branchGeometry40_code),&gs)==S_OK && gs);
    check("ten_branch_ps",d->CreatePixelShader(branchNested40_code,sizeof(branchNested40_code),&ps)==S_OK && ps);
    if (vs) vs->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(branchSample_code,sizeof(branchSample_code),&ps);
    check("ten_branch_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static bool inside(int x,int y) { return x>=2 && y>=2 && x+y<11; }

static void texture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                    ID3D11Texture2D *dst,ID3D11Texture2D *back,const UINT *pixels) {
    ID3D11PixelShader *ps=nullptr;
    if (check("branch_texture",d->CreatePixelShader(branchTexture40_code,sizeof(branchTexture40_code),
                                                    nullptr,&ps)==S_OK && ps)) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(3,0);
        check("branch_texture_pixels",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
            if (!inside(x,y)) return 0;
            return x==2 ? 0xffff00ff : pixels[(x-2)/2];
        }));
    }
    if (ps) ps->Release();
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    auto shader=[&](const void *bytes,SIZE_T length,ID3D11PixelShader **out) {
        return d->CreatePixelShader(bytes,length,nullptr,out)==S_OK && *out;
    };
    auto draw=[&](ID3D11PixelShader *ps,UINT count=3) {
        c->ClearRenderTargetView(view,samples::black);
        c->PSSetShader(ps,nullptr,0);
        c->Draw(count,0);
    };
    ID3D11PixelShader *nested=nullptr,*gradient=nullptr,*zero=nullptr,*depth=nullptr,*pixel=nullptr;
    if (check("branch_nested",shader(branchNested40_code,sizeof(branchNested40_code),&nested))) {
        draw(nested);
        check("branch_quads",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            if (!inside(x,y)) return 0;
            if (x==2) return y==2 ? 0xffff0000 : 0xff00ff00;
            return y==2 ? 0xff0000ff : 0xffffff00;
        }));
    }
    if (check("branch_gradient",shader(branchGradient40_code,sizeof(branchGradient40_code),&gradient))) {
        draw(gradient);
        check("branch_rejoin",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            if (!inside(x,y)) return 0;
            return 0xff000000|(x<4 ? 0xff0000 : 0)|(x>=3 ? 0xff00 : 0);
        }));
    }
    if (check("branch_depth",shader(branchDepth40_code,sizeof(branchDepth40_code),&depth))) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        ID3D11Texture2D *z=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        if (check("branch_dsv",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                  d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
            c->OMSetRenderTargets(1,&view,ds);
            for (int farPass=0;farPass<2;++farPass) {
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,farPass ? 1.f : .5f,0);
                draw(depth);
                check("branch_clip",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    return inside(x,y) && (x<5 ? y>=3 : farPass) ? 0xffff00ff : 0;
                }));
            }
            c->OMSetRenderTargets(1,&view,nullptr);
        }
        if (ds) ds->Release();
        if (z) z->Release();
    }
    if (check("branch_zero",shader(branchZero40_code,sizeof(branchZero40_code),&zero))) {
        const UINT words[]={0,1,0x80000000};
        for (UINT word:words) {
            UINT args[]={word,0,0,0};
            c->UpdateSubresource(cb,0,nullptr,args,0,0);
            draw(zero);
            check("branch_condition",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return inside(x,y) ? (word ? 0xff0000ff : 0xffff0000) : 0;
            }));
        }
        ID3D11GeometryShader *gs=nullptr;
        if (check("branch_gs",d->CreateGeometryShader(branchGeometry40_code,sizeof(branchGeometry40_code),
                                                      nullptr,&gs)==S_OK && gs)) {
            c->GSSetShader(gs,nullptr,0);
            draw(zero);
            check("branch_skip",msaa::exact(c,dst,back,[](int,int)->UINT { return 0; }));
            draw(zero,6);
            check("branch_emit",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return inside(x,y) ? 0xff0000ff : 0;
            }));
            c->GSSetShader(nullptr,nullptr,0);
        }
        if (gs) gs->Release();
    }
    ID3D11VertexShader *vs=nullptr,*old=nullptr;
    c->VSGetShader(&old,nullptr,nullptr);
    if (check("branch_vs",old && d->CreateVertexShader(branchVertex40_code,sizeof(branchVertex40_code),
             nullptr,&vs)==S_OK && vs && shader(pixel40_code,sizeof(pixel40_code),&pixel))) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        c->VSSetShader(vs,nullptr,0);
        draw(pixel);
        check("branch_vertices",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            if (!inside(x,y)) return 0;
            UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
            return 0xff000000|(u<<16)|(v<<8);
        }));
        c->VSSetShader(old,nullptr,0);
    }
    if (old) old->Release();
    if (vs) vs->Release();
    if (pixel) pixel->Release();
    if (depth) depth->Release();
    if (zero) zero->Release();
    if (gradient) gradient->Release();
    if (nested) nested->Release();
}

template<class Draw,class Read> static void multisample(ID3D11Device *d,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("branch_sample",d->CreatePixelShader(branchSample_code,sizeof(branchSample_code),
                                                   nullptr,&ps)==S_OK && ps)) {
        draw(ps);
        const UINT expected[]={0xff00ff00,0,0,0xffff0000};
        for (UINT i=0;i<4;++i) check("branch_mask",read(i,expected[i]));
    }
    if (ps) ps->Release();
}
}
