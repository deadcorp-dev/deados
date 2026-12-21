#include "d3d11_stream.h"

// Additional stages for the shared SDK probe. Use staging copies for both.
static void geometry_test(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *back,
                          ID3D11Texture2D *dst, ID3D11RenderTargetView *view, const float *clear) {
    ID3D11GeometryShader *gs = nullptr, *bound = nullptr;
    check("gs_stage", d->CreateGeometryShader(vertex_code, sizeof(vertex_code), nullptr, &gs) == E_INVALIDARG && !gs);
    check("gs_validate", d->CreateGeometryShader(geometry_code, sizeof(geometry_code), nullptr, nullptr) == S_FALSE);
    if (!check("gs_create", d->CreateGeometryShader(geometry_code, sizeof(geometry_code), nullptr, &gs) == S_OK && gs)) return;
    static const float params[] = {.5f,.5f,1,1, -.5f,.5f,0,0};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    c->GSSetShader(gs, nullptr, 0);
    c->GSSetConstantBuffers(0, 1, &cb);
    gs->Release();
    if (cb) cb->Release();
    c->GSGetShader(&bound, nullptr, nullptr);
    ID3D11Buffer *held = nullptr;
    c->GSGetConstantBuffers(0, 1, &held);
    check("gs_bind", bound == gs && held && held == cb);
    if (held) held->Release();
    if (bound) bound->Release();
    c->ClearRenderTargetView(view, clear);
    c->DrawIndexed(3, 1, -1);
    check("gs_twins", pixels_match(c, dst, back, true, 0, false, true));
    stream::run(d,c,back,dst,view,clear);
    c->GSSetShader(nullptr, nullptr, 0);
    cb = nullptr;
    c->GSSetConstantBuffers(0, 1, &cb);
    c->GSGetShader(&bound, nullptr, nullptr);
    check("gs_unbind", !bound);
}

static_assert(sizeof(D3D11_UNORDERED_ACCESS_VIEW_DESC) == 20 &&
              offsetof(D3D11_UNORDERED_ACCESS_VIEW_DESC, Buffer) == 8);
static_assert(sizeof(D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS) == 4);

