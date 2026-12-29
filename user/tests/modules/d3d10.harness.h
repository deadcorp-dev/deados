// Exercise the SDK interfaces directly, including their distinct COM slots.
namespace ten {
static_assert(sizeof(D3D10_BUFFER_DESC) == 20 && offsetof(D3D10_BUFFER_DESC, MiscFlags) == 16);
static_assert(sizeof(D3D10_TEXTURE2D_DESC) == 44 && offsetof(D3D10_TEXTURE2D_DESC, Usage) == 28);
static_assert(sizeof(D3D10_MAPPED_TEXTURE2D) == 2 * sizeof(void *) && offsetof(D3D10_MAPPED_TEXTURE2D, RowPitch) == sizeof(void *));
static_assert(sizeof(D3D10_RENDER_TARGET_VIEW_DESC) == 20 && sizeof(D3D10_VIEWPORT) == 24);
static_assert(sizeof(D3D10_SUBRESOURCE_DATA) == sizeof(void *) + 8 && sizeof(D3D10_INPUT_ELEMENT_DESC) == sizeof(void *) + 24);

static ID3D10Buffer *buffer(ID3D10Device *d, const void *data, UINT size, UINT bind) {
    D3D10_BUFFER_DESC b = {size,D3D10_USAGE_IMMUTABLE,bind};
    D3D10_SUBRESOURCE_DATA init = {data};
    ID3D10Buffer *out = nullptr;
    if (d->CreateBuffer(&b,&init,&out) != S_OK) return nullptr;
    return out;
}

static_assert(sizeof(D3D10_SAMPLER_DESC)==52 && offsetof(D3D10_SAMPLER_DESC,BorderColor)==28);
static_assert(sizeof(D3D10_DEPTH_STENCIL_DESC)==52 && offsetof(D3D10_DEPTH_STENCIL_DESC,FrontFace)==20);
static_assert(sizeof(D3D10_DEPTH_STENCIL_VIEW_DESC)==20 && offsetof(D3D10_DEPTH_STENCIL_VIEW_DESC,Texture2D)==8);
static_assert(sizeof(D3D10_BLEND_DESC)==68 && offsetof(D3D10_BLEND_DESC,RenderTargetWriteMask)==60);
static_assert(sizeof(D3D10_BLEND_DESC1)==264 && offsetof(D3D10_BLEND_DESC1,RenderTarget)==8);
static_assert(sizeof(D3D10_SHADER_RESOURCE_VIEW_DESC)==24 && sizeof(D3D10_SHADER_RESOURCE_VIEW_DESC1)==24);

static bool sampled(ID3D10Device *d, ID3D10Texture2D *read, ID3D10Texture2D *back, UINT value) {
    d->CopyResource(read,back);
    D3D10_MAPPED_TEXTURE2D m = {};
    if (read->Map(0,D3D10_MAP_READ,0,&m)!=S_OK) return false;
    bool ok = true;
    for (UINT y=0;y<48;y++) {
        auto row = (const UINT *)((const BYTE *)m.pData+y*m.RowPitch);
        for (UINT x=0;x<64;x++) {
            bool inside = y>=8 && y<40 && (x%8-1)<6 && (y%8-1)<6;
            ok &= row[x]==(inside ? value : 0xff000000u);
        }
    }
    read->Unmap(0);
    return ok;
}

// Keep every child alive until the pipeline has been cleared.
// Exercise the device slot on both 10.0 and 10.1 through a nonsquare
// RGBA8 chain that crosses a padded subresource boundary.
static bool mip_chain(ID3D10Device *d) {
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10ShaderResourceView *srv=nullptr;
    D3D10_TEXTURE2D_DESC t = {8,2,4,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D10_USAGE_DEFAULT,
                             D3D10_BIND_SHADER_RESOURCE|D3D10_BIND_RENDER_TARGET,0,
                             D3D10_RESOURCE_MISC_GENERATE_MIPS};
    bool ok = d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
              d->CreateShaderResourceView(image,nullptr,&srv)==S_OK && srv;
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=t.MiscFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    if (ok && d->CreateTexture2D(&t,nullptr,&read)==S_OK && read) {
        UINT pixels[16];
        for (UINT i=0;i<16;++i) pixels[i]=0x20103040+0x00020202*i;
        d->UpdateSubresource(image,0,nullptr,pixels,32,0);
        d->GenerateMips(srv);
        d->CopyResource(read,image);
        for (UINT m=1;m<=3;++m) {
            D3D10_MAPPED_TEXTURE2D map={};
            if (read->Map(m,D3D10_MAP_READ,0,&map)!=S_OK) { ok=false; break; }
            for (UINT x=0;x<(8u>>m);++x) {
                UINT v=7+((2*x+1)<<m);
                ok &= ((UINT *)map.pData)[x]==0x20103040+v*0x010101;
            }
            read->Unmap(m);
        }
    } else ok=false;
    if (read) read->Release();
    if (srv) srv->Release();
    if (image) image->Release();
    return ok;
}

static void sample(ID3D10Device *d, bool newer, ID3D10RenderTargetView *view,
                   ID3D10Texture2D *read, ID3D10Texture2D *back) {
    ID3D10Texture2D *texture=nullptr,*depth=nullptr;
    ID3D10DepthStencilView *dsv=nullptr;
    ID3D10ShaderResourceView *srv=nullptr;
    ID3D10SamplerState *sampler=nullptr;
    ID3D10DepthStencilState *ds=nullptr;
    ID3D10BlendState *blend=nullptr;
    ID3D10PixelShader *ps=nullptr;
    UINT texel=0xff203080;
    D3D10_SUBRESOURCE_DATA init={&texel,4,4};
    D3D10_TEXTURE2D_DESC t = {1,1,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE};
    bool ok=d->CreateTexture2D(&t,&init,&texture)==S_OK && texture;
    D3D10_SHADER_RESOURCE_VIEW_DESC sv={t.Format,D3D10_SRV_DIMENSION_TEXTURE2D};
    sv.Texture2D.MipLevels=1;
    ok &= texture && d->CreateShaderResourceView(texture,&sv,&srv)==S_OK && srv;
    D3D10_SAMPLER_DESC sd={};
    sd.AddressU=sd.AddressV=sd.AddressW=D3D10_TEXTURE_ADDRESS_CLAMP;
    sd.ComparisonFunc=D3D10_COMPARISON_NEVER;
    sd.MaxAnisotropy=1;
    sd.MaxLOD=D3D10_FLOAT32_MAX;
    ok &= d->CreateSamplerState(&sd,&sampler)==S_OK && sampler;
    ok &= d->CreatePixelShader(textured40_code,sizeof(textured40_code),&ps)==S_OK && ps;
    check("ten_sample_resources",ok);
    t.Width=64; t.Height=48; t.Format=DXGI_FORMAT_D32_FLOAT;
    t.Usage=D3D10_USAGE_DEFAULT; t.BindFlags=D3D10_BIND_DEPTH_STENCIL;
    D3D10_DEPTH_STENCIL_VIEW_DESC dv={t.Format,D3D10_DSV_DIMENSION_TEXTURE2D};
    D3D10_DEPTH_STENCIL_DESC dd={};
    dd.DepthEnable=TRUE; dd.DepthWriteMask=D3D10_DEPTH_WRITE_MASK_ALL;
    dd.DepthFunc=D3D10_COMPARISON_LESS;
    ok &= d->CreateTexture2D(&t,nullptr,&depth)==S_OK && depth && d->CreateDepthStencilView(depth,&dv,&dsv)==S_OK && dsv;
    ok &= d->CreateDepthStencilState(&dd,&ds)==S_OK && ds;
    check("ten_depth_resources",ok);
    D3D10_BLEND_DESC bd={};
    bd.SrcBlend=bd.DestBlend=bd.SrcBlendAlpha=bd.DestBlendAlpha=D3D10_BLEND_ONE;
    bd.BlendOp=bd.BlendOpAlpha=D3D10_BLEND_OP_ADD;
    for (UINT i=0;i<8;i++) { bd.BlendEnable[i]=TRUE; bd.RenderTargetWriteMask[i]=15; }
    ok &= d->CreateBlendState(&bd,&blend)==S_OK && blend;
    if (check("ten_blend",ok)) {
        struct { D3D10_DEPTH_STENCIL_VIEW_DESC desc; UINT guard; } got={{},37};
        dsv->GetDesc(&got.desc);
        check("ten_depth_size",got.guard==37 && got.desc.ViewDimension==dv.ViewDimension &&
              got.desc.Format==dv.Format && got.desc.Texture2D.MipSlice==0);
        D3D10_SHADER_RESOURCE_VIEW_DESC sr={};
        srv->GetDesc(&sr);
        check("ten_srv",sr.Format==sv.Format && sr.ViewDimension==sv.ViewDimension && sr.Texture2D.MipLevels==1);
        D3D10_BLEND_DESC b={};
        blend->GetDesc(&b);
        check("ten_blend_desc",b.BlendEnable[0] && b.SrcBlend==bd.SrcBlend && b.RenderTargetWriteMask[0]==15);
        if (newer) {
            ID3D10Device1 *dev=static_cast<ID3D10Device1 *>(d);
            ID3D10ShaderResourceView1 *view1=nullptr;
            if (check("ten1_srv",dev->CreateShaderResourceView1(texture,nullptr,&view1)==S_OK && view1)) {
                D3D10_SHADER_RESOURCE_VIEW_DESC1 desc={};
                view1->GetDesc1(&desc);
                check("ten1_srv_desc",desc.Format==sv.Format && desc.Texture2D.MipLevels==1);
                view1->Release();
            }
            static D3D10_BLEND_DESC1 b1;
            auto &r=b1.RenderTarget[0];
            r.BlendEnable=TRUE; r.SrcBlend=r.DestBlend=r.SrcBlendAlpha=r.DestBlendAlpha=D3D10_BLEND_ONE;
            r.BlendOp=r.BlendOpAlpha=D3D10_BLEND_OP_ADD; r.RenderTargetWriteMask=15;
            ID3D10BlendState1 *state=nullptr;
            if (check("ten1_blend",dev->CreateBlendState1(&b1,&state)==S_OK && state)) {
                D3D10_BLEND_DESC1 result;
                state->GetDesc1(&result);
                check("ten1_blend_desc",result.RenderTarget[0].BlendEnable && result.RenderTarget[0].RenderTargetWriteMask==15);
                state->Release();
            }
        }
        d->OMSetRenderTargets(1,&view,dsv);
        d->OMSetDepthStencilState(ds,0);
        d->PSSetShader(ps);
        d->PSSetShaderResources(0,1,&srv);
        d->PSSetSamplers(0,1,&sampler);
        ID3D10ShaderResourceView *bound=nullptr;
        ID3D10SamplerState *filter=nullptr;
        d->PSGetShaderResources(0,1,&bound);
        d->PSGetSamplers(0,1,&filter);
        check("ten_sampler_bindings",bound==srv && filter==sampler);
        if (bound) bound->Release();
        if (filter) filter->Release();
        const float black[]={0,0,0,1};
        d->ClearRenderTargetView(view,black);
        d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,0,0);
        d->DrawIndexedInstanced(6,32,0,0,0);
        check("ten_hidden",sampled(d,read,back,0xff000000));
        D3D10_QUERY_DESC occlusion={D3D10_QUERY_OCCLUSION};
        ID3D10Query *samples=nullptr;
        if (check("ten_prepass_query",d->CreateQuery(&occlusion,&samples)==S_OK && samples)) {
            d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
            d->PSSetShader(nullptr);
            d->OMSetRenderTargets(0,nullptr,dsv);
            samples->Begin();
            queries::timed<ID3D10Query,D3D10_QUERY_DESC,D3D10_QUERY_DATA_TIMESTAMP_DISJOINT>(
                d,nullptr,{D3D10_QUERY_TIMESTAMP},{D3D10_QUERY_TIMESTAMP_DISJOINT},
                [&]{d->DrawIndexedInstanced(6,32,0,0,0);});
            samples->End();
            UINT64 total=0;
            check("ten_depth_only",queries::ready([&]{return samples->GetData(&total,8,0);}) && total==32*36);
            d->PSSetShader(ps);
            d->OMSetRenderTargets(1,&view,dsv);
            d->DrawIndexedInstanced(6,32,0,0,0);
            check("ten_prepass",sampled(d,read,back,0xff000000));
            samples->Release();
        }
        d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
        d->DrawIndexedInstanced(6,32,0,0,0);
        check("ten_sampled",sampled(d,read,back,newer?0xff403020:0xff203040));
        ID3D10Texture2D *encoded=nullptr;
        ID3D10ShaderResourceView *color=nullptr;
        UINT pixel=0x808040ff;
        D3D10_SUBRESOURCE_DATA bytes={&pixel,4,4};
        D3D10_TEXTURE2D_DESC desc={1,1,1,1,DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,{1,0},
                                   D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE};
        if(check("ten_srgb",d->CreateTexture2D(&desc,&bytes,&encoded)==S_OK && encoded &&
                 d->CreateShaderResourceView(encoded,nullptr,&color)==S_OK && color)) {
            d->PSSetShaderResources(0,1,&color);
            d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
            d->DrawIndexedInstanced(6,32,0,0,0);
            check(newer?"ten1_srgb_pixels":"ten_srgb_pixels",sampled(d,read,back,newer?0x80800d37:0x80370d80));
            d->PSSetShaderResources(0,1,&srv);
            ID3D10PixelShader *pair=nullptr;
            const BYTE *code=newer?combined_code:combined40_code;
            SIZE_T length=newer?sizeof(combined_code):sizeof(combined40_code);
            if(check(newer?"ten1_pair_shader":"ten_pair_shader",
                     d->CreatePixelShader(code,length,&pair)==S_OK && pair)) {
                // Add a linear sample to the tinted, decoded sRGB input.
                ID3D10ShaderResourceView *maps[2]={color,srv};
                ID3D10SamplerState *filters[2]={sampler,sampler};
                d->PSSetShader(pair);
                d->PSSetShaderResources(126,2,maps);
                d->PSSetSamplers(14,2,filters);
                d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
                d->DrawIndexedInstanced(6,32,0,0,0);
                check(newer?"ten1_pair_pixels":"ten_pair_pixels",
                      sampled(d,read,back,newer?0xffff3d57:0xff573dff));
                maps[0]=maps[1]=nullptr;
                filters[0]=filters[1]=nullptr;
                d->PSSetShaderResources(126,2,maps);
                d->PSSetSamplers(14,2,filters);
                d->PSSetShader(ps);
            }
            if(pair) pair->Release();
        }
        if(color) color->Release();
        if(encoded) encoded->Release();
        for(auto f:bc::formats) {
            UINT flags=0;
            const UINT required=D3D10_FORMAT_SUPPORT_TEXTURE2D|D3D10_FORMAT_SUPPORT_MIP|
                D3D10_FORMAT_SUPPORT_SHADER_LOAD|D3D10_FORMAT_SUPPORT_SHADER_SAMPLE|D3D10_FORMAT_SUPPORT_CPU_LOCKABLE;
            check("ten_bc_support",d->CheckFormatSupport(f,&flags)==S_OK && (flags&required)==required &&
                  !(flags&(D3D10_FORMAT_SUPPORT_RENDER_TARGET|D3D10_FORMAT_SUPPORT_MIP_AUTOGEN)));
            ID3D10Texture2D *image=nullptr,*copy=nullptr;
            ID3D10ShaderResourceView *compressed=nullptr;
            UINT words[4];
            bc::fill(words,f,1);
            D3D10_SUBRESOURCE_DATA data={words,bc::pitch(f),bc::pitch(f)};
            D3D10_TEXTURE2D_DESC desc={4,4,1,1,f,{1,0},D3D10_USAGE_IMMUTABLE,D3D10_BIND_SHADER_RESOURCE};
            bool valid=d->CreateTexture2D(&desc,&data,&image)==S_OK && image &&
                    d->CreateShaderResourceView(image,nullptr,&compressed)==S_OK && compressed;
            desc.Usage=D3D10_USAGE_STAGING;
            desc.BindFlags=0;
            desc.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
            valid &= d->CreateTexture2D(&desc,nullptr,&copy)==S_OK && copy;
            if(check("ten_bc_resources",valid)){
                d->CopyResource(copy,image);
                D3D10_MAPPED_TEXTURE2D m={};
                if(check("ten_bc_map",copy->Map(0,D3D10_MAP_READ,0,&m)==S_OK)){
                    bool same=m.RowPitch>=bc::pitch(f);
                    for(UINT j=0;j<bc::pitch(f)/4;j++) same &= ((UINT*)m.pData)[j]==words[j];
                    check("ten_bc_bytes",same);
                    copy->Unmap(0);
                }
                d->PSSetShaderResources(0,1,&compressed);
                d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
                d->DrawIndexedInstanced(6,32,0,0,0);
                // The bound tint halves red in the textured shader.
                UINT expected=bc::pixel(f,1,newer,true);
                check(newer?"ten1_bc_pixels":"ten_bc_pixels",sampled(d,read,back,expected));
                d->PSSetShaderResources(0,1,&srv);
            }
            if(compressed) compressed->Release();
            if(copy) copy->Release();
            if(image) image->Release();
        }
        d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
        d->DrawIndexedInstanced(6,32,0,0,0);
        d->OMSetBlendState(blend,nullptr,~0u);
        d->ClearDepthStencilView(dsv,D3D10_CLEAR_DEPTH,1,0);
        d->DrawIndexedInstanced(6,32,0,0,0);
        check("ten_added",sampled(d,read,back,newer?0xff806040:0xff406080));
    }
    d->ClearState();
    if (ps) ps->Release();
    if (sampler) sampler->Release();
    if (ds) ds->Release();
    if (blend) blend->Release();
    if (srv) srv->Release();
    if (dsv) dsv->Release();
    if (depth) depth->Release();
    if (texture) texture->Release();
}

