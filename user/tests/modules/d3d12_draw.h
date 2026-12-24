// The root signature and shaders are compiled by the SDK FXC tool.
#include "draw_root.h"
#include "draw_vs.h"
#include "draw_ps.h"
#include "draw_square.h"

using GraphicsDesc = D3D12_GRAPHICS_PIPELINE_STATE_DESC;
static_assert(sizeof(GraphicsDesc) == (sizeof(void*) == 8 ? 656 : 572));
static_assert(offsetof(GraphicsDesc, BlendState) == (sizeof(void*) == 8 ? 120 : 64));
static_assert(offsetof(GraphicsDesc, InputLayout) == (sizeof(void*) == 8 ? 552 : 492));
static_assert(offsetof(GraphicsDesc, RTVFormats) == (sizeof(void*) == 8 ? 580 : 512));
static_assert(offsetof(GraphicsDesc, CachedPSO) == (sizeof(void*) == 8 ? 632 : 560));
static_assert(sizeof(D3D12_VERTEX_BUFFER_VIEW) == 16 && sizeof(D3D12_INDEX_BUFFER_VIEW) == 16);
static_assert(sizeof(D3D12_VIEWPORT) == 24 && sizeof(D3D12_INPUT_ELEMENT_DESC) == sizeof(void*) + 24);

