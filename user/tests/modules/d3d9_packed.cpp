// Standalone i386 SDK probe. Compile with /O2 /GS- and link user32,
// kernel32 and d3d9 with /entry:start /nodefaultlib /subsystem:windows.
#include <windows.h>
#include <d3d9.h>

extern "C" int _fltused = 0;
#define CHECK(n, ok) do { if (!(ok)) ExitProcess(n); } while (0)
extern "C" void start() {
    HWND window = CreateWindowExW(0, L"STATIC", L"Packed RGB", WS_OVERLAPPEDWINDOW,
                                  20, 20, 128, 128, nullptr, nullptr, nullptr, nullptr);
    IDirect3D9 *api = Direct3DCreate9(D3D_SDK_VERSION);
    CHECK(1, window && api);
    D3DPRESENT_PARAMETERS pp = {};
    pp.Windowed = TRUE;
    pp.SwapEffect = D3DSWAPEFFECT_DISCARD;
    pp.BackBufferFormat = D3DFMT_X8R8G8B8;
    pp.BackBufferWidth = pp.BackBufferHeight = 32;
    pp.Flags = D3DPRESENTFLAG_LOCKABLE_BACKBUFFER;
    IDirect3DDevice9 *d = nullptr;
    CHECK(2, SUCCEEDED(api->CreateDevice(0, D3DDEVTYPE_HAL, window,
                                        D3DCREATE_SOFTWARE_VERTEXPROCESSING, &pp, &d)));
    IDirect3DSurface9 *target = nullptr;
    CHECK(3, SUCCEEDED(d->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &target)));
    CHECK(4, SUCCEEDED(d->SetRenderState(D3DRS_LIGHTING, FALSE)) &&
             SUCCEEDED(d->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE)) &&
             SUCCEEDED(d->SetFVF(D3DFVF_XYZ | D3DFVF_TEX1)));
    struct Vertex { float x, y, z, u, v; };
    static const Vertex vertices[] = {
        {-1, -1, .5f, .25f, .25f}, {-1, 1, .5f, .25f, .25f},
        {1, -1, .5f, .25f, .25f}, {1, 1, .5f, .25f, .25f},
    };
    D3DMATRIX matrix = {};
    matrix._11 = matrix._22 = matrix._33 = matrix._44 = 1;
    matrix._31 = .5f;
    CHECK(5, SUCCEEDED(d->SetTransform(D3DTS_TEXTURE0, &matrix)) &&
             SUCCEEDED(d->SetTextureStageState(0, D3DTSS_TEXTURETRANSFORMFLAGS, D3DTTFF_COUNT2)));
    struct Case { D3DFORMAT format; WORD bits; DWORD rgb; };
    static const Case cases[] = {
        {D3DFMT_R5G6B5, 0x07e0, 0x00ff00}, {D3DFMT_X1R5G5B5, 0x7c00, 0xff0000},
        {D3DFMT_A1R5G5B5, 0x801f, 0x0000ff}, {D3DFMT_A4R4G4B4, 0xf3a5, 0x33aa55},
    };
    unsigned code = 10;
    for (const Case &c : cases) {
        IDirect3DTexture9 *tex = nullptr;
        CHECK(code, SUCCEEDED(d->CreateTexture(2, 2, 1, 0, c.format, D3DPOOL_MANAGED,
                                               &tex, nullptr)));
        D3DLOCKED_RECT lock;
        CHECK(code+1, SUCCEEDED(tex->LockRect(0, &lock, nullptr, 0)) && lock.Pitch >= 4);
        for (int y = 0; y < 2; ++y) {
            WORD *p = reinterpret_cast<WORD *>(static_cast<BYTE *>(lock.pBits) + y * lock.Pitch);
            p[0] = p[1] = 0;
        }
        CHECK(code+2, SUCCEEDED(tex->UnlockRect(0)));
        RECT rect = {1, 0, 2, 1};
        CHECK(code+3, SUCCEEDED(tex->LockRect(0, &lock, &rect, 0)));
        *static_cast<WORD *>(lock.pBits) = c.bits;
        CHECK(code+4, SUCCEEDED(tex->UnlockRect(0)) && SUCCEEDED(d->SetTexture(0, tex)));
        CHECK(code+5, SUCCEEDED(d->BeginScene()) &&
             SUCCEEDED(d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, sizeof(Vertex))) &&
             SUCCEEDED(d->EndScene()));
        CHECK(code+6, SUCCEEDED(target->LockRect(&lock, nullptr, D3DLOCK_READONLY)));
        DWORD *row = reinterpret_cast<DWORD *>(static_cast<BYTE *>(lock.pBits) + 16 * lock.Pitch);
        CHECK(code+7, (row[16] & 0xffffff) == c.rgb);
        CHECK(code+8, SUCCEEDED(target->UnlockRect()) && SUCCEEDED(d->SetTexture(0, nullptr)));
        tex->Release();
        code += 10;
    }
    CHECK(51, SUCCEEDED(d->SetTextureStageState(0, D3DTSS_TEXTURETRANSFORMFLAGS, D3DTTFF_DISABLE)) &&
              SUCCEEDED(d->SetRenderState(D3DRS_LIGHTING, TRUE)) &&
              SUCCEEDED(d->SetFVF(D3DFVF_XYZ | D3DFVF_NORMAL)));
    static D3DMATERIAL9 material;
    material.Diffuse.r = material.Diffuse.a = 1.f;
    static D3DLIGHT9 light;
    light.Type = D3DLIGHT_DIRECTIONAL;
    light.Direction.z = 1.f;
    light.Diffuse.r = 1.f;
    CHECK(52, SUCCEEDED(d->SetMaterial(&material)) && SUCCEEDED(d->SetLight(0, &light)) &&
              SUCCEEDED(d->LightEnable(0, TRUE)));
    BOOL on = FALSE;
    D3DLIGHT9 readback;
    CHECK(53, SUCCEEDED(d->GetLightEnable(0, &on)) && on &&
              SUCCEEDED(d->GetLight(0, &readback)) && readback.Direction.z == 1.f);
    CHECK(54, SUCCEEDED(d->SetRenderState(D3DRS_FOGENABLE, TRUE)) &&
              SUCCEEDED(d->SetRenderState(D3DRS_FOGCOLOR, 0xff0000ff)) &&
              SUCCEEDED(d->SetRenderState(D3DRS_FOGVERTEXMODE, D3DFOG_LINEAR)) &&
              SUCCEEDED(d->SetRenderState(D3DRS_FOGSTART, 0)) &&
              SUCCEEDED(d->SetRenderState(D3DRS_FOGEND, 0x3f800000)));
    static const float lit[][6] = {
        {-1, -1, .5f, 0, 0, -1}, {-1, 1, .5f, 0, 0, -1},
        {1, -1, .5f, 0, 0, -1}, {1, 1, .5f, 0, 0, -1},
    };
    CHECK(55, SUCCEEDED(d->BeginScene()) &&
              SUCCEEDED(d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, lit, sizeof(lit[0]))) &&
              SUCCEEDED(d->EndScene()));
    D3DLOCKED_RECT result;
    CHECK(56, SUCCEEDED(target->LockRect(&result, nullptr, D3DLOCK_READONLY)));
    DWORD pixel = reinterpret_cast<DWORD *>(static_cast<BYTE *>(result.pBits) + 16 * result.Pitch)[16];
    DWORD red = (pixel >> 16) & 255, blue = pixel & 255;
    CHECK(57, red >= 126 && red <= 129 && (pixel & 0xff00) == 0 && blue >= 126 && blue <= 129);
    CHECK(58, SUCCEEDED(target->UnlockRect()) && SUCCEEDED(d->LightEnable(0, FALSE)) &&
              SUCCEEDED(d->GetLightEnable(0, &on)) && !on);
    target->Release();
    d->Release();
    api->Release();
    CHECK(50, DestroyWindow(window));
    ExitProcess(0);
}
