// Run the same light map draws with D3D8, D3D9 and D3D9Ex. Both
// texture rows vary in U. The second stage gets Y through TEXCOORD1.
#if DIRECT3D_VERSION < 0x0900
using StageDevice = IDirect3DDevice8;
using StageTexture = IDirect3DTexture8;
using StageSurface = IDirect3DSurface8;
using StageCaps = D3DCAPS8;
#else
using StageDevice = IDirect3DDevice9;
using StageTexture = IDirect3DTexture9;
using StageSurface = IDirect3DSurface9;
using StageCaps = D3DCAPS9;
#endif

static int stage_checks(StageDevice *device, StageSurface *target, UINT w, UINT h) {
    StageCaps caps;
    TEST(510, device->GetDeviceCaps(&caps) == D3D_OK &&
              caps.MaxTextureBlendStages >= 2 && caps.MaxSimultaneousTextures >= 2);
    StageSurface *copy = nullptr;
    const DWORD fvf = D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX2;
#if DIRECT3D_VERSION < 0x0900
    TEST(511, device->CreateImageSurface(w, h, D3DFMT_X8R8G8B8, &copy) == D3D_OK &&
              device->SetVertexShader(fvf) == D3D_OK);
#else
    TEST(511, device->CreateOffscreenPlainSurface(w, h, D3DFMT_X8R8G8B8, D3DPOOL_SYSTEMMEM,
                                                 &copy, nullptr) == D3D_OK && device->SetFVF(fvf) == D3D_OK);
#endif
    constexpr DWORD base[] = {0x40ff0040, 0x8000ff80}, light[] = {0x402048ff, 0x60603000};
    auto bind = [&](UINT slot, const DWORD *colors) {
        StageTexture *image = nullptr;
#if DIRECT3D_VERSION < 0x0900
        if (device->CreateTexture(2, 1, 1, 0, D3DFMT_A8R8G8B8, D3DPOOL_MANAGED, &image) != D3D_OK)
            return false;
        bool ok = device->SetTextureStageState(slot, D3DTSS_ADDRESSU, D3DTADDRESS_CLAMP) == D3D_OK &&
                  device->SetTextureStageState(slot, D3DTSS_ADDRESSV, D3DTADDRESS_CLAMP) == D3D_OK;
#else
        if (device->CreateTexture(2, 1, 1, D3DUSAGE_DYNAMIC, D3DFMT_A8R8G8B8, D3DPOOL_DEFAULT,
                                  &image, nullptr) != D3D_OK) return false;
        bool ok = device->SetSamplerState(slot, D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP) == D3D_OK &&
                  device->SetSamplerState(slot, D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP) == D3D_OK;
#endif
        D3DLOCKED_RECT lock = {};
        ok = ok && image->LockRect(0, &lock, nullptr, 0) == D3D_OK;
        if (ok) {
            static_cast<DWORD *>(lock.pBits)[0] = colors[0];
            static_cast<DWORD *>(lock.pBits)[1] = colors[1];
            ok = image->UnlockRect(0) == D3D_OK && device->SetTexture(slot, image) == D3D_OK;
        }
        image->Release();
        return ok;
    };
    auto set = [&](UINT i, D3DTEXTURESTAGESTATETYPE key, DWORD value) {
        return device->SetTextureStageState(i, key, value) == D3D_OK;
    };
    auto op = [&](UINT i, DWORD mode) {
        return set(i, D3DTSS_COLOROP, mode) && set(i, D3DTSS_ALPHAOP, mode);
    };
    TEST(512, bind(0, base) && bind(1, light) &&
              device->SetRenderState(D3DRS_ALPHATESTENABLE, FALSE) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHABLENDENABLE, FALSE) == D3D_OK &&
              device->SetRenderState(D3DRS_ZENABLE, FALSE) == D3D_OK &&
              device->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE) == D3D_OK &&
              device->SetRenderState(D3DRS_LIGHTING, FALSE) == D3D_OK);
    auto configure = [&](UINT i) {
        return set(i, D3DTSS_COLORARG1, D3DTA_TEXTURE) && set(i, D3DTSS_COLORARG2, D3DTA_CURRENT) &&
               set(i, D3DTSS_ALPHAARG1, D3DTA_TEXTURE) && set(i, D3DTSS_ALPHAARG2, D3DTA_CURRENT) &&
               set(i, D3DTSS_TEXCOORDINDEX, i);
    };
    TEST(513, configure(0) && configure(1));
    DWORD passes = 0;
    TEST(514, op(0, D3DTOP_SELECTARG1) && op(1, D3DTOP_MODULATE) &&
              device->ValidateDevice(&passes) == D3D_OK && passes == 1);

    struct Vertex { float x,y,z,w; DWORD color; float u,v,s,t; };
    const float r = w - .5f, b = h - .5f;
    constexpr DWORD diffuse = 0xff102030;
    Vertex quad[] = {
        {-.5f,-.5f,.5f,1,diffuse,0,0,0,0}, {r,-.5f,.5f,1,diffuse,1,0,0,1},
        {-.5f,b,.5f,1,diffuse,0,1,1,0}, {r,b,.5f,1,diffuse,1,1,1,1},
    };
    auto draw_strip = [&](const void *vertices, UINT stride, auto expected) {
        if (device->BeginScene() != D3D_OK) return false;
        HRESULT hr = device->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, stride);
        if (device->EndScene() != D3D_OK || hr != D3D_OK) return false;
