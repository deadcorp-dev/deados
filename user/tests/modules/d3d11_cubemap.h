namespace cubemap {
static_assert(sizeof(D3D11_TEXCUBE_SRV)==8 && offsetof(D3D11_SHADER_RESOURCE_VIEW_DESC,TextureCube)==8);
static_assert(sizeof(D3D11_TEXCUBE_ARRAY_SRV)==16 && offsetof(D3D11_TEXCUBE_ARRAY_SRV,First2DArrayFace)==8);
static_assert(sizeof(D3D10_TEXCUBE_ARRAY_SRV1)==16 && offsetof(D3D10_TEXCUBE_ARRAY_SRV1,NumCubes)==12);
static const TargetChecks test{"cubemap_"};
static const TargetChecks arrays{"cubes_"};
static const DXGI_FORMAT format=DXGI_FORMAT_B8G8R8A8_UNORM;

// Red identifies the face, green the mip and column, blue the cube and row.
static UINT color(UINT face,UINT mip,UINT x,UINT y) {
    return 0xff000000 | ((24+36*(face%6))<<16) | ((12+72*mip+12*x)<<8) | (24+60*(face/6)+24*y);
}

template<class Data,SIZE_T N>
static void fill(Data (&init)[N]) {
    static_assert(N==18 || N==54);
    static UINT pixels[N][4][4];
    for (UINT face=0;face<N/3;++face) for (UINT mip=0;mip<3;++mip) {
        UINT i=face*3+mip;
        for (UINT y=0;y<(4u>>mip);++y) for (UINT x=0;x<(4u>>mip);++x)
            pixels[i][y][x]=color(face,mip,x,y);
        init[i]={pixels[i],16};
    }
}

static D3D11_TEXTURE2D_DESC desc() {
    return {4,4,3,6,format,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,
            0,D3D11_RESOURCE_MISC_TEXTURECUBE};
}

static ID3D11Texture2D *make(ID3D11Device *d,bool array=false) {
    D3D11_SUBRESOURCE_DATA init[54];
    fill(init);
    auto t=desc();
    if (array) t.ArraySize=18;
    ID3D11Texture2D *image=nullptr;
    return d->CreateTexture2D(&t,init,&image)==S_OK ? image : nullptr;
}

static bool describes(ID3D11ShaderResourceView *view,UINT first,UINT count) {
    D3D11_SHADER_RESOURCE_VIEW_DESC s={};
    view->GetDesc(&s);
    return s.Format==format && s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURECUBE &&
           s.TextureCube.MostDetailedMip==first && s.TextureCube.MipLevels==count;
}

static D3D11_SHADER_RESOURCE_VIEW_DESC arrayView(UINT first,UINT count,UINT mip=0,UINT levels=~0u) {
    D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURECUBEARRAY};
    s.TextureCubeArray={mip,levels,first,count};
    return s;
}

static bool matches(ID3D11ShaderResourceView *srv,UINT first,UINT count,UINT mip=0,UINT levels=3) {
    D3D11_SHADER_RESOURCE_VIEW_DESC s={};
    srv->GetDesc(&s);
    auto a=s.TextureCubeArray;
    return s.Format==format && s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURECUBEARRAY &&
        a.First2DArrayFace==first && a.NumCubes==count && a.MostDetailedMip==mip && a.MipLevels==levels;
}

