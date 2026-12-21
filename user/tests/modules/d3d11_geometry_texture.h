namespace geometry_texture {
template<class Context,class View,class Sampler>
static bool bindings(Context *c,View *first,View *last,Sampler *sampler) {
    View *views[2]={};
    Sampler *states[2]={};
    c->GSGetShaderResources(126,2,views);
    c->GSGetSamplers(14,2,states);
    bool ok=views[0]==first && views[1]==last && !states[0] && states[1]==sampler;
    for (auto v:views) if (v) v->Release();
    for (auto s:states) if (s) s->Release();
    return ok;
}

static void ten(ID3D10Device *d,bool newer) {
    ID3D10GeometryShader *gs=nullptr;
    if (check("ten_gt_level",d->CreateGeometryShader(gtGeometryLevel40_code,
              sizeof(gtGeometryLevel40_code),&gs)==S_OK && gs)) {
        ID3D10Texture2D *t=nullptr;
        ID3D10ShaderResourceView *srv=nullptr,*empty=nullptr;
        ID3D10SamplerState *s=nullptr,*none=nullptr;
        D3D10_TEXTURE2D_DESC desc={2,2,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},
                                   D3D10_USAGE_DEFAULT,D3D10_BIND_SHADER_RESOURCE};
        D3D10_SAMPLER_DESC sd={D3D10_FILTER_MIN_MAG_MIP_POINT,D3D10_TEXTURE_ADDRESS_WRAP,
            D3D10_TEXTURE_ADDRESS_WRAP,D3D10_TEXTURE_ADDRESS_WRAP,0,1,D3D10_COMPARISON_NEVER,{},0,8};
        if (check("ten_gt_objects",d->CreateTexture2D(&desc,nullptr,&t)==S_OK && t &&
                  d->CreateShaderResourceView(t,nullptr,&srv)==S_OK && srv &&
                  d->CreateSamplerState(&sd,&s)==S_OK && s)) {
            d->GSSetShaderResources(127,1,&srv);
            d->GSSetSamplers(15,1,&s);
            check("ten_gt_get",bindings(d,empty,srv,s));
            d->GSSetShaderResources(127,1,&empty);
            d->GSSetSamplers(15,1,&none);
            check("ten_gt_clear",bindings(d,empty,empty,none));
        }
        if (s) s->Release();
        if (srv) srv->Release();
        if (t) t->Release();
    }
    if (gs) gs->Release();
    gs=nullptr;
    HRESULT hr=d->CreateGeometryShader(gtGeometryMS_code,sizeof(gtGeometryMS_code),&gs);
    check("ten_gt_ms",newer ? hr==S_OK && gs : hr==E_INVALIDARG && !gs);
    if (gs) gs->Release();
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back,ID3D11Buffer *cb) {
    ID3D11GeometryShader *load=nullptr,*level=nullptr,*info=nullptr,*array=nullptr,*buffer=nullptr;
    auto create=[&](const char *name,const auto &code,ID3D11GeometryShader **out) {
        return check(name,d->CreateGeometryShader(code,sizeof(code),nullptr,out)==S_OK && *out);
    };
    bool ok=create("gt_load",gtGeometryLoad40_code,&load);
    ok &= create("gt_level",gtGeometryLevel40_code,&level);
    ok &= create("gt_info",gtGeometryInfo40_code,&info);
    ok &= create("gt_array",gtGeometryArray40_code,&array);
    ok &= create("gt_buffer",gtGeometryBuffer40_code,&buffer);
    ID3D11PixelShader *ps=nullptr;
    ID3D11ShaderResourceView *all=nullptr,*tail=nullptr,*empty=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    ID3D11SamplerState *wrap=nullptr,*clamp=nullptr,*none=nullptr;
    ID3D11Texture2D *t=nullptr;
    // pixel40 swaps red and blue, so the input RGBA bytes match the BGRA readback.
    const UINT top[16]={0xff776655},low[]={0xff112233,0xff445566,0xff778899,0xffaabbcc};
    D3D11_SUBRESOURCE_DATA init[]={{top,16},{low,8}};
    D3D11_TEXTURE2D_DESC desc={4,4,2,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                              D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_RENDER_TARGET};
    D3D11_SHADER_RESOURCE_VIEW_DESC sub={desc.Format,D3D11_SRV_DIMENSION_TEXTURE2D};
    sub.Texture2D={1,1};
    D3D11_SAMPLER_DESC sd={D3D11_FILTER_MIN_MAG_MIP_POINT,D3D11_TEXTURE_ADDRESS_WRAP,
        D3D11_TEXTURE_ADDRESS_WRAP,D3D11_TEXTURE_ADDRESS_WRAP,0,1,D3D11_COMPARISON_NEVER,{},0,8};
    ok &= check("gt_views",d->CreateTexture2D(&desc,init,&t)==S_OK && t &&
        d->CreateRenderTargetView(t,nullptr,&rt)==S_OK && rt &&
        d->CreateShaderResourceView(t,nullptr,&all)==S_OK && all &&
        d->CreateShaderResourceView(t,&sub,&tail)==S_OK && tail);
    ok &= check("gt_wrap",d->CreateSamplerState(&sd,&wrap)==S_OK && wrap);
    sd.AddressU=D3D11_TEXTURE_ADDRESS_CLAMP;
    ok &= check("gt_clamp",d->CreateSamplerState(&sd,&clamp)==S_OK && clamp);
    ok &= check("gt_pixel",d->CreatePixelShader(pixel40_code,sizeof(pixel40_code),nullptr,&ps)==S_OK && ps);
    if (ok) {
        const float white[]={1,1,1,1};
        c->UpdateSubresource(cb,0,nullptr,white,0,0);
        c->PSSetShader(ps,nullptr,0);
        auto draw=[&](const char *name,ID3D11GeometryShader *gs,UINT color) {
            c->GSSetShader(gs,nullptr,0);
            c->ClearRenderTargetView(view,samples::black);
            c->Draw(3,0);
            check(name,msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return branching::inside(x,y) ? color : 0;
            }));
            c->GSSetShader(nullptr,nullptr,0);
        };
        ID3D11ShaderResourceView *pair[]={tail,all};
        ID3D11SamplerState *states[]={nullptr,wrap};
        c->GSSetShaderResources(126,2,pair);
        c->GSSetSamplers(14,2,states);
        c->VSSetShaderResources(127,1,&tail);
        c->PSSetShaderResources(127,1,&tail);
        c->VSSetSamplers(15,1,&clamp);
        c->PSSetSamplers(15,1,&clamp);
        check("gt_independent",bindings(c,tail,all,wrap));
        draw("gt_offset",load,low[1]);
        draw("gt_wrapped",level,low[0]);
        c->GSSetSamplers(15,1,&clamp);
        draw("gt_clamped",level,low[1]);
        draw("gt_dimensions",info,0xff808080);
        c->VSSetShaderResources(127,1,&empty);
        c->PSSetShaderResources(127,1,&empty);
        c->VSSetSamplers(15,1,&none);
        c->PSSetSamplers(15,1,&none);
        c->OMSetRenderTargets(1,&rt,nullptr);
        check("gt_evict",bindings(c,tail,empty,clamp));
        c->GSSetShaderResources(126,2,pair);
        check("gt_conflict",bindings(c,tail,empty,clamp));
        c->OMSetRenderTargets(1,&view,nullptr);
        draw("gt_unbound",load,0);
        c->GSSetShaderResources(127,1,&tail);
        draw("gt_mip_oob",load,0);
        draw("gt_tail",info,0xff400000);
        ID3D11ShaderResourceView *off[2]={};
        c->GSSetShaderResources(126,2,off);
        c->GSSetSamplers(15,1,&none);
        check("gt_clear",bindings(c,empty,empty,none));

        desc.Width=desc.Height=2;
        desc.MipLevels=1;
        desc.ArraySize=2;
        ID3D11Texture2D *layers=nullptr;
        ID3D11ShaderResourceView *src=nullptr;
        if (check("gt_layers",d->CreateTexture2D(&desc,init,&layers)==S_OK && layers &&
                  d->CreateShaderResourceView(layers,nullptr,&src)==S_OK && src)) {
            c->GSSetShaderResources(13,1,&src);
            src->Release();
            src=nullptr;
            draw("gt_slice",array,low[0]);
            c->GSSetShaderResources(13,1,&empty);
        }
        if (src) src->Release();
        if (layers) layers->Release();

        const float data[][4]={{0},{1,0,0,1},{0,1,0,1}};
        auto table=make_buffer(d,data,sizeof(data),D3D11_BIND_SHADER_RESOURCE);
        sub.Format=DXGI_FORMAT_R32G32B32A32_FLOAT;
        sub.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;
        sub.Buffer.FirstElement=1;
        sub.Buffer.NumElements=2;
        src=nullptr;
        if (check("gt_table",table && d->CreateShaderResourceView(table,&sub,&src)==S_OK && src)) {
            c->GSSetShaderResources(127,1,&src);
            draw("gt_element",buffer,0xff00ff00);
            c->GSSetShaderResources(127,1,&empty);
        }
        if (src) src->Release();
        if (table) table->Release();
    }
    if (ps) ps->Release();
    ID3D11GeometryShader *shaders[]={load,level,info,array,buffer};
    for (auto gs:shaders) if (gs) gs->Release();
    if (wrap) wrap->Release();
    if (clamp) clamp->Release();
    if (all) all->Release();
    if (tail) tail->Release();
    if (rt) rt->Release();
    if (t) t->Release();
}
}
