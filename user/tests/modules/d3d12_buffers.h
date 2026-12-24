// Graphics Buffer<T> views in the vertex and pixel stages.
#include "draw_pull_shared.h"
#include "draw_pull_tables.h"
#include "draw_pull_vs.h"
#include "draw_pull_float.h"
#include "draw_pull_uint.h"
#include "draw_pull_sint.h"
#include "draw_pull_pixel.h"
#include "draw_pull_row.h"

static_assert(sizeof(D3D12_BUFFER_SRV) == 24 && alignof(D3D12_BUFFER_SRV) == 8);
static_assert(offsetof(D3D12_BUFFER_SRV, NumElements) == 8 && offsetof(D3D12_BUFFER_SRV, Flags) == 16);
static_assert(offsetof(D3D12_SHADER_RESOURCE_VIEW_DESC, Buffer) == 16);

static int buffer_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, HANDLE event) {
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto views = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    ID3D12RootSignature *shared = nullptr, *split = nullptr;
    TEST(buf_shared, dev->CreateRootSignature(0, draw_pull_shared, sizeof(draw_pull_shared),
                                            IID_PPV_ARGS(&shared)) == S_OK);
    GraphicsDesc p = {};
    p.pRootSignature = shared;
    p.VS = {draw_pull_vs, sizeof(draw_pull_vs)};
    p.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
    p.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
    p.RasterizerState.DepthClipEnable = TRUE;
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.SampleDesc.Count = p.NumRenderTargets = 1;
    p.RTVFormats[0] = rgba;
    auto make = [&](const BYTE *ps, SIZE_T length, ID3D12PipelineState **out) {
        p.PS = {ps, length};
        return dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(out));
    };
    ID3D12PipelineState *both = nullptr, *color = nullptr, *u = nullptr, *s = nullptr, *pixels = nullptr, *rows = nullptr;
    TEST(buf_both, make(draw_pull_float, sizeof(draw_pull_float), &both) == S_OK);
    TEST(buf_missing, make(draw_pull_uint, sizeof(draw_pull_uint), &u) == E_INVALIDARG && !u);
    TEST(buf_split, dev->CreateRootSignature(0, draw_pull_tables, sizeof(draw_pull_tables),
                                           IID_PPV_ARGS(&split)) == S_OK);
    p.pRootSignature = split;
    TEST(buf_color, make(draw_pull_float, sizeof(draw_pull_float), &color) == S_OK);
    TEST(buf_uint, make(draw_pull_uint, sizeof(draw_pull_uint), &u) == S_OK);
    TEST(buf_sint, make(draw_pull_sint, sizeof(draw_pull_sint), &s) == S_OK);
    TEST(buf_pixel, make(draw_pull_pixel, sizeof(draw_pull_pixel), &pixels) == S_OK);
    TEST(buf_row, make(draw_pull_row, sizeof(draw_pull_row), &rows) == S_OK);

    ID3D12Resource *upload = nullptr, *data = nullptr, *target = nullptr, *read = nullptr;
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 9, 13, 1, 1, rgba,
        {1,0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
    TEST(buf_target, dev->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&target)) == S_OK);
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 128, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    TEST(buf_default, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&data)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    buf.Width = 256;
    TEST(buf_upload, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    buf.Width = 13 * 256;
    TEST(buf_read, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK);
    D3D12_RANGE empty = {};
    UINT *words = nullptr;
    TEST(buf_map, upload->Map(0, &empty, (void **)&words) == S_OK && words);
    for (UINT i = 0; i < 64; ++i) words[i] = 0xffffffff;
    auto xy = reinterpret_cast<float *>(words + 2);
    for (UINT i = 0; i < 4; ++i) {
        xy[2*i] = i & 1 ? 1.f : -1.f;
        xy[2*i+1] = i & 2 ? -1.f : 1.f;
    }
    const UINT palette[] = {0x11223344, 0x55667788, 0x99aabbcc, 0xddeeff00};
    for (UINT i = 0; i < 4; ++i) words[18+i] = palette[i];
    words[33] = 0xff04d8e2;
    reinterpret_cast<BYTE *>(words)[253] = 77;
    reinterpret_cast<BYTE *>(words)[254] = 33;
    reinterpret_cast<BYTE *>(words)[255] = 203;

    ID3D12DescriptorHeap *cpu = nullptr, *gpu = nullptr, *rt = nullptr;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {views, 7};
    TEST(buf_cpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&cpu)) == S_OK);
    hd = {views, 13, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE};
    TEST(buf_gpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&gpu)) == S_OK);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    TEST(buf_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rt)) == S_OK);
    auto h = rt->GetCPUDescriptorHandleForHeapStart();
    dev->CreateRenderTargetView(target, nullptr, h);
    const UINT step = dev->GetDescriptorHandleIncrementSize(views);
    auto slot = [=](ID3D12DescriptorHeap *heap, UINT i) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        return {heap->GetCPUDescriptorHandleForHeapStart().ptr + step * i};
    };
    auto base = gpu->GetGPUDescriptorHandleForHeapStart();
    auto view = [&](UINT i, ID3D12Resource *r, DXGI_FORMAT format, UINT64 first, UINT count) {
        D3D12_SHADER_RESOURCE_VIEW_DESC desc = {};
        desc.ViewDimension = D3D12_SRV_DIMENSION_BUFFER;
        desc.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        desc.Format = format;
        desc.Buffer = {first, count};
        dev->CreateShaderResourceView(r, &desc, slot(cpu, i));
    };
    auto old = refs(data);
    view(0, data, DXGI_FORMAT_R32G32_FLOAT, 1, 4);
    view(1, data, rgba, 18, 4);
    view(2, upload, DXGI_FORMAT_R8G8B8A8_UINT, 32, 1);
    view(3, upload, DXGI_FORMAT_R8G8B8A8_SINT, 33, 1);
    view(4, nullptr, DXGI_FORMAT_R8_UNORM, 0, 1);
    view(5, upload, DXGI_FORMAT_R8_UNORM, 255, 1);
    view(6, upload, DXGI_FORMAT_R8_UNORM, 244, 12);
    TEST(buf_weak, dev->GetDeviceRemovedReason() == S_OK && old == refs(data));

    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12CommandAllocator *a = nullptr, *b = nullptr;
    TEST(buf_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&a)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&b)) == S_OK &&
         dev->CreateCommandList(0, direct, a, both, IID_PPV_ARGS(&list)) == S_OK);
    list->CopyBufferRegion(data, 0, upload, 0, 128);
    D3D12_RESOURCE_BARRIER barrier = {};
    auto stages = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    barrier.Transition = {data, 0, dst, stages};
    list->ResourceBarrier(1, &barrier);
    const float clear[] = {0, 0, 1, 1};
    list->ClearRenderTargetView(h, clear, 0, nullptr);
    list->OMSetRenderTargets(1, &h, FALSE, nullptr);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    D3D12_VIEWPORT viewport = {0, 0, 9, 13, 0, 1};
    list->RSSetViewports(1, &viewport);
    list->SetDescriptorHeaps(1, &gpu);
    auto row = [&](LONG y, ID3D12PipelineState *pipeline, UINT index, UINT offset = 0) {
        D3D12_RECT rect = {0, y, 9, y == 9 ? 12 : y+1};
        list->RSSetScissorRects(1, &rect);
        list->SetPipelineState(pipeline);
        if (y) list->SetGraphicsRootDescriptorTable(1, {base.ptr + offset * step});
        list->SetGraphicsRoot32BitConstant(y ? 2 : 1, index, 0);
        list->DrawInstanced(4, 1, 0, 0);
    };
    list->SetGraphicsRootSignature(shared);
    list->SetGraphicsRootDescriptorTable(0, base);
    row(0, both, 1);
    list->SetGraphicsRootSignature(split);
    list->SetGraphicsRootDescriptorTable(0, base);
    row(1, color, 2);
    row(2, color, 4);
    row(3, u, 0);
    row(4, s, 0);
    row(5, color, 0, 3);
    row(6, color, 0, 6);
    row(7, color, 1, 6);
    row(8, pixels, 0);
    row(9, rows, 0, 9);
    barrier.Transition = {target, 0, render, src};
    list->ResourceBarrier(1, &barrier);
    D3D12_TEXTURE_COPY_LOCATION from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
    D3D12_TEXTURE_COPY_LOCATION to = {read, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
    to.PlacedFootprint = {0, {rgba, 9, 13, 1, 256}};
    list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    TEST(buf_close, list->Close() == S_OK);
    dev->CopyDescriptorsSimple(4, slot(gpu, 0), slot(cpu, 0), views);
    for (UINT i = 0; i < 3; ++i) {
        dev->CopyDescriptorsSimple(1, slot(gpu, 4 + 3*i), slot(cpu, 4+i), views);
        dev->CopyDescriptorsSimple(2, slot(gpu, 5 + 3*i), slot(cpu, 2), views);
    }
    words[32] = 0x76543210;
    upload->Unmap(0, nullptr);
    ID3D12Fence *gate = nullptr, *done = nullptr;
    TEST(buf_wait, dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK &&
         dev->CreateFence(0, fences, IID_PPV_ARGS(&done)) == S_OK && queue->Wait(gate, 1) == S_OK);
    ID3D12CommandList *lists[] = {list};
    queue->ExecuteCommandLists(1, lists);
    TEST(buf_reset, list->Reset(b, nullptr) == S_OK && list->Close() == S_OK);
    TEST(buf_done, gate->Signal(1) == S_OK && wait_for(queue, done, 1, event) &&
         dev->GetDeviceRemovedReason() == S_OK);
    UINT *out = nullptr;
    TEST(buf_pixels, read->Map(0, nullptr, (void **)&out) == S_OK && out);
    auto check = [&](UINT y, UINT value) {
        for (UINT x = 0; x < 9; ++x)
            if (out[64*y+x] != (y == 8 && x < 4 ? palette[x] : value)) return false;
        return true;
    };
    TEST(buf_position, check(0, 0xff00ffff));
    TEST(buf_palette, check(1, palette[2]));
    TEST(buf_bounds, check(2, 0));
    TEST(buf_late, check(3, 0x76543210));
    TEST(buf_signed, check(4, 0x7f845862));
    TEST(buf_null, check(5, 0));
    TEST(buf_byte, check(6, 0xff0000cb));
    TEST(buf_default_alpha, check(7, 0xff000000));
    TEST(buf_varying, check(8, 0));
    TEST(buf_vertical, check(9, 0xff00004d) && check(10, 0xff000021) && check(11, 0xff0000cb));
    TEST(buf_border, check(12, 0xffff0000));
    read->Unmap(0, &empty);
    TEST(buf_drop, list->Release() == 0 && a->Release() == 0 && b->Release() == 0 &&
         gate->Release() == 0 && done->Release() == 0 && both->Release() == 0 && color->Release() == 0 &&
         u->Release() == 0 && s->Release() == 0 && pixels->Release() == 0 && rows->Release() == 0 &&
         shared->Release() == 0 && split->Release() == 0);
    TEST(buf_release, upload->Release() == 0 && data->Release() == 0 && read->Release() == 0 &&
         target->Release() == 0 && gpu->Release() == 0 && rt->Release() == 0 && cpu->Release() == 0);
    return 0;
}
