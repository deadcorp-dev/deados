// Original IDirect3D and execute buffers using the Windows SDK legacy interfaces.
#define DIRECTDRAW_VERSION 0x0500
#define DIRECT3D_VERSION 0x0500
#include <windows.h>
#include <ddraw.h>
#include <d3d.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("one_" #name, !!(condition))) return 1; } while (0)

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
static_assert(sizeof(D3DEXECUTEBUFFERDESC) == 20 && offsetof(D3DEXECUTEBUFFERDESC, lpData) == 16);
static_assert(sizeof(D3DEXECUTEDATA) == 48 && offsetof(D3DEXECUTEDATA, dsStatus) == 24);
static_assert(sizeof(D3DINSTRUCTION) == 4 && sizeof(D3DPROCESSVERTICES) == 16 && sizeof(D3DTRIANGLE) == 8);
static_assert(sizeof(D3DMATRIX) == 64 && offsetof(D3DMATRIX, _41) == 48);
static_assert(sizeof(D3DMATRIXHANDLE) == 4 && sizeof(D3DMATRIXLOAD) == 8);
static_assert(sizeof(D3DMATRIXMULTIPLY) == 12 && offsetof(D3DMATRIXMULTIPLY, hSrcMatrix2) == 8);
static_assert(sizeof(D3DSTATE) == 8 && offsetof(D3DSTATE, dwArg) == 4);
static_assert(sizeof(D3DVIEWPORT) == 44 && offsetof(D3DVIEWPORT, dvScaleX) == 20);

struct Vertex { float x,y,z,rhw; DWORD diffuse,specular; float u,v; };
struct Stream {
    Vertex vertices[4];
    D3DINSTRUCTION multiply;
    D3DMATRIXMULTIPLY product;
    D3DINSTRUCTION transforms;
    D3DSTATE matrices[3];
    D3DINSTRUCTION state;
    D3DSTATE cull;
    D3DINSTRUCTION copy;
    D3DPROCESSVERTICES process;
    D3DINSTRUCTION condition;
    D3DBRANCH skip;
    D3DINSTRUCTION triangles;
    D3DTRIANGLE faces[2];
    D3DINSTRUCTION set;
    D3DSTATUS status;
    D3DINSTRUCTION end;
    D3DINSTRUCTION load;
    D3DMATRIXLOAD assign;
    D3DINSTRUCTION stop;
};
static bool same(const D3DMATRIX &a, const D3DMATRIX &b) {
    return a._11 == b._11 && a._12 == b._12 && a._13 == b._13 && a._14 == b._14 &&
           a._21 == b._21 && a._22 == b._22 && a._23 == b._23 && a._24 == b._24 &&
           a._31 == b._31 && a._32 == b._32 && a._33 == b._33 && a._34 == b._34 &&
           a._41 == b._41 && a._42 == b._42 && a._43 == b._43 && a._44 == b._44;
}

static void emit(Stream *p, DWORD color, float left, float top, float right, float bottom) {
    p->vertices[0] = {left, top, 0,1,color};
    p->vertices[1] = {right,top, 0,1,color};
    p->vertices[2] = {left, bottom, 0,1,color};
    p->vertices[3] = {right,bottom, 0,1,color};
    p->state = {D3DOP_STATERENDER, sizeof(D3DSTATE), 1};
    p->cull.drstRenderStateType = D3DRENDERSTATE_CULLMODE;
    p->cull.dwArg[0] = D3DCULL_NONE;
    p->copy = {D3DOP_PROCESSVERTICES, sizeof(D3DPROCESSVERTICES), 1};
    p->process = {D3DPROCESSVERTICES_COPY, 0, 0, 4};
    p->condition = {D3DOP_BRANCHFORWARD, sizeof(D3DBRANCH), 1};
    p->skip = {0, 0, TRUE, offsetof(Stream, set) - offsetof(Stream, condition)};
    p->triangles = {D3DOP_TRIANGLE, sizeof(D3DTRIANGLE), 2};
    p->faces[0] = {0, 1, 2, D3DTRIFLAG_EDGEENABLETRIANGLE};
    p->faces[1] = {2, 1, 3, D3DTRIFLAG_EDGEENABLETRIANGLE};
    p->set = {D3DOP_SETSTATUS, sizeof(D3DSTATUS), 1};
    p->status = {D3DSETSTATUS_STATUS, 0x106, {2, 3, 5, 6}};
    p->end = {D3DOP_EXIT, 0, 0};
}

