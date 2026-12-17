// Included by the SDK probe. Both systems receive identical vertices and DXBC.
namespace cube {
constexpr UINT W = 320, H = 240;
static const float identity[] = {1,1,1,1, 0,0,0,0};
static const float black[] = {0,0,0,1};
static const float navy[] = {12.f/255,18.f/255,34.f/255,1};

struct Vertex {
    float x,y,z,w,u,v,s,t;
};
static Vertex stream[36];
static UINT tile[64][64];

struct Scene {
    HWND window;
    IDXGISwapChain *chain;
    ID3D11Texture2D *color, *material, *stage, *depth, *pattern, *levels;
    ID3D11RenderTargetView *targets[2];
    ID3D11DepthStencilView *dsv;
    ID3D11ShaderResourceView *srv;
    ID3D11DepthStencilState *stencil;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *ps, *implicit;
    ID3D11InputLayout *layout;
    ID3D11Buffer *vb, *vc, *pc;
    ID3D11SamplerState *sampler;

    bool create(ID3D11Device *d, IDXGIFactory1 *f) {
        window = CreateWindowExW(0, L"STATIC", L"DeadOS Direct3D", WS_POPUP | WS_VISIBLE,
                                 344, 244, W, H, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
        DXGI_SWAP_CHAIN_DESC sd = {};
        sd.BufferDesc.Width = W;
        sd.BufferDesc.Height = H;
        sd.BufferDesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        sd.SampleDesc.Count = 1;
        sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        sd.BufferCount = 1;
        sd.OutputWindow = window;
        sd.Windowed = TRUE;
        if (!window || f->CreateSwapChain(d, &sd, &chain) != S_OK ||
            chain->GetBuffer(0, IID_PPV_ARGS(&color)) != S_OK) return false;
        D3D11_TEXTURE2D_DESC t = {W,H,1,1,sd.BufferDesc.Format,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_RENDER_TARGET};
        if (d->CreateTexture2D(&t, nullptr, &material) != S_OK ||
            d->CreateRenderTargetView(color, nullptr, &targets[0]) != S_OK ||
            d->CreateRenderTargetView(material, nullptr, &targets[1]) != S_OK) return false;
        t.Usage = D3D11_USAGE_STAGING;
        t.BindFlags = 0;
        t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (d->CreateTexture2D(&t, nullptr, &stage) != S_OK) return false;
        t.Usage = D3D11_USAGE_DEFAULT;
        t.CPUAccessFlags = 0;
        t.BindFlags = D3D11_BIND_DEPTH_STENCIL;
        t.Format = DXGI_FORMAT_D24_UNORM_S8_UINT;
        if (!check("d24s8", d->CreateTexture2D(&t, nullptr, &depth) == S_OK &&
                   d->CreateDepthStencilView(depth, nullptr, &dsv) == S_OK)) return false;
        D3D11_DEPTH_STENCIL_DESC ds = {};
        ds.DepthEnable = TRUE;
        ds.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ALL;
        ds.DepthFunc = D3D11_COMPARISON_LESS;
        ds.StencilEnable = TRUE;
        ds.StencilReadMask = 255;
        ds.StencilWriteMask = 15;
        ds.FrontFace = {D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_INCR_SAT,
                        D3D11_STENCIL_OP_KEEP, D3D11_COMPARISON_EQUAL};
        ds.BackFace = ds.FrontFace;
        if (!check("stencil_state", d->CreateDepthStencilState(&ds, &stencil) == S_OK)) return false;
        t.Width = t.Height = 64;
        t.MipLevels = 0;
        t.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
        t.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        t.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS;
        if (!check("mip_chain", d->CreateTexture2D(&t, nullptr, &pattern) == S_OK &&
                   d->CreateShaderResourceView(pattern, nullptr, &srv) == S_OK)) return false;
        pattern->GetDesc(&t);
        D3D11_SHADER_RESOURCE_VIEW_DESC view;
        srv->GetDesc(&view);
        if (!check("mip_count", t.MipLevels == 7 && view.Texture2D.MipLevels == 7)) return false;
        t.Usage = D3D11_USAGE_STAGING;
        t.BindFlags = t.MiscFlags = 0;
        t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (d->CreateTexture2D(&t, nullptr, &levels) != S_OK) return false;
        D3D11_SAMPLER_DESC filter = {};
        filter.AddressU = filter.AddressV = filter.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
        filter.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
        filter.MaxAnisotropy = 1;
        filter.ComparisonFunc = D3D11_COMPARISON_NEVER;
        filter.MaxLOD = D3D11_FLOAT32_MAX;
        D3D11_INPUT_ELEMENT_DESC attributes[] = {
            {"POSITION",0,DXGI_FORMAT_R32G32B32A32_FLOAT,0,0,D3D11_INPUT_PER_VERTEX_DATA,0},
            {"COLOR",0,DXGI_FORMAT_R32G32B32A32_FLOAT,0,16,D3D11_INPUT_PER_VERTEX_DATA,0},
        };
        vb = make_buffer(d, stream, sizeof(stream), D3D11_BIND_VERTEX_BUFFER);
        vc = make_buffer(d, identity, sizeof(identity), D3D11_BIND_CONSTANT_BUFFER);
        pc = make_buffer(d, identity, sizeof(identity), D3D11_BIND_CONSTANT_BUFFER);
        return vb && vc && pc && d->CreateSamplerState(&filter, &sampler) == S_OK &&
            d->CreateVertexShader(vertex_code, sizeof(vertex_code), nullptr, &vs) == S_OK &&
            d->CreateInputLayout(attributes, 2, vertex_code, sizeof(vertex_code), &layout) == S_OK &&
            d->CreatePixelShader(textured_code, sizeof(textured_code), nullptr, &implicit) == S_OK &&
            check("layered_shader", d->CreatePixelShader(layered_code, sizeof(layered_code), nullptr, &ps) == S_OK);
    }

    void bind(ID3D11DeviceContext *c) {
        UINT stride = sizeof(Vertex), offset = 0;
        c->IASetInputLayout(layout);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->IASetVertexBuffers(0, 1, &vb, &stride, &offset);
        c->VSSetShader(vs, nullptr, 0);
        c->VSSetConstantBuffers(0, 1, &vc);
        c->PSSetShader(ps, nullptr, 0);
        c->PSSetConstantBuffers(0, 1, &pc);
        c->PSSetShaderResources(0, 1, &srv);
        c->PSSetSamplers(0, 1, &sampler);
        c->OMSetRenderTargets(2, targets, dsv);
        ID3D11RenderTargetView *got[2] = {};
        c->OMGetRenderTargets(2, got, nullptr);
        check("both_targets", got[0] == targets[0] && got[1] == targets[1]);
        for (auto v : got) if (v) v->Release();
    }

    void verify_mips(ID3D11DeviceContext *c) {
        // Halfway values on both sides of an even byte, including alpha.
        for (UINT y=0; y<64; ++y) for (UINT x=0; x<64; ++x)
            tile[y][x] = ((x^y)&1) ? 0x80030201 : 0x7f020100;
        c->UpdateSubresource(pattern, 0, nullptr, tile, sizeof(tile[0]), 0);
        c->GenerateMips(srv);
        c->CopyResource(levels, pattern);
        D3D11_MAPPED_SUBRESOURCE first;
        bool ties = c->Map(levels, 1, D3D11_MAP_READ, 0, &first) == S_OK;
        if (ties) {
            for (UINT y=0; y<32; ++y) {
                auto row = (UINT *)((BYTE *)first.pData+y*first.RowPitch);
                for (UINT x=0; x<32; ++x) ties &= row[x] == 0x80020200;
            }
            c->Unmap(levels, 1);
        }
        check("mip_rounding", ties);
        // Each two-by-two block contains two zeros and two 192s.
        for (UINT y=0; y<64; ++y) for (UINT x=0; x<64; ++x)
            tile[y][x] = ((x^y)&1) ? 0xffc0c0c0 : 0xff000000;
        c->UpdateSubresource(pattern, 0, nullptr, tile, sizeof(tile[0]), 0);
        c->GenerateMips(srv);
        c->CopyResource(levels, pattern);
        bool match = true;
        for (UINT i=0; i<7; ++i) {
            D3D11_MAPPED_SUBRESOURCE m;
            if (c->Map(levels, i, D3D11_MAP_READ, 0, &m) != S_OK) { match=false; break; }
            for (UINT y=0; y<(64u>>i); ++y) {
                auto row = (UINT *)((BYTE *)m.pData+y*m.RowPitch);
                for (UINT x=0; x<(64u>>i); ++x) match &= row[x] == (i ? 0xff606060 : tile[y][x]);
            }
            c->Unmap(levels, i);
        }
        check("mip_pixels", match);
        UINT last = 0xff404040;
        c->UpdateSubresource(pattern, 6, nullptr, &last, 4, 0);
    }

    bool solid(ID3D11DeviceContext *c, ID3D11Texture2D *texture, UINT expected) {
        c->CopyResource(stage, texture);
        D3D11_MAPPED_SUBRESOURCE m;
        if (c->Map(stage, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
        bool ok = true;
        for (UINT y=0; y<H; ++y) {
            auto row = (UINT *)((BYTE *)m.pData+y*m.RowPitch);
            for (UINT x=0; x<W; ++x) ok &= row[x] == (x<32 && y<32 ? expected : 0xff000000);
        }
        c->Unmap(stage, 0);
        return ok;
    }

    void verify_stencil(ID3D11DeviceContext *c) {
        D3D11_VIEWPORT vp = {0,0,32,32,0,1};
        c->RSSetViewports(1,&vp);
        static const float tint[] = {1,.5f,0,1, 5.5f,0,0,0};
        c->UpdateSubresource(pc,0,nullptr,tint,0,0);
        static const Vertex square[] = {
            {-1,1,.5f,1}, {1,1,.5f,1}, {-1,-1,.5f,1},
            {-1,-1,.5f,1}, {1,1,.5f,1}, {1,-1,.5f,1},
        };
        for (UINT i=0;i<6;++i) stream[i]=square[i];
        c->UpdateSubresource(vb,0,nullptr,stream,0,0);
        for (auto target : targets) c->ClearRenderTargetView(target,black);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH|D3D11_CLEAR_STENCIL,0,0xa0);
        c->OMSetDepthStencilState(stencil,0xb1);
        c->Draw(6,0); // Fail stencil, replace only the low nibble with 1.
        check("stencil_reject",solid(c,material,0xff000000));
        c->OMSetDepthStencilState(stencil,0xa1);
        c->Draw(6,0); // Pass stencil, fail depth, increment to 0xa2.
        check("stencil_depth_reject",solid(c,color,0xff000000));
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
        c->OMSetDepthStencilState(stencil,0xa2);
        c->Draw(6,0);
        check("mip_blend",solid(c,color,0xff502800));
        check("material_output",solid(c,material,0xffff8000));
        c->ClearRenderTargetView(targets[1],black);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_STENCIL,0,0xa2);
        c->Draw(6,0);
        check("stencil_clear_preserves_depth",solid(c,material,0xff000000));

        // A 64x64 texture projected onto 32x32 pixels selects mip 1.
        // Overwrite only level 0 so base-only sampling cannot pass.
        for (auto &row:tile) for (auto &p:row) p=0xff00ffff;
        c->UpdateSubresource(pattern,0,nullptr,tile,sizeof(tile[0]),0);
        for (UINT i=0;i<6;++i) {
            stream[i].u=stream[i].x>0 ? 1.f : 0.f;
            stream[i].v=stream[i].y>0 ? 0.f : 1.f;
        }
        c->UpdateSubresource(vb,0,nullptr,stream,0,0);
        c->UpdateSubresource(pc,0,nullptr,identity,0,0);
        c->OMSetRenderTargets(1,targets,nullptr);
        c->OMSetDepthStencilState(nullptr,0);
        c->PSSetShader(implicit,nullptr,0);
        c->Draw(6,0);
        check("implicit_mip",solid(c,color,0xff606060));
        c->PSSetShader(ps,nullptr,0);
        c->OMSetRenderTargets(2,targets,dsv);
        c->OMSetDepthStencilState(stencil,0xa2);
    }

    void rotate(ID3D11DeviceContext *c);
    void release() {
        IUnknown *owned[] = {vb,vc,pc,layout,ps,implicit,vs,sampler,stencil,srv,dsv,targets[0],targets[1],
                             pattern,levels,depth,stage,material,color,chain};
        for (auto p : owned) if (p) p->Release();
        if (window) DestroyWindow(window);
    }
};

inline UINT fingerprint(ID3D11DeviceContext *c, ID3D11Texture2D *stage, ID3D11Texture2D *material) {
    c->CopyResource(stage,material);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(stage,0,D3D11_MAP_READ,0,&m)!=S_OK) return 0;
    UINT hash=2166136261u, active=0;
    for (UINT y=7;y<H;y+=13) {
        auto row=(UINT *)((BYTE *)m.pData+y*m.RowPitch);
        for (UINT x=11;x<W;x+=17) {
            hash=(hash^row[x])*16777619u;
            active+=row[x]!=0xff000000;
        }
    }
    c->Unmap(stage,0);
    return active>50 && active<240 ? hash : 0;
}

void Scene::rotate(ID3D11DeviceContext *c) {
    D3D11_VIEWPORT vp = {0,0,float(W),float(H),0,1};
    c->RSSetViewports(1,&vp);
    for (UINT y=0;y<64;++y) for (UINT x=0;x<64;++x) {
        UINT u=x%16, v=y%16;
        UINT luma = (u==0 || v==0 || u==15 || v==15) ? 42 :
                    (u==1 || v==1) ? 255 : (u==14 || v==14) ? 132 :
                    228-2*v+((x/16+y/16)%2)*20;
        tile[y][x]=0xff000000 | luma*0x010101;
    }
    c->UpdateSubresource(pattern,0,nullptr,tile,sizeof(tile[0]),0);
    c->GenerateMips(srv);
    static const UINT corners[6][4]={{0,1,2,3},{5,4,7,6},{4,0,6,2},{1,5,3,7},{4,5,0,1},{2,3,6,7}};
    static const UINT order[]={0,1,2,2,1,3};
    static const float colors[6][8]={
        {.05f,.82f,.92f,1}, {1,.28f,.22f,1}, {.97f,.28f,.52f,1},
        {.29f,.42f,1,1}, {.21f,.95f,.6f,1}, {1,.72f,.1f,1},
    };
    float sine=.79335334f, cosine=.60876143f;
    UINT hash=0, changes=0, previous=0;
    bool ok=true;
    for (UINT frame=0;frame<48;++frame) {
        for (UINT face=0;face<6;++face) for (UINT j=0;j<6;++j) {
            UINT uv=order[j], k=corners[face][uv];
            float x=(k&1)?1.f:-1.f, y=(k&2)?1.f:-1.f, z=(k&4)?1.f:-1.f;
            float rx=x*cosine+z*sine, rz=z*cosine-x*sine;
            float ry=.8660254f*y+.5f*rz, w=5.f+.8660254f*rz-.5f*y;
            stream[face*6+j]={1.8f*rx,-2.4f*ry,w-2,w,float(uv&1),float(uv>>1),0,0};
        }
        c->UpdateSubresource(vb,0,nullptr,stream,0,0);
        c->ClearRenderTargetView(targets[0],navy);
        c->ClearRenderTargetView(targets[1],black);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH|D3D11_CLEAR_STENCIL,1,0xa2);
        for (UINT face=0;face<6;++face) {
            c->UpdateSubresource(pc,0,nullptr,colors[face],0,0);
            c->Draw(6,face*6);
        }
        UINT value=fingerprint(c,stage,material);
        if (!value) ok=false;
        if (previous && value!=previous) ++changes;
        previous=value;
        hash=hash*16777619u ^ value;
        if (!present_frame(chain)) {ok=false;break;}
        if (!frame) {check("cube_first",ok); Sleep(650);}
        char pose[]="pose_00";
        pose[5]+=char(frame/10);
        pose[6]+=char(frame%10);
        check(pose,ok);
        Sleep(80);
        float next=sine*.991444861f+cosine*.130526192f;
        cosine=cosine*.991444861f-sine*.130526192f;
        sine=next;
    }
    char label[]="cube_grid_00000000";
    for (UINT i=0;i<8;++i) label[10+i]="0123456789abcdef"[(hash>>(4*i))&15];
    check(label,ok && changes>=44);
    if (check("cube_present",ok)) Sleep(1500);
}
static void run(ID3D11Device *d,ID3D11DeviceContext *c,IDXGIFactory1 *f) {
    static Scene scene;
    if (check("cube_objects",scene.create(d,f))) {
        scene.verify_mips(c);
        scene.bind(c);
        scene.verify_stencil(c);
        scene.rotate(c);
        c->ClearState();
    }
    scene.release();
}
} // namespace cube
