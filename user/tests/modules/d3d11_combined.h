// Reuse the quad's 4x4 RGBA checker. The second texture is BGRA with
// two mips. Its implicit LOD rounds to 0 for xy and 1 for yx.
namespace combined {
constexpr UINT last = D3D11_COMMONSHADER_INPUT_RESOURCE_SLOT_COUNT - 1;
constexpr UINT top = 0x7f19324b;
static UINT tile(UINT i, UINT j) {
    return 0x7f000000 | (16+32*i)<<16 | (16+32*j)<<8 | (32+48*(i^j));
}

static bool bound(ID3D11DeviceContext *c, ID3D11ShaderResourceView *a,
                  ID3D11ShaderResourceView *b, ID3D11ShaderResourceView *d) {
    ID3D11ShaderResourceView *got[3] = {};
    c->PSGetShaderResources(last-2, 3, got);
    bool ok = got[0] == a && got[1] == b && got[2] == d;
    for (auto v : got) if (v) v->Release();
    return ok;
}

#include "d3d11_gradients.h"
#include "d3d11_offsets.h"

enum Base { Empty, Checker, Shared };
enum Detail { Missing, Level0, Level1 };
enum Formula { Sum, Reordered, Split, Weighted };
static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   Base base, Detail detail, UINT rowHeight = 12, Formula formula = Sum) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT i = y/rowHeight, j = x/16;
            // Each channel sum fits in a byte. Only the base RGB is scaled by 0.4.
            UINT a = base == Empty ? 0 : base == Shared ? 0x7f0a141e :
                     ((i^j)&1) ? 0x80006600 : 0x80660000;
            UINT b = detail == Missing ? 0 : detail == Level0 ? top : tile(i,j);
            if (formula == Weighted) {
                // Both weights operate in RGBA, then the target stores BGRA.
                a = (a & 0xffffff) | 0x40000000;
                b = ((b & 0xff) >> 3) | ((b & 0xff00) >> 1) |
                    ((b & 0xff0000) >> 2) | (b & 0xff000000);
                if (row[x] != a+b) ok = false;
            } else if (formula != Sum) {
                // The checker is RGBA. The detail tile and target are
                // BGRA. Source red becomes blue before subtraction.
                UINT blue = ((i^j)&1) ? 0 : 255-((b>>8)&255);
                UINT green = ((i^j)&1) ? 204-((b>>16)&255) : 0;
                UINT alpha = (b&255)<128 ? 128-(b&255) : 0;
                if (formula == Split) {
                    // The second masked MAD adds to green and alpha.
                    green = ((i^j)&1 ? 204 : 0) + ((b>>16)&255);
                    alpha = 128 + (b&255);
                    if (green>255) green=255;
                    if (alpha>255) alpha=255;
                }
                if (row[x] != (blue | green<<8 | alpha<<24)) ok = false;
            } else if (row[x] != a+b) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view,
                ID3D11ShaderResourceView *checker, ID3D11SamplerState *point, ID3D11Buffer *pc) {
    ID3D11PixelShader *shader = nullptr;
    if (!check("combined_shader", d->CreatePixelShader(combined_code, sizeof(combined_code),
                                                       nullptr, &shader) == S_OK && shader)) return;
    static UINT fine[32][80], coarse[16][40];
    for (auto &row : fine) for (auto &p : row) p = top;
    for (UINT y = 0; y < 16; ++y)
        for (UINT x = 0; x < 40; ++x) coarse[y][x] = tile(x/10,y/4);
    D3D11_SUBRESOURCE_DATA levels[] = {{fine,320}, {coarse,160}};
    D3D11_TEXTURE2D_DESC t = {80,32,2,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *image = nullptr;
    ID3D11RenderTargetView *output = nullptr;
    ID3D11ShaderResourceView *full = nullptr, *tail = nullptr;
    if (check("combined_texture", d->CreateTexture2D(&t, levels, &image) == S_OK && image)) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {t.Format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D = {1,1};
        check("combined_full", d->CreateShaderResourceView(image, nullptr, &full) == S_OK && full);
        check("combined_tail", d->CreateShaderResourceView(image, &s, &tail) == S_OK && tail);
        check("combined_output", d->CreateRenderTargetView(image, nullptr, &output) == S_OK && output);
        image->Release();
    }
    D3D11_SAMPLER_DESC sd = {};
    sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sd.ComparisonFunc = D3D11_COMPARISON_NEVER;
    sd.MaxAnisotropy = 1;
    ID3D11SamplerState *fixed = nullptr;
    check("combined_limit", d->CreateSamplerState(&sd, &fixed) == S_OK && fixed);
    if (check("combined_ready", full && tail && output && fixed)) {
        static const float tint[] = {.4f,.4f,.4f,1}, clear[] = {0,0,1,1};
        c->UpdateSubresource(pc, 0, nullptr, tint, 0, 0);
        c->PSSetShader(shader, nullptr, 0);
        auto draw = [&](Base a, Detail b) {
            c->ClearRenderTargetView(view, clear);
            c->Draw(6,0);
            return pixels(c,dst,back,a,b);
        };
        ID3D11ShaderResourceView *views[] = {full,tail,full};
        c->PSSetShaderResources(last-2, 3, views);
        check("combined_range", bound(c, full, tail, full));
        c->OMSetRenderTargets(1, &output, nullptr);
        check("combined_evict", bound(c, nullptr, tail, nullptr));
        c->PSSetShaderResources(last-2, 3, views);
        check("combined_conflict", bound(c, nullptr, tail, nullptr));
        c->OMSetRenderTargets(1, &view, nullptr);
        c->VSSetShaderResources(last, 1, &checker);
        ID3D11ShaderResourceView *pair[] = {checker,full}, *none = nullptr;
        c->PSSetShaderResources(last-1, 2, pair);
        ID3D11SamplerState *states[] = {point,fixed};
        c->PSSetSamplers(14, 2, states);
        check("combined_bind", bound(c, nullptr, checker, full));
        check("combined_pixels", draw(Checker, Level1));
        c->PSSetSamplers(14, 1, &fixed);
        check("combined_clamp", draw(Checker, Level0));
        c->PSSetSamplers(14, 1, &point);
        c->PSSetSamplers(15, 1, &point);
        c->PSSetShaderResources(last-1, 1, &full);
        check("combined_gradients", draw(Shared, Level1));
        c->PSSetShaderResources(last-1, 1, &none);
        check("combined_detail_only", draw(Empty, Level1));
        c->PSSetShaderResources(last, 1, &none);
        c->PSSetShaderResources(last-1, 1, &checker);
        check("combined_base_only", draw(Checker, Missing));
        c->PSSetShaderResources(last, 1, &tail);
        check("combined_partial", bound(c, nullptr, checker, tail));
        check("combined_relative", draw(Checker, Level1));
        // Exact per-pixel slopes for both reads. Keep the 64x48 target,
        // so the bottom quarter of the square viewport is clipped.
        D3D11_VIEWPORT square = {0,0,64,64,0,1};
        c->RSSetViewports(1, &square);
        c->ClearRenderTargetView(view, clear);
        c->Draw(6,0);
        check("combined_square", pixels(c,dst,back,Checker,Level1,16));
        const float reorderedScale[] = {.4f,.8f,1,1};
        c->UpdateSubresource(pc, 0, nullptr, reorderedScale, 0, 0);
        auto variant = [&](const BYTE *code, SIZE_T length, Formula formula) {
            ID3D11PixelShader *ps = nullptr;
            if (d->CreatePixelShader(code,length,nullptr,&ps)!=S_OK || !ps) return false;
            c->PSSetShader(ps,nullptr,0);
            ps->Release();
            c->ClearRenderTargetView(view, clear);
            c->Draw(6,0);
            return pixels(c,dst,back,Checker,Level1,16,formula);
        };
        check("reorder40_pixels", variant(reorder40_code,sizeof(reorder40_code),Reordered));
        check("reorder41_pixels", variant(reorder_code,sizeof(reorder_code),Reordered));
        check("split_channels_pixels", variant(splitChannels_code,sizeof(splitChannels_code),Split));
        const float weights[] = {.4f,.4f,.4f,.5f, .25f,.5f,.125f,1};
        auto pairWeights = make_buffer(d, weights, sizeof(weights), D3D11_BIND_CONSTANT_BUFFER);
        if (check("weighted_buffer", pairWeights != nullptr)) {
            c->PSSetConstantBuffers(0, 1, &pairWeights);
            pairWeights->Release();
            check("weighted40_pixels", variant(weighted40_code,sizeof(weighted40_code),Weighted));
            check("weighted41_pixels", variant(weighted_code,sizeof(weighted_code),Weighted));
            c->PSSetConstantBuffers(0, 1, &pc);
        }
        c->UpdateSubresource(pc, 0, nullptr, tint, 0, 0);
        c->PSSetShader(shader, nullptr, 0);
        square.Height = 48;
        c->RSSetViewports(1, &square);
        ID3D11ShaderResourceView *other = nullptr;
        c->VSGetShaderResources(last, 1, &other);
        check("combined_independent", other == checker);
        if (other) other->Release();
        c->PSSetShaderResources(last, 1, &full);
        full->Release();
        check("combined_retained", bound(c, nullptr, checker, full) && draw(Checker, Level1));
        full = nullptr;
        if (check("combined_present", present_frame(chain))) Sleep(1500);
        gradients::run(d, c, chain, back, dst, view, pc, point, fixed);
        offsets::run(d, c, chain, back, dst, view, pc, point, fixed);
    }
    if (full) full->Release();
    if (tail) tail->Release();
    if (output) output->Release();
    if (fixed) fixed->Release();
    shader->Release();
}
}
