// Reuse the ID probe's index buffer, viewport, pixel shader and render target.
// The vertex shader fetches all three tables without a vertex input layout.
namespace fetch_test {
constexpr UINT slot = D3D11_COMMONSHADER_INPUT_RESOURCE_SLOT_COUNT - 3;
constexpr UINT prefix = D3D11_CS_4_X_RAW_UAV_BYTE_ALIGNMENT;
constexpr UINT first = prefix/16;
constexpr auto format = DXGI_FORMAT_R32G32B32A32_FLOAT;

static bool bound(ID3D11DeviceContext *c, ID3D11ShaderResourceView *a,
                  ID3D11ShaderResourceView *b, ID3D11ShaderResourceView *d) {
    ID3D11ShaderResourceView *got[3] = {};
    c->VSGetShaderResources(slot, 3, got);
    bool ok = got[0] == a && got[1] == b && got[2] == d;
    for (auto *v : got) if (v) v->Release();
    return ok;
}

static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   UINT phase, UINT colors) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    auto channel = [](UINT x) { return (255*x+4)/8; };
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xff000000;
            if (y >= 8 && y < 40 && x%8-1 < 6 && y%8-1 < 6) {
                UINT col = x/8, line = (y-8)/8;
                if (line*8+col >= colors) expected = 0;
                else expected |= channel(col^phase)<<16 | channel(2*line)<<8 | channel(col^line);
            }
            if (row[x] != expected) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    ID3D11VertexShader *vs = nullptr;
    ID3D11ComputeShader *cs = nullptr;
    check("fetch_shader", d->CreateVertexShader(fetch_code, sizeof(fetch_code), nullptr, &vs) == S_OK && vs);
    check("fetch_compute", d->CreateComputeShader(palette_code, sizeof(palette_code), nullptr, &cs) == S_OK && cs);
    // The corner view skips record zero. The bound indices run from 4 to 7.
    static const float points[][4] = {
        {}, {}, {}, {}, {}, {}, {.1875f}, {0,-.375f}, {.1875f,-.375f},
    };
    auto corners = make_buffer(d, points, sizeof(points), D3D11_BIND_SHADER_RESOURCE);
    ID3D11Buffer *tables = nullptr;
    D3D11_BUFFER_DESC b = {prefix+1024, D3D11_USAGE_DEFAULT,
        D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS,
        0, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS};
    check("fetch_buffers", d->CreateBuffer(&b, nullptr, &tables) == S_OK && tables && corners);
    UINT params[4] = {};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    ID3D11UnorderedAccessView *uav = nullptr, *off = nullptr;
    ID3D11ShaderResourceView *src[3] = {}, *limited = nullptr, *none = nullptr;
    if (corners && tables) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {format, D3D11_SRV_DIMENSION_BUFFER};
        s.Buffer.FirstElement = 1;
        s.Buffer.NumElements = 8;
        check("fetch_validate", d->CreateShaderResourceView(corners, &s, nullptr) == S_FALSE);
        check("fetch_corners", d->CreateShaderResourceView(corners, &s, src) == S_OK && src[0]);
        s.Buffer.NumElements = 9;
        ID3D11ShaderResourceView *bad = nullptr;
        check("fetch_range", d->CreateShaderResourceView(corners, &s, &bad) == E_INVALIDARG && !bad);
        if (bad) bad->Release();
        s.Buffer.FirstElement = first;
        s.Buffer.NumElements = 32;
        check("fetch_origins", d->CreateShaderResourceView(tables, &s, src+1) == S_OK && src[1]);
        s.Buffer.FirstElement = first+32;
        check("fetch_colors", d->CreateShaderResourceView(tables, &s, src+2) == S_OK && src[2]);
        s.Buffer.NumElements = 13;
        check("fetch_short", d->CreateShaderResourceView(tables, &s, &limited) == S_OK && limited);
        D3D11_UNORDERED_ACCESS_VIEW_DESC u = {DXGI_FORMAT_R32_TYPELESS, D3D11_UAV_DIMENSION_BUFFER};
        u.Buffer = {prefix/4, 256, D3D11_BUFFER_UAV_FLAG_RAW};
        check("fetch_output", d->CreateUnorderedAccessView(tables, &u, &uav) == S_OK && uav);
    }
    if (check("fetch_ready", vs && cs && cb && uav && src[0] && src[1] && src[2] && limited)) {
        D3D11_SHADER_RESOURCE_VIEW_DESC desc = {};
        limited->GetDesc(&desc);
        check("fetch_desc", desc.Format == format && desc.ViewDimension == D3D11_SRV_DIMENSION_BUFFER &&
              desc.Buffer.FirstElement == first+32 && desc.Buffer.NumElements == 13);
        c->VSSetShader(vs, nullptr, 0);
        c->CSSetShader(cs, nullptr, 0);
        c->CSSetConstantBuffers(0, 1, &cb);
        c->VSSetShaderResources(slot, 3, src);
        check("fetch_bound", bound(c, src[0], src[1], src[2]));
        corners->Release();
        corners = nullptr;
        tables->Release();
        tables = nullptr;
        static const float black[] = {0,0,0,1};
        auto draw = [&](UINT colors) {
            c->ClearRenderTargetView(view, black);
            c->DrawIndexedInstanced(6, 32, 1, -3, 5);
            return pixels(c, dst, back, params[0], colors);
        };
        ID3D11GeometryShader *gs=nullptr;
        bool geometry=check("gt_fetch",d->CreateGeometryShader(gtGeometryBuffer40_code,
                            sizeof(gtGeometryBuffer40_code),nullptr,&gs)==S_OK && gs);
        auto gsBound=[&](ID3D11ShaderResourceView *expected) {
            ID3D11ShaderResourceView *got=nullptr;
            c->GSGetShaderResources(slot+2,1,&got);
            bool matches=got==expected;
            if (got) got->Release();
            return matches;
        };
        if (geometry) {
            c->GSSetShaderResources(slot+2,1,src+2);
            check("gt_fetch_bound",gsBound(src[2]));
        }
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        if (geometry) {
            check("gt_fetch_evict",gsBound(nullptr));
            c->GSSetShaderResources(slot+2,1,src+2);
            check("gt_fetch_conflict",gsBound(nullptr));
            ID3D11ShaderResourceView *empty=nullptr;
            c->GSSetShaderResources(slot+2,1,&empty);
        }
        if (gs) gs->Release();
        check("fetch_evict", bound(c, src[0], nullptr, nullptr));
        c->VSSetShaderResources(slot+1, 2, src+1);
        check("fetch_conflict", bound(c, src[0], nullptr, nullptr));
        c->Dispatch(4, 1, 1);
        c->CSSetUnorderedAccessViews(0, 1, &off, nullptr);
        c->VSSetShaderResources(slot+1, 2, src+1);
        check("fetch_pixels", draw(32));
        c->VSSetShaderResources(slot+2, 1, &limited);
        check("fetch_partial", bound(c, src[0], src[1], limited));
        check("fetch_oob", draw(13));
        c->VSSetShaderResources(slot+2, 1, &none);
        check("fetch_null", draw(0));
        params[0] = 7;
        c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        c->Dispatch(4, 1, 1);
        c->CSSetUnorderedAccessViews(0, 1, &off, nullptr);
        c->VSSetShaderResources(slot+1, 2, src+1);
        for (auto *v : src) v->Release();
        check("fetch_pinned", bound(c, src[0], src[1], src[2]));
        for (auto &v : src) v = nullptr;
        check("fetch_updated", draw(32));
        if (check("fetch_present", present_frame(chain))) Sleep(1500);
        c->ClearState();
        check("fetch_clear", bound(c, nullptr, nullptr, nullptr));
    }
    for (auto *v : src) if (v) v->Release();
    if (limited) limited->Release();
    if (uav) uav->Release();
    if (tables) tables->Release();
    if (corners) corners->Release();
    if (cb) cb->Release();
    if (vs) vs->Release();
    if (cs) cs->Release();
}
}
