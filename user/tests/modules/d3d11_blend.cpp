// The same SM4 shaders, geometry and reference colors exercise three
// generations of SDK blend descriptors on WARP and the guest.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d11.h>
#include <d3d10_1.h>
#include <type_traits>
#include "blend_vs.h"
#include "blend_ps.h"
#include "sample_ps.h"
#include "strip_ps.h"
#include "modulate_ps.h"
#include "pair_ps.h"
#include "dual_ps.h"
#include "tint_first_ps.h"
#include "tint_product_ps.h"
#include "product_ps.h"
#include "mrtVertex40.h"
#include "mrtPixel40.h"
#include "mrtLast40.h"

extern "C" bool d3d9_report(const char *, bool);
#pragma function(memset)
extern "C" void *memset(void *dst, int value, size_t count) {
    auto p = static_cast<volatile BYTE *>(dst);
    while (count--) *p++ = BYTE(value);
    return dst;
}

static bool outputs_ok = true;
static bool check(const char *label, bool ok) {
    outputs_ok &= d3d9_report(label, ok);
    return ok;
}
#include "d3d11_mrt.h"

static_assert(sizeof(D3D10_BLEND_DESC) == 68 && offsetof(D3D10_BLEND_DESC, RenderTargetWriteMask) == 60);
static_assert(sizeof(D3D10_BLEND_DESC1) == 264 && sizeof(D3D11_BLEND_DESC) == 264);
static_assert(sizeof(D3D11_RENDER_TARGET_BLEND_DESC) == 32 &&
              offsetof(D3D11_RENDER_TARGET_BLEND_DESC, RenderTargetWriteMask) == 28);

struct Color {
    float r, g, b, a;
};
struct Vertex {
    float x, y, z, w;
    Color color;
};

static constexpr Color rgba(UINT r, UINT g, UINT b, UINT a = 255) {
    return {r / 255.f, g / 255.f, b / 255.f, a / 255.f};
}

static constexpr UINT pack(UINT r, UINT g, UINT b, UINT a = 255) {
    return r | (g << 8) | (b << 16) | (a << 24);
}

// Exact rational channel values before UNORM8 conversion. WARP and
// native Intel can round a perspective product to adjacent codes.
// D3D11.3 section 3.2.3.6 permits an error of 0.6 on the integer side.
struct Products {
    UINT r, g;
    bool perspective;

    bool matches(UINT value) const {
        UINT d = (r + g) * (r + g);
        auto channel = [&](UINT shift, UINT v) {
            UINT byte = value >> shift & 255;
            if (!perspective) return byte == (v*255 + d/2) / d;
            UINT a = byte*d, b = v*255;
            return 5 * (a < b ? b - a : a - b) <= 3*d;
        };
        return channel(0, r*r) && channel(8, r*g) &&
               channel(16, g*r) && channel(24, g*g) &&
               ((value >> 8) & 255) == ((value >> 16) & 255);
    }
};

static bool matchesPixel(UINT value, Products p) { return p.matches(value); }
static bool matchesPixel(UINT value, UINT expected) { return value == expected; }

struct Blend {
    D3D11_BLEND src, dst;
    D3D11_BLEND_OP op;
    D3D11_BLEND sa = D3D11_BLEND_ZERO, da = D3D11_BLEND_ONE;
    D3D11_BLEND_OP alpha = D3D11_BLEND_OP_ADD;
    BYTE mask = 15;

    template<class T> void factors(T &b) const {
        b.SrcBlend = decltype(b.SrcBlend)(src);
        b.DestBlend = decltype(b.DestBlend)(dst);
        b.BlendOp = decltype(b.BlendOp)(op);
        b.SrcBlendAlpha = decltype(b.SrcBlendAlpha)(sa);
        b.DestBlendAlpha = decltype(b.DestBlendAlpha)(da);
        b.BlendOpAlpha = decltype(b.BlendOpAlpha)(alpha);
    }

    template<class T> bool matches(const T &b) const {
        return UINT(b.SrcBlend) == src && UINT(b.DestBlend) == dst && UINT(b.BlendOp) == op &&
               UINT(b.SrcBlendAlpha) == sa && UINT(b.DestBlendAlpha) == da && UINT(b.BlendOpAlpha) == alpha;
    }
};

#define CHECK(label, condition) do { if (!d3d9_report(#label, !!(condition))) return false; } while (0)

