// Indexed instancing with a signed base vertex, independent offsets
// and two dividers. The caller has bound the tinted pixel shader.
static int instance_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *source, IDirect3DSurface9 *read) {
    constexpr UINT geometry=D3DSTREAMSOURCE_INDEXEDDATA;
    constexpr UINT instance=D3DSTREAMSOURCE_INSTANCEDATA;
    UINT freq=0;
    TEST(169, d->SetStreamSourceFreq(0,instance|1)==D3DERR_INVALIDCALL &&
              d->SetStreamSourceFreq(3,0)==D3DERR_INVALIDCALL &&
              d->SetStreamSourceFreq(3,geometry|instance|1)==D3DERR_INVALIDCALL &&
              d->GetStreamSourceFreq(3,&freq)==D3D_OK && freq==1);
    TEST(170, d->SetStreamSourceFreq(0,geometry|4)==D3D_OK &&
              d->SetStreamSourceFreq(3,instance|1)==D3D_OK &&
              d->SetStreamSourceFreq(15,instance|2)==D3D_OK);
    IDirect3DVertexShader9 *shader=nullptr;
    TEST(171, d->CreateVertexShader(instanced_code,&shader)==D3D_OK && shader &&
              d->SetVertexShader(shader)==D3D_OK);
    shader->Release();
    const D3DVERTEXELEMENT9 elements[]={
        {0,0,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_POSITION,0},
        {3,0,D3DDECLTYPE_FLOAT2,0,D3DDECLUSAGE_TEXCOORD,1},
        {15,0,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0}, D3DDECL_END()
    };
    IDirect3DVertexDeclaration9 *decl=nullptr;
    TEST(172, d->CreateVertexDeclaration(elements,&decl)==D3D_OK && decl &&
              d->SetVertexDeclaration(decl)==D3D_OK);
    decl->Release();
    auto bind=[&](UINT stream,const void *data,UINT bytes,UINT offset,UINT stride) {
        IDirect3DVertexBuffer9 *vb=nullptr;
        void *ptr=nullptr;
        if (d->CreateVertexBuffer(bytes,0,0,D3DPOOL_MANAGED,&vb,nullptr)!=D3D_OK || !vb) return false;
        bool ok=vb->Lock(0,0,&ptr,0)==D3D_OK && ptr;
        if (ok) {
            for (UINT i=0;i<bytes;i++) static_cast<BYTE *>(ptr)[i]=static_cast<const BYTE *>(data)[i];
            ok=vb->Unlock()==D3D_OK && d->SetStreamSource(stream,vb,offset,stride)==D3D_OK;
        }
        vb->Release();
        return ok;
    };
    const float quad[][3]={{0,0,0},{0,0,.5f},{.375f,0,.5f},{0,-.5f,.5f},{.375f,-.5f,.5f}};
    const float delta[][2]={{0,0},{-61.f/64,49.f/64},{-29.f/64,49.f/64},{3.f/64,49.f/64},{35.f/64,49.f/64}};
    const DWORD colors[]={0,0xffffffff,0xffff0000};
    TEST(173, bind(0,quad,sizeof(quad),0,12) && bind(3,delta,sizeof(delta),8,8) &&
              bind(15,colors,sizeof(colors),4,4));
    TEST(174, d->GetStreamSourceFreq(0,&freq)==D3D_OK && freq==(geometry|4) &&
              d->GetStreamSourceFreq(3,&freq)==D3D_OK && freq==(instance|1) &&
              d->GetStreamSourceFreq(15,&freq)==D3D_OK && freq==(instance|2));
    IDirect3DIndexBuffer9 *ib=nullptr;
    void *ptr=nullptr;
    const WORD order[]={0,3,4,5,5,4,6};
    TEST(175, d->CreateIndexBuffer(sizeof(order),0,D3DFMT_INDEX16,D3DPOOL_MANAGED,&ib,nullptr)==D3D_OK &&
              ib && ib->Lock(0,0,&ptr,0)==D3D_OK && ptr);
    for (int i=0;i<7;i++) static_cast<WORD *>(ptr)[i]=order[i];
    TEST(176, ib->Unlock()==D3D_OK && d->SetIndices(ib)==D3D_OK);
    ib->Release();
    auto draw=[&](UINT count) {
        D3DLOCKED_RECT lock={};
        if (d->SetStreamSourceFreq(0,geometry|count)!=D3D_OK ||
            d->Clear(0,nullptr,1,0,1,0)!=D3D_OK || d->BeginScene()!=D3D_OK ||
            d->DrawIndexedPrimitive(D3DPT_TRIANGLELIST,-2,3,4,1,2)!=D3D_OK ||
            d->EndScene()!=D3D_OK || d->GetRenderTargetData(source,read)!=D3D_OK ||
            read->LockRect(&lock,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool exact=true;
        for (int y=0;y<64;y++) for (UINT x=0;x<64;x++) {
            bool inside=x/16<count && x%16>=2 && x%16<14 && y>=8 && y<24;
            DWORD expected=inside ? (x<32 ? 0xac0512 : 0xac0000) : 0;
            exact &= (row(lock,y)[x]&0xffffff)==expected;
        }
        return read->UnlockRect()==D3D_OK && exact;
    };
    TEST(177, draw(4));
    TEST(178, draw(3));
    TEST(179, d->SetIndices(nullptr)==D3D_OK && d->SetStreamSource(0,nullptr,0,0)==D3D_OK &&
              d->SetStreamSource(3,nullptr,0,0)==D3D_OK && d->SetStreamSource(15,nullptr,0,0)==D3D_OK &&
              d->GetStreamSourceFreq(15,&freq)==D3D_OK && freq==(instance|2));
    TEST(180, d->SetStreamSourceFreq(0,1)==D3D_OK && d->SetStreamSourceFreq(3,1)==D3D_OK &&
              d->SetStreamSourceFreq(15,1)==D3D_OK && d->GetStreamSourceFreq(15,&freq)==D3D_OK && freq==1);
    return 0;
}
