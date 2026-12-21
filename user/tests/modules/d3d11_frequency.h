// Read individual shader outputs before resolving so that a permutation
// of the sample indices cannot pass by producing the same average.
namespace frequency {
static void ten(ID3D10Device *d,bool newer) {
    centroid::ten(d);
    position_input::ten(d,newer);
    facing::ten(d,newer);
    primitive_id::ten(d);
    depth_output::ten(d,newer);
    cutout::ten(d,newer);
    for (const auto &test:branching::variants) branching::ten(d,newer,test);
    shader_loops::ten(d,newer);
    switches::ten(d,newer);
    dots::ten(d,newer);
    roots::ten(d,newer);
    fractional::ten(d,newer);
    comparison::ten(d,newer);
    bitwise::ten(d,newer);
    transcendental::ten(d,newer);
    geometry_math::ten(d,newer);
    geometry_texture::ten(d,newer);
    geometry_primitives::ten(d);
    adjacency::ten(d);
    vertex_formats::ten(d,newer);
    typed_buffers::ten(d);
    compact_varyings::ten(d);
    flat_fields::ten(d,newer);
    wide_shaders::ten(d);
    graphics_constants::ten(d);
    indexed_constants::ten(d);
    immediate_constants::ten(d);
    wide_registers::ten(d,newer);
    ID3D10PixelShader *ps=nullptr;
    HRESULT hr=d->CreatePixelShader(sampleNumber_code,sizeof(sampleNumber_code),&ps);
    check("ten_sample_frequency",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(outputCoverage_code,sizeof(outputCoverage_code),&ps);
    check("ten_coverage",newer ? hr==S_OK && ps : hr==E_INVALIDARG && !ps);
    if (ps) ps->Release();
}

static UINT number(UINT i) {
    return 0xff000000 | (((i*255+8)/16)<<16);
}

static void draws(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11RenderTargetView *view,
                  ID3D11Texture2D *dst, ID3D11Texture2D *back, const float *orange) {
    // The second triangle projects onto the first. Its right vertex has
    // twice the clip W to distinguish the two sample interpolation modes.
    static const primitives::Vertex vertices[]={
        {{2.f/32,2.f/32,.25f,1},{0,0,0,1}}, {{10.f/32,2.f/32,.25f,1},{1,0,0,1}},
        {{2.f/32,10.f/32,.25f,1},{0,1,0,1}},
        {{2.f/32,2.f/32,.25f,1},{0,0,0,1}}, {{.125f,-.375f,.5f,2},{1,0,0,1}},
        {{2.f/32,10.f/32,.25f,1},{0,1,0,1}},
        // Clip the varying-W edge at the near plane.
        {{2.f/32,2.f/32,.25f,1},{0,0,0,1}}, {{.125f,-.375f,-.5f,2},{1,0,0,1}},
        {{2.f/32,10.f/32,.25f,1},{0,1,0,1}},
        {{2.f/32,3.5f/32,.25f,1},{0,0,0,1}}, {{10.f/32,3.5f/32,.25f,1},{1,0,0,1}},
        {{3.5f/32,3.5f/32,.25f,1},{1,1,1,1}},
        // A vertical edge bisects the left column of an aligned quad.
        {{0,2.f/32,.25f,1},{0,0,0,1}}, {{4.5f/32,2.f/32,.25f,1},{.5625f,0,0,1}},
        {{4.5f/32,10.f/32,.25f,1},{.5625f,0,0,1}},
        // Vary both depth and clip W over the original footprint.
        {{2.f/32,2.f/32,.125f,1},{}}, {{.125f,-.375f,1.25f,2},{}},
        {{2.f/32,10.f/32,.375f,1},{}},
        // Reverse the first triangle, preserving each vertex's color.
        {{2.f/32,2.f/32,.25f,1},{0,0,0,1}}, {{2.f/32,10.f/32,.25f,1},{0,1,0,1}},
        {{10.f/32,2.f/32,.25f,1},{1,0,0,1}},
        // Align the strip's perimeter with pixel centers for wireframe.
        {{2.5f/32,2.5f/32,.25f,1},{}}, {{10.5f/32,2.5f/32,.25f,1},{}},
        {{2.5f/32,10.5f/32,.25f,1},{}}, {{10.5f/32,10.5f/32,.25f,1},{}},
        // A second strip twelve pixels to the right of the first.
        {{14.5f/32,2.5f/32,.25f,1},{}}, {{22.5f/32,2.5f/32,.25f,1},{}},
        {{14.5f/32,10.5f/32,.25f,1},{}}, {{22.5f/32,10.5f/32,.25f,1},{}}
    };
    auto vb=make_buffer(d,vertices,sizeof(vertices),D3D11_BIND_VERTEX_BUFFER);
    UINT args[4]={};
    auto cb=make_buffer(d,args,sizeof(args),D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Buffer *prev=nullptr,*pc=nullptr;
    ID3D11PixelShader *old=nullptr,*id=nullptr,*color=nullptr,*linear=nullptr,*mixed=nullptr,*alpha=nullptr,*load=nullptr;
    UINT stride,offset,sz=sizeof(vertices[0]),zero=0;
    c->IAGetVertexBuffers(0,1,&prev,&stride,&offset);
    c->PSGetShader(&old,nullptr,nullptr);
    c->PSGetConstantBuffers(0,1,&pc);
    bool ok=check("freq_bindings",vb && cb && prev && old && pc);
    auto shader=[&](const void *bytes,SIZE_T length,ID3D11PixelShader **out) {
        return d->CreatePixelShader(bytes,length,nullptr,out)==S_OK && *out;
    };
    ok &= check("freq_index",shader(sampleNumber_code,sizeof(sampleNumber_code),&id));
    ok &= check("freq_color",shader(sampleColor_code,sizeof(sampleColor_code),&color));
    ok &= check("freq_linear",shader(sampleLinear_code,sizeof(sampleLinear_code),&linear));
    ok &= check("freq_mixed",shader(sampleMixed_code,sizeof(sampleMixed_code),&mixed));
    ok &= check("freq_alpha",shader(sampleAlpha_code,sizeof(sampleAlpha_code),&alpha));
    ok &= check("freq_read",shader(msOffset_code,sizeof(msOffset_code),&load));
    ID3D11PixelShader *mask=nullptr,*perSample=nullptr,*depthOnly=nullptr,*input=nullptr;
    ID3D11PixelShader *selected=nullptr;
    check("coverage_output",shader(outputCoverage_code,sizeof(outputCoverage_code),&mask));
    check("coverage_sample",shader(sampleCoverage_code,sizeof(sampleCoverage_code),&perSample));
    check("coverage_only",shader(depthCoverage_code,sizeof(depthCoverage_code),&depthOnly));
    check("coverage_selected",shader(selectedCoverage_code,sizeof(selectedCoverage_code),&selected));
    check("coverage_input_level",d->CreatePixelShader(inputCoverage_code,sizeof(inputCoverage_code),
          nullptr,&input)==E_INVALIDARG && !input);
    if (input) input->Release();
    centroid::Shaders centroids;
    bool testCentroid=centroids.init(shader);
    position_input::Shaders positions;
    bool testPosition=positions.init(shader);
    facing::Shaders faces;
    bool testFace=faces.init(shader);
    ID3D11PixelShader *primitiveSample=nullptr;
    check("primid_sample",shader(primitiveSample_code,sizeof(primitiveSample_code),&primitiveSample));
    depth_output::Shaders depths;
    bool testDepth=depths.init(shader);
    cutout::Shaders cutouts;
    bool testDiscard=cutouts.init(shader);
    if (ok) {
        c->IASetVertexBuffers(0,1,&vb,&sz,&zero);
        c->PSSetConstantBuffers(0,1,&cb);
        if (testPosition) positions.single(c,view,dst,back);
        if (testFace) faces.single(d,c,view,dst,back);
        primitive_id::single(d,c,view,dst,back);
        if (testDepth) depths.single(d,c,view,dst,back,cb);
        if (testDiscard) cutouts.single(d,c,view,dst,back,cb);
        for (const auto &test:branching::variants) branching::single(d,c,view,dst,back,cb,test);
        shader_loops::single(d,c,view,dst,back,cb);
        switches::single(d,c,view,dst,back,cb);
        dots::single(d,c,view,dst,back,cb);
        roots::single(d,c,view,dst,back,cb);
        fractional::single(d,c,view,dst,back,cb);
        comparison::single(d,c,view,dst,back,cb);
        bitwise::single(d,c,view,dst,back,cb);
        transcendental::single(d,c,view,dst,back,cb);
        geometry_math::single(d,c,view,dst,back,cb);
        geometry_texture::single(d,c,view,dst,back,cb);
        c->PSSetShader(id,nullptr,0);
        c->ClearRenderTargetView(view,samples::black);
        c->Draw(3,0);
        check("freq_single",msaa::exact(c,dst,back,[](int x,int y)->UINT {
            return x>=2 && y>=2 && x+y<11 ? number(0) : 0;
        }));
        if (testCentroid) {
            c->PSSetShader(centroids.linear,nullptr,0);
            c->ClearRenderTargetView(view,samples::black);
            c->Draw(3,3);
            check("centroid_single",msaa::exact(c,dst,back,[](int x,int y)->UINT {
                return x>=2 && y>=2 && x+y<11 ? centroid::color((x-2)*16+8,(y-2)*16+8) : 0;
            }));
        }
        auto setMask=[&](UINT bits) {
            args[0]=bits;
            c->UpdateSubresource(cb,0,nullptr,args,0,0);
        };
        const UINT green=0x0000ff00;
        if (mask) {
            c->PSSetShader(mask,nullptr,0);
            for (UINT bits=1;bits<=2;++bits) {
                setMask(bits);
                c->ClearRenderTargetView(view,samples::black);
                c->Draw(3,0);
                check("coverage_single",msaa::exact(c,dst,back,[&](int x,int y)->UINT {
                    return bits==1 && x>=2 && y>=2 && x+y<11 ? green : 0;
                }));
            }
        }
        const DXGI_SAMPLE_DESC patterns[]={{2,0},{4,0},{8,0},{16,0},{4,UINT(D3D11_CENTER_MULTISAMPLE_PATTERN)}};
        for (auto sample:patterns) {
            D3D11_TEXTURE2D_DESC t={64,48,1,1,msaa::color,sample,D3D11_USAGE_DEFAULT,
                                    D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
            ID3D11Texture2D *target=nullptr;
            ID3D11RenderTargetView *rt=nullptr;
            ID3D11ShaderResourceView *srv=nullptr,*empty=nullptr;
            if (!check("freq_texture",d->CreateTexture2D(&t,nullptr,&target)==S_OK && target)) continue;
            bool views=check("freq_rtv",d->CreateRenderTargetView(target,nullptr,&rt)==S_OK && rt);
            views &= check("freq_srv",d->CreateShaderResourceView(target,nullptr,&srv)==S_OK && srv);
            auto draw=[&](ID3D11PixelShader *ps,UINT start=0,UINT mask=~0u,UINT count=3) {
                c->OMSetRenderTargets(1,&rt,nullptr);
                c->ClearRenderTargetView(rt,samples::black);
                c->OMSetBlendState(nullptr,nullptr,mask);
                c->PSSetShader(ps,nullptr,0);
                c->Draw(count,start);
                c->OMSetBlendState(nullptr,nullptr,~0u);
            };
            auto read=[&](UINT i,UINT expected,UINT x=11,UINT y=11,ID3D11ShaderResourceView *source=nullptr) {
                // msOffset applies (+1,-1) to the supplied texel coordinates.
                args[0]=x-1; args[1]=y+1; args[2]=i;
                c->UpdateSubresource(cb,0,nullptr,args,0,0);
                c->OMSetRenderTargets(1,&view,nullptr);
                c->ClearRenderTargetView(view,samples::black);
                c->PSSetShaderResources(5,1,source ? &source : &srv);
                c->PSSetShader(load,nullptr,0);
                c->Draw(3,0);
                c->PSSetShaderResources(5,1,&empty);
                return msaa::exact(c,dst,back,[&](int u,int v)->UINT {
                    return u>=2 && v>=2 && u+v<11 ? expected : 0;
                });
            };
            if (views) {
                if (testCentroid) centroids.edges(sample,draw,read);
                if (testPosition) positions.edges(c,sample,draw,read);
                draw(id);
                for (UINT i=0;i<sample.Count;++i) check("freq_sample",read(i,number(i)));
                if (mask) {
                    // The upper bits must never address another pixel.
                    const UINT bits=0xffff9696;
                    setMask(bits);
                    draw(mask);
                    for (UINT i=0;i<sample.Count;++i)
                        check("coverage_bits",read(i,bits&(1u<<i) ? green : 0));
                }
                if (sample.Count==4 && !sample.Quality) {
                    for (const auto &test:branching::variants) branching::multisample(d,draw,read,test);
                    shader_loops::multisample(d,draw,read);
                    switches::multisample(d,draw,read);
                    dots::multisample(d,draw,read);
                    roots::multisample(d,draw,read);
                    fractional::multisample(d,draw,read);
                    comparison::multisample(d,draw,read);
                    bitwise::multisample(d,draw,read);
                    transcendental::multisample(d,draw,read);
                    geometry_math::multisample(d,draw,read);
                    if (testFace) faces.multisample(d,c,draw,read);
                    if (primitiveSample) primitive_id::multisample(c,primitiveSample,draw,read);
                    flat_fields::multisample(d,c,draw,read);
                    if (mask) {
                        setMask(14);
                        draw(mask,0,7);
                        for (UINT i=0;i<4;++i) {
                            check("coverage_intersection",read(i,i==1 || i==2 ? green : 0));
                            check("coverage_edge",read(i,i==2 ? green : 0,13,14));
                        }
                    }
                    if (perSample) {
                        // Bit i of (0x44 >> i) is set only at indices 1 and 3.
                        draw(perSample);
                        const UINT expected[]={0,0xff4000ff,0,0xffbf00ff};
                        for (UINT i=0;i<4;++i) check("coverage_per_sample",read(i,expected[i]));
                    }
                    if (selected) {
                        ID3D11Texture2D *other=nullptr;
                        ID3D11RenderTargetView *targets[]={rt,nullptr};
                        ID3D11ShaderResourceView *otherView=nullptr;
                        if (check("coverage_targets",d->CreateTexture2D(&t,nullptr,&other)==S_OK && other &&
                            d->CreateRenderTargetView(other,nullptr,&targets[1])==S_OK && targets[1] &&
                            d->CreateShaderResourceView(other,nullptr,&otherView)==S_OK && otherView)) {
                            c->OMSetRenderTargets(2,targets,nullptr);
                            for (auto targetView:targets) c->ClearRenderTargetView(targetView,samples::black);
                            c->PSSetShader(selected,nullptr,0);
                            setMask(6);
                            c->Draw(3,0);
                            for (UINT i=0;i<4;++i) {
                                bool enabled=i==1 || i==2;
                                check("coverage_first",read(i,enabled ? 0xffff0000 : 0));
                                check("coverage_second",read(i,enabled ? 0xff0000ff : 0,11,11,otherView));
                            }
                        }
                        if (otherView) otherView->Release();
                        if (targets[1]) targets[1]->Release();
                        if (other) other->Release();
                    }
                    draw(id);
                    for (UINT i=0;i<4;++i) check("freq_edge",read(i,i%2?0:number(i),13,14));
                    draw(id,0,10);
                    for (UINT i=0;i<4;++i) check("freq_mask",read(i,i%2?number(i):0));
                    draw(mixed);
                    for (UINT i=0;i<4;++i) check("freq_center",read(i,0xff300000|(i<<12)));
                    // Coordinates in 1/16 pixels measured from the left and
                    // top edges. At (11,11) the pixel center is (24,24).
                    const UINT x[]={22,30,18,26},y[]={18,22,26,30};
                    draw(linear,3);
                    for (UINT i=0;i<4;++i)
                        check("freq_screen",read(i,0xff000000|(x[i]<<17)|(y[i]<<9)));
                    draw(linear,6);
                    for (UINT i=0;i<4;++i)
                        check("freq_clipped",read(i,0xff000000|(x[i]<<17)|(y[i]<<9)));
                    draw(color,3);
                    for (UINT i=0;i<4;++i) {
                        UINT denom=256-x[i];
                        UINT red=(255*x[i]+denom/2)/denom,green=(510*y[i]+denom/2)/denom;
                        check("freq_perspective",read(i,0xff000000|(red<<16)|(green<<8)));
                    }
                    D3D11_RASTERIZER_DESC rd={D3D11_FILL_SOLID,D3D11_CULL_NONE,FALSE,0,0,0,TRUE,FALSE,TRUE};
                    ID3D11RasterizerState *quad=nullptr;
                    if (check("freq_raster",d->CreateRasterizerState(&rd,&quad)==S_OK && quad)) {
                        c->RSSetState(quad);
                        if (testPosition) positions.primitives(c,draw,read);
                        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
                        draw(linear,9,~0u,2);
                        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                        for (UINT i=0;i<4;++i) check("freq_line",read(i,0xff000000|(x[i]<<17)));
                        if (testCentroid) {
                            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
                            draw(centroids.linear,9,~0u,2);
                            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                            check("centroid_line",read(3,centroid::color(26,0),11,10));
                        }
                        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
                        draw(id,11,~0u,1);
                        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                        for (UINT i=0;i<4;++i) check("freq_point",read(i,number(i)));
                        c->RSSetState(nullptr);
                    }
                    if (quad) quad->Release();
                    static D3D11_BLEND_DESC blend;
                    blend.AlphaToCoverageEnable=TRUE;
                    blend.RenderTarget[0].RenderTargetWriteMask=D3D11_COLOR_WRITE_ENABLE_ALL;
                    ID3D11BlendState *state=nullptr;
                    ID3D11Texture2D *z=nullptr;
                    ID3D11DepthStencilView *ds=nullptr;
                    t.Format=DXGI_FORMAT_D32_FLOAT;
                    t.BindFlags=D3D11_BIND_DEPTH_STENCIL;
                    if (check("freq_depth",d->CreateBlendState(&blend,&state)==S_OK && state &&
                        d->CreateTexture2D(&t,nullptr,&z)==S_OK && z &&
                        d->CreateDepthStencilView(z,nullptr,&ds)==S_OK && ds)) {
                        if (testPosition) positions.bias(d,c,rt,ds,read);
                        if (testDepth) depths.multisample(c,rt,ds,cb,state,id,read);
                        if (testDiscard) cutouts.multisample(c,rt,ds,cb,id,read);
                        c->OMSetRenderTargets(1,&rt,ds);
                        c->ClearRenderTargetView(rt,samples::black);
                        c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
                        c->OMSetBlendState(state,nullptr,~0u);
                        c->PSSetShader(alpha,nullptr,0);
                        D3D11_QUERY_DESC qd={D3D11_QUERY_OCCLUSION,0};
                        ID3D11Query *query=nullptr;
                        if (d->CreateQuery(&qd,&query)==S_OK && query) c->Begin(query);
                        c->Draw(3,0);
                        UINT64 count=0;
                        if (query) c->End(query);
                        check("freq_occlusion",query && queries::wait(c,query,&count,sizeof(count)) && count==92);
                        if (query) query->Release();
                        c->OMSetBlendState(nullptr,nullptr,~0u);
                        // Only sample zero failed alpha-to-coverage. Its
                        // depth is still clear, so a second draw reaches it.
                        c->PSSetShader(id,nullptr,0);
                        c->Draw(3,0);
                        const UINT expected[]={0xff000000,0x804000ff,0xff8000ff,0xffbf00ff};
                        for (UINT i=0;i<4;++i) check("freq_depth_samples",read(i,expected[i]));
                        if (testCentroid) {
                            // Depth rejects sample zero on the second draw.
                            // It still determines the centroid for sample two.
                            c->OMSetRenderTargets(1,&rt,ds);
                            c->ClearRenderTargetView(rt,samples::black);
                            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
                            c->OMSetBlendState(nullptr,nullptr,1);
                            c->PSSetShader(id,nullptr,0);
                            c->Draw(3,0);
                            c->OMSetBlendState(nullptr,nullptr,~0u);
                            c->PSSetShader(centroids.normal,nullptr,0);
                            c->Draw(3,0);
                            check("centroid_depth_first",read(0,number(0),13,14));
                            check("centroid_depth_edge",read(2,centroid::color(54,66),13,14));
                            check("centroid_depth_full",read(2,centroid::color(24,24)));
                        }
                        if (mask) {
                            // An explicit mask disables alpha-to-coverage even with zero alpha.
                            c->OMSetRenderTargets(1,&rt,nullptr);
                            c->ClearRenderTargetView(rt,samples::black);
                            c->OMSetBlendState(state,nullptr,~0u);
                            c->PSSetShader(mask,nullptr,0);
                            setMask(9);
                            c->Draw(3,0);
                            c->OMSetBlendState(nullptr,nullptr,~0u);
                            for (UINT i=0;i<4;++i) check("coverage_alpha",read(i,i==0 || i==3 ? green : 0));
                        }
                        if (depthOnly) {
                            c->OMSetRenderTargets(0,nullptr,ds);
                            c->ClearDepthStencilView(ds,D3D11_CLEAR_DEPTH,1,0);
                            c->PSSetShader(depthOnly,nullptr,0);
                            setMask(5);
                            query=nullptr;
                            if (d->CreateQuery(&qd,&query)==S_OK && query) c->Begin(query);
                            c->Draw(3,0);
                            if (query) c->End(query);
                            // 28 interior and 8 edge pixels each pass two samples.
                            count=0;
                            check("coverage_occlusion",query && queries::wait(c,query,&count,sizeof(count)) && count==72);
                            if (query) query->Release();
                            c->OMSetRenderTargets(1,&rt,ds);
                            c->ClearRenderTargetView(rt,samples::black);
                            c->PSSetShader(id,nullptr,0);
                            c->Draw(3,0);
                            for (UINT i=0;i<4;++i) check("coverage_depth",read(i,i%2 ? number(i) : 0));
                        }
                    }
                    if (state) state->Release();
                    if (ds) ds->Release();
                    if (z) z->Release();
                }
            }
            if (rt) rt->Release();
            if (srv) srv->Release();
            target->Release();
        }
        c->PSSetShader(old,nullptr,0);
        c->PSSetConstantBuffers(0,1,&pc);
        c->IASetVertexBuffers(0,1,&prev,&stride,&offset);
        c->ClearRenderTargetView(view,orange);
    }
    if (mask) mask->Release();
    if (primitiveSample) primitiveSample->Release();
    if (perSample) perSample->Release();
    if (depthOnly) depthOnly->Release();
    if (selected) selected->Release();
    if (load) load->Release();
    if (id) id->Release();
    if (color) color->Release();
    if (linear) linear->Release();
    if (mixed) mixed->Release();
    if (alpha) alpha->Release();
    if (old) old->Release();
    if (prev) prev->Release();
    if (pc) pc->Release();
    if (vb) vb->Release();
    if (cb) cb->Release();
    check("freq_healthy",d->GetDeviceRemovedReason()==S_OK);
}
}
