// The frequency fixture's two squares start at vertices 21 and 25.
// Encode the unsigned primitive ID in red and keep zero distinct from a clear.
namespace primitive_id {
static UINT color(UINT id) {
    return 0xff000000|(((255*id+8)/16)<<16);
}

static void ten(ID3D10Device *d) {
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_primid_gs",d->CreateGeometryShader(primitiveStrip40_code,sizeof(primitiveStrip40_code),&gs)==S_OK && gs);
    check("ten_primid_ps",d->CreatePixelShader(primitiveColor40_code,sizeof(primitiveColor40_code),&ps)==S_OK && ps);
    if (gs) gs->Release();
    if (ps) ps->Release();
}

static void geometry(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                     ID3D11Texture2D *dst,ID3D11Texture2D *back) {
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr;
    D3D11_SO_DECLARATION_ENTRY field={0,"SV_PrimitiveID",0,0,1,0};
    UINT stride=4,offset=0;
    auto create=[&](ID3D11GeometryShader **out) {
        return d->CreateGeometryShaderWithStreamOutput(primitiveStrip40_code,sizeof(primitiveStrip40_code),
                                                       &field,1,&stride,1,0,nullptr,out);
    };
    bool ok=check("primid_stream",create(&gs)==S_OK && gs);
    field.StartComponent=1;
    check("primid_stream_lane",create(nullptr)==E_INVALIDARG);
    ok &= check("primid_output",d->CreatePixelShader(primitiveOutput40_code,sizeof(primitiveOutput40_code),
                                                     nullptr,&ps)==S_OK && ps);
    const float params[8]={0,0,0,0,0,-.5f,0,0};
    auto cb=make_buffer(d,params,sizeof(params),D3D11_BIND_CONSTANT_BUFFER);
    const UINT blank[12]={};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC b={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr,*prev=nullptr;
    ok &= check("primid_buffers",cb && output && d->CreateBuffer(&b,nullptr,&read)==S_OK && read);
    if (ok) {
        c->GSGetConstantBuffers(0,1,&prev);
        c->GSSetConstantBuffers(0,1,&cb);
        c->GSSetShader(gs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        c->SOSetTargets(1,&output,&offset);
        c->ClearRenderTargetView(view,samples::black);
        c->DrawIndexed(6,23,21);
        c->SOSetTargets(0,nullptr,nullptr);
        c->GSSetShader(nullptr,nullptr,0);
        c->GSSetConstantBuffers(0,1,&prev);
        if (prev) prev->Release();
        // Each invocation emits a strip. The second triangle starts at
        // vertex one, which deliberately replaces the generated ID with 7.
        check("primid_leading",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            UINT id=x>=14;
            if (id) x-=12;
            return x>=2 && x<10 && y>=2 && y<10 ? color(x+y<12 ? id : 7) : 0;
        }));
        c->CopyResource(read,output);
        D3D11_MAPPED_SUBRESOURCE map={};
        if (check("primid_map",c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK)) {
            auto v=(const UINT *)map.pData;
            for (UINT id=0;id<2;++id) {
                UINT i=id*6;
                check("primid_stream_even",v && v[i]==id && v[i+1]==7 && v[i+2]==11);
                check("primid_stream_odd",v && v[i+3]==7 && v[i+4]==13 && v[i+5]==11);
            }
            c->Unmap(read,0);
        }
    }
    if (read) read->Release();
    if (output) output->Release();
    if (cb) cb->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
}

static void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                   ID3D11Texture2D *dst,ID3D11Texture2D *back) {
    const WORD indices[]={
        99,0,1,2,0xffff,0xffff,4,5,6,7, // cut triangle strip
        0,1,3,0xffff,4,5,7,              // cut line strip
        0,0,0,4,5,6,                     // degenerate then visible
        0,1,2,4,5,6                      // two separate triangles
    };
    auto ib=make_buffer(d,indices,sizeof(indices),D3D11_BIND_INDEX_BUFFER);
    ID3D11Buffer *prev=nullptr;
    DXGI_FORMAT format;
    UINT offset;
    c->IAGetIndexBuffer(&prev,&format,&offset);
    ID3D11PixelShader *ps=nullptr;
    bool ok=check("primid_color",d->CreatePixelShader(primitiveColor40_code,sizeof(primitiveColor40_code),
                                                      nullptr,&ps)==S_OK && ps);
    if (check("primid_index",ib && prev)) {
        c->IASetIndexBuffer(ib,DXGI_FORMAT_R16_UINT,0);
        auto begin=[&](D3D11_PRIMITIVE_TOPOLOGY topology) {
            c->ClearRenderTargetView(view,samples::black);
            c->IASetPrimitiveTopology(topology);
        };
        if (ok) {
            c->PSSetShader(ps,nullptr,0);
            begin(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
            c->Draw(4,21);
            check("primid_points",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return (x==2 || x==10) && (y==2 || y==10) ? color((x==10)+2*(y==10)) : 0;
            }));
            begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
            c->Draw(4,21);
            check("primid_lines",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && x<10 && (y==2 || y==10) ? color(y==10) : 0;
            }));
            begin(D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP);
            c->DrawIndexed(7,10,21);
            check("primid_line_cut",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                UINT first=x>=14 ? 2 : 0;
                if (first) x-=12;
                if (x==10 && y>=2 && y<10) return color(first+1);
                return y==2 && x>=2 && x<10 ? color(first) : 0;
            }));
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->DrawIndexedInstanced(9,3,1,21,5);
            check("primid_strip_cut",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                if (x>=2 && y>=2 && x+y<12) return color(0);
                return x>=14 && x<22 && y>=2 && y<10 ? color(x+y<24 ? 1 : 2) : 0;
            }));
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->DrawIndexed(6,17,21);
            check("primid_degenerate",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=14 && y>=2 && x+y<24 ? color(1) : 0;
            }));
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->Draw(6,18);
            check("primid_culled",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && y>=2 && x+y<12 ? color(1) : 0;
            }));
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->DrawInstanced(6,3,3,9);
            check("primid_clip_fan",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && y>=2 && x+y<11 ? color(x<6) : 0;
            }));
            D3D11_RASTERIZER_DESC rd={D3D11_FILL_WIREFRAME,D3D11_CULL_BACK,FALSE,0,0,0,TRUE};
            ID3D11RasterizerState *wire=nullptr;
            if (check("primid_wire_state",d->CreateRasterizerState(&rd,&wire)==S_OK && wire)) {
                c->RSSetState(wire);
                begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c->DrawIndexed(6,23,21);
                check("primid_wire",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                    UINT id=x>=14;
                    if (id) x-=12;
                    return x>=2 && y>=2 && x+y<=12 && (x==2 || y==2 || x+y==12) ? color(id) : 0;
                }));
                c->RSSetState(nullptr);
            }
            if (wire) wire->Release();
        }
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        geometry(d,c,view,dst,back);
        c->IASetIndexBuffer(prev,format,offset);
    }
    if (ps) ps->Release();
    if (prev) prev->Release();
    if (ib) ib->Release();
}

template<class Draw,class Read> static void multisample(ID3D11DeviceContext *c,ID3D11PixelShader *ps,
                                                       Draw draw,Read read) {
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    draw(ps,21,~0u,4);
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    for (UINT i=0;i<4;++i) {
        UINT channels=0xff|(((255*i+2)/4)<<8);
        check("primid_ms_first",read(i,color(0)|channels,11,11));
        check("primid_ms_second",read(i,color(1)|channels,16,16));
    }
}
}
