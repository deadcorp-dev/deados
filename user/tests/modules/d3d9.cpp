// Standalone Windows SDK probe. Run the same executable on Windows and DeadOS.
// Build from an x64 Native Tools prompt in a scratch directory with
// cl /nologo /O2 /MT <path-to>/d3d9.cpp /link user32.lib d3d9.lib /subsystem:windows
// The exit code identifies the failed check. Zero means all checks passed.
#include <windows.h>
#include <d3d9.h>
#define TEST(n, condition)                                                                         \
    do {                                                                                           \
        if (!(condition)) {                                                                        \
            OutputDebugStringA("failed " #n " " #condition "\n");                                  \
            return n;                                                                              \
        }                                                                                          \
    } while (0)
static DWORD *row(const D3DLOCKED_RECT &lock, int y) {
    return reinterpret_cast<DWORD *>(static_cast<BYTE *>(lock.pBits) + y * lock.Pitch);
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE, LPSTR, int) {
    WNDCLASSW cls = {};
    cls.hInstance = instance;
    cls.lpszClassName = L"RasterTest";
    cls.lpfnWndProc = DefWindowProcW;
    TEST(1, RegisterClassW(&cls));
    HWND hwnd = CreateWindowExW(0, cls.lpszClassName, L"Raster test", WS_OVERLAPPEDWINDOW, 10, 10,
                                120, 100, NULL, NULL, instance, NULL);
    TEST(2, hwnd);
    IDirect3D9 *api = Direct3DCreate9(D3D_SDK_VERSION);
    TEST(3, api && api->GetAdapterCount());
    D3DDISPLAYMODE mode = {};
    TEST(4, SUCCEEDED(api->GetAdapterDisplayMode(0, &mode)) && mode.Width && mode.Height);
    D3DPRESENT_PARAMETERS pp = {};
    pp.BackBufferWidth = 64;
    pp.BackBufferHeight = 64;
    pp.BackBufferFormat = D3DFMT_X8R8G8B8;
    pp.hDeviceWindow = hwnd;
    pp.Windowed = TRUE;
    pp.SwapEffect = D3DSWAPEFFECT_DISCARD;
    pp.PresentationInterval = D3DPRESENT_INTERVAL_IMMEDIATE;
    IDirect3DDevice9 *dev = nullptr;
    TEST(5, SUCCEEDED(api->CreateDevice(0, D3DDEVTYPE_HAL, hwnd,
                                        D3DCREATE_SOFTWARE_VERTEXPROCESSING, &pp, &dev)));
    IDirect3DTexture9 *tex = nullptr;
    TEST(6, SUCCEEDED(
                dev->CreateTexture(2, 2, 1, 0, D3DFMT_A8R8G8B8, D3DPOOL_MANAGED, &tex, nullptr)));
    D3DLOCKED_RECT lock = {};
    TEST(7, SUCCEEDED(tex->LockRect(0, &lock, NULL, 0)) && lock.pBits && lock.Pitch >= 8);
    row(lock, 0)[0] = 0xff43ba79;
    row(lock, 0)[1] = 0xffce3520;
    row(lock, 1)[0] = 0xff1a74b2;
    row(lock, 1)[1] = 0xff000000;
    TEST(8, SUCCEEDED(tex->UnlockRect(0)));
    TEST(9, FAILED(tex->LockRect(1, &lock, NULL, 0)));
    TEST(10, SUCCEEDED(dev->Clear(0, NULL, D3DCLEAR_TARGET, 0xff153a73, 1, 0)));
    TEST(11, SUCCEEDED(dev->BeginScene()));
    TEST(12, SUCCEEDED(dev->SetRenderState(D3DRS_LIGHTING, FALSE)) &&
                 SUCCEEDED(dev->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE)));
    TEST(13, SUCCEEDED(dev->SetTexture(0, tex)));
    TEST(14, SUCCEEDED(dev->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1)));
    struct V {
        float x, y, z, w;
        DWORD c;
        float u, v;
    };
    V tri[] = {{0, 0, 0, 1, 0xffffffff, 0, 0},
               {63, 0, 0, 1, 0xffffffff, 1, 0},
               {0, 63, 0, 1, 0xffffffff, 0, 1}};
    TEST(15, SUCCEEDED(dev->DrawPrimitiveUP(D3DPT_TRIANGLELIST, 1, tri, sizeof(V))));
    TEST(16, SUCCEEDED(dev->EndScene()));
    TEST(17, SUCCEEDED(dev->SetTexture(0, NULL)));
    tex->Release();
    IDirect3DSurface9 *source = nullptr;
    IDirect3DSurface9 *read = nullptr;
    TEST(18, SUCCEEDED(dev->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &source)));
    TEST(19, SUCCEEDED(dev->CreateOffscreenPlainSurface(64, 64, D3DFMT_X8R8G8B8, D3DPOOL_SYSTEMMEM,
                                                        &read, NULL)));
    TEST(20, SUCCEEDED(dev->GetRenderTargetData(source, read)));
    TEST(21, SUCCEEDED(read->LockRect(&lock, NULL, D3DLOCK_READONLY)) && lock.pBits &&
                 lock.Pitch >= 64 * 4);
    // Sample the three covered texels and the clear colour outside the triangle.
    // X8R8G8B8 leaves the high byte undefined.
    TEST(22, (row(lock, 8)[48] & 0xffffff) == 0xce3520);
    TEST(23, (row(lock, 48)[8] & 0xffffff) == 0x1a74b2);
    TEST(24, (row(lock, 8)[8] & 0xffffff) == 0x43ba79);
    TEST(25, (row(lock, 48)[48] & 0xffffff) == 0x153a73);
    TEST(26, SUCCEEDED(read->UnlockRect()));
    read->Release();
    source->Release();
    TEST(27, SUCCEEDED(dev->Present(NULL, NULL, NULL, NULL)));
    TEST(28, SUCCEEDED(dev->Reset(&pp)));
    TEST(29, dev->Release() == 0);
    TEST(30, api->Release() == 0);
    TEST(31, DestroyWindow(hwnd));
    OutputDebugStringA("D3D9 passed 31 checks\n");
    return 0;
}