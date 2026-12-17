// Sample a two-level view from VS t11 with s15, retaining the ID grid's
// index stream and half-red pixel tint. Coordinates lie on texel boundaries.
namespace filtered {
constexpr UINT slot = D3D11_COMMONSHADER_SAMPLER_SLOT_COUNT - 1;

static UINT channel(UINT mip, UINT x, UINT y, UINT c) {
    if (mip == 0) return c == 0 ? 32+24*x : c == 1 ? 32+48*y : 32+24*(x^y);
    return c == 0 ? 224-48*x : c == 1 ? 224-64*y : 224-48*(x^y);
}

enum Mode { Empty, Point, Bilinear, Trilinear, MirrorBorder, Dimensions, Array };
static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   Mode mode, UINT mip, bool wrap) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    // At level zero each coordinate straddles two samples. At level
    // one odd coordinates land on a center, so both taps coincide.
    auto sample = [&](UINT level, UINT x, UINT y, UINT ch) {
        UINT w = 8>>level, h = 4>>level;
        UINT right = x>>level, bottom = y>>level;
        if (mode == Point || mode == MirrorBorder) return channel(level, right, bottom, ch);
        UINT left = level && (x&1) ? right : right ? right-1 : wrap ? w-1 : 0;
        UINT top = level && (y&1) ? bottom : bottom ? bottom-1 : wrap ? h-1 : 0;
        return (channel(level,left,top,ch) + channel(level,right,top,ch)
              + channel(level,left,bottom,ch) + channel(level,right,bottom,ch))/4;
    };
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xff000000;
            if (y >= 8 && y < 40 && x%8-1 < 6 && y%8-1 < 6) {
                UINT col = x/8, line = (y-8)/8;
                if (wrap) {
                    col = (col+7)%8;
                    line = (line+1)%4;
                }
                if (mode == MirrorBorder) {
                    col = 7-col;
                    ++line;
                }
                if (mode == MirrorBorder && line == 4) expected = 0x7f642898;
                else if (mode == Empty) expected = 0;
                else if (mode == Array) {
                    UINT pixel = array2d::color(line+1,1,col,0);
                    expected = line < 3 ? (pixel & 0xff00ffff) | ((pixel & 0xfe0000)>>1) : 0;
                }
                else if (mode == Dimensions) {
                    // The view exposes 8x4 and 4x2. The last two rows query absent levels.
                    UINT extent = line < 2 ? (96u>>line)<<16 | (192u>>line)<<8 : 0;
                    expected |= extent | 128;
                }
                else for (UINT ch = 0; ch < 3; ++ch) {
                    UINT value = sample(mip, col, line, ch);
                    if (mode == Trilinear) value = (value+sample(1,col,line,ch))/2;
                    if (ch == 0) value /= 2;
                    expected |= value << (16-8*ch);
                }
            }
            if (row[x] != expected) ok = false;
        }
    }
    c->Unmap(read, 0);
    return ok;
}

static bool bound(ID3D11DeviceContext *c, ID3D11SamplerState *a, ID3D11SamplerState *b) {
    ID3D11SamplerState *got[2] = {};
    c->VSGetSamplers(slot-1, 2, got);
    bool ok = got[0] == a && got[1] == b;
    for (auto *s : got) if (s) s->Release();
    return ok;
}

