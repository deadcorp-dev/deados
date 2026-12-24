// D3D12 compute, root descriptors, volatile tables and queue ordering.
#include "draw_cs_root.h"
#include "draw_cs_buffer.h"
#include "draw_cs_table.h"
#include "draw_raw_cs.h"
#include "draw_pair_cs.h"
#include "draw_float_cs.h"

using ComputeDesc = D3D12_COMPUTE_PIPELINE_STATE_DESC;
static_assert(sizeof(ComputeDesc) == (sizeof(void *) == 8 ? 56 : 28));
static_assert(offsetof(ComputeDesc, CS) == sizeof(void *));
static_assert(offsetof(ComputeDesc, CachedPSO) == (sizeof(void *) == 8 ? 32 : 16));
static_assert(sizeof(D3D12_BUFFER_UAV) == 32 && offsetof(D3D12_BUFFER_UAV, CounterOffsetInBytes) == 16);
static_assert(sizeof(D3D12_UNORDERED_ACCESS_VIEW_DESC) == 40 &&
              offsetof(D3D12_UNORDERED_ACCESS_VIEW_DESC, Buffer) == 8);
static_assert(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS == 4 && D3D12_RESOURCE_STATE_UNORDERED_ACCESS == 8);
static_assert(D3D12_RESOURCE_BARRIER_TYPE_UAV == 2 && D3D12_UAV_DIMENSION_BUFFER == 1);