template<int api, class Device, class Context>
static bool run(Device *d, Context *c, IDXGISwapChain *chain) {
    constexpr bool eleven = api == 11;
    constexpr bool bgra = api != 10;
    using Tex = std::conditional_t<eleven, ID3D11Texture2D, ID3D10Texture2D>;
    using Desc = std::conditional_t<eleven, D3D11_TEXTURE2D_DESC, D3D10_TEXTURE2D_DESC>;
    using RTV = std::conditional_t<eleven, ID3D11RenderTargetView, ID3D10RenderTargetView>;
    using DSV = std::conditional_t<eleven, ID3D11DepthStencilView, ID3D10DepthStencilView>;
    using VS = std::conditional_t<eleven, ID3D11VertexShader, ID3D10VertexShader>;
    using PS = std::conditional_t<eleven, ID3D11PixelShader, ID3D10PixelShader>;
    using Layout = std::conditional_t<eleven, ID3D11InputLayout, ID3D10InputLayout>;
    using Attr = std::conditional_t<eleven, D3D11_INPUT_ELEMENT_DESC, D3D10_INPUT_ELEMENT_DESC>;
    using Buffer = std::conditional_t<eleven, ID3D11Buffer, ID3D10Buffer>;
    using BufferDesc = std::conditional_t<eleven, D3D11_BUFFER_DESC, D3D10_BUFFER_DESC>;
    using Box = std::conditional_t<eleven, D3D11_BOX, D3D10_BOX>;
    using Init = std::conditional_t<eleven, D3D11_SUBRESOURCE_DATA, D3D10_SUBRESOURCE_DATA>;
    using Viewport = std::conditional_t<eleven, D3D11_VIEWPORT, D3D10_VIEWPORT>;
    using State = std::conditional_t<eleven, ID3D11BlendState, ID3D10BlendState>;
    using State1 = std::conditional_t<api == 101, ID3D10BlendState1, State>;
    using BlendDesc = std::conditional_t<eleven, D3D11_BLEND_DESC,
                      std::conditional_t<api == 101, D3D10_BLEND_DESC1, D3D10_BLEND_DESC>>;

    Tex *back = nullptr, *depth = nullptr, *colorRead = nullptr, *depthRead = nullptr;
    RTV *rt = nullptr;
    DSV *ds = nullptr;
    CHECK(om_target, chain->GetBuffer(0, IID_PPV_ARGS(&back)) == S_OK && back &&
          d->CreateRenderTargetView(back, nullptr, &rt) == S_OK && rt);
    Desc desc = {};
    back->GetDesc(&desc);
    auto staging = [&](Tex **out) {
        auto stagingDesc = desc;
        stagingDesc.Usage = decltype(desc.Usage)(D3D11_USAGE_STAGING);
        stagingDesc.BindFlags = 0;
        stagingDesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        stagingDesc.MiscFlags = 0;
        return d->CreateTexture2D(&stagingDesc, nullptr, out) == S_OK && *out;
    };
    CHECK(om_staging, staging(&colorRead));
    VS *vs = nullptr;
    PS *ps = nullptr;
    if constexpr (api == 11) {
        CHECK(om_shaders, d->CreateVertexShader(blend_vs, sizeof(blend_vs), nullptr, &vs) == S_OK &&
              d->CreatePixelShader(blend_ps, sizeof(blend_ps), nullptr, &ps) == S_OK);
        c->VSSetShader(vs, nullptr, 0);
        c->PSSetShader(ps, nullptr, 0);
    } else {
        CHECK(om_shaders, d->CreateVertexShader(blend_vs, sizeof(blend_vs), &vs) == S_OK &&
              d->CreatePixelShader(blend_ps, sizeof(blend_ps), &ps) == S_OK);
        c->VSSetShader(vs);
        c->PSSetShader(ps);
    }
    Layout *layout = nullptr;
    Attr attrs[] = {{"POSITION", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 0},
                    {"COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 16}};
    CHECK(om_layout, d->CreateInputLayout(attrs, 2, blend_vs, sizeof(blend_vs), &layout) == S_OK);
    static Vertex v[28 * 4];
    auto strip = [&](int n, float x, float y, float z, Color color, float left = -1.f) {
        v[4*n] = {left, 1, z, 1, color};
        v[4*n+1] = {x, 1, z, 1, color};
        v[4*n+2] = {left, y, z, 1, color};
        v[4*n+3] = {x, y, z, 1, color};
    };
    strip(0, 1, -1, .5f, rgba(255,128,64,128));
    strip(1, 1, -1, .5f, rgba(0,0,255));
    strip(2, 0, -1, .25f, rgba(255,0,0,128));
    strip(3, 1, -1, .75f, rgba(0,255,0,128));
    strip(4, 1, 0, .125f, rgba(255,255,255,128));
    strip(5, 1, -1, .5f, {.5f,.25f,.75f,.5f}, 0);
    strip(6, 1, -1, .5f, rgba(255,255,255));
    // The sample shader takes U,V from the first two color channels.
    auto textured = [&](int n, float u, float vscale, float w) {
        v[4*n] = {-1, 1, .5f, 1, {0,0}};
        v[4*n+1] = {w, w, .5f*w, w, {u,0}};
        v[4*n+2] = {-1, -1, .5f, 1, {0,vscale}};
        v[4*n+3] = {w, -w, .5f*w, w, {u,vscale}};
    };
    textured(7, 1, 1, 1);
    textured(26, 1, 8192, 1);
    strip(27, 1, -1, .5f, {-1.875f, .875f});
    strip(8, 0, -1, .25f, {.125f,.125f});
    strip(9, 1, -1, .5f, {.5f,.5f}, 0);
    strip(10, 1, -1, .5f, {.125f,.125f}, 0);
    textured(11, 1, 1, 2);
    strip(12, 1, -1, .5f, {1.25f,.25f});
    textured(13, 128, 96, 1);
    strip(14, 1, -1, 1.e-9f, {.875f,.125f}, 0);
    textured(15, 1, 1, 1);
    for (int i = 0; i < 4; ++i) {
        v[4*15+i].color.b = float(i & 1);
        v[4*15+i].color.a = 64.f/255;
    }
    strip(16, 1, -1, .5f, {.125f,.125f,.5f,.003f});
    strip(17, 1, -1, .5f + 1.f / 262144, rgba(0,255,0));
    strip(18, 1, -1, .5f, {.4375f,.5f});
    // One texel per pixel along V, clamped to the last row. Strip
    // 20 has the same footprint on the two-wide middle mip alone.
    strip(19, 1, -1, .5f, {.5f, 1});
    strip(20, 1, -1, .5f, {.375f, 1});
    strip(21, 1, -1, .5f, {0, .25f});
    strip(22, 1, -1, .5f, {-2.f, .25f});
    v[4*22+1].color.r = v[4*22+3].color.r = 2.f;
    strip(23, 1, -1, .5f, {-.375f, .25f});
    for (int n = 24; n <= 25; ++n) {
        textured(n, 1, 0, float(n - 23));
        for (int i = 0; i < 4; ++i) v[4*n+i].color.g = float(1 - (i & 1));
    }
    for (int i = 2; i < 4; ++i) {
        v[4*19+i].color.g = 13;
        v[4*20+i].color.g = 25;
    }
    Buffer *vertices = nullptr;
    BufferDesc buf = {};
    buf.ByteWidth = sizeof(v);
    buf.Usage = decltype(buf.Usage)(D3D11_USAGE_IMMUTABLE);
    buf.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    Init initial = {v};
    CHECK(om_vertices, d->CreateBuffer(&buf, &initial, &vertices) == S_OK && vertices);
    UINT stride = sizeof(Vertex), offset = 0;
    Viewport vp = {0, 0, 64, 48, 0, 1};
    c->RSSetViewports(1, &vp);
    c->IASetInputLayout(layout);
    c->IASetVertexBuffers(0, 1, &vertices, &stride, &offset);
    c->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    c->OMSetRenderTargets(1, &rt, nullptr);
    auto clear = [&](Color value) { c->ClearRenderTargetView(rt, &value.r); };
    auto draw = [&](UINT strip) { c->Draw(4, 4 * strip); };
    // D3D10 leaves the bound state under application ownership.
    State1 *live = nullptr;
    auto bind = [&](Blend spec, const float *factor = nullptr, UINT samples = ~0u, bool pair = false) {
        BlendDesc b = {};
        if constexpr (api == 10) {
            spec.factors(b);
            b.BlendEnable[0] = TRUE;
            b.RenderTargetWriteMask[0] = spec.mask;
            if (pair) {
                b.BlendEnable[1] = TRUE;
                b.RenderTargetWriteMask[1] = spec.mask;
            }
        } else {
            auto &t = b.RenderTarget[0];
            spec.factors(t);
            t.BlendEnable = TRUE;
            t.RenderTargetWriteMask = spec.mask;
        }
        auto create = [&](State1 **out) {
            if constexpr (api == 101) return d->CreateBlendState1(&b, out);
            else return d->CreateBlendState(&b, out);
        };
        State1 *state = nullptr, *again = nullptr;
        if (create(&state) != S_OK || !state) return false;
        bool ok = create(&again) == S_OK && again == state;
        if (again) again->Release();
        BlendDesc got = {};
        if constexpr (api == 101) state->GetDesc1(&got);
        else state->GetDesc(&got);
        if constexpr (api == 10) {
            ok &= spec.matches(got) && got.BlendEnable[0] && got.RenderTargetWriteMask[0] == spec.mask;
        } else {
            auto &t = got.RenderTarget[0];
            ok &= spec.matches(t) && t.BlendEnable && t.RenderTargetWriteMask == spec.mask;
        }
        c->OMSetBlendState(state, factor, samples);
        State *bound = nullptr;
        UINT mask = 0;
        float actual[4] = {};
        c->OMGetBlendState(&bound, actual, &mask);
        ok &= bound == state && mask == samples;
        for (int i = 0; i < 4; ++i) ok &= actual[i] == (factor ? factor[i] : 1);
        if (bound) bound->Release();
        if (live) live->Release();
        live = state;
        return ok;
    };
    auto check = [&](bool z, auto expected, bool packed16 = false, Tex *other = nullptr) {
        auto read = z ? depthRead : colorRead;
        c->CopyResource(read, z ? depth : other ? other : back);
        BYTE *data = nullptr;
        UINT pitch = 0;
        if constexpr (api == 11) {
            D3D11_MAPPED_SUBRESOURCE m = {};
            if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
            data = (BYTE *)m.pData;
            pitch = m.RowPitch;
        } else {
            D3D10_MAPPED_TEXTURE2D m = {};
            if (read->Map(0, D3D10_MAP_READ, 0, &m) != S_OK) return false;
            data = (BYTE *)m.pData;
            pitch = m.RowPitch;
        }
        bool ok = data && pitch >= desc.Width * (packed16 ? 2u : 4u);
        for (int y = 0; ok && y < int(desc.Height); ++y)
            for (int x = 0; x < int(desc.Width); ++x) {
                UINT value = packed16 ? ((UINT16 *)(data + y * pitch))[x]
                                      : ((UINT *)(data + y * pitch))[x];
                if (bgra && !z) value = (value & 0xff00ff00) | (value >> 16 & 255) | ((value & 255) << 16);
                if (!matchesPixel(value, expected(x,y))) {
                    char word[] = "om_got_00000000";
                    for (int i = 0; i < 8; ++i)
                        word[14-i] = "0123456789abcdef"[(value >> (4*i)) & 15];
                    d3d9_report(word, false);
                    ok = false;
                    break;
                }
            }
        if constexpr (api == 11) c->Unmap(read, 0);
        else read->Unmap(0);
        return ok;
    };
    auto uniform = [&](UINT color) {
        return check(false, [&](int, int) { return color; });
    };

    clear(rgba(64,128,255));
    CHECK(om_src_color, bind({D3D11_BLEND_SRC_COLOR, D3D11_BLEND_INV_SRC_COLOR, D3D11_BLEND_OP_ADD}));
    draw(0);
    CHECK(om_src_pixels, uniform(pack(255,128,207)));
    clear(rgba(255,128,64));
    CHECK(om_dst_color, bind({D3D11_BLEND_INV_DEST_COLOR, D3D11_BLEND_DEST_COLOR, D3D11_BLEND_OP_REV_SUBTRACT}));
    draw(1);
    CHECK(om_dst_pixels, uniform(pack(255,64,0)));

    constexpr auto zero = D3D11_BLEND_ZERO, one = D3D11_BLEND_ONE;
    constexpr auto add = D3D11_BLEND_OP_ADD, low = D3D11_BLEND_OP_MIN, high = D3D11_BLEND_OP_MAX;
    c->OMSetBlendState(nullptr, nullptr, ~0u);
    PS *product = nullptr;
    if constexpr (eleven) {
        CHECK(om_product, d->CreatePixelShader(product_ps, sizeof(product_ps), nullptr, &product) == S_OK);
        c->PSSetShader(product, nullptr, 0);
    } else {
        CHECK(om_product, d->CreatePixelShader(product_ps, sizeof(product_ps), &product) == S_OK);
        c->PSSetShader(product);
    }
    // Red and green vary in opposite directions. Multiplying at
    // the corners would produce zero in both middle channels.
    auto products = [&](int rightW) {
        draw(23 + rightW);
        return check(false, [=](int x, int) {
            UINT r = 2*x + 1, g = (128 - r) * rightW;
            return Products{r, g, rightW != 1};
        });
    };
    CHECK(om_products, products(1));
    CHECK(om_products_blend, bind({one, zero, add, one, zero, add}));
    CHECK(om_products_perspective, products(2));
    if constexpr (eleven) c->PSSetShader(ps, nullptr, 0);
    else c->PSSetShader(ps);
    product->Release();
    clear(rgba(64,128,255));
    CHECK(om_min, bind({zero, zero, low, zero, zero, high}));
    draw(0);
    CHECK(om_min_pixels, uniform(pack(64,128,64)));
    clear(rgba(64,128,255));
    CHECK(om_max, bind({zero, zero, high, zero, zero, low}));
    draw(0);
    CHECK(om_max_pixels, uniform(pack(255,128,255,128)));
    clear(rgba(0,0,0,191));
    CHECK(om_saturate, bind({D3D11_BLEND_SRC_ALPHA_SAT, zero, add, one, one, D3D11_BLEND_OP_REV_SUBTRACT}));
    draw(0);
    CHECK(om_sat_pixels, uniform(pack(64,32,16,63)));
    clear(rgba(64,128,255));
    CHECK(om_subtract, bind({one, one, D3D11_BLEND_OP_SUBTRACT, one, one, D3D11_BLEND_OP_REV_SUBTRACT}));
    draw(0);
    CHECK(om_sub_pixels, uniform(pack(191,0,0,127)));

    constexpr Blend constant = {D3D11_BLEND_BLEND_FACTOR, D3D11_BLEND_INV_BLEND_FACTOR, add,
                                zero, one, add, 3};
    float factor[4] = {64.f/255, 1, 1, 0};
    clear(rgba(0,0,255));
    CHECK(om_constant, bind(constant, factor));
    draw(0);
    CHECK(om_factor_pixels, uniform(pack(64,128,255)));
    factor[0] = 1;
    factor[1] = 0;
    CHECK(om_change, bind(constant, factor));
    draw(0);
    CHECK(om_changed_pixels, uniform(pack(255,128,255)));
    CHECK(om_mask, bind(constant, nullptr, 0));
    draw(6);
    CHECK(om_mask_pixels, uniform(pack(255,128,255)));

    // A non-byte vertex in the second draw must preserve the flushed prefix.
    clear(rgba(0,0,0));
    CHECK(om_replay, bind({one, zero, add, zero, one, add, 7}));
    draw(2);
    c->Flush();
    draw(5);
    CHECK(om_replay_pixels, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0) : pack(128,64,191);
    }));

    // A chain of default textures must preserve the untouched border and
    // all four channels through offset copies. The intermediate textures
    // need no application references by the time the CPU reads the result.
    Desc copyDesc = desc;
    copyDesc.BindFlags = D3D11_BIND_RENDER_TARGET;
    copyDesc.MiscFlags = 0;
    Tex *snapshot = nullptr, *marked = nullptr;
    RTV *borderView = nullptr;
    CHECK(om_copy_targets, d->CreateTexture2D(&copyDesc, nullptr, &snapshot) == S_OK &&
          d->CreateTexture2D(&copyDesc, nullptr, &marked) == S_OK &&
          d->CreateRenderTargetView(marked, nullptr, &borderView) == S_OK);
    auto borderColor = rgba(11, 77, 123, 191);
    c->ClearRenderTargetView(borderView, &borderColor.r);
    borderView->Release();
    clear(rgba(0,255,255,64));
    CHECK(om_copy_state, bind({one, zero, add, one, zero}));
    draw(2);
    c->CopyResource(snapshot, back);
    c->Flush();
    Box firstBox = {20,3,0,51,22,1}, lastBox = {28,9,0,41,20,1};
    c->CopySubresourceRegion(marked, 0, 9,7,0, snapshot, 0, &firstBox);
    c->CopySubresourceRegion(marked, 0, 51,37,0, snapshot, 0, &lastBox);
    c->CopyResource(back, marked);
    Box emptyX = {13,0,0,13,16,1}, emptyY = {0,4,0,12,4,1}, emptyZ = {0,2,1,16,20,1};
    Box *emptyBoxes[] = {&emptyX, &emptyY, &emptyZ};
    for (auto *empty : emptyBoxes)
        c->CopySubresourceRegion(back, 0, 0,0,0, snapshot, 0, empty);
    CHECK(om_copy_empty, d->GetDeviceRemovedReason() == S_OK);
    marked->Release();
    snapshot->Release();
    CHECK(om_copy_border, check(false, [](int x, int y) {
        if (x >= 9 && x < 40 && y >= 7 && y < 26)
            return x < 21 ? pack(255,0,0,128) : pack(0,255,255,64);
        if (x >= 51 && y >= 37)
            return x < 55 ? pack(255,0,0,128) : pack(0,255,255,64);
        return pack(11,77,123,191);
    }));
    CHECK(om_copy_again, d->CreateTexture2D(&copyDesc, nullptr, &snapshot) == S_OK);
    auto roundTrip = [&]() {
        c->CopyResource(snapshot, back);
        c->CopyResource(back, snapshot);
    };

    CHECK(om_copy_restore, bind({one, zero, add, zero, one, add, 7}));
    desc.Format = DXGI_FORMAT_D16_UNORM;
    desc.BindFlags = D3D11_BIND_DEPTH_STENCIL;
    desc.MiscFlags = 0;
    CHECK(om_d16, d->CreateTexture2D(&desc, nullptr, &depth) == S_OK && depth &&
          d->CreateDepthStencilView(depth, nullptr, &ds) == S_OK && ds);
    CHECK(om_d16_staging, staging(&depthRead));
    c->OMSetRenderTargets(1, &rt, ds);
    clear(rgba(0,0,0));
    c->ClearDepthStencilView(ds, D3D11_CLEAR_DEPTH, .75f, 0);
    // LESS compares stored codes. The blue strip at .5 must not
    // replace green at .5 + 2^-18. The nearer red strip still passes.
    draw(17);
    draw(1);
    draw(2);
    CHECK(om_d16_color, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0) : pack(0,255,0);
    }));
    CHECK(om_d16_codes, check(true, [](int x, int) {
        return x < 32 ? 16384u : 32768u;
    }, true));
    c->OMSetRenderTargets(1, &rt, nullptr);
    ds->Release();
    depthRead->Release();
    depth->Release();
    ds = nullptr;
    depth = depthRead = nullptr;

    desc.Format = DXGI_FORMAT_D24_UNORM_S8_UINT;
    CHECK(om_z24, d->CreateTexture2D(&desc, nullptr, &depth) == S_OK && depth &&
          d->CreateDepthStencilView(depth, nullptr, &ds) == S_OK && ds);
    desc.Format = DXGI_FORMAT_R24G8_TYPELESS;
    CHECK(om_z24_staging, staging(&depthRead));
    using ZDesc = std::conditional_t<eleven, D3D11_DEPTH_STENCIL_DESC, D3D10_DEPTH_STENCIL_DESC>;
    using ZState = std::conditional_t<eleven, ID3D11DepthStencilState, ID3D10DepthStencilState>;
    ZDesc zs = {};
    zs.DepthEnable = TRUE;
    zs.DepthWriteMask = decltype(zs.DepthWriteMask)(D3D11_DEPTH_WRITE_MASK_ALL);
    zs.DepthFunc = decltype(zs.DepthFunc)(D3D11_COMPARISON_LESS);
    zs.StencilEnable = TRUE;
    zs.StencilReadMask = 15;
    zs.StencilWriteMask = 0xf0;
    auto &front = zs.FrontFace;
    front.StencilFunc = decltype(front.StencilFunc)(D3D11_COMPARISON_EQUAL);
    front.StencilFailOp = decltype(front.StencilFailOp)(D3D11_STENCIL_OP_ZERO);
    front.StencilDepthFailOp = decltype(front.StencilDepthFailOp)(D3D11_STENCIL_OP_INVERT);
    front.StencilPassOp = decltype(front.StencilPassOp)(D3D11_STENCIL_OP_REPLACE);
    zs.BackFace = front;
    zs.BackFace.StencilFunc = decltype(front.StencilFunc)(D3D11_COMPARISON_NEVER);
    ZState *masked = nullptr, *stencilOnly = nullptr;
    CHECK(om_z24_state, d->CreateDepthStencilState(&zs, &masked) == S_OK && masked);
    c->OMSetRenderTargets(1, &rt, ds);
    clear(rgba(0,0,0));
    c->ClearDepthStencilView(ds, D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, .75f, 0x35);
    c->OMSetDepthStencilState(masked, 0xa5);
    // Red replaces the high nibble on the left. Blue fails depth there
    // and inverts that nibble, but passes both tests on the right.
    draw(2);
    draw(1);
    CHECK(om_z24_color, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0) : pack(0,0,255);
    }));
    CHECK(om_z24_codes, check(true, [](int x, int) {
        return x < 32 ? 0x55400000u : 0xa5800000u;
    }));
    zs.DepthEnable = FALSE;
    zs.StencilWriteMask = 15;
    CHECK(om_stencil_state, d->CreateDepthStencilState(&zs, &stencilOnly) == S_OK && stencilOnly);
    c->OMSetDepthStencilState(stencilOnly, 6);
    draw(6);
    CHECK(om_stencil_color, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0) : pack(0,0,255);
    }));
    CHECK(om_stencil_codes, check(true, [](int x, int) {
        return x < 32 ? 0x50400000u : 0xa0800000u;
    }));
    c->ClearDepthStencilView(ds, D3D11_CLEAR_STENCIL, 1, 0x39);
    CHECK(om_stencil_clear, check(true, [](int x, int) {
        return x < 32 ? 0x39400000u : 0x39800000u;
    }));
    // Both colors must pass the same LESS test. A later out-of-range
    // green factor in the second output forces replay of the entire draw.
    // Adding the first output twice would double green and blue.
    PS *pair = nullptr;
    if constexpr (eleven) {
        CHECK(om_pair_ps, d->CreatePixelShader(pair_ps, sizeof(pair_ps), nullptr, &pair) == S_OK && pair);
        c->PSSetShader(pair, nullptr, 0);
    } else {
        CHECK(om_pair_ps, d->CreatePixelShader(pair_ps, sizeof(pair_ps), &pair) == S_OK && pair);
        c->PSSetShader(pair);
    }
    Desc colorDesc = {};
    back->GetDesc(&colorDesc);
    colorDesc.BindFlags = D3D11_BIND_RENDER_TARGET;
    colorDesc.MiscFlags = 0;
    Tex *extra = nullptr;
    RTV *targets[2] = {rt};
    CHECK(om_pair_target, d->CreateTexture2D(&colorDesc, nullptr, &extra) == S_OK && extra &&
          d->CreateRenderTargetView(extra, nullptr, targets + 1) == S_OK && targets[1]);
    c->OMSetRenderTargets(2, targets, ds);
    CHECK(om_pair_add, bind({one, one, add, zero, one, add, 7}, nullptr, ~0u, true));
    c->OMSetDepthStencilState(masked, 0xa5);
    clear(rgba(0,0,0));
    const float black[] = {0,0,0,1};
    c->ClearRenderTargetView(targets[1], black);
    c->ClearDepthStencilView(ds, D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, .75f, 0x35);
    draw(2);
    draw(0);
    CHECK(om_pair_first, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0) : pack(255,128,64);
    }));
    CHECK(om_pair_second, check(false, [](int x, int) {
        return x < 32 ? pack(0,0,255) : pack(64,255,255);
    }, false, extra));
    CHECK(om_pair_codes, check(true, [](int x, int) {
        return x < 32 ? 0x55400000u : 0xa5800000u;
    }));
    if constexpr (eleven) c->PSSetShader(ps, nullptr, 0);
    else c->PSSetShader(ps);
    c->OMSetDepthStencilState(nullptr, 0);
    c->OMSetRenderTargets(1, &rt, nullptr);
    targets[1]->Release();
    extra->Release();
    pair->Release();
    stencilOnly->Release();
    masked->Release();
    ds->Release();
    depthRead->Release();
    depth->Release();
    ds = nullptr;
    depth = depthRead = nullptr;

    desc.Format = DXGI_FORMAT_D32_FLOAT;
    CHECK(om_depth, d->CreateTexture2D(&desc, nullptr, &depth) == S_OK && depth &&
          d->CreateDepthStencilView(depth, nullptr, &ds) == S_OK && ds);
    CHECK(om_z_staging, staging(&depthRead));

    c->OMSetRenderTargets(1, &rt, ds);
    CHECK(om_alpha, bind({D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA, add, zero, one, add, 7}));
    auto scene = [&]() {
        clear(rgba(0,0,255));
        c->ClearDepthStencilView(ds, D3D11_CLEAR_DEPTH, 1, 0);
        draw(2);
        c->Flush();
        draw(3);
        draw(4);
    };
    scene();
    roundTrip();
    CHECK(om_colors, check(false, [](int x, int y) {
        if (y < 24) return x < 32 ? pack(192,128,191) : pack(128,192,191);
        return x < 32 ? pack(128,0,127) : pack(0,128,127);
    }));
    CHECK(om_depths, check(true, [](int x, int y) {
        // Exact binary32 representations of 1/8, 1/4 and 3/4.
        return y < 24 ? 0x3e000000u : x < 32 ? 0x3e800000u : 0x3f400000u;
    }));
    // The sample shader reads t3 and s2. Use native RGBA input on 10
    // and exercise BGRA conversion on 10.1 and 11.
    using SRV = std::conditional_t<eleven, ID3D11ShaderResourceView, ID3D10ShaderResourceView>;
    using SRVDesc = std::conditional_t<eleven, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D10_SHADER_RESOURCE_VIEW_DESC>;
    using Sampler = std::conditional_t<eleven, ID3D11SamplerState, ID3D10SamplerState>;
    using Sampling = std::conditional_t<eleven, D3D11_SAMPLER_DESC, D3D10_SAMPLER_DESC>;
    auto storage = [=](UINT r, UINT g, UINT b, UINT a = 255) {
        return bgra ? pack(b,g,r,a) : pack(r,g,b,a);
    };
    UINT level[16];
    for (int i = 0; i < 16; ++i) level[i] = storage((i&2) ? 0 : 252, (i&2) ? 248 : 0, (i&8) ? 248 : 0);
    // Keep quarter weights exact through both spatial and mip filtering.
    UINT mip[] = {storage(244,0,240),storage(0,216,240),storage(244,0,240),storage(0,216,240)};
    UINT last = storage(255,255,255);
    Init levels[] = {{level,16}, {mip,8}, {&last,4}};
    Desc td = {};
    td.Width = td.Height = 4;
    td.MipLevels = 3;
    td.ArraySize = td.SampleDesc.Count = 1;
    td.Format = bgra ? DXGI_FORMAT_B8G8R8A8_UNORM : DXGI_FORMAT_R8G8B8A8_UNORM;
    td.BindFlags = D3D11_BIND_SHADER_RESOURCE;
    Tex *tex = nullptr;
    SRV *all = nullptr, *middle = nullptr;
    SRVDesc view = {};
    view.Format = td.Format;
    view.ViewDimension = decltype(view.ViewDimension)(D3D11_SRV_DIMENSION_TEXTURE2D);
    view.Texture2D.MostDetailedMip = view.Texture2D.MipLevels = 1;
    CHECK(tex_views, d->CreateTexture2D(&td, levels, &tex) == S_OK && tex &&
          d->CreateShaderResourceView(tex, nullptr, &all) == S_OK && all &&
          d->CreateShaderResourceView(tex, &view, &middle) == S_OK && middle);
    Sampling sd = {};
    sd.AddressU = sd.AddressV = sd.AddressW = decltype(sd.AddressU)(D3D11_TEXTURE_ADDRESS_CLAMP);
    sd.ComparisonFunc = decltype(sd.ComparisonFunc)(D3D11_COMPARISON_NEVER);
    sd.MaxAnisotropy = 1;
    sd.MaxLOD = 100;
    Sampler *point = nullptr, *linear = nullptr, *mirror = nullptr, *border = nullptr;
    CHECK(tex_point, d->CreateSamplerState(&sd, &point) == S_OK && point);
    sd.Filter = decltype(sd.Filter)(D3D11_FILTER_MIN_MAG_MIP_LINEAR);
    CHECK(tex_linear, d->CreateSamplerState(&sd, &linear) == S_OK && linear);
    sd.Filter = decltype(sd.Filter)(D3D11_FILTER_MIN_MAG_MIP_POINT);
    Sampler *minimum = nullptr, *maximum = nullptr, *range = nullptr;
    sd.MinLOD = 1;
    CHECK(tex_min_lod, d->CreateSamplerState(&sd, &minimum) == S_OK && minimum);
    sd.MinLOD = sd.MaxLOD = 0;
    CHECK(tex_max_lod, d->CreateSamplerState(&sd, &maximum) == S_OK && maximum);
    sd.Filter = decltype(sd.Filter)(D3D11_FILTER_MIN_MAG_POINT_MIP_LINEAR);
    sd.MinLOD = .75f;
    sd.MaxLOD = 1.25f;
    sd.MipLODBias = .5f;
    CHECK(tex_lod_range, d->CreateSamplerState(&sd, &range) == S_OK && range);
    sd.Filter = decltype(sd.Filter)(D3D11_FILTER_MIN_MAG_MIP_POINT);
    sd.MinLOD = sd.MipLODBias = 0;
    sd.MaxLOD = 100;
    auto mixedFilter = [&, sd](D3D11_FILTER filter, float bias, float low, float high, int strip, UINT expected) {
        auto desc = sd;
        desc.Filter = decltype(desc.Filter)(filter);
        desc.MipLODBias = bias;
        desc.MinLOD = low;
        desc.MaxLOD = high;
        Sampler *sampler = nullptr;
        if (d->CreateSamplerState(&desc, &sampler) != S_OK || !sampler) return false;
        c->PSSetSamplers(2, 1, &sampler);
        draw(strip);
        bool ok = uniform(expected);
        c->PSSetSamplers(2, 1, &point);
        sampler->Release();
        return ok;
    };
    sd.AddressU = decltype(sd.AddressU)(D3D11_TEXTURE_ADDRESS_MIRROR);
    CHECK(tex_mirror, d->CreateSamplerState(&sd, &mirror) == S_OK && mirror);
    sd.AddressU = decltype(sd.AddressU)(D3D11_TEXTURE_ADDRESS_BORDER);
    sd.BorderColor[0] = sd.BorderColor[1] = sd.BorderColor[3] = 1;
    CHECK(tex_border, d->CreateSamplerState(&sd, &border) == S_OK && border);
    PS *sample = nullptr;
    if constexpr (eleven) {
        CHECK(tex_ps, d->CreatePixelShader(sample_ps, sizeof(sample_ps), nullptr, &sample) == S_OK && sample);
        c->PSSetShader(sample, nullptr, 0);
    } else {
        CHECK(tex_ps, d->CreatePixelShader(sample_ps, sizeof(sample_ps), &sample) == S_OK && sample);
        c->PSSetShader(sample);
    }
    c->OMSetRenderTargets(1, &rt, nullptr);
    c->OMSetBlendState(nullptr, nullptr, ~0u);
    c->PSSetSamplers(2, 1, &point);
    // A one-dimensional SRV ignores even a large gradient in V.
    // Reuse the sampler and verify updates before changing the mip range.
    {
        using Line = std::conditional_t<eleven, ID3D11Texture1D, ID3D10Texture1D>;
        using LineDesc = std::conditional_t<eleven, D3D11_TEXTURE1D_DESC, D3D10_TEXTURE1D_DESC>;
        LineDesc ld = {};
        ld.Width = 4;
        ld.MipLevels = 3;
        ld.ArraySize = 1;
        ld.Format = td.Format;
        ld.BindFlags = D3D11_BIND_SHADER_RESOURCE;
        Line *image = nullptr;
        SRV *complete = nullptr, *slice = nullptr;
        SRVDesc selected = {};
        selected.Format = ld.Format;
        selected.ViewDimension = decltype(selected.ViewDimension)(D3D11_SRV_DIMENSION_TEXTURE1D);
        selected.Texture1D.MostDetailedMip = selected.Texture1D.MipLevels = 1;
        CHECK(tex_strip_views, d->CreateTexture1D(&ld, levels, &image) == S_OK && image &&
              d->CreateShaderResourceView(image, nullptr, &complete) == S_OK && complete &&
              d->CreateShaderResourceView(image, &selected, &slice) == S_OK && slice);
        PS *ramp = nullptr;
        if constexpr (eleven) {
            CHECK(tex_strip_ps, d->CreatePixelShader(strip_ps, sizeof(strip_ps), nullptr, &ramp) == S_OK && ramp);
            c->PSSetShader(ramp, nullptr, 0);
        } else {
            CHECK(tex_strip_ps, d->CreatePixelShader(strip_ps, sizeof(strip_ps), &ramp) == S_OK && ramp);
            c->PSSetShader(ramp);
        }
        c->PSSetShaderResources(3, 1, &complete);
        draw(26);
        CHECK(tex_strip_coords, check(false, [](int x, int) {
            return x < 32 ? pack(252,0,0) : pack(0,248,0);
        }));
        draw(13);
        CHECK(tex_strip_minify, uniform(pack(255,255,255)));
        c->PSSetSamplers(2, 1, &linear);
        draw(18);
        CHECK(tex_strip_linear, uniform(pack(189,62,0)));
        c->PSSetSamplers(2, 1, &point);
        Box box = {1,0,0,3,1,1};
        UINT patch[] = {storage(32,64,96), storage(128,160,192)};
        c->UpdateSubresource(image, 0, &box, patch, 8, 0);
        draw(7);
        c->PSSetShaderResources(3, 1, &slice);
        CHECK(tex_strip_patch, check(false, [](int x, int) {
            return x < 16 ? pack(252,0,0) : x < 32 ? pack(32,64,96) :
                   x < 48 ? pack(128,160,192) : pack(0,248,0);
        }));
        draw(26);
        SRV *none = nullptr;
        c->PSSetShaderResources(3, 1, &none);
        if constexpr (eleven) c->PSSetShader(sample, nullptr, 0);
        else c->PSSetShader(sample);
        ramp->Release();
        complete->Release();
        slice->Release();
        CHECK(tex_strip_release, image->Release() == 0);
        CHECK(tex_strip_mip, check(false, [](int x, int) {
            return x < 32 ? pack(244,0,240) : pack(0,216,240);
        }));
    }
    // Separate one-level views of the same allocation. Replace only
    // the second view and sampler before readback, while the first
    // binding and the pixel program are unchanged.
    PS *dual = nullptr;
    if constexpr (eleven) {
        CHECK(tex_dual_ps, d->CreatePixelShader(dual_ps, sizeof(dual_ps), nullptr, &dual) == S_OK && dual);
        c->PSSetShader(dual, nullptr, 0);
    } else {
        CHECK(tex_dual_ps, d->CreatePixelShader(dual_ps, sizeof(dual_ps), &dual) == S_OK && dual);
        c->PSSetShader(dual);
    }
    auto baseDesc = view;
    baseDesc.Texture2D.MostDetailedMip = 0;
    SRV *baseView = nullptr, *unboundView = nullptr;
    CHECK(tex_dual_views, d->CreateShaderResourceView(tex, &baseDesc, &baseView) == S_OK && baseView);
    // Two full views of one chain. Strip 16 reads texel (0,0) from
    // both levels. The samplers force fractions of 1/4 and 3/4.
    Sampling quarterDesc = sd;
    quarterDesc.AddressU = quarterDesc.AddressV;
    quarterDesc.Filter = decltype(sd.Filter)(D3D11_FILTER_MIN_MAG_MIP_LINEAR);
    quarterDesc.MinLOD = .25f;
    quarterDesc.MaxLOD = .5f;
    Sampler *quarter = nullptr;
    CHECK(tex_dual_sampler, d->CreateSamplerState(&quarterDesc, &quarter) == S_OK && quarter);
    c->PSSetShaderResources(3, 1, &all);
    c->PSSetShaderResources(5, 1, &all);
    auto mipProduct = [&](Sampler *a, Sampler *b, int strip, UINT expected) {
        c->PSSetSamplers(2, 1, &a);
        c->PSSetSamplers(3, 1, &b);
        draw(strip);
        c->PSSetSamplers(2, 1, &point);
        c->PSSetSamplers(3, 1, &point);
        return uniform(expected);
    };
    CHECK(tex_dual_first, mipProduct(quarter, minimum, 16, pack(239,0,56)));
    CHECK(tex_dual_second, mipProduct(minimum, range, 16, pack(235,0,169)));
    CHECK(tex_dual_both, mipProduct(range, quarter, 16, pack(241,0,42)));
    // A footprint past the last mip selects the two upper limits.
    // The coordinates clamp to the bottom right corner of each level.
    CHECK(tex_dual_clamp, mipProduct(quarter, range, 13, pack(0,205,233)));
    // The shader exchanges U and V for the second read. Only one
    // coordinate of each lookup lies outside the first mirror period.
    auto addressed = [&](Sampling desc, D3D11_TEXTURE_ADDRESS_MODE u,
                         D3D11_TEXTURE_ADDRESS_MODE v, Sampler **out) {
        desc.AddressU = decltype(sd.AddressU)(u);
        desc.AddressV = decltype(sd.AddressV)(v);
        return d->CreateSamplerState(&desc, out) == S_OK && *out;
    };
    constexpr auto hold = D3D11_TEXTURE_ADDRESS_CLAMP;
    constexpr auto reflect = D3D11_TEXTURE_ADDRESS_MIRROR_ONCE;
    constexpr auto edgeColor = D3D11_TEXTURE_ADDRESS_BORDER;
    Sampler *onceU = nullptr, *onceV = nullptr, *mirrorV = nullptr, *bothAxes = nullptr;
    CHECK(tex_dual_address, addressed(sd, reflect, hold, &onceU) &&
          addressed(sd, hold, reflect, &onceV) &&
          addressed(sd, hold, D3D11_TEXTURE_ADDRESS_MIRROR, &mirrorV) &&
          addressed(quarterDesc, reflect, reflect, &bothAxes));
    CHECK(tex_dual_once, mipProduct(onceU, onceV, 27, pack(0,241,241)));
    CHECK(tex_dual_once_v, mipProduct(mirror, onceV, 27, pack(0,0,241)));
    CHECK(tex_dual_once_u, mipProduct(onceU, mirrorV, 27, pack(0,241,0)));
    CHECK(tex_dual_once_mips, mipProduct(bothAxes, range, 13, pack(0,205,233)));
    auto edgeV = sd;
    edgeV.BorderColor[0] = 32.f / 255;
    edgeV.BorderColor[1] = 128.f / 255;
    edgeV.BorderColor[2] = 72.f / 255;
    edgeV.BorderColor[3] = 63.f / 255;
    Sampler *custom = nullptr, *transparent = nullptr;
    CHECK(tex_dual_custom, addressed(edgeV, hold, edgeColor, &custom));
    CHECK(tex_dual_edges, mipProduct(border, custom, 27, pack(32,128,0,63)));
    for (auto &value : edgeV.BorderColor) value = 0;
    CHECK(tex_dual_clear, addressed(edgeV, hold, edgeColor, &transparent));
    CHECK(tex_dual_edges_zero, mipProduct(border, transparent, 27, 0));
    CHECK(tex_dual_address_drop, onceU->Release() == 0 && onceV->Release() == 0 &&
          mirrorV->Release() == 0 && bothAxes->Release() == 0 &&
          custom->Release() == 0 && transparent->Release() == 0);
    CHECK(tex_dual_sampler_drop, quarter->Release() == 0);
    c->PSSetShaderResources(3, 1, &baseView);
    c->PSSetShaderResources(5, 1, &middle);
    c->PSSetSamplers(3, 1, &point);
    draw(7);
    c->PSSetShaderResources(5, 1, &baseView);
    CHECK(tex_dual_pixels, check(false, [](int x, int y) {
        return pack(x < 32 && y < 24 ? 241 : 0, x >= 32 && y >= 24 ? 210 : 0,
                    y >= 24 ? 233 : 0);
    }));
    draw(7);
    Sampler *unboundSampler = nullptr;
    c->PSSetSamplers(3, 1, &unboundSampler);
    CHECK(tex_dual_alias, check(false, [](int x, int y) {
        return pack(x < 32 && y < 24 ? 249 : 0, x >= 32 && y >= 24 ? 241 : 0,
                    x >= 32 && y >= 24 ? 241 : 0);
    }));
    // Keep both aliases. Strip 15 supplies an interpolated factor
    // (U, 64/255, U, 64/255) independently of both coordinate pairs.
    c->PSSetSamplers(3, 1, &point);
    auto tintedPair = [&](const BYTE *code, SIZE_T length) {
        PS *shader = nullptr;
        if constexpr (api == 11) {
            if (d->CreatePixelShader(code, length, nullptr, &shader) != S_OK || !shader) return false;
            c->PSSetShader(shader, nullptr, 0);
        } else {
            if (d->CreatePixelShader(code, length, &shader) != S_OK || !shader) return false;
            c->PSSetShader(shader);
        }
        draw(15);
        if constexpr (api == 11) c->PSSetShader(dual, nullptr, 0);
        else c->PSSetShader(dual);
        shader->Release();
        return check(false, [](int x, int y) {
            auto gradient = [x](UINT v) { return (v*v*(2*x+1) + 255*64)/(255*128); };
            if (x < 32 && y < 24) return pack(gradient(252),0,0,64);
            if (x >= 32 && y >= 24) return pack(0,61,gradient(248),64);
            return pack(0,0,0,64);
        });
    };
    CHECK(tex_tint_first, tintedPair(tint_first_ps, sizeof(tint_first_ps)));
    CHECK(tex_tint_product, tintedPair(tint_product_ps, sizeof(tint_product_ps)));
    // The same base image is bound twice. Strip 18 uses (7/16, 1/2)
    // and its transpose. Only the linear lookup crosses the color
    // boundary. Change the samplers again before each readback.
    c->PSSetSamplers(3, 1, &linear);
    draw(18);
    c->PSSetSamplers(2, 1, &linear);
    c->PSSetSamplers(3, 1, &point);
    CHECK(tex_dual_linear_b, uniform(pack(125,0,60)));
    draw(18);
    c->PSSetSamplers(2, 1, &point);
    c->PSSetSamplers(3, 1, &unboundSampler);
    CHECK(tex_dual_linear_a, uniform(pack(0,60,0)));
    c->PSSetShaderResources(3, 1, &unboundView);
    c->PSSetShaderResources(5, 1, &unboundView);
    if constexpr (eleven) c->PSSetShader(sample, nullptr, 0);
    else c->PSSetShader(sample);
    CHECK(tex_dual_drop, baseView->Release() == 0 && dual->Release() == 0);
    // Three 3-texel rows share storage words. The upload stride includes
    // extra bytes and the last mip has its own independent pitch.
    auto narrow = [&](DXGI_FORMAT format) {
        const bool alpha = format == DXGI_FORMAT_A8_UNORM;
        const UINT bytes = format == DXGI_FORMAT_R8G8_UNORM ? 2 : 1;
        BYTE rows[3][8];
        memset(rows, 0xcd, sizeof(rows));
        for (UINT y = 0; y < 3; ++y)
            for (UINT x = 0; x < 3; ++x) {
                rows[y][x*bytes] = BYTE(20*y+x+1);
                if (bytes == 2) rows[y][x*bytes+1] = BYTE(200-y-10*x);
            }
        BYTE tail[] = {71, 23};
        Init init[] = {{rows,8}, {tail,2}};
        Desc narrowDesc = td;
        narrowDesc.Format = format;
        narrowDesc.Width = narrowDesc.Height = 3;
        narrowDesc.MipLevels = 2;
        narrowDesc.BindFlags |= D3D11_BIND_RENDER_TARGET;
        Tex *image = nullptr;
        SRV *resource = nullptr;
        RTV *output = nullptr;
        if (d->CreateTexture2D(&narrowDesc, init, &image) != S_OK ||
            d->CreateShaderResourceView(image, nullptr, &resource) != S_OK ||
            d->CreateRenderTargetView(image, nullptr, &output) != S_OK) return false;
        auto expand = [&](UINT r, UINT g) {
            return alpha ? pack(0,0,0,r) : pack(r,bytes == 2 ? g : 0,0);
        };
        auto verify = [&](bool changed) {
            c->PSSetShaderResources(3, 1, &resource);
            draw(7);
            return check(false, [&](int x, int y) {
                UINT i = (2*x+1)*3/128, j = y/16;
                if (changed && i < 2) return expand(alpha ? 128 : 255,128);
                return expand(20*j+i+1,200-j-10*i);
            });
        };
        if (!verify(false)) return false;
        c->PSSetSamplers(2, 1, &border);
        draw(12);
        if (!uniform(expand(255,255))) return false;
        c->PSSetSamplers(2, 1, &point);
        draw(13);
        if (!uniform(expand(71,23))) return false;
        SRV *empty = nullptr;
        c->PSSetShaderResources(3, 1, &empty);
        c->OMSetRenderTargets(1, &output, nullptr);
        if constexpr (api == 11) c->PSSetShader(ps, nullptr, 0);
        else c->PSSetShader(ps);
        // Keep the third column untouched. Missing destination alpha is one.
        Viewport smallVp = {0, 0, 2, 3, 0, 1};
        c->RSSetViewports(1, &smallVp);
        if (!bind({D3D11_BLEND_DEST_ALPHA, zero, add, one, zero, add})) return false;
        draw(0);
        c->Flush();

        // Copy a single-level render into the last three columns of a
        // wider image. Both row pitches cross word boundaries.
        Tex *smallImage = nullptr, *wide = nullptr, *cpu = nullptr;
        RTV *smallView = nullptr;
        narrowDesc.MipLevels = 1;
        if (d->CreateTexture2D(&narrowDesc, init, &smallImage) != S_OK ||
            d->CreateRenderTargetView(smallImage, nullptr, &smallView) != S_OK) return false;
        narrowDesc.Width = 5;
        BYTE untouched[3][12];
        memset(untouched, 0x7b, sizeof(untouched));
        Init borderInit = {untouched, 12};
        if (d->CreateTexture2D(&narrowDesc, &borderInit, &wide) != S_OK) return false;
        narrowDesc.BindFlags = 0;
        narrowDesc.Usage = decltype(desc.Usage)(D3D11_USAGE_STAGING);
        narrowDesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (d->CreateTexture2D(&narrowDesc, nullptr, &cpu) != S_OK) return false;
        c->OMSetRenderTargets(1, &smallView, nullptr);
        if (!bind({one, zero, add, one, zero})) return false;
        draw(0);
        c->CopySubresourceRegion(wide, 0, 2,0,0, smallImage, 0, nullptr);
        c->CopyResource(cpu, wide);
        BYTE *mapped = nullptr;
        UINT pitch = 0;
        if constexpr (api == 11) {
            D3D11_MAPPED_SUBRESOURCE m = {};
            if (c->Map(cpu, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
            mapped = (BYTE *)m.pData;
            pitch = m.RowPitch;
        } else {
            D3D10_MAPPED_TEXTURE2D m = {};
            if (cpu->Map(0, D3D10_MAP_READ, 0, &m) != S_OK) return false;
            mapped = (BYTE *)m.pData;
            pitch = m.RowPitch;
        }
        bool copied = mapped && pitch >= 5*bytes;
        for (UINT y = 0; copied && y < 3; ++y)
            for (UINT x = 0; x < 5; ++x)
                for (UINT k = 0; k < bytes; ++k) {
                    UINT value = x < 2 ? 0x7b : x == 4 ? rows[y][2*bytes+k] :
                                 (alpha || k) ? 128 : 255;
                    copied &= mapped[y*pitch+x*bytes+k] == value;
                }
        if constexpr (api == 11) c->Unmap(cpu, 0);
        else cpu->Unmap(0);
        if (!d3d9_report("tex_copy_narrow", copied)) return false;
        c->RSSetViewports(1, &vp);
        c->OMSetRenderTargets(1, &rt, nullptr);
        c->OMSetBlendState(nullptr, nullptr, ~0u);
        if constexpr (api == 11) c->PSSetShader(sample, nullptr, 0);
        else c->PSSetShader(sample);
        smallView->Release();
        smallImage->Release();
        wide->Release();
        cpu->Release();
        if (!verify(true)) return false;
        c->PSSetShaderResources(3, 1, &empty);
        output->Release();
        resource->Release();
        image->Release();
        return true;
    };
    CHECK(tex_r8, narrow(DXGI_FORMAT_R8_UNORM));
    CHECK(tex_rg8, narrow(DXGI_FORMAT_R8G8_UNORM));
    CHECK(tex_a8, narrow(DXGI_FORMAT_A8_UNORM));

    // Three texels per row with a fourth in the source pitch. In packed
    // R16 storage the middle row starts in the high half of a word.
    // U = 7/16 gives weights 3/16 and 13/16 on the first two columns.
    auto oddRows = [&](DXGI_FORMAT format, auto left, auto center, auto tail,
                       UINT pointColor, UINT filtered, UINT mipColor,
                       UINT firstColor, UINT blank) {
        using Element = decltype(left);
        Element rows[3][4] = {};
        rows[1][0] = left;
        rows[1][1] = center;
        for (auto &row : rows) row[3] = tail;
        Desc input = td;
        input.Format = format;
        input.Width = input.Height = 3;
        input.MipLevels = 2;
        Init init[] = {{rows,sizeof(rows[0])}, {&tail,sizeof(tail)}};
        Tex *image = nullptr;
        SRV *resource = nullptr, *empty = nullptr;
        if (d->CreateTexture2D(&input, init, &image) != S_OK) return false;
        bool ok = d->CreateShaderResourceView(image, nullptr, &resource) == S_OK;
        if (ok) {
            c->PSSetShaderResources(3, 1, &resource);
            draw(18);
            ok = uniform(pointColor);
            c->PSSetSamplers(2, 1, &linear);
            draw(18);
            ok &= uniform(filtered);
            c->PSSetSamplers(2, 1, &point);
            draw(13);
            ok &= uniform(mipColor);
            // Change the final texel only. The first three draws can
            // share the upload but this one must see the new value.
            Box box = {2,2,0,3,3,1};
            c->UpdateSubresource(image, 0, &box, &tail, sizeof(tail), 0);
            draw(7);
            ok &= check(false, [&](int x, int y) {
                UINT i = (2*x+1)*3/128, j = y/16;
                if (i == 2 && j == 2) return mipColor;
                if (i == 1 && j == 1) return pointColor;
                return i == 0 && j == 1 ? firstColor : blank;
            });
            c->PSSetShaderResources(3, 1, &empty);
            resource->Release();
        }
        image->Release();
        return ok;
    };
    // Reducing the first two UNORM16 codes to bytes before filtering
    // gives 110. The float cases interpolate negative and over-one taps.
    CHECK(tex_r16u, oddRows(DXGI_FORMAT_R16_UNORM, UINT16(7743), UINT16(32784), UINT16(0x1717),
                            pack(128,0,0), pack(109,0,0), pack(23,0,0), pack(30,0,0), pack(0,0,0)));
    CHECK(tex_r16f, oddRows(DXGI_FORMAT_R16_FLOAT, UINT16(0xbc00), UINT16(0x3a00), UINT16(0x3400),
                            pack(191,0,0), pack(108,0,0), pack(64,0,0), pack(0,0,0), pack(0,0,0)));
    CHECK(tex_rg16f, oddRows(DXGI_FORMAT_R16G16_FLOAT, 0x4000bc00u, 0x34003a00u, 0x38003400u,
                             pack(191,64,0), pack(108,147,0), pack(64,128,0), pack(0,255,0), pack(0,0,0)));
    CHECK(tex_r32f, oddRows(DXGI_FORMAT_R32_FLOAT, -1.f, .7512f, .875f,
                            pack(192,0,0), pack(108,0,0), pack(223,0,0), pack(0,0,0), pack(0,0,0)));

    // The fourth component distinguishes stored alpha from the default
    // of one for R11G11B10. Even the unmodified zero texels check this.
    CHECK(tex_rgba16u, oddRows(DXGI_FORMAT_R16G16B16A16_UNORM,
          0x5555ffff44441e3full, 0xeeee333388888010ull, 0x1313696998981717ull,
          pack(128,136,51,238), pack(109,123,89,209), pack(23,152,105,19), pack(30,68,255,85), 0));
    // The half-float taps are (-1,2,0.75,-0.25) and (0.75,0.25,-0.25,0.75).
    CHECK(tex_rgba16f, oddRows(DXGI_FORMAT_R16G16B16A16_FLOAT,
          0xb4003a004000bc00ull, 0x3a00b40034003a00ull, 0x390036003b003000ull,
          pack(191,64,0,191), pack(108,147,0,143), pack(32,223,96,159), pack(0,255,191,0), 0));
    // Red codes 128 and 757 yield 159. Converting to bytes first gives 160.
    CHECK(tex_rgb10a2, oddRows(DXGI_FORMAT_R10G10B10A2_UNORM,
          0x7ff80080u, 0x88d542f5u, 0xc6502fe7u,
          pack(189,84,35,170), pack(159,92,76,154), pack(249,3,25), pack(32,128,255,85), 0));
    CHECK(tex_rg11b10, oddRows(DXGI_FORMAT_R11G11B10_FLOAT,
          0x681d0400u, 0x781a0000u, 0x76180390u,
          pack(0,64,255), pack(96,88,219), pack(159,32,223), pack(255,191,64), pack(0,0,0)));

    // The device sees the decoded level, including BC1 transparency
    // and the independent alpha components of BC2 and BC3.
    auto single = [&](DXGI_FORMAT format, const UINT *data, UINT expected) {
        Desc input = td;
        input.Format = format;
        input.MipLevels = 1;
        Init init = {data, format == DXGI_FORMAT_BC1_UNORM ? 8u : 16u};
        Tex *image = nullptr;
        SRV *resource = nullptr;
        if (d->CreateTexture2D(&input, &init, &image) != S_OK ||
            d->CreateShaderResourceView(image, nullptr, &resource) != S_OK) return false;
        c->PSSetShaderResources(3, 1, &resource);
        draw(7);
        bool ok = check(false, [&](int x, int) {
            return format == DXGI_FORMAT_BC1_UNORM && x >= 32 ? 0u : expected;
        });
        SRV *empty = nullptr;
        c->PSSetShaderResources(3, 1, &empty);
        resource->Release();
        image->Release();
        return ok;
    };
    const UINT bc1[] = {0xf8000000,0xf5f5f5f5};
    const UINT bc2[] = {0x55555555,0x55555555,0x07e0,0};
    const UINT bc3[] = {127,0,0x001f,0};
    CHECK(tex_bc1, single(DXGI_FORMAT_BC1_UNORM, bc1, pack(255,0,0)));
    CHECK(tex_bc2, single(DXGI_FORMAT_BC2_UNORM, bc2, pack(0,255,0,85)));
    CHECK(tex_bc3, single(DXGI_FORMAT_BC3_UNORM, bc3, pack(0,0,255,127)));
    // The sample at u=7/16 weights columns 1 and 2 by 3/4 and 1/4.
    // The BC4U endpoints 255,0 and selectors 2,4 yield red 200. Rounding
    // both decoded taps to eight bits before filtering would give 201.
    // Signed blocks mix a negative tap into a positive result.
    auto precise = [&](DXGI_FORMAT format, bool dual, bool sign) {
        UINT base[4] = {};
        auto channel = [&](UINT *out, UINT left, UINT right) {
            UINT row = (left << 3) | (right << 6);
            out[0] = (sign ? 0x817fu : 0xffu) | (row << 16) | (row << 28);
            out[1] = (row >> 4) | (row << 8) | (row << 20);
        };
        channel(base, 2, sign ? 1 : 4);
        channel(base + 2, sign ? 0 : 7, sign ? 7 : 5);
        UINT middleBlock[4] = {};
        UINT tail[] = {sign ? 127u : 37u,0,sign ? 0u : 229u,0};
        UINT pitch = dual ? 16 : 8;
        Init init[] = {{base,pitch}, {middleBlock,pitch}, {tail,pitch}};
        Desc input = td;
        input.Format = format;
        Tex *image = nullptr;
        SRV *resource = nullptr, *empty = nullptr;
        if (d->CreateTexture2D(&input, init, &image) != S_OK) return false;
        bool ok = d->CreateShaderResourceView(image, nullptr, &resource) == S_OK;
        if (ok) {
            c->PSSetShaderResources(3, 1, &resource);
            draw(18);
            ok = uniform(pack(sign ? 182 : 219, dual ? (sign ? 255 : 36) : 0, 0));
            c->PSSetSamplers(2, 1, &linear);
            draw(18);
            ok &= uniform(pack(sign ? 73 : 200, dual ? (sign ? 146 : 55) : 0, 0));
            c->PSSetSamplers(2, 1, &point);
            draw(13);
            ok &= uniform(pack(sign ? 255 : 37, dual && !sign ? 229 : 0, 0));
            c->PSSetShaderResources(3, 1, &empty);
            resource->Release();
        }
        image->Release();
        return ok;
    };
    CHECK(tex_bc4u, precise(DXGI_FORMAT_BC4_UNORM, false, false));
    CHECK(tex_bc5u, precise(DXGI_FORMAT_BC5_UNORM, true, false));
    CHECK(tex_bc4s, precise(DXGI_FORMAT_BC4_SNORM, false, true));
    CHECK(tex_bc5s, precise(DXGI_FORMAT_BC5_SNORM, true, true));

    // The expanded signed image crosses several command and staging
    // boundaries. The lower half must come from the second chunk too.
    auto wide = [&]() {
        static UINT blocks[64][128][4];
        for (int y = 0; y < 64; ++y)
            for (auto &block : blocks[y]) {
                block[0] = y < 32 ? 127 : 0;
                block[2] = y < 32 ? 0 : 127;
            }
        Desc input = td;
        input.Width = 512;
        input.Height = 256;
        input.MipLevels = 1;
        input.Format = DXGI_FORMAT_BC5_SNORM;
        Init init = {blocks, sizeof(blocks[0])};
        Tex *image = nullptr;
        SRV *resource = nullptr, *empty = nullptr;
        if (d->CreateTexture2D(&input, &init, &image) != S_OK) return false;
        bool ok = d->CreateShaderResourceView(image, nullptr, &resource) == S_OK;
        if (ok) {
            c->PSSetShaderResources(3, 1, &resource);
            draw(7);
            ok = check(false, [](int, int y) {
                return y < 24 ? pack(255,0,0) : pack(0,255,0);
            });
            c->PSSetShaderResources(3, 1, &empty);
            resource->Release();
        }
        image->Release();
        return ok;
    };
    CHECK(tex_bc5_rows, wide());

    // Same size and bytes. A texture cache must also match the format.
    UINT twins[16];
    for (auto &pixel : twins) pixel = 0x1100ffee;
    CHECK(tex_rg16, single(DXGI_FORMAT_R16G16_UNORM, twins, pack(255,17,0)));
    CHECK(tex_rgba_twin, single(DXGI_FORMAT_R8G8B8A8_UNORM, twins, pack(238,255,0,17)));
    const UINT encoded[] = {127,0,0x8000,0};
    CHECK(tex_sbc3, single(DXGI_FORMAT_BC3_UNORM_SRGB, encoded, pack(59,0,0,127)));

    // Identical bytes under linear and sRGB views must not share a
    // device image. Alpha is linear throughout.
    UINT encodedPixels[16];
    for (auto &v : encodedPixels) v = storage(128,64,255,85);
    auto srgb = bgra ? DXGI_FORMAT_B8G8R8A8_UNORM_SRGB : DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
    CHECK(tex_encoded, single(td.Format, encodedPixels, pack(128,64,255,85)));
    CHECK(tex_srgb, single(srgb, encodedPixels, pack(55,13,255,85)));
    CHECK(tex_linear_again, single(td.Format, encodedPixels, pack(128,64,255,85)));

    c->PSSetShaderResources(3, 1, &all);
    clear(rgba(0,0,0));
    draw(7);
    CHECK(tex_base, check(false, [](int x, int y) {
        return pack(x < 32 ? 252 : 0, x < 32 ? 0 : 248, y < 24 ? 0 : 248);
    }));

    constexpr auto mag = D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT;
    constexpr auto minify = D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT;
    constexpr auto magMip = D3D11_FILTER_MIN_POINT_MAG_MIP_LINEAR;
    constexpr auto minMip = D3D11_FILTER_MIN_LINEAR_MAG_POINT_MIP_LINEAR;
    // At LOD zero use magnification. Bias +0.25 switches spatial
    // filters even when point mip selection stays on level zero.
    CHECK(tex_mixed_zero, mixedFilter(mag, 0, 0, 2, 19, pack(126,124,248)));
    CHECK(tex_mixed_point, mixedFilter(mag, .25f, 0, 2, 19, pack(0,248,248)));
    CHECK(tex_mixed_linear, mixedFilter(minify, .25f, 0, 2, 19, pack(126,124,248)));
    CHECK(tex_mixed_negative, mixedFilter(minify, -.25f, 0, 2, 19, pack(0,248,248)));
    CHECK(tex_mixed_point_mip, mixedFilter(magMip, .25f, 0, 2, 19, pack(0,240,246)));
    CHECK(tex_mixed_linear_mip, mixedFilter(minMip, .25f, 0, 2, 19, pack(125,120,246)));
    CHECK(tex_mixed_max, mixedFilter(magMip, .25f, 0, 0, 19, pack(126,124,248)));
    CHECK(tex_mixed_min, mixedFilter(minMip, -.25f, .25f, 2, 19, pack(125,120,246)));
    draw(8);
    c->Flush();
    c->PSSetSamplers(2, 1, &linear);
    draw(9);
    CHECK(tex_filter, check(false, [](int x, int) {
        return x < 32 ? pack(252,0,0) : pack(126,124,124);
    }));
    c->PSSetSamplers(2, 1, &point);
    draw(8);
    c->Flush();
    for (auto &p : level) p = storage(0,0,255);
    c->UpdateSubresource(tex, 0, nullptr, level, 16, 0);
    draw(10);
    CHECK(tex_update, check(false, [](int x, int) {
        return x < 32 ? pack(252,0,0) : pack(0,0,255);
    }));
    draw(8);
    c->PSSetShaderResources(3, 1, &middle);
    draw(10);
    CHECK(tex_view, check(false, [](int x, int) {
        return x < 32 ? pack(0,0,255) : pack(244,0,240);
    }));
    // W doubles at the right edge. U reaches one half at x = 128/3.
    draw(11);
    CHECK(tex_perspective, check(false, [](int x, int) {
        return x < 43 ? pack(244,0,240) : pack(0,216,240);
    }));
    // Restricting the view to one mip still permits minification.
    CHECK(tex_one_mag, mixedFilter(mag, -.25f, 0, 2, 20, pack(183,54,240)));
    CHECK(tex_one_min, mixedFilter(mag, .25f, 0, 2, 20, pack(244,0,240)));
    c->PSSetSamplers(2, 1, &mirror);
    draw(12);
    CHECK(tex_mirrored, uniform(pack(0,216,240)));
    auto once = [&](bool filtered) {
        auto desc = sd;
        desc.AddressU = decltype(desc.AddressU)(D3D11_TEXTURE_ADDRESS_MIRROR_ONCE);
        if (filtered) desc.Filter = decltype(desc.Filter)(D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT);
        Sampler *sampler = nullptr;
        if (d->CreateSamplerState(&desc, &sampler) != S_OK || !sampler) return false;
        c->PSSetSamplers(2, 1, &sampler);
        draw(filtered ? 23 : 22);
        // U runs from -2 to 2. Only the central half of the two
        // reflected tiles reads the first texel. Outside, hold the edge.
        bool ok = filtered ? uniform(pack(183,54,240)) : check(false, [](int x, int) {
            return x >= 24 && x < 40 ? pack(244,0,240) : pack(0,216,240);
        });
        c->PSSetSamplers(2, 1, &mirror);
        sampler->Release();
        return ok;
    };
    CHECK(tex_once, once(false));
    CHECK(tex_once_linear, once(true));
    c->PSSetSamplers(2, 1, &border);
    draw(12);
    CHECK(tex_border_pixels, uniform(pack(255,255,0)));
    // Two colors with the same addressing and filtering, then a
    // half-border footprint at U=0 beside the magenta texel.
    auto edge = [&](bool filtered, int strip, UINT expected) {
        auto desc = sd;
        desc.Filter = decltype(desc.Filter)(filtered ? D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT :
                                                       D3D11_FILTER_MIN_MAG_MIP_POINT);
        desc.BorderColor[0] = 32.f / 255;
        desc.BorderColor[1] = 128.f / 255;
        desc.BorderColor[2] = 72.f / 255;
        desc.BorderColor[3] = 63.f / 255;
        Sampler *sampler = nullptr;
        if (d->CreateSamplerState(&desc, &sampler) != S_OK || !sampler) return false;
        c->PSSetSamplers(2, 1, &sampler);
        draw(strip);
        bool ok = uniform(expected);
        c->PSSetSamplers(2, 1, &border);
        sampler->Release();
        return ok;
    };
    CHECK(tex_border_color, edge(false, 12, pack(32,128,72,63)));
    draw(12);
    CHECK(tex_border_restore, uniform(pack(255,255,0)));
    CHECK(tex_border_linear, edge(true, 21, pack(138,64,156,159)));
    // Restore full intensity for the LOD-limit and modulation checks.
    for (int i = 0; i < 4; ++i) mip[i] = i & 1 ? storage(0,255,255) : storage(255,0,255);
    c->UpdateSubresource(tex, 1, nullptr, mip, 8, 0);
    c->PSSetShaderResources(3, 1, &all);
    c->PSSetSamplers(2, 1, &point);
    draw(13);
    CHECK(tex_minified, uniform(pack(255,255,255)));
    // Blue base, magenta/cyan middle, white last. Change only the
    // sampler while the same three levels stay bound.
    c->PSSetSamplers(2, 1, &minimum);
    draw(7);
    CHECK(tex_min_pixels, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,255) : pack(0,255,255);
    }));
    c->PSSetSamplers(2, 1, &maximum);
    draw(13);
    CHECK(tex_max_pixels, uniform(pack(0,0,255)));
    c->PSSetSamplers(2, 1, &range);
    draw(18);
    CHECK(tex_min_mix, uniform(pack(191,0,255)));
    draw(13);
    CHECK(tex_max_mix, uniform(pack(64,255,255)));
    c->PSSetSamplers(2, 1, &point);

    for (int i = 0; i < 16; ++i)
        level[i] = (i&2) ? storage(0,255,0,128) : storage(255,0,0,128);
    c->UpdateSubresource(tex, 0, nullptr, level, 16, 0);
    draw(7);
    CHECK(tex_alpha_copy, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0,128) : pack(0,255,0,128);
    }));
    // Destination alpha comes from the previous texture draw. Reverse
    // subtraction clears it on both halves, including after Flush.
    CHECK(tex_dest_alpha, bind({D3D11_BLEND_DEST_ALPHA, D3D11_BLEND_INV_DEST_ALPHA,
                                add, one, one, D3D11_BLEND_OP_REV_SUBTRACT}));
    draw(8);
    c->Flush();
    draw(10);
    CHECK(tex_dest_pixels, check(false, [](int x, int) {
        return x < 32 ? pack(255,0,0,0) : pack(128,127,0,0);
    }));
    c->OMSetBlendState(nullptr, nullptr, ~0u);
    PS *modulate = nullptr;
    if constexpr (eleven) {
        CHECK(tex_modulate, d->CreatePixelShader(modulate_ps, sizeof(modulate_ps), nullptr, &modulate) == S_OK && modulate);
        c->PSSetShader(modulate, nullptr, 0);
    } else {
        CHECK(tex_modulate, d->CreatePixelShader(modulate_ps, sizeof(modulate_ps), &modulate) == S_OK && modulate);
        c->PSSetShader(modulate);
    }
    draw(15);
    auto tinted = [](int x, UINT a) {
        UINT red = ((2*x+1)*255+64)/128;
        return x < 32 ? pack(red,0,0,a) : pack(0,64,0,a);
    };
    CHECK(tex_tint, check(false, [&](int x, int) { return tinted(x,32); }));
    // Rounding .003 to one byte before multiplying would produce
    // alpha one. Full precision gives 128 * .003, which rounds to zero.
    draw(16);
    CHECK(tex_precise, uniform(pack(128,0,0,0)));
    draw(15);
    if constexpr (eleven) c->PSSetShader(sample, nullptr, 0);
    else c->PSSetShader(sample);
    modulate->Release();
    CHECK(tex_alpha_mask, bind({one, zero, add, one, zero, add, 8}));
    draw(7);
    CHECK(tex_mask_pixels, check(false, [&](int x, int) { return tinted(x,128); }));

    CHECK(tex_alpha, bind({D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA, add, zero, one, add, 7}));
    c->OMSetRenderTargets(1, &rt, ds);
    auto sampled = [&](UINT second) {
        clear(rgba(0,0,255));
        c->ClearDepthStencilView(ds, D3D11_CLEAR_DEPTH, 1, 0);
        draw(8);
        c->Flush();
        draw(second);
    };
    auto mixed = [](int x, int) { return x < 32 ? pack(128,0,127) : pack(0,128,127); };
    // This Z cannot round-trip through signed binary32 clip space.
    sampled(14);
    CHECK(tex_replay, check(false, mixed));
    sampled(7);
    CHECK(tex_depth_color, check(false, mixed));
    CHECK(tex_depth_values, check(true, [](int x, int) {
        return x < 32 ? 0x3e800000u : 0x3f000000u;
    }));
    sampled(7);
    HRESULT result = chain->Present(0, 0);
    if (result == DXGI_STATUS_OCCLUDED) d3d9_report("dxgi_occluded", true);
    if (!d3d9_report(api == 10 ? "tex10_present" : api == 101 ? "tex101_present" : "tex11_present",
                    result == S_OK || result == DXGI_STATUS_OCCLUDED)) return false;
    Sleep(1300);
    SRV *nullView = nullptr;
    Sampler *nullSampler = nullptr;
    c->PSSetShaderResources(3, 1, &nullView);
    c->PSSetSamplers(2, 1, &nullSampler);
    if constexpr (eleven) c->PSSetShader(ps, nullptr, 0);
    else c->PSSetShader(ps);
    sample->Release();
    range->Release();
    maximum->Release();
    minimum->Release();
    border->Release();
    mirror->Release();
    linear->Release();
    point->Release();
    all->Release();
    middle->Release();
    tex->Release();

    // A discard swap chain need not preserve its back buffer after Present.
    scene();
    roundTrip();
    snapshot->Release();
    HRESULT hr = chain->Present(0, 0);
    if (hr == DXGI_STATUS_OCCLUDED) d3d9_report("dxgi_occluded", true);
    if (!d3d9_report(api == 10 ? "om10_present" : api == 101 ? "om101_present" : "om11_present",
                    hr == S_OK || hr == DXGI_STATUS_OCCLUDED)) return false;
    Sleep(1300);

    // Reuse the same chain beyond the fixed triangle target. Unbind and
    // release all references to the original back buffer before resizing.
    c->OMSetRenderTargets(0, nullptr, nullptr);
    c->OMSetBlendState(nullptr, nullptr, ~0u);
    rt->Release();
    ds->Release();
    depth->Release();
    back->Release();
    colorRead->Release();
    depthRead->Release();
    rt = nullptr;
    ds = nullptr;
    back = depth = colorRead = depthRead = nullptr;
    DXGI_SWAP_CHAIN_DESC swapDesc = {};
    constexpr UINT resize = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
    CHECK(om_large_resize, chain->GetDesc(&swapDesc) == S_OK &&
          SetWindowPos(swapDesc.OutputWindow, nullptr, 0, 0, 600, 400, resize) &&
          chain->ResizeBuffers(0, 600, 400, DXGI_FORMAT_UNKNOWN, 0) == S_OK);
    CHECK(om_large_target, chain->GetBuffer(0, IID_PPV_ARGS(&back)) == S_OK && back &&
          d->CreateRenderTargetView(back, nullptr, &rt) == S_OK && rt);
    back->GetDesc(&desc);
    CHECK(om_large_staging, desc.Width == 600 && desc.Height == 400 && staging(&colorRead));
    vp.Width = 600;
    vp.Height = 400;
    c->RSSetViewports(1, &vp);
    c->OMSetRenderTargets(1, &rt, nullptr);
    clear(rgba(0,0,255));
    draw(2);
    CHECK(om_large_color, check(false, [](int x, int) {
        return x < 300 ? pack(255,0,0,128) : pack(0,0,255);
    }));

    desc.Format = DXGI_FORMAT_D32_FLOAT;
    desc.BindFlags = D3D11_BIND_DEPTH_STENCIL;
    desc.MiscFlags = 0;
    CHECK(om_large_depth, d->CreateTexture2D(&desc, nullptr, &depth) == S_OK && depth &&
          d->CreateDepthStencilView(depth, nullptr, &ds) == S_OK && ds && staging(&depthRead));
    c->OMSetRenderTargets(1, &rt, ds);
    auto opaque = [&]() {
        clear(rgba(0,0,255));
        c->ClearDepthStencilView(ds, D3D11_CLEAR_DEPTH, 1, 0);
        draw(2);
        draw(3);
    };
    opaque();
    CHECK(om_large_z, check(true, [](int x, int) {
        return x < 300 ? 0x3e800000u : 0x3f400000u;
    }));
    opaque();
    hr = chain->Present(0, 0);
    if (hr == DXGI_STATUS_OCCLUDED) d3d9_report("dxgi_occluded", true);
    if (!d3d9_report(api == 10 ? "large10_present" : api == 101 ? "large101_present" : "large11_present",
                    hr == S_OK || hr == DXGI_STATUS_OCCLUDED)) return false;
    Sleep(1300);
    CHECK(om_small_window, SetWindowPos(swapDesc.OutputWindow, nullptr, 0, 0, 64, 48, resize));
    c->ClearState();
    live->Release();
    vertices->Release();
    layout->Release();
    ps->Release();
    vs->Release();
    rt->Release();
    ds->Release();
    depth->Release();
    back->Release();
    colorRead->Release();
    depthRead->Release();
    c->Flush();
    if constexpr (eleven) mrt::run(d, c);
    else mrt::ten(d);
    CHECK(om_outputs, outputs_ok);
    CHECK(om_complete, d->GetDeviceRemovedReason() == S_OK);
    return true;
}

