// Exercise byte addressing, group-local exchange and view boundaries
// with the same SDK executable on Windows and DeadOS.
static_assert(D3D11_SRV_DIMENSION_BUFFEREX == 11 && DXGI_FORMAT_R32_TYPELESS == 39);
static_assert(offsetof(D3D11_SHADER_RESOURCE_VIEW_DESC, BufferEx) == 8 &&
              offsetof(D3D11_BUFFEREX_SRV, Flags) == 8);

static void raw_test(ID3D11Device *d, ID3D11DeviceContext *c) {
    constexpr UINT words = 320, pitch = 28;
    constexpr UINT first = 4, count = 216, target = D3D11_CS_4_X_RAW_UAV_BYTE_ALIGNMENT / 4, capacity = 212;
    static UINT data[words], expected[words];
    for (UINT i = 0; i < words; ++i) {
        data[i] = (i * 0x9e3779b9u) ^ (i*i + 0x1234);
        expected[i] = 0xbada55;
    }
    ID3D11ComputeShader *cs = nullptr;
    check("exchange_validate", d->CreateComputeShader(exchange_code, sizeof(exchange_code), nullptr, nullptr) == S_FALSE);
    if (!check("exchange_create", d->CreateComputeShader(exchange_code, sizeof(exchange_code), nullptr, &cs) == S_OK && cs)) return;
    ID3D11Buffer *src = nullptr, *dst = nullptr, *read = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr;
    D3D11_BUFFER_DESC b = {sizeof(data), D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0,
                           D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS};
    D3D11_SUBRESOURCE_DATA init = {data};
    check("raw_source", d->CreateBuffer(&b, &init, &src) == S_OK && src);
    b.BindFlags = D3D11_BIND_UNORDERED_ACCESS;
    init.pSysMem = expected;
    check("raw_target", d->CreateBuffer(&b, &init, &dst) == S_OK && dst);
    b = {sizeof(data), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    check("raw_staging", d->CreateBuffer(&b, nullptr, &read) == S_OK && read);
    UINT params[] = {pitch, 3, 0, 0};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    if (src && dst && cb && read) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_R32_TYPELESS, D3D11_SRV_DIMENSION_BUFFEREX};
        s.BufferEx = {first, words, D3D11_BUFFEREX_SRV_FLAG_RAW};
        check("raw_srv_bounds", d->CreateShaderResourceView(src, &s, &srv) == E_INVALIDARG && !srv);
        s.BufferEx = {1, count, D3D11_BUFFEREX_SRV_FLAG_RAW};
        check("raw_srv_alignment", d->CreateShaderResourceView(src, &s, &srv) == E_INVALIDARG && !srv);
        s.BufferEx.FirstElement = first;
        check("raw_srv", d->CreateShaderResourceView(src, &s, &srv) == S_OK && srv);
        D3D11_UNORDERED_ACCESS_VIEW_DESC u = {DXGI_FORMAT_R32_TYPELESS, D3D11_UAV_DIMENSION_BUFFER};
        u.Buffer = {target, words, D3D11_BUFFER_UAV_FLAG_RAW};
        check("raw_uav_bounds", d->CreateUnorderedAccessView(dst, &u, &uav) == E_INVALIDARG && !uav);
        u.Buffer = {8, capacity, D3D11_BUFFER_UAV_FLAG_RAW};
        check("raw_uav_alignment", d->CreateUnorderedAccessView(dst, &u, &uav) == E_INVALIDARG && !uav);
        u.Buffer.FirstElement = target;
        check("raw_uav", d->CreateUnorderedAccessView(dst, &u, &uav) == S_OK && uav);
    }
    if (srv && uav) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s;
        D3D11_UNORDERED_ACCESS_VIEW_DESC u;
        srv->GetDesc(&s);
        uav->GetDesc(&u);
        check("raw_srv_desc", s.Format == DXGI_FORMAT_R32_TYPELESS && s.ViewDimension == D3D11_SRV_DIMENSION_BUFFEREX &&
              s.BufferEx.FirstElement == first && s.BufferEx.NumElements == count && s.BufferEx.Flags == D3D11_BUFFEREX_SRV_FLAG_RAW);
        check("raw_uav_desc", u.Format == DXGI_FORMAT_R32_TYPELESS && u.ViewDimension == D3D11_UAV_DIMENSION_BUFFER &&
              u.Buffer.FirstElement == target && u.Buffer.NumElements == capacity && u.Buffer.Flags == D3D11_BUFFER_UAV_FLAG_RAW);
        c->CSSetShader(cs, nullptr, 0);
        c->CSSetShaderResources(0, 1, &srv);
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        c->CSSetConstantBuffers(0, 1, &cb);
        for (UINT pass = 0; pass < 3; ++pass) {
            const UINT nx = pass == 0 ? 3 : 2, ny = 2 - pass;
            params[1] = 3 + pass * 14;
            c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
            c->Dispatch(nx, ny, 1);
            // Reference in image coordinates, including row padding and
            // the part of the last group outside the input and output views.
            for (UINT y = 0; y < ny*4; ++y) {
                for (UINT x = 0; x < nx*8; ++x) {
                    const UINT index = y*pitch + x;
                    if (index >= capacity) continue;
                    const UINT base = (y & ~3u)*pitch + (x & ~7u);
                    const UINT lane = (y%4)*8 + x%8;
                    auto neighbor = [&](UINT from) {
                        UINT other = (from + params[1]) % 32;
                        UINT addr = base + (other/8)*pitch + other%8;
                        return addr < count ? data[first + addr] : 0u;
                    };
                    const UINT opposite = base + (3-y%4)*pitch + (7-x%8);
                    expected[target + index] = (neighbor(31-lane) ^ opposite) + neighbor(lane);
                }
            }
            c->CopyResource(read, dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact = c->Map(read, 0, D3D11_MAP_READ, 0, &m) == S_OK;
            if (exact) {
                for (UINT i = 0; i < words; ++i)
                    if (((UINT *)m.pData)[i] != expected[i]) exact = false;
                c->Unmap(read, 0);
            }
            check(pass == 0 ? "exchange_2d" : pass == 1 ? "exchange_rebind" : "exchange_empty", exact);
        }
        ID3D11ComputeShader *raw = nullptr;
        if (check("raw_map_shader", d->CreateComputeShader(rawmap_code, sizeof(rawmap_code),
                  nullptr, &raw) == S_OK && raw)) {
            c->CSSetShader(raw, nullptr, 0);
            raw->Release();
            for (UINT pass = 0; pass < 3; ++pass) {
                const bool mix = pass == 2;
                if (mix) {
                    ID3D11ComputeShader *shader = nullptr;
                    if (!check("raw_mix_shader", d->CreateComputeShader(rawmix_code, sizeof(rawmix_code),
                               nullptr, &shader) == S_OK && shader)) break;
                    c->CSSetShader(shader, nullptr, 0);
                    shader->Release();
                }
                params[0] = pass ? 24 : 0;
                params[1] = pass ? 0x7fffffffu : 5;
                c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
                c->Dispatch(4, 1, 1);
                auto load = [&](UINT word) { return word < count ? data[first + word] : 0; };
                for (UINT i = 0; i < 64; ++i) {
                    const UINT j = 4*i + params[0]/4;
                    if (4*i+1 < capacity)
                        expected[target+4*i+1] = mix ? (load(j+3)^params[1]) + (load(j)>>5)
                                                    : (load(j+3)*params[1]+load(j)) ^ i;
                    if (4*i+2 < capacity)
                        expected[target+4*i+2] = mix ? (load(j+1)^params[1]) + (load(j+2)>>5)
                                                    : (load(j+1)*params[1]+load(j+2)) ^ i;
                }
                c->CopyResource(read, dst);
                D3D11_MAPPED_SUBRESOURCE m;
                bool exact = c->Map(read, 0, D3D11_MAP_READ, 0, &m) == S_OK;
                if (exact) {
                    for (UINT i = 0; i < words; ++i)
                        if (((UINT *)m.pData)[i] != expected[i]) exact = false;
                    c->Unmap(read, 0);
                }
                check(mix ? "raw_mix_words" : pass ? "raw_map_shift" : "raw_map", exact);
            }
        }
        c->ClearState();
    }
    if (cb) cb->Release();
    if (read) read->Release();
    if (srv) srv->Release();
    if (uav) uav->Release();
    if (src) src->Release();
    if (dst) dst->Release();
    cs->Release();
}
