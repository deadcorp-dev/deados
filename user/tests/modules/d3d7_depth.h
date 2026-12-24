// Included by d3d7.cpp. Depth surfaces also work on the 64-bit 2D interface.
struct DepthFormats {
    DDPIXELFORMAT d16, d24s8;
    UINT calls;
};

#ifndef _WIN64
static HRESULT CALLBACK depth_format(DDPIXELFORMAT *pf, void *ctx) {
    auto formats = static_cast<DepthFormats *>(ctx);
    ++formats->calls;
    if (pf->dwFlags == DDPF_ZBUFFER && pf->dwZBufferBitDepth == 16 && pf->dwZBitMask == 0xffff)
        formats->d16 = *pf;
    if (pf->dwFlags == (DDPF_ZBUFFER | DDPF_STENCILBUFFER) && pf->dwZBufferBitDepth == 32 &&
        pf->dwStencilBitDepth == 8 && pf->dwZBitMask == 0xffffff00 && pf->dwStencilBitMask == 0xff)
        formats->d24s8 = *pf;
    return D3DENUMRET_OK;
}

static HRESULT CALLBACK first_depth(DDPIXELFORMAT *, void *ctx) {
    ++*static_cast<UINT *>(ctx);
    return D3DENUMRET_CANCEL;
}

static bool depth_box(IDirect3DDevice7 *dev, float z, DWORD color) {
    struct Vertex { float x, y, z, rhw; DWORD diffuse; };
    Vertex v[] = {{-.5f,-.5f,z,1,color}, {79.5f,-.5f,z,1,color},
                  {-.5f,63.5f,z,1,color}, {79.5f,63.5f,z,1,color}};
    return dev->BeginScene() == S_OK &&
           dev->DrawPrimitive(D3DPT_TRIANGLESTRIP, D3DFVF_XYZRHW | D3DFVF_DIFFUSE, v, 4, 0) == S_OK &&
           dev->EndScene() == S_OK;
}

static bool depth_values(IDirectDrawSurface7 *s, DWORD expected) {
    DDSURFACEDESC2 d = {sizeof(d)};
    if (s->Lock(nullptr, &d, DDLOCK_WAIT | DDLOCK_READONLY, nullptr) != S_OK) return false;
    bool d16 = d.ddpfPixelFormat.dwZBufferBitDepth == 16;
    bool ok = d.lpSurface && d.dwWidth == 80 && d.dwHeight == 64 && d.lPitch >= (d16 ? 160 : 320);
    for (UINT y = 0; ok && y < d.dwHeight; ++y) {
        auto row = static_cast<BYTE *>(d.lpSurface) + y * d.lPitch;
        for (UINT x = 0; x < d.dwWidth; ++x) {
            DWORD word = d16 ? reinterpret_cast<WORD *>(row)[x] : reinterpret_cast<DWORD *>(row)[x];
            ok &= word == expected;
        }
    }
    return s->Unlock(nullptr) == S_OK && ok;
}
#endif

struct Attachments { IDirectDrawSurface7 *expected; UINT found; };
static HRESULT CALLBACK attached_depth(IDirectDrawSurface7 *s, DDSURFACEDESC2 *desc, void *ctx) {
    auto list = static_cast<Attachments *>(ctx);
    if (s == list->expected && desc->dwWidth == 80 && desc->dwHeight == 64 &&
        (desc->ddsCaps.dwCaps & DDSCAPS_ZBUFFER)) ++list->found;
    s->Release();
    return DDENUMRET_OK;
}

