// The same shader programs run on both WARP and the guest. The full
// render target is checked against an independent integer formula.
namespace indexed_constants {
static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_dyn_vs",d->CreateVertexShader(dynVertex40_code,sizeof(dynVertex40_code),&vs)==S_OK && vs);
    check("ten_dyn_gs",d->CreateGeometryShader(dynGeometry40_code,sizeof(dynGeometry40_code),&gs)==S_OK && gs);
    check("ten_dyn_ps",d->CreatePixelShader(dynPixel40_code,sizeof(dynPixel40_code),&ps)==S_OK && ps);
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

template<class Begin, class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr,*previous=nullptr;
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr,*old=nullptr;
    check("dyn_vs",d->CreateVertexShader(dynVertex40_code,sizeof(dynVertex40_code),nullptr,&vs)==S_OK && vs);
    check("dyn_gs",d->CreateGeometryShader(dynGeometry40_code,sizeof(dynGeometry40_code),nullptr,&gs)==S_OK && gs);
    check("dyn_ps",d->CreatePixelShader(dynPixel40_code,sizeof(dynPixel40_code),nullptr,&ps)==S_OK && ps);
    static float bones[4][4][4];
    for (int i=0;i<4;++i) {
        // Each transform maps only its own corner to the intended position.
        float x=(i&1 ? 10.5f : 2.5f)/32, y=(i&2 ? 10.5f : 2.5f)/32;
        bones[i][0][0]=2.f+2*i;
        bones[i][0][3]=-1.f-2*i*x;
        bones[i][1][1]=-2.f-2*i;
        bones[i][1][3]=1.f+2*i*y;
        bones[i][2][2]=bones[i][3][3]=1;
    }
    static float table[4096][4];
    static struct { UINT base[4]; float terms[8][4]; } palette;
    for (int i=0;i<8;++i) {
        table[i][1]=float(1+3*i);
        table[4088+i][1]=float(40+5*i);
        int index=(5+3*i)&7;
        palette.terms[i][0]=float(index);
        palette.terms[i][1]=float(32-(1+3*index));
        palette.terms[i][2]=float(i+1);
        palette.terms[i][3]=float(i&1);
    }
    auto matrices=make_buffer(d,bones,sizeof(bones),D3D11_BIND_CONSTANT_BUFFER);
    auto terms=make_buffer(d,&palette,sizeof(palette),D3D11_BIND_CONSTANT_BUFFER);
    auto full=make_buffer(d,table,sizeof(table),D3D11_BIND_CONSTANT_BUFFER);
    auto four=make_buffer(d,table,4*16,D3D11_BIND_CONSTANT_BUFFER);
    if (check("dyn_resources",matrices && terms && full && four) && vs && gs && ps) {
        c->VSGetShader(&previous,nullptr,nullptr);
        c->PSGetShader(&old,nullptr,nullptr);
        c->VSSetShader(vs,nullptr,0);
        c->GSSetShader(gs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        ID3D11Buffer *vertex[]={matrices,terms},*none[2]={};
        c->VSSetConstantBuffers(5,2,vertex);
        c->GSSetConstantBuffers(13,1,&full);
        c->PSSetConstantBuffers(6,1,&terms);
        auto draw=[&](const char *name,ID3D11Buffer *bound,UINT base,int shift) {
            palette.base[0]=base;
            c->UpdateSubresource(terms,0,nullptr,&palette,0,0);
            c->PSSetConstantBuffers(13,1,&bound);
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->Draw(4,0);
            pixels(name,[&](int x,int y) {
                if (x<2+shift || x>=10+shift || y<2 || y>=10) return -1;
                int i=(x+3*y)&7;
                UINT at=base+i;
                int term=0;
                if (bound && at<(bound==full ? 4096u : 4u)) {
                    term=at>=4088 ? 40+5*int(at-4088) : 1+3*int(at);
                }
                UINT row=palette.base[1]+i+1;
                int subtract=row==0 ? 13 : row<=8 ? int(row) : 0;
                return 32+term-subtract+(i&1 ? 97 : 0);
            });
        };
        draw("dyn_per_pixel",full,0,0);
        draw("dyn_last_eight",full,4088,0);
        draw("dyn_cross_limit",full,4095,0);
        draw("dyn_short",four,0,0);
        draw("dyn_unbound",nullptr,0,0);
        // The relative selector and the encoded row offset are independent.
        // Verify 32-bit addition at the wrap point on this Windows build.
        palette.base[2]=0x41500000; // 13.0f in the header vector
        palette.base[1]=0xffffffffu;
        draw("dyn_wrap",full,0xffffffffu,0);
        palette.base[1]=0x10000;
        draw("dyn_high_bits",full,0x10000,0);
        palette.base[1]=0;
        for (auto &matrix:bones) matrix[0][3]+=0.25f;
        c->UpdateSubresource(matrices,0,nullptr,bones,0,0);
        draw("dyn_moved",full,4088,4);
        c->PSSetConstantBuffers(13,1,none);
        c->PSSetConstantBuffers(6,1,none);
        c->GSSetConstantBuffers(13,1,none);
        c->VSSetConstantBuffers(5,2,none);
        c->VSSetShader(previous,nullptr,0);
        c->GSSetShader(nullptr,nullptr,0);
        c->PSSetShader(old,nullptr,0);
        if (previous) previous->Release();
        if (old) old->Release();
    }
    if (four) four->Release();
    if (full) full->Release();
    if (terms) terms->Release();
    if (matrices) matrices->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}
}