static void stream_test(ID3D10Device *d, const void *code, SIZE_T length) {
    D3D10_SO_DECLARATION_ENTRY entries[] = {
        {"SV_Position",0,0,4,0},{"COLOR",0,0,2,0}};
    ID3D10GeometryShader *s = nullptr;
    if (!check("ten_so_create",d->CreateGeometryShaderWithStreamOutput(
            code,length,entries,2,24,&s)==S_OK && s)) return;
    float blank[28];
    for (auto &x:blank) x=7;
    D3D10_BUFFER_DESC desc = {sizeof(blank),D3D10_USAGE_DEFAULT,D3D10_BIND_STREAM_OUTPUT};
    D3D10_SUBRESOURCE_DATA init = {blank};
    ID3D10Buffer *a = nullptr, *stage = nullptr;
    if (check("ten_so_buffer",d->CreateBuffer(&desc,&init,&a)==S_OK && a)) {
        UINT offset = 16;
        d->GSSetShader(s);
        d->SOSetTargets(1,&a,&offset);
        ID3D10Buffer *bound = nullptr;
        UINT start = 0;
        d->SOGetTargets(1,&bound,&start);
        check("ten_so_begin",bound==a && start==UINT(-1));
        if (bound) bound->Release();
        D3D10_QUERY_DESC stats={D3D10_QUERY_SO_STATISTICS};
        D3D10_QUERY_DESC test={D3D10_QUERY_SO_OVERFLOW_PREDICATE};
        D3D10_QUERY_DESC count={D3D10_QUERY_OCCLUSION};
        ID3D10Query *q=nullptr, *samples=nullptr;
        ID3D10Predicate *overflow=nullptr;
        if (check("ten_queries",d->CreateQuery(&stats,&q)==S_OK && q &&
                d->CreatePredicate(&test,&overflow)==S_OK && overflow &&
                d->CreateQuery(&count,&samples)==S_OK && samples)) {
            D3D10_QUERY_DESC got={};
            q->GetDesc(&got);
            check("ten_query_desc",got.Query==stats.Query && !got.MiscFlags &&
                  q->GetDataSize()==16 && overflow->GetDataSize()==4 && samples->GetDataSize()==8);
            ID3D10Asynchronous *base=nullptr;
            check("ten_async",q->QueryInterface(IID_PPV_ARGS(&base))==S_OK && base==q);
            if (base) base->Release();
            samples->Begin();
            q->Begin();
            overflow->Begin();
            d->DrawIndexed(6,0,0);
            overflow->End();
            q->End();
            samples->End();
            D3D10_QUERY_DATA_SO_STATISTICS s={};
            BOOL b=0;
            UINT64 total=0;
            check("ten_query_poll",queries::ready([&]{return q->GetData(nullptr,0,0);}));
            check("ten_query_stats",q->GetData(&s,sizeof(s),D3D10_ASYNC_GETDATA_DONOTFLUSH)==S_OK &&
                  s.NumPrimitivesWritten==1 && s.PrimitivesStorageNeeded==2);
            check("ten_query_overflow",queries::ready([&]{return overflow->GetData(&b,4,0);}) && b==TRUE);
            check("ten_query_samples",queries::ready([&]{return samples->GetData(&total,8,0);}) && total==36);
            samples->Begin();
            d->SetPredication(overflow,TRUE);
            ID3D10Predicate *bound_pred=nullptr;
            BOOL value=0;
            d->GetPredication(&bound_pred,&value);
            check("ten_predicate",bound_pred==overflow && value==TRUE);
            if (bound_pred) bound_pred->Release();
            d->DrawIndexed(6,0,0);
            d->SetPredication(nullptr,FALSE);
            samples->End();
            check("ten_skipped",queries::ready([&]{return samples->GetData(&total,8,0);}) && !total);
        } else d->DrawIndexed(6,0,0);
        if (overflow) overflow->Release();
        if (samples) samples->Release();
        if (q) q->Release();
        d->SOGetTargets(1,&bound,&start);
        check("ten_so_bound",bound==a);
        check("ten_so_append",start==UINT(-1));
        if (bound) bound->Release();
        d->SOSetTargets(0,nullptr,nullptr);
        d->GSSetShader(nullptr);
        desc.BindFlags = 0;
        desc.Usage = D3D10_USAGE_STAGING;
        desc.CPUAccessFlags = D3D10_CPU_ACCESS_READ;
        if (check("ten_so_stage",d->CreateBuffer(&desc,nullptr,&stage)==S_OK && stage)) {
            d->CopyResource(stage,a);
            void *data = nullptr;
            bool ok = stage->Map(D3D10_MAP_READ,0,&data)==S_OK;
            if (ok) {
                static const float expected[] = {
                    7,7,7,7, -.96875f,.9375f,0,1,1,1, -.78125f,.9375f,0,1,1,1,
                    -.96875f,.5625f,0,1,1,1, 7,7,7,7,7,7};
                for (UINT i=0;i<28;i++) ok &= ((float *)data)[i]==expected[i];
                stage->Unmap();
            }
            check("ten_so_bytes",ok);
            stage->Release();
        }
        a->Release();
    }
    s->Release();
}

