// Padded block rows. The last three mips of the 16x8 chain occupy
// one block each, including the 4x2, 2x1 and 1x1 levels.
namespace bc {
static const DXGI_FORMAT formats[]={DXGI_FORMAT_BC1_UNORM,DXGI_FORMAT_BC2_UNORM,
                                    DXGI_FORMAT_BC3_UNORM,DXGI_FORMAT_BC4_UNORM,
                                    DXGI_FORMAT_BC5_UNORM,DXGI_FORMAT_BC4_SNORM,DXGI_FORMAT_BC5_SNORM};
static bool isSigned(DXGI_FORMAT f) {
    return f==DXGI_FORMAT_BC4_SNORM || f==DXGI_FORMAT_BC5_SNORM;
}
static bool hasImplicitAlpha(DXGI_FORMAT f) {
    return f==DXGI_FORMAT_BC4_UNORM || f==DXGI_FORMAT_BC5_UNORM || isSigned(f);
}
static UINT pitch(DXGI_FORMAT f) {
    return f==DXGI_FORMAT_BC1_UNORM || f==DXGI_FORMAT_BC4_UNORM || f==DXGI_FORMAT_BC4_SNORM ? 8 : 16;
}
static UINT alpha(DXGI_FORMAT f) {
    return f==DXGI_FORMAT_BC2_UNORM || f==DXGI_FORMAT_BC3_UNORM ? 153 : 255;
}
static UINT channel(DXGI_FORMAT f,UINT color,UINT lane) {
    if (lane==3) return alpha(f);
    if (isSigned(f)) {
        // Positive SNORM endpoints for the shared UNORM8 draw and compute outputs.
        UINT value=lane==0 ? 12+24*color : lane==1 && f==DXGI_FORMAT_BC5_SNORM ? 108-18*color : 0;
        return (value*255+63)/127;
    }
    if (hasImplicitAlpha(f)) {
        if (lane==0) return 32+64*color;
        return f==DXGI_FORMAT_BC5_UNORM && lane==1 ? 222-46*color : 0;
    }
    return color==3 || lane==color ? 255 : 0;
}
static UINT pixel(DXGI_FORMAT f,UINT color,bool bgra,bool tint=false) {
    UINT r=channel(f,color,0),b=channel(f,color,2);
    if (tint) r/=2;
    return (bgra?b:r) | (channel(f,color,1)<<8) | ((bgra?r:b)<<16) | (alpha(f)<<24);
}
static void fill(UINT *p,DXGI_FORMAT f,UINT color) {
    if (hasImplicitAlpha(f)) {
        p[0]=isSigned(f) ? 12+24*color : 32+64*color;
        p[1]=0;
        if (pitch(f)==16) {
            p[2]=isSigned(f) ? 108-18*color : 222-46*color;
            p[3]=0;
        }
        return;
    }
    if (f!=DXGI_FORMAT_BC1_UNORM) {
        p[0]=f==DXGI_FORMAT_BC2_UNORM?0x99999999:153;
        p[1]=f==DXGI_FORMAT_BC2_UNORM?0x99999999:0;
        p+=2;
    }
    const UINT rgb[]={0xf800,0x07e0,0x001f,0xffff};
    p[0]=rgb[color];
    p[1]=0;
}

static bool storage(ID3D11Device *d, ID3D11DeviceContext *c, DXGI_FORMAT f,
                    ID3D11ShaderResourceView **out) {
    const UINT step=pitch(f);
    UINT flags=0;
    const UINT required=D3D11_FORMAT_SUPPORT_TEXTURE2D|D3D11_FORMAT_SUPPORT_MIP|
        D3D11_FORMAT_SUPPORT_SHADER_LOAD|D3D11_FORMAT_SUPPORT_SHADER_SAMPLE|D3D11_FORMAT_SUPPORT_CPU_LOCKABLE;
    check("bc_support",d->CheckFormatSupport(f,&flags)==S_OK && (flags&required)==required &&
          !(flags&(D3D11_FORMAT_SUPPORT_RENDER_TARGET|D3D11_FORMAT_SUPPORT_MIP_AUTOGEN)));
    ID3D11Texture2D *src=nullptr,*dst=nullptr,*read=nullptr;
    D3D11_TEXTURE2D_DESC t={16,8,5,2,f,{1,0},D3D11_USAGE_IMMUTABLE,D3D11_BIND_SHADER_RESOURCE};
    static UINT data[10][40];
    D3D11_SUBRESOURCE_DATA init[10];
    for (UINT i=0;i<10;i++) {
        for (UINT j=0;j<40;j++) data[i][j]=0x12340000+(i<<8)+j;
        for (UINT y=0;y<2;y++) for (UINT x=0;x<4;x++) {
            UINT k=i<=5 ? (i+x+2*y)%4 : (i-6)%4;
            fill(data[i]+20*y+x*step/4,f,k);
        }
        init[i]={data[i],80,160};
    }
    bool ok=check("bc_init",d->CreateTexture2D(&t,init,&src)==S_OK && src);
    t.Usage=D3D11_USAGE_DEFAULT;
    ok &= check("bc_default",d->CreateTexture2D(&t,nullptr,&dst)==S_OK && dst);
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("bc_stage",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read);
    if (ok) {
        c->CopyResource(dst,src);
        D3D11_BOX part={4,0,0,12,8,1};
        c->UpdateSubresource(dst,0,&part,data[5],80,0);
        D3D11_BOX block={8,4,0,12,8,1};
        c->CopySubresourceRegion(dst,5,4,0,0,dst,0,&block);
        // Verify all original bytes after a row-pitched update and a copy
        // between different subresources of one texture.
        c->CopyResource(read,dst);
        for (UINT i=0;i<10;i++) {
            D3D11_MAPPED_SUBRESOURCE m={};
            if (c->Map(read,i,D3D11_MAP_READ,0,&m)!=S_OK) {ok=false;break;}
            UINT w=i%5==0?4:i%5==1?2:1, h=i%5==0?2:1;
            bool valid=m.pData && m.RowPitch>=w*step && m.DepthPitch>=m.RowPitch*h;
            for (UINT y=0;valid && y<h;++y) for (UINT x=0;x<w;++x) {
                auto p=(const UINT*)((const BYTE*)m.pData+y*m.RowPitch+x*step);
                auto want=data[i]+20*y+x*step/4;
                if (!i && (x==1 || x==2)) want=data[5]+20*y+(x-1)*step/4;
                if (i==5 && !y && x==1) want=data[5]+20+step/4;
                for (UINT j=0;j<step/4;++j) valid &= p[j]==want[j];
            }
            c->Unmap(read,i);
            ok &= check("bc_bytes",valid);
        }
        D3D11_SHADER_RESOURCE_VIEW_DESC v={f,D3D11_SRV_DIMENSION_TEXTURE2DARRAY};
        v.Texture2DArray={1,3,1,1};
        ok &= check("bc_array",d->CreateShaderResourceView(dst,&v,out)==S_OK && *out);
    }
    if(src) src->Release();
    if(read) read->Release();
    if(dst) dst->Release();
    t={7,8,1,1,f,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture2D *bad=nullptr;
    check("bc_width",d->CreateTexture2D(&t,nullptr,&bad)==E_INVALIDARG && !bad);
    if(bad) {bad->Release();bad=nullptr;}
    t.Width=8;
    t.BindFlags=D3D11_BIND_RENDER_TARGET;
    check("bc_target",d->CreateTexture2D(&t,nullptr,&bad)==E_INVALIDARG && !bad);
    if(bad) bad->Release();
    return ok;
}

static bool verify(ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst,DXGI_FORMAT f,UINT pass) {
    c->Dispatch(4,2,1);
    c->CopyResource(read,dst);
    D3D11_MAPPED_SUBRESOURCE m={};
    if (c->Map(read,0,D3D11_MAP_READ,0,&m)!=S_OK) return false;
    auto values=(const Record*)m.pData;
    bool ok=true;
    for (UINT i=0;i<512;i++) {
        UINT x=i%32,y=i/32,slice=x/8,mip=y/4;
        for (UINT j=0;j<4;j++) {
            UINT color=((x?x-1:0)/4+2*(y/4)+pass)%4;
            // An out-of-bounds load zeros stored channels. Missing alpha still defaults to one.
            UINT outside=hasImplicitAlpha(f) && j==3 ? 255 : 0;
            UINT want=(!x || x>8 || y>=8) ? outside : channel(f,color,j==3?3:2-j);
            ok &= values[1+i].v[j]==want;
            const UINT dims[]={mip<3?8u>>mip:0,mip<3?4u>>mip:0,mip<3?1u:0,3};
            ok &= values[1+i+512].v[j]==dims[j];
            bool valid=!slice && mip<3 && x<(8u>>mip) && y%4<(4u>>mip);
            ok &= values[1+i+1024].v[j]==(valid ? channel(f,mip,j) : outside);
            ok &= values[1+i+1536].v[j]==channel(f,0,j);
            ok &= values[1+i+2048].v[j]==channel(f,1,j);
        }
    }
    c->Unmap(read,0);
    return ok;
}

// The caller binds the textured quad and point sampler. Use a view
// beginning at mip one. Exercise both partial writes and copy from a
// staging allocation that has no shader-readable pixels of its own.
static void draw(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11DepthStencilView *depth,
                 ID3D11Texture2D *read,ID3D11Texture2D *back) {
    for(auto f:formats) {
        ID3D11Texture2D *texture=nullptr,*upload=nullptr;
        ID3D11ShaderResourceView *srv=nullptr;
        D3D11_TEXTURE2D_DESC t={16,16,2,1,f,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
        D3D11_SHADER_RESOURCE_VIEW_DESC v={f,D3D11_SRV_DIMENSION_TEXTURE2D};
        v.Texture2D={1,1};
        bool valid=d->CreateTexture2D(&t,nullptr,&texture)==S_OK && texture &&
            d->CreateShaderResourceView(texture,&v,&srv)==S_OK && srv;
        t.Usage=D3D11_USAGE_STAGING;
        t.BindFlags=0;
        t.CPUAccessFlags=D3D11_CPU_ACCESS_WRITE;
        valid &= d->CreateTexture2D(&t,nullptr,&upload)==S_OK && upload;
        D3D11_MAPPED_SUBRESOURCE m={};
        if(check("bc_draw_ready",valid && c->Map(upload,1,D3D11_MAP_WRITE,0,&m)==S_OK)){
            for(UINT y=0;y<2;y++) for(UINT x=0;x<2;x++)
                fill((UINT*)((BYTE*)m.pData+y*m.RowPitch+x*pitch(f)),f,2*y+x);
            c->Unmap(upload,1);
            c->CopyResource(texture,upload);
            UINT red[4];
            fill(red,f,0);
            D3D11_BOX patch={4,4,0,8,8,1};
            c->UpdateSubresource(texture,1,&patch,red,pitch(f),0);
            D3D11_BOX green={4,0,0,8,4,1};
            c->CopySubresourceRegion(texture,1,0,4,0,upload,1,&green);
            c->PSSetShaderResources(0,1,&srv);
            c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
            c->Draw(6,0);
            c->CopyResource(read,back);
            if(check("bc_draw_read",c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK)) {
                bool exact=true;
                for(UINT y=0;y<48;y++) for(UINT x=0;x<64;x++) {
                    UINT color=(x/32==y/32)?0:1;
                    auto row=(const UINT*)((const BYTE*)m.pData+y*m.RowPitch);
                    exact &= row[x]==pixel(f,color,true);
                }
                check("bc_draw_pixels",exact);
                c->Unmap(read,0);
            }
            ID3D11ShaderResourceView *none=nullptr;
            c->PSSetShaderResources(0,1,&none);
        }
        if(srv) srv->Release();
        if(texture) texture->Release();
        if(upload) upload->Release();
    }
}

// Check each view of one allocation in both shader slots, then sample a
// separate signed copy while reading the unsigned view of the same bytes.
static void signedViews(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11VertexShader *vs,
                        ID3D11Texture2D *src,ID3D11Texture2D *dst,ID3D11Texture2D *read,
                        ID3D11ShaderResourceView *plain,bool dual) {
    const TargetChecks check{dual?"bcs_5_":"bcs_4_"};
    auto format=dual?DXGI_FORMAT_BC5_SNORM:DXGI_FORMAT_BC4_SNORM;
    D3D11_SHADER_RESOURCE_VIEW_DESC v={format,D3D11_SRV_DIMENSION_TEXTURE2D};
    v.Texture2D.MipLevels=1;
    ID3D11ShaderResourceView *snorm=nullptr;
    ID3D11ShaderResourceView *copyView=nullptr;
    ID3D11Texture2D *typed=nullptr;
    D3D11_TEXTURE2D_DESC t={4,4,1,1,format,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
    bool ok=check("view",d->CreateShaderResourceView(src,&v,&snorm)==S_OK && snorm);
    ok &= check("typed",d->CreateTexture2D(&t,nullptr,&typed)==S_OK && typed &&
                d->CreateShaderResourceView(typed,nullptr,&copyView)==S_OK && copyView);
    if (ok) {
        v.Format=dual?DXGI_FORMAT_BC5_UNORM:DXGI_FORMAT_BC4_UNORM;
        check("mismatch",d->CreateShaderResourceView(typed,&v,nullptr)==E_INVALIDARG);
        const BYTE blocks[][16]={
            {127,128,0x88,0xc6,0xfa,0x77,0x39,0x05, 129,63,0x77,0x39,0x05,0x88,0xc6,0xfa},
            {129,63,0x88,0xc6,0xfa,0x77,0x39,0x05, 127,128,0x77,0x39,0x05,0x88,0xc6,0xfa}
        };
        // Rounded (value + 1) * 65535 / 2 for the two unsigned palettes,
        // then the same bytes interpreted as (127,-128) and (-127,63).
        const int codes[][8]={
            {49087,49216,49113,49138,49164,49190,32768,65535},
            {49344,40863,48132,46921,45709,44498,43286,42075},
            {65535,0,56173,46811,37449,28086,18724,9362},
            {0,49022,9804,19609,29413,39218,0,65535}
        };
        auto draw=[&](ID3D11PixelShader *shader) {
            c->PSSetShader(shader,nullptr,0);
            for (UINT pass=0;pass<2;++pass) {
                c->UpdateSubresource(pass?typed:src,0,nullptr,blocks[pass],pitch(format),0);
                if (pass) c->CopyResource(src,typed);
                else c->CopyResource(typed,src);
                for (UINT mode=0;mode<3;++mode) {
                    auto loaded=mode==0?snorm:plain;
                    auto sampled=mode==2?copyView:loaded;
                    c->PSSetShaderResources(0,1,&loaded);
                    c->PSSetShaderResources(11,1,&sampled);
                    c->Draw(4,0);
                    c->CopyResource(read,dst);
                    D3D11_MAPPED_SUBRESOURCE m={};
                    if (!check("map",c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK)) return;
                    bool exact=m.pData && m.RowPitch>=32;
                    for (UINT i=0;exact && i<16;++i) {
                        auto p=(const UINT16*)((const BYTE*)m.pData+(i/4)*m.RowPitch)+4*(i%4);
                        for (UINT j=0;j<4;++j) {
                            bool filtered=j>=2;
                            bool green=j%2!=0;
                            bool signedLane=mode==0 || (mode==2 && filtered);
                            UINT palette=2*UINT(signedLane)+(pass^UINT(green));
                            auto code=[&](UINT k) {
                                UINT s=k<8?k:15-k;
                                return green && !dual ? 32768 : codes[palette][green?7-s:s];
                            };
                            int want=code(i);
                            if (filtered && i%4!=3) want=(want+code(i+1)+1)/2;
                            int tolerance=filtered?2:1;
                            exact &= p[j]>=want-tolerance && p[j]<=want+tolerance;
                        }
                    }
                    c->Unmap(read,0);
                    check(mode==0?"signed":mode==1?"unsigned":"copied",exact);
                }
            }
        };
        sampleHalfTexel(d,c,vs,check,draw,bcSigned40_code,sizeof(bcSigned40_code));
    }
    if (copyView) copyView->Release();
    if (typed) typed->Release();
    if (snorm) snorm->Release();
}

// Red uses selectors 0..7 followed by 7..0. Green uses the opposite order
// and the other interpolation mode. Check each lane at UNORM16 precision.
static void precision(ID3D11Device *d,ID3D11DeviceContext *c,DXGI_FORMAT format) {
    const bool dual=format==DXGI_FORMAT_BC5_UNORM;
    const TargetChecks check{dual?"bc5_":"bc4_"};
    ID3D11Texture2D *src=nullptr,*dst=nullptr,*read=nullptr;
    ID3D11ShaderResourceView *srv=nullptr;
    ID3D11RenderTargetView *rt=nullptr;
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *load=nullptr;
    auto storageFormat=dual?DXGI_FORMAT_BC5_TYPELESS:DXGI_FORMAT_BC4_TYPELESS;
    D3D11_TEXTURE2D_DESC t={4,4,1,1,storageFormat,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_SHADER_RESOURCE};
    UINT quality=1;
    check("no_msaa",d->CheckMultisampleQualityLevels(format,4,&quality)==S_OK && !quality);
    bool ok=check("typeless",d->CreateTexture2D(&t,nullptr,&src)==S_OK && src);
    if (ok) {
        auto wrong=dual?DXGI_FORMAT_BC3_UNORM:DXGI_FORMAT_BC1_UNORM;
        D3D11_SHADER_RESOURCE_VIEW_DESC v={wrong,D3D11_SRV_DIMENSION_TEXTURE2D};
        v.Texture2D.MipLevels=1;
        check("mismatch",d->CreateShaderResourceView(src,&v,nullptr)==E_INVALIDARG);
        v.Format=format;
        ok=check("view",d->CreateShaderResourceView(src,&v,&srv)==S_OK && srv);
    }
    t.Format=DXGI_FORMAT_R16G16B16A16_UNORM;
    t.BindFlags=D3D11_BIND_RENDER_TARGET;
    ok &= check("output",d->CreateTexture2D(&t,nullptr,&dst)==S_OK && dst &&
                d->CreateRenderTargetView(dst,nullptr,&rt)==S_OK && rt);
    t.BindFlags=0;
    t.Usage=D3D11_USAGE_STAGING;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ok &= check("resources",d->CreateTexture2D(&t,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(r8Vertex40_code,sizeof(r8Vertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreatePixelShader(rgbRead40_code,sizeof(rgbRead40_code),nullptr,&load)==S_OK && load);
    if (ok) {
        D3D11_VIEWPORT vp={0,0,4,4,0,1};
        c->RSSetViewports(1,&vp);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->VSSetShader(vs,nullptr,0);
        c->PSSetShaderResources(0,1,&srv);
        c->OMSetRenderTargets(1,&rt,nullptr);
        const BYTE blocks[][16]={
            {255,0,0x88,0xc6,0xfa,0x77,0x39,0x05, 10,254,0x77,0x39,0x05,0x88,0xc6,0xfa},
            {10,254,0x88,0xc6,0xfa,0x77,0x39,0x05, 255,0,0x77,0x39,0x05,0x88,0xc6,0xfa}
        };
        const int codes[][8]={{65535,0,56173,46811,37449,28086,18724,9362},
                              {2570,65278,15112,27653,40195,52736,0,65535}};
        for (UINT pass=0;pass<2;++pass) {
            c->UpdateSubresource(src,0,nullptr,blocks[pass],pitch(format),0);
            auto code=[&](UINT i,UINT lane) {
                UINT selector=i<8?i:15-i;
                return lane==0 ? codes[pass][selector] : codes[1-pass][7-selector];
            };
            auto draw=[&](ID3D11PixelShader *ps) {
                c->PSSetShader(ps,nullptr,0);
                c->Draw(4,0);
                c->CopyResource(read,dst);
                D3D11_MAPPED_SUBRESOURCE m={};
                if (!check("map",c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK)) return;
                bool exact=m.pData && m.RowPitch>=32;
                for (UINT i=0;exact && i<16;++i) {
                    auto p=(const UINT16*)((const BYTE*)m.pData+(i/4)*m.RowPitch)+4*(i%4);
                    exact=(dual || !p[1]) && !p[2] && p[3]==65535;
                    for (UINT lane=0;lane<(dual?2u:1u);++lane) {
                        int want=code(i,lane);
                        if (ps!=load && i%4!=3) want=(want+code(i+1,lane)+1)/2;
                        // Allow one code for interpolation and another for filtering.
                        int tolerance=ps==load?1:2;
                        exact &= p[lane]>=want-tolerance && p[lane]<=want+tolerance;
                    }
                }
                c->Unmap(read,0);
                check(ps==load?"load":"linear",exact);
            };
            draw(load);
            sampleHalfTexel(d,c,vs,check,draw);
        }
        signedViews(d,c,vs,src,dst,read,srv,dual);
        c->ClearState();
    }
    if (load) load->Release();
    if (vs) vs->Release();
    if (rt) rt->Release();
    if (srv) srv->Release();
    if (read) read->Release();
    if (dst) dst->Release();
    if (src) src->Release();
}

static void compute(ID3D11Device *d, ID3D11DeviceContext *c,ID3D11Buffer *read,ID3D11Buffer *dst,
                    ID3D11ComputeShader *sm40,ID3D11ComputeShader *sm41) {
    for (auto f:formats) {
        ID3D11Texture2D *image=nullptr;
        ID3D11ShaderResourceView *array=nullptr,*input=nullptr,*none=nullptr;
        D3D11_TEXTURE2D_DESC t={8,8,1,1,f,{1,0},D3D11_USAGE_DYNAMIC,D3D11_BIND_SHADER_RESOURCE,
                                D3D11_CPU_ACCESS_WRITE};
        bool valid=storage(d,c,f,&array);
        valid &= check("bc_dynamic",d->CreateTexture2D(&t,nullptr,&image)==S_OK && image &&
                  d->CreateShaderResourceView(image,nullptr,&input)==S_OK && input);
        if(valid) {
            c->CSSetShaderResources(127,1,&array);
            for (UINT pass=0;pass<2;pass++) {
                D3D11_MAPPED_SUBRESOURCE m={};
                if(!check("bc_discard",c->Map(image,0,D3D11_MAP_WRITE_DISCARD,0,&m)==S_OK)) break;
                for (UINT y=0;y<2;y++) for (UINT x=0;x<2;x++)
                    fill((UINT*)((BYTE*)m.pData+y*m.RowPitch+x*pitch(f)),f,(x+2*y+pass)%4);
                c->Unmap(image,0);
                c->CSSetShaderResources(0,1,&input);
                c->CSSetShader(pass?sm41:sm40,nullptr,0);
                check(pass?"bc_cs41":"bc_cs40",verify(c,read,dst,f,pass));
                c->CSSetShaderResources(0,1,&none);
            }
            c->CSSetShaderResources(127,1,&none);
        }
        if(array) array->Release();
        if(input) input->Release();
        if(image) image->Release();
    }
}
}
