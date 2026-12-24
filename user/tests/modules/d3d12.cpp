// Freestanding Windows SDK probe. Select the enumerated software adapter
// on both systems and resolve the entry point even on a pre-D3D12 guest.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <dxgi1_4.h>
#include <d3d12.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("twelve_" #name, !!(condition))) return 1; } while (0)
#pragma function(memset)
extern "C" void *memset(void *dst, int value, size_t count) {
    auto p = static_cast<volatile BYTE *>(dst);
    while (count--) *p++ = BYTE(value);
    return dst;
}
static_assert(sizeof(D3D12_COMMAND_QUEUE_DESC) == 16);
static_assert(sizeof(D3D12_COMMAND_SIGNATURE_DESC) == (sizeof(void *) == 8 ? 24 : 16));
static_assert(offsetof(D3D12_COMMAND_SIGNATURE_DESC, NodeMask) == 8 + sizeof(void *));
static_assert(sizeof(D3D12_INDIRECT_ARGUMENT_DESC) == 16 && offsetof(D3D12_INDIRECT_ARGUMENT_DESC, Constant) == 4);
static_assert(sizeof(D3D12_DRAW_ARGUMENTS) == 16 && sizeof(D3D12_DRAW_INDEXED_ARGUMENTS) == 20);
static_assert(sizeof(D3D12_DISPATCH_ARGUMENTS) == 12 && D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT == 0x200);
static_assert(sizeof(D3D12_HEAP_PROPERTIES) == 20);
static_assert(sizeof(D3D12_RESOURCE_DESC) == 56 && offsetof(D3D12_RESOURCE_DESC, Width) == 16);
static_assert(offsetof(D3D12_RESOURCE_DESC, Flags) == 48);
static_assert(sizeof(D3D12_RESOURCE_BARRIER) == (sizeof(void *) == 8 ? 32 : 24));
static_assert(sizeof(D3D12_PLACED_SUBRESOURCE_FOOTPRINT) == 32);
static constexpr auto src = D3D12_RESOURCE_STATE_COPY_SOURCE;
static constexpr auto dst = D3D12_RESOURCE_STATE_COPY_DEST;
static constexpr auto common = D3D12_RESOURCE_STATE_COMMON;
static constexpr auto generic = D3D12_RESOURCE_STATE_GENERIC_READ;
static constexpr auto direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
static constexpr auto copy = D3D12_COMMAND_LIST_TYPE_COPY;
static constexpr auto fences = D3D12_FENCE_FLAG_NONE;
static constexpr UINT64 last_present = 57;
static constexpr auto heaps = D3D12_HEAP_FLAG_NONE;

static bool identity(IUnknown *p, REFIID iid) {
    IUnknown *q = nullptr;
    if (p->QueryInterface(iid, (void **)&q) != S_OK || !q) return false;
    IUnknown *a = nullptr, *b = nullptr;
    bool same = p->QueryInterface(IID_PPV_ARGS(&a)) == S_OK &&
                q->QueryInterface(IID_PPV_ARGS(&b)) == S_OK && a && a == b;
    if (a) a->Release();
    if (b) b->Release();
    q->Release();
    return same;
}
static bool parent(ID3D12DeviceChild *c, ID3D12Device *dev) {
    ID3D12Device *d = nullptr;
    if (c->GetDevice(IID_PPV_ARGS(&d)) != S_OK || !d) return false;
    bool same = d == dev;
    d->Release();
    return same;
}
static ULONG refs(IUnknown *p) {
    p->AddRef();
    return p->Release();
}

static bool wait_for(ID3D12CommandQueue *q, ID3D12Fence *f, UINT64 n, HANDLE event) {
    return f->SetEventOnCompletion(n, event) == S_OK && q->Signal(f, n) == S_OK &&
           WaitForSingleObject(event, 5000) == WAIT_OBJECT_0 && f->GetCompletedValue() == n;
}

static DWORD WINAPI wake(void *arg) {
    Sleep(30);
    return static_cast<ID3D12Fence *>(arg)->Signal(7) == S_OK ? 0 : 1;
}

static_assert(sizeof(D3D12_DESCRIPTOR_HEAP_DESC) == 16);
static_assert(sizeof(D3D12_RENDER_TARGET_VIEW_DESC) == 24);
static_assert(sizeof(D3D12_TEXTURE_COPY_LOCATION) == (sizeof(void *) == 8 ? 48 : 40));
static_assert(offsetof(D3D12_TEXTURE_COPY_LOCATION, PlacedFootprint) == (sizeof(void *) == 8 ? 16 : 8));
static_assert(sizeof(D3D12_BOX) == 24 && sizeof(D3D12_RECT) == 16);
static_assert(sizeof(D3D12_CLEAR_VALUE) == 20);

