// The same VS produces integral R16 codes on 5 by 3 and 4 by 2 targets.
namespace color16 {
struct Format {
    DXGI_FORMAT type, storage, floatView;
    UINT channels;
    const char *prefix, *tenPrefix;
};

static constexpr Format formats[]={
    {DXGI_FORMAT_R16_UNORM,DXGI_FORMAT_R16_TYPELESS,DXGI_FORMAT_R16_FLOAT,1,"r16_","ten_r16_"},
    {DXGI_FORMAT_R16G16_UNORM,DXGI_FORMAT_R16G16_TYPELESS,DXGI_FORMAT_R16G16_FLOAT,
     2,"rg16unorm_","ten_rg16unorm_"},
    {DXGI_FORMAT_R16G16B16A16_UNORM,DXGI_FORMAT_R16G16B16A16_TYPELESS,DXGI_FORMAT_R16G16B16A16_FLOAT,
     4,"rgba16unorm_","ten_rgba16unorm_"}
};

struct Codes { UINT lane[4]; };

static Codes odd(UINT x,UINT y) {
    return {1002+8*x+8*y,30002-16*x+16*y,58008+24*x-8*y,32768};
}

static Codes even(UINT x,UINT y) {
    return {1005+10*x+12*y,30004-20*x+24*y,58009+30*x-12*y,32768};
}

template<class Map,class Expected>
static bool pixels(const Map &map,UINT width,UINT height,UINT channels,Expected expected) {
    return unorm16_pixels(map,width*channels,height,[&](UINT i,UINT y) {
        return expected(i/channels,y).lane[i%channels];
    });
}

static void ten(ID3D10Device *d,const Format &f) {
    const auto format=f.type;
    const TargetChecks check{f.tenPrefix};
    const UINT required=D3D10_FORMAT_SUPPORT_TEXTURE2D|D3D10_FORMAT_SUPPORT_RENDER_TARGET|
                        D3D10_FORMAT_SUPPORT_BLENDABLE|D3D10_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT flags=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    D3D10_TEXTURE2D_DESC t={5,3,1,1,format,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    bool ok=check("target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r16Vertex40_code,sizeof(r16Vertex40_code),&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),&ps)==S_OK && ps);
    if (ok) {
        D3D10_VIEWPORT vp={0,0,5,3,0,1};
        d->RSSetViewports(1,&vp);
        d->VSSetShader(vs);
        d->PSSetShader(ps);
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        d->OMSetRenderTargets(1,&rt,nullptr);
        d->Draw(4,0);
        d->ClearState();
        d->CopyResource(read,image);
        D3D10_MAPPED_TEXTURE2D map={};
        bool mapped=read->Map(0,D3D10_MAP_READ,0,&map)==S_OK;
        check("pixels",mapped && pixels(map,5,3,f.channels,odd));
        if (mapped) read->Unmap(0);
    }
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (read) read->Release();
    if (image) image->Release();
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c,const Format &f) {
    const auto format=f.type;
    const TargetChecks check{f.prefix};
    const UINT required=D3D11_FORMAT_SUPPORT_TEXTURE2D|D3D11_FORMAT_SUPPORT_RENDER_TARGET|
        D3D11_FORMAT_SUPPORT_BLENDABLE|D3D11_FORMAT_SUPPORT_MIP_AUTOGEN|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD|D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE;
    UINT flags=0,quality=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL) &&
        bool(flags&D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON)==(f.channels==1));
    check("quality",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && quality>0);
    D3D11_TEXTURE2D_DESC t={5,3,1,1,f.storage,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    auto invalid=t;
    invalid.BindFlags|=D3D11_BIND_DEPTH_STENCIL;
    check("conflict",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    if (f.channels>1) {
        invalid.Format=format;
        invalid.BindFlags=D3D11_BIND_DEPTH_STENCIL;
        check("depth",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    }
    ID3D11Texture2D *image=nullptr,*read=nullptr,*chain=nullptr,*multi=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*base=nullptr,*ms=nullptr;
    ID3D11ShaderResourceView *srv=nullptr,*mips=nullptr,*asFloat=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr,*load=nullptr;
    bool ok=check("storage",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image);
    if (ok) {
        D3D11_RENDER_TARGET_VIEW_DESC v={DXGI_FORMAT_D16_UNORM,D3D11_RTV_DIMENSION_TEXTURE2D};
        check("invalid_views",d->CreateRenderTargetView(image,nullptr,nullptr)==E_INVALIDARG &&
              d->CreateRenderTargetView(image,&v,nullptr)==E_INVALIDARG);
        v.Format=format;
        D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D.MipLevels=1;
        ok &= check("views",d->CreateRenderTargetView(image,&v,&rt)==S_OK && rt &&
                    d->CreateShaderResourceView(image,&s,&srv)==S_OK && srv);
        if (f.channels>1) {
            if (f.channels==2) {
                s.Format=DXGI_FORMAT_R32_FLOAT;
                check("other_family",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
            }
            s.Format=f.floatView;
            ok &= check("float_view",d->CreateShaderResourceView(image,&s,&asFloat)==S_OK && asFloat);
        }
    }
    t.Format=format;
    auto staging=t;
    staging.Usage=D3D11_USAGE_STAGING;
    staging.BindFlags=0;
    staging.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("staging",d->CreateTexture2D(&staging,nullptr,&read)==S_OK && read);
    auto md=t;
    md.SampleDesc.Count=4;
    ok &= check("multi",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&ms)==S_OK && ms);
    t.Width=4;
    t.Height=2;
    t.MipLevels=3;
    t.MiscFlags=D3D11_RESOURCE_MISC_GENERATE_MIPS;
    ok &= check("chain",d->CreateTexture2D(&t,nullptr,&chain)==S_OK && chain &&
                d->CreateRenderTargetView(chain,nullptr,&base)==S_OK && base &&
                d->CreateShaderResourceView(chain,nullptr,&mips)==S_OK && mips);
    ok &= check("shaders",d->CreateVertexShader(r16Vertex40_code,sizeof(r16Vertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(rgbRead40_code,sizeof(rgbRead40_code),nullptr,&load)==S_OK && load);
    if (ok) {
        if (f.channels>1) {
            D3D11_SHADER_RESOURCE_VIEW_DESC s={f.floatView,D3D11_SRV_DIMENSION_TEXTURE2D};
            s.Texture2D.MipLevels=1;
            check("typed_mismatch",d->CreateShaderResourceView(chain,&s,nullptr)==E_INVALIDARG);
        }
        auto verify=[&](const char *name,ID3D11Texture2D *src,UINT mip,UINT w,UINT h,auto expected) {
            c->CopySubresourceRegion(read,0,0,0,0,src,mip,nullptr);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
            check(name,mapped && pixels(map,w,h,f.channels,expected));
            if (mapped) c->Unmap(read,0);
        };
        c->VSSetShader(vs,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        auto draw=[&](ID3D11RenderTargetView *target,ID3D11PixelShader *shader,bool fourByTwo=false) {
            const bool narrow=fourByTwo || target==base;
            D3D11_VIEWPORT vp={0,0,narrow?4.f:5.f,narrow?2.f:3.f,0,1};
            c->RSSetViewports(1,&vp);
            c->PSSetShader(shader,nullptr,0);
            c->OMSetRenderTargets(1,&target,nullptr);
            c->Draw(4,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        ID3D11ShaderResourceView *empty=nullptr;
        if (f.channels>1) {
            // The UNORM codes are binary16 encodings for 1/4, 1/2, 3/4 and 1.
            const float bits[]={0x3400/65535.f,0x3800/65535.f,0x3a00/65535.f,0x3c00/65535.f};
            c->ClearRenderTargetView(rt,bits);
            verify("stored",image,0,5,3,[](UINT,UINT) { return Codes{0x3400,0x3800,0x3a00,0x3c00}; });
            c->PSSetShaderResources(0,1,&asFloat);
            draw(base,load);
            verify("reinterpret",chain,0,4,2,[](UINT,UINT) { return Codes{16384,32768,49151,65535}; });
            c->PSSetShaderResources(0,1,&empty);
        }
        const float half[]={.5f,2,-1,.25f};
        c->ClearRenderTargetView(rt,half);
        verify("clear",image,0,5,3,[](UINT,UINT) { return Codes{32768,65535,0,16384}; });
        draw(rt,ps);
        verify("pixels",image,0,5,3,odd);
        c->PSSetShaderResources(0,1,&srv);
        c->ClearRenderTargetView(base,half);
        draw(base,load);
        verify("load",chain,0,4,2,odd);
        if (f.channels==2) {
            // A two-channel destination would hide the missing-component defaults.
            ID3D11Texture2D *expanded=nullptr,*copy=nullptr;
            ID3D11RenderTargetView *out=nullptr;
            auto wide=staging;
            wide.Format=DXGI_FORMAT_R16G16B16A16_UNORM;
            bool ready=d->CreateTexture2D(&wide,nullptr,&copy)==S_OK && copy;
            wide.Usage=D3D11_USAGE_DEFAULT;
            wide.BindFlags=D3D11_BIND_RENDER_TARGET;
            wide.CPUAccessFlags=0;
            if (check("expand",ready && d->CreateTexture2D(&wide,nullptr,&expanded)==S_OK && expanded &&
                      d->CreateRenderTargetView(expanded,nullptr,&out)==S_OK && out)) {
                draw(out,load);
                c->CopyResource(copy,expanded);
                D3D11_MAPPED_SUBRESOURCE map={};
                bool mapped=c->Map(copy,0,D3D11_MAP_READ,0,&map)==S_OK;
                check("defaults",mapped && pixels(map,5,3,4,[](UINT x,UINT y) {
                    auto p=odd(x,y);
                    return Codes{p.lane[0],p.lane[1],0,65535};
                }));
                if (mapped) c->Unmap(copy,0);
            }
            if (out) out->Release();
            if (copy) copy->Release();
            if (expanded) expanded->Release();
        }
        c->PSSetShaderResources(0,1,&empty);
        draw(base,ps);
        verify("base",chain,0,4,2,even);
        c->GenerateMips(mips);
        verify("mip1",chain,1,2,1,[](UINT x,UINT) { return Codes{1016+20*x,30006-40*x,58018+60*x,32768}; });
        verify("mip2",chain,2,1,1,[](UINT,UINT) { return Codes{1026,29986,58048,32768}; });

        static D3D11_BLEND_DESC b;
        auto &slot=b.RenderTarget[0];
        slot.BlendEnable=TRUE;
        slot.SrcBlend=D3D11_BLEND_SRC_ALPHA;
        slot.DestBlend=slot.SrcBlendAlpha=slot.DestBlendAlpha=D3D11_BLEND_ONE;
        slot.BlendOp=slot.BlendOpAlpha=D3D11_BLEND_OP_ADD;
        auto blend=[&](const char *name,BYTE mask) {
            slot.RenderTargetWriteMask=mask;
            ID3D11BlendState *state=nullptr;
            if (!check(name,d->CreateBlendState(&b,&state)==S_OK && state)) return;
            c->OMSetBlendState(state,nullptr,~0u);
            state->Release();
            draw(rt,ps);
            c->OMSetBlendState(nullptr,nullptr,~0u);
        };
        blend("mask",D3D11_COLOR_WRITE_ENABLE_ALPHA);
        verify("masked",image,0,5,3,[](UINT x,UINT y) {
            auto p=odd(x,y);
            p.lane[3]=65535;
            return p;
        });
        blend("add",D3D11_COLOR_WRITE_ENABLE_RED|(f.channels==4 ? D3D11_COLOR_WRITE_ENABLE_BLUE : 0));
        verify("blended",image,0,5,3,[](UINT x,UINT y) {
            auto p=odd(x,y);
            return Codes{3*p.lane[0]/2,p.lane[1],65535,65535};
        });
        if (f.channels==2) {
            blend("green",D3D11_COLOR_WRITE_ENABLE_GREEN);
            verify("green_blended",image,0,5,3,[](UINT x,UINT y) {
                auto p=odd(x,y);
                return Codes{3*p.lane[0]/2,3*p.lane[1]/2};
            });
        }
        if (f.channels>1) {
            sampleHalfTexel(d,c,vs,check,[&](ID3D11PixelShader *sample) {
                c->PSSetShaderResources(0,1,&mips);
                draw(rt,sample,true);
                verify("linear",image,0,4,2,[](UINT x,UINT y) {
                    auto a=even(x,y), b=even(x==3 ? x : x+1,y);
                    for (UINT i=0;i<4;++i) a.lane[i]=(a.lane[i]+b.lane[i])/2;
                    return a;
                });
                c->PSSetShaderResources(0,1,&empty);
            });
        }
        const float clear[]={5000.f/65535,10000.f/65535,30000.f/65535,20000.f/65535};
        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,ps);
        c->ResolveSubresource(image,0,multi,0,format);
        verify("resolve",image,0,5,3,[](UINT x,UINT y) {
            return Codes{3001+4*x+4*y,20001-8*x+8*y,44004+12*x-4*y,26384};
        });
        if (f.channels>1) {
            const char *name=f.channels==2 ? "rg16unorm_ms_view" : "rgba16unorm_ms_view";
            msaa::maskedSamples(d,c,multi,name,[&](ID3D11PixelShader *fetch,bool drawn) {
                draw(rt,fetch);
                verify(drawn ? "ms_drawn" : "ms_clear",image,0,5,3,[&](UINT,UINT) {
                    return drawn ? odd(2,1) : Codes{5000,10000,30000,20000};
                });
            });
        }
        c->ClearState();
    }
    if (load) load->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (asFloat) asFloat->Release();
    if (mips) mips->Release();
    if (srv) srv->Release();
    if (ms) ms->Release();
    if (base) base->Release();
    if (rt) rt->Release();
    if (multi) multi->Release();
    if (chain) chain->Release();
    if (read) read->Release();
    if (image) image->Release();
}
}
