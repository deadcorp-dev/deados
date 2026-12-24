// Windowed DirectDraw 4 on both architectures and the x86 DirectX 6 HAL.
#define DIRECTDRAW_VERSION 0x0600
#define DIRECT3D_VERSION 0x0600
#include <windows.h>
#include <ddraw.h>
#include <d3d.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("three_" #name, !!(condition))) return 1; } while (0)

#ifndef _WIN64
#include "ddraw_lightmap.h"
#endif

static_assert(sizeof(D3DDEVICEDESC) == 252 && offsetof(D3DDEVICEDESC, dpcTriCaps) == 100);
static_assert(offsetof(D3DDEVICEDESC, wMaxTextureBlendStages) == 248);
static_assert(sizeof(D3DVIEWPORT2) == 44 && offsetof(D3DVIEWPORT2, dvMinZ) == 36);
static_assert(sizeof(DDSURFACEDESC2) == (sizeof(void *) == 4 ? 124 : 136) && sizeof(D3DTLVERTEX) == 32);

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

static bool caps(const D3DDEVICEDESC &d) {
    return d.dwSize == sizeof(d) && (d.dwFlags & D3DDD_TRICAPS) &&
           d.dcmColorModel == D3DCOLOR_RGB && (d.dwDeviceRenderBitDepth & DDBD_32) &&
           d.dwMaxTextureWidth >= 4 && d.wMaxSimultaneousTextures;
}

static HRESULT CALLBACK device(GUID *id, char *, char *, D3DDEVICEDESC *hw, D3DDEVICEDESC *sw, void *ctx) {
    if (*id == IID_IDirect3DHALDevice && caps(*hw) && sw->dwSize == sizeof(*sw))
        *static_cast<bool *>(ctx) = true;
    return D3DENUMRET_OK;
}

static HRESULT CALLBACK format(DDPIXELFORMAT *pf, void *ctx) {
    if (pf->dwFlags == DDPF_RGB && pf->dwRGBBitCount == 32 && pf->dwRBitMask == 0xff0000)
        *static_cast<bool *>(ctx) = true;
    return D3DENUMRET_OK;
}

static bool pixels(IDirectDrawSurface4 *surface, DWORD color, bool write = false, DWORD box = 0, bool gradient = false) {
    DDSURFACEDESC2 d = {sizeof(d)};
    if (surface->Lock(nullptr, &d, DDLOCK_WAIT | (write ? 0 : DDLOCK_READONLY), nullptr) != S_OK)
        return false;
    bool ok = d.lpSurface && d.lPitch >= LONG(d.dwWidth * 4);
    if (gradient) ok &= d.dwWidth == 80 && d.dwHeight == 64;
    for (UINT y = 0; ok && y < d.dwHeight; ++y) {
        auto row = reinterpret_cast<DWORD *>(static_cast<BYTE *>(d.lpSurface) + y * d.lPitch);
        for (UINT x = 0; x < d.dwWidth; ++x) {
            DWORD expected = box && x >= 8 && x < 40 && y >= 8 && y < 32 ? box : color;
            if (gradient) expected = (160 - 2 * x) << 16;
            if (write) row[x] = expected;
            else ok &= !((row[x] ^ expected) & 0x00ffffff);
        }
    }
    return surface->Unlock(nullptr) == S_OK && ok;
}

#ifndef _WIN64
#include "ddraw_lights.h"
#endif

