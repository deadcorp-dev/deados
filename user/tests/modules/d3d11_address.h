// Included inside offsets. Reuse its 16x8 texture, quad and staging check.
namespace addressing {
static_assert(sizeof(D3D11_SAMPLER_DESC) == 52 && offsetof(D3D11_SAMPLER_DESC, BorderColor) == 28);

static UINT average(UINT a, UINT b) {
    // All channels in these test pairs have even sums.
    return (a & b) + (((a ^ b) & 0xfefefefe) >> 1);
}

template<class Draw>
static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11PixelShader *level, ID3D11ShaderResourceView *srv, Draw &draw) {
    ID3D11PixelShader *scaled = nullptr;
    if (!check("address_shader", d->CreatePixelShader(scaledUV_code, sizeof(scaledUV_code),
                                                       nullptr, &scaled) == S_OK && scaled)) return;
    constexpr auto mirror = D3D11_TEXTURE_ADDRESS_MIRROR;
    constexpr auto once = D3D11_TEXTURE_ADDRESS_MIRROR_ONCE;
    constexpr auto border = D3D11_TEXTURE_ADDRESS_BORDER;
    constexpr auto linear = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    constexpr auto point = D3D11_FILTER_MIN_MAG_MIP_POINT;
    D3D11_SAMPLER_DESC sd = {};
    sd.MaxAnisotropy = 1;
    sd.ComparisonFunc = D3D11_COMPARISON_NEVER;
    sd.MaxLOD = 8;
    sd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sd.BorderColor[0] = 200.f/255;
    sd.BorderColor[1] = 40.f/255;
    sd.BorderColor[2] = 152.f/255;
    sd.BorderColor[3] = 127.f/255;
    auto create = [&](D3D11_TEXTURE_ADDRESS_MODE u, D3D11_TEXTURE_ADDRESS_MODE v,
                      D3D11_FILTER filter, ID3D11SamplerState **out) {
        sd.AddressU = u;
        sd.AddressV = v;
        sd.Filter = filter;
        return d->CreateSamplerState(&sd, out) == S_OK && *out;
    };
    ID3D11SamplerState *repeat = nullptr, *single = nullptr, *outside = nullptr;
    ID3D11SamplerState *soft = nullptr, *seam = nullptr, *mixed = nullptr;
    check("address_mirror", create(mirror,mirror,point,&repeat));
    check("address_once", create(once,once,point,&single));
    check("address_border", create(border,border,point,&outside));
    check("address_linear", create(border,border,linear,&soft));
    check("address_seam", create(mirror,mirror,linear,&seam));
    check("address_mixed", create(mirror,border,point,&mixed));
    if (check("address_ready", repeat && single && outside && soft && seam && mixed)) {
        D3D11_SAMPLER_DESC got = {};
        mixed->GetDesc(&got);
        bool match = got.AddressU == mirror && got.AddressV == border && got.AddressW == sd.AddressW;
        for (UINT i = 0; i < 4; ++i) match &= got.BorderColor[i] == sd.BorderColor[i];
        check("address_desc", match);
        ID3D11SamplerState *other = nullptr;
        check("address_reuse", d->CreateSamplerState(&sd,&other) == S_OK && other == mixed);
        if (other) other->Release();
        other = nullptr;
        sd.BorderColor[3] = 0;
        check("address_distinct", d->CreateSamplerState(&sd,&other) == S_OK && other && other != mixed);
        if (other) other->Release();

        // Walk from (-1,-1) to (3,2) across the entire screen patch.
        const float span[] = {4,3,-1,-1};
        check("address_tiles", draw(scaled, repeat, span, Mirror));
        check("address_single", draw(scaled, single, span, MirrorOnce));
        const float origin[] = {0,0,0,0}, end[] = {0,0,1,1};
        const float negative[] = {0,0,-1.25f,-2.25f};
        check("address_negative", draw(scaled, repeat, negative, Constant, color(0,12,1)));
        check("address_once_clamp", draw(scaled, single, negative, Constant, color(0,15,7)));
        check("address_high", draw(scaled, outside, end, Constant, borderColor));
        check("address_low", draw(scaled, outside, origin, Constant, color(0,0,0)));
        check("address_fold", draw(scaled, seam, end, Constant, color(0,15,7)));
        const float left[] = {0,0,0,2.5f/8};
        check("address_edge", draw(scaled, soft, left, Constant, average(color(0,0,2),borderColor)));
        UINT corner = average(average(color(0,0,0),borderColor),borderColor);
        check("address_corner", draw(scaled, soft, origin, Constant, corner));

        // offsetLevel shifts by (+3,-2) independently at each level.
        const float shifted[] = {-2.5f/16,2.5f/8,0,0};
        check("address_back_inside", draw(level, outside, shifted, Constant, color(0,0,0)));
        const float past[] = {15.5f/16,.5f/8,0,0};
        check("address_shifted_border", draw(level, outside, past, Constant, borderColor));
        check("address_shifted_mirror", draw(level, repeat, past, Constant, color(0,13,1)));
        check("address_shifted_once", draw(level, single, past, Constant, color(0,15,1)));
        const float halfway[] = {-.125f,.375f,0,.5f};
        // Fine taps cover (0,0)..(1,1). The coarse sample lands in the border.
        UINT fine = average(average(color(0,0,0),color(0,1,0)),average(color(0,0,1),color(0,1,1)));
        check("address_two_levels", draw(level, soft, halfway, Constant, average(fine,borderColor)));
        ID3D11ShaderResourceView *none = nullptr;
        c->PSSetShaderResources(127,1,&none);
        check("address_null", draw(scaled, outside, end, Constant, 0));
        c->PSSetShaderResources(127,1,&srv);
        check("address_axes", draw(scaled, mixed, span, MirrorBorder));
        mixed->Release();
        ID3D11SamplerState *held = nullptr;
        c->PSGetSamplers(14,1,&held);
        check("address_retained", held == mixed);
        if (held) held->Release();
        mixed = nullptr;
        if (check("address_present", present_frame(chain))) Sleep(1500);
    }
    if (mixed) mixed->Release();
    if (seam) seam->Release();
    if (soft) soft->Release();
    if (outside) outside->Release();
    if (single) single->Release();
    if (repeat) repeat->Release();
    scaled->Release();
}
}
