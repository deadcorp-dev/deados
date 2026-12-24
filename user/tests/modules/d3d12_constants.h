// Root and descriptor-table constant buffers. The same b3 selects
// different bytes in the vertex and pixel stages of a single draw.
#include "draw_cb_root.h"
#include "draw_cb_tables.h"
#include "draw_cb_vs.h"
#include "draw_cb_tint.h"
#include "draw_cb_mask.h"
#include "draw_cb_tail.h"
#include "draw_cb_texture.h"

using Cbv = D3D12_CONSTANT_BUFFER_VIEW_DESC;
static_assert(sizeof(Cbv) == 16 && alignof(Cbv) == 8 && offsetof(Cbv, SizeInBytes) == 8);
static_assert(D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT == 256);

static int constant_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, HANDLE event) {
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto views = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    ID3D12RootSignature *plain = nullptr, *mixed = nullptr;
    TEST(cb_root, dev->CreateRootSignature(0, draw_cb_root, sizeof(draw_cb_root), IID_PPV_ARGS(&plain)) == S_OK);
    TEST(cb_tables, dev->CreateRootSignature(0, draw_cb_tables, sizeof(draw_cb_tables), IID_PPV_ARGS(&mixed)) == S_OK);
    GraphicsDesc p = {};
    p.pRootSignature = plain;
    p.VS = {draw_outputs_vs, sizeof(draw_outputs_vs)};
    p.PS = {draw_cb_tint, sizeof(draw_cb_tint)};
    p.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
    p.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
    p.RasterizerState.DepthClipEnable = TRUE;
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.SampleDesc.Count = p.NumRenderTargets = 1;
    p.RTVFormats[0] = rgba;
    ID3D12PipelineState *tint = nullptr, *mask = nullptr, *tail = nullptr, *sample = nullptr;
    TEST(cb_b0, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&tint)) == S_OK);
    p.PS = {draw_cb_tail, sizeof(draw_cb_tail)};
    TEST(cb_missing, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&tail)) == E_INVALIDARG && !tail);
    p.pRootSignature = mixed;
    TEST(cb_b13, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&tail)) == S_OK);
    p.VS = {draw_cb_vs, sizeof(draw_cb_vs)};
    p.PS = {draw_cb_mask, sizeof(draw_cb_mask)};
    TEST(cb_stages, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&mask)) == S_OK);
    p.PS = {draw_cb_texture, sizeof(draw_cb_texture)};
    TEST(cb_sample, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&sample)) == S_OK);

    ID3D12Resource *upload = nullptr, *data = nullptr, *target = nullptr, *image = nullptr, *read = nullptr;
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 8, 8, 1, 1, rgba,
        {1,0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
    TEST(cb_target, dev->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&target)) == S_OK);
    tex.Width = tex.Height = 1;
    tex.Flags = D3D12_RESOURCE_FLAG_NONE;
    TEST(cb_image, dev->CreateCommittedResource(&heap, heaps, &tex, dst, nullptr, IID_PPV_ARGS(&image)) == S_OK);
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 65536, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    TEST(cb_default, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&data)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    buf.Width = 2560;
    TEST(cb_upload, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    buf.Width = 2048;
    TEST(cb_read, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK);
    BYTE *bytes = nullptr;
    D3D12_RANGE empty = {};
    TEST(cb_map, upload->Map(0, &empty, (void **)&bytes) == S_OK && bytes);
    auto put = [&](UINT offset, float r, float g, float b, float a) {
        auto v = reinterpret_cast<float *>(bytes + offset);
        v[0] = r; v[1] = g; v[2] = b; v[3] = a;
    };
    *reinterpret_cast<UINT *>(bytes) = 0xffe0c080;
    put(256 + 16, 1, 0, 0, 1);
    put(512 + 272, .5f, 1, -.5f, 0);
    put(1024 + 272, .5f, 1, .5f, 0);
    put(1536 + 272, 1, 1, 0, 1);
    put(2048, 1, 0, 1, 1);
    put(2304, 0, 1, 0, 1);
    auto addr = upload->GetGPUVirtualAddress();
    TEST(cb_addresses, addr && !(addr & 255) && data->GetGPUVirtualAddress() && !(data->GetGPUVirtualAddress() & 255));
    ID3D12DescriptorHeap *cpu = nullptr, *gpu = nullptr, *rt = nullptr;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {views, 6};
    TEST(cb_cpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&cpu)) == S_OK);
    hd = {views, 15, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE};
    TEST(cb_heap, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&gpu)) == S_OK);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    TEST(cb_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rt)) == S_OK);
    auto h = rt->GetCPUDescriptorHandleForHeapStart();
    dev->CreateRenderTargetView(target, nullptr, h);
    const UINT step = dev->GetDescriptorHandleIncrementSize(views);
    auto slot = [=](ID3D12DescriptorHeap *heap, UINT i) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        return {heap->GetCPUDescriptorHandleForHeapStart().ptr + step * i};
    };
    auto base = gpu->GetGPUDescriptorHandleForHeapStart();
    auto old = refs(upload);
    Cbv descriptors[] = {{addr + 1536, 512}, {addr + 2048, 256}, {data->GetGPUVirtualAddress(), 65536}};
    dev->CreateShaderResourceView(image, nullptr, slot(cpu, 0));
    for (UINT i = 0; i < 3; ++i) dev->CreateConstantBufferView(&descriptors[i], slot(cpu, i + 1));
    dev->CreateConstantBufferView(nullptr, slot(cpu, 4));
    Cbv unbound = {};
    dev->CreateConstantBufferView(&unbound, slot(cpu, 5));
    TEST(cb_weak, old == refs(upload) && dev->GetDeviceRemovedReason() == S_OK);

    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12CommandAllocator *a = nullptr, *b = nullptr;
    TEST(cb_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&a)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&b)) == S_OK &&
         dev->CreateCommandList(0, direct, a, tint, IID_PPV_ARGS(&list)) == S_OK);
    list->CopyBufferRegion(data, 65536 - 16, upload, 2304, 16);
    D3D12_TEXTURE_COPY_LOCATION from = {upload, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
    from.PlacedFootprint = {0, {rgba, 1, 1, 1, 256}};
    D3D12_TEXTURE_COPY_LOCATION to = {image, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
    list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    D3D12_RESOURCE_BARRIER barriers[2] = {};
    barriers[0].Transition = {data, 0, dst, D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER};
    barriers[1].Transition = {image, 0, dst, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE};
    list->ResourceBarrier(2, barriers);
    const float clear[] = {0, 0, 0, 1};
    list->ClearRenderTargetView(h, clear, 0, nullptr);
    list->OMSetRenderTargets(1, &h, FALSE, nullptr);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    D3D12_VIEWPORT viewport = {0, 0, 8, 8, 0, 1};
    list->RSSetViewports(1, &viewport);
    auto row = [&](LONG y, ID3D12PipelineState *pipeline) {
        D3D12_RECT r = {0, y, 8, y+1};
        list->RSSetScissorRects(1, &r);
        list->SetPipelineState(pipeline);
        list->DrawInstanced(4, 1, 0, 0);
    };
    list->SetGraphicsRootSignature(plain);
    list->SetGraphicsRootConstantBufferView(0, addr + 256);
    row(0, tint);
    list->SetGraphicsRootSignature(mixed);
    list->SetDescriptorHeaps(1, &gpu);
    list->SetGraphicsRootDescriptorTable(3, base);
    list->SetGraphicsRootConstantBufferView(0, addr + 512);
    float translate[] = {.25f, 0};
    list->SetGraphicsRoot32BitConstants(1, 2, translate, 0);
    list->SetGraphicsRoot32BitConstant(2, 0xbe800000, 0); // -0.25
    list->SetGraphicsRoot32BitConstant(2, 0, 1);
    row(1, mask);
    list->SetGraphicsRootConstantBufferView(0, addr + 1024);
    list->SetGraphicsRootSignature(mixed); // a redundant bind keeps parameters
    row(2, mask);
    row(3, tail);
    list->SetGraphicsRootDescriptorTable(3, {base.ptr + 5 * step});
    row(4, mask);
    list->SetGraphicsRootDescriptorTable(3, base);
    row(5, sample);
    list->SetGraphicsRootDescriptorTable(3, {base.ptr + 10 * step});
    row(6, mask);
    barriers[0].Transition = {target, 0, render, src};
    list->ResourceBarrier(1, barriers);
    from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
    to = {read, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
    to.PlacedFootprint = {0, {rgba, 8, 8, 1, 256}};
    list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    TEST(cb_close, list->Close() == S_OK);
    // Volatile ranges can be filled after Close. Preserve both the
    // table base and the root CBV address from each recorded draw.
    for (UINT i = 0; i < 3; ++i) dev->CopyDescriptorsSimple(4, slot(gpu, i * 5 + 1), slot(cpu, 0), views);
    const D3D12_CPU_DESCRIPTOR_HANDLE dest[] = {slot(gpu, 8), slot(gpu, 13)};
    auto nulls = slot(cpu, 4);
    UINT two = 2;
    dev->CopyDescriptors(2, dest, nullptr, 1, &nulls, &two, views);
    put(256 + 16, 0, 0, 1, 1);
    upload->Unmap(0, nullptr);
    ID3D12Fence *gate = nullptr, *done = nullptr;
    TEST(cb_wait, dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK &&
         dev->CreateFence(0, fences, IID_PPV_ARGS(&done)) == S_OK && queue->Wait(gate, 1) == S_OK);
    ID3D12CommandList *lists[] = {list};
    queue->ExecuteCommandLists(1, lists);
    TEST(cb_reset, list->Reset(b, nullptr) == S_OK && list->Close() == S_OK);
    TEST(cb_done, gate->Signal(1) == S_OK && wait_for(queue, done, 1, event) &&
         dev->GetDeviceRemovedReason() == S_OK);
    UINT *pixels = nullptr;
    TEST(cb_pixels, read->Map(0, nullptr, (void **)&pixels) == S_OK && pixels);
    auto check = [&](UINT y, UINT left, UINT right) {
        for (UINT x = 0; x < 8; ++x)
            if (pixels[64*y+x] != (x < 4 ? left : right)) return false;
        return true;
    };
    constexpr UINT black = 0xff000000, red = 0xff0000ff;
    TEST(cb_late, check(0, 0xffff0000, 0xffff0000));
    TEST(cb_left, check(1, red, black));
    TEST(cb_right, check(2, black, red));
    TEST(cb_limit, check(3, 0xff00ff00, 0xff00ff00));
    TEST(cb_null, check(4, black, 0));
    TEST(cb_textured, check(5, black, 0xff00c080));
    TEST(cb_empty, check(6, black, 0));
    TEST(cb_border, check(7, black, black));
    read->Unmap(0, &empty);
    TEST(cb_drop, list->Release() == 0 && a->Release() == 0 && b->Release() == 0 &&
         gate->Release() == 0 && done->Release() == 0 && tint->Release() == 0 && mask->Release() == 0 &&
         tail->Release() == 0 && sample->Release() == 0 && plain->Release() == 0 && mixed->Release() == 0);
    TEST(cb_release, upload->Release() == 0 && data->Release() == 0 && image->Release() == 0 &&
         read->Release() == 0 && target->Release() == 0 && gpu->Release() == 0 &&
         rt->Release() == 0 && cpu->Release() == 0);
    return 0;
}