static int depth_surfaces(IDirectDraw7 *dd, IDirect3D7 *api, IDirectDrawSurface7 *target) {
    DepthFormats formats = {};
#ifdef _WIN64
    formats.d16.dwSize = sizeof(DDPIXELFORMAT);
    formats.d16.dwFlags = DDPF_ZBUFFER;
    formats.d16.dwZBufferBitDepth = 16;
    formats.d16.dwZBitMask = 0xffff;
#else
    UINT calls = 0;
    TEST(z_cancel, api->EnumZBufferFormats(IID_IDirect3DHALDevice, first_depth, &calls) == S_OK && calls == 1);
    TEST(z_enum, api->EnumZBufferFormats(IID_IDirect3DHALDevice, depth_format, &formats) == S_OK &&
                 formats.calls >= 2 && formats.d16.dwSize == 32 && formats.d24s8.dwSize == 32);
#endif
    DDSURFACEDESC2 d = {sizeof(d)};
    d.dwWidth = 80;
    d.dwHeight = 64;
    d.dwFlags = DDSD_WIDTH | DDSD_HEIGHT | DDSD_CAPS;
    d.ddsCaps.dwCaps = DDSCAPS_ZBUFFER;
    IDirectDrawSurface7 *z = nullptr, *second = nullptr, *found = nullptr;
    TEST(z_no_format, dd->CreateSurface(&d, &z, nullptr) == DDERR_INVALIDPARAMS);
    d.dwFlags |= DDSD_PIXELFORMAT;
    d.ddpfPixelFormat = formats.d16;
    TEST(z_create, dd->CreateSurface(&d, &z, nullptr) == S_OK);
    DDSURFACEDESC2 desc = {sizeof(desc)};
    TEST(z_desc, z->GetSurfaceDesc(&desc) == S_OK && desc.dwWidth == 80 && desc.dwHeight == 64 &&
                 desc.lPitch >= 160 && desc.ddpfPixelFormat.dwZBufferBitDepth == 16 &&
                 (desc.ddsCaps.dwCaps & DDSCAPS_VIDEOMEMORY));
    RECT part = {3, 5, 6, 8};
    TEST(z_lock, z->Lock(&part, &desc, DDLOCK_WAIT, nullptr) == S_OK && desc.lpSurface);
    *static_cast<WORD *>(desc.lpSurface) = 0x3210;
    TEST(z_offset, z->Unlock(&part) == S_OK && z->Lock(nullptr, &desc, DDLOCK_WAIT | DDLOCK_READONLY, nullptr) == S_OK &&
                   *reinterpret_cast<WORD *>(static_cast<BYTE *>(desc.lpSurface) + 5 * desc.lPitch + 6) == 0x3210 &&
                   z->Unlock(nullptr) == S_OK);
    DDSCAPS2 req = {DDSCAPS_ZBUFFER};
    TEST(z_missing, target->GetAttachedSurface(&req, &found) == DDERR_NOTFOUND);
    TEST(z_absent, target->DeleteAttachedSurface(0, z) == DDERR_SURFACENOTATTACHED);
    d.dwWidth = 40;
    TEST(z_mismatch, dd->CreateSurface(&d, &second, nullptr) == S_OK &&
                     target->AddAttachedSurface(second) == DDERR_CANNOTATTACHSURFACE && second->Release() == 0);
    d.dwWidth = 80;
    TEST(z_attach, target->AddAttachedSurface(z) == S_OK);
    TEST(z_duplicate, target->AddAttachedSurface(z) == DDERR_SURFACEALREADYATTACHED);
    TEST(z_conflict, dd->CreateSurface(&d, &second, nullptr) == S_OK &&
                     target->AddAttachedSurface(second) == DDERR_CANNOTATTACHSURFACE && second->Release() == 0);
    TEST(z_retained, z->Release() == 1 && target->GetAttachedSurface(&req, &found) == S_OK && found == z);
    Attachments list = {found, 0};
    TEST(z_list, target->EnumAttachedSurfaces(&list, attached_depth) == S_OK && list.found == 1);
#ifndef _WIN64
    IDirect3DDevice7 *dev = nullptr;
    TEST(z_seed, pixels(target, true, 0xffaa3366));
    TEST(z_device, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev) == S_OK);
    DWORD value;
    TEST(z_default, dev->GetRenderState(D3DRENDERSTATE_ZENABLE, &value) == S_OK && value == D3DZB_TRUE);
    TEST(z_no_stencil, dev->Clear(0, nullptr, D3DCLEAR_STENCIL, 0, 1, 0) == D3DERR_STENCILBUFFER_NOTPRESENT);
    TEST(z_clear, dev->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, .75f, 0) == S_OK);
    TEST(z_color, pixels(target, false, 0xffaa3366));
    TEST(z_initial, depth_values(z, 0xbfff));
    TEST(z_state, dev->SetRenderState(D3DRENDERSTATE_LIGHTING, FALSE) == S_OK &&
                  dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK &&
                  dev->SetRenderState(D3DRENDERSTATE_ZFUNC, D3DCMP_LESS) == S_OK);
    TEST(z_near, depth_box(dev, .25f, 0xff336699));
    TEST(z_changed, depth_values(z, 0x4000));
    TEST(z_far, depth_box(dev, .5f, 0xffcc0000) && pixels(target, false, 0xff336699));
    TEST(z_readonly, dev->SetRenderState(D3DRENDERSTATE_ZWRITEENABLE, FALSE) == S_OK &&
                     depth_box(dev, 0, 0xff102f58) && depth_values(z, 0x4000) && pixels(target, false, 0xff102f58));
    // Make only a subrectangle pass the next full-screen depth test.
    RECT patch = {8, 8, 40, 32};
    TEST(z_edit, z->Lock(&patch, &desc, DDLOCK_WAIT, nullptr) == S_OK && desc.lpSurface);
    for (int y = 0; y < 24; ++y) {
        auto row = reinterpret_cast<WORD *>(static_cast<BYTE *>(desc.lpSurface) + y * desc.lPitch);
        for (int x = 0; x < 32; ++x) row[x] = 0xffff;
    }
    TEST(z_upload, z->Unlock(&patch) == S_OK && depth_box(dev, .5f, 0xffe83416) && pixels(target, false));
    TEST(z_unlink, target->DeleteAttachedSurface(0, z) == S_OK);
    TEST(z_captured, dev->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, 1, 0) == S_OK && depth_values(z, 0xffff));
    TEST(z_release, dev->Release() == 0 && depth_values(z, 0xffff));
