// Exercise the combined entry point on a separate feature-level 10_0 device.
namespace creation {
static void dispatch(ID3D11Device *d, ID3D11DeviceContext *c) {
    ID3D11ComputeShader *cs = nullptr;
    if (!check("create_cs40", d->CreateComputeShader(compute40_code,sizeof(compute40_code),nullptr,&cs) == S_OK && cs)) return;
    UINT input[16], params[] = {7,21,0,0};
    for (UINT i = 0; i < 16; ++i) input[i] = 19*i+3;
    auto cb = make_buffer(d,params,sizeof(params),D3D11_BIND_CONSTANT_BUFFER);
    D3D11_BUFFER_DESC b = {sizeof(input),D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE,0,
                          D3D11_RESOURCE_MISC_BUFFER_STRUCTURED,4};
    D3D11_SUBRESOURCE_DATA init = {input};
    ID3D11Buffer *src = nullptr, *dst = nullptr, *read = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr;
    bool ok = cb && d->CreateBuffer(&b,&init,&src) == S_OK && src
        && d->CreateShaderResourceView(src,nullptr,&srv) == S_OK && srv;
    b.BindFlags = D3D11_BIND_UNORDERED_ACCESS;
    ok &= d->CreateBuffer(&b,nullptr,&dst) == S_OK && dst
        && d->CreateUnorderedAccessView(dst,nullptr,&uav) == S_OK && uav;
    b = {sizeof(input),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ok &= d->CreateBuffer(&b,nullptr,&read) == S_OK && read;
    if (check("create_cs_resources", ok)) {
        c->CSSetShader(cs,nullptr,0);
        c->CSSetConstantBuffers(0,1,&cb);
        c->CSSetShaderResources(0,1,&srv);
        c->CSSetUnorderedAccessViews(0,1,&uav,nullptr);
        c->Dispatch(2,1,1);
        c->ClearState();
        c->CopyResource(read,dst);
        D3D11_MAPPED_SUBRESOURCE m = {};
        bool match = c->Map(read,0,D3D11_MAP_READ,0,&m) == S_OK;
        if (match) {
            for (UINT i = 0; i < 16; ++i) match &= ((UINT *)m.pData)[i] == ((input[i]*7+21)^i);
            c->Unmap(read,0);
        }
        check("create_dispatch", match);
    }
    if (srv) srv->Release();
    if (uav) uav->Release();
    if (read) read->Release();
    if (src) src->Release();
    if (dst) dst->Release();
    if (cb) cb->Release();
    cs->Release();
}

static void grid(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain) {
    ID3D11Texture2D *back = nullptr, *read = nullptr;
    ID3D11RenderTargetView *view = nullptr;
    ID3D11VertexShader *vs = nullptr;
    ID3D11PixelShader *ps = nullptr;
    check("create_vs40", d->CreateVertexShader(tiles40_code,sizeof(tiles40_code),nullptr,&vs) == S_OK && vs);
    check("create_ps40", d->CreatePixelShader(pixel40_code,sizeof(pixel40_code),nullptr,&ps) == S_OK && ps);
    D3D11_TEXTURE2D_DESC t = {64,48,1,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    const WORD indices[] = {0,1,2,2,1,3};
    const float tint[] = {.5f,1,1,1};
    auto cb = make_buffer(d,tint,sizeof(tint),D3D11_BIND_CONSTANT_BUFFER);
    auto ib = make_buffer(d,indices,sizeof(indices),D3D11_BIND_INDEX_BUFFER);
    if (check("create_back", vs && ps && cb && ib && chain->GetBuffer(0,IID_PPV_ARGS(&back)) == S_OK && back
        && d->CreateRenderTargetView(back,nullptr,&view) == S_OK && view
        && d->CreateTexture2D(&t,nullptr,&read) == S_OK && read)) {
        D3D11_VIEWPORT vp = {0,8,64,32,0,1};
        c->RSSetViewports(1,&vp);
        c->OMSetRenderTargets(1,&view,nullptr);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->IASetIndexBuffer(ib,DXGI_FORMAT_R16_UINT,0);
        c->VSSetShader(vs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        c->PSSetConstantBuffers(0,1,&cb);
        const float black[] = {0,0,0,1};
        c->ClearRenderTargetView(view,black);
        c->DrawIndexedInstanced(6,32,0,0,0);
        check("create_grid", ids::pixels(c,read,back,32,false));
        if (check("create_present", present_frame(chain))) Sleep(1500);
        c->ClearState();
    }
    if (cb) cb->Release();
    if (ib) ib->Release();
    if (view) view->Release();
    if (back) back->Release();
    if (read) read->Release();
    if (vs) vs->Release();
    if (ps) ps->Release();
}

static IDXGIAdapter1 *software_adapter(IDXGIFactory1 *factory) {
    IDXGIAdapter1 *a = nullptr;
    for (UINT i = 0; factory->EnumAdapters1(i,&a) == S_OK; ++i) {
        DXGI_ADAPTER_DESC1 desc;
        if (a->GetDesc1(&desc) == S_OK && (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)) return a;
        a->Release();
    }
    return nullptr;
}

static void negotiation(DXGI_SWAP_CHAIN_DESC sd, UINT flags) {
    const auto warp = D3D_DRIVER_TYPE_WARP;
    const auto selected = D3D_DRIVER_TYPE_UNKNOWN;
    const UINT sdk = D3D11_SDK_VERSION;
    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_0,D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,D3D_FEATURE_LEVEL_9_3,D3D_FEATURE_LEVEL_9_2,D3D_FEATURE_LEVEL_9_1};
    D3D_FEATURE_LEVEL best = {}, got = {};
    HRESULT hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,levels,6,sdk,nullptr,&best,nullptr);
    check("default_explicit", hr == S_FALSE && (best == levels[0] || best == levels[1]));
    hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,nullptr,0,sdk,nullptr,&got,nullptr);
    check("default_query", hr == S_FALSE && got == best);
    ID3D11Device *d = nullptr;
    hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,nullptr,0,sdk,&d,&got,nullptr);
    if (check("default_device", hr == S_OK && d && got == best && d->GetFeatureLevel() == best)) {
        IDXGIDevice *dx = nullptr;
        IDXGIAdapter *adapter = nullptr;
        IDXGIAdapter1 *a = nullptr;
        DXGI_ADAPTER_DESC1 desc;
        check("default_render_adapter", d->QueryInterface(IID_PPV_ARGS(&dx)) == S_OK && dx
            && dx->GetAdapter(&adapter) == S_OK && adapter
            && adapter->QueryInterface(IID_PPV_ARGS(&a)) == S_OK && a
            && a->GetDesc1(&desc) == S_OK && (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE));
        if (a) a->Release();
        if (adapter) adapter->Release();
        if (dx) dx->Release();
    }
    if (d) check("default_release", d->Release() == 0);
    d = nullptr;
    got = levels[1];
    hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,levels,0,sdk,&d,&got,nullptr);
    check("default_empty", hr == DXGI_ERROR_UNSUPPORTED && !d && !got);
    got = levels[1];
    hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,nullptr,1,sdk,&d,&got,nullptr);
    check("default_bad_count", hr == E_INVALIDARG && !d && !got);
    const D3D_FEATURE_LEVEL bad[] = {levels[1],(D3D_FEATURE_LEVEL)0xdead};
    hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,bad,2,sdk,&d,&got,nullptr);
    check("default_bad_level", hr == E_INVALIDARG && !d && !got);
    if (d) d->Release();
    d = nullptr;
    hr = D3D11CreateDevice(nullptr,selected,nullptr,flags,levels+1,1,sdk,&d,&got,nullptr);
    check("adapter_required", hr == E_INVALIDARG && !d && !got);
    if (d) d->Release();
    d = nullptr;

    IDXGIFactory1 *factory = nullptr;
    if (!check("adapter_factory", CreateDXGIFactory1(IID_PPV_ARGS(&factory)) == S_OK && factory)) return;
    IDXGIAdapter1 *a = software_adapter(factory);
    if (!check("adapter_software", a != nullptr)) {
        factory->Release();
        return;
    }
    hr = D3D11CreateDevice(a,warp,nullptr,flags,levels+1,1,sdk,&d,&got,nullptr);
    check("adapter_bad_driver", hr == E_INVALIDARG && !d && !got);
    hr = D3D11CreateDevice(a,selected,nullptr,flags,levels+2,1,sdk,nullptr,&got,nullptr);
    check("adapter_query", hr == S_FALSE && got == levels[2]);
    IDXGISwapChain *chain = nullptr;
    DXGI_SWAP_CHAIN_DESC invalid = sd;
    invalid.BufferCount = 0;
    hr = D3D11CreateDeviceAndSwapChain(a,selected,nullptr,flags,levels+1,1,sdk,
                                       &invalid,&chain,&d,&got,nullptr);
    check("adapter_rollback", hr == DXGI_ERROR_INVALID_CALL && !chain && !d);
    hr = D3D11CreateDeviceAndSwapChain(a,selected,nullptr,flags,nullptr,0,sdk,
                                       &sd,&chain,&d,&got,nullptr);
    if (check("adapter_create", hr == S_OK && d && chain && got == best && d->GetFeatureLevel() == best)) {
        IDXGIFactory1 *parent = nullptr;
        check("adapter_chain_factory", chain->GetParent(IID_PPV_ARGS(&parent)) == S_OK && parent == factory);
        if (parent) parent->Release();
        IDXGIDevice *dx = nullptr;
        if (check("adapter_dxgi", chain->GetDevice(IID_PPV_ARGS(&dx)) == S_OK && dx)) {
            chain->Release();
            chain = nullptr;
            d->Release();
            ID3D11Device *back = nullptr;
            check("adapter_device", dx->QueryInterface(IID_PPV_ARGS(&back)) == S_OK && back == d);
            d = nullptr;
            IUnknown *u = nullptr, *v = nullptr;
            check("adapter_identity", back && back->QueryInterface(IID_PPV_ARGS(&u)) == S_OK && u
                && dx->QueryInterface(IID_PPV_ARGS(&v)) == S_OK && v == u);
            if (v) v->Release();
            if (u) u->Release();
            if (back) back->Release();
            IDXGIAdapter *same = nullptr, *owner = nullptr;
            check("adapter_retained", dx->GetAdapter(&same) == S_OK && same == a);
            a->Release();
            a = nullptr;
            check("adapter_parent", dx->GetParent(IID_PPV_ARGS(&owner)) == S_OK && owner == same);
            check("adapter_release", dx->Release() == 0);
            if (owner) owner->Release();
            if (same) same->Release();
        }
    }
    if (chain) chain->Release();
    if (d) d->Release();
    if (a) a->Release();
    factory->Release();
}

