// The same four corners and light positions run through the SDK interfaces
// for Direct3D 7, 8, 9 and 9Ex. The caller supplies its surface readback.
#if DIRECT3D_VERSION == 0x0700
using SpotDevice = IDirect3DDevice7;
using SpotLight = D3DLIGHT7;
using SpotMaterial = D3DMATERIAL7;
static_assert(offsetof(SpotLight, dvTheta) == 96 && offsetof(SpotLight, dvPhi) == 100);
#else
#if DIRECT3D_VERSION == 0x0800
using SpotDevice = IDirect3DDevice8;
using SpotLight = D3DLIGHT8;
using SpotMaterial = D3DMATERIAL8;
#else
using SpotDevice = IDirect3DDevice9;
using SpotLight = D3DLIGHT9;
using SpotMaterial = D3DMATERIAL9;
#endif
static_assert(offsetof(SpotLight, Theta) == 96 && offsetof(SpotLight, Phi) == 100);
#endif
static_assert(sizeof(SpotLight) == 104 && alignof(SpotLight) == 4);

// MaxActiveLights limits simultaneous lighting. Applications can define
// more sources and switch the active subset without renumbering them.
template<typename Submit, typename Read>
static bool light_indices(SpotDevice *dev, Submit submit, Read read) {
    SpotLight copy;
    BOOL on = FALSE;
    if (!d3d9_report("light_default", dev->LightEnable(99, FALSE) == S_OK &&
                     dev->GetLightEnable(99, &on) == S_OK && !on &&
                     dev->GetLight(99, &copy) == S_OK)) return false;
#if DIRECT3D_VERSION == 0x0700
    bool initial = copy.dltType == D3DLIGHT_DIRECTIONAL && copy.dcvDiffuse.r == 1 &&
                   copy.dvDirection.z == 1;
#else
    bool initial = copy.Type == D3DLIGHT_DIRECTIONAL && copy.Diffuse.r == 1 &&
                   copy.Direction.z == 1;
#endif
    if (!d3d9_report("light_direction", initial)) return false;
    constexpr DWORD ids[] = {71, 0, 98, 22, 7, 33, 54, 9, 100};
    bool assigned = true;
    for (UINT i = 0; i < 9; ++i) {
#if DIRECT3D_VERSION == 0x0700
        copy.dcvDiffuse.r = (i == 8 ? 64.f : 16.f) / 255;
#else
        copy.Diffuse.r = (i == 8 ? 64.f : 16.f) / 255;
#endif
        assigned &= dev->SetLight(ids[i], &copy) == S_OK &&
                    dev->GetLightEnable(ids[i], &on) == S_OK && !on;
    }
    if (!d3d9_report("light_assign", assigned)) return false;
    for (UINT i = 0; i < 8; ++i) {
        if (dev->LightEnable(ids[i], TRUE) != S_OK) return false;
    }
    if (!d3d9_report("light_eight", dev->LightEnable(ids[3], TRUE) == S_OK &&
                    submit() && read(0xff800033))) return false;
    if (!d3d9_report("light_switch", dev->LightEnable(ids[3], FALSE) == S_OK &&
                    dev->LightEnable(ids[8], TRUE) == S_OK && submit() && read(0xffb00033))) return false;
    bool off = true;
    for (DWORD id : ids) {
        off &= dev->LightEnable(id, FALSE) == S_OK && dev->GetLightEnable(id, &on) == S_OK && !on;
    }
    if (!d3d9_report("light_off", off)) return false;

    // Scale world Z by two. The inverse transpose halves the normal,
    // and normalization must restore its original length.
#if DIRECT3D_VERSION == 0x0700
    constexpr auto world = D3DTRANSFORMSTATE_WORLD;
    constexpr auto normalize = D3DRENDERSTATE_NORMALIZENORMALS;
#else
    constexpr auto world = D3DTS_WORLD;
    constexpr auto normalize = D3DRS_NORMALIZENORMALS;
#endif
    D3DMATRIX scale = {};
    scale._11 = scale._22 = scale._44 = 1;
    scale._33 = 2;
    if (!d3d9_report("light_scale", dev->SetTransform(world, &scale) == S_OK &&
                     dev->SetRenderState(normalize, FALSE) == S_OK &&
                     dev->LightEnable(ids[8], TRUE) == S_OK && submit() && read(0xff200033))) return false;
    if (!d3d9_report("light_normalize", dev->SetRenderState(normalize, TRUE) == S_OK &&
                     submit() && read(0xff400033))) return false;
    // Keep both formats in one submission and inspect the last strip.
    if (!d3d9_report("light_plain", submit() && dev->LightEnable(ids[8], FALSE) == S_OK &&
                     submit() && read(0xff000033))) return false;
    if (!d3d9_report("light_resume", submit() && dev->LightEnable(ids[8], TRUE) == S_OK &&
                     submit() && read(0xff400033))) return false;
    scale._33 = 1;
    return d3d9_report("light_restore", dev->SetTransform(world, &scale) == S_OK &&
                       dev->SetRenderState(normalize, FALSE) == S_OK && dev->LightEnable(ids[8], FALSE) == S_OK);
}

