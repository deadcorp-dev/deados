// DXGI flip presentation through the same public D3D12 command queue
// used for the offscreen transfer tests. No debug layer is required.
static_assert(sizeof(DXGI_SWAP_CHAIN_DESC) == (sizeof(void*) == 8 ? 72 : 60));
static_assert(sizeof(DXGI_SWAP_CHAIN_DESC1) == 48 && offsetof(DXGI_SWAP_CHAIN_DESC1, BufferCount) == 28);
static_assert(sizeof(DXGI_SWAP_CHAIN_FULLSCREEN_DESC) == 20);
static_assert(sizeof(DXGI_PRESENT_PARAMETERS) == (sizeof(void*) == 8 ? 32 : 16));

static int swap_probe(HINSTANCE instance, ID3D12Device *device, ID3D12CommandQueue *queue,
                      ID3D12CommandQueue *copyQueue, ID3D12Fence *done, HANDLE event) {
    auto create = reinterpret_cast<decltype(&CreateDXGIFactory2)>(
        GetProcAddress(GetModuleHandleW(L"dxgi.dll"), "CreateDXGIFactory2"));
    TEST(factory2_export, create);
    IDXGIFactory4 *factory = nullptr;
    TEST(factory4, create(0, IID_PPV_ARGS(&factory)) == S_OK && factory &&
         factory->GetCreationFlags() == 0 && identity(factory, __uuidof(IDXGIFactory2)));
    IDXGIAdapter1 *warp = nullptr, *byId = nullptr;
    TEST(warp_adapter, factory->EnumWarpAdapter(IID_PPV_ARGS(&warp)) == S_OK && warp);
    DXGI_ADAPTER_DESC1 ad = {};
    auto id = device->GetAdapterLuid();
    TEST(warp_luid, warp->GetDesc1(&ad) == S_OK && (ad.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) &&
         ad.AdapterLuid.LowPart == id.LowPart && ad.AdapterLuid.HighPart == id.HighPart);
    TEST(find_luid, factory->EnumAdapterByLuid(id, IID_PPV_ARGS(&byId)) == S_OK && byId &&
         byId->GetDesc1(&ad) == S_OK && ad.AdapterLuid.LowPart == id.LowPart && ad.AdapterLuid.HighPart == id.HighPart);
    byId->Release();
    byId = nullptr;
    LUID missing = {0xffffffff, -1};
    TEST(missing_luid, factory->EnumAdapterByLuid(missing, IID_PPV_ARGS(&byId)) == DXGI_ERROR_NOT_FOUND && !byId);
    warp->Release();
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"DX12Swap";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    auto window = CreateWindowExW(0, cls.lpszClassName, L"Direct3D 12", WS_POPUP | WS_VISIBLE,
                                  200, 200, 80, 64, nullptr, nullptr, instance, nullptr);
    TEST(window, window);
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto bgra = DXGI_FORMAT_B8G8R8A8_UNORM;
    DXGI_SWAP_CHAIN_DESC1 desc = {};
    desc.Format = rgba;
    desc.SampleDesc.Count = 1;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.BufferCount = 1;
    desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    desc.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
    IDXGISwapChain1 *base = nullptr;
    auto make = [&](IUnknown *q) {
        return factory->CreateSwapChainForHwnd(q, window, &desc, nullptr, nullptr, &base);
    };
    TEST(single_buffer, make(queue) == DXGI_ERROR_INVALID_CALL && !base);
    desc.BufferCount = 2;
    TEST(copy_swap, make(copyQueue) == DXGI_ERROR_INVALID_CALL && !base);
    TEST(swap, make(queue) == S_OK && base);
    IDXGISwapChain3 *chain = nullptr;
    TEST(swap3, base->QueryInterface(IID_PPV_ARGS(&chain)) == S_OK && chain &&
         identity(chain, __uuidof(IDXGISwapChain)) && identity(chain, __uuidof(IDXGISwapChain2)));
    base->Release();
    base = nullptr;
    TEST(duplicate, make(queue) == E_ACCESSDENIED && !base);
    IDXGIFactory4 *origin = nullptr;
    TEST(swap_factory, chain->GetParent(IID_PPV_ARGS(&origin)) == S_OK && origin == factory);
    origin->Release();
    ID3D12Device *backDevice = nullptr;
    TEST(swap_device, chain->GetDevice(IID_PPV_ARGS(&backDevice)) == S_OK && backDevice == device);
    backDevice->Release();
    HWND hwnd = nullptr;
    TEST(hwnd, chain->GetHwnd(&hwnd) == S_OK && hwnd == window);
    BOOL fullscreen = TRUE;
    IDXGIOutput *output = nullptr;
    TEST(windowed, chain->GetFullscreenState(&fullscreen, &output) == S_OK && !fullscreen && !output);
    DXGI_SWAP_CHAIN_DESC1 actual;
    TEST(swap_desc1, chain->GetDesc1(&actual) == S_OK && actual.Width == 80 && actual.Height == 64 &&
         actual.BufferCount == 2 && actual.BufferUsage == desc.BufferUsage && actual.Format == rgba &&
         actual.SampleDesc.Count == 1 && actual.SwapEffect == desc.SwapEffect && actual.AlphaMode == desc.AlphaMode);
    DXGI_SWAP_CHAIN_DESC legacy;
    TEST(swap_desc, chain->GetDesc(&legacy) == S_OK && legacy.BufferDesc.Width == 80 &&
         legacy.BufferDesc.Height == 64 && legacy.BufferDesc.Format == rgba &&
         legacy.BufferCount == 2 && legacy.OutputWindow == window && legacy.Windowed);
    DXGI_MODE_ROTATION rotation = {};
    DXGI_SWAP_CHAIN_FULLSCREEN_DESC fs = {};
    UINT count = ~0u;
    TEST(rotation, chain->GetRotation(&rotation) == S_OK && rotation == DXGI_MODE_ROTATION_IDENTITY);
    TEST(full_desc, chain->GetFullscreenDesc(&fs) == S_OK && fs.Windowed &&
         fs.RefreshRate.Numerator == 0 && fs.RefreshRate.Denominator == 1);
    UINT sw = 0, sh = 0;
    TEST(source_size, chain->GetSourceSize(&sw, &sh) == S_OK && sw == 80 && sh == 64);
    UINT colors = 0;
    constexpr auto srgb = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
    TEST(default_color, chain->CheckColorSpaceSupport(srgb, &colors) == S_OK &&
         (colors & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT) && chain->SetColorSpace1(srgb) == S_OK);
    TEST(start_index, chain->GetCurrentBackBufferIndex() == 0);
    ID3D12Resource *buffers[3] = {};
    TEST(bad_buffer, chain->GetBuffer(2, IID_PPV_ARGS(&buffers[2])) == DXGI_ERROR_INVALID_CALL && !buffers[2]);
    TEST(back_pair, chain->GetBuffer(0, IID_PPV_ARGS(&buffers[0])) == S_OK &&
         chain->GetBuffer(1, IID_PPV_ARGS(&buffers[1])) == S_OK &&
         buffers[0] && buffers[1] && buffers[0] != buffers[1] && parent(buffers[1], device));
    auto rd = buffers[0]->GetDesc();
    TEST(back_desc, rd.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && rd.Width == 80 && rd.Height == 64 &&
         rd.MipLevels == 1 && rd.DepthOrArraySize == 1 && rd.Format == rgba && rd.SampleDesc.Count == 1 &&
         rd.Flags == D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET && rd.Layout == D3D12_TEXTURE_LAYOUT_UNKNOWN &&
         rd.Alignment == D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT);
    D3D12_HEAP_PROPERTIES props = {};
    D3D12_HEAP_FLAGS flags = {};
    TEST(display_heap, buffers[0]->GetHeapProperties(&props, &flags) == S_OK &&
         props.Type == D3D12_HEAP_TYPE_DEFAULT && (flags & D3D12_HEAP_FLAG_ALLOW_DISPLAY));
    TEST(held_resize, chain->ResizeBuffers(3, 80, 64, bgra, 0) == DXGI_ERROR_INVALID_CALL);
    TEST(held_preserved, chain->GetDesc1(&actual) == S_OK && actual.BufferCount == 2 && actual.Format == rgba);
    TEST(test_only, chain->Present(0, DXGI_PRESENT_TEST) == S_OK && chain->GetCurrentBackBufferIndex() == 0);

    TEST(test_count, chain->GetLastPresentCount(&count) == S_OK && count == 0);
    ID3D12Resource *staging = nullptr;
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 512 * 64, 1, 1, 1,
        DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    D3D12_HEAP_PROPERTIES cpu = {D3D12_HEAP_TYPE_READBACK};
    TEST(swap_readback, device->CreateCommittedResource(&cpu, heaps, &buf, dst, nullptr,
         IID_PPV_ARGS(&staging)) == S_OK && staging);
    UINT width = 80, height = 64, pitch = 512;
    auto pixels = [&](UINT background, UINT foreground) {
        UINT *p = nullptr;
        D3D12_RANGE empty = {};
        if (staging->Map(0, nullptr, (void **)&p) != S_OK || !p) return false;
        bool good = true;
        for (UINT y = 0; y < height; ++y)
            for (UINT x = 0; x < width; ++x) {
                bool inside = foreground && x >= 16 && x < 64 && y >= 8 && y < 40;
                if (p[pitch / 4 * y + x] != (inside ? foreground : background)) good = false;
            }
        staging->Unmap(0, &empty);
        return good;
    };
    D3D12_DESCRIPTOR_HEAP_DESC hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    ID3D12DescriptorHeap *heap = nullptr;
    ID3D12CommandAllocator *pool = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    TEST(swap_views, device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&heap)) == S_OK &&
         device->CreateCommandAllocator(direct, IID_PPV_ARGS(&pool)) == S_OK &&
         device->CreateCommandList(0, direct, pool, nullptr, IID_PPV_ARGS(&list)) == S_OK && list);
    auto h = heap->GetCPUDescriptorHandleForHeapStart();
    auto draw = [&](ID3D12Resource *target, bool change, float alpha) {
        device->CreateRenderTargetView(target, nullptr, h);
        D3D12_RESOURCE_BARRIER b = {};
        b.Transition = {target, 0, common, D3D12_RESOURCE_STATE_RENDER_TARGET};
        list->ResourceBarrier(1, &b);
        float color[] = {change ? 0.f : 1.f, 0, change ? 1.f : 0.f, 1};
        list->ClearRenderTargetView(h, color, 0, nullptr);
        if (alpha > 0) {
            float green[] = {0, 1, 0, alpha};
            D3D12_RECT rect = {16, 8, 64, 40};
            list->ClearRenderTargetView(h, green, 1, &rect);
        }
        b.Transition = {target, 0, D3D12_RESOURCE_STATE_RENDER_TARGET, src};
        list->ResourceBarrier(1, &b);
        D3D12_TEXTURE_COPY_LOCATION from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION to = {staging, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint.Footprint = {target->GetDesc().Format, width, height, 1, pitch};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        b.Transition = {target, 0, src, common};
        list->ResourceBarrier(1, &b);
        if (list->Close() != S_OK) return false;
        ID3D12CommandList *lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        return device->GetDeviceRemovedReason() == S_OK;
    };
    auto reset = [&] { return pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK; };
    ID3D12Fence *gate = nullptr;
    TEST(flip_wait, device->CreateFence(0, fences, IID_PPV_ARGS(&gate)) == S_OK && queue->Wait(gate, 7) == S_OK);
    TEST(first_clear, draw(buffers[0], false, 0));
    HANDLE thread = CreateThread(nullptr, 0, wake, gate, 0, nullptr);
    TEST(wake_flip, thread);
    TEST(first_present, chain->Present(0, 0) == S_OK && wait_for(queue, done, 10, event));
    TEST(flip_ready, WaitForSingleObject(thread, 5000) == WAIT_OBJECT_0 && CloseHandle(thread));
    gate->Release();
    TEST(first_pixels, pixels(0xff0000ff, 0));
    TEST(next_index, chain->GetCurrentBackBufferIndex() == 1);
    ID3D12Resource *first = nullptr;
    TEST(stable_back, chain->GetBuffer(0, IID_PPV_ARGS(&first)) == S_OK && first == buffers[0]);
    first->Release();
    TEST(second_clear, reset() && draw(buffers[1], true, 1));
    DXGI_PRESENT_PARAMETERS params = {};
    TEST(second_present, chain->Present1(0, 0, &params) == S_OK && wait_for(queue, done, 11, event));
    TEST(second_pixels, pixels(0xffff0000, 0xff00ff00));
    TEST(wrap, chain->GetCurrentBackBufferIndex() == 0);
    TEST(release_backs, reset());
    for (UINT i = 0; i < 2; ++i) buffers[i]->Release();
    TEST(resize, chain->ResizeBuffers(3, 0, 0, bgra, 0) == S_OK);
    TEST(new_desc, chain->GetDesc1(&actual) == S_OK && actual.BufferCount == 3 && actual.Format == bgra &&
         actual.Width == 80 && actual.Height == 64 && chain->GetCurrentBackBufferIndex() == 0);
    for (UINT i = 0; i < 3; ++i) {
        buffers[i] = nullptr;
        TEST(new_buffer, chain->GetBuffer(i, IID_PPV_ARGS(&buffers[i])) == S_OK && buffers[i] &&
             buffers[i]->GetDesc().Format == bgra && buffers[i]->GetDesc().Width == 80);
    }
    TEST(resized_clear, draw(buffers[0], true, 1));
    TEST(present, chain->Present(0, 0) == S_OK && wait_for(queue, done, 12, event));
    TEST(last_count, chain->GetLastPresentCount(&count) == S_OK && count == 3);
    TEST(final_pixels, pixels(0xff0000ff, 0xff00ff00));
    TEST(resized_index, chain->GetCurrentBackBufferIndex() == 1);
    Sleep(800);
    // Check that the old blue remains intact outside the half-alpha rectangle.
    TEST(alpha_clear, reset() && draw(buffers[1], true, 0.5f));
    TEST(alpha_copy, wait_for(queue, done, 13, event) && pixels(0xff0000ff, 0x8000ff00));
    TEST(swap_reset, reset());
    if (graphics_probe(device, queue, chain, buffers, staging, done, event)) return 1;
    if (sample_probe(device, queue, chain, buffers[2], staging, done, event)) return 1;
    if (depth_probe(device, queue, chain, buffers[0], staging, done, event)) return 1;
    for (auto buffer : buffers) buffer->Release();
    staging->Release();

    // Grow the live flip chain beyond the fixed triangle target. Copy
    // and check the whole buffer, including the last row, before release.
    width = 640;
    height = 360;
    pitch = width * 4;
    buf.Width = pitch * height;
    staging = nullptr;
    TEST(large_readback, device->CreateCommittedResource(&cpu, heaps, &buf, dst, nullptr,
         IID_PPV_ARGS(&staging)) == S_OK && staging);
    TEST(large_resize, SetWindowPos(window, nullptr, 0, 0, width, height,
         SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) && chain->ResizeBuffers(0, 0, 0, bgra, 0) == S_OK);
    ID3D12Resource *large = nullptr;
    TEST(large_buffer, chain->GetCurrentBackBufferIndex() == 0 &&
         chain->GetBuffer(0, IID_PPV_ARGS(&large)) == S_OK && large &&
         large->GetDesc().Width == width && large->GetDesc().Height == height);
    TEST(large_clear, draw(large, true, 1));
    TEST(large_present, chain->Present(0, 0) == S_OK && wait_for(queue, done, last_present, event));
    TEST(large_pixels, pixels(0xff0000ff, 0xff00ff00));
    TEST(large_flip, chain->GetCurrentBackBufferIndex() == 1 && device->GetDeviceRemovedReason() == S_OK);
    Sleep(1300);
    TEST(swap_cleanup, list->Release() == 0 && pool->Release() == 0 && heap->Release() == 0);
    large->Release();
    staging->Release();
    TEST(chain_release, chain->Release() == 0);
    legacy.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    IDXGISwapChain *old = nullptr;
    TEST(legacy_flip, factory->CreateSwapChain(queue, &legacy, &old) == S_OK && old);
    TEST(legacy_upgrade, old->QueryInterface(IID_PPV_ARGS(&chain)) == S_OK && chain);
    old->Release();
    UINT masks[2] = {1, 1};
    IUnknown *queues[2] = {queue, queue};
    TEST(resize1, chain->ResizeBuffers1(2, 48, 36, DXGI_FORMAT_UNKNOWN, 0, masks, queues) == S_OK);
    TEST(legacy_size, chain->GetDesc1(&actual) == S_OK && actual.Width == 48 && actual.Height == 36 &&
         actual.Format == rgba && actual.SwapEffect == DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL);
    TEST(legacy_release, chain->Release() == 0);
    factory->Release();
    TEST(destroy, DestroyWindow(window) && UnregisterClassW(cls.lpszClassName, instance));
    return 0;
}
