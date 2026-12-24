// Standalone x86 HAL probe. Legacy MinGW-w64 declarations with MSVC and the Windows SDK.
#include <windows.h>
#ifndef WINBOOL
#define WINBOOL BOOL
#endif
#ifndef __MSABI_LONG
#define __MSABI_LONG(n) n##L
#endif
#define __i386__
#include <d3d8.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("eight_" #name, !!(condition))) return 1; } while (0)

#include "d3d_stages.h"
#include "d3d_spot.h"

static_assert(sizeof(D3DPRESENT_PARAMETERS) == 52 && offsetof(D3DPRESENT_PARAMETERS, hDeviceWindow) == 24);
static_assert(sizeof(D3DSURFACE_DESC) == 32 && offsetof(D3DSURFACE_DESC, Size) == 16);
static_assert(sizeof(D3DADAPTER_IDENTIFIER8) == 1068 && offsetof(D3DADAPTER_IDENTIFIER8, DeviceIdentifier) == 1048);
static_assert(sizeof(D3DCAPS8) == 212 && offsetof(D3DCAPS8, MaxPixelShaderValue) == 208);

static constexpr D3DFORMAT format = D3DFMT_X8R8G8B8;
static constexpr DWORD foreground = 0xffe83416, background = 0xff102f58;
static constexpr DWORD colors[] = {0xff1762ce, 0xffa32245, 0xff398a30, 0xffddaa00};

static bool pixels(IDirect3DDevice8 *device, IDirect3DSurface8 *source, bool texture, DWORD clear = 0, bool mirror = false) {
    UINT w = texture ? 64 : 80, h = texture ? 48 : 64;
    IDirect3DSurface8 *copy = nullptr;
    if (device->CreateImageSurface(w, h, format, &copy) != D3D_OK) return false;
    D3DSURFACE_DESC desc = {};
    D3DLOCKED_RECT lock = {};
    bool ok = copy->GetDesc(&desc) == D3D_OK && desc.Pool == D3DPOOL_SYSTEMMEM && desc.Size == 4*w*h &&
              device->CopyRects(source, nullptr, 0, copy, nullptr) == D3D_OK &&
              copy->LockRect(&lock, nullptr, D3DLOCK_READONLY) == D3D_OK;
    if (ok) {
        for (UINT y = 0; y < h; ++y) {
            auto line = static_cast<const BYTE *>(lock.pBits) + y * lock.Pitch;
            for (UINT x = 0; x < w; ++x) {
                bool inside = x >= 8 && x < 40 && y >= 8 && y < 32;
                UINT index = (y >= 24) * 2 + (x >= 32);
                DWORD expected = texture ? colors[mirror ? 3 - index : index] : inside ? foreground : background;
                if (clear) expected = clear;
                ok &= ((reinterpret_cast<const DWORD *>(line)[x] ^ expected) & 0xffffff) == 0;
            }
        }
        ok &= copy->UnlockRect() == D3D_OK;
    }
    IDirect3DSurface8 *part = nullptr;
    if (texture && !clear && !mirror && ok) {
        ok = device->CreateImageSurface(w, h, format, &part) == D3D_OK &&
             device->CopyRects(copy, nullptr, 0, part, nullptr) == D3D_OK;
    }
    RECT area = {0, 0, 2, 2};
    POINT point = {45, 35};
    if (texture && !clear && !mirror && ok) {
        ok = device->CopyRects(part, &area, 1, copy, &point) == D3D_OK &&
             copy->LockRect(&lock, nullptr, D3DLOCK_READONLY) == D3D_OK;
        if (ok) {
            auto line = reinterpret_cast<const DWORD *>(static_cast<const BYTE *>(lock.pBits) + 35*lock.Pitch);
            ok = !(((line[44] ^ colors[3]) | (line[45] ^ colors[0]) | (line[47] ^ colors[3])) & 0xffffff);
            ok &= copy->UnlockRect() == D3D_OK;
        }
    }
    if (part) part->Release();
    return copy->Release() == 0 && ok;
}

