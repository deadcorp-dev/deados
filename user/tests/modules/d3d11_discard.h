// Use the frequency fixture's triangle and read each affected output.
namespace cutout {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10PixelShader *ps=nullptr;
    auto create=[&](const void *bytes,SIZE_T length,bool supported) {
        ps=nullptr;
        HRESULT hr=d->CreatePixelShader(bytes,length,&ps);
        bool ok=supported ? hr==S_OK && ps : hr==E_INVALIDARG && !ps;
        if (ps) ps->Release();
        return ok;
    };
    check("ten_discard_texture",create(alphaClip40_code,sizeof(alphaClip40_code),true));
    check("ten_discard_only",create(discardOnly40_code,sizeof(discardOnly40_code),true));
    check("ten_discard_sample",create(discardSample_code,sizeof(discardSample_code),newer));
}

static bool inside(int x,int y) { return x>=2 && y>=2 && x+y<11; }

struct Shaders {
    ID3D11PixelShader *texture=nullptr,*vector=nullptr,*face=nullptr,*only=nullptr;
    ID3D11PixelShader *gradient=nullptr,*all=nullptr,*zero=nullptr,*ge=nullptr,*sample=nullptr;

    template<class Create> bool init(Create create) {
        bool ok=check("discard_texture",create(alphaClip40_code,sizeof(alphaClip40_code),&texture));
        ok &=check("discard_vector",create(vectorClip40_code,sizeof(vectorClip40_code),&vector));
        ok &=check("discard_face",create(discardFace40_code,sizeof(discardFace40_code),&face));
        ok &=check("discard_only",create(discardOnly40_code,sizeof(discardOnly40_code),&only));
        ok &=check("discard_gradient",create(discardGradient40_code,sizeof(discardGradient40_code),&gradient));
        ok &=check("discard_all",create(discardAll40_code,sizeof(discardAll40_code),&all));
        ok &=check("discard_zero",create(discardZero40_code,sizeof(discardZero40_code),&zero));
        ok &=check("discard_ge",create(discardGE40_code,sizeof(discardGE40_code),&ge));
        ok &=check("discard_sample",create(discardSample_code,sizeof(discardSample_code),&sample));
        return ok;
    }

    ~Shaders() {
        if (texture) texture->Release();
        if (vector) vector->Release();
        if (face) face->Release();
        if (only) only->Release();
        if (gradient) gradient->Release();
        if (all) all->Release();
        if (zero) zero->Release();
        if (ge) ge->Release();
        if (sample) sample->Release();
    }

