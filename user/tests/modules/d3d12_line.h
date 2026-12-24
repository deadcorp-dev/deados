// A 1D mip chain, a one-row color/depth pass and a mixed 1D/2D table.
#include "draw_strip_vs.h"
#include "draw_strip_point.h"
#include "draw_strip_linear.h"
#include "draw_strip_mix.h"
#include "draw_strip_table.h"
#include "draw_strip_first.h"
#include "draw_strip_second.h"
#include "draw_strip_both.h"
#include "draw_strip_alias.h"
#include "draw_strip_once.h"
#include "draw_strip_edges.h"
#include "draw_strip_edges_add.h"
#include "draw_strip_info.h"
#include "draw_strip_color.h"

static_assert(D3D12_RESOURCE_DIMENSION_TEXTURE1D == 2);
static_assert(D3D12_RTV_DIMENSION_TEXTURE1D == 2 && D3D12_DSV_DIMENSION_TEXTURE1D == 1);
static_assert(D3D12_SRV_DIMENSION_TEXTURE1D == 2 && sizeof(D3D12_TEX1D_SRV) == 12);
static_assert(offsetof(D3D12_TEX1D_SRV, ResourceMinLODClamp) == 8);
static_assert(offsetof(D3D12_SHADER_RESOURCE_VIEW_DESC, Texture1D) == 16);
static_assert(offsetof(D3D12_RENDER_TARGET_VIEW_DESC, Texture1D) == 8);
static_assert(offsetof(D3D12_DEPTH_STENCIL_VIEW_DESC, Texture1D) == 12);