extern "C" int d3d9_probe(HINSTANCE instance) {
    auto dll = LoadLibraryW(L"d3d8.dll");
    TEST(library, dll);
    auto create = reinterpret_cast<decltype(Direct3DCreate8) *>(GetProcAddress(dll, "Direct3DCreate8"));
    TEST(ordinal, create && reinterpret_cast<FARPROC>(create) == GetProcAddress(dll, MAKEINTRESOURCEA(5)));
    TEST(version, !create(0) && !create(219) && !create(320));
    auto old = create(120);
    TEST(legacy, old && old->Release() == 0);
    auto api = create(D3D_SDK_VERSION);
    TEST(factory, api && api->GetAdapterCount() && api->GetAdapterMonitor(0));
    IDirect3D8 *parent = nullptr;
    TEST(identity, api->QueryInterface(__uuidof(IDirect3D8), (void **)&parent) == S_OK && parent == api);
    parent->Release();
    D3DADAPTER_IDENTIFIER8 adapter;
    TEST(identifier, api->GetAdapterIdentifier(0, 0, &adapter) == D3D_OK &&
                     adapter.Description[0] && adapter.Driver[0]);
    D3DDISPLAYMODE mode = {};
    UINT modes = api->GetAdapterModeCount(0);
    TEST(enumerate, modes && api->EnumAdapterModes(0, modes - 1, &mode) == D3D_OK && mode.Width && mode.Height);
    TEST(index, api->EnumAdapterModes(0, modes, &mode) == D3DERR_INVALIDCALL);
    TEST(mode, api->GetAdapterDisplayMode(0, &mode) == D3D_OK && mode.Width && mode.Height);
    TEST(type, api->CheckDeviceType(0, D3DDEVTYPE_HAL, mode.Format, format, TRUE) == D3D_OK);
    TEST(unknown, api->CheckDeviceType(0, D3DDEVTYPE_HAL, mode.Format, D3DFMT_UNKNOWN, TRUE) == D3DERR_INVALIDCALL);
    TEST(samples, api->CheckDeviceMultiSampleType(0, D3DDEVTYPE_HAL, format, TRUE, D3DMULTISAMPLE_NONE) == D3D_OK);
    D3DCAPS8 caps;
    TEST(caps, api->GetDeviceCaps(0, D3DDEVTYPE_HAL, &caps) == D3D_OK && caps.MaxTextureWidth >= 2 &&
               caps.MaxStreams && (caps.Caps2 & D3DCAPS2_CANRENDERWINDOWED));
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"EightWindow";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    HWND window = CreateWindowExW(0, cls.lpszClassName, L"Direct3D 8", WS_POPUP | WS_VISIBLE,
                                  200, 200, 80, 64, nullptr, nullptr, instance, nullptr);
    TEST(window, window);
    D3DPRESENT_PARAMETERS pp = {};
    pp.BackBufferWidth = 64;
    pp.BackBufferHeight = 48;
    pp.hDeviceWindow = window;
    pp.Windowed = TRUE;
    pp.SwapEffect = D3DSWAPEFFECT_DISCARD;
    constexpr DWORD flags = D3DCREATE_HARDWARE_VERTEXPROCESSING;
    IDirect3DDevice8 *dev = nullptr;
    TEST(no_format, api->CreateDevice(0, D3DDEVTYPE_HAL, window, flags, &pp, &dev) == D3DERR_INVALIDCALL);
    pp.BackBufferFormat = format;
    pp.FullScreen_PresentationInterval = D3DPRESENT_INTERVAL_IMMEDIATE;
    TEST(interval, api->CreateDevice(0, D3DDEVTYPE_HAL, window, flags, &pp, &dev) == D3DERR_INVALIDCALL);
    pp.FullScreen_PresentationInterval = 0;
    pp.BackBufferCount = 0;
    TEST(device, api->CreateDevice(0, D3DDEVTYPE_HAL, window, flags, &pp, &dev) == D3D_OK &&
                 dev && pp.BackBufferCount == 1 && dev->TestCooperativeLevel() == D3D_OK);
    D3DDEVICE_CREATION_PARAMETERS creation = {};
    TEST(creation, dev->GetCreationParameters(&creation) == D3D_OK && creation.hFocusWindow == window &&
                   creation.DeviceType == D3DDEVTYPE_HAL && creation.BehaviorFlags == flags);
    TEST(parent, dev->GetDirect3D(&parent) == D3D_OK && parent == api);
    parent->Release();
    IDirect3DDevice8 *owner = nullptr;
    TEST(device_id, dev->QueryInterface(__uuidof(IDirect3DDevice8), (void **)&owner) == S_OK && owner == dev);
    owner->Release();
    TEST(device_caps, dev->GetDeviceCaps(&caps) == D3D_OK && caps.DeviceType == D3DDEVTYPE_HAL && caps.MaxStreams);
    IDirect3DSurface8 *back = nullptr, *rt = nullptr, *depth = nullptr;
    TEST(back, dev->GetBackBuffer(0, D3DBACKBUFFER_TYPE_MONO, &back) == D3D_OK && back);
    TEST(back_owner, back->GetDevice(&owner) == S_OK && owner == dev);
    owner->Release();
    TEST(container, back->GetContainer(__uuidof(IDirect3DDevice8), (void **)&owner) == S_OK && owner == dev);
    owner->Release();
    void *other = nullptr;
    TEST(no_chain, back->GetContainer(__uuidof(IDirect3DSwapChain8), &other) == E_NOINTERFACE);
    TEST(no_resource, back->QueryInterface(__uuidof(IDirect3DResource8), &other) == E_NOINTERFACE);
    IDirect3DSurface8 *identity = nullptr;
    TEST(surface_id, back->QueryInterface(__uuidof(IDirect3DSurface8), (void **)&identity) == S_OK && identity == back);
    identity->Release();
    D3DSURFACE_DESC desc = {};
    DWORD value = ~0u;
    TEST(default_fvf, dev->GetVertexShader(&value) == D3D_OK && !value);
    if (!spotlights(dev, [&](DWORD rgb) { return pixels(dev, back, true, rgb); })) return 1;
    TEST(back_desc, back->GetDesc(&desc) == D3D_OK && !desc.Size && desc.Width == 64 &&
                    desc.Height == 48 && desc.Type == D3DRTYPE_SURFACE && desc.Pool == D3DPOOL_DEFAULT);
    TEST(no_depth, dev->GetDepthStencilSurface(&depth) == D3DERR_NOTFOUND);
    TEST(target, dev->CreateRenderTarget(32, 24, format, D3DMULTISAMPLE_NONE, FALSE, &rt) == D3D_OK);
    TEST(depth, dev->CreateDepthStencilSurface(32, 24, D3DFMT_D16, D3DMULTISAMPLE_NONE, &depth) == D3D_OK);
    TEST(depth_desc, depth->GetDesc(&desc) == D3D_OK && desc.Format == D3DFMT_D16 &&
                     desc.Usage == D3DUSAGE_DEPTHSTENCIL && !desc.Size);
    TEST(bind, dev->SetRenderTarget(rt, depth) == D3D_OK);
    D3DVIEWPORT8 vp = {};
    TEST(viewport, dev->GetViewport(&vp) == D3D_OK && vp.Width == 32 && vp.Height == 24);
    IDirect3DSurface8 *current = nullptr;
    TEST(depth_bound, dev->GetDepthStencilSurface(&current) == D3D_OK && current == depth);
    current->Release();
    TEST(unbind, dev->SetRenderTarget(nullptr, nullptr) == D3D_OK &&
                 dev->GetDepthStencilSurface(&current) == D3DERR_NOTFOUND &&
                 dev->GetRenderTarget(&current) == D3D_OK && current == rt);
    current->Release();
    TEST(restore, dev->SetRenderTarget(back, nullptr) == D3D_OK && rt->Release() == 0 && depth->Release() == 0);

    IDirect3DTexture8 *tex = nullptr;
    TEST(texture, dev->CreateTexture(2, 2, 0, 0, D3DFMT_A8R8G8B8, D3DPOOL_MANAGED, &tex) == D3D_OK &&
                  tex->GetLevelCount() == 2 && tex->GetType() == D3DRTYPE_TEXTURE);
    IDirect3DBaseTexture8 *base_texture = nullptr;
    TEST(texture_id, tex->QueryInterface(__uuidof(IDirect3DBaseTexture8), (void **)&base_texture) == S_OK &&
                     base_texture == tex);
    base_texture->Release();
    TEST(mip, tex->GetLevelDesc(1, &desc) == D3D_OK && desc.Width == 1 && desc.Height == 1 &&
              desc.Size == 4 && desc.Type == D3DRTYPE_SURFACE && desc.Pool == D3DPOOL_MANAGED);
    TEST(mip_range, tex->GetLevelDesc(2, &desc) == D3DERR_INVALIDCALL);
    TEST(level, tex->GetSurfaceLevel(0, &current) == D3D_OK && current->GetDesc(&desc) == D3D_OK && desc.Size == 16);
    IDirect3DTexture8 *same = nullptr;
    TEST(tex_owner, current->GetContainer(__uuidof(IDirect3DTexture8), (void **)&same) == S_OK && same == tex);
    same->Release();
    current->Release();
    D3DLOCKED_RECT lock = {};
    TEST(lock, tex->LockRect(0, &lock, nullptr, 0) == D3D_OK && lock.Pitch >= 8);
    for (int i = 0; i < 4; ++i)
        reinterpret_cast<DWORD *>(static_cast<BYTE *>(lock.pBits) + (i/2)*lock.Pitch)[i%2] = colors[i];
    TEST(unlock, tex->UnlockRect(0) == D3D_OK);
    constexpr DWORD tail = 0xff27be91;
    TEST(mip_lock, tex->LockRect(1, &lock, nullptr, 0) == D3D_OK && lock.Pitch >= 4);
    *static_cast<DWORD *>(lock.pBits) = tail;
    TEST(mip_unlock, tex->UnlockRect(1) == D3D_OK);
    TEST(sampler, dev->SetTexture(0, tex) == D3D_OK &&
                  dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_CLAMP) == D3D_OK &&
                  dev->SetTextureStageState(0, D3DTSS_ADDRESSV, D3DTADDRESS_CLAMP) == D3D_OK &&
                  dev->SetTextureStageState(0, D3DTSS_MAGFILTER, D3DTEXF_POINT) == D3D_OK &&
                  dev->SetTextureStageState(0, D3DTSS_MINFILTER, D3DTEXF_POINT) == D3D_OK);
    TEST(address, dev->GetTextureStageState(0, D3DTSS_ADDRESSV, &value) == D3D_OK && value == D3DTADDRESS_CLAMP);
    constexpr DWORD fvf = D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1;
    TEST(fvf, dev->SetVertexShader(fvf) == D3D_OK && dev->GetVertexShader(&value) == D3D_OK && value == fvf);
    TEST(pixel, dev->SetPixelShader(0) == D3D_OK && dev->GetPixelShader(&value) == D3D_OK && !value);
    struct Vertex { float x, y, z, w; DWORD color; float u, v; };
    static const Vertex vertices[] = {
        {}, {-0.5f,-0.5f,0,1,~0u,0,0}, {63.5f,-0.5f,0,1,~0u,1,0},
        {-0.5f,47.5f,0,1,~0u,0,1}, {63.5f,47.5f,0,1,~0u,1,1},
    };
    static const WORD indices[] = {0,1,2,2,1,3};
    IDirect3DVertexBuffer8 *vb = nullptr;
    IDirect3DIndexBuffer8 *ib = nullptr;
    BYTE *data = nullptr;
    TEST(vb, dev->CreateVertexBuffer(sizeof(vertices), 0, fvf, D3DPOOL_MANAGED, &vb) == D3D_OK &&
             vb->Lock(0, 0, &data, 0) == D3D_OK);
    for (UINT i = 0; i < sizeof(vertices); ++i) data[i] = reinterpret_cast<const BYTE *>(vertices)[i];
    TEST(stream, vb->Unlock() == D3D_OK && dev->SetStreamSource(0, vb, sizeof(Vertex)) == D3D_OK);
    D3DVERTEXBUFFER_DESC vertex_desc = {};
    TEST(vertex_desc, vb->GetDesc(&vertex_desc) == D3D_OK && vertex_desc.Size == sizeof(vertices) &&
                      vertex_desc.FVF == fvf && vertex_desc.Format == D3DFMT_VERTEXDATA);
    UINT stride = 0;
    IDirect3DVertexBuffer8 *stream = nullptr;
    TEST(get_stream, dev->GetStreamSource(0, &stream, &stride) == D3D_OK && stream == vb && stride == sizeof(Vertex));
    stream->Release();
    TEST(ib, dev->CreateIndexBuffer(sizeof(indices), 0, D3DFMT_INDEX16, D3DPOOL_MANAGED, &ib) == D3D_OK &&
             ib->Lock(0, 0, &data, 0) == D3D_OK);
    for (UINT i = 0; i < sizeof(indices); ++i) data[i] = reinterpret_cast<const BYTE *>(indices)[i];
    TEST(indices, ib->Unlock() == D3D_OK && dev->SetIndices(ib, 1) == D3D_OK);
    D3DINDEXBUFFER_DESC index_desc = {};
    TEST(index_desc, ib->GetDesc(&index_desc) == D3D_OK && index_desc.Size == sizeof(indices) &&
                     index_desc.Format == D3DFMT_INDEX16 && index_desc.Type == D3DRTYPE_INDEXBUFFER);
    IDirect3DResource8 *resource = nullptr;
    TEST(resource_id, ib->QueryInterface(__uuidof(IDirect3DResource8), (void **)&resource) == S_OK && resource == ib);
    resource->Release();
    UINT base = 0;
    IDirect3DIndexBuffer8 *bound = nullptr;
    TEST(base, dev->GetIndices(&bound, &base) == D3D_OK && bound == ib && base == 1);
    bound->Release();
    TEST(states, dev->SetRenderState(D3DRS_LIGHTING, FALSE) == D3D_OK &&
                 dev->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE) == D3D_OK);
    TEST(clear, dev->Clear(0, nullptr, D3DCLEAR_TARGET, 0xff110033, 1, 0) == D3D_OK);
    // A later device draw must invalidate the snapshot of this clear.
    TEST(clear_pixels, pixels(dev, back, true, 0xff110033));
    TEST(draw, dev->BeginScene() == D3D_OK && dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, 0, 4, 0, 2) == D3D_OK &&
               dev->EndScene() == D3D_OK);
    TEST(texels, pixels(dev, back, true));
    auto sample = [&](DWORD expected) {
        return dev->BeginScene() == D3D_OK &&
               dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, 0, 4, 0, 2) == D3D_OK &&
               dev->EndScene() == D3D_OK && pixels(dev, back, true, expected);
    };
    TEST(mip_floor, dev->SetTextureStageState(0, D3DTSS_MIPFILTER, D3DTEXF_POINT) == D3D_OK &&
                    dev->SetTextureStageState(0, D3DTSS_MAXMIPLEVEL, 1) == D3D_OK && sample(tail));
    TEST(mip_none, dev->SetTextureStageState(0, D3DTSS_MIPFILTER, D3DTEXF_NONE) == D3D_OK &&
                   sample(0) && dev->SetTextureStageState(0, D3DTSS_MAXMIPLEVEL, 0) == D3D_OK);
    TEST(managed_floor, tex->SetLOD(1) == 0 && tex->GetLOD() == 1 && sample(tail));
    TEST(managed_restore, tex->SetLOD(0) == 1 && sample(0));
    // Move U one period to the left and V one period down. Mirroring
    // reverses both axes. With a border, every U lies outside the image.
    static const Vertex shifted[] = {
        {-0.5f,-0.5f,0,1,~0u,-1,1}, {63.5f,-0.5f,0,1,~0u,0,1},
        {-0.5f,47.5f,0,1,~0u,-1,2}, {63.5f,47.5f,0,1,~0u,0,2},
    };
    TEST(mirror, dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_MIRROR) == D3D_OK &&
                 dev->SetTextureStageState(0, D3DTSS_ADDRESSV, D3DTADDRESS_MIRROR) == D3D_OK &&
                 dev->BeginScene() == D3D_OK &&
                 dev->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, shifted, sizeof(Vertex)) == D3D_OK &&
                 dev->EndScene() == D3D_OK);
    TEST(mirror_texels, pixels(dev, back, true, 0, true));
    // U reflects around zero. V is beyond the positive edge.
    Vertex once[4];
    for (UINT i = 0; i < 4; ++i) {
        once[i] = shifted[i];
        once[i].u = -.75f;
        once[i].v = 1.75f;
    }
    TEST(once_caps, caps.TextureAddressCaps & D3DPTADDRESSCAPS_MIRRORONCE);
    TEST(once, dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_MIRRORONCE) == D3D_OK &&
               dev->SetTextureStageState(0, D3DTSS_ADDRESSV, D3DTADDRESS_MIRRORONCE) == D3D_OK &&
               dev->BeginScene() == D3D_OK &&
               dev->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, once, sizeof(Vertex)) == D3D_OK &&
               dev->EndScene() == D3D_OK && pixels(dev, back, true, colors[3]) &&
               dev->SetTextureStageState(0, D3DTSS_ADDRESSV, D3DTADDRESS_MIRROR) == D3D_OK);
    TEST(border, dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_BORDER) == D3D_OK &&
                 dev->SetTextureStageState(0, D3DTSS_BORDERCOLOR, 0) == D3D_OK &&
                 dev->BeginScene() == D3D_OK &&
                 dev->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, shifted, sizeof(Vertex)) == D3D_OK &&
                 dev->EndScene() == D3D_OK);
    TEST(border_texels, pixels(dev, back, true, 0xff000000));
    TEST(border_color, dev->SetTextureStageState(0, D3DTSS_BORDERCOLOR, 0xff208048) == D3D_OK &&
                       dev->BeginScene() == D3D_OK &&
                       dev->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, shifted, sizeof(Vertex)) == D3D_OK &&
                       dev->EndScene() == D3D_OK && pixels(dev, back, true, 0xff208048));
    TEST(release, dev->SetTexture(0, nullptr) == D3D_OK && dev->SetStreamSource(0, nullptr, 0) == D3D_OK &&
                  dev->SetIndices(nullptr, 0) == D3D_OK && vb->Release() == 0 && ib->Release() == 0);
    if (stage_checks(dev, back, 64, 48)) return 1;
    back->Release();
    pp.BackBufferWidth = 80;
    pp.BackBufferHeight = 64;
    TEST(resize, dev->Reset(&pp) == D3D_OK && dev->GetBackBuffer(0, D3DBACKBUFFER_TYPE_MONO, &back) == D3D_OK);
    SpotLight prior;
    TEST(light_reset, dev->GetLight(257, &prior) == D3DERR_INVALIDCALL);
    TEST(resized, back->GetDesc(&desc) == D3D_OK && desc.Width == 80 && desc.Height == 64);
    TEST(reset_state, dev->GetVertexShader(&value) == D3D_OK && !value &&
                      dev->GetViewport(&vp) == D3D_OK && vp.Width == 80 && vp.Height == 64);
    TEST(preserved, tex->LockRect(0, &lock, nullptr, D3DLOCK_READONLY) == D3D_OK &&
                    *static_cast<DWORD *>(lock.pBits) == colors[0] && tex->UnlockRect(0) == D3D_OK && tex->Release() == 0);
    TEST(solid, dev->SetRenderState(D3DRS_LIGHTING, FALSE) == D3D_OK &&
                dev->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE) == D3D_OK &&
                dev->SetVertexShader(D3DFVF_XYZRHW | D3DFVF_DIFFUSE) == D3D_OK);
    struct Solid { float x, y, z, w; DWORD color; };
    static const Solid box[] = {
        {7.5f,7.5f,0,1,foreground}, {39.5f,7.5f,0,1,foreground},
        {7.5f,31.5f,0,1,foreground}, {39.5f,31.5f,0,1,foreground},
    };
    TEST(redraw, dev->Clear(0, nullptr, D3DCLEAR_TARGET, background, 1, 0) == D3D_OK &&
                 dev->BeginScene() == D3D_OK &&
                 dev->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, box, sizeof(Solid)) == D3D_OK && dev->EndScene() == D3D_OK);
    TEST(readback, pixels(dev, back, false));
    TEST(repeated_read, pixels(dev, back, false));
    TEST(present, dev->Present(nullptr, nullptr, nullptr, nullptr) == D3D_OK);
    Sleep(1200);
    back->Release();
    TEST(teardown, dev->Release() == 0);
    // The window must retain the presented color even after the resource dies.
    HDC dc = GetDC(window);
    TEST(window_pixels, dc && GetPixel(dc, 9, 9) == RGB(0xe8, 0x34, 0x16) &&
                        GetPixel(dc, 41, 31) == RGB(0x10, 0x2f, 0x58) &&
                        GetPixel(dc, 10, 40) == RGB(0x10, 0x2f, 0x58));
    TEST(release_dc, ReleaseDC(window, dc));
    TEST(release_factory, api->Release() == 0);
    api = create(D3D_SDK_VERSION);
    TEST(recreate, api && api->CreateDevice(0, D3DDEVTYPE_HAL, window, flags, &pp, &dev) == D3D_OK &&
                   dev->GetBackBuffer(0, D3DBACKBUFFER_TYPE_MONO, &back) == D3D_OK);
    TEST(held, dev->Reset(&pp) == D3DERR_DEVICELOST);
    TEST(lost, dev->TestCooperativeLevel() == D3DERR_DEVICENOTRESET);
    back->Release();
    TEST(retry, dev->Reset(&pp) == D3D_OK && dev->TestCooperativeLevel() == D3D_OK);
    dev->Release();
    api->Release();
    TEST(close, DestroyWindow(window));
    return 0;
}
