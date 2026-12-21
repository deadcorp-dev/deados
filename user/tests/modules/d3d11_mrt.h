// Eight independent slices of one texture. RGBA8 keeps the same byte
// order on both D3D10 profiles and D3D11.
namespace mrt {
static_assert(D3D10_SIMULTANEOUS_RENDER_TARGET_COUNT==8 && D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT==8);
static_assert(D3D10_PS_OUTPUT_REGISTER_COUNT==8 && D3D11_PS_OUTPUT_REGISTER_COUNT==8);

static UINT color(UINT i) {
    return (16+i) | ((32+2*i)<<8) | ((64+3*i)<<16) | ((128+i)<<24);
}

template<class Context,class View>
static bool bindings(Context *c,View *const (&expected)[8]) {
    View *got[8]={};
    c->OMGetRenderTargets(8,got,nullptr);
    bool ok=true;
    for (UINT i=0;i<8;++i) {
        ok &= got[i]==expected[i];
        if (got[i]) got[i]->Release();
    }
    return ok;
}

template<class Map>
static bool pixels(const Map &map,UINT expected) {
    if (!map.pData || map.RowPitch<32) return false;
    for (UINT y=0;y<4;++y) {
        auto row=(const UINT *)((const BYTE *)map.pData+y*map.RowPitch);
        for (UINT x=0;x<8;++x) if (row[x]!=expected) return false;
    }
    return true;
}

static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    bool ok=check("ten_mrt_vs",d->CreateVertexShader(mrtVertex40_code,sizeof(mrtVertex40_code),&vs)==S_OK && vs);
    ok &= check("ten_mrt_ps",d->CreatePixelShader(mrtPixel40_code,sizeof(mrtPixel40_code),&ps)==S_OK && ps);
    D3D10_TEXTURE2D_DESC t={8,4,1,8,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D10_USAGE_DEFAULT,D3D10_BIND_RENDER_TARGET};
    ID3D10Texture2D *image=nullptr,*read=nullptr;
    ID3D10RenderTargetView *views[8]={};
    bool ready=d->CreateTexture2D(&t,nullptr,&image)==S_OK && image;
    t.Usage=D3D10_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D10_CPU_ACCESS_READ;
    ready &= d->CreateTexture2D(&t,nullptr,&read)==S_OK && read;
    for (UINT i=0;ready && i<8;++i) {
        D3D10_RENDER_TARGET_VIEW_DESC v={t.Format,D3D10_RTV_DIMENSION_TEXTURE2DARRAY};
        v.Texture2DArray={0,i,1};
        ready=d->CreateRenderTargetView(image,&v,views+i)==S_OK && views[i];
    }
    if (check("ten_mrt_resources",ready) && ok) {
        D3D10_VIEWPORT vp={0,0,8,4,0,1};
        d->RSSetViewports(1,&vp);
        d->VSSetShader(vs);
        d->PSSetShader(ps);
        d->IASetPrimitiveTopology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        d->OMSetRenderTargets(8,views,nullptr);
        check("ten_mrt_bind",bindings(d,views));
        d->Draw(4,0);
        d->ClearState();
        d->CopyResource(read,image);
        for (UINT i=0;ok && i<8;++i) {
            D3D10_MAPPED_TEXTURE2D map={};
            ok=read->Map(i,D3D10_MAP_READ,0,&map)==S_OK;
            if (ok) {
                ok=pixels(map,color(i));
                read->Unmap(i);
            }
        }
        check("ten_mrt_pixels",ok);
    }
    for (auto v:views) if (v) v->Release();
    if (read) read->Release();
    if (image) image->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
}

