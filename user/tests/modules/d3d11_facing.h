// Compare both windings of the same projected triangle with culling disabled.
namespace facing {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10PixelShader *ps=nullptr;
    HRESULT hr=d->CreatePixelShader(faceColor40_code,sizeof(faceColor40_code),&ps);
    check("ten_face_color",hr==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(faceSample_code,sizeof(faceSample_code),&ps);
    check("ten_face_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static bool raster(ID3D11Device *d,ID3D11DeviceContext *c,const D3D11_RASTERIZER_DESC &rd) {
    ID3D11RasterizerState *state=nullptr;
    bool ok=check("face_raster",d->CreateRasterizerState(&rd,&state)==S_OK && state);
    if (ok) c->RSSetState(state);
    if (state) state->Release();
    return ok;
}

static const UINT red=0xffff0000,blue=0xff0000ff;

struct Shaders {
    ID3D11PixelShader *color=nullptr,*tint=nullptr,*bits=nullptr,*sample=nullptr,*mask=nullptr;

    template<class Create> bool init(Create create) {
        bool ok=check("face_color",create(faceColor40_code,sizeof(faceColor40_code),&color));
        ok &= check("face_tint",create(faceTint40_code,sizeof(faceTint40_code),&tint));
        ok &= check("face_bits",create(faceBits40_code,sizeof(faceBits40_code),&bits));
        ok &= check("face_sample",create(faceSample_code,sizeof(faceSample_code),&sample));
        ok &= check("face_mask",create(faceMask_code,sizeof(faceMask_code),&mask));
        return ok;
    }

    ~Shaders() {
        if (color) color->Release();
        if (tint) tint->Release();
        if (bits) bits->Release();
        if (sample) sample->Release();
        if (mask) mask->Release();
    }

    void single(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                ID3D11Texture2D *dst,ID3D11Texture2D *back) {
        auto run=[&](ID3D11PixelShader *ps,UINT start,
                     D3D11_PRIMITIVE_TOPOLOGY topology=D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,UINT count=3) {
            c->PSSetShader(ps,nullptr,0);
            c->IASetPrimitiveTopology(topology);
            c->ClearRenderTargetView(view,samples::black);
            c->Draw(count,start);
        };
        D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE};
        for (int ccw=0;ccw<2;++ccw) {
            rd.FrontCounterClockwise=ccw;
            if (!raster(d,c,rd)) continue;
            for (int reversed=0;reversed<2;++reversed) {
                UINT start=reversed ? 18 : 0;
                bool front=ccw==reversed;
                run(color,start);
                check("face_winding",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    return x>=2 && y>=2 && x+y<11 ? (front ? red : blue) : 0;
                }));
                run(bits,start);
                check("face_boolean",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    return front && x>=2 && y>=2 && x+y<11 ? ~0u : 0;
                }));
                run(tint,start);
                check("face_varying",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    if (x<2 || y<2 || x+y>=11) return 0;
                    UINT u=(255*(2*x-3)+8)/16,v=(255*(2*y-3)+8)/16;
                    return 0xff000000|(v<<8)|(front ? u<<16 : u);
                }));
            }
            run(color,6);
            check("face_clipped",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return x>=2 && x<6 && y>=2 && x+y<11 ? (ccw ? blue : red) : 0;
            }));
            run(color,21,D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,4);
            check("face_strip",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                return x>=2 && y>=2 && x<10 && y<10 ? (ccw ? blue : red) : 0;
            }));
        }
        // The triangle is back-facing. Only independent lines and points
        // should be front-facing in this state.
        rd.FillMode=D3D11_FILL_WIREFRAME;
        if (raster(d,c,rd)) {
            run(color,21);
            check("face_wire",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && y>=2 && x+y<=12 && (x==2 || y==2 || x+y==12) ? blue : 0;
            }));
        }
        rd.FillMode=D3D11_FILL_SOLID;
        rd.CullMode=D3D11_CULL_FRONT;
        if (raster(d,c,rd)) {
            run(color,18);
            check("face_culled",msaa::exact(c,dst,back,[](int,int)->UINT { return 0; }));
            run(color,9,D3D11_PRIMITIVE_TOPOLOGY_LINELIST,2);
            check("face_line",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && x<10 && y==3 ? red : 0;
            }));
            run(color,11,D3D11_PRIMITIVE_TOPOLOGY_POINTLIST,1);
            check("face_point",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x==3 && y==3 ? red : 0;
            }));
        }
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->RSSetState(nullptr);
    }

    template<class Draw,class Read> void multisample(ID3D11Device *d,ID3D11DeviceContext *c,
                                                     Draw draw,Read read) {
        D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE,FALSE,TRUE};
        if (raster(d,c,rd)) {
            for (int reversed=0;reversed<2;++reversed) {
                UINT start=reversed ? 18 : 0;
                draw(sample,start);
                for (UINT i=0;i<4;++i)
                    check("face_packed",read(i,(reversed ? blue : red)|(((255*i+2)/4)<<8)));
                draw(mask,start);
                for (UINT i=0;i<4;++i)
                    check("face_coverage",read(i,((reversed ? 5 : 10)&(1u<<i)) ? 0xffffff00 : 0));
            }
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
            draw(color,9,~0u,2);
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            for (UINT i=0;i<4;++i) check("face_ms_line",read(i,red));
        }
        rd.FrontCounterClockwise=TRUE;
        rd.FillMode=D3D11_FILL_WIREFRAME;
        if (raster(d,c,rd)) {
            draw(color,21);
            c->RSSetState(nullptr);
            for (UINT i=0;i<4;++i) check("face_ms_wire",read(i,blue,13,10));
        }
        c->RSSetState(nullptr);
    }
};
}
