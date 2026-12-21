// Exercise both sides of the SM4.0 geometry stage, then the wider SM4.1 input.
namespace wide_registers {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10VertexShader *vs=nullptr,*wide=nullptr;
    ID3D10GeometryShader *gs=nullptr,*pass=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_io_vs",d->CreateVertexShader(ioVertex40_code,sizeof(ioVertex40_code),&vs)==S_OK && vs);
    check("ten_io_gs",d->CreateGeometryShader(ioGeometry40_code,sizeof(ioGeometry40_code),&gs)==S_OK && gs);
    check("ten_io_ps",d->CreatePixelShader(ioPixel40_code,sizeof(ioPixel40_code),&ps)==S_OK && ps);
    HRESULT hr=d->CreateVertexShader(ioWideVertex_code,sizeof(ioWideVertex_code),&wide);
    check("ten_io_wide_vs",newer ? hr==S_OK && wide : hr==E_INVALIDARG && !wide);
    hr=d->CreateGeometryShader(ioWideGeometry_code,sizeof(ioWideGeometry_code),&pass);
    check("ten_io_wide_gs",newer ? hr==S_OK && pass : hr==E_INVALIDARG && !pass);
    if (pass) pass->Release();
    if (wide) wide->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

template<class Begin, class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr,*wide=nullptr,*previous=nullptr;
    ID3D11GeometryShader *gs=nullptr,*pass=nullptr;
    ID3D11PixelShader *ps=nullptr,*old=nullptr;
    check("io_vs",d->CreateVertexShader(ioVertex40_code,sizeof(ioVertex40_code),nullptr,&vs)==S_OK && vs);
    check("io_gs",d->CreateGeometryShader(ioGeometry40_code,sizeof(ioGeometry40_code),nullptr,&gs)==S_OK && gs);
    check("io_ps",d->CreatePixelShader(ioPixel40_code,sizeof(ioPixel40_code),nullptr,&ps)==S_OK && ps);
    check("io_wide_vs",d->CreateVertexShader(ioWideVertex_code,sizeof(ioWideVertex_code),nullptr,&wide)==S_OK && wide);
    check("io_wide_gs",d->CreateGeometryShader(ioWideGeometry_code,sizeof(ioWideGeometry_code),nullptr,&pass)==S_OK && pass);

    struct Record { float position[4],data[31][4]; };
    static Record vertices[4];
    for (UINT i=0;i<4;++i) {
        auto &v=vertices[i];
        float x=(i&1) ? 10.f : 2.f;
        v.position[0]=(x+0.5f)/32;
        v.position[1]=((i&2) ? 10.5f : 2.5f)/32;
        v.position[3]=1;
        v.data[0][0]=3;
        v.data[14][1]=5;
        v.data[13][2]=7;
        v.data[28][2]=17;
        v.data[13][0]=v.data[29][0]=x;
        // The two strip triangles start with vertices 0 and 1.
        v.data[14][3]=i<2 ? 19.f : 99.f;
        v.data[30][3]=i<2 ? 29.f : 99.f;
    }
    D3D11_INPUT_ELEMENT_DESC elements[32];
    for (UINT i=0;i<32;++i)
        elements[i]={i ? "TEXCOORD" : "POSITION",i ? i-1 : 0,DXGI_FORMAT_R32G32B32A32_FLOAT,
                     0,16*i,D3D11_INPUT_PER_VERTEX_DATA,0};
    ID3D11InputLayout *shortLayout=nullptr,*full=nullptr,*layout=nullptr;
    check("io_layout16",d->CreateInputLayout(elements,16,ioVertex40_code,sizeof(ioVertex40_code),&shortLayout)==S_OK && shortLayout);
    check("io_layout32",d->CreateInputLayout(elements,32,ioWideVertex_code,sizeof(ioWideVertex_code),&full)==S_OK && full);
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    if (check("io_buffer",vb!=nullptr) && shortLayout && full && vs && gs && ps && wide && pass) {
        ID3D11Buffer *saved=nullptr;
        UINT stride,offset,size=sizeof(Record),zero=0;
        c->IAGetInputLayout(&layout);
        c->IAGetVertexBuffers(0,1,&saved,&stride,&offset);
        c->VSGetShader(&previous,nullptr,nullptr);
        c->PSGetShader(&old,nullptr,nullptr);
        c->IASetVertexBuffers(0,1,&vb,&size,&zero);
        c->PSSetShader(ps,nullptr,0);
        auto draw=[&](const char *name,bool useWide,ID3D11GeometryShader *geometry,int base,int shift=0) {
            c->IASetInputLayout(useWide ? full : shortLayout);
            c->VSSetShader(useWide ? wide : vs,nullptr,0);
            c->GSSetShader(geometry,nullptr,0);
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->Draw(4,0);
            pixels(name,[&](int x,int y) {
                return x>=0 && x+shift>=2 && x+shift<10 && y>=2 && y<10 ? base+x+shift : -1;
            });
        };
        draw("io_expand",false,gs,34);
        draw("io_direct",true,nullptr,54);
        draw("io_geometry",true,pass,65);
        // Clip the leading vertex while preserving screen and flat inputs.
        for (auto &v:vertices) v.position[0]-=6.f/32;
        c->UpdateSubresource(vb,0,nullptr,vertices,0,0);
        draw("io_clipped",true,pass,65,6);
        c->IASetInputLayout(layout);
        c->IASetVertexBuffers(0,1,&saved,&stride,&offset);
        c->VSSetShader(previous,nullptr,0);
        c->GSSetShader(nullptr,nullptr,0);
        c->PSSetShader(old,nullptr,0);
        if (saved) saved->Release();
        if (layout) layout->Release();
        if (previous) previous->Release();
        if (old) old->Release();
    }
    if (vb) vb->Release();
    if (shortLayout) shortLayout->Release();
    if (full) full->Release();
    if (pass) pass->Release();
    if (wide) wide->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}
}