extern "C" int d3d9_probe(HINSTANCE instance) {
    HMODULE dll = LoadLibraryW(L"ddraw.dll");
    TEST(library, dll);
    auto create = reinterpret_cast<decltype(DirectDrawCreate) *>(GetProcAddress(dll, "DirectDrawCreate"));
    IDirectDraw *original = nullptr;
    IDirectDraw4 *dd = nullptr;
    IDirect3D3 *api = nullptr;
    TEST(create, create && create(nullptr, &original, nullptr) == S_OK);
    TEST(draw4, original->QueryInterface(IID_IDirectDraw4, (void **)&dd) == S_OK);
#ifdef _WIN64
    TEST(no_api, dd->QueryInterface(IID_IDirect3D3, (void **)&api) == E_NOINTERFACE);
    TEST(identity, refs(dd) == 1 && original->Release() == 0);
#else
    TEST(api, dd->QueryInterface(IID_IDirect3D3, (void **)&api) == S_OK);
    TEST(identity, refs(dd) == 2 && refs(api) == 2 && original->Release() == 0);
#endif
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"ThreeWindow";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    HWND window = CreateWindowExW(0, cls.lpszClassName, L"Direct3D 3", WS_POPUP | WS_VISIBLE,
                                  200, 200, 80, 64, nullptr, nullptr, instance, nullptr);
    TEST(window, window);
    TEST(level, dd->SetCooperativeLevel(window, DDSCL_NORMAL) == S_OK && dd->TestCooperativeLevel() == S_OK);
#ifndef _WIN64
    bool found = false;
    TEST(enumerate, api->EnumDevices(device, &found) == S_OK && found);
#endif
    DDSURFACEDESC2 d = {sizeof(d)};
    d.dwFlags = DDSD_CAPS;
    d.ddsCaps.dwCaps = DDSCAPS_PRIMARYSURFACE;
    IDirectDrawSurface4 *primary = nullptr, *target = nullptr;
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
    IDirectDraw4 *owner = nullptr;
    TEST(owner, target->GetDDInterface((void **)&owner) == S_OK && owner == dd);
    owner->Release();
#ifdef _WIN64
    TEST(write, pixels(target, 0xff102f58, true, 0xffe83416));
#else
    IDirect3DDevice3 *dev = nullptr;
    TEST(device, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev, nullptr) == S_OK);
    D3DDEVICEDESC hw = {sizeof(hw)}, sw = {sizeof(sw)};
    TEST(missing_caps, dev->GetCaps(&hw, nullptr) == E_INVALIDARG);
    TEST(caps, dev->GetCaps(&hw, &sw) == S_OK && caps(hw));
    found = false;
    TEST(formats, dev->EnumTextureFormats(format, &found) == S_OK && found);
    IDirect3D3 *parent = nullptr;
    TEST(parent, dev->GetDirect3D(&parent) == S_OK && parent == api);
    parent->Release();
    IDirectDrawSurface4 *back = nullptr;
    TEST(back, dev->GetRenderTarget(&back) == S_OK && back == target);
    TEST(back_release, back->Release() == 2);
    IDirect3DViewport3 *v = nullptr, *part = nullptr, *out = nullptr;
    D3DVIEWPORT2 full = {sizeof(full), 0, 0, 80, 64, -1, 1, 2, 2, 0, 1}, got = {sizeof(got)};
    D3DVIEWPORT2 inset = {sizeof(inset), 8, 8, 32, 24, -1, 1, 2, 2, 0, 1};
    D3DRECT rect = {0, 0, 80, 64};
    TEST(viewports, api->CreateViewport(&v, nullptr) == S_OK && api->CreateViewport(&part, nullptr) == S_OK);
    TEST(no_device, v->SetViewport2(&full) == D3DERR_VIEWPORTHASNODEVICE);
    TEST(no_data, v->GetViewport2(&got) == D3DERR_VIEWPORTDATANOTSET);
    TEST(empty, dev->NextViewport(nullptr, &out, D3DNEXT_HEAD) == D3DERR_NOVIEWPORTS);
    TEST(unregistered, dev->SetCurrentViewport(v) == E_INVALIDARG);
    TEST(add, dev->AddViewport(v) == S_OK && refs(v) == 2);
    TEST(duplicate, dev->AddViewport(v) == E_INVALIDARG && refs(v) == 2);
    TEST(no_current, dev->GetCurrentViewport(&out) == D3DERR_NOCURRENTVIEWPORT);
    TEST(unset, v->Clear2(1, &rect, D3DCLEAR_TARGET, 0, 1, 0) == D3DERR_VIEWPORTDATANOTSET);
    TEST(select, dev->SetCurrentViewport(v) == S_OK && refs(v) == 3);
    TEST(viewport, v->SetViewport2(&full) == S_OK && v->GetViewport2(&got) == S_OK &&
                   got.dwWidth == 80 && got.dvMaxZ == 1 && got.dvClipX == -1);
    full.dwWidth++;
    TEST(oversized, v->SetViewport2(&full) == E_INVALIDARG && v->GetViewport2(&got) == S_OK && got.dwWidth == 80);
    TEST(current, dev->GetCurrentViewport(&out) == S_OK && out == v && out->Release() == 3);
    TEST(second, dev->AddViewport(part) == S_OK && part->SetViewport2(&inset) == S_OK);
    if (light_objects(api, v)) return 1;
    TEST(head, dev->NextViewport(nullptr, &out, D3DNEXT_HEAD) == S_OK && out == v && out->Release() == 3);
    TEST(next, dev->NextViewport(v, &out, D3DNEXT_NEXT) == S_OK && out == part && out->Release() == 2);
    TEST(tail, dev->NextViewport(nullptr, &out, D3DNEXT_TAIL) == S_OK && out == part && out->Release() == 2);
    TEST(end_list, dev->NextViewport(part, &out, D3DNEXT_NEXT) == S_OK && !out);
    TEST(no_depth, v->Clear2(1, &rect, D3DCLEAR_ZBUFFER, 0, 1, 0) == D3DERR_ZBUFFER_NOTPRESENT);
    IDirect3DMaterial3 *material = nullptr;
    D3DMATERIAL mat = {sizeof(mat)}, stored = {sizeof(stored)};
    mat.diffuse.r = mat.diffuse.g = mat.diffuse.a = 1;
    D3DMATERIALHANDLE handle = 0, selected = 0;
    BOOL valid = FALSE;
    TEST(material, api->CreateMaterial(&material, nullptr) == S_OK && material->SetMaterial(&mat) == S_OK);
    TEST(material_data, material->GetMaterial(&stored) == S_OK && stored.diffuse.g == 1 && stored.diffuse.b == 0);
    TEST(material_handle, material->GetHandle(dev, &handle) == S_OK && handle && refs(material) == 1);
    TEST(material_bg, v->SetBackground(handle) == S_OK && v->GetBackground(&selected, &valid) == S_OK &&
                     selected == handle && valid);
    TEST(material_clear, v->Clear(0, nullptr, D3DCLEAR_TARGET) == S_OK && pixels(target, 0xffffff00));
    TEST(material_state, dev->SetLightState(D3DLIGHTSTATE_MATERIAL, handle) == S_OK &&
                         dev->GetLightState(D3DLIGHTSTATE_MATERIAL, &selected) == S_OK && selected == handle);
    struct Normal { float x, y, z, nx, ny, nz, u, v; };
    static Normal normals[] = {
        {-1,1,0,0,0,-1,0,0}, {1,1,0,0,0,-1,1,0},
        {-1,-1,0,0,0,-1,0,1}, {1,-1,0,0,0,-1,1,1},
    };
    auto shade = [&](DWORD expected, DWORD inset = 0) {
        return dev->BeginScene() == S_OK &&
               dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DFVF_VERTEX, normals, 4, 0) == S_OK &&
               dev->EndScene() == S_OK && pixels(target, expected, false, inset);
    };
    IDirect3DLight *red = nullptr, *green = nullptr;
    D3DLIGHT2 lamp = {sizeof(lamp)};
    auto input = reinterpret_cast<D3DLIGHT *>(&lamp);
    lamp.dltType = D3DLIGHT_DIRECTIONAL;
    lamp.dcvColor.r = 1;
    lamp.dvDirection.z = 2;
    TEST(light_setup, api->CreateLight(&red, nullptr) == S_OK && api->CreateLight(&green, nullptr) == S_OK &&
                      dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK);
    TEST(light_off, red->SetLight(input) == S_OK && v->AddLight(red) == S_OK && shade(0xff000000));
    lamp.dwFlags = D3DLIGHT_ACTIVE;
    TEST(light_red, red->SetLight(input) == S_OK && shade(0xffff0000));
    // Opposing normals give vertex reds 160 and 0. Gouraud interpolation
    // must keep the red at x=40, where an interpolated normal would vanish.
    normals[1].nz = normals[3].nz = 1;
    lamp.dcvColor.r = 160.f / 255;
    TEST(light_gradient, red->SetLight(input) == S_OK && dev->BeginScene() == S_OK &&
                         dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DFVF_VERTEX, normals, 4, 0) == S_OK &&
                         dev->EndScene() == S_OK && pixels(target, 0, false, 0, true));
    normals[1].nz = normals[3].nz = -1;
    lamp.dcvColor.r = 1;
    D3DVERTEXBUFFERDESC spec = {sizeof(spec), D3DVBCAPS_SYSTEMMEMORY, D3DFVF_VERTEX, 4};
    IDirect3DVertexBuffer *src = nullptr, *dst = nullptr;
    void *data = nullptr;
    DWORD size = 0;
    TEST(light_source, api->CreateVertexBuffer(&spec, &src, 0, nullptr) == S_OK &&
                       src->Lock(DDLOCK_WRITEONLY, &data, &size) == S_OK && data && size == sizeof(normals));
    for (int i = 0; i < 4; ++i) static_cast<Normal *>(data)[i] = normals[i];
    spec.dwFVF = D3DFVF_TLVERTEX;
    TEST(light_target, src->Unlock() == S_OK && api->CreateVertexBuffer(&spec, &dst, 0, nullptr) == S_OK);
    auto process = [&](DWORD flags, DWORD color) {
        lamp.dwFlags = flags;
        if (red->SetLight(input) != S_OK ||
            dst->ProcessVertices(D3DVOP_TRANSFORM | D3DVOP_LIGHT, 0, 4, src, 0, dev, 0) != S_OK ||
            dst->Lock(DDLOCK_READONLY, &data, &size) != S_OK) return false;
        auto vertices = static_cast<D3DTLVERTEX *>(data);
        bool ok = vertices && size == 4 * sizeof(*vertices);
        for (int i = 0; ok && i < 4; ++i) ok = vertices[i].color == color && vertices[i].rhw == 1;
        return dst->Unlock() == S_OK && ok;
    };
    TEST(light_process_off, process(0, 0xff000000));
    TEST(light_process_on, process(D3DLIGHT_ACTIVE, 0xffff0000));
    TEST(light_buffers, src->Release() == 0 && dst->Release() == 0);
    lamp.dwSize = sizeof(D3DLIGHT);
    lamp.dcvColor.r = 0;
    lamp.dcvColor.g = 1;
    TEST(light_pair, green->SetLight(input) == S_OK && v->AddLight(green) == S_OK && shade(0xffffff00));
    TEST(light_inset, dev->SetCurrentViewport(part) == S_OK && shade(0xffffff00, 0xff000000));
    TEST(light_restore, dev->SetCurrentViewport(v) == S_OK && shade(0xffffff00));
    TEST(light_green, v->DeleteLight(red) == S_OK && red->Release() == 0 && shade(0xff00ff00));
    lamp.dltType = D3DLIGHT_POINT;
    lamp.dvPosition.z = -2;
    lamp.dvRange = 1;
    lamp.dvAttenuation0 = 1;
    TEST(light_legacy_range, green->SetLight(input) == S_OK && shade(0xff00d000));
    lamp.dwSize = sizeof(lamp);
    TEST(light_range, green->SetLight(input) == S_OK && shade(0xff000000));
    lamp.dvRange = 100;
    TEST(light_point, green->SetLight(input) == S_OK && shade(0xff00d000));
    lamp.dltType = D3DLIGHT_SPOT;
    lamp.dvTheta = 1.6f;
    lamp.dvPhi = 2;
    lamp.dvFalloff = 1;
    lamp.dvDirection.z = -1;
    TEST(light_away, green->SetLight(input) == S_OK && shade(0xff000000));
    lamp.dvDirection.z = 1;
    TEST(light_spot, green->SetLight(input) == S_OK && shade(0xff00d000));
    lamp.dltType = D3DLIGHT_PARALLELPOINT;
    lamp.dvPosition.x = 2;
    TEST(light_parallel, green->SetLight(input) == S_OK && shade(0xff00b400));
    TEST(light_detach, v->DeleteLight(green) == S_OK && green->Release() == 0 && shade(0xff000000));
    TEST(material_drop, dev->SetLightState(D3DLIGHTSTATE_MATERIAL, 0) == S_OK && material->Release() == 0);
    TEST(clear, v->Clear2(0, nullptr, D3DCLEAR_TARGET, 0xff102f58, 1, 0) == S_OK);
    TEST(partial, part->Clear2(1, &rect, D3DCLEAR_TARGET, 0xffe83416, 1, 0) == S_OK);
    TEST(clipped, pixels(target, 0xff102f58, false, 0xffe83416));
    TEST(switch, dev->SetCurrentViewport(part) == S_OK && refs(v) == 2 && refs(part) == 3);
    TEST(remove, dev->DeleteViewport(part) == S_OK && refs(part) == 1 &&
                 dev->GetCurrentViewport(&out) == D3DERR_NOCURRENTVIEWPORT);
    TEST(detached, part->Clear2(1, &rect, 1, 0, 1, 0) == D3DERR_VIEWPORTHASNODEVICE &&
                   part->GetViewport2(&got) == S_OK && got.dwX == 8);
    TEST(missing, dev->DeleteViewport(part) == E_INVALIDARG && part->Release() == 0);
    TEST(reselect, dev->SetCurrentViewport(v) == S_OK);
    DWORD state = 0;
    TEST(cull, dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK &&
               dev->GetRenderState(D3DRENDERSTATE_CULLMODE, &state) == S_OK && state == D3DCULL_NONE);
    TEST(scene, dev->EndScene() == D3DERR_SCENE_NOT_IN_SCENE);
    IDirectDrawSurface4 *s = nullptr;
    IDirect3DTexture2 *tx = nullptr, *bound = nullptr;
    d.ddsCaps.dwCaps = DDSCAPS_TEXTURE;
    d.dwWidth = d.dwHeight = 4;
    TEST(texture, dd->CreateSurface(&d, &s, nullptr) == S_OK && pixels(s, 0xff00cc11, true));
    TEST(texture2, s->QueryInterface(IID_IDirect3DTexture2, (void **)&tx) == S_OK && refs(s) == 2);
    TEST(bind, dev->SetTexture(0, tx) == S_OK && refs(s) == 3);
    TEST(get_texture, dev->GetTexture(0, &bound) == S_OK && bound == tx && bound->Release() == 3);
    TEST(stage, dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_CLAMP) == S_OK &&
                dev->GetTextureStageState(0, D3DTSS_ADDRESSU, &state) == S_OK && state == D3DTADDRESS_CLAMP);
    TEST(validate, dev->ValidateDevice(&state) == S_OK && state == 1);
    struct Vertex { float x, y, z, w; DWORD diffuse, specular; float u, v; };
    static Vertex quad[] = {
        {-.5f,-.5f,0,1,~0u,0,0,0}, {79.5f,-.5f,0,1,~0u,0,1,0},
        {-.5f,63.5f,0,1,~0u,0,0,1}, {79.5f,63.5f,0,1,~0u,0,1,1},
    };
    static WORD indices[] = {0, 1, 2, 2, 1, 3};
    TEST(begin, dev->BeginScene() == S_OK && dev->BeginScene() == D3DERR_SCENE_IN_SCENE);
    TEST(draw, dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DFVF_TLVERTEX, quad, 4, 0) == S_OK &&
               dev->EndScene() == S_OK);
    TEST(sample, pixels(target, 0xff00cc11));
    IDirectDrawSurface4 *map = nullptr;
    IDirect3DTexture2 *light = nullptr;
    TEST(pair_surface, dd->CreateSurface(&d, &map, nullptr) == S_OK &&
         map->QueryInterface(IID_IDirect3DTexture2, (void **)&light) == S_OK);
    if (light_maps(dev, hw, map, light, tx, [target](DWORD rgb) { return pixels(target, rgb); })) return 1;
    TEST(pair_retained, light->Release() == 2);
    IDirectDrawSurface4 *staging = nullptr;
    IDirect3DTexture2 *source = nullptr;
    d.ddsCaps.dwCaps |= DDSCAPS_SYSTEMMEMORY;
    TEST(staging, dd->CreateSurface(&d, &staging, nullptr) == S_OK && pixels(staging, 0xff4821bb, true));
    TEST(source, staging->QueryInterface(IID_IDirect3DTexture2, (void **)&source) == S_OK);
    TEST(load, tx->Load(source) == S_OK && source->Release() == 1 && staging->Release() == 0);
    TEST(update, pixels(s, 0xff4821bb));
    TEST(indexed, dev->BeginScene() == S_OK &&
                  dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, D3DFVF_TLVERTEX, quad, 4, indices, 6, 0) == S_OK &&
                  dev->EndScene() == S_OK);
    TEST(updated, pixels(target, 0xff4821bb));
    TEST(unbind, dev->SetTexture(0, nullptr) == S_OK && tx->Release() == 1 && s->Release() == 0);
    TEST(no_batch, dev->Vertex(quad) == E_INVALIDARG && dev->Index(0) == E_INVALIDARG &&
                   dev->End(0) == E_INVALIDARG);
    TEST(assemble, dev->BeginScene() == S_OK && dev->Begin(D3DPT_TRIANGLESTRIP, D3DFVF_TLVERTEX, 0) == S_OK);
    for (UINT i = 0; i < 4; ++i) {
        quad[i].diffuse = 0xff224466;
        if (dev->Vertex(quad + i) != S_OK) return 1;
        quad[i].diffuse = 0xffcc4411;
    }
    TEST(vertices, dev->End(0) == S_OK && dev->EndScene() == S_OK);
    TEST(snapshot, pixels(target, 0xff224466));
    TEST(assemble_indexed, dev->BeginScene() == S_OK &&
         dev->BeginIndexed(D3DPT_TRIANGLELIST, D3DFVF_TLVERTEX, quad, 4, 0) == S_OK);
    for (WORD i : indices) if (dev->Index(i) != S_OK) return 1;
    for (auto &vertex : quad) vertex.diffuse = 0xff228844;
    TEST(indices, dev->End(0) == S_OK && dev->EndScene() == S_OK);
    TEST(indexed_source, pixels(target, 0xff228844));
    struct Position { float x, y, z; DWORD padding; };
    Position corners[] = {{-1,1,0,1},{1,1,0,1},{-1,-1,0,1},{1,-1,0,1}};
    DWORD colors[] = {0xff1044cc,0xff1044cc,0xff1044cc,0xff1044cc};
    D3DDRAWPRIMITIVESTRIDEDDATA streams = {};
    streams.position = {corners, sizeof(Position)};
    streams.diffuse = {colors, sizeof(DWORD)};
    constexpr DWORD fvf = D3DFVF_XYZ | D3DFVF_DIFFUSE;
    TEST(strided, dev->BeginScene() == S_OK &&
         dev->DrawPrimitiveStrided(D3DPT_TRIANGLESTRIP, fvf, &streams, 4, D3DDP_DONOTLIGHT) == S_OK &&
         dev->EndScene() == S_OK);
    TEST(strided_color, pixels(target, 0xff1044cc));
    for (auto &c : colors) c = 0xffdd6600;
    TEST(strided_indexed, dev->BeginScene() == S_OK &&
         dev->DrawIndexedPrimitiveStrided(D3DPT_TRIANGLELIST, fvf, &streams, 4, indices, 6, D3DDP_DONOTLIGHT) == S_OK &&
         dev->EndScene() == S_OK);
    TEST(strided_update, pixels(target, 0xffdd6600));
    struct Solid { float x, y, z, w; DWORD diffuse; };
    static Solid box[] = {
        {7.5f,7.5f,0,1,0xffe83416}, {39.5f,7.5f,0,1,0xffe83416},
        {7.5f,31.5f,0,1,0xffe83416}, {39.5f,31.5f,0,1,0xffe83416},
    };
    D3DVERTEXBUFFERDESC vb = {sizeof(vb), D3DVBCAPS_SYSTEMMEMORY, D3DFVF_XYZRHW | D3DFVF_DIFFUSE, 4};
    IDirect3DVertexBuffer *buffer = nullptr;
    TEST(buffer, api->CreateVertexBuffer(&vb, &buffer, 0, nullptr) == S_OK);
    DWORD bytes = 0;
    void *write = nullptr;
    TEST(lock, buffer->Lock(DDLOCK_WRITEONLY, &write, &bytes) == S_OK && bytes == sizeof(box));
    for (int i = 0; i < 4; ++i) static_cast<Solid *>(write)[i] = box[i];
    TEST(unlock, buffer->Unlock() == S_OK && buffer->Optimize(dev, 0) == S_OK);
    TEST(background, v->Clear2(1, &rect, D3DCLEAR_TARGET, 0xff102f58, 1, 0) == S_OK);
    TEST(vb, dev->BeginScene() == S_OK && dev->DrawPrimitiveVB(D3DPT_TRIANGLESTRIP, buffer, 0, 4, 0) == S_OK &&
             dev->EndScene() == S_OK && refs(buffer) == 2);
    TEST(vb_pixels, pixels(target, 0xff102f58, false, 0xffe83416));
    TEST(reset, v->Clear2(1, &rect, D3DCLEAR_TARGET, 0xff102f58, 1, 0) == S_OK);
    TEST(vb_indexed, dev->BeginScene() == S_OK &&
                     dev->DrawIndexedPrimitiveVB(D3DPT_TRIANGLELIST, buffer, indices, 6, 0) == S_OK &&
                     dev->EndScene() == S_OK);
