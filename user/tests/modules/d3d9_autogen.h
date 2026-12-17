// IDirect3DTexture9 exposes level zero while sampling private generated levels.
template<typename Vertex>
static int autogen_checks(IDirect3D9 *api, D3DFORMAT display, IDirect3DDevice9 *d,
                          IDirect3DSurface9 *back, IDirect3DSurface9 *capture, const Vertex (&quad)[4]) {
    const auto fmt=D3DFMT_A8R8G8B8;
    const DWORD usage=D3DUSAGE_AUTOGENMIPMAP;
    D3DCAPS9 caps;
    TEST(351,d->GetDeviceCaps(&caps)==D3D_OK && (caps.Caps2&D3DCAPS2_CANAUTOGENMIPMAP));
    TEST(352,api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,usage,D3DRTYPE_TEXTURE,fmt)==D3D_OK);
    IDirect3DTexture9 *tex=nullptr, *src=nullptr, *dst=nullptr;
    TEST(353,d->CreateTexture(128,128,0,usage,fmt,D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK && tex);
    TEST(354,tex->GetLevelCount()==1 && tex->GetAutoGenFilterType()==D3DTEXF_LINEAR);
    D3DSURFACE_DESC desc;
    TEST(355,tex->GetLevelDesc(0,&desc)==D3D_OK && desc.Width==128 && desc.Height==128 &&
             desc.Format==fmt && (desc.Usage&usage));
    TEST(356,tex->GetLevelDesc(1,&desc)==D3DERR_INVALIDCALL);
    IDirect3DSurface9 *level=nullptr;
    TEST(357,tex->GetSurfaceLevel(1,&level)==D3DERR_INVALIDCALL);
    D3DLOCKED_RECT lock;
    TEST(358,tex->LockRect(1,&lock,nullptr,0)==D3DERR_INVALIDCALL);
    TEST(359,tex->SetAutoGenFilterType(D3DTEXF_NONE)==D3DERR_INVALIDCALL &&
             tex->GetAutoGenFilterType()==D3DTEXF_LINEAR);
    auto upload=[&](IDirect3DTexture9 *image,UINT blue) {
        if (image->LockRect(0,&lock,nullptr,0)!=D3D_OK || lock.Pitch<512) return false;
        for (int y=0;y<128;y++) for (int x=0;x<128;x++)
            row(lock,y)[x]=0xff000000|(x<<17)|(y<<9)|blue;
        return image->UnlockRect(0)==D3D_OK;
    };
    auto sample=[&](UINT first,UINT offset,UINT blue,bool solid=false) {
        if (d->SetSamplerState(0,D3DSAMP_MIPFILTER,D3DTEXF_POINT)!=D3D_OK ||
            d->SetSamplerState(0,D3DSAMP_MAXMIPLEVEL,first)!=D3D_OK ||
            d->Clear(0,nullptr,D3DCLEAR_TARGET,0,1,0)!=D3D_OK ||
            d->BeginScene()!=D3D_OK) return false;
        HRESULT hr=d->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,quad,sizeof(Vertex));
        if (d->EndScene()!=D3D_OK || hr!=D3D_OK || d->GetRenderTargetData(back,capture)!=D3D_OK ||
            capture->LockRect(&lock,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool exact=true;
        for (UINT y=0;y<64;y++) for (UINT x=0;x<64;x++) {
            UINT r=solid?0:((x>>(first-1))<<(first+1))+offset;
            UINT g=solid?0:((y>>(first-1))<<(first+1))+offset;
            exact &= (row(lock,y)[x]&0xffffff)==((r<<16)|(g<<8)|blue);
        }
        return capture->UnlockRect()==D3D_OK && exact;
    };
    TEST(360,upload(tex,27) && d->SetTexture(0,tex)==D3D_OK);
    TEST(361,sample(1,1,27));
    TEST(362,sample(3,7,27));
    TEST(363,tex->SetAutoGenFilterType(D3DTEXF_POINT)==D3D_OK &&
             tex->GetAutoGenFilterType()==D3DTEXF_POINT);
    tex->GenerateMipSubLevels();
    TEST(364,sample(1,2,27));
    TEST(365,tex->SetAutoGenFilterType(D3DTEXF_LINEAR)==D3D_OK && sample(1,1,27));
    TEST(366,upload(tex,67) && sample(2,3,67));
    TEST(367,d->SetTexture(0,nullptr)==D3D_OK && tex->Release()==0);
    TEST(368,d->CreateTexture(128,128,1,usage|D3DUSAGE_RENDERTARGET,fmt,D3DPOOL_DEFAULT,
                              &dst,nullptr)==D3D_OK && dst && dst->GetLevelCount()==1);
    TEST(369,d->CreateTexture(128,128,1,0,fmt,D3DPOOL_SYSTEMMEM,&src,nullptr)==D3D_OK && src);
    TEST(370,upload(src,83));
    TEST(371,d->UpdateTexture(src,dst)==D3D_OK);
    TEST(372,d->SetTexture(0,dst)==D3D_OK && sample(1,1,83));
    TEST(373,d->SetTexture(0,nullptr)==D3D_OK && dst->GetSurfaceLevel(0,&level)==D3D_OK && level);
    TEST(374,d->SetRenderTarget(0,level)==D3D_OK &&
             d->Clear(0,nullptr,D3DCLEAR_TARGET,0xff00005a,1,0)==D3D_OK &&
             d->SetRenderTarget(0,back)==D3D_OK);
    level->Release();
    TEST(375,d->SetTexture(0,dst)==D3D_OK && sample(3,0,90,true));
    TEST(376,d->SetTexture(0,nullptr)==D3D_OK && dst->Release()==0 && src->Release()==0);
    TEST(377,d->SetSamplerState(0,D3DSAMP_MIPFILTER,D3DTEXF_NONE)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_MAXMIPLEVEL,0)==D3D_OK);
    TEST(378,d->CreateTexture(128,128,2,usage,fmt,D3DPOOL_MANAGED,&tex,nullptr)==D3DERR_INVALIDCALL);
    TEST(379,d->CreateTexture(128,128,1,usage,fmt,D3DPOOL_SYSTEMMEM,&tex,nullptr)==D3DERR_INVALIDCALL);
    return 0;
}
