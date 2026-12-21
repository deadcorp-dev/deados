namespace adjacency {
static void ten(ID3D10Device *d) {
    auto create=[&](const char *name,const auto &code) {
        ID3D10GeometryShader *gs=nullptr;
        check(name,d->CreateGeometryShader(code,sizeof(code),&gs)==S_OK && gs);
        if (gs) gs->Release();
    };
    create("ten_gj_line",gjGeometryLine40_code);
    create("ten_gj_triangle",gjGeometryTriangle40_code);
    create("ten_gj_loop",gjGeometryLoop40_code);
    create("ten_gj_face",gjGeometryFace40_code);
    create("ten_gj_id",gjGeometryID40_code);
}

template<class Vertex,class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,const Vertex *vertices,
                  Begin begin,Pixels pixels) {
    ID3D11GeometryShader *pass=nullptr,*line=nullptr,*tri=nullptr,*loop=nullptr,*face=nullptr,*id=nullptr;
    auto create=[&](const char *name,const auto &code,ID3D11GeometryShader **out) {
        D3D11_SO_DECLARATION_ENTRY field={0,"SV_Position",0,0,4,0};
        if (out==&id) field={0,"SV_PrimitiveID",0,0,1,0};
        UINT stride=4*field.ComponentCount;
        return check(name,d->CreateGeometryShaderWithStreamOutput(code,sizeof(code),
                     &field,1,&stride,1,0,nullptr,out)==S_OK && *out);
    };
    bool ok=create("gj_pass",vertex_code,&pass);
    ok &= create("gj_line",gjGeometryLine40_code,&line);
    ok &= create("gj_triangle",gjGeometryTriangle40_code,&tri);
    ok &= create("gj_loop",gjGeometryLoop40_code,&loop);
    ok &= create("gj_face",gjGeometryFace40_code,&face);
    ok &= create("gj_id",gjGeometryID40_code,&id);
    const UINT lines[]={2,0,1,3,2,~0u,6,4,5,7,6};
    const WORD triangles[]={99,0,1,2,3,4,5,6,0xffff,0xffff,7,8,9,10,11,12,13,14,0xffff,
                            1,2,3,4,5, 0,8,1,8,2,8,3,8};
    auto wide=make_buffer(d,lines,sizeof(lines),D3D11_BIND_INDEX_BUFFER);
    auto narrow=make_buffer(d,triangles,sizeof(triangles),D3D11_BIND_INDEX_BUFFER);
    static const float blank[32*4]={};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    ok &= check("gj_targets",wide && narrow && output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read);
    if (ok) {
        const auto ll=D3D11_PRIMITIVE_TOPOLOGY_LINELIST_ADJ;
        const auto ls=D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP_ADJ;
        const auto tl=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST_ADJ;
        const auto ts=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP_ADJ;
        // Each digit gives the source vertex in hexadecimal, or the primitive ID for the ID shader.
        auto draw=[&](const char *name,ID3D11GeometryShader *gs,D3D11_PRIMITIVE_TOPOLOGY topology,
                      UINT count,const char *order,ID3D11Buffer *index=nullptr,UINT first=0) {
            begin(topology);
            D3D11_PRIMITIVE_TOPOLOGY got;
            c->IAGetPrimitiveTopology(&got);
            c->GSSetShader(gs,nullptr,0);
            c->UpdateSubresource(output,0,nullptr,blank,0,0);
            UINT zero=0;
            c->SOSetTargets(1,&output,&zero);
            if (index) {
                c->IASetIndexBuffer(index,index==wide?DXGI_FORMAT_R32_UINT:DXGI_FORMAT_R16_UINT,0);
                if (gs==id) c->DrawIndexedInstanced(count,2,first,0,0);
                else c->DrawIndexed(count,first,0);
            } else c->Draw(count,first);
            c->SOSetTargets(0,nullptr,nullptr);
            c->GSSetShader(nullptr,nullptr,0);
            c->CopyResource(read,output);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
            bool exact=got==topology && mapped && map.pData;
            for (UINT i=0;exact && i<(gs==id?128u:32u);++i) {
                char ch=*order ? *order++ : 0;
                UINT n=ch>='A' ? ch-'A'+10 : ch ? ch-'0' : 0;
                if (gs==id) {
                    exact=((const UINT *)map.pData)[i]==n;
                } else {
                    auto p=(const float *)map.pData+4*i;
                    auto v=vertices[n].position;
                    exact=ch ? p[0]==2*v[0]-1 && p[1]==1-2*v[1] && p[2]==0 && p[3]==1
                             : p[0]==0 && p[1]==0 && p[2]==0 && p[3]==0;
                }
            }
            if (mapped) c->Unmap(read,0);
            check(name,exact && !*order);
        };
        draw("gj_linelist",line,ll,9,"01234567");
        draw("gj_linelist_main",pass,ll,9,"1256");
        draw("gj_linestrip",line,ls,6,"012312342345");
        draw("gj_linestrip_cut",line,ls,11,"2013013264574576",wide);
        draw("gj_linestrip_main",pass,ls,11,"01134557",wide);
        pixels("gj_segments",[](int x,int y) {
            if (x>=14) x-=12;
            return (y==2 && x>=2 && x<10) || (x==10 && y>=2 && y<10) ? 255 : -1;
        });
        draw("gj_trilist",tri,tl,13,"0123456789AB");
        draw("gj_trilist_main",pass,tl,13,"02468A");
        draw("gj_short",tri,ts,5,"");
        draw("gj_six",tri,ts,6,"012543");
        draw("gj_seven",tri,ts,7,"012543");
        draw("gj_eight",tri,ts,8,"012643256740");
        draw("gj_ten",tri,ts,10,"012643256840426987");
        draw("gj_thirteen",loop,ts,13,"012643256840426A8769AB84");
        draw("gj_strip_main",pass,ts,13,"0242644686A8");
        draw("gj_tri_cut",loop,ts,23,"012543789DBA9CDEB7",narrow,1);
        draw("gj_quad_main",pass,ts,8,"012132",narrow,24);
        pixels("gj_quad",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? 255 : -1;
        });
        draw("gj_face_main",face,tl,6,"012",narrow,24);
        pixels("gj_neighbor_color",[](int x,int y) {
            return x>=2 && y>=2 && x+y<12 ? 0 : -1;
        });
        ID3D11PixelShader *ps=nullptr;
        c->PSGetShader(&ps,nullptr,nullptr);
        c->PSSetShader(nullptr,nullptr,0);
        draw("gj_cut_instances",id,ts,23,"012012",narrow,1);
        c->PSSetShader(ps,nullptr,0);
        if (ps) ps->Release();
    }
    if (read) read->Release();
    if (output) output->Release();
    if (narrow) narrow->Release();
    if (wide) wide->Release();
    ID3D11GeometryShader *shaders[]={pass,line,tri,loop,face,id};
    for (auto gs:shaders) if (gs) gs->Release();
}
}
