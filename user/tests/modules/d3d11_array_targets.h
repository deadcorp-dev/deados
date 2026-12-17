// Draw to subresources of the same array used by the pixel shader.
namespace array_targets {
static_assert(offsetof(D3D11_RENDER_TARGET_VIEW_DESC, Texture2DArray) == 8);
static_assert(sizeof(D3D11_TEX2D_ARRAY_RTV) == 12 && offsetof(D3D11_TEX2D_ARRAY_RTV, ArraySize) == 8);

static HRESULT target(ID3D11Device *d, ID3D11Texture2D *image, D3D11_TEX2D_ARRAY_RTV range,
                      ID3D11RenderTargetView **out) {
    D3D11_RENDER_TARGET_VIEW_DESC desc = {DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_RTV_DIMENSION_TEXTURE2DARRAY};
    desc.Texture2DArray = range;
    return d->CreateRenderTargetView(image,&desc,out);
}

static bool describes(ID3D11RenderTargetView *rt, D3D11_TEX2D_ARRAY_RTV range) {
    D3D11_RENDER_TARGET_VIEW_DESC desc = {};
    rt->GetDesc(&desc);
    auto a = desc.Texture2DArray;
    return desc.ViewDimension == D3D11_RTV_DIMENSION_TEXTURE2DARRAY && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
        && a.MipSlice == range.MipSlice && a.FirstArraySlice == range.FirstArraySlice && a.ArraySize == range.ArraySize;
}

static bool inputs(ID3D11DeviceContext *c, bool vertex, ID3D11ShaderResourceView *a,
                   ID3D11ShaderResourceView *b, ID3D11ShaderResourceView *e, ID3D11ShaderResourceView *f) {
    ID3D11ShaderResourceView *got[4] = {};
    if (vertex) c->VSGetShaderResources(13,4,got);
    else c->PSGetShaderResources(13,4,got);
    bool ok = got[0] == a && got[1] == b && got[2] == e && got[3] == f;
    for (auto v : got) if (v) v->Release();
    return ok;
}

enum Stage { Cleared, Masked, Pair, Copy, Layered };
static UINT expected(Stage stage, UINT slice, UINT mip, UINT x, UINT y) {
    if (mip == 2 && slice >= 1 && slice <= 3) {
        if (stage == Layered && slice == 1) return array2d::color(4,2,x,y);
        return 0xff00ffff;
    }
    if (mip == 1 && stage == Masked && (slice == 1 || slice == 3)) {
        UINT dst = array2d::color(slice,mip,x,y);
        UINT red = (array2d::color(x/2,0,x*2+1,y*2+1)>>16)&255;
        if (slice == 1) return (dst&0xff00ffff) | (red<<16);
        // Output one swaps red and blue and adds to destination blue.
        UINT sum = red+(dst&255);
        return (dst&0xffffff00) | (sum>255 ? 255 : sum);
    }
    if (mip == 1 && stage >= Pair && (slice == 1 || slice == 3 || (stage >= Copy && slice == 2))) {
        // The two outputs receive the same point sample in RGBA and BGRA order.
        UINT p = array2d::color(x/2,0,x*2+1,y*2+1);
        return slice == 1 ? p : (p&0xff00ff00) | ((p>>16)&255) | ((p&255)<<16);
    }
    return array2d::color(slice,mip,x,y);
}

// Inspect all 20 subresources after each operation, including untouched guards.
static bool contents(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *image, Stage stage) {
    c->CopyResource(read,image);
    for (UINT i = 0; i < 20; ++i) {
        D3D11_MAPPED_SUBRESOURCE m = {};
        if (c->Map(read,i,D3D11_MAP_READ,0,&m) != S_OK) return false;
        UINT mip = i%4;
        bool ok = m.RowPitch >= (16u>>mip)*4;
        for (UINT y = 0; ok && y < (8u>>mip); ++y) {
            auto row = (const UINT *)((const BYTE *)m.pData+y*m.RowPitch);
            for (UINT x = 0; x < (16u>>mip); ++x)
                if (row[x] != expected(stage,i/4,mip,x,y)) ok = false;
        }
        c->Unmap(read,i);
        if (!ok) return false;
    }
    return true;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11RenderTargetView *back, ID3D11Buffer *pc, ID3D11SamplerState *point) {
    auto image = array2d::make(d,D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE);
    if (!check("rt_array", image != nullptr)) return;
    D3D11_TEXTURE2D_DESC t = {};
    image->GetDesc(&t);
    t.Usage = D3D11_USAGE_STAGING;
    t.BindFlags = 0;
    t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    ID3D11Texture2D *read = nullptr;
    bool ok = check("rt_staging", d->CreateTexture2D(&t,nullptr,&read) == S_OK && read);
    ID3D11RenderTargetView *all = nullptr, *left = nullptr, *right = nullptr, *mid = nullptr, *range = nullptr;
    auto create = [&](D3D11_TEX2D_ARRAY_RTV a, ID3D11RenderTargetView **out) {
        return target(d,image,a,out) == S_OK && *out && describes(*out,a);
    };
    ok &= check("rt_default", d->CreateRenderTargetView(image,nullptr,&all) == S_OK && all && describes(all,{0,0,5}));
    ok &= check("rt_left", create({1,1,1},&left));
    ok &= check("rt_right", create({1,3,1},&right));
    ok &= check("rt_mid", create({1,2,1},&mid));
    ok &= check("rt_range", create({2,1,3},&range));
    check("rt_validate", target(d,image,{1,2,1},nullptr) == S_FALSE);
    auto reject = [&](D3D11_TEX2D_ARRAY_RTV a) {
        ID3D11RenderTargetView *bad = nullptr;
        HRESULT hr = target(d,image,a,&bad);
        if (bad) bad->Release();
        return hr == E_INVALIDARG && !bad;
    };
    check("rt_invalid_mip", reject({4,0,1}));
    check("rt_invalid_first", reject({0,5,1}));
    check("rt_invalid_span", reject({1,3,3}));
    ID3D11ShaderResourceView *src[4] = {}, *copy = nullptr, *last = nullptr, *show = nullptr;
    ok &= check("rt_sources", array2d::view(d,image,{0,1,0,4},&src[0]) == S_OK && src[0]
        && array2d::view(d,image,{1,1,2,1},&src[1]) == S_OK && src[1]
        && array2d::view(d,image,{1,2,2,2},&src[2]) == S_OK && src[2]
        && d->CreateShaderResourceView(image,nullptr,&src[3]) == S_OK && src[3]
        && array2d::view(d,image,{1,1,3,1},&copy) == S_OK && copy
        && array2d::view(d,image,{2,1,4,1},&last) == S_OK && last
        && array2d::view(d,image,{1,1,1,3},&show) == S_OK && show);
    ID3D11PixelShader *pair = nullptr, *one = nullptr;
    ok &= check("rt_shaders", d->CreatePixelShader(arrayPair_code,sizeof(arrayPair_code),nullptr,&pair) == S_OK && pair
        && d->CreatePixelShader(arrayUV_code,sizeof(arrayUV_code),nullptr,&one) == S_OK && one);
    if (ok) {
        const float cyan[] = {0,1,1,1};
        c->ClearRenderTargetView(range,cyan);
        check("rt_clear", contents(c,read,image,Cleared));
        auto bind = [&]() {
            c->VSSetShaderResources(13,4,src);
            c->PSSetShaderResources(13,4,src);
        };
        bind();
        check("rt_bound", inputs(c,true,src[0],src[1],src[2],src[3])
            && inputs(c,false,src[0],src[1],src[2],src[3]));
        ID3D11RenderTargetView *outputs[] = {left,right};
        c->OMSetRenderTargets(2,outputs,nullptr);
        check("rt_ps_evict", inputs(c,false,src[0],src[1],nullptr,nullptr));
        check("rt_vs_evict", inputs(c,true,src[0],src[1],nullptr,nullptr));
        bind();
        check("rt_ps_block", inputs(c,false,src[0],src[1],nullptr,nullptr));
        check("rt_vs_block", inputs(c,true,src[0],src[1],nullptr,nullptr));
        ID3D11RenderTargetView *got[2] = {};
        c->OMGetRenderTargets(2,got,nullptr);
        check("rt_outputs", got[0] == left && got[1] == right);
        for (auto v : got) if (v) v->Release();
        auto draw = [&](ID3D11PixelShader *shader, float w, float h, float scale, float bias) {
            D3D11_VIEWPORT vp = {0,0,w,h,0,1};
            c->RSSetViewports(1,&vp);
            const float params[] = {0,0,scale,bias};
            c->UpdateSubresource(pc,0,nullptr,params,0,0);
            c->PSSetShader(shader,nullptr,0);
            c->PSSetSamplers(14,1,&point);
            c->Draw(6,0);
        };
        static D3D11_BLEND_DESC desc;
        desc.IndependentBlendEnable = TRUE;
        for (auto &t : desc.RenderTarget) {
            t.SrcBlend=t.DestBlend=t.SrcBlendAlpha=t.DestBlendAlpha=D3D11_BLEND_ONE;
            t.BlendOp=t.BlendOpAlpha=D3D11_BLEND_OP_ADD;
        }
        desc.RenderTarget[0].RenderTargetWriteMask=D3D11_COLOR_WRITE_ENABLE_RED;
        desc.RenderTarget[1].RenderTargetWriteMask=D3D11_COLOR_WRITE_ENABLE_BLUE;
        desc.RenderTarget[1].BlendEnable=TRUE;
        ID3D11BlendState *blend=nullptr;
        if (check("rt_independent",d->CreateBlendState(&desc,&blend)==S_OK && blend)) {
            c->OMSetBlendState(blend,nullptr,~0u);
            blend->Release();
            draw(pair,8,4,4,-.5f);
            c->OMSetRenderTargets(0,nullptr,nullptr);
            check("rt_masks",contents(c,read,image,Masked));
            c->OMSetBlendState(nullptr,nullptr,~0u);
            c->OMSetRenderTargets(2,outputs,nullptr);
        }
        draw(pair,8,4,4,-.5f);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        check("rt_pair", contents(c,read,image,Pair));

        // Sample a previous output while writing the adjacent slice of the same mip.
        c->PSSetShaderResources(13,1,&copy);
        c->OMSetRenderTargets(1,&mid,nullptr);
        mid->Release();
        mid = nullptr;
        check("rt_adjacent", inputs(c,false,copy,nullptr,nullptr,nullptr));
        draw(one,8,4,0,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        check("rt_copy", contents(c,read,image,Copy));

        // No shader emits SV_RenderTargetArrayIndex, so the first visible slice receives the draw.
        c->PSSetShaderResources(13,1,&last);
        c->OMSetRenderTargets(1,&range,nullptr);
        draw(one,4,2,0,0);
        c->OMSetRenderTargets(1,&back,nullptr);
        check("rt_first", contents(c,read,image,Layered));
        c->PSSetShaderResources(13,1,&show);
        draw(one,64,48,2,0);
        if (check("rt_present", present_frame(chain))) Sleep(1500);
        ID3D11ShaderResourceView *empty[4] = {};
        c->VSSetShaderResources(13,4,empty);
        c->PSSetShaderResources(13,4,empty);
    }
    for (auto v : src) if (v) v->Release();
    if (copy) copy->Release();
    if (last) last->Release();
    if (show) show->Release();
    if (pair) pair->Release();
    if (one) one->Release();
    if (all) all->Release();
    if (left) left->Release();
    if (right) right->Release();
    if (mid) mid->Release();
    if (range) range->Release();
    if (read) read->Release();
    image->Release();
}
}