static int strip_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, HANDLE event) {
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto line = D3D12_RESOURCE_DIMENSION_TEXTURE1D;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto depthWrite = D3D12_RESOURCE_STATE_DEPTH_WRITE;
    constexpr auto pixel = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    constexpr auto views = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    auto stages = pixel | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    D3D12_RESOURCE_DESC tex = {line, 0, 8, 1, 1, 0, rgba, {1,0}, D3D12_TEXTURE_LAYOUT_UNKNOWN};
    auto info = dev->GetResourceAllocationInfo(0, 1, &tex);
    TEST(strip_size, info.SizeInBytes == 65536 && info.Alignment == 65536);
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT fp[4] = {};
    UINT rows[4] = {};
    UINT64 sizes[4] = {}, total = 0;
    dev->GetCopyableFootprints(&tex, 0, 4, 512, fp, rows, sizes, &total);
    bool ok = total == 1540;
    for (UINT i = 0; i < 4; ++i) {
        auto &f = fp[i].Footprint;
        ok &= fp[i].Offset == 512*(1+i) && f.Width == (8u >> i) && f.Height == 1 &&
              f.Depth == 1 && f.RowPitch == 256 && f.Format == rgba &&
              rows[i] == 1 && sizes[i] == (32u >> i);
    }
    TEST(strip_layout, ok);
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    ID3D12Resource *image = nullptr, *copyImage = nullptr, *color = nullptr, *depth = nullptr;
    ID3D12Resource *plane = nullptr, *target = nullptr, *upload = nullptr, *read = nullptr;
    auto make = [&](D3D12_RESOURCE_STATES state, ID3D12Resource **out) {
        return dev->CreateCommittedResource(&heap, heaps, &tex, state, nullptr, IID_PPV_ARGS(out));
    };
    tex.Height = 2;
    TEST(strip_height, make(dst, &image) == E_INVALIDARG && !image);
    tex.Height = 1;
    tex.MipLevels = 5;
    // WARP can accept a chain past the 1x1 tail. Distinguish that
    // observation from rejecting the out-of-range description.
    auto hr = make(dst, &image);
    if (hr == S_OK && image) {
        TEST(strip_extra_level, image->GetDesc().MipLevels == 5 && image->Release() == 0);
        image = nullptr;
    } else {
        TEST(strip_levels, hr == E_INVALIDARG && !image);
    }
    tex.MipLevels = 0;
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    TEST(strip_heap, make(generic, &image) == E_INVALIDARG && !image);
    heap.Type = D3D12_HEAP_TYPE_DEFAULT;
    TEST(strip_create, make(dst, &image) == S_OK && image);
    auto actual = image->GetDesc();
    TEST(strip_desc, actual.Dimension == line && actual.Height == 1 && actual.Width == 8 &&
         actual.MipLevels == 4 && actual.DepthOrArraySize == 1 && !image->GetGPUVirtualAddress());
    tex.MipLevels = 1;
    TEST(strip_copy_resource, make(dst, &copyImage) == S_OK);
    tex.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    TEST(strip_color, make(render, &color) == S_OK);
    tex.Flags = D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
    tex.Format = DXGI_FORMAT_D32_FLOAT;
    TEST(strip_depth, make(depthWrite, &depth) == S_OK);
    tex.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
    tex.Format = rgba;
    tex.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    constexpr UINT height = 23;
    tex.Height = height;
    TEST(strip_target, make(render, &target) == S_OK);
    tex.Width = 2;
    tex.Height = 1;
    tex.MipLevels = 2;
    tex.Flags = D3D12_RESOURCE_FLAG_NONE;
    TEST(strip_plane, make(dst, &plane) == S_OK);
    tex = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 7168, 1, 1, 1,
           DXGI_FORMAT_UNKNOWN, {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    TEST(strip_upload, make(generic, &upload) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    TEST(strip_read, make(dst, &read) == S_OK);
    D3D12_RANGE empty = {};
    UINT *words = nullptr;
    TEST(strip_map, upload->Map(0, &empty, (void **)&words) == S_OK && words);
    constexpr UINT red = 0xff0000fe, green = 0xff00fe00, blue = 0xffff0000;
    const UINT base[] = {red, red, green, green, red, red, green, green};
    const UINT next[] = {blue, green, blue, green};
    for (UINT i = 0; i < 8; ++i) words[128+i] = base[i];
    for (UINT i = 0; i < 4; ++i) words[256+i] = next[i];
    words[0] = blue;
    words[384] = red;
    words[385] = blue;
    words[512] = 0xffffffff;
    upload->Unmap(0, nullptr);

    ID3D12RootSignature *root = nullptr;
    TEST(strip_root, dev->CreateRootSignature(0, draw_strip_table, sizeof(draw_strip_table),
                                             IID_PPV_ARGS(&root)) == S_OK);
    GraphicsDesc p = {};
    p.pRootSignature = root;
    p.VS = {draw_strip_vs, sizeof(draw_strip_vs)};
    p.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
    p.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
    p.RasterizerState.DepthClipEnable = TRUE;
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.SampleDesc.Count = p.NumRenderTargets = 1;
    p.RTVFormats[0] = rgba;
    auto pipeline = [&](const BYTE *ps, SIZE_T length, ID3D12PipelineState **out) {
        p.PS = {ps, length};
        return dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(out));
    };
    ID3D12PipelineState *point = nullptr, *smooth = nullptr, *mix = nullptr, *load = nullptr, *z = nullptr;
    TEST(strip_point, pipeline(draw_strip_point, sizeof(draw_strip_point), &point) == S_OK);
    TEST(strip_linear, pipeline(draw_strip_linear, sizeof(draw_strip_linear), &smooth) == S_OK);
    TEST(strip_mix, pipeline(draw_strip_mix, sizeof(draw_strip_mix), &mix) == S_OK);
    ID3D12PipelineState *first = nullptr, *second = nullptr, *both = nullptr;
    TEST(strip_first, pipeline(draw_strip_first, sizeof(draw_strip_first), &first) == S_OK);
    TEST(strip_second, pipeline(draw_strip_second, sizeof(draw_strip_second), &second) == S_OK);
    TEST(strip_both, pipeline(draw_strip_both, sizeof(draw_strip_both), &both) == S_OK);
    ID3D12PipelineState *alias = nullptr;
    TEST(strip_alias, pipeline(draw_strip_alias, sizeof(draw_strip_alias), &alias) == S_OK);
    ID3D12PipelineState *once = nullptr, *edges = nullptr, *sum = nullptr;
    TEST(strip_once, pipeline(draw_strip_once, sizeof(draw_strip_once), &once) == S_OK);
    TEST(strip_edges, pipeline(draw_strip_edges, sizeof(draw_strip_edges), &edges) == S_OK);
    TEST(strip_sum, pipeline(draw_strip_edges_add, sizeof(draw_strip_edges_add), &sum) == S_OK);
    p.VS = {draw_strip_info, sizeof(draw_strip_info)};
    TEST(strip_vertex, pipeline(draw_strip_color, sizeof(draw_strip_color), &load) == S_OK);
    p.VS = {draw_strip_vs, sizeof(draw_strip_vs)};
    p.DSVFormat = DXGI_FORMAT_D32_FLOAT;
    p.DepthStencilState.DepthEnable = TRUE;
    p.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    p.DepthStencilState.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
    TEST(strip_z, pipeline(draw_strip_point, sizeof(draw_strip_point), &z) == S_OK);

    ID3D12DescriptorHeap *cpu = nullptr, *gpu = nullptr, *rt = nullptr, *ds = nullptr;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {views, 21};
    TEST(strip_cpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&cpu)) == S_OK);
    hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    TEST(strip_gpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&gpu)) == S_OK);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 2};
    TEST(strip_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rt)) == S_OK);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1};
    TEST(strip_dsv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&ds)) == S_OK);
    auto h = rt->GetCPUDescriptorHandleForHeapStart(), other = h;
    other.ptr += dev->GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
    auto dh = ds->GetCPUDescriptorHandleForHeapStart();
    auto old = refs(color), original = refs(image);
    D3D12_RENDER_TARGET_VIEW_DESC r = {rgba, D3D12_RTV_DIMENSION_TEXTURE1D};
    dev->CreateRenderTargetView(color, &r, h);
    dev->CreateRenderTargetView(target, nullptr, other);
    D3D12_DEPTH_STENCIL_VIEW_DESC d = {DXGI_FORMAT_D32_FLOAT, D3D12_DSV_DIMENSION_TEXTURE1D};
    dev->CreateDepthStencilView(depth, &d, dh);
    const UINT step = dev->GetDescriptorHandleIncrementSize(views);
    auto start = cpu->GetCPUDescriptorHandleForHeapStart();
    auto table = gpu->GetGPUDescriptorHandleForHeapStart();
    D3D12_SHADER_RESOURCE_VIEW_DESC srv = {rgba, D3D12_SRV_DIMENSION_TEXTURE1D,
                                           D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
    auto add = [&](UINT index, ID3D12Resource *resource, bool explicitView) {
        dev->CreateShaderResourceView(resource, explicitView ? &srv : nullptr, {start.ptr + step*(3*index+1)});
        dev->CreateShaderResourceView(plane, nullptr, {start.ptr + step*(3*index+2)});
    };
    add(0, image, false);
    srv.Texture1D = {1, UINT_MAX, 0};
    add(1, image, true);
    srv.Texture1D = {0, 1, 0};
    add(2, nullptr, true);
    add(3, copyImage, true);
    add(4, image, false);
    D3D12_SHADER_RESOURCE_VIEW_DESC tail = {rgba, D3D12_SRV_DIMENSION_TEXTURE2D,
                                            D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING};
    tail.Texture2D = {1, 1, 0, 0};
    dev->CreateShaderResourceView(plane, &tail, {start.ptr + step*14});
    // Two views of one chain, then the same views in reverse order.
    // The second view starts at level one and stops before the tail.
    srv.Texture1D = {1, 2, 0};
    const UINT aliases[] = {16, 17, 19, 20};
    for (UINT i : aliases) {
        dev->CreateShaderResourceView(image, i == 17 || i == 19 ? &srv : nullptr, {start.ptr + step*i});
    }
    for (UINT i = 0; i < 7; ++i) {
        auto dest = gpu->GetCPUDescriptorHandleForHeapStart();
        dest.ptr += step*(3*i+1);
        dev->CopyDescriptorsSimple(2, dest, {start.ptr + step*(3*i+1)}, views);
    }
    TEST(strip_weak, refs(color) == old && refs(image) == original && dev->GetDeviceRemovedReason() == S_OK);

    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12CommandAllocator *a = nullptr, *b = nullptr;
    TEST(strip_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&a)) == S_OK &&
         dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&b)) == S_OK &&
         dev->CreateCommandList(0, direct, a, z, IID_PPV_ARGS(&list)) == S_OK);
    auto transition = [&](ID3D12Resource *resource, D3D12_RESOURCE_STATES before,
                          D3D12_RESOURCE_STATES after, UINT sub = D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES) {
        D3D12_RESOURCE_BARRIER barrier = {};
        barrier.Transition = {resource, sub, before, after};
        list->ResourceBarrier(1, &barrier);
    };
    D3D12_TEXTURE_COPY_LOCATION from = {upload, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
    D3D12_TEXTURE_COPY_LOCATION to = {image};
    for (UINT i = 0; i < 4; ++i) {
        from.PlacedFootprint = fp[i];
        to.SubresourceIndex = i;
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    }
    transition(image, dst, stages);
    // The 2D view has a red base level and a blue final mip. The large
    // V gradient selects blue on that view and must not affect the ramp.
    from.PlacedFootprint = {512, {rgba, 2, 1, 1, 256}};
    to = {plane};
    list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    from.PlacedFootprint = {0, {rgba, 1, 1, 1, 256}};
    to.SubresourceIndex = 1;
    list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    transition(plane, dst, pixel);
    list->SetGraphicsRootSignature(root);
    list->SetDescriptorHeaps(1, &gpu);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    const float clear[] = {0, 0, 0, 1};
    list->ClearRenderTargetView(h, clear, 0, nullptr);
    list->ClearDepthStencilView(dh, D3D12_CLEAR_FLAG_DEPTH, 1, 0, 0, nullptr);
    list->OMSetRenderTargets(1, &h, FALSE, &dh);
    D3D12_VIEWPORT viewport = {0, 0, 8, 1, 0, 1};
    list->RSSetViewports(1, &viewport);
    auto row = [&](LONG y, ID3D12PipelineState *state, UINT index, float scale = 1, float shift = 0) {
        D3D12_RECT rect = {0, y, 8, y+1};
        list->RSSetScissorRects(1, &rect);
        list->SetPipelineState(state);
        list->SetGraphicsRootDescriptorTable(0, {table.ptr + step*3*index});
        const float args[] = {scale, 8192, shift, 0};
        list->SetGraphicsRoot32BitConstants(1, 4, args, 0);
        list->DrawInstanced(4, 1, 0, 0);
    };
    row(0, z, 0);
    row(0, z, 0, -1, 1); // Equal depth must reject the reversed ramp.
    list->OMSetRenderTargets(1, &other, FALSE, nullptr);
    transition(color, render, src);
    transition(depth, depthWrite, src);
    list->CopyResource(copyImage, color);
    transition(copyImage, dst, pixel);
    list->ClearRenderTargetView(other, clear, 0, nullptr);
    viewport.Height = height;
    list->RSSetViewports(1, &viewport);
    row(0, point, 0);
    row(1, point, 1);
    row(2, point, 0, 2);
    row(3, smooth, 0, 0, .25f);
    row(4, mix, 0, 2); // Both samplers select mip one.
    row(5, mix, 2);
    row(6, load, 1);
    row(7, point, 3);
    row(9, mix, 3);     // Only the second sampler uses mips.
    row(10, mix, 4, 2); // Only the first sampler uses mips.

    // The constant U pins the ramp to its minimum. The large V
    // gradient pins the plane to its maximum, even on the same draw.
    row(12, first, 0, 0, .0625f);
    row(13, second, 0, 0, .3125f);
    row(14, both, 0, 0, .0625f);

    // A mirror-once lookup reflects negative U and holds the last
    // texel beyond -1. V must still minify the plane outside the edge.
    row(19, once, 0, 0, -.3125f);
    row(20, once, 0, 0, -1.875f);
    // White times transparent black, then the sum at the same U.
    row(21, edges, 0, 0, 2);
    row(22, sum, 0, 0, 2);

    row(15, alias, 5, 0, .4375f);
    row(16, alias, 6, 0, .4375f);

    // Edit two middle texels after the first draws used this image.
    transition(image, stages, dst, 0);
    from.PlacedFootprint = fp[1];
    to = {image};
    D3D12_BOX box = {0, 0, 0, 2, 1, 1};
    list->CopyTextureRegion(&to, 3, 0, 0, &from, &box);
    transition(image, dst, stages, 0);
    row(8, point, 0);
    row(17, alias, 6, 0, .4375f);
    row(18, alias, 5, 0, .4375f);
    transition(target, render, src);
    transition(image, stages, src, 3);
    auto download = [&](ID3D12Resource *resource, UINT sub, UINT offset, DXGI_FORMAT fmt, UINT w, UINT height) {
        D3D12_TEXTURE_COPY_LOCATION out = {read, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        out.PlacedFootprint = {offset, {fmt, w, height, 1, 256}};
        D3D12_TEXTURE_COPY_LOCATION in = {resource};
        in.SubresourceIndex = sub;
        list->CopyTextureRegion(&out, 0, 0, 0, &in, nullptr);
    };
    download(target, 0, 0, rgba, 8, height);
    download(depth, 0, 6144, DXGI_FORMAT_D32_FLOAT, 8, 1);
    download(image, 3, 6656, rgba, 1, 1);
    TEST(strip_close, list->Close() == S_OK);
    ID3D12Fence *gate = nullptr, *done = nullptr;
    TEST(strip_wait, dev->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK &&
         dev->CreateFence(0, fences, IID_PPV_ARGS(&done)) == S_OK && queue->Wait(gate, 1) == S_OK);
    ID3D12CommandList *lists[] = {list};
    queue->ExecuteCommandLists(1, lists);
    TEST(strip_reset, list->Reset(b, nullptr) == S_OK && list->Close() == S_OK);
    TEST(strip_done, gate->Signal(1) == S_OK && wait_for(queue, done, 1, event) &&
         dev->GetDeviceRemovedReason() == S_OK);
    TEST(strip_out, read->Map(0, nullptr, (void **)&words) == S_OK && words);
    auto check = [&](UINT y, auto expected) {
        for (UINT x = 0; x < 8; ++x)
            if (words[64*y+x] != expected(x)) return false;
        return true;
    };
    TEST(strip_full, check(0, [&](UINT x){ return base[x]; }));
    TEST(strip_base, check(1, [&](UINT x){ return next[x/2]; }));
    TEST(strip_minify, check(2, [&](UINT x){ return next[x < 4 ? x : 3]; }));
    TEST(strip_filter, check(3, [](UINT){ return 0xff007f7fu; }));
    auto pair = [&](UINT x){ return next[x < 4 ? x : 3] | blue; };
    TEST(strip_pair, check(4, pair));
    TEST(strip_null, check(5, [&](UINT){ return blue; }));
    TEST(strip_info, check(6, [](UINT){ return 0x0304fe00u; }));
    TEST(strip_render, check(7, [&](UINT x){ return base[x]; }));
    TEST(strip_patch, check(8, [&](UINT x){ return x == 3 || x == 4 ? next[x-3] : base[x]; }));
    TEST(strip_pair_second, check(9, [&](UINT x){ return base[x] | blue; }));
    TEST(strip_pair_first, check(10, pair));
    TEST(strip_scissor, check(11, [](UINT){ return 0xff000000u; }));
    TEST(strip_blend_first, check(12, [](UINT){ return 0xff400000u; }));
    TEST(strip_blend_second, check(13, [](UINT){ return 0xff80fe7fu; }));
    TEST(strip_blend_both, check(14, [](UINT){ return 0xffbf00ffu; }));
    TEST(strip_alias_ranges, check(15, [](UINT){ return 0xff00be00u; }));
    TEST(strip_alias_reversed, check(16, [](UINT){ return 0xff00fd00u; }));
    TEST(strip_alias_edit, check(17, [](UINT){ return 0xff003f00u; }));
    TEST(strip_alias_again, check(18, [](UINT){ return 0xff000000u; }));
    TEST(strip_once_negative, check(19, [](UINT){ return 0xff80fe7fu; }));
    TEST(strip_once_far, check(20, [](UINT){ return 0xff80fe7fu; }));
    TEST(strip_edges_mul, check(21, [](UINT){ return 0u; }));
    TEST(strip_edges_sum, check(22, [](UINT){ return 0xffffffffu; }));
    TEST(strip_depth_values, check(24, [](UINT){ return 0x3f000000u; }));
    TEST(strip_tail, words[1664] == 0xffffffff);
    read->Unmap(0, &empty);
    TEST(strip_drop, list->Release() == 0 && a->Release() == 0 && b->Release() == 0 &&
         gate->Release() == 0 && done->Release() == 0 && point->Release() == 0 && smooth->Release() == 0 &&
         once->Release() == 0 && edges->Release() == 0 && sum->Release() == 0 &&
         alias->Release() == 0 && first->Release() == 0 && second->Release() == 0 && both->Release() == 0 &&
         mix->Release() == 0 && load->Release() == 0 && z->Release() == 0 && root->Release() == 0);
    TEST(strip_release, upload->Release() == 0 && image->Release() == 0 && read->Release() == 0 &&
         color->Release() == 0 && depth->Release() == 0 && copyImage->Release() == 0 &&
         target->Release() == 0 && plane->Release() == 0 && gpu->Release() == 0 && rt->Release() == 0 &&
         ds->Release() == 0 && cpu->Release() == 0);
    return 0;
}
