// Use the gradient fixture's vertex and pixel shaders. Positions below
// are relative to the 32 by 32 viewport at (8, 8).
namespace primitives {
struct Vertex {
    float position[4], color[4];
};
static Vertex point(float x, float y, float red = 1, float z = 0) {
    return {{x/32,y/32,z,1},{red,0,0,1}};
}

static void capture(ID3D11Device *d, ID3D11DeviceContext *c, const Vertex *vertices) {
    D3D11_SO_DECLARATION_ENTRY position = {0,"SV_Position",0,0,4,0};
    UINT stride = 16, offset = 0;
    ID3D11GeometryShader *pass = nullptr;
    if (!check("primitive_stream_shader",d->CreateGeometryShaderWithStreamOutput(
        vertex_code,sizeof(vertex_code),&position,1,&stride,1,0,nullptr,&pass) == S_OK && pass)) return;
    float blank[24] = {};
    auto output = make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd = {sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read = nullptr;
    if (check("primitive_stream_buffers",output && d->CreateBuffer(&rd,nullptr,&read) == S_OK && read)) {
        c->GSSetShader(pass,nullptr,0);
        auto run = [&](D3D11_PRIMITIVE_TOPOLOGY topology,const char *order) {
            c->SOSetTargets(1,&output,&offset);
            c->IASetPrimitiveTopology(topology);
            c->Draw(4,0);
            c->SOSetTargets(0,nullptr,nullptr);
            c->CopyResource(read,output);
            D3D11_MAPPED_SUBRESOURCE map = {};
            if (c->Map(read,0,D3D11_MAP_READ,0,&map) != S_OK) return false;
            bool ok = map.pData != nullptr;
            auto xyzw = (const float *)map.pData;
            for (int i=0; ok && order[i]; ++i) {
                auto p = vertices[order[i]-'0'].position;
                ok = xyzw[4*i] == 2*p[0]-1 && xyzw[4*i+1] == 1-2*p[1]
                    && xyzw[4*i+2] == 0 && xyzw[4*i+3] == 1;
            }
            c->Unmap(read,0);
            return ok;
        };
        check("primitive_stream_points",run(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST,"0123"));
        check("primitive_stream_lines",run(D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP,"011223"));
        check("primitive_stream_triangles",run(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,"012132"));
        c->GSSetShader(nullptr,nullptr,0);
    }
    if (read) read->Release();
    if (output) output->Release();
    pass->Release();
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, const float *orange) {
    const Vertex vertices[] = {
        point(2.5f,2.5f),point(10.5f,2.5f),point(2.5f,10.5f),point(10.5f,10.5f),
        point(14.5f,2.5f),point(22.5f,2.5f),point(14.5f,10.5f),point(22.5f,10.5f),
        point(2,2,0),point(10,6),point(5,16),point(5,8),
        point(-4.5f,3.5f),point(15.5f,3.5f),point(15.5f,23.5f),
        point(6,7),point(7.25f,8.75f),point(9.5f,9.5f,1,-1),
        point(3.5f,12.5f),point(3.75f,12.5f),
        point(2.5f,2),point(2.5f,5),
    };
    const WORD strip[] = {99,0,1,2,0xffff,0xffff,4,5,6,7};
    const UINT lines[] = {0,1,3,0xffffffff,4,5,7};
    auto vb = make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    auto ib = make_buffer(d,strip,sizeof(strip),D3D11_BIND_INDEX_BUFFER);
    auto wide = make_buffer(d,lines,sizeof(lines),D3D11_BIND_INDEX_BUFFER);
    ID3D11Buffer *previous = nullptr, *index = nullptr;
    UINT stride, offset, indexOffset;
    DXGI_FORMAT format;
    c->IAGetVertexBuffers(0,1,&previous,&stride,&offset);
    c->IAGetIndexBuffer(&index,&format,&indexOffset);
    if (check("primitive_buffers",vb && ib && wide && previous && index)) {
        UINT size = sizeof(Vertex), zero = 0;
        c->IASetVertexBuffers(0,1,&vb,&size,&zero);
        capture(d,c,vertices);
        auto begin = [&](D3D11_PRIMITIVE_TOPOLOGY topology) {
            c->ClearRenderTargetView(view,orange);
            c->IASetPrimitiveTopology(topology);
        };
        auto pixels = [&](const char *name,auto expected) {
            c->CopyResource(dst,back);
            D3D11_MAPPED_SUBRESOURCE map = {};
            bool mapped = c->Map(dst,0,D3D11_MAP_READ,0,&map) == S_OK;
            bool ok = mapped && map.pData && map.RowPitch >= 256;
            for (int y=-8; ok && y<40; ++y) {
                auto row = (UINT *)((BYTE *)map.pData + (y+8)*map.RowPitch);
                for (int x=-8; x<56; ++x) {
                    int blue = expected(x,y);
                    UINT want = blue < 0 ? 0xffff8000 : 0xff000000 | blue;
                    if (row[x+8] != want) ok = false;
                }
            }
            if (mapped) c->Unmap(dst,0);
            check(name,ok);
        };
        geometry_primitives::draws(d,c,vertices,wide,begin,pixels);
        adjacency::draws(d,c,vertices,begin,pixels);
        vertex_formats::draws(d,c,begin,pixels);
        typed_buffers::draws(d,c,begin,pixels);
        compact_varyings::draws(d,c,begin,pixels);
        flat_fields::draws(d,c,begin,pixels);
        wide_shaders::draws(d,c,vertices,begin,pixels);
        graphics_constants::draws(d,c,begin,pixels);
        indexed_constants::draws(d,c,begin,pixels);
        immediate_constants::draws(d,c,begin,pixels);
        wide_registers::draws(d,c,begin,pixels);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->Draw(4,0);
        pixels("primitive_strip",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? 255 : -1;
        });
        c->IASetIndexBuffer(ib,DXGI_FORMAT_R16_UINT,0);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->DrawIndexed(9,1,0);
        pixels("primitive_strip_cut",[](int x,int y) {
            return (x>=2 && y>=2 && x+y<12) || (x>=14 && x<22 && y>=2 && y<10) ? 255 : -1;
        });
        begin(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        c->Draw(3,15);
        pixels("primitive_points",[](int x,int y) {
            return (x==5 && y==6) || (x==7 && y==8) ? 255 : -1;
        });
        begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        c->Draw(5,8);
        pixels("primitive_lines",[](int x,int y) {
            if (x==4 && y>=8 && y<16) return 255;
            return x>=2 && x<10 && y==2+(x-2)/2 ? (255*(2*x-3)+8)/16 : -1;
        });
        begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        c->Draw(2,18);
        pixels("primitive_short",[](int,int) { return -1; });
        begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        c->Draw(2,20);
        pixels("primitive_bottom_tip",[](int x,int y) {
            return x==2 && y>=1 && y<4 ? 255 : -1;
        });
        begin(D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP);
        c->IASetIndexBuffer(wide,DXGI_FORMAT_R32_UINT,0);
        c->DrawIndexed(7,0,0);
        pixels("primitive_line_cut",[](int x,int y) {
            if (x>=14) x-=12;
            return (y==2 && x>=2 && x<10) || (x==10 && y>=2 && y<10) ? 255 : -1;
        });
        D3D11_PRIMITIVE_TOPOLOGY got = D3D11_PRIMITIVE_TOPOLOGY_UNDEFINED;
        c->IAGetPrimitiveTopology(&got);
        check("primitive_topology",got == D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP);
        D3D11_RASTERIZER_DESC desc = {D3D11_FILL_WIREFRAME,D3D11_CULL_BACK,FALSE,0,0,0,TRUE};
        ID3D11RasterizerState *wire = nullptr;
        if (check("primitive_wire",d->CreateRasterizerState(&desc,&wire) == S_OK && wire)) {
            c->RSSetState(wire);
            wire->Release();
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->Draw(3,0);
            pixels("primitive_edges",[](int x,int y) {
                return x>=2 && y>=2 && x+y<=12 && (x==2 || y==2 || x+y==12) ? 255 : -1;
            });
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->Draw(3,1);
            pixels("primitive_wire_cull",[](int,int) { return -1; });
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->Draw(3,12);
            pixels("primitive_wire_clip",[](int x,int y) {
                return x>=0 && x<=15 && (y==3 || (x==15 && y>=3 && y<=23) || y==x+8) ? 255 : -1;
            });
            c->RSSetState(nullptr);
        }
        desc.FillMode = D3D11_FILL_SOLID;
        desc.ScissorEnable = TRUE;
        ID3D11RasterizerState *scissor = nullptr;
        if (check("primitive_scissor",d->CreateRasterizerState(&desc,&scissor) == S_OK && scissor)) {
            RECT rect = {13,10,17,11};
            c->RSSetState(scissor);
            c->RSSetScissorRects(1,&rect);
            begin(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
            c->Draw(2,0);
            pixels("primitive_scissored_line",[](int x,int y) {
                return y==2 && x>=5 && x<9 ? 255 : -1;
            });
            c->RSSetScissorRects(0,nullptr);
            c->RSSetState(nullptr);
            scissor->Release();
        }
        c->IASetIndexBuffer(index,format,indexOffset);
        c->IASetVertexBuffers(0,1,&previous,&stride,&offset);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->ClearRenderTargetView(view,orange);
        check("primitive_healthy",d->GetDeviceRemovedReason() == S_OK);
    }
    if (previous) previous->Release();
    if (index) index->Release();
    if (vb) vb->Release();
    if (ib) ib->Release();
    if (wide) wide->Release();
}
}
