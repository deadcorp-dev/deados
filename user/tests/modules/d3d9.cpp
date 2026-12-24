// Standalone Windows SDK probe. Run the same executable on Windows and DeadOS.
// Build from an x64 Native Tools prompt in a scratch directory with
// cl /nologo /O2 /MT <path-to>/d3d9.cpp /link user32.lib d3d9.lib /subsystem:windows
// The exit code identifies the failed check. Zero means all checks passed.
#include <windows.h>
#include <d3d9.h>
#ifdef DEADOS_GRAPHICS_SUITE
extern "C" bool d3d9_report(const char *,bool);
#define TEST(n, condition) do { if (!d3d9_report("nine_" #n,!!(condition))) return n; } while (0)
#else
#define TEST(n, condition)                                                                         \
    do {                                                                                           \
        if (!(condition)) {                                                                        \
            OutputDebugStringA("failed " #n " " #condition "\n");                                  \
            return n;                                                                              \
        }                                                                                          \
    } while (0)
#endif
static DWORD *row(const D3DLOCKED_RECT &lock, int y) {
    return reinterpret_cast<DWORD *>(static_cast<BYTE *>(lock.pBits) + y * lock.Pitch);
}
#include "d3d9_queries.h"
#include "d3d9_mip.h"
#include "d3d9_autogen.h"
#include "d3d9_blocks.h"
#include "d3d9_depth.h"
#include "d3d9_indices.h"
#include "d3d9_declaration.h"
#ifdef DEADOS_GRAPHICS_SUITE
#include "d3d9_pixel.h"
#include "d3d9_pair.h"
#include "d3d_stages.h"
#include "d3d_spot.h"
#include "d3d9_stretch.h"
#endif
#include "d3d9_srgb.h"

#ifdef DEADOS_GRAPHICS_SUITE
extern "C" int d3d9_probe(HINSTANCE instance) {
#else
int WINAPI WinMain(HINSTANCE instance, HINSTANCE, LPSTR, int) {
#endif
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
    // Exercise HAL vertex processing for the viewport depth transform.
    // The second device below separately requests software processing.
    TEST(5, SUCCEEDED(api->CreateDevice(0, D3DDEVTYPE_HAL, hwnd,
                                        D3DCREATE_HARDWARE_VERTEXPROCESSING, &pp, &dev)));
#ifdef DEADOS_GRAPHICS_SUITE
    if (!spotlights9(dev, 64)) return 1;
#endif
    int query_result=event_checks(dev);
    if (query_result) return query_result;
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
    V square[]={{-0.5f,-0.5f,0,1,0xffffffff,0,0},
                {63.5f,-0.5f,0,1,0xffffffff,1,0},
                {63.5f,63.5f,0,1,0xffffffff,1,1},
                {-0.5f,63.5f,0,1,0xffffffff,0,1}};
    NineClock clock={};
    query_result=clock.start(dev);
    if (query_result) return query_result;
    IDirect3DQuery9 *sample_count=nullptr;
    TEST(272,dev->CreateQuery(D3DQUERYTYPE_OCCLUSION,&sample_count)==D3D_OK && sample_count);
    TEST(273,sample_count->GetType()==D3DQUERYTYPE_OCCLUSION && sample_count->GetDataSize()==4);
    TEST(274,sample_count->Issue(D3DISSUE_BEGIN)==D3D_OK);
    TEST(188, dev->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,square,sizeof(V))==D3D_OK);
    TEST(275,sample_count->Issue(D3DISSUE_END)==D3D_OK);
    query_result=clock.stop();
    if (query_result) return query_result;
    TEST(189, dev->EndScene()==D3D_OK);
    query_result=clock.read();
    if (query_result) return query_result;
    DWORD samples=0;
    TEST(276,finish_query(sample_count,&samples,4) && samples==4096);
    sample_count->Release();
    IDirect3DSurface9 *back=nullptr,*capture=nullptr;
    TEST(190, dev->GetBackBuffer(0,0,D3DBACKBUFFER_TYPE_MONO,&back)==D3D_OK);
    TEST(191, dev->CreateOffscreenPlainSurface(64,64,D3DFMT_X8R8G8B8,D3DPOOL_SYSTEMMEM,&capture,NULL)==D3D_OK);
    TEST(192, dev->GetRenderTargetData(back,capture)==D3D_OK);
    TEST(193, capture->LockRect(&lock,NULL,D3DLOCK_READONLY)==D3D_OK);
    const DWORD palette[]={0x43ba79,0xce3520,0x1a74b2,0};
    bool sampled=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++)
        sampled &= (row(lock,y)[x]&0xffffff)==palette[2*(y/32)+x/32];
    TEST(194, sampled);
    TEST(195, capture->UnlockRect()==D3D_OK);
    // Red and green ramps isolate the two bilinear weights. Default
    // wrap contributes samples from across both texture boundaries.
    TEST(198, tex->LockRect(0,&lock,NULL,0)==D3D_OK);
    for (int j=0;j<2;j++) for (int i=0;i<2;i++)
        row(lock,j)[i]=0xff000018 | (i*128<<16) | (j*192<<8);
    TEST(199, tex->UnlockRect(0)==D3D_OK);
    TEST(200, dev->SetSamplerState(0,D3DSAMP_MAGFILTER,D3DTEXF_LINEAR)==D3D_OK);
    TEST(201, dev->BeginScene()==D3D_OK);
    TEST(202, dev->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,square,sizeof(V))==D3D_OK);
    TEST(203, dev->EndScene()==D3D_OK);
    TEST(204, dev->GetRenderTargetData(back,capture)==D3D_OK);
    TEST(205, capture->LockRect(&lock,NULL,D3DLOCK_READONLY)==D3D_OK);
    auto weight=[](int p) {
        int f=2*p-31;
        return f<0 ? -f : f>64 ? 128-f : f;
    };
    bool filtered=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
        DWORD expected=(2*weight(x)<<16) | (3*weight(y)<<8) | 24;
        filtered &= (row(lock,y)[x]&0xffffff)==expected;
    }
    TEST(206, filtered);
    TEST(207, capture->UnlockRect()==D3D_OK);
    // Perspective-correct wrapped coordinates on a red ramp.
    square[1].w=square[2].w=.5f;
    TEST(240, tex->LockRect(0,&lock,NULL,0)==D3D_OK);
    for (int j=0;j<2;j++) {
        row(lock,j)[0]=0xff000018;
        row(lock,j)[1]=0xffff0018;
    }
    TEST(241, tex->UnlockRect(0)==D3D_OK);
    TEST(242, dev->BeginScene()==D3D_OK);
    TEST(243, dev->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,square,sizeof(V))==D3D_OK);
    TEST(244, dev->EndScene()==D3D_OK);
    TEST(245, dev->GetRenderTargetData(back,capture)==D3D_OK);
    TEST(246, capture->LockRect(&lock,NULL,D3DLOCK_READONLY)==D3D_OK);
    bool tilted=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
        int d=255-2*x;
        int f=(512*(2*x+1)+d/2)/d-128;
        UINT w=f<0 ? -f : f>256 ? 512-f : f;
        tilted &= (row(lock,y)[x]&0xffffff)==(((w*255+128)/256<<16)|24);
    }
    TEST(247, tilted);
    TEST(248, capture->UnlockRect()==D3D_OK);
    square[1].w=square[2].w=1;
    TEST(211, tex->LockRect(0,&lock,NULL,0)==D3D_OK);
    for (int j=0;j<2;j++) {
        row(lock,j)[0]=0x00ff0000;
        row(lock,j)[1]=0xc0ff0000;
    }
    TEST(212, tex->UnlockRect(0)==D3D_OK);
    TEST(213, dev->SetRenderState(D3DRS_ALPHABLENDENABLE,TRUE)==D3D_OK &&
              dev->SetRenderState(D3DRS_SRCBLEND,D3DBLEND_SRCALPHA)==D3D_OK &&
              dev->SetRenderState(D3DRS_DESTBLEND,D3DBLEND_INVSRCALPHA)==D3D_OK);
    for (int pass=0;pass<3;pass++) {
        // XYZRHW supplies reciprocal W. The projected midpoint is at 42 2/3.
        if (pass==2) square[1].w=square[2].w=.5f;
        TEST(214, dev->SetSamplerState(0,D3DSAMP_MAGFILTER,pass?D3DTEXF_POINT:D3DTEXF_LINEAR)==D3D_OK);
        TEST(215, dev->Clear(0,NULL,D3DCLEAR_TARGET,0xff0000ff,1,0)==D3D_OK);
        TEST(216, dev->BeginScene()==D3D_OK);
        TEST(217, dev->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,square,sizeof(V))==D3D_OK);
        TEST(218, dev->EndScene()==D3D_OK);
        TEST(219, dev->GetRenderTargetData(back,capture)==D3D_OK);
        TEST(220, capture->LockRect(&lock,NULL,D3DLOCK_READONLY)==D3D_OK);
        bool pixels=true;
        for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
            DWORD a=pass ? (x<(pass==2?43:32) ? 0 : 192) : 3*weight(x);
            pixels &= (row(lock,y)[x]&0xffffff)==((a<<16)|(255-a));
        }
        TEST(221, pixels);
        TEST(222, capture->UnlockRect()==D3D_OK);
    }
    square[1].w=square[2].w=1;
    TEST(223, dev->SetRenderState(D3DRS_ALPHABLENDENABLE,FALSE)==D3D_OK &&
              dev->SetRenderState(D3DRS_SRCBLEND,D3DBLEND_ONE)==D3D_OK &&
              dev->SetRenderState(D3DRS_DESTBLEND,D3DBLEND_ZERO)==D3D_OK);
    TEST(208, dev->SetSamplerState(0,D3DSAMP_MAGFILTER,D3DTEXF_POINT)==D3D_OK);
    int mip_result=mip_checks(dev,back,capture,square);
    if (mip_result) return mip_result;
    mip_result=autogen_checks(api,mode.Format,dev,back,capture,square);
    if (mip_result) return mip_result;
    mip_result=block_checks(api,mode.Format,dev,back,capture,square);
    if (mip_result) return mip_result;
    mip_result=srgb_checks(api,mode.Format,dev,back,capture,square);
    if (mip_result) return mip_result;
    TEST(338,dev->SetTexture(0,tex)==D3D_OK);
    TEST(209, tex->LockRect(0,&lock,NULL,0)==D3D_OK);
    for (int j=0;j<2;j++) for (int i=0;i<2;i++)
        row(lock,j)[i]=0xff000000 | palette[j*2+i];
    TEST(210, tex->UnlockRect(0)==D3D_OK);
    capture->Release();
    back->Release();
    TEST(196, dev->Clear(0,NULL,D3DCLEAR_TARGET,0xff153a73,1,0)==D3D_OK);
    TEST(197, dev->BeginScene()==D3D_OK);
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
    // Check both coverage sizes independently of texture sampling.
    // D3D9 has integer pixel centers, so subtract half a pixel.
    for (int wide=0;wide<2;wide++) {
        int origin=wide ? 0 : 8, right=wide ? 509 : 253, bottom=wide ? 318 : 254;
        float base=float(origin)-0.5f;
        V tile[]={{base+1.f/8,base+8.f/8,0,1,0xff42a65b,0,0},
                  {base+right/8.f,base+9.f/8,0,1,0xff42a65b,0,0},
                  {base+9.f/8,base+bottom/8.f,0,1,0xff42a65b,0,0}};
        TEST(32, SUCCEEDED(dev->Clear(0,NULL,D3DCLEAR_TARGET,0xff000000,1,0)));
        TEST(33, SUCCEEDED(dev->BeginScene()));
        TEST(34, SUCCEEDED(dev->DrawPrimitiveUP(D3DPT_TRIANGLELIST,1,tile,sizeof(V))));
        TEST(35, SUCCEEDED(dev->EndScene()));
        TEST(36, SUCCEEDED(dev->GetRenderTargetData(source,read)));
        TEST(37, SUCCEEDED(read->LockRect(&lock,NULL,D3DLOCK_READONLY)));
        bool covered_exact=true;
        for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
            int u=8*(x-origin)+4, v=8*(y-origin)+4;
            bool covered=(right-1)*(v-8)>u-1 && (9-right)*(v-9)>(bottom-9)*(u-right)
                         && -8*(v-bottom)>(8-bottom)*(u-9);
            covered_exact &= (row(lock,y)[x]&0xffffff)==(covered ? 0x42a65bu : 0u);
        }
        TEST(38, covered_exact);
        TEST(39, SUCCEEDED(read->UnlockRect()));
    }
    // Integer-centered samples and a full opaque RGB ramp. Every pixel
    // has a unique expected result, including across the shared diagonal.
    V ramp[]={{-0.5f,-0.5f,0,1,0xff0000ff,0,0},
              {63.5f,-0.5f,0,1,0xffff0000,0,0},
              {63.5f,63.5f,0,1,0xffffff00,0,0},
              {-0.5f,63.5f,0,1,0xff00ffff,0,0}};
    TEST(181, dev->BeginScene()==D3D_OK);
    TEST(182, dev->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,ramp,sizeof(V))==D3D_OK);
    TEST(183, dev->EndScene()==D3D_OK);
    TEST(184, dev->GetRenderTargetData(source,read)==D3D_OK);
    TEST(185, read->LockRect(&lock,NULL,D3DLOCK_READONLY)==D3D_OK);
    bool exact=true;
    for (int y=0;y<64;y++) {
        for (int x=0;x<64;x++) {
            DWORD r=((2*x+1)*255+64)/128, g=((2*y+1)*255+64)/128;
            exact &= (row(lock,y)[x]&0xffffff)==((r<<16)|(g<<8)|(255-r));
        }
    }
    TEST(186, exact);
    TEST(187, read->UnlockRect()==D3D_OK);
    int result = depth_checks(api, dev, source, read, mode.Format);
    if (result) return result;
    result = index_checks(dev,source,read);
    if (result) return result;
    result = declaration_checks(dev,source,read);
    if (result) return result;
