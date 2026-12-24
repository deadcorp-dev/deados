// Included by d3d7.cpp on x86. Use the same binary for Windows and the guest.
static_assert(sizeof(D3DVERTEXBUFFERDESC) == 16 && offsetof(D3DVERTEXBUFFERDESC, dwFVF) == 8);
static_assert(sizeof(D3DDRAWPRIMITIVESTRIDEDDATA) == 96 &&
              offsetof(D3DDRAWPRIMITIVESTRIDEDDATA, textureCoords) == 32);

static ULONG vb_refs(IUnknown *p) {
    p->AddRef();
    return p->Release();
}

static int vertex_buffers(IDirect3D7 *api, IDirect3DDevice7 *dev, IDirectDrawSurface7 *target) {
    using VB = IDirect3DVertexBuffer7;
    constexpr DWORD sys = D3DVBCAPS_SYSTEMMEMORY;
    constexpr DWORD tl = D3DFVF_TLVERTEX;
    constexpr DWORD fvf = D3DFVF_XYZ | D3DFVF_DIFFUSE | D3DFVF_SPECULAR | D3DFVF_TEX1;
    struct In { float x, y, z; DWORD diffuse, specular; float u, v; };
    struct Out { float x, y, z, rhw; DWORD diffuse, specular; float u, v; };
    static_assert(sizeof(In) == 28 && sizeof(Out) == 32);
    D3DDEVICEDESC7 caps;
    TEST(vb_caps, dev->GetCaps(&caps) == S_OK && (caps.dwDevCaps & D3DDEVCAPS_TLVERTEXSYSTEMMEMORY));
    VB *vb = reinterpret_cast<VB *>(1);
    D3DVERTEXBUFFERDESC d = {sizeof(d), sys, tl, 0};
    TEST(vb_empty, api->CreateVertexBuffer(&d, &vb, 0) == E_INVALIDARG && !vb);
    d.dwNumVertices = D3DMAXNUMVERTICES + 1;
    TEST(vb_limit, api->CreateVertexBuffer(&d, &vb, 0) == D3DERR_TOOMANYVERTICES && !vb);
    d.dwNumVertices = 6;
    d.dwCaps |= D3DVBCAPS_OPTIMIZED;
    TEST(vb_bad_caps, api->CreateVertexBuffer(&d, &vb, 0) == E_INVALIDARG && !vb);
    d.dwCaps = sys;
    ULONG refs = vb_refs(api);
    TEST(vb_create, api->CreateVertexBuffer(&d, &vb, D3DDP_WAIT) == S_OK && vb);
    TEST(vb_owner, vb_refs(api) == refs + 1 && vb_refs(vb) == 1);
    IUnknown *q = nullptr;
    TEST(vb_unknown, vb->QueryInterface(IID_IUnknown, (void **)&q) == S_OK && q == vb && q->Release() == 1);
    TEST(vb_identity, vb->QueryInterface(IID_IDirect3DVertexBuffer7, (void **)&q) == S_OK &&
                      q == vb && q->Release() == 1);
    TEST(vb_old, vb->QueryInterface(IID_IDirect3DVertexBuffer, (void **)&q) == E_NOINTERFACE && !q);
    D3DVERTEXBUFFERDESC got = {};
    TEST(vb_desc, vb->GetVertexBufferDesc(&got) == S_OK && !got.dwSize && got.dwCaps == sys &&
                  got.dwFVF == tl && got.dwNumVertices == 6);
    got.dwSize = sizeof(got);
    void *base = nullptr, *again = nullptr;
    DWORD size = 0;
    TEST(vb_lock, vb->Lock(DDLOCK_WAIT | DDLOCK_WRITEONLY, &base, &size) == S_OK &&
                  base && size == 6 * sizeof(Out));
    auto out = static_cast<Out *>(base);
    for (UINT i = 0; i < 6; ++i) out[i] = {7,8,9,10,0x11223344,0x55667788,11,12};
    TEST(vb_nested, vb->Lock(DDLOCK_WAIT, &again, nullptr) == S_OK && again == base);
    TEST(vb_busy, vb->Unlock() == S_OK && vb->Optimize(dev, 0) == D3DERR_VERTEXBUFFERLOCKED);
    TEST(vb_unlock, vb->Unlock() == S_OK && vb->Unlock() == S_OK);
    TEST(vb_opt_flags, vb->Optimize(dev, 1) == E_INVALIDARG);

    VB *src = nullptr;
    d.dwFVF = fvf;
    d.dwCaps = D3DVBCAPS_WRITEONLY;
    TEST(vb_source, api->CreateVertexBuffer(&d, &src, 0) == S_OK && src &&
                    src->GetVertexBufferDesc(&got) == S_OK && got.dwCaps == D3DVBCAPS_WRITEONLY);
    TEST(vb_write, src->Lock(DDLOCK_DISCARDCONTENTS | DDLOCK_WAIT, &base, &size) == S_OK &&
                   base && size == 6 * sizeof(In));
    auto in = static_cast<In *>(base);
    constexpr DWORD red = 0xffdd3311, green = 0xff22bb44;
    in[0] = {.25f,-.125f,.5f,red,0x12345678,.25f,.75f};
    in[1] = {-1,1,0,red,0,0,0};
    in[2] = {1,1,0,red,0,1,0};
    in[3] = {-1,-1,0,red,0,0,1};
    in[4] = {1,-1,0,red,0,1,1};
    in[5] = in[0];
    TEST(vb_written, src->Unlock() == S_OK);
    D3DMATRIX m = {};
    m._11 = m._22 = m._33 = m._44 = 1;
    D3DMATRIX world = m, view = m, proj = m;
    world._41 = .25f;
    view._22 = proj._44 = 2;
    D3DVIEWPORT7 vp = {4,8,32,40,.25f,.75f};
    TEST(vb_transform_state, dev->SetTransform(D3DTRANSFORMSTATE_WORLD, &world) == S_OK &&
           dev->SetTransform(D3DTRANSFORMSTATE_VIEW, &view) == S_OK &&
           dev->SetTransform(D3DTRANSFORMSTATE_PROJECTION, &proj) == S_OK && dev->SetViewport(&vp) == S_OK);
    TEST(vb_transform, vb->ProcessVertices(D3DVOP_TRANSFORM, 2, 1, src, 0, dev, 0) == S_OK);
    TEST(vb_preserve, vb->ProcessVertices(D3DVOP_TRANSFORM, 3, 1, src, 5, dev, D3DPV_DONOTCOPYDATA) == S_OK);
    TEST(vb_read, vb->Lock(DDLOCK_READONLY, &base, &size) == S_OK && size == 6 * sizeof(Out));
    out = static_cast<Out *>(base);
    TEST(vb_position, out[2].x == 24 && out[2].y == 30.5f && out[2].z == .375f && out[2].rhw == .5f);
    TEST(vb_fields, out[2].diffuse == red && out[2].specular == 0x12345678 &&
                    out[2].u == .25f && out[2].v == .75f);
    TEST(vb_only_position, out[3].x == 24 && out[3].diffuse == 0x11223344 &&
                           out[3].specular == 0x55667788 && out[3].u == 11 && out[3].v == 12);
    TEST(vb_guard, out[1].x == 7 && out[4].rhw == 10 && vb->Unlock() == S_OK);
    vp = {0,0,80,64,0,1};
    TEST(vb_restore, dev->SetTransform(D3DTRANSFORMSTATE_WORLD, &m) == S_OK &&
          dev->SetTransform(D3DTRANSFORMSTATE_VIEW, &m) == S_OK &&
          dev->SetTransform(D3DTRANSFORMSTATE_PROJECTION, &m) == S_OK && dev->SetViewport(&vp) == S_OK);

    struct Lit { float x,y,z,nx,ny,nz,u,v; };
    Lit lit[] = {{.25f,0,0,0,0,-1,.25f,.5f},{-.25f,0,0,0,0,1,.75f,1}};
    D3DDRAWPRIMITIVESTRIDEDDATA streams = {};
    streams.position = {&lit[0].x,sizeof(Lit)};
    streams.normal = {&lit[0].nx,sizeof(Lit)};
    streams.textureCoords[0] = {&lit[0].u,sizeof(Lit)};
    D3DMATERIAL7 material = {};
    material.diffuse = {1,1,1,1};
    TEST(vb_light, dev->SetMaterial(&material) == S_OK && dev->LightEnable(1, TRUE) == S_OK);
    TEST(vb_strided_process, vb->ProcessVerticesStrided(D3DVOP_TRANSFORM | D3DVOP_LIGHT, 1, 2,
                                 &streams, D3DFVF_VERTEX, dev, 0) == S_OK);
    TEST(vb_lit_lock, vb->Lock(DDLOCK_READONLY, &base, nullptr) == S_OK && base);
    out = static_cast<Out *>(base);
    // The Windows HAL produced 0x41f00001 for the second X coordinate.
    TEST(vb_lit_position, out[1].x == 50 && (out[2].x == 30 || out[2].x == 30.000002f));
    TEST(vb_lit_diffuse, out[1].diffuse == 0xff00ff00);
    TEST(vb_lit_back, out[2].diffuse == 0xff000000);
    TEST(vb_lit_fields, !out[1].specular && out[2].u == .75f);
    TEST(vb_lit_done, vb->Unlock() == S_OK && dev->LightEnable(1, FALSE) == S_OK);

    TEST(vb_opt_source, src->Optimize(dev, 0) == S_OK);
    TEST(vb_copy, vb->ProcessVertices(D3DVOP_TRANSFORM, 2, 4, src, 1, dev, 0) == S_OK &&
                  src->Release() == 0);
    TEST(vb_draw, dev->BeginScene() == S_OK &&
          dev->DrawPrimitiveVB(D3DPT_TRIANGLESTRIP, vb, 2, 4, D3DDP_WAIT) == S_OK && dev->EndScene() == S_OK);
    TEST(vb_red, pixels(target, false, red));
    TEST(vb_modify, vb->Lock(DDLOCK_NOOVERWRITE | DDLOCK_WRITEONLY, &base, nullptr) == S_OK);
    out = static_cast<Out *>(base);
    for (UINT i = 2; i < 6; ++i) out[i].diffuse = green;
    TEST(vb_opt, vb->Unlock() == S_OK && vb->Optimize(dev, 0) == S_OK);
    TEST(vb_frozen, vb->GetVertexBufferDesc(&got) == S_OK && got.dwSize == sizeof(got) &&
                    got.dwCaps == (sys | D3DVBCAPS_OPTIMIZED) && got.dwFVF == tl && got.dwNumVertices == 6);
    base = reinterpret_cast<void *>(1);
    size = 99;
    TEST(vb_cannot_lock, vb->Lock(DDLOCK_READONLY, &base, &size) == D3DERR_VERTEXBUFFEROPTIMIZED &&
               base == reinterpret_cast<void *>(1) && size == 99);
    TEST(vb_reopt, vb->Optimize(dev, 0) == D3DERR_VERTEXBUFFEROPTIMIZED);
    TEST(vb_frozen_process, vb->ProcessVerticesStrided(D3DVOP_TRANSFORM, 0, 1, &streams,
                                D3DFVF_VERTEX, dev, 0) == D3DERR_VERTEXBUFFEROPTIMIZED);
    WORD indices[] = {0,1,2,2,1,3};
    TEST(vb_indexed, dev->BeginScene() == S_OK &&
         dev->DrawIndexedPrimitiveVB(D3DPT_TRIANGLELIST, vb, 2, 4, indices, 6, 0) == S_OK &&
         dev->EndScene() == S_OK);
    TEST(vb_retained, vb->Release() == 1 && vb_refs(api) == refs + 1);
    TEST(vb_green, pixels(target, false, green));

    struct Position { float x, y, z, rhw; DWORD padding; };
    Position corners[] = {{-1,1,0,1,0},{1,1,0,1,0},{-1,-1,0,1,0},{1,-1,0,1,0}};
    DWORD colors[] = {red,red,red,red};
    streams = {};
    streams.position = {corners,sizeof(Position)};
    streams.diffuse = {colors,sizeof(DWORD)};
    constexpr DWORD solid = D3DFVF_XYZ | D3DFVF_DIFFUSE;
    TEST(vb_strided_tl, dev->DrawPrimitiveStrided(D3DPT_TRIANGLESTRIP, D3DFVF_XYZRHW | D3DFVF_DIFFUSE,
                          &streams, 4, 0) == D3DERR_INVALIDVERTEXTYPE && vb_refs(api) == refs + 1);
    TEST(vb_strided, dev->BeginScene() == S_OK &&
        dev->DrawPrimitiveStrided(D3DPT_TRIANGLESTRIP, solid, &streams, 4, 0) == S_OK && dev->EndScene() == S_OK);
    TEST(vb_unbound, vb_refs(api) == refs);
    TEST(vb_separate_red, pixels(target, false, red));
    for (auto &c : colors) c = green;
    TEST(vb_strided_indexed, dev->BeginScene() == S_OK &&
        dev->DrawIndexedPrimitiveStrided(D3DPT_TRIANGLELIST, solid, &streams, 4, indices, 6, 0) == S_OK &&
        dev->EndScene() == S_OK);
    TEST(vb_separate_green, pixels(target, false, green));
    return 0;
}