template<typename Read>
static bool spotlights(SpotDevice *dev, Read read) {
    constexpr DWORD fvf = D3DFVF_XYZ | D3DFVF_NORMAL;
    static float strip[][6] = {
        {-1, -1, .5f, 0, 0, -1}, {-1, 1, .5f, 0, 0, -1},
        {1, -1, .5f, 0, 0, -1}, {1, 1, .5f, 0, 0, -1},
    };
    static SpotMaterial m;
    static SpotLight light;
    SpotLight copy;
#if DIRECT3D_VERSION == 0x0700
    m.diffuse.r = m.diffuse.a = m.ambient.g = 1;
    m.emissive.b = .2f;
    light.dltType = D3DLIGHT_SPOT;
    light.dcvDiffuse.r = 240.f / 255;
    light.dcvAmbient.g = 192.f / 255;
    light.dvDirection.z = 2;
    light.dvAttenuation0 = 1;
    auto &inner = light.dvTheta, &outer = light.dvPhi, &power = light.dvFalloff;
    auto &range = light.dvRange, &linear = light.dvAttenuation1;
    D3DDEVICEDESC7 caps;
    bool capable = dev->GetCaps(&caps) == S_OK &&
                   (caps.dwVertexProcessingCaps & D3DVTXPCAPS_POSITIONALLIGHTS);
    bool state = dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK &&
                 dev->SetRenderState(D3DRENDERSTATE_LIGHTING, TRUE) == S_OK;
#else
    m.Diffuse.r = m.Diffuse.a = m.Ambient.g = 1;
    m.Emissive.b = .2f;
    light.Type = D3DLIGHT_SPOT;
    light.Diffuse.r = 240.f / 255;
    light.Ambient.g = 192.f / 255;
    light.Direction.z = 2;
    light.Attenuation0 = 1;
    auto &inner = light.Theta, &outer = light.Phi, &power = light.Falloff;
    auto &range = light.Range, &linear = light.Attenuation1;
#if DIRECT3D_VERSION == 0x0800
    D3DCAPS8 caps;
    bool state = dev->SetVertexShader(fvf) == S_OK;
#else
    D3DCAPS9 caps;
    bool state = dev->SetFVF(fvf) == S_OK;
#endif
    bool capable = dev->GetDeviceCaps(&caps) == S_OK &&
                   (caps.VertexProcessingCaps & D3DVTXPCAPS_POSITIONALLIGHTS);
    state = state && dev->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE) == S_OK &&
            dev->SetRenderState(D3DRS_LIGHTING, TRUE) == S_OK;
#endif
    if (!d3d9_report("spot_caps", capable) ||
        !d3d9_report("spot_material", state && dev->SetMaterial(&m) == S_OK)) return false;
    auto submit = [&]() {
        if (dev->SetLight(257, &light) != S_OK || dev->BeginScene() != S_OK) return false;
#if DIRECT3D_VERSION == 0x0700
        HRESULT hr = dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, fvf, strip, 4, 0);
#else
        HRESULT hr = dev->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, strip, sizeof(strip[0]));
