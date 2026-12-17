// Compare the 64x48 quad against two deliberately different mip patterns.
namespace offsets {
static UINT color(UINT level, UINT x, UINT y) {
    if (level) return 0xff000000 | (224-16*x)<<16 | (224-32*y)<<8 | (208-16*(x^y));
    return 0xff000000 | (16+8*x)<<16 | (16+16*y)<<8 | (32+8*(x^y));
}

constexpr UINT borderColor = 0x7fc82898;
enum Image { Fine, Coarse, Varying, Clamp, Repeat, Gradient, Constant, Mirror, MirrorOnce, MirrorBorder, ShrinkPoint, ShrinkLinear, Neighbor, Array };
static UINT expected(Image image, UINT x, UINT y, UINT value) {
    if (image == Constant) return value;
    if (image == Array) return array2d::color(x/16,0,x/4,y/6);
    if (image == Neighbor) {
        UINT w = 16>>value, h = 8>>value;
        return color(value,(x*w/64+1)%w,(y*h/48+1)%h);
    }
    if (image == ShrinkPoint) return color(0,2*(x%8)+1,2*(y%4)+1);
    if (image == ShrinkLinear) {
        // Average a 2x2 block of fine texels at the exact boundary.
        x %= 8;
        y %= 4;
        return 0xff000000 | (20+16*x)<<16 | (24+32*y)<<8 | (36+16*(x^y));
    }
    if (image == Mirror || image == MirrorOnce || image == MirrorBorder) {
        if (image == MirrorBorder && (y < 16 || y >= 32)) return borderColor;
        UINT u = x%16, v = y/2%8;
        if (!(x/16&1)) u = 15-u;
        if (!(y/16&1)) v = 7-v;
        if (image == MirrorOnce && x >= 32) u = 15;
        if (image == MirrorOnce && y >= 32) v = 7;
        return color(0,u,v);
    }
    if (image == Varying) {
        // log2(16/64) + 4.1 * (x+0.5)/64 crosses 0.5 inside a quad.
        UINT mip = x >= 39;
        return color(mip, (x/(4u<<mip)+8)%(16u>>mip), (y/(6u<<mip)+7)%(8u>>mip));
    }
    if (image == Clamp) return color(0, x < 36 ? x/4+7 : 15, 0);
    if (image == Repeat) return color(0, (x/4+7)%16, y/6);
    if (image == Gradient) return color(1, (x/8+5)%8, (y/12+2)%4);
    if (image == Coarse) return color(1,x/8,y/12);
    return color(0,x/4,y/6);
}

static bool pixels(ID3D11DeviceContext *c, ID3D11Texture2D *read, ID3D11Texture2D *back,
                   Image image, UINT value) {
    c->CopyResource(read, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(read, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool ok = m.RowPitch >= 256;
    for (UINT y = 0; ok && y < 48; ++y) {
        auto row = (const UINT *)((const BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x)
            if (row[x] != expected(image,x,y,value)) ok = false;
    }
    c->Unmap(read, 0);
    return ok;
}

// At UV (.25,.75) with offset (3,-2), the two bilinear footprints
// end at (7,4) and (5,1). Average their eight taps channel by channel.
static UINT trilinear() {
    UINT result = 0;
    for (UINT shift = 0; shift < 32; shift += 8) {
        UINT sum = 0;
        for (UINT i = 0; i < 4; ++i) {
            sum += (color(0,7-i%2,4-i/2)>>shift)&255;
            sum += (color(1,5-i%2,1-i/2)>>shift)&255;
        }
        result |= (sum/8)<<shift;
    }
    return result;
}

#include "d3d11_address.h"
#include "d3d11_minmag.h"
#include "d3d11_dimensions.h"

static void run(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view,
                ID3D11Buffer *pc, ID3D11SamplerState *point, ID3D11SamplerState *fixed) {
    ID3D11PixelShader *bias = nullptr, *varying = nullptr, *sample = nullptr;
    ID3D11PixelShader *level = nullptr, *grad = nullptr, *load = nullptr;
    auto create = [&](const BYTE *code, SIZE_T size, ID3D11PixelShader **out) {
        return d->CreatePixelShader(code, size, nullptr, out) == S_OK && *out;
    };
    check("offset_bias", create(biased_code, sizeof(biased_code), &bias));
    check("offset_varying", create(varyingBias_code, sizeof(varyingBias_code), &varying));
    check("offset_sample", create(offsetSample_code, sizeof(offsetSample_code), &sample));
    check("offset_level", create(offsetLevel_code, sizeof(offsetLevel_code), &level));
    check("offset_grad", create(offsetGrad_code, sizeof(offsetGrad_code), &grad));
    check("offset_load", create(offsetLoad_code, sizeof(offsetLoad_code), &load));
    static UINT fine[8][16], coarse[4][8];
    for (UINT y = 0; y < 8; ++y)
        for (UINT x = 0; x < 16; ++x) fine[y][x] = color(0,x,y);
    for (UINT y = 0; y < 4; ++y)
        for (UINT x = 0; x < 8; ++x) coarse[y][x] = color(1,x,y);
    D3D11_SUBRESOURCE_DATA levels[] = {{fine,64}, {coarse,32}};
    D3D11_TEXTURE2D_DESC t = {16,8,2,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,
                             D3D11_BIND_SHADER_RESOURCE};
    ID3D11Texture2D *texture = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    if (check("offset_texture", d->CreateTexture2D(&t,levels,&texture) == S_OK && texture)) {
        check("offset_view", d->CreateShaderResourceView(texture,nullptr,&srv) == S_OK && srv);
        texture->Release();
    }
    ID3D11SamplerState *wrap = nullptr, *add = nullptr, *smooth = nullptr;
    D3D11_SAMPLER_DESC sd = {};
    sd.ComparisonFunc = D3D11_COMPARISON_NEVER;
    sd.MaxAnisotropy = 1;
    sd.MaxLOD = 8;
    sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_WRAP;
    check("offset_wrap", d->CreateSamplerState(&sd, &wrap) == S_OK && wrap);
    sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sd.MipLODBias = 3;
    check("offset_add", d->CreateSamplerState(&sd, &add) == S_OK && add);
    sd.MipLODBias = 0;
    sd.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    check("offset_linear", d->CreateSamplerState(&sd, &smooth) == S_OK && smooth);
    if (check("offset_ready", srv && bias && varying && sample && level && grad && load && wrap && add && smooth)) {
        c->PSSetShaderResources(127, 1, &srv);
        auto draw = [&](ID3D11PixelShader *ps, ID3D11SamplerState *state, const void *params,
                        Image image, UINT value = 0) {
            static const float black[] = {0,0,0,1};
            c->PSSetShader(ps,nullptr,0);
            c->PSSetSamplers(14,1,&state);
            c->UpdateSubresource(pc,0,nullptr,params,0,0);
            c->ClearRenderTargetView(view,black);
            c->Draw(6,0);
            return pixels(c,dst,back,image,value);
        };
        float b[] = {2,0,0,0};
        check("bias_fine", draw(bias,point,b,Fine));
        b[0] = 3;
        check("bias_coarse", draw(bias,point,b,Coarse));
        check("bias_limit", draw(bias,fixed,b,Fine));
        b[0] = -.25f;
        check("bias_sum", draw(bias,add,b,Coarse));
        b[0] = -1;
        check("bias_cancel", draw(bias,add,b,Fine));
        check("offset_clamp", draw(sample,point,b,Clamp));
        check("offset_repeat", draw(sample,wrap,b,Repeat));
        float dx[] = {.125f,0,0,0};
        check("offset_gradient", draw(grad,wrap,dx,Gradient));
        float outside[] = {-.125f,1.125f,0,0};
        check("offset_before_clamp", draw(level,point,outside,Constant,color(0,1,7)));
        float uv[] = {.25f,.75f,0,.5f};
        check("offset_trilinear", draw(level,smooth,uv,Constant,trilinear()));
        UINT address[] = {5,1,0,1};
        check("offset_fetch", draw(load,point,address,Constant,color(1,2,3)));
        address[0] = 2;
        check("offset_underflow", draw(load,wrap,address,Constant,0));
        address[0] = 9;
        address[1] = 2;
        check("offset_overflow", draw(load,point,address,Constant,0));
        b[0] = 4.1f;
        check("bias_per_pixel", draw(varying,wrap,b,Varying));
        if (check("offset_present", present_frame(chain))) Sleep(1500);
        addressing::run(d, c, chain, level, srv, draw);
        minmag::run(d, c, chain, level, srv, draw);
        dimensions::run(d, c, srv, wrap, draw);
        array2d::run(d,c,chain,wrap,smooth,[&](ID3D11PixelShader *shader, ID3D11SamplerState *state,
                                              const void *params, UINT value, bool pattern = false) {
            return draw(shader,state,params,pattern ? Array : Constant,value);
        });
    }
    if (wrap) wrap->Release();
    if (add) add->Release();
    if (smooth) smooth->Release();
    if (srv) srv->Release();
    if (bias) bias->Release();
    if (varying) varying->Release();
    if (sample) sample->Release();
    if (level) level->Release();
    if (grad) grad->Release();
    if (load) load->Release();
}
}
