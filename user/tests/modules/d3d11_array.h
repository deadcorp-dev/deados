// Slice-major storage with padded source rows. The middle view hides
// both ends of each axis, including two mips between successive slices.
namespace array2d {
static_assert(sizeof(D3D11_SHADER_RESOURCE_VIEW_DESC) == 24);
static_assert(offsetof(D3D11_SHADER_RESOURCE_VIEW_DESC, Texture2DArray) == 8);
static_assert(offsetof(D3D11_TEX2D_ARRAY_SRV, FirstArraySlice) == 8);
static UINT color(UINT slice, UINT mip, UINT x, UINT y) {
    return 0xff000000 | (32+40*slice+4*x)<<16 | (16+48*mip+6*y)<<8 | (32+24*slice+8*mip);
}

static ID3D11Texture2D *make(ID3D11Device *d, UINT bind = D3D11_BIND_SHADER_RESOURCE) {
    static UINT data[20][8][18];
    D3D11_SUBRESOURCE_DATA init[20];
    for (UINT s = 0; s < 5; ++s) for (UINT m = 0; m < 4; ++m) {
        UINT i = D3D11CalcSubresource(m,s,4);
        for (UINT y = 0; y < (8u>>m); ++y)
            for (UINT x = 0; x < (16u>>m); ++x) data[i][y][x] = color(s,m,x,y);
        init[i] = {data[i],sizeof(data[i][0])};
    }
    D3D11_TEXTURE2D_DESC t = {16,8,4,5,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             bind};
    ID3D11Texture2D *image = nullptr;
    return d->CreateTexture2D(&t,init,&image) == S_OK ? image : nullptr;
}

static HRESULT view(ID3D11Device *d, ID3D11Texture2D *image, D3D11_TEX2D_ARRAY_SRV range,
                    ID3D11ShaderResourceView **out) {
    D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_SRV_DIMENSION_TEXTURE2DARRAY};
    s.Texture2DArray = range;
    return d->CreateShaderResourceView(image,&s,out);
}

static bool describes(ID3D11ShaderResourceView *srv, D3D11_TEX2D_ARRAY_SRV range) {
    D3D11_SHADER_RESOURCE_VIEW_DESC s = {};
    srv->GetDesc(&s);
    auto a = s.Texture2DArray;
    return s.Format == DXGI_FORMAT_B8G8R8A8_UNORM && s.ViewDimension == D3D11_SRV_DIMENSION_TEXTURE2DARRAY
        && a.MostDetailedMip == range.MostDetailedMip && a.MipLevels == range.MipLevels
        && a.FirstArraySlice == range.FirstArraySlice && a.ArraySize == range.ArraySize;
}

static void copies(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *image) {
    D3D11_TEXTURE2D_DESC t = {};
    image->GetDesc(&t);
    check("array_shape", t.ArraySize == 5 && t.MipLevels == 4 && t.Width == 16 && t.Height == 8);
    t.Usage = D3D11_USAGE_STAGING;
    t.BindFlags = 0;
    t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    ID3D11Texture2D *dst = nullptr;
    if (!check("array_staging", d->CreateTexture2D(&t,nullptr,&dst) == S_OK && dst)) return;
    auto read = [&](UINT index, UINT slice, UINT mip, UINT first) {
        D3D11_MAPPED_SUBRESOURCE m = {};
        if (c->Map(dst,index,D3D11_MAP_READ,0,&m) != S_OK) return false;
        bool ok = m.RowPitch >= (16u>>mip)*4;
        for (UINT y = 0; ok && y < (8u>>mip); ++y) {
            auto row = (const UINT *)((const BYTE *)m.pData+y*m.RowPitch);
            for (UINT x = 0; x < (16u>>mip); ++x)
                if (row[x] != (x || y ? color(slice,mip,x,y) : first)) ok = false;
        }
        c->Unmap(dst,index);
        return ok;
    };
    c->CopyResource(dst,image);
    bool ok = true;
    for (UINT i = 0; i < 20; ++i) ok &= read(i,i/4,i%4,color(i/4,i%4,0,0));
    check("array_all_subresources", ok);
    UINT marker = 0xff4379a2;
    D3D11_BOX box = {0,0,0,1,1,1};
    c->UpdateSubresource(image,19,&box,&marker,4,0);
    c->CopySubresourceRegion(dst,3,0,0,0,image,19,nullptr);
    check("array_region", read(3,4,3,marker));
    check("array_adjacent", read(2,0,2,color(0,2,0,0)) && read(4,1,0,color(1,0,0,0)));
    dst->Release();
}

