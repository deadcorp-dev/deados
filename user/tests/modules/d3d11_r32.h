// The full-screen strip spans a 4 by 2 viewport. Binary fractions keep
// the expected values exactly representable through filtering and blending.
namespace float_target {
static float red(UINT x,UINT y) {
    return 2.f*x+4.f*y-2.125f;
}

template<class Map,class Expected>
static bool pixels(const Map &map,UINT mip,bool half,Expected expected) {
    const UINT stride=half ? sizeof(UINT16) : sizeof(float);
    if (!map.pData || map.RowPitch<(4u>>mip)*stride) return false;
    for (UINT y=0;y<(mip ? 1u : 2u);++y) {
        auto row=(const BYTE *)map.pData+y*map.RowPitch;
        for (UINT x=0;x<(4u>>mip);++x) {
            float value;
            if (half) {
                // All ramp results are normal binary16 numbers. Reconstruct
                // the value arithmetically from its significand and exponent.
                UINT bits=((const UINT16 *)row)[x], exponent=(bits>>10)&31;
                if (!exponent || exponent==31) return false;
                value=(1024.f+(bits&1023))*float(1u<<exponent)/33554432.f;
                if (bits&0x8000) value=-value;
            } else {
                value=((const float *)row)[x];
            }
            if (value!=expected(x,y)) return false;
        }
    }
    return true;
}

static void ten(ID3D10Device *d,DXGI_FORMAT format) {
    const bool half=format==DXGI_FORMAT_R16_FLOAT;
    const UINT required=D3D10_FORMAT_SUPPORT_RENDER_TARGET|D3D10_FORMAT_SUPPORT_BLENDABLE;
    UINT flags=0;
    check(half?"ten_f16_caps":"ten_r32_caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required);
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    D3D10_TEXTURE2D_DESC t={4,2,1,1,format,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    bool ok=check(half?"ten_f16_target":"ten_r32_target",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check(half?"ten_f16_resources":"ten_r32_resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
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
        check(half?"ten_f16_pixels":"ten_r32_pixels",mapped && pixels(map,0,half,red));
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
                       ID3D11Texture2D *image,ID3D11Texture2D *read) {
    static const struct { const char *name; UINT bits; UINT16 code; } cases[]={
        {"f16_round",0x3f801800,0x3c00},
        {"f16_round_negative",0xbf801800,0xbc00},
        {"f16_min_normal",0x38800000,0x0400},
        {"f16_subnormal",0x33800000,0x0001},
        {"f16_underflow",0x33000000,0x0000},
        {"f16_negative_zero",0x80000000,0x8000},
        {"f16_overflow",0x4788b800,0x7bff},
        {"f16_negative_overflow",0xc788b800,0xfbff},
        {"f16_infinity",0x7f800000,0x7c00},
        {"f16_negative_infinity",0xff800000,0xfc00},
        {"f16_nan",0x7fc00000,0x7e00}
    };
    for (auto test:cases) {
        float color[4]={};
        CopyMemory(color,&test.bits,sizeof(float));
        c->ClearRenderTargetView(rt,color);
        c->CopySubresourceRegion(read,0,0,0,0,image,0,nullptr);
        D3D11_MAPPED_SUBRESOURCE map={};
        bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
        bool ok=mapped && map.pData && map.RowPitch>=4*sizeof(UINT16);
        for (UINT y=0;y<2 && ok;++y) {
            auto row=(const UINT16 *)((const BYTE *)map.pData+y*map.RowPitch);
            for (UINT x=0;x<4;++x) {
                // NaN payloads need not be identical across devices.
                ok &= test.code==0x7e00 ? (row[x]&0x7fff)>0x7c00 : row[x]==test.code;
            }
        }
        check(test.name,ok);
        if (mapped) c->Unmap(read,0);
    }
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c,DXGI_FORMAT format) {
    const bool half=format==DXGI_FORMAT_R16_FLOAT;
    const UINT required=D3D11_FORMAT_SUPPORT_RENDER_TARGET|D3D11_FORMAT_SUPPORT_BLENDABLE|
        D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET|D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE|
        D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE|D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD|
        D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT flags=0;
    check(half?"f16_caps":"r32_caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required &&
        !(flags&D3D11_FORMAT_SUPPORT_DEPTH_STENCIL) &&
        bool(flags&D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON)==!half);
    UINT quality=0;
    check(half?"f16_quality":"r32_quality",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && quality>0);
    D3D11_TEXTURE2D_DESC t={4,2,1,1,half ? DXGI_FORMAT_R16_TYPELESS : DXGI_FORMAT_R32_TYPELESS,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    auto invalid=t;
    invalid.BindFlags|=D3D11_BIND_DEPTH_STENCIL;
    check(half?"f16_conflict":"r32_conflict",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    invalid.Format=half ? DXGI_FORMAT_D16_UNORM : DXGI_FORMAT_D32_FLOAT;
    invalid.BindFlags=D3D11_BIND_RENDER_TARGET;
    check(half?"f16_depth_as_color":"r32_depth_as_color",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);

    if (half) {
        invalid.Format=format;
        invalid.BindFlags=D3D11_BIND_DEPTH_STENCIL;
        check("f16_invalid_depth",d->CreateTexture2D(&invalid,nullptr,nullptr)==E_INVALIDARG);
    }
    ID3D11Texture2D *image=nullptr,*read=nullptr,*other=nullptr,*multi=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*alt=nullptr,*ms=nullptr;
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr,*load=nullptr;
    D3D11_RENDER_TARGET_VIEW_DESC v={format,D3D11_RTV_DIMENSION_TEXTURE2D};
    bool ok=check(half?"f16_typeless":"r32_typeless",d->CreateTexture2D(&t,nullptr,&other)==S_OK && other);
    if (ok) {
        check(half?"f16_no_infer":"r32_no_infer",d->CreateRenderTargetView(other,nullptr,nullptr)==E_INVALIDARG);
        auto bad=v;
        bad.Format=half ? DXGI_FORMAT_D16_UNORM : DXGI_FORMAT_D32_FLOAT;
        check(half?"f16_wrong_view":"r32_wrong_view",d->CreateRenderTargetView(other,&bad,nullptr)==E_INVALIDARG);
        ok &= check(half?"f16_typed_view":"r32_typed_view",d->CreateRenderTargetView(other,&v,&alt)==S_OK && alt);
    }
    t.Format=format;
    auto md=t;
    md.SampleDesc.Count=4;
    t.MipLevels=3;
    t.MiscFlags=D3D11_RESOURCE_MISC_GENERATE_MIPS;
    ok &= check(half?"f16_mips":"r32_mips",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                d->CreateRenderTargetView(image,nullptr,&rt)==S_OK && rt &&
                d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv);
    t.Usage=D3D11_USAGE_STAGING;
    t.MiscFlags=t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check(half?"f16_resources":"r32_resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r32Vertex40_code,sizeof(r32Vertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(r32Color40_code,sizeof(r32Color40_code),nullptr,&ps)==S_OK && ps &&
        d->CreatePixelShader(r32Read40_code,sizeof(r32Read40_code),nullptr,&load)==S_OK && load);
    ok &= check(half?"f16_multi":"r32_multi",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&ms)==S_OK && ms);
    if (ok) {
        auto checkLevel=[&](const char *name,ID3D11Texture2D *source,UINT mip,auto expected) {
            c->CopySubresourceRegion(read,mip,0,0,0,source,mip,nullptr);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,mip,D3D11_MAP_READ,0,&map)==S_OK;
            check(name,mapped && pixels(map,mip,half,expected));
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
        if (half) clearCases(c,rt,image,read);
        const float clear[]={-4.25f,1,2,3};
        c->ClearRenderTargetView(alt,clear);
        checkLevel(half?"f16_clear":"r32_clear",other,0,[](UINT,UINT) { return -4.25f; });
        draw(rt,ps);
        checkLevel(half?"f16_pixels":"r32_pixels",image,0,red);
        c->GenerateMips(srv);
        checkLevel(half?"f16_mip1":"r32_mip1",image,1,[](UINT x,UINT) { return 0.875f+4*x; });
        checkLevel(half?"f16_mip2":"r32_mip2",image,2,[](UINT,UINT) { return 2.875f; });

        D3D11_BOX area={1,0,0,3,1,1};
        c->CopySubresourceRegion(other,0,2,1,0,image,0,&area);
        checkLevel(half?"f16_region":"r32_region",other,0,[](UINT x,UINT y) {
            return y==1 && x>=2 ? red(x-1,0) : -4.25f;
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
            if (check("f16_filter",cb && d->CreateSamplerState(&s,&sampler)==S_OK && sampler &&
                d->CreateVertexShader(rgbUV40_code,sizeof(rgbUV40_code),nullptr,&uv)==S_OK && uv &&
                d->CreatePixelShader(rgbSample40_code,sizeof(rgbSample40_code),nullptr,&sample)==S_OK && sample)) {
                c->VSSetShader(uv,nullptr,0);
                c->VSSetConstantBuffers(0,1,&cb);
                c->PSSetSamplers(0,1,&sampler);
                c->ClearRenderTargetView(alt,clear);
                draw(alt,sample);
                checkLevel("f16_linear",other,0,[](UINT x,UINT y) {
                    return red(x,y)+(x==3 ? 0.f : 1.f);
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
        checkLevel(half?"f16_load":"r32_load",other,0,[](UINT x,UINT y) { return red(x,y)+1; });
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
        blend(half?"f16_alpha_mask":"r32_alpha_mask",D3D11_COLOR_WRITE_ENABLE_ALPHA);
        checkLevel(half?"f16_masked":"r32_masked",other,0,[](UINT x,UINT y) { return red(x,y)+1; });
        blend(half?"f16_add":"r32_add",D3D11_COLOR_WRITE_ENABLE_RED);
        checkLevel(half?"f16_blended":"r32_blended",other,0,[](UINT x,UINT y) { return 1.5f*red(x,y)+1; });

        c->ClearRenderTargetView(ms,clear);
        c->OMSetBlendState(nullptr,nullptr,5);
        draw(ms,ps);
        c->ResolveSubresource(other,0,multi,0,format);
        checkLevel(half?"f16_resolve":"r32_resolve",other,0,[](UINT x,UINT y) { return (red(x,y)-4.25f)*0.5f; });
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
