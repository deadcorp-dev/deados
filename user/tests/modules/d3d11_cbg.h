// Bind the entire public range, including duplicate references and holes.
// Leave the original b0 in place for the vertex transform on return.
namespace graphics_constants {
template<class Buffer>
static bool same(Buffer **got,Buffer *const *expected,UINT n) {
    bool ok=true;
    for (UINT i=0;i<n;++i) {
        ok &= got[i]==expected[i];
        if (got[i]) got[i]->Release();
        got[i]=nullptr;
    }
    return ok;
}

template<class Context,class Buffer>
static bool ranges(Context *c,Buffer *a,Buffer *b) {
    Buffer *saved[14]={},*slots[14]={},*got[14]={};
    for (UINT i=0;i<14;++i) slots[i]=i%3==0 ? a : i%3==1 ? b : nullptr;
    c->VSGetConstantBuffers(0,14,saved);
    c->VSSetConstantBuffers(0,14,slots);
    c->VSGetConstantBuffers(0,14,got);
    bool ok=same(got,slots,14);
    c->VSSetConstantBuffers(0,14,saved);
    for (auto v:saved) if (v) v->Release();

    c->GSSetConstantBuffers(12,2,slots);
    c->PSSetConstantBuffers(12,2,slots+1);
    c->GSGetConstantBuffers(12,2,got);
    ok &= same(got,slots,2);
    c->PSGetConstantBuffers(12,2,got);
    ok &= same(got,slots+1,2);
    Buffer *none[2]={};
    c->GSSetConstantBuffers(12,2,none);
    c->PSSetConstantBuffers(12,2,none);
    return ok;
}

static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_cbg_vs",d->CreateVertexShader(cbgVertex40_code,sizeof(cbgVertex40_code),&vs)==S_OK && vs);
    check("ten_cbg_gs",d->CreateGeometryShader(cbgGeometry40_code,sizeof(cbgGeometry40_code),&gs)==S_OK && gs);
    check("ten_cbg_ps",d->CreatePixelShader(cbgPixel40_code,sizeof(cbgPixel40_code),&ps)==S_OK && ps);
    D3D10_BUFFER_DESC desc={16,D3D10_USAGE_DEFAULT,D3D10_BIND_CONSTANT_BUFFER};
    ID3D10Buffer *a=nullptr,*b=nullptr;
    check("ten_cbg_ranges",d->CreateBuffer(&desc,nullptr,&a)==S_OK && a &&
          d->CreateBuffer(&desc,nullptr,&b)==S_OK && b && ranges(d,a,b));
    if (b) b->Release();
    if (a) a->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

template<class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr,*previous=nullptr;
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr,*old=nullptr;
    check("cbg_vs",d->CreateVertexShader(cbgVertex40_code,sizeof(cbgVertex40_code),nullptr,&vs)==S_OK && vs);
    check("cbg_gs",d->CreateGeometryShader(cbgGeometry40_code,sizeof(cbgGeometry40_code),nullptr,&gs)==S_OK && gs);
    check("cbg_ps",d->CreatePixelShader(cbgPixel40_code,sizeof(cbgPixel40_code),nullptr,&ps)==S_OK && ps);
    static float data[4096][4];
    auto buffers=[&](ID3D11Buffer **pair,float local,float last) {
        data[4][0]=local;
        data[4095][1]=last;
        pair[0]=make_buffer(d,data,5*16,D3D11_BIND_CONSTANT_BUFFER);
        pair[1]=make_buffer(d,data,sizeof(data),D3D11_BIND_CONSTANT_BUFFER);
        return pair[0] && pair[1];
    };
    ID3D11Buffer *v[2]={},*g[2]={},*p[2]={},*none[2]={};
    UINT flags[9][4]={};
    flags[8][2]=1;
    auto gate=make_buffer(d,flags,sizeof(flags),D3D11_BIND_CONSTANT_BUFFER);
    float head[]={0,0,23,0};
    auto oneVector=make_buffer(d,head,sizeof(head),D3D11_BIND_CONSTANT_BUFFER);
    if (check("cbg_resources",gate && oneVector && buffers(v,5,11) && buffers(g,7,13) && buffers(p,17,19))) {
        check("cbg_ranges",ranges(c,gate,oneVector));
        c->VSSetConstantBuffers(12,2,v);
        c->GSSetConstantBuffers(12,2,g);
        c->PSSetConstantBuffers(12,2,p);
        c->PSSetConstantBuffers(7,1,&gate);
        gate->Release();
        gate=nullptr;
        ID3D11Buffer *held=nullptr;
        c->PSGetConstantBuffers(7,1,&held);
        D3D11_BUFFER_DESC desc={};
        if (held) held->GetDesc(&desc);
        check("cbg_retained",held && desc.ByteWidth==sizeof(flags));
        if (held) held->Release();
        if (vs && gs && ps) {
            c->VSGetShader(&previous,nullptr,nullptr);
            c->PSGetShader(&old,nullptr,nullptr);
            c->VSSetShader(vs,nullptr,0);
            c->GSSetShader(gs,nullptr,0);
            c->PSSetShader(ps,nullptr,0);
            auto draw=[&](const char *name,int blue) {
                begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                c->Draw(4,0);
                pixels(name,[&](int x,int y) {
                    return x>=2 && x<10 && y>=2 && y<10 ? blue : -1;
                });
            };
            draw("cbg_last_vector",173);
            c->PSSetConstantBuffers(7,1,none);
            draw("cbg_unbound_predicate",72);
            c->PSSetConstantBuffers(13,1,&oneVector);
            draw("cbg_short",76);
            c->PSSetConstantBuffers(13,1,none);
            draw("cbg_unbound_tail",53);
            c->PSSetConstantBuffers(13,1,&p[1]);
            c->GSSetConstantBuffers(12,1,none);
            draw("cbg_partial_geometry",65);
            c->VSSetConstantBuffers(12,2,p);
            draw("cbg_shared",85);
            c->VSSetShader(previous,nullptr,0);
            c->GSSetShader(nullptr,nullptr,0);
            c->PSSetShader(old,nullptr,0);
            if (previous) previous->Release();
            if (old) old->Release();
        }
        c->PSSetConstantBuffers(7,1,none);
        c->VSSetConstantBuffers(12,2,none);
        c->GSSetConstantBuffers(12,2,none);
        c->PSSetConstantBuffers(12,2,none);
    }
    ID3D11Buffer **pairs[]={v,g,p};
    for (auto pair:pairs) for (int i=0;i<2;++i) if (pair[i]) pair[i]->Release();
    if (oneVector) oneVector->Release();
    if (gate) gate->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}
}