// Check slices inside and outside the view, distinct base colors,
// and the last 2x1 -> 1x1 reduction, where storage may include padding.
static void generate(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_TEXTURE2D_DESC t = {16,8,5,5,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,0,
                             D3D11_RESOURCE_MISC_GENERATE_MIPS};
    ID3D11Texture2D *image = nullptr, *read = nullptr;
    if (!check("array_generate_texture", d->CreateTexture2D(&t,nullptr,&image)==S_OK && image)) return;
    auto value = [](UINT s, UINT m) { return 0x40102030u + (s<<24) + (m<<16); };
    UINT pixels[8][16];
    for (UINT i=0; i<25; ++i) {
        for (UINT y=0; y<8; ++y) for (UINT x=0; x<16; ++x)
            pixels[y][x] = value(i/5,i%5) + (i%5==0 && x%2 ? 0x00080402 : 0);
        c->UpdateSubresource(image,i,nullptr,pixels,sizeof(pixels[0]),0);
    }
    t.Usage = D3D11_USAGE_STAGING;
    t.BindFlags = t.MiscFlags = 0;
    t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    if (check("array_generate_staging",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read)) {
        auto compare = [&](UINT count) {
            ID3D11ShaderResourceView *srv = nullptr;
            if (view(d,image,{0,5,0,count},&srv)!=S_OK || !srv) return false;
            c->GenerateMips(srv);
            srv->Release();
            c->CopyResource(read,image);
            bool ok = true;
            for (UINT i=0; i<25; ++i) {
                UINT s=i/5, m=i%5;
                D3D11_MAPPED_SUBRESOURCE map = {};
                if (c->Map(read,i,D3D11_MAP_READ,0,&map)!=S_OK) return false;
                for (UINT y=0; y<(m<4 ? 8u>>m : 1u); ++y) {
                    auto row = (const UINT *)((const BYTE *)map.pData+y*map.RowPitch);
                    for (UINT x=0; x<(16u>>m); ++x) {
                        UINT expected = value(s,m) + (m==0 && x%2 ? 0x00080402 : 0);
                        if (s<count && m>=1) expected = value(s,0)+0x00040201;
                        ok &= row[x]==expected;
                    }
                }
                c->Unmap(read,i);
            }
            return ok;
        };
        check("array_generate_guarded",compare(3));
        check("array_generate_tail",compare(5));
        read->Release();
    }
    image->Release();
}

