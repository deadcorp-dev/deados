namespace texture1d {
static_assert(sizeof(D3D11_TEXTURE1D_DESC)==32 && offsetof(D3D11_TEXTURE1D_DESC,Format)==12);
static_assert(sizeof(D3D10_TEXTURE1D_DESC)==32 && offsetof(D3D10_TEXTURE1D_DESC,Usage)==16);
static_assert(sizeof(D3D11_TEX1D_ARRAY_SRV)==16 && offsetof(D3D11_TEX1D_ARRAY_SRV,FirstArraySlice)==8);
static_assert(sizeof(D3D11_TEX1D_ARRAY_RTV)==12 && sizeof(D3D10_TEX1D_ARRAY_DSV)==12);
static const TargetChecks test{"line_"};
static const DXGI_FORMAT format=DXGI_FORMAT_R8G8B8A8_UNORM;

static UINT pixel(UINT x,UINT mip,UINT layer) {
    return 0xff000000u|((32+32*layer)<<16)|((16+32*mip)<<8)|(16+16*x);
}

template<class Data>
static void fill(Data (&init)[12]) {
    static UINT pixels[12][8];
    for (UINT i=0;i<12;i++) {
        for (UINT x=0;x<(8u>>(i%4));x++) pixels[i][x]=pixel(x,i%4,i/4);
        init[i]={pixels[i],0,0};
    }
}

template<class Draw>
static void run(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11SamplerState *point,
                ID3D11SamplerState *linear,Draw draw) {
    UINT flags=0;
    test("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&D3D11_FORMAT_SUPPORT_TEXTURE1D));
    D3D11_TEXTURE1D_DESC t={8,4,0,format,D3D11_USAGE_IMMUTABLE,D3D11_BIND_SHADER_RESOURCE};
    D3D11_SUBRESOURCE_DATA init[12];
    fill(init);
    ID3D11Texture1D *single=nullptr,*image=nullptr,*alias=nullptr;
    test("empty",d->CreateTexture1D(&t,init,nullptr)==E_INVALIDARG);
    t.ArraySize=1;
    t.MipLevels=5;
    test("mips",d->CreateTexture1D(&t,init,nullptr)==E_INVALIDARG);
    t.MipLevels=4;
    test("immutable",d->CreateTexture1D(&t,nullptr,nullptr)==E_INVALIDARG);
    test("validate",d->CreateTexture1D(&t,init,nullptr)==S_FALSE);
    if (!test("create",d->CreateTexture1D(&t,init,&single)==S_OK && single)) return;
    t.ArraySize=3;
    if (!test("array",d->CreateTexture1D(&t,init,&image)==S_OK && image)) {single->Release();return;}
    D3D11_RESOURCE_DIMENSION kind={};
    image->GetType(&kind);
    image->GetDesc(&t);
    test("identity",kind==D3D11_RESOURCE_DIMENSION_TEXTURE1D && t.Width==8 && t.ArraySize==3 &&
        t.MipLevels==4 && t.Usage==D3D11_USAGE_IMMUTABLE && t.Format==format &&
        image->QueryInterface(__uuidof(ID3D11Texture1D),(void**)&alias)==S_OK && alias==image);
    if (alias) alias->Release();
    ID3D11ShaderResourceView *row=nullptr,*full=nullptr,*tail=nullptr,*bad=(ID3D11ShaderResourceView*)1;
    D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE2D};
    s.Texture2D={0,1};
    test("wrong_dimension",d->CreateShaderResourceView(single,&s,&bad)==E_INVALIDARG && !bad);
    s.ViewDimension=D3D11_SRV_DIMENSION_TEXTURE1DARRAY;
    s.Texture1DArray={1,3,1,3};
    test("overrun",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s.Texture1DArray={1,~0u,1,~0u};
    bool ok=test("views",d->CreateShaderResourceView(single,nullptr,&row)==S_OK && row &&
        d->CreateShaderResourceView(image,nullptr,&full)==S_OK && full &&
        d->CreateShaderResourceView(image,&s,&tail)==S_OK && tail);
    ID3D11PixelShader *level=nullptr,*load=nullptr,*fetch=nullptr,*info=nullptr,*grad=nullptr,*automatic=nullptr;
    ok &= test("shaders",d->CreatePixelShader(lineLevel40_code,sizeof(lineLevel40_code),nullptr,&level)==S_OK &&
        d->CreatePixelShader(lineLoad40_code,sizeof(lineLoad40_code),nullptr,&load)==S_OK &&
        d->CreatePixelShader(lineFetch40_code,sizeof(lineFetch40_code),nullptr,&fetch)==S_OK &&
        d->CreatePixelShader(lineInfo40_code,sizeof(lineInfo40_code),nullptr,&info)==S_OK &&
        d->CreatePixelShader(lineGrad40_code,sizeof(lineGrad40_code),nullptr,&grad)==S_OK &&
        d->CreatePixelShader(lineAuto40_code,sizeof(lineAuto40_code),nullptr,&automatic)==S_OK &&
        level && load && fetch && info && grad && automatic);
    if (ok) {
        row->GetDesc(&s);
        test("single",s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURE1D && s.Texture1D.MipLevels==4);
        full->GetDesc(&s);
        test("default",s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURE1DARRAY &&
            s.Texture1DArray.ArraySize==3 && s.Texture1DArray.MipLevels==4);
        tail->GetDesc(&s);
        test("tail",s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURE1DARRAY &&
            s.Texture1DArray.FirstArraySlice==1 && s.Texture1DArray.ArraySize==2 &&
            s.Texture1DArray.MostDetailedMip==1 && s.Texture1DArray.MipLevels==3);
        // RGBA input, BGRA output. The border sampler must ignore V.
        auto p=draw(level,row,linear,1,1);
        test("linear",p && p[0]==0xff481020);
        p=draw(load,row,point,3,1);
        test("load",p && p[0]==0 && p[1]==0xff101020 && p[2]==0xff201020);
        p=draw(fetch,tail,point,4,1);
        test("offset",p && p[0]==0xff203060 && p[2]==0xff403060 && p[3]==0);
        p=draw(info,tail,point,4,1);
        test("size",p && p[0]==0xff040203 && p[1]==0xff020203 && p[2]==0xff010203 && p[3]==0xff000003);
        p=draw(grad,full,point,1,1);
        test("grad",p && p[0]==0xff303040);
        p=draw(automatic,full,point,4,2);
        bool same=p!=nullptr;
        // A five-layer jump across the quad must not increase the LOD.
        for (UINT i=0;p && i<8;i++) same &= p[i]==0xff103020+((i%4)<<20)+(i/4)*64;
        test("implicit",same);
        ID3D11ShaderResourceView *none=nullptr;
        c->PSSetShaderResources(2,1,&none);
    }
    ID3D11PixelShader *shaders[]={level,load,fetch,info,grad,automatic};
    for (auto ps:shaders) if (ps) ps->Release();
    if (row) row->Release();
    if (full) full->Release();
    if (tail) tail->Release();
    test("single_release",single->Release()==0);
    test("array_release",image->Release()==0);
}

static void outputs(ID3D11Device *d,ID3D11DeviceContext *c) {
    D3D11_SUBRESOURCE_DATA init[12];
    fill(init);
    D3D11_TEXTURE1D_DESC t={8,4,3,format,D3D11_USAGE_DEFAULT,
        D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,0,D3D11_RESOURCE_MISC_GENERATE_MIPS};
    ID3D11Texture1D *image=nullptr,*stage=nullptr;
    if (!test("output",d->CreateTexture1D(&t,init,&image)==S_OK && image)) return;
    t={8,0,3,format,D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    bool ok=test("stage",d->CreateTexture1D(&t,nullptr,&stage)==S_OK && stage);
    ID3D11RenderTargetView *rt=nullptr;
    D3D11_RENDER_TARGET_VIEW_DESC v={format,D3D11_RTV_DIMENSION_TEXTURE1DARRAY};
    v.Texture1DArray={1,1,~0u};
    ok &= test("rtv",d->CreateRenderTargetView(image,&v,&rt)==S_OK && rt);
    ID3D11ShaderResourceView *first=nullptr,*all=nullptr;
    D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE1DARRAY};
    s.Texture1DArray={0,4,0,1};
    ok &= test("inputs",d->CreateShaderResourceView(image,&s,&first)==S_OK && first &&
        d->CreateShaderResourceView(image,nullptr,&all)==S_OK && all);
    if (ok) {
        stage->GetDesc(&t);
        test("chain",t.MipLevels==4);
        rt->GetDesc(&v);
        test("range",v.ViewDimension==D3D11_RTV_DIMENSION_TEXTURE1DARRAY &&
            v.Texture1DArray.MipSlice==1 && v.Texture1DArray.FirstArraySlice==1 && v.Texture1DArray.ArraySize==2);
        ID3D11ShaderResourceView *inputs[]={first,all},*got[2]={},*none[2]={};
        c->PSSetShaderResources(5,2,inputs);
        c->OMSetRenderTargets(1,&rt,nullptr);
        c->PSGetShaderResources(5,2,got);
        test("hazard",got[0]==first && !got[1]);
        for (auto view:got) if (view) view->Release();
        c->PSSetShaderResources(5,2,none);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        auto verify=[&](UINT i,auto expected) {
            D3D11_MAPPED_SUBRESOURCE m={};
            if (c->Map(stage,i,D3D11_MAP_READ,0,&m)!=S_OK) return false;
            bool same=m.pData!=nullptr;
            for (UINT x=0;same && x<(8u>>(i%4));++x) same &= ((const UINT*)m.pData)[x]==expected(x);
            c->Unmap(stage,i);
            return same;
        };
        const float red[]={1,0,0,1};
        c->ClearRenderTargetView(rt,red);
        c->CopyResource(stage,image);
        auto cleared=[](UINT){return 0xff0000ffu;};
        test("clear",verify(1,[](UINT x){return pixel(x,1,0);}) && verify(5,cleared) && verify(9,cleared));
        c->GenerateMips(all);
        c->CopyResource(stage,image);
        test("generate",verify(5,[](UINT x){return pixel(2*x,0,1)+8;}) &&
            verify(11,[](UINT){return pixel(0,0,2)+56;}));
        const UINT patch[]={3,4,5};
        D3D11_BOX box={1,0,0,4,1,1};
        c->UpdateSubresource(image,8,&box,patch,0,0);
        c->CopySubresourceRegion(stage,4,3,0,0,image,8,&box);
        test("box",verify(4,[&](UINT x){return x>=3 && x<6 ? patch[x-3] : pixel(x,0,1);}));
    }
    if (first) first->Release();
    if (all) all->Release();
    if (rt) rt->Release();
    if (stage) stage->Release();
    test("output_release",image->Release()==0);
    t={8,1,2,DXGI_FORMAT_D16_UNORM,D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
    if (!test("depth",d->CreateTexture1D(&t,nullptr,&image)==S_OK && image)) return;
    ID3D11DepthStencilView *depth=nullptr;
    if (test("dsv",d->CreateDepthStencilView(image,nullptr,&depth)==S_OK && depth)) {
        D3D11_DEPTH_STENCIL_VIEW_DESC z={};
        depth->GetDesc(&z);
        test("depth_range",z.ViewDimension==D3D11_DSV_DIMENSION_TEXTURE1DARRAY &&
            z.Texture1DArray.ArraySize==2 && !z.Flags);
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,0.5f,0);
        depth->Release();
    }
    test("depth_release",image->Release()==0);
}

static void ten(ID3D10Device *d) {
    const TargetChecks check{"ten_line_"};
    D3D10_SUBRESOURCE_DATA init[12];
    fill(init);
    D3D10_TEXTURE1D_DESC t={8,4,3,format,D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE};
    ID3D10Texture1D *image=nullptr,*stage=nullptr,*alias=nullptr;
    if (!check("create",d->CreateTexture1D(&t,init,&image)==S_OK && image)) return;
    D3D10_RESOURCE_DIMENSION kind={};
    image->GetType(&kind);
    image->GetDesc(&t);
    check("identity",kind==D3D10_RESOURCE_DIMENSION_TEXTURE1D && t.MipLevels==4 && t.ArraySize==3 &&
        image->QueryInterface(__uuidof(ID3D10Texture1D),(void**)&alias)==S_OK && alias==image);
    if (alias) alias->Release();
    ID3D10ShaderResourceView *view=nullptr;
    if (check("view",d->CreateShaderResourceView(image,nullptr,&view)==S_OK && view)) {
        D3D10_SHADER_RESOURCE_VIEW_DESC s={};
        view->GetDesc(&s);
        check("desc",s.ViewDimension==D3D10_SRV_DIMENSION_TEXTURE1DARRAY &&
              s.Texture1DArray.ArraySize==3 && s.Texture1DArray.MipLevels==4);
        view->Release();
    }
    t={8,0,3,format,D3D10_USAGE_STAGING,0,D3D10_CPU_ACCESS_READ};
    if (check("stage",d->CreateTexture1D(&t,nullptr,&stage)==S_OK && stage)) {
        d->CopyResource(stage,image);
        struct { void *p; volatile UINT guard; } map={nullptr,0x76543210};
        if (check("map",stage->Map(9,D3D10_MAP_READ,0,&map.p)==S_OK)) {
            check("pointer",map.guard==0x76543210 && map.p && ((UINT*)map.p)[3]==pixel(3,1,2));
            stage->Unmap(9);
        }
        stage->Release();
    }
    check("release",image->Release()==0);
}
}
