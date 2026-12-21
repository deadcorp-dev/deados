// Immediate constant buffers belong to the shader. They must survive
// reuse of the bytecode storage and changes to ordinary constant slots.
namespace immediate_constants {
static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_icb_vs",d->CreateVertexShader(icbVertex40_code,sizeof(icbVertex40_code),&vs)==S_OK && vs);
    check("ten_icb_gs",d->CreateGeometryShader(icbGeometry40_code,sizeof(icbGeometry40_code),&gs)==S_OK && gs);
    check("ten_icb_ps",d->CreatePixelShader(icbPixel40_code,sizeof(icbPixel40_code),&ps)==S_OK && ps);
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

template<class Begin, class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr,*previous=nullptr;
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr,*old=nullptr;
    check("icb_vs",d->CreateVertexShader(icbVertex40_code,sizeof(icbVertex40_code),nullptr,&vs)==S_OK && vs);
    check("icb_gs",d->CreateGeometryShader(icbGeometry40_code,sizeof(icbGeometry40_code),nullptr,&gs)==S_OK && gs);
    check("icb_validate",d->CreatePixelShader(icbPixel40_code,sizeof(icbPixel40_code),nullptr,nullptr)==S_FALSE);
    alignas(4) static BYTE code[sizeof(icbPixel40_code)];
    for (UINT i=0;i<sizeof(code);++i) code[i]=icbPixel40_code[i];
    check("icb_ps",d->CreatePixelShader(code,sizeof(code),nullptr,&ps)==S_OK && ps);
    for (volatile BYTE &byte:code) byte=0;

    UINT index[4]={};
    auto cb=make_buffer(d,index,sizeof(index),D3D11_BIND_CONSTANT_BUFFER);
    if (check("icb_buffer",cb!=nullptr) && vs && gs && ps) {
        ID3D11Buffer *saved=nullptr;
        c->PSGetConstantBuffers(0,1,&saved);
        c->VSGetShader(&previous,nullptr,nullptr);
        c->PSGetShader(&old,nullptr,nullptr);
        c->VSSetShader(vs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        auto draw=[&](const char *name,UINT base,bool geometry,bool bind) {
            index[0]=base;
            c->UpdateSubresource(cb,0,nullptr,index,0,0);
            ID3D11Buffer *slot=bind ? cb : nullptr;
            c->PSSetConstantBuffers(0,1,&slot);
            c->GSSetShader(geometry ? gs : nullptr,nullptr,0);
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->Draw(4,0);
            pixels(name,[&](int x,int y) {
                if (x<2 || x>=10 || y<2 || y>=10) return -1;
                static const int terms[]={8,115,114,25,128,47,46,156};
                UINT i=((x+3*y)&7)+(bind ? base : 0);
                return (geometry ? 32 : 7)+(i<8 ? terms[i] : 0);
            });
        };
        draw("icb_pixels",0,false,true);
        draw("icb_geometry",0,true,true);
        draw("icb_last_row",7,true,true);
        draw("icb_past_end",8,true,true);
        draw("icb_large_index",65536,true,true);
        draw("icb_unbound_b0",8,true,false);
        c->PSSetConstantBuffers(0,1,&saved);
        c->VSSetShader(previous,nullptr,0);
        c->GSSetShader(nullptr,nullptr,0);
        c->PSSetShader(old,nullptr,0);
        if (saved) saved->Release();
        if (previous) previous->Release();
        if (old) old->Release();
    }
    if (cb) cb->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

// Reuse the structured-buffer fixture with its live SRV and UAV ranges.
static void compute(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Buffer *dst,ID3D11Buffer *read,
                    const UINT *data,const UINT *expected) {
    ID3D11ComputeShader *cs=nullptr;
    if (!check("icb_cs",d->CreateComputeShader(icbCompute40_code,sizeof(icbCompute40_code),
                                               nullptr,&cs)==S_OK && cs)) return;
    c->CSSetShader(cs,nullptr,0);
    cs->Release();
    c->Dispatch(65,1,1);
    c->CopyResource(read,dst);
    D3D11_MAPPED_SUBRESOURCE map={};
    bool ok=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
    if (ok) {
        static const UINT keys[]={0x7fc00123,0x80000000,0xffffffff,0x13579bdf,
                                  0x01234567,0xff800000,0x80000001,0x76543210};
        static const UINT bias[]={3,5,7,11,13,17,19,23};
        const auto words=static_cast<const UINT *>(map.pData);
        for (UINT i=0;i<528;++i) {
            UINT j=i-5;
            UINT want=j<520 ? (data[j+3]^keys[j&7])+bias[(j+3)&7] : expected[i];
            ok &= words && words[i]==want;
        }
        c->Unmap(read,0);
    }
    check("icb_dispatch",ok);
}
}
