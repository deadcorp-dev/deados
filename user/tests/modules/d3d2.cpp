// Windows SDK DirectDraw 2 and DirectX 5 immediate mode.
#define DIRECTDRAW_VERSION 0x0500
#define DIRECT3D_VERSION 0x0500
#include <windows.h>
#include <ddraw.h>
#include <d3d.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("two_" #name, !!(condition))) return 1; } while (0)

static_assert(sizeof(DDSURFACEDESC) == (sizeof(void *) == 4 ? 108 : 120));
static_assert(sizeof(D3DDEVICEDESC) == 204 && offsetof(D3DDEVICEDESC, dwMinTextureWidth) == 172);
static_assert(sizeof(D3DMATERIAL) == 80 && offsetof(D3DMATERIAL, hTexture) == 72);
static_assert(sizeof(D3DVERTEX) == 32 && sizeof(D3DLVERTEX) == 32 && sizeof(D3DTLVERTEX) == 32);

#pragma function(memset)
extern "C" void *memset(void *dst, int value, size_t count) {
    auto bytes = static_cast<volatile BYTE *>(dst);
    for (size_t i = 0; i < count; ++i) bytes[i] = BYTE(value);
    return dst;
}

static ULONG refs(IUnknown *p) {
    p->AddRef();
    return p->Release();
}


#ifndef _WIN64
static HRESULT CALLBACK device(GUID *id, char *, char *, D3DDEVICEDESC *hw, D3DDEVICEDESC *sw, void *ctx) {
    if (*id == IID_IDirect3DHALDevice && hw->dwSize == sizeof(*hw) && sw->dwSize == sizeof(*sw) &&
        hw->dcmColorModel == D3DCOLOR_RGB && (hw->dwDeviceRenderBitDepth & DDBD_32))
        *static_cast<bool *>(ctx) = true;
    return D3DENUMRET_OK;
}

static HRESULT CALLBACK format(DDSURFACEDESC *d, void *ctx) {
    if (d->dwSize == sizeof(*d) && d->dwFlags == (DDSD_CAPS | DDSD_PIXELFORMAT) &&
        d->ddsCaps.dwCaps == DDSCAPS_TEXTURE && d->ddpfPixelFormat.dwFlags == DDPF_RGB &&
        d->ddpfPixelFormat.dwRGBBitCount == 32 && d->ddpfPixelFormat.dwRBitMask == 0xff0000) {
        *static_cast<bool *>(ctx) = true;
        return D3DENUMRET_CANCEL;
    }
    return D3DENUMRET_OK;
}
#endif

static bool pixels(IDirectDrawSurface *surface, DWORD color, bool write = false, DWORD box = 0) {
    DDSURFACEDESC d = {sizeof(d)};
    if (surface->Lock(nullptr, &d, DDLOCK_WAIT | (write ? 0 : DDLOCK_READONLY), nullptr) != S_OK)
        return false;
    bool ok = d.lpSurface && d.lPitch >= LONG(d.dwWidth * 4);
    for (UINT y = 0; ok && y < d.dwHeight; ++y) {
        auto row = reinterpret_cast<DWORD *>(static_cast<BYTE *>(d.lpSurface) + y * d.lPitch);
        for (UINT x = 0; x < d.dwWidth; ++x) {
            DWORD expected = box && x >= 8 && x < 40 && y >= 8 && y < 32 ? box : color;
            if (write) row[x] = expected;
            else ok &= !((row[x] ^ expected) & 0x00ffffff);
        }
    }
    return surface->Unlock(d.lpSurface) == S_OK && ok;
}

#ifndef _WIN64
#include "ddraw_lights.h"
#endif

