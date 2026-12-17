// Reuse the triangle layout, transform and pixel tint. The input assembler
// reads the original compute output. Staging copies only follow DrawIndexed.
#include "d3d11_instances.h"

namespace bars {
constexpr UINT prefix = D3D11_CS_4_X_RAW_UAV_BYTE_ALIGNMENT;
constexpr UINT vertex_bytes = 32 * 32, index_bytes = 48 * 4;
constexpr UINT bytes = prefix + vertex_bytes + index_bytes + 64;

static bool geometry(ID3D11DeviceContext *c, ID3D11Buffer *read, ID3D11Buffer *mesh, UINT phase) {
    c->CopyResource(read, mesh);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    const auto *words = (const UINT *)m.pData;
    bool ok = true;
    for (UINT i = 0; i < bytes/4; ++i) {
        if ((i < prefix/4 || i >= (bytes-64)/4) && words[i] != 0xabcdef01) ok = false;
    }
    const auto *vertices = words + prefix/4;
    const auto *indices = vertices + vertex_bytes/4;
    static const UINT order[] = {0,1,2,2,1,3};
    for (UINT bar = 0; bar < 8; ++bar) {
        const UINT h = 1 + (bar ^ phase);
        for (UINT k = 0; k < 6; ++k)
            if (indices[6*bar+k] != 4*bar + order[k]) ok = false;
        for (UINT lane = 0; lane < 4; ++lane) {
            float v[] = {(4 + 7*bar + 5*(lane%2))/64.f, lane < 2 ? 1-h/8.f : 1.f, 0, 1,
                         1-bar/8.f, h/8.f, bar/4.f, 1};
            for (UINT k = 0; k < 8; ++k)
                if (vertices[32*bar+8*lane+k] != __builtin_bit_cast(UINT, v[k])) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back, UINT phase) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    auto channel = [](UINT x) { return (255*x+4)/8; };
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xff000000;
            if (x >= 4 && x < 60 && (x-4)%7 < 5) {
                UINT bar = (x-4)/7, h = 1 + (bar ^ phase);
                if (y >= 40-4*h && y < 40)
                    expected |= channel(bar)<<16 | channel(h)<<8 | channel(8-bar);
            }
            if (row[x] != expected) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static void bind(ID3D11DeviceContext *c, ID3D11Buffer *mesh) {
    UINT stride = 32, offset = prefix;
    c->IASetVertexBuffers(0, 1, &mesh, &stride, &offset);
    c->IASetIndexBuffer(mesh, DXGI_FORMAT_R32_UINT, prefix + vertex_bytes);
}

enum Metadata { Requested, Reset, EmptyVertex };
static bool bound(ID3D11DeviceContext *c, ID3D11Buffer *expected, Metadata state = Requested) {
    ID3D11Buffer *vb = nullptr, *ib = nullptr;
    UINT stride = 99, offset = 99, start = 99;
    DXGI_FORMAT format = DXGI_FORMAT_R16_UINT;
    c->IAGetVertexBuffers(0, 1, &vb, &stride, &offset);
    c->IAGetIndexBuffer(&ib, &format, &start);
    bool ok = vb == expected && ib == expected;
    ok &= stride == (state == Reset ? 0u : 32u) && offset == (state == Reset ? 0u : prefix);
    ok &= start == (state == Requested ? prefix + vertex_bytes : 0u) &&
          format == (state == Requested ? DXGI_FORMAT_R32_UINT : DXGI_FORMAT_UNKNOWN);
    if (ib) ib->Release();
    if (vb) vb->Release();
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    static UINT guard[bytes/4];
    for (auto &word : guard) word = 0xabcdef01;
    ID3D11ComputeShader *cs = nullptr;
    ID3D11Buffer *mesh = nullptr, *read = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr, *off = nullptr;
    check("bars_shader", d->CreateComputeShader(bars_code, sizeof(bars_code), nullptr, &cs) == S_OK && cs);
    D3D11_BUFFER_DESC b = {bytes, D3D11_USAGE_DEFAULT,
        D3D11_BIND_VERTEX_BUFFER | D3D11_BIND_INDEX_BUFFER | D3D11_BIND_UNORDERED_ACCESS,
        0, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS};
    D3D11_SUBRESOURCE_DATA init = {guard};
    if (check("bars_buffer", d->CreateBuffer(&b, &init, &mesh) == S_OK && mesh)) {
        D3D11_UNORDERED_ACCESS_VIEW_DESC u = {DXGI_FORMAT_R32_TYPELESS, D3D11_UAV_DIMENSION_BUFFER};
        u.Buffer = {prefix/4, (vertex_bytes + index_bytes)/4, D3D11_BUFFER_UAV_FLAG_RAW};
        check("bars_view", d->CreateUnorderedAccessView(mesh, &u, &uav) == S_OK && uav);
    }
    b = {bytes, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    check("bars_staging", d->CreateBuffer(&b, nullptr, &read) == S_OK && read);
    UINT params[4] = {};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    if (check("bars_ready", cs && uav && cb && read)) {
        D3D11_VIEWPORT vp = {0,8,64,32,0,1};
        static const float black[] = {0,0,0,1};
        c->RSSetViewports(1, &vp);
        c->CSSetShader(cs, nullptr, 0);
        c->CSSetConstantBuffers(0, 1, &cb);
        for (UINT pass = 0; pass < 2; ++pass) {
            params[0] = pass * 5;
            c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
            c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
            if (pass) check("bars_evict", bound(c, nullptr, Reset));
            else {
                bind(c, mesh);
                check("bars_conflict", bound(c, nullptr));
            }
            c->Dispatch(8, 1, 1);
            c->CSSetUnorderedAccessViews(0, 1, &off, nullptr);
            bind(c, mesh);
            check(pass ? "bars_rebind" : "bars_bind", bound(c, mesh));
            c->ClearRenderTargetView(view, black);
            c->DrawIndexed(48, 0, 0);
            check(pass ? "bars_changed_mesh" : "bars_mesh", geometry(c, read, mesh, params[0]));
            check(pass ? "bars_changed_pixels" : "bars_pixels", pixels(c, dst, back, params[0]));
        }
        if (check("bars_present", present_frame(chain))) Sleep(1500);
        instances::run(d, c, chain, back, dst, view, mesh, uav, prefix);
        bind(c, mesh);
        uav->Release();
        uav = nullptr;
        mesh->Release();
        check("bars_pinned", bound(c, mesh));
        mesh = nullptr;
        c->CSSetShader(nullptr, nullptr, 0);
        ID3D11Buffer *none = nullptr;
        c->CSSetConstantBuffers(0, 1, &none);
    }
    if (cb) cb->Release();
    if (uav) uav->Release();
    if (read) read->Release();
    if (mesh) mesh->Release();
    if (cs) cs->Release();
}
}
