// Windows SDK DirectDraw 7 and x86 Direct3D 7 comparison.
#define DIRECTDRAW_VERSION 0x0700
#define DIRECT3D_VERSION 0x0700
#include <windows.h>
#include <ddraw.h>
#include <d3d.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("seven_" #name, !!(condition))) return 1; } while (0)

static_assert(sizeof(DDSURFACEDESC2) == (sizeof(void *) == 4 ? 124 : 136));
static_assert(offsetof(DDSURFACEDESC2, ddsCaps) == (sizeof(void *) == 4 ? 104 : 112));
static_assert(sizeof(D3DDEVICEDESC7) == 236 && offsetof(D3DDEVICEDESC7, deviceGUID) == 196);
static_assert(sizeof(D3DVIEWPORT7) == 24 && sizeof(D3DMATRIX) == 64);
static_assert(sizeof(D3DLIGHT7) == 104 && sizeof(D3DMATERIAL7) == 68);

static DWORD color(UINT x, UINT y) {
    return x >= 8 && x < 40 && y >= 8 && y < 32 ? 0xffe83416 : 0xff102f58;
}

static bool pixels(IDirectDrawSurface7 *s, bool write, DWORD solid = 0) {
    DDSURFACEDESC2 d = {sizeof(d)};
    if (s->Lock(nullptr, &d, DDLOCK_WAIT | (write ? 0 : DDLOCK_READONLY), nullptr) != S_OK) return false;
    bool ok = d.lpSurface && d.lPitch >= LONG(d.dwWidth * 4);
    for (UINT y = 0; ok && y < d.dwHeight; ++y) {
        auto row = reinterpret_cast<DWORD *>(static_cast<BYTE *>(d.lpSurface) + y * d.lPitch);
        for (UINT x = 0; x < d.dwWidth; ++x) {
            DWORD expected = solid ? solid : color(x, y);
            if (write) row[x] = expected;
            else ok &= !((row[x] ^ expected) & 0x00ffffff);
        }
    }
    return s->Unlock(nullptr) == S_OK && ok;
}

#ifndef _WIN64
#pragma function(memset)
extern "C" void *memset(void *dst, int value, size_t count) {
    auto bytes = static_cast<volatile BYTE *>(dst);
    for (size_t i = 0; i < count; ++i) bytes[i] = BYTE(value);
    return dst;
}

static HRESULT CALLBACK device(char *, char *, D3DDEVICEDESC7 *d, void *ctx) {
    if (d->deviceGUID == IID_IDirect3DHALDevice) *static_cast<bool *>(ctx) = true;
    return D3DENUMRET_OK;
}

static HRESULT CALLBACK format(DDPIXELFORMAT *pf, void *ctx) {
    if (pf->dwFlags == DDPF_RGB && pf->dwRGBBitCount == 32 && pf->dwRBitMask == 0xff0000)
        *static_cast<bool *>(ctx) = true;
    return D3DENUMRET_OK;
}
#endif

#include "d3d7_depth.h"
#ifndef _WIN64
#include "d3d7_vertex.h"
#include "ddraw_lightmap.h"
#include "d3d_spot.h"
#endif