static void draw(ID3D10Device *d, IDXGISwapChain *chain, bool newer) {
    shadow::ten(d);
    cascades::ten(d);
    layers::ten(d);
    viewports::ten(d);
    frequency::ten(d,newer);
    mrt::ten(d);
    for (const auto &f:float_target::formats) float_target::ten(d,f);
    rgb10::ten(d);
    depth16::ten(d);
    for (const auto &f:unorm_target::formats) unorm_target::ten(d,f);
    cubemap::ten(d,newer);
    volume::ten(d);
    texture1d::ten(d);
    ID3D10Device *owner = nullptr;
    check(newer ? "ten1_mips" : "ten_mips", mip_chain(d));
    check("ten_owner",chain->GetDevice(IID_PPV_ARGS(&owner)) == S_OK && owner == d);
    if (owner) owner->Release();
    ID3D10Texture2D *back = nullptr, *read = nullptr;
    ID3D10RenderTargetView *view = nullptr;
    ID3D10VertexShader *vs = nullptr;
    ID3D10PixelShader *ps = nullptr;
    const auto *v = newer ? tiles_code : tiles40_code;
    const auto *p = newer ? pixel_code : pixel40_code;
    check("ten_vs",d->CreateVertexShader(v,newer ? sizeof(tiles_code) : sizeof(tiles40_code),&vs) == S_OK && vs);
    check("ten_ps",d->CreatePixelShader(p,newer ? sizeof(pixel_code) : sizeof(pixel40_code),&ps) == S_OK && ps);
    D3D10_TEXTURE2D_DESC t = {64,48,1,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D10_USAGE_STAGING,0,D3D10_CPU_ACCESS_READ};
    if (!newer) t.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    const WORD indices[] = {0,1,2,2,1,3};
    const float tint[] = {.5f,1,1,1};
    auto cb = buffer(d,tint,sizeof(tint),D3D10_BIND_CONSTANT_BUFFER);
    auto ib = buffer(d,indices,sizeof(indices),D3D10_BIND_INDEX_BUFFER);
    if (check("ten_resources",vs && ps && cb && ib && chain->GetBuffer(0,IID_PPV_ARGS(&back)) == S_OK && back
        && d->CreateRenderTargetView(back,nullptr,&view) == S_OK && view
        && d->CreateTexture2D(&t,nullptr,&read) == S_OK && read)) {
        D3D10_VIEWPORT vp = {0,8,64,32,0,1};
        d->RSSetViewports(1,&vp);
        d->OMSetRenderTargets(1,&view,nullptr);
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        d->IASetIndexBuffer(ib,DXGI_FORMAT_R16_UINT,0);
        d->VSSetShader(vs);
        d->PSSetShader(ps);
        d->PSSetConstantBuffers(0,1,&cb);
        stream_test(d,v,newer ? sizeof(tiles_code) : sizeof(tiles40_code));
        ID3D10VertexShader *bound = nullptr;
        d->VSGetShader(&bound);
        check("ten_bound", bound == vs);
        if (bound) bound->Release();
        ID3D10Resource *target = nullptr;
        view->GetResource(&target);
        check("ten_target",target == back);
        if (target) target->Release();
        D3D10_RENDER_TARGET_VIEW_DESC desc = {};
        view->GetDesc(&desc);
        check("ten_view", desc.Format == t.Format && desc.ViewDimension == D3D10_RTV_DIMENSION_TEXTURE2D);
        D3D10_TEXTURE2D_DESC td = {};
        read->GetDesc(&td);
        check("ten_desc",td.Width==64 && td.Height==48 && td.Usage==D3D10_USAGE_STAGING);
        const float black[] = {0,0,0,1};
        d->ClearRenderTargetView(view,black);
        d->DrawIndexedInstanced(6,32,0,0,0);
        d->CopyResource(read,back);
        D3D10_MAPPED_TEXTURE2D m = {};
        if (check("ten_map",read->Map(0,D3D10_MAP_READ,0,&m)==S_OK && m.pData)) {
            check("ten_grid",ids::grid(m,32,false,0,!newer));
            read->Unmap(0);
        }
        d->ClearRenderTargetView(view,black);
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        d->DrawInstanced(4,32,0,0);
        d->CopyResource(read,back);
        if (check("ten_strip_map",read->Map(0,D3D10_MAP_READ,0,&m)==S_OK && m.pData)) {
            check("ten_strip_grid",ids::grid(m,32,false,0,!newer));
            read->Unmap(0);
        }
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        UINT quality=0;
        if (check("ten_ms_quality",d->CheckMultisampleQualityLevels(t.Format,4,&quality)==S_OK && quality==1)) {
            auto md=t;
            md.SampleDesc.Count=4;
            md.Usage=D3D10_USAGE_DEFAULT;
            md.CPUAccessFlags=0;
            md.BindFlags=D3D10_BIND_RENDER_TARGET|D3D10_BIND_SHADER_RESOURCE;
            ID3D10Texture2D *multi=nullptr;
            ID3D10RenderTargetView *rt=nullptr;
            if (check("ten_ms_target",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                d->CreateRenderTargetView(multi,nullptr,&rt)==S_OK && rt)) {
                ID3D10ShaderResourceView *srv=nullptr;
                if (check("ten_ms_srv",d->CreateShaderResourceView(multi,nullptr,&srv)==S_OK && srv)) {
                    D3D10_SHADER_RESOURCE_VIEW_DESC sd={};
                    srv->GetDesc(&sd);
                    check("ten_ms_srv_desc",sd.ViewDimension==D3D10_SRV_DIMENSION_TEXTURE2DMS && sd.Format==t.Format);
                    srv->Release();
                }
                D3D10_BLEND_DESC bd={};
                bd.AlphaToCoverageEnable=TRUE;
                bd.RenderTargetWriteMask[0]=D3D10_COLOR_WRITE_ENABLE_ALL;
                ID3D10BlendState *alpha=nullptr;
                if (check("ten_ms_alpha",d->CreateBlendState(&bd,&alpha)==S_OK && alpha)) {
                    D3D10_BLEND_DESC actual={};
                    alpha->GetDesc(&actual);
                    check("ten_ms_alpha_desc",actual.AlphaToCoverageEnable==TRUE);
                    alpha->Release();
                }
                d->OMSetRenderTargets(1,&rt,nullptr);
                d->ClearRenderTargetView(rt,black);
                d->DrawIndexedInstanced(6,32,0,0,0);
                d->ResolveSubresource(back,0,multi,0,t.Format);
                d->CopyResource(read,back);
                if (check("ten_ms_map",read->Map(0,D3D10_MAP_READ,0,&m)==S_OK && m.pData)) {
                    check("ten_ms_grid",ids::grid(m,32,false,0,!newer));
                    read->Unmap(0);
                }
                d->OMSetRenderTargets(1,&view,nullptr);
                rt->Release();
            }
            if (multi) multi->Release();
        }
        check(newer ? "ten1_test_present" : "ten_test_present",test_present(chain, 0));
        if (check(newer ? "ten1_present" : "ten_present",present_frame(chain))) Sleep(1500);
        check(newer ? "ten1_count" : "ten_count",present_count(chain, 1));
        sample(d,newer,view,read,back);
        d->Flush();
        check("ten_healthy",d->GetDeviceRemovedReason()==S_OK);
    }
    if (cb) cb->Release();
    if (ib) ib->Release();
    if (view) view->Release();
    if (back) back->Release();
    if (read) read->Release();
    if (vs) vs->Release();
    if (ps) ps->Release();
}

