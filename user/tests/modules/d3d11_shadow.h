// The depth pass covers the upper-left half of a 2 by 2 shadow map.
// A second pass reads it through the corresponding typed shader view.
namespace shadow {
struct Formats {
    DXGI_FORMAT storage, depth, read;
};
static const Formats maps[]={
    {DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R32_FLOAT},
    {DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_R24_UNORM_X8_TYPELESS},
    {DXGI_FORMAT_R16_TYPELESS, DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_R16_UNORM}
};

static void ten(ID3D10Device *d) {
    for (auto f:maps) {
        D3D10_TEXTURE2D_DESC t={2,2,1,1,f.storage,{1,0},D3D10_USAGE_DEFAULT,
                                D3D10_BIND_DEPTH_STENCIL|D3D10_BIND_SHADER_RESOURCE};
        ID3D10Texture2D *map=nullptr;
        if (!check("ten_shadow_map",d->CreateTexture2D(&t,nullptr,&map)==S_OK && map)) continue;
        ID3D10DepthStencilView *ds=nullptr;
        ID3D10ShaderResourceView *srv=nullptr;
        D3D10_DEPTH_STENCIL_VIEW_DESC dd={f.depth,D3D10_DSV_DIMENSION_TEXTURE2D};
        D3D10_SHADER_RESOURCE_VIEW_DESC sd={f.read,D3D10_SRV_DIMENSION_TEXTURE2D};
        sd.Texture2D.MipLevels=1;
        check("ten_shadow_dsv",d->CreateDepthStencilView(map,&dd,&ds)==S_OK && ds);
        check("ten_shadow_srv",d->CreateShaderResourceView(map,&sd,&srv)==S_OK && srv);
        if (ds) ds->Release();
        if (srv) srv->Release();
        map->Release();
    }
    D3D10_SAMPLER_DESC s={D3D10_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
        D3D10_TEXTURE_ADDRESS_CLAMP,D3D10_TEXTURE_ADDRESS_CLAMP,D3D10_TEXTURE_ADDRESS_CLAMP,
        0,1,D3D10_COMPARISON_LESS_EQUAL};
    ID3D10SamplerState *sampler=nullptr;
    check("ten_shadow_sampler",d->CreateSamplerState(&s,&sampler)==S_OK && sampler);
    if (sampler) sampler->Release();
}

static ID3D11SamplerState *sampler(ID3D11Device *d,D3D11_FILTER filter,D3D11_COMPARISON_FUNC func,
                                  D3D11_TEXTURE_ADDRESS_MODE address=D3D11_TEXTURE_ADDRESS_CLAMP) {
    D3D11_SAMPLER_DESC s={filter,address,address,address,0,1,func,{1,0,0,0},0,16};
    ID3D11SamplerState *state=nullptr;
    if (check("shadow_sampler",d->CreateSamplerState(&s,&state)==S_OK && state)) {
        D3D11_SAMPLER_DESC actual={};
        state->GetDesc(&actual);
        check("shadow_sampler_desc",actual.ComparisonFunc==func && actual.Filter==filter);
    }
    return state;
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, D3D11_VIEWPORT viewport,
                  const float *orange) {
    using primitives::point;
    const primitives::Vertex vertices[]={point(0,0,1,.25f),point(32,0,1,.25f),point(0,32,1,.25f),
                                         point(2,2),point(10,2),point(2,10)};
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    const float center[]={.5f,.5f,.5f,0},nearTexel[]={.25f,.25f,.5f,0};
    const float equal[]={.25f,.25f,.25f,0},border[]={-.25f,.25f,.5f,0};
    auto cb=make_buffer(d,center,sizeof(center),D3D11_BIND_CONSTANT_BUFFER);
    ID3D11VertexShader *vs=nullptr,*vertex=nullptr;
    ID3D11PixelShader *ps=nullptr,*read=nullptr,*compare=nullptr,*shift=nullptr,*linear=nullptr,*ms=nullptr;
    ID3D11Buffer *prev=nullptr,*pc=nullptr;
    ID3D11SamplerState *old=nullptr;
    UINT stride,offset,sz=sizeof(vertices[0]),zero=0;
    c->IAGetVertexBuffers(0,1,&prev,&stride,&offset);
    c->VSGetShader(&vs,nullptr,nullptr);
    c->PSGetShader(&ps,nullptr,nullptr);
    c->PSGetConstantBuffers(0,1,&pc);
    c->PSGetSamplers(0,1,&old);
    auto pointCmp=sampler(d,D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT,D3D11_COMPARISON_LESS_EQUAL);
    auto linearCmp=sampler(d,D3D11_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,D3D11_COMPARISON_LESS_EQUAL);
    auto reverse=sampler(d,D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT,D3D11_COMPARISON_GREATER);
    auto outside=sampler(d,D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT,D3D11_COMPARISON_LESS,D3D11_TEXTURE_ADDRESS_BORDER);
    auto regular=sampler(d,D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,D3D11_COMPARISON_NEVER);
    bool ok=check("shadow_bindings",vb && cb && vs && ps && prev && pc);
    ok &= check("shadow_read_ps",d->CreatePixelShader(shadowRead40_code,sizeof(shadowRead40_code),nullptr,&read)==S_OK && read);
    ok &= check("shadow_compare_ps",d->CreatePixelShader(shadowCompare40_code,sizeof(shadowCompare40_code),nullptr,&compare)==S_OK && compare);
    ok &= check("shadow_offset_ps",d->CreatePixelShader(shadowOffset_code,sizeof(shadowOffset_code),nullptr,&shift)==S_OK && shift);
    ok &= check("shadow_linear_ps",d->CreatePixelShader(shadowLinear_code,sizeof(shadowLinear_code),nullptr,&linear)==S_OK && linear);
    ok &= check("shadow_ms_ps",d->CreatePixelShader(shadowMS_code,sizeof(shadowMS_code),nullptr,&ms)==S_OK && ms);
    ok &= check("shadow_vs",d->CreateVertexShader(shadowVertex_code,sizeof(shadowVertex_code),nullptr,&vertex)==S_OK && vertex);
    for (auto f:maps) {
        UINT flags=0;
        const UINT required=D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE|
                            D3D11_FORMAT_SUPPORT_SHADER_SAMPLE_COMPARISON|D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD;
        check("shadow_format",d->CheckFormatSupport(f.read,&flags)==S_OK && (flags&required)==required);
        D3D11_TEXTURE2D_DESC t={2,2,1,1,f.depth,{1,0},D3D11_USAGE_DEFAULT,
                                D3D11_BIND_DEPTH_STENCIL|D3D11_BIND_SHADER_RESOURCE};
        check("shadow_typed_bind",d->CreateTexture2D(&t,nullptr,nullptr)==E_INVALIDARG);
        t.Format=f.storage;
        for (UINT n=1;n<=4;n*=4) {
            t.SampleDesc.Count=n;
            ID3D11Texture2D *map=nullptr;
            if (!check("shadow_storage",d->CreateTexture2D(&t,nullptr,&map)==S_OK && map)) continue;
            ID3D11DepthStencilView *ds=nullptr;
            ID3D11ShaderResourceView *srv=nullptr;
            D3D11_DEPTH_STENCIL_VIEW_DESC dd={f.depth,n==1?D3D11_DSV_DIMENSION_TEXTURE2D:D3D11_DSV_DIMENSION_TEXTURE2DMS};
            D3D11_SHADER_RESOURCE_VIEW_DESC sd={f.read,n==1?D3D11_SRV_DIMENSION_TEXTURE2D:D3D11_SRV_DIMENSION_TEXTURE2DMS};
            if (n==1) sd.Texture2D.MipLevels=1;
            check("shadow_no_infer",d->CreateShaderResourceView(map,nullptr,nullptr)==E_INVALIDARG &&
                  d->CreateDepthStencilView(map,nullptr,nullptr)==E_INVALIDARG);
            bool views=check("shadow_dsv",d->CreateDepthStencilView(map,&dd,&ds)==S_OK && ds);
            views &= check("shadow_srv",d->CreateShaderResourceView(map,&sd,&srv)==S_OK && srv);
            dd.Format=f.read;
            sd.Format=f.depth;
            check("shadow_wrong_views",d->CreateDepthStencilView(map,&dd,nullptr)==E_INVALIDARG &&
                  d->CreateShaderResourceView(map,&sd,nullptr)==E_INVALIDARG);
            map->Release();
            if (views && ok && pointCmp && linearCmp && reverse && outside && regular) {
                ds->GetDesc(&dd);
                srv->GetDesc(&sd);
                check("shadow_view_desc",dd.Format==f.depth && sd.Format==f.read);
                c->IASetVertexBuffers(0,1,&vb,&sz,&zero);
                c->PSSetShaderResources(6,1,&srv);
                c->OMSetRenderTargets(0,nullptr,ds);
                ID3D11ShaderResourceView *bound=nullptr;
                c->PSGetShaderResources(6,1,&bound);
                check("shadow_unbound",!bound);
                if (bound) bound->Release();
                c->PSSetShaderResources(6,1,&srv);
                c->PSGetShaderResources(6,1,&bound);
                check("shadow_conflict",!bound);
                if (bound) bound->Release();
                D3D11_VIEWPORT shadowViewport={0,0,2,2,0,1};
                c->RSSetViewports(1,&shadowViewport);
                UINT clear=D3D11_CLEAR_DEPTH;
                if (f.depth==DXGI_FORMAT_D24_UNORM_S8_UINT) clear|=D3D11_CLEAR_STENCIL;
                c->ClearDepthStencilView(ds,clear,.75f,0xdb);
                c->PSSetShader(nullptr,nullptr,0);
                c->Draw(3,0);
                c->RSSetViewports(1,&viewport);
                c->OMSetRenderTargets(1,&view,nullptr);
                UINT slot=n==1?6:5;
                c->PSSetShaderResources(slot,1,&srv);
                auto draw=[&](ID3D11PixelShader *shader,ID3D11SamplerState *state,const float *args,UINT value) {
                    c->ClearRenderTargetView(view,samples::black);
                    c->PSSetShader(shader,nullptr,0);
                    c->PSSetSamplers(2,1,&state);
                    if (args) {
                        c->UpdateSubresource(cb,0,nullptr,args,0,0);
                        c->PSSetConstantBuffers(0,1,&cb);
                    }
                    c->Draw(3,3);
                    return msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                        return x>=2 && y>=2 && x+y<11 ? value : 0;
                    });
                };
                ID3D11ShaderResourceView *empty=nullptr;
                if (n==1) {
                    check("shadow_load",draw(read,nullptr,nullptr,0x40404040));
                    c->PSSetSamplers(0,1,&regular);
                    check("shadow_interpolate",draw(linear,nullptr,center,0x9f9f9f9f));
                    check("shadow_fail",draw(compare,pointCmp,nearTexel,0));
                    check("shadow_equal",draw(compare,pointCmp,equal,0xffffffff));
                    check("shadow_greater",draw(compare,reverse,nearTexel,0xffffffff));
                    check("shadow_pcf",draw(compare,linearCmp,center,0xbfbfbfbf));
                    check("shadow_border",draw(compare,outside,border,0xffffffff));
                    check("shadow_offset",draw(shift,pointCmp,nearTexel,0xffffffff));
                    c->VSSetShaderResources(6,1,&srv);
                    c->VSSetSamplers(2,1,&pointCmp);
                    c->VSSetShader(vertex,nullptr,0);
                    c->PSSetConstantBuffers(0,1,&pc);
                    check("shadow_vertex",draw(ps,nullptr,nullptr,0xff0000ff));
                    c->VSSetShader(vs,nullptr,0);
                    c->VSSetShaderResources(6,1,&empty);
                    ID3D11SamplerState *none=nullptr;
                    c->VSSetSamplers(2,1,&none);
                    ID3D11GeometryShader *gs=nullptr;
                    if (check("gt_compare",d->CreateGeometryShader(gtGeometryShadow40_code,
                              sizeof(gtGeometryShadow40_code),nullptr,&gs)==S_OK && gs)) {
                        c->GSSetShaderResources(6,1,&srv);
                        c->GSSetSamplers(2,1,&pointCmp);
                        c->GSSetShader(gs,nullptr,0);
                        // The restored pixel constant halves the red channel.
                        check("gt_shadow_lit",draw(ps,nullptr,nullptr,0xff80ffff));
                        c->GSSetShader(nullptr,nullptr,0);
                        c->GSSetSamplers(2,1,&none);
                        c->GSSetShaderResources(6,1,&empty);
                    }
                    if (gs) gs->Release();
                    c->PSSetSamplers(0,1,&old);
                } else {
                    check("shadow_ms_load",draw(ms,nullptr,nullptr,0xff40bf00));
                }
                c->PSSetShaderResources(slot,1,&empty);
                c->PSSetShader(ps,nullptr,0);
                c->IASetVertexBuffers(0,1,&prev,&stride,&offset);
                c->ClearRenderTargetView(view,orange);
            }
            if (srv) srv->Release();
            if (ds) ds->Release();
        }
    }
    if (old) old->Release();
    if (pointCmp) pointCmp->Release();
    if (linearCmp) linearCmp->Release();
    if (regular) regular->Release();
    if (outside) outside->Release();
    if (reverse) reverse->Release();
    if (vertex) vertex->Release();
    if (read) read->Release();
    if (ms) ms->Release();
    if (compare) compare->Release();
    if (shift) shift->Release();
    if (linear) linear->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
    if (prev) prev->Release();
    if (pc) pc->Release();
    if (vb) vb->Release();
    if (cb) cb->Release();
    check("shadow_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
