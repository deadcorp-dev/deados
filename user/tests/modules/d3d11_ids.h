#include "d3d11_fetch.h"
#include "d3d11_filtered.h"
#include "d3d11_texels.h"

// The viewport maps each grid cell to 8x8 pixels. The procedural quad
// occupies its central 6x6 pixels. No inputs are bound on entry.
namespace ids {
template<class Mapped>
static bool grid(const Mapped &m, UINT count, bool triangle, UINT shift, bool rgba = false) {
    bool ok = m.RowPitch >= 256;
    auto channel = [](UINT x) { return (255*x+4)/8; };
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xff000000;
            if (y >= 8 && y < 40) {
                UINT col = x/8, line = (y-8)/8;
                UINT u = x%8-1-shift, v = y%8-1;
                if (line*8+col < count && u < 6 && v < 6 && (!triangle || u+v < 5))
                    expected |= channel(col)<<16 | channel(8-2*line)<<8 | channel(8-col);
            }
            if (rgba)
                expected = (expected & 0xff00ff00) | ((expected & 255)<<16) | ((expected>>16) & 255);
            if (row[x] != expected) ok = false;
        }
    }
    return ok;
}

static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   UINT count, bool triangle, UINT shift = 0) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = grid(m,count,triangle,shift);
    c->Unmap(read, 0);
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    ID3D11VertexShader *tiles = nullptr, *shifted = nullptr;
    ID3D11PixelShader *ps = nullptr;
    ID3D11InputLayout *per_vertex = nullptr, *per_instance = nullptr;
    check("ids_generated", d->CreateVertexShader(tiles_code, sizeof(tiles_code), nullptr, &tiles) == S_OK && tiles);
    check("ids_mixed", d->CreateVertexShader(shifted_code, sizeof(shifted_code), nullptr, &shifted) == S_OK && shifted);
    check("ids_pixel", d->CreatePixelShader(pixel_code, sizeof(pixel_code), nullptr, &ps) == S_OK && ps);
    D3D11_INPUT_ELEMENT_DESC element = {"SHIFT",0,DXGI_FORMAT_R32G32B32A32_FLOAT,3,0,D3D11_INPUT_PER_VERTEX_DATA,0};
    check("ids_vertex_layout", d->CreateInputLayout(&element, 1, shifted_code, sizeof(shifted_code), &per_vertex) == S_OK && per_vertex);
    element.InputSlotClass = D3D11_INPUT_PER_INSTANCE_DATA;
    element.InstanceDataStepRate = 1;
    check("ids_instance_layout", d->CreateInputLayout(&element, 1, shifted_code, sizeof(shifted_code), &per_instance) == S_OK && per_instance);
    check("ids_missing_input", d->CreateInputLayout(&element, 0, shifted_code, sizeof(shifted_code), nullptr) == E_INVALIDARG);

    // All indexed draws skip the two leading sentinels. IDs 4..7 select
    // corners 0..3, while a base of -3 reads vertex records 1..4.
    static const WORD indices[] = {99,99, 4,5,6,6,5,7};
    static const float tint[] = {.5f,1,1,1};
    static const float shifts[][4] = {{}, {1/32.f}, {1/32.f}, {1/32.f}, {1/32.f}, {}, {}, {}};
    auto delta = make_buffer(d, shifts, sizeof(shifts), D3D11_BIND_VERTEX_BUFFER);
    auto ib = make_buffer(d, indices, sizeof(indices), D3D11_BIND_INDEX_BUFFER);
    auto cb = make_buffer(d, tint, sizeof(tint), D3D11_BIND_CONSTANT_BUFFER);
    if (check("ids_ready", tiles && shifted && ps && per_vertex && per_instance && delta && ib && cb)) {
        static const float black[] = {0,0,0,1};
        D3D11_VIEWPORT vp = {0,8,64,32,0,1};
        c->RSSetViewports(1, &vp);
        c->OMSetRenderTargets(1, &view, nullptr);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->PSSetShader(ps, nullptr, 0);
        c->PSSetConstantBuffers(0, 1, &cb);
        c->VSSetShader(tiles, nullptr, 0);
        c->ClearRenderTargetView(view, black);
        c->Draw(3, 1);
        check("ids_draw", pixels(c, dst, back, 1, true));
        c->ClearRenderTargetView(view, black);
        c->DrawInstanced(3, 11, 5, 9);
        check("ids_draw_instanced", pixels(c, dst, back, 11, true));
        c->IASetIndexBuffer(ib, DXGI_FORMAT_R16_UINT, 2);
        c->ClearRenderTargetView(view, black);
        c->DrawIndexed(6, 1, -3);
        check("ids_draw_indexed", pixels(c, dst, back, 1, false));
        c->VSSetShader(shifted, nullptr, 0);
        UINT stride = 16, offset = 0;
        c->IASetVertexBuffers(3, 1, &delta, &stride, &offset);
        c->IASetInputLayout(per_vertex);
        c->ClearRenderTargetView(view, black);
        c->DrawIndexedInstanced(6, 9, 1, -3, 5);
        check("ids_vertex_fetch", pixels(c, dst, back, 9, false, 1));
        c->IASetInputLayout(per_instance);
        c->ClearRenderTargetView(view, black);
        c->DrawIndexedInstanced(6, 3, 1, -3, 2);
        check("ids_instance_fetch", pixels(c, dst, back, 3, false, 1));
        c->IASetInputLayout(nullptr);
        c->VSSetShader(tiles, nullptr, 0);
        c->ClearRenderTargetView(view, black);
        c->DrawIndexedInstanced(6, 32, 1, 1, 7);
        check("ids_grid", pixels(c, dst, back, 32, false));
        if (check("ids_present", present_frame(chain))) Sleep(1500);
        texels::run(d, c, chain, back, dst, view);
        bool sampled = filtered::run(d, c, chain, back, dst, view);
        fetch_test::run(d, c, chain, back, dst, view);
        c->ClearState();
        if (sampled) check("filtered_clear", filtered::bound(c, nullptr, nullptr));
    }
    if (delta) delta->Release();
    if (ib) ib->Release();
    if (cb) cb->Release();
    if (per_vertex) per_vertex->Release();
    if (per_instance) per_instance->Release();
    if (ps) ps->Release();
    if (shifted) shifted->Release();
    if (tiles) tiles->Release();
}
}
