struct TransformParams {
    float scale[4], bias[4];
    UINT pitch, padding[3];
};
static_assert(sizeof(TransformParams) == 48 && offsetof(TransformParams, pitch) == 32);

static bool float_readback(ID3D11DeviceContext *c, ID3D11Buffer *read, ID3D11Buffer *dst,
                           const Record *expected, UINT count) {
    c->CopyResource(read, dst);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool exact = true;
    for (UINT i = 0; i < count; ++i)
        for (UINT k = 0; k < 4; ++k)
            if (((Record *)m.pData)[i].v[k] != expected[i].v[k]) exact = false;
    c->Unmap(read, 0);
    return exact;
}

// Independent fixed-point reference. All intermediates have at most
// eighteen fractional bits and fit in a signed word for this dataset.
static Record transform_point(const Record &input, UINT x, UINT y, const TransformParams &p) {
    constexpr int unit = 1 << 18;
    int cell[] = {int(x/4), int(y/4), int(x%4), int(y%4)};
    int values[4], scale[4], bias[4];
    for (UINT k = 0; k < 4; ++k) {
        scale[k] = int(p.scale[k]*4);
        bias[k] = int(p.bias[k]*unit);
        values[k] = int(input.v[k])*scale[k]*(unit/4) + cell[k]*unit;
    }
    for (UINT j = 0; j < 8; ++j) {
        int old[4] = {values[0],values[1],values[2],values[3]};
        for (UINT k = 0; k < 4; ++k)
            values[k] = (old[(k+1)%4]+bias[k])/2 + old[k]*scale[k]/4;
    }
    Record out;
    for (UINT k = 0; k < 2; ++k) {
        float value = float(values[k])/unit;
        out.v[k] = __builtin_bit_cast(UINT, value);
    }
    out.v[2] = UINT(values[2]/unit);
    out.v[3] = values[3] < 0 ? 0u : UINT(values[3]/unit);
    return out;
}

static void float_test(ID3D11Device *d, ID3D11DeviceContext *c) {
    static const Record edges[] = {
        {0x7fc00001,0x7fc00001,0,0},
        {0x7f800000,0x7f800000,0xffffffff,0xffffffff},
        {0xff800000,0xff800000,0x80000000,0x80000000},
        {0xc0700000,0xc0700000,0x7fffffff,0x7fffffff},
        {0x40700000,0x40700000,0x01000001,0x01000001},
        {0x4f000000,0x4f000000,0x01000003,0x01000003},
        {0xcf000000,0x4f800000,0xfeffffff,0x80000001},
        {0x80000001,1,7,9},
    };
    static const Record cast_results[] = {
        {0,0,0,0},
        {0x7fffffff,0xffffffff,0xbf800000,0x4f800000},
        {0x80000000,0,0xcf000000,0x4f000000},
        {UINT(-3),0,0x4f000000,0x4f000000},
        {3,3,0x4b800000,0x4b800000},
        {0x7fffffff,0x80000000,0x4b800002,0x4b800002},
        {0x80000000,0xffffffff,0xcb800000,0x4f000000},
        {0,0,0x40e00000,0x41100000},
    };
    constexpr UINT n = 120;
    static Record data[n], expected[n];
    for (UINT i = 0; i < n; ++i) {
        data[i] = {i%13-6, i%17-8, i%7, i%11};
        for (UINT k = 0; k < 4; ++k) expected[i].v[k] = 0xabcdef01;
    }
    static const TransformParams params[] = {
        {{.5f,-.5f,.25f,.5f}, {1.5f,-2.25f,-3.5f,4.25f}, 15},
        {{-.25f,.5f,-.5f,.25f}, {-2.25f,1.5f,4.25f,-3.5f}, 15},
    };
    ID3D11ComputeShader *shader = nullptr, *casts = nullptr;
    check("float_validate", d->CreateComputeShader(transform_code, sizeof(transform_code), nullptr, nullptr) == S_FALSE);
    check("float_create", d->CreateComputeShader(transform_code, sizeof(transform_code), nullptr, &shader) == S_OK && shader);
    check("convert_create", d->CreateComputeShader(convert_code, sizeof(convert_code), nullptr, &casts) == S_OK && casts);
    ID3D11Buffer *src = nullptr, *dst = nullptr, *read = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr;
    D3D11_BUFFER_DESC b = {sizeof(data), D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0,
                           D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, sizeof(Record)};
    D3D11_SUBRESOURCE_DATA init = {data};
    if (d->CreateBuffer(&b, &init, &src) == S_OK && src)
        d->CreateShaderResourceView(src, nullptr, &srv);
    b.BindFlags = D3D11_BIND_UNORDERED_ACCESS;
    init.pSysMem = expected;
    if (d->CreateBuffer(&b, &init, &dst) == S_OK && dst)
        d->CreateUnorderedAccessView(dst, nullptr, &uav);
    b = {sizeof(data), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    d->CreateBuffer(&b, nullptr, &read);
    auto cb = make_buffer(d, params, sizeof(params[0]), D3D11_BIND_CONSTANT_BUFFER);
    if (check("float_resources", cb && srv && uav && read && shader && casts)) {
        c->CSSetShader(shader, nullptr, 0);
        c->CSSetShaderResources(0, 1, &srv);
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        c->CSSetConstantBuffers(0, 1, &cb);
        shader->Release();
        shader = nullptr;
        for (UINT pass = 0; pass < 2; ++pass) {
            const auto &p = params[pass];
            const UINT nx = 3-pass;
            c->UpdateSubresource(cb, 0, nullptr, &p, 0, 0);
            c->Dispatch(nx, 2, 1);
            for (UINT y = 0; y < 8; ++y)
                for (UINT x = 0; x < nx*4; ++x) {
                    const UINT i = y*p.pitch+x;
                    expected[i] = transform_point(data[i], x, y, p);
                }
            check(pass ? "float_partial" : "float_groups", float_readback(c, read, dst, expected, n));
        }
        c->CSSetShader(casts, nullptr, 0);
        D3D11_BOX range = {0,0,0,sizeof(edges),1,1};
        c->UpdateSubresource(src, 0, &range, edges, 0, 0);
        c->Dispatch(1,1,1);
        for (UINT i = 0; i < 8; ++i) expected[i] = cast_results[i];
        check("convert_limits", float_readback(c, read, dst, expected, n));
        c->ClearState();
        ID3D11ComputeShader *old = casts;
        c->CSGetShader(&old, nullptr, nullptr);
        check("float_clear", !old);
        if (old) old->Release();
    }
    if (cb) cb->Release();
    if (read) read->Release();
    if (srv) srv->Release();
    if (uav) uav->Release();
    if (src) src->Release();
    if (dst) dst->Release();
    if (shader) shader->Release();
    if (casts) casts->Release();
}
