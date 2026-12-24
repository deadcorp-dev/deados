// Root and descriptor-table SRVs for graphics shaders.
#include "draw_word_root.h"
#include "draw_word_table.h"
#include "draw_raw_vs.h"
#include "draw_record_vs.h"
#include "draw_raw_ps.h"
#include "draw_record_ps.h"
#include "draw_raw_pair.h"
#include "draw_record_pixel.h"
#include "draw_raw_pixel.h"

static_assert(D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT == 16);
static_assert(D3D12_REQ_MULTI_ELEMENT_STRUCTURE_SIZE_IN_BYTES == 2048);
static_assert(D3D12_BUFFER_SRV_FLAG_RAW == 1 && DXGI_FORMAT_R32_TYPELESS == 39);

static int word_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, HANDLE event) {
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto views = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    ID3D12RootSignature *root = nullptr, *table = nullptr;
    TEST(word_root, dev->CreateRootSignature(0, draw_word_root, sizeof(draw_word_root),
                                             IID_PPV_ARGS(&root)) == S_OK);
    TEST(word_table, dev->CreateRootSignature(0, draw_word_table, sizeof(draw_word_table),
                                              IID_PPV_ARGS(&table)) == S_OK);
    GraphicsDesc p = {};
    p.pRootSignature = root;
    p.VS = {draw_raw_vs, sizeof(draw_raw_vs)};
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
    ID3D12PipelineState *first = nullptr, *second = nullptr, *pair = nullptr;
    ID3D12PipelineState *raw = nullptr, *records = nullptr, *pixels = nullptr, *columns = nullptr;
    TEST(word_missing, make(draw_pull_float, sizeof(draw_pull_float), &first) == E_INVALIDARG && !first);
    TEST(word_first, make(draw_record_ps, sizeof(draw_record_ps), &first) == S_OK);
    TEST(word_pair, make(draw_raw_pair, sizeof(draw_raw_pair), &pair) == S_OK);
    p.VS = {draw_record_vs, sizeof(draw_record_vs)};
    TEST(word_second, make(draw_raw_ps, sizeof(draw_raw_ps), &second) == S_OK);
    p.pRootSignature = table;
    TEST(word_raw, make(draw_raw_ps, sizeof(draw_raw_ps), &raw) == S_OK);
    TEST(word_pixels, make(draw_raw_pixel, sizeof(draw_raw_pixel), &pixels) == S_OK);
    p.VS = {draw_raw_vs, sizeof(draw_raw_vs)};
    TEST(word_records, make(draw_record_ps, sizeof(draw_record_ps), &records) == S_OK);
    TEST(word_columns, make(draw_record_pixel, sizeof(draw_record_pixel), &columns) == S_OK);

    ID3D12Resource *upload = nullptr, *data = nullptr, *target = nullptr, *read = nullptr;
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 9, 14, 1, 1, rgba,
        {1,0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
    TEST(word_target, dev->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&target)) == S_OK);
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 384, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    buf.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    TEST(word_default, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&data)) == S_OK);
    buf.Flags = D3D12_RESOURCE_FLAG_NONE;
    buf.Width = 768;
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    TEST(word_upload, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    buf.Width = 14 * 256;
    TEST(word_read, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK);
    D3D12_RANGE empty = {};
    float *f = nullptr;
    TEST(word_map, upload->Map(0, &empty, (void **)&f) == S_OK && f);
    for (UINT i = 0; i < 96; ++i) f[i] = 1.f;
    const UINT colors[] = {0xff0000ff, 0xff00ff00, 0xffff0000, 0xffffff00};
    const UINT tints[] = {0xffff00ff, 0xff00ffff, 0xffffffff, 0xff000000};
    for (UINT i = 0; i < 4; ++i) {
        float *record = f + 36 + i * 12;
        record[0] = f[4+2*i] = i & 1 ? 1.f : -1.f;
        record[1] = f[5+2*i] = i & 2 ? -1.f : 1.f;
        record[2] = .5f;
        for (UINT c = 0; c < 4; ++c) {
            f[12+4*i+c] = float((colors[i] >> (8*c)) & 1);
            record[4+c] = float((tints[i] >> (8*c)) & 1);
        }
    }

    ID3D12DescriptorHeap *cpu = nullptr, *gpu = nullptr, *rt = nullptr;
    // XOR the color words with the encoding of 1.0 to exchange zero
    // and one after the first draws have read the original data.
    f[128] = 0.f;
    f[129] = 1.f;
    ID3D12RootSignature *compute = nullptr;
    ID3D12PipelineState *kernel = nullptr;
    TEST(word_compute_root, dev->CreateRootSignature(0, draw_cs_table, sizeof(draw_cs_table),
                                                    IID_PPV_ARGS(&compute)) == S_OK);
    ComputeDesc cp = {};
    cp.pRootSignature = compute;
    cp.CS = {draw_raw_cs, sizeof(draw_raw_cs)};
    TEST(word_compute_pipeline, dev->CreateComputePipelineState(&cp, IID_PPV_ARGS(&kernel)) == S_OK);
    D3D12_DESCRIPTOR_HEAP_DESC hd = {views, 9};
    TEST(word_cpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&cpu)) == S_OK);
    hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    TEST(word_gpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&gpu)) == S_OK);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    TEST(word_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rt)) == S_OK);
    auto h = rt->GetCPUDescriptorHandleForHeapStart();
    dev->CreateRenderTargetView(target, nullptr, h);
    const UINT step = dev->GetDescriptorHandleIncrementSize(views);
    auto start = cpu->GetCPUDescriptorHandleForHeapStart();
    auto base = gpu->GetGPUDescriptorHandleForHeapStart();
    auto view = [&](UINT i, ID3D12Resource *r, UINT first, UINT count, UINT stride) {
        D3D12_SHADER_RESOURCE_VIEW_DESC desc = {};
        desc.ViewDimension = D3D12_SRV_DIMENSION_BUFFER;
        desc.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        desc.Format = stride ? DXGI_FORMAT_UNKNOWN : DXGI_FORMAT_R32_TYPELESS;
        desc.Buffer = {first, count, stride, stride ? D3D12_BUFFER_SRV_FLAG_NONE : D3D12_BUFFER_SRV_FLAG_RAW};
        dev->CreateShaderResourceView(r, &desc, {start.ptr + step * i});
    };
    auto old = refs(data);
    view(0, data, 4, 8, 0);
    view(1, data, 3, 4, 48);
    view(2, data, 12, 16, 0);
    view(3, data, 3, 4, 48);
    view(4, data, 4, 8, 0);
    view(5, nullptr, 0, 4, 48);
    D3D12_CONSTANT_BUFFER_VIEW_DESC cb = {upload->GetGPUVirtualAddress() + 512, 256};
    dev->CreateConstantBufferView(&cb, {start.ptr + step * 6});
    view(7, upload, 12, 16, 0);
    D3D12_UNORDERED_ACCESS_VIEW_DESC u = {};
    u.Format = DXGI_FORMAT_R32_TYPELESS;
    u.ViewDimension = D3D12_UAV_DIMENSION_BUFFER;
    u.Buffer = {12, 16, 0, 0, D3D12_BUFFER_UAV_FLAG_RAW};
    dev->CreateUnorderedAccessView(data, nullptr, &u, {start.ptr + step * 8});
    TEST(word_weak, dev->GetDeviceRemovedReason() == S_OK && old == refs(data));

    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12CommandAllocator *a = nullptr, *b = nullptr;
    TEST(word_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&a)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&b)) == S_OK &&
         dev->CreateCommandList(0, direct, a, first, IID_PPV_ARGS(&list)) == S_OK);
    list->CopyBufferRegion(data, 0, upload, 0, 384);
    D3D12_RESOURCE_BARRIER barrier = {};
    auto stages = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    barrier.Transition = {data, 0, dst, stages};
    list->ResourceBarrier(1, &barrier);
    const float clear[] = {1, 0, 0, 1};
    list->ClearRenderTargetView(h, clear, 0, nullptr);
    list->OMSetRenderTargets(1, &h, FALSE, nullptr);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    D3D12_VIEWPORT viewport = {0, 0, 9, 14, 0, 1};
    list->RSSetViewports(1, &viewport);
    list->SetDescriptorHeaps(1, &gpu);
    auto row = [&](LONG y, ID3D12PipelineState *pipeline, UINT bytes, UINT index, UINT offset = 0) {
        D3D12_RECT rect = {0, y, 9, y+1};
        list->RSSetScissorRects(1, &rect);
        list->SetPipelineState(pipeline);
        if (y >= 5) list->SetGraphicsRootDescriptorTable(0, {base.ptr + offset * step});
        UINT args[] = {bytes, index};
        list->SetGraphicsRoot32BitConstants(y >= 5 ? 1 : 2, 2, args, 0);
        list->DrawInstanced(4, 1, 0, 0);
    };
    auto va = data->GetGPUVirtualAddress();
    list->SetGraphicsRootSignature(root);
    list->SetGraphicsRootShaderResourceView(0, va + 16);
    list->SetGraphicsRootShaderResourceView(1, va + 144);
    row(0, first, 0, 1);
    row(1, pair, 64, 0);
    list->SetGraphicsRootShaderResourceView(0, va + 48);
    row(2, second, 0, 0);
    list->SetGraphicsRootShaderResourceView(0, va + 64);
    row(3, second, 0, 0);
    list->SetGraphicsRootShaderResourceView(0, va + 16);
    list->SetGraphicsRootShaderResourceView(1, va + 192);
    row(4, first, 0, 1);
    list->SetGraphicsRootSignature(table);
    row(5, records, 0, 3);
    row(6, records, 0, 4);
    row(7, raw, 48, 0, 2);
    row(8, raw, 56, 0, 2);
    row(9, pixels, 0, 0, 2);
    row(10, columns, 0, 0);
    row(11, records, 0, 0, 4);
    barrier.Transition = {data, 0, stages, D3D12_RESOURCE_STATE_UNORDERED_ACCESS};
    list->ResourceBarrier(1, &barrier);
    list->SetPipelineState(kernel);
    list->SetComputeRootSignature(compute);
    list->SetComputeRootDescriptorTable(0, {base.ptr + step * 5});
    list->Dispatch(1, 1, 1);
    barrier.Transition = {data, 0, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, stages};
    list->ResourceBarrier(1, &barrier);
    row(12, pixels, 0, 0, 2);
    barrier.Transition = {target, 0, render, src};
    list->ResourceBarrier(1, &barrier);
    D3D12_TEXTURE_COPY_LOCATION from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
    D3D12_TEXTURE_COPY_LOCATION to = {read, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
    to.PlacedFootprint = {0, {rgba, 9, 14, 1, 256}};
    list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    TEST(word_close, list->Close() == S_OK);
    dev->CopyDescriptorsSimple(9, gpu->GetCPUDescriptorHandleForHeapStart(), start, views);
    upload->Unmap(0, nullptr);
    ID3D12Fence *gate = nullptr, *done = nullptr;
    TEST(word_wait, dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK &&
         dev->CreateFence(0, fences, IID_PPV_ARGS(&done)) == S_OK && queue->Wait(gate, 1) == S_OK);
    ID3D12CommandList *lists[] = {list};
    queue->ExecuteCommandLists(1, lists);
    TEST(word_reset, list->Reset(b, nullptr) == S_OK && list->Close() == S_OK);
    TEST(word_done, gate->Signal(1) == S_OK && wait_for(queue, done, 1, event) &&
         dev->GetDeviceRemovedReason() == S_OK);
    UINT *out = nullptr;
    TEST(word_out, read->Map(0, nullptr, (void **)&out) == S_OK && out);
    auto check = [&](UINT y, UINT value, const UINT *palette = nullptr) {
        for (UINT x = 0; x < 9; ++x)
            if (out[64*y+x] != (palette && x < 4 ? palette[x] : value)) return false;
        return true;
    };
    TEST(word_root_record, check(0, tints[1]));
    TEST(word_two, check(1, tints[0] & colors[2]));
    TEST(word_root_raw, check(2, 0xffff0000));
    TEST(word_rebase, check(3, colors[1]) && check(4, tints[2]));
    TEST(word_table_record, check(5, tints[3]));
    TEST(word_bounds, check(6, 0));
    TEST(word_table_raw, check(7, 0xff00ffff));
    TEST(word_edge, check(8, 0x00ffff00));
    TEST(word_raw_pixel, check(9, 0, colors));
    TEST(word_record_pixel, check(10, 0, tints));
    TEST(word_null, check(11, 0));
    const UINT inverse[] = {~colors[0], ~colors[1], ~colors[2], ~colors[3]};
    TEST(word_compute_pixels, check(12, 0, inverse));
    TEST(word_border, check(13, 0xff0000ff));
    read->Unmap(0, &empty);
    TEST(word_drop, list->Release() == 0 && a->Release() == 0 && b->Release() == 0 &&
         gate->Release() == 0 && done->Release() == 0 && first->Release() == 0 && second->Release() == 0 &&
         pair->Release() == 0 && raw->Release() == 0 && records->Release() == 0 && pixels->Release() == 0 &&
         columns->Release() == 0 && root->Release() == 0 && table->Release() == 0);
    TEST(word_compute_drop, kernel->Release() == 0 && compute->Release() == 0);
    TEST(word_release, upload->Release() == 0 && data->Release() == 0 && read->Release() == 0 &&
         target->Release() == 0 && gpu->Release() == 0 && rt->Release() == 0 && cpu->Release() == 0);
    return 0;
}