static int compute_probe(ID3D12Device *dev, ID3D12CommandQueue *graphics, HANDLE event) {
    constexpr auto compute = D3D12_COMMAND_LIST_TYPE_COMPUTE;
    constexpr auto uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    constexpr auto srv = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    constexpr auto allow = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    constexpr auto type = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    ID3D12RootSignature *root = nullptr, *table = nullptr, *buffer = nullptr;
    TEST(cs_root, dev->CreateRootSignature(0, draw_cs_root, sizeof(draw_cs_root), IID_PPV_ARGS(&root)) == S_OK);
    TEST(cs_table, dev->CreateRootSignature(0, draw_cs_table, sizeof(draw_cs_table), IID_PPV_ARGS(&table)) == S_OK);
    TEST(cs_buffer, dev->CreateRootSignature(0, draw_cs_buffer, sizeof(draw_cs_buffer), IID_PPV_ARGS(&buffer)) == S_OK);
    ID3D12PipelineState *raw = nullptr, *pairs = nullptr, *cbv = nullptr;
    ComputeDesc p = {};
    p.pRootSignature = root;
    p.CS = {draw_raw_cs, sizeof(draw_raw_cs)};
    TEST(cs_validate, dev->CreateComputePipelineState(&p, __uuidof(ID3D12PipelineState), nullptr) == S_FALSE);
    TEST(cs_raw, dev->CreateComputePipelineState(&p, IID_PPV_ARGS(&raw)) == S_OK && raw &&
         parent(raw, dev) && identity(raw, __uuidof(ID3D12Pageable)));
    p.pRootSignature = buffer;
    TEST(cs_cbv, dev->CreateComputePipelineState(&p, IID_PPV_ARGS(&cbv)) == S_OK && cbv);
    p.pRootSignature = table;
    p.CS = {draw_pair_cs, sizeof(draw_pair_cs)};
    TEST(cs_records, dev->CreateComputePipelineState(&p, IID_PPV_ARGS(&pairs)) == S_OK && pairs);
    p.pRootSignature = nullptr;
    ID3D12PipelineState *bad = nullptr;
    TEST(cs_no_root, dev->CreateComputePipelineState(&p, IID_PPV_ARGS(&bad)) == E_INVALIDARG && !bad);

    D3D12_RESOURCE_DESC desc = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 4096, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_UPLOAD};
    ID3D12Resource *upload = nullptr, *read = nullptr, *work = nullptr, *out = nullptr;
    TEST(cs_upload, dev->CreateCommittedResource(&heap, heaps, &desc, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    TEST(cs_readback, dev->CreateCommittedResource(&heap, heaps, &desc, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_DEFAULT;
    desc.Flags = allow;
    auto info = dev->GetResourceAllocationInfo(0, 1, &desc);
    TEST(cs_size, info.SizeInBytes == 65536 && info.Alignment == 65536);
    TEST(cs_work, dev->CreateCommittedResource(&heap, heaps, &desc, uav, nullptr, IID_PPV_ARGS(&work)) == S_OK &&
         work->GetDesc().Flags == allow);
    TEST(cs_out, dev->CreateCommittedResource(&heap, heaps, &desc, dst, nullptr, IID_PPV_ARGS(&out)) == S_OK);
    UINT *words = nullptr, *observed = nullptr;
    D3D12_RANGE empty = {}, full = {0, 4096};
    TEST(cs_map, upload->Map(0, &empty, (void **)&words) == S_OK && words &&
         read->Map(0, &full, (void **)&observed) == S_OK && observed);
    for (UINT i = 0; i < 1024; ++i) words[i] = 0xffffff80u + i * 19;
    words[512] = 33;
    words[513] = 0x5a5a55aa;

    D3D12_DESCRIPTOR_HEAP_DESC hd = {type, 8};
    ID3D12DescriptorHeap *cpu = nullptr, *gpu = nullptr;
    TEST(cs_cpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&cpu)) == S_OK);
    hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    TEST(cs_gpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&gpu)) == S_OK);
    auto step = dev->GetDescriptorHandleIncrementSize(type);
    auto handle = [&](ID3D12DescriptorHeap *h, UINT i) {
        return D3D12_CPU_DESCRIPTOR_HANDLE{h->GetCPUDescriptorHandleForHeapStart().ptr + step * i};
    };
    D3D12_CONSTANT_BUFFER_VIEW_DESC c = {upload->GetGPUVirtualAddress() + 2048, 256};
    dev->CreateConstantBufferView(&c, handle(cpu, 0));
    D3D12_SHADER_RESOURCE_VIEW_DESC input = {};
    input.ViewDimension = D3D12_SRV_DIMENSION_BUFFER;
    input.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    input.Buffer = {2, 123, 8};
    dev->CreateShaderResourceView(work, &input, handle(cpu, 1));
    D3D12_UNORDERED_ACCESS_VIEW_DESC output = {};
    output.ViewDimension = D3D12_UAV_DIMENSION_BUFFER;
    output.Buffer = {5, 126, 8};
    dev->CreateUnorderedAccessView(out, nullptr, &output, handle(cpu, 2));
    dev->CreateUnorderedAccessView(nullptr, nullptr, &output, handle(cpu, 3));
    dev->CreateShaderResourceView(nullptr, &input, handle(cpu, 4));
    TEST(cs_descriptors, step && dev->GetDeviceRemovedReason() == S_OK);
    D3D12_COMMAND_QUEUE_DESC qd = {compute};
    ID3D12CommandQueue *queue = nullptr;
    ID3D12CommandAllocator *pool = nullptr, *next = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12Fence *done = nullptr, *gate = nullptr;
    TEST(cs_queue, dev->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)) == S_OK);
    TEST(cs_fences, dev->CreateFence(0, fences, IID_PPV_ARGS(&done)) == S_OK &&
         dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK);
    TEST(cs_pool, dev->CreateCommandAllocator(compute, IID_PPV_ARGS(&pool)) == S_OK &&
         dev->CreateCommandAllocator(compute, IID_PPV_ARGS(&next)) == S_OK);
    TEST(cs_list, dev->CreateCommandList(0, compute, pool, raw, IID_PPV_ARGS(&list)) == S_OK &&
         list->GetType() == compute);
    auto transition = [&](ID3D12Resource *r, D3D12_RESOURCE_STATES before, D3D12_RESOURCE_STATES after) {
        D3D12_RESOURCE_BARRIER b = {};
        b.Transition = {r, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, before, after};
        list->ResourceBarrier(1, &b);
    };
    UINT k[] = {71, 0xaaff3344};
    list->CopyResource(out, upload);
    list->SetComputeRootSignature(root);
    list->SetComputeRoot32BitConstants(0, 2, k, 0);
    list->SetComputeRootShaderResourceView(1, upload->GetGPUVirtualAddress() + 16);
    list->SetComputeRootUnorderedAccessView(2, work->GetGPUVirtualAddress() + 16);
    list->Dispatch(2, 1, 1);
    D3D12_RESOURCE_BARRIER order = {};
    order.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
    order.UAV.pResource = work;
    list->ResourceBarrier(1, &order);
    list->SetComputeRootSignature(root);
    list->SetComputeRoot32BitConstant(0, 95, 0);
    list->SetComputeRootShaderResourceView(1, upload->GetGPUVirtualAddress() + 528);
    list->SetComputeRootUnorderedAccessView(2, work->GetGPUVirtualAddress() + 528);
    list->Dispatch(2, 1, 1);
    list->SetComputeRoot32BitConstant(0, 99, 0);
    list->Dispatch(2, 0, 1);
    transition(work, uav, srv);
    transition(out, dst, uav);
    list->SetPipelineState(pairs);
    list->SetComputeRootSignature(table);
    list->SetDescriptorHeaps(1, &gpu);
    auto base = gpu->GetGPUDescriptorHandleForHeapStart();
    base.ptr += step;
    list->SetComputeRootDescriptorTable(0, base);
    list->SetDescriptorHeaps(1, &gpu);
    list->Dispatch(2, 2, 2);
    order.UAV.pResource = nullptr;
    list->ResourceBarrier(1, &order);
    transition(out, uav, src);
    list->CopyResource(read, out);
    TEST(cs_close, list->Close() == S_OK);
    // Populate volatile descriptors after closing the list.
    dev->CopyDescriptorsSimple(3, handle(gpu, 2), handle(cpu, 0), type);
    ID3D12CommandList *streams[] = {list};
    TEST(cs_gate, queue->Wait(gate, 1) == S_OK);
    queue->ExecuteCommandLists(1, streams);
    TEST(cs_blocked, queue->Signal(done, 1) == S_OK && done->GetCompletedValue() == 0);
    TEST(cs_reset_pending, list->Reset(next, nullptr) == S_OK);
    TEST(cs_finish, gate->Signal(1) == S_OK && done->SetEventOnCompletion(1, event) == S_OK &&
         WaitForSingleObject(event, 5000) == WAIT_OBJECT_0 && dev->GetDeviceRemovedReason() == S_OK);
    auto check = [&](bool nullInput, bool nullOutput) {
        for (UINT i = 0; i < 1024; ++i) {
            UINT expected = words[i];
            if (i >= 10 && i < 262 && !nullOutput) {
                UINT j = ((i - 10) / 2) ^ 1;
                UINT value = 0;
                if (j < 123 && !nullInput) {
                    UINT original = words[4 + j * 2 + 1 - (i & 1)];
                    value = (original + (j < 64 ? k[0] : 95)) ^ k[1];
                }
                expected = i & 1 ? value + words[512] : value ^ words[513];
            }
            if (observed[i] != expected) return false;
        }
        return true;
    };
    TEST(cs_3d, check(false, false));

    list->CopyResource(out, upload);
    transition(out, dst, uav);
    list->SetPipelineState(pairs);
    list->SetComputeRootSignature(table);
    list->SetDescriptorHeaps(1, &gpu);
    list->SetComputeRootDescriptorTable(0, base);
    list->Dispatch(2, 2, 2);
    transition(out, uav, src);
    list->CopyResource(read, out);
    TEST(cs_replay_close, list->Close() == S_OK);
    dev->CopyDescriptorsSimple(1, handle(gpu, 3), handle(cpu, 4), type);
    queue->ExecuteCommandLists(1, streams);
    TEST(cs_null_input, wait_for(queue, done, 2, event) && check(true, false));
    dev->CopyDescriptorsSimple(1, handle(gpu, 4), handle(cpu, 3), type);
    queue->ExecuteCommandLists(1, streams);
    TEST(cs_null_output, wait_for(queue, done, 3, event) && check(true, true));
    words[512] = 177;
    dev->CopyDescriptorsSimple(2, handle(gpu, 3), handle(cpu, 1), type);
    queue->ExecuteCommandLists(1, streams);
    TEST(cs_replay, wait_for(queue, done, 4, event) && check(false, false));

    // Generate a padded stream and its count with the preceding dispatch.
    // Only the addend is indirect. The mask must survive ExecuteIndirect.
    D3D12_INDIRECT_ARGUMENT_DESC args[2] = {};
    args[0].Type = D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT;
    args[0].Constant = {0, 0, 1};
    args[1].Type = D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH;
    D3D12_COMMAND_SIGNATURE_DESC descSig = {20, 2, args};
    ID3D12CommandSignature *sig = nullptr;
    TEST(indirect_validate, dev->CreateCommandSignature(&descSig, root,
         __uuidof(ID3D12CommandSignature), nullptr) == E_UNEXPECTED);
    TEST(indirect_missing_root, dev->CreateCommandSignature(&descSig, nullptr, IID_PPV_ARGS(&sig)) == E_INVALIDARG && !sig);
    descSig.ByteStride = 12;
    TEST(indirect_short, dev->CreateCommandSignature(&descSig, root, IID_PPV_ARGS(&sig)) == E_INVALIDARG && !sig);
    descSig.ByteStride = 17;
    TEST(indirect_stride, dev->CreateCommandSignature(&descSig, root, IID_PPV_ARGS(&sig)) == E_INVALIDARG && !sig);
    descSig.ByteStride = 20;
    args[0].Constant = {0, 2, 1};
    TEST(indirect_range, dev->CreateCommandSignature(&descSig, root, IID_PPV_ARGS(&sig)) == E_INVALIDARG && !sig);
    args[0].Constant = {0, 0, 1};
    TEST(indirect_compute, dev->CreateCommandSignature(&descSig, root, IID_PPV_ARGS(&sig)) == S_OK && sig &&
         identity(sig, __uuidof(ID3D12Pageable)) && parent(sig, dev));
    args[0].Constant.DestOffsetIn32BitValues = 1;
    TEST(indirect_list, pool->Reset() == S_OK && list->Reset(pool, raw) == S_OK);
    list->CopyResource(out, upload);
    list->SetComputeRootSignature(root);
    UINT generate[] = {1, 0};
    list->SetComputeRoot32BitConstants(0, 2, generate, 0);
    list->SetComputeRootShaderResourceView(1, upload->GetGPUVirtualAddress());
    list->SetComputeRootUnorderedAccessView(2, work->GetGPUVirtualAddress());
    list->Dispatch(1, 1, 1);
    transition(work, uav, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT);
    transition(out, dst, uav);
    list->SetComputeRoot32BitConstants(0, 2, k, 0);
    list->SetComputeRootUnorderedAccessView(2, out->GetGPUVirtualAddress());
    list->ExecuteIndirect(sig, 2, work, 12, work, 4);
    list->SetComputeRootUnorderedAccessView(2, out->GetGPUVirtualAddress() + 512);
    list->Dispatch(1, 1, 1);
    transition(out, uav, src);
    list->CopyResource(read, out);
    TEST(indirect_close, list->Close() == S_OK);
    // The generator adds one to every word. Skip the first, empty grid.
    words[3] = 18;
    words[4] = ~0u;
    words[5] = words[6] = 0;
    words[8] = 122;
    words[9] = 1;
    words[10] = words[11] = 0;
    auto generated = [&](UINT count, UINT64 value) {
        words[1] = count - 1;
        queue->ExecuteCommandLists(1, streams);
        if (!wait_for(queue, done, value, event) || dev->GetDeviceRemovedReason() != S_OK) return false;
        for (UINT i = 0; i < 1024; ++i) {
            UINT expected = words[i];
            if (i < 128 && count >= 2) expected = (words[i] + 123) ^ k[1];
            if (i >= 128 && i < 192) expected = words[i - 128] ^ k[1];
            if (observed[i] != expected) return false;
        }
        return true;
    };
    TEST(indirect_generated, generated(7, 5));
    TEST(indirect_empty, generated(0, 6));
    TEST(indirect_replay, generated(1, 7));
    TEST(indirect_drop, sig->Release() == 0);
    TEST(cs_drop, list->Release() == 0 && pool->Release() == 0 && next->Release() == 0 && queue->Release() == 0);
    TEST(cs_direct, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&pool)) == S_OK &&
         dev->CreateCommandList(0, direct, pool, nullptr, IID_PPV_ARGS(&list)) == S_OK);
    list->ClearState(cbv);
    list->SetComputeRootSignature(buffer);
    list->SetComputeRootConstantBufferView(0, c.BufferLocation);
    list->SetComputeRootShaderResourceView(1, upload->GetGPUVirtualAddress() + 16);
    list->SetComputeRootUnorderedAccessView(2, out->GetGPUVirtualAddress() + 16);
    list->SetGraphicsRootSignature(root);
    list->SetGraphicsRoot32BitConstant(0, 0, 0);
    list->Dispatch(4, 1, 1);
    transition(out, uav, src);
    list->CopyBufferRegion(read, 0, out, 16, 1024);
    TEST(cs_direct_close, list->Close() == S_OK);
    streams[0] = list;
    graphics->ExecuteCommandLists(1, streams);
    TEST(cs_direct_done, wait_for(graphics, done, 8, event) && dev->GetDeviceRemovedReason() == S_OK);
    bool ok = true;
    for (UINT i = 0; i < 256; ++i)
        ok &= observed[i] == ((words[i + 4] + words[512]) ^ words[513]);
    TEST(cs_direct_data, ok);

    ID3D12PipelineState *fp = nullptr;
    p.pRootSignature = root;
    p.CS = {draw_float_cs, sizeof(draw_float_cs)};
    TEST(cs_float_shader, dev->CreateComputePipelineState(&p, IID_PPV_ARGS(&fp)) == S_OK && fp);
    UINT64 signal = 8;
    auto transform = [&](UINT scale, UINT bias, UINT x, UINT y, UINT last, UINT end) {
        if (pool->Reset() != S_OK || list->Reset(pool, fp) != S_OK) return false;
        // The last lane is in a short second tile. Keep guards on both sides.
        for (UINT i = 0; i < 1024; ++i)
            words[i] = i == 323 ? last : i >= 4 && i < 323 ? x : (0x12340000 | i);
        list->CopyResource(out, upload);
        transition(out, dst, uav);
        list->SetComputeRootSignature(root);
        UINT controls[] = {scale, bias};
        list->SetComputeRoot32BitConstants(0, 2, controls, 0);
        list->SetComputeRootShaderResourceView(1, upload->GetGPUVirtualAddress() + 16);
        list->SetComputeRootUnorderedAccessView(2, out->GetGPUVirtualAddress() + 16);
        list->Dispatch(5, 1, 1);
        transition(out, uav, src);
        list->CopyResource(read, out);
        if (list->Close() != S_OK) return false;
        graphics->ExecuteCommandLists(1, streams);
        if (!wait_for(graphics, done, ++signal, event) || dev->GetDeviceRemovedReason() != S_OK) return false;
        for (UINT i = 0; i < 1024; ++i) {
            UINT expected = i == 323 ? end : i >= 4 && i < 323 ? y : (0x12340000 | i);
            if (observed[i] != expected) return false;
        }
        return true;
    };
    // (1 + 2^-23) * (1 - 2^-23) rounds to one before subtracting one.
    TEST(cs_float_round, transform(0x3f7ffffe, 0xbf800000, 0x3f800001, 0, 0, 0xc0000000));
    // Flush tiny products to signed zero before scaling them back up.
    TEST(cs_float_zero, transform(0x3f000000, 0x80000000, 0x00800000, 0, 0x80800000, 0x80000000));
    TEST(cs_float_overflow, transform(0x40000000, 0, 0x3f800000, 0x40800000, 0x7f7fffff, 0x7f800000));
    TEST(cs_float_infinity, transform(0x40000000, 0, 0xbf800000, 0xc0800000, 0xff800000, 0xff800000));
    TEST(cs_float_subnormal, transform(0x40000000, 0, 0x40000000, 0x41000000, 0x007fffff, 0));
    TEST(cs_float_recovery, transform(0xbf000000, 0x3fc00000, 0x40000000, 0x3f800000, 0xc0000000, 0x40a00000));
    upload->Unmap(0, &full);
    read->Unmap(0, &empty);
    TEST(cs_cleanup, list->Release() == 0 && pool->Release() == 0 && done->Release() == 0 && gate->Release() == 0 &&
         cpu->Release() == 0 && gpu->Release() == 0 && work->Release() == 0 && out->Release() == 0 &&
         upload->Release() == 0 && read->Release() == 0);
    TEST(cs_float_release, fp->Release() == 0);
    TEST(cs_release, raw->Release() == 0 && pairs->Release() == 0 && cbv->Release() == 0 &&
         root->Release() == 0 && table->Release() == 0 && buffer->Release() == 0);
    return 0;
}
