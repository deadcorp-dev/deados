// The last slot contains a deliberately sparse constant buffer. Only
// its sixth vector contributes to the clamped fourth output component.
static_assert(D3D11_COMMONSHADER_CONSTANT_BUFFER_API_SLOT_COUNT == 14);
static void math_test(ID3D11Device *d, ID3D11DeviceContext *c) {
    static const float points[][4] = {
        {2.5f,-1.25f,1.25f,-0.25f}, {-2.5f,1.25f,-1.25f,0.5f},
        {3.5f,-2.5f,2.5f,-1.75f}, {-3.5f,2.5f,-2.5f,1.25f},
        {0.5f,0.75f,-0.75f,0.75f}, {-0.5f,-0.75f,0.75f,-0.75f},
        {1.25f,-2.0f,-1.75f,2.25f}, {-1.25f,2.0f,1.75f,-2.25f},
    };
    static const float integral[][4] = {
        {2,-2,2,-0.0f}, {-2,1,-1,0}, {4,-3,3,-1}, {-4,2,-2,1},
        {0,0,-0.0f,0}, {-0.0f,-1,1,-0.0f}, {1,-2,-1,2}, {-1,2,2,-2},
    };
    static const float axes[][8] = {
        {2,-1,0,0, -.5f,1,2,0},
        {1,2,-.5f,.25f, 1,-2,.5f,0},
    };
    static const float exposure[6][4] = {{8},{},{},{},{},{1.5f}};
    ID3D11ComputeShader *project = nullptr, *rounding = nullptr;
    check("project_validate", d->CreateComputeShader(project_code, sizeof(project_code), nullptr, nullptr) == S_FALSE);
    check("project_create", d->CreateComputeShader(project_code, sizeof(project_code), nullptr, &project) == S_OK && project);
    check("round_create", d->CreateComputeShader(rounding_code, sizeof(rounding_code), nullptr, &rounding) == S_OK && rounding);
    ID3D11ComputeShader *rootShader = nullptr;
    check("root_compute", d->CreateComputeShader(roots_code, sizeof(roots_code), nullptr, &rootShader) == S_OK && rootShader);
    ID3D11ComputeShader *fraction = nullptr;
    ID3D11ComputeShader *tr = nullptr;
    check("tr_compute", d->CreateComputeShader(transcendental_code, sizeof(transcendental_code),
                                               nullptr, &tr) == S_OK && tr);
    check("frac_compute", d->CreateComputeShader(fractions_code, sizeof(fractions_code),
                                                 nullptr, &fraction) == S_OK && fraction);
    ID3D11Buffer *src = nullptr, *dst = nullptr, *read = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    ID3D11UnorderedAccessView *uav = nullptr;
    D3D11_BUFFER_DESC b = {sizeof(points), D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0,
                           D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, sizeof(Record)};
    D3D11_SUBRESOURCE_DATA init = {points};
    if (d->CreateBuffer(&b, &init, &src) == S_OK && src)
        d->CreateShaderResourceView(src, nullptr, &srv);
    b.BindFlags = D3D11_BIND_UNORDERED_ACCESS;
    if (d->CreateBuffer(&b, nullptr, &dst) == S_OK && dst)
        d->CreateUnorderedAccessView(dst, nullptr, &uav);
    b = {sizeof(points), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    d->CreateBuffer(&b, nullptr, &read);
    ID3D11Buffer *cb[] = {
        make_buffer(d, axes[0], sizeof(axes[0]), D3D11_BIND_CONSTANT_BUFFER),
        make_buffer(d, axes[1], sizeof(axes[1]), D3D11_BIND_CONSTANT_BUFFER),
        make_buffer(d, exposure, sizeof(exposure), D3D11_BIND_CONSTANT_BUFFER),
    };
    if (check("math_resources", cb[0] && cb[1] && cb[2] && read && srv && uav && project && rounding)) {
        c->CSSetShader(project, nullptr, 0);
        c->CSSetShaderResources(0, 1, &srv);
        c->CSSetUnorderedAccessViews(0, 1, &uav, nullptr);
        c->CSSetConstantBuffers(0, 2, cb);
        c->CSSetConstantBuffers(13, 1, cb+2);
        // Keep only context references during the swap.
        for (auto v : cb) v->Release();
        ID3D11Buffer *held[14] = {};
        Record expected[8];
        for (UINT pass = 0; pass < 4; ++pass) {
            ID3D11Buffer *pair[] = {cb[pass != 0], cb[pass == 0]};
            if (pass == 1) c->CSSetConstantBuffers(0, 2, pair);
            ID3D11Buffer *last = pass < 2 ? cb[2] : pass == 2 ? pair[0] : nullptr;
            if (pass >= 2) c->CSSetConstantBuffers(13, 1, &last);
            c->CSGetConstantBuffers(0, 14, held);
            bool slots = held[0] == pair[0] && held[1] == pair[1] && held[13] == last;
            for (UINT i = 2; i < 13; ++i) if (held[i]) slots = false;
            check(pass == 0 ? "math_bind" : pass == 1 ? "math_swap" : pass == 2 ? "math_short" : "math_unbind", slots);
            for (auto v : held) if (v) v->Release();
            c->Dispatch(1,1,1);
            const float *a = axes[pass != 0], *w = axes[pass == 0];
            for (UINT i = 0; i < 8; ++i) {
                const auto &v = points[i];
                auto mag = [](float x) { return x < 0 ? -x : x; };
                float fourth = (pass < 2 ? exposure[5][0] : 0.f) - mag(v[3]);
                float values[] = {
                    -a[0]*v[0] - a[1]*v[1],
                    a[4]*mag(v[0]) + a[5]*mag(v[1]) + a[6]*mag(v[2]),
                    w[0]*v[0] + w[1]*v[1] + w[2]*v[2] + w[3]*v[3],
                    fourth < 0 ? 0.f : fourth > 1 ? 1.f : fourth,
                };
                for (UINT k = 0; k < 4; ++k)
                    expected[i].v[k] = __builtin_bit_cast(UINT, values[k]);
            }
            check(pass == 0 ? "project_dots" : pass == 1 ? "project_swapped" :
                  pass == 2 ? "project_short" : "project_unbound", float_readback(c, read, dst, expected, 8));
        }
        for (auto &v : cb) v = nullptr;
        c->CSSetShader(rounding, nullptr, 0);
        c->Dispatch(1,1,1);
        for (UINT i = 0; i < 8; ++i)
            for (UINT k = 0; k < 4; ++k)
                expected[i].v[k] = __builtin_bit_cast(UINT, integral[i][k]);
        check("round_modes", float_readback(c, read, dst, expected, 8));
        if (rootShader) {
            // Powers of four give exactly representable roots and reciprocals.
            float values[8][4];
            for (UINT i = 0; i < 8; ++i) {
                float v = float(1u << i);
                values[i][0] = v*v;
                values[i][1] = i ? .25f*v*v : -0.f;
                values[i][2] = -v*v;
                values[i][3] = -.25f*v*v;
                const float result[] = {v, i ? .5f*v : -0.f, 1.f/v, -2.f/v};
                for (UINT k = 0; k < 4; ++k)
                    expected[i].v[k] = __builtin_bit_cast(UINT, result[k]);
            }
            c->UpdateSubresource(src, 0, nullptr, values, 0, 0);
            c->CSSetShader(rootShader, nullptr, 0);
            c->Dispatch(1,1,1);
            check("root_compute_words", float_readback(c, read, dst, expected, 8));
        }
        if (fraction) {
            // Compare exact finite words, including the last float below one.
            static const UINT input[][4] = {
                {0,0x80000000,1,0x807fffff},
                {0x00800000,0x80800000,0xb2800000,0xb3000000},
                {0xb3000001,0xb3800000,0xb4000000,0xb5000000},
                {0x7f800000,0xff800000,0x7fc00000,0xffc00001},
                {0xbf800000,0xc0400000,0x3f800000,0x40000000},
                {0x4affffff,0xcaffffff,0xbf800001,0xbf7fffff},
                {0xbf000000,0x3e800000,0xbe800000,0xb3000002},
                {0x00800001,0x80800001,0x7f7fffff,0xff7fffff}
            };
            static const UINT result[][4] = {
                {}, {0x00800000,0x3f7fffff,0x3f7fffff,0x3f7fffff},
                {0x3f7fffff,0x3f7fffff,0x3f7ffffe,0x3f7ffff8},
                {}, {}, {0x3f000000,0x3f000000,0x3f7ffffe,0x33800000},
                {0x3f000000,0x3e800000,0x3f400000,0x3f7fffff},
                {0x00800001,0x3f7fffff,0,0}
            };
            static_assert(sizeof(input)==sizeof(points) && sizeof(result)==sizeof(input));
            c->UpdateSubresource(src, 0, nullptr, input, 0, 0);
            c->CSSetShader(fraction, nullptr, 0);
            c->Dispatch(1,1,1);
            c->CopyResource(read, dst);
            D3D11_MAPPED_SUBRESOURCE m;
            if (check("frac_map", c->Map(read, 0, D3D11_MAP_READ, 0, &m)==S_OK)) {
                const auto *actual=static_cast<const Record *>(m.pData);
                for (UINT i=0; i<8; ++i) {
                    bool ok=true;
                    for (UINT k=0; k<4; ++k) {
                        UINT bits=actual[i].v[k];
                        ok &= i==3 ? (bits&0x7fffffff)>0x7f800000 : bits==result[i][k];
                    }
                    check(i==3 ? "frac_nan" : "frac_words", ok);
                }
                c->Unmap(read, 0);
            }
        }
        if (tr) {
            static const float values[][4] = {
                {-126,0.5f,-314,0},
                {-90.25f,0.25f,-17,0},
                {-1.25f,0.75f,-1.5f,0},
                {-0.5f,1.125f,0.25f,0},
                {0.5f,1.75f,1,0},
                {1.75f,2,3,0},
                {16.25f,8,90,0},
                {127.875f,32768,314,0},
            };
            // Double-precision references for exp2(x), log2(y), sin(z) and cos(z).
            static const double reference[][4] = {
                {1.1754943508222875e-38, -1, 0.15859290602857282, 0.987344058653017},
                {6.792707147101686e-28, -2, 0.9613974918795568, -0.27516333805159693},
                {0.42044820762685725, -0.4150374992788438, -0.9974949866040544, 0.0707372016677029},
                {0.7071067811865476, 0.16992500144231237, 0.24740395925452294, 0.9689124217106447},
                {1.4142135623730951, 0.8073549220576041, 0.8414709848078965, 0.5403023058681398},
                {3.363585661014858, 1, 0.1411200080598672, -0.9899924966004454},
                {77935.87748881833, 3, 0.8939966636005579, -0.4480736161291701},
                {3.1204030629775604e+38, 15, -0.15859290602857282, 0.987344058653017},
            };
            c->CSSetShader(tr, nullptr, 0);
            c->UpdateSubresource(src, 0, nullptr, values, 0, 0);
            c->Dispatch(1,1,1);
            c->CopyResource(read, dst);
            D3D11_MAPPED_SUBRESOURCE m;
            if (check("tr_map", c->Map(read, 0, D3D11_MAP_READ, 0, &m)==S_OK)) {
                const auto *actual=static_cast<const Record *>(m.pData);
                for (UINT i=0; i<8; ++i) {
                    auto mag=[](double x) { return x<0 ? -x : x; };
                    double error[4];
                    for (UINT k=0; k<4; ++k)
                        error[k]=mag(double(__builtin_bit_cast(float,actual[i].v[k]))-reference[i][k]);
                    constexpr double limit=1.0/2097152;
                    double logSize=mag(reference[i][1]);
                    check("tr_exp_error",error[0]<=limit*reference[i][0]);
                    check("tr_log_error",error[1]<=limit*(logSize>1 ? logSize : 1));
                    check("tr_trig_error",error[2]<=.0008 && error[3]<=.0008);
                }
                c->Unmap(read, 0);
            }
            constexpr UINT inf=0x7f800000,negInf=0xff800000,nan=0x7fc00000;
            constexpr UINT negZero=0x80000000,one=0x3f800000;
            static const UINT input[][4]={
                {0,0,0,0}, {negZero,negZero,negZero,0}, {1,1,1,0},
                {0x807fffff,0x807fffff,0x807fffff,0}, {inf,inf,inf,0},
                {negInf,negInf,negInf,0}, {nan,nan,nan,0}, {0x43000000,0xbf800000,0,0}
            };
            static const UINT result[][4]={
                {one,negInf,0,one}, {one,negInf,negZero,one}, {one,negInf,0,one},
                {one,negInf,negZero,one}, {inf,inf,nan,nan}, {0,nan,nan,nan},
                {nan,nan,nan,nan}, {inf,nan,0,one}
            };
            static_assert(sizeof(input)==sizeof(points) && sizeof(values)==sizeof(points));
            c->UpdateSubresource(src, 0, nullptr, input, 0, 0);
            c->Dispatch(1,1,1);
            c->CopyResource(read,dst);
            if (check("tr_special_map",c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK)) {
                const auto *actual=static_cast<const Record *>(m.pData);
                for (UINT i=0; i<8; ++i) {
                    bool ok=true;
                    for (UINT k=0; k<4; ++k) {
                        UINT bits=actual[i].v[k];
                        ok &= result[i][k]==nan ? (bits&0x7fffffff)>inf : bits==result[i][k];
                    }
                    check("tr_special",ok);
                }
                c->Unmap(read,0);
            }
        }
        c->ClearState();
        c->CSGetConstantBuffers(0, 14, held);
        bool empty = true;
        for (auto v : held) if (v) { empty = false; v->Release(); }
        check("math_clear", empty);
    }
    for (auto v : cb) if (v) v->Release();
    if (src) src->Release();
    if (dst) dst->Release();
    if (read) read->Release();
    if (srv) srv->Release();
    if (uav) uav->Release();
    if (project) project->Release();
    if (rounding) rounding->Release();
    if (rootShader) rootShader->Release();
    if (fraction) fraction->Release();
    if (tr) tr->Release();
}