extern "C" int d3d9_probe(HINSTANCE instance) {
    HMODULE dll = LoadLibraryW(L"ddraw.dll");
    TEST(library, dll);
    auto create = reinterpret_cast<decltype(DirectDrawCreate) *>(GetProcAddress(dll, "DirectDrawCreate"));
    IDirectDraw *original = nullptr;
    IDirectDraw2 *dd = nullptr;
    IDirect3D2 *api = nullptr;
    TEST(create, create && create(nullptr, &original, nullptr) == S_OK);
    TEST(draw2, original->QueryInterface(IID_IDirectDraw2, (void **)&dd) == S_OK);
    TEST(counts, refs(original) == 1 && refs(dd) == 1 && original->Release() == 0);
#ifdef _WIN64
    TEST(no_api, dd->QueryInterface(IID_IDirect3D2, (void **)&api) == E_NOINTERFACE);
#else
    TEST(api, dd->QueryInterface(IID_IDirect3D2, (void **)&api) == S_OK && refs(dd) == 2 && refs(api) == 2);
    bool found = false;
    TEST(enum, api->EnumDevices(device, &found) == S_OK && found);
#endif
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"TwoWindow";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    HWND window = CreateWindowExW(0, cls.lpszClassName, L"Direct3D 2", WS_POPUP | WS_VISIBLE,
                                  200, 200, 80, 64, nullptr, nullptr, instance, nullptr);
    TEST(window, window);
    TEST(level, dd->SetCooperativeLevel(window, DDSCL_NORMAL) == S_OK);
    DDSURFACEDESC d = {sizeof(d)}, desc = {sizeof(desc)};
    TEST(mode, dd->GetDisplayMode(&desc) == S_OK && desc.ddpfPixelFormat.dwRGBBitCount == 32);
    d.dwFlags = DDSD_CAPS;
    d.ddsCaps.dwCaps = DDSCAPS_PRIMARYSURFACE;
    IDirectDrawSurface *primary = nullptr, *target = nullptr;
    TEST(primary, dd->CreateSurface(&d, &primary, nullptr) == S_OK);
    IDirectDrawClipper *clip = nullptr;
    TEST(clip, dd->CreateClipper(0, &clip, nullptr) == S_OK && clip->SetHWnd(0, window) == S_OK &&
               primary->SetClipper(clip) == S_OK);
    clip->Release();
    d.dwFlags |= DDSD_WIDTH | DDSD_HEIGHT;
    d.dwWidth = 80;
    d.dwHeight = 64;
    d.ddsCaps.dwCaps = DDSCAPS_OFFSCREENPLAIN | DDSCAPS_3DDEVICE;
    TEST(target, dd->CreateSurface(&d, &target, nullptr) == S_OK);
    TEST(desc, target->GetSurfaceDesc(&desc) == S_OK && desc.dwSize == sizeof(desc) &&
               desc.dwWidth == 80 && desc.dwHeight == 64 && desc.lPitch >= 320);
    struct GuardedCaps { DDSCAPS caps; DWORD guard; } c = {{}, 0x55667788};
    TEST(caps, target->GetCaps(&c.caps) == S_OK && (c.caps.dwCaps & DDSCAPS_VIDEOMEMORY) &&
               c.guard == 0x55667788);
    TEST(lock, target->Lock(nullptr, &desc, DDLOCK_WAIT, nullptr) == S_OK && desc.lpSurface);
    TEST(busy, target->Lock(nullptr, &d, DDLOCK_WAIT, nullptr) == DDERR_SURFACEBUSY);
    TEST(unlock, target->Unlock(desc.lpSurface) == S_OK && target->Unlock(nullptr) == DDERR_NOTLOCKED);
#ifdef _WIN64
    TEST(write, pixels(target, 0xff102f58, true, 0xffe83416));
#else
    IDirect3DDevice2 *dev = nullptr;
    TEST(device, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev) == S_OK && refs(target) == 2);
    struct GuardedDevice { D3DDEVICEDESC caps; DWORD guard[12]; };
    GuardedDevice hw = {{sizeof(hw.caps)}}, sw = {};
    TEST(bad_caps, dev->GetCaps(&hw.caps, &sw.caps) == E_INVALIDARG);
    hw.caps.dwSize = sw.caps.dwSize = sizeof(hw.caps);
    for (int i = 0; i < 12; ++i) hw.guard[i] = sw.guard[i] = 0x4455ccdd;
    TEST(get_caps, dev->GetCaps(&hw.caps, &sw.caps) == S_OK && hw.caps.dwSize == 252 &&
                   sw.caps.dwSize == 252 && hw.caps.dwMaxTextureWidth >= 4);
    for (int i = 0; i < 12; ++i) if (hw.guard[i] != 0x4455ccdd || sw.guard[i] != 0x4455ccdd) return 1;
    found = false;
    TEST(formats, dev->EnumTextureFormats(format, &found) == S_OK && found);
    IDirect3D2 *parent = nullptr;
    IDirectDrawSurface *back = nullptr;
    TEST(parent, dev->GetDirect3D(&parent) == S_OK && parent == api);
    parent->Release();
    TEST(back, dev->GetRenderTarget(&back) == S_OK && back == target && back->Release() == 2);
    IDirect3DViewport2 *v = nullptr, *current = nullptr;
    D3DVIEWPORT2 info = {sizeof(info),0,0,80,64,-1,1,2,2,0,1}, got = {sizeof(got)};
    D3DRECT rect = {0,0,80,64};
    TEST(view, api->CreateViewport(&v, nullptr) == S_OK);
    TEST(detached, v->SetViewport2(&info) == D3DERR_VIEWPORTHASNODEVICE);
    TEST(add, dev->AddViewport(v) == S_OK && dev->SetCurrentViewport(v) == S_OK && refs(v) == 3);
    TEST(current, dev->GetCurrentViewport(&current) == S_OK && current == v && current->Release() == 3);
    TEST(viewport, v->SetViewport2(&info) == S_OK && v->GetViewport2(&got) == S_OK && got.dwWidth == 80);
    D3DMATERIALHANDLE bg = 0, handle = 0;
    if (light_objects(api, v)) return 1;
    BOOL valid = TRUE;
    TEST(no_bg, v->GetBackground(&bg, &valid) == S_OK && !valid && !bg);
    TEST(zero_bg, v->SetBackground(0) == E_INVALIDARG);
    IDirect3DMaterial2 *mat = nullptr;
    TEST(material, api->CreateMaterial(&mat, nullptr) == S_OK && refs(mat) == 1);
    D3DMATERIAL data = {sizeof(data)}, read = {sizeof(read)};
    TEST(default, mat->GetMaterial(&read) == S_OK && read.diffuse.r == 0 && read.diffuse.a == 0);
    data.diffuse.r = data.diffuse.a = 1;
    data.diffuse.b = .5f;
    TEST(set, mat->SetMaterial(&data) == S_OK && mat->GetMaterial(&read) == S_OK && read.diffuse.b == .5f);
    TEST(handle, mat->GetHandle(dev, &handle) == S_OK && handle && refs(mat) == 1);
    TEST(bg, v->SetBackground(handle) == S_OK && v->GetBackground(&bg, &valid) == S_OK &&
             valid && bg == handle && refs(mat) == 1);
    TEST(clear, v->Clear(1, &rect, D3DCLEAR_TARGET) == S_OK && pixels(target, 0xffff007f));
    data.diffuse.r = data.diffuse.b = 0;
    data.diffuse.g = 1;
    TEST(update, mat->SetMaterial(&data) == S_OK && v->Clear(0, nullptr, D3DCLEAR_TARGET) == S_OK &&
                 pixels(target, 0xff00ff00));
    DWORD state = 0;
    TEST(light, dev->SetLightState(D3DLIGHTSTATE_MATERIAL, handle) == S_OK &&
          dev->GetLightState(D3DLIGHTSTATE_MATERIAL, &state) == S_OK && state == handle && refs(mat) == 1);
    TEST(unset, dev->SetLightState(D3DLIGHTSTATE_MATERIAL, 0) == S_OK);
    TEST(cull, dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK &&
               dev->GetRenderState(D3DRENDERSTATE_CULLMODE, &state) == S_OK && state == D3DCULL_NONE);
    IDirectDrawSurface *s = nullptr;
    IDirect3DTexture2 *tx = nullptr;
    d.dwFlags = DDSD_CAPS | DDSD_WIDTH | DDSD_HEIGHT;
    d.ddsCaps.dwCaps = DDSCAPS_TEXTURE;
    d.dwWidth = d.dwHeight = 4;
    TEST(texture, dd->CreateSurface(&d, &s, nullptr) == S_OK && pixels(s, 0xffcc3355, true));
    TEST(texture2, s->QueryInterface(IID_IDirect3DTexture2, (void **)&tx) == S_OK && refs(s) == 2);
    D3DTEXTUREHANDLE h = 0, other = 0;
    TEST(texture_handle, tx->GetHandle(dev, &h) == S_OK && h && tx->GetHandle(dev, &other) == S_OK &&
                         h == other && refs(s) == 2);
    TEST(bind, dev->SetRenderState(D3DRENDERSTATE_TEXTUREHANDLE, h) == S_OK && refs(tx) == 2 &&
               dev->GetRenderState(D3DRENDERSTATE_TEXTUREHANDLE, &state) == S_OK && state == h);
    TEST(modulate, dev->GetRenderState(D3DRENDERSTATE_TEXTUREMAPBLEND, &state) == S_OK && state == D3DTBLEND_MODULATE);
    TEST(clamp, dev->SetRenderState(D3DRENDERSTATE_TEXTUREADDRESS, D3DTADDRESS_CLAMP) == S_OK &&
                dev->GetRenderState(D3DRENDERSTATE_TEXTUREADDRESS, &state) == S_OK && state == D3DTADDRESS_CLAMP);
    TEST(filter, dev->SetRenderState(D3DRENDERSTATE_TEXTUREMAG, D3DFILTER_LINEAR) == S_OK &&
                 dev->GetRenderState(D3DRENDERSTATE_TEXTUREMAG, &state) == S_OK && state == D3DFILTER_LINEAR);
    struct TL { float x, y, z, w; DWORD diffuse, specular; float u, v; };
    static TL quad[] = {
        {-.5f,-.5f,0,1,~0u,0,0,0}, {79.5f,-.5f,0,1,~0u,0,1,0},
        {-.5f,63.5f,0,1,~0u,0,0,1}, {79.5f,63.5f,0,1,~0u,0,1,1},
    };
    static WORD indices[] = {0, 1, 2, 2, 1, 3};
    TEST(outside, dev->EndScene() == D3DERR_SCENE_NOT_IN_SCENE);
    TEST(begin, dev->BeginScene() == S_OK && dev->BeginScene() == D3DERR_SCENE_IN_SCENE);
    TEST(draw, dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DVT_TLVERTEX, quad, 4, D3DDP_WAIT) == S_OK &&
               dev->EndScene() == S_OK);
    TEST(sample, pixels(target, 0xffcc3355));
    TEST(replace, pixels(s, 0xff4821bb, true));
    TEST(indexed, dev->BeginScene() == S_OK &&
         dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, D3DVT_TLVERTEX, quad, 4, indices, 6, 0) == S_OK &&
         dev->EndScene() == S_OK);
    TEST(updated, pixels(target, 0xff4821bb));
    TEST(drop_texture, tx->Release() == 1 && s->Release() == 0);
    TEST(forgotten, dev->GetRenderState(D3DRENDERSTATE_TEXTUREHANDLE, &state) == S_OK && !state);
    struct Normal { float x, y, z, nx, ny, nz, u, v; };
    static Normal normals[] = {
        {-1,1,0,0,0,-1,0,0}, {1,1,0,0,0,-1,1,0},
        {-1,-1,0,0,0,-1,0,1}, {1,-1,0,0,0,-1,1,1},
    };
    data.ambient.b = 1;
    TEST(ambient, mat->SetMaterial(&data) == S_OK &&
         dev->SetLightState(D3DLIGHTSTATE_MATERIAL, handle) == S_OK &&
         dev->SetLightState(D3DLIGHTSTATE_AMBIENT, 0xffffffff) == S_OK);
    TEST(normals, dev->BeginScene() == S_OK &&
         dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DVT_VERTEX, normals, 4, 0) == S_OK &&
         dev->EndScene() == S_OK);
    TEST(blue, pixels(target, 0xff0000ff));
    IDirect3DLight *light = nullptr;
    D3DLIGHT2 lamp = {sizeof(lamp)};
    lamp.dltType = D3DLIGHT_DIRECTIONAL;
    lamp.dvDirection.z = 1;
    lamp.dcvColor.g = 1;
    lamp.dwFlags = D3DLIGHT_ACTIVE;
    auto illuminate = [&](DWORD expected) {
        return light->SetLight(reinterpret_cast<D3DLIGHT *>(&lamp)) == S_OK &&
               dev->BeginScene() == S_OK &&
               dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DVT_VERTEX, normals, 4, 0) == S_OK &&
               dev->EndScene() == S_OK && pixels(target, expected);
    };
    TEST(light_cyan, api->CreateLight(&light, nullptr) == S_OK && v->AddLight(light) == S_OK &&
                     illuminate(0xff00ffff));
    lamp.dwFlags = 0;
    TEST(light_ambient, illuminate(0xff0000ff) && v->DeleteLight(light) == S_OK && light->Release() == 0);
    TEST(release_light, dev->SetLightState(D3DLIGHTSTATE_MATERIAL, 0) == S_OK);
    struct Lit { float x,y,z; DWORD reserved, diffuse, specular; float u,v; };
    static Lit lit[] = {
        {-1,1,0,0,0xff8844cc,0,0,0},{1,1,0,0,0xff8844cc,0,0,0},
        {-1,-1,0,0,0xff8844cc,0,0,0},{1,-1,0,0,0xff8844cc,0,0,0},
    };
    TEST(lit, dev->BeginScene() == S_OK &&
         dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DVT_LVERTEX, lit, 4, 0) == S_OK &&
         dev->EndScene() == S_OK);
    TEST(lit_pixels, pixels(target, 0xff8844cc));
    for (TL &p : quad) p.diffuse = 0xff221177;
    TEST(assemble, dev->BeginScene() == S_OK && dev->Begin(D3DPT_TRIANGLESTRIP, D3DVT_TLVERTEX, 0) == S_OK);
    for (auto &p : quad) if (dev->Vertex(&p) != S_OK) return 1;
    TEST(end, dev->End(0) == S_OK && dev->EndScene() == S_OK && pixels(target, 0xff221177));
    for (TL &p : quad) p.diffuse = 0xff102f58;
    TEST(index_batch, dev->BeginScene() == S_OK && dev->BeginIndexed(D3DPT_TRIANGLELIST, D3DVT_TLVERTEX, quad, 4, 0) == S_OK);
    for (WORD i : indices) if (dev->Index(i) != S_OK) return 1;
    TEST(end_indexed, dev->End(0) == S_OK && dev->EndScene() == S_OK && pixels(target, 0xff102f58));
    static TL box[] = {
        {7.5f,7.5f,0,1,0xffe83416}, {39.5f,7.5f,0,1,0xffe83416},
        {7.5f,31.5f,0,1,0xffe83416}, {39.5f,31.5f,0,1,0xffe83416},
    };
    TEST(box, dev->BeginScene() == S_OK &&
         dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, D3DVT_TLVERTEX, box, 4, indices, 6, 0) == S_OK &&
         dev->EndScene() == S_OK);
