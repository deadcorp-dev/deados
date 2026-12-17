// Block rows are pitched in bytes. Check the original bytes separately
// from the RGB and alpha obtained via sampling and blending.
template<typename Vertex>
static int block_checks(IDirect3D9 *api, D3DFORMAT display, IDirect3DDevice9 *d,
                        IDirect3DSurface9 *back, IDirect3DSurface9 *capture,
                        const Vertex (&quad)[4]) {
    const D3DFORMAT formats[]={D3DFMT_DXT1,D3DFMT_DXT2,D3DFMT_DXT3,D3DFMT_DXT4,D3DFMT_DXT5};
    TEST(400,d->SetSamplerState(0,D3DSAMP_MAGFILTER,D3DTEXF_POINT)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_MINFILTER,D3DTEXF_POINT)==D3D_OK &&
             d->SetRenderState(D3DRS_ALPHABLENDENABLE,TRUE)==D3D_OK &&
             d->SetRenderState(D3DRS_SRCBLEND,D3DBLEND_SRCALPHA)==D3D_OK &&
             d->SetRenderState(D3DRS_DESTBLEND,D3DBLEND_INVSRCALPHA)==D3D_OK);
    for (UINT f=0;f<5;f++) {
        const D3DFORMAT fmt=formats[f];
        const UINT bytes=f?16:8;
        TEST(401,api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,0,D3DRTYPE_TEXTURE,fmt)==D3D_OK);
        TEST(402,api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,D3DUSAGE_QUERY_FILTER,
                                      D3DRTYPE_TEXTURE,fmt)==D3D_OK);
        TEST(403,api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,D3DUSAGE_RENDERTARGET,
                                      D3DRTYPE_TEXTURE,fmt)==D3DERR_NOTAVAILABLE);
        IDirect3DTexture9 *src=nullptr,*dst=nullptr;
        TEST(404,d->CreateTexture(8,8,0,0,fmt,D3DPOOL_SYSTEMMEM,&src,nullptr)==D3D_OK && src);
        TEST(405,d->CreateTexture(8,8,0,0,fmt,D3DPOOL_DEFAULT,&dst,nullptr)==D3D_OK && dst);
        TEST(406,src->GetLevelCount()==4 && dst->GetLevelCount()==4);
        D3DLOCKED_RECT a;
        auto fill=[&](DWORD *p,UINT block) {
            if (f) {
                // All 16 explicit nibbles or two copies of indices 0..7.
                p[0]=f<3?0x76543210:(block==1?0xc688fa1e:0xc68800fc);
                p[1]=f<3?0xfedcba98:0xfac688fa;
                if (block>=2) p[0]=p[1]=0xffffffff;
                p+=2;
            }
            p[0]=block==0?0x001ff800:block==1?0xf800001f:block==2?0x07e007e0:0xffff0000;
            p[1]=block==0?0xe4e4e4e4:block==1?0xffffffff:0;
        };
        for (UINT i=0;i<4;i++) {
            D3DSURFACE_DESC info;
            TEST(407,src->GetLevelDesc(i,&info)==D3D_OK && info.Format==fmt &&
                     info.Width==(8u>>i) && info.Height==(8u>>i));
            UINT n=i?1:2;
            TEST(408,src->LockRect(i,&a,nullptr,0)==D3D_OK && a.pBits && UINT(a.Pitch)>=n*bytes);
            for (UINT y=0;y<n;y++) for (UINT x=0;x<n;x++)
                fill(row(a,y)+x*(bytes/4),i?2:y*2+x);
            TEST(409,src->UnlockRect(i)==D3D_OK);
        }
        IDirect3DSurface9 *s=nullptr,*t=nullptr;
        TEST(410,src->GetSurfaceLevel(0,&s)==D3D_OK && s && dst->GetSurfaceLevel(0,&t)==D3D_OK && t);
        RECT rect={4,4,8,8};
        TEST(411,s->LockRect(&a,&rect,D3DLOCK_READONLY)==D3D_OK &&
                 row(a,0)[bytes/4-2]==0xffff0000 && s->UnlockRect()==D3D_OK);
        TEST(412,d->UpdateTexture(src,dst)==D3D_OK && d->SetTexture(0,dst)==D3D_OK);
        auto draw=[&](UINT stage) {
            if (d->Clear(0,nullptr,D3DCLEAR_TARGET,0xff00ff00,1,0)!=D3D_OK ||
                d->BeginScene()!=D3D_OK) return false;
            HRESULT hr=d->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,quad,sizeof(Vertex));
            if (d->EndScene()!=D3D_OK || hr!=D3D_OK || d->GetRenderTargetData(back,capture)!=D3D_OK ||
                capture->LockRect(&a,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
            bool valid=true;
            for (UINT y=0;y<64;y++) for (UINT x=0;x<64;x++) {
                UINT block=(y/32)*2+x/32, i=(y/8%4)*4+x/8%4;
                if ((stage>=1 && block==3) || (stage>=2 && block==1) || stage==3) block=2;
                UINT color=row(a,y)[x]&0xffffff;
                if (block>=2) {
                    valid &= color==(block==2?0xff00:0);
                    continue;
                }
                const UINT ramp[]={252,0,216,180,144,108,72,36};
                const UINT holes[]={30,250,74,118,162,206,0,255};
                UINT alpha=!f?(block?0:255):f<3?17*i:block?holes[i%8]:ramp[i%8];
                UINT r=block?170:i%4==0?255:i%4==1?0:i%4==2?170:85;
                auto blend=[&](UINT a) {
                    return ((r*a+127)/255<<16)|((255-a)<<8)|((255-r)*a+127)/255;
                };
                // The Windows HAL quantizes intermediate BC3 weights. Accept
                // its observed ramp or the documented integer interpolation.
                const UINT halRamp[]={252,0,216,181,142,110,71,36};
                const UINT halHoles[]={30,250,71,113,167,209,0,255};
                valid &= color==blend(alpha) ||
                    (f>=3 && color==blend(block?halHoles[i%8]:halRamp[i%8]));
            }
            return capture->UnlockRect()==D3D_OK && valid;
        };
        TEST(413,draw(0));
        TEST(414,s->LockRect(&a,&rect,0)==D3D_OK);
        fill(row(a,0),2);
        TEST(415,s->UnlockRect()==D3D_OK && d->UpdateTexture(src,dst)==D3D_OK && draw(1));
        POINT point={4,0};
        TEST(416,d->UpdateSurface(s,&rect,t,&point)==D3D_OK && draw(2));
        TEST(417,d->SetSamplerState(0,D3DSAMP_MIPFILTER,D3DTEXF_POINT)==D3D_OK &&
                 d->SetSamplerState(0,D3DSAMP_MAXMIPLEVEL,3)==D3D_OK && draw(3));
        TEST(418,d->SetSamplerState(0,D3DSAMP_MIPFILTER,D3DTEXF_NONE)==D3D_OK &&
                 d->SetSamplerState(0,D3DSAMP_MAXMIPLEVEL,0)==D3D_OK && d->SetTexture(0,nullptr)==D3D_OK);
        s->Release();
        t->Release();
        TEST(419,src->Release()==0 && dst->Release()==0);
        TEST(421,d->CreateTexture(7,8,1,0,fmt,D3DPOOL_MANAGED,&src,nullptr)==D3DERR_INVALIDCALL);
        TEST(422,d->CreateTexture(2,2,1,0,fmt,D3DPOOL_MANAGED,&src,nullptr)==D3DERR_INVALIDCALL);
        TEST(423,d->CreateTexture(8,8,1,D3DUSAGE_RENDERTARGET,fmt,D3DPOOL_DEFAULT,
                                  &src,nullptr)==D3DERR_INVALIDCALL);
        TEST(424,api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,D3DUSAGE_AUTOGENMIPMAP,
                                      D3DRTYPE_TEXTURE,fmt)==D3DOK_NOAUTOGEN);
        TEST(425,d->CreateTexture(8,8,0,D3DUSAGE_AUTOGENMIPMAP,fmt,D3DPOOL_MANAGED,
                                  &src,nullptr)==D3D_OK && src && src->GetLevelCount()==1);
        D3DSURFACE_DESC info;
        TEST(426,src->GetLevelDesc(0,&info)==D3D_OK && info.Usage==D3DUSAGE_AUTOGENMIPMAP);
        TEST(427,src->LockRect(0,&a,nullptr,0)==D3D_OK);
        for (UINT y=0;y<2;y++) for (UINT x=0;x<2;x++)
            fill(row(a,y)+x*(bytes/4),y*2+x);
        TEST(428,src->UnlockRect(0)==D3D_OK && d->SetTexture(0,src)==D3D_OK && draw(0));
        TEST(429,src->LockRect(0,&a,&rect,0)==D3D_OK && row(a,0)[bytes/4-2]==0xffff0000);
        fill(row(a,0),2);
        TEST(430,src->UnlockRect(0)==D3D_OK && draw(1));
        TEST(431,d->SetTexture(0,nullptr)==D3D_OK && src->Release()==0);
    }
    TEST(420,d->SetRenderState(D3DRS_ALPHABLENDENABLE,FALSE)==D3D_OK &&
             d->SetRenderState(D3DRS_SRCBLEND,D3DBLEND_ONE)==D3D_OK &&
             d->SetRenderState(D3DRS_DESTBLEND,D3DBLEND_ZERO)==D3D_OK);
    return 0;
}
