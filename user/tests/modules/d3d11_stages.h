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

// A complete copy and a narrower view share one generation. Replace the
// source before either dispatch. Both results must keep the original input.
static void compute_chain(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11ComputeShader *cs) {
    static UINT input[528];
    for (UINT i = 0; i < 528; ++i) input[i] = i * 0x81000011u;
    D3D11_BUFFER_DESC b = {sizeof(input), D3D11_USAGE_DEFAULT,
        D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS, 0,
        D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 4};
    D3D11_SUBRESOURCE_DATA init = {input};
    UINT params[] = {17, 91, 0, 0};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Buffer *buf[5] = {}, *read = nullptr, *part = nullptr;
    ID3D11ShaderResourceView *srv[5] = {};
    ID3D11UnorderedAccessView *uav[5] = {};
    bool ok = cb != nullptr;
    for (UINT i = 0; i < 5; ++i) {
        if (i == 3) b.ByteWidth = 504 * 4;
        ok &= d->CreateBuffer(&b, i ? nullptr : &init, &buf[i]) == S_OK && buf[i]
            && d->CreateShaderResourceView(buf[i], nullptr, &srv[i]) == S_OK && srv[i]
            && d->CreateUnorderedAccessView(buf[i], nullptr, &uav[i]) == S_OK && uav[i];
    }
    b = {sizeof(input), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ};
    ok &= d->CreateBuffer(&b, nullptr, &read) == S_OK && read;
    b.ByteWidth = 17 * 4;
    ok &= d->CreateBuffer(&b, nullptr, &part) == S_OK && part;
    D3D11_QUERY_DESC event = {D3D11_QUERY_EVENT};
    ID3D11Query *done = nullptr;
    ok &= d->CreateQuery(&event, &done) == S_OK && done;
    if (check("chain_resources", ok)) {
        auto run = [&](UINT from, UINT to, UINT groups) {
            c->CSSetShader(cs, nullptr, 0);
            c->CSSetConstantBuffers(0, 1, &cb);
            c->CSSetShaderResources(0, 1, &srv[from]);
            c->CSSetUnorderedAccessViews(0, 1, &uav[to], nullptr);
            c->Dispatch(groups, 1, 1);
            c->ClearState();
        };
        run(0, 1, 66);
        c->End(done);
        HRESULT early = c->GetData(done, nullptr, 0, D3D11_ASYNC_GETDATA_DONOTFLUSH);
        D3D11_BOX whole = {0, 0, 0, sizeof(input), 1, 1};
        D3D11_BOX slice = {17*4, 0, 0, (17+504)*4, 1, 1};
        c->CopySubresourceRegion(buf[2], 0, 0, 0, 0, buf[1], 0, &whole);
        c->CopySubresourceRegion(buf[3], 0, 0, 0, 0, buf[2], 0, &slice);
        c->UpdateSubresource(buf[1], 0, nullptr, input, 0, 0);
        // Preserve the alias in buf[2]. Cover a partial final workgroup
        // and both untouched neighbors of the patched interval.
        UINT patch[] = {7, 0xffffffffu, 57, 0x81000011u, 0};
        D3D11_BOX edits = {490*4, 0, 0, 495*4, 1, 1};
        c->UpdateSubresource(buf[3], 0, &edits, patch, 0, 0);
        // Merge a distinct generation at a nonzero destination. Overlap
        // the end of the CPU edit and retain the whole source for reuse.
        D3D11_BOX donor = {12*4, 0, 0, 17*4, 1, 1};
        c->CopySubresourceRegion(buf[3], 0, 493*4, 0, 0, buf[2], 0, &donor);
        run(2, 0, 66);
        run(3, 4, 63);
        BOOL complete = FALSE;
        check("chain_event", (early == S_OK || early == S_FALSE)
            && queries::wait(c, done, &complete, sizeof(complete)) && complete == TRUE);
        c->CopyResource(read, buf[0]);
        D3D11_BOX tail = {487*4, 0, 0, 504*4, 1, 1};
        c->CopySubresourceRegion(part, 0, 0, 0, 0, buf[4], 0, &tail);
        c->UpdateSubresource(buf[4], 0, nullptr, input, 0, 0);
        D3D11_MAPPED_SUBRESOURCE mapped = {};
        bool match = c->Map(read, 0, D3D11_MAP_READ, 0, &mapped) == S_OK;
        if (match) {
            for (UINT i = 0; i < 528; ++i) {
                UINT a = (input[i]*17+91)^i;
                match &= ((UINT *)mapped.pData)[i] == ((a*17+91)^i);
            }
            c->Unmap(read, 0);
        }
        if (c->Map(part, 0, D3D11_MAP_READ, 0, &mapped) == S_OK) {
            for (UINT j = 0; j < 17; ++j) {
                UINT i = 487 + j, k = i + 17;
                if (i >= 493 && i < 498) k = i - 493 + 12;
                UINT a = i >= 490 && i < 493 ? patch[i-490] : (input[k]*17+91)^k;
                match &= ((UINT *)mapped.pData)[j] == ((a*17+91)^i);
            }
            c->Unmap(part, 0);
        } else match = false;
        check("chain_words", match);

        // Distinct resources share the same initial result. The destination
        // view has one more element than the dispatch writes.
        c->CopyResource(buf[1], buf[2]);
        D3D11_SHADER_RESOURCE_VIEW_DESC in = {};
        in.ViewDimension = D3D11_SRV_DIMENSION_BUFFER;
        in.Buffer.FirstElement = 17;
        in.Buffer.NumElements = 504;
        D3D11_UNORDERED_ACCESS_VIEW_DESC out = {};
        out.ViewDimension = D3D11_UAV_DIMENSION_BUFFER;
        out.Buffer.FirstElement = 11;
        out.Buffer.NumElements = 505;
        ID3D11ShaderResourceView *src = nullptr;
        ID3D11UnorderedAccessView *dst = nullptr;
        if (check("chain_views", d->CreateShaderResourceView(buf[2], &in, &src) == S_OK && src
                && d->CreateUnorderedAccessView(buf[1], &out, &dst) == S_OK && dst)) {
            c->CSSetShader(cs, nullptr, 0);
            c->CSSetConstantBuffers(0, 1, &cb);
            c->CSSetShaderResources(0, 1, &src);
            c->CSSetUnorderedAccessViews(0, 1, &dst, nullptr);
            c->Dispatch(63, 1, 1);
            c->ClearState();
            c->CopyResource(read, buf[1]);
            c->UpdateSubresource(buf[1], 0, nullptr, input, 0, 0);
            bool valid = c->Map(read, 0, D3D11_MAP_READ, 0, &mapped) == S_OK;
            if (valid) {
                for (UINT i = 0; i < 528; ++i) {
                    bool written = i >= 11 && i < 515;
                    UINT k = written ? i - 11 + 17 : i;
                    UINT a = (input[k]*17+91)^k;
                    UINT expected = written ? ((a*17+91)^(i-11)) : a;
                    valid &= ((UINT *)mapped.pData)[i] == expected;
                }
                c->Unmap(read, 0);
            }
            check("chain_view_words", valid);

            // The final group is only partly active on both axes. Preserve
            // all 47 untouched words, including 24 inside the output view.
            ID3D11ComputeShader *guard = nullptr;
            if (check("chain_guard", d->CreateComputeShader(guarded_code, sizeof(guarded_code),
                    nullptr, &guard) == S_OK && guard)) {
                UINT layout[] = {37, 13, 0x81000011u, 0};
                c->UpdateSubresource(cb, 0, nullptr, layout, 0, 0);
                c->CopyResource(buf[1], buf[2]);
                c->CSSetShader(guard, nullptr, 0);
                c->CSSetConstantBuffers(0, 1, &cb);
                c->CSSetShaderResources(0, 1, &src);
                c->CSSetUnorderedAccessViews(0, 1, &dst, nullptr);
                c->Dispatch(5, 4, 1);
                c->ClearState();
                c->CopyResource(read, buf[1]);
                c->UpdateSubresource(buf[1], 0, nullptr, input, 0, 0);
                valid = c->Map(read, 0, D3D11_MAP_READ, 0, &mapped) == S_OK;
                if (valid) {
                    for (UINT i = 0; i < 528; ++i) {
                        bool written = i >= 11 && i < 11 + 37 * 13;
                        UINT k = written ? i - 11 + 17 : i;
                        UINT a = (input[k]*17+91)^k;
                        UINT expected = written ? ((a ^ layout[2]) * (i-11)) : a;
                        valid &= ((UINT *)mapped.pData)[i] == expected;
                    }
                    c->Unmap(read, 0);
                }
                check("chain_guard_words", valid);
                guard->Release();
            }

            // Join the nonzero view with the independently patched slice.
            ID3D11ComputeShader *join = nullptr;
            ID3D11Buffer *result = nullptr;
            b.ByteWidth = 504 * 4;
            if (check("chain_pair", d->CreateComputeShader(combineWords_code, sizeof(combineWords_code),
                    nullptr, &join) == S_OK && join
                    && d->CreateBuffer(&b, nullptr, &result) == S_OK && result)) {
                ID3D11ShaderResourceView *sources[] = {src, srv[3]};
                c->CSSetShader(join, nullptr, 0);
                c->CSSetShaderResources(0, 2, sources);
                c->CSSetUnorderedAccessViews(0, 1, &uav[4], nullptr);
                c->Dispatch(63, 1, 1);
                c->ClearState();
                c->CopyResource(result, buf[4]);
                c->UpdateSubresource(buf[4], 0, nullptr, input, 0, 0);
                valid = c->Map(result, 0, D3D11_MAP_READ, 0, &mapped) == S_OK;
                if (valid) {
                    for (UINT i = 0; i < 504; ++i) {
                        UINT k = i >= 493 && i < 498 ? i - 493 + 12 : i + 17;
                        UINT left = (input[i+17]*17+91)^(i+17);
                        UINT right = i >= 490 && i < 493 ? patch[i-490] : (input[k]*17+91)^k;
                        valid &= ((UINT *)mapped.pData)[i] == ((left + 17) ^ (right * 3));
                    }
                    c->Unmap(result, 0);
                }
                check("chain_pair_words", valid);

                // The old UAV and t0 alias the same immutable result.
                // Keep both neighbours around the 504 edited words.
                c->CopyResource(buf[1], buf[2]);
                c->CSSetShader(join, nullptr, 0);
                c->CSSetShaderResources(0, 2, sources);
                c->CSSetUnorderedAccessViews(0, 1, &dst, nullptr);
                c->Dispatch(63, 1, 1);
                c->ClearState();
                c->CopyResource(read, buf[1]);
                c->UpdateSubresource(buf[1], 0, nullptr, input, 0, 0);
                valid = c->Map(read, 0, D3D11_MAP_READ, 0, &mapped) == S_OK;
                if (valid) {
                    for (UINT i = 0; i < 528; ++i) {
                        UINT expected = (input[i]*17+91)^i;
                        if (i >= 11 && i < 515) {
                            UINT j = i-11;
                            UINT k = j >= 493 && j < 498 ? j - 493 + 12 : j + 17;
                            UINT left = (input[j+17]*17+91)^(j+17);
                            UINT right = j >= 490 && j < 493 ? patch[j-490] : (input[k]*17+91)^k;
                            expected = (left + 17) ^ (right * 3);
                        }
                        valid &= ((UINT *)mapped.pData)[i] == expected;
                    }
                    c->Unmap(read, 0);
                }
                check("chain_pair_view_words", valid);

                // Two branches end at separate CPU visibility points.
                // Exercise both directions of mixed host/device loads.
                static UINT other[528];
                for (UINT i = 0; i < 528; ++i) other[i] = i * 0xfffffff1u;
                c->UpdateSubresource(buf[0], 0, nullptr, input, 0, 0);
                c->UpdateSubresource(buf[1], 0, nullptr, other, 0, 0);
                c->UpdateSubresource(buf[3], 0, nullptr, input, 0, 0);
                auto combine = [&](UINT x, UINT y, UINT z) {
                    ID3D11ShaderResourceView *views[] = {srv[x], srv[y]};
                    c->CSSetShader(join, nullptr, 0);
                    c->CSSetShaderResources(0, 2, views);
                    c->CSSetUnorderedAccessViews(0, 1, &uav[z], nullptr);
                    c->Dispatch(63, 1, 1);
                    c->ClearState();
                };
                combine(0, 0, 4);
                combine(1, 4, 3);
                combine(3, 0, 4);
                combine(0, 1, 3);
                auto value = [](UINT x, UINT y) { return (x + 17) ^ (y * 3); };
                valid = true;
                for (UINT z = 3; z <= 4; ++z) {
                    c->CopyResource(result, buf[z]);
                    c->UpdateSubresource(buf[z], 0, nullptr, input, 0, 0);
                    if (c->Map(result, 0, D3D11_MAP_READ, 0, &mapped) == S_OK) {
                        for (UINT i = 0; i < 504; ++i) {
                            UINT x = input[i], y = other[i];
                            UINT want = z == 3 ? value(x, y) : value(value(y, value(x, x)), x);
                            valid &= ((UINT *)mapped.pData)[i] == want;
                        }
                        c->Unmap(result, 0);
                    } else valid = false;
                }
                check("chain_upload_words", valid);

                // Oversized counts in t1 and in the dispatch index exercise
                // the five low bits of ISHL, USHR and ISHR.
                enum class PairOp { Shift, Signed, Subtract, Less, Ge, Invert, Select, Choose };
                auto paired = [&](const BYTE *code, SIZE_T bytes, PairOp op, const char *begin, const char *end) {
                    const bool sign = op == PairOp::Signed;
                    const bool subtract = op == PairOp::Subtract;
                    ID3D11ComputeShader *shift = nullptr;
                    if (check(begin,
                              d->CreateComputeShader(code, bytes, nullptr, &shift) == S_OK && shift)) {
                        for (UINT i = 0; i < 2; ++i) {
                            ID3D11ShaderResourceView *views[] = {srv[i ? 3 : 0], srv[1]};
                            c->CSSetShader(shift, nullptr, 0);
                            c->CSSetShaderResources(0, 2, views);
                            c->CSSetUnorderedAccessViews(0, 1, &uav[3+i], nullptr);
                            c->Dispatch(63, 1, 1);
                            c->ClearState();
                        }
                        c->CopyResource(result, buf[4]);
                        valid = c->Map(result, 0, D3D11_MAP_READ, 0, &mapped) == S_OK;
                        if (valid) {
                            for (UINT i = 0; i < 504; ++i) {
                                auto apply = [&](UINT v) -> UINT {
                                    if (op == PairOp::Choose) return v < 0x91234567u ? 0x1234aaaau : other[i] + 17u;
                                    if (op == PairOp::Select) return v < other[i]*1234567u ? 0x5555aaaau : 0x10203040u;
                                    if (op == PairOp::Less) return v < other[i]*1234567u ? 0xffaabbccu : 0u;
                                    if (op == PairOp::Ge) return INT(v) >= INT(other[i]*1234567u) ? 0xffaabbccu : 0u;
                                    if (subtract) return (v - other[i]) ^ 0x80000007u;
                                    UINT count = other[i] & 31;
                                    if (op == PairOp::Invert) return (~v) >> count;
                                    if (!sign) return (v << count) >> (i & 31);
                                    INT n = INT(v) >> count;
                                    return UINT(n < -617283 ? -617283 : n > 1234567 ? 1234567 : n);
                                };
                                valid &= ((UINT *)mapped.pData)[i] == apply(apply(input[i]));
                            }
                            c->Unmap(result, 0);
                        }
                        check(end, valid);
                    }
                    if (shift) shift->Release();
                };
                paired(shiftWords_code, sizeof(shiftWords_code), PairOp::Shift, "chain_shift", "chain_shift_words");
                paired(signedWords_code, sizeof(signedWords_code), PairOp::Signed, "chain_signed", "chain_signed_words");
                paired(subtractWords_code, sizeof(subtractWords_code), PairOp::Subtract, "chain_subtract", "chain_subtract_words");
                paired(lessWords_code, sizeof(lessWords_code), PairOp::Less, "chain_less", "chain_less_words");
                paired(chooseInput_code, sizeof(chooseInput_code), PairOp::Choose, "chain_choose", "chain_choose_words");
                paired(selectWords_code, sizeof(selectWords_code), PairOp::Select, "chain_select", "chain_select_words");
                paired(invertWords_code, sizeof(invertWords_code), PairOp::Invert, "chain_invert", "chain_invert_words");
                paired(geWords_code, sizeof(geWords_code), PairOp::Ge, "chain_ge", "chain_ge_words");
            }
            if (result) result->Release();
            if (join) join->Release();
        }
        if (src) src->Release();
        if (dst) dst->Release();
    }
    for (UINT i = 0; i < 5; ++i) {
        if (srv[i]) srv[i]->Release();
        if (uav[i]) uav[i]->Release();
        if (buf[i]) buf[i]->Release();
    }
    if (done) done->Release();
    if (part) part->Release();
    if (read) read->Release();
    if (cb) cb->Release();
}