#endif
    TEST(readback, pixels(target, 0xff102f58, false, 0xffe83416));
    RECT dest = {200, 200, 280, 264};
    TEST(present, primary->Blt(&dest, target, nullptr, DDBLT_WAIT, nullptr) == S_OK);
    Sleep(1200);
#ifndef _WIN64
    TEST(remove, dev->DeleteViewport(v) == S_OK && dev->GetCurrentViewport(&current) == D3DERR_NOCURRENTVIEWPORT &&
                 v->Clear(0, nullptr, D3DCLEAR_TARGET) == D3DERR_VIEWPORTHASNODEVICE);
    v->Release();
    TEST(teardown, mat->Release() == 0 && dev->Release() == 0 && api->Release() == 1);
#endif
    TEST(preserved, pixels(target, 0xff102f58, false, 0xffe83416));
    TEST(release, target->Release() == 0 && primary->Release() == 0);
    HDC dc = GetDC(window);
    TEST(window_pixels, dc && GetPixel(dc, 9, 9) == RGB(0xe8, 0x34, 0x16) &&
                        GetPixel(dc, 41, 31) == RGB(0x10, 0x2f, 0x58));
    TEST(close, ReleaseDC(window, dc) && dd->Release() == 0 && DestroyWindow(window));
    return 0;
}
