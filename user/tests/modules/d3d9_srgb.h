// Compare stored bytes through the system-memory surface. The X8 back
// buffer has no defined alpha, so use source alpha in a separate blend.
template<typename Vertex>
static int srgb_checks(IDirect3D9 *api, D3DFORMAT display, IDirect3DDevice9 *d,
                       IDirect3DSurface9 *back, IDirect3DSurface9 *capture,
                       const Vertex (&quad)[4]) {
    const D3DFORMAT formats[]={D3DFMT_A8R8G8B8,D3DFMT_X8R8G8B8,D3DFMT_DXT1,D3DFMT_DXT2,
                               D3DFMT_DXT3,D3DFMT_DXT4,D3DFMT_DXT5};
    for(UINT i=0;i<7;i++) {
        TEST(432,api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,D3DUSAGE_QUERY_SRGBREAD,
                                       D3DRTYPE_TEXTURE,formats[i])==D3D_OK);
        HRESULT write=api->CheckDeviceFormat(0,D3DDEVTYPE_HAL,display,
               D3DUSAGE_RENDERTARGET|D3DUSAGE_QUERY_SRGBWRITE,D3DRTYPE_TEXTURE,formats[i]);
        TEST(433,write==(i<2?D3D_OK:D3DERR_NOTAVAILABLE));
    }
    D3DCAPS9 caps;
    TEST(434,d->GetDeviceCaps(&caps)==D3D_OK && (caps.PrimitiveMiscCaps&D3DPMISCCAPS_POSTBLENDSRGBCONVERT));
    DWORD read=1,write=1;
    TEST(435,d->GetSamplerState(0,D3DSAMP_SRGBTEXTURE,&read)==D3D_OK && !read &&
             d->GetRenderState(D3DRS_SRGBWRITEENABLE,&write)==D3D_OK && !write);
    auto pixels=[&](DWORD expected) {
        D3DLOCKED_RECT m={};
        if(d->GetRenderTargetData(back,capture)!=D3D_OK ||
           capture->LockRect(&m,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool exact=true;
        for(int y=0;y<64;y++) for(int x=0;x<64;x++)
            exact &= (row(m,y)[x]&0xffffff)==expected;
        return capture->UnlockRect()==D3D_OK && exact;
    };
    auto draw=[&](DWORD expected) {
        if(d->BeginScene()!=D3D_OK) return false;
        HRESULT hr=d->DrawPrimitiveUP(D3DPT_TRIANGLEFAN,2,quad,sizeof(Vertex));
        return d->EndScene()==D3D_OK && hr==D3D_OK && pixels(expected);
    };
    IDirect3DTexture9 *tex=nullptr;
    auto upload=[&](DWORD color) {
        D3DLOCKED_RECT m={};
        if(tex->LockRect(0,&m,nullptr,0)!=D3D_OK) return false;
        for(int y=0;y<8;y++) for(int x=0;x<8;x++) row(m,y)[x]=color;
        return tex->UnlockRect(0)==D3D_OK;
    };
    TEST(436,d->CreateTexture(8,8,1,0,D3DFMT_A8R8G8B8,D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK &&
             tex && upload(0x80804005) && d->SetTexture(0,tex)==D3D_OK && draw(0x804005));
    DWORD passes=0;
    TEST(437,d->SetSamplerState(0,D3DSAMP_SRGBTEXTURE,TRUE)==D3D_OK &&
             d->ValidateDevice(&passes)==D3D_OK && passes==1);
    TEST(438,draw(0x370d00));
#ifdef DEADOS_GRAPHICS_SUITE
    // Amplify the 5/255 channel after decoding. Rounding the sample
    // to a linear byte before the pixel shader would lose it entirely.
    IDirect3DPixelShader9 *shader=nullptr;
    const float constants[]={64,1,1,1,0,0,0,0};
    TEST(439,d->CreatePixelShader(tinted_code,&shader)==D3D_OK && shader &&
             d->SetPixelShaderConstantF(3,constants,2)==D3D_OK && d->SetPixelShader(shader)==D3D_OK);
    TEST(440,draw(0x190d37));
    TEST(441,d->SetPixelShader(nullptr)==D3D_OK && shader->Release()==0);
#endif
    TEST(442,d->SetRenderState(D3DRS_SRGBWRITEENABLE,TRUE)==D3D_OK && draw(0x804005));
    TEST(443,d->SetSamplerState(0,D3DSAMP_SRGBTEXTURE,FALSE)==D3D_OK && draw(0xbc8926));
    TEST(444,d->Clear(0,nullptr,D3DCLEAR_TARGET,0xff804005,1,0)==D3D_OK && pixels(0xbc8926));
    TEST(445,upload(0x80ff0000) && d->Clear(0,nullptr,D3DCLEAR_TARGET,0xff0000ff,1,0)==D3D_OK &&
             d->SetRenderState(D3DRS_ALPHABLENDENABLE,TRUE)==D3D_OK &&
             d->SetRenderState(D3DRS_SRCBLEND,D3DBLEND_SRCALPHA)==D3D_OK &&
             d->SetRenderState(D3DRS_DESTBLEND,D3DBLEND_INVSRCALPHA)==D3D_OK);
    TEST(446,draw(0xbc00bb));
    TEST(447,d->SetRenderState(D3DRS_ALPHABLENDENABLE,FALSE)==D3D_OK &&
             d->SetRenderState(D3DRS_SRCBLEND,D3DBLEND_ONE)==D3D_OK &&
             d->SetRenderState(D3DRS_DESTBLEND,D3DBLEND_ZERO)==D3D_OK &&
             d->SetRenderState(D3DRS_SRGBWRITEENABLE,FALSE)==D3D_OK &&
             d->SetTexture(0,nullptr)==D3D_OK && tex->Release()==0);
    TEST(448,d->SetSamplerState(0,D3DSAMP_SRGBTEXTURE,TRUE)==D3D_OK);
    D3DLOCKED_RECT m;
    for(UINT f=2;f<7;f++) {
        TEST(449,d->CreateTexture(4,4,1,0,formats[f],D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK &&
                 tex && tex->LockRect(0,&m,nullptr,0)==D3D_OK);
        auto p=row(m,0);
        if(f!=2) { p[0]=p[1]=0xffffffff; p+=2; }
        p[0]=0x8410;
        p[1]=0;
        TEST(450,tex->UnlockRect(0)==D3D_OK && d->SetTexture(0,tex)==D3D_OK && draw(0x3b393b));
        TEST(451,d->SetTexture(0,nullptr)==D3D_OK && tex->Release()==0);
    }
    // A pixel covers two adjacent texels. Average the decoded endpoints
    // both within a level and then across two different mip levels.
    TEST(452,d->CreateTexture(128,1,3,0,D3DFMT_X8R8G8B8,D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK && tex);
    for(UINT i=0;i<3;i++) {
        TEST(453,tex->LockRect(i,&m,nullptr,0)==D3D_OK);
        for(UINT x=0;x<(128u>>i);x++)
            row(m,0)[x]=(i==2 || (!i && (x&1)))?0xbcbcbc:0;
        TEST(454,tex->UnlockRect(i)==D3D_OK);
    }
    TEST(455,d->SetTexture(0,tex)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_MINFILTER,D3DTEXF_LINEAR)==D3D_OK && draw(0x404040));
    TEST(456,d->SetSamplerState(0,D3DSAMP_MINFILTER,D3DTEXF_POINT)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_MIPFILTER,D3DTEXF_LINEAR)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_MIPMAPLODBIAS,0x3f000000)==D3D_OK && draw(0x404040));
    TEST(457,d->SetSamplerState(0,D3DSAMP_MIPFILTER,D3DTEXF_NONE)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_MIPMAPLODBIAS,0)==D3D_OK &&
             d->SetSamplerState(0,D3DSAMP_SRGBTEXTURE,FALSE)==D3D_OK &&
             d->SetTexture(0,nullptr)==D3D_OK && tex->Release()==0);
    return 0;
}
