// Only the main thread issues immediate-context commands. Workers share
// the device, access resource metadata and release their own references.
namespace threading {
static_assert(sizeof(D3D11_FEATURE_DATA_THREADING) == 8);

static void capabilities(ID3D11Device *d) {
    D3D11_FEATURE_DATA_THREADING t = {2,2};
    HRESULT hr = d->CheckFeatureSupport(D3D11_FEATURE_THREADING,&t,sizeof(BOOL));
    check("thread_short", hr == E_INVALIDARG && t.DriverConcurrentCreates == 2 && t.DriverCommandLists == 2);
    hr = d->CheckFeatureSupport(D3D11_FEATURE_THREADING,&t,sizeof(t));
    check("thread_caps", hr == S_OK && t.DriverConcurrentCreates == TRUE && t.DriverCommandLists == FALSE);
}

struct Job {
    HANDLE start;
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    ID3D11ShaderResourceView *view;
    ID3D11Buffer *bound;
    ID3D11SamplerState *sampler;
    bool ok;
};

static D3D11_SAMPLER_DESC sampler_desc(UINT i) {
    D3D11_SAMPLER_DESC s = {};
    s.Filter = D3D11_FILTER_MIN_MAG_MIP_POINT;
    s.AddressU = s.AddressV = s.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    s.ComparisonFunc = D3D11_COMPARISON_NEVER;
    s.MaxAnisotropy = 1;
    s.MaxLOD = float(i);
    return s;
}

static DWORD WINAPI worker(void *arg) {
    Job &j = *(Job *)arg;
    bool ok = WaitForSingleObject(j.start,10000) == WAIT_OBJECT_0;
    if (j.bound) j.bound->Release();
    auto shared = sampler_desc(0);
    ok = ok && j.device->CreateSamplerState(&shared,&j.sampler) == S_OK && j.sampler;
    for (UINT i = 0; ok && i < 64; ++i) {
        ID3D11DeviceContext *other = nullptr;
        j.device->GetImmediateContext(&other);
        ok = other && other == j.context;
        if (other) other->Release();

        auto desc = sampler_desc(1+i%8);
        ID3D11SamplerState *s = nullptr, *again = nullptr;
        ok = ok && j.device->CreateSamplerState(&desc,&s) == S_OK && s
            && j.device->CreateSamplerState(&desc,&again) == S_OK && again == s;
        if (again) again->Release();
        if (s) s->Release();

        ID3D11Resource *r = nullptr;
        j.view->GetResource(&r);
        ID3D11Device *owner = nullptr;
        if (r) r->GetDevice(&owner);
        ok = ok && owner == j.device;
        if (owner) owner->Release();
        if (r) r->Release();

        UINT words[] = {i,2,3,4};
        auto b = make_buffer(j.device,words,sizeof(words),D3D11_BIND_CONSTANT_BUFFER);
        ok = ok && b;
        if (b) b->Release();
    }
    j.ok = ok;
    return 0;
}

static void share(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_TEXTURE2D_DESC t = {4,4,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},
                              D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture2D *texture = nullptr;
    ID3D11ShaderResourceView *view = nullptr;
    bool ready = d->CreateTexture2D(&t,nullptr,&texture) == S_OK && texture
        && d->CreateShaderResourceView(texture,nullptr,&view) == S_OK && view;
    if (texture) texture->Release();
    if (!check("thread_view",ready)) return;
    HANDLE start = CreateEventW(nullptr,TRUE,FALSE,nullptr);
    if (!check("thread_event",start != nullptr)) {
        view->Release();
        return;
    }
    const UINT n = 4;
    Job jobs[n];
    HANDLE threads[n];
    auto desc = sampler_desc(0);
    ID3D11SamplerState *bound = nullptr;
    bool ok = d->CreateSamplerState(&desc,&bound) == S_OK && bound;
    c->PSSetSamplers(0,1,&bound);
    if (bound) bound->Release();
    for (UINT i = 0; i < n; ++i) {
        UINT words[] = {i,1,2,3};
        auto b = make_buffer(d,words,sizeof(words),D3D11_BIND_CONSTANT_BUFFER);
        // The compute path accepts a distinct constant slot for each worker.
        c->CSSetConstantBuffers(i,1,&b);
        jobs[i] = {start,d,c,view,b,nullptr,false};
        threads[i] = CreateThread(nullptr,0,worker,&jobs[i],0,nullptr);
        if (!threads[i] && b) b->Release();
        ok = ok && b && threads[i];
    }
    check("thread_bindings",d->GetDeviceRemovedReason() == S_OK);
    SetEvent(start);
    for (UINT i = 0; i < n; ++i) {
        ID3D11Buffer *empty = nullptr;
        c->CSSetConstantBuffers(i,1,&empty);
    }
    for (UINT i = 0; i < n; ++i) {
        if (!threads[i]) continue;
        if (WaitForSingleObject(threads[i],30000) != WAIT_OBJECT_0) {
            check("thread_timeout",false);
            ExitProcess(errors);
        }
        CloseHandle(threads[i]);
        ok = ok && jobs[i].ok;
    }
    CloseHandle(start);
    check("thread_workers",ok);
    ID3D11SamplerState *held = nullptr;
    c->PSGetSamplers(0,1,&held);
    bool same = held && held == bound;
    for (auto &job : jobs) {
        same = same && job.sampler == held;
        if (job.sampler) job.sampler->Release();
    }
    check("thread_bound_identity",same);
    if (held) held->Release();
    view->Release();
    c->ClearState();
    check("thread_healthy",d->GetDeviceRemovedReason() == S_OK);
}

static void run(DXGI_SWAP_CHAIN_DESC sd, IDXGIFactory1 *factory) {
    ID3D11Device *d = nullptr;
    ID3D11DeviceContext *c = nullptr;
    HRESULT hr = D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,
                                    D3D11_SDK_VERSION,&d,nullptr,&c);
    if (check("thread_default",hr == S_OK && d && c)) {
        check("thread_flags",d->GetCreationFlags() == 0);
        capabilities(d);
        share(d,c);
    }
    if (c) c->Release();
    if (d) check("thread_release",d->Release() == 0);
    d = nullptr;
    auto a = creation::software_adapter(factory);
    if (!check("thread_adapter",a != nullptr)) return;
    IDXGISwapChain *chain = nullptr;
    const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    const auto level = D3D_FEATURE_LEVEL_10_1;
    hr = D3D11CreateDeviceAndSwapChain(a,D3D_DRIVER_TYPE_UNKNOWN,nullptr,flags,&level,1,
        D3D11_SDK_VERSION,&sd,&chain,&d,nullptr,nullptr);
    a->Release();
    check("thread_bgra", hr == S_OK && chain && d && d->GetCreationFlags() == flags);
    if (chain) chain->Release();
    if (d) check("thread_bgra_release",d->Release() == 0);
}
}
