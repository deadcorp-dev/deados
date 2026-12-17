// Reuse the first corner of each generated bar as a tile's origin and color.
namespace instances {
constexpr UINT slot = D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT - 3;

static bool bindings(ID3D11DeviceContext *c, ID3D11Buffer *tile, ID3D11Buffer *mesh,
                     UINT prefix, bool reset = false) {
    ID3D11Buffer *buffers[3] = {};
    UINT stride[3] = {99,99,99}, offset[3] = {99,99,99};
    c->IAGetVertexBuffers(slot, 3, buffers, stride, offset);
    bool ok = buffers[0] == tile && buffers[1] == mesh && buffers[2] == mesh;
    ok &= stride[0] == (tile ? 16u : 0u) && offset[0] == 0;
    for (UINT i = 1; i < 3; ++i) {
        ok &= stride[i] == (reset ? 0u : 128u);
        ok &= offset[i] == (reset ? 0u : prefix + (i-1)*16);
    }
    for (auto *buffer : buffers) if (buffer) buffer->Release();
    return ok;
}

static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   UINT first, UINT count, UINT step) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    auto channel = [](UINT x) { return (255*x+4)/8; };
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xff000000;
            if (x >= 4 && (x-4)%7 < 5) {
                UINT i = (x-4)/7, top = 40 - 4*((i^5)+1);
                if (i >= first && i < first+count && y >= top && y < top+3) {
                    UINT color = first + (step ? (i-first)/step : 0);
                    expected |= channel(color)<<16 | channel(1+(color^5))<<8 | channel(8-color);
                }
            }
            if (row[x] != expected) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view,
                ID3D11Buffer *mesh, ID3D11UnorderedAccessView *uav, UINT prefix) {
    constexpr auto format = DXGI_FORMAT_R32G32B32A32_FLOAT;
    constexpr auto instance = D3D11_INPUT_PER_INSTANCE_DATA;
    constexpr auto append = D3D11_APPEND_ALIGNED_ELEMENT;
    D3D11_INPUT_ELEMENT_DESC attributes[] = {
        {"ORIGIN",0,format,slot+1,0,instance,1},
        {"POSITION",0,format,slot,append,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"COLOR",0,format,slot+1,append,instance,1},
    };
    ID3D11VertexShader *vs = nullptr;
    ID3D11InputLayout *packed = nullptr, *pairs = nullptr, *fixed = nullptr;
    auto layout = [&](ID3D11InputLayout **out) {
        return d->CreateInputLayout(attributes, 3, instanced_code, sizeof(instanced_code), out);
    };
    check("instances_vs", d->CreateVertexShader(instanced_code, sizeof(instanced_code), nullptr, &vs) == S_OK && vs);
    check("instances_packed", layout(&packed) == S_OK && packed);
    attributes[2].InstanceDataStepRate = 2;
    check("instances_mixed_rate", layout(nullptr) == E_INVALIDARG);
    attributes[2].InputSlot = slot+2;
    check("instances_pairs", layout(&pairs) == S_OK && pairs);
    attributes[2].InstanceDataStepRate = 0;
    check("instances_fixed", layout(&fixed) == S_OK && fixed);
    attributes[1].InstanceDataStepRate = 1;
    check("instances_vertex_rate", layout(nullptr) == E_INVALIDARG);

    constexpr float w = 5/64.f, h = 3/32.f;
    static const float corners[][4] = {{}, {}, {w}, {0,h}, {0,h}, {w}, {w,h}};
    static const WORD indices[] = {99, 2,3,4, 4,3,7};
    auto tile = make_buffer(d, corners, sizeof(corners), D3D11_BIND_VERTEX_BUFFER);
    auto ib = make_buffer(d, indices, sizeof(indices), D3D11_BIND_INDEX_BUFFER);
    if (check("instances_ready", tile && ib && vs && packed && pairs && fixed)) {
        ID3D11VertexShader *old_vs = nullptr;
        ID3D11InputLayout *old_layout = nullptr;
        c->VSGetShader(&old_vs, nullptr, nullptr);
        c->IAGetInputLayout(&old_layout);
        c->VSSetShader(vs, nullptr, 0);
        c->IASetIndexBuffer(ib, DXGI_FORMAT_R16_UINT, 0);
        ID3D11Buffer *buffers[] = {tile, mesh, mesh};
        const UINT strides[] = {16,128,128}, offsets[] = {0,prefix,prefix+16};
        c->IASetVertexBuffers(slot, 3, buffers, strides, offsets);
        check("instances_bind", bindings(c, tile, mesh, prefix));
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        check("instances_evict", bindings(c, tile, nullptr, prefix, true));
        c->IASetVertexBuffers(slot+1, 2, buffers+1, strides+1, offsets+1);
        check("instances_conflict", bindings(c, tile, nullptr, prefix));
        ID3D11UnorderedAccessView *off = nullptr;
        c->CSSetUnorderedAccessViews(0, 1, &off, nullptr);
        c->IASetVertexBuffers(slot+1, 2, buffers+1, strides+1, offsets+1);
        tile->Release();
        check("instances_pinned", bindings(c, tile, mesh, prefix));
        tile = nullptr;
        static const float black[] = {0,0,0,1};
        c->IASetInputLayout(pairs);
        c->ClearRenderTargetView(view, black);
        c->DrawInstanced(6, 0, 1, 0);
        c->DrawIndexedInstanced(6, 0, 1, -1, 0);
        check("instances_empty", pixels(c, dst, back, 0, 0, 1));
        c->DrawIndexedInstanced(6, 7, 1, -1, 1);
        check("instances_step_two", pixels(c, dst, back, 1, 7, 2));
        c->IASetInputLayout(fixed);
        c->ClearRenderTargetView(view, black);
        c->DrawInstanced(6, 5, 1, 2);
        check("instances_step_zero", pixels(c, dst, back, 2, 5, 0));
        c->IASetInputLayout(packed);
        c->ClearRenderTargetView(view, black);
        c->DrawIndexedInstanced(6, 8, 1, -1, 0);
        check("instances_step_one", pixels(c, dst, back, 0, 8, 1));
        if (check("instances_present", present_frame(chain))) Sleep(1500);
        c->IASetInputLayout(old_layout);
        c->VSSetShader(old_vs, nullptr, 0);
        if (old_layout) old_layout->Release();
        if (old_vs) old_vs->Release();
    }
    if (ib) ib->Release();
    if (tile) tile->Release();
    if (vs) vs->Release();
    if (packed) packed->Release();
    if (pairs) pairs->Release();
    if (fixed) fixed->Release();
}
}
