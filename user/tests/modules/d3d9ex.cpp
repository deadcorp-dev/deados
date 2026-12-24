// An unchanged Windows SDK executable runs on native Windows and DeadOS.
#include <windows.h>
#include <d3d9.h>

extern "C" bool d3d9_report(const char *, bool);
#define TEST(name, condition) \
    do { if (!d3d9_report("ex_" #name, !!(condition))) return 1; } while (0)

#ifdef DEADOS_GRAPHICS_SUITE
#include "d3d9_shaders.h"
#endif
#include "d3d_stages.h"
#include "d3d_spot.h"
#include "d3d9_stretch.h"

static_assert(sizeof(D3DDISPLAYMODEEX) == 24 && offsetof(D3DDISPLAYMODEEX, ScanLineOrdering) == 20);
static_assert(sizeof(D3DDISPLAYMODEFILTER) == 12 && offsetof(D3DDISPLAYMODEFILTER, Format) == 4);
static constexpr D3DFORMAT format = D3DFMT_X8R8G8B8;
static constexpr DWORD foreground = 0xffe83416;

static bool completed(IDirect3DQuery9 *query, DWORD expected) {
    DWORD value = ~0u;
    if (query->Issue(D3DISSUE_END) != D3D_OK) return false;
    for (unsigned i = 0; i < 10000; ++i) {
        HRESULT hr = query->GetData(&value, sizeof(value), D3DGETDATA_FLUSH);
        if (hr != S_FALSE) return hr == S_OK && value == expected;
        Sleep(0);
    }
    return false;
}

static bool draw(IDirect3DDevice9Ex *device, DWORD background, IDirect3DQuery9 *event = nullptr) {
    // Half-pixel offsets place all sample centers strictly inside or outside.
    struct Vertex { float x, y, z, w; DWORD color; };
    static const Vertex vertices[] = {
        {7.5f, 7.5f, 0, 1, foreground}, {39.5f, 7.5f, 0, 1, foreground},
        {7.5f, 31.5f, 0, 1, foreground}, {39.5f, 31.5f, 0, 1, foreground},
    };
    return device->Clear(0, nullptr, D3DCLEAR_TARGET, background, 1, 0) == D3D_OK &&
           (!event || completed(event, TRUE)) &&
           device->BeginScene() == D3D_OK &&
           device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, sizeof(Vertex)) == D3D_OK &&
           device->EndScene() == D3D_OK;
}

static bool pixels(IDirect3DDevice9Ex *device, IDirect3DSurface9 *source, UINT width, UINT height,
                   DWORD background, bool rectangle, DWORD left = 0) {
    IDirect3DSurface9 *copy = nullptr;
    if (device->CreateOffscreenPlainSurfaceEx(width, height, format, D3DPOOL_SYSTEMMEM,
                                              &copy, nullptr, 0) != D3D_OK)
        return false;
    D3DLOCKED_RECT lock = {};
    bool ok = device->GetRenderTargetData(source, copy) == D3D_OK &&
              copy->LockRect(&lock, nullptr, D3DLOCK_READONLY) == D3D_OK;
    if (ok) {
        for (UINT y = 0; y < height; ++y) {
            auto line = static_cast<const BYTE *>(lock.pBits) + y * lock.Pitch;
            for (UINT x = 0; x < width; ++x) {
                bool inside = rectangle && x >= 8 && x < 40 && y >= 8 && y < 32;
                DWORD actual = reinterpret_cast<const DWORD *>(line)[x];
                DWORD expected = left && x < width / 2 ? left : inside ? foreground : background;
                ok &= ((actual ^ expected) & 0xffffff) == 0;
            }
        }
        ok &= copy->UnlockRect() == D3D_OK;
    }
    return copy->Release() == 0 && ok;
}

extern "C" int d3d9_probe(HINSTANCE instance) {
    IDirect3D9Ex *api = reinterpret_cast<IDirect3D9Ex *>(1);
    TEST(version, Direct3DCreate9Ex(0, &api) == D3DERR_NOTAVAILABLE && !api);
    auto classic = Direct3DCreate9(D3D_SDK_VERSION);
    TEST(classic, classic && classic->QueryInterface(IID_IDirect3D9Ex, (void **)&api) == E_NOINTERFACE &&
                  !api && classic->Release() == 0);
    TEST(create, Direct3DCreate9Ex(D3D_SDK_VERSION, &api) == D3D_OK && api);
    IDirect3D9 *base = nullptr;
    TEST(base, api->QueryInterface(IID_IDirect3D9, (void **)&base) == S_OK && base == api);
    base->Release();
    LUID id = {}, again = {};
    TEST(luid, api->GetAdapterLUID(0, &id) == D3D_OK && (id.LowPart || id.HighPart) &&
               api->GetAdapterLUID(0, &again) == D3D_OK &&
               id.LowPart == again.LowPart && id.HighPart == again.HighPart);
    TEST(adapter_index, api->GetAdapterLUID(~0u, &again) == D3DERR_INVALIDCALL);
    D3DDISPLAYMODEEX mode = {};
    D3DDISPLAYROTATION rotation = {};
    TEST(mode_size, api->GetAdapterDisplayModeEx(0, &mode, &rotation) == D3DERR_INVALIDCALL);
    mode.Size = sizeof(mode);
    D3DDISPLAYMODE desktop = {};
    TEST(mode, api->GetAdapterDisplayMode(0, &desktop) == D3D_OK &&
               api->GetAdapterDisplayModeEx(0, &mode, &rotation) == D3D_OK &&
               mode.Width == desktop.Width && mode.Height == desktop.Height &&
               mode.Format == desktop.Format && rotation >= D3DDISPLAYROTATION_IDENTITY &&
               rotation <= D3DDISPLAYROTATION_270);
    D3DDISPLAYMODEFILTER filter = {0, format, D3DSCANLINEORDERING_UNKNOWN};
    TEST(filter_size, !api->GetAdapterModeCountEx(0, &filter) &&
                      api->EnumAdapterModesEx(0, &filter, 0, &mode) == D3DERR_INVALIDCALL);
    filter.Size = sizeof(filter);
    UINT count = api->GetAdapterModeCountEx(0, &filter);
    TEST(enum, count && api->EnumAdapterModesEx(0, &filter, count - 1, &mode) == D3D_OK &&
               mode.Size == sizeof(mode) && mode.Format == format && mode.Width && mode.Height);
    TEST(enum_index, api->EnumAdapterModesEx(0, &filter, count, &mode) == D3DERR_INVALIDCALL);
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"ExWindow";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(class, RegisterClassW(&cls));
    HWND window = CreateWindowExW(0, cls.lpszClassName, L"Direct3D 9Ex", WS_POPUP | WS_VISIBLE,
                                  200, 200, 80, 64, nullptr, nullptr, instance, nullptr);
    TEST(window, window);
    D3DPRESENT_PARAMETERS pp = {};
    pp.BackBufferWidth = 64;
    pp.BackBufferHeight = 48;
    pp.BackBufferFormat = format;
    pp.hDeviceWindow = window;
    pp.Windowed = TRUE;
    pp.SwapEffect = D3DSWAPEFFECT_DISCARD;
    pp.PresentationInterval = D3DPRESENT_INTERVAL_IMMEDIATE;
    IDirect3DDevice9 *legacy = nullptr;
    IDirect3DDevice9Ex *device = nullptr;
    constexpr DWORD flags = D3DCREATE_HARDWARE_VERTEXPROCESSING;
    TEST(inherited, api->CreateDevice(0, D3DDEVTYPE_HAL, window, flags, &pp, &legacy) == D3D_OK &&
                    legacy->QueryInterface(IID_IDirect3DDevice9Ex, (void **)&device) == S_OK &&
                    device == legacy);
    device->Release();
    TEST(inherited_release, legacy->Release() == 0);
    device = nullptr;
    TEST(device, api->CreateDeviceEx(0, D3DDEVTYPE_HAL, window, flags, &pp, nullptr, &device) == D3D_OK &&
                 device && pp.BackBufferCount == 1);
    TEST(parent, device->GetDirect3D(&base) == D3D_OK && base == api);
    base->Release();
    TEST(device_base, device->QueryInterface(IID_IDirect3DDevice9, (void **)&legacy) == S_OK &&
                      legacy == device);
    legacy->Release();
    TEST(device_state, device->CheckDeviceState(nullptr) == D3D_OK);
    TEST(device_mode, device->GetDisplayModeEx(0, &mode, nullptr) == D3D_OK &&
                      mode.Width == desktop.Width && mode.Height == desktop.Height);
    TEST(chain_index, device->GetDisplayModeEx(1, &mode, nullptr) == D3DERR_INVALIDCALL);
    UINT latency = 0;
    TEST(latency, device->GetMaximumFrameLatency(&latency) == D3D_OK && latency == 3);
    TEST(set_latency, device->SetMaximumFrameLatency(1) == D3D_OK &&
                      device->GetMaximumFrameLatency(&latency) == D3D_OK && latency == 1);
    IDirect3DSwapChain9 *chain = nullptr;
    IDirect3DSwapChain9Ex *ex = nullptr;
    TEST(chain, device->GetSwapChain(0, &chain) == D3D_OK &&
                chain->QueryInterface(IID_IDirect3DSwapChain9Ex, (void **)&ex) == S_OK && chain == ex);
    chain->Release();
    TEST(chain_mode, ex->GetDisplayModeEx(&mode, &rotation) == D3D_OK &&
                     mode.Width == desktop.Width && mode.Height == desktop.Height);
    IDirect3DTexture9 *texture = reinterpret_cast<IDirect3DTexture9 *>(1);
    TEST(managed_texture, device->CreateTexture(4, 4, 1, 0, format, D3DPOOL_MANAGED,
                         &texture, nullptr) == D3DERR_INVALIDCALL &&
                         texture == reinterpret_cast<IDirect3DTexture9 *>(1));
    IDirect3DVertexBuffer9 *vb = reinterpret_cast<IDirect3DVertexBuffer9 *>(1);
    TEST(managed_vb, device->CreateVertexBuffer(128, 0, 0, D3DPOOL_MANAGED,
                     &vb, nullptr) == D3DERR_INVALIDCALL && vb == reinterpret_cast<IDirect3DVertexBuffer9 *>(1));
    IDirect3DIndexBuffer9 *ib = reinterpret_cast<IDirect3DIndexBuffer9 *>(1);
    TEST(managed_ib, device->CreateIndexBuffer(128, 0, D3DFMT_INDEX16, D3DPOOL_MANAGED,
                     &ib, nullptr) == D3DERR_INVALIDCALL && !ib);
    IDirect3DSurface9 *old = nullptr;
    TEST(back, device->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &old) == D3D_OK);
    IDirect3DSwapChain9Ex *owner = nullptr;
    TEST(container, old->GetContainer(IID_IDirect3DSwapChain9Ex, (void **)&owner) == S_OK && owner == ex);
    owner->Release();
    if (stretch_checks(device, old, false)) return 1;
    if (!spotlights9(device, 48)) return 1;
    TEST(state, device->SetRenderState(D3DRS_LIGHTING, FALSE) == D3D_OK &&
                device->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE) == D3D_OK &&
                device->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE) == D3D_OK);
    IDirect3DQuery9 *outer = nullptr, *inner = nullptr, *event = nullptr;
    TEST(queries, device->CreateQuery(D3DQUERYTYPE_OCCLUSION, &outer) == D3D_OK &&
                  device->CreateQuery(D3DQUERYTYPE_OCCLUSION, &inner) == D3D_OK &&
                  device->CreateQuery(D3DQUERYTYPE_EVENT, &event) == D3D_OK);
    TEST(outer, outer->Issue(D3DISSUE_BEGIN) == D3D_OK && draw(device, 0xff223344));
    TEST(inner, inner->Issue(D3DISSUE_BEGIN) == D3D_OK && draw(device, 0xff334455) &&
                completed(inner, 32 * 24));
    TEST(total, completed(outer, 2 * 32 * 24));
    TEST(abandon, inner->Issue(D3DISSUE_BEGIN) == D3D_OK &&
                  inner->Issue(D3DISSUE_BEGIN) == D3D_OK && inner->Release() == 0 &&
                  outer->Release() == 0);
    TEST(first, draw(device, 0xff192643, event));
    IDirect3DSurface9 *rt = nullptr, *depth = nullptr;
    TEST(render_target, device->CreateRenderTargetEx(64, 48, format, D3DMULTISAMPLE_NONE, 0,
                        FALSE, &rt, nullptr, 0) == D3D_OK);
    TEST(depth, device->CreateDepthStencilSurfaceEx(64, 48, D3DFMT_D16, D3DMULTISAMPLE_NONE, 0,
                TRUE, &depth, nullptr, 0) == D3D_OK);
    TEST(bind, device->SetRenderTarget(0, rt) == D3D_OK &&
               device->SetDepthStencilSurface(depth) == D3D_OK &&
               device->ColorFill(rt, nullptr, 0xff27a31b) == D3D_OK);
    texture = nullptr;
    TEST(default_pool, device->CreateTexture(4, 4, 1, 0, format, D3DPOOL_DEFAULT,
                       &texture, nullptr) == D3D_OK && device->SetTexture(0, texture) == D3D_OK);
    D3DVIEWPORT9 vp = {2, 3, 32, 24, 0, 1};
    TEST(viewport, device->SetViewport(&vp) == D3D_OK);
    pp.BackBufferWidth = 80;
    pp.BackBufferHeight = 64;
    TEST(reset, device->ResetEx(&pp, nullptr) == D3D_OK);
    SpotLight prior;
    BOOL on = TRUE;
    TEST(light_preserved, device->GetLight(257, &prior) == S_OK && prior.Type == D3DLIGHT_POINT &&
                         device->GetLightEnable(257, &on) == S_OK && !on);
    TEST(event, completed(event, TRUE) && event->Release() == 0);
    TEST(resized, device->GetViewport(&vp) == D3D_OK && !vp.X && !vp.Y && vp.Width == 80 && vp.Height == 64);
    DWORD value = ~0u;
    TEST(preserved, device->GetRenderState(D3DRS_LIGHTING, &value) == D3D_OK && !value &&
                    device->GetFVF(&value) == D3D_OK && value == (D3DFVF_XYZRHW | D3DFVF_DIFFUSE));
    IDirect3DBaseTexture9 *bound = nullptr;
    TEST(bound, device->GetTexture(0, &bound) == D3D_OK && bound == texture);
    bound->Release();
    TEST(unbind, device->SetTexture(0, nullptr) == D3D_OK && texture->Release() == 0);
    IDirect3DSurface9 *back = nullptr, *target = nullptr;
    TEST(replaced, device->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &back) == D3D_OK && back != old);
    TEST(new_target, device->GetRenderTarget(0, &target) == D3D_OK && target == back);
    target->Release();
    TEST(unbound_depth, device->GetDepthStencilSurface(&target) == D3DERR_NOTFOUND);
    D3DSURFACE_DESC desc = {};
    TEST(old_desc, old->GetDesc(&desc) == D3D_OK && desc.Width == 64 && desc.Height == 48);
    TEST(new_desc, back->GetDesc(&desc) == D3D_OK && desc.Width == 80 && desc.Height == 64);
    TEST(depth_desc, depth->GetDesc(&desc) == D3D_OK && desc.Format == D3DFMT_D16);
    TEST(old_pixels, pixels(device, old, 64, 48, 0xff192643, true));
    TEST(rt_pixels, pixels(device, rt, 64, 48, 0xff27a31b, false));
    // A depth-only clear follows the resize, color fill and D16 bind.
    // The device must see the color last written by ColorFill.
    IDirect3DSurface9 *resizedDepth = nullptr;
    TEST(z_seed, device->ColorFill(back, nullptr, 0xff225588) == D3D_OK &&
                 device->CreateDepthStencilSurfaceEx(80, 64, D3DFMT_D16, D3DMULTISAMPLE_NONE, 0,
                     FALSE, &resizedDepth, nullptr, 0) == D3D_OK &&
                 device->SetDepthStencilSurface(resizedDepth) == D3D_OK);
    TEST(z_only, device->SetRenderState(D3DRS_ZENABLE, D3DZB_TRUE) == D3D_OK &&
                 device->SetRenderState(D3DRS_ZFUNC, D3DCMP_LESS) == D3D_OK &&
                 device->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, 0, 0) == D3D_OK);
    TEST(z_color, pixels(device, back, 80, 64, 0xff225588, false));
    // Two out-of-range coordinates select the upper right texel
    // under mirror addressing. Switching V to border selects black.
    texture = nullptr;
    D3DLOCKED_RECT lock = {};
    TEST(dynamic_texture, device->CreateTexture(2, 2, 2, D3DUSAGE_DYNAMIC, D3DFMT_A8R8G8B8,
                          D3DPOOL_DEFAULT, &texture, nullptr) == D3D_OK &&
                          texture->LockRect(0, &lock, nullptr, D3DLOCK_DISCARD) == D3D_OK && lock.Pitch >= 8);
    static const DWORD colors[] = {0xff1762ce, 0xffa32245, 0xff398a30, 0xffddaa00};
    for (UINT i = 0; i < 4; ++i)
        reinterpret_cast<DWORD *>(static_cast<BYTE *>(lock.pBits) + (i/2)*lock.Pitch)[i%2] = colors[i];
    TEST(mip_lock, texture->UnlockRect(0) == D3D_OK &&
                   texture->LockRect(1, &lock, nullptr, 0) == D3D_OK && lock.Pitch >= 4);
    constexpr DWORD tail = 0xff27be91;
    *static_cast<DWORD *>(lock.pBits) = tail;
    TEST(mirror_state, texture->UnlockRect(1) == D3D_OK && device->SetTexture(0, texture) == D3D_OK &&
                       device->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1) == D3D_OK &&
                       device->SetSamplerState(0, D3DSAMP_ADDRESSU, D3DTADDRESS_MIRROR) == D3D_OK &&
                       device->SetSamplerState(0, D3DSAMP_ADDRESSV, D3DTADDRESS_MIRROR) == D3D_OK);
    struct Textured { float x, y, z, w; DWORD color; float u, v; };
    static const Textured quad[] = {
        {-0.5f,-0.5f,0,1,~0u,-0.75f,1.75f}, {79.5f,-0.5f,0,1,~0u,-0.75f,1.75f},
        {-0.5f,63.5f,0,1,~0u,-0.75f,1.75f}, {79.5f,63.5f,0,1,~0u,-0.75f,1.75f},
    };
    TEST(z_reject, device->BeginScene() == D3D_OK &&
                   device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad, sizeof(Textured)) == D3D_OK &&
                   device->EndScene() == D3D_OK && pixels(device, back, 80, 64, 0xff225588, false));
    TEST(z_accept, device->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, 1, 0) == D3D_OK);
    TEST(mirror_draw, device->BeginScene() == D3D_OK &&
                      device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad, sizeof(Textured)) == D3D_OK &&
                      device->EndScene() == D3D_OK);
    TEST(mirror_texels, pixels(device, back, 80, 64, colors[1], false));
    // Distinct Z values in the same D16 bin compare equal. Check both
    // adjacent draws and the image restored after an unbind.
    auto zquad = [&](float z, DWORD tint) {
        Textured vertices[4];
        for (int i = 0; i < 4; ++i) {
            vertices[i] = quad[i];
            vertices[i].z = z;
            vertices[i].color = tint;
        }
        return device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, sizeof(Textured)) == D3D_OK;
    };
    TEST(d16_pair, device->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, 1, 0) == D3D_OK &&
                   device->BeginScene() == D3D_OK && zquad(.25f + 1.f / 262144, ~0u) &&
                   zquad(.25f, 0xff000000) && device->EndScene() == D3D_OK &&
                   pixels(device, back, 80, 64, colors[1], false));
    TEST(d16_restore, device->SetDepthStencilSurface(nullptr) == D3D_OK &&
                      device->SetDepthStencilSurface(resizedDepth) == D3D_OK &&
                      device->BeginScene() == D3D_OK && zquad(.25f, 0xff000000) &&
                      device->EndScene() == D3D_OK && pixels(device, back, 80, 64, colors[1], false));
    TEST(z_unbind, device->SetRenderState(D3DRS_ZENABLE, D3DZB_FALSE) == D3D_OK &&
                   device->SetDepthStencilSurface(nullptr) == D3D_OK && resizedDepth->Release() == 0);
    IDirect3DSurface9 *packed = nullptr;
    auto state = [&](D3DRENDERSTATETYPE key, DWORD value) {
        return device->SetRenderState(key, value) == D3D_OK;
    };
    TEST(d24_bind, device->CreateDepthStencilSurfaceEx(80, 64, D3DFMT_D24S8, D3DMULTISAMPLE_NONE,
                   0, FALSE, &packed, nullptr, 0) == D3D_OK && packed &&
                   device->SetDepthStencilSurface(packed) == D3D_OK &&
                   state(D3DRS_ZENABLE, D3DZB_TRUE) && state(D3DRS_STENCILENABLE, TRUE) &&
                   state(D3DRS_STENCILMASK, 15) && state(D3DRS_STENCILWRITEMASK, 0xf0) &&
                   state(D3DRS_STENCILREF, 0xa5) && state(D3DRS_STENCILFUNC, D3DCMP_EQUAL) &&
                   state(D3DRS_STENCILPASS, D3DSTENCILOP_REPLACE) &&
                   state(D3DRS_STENCILZFAIL, D3DSTENCILOP_INVERT) &&
                   state(D3DRS_STENCILFAIL, D3DSTENCILOP_ZERO));
    TEST(d24_mask, device->Clear(0, nullptr, D3DCLEAR_ZBUFFER | D3DCLEAR_STENCIL, 0, .75f, 0x35) == D3D_OK &&
                   device->BeginScene() == D3D_OK && zquad(.25f, 0xff000000) && zquad(.5f, ~0u) &&
                   device->EndScene() == D3D_OK && pixels(device, back, 80, 64, 0xff000000, false));
    // The first pass wrote 0xa5. The failed depth test inverted the high nibble.
    TEST(d24_restore, device->SetDepthStencilSurface(nullptr) == D3D_OK &&
                      device->SetDepthStencilSurface(packed) == D3D_OK &&
                      device->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, .75f, 0) == D3D_OK &&
                      state(D3DRS_STENCILMASK, 255) && state(D3DRS_STENCILREF, 0x55) &&
                      state(D3DRS_STENCILPASS, D3DSTENCILOP_KEEP) &&
                      device->BeginScene() == D3D_OK && zquad(.5f, ~0u) && device->EndScene() == D3D_OK &&
                      pixels(device, back, 80, 64, colors[1], false));
    D3DRECT half = {0, 0, 40, 64};
    TEST(d24_stencil, device->Clear(0, nullptr, D3DCLEAR_STENCIL, 0, 0, 0x11) == D3D_OK &&
                      device->Clear(1, &half, D3DCLEAR_STENCIL, 0, 1, 0x55) == D3D_OK &&
                      device->BeginScene() == D3D_OK && zquad(.625f, 0xff000000) &&
                      device->EndScene() == D3D_OK && pixels(device, back, 80, 64, colors[1], false));
    TEST(d24_region, state(D3DRS_ZENABLE, D3DZB_FALSE) && state(D3DRS_STENCILREF, 0xa5) &&
                     device->BeginScene() == D3D_OK && zquad(.625f, 0xff000000) &&
                     device->EndScene() == D3D_OK && pixels(device, back, 80, 64, colors[1], false, 0xff000000));
    // Clearing and drawing at .75 must both produce the odd code 0xbfffff.
    TEST(d24_odd, state(D3DRS_STENCILENABLE, FALSE) && state(D3DRS_ZENABLE, D3DZB_TRUE) &&
                  state(D3DRS_ZFUNC, D3DCMP_EQUAL) &&
                  device->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, .75f, 0) == D3D_OK &&
                  device->BeginScene() == D3D_OK && zquad(.75f, 0xff000000) &&
                  device->EndScene() == D3D_OK && pixels(device, back, 80, 64, 0xff000000, false));
    TEST(d24_equal, device->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, .125f + 1.f / 67108864, 0) == D3D_OK &&
                    device->BeginScene() == D3D_OK && zquad(.125f, ~0u) && device->EndScene() == D3D_OK &&
                    pixels(device, back, 80, 64, colors[1], false));
    TEST(d24_unbind, state(D3DRS_ZENABLE, D3DZB_FALSE) && state(D3DRS_ZFUNC, D3DCMP_LESS) &&
                     device->SetDepthStencilSurface(nullptr) == D3D_OK && packed->Release() == 0);
    // The transfer function belongs to the sampler. Keep the same
    // texture bound across both changes and read every pixel each time.
    auto sample = [&](DWORD srgb, DWORD color) {
        return device->SetSamplerState(0, D3DSAMP_SRGBTEXTURE, srgb) == D3D_OK &&
               device->BeginScene() == D3D_OK &&
               device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad, sizeof(Textured)) == D3D_OK &&
               device->EndScene() == D3D_OK && pixels(device, back, 80, 64, color, false);
    };
    TEST(srgb, sample(TRUE, 0xff5d040f));
    // The same packed value in the sampler stays linear even though
    // the texture is sRGB. Restore mirror before reading the texel.
    TEST(border_srgb, device->SetSamplerState(0, D3DSAMP_ADDRESSV, D3DTADDRESS_BORDER) == D3D_OK &&
                      device->SetSamplerState(0, D3DSAMP_BORDERCOLOR, colors[1]) == D3D_OK &&
                      sample(TRUE, colors[1]) &&
                      device->SetSamplerState(0, D3DSAMP_ADDRESSV, D3DTADDRESS_MIRROR) == D3D_OK);
    TEST(linear_again, sample(FALSE, colors[1]));
    D3DCAPS9 caps;
    TEST(once_caps, device->GetDeviceCaps(&caps) == D3D_OK &&
                    (caps.TextureAddressCaps & D3DPTADDRESSCAPS_MIRRORONCE));
    // The negative tile still reflects U, but V = 1.75 now holds the bottom row.
    TEST(once_u, device->SetSamplerState(0, D3DSAMP_ADDRESSU, D3DTADDRESS_MIRRORONCE) == D3D_OK &&
                 sample(FALSE, colors[1]));
    TEST(once_v, device->SetSamplerState(0, D3DSAMP_ADDRESSV, D3DTADDRESS_MIRRORONCE) == D3D_OK &&
                 sample(FALSE, colors[3]));
    TEST(once_restore, device->SetSamplerState(0, D3DSAMP_ADDRESSU, D3DTADDRESS_MIRROR) == D3D_OK &&
                       device->SetSamplerState(0, D3DSAMP_ADDRESSV, D3DTADDRESS_MIRROR) == D3D_OK &&
                       sample(FALSE, colors[1]));
    // Both stages alias a texture that has only uploaded its base so
    // far. Only the second read initially needs the rest of the chain.
    struct Pair { float x, y, z, w; DWORD color; float u, v, s, t; };
    TEST(pair_setup, device->SetTexture(1, texture) == D3D_OK &&
         device->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX2) == D3D_OK &&
         device->SetTextureStageState(0, D3DTSS_COLOROP, D3DTOP_SELECTARG1) == D3D_OK &&
         device->SetTextureStageState(1, D3DTSS_COLOROP, D3DTOP_ADD) == D3D_OK &&
         device->SetTextureStageState(1, D3DTSS_ALPHAOP, D3DTOP_ADD) == D3D_OK);
    auto pair = [&](bool a, bool b, DWORD color, bool blend = false, float shift = 0) {
        Pair vertices[4];
        for (UINT i = 0; i < 4; ++i) {
            const float s = (i & 1) ? 80.f : 0.f;
            vertices[i] = {quad[i].x, quad[i].y, 0, 1, ~0u, shift + (a && !blend ? s : .75f), .25f,
                           shift + (b ? s + .25f : .25f), .25f};
        }
        return device->SetSamplerState(0, D3DSAMP_MIPFILTER, a ? D3DTEXF_POINT : D3DTEXF_NONE) == D3D_OK &&
               device->SetSamplerState(1, D3DSAMP_MIPFILTER, blend ? D3DTEXF_LINEAR :
                                        b ? D3DTEXF_POINT : D3DTEXF_NONE) == D3D_OK &&
               device->BeginScene() == D3D_OK &&
               device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, sizeof(Pair)) == D3D_OK &&
               device->EndScene() == D3D_OK && pixels(device, back, 80, 64, color, false);
    };
    TEST(pair_second, pair(false, true, 0xffcae0d6));
    TEST(pair_first, pair(true, false, 0xff3effff));
    TEST(pair_both, pair(true, true, 0xff4effff));
    // The second unit wraps to (.75, .25) at two texels per pixel.
    // A -0.5 bias averages colors[1] and the tail. Pinning the first
    // unit to level one changes only its contribution to the sum.
    const float bias = -.5f;
    DWORD biasBits;
    memcpy(&biasBits, &bias, sizeof(bias));
    TEST(pair_blend, device->SetSamplerState(1, D3DSAMP_MIPMAPLODBIAS, biasBits) == D3D_OK &&
         pair(false, true, 0xffff92b0, true));
    TEST(pair_clamp, device->SetSamplerState(0, D3DSAMP_MAXMIPLEVEL, 1) == D3D_OK &&
         pair(true, true, 0xff8cfffcu, true));
    // Hold the second coordinate past the edge without losing its
    // two-texel footprint. Stage zero still mirrors back to the left.
    TEST(pair_once_second, device->SetSamplerState(0, D3DSAMP_MAXMIPLEVEL, 0) == D3D_OK &&
         device->SetSamplerState(1, D3DSAMP_ADDRESSU, D3DTADDRESS_MIRRORONCE) == D3D_OK &&
         pair(false, true, 0xff7cd2ff, true, 1.5f));
    TEST(pair_once_both, device->SetSamplerState(0, D3DSAMP_ADDRESSU, D3DTADDRESS_MIRRORONCE) == D3D_OK &&
         pair(false, true, 0xffff92b0, true, 1.5f));
    TEST(pair_edges, device->SetSamplerState(0, D3DSAMP_ADDRESSU, D3DTADDRESS_BORDER) == D3D_OK &&
         device->SetSamplerState(1, D3DSAMP_ADDRESSU, D3DTADDRESS_BORDER) == D3D_OK &&
         device->SetSamplerState(0, D3DSAMP_BORDERCOLOR, 0xff105070) == D3D_OK &&
         device->SetSamplerState(1, D3DSAMP_BORDERCOLOR, 0xff204011) == D3D_OK &&
         pair(false, true, 0xff309081, true, 1.5f));
    TEST(pair_edge_zero, device->SetSamplerState(1, D3DSAMP_BORDERCOLOR, 0) == D3D_OK &&
         pair(false, true, 0xff105070, true, 1.5f));
    TEST(pair_restore, device->SetSamplerState(0, D3DSAMP_ADDRESSU, D3DTADDRESS_MIRROR) == D3D_OK &&
         device->SetSamplerState(1, D3DSAMP_ADDRESSU, D3DTADDRESS_WRAP) == D3D_OK &&
         device->SetSamplerState(0, D3DSAMP_BORDERCOLOR, 0) == D3D_OK &&
         device->SetSamplerState(1, D3DSAMP_MIPMAPLODBIAS, 0) == D3D_OK &&
         device->SetSamplerState(1, D3DSAMP_MIPFILTER, D3DTEXF_NONE) == D3D_OK &&
         device->SetTexture(1, nullptr) == D3D_OK &&
         device->SetTextureStageState(1, D3DTSS_COLOROP, D3DTOP_DISABLE) == D3D_OK &&
         device->SetTextureStageState(1, D3DTSS_ALPHAOP, D3DTOP_DISABLE) == D3D_OK &&
         device->SetTextureStageState(0, D3DTSS_COLOROP, D3DTOP_MODULATE) == D3D_OK &&
         device->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1) == D3D_OK);
    // MAXMIPLEVEL sets the most detailed accessible level only while
    // mip filtering is enabled. Reuse the same image for both filters.
    TEST(mip_floor, device->SetSamplerState(0, D3DSAMP_MIPFILTER, D3DTEXF_POINT) == D3D_OK &&
                    device->SetSamplerState(0, D3DSAMP_MAXMIPLEVEL, 1) == D3D_OK && sample(FALSE, tail));
    TEST(mip_linear, device->SetSamplerState(0, D3DSAMP_MIPFILTER, D3DTEXF_LINEAR) == D3D_OK &&
                     sample(FALSE, tail));
    TEST(mip_none, device->SetSamplerState(0, D3DSAMP_MIPFILTER, D3DTEXF_NONE) == D3D_OK &&
                   sample(FALSE, colors[1]) &&
                   device->SetSamplerState(0, D3DSAMP_MAXMIPLEVEL, 0) == D3D_OK);
    TEST(border_draw, device->SetSamplerState(0, D3DSAMP_ADDRESSV, D3DTADDRESS_BORDER) == D3D_OK &&
                      device->SetSamplerState(0, D3DSAMP_BORDERCOLOR, 0) == D3D_OK &&
                      device->BeginScene() == D3D_OK &&
                      device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad, sizeof(Textured)) == D3D_OK &&
                      device->EndScene() == D3D_OK);
    TEST(border_texels, pixels(device, back, 80, 64, 0xff000000, false));
    TEST(border_color, device->SetSamplerState(0, D3DSAMP_BORDERCOLOR, 0xff208048) == D3D_OK &&
                       sample(FALSE, 0xff208048));
    TEST(border_change, device->SetSamplerState(0, D3DSAMP_BORDERCOLOR, 0xffb03265) == D3D_OK &&
                        sample(FALSE, 0xffb03265));
    TEST(texture_release, device->SetTexture(0, nullptr) == D3D_OK && texture->Release() == 0 &&
                          device->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE) == D3D_OK);
    if (stage_checks(device, back, 80, 64)) return 1;
    TEST(restore_solid, device->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE) == D3D_OK);
    TEST(second, draw(device, 0xff102f58));
    TEST(new_pixels, pixels(device, back, 80, 64, 0xff102f58, true));
    TEST(present, device->PresentEx(nullptr, nullptr, nullptr, nullptr, 0) == D3D_OK);
    Sleep(1200);
    TEST(release_surfaces, old->Release() == 0 && rt->Release() == 0 && depth->Release() == 0);
    back->Release();

    // Replace the small chain while its front can still be displayed.
    TEST(large_window, SetWindowPos(window, nullptr, 0, 0, 536, 520,
                                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE));
    pp.BackBufferWidth = 536;
    pp.BackBufferHeight = 520;
    TEST(large_reset, device->ResetEx(&pp, nullptr) == D3D_OK);
    back = nullptr;
    TEST(large_buffer, device->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &back) == D3D_OK && back &&
                       back->GetDesc(&desc) == D3D_OK && desc.Width == 536 && desc.Height == 520);
    TEST(large_draw, draw(device, 0xff102f58));
    TEST(large_pixels, pixels(device, back, 536, 520, 0xff102f58, true));
    TEST(large_present, device->PresentEx(nullptr, nullptr, nullptr, nullptr, 0) == D3D_OK);
    Sleep(1200);
    back->Release();
    ex->Release();
    TEST(release_device, device->Release() == 0);
    TEST(release_api, api->Release() == 0);
    TEST(destroy, DestroyWindow(window) && UnregisterClassW(cls.lpszClassName, instance));
    return 0;
}