#if DIRECT3D_VERSION < 0x0900
        if (device->CopyRects(target, nullptr, 0, copy, nullptr) != D3D_OK) return false;
#else
        if (device->GetRenderTargetData(target, copy) != D3D_OK) return false;
#endif
        D3DLOCKED_RECT lock = {};
        if (copy->LockRect(&lock, nullptr, D3DLOCK_READONLY) != D3D_OK) return false;
        bool ok = true;
        for (UINT y = 0; y < h; ++y) {
            auto line = static_cast<const BYTE *>(lock.pBits) + y * lock.Pitch;
            for (UINT x = 0; x < w; ++x) {
                DWORD want = expected(x, y);
                ok &= ((reinterpret_cast<const DWORD *>(line)[x] ^ want) & 0xffffff) == 0;
            }
        }
        return copy->UnlockRect() == D3D_OK && ok;
    };
    auto draw_pixels = [&](auto expected) {
        return draw_strip(quad, sizeof(Vertex), expected);
    };
    auto draw = [&](auto expected) {
        return draw_pixels([&](UINT x, UINT y) { return expected(x >= w/2, y >= h/2); });
    };
    auto combine = [](DWORD a, DWORD b, bool add) {
        DWORD result = 0;
        for (UINT i = 0; i < 24; i += 8) {
            DWORD x = a >> i & 255, y = b >> i & 255;
            DWORD c = add ? x + y : (x*y + 127)/255;
            result |= (c > 255 ? 255 : c) << i;
        }
        return result;
    };
    auto product = [&](UINT x, UINT y) { return combine(base[x], light[y], false); };
    auto sum = [&](UINT x, UINT y) { return combine(base[x], light[y], true); };
    constexpr DWORD tint = 0x805577aa;
    for (auto &v : quad) v.color = tint;
    auto tinted = [&](UINT x, UINT y) { return combine(combine(base[x], tint, false), light[y], false); };
    TEST(538, op(0, D3DTOP_MODULATE) && draw(tinted));
    // With diffuse alpha, the left half stays below 14/255. The RGB
    // output ignores diffuse here, so just the right half loses its tint.
    TEST(539, set(0, D3DTSS_COLOROP, D3DTOP_SELECTARG1) &&
              device->SetRenderState(D3DRS_ALPHAFUNC, D3DCMP_GREATER) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHAREF, 14) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHATESTENABLE, TRUE) == D3D_OK &&
              draw([&](UINT x, UINT y) { return x ? product(x,y) : tinted(x,y); }));
    // Without diffuse alpha the right half passes even at 28/255.
    TEST(540, set(0, D3DTSS_COLOROP, D3DTOP_MODULATE) &&
              set(0, D3DTSS_ALPHAOP, D3DTOP_SELECTARG1) &&
              device->SetRenderState(D3DRS_ALPHAREF, 28) == D3D_OK && draw(tinted));
    for (auto &v : quad) v.color = diffuse;
    TEST(515, op(0, D3DTOP_SELECTARG1) &&
              device->SetRenderState(D3DRS_ALPHATESTENABLE, FALSE) == D3D_OK && draw(product));
    // Keep the product on the left. Only the right half has a product
    // of texture alphas above 28/255. Adding alphas would pass everywhere.
    TEST(536, set(1, D3DTSS_COLOROP, D3DTOP_ADD) &&
              device->SetRenderState(D3DRS_ALPHAFUNC, D3DCMP_GREATER) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHAREF, 28) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHATESTENABLE, TRUE) == D3D_OK &&
              draw([&](UINT x, UINT y) { return x ? sum(x,y) : product(x,y); }));
    TEST(537, device->SetRenderState(D3DRS_ALPHATESTENABLE, FALSE) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHAFUNC, D3DCMP_ALWAYS) == D3D_OK &&
              device->SetRenderState(D3DRS_ALPHAREF, 0) == D3D_OK);
    TEST(516, op(1, D3DTOP_ADD) && draw(sum));

    // The base and light map use different coordinates. Move each
    // past one mirror period, then switch to independent borders.
    auto address = [&](UINT slot, DWORD mode, DWORD border = 0) {
#if DIRECT3D_VERSION < 0x0900
        return set(slot, D3DTSS_ADDRESSU, mode) && set(slot, D3DTSS_BORDERCOLOR, border);
#else
        return device->SetSamplerState(slot, D3DSAMP_ADDRESSU, mode) == D3D_OK &&
               device->SetSamplerState(slot, D3DSAMP_BORDERCOLOR, border) == D3D_OK;
#endif
    };
    for (auto &v : quad) v.u -= 2;
    TEST(548, address(0, D3DTADDRESS_MIRRORONCE) &&
              draw([&](UINT, UINT y) { return sum(1, y); }));
    for (auto &v : quad) v.s += 2;
    TEST(549, address(1, D3DTADDRESS_MIRRORONCE) &&
              draw([&](UINT, UINT) { return sum(1, 1); }));
    TEST(550, address(0, D3DTADDRESS_BORDER, 0xff105070) &&
              address(1, D3DTADDRESS_BORDER, 0xff204011) &&
              draw([](UINT, UINT) { return 0x309081u; }));
    for (auto &v : quad) {
        v.u += 2;
        v.s -= 2;
    }
    TEST(551, address(0, D3DTADDRESS_CLAMP) && address(1, D3DTADDRESS_CLAMP));
