// The x86 HAL uses Texture2 on Direct3D 3 and Surface7 on Direct3D 7.
// Stage zero starts with the solid 00cc11 texture from the single-stage test.
template<class Surface>
static bool paint_light(Surface *s, DWORD right) {
    DDSURFACEDESC2 d = {sizeof(d)};
    if (s->Lock(nullptr, &d, DDLOCK_WAIT, nullptr) != S_OK) return false;
    bool ok = d.lpSurface && d.dwWidth == 4 && d.dwHeight == 4 && d.lPitch >= 16;
    for (UINT y = 0; ok && y < 4; ++y) {
        auto row = reinterpret_cast<DWORD *>(static_cast<BYTE *>(d.lpSurface) + y * d.lPitch);
        for (UINT x = 0; x < 4; ++x) row[x] = x < 2 ? 0xffffff00 : right;
    }
    return s->Unlock(nullptr) == S_OK && ok;
}

template<class Device, class Surface, class Texture, class Caps, class Check>
static int light_maps(Device *dev, const Caps &caps, Surface *map, Texture *light, Texture *base, Check check) {
    constexpr DWORD ops = D3DTEXOPCAPS_MODULATE | D3DTEXOPCAPS_ADD;
    TEST(pair_caps, caps.wMaxTextureBlendStages >= 2 && caps.wMaxSimultaneousTextures >= 2 &&
         (caps.dwFVFCaps & D3DFVFCAPS_TEXCOORDCOUNTMASK) >= 2 && (caps.dwTextureOpCaps & ops) == ops);
    DWORD v = 0;
    TEST(pair_color, dev->GetTextureStageState(1, D3DTSS_COLOROP, &v) == S_OK && v == D3DTOP_DISABLE);
    TEST(pair_alpha, dev->GetTextureStageState(1, D3DTSS_ALPHAOP, &v) == S_OK && v == D3DTOP_DISABLE);
    TEST(pair_index, dev->GetTextureStageState(1, D3DTSS_TEXCOORDINDEX, &v) == S_OK && v == 0);
    TEST(pair_assign, dev->SetTextureStageState(1, D3DTSS_TEXCOORDINDEX, 1) == S_OK &&
         dev->GetTextureStageState(1, D3DTSS_TEXCOORDINDEX, &v) == S_OK && v == 1);
    TEST(pair_arg, dev->GetTextureStageState(1, D3DTSS_COLORARG2, &v) == S_OK && v == D3DTA_CURRENT);
    TEST(pair_mip, dev->GetTextureStageState(1, D3DTSS_MIPFILTER, &v) == S_OK && v == D3DTFP_NONE);
    Texture *got = nullptr;
    TEST(pair_bind, paint_light(map, 0xff3355ff) && dev->SetTexture(1, light) == S_OK &&
         dev->GetTexture(1, &got) == S_OK && got == light);
    got->Release();
    TEST(pair_independent, dev->GetTexture(0, &got) == S_OK && got == base &&
         dev->SetTextureStageState(1, D3DTSS_ADDRESSU, D3DTADDRESS_WRAP) == S_OK &&
         dev->GetTextureStageState(0, D3DTSS_ADDRESSU, &v) == S_OK && v == D3DTADDRESS_CLAMP);
    got->Release();
    auto combine = [dev](DWORD op) {
        return dev->SetTextureStageState(1, D3DTSS_COLOROP, op) == S_OK &&
               dev->SetTextureStageState(1, D3DTSS_ALPHAOP, op) == S_OK;
    };
    TEST(pair_validate, combine(D3DTOP_MODULATE) && dev->ValidateDevice(&v) == S_OK && v == 1);
    struct Vertex { float x, y, z, w; DWORD diffuse, specular; float u, v, s, t; };
    static Vertex quad[] = {
        {-.5f,-.5f,0,1,~0u,0,.125f,.5f,-.125f,.5f}, {79.5f,-.5f,0,1,~0u,0,.125f,.5f,-.125f,.5f},
        {-.5f,63.5f,0,1,~0u,0,.125f,.5f,-.125f,.5f}, {79.5f,63.5f,0,1,~0u,0,.125f,.5f,-.125f,.5f},
    };
    auto draw = [dev, check](DWORD rgb) {
        constexpr DWORD fvf = D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_SPECULAR | D3DFVF_TEX2;
        static WORD indices[] = {0, 1, 2, 2, 1, 3};
        return dev->BeginScene() == S_OK &&
               dev->DrawIndexedPrimitive(D3DPT_TRIANGLELIST, fvf, quad, 4, indices, 6, 0) == S_OK &&
               dev->EndScene() == S_OK && check(rgb);
    };
    TEST(pair_product, draw(0xff004411));
    for (auto &vertex : quad) vertex.diffuse = 0xff228855;
    TEST(pair_tinted, dev->SetTextureStageState(0, D3DTSS_COLOROP, D3DTOP_MODULATE) == S_OK &&
         dev->SetTextureStageState(0, D3DTSS_COLORARG2, D3DTA_DIFFUSE) == S_OK && draw(0xff002406));
    for (auto &vertex : quad) vertex.diffuse = ~0u;
    TEST(pair_clamp, dev->SetTextureStageState(1, D3DTSS_ADDRESSU, D3DTADDRESS_CLAMP) == S_OK &&
         draw(0xff00cc00));
    TEST(pair_wrap, dev->SetTextureStageState(1, D3DTSS_ADDRESSU, D3DTADDRESS_WRAP) == S_OK &&
         draw(0xff004411));
    TEST(pair_coords, dev->SetTextureStageState(1, D3DTSS_TEXCOORDINDEX, 0) == S_OK && draw(0xff00cc00));
    TEST(pair_mixed, dev->SetTextureStageState(1, D3DTSS_COLOROP, D3DTOP_ADD) == S_OK &&
         dev->GetTextureStageState(1, D3DTSS_ALPHAOP, &v) == S_OK && v == D3DTOP_MODULATE && draw(0xffffff11));
    TEST(pair_sum, dev->SetTextureStageState(1, D3DTSS_TEXCOORDINDEX, 1) == S_OK &&
         combine(D3DTOP_ADD) && draw(0xff33ffff));
    // Address the border on both stages, then change only stage
    // one's color. Neither operation modifies the mapped surface.
    for (auto &vertex : quad) vertex.u = 1.25f;
    TEST(pair_edges, dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_BORDER) == S_OK &&
         dev->SetTextureStageState(1, D3DTSS_ADDRESSU, D3DTADDRESS_BORDER) == S_OK &&
         dev->SetTextureStageState(0, D3DTSS_BORDERCOLOR, 0xff105070) == S_OK &&
         dev->SetTextureStageState(1, D3DTSS_BORDERCOLOR, 0xff204011) == S_OK &&
         draw(0xff309081));
    TEST(pair_zero, dev->SetTextureStageState(1, D3DTSS_BORDERCOLOR, 0) == S_OK && draw(0xff105070));
    for (auto &vertex : quad) vertex.u = .125f;
    TEST(pair_address_restore, dev->SetTextureStageState(0, D3DTSS_BORDERCOLOR, 0) == S_OK &&
         dev->SetTextureStageState(0, D3DTSS_ADDRESSU, D3DTADDRESS_CLAMP) == S_OK &&
         dev->SetTextureStageState(1, D3DTSS_ADDRESSU, D3DTADDRESS_WRAP) == S_OK);
    TEST(pair_refresh, paint_light(map, 0xff122034) && draw(0xff12ec45));
    TEST(pair_alias, dev->SetTexture(1, base) == S_OK && draw(0xff00ff22));
    TEST(pair_unbind, dev->SetTexture(1, nullptr) == S_OK &&
         dev->GetTexture(1, &got) == S_OK && !got && draw(0xff00cc11));
    // Keep one reference in the disabled stage until the device is destroyed.
    TEST(pair_restore, combine(D3DTOP_DISABLE) && dev->SetTexture(1, light) == S_OK);
    return 0;
}
