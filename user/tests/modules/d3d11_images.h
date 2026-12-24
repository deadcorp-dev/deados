// Use identical SDK bytecode for reference and guest executions.
// Each operation writes 32x16 records and the UAV has two guard records.
namespace compute_image {
static constexpr UINT area = 32*16;

static Record expected(UINT i, bool unbound) {
    if (!i || i>5*area) return {{99,98,97,96}};
    UINT index=i-1, x=index%32, y=(index/32)%16;
    UINT slice=x/8, mip=y/4, u=x%8, v=y%4;
    if (index<area) {
        if (!x || unbound) return {};
        return {{y,x-1,81,145}};
    }
    if (unbound) return {};
    if (index<2*area) {
        if (mip>=3) return {{0,0,0,3}};
        return {{8u>>mip,4u>>mip,3,3}};
    }
    if (index<3*area) {
        if (slice>=3 || mip>=3 || u>=(8u>>mip) || v>=(4u>>mip)) return {};
        UINT p=array2d::color(1+slice,1+mip,u,v);
        return {{(p>>16)&255,(p>>8)&255,p&255,255}};
    }
    // Linear, clamped, relative level zero with a +1 texel X offset.
    UINT layer=slice<3 ? slice+1 : 3;
    if (index<4*area)
        return {{32+40*layer+4*u+(u<7?2u:0u),64+6*v-(v?3u:0u),40+24*layer,255}};
    // The gradients cover two texels on both axes at view mip zero.
    u &= 3;
    return {{32+40*layer+4*u+(u<3?2u:0u),112+3*(v&1),48+24*layer,255}};
}

static bool verify(ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst,bool empty) {
    c->Dispatch(4,2,1);
    c->CopyResource(read,dst);
    D3D11_MAPPED_SUBRESOURCE m={};
    if (c->Map(read,0,D3D11_MAP_READ,0,&m)!=S_OK) return false;
    bool ok=true;
    for (UINT i=0;i<5*area+2;++i) {
        auto want=expected(i,empty);
        for (UINT j=0;j<4;++j)
            ok &= ((Record*)m.pData)[i].v[j]==want.v[j];
    }
    c->Unmap(read,0);
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c) {
    ID3D11ComputeShader *a=nullptr,*b=nullptr;
    ID3D11Texture2D *image=nullptr,*layers=array2d::make(d,D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE);
    static ID3D11ShaderResourceView *src[128]={};
    ID3D11ShaderResourceView *held[128];
    ID3D11UnorderedAccessView *uav=nullptr;
    ID3D11RenderTargetView *rt=nullptr,*other=nullptr;
    ID3D11SamplerState *sampler=nullptr,*got=nullptr;
    ID3D11Buffer *dst=nullptr,*read=nullptr;
    static UINT pixels[area];
    static Record results[5*area+2];
    for (UINT i=0;i<area;++i) pixels[i]=0x91000051|((i%32)<<8)|((i/32)<<16);
    for (auto &v:results) v={{99,98,97,96}};
    D3D11_SUBRESOURCE_DATA init={pixels,128};
    D3D11_TEXTURE2D_DESC t={32,16,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D11_USAGE_IMMUTABLE,D3D11_BIND_SHADER_RESOURCE};
    bool ok=d->CreateTexture2D(&t,&init,&image)==S_OK && image &&
        d->CreateShaderResourceView(image,nullptr,&src[0])==S_OK && src[0] && layers &&
        array2d::view(d,layers,{1,3,1,3},&src[127])==S_OK && src[127] &&
        array_targets::target(d,layers,{1,1,1},&rt)==S_OK && rt &&
        array_targets::target(d,layers,{0,1,1},&other)==S_OK && other;
    check("cs_images_resources",ok);
    D3D11_SAMPLER_DESC sd={};
    sd.Filter=D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT;
    sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
    sd.ComparisonFunc=D3D11_COMPARISON_NEVER;
    sd.MaxAnisotropy=1;
    sd.MaxLOD=D3D11_FLOAT32_MAX;
    ok &= d->CreateSamplerState(&sd,&sampler)==S_OK && sampler;
    init={results};
    D3D11_BUFFER_DESC desc={sizeof(results),D3D11_USAGE_DEFAULT,D3D11_BIND_UNORDERED_ACCESS,0,
                            D3D11_RESOURCE_MISC_BUFFER_STRUCTURED,sizeof(Record)};
    D3D11_UNORDERED_ACCESS_VIEW_DESC view={DXGI_FORMAT_UNKNOWN,D3D11_UAV_DIMENSION_BUFFER};
    view.Buffer={1,5*area,0};
    ok &= d->CreateBuffer(&desc,&init,&dst)==S_OK && dst &&
          d->CreateUnorderedAccessView(dst,&view,&uav)==S_OK && uav;
    desc={sizeof(results),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ok &= d->CreateBuffer(&desc,nullptr,&read)==S_OK && read;
    ok &= check("cs_images_40", d->CreateComputeShader(images40_code,sizeof(images40_code),nullptr,&a)==S_OK && a);
    ok &= check("cs_images_41", d->CreateComputeShader(images_code,sizeof(images_code),nullptr,&b)==S_OK && b);
    if (check("cs_images_ready",ok)) {
        c->CSSetSamplers(15,1,&sampler);
        c->CSGetSamplers(15,1,&got);
        check("cs_images_sampler",got==sampler);
        if (got) got->Release();
        c->PSGetSamplers(15,1,&got);
        check("cs_images_independent",!got);
        if (got) got->Release();
        c->CSSetShaderResources(0,128,src);
        c->OMSetRenderTargets(1,&other,nullptr);
        c->CSGetShaderResources(0,128,held);
        check("cs_images_disjoint",held[0]==src[0] && !held[1] && held[127]==src[127]);
        for (auto v:held) if (v) v->Release();
        c->OMSetRenderTargets(1,&rt,nullptr);
        c->CSGetShaderResources(0,128,held);
        check("cs_images_unbound",held[0]==src[0] && !held[1] && !held[127]);
        for (auto v:held) if (v) v->Release();
        c->CSSetShaderResources(127,1,src+127);
        c->CSGetShaderResources(127,1,held);
        check("cs_images_blocked",!held[0]);
        if (held[0]) held[0]->Release();
        c->OMSetRenderTargets(0,nullptr,nullptr);
        c->CSSetShaderResources(127,1,src+127);
        c->CSSetUnorderedAccessViews(0,1,&uav,nullptr);
        c->CSSetShader(a,nullptr,0);
        check("cs_images_first",verify(c,read,dst,false));
        static ID3D11ShaderResourceView *none[128]={};
        c->CSSetShaderResources(0,128,none);
        check("cs_images_null",verify(c,read,dst,true));
        c->CSSetShader(b,nullptr,0);
        c->CSSetShaderResources(0,128,src);
        check("cs_images_second",verify(c,read,dst,false));
        cubemap::compute(d,c,read,dst,false);
        cubemap::compute(d,c,read,dst,true);
        volume::compute(d,c,read,dst);
        bc::compute(d,c,read,dst,a,b);
        srgb::compute(d,c,read,dst,a,b);
        c->ClearState();
        c->CSGetSamplers(15,1,&got);
        check("cs_images_clear",!got);
        if (got) got->Release();
    }
    if (a) a->Release();
    if (b) b->Release();
    if (rt) rt->Release();
    if (other) other->Release();
    if (sampler) sampler->Release();
    for (auto &v:src) if (v) { v->Release(); v=nullptr; }
    if (uav) uav->Release();
    if (dst) dst->Release();
    if (read) read->Release();
    if (layers) layers->Release();
    if (image) image->Release();
}
}