static void run(DXGI_SWAP_CHAIN_DESC sd, UINT flags) {
    negotiation(sd,flags);
    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_10_0,D3D_FEATURE_LEVEL_10_1};
    D3D_FEATURE_LEVEL got = {};
    auto warp = D3D_DRIVER_TYPE_WARP;
    ID3D11Device *d = nullptr;
    ID3D11DeviceContext *c = nullptr;
    IDXGISwapChain *chain = nullptr;
    HRESULT hr = D3D11CreateDevice(nullptr,warp,nullptr,flags,levels,2,D3D11_SDK_VERSION,nullptr,&got,nullptr);
    check("create_query", hr == S_FALSE && got == levels[0]);
    hr = D3D11CreateDeviceAndSwapChain(nullptr,warp,nullptr,flags,levels+1,1,D3D11_SDK_VERSION,
                                       nullptr,nullptr,nullptr,&got,&c);
    if (check("create_context", hr == S_OK && c && got == levels[1])) {
        c->GetDevice(&d);
        check("create_context_device", d && d->GetFeatureLevel() == levels[1]);
    }
    if (c) c->Release();
    if (d) d->Release();
    d = nullptr;
    c = nullptr;
    hr = D3D11CreateDeviceAndSwapChain(nullptr,warp,nullptr,flags,levels,2,D3D11_SDK_VERSION,
                                       &sd,&chain,&d,&got,&c);
    if (check("create_combined", hr == S_OK && d && chain && c)) {
        check("create_order", got == levels[0] && d->GetFeatureLevel() == levels[0]);
        indirect_buffers(d);
        check("create_flags", d->GetCreationFlags() == flags);
        ID3D11Device *other = nullptr;
        check("create_owner", chain->GetDevice(IID_PPV_ARGS(&other)) == S_OK && other == d);
        if (other) other->Release();
        IDXGIFactory *parent = nullptr;
        check("create_parent", chain->GetParent(IID_PPV_ARGS(&parent)) == S_OK && parent);
        if (parent) parent->Release();
        check("create_vs41", d->CreateVertexShader(tiles_code,sizeof(tiles_code),nullptr,nullptr) == E_INVALIDARG);
        check("create_cs41", d->CreateComputeShader(compute_code,sizeof(compute_code),nullptr,nullptr) == E_INVALIDARG);
        dispatch(d,c);
        grid(d,c,chain);
        check("create_healthy", d->GetDeviceRemovedReason() == S_OK);
    }
    if (chain) check("create_release_chain", chain->Release() == 0);
    if (c) c->Release();
    if (d) check("create_release_device", d->Release() == 0);
    chain = nullptr;
    d = nullptr;
    c = nullptr;
    sd.BufferCount = 0;
    hr = D3D11CreateDeviceAndSwapChain(nullptr,warp,nullptr,flags,levels,1,D3D11_SDK_VERSION,
                                       &sd,&chain,&d,&got,&c);
    check("create_bad_count", hr == DXGI_ERROR_INVALID_CALL);
    check("create_rollback", !chain && !d && !c);
    if (chain) chain->Release();
    if (c) c->Release();
    if (d) d->Release();
}
}
