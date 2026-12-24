// D24S8 is one attachment with two independently addressable subresources.
static_assert(sizeof(D3D12_FEATURE_DATA_FORMAT_INFO) == 8 &&
              offsetof(D3D12_FEATURE_DATA_FORMAT_INFO, PlaneCount) == 4);

template<class Begin, class Draw, class Transition>
static int stencil_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, ID3D12GraphicsCommandList *list,
                         ID3D12CommandAllocator *pool, ID3D12Resource *target, ID3D12Resource *color,
                         ID3D12Fence *done, HANDLE event, GraphicsDesc &p, D3D12_CPU_DESCRIPTOR_HANDLE rt,
                         Begin begin, Draw draw, Transition transition) {
    constexpr auto fmt = DXGI_FORMAT_D24_UNORM_S8_UINT;
    constexpr auto write = D3D12_RESOURCE_STATE_DEPTH_WRITE;
    constexpr auto read = D3D12_RESOURCE_STATE_DEPTH_READ;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto both = D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES;
    constexpr auto dsv = D3D12_DESCRIPTOR_HEAP_TYPE_DSV;
    D3D12_FEATURE_DATA_FORMAT_INFO info = {fmt};
    TEST(ds_planes, dev->CheckFeatureSupport(D3D12_FEATURE_FORMAT_INFO, &info, sizeof(info)) == S_OK &&
         info.PlaneCount == 2);
    D3D12_RESOURCE_DESC z = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 3, 3, 1, 1, fmt,
        {1, 0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL};
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT layout[2] = {};
    UINT rows[2] = {};
    UINT64 pitch[2] = {}, bytes = 0;
    dev->GetCopyableFootprints(&z, 1, 1, 512, layout, rows, pitch, &bytes);
    TEST(ds_single, layout[0].Offset == 512 && layout[0].Footprint.Format == DXGI_FORMAT_R8_TYPELESS &&
         layout[0].Footprint.Width == 3 && layout[0].Footprint.Height == 3 &&
         rows[0] == 3 && pitch[0] == 3 && layout[0].Footprint.RowPitch == 512 && bytes == 1027);
    z.Width = 80;
    z.Height = 64;
    dev->GetCopyableFootprints(&z, 0, 2, 0, layout, rows, pitch, &bytes);
    TEST(ds_layout, layout[0].Offset == 0 && layout[1].Offset == 32768 && bytes == 32768 + 63 * 512 + 80 &&
         layout[0].Footprint.Format == DXGI_FORMAT_R32_TYPELESS &&
         layout[1].Footprint.Format == DXGI_FORMAT_R8_TYPELESS &&
         rows[0] == 64 && rows[1] == 64 && pitch[0] == 320 && pitch[1] == 80 &&
         layout[0].Footprint.RowPitch == 512 && layout[1].Footprint.RowPitch == 512);
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_CLEAR_VALUE clear = {fmt};
    clear.DepthStencil = {.75f, 0x35};
    ID3D12Resource *image = nullptr, *clone = nullptr, *result = nullptr, *upload = nullptr;
    TEST(ds_images, dev->CreateCommittedResource(&heap, heaps, &z, write, &clear,
         IID_PPV_ARGS(&image)) == S_OK && image && image->GetDesc().MipLevels == 1 &&
         dev->CreateCommittedResource(&heap, heaps, &z, dst, nullptr, IID_PPV_ARGS(&clone)) == S_OK);
    auto buf = color->GetDesc();
    buf.Width = bytes;
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    TEST(ds_readback, dev->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr,
         IID_PPV_ARGS(&result)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    TEST(ds_upload, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr,
         IID_PPV_ARGS(&upload)) == S_OK);
    BYTE *data = nullptr;
    D3D12_RANGE empty = {};
    TEST(ds_map, upload->Map(0, &empty, (void **)&data) == S_OK && data);
    for (UINT y = 0; y < 64; ++y)
        for (UINT x = 0; x < 80; ++x) {
            reinterpret_cast<UINT *>(data + 512 * y)[x] = 0x800000;
            data[32768 + 512 * y + x] = x < 40 ? 0x7d : 4;
        }
    upload->Unmap(0, nullptr);
    ID3D12DescriptorHeap *views = nullptr;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {dsv, 3};
    TEST(ds_heap, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)) == S_OK);
    auto writable = views->GetCPUDescriptorHandleForHeapStart(), roZ = writable, roS = writable;
    roZ.ptr += dev->GetDescriptorHandleIncrementSize(dsv);
    roS.ptr += 2 * dev->GetDescriptorHandleIncrementSize(dsv);
    dev->CreateDepthStencilView(image, nullptr, writable);
    D3D12_DEPTH_STENCIL_VIEW_DESC view = {fmt, D3D12_DSV_DIMENSION_TEXTURE2D,
                                         D3D12_DSV_FLAG_READ_ONLY_DEPTH};
    dev->CreateDepthStencilView(image, &view, roZ);
    view.Flags = D3D12_DSV_FLAG_READ_ONLY_STENCIL;
    dev->CreateDepthStencilView(image, &view, roS);

    p.DSVFormat = fmt;
    auto &zs = p.DepthStencilState;
    zs.DepthEnable = zs.StencilEnable = TRUE;
    zs.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    zs.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
    zs.StencilReadMask = 15;
    zs.StencilWriteMask = 0xf0;
    zs.FrontFace = {D3D12_STENCIL_OP_ZERO, D3D12_STENCIL_OP_INVERT, D3D12_STENCIL_OP_REPLACE,
                    D3D12_COMPARISON_FUNC_EQUAL};
    zs.BackFace = zs.FrontFace;
    zs.BackFace.StencilFunc = D3D12_COMPARISON_FUNC_NEVER;
    ID3D12PipelineState *masked = nullptr, *stamp = nullptr, *test = nullptr, *square = nullptr;
    TEST(ds_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&masked)) == S_OK);
    zs.DepthEnable = FALSE;
    zs.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
    zs.StencilWriteMask = 15;
    zs.FrontFace.StencilFunc = D3D12_COMPARISON_FUNC_ALWAYS;
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = 0;
    TEST(ds_stamp, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&stamp)) == S_OK);
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
    zs.DepthEnable = TRUE;
    zs.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    zs.StencilWriteMask = 0;
    zs.StencilReadMask = 255;
    zs.FrontFace = {D3D12_STENCIL_OP_KEEP, D3D12_STENCIL_OP_KEEP, D3D12_STENCIL_OP_KEEP,
                    D3D12_COMPARISON_FUNC_EQUAL};
    zs.BackFace = zs.FrontFace;
    TEST(ds_test, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&test)) == S_OK);
    zs.StencilWriteMask = 255;
    zs.FrontFace = {D3D12_STENCIL_OP_INCR_SAT, D3D12_STENCIL_OP_INVERT, D3D12_STENCIL_OP_REPLACE,
                    D3D12_COMPARISON_FUNC_EQUAL};
    p.PS = {draw_square, sizeof(draw_square)};
    TEST(ds_square, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&square)) == S_OK);

    auto plane = [](ID3D12Resource *image, UINT index) {
        D3D12_TEXTURE_COPY_LOCATION loc = {image, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        loc.SubresourceIndex = index;
        return loc;
    };
    auto footprint = [&](ID3D12Resource *buffer, UINT index) {
        D3D12_TEXTURE_COPY_LOCATION loc = {buffer, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        loc.PlacedFootprint = layout[index];
        return loc;
    };
    auto finish = [&](ID3D12Resource *source, UINT64 signal) {
        for (UINT i = 0; i < 2; ++i) {
            auto from = plane(source, i), to = footprint(result, i);
            list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        }
        transition(target, render, src);
        auto from = plane(target, 0);
        D3D12_TEXTURE_COPY_LOCATION to = {color, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint.Footprint = {DXGI_FORMAT_B8G8R8A8_UNORM, 80, 64, 1, 512};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        transition(target, src, common);
        if (list->Close() != S_OK) return false;
        ID3D12CommandList *lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        return wait_for(queue, done, signal, event) && dev->GetDeviceRemovedReason() == S_OK;
    };
    auto check = [&](bool second) -> bool {
        UINT *colors = nullptr;
        if (result->Map(0, nullptr, (void **)&data) != S_OK || !data) return false;
        if (color->Map(0, nullptr, (void **)&colors) != S_OK || !colors) {
            result->Unmap(0, &empty);
            return false;
        }
        bool rgb = true, depth = true, stencil = true;
        for (UINT y = 0; y < 64; ++y)
            for (UINT x = 0; x < 80; ++x) {
                UINT c = x < 40 ? 0xffff0000 : 0xff0000ff;
                UINT code = x < 40 ? 0x400000 : x < 72 ? 0x800000 : 0xbfffff;
                UINT index = x < 20 ? 0x56 : x < 40 ? 0x59 : x < 72 ? 0xa6 : 0x35;
                if (x < 16 && y >= 11 && y < 23) index = 0x23;
                if (x >= 48 && x < 64 && y >= 7 && y < 59) index = 0x7d;
                if (second) {
                    bool patch = x >= 16 && x < 24 && y < 51;
                    c = patch ? 0xffff0000 : x < 40 ? 0xff00ff00 : 0xff0000ff;
                    code = x >= 40 || patch ? 0x800000 : 0x400000;
                    index = patch ? 0x7d : x < 40 ? 0x82 : 5;
                }
                rgb &= colors[128 * y + x] == c;
                depth &= reinterpret_cast<UINT *>(data + 512 * y)[x] == code;
                stencil &= data[32768 + 512 * y + x] == index;
            }
        result->Unmap(0, &empty);
        color->Unmap(0, &empty);
        d3d9_report(second ? "twelve_ds_cpu_color" : "twelve_ds_color", rgb);
        d3d9_report(second ? "twelve_ds_cpu_z" : "twelve_ds_z", depth);
        d3d9_report(second ? "twelve_ds_cpu_s" : "twelve_ds_s", stencil);
        return rgb && depth && stencil;
    };
    begin(1);
    list->ClearDepthStencilView(writable, D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL,
                                .75f, 0x35, 0, nullptr);
    list->OMSetRenderTargets(1, &rt, TRUE, &writable);
    list->OMSetStencilRef(0xa5);
    draw(masked, {0, 0, 40, 64}, .25f, 1, 0, 0, 1);
    draw(masked, {0, 0, 72, 64}, .5f, 0, 0, 1, 1);
    transition(image, write, read, 0);
    list->OMSetRenderTargets(1, &rt, TRUE, &roZ);
    list->OMSetStencilRef(6);
    draw(stamp, {0, 0, 72, 64}, .25f, 1, 1, 1, 1);
    list->OMSetStencilRef(9);
    draw(stamp, {20, 0, 40, 64}, .25f, 1, 1, 1, 1);
    // Clear stencil on the resident image and again after reading Z.
    // The depth plane is in COPY_SOURCE throughout both clears.
    transition(image, read, src, 0);
    D3D12_RECT rect = {0, 11, 16, 23};
    list->ClearDepthStencilView(roZ, D3D12_CLEAR_FLAG_STENCIL, 1, 0x23, 1, &rect);
    auto a = plane(image, 0), b = plane(clone, 0);
    list->CopyTextureRegion(&b, 0, 0, 0, &a, nullptr);
    rect = {48, 7, 64, 59};
    list->ClearDepthStencilView(roZ, D3D12_CLEAR_FLAG_STENCIL, 1, 0x7d, 1, &rect);
    transition(image, write, src, 1);
    a = plane(image, 1);
    b = plane(clone, 1);
    list->CopyTextureRegion(&b, 0, 0, 0, &a, nullptr);
    transition(clone, dst, src, both);
    TEST(ds_copy, finish(clone, 53));
    TEST(ds_values, check(false));
    TEST(ds_reset, pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK);

    transition(clone, src, dst, both);
    for (UINT i = 0; i < 2; ++i) {
        a = footprint(upload, i);
        b = plane(clone, i);
        list->CopyTextureRegion(&b, 0, 0, 0, &a, nullptr);
    }
    transition(clone, dst, src, both);
    transition(image, src, dst, both);
    list->CopyResource(image, clone);
    transition(image, dst, write, 0);
    transition(image, dst, read, 1);
    begin(1);
    list->OMSetRenderTargets(1, &rt, TRUE, &roS);
    list->OMSetStencilRef(0x7d);
    draw(test, {0, 0, 80, 64}, .25f, 0, 1, 0, 1);
    rect = {16, 0, 24, 51};
    list->ClearDepthStencilView(roS, D3D12_CLEAR_FLAG_DEPTH, .75f, 0, 1, &rect);
    transition(image, read, write, 1);
    list->OMSetRenderTargets(1, &rt, TRUE, &writable);
    // The nonlinear shader consumes the previous color and both planes.
    draw(square, {0, 0, 80, 64}, .5f, 1, 0, 0, 1);
    transition(image, write, src, both);
    TEST(ds_replay, finish(image, 54));
    TEST(ds_restored, check(true));
    TEST(ds_reuse, pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK);
    TEST(ds_retire, masked->Release() == 0 && stamp->Release() == 0 && test->Release() == 0 &&
         square->Release() == 0 && views->Release() == 0 && image->Release() == 0 &&
         clone->Release() == 0 && result->Release() == 0 && upload->Release() == 0);
    return 0;
}
