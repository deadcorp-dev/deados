// Each strip produces integral UNORM codes on 5 by 3 and 4 by 2 targets.
namespace unorm_target {
struct Format {
    DXGI_FORMAT type, storage, floatView;
    UINT channels;
    const char *prefix, *tenPrefix;

    bool alphaOnly() const { return type==DXGI_FORMAT_A8_UNORM; }
    bool byteChannels() const {
        return alphaOnly() || type==DXGI_FORMAT_R8_UNORM || type==DXGI_FORMAT_R8G8_UNORM;
    }
    const BYTE *vertex() const {
        if (alphaOnly()) return a8Vertex40_code;
        return byteChannels() ? r8Vertex40_code : r16Vertex40_code;
    }
    SIZE_T length() const {
        if (alphaOnly()) return sizeof(a8Vertex40_code);
        return byteChannels() ? sizeof(r8Vertex40_code) : sizeof(r16Vertex40_code);
    }
};

static constexpr Format formats[]={
    {DXGI_FORMAT_A8_UNORM,DXGI_FORMAT_A8_UNORM,DXGI_FORMAT_UNKNOWN,1,"a8_","ten_a8_"},
    {DXGI_FORMAT_R8_UNORM,DXGI_FORMAT_R8_TYPELESS,DXGI_FORMAT_UNKNOWN,1,"r8_","ten_r8_"},
    {DXGI_FORMAT_R8G8_UNORM,DXGI_FORMAT_R8G8_TYPELESS,DXGI_FORMAT_UNKNOWN,2,"rg8_","ten_rg8_"},
    {DXGI_FORMAT_R16_UNORM,DXGI_FORMAT_R16_TYPELESS,DXGI_FORMAT_R16_FLOAT,1,"r16_","ten_r16_"},
    {DXGI_FORMAT_R16G16_UNORM,DXGI_FORMAT_R16G16_TYPELESS,DXGI_FORMAT_R16G16_FLOAT,
     2,"rg16unorm_","ten_rg16unorm_"},
    {DXGI_FORMAT_R16G16B16A16_UNORM,DXGI_FORMAT_R16G16B16A16_TYPELESS,DXGI_FORMAT_R16G16B16A16_FLOAT,
     4,"rgba16unorm_","ten_rgba16unorm_"}
};

// Expected codes follow storage order. A8 stores alpha in the first byte.
struct Codes { UINT lane[4]; };

static Codes odd8(UINT x,UINT y) {
    return {24+8*x+24*y,126-16*x+16*y};
}

static Codes even8(UINT x,UINT y) {
    return {31+10*x+36*y,128-20*x+24*y};
}

static Codes odd16(UINT x,UINT y) {
    return {1002+8*x+8*y,30002-16*x+16*y,58008+24*x-8*y,32768};
}

static Codes even16(UINT x,UINT y) {
    return {1005+10*x+12*y,30004-20*x+24*y,58009+30*x-12*y,32768};
}

template<class Map,class Expected>
static bool pixels16(const Map &map,UINT width,UINT height,UINT channels,Expected expected) {
    return unorm16_pixels(map,width*channels,height,[&](UINT i,UINT y) {
        return expected(i/channels,y).lane[i%channels];
    });
}

template<class Map,class Expected>
static bool pixels(const Map &map,UINT width,UINT height,const Format &f,Expected expected) {
    if (!f.byteChannels()) return pixels16(map,width,height,f.channels,expected);
    if (!map.pData || map.RowPitch<width*f.channels) return false;
    for (UINT y=0;y<height;++y) {
        auto row=(const BYTE *)map.pData+y*map.RowPitch;
        for (UINT x=0;x<width;++x) {
            auto pixel=expected(x,y);
            for (UINT i=0;i<f.channels;++i) if (row[x*f.channels+i]!=pixel.lane[i]) return false;
        }
    }
    return true;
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
        d->CreateVertexShader(f.vertex(),f.length(),&vs)==S_OK && vs &&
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
        check("pixels",mapped && pixels(map,5,3,f,f.byteChannels() ? odd8 : odd16));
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
    const auto odd=f.byteChannels() ? odd8 : odd16;
    const auto even=f.byteChannels() ? even8 : even16;
    const UINT required=D3D11_FORMAT_SUPPORT_TEXTURE2D|D3D11_FORMAT_SUPPORT_RENDER_TARGET|
        D3D11_FORMAT_SUPPORT_BLENDABLE|D3D11_FORMAT_SUPPORT_MIP_AUTOGEN|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD|D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE;
    UINT flags=0,quality=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL) &&
        bool(flags&D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON)==(format==DXGI_FORMAT_R16_UNORM));
    check("quality",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && quality>0);
    D3D11_TEXTURE2D_DESC t={5,3,1,1,f.storage,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    auto invalid=t;
    invalid.BindFlags|=D3D11_BIND_DEPTH_STENCIL;
    check("conflict",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    if (format!=DXGI_FORMAT_R16_UNORM) {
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
        if (f.alphaOnly()) {
            v.Format=DXGI_FORMAT_R8_UNORM;
            check("invalid_views",d->CreateRenderTargetView(image,&v,nullptr)==E_INVALIDARG);
        } else {
            check("invalid_views",d->CreateRenderTargetView(image,nullptr,nullptr)==E_INVALIDARG &&
                  d->CreateRenderTargetView(image,&v,nullptr)==E_INVALIDARG);
        }
        v.Format=format;
        D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D.MipLevels=1;
        ok &= check("views",d->CreateRenderTargetView(image,&v,&rt)==S_OK && rt &&
                    d->CreateShaderResourceView(image,&s,&srv)==S_OK && srv);
        if (f.byteChannels()) {
            s.Format=f.alphaOnly() ? DXGI_FORMAT_R8_UNORM :
                     f.channels==2 ? DXGI_FORMAT_R16_UNORM : DXGI_FORMAT_A8_UNORM;
            check("other_family",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
        }
        if (!f.byteChannels() && f.channels>1) {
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
    ok &= check("shaders",d->CreateVertexShader(f.vertex(),f.length(),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(rgbRead40_code,sizeof(rgbRead40_code),nullptr,&load)==S_OK && load);
    if (ok) {
        if (!f.byteChannels() && f.channels>1) {
            D3D11_SHADER_RESOURCE_VIEW_DESC s={f.floatView,D3D11_SRV_DIMENSION_TEXTURE2D};
            s.Texture2D.MipLevels=1;
            check("typed_mismatch",d->CreateShaderResourceView(chain,&s,nullptr)==E_INVALIDARG);
        }
        auto verify=[&](const char *name,ID3D11Texture2D *src,UINT mip,UINT w,UINT h,auto expected) {
            c->CopySubresourceRegion(read,0,0,0,0,src,mip,nullptr);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
            check(name,mapped && pixels(map,w,h,f,expected));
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
        if (!f.byteChannels() && f.channels>1) {
            // The UNORM codes are binary16 encodings for 1/4, 1/2, 3/4 and 1.
            const float bits[]={0x3400/65535.f,0x3800/65535.f,0x3a00/65535.f,0x3c00/65535.f};
            c->ClearRenderTargetView(rt,bits);
            verify("stored",image,0,5,3,[](UINT,UINT) { return Codes{0x3400,0x3800,0x3a00,0x3c00}; });
            c->PSSetShaderResources(0,1,&asFloat);
            draw(base,load);
            verify("reinterpret",chain,0,4,2,[](UINT,UINT) { return Codes{16384,32768,49151,65535}; });
            c->PSSetShaderResources(0,1,&empty);
        }
        if (f.byteChannels()) {
            // A padded upload and a three-pixel patch both cross word
            // boundaries. Odd byte pitches put alternate RG rows off alignment.
            const UINT pitch=f.channels==2 ? 11 : 7, patchPitch=3*f.channels+1;
            BYTE rows[3*11]={},patch[3*7]={};
            for (UINT y=0;y<3;++y) {
                for (UINT x=0;x<5;++x) {
                    auto pixel=rows+y*pitch+x*f.channels;
                    pixel[0]=BYTE(1+5*y+x);
                    if (f.channels==2) pixel[1]=BYTE(220-5*y-x);
                }
                for (UINT x=0;x<3;++x) {
                    auto pixel=patch+y*patchPitch+x*f.channels;
                    pixel[0]=BYTE(31+10*y+x);
                    if (f.channels==2) pixel[1]=BYTE(123-10*y-x);
                }
            }
            auto original=[](UINT x,UINT y) { return Codes{1+5*y+x,220-5*y-x}; };
            c->UpdateSubresource(image,0,nullptr,rows,pitch,0);
            verify("upload",image,0,5,3,original);
            const D3D11_BOX area={1,0,0,4,3,1};
            c->UpdateSubresource(image,0,&area,patch,patchPitch,0);
            auto updated=[&](UINT x,UINT y) {
                return x>=1 && x<4 ? Codes{30+10*y+x,124-10*y-x} : original(x,y);
            };
            verify("update",image,0,5,3,updated);
            const D3D11_BOX region={1,1,0,5,3,1};
            c->CopySubresourceRegion(chain,0,0,0,0,image,0,&region);
            verify("region",chain,0,4,2,[&](UINT x,UINT y) { return updated(x+1,y+1); });
            const D3D11_BOX slice={1,0,0,4,2,1};
            c->CopySubresourceRegion(image,0,2,0,0,chain,0,&slice);
            verify("neighbors",image,0,5,3,[&](UINT x,UINT y) {
                return updated(x,y<2 && x>=2 ? y+1 : y);
            });
        }
        const float half[]={.5f,2,-1,.25f};
        c->ClearRenderTargetView(rt,half);
        verify("clear",image,0,5,3,[&](UINT,UINT) {
            if (f.alphaOnly()) return Codes{64};
            return f.byteChannels() ? Codes{128,255} : Codes{32768,65535,0,16384};
        });
        draw(rt,ps);
        verify("pixels",image,0,5,3,odd);
        c->PSSetShaderResources(0,1,&srv);
        c->ClearRenderTargetView(base,half);
        draw(base,load);
        verify("load",chain,0,4,2,odd);
        if (f.byteChannels() || f.channels==2) {
            // A narrow destination would hide the missing-component defaults.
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
                check("defaults",mapped && pixels16(map,5,3,4,[&](UINT x,UINT y) {
                    auto p=odd(x,y);
                    if (f.alphaOnly()) return Codes{0,0,0,p.lane[0]*257};
                    if (f.byteChannels()) return Codes{p.lane[0]*257,f.channels==2 ? p.lane[1]*257 : 0,0,65535};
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
        verify("mip1",chain,1,2,1,[&](UINT x,UINT) {
            if (f.byteChannels()) return Codes{54+20*x,130-40*x};
            return Codes{1016+20*x,30006-40*x,58018+60*x,32768};
        });
        verify("mip2",chain,2,1,1,[&](UINT,UINT) {
            return f.byteChannels() ? Codes{64,110} : Codes{1026,29986,58048,32768};
        });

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
        const BYTE rgb=D3D11_COLOR_WRITE_ENABLE_RED|D3D11_COLOR_WRITE_ENABLE_GREEN|D3D11_COLOR_WRITE_ENABLE_BLUE;
        blend("mask",f.alphaOnly() ? rgb : D3D11_COLOR_WRITE_ENABLE_ALPHA);
        verify("masked",image,0,5,3,[&](UINT x,UINT y) {
            auto p=odd(x,y);
            p.lane[3]=65535;
            return p;
        });
        const BYTE colors=D3D11_COLOR_WRITE_ENABLE_RED|(f.channels==4 ? D3D11_COLOR_WRITE_ENABLE_BLUE : 0);
        blend("add",f.alphaOnly() ? D3D11_COLOR_WRITE_ENABLE_ALPHA : colors);
        verify("blended",image,0,5,3,[&](UINT x,UINT y) {
            auto p=odd(x,y);
            if (f.alphaOnly()) return Codes{2*p.lane[0]};
            return Codes{3*p.lane[0]/2,p.lane[1],65535,65535};
        });
        if (f.alphaOnly()) {
            blend("add_again",D3D11_COLOR_WRITE_ENABLE_ALPHA);
            verify("saturate",image,0,5,3,[&](UINT x,UINT y) {
                UINT a=3*odd(x,y).lane[0];
                return Codes{a>255 ? 255u : a};
            });
        }
        if (f.channels==2) {
            blend("green",D3D11_COLOR_WRITE_ENABLE_GREEN);
            verify("green_blended",image,0,5,3,[&](UINT x,UINT y) {
                auto p=odd(x,y);
                return Codes{3*p.lane[0]/2,3*p.lane[1]/2};
            });
        }
        if (format!=DXGI_FORMAT_R16_UNORM) {
            sampleHalfTexel(d,c,vs,check,[&](ID3D11PixelShader *sample) {
                c->PSSetShaderResources(0,1,&mips);
                draw(rt,sample,true);
                verify("linear",image,0,4,2,[&](UINT x,UINT y) {
                    auto a=even(x,y), b=even(x==3 ? x : x+1,y);
                    for (UINT i=0;i<4;++i) a.lane[i]=(a.lane[i]+b.lane[i])/2;
                    return a;
                });
                c->PSSetShaderResources(0,1,&empty);
            });
        }
        const Codes cleared=f.byteChannels() ? Codes{200,40} : Codes{5000,10000,30000,20000};
        const float maxCode=f.byteChannels() ? 255.f : 65535.f;
        float clear[4];
        for (UINT i=0;i<4;++i) clear[i]=cleared.lane[i]/maxCode;
        if (f.alphaOnly()) {
            clear[3]=clear[0];
            clear[0]=0;
        }
        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,ps);
        c->ResolveSubresource(image,0,multi,0,format);
        auto resolved=[&](UINT x,UINT y) {
            if (f.byteChannels()) return Codes{112+4*x+12*y,83-8*x+8*y};
            return Codes{3001+4*x+4*y,20001-8*x+8*y,44004+12*x-4*y,26384};
        };
        verify("resolve",image,0,5,3,resolved);
        if (format!=DXGI_FORMAT_R16_UNORM) {
            const char *name=f.alphaOnly() ? "a8_ms_view" :
                f.byteChannels() ? (f.channels==2 ? "rg8_ms_view" : "r8_ms_view")
                                 : (f.channels==2 ? "rg16unorm_ms_view" : "rgba16unorm_ms_view");
            msaa::maskedSamples(d,c,multi,name,[&](ID3D11PixelShader *fetch,bool drawn) {
                draw(rt,fetch);
                verify(drawn ? "ms_drawn" : "ms_clear",image,0,5,3,[&](UINT,UINT) {
                    return drawn ? odd(2,1) : cleared;
                });
            });
        }
        if (f.byteChannels()) {
            // At 2x, A8 and R8 leave a partial word and R8G8 fills the last word.
            ID3D11Texture2D *pair=nullptr;
            ID3D11RenderTargetView *target=nullptr;
            md.SampleDesc.Count=2;
            if (check("pair",d->CreateTexture2D(&md,nullptr,&pair)==S_OK && pair &&
                      d->CreateRenderTargetView(pair,nullptr,&target)==S_OK && target)) {
                c->ClearRenderTargetView(target,clear);
                c->OMSetBlendState(nullptr,nullptr,1);
                draw(target,ps);
                c->ResolveSubresource(image,0,pair,0,format);
                verify("pair_resolve",image,0,5,3,resolved);
            }
            if (target) target->Release();
            if (pair) pair->Release();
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