template<class Draw>
static void arrayDraw(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Texture2D *single,
                      ID3D11RenderTargetView *rt,ID3D11SamplerState *point,ID3D11SamplerState *linear,
                      Draw draw) {
    auto t=desc();
    // Build 26100 WARP preserves extra faces in the allocation, but
    // includes only complete groups of six in the default shader view.
    for (UINT n=11;n<=17;n+=6) {
        t.ArraySize=n;
        ID3D11Texture2D *extra=nullptr;
        ID3D11ShaderResourceView *srv=nullptr;
        if (arrays("extra",d->CreateTexture2D(&t,nullptr,&extra)==S_OK && extra)) {
            D3D11_TEXTURE2D_DESC got={};
            extra->GetDesc(&got);
            arrays("whole",got.ArraySize==n && d->CreateShaderResourceView(extra,nullptr,&srv)==S_OK &&
                   srv && (n==11 ? describes(srv,0,3) : matches(srv,0,2)));
            auto last=arrayView(n-6,1);
            arrays("last",d->CreateShaderResourceView(extra,&last,nullptr)==S_FALSE);
        }
        if (srv) srv->Release();
        if (extra) extra->Release();
    }
    auto image=make(d,true);
    if (!arrays("create",image!=nullptr)) return;
    image->GetDesc(&t);
    arrays("desc",t.ArraySize==18 && t.MiscFlags==D3D11_RESOURCE_MISC_TEXTURECUBE && t.MipLevels==3);
    ID3D11ShaderResourceView *full=nullptr,*tail=nullptr,*shifted=nullptr,*one=nullptr,*first=nullptr;
    auto s=arrayView(0,1);
    arrays("single",d->CreateShaderResourceView(single,&s,&one)==S_OK && one && matches(one,0,1));
    bool ok=arrays("default",d->CreateShaderResourceView(image,nullptr,&full)==S_OK && full && matches(full,0,3));
    s=arrayView(6,~0u,1);
    ok &= arrays("tail",d->CreateShaderResourceView(image,&s,&tail)==S_OK && tail && matches(tail,6,2,1,2));
    s=arrayView(1,~0u);
    ok &= arrays("shifted",d->CreateShaderResourceView(image,&s,&shifted)==S_OK && shifted && matches(shifted,1,2));
    s=arrayView(6,0);
    arrays("empty",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s=arrayView(6,3);
    arrays("past_end",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s=arrayView(12,1,2,2);
    arrays("bad_mips",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s.ViewDimension=D3D11_SRV_DIMENSION_TEXTURECUBE;
    s.TextureCube={0,3};
    ok &= arrays("first",d->CreateShaderResourceView(image,&s,&first)==S_OK && first && describes(first,0,3));
    ID3D11RenderTargetView *face=nullptr;
    if (ok && arrays("rtv",array_targets::target(d,image,{1,12,1},&face)==S_OK && face)) {
        ID3D11ShaderResourceView *views[]={full,tail,shifted,first},*got[4]={};
        c->PSSetShaderResources(0,4,views);
        c->OMSetRenderTargets(1,&face,nullptr);
        c->PSGetShaderResources(0,4,got);
        arrays("overlap",!got[0] && !got[1] && !got[2] && got[3]==first);
        for (auto v:got) if (v) v->Release();
        c->OMSetRenderTargets(1,&rt,nullptr);
    }
    if (face) face->Release();

    static const float rays[24][4]={
        {4,3,-3,-5},{-4,3,3,0.5f},{3,4,-3,0.75f},{3,-4,3,1},{3,3,4,1.5f},{-3,3,-4,100},
        {1,.25f,1,1},{1,1,1,2}
    };
    auto cb=make_buffer(d,rays,sizeof(rays),D3D11_BIND_CONSTANT_BUFFER);
    ID3D11PixelShader *level=nullptr,*grad=nullptr,*automatic=nullptr;
    ok &= arrays("shaders",cb &&
        d->CreatePixelShader(cubeArrayLevel_code,sizeof(cubeArrayLevel_code),nullptr,&level)==S_OK && level &&
        d->CreatePixelShader(cubeArrayGrad_code,sizeof(cubeArrayGrad_code),nullptr,&grad)==S_OK && grad &&
        d->CreatePixelShader(cubeArrayAuto_code,sizeof(cubeArrayAuto_code),nullptr,&automatic)==S_OK && automatic);
    if (ok) {
        c->PSSetConstantBuffers(1,1,&cb);
        auto p=draw(level,full,point,6,1);
        const UINT index[]={0,0,1,1,2,2};
        bool same=p!=nullptr;
        for (UINT i=0;p && i<6;++i) same &= p[i]==color(6*index[i]+i,0,3,0);
        arrays("index",same);
        p=draw(level,tail,point,6,1);
        same=p!=nullptr;
        for (UINT i=0;p && i<6;++i) same &= p[i]==color((i<2?6:12)+i,1,1,0);
        arrays("relative",same);
        p=draw(level,shifted,point,6,1);
        same=p!=nullptr;
        for (UINT i=0;p && i<6;++i) same &= p[i]==color((i<2?1:7)+i,0,3,0);
        arrays("shifted_pixels",same);
        p=draw(level,full,linear,8,1);
        arrays("edge",p && p[6]==0xff601e6c);
        arrays("corner",p && p[7]==0xff6024a8);
        p=draw(grad,full,point,1,1);
        arrays("grad",p && p[0]==color(6,1,1,0));
        p=draw(automatic,full,point,2,2);
        same=p!=nullptr;
        for (UINT i=0;p && i<4;++i) same &= p[i]==color(12*(i%2),0,1+i%2,1+i/2);
        arrays("implicit",same);
    }
    ID3D11ShaderResourceView *none[4]={};
    c->PSSetShaderResources(0,4,none);
    if (automatic) automatic->Release();
    if (grad) grad->Release();
    if (level) level->Release();
    if (cb) cb->Release();
    if (first) first->Release();
    if (one) one->Release();
    if (shifted) shifted->Release();
    if (tail) tail->Release();
    if (full) full->Release();
    arrays("release",image->Release()==0);
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c) {
    UINT flags=0;
    test("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&D3D11_FORMAT_SUPPORT_TEXTURECUBE));
    test("bc_caps",d->CheckFormatSupport(DXGI_FORMAT_BC1_UNORM,&flags)==S_OK &&
         (flags&D3D11_FORMAT_SUPPORT_TEXTURECUBE));
    auto t=desc();
    t.Width=8;
    test("non_square",d->CreateTexture2D(&t,nullptr,nullptr)==E_INVALIDARG);
    t=desc();
    t.ArraySize=5;
    test("missing_face",d->CreateTexture2D(&t,nullptr,nullptr)==E_INVALIDARG);
    t=desc();
    t.MipLevels=1;
    t.SampleDesc.Count=4;
    test("msaa",d->CreateTexture2D(&t,nullptr,nullptr)==E_INVALIDARG);
    t=desc();
    t.MiscFlags=0;
    D3D11_SHADER_RESOURCE_VIEW_DESC s={format,D3D11_SRV_DIMENSION_TEXTURECUBE};
    s.TextureCube={1,~0u};
    ID3D11Texture2D *plain=nullptr;
    test("plain_array",d->CreateTexture2D(&t,nullptr,&plain)==S_OK && plain &&
         d->CreateShaderResourceView(plain,&s,nullptr)==E_INVALIDARG);
    if (plain) plain->Release();
    ID3D11Texture2D *image=make(d);
    if (!test("create",image!=nullptr)) return;
    image->GetDesc(&t);
    test("desc",t.MiscFlags==D3D11_RESOURCE_MISC_TEXTURECUBE && t.ArraySize==6 && t.MipLevels==3);
    ID3D11ShaderResourceView *full=nullptr,*tail=nullptr,*faces=nullptr;
    bool ok=test("default",d->CreateShaderResourceView(image,nullptr,&full)==S_OK && full && describes(full,0,3));
    ok &= test("partial",d->CreateShaderResourceView(image,&s,&tail)==S_OK && tail && describes(tail,1,2));
    s.TextureCube={2,2};
    test("bad_mips",d->CreateShaderResourceView(image,&s,nullptr)==E_INVALIDARG);
    s.ViewDimension=D3D11_SRV_DIMENSION_TEXTURE2D;
    s.Texture2D={0,1};
    test("flat",d->CreateShaderResourceView(image,&s,nullptr)==S_FALSE);
    ok &= test("faces",array2d::view(d,image,{0,3,1,3},&faces)==S_OK && faces &&
               array2d::describes(faces,{0,3,1,3}));
    ID3D11RenderTargetView *face=nullptr;
    if (ok && test("rtv",array_targets::target(d,image,{0,5,1},&face)==S_OK && face)) {
        ID3D11ShaderResourceView *views[]={full,tail,faces},*got[3]={};
        c->PSSetShaderResources(0,3,views);
        c->OMSetRenderTargets(1,&face,nullptr);
        c->PSGetShaderResources(0,3,got);
        test("overlap",!got[0] && got[1]==tail && got[2]==faces);
        for (auto v:got) if (v) v->Release();
        c->ClearState();
    }
    if (face) face->Release();
    if (faces) faces->Release();

    // The first six rays all reach (3,0) in face coordinates. Test both
    // major-axis ties, spill across two rotated edges and a three-face corner.
    static const float rays[24][4]={
        {4,3,-3},{-4,3,3},{3,4,-3},{3,-4,3},{3,3,4},{-3,3,-4},
        {1,0,0,2},{-1,0,0,2},{0,1,0,2},{0,-1,0,2},{0,0,1,2},{0,0,-1,2},
        {1,.25f,1},{1,1,-.25f},{1,1,1,2},{-1,-1,-1,2}
    };
    ID3D11Buffer *cb=make_buffer(d,rays,sizeof(rays),D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Texture2D *out=nullptr,*read=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *level=nullptr,*grad=nullptr,*automatic=nullptr;
    ID3D11SamplerState *point=nullptr,*linear=nullptr;
    D3D11_SAMPLER_DESC sd={D3D11_FILTER_MIN_MAG_MIP_POINT,D3D11_TEXTURE_ADDRESS_BORDER,
        D3D11_TEXTURE_ADDRESS_BORDER,D3D11_TEXTURE_ADDRESS_BORDER,0,1,D3D11_COMPARISON_NEVER};
    sd.MaxLOD=D3D11_FLOAT32_MAX;
    ok &= test("point",d->CreateSamplerState(&sd,&point)==S_OK && point);
    sd.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    ok &= test("linear",d->CreateSamplerState(&sd,&linear)==S_OK && linear);
    t={16,2,1,1,format,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    ok &= test("output",cb && d->CreateTexture2D(&t,nullptr,&out)==S_OK && out &&
        d->CreateRenderTargetView(out,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= test("read",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
    ok &= test("shaders",d->CreateVertexShader(rgbUV40_code,sizeof(rgbUV40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(cubeLevel40_code,sizeof(cubeLevel40_code),nullptr,&level)==S_OK && level &&
        d->CreatePixelShader(cubeGrad40_code,sizeof(cubeGrad40_code),nullptr,&grad)==S_OK && grad &&
        d->CreatePixelShader(cubeAuto40_code,sizeof(cubeAuto40_code),nullptr,&automatic)==S_OK && automatic);
    if (ok) {
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->VSSetShader(vs,nullptr,0);
        c->PSSetConstantBuffers(1,1,&cb);
        c->OMSetRenderTargets(1,&rt,nullptr);
        auto draw=[&](ID3D11PixelShader *ps,ID3D11ShaderResourceView *view,ID3D11SamplerState *sampler,
                      UINT width,UINT height) {
            D3D11_VIEWPORT vp={0,0,float(width),float(height),0,1};
            c->RSSetViewports(1,&vp);
            c->PSSetShader(ps,nullptr,0);
            c->PSSetShaderResources(2,1,&view);
            c->PSSetSamplers(0,1,&sampler);
            const float clear[4]={};
            c->ClearRenderTargetView(rt,clear);
            c->Draw(4,0);
            c->CopyResource(read,out);
            D3D11_MAPPED_SUBRESOURCE map={};
            static UINT pixels[32];
            if (c->Map(read,0,D3D11_MAP_READ,0,&map)!=S_OK) return (UINT*)nullptr;
            for (UINT y=0;y<height;++y) for (UINT x=0;x<width;++x)
                pixels[y*width+x]=((UINT*)map.pData)[y*map.RowPitch/4+x];
            c->Unmap(read,0);
            return pixels;
        };
        auto p=draw(level,full,point,16,1);
        bool oriented=p!=nullptr,axes=oriented;
        for (UINT i=0;p && i<6;++i) {
            oriented &= p[i]==color(i,0,3,0);
            axes &= p[i+6]==color(i,2,0,0);
        }
        test("orientation",oriented);
        test("axes",axes);
        // D3D11.3 section 7.18.7 prefers Z then Y. Build 26100 WARP
        // selects X in both ties. Require the exact texel on either path.
        test("ties",p && ((p[12]==color(4,0,3,1) && p[13]==color(2,0,3,1)) ||
                          (p[12]==color(0,0,0,1) && p[13]==color(0,0,2,0))));
        p=draw(level,tail,point,6,1);
        bool mips=p!=nullptr;
        for (UINT i=0;p && i<6;++i) mips &= p[i]==color(i,1,1,0);
        test("relative",mips);
        p=draw(level,full,linear,16,1);
        test("edges",p && p[12]==0xff601e30 && p[13]==0xff3c2a24);
        test("corners",p && p[14]==color(2,2,0,0) && p[15]==color(3,2,0,0));
        p=draw(grad,full,point,1,1);
        test("grad",p && p[0]==color(0,1,1,0));
        p=draw(automatic,full,point,2,2);
        bool implicit=p!=nullptr;
        for (UINT i=0;p && i<4;++i) implicit &= p[i]==color(0,1,i%2,i/2);
        test("implicit",implicit);
        texture1d::run(d,c,point,linear,draw);
        volume::run(d,c,point,linear,draw);
        arrayDraw(d,c,image,rt,point,linear,draw);
        c->ClearState();
        texture1d::outputs(d,c);
    }
    if (linear) linear->Release();
    if (point) point->Release();
    if (automatic) automatic->Release();
    if (grad) grad->Release();
    if (level) level->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (read) read->Release();
    if (out) out->Release();
    if (cb) cb->Release();
    if (tail) tail->Release();
    if (full) full->Release();
    test("release",image->Release()==0);
}

// Reuse the image probe's linear sampler and structured output range.
static void compute(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst,bool array) {
    auto image=make(d,array);
    auto s=arrayView(6,2);
    auto check=array ? arrays : test;
    const BYTE *code=array ? cubeArrayRead_code : cubeRead40_code;
    SIZE_T length=array ? sizeof(cubeArrayRead_code) : sizeof(cubeRead40_code);
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11ComputeShader *cs=nullptr;
    if (check("cs",image && d->CreateShaderResourceView(image,array ? &s : nullptr,&srv)==S_OK && srv &&
            d->CreateComputeShader(code,length,nullptr,&cs)==S_OK && cs)) {
        c->CSSetShaderResources(2,1,&srv);
        c->CSSetShader(cs,nullptr,0);
        c->Dispatch(1,1,1);
        c->CopyResource(read,dst);
        D3D11_MAPPED_SUBRESOURCE map={};
        if (check("cs_map",c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK)) {
            auto p=(Record*)map.pData;
            const UINT single[][4]={{2,2,3,0},{204,96,48,255},{24,96,24,255}};
            const UINT multi[][4]={{2,2,2,3},{204,96,108,255},{24,96,144,255}};
            auto expected=array ? multi : single;
            bool same=true;
            for (UINT i=0;i<3;i++) for (UINT j=0;j<4;j++) same &= p[i+1].v[j]==expected[i][j];
            check("cs_data",same);
            c->Unmap(read,0);
        }
        ID3D11ShaderResourceView *none=nullptr;
        c->CSSetShaderResources(2,1,&none);
    }
    if (cs) cs->Release();
    if (srv) srv->Release();
    if (image) image->Release();
}

static void ten(ID3D10Device *d,bool newer) {
    const TargetChecks check{"ten_cubemap_"};
    // The D3D10.0 probe device does not opt into BGRA. Use the same
    // RGBA byte order for sampling and readback to preserve packed words.
    const DXGI_FORMAT format=DXGI_FORMAT_R8G8B8A8_UNORM;
    UINT flags=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&D3D10_FORMAT_SUPPORT_TEXTURECUBE));
    D3D10_SUBRESOURCE_DATA init[54];
    fill(init);
    D3D10_TEXTURE2D_DESC t={4,4,3,6,format,{1,0},D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE,
                            0,D3D10_RESOURCE_MISC_TEXTURECUBE};
    ID3D10Texture2D *image=nullptr,*out=nullptr,*read=nullptr;
    ID3D10ShaderResourceView *srv=nullptr;
    ID3D10RenderTargetView *rt=nullptr;
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    ID3D10SamplerState *sampler=nullptr;
    D3D10_SAMPLER_DESC sd={D3D10_FILTER_MIN_MAG_MIP_POINT,D3D10_TEXTURE_ADDRESS_WRAP,
        D3D10_TEXTURE_ADDRESS_WRAP,D3D10_TEXTURE_ADDRESS_WRAP,0,1,D3D10_COMPARISON_NEVER};
    sd.MaxLOD=D3D10_FLOAT32_MAX;
    bool ok=check("create",d->CreateTexture2D(&t,init,&image)==S_OK && image &&
        d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv);
    if (ok) {
        D3D10_SHADER_RESOURCE_VIEW_DESC s={};
        srv->GetDesc(&s);
        check("view",s.ViewDimension==D3D10_SRV_DIMENSION_TEXTURECUBE && s.TextureCube.MipLevels==3);
    }
    t={1,1,1,1,format,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    ok &= check("target",d->CreateTexture2D(&t,nullptr,&out)==S_OK && out &&
                d->CreateRenderTargetView(out,nullptr,&rt)==S_OK && rt);
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ok &= check("resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(rgbUV40_code,sizeof(rgbUV40_code),&vs)==S_OK && vs &&
        d->CreatePixelShader(cubeGrad40_code,sizeof(cubeGrad40_code),&ps)==S_OK && ps &&
        d->CreateSamplerState(&sd,&sampler)==S_OK && sampler);
    if (ok) {
        D3D10_VIEWPORT vp={0,0,1,1,0,1};
        auto draw=[&](ID3D10ShaderResourceView *src,ID3D10PixelShader *shader,UINT value) {
            d->RSSetViewports(1,&vp);
            d->VSSetShader(vs);
            d->PSSetShader(shader);
            d->PSSetSamplers(0,1,&sampler);
            d->PSSetShaderResources(2,1,&src);
            d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            d->OMSetRenderTargets(1,&rt,nullptr);
            d->Draw(4,0);
            d->ClearState();
            d->CopyResource(read,out);
            D3D10_MAPPED_TEXTURE2D map={};
            bool mapped=read->Map(0,D3D10_MAP_READ,0,&map)==S_OK;
            bool same=mapped && *(UINT*)map.pData==value;
            if (mapped) read->Unmap(0);
            return same;
        };
        check("draw",draw(srv,ps,color(0,1,1,0)));
        t={4,4,3,18,format,{1,0},D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE,
           0,D3D10_RESOURCE_MISC_TEXTURECUBE};
        ID3D10Texture2D *multi=nullptr;
        auto hr=d->CreateTexture2D(&t,init,&multi);
        if (!newer) {
            ::check("ten_cubes_level",hr==E_INVALIDARG && !multi);
        } else if (::check("ten1_cubes_create",hr==S_OK && multi)) {
            auto dev=static_cast<ID3D10Device1*>(d);
            ID3D10ShaderResourceView1 *view=nullptr;
            ID3D10PixelShader *grad=nullptr;
            D3D10_SHADER_RESOURCE_VIEW_DESC1 s={format,D3D10_1_SRV_DIMENSION_TEXTURECUBEARRAY};
            s.TextureCubeArray={0,~0u,6,~0u};
            if (::check("ten1_cubes_view",dev->CreateShaderResourceView1(multi,&s,&view)==S_OK && view)) {
                D3D10_SHADER_RESOURCE_VIEW_DESC1 a={};
                D3D10_SHADER_RESOURCE_VIEW_DESC b={};
                view->GetDesc1(&a);
                view->GetDesc(&b);
                ::check("ten1_cubes_desc",a.ViewDimension==s.ViewDimension && a.TextureCubeArray.MipLevels==3 &&
                        a.TextureCubeArray.First2DArrayFace==6 && a.TextureCubeArray.NumCubes==2 &&
                        UINT(b.ViewDimension)==UINT(a.ViewDimension));
                ::check("ten1_cubes_draw",d->CreatePixelShader(cubeArrayGrad_code,sizeof(cubeArrayGrad_code),
                        &grad)==S_OK && grad && draw(view,grad,color(12,1,1,0)));
            }
            if (grad) grad->Release();
            if (view) view->Release();
        }
        if (multi) ::check("ten1_cubes_release",multi->Release()==0);
    }
    if (sampler) sampler->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (read) read->Release();
    if (out) out->Release();
    if (srv) srv->Release();
    if (image) check("release",image->Release()==0);
}
}
