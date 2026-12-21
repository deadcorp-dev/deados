namespace compact_varyings {
static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_cv_vertex",d->CreateVertexShader(cvVertex40_code,sizeof(cvVertex40_code),&vs)==S_OK && vs);
    check("ten_cv_geometry",d->CreateGeometryShader(cvGeometry40_code,sizeof(cvGeometry40_code),&gs)==S_OK && gs);
    check("ten_cv_pixel",d->CreatePixelShader(cvPixel40_code,sizeof(cvPixel40_code),&ps)==S_OK && ps);
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

template<class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr,*previous=nullptr;
    ID3D11GeometryShader *gs=nullptr,*pass=nullptr;
    ID3D11PixelShader *ps=nullptr,*partial=nullptr,*old=nullptr;
    c->VSGetShader(&previous,nullptr,nullptr);
    c->PSGetShader(&old,nullptr,nullptr);
    check("cv_vertex",d->CreateVertexShader(cvVertex40_code,sizeof(cvVertex40_code),nullptr,&vs)==S_OK && vs);
    check("cv_pixel",d->CreatePixelShader(cvPixel40_code,sizeof(cvPixel40_code),nullptr,&ps)==S_OK && ps);
    check("cv_partial",d->CreatePixelShader(cvPartial40_code,sizeof(cvPartial40_code),nullptr,&partial)==S_OK && partial);

    // Stream components are relative to the semantic. TEXCOORD1.y
    // and WEIGHT.x both occupy the w lane of their respective registers.
    D3D11_SO_DECLARATION_ENTRY fields[]={
        {0,"TEXCOORD",1,1,1,0},{0,"WEIGHT",0,0,1,0},{0,"COLOR",0,1,2,0},
        {0,"TEXCOORD",0,0,2,0},{0,"EDGE",0,0,2,0},
    };
    UINT stride=32,zero=0;
    auto create=[&](const char *name,const auto &code,ID3D11GeometryShader **out) {
        check(name,d->CreateGeometryShaderWithStreamOutput(code,sizeof(code),fields,5,&stride,1,
                                                           0,nullptr,out)==S_OK && *out);
    };
    create("cv_passthrough",cvVertex40_code,&pass);
    create("cv_geometry",cvGeometry40_code,&gs);
    const float blank[3][8]={};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    if (check("cv_ready",output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read &&
                         vs && gs && pass && ps && partial)) {
        c->VSSetShader(vs,nullptr,0);
        auto quad=[&](ID3D11GeometryShader *geometry,ID3D11PixelShader *pixel) {
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->GSSetShader(geometry,nullptr,0);
            c->PSSetShader(pixel,nullptr,0);
            c->Draw(4,0);
        };
        auto inside=[](int x,int y) { return x>=2 && x<10 && y>=2 && y<10; };
        quad(nullptr,ps);
        pixels("cv_direct",[&](int x,int y) { return inside(x,y)?68+2*(x-2)+3*(y-2):-1; });
        quad(nullptr,partial);
        pixels("cv_sparse",[&](int x,int y) { return inside(x,y)?18+y-2:-1; });
        quad(gs,ps);
        pixels("cv_shaded",[&](int x,int y) { return inside(x,y)?86+2*(x-2)+3*(y-2):-1; });

        auto capture=[&](ID3D11GeometryShader *shader) {
            c->GSSetShader(shader,nullptr,0);
            c->SOSetTargets(1,&output,&zero);
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c->Draw(3,0);
            c->SOSetTargets(0,nullptr,nullptr);
            c->CopyResource(read,output);
            D3D11_MAPPED_SUBRESOURCE map={};
            if (c->Map(read,0,D3D11_MAP_READ,0,&map)!=S_OK) return false;
            const auto data=static_cast<const float *>(map.pData);
            bool ok=data!=nullptr;
            const float g=shader==gs?1.f:0.f;
            for (int i=0;ok && i<3;++i) {
                float x=i==1?8.f:0.f,y=i==2?8.f:0.f;
                const float expected[]={13+2*g,5+4*g,y+2*g,3+3*g,y,x,17+2*g,19+g};
                for (int j=0;j<8;++j) ok &= data[i*8+j]==expected[j];
            }
            c->Unmap(read,0);
            return ok;
        };
        check("cv_stream_vs",capture(pass));
        check("cv_stream_gs",capture(gs));
        c->GSSetShader(nullptr,nullptr,0);
        c->VSSetShader(previous,nullptr,0);
        c->PSSetShader(old,nullptr,0);
    }
    if (read) read->Release();
    if (output) output->Release();
    if (partial) partial->Release();
    if (ps) ps->Release();
    if (old) old->Release();
    if (pass) pass->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
    if (previous) previous->Release();
}
}
