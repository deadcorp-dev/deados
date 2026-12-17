// Draw the same square with signed base vertices, non-zero stream and
// index offsets, and index values that cannot be truncated to 16 bits.
static int index_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *source, IDirect3DSurface9 *read) {
    static_assert(sizeof(D3DINDEXBUFFER_DESC) == 20 && offsetof(D3DINDEXBUFFER_DESC, Size) == 16);
    struct Vertex {float x, y, z, w; DWORD color;};
    constexpr DWORD ink = 0xff6138ca;
    const Vertex vertices[] = {{}, {}, {-.5f,-.5f,.5f,1,ink}, {63.5f,-.5f,.5f,1,ink},
                               {-.5f,63.5f,.5f,1,ink}, {63.5f,63.5f,.5f,1,ink}};
    constexpr DWORD fvf = D3DFVF_XYZRHW | D3DFVF_DIFFUSE;
    IDirect3DVertexBuffer9 *vb = nullptr;
    TEST(87, d->CreateVertexBuffer(sizeof(vertices),D3DUSAGE_WRITEONLY,fvf,D3DPOOL_MANAGED,
                                   &vb,nullptr) == D3D_OK && vb);
    void *ptr = nullptr;
    TEST(88, vb->Lock(0,0,&ptr,0) == D3D_OK && ptr);
    for (UINT i=0;i<6;i++) static_cast<Vertex *>(ptr)[i]=vertices[i];
    TEST(89, vb->Unlock() == D3D_OK && d->SetFVF(fvf) == D3D_OK &&
             d->SetStreamSource(0,vb,sizeof(Vertex),sizeof(Vertex)) == D3D_OK);
    vb->Release();
    TEST(90, d->SetRenderState(D3DRS_ZENABLE,TRUE) == D3D_OK &&
             d->SetRenderState(D3DRS_STENCILENABLE,FALSE) == D3D_OK &&
             d->SetRenderState(D3DRS_ZFUNC,D3DCMP_LESS) == D3D_OK);
    auto pixels = [&]() {
        D3DLOCKED_RECT lock = {};
        if (d->GetRenderTargetData(source,read) != D3D_OK ||
            read->LockRect(&lock,nullptr,D3DLOCK_READONLY) != D3D_OK) return false;
        bool ok = true;
        for (int y=0;y<64;y++) for (int x=0;x<64;x++)
            ok &= (row(lock,y)[x]&0xffffff) == (ink&0xffffff);
        return read->UnlockRect() == D3D_OK && ok;
    };
    IDirect3DIndexBuffer9 *held = nullptr;
    TEST(91, d->GetIndices(&held) == D3D_OK && !held);
    const WORD order[] = {0,1,2,2,1,3};
    auto indexed = [&](D3DFORMAT format, UINT first) {
        const UINT bytes = format == D3DFMT_INDEX16 ? 2 : 4;
        IDirect3DIndexBuffer9 *ib = nullptr;
        if (d->CreateIndexBuffer(bytes*8,0,format,D3DPOOL_MANAGED,&ib,nullptr) != D3D_OK || !ib)
            return false;
        struct { D3DINDEXBUFFER_DESC desc; DWORD guard; } info = {{},0xda7ab00f};
        if (ib->GetDesc(&info.desc) != D3D_OK || info.guard != 0xda7ab00f ||
            info.desc.Format != format || info.desc.Usage || info.desc.Pool != D3DPOOL_MANAGED ||
            info.desc.Size != bytes*8 || info.desc.Type != D3DRTYPE_INDEXBUFFER ||
            ib->GetType() != D3DRTYPE_INDEXBUFFER) return false;
        IDirect3DIndexBuffer9 *same = nullptr;
        if (ib->QueryInterface(IID_PPV_ARGS(&same)) != D3D_OK || same != ib) return false;
        same->Release();
        if (ib->Lock(2*bytes,6*bytes,&ptr,0) != D3D_OK || !ptr) return false;
        for (UINT i=0;i<6;i++) {
            if (bytes == 2) static_cast<WORD *>(ptr)[i] = WORD(first+order[i]);
            else static_cast<DWORD *>(ptr)[i] = first+order[i];
        }
        if (ib->Unlock() != D3D_OK || d->SetIndices(ib) != D3D_OK) return false;
        ib->Release();
        if (d->GetIndices(&held) != D3D_OK || held != ib || d->SetIndices(held) != D3D_OK) return false;
        held->Release();
        return d->Clear(0,nullptr,3,0,1,0) == D3D_OK && d->BeginScene() == D3D_OK &&
               d->DrawIndexedPrimitive(D3DPT_TRIANGLELIST,1-INT(first),first,4,2,2) == D3D_OK &&
               d->EndScene() == D3D_OK && pixels();
    };
    TEST(92, indexed(D3DFMT_INDEX16,3));
    TEST(93, indexed(D3DFMT_INDEX32,65537));
    TEST(94, d->Clear(0,nullptr,3,0,1,0) == D3D_OK && d->BeginScene() == D3D_OK &&
             d->DrawIndexedPrimitiveUP(D3DPT_TRIANGLELIST,0,4,2,order,D3DFMT_INDEX16,
                                        vertices+2,sizeof(Vertex)) == D3D_OK &&
             d->EndScene() == D3D_OK && pixels());
    TEST(95, d->GetIndices(&held) == D3D_OK && !held);
    UINT offset=1,stride=1;
    TEST(96, d->GetStreamSource(0,&vb,&offset,&stride) == D3D_OK && !vb);
    return 0;
}