static int graphics_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, IDXGISwapChain3 *chain,
                          ID3D12Resource **buffers, ID3D12Resource *staging,
                          ID3D12Fence *done, HANDLE event) {
    constexpr auto bgra = DXGI_FORMAT_B8G8R8A8_UNORM;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    ID3D12RootSignature *root = nullptr;
    ID3D12Fence *wrong = nullptr;
    TEST(root_invalid, dev->CreateRootSignature(0, draw_root, 24, IID_PPV_ARGS(&root)) == E_INVALIDARG && !root);
    TEST(root_iid, dev->CreateRootSignature(0, draw_root, sizeof(draw_root), IID_PPV_ARGS(&wrong)) == E_NOINTERFACE && !wrong);
    TEST(root_validate, dev->CreateRootSignature(0, draw_root, sizeof(draw_root),
         __uuidof(ID3D12RootSignature), nullptr) == S_FALSE);
    TEST(root, dev->CreateRootSignature(0, draw_root, sizeof(draw_root), IID_PPV_ARGS(&root)) == S_OK &&
         root && parent(root, dev) && identity(root, __uuidof(ID3D12DeviceChild)));
    ID3D12Pageable *other = nullptr;
    TEST(root_child, root->QueryInterface(IID_PPV_ARGS(&other)) == E_NOINTERFACE && !other);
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
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.NumRenderTargets = 1;
    p.RTVFormats[0] = bgra;
    p.SampleDesc.Count = 1;
    ID3D12PipelineState *linear = nullptr, *square = nullptr;
    TEST(pipeline_iid, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&wrong)) == E_NOINTERFACE && !wrong);
    TEST(pipeline_validate, dev->CreateGraphicsPipelineState(&p, __uuidof(ID3D12PipelineState), nullptr) == S_FALSE);
    TEST(pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&linear)) == S_OK && linear &&
         parent(linear, dev) && identity(linear, __uuidof(ID3D12Pageable)));
    p.PS = {draw_square, sizeof(draw_square)};
    TEST(second_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&square)) == S_OK && square);
    attrs[0].AlignedByteOffset = 128; // the pipeline owns its compiled layout
    ID3D12Resource *upload = nullptr;
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 256, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_UPLOAD};
    TEST(stream, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK);
    BYTE *data = nullptr;
    D3D12_RANGE empty = {};
    TEST(stream_map, upload->Map(0, &empty, (void **)&data) == S_OK && data);
    auto xy = reinterpret_cast<float *>(data + 16);
    xy[2] = xy[6] = -1;
    xy[4] = xy[8] = 1;
    xy[3] = xy[5] = 1;
    xy[7] = xy[9] = -1;
    auto colors = reinterpret_cast<UINT *>(data + 64);
    colors[0] = 0xff0000ff;
    colors[1] = colors[2] = 0xff008080;
    auto indices = reinterpret_cast<WORD *>(data + 96);
    indices[0] = 0;
    indices[1] = 2;
    indices[2] = 1;
    indices[3] = 3;
    auto addr = upload->GetGPUVirtualAddress();
    D3D12_DESCRIPTOR_HEAP_DESC hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    ID3D12DescriptorHeap *views = nullptr;
    ID3D12CommandAllocator *a = nullptr, *b = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    TEST(draw_list, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&a)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&b)) == S_OK &&
         dev->CreateCommandList(0, direct, a, square, IID_PPV_ARGS(&list)) == S_OK);
    auto h = views->GetCPUDescriptorHandleForHeapStart();
    ID3D12CommandSignature *draw = nullptr, *indexed = nullptr;
    auto record = [&](ID3D12Resource *target, bool opaque, bool indirect = false) {
        dev->CreateRenderTargetView(target, nullptr, h);
        D3D12_RESOURCE_BARRIER barrier = {};
        barrier.Transition = {target, 0, common, render};
        list->ResourceBarrier(1, &barrier);
        float blue[] = {0, 0, 1, 1};
        list->ClearRenderTargetView(h, blue, 0, nullptr);
        list->OMSetRenderTargets(1, &h, FALSE, nullptr);
        list->SetGraphicsRootSignature(root);
        float values[] = {.75f, .5f, 0, .25f, 1, 0, 1, opaque ? 1.f : .5f};
        list->SetGraphicsRoot32BitConstants(0, 8, values, 0);
        D3D12_VIEWPORT viewport = {8, 0, 64, 64, 0, 1};
        D3D12_RECT rect = {20, 12, 60, 37};
        list->RSSetViewports(1, &viewport);
        list->RSSetScissorRects(1, &rect);
        list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        D3D12_VERTEX_BUFFER_VIEW streams[] = {{addr + 16, 40, 8}, {addr + 64, 12, 4}};
        D3D12_INDEX_BUFFER_VIEW ib = {addr + 96, 8, DXGI_FORMAT_R16_UINT};
        list->IASetVertexBuffers(0, 2, streams);
        if (indirect) ib.BufferLocation += 8;
        list->IASetIndexBuffer(&ib);
        if (opaque) list->SetPipelineState(linear);
        if (indirect) {
            list->ExecuteIndirect(draw, 2, upload, 116, upload, 112);
            list->ExecuteIndirect(indexed, 1, upload, 160, nullptr, 0);
        } else {
            list->DrawInstanced(3, 1, 1, 1);
            list->SetGraphicsRoot32BitConstant(0, 0, 4);
            list->SetGraphicsRoot32BitConstant(0, 0x3f800000, 5);
            list->DrawIndexedInstanced(3, 1, 1, 1, 2);
        }
        // Recycle the descriptor after recording both draws.
        dev->CreateRenderTargetView(buffers[0], nullptr, h);
        barrier.Transition = {target, 0, render, src};
        list->ResourceBarrier(1, &barrier);
        D3D12_TEXTURE_COPY_LOCATION from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION to = {staging, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint.Footprint = {bgra, 80, 64, 1, 512};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        barrier.Transition = {target, 0, src, common};
        list->ResourceBarrier(1, &barrier);
        return list->Close() == S_OK;
    };
    auto pixels = [&](UINT first, UINT second) {
        UINT *p = nullptr;
        if (staging->Map(0, nullptr, (void **)&p) != S_OK || !p) return false;
        bool ok = true;
        for (int y = 0; y < 64; ++y)
            for (int x = 0; x < 80; ++x) {
                UINT expected = 0xff0000ff;
                if (x >= 20 && x < 60 && y >= 12 && y < 37) {
                    // Pixel centers with respect to the unclipped 48 by 32 quad.
                    bool upper = (2 * x - 31) * 2 + (2 * y - 15) * 3 < 192;
                    expected = upper ? first : second;
                }
                if (p[128 * y + x] != expected) ok = false;
            }
        staging->Unmap(0, &empty);
        return ok;
    };
    TEST(square_record, record(buffers[1], false));
    ID3D12CommandList *lists[] = {list};
    queue->ExecuteCommandLists(1, lists);
    TEST(square_done, wait_for(queue, done, 14, event) && dev->GetDeviceRemovedReason() == S_OK);
    TEST(square_pixels, pixels(0x80400000, 0x80004000));
    TEST(reuse, a->Reset() == S_OK && list->Reset(a, square) == S_OK && record(buffers[1], true));
    // The recorded buffer views must see edits made before submission.
    colors[1] = 0xff0000ff;
    colors[2] = 0xff00ff00;
    upload->Unmap(0, nullptr);
    ID3D12Fence *gate = nullptr;
    TEST(draw_gate, dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK && queue->Wait(gate, 1) == S_OK);
    queue->ExecuteCommandLists(1, lists);
    TEST(draw_reset, list->Reset(b, linear) == S_OK && list->Close() == S_OK);
    TEST(draw_resume, gate->Signal(1) == S_OK && wait_for(queue, done, 15, event));
    TEST(draw_pixels, pixels(0xffff0000, 0xff00ff00));
    TEST(draw_present, chain->Present(0, 0) == S_OK && wait_for(queue, done, 16, event));
    TEST(draw_index, chain->GetCurrentBackBufferIndex() == 2 && dev->GetDeviceRemovedReason() == S_OK);
    Sleep(1300);
    D3D12_INDIRECT_ARGUMENT_DESC args[2] = {};
    args[1].Type = D3D12_INDIRECT_ARGUMENT_TYPE_DRAW;
    D3D12_COMMAND_SIGNATURE_DESC descSig = {20, 1, args + 1};
    TEST(indirect_draw, dev->CreateCommandSignature(&descSig, nullptr, IID_PPV_ARGS(&draw)) == S_OK && draw);
    args[0].Type = D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT;
    args[0].Constant = {0, 4, 2};
    args[1].Type = D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED;
    descSig = {28, 2, args};
    TEST(indirect_indexed, dev->CreateCommandSignature(&descSig, root, IID_PPV_ARGS(&indexed)) == S_OK && indexed);
    TEST(indirect_record, a->Reset() == S_OK && list->Reset(a, linear) == S_OK && record(buffers[2], true, true));
    TEST(indirect_map, upload->Map(0, &empty, (void **)&data) == S_OK && data);
    // Start at index one, with base vertex -1 instead of +1.
    indices = reinterpret_cast<WORD *>(data + 104);
    indices[1] = 4;
    indices[2] = 3;
    indices[3] = 5;
    UINT *count = reinterpret_cast<UINT *>(data + 112);
    *count = 3;
    *reinterpret_cast<D3D12_DRAW_ARGUMENTS *>(data + 116) = {3, 0, 1, 1};
    *reinterpret_cast<D3D12_DRAW_ARGUMENTS *>(data + 136) = {3, 1, 1, 1};
    count[12] = 0;
    count[13] = 0x3f800000;
    *reinterpret_cast<D3D12_DRAW_INDEXED_ARGUMENTS *>(data + 168) = {3, 1, 1, -1, 2};
    queue->ExecuteCommandLists(1, lists);
    TEST(indirect_pixels, wait_for(queue, gate, 2, event) && pixels(0xffff0000, 0xff00ff00));
    *count = 1;
    upload->Unmap(0, nullptr);
    queue->ExecuteCommandLists(1, lists);
    TEST(indirect_count, wait_for(queue, gate, 3, event) && pixels(0xff0000ff, 0xff00ff00) &&
         dev->GetDeviceRemovedReason() == S_OK);
    TEST(indirect_release, indexed->Release() == 0 && draw->Release() == 0);
    TEST(draw_drop, list->Release() == 0 && a->Release() == 0 && b->Release() == 0 &&
         gate->Release() == 0 && views->Release() == 0 && upload->Release() == 0);
    TEST(drop_programs, linear->Release() == 0 && square->Release() == 0 && root->Release() == 0);
    return 0;
}
