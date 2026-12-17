// SDK checks for D3D9 HAL depth and stencil. Read only the color target.
static bool auto_depth(IDirect3DDevice9 *d, UINT width, UINT height) {
    IDirect3DSurface9 *level = nullptr;
    DWORD z = 0;
    D3DSURFACE_DESC desc = {};
    if (d->GetDepthStencilSurface(&level) != D3D_OK || !level) return false;
    bool ok = level->GetDesc(&desc) == D3D_OK && desc.Width == width && desc.Height == height &&
              desc.Format == D3DFMT_D24S8 && desc.Usage == D3DUSAGE_DEPTHSTENCIL &&
              d->GetRenderState(D3DRS_ZENABLE, &z) == D3D_OK && z == D3DZB_TRUE &&
              d->Clear(0, nullptr, D3DCLEAR_ZBUFFER | D3DCLEAR_STENCIL, 0, 1, 0) == D3D_OK;
    level->Release();
    return ok;
}

static int depth_checks(IDirect3D9 *api, IDirect3DDevice9 *d, IDirect3DSurface9 *source,
                        IDirect3DSurface9 *read, D3DFORMAT display) {
    static_assert(sizeof(D3DSURFACE_DESC) == 32 && offsetof(D3DSURFACE_DESC, Width) == 24);
    DWORD initial = 1;
    IDirect3DSurface9 *level = nullptr, *again = nullptr;
    TEST(40, d->GetDepthStencilSurface(&level) == D3DERR_NOTFOUND && !level);
    TEST(41, d->GetRenderState(D3DRS_ZENABLE, &initial) == D3D_OK && initial == D3DZB_FALSE);
    TEST(42, d->Clear(0, nullptr, D3DCLEAR_ZBUFFER, 0, 1, 0) == D3DERR_INVALIDCALL);
    static D3DCAPS9 caps;
    TEST(43, d->GetDeviceCaps(&caps) == D3D_OK && (caps.ZCmpCaps & 255) == 255 &&
             (caps.StencilCaps & 255) == 255);
    const D3DFORMAT formats[] = {D3DFMT_D16, D3DFMT_D24X8, D3DFMT_D24S8};
    bool supported = true;
    for (D3DFORMAT format : formats) {
        supported &= api->CheckDeviceFormat(0, D3DDEVTYPE_HAL, display, D3DUSAGE_DEPTHSTENCIL,
                                            D3DRTYPE_SURFACE, format) == D3D_OK;
        supported &= api->CheckDepthStencilMatch(0, D3DDEVTYPE_HAL, display, D3DFMT_X8R8G8B8,
                                                 format) == D3D_OK;
        supported &= api->CheckDeviceMultiSampleType(0, D3DDEVTYPE_HAL, format, TRUE,
                                                     D3DMULTISAMPLE_NONE, nullptr) == D3D_OK;
    }
    TEST(44, supported);
    auto create = [&](D3DFORMAT format) {
        return d->CreateDepthStencilSurface(80, 72, format, D3DMULTISAMPLE_NONE, 0, FALSE,
                                            &level, nullptr) == D3D_OK && level;
    };
    TEST(45, create(D3DFMT_D24S8));
    D3DSURFACE_DESC desc = {};
    TEST(46, level->GetDesc(&desc) == D3D_OK && desc.Format == D3DFMT_D24S8 &&
             desc.Usage == D3DUSAGE_DEPTHSTENCIL && desc.Pool == D3DPOOL_DEFAULT &&
             desc.Width == 80 && desc.Height == 72 && desc.Type == D3DRTYPE_SURFACE);
    D3DLOCKED_RECT lock = {};
    TEST(47, FAILED(level->LockRect(&lock, nullptr, D3DLOCK_READONLY)));
    TEST(48, d->SetDepthStencilSurface(level) == D3D_OK);
    level->Release();
    TEST(49, d->GetDepthStencilSurface(&again) == D3D_OK && again == level);
    again->Release();
    auto state = [&](D3DRENDERSTATETYPE key, DWORD value) {
        return d->SetRenderState(key, value) == D3D_OK;
    };
    struct Vertex { float x,y,z,w; DWORD color; };
    auto draw = [&](float left, float right, DWORD color) {
        Vertex quad[] = {{-.5f,-.5f,left,1,color}, {63.5f,-.5f,right,1,color},
                         {-.5f,63.5f,left,1,color}, {63.5f,63.5f,right,1,color}};
        return d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad, sizeof(Vertex)) == D3D_OK;
    };
    auto pixels = [&](int split, DWORD left, DWORD right, DWORD tail = 0) {
        if (d->GetRenderTargetData(source, read) != D3D_OK ||
            read->LockRect(&lock, nullptr, D3DLOCK_READONLY) != D3D_OK) return false;
        bool ok = true;
        for (int y=0; y<64; ++y)
            for (int x=0; x<64; ++x)
                ok &= (row(lock,y)[x] & 0xffffff) == ((tail && x >= 32 ? tail : x < split ? left : right) & 0xffffff);
        return read->UnlockRect() == D3D_OK && ok;
    };
    constexpr DWORD red = 0xffc91329, green = 0xff18b051, blue = 0xff1166ef;
    TEST(50, state(D3DRS_ZENABLE, D3DZB_TRUE) && state(D3DRS_ZFUNC, D3DCMP_LESS) &&
             d->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE) == D3D_OK);
    TEST(51, d->Clear(0,nullptr,7,0,1,0) == D3D_OK && d->BeginScene() == D3D_OK);
    IDirect3DQuery9 *outer=nullptr, *inner=nullptr;
    TEST(280,d->CreateQuery(D3DQUERYTYPE_OCCLUSION,&outer)==D3D_OK && outer &&
             d->CreateQuery(D3DQUERYTYPE_OCCLUSION,&inner)==D3D_OK && inner);
    TEST(281,outer->Issue(D3DISSUE_BEGIN)==D3D_OK);
    DWORD passed=123;
    TEST(282,outer->GetData(&passed,4,0)==S_FALSE && passed==123);
    TEST(283,draw(0,1,red) && inner->Issue(D3DISSUE_BEGIN)==D3D_OK);
    TEST(52, draw(.5f,.5f,green) && inner->Issue(D3DISSUE_END)==D3D_OK &&
             outer->Issue(D3DISSUE_END)==D3D_OK && d->EndScene()==D3D_OK);
    TEST(284,finish_query(inner,&passed,4) && passed==2048);
    // On the tested Windows HAL both open intervals count from
    // the latest BEGIN. Check a single two-draw interval separately.
    TEST(285,finish_query(outer,&passed,4) && passed==2048);
    TEST(53, pixels(32,red,green));
    D3DRECT half = {0,0,19,64};
    TEST(54, d->Clear(1,&half,D3DCLEAR_ZBUFFER,0,1,0) == D3D_OK && d->BeginScene() == D3D_OK);
    TEST(55, draw(.75f,.75f,blue) && draw(.5f,.5f,green) && d->EndScene() == D3D_OK);
    TEST(56, pixels(19,green,red,green));
    TEST(57, d->Clear(0,nullptr,7,0,1,0) == D3D_OK && d->BeginScene() == D3D_OK);
    TEST(291,outer->Issue(D3DISSUE_BEGIN)==D3D_OK);
    TEST(58, state(D3DRS_ZWRITEENABLE,FALSE) && draw(.125f,.125f,red) &&
             state(D3DRS_ZWRITEENABLE,TRUE) && draw(.75f,.75f,green));
    TEST(292,outer->Issue(D3DISSUE_END)==D3D_OK);
    TEST(286,inner->Issue(D3DISSUE_BEGIN)==D3D_OK);
    TEST(59, state(D3DRS_ALPHATESTENABLE,TRUE) && state(D3DRS_ALPHAFUNC,D3DCMP_NEVER) &&
             draw(.125f,.125f,red) && inner->Issue(D3DISSUE_END)==D3D_OK &&
             state(D3DRS_ALPHATESTENABLE,FALSE) &&
             draw(.5f,.5f,blue) && d->EndScene() == D3D_OK && pixels(64,blue,0));
    TEST(287,finish_query(inner,&passed,4) && passed==0);
    TEST(293,finish_query(outer,&passed,4) && passed==8192);
    TEST(60, d->Clear(0,nullptr,D3DCLEAR_STENCIL,0,1,0xa0) == D3D_OK &&
             d->BeginScene() == D3D_OK && state(D3DRS_STENCILENABLE,TRUE));
    TEST(61, state(D3DRS_STENCILREF,5) && state(D3DRS_STENCILWRITEMASK,15) &&
             state(D3DRS_STENCILZFAIL,D3DSTENCILOP_REPLACE) &&
             state(D3DRS_STENCILPASS,D3DSTENCILOP_INCRSAT) && draw(0,1,green));
    TEST(288,outer->Issue(D3DISSUE_BEGIN)==D3D_OK);
    TEST(62, state(D3DRS_STENCILFUNC,D3DCMP_EQUAL) && state(D3DRS_STENCILREF,0xa5) &&
             state(D3DRS_STENCILPASS,D3DSTENCILOP_KEEP) &&
             draw(.125f,.125f,red) && outer->Issue(D3DISSUE_END)==D3D_OK && d->EndScene()==D3D_OK);
    TEST(289,finish_query(outer,&passed,4) && passed==2048);
    TEST(290,inner->Release()==0 && outer->Release()==0);
    TEST(63, pixels(32,green,red));
    TEST(64, d->Clear(1,&half,D3DCLEAR_STENCIL,0,1,0xa5) == D3D_OK &&
             d->Clear(0,nullptr,D3DCLEAR_ZBUFFER,0,1,0) == D3D_OK);
    TEST(65, state(D3DRS_STENCILMASK,15) && state(D3DRS_STENCILREF,5) &&
             d->BeginScene() == D3D_OK && draw(.5f,.5f,blue) && d->EndScene() == D3D_OK);
    TEST(66, pixels(19,blue,green,blue));
    TEST(67, state(D3DRS_STENCILENABLE,FALSE) && d->SetDepthStencilSurface(nullptr) == D3D_OK);
    TEST(68, d->GetDepthStencilSurface(&again) == D3DERR_NOTFOUND && !again);
    bool plain = true, precision = true;
    for (D3DFORMAT format : formats) {
        if (!create(format)) { plain = false; break; }
        plain &= d->SetDepthStencilSurface(level) == D3D_OK;
        level->Release();
        if (format != D3DFMT_D24S8)
            plain &= d->Clear(0,nullptr,D3DCLEAR_STENCIL,0,1,0) == D3DERR_INVALIDCALL;
        plain &= d->Clear(0,nullptr,3,red,.5f,0) == D3D_OK && d->BeginScene() == D3D_OK &&
                 state(D3DRS_ZFUNC,D3DCMP_GREATER) && draw(0,1,blue) &&
                 d->EndScene() == D3D_OK && pixels(32,red,blue);
        // Distinct D24 values that round to a single D16 code.
        precision &= d->Clear(0,nullptr,3,red,.500001f,0) == D3D_OK &&
                     d->BeginScene() == D3D_OK && state(D3DRS_ZFUNC,D3DCMP_EQUAL) &&
                     draw(.500002f,.500002f,green) && d->EndScene() == D3D_OK &&
                     pixels(64,format == D3DFMT_D16 ? green : red,0);
    }
    TEST(69, plain);
    TEST(70, precision);
    // Clip-space z passes through the viewport range before comparison.
    D3DVIEWPORT9 vp = {0,0,64,64,.25f,.75f};
    struct World { float x,y,z; DWORD color; };
    World clip[] = {{-1,1,.25f,green},{1,1,.25f,green},{-1,-1,.25f,green},{1,-1,.25f,green}};
    TEST(71, d->SetViewport(&vp) == D3D_OK && d->SetFVF(D3DFVF_XYZ | D3DFVF_DIFFUSE) == D3D_OK &&
             state(D3DRS_ZFUNC,D3DCMP_LESS));
    auto world = [&](float limit, DWORD color) {
        return d->Clear(0,nullptr,3,red,limit,0) == D3D_OK &&
               d->BeginScene() == D3D_OK &&
               d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,clip,sizeof(World)) == D3D_OK &&
               d->EndScene() == D3D_OK && pixels(64,color,0);
    };
    TEST(72, world(.3125f,red) && world(.4375f,green));
    vp.MinZ=0;
    vp.MaxZ=1;
    TEST(73, d->SetViewport(&vp) == D3D_OK && d->SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE) == D3D_OK &&
             state(D3DRS_ZENABLE,FALSE) && state(D3DRS_STENCILENABLE,TRUE) &&
             state(D3DRS_STENCILMASK,255) && state(D3DRS_STENCILWRITEMASK,255));
    struct Operation { D3DSTENCILOP op; DWORD before, after; };
    Operation ops[] = {{D3DSTENCILOP_KEEP,7,7}, {D3DSTENCILOP_ZERO,9,0},
                       {D3DSTENCILOP_REPLACE,4,36}, {D3DSTENCILOP_INCRSAT,255,255},
                       {D3DSTENCILOP_DECRSAT,0,0}, {D3DSTENCILOP_INVERT,17,238},
                       {D3DSTENCILOP_INCR,255,0}, {D3DSTENCILOP_DECR,0,255}};
    bool operations = true;
    for (auto op : ops) {
        operations &= d->Clear(0,nullptr,5,red,1,op.before) == D3D_OK &&
                      d->BeginScene() == D3D_OK && state(D3DRS_STENCILFUNC,D3DCMP_NEVER) &&
                      state(D3DRS_STENCILREF,36) && state(D3DRS_STENCILFAIL,op.op) &&
                      draw(0,0,blue) && state(D3DRS_STENCILFUNC,D3DCMP_EQUAL) &&
                      state(D3DRS_STENCILREF,op.after) && draw(0,0,green) &&
                      d->EndScene() == D3D_OK && pixels(64,green,0);
    }
    TEST(74, operations);
    Vertex reverse[] = {{-.5f,-.5f,0,1,green},{-.5f,63.5f,0,1,green},
                        {63.5f,-.5f,0,1,green},{63.5f,63.5f,0,1,green}};
    TEST(75, d->Clear(0,nullptr,5,red,1,1) == D3D_OK && d->BeginScene() == D3D_OK &&
             state(D3DRS_TWOSIDEDSTENCILMODE,TRUE) && state(D3DRS_STENCILFUNC,D3DCMP_NEVER) &&
             state(D3DRS_CCW_STENCILFUNC,D3DCMP_ALWAYS) &&
             d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,reverse,sizeof(Vertex)) == D3D_OK &&
             draw(0,0,blue) && d->EndScene() == D3D_OK && pixels(64,green,0));
    return 0;
}
