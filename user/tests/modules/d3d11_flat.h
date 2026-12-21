namespace flat_fields {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_flat_vertex",d->CreateVertexShader(flatVertex40_code,sizeof(flatVertex40_code),&vs)==S_OK && vs);
    check("ten_flat_geometry",d->CreateGeometryShader(flatGeometry40_code,sizeof(flatGeometry40_code),&gs)==S_OK && gs);
    check("ten_flat_mixed",d->CreatePixelShader(flatMixed40_code,sizeof(flatMixed40_code),&ps)==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    HRESULT hr=d->CreatePixelShader(flatSample_code,sizeof(flatSample_code),&ps);
    check("ten_flat_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

template<class Run>
static void with_vertex(ID3D11Device *d,ID3D11DeviceContext *c,Run run) {
    ID3D11VertexShader *vs=nullptr,*prev=nullptr;
    ID3D11InputLayout *layout=nullptr,*old=nullptr;
    D3D11_INPUT_ELEMENT_DESC field={"POSITION",0,DXGI_FORMAT_R32G32B32A32_FLOAT};
    if (check("flat_vertex",d->CreateVertexShader(flatVertex40_code,sizeof(flatVertex40_code),nullptr,&vs)==S_OK && vs) &&
        check("flat_layout",d->CreateInputLayout(&field,1,flatVertex40_code,sizeof(flatVertex40_code),&layout)==S_OK && layout)) {
        c->VSGetShader(&prev,nullptr,nullptr);
        c->IAGetInputLayout(&old);
        c->IASetInputLayout(layout);
        c->VSSetShader(vs,nullptr,0);
        run();
        c->VSSetShader(prev,nullptr,0);
        c->IASetInputLayout(old);
        if (prev) prev->Release();
        if (old) old->Release();
    }
    if (vs) vs->Release();
    if (layout) layout->Release();
}

template<class Draw,class Read>
static void multisample(ID3D11Device *d,ID3D11DeviceContext *c,Draw draw,Read read) {
    ID3D11PixelShader *ps=nullptr;
    if (check("flat_sample",d->CreatePixelShader(flatSample_code,sizeof(flatSample_code),nullptr,&ps)==S_OK && ps)) {
        with_vertex(d,c,[&]() {
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            draw(ps,21,~0u,4);
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        });
        for (UINT i=0;i<4;++i) {
            check("flat_ms_first",read(i,0xff000000| (13+32*i),11,11));
            check("flat_ms_second",read(i,0xff000000| (19+32*i),16,16));
        }
    }
    if (ps) ps->Release();
}

template<class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11PixelShader *ps=nullptr,*mixed=nullptr,*old=nullptr;
    ID3D11GeometryShader *gs=nullptr;
    D3D11_SO_DECLARATION_ENTRY fields[]={{0,"CODE",0,0,1,0},{0,"DELTA",0,0,1,0}};
    UINT stride=8,zero=0;
    check("flat_flat",d->CreatePixelShader(flatPixel40_code,sizeof(flatPixel40_code),nullptr,&ps)==S_OK && ps);
    check("flat_mixed",d->CreatePixelShader(flatMixed40_code,sizeof(flatMixed40_code),nullptr,&mixed)==S_OK && mixed);
    check("flat_geometry",d->CreateGeometryShaderWithStreamOutput(flatGeometry40_code,sizeof(flatGeometry40_code),
          fields,2,&stride,1,0,nullptr,&gs)==S_OK && gs);
    // The first three vertices cross the left clip plane. The adjacent
    // line and triangle have different vertex IDs in their neighbors.
    const WORD indices[]={12,13,14, 2,0,1,3, 0,1,2,3, 0xffff,4,5,6,7, 4,0,5,1,6,2};
    auto index=make_buffer(d,indices,sizeof(indices),D3D11_BIND_INDEX_BUFFER);
    const UINT blank[6]={};
    auto stream=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    D3D11_RASTERIZER_DESC desc={D3D11_FILL_WIREFRAME,D3D11_CULL_BACK,FALSE,0,0,0,TRUE};
    ID3D11RasterizerState *wire=nullptr;
    bool ok=check("flat_resources",index && stream && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read &&
                  d->CreateRasterizerState(&desc,&wire)==S_OK && wire);
    with_vertex(d,c,[&]() {
        if (!ok || !ps || !mixed || !gs) return;
        ID3D11Buffer *previous=nullptr;
        DXGI_FORMAT format;
        UINT offset;
        c->IAGetIndexBuffer(&previous,&format,&offset);
        c->IASetIndexBuffer(index,DXGI_FORMAT_R16_UINT,0);
        c->PSGetShader(&old,nullptr,nullptr);
        c->PSSetShader(ps,nullptr,0);
        // Each leading vertex contributes 13 + 6 * SV_VertexID.
        begin(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        c->Draw(4,0);
        pixels("flat_points",[](int x,int y) {
            return (x==2 || x==10) && (y==2 || y==10) ? 13+6*(x==10)+12*(y==10) : -1;
        });
        begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST_ADJ);
        c->DrawIndexed(4,3,0);
        pixels("flat_line_adj",[](int x,int y) { return x>=2 && x<10 && y==2 ? 13 : -1; });
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST_ADJ);
        c->DrawIndexed(6,16,0);
        pixels("flat_triangle_adj",[](int x,int y) { return x>=14 && y>=2 && x+y<24 ? 37 : -1; });
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->DrawIndexed(9,7,0);
        pixels("flat_strip_cut",[](int x,int y) {
            int base=x>=14?37:13;
            if (x>=14) x-=12;
            return x>=2 && x<10 && y>=2 && y<10 ? base+6*(x+y>=12) : -1;
        });
        begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        c->DrawIndexed(2,0,0);
        pixels("flat_clip_line",[](int x,int y) { return x>=0 && x<15 && y==3 ? 85 : -1; });
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->DrawIndexed(3,0,0);
        pixels("flat_clip_triangle",[](int x,int y) {
            return x>=0 && x<15 && y>=3 && y<=x+8 ? 85 : -1;
        });
        c->RSSetState(wire);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->DrawIndexed(3,0,0);
        pixels("flat_wire",[](int x,int y) {
            return x>=0 && x<=15 && (y==3 || (x==15 && y>=3 && y<=23) || y==x+8) ? 85 : -1;
        });
        c->RSSetState(nullptr);
        c->PSSetShader(mixed,nullptr,0);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->Draw(4,0);
        pixels("flat_smooth_id",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? 13+x-2+38*(x+y>=12) : -1;
        });
        c->PSSetShader(ps,nullptr,0);
        c->GSSetShader(gs,nullptr,0);
        c->SOSetTargets(1,&stream,&zero);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->Draw(3,0);
        c->SOSetTargets(0,nullptr,nullptr);
        c->GSSetShader(nullptr,nullptr,0);
        pixels("flat_rotated",[](int x,int y) { return x>=2 && y>=2 && x+y<12 ? 23 : -1; });
        c->CopyResource(read,stream);
        D3D11_MAPPED_SUBRESOURCE map={};
        if (check("flat_map",c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK)) {
            const auto v=static_cast<const UINT *>(map.pData);
            bool exact=v!=nullptr;
            for (UINT i=0;exact && i<3;++i) {
                UINT id=(i+1)%3;
                exact=v[2*i]==0x7fc00101u+id && v[2*i+1]==0u-6-id;
            }
            check("flat_stream",exact);
            c->Unmap(read,0);
        }
        c->IASetIndexBuffer(previous,format,offset);
        c->PSSetShader(old,nullptr,0);
        if (previous) previous->Release();
        if (old) old->Release();
    });
    if (wire) wire->Release();
    if (stream) stream->Release();
    if (read) read->Release();
    if (index) index->Release();
    if (gs) gs->Release();
    if (ps) ps->Release();
    if (mixed) mixed->Release();
}
}