#endif
    TEST(readback, pixels(target, 0xff102f58, false, 0xffe83416));
    RECT dest = {200, 200, 280, 264};
    TEST(present, primary->Blt(&dest, target, nullptr, DDBLT_WAIT, nullptr) == S_OK);
    Sleep(1200);
#ifndef _WIN64
    TEST(teardown, dev->Release() == 0 && buffer->Release() == 0);
    TEST(pair_teardown, map->Release() == 0);
    TEST(remaining, refs(v) == 1 && v->Clear2(1, &rect, 1, 0, 1, 0) == D3DERR_VIEWPORTHASNODEVICE &&
                    v->Release() == 0);
#endif
    TEST(preserved, pixels(target, 0xff102f58, false, 0xffe83416));
    TEST(release, target->Release() == 0 && primary->Release() == 0);
    HDC dc = GetDC(window);
    TEST(window_pixels, dc && GetPixel(dc, 9, 9) == RGB(0xe8, 0x34, 0x16) &&
                        GetPixel(dc, 41, 31) == RGB(0x10, 0x2f, 0x58));
#ifndef _WIN64
    TEST(api_release, api->Release() == 1);
#endif
    TEST(close, ReleaseDC(window, dc) && dd->Release() == 0 && DestroyWindow(window));
    return 0;
}
