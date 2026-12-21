// The frequency fixture uses a viewport at (8,8). Pixel coordinates
// include the viewport origin, and the first triangle starts at (10,10).
namespace position_input {
static void ten(ID3D10Device *d,bool newer) {
    ID3D10PixelShader *ps=nullptr;
    HRESULT hr=d->CreatePixelShader(pixelPosition40_code,sizeof(pixelPosition40_code),&ps);
    check("ten_position_center",hr==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(centroidPosition40_code,sizeof(centroidPosition40_code),&ps);
    check("ten_position_centroid",hr==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(samplePosition_code,sizeof(samplePosition_code),&ps);
    check("ten_position_sample",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static UINT unorm(UINT n,UINT d) {
    return n>=d ? 255 : (n*255+d/2)/d;
}

// X and Y in sixteenths of a pixel. Depth is in units of 1/512.
// The interpolated 1/W is in units of 1/256. Alpha encodes W/2.
static UINT packed(UINT x,UINT y,UINT z=128,UINT inverse=256) {
    return (unorm(128,inverse)<<24)|(unorm(x,256)<<16)|(unorm(y,256)<<8)|unorm(z,512);
}

static UINT ramp(UINT x,UINT y) {
    // Triangle 15 has post-divide depths 1/8, 5/8 and 3/8.
    // The W of its right vertex is two.
    return packed(160+x,160+y,64+2*x+y,256-x);
}

struct Shaders {
    ID3D11PixelShader *center=nullptr,*xy=nullptr,*centroid=nullptr;
    ID3D11PixelShader *delta=nullptr,*sample=nullptr,*mixed=nullptr;

    template<class Create> bool init(Create create) {
        bool ok=check("pos_center",create(pixelPosition40_code,sizeof(pixelPosition40_code),&center));
        ok &= check("pos_xy",create(positionXY40_code,sizeof(positionXY40_code),&xy));
        ok &= check("pos_centroid",create(centroidPosition40_code,sizeof(centroidPosition40_code),&centroid));
        ok &= check("pos_delta",create(positionDelta40_code,sizeof(positionDelta40_code),&delta));
        ok &= check("pos_sample",create(samplePosition_code,sizeof(samplePosition_code),&sample));
        ok &= check("pos_mixed",create(mixedPosition_code,sizeof(mixedPosition_code),&mixed));
        return ok;
    }

    ~Shaders() {
        if (center) center->Release();
        if (xy) xy->Release();
        if (centroid) centroid->Release();
        if (delta) delta->Release();
        if (sample) sample->Release();
        if (mixed) mixed->Release();
    }

    void single(ID3D11DeviceContext *c,ID3D11RenderTargetView *view,
                ID3D11Texture2D *dst,ID3D11Texture2D *back) {
        auto triangle=[&](ID3D11PixelShader *ps,UINT start) {
            c->PSSetShader(ps,nullptr,0);
            c->ClearRenderTargetView(view,samples::black);
            c->Draw(3,start);
        };
        triangle(center,15);
        check("pos_single",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<11 ? ramp((x-2)*16+8,(y-2)*16+8) : 0;
        }));
        triangle(xy,0);
        check("pos_xy_only",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            if (x<2 || y<2 || x+y>=11) return 0;
            UINT u=unorm(2*x+17,64),v=unorm(2*y+17,64);
            return (v<<24)|(u<<16)|(v<<8)|u;
        }));
        triangle(delta,0);
        check("pos_derivatives",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<11 ? 0xffff0000 : 0;
        }));
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        c->PSSetShader(center,nullptr,0);
        c->ClearRenderTargetView(view,samples::black);
        c->Draw(2,9);
        check("pos_line",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return y==3 && x>=2 && x<10 ? packed(136+16*x,184) : 0;
        }));
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    }

    template<class Draw,class Read> void edges(ID3D11DeviceContext *c,DXGI_SAMPLE_DESC pattern,
                                                Draw draw,Read read) {
        const UINT last=pattern.Count-1;
        draw(sample,15);
        UINT end=pattern.Quality ? ramp(24,24) :
                 pattern.Count==2 ? ramp(20,20) : pattern.Count==4 ? ramp(26,30) :
                 pattern.Count==8 ? ramp(31,17) : ramp(17,16);
        check("pos_last",read(last,end));
        if (pattern.Count!=4 || pattern.Quality) return;
        const UINT x[]={22,30,18,26},y[]={18,22,26,30};
        for (UINT i=0;i<4;++i) check("pos_samples",read(i,ramp(x[i],y[i])));
        draw(mixed,15);
        for (UINT i=0;i<4;++i)
            check("pos_center_index",read(i,0xff000000|(ramp(24,24)&0xffff00)|unorm(i,4)));
        draw(center,15);
        check("pos_edge",read(2,ramp(56,72),13,14));
        draw(centroid,15);
        check("pos_full",read(2,ramp(24,24)));
        check("pos_centroid_edge",read(2,ramp(54,66),13,14));
        draw(centroid,15,12);
        check("pos_centroid_mask",read(2,ramp(50,74),13,14));
        draw(center,6);
        check("pos_clipped",read(1,packed(184,184,80,232)));
        D3D11_VIEWPORT vp={8,8,32,32,.25f,.75f};
        c->RSSetViewports(1,&vp);
        draw(center,15);
        vp.MinDepth=0;
        vp.MaxDepth=1;
        c->RSSetViewports(1,&vp);
        check("pos_viewport_depth",read(0,packed(184,184,196,232)));
    }

    template<class Draw,class Read> void primitives(ID3D11DeviceContext *c,Draw draw,Read read) {
        const UINT x[]={182,190,178,186},y[]={178,182,186,190};
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
        draw(sample,9,~0u,2);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        for (UINT i=0;i<4;++i) check("pos_line_sample",read(i,packed(x[i],y[i])));
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        draw(sample,11,~0u,1);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        for (UINT i=0;i<4;++i) check("pos_point_sample",read(i,packed(x[i],y[i])));
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        draw(delta,11,~0u,1);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        check("pos_point_helpers",read(0,0xffff0000));
    }

    template<class Read> void bias(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11RenderTargetView *rt,
                                   ID3D11DepthStencilView *ds,Read read) {
        D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,1<<22,0,0,TRUE};
        ID3D11RasterizerState *state=nullptr;
        if (check("pos_bias_state",d->CreateRasterizerState(&rd,&state)==S_OK && state)) {
            c->RSSetState(state);
            c->OMSetRenderTargets(1,&rt,ds);
            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
            c->ClearRenderTargetView(rt,samples::black);
            c->PSSetShader(center,nullptr,0);
            c->Draw(3,0);
            c->RSSetState(nullptr);
            check("pos_bias",read(1,packed(184,184,192)));
        }
        if (state) state->Release();
    }
};
}
