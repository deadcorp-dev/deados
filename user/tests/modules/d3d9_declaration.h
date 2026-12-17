// Exercise implicit FVF layouts and explicit, padded vertex elements.
static int declaration_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *source, IDirect3DSurface9 *read) {
    static_assert(sizeof(D3DVERTEXELEMENT9)==8 && offsetof(D3DVERTEXELEMENT9, UsageIndex)==7);
    auto matches = [](IDirect3DVertexDeclaration9 *decl, const D3DVERTEXELEMENT9 *expected, UINT n) {
        UINT count = 0;
        if (decl->GetDeclaration(nullptr,&count) != D3D_OK || count != n) return false;
        D3DVERTEXELEMENT9 elements[65];
        elements[n].Stream=0x5a5a;
        if (decl->GetDeclaration(elements,&count) != D3D_OK || count != n ||
            elements[n].Stream != 0x5a5a) return false;
        for (UINT i=0;i<n;i++) {
            const auto &a=elements[i], &b=expected[i];
            if (a.Stream!=b.Stream || a.Offset!=b.Offset || a.Type!=b.Type ||
                a.Method!=b.Method || a.Usage!=b.Usage || a.UsageIndex!=b.UsageIndex) return false;
        }
        return true;
    };
    constexpr DWORD fvf = D3DFVF_XYZRHW | D3DFVF_DIFFUSE;
    DWORD active=0;
    IDirect3DVertexDeclaration9 *implicit=nullptr, *decl=nullptr, *held=nullptr;
    const D3DVERTEXELEMENT9 packed[] = {
        {0,0,D3DDECLTYPE_FLOAT4,0,D3DDECLUSAGE_POSITIONT,0},
        {0,16,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0}, D3DDECL_END()
    };
    TEST(97, d->GetVertexDeclaration(&implicit)==D3D_OK && implicit && matches(implicit,packed,3));
    TEST(98, d->GetFVF(&active)==D3D_OK && active==fvf);
    const D3DVERTEXELEMENT9 padded[] = {
        {0,4,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_POSITION,0},
        {0,20,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0}, D3DDECL_END()
    };
    TEST(99, d->CreateVertexDeclaration(padded,&decl)==D3D_OK && decl && matches(decl,padded,3));
    TEST(100, decl->QueryInterface(IID_PPV_ARGS(&held))==D3D_OK && held==decl);
    held->Release();
    IDirect3DDevice9 *owner=nullptr;
    TEST(101, decl->GetDevice(&owner)==D3D_OK && owner==d);
    owner->Release();
    TEST(102, d->SetVertexDeclaration(decl)==D3D_OK && d->GetFVF(&active)==D3D_OK && !active);
    decl->Release();
    TEST(103, d->GetVertexDeclaration(&held)==D3D_OK && held==decl && matches(held,padded,3) &&
              d->SetVertexDeclaration(held)==D3D_OK);
    held->Release();
    struct Padded { DWORD a; float x,y,z; DWORD b,color; };
    constexpr DWORD color=0xff34c97a;
    const Padded quad[]={{1,-1,1,.5f,0,color},{1,1,1,.5f,0,color},
                         {1,-1,-1,.5f,0,color},{1,1,-1,.5f,0,color}};
    TEST(104, d->SetRenderState(D3DRS_ZENABLE,FALSE)==D3D_OK &&
              d->Clear(0,nullptr,1,0,1,0)==D3D_OK && d->BeginScene()==D3D_OK &&
              d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,quad,sizeof(Padded))==D3D_OK &&
              d->EndScene()==D3D_OK);
    D3DLOCKED_RECT lock={};
    TEST(105, d->GetRenderTargetData(source,read)==D3D_OK &&
              read->LockRect(&lock,nullptr,D3DLOCK_READONLY)==D3D_OK);
    bool exact=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++)
        exact &= (row(lock,y)[x]&0xffffff)==(color&0xffffff);
    TEST(106, read->UnlockRect()==D3D_OK && exact);
    TEST(107, d->SetVertexDeclaration(nullptr)==D3D_OK &&
              d->GetVertexDeclaration(&held)==D3D_OK && !held);
    TEST(108, d->SetVertexDeclaration(implicit)==D3D_OK && d->GetFVF(&active)==D3D_OK && active==fvf);
    implicit->Release();
    TEST(109, d->CreateVertexDeclaration(packed,&decl)==D3D_OK && decl &&
              d->SetVertexDeclaration(decl)==D3D_OK);
    decl->Release();
    TEST(110, d->GetFVF(&active)==D3D_OK && active==fvf);
    const D3DVERTEXELEMENT9 rich[] = {
        {0,0,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_POSITION,0},
        {0,12,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_NORMAL,0},
        {0,24,D3DDECLTYPE_FLOAT1,0,D3DDECLUSAGE_PSIZE,0},
        {0,28,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0},
        {0,32,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,1},
        {0,36,D3DDECLTYPE_FLOAT1,0,D3DDECLUSAGE_TEXCOORD,0},
        {0,40,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_TEXCOORD,1},
        {0,52,D3DDECLTYPE_FLOAT4,0,D3DDECLUSAGE_TEXCOORD,2}, D3DDECL_END()
    };
    TEST(111, d->SetFVF(D3DFVF_XYZ|D3DFVF_NORMAL|D3DFVF_PSIZE|D3DFVF_DIFFUSE|D3DFVF_SPECULAR|
                        D3DFVF_TEX3|D3DFVF_TEXCOORDSIZE1(0)|D3DFVF_TEXCOORDSIZE3(1)|
                        D3DFVF_TEXCOORDSIZE4(2))==D3D_OK);
    TEST(112, d->GetVertexDeclaration(&held)==D3D_OK && held && matches(held,rich,9));
    held->Release();
    TEST(113, d->SetFVF(fvf)==D3D_OK && d->GetFVF(&active)==D3D_OK && active==fvf);
    TEST(114, d->GetVertexDeclaration(&held)==D3D_OK && held && matches(held,packed,3));
    held->Release();
    TEST(116, d->SetFVF(0)==D3D_OK && d->GetFVF(&active)==D3D_OK && active==0);
    const D3DVERTEXELEMENT9 empty[] = {D3DDECL_END()};
    TEST(119, d->GetVertexDeclaration(&held)==D3D_OK && held && matches(held,empty,1));
    held->Release();
    const D3DVERTEXELEMENT9 duplicate[] = {
        {0,0,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_POSITION,0},
        {0,12,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0},
        {0,16,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0}, D3DDECL_END()
    };
    decl=nullptr;
    HRESULT status=d->CreateVertexDeclaration(duplicate,&decl);
    TEST(117, status==E_FAIL && !decl);

    TEST(118, d->SetFVF(fvf)==D3D_OK && d->GetFVF(&active)==D3D_OK && active==fvf);
    return 0;
}
