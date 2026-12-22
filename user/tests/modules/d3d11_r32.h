// The full-screen strip spans a 4 by 2 viewport. Binary fractions keep
// the expected values exactly representable through filtering and blending.
namespace float_target {
struct Checks {
    const char *prefix;

    bool operator()(const char *name,bool ok) const {
        char label[48];
        UINT n=0;
        for (auto p=prefix;*p && n<sizeof(label)-1;++p) label[n++]=*p;
        while (*name && n<sizeof(label)-1) label[n++]=*name++;
        label[n]=0;
        return ::check(label,ok);
    }
};

struct Format {
    DXGI_FORMAT type, storage;
    UINT halfChannels; // Zero denotes the single 32-bit component.
    const char *prefix, *tenPrefix;
};

static constexpr Format formats[]={
    {DXGI_FORMAT_R32_FLOAT,DXGI_FORMAT_R32_TYPELESS,0,"r32_","ten_r32_"},
    {DXGI_FORMAT_R16_FLOAT,DXGI_FORMAT_R16_TYPELESS,1,"f16_","ten_f16_"},
    {DXGI_FORMAT_R16G16_FLOAT,DXGI_FORMAT_R16G16_TYPELESS,2,"rg16_","ten_rg16_"},
    {DXGI_FORMAT_R16G16B16A16_FLOAT,DXGI_FORMAT_R16G16B16A16_TYPELESS,4,"rgba16_","ten_rgba16_"}
};

struct Color { float r,g,b,a; };

static Color ramp(UINT x,UINT y) {
    return {2.f*x+4.f*y-2.125f,3.75f-x-4.f*y,1.375f+0.5f*x-2.f*y,0.5f};
}

// All ramp results are normal binary16 numbers. Reconstruct the value
// arithmetically from its significand and exponent.
static bool matchesHalf(UINT16 bits,float expected) {
    UINT exponent=(bits>>10)&31;
    if (!exponent || exponent==31) return false;
    float value=(1024.f+(bits&1023))*float(1u<<exponent)/33554432.f;
    return (bits&0x8000 ? -value : value)==expected;
}

template<class Map,class Expected>
static bool pixels(const Map &map,UINT mip,UINT channels,Expected expected) {
    const UINT stride=channels ? channels*sizeof(UINT16) : sizeof(float);
    if (!map.pData || map.RowPitch<(4u>>mip)*stride) return false;
    for (UINT y=0;y<(mip ? 1u : 2u);++y) {
        auto row=(const BYTE *)map.pData+y*map.RowPitch;
        for (UINT x=0;x<(4u>>mip);++x) {
            auto color=expected(x,y);
            if (!channels) {
                if (((const float *)row)[x]!=color.r) return false;
            } else {
                auto pixel=(const UINT16 *)(row+x*stride);
                if (!matchesHalf(pixel[0],color.r)) return false;
                if (channels>=2 && !matchesHalf(pixel[1],color.g)) return false;
                if (channels==4 && (!matchesHalf(pixel[2],color.b) || !matchesHalf(pixel[3],color.a))) return false;
            }
        }
    }
    return true;
}

static void ten(ID3D10Device *d,const Format &f) {
    const auto format=f.type;
    const Checks check{f.tenPrefix};
    const UINT required=D3D10_FORMAT_SUPPORT_RENDER_TARGET|D3D10_FORMAT_SUPPORT_BLENDABLE;
    UINT flags=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    D3D10_TEXTURE2D_DESC t={4,2,1,1,format,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    bool ok=check("target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r32Vertex40_code,sizeof(r32Vertex40_code),&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),&ps)==S_OK && ps);
    if (ok) {
        D3D10_VIEWPORT vp={0,0,4,2,0,1};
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
        check("pixels",mapped && pixels(map,0,f.halfChannels,ramp));
        if (mapped) read->Unmap(0);
    }
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (read) read->Release();
    if (image) image->Release();
}

// Check raw codes separately from the normal values in the ramp.
static void clearCases(ID3D11DeviceContext *c,ID3D11RenderTargetView *rt,
                       ID3D11Texture2D *image,ID3D11Texture2D *read,Checks check,UINT channels) {
    static const struct { const char *name; UINT bits; UINT16 code; } cases[]={
        {"round",0x3f801800,0x3c00},
        {"round_negative",0xbf801800,0xbc00},
        {"min_normal",0x38800000,0x0400},
        {"subnormal",0x33800000,0x0001},
        {"underflow",0x33000000,0x0000},
        {"negative_zero",0x80000000,0x8000},
        {"overflow",0x4788b800,0x7bff},
        {"negative_overflow",0xc788b800,0xfbff},
        {"infinity",0x7f800000,0x7c00},
        {"negative_infinity",0xff800000,0xfc00},
        {"nan",0x7fc00000,0x7e00}
    };
    for (auto test:cases) {
        float color[4]={};
        // Exercise both halves of a word with opposing signs.
        UINT bits[]={test.bits,test.bits^0x80000000u,test.bits^0x80000000u,test.bits};
        CopyMemory(color,bits,sizeof(bits));
        c->ClearRenderTargetView(rt,color);
        c->CopySubresourceRegion(read,0,0,0,0,image,0,nullptr);
        D3D11_MAPPED_SUBRESOURCE map={};
        bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
        bool ok=mapped && map.pData && map.RowPitch>=4*channels*sizeof(UINT16);
        for (UINT y=0;y<2 && ok;++y) {
            auto row=(const UINT16 *)((const BYTE *)map.pData+y*map.RowPitch);
            for (UINT i=0;i<4*channels;++i) {
                UINT lane=i%channels;
                UINT code=test.code^((lane==1 || lane==2) ? 0x8000 : 0);
                // NaN payloads need not be identical across devices.
                ok &= test.code==0x7e00 ? (row[i]&0x7fff)>0x7c00 : row[i]==code;
            }
        }
        check(test.name,ok);
        if (mapped) c->Unmap(read,0);
    }
}

// Two slices with a 3 by 2 base and a 1 by 1 tail. Padding in the
// input rows is deliberately different from the logical texels.
static void arrayTransfers(ID3D11Device *d,ID3D11DeviceContext *c,Checks check) {
    UINT16 data[4][2][16];
    D3D11_SUBRESOURCE_DATA initial[4]={};
    for (UINT i=0;i<4;++i) {
        for (UINT y=0;y<2;++y) for (UINT x=0;x<16;++x)
            data[i][y][x]=UINT16(0x3400+i*64+y*16+x);
        initial[i]={data[i],sizeof(data[i][0]),0};
    }
    D3D11_TEXTURE2D_DESC t={3,2,2,2,DXGI_FORMAT_R16G16B16A16_FLOAT,{1,0},
                            D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *image=nullptr,*read=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    D3D11_RENDER_TARGET_VIEW_DESC v={t.Format,D3D11_RTV_DIMENSION_TEXTURE2DARRAY};
    v.Texture2DArray={1,1,1};
    bool ok=check("array",d->CreateTexture2D(&t,initial,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,&v,&rt)==S_OK && rt);
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    if (ok && check("array_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read)) {
        const D3D11_BOX area={1,0,0,3,2,1};
        c->UpdateSubresource(image,2,&area,data[0],sizeof(data[0][0]),0);
        const float color[]={1,-2,0.5f,-4};
        const UINT16 codes[]={0x3c00,0xc000,0x3800,0xc400};
        c->ClearRenderTargetView(rt,color);
        c->CopyResource(read,image);
        const char *names[]={"array_base","array_tail","array_update","array_clear"};
        for (UINT i=0;i<4;++i) {
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,i,D3D11_MAP_READ,0,&map)==S_OK;
            UINT width=i%2 ? 1 : 3, height=i%2 ? 1 : 2;
            bool exact=mapped && map.pData && map.RowPitch>=width*8;
            for (UINT y=0;exact && y<height;++y) {
                auto row=(const UINT16 *)((const BYTE *)map.pData+y*map.RowPitch);
                for (UINT x=0;x<width*4;++x) {
                    UINT16 expected=i==3 ? codes[x] : i==2 && x>=4 ? data[0][y][x-4] : data[i][y][x];
                    exact &= row[x]==expected;
                }
            }
            check(names[i],exact);
            if (mapped) c->Unmap(read,i);
        }
    }
    if (rt) rt->Release();
    if (read) read->Release();
    if (image) image->Release();
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c,const Format &f) {
    const auto format=f.type;
    const bool half=f.halfChannels!=0;
    const bool rgba=f.halfChannels==4;
    const bool multiChannel=f.halfChannels>=2;
    const Checks check{f.prefix};
    if (rgba) arrayTransfers(d,c,check);
    const UINT required=D3D11_FORMAT_SUPPORT_RENDER_TARGET|D3D11_FORMAT_SUPPORT_BLENDABLE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE|D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD|
        D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT flags=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL) &&
        bool(flags&D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON)==!half);
    UINT quality=0;
    check("quality",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && quality>0);
    D3D11_TEXTURE2D_DESC t={4,2,1,1,f.storage,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    auto invalid=t;
    invalid.BindFlags|=D3D11_BIND_DEPTH_STENCIL;
    check("conflict",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    if (multiChannel) {
        invalid.BindFlags=D3D11_BIND_DEPTH_STENCIL;
        check("typeless_depth",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    } else {
        invalid.Format=half ? DXGI_FORMAT_D16_UNORM : DXGI_FORMAT_D32_FLOAT;
        invalid.BindFlags=D3D11_BIND_RENDER_TARGET;
        check("depth_as_color",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    }

    if (half) {
        invalid.Format=format;
        invalid.BindFlags=D3D11_BIND_DEPTH_STENCIL;
        check("invalid_depth",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    }
    ID3D11Texture2D *image=nullptr,*read=nullptr,*other=nullptr,*multi=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*alt=nullptr,*ms=nullptr;
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr,*load=nullptr;
    D3D11_RENDER_TARGET_VIEW_DESC v={format,D3D11_RTV_DIMENSION_TEXTURE2D};
    bool ok=check("typeless",d->CreateTexture2D(&t,nullptr,&other)==S_OK && other);
    if (ok) {
        check("no_infer",d->CreateRenderTargetView(other,nullptr,nullptr)==E_INVALIDARG);
        auto bad=v;
        bad.Format=multiChannel ? DXGI_FORMAT_R32_FLOAT : half ? DXGI_FORMAT_D16_UNORM : DXGI_FORMAT_D32_FLOAT;
        check("wrong_view",d->CreateRenderTargetView(other,&bad,nullptr)==E_INVALIDARG);
        ok &= check("typed_view",d->CreateRenderTargetView(other,&v,&alt)==S_OK && alt);
        if (multiChannel) {
            D3D11_SHADER_RESOURCE_VIEW_DESC desc={format,D3D11_SRV_DIMENSION_TEXTURE2D};
            desc.Texture2D.MipLevels=1;
            ID3D11ShaderResourceView *view=nullptr;
            check("typed_srv",d->CreateShaderResourceView(other,&desc,&view)==S_OK && view);
            if (view) view->Release();
            desc.Format=DXGI_FORMAT_R32_FLOAT;
            check("wrong_srv",d->CreateShaderResourceView(other,&desc,nullptr)==E_INVALIDARG);
        }
    }
    t.Format=format;
    auto md=t;
    md.SampleDesc.Count=4;
    t.MipLevels=3;
    t.MiscFlags=D3D11_RESOURCE_MISC_GENERATE_MIPS;
    ok &= check("mips",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt &&
                d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv);
    t.Usage=D3D11_USAGE_STAGING;
    t.MiscFlags=t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r32Vertex40_code,sizeof(r32Vertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(r32Read40_code,sizeof(r32Read40_code),nullptr,&load)==S_OK && load);
    ok &= check("multi",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&ms)==S_OK && ms);
    if (ok) {
        auto checkLevel=[&](const char *name,ID3D11Texture2D *source,UINT mip,auto expected) {
            c->CopySubresourceRegion(read,mip,0,0,0,source,mip,nullptr);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,mip,D3D11_MAP_READ,0,&map)==S_OK;
            check(name,mapped && pixels(map,mip,f.halfChannels,expected));
            if (mapped) c->Unmap(read,mip);
        };
        D3D11_VIEWPORT vp={0,0,4,2,0,1};
        c->RSSetViewports(1,&vp);
        c->VSSetShader(vs,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        auto draw=[&](ID3D11RenderTargetView *target,ID3D11PixelShader *shader) {
            c->PSSetShader(shader,nullptr,0);
            c->OMSetRenderTargets(1,&target,nullptr);
            c->Draw(4,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        if (half) clearCases(c,rt,image,read,check,f.halfChannels);
        const float clear[]={-4.25f,1,2,3};
        c->ClearRenderTargetView(alt,clear);
        checkLevel("clear",other,0,[](UINT,UINT) { return Color{-4.25f,1,2,3}; });
        draw(rt,ps);
        checkLevel("pixels",image,0,ramp);
        c->GenerateMips(srv);
        checkLevel("mip1",image,1,[](UINT x,UINT) { return Color{0.875f+4*x,1.25f-2*x,0.625f+x,0.5f}; });
        checkLevel("mip2",image,2,[](UINT,UINT) { return Color{2.875f,0.25f,1.125f,0.5f}; });

        D3D11_BOX area={1,0,0,3,1,1};
        c->CopySubresourceRegion(other,0,2,1,0,image,0,&area);
        checkLevel("region",other,0,[](UINT x,UINT y) {
            return y==1 && x>=2 ? ramp(x-1,0) : Color{-4.25f,1,2,3};
        });
        c->PSSetShaderResources(0,1,&srv);
        if (half) {
            ID3D11VertexShader *uv=nullptr;
            ID3D11PixelShader *sample=nullptr;
            ID3D11SamplerState *sampler=nullptr;
            D3D11_SAMPLER_DESC s={D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,D3D11_TEXTURE_ADDRESS_CLAMP,
                D3D11_TEXTURE_ADDRESS_CLAMP,D3D11_TEXTURE_ADDRESS_CLAMP,0,1,D3D11_COMPARISON_NEVER};
            const float offset[]={.125f,0,0,0};
            auto cb=make_buffer(d,offset,sizeof(offset),D3D11_BIND_CONSTANT_BUFFER);
            if (check("filter",cb && d->CreateSamplerState(&s,&sampler)==S_OK && sampler &&
                d->CreateVertexShader(rgbUV40_code,sizeof(rgbUV40_code),nullptr,&uv)==S_OK && uv &&
                d->CreatePixelShader(rgbSample40_code,sizeof(rgbSample40_code),nullptr,&sample)==S_OK && sample)) {
                c->VSSetShader(uv,nullptr,0);
                c->VSSetConstantBuffers(0,1,&cb);
                c->PSSetSamplers(0,1,&sampler);
                c->ClearRenderTargetView(alt,clear);
                draw(alt,sample);
                checkLevel("linear",other,0,[](UINT x,UINT y) {
                    auto a=ramp(x,y), b=ramp(x==3 ? x : x+1,y);
                    return Color{(a.r+b.r)*0.5f,(a.g+b.g)*0.5f,(a.b+b.b)*0.5f,0.5f};
                });
                c->VSSetShader(vs,nullptr,0);
            }
            if (cb) cb->Release();
            if (sampler) sampler->Release();
            if (sample) sample->Release();
            if (uv) uv->Release();
        }
        c->ClearRenderTargetView(alt,clear);
        draw(alt,load);
        // The shader broadcasts the sum of all four components.
        auto loaded=[&](UINT x,UINT y) {
            auto p=ramp(x,y);
            float sum=p.r+(multiChannel ? p.g : 0)+(rgba ? p.b+p.a : 1);
            return Color{sum,sum,sum,sum};
        };
        checkLevel("load",other,0,loaded);
        ID3D11ShaderResourceView *empty=nullptr;
        c->PSSetShaderResources(0,1,&empty);

        static D3D11_BLEND_DESC b;
        auto &slot=b.RenderTarget[0];
        slot.SrcBlend=D3D11_BLEND_SRC_ALPHA;
        slot.DestBlend=slot.SrcBlendAlpha=slot.DestBlendAlpha=D3D11_BLEND_ONE;
        slot.BlendOp=slot.BlendOpAlpha=D3D11_BLEND_OP_ADD;
        auto blend=[&](const char *name,BYTE mask) {
            slot.BlendEnable=TRUE;
            slot.RenderTargetWriteMask=mask;
            ID3D11BlendState *state=nullptr;
            if (!check(name,d->CreateBlendState(&b,&state)==S_OK && state)) return;
            c->OMSetBlendState(state,nullptr,~0u);
            state->Release();
            draw(alt,ps);
            c->OMSetBlendState(nullptr,nullptr,~0u);
        };
        blend("alpha_mask",D3D11_COLOR_WRITE_ENABLE_ALPHA);
        auto alphaBlend=[&](UINT x,UINT y) {
            auto p=loaded(x,y);
            p.a+=0.5f;
            return p;
        };
        checkLevel("masked",other,0,alphaBlend);
        blend("add",D3D11_COLOR_WRITE_ENABLE_RED);
        auto redBlend=[&](UINT x,UINT y) {
            auto p=alphaBlend(x,y);
            p.r+=0.5f*ramp(x,y).r;
            return p;
        };
        checkLevel("blended",other,0,redBlend);
        if (multiChannel) {
            blend("green_add",D3D11_COLOR_WRITE_ENABLE_GREEN);
            auto greenBlend=[&](UINT x,UINT y) {
                auto p=redBlend(x,y);
                p.g+=0.5f*ramp(x,y).g;
                return p;
            };
            checkLevel("green_blended",other,0,greenBlend);
            if (rgba) {
                blend("blue_add",D3D11_COLOR_WRITE_ENABLE_BLUE);
                checkLevel("blue_blended",other,0,[&](UINT x,UINT y) {
                    auto p=greenBlend(x,y);
                    p.b+=0.5f*ramp(x,y).b;
                    return p;
                });
            }
        }

        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,ps);
        c->ResolveSubresource(other,0,multi,0,format);
        checkLevel("resolve",other,0,[](UINT x,UINT y) {
            auto p=ramp(x,y);
            return Color{(p.r-4.25f)*0.5f,(p.g+1)*0.5f,(p.b+2)*0.5f,1.75f};
        });
        if (multiChannel) {
            msaa::maskedSamples(d,c,multi,rgba ? "rgba16_ms_view" : "rg16_ms_view",[&](ID3D11PixelShader *fetch,bool drawn) {
                draw(rt,fetch);
                checkLevel(drawn ? "ms_drawn" : "ms_clear",image,0,[&](UINT,UINT) {
                    return drawn ? ramp(2,1) : Color{-4.25f,1,2,3};
                });
            });
        }
        c->ClearState();
    }
    if (load) load->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (srv) srv->Release();
    if (ms) ms->Release();
    if (alt) alt->Release();
    if (rt) rt->Release();
    if (multi) multi->Release();
    if (other) other->Release();
    if (read) read->Release();
    if (image) image->Release();
}
}
