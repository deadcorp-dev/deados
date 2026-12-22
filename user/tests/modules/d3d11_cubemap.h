namespace cubemap {
static_assert(sizeof(D3D11_TEXCUBE_SRV)==8 && offsetof(D3D11_SHADER_RESOURCE_VIEW_DESC,TextureCube)==8);
static const TargetChecks test{"cubemap_"};
static const DXGI_FORMAT format=DXGI_FORMAT_B8G8R8A8_UNORM;

// Red identifies the face, green and blue identify its mip and texel.
static UINT color(UINT face,UINT mip,UINT x,UINT y) {
    return 0xff000000 | ((24+36*face)<<16) | ((12+72*mip+12*x)<<8) | (24+24*y);
}

template<class Data>
static void fill(Data (&init)[18]) {
    static UINT pixels[18][4][4];
    for (UINT face=0;face<6;++face) for (UINT mip=0;mip<3;++mip) {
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

static ID3D11Texture2D *make(ID3D11Device *d) {
    D3D11_SUBRESOURCE_DATA init[18];
    fill(init);
    auto t=desc();
    ID3D11Texture2D *image=nullptr;
    return d->CreateTexture2D(&t,init,&image)==S_OK ? image : nullptr;
}

static bool describes(ID3D11ShaderResourceView *view,UINT first,UINT count) {
    D3D11_SHADER_RESOURCE_VIEW_DESC s={};
    view->GetDesc(&s);
    return s.Format==format && s.ViewDimension==D3D11_SRV_DIMENSION_TEXTURECUBE &&
           s.TextureCube.MostDetailedMip==first && s.TextureCube.MipLevels==count;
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
        c->ClearState();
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
static void compute(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst) {
    auto image=make(d);
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11ComputeShader *cs=nullptr;
    if (test("cs",image && d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv &&
            d->CreateComputeShader(cubeRead40_code,sizeof(cubeRead40_code),nullptr,&cs)==S_OK && cs)) {
        c->CSSetShaderResources(2,1,&srv);
        c->CSSetShader(cs,nullptr,0);
        c->Dispatch(1,1,1);
        c->CopyResource(read,dst);
        D3D11_MAPPED_SUBRESOURCE map={};
        if (test("cs_map",c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK)) {
            auto p=(Record*)map.pData;
            const UINT expected[][4]={{2,2,3,0},{204,96,48,255},{24,96,24,255}};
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

static void ten(ID3D10Device *d) {
    const TargetChecks check{"ten_cubemap_"};
    // The D3D10.0 probe device does not opt into BGRA. Use the same
    // RGBA byte order for sampling and readback to preserve packed words.
    const DXGI_FORMAT format=DXGI_FORMAT_R8G8B8A8_UNORM;
    UINT flags=0;
    check("caps",d->CheckFormatSupport(format,&flags)==S_OK && (flags&D3D10_FORMAT_SUPPORT_TEXTURECUBE));
    D3D10_SUBRESOURCE_DATA init[18];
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
        d->RSSetViewports(1,&vp);
        d->VSSetShader(vs);
        d->PSSetShader(ps);
        d->PSSetSamplers(0,1,&sampler);
        d->PSSetShaderResources(2,1,&srv);
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        d->OMSetRenderTargets(1,&rt,nullptr);
        d->Draw(4,0);
        d->ClearState();
        d->CopyResource(read,out);
        D3D10_MAPPED_TEXTURE2D map={};
        bool mapped=read->Map(0,D3D10_MAP_READ,0,&map)==S_OK;
        check("draw",mapped && *(UINT*)map.pData==color(0,1,1,0));
        if (mapped) read->Unmap(0);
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
