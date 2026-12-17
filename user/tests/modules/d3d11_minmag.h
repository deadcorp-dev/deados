// Included inside offsets. Exercise min/mag selection independently of mip choice.
namespace minmag {
using addressing::average;

static UINT bilinear(UINT mip, UINT x, UINT y) {
    return average(average(color(mip,x-1,y-1),color(mip,x,y-1)),
                   average(color(mip,x-1,y),color(mip,x,y)));
}

template<class Draw>
static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11PixelShader *level, ID3D11ShaderResourceView *srv, Draw &draw) {
    constexpr auto minLinear = D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT;
    constexpr auto magLinear = D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT;
    D3D11_SAMPLER_DESC sd = {};
    sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_WRAP;
    sd.MaxAnisotropy = 1;
    sd.ComparisonFunc = D3D11_COMPARISON_NEVER;
    auto create = [&](D3D11_FILTER filter, ID3D11SamplerState **out, float bias = 0,
                      float low = -8, float high = 8) {
        sd.Filter = filter;
        sd.MipLODBias = bias;
        sd.MinLOD = low;
        sd.MaxLOD = high;
        if (d->CreateSamplerState(&sd,out) != S_OK || !*out) return false;
        D3D11_SAMPLER_DESC got = {};
        (*out)->GetDesc(&got);
        return got.Filter == filter && got.MinLOD == low && got.MaxLOD == high && got.MipLODBias == bias;
    };
    ID3D11SamplerState *shrink = nullptr, *grow = nullptr, *smooth = nullptr, *blend = nullptr;
    ID3D11SamplerState *add = nullptr, *subtract = nullptr, *floor = nullptr, *limit = nullptr;
    bool ok = check("mm_min_desc", create(minLinear,&shrink));
    ok &= check("mm_mag_desc", create(magLinear,&grow));
    ok &= check("mm_smooth_desc", create(D3D11_FILTER_MIN_LINEAR_MAG_POINT_MIP_LINEAR,&smooth));
    ok &= check("mm_blend_desc", create(D3D11_FILTER_MIN_POINT_MAG_MIP_LINEAR,&blend));
    ok &= check("mm_positive", create(minLinear,&add,.25f));
    ok &= check("mm_negative", create(minLinear,&subtract,-.25f));
    ok &= check("mm_floor", create(minLinear,&floor,0,.25f));
    ok &= check("mm_limit", create(minLinear,&limit,0,-8,0));
    ID3D11PixelShader *scaled = nullptr;
    ok &= check("mm_shader", d->CreatePixelShader(scaledUV_code,sizeof(scaledUV_code),nullptr,&scaled) == S_OK && scaled);
    ID3D11Resource *resource = nullptr;
    srv->GetResource(&resource);
    ID3D11ShaderResourceView *only = nullptr;
    D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_SRV_DIMENSION_TEXTURE2D};
    s.Texture2D = {0,1};
    ok &= check("mm_view", resource && d->CreateShaderResourceView(resource,&s,&only) == S_OK && only);
    if (resource) resource->Release();
    if (ok) {
        auto sample = [&](ID3D11SamplerState *state, float lod, UINT expected) {
            const float uv[] = {.25f,.75f,0,lod};
            return draw(level,state,uv,Constant,expected);
        };
        UINT p0 = color(0,7,4), p1 = color(1,5,1);
        UINT b0 = bilinear(0,7,4), b1 = bilinear(1,5,1);
        check("mm_grow", sample(grow,-1,b0));
        check("mm_zero", sample(shrink,0,p0));
        check("mm_zero_reverse", sample(grow,0,b0));
        check("mm_before_round", sample(shrink,.25f,b0));
        check("mm_before_round_reverse", sample(grow,.25f,p0));
        check("mm_coarse", sample(shrink,1,b1));
        check("mm_coarse_reverse", sample(grow,1,p1));
        check("mm_linear_mips", sample(smooth,.5f,average(b0,b1)));
        check("mm_point_mips", sample(blend,.5f,average(p0,p1)));
        check("mm_bias_up", sample(add,0,b0));
        check("mm_bias_down", sample(subtract,.25f,p0));
        check("mm_lower_bound", sample(floor,-1,b0));
        check("mm_upper_bound", sample(limit,1,p0));
        c->PSSetShaderResources(127,1,&only);
        check("mm_one_level", sample(shrink,1,b0));
        // Two texels per pixel on both axes with a single visible level.
        const float span[] = {8,12,0,0};
        check("mm_implicit_point", draw(scaled,grow,span,ShrinkPoint));
        check("mm_implicit_linear", draw(scaled,shrink,span,ShrinkLinear));
        if (check("mm_present", present_frame(chain))) Sleep(1500);
        c->PSSetShaderResources(127,1,&srv);
    }
    if (only) only->Release();
    if (scaled) scaled->Release();
    ID3D11SamplerState *states[] = {shrink,grow,smooth,blend,add,subtract,floor,limit};
    for (auto state : states) if (state) state->Release();
}
}