static void packed_mips(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *back) {
    D3D11_TEXTURE2D_DESC t = {};
    back->GetDesc(&t);
    t.Width = 128;
    t.Height = 96;
    t.MipLevels = 3;
    t.ArraySize = 2;
    t.BindFlags = D3D11_BIND_RENDER_TARGET;
    t.MiscFlags = 0;
    ID3D11Texture2D *array = nullptr, *mirror = nullptr, *read = nullptr;
    static UINT seed[128*96];
    for (UINT i=0; i<128*96; ++i) seed[i] = 0xff001234u + i;
    D3D11_SUBRESOURCE_DATA init[6] = {};
    for (auto &level : init) {
        level.pSysMem = seed;
        level.SysMemPitch = 128*4;
    }
    bool ok = d->CreateTexture2D(&t,init,&array)==S_OK;
    ok &= d->CreateTexture2D(&t,nullptr,&mirror)==S_OK;
    t.Usage = D3D11_USAGE_STAGING;
    t.BindFlags = 0;
    t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    ok &= d->CreateTexture2D(&t,nullptr,&read)==S_OK;
    if (check("packed_array",ok)) {
        // Slice one feeds slice zero. Preserve its border through a partial
        // overwrite, then use the edited region to fill a smaller mip.
        D3D11_BOX patch = {26,7,0,43,18,1}, crop = {7,9,0,39,33,1};
        c->CopySubresourceRegion(array,4,0,0,0,back,0,nullptr);
        c->CopySubresourceRegion(array,1,0,0,0,array,4,nullptr);
        c->CopySubresourceRegion(array,1,12,21,0,array,4,&patch);
        c->CopySubresourceRegion(array,5,0,0,0,array,1,&crop);
        check("packed_copies",d->GetDeviceRemovedReason()==S_OK);
        c->CopyResource(mirror,array);
        // Patch just the clone, then overwrite another entire level.
        D3D11_BOX red = {0,0,0,9,7,1};
        c->CopySubresourceRegion(mirror,1,40,3,0,mirror,4,&red);
        c->CopySubresourceRegion(mirror,4,0,0,0,array,1,nullptr);
        check("packed_clone",d->GetDeviceRemovedReason()==S_OK);
        c->CopyResource(read,array);
        const UINT levels[] = {4,1,5};
        for (UINT level : levels) {
            D3D11_MAPPED_SUBRESOURCE m = {};
            if (c->Map(read,level,D3D11_MAP_READ,0,&m)!=S_OK) {
                ok = false;
                continue;
            }
            UINT w = level==5 ? 32 : 64, h = level==5 ? 24 : 48;
            for (UINT y=0; y<h; ++y) {
                auto row = (UINT *)((BYTE *)m.pData+y*m.RowPitch);
                for (UINT x=0; x<w; ++x) {
                    UINT u = level==5 ? x+7 : x, v = level==5 ? y+9 : y;
                    if (level!=4 && u>=12 && u<29 && v>=21 && v<32) u += 14;
                    ok &= row[x]==(u<32 ? 0xffff0000u : 0xff00ff00u);
                }
            }
            c->Unmap(read,level);
        }
        check("packed_mips",ok);
        c->CopyResource(read,mirror);
        bool match = true;
        for (UINT level=0; level<6; ++level) {
            D3D11_MAPPED_SUBRESOURCE m = {};
            if (c->Map(read,level,D3D11_MAP_READ,0,&m)!=S_OK) {
                match = false;
                continue;
            }
            UINT w = 128 >> (level%3), h = 96 >> (level%3);
            for (UINT y=0; y<h; ++y) {
                auto row = (UINT *)((BYTE *)m.pData+y*m.RowPitch);
                for (UINT x=0; x<w; ++x) {
                    UINT value = seed[y*128+x];
                    if (level==1 || level==4 || level==5) {
                        UINT u = level==5 ? x+7 : x, v = level==5 ? y+9 : y;
                        if (u>=12 && u<29 && v>=21 && v<32) u += 14;
                        if (level==1 && x>=40 && x<49 && y>=3 && y<10) u = 0;
                        value = u<32 ? 0xffff0000u : 0xff00ff00u;
                    }
                    match &= row[x]==value;
                }
            }
            c->Unmap(read,level);
        }
        check("packed_clone_pixels",match);
    }
    if (read) read->Release();
    if (mirror) mirror->Release();
    if (array) array->Release();
}