static int texture_probe(ID3D12Device *device, ID3D12CommandQueue *queue, ID3D12Fence *done, HANDLE event) {
    constexpr auto rtv = D3D12_DESCRIPTOR_HEAP_TYPE_RTV;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto bgra = DXGI_FORMAT_B8G8R8A8_UNORM;
    constexpr auto allow = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {rtv, 3};
    ID3D12DescriptorHeap *views = nullptr;
    TEST(heap_validate, device->CreateDescriptorHeap(&hd, __uuidof(ID3D12DescriptorHeap), nullptr) == S_FALSE);
    hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    TEST(heap_visible, device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)) == E_INVALIDARG && !views);
    hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_NONE;
    TEST(views, device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)) == S_OK && views &&
         identity(views, __uuidof(ID3D12Pageable)) && parent(views, device));
    auto actual = views->GetDesc();
    TEST(views_desc, actual.Type == rtv && actual.NumDescriptors == 3 && !actual.Flags && actual.NodeMask == 1);
    auto h = views->GetCPUDescriptorHandleForHeapStart();
    auto step = device->GetDescriptorHandleIncrementSize(rtv);
    TEST(handles, h.ptr && step && h.ptr == views->GetCPUDescriptorHandleForHeapStart().ptr);
    D3D12_CPU_DESCRIPTOR_HANDLE second = {h.ptr + step}, third = {h.ptr + 2 * step};
    D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 67, 7, 1, 1, rgba,
                               {1,0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, allow};
    auto info = device->GetResourceAllocationInfo(0, 1, &tex);
    TEST(tex_size, info.SizeInBytes == 65536 && info.Alignment == 65536);
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT fp = {};
    UINT rows = 0;
    UINT64 row_size = 0, total = 0;
    device->GetCopyableFootprints(&tex, 0, 1, 512, &fp, &rows, &row_size, &total);
    TEST(tex_footprint, fp.Offset == 512 && fp.Footprint.Width == 67 && fp.Footprint.Height == 7 &&
         fp.Footprint.Depth == 1 && fp.Footprint.RowPitch == 512 && fp.Footprint.Format == rgba &&
         rows == 7 && row_size == 268 && total == 3340);
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    ID3D12Resource *target = nullptr, *patch = nullptr, *blue = nullptr;
    D3D12_CLEAR_VALUE optimized = {rgba, {0, 0, 1, 1}};
    TEST(target, device->CreateCommittedResource(&heap, heaps, &tex, dst, &optimized, IID_PPV_ARGS(&target)) == S_OK && target);
    auto rd = target->GetDesc();
    TEST(tex_desc, rd.Dimension == tex.Dimension && rd.Width == 67 && rd.Height == 7 && rd.Alignment == 65536 &&
         rd.Flags == allow && rd.Format == rgba && !target->GetGPUVirtualAddress());
    D3D12_HEAP_FLAGS hf;
    TEST(tex_heap, target->GetHeapProperties(&heap, &hf) == S_OK && hf == D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES);
    TEST(tex_patch, device->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&patch)) == S_OK && patch);
    tex.Format = bgra;
    TEST(tex_bgra, device->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&blue)) == S_OK && blue);
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 4096, 1, 1, 1, DXGI_FORMAT_UNKNOWN,
                               {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D12_RESOURCE_FLAG_NONE};
    ID3D12Resource *upload = nullptr, *read = nullptr;
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    TEST(tex_upload, device->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK && upload);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    TEST(tex_readback, device->CreateCommittedResource(&heap, heaps, &buf, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK && read);
    void *p = nullptr;
    D3D12_RANGE empty = {};
    TEST(tex_map, upload->Map(0, &empty, &p) == S_OK && p);
    auto pixels = static_cast<UINT *>(p);
    for (UINT y = 0; y < 7; ++y)
        for (UINT x = 0; x < 67; ++x)
            pixels[128 + y * 128 + x] = 0xff120000 | (y << 8) | x;
    upload->Unmap(0, nullptr);

    ID3D12CommandAllocator *pool = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    TEST(tex_list, device->CreateCommandAllocator(direct, IID_PPV_ARGS(&pool)) == S_OK && pool &&
         device->CreateCommandList(0, direct, pool, nullptr, IID_PPV_ARGS(&list)) == S_OK && list);
    D3D12_TEXTURE_COPY_LOCATION from = {upload, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, {fp}};
    D3D12_TEXTURE_COPY_LOCATION to = {read, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, {fp}};
    D3D12_TEXTURE_COPY_LOCATION a = {target}, b = {patch}, c = {blue};
    list->CopyTextureRegion(&a, 0,0,0, &from, nullptr);
    D3D12_RESOURCE_BARRIER barrier = {};
    barrier.Transition = {target, 0, dst, render};
    list->ResourceBarrier(1, &barrier);
    auto n = refs(target);
    device->CreateRenderTargetView(target, nullptr, h);
    device->CopyDescriptorsSimple(1, second, h, rtv);
    D3D12_RENDER_TARGET_VIEW_DESC desc = {rgba, D3D12_RTV_DIMENSION_TEXTURE2D};
    device->CreateRenderTargetView(patch, &desc, h);
    device->CopyDescriptors(1, &third, nullptr, 1, &h, nullptr, rtv);
    TEST(view_refs, refs(target) == n && device->GetDeviceRemovedReason() == S_OK);
    float color[] = {1, 0.5f, 0, 1};
    D3D12_RECT rects[] = {{2,1,13,5}, {62,5,67,7}};
    list->ClearRenderTargetView(second, color, 2, rects);
    color[0] = 0;
    color[1] = color[2] = 1;
    list->ClearRenderTargetView(third, color, 0, nullptr);
    device->CreateRenderTargetView(blue, nullptr, second);
    color[1] = 0;
    list->ClearRenderTargetView(second, color, 0, nullptr);
    TEST(drop_views, views->Release() == 0);
    D3D12_RESOURCE_BARRIER batch[3] = {};
    batch[0].Transition = {target, 0, render, dst};
    batch[1].Transition = {patch, 0, render, src};
    batch[2].Transition = {blue, 0, render, src};
    list->ResourceBarrier(3, batch);
    D3D12_BOX box = {4,2,0, 15,5,1};
    list->CopyTextureRegion(&a, 8,3,0, &b, &box);
    barrier.Transition = {target, 0, dst, src};
    list->ResourceBarrier(1, &barrier);
    list->CopyTextureRegion(&to, 0,0,0, &a, nullptr);
    TEST(tex_close, list->Close() == S_OK);
    ID3D12CommandList *items[] = {list};
    queue->ExecuteCommandLists(1, items);
    TEST(tex_submit, wait_for(queue, done, 8, event) && device->GetDeviceRemovedReason() == S_OK);
    TEST(tex_result, read->Map(0, nullptr, &p) == S_OK && p);
    pixels = static_cast<UINT *>(p);
    bool ok = true;
    for (UINT y = 0; y < 7; ++y) {
        for (UINT x = 0; x < 67; ++x) {
            UINT expected = 0xff120000 | (y << 8) | x;
            if ((x >= 2 && x < 13 && y >= 1 && y < 5) || (x >= 62 && y >= 5)) expected = 0xff0080ff;
            if (x >= 8 && x < 19 && y >= 3 && y < 6) expected = 0xffffff00;
            ok &= pixels[128 + y * 128 + x] == expected;
        }
    }
    TEST(tex_pixels, ok);
    read->Unmap(0, &empty);
    TEST(tex_reset, pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK);
    to.PlacedFootprint.Footprint.Format = bgra;
    list->CopyTextureRegion(&to, 0,0,0, &c, nullptr);
    TEST(bgra_close, list->Close() == S_OK);
    queue->ExecuteCommandLists(1, items);
    TEST(bgra_submit, wait_for(queue, done, 9, event) && device->GetDeviceRemovedReason() == S_OK);
    TEST(bgra_result, read->Map(0, nullptr, &p) == S_OK && p);
    pixels = static_cast<UINT *>(p);
    ok = true;
    for (UINT y = 0; y < 7; ++y)
        for (UINT x = 0; x < 67; ++x) ok &= pixels[128 + y * 128 + x] == 0xff0000ff;
    TEST(bgra_pixels, ok);
    read->Unmap(0, &empty);
    // Copy an asymmetric region between two initialized render targets,
    // then overwrite the complete target. The source change after the
    // second copy must not affect its destination.
    ID3D12Fence *copied = nullptr;
    TEST(copy_setup, device->CreateFence(0, fences, IID_PPV_ARGS(&copied)) == S_OK &&
         device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)) == S_OK);
    h = views->GetCPUDescriptorHandleForHeapStart();
    second.ptr = h.ptr + step;
    device->CreateRenderTargetView(target, nullptr, h);
    device->CreateRenderTargetView(patch, nullptr, second);
    to.PlacedFootprint.Footprint.Format = rgba;
    auto transition = [&](ID3D12Resource *image, D3D12_RESOURCE_STATES before, D3D12_RESOURCE_STATES after) {
        barrier.Transition = {image, 0, before, after};
        list->ResourceBarrier(1, &barrier);
    };
    float red[] = {1, 0, 0, 1}, green[] = {0, 1, 0, 0.5f};
    D3D12_RECT inset = {6, 2, 12, 4};
    for (UINT pass = 0; pass < 2; ++pass) {
        TEST(copy_reset, pool->Reset() == S_OK && list->Reset(pool, nullptr) == S_OK);
        if (!pass) {
            transition(target, src, render);
            transition(patch, src, render);
            list->ClearRenderTargetView(h, red, 0, nullptr);
            list->ClearRenderTargetView(second, green, 1, &inset);
            transition(patch, render, src);
            transition(target, render, dst);
            list->CopyTextureRegion(&a, 8, 3, 0, &b, &box);
        } else {
            transition(target, src, dst);
            list->CopyResource(target, patch);
            transition(patch, src, render);
            list->ClearRenderTargetView(second, red, 0, nullptr);
        }
        transition(target, dst, src);
        list->CopyTextureRegion(&to, 0, 0, 0, &a, nullptr);
        TEST(copy_close, list->Close() == S_OK);
        queue->ExecuteCommandLists(1, items);
        TEST(copy_complete, wait_for(queue, copied, pass + 1, event) &&
             device->GetDeviceRemovedReason() == S_OK && read->Map(0, nullptr, &p) == S_OK);
        pixels = static_cast<UINT *>(p);
        ok = true;
        for (UINT y = 0; y < 7; ++y) {
            for (UINT x = 0; x < 67; ++x) {
                UINT expected = 0xff0000ff;
                if (pass || (x >= 8 && x < 19 && y >= 3 && y < 6)) {
                    UINT u = pass ? x : x - 4, v = pass ? y : y - 1;
                    expected = u >= 6 && u < 12 && v >= 2 && v < 4 ? 0x8000ff00 : 0xffffff00;
                }
                ok &= pixels[128 + y * 128 + x] == expected;
            }
        }
        read->Unmap(0, &empty);
        if (pass) { TEST(copy_whole_color, ok); }
        else { TEST(copy_region_color, ok); }
    }
    TEST(copy_release, copied->Release() == 0 && views->Release() == 0);
    TEST(tex_release, list->Release() == 0 && pool->Release() == 0 && upload->Release() == 0 && read->Release() == 0 &&
         target->Release() == 0 && patch->Release() == 0 && blue->Release() == 0);
    return 0;
}