#if DIRECT3D_VERSION >= 0x0900 && defined(DEADOS_GRAPHICS_SUITE)
    // Also use the programmable pipeline with the same two images.
    // Move the second binding to s15 without changing TEXCOORD1.
    {
        IDirect3DBaseTexture9 *second = nullptr;
        TEST(526, device->GetTexture(1, &second) == D3D_OK && second &&
                  device->SetTexture(15, second) == D3D_OK &&
                  device->SetSamplerState(15, D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP) == D3D_OK &&
                  device->SetSamplerState(15, D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP) == D3D_OK);
        second->Release();
        auto program = [&](const DWORD *code) {
            IDirect3DPixelShader9 *ps = nullptr;
            if (device->CreatePixelShader(code, &ps) != D3D_OK) return false;
            HRESULT hr = device->SetPixelShader(ps);
            ps->Release();
            return hr == D3D_OK;
        };
        TEST(527, program(lightmap_code) && draw(product));
        TEST(528, program(addmap_code) && draw(sum));

        // The base and light colors give exact byte products. Rounding
        // the factor to a byte first changes all three result channels.
        const float k[] = {.288f, .061f, .935f, .5f};
        const float changed[] = {.712f, .939f, .065f, .5f};
        auto scaled = [](DWORD rgb, UINT r, UINT g, UINT b, UINT divisor) {
            auto channel = [=](UINT shift, UINT factor) {
                return ((((rgb >> shift) & 255) * factor + divisor/2) / divisor) << shift;
            };
            return channel(16, r) | channel(8, g) | channel(0, b);
        };
        auto original = [&](UINT x, UINT y) { return scaled(product(x,y), 288, 61, 935, 1000); };
        auto updated = [&](DWORD rgb) { return scaled(rgb, 712, 939, 65, 1000); };
        TEST(541, device->SetPixelShaderConstantF(3, k, 1) == D3D_OK &&
                  program(layer_tint_code) && draw(original));
        // Change only c3. Alpha 0.5 times the texture product passes
        // on the right, exposing the earlier contents on the left.
        TEST(542, device->SetPixelShaderConstantF(3, changed, 1) == D3D_OK &&
                  device->SetRenderState(D3DRS_ALPHAFUNC, D3DCMP_GREATER) == D3D_OK &&
                  device->SetRenderState(D3DRS_ALPHAREF, 14) == D3D_OK &&
                  device->SetRenderState(D3DRS_ALPHATESTENABLE, TRUE) == D3D_OK &&
                  draw([&](UINT x, UINT y) { return x ? updated(product(x,y)) : original(x,y); }));
        TEST(543, device->SetRenderState(D3DRS_ALPHATESTENABLE, FALSE) == D3D_OK &&
                  device->SetRenderState(D3DRS_ALPHAFUNC, D3DCMP_ALWAYS) == D3D_OK &&
                  device->SetRenderState(D3DRS_ALPHAREF, 0) == D3D_OK &&
                  program(layer_first_code) &&
                  draw([&](UINT x, UINT y) { return updated(product(x,y)); }));
        // A local DEF takes precedence over the device register bank.
        TEST(544, device->SetPixelShaderConstantF(0, changed, 1) == D3D_OK &&
                  program(layer_defined_code) && draw(original));
        TEST(545, program(one_tint_code) &&
                  draw([&](UINT, UINT y) { return updated(light[y]); }));
        // A single PS computes the tint from signed constants. The
        // second draw must see the new fraction with both images resident.
        const float fraction[] = {-1.25f, 2.5f, -3.75f, .5f};
        const float revised[] = {2.75f, -3.25f, 1.5f, .5f};
        TEST(552, program(layer_fraction_code) &&
                  device->SetPixelShaderConstantF(3, fraction, 1) == D3D_OK &&
                  draw([&](UINT x, UINT y) { return scaled(product(x,y), 1, 2, 3, 4); }));
        TEST(553, device->SetPixelShaderConstantF(3, revised, 1) == D3D_OK &&
                  draw([&](UINT x, UINT y) { return scaled(product(x,y), 3, 1, 2, 4); }));

        // Reconstruct the first UV with comparisons against a unit direction.
        // The second sample uses transposed UV scaled by |c12.w| / c5.w.
        struct Point { float x,y,z,u,v; };
        const float left = -1.f - 1.f/w, top = 1.f + 1.f/h;
        const Point clip[] = {
            {left,top,.5f,0,0}, {left+2,top,.5f,1,0},
            {left,top-2,.5f,0,1}, {left+2,top-2,.5f,1,1},
        };
        const float axes[] = {0,1,0,0, 0,0,0,2};
        const float direction[] = {0,3,4,-2};
        IDirect3DVertexShader9 *mapped = nullptr;
        TEST(563, device->CreateVertexShader(directions_code, &mapped) == D3D_OK && mapped &&
                  device->SetFVF(D3DFVF_XYZ | D3DFVF_TEX1) == D3D_OK &&
                  device->SetVertexShader(mapped) == D3D_OK &&
                  device->SetVertexShaderConstantF(4, axes, 2) == D3D_OK &&
                  device->SetVertexShaderConstantF(12, direction, 1) == D3D_OK);
        mapped->Release();
        TEST(564, program(lightmap_code) && draw_strip(clip, sizeof(Point), [&](UINT x, UINT y) {
            return product(x >= w/2, y >= h/2);
        }));
        TEST(565, device->SetVertexShader(nullptr) == D3D_OK && device->SetFVF(fvf) == D3D_OK);

        // Model 3 assigns the position to o1 and reorders both UVs.
        // Match by semantic across stages, including color in a third input.
        IDirect3DVertexShader9 *vs3 = nullptr;
        TEST(570, device->CreateVertexShader(mapped_vertex_code, &vs3) == D3D_OK && vs3);
        UINT bytes = sizeof(mapped_vertex_code);
        DWORD words[sizeof(mapped_vertex_code)/sizeof(DWORD)];
        bool intact = vs3->GetFunction(words, &bytes) == D3D_OK && bytes == sizeof(words);
        for (UINT i = 0; intact && i < sizeof(words)/sizeof(DWORD); ++i)
            intact = words[i] == mapped_vertex_code[i];
        TEST(571, intact && device->SetFVF(D3DFVF_XYZ | D3DFVF_TEX1) == D3D_OK &&
                  device->SetVertexShader(vs3) == D3D_OK && program(mapped_pixel_code));
        vs3->Release();
        const float high[] = {.25f,.5f,.75f,1}, low[] = {.75f,.25f,.5f,1};
        float saved[4] = {};
        TEST(572, device->SetVertexShaderConstantF(255, low, 1) == D3D_OK &&
                  device->SetPixelShaderConstantF(223, high, 1) == D3D_OK &&
                  device->GetPixelShaderConstantF(223, saved, 1) == D3D_OK &&
                  saved[0] == high[0] && saved[1] == high[1] && saved[2] == high[2] && saved[3] == high[3]);
        auto mapped_draw = [&](UINT red, UINT green, UINT blue) {
            return draw_strip(clip, sizeof(Point), [&](UINT x, UINT y) {
                return scaled(product(x >= w/2, y >= h/2), red, green, blue, 4);
            });
        };
        TEST(573, mapped_draw(1,2,3));
        TEST(574, device->SetPixelShaderConstantF(223, low, 1) == D3D_OK && mapped_draw(3,1,2));
        TEST(575, device->SetVertexShaderConstantF(255, high, 1) == D3D_OK &&
                  program(mapped_color_code) && mapped_draw(1,2,3));
        // Both shaders use b15. Each stage has its own register bank.
        const BOOL switches[] = {TRUE,FALSE};
        const int counts[] = {2,-7,4,0, 0,1,-1,0};
        BOOL flags[2] = {};
        int back[8] = {};
        TEST(590, device->SetVertexShaderConstantB(14,switches,2)==D3D_OK &&
                  device->SetPixelShaderConstantB(14,switches,2)==D3D_OK &&
                  device->SetVertexShaderConstantI(14,counts,2)==D3D_OK &&
                  device->SetPixelShaderConstantI(14,counts,2)==D3D_OK);
        TEST(591, device->GetVertexShaderConstantI(14,back,2)==D3D_OK &&
                  back[0]==2 && back[1]==-7 && back[6]==-1 &&
                  device->GetPixelShaderConstantB(14,flags,2)==D3D_OK && flags[0] && !flags[1]);
        const float factors[] = {.25f,.5f,.75f,1, 1,.5f,1,1};
        const float step[] = {.5f,1,.5f,1};
        IDirect3DVertexShader9 *branch = nullptr;
        TEST(592, device->CreateVertexShader(mapped_branch_vertex_code,&branch)==D3D_OK &&
                  branch && device->SetVertexShader(branch)==D3D_OK &&
                  program(mapped_branch_pixel_code) &&
                  device->SetPixelShaderConstantF(3,factors,2)==D3D_OK &&
                  device->SetPixelShaderConstantF(223,step,1)==D3D_OK);
        branch->Release();
        TEST(593, mapped_draw(1,2,3));
        TEST(594, device->SetPixelShaderConstantB(15,switches,1)==D3D_OK &&
                  device->SetPixelShaderConstantI(15,counts,1)==D3D_OK &&
                  device->GetVertexShaderConstantB(14,flags,2)==D3D_OK && flags[0] && !flags[1] &&
                  device->GetPixelShaderConstantI(15,back,1)==D3D_OK && back[0]==2 && back[1]==-7 &&
                  mapped_draw(1,2,1));
        TEST(595, device->SetVertexShaderConstantB(15,switches,1)==D3D_OK &&
                  draw_strip(clip,sizeof(Point),[&](UINT x, UINT y) {
                      return scaled(product(x < w/2, y >= h/2),1,2,1,4);
                  }));
        TEST(596, device->SetPixelShaderConstantB(15,switches+1,1)==D3D_OK &&
                  device->SetVertexShaderConstantB(15,switches+1,1)==D3D_OK &&
                  device->SetPixelShaderConstantI(15,counts+4,1)==D3D_OK && mapped_draw(1,2,3));
        // Relative vertex constants start at c120+aL. Skip the middle
        // value with a stride of two, then select that value alone.
        IDirect3DVertexShader9 *loop = nullptr;
        const float terms[] = {.25f,0,-.25f,0, 0,-.25f,.25f,0, .25f,0,0,0};
        const int stride[] = {2,0,2,0};
        const int middle[] = {1,1,1,0};
        TEST(597, device->CreateVertexShader(mapped_loop_vertex_code,&loop)==D3D_OK && loop &&
                  device->SetVertexShader(loop)==D3D_OK && program(mapped_color_code) &&
                  device->SetVertexShaderConstantF(120,terms,3)==D3D_OK &&
                  device->SetVertexShaderConstantF(255,high,1)==D3D_OK);
        loop->Release();
        TEST(598, device->SetVertexShaderConstantI(15,stride,1)==D3D_OK && mapped_draw(3,2,2));
        TEST(599, device->SetVertexShaderConstantI(15,middle,1)==D3D_OK && mapped_draw(1,1,4));
        TEST(576, device->SetVertexShader(nullptr) == D3D_OK && device->SetFVF(fvf) == D3D_OK);

        // The factor varies from 1/5 to 1. Compute the reference at
        // each pixel center, before any rounding to a channel value.
        for (auto &v : quad) v.color = v.x < 0 ? 0xff333333 : 0xffffffff;
        auto gradient = [&](UINT x, DWORD rgb) {
            const UINT n = w + 4*x + 2;
            return scaled(rgb, n, n, n, 5*w);
        };
        TEST(546, program(one_diffuse_code) &&
                  draw_pixels([&](UINT x, UINT) { return gradient(x, base[x >= w/2]); }));
        TEST(547, program(layer_diffuse_code) && draw_pixels([&](UINT x, UINT y) {
            return gradient(x, product(x >= w/2, y >= h/2));
        }));
        for (auto &v : quad) v.color = diffuse;
        TEST(529, device->SetPixelShader(nullptr) == D3D_OK && device->SetTexture(15, nullptr) == D3D_OK);
    }
