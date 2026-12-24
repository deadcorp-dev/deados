// Use the same render-target operations on classic and Ex devices.
static int stretch_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *back, bool autoDepth) {
    constexpr D3DFORMAT fmt = D3DFMT_A8R8G8B8;
    constexpr DWORD filters = D3DPTFILTERCAPS_MINFPOINT | D3DPTFILTERCAPS_MAGFPOINT |
                              D3DPTFILTERCAPS_MINFLINEAR | D3DPTFILTERCAPS_MAGFLINEAR;
    D3DCAPS9 caps;
    TEST(610, d->GetDeviceCaps(&caps) == D3D_OK && (caps.DevCaps2 & D3DDEVCAPS2_CAN_STRETCHRECT_FROM_TEXTURES) &&
              (caps.StretchRectFilterCaps & filters) == filters);
    IDirect3DSurface9 *source = nullptr, *level = nullptr, *dest = nullptr, *copy = nullptr, *depth = nullptr;
    IDirect3DTexture9 *tex = nullptr;
    TEST(611, d->CreateRenderTarget(2, 2, fmt, D3DMULTISAMPLE_NONE, 0, FALSE, &source, nullptr) == D3D_OK &&
              d->CreateRenderTarget(8, 8, fmt, D3DMULTISAMPLE_NONE, 0, FALSE, &dest, nullptr) == D3D_OK &&
              d->CreateTexture(8, 8, 1, D3DUSAGE_RENDERTARGET, fmt, D3DPOOL_DEFAULT, &tex, nullptr) == D3D_OK &&
              tex->GetSurfaceLevel(0, &level) == D3D_OK &&
              d->CreateOffscreenPlainSurface(8, 8, fmt, D3DPOOL_SYSTEMMEM, &copy, nullptr) == D3D_OK);
    auto check = [&](IDirect3DSurface9 *rt, auto expected) {
        D3DLOCKED_RECT lock = {};
        if (d->GetRenderTargetData(rt, copy) != D3D_OK ||
            copy->LockRect(&lock, nullptr, D3DLOCK_READONLY) != D3D_OK) return false;
        bool ok = lock.pBits && lock.Pitch >= 32;
        for (int y = 0; ok && y < 8; ++y) {
            auto line = static_cast<BYTE *>(lock.pBits) + y * lock.Pitch;
            for (int x = 0; x < 8; ++x)
                ok &= reinterpret_cast<DWORD *>(line)[x] == expected(x, y);
        }
        return copy->UnlockRect() == D3D_OK && ok;
    };
    TEST(612, (!autoDepth || d->GetDepthStencilSurface(&depth) == D3D_OK) &&
              d->SetDepthStencilSurface(nullptr) == D3D_OK && d->SetRenderTarget(0, source) == D3D_OK &&
              d->SetRenderState(D3DRS_LIGHTING, FALSE) == D3D_OK &&
              d->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1) == D3D_OK);
    struct Vertex { float x, y, z, w; DWORD color; float u, v; };
    auto quad = [&](float side, DWORD color, float z = 0.f) {
        Vertex vertices[] = {{-.5f, -.5f, z, 1, color, 0, 0}, {side, -.5f, z, 1, color, 1, 0},
                             {-.5f, side, z, 1, color, 0, 1}, {side, side, z, 1, color, 1, 1}};
        return d->BeginScene() == D3D_OK &&
               d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, sizeof(Vertex)) == D3D_OK &&
               d->EndScene() == D3D_OK;
    };
    constexpr DWORD seed = 0xb754a029;
    auto color = [](int x, int y) { return 0x20304050u + x * 0x08040000u + y * 0x00000804u; };
    RECT right = {1, 0, 2, 1}, bottom = {0, 1, 1, 2};
    TEST(613, d->Clear(0, nullptr, D3DCLEAR_TARGET, color(8, 8), 1, 0) == D3D_OK &&
              quad(.5f, color(0, 0)) && d->SetRenderTarget(0, dest) == D3D_OK &&
              d->ColorFill(source, &right, color(8, 0)) == D3D_OK &&
              d->ColorFill(source, &bottom, color(0, 8)) == D3D_OK);
    RECT corner = {6, 6, 8, 8};
    auto inset = [&](int x, int y) { return x < 6 || y < 6 ? seed : color((x-6)*8, (y-6)*8); };
    TEST(614, d->ColorFill(level, nullptr, seed) == D3D_OK &&
              d->StretchRect(source, nullptr, level, &corner, D3DTEXF_NONE) == D3D_OK &&
              d->StretchRect(level, nullptr, dest, nullptr, D3DTEXF_NONE) == D3D_OK);
    TEST(615, check(dest, inset) && check(dest, inset));
    RECT center = {2, 1, 6, 5};
    TEST(616, d->StretchRect(level, &corner, dest, &center, D3DTEXF_POINT) == D3D_OK &&
              check(dest, [&](int x, int y) {
                  return x >= 2 && x < 6 && y >= 1 && y < 5 ? color(x >= 4 ? 8 : 0, y >= 3 ? 8 : 0)
                                                             : inset(x, y);
              }));
    // For 2 to 8, center samples lie on eighths of the source interval.
    auto weight = [](int i) { return i < 2 ? 0 : i >= 6 ? 8 : 2*i - 3; };
    auto ramp = [&](int x, int y) { return color(weight(x), weight(y)); };
    TEST(617, d->StretchRect(source, nullptr, level, nullptr, D3DTEXF_LINEAR) == D3D_OK && check(level, ramp));
    auto sample = [&]() {
        return d->SetTexture(0, tex) == D3D_OK && quad(7.5f, 0xffffffff) && d->SetTexture(0, nullptr) == D3D_OK;
    };
    TEST(618, sample() && check(dest, ramp));
    TEST(619, d->SetRenderTarget(0, level) == D3D_OK &&
              d->Clear(0, nullptr, D3DCLEAR_TARGET, seed, 1, 0) == D3D_OK &&
              quad(.5f, color(8, 8)) && d->SetRenderTarget(0, dest) == D3D_OK && sample() &&
              check(dest, [&](int x, int y) { return x || y ? seed : color(8, 8); }));
    // Change the rendered texture with just a draw. Reusing the view from
    // the previous draw would leave the upper-left four pixels incorrect.
    TEST(623, d->SetRenderTarget(0, level) == D3D_OK && quad(1.5f, color(0, 8)) &&
              d->SetRenderTarget(0, dest) == D3D_OK && sample() &&
              check(dest, [&](int x, int y) { return x < 2 && y < 2 ? color(0, 8) : seed; }));

    // Depth remains bound when color changes. The first draw must fail
    // at 0.5 against 0.75. The second should pass against the same plane.
    IDirect3DSurface9 *shared = nullptr;
    TEST(624, d->CreateDepthStencilSurface(8, 8, D3DFMT_D16, D3DMULTISAMPLE_NONE, 0,
                                          FALSE, &shared, nullptr) == D3D_OK &&
              d->SetDepthStencilSurface(shared) == D3D_OK && d->SetRenderState(D3DRS_ZENABLE, TRUE) == D3D_OK &&
              d->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, .75f, 0) == D3D_OK);
    TEST(625, d->SetRenderTarget(0, level) == D3D_OK && d->SetRenderState(D3DRS_ZFUNC, D3DCMP_GREATER) == D3D_OK &&
              quad(7.5f, 0xffffffff, .5f) &&
              check(level, [&](int x, int y) { return x < 2 && y < 2 ? color(0, 8) : seed; }));
    TEST(626, d->SetRenderTarget(0, dest) == D3D_OK && d->SetRenderState(D3DRS_ZFUNC, D3DCMP_LESSEQUAL) == D3D_OK &&
              quad(7.5f, 0xff50812a, .5f) && check(dest, [](int, int) { return 0xff50812au; }) &&
              d->SetDepthStencilSurface(nullptr) == D3D_OK && shared->Release() == 0 &&
              d->SetRenderState(D3DRS_ZENABLE, autoDepth) == D3D_OK);
    // Complement requires the software combiner. It must see this last fill.
    TEST(627, d->ColorFill(level, &corner, 0x367dbd84) == D3D_OK &&
              d->SetTextureStageState(0, D3DTSS_COLORARG1, D3DTA_TEXTURE | D3DTA_COMPLEMENT) == D3D_OK &&
              sample() && check(dest, [&](int x, int y) {
                  DWORD pixel = x >= 6 && y >= 6 ? 0x367dbd84 : x < 2 && y < 2 ? color(0, 8) : seed;
                  return pixel ^ 0xffffff;
              }) && d->SetTextureStageState(0, D3DTSS_COLORARG1, D3DTA_TEXTURE) == D3D_OK);
    // A locked X8 source may have a zero high byte. After minification
    // and sampling into A8, every pixel must nevertheless be opaque.
    IDirect3DTexture9 *input = nullptr, *reduced = nullptr;
    IDirect3DSurface9 *src = nullptr, *dst = nullptr;
    D3DLOCKED_RECT lock = {};
    TEST(628, d->CreateTexture(4, 4, 1, D3DUSAGE_DYNAMIC, D3DFMT_X8R8G8B8, D3DPOOL_DEFAULT,
                              &input, nullptr) == D3D_OK &&
              d->CreateTexture(2, 2, 1, D3DUSAGE_RENDERTARGET, D3DFMT_X8R8G8B8, D3DPOOL_DEFAULT,
                              &reduced, nullptr) == D3D_OK &&
              input->GetSurfaceLevel(0, &src) == D3D_OK && reduced->GetSurfaceLevel(0, &dst) == D3D_OK &&
              input->LockRect(0, &lock, nullptr, D3DLOCK_DISCARD) == D3D_OK && lock.pBits && lock.Pitch >= 16);
    for (int y = 0; y < 4; ++y) {
        auto line = static_cast<BYTE *>(lock.pBits) + y * lock.Pitch;
        for (int x = 0; x < 4; ++x)
            reinterpret_cast<DWORD *>(line)[x] = 0x00102030 + x * 0x080400 + y * 0x000810;
    }
    TEST(629, input->UnlockRect(0) == D3D_OK &&
              d->StretchRect(src, nullptr, dst, nullptr, D3DTEXF_LINEAR) == D3D_OK &&
              d->SetTexture(0, reduced) == D3D_OK && quad(7.5f, 0xffffffff) && d->SetTexture(0, nullptr) == D3D_OK);
    src->Release();
    dst->Release();
    TEST(630, input->Release() == 0 && reduced->Release() == 0 && check(dest, [](int x, int y) {
                  return 0xff142638u + (x >= 4 ? 0x100800 : 0) + (y >= 4 ? 0x001020 : 0);
              }));
    TEST(620, d->StretchRect(level, nullptr, copy, nullptr, D3DTEXF_NONE) == D3DERR_INVALIDCALL);
    TEST(621, d->SetRenderTarget(0, back) == D3D_OK && d->SetDepthStencilSurface(depth) == D3D_OK);
    if (depth) depth->Release();
    level->Release();
    TEST(622, tex->Release() == 0 && dest->Release() == 0 && source->Release() == 0 && copy->Release() == 0);
    return 0;
}