#ifdef DEADOS_GRAPHICS_SUITE
    result = pixel_checks(dev,source,read);
    if (result) return result;
    result = pair_checks(dev,source,read);
    if (result) return result;
#endif
    read->Release();
    source->Release();
    TEST(27, SUCCEEDED(dev->Present(NULL, NULL, NULL, NULL)));
    IDirect3DQuery9 *pending=nullptr;
    TEST(277,dev->CreateQuery(D3DQUERYTYPE_EVENT,&pending)==D3D_OK && pending);
    D3DPRESENT_PARAMETERS blocked=pp;
    TEST(278,dev->Reset(&blocked)==D3DERR_INVALIDCALL);
    TEST(295,pending->Issue(D3DISSUE_END)==D3DERR_INVALIDCALL);
    TEST(296,pending->GetData(nullptr,0,0)==D3DERR_INVALIDCALL);
    TEST(279,pending->Release()==0);
    TEST(28, SUCCEEDED(dev->Reset(&pp)));
#ifdef DEADOS_GRAPHICS_SUITE
    SpotLight prior;
    TEST(600, dev->GetLight(257, &prior) == D3DERR_INVALIDCALL);
#endif
    IDirect3DVertexDeclaration9 *cleared = nullptr;
    DWORD current = ~0u;
    TEST(115, dev->GetVertexDeclaration(&cleared) == D3D_OK && !cleared &&
              dev->GetFVF(&current) == D3D_OK && !current);
    pp.EnableAutoDepthStencil = TRUE;
    pp.AutoDepthStencilFormat = D3DFMT_D24S8;
    TEST(80, dev->Reset(&pp) == D3D_OK);
    TEST(81, auto_depth(dev, 64, 64));
    IDirect3DSurface9 *held = nullptr;
    TEST(76, dev->GetDepthStencilSurface(&held) == D3D_OK && held);
    D3DPRESENT_PARAMETERS retry = pp;
    TEST(77, dev->Reset(&retry) == D3DERR_INVALIDCALL);
    held->Release();
    TEST(78, dev->Reset(&pp) == D3D_OK && auto_depth(dev, 64, 64));
    pp.EnableAutoDepthStencil = FALSE;
    TEST(82, dev->Reset(&pp) == D3D_OK);
    IDirect3DSurface9 *empty = nullptr;
    TEST(83, dev->GetDepthStencilSurface(&empty) == D3DERR_NOTFOUND && !empty);
    TEST(29, dev->Release() == 0);
    pp.EnableAutoDepthStencil = TRUE;
    pp.BackBufferWidth = 48;
    pp.BackBufferHeight = 32;
    TEST(84, api->CreateDevice(0, D3DDEVTYPE_HAL, hwnd, D3DCREATE_SOFTWARE_VERTEXPROCESSING,
                               &pp, &dev) == D3D_OK && dev);
    TEST(85, auto_depth(dev, 48, 32));
#ifdef DEADOS_GRAPHICS_SUITE
    TEST(535, dev->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &source) == D3D_OK);
    result = stretch_checks(dev, source, true);
    if (result) return result;
    result = stage_checks(dev, source, 48, 32);
    if (result) return result;
    source->Release();
#endif
    TEST(86, dev->Release() == 0);
    TEST(30, api->Release() == 0);
    TEST(31, DestroyWindow(hwnd));
#ifndef DEADOS_GRAPHICS_SUITE
    OutputDebugStringA("D3D9 checks passed\n");
#endif
    return 0;
}