static bool exercise(HINSTANCE instance) {
    HWND window = CreateWindowExW(0, L"STATIC", L"Blend", WS_POPUP | WS_VISIBLE,
                                  200, 200, 64, 48, nullptr, nullptr, instance, nullptr);
    CHECK(om_window, window);
    DXGI_SWAP_CHAIN_DESC sd = {};
    sd.BufferDesc.Width = 64;
    sd.BufferDesc.Height = 48;
    sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.SampleDesc.Count = sd.BufferCount = 1;
    sd.OutputWindow = window;
    sd.Windowed = TRUE;
    IDXGISwapChain *chain = nullptr;
    constexpr UINT flags = D3D10_CREATE_DEVICE_SINGLETHREADED | D3D10_CREATE_DEVICE_BGRA_SUPPORT;
    ID3D10Device *ten = nullptr;
    CHECK(om10, D3D10CreateDeviceAndSwapChain(nullptr, D3D10_DRIVER_TYPE_WARP, nullptr, flags,
          D3D10_SDK_VERSION, &sd, &chain, &ten) == S_OK && ten && chain);
    if (!run<10>(ten,ten,chain)) return false;
    CHECK(om10_drop, chain->Release() == 0 && ten->Release() == 0);
    sd.BufferDesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    ID3D10Device1 *newer = nullptr;
    CHECK(om101, D3D10CreateDeviceAndSwapChain1(nullptr, D3D10_DRIVER_TYPE_WARP, nullptr, flags,
          D3D10_FEATURE_LEVEL_10_1, D3D10_1_SDK_VERSION, &sd, &chain, &newer) == S_OK && newer && chain);
    if (!run<101>(newer,newer,chain)) return false;
    CHECK(om101_drop, chain->Release() == 0 && newer->Release() == 0);
    ID3D11Device *d = nullptr;
    ID3D11DeviceContext *c = nullptr;
    D3D_FEATURE_LEVEL want = D3D_FEATURE_LEVEL_10_1;
    CHECK(om11, D3D11CreateDeviceAndSwapChain(nullptr, D3D_DRIVER_TYPE_WARP, nullptr,
          D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_BGRA_SUPPORT, &want, 1,
          D3D11_SDK_VERSION, &sd, &chain, &d, nullptr, &c) == S_OK && c && d && chain);
    if (!run<11>(d,c,chain)) return false;
    c->Release();
    CHECK(om11_drop, chain->Release() == 0 && d->Release() == 0);
    CHECK(om_destroy, DestroyWindow(window));
    return true;
}

extern "C" int d3d9_probe(HINSTANCE instance) {
    return exercise(instance) ? 0 : 1;
}
