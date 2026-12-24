// Exercise the two CPU descriptor layouts, per-output state, shared depth
// and command list lifetime with the same SDK bytecode on both systems.
#include "draw_outputs_vs.h"
#include "draw_outputs_ps.h"
#include "draw_last_ps.h"
#include "draw_colors_ps.h"
#include "draw_product_ps.h"

static int output_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, HANDLE event) {
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto bgra = DXGI_FORMAT_B8G8R8A8_UNORM;
    constexpr UINT count = D3D12_SIMULTANEOUS_RENDER_TARGET_COUNT;
    static_assert(count == 8);
    ID3D12RootSignature *root = nullptr;
    TEST(outputs_root, dev->CreateRootSignature(0, draw_root, sizeof(draw_root), IID_PPV_ARGS(&root)) == S_OK);
    GraphicsDesc p = {};
    p.pRootSignature = root;
    p.VS = {draw_outputs_vs, sizeof(draw_outputs_vs)};
    p.PS = {draw_outputs_ps, sizeof(draw_outputs_ps)};
    p.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
    p.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
    p.RasterizerState.DepthClipEnable = TRUE;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.SampleDesc.Count = 1;
    p.NumRenderTargets = count;
    constexpr auto r8 = DXGI_FORMAT_R8_UNORM;
    constexpr auto rg = DXGI_FORMAT_R8G8_UNORM;
    constexpr auto a8 = DXGI_FORMAT_A8_UNORM;
    const DXGI_FORMAT formats[count] = {rgba, rg, bgra, r8, a8, bgra, rg, rgba};
    for (UINT i = 0; i < count; ++i) p.RTVFormats[i] = formats[i];
    auto blend = p.BlendState.RenderTarget;
    blend[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    ID3D12PipelineState *all = nullptr, *reverse = nullptr, *last = nullptr, *pair = nullptr, *product = nullptr;
    TEST(outputs_eight, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&all)) == S_OK);
    p.PS = {draw_last_ps, sizeof(draw_last_ps)};
    TEST(outputs_last, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&last)) == S_OK);
    p.PS = {draw_outputs_ps, sizeof(draw_outputs_ps)};
    p.BlendState.IndependentBlendEnable = TRUE;
    for (UINT i = 0; i < count; ++i) blend[i].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    blend[0].RenderTargetWriteMask = 0;
    blend[1].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_GREEN | D3D12_COLOR_WRITE_ENABLE_BLUE;
    blend[1].BlendEnable = TRUE;
    blend[1].SrcBlend = blend[1].DestBlend = D3D12_BLEND_ONE;
    blend[1].SrcBlendAlpha = blend[1].DestBlendAlpha = D3D12_BLEND_ONE;
    blend[1].BlendOp = blend[1].BlendOpAlpha = D3D12_BLEND_OP_ADD;
    blend[2].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_RED;
    TEST(outputs_independent, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&reverse)) == S_OK);
    p.BlendState.IndependentBlendEnable = FALSE;
    blend[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    p.NumRenderTargets = 2;
    for (UINT i = 2; i < count; ++i) p.RTVFormats[i] = DXGI_FORMAT_UNKNOWN;
    p.RTVFormats[0] = formats[4];
    p.RTVFormats[1] = formats[5];
    p.PS = {draw_product_ps, sizeof(draw_product_ps)};
    TEST(outputs_product, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&product)) == S_OK);
    p.RTVFormats[0] = formats[0];
    p.RTVFormats[1] = formats[1];
    p.PS = {draw_colors_ps, sizeof(draw_colors_ps)};
    p.DSVFormat = DXGI_FORMAT_D32_FLOAT;
    p.DepthStencilState.DepthEnable = TRUE;
    p.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    p.DepthStencilState.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
    TEST(outputs_pair, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&pair)) == S_OK);

    D3D12_DESCRIPTOR_HEAP_DESC hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, count};
    ID3D12DescriptorHeap *colors = nullptr, *depth = nullptr;
    TEST(outputs_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&colors)) == S_OK);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1};
    TEST(outputs_dsv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&depth)) == S_OK);
    auto h = colors->GetCPUDescriptorHandleForHeapStart();
    auto step = dev->GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
    auto z = depth->GetCPUDescriptorHandleForHeapStart();
    D3D12_CPU_DESCRIPTOR_HANDLE slots[count], reversed[count];
    ID3D12Resource *targets[count], *plane = nullptr, *read = nullptr;
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 8, 8, 1, 1, rgba,
        {1,0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
    bool ok = true;
    for (UINT i = 0; i < count; ++i) {
        slots[i] = reversed[count - 1 - i] = {h.ptr + step * i};
        tex.Format = formats[i];
        ok &= dev->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&targets[i])) == S_OK;
        if (ok) dev->CreateRenderTargetView(targets[i], nullptr, slots[i]);
    }
    // Only reverse slots with matching formats.
    reversed[3] = slots[3];
    reversed[4] = slots[4];
    TEST(outputs_images, ok);
    tex.Format = p.DSVFormat;
    tex.Flags = D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
    TEST(outputs_depth, dev->CreateCommittedResource(&heap, heaps, &tex, D3D12_RESOURCE_STATE_DEPTH_WRITE,
         nullptr, IID_PPV_ARGS(&plane)) == S_OK);
    dev->CreateDepthStencilView(plane, nullptr, z);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 2048 * count, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    TEST(outputs_read, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK);
    ID3D12CommandAllocator *a = nullptr, *b = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    TEST(outputs_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&a)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&b)) == S_OK &&
         dev->CreateCommandList(0, direct, a, all, IID_PPV_ARGS(&list)) == S_OK);
    const float clear[] = {1, 16.f / 255, 0, 1};
    for (auto slot : slots) list->ClearRenderTargetView(slot, clear, 0, nullptr);
    list->ClearDepthStencilView(z, D3D12_CLEAR_FLAG_DEPTH, 1, 0, 0, nullptr);
    list->SetGraphicsRootSignature(root);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    D3D12_VIEWPORT viewport = {0, 0, 8, 8, 0, 1};
    list->RSSetViewports(1, &viewport);
    auto draw = [&](LONG y, ID3D12PipelineState *pipeline) {
        D3D12_RECT rect = {1, y, 7, y + 1};
        list->RSSetScissorRects(1, &rect);
        list->SetPipelineState(pipeline);
        list->DrawInstanced(4, 1, 0, 0);
    };
    list->OMSetRenderTargets(count, &h, TRUE, nullptr);
    draw(0, all);
    list->OMSetRenderTargets(count, reversed, FALSE, nullptr);
    draw(1, reverse);
    // Both colors must pass the first strict comparison. Neither may pass
    // the second one at the same depth, even after changing the constants.
    const float first[] = {0, 1, 0, 1, 0, 0, 1, 1};
    const float second[] = {1, 0, 1, 0, 0, 1, 1, 1};
    list->OMSetRenderTargets(2, &h, TRUE, &z);
    list->SetGraphicsRoot32BitConstants(0, 8, first, 0);
    draw(3, pair);
    list->SetGraphicsRoot32BitConstants(0, 8, second, 0);
    draw(3, pair);
    list->OMSetRenderTargets(2, &slots[4], TRUE, nullptr);
    draw(4, product);
    D3D12_RENDER_TARGET_VIEW_DESC view = {};
    view.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE2D;
    for (UINT i = 0; i < 7; ++i) {
        view.Format = formats[i];
        dev->CreateRenderTargetView(nullptr, &view, slots[i]);
    }
    list->OMSetRenderTargets(count, &h, TRUE, nullptr);
    dev->CreateRenderTargetView(targets[0], nullptr, slots[7]);
    draw(2, last);
    draw(5, all); // writes to the seven null descriptors must be discarded
    list->OMSetRenderTargets(0, nullptr, FALSE, nullptr);
    TEST(outputs_recycle, colors->Release() == 0 && depth->Release() == 0);
    for (UINT i = 0; i < count; ++i) {
        D3D12_RESOURCE_BARRIER barrier = {};
        barrier.Transition = {targets[i], 0, render, src};
        list->ResourceBarrier(1, &barrier);
        D3D12_TEXTURE_COPY_LOCATION from = {targets[i], D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION to = {read, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint = {2048 * i, {formats[i], 8, 8, 1, 256}};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    }
    TEST(outputs_close, list->Close() == S_OK);
    ID3D12Fence *gate = nullptr, *done = nullptr;
    TEST(outputs_gate, dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK &&
         dev->CreateFence(0, fences, IID_PPV_ARGS(&done)) == S_OK && queue->Wait(gate, 1) == S_OK);
    ID3D12CommandList *lists[] = {list};
    queue->ExecuteCommandLists(1, lists);
    TEST(outputs_reset, list->Reset(b, nullptr) == S_OK && list->Close() == S_OK);
    TEST(outputs_done, gate->Signal(1) == S_OK && wait_for(queue, done, 1, event) &&
         dev->GetDeviceRemovedReason() == S_OK);
    UINT *data = nullptr;
    TEST(outputs_map, read->Map(0, nullptr, (void **)&data) == S_OK && data);
    auto color = [](UINT i) { return 0x80402010u + i * 0x01030201u; };
    bool rows[6] = {true, true, true, true, true, true};
    for (UINT i = 0; i < count; ++i)
        for (UINT y = 0; y < 8; ++y)
            for (UINT x = 0; x < 8; ++x) {
                UINT expected = 0xff0010ff;
                if (x >= 1 && x < 7) {
                    if (y == 0) expected = color(i);
                    if (y == 1 && i != 7) {
                        if (i == 6) expected = 0xff4332ff; // add green to the clear, leave red alone
                        else if (i == 5) expected = 0xff001012;
                        else expected = color(i == 3 || i == 4 ? i : 7 - i);
                    }
                    if (y == 2 && i == 7) expected = 0x04030201;
                    if (y == 3 && i < 2) expected = i ? 0xffff0000 : 0xff00ff00;
                    if (y == 4 && (i == 4 || i == 5)) expected = i == 4 ? 0x00ff00ff : 0x00ff0000;
                    if (y == 5 && i == 7) expected = color(7);
                }
                if (formats[i] == bgra)
                    expected = (expected & 0xff00ff00) | ((expected >> 16) & 255) | ((expected & 255) << 16);
                auto row = data + i * 512 + y * 64;
                auto bytes = reinterpret_cast<const BYTE *>(row);
                bool match;
                if (formats[i] == r8) match = bytes[x] == BYTE(expected);
                else if (formats[i] == a8) match = bytes[x] == BYTE(expected >> 24);
                else if (formats[i] == rg)
                    match = bytes[2*x] == BYTE(expected) && bytes[2*x + 1] == BYTE(expected >> 8);
                else match = row[x] == expected;
                if (y < 6) rows[y] &= match;
                else ok &= match;
            }
    D3D12_RANGE empty = {};
    read->Unmap(0, &empty);
    TEST(outputs_range, rows[0]);
    TEST(outputs_reverse, rows[1]);
    TEST(outputs_sparse, rows[2]);
    TEST(outputs_shared, rows[3]);
    TEST(outputs_fallback, rows[4]);
    TEST(outputs_null_writes, rows[5]);
    TEST(outputs_border, ok);
    TEST(outputs_drop, list->Release() == 0 && a->Release() == 0 && b->Release() == 0 &&
         gate->Release() == 0 && done->Release() == 0 && all->Release() == 0 && reverse->Release() == 0 &&
         last->Release() == 0 && pair->Release() == 0 && product->Release() == 0 && root->Release() == 0);
    for (auto image : targets) ok &= image->Release() == 0;
    TEST(outputs_release, ok && plane->Release() == 0 && read->Release() == 0);
    return 0;
}