#endif
        return dev->EndScene() == S_OK && hr == S_OK;
    };
    auto draw = [&](DWORD rgb) { return submit() && read(rgb); };
    // Distance 1.5, diffuse cosine and spot cosine both 1/3. The light
    // direction need not be unit length. GetLight preserves its magnitude.
    range = 2;
    inner = 2.6f;
    outer = 2.9f;
    power = 1;
    BOOL on = FALSE;
    if (!d3d9_report("spot_enable", dev->SetLight(257, &light) == S_OK &&
                    dev->LightEnable(257, TRUE) == S_OK && dev->GetLightEnable(257, &on) == S_OK && on &&
                    dev->GetLight(257, &copy) == S_OK)) return false;
    auto bytes = reinterpret_cast<const BYTE *>(&light);
    auto saved = reinterpret_cast<const BYTE *>(&copy);
    bool same = true;
    for (UINT i = 0; i < sizeof(light); ++i) same &= bytes[i] == saved[i];
    if (!d3d9_report("spot_get", same)) return false;
    // Some Windows drivers extrapolate the cone ramp above one. Identify
    // this case separately and still require an exact full-frame match.
    if (!d3d9_report("spot_submit", submit())) return false;
    bool full = read(0xff50c033);
    if (!d3d9_report(full ? "spot_inner" : "spot_inner_extended",
                     full || read(0xff74ff33))) return false;
    // cos(inner/2) = 1/2 and cos(outer/2) = 1/6, giving a factor of 1/2.
    inner = 2.0943951f;
    outer = 2.8066965f;
    if (!d3d9_report("spot_linear", draw(0xff286033))) return false;
    power = 2;
    if (!d3d9_report("spot_squared", draw(0xff143033))) return false;
    power = .5f;
    if (!d3d9_report("spot_fraction", draw(0xff398833))) return false;
    power = 0;
    if (!d3d9_report("spot_flat", draw(0xff50c033))) return false;
    outer = 2.3f;
    if (!d3d9_report("spot_outside", draw(0xff000033))) return false;
    outer = 2.8066965f;
    power = 1;
    linear = 2.f / 3;
    if (!d3d9_report("spot_distance", draw(0xff143033))) return false;
    range = 1;
    if (!d3d9_report("spot_range", draw(0xff000033))) return false;
    range = 2;
#if DIRECT3D_VERSION == 0x0700
    light.dvDirection.z = -2;
#else
    light.Direction.z = -2;
#endif
    if (!d3d9_report("spot_reverse", draw(0xff000033))) return false;
#if DIRECT3D_VERSION == 0x0700
    light.dltType = D3DLIGHT_POINT;
#else
    light.Type = D3DLIGHT_POINT;
#endif
    if (!d3d9_report("spot_point", draw(0xff286033))) return false;
    return d3d9_report("spot_disabled", dev->LightEnable(257, FALSE) == S_OK &&
                       dev->GetLightEnable(257, &on) == S_OK && !on && draw(0xff000033)) &&
           light_indices(dev, submit, read);
}

#if DIRECT3D_VERSION >= 0x0900
static bool spotlights9(IDirect3DDevice9 *dev, UINT height) {
    IDirect3DSurface9 *back = nullptr, *copy = nullptr;
    if (dev->GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &back) != S_OK) return false;
    bool ok = dev->CreateOffscreenPlainSurface(64, height, D3DFMT_X8R8G8B8,
                                               D3DPOOL_SYSTEMMEM, &copy, nullptr) == S_OK;
    if (ok) {
        ok = spotlights(dev, [&](DWORD rgb) {
            D3DLOCKED_RECT lock;
            if (dev->GetRenderTargetData(back, copy) != S_OK ||
                copy->LockRect(&lock, nullptr, D3DLOCK_READONLY) != S_OK) return false;
            bool match = true;
            for (UINT y = 0; y < height; ++y) {
                auto p = reinterpret_cast<const DWORD *>(static_cast<BYTE *>(lock.pBits) + y * lock.Pitch);
                for (UINT x = 0; x < 64; ++x) match &= !((p[x] ^ rgb) & 0xffffff);
            }
            return copy->UnlockRect() == S_OK && match;
        });
        ok &= copy->Release() == 0;
    }
    back->Release();
    return ok;
}
#endif
