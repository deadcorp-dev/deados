// Reuse the indexed grid and pixel tint, with an integer mip supplied to VS b0.
namespace texels {
static UINT color(UINT level, UINT x, UINT y) {
    UINT r = 32 + 24*(x%8) + 8*level;
    UINT g = 16 + 48*(y%4) + 9*level;
    UINT b = 224 - 24*((x^y)%8) - 11*level;
    return 0xff000000 | r<<16 | g<<8 | b;
}

enum Read { Plain, Rendered, OffsetLoad, OffsetSample };
static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   UINT level, Read mode = Plain) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xff000000;
            if (y >= 8 && y < 40 && x%8-1 < 6 && y%8-1 < 6) {
                UINT col = x/8, line = (y-8)/8;
                expected = 0;
                if (mode == OffsetLoad) {
                    --col;
                    ++line;
                } else if (mode == OffsetSample) {
                    col = 4;
                    line = 2;
                }
                bool from_draw = mode == Rendered;
                if (level < 4 && col < (16u>>level) && line < (8u>>level)) {
                    UINT value = from_draw ? color(1, col/2, line/2) : color(level, col, line);
                    UINT r = (value>>16 & 255) / (from_draw ? 4 : 2);
                    expected = (value & 0xff00ffff) | (r<<16);
                }
            }
            if (row[x] != expected) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static bool bound(ID3D11DeviceContext *c, ID3D11ShaderResourceView *a,
                  ID3D11ShaderResourceView *b, ID3D11ShaderResourceView *d) {
    ID3D11ShaderResourceView *got[3] = {};
    c->VSGetShaderResources(0, 3, got);
    bool ok = got[0] == a && got[1] == b && got[2] == d;
    for (auto *v : got) if (v) v->Release();
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    ID3D11VertexShader *vs = nullptr;
    check("texels_shader", d->CreateVertexShader(texels_code, sizeof(texels_code), nullptr, &vs) == S_OK && vs);
    UINT params[4] = {};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Texture2D *texture[2] = {};
    ID3D11ShaderResourceView *top = nullptr, *tail = nullptr, *all = nullptr, *rgba = nullptr;
    ID3D11RenderTargetView *target = nullptr;
    static UINT data[4][8][20];
    D3D11_SUBRESOURCE_DATA levels[4] = {};
    for (UINT i = 0; i < 2; ++i) {
        DXGI_FORMAT fmt = i ? DXGI_FORMAT_R8G8B8A8_UNORM : DXGI_FORMAT_B8G8R8A8_UNORM;
        D3D11_TEXTURE2D_DESC t = {16,8,4,1,fmt,{1,0},D3D11_USAGE_DEFAULT,
            D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE};
        for (UINT mip = 0; mip < 4; ++mip) {
            levels[mip] = {data[mip], sizeof(data[mip][0])};
            for (UINT y = 0; y < (8u>>mip); ++y) {
                for (UINT x = 0; x < (16u>>mip); ++x) {
                    UINT p = color(mip, x, y);
                    data[mip][y][x] = i ? (p & 0xff00ff00) | ((p & 255)<<16) | ((p>>16)&255) : p;
                }
            }
        }
        if (!check(i ? "texels_rgba" : "texels_bgra",
                   d->CreateTexture2D(&t, levels, texture+i) == S_OK && texture[i])) continue;
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {fmt,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D = {1,2};
        if (i) {
            check("texels_rgba_view", d->CreateShaderResourceView(texture[i], &s, &rgba) == S_OK && rgba);
        } else {
            check("texels_tail", d->CreateShaderResourceView(texture[i], &s, &tail) == S_OK && tail);
            s.Texture2D = {0,1};
            check("texels_top", d->CreateShaderResourceView(texture[i], &s, &top) == S_OK && top);
            check("texels_all", d->CreateShaderResourceView(texture[i], nullptr, &all) == S_OK && all);
            D3D11_RENDER_TARGET_VIEW_DESC r = {fmt,D3D11_RTV_DIMENSION_TEXTURE2D};
            r.Texture2D.MipSlice = 0;
            check("texels_target", d->CreateRenderTargetView(texture[i], &r, &target) == S_OK && target);
        }
        texture[i]->Release();
    }
    if (check("texels_ready", vs && cb && target && top && tail && all && rgba)) {
        static const float black[] = {0,0,0,1};
        c->VSSetShader(vs, nullptr, 0);
        c->VSSetConstantBuffers(0, 1, &cb);
        auto draw = [&](UINT mip, UINT expected, Read mode = Plain) {
            params[3] = mip;
            c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
            c->ClearRenderTargetView(view, black);
            c->DrawIndexedInstanced(6, 32, 1, -3, 5);
            return pixels(c, dst, back, expected, mode);
        };
        check("texels_null", draw(0, ~0u));
        ID3D11ShaderResourceView *views[] = {tail, top, all};
        c->VSSetShaderResources(0, 3, views);
        check("texels_bind", bound(c, tail, top, all));
        check("texels_relative", draw(0, 1));
        check("texels_edges", draw(1, 2));
        ID3D11VertexShader *shift = nullptr;
        if (check("offset_vs_load", d->CreateVertexShader(shiftedLoad_code, sizeof(shiftedLoad_code),
                                                         nullptr, &shift) == S_OK && shift)) {
            c->VSSetShader(shift, nullptr, 0);
            check("offset_vs_edges", draw(0, 1, OffsetLoad));
            check("offset_vs_mip", draw(1, 2, OffsetLoad));
            shift->Release();
            shift = nullptr;
        }
        if (check("offset_vs_level", d->CreateVertexShader(shiftedLevel_code, sizeof(shiftedLevel_code),
                                                          nullptr, &shift) == S_OK && shift)) {
            ID3D11ShaderResourceView *none = nullptr;
            c->VSSetShaderResources(11, 1, &tail);
            c->VSSetShader(shift, nullptr, 0);
            // Use texel centers in the 8x4 view for the default linear sampler.
            const float uv[] = {2.5f/8,3.5f/4,0,0};
            c->UpdateSubresource(cb,0,nullptr,uv,0,0);
            c->ClearRenderTargetView(view,black);
            c->DrawIndexedInstanced(6,32,1,-3,5);
            check("offset_vs_filtered", pixels(c,dst,back,1,OffsetSample));
            c->VSSetShaderResources(11, 1, &none);
            shift->Release();
        }
        c->VSSetShader(vs, nullptr, 0);
        check("texels_past_view", draw(2, ~0u));
        check("texels_negative", draw(~0u, ~0u));
        c->VSSetShaderResources(0, 1, &all);
        check("texels_deep", draw(3, 3));
        c->VSSetShaderResources(0, 1, &tail);
        c->OMSetRenderTargets(1, &target, nullptr);
        check("texels_evict", bound(c, tail, nullptr, nullptr));
        c->VSSetShaderResources(0, 3, views);
        check("texels_conflict", bound(c, tail, nullptr, nullptr));

        // Read mip 1 while rendering to mip 0 of the same texture.
        params[3] = 0;
        c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
        D3D11_VIEWPORT mip_viewport = {0,0,16,8,0,1}, original = {0,8,64,32,0,1};
        c->RSSetViewports(1, &mip_viewport);
        c->DrawIndexedInstanced(6, 32, 1, -3, 5);
        c->RSSetViewports(1, &original);
        c->OMSetRenderTargets(1, &view, nullptr);
        c->VSSetShaderResources(0, 1, &top);
        check("texels_disjoint", draw(0, 0, Rendered));
        c->VSSetShaderResources(0, 1, &rgba);
        rgba->Release();
        rgba = nullptr;
        check("texels_pinned", draw(0, 1));
        if (check("texels_present", present_frame(chain))) Sleep(1500);
        ID3D11ShaderResourceView *none = nullptr;
        c->VSSetShaderResources(0, 1, &none);
    }
    if (target) target->Release();
    if (top) top->Release();
    if (tail) tail->Release();
    if (all) all->Release();
    if (rgba) rgba->Release();
    if (cb) cb->Release();
    if (vs) vs->Release();
}
}
