// A 3 by 3 depth pass addresses two middle layers of a four-layer texture.
// Read back through shaders so both the view origin and the slice stride matter.
namespace cascades {
static_assert(offsetof(D3D10_DEPTH_STENCIL_VIEW_DESC,Texture2DArray)==8);
static_assert(offsetof(D3D11_DEPTH_STENCIL_VIEW_DESC,Texture2DArray)==12);
static_assert(offsetof(D3D11_DEPTH_STENCIL_VIEW_DESC,Texture2DMSArray)==12);

static void ten(ID3D10Device *d) {
    for (UINT n=1;n<=4;n*=4) {
        UINT mip=n==1?1:0;
        D3D10_TEXTURE2D_DESC t={6,6,mip+1,4,DXGI_FORMAT_D32_FLOAT,{n,0},
                                D3D10_USAGE_DEFAULT,D3D10_BIND_DEPTH_STENCIL};
        ID3D10Texture2D *map=nullptr;
        if (!check("ten_cascade_map",d->CreateTexture2D(&t,nullptr,&map)==S_OK && map)) continue;
        D3D10_DEPTH_STENCIL_VIEW_DESC dd={t.Format,n==1?D3D10_DSV_DIMENSION_TEXTURE2DARRAY:
                                                        D3D10_DSV_DIMENSION_TEXTURE2DMSARRAY};
        if (n==1) dd.Texture2DArray={mip,1,UINT(-1)};
        else dd.Texture2DMSArray={1,UINT(-1)};
        ID3D10DepthStencilView *ds=nullptr;
        if (check("ten_cascade_dsv",d->CreateDepthStencilView(map,&dd,&ds)==S_OK && ds)) {
            D3D10_DEPTH_STENCIL_VIEW_DESC got={};
            ds->GetDesc(&got);
            check("ten_cascade_range",got.Format==t.Format && got.ViewDimension==dd.ViewDimension &&
                (n==1 ? got.Texture2DArray.MipSlice==1 && got.Texture2DArray.FirstArraySlice==1 &&
                        got.Texture2DArray.ArraySize==3
                      : got.Texture2DMSArray.FirstArraySlice==1 && got.Texture2DMSArray.ArraySize==3));
            ds->Release();
        }
        map->Release();
    }
}

static ID3D11DepthStencilView *depth(ID3D11Device *d, ID3D11Texture2D *map, DXGI_FORMAT fmt,
                                     bool ms, UINT mip, UINT first, UINT count) {
    D3D11_DEPTH_STENCIL_VIEW_DESC dd={fmt,ms?D3D11_DSV_DIMENSION_TEXTURE2DMSARRAY:
                                             D3D11_DSV_DIMENSION_TEXTURE2DARRAY};
    if (ms) dd.Texture2DMSArray={first,count};
    else dd.Texture2DArray={mip,first,count};
    ID3D11DepthStencilView *v=nullptr;
    if (check("cascade_dsv",d->CreateDepthStencilView(map,&dd,&v)==S_OK && v)) {
        D3D11_DEPTH_STENCIL_VIEW_DESC got={};
        v->GetDesc(&got);
        UINT size=count==UINT(-1)?4-first:count;
        check("cascade_dsv_range",got.ViewDimension==dd.ViewDimension && got.Format==fmt && !got.Flags &&
            (ms ? got.Texture2DMSArray.FirstArraySlice==first && got.Texture2DMSArray.ArraySize==size
                : got.Texture2DArray.MipSlice==mip && got.Texture2DArray.FirstArraySlice==first &&
                  got.Texture2DArray.ArraySize==size));
    }
    return v;
}

static void descriptors(ID3D11Device *d) {
    D3D11_TEXTURE2D_DESC t={6,6,2,4,DXGI_FORMAT_D32_FLOAT,{1,0},
                            D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
    ID3D11Texture2D *map=nullptr;
    if (!check("cascade_typed_map",d->CreateTexture2D(&t,nullptr,&map)==S_OK && map)) return;
    ID3D11DepthStencilView *v=nullptr;
    D3D11_DEPTH_STENCIL_VIEW_DESC dd={};
    if (check("cascade_default",d->CreateDepthStencilView(map,nullptr,&v)==S_OK && v)) {
        v->GetDesc(&dd);
        check("cascade_default_range",dd.ViewDimension==D3D11_DSV_DIMENSION_TEXTURE2DARRAY &&
              dd.Texture2DArray.MipSlice==0 && dd.Texture2DArray.FirstArraySlice==0 &&
              dd.Texture2DArray.ArraySize==4);
        v->Release();
    }
    dd={t.Format,D3D11_DSV_DIMENSION_TEXTURE2DARRAY};
    auto invalid=[&](UINT mip,UINT first,UINT count) {
        dd.Texture2DArray={mip,first,count};
        return d->CreateDepthStencilView(map,&dd,nullptr)==E_INVALIDARG;
    };
    check("cascade_empty",invalid(0,0,0));
    check("cascade_range",invalid(1,1,4) && invalid(0,4,UINT(-1)));
    check("cascade_bad_mip",invalid(2,0,1));
    map->Release();
}

static void color(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                  ID3D11Texture2D *back) {
    D3D11_TEXTURE2D_DESC t={64,48,1,4,msaa::color,{4,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *src=nullptr;
    if (!check("cascade_color",d->CreateTexture2D(&t,nullptr,&src)==S_OK && src)) return;
    ID3D11RenderTargetView *all=nullptr,*pair=nullptr;
    D3D11_RENDER_TARGET_VIEW_DESC rd={t.Format,D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY};
    rd.Texture2DMSArray={1,2};
    bool ok=check("cascade_color_all",d->CreateRenderTargetView(src,nullptr,&all)==S_OK && all);
    ok &= check("cascade_color_pair",d->CreateRenderTargetView(src,&rd,&pair)==S_OK && pair);
    if (ok) {
        D3D11_RENDER_TARGET_VIEW_DESC got={};
        pair->GetDesc(&got);
        check("cascade_color_range",got.ViewDimension==rd.ViewDimension &&
              got.Texture2DMSArray.FirstArraySlice==1 && got.Texture2DMSArray.ArraySize==2);
        const float red[]={1,0,0,1};
        c->ClearRenderTargetView(all,samples::black);
        c->ClearRenderTargetView(pair,red);
        for (UINT i=0;i<4;i++) {
            c->ResolveSubresource(back,0,src,i,t.Format);
            check("cascade_color_resolve",msaa::exact(c,dst,back,[&](int,int)->UINT {
                return i==1 || i==2 ? 0xffff0000 : 0;
            }));
        }
    }
    if (pair) pair->Release();
    if (all) all->Release();
    src->Release();
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, D3D11_VIEWPORT viewport,
                  const float *orange) {
    descriptors(d);
    color(d,c,dst,back);
    using primitives::point;
    const primitives::Vertex vertices[]={point(0,0,1,.125f),point(32,0,1,.125f),point(0,32,1,.125f),
                                         point(2,2),point(10,2),point(2,10)};
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    auto cb=make_buffer(d,orange,16,D3D11_BIND_CONSTANT_BUFFER);
    auto cmp=shadow::sampler(d,D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT,D3D11_COMPARISON_LESS_EQUAL);
    ID3D11Buffer *prev=nullptr,*pc=nullptr;
    ID3D11PixelShader *ps=nullptr,*read=nullptr,*compare=nullptr,*multi=nullptr;
    ID3D11SamplerState *old=nullptr;
    UINT stride,offset,sz=sizeof(vertices[0]),zero=0;
    c->IAGetVertexBuffers(0,1,&prev,&stride,&offset);
    c->PSGetShader(&ps,nullptr,nullptr);
    c->PSGetConstantBuffers(0,1,&pc);
    c->PSGetSamplers(2,1,&old);
    bool ok=check("cascade_bindings",vb && cb && prev && ps && pc && cmp);
    ok &= check("cascade_read_ps",d->CreatePixelShader(cascadeRead_code,sizeof(cascadeRead_code),nullptr,&read)==S_OK && read);
    ok &= check("cascade_compare_ps",d->CreatePixelShader(cascadeTest_code,sizeof(cascadeTest_code),nullptr,&compare)==S_OK && compare);
    ok &= check("cascade_ms_ps",d->CreatePixelShader(cascadeMSRead_code,sizeof(cascadeMSRead_code),nullptr,&multi)==S_OK && multi);
    for (auto f:shadow::maps) for (UINT n=1;n<=4;n*=4) {
        bool ms=n>1;
        UINT mip=ms?0:1, side=ms?3:6, slot=ms?8:7;
        D3D11_TEXTURE2D_DESC t={side,side,mip+1,4,f.storage,{n,0},D3D11_USAGE_DEFAULT,
                                D3D11_BIND_DEPTH_STENCIL|D3D11_BIND_SHADER_RESOURCE};
        ID3D11Texture2D *map=nullptr;
        if (!check("cascade_storage",d->CreateTexture2D(&t,nullptr,&map)==S_OK && map)) continue;
        auto all=depth(d,map,f.depth,ms,mip,0,UINT(-1));
        auto pair=depth(d,map,f.depth,ms,mip,1,2);
        auto top=ms?nullptr:depth(d,map,f.depth,false,0,0,4);
        D3D11_SHADER_RESOURCE_VIEW_DESC sd={f.read,ms?D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY:
                                                        D3D11_SRV_DIMENSION_TEXTURE2DARRAY};
        if (ms) sd.Texture2DMSArray={1,UINT(-1)};
        else sd.Texture2DArray={0,2,1,UINT(-1)};
        ID3D11ShaderResourceView *srv=nullptr,*outside=nullptr,*empty=nullptr;
        bool views=check("cascade_srv",d->CreateShaderResourceView(map,&sd,&srv)==S_OK && srv);
        if (ms) sd.Texture2DMSArray={0,1};
        else sd.Texture2DArray={1,1,0,1};
        views &= check("cascade_outside",d->CreateShaderResourceView(map,&sd,&outside)==S_OK && outside);
        if (ok && views && all && pair && (ms || top)) {
            D3D11_SHADER_RESOURCE_VIEW_DESC got={};
            srv->GetDesc(&got);
            check("cascade_srv_range",got.ViewDimension==sd.ViewDimension && got.Format==f.read &&
                (ms ? got.Texture2DMSArray.FirstArraySlice==1 && got.Texture2DMSArray.ArraySize==3
                    : got.Texture2DArray.FirstArraySlice==1 && got.Texture2DArray.ArraySize==3 &&
                      got.Texture2DArray.MipLevels==2));
            c->IASetVertexBuffers(0,1,&vb,&sz,&zero);
            c->PSSetConstantBuffers(0,1,&cb);
            c->PSSetSamplers(2,1,&cmp);
            if (top) c->ClearDepthStencilView(top,D3D11_CLEAR_DEPTH,1,0);
            c->ClearDepthStencilView(all,D3D11_CLEAR_DEPTH,.75f,0);
            D3D11_DEPTH_STENCIL_VIEW_DESC firstDesc={f.depth,ms?D3D11_DSV_DIMENSION_TEXTURE2DMS:
                                                                 D3D11_DSV_DIMENSION_TEXTURE2D};
            if (!ms) firstDesc.Texture2D.MipSlice=mip;
            ID3D11DepthStencilView *first=nullptr;
            if (check("cascade_first",d->CreateDepthStencilView(map,&firstDesc,&first)==S_OK && first)) {
                c->ClearDepthStencilView(first,D3D11_CLEAR_DEPTH,.5f,0);
                first->Release();
            }
            c->ClearDepthStencilView(pair,D3D11_CLEAR_DEPTH,.25f,0);
            if (f.depth==DXGI_FORMAT_D24_UNORM_S8_UINT)
                c->ClearDepthStencilView(pair,D3D11_CLEAR_STENCIL,0,0x93);
            c->PSSetShaderResources(slot,1,&srv);
            c->PSSetShaderResources(0,1,&outside);
            c->OMSetRenderTargets(0,nullptr,pair);
            ID3D11ShaderResourceView *bound=nullptr;
            c->PSGetShaderResources(slot,1,&bound);
            check("cascade_overlap",!bound);
            if (bound) bound->Release();
            c->PSGetShaderResources(0,1,&bound);
            check("cascade_disjoint",bound==outside);
            if (bound) bound->Release();
            c->PSSetShaderResources(0,1,&empty);
            D3D11_VIEWPORT depthViewport={0,0,3,3,0,1};
            c->RSSetViewports(1,&depthViewport);
            c->PSSetShader(nullptr,nullptr,0);
            c->Draw(3,0);
            c->RSSetViewports(1,&viewport);
            c->OMSetRenderTargets(1,&view,nullptr);
            auto draw=[&](ID3D11PixelShader *shader,const void *args,UINT value) {
                c->ClearRenderTargetView(view,samples::black);
                c->PSSetShader(shader,nullptr,0);
                c->UpdateSubresource(cb,0,nullptr,args,0,0);
                c->Draw(3,3);
                return msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    return x>=2 && y>=2 && x+y<11 ? value : 0;
                });
            };
            auto load=[&](UINT x,UINT slice,UINT levelOrSample,UINT value) {
                UINT args[]={x,0,slice,levelOrSample};
                return draw(ms?multi:read,args,value);
            };
            c->PSSetShaderResources(slot,1,&outside);
            check("cascade_before",load(0,0,0,0x80808080));
            c->PSSetShaderResources(slot,1,&srv);
            check("cascade_written",load(0,0,mip,0x20202020));
            check("cascade_second",load(0,1,mip,0x40404040));
            check("cascade_after",load(0,2,mip,0xbfbfbfbf));
            check("cascade_oob",load(0,3,mip,0));
            if (!ms) {
                check("cascade_top",load(0,0,0,0xffffffff));
                const float nearRef[]={.125f,.125f,0,.2f},farRef[]={.125f,.125f,1,.2f};
                sd.Texture2DArray={1,1,1,2};
                ID3D11ShaderResourceView *levels=nullptr;
                if (check("cascade_mip_srv",d->CreateShaderResourceView(map,&sd,&levels)==S_OK && levels)) {
                    c->PSSetShaderResources(slot,1,&levels);
                    check("cascade_compare_first",draw(compare,nearRef,0));
                    check("cascade_compare_second",draw(compare,farRef,0xffffffff));
                    levels->Release();
                }
            } else {
                check("cascade_ms_edge",load(2,0,0,0x20202020) && load(2,0,1,0x40404040));
            }
            c->PSSetShaderResources(slot,1,&empty);
            c->CopySubresourceRegion(map,3*(mip+1)+mip,0,0,0,map,(mip+1)+mip,nullptr);
            c->PSSetShaderResources(slot,1,&srv);
            check("cascade_copy",load(0,2,mip,0x20202020));
            c->PSSetShaderResources(slot,1,&empty);
        }
        map->Release();
        if (all) all->Release();
        if (pair) pair->Release();
        if (top) top->Release();
        if (srv) srv->Release();
        if (outside) outside->Release();
    }
    c->PSSetShader(ps,nullptr,0);
    c->PSSetSamplers(2,1,&old);
    c->PSSetConstantBuffers(0,1,&pc);
    c->IASetVertexBuffers(0,1,&prev,&stride,&offset);
    c->ClearRenderTargetView(view,orange);
    if (old) old->Release();
    if (cmp) cmp->Release();
    if (prev) prev->Release();
    if (pc) pc->Release();
    if (ps) ps->Release();
    if (read) read->Release();
    if (compare) compare->Release();
    if (multi) multi->Release();
    if (vb) vb->Release();
    if (cb) cb->Release();
    check("cascade_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
