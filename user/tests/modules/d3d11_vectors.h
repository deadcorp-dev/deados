// Two independently offset input views, a guard on each side of the
// output, and a distinct iteration count for every fourth record.
struct Record { UINT v[4]; };
static_assert(sizeof(Record) == 16);

static void vector_test(ID3D11Device *d, ID3D11DeviceContext *c) {
    constexpr UINT n = 48, size = 56;
    static Record data[2][size], expected[size], group[16];
    for (UINT i = 0; i < size; ++i) {
        for (UINT k = 0; k < 4; ++k) {
            data[0][i].v[k] = (i+3)*0x9e3779b9u + k*0x3010123u;
            data[1][i].v[k] = (i+7)*0xacdc53u ^ (k*0xff256abdu);
            expected[i].v[k] = 0xcafe1234;
        }
    }
    ID3D11ComputeShader *cs = nullptr;
    check("vectors_validate", d->CreateComputeShader(vectors_code, sizeof(vectors_code), nullptr, nullptr) == S_FALSE);
    if (!check("vectors_shader", d->CreateComputeShader(vectors_code, sizeof(vectors_code), nullptr, &cs) == S_OK && cs)) return;
    ID3D11ShaderResourceView *srv[2] = {}, *alias = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr;
    ID3D11Buffer *dst = nullptr, *read = nullptr;
    D3D11_BUFFER_DESC b = {sizeof(expected), D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0,
                           D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, sizeof(Record)};
    D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_UNKNOWN, D3D11_SRV_DIMENSION_BUFFER};
    s.Buffer.NumElements = n;
    for (UINT i = 0; i < 2; ++i) {
        D3D11_SUBRESOURCE_DATA init = {data[i]};
        ID3D11Buffer *src = nullptr;
        if (d->CreateBuffer(&b, &init, &src) == S_OK && src) {
            s.Buffer.FirstElement = i+1;
            d->CreateShaderResourceView(src, &s, &srv[i]);
            src->Release();
        }
    }
    check("vectors_sources", srv[0] && srv[1]);
    b.BindFlags |= D3D11_BIND_UNORDERED_ACCESS;
    D3D11_SUBRESOURCE_DATA init = {expected};
    if (check("vectors_buffer", d->CreateBuffer(&b, &init, &dst) == S_OK && dst)) {
        D3D11_UNORDERED_ACCESS_VIEW_DESC u = {DXGI_FORMAT_UNKNOWN, D3D11_UAV_DIMENSION_BUFFER};
        u.Buffer = {4, size-3, 0};
        check("vectors_range", d->CreateUnorderedAccessView(dst, &u, &uav) == E_INVALIDARG && !uav);
        u.Buffer.NumElements = n;
        check("vectors_output", d->CreateUnorderedAccessView(dst, &u, &uav) == S_OK && uav);
        check("vectors_alias", d->CreateShaderResourceView(dst, nullptr, &alias) == S_OK && alias);
    }
    b = {sizeof(expected), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    check("vectors_staging", d->CreateBuffer(&b, nullptr, &read) == S_OK && read);
    UINT settings[4] = {};
    auto cb = make_buffer(d, settings, sizeof(settings), D3D11_BIND_CONSTANT_BUFFER);
    if (check("vectors_ready", cb && read && uav && alias && srv[0] && srv[1])) {
        ID3D11ShaderResourceView *pair[] = {srv[0], alias}, *held[2] = {};
        c->CSSetShaderResources(0, 2, pair);
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        c->CSGetShaderResources(0, 2, held);
        check("vectors_evict", held[0] == srv[0] && !held[1]);
        for (auto v : held) if (v) v->Release();
        c->CSSetShader(cs, nullptr, 0);
        c->CSSetConstantBuffers(0, 1, &cb);
        for (UINT pass = 0; pass < 3; ++pass) {
            const UINT a = pass ? 1 : 0, groups = pass == 2 ? 2 : 3;
            pair[0] = srv[a];
            pair[1] = pass == 2 ? nullptr : srv[1-a];
            if (pass == 1) c->CSSetShaderResources(0, 2, pair);
            else c->CSSetShaderResources(1, 1, pair+1);
            c->CSGetShaderResources(0, 2, held);
            check(pass == 0 ? "vectors_bind" : pass == 1 ? "vectors_swap" : "vectors_unbind",
                  held[0] == pair[0] && held[1] == pair[1]);
            for (auto v : held) if (v) v->Release();
            settings[0] = pass*5;
            c->UpdateSubresource(cb, 0, nullptr, settings, 0, 0);
            c->Dispatch(groups, 1, 1);
            for (UINT base = 0; base < groups*16; base += 16) {
                for (UINT lane = 0; lane < 16; ++lane) {
                    const UINT i = base+lane;
                    Record v = data[a][i+1+a];
                    const Record w = pass == 2 ? Record{} : data[1-a][i+2-a];
                    UINT remaining = (v.v[3]%4) + settings[0];
                    while (remaining--) {
                        Record old = v;
                        for (UINT k = 0; k < 4; ++k) {
                            v.v[k] = old.v[0]%2 ? old.v[(k+1)%4] + w.v[k] : old.v[(k+3)%4] ^ w.v[k];
                        }
                    }
                    group[lane] = v;
                }
                for (UINT lane = 0; lane < 16; ++lane)
                    for (UINT k = 0; k < 4; ++k)
                        expected[4+base+lane].v[k] = group[lane].v[k] + group[15-lane].v[3-k];
            }
            c->CopyResource(read, dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact = c->Map(read, 0, D3D11_MAP_READ, 0, &m) == S_OK;
            if (exact) {
                for (UINT i = 0; i < size; ++i)
                    for (UINT k = 0; k < 4; ++k)
                        if (((Record *)m.pData)[i].v[k] != expected[i].v[k]) exact = false;
                c->Unmap(read, 0);
            }
            check(pass == 0 ? "vectors_branch" : pass == 1 ? "vectors_loop" : "vectors_null", exact);
        }
        ID3D11ComputeShader *paired = nullptr;
        if (check("pair_shader", d->CreateComputeShader(pair_code, sizeof(pair_code),
                  nullptr, &paired)==S_OK && paired)) {
            c->CSSetShader(paired,nullptr,0);
            paired->Release();
            // Rebind offset views, unbind t1, then switch to independent
            // input transforms with reversed views.
            for (UINT pass=0; pass<4; ++pass) {
                if (pass==3) {
                    ID3D11ComputeShader *mix=nullptr;
                    if (!check("mixbits_shader",d->CreateComputeShader(mixbits_code,sizeof(mixbits_code),
                               nullptr,&mix)==S_OK && mix)) break;
                    c->CSSetShader(mix,nullptr,0);
                    mix->Release();
                }
                UINT a=pass&1, groups=pass==1?2:3;
                pair[0]=srv[a];
                pair[1]=pass==2?nullptr:srv[1-a];
                c->CSSetShaderResources(0,2,pair);
                for (UINT k=0;k<4;++k) settings[k]=0xff00ff33u*(k+1)+pass;
                c->UpdateSubresource(cb,0,nullptr,settings,0,0);
                c->Dispatch(groups,1,1);
                for (UINT i=0;i<16*groups;++i) {
                    const UINT *left=data[a][i+1+a].v, *right=data[1-a][i+2-a].v;
                    for (UINT k=0;k<4;++k) {
                        if (pass==3) {
                            constexpr UINT order[]={2,0,1,3};
                            UINT x=(left[order[k]]^settings[k])*17;
                            UINT y=(right[3-k]+i)>>3;
                            expected[4+i].v[k]=(x^y)+settings[(k+1)%4];
                            continue;
                        }
                        UINT r=pass==2?0:right[(4-k)%4];
                        UINT v=left[k]*r+settings[(k+1)%4];
                        expected[4+i].v[k]=(v^i)+0x7fffffffu;
                    }
                }
                c->CopyResource(read,dst);
                D3D11_MAPPED_SUBRESOURCE m;
                bool exact=c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK;
                if (exact) {
                    for (UINT i=0;i<size;++i)
                        for (UINT k=0;k<4;++k)
                            if (((Record*)m.pData)[i].v[k]!=expected[i].v[k]) exact=false;
                    c->Unmap(read,0);
                }
                check(pass==0?"pair_all":pass==1?"pair_partial":pass==2?"pair_null":"mixbits_words",exact);
            }
        }
        ID3D11ComputeShader *fields = nullptr;
        if (check("pair_fields_shader", d->CreateComputeShader(fields_code, sizeof(fields_code),
                  nullptr, &fields)==S_OK && fields)) {
            c->CSSetShader(fields,nullptr,0);
            fields->Release();
            c->CSSetShaderResources(0,2,srv);
            c->Dispatch(2,1,1);
            for (UINT i=0;i<32;++i) {
                expected[i+4].v[1]=(data[0][i+1].v[2]+21)^data[1][i+2].v[1];
                expected[i+4].v[2]=(data[0][i+1].v[1]+4369)^data[1][i+2].v[0];
            }
            c->CopyResource(read,dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact=c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK;
            if (exact) {
                for (UINT i=0;i<size;++i)
                    for (UINT k=0;k<4;++k)
                        if (((Record*)m.pData)[i].v[k]!=expected[i].v[k]) exact=false;
                c->Unmap(read,0);
            }
            check("pair_fields",exact);
        }
        ID3D11ComputeShader *integer_shader = nullptr;
        if (check("integer_shader", d->CreateComputeShader(integer_code, sizeof(integer_code),
                  nullptr, &integer_shader) == S_OK && integer_shader)) {
            c->CSSetShader(integer_shader, nullptr, 0);
            integer_shader->Release();
            c->CSSetShaderResources(0, 2, srv);
            c->Dispatch(n/16, 1, 1);
            for (UINT i = 0; i < n; ++i) {
                const UINT *a = data[0][i+1].v, *b = data[1][i+2].v;
                for (UINT k = 0; k < 4; ++k) {
                    const UINT j = (k+1)%4, h = 3-k;
                    const UINT q = (b[k]&15) ? a[k]/(b[k]&15) : ~0u;
                    const UINT r = (b[j]&15) ? a[j]%(b[j]&15) : ~0u;
                    const INT x = (INT)a[k], y = (INT)b[k];
                    const UINT bits = (UINT)(x >> (b[k]&31)) ^ (0u-(UINT)y);
                    const UINT range = (a[k]<b[k] ? a[k] : b[k]) ^ (a[h]>b[h] ? a[h] : b[h]);
                    expected[4+i].v[k] = (q^r) + (x<y ? bits : ~range);
                }
            }
            c->CopyResource(read, dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact = c->Map(read, 0, D3D11_MAP_READ, 0, &m) == S_OK;
            if (exact) {
                for (UINT i = 0; i < size; ++i)
                    for (UINT k = 0; k < 4; ++k)
                        if (((Record *)m.pData)[i].v[k] != expected[i].v[k]) exact = false;
                c->Unmap(read, 0);
            }
            check("integer_words", exact);
        }
        // Replace the contents of both offset views. All inputs are
        // dyadic fractions, so a fused MAD would give the same answer.
        auto bits = [](float f) {
            union { float value; UINT word; } v = {f};
            return v.word;
        };
        auto value = [](UINT slot, UINT i, UINT k) {
            return (int((i*5+k*13+slot*7)%63)-31) * (slot ? 0.125f : 0.25f);
        };
        for (UINT j=0;j<2;++j) {
            for (UINT i=0;i<size;++i)
                for (UINT k=0;k<4;++k) data[j][i].v[k]=bits(value(j,i,k));
            ID3D11Resource *src=nullptr;
            srv[j]->GetResource(&src);
            if (src) {
                c->UpdateSubresource(src,0,nullptr,data[j],0,0);
                src->Release();
            }
        }
        static const struct {
            const BYTE *code;
            SIZE_T length;
            const char *shader;
            const char *words;
        } programs[]={
            {floats40_code,sizeof(floats40_code),"float40_shader","float40_words"},
            {floats_code,sizeof(floats_code),"float41_shader","float41_partial"},
            {magnitude_code,sizeof(magnitude_code),"magnitude_shader","magnitude_words"},
            {weightedSum40_code,sizeof(weightedSum40_code),"weighted40_shader","weighted40_words"},
            {weightedSum_code,sizeof(weightedSum_code),"weighted41_shader","weighted41_words"},
        };
        for (UINT pass=0;pass<_countof(programs);++pass) {
            const auto &p=programs[pass];
            ID3D11ComputeShader *fp=nullptr;
            if (!check(p.shader,d->CreateComputeShader(p.code,p.length,nullptr,&fp)==S_OK && fp)) continue;
            c->CSSetShader(fp,nullptr,0);
            fp->Release();
            UINT first=pass&1;
            ID3D11ShaderResourceView *maps[2]={srv[first],srv[1-first]};
            c->CSSetShaderResources(0,2,maps);
            float bias[]={-2.f,0.25f,3.5f,pass?4.25f:-0.75f};
            c->UpdateSubresource(cb,0,nullptr,bias,0,0);
            UINT groups=pass?2:3;
            c->Dispatch(groups,1,1);
            for (UINT i=0;i<groups*16;++i) {
                for (UINT k=0;k<4;++k) {
                    if (pass>=3) {
                        float a=value(first,i+1+first,k^1), b=value(1-first,i+2-first,3-k);
                        expected[i+4].v[k]=bits(a*bias[k]+b*bias[k^2]);
                    } else if (pass==2) {
                        auto magnitude=[](float v) { return v<0 ? -v : v; };
                        float a=value(0,i+1,k^1), b=value(1,i+2,3-k);
                        expected[i+4].v[k]=bits(-magnitude(a)*magnitude(bias[k])-b);
                    } else {
                        float a=value(pass,i+1+pass,k), b=value(1-pass,i+2-pass,(4-k)%4);
                        expected[i+4].v[k]=bits((a*b+bias[(k+1)%4])*0.5f+0.125f);
                    }
                }
            }
            c->CopyResource(read,dst);
            D3D11_MAPPED_SUBRESOURCE m;
            bool exact=c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK;
            if (exact) {
                for (UINT i=0;i<size;++i)
                    for (UINT k=0;k<4;++k)
                        if (((Record*)m.pData)[i].v[k]!=expected[i].v[k]) exact=false;
                c->Unmap(read,0);
            }
            check(p.words,exact);
        }
        c->ClearState();
        c->CSGetShaderResources(0, 2, held);
        check("vectors_clear", !held[0] && !held[1]);
        for (auto v : held) if (v) v->Release();
    }
    for (auto v : srv) if (v) v->Release();
    if (alias) alias->Release();
    if (uav) uav->Release();
    if (cb) cb->Release();
    if (read) read->Release();
    if (dst) dst->Release();
    cs->Release();
}
