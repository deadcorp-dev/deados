#include "d3d12_stencil.h"

// Depth and output merger. Compare every covered and
// untouched sample in both planes before flipping the back buffer.
static_assert(sizeof(D3D12_DEPTH_STENCIL_VIEW_DESC) == 24 &&
              offsetof(D3D12_DEPTH_STENCIL_VIEW_DESC, Texture2D) == 12);
static_assert(sizeof(D3D12_CLEAR_VALUE) == 20 && offsetof(D3D12_CLEAR_VALUE, DepthStencil) == 4);
static_assert(sizeof(D3D12_DEPTH_STENCIL_DESC) == 52 && sizeof(D3D12_RENDER_TARGET_BLEND_DESC) == 40);

static int depth_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, IDXGISwapChain3 *chain,
                       ID3D12Resource *target, ID3D12Resource *color,
                       ID3D12Fence *done, HANDLE event) {
    constexpr auto bgra = DXGI_FORMAT_B8G8R8A8_UNORM;
    constexpr auto z32 = DXGI_FORMAT_D32_FLOAT;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto write = D3D12_RESOURCE_STATE_DEPTH_WRITE;
    constexpr auto read = D3D12_RESOURCE_STATE_DEPTH_READ;
    constexpr auto dsv = D3D12_DESCRIPTOR_HEAP_TYPE_DSV;
    D3D12_RESOURCE_DESC z = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 80, 64, 1, 1, z32,
        {1, 0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL};
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_CLEAR_VALUE clear = {z32};
    clear.DepthStencil.Depth = 1;
    ID3D12Resource *depth = nullptr, *result = nullptr, *upload = nullptr;
    TEST(depth_create, dev->CreateCommittedResource(&heap, heaps, &z, write, &clear,
         IID_PPV_ARGS(&depth)) == S_OK && depth && depth->GetDesc().Format == z32);
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT layout = {};
    UINT rows = 0;
    UINT64 pitch = 0, bytes = 0;
    dev->GetCopyableFootprints(&z, 0, 1, 0, &layout, &rows, &pitch, &bytes);
    TEST(depth_layout, rows == 64 && pitch == 320 && bytes == 63 * 512 + 320 &&
         layout.Footprint.RowPitch == 512 && layout.Footprint.Format == z32);
    auto offscreen = z;
    offscreen.Format = bgra;
    offscreen.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    ID3D12Resource *other = nullptr;
    TEST(depth_offscreen, dev->CreateCommittedResource(&heap, heaps, &offscreen, render, nullptr,
         IID_PPV_ARGS(&other)) == S_OK && other);
    auto buf = color->GetDesc();
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    TEST(depth_staging, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr,
         IID_PPV_ARGS(&result)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    buf.Width = 40;
    TEST(depth_vertices, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr,
         IID_PPV_ARGS(&upload)) == S_OK);
    float *xy = nullptr;
    D3D12_RANGE empty = {};
    TEST(depth_map, upload->Map(0, &empty, (void **)&xy) == S_OK && xy);
    xy[0] = xy[4] = xy[5] = xy[7] = -1;
    xy[1] = xy[2] = xy[3] = xy[6] = 1;
    reinterpret_cast<UINT *>(xy)[8] = 0xffffffff;
    reinterpret_cast<UINT *>(xy)[9] = 0x80ffffff;
    upload->Unmap(0, nullptr);

    ID3D12DescriptorHeap *targets = nullptr, *views = nullptr;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    TEST(depth_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&targets)) == S_OK);
    auto rt = targets->GetCPUDescriptorHandleForHeapStart();
    dev->CreateRenderTargetView(target, nullptr, rt);
    hd = {dsv, 3};
    TEST(depth_heap, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)) == S_OK &&
         views && views->GetDesc().Type == dsv && dev->GetDescriptorHandleIncrementSize(dsv));
    auto first = views->GetCPUDescriptorHandleForHeapStart(), writable = first, frozen = first;
    writable.ptr += dev->GetDescriptorHandleIncrementSize(dsv);
    frozen.ptr += 2 * dev->GetDescriptorHandleIncrementSize(dsv);
    auto initial = refs(depth);
    dev->CreateDepthStencilView(depth, nullptr, first);
    dev->CopyDescriptorsSimple(1, writable, first, dsv);
    D3D12_DEPTH_STENCIL_VIEW_DESC view = {z32, D3D12_DSV_DIMENSION_TEXTURE2D,
                                         D3D12_DSV_FLAG_READ_ONLY_DEPTH};
    dev->CreateDepthStencilView(depth, &view, frozen);
    TEST(depth_weak, refs(depth) == initial);
    ID3D12RootSignature *root = nullptr;
    TEST(depth_root, dev->CreateRootSignature(0, draw_root, sizeof(draw_root), IID_PPV_ARGS(&root)) == S_OK);
    D3D12_INPUT_ELEMENT_DESC attrs[] = {
        {"POSITION", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0},
        {"COLOR", 0, DXGI_FORMAT_R8G8B8A8_UNORM, 1, 0, D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA, 1},
    };
    GraphicsDesc p = {};
    p.pRootSignature = root;
    p.VS = {draw_vs, sizeof(draw_vs)};
    p.PS = {draw_ps, sizeof(draw_ps)};
    p.InputLayout = {attrs, 2};
    p.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
    p.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
    p.RasterizerState.DepthClipEnable = TRUE;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.NumRenderTargets = 1;
    p.RTVFormats[0] = bgra;
    p.DSVFormat = z32;
    p.SampleDesc.Count = 1;
    auto &zs = p.DepthStencilState;
    zs.DepthEnable = TRUE;
    zs.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    zs.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
    auto &b = p.BlendState.RenderTarget[0];
    b.RenderTargetWriteMask = 15;
    ID3D12PipelineState *solid = nullptr, *alpha = nullptr, *masked = nullptr, *mixed = nullptr;
    TEST(depth_solid, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&solid)) == S_OK);
    zs.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
    b.BlendEnable = TRUE;
    b.SrcBlend = D3D12_BLEND_SRC_ALPHA;
    b.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
    b.BlendOp = b.BlendOpAlpha = D3D12_BLEND_OP_ADD;
    b.SrcBlendAlpha = D3D12_BLEND_ZERO;
    b.DestBlendAlpha = D3D12_BLEND_ONE;
    b.RenderTargetWriteMask = 7;
    TEST(depth_alpha, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&alpha)) == S_OK);
    zs.DepthFunc = D3D12_COMPARISON_FUNC_GREATER;
    b.BlendEnable = FALSE;
    b.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_BLUE;
    TEST(depth_mask, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&masked)) == S_OK);
    zs.DepthFunc = D3D12_COMPARISON_FUNC_GREATER_EQUAL;
    zs.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    b.BlendEnable = TRUE;
    b.RenderTargetWriteMask = 15;
    b.SrcBlend = D3D12_BLEND_BLEND_FACTOR;
    b.DestBlend = D3D12_BLEND_ONE;
    b.BlendOp = D3D12_BLEND_OP_SUBTRACT;
    b.SrcBlendAlpha = b.DestBlendAlpha = D3D12_BLEND_ONE;
    b.BlendOpAlpha = D3D12_BLEND_OP_MIN;
    p.PS = {draw_square, sizeof(draw_square)};
    TEST(depth_mixed, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&mixed)) == S_OK);
    ID3D12CommandAllocator *pool = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    TEST(depth_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&pool)) == S_OK &&
         dev->CreateCommandList(0, direct, pool, nullptr, IID_PPV_ARGS(&list)) == S_OK);
    auto transition = [&](ID3D12Resource *r, D3D12_RESOURCE_STATES before,
                          D3D12_RESOURCE_STATES after, UINT subresource = 0) {
        D3D12_RESOURCE_BARRIER barrier = {};
        barrier.Transition = {r, subresource, before, after};
        list->ResourceBarrier(1, &barrier);
    };
    auto setup = [&](float a) {
        transition(target, common, render);
        float blue[] = {0, 0, 1, a};
        list->ClearRenderTargetView(rt, blue, 0, nullptr);
        list->SetGraphicsRootSignature(root);
        list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        auto addr = upload->GetGPUVirtualAddress();
        D3D12_VERTEX_BUFFER_VIEW streams[] = {{addr, 32, 8}, {addr + 32, 8, 4}};
        list->IASetVertexBuffers(0, 2, streams);
    };
    auto begin = [&](float a, float z) {
        setup(a);
        list->ClearDepthStencilView(writable, D3D12_CLEAR_FLAG_DEPTH, z, 0, 0, nullptr);
        list->OMSetRenderTargets(1, &rt, TRUE, &writable);
    };
    auto draw = [&](ID3D12PipelineState *pipeline, D3D12_RECT rect, float z,
                    float r, float g, float b, float a) {
        D3D12_VIEWPORT vp = {0, 0, 80, 64, z - .125f, z + .125f};
        list->RSSetViewports(1, &vp);
        list->RSSetScissorRects(1, &rect);
        list->SetPipelineState(pipeline);
        float values[] = {1, 1, 0, 0, r, g, b, a};
        list->SetGraphicsRoot32BitConstants(0, 8, values, 0);
        list->DrawInstanced(4, 1, 0, pipeline == alpha ? 1 : 0);
    };
    auto finish = [&](D3D12_RESOURCE_STATES state, UINT64 value, ID3D12Resource *plane,
                      D3D12_PLACED_SUBRESOURCE_FOOTPRINT footprint) {
        transition(target, render, src);
        transition(plane, state, src);
        D3D12_TEXTURE_COPY_LOCATION from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION to = {color, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint.Footprint = {bgra, 80, 64, 1, 512};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        from.pResource = plane;
        to.pResource = result;
        to.PlacedFootprint = footprint;
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        transition(plane, src, write);
        transition(target, src, common);
        if (list->Close() != S_OK) return false;
        ID3D12CommandList *lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        return wait_for(queue, done, value, event) && dev->GetDeviceRemovedReason() == S_OK;
    };
    auto check = [&](bool depth_plane, bool final) {
        auto buffer = depth_plane ? result : color;
        UINT *data = nullptr;
        if (buffer->Map(0, nullptr, (void **)&data) != S_OK || !data) return false;
        bool good = true;
        for (int y = 0; y < 64; ++y)
            for (int x = 0; x < 80; ++x) {
                bool hole = x >= 16 && x < 32 && y >= 16 && y < 48;
                UINT c = x < 40 ? 0x4080ff00 : 0x40ff0000;
                if (x >= 32 && x < 48) c &= 0xff00ffff;
                if (x >= 72) c = 0x40ffff00;
                float z = .5f;
                if (final) {
                    c = hole ? 0xff0000ff : x < 48 ? 0xffff0000 : 0xff807f00;
                    if (y >= 48) c |= 255;
                    z = hole ? .5f : x < 48 ? .25f : .75f;
                }
                int i = 128 * y + x;
                if (depth_plane ? reinterpret_cast<float *>(data)[i] != z : data[i] != c) good = false;
            }
        buffer->Unmap(0, &empty);
        return good;
    };
    // A nonlinear shader needs both planes from the preceding device draw.
    begin(1, .875f);
    draw(solid, {0, 0, 80, 64}, .5f, 0, 0, 1, 1);
    // Share depth across two render targets. Moving back must preserve
    // both .25 on the left and the original .5 on the right. Only the
    // [32,48) strip turns red before the subtractive blend.
    dev->CreateRenderTargetView(other, nullptr, rt);
    float green[] = {0, 1, 0, 1};
    list->ClearRenderTargetView(rt, green, 0, nullptr);
    list->OMSetRenderTargets(1, &rt, TRUE, &writable);
    draw(solid, {0, 0, 32, 64}, .25f, 0, 0, 1, 1);
    dev->CreateRenderTargetView(target, nullptr, rt);
    list->OMSetRenderTargets(1, &rt, TRUE, &writable);
    draw(solid, {16, 0, 48, 64}, .375f, 1, 0, 0, 1);
    float factor[] = {128.f / 255, 1, 0, 1};
    list->OMSetBlendFactor(factor);
    draw(mixed, {0, 0, 40, 64}, .5f, 1, 1, 1, .25f);
    factor[0] = 1;
    factor[1] = 0;
    list->OMSetBlendFactor(factor);
    draw(mixed, {40, 0, 72, 64}, .5f, 1, 1, 1, .25f);
    float white[] = {1, 1, 1, 1};
    list->OMSetBlendFactor(white);
    draw(mixed, {72, 0, 80, 64}, .5f, 1, 1, 1, .25f);
    TEST(depth_factor_done, finish(write, 51, depth, layout));
    TEST(depth_factor_color, check(false, false));
    TEST(depth_factor_z, check(true, false));
    TEST(depth_reset, pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK);
    TEST(depth_retire, other->Release() == 0);

    // Switch the same color surface between D32 and D16. Two distinct
    // input depths round to 16384, so the second LESS must fail.
    constexpr auto z16 = DXGI_FORMAT_D16_UNORM;
    z.Format = clear.Format = p.DSVFormat = z16;
    ID3D12Resource *narrow = nullptr;
    heap.Type = D3D12_HEAP_TYPE_DEFAULT;
    TEST(d16_create, dev->CreateCommittedResource(&heap, heaps, &z, write, &clear,
         IID_PPV_ARGS(&narrow)) == S_OK && narrow && narrow->GetDesc().Format == z16);
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT packed = {};
    dev->GetCopyableFootprints(&z, 0, 1, 0, &packed, &rows, &pitch, &bytes);
    TEST(d16_layout, rows == 64 && pitch == 160 && bytes == 63 * 256 + 160 &&
         packed.Footprint.RowPitch == 256 && packed.Footprint.Format == z16);
    D3D12_DEPTH_STENCIL_VIEW_DESC nv = {z16, D3D12_DSV_DIMENSION_TEXTURE2D};
    dev->CreateDepthStencilView(narrow, &nv, first);
    p.PS = {draw_ps, sizeof(draw_ps)};
    b.BlendEnable = FALSE;
    zs.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
    ID3D12PipelineState *solid16 = nullptr;
    TEST(d16_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&solid16)) == S_OK);
    begin(1, 1);
    draw(solid, {0, 0, 8, 64}, .75f, 1, 1, 1, 1);
    list->ClearDepthStencilView(first, D3D12_CLEAR_FLAG_DEPTH, .75f, 0, 0, nullptr);
    list->OMSetRenderTargets(1, &rt, TRUE, &first);
    draw(solid16, {8, 0, 64, 64}, .25f + 1.f / 262144, 1, 0, 0, 1);
    draw(solid16, {8, 0, 72, 64}, .25f, 0, 1, 0, 1);
    D3D12_RECT patch = {11, 3, 21, 51};
    list->ClearDepthStencilView(first, D3D12_CLEAR_FLAG_DEPTH, .5f, 0, 1, &patch);
    list->OMSetRenderTargets(1, &rt, TRUE, &writable);
    draw(solid, {0, 0, 8, 64}, .875f, 0, 0, 0, 1);
    TEST(d16_done, finish(write, 52, narrow, packed));
    UINT *colors = nullptr;
    UINT16 *codes = nullptr;
    TEST(d16_map, color->Map(0, nullptr, (void **)&colors) == S_OK && colors &&
         result->Map(0, nullptr, (void **)&codes) == S_OK && codes);
    bool goodColor = true, goodDepth = true;
    for (int y = 0; y < 64; ++y)
        for (int x = 0; x < 80; ++x) {
            UINT c = x < 8 ? 0xffffffff : x < 64 ? 0xffff0000 : x < 72 ? 0xff00ff00 : 0xff0000ff;
            bool inside = x >= 11 && x < 21 && y >= 3 && y < 51;
            goodColor &= colors[y * 128 + x] == c;
            goodDepth &= codes[y * 128 + x] == (inside ? 32768 : x < 8 || x >= 72 ? 49151 : 16384);
        }
    color->Unmap(0, &empty);
    result->Unmap(0, &empty);
    TEST(d16_colors, goodColor);
    TEST(d16_values, goodDepth);
    TEST(d16_reset, pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK);
    TEST(d16_retire, narrow->Release() == 0 && solid16->Release() == 0);
    if (stencil_probe(dev, queue, list, pool, target, color, done, event, p, rt, setup, draw, transition))
        return 1;
    begin(1, 1);
    D3D12_RECT full = {0, 0, 80, 64}, left = {0, 0, 48, 64}, hole = {16, 16, 32, 48};
    draw(solid, left, .25f, 1, 0, 0, 1);
    draw(solid, full, .75f, 0, 1, 0, 1);
    list->ClearDepthStencilView(writable, D3D12_CLEAR_FLAG_DEPTH, .875f, 0, 1, &hole);
    draw(solid, left, .5f, 0, 0, 1, 1);
    transition(depth, write, read);
    list->OMSetRenderTargets(1, &rt, FALSE, &frozen);
    draw(alpha, full, .625f, 1, 0, 0, 1);
    draw(masked, {0, 48, 80, 64}, .875f, 1, 1, 1, 1);
    // The recorded attachment must survive reuse of the CPU descriptor.
    dev->CreateDepthStencilView(depth, &view, writable);
    TEST(depth_done, finish(read, 55, depth, layout));
    TEST(depth_colors, check(false, true));
    TEST(depth_values, check(true, true));
    TEST(depth_present, chain->Present(0, 0) == S_OK && wait_for(queue, done, 56, event));
    TEST(depth_flip, chain->GetCurrentBackBufferIndex() == 1 && dev->GetDeviceRemovedReason() == S_OK);
    Sleep(1300);
    TEST(depth_cleanup, list->Release() == 0 && pool->Release() == 0 && upload->Release() == 0 &&
         depth->Release() == 0 && result->Release() == 0 && targets->Release() == 0 && views->Release() == 0);
    TEST(depth_programs, solid->Release() == 0 && alpha->Release() == 0 && masked->Release() == 0 &&
         mixed->Release() == 0 && root->Release() == 0);
    return 0;
}