#endif
    TEST(517, set(1, D3DTSS_TEXCOORDINDEX, 0) &&
              draw([&](UINT x, UINT) { return sum(x, x); }));
    TEST(518, set(1, D3DTSS_TEXCOORDINDEX, 1) && set(1, D3DTSS_COLORARG2, D3DTA_DIFFUSE) &&
              draw([&](UINT, UINT y) { return combine(diffuse, light[y], true); }));
    TEST(519, set(1, D3DTSS_COLORARG2, D3DTA_CURRENT | D3DTA_COMPLEMENT) &&
              draw([&](UINT x, UINT y) { return combine(~base[x], light[y], true); }));
    // Only the second stage samples a texture. Its CURRENT input is
    // the original diffuse color forwarded by the first stage.
    TEST(530, op(0, D3DTOP_SELECTARG2) && set(1, D3DTSS_COLORARG2, D3DTA_CURRENT) &&
              draw([&](UINT, UINT y) { return combine(diffuse, light[y], true); }));
    TEST(531, op(0, D3DTOP_SELECTARG1) && set(1, D3DTSS_COLOROP, D3DTOP_SELECTARG2) &&
              set(1, D3DTSS_COLORARG2, D3DTA_CURRENT | D3DTA_ALPHAREPLICATE) &&
              draw([&](UINT x, UINT) { return (base[x] >> 24) * 0x010101; }));
    TEST(520, set(1, D3DTSS_COLORARG2, D3DTA_CURRENT) &&
              set(0, D3DTSS_COLOROP, D3DTOP_DISABLE) &&
              draw([&](UINT, UINT) { return diffuse; }));
    TEST(521, op(0, D3DTOP_SELECTARG1) && op(1, D3DTOP_MODULATE) && draw(product));
