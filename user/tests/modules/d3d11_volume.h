namespace volume {
static_assert(sizeof(D3D11_TEXTURE3D_DESC)==36 && offsetof(D3D11_TEXTURE3D_DESC,Depth)==8);
static_assert(sizeof(D3D10_TEXTURE3D_DESC)==36 && offsetof(D3D10_TEXTURE3D_DESC,Usage)==20);
static_assert(sizeof(D3D10_MAPPED_TEXTURE3D)==sizeof(void *)+8 && offsetof(D3D10_MAPPED_TEXTURE3D,DepthPitch)==sizeof(void *)+4);
static_assert(sizeof(D3D11_TEX3D_SRV)==8 && offsetof(D3D11_SHADER_RESOURCE_VIEW_DESC,Texture3D)==8);
static_assert(sizeof(D3D11_TEX3D_RTV)==12 && offsetof(D3D11_RENDER_TARGET_VIEW_DESC,Texture3D)==8);
static_assert(sizeof(D3D10_TEX3D_RTV)==12 && offsetof(D3D10_RENDER_TARGET_VIEW_DESC,Texture3D)==8);
static const TargetChecks test{"volume_"};
static const DXGI_FORMAT format=DXGI_FORMAT_R8G8B8A8_UNORM;

static UINT pixel(UINT x,UINT y,UINT z,UINT mip) {
    return 0xff000000 | ((24+24*z)<<16) | ((20+60*mip+16*y)<<8) | (16+32*x);
}

template<class Data>
static void fill(Data (&init)[4]) {
    // Both pitches include padding. The final two levels shrink only in Z.
    static UINT pixels[4][8][3][5];
    for (UINT i=0;i<4;i++) {
        for (UINT z=0;z<(8u>>i);z++) for (UINT y=0;y<2;y++) for (UINT x=0;x<4;x++)
            pixels[i][z][y][x]=pixel(x,y,z,i);
        init[i]={pixels[i],20,60};
    }
}

static ID3D11Texture3D *make(ID3D11Device *d) {
    D3D11_SUBRESOURCE_DATA init[4];
    fill(init);
    D3D11_TEXTURE3D_DESC t={4,2,8,4,format,D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture3D *image=nullptr;
    return d->CreateTexture3D(&t,init,&image)==S_OK ? image : nullptr;
}

template<class Mapped>
static UINT at(const Mapped &m,UINT x,UINT y,UINT z) {
    return *(const UINT*)((const BYTE*)m.pData+z*m.DepthPitch+y*m.RowPitch+4*x);
}

static void transfers(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Texture3D *image) {
    D3D11_TEXTURE3D_DESC t={4,2,8,0,format,D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Texture3D *stage=nullptr;
    if (!test("staging",d->CreateTexture3D(&t,nullptr,&stage)==S_OK && stage)) return;
    stage->GetDesc(&t);
    test("chain",t.MipLevels==4 && t.Depth==8);
    c->CopyResource(stage,image);
    bool same=true;
    for (UINT i=0;i<4;i++) {
        D3D11_MAPPED_SUBRESOURCE map={};
        if (c->Map(stage,i,D3D11_MAP_READ,0,&map)!=S_OK) {same=false;break;}
        UINT w=i<2 ? 4u>>i : 1, h=i ? 1 : 2;
        if (!map.pData || map.RowPitch<w*4 || map.DepthPitch<map.RowPitch*h) same=false;
        if (same) for (UINT z=0;z<(8u>>i);z++) for (UINT y=0;y<h;y++) for (UINT x=0;x<w;x++)
            same &= at(map,x,y,z)==pixel(x,y,z,i);
        c->Unmap(stage,i);
    }
    test("readback",same);
    const UINT patch[]={1,2,0,3,4,0,0,0,5,6,0,7,8};
    D3D11_BOX box={1,0,3,3,2,5};
    c->UpdateSubresource(image,0,&box,patch,12,32);
    c->CopySubresourceRegion(stage,0,2,0,5,image,0,&box);
    D3D11_MAPPED_SUBRESOURCE m={};
    if (test("map",c->Map(stage,0,D3D11_MAP_READ,0,&m)==S_OK)) {
        bool copied=true;
        for (UINT z=0;z<8;z++) for (UINT y=0;y<2;y++) for (UINT x=0;x<4;x++) {
            UINT expected=x>=2 && z>=5 && z<7 ? patch[(z-5)*8+y*3+x-2] : pixel(x,y,z,0);
            copied &= at(m,x,y,z)==expected;
        }
        test("box",copied);
        c->Unmap(stage,0);
    }
    test("stage_release",stage->Release()==0);
}

static void outputs(ID3D11Device *d,ID3D11DeviceContext *c) {
    D3D11_SUBRESOURCE_DATA init[4];
    fill(init);
    D3D11_TEXTURE3D_DESC t={4,2,8,4,format,D3D11_USAGE_DEFAULT,
        D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,0,D3D11_RESOURCE_MISC_GENERATE_MIPS};
    ID3D11Texture3D *image=nullptr,*stage=nullptr;
    if (!test("output",d->CreateTexture3D(&t,init,&image)==S_OK && image)) return;
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=t.MiscFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    bool ok=test("output_stage",d->CreateTexture3D(&t,nullptr,&stage)==S_OK && stage);
    ID3D11RenderTargetView *base=nullptr,*part=nullptr,*bad=(ID3D11RenderTargetView*)1;
    D3D11_RENDER_TARGET_VIEW_DESC v={format,D3D11_RTV_DIMENSION_TEXTURE2D};
    test("rtv_dimension",d->CreateRenderTargetView(image,&v,nullptr)==E_INVALIDARG);
    v.ViewDimension=D3D11_RTV_DIMENSION_TEXTURE3D;
    v.Texture3D={1,2,3};
    test("rtv_overrun",d->CreateRenderTargetView(image,&v,&bad)==E_INVALIDARG && !bad);
    v.Texture3D={4,0,1};
    test("rtv_mip",d->CreateRenderTargetView(image,&v,nullptr)==E_INVALIDARG);
    v.Texture3D={1,2,~0u};
    test("rtv_validate",d->CreateRenderTargetView(image,&v,nullptr)==S_FALSE);
    ok &= test("rtv",d->CreateRenderTargetView(image,nullptr,&base)==S_OK && base &&
        d->CreateRenderTargetView(image,&v,&part)==S_OK && part);
    D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE3D};
    s.Texture3D={0,1};
    ID3D11ShaderResourceView *first=nullptr,*chain=nullptr,*prefix=nullptr;
    ok &= test("rtv_inputs",d->CreateShaderResourceView(image,&s,&first)==S_OK && first &&
        d->CreateShaderResourceView(image,nullptr,&chain)==S_OK && chain);
    s.Texture3D={0,3};
    ok &= test("rtv_prefix",d->CreateShaderResourceView(image,&s,&prefix)==S_OK && prefix);
    if (ok) {
        base->GetDesc(&v);
        test("rtv_default",v.ViewDimension==D3D11_RTV_DIMENSION_TEXTURE3D && v.Format==format &&
            v.Texture3D.MipSlice==0 && v.Texture3D.FirstWSlice==0 && v.Texture3D.WSize==8);
        part->GetDesc(&v);
        test("rtv_range",v.ViewDimension==D3D11_RTV_DIMENSION_TEXTURE3D &&
            v.Texture3D.MipSlice==1 && v.Texture3D.FirstWSlice==2 && v.Texture3D.WSize==2);
        ID3D11ShaderResourceView *inputs[]={first,chain},*got[2]={},*none[2]={};
        c->PSSetShaderResources(5,2,inputs);
        c->OMSetRenderTargets(1,&part,nullptr);
        c->PSGetShaderResources(5,2,got);
        test("rtv_hazard",got[0]==first && !got[1]);
        for (auto view:got) if (view) view->Release();
        c->PSSetShaderResources(5,2,none);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        const float red[]={1,0,0,1};
        c->ClearRenderTargetView(part,red);
        c->CopyResource(stage,image);
        auto verify=[&](UINT mip,auto expected) {
            D3D11_MAPPED_SUBRESOURCE m={};
            if (c->Map(stage,mip,D3D11_MAP_READ,0,&m)!=S_OK) return false;
            bool same=true;
            for (UINT z=0;z<(8u>>mip);++z) for (UINT y=0;y<(mip ? 1u : 2u);++y)
                for (UINT x=0;x<(mip<2 ? 4u>>mip : 1u);++x)
                    same &= at(m,x,y,z)==expected(x,y,z);
            c->Unmap(stage,mip);
            return same;
        };
        test("rtv_clear",verify(1,[](UINT x,UINT y,UINT z){return z<2 ? pixel(x,y,z,1) : 0xff0000ffu;}));
        c->GenerateMips(prefix);
        c->CopyResource(stage,image);
        test("rtv_generate",verify(2,[](UINT,UINT,UINT z){return z ? 0xff9c1c40u : 0xff3c1c40u;}));
        test("rtv_hidden",verify(0,[](UINT x,UINT y,UINT z){return pixel(x,y,z,0);}) &&
            verify(3,[](UINT,UINT,UINT){return pixel(0,0,0,3);}));
        c->GenerateMips(chain);
        c->CopyResource(stage,image);
        test("rtv_box_filter",verify(1,[](UINT x,UINT,UINT z){
            return 0xff000000u|((36+48*z)<<16)|(28<<8)|(32+64*x);
        }));
        test("rtv_last",verify(3,[](UINT,UINT,UINT){return 0xff6c1c40u;}));
    }
    if (prefix) prefix->Release();
    if (first) first->Release();
    if (chain) chain->Release();
    if (part) part->Release();
    if (base) base->Release();
    if (stage) stage->Release();
    test("rtv_release",image->Release()==0);
}

template<class Draw>
static void run(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11SamplerState *point,
                ID3D11SamplerState *linear,Draw draw) {
    UINT flags=0;
    const UINT caps=D3D11_FORMAT_SUPPORT_TEXTURE3D|D3D11_FORMAT_SUPPORT_RENDER_TARGET|
                    D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
    test("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&caps)==caps);
    D3D11_TEXTURE3D_DESC t={4,2,0,1,format,D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture3D *bad=(ID3D11Texture3D*)1;
    test("zero",d->CreateTexture3D(&t,nullptr,&bad)==E_INVALIDARG && !bad);
    t.Depth=8;
    t.MipLevels=5;
    test("too_many",d->CreateTexture3D(&t,nullptr,nullptr)==E_INVALIDARG);
    t.MipLevels=4;
    test("validate",d->CreateTexture3D(&t,nullptr,nullptr)==S_FALSE);
    auto image=make(d);
    if (!test("create",image!=nullptr)) return;
    D3D11_RESOURCE_DIMENSION kind={};
    image->GetType(&kind);
    image->GetDesc(&t);
    ID3D11Texture3D *alias=nullptr;
    test("identity",kind==D3D11_RESOURCE_DIMENSION_TEXTURE3D && t.Depth==8 && t.MipLevels==4 &&
        image->QueryInterface(__uuidof(ID3D11Texture3D),(void**)&alias)==S_OK && alias==image);
    if (alias) alias->Release();
    ID3D11ShaderResourceView *full=nullptr,*tail=nullptr;
    D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURE2D};
    s.Texture2D={0,1};
    test("wrong_dimension",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s.ViewDimension=D3D11_SRV_DIMENSION_TEXTURE3D;
    s.Texture3D={3,2};
    test("bad_mips",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s.Texture3D={1,~0u};
    bool ok=test("views",d->CreateShaderResourceView(image,nullptr,&full)==S_OK && full &&
        d->CreateShaderResourceView(image,&s,&tail)==S_OK && tail);
    ID3D11PixelShader *load=nullptr,*level=nullptr,*grad=nullptr,*automatic=nullptr;
    ok &= test("shaders",d->CreatePixelShader(volumeLoad40_code,sizeof(volumeLoad40_code),nullptr,&load)==S_OK && load &&
        d->CreatePixelShader(volumeLevel40_code,sizeof(volumeLevel40_code),nullptr,&level)==S_OK && level &&
        d->CreatePixelShader(volumeGrad40_code,sizeof(volumeGrad40_code),nullptr,&grad)==S_OK && grad &&
        d->CreatePixelShader(volumeAuto40_code,sizeof(volumeAuto40_code),nullptr,&automatic)==S_OK && automatic);
    if (ok) {
        full->GetDesc(&s);
        test("default",s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURE3D && s.Texture3D.MipLevels==4);
        tail->GetDesc(&s);
        test("tail",s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURE3D && s.Texture3D.MostDetailedMip==1 &&
             s.Texture3D.MipLevels==3);
        // Input is RGBA and the staging target is BGRA.
        auto p=draw(load,tail,point,3,1);
        test("load",p && p[0]==0xff105048 && p[1]==0xff305048 && p[2]==0);
        p=draw(level,full,linear,1,1);
        test("linear",p && p[0]==0xff401c6c);
        p=draw(grad,full,point,1,1);
        test("grad",p && p[0]==0xff105030);
        p=draw(automatic,full,point,4,2);
        bool autoMip=p!=nullptr;
        for (UINT i=0;p && i<8;i++) autoMip &= p[i]==0xff105018+24*(i%4);
        test("implicit",autoMip);
        ID3D11ShaderResourceView *none=nullptr;
        c->PSSetShaderResources(2,1,&none);
    }
    transfers(d,c,image);
    if (automatic) automatic->Release();
    if (grad) grad->Release();
    if (level) level->Release();
    if (load) load->Release();
    if (tail) tail->Release();
    if (full) full->Release();
    test("release",image->Release()==0);
    outputs(d,c);
}

static void ten(ID3D10Device *d) {
    const TargetChecks check{"ten_volume_"};
    D3D10_SUBRESOURCE_DATA init[4];
    fill(init);
    D3D10_TEXTURE3D_DESC t={4,2,8,4,format,D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE};
    ID3D10Texture3D *image=nullptr,*stage=nullptr;
    ID3D10ShaderResourceView *view=nullptr;
    if (!check("create",d->CreateTexture3D(&t,init,&image)==S_OK && image)) return;
    if (check("view",d->CreateShaderResourceView(image,nullptr,&view)==S_OK && view)) {
        D3D10_SHADER_RESOURCE_VIEW_DESC s={};
        view->GetDesc(&s);
        check("desc",s.ViewDimension==D3D10_SRV_DIMENSION_TEXTURE3D && s.Texture3D.MipLevels==4);
        view->Release();
    }
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    if (check("stage",d->CreateTexture3D(&t,nullptr,&stage)==S_OK && stage)) {
        d->CopyResource(stage,image);
        D3D10_MAPPED_TEXTURE3D m={};
        if (check("map",stage->Map(1,D3D10_MAP_READ,0,&m)==S_OK)) {
            check("depth_pitch",m.DepthPitch>=8 && at(m,1,0,3)==pixel(1,0,3,1));
            stage->Unmap(1);
        }
        stage->Release();
    }
    check("release",image->Release()==0);
    t={3,1,4,1,DXGI_FORMAT_R8_UNORM,D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    const BYTE data[]={1,2,3,4,5,6,7,8,9,10,11,12};
    D3D10_SUBRESOURCE_DATA bytes={data,3,3};
    if (!check("r8",d->CreateTexture3D(&t,&bytes,&image)==S_OK && image)) return;
    D3D10_RENDER_TARGET_VIEW_DESC desc={t.Format,D3D10_RTV_DIMENSION_TEXTURE3D};
    desc.Texture3D={0,1,2};
    ID3D10RenderTargetView *rt=nullptr;
    if (check("rtv",d->CreateRenderTargetView(image,&desc,&rt)==S_OK && rt)) {
        desc={};
        rt->GetDesc(&desc);
        check("rtv_desc",desc.ViewDimension==D3D10_RTV_DIMENSION_TEXTURE3D &&
            desc.Texture3D.FirstWSlice==1 && desc.Texture3D.WSize==2);
        const float white[]={1,1,1,1};
        d->ClearRenderTargetView(rt,white);
        rt->Release();
        t.Usage=D3D10_USAGE_STAGING;
        t.BindFlags=0;
        t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
        if (check("r8_stage",d->CreateTexture3D(&t,nullptr,&stage)==S_OK && stage)) {
            d->CopyResource(stage,image);
            D3D10_MAPPED_TEXTURE3D m={};
            if (check("r8_map",stage->Map(0,D3D10_MAP_READ,0,&m)==S_OK)) {
                bool same=true;
                for (UINT z=0;z<4;z++) for (UINT x=0;x<3;x++)
                    same &= ((BYTE*)m.pData)[z*m.DepthPitch+x]==(z==1 || z==2 ? 255 : data[3*z+x]);
                check("r8_planes",same);
                stage->Unmap(0);
            }
            stage->Release();
        }
    }
    check("r8_release",image->Release()==0);
}

// Reuse the image probe's linear sampler and structured output range.
static void compute(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst) {
    auto image=make(d);
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11ComputeShader *cs=nullptr;
    if (test("cs",image && d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv &&
        d->CreateComputeShader(volumeRead40_code,sizeof(volumeRead40_code),nullptr,&cs)==S_OK && cs)) {
        c->CSSetShaderResources(2,1,&srv);
        c->CSSetShader(cs,nullptr,0);
        c->Dispatch(1,1,1);
        c->CopyResource(read,dst);
        D3D11_MAPPED_SUBRESOURCE m={};
        if (test("cs_map",c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK)) {
            const UINT expected[][4]={{2,1,4,4},{48,80,72,255},{16,80,48,255}};
            auto p=(Record*)m.pData;
            bool same=true;
            for (UINT i=0;i<3;i++) for (UINT j=0;j<4;j++) same &= p[i+1].v[j]==expected[i][j];
            test("cs_data",same);
            c->Unmap(read,0);
        }
        ID3D11ShaderResourceView *none=nullptr;
        c->CSSetShaderResources(2,1,&none);
    }
    if (cs) cs->Release();
    if (srv) srv->Release();
    if (image) image->Release();
}
}