#else
    TEST(z_unlink, target->DeleteAttachedSurface(0, z) == S_OK);
#endif
    TEST(z_free, found->Release() == 0);
#ifndef _WIN64
    d.ddsCaps.dwCaps |= DDSCAPS_SYSTEMMEMORY;
    TEST(z_system, dd->CreateSurface(&d, &z, nullptr) == S_OK && target->AddAttachedSurface(z) == S_OK);
    TEST(z_pool, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev) == D3DERR_ZBUFF_NEEDS_VIDEOMEMORY);
    TEST(z_rollback, target->DeleteAttachedSurface(0, z) == S_OK && z->Release() == 0);
    d.ddsCaps.dwCaps = DDSCAPS_ZBUFFER;
    d.ddpfPixelFormat = formats.d24s8;
    TEST(ds_create, dd->CreateSurface(&d, &z, nullptr) == S_OK && target->AddAttachedSurface(z) == S_OK);
    TEST(ds_device, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev) == S_OK);
    D3DDEVICEDESC7 caps;
    TEST(ds_caps, dev->GetCaps(&caps) == S_OK && (caps.dwDeviceZBufferBitDepth & DDBD_16) &&
                  (caps.dwStencilCaps & D3DSTENCILCAPS_REPLACE));
    TEST(ds_clear, dev->Clear(0, nullptr, D3DCLEAR_TARGET | D3DCLEAR_ZBUFFER | D3DCLEAR_STENCIL,
                              0xff663311, .75f, 0x32) == S_OK && depth_values(z, 0x32bfffff));
    TEST(ds_state, dev->SetRenderState(D3DRENDERSTATE_LIGHTING, FALSE) == S_OK &&
                   dev->SetRenderState(D3DRENDERSTATE_CULLMODE, D3DCULL_NONE) == S_OK &&
                   dev->SetRenderState(D3DRENDERSTATE_STENCILENABLE, TRUE) == S_OK &&
                   dev->SetRenderState(D3DRENDERSTATE_STENCILFUNC, D3DCMP_EQUAL) == S_OK &&
                   dev->SetRenderState(D3DRENDERSTATE_STENCILREF, 0x31) == S_OK &&
                   dev->SetRenderState(D3DRENDERSTATE_STENCILPASS, D3DSTENCILOP_INCRSAT) == S_OK);
    TEST(ds_reject, depth_box(dev, .25f, 0xffff0000) && pixels(target, false, 0xff663311));
    TEST(ds_accept, dev->SetRenderState(D3DRENDERSTATE_STENCILREF, 0x32) == S_OK &&
                    depth_box(dev, .25f, 0xff114422) && pixels(target, false, 0xff114422));
    TEST(ds_packed, depth_values(z, 0x33400000));
    TEST(ds_resume, dev->SetRenderState(D3DRENDERSTATE_STENCILENABLE, FALSE) == S_OK &&
                    depth_box(dev, .5f, 0xff002244) && pixels(target, false, 0xff114422));
    TEST(ds_depth_clear, dev->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, .75f, 0) == S_OK &&
                         depth_values(z, 0x33bfffff));
    TEST(ds_draw, depth_box(dev, .25f, 0xff994411) && pixels(target, false, 0xff994411));
    TEST(ds_preserved, dev->Release() == 0 && depth_values(z, 0x33400000));
    TEST(ds_reopen, api->CreateDevice(IID_IDirect3DHALDevice, target, &dev) == S_OK &&
                    depth_values(z, 0x33400000));
    TEST(ds_free, target->DeleteAttachedSurface(0, z) == S_OK && z->Release() == 0);
    TEST(ds_last, dev->GetRenderState(D3DRENDERSTATE_ZENABLE, &value) == S_OK &&
                  value == D3DZB_TRUE && dev->Release() == 0);
#endif
    return 0;
}