static bool run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    ID3D11VertexShader *vs = nullptr;
    if (!check("filtered_shader", d->CreateVertexShader(filtered_code, sizeof(filtered_code), nullptr, &vs) == S_OK && vs))
        return false;
    static UINT data[3][8][16];
    D3D11_SUBRESOURCE_DATA levels[3] = {};
    for (UINT i = 0; i < 3; ++i) {
        levels[i] = {data[i], sizeof(data[i][0])};
        if (!i) continue; // Black guard level outside the view.
        for (UINT y = 0; y < (8u>>i); ++y) {
            for (UINT x = 0; x < (16u>>i); ++x) {
                data[i][y][x] = 0xff000000 | channel(i-1,x,y,0)<<16
                              | channel(i-1,x,y,1)<<8 | channel(i-1,x,y,2);
            }
        }
    }
    ID3D11Texture2D *texture = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    D3D11_TEXTURE2D_DESC t = {16,8,3,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             D3D11_BIND_SHADER_RESOURCE};
    if (check("filtered_texture", d->CreateTexture2D(&t, levels, &texture) == S_OK && texture)) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {t.Format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D = {1,2};
        check("filtered_view", d->CreateShaderResourceView(texture, &s, &srv) == S_OK && srv);
        texture->Release();
    }
    float params[4] = {};
    auto cb = make_buffer(d, params, sizeof(params), D3D11_BIND_CONSTANT_BUFFER);
    ID3D11SamplerState *point = nullptr, *linear = nullptr, *tri = nullptr, *wrap = nullptr;
    ID3D11SamplerState *low = nullptr, *high = nullptr, *biased = nullptr;
    auto create = [&](D3D11_FILTER filter, ID3D11SamplerState **out, float minLevel = 0,
                      float maxLevel = 8, float bias = 0, bool repeat = false) {
        D3D11_SAMPLER_DESC s = {};
        s.Filter = filter;
        s.AddressU = s.AddressV = s.AddressW = repeat ? D3D11_TEXTURE_ADDRESS_WRAP : D3D11_TEXTURE_ADDRESS_CLAMP;
        s.MaxAnisotropy = 1;
        s.ComparisonFunc = D3D11_COMPARISON_NEVER;
        s.MinLOD = minLevel;
        s.MaxLOD = maxLevel;
        s.MipLODBias = bias;
        return d->CreateSamplerState(&s, out) == S_OK && *out;
    };
    constexpr auto smooth = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    bool ready = check("filtered_ready", srv && cb &&
        create(D3D11_FILTER_MIN_MAG_MIP_POINT, &point) &&
        create(D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT, &linear) &&
        create(smooth, &tri) && create(smooth, &wrap, 0, 8, 0, true) &&
        create(smooth, &low, 1) && create(smooth, &high, 0, 0) && create(smooth, &biased, 0, 8, 1));
    if (ready) {
        static const float black[] = {0,0,0,1};
        c->VSSetShader(vs, nullptr, 0);
        c->VSSetConstantBuffers(0, 1, &cb);
        ID3D11SamplerState *pair[] = {linear, point};
        c->VSSetSamplers(slot-1, 2, pair);
        check("filtered_bind", bound(c, linear, point));
        auto draw = [&](ID3D11SamplerState *state, float lod, Mode mode, UINT mip, bool repeat = false) {
            c->VSSetSamplers(slot, 1, &state);
            params[0] = repeat ? -.125f : 0;
            params[1] = repeat ? .25f : 0;
            params[3] = lod;
            c->UpdateSubresource(cb, 0, nullptr, params, 0, 0);
            c->ClearRenderTargetView(view, black);
            c->DrawIndexedInstanced(6, 32, 1, -3, 5);
            return pixels(c, dst, back, mode, mip, repeat);
        };
        check("filtered_null", draw(point, 0, Empty, 0));
        c->VSSetShaderResources(11, 1, &srv);
        check("filtered_point", draw(point, .25f, Point, 0));
        check("filtered_nearest", draw(point, .75f, Point, 1));
        check("filtered_linear", draw(linear, .25f, Bilinear, 0));
        check("filtered_trilinear", draw(tri, .5f, Trilinear, 0));
        check("filtered_partial", bound(c, linear, tri));
        check("filtered_view_end", draw(tri, 6, Bilinear, 1));
        check("filtered_negative", draw(tri, -1, Bilinear, 0));
        check("filtered_min", draw(low, 0, Bilinear, 1));
        check("filtered_max", draw(high, 1, Bilinear, 0));
        check("filtered_bias", draw(biased, 0, Bilinear, 1));
        check("filtered_default", draw(nullptr, .5f, Trilinear, 0));
        check("filtered_unbind", bound(c, linear, nullptr));
        ID3D11SamplerState *split = nullptr;
        if (check("mm_vs_state", create(D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT, &split))) {
            check("mm_vs_mag", draw(split, 0, Point, 0));
            check("mm_vs_min", draw(split, .25f, Bilinear, 0));
            split->Release();
        }
        D3D11_SAMPLER_DESC mixed = {};
        point->GetDesc(&mixed);
        mixed.AddressU = D3D11_TEXTURE_ADDRESS_MIRROR;
        mixed.AddressV = D3D11_TEXTURE_ADDRESS_BORDER;
        mixed.BorderColor[0] = 200.f/255;
        mixed.BorderColor[1] = 40.f/255;
        mixed.BorderColor[2] = 152.f/255;
        mixed.BorderColor[3] = 127.f/255;
        ID3D11SamplerState *address = nullptr;
        if (check("address_vs_state", d->CreateSamplerState(&mixed,&address) == S_OK && address)) {
            c->VSSetSamplers(slot,1,&address);
            address->Release();
            const float uv[] = {-15.f/16,3.f/8,0,0};
            c->UpdateSubresource(cb,0,nullptr,uv,0,0);
            c->ClearRenderTargetView(view,black);
            c->DrawIndexedInstanced(6,32,1,-3,5);
            check("address_vs_pixels", pixels(c,dst,back,MirrorBorder,0,false));
        }
        c->PSSetSamplers(slot, 1, &point);
        check("filtered_wrap", draw(wrap, .5f, Trilinear, 0, true));
        ID3D11SamplerState *other = nullptr;
        c->PSGetSamplers(slot, 1, &other);
        check("filtered_independent", other == point);
        if (other) other->Release();
        wrap->Release();
        check("filtered_pinned", bound(c, linear, wrap));
        wrap = nullptr;
        if (check("filtered_present", present_frame(chain))) Sleep(1500);
        ID3D11VertexShader *grid = nullptr;
        if (check("dim_vs", d->CreateVertexShader(dimensionGrid_code,sizeof(dimensionGrid_code),
                                                  nullptr,&grid) == S_OK && grid)) {
            c->VSSetShader(grid,nullptr,0);
            grid->Release();
            c->ClearRenderTargetView(view,black);
            c->DrawIndexedInstanced(6,32,1,-3,5);
            check("dim_grid", pixels(c,dst,back,Dimensions,0,false));
            if (check("dimensions_present", present_frame(chain))) Sleep(1500);
            c->VSSetShader(vs,nullptr,0);
        }
        auto image = array2d::make(d);
        ID3D11ShaderResourceView *layers = nullptr;
        ID3D11VertexShader *array = nullptr;
        if (check("array_vs", image && array2d::view(d,image,{1,2,1,3},&layers) == S_OK && layers
                  && d->CreateVertexShader(arrayGrid_code,sizeof(arrayGrid_code),nullptr,&array) == S_OK && array)) {
            c->VSSetShaderResources(13,1,&layers);
            c->VSSetShader(array,nullptr,0);
            c->ClearRenderTargetView(view,black);
            c->DrawIndexedInstanced(6,32,1,-3,5);
            check("array_grid", pixels(c,dst,back,Array,0,false));
            c->VSSetShader(vs,nullptr,0);
            ID3D11ShaderResourceView *empty = nullptr;
            c->VSSetShaderResources(13,1,&empty);
        }
        if (array) array->Release();
        if (layers) layers->Release();
        if (image) image->Release();
        ID3D11ShaderResourceView *none = nullptr;
        c->VSSetShaderResources(11, 1, &none);
    }
    if (cb) cb->Release();
    if (srv) srv->Release();
    if (point) point->Release();
    if (linear) linear->Release();
    if (tri) tri->Release();
    if (wrap) wrap->Release();
    if (low) low->Release();
    if (high) high->Release();
    if (biased) biased->Release();
    vs->Release();
    return ready;
}
}
