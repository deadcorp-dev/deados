// The three vector programs keep eight temporaries live. The loop
// dispatches to case labels beyond the first 256 instructions.
namespace wide_shaders {
static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr,*loop=nullptr;
    check("ten_wide_vs",d->CreateVertexShader(wideVertex40_code,sizeof(wideVertex40_code),&vs)==S_OK && vs);
    check("ten_wide_gs",d->CreateGeometryShader(wideGeometry40_code,sizeof(wideGeometry40_code),&gs)==S_OK && gs);
    check("ten_wide_ps",d->CreatePixelShader(widePixel40_code,sizeof(widePixel40_code),&ps)==S_OK && ps);
    check("ten_wide_loop",d->CreatePixelShader(wideLoop40_code,sizeof(wideLoop40_code),&loop)==S_OK && loop);
    if (loop) loop->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

struct Words { UINT v[4]; };

static Words transform(Words x) {
    UINT a[4],b[4],c[4],d[4],e[4],f[4],g[4];
    for (int i=0;i<4;++i) a[i]=x.v[i]*3+1;
    for (int i=0;i<4;++i) b[i]=a[(i+1)%4]^x.v[i];
    for (int i=0;i<4;++i) c[i]=b[(i+2)%4]*5+a[i];
    for (int i=0;i<4;++i) d[i]=c[(i+3)%4]^b[i];
    for (int i=0;i<4;++i) e[i]=d[i]*7+c[i];
    for (int i=0;i<4;++i) f[i]=e[(i+1)%4]^d[i];
    for (int i=0;i<4;++i) g[i]=f[i]*11+e[i];
    for (int i=0;i<4;++i) {
        UINT h=g[(i+2)%4]^f[i];
        for (UINT j=1;j<=20;++j) {
            h=h*13+j;
            h^=h>>9;
        }
        x.v[i]=(((((h+a[i])^b[i])+c[i])^d[i])+e[i])^(f[i]+g[i]);
    }
    return x;
}

static int switched(UINT s) {
    for (int j=0;j<2;++j) {
        for (UINT i=0;i<90;++i) {
            s=s*1664525u+1013904223u+i;
            s^=s>>11;
        }
        switch (s&3) {
        case 0: s+=13; break;
        case 1: s^=29; break;
        case 2: s-=11; break;
        default: s+=41; break;
        }
    }
    return s&255;
}

template<class Vertex,class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,const Vertex *vertices,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr,*previous=nullptr;
    ID3D11GeometryShader *gs=nullptr,*pass=nullptr;
    ID3D11PixelShader *ps=nullptr,*loop=nullptr,*old=nullptr;
    D3D11_SO_DECLARATION_ENTRY field={0,"COLOR",0,0,4,0};
    UINT stride=16,zero=0;
    auto create=[&](const char *name,const auto &code,ID3D11GeometryShader **out) {
        check(name,d->CreateGeometryShaderWithStreamOutput(code,sizeof(code),&field,1,&stride,1,
                                                           0,nullptr,out)==S_OK && *out);
    };
    check("wide_validate",d->CreatePixelShader(wideLoop40_code,sizeof(wideLoop40_code),nullptr,nullptr)==S_FALSE);
    check("wide_vs",d->CreateVertexShader(wideVertex40_code,sizeof(wideVertex40_code),nullptr,&vs)==S_OK && vs);
    check("wide_ps",d->CreatePixelShader(widePixel40_code,sizeof(widePixel40_code),nullptr,&ps)==S_OK && ps);
    check("wide_loop",d->CreatePixelShader(wideLoop40_code,sizeof(wideLoop40_code),nullptr,&loop)==S_OK && loop);
    create("wide_pass",wideVertex40_code,&pass);
    create("wide_gs",wideGeometry40_code,&gs);
    const Words blank[4]={};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    if (check("wide_resources",output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read) &&
        vs && pass && gs && ps && loop) {
        c->VSGetShader(&previous,nullptr,nullptr);
        c->PSGetShader(&old,nullptr,nullptr);
        c->VSSetShader(vs,nullptr,0);
        auto capture=[&](ID3D11GeometryShader *shader) {
            begin(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
            c->GSSetShader(shader,nullptr,0);
            c->SOSetTargets(1,&output,&zero);
            c->Draw(4,0);
            c->SOSetTargets(0,nullptr,nullptr);
            c->CopyResource(read,output);
            D3D11_MAPPED_SUBRESOURCE map={};
            if (c->Map(read,0,D3D11_MAP_READ,0,&map)!=S_OK) return false;
            const auto data=static_cast<const UINT *>(map.pData);
            bool ok=data!=nullptr;
            for (int i=0;ok && i<4;++i) {
                Words words;
                CopyMemory(&words,vertices[i].position,sizeof(words));
                words=transform(words);
                if (shader==gs) words=transform(words);
                for (int j=0;j<4;++j) ok &= data[i*4+j]==words.v[j];
            }
            c->Unmap(read,0);
            return ok;
        };
        check("wide_vertex_words",capture(pass));
        check("wide_geometry_words",capture(gs));
        c->GSSetShader(nullptr,nullptr,0);
        auto quad=[&](ID3D11PixelShader *shader) {
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->PSSetShader(shader,nullptr,0);
            c->Draw(4,0);
        };
        quad(ps);
        pixels("wide_pixel_words",[](int x,int y) {
            if (x<2 || x>=10 || y<2 || y>=10) return -1;
            Words w=transform({UINT(x+8),UINT(y+8),3,7});
            return int((w.v[0]^w.v[1]^w.v[2]^w.v[3])&255);
        });
        quad(loop);
        pixels("wide_late_switch",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? switched(x+8+(y+8)*17) : -1;
        });
        c->VSSetShader(previous,nullptr,0);
        c->PSSetShader(old,nullptr,0);
        if (previous) previous->Release();
        if (old) old->Release();
    }
    if (read) read->Release();
    if (output) output->Release();
    if (pass) pass->Release();
    if (gs) gs->Release();
    if (loop) loop->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
}
}