extern "C" int d3d9_probe(HINSTANCE instance) {
    HMODULE dll = LoadLibraryW(L"ddraw.dll");
    TEST(library, dll);
    auto create = reinterpret_cast<decltype(DirectDrawCreateEx) *>(GetProcAddress(dll, "DirectDrawCreateEx"));
    TEST(export, create);
    auto legacy = reinterpret_cast<decltype(DirectDrawCreate) *>(GetProcAddress(dll, "DirectDrawCreate"));
    IDirectDraw *original = nullptr;
    IDirectDraw7 *dd = nullptr;
    IDirect3D7 *api = nullptr;
    TEST(legacy, legacy && legacy(nullptr, &original, nullptr) == S_OK &&
                 original->QueryInterface(IID_IDirectDraw7, (void **)&dd) == S_OK);
    TEST(legacy_limit, dd->QueryInterface(IID_IDirect3D7, (void **)&api) == E_NOINTERFACE);
    dd->Release();
    original->Release();
    TEST(iid, create(nullptr, (void **)&dd, IID_IDirectDraw, nullptr) == E_INVALIDARG);
    TEST(create, create(nullptr, (void **)&dd, IID_IDirectDraw7, nullptr) == S_OK && dd);
    TEST(original, dd->QueryInterface(IID_IDirectDraw, (void **)&original) == S_OK);
    IDirectDraw7 *again = nullptr;
    TEST(identity, original->QueryInterface(IID_IDirectDraw7, (void **)&again) == S_OK && again == dd);
    again->Release();
    original->Release();
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"SevenWindow";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    HWND window = CreateWindowExW(0, cls.lpszClassName, L"DirectDraw 7", WS_POPUP | WS_VISIBLE,
                                  200, 200, 80, 64, nullptr, nullptr, instance, nullptr);
    TEST(window, window);
    DDSURFACEDESC2 d = {sizeof(d)};
    d.dwFlags = DDSD_CAPS;
    d.ddsCaps.dwCaps = DDSCAPS_PRIMARYSURFACE;
    IDirectDrawSurface7 *primary = nullptr, *target = nullptr, *copy = nullptr;
    TEST(precondition, dd->CreateSurface(&d, &primary, nullptr) == DDERR_NOCOOPERATIVELEVELSET);
    TEST(normal, dd->SetCooperativeLevel(window, DDSCL_NORMAL) == S_OK && dd->TestCooperativeLevel() == S_OK);
    DDSURFACEDESC2 desc = {sizeof(desc)};
    TEST(mode, dd->GetDisplayMode(&desc) == S_OK && desc.dwWidth && desc.dwHeight &&
               desc.ddpfPixelFormat.dwRGBBitCount == 32 && desc.ddpfPixelFormat.dwFlags == DDPF_RGB);
    TEST(primary, dd->CreateSurface(&d, &primary, nullptr) == S_OK);
    TEST(duplicate, dd->CreateSurface(&d, &target, nullptr) == DDERR_PRIMARYSURFACEALREADYEXISTS);
    IDirectDrawClipper *clip = nullptr;
    TEST(clipper, dd->CreateClipper(0, &clip, nullptr) == S_OK && clip->SetHWnd(0, window) == S_OK);
    HWND attached = nullptr;
    TEST(attach, clip->GetHWnd(&attached) == S_OK && attached == window && primary->SetClipper(clip) == S_OK);
    clip->Release();
    TEST(retained, primary->GetClipper(&clip) == S_OK && clip->GetHWnd(&attached) == S_OK && attached == window);
    clip->Release();
    d.dwFlags |= DDSD_WIDTH | DDSD_HEIGHT;
    d.dwWidth = 80;
    d.dwHeight = 64;
    d.ddsCaps.dwCaps = DDSCAPS_OFFSCREENPLAIN | DDSCAPS_3DDEVICE;
    TEST(target, dd->CreateSurface(&d, &target, nullptr) == S_OK && target->IsLost() == S_OK);
    TEST(owner, target->GetDDInterface((void **)&again) == S_OK && again == dd);
    again->Release();
    TEST(desc, target->GetSurfaceDesc(&desc) == S_OK && desc.dwWidth == 80 && desc.dwHeight == 64 &&
               desc.lPitch >= 320 && !desc.lpSurface && (desc.ddsCaps.dwCaps & DDSCAPS_VIDEOMEMORY));
    d.ddsCaps.dwCaps = DDSCAPS_OFFSCREENPLAIN | DDSCAPS_SYSTEMMEMORY;
    TEST(copy, dd->CreateSurface(&d, &copy, nullptr) == S_OK);
    DDSCAPS2 caps2 = {};
    DDPIXELFORMAT pf = {sizeof(pf)};
    TEST(system, copy->GetCaps(&caps2) == S_OK && (caps2.dwCaps & DDSCAPS_SYSTEMMEMORY));
    TEST(pixel_format, copy->GetPixelFormat(&pf) == S_OK && pf.dwFlags == DDPF_RGB &&
                       pf.dwRGBBitCount == 32 && pf.dwRBitMask == 0xff0000 && pf.dwBBitMask == 0xff);
    RECT part = {1, 2, 4, 5};
    TEST(lock, copy->Lock(&part, &desc, DDLOCK_WAIT, nullptr) == S_OK && desc.lpSurface &&
               desc.dwWidth == 80 && desc.dwHeight == 64);
    *static_cast<DWORD *>(desc.lpSurface) = 0xff222222;
    TEST(busy, copy->Lock(nullptr, &desc, DDLOCK_WAIT, nullptr) == DDERR_SURFACEBUSY);
    TEST(unlock, copy->Unlock(nullptr) == S_OK && copy->Unlock(nullptr) == DDERR_NOTLOCKED);
    TEST(offset, copy->Lock(nullptr, &desc, DDLOCK_READONLY, nullptr) == S_OK &&
                 *reinterpret_cast<DWORD *>(static_cast<BYTE *>(desc.lpSurface) + 2 * desc.lPitch + 4) == 0xff222222 &&
                 copy->Unlock(nullptr) == S_OK);
    RECT region = {4, 5, 7, 8};
    TEST(region, target->Blt(&region, copy, &part, DDBLT_WAIT, nullptr) == S_OK &&
                 target->Lock(&region, &desc, DDLOCK_READONLY | DDLOCK_WAIT, nullptr) == S_OK &&
                 (*static_cast<DWORD *>(desc.lpSurface) & 0x00ffffff) == 0x222222 &&
                 target->Unlock(&region) == S_OK);
#ifdef _WIN64
    TEST(no_d3d, dd->QueryInterface(IID_IDirect3D7, (void **)&api) == E_NOINTERFACE);
    if (depth_surfaces(dd, api, target)) return 1;
    TEST(write, pixels(target, true));
#else
    TEST(api, dd->QueryInterface(IID_IDirect3D7, (void **)&api) == S_OK);
    if (depth_surfaces(dd, api, target)) return 1;
    bool found = false;
    TEST(enumerate, api->EnumDevices(device, &found) == S_OK && found);
    IDirect3DDevice7 *dev = nullptr;
    TEST(wrong_caps, api->CreateDevice(IID_IDirect3DHALDevice, copy, &dev) == DDERR_INVALIDCAPS);
    IDirectDrawSurface7 *system = nullptr;
    d.ddsCaps.dwCaps |= DDSCAPS_3DDEVICE;
    TEST(system_target, dd->CreateSurface(&d, &system, nullptr) == S_OK);
    TEST(wrong_pool, api->CreateDevice(IID_IDirect3DHALDevice, system, &dev) == D3DERR_SURFACENOTINVIDMEM);
    system->Release();
    TEST(device, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev) == S_OK);
    D3DDEVICEDESC7 caps;
    TEST(caps, dev->GetCaps(&caps) == S_OK && caps.deviceGUID == IID_IDirect3DHALDevice &&
               caps.dwMaxTextureWidth >= 4 && caps.wMaxSimultaneousTextures);
    found = false;
    TEST(formats, dev->EnumTextureFormats(format, &found) == S_OK && found);
    IDirect3D7 *parent = nullptr;
    TEST(parent, dev->GetDirect3D(&parent) == S_OK && parent == api);
    parent->Release();
    IDirectDrawSurface7 *back = nullptr;
    TEST(back, dev->GetRenderTarget(&back) == S_OK && back == target);
    back->Release();
    D3DVIEWPORT7 vp;
    TEST(viewport, dev->GetViewport(&vp) == S_OK && vp.dwWidth == 80 && vp.dwHeight == 64 &&
                   vp.dvMinZ == 0 && vp.dvMaxZ == 1);
    if (!spotlights(dev, [target](DWORD rgb) { return pixels(target, false, rgb); })) return 1;
    vp.dwWidth++;
    TEST(oversized, dev->SetViewport(&vp) == E_INVALIDARG);
    D3DMATRIX m = {};
    m._11 = m._22 = m._33 = m._44 = 1;
    m._41 = 2;
    TEST(world, dev->SetTransform(D3DTRANSFORMSTATE_WORLD, &m) == S_OK);
    m._41 = 0;
    TEST(matrix, dev->GetTransform(D3DTRANSFORMSTATE_WORLD, &m) == S_OK && m._41 == 2);
    D3DMATERIAL7 material = {}, readMaterial;
    material.diffuse.r = .5f;
    TEST(material, dev->SetMaterial(&material) == S_OK && dev->GetMaterial(&readMaterial) == S_OK &&
                   readMaterial.diffuse.r == .5f);
    D3DLIGHT7 light = {}, readLight;
    light.dltType = D3DLIGHT_DIRECTIONAL;
    light.dcvDiffuse.g = 1;
    light.dvDirection.z = 1;
    BOOL enabled = FALSE;
    TEST(light, dev->SetLight(1, &light) == S_OK && dev->GetLight(1, &readLight) == S_OK &&
                readLight.dltType == D3DLIGHT_DIRECTIONAL && readLight.dcvDiffuse.g == 1);
    TEST(enable, dev->LightEnable(1, TRUE) == S_OK && dev->GetLightEnable(1, &enabled) == S_OK && enabled &&
                 dev->LightEnable(1, FALSE) == S_OK);
    DWORD state = 0;
    TEST(defaults, dev->GetRenderState(D3DRENDERSTATE_LIGHTING, &state) == S_OK && state &&
                   dev->GetRenderState(D3DRENDERSTATE_ZENABLE, &state) == S_OK && !state);
    TEST(lighting, dev->SetRenderState(D3DRENDERSTATE_LIGHTING, FALSE) == S_OK);
    TEST(cull, dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK);
    TEST(no_depth, dev->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, 1, 0) == D3DERR_ZBUFFER_NOTPRESENT);
    TEST(outside, dev->EndScene() == D3DERR_SCENE_NOT_IN_SCENE);
    if (vertex_buffers(api, dev, target)) return 1;
    d.dwWidth = d.dwHeight = 4;
    d.ddsCaps.dwCaps = DDSCAPS_TEXTURE;
    IDirectDrawSurface7 *tex = nullptr;
    TEST(texture, dd->CreateSurface(&d, &tex, nullptr) == S_OK && pixels(tex, true, 0xff00cc11));
    TEST(bind, dev->SetTexture(0, tex) == S_OK && dev->GetTexture(0, &back) == S_OK && back == tex);
    back->Release();
    TEST(address, dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_CLAMP) == S_OK &&
                  dev->SetTextureStageState(0, D3DTSS_ADDRESSV, D3DTADDRESS_CLAMP) == S_OK &&
                  dev->GetTextureStageState(0, D3DTSS_ADDRESSV, &state) == S_OK && state == D3DTADDRESS_CLAMP);
    TEST(mip, dev->GetTextureStageState(0, D3DTSS_MIPFILTER, &state) == S_OK && state == D3DTFP_NONE);
    TEST(validate, dev->ValidateDevice(&state) == S_OK && state == 1);
    TEST(clear, dev->Clear(0, nullptr, D3DCLEAR_TARGET, 0xff113344, 1, 0) == S_OK);
    TEST(begin, dev->BeginScene() == S_OK && dev->BeginScene() == D3DERR_SCENE_IN_SCENE);
    struct Vertex { float x, y, z, w; DWORD diffuse; float u, v; };
    static Vertex quad[] = {
        {-.5f,-.5f,0,1,~0u,0,0}, {79.5f,-.5f,0,1,~0u,1,0},
        {-.5f,63.5f,0,1,~0u,0,1}, {79.5f,63.5f,0,1,~0u,1,1},
    };
    constexpr DWORD fvf = D3DFVF_XYZRHW | D3DFVF_DIFFUSE;
    TEST(draw, dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, fvf | D3DFVF_TEX1, quad, 4, 0) == S_OK &&
               dev->EndScene() == S_OK);
    TEST(sample, pixels(target, false, 0xff00cc11));
    IDirectDrawSurface7 *map = nullptr;
    TEST(pair_surface, dd->CreateSurface(&d, &map, nullptr) == S_OK);
    if (light_maps(dev, caps, map, map, tex, [target](DWORD rgb) { return pixels(target, false, rgb); })) return 1;
    D3DVERTEXBUFFERDESC vbDesc = {sizeof(vbDesc), D3DVBCAPS_SYSTEMMEMORY, fvf | D3DFVF_TEX1, 5};
    IDirect3DVertexBuffer7 *textureVB = nullptr;
    void *write = nullptr;
    DWORD length = 0;
    TEST(vb_textured, api->CreateVertexBuffer(&vbDesc, &textureVB, 0) == S_OK &&
         textureVB->Lock(DDLOCK_WRITEONLY, &write, &length) == S_OK && length == sizeof(Vertex) * 5);
    for (UINT i = 0; i < 4; ++i) static_cast<Vertex *>(write)[1 + i] = quad[i];
    TEST(vb_texture_ready, textureVB->Unlock() == S_OK && textureVB->Optimize(dev, 0) == S_OK);
    TEST(vb_texture_update, pixels(tex, true, 0xff4821bb));
    TEST(vb_texture_draw, dev->BeginScene() == S_OK &&
         dev->DrawPrimitiveVB(D3DPT_TRIANGLESTRIP, textureVB, 1, 4, 0) == S_OK && dev->EndScene() == S_OK);
    TEST(vb_texture_pixels, pixels(target, false, 0xff4821bb) && vb_refs(textureVB) == 2);
    TEST(update, pixels(tex, true, 0xff654321));
    TEST(redraw, dev->BeginScene() == S_OK &&
                 dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, fvf | D3DFVF_TEX1, quad, 4, 0) == S_OK &&
                 dev->EndScene() == S_OK);
    TEST(vb_up_unbind, textureVB->Release() == 0);
    TEST(updated, copy->Blt(nullptr, target, nullptr, DDBLT_WAIT, nullptr) == S_OK && pixels(copy, false, 0xff654321));
    TEST(unbind, dev->SetTexture(0, nullptr) == S_OK && tex->Release() == 0);
    struct Solid { float x, y, z, w; DWORD diffuse; };
    static Solid box[] = {
        {7.5f,7.5f,0,1,0xffe83416}, {39.5f,7.5f,0,1,0xffe83416},
        {7.5f,31.5f,0,1,0xffe83416}, {39.5f,31.5f,0,1,0xffe83416},
    };
    static WORD indices[] = {0, 1, 2, 2, 1, 3};
    TEST(background, dev->Clear(0, nullptr, D3DCLEAR_TARGET, 0xff102f58, 1, 0) == S_OK);
    TEST(indexed, dev->BeginScene() == S_OK &&
                  dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, fvf, box, 4, indices, 6, 0) == S_OK &&
                  dev->EndScene() == S_OK);
    TEST(vb_prior_indexed, pixels(target, false));
    IDirect3DVertexBuffer7 *last = nullptr;
    vbDesc.dwFVF = fvf;
    TEST(vb_last, api->CreateVertexBuffer(&vbDesc, &last, 0) == S_OK &&
         last->Lock(0, &write, &length) == S_OK && length == sizeof(Solid) * 5);
    for (UINT i = 0; i < 4; ++i) static_cast<Solid *>(write)[1 + i] = box[i];
    TEST(vb_final_draw, last->Unlock() == S_OK &&
         dev->Clear(0, nullptr, D3DCLEAR_TARGET, 0xff102f58, 1, 0) == S_OK && dev->BeginScene() == S_OK &&
         dev->DrawIndexedPrimitiveVB(D3DPT_TRIANGLELIST, last, 1, 4, indices, 6, 0) == S_OK &&
         dev->EndScene() == S_OK && vb_refs(last) == 2);
#endif
    TEST(readback, copy->Blt(nullptr, target, nullptr, DDBLT_WAIT, nullptr) == S_OK && pixels(copy, false));
    RECT dest = {200, 200, 280, 264};
    TEST(present, primary->Blt(&dest, target, nullptr, DDBLT_WAIT, nullptr) == S_OK);
    Sleep(1200);
#ifndef _WIN64
    TEST(teardown, dev->Release() == 0);
    TEST(pair_teardown, map->Release() == 0);
    TEST(vb_teardown, last->Release() == 0);
    api->Release();
#endif
    TEST(preserved, pixels(target, false));
    TEST(release, copy->Release() == 0 && target->Release() == 0 && primary->Release() == 0);
    HDC dc = GetDC(window);
    TEST(window_pixels, dc && GetPixel(dc, 9, 9) == RGB(0xe8, 0x34, 0x16) &&
                        GetPixel(dc, 41, 31) == RGB(0x10, 0x2f, 0x58));
    TEST(release_dc, ReleaseDC(window, dc));
    TEST(close, dd->Release() == 0 && DestroyWindow(window));
    return 0;
}
