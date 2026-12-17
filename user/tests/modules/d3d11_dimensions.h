// Included inside offsets. Query an odd-sized, uninitialized resource.
// The middle view hides one mip at each end of the chain.
namespace dimensions {
template<class Draw>
static void run(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11ShaderResourceView *previous,
                ID3D11SamplerState *wrap, Draw &draw) {
    ID3D11PixelShader *query = nullptr, *first = nullptr, *step = nullptr;
    auto create = [&](const BYTE *code, SIZE_T length, ID3D11PixelShader **out) {
        return d->CreatePixelShader(code,length,nullptr,out) == S_OK && *out;
    };
    bool ok = check("dim_uint", create(dimensions_code,sizeof(dimensions_code),&query));
    ok &= check("dim_float", create(firstSize_code,sizeof(firstSize_code),&first));
    ok &= check("dim_texel", create(texelSize_code,sizeof(texelSize_code),&step));
    D3D11_TEXTURE2D_DESC t = {17,5,5,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture2D *texture = nullptr;
    ID3D11ShaderResourceView *full = nullptr, *middle = nullptr;
    if (check("dim_texture", d->CreateTexture2D(&t,nullptr,&texture) == S_OK && texture)) {
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {t.Format,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D = {1,3};
        check("dim_full", d->CreateShaderResourceView(texture,nullptr,&full) == S_OK && full);
        check("dim_middle", d->CreateShaderResourceView(texture,&s,&middle) == S_OK && middle);
        texture->Release();
    }
    if (ok && full && middle) {
        auto size = [&](UINT mip, UINT w, UINT h, UINT levels) {
            struct { UINT level; float red, green, blue; } params = {mip,12.f/255,40.f/255,44.f/255};
            static_assert(sizeof(params) == 16);
            UINT expected = (44*levels)<<24 | (12*w)<<16 | (40*h)<<8 | (44*levels);
            return draw(query,nullptr,&params,Constant,expected);
        };
        c->PSSetShaderResources(127,1,&full);
        check("dim_top", size(0,17,5,5));
        check("dim_odd", size(1,8,2,5));
        check("dim_flat", size(3,2,1,5));
        check("dim_last", size(4,1,1,5));
        check("dim_end", size(5,0,0,5));
        check("dim_large", size(~0u,0,0,5));
        const float factors[] = {32.f/255,10.f/255,24.f/255,12.f/255};
        check("dim_default", draw(first,nullptr,factors,Constant,0xcca0aa78));
        c->PSSetShaderResources(127,1,&middle);
        middle->Release();
        middle = nullptr;
        check("dim_relative", size(0,8,2,3));
        check("dim_tail", size(2,2,1,3));
        check("dim_hidden", size(3,0,0,3));
        check("dim_default_view", draw(first,nullptr,factors,Constant,0x60405030));
        const float scale[] = {512.f/255,256.f/255,64.f/255,1024.f/255};
        check("dim_uv_step", draw(step,nullptr,scale,Constant,0x80408020));
        ID3D11ShaderResourceView *none = nullptr;
        c->PSSetShaderResources(127,1,&none);
        check("dim_null", size(0,0,0,0));
        check("dim_null_float", draw(first,nullptr,factors,Constant,0));
        c->PSSetShaderResources(127,1,&previous);
    }
    // Advance exactly one texel in each axis without passing the size to the shader.
    ID3D11PixelShader *neighbor = nullptr;
    if (check("dim_neighbor", create(neighbor_code,sizeof(neighbor_code),&neighbor))) {
        ID3D11Resource *pattern = nullptr;
        previous->GetResource(&pattern);
        ID3D11ShaderResourceView *coarse = nullptr;
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D = {1,1};
        const float empty[4] = {};
        check("dim_shift_fine", draw(neighbor,wrap,empty,Neighbor,0));
        if (check("dim_single", pattern && d->CreateShaderResourceView(pattern,&s,&coarse) == S_OK && coarse)) {
            c->PSSetShaderResources(127,1,&coarse);
            coarse->Release();
            check("dim_shift_coarse", draw(neighbor,wrap,empty,Neighbor,1));
            c->PSSetShaderResources(127,1,&previous);
        }
        if (pattern) pattern->Release();
        neighbor->Release();
    }
    if (middle) middle->Release();
    if (full) full->Release();
    if (query) query->Release();
    if (first) first->Release();
    if (step) step->Release();
}
}