static HRESULT CALLBACK device(GUID *id, char *, char *, D3DDEVICEDESC *hw, D3DDEVICEDESC *sw, void *ctx) {
    if (*id == IID_IDirect3DHALDevice && hw->dwSize == 172 && sw->dwSize == 172 &&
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

static bool pixels(IDirectDrawSurface *surface, DWORD color, bool write = false, DWORD box = 0,
                   bool centered = false) {
    DDSURFACEDESC d = {sizeof(d)};
    if (surface->Lock(nullptr, &d, DDLOCK_WAIT | (write ? 0 : DDLOCK_READONLY), nullptr) != S_OK)
        return false;
    bool ok = d.lpSurface && d.lPitch >= LONG(d.dwWidth * 4);
    for (UINT y = 0; ok && y < d.dwHeight; ++y) {
        auto row = reinterpret_cast<DWORD *>(static_cast<BYTE *>(d.lpSurface) + y * d.lPitch);
        for (UINT x = 0; x < d.dwWidth; ++x) {
            bool inside = centered ? x >= 20 && x < 60 && y >= 16 && y < 48
                                   : x >= 8 && x < 40 && y >= 8 && y < 32;
            DWORD expected = box && inside ? box : color;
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
    IDirectDraw *dd = nullptr;
    IDirect3D *api = nullptr;
    TEST(create, create && create(nullptr, &dd, nullptr) == S_OK);
#ifdef _WIN64
    TEST(no_api, dd->QueryInterface(IID_IDirect3D, (void **)&api) == E_NOINTERFACE);
#else
    TEST(api, dd->QueryInterface(IID_IDirect3D, (void **)&api) == S_OK && refs(dd) == 2 && refs(api) == 2);
    bool found = false;
    TEST(enum, api->EnumDevices(device, &found) == S_OK && found);
#endif
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"OneWindow";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    HWND window = CreateWindowExW(0, cls.lpszClassName, L"Direct3D 1", WS_POPUP | WS_VISIBLE,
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
    IDirect3DDevice *dev = nullptr, *again = nullptr;
    TEST(hal, target->QueryInterface(IID_IDirect3DHALDevice, (void **)&dev) == S_OK &&
              refs(target) == 2 && refs(dev) == 2);
    TEST(again, target->QueryInterface(IID_IDirect3DHALDevice, (void **)&again) == S_OK &&
                again == dev && again->Release() == 2);
    IUnknown *u = nullptr;
    TEST(identity, dev->QueryInterface(IID_IUnknown, (void **)&u) == S_OK &&
                   u == static_cast<IUnknown *>(target) && u->Release() == 2);
    IDirect3D *parent = nullptr;
    TEST(parent, dev->GetDirect3D(&parent) == S_OK && parent == api && parent->Release() == 2);
    D3DDEVICEDESC hw = {sizeof(hw)}, sw = {sizeof(sw)};
    TEST(get_caps, dev->GetCaps(&hw, &sw) == S_OK && hw.dwSize == 252 && sw.dwSize == 252);
    found = false;
    TEST(formats, dev->EnumTextureFormats(format, &found) == S_OK && found);

    IDirect3DViewport *v = nullptr;
    D3DVIEWPORT info = {sizeof(info),0,0,80,64,40,32,1,1,0,1}, got = {sizeof(got)};
    TEST(view, api->CreateViewport(&v, nullptr) == S_OK);
    TEST(detached, v->SetViewport(&info) == D3DERR_VIEWPORTHASNODEVICE);
    TEST(add, dev->AddViewport(v) == S_OK && refs(v) == 2);
    TEST(viewport, v->SetViewport(&info) == S_OK && v->GetViewport(&got) == S_OK &&
                   got.dwWidth == 80 && got.dvScaleX == 40 && got.dvScaleY == 32);
    if (light_objects(api, v)) return 1;
    IDirect3DMaterial *mat = nullptr;
    D3DMATERIAL data = {sizeof(data)};
    D3DMATERIALHANDLE bg = 0;
    data.diffuse.r = data.diffuse.a = 1;
    TEST(material, api->CreateMaterial(&mat, nullptr) == S_OK && mat->SetMaterial(&data) == S_OK);
    TEST(handle, mat->GetHandle(dev, &bg) == S_OK && bg && refs(mat) == 1);
    TEST(background, v->SetBackground(bg) == S_OK && v->Clear(0, nullptr, D3DCLEAR_TARGET) == S_OK &&
                     pixels(target, 0xffff0000));

    // D3DOP_STATELIGHT selects a material and global ambient color.
    // Re-executing the same stream must use the current viewport lights.
    struct LitStream {
        struct { float x,y,z,nx,ny,nz,u,v; } vertices[4];
        D3DINSTRUCTION lighting;
        D3DSTATE states[2];
        D3DINSTRUCTION render;
        D3DSTATE cull;
        D3DINSTRUCTION process;
        D3DPROCESSVERTICES operation;
        D3DINSTRUCTION triangles;
        D3DTRIANGLE faces[2];
        D3DINSTRUCTION end;
    };
    static_assert(offsetof(LitStream, lighting) == 4 * sizeof(D3DVERTEX));
    IDirect3DExecuteBuffer *lit = nullptr;
    D3DEXECUTEBUFFERDESC descLight = {sizeof(descLight), D3DDEB_BUFSIZE, 0, sizeof(LitStream)};
    D3DEXECUTEBUFFERDESC mapped = {sizeof(mapped)};
    TEST(light_stream, dev->CreateExecuteBuffer(&descLight, &lit, nullptr) == S_OK &&
                       lit->Lock(&mapped) == S_OK && mapped.lpData);
    auto ls = static_cast<LitStream *>(mapped.lpData);
    ls->vertices[0] = {-1,1,0,0,0,-1};
    ls->vertices[1] = {1,1,0,0,0,-1};
    ls->vertices[2] = {-1,-1,0,0,0,-1};
    ls->vertices[3] = {1,-1,0,0,0,-1};
    ls->lighting = {D3DOP_STATELIGHT, sizeof(D3DSTATE), 2};
    ls->states[0].dlstLightStateType = D3DLIGHTSTATE_MATERIAL;
    ls->states[0].dwArg[0] = bg;
    ls->states[1].dlstLightStateType = D3DLIGHTSTATE_AMBIENT;
    ls->states[1].dwArg[0] = 0xff0000ff;
    ls->render = {D3DOP_STATERENDER, sizeof(D3DSTATE), 1};
    ls->cull.drstRenderStateType = D3DRENDERSTATE_CULLMODE;
    ls->cull.dwArg[0] = D3DCULL_NONE;
    ls->process = {D3DOP_PROCESSVERTICES, sizeof(D3DPROCESSVERTICES), 1};
    ls->operation = {D3DPROCESSVERTICES_TRANSFORMLIGHT, 0, 0, 4};
    ls->triangles = {D3DOP_TRIANGLE, sizeof(D3DTRIANGLE), 2};
    ls->faces[0] = {0, 1, 2, D3DTRIFLAG_EDGEENABLETRIANGLE};
    ls->faces[1] = {2, 1, 3, D3DTRIFLAG_EDGEENABLETRIANGLE};
    ls->end = {D3DOP_EXIT, 0, 0};
    D3DEXECUTEDATA litInfo = {sizeof(litInfo)};
    litInfo.dwVertexCount = 4;
    litInfo.dwInstructionOffset = offsetof(LitStream, lighting);
    litInfo.dwInstructionLength = sizeof(LitStream) - litInfo.dwInstructionOffset;
    IDirect3DLight *sun = nullptr;
    D3DLIGHT light = {sizeof(light)};
    light.dltType = D3DLIGHT_DIRECTIONAL;
    light.dcvColor.r = 1;
    light.dvDirection.z = 1;
    data.ambient.b = 1;
    TEST(light_prepare, lit->Unlock() == S_OK && lit->SetExecuteData(&litInfo) == S_OK &&
                        mat->SetMaterial(&data) == S_OK && api->CreateLight(&sun, nullptr) == S_OK &&
                        sun->Initialize(api) == DDERR_ALREADYINITIALIZED &&
                        sun->SetLight(&light) == S_OK && v->AddLight(sun) == S_OK);
    auto shade = [&](DWORD expected) {
        return dev->BeginScene() == S_OK && dev->Execute(lit, v, D3DEXECUTE_UNCLIPPED) == S_OK &&
               dev->EndScene() == S_OK && pixels(target, expected);
    };
    TEST(light_transform, shade(0xffff00ff));
    TEST(light_ambient, v->DeleteLight(sun) == S_OK && shade(0xff0000ff));
    TEST(light_release, sun->Release() == 0 && lit->Release() == 0);

    D3DMATRIXHANDLE world = 0, view = 0, projection = 0;
    D3DMATRIX identity = {}, scale = {}, shift = {}, product = {}, matrix = {};
    identity._11 = identity._22 = identity._33 = identity._44 = 1;
    scale = shift = identity;
    scale._11 = scale._22 = 2;
    shift._41 = -0.5f;
    shift._42 = 0.5f;
    product = scale;
    product._41 = -0.5f;
    product._42 = 0.5f;
    TEST(matrix_create, dev->CreateMatrix(&world) == S_OK && world && world != bg &&
                        dev->CreateMatrix(&view) == S_OK && view && view != world &&
                        dev->CreateMatrix(&projection) == S_OK && projection &&
                        projection != world && projection != view && refs(dev) == 2);
    TEST(matrix_initial, dev->GetMatrix(world, &matrix) == S_OK && same(matrix, identity));
    TEST(matrix_set, dev->SetMatrix(view, &shift) == S_OK &&
                     dev->SetMatrix(projection, &scale) == S_OK &&
                     dev->GetMatrix(view, &matrix) == S_OK && same(matrix, shift));
    IDirect3DExecuteBuffer *buffer = nullptr;
    D3DEXECUTEBUFFERDESC spec = {sizeof(spec), D3DDEB_BUFSIZE, 0, sizeof(Stream)};
    TEST(buffer, dev->CreateExecuteBuffer(&spec, &buffer, nullptr) == S_OK &&
                 refs(dev) == 2 && refs(buffer) == 1);
    D3DEXECUTEDATA ed = {sizeof(ed)}, read = {sizeof(read)};
    TEST(initial, buffer->GetExecuteData(&read) == S_OK && !read.dwSize &&
                  !read.dwVertexCount && !read.dwInstructionLength);
    TEST(size, buffer->SetExecuteData(&read) == E_INVALIDARG);
    D3DEXECUTEBUFFERDESC lock = {}, second = {sizeof(second)};
    TEST(bad_lock, buffer->Lock(&lock) == E_INVALIDARG && buffer->Unlock() == D3DERR_EXECUTE_NOT_LOCKED);
    lock.dwSize = sizeof(lock);
    TEST(map, buffer->Lock(&lock) == S_OK && lock.lpData && lock.dwBufferSize == sizeof(Stream) &&
              lock.dwFlags == D3DDEB_LPDATA && !lock.dwCaps);
    TEST(double, buffer->Lock(&second) == D3DERR_EXECUTE_LOCKED);
    auto stream = static_cast<Stream *>(lock.lpData);
    // The first stream copies scale into world. Multiply in place by
    // shift in the next stream. World, view and projection then give
    // (4x - 2, 4y + 2), mapping this off-center quad to the full target.
    stream->load = {D3DOP_MATRIXLOAD, sizeof(D3DMATRIXLOAD), 1};
    stream->assign = {world, projection};
    stream->stop = {D3DOP_EXIT, 0, 0};
    stream->multiply = {D3DOP_MATRIXMULTIPLY, sizeof(D3DMATRIXMULTIPLY), 1};
    stream->product = {world, world, view};
    stream->transforms = {D3DOP_STATETRANSFORM, sizeof(D3DSTATE), 3};
    stream->matrices[0].dtstTransformStateType = D3DTRANSFORMSTATE_WORLD;
    stream->matrices[0].dwArg[0] = world;
    stream->matrices[1].dtstTransformStateType = D3DTRANSFORMSTATE_VIEW;
    stream->matrices[1].dwArg[0] = view;
    stream->matrices[2].dtstTransformStateType = D3DTRANSFORMSTATE_PROJECTION;
    stream->matrices[2].dwArg[0] = projection;
    emit(stream, 0xff335599, .25f, -.25f, .75f, -.75f);
    for (Vertex &p : stream->vertices) p.rhw = 0; // D3DLVERTEX reserved field
    stream->process.dwFlags = D3DPROCESSVERTICES_TRANSFORM;
    ed.dwVertexCount = 4;
    ed.dwInstructionOffset = offsetof(Stream, multiply);
    ed.dwInstructionLength = sizeof(Stream) - ed.dwInstructionOffset;
    TEST(configure, buffer->SetExecuteData(&ed) == S_OK);
    TEST(unmap, buffer->Unlock() == S_OK && buffer->Unlock() == D3DERR_EXECUTE_NOT_LOCKED);
    read.dwSize = sizeof(read);
    TEST(read, buffer->GetExecuteData(&read) == S_OK && read.dwSize == sizeof(ed) &&
               read.dwVertexCount == 4 && read.dwInstructionOffset == ed.dwInstructionOffset &&
               read.dwInstructionLength == ed.dwInstructionLength);
    D3DEXECUTEDATA load = ed;
    load.dwInstructionOffset = offsetof(Stream, load);
    load.dwInstructionLength = sizeof(Stream) - load.dwInstructionOffset;
    TEST(matrix_stream, buffer->SetExecuteData(&load) == S_OK && dev->BeginScene() == S_OK);
    // This Windows HAL reports E_FAIL after copying the matrix.
    TEST(matrix_load, dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == E_FAIL &&
                      dev->EndScene() == S_OK && dev->GetMatrix(world, &matrix) == S_OK &&
                      same(matrix, scale) && buffer->SetExecuteData(&ed) == S_OK);
    TEST(outside, dev->EndScene() == D3DERR_SCENE_NOT_IN_SCENE);
    TEST(begin, dev->BeginScene() == S_OK && dev->BeginScene() == D3DERR_SCENE_IN_SCENE);
    TEST(transform, dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == S_OK && dev->EndScene() == S_OK);
    TEST(transformed, pixels(target, 0xff335599));
    TEST(status, buffer->GetExecuteData(&read) == S_OK && read.dsStatus.dwStatus == 0x106 &&
                 !read.dsStatus.dwFlags && refs(buffer) == 1 && refs(v) == 2);
    TEST(matrix_product, dev->GetMatrix(world, &matrix) == S_OK && same(matrix, product));
    ed.dwInstructionOffset = offsetof(Stream, state);
    ed.dwInstructionLength = offsetof(Stream, load) - ed.dwInstructionOffset;
    TEST(matrix_bound, buffer->SetExecuteData(&ed) == S_OK && dev->SetMatrix(world, &identity) == S_OK);
    TEST(matrix_clear, v->Clear(0, nullptr, D3DCLEAR_TARGET) == S_OK && pixels(target, 0xffff0000));
    TEST(matrix_center, dev->BeginScene() == S_OK && dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == S_OK &&
                        dev->EndScene() == S_OK && pixels(target, 0xffff0000, false, 0xff335599, true));
    TEST(matrix_restore, dev->SetMatrix(world, &product) == S_OK && dev->BeginScene() == S_OK &&
                         dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == S_OK && dev->EndScene() == S_OK &&
                         pixels(target, 0xff335599));
    TEST(matrix_delete, dev->DeleteMatrix(world) == S_OK);
    TEST(matrix_retained, v->Clear(0, nullptr, D3DCLEAR_TARGET) == S_OK && pixels(target, 0xffff0000) &&
                          dev->BeginScene() == S_OK && dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == S_OK &&
                          dev->EndScene() == S_OK && pixels(target, 0xff335599));
    TEST(remap, buffer->Lock(&lock) == S_OK);
    stream = static_cast<Stream *>(lock.lpData);
    emit(stream, 0xff102f58, -.5f, -.5f, 79.5f, 63.5f);
    stream->skip.bNegate = FALSE;
    stream->status.dwStatus = 0x207;
    TEST(branch, buffer->Unlock() == S_OK && dev->BeginScene() == S_OK &&
                 dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == S_OK && dev->EndScene() == S_OK);
    TEST(skipped, pixels(target, 0xff335599) && buffer->GetExecuteData(&read) == S_OK &&
                  read.dsStatus.dwStatus == 0x207);
    TEST(rewrite, buffer->Lock(&lock) == S_OK);
    static_cast<Stream *>(lock.lpData)->skip.bNegate = TRUE;
    TEST(copy, buffer->Unlock() == S_OK && dev->BeginScene() == S_OK &&
               dev->Execute(buffer, v, D3DEXECUTE_UNCLIPPED) == S_OK && dev->EndScene() == S_OK &&
               pixels(target, 0xff102f58));
    TEST(edit, buffer->Lock(&lock) == S_OK);
    emit(static_cast<Stream *>(lock.lpData), 0xffe83416, 7.5f, 7.5f, 39.5f, 31.5f);
    TEST(box, buffer->Unlock() == S_OK && dev->BeginScene() == S_OK &&
              dev->Execute(buffer, v, D3DEXECUTE_CLIPPED) == S_OK && dev->EndScene() == S_OK);
#endif
    TEST(readback, pixels(target, 0xff102f58, false, 0xffe83416));
    RECT dest = {200, 200, 280, 264};
    TEST(present, primary->Blt(&dest, target, nullptr, DDBLT_WAIT, nullptr) == S_OK);
    Sleep(1200);
#ifndef _WIN64
    TEST(buffer_release, buffer->GetExecuteData(&read) == S_OK && read.dsStatus.dwStatus == 0x106 &&
                         buffer->Release() == 0);
    TEST(kept, dev->Release() == 1 && refs(v) == 2 &&
               target->QueryInterface(IID_IDirect3DHALDevice, (void **)&again) == S_OK &&
               again == dev && refs(target) == 2);
    TEST(matrix_lifetime, again->GetMatrix(projection, &matrix) == S_OK && same(matrix, scale) &&
                          again->DeleteMatrix(projection) == S_OK && again->DeleteMatrix(view) == S_OK);
    TEST(teardown, mat->Release() == 0 && again->Release() == 1 && api->Release() == 1);
#endif
    TEST(preserved, pixels(target, 0xff102f58, false, 0xffe83416));
    TEST(release, target->Release() == 0 && primary->Release() == 0);
#ifndef _WIN64
    TEST(view_orphan, v->SetViewport(&info) == D3DERR_VIEWPORTHASNODEVICE && v->Release() == 0);
#endif
    HDC dc = GetDC(window);
    TEST(window_pixels, dc && GetPixel(dc, 9, 9) == RGB(0xe8, 0x34, 0x16) &&
                        GetPixel(dc, 41, 31) == RGB(0x10, 0x2f, 0x58));
    TEST(close, ReleaseDC(window, dc) && dd->Release() == 0 && DestroyWindow(window));
    return 0;
}