#if DIRECT3D_VERSION < 0x0900
    IDirect3DBaseTexture8 *first = nullptr;
#else
    IDirect3DBaseTexture9 *first = nullptr;
#endif
    // Change only the second filter. A constant U at the midpoint of
    // the two light texels must interpolate before modulation.
#if DIRECT3D_VERSION < 0x0900
    auto filter = [&](DWORD mag) { return device->SetTextureStageState(1, D3DTSS_MAGFILTER, mag); };
#else
    auto filter = [&](DWORD mag) { return device->SetSamplerState(1, D3DSAMP_MAGFILTER, mag); };
#endif
    TEST(532, filter(D3DTEXF_LINEAR) == D3D_OK);
    for (auto &v : quad) v.s = .5f;
    TEST(533, draw([&](UINT x, UINT) { return combine(base[x], 0x50403c80, false); }));
    TEST(534, filter(D3DTEXF_POINT) == D3D_OK);
    for (auto &v : quad) v.s = v.v;
    TEST(522, device->GetTexture(0, &first) == D3D_OK && first && device->SetTexture(1, first) == D3D_OK);
    first->Release();
    TEST(523, draw([&](UINT x, UINT y) { return combine(base[x], base[y], false); }));
    TEST(524, device->SetTexture(1, nullptr) == D3D_OK &&
              draw([&](UINT x, UINT) { return base[x]; }));
    TEST(525, op(1, D3DTOP_DISABLE) && device->SetTexture(0, nullptr) == D3D_OK &&
              copy->Release() == 0);
    return 0;
}