#include "d3d12_draw.h"
#include "d3d12_sample.h"
#include "d3d12_depth.h"
#include "d3d12_swap.h"
#include "d3d12_outputs.h"
#include "d3d12_constants.h"
#include "d3d12_buffers.h"
#include "d3d12_compute.h"
#include "d3d12_words.h"
#include "d3d12_line.h"

extern "C" int d3d9_probe(HINSTANCE instance) {
    auto lib = LoadLibraryW(L"d3d12.dll");
    auto create = lib ? reinterpret_cast<decltype(&D3D12CreateDevice)>(
        GetProcAddress(lib, "D3D12CreateDevice")) : nullptr;
    TEST(export, create);
    IDXGIFactory1 *factory = nullptr;
    TEST(factory, CreateDXGIFactory1(IID_PPV_ARGS(&factory)) == S_OK && factory);
    IDXGIAdapter1 *adapter = nullptr;
    DXGI_ADAPTER_DESC1 desc;
    for (UINT i = 0; factory->EnumAdapters1(i, &adapter) == S_OK; ++i) {
        if (adapter->GetDesc1(&desc) == S_OK && (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)) break;
        adapter->Release();
        adapter = nullptr;
    }
    TEST(adapter, adapter);
    ID3D12Device *device = nullptr, *again = nullptr;
    const auto level = D3D_FEATURE_LEVEL_11_0;
    TEST(invalid_level, create(adapter, D3D_FEATURE_LEVEL_10_0, __uuidof(ID3D12Device), nullptr) == E_INVALIDARG);
    TEST(validate, create(adapter, level, __uuidof(ID3D12Device), nullptr) == S_FALSE);
    TEST(wrong_iid, create(adapter, level, __uuidof(ID3D12Fence), (void **)&again) == E_NOINTERFACE && !again);
    TEST(device, create(adapter, level, IID_PPV_ARGS(&device)) == S_OK && device);
    TEST(singleton, create(adapter, level, IID_PPV_ARGS(&again)) == S_OK && again == device);
    again->Release();
    TEST(device_unknown, identity(device, __uuidof(IUnknown)));
    TEST(device_object, identity(device, __uuidof(ID3D12Object)));
    const GUID nameKey = {0x4cca5fd8,0x921f,0x42c8,{0x85,0x66,0x70,0xca,0xf2,0xa9,0xb7,0x41}};
    UINT size = 0;
    TEST(name, device->SetName(L"abc") == S_OK && device->GetPrivateData(nameKey, &size, nullptr) == S_OK && size == 8);
    WCHAR name[4] = {L'x',L'x',L'x',L'x'};
    size = 2;
    TEST(short_name, device->GetPrivateData(nameKey, &size, name) == DXGI_ERROR_MORE_DATA && size == 8);
    TEST(read_name, device->GetPrivateData(nameKey, &size, name) == S_OK && size == 8 &&
         name[0] == L'a' && name[1] == L'b' && name[2] == L'c' && !name[3]);
    TEST(erase, device->SetPrivateData(nameKey, 0, nullptr) == S_OK &&
         device->SetPrivateData(nameKey, 0, nullptr) == S_FALSE &&
         device->GetPrivateData(nameKey, &size, name) == DXGI_ERROR_NOT_FOUND && !size);
    auto luid = device->GetAdapterLuid();
    TEST(luid, luid.LowPart == desc.AdapterLuid.LowPart && luid.HighPart == desc.AdapterLuid.HighPart);
    adapter->Release();
    factory->Release();
    TEST(node, device->GetNodeCount() == 1 && device->GetDeviceRemovedReason() == S_OK);
    D3D12_FEATURE_DATA_ARCHITECTURE topology = {};
    constexpr auto arch = D3D12_FEATURE_ARCHITECTURE;
    TEST(short_query, device->CheckFeatureSupport(arch, &topology, sizeof(topology)-1) == E_INVALIDARG);
    TEST(architecture, device->CheckFeatureSupport(arch, &topology, sizeof(topology)) == S_OK &&
         topology.UMA && topology.CacheCoherentUMA && !topology.TileBasedRenderer);
    D3D12_FEATURE_DATA_COMMAND_QUEUE_PRIORITY priority = {copy, 0};
    TEST(priority, device->CheckFeatureSupport(D3D12_FEATURE_COMMAND_QUEUE_PRIORITY, &priority, sizeof(priority)) == S_OK &&
         priority.PriorityForTypeIsSupported);
    D3D12_COMMAND_QUEUE_DESC qd = {};
    ID3D12CommandQueue *queue = nullptr, *other = nullptr;
    TEST(null_queue, device->CreateCommandQueue(&qd, __uuidof(ID3D12CommandQueue), nullptr) == E_UNEXPECTED);
    qd.Type = D3D12_COMMAND_LIST_TYPE_BUNDLE;
    TEST(bundle_queue, device->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)) == E_INVALIDARG);
    qd.Type = direct;
    TEST(queue, device->CreateCommandQueue(&qd, IID_PPV_ARGS(&queue)) == S_OK && queue);
    auto got = queue->GetDesc();
    TEST(queue_desc, got.Type == direct && got.Priority == 0 && got.Flags == 0 && got.NodeMask == 1);
    TEST(queue_iids, parent(queue, device) && identity(queue, __uuidof(ID3D12Pageable)) &&
         identity(queue, __uuidof(ID3D12DeviceChild)));
    qd.Type = copy;
    TEST(copy_queue, device->CreateCommandQueue(&qd, IID_PPV_ARGS(&other)) == S_OK &&
         other && other->GetDesc().Type == copy);
    auto event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    ID3D12Fence *done = nullptr, *go = nullptr;
    constexpr UINT64 initial = 0x100000001ull;
    TEST(null_fence, device->CreateFence(0, fences, __uuidof(ID3D12Fence), nullptr) == S_FALSE);
    TEST(fence, event && device->CreateFence(initial, fences, IID_PPV_ARGS(&done)) == S_OK && done &&
         done->GetCompletedValue() == initial && parent(done, device));
    TEST(event_ready, done->SetEventOnCompletion(initial-1, event) == S_OK &&
         WaitForSingleObject(event, 1000) == WAIT_OBJECT_0);
    TEST(event_pending, done->SetEventOnCompletion(initial+2, event) == S_OK &&
         done->Signal(initial+1) == S_OK && WaitForSingleObject(event, 0) == WAIT_TIMEOUT);
    TEST(event_complete, done->Signal(initial+2) == S_OK && WaitForSingleObject(event, 1000) == WAIT_OBJECT_0 &&
         WaitForSingleObject(event, 0) == WAIT_TIMEOUT);
    TEST(rewind, done->Signal(0) == S_OK && done->GetCompletedValue() == 0);
    TEST(cpu_wait, done->SetEventOnCompletion(0, nullptr) == S_OK);
    TEST(gate, device->CreateFence(0, fences, IID_PPV_ARGS(&go)) == S_OK && go);

    D3D12_RESOURCE_DESC rd = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 301, 1, 1, 1, DXGI_FORMAT_UNKNOWN,
                               {1,0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D12_RESOURCE_FLAG_NONE};
    auto info = device->GetResourceAllocationInfo(0, 1, &rd);
    TEST(allocation, info.SizeInBytes == 65536 && info.Alignment == 65536);
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT fp = {};
    UINT rows = 0;
    UINT64 row_size = 0, total = 0;
    device->GetCopyableFootprints(&rd, 0, 1, 17, &fp, &rows, &row_size, &total);
    TEST(footprint, fp.Offset == 17 && fp.Footprint.Width == 301 && fp.Footprint.Height == 1 &&
         fp.Footprint.Depth == 1 && fp.Footprint.RowPitch == 512 && fp.Footprint.Format == DXGI_FORMAT_UNKNOWN &&
         rows == 1 && row_size == 301 && total == 301);
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_UPLOAD};
    auto validate = [&](D3D12_RESOURCE_STATES state) {
        return device->CreateCommittedResource(&heap, heaps, &rd, state, nullptr, __uuidof(ID3D12Resource), nullptr);
    };
    TEST(validate_buffer, validate(generic) == S_FALSE);
    TEST(upload_state, validate(dst) == E_INVALIDARG);
    rd.Width = 0;
    TEST(empty, validate(generic) == E_INVALIDARG);
    info = device->GetResourceAllocationInfo(0, 1, &rd);
    TEST(bad_info, info.SizeInBytes == ~UINT64(0) && info.Alignment == 65536);
    rd.Width = 301;
    rd.Height = 2;
    TEST(height, validate(generic) == E_INVALIDARG);
    rd.Height = 1;
    ID3D12Resource *upload = nullptr, *local = nullptr, *read = nullptr;
    TEST(upload, device->CreateCommittedResource(&heap, heaps, &rd, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK && upload);
    heap.Type = D3D12_HEAP_TYPE_DEFAULT;
    TEST(local, device->CreateCommittedResource(&heap, heaps, &rd, dst, nullptr, IID_PPV_ARGS(&local)) == S_OK && local);
    heap.Type = D3D12_HEAP_TYPE_READBACK;
    TEST(readback, device->CreateCommittedResource(&heap, heaps, &rd, dst, nullptr, IID_PPV_ARGS(&read)) == S_OK && read);
    TEST(resource_iids, parent(read, device) && identity(local, __uuidof(ID3D12Pageable)));
    auto actual = local->GetDesc();
    TEST(description, actual.Dimension == rd.Dimension && actual.Alignment == 65536 && actual.Width == rd.Width &&
         actual.Height == 1 && actual.DepthOrArraySize == 1 && actual.MipLevels == 1 &&
         actual.Layout == rd.Layout && actual.Flags == 0);
    D3D12_HEAP_FLAGS hf;
    TEST(heap, upload->GetHeapProperties(&heap, &hf) == S_OK && heap.Type == D3D12_HEAP_TYPE_UPLOAD &&
         heap.VisibleNodeMask == 1 && heap.CreationNodeMask == 1 && hf == D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS);
    auto cpuHeap = device->GetCustomHeapProperties(0, D3D12_HEAP_TYPE_READBACK);
    TEST(uma_heap, cpuHeap.Type == D3D12_HEAP_TYPE_CUSTOM && cpuHeap.CPUPageProperty == D3D12_CPU_PAGE_PROPERTY_WRITE_BACK &&
         cpuHeap.MemoryPoolPreference == D3D12_MEMORY_POOL_L0 && cpuHeap.VisibleNodeMask == 1 && cpuHeap.CreationNodeMask == 1);
    auto address = local->GetGPUVirtualAddress();
    TEST(address, address && !(address & 65535) && address != upload->GetGPUVirtualAddress() &&
         address == local->GetGPUVirtualAddress());
    void *p = (void *)1;
    TEST(no_default_map, local->Map(0, nullptr, &p) == E_INVALIDARG && p == (void *)1);
    D3D12_RANGE empty = {};
    TEST(map, upload->Map(0, &empty, &p) == S_OK && p);
    auto bytes = static_cast<BYTE *>(p);
    p = nullptr;
    TEST(nested, upload->Map(0, &empty, &p) == S_OK && p == bytes);
    upload->Unmap(0, &empty);
    for (UINT i = 0; i < 301; ++i) bytes[i] = BYTE(5 + i * 7);

    ID3D12CommandAllocator *pool = nullptr, *cp = nullptr;
    ID3D12GraphicsCommandList *list = nullptr, *cl = nullptr;
    TEST(allocator, device->CreateCommandAllocator(direct, IID_PPV_ARGS(&pool)) == S_OK && pool && parent(pool, device));
    TEST(copy_allocator, device->CreateCommandAllocator(copy, IID_PPV_ARGS(&cp)) == S_OK && cp);
    TEST(list, device->CreateCommandList(0, direct, pool, nullptr, IID_PPV_ARGS(&list)) == S_OK && list);
    TEST(list_type, list->GetType() == direct && identity(list, __uuidof(ID3D12CommandList)) && parent(list, device));
    TEST(pool_busy, pool->Reset() == E_FAIL);
    TEST(list_busy, list->Reset(pool, nullptr) == E_FAIL);
    TEST(copy_list, device->CreateCommandList(0, copy, cp, nullptr, IID_PPV_ARGS(&cl)) == S_OK && cl &&
         cl->GetType() == copy);
    auto n = refs(local);
    list->CopyResource(local, upload);
    D3D12_RESOURCE_BARRIER b = {};
    b.Transition = {local, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, dst, src};
    list->ResourceBarrier(1, &b);
    list->CopyResource(read, local);
    TEST(close, list->Close() == S_OK && refs(local) == n);
    TEST(already_closed, list->Close() == E_FAIL);
    // The copy reads the contents at execution, including a write after Close.
    bytes[57] = 0xee;
    ID3D12CommandList *inputs[] = {list};
    queue->ExecuteCommandLists(1, inputs);
    TEST(submit, wait_for(queue, done, 1, event) && device->GetDeviceRemovedReason() == S_OK);
    D3D12_RANGE all = {0, 301};
    TEST(read_map, read->Map(0, &all, &p) == S_OK && p);
    auto result = static_cast<BYTE *>(p);
    auto original = [](UINT i) { return i == 57 ? BYTE(0xee) : BYTE(5 + i * 7); };
    bool ok = true;
    for (UINT i = 0; i < 301; ++i) ok &= result[i] == original(i);
    TEST(full, ok);
    TEST(pool_reset, pool->Reset() == S_OK);
    TEST(list_reset, list->Reset(pool, nullptr) == S_OK);
    for (UINT i = 0; i < 301; ++i) bytes[i] = BYTE(201 - i);
    // A copy queue promotes the decayed default buffer, then a direct
    // queue waits on its signal and copies a differently offset span.
    cl->CopyBufferRegion(local, 27, upload, 13, 167);
    TEST(close_copy, cl->Close() == S_OK);
    list->CopyBufferRegion(read, 49, local, 27, 167);
    TEST(close_again, list->Close() == S_OK);
    TEST(before_execute, result[49] == original(49) && result[57] == original(57));
    TEST(queue_wait, queue->Wait(go, 5) == S_OK);
    queue->ExecuteCommandLists(1, inputs);
    TEST(blocked, done->SetEventOnCompletion(2, event) == S_OK && queue->Signal(done, 2) == S_OK &&
         WaitForSingleObject(event, 10) == WAIT_TIMEOUT && done->GetCompletedValue() == 1);
    // Reuse a closed list before queued work finishes. Its old allocator
    // stays live until the fence and the earlier command stream must survive.
    ID3D12CommandAllocator *next = nullptr;
    TEST(next_pool, device->CreateCommandAllocator(direct, IID_PPV_ARGS(&next)) == S_OK && next);
    TEST(pending_reset, list->Reset(next, nullptr) == S_OK && list->Close() == S_OK);
    ID3D12CommandList *copy_lists[] = {cl};
    other->ExecuteCommandLists(1, copy_lists);
    TEST(unblock, other->Signal(go, 5) == S_OK && WaitForSingleObject(event, 5000) == WAIT_OBJECT_0);
    TEST(completed, done->GetCompletedValue() == 2 && go->GetCompletedValue() == 5 && device->GetDeviceRemovedReason() == S_OK);
    ok = true;
    for (UINT i = 0; i < 301; ++i) {
        BYTE expected = i >= 49 && i < 216 ? BYTE(201 - (13 + i - 49)) : original(i);
        ok &= result[i] == expected;
    }
    TEST(partial, ok);
    TEST(reset_copy, cp->Reset() == S_OK && cl->Reset(cp, nullptr) == S_OK);
    cl->CopyBufferRegion(read, 0, upload, 11, 61);
    TEST(close_patch, cl->Close() == S_OK);
    other->ExecuteCommandLists(1, copy_lists);
    TEST(patch, wait_for(other, done, 3, event) && result[0] == 190 && result[60] == 130);
    bytes[11] = 73;
    other->ExecuteCommandLists(1, copy_lists);
    TEST(replay, wait_for(other, done, 4, event) && result[0] == 73);
    TEST(queue_after, queue->Wait(done, 4) == S_OK && wait_for(queue, done, 5, event));
    // A group of two lists must not decay the buffer between the
    // producer and consumer. Use an explicit transition in list two.
    ID3D12GraphicsCommandList *second = nullptr;
    TEST(pool_free, pool->Reset() == S_OK && next->Reset() == S_OK);
    TEST(first_record, list->Reset(pool, nullptr) == S_OK);
    list->CopyBufferRegion(local, 124, upload, 6, 79);
    TEST(first_close, list->Close() == S_OK);
    TEST(second_record, device->CreateCommandList(0, direct, next, nullptr, IID_PPV_ARGS(&second)) == S_OK);
    second->ResourceBarrier(1, &b);
    second->CopyBufferRegion(read, 222, local, 124, 79);
    TEST(second_close, second->Close() == S_OK);
    ID3D12CommandList *pair[] = {list, second};
    queue->ExecuteCommandLists(2, pair);
    TEST(two_lists, wait_for(queue, done, 6, event) && device->GetDeviceRemovedReason() == S_OK);
    ok = result[221] == original(221);
    for (UINT i = 0; i < 79; ++i) ok &= result[222+i] == (i == 5 ? BYTE(73) : BYTE(201 - 6 - i));
    TEST(tail, ok && second->Release() == 0);
    // The blocking form must release the scheduler for another thread.
    TEST(cpu_gate, queue->Wait(go, 7) == S_OK && queue->Signal(done, 7) == S_OK);
    HANDLE thread = CreateThread(nullptr, 0, wake, go, 0, nullptr);
    TEST(worker, thread);
    TEST(blocking, done->SetEventOnCompletion(7, nullptr) == S_OK && done->GetCompletedValue() == 7);
    TEST(join, WaitForSingleObject(thread, 5000) == WAIT_OBJECT_0 && CloseHandle(thread));
    upload->Unmap(0, &all);
    read->Unmap(0, &empty);
    TEST(drop_lists, list->Release() == 0 && cl->Release() == 0);
    TEST(drop_pools, pool->Release() == 0 && cp->Release() == 0 && next->Release() == 0);
    TEST(drop_buffers, local->Release() == 0 && read->Release() == 0 && upload->Release() == 0);
    if (compute_probe(device, queue, event)) return 1;
    if (constant_probe(device, queue, event)) return 1;
    if (buffer_probe(device, queue, event)) return 1;
    if (word_probe(device, queue, event)) return 1;
    if (strip_probe(device, queue, event)) return 1;
    if (texture_probe(device, queue, done, event)) return 1;
    if (output_probe(device, queue, event)) return 1;
    if (swap_probe(instance, device, queue, other, done, event)) return 1;
    TEST(drop_queues, queue->Release() == 0 && other->Release() == 0);
    TEST(drop_gate, go->Release() == 0 && CloseHandle(event));
    TEST(survivor, device->Release() > 0 && parent(done, device) && done->GetCompletedValue() == last_present);
    TEST(drop_last, done->Release() == 0);
    TEST(unload, FreeLibrary(lib));
    return 0;
}