static void run(DXGI_SWAP_CHAIN_DESC sd) {
    auto warp = D3D10_DRIVER_TYPE_WARP;
    UINT flags = D3D10_CREATE_DEVICE_SINGLETHREADED | D3D10_CREATE_DEVICE_BGRA_SUPPORT;
    ID3D10Device *d = nullptr;
    ID3D10Device1 *d1 = nullptr;
    HRESULT hr = D3D10CreateDevice(nullptr,warp,nullptr,flags,D3D10_SDK_VERSION,&d);
    if (check("ten_device",hr == S_OK && d)) {
        raster::ten(d);
        check("ten_flags",d->GetCreationFlags()==D3D10_CREATE_DEVICE_SINGLETHREADED);
        ID3D10Device1 *extended = nullptr;
        check("ten_extended",d->QueryInterface(IID_PPV_ARGS(&extended))==S_OK && extended==d &&
              extended->GetFeatureLevel()==D3D10_FEATURE_LEVEL_10_0);
        if (extended) extended->Release();
        const UINT words[] = {23,41,17,5};
        auto src = buffer(d,words,sizeof(words),D3D10_BIND_VERTEX_BUFFER);
        ID3D10Buffer *dst = nullptr;
        D3D10_BUFFER_DESC b = {16,D3D10_USAGE_STAGING,0,D3D10_CPU_ACCESS_READ};
        if (check("ten_buffers",src && d->CreateBuffer(&b,nullptr,&dst)==S_OK && dst)) {
            struct { D3D10_BUFFER_DESC desc; UINT guard; } got = {{},0x1234abcd};
            src->GetDesc(&got.desc);
            check("ten_descriptor",got.guard==0x1234abcd && got.desc.ByteWidth==16 &&
                  got.desc.Usage==D3D10_USAGE_IMMUTABLE && got.desc.BindFlags==D3D10_BIND_VERTEX_BUFFER);
            d->CopyResource(dst,src);
            void *data = nullptr;
            if (check("ten_read",dst->Map(D3D10_MAP_READ,0,&data)==S_OK && data)) {
                bool match = true;
                for (int i=0;i<4;i++) match &= ((UINT *)data)[i]==words[i];
                check("ten_words",match);
                dst->Unmap();
            }
            d->Release();
            d = nullptr;
            src->GetDevice(&d);
            check("ten_retained",d && d->GetCreationFlags()==D3D10_CREATE_DEVICE_SINGLETHREADED);
        }
        if (src) src->Release();
        if (dst) dst->Release();
        if (d) check("ten_release",d->Release()==0);
    }
    hr = D3D10CreateDevice1(nullptr,warp,nullptr,flags,D3D10_FEATURE_LEVEL_10_0,D3D10_1_SDK_VERSION,&d1);
    if (check("ten1_device",hr==S_OK && d1)) {
        check("ten1_level",d1->GetFeatureLevel()==D3D10_FEATURE_LEVEL_10_0);
        d1->Release();
    }
    IDXGISwapChain *chain = nullptr;
    d = nullptr;
    hr = D3D10CreateDeviceAndSwapChain(nullptr,warp,nullptr,flags,D3D10_SDK_VERSION,&sd,&chain,&d);
    check("ten_bgra",hr == E_INVALIDARG && !chain && !d);
    if (chain) chain->Release();
    if (d) d->Release();
    chain = nullptr;
    d = nullptr;
    sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    hr = D3D10CreateDeviceAndSwapChain(nullptr,warp,nullptr,flags,D3D10_SDK_VERSION,&sd,&chain,&d);
    if (check("ten_combined",hr==S_OK && chain && d)) draw(d,chain,false);
    if (chain) check("ten_release_chain",chain->Release()==0);
    if (d) check("ten_release_draw",d->Release()==0);
    d1 = nullptr;
    chain = nullptr;
    sd.BufferDesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    hr = D3D10CreateDeviceAndSwapChain1(nullptr,warp,nullptr,flags,D3D10_FEATURE_LEVEL_10_1,D3D10_1_SDK_VERSION,&sd,&chain,&d1);
    if (check("ten1_combined",hr==S_OK && chain && d1)) {
        check("ten1_profile",d1->GetFeatureLevel()==D3D10_FEATURE_LEVEL_10_1);
        ID3D10Device *base = nullptr;
        check("ten1_base",d1->QueryInterface(IID_PPV_ARGS(&base))==S_OK && base==d1);
        if (base) base->Release();
        draw(d1,chain,true);
    }
    if (chain) check("ten1_release_chain",chain->Release()==0);
    if (d1) check("ten1_release_draw",d1->Release()==0);
}
}
