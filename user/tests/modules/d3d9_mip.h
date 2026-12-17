// Mip surfaces share their container but lock and address separate images.
template<typename Vertex>
static int mip_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *back, IDirect3DSurface9 *capture,
                      const Vertex (&quad)[4]) {
    const auto fmt=D3DFMT_A8R8G8B8;
    IDirect3DTexture9 *tex=nullptr;
    TEST(300,d->CreateTexture(13,5,0,0,fmt,D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK && tex);
    TEST(301,tex->GetLevelCount()==4);
    D3DSURFACE_DESC desc;
    for (UINT i=0;i<4;i++) {
        TEST(302,tex->GetLevelDesc(i,&desc)==D3D_OK && desc.Width==(13u>>i) &&
            desc.Height==(i>2?1u:5u>>i) && desc.Format==fmt && desc.Pool==D3DPOOL_MANAGED);
    }
    TEST(303,tex->GetLevelDesc(4,&desc)==D3DERR_INVALIDCALL);
    IDirect3DSurface9 *level=nullptr, *again=nullptr;
    TEST(304,tex->GetSurfaceLevel(4,&level)==D3DERR_INVALIDCALL);
    TEST(305,tex->GetSurfaceLevel(1,&level)==D3D_OK && level);
    TEST(306,tex->GetSurfaceLevel(1,&again)==D3D_OK && again==level);
    again->Release();
    TEST(307,level->GetDesc(&desc)==D3D_OK && desc.Width==6 && desc.Height==2);
    D3DLOCKED_RECT a,b;
    TEST(308,tex->LockRect(4,&a,nullptr,0)==D3DERR_INVALIDCALL);
    TEST(309,tex->LockRect(0,&a,nullptr,0)==D3D_OK && a.Pitch>=52);
    TEST(310,level->LockRect(&b,nullptr,0)==D3D_OK && b.Pitch>=24);
    row(a,1)[2]=0xffabcdef;
    row(b,1)[2]=0xff654321;
    TEST(311,level->UnlockRect()==D3D_OK && tex->UnlockRect(0)==D3D_OK);
    RECT piece={2,1,3,2};
    TEST(312,tex->LockRect(1,&b,&piece,D3DLOCK_READONLY)==D3D_OK && row(b,0)[0]==0xff654321);
    TEST(313,tex->UnlockRect(1)==D3D_OK);
    TEST(314,tex->LockRect(0,&a,&piece,D3DLOCK_READONLY)==D3D_OK && row(a,0)[0]==0xffabcdef);
    TEST(315,tex->UnlockRect(0)==D3D_OK);
    TEST(316,tex->SetLOD(7)==0 && tex->GetLOD()==3);
    TEST(317,tex->SetLOD(1)==3 && tex->GetLOD()==1);
    tex->Release();
    IDirect3DTexture9 *owner=nullptr;
    TEST(318,level->GetContainer(__uuidof(IDirect3DTexture9),(void**)&owner)==D3D_OK && owner==tex);
    level->Release();
    TEST(319,owner->GetLevelCount()==4 && owner->Release()==0);
    // The destination matches only the last three levels of the source.
    IDirect3DTexture9 *src=nullptr, *dst=nullptr;
    TEST(320,d->CreateTexture(256,4,4,0,fmt,D3DPOOL_SYSTEMMEM,&src,nullptr)==D3D_OK && src);
    TEST(321,d->CreateTexture(128,2,3,0,fmt,D3DPOOL_DEFAULT,&dst,nullptr)==D3D_OK && dst);
    TEST(322,src->GetLevelCount()==4 && dst->GetLevelCount()==3 && dst->SetLOD(1)==0 && !dst->GetLOD());
    D3DCAPS9 caps;
    TEST(323,d->GetDeviceCaps(&caps)==D3D_OK && (caps.TextureCaps&D3DPTEXTURECAPS_MIPMAP));
    const DWORD filters=D3DPTFILTERCAPS_MIPFPOINT|D3DPTFILTERCAPS_MIPFLINEAR;
    TEST(324,(caps.TextureFilterCaps&filters)==filters && (caps.RasterCaps&D3DPRASTERCAPS_MIPMAPLODBIAS));
    for (UINT i=0;i<4;i++) {
        TEST(325,src->LockRect(i,&a,nullptr,0)==D3D_OK && UINT(a.Pitch)>=(1024u>>i));
        for (UINT y=0;y<(i<2?4u>>i:1);y++) for (UINT x=0;x<(256u>>i);x++)
            row(a,y)[x]=0xff000028|(x<<(16+i))|(i*40<<8);
        TEST(326,src->UnlockRect(i)==D3D_OK);
    }
    TEST(327,d->UpdateTexture(src,dst)==D3D_OK);
    TEST(328,d->SetTexture(0,dst)==D3D_OK);
    enum Frame { base, one, two, pair, filtered, trilinear, tilted, patch };
    auto draw=[&](DWORD mip,DWORD bias,DWORD first,DWORD spatial,Frame mode) {
        if (d->SetSamplerState(0,D3DSAMP_MIPFILTER,mip)!=D3D_OK ||
            d->SetSamplerState(0,D3DSAMP_MIPMAPLODBIAS,bias)!=D3D_OK ||
            d->SetSamplerState(0,D3DSAMP_MAXMIPLEVEL,first)!=D3D_OK ||
            d->SetSamplerState(0,D3DSAMP_MINFILTER,spatial)!=D3D_OK ||
            d->SetSamplerState(0,D3DSAMP_MAGFILTER,spatial)!=D3D_OK ||
            d->Clear(0,nullptr,D3DCLEAR_TARGET,0,1,0)!=D3D_OK ||
            d->BeginScene()!=D3D_OK) return false;
        Vertex vertices[4];
        for (int i=0;i<4;i++) vertices[i]=quad[i];
        if (mode==tilted) vertices[1].w=vertices[2].w=.5f;
        HRESULT hr=d->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,vertices,sizeof(Vertex));
        if (d->EndScene()!=D3D_OK || hr!=D3D_OK || d->GetRenderTargetData(back,capture)!=D3D_OK ||
            capture->LockRect(&a,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool exact=true;
        for (UINT y=0;y<64;y++) for (UINT x=0;x<64;x++) {
            UINT r=4*x, s=8*(x/2);
            UINT color=row(a,y)[x]&0xffffff;
            if (mode==tilted) {
                // Check three bands away from derivative rounding boundaries.
                UINT g=(color>>8)&255;
                if (x<5) exact &= g==40;
                if (x>=34 && x<42) exact &= g==80;
                if (x>=59) exact &= g==120;
                continue;
            }
            UINT linear=x==0?62:x==63?186:4*x-2;
            UINT red=mode==base?r+2:mode==one||mode==patch?r:mode==two?s:
                mode==pair?(r+s)/2:mode==trilinear?(r+linear)/2:linear;
            UINT green=mode==base?40:mode==one||mode==patch?80:mode==pair||mode==trilinear?100:120;
            UINT expected=mode==patch && x>=10 && x<18 ? 0xabcdef : (red<<16)|(green<<8)|40;
            exact &= color==expected;
        }
        return capture->UnlockRect()==D3D_OK && exact;
    };
    TEST(329,draw(D3DTEXF_NONE,0,0,D3DTEXF_POINT,base));
    TEST(330,draw(D3DTEXF_POINT,0,0,D3DTEXF_POINT,one));
    TEST(331,draw(D3DTEXF_POINT,0x3f800000,0,D3DTEXF_POINT,two));
    TEST(332,draw(D3DTEXF_LINEAR,0x3f000000,0,D3DTEXF_POINT,pair));
    TEST(333,draw(D3DTEXF_POINT,0,2,D3DTEXF_LINEAR,filtered));
    TEST(334,draw(D3DTEXF_NONE,0,2,D3DTEXF_POINT,base));
    TEST(335,draw(D3DTEXF_POINT,0xbf800000,0,D3DTEXF_POINT,base));
    TEST(346,draw(D3DTEXF_LINEAR,0x3f000000,0,D3DTEXF_LINEAR,trilinear));
    TEST(347,draw(D3DTEXF_POINT,0,0,D3DTEXF_POINT,tilted));
    RECT dirty={40,0,72,4};
    TEST(348,src->LockRect(2,&a,nullptr,D3DLOCK_NO_DIRTY_UPDATE)==D3D_OK);
    for (UINT x=10;x<18;x++) row(a,0)[x]=0xffabcdef;
    TEST(349,src->UnlockRect(2)==D3D_OK && src->AddDirtyRect(&dirty)==D3D_OK);
    TEST(350,d->UpdateTexture(src,dst)==D3D_OK && draw(D3DTEXF_POINT,0,0,D3DTEXF_POINT,patch));
    // Upload a matching chain directly into managed storage.
    TEST(339,d->CreateTexture(128,2,3,0,fmt,D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK && tex);
    for (UINT i=0;i<3;i++) {
        TEST(340,tex->LockRect(i,&a,nullptr,0)==D3D_OK);
        for (UINT y=0;y<(i?1u:2u);y++) for (UINT x=0;x<(128u>>i);x++)
            row(a,y)[x]=0xff000028|(x<<(17+i))|((i+1)*40<<8);
        TEST(341,tex->UnlockRect(i)==D3D_OK);
    }
    TEST(342,tex->SetLOD(2)==0 && d->SetTexture(0,tex)==D3D_OK);
    TEST(343,draw(D3DTEXF_POINT,0,0,D3DTEXF_POINT,two));
    TEST(344,tex->SetLOD(0)==2 && draw(D3DTEXF_NONE,0,0,D3DTEXF_POINT,base));
    TEST(336,d->SetTexture(0,nullptr)==D3D_OK);
    TEST(345,tex->Release()==0);
    TEST(337,src->Release()==0 && dst->Release()==0);
    return 0;
}
