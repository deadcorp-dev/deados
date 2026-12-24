// The strip's two triangles get different layers from vertices 0 and 1.
// Color and depth views have different origins. All indices are view-relative.
namespace layers {
static void ten(ID3D10Device *d) {
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_layer_gs",d->CreateGeometryShader(layerStrip40_code,sizeof(layerStrip40_code),&gs)==S_OK && gs);
    check("ten_layer_ps",d->CreatePixelShader(layerColor40_code,sizeof(layerColor40_code),&ps)==S_OK && ps);
    if (gs) gs->Release();
    if (ps) ps->Release();
}

struct Params {
    UINT first, second, padding[2];
    float delta[4];
};

static void capture(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Buffer *cb) {
    D3D11_SO_DECLARATION_ENTRY field={0,"SV_RenderTargetArrayIndex",0,1,1,0};
    UINT stride=4,offset=0;
    auto create=[&](ID3D11GeometryShader **out) {
        return d->CreateGeometryShaderWithStreamOutput(layerStrip40_code,sizeof(layerStrip40_code),
                                                       &field,1,&stride,1,0,nullptr,out);
    };
    ID3D11GeometryShader *gs=nullptr;
    check("layer_stream_lane",create(nullptr)==E_INVALIDARG);
    field.StartComponent=0;
    if (!check("layer_stream_gs",create(&gs)==S_OK && gs)) return;
    const UINT blank[6]={};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC b={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    if (check("layer_stream_buffers",output && d->CreateBuffer(&b,nullptr,&read)==S_OK && read)) {
        Params p={17,42,{},{0,-.5f,0,0}};
        c->UpdateSubresource(cb,0,nullptr,&p,0,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        c->GSSetShader(gs,nullptr,0);
        c->SOSetTargets(1,&output,&offset);
        c->Draw(3,0);
        c->SOSetTargets(0,nullptr,nullptr);
        c->CopyResource(read,output);
        D3D11_MAPPED_SUBRESOURCE map={};
        if (check("layer_stream_map",c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK)) {
            const UINT *v=(const UINT *)map.pData;
            check("layer_stream_even",v && v[0]==17 && v[1]==42 && v[2]==53);
            check("layer_stream_odd",v && v[3]==42 && v[4]==78 && v[5]==53);
            c->Unmap(read,0);
        }
    }
    if (output) output->Release();
    if (read) read->Release();
    gs->Release();
}

static void render(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                   ID3D11Texture2D *back, ID3D11Buffer *cb, UINT n) {
    const bool ms=n>1;
    const UINT mip=ms?0:1;
    D3D11_TEXTURE2D_DESC t={64u<<mip,48u<<mip,mip+1,5,msaa::color,{n,0},
                            D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *color=nullptr,*depth=nullptr;
    ID3D11RenderTargetView *all=nullptr,*rt=nullptr;
    ID3D11DepthStencilView *ds=nullptr,*block=nullptr;
    bool ok=check("layer_color",d->CreateTexture2D(&t,nullptr,&color)==S_OK && color);
    D3D11_RENDER_TARGET_VIEW_DESC rd={t.Format,ms?D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY:
                                                    D3D11_RTV_DIMENSION_TEXTURE2DARRAY};
    if (ms) rd.Texture2DMSArray={0,5};
    else rd.Texture2DArray={mip,0,5};
    ok &= check("layer_all",color && d->CreateRenderTargetView(color,&rd,&all)==S_OK && all);
    if (ms) rd.Texture2DMSArray={1,3};
    else rd.Texture2DArray={mip,1,3};
    ok &= check("layer_target",color && d->CreateRenderTargetView(color,&rd,&rt)==S_OK && rt);
    t.Format=DXGI_FORMAT_D32_FLOAT;
    t.ArraySize=4;
    t.BindFlags=D3D11_BIND_DEPTH_STENCIL;
    ok &= check("layer_depth",d->CreateTexture2D(&t,nullptr,&depth)==S_OK && depth);
    if (depth) {
        ds=cascades::depth(d,depth,t.Format,ms,mip,0,3);
        block=cascades::depth(d,depth,t.Format,ms,mip,1,1);
        depth->Release();
    }
    if (ok && ds && block) {
        auto run=[&](UINT first,UINT second,bool blocked) {
            Params p={first,second,{},{0,-.5f,0,0}};
            c->UpdateSubresource(cb,0,nullptr,&p,0,0);
            c->ClearRenderTargetView(all,samples::black);
            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
            if (blocked) c->ClearDepthStencilView(block,D3D11_CLEAR_DEPTH,.25f,0);
            c->OMSetRenderTargets(1,&rt,ds);
            c->Draw(3,0);
            c->OMSetRenderTargets(0,nullptr,nullptr);
        };
        auto verify=[&](UINT slice,UINT upper,UINT lower) {
            if (ms) c->ResolveSubresource(back,0,color,slice,msaa::color);
            else c->CopySubresourceRegion(back,0,0,0,0,color,2*slice+1,nullptr);
            return msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                if (x<2 || x>=10 || y<2 || y>=10) return 0;
                // The four-sample pattern splits a diagonal pixel evenly.
                UINT red=ms && x+y==11 ? (upper+lower+1)/2 : x+y<11 ? upper : lower;
                return red*0x01010000;
            });
        };
        run(1,2,false);
        check("layer_before",verify(0,0,0));
        check("layer_zero",verify(1,0,0));
        check("layer_first",verify(2,32,0));
        check("layer_odd",verify(3,0,64));
        check("layer_after",verify(4,0,0));
        run(2,1,true);
        check("layer_depth_blocked",verify(2,0,0));
        check("layer_depth_pass",verify(3,64,0));
        // An invalid output index selects slice zero. The pixel shader
        // still reads the original integer, encoded here as 7/8 red.
        run(7,2,false);
        check("layer_fallback",verify(1,223,0));
        check("layer_valid_neighbor",verify(3,0,64));
    }
    if (ds) ds->Release();
    if (block) block->Release();
    if (all) all->Release();
    if (rt) rt->Release();
    if (color) color->Release();
}

// The same strip selects W planes relative to the 3D view's FirstWSlice.
static void volumeStrip(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11Buffer *cb) {
    D3D11_TEXTURE3D_DESC t={128,96,10,2,DXGI_FORMAT_R8G8B8A8_UNORM,D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET};
    ID3D11Texture3D *image=nullptr,*stage=nullptr;
    ID3D11RenderTargetView *all=nullptr,*part=nullptr;
    if (!check("volume_strip",d->CreateTexture3D(&t,nullptr,&image)==S_OK && image)) return;
    D3D11_RENDER_TARGET_VIEW_DESC v={t.Format,D3D11_RTV_DIMENSION_TEXTURE3D};
    v.Texture3D={1,0,5};
    bool ok=check("volume_strip_all",d->CreateRenderTargetView(image,&v,&all)==S_OK && all);
    v.Texture3D={1,1,3};
    ok &= check("volume_strip_part",d->CreateRenderTargetView(image,&v,&part)==S_OK && part);
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("volume_strip_stage",d->CreateTexture3D(&t,nullptr,&stage)==S_OK && stage);
    if (ok) {
        Params p={1,2,{},{0,-.5f,0,0}};
        c->UpdateSubresource(cb,0,nullptr,&p,0,0);
        c->ClearRenderTargetView(all,samples::black);
        c->OMSetRenderTargets(1,&part,nullptr);
        c->Draw(3,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        c->CopySubresourceRegion(stage,1,0,0,0,image,1,nullptr);
        D3D11_MAPPED_SUBRESOURCE m={};
        if (check("volume_strip_map",c->Map(stage,1,D3D11_MAP_READ,0,&m)==S_OK)) {
            bool match=true;
            for (UINT z=0;z<5;z++) for (UINT y=0;y<48;y++) {
                auto row=(const UINT*)((const BYTE*)m.pData+z*m.DepthPitch+y*m.RowPitch);
                for (UINT x=0;x<64;x++) {
                    UINT value=0;
                    // The shared viewport starts at (8, 8).
                    if (x>=10 && x<18 && y>=10 && y<18)
                        value=x+y<27 ? (z==2 ? 32 : 0) : (z==3 ? 64 : 0);
                    match &= row[x]==value*0x01000001;
                }
            }
            check("volume_strip_planes",match);
            c->Unmap(stage,1);
        }
    }
    if (stage) stage->Release();
    if (all) all->Release();
    if (part) part->Release();
    check("volume_strip_release",image->Release()==0);
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, const float *orange) {
    using primitives::point;
    const primitives::Vertex vertices[]={point(2,2,1,.5f),point(10,2,1,.5f),point(2,10,1,.5f)};
    const Params init={};
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    auto cb=make_buffer(d,&init,sizeof(init),D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Buffer *prev=nullptr;
    UINT stride,offset,sz=sizeof(vertices[0]),zero=0;
    c->IAGetVertexBuffers(0,1,&prev,&stride,&offset);
    ID3D11GeometryShader *gs=nullptr;
    ID3D11PixelShader *ps=nullptr,*old=nullptr;
    c->PSGetShader(&old,nullptr,nullptr);
    bool ok=check("layer_bindings",vb && cb && prev && old);
    ok &= check("layer_gs",d->CreateGeometryShader(layerStrip40_code,sizeof(layerStrip40_code),nullptr,&gs)==S_OK && gs);
    ok &= check("layer_ps",d->CreatePixelShader(layerColor40_code,sizeof(layerColor40_code),nullptr,&ps)==S_OK && ps);
    if (ok) {
        c->IASetVertexBuffers(0,1,&vb,&sz,&zero);
        c->GSSetConstantBuffers(0,1,&cb);
        c->PSSetShader(ps,nullptr,0);
        capture(d,c,cb);
        c->GSSetShader(gs,nullptr,0);
        render(d,c,dst,back,cb,1);
        render(d,c,dst,back,cb,4);
        volumeStrip(d,c,cb);
        viewports::draws(d,c,view,dst,back,cb);
        ID3D11Buffer *none=nullptr;
        c->GSSetConstantBuffers(0,1,&none);
        c->GSSetShader(nullptr,nullptr,0);
        c->PSSetShader(old,nullptr,0);
        c->IASetVertexBuffers(0,1,&prev,&stride,&offset);
        c->OMSetRenderTargets(1,&view,nullptr);
        c->ClearRenderTargetView(view,orange);
    }
    if (gs) gs->Release();
    if (ps) ps->Release();
    if (old) old->Release();
    if (prev) prev->Release();
    if (vb) vb->Release();
    if (cb) cb->Release();
    check("layer_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