static void compute_test(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS caps = {};
    check("compute_size", d->CheckFeatureSupport(D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, &caps, 3) == E_INVALIDARG);
    check("compute_query", d->CheckFeatureSupport(D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, &caps, sizeof(caps)) == S_OK);
    report("compute_advertised", caps.ComputeShaders_Plus_RawAndStructuredBuffers_Via_Shader_4_x != FALSE);
    ID3D11ComputeShader *cs = nullptr;
    check("cs_stage", d->CreateComputeShader(pixel_code, sizeof(pixel_code), nullptr, &cs) == E_INVALIDARG && !cs);
    check("cs_validate", d->CreateComputeShader(compute_code, sizeof(compute_code), nullptr, nullptr) == S_FALSE);
    if (!check("cs_create", d->CreateComputeShader(compute_code, sizeof(compute_code), nullptr, &cs) == S_OK && cs)) return;

    static UINT data[528], expected[528];
    for (UINT i = 0; i < 528; ++i) {
        data[i] = 0xf0000007u * (i+1);
        expected[i] = 0xbadbeef;
    }
    ID3D11Buffer *src = nullptr, *dst = nullptr, *read = nullptr;
    D3D11_BUFFER_DESC b = {sizeof(data), D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0,
                           D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 4};
    D3D11_SUBRESOURCE_DATA init = {data};
    check("structured_src", d->CreateBuffer(&b, &init, &src) == S_OK && src);
    b.BindFlags = D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_SHADER_RESOURCE;
    init.pSysMem = expected;
    check("structured_dst", d->CreateBuffer(&b, &init, &dst) == S_OK && dst);
    b = {sizeof(data), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    check("cs_staging", d->CreateBuffer(&b, nullptr, &read) == S_OK && read);
    UINT params[] = {17, 91, 0, 0};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    ID3D11ShaderResourceView *srv = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr;
    if (src && dst && cb && read) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_UNKNOWN, D3D11_SRV_DIMENSION_BUFFER};
        s.Buffer.FirstElement = 3;
        s.Buffer.NumElements = 520;
        check("structured_srv", d->CreateShaderResourceView(src, &s, &srv) == S_OK && srv);
        D3D11_UNORDERED_ACCESS_VIEW_DESC u = {DXGI_FORMAT_UNKNOWN, D3D11_UAV_DIMENSION_BUFFER};
        u.Buffer.FirstElement = 5;
        u.Buffer.NumElements = 524;
        check("uav_range", d->CreateUnorderedAccessView(dst, &u, &uav) == E_INVALIDARG && !uav);
        u.Buffer.NumElements = 520;
        check("uav_validate", d->CreateUnorderedAccessView(dst, &u, nullptr) == S_FALSE);
        check("structured_uav", d->CreateUnorderedAccessView(dst, &u, &uav) == S_OK && uav);
    }
    if (srv && uav) {
        D3D11_UNORDERED_ACCESS_VIEW_DESC u;
        uav->GetDesc(&u);
        check("uav_desc", !u.Format && u.ViewDimension == D3D11_UAV_DIMENSION_BUFFER &&
              u.Buffer.FirstElement == 5 && u.Buffer.NumElements == 520 && !u.Buffer.Flags);
        ID3D11ShaderResourceView *alias = nullptr;
        if (check("cs_default_srv", d->CreateShaderResourceView(dst, nullptr, &alias) == S_OK && alias)) {
            D3D11_SHADER_RESOURCE_VIEW_DESC s;
            alias->GetDesc(&s);
            check("cs_default_range", !s.Format && s.ViewDimension == D3D11_SRV_DIMENSION_BUFFER &&
                  !s.Buffer.FirstElement && s.Buffer.NumElements == 528);
            ID3D11ShaderResourceView *conflict = nullptr;
            c->CSSetShaderResources(0, 1, &alias);
            c->CSGetShaderResources(0, 1, &conflict);
            check("cs_read_first", conflict == alias);
            if (conflict) conflict->Release();
            c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
            c->CSGetShaderResources(0, 1, &conflict);
            check("cs_output_evicts_input", !conflict);
            if (conflict) conflict->Release();
            c->CSSetShaderResources(0, 1, &alias);
            c->CSGetShaderResources(0, 1, &conflict);
            check("cs_input_conflict", !conflict);
            if (conflict) conflict->Release();
            alias->Release();
        }
        c->CSSetShader(cs, nullptr, 0);
        c->CSSetConstantBuffers(0, 1, &cb);
        c->CSSetShaderResources(0, 1, &srv);
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        cs->Release();
        srv->Release();
        uav->Release();
        src->Release();
        ID3D11ComputeShader *shader = nullptr;
        ID3D11ShaderResourceView *input = nullptr;
        ID3D11UnorderedAccessView *output = nullptr;
        c->CSGetShader(&shader, nullptr, nullptr);
        c->CSGetShaderResources(0, 1, &input);
        c->CSGetUnorderedAccessViews(0, 1, &output);
        ID3D11Buffer *constant = nullptr;
        c->CSGetConstantBuffers(0, 1, &constant);
        check("cs_bind", shader == cs && input == srv && output == uav && constant == cb);
        if (constant) constant->Release();
        if (shader) shader->Release();
        if (input) input->Release();
        if (output) output->Release();
        D3D11_QUERY_DESC invisible={D3D11_QUERY_OCCLUSION_PREDICATE};
        ID3D11Predicate *skip=nullptr;
        if (check("query_compute_predicate",d->CreatePredicate(&invisible,&skip)==S_OK && skip)) {
            c->Begin(skip);
            c->End(skip);
            c->CopyResource(read,src);
            c->SetPredication(skip,FALSE);
            UINT unused[]={111,222,333,444};
            c->UpdateSubresource(cb,0,nullptr,unused,0,0);
            c->Dispatch(65,1,1);
            c->CopyResource(read,dst);
            D3D11_BOX first={0,0,0,16,1,1};
            c->CopySubresourceRegion(read,0,16,0,0,dst,0,&first);
            c->SetPredication(nullptr,FALSE);
            auto compare=[&](const UINT *words) {
                D3D11_MAPPED_SUBRESOURCE m={};
                if (c->Map(read,0,D3D11_MAP_READ,0,&m)!=S_OK) return false;
                bool ok=true;
                for (UINT i=0;i<528;i++) ok &= ((UINT *)m.pData)[i]==words[i];
                c->Unmap(read,0);
                return ok;
            };
            check("query_skip_copies",compare(data));
            c->CopyResource(read,dst);
            check("query_skip_dispatch",compare(expected));
            // The first normal dispatch below also tests that the
            // skipped constant buffer update left the old values live.
        }
        cs = nullptr;
        srv = nullptr;
        uav = nullptr;
        src = nullptr;
        for (UINT groups = 65; groups; groups = groups == 65 ? 35 : 0) {
            if (groups == 35) {
                params[0] = 0xfffffff1;
                params[1] = 37;
                c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
            }
            c->Dispatch(groups, 1, 1);
            c->CopyResource(read, dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact = c->Map(read, 0, D3D11_MAP_READ, 0, &m) == S_OK;
            if (exact) {
                for (UINT i = 0; i < groups*8; ++i)
                    expected[i+5] = (data[i+3]*params[0] + params[1]) ^ i;
                for (UINT i = 0; i < 528; ++i)
                    if (((UINT *)m.pData)[i] != expected[i]) exact = false;
                c->Unmap(read, 0);
            }
            check(groups == 65 ? "cs_dispatch" : "cs_partial", exact);
        }
        ID3D11ComputeShader *bits = nullptr;
        if (check("cs_bits_create",d->CreateComputeShader(bits_code,sizeof(bits_code),nullptr,&bits)==S_OK && bits)) {
            c->CSSetShader(bits,nullptr,0);
            bits->Release();
            c->Dispatch(65,1,1);
            c->CopyResource(read,dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact = c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK;
            if (exact) {
                for (UINT i=0;i<520;++i) {
                    UINT field=(data[i+3]>>3)&0x07ff0fffu;
                    expected[i+5]=((field|0x00402010u)<<4)+i;
                }
                for (UINT i=0;i<528;++i)
                    if (((UINT*)m.pData)[i]!=expected[i]) exact=false;
                c->Unmap(read,0);
            }
            check("cs_bits",exact);
        }
        immediate_constants::compute(d,c,dst,read,data,expected);
        if (skip) {
            c->SetPredication(skip,TRUE);
            skip->Release();
        }
        c->ClearState();
        BOOL value=TRUE;
        skip=nullptr;
        c->GetPredication(&skip,&value);
        check("query_clear_binding",!skip && !value);
        if (skip) skip->Release();
        c->CSGetShader(&shader, nullptr, nullptr);
        c->CSGetShaderResources(0, 1, &input);
        c->CSGetUnorderedAccessViews(0, 1, &output);
        c->CSGetConstantBuffers(0, 1, &constant);
        check("cs_clear", !shader && !input && !output && !constant);
    }
    if (cs) cs->Release();
    if (srv) srv->Release();
    if (uav) uav->Release();
    if (src) src->Release();
    if (dst) dst->Release();
    if (read) read->Release();
    if (cb) cb->Release();
}
