// The existing triangle fixture supplies a 32 by 32 viewport at (8,8),
// a position transform and a shader that maps input red to output blue.
namespace msaa {
static constexpr DXGI_FORMAT color = DXGI_FORMAT_B8G8R8A8_UNORM;
static_assert(offsetof(D3D11_TEXTURE2D_DESC,SampleDesc)==20);
static_assert(offsetof(D3D10_TEXTURE2D_DESC,SampleDesc)==20);

// A draw with mask 5 changes samples 0 and 2. msOffset adds (1,-1)
// to the coordinates, so both loads address pixel (2,1).
template<class Verify>
static void maskedSamples(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Texture2D *multi,
                          const char *name,Verify verify) {
    ID3D11ShaderResourceView *samples=nullptr;
    ID3D11PixelShader *fetch=nullptr;
    UINT args[]={1,2,2,0};
    auto params=make_buffer(d,args,sizeof(args),D3D11_BIND_CONSTANT_BUFFER);
    if (check(name,params && d->CreateShaderResourceView(multi,nullptr,&samples)==S_OK && samples &&
              d->CreatePixelShader(msOffset_code,sizeof(msOffset_code),nullptr,&fetch)==S_OK && fetch)) {
        c->OMSetBlendState(nullptr,nullptr,~0u);
        c->PSSetShaderResources(5,1,&samples);
        c->PSSetConstantBuffers(0,1,&params);
        verify(fetch,true);
        args[2]=1;
        c->UpdateSubresource(params,0,nullptr,args,0,0);
        verify(fetch,false);
    }
    if (params) params->Release();
    if (fetch) fetch->Release();
    if (samples) samples->Release();
}

static void quality(ID3D11Device *d) {
    UINT levels = 9, flags = 0;
    check("ms_quality_null",d->CheckMultisampleQualityLevels(color,4,nullptr)==E_INVALIDARG);
    check("ms_quality_zero",d->CheckMultisampleQualityLevels(color,0,&levels)==E_FAIL && !levels);
    check("ms_quality_invalid",d->CheckMultisampleQualityLevels(color,33,&levels)==E_FAIL && !levels);
    check("ms_quality_odd",d->CheckMultisampleQualityLevels(color,3,&levels)==S_OK && !levels);
    check("ms_quality_bc",d->CheckMultisampleQualityLevels(DXGI_FORMAT_BC1_UNORM,4,&levels)==S_OK && !levels);
    check("ms_quality_one",d->CheckMultisampleQualityLevels(color,1,&levels)==S_OK && levels==1);
    check("ms_quality_depth",d->CheckMultisampleQualityLevels(DXGI_FORMAT_D24_UNORM_S8_UINT,4,&levels)==S_OK && levels==1);
    const UINT required = D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET | D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE;
    check("ms_support",d->CheckFormatSupport(color,&flags)==S_OK && (flags&required)==required);
    D3D11_TEXTURE2D_DESC t = {64,48,1,1,color,{4,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    check("ms_validate",d->CreateTexture2D(&t,nullptr,nullptr)==S_FALSE);
    t.MipLevels=2;
    ID3D11Texture2D *invalid = (ID3D11Texture2D *)1;
    check("ms_mips",d->CreateTexture2D(&t,nullptr,&invalid)==E_INVALIDARG && !invalid);
    t.MipLevels=1;
    t.SampleDesc.Quality=1;
    check("ms_bad_quality",d->CreateTexture2D(&t,nullptr,&invalid)==E_INVALIDARG && !invalid);
    t.SampleDesc={3,0};
    check("ms_bad_count",d->CreateTexture2D(&t,nullptr,&invalid)==E_INVALIDARG && !invalid);
}

template<class Pixel>
static bool exact(ID3D11DeviceContext *c,ID3D11Texture2D *dst,ID3D11Texture2D *back,Pixel pixel) {
    c->CopyResource(dst,back);
    D3D11_MAPPED_SUBRESOURCE map = {};
    if (c->Map(dst,0,D3D11_MAP_READ,0,&map)!=S_OK) return false;
    bool ok = map.pData && map.RowPitch>=256;
    for (int y=0;ok && y<48;++y) {
        auto row=(UINT *)((BYTE *)map.pData+y*map.RowPitch);
        for (int x=0;x<64;++x) if (row[x]!=pixel(x-8,y-8)) ok=false;
    }
    c->Unmap(dst,0);
    return ok;
}

static void srgb(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                 ID3D11Texture2D *back) {
    D3D11_TEXTURE2D_DESC t={64,48,1,1,DXGI_FORMAT_B8G8R8A8_TYPELESS,{4,0},
                            D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *src=nullptr,*result=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    if (!check("ms_srgb_target",d->CreateTexture2D(&t,nullptr,&src)==S_OK && src)) return;
    D3D11_RENDER_TARGET_VIEW_DESC v={DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,D3D11_RTV_DIMENSION_TEXTURE2D};
    check("ms_wrong_dimension",d->CreateRenderTargetView(src,&v,nullptr)==E_INVALIDARG);
    v.ViewDimension=D3D11_RTV_DIMENSION_TEXTURE2DMS;
    t.SampleDesc={1,0};
    t.Width*=2;
    t.Height*=2;
    t.MipLevels=2;
    if (check("ms_srgb_view",d->CreateRenderTargetView(src,&v,&rt)==S_OK && rt &&
              d->CreateTexture2D(&t,nullptr,&result)==S_OK && result)) {
        const float black[]={0,0,0,0};
        c->ClearRenderTargetView(rt,black);
        c->OMSetRenderTargets(1,&rt,nullptr);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->Draw(3,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        c->ResolveSubresource(result,1,src,0,v.Format);
        c->CopySubresourceRegion(back,0,0,0,0,result,1,nullptr);
        check("ms_srgb_mip",exact(c,dst,back,[](int x,int y)->UINT {
            if (x<2 || y<2 || x+y>11) return 0;
            return x+y==11 ? 0x800000bc : 0xff0000ff;
        }));
    }
    if (result) result->Release();
    if (rt) rt->Release();
    src->Release();
}

static void draws(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst,ID3D11Texture2D *back,const float *orange) {
    quality(d);
    using primitives::point;
    const primitives::Vertex vertices[] = {
        point(2,2,1,.25f), point(10,2,1,.25f), point(2,10,1,.25f),
        {{2.f/32,2.f/32,.75f,1},{0,1,0,1}}, {{10.f/32,2.f/32,.75f,1},{0,1,0,1}},
        {{2.f/32,10.f/32,.75f,1},{0,1,0,1}},point(2,4.5f),point(10,4.5f),
        point(2,4),point(10,4),
        point(2,2,1,0), point(10,2,1,1), point(2,10,1,0), point(2,2), point(5,5)
    };
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    ID3D11Buffer *previous=nullptr;
    UINT stride,offset,sz=sizeof(vertices[0]),zero=0;
    c->IAGetVertexBuffers(0,1,&previous,&stride,&offset);
    if (!check("ms_buffers",vb && previous)) {
        if (previous) previous->Release();
        if (vb) vb->Release();
        return;
    }
    c->IASetVertexBuffers(0,1,&vb,&sz,&zero);
    const float clear[]={0,0,0,0};
    D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE,FALSE,FALSE,TRUE};
    ID3D11RasterizerState *smooth=nullptr,*quad=nullptr;
    check("ms_alpha_state",d->CreateRasterizerState(&rd,&smooth)==S_OK && smooth);
    rd.MultisampleEnable=TRUE;
    check("ms_quad_state",d->CreateRasterizerState(&rd,&quad)==S_OK && quad);
    if (smooth) {
        c->RSSetState(smooth);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        c->ClearRenderTargetView(view,clear);
        c->Draw(2,6);
        check("ms_alpha_line",exact(c,dst,back,[](int x,int y)->UINT {
            if(x<2 || x>=10 || y<2 || y>5) return 0;
            return 255u | ((y==4 ? 172u : y==2 ? 0u : 57u)<<24);
        }));
        c->ClearRenderTargetView(view,clear);
        c->Draw(2,13);
        check("ms_alpha_diagonal",exact(c,dst,back,[](int x,int y)->UINT {
            int distance=abs(x-y);
            if(x+y<3 || x+y>=9 || distance>2) return 0;
            return 255u | ((distance==0 ? 172u : distance==1 ? 91u : 10u)<<24);
        }));
        c->RSSetState(nullptr);
        smooth->Release();
    }
    const DXGI_SAMPLE_DESC patterns[]={{2,0},{4,0},{8,0},{16,0},{4,UINT(D3D11_STANDARD_MULTISAMPLE_PATTERN)},
                                      {4,UINT(D3D11_CENTER_MULTISAMPLE_PATTERN)}};
    for (auto sample:patterns) {
        UINT levels=0;
        if (!check("ms_levels",d->CheckMultisampleQualityLevels(color,sample.Count,&levels)==S_OK && levels==1)) break;
        D3D11_TEXTURE2D_DESC t={64,48,1,1,color,sample,D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
        ID3D11Texture2D *target=nullptr;
        ID3D11RenderTargetView *rt=nullptr;
        if (!check("ms_target",d->CreateTexture2D(&t,nullptr,&target)==S_OK && target)) break;
        D3D11_TEXTURE2D_DESC actual = {};
        target->GetDesc(&actual);
        check("ms_desc",actual.SampleDesc.Count==sample.Count && actual.SampleDesc.Quality==sample.Quality);
        if (!check("ms_rtv",d->CreateRenderTargetView(target,nullptr,&rt)==S_OK && rt)) {
            target->Release();
            break;
        }
        D3D11_RENDER_TARGET_VIEW_DESC desc = {};
        rt->GetDesc(&desc);
        check("ms_rtv_desc",desc.ViewDimension==D3D11_RTV_DIMENSION_TEXTURE2DMS && desc.Format==color);
        c->OMSetRenderTargets(1,&rt,nullptr);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->ClearRenderTargetView(rt,clear);
        c->Draw(3,0);
        c->ResolveSubresource(back,0,target,0,color);
        check("ms_edge",exact(c,dst,back,[&](int x,int y)->UINT {
            if (x<2 || y<2 || x+y>11) return 0;
            if (x+y<11) return 0xff0000ff;
            if (sample.Quality==D3D11_CENTER_MULTISAMPLE_PATTERN) return 0;
            if (sample.Count==8) return 0x60000060;
            if (sample.Count==16) return 0x8f00008f;
            return 0x80000080;
        }));
        if (sample.Count==4 && !sample.Quality) {
            ID3D11Texture2D *copy=nullptr,*depth=nullptr;
            ID3D11DepthStencilView *ds=nullptr;
            if (check("ms_copy_object",d->CreateTexture2D(&t,nullptr,&copy)==S_OK && copy)) {
                c->CopySubresourceRegion(copy,0,0,0,0,target,0,nullptr);
                c->ClearRenderTargetView(rt,clear);
                c->CopyResource(target,copy);
                c->ResolveSubresource(back,0,target,0,color);
                check("ms_copy",exact(c,dst,back,[](int x,int y)->UINT {
                    return x<2 || y<2 || x+y>11 ? 0 : x+y<11 ? 0xff0000ff : 0x80000080;
                }));
                copy->Release();
            }
            t.Format=DXGI_FORMAT_D24_UNORM_S8_UINT;
            t.BindFlags=D3D11_BIND_DEPTH_STENCIL;
            if (check("ms_depth",d->CreateTexture2D(&t,nullptr,&depth)==S_OK && depth &&
                d->CreateDepthStencilView(depth,nullptr,&ds)==S_OK && ds)) {
                D3D11_DEPTH_STENCIL_VIEW_DESC dd = {};
                ds->GetDesc(&dd);
                check("ms_dsv_desc",dd.ViewDimension==D3D11_DSV_DIMENSION_TEXTURE2DMS && dd.Format==t.Format);
                c->OMSetRenderTargets(1,&rt,ds);
                c->ClearRenderTargetView(rt,clear);
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH|D3D11_CLEAR_STENCIL,1,0);
                D3D11_QUERY_DESC qd={D3D11_QUERY_OCCLUSION,0};
                ID3D11Query *query=nullptr;
                if (d->CreateQuery(&qd,&query)==S_OK && query) c->Begin(query);
                c->OMSetBlendState(nullptr,nullptr,2);
                c->Draw(3,0);
                c->OMSetBlendState(nullptr,nullptr,~0u);
                c->Draw(3,3);
                UINT64 samples=0;
                if (query) c->End(query);
                check("ms_occlusion",query && queries::wait(c,query,&samples,sizeof(samples)) && samples==128);
                if (query) query->Release();
                c->ResolveSubresource(back,0,target,0,color);
                check("ms_mask_depth",exact(c,dst,back,[](int x,int y)->UINT {
                    return x<2 || y<2 || x+y>11 ? 0 : x+y<11 ? 0xff00bf40 : 0x80008000;
                }));
                // z = (x-2)/8. At x=6 only the two samples left of center
                // pass, and both are inside the diagonal edge at y=5.
                c->ClearRenderTargetView(rt,clear);
                c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,.5625f,0);
                c->Draw(3,10);
                c->ResolveSubresource(back,0,target,0,color);
                check("ms_sloped_depth",exact(c,dst,back,[](int x,int y)->UINT {
                    if (x<2 || x>6 || y<2 || x+y>11) return 0;
                    return x==6 || x+y==11 ? 0x80000080 : 0xff0000ff;
                }));
                c->OMSetRenderTargets(1,&rt,nullptr);
                ds->Release();
            }
            if (depth) depth->Release();
            c->RSSetState(quad);
            c->ClearRenderTargetView(rt,clear);
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
            c->Draw(2,8);
            c->ResolveSubresource(back,0,target,0,color);
            check("ms_quad_line",exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && x<10 && (y==3 || y==4) ? 0xbf0000bf : 0;
            }));
            c->ClearRenderTargetView(rt,clear);
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
            c->Draw(1,0);
            c->ResolveSubresource(back,0,target,0,color);
            check("ms_point",exact(c,dst,back,[](int x,int y)->UINT {
                return (x==1 || x==2) && (y==1 || y==2) ? 0x40000040 : 0;
            }));
            c->RSSetState(nullptr);
        }
        c->OMSetRenderTargets(1,&view,nullptr);
        rt->Release();
        target->Release();
    }
    if (quad) quad->Release();
    srgb(d,c,dst,back);
    c->OMSetRenderTargets(1,&view,nullptr);
    c->IASetVertexBuffers(0,1,&previous,&stride,&offset);
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c->ClearRenderTargetView(view,orange);
    previous->Release();
    vb->Release();
    check("ms_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