template<class Draw>
static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11SamplerState *wrap, ID3D11SamplerState *smooth, Draw draw) {
    generate(d,c);
    auto image = make(d);
    if (!check("array_texture", image != nullptr)) return;
    copies(d,c,image);
    ID3D11ShaderResourceView *all = nullptr, *part = nullptr, *one = nullptr;
    bool ok = check("array_default", d->CreateShaderResourceView(image,nullptr,&all) == S_OK && all
                    && describes(all,{0,4,0,5}));
    ok &= check("array_view", view(d,image,{1,2,1,3},&part) == S_OK && part && describes(part,{1,2,1,3}));
    ok &= check("array_one", view(d,image,{2,~0u,4,1},&one) == S_OK && one && describes(one,{2,2,4,1}));
    ID3D11ShaderResourceView *tail = nullptr;
    check("array_remaining", view(d,image,{1,~0u,2,~0u},&tail) == S_OK && tail && describes(tail,{1,3,2,3}));
    if (tail) tail->Release();
    auto reject = [&](D3D11_TEX2D_ARRAY_SRV range) {
        ID3D11ShaderResourceView *bad = nullptr;
        HRESULT hr = view(d,image,range,&bad);
        if (bad) bad->Release();
        return hr == E_INVALIDARG && !bad;
    };
    check("array_slice_end", reject({0,1,5,1}));
    check("array_slice_overflow", reject({0,1,3,3}));
    check("array_mip_end", reject({2,3,1,1}));
    image->Release();

    ID3D11PixelShader *load = nullptr, *level = nullptr, *info = nullptr, *uv = nullptr;
    auto create = [&](const BYTE *code, SIZE_T length, ID3D11PixelShader **out) {
        return d->CreatePixelShader(code,length,nullptr,out) == S_OK && *out;
    };
    ok &= check("array_load", create(arrayLoad_code,sizeof(arrayLoad_code),&load));
    ok &= check("array_level", create(arrayLevel_code,sizeof(arrayLevel_code),&level));
    ok &= check("array_info", create(arrayInfo_code,sizeof(arrayInfo_code),&info));
    ok &= check("array_uv", create(arrayUV_code,sizeof(arrayUV_code),&uv));
    if (ok) {
        auto size = [&](UINT mip, UINT w, UINT h, UINT layers, UINT count) {
            struct { UINT mip; float r,g,b; } params = {mip,12.f/255,24.f/255,40.f/255};
            UINT expected = (count*40)<<24 | (w*12)<<16 | (h*24)<<8 | (layers*40);
            return draw(info,nullptr,&params,expected);
        };
        auto fetch = [&](UINT slice, UINT mip, UINT expected) {
            const UINT addr[] = {0,1,slice,mip};
            return draw(load,nullptr,addr,expected);
        };
        auto sample = [&](float slice, float mip, UINT expected) {
            const float loc[] = {.1875f,.125f,slice,mip};
            return draw(level,wrap,loc,expected);
        };
        c->PSSetShaderResources(13,1,&all);
        check("array_extent", size(0,16,8,5,4));
        check("array_last", fetch(4,3,color(4,3,1,0)));
        c->PSSetShaderResources(13,1,&one);
        check("array_single", size(0,4,2,1,2) && fetch(0,1,color(4,3,1,0)));
        c->PSSetShaderResources(13,1,&part);
        part->Release();
        part = nullptr;
        check("array_relative", size(0,8,4,3,2) && size(1,4,2,3,2));
        check("array_extent_end", size(2,0,0,0,2));
        check("array_fetch", fetch(2,1,color(3,2,1,0)));
        check("array_hidden_slice", fetch(3,0,0));
        check("array_hidden_mip", fetch(1,2,0));
        check("array_negative", fetch(~0u,0,0));
        check("array_even_low", sample(.5f,0,color(1,1,1,0)));
        check("array_even_high", sample(1.5f,0,color(3,1,1,0)));
        check("array_middle", sample(.75f,1,color(2,2,0,0)));
        check("array_clamp", sample(-2,0,color(1,1,1,0)) && sample(4,0,color(3,1,1,0)));
        const float at[] = {.25f,.5f,1.25f,.5f};
        // Average (1.5,1.5) on mip 1 and (.5,.5) on mip 2 of slice 2.
        check("array_linear", draw(level,smooth,at,0xff745e5c));
        ID3D11ShaderResourceView *none = nullptr;
        c->PSSetShaderResources(13,1,&none);
        check("array_null", size(0,0,0,0,0) && fetch(0,0,0) && sample(0,0,0));
        c->PSSetShaderResources(13,1,&all);
        const float span[] = {0,0,4,-.5f};
        check("array_per_pixel", draw(uv,wrap,span,0,true));
        if (check("array_present", present_frame(chain))) Sleep(1500);
        c->PSSetShaderResources(13,1,&none);
    }
    if (all) all->Release();
    if (one) one->Release();
    if (part) part->Release();
    if (load) load->Release();
    if (level) level->Release();
    if (info) info->Release();
    if (uv) uv->Release();
}
}