    void alpha(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
               ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
        static const UINT pixels[]={0x00ff0000,0x7f00ff00,0x800000ff,0xffff00ff};
        D3D11_TEXTURE2D_DESC t={4,1,1,1,msaa::color,{1,0},D3D11_USAGE_IMMUTABLE,D3D11_BIND_SHADER_RESOURCE};
        D3D11_SUBRESOURCE_DATA init={pixels,sizeof(pixels)};
        ID3D11Texture2D *image=nullptr;
        ID3D11ShaderResourceView *srv=nullptr,*prev=nullptr;
        ID3D11SamplerState *point=nullptr,*old=nullptr;
        D3D11_SAMPLER_DESC sd={};
        sd.Filter=D3D11_FILTER_MIN_MAG_MIP_POINT;
        sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
        sd.ComparisonFunc=D3D11_COMPARISON_NEVER;
        sd.MaxAnisotropy=1;
        if (check("discard_image",d->CreateTexture2D(&t,&init,&image)==S_OK && image &&
                  d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv &&
                  d->CreateSamplerState(&sd,&point)==S_OK && point)) {
            c->PSGetShaderResources(4,1,&prev);
            c->PSGetSamplers(1,1,&old);
            c->PSSetShaderResources(4,1,&srv);
            c->PSSetSamplers(1,1,&point);
            c->PSSetShader(texture,nullptr,0);
            for (int i=0;i<3;++i) {
                float args[]={i*.5f,0,0,0};
                c->UpdateSubresource(cb,0,nullptr,args,0,0);
                c->ClearRenderTargetView(view,samples::black);
                c->Draw(3,0);
                check("discard_alpha",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    if (!inside(x,y)) return 0;
                    UINT p=pixels[(x-2)/2];
                    return (p>>24)*2>=255u*i ? p : 0;
                }));
            }
            for (const auto &test:branching::variants) branching::texture(d,c,view,dst,back,pixels,test);
            shader_loops::texture(d,c,view,dst,back,pixels);
            switches::texture(d,c,view,dst,back,pixels);
            dots::texture(d,c,view,dst,back);
            roots::texture(d,c,view,dst,back);
            fractional::texture(d,c,view,dst,back,pixels);
            comparison::texture(d,c,view,dst,back,pixels);
            c->PSSetShaderResources(4,1,&prev);
            c->PSSetSamplers(1,1,&old);
            if (prev) prev->Release();
            if (old) old->Release();
        }
        if (point) point->Release();
        if (srv) srv->Release();
        if (image) image->Release();
    }

    void depth(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view) {
        D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_R24G8_TYPELESS,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
        D3D11_DEPTH_STENCIL_VIEW_DESC v={DXGI_FORMAT_D24_UNORM_S8_UINT,D3D11_DSV_DIMENSION_TEXTURE2D};
        ID3D11Texture2D *z=nullptr,*read=nullptr;
        ID3D11DepthStencilView *ds=nullptr;
        ID3D11DepthStencilState *state=nullptr;
        D3D11_DEPTH_STENCIL_DESC depth={};
        depth.DepthEnable=depth.StencilEnable=TRUE;
        depth.DepthFunc=D3D11_COMPARISON_LESS;
        depth.DepthWriteMask=D3D11_DEPTH_WRITE_MASK_ALL;
        depth.StencilReadMask=depth.StencilWriteMask=255;
        depth.FrontFace={D3D11_STENCIL_OP_KEEP,D3D11_STENCIL_OP_INCR_SAT,
                         D3D11_STENCIL_OP_REPLACE,D3D11_COMPARISON_ALWAYS};
        depth.BackFace=depth.FrontFace;
        D3D11_QUERY_DESC qd={D3D11_QUERY_OCCLUSION,0};
        ID3D11Query *q=nullptr;
        bool ok=check("discard_depth",d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                      d->CreateDepthStencilView(z,&v,&ds)==S_OK && ds &&
                      d->CreateDepthStencilState(&depth,&state)==S_OK && state &&
                      d->CreateQuery(&qd,&q)==S_OK && q);
        t.Usage=D3D11_USAGE_STAGING;
        t.BindFlags=0;
        t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
        ok &= check("discard_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
        if (ok) {
            c->PSSetShader(only,nullptr,0);
            c->OMSetDepthStencilState(state,0x87);
            for (int pass=0;pass<2;++pass) {
                c->OMSetRenderTargets(0,nullptr,ds);
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH|D3D11_CLEAR_STENCIL,pass ? .5f : .125f,0x33);
                c->Begin(q);
                c->Draw(3,0);
                c->End(q);
                c->OMSetRenderTargets(1,&view,nullptr);
                UINT64 count=0;
                check("discard_count",queries::wait(c,q,&count,sizeof(count)) && count==(pass ? 15 : 0));
                check("discard_stencil",msaa::exact(c,read,z,[&](int x,int y)->UINT {
                    if (!inside(x,y) || x<4) return pass ? 0x33800000 : 0x33200000;
                    return pass ? 0x87400000 : 0x34200000;
                }));
            }
            c->OMSetDepthStencilState(nullptr,0);
        }
        if (q) q->Release();
        if (state) state->Release();
        if (ds) ds->Release();
        if (z) z->Release();
        if (read) read->Release();
    }

    void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
        auto draw=[&](ID3D11PixelShader *ps,UINT start=0) {
            c->PSSetShader(ps,nullptr,0);
            c->ClearRenderTargetView(view,samples::black);
            c->Draw(3,start);
        };
        auto blank=[](int,int)->UINT { return 0; };
        draw(all);
        check("discard_unconditional",msaa::exact(c,dst,back,blank));
        for (int sign=0;sign<2;++sign) {
            // discard_z checks the raw word. Negative zero survives.
            UINT bits[]={sign ? 0x80000000u : 0u,0,0,0};
            c->UpdateSubresource(cb,0,nullptr,bits,0,0);
            draw(zero);
            check("discard_zero_bits",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return sign && inside(x,y) ? 0xffff00ff : 0;
            }));
        }
        float args[]={.1875f,.3125f,0,0};
        c->UpdateSubresource(cb,0,nullptr,args,0,0);
        draw(vector);
        check("discard_xy",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return inside(x,y) && x>=3 && y>=4 ? 0xffff0000 : 0;
        }));
        draw(ge);
        check("discard_equal",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return inside(x,y) && x<4 ? 0xff0000ff : 0;
        }));
        draw(gradient);
        check("discard_derivatives",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return inside(x,y) && x>=3 && y<=5 ? 0xffffff00 : 0;
        }));
        D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE};
        ID3D11RasterizerState *state=nullptr;
        if (check("discard_raster",d->CreateRasterizerState(&rd,&state)==S_OK && state)) {
            c->RSSetState(state);
            draw(face);
            check("discard_front",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return inside(x,y) ? 0xff00ff00 : 0;
            }));
            draw(face,18);
            check("discard_back",msaa::exact(c,dst,back,blank));
            c->RSSetState(nullptr);
        }
        if (state) state->Release();
        alpha(d,c,view,dst,back,cb);
        depth(d,c,view);
    }

    template<class Read> void multisample(ID3D11DeviceContext *c,ID3D11RenderTargetView *rt,
                                         ID3D11DepthStencilView *ds,ID3D11Buffer *cb,
                                         ID3D11PixelShader *id,Read read) {
        // Odd samples are discarded before oMask and oDepth are written.
        const UINT masks[]={15,11,0};
        for (UINT mask:masks) {
            c->OMSetRenderTargets(1,&rt,ds);
            c->ClearRenderTargetView(rt,samples::black);
            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5f,0);
            struct Params { float z; UINT pad[2],mask; };
            Params p={.125f,{},mask};
            c->UpdateSubresource(cb,0,nullptr,&p,0,0);
            c->PSSetShader(sample,nullptr,0);
            c->Draw(3,0);
            c->PSSetShader(id,nullptr,0);
            c->Draw(3,0);
            for (UINT i=0;i<4;++i) {
                UINT number=0xff000000|(((255*i+8)/16)<<16);
                check("discard_ms",read(i,mask & 5 & (1u<<i) ? 0xff0000ff : number));
            }
        }
    }
};
}
