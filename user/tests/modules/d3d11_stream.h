static_assert(sizeof(D3D11_SO_DECLARATION_ENTRY)==2*sizeof(void *)+8 &&
              offsetof(D3D11_SO_DECLARATION_ENTRY,SemanticName)==sizeof(void *) &&
              offsetof(D3D11_SO_DECLARATION_ENTRY,OutputSlot)==2*sizeof(void *)+6);
static_assert(sizeof(D3D10_SO_DECLARATION_ENTRY)==sizeof(void *)+8 &&
              offsetof(D3D10_SO_DECLARATION_ENTRY,OutputSlot)==sizeof(void *)+6);

namespace stream {
static bool read(ID3D11DeviceContext *c, ID3D11Buffer *dst, ID3D11Buffer *src,
                 const float *expected, UINT words) {
    c->CopyResource(dst,src);
    D3D11_MAPPED_SUBRESOURCE m = {};
    if (c->Map(dst,0,D3D11_MAP_READ,0,&m)!=S_OK) return false;
    bool ok = m.pData != nullptr;
    for (UINT i=0;ok && i<words;i++) ok = ((float *)m.pData)[i]==expected[i];
    c->Unmap(dst,0);
    return ok;
}

// Inherit the indexed triangle, transform, geometry constants and tint.
static void run(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *back,
                ID3D11Texture2D *dst, ID3D11RenderTargetView *view, const float *clear) {
    D3D11_SO_DECLARATION_ENTRY decl[] = {
        {0,"sv_position",0,0,4,0},{0,"COLOR",0,0,4,0}};
    UINT strides[] = {32,16};
    ID3D11GeometryShader *gs = nullptr, *vs = nullptr;
    auto create = [&](ID3D11GeometryShader **out) {
        return d->CreateGeometryShaderWithStreamOutput(geometry_code,sizeof(geometry_code),
            decl,2,strides,1,0,nullptr,out);
    };
    check("so_validate",create(nullptr)==S_FALSE);
    decl[1].SemanticIndex = 7;
    check("so_missing",create(&gs)==E_INVALIDARG && !gs);
    decl[1].SemanticIndex = 0;
    strides[0] = 28;
    check("so_short",create(&gs)==E_INVALIDARG && !gs);
    strides[0] = 32;
    if (!check("so_gs",create(&gs)==S_OK && gs)) return;
    decl[1].OutputSlot = 1;
    strides[0] = 16;
    check("so_explicit_pair",d->CreateGeometryShaderWithStreamOutput(vertex_code,sizeof(vertex_code),
        decl,2,strides,2,0,nullptr,&vs)==E_INVALIDARG && !vs);
    check("so_no_raster",d->CreateGeometryShaderWithStreamOutput(vertex_code,sizeof(vertex_code),
        decl,2,nullptr,0,D3D11_SO_NO_RASTERIZED_STREAM,nullptr,&vs)==E_INVALIDARG && !vs);
    check("so_vs",d->CreateGeometryShaderWithStreamOutput(vertex_code,sizeof(vertex_code),
        decl,2,nullptr,0,0,nullptr,&vs)==S_OK && vs);
    float blank[56];
    for (auto &x:blank) x = 9;
    UINT bind = D3D11_BIND_VERTEX_BUFFER|D3D11_BIND_STREAM_OUTPUT;
    auto a = make_buffer(d,blank,sizeof(blank),bind);
    auto b = make_buffer(d,blank,sizeof(blank),bind);
    D3D11_BUFFER_DESC rd = {sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *stage = nullptr;
    ID3D11Buffer *original = nullptr, *transform = nullptr;
    UINT stride, offset;
    c->IAGetVertexBuffers(0,1,&original,&stride,&offset);
    c->VSGetConstantBuffers(0,1,&transform);
    if (check("so_buffers",a && b && original && transform &&
            d->CreateBuffer(&rd,nullptr,&stage)==S_OK && stage)) {
        UINT zero = 0;
        c->GSSetShader(gs,nullptr,0);
        gs->Release();
        gs = nullptr;
        c->SOSetTargets(1,&a,&zero);
        ID3D11Buffer *bound[2] = {nullptr,a};
        c->SOGetTargets(2,bound);
        check("so_bound",bound[0]==a && !bound[1]);
        if (bound[0]) bound[0]->Release();
        c->IASetVertexBuffers(1,1,&a,&stride,&zero);
        c->IAGetVertexBuffers(1,1,bound,nullptr,nullptr);
        check("so_output_wins",!bound[0]);
        if (bound[0]) bound[0]->Release();
        c->ClearRenderTargetView(view,clear);
        queries::stream(d,c,[&]{c->DrawIndexed(3,1,-1);},2,2);
        c->SOSetTargets(0,nullptr,nullptr);
        c->GSSetShader(nullptr,nullptr,0);
        check("so_rasterized",pixels_match(c,dst,back,true,0,false,true));
        static const float twins[] = {
            -1,1,0,1, 1,0,0,1, 0,1,0,1, 0,1,0,1, -1,0,0,1, 0,0,1,1,
             0,0,0,1, 1,0,0,1, 1,0,0,1, 0,1,0,1,  0,-1,0,1, 0,0,1,1,
             9,9,9,9, 9,9,9,9};
        check("so_geometry",read(c,stage,a,twins,56));
        static const float identity[] = {1,1,1,1,0,0,0,0};
        static const float restore[] = {2,-2,1,1,-1,1,0,0};
        c->UpdateSubresource(transform,0,nullptr,identity,0,0);
        c->IASetVertexBuffers(0,1,&a,&stride,&zero);
        c->ClearRenderTargetView(view,clear);
        c->DrawAuto();
        check("so_auto",pixels_match(c,dst,back,true,0,false,true));
        c->UpdateSubresource(transform,0,nullptr,restore,0,0);
        if (vs) {
            ID3D11Buffer *buffers[] = {a,b};
            UINT offsets[] = {16,80};
            c->SOSetTargets(2,buffers,offsets);
            c->IAGetVertexBuffers(0,1,bound,nullptr,nullptr);
            check("so_evict",!bound[0]);
            if (bound[0]) bound[0]->Release();
            c->IASetVertexBuffers(0,1,&original,&stride,&offset);
            c->GSSetShader(vs,nullptr,0);
            c->ClearRenderTargetView(view,clear);
            ID3D11PixelShader *ps = nullptr;
            c->PSGetShader(&ps,nullptr,nullptr);
            c->PSSetShader(nullptr,nullptr,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
            c->Draw(3,1);
            c->SOSetTargets(0,nullptr,nullptr);
            offsets[0] = offsets[1] = UINT(-1);
            c->SOSetTargets(2,buffers,offsets);
            queries::stream(d,c,[&]{c->DrawInstanced(3,3,1,0);},2,3);
            c->SOSetTargets(0,nullptr,nullptr);
            c->GSSetShader(nullptr,nullptr,0);
            c->PSSetShader(ps,nullptr,0);
            if (ps) ps->Release();
            c->OMSetRenderTargets(1,&view,nullptr);
            check("so_discard",pixels_match(c,dst,back,true,0,true));
            float positions[56], colors[56];
            for (UINT i=0;i<56;i++) {
                positions[i]=twins[i];
                colors[i]=9;
            }
            for (UINT j=0;j<9;j++) {
                UINT at=4+4*j;
                positions[at]=j%3==1?1.f:-1.f;
                positions[at+1]=j%3==2?-1.f:1.f;
                positions[at+2]=0;
                positions[at+3]=1;
                for (UINT k=0;k<4;k++) colors[20+4*j+k]=j%3==k || k==3?1.f:0.f;
            }
            check("so_positions",read(c,stage,a,positions,56));
            check("so_colors",read(c,stage,b,colors,56));
        }
        c->IASetVertexBuffers(0,1,&original,&stride,&offset);
        c->SOGetTargets(2,bound);
        check("so_unbound",!bound[0] && !bound[1]);
        c->SOSetTargets(1,&b,&zero);
        auto saved = b;
        b->Release();
        b = nullptr;
        c->SOGetTargets(1,&b);
        check("so_retained",b && b==saved);
        c->SOSetTargets(0,nullptr,nullptr);
    }
    if (original) original->Release();
    if (transform) transform->Release();
    if (stage) stage->Release();
    if (a) a->Release();
    if (b) b->Release();
    if (vs) vs->Release();
    if (gs) gs->Release();
}
}