// Two raw dispatches followed by IA vertex fetch. Present before any
// CPU access. Draw again for deterministic staging verification because
// a discard swap chain need not preserve its back buffer after Present.
static void packed_draw(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain, bool textured) {
    constexpr UINT n = 16384;
    static UINT input[n];
    for (UINT i = 0; i < n; ++i)
        input[i] = (i < 6 ? 0xff0000ffu : i < 12 ? 0xff00ff00u : i*0x1234567u) - 2;
    // Float2 UVs start one word into the compute result. Sample
    // opposite off-diagonal texels so swapping S and T changes both.
    if (textured) {
        for (UINT i = 0; i < 18; ++i) {
            input[1+i*2] = (i < 6 ? 0x3e800000u : 0x3f400000u) - 2;
            input[2+i*2] = (i < 6 ? 0x3f400000u : 0x3e800000u) - 2;
            // Reverse the halves when sampling the rendered image.
            input[64+i*2] = (i < 6 ? 0x3f400000u : 0x3e800000u) - 2;
            input[65+i*2] = 0x3f000000u - 2;
        }
    }
    // Different W values exercise perspective division. The two final
    // triangles would overwrite visible pixels without culling and Z clipping.
    static const float points[32][4] = {
        {-2,2,0,2},{0,1,0,1},{0,-1,0,1}, {0,0,0,1},{0,0,0,1},{-1,-1,0,1},
        {0,1,0,1},{1,1,0,1},{1,-1,0,1}, {0,0,0,1},{0,0,0,1},{0,-1,0,1},
        {-1,1,0,1},{0,-1,0,1},{0,1,0,1},
        {0,1,-0.5f,1},{1,1,-0.5f,1},{1,-1,-0.5f,1}
    };
    constexpr UINT words = sizeof(points) / sizeof(UINT);
    UINT positions[words];
    for (UINT i = 0; i < words; ++i) {
        UINT bits;
        memcpy(&bits, &points[i/4][i%4], sizeof(bits));
        positions[i] = bits - 1;
    }
    // Start on the high half of the first word. The duplicate indices
    // are necessary because positions 3, 4, 9 and 10 are unused.
    static const UINT16 order[128] = {
        0xffff, 0,1,2,0,2,5, 6,7,8,6,8,11, 12,13,14,15,16,17
    };
    UINT indices[64];
    for (UINT i = 0; i < 64; ++i)
        indices[i] = (order[i*2] | UINT(order[i*2+1]) << 16) - 1;
    // Give each IA view a different byte origin. The textured pass
    // uses a narrow copy while the packed pass keeps the full resource.
    ID3D11Buffer *views[3] = {};
    constexpr UINT starts[] = {4, 12, 8}, sizes[] = {18*16, 100*4, 10*4};
    if (textured) {
        auto shift = [](volatile UINT *data, UINT size, UINT start) {
            for (UINT i = size / 4; i-- > 0;) data[i + start / 4] = data[i];
        };
        shift(positions, sizes[0], starts[0]);
        shift(input, sizes[1], starts[1]);
        shift(indices, sizes[2], starts[2]);
    }
    ID3D11Buffer *buffers[6] = {}, *read = nullptr, *readPositions = nullptr, *readIndices = nullptr;
    ID3D11ShaderResourceView *srv[6] = {};
    ID3D11UnorderedAccessView *uav[6] = {};
    ID3D11ComputeShader *cs = nullptr;
    ID3D11VertexShader *vs = nullptr;
    ID3D11PixelShader *ps = nullptr;
    ID3D11InputLayout *layout = nullptr;
    ID3D11RenderTargetView *rt = nullptr;
    ID3D11Texture2D *back = nullptr, *pixels = nullptr;
    ID3D11Texture2D *image = nullptr;
    ID3D11Texture2D *pass = nullptr;
    ID3D11RenderTargetView *passTarget = nullptr;
    ID3D11ShaderResourceView *passView = nullptr;
    ID3D11ShaderResourceView *view = nullptr;
    ID3D11SamplerState *sampler = nullptr;
    D3D11_INPUT_ELEMENT_DESC elements[] = {
        {"POSITION",0,DXGI_FORMAT_R32G32B32A32_FLOAT,0,0,D3D11_INPUT_PER_VERTEX_DATA,0},
        {"COLOR",0,textured ? DXGI_FORMAT_R32G32_FLOAT : DXGI_FORMAT_R8G8B8A8_UNORM,1,0,D3D11_INPUT_PER_VERTEX_DATA,0}
    };
    bool ok = chain->GetBuffer(0,IID_PPV_ARGS(&back)) == S_OK && back &&
        d->CreateRenderTargetView(back,nullptr,&rt) == S_OK && rt &&
        d->CreateComputeShader(packedRaw_code,sizeof(packedRaw_code),nullptr,&cs) == S_OK && cs &&
        d->CreateVertexShader(packedVertex_code,sizeof(packedVertex_code),nullptr,&vs) == S_OK && vs &&
        d->CreatePixelShader(textured ? rgbSample40_code : r32Color40_code,
            textured ? sizeof(rgbSample40_code) : sizeof(r32Color40_code),nullptr,&ps) == S_OK && ps &&
        d->CreateInputLayout(elements,2,packedVertex_code,sizeof(packedVertex_code),&layout) == S_OK && layout;
    D3D11_TEXTURE2D_DESC t = {64,48,1,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},
                            D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ok &= d->CreateTexture2D(&t,nullptr,&pixels) == S_OK && pixels;
    if (textured) {
        const UINT texels[] = {0xff000000,0xffff00ff,0xffffff00,0xffffffff};
        D3D11_SUBRESOURCE_DATA data = {texels,8};
        D3D11_TEXTURE2D_DESC desc = {2,2,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},
            D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
        D3D11_SAMPLER_DESC point = {D3D11_FILTER_MIN_MAG_MIP_POINT,D3D11_TEXTURE_ADDRESS_CLAMP,
            D3D11_TEXTURE_ADDRESS_CLAMP,D3D11_TEXTURE_ADDRESS_CLAMP,0,1,D3D11_COMPARISON_NEVER};
        ok &= d->CreateTexture2D(&desc,&data,&image) == S_OK && image &&
            d->CreateShaderResourceView(image,nullptr,&view) == S_OK && view &&
            d->CreateSamplerState(&point,&sampler) == S_OK && sampler;
        D3D11_TEXTURE2D_DESC intermediate = t;
        intermediate.Usage = D3D11_USAGE_DEFAULT;
        intermediate.CPUAccessFlags = 0;
        intermediate.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
        ok &= d->CreateTexture2D(&intermediate,nullptr,&pass) == S_OK && pass &&
            d->CreateRenderTargetView(pass,nullptr,&passTarget) == S_OK && passTarget &&
            d->CreateShaderResourceView(pass,nullptr,&passView) == S_OK && passView;
    }
    D3D11_BUFFER_DESC b = {sizeof(input),D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE |
        D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_VERTEX_BUFFER,0,D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS};
    D3D11_SUBRESOURCE_DATA init = {input};
    D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_R32_TYPELESS,D3D11_SRV_DIMENSION_BUFFEREX};
    s.BufferEx = {0,n,D3D11_BUFFEREX_SRV_FLAG_RAW};
    D3D11_UNORDERED_ACCESS_VIEW_DESC u = {DXGI_FORMAT_R32_TYPELESS,D3D11_UAV_DIMENSION_BUFFER};
    u.Buffer = {0,n,D3D11_BUFFER_UAV_FLAG_RAW};
    for (UINT i = 0; i < 6; ++i) {
        if (i == 2) {
            b.ByteWidth = sizeof(positions);
            init.pSysMem = positions;
            s.BufferEx.NumElements = u.Buffer.NumElements = words;
        }
        if (i == 4) {
            b.ByteWidth = sizeof(indices);
            b.BindFlags = D3D11_BIND_INDEX_BUFFER | D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS;
            init.pSysMem = indices;
            s.BufferEx.NumElements = u.Buffer.NumElements = 64;
        }
        ok &= d->CreateBuffer(&b,(i & 1) ? nullptr : &init,&buffers[i]) == S_OK && buffers[i] &&
            d->CreateShaderResourceView(buffers[i],&s,&srv[i]) == S_OK && srv[i] &&
            d->CreateUnorderedAccessView(buffers[i],&u,&uav[i]) == S_OK && uav[i];
    }
    if (textured) {
        for (UINT i = 0; i < 3; ++i) {
            b = {sizes[i], D3D11_USAGE_DEFAULT,
                UINT(i == 2 ? D3D11_BIND_INDEX_BUFFER : D3D11_BIND_VERTEX_BUFFER)};
            ok &= d->CreateBuffer(&b, nullptr, &views[i]) == S_OK && views[i];
        }
    }
    b = {sizeof(input),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ok &= d->CreateBuffer(&b,nullptr,&read) == S_OK && read;
    b.ByteWidth = sizeof(positions);
    ok &= d->CreateBuffer(&b,nullptr,&readPositions) == S_OK && readPositions;
    b.ByteWidth = sizeof(indices);
    ok &= d->CreateBuffer(&b,nullptr,&readIndices) == S_OK && readIndices;
    D3D11_QUERY_DESC event = {D3D11_QUERY_EVENT};
    ID3D11Query *done = nullptr;
    ok &= d->CreateQuery(&event,&done) == S_OK && done;
    if (check(textured ? "uv_resources" : "packed_resources",ok)) {
        c->ClearState();
        for (UINT i = 0; i < 2; ++i) {
            c->CSSetShader(cs,nullptr,0);
            c->CSSetShaderResources(0,1,&srv[i]);
            c->CSSetUnorderedAccessViews(0,1,&uav[1-i],nullptr);
            c->Dispatch(n/64,1,1);
            c->ClearState();
        }
        c->CSSetShader(cs,nullptr,0);
        c->CSSetShaderResources(0,1,&srv[2]);
        c->CSSetUnorderedAccessViews(0,1,&uav[3],nullptr);
        c->Dispatch(words/64,1,1);
        c->ClearState();
        c->CSSetShader(cs,nullptr,0);
        c->CSSetShaderResources(0,1,&srv[4]);
        c->CSSetUnorderedAccessViews(0,1,&uav[5],nullptr);
        c->Dispatch(1,1,1);
        c->ClearState();
        ID3D11Buffer *streams[] = {buffers[3], buffers[0], buffers[5]};
        if (textured) {
            for (UINT i = 0; i < 3; ++i) {
                D3D11_BOX box = {starts[i], 0, 0, starts[i] + sizes[i], 1, 1};
                c->CopySubresourceRegion(views[i], 0, 0, 0, 0, streams[i], 0, &box);
                streams[i] = views[i];
            }
        }
        UINT strides[] = {16,textured ? 8u : 4u}, offsets[] = {0,textured ? 4u : 0u};
        D3D11_VIEWPORT vp = {0,0,64,48,0,1};
        c->IASetInputLayout(layout);
        c->IASetVertexBuffers(0,2,streams,strides,offsets);
        c->IASetIndexBuffer(streams[2], DXGI_FORMAT_R16_UINT, 2);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c->VSSetShader(vs,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        if (textured) {
            c->PSSetShaderResources(0,1,&view);
            c->PSSetSamplers(0,1,&sampler);
        }
        c->RSSetViewports(1,&vp);
        const float black[] = {0,0,0,1};
        if (textured) {
            c->OMSetRenderTargets(1,&passTarget,nullptr);
            c->ClearRenderTargetView(passTarget,black);
            c->DrawIndexed(6,0,0);
            c->DrawIndexed(12,6,0);
        }
        c->OMSetRenderTargets(1,&rt,nullptr);
        if (textured) {
            c->PSSetShaderResources(0,1,&passView);
            offsets[1] = 256;
            c->IASetVertexBuffers(0,2,streams,strides,offsets);
        }
        c->ClearRenderTargetView(rt,black);
        c->DrawIndexed(6,0,0);
        c->DrawIndexed(12,6,0);
        c->Draw(3,12);
        // An event must submit prior draws while retaining the render
        // target for direct presentation. No pixel consumer intervenes.
        c->End(done);
        check(textured ? "uv_test_present" : "packed_test_present",
              test_present(chain, textured ? 4 : 0));
        check(textured ? "uv_stream_present" : "packed_present",present_frame(chain));
        BOOL complete = FALSE;
        check(textured ? "uv_event" : "packed_event",
              queries::wait(c,done,&complete,sizeof(complete)) && complete == TRUE);
        if (!textured) {
            bool rotated = chain->ResizeBuffers(1,64,48,DXGI_FORMAT_UNKNOWN,0)==DXGI_ERROR_INVALID_CALL;
            for (UINT frame=1; frame<4; ++frame) {
                c->ClearRenderTargetView(rt,black);
                c->DrawIndexed(6,0,0);
                c->DrawIndexed(12,6,0);
                c->Draw(3,12);
                rotated &= test_present(chain, frame);
                rotated &= present_frame(chain);
                rotated &= present_count(chain, frame + 1);
                ID3D11Texture2D *current = nullptr;
                rotated &= chain->GetBuffer(0,IID_PPV_ARGS(&current))==S_OK && current==back;
                if (current) current->Release();
            }
            check("packed_rotation",rotated);
        }
        c->ClearRenderTargetView(rt,black);
        c->DrawIndexed(6,0,0);
        c->DrawIndexed(12,6,0);
        c->Draw(3,12);
        if (!textured) packed_mips(d,c,back);
        c->CopyResource(pixels,back);
        D3D11_MAPPED_SUBRESOURCE m = {};
        bool match = c->Map(pixels,0,D3D11_MAP_READ,0,&m)==S_OK;
        if (match) {
            for (UINT y=0; y<48; ++y) {
                auto row = (UINT *)((BYTE *)m.pData+y*m.RowPitch);
                for (UINT x=0; x<64; ++x) {
                    UINT expected = textured ? (x<32 ? 0xffff00ffu : 0xff00ffffu)
                                             : (x<32 ? 0xffff0000u : 0xff00ff00u);
                    match &= row[x]==expected;
                }
            }
            c->Unmap(pixels,0);
        }
        check(textured ? "uv_pixels" : "packed_pixels",match);
        c->ClearState();
        if (textured) {
            c->CopyResource(pixels,pass);
            match = c->Map(pixels,0,D3D11_MAP_READ,0,&m)==S_OK;
            if (match) {
                for (UINT y=0; y<48; ++y) {
                    auto row = (UINT *)((BYTE *)m.pData+y*m.RowPitch);
                    for (UINT x=0; x<64; ++x)
                        match &= row[x]==(x<32 ? 0xff00ffffu : 0xffff00ffu);
                }
                c->Unmap(pixels,0);
            }
            check("uv_source_pixels",match);
        }
        c->CopyResource(read,buffers[0]);
        match = c->Map(read,0,D3D11_MAP_READ,0,&m)==S_OK;
        if (match) {
            for (UINT i=0; i<n; ++i) match &= ((UINT *)m.pData)[i]==input[i]+2;
            c->Unmap(read,0);
        }
        check(textured ? "uv_words" : "packed_words",match);
        c->CopyResource(readPositions,buffers[3]);
        match = c->Map(readPositions,0,D3D11_MAP_READ,0,&m) == S_OK;
        if (match) {
            for (UINT i = 0; i < words; ++i) match &= ((UINT *)m.pData)[i] == positions[i]+1;
            c->Unmap(readPositions,0);
        }
        check(textured ? "uv_positions" : "packed_positions",match);
        c->CopyResource(readIndices,buffers[5]);
        match = c->Map(readIndices,0,D3D11_MAP_READ,0,&m) == S_OK;
        if (match) {
            for (UINT i = 0; i < 64; ++i) match &= ((UINT *)m.pData)[i] == indices[i]+1;
            c->Unmap(readIndices,0);
        }
        check(textured ? "uv_indices" : "packed_indices",match);
    }
    for (auto v : views) if (v) v->Release();
    for (UINT i=0; i<6; ++i) {
        if (srv[i]) srv[i]->Release();
        if (uav[i]) uav[i]->Release();
        if (buffers[i]) buffers[i]->Release();
    }
    if (done) done->Release();
    if (read) read->Release();
    if (pixels) pixels->Release();
    if (back) back->Release();
    if (rt) rt->Release();
    if (readIndices) readIndices->Release();
    if (passView) passView->Release();
    if (passTarget) passTarget->Release();
    if (pass) pass->Release();
    if (sampler) sampler->Release();
    if (view) view->Release();
    if (image) image->Release();
    if (readPositions) readPositions->Release();
    if (cs) cs->Release();
    if (vs) vs->Release();
    if (ps) ps->Release();
    if (layout) layout->Release();
}

static void compute_test(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS caps = {};
    check("compute_size", d->CheckFeatureSupport(D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, &caps, 3) == E_INVALIDARG);
    check("compute_query", d->CheckFeatureSupport(D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, &caps, sizeof(caps)) == S_OK);
    report("compute_advertised", caps.ComputeShaders_Plus_RawAndStructuredBuffers_Via_Shader_4_x != FALSE);
    ID3D11ComputeShader *cs = nullptr;
    check("cs_stage", d->CreateComputeShader(pixel_code, sizeof(pixel_code), nullptr, &cs) == E_INVALIDARG && !cs);
    check("cs_validate", d->CreateComputeShader(compute_code, sizeof(compute_code), nullptr, nullptr) == S_FALSE);
    if (!check("cs_create", d->CreateComputeShader(compute_code, sizeof(compute_code), nullptr, &cs) == S_OK && cs)) return;

    compute_chain(d, c, cs);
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