static void run(ID3D11Device *d,ID3D11DeviceContext *c) {
    ID3D11VertexShader *vs=nullptr;
    ID3D11PixelShader *ps=nullptr,*last=nullptr;
    bool ok=check("mrt_vs",d->CreateVertexShader(mrtVertex40_code,sizeof(mrtVertex40_code),nullptr,&vs)==S_OK && vs);
    ok &= check("mrt_ps",d->CreatePixelShader(mrtPixel40_code,sizeof(mrtPixel40_code),nullptr,&ps)==S_OK && ps);
    ok &= check("mrt_last",d->CreatePixelShader(mrtLast40_code,sizeof(mrtLast40_code),nullptr,&last)==S_OK && last);
    D3D11_TEXTURE2D_DESC t={8,4,1,8,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                            D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture2D *image=nullptr,*read=nullptr;
    ID3D11RenderTargetView *views[8]={},*empty[8]={};
    ID3D11ShaderResourceView *src=nullptr;
    bool ready=d->CreateTexture2D(&t,nullptr,&image)==S_OK && image;
    t.Usage=D3D11_USAGE_STAGING;
    t.BindFlags=0;
    t.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ready &= d->CreateTexture2D(&t,nullptr,&read)==S_OK && read;
    for (UINT i=0;ready && i<8;++i) {
        D3D11_RENDER_TARGET_VIEW_DESC v={t.Format,D3D11_RTV_DIMENSION_TEXTURE2DARRAY};
        v.Texture2DArray={0,i,1};
        ready=d->CreateRenderTargetView(image,&v,views+i)==S_OK && views[i];
    }
    D3D11_SHADER_RESOURCE_VIEW_DESC s={t.Format,D3D11_SRV_DIMENSION_TEXTURE2DARRAY};
    s.Texture2DArray={0,1,7,1};
    if (ready) ready=d->CreateShaderResourceView(image,&s,&src)==S_OK && src;
    if (check("mrt_resources",ready) && ok) {
        auto contents=[&](auto expected) {
            c->CopyResource(read,image);
            for (UINT i=0;i<8;++i) {
                D3D11_MAPPED_SUBRESOURCE map={};
                if (c->Map(read,i,D3D11_MAP_READ,0,&map)!=S_OK) return false;
                bool match=pixels(map,expected(i));
                c->Unmap(read,i);
                if (!match) return false;
            }
            return true;
        };
        auto input=[&](ID3D11ShaderResourceView *expected) {
            ID3D11ShaderResourceView *got=nullptr;
            c->PSGetShaderResources(0,1,&got);
            bool match=got==expected;
            if (got) got->Release();
            return match;
        };
        D3D11_VIEWPORT vp={0,0,8,4,0,1};
        c->RSSetViewports(1,&vp);
        c->VSSetShader(vs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->PSSetShaderResources(0,1,&src);
        check("mrt_input",input(src));
        c->OMSetRenderTargets(8,views,nullptr);
        check("mrt_bind",bindings(c,views));
        check("mrt_evict",input(nullptr));
        c->PSSetShaderResources(0,1,&src);
        check("mrt_block",input(nullptr));
        c->Draw(4,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        check("mrt_pixels",contents(color));

        ID3D11RenderTargetView *sparse[8]={};
        sparse[7]=views[2];
        c->OMSetRenderTargets(8,sparse,nullptr);
        c->PSSetShaderResources(0,1,&src);
        check("mrt_sparse",bindings(c,sparse) && input(src));
        c->PSSetShader(last,nullptr,0);
        c->Draw(4,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        check("mrt_sparse_pixels",contents([](UINT i) { return i==2 ? 0x04030201u : color(i); }));

        // Swap all eight views. Masks and blend factors follow the slot.
        static D3D11_BLEND_DESC desc;
        desc.IndependentBlendEnable=TRUE;
        const BYTE masks[]={15,1,2,4,8,5,0,15};
        ID3D11RenderTargetView *reverse[8];
        const float clear[]={4.f/255,8.f/255,12.f/255,16.f/255};
        for (UINT i=0;i<8;++i) {
            reverse[i]=views[7-i];
            auto &b=desc.RenderTarget[i];
            b.BlendEnable=i&1;
            b.SrcBlend=b.DestBlend=b.SrcBlendAlpha=b.DestBlendAlpha=D3D11_BLEND_ONE;
            b.BlendOp=b.BlendOpAlpha=D3D11_BLEND_OP_ADD;
            b.RenderTargetWriteMask=masks[i];
        }
        ID3D11BlendState *blend=nullptr;
        if (check("mrt_blend",d->CreateBlendState(&desc,&blend)==S_OK && blend)) {
            c->PSSetShader(ps,nullptr,0);
            c->OMSetBlendState(blend,nullptr,~0u);
            blend->Release();
            c->OMSetRenderTargets(8,views,nullptr);
            for (auto v:views) c->ClearRenderTargetView(v,clear);
            c->OMSetRenderTargets(8,reverse,nullptr);
            check("mrt_swap",bindings(c,reverse));
            c->Draw(4,0);
            c->OMSetRenderTargets(1,views,nullptr);
            ID3D11RenderTargetView *one[8]={views[0]};
            check("mrt_shorten",bindings(c,one));
            c->OMSetRenderTargets(0,nullptr,nullptr);
            check("mrt_blended_pixels",contents([&](UINT slice) {
                UINT i=7-slice,mask=0;
                for (UINT j=0;j<4;++j) if (masks[i]&(1<<j)) mask|=255u<<(8*j);
                UINT dst=0x100c0804,srcColor=color(i);
                if (i&1) srcColor+=dst;
                return (dst&~mask) | (srcColor&mask);
            }));
            c->OMSetBlendState(nullptr,nullptr,~0u);
        }

        // Exercise the last slot with four samples and no target zero.
        D3D11_TEXTURE2D_DESC md={8,4,1,1,t.Format,{4,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
        ID3D11Texture2D *multi=nullptr;
        ID3D11RenderTargetView *rt=nullptr;
        if (check("mrt_ms",d->CreateTexture2D(&md,nullptr,&multi)==S_OK && multi &&
                  d->CreateRenderTargetView(multi,nullptr,&rt)==S_OK && rt)) {
            sparse[7]=rt;
            c->OMSetRenderTargets(8,sparse,nullptr);
            rt->Release();
            check("mrt_retained",bindings(c,sparse));
            c->PSSetShader(last,nullptr,0);
            c->Draw(4,0);
            c->ClearState();
            check("mrt_clear",bindings(c,empty));
            c->ResolveSubresource(image,0,multi,0,t.Format);
            c->CopyResource(read,image);
            D3D11_MAPPED_SUBRESOURCE map={};
            bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
            check("mrt_resolve",mapped && pixels(map,0x04030201));
            if (mapped) c->Unmap(read,0);
        }
        if (multi) multi->Release();
        c->ClearState();
    }
    if (src) src->Release();
    for (auto v:views) if (v) v->Release();
    if (read) read->Release();
    if (image) image->Release();
    if (last) last->Release();
    if (ps) ps->Release();
    if (vs) vs->Release();
}
}
