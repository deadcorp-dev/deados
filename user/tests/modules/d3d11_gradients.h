// Included inside combined. Keep the two-level detail view at t127.
// A new t126 supplies coordinates for a dependent texture read.
namespace gradients {
enum Pattern { Fine, Mirror, Vertical, Curved, Inset, Lookup, Coarse, Alternating };
static UINT expected(Pattern pattern, UINT x, UINT y) {
    switch (pattern) {
    case Mirror: return tile(x < 32 ? 3-x/8 : 0, y/12);
    case Vertical: return tile(x/16, y < 16 ? y/4 : 3);
    case Curved: return x < 32 ? top : tile(3,0);
    case Inset: return x && y ? tile(3,0) : 0xff000000;
    case Coarse: return tile(x/16,y/12);
    case Alternating: return (x^y)&1 ? tile(x/16,y/12) : top;
    case Lookup: return ((x/8)^(y/8))&1 ? tile(x/16,y/12) : top;
    default: return top;
    }
}

static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   Pattern pattern) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x)
            if (row[x] != expected(pattern,x,y)) ok = false;
    }
    c->Unmap(read, 0);
    return ok;
}

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view,
                ID3D11Buffer *pc, ID3D11SamplerState *point, ID3D11SamplerState *fixed) {
    ID3D11PixelShader *scaled = nullptr, *curved = nullptr, *lookup = nullptr;
    ID3D11PixelShader *directed = nullptr, *per_pixel = nullptr;
    check("uv_directed", d->CreatePixelShader(directedUV_code, sizeof(directedUV_code), nullptr, &directed) == S_OK && directed);
    check("uv_per_pixel", d->CreatePixelShader(perPixelUV_code, sizeof(perPixelUV_code), nullptr, &per_pixel) == S_OK && per_pixel);
    check("uv_scaled", d->CreatePixelShader(scaledUV_code, sizeof(scaledUV_code), nullptr, &scaled) == S_OK && scaled);
    check("uv_curved", d->CreatePixelShader(curvedUV_code, sizeof(curvedUV_code), nullptr, &curved) == S_OK && curved);
    check("uv_lookup", d->CreatePixelShader(lookupUV_code, sizeof(lookupUV_code), nullptr, &lookup) == S_OK && lookup);
    static UINT map[48][64];
    for (UINT y = 0; y < 48; ++y) {
        for (UINT x = 0; x < 64; ++x) {
            // Alternating 8x8 blocks have either zero or large gradients.
            // Vary only one axis per block, always within the same tile.
            bool busy = ((x/8)^(y/8))&1;
            UINT u = 32+64*(x/16), v = 32+64*(y/12);
            if (busy && (x/8)&1) u += 16*(x&1);
            else if (busy) v += 16*(y&1);
            // Blue supplies a different explicit gradient in adjacent pixels.
            map[y][x] = 0xff000000 | u<<16 | v<<8 | 16*((x^y)&1);
        }
    }
    ID3D11Texture2D *texture = nullptr;
    ID3D11ShaderResourceView *coords = nullptr;
    D3D11_SUBRESOURCE_DATA data = {map,256};
    D3D11_TEXTURE2D_DESC t = {64,48,1,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             D3D11_BIND_SHADER_RESOURCE};
    if (check("uv_texture", d->CreateTexture2D(&t, &data, &texture) == S_OK && texture)) {
        check("uv_view", d->CreateShaderResourceView(texture, nullptr, &coords) == S_OK && coords);
        texture->Release();
    }
    if (check("uv_ready", scaled && curved && lookup && coords)) {
        auto draw = [&](ID3D11PixelShader *shader, Pattern pattern, float sx, float sy, float u, float v) {
            const float params[] = {sx,sy,u,v};
            static const float black[] = {0,0,0,1};
            c->PSSetShader(shader, nullptr, 0);
            c->UpdateSubresource(pc, 0, nullptr, params, 0, 0);
            c->ClearRenderTargetView(view, black);
            c->Draw(6,0);
            return pixels(c,dst,back,pattern);
        };
        check("uv_flat", draw(scaled, Fine, 0,0,.5f,.5f));
        check("uv_mirror", draw(scaled, Mirror, -2,1,1,0));
        check("uv_vertical", draw(scaled, Vertical, 1,3,0,0));
        c->PSSetSamplers(14, 1, &fixed);
        check("uv_max_lod", draw(scaled, Fine, -2,1,1,0));
        c->PSSetSamplers(14, 1, &point);
        // d(u^2)/dx crosses the nearest-mip threshold at the middle
        // of the image. Clamp addressing applies after mip selection.
        check("uv_curve_transition", draw(curved, Curved, 1.13f,0,1.125f,.125f));
        D3D11_VIEWPORT vp = {1,1,63,47,0,1};
        c->RSSetViewports(1,&vp);
        check("uv_inset", draw(scaled, Inset, 2,0,1.125f,.125f));
        vp = {0,0,64,48,0,1};
        c->RSSetViewports(1,&vp);
        ID3D11ShaderResourceView *none = nullptr;
        c->PSSetShaderResources(last-1, 1, &none);
        check("uv_missing_map", draw(lookup, Fine, 0,0,0,0));
        c->PSSetShaderResources(last-1, 1, &coords);
        coords->Release();
        coords = nullptr;
        check("uv_dependent", draw(lookup, Lookup, 0,0,0,0));
        if (directed && per_pixel) {
            check("uv_ddx", draw(directed, Coarse, 2,0,0,0));
            check("uv_ddy", draw(directed, Coarse, 0,0,0,3));
            check("uv_cross", draw(directed, Fine, 0,8,8,0));
            check("uv_individual", draw(per_pixel, Alternating, 0,0,0,0));
            check("uv_restore", draw(lookup, Lookup, 0,0,0,0));
        }
        if (check("uv_present", present_frame(chain))) Sleep(1500);
    }
    if (coords) coords->Release();
    if (directed) directed->Release();
    if (per_pixel) per_pixel->Release();
    if (lookup) lookup->Release();
    if (curved) curved->Release();
    if (scaled) scaled->Release();
}
}
