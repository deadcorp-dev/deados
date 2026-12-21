namespace geometry_primitives {
static void ten(ID3D10Device *d) {
    auto create=[&](const char *name,const auto &code) {
        ID3D10GeometryShader *gs=nullptr;
        check(name,d->CreateGeometryShader(code,sizeof(code),&gs)==S_OK && gs);
        if (gs) gs->Release();
    };
    create("ten_gp_expand",gpGeometryExpand40_code);
    create("ten_gp_ends",gpGeometryEnds40_code);
    create("ten_gp_edges",gpGeometryEdges40_code);
    create("ten_gp_loop",gpGeometryLoop40_code);
}

// Use the first eight vertices and the cut line strip from the IA tests.
// Capture complete output primitives while also rasterizing them.
template<class Vertex,class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,const Vertex *vertices,
                  ID3D11Buffer *wide,Begin begin,Pixels pixels) {
    D3D11_SO_DECLARATION_ENTRY field={0,"SV_Position",0,0,4,0};
    UINT stride=16,zero=0;
    ID3D11GeometryShader *expand=nullptr,*ends=nullptr,*edges=nullptr,*loop=nullptr;
    auto create=[&](const char *name,const auto &code,ID3D11GeometryShader **out) {
        return check(name,d->CreateGeometryShaderWithStreamOutput(code,sizeof(code),
                     &field,1,&stride,1,0,nullptr,out)==S_OK && *out);
    };
    bool ok=create("gp_expand",gpGeometryExpand40_code,&expand);
    ok &= create("gp_ends",gpGeometryEnds40_code,&ends);
    ok &= create("gp_edges",gpGeometryEdges40_code,&edges);
    ok &= create("gp_loop",gpGeometryLoop40_code,&loop);
    const float blank[9*4]={};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT|D3D11_BIND_SHADER_RESOURCE);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    ID3D11Query *q=nullptr;
    D3D11_QUERY_DESC query={D3D11_QUERY_SO_STATISTICS,0};
    ok &= check("gp_targets",output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read &&
                d->CreateQuery(&query,&q)==S_OK && q);
    if (ok) {
        D3D11_SHADER_RESOURCE_VIEW_DESC desc={DXGI_FORMAT_R32G32B32A32_FLOAT,D3D11_SRV_DIMENSION_BUFFER};
        desc.Buffer.NumElements=9;
        ID3D11ShaderResourceView *src=nullptr,*empty=nullptr;
        if (check("gp_srv",d->CreateShaderResourceView(output,&desc,&src)==S_OK && src)) {
            auto bound=[&](ID3D11ShaderResourceView *expected) {
                ID3D11ShaderResourceView *got=nullptr;
                c->GSGetShaderResources(127,1,&got);
                bool same=got==expected;
                if (got) got->Release();
                return same;
            };
            c->GSSetShaderResources(127,1,&src);
            check("gp_bound",bound(src));
            c->SOSetTargets(1,&output,&zero);
            check("gp_evict",bound(nullptr));
            c->GSSetShaderResources(127,1,&src);
            check("gp_conflict",bound(nullptr));
            c->GSSetShaderResources(127,1,&empty);
            c->SOSetTargets(0,nullptr,nullptr);
        }
        if (src) src->Release();
        c->IASetIndexBuffer(wide,DXGI_FORMAT_R32_UINT,0);
        auto draw=[&](ID3D11GeometryShader *gs,D3D11_PRIMITIVE_TOPOLOGY topology,
                      UINT count,bool indexed,const char *order,UINT needed,UINT first=0) {
            begin(topology);
            c->GSSetShader(gs,nullptr,0);
            c->UpdateSubresource(output,0,nullptr,blank,0,0);
            UINT start=first*stride;
            c->SOSetTargets(1,&output,&start);
            c->Begin(q);
            if (indexed) c->DrawIndexed(count,0,0);
            else c->Draw(count,0);
            c->End(q);
            c->SOSetTargets(0,nullptr,nullptr);
            c->GSSetShader(nullptr,nullptr,0);
            D3D11_QUERY_DATA_SO_STATISTICS stats={};
            check("gp_statistics",queries::wait(c,q,&stats,sizeof(stats)) &&
                  stats.NumPrimitivesWritten==(first ? 1 : needed) && stats.PrimitivesStorageNeeded==needed);
            c->CopyResource(read,output);
            D3D11_MAPPED_SUBRESOURCE map={};
            if (check("gp_map",c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK)) {
                auto p=(const float *)map.pData;
                bool exact=p!=nullptr;
                for (UINT i=0;exact && i<9;++i,p+=4) {
                    if (i<first || !*order) {
                        exact=p[0]==0 && p[1]==0 && p[2]==0 && p[3]==0;
                    } else {
                        auto v=vertices[*order++-'0'].position;
                        exact=p[0]==2*v[0]-1 && p[1]==1-2*v[1] && p[2]==0 && p[3]==1;
                    }
                }
                check("gp_order",exact && !*order);
                c->Unmap(read,0);
            }
        };
        draw(expand,D3D11_PRIMITIVE_TOPOLOGY_POINTLIST,1,false,"012132",2);
        pixels("gp_quad",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? 255 : -1;
        });
        draw(ends,D3D11_PRIMITIVE_TOPOLOGY_LINELIST,5,false,"1032",4);
        pixels("gp_points",[](int x,int y) {
            return (x==2 || x==10) && (y==2 || y==10) ? 255 : -1;
        });
        draw(ends,D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP,7,true,"10315475",8);
        pixels("gp_cut_points",[](int x,int y) {
            if (x>=14) x-=12;
            return (y==2 && (x==2 || x==10)) || (x==10 && y==10) ? 255 : -1;
        });
        draw(edges,D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,3,true,"011323",3);
        pixels("gp_segments",[](int x,int y) {
            return ((y==2 || y==10) && x>=2 && x<10) || (x==10 && y>=2 && y<10) ? 255 : -1;
        });
        draw(loop,D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP,7,true,"01134557",4);
        pixels("gp_loop_cut",[](int x,int y) {
            if (x>=14) x-=12;
            return (y==2 && x>=2 && x<10) || (x==10 && y>=2 && y<10) ? 255 : -1;
        });
        // Three available records fit only the first line. Both still rasterize.
        draw(loop,D3D11_PRIMITIVE_TOPOLOGY_LINELIST,4,false,"01",2,6);
        pixels("gp_overflow",[](int x,int y) {
            return (y==2 || y==10) && x>=2 && x<10 ? 255 : -1;
        });
    }
    if (q) q->Release();
    if (read) read->Release();
    if (output) output->Release();
    ID3D11GeometryShader *shaders[]={expand,ends,edges,loop};
    for (auto gs:shaders) if (gs) gs->Release();
}
}
