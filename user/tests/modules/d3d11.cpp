// Same SDK executable per architecture on Windows and DeadOS. No CRT or shader compiler.
#include <windows.h>
#include <d3d11.h>
#include <d3d10_1.h>
#include "shaders.h"

static_assert(sizeof(D3D11_INPUT_ELEMENT_DESC) == sizeof(void *) + 24);
static_assert(offsetof(D3D11_INPUT_ELEMENT_DESC, AlignedByteOffset) == sizeof(void *) + 12);
static_assert(sizeof(D3D11_VIEWPORT) == 24);

static_assert(sizeof(D3D11_BUFFER_DESC) == 24 && sizeof(D3D11_TEXTURE2D_DESC) == 44);
static_assert(sizeof(D3D11_BOX) == 24 && sizeof(D3D11_SUBRESOURCE_DATA) == sizeof(void *) + 8);
static_assert(sizeof(D3D11_MAPPED_SUBRESOURCE) == sizeof(void *) + 8);
static_assert(sizeof(DXGI_SWAP_CHAIN_DESC) == (sizeof(void *) == 8 ? 72 : 60));
static_assert(offsetof(DXGI_SWAP_CHAIN_DESC, OutputWindow) == (sizeof(void *) == 8 ? 48 : 44));
static_assert(offsetof(DXGI_SWAP_CHAIN_DESC, Flags) == (sizeof(void *) == 8 ? 64 : 56));

static_assert(sizeof(D3D11_RENDER_TARGET_VIEW_DESC) == 20);
#ifdef _M_IX86
#pragma function(memset)
extern "C" void *memset(void *dst, int value, size_t count) {
    auto p = static_cast<volatile BYTE *>(dst);
    while (count--) *p++ = BYTE(value);
    return dst;
}
#endif
static UINT errors;

static void report(const char *name, bool ok) {
    char line[64];
    DWORD n = 0, written;
    while (*name) line[n++] = *name++;
    line[n++] = '=';
    line[n++] = ok ? '1' : '0';
    line[n++] = '\n';
    line[n] = 0;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), line, n, &written, nullptr);
    OutputDebugStringA(line);
}

static bool check(const char *name, bool ok) {
    report(name, ok);
    if (!ok) ++errors;
    return ok;
}

// Record occlusion separately so an unattended reference run can
// continue checking staging data. Guest verification requires S_OK on
// every frame and compares the visible images independently.
static bool present_frame(IDXGISwapChain *chain) {
    HRESULT hr=chain->Present(0,0);
    if (hr==S_OK) return true;
    if (hr==DXGI_STATUS_OCCLUDED) {
        report("dxgi_occluded",true);
        return true;
    }
    char label[]="dxgi_error_00000000";
    for (UINT i=0;i<8;i++) label[11+i]="0123456789abcdef"[(UINT(hr)>>(4*i))&15];
    report(label,false);
    return false;
}

static bool present_count(IDXGISwapChain *chain, UINT expected) {
    UINT n = ~0u;
    return chain->GetLastPresentCount(&n) == S_OK && n == expected;
}

static bool test_present(IDXGISwapChain *chain, UINT expected) {
    bool ok = present_count(chain, expected);
    ok &= chain->Present(0, DXGI_PRESENT_TEST) == S_OK;
    ok &= present_count(chain, expected);
    return ok;
}

static void indirect_buffers(ID3D11Device *d) {
    const bool ten = d->GetFeatureLevel() == D3D_FEATURE_LEVEL_10_0;
    D3D11_BUFFER_DESC b = {16, D3D11_USAGE_DEFAULT, 0, 0, D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS};
    auto reject = [&](const char *validate, const char *create) {
        check(validate, d->CreateBuffer(&b, nullptr, nullptr) == E_INVALIDARG);
        auto out = reinterpret_cast<ID3D11Buffer *>(d);
        HRESULT hr = d->CreateBuffer(&b, nullptr, &out);
        check(create, hr == E_INVALIDARG && !out);
        if (SUCCEEDED(hr) && out) out->Release();
    };
    reject(ten ? "indirect_validate_40" : "indirect_validate_41",
           ten ? "indirect_create_40" : "indirect_create_41");
    b.ByteWidth = 20;
    b.BindFlags = D3D11_BIND_UNORDERED_ACCESS;
    b.MiscFlags |= D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS;
    reject(ten ? "indirect_raw_validate_40" : "indirect_raw_validate_41",
           ten ? "indirect_raw_create_40" : "indirect_raw_create_41");
}

static void buffers(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_BUFFER_DESC b = {};
    b.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    ID3D11Buffer *src = nullptr, *dst = nullptr;
    check("zero_size", d->CreateBuffer(&b, nullptr, &src) == E_INVALIDARG && !src);
    b.ByteWidth = 16;
    b.Usage = D3D11_USAGE_IMMUTABLE;
    check("immutable_needs_data", d->CreateBuffer(&b, nullptr, &src) == E_INVALIDARG && !src);
    UINT data[] = {7, 11, 23, 29};
    D3D11_SUBRESOURCE_DATA initial = {data};
    check("validate_buffer", d->CreateBuffer(&b, &initial, nullptr) == S_FALSE);
    if (!check("immutable", d->CreateBuffer(&b, &initial, &src) == S_OK && src)) return;
    D3D11_BUFFER_DESC desc;
    src->GetDesc(&desc);
    D3D11_RESOURCE_DIMENSION dim;
    src->GetType(&dim);
    check("buffer_desc", dim == D3D11_RESOURCE_DIMENSION_BUFFER && desc.ByteWidth == 16 &&
          desc.BindFlags == b.BindFlags && desc.Usage == b.Usage);
    ID3D11Resource *res = nullptr;
    check("resource", src->QueryInterface(IID_PPV_ARGS(&res)) == S_OK && res == src);
    if (res) res->Release();
    ID3D11Texture2D *wrong = nullptr;
    check("wrong_interface", src->QueryInterface(IID_PPV_ARGS(&wrong)) == E_NOINTERFACE && !wrong);
    b.BindFlags = 0;
    b.Usage = D3D11_USAGE_STAGING;
    b.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    if (check("readback", d->CreateBuffer(&b, nullptr, &dst) == S_OK && dst)) {
        data[1] = 0;
        c->CopyResource(dst, src);
        D3D11_MAPPED_SUBRESOURCE map;
        if (check("map_buffer", c->Map(dst, 0, D3D11_MAP_READ, 0, &map) == S_OK && map.pData)) {
            auto p = (UINT *)map.pData;
            check("buffer_bytes", p[0] == 7 && p[1] == 11 && p[2] == 23 && p[3] == 29);
            c->Unmap(dst, 0);
        }
        ID3D11Buffer *dynamic = nullptr;
        b.BindFlags = D3D11_BIND_VERTEX_BUFFER;
        b.Usage = D3D11_USAGE_DYNAMIC;
        b.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;
        if (check("dynamic", d->CreateBuffer(&b, nullptr, &dynamic) == S_OK && dynamic)) {
            if (check("discard", c->Map(dynamic, 0, D3D11_MAP_WRITE_DISCARD, 0, &map) == S_OK && map.pData)) {
                ((UINT *)map.pData)[2] = 0x12345678;
                c->Unmap(dynamic, 0);
                D3D11_BOX box = {8, 0, 0, 12, 1, 1};
                c->CopySubresourceRegion(dst, 0, 4, 0, 0, dynamic, 0, &box);
                if (check("remap", c->Map(dst, 0, D3D11_MAP_READ, 0, &map) == S_OK && map.pData)) {
                    auto p = (UINT *)map.pData;
                    check("buffer_region", p[0] == 7 && p[1] == 0x12345678 && p[2] == 23 && p[3] == 29);
                    c->Unmap(dst, 0);
                }
            }
            dynamic->Release();
        }
        dst->Release();
    }
    src->Release();
}

static bool pixels_match(ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                         ID3D11Texture2D *back, bool tinted, UINT shift = 0, bool culled = false,
                         bool twins = false, const RECT *clip = nullptr, UINT viewport_shift = 0) {
    c->CopyResource(dst, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(dst, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool exact = m.pData && m.RowPitch >= 256;
    for (UINT y = 0; exact && y < 48; ++y) {
        auto row = (UINT *)((BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            UINT expected = 0xffff8000;
            // Clockwise right triangle from (8,8) to (40,8) and (8,40).
            // Pixel centers on the descending edge are excluded.
            UINT size = twins ? 16 : 32;
            UINT origin = twins && x >= 24 && y >= 24 ? 24 : 8;
            bool inside = !clip || (LONG(x) >= clip->left && LONG(x) < clip->right
                && LONG(y) >= clip->top && LONG(y) < clip->bottom);
            UINT sx = x + viewport_shift;
            if (inside && !culled && sx >= origin && y >= origin && sx + y + shift < 2*origin + size - 1) {
                UINT a = 2*(sx+shift-origin)+1, b = 2*(y-origin)+1;
                UINT r = tinted ? (b*255+2*size)/(4*size) : (b*255+size)/(2*size);
                UINT g = (a*255+size)/(2*size);
                UINT blue = ((2*size-a-b)*255+size)/(2*size);
                expected = 0xff000000 | (r<<16) | (g<<8) | blue;
            }
            if (row[x] != expected) exact = false;
        }
    }
    c->Unmap(dst, 0);
    return exact;
}

static ID3D11Buffer *make_buffer(ID3D11Device *d, const void *data, UINT size, UINT bind) {
    D3D11_BUFFER_DESC b = {size, D3D11_USAGE_DEFAULT, bind};
    D3D11_SUBRESOURCE_DATA init = {data};
    ID3D11Buffer *result = nullptr;
    if (d->CreateBuffer(&b, &init, &result) != S_OK) return nullptr;
    return result;
}

struct TargetChecks {
    const char *prefix;

    bool operator()(const char *name,bool ok) const {
        char label[48];
        UINT n=0;
        for (auto p=prefix;*p && n<sizeof(label)-1;++p) label[n++]=*p;
        while (*name && n<sizeof(label)-1) label[n++]=*name++;
        label[n]=0;
        return ::check(label,ok);
    }
};

// Four-column fixtures sample halfway to the next texel.
template<class Draw>
static void sampleHalfTexel(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11VertexShader *vs,
                            TargetChecks check,Draw draw,const BYTE *code=rgbSample40_code,
                            SIZE_T length=sizeof(rgbSample40_code)) {
    ID3D11VertexShader *uv=nullptr;
    ID3D11PixelShader *sample=nullptr;
    ID3D11SamplerState *sampler=nullptr;
    D3D11_SAMPLER_DESC s={D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,D3D11_TEXTURE_ADDRESS_CLAMP,
        D3D11_TEXTURE_ADDRESS_CLAMP,D3D11_TEXTURE_ADDRESS_CLAMP,0,1,D3D11_COMPARISON_NEVER};
    const float offset[]={.125f,0,0,0};
    auto cb=make_buffer(d,offset,sizeof(offset),D3D11_BIND_CONSTANT_BUFFER);
    if (check("filter",cb && d->CreateSamplerState(&s,&sampler)==S_OK && sampler &&
        d->CreateVertexShader(rgbUV40_code,sizeof(rgbUV40_code),nullptr,&uv)==S_OK && uv &&
        d->CreatePixelShader(code,length,nullptr,&sample)==S_OK && sample)) {
        c->VSSetShader(uv,nullptr,0);
        c->VSSetConstantBuffers(0,1,&cb);
        c->PSSetSamplers(0,1,&sampler);
        draw(sample);
        c->VSSetShader(vs,nullptr,0);
    }
    if (cb) cb->Release();
    if (sampler) sampler->Release();
    if (sample) sample->Release();
    if (uv) uv->Release();
}

template<class Map,class Expected>
static bool unorm16_pixels(const Map &map,UINT width,UINT height,Expected expected) {
    if (!map.pData || map.RowPitch<width*sizeof(UINT16)) return false;
    for (UINT y=0;y<height;++y) {
        auto row=(const UINT16 *)((const BYTE *)map.pData+y*map.RowPitch);
        for (UINT x=0;x<width;++x) if (row[x]!=expected(x,y)) return false;
    }
    return true;
}

#include "d3d11_raster.h"
#include "d3d11_query.h"
#include "d3d11_geometry_primitives.h"
#include "d3d11_adjacency.h"
#include "d3d11_integer_inputs.h"
#include "d3d11_vertex_formats.h"
#include "d3d11_typed_buffers.h"
#include "d3d11_varyings.h"
#include "d3d11_flat.h"
#include "d3d11_wide.h"
#include "d3d11_cbg.h"
#include "d3d11_indexed_constants.h"
#include "d3d11_immediate_constants.h"
#include "d3d11_registers.h"
#include "d3d11_primitives.h"
#include "d3d11_msaa.h"
#include "d3d11_samples.h"
#include "d3d11_centroid.h"
#include "d3d11_position.h"
#include "d3d11_facing.h"
#include "d3d11_primitive_id.h"
#include "d3d11_depth_output.h"
#include "d3d11_branch.h"
#include "d3d11_loops.h"
#include "d3d11_switch.h"
#include "d3d11_dot.h"
#include "d3d11_roots.h"
#include "d3d11_fraction.h"
#include "d3d11_compare.h"
#include "d3d11_bitwise.h"
#include "d3d11_transcendental.h"
#include "d3d11_geometry_math.h"
#include "d3d11_geometry_texture.h"
#include "d3d11_discard.h"
#include "d3d11_frequency.h"
#include "d3d11_shadow.h"
#include "d3d11_cascades.h"
#include "d3d11_viewports.h"
#include "d3d11_layers.h"
#include "d3d11_stages.h"
#include "d3d11_raw.h"
#include "d3d11_vectors.h"
#include "d3d11_float.h"
#include "d3d11_math.h"
#include "d3d11_bars.h"
#include "d3d11_array.h"
#include "d3d11_array_targets.h"
#include "d3d11_mrt.h"
#include "d3d11_r32.h"
#include "d3d11_rgb10.h"
#include "d3d11_d16.h"
#include "d3d11_r16.h"
#include "d3d11_blocks.h"
#include "d3d11_volume.h"
#include "d3d11_texture1d.h"
#include "d3d11_cubemap.h"
#include "d3d11_srgb.h"
#include "d3d11_images.h"
#include "d3d11_ids.h"
#include "d3d11_combined.h"

static_assert(sizeof(D3D11_SHADER_RESOURCE_VIEW_DESC) == 24);
static_assert(sizeof(D3D11_DEPTH_STENCIL_VIEW_DESC) == 24);
static_assert(sizeof(D3D11_SAMPLER_DESC) == 52 && offsetof(D3D11_SAMPLER_DESC, BorderColor) == 28);
static_assert(sizeof(D3D11_DEPTH_STENCIL_DESC) == 52 && offsetof(D3D11_DEPTH_STENCIL_DESC, FrontFace) == 20);
static_assert(sizeof(D3D11_BLEND_DESC) == 264 && offsetof(D3D11_RENDER_TARGET_BLEND_DESC, RenderTargetWriteMask) == 28);

enum Frame { MIP_ONE, MIP_TWO, MIP_PAIR, MIP_LINEAR, CHECKER, SQUARE, BILINEAR, ALPHA_RAMP, ALPHA_OVER, PROJECTED, FILTERED_TILT, BLUE, LINEAR, BLENDED, BLACK };
static bool texture_frame(ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                          ID3D11Texture2D *back, Frame frame) {
    c->CopyResource(dst, back);
    D3D11_MAPPED_SUBRESOURCE m;
    if (c->Map(dst, 0, D3D11_MAP_READ, 0, &m) != S_OK) return false;
    bool exact = m.pData && m.RowPitch >= 256;
    for (UINT y = 0; exact && y < 48; ++y) {
        auto row = (UINT *)((BYTE *)m.pData + y*m.RowPitch);
        for (UINT x = 0; x < 64; ++x) {
            bool green = ((x/16) ^ (y/(frame == SQUARE ? 16 : 12))) & 1;
            UINT expected = (frame == CHECKER || frame == SQUARE) ? (green ? 0x8000ff00 : 0x80ff0000) :
                            frame == BLUE ? 0xff0000ff : frame == LINEAR ? 0x80808000 :
                            frame == BLACK ? 0 : (green ? 0x8000807f : 0x8080007f);
            if (frame == BILINEAR) {
                // In 1/32 texel units the checker alternates at 0,32,64,96.
                auto weight=[](UINT i) {
                    int s=int(2*i)-15;
                    return s<=0 ? 0u : s>=96 ? 32u : s<32 ? UINT(s) :
                           s<64 ? UINT(64-s) : UINT(s-64);
                };
                UINT a=weight(x), b=weight(y);
                UINT g=((a*(32-b)+b*(32-a))*255+512)/1024;
                expected=0x80000000 | ((255-g)<<16) | (g<<8);
            }
            if (frame == MIP_ONE || frame == MIP_TWO || frame == MIP_PAIR || frame == MIP_LINEAR) {
                UINT a=4*x, b=8*(x/2);
                UINT red=frame==MIP_ONE ? a : frame==MIP_TWO ? b : frame==MIP_PAIR ? (a+b)/2 :
                    x==0 ? 0 : x==63 ? 248 : 4*x-2;
                UINT alpha=frame==MIP_ONE ? 80 : frame==MIP_PAIR ? 100 : 120;
                expected=(alpha<<24)|(red<<16)|0x1838;
            } else if (frame == ALPHA_RAMP) {
                UINT a=x<8 ? 0 : x>=56 ? 192 : 4*x-30;
                expected=(a<<24)|0x00ff0000;
            } else if (frame == FILTERED_TILT) {
                int d=255-2*x, f=4*(2*x+1);
                // 26100 WARP truncates the subtexel weight before filtering.
                int w=(256*f)/d-128;
                int a=(77*w+128)/256;
                expected=(UINT(a<0?0:a>231?231:a)<<24)|0x00ff0000;
            } else if (frame == ALPHA_OVER || frame == PROJECTED) {
                UINT a=(frame == PROJECTED ? 4*(2*x+1)/(255-2*x) : x/16)*64;
                expected=(a<<24)|(a<<16)|(255-a);
            }
            if (row[x] != expected) exact = false;
        }
    }
    c->Unmap(dst, 0);
    return exact;
}

// The full quad passes once, then fails the default LESS test at equal Z.
static void visibility(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11DepthStencilView *depth,
                       ID3D11RenderTargetView *view, ID3D11Texture2D *dst,
                       ID3D11Texture2D *back, const float *blue) {
    D3D11_QUERY_DESC count={D3D11_QUERY_OCCLUSION}, test={D3D11_QUERY_OCCLUSION_PREDICATE};
    ID3D11Query *q=nullptr, *inner=nullptr;
    ID3D11Predicate *p=nullptr, *bound=nullptr;
    if (check("query_visibility",d->CreateQuery(&count,&q)==S_OK && q &&
            d->CreateQuery(&count,&inner)==S_OK && inner &&
            d->CreatePredicate(&test,&p)==S_OK && p)) {
        UINT64 n=99;
        BOOL visible=33;
        check("query_count_size",q->GetDataSize()==8);
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->Begin(q);
        check("query_open",c->GetData(q,&n,8,0)==DXGI_ERROR_INVALID_CALL && n==99);
        c->Begin(p);
        queries::timed<ID3D11Query,D3D11_QUERY_DESC,D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(
            d,c,{D3D11_QUERY_TIMESTAMP},{D3D11_QUERY_TIMESTAMP_DISJOINT},[&]{c->Draw(6,0);});
        c->End(p);
        c->Begin(inner);
        c->Draw(6,0);
        c->End(inner);
        c->End(q);
        check("query_visible",queries::wait(c,p,&visible,4) && visible==TRUE);
        check("query_passes",queries::wait(c,q,&n,8) && n==64*48);
        check("query_rejected",queries::wait(c,inner,&n,8) && !n);
        c->SetPredication(p,TRUE);
        c->ClearRenderTargetView(view,blue);
        c->SetPredication(nullptr,TRUE);
        BOOL value=FALSE;
        c->GetPredication(&bound,&value);
        check("query_unbound",!bound && value==TRUE);
        if (bound) bound->Release();
        check("query_skip_clear",texture_frame(c,dst,back,CHECKER));
        c->Begin(p);
        c->Draw(6,0);
        c->End(p);
        check("query_invisible",queries::wait(c,p,&visible,4) && visible==FALSE);
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->ClearRenderTargetView(view,blue);
        c->SetPredication(p,FALSE);
        auto saved=p;
        p->Release();
        p=nullptr;
        c->GetPredication(&p,&value);
        check("query_retained",p==saved && value==FALSE);
        c->Draw(6,0);
        c->SetPredication(nullptr,FALSE);
        check("query_skip_draw",texture_frame(c,dst,back,BLUE));
        c->Begin(q);
        c->SetPredication(p,TRUE);
        c->Draw(6,0);
        c->SetPredication(nullptr,FALSE);
        c->End(q);
        check("query_allow_draw",queries::wait(c,q,&n,8) && n==64*48 &&
              texture_frame(c,dst,back,CHECKER));

        // Use the depth buffer alone for the prepass. The following
        // shaded draw must see the stored Z and leave color untouched.
        ID3D11PixelShader *ps=nullptr;
        c->PSGetShader(&ps,nullptr,nullptr);
        c->ClearRenderTargetView(view,blue);
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->PSSetShader(nullptr,nullptr,0);
        c->OMSetRenderTargets(0,nullptr,depth);
        c->OMSetBlendState(nullptr,nullptr,0);
        c->Begin(q);
        c->Draw(6,0);
        c->End(q);
        check("query_zero_mask",queries::wait(c,q,&n,8) && n==0);
        c->OMSetBlendState(nullptr,nullptr,~0u);
        c->Begin(q);
        c->Draw(6,0);
        c->End(q);
        check("query_depth_only",queries::wait(c,q,&n,8) && n==64*48);
        c->OMSetRenderTargets(1,&view,depth);
        c->PSSetShader(ps,nullptr,0);
        if (ps) ps->Release();
        c->SetPredication(p,FALSE);
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->SetPredication(nullptr,FALSE);
        c->Begin(q);
        c->Draw(6,0);
        c->End(q);
        check("query_prepass",queries::wait(c,q,&n,8) && n==0 &&
              texture_frame(c,dst,back,BLUE));
    }
    if (p) p->Release();
    if (inner) inner->Release();
    if (q) q->Release();
}

// Reuse the same vertex shader and layout. The COLOR attribute now carries UV.
// Hide resource mip zero. The first visible level has a footprint of
// two texels per pixel. Bias and clamps must be relative to this view.
static void mip_quad(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *dst,
                     ID3D11Texture2D *back, ID3D11DepthStencilView *depth, D3D11_SAMPLER_DESC sd) {
    D3D11_TEXTURE2D_DESC desc={256,1,4,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},
        D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
    static UINT data[4][256];
    D3D11_SUBRESOURCE_DATA levels[4]={};
    for (UINT i=0;i<4;++i) {
        for (UINT x=0;x<(256u>>i);++x)
            data[i][x]=((40*i)<<24)|0x381800|(x<<i);
        levels[i]={data[i],1024u>>i};
    }
    ID3D11Texture2D *texture=nullptr;
    if (!check("mip_quad_image",d->CreateTexture2D(&desc,levels,&texture)==S_OK && texture)) return;
    D3D11_SHADER_RESOURCE_VIEW_DESC view={desc.Format,D3D11_SRV_DIMENSION_TEXTURE2D};
    view.Texture2D={1,3};
    ID3D11ShaderResourceView *srv=nullptr;
    bool valid=check("mip_quad_view",d->CreateShaderResourceView(texture,&view,&srv)==S_OK && srv);
    texture->Release();
    if (!valid) return;
    c->PSSetShaderResources(0,1,&srv);
    srv->Release();
    auto draw=[&](const char *name, Frame expected, D3D11_FILTER filter, float bias, float low, float high) {
        sd.Filter=filter;
        sd.MipLODBias=bias;
        sd.MinLOD=low;
        sd.MaxLOD=high;
        ID3D11SamplerState *state=nullptr;
        if (d->CreateSamplerState(&sd,&state)!=S_OK || !state) { check(name,false); return; }
        c->PSSetSamplers(0,1,&state);
        state->Release();
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->Draw(6,0);
        check(name,texture_frame(c,dst,back,expected));
    };
    draw("mip_quad_point",MIP_ONE,D3D11_FILTER_MIN_MAG_MIP_POINT,0,0,2);
    draw("mip_quad_bias",MIP_TWO,D3D11_FILTER_MIN_MAG_MIP_POINT,1,0,2);
    draw("mip_quad_pair",MIP_PAIR,D3D11_FILTER_MIN_MAG_POINT_MIP_LINEAR,.5f,0,2);
    draw("mip_quad_lower",MIP_LINEAR,D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT,0,2,2);
    draw("mip_quad_upper",MIP_ONE,D3D11_FILTER_MIN_MAG_MIP_LINEAR,1,0,1);
}

static void textured_quad(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                          ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    static const float quad[][8] = {
        {0,0,0,1, 0,0,0,0}, {1,0,0,1, 1,0,0,0}, {0,1,0,1, 0,1,0,0},
        {0,1,0,1, 0,1,0,0}, {1,0,0,1, 1,0,0,0}, {1,1,0,1, 1,1,0,0},
    };
    static const float transform[] = {2,-2,1,1, -1,1,.5f,0};
    static const float behind[] = {2,-2,1,1, -1,1,.75f,0};
    static const float front[] = {2,-2,1,1, -1,1,.25f,0};
    static const float white[] = {1,1,1,1}, blue[] = {0,0,1,1};
    UINT colors[16];
    for (UINT i = 0; i < 16; ++i) colors[i] = ((i^(i/4))&1) ? 0x8000ff00 : 0x800000ff;
    D3D11_SUBRESOURCE_DATA data = {colors, 16};
    D3D11_TEXTURE2D_DESC t = {4,4,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},
        D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *image = nullptr, *depth = nullptr;
    ID3D11ShaderResourceView *srv = nullptr;
    ID3D11DepthStencilView *dsv = nullptr;
    ID3D11RenderTargetView *same = nullptr;
    ID3D11SamplerState *point = nullptr, *linear = nullptr;
    ID3D11PixelShader *shader = nullptr;
    ID3D11BlendState *blend = nullptr;
    ID3D11DepthStencilState *read_only = nullptr;
    D3D11_SAMPLER_DESC sd = {};
    sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sd.ComparisonFunc = D3D11_COMPARISON_NEVER;
    sd.MaxAnisotropy = 1;
    sd.MaxLOD = D3D11_FLOAT32_MAX;
    static D3D11_BLEND_DESC bd = {};
    auto &rt = bd.RenderTarget[0];
    rt.BlendEnable = TRUE;
    rt.SrcBlend = D3D11_BLEND_SRC_ALPHA;
    rt.DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    rt.BlendOp = rt.BlendOpAlpha = D3D11_BLEND_OP_ADD;
    rt.SrcBlendAlpha = D3D11_BLEND_ONE;
    rt.DestBlendAlpha = D3D11_BLEND_ZERO;
    rt.RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL;
    D3D11_DEPTH_STENCIL_DESC dd = {};
    dd.DepthEnable = TRUE;
    dd.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ZERO;
    dd.DepthFunc = D3D11_COMPARISON_ALWAYS;
    auto vb = make_buffer(d, quad, sizeof(quad), D3D11_BIND_VERTEX_BUFFER);
    auto vc = make_buffer(d, transform, sizeof(transform), D3D11_BIND_CONSTANT_BUFFER);
    auto pc = make_buffer(d, white, sizeof(white), D3D11_BIND_CONSTANT_BUFFER);
    check("sample_shader", d->CreatePixelShader(textured_code, sizeof(textured_code), nullptr, &shader) == S_OK && shader);
    check("source_texture", d->CreateTexture2D(&t, &data, &image) == S_OK && image);
    if (image) {
        check("source_view", d->CreateShaderResourceView(image, nullptr, &srv) == S_OK && srv);
        check("alias_view", d->CreateRenderTargetView(image, nullptr, &same) == S_OK && same);
        image->Release();
    }
    check("point_sampler", d->CreateSamplerState(&sd, &point) == S_OK && point);
    sd.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    check("linear_sampler", d->CreateSamplerState(&sd, &linear) == S_OK && linear);
    t.Width = 64;
    t.Height = 48;
    t.Format = DXGI_FORMAT_D32_FLOAT;
    t.BindFlags = D3D11_BIND_DEPTH_STENCIL;
    check("depth_texture", d->CreateTexture2D(&t, nullptr, &depth) == S_OK && depth);
    if (depth) {
        check("depth_view", d->CreateDepthStencilView(depth, nullptr, &dsv) == S_OK && dsv);
        depth->Release();
    }
    check("no_depth_write", d->CreateDepthStencilState(&dd, &read_only) == S_OK && read_only);
    check("alpha_blend", d->CreateBlendState(&bd, &blend) == S_OK && blend);
    if (check("quad_ready", vb && vc && pc && srv && same && dsv && point && linear && shader && blend && read_only)) {
        ID3D11BlendState *again_blend = nullptr;
        ID3D11SamplerState *again_sampler = nullptr;
        ID3D11DepthStencilState *again_depth = nullptr;
        check("reuse_blend", d->CreateBlendState(&bd, &again_blend) == S_OK && again_blend == blend);
        check("reuse_sampler", d->CreateSamplerState(&sd, &again_sampler) == S_OK && again_sampler == linear);
        check("reuse_depth", d->CreateDepthStencilState(&dd, &again_depth) == S_OK && again_depth == read_only);
        if (again_blend) again_blend->Release();
        if (again_sampler) again_sampler->Release();
        if (again_depth) again_depth->Release();
        D3D11_SHADER_RESOURCE_VIEW_DESC sv;
        D3D11_DEPTH_STENCIL_VIEW_DESC dv;
        srv->GetDesc(&sv);
        dsv->GetDesc(&dv);
        check("source_desc", sv.Format == DXGI_FORMAT_R8G8B8A8_UNORM && sv.ViewDimension == D3D11_SRV_DIMENSION_TEXTURE2D && sv.Texture2D.MipLevels == 1);
        check("depth_desc", dv.Format == DXGI_FORMAT_D32_FLOAT && dv.ViewDimension == D3D11_DSV_DIMENSION_TEXTURE2D && !dv.Flags);
        c->PSSetShaderResources(0, 1, &srv);
        c->OMSetRenderTargets(1, &same, nullptr);
        ID3D11ShaderResourceView *got = nullptr;
        c->PSGetShaderResources(0, 1, &got);
        check("output_unbinds_source", !got);
        if (got) got->Release();
        c->PSSetShaderResources(0, 1, &srv);
        got = nullptr;
        c->PSGetShaderResources(0, 1, &got);
        check("output_blocks_source", !got);
        if (got) got->Release();
        c->OMSetRenderTargets(1, &view, dsv);
        c->PSSetShaderResources(0, 1, &srv);
        c->PSSetSamplers(0, 1, &point);
        c->PSSetShader(shader, nullptr, 0);
        c->VSSetConstantBuffers(0, 1, &vc);
        c->PSSetConstantBuffers(0, 1, &pc);
        UINT stride = 32, offset = 0;
        c->IASetVertexBuffers(0, 1, &vb, &stride, &offset);
        D3D11_VIEWPORT vp = {0,0,64,64,0,1};
        c->RSSetViewports(1,&vp);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
        c->Draw(6,0);
        check("square_point_pixels",texture_frame(c,dst,back,SQUARE));
        bc::draw(d,c,dsv,dst,back);
        srgb::draw(d,c,dsv,dst,back,view,blend);
        c->PSSetShaderResources(0,1,&srv);
        c->PSSetSamplers(0,1,&linear);
        c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
        c->Draw(6,0);
        check("square_bilinear_pixels",texture_frame(c,dst,back,BILINEAR));
        D3D11_TEXTURE2D_DESC alpha_desc={4,4,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},
            D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE};
        UINT ramp[16];
        for (UINT i=0;i<16;++i) ramp[i]=((i%4)*64u<<24)|0xff;
        D3D11_SUBRESOURCE_DATA bytes={ramp,16};
        ID3D11Texture2D *alpha_texture=nullptr;
        ID3D11ShaderResourceView *alpha_view=nullptr;
        if (check("alpha_image",d->CreateTexture2D(&alpha_desc,&bytes,&alpha_texture)==S_OK && alpha_texture)) {
            check("alpha_view",d->CreateShaderResourceView(alpha_texture,nullptr,&alpha_view)==S_OK && alpha_view);
            alpha_texture->Release();
        }
        if (alpha_view) {
            c->PSSetShaderResources(0,1,&alpha_view);
            c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
            c->Draw(6,0);
            check("alpha_ramp",texture_frame(c,dst,back,ALPHA_RAMP));
            c->PSSetSamplers(0,1,&point);
            c->OMSetBlendState(blend,nullptr,~0u);
            c->ClearRenderTargetView(view,blue);
            c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
            c->Draw(6,0);
            check("alpha_over_blue",texture_frame(c,dst,back,ALPHA_OVER));
            // Same screen corners, clip W doubles at the right edge.
            float tilt[6][8];
            for (int i=0;i<6;++i) {
                for (int j=0;j<8;++j) tilt[i][j]=quad[i][j];
                if (quad[i][0]) {
                    tilt[i][0]=1.5f;
                    tilt[i][1]=quad[i][1]?1.5f:-.5f;
                    tilt[i][3]=2;
                }
            }
            c->UpdateSubresource(vb,0,nullptr,tilt,0,0);
            c->ClearRenderTargetView(view,blue);
            c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
            c->Draw(6,0);
            check("projected_over_blue",texture_frame(c,dst,back,PROJECTED));
            c->OMSetBlendState(nullptr,nullptr,~0u);
            c->PSSetSamplers(0,1,&linear);
            ID3D11Resource *image=nullptr;
            alpha_view->GetResource(&image);
            alpha_view->Release();
            for (UINT i=0;i<16;++i) ramp[i]=((i%4)*77u<<24)|0xff;
            c->UpdateSubresource(image,0,nullptr,ramp,16,0);
            image->Release();
            c->ClearRenderTargetView(view,blue);
            c->ClearDepthStencilView(dsv,D3D11_CLEAR_DEPTH,1,0);
            c->Draw(6,0);
            check("filtered_tilt",texture_frame(c,dst,back,FILTERED_TILT));
            c->UpdateSubresource(vb,0,nullptr,quad,0,0);
            c->PSSetShaderResources(0,1,&srv);
        }
        mip_quad(d,c,dst,back,dsv,sd);
        c->PSSetShaderResources(0,1,&srv);
        c->PSSetSamplers(0,1,&point);
        vp.Height=48;
        c->RSSetViewports(1, &vp);
        visibility(d,c,dsv,view,dst,back,blue);
        c->ClearDepthStencilView(dsv, D3D11_CLEAR_DEPTH, 1, 0);
        c->Draw(6, 0);
        check("point_pixels", texture_frame(c, dst, back, CHECKER));
        c->ClearRenderTargetView(view, blue);
        c->Draw(6, 0);
        check("equal_depth_rejected", texture_frame(c, dst, back, BLUE));
        c->UpdateSubresource(vc, 0, nullptr, behind, 0, 0);
        c->Draw(6, 0);
        check("far_depth_rejected", texture_frame(c, dst, back, BLUE));
        c->OMSetDepthStencilState(read_only, 0);
        c->PSSetSamplers(0, 1, &linear);
        ID3D11SamplerState *current_sampler = nullptr;
        ID3D11DepthStencilState *current_depth = nullptr;
        UINT reference = ~0u;
        c->PSGetSamplers(0, 1, &current_sampler);
        c->OMGetDepthStencilState(&current_depth, &reference);
        check("sampler_binding", current_sampler == linear);
        check("depth_binding", current_depth == read_only && !reference);
        if (current_sampler) current_sampler->Release();
        if (current_depth) current_depth->Release();
        float fixed_uv[6][8];
        for (UINT i = 0; i < 6; ++i) {
            for (UINT j = 0; j < 8; ++j) fixed_uv[i][j] = quad[i][j];
            fixed_uv[i][4] = .25f;
            fixed_uv[i][5] = .125f;
        }
        c->UpdateSubresource(vb, 0, nullptr, fixed_uv, 0, 0);
        c->Draw(6, 0);
        check("linear_pixels", texture_frame(c, dst, back, LINEAR));
        c->UpdateSubresource(vb, 0, nullptr, quad, 0, 0);
        c->PSSetSamplers(0, 1, &point);
        c->OMSetDepthStencilState(nullptr, 0);
        c->ClearRenderTargetView(view, blue);
        c->UpdateSubresource(vc, 0, nullptr, transform, 0, 0);
        c->Draw(6, 0);
        check("preserved_depth", texture_frame(c, dst, back, BLUE));
        c->UpdateSubresource(vc, 0, nullptr, front, 0, 0);
        c->OMSetBlendState(blend, nullptr, 0);
        ID3D11BlendState *current_blend = nullptr;
        float factors[4] = {};
        UINT mask = ~0u;
        c->OMGetBlendState(&current_blend, factors, &mask);
        check("blend_binding", current_blend == blend && !mask && factors[0] == 1 && factors[3] == 1);
        if (current_blend) current_blend->Release();
        c->Draw(6, 0);
        check("masked_samples", texture_frame(c, dst, back, BLUE));
        c->OMSetBlendState(blend, nullptr, ~0u);
        c->Draw(6, 0);
        check("blended_pixels", texture_frame(c, dst, back, BLENDED));
        if (check("quad_present", present_frame(chain))) Sleep(1500);
        c->OMSetBlendState(nullptr, nullptr, ~0u);
        check("validate_srv", d->CreateShaderResourceView(back, nullptr, nullptr) == E_INVALIDARG);
        ID3D11Resource *depth_resource = nullptr;
        dsv->GetResource(&depth_resource);
        check("validate_dsv", depth_resource && d->CreateDepthStencilView(depth_resource, nullptr, nullptr) == S_FALSE);
        if (depth_resource) depth_resource->Release();
        ID3D11ShaderResourceView *empty = nullptr;
        c->PSSetShaderResources(0, 1, &empty);
        c->ClearDepthStencilView(dsv, D3D11_CLEAR_DEPTH, 1, 0);
        c->Draw(6, 0);
        check("unbound_sample", texture_frame(c, dst, back, BLACK));
        combined::run(d, c, chain, back, dst, view, srv, point, pc);
        array_targets::run(d,c,chain,view,pc,point);
    }
    if (vb) vb->Release();
    if (vc) vc->Release();
    if (pc) pc->Release();
    if (srv) srv->Release();
    if (dsv) dsv->Release();
    if (same) same->Release();
    if (point) point->Release();
    if (linear) linear->Release();
    if (shader) shader->Release();
    if (blend) blend->Release();
    if (read_only) read_only->Release();
}

// The same viewport and shader as the gradient test. Each check reads
// all 64 by 48 pixels, including the clear outside the 32 by 32 viewport.
static void opaque_batch(ID3D11Device *d, ID3D11DeviceContext *c, ID3D11Texture2D *back,
                         ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    D3D11_TEXTURE2D_DESC desc = {64,48,1,1,DXGI_FORMAT_D32_FLOAT,{1,0},
                                D3D11_USAGE_DEFAULT,D3D11_BIND_DEPTH_STENCIL};
    ID3D11Texture2D *z = nullptr;
    ID3D11DepthStencilView *depth = nullptr;
    if (!check("batch_depth", d->CreateTexture2D(&desc,nullptr,&z)==S_OK && z)) return;
    bool ok = d->CreateDepthStencilView(z,nullptr,&depth)==S_OK && depth;
    z->Release();
    if (!check("batch_view",ok)) return;
    // Near gradient first, then an opaque white triangle behind it.
    float v[][8] = {
        {0,0,.25f,1, 1,0,0,1}, {1,0,.25f,1, 0,1,0,1}, {0,1,.25f,1, 0,0,1,1},
        {0,0,.75f,1, 1,1,1,1}, {1,0,.75f,1, 1,1,1,1}, {0,1,.75f,1, 1,1,1,1},
    };
    ID3D11Buffer *vb = make_buffer(d,v,sizeof(v),D3D11_BIND_VERTEX_BUFFER);
    if (check("batch_buffer",vb!=nullptr)) {
        UINT stride=sizeof(v[0]), offset=0;
        c->IASetVertexBuffers(0,1,&vb,&stride,&offset);
        c->OMSetRenderTargets(1,&view,depth);
        const float orange[] = {1,.5f,0,1};
        auto clear = [&]() {
            c->ClearRenderTargetView(view,orange);
            c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        };
        clear();
        c->Draw(6,0);
        check("batch_nearest",pixels_match(c,dst,back,false));
        c->Draw(3,3);
        check("batch_prior_depth",pixels_match(c,dst,back,false));
        clear();
        c->Draw(3,0);
        c->Draw(3,3);
        check("batch_split",pixels_match(c,dst,back,false));
        clear();
        c->Draw(3,0);
        c->Flush();
        c->Flush();
        c->Draw(3,3);
        check("batch_flush_depth",pixels_match(c,dst,back,false));
        // Fill exactly one transport packet before adding the far triangle.
        clear();
        c->DrawInstanced(3,1024,0,0);
        c->Draw(3,3);
        check("batch_packet_depth",pixels_match(c,dst,back,false));
        // The white triangle at equal depth hides the gradient if
        // the depth clear runs before the first draw has resolved.
        for (int i=3;i<6;i++) v[i][2]=.25f;
        c->UpdateSubresource(vb,0,nullptr,v,0,0);
        clear();
        c->Draw(3,3);
        c->Flush();
        c->ClearDepthStencilView(depth,D3D11_CLEAR_DEPTH,1,0);
        c->Draw(3,0);
        c->OMSetRenderTargets(0,nullptr,nullptr);
        check("batch_unbound",pixels_match(c,dst,back,false));
        c->OMSetRenderTargets(1,&view,depth);
        for (int i=3;i<6;i++) v[i][2]=.75f;
        c->UpdateSubresource(vb,0,nullptr,v,0,0);
        D3D11_QUERY_DESC qd={D3D11_QUERY_OCCLUSION,0};
        ID3D11Query *q=nullptr;
        if (check("batch_query",d->CreateQuery(&qd,&q)==S_OK && q)) {
            clear();
            c->Begin(q);
            c->Draw(3,3);
            c->Draw(3,0);
            c->End(q);
            UINT64 passed=0;
            check("batch_samples",queries::wait(c,q,&passed,sizeof(passed)) && passed==2*496);
            q->Release();
        }
        // Reject the second triangle after accepting the prefix. At equal
        // depth a replay in reverse order would incorrectly keep white.
        for (int i=3;i<6;i++) { v[i][2]=.25f; v[i][7]=.5f; }
        c->UpdateSubresource(vb,0,nullptr,v,0,0);
        clear();
        c->Draw(6,0);
        check("batch_replay",pixels_match(c,dst,back,false));
        clear();
        c->Draw(3,0);
        c->Draw(3,3);
        c->Flush();
        check("batch_split_replay",pixels_match(c,dst,back,false));
        clear();
        c->Draw(3,0);
        c->Flush();
        c->Draw(3,3);
        check("batch_flush_replay",pixels_match(c,dst,back,false));
        c->OMSetRenderTargets(1,&view,nullptr);
        vb->Release();
    }
    depth->Release();
}

static void triangle(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain,
                     ID3D11Texture2D *back, ID3D11Texture2D *dst, ID3D11RenderTargetView *view) {
    ID3D11VertexShader *vs = nullptr;
    ID3D11PixelShader *ps = nullptr;
    ID3D11InputLayout *layout = nullptr;
    D3D11_INPUT_ELEMENT_DESC attributes[] = {
        {"COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 16, D3D11_INPUT_PER_VERTEX_DATA, 0},
        {"POSITION", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0},
    };
    check("wrong_stage", d->CreateVertexShader(pixel_code, sizeof(pixel_code), nullptr, &vs) == E_INVALIDARG && !vs);
    check("missing_input", d->CreateInputLayout(attributes, 1, vertex_code, sizeof(vertex_code), &layout) == E_INVALIDARG && !layout);
    check("validate_vs", d->CreateVertexShader(vertex_code, sizeof(vertex_code), nullptr, nullptr) == S_FALSE);
    check("validate_ps", d->CreatePixelShader(pixel_code, sizeof(pixel_code), nullptr, nullptr) == S_FALSE);
    check("validate_layout", d->CreateInputLayout(attributes, 2, vertex_code, sizeof(vertex_code), nullptr) == S_FALSE);
    check("vertex_shader", d->CreateVertexShader(vertex_code, sizeof(vertex_code), nullptr, &vs) == S_OK && vs);
    check("pixel_shader", d->CreatePixelShader(pixel_code, sizeof(pixel_code), nullptr, &ps) == S_OK && ps);
    check("input_layout", d->CreateInputLayout(attributes, 2, vertex_code, sizeof(vertex_code), &layout) == S_OK && layout);
    static const float vertices[][8] = {
        {}, {0,0,0,1, 1,0,0,1}, {1,0,0,1, 0,1,0,1}, {0,1,0,1, 0,0,1,1},
    };
    static const WORD indices[] = {99, 99, 2, 3, 4, 1, 3, 2};
    static const float transform[] = {2,-2,1,1, -1,1,0,0};
    static const float plain[] = {1,1,1,1};
    static const float tint[] = {.5f,1,1,1};
    ID3D11Buffer *vb = make_buffer(d, vertices, sizeof(vertices), D3D11_BIND_VERTEX_BUFFER);
    ID3D11Buffer *ib = make_buffer(d, indices, sizeof(indices), D3D11_BIND_INDEX_BUFFER);
    ID3D11Buffer *vc = make_buffer(d, transform, sizeof(transform), D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Buffer *pc = make_buffer(d, plain, sizeof(plain), D3D11_BIND_CONSTANT_BUFFER);
    if (!check("draw_objects", vs && ps && layout && vb && ib && vc && pc)) {
        if (vs) vs->Release();
        if (ps) ps->Release();
        if (layout) layout->Release();
        if (vb) vb->Release();
        if (ib) ib->Release();
        if (vc) vc->Release();
        if (pc) pc->Release();
        return;
    }
    UINT stride = sizeof(vertices[0]), offset = 0;
    D3D11_VIEWPORT viewport = {8,8,32,32,0,1};
    c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c->IASetInputLayout(layout);
    c->IASetVertexBuffers(0, 1, &vb, &stride, &offset);
    c->IASetIndexBuffer(ib, DXGI_FORMAT_R16_UINT, 2);
    c->VSSetShader(vs, nullptr, 0);
    c->PSSetShader(ps, nullptr, 0);
    c->VSSetConstantBuffers(0, 1, &vc);
    c->PSSetConstantBuffers(0, 1, &pc);
    c->RSSetViewports(1, &viewport);
    c->OMSetRenderTargets(1, &view, nullptr);
    vs->Release();
    ps->Release();
    layout->Release();
    ib->Release();
    vb->Release();
    vc->Release();
    pc->Release();
    ID3D11Buffer *held = nullptr;
    c->PSGetConstantBuffers(0, 1, &held);
    check("bound_constant", held == pc);
    c->Draw(3, 1);
    check("draw_pixels", pixels_match(c, dst, back, false));
    ID3D11Buffer *original = nullptr;
    c->IAGetVertexBuffers(0,1,&original,nullptr,nullptr);
    opaque_batch(d,c,back,dst,view);
    c->IASetVertexBuffers(0,1,&original,&stride,&offset);
    if (original) original->Release();
    // Same eighth-pixel triangle as gl_instances.rs translated by the viewport.
    static const float tile[][8] = {
        {1.f/256,8.f/256,0,1, 0,1,0,1},
        {253.f/256,9.f/256,0,1, 0,1,0,1},
        {9.f/256,254.f/256,0,1, 0,1,0,1},
    };
    ID3D11Buffer *tile_stream = make_buffer(d,tile,sizeof(tile),D3D11_BIND_VERTEX_BUFFER);
    ID3D11Buffer *previous = nullptr;
    UINT saved_stride = 0, saved_offset = 0;
    c->IAGetVertexBuffers(0,1,&previous,&saved_stride,&saved_offset);
    if (check("tile_stream",tile_stream && vb==previous && saved_stride==stride && !saved_offset)) {
        const float black[] = {0,0,0,1};
        c->ClearRenderTargetView(view,black);
        c->IASetVertexBuffers(0,1,&tile_stream,&stride,&offset);
        c->Draw(3,0);
        c->CopyResource(dst,back);
        D3D11_MAPPED_SUBRESOURCE mapped = {};
        bool exact = c->Map(dst,0,D3D11_MAP_READ,0,&mapped)==S_OK;
        if (exact) {
            for (int y=0;y<48;y++) {
                auto row=(const UINT *)((const BYTE *)mapped.pData+y*mapped.RowPitch);
                for (int x=0;x<64;x++) {
                    int u=8*(x-8)+4, v=8*(y-8)+4;
                    bool covered = 252*(v-8)>u-1 && -244*(v-9)>245*(u-253) && -8*(v-254)>-246*(u-9);
                    exact &= row[x]==(covered ? 0xff00ff00u : 0xff000000u);
                }
            }
            c->Unmap(dst,0);
        }
        check("tile_pixels",exact);
        static const float canvas[][8] = {
            {1.f/512,8.f/512,0,1, 0,1,0,1},
            {509.f/512,9.f/512,0,1, 0,1,0,1},
            {9.f/512,318.f/512,0,1, 0,1,0,1},
        };
        D3D11_VIEWPORT large = {0,0,64,64,0,1};
        c->RSSetViewports(1,&large);
        c->ClearRenderTargetView(view,black);
        c->UpdateSubresource(tile_stream,0,nullptr,canvas,0,0);
        c->Draw(3,0);
        c->CopyResource(dst,back);
        exact = c->Map(dst,0,D3D11_MAP_READ,0,&mapped)==S_OK;
        if (exact) {
            for (int y=0;y<48;y++) {
                auto row=(const UINT *)((const BYTE *)mapped.pData+y*mapped.RowPitch);
                for (int x=0;x<64;x++) {
                    int u=8*x+4,v=8*y+4;
                    bool covered=508*(v-8)>u-1 && -500*(v-9)>309*(u-509) && -8*(v-318)>-310*(u-9);
                    exact &= row[x]==(covered ? 0xff00ff00u : 0xff000000u);
                }
            }
            c->Unmap(dst,0);
        }
        check("canvas_pixels",exact);
        c->RSSetViewports(1,&viewport);
        c->IASetVertexBuffers(0,1,&previous,&stride,&offset);
    }
    if (tile_stream) tile_stream->Release();
    if (previous) previous->Release();
    if (held) {
        c->UpdateSubresource(held, 0, nullptr, tint, 0, 0);
        held->Release();
    }
    static const float orange[] = {1,.5f,0,1};
    c->ClearRenderTargetView(view, orange);
    c->DrawIndexed(3, 4, 0);
    check("culled_pixels", pixels_match(c, dst, back, true, 0, true));
    raster::draws(d,c,view,dst,back,viewport,orange,transform);
    primitives::draws(d,c,view,dst,back,orange);
    msaa::draws(d,c,view,dst,back,orange);
    samples::draws(d,c,view,dst,back,orange);
    frequency::draws(d,c,view,dst,back,orange);
    shadow::draws(d,c,view,dst,back,viewport,orange);
    cascades::draws(d,c,view,dst,back,viewport,orange);
    layers::draws(d,c,view,dst,back,orange);
    ID3D11Buffer *transform_buffer = nullptr;
    c->VSGetConstantBuffers(0, 1, &transform_buffer);
    if (check("vertex_constant", transform_buffer == vc)) {
        static const float shifted[] = {2,-2,1,1, -1.5f,1,0,0};
        c->UpdateSubresource(transform_buffer, 0, nullptr, shifted, 0, 0);
        c->Draw(3, 1);
        check("clipped_pixels", pixels_match(c, dst, back, true, 8));
        c->UpdateSubresource(transform_buffer, 0, nullptr, transform, 0, 0);
        transform_buffer->Release();
    }
    c->ClearRenderTargetView(view, orange);
    c->DrawIndexed(3, 1, -1);
    check("indexed_pixels", pixels_match(c, dst, back, true));
    if (check("triangle_present", present_frame(chain))) Sleep(1500);
    queries::events(d,c);
    geometry_test(d, c, back, dst, view, orange);
    bars::run(d, c, chain, back, dst, view);
    textured_quad(d, c, chain, back, dst, view);
    c->ClearState();
    check("combined_clear", combined::bound(c, nullptr, nullptr, nullptr));
    ID3D11RenderTargetView *old = view;
    c->OMGetRenderTargets(1, &old, nullptr);
    D3D11_PRIMITIVE_TOPOLOGY topology = D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
    c->IAGetPrimitiveTopology(&topology);
    check("clear_state", !old && topology == D3D11_PRIMITIVE_TOPOLOGY_UNDEFINED);
    check("instances_clear", instances::bindings(c, nullptr, nullptr, 0, true));
    check("bars_clear", bars::bound(c, nullptr, bars::Reset));
    bars::bind(c, nullptr);
    check("bars_explicit_null", bars::bound(c, nullptr));
    c->ClearState();
    check("bars_clear_null", bars::bound(c, nullptr, bars::EmptyVertex));
    ids::run(d, c, chain, back, dst, view);
    mrt::run(d,c);
    for (const auto &f:float_target::formats) float_target::run(d,c,f);
    rgb10::run(d,c);
    depth16::run(d,c);
    for (const auto &f:unorm_target::formats) unorm_target::run(d,c,f);
    bc::precision(d,c,DXGI_FORMAT_BC4_UNORM);
    bc::precision(d,c,DXGI_FORMAT_BC5_UNORM);
    cubemap::run(d,c);
    if (old) old->Release();
}

static UINT pixels[48][66];
static void surface(ID3D11Device *d, ID3D11DeviceContext *c, IDXGISwapChain *chain) {
    ID3D11Texture2D *back = nullptr;
    if (!check("back_buffer", chain->GetBuffer(0, IID_PPV_ARGS(&back)) == S_OK && back)) return;
    D3D11_TEXTURE2D_DESC t;
    back->GetDesc(&t);
    check("back_desc", t.Width == 64 && t.Height == 48 && t.Format == DXGI_FORMAT_B8G8R8A8_UNORM &&
          t.MipLevels == 1 && t.ArraySize == 1 && t.SampleDesc.Count == 1);
    check("busy_resize", chain->ResizeBuffers(0, 32, 24, DXGI_FORMAT_UNKNOWN, 0) == DXGI_ERROR_INVALID_CALL);
    for (UINT y = 0; y < 48; ++y)
        for (UINT x = 0; x < 64; ++x) pixels[y][x] = 0xff115500 | y;
    D3D11_SUBRESOURCE_DATA initial = {pixels, sizeof(pixels[0])};
    t.BindFlags = 0;
    ID3D11Texture2D *src = nullptr, *dst = nullptr;
    if (check("texture", d->CreateTexture2D(&t, &initial, &src) == S_OK && src)) {
        c->CopyResource(back, src);
        src->Release();
        UINT patch[] = {0xffcc4411, 0xff2277cc, 0, 0xff990044, 0xff660033, 0};
        D3D11_BOX box = {3, 5, 0, 5, 7, 1};
        c->UpdateSubresource(back, 0, &box, patch, 12, 0);
        t.Usage = D3D11_USAGE_STAGING;
        t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (check("staging", d->CreateTexture2D(&t, nullptr, &dst) == S_OK && dst)) {
            c->CopyResource(dst, back);
            D3D11_MAPPED_SUBRESOURCE m;
            if (check("map_texture", c->Map(dst, 0, D3D11_MAP_READ, 0, &m) == S_OK && m.pData)) {
                bool exact = m.RowPitch >= 256;
                for (UINT y = 0; exact && y < 48; ++y) {
                    auto row = (UINT *)((BYTE *)m.pData + y*m.RowPitch);
                    for (UINT x = 0; x < 64; ++x)
                        exact &= row[x] == (x >= 3 && x < 5 && y >= 5 && y < 7 ?
                                           patch[(y-5)*3+x-3] : pixels[y][x]);
                }
                check("all_pixels", exact);
                c->Unmap(dst, 0);
            }
            dst->Release();
        }
    }
    ID3D11RenderTargetView *view = nullptr;
    check("validate_view", d->CreateRenderTargetView(back, nullptr, nullptr) == S_FALSE);
    if (check("view", d->CreateRenderTargetView(back, nullptr, &view) == S_OK && view)) {
        ID3D11Resource *resource = nullptr;
        view->GetResource(&resource);
        check("view_resource", resource == back);
        if (resource) resource->Release();
        D3D11_RENDER_TARGET_VIEW_DESC vd;
        view->GetDesc(&vd);
        check("view_desc", vd.Format == t.Format && vd.ViewDimension == D3D11_RTV_DIMENSION_TEXTURE2D &&
              vd.Texture2D.MipSlice == 0);
    }
    if (check("present", present_frame(chain))) Sleep(1500);
    if (view) {
        const FLOAT rgba[] = {1.f, .5f, 0.f, 1.f};
        c->ClearRenderTargetView(view, rgba);
        dst = nullptr;
        if (check("clear_staging", d->CreateTexture2D(&t, nullptr, &dst) == S_OK && dst)) {
            c->CopyResource(dst, back);
            D3D11_MAPPED_SUBRESOURCE m;
            if (check("clear_map", c->Map(dst, 0, D3D11_MAP_READ, 0, &m) == S_OK && m.pData)) {
                bool exact = m.RowPitch >= 256;
                for (UINT y = 0; exact && y < 48; ++y) {
                    auto row = (UINT *)((BYTE *)m.pData + y*m.RowPitch);
                    for (UINT x = 0; x < 64; ++x) exact &= row[x] == 0xffff8000;
                }
                check("clear_pixels", exact);
                c->Unmap(dst, 0);
            }
            triangle(d, c, chain, back, dst, view);
            dst->Release();
        }
    }
    back->Release();
    if (view) {
        check("view_blocks_resize", chain->ResizeBuffers(0, 32, 24, DXGI_FORMAT_UNKNOWN, 0) == DXGI_ERROR_INVALID_CALL);
        view->Release();
    }
    check("resize", chain->ResizeBuffers(0, 32, 24, DXGI_FORMAT_UNKNOWN, 0) == S_OK);
    DXGI_SWAP_CHAIN_DESC desc;
    check("new_size", chain->GetDesc(&desc) == S_OK && desc.BufferDesc.Width == 32 &&
          desc.BufferDesc.Height == 24 && desc.BufferCount == 1 && desc.BufferDesc.Format == t.Format);
    back = nullptr;
    if (check("reacquire", chain->GetBuffer(0, IID_PPV_ARGS(&back)) == S_OK && back)) {
        back->GetDesc(&t);
        check("resized_texture", t.Width == 32 && t.Height == 24);
        back->Release();
    }
}

#include "d3d11_cube.h"
#include "d3d11_creation.h"
#include "d3d11_threads.h"
#include "d3d10.harness.h"

#ifdef DEADOS_GRAPHICS_SUITE
extern "C" bool d3d9_report(const char *label,bool ok) {return check(label,ok);}
extern "C" int d3d9_probe(HINSTANCE);
#endif

extern "C" int _fltused = 0;
extern "C" void start() {
#ifdef DEADOS_GRAPHICS_SUITE
    if (d3d9_probe(GetModuleHandleW(nullptr))!=0) ExitProcess(errors);
#endif
    ID3D11Device *d = nullptr, *parent = nullptr;
    ID3D11DeviceContext *c = nullptr, *other = nullptr;
    D3D_FEATURE_LEVEL want = D3D_FEATURE_LEVEL_10_1, got = {};
    const UINT flags = D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    auto hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, &want, 1,
                                D3D11_SDK_VERSION, &d, &got, &c);
    if (!check("device", hr == S_OK && d && c)) ExitProcess(errors);
    check("level", got == want && d->GetFeatureLevel() == want);
    check("flags", d->GetCreationFlags() == flags);
    raster::bindings(d,c);
    d->GetImmediateContext(&other);
    check("immediate", other == c && c->GetType() == D3D11_DEVICE_CONTEXT_IMMEDIATE && !c->GetContextFlags());
    if (other) other->Release();
    c->GetDevice(&parent);
    check("context_owner", parent == d);
    if (parent) parent->Release();
    indirect_buffers(d);
    buffers(d, c);
    compute_test(d, c);
    vector_test(d, c);
    raw_test(d, c);
    float_test(d, c);
    math_test(d, c);
    compute_image::run(d, c);
    HWND w = CreateWindowExW(0, L"STATIC", L"DXGI", WS_POPUP | WS_VISIBLE, 120, 120, 64, 48,
                             nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
    IDXGIFactory1 *f = nullptr;
    if (check("factory", w && CreateDXGIFactory1(IID_PPV_ARGS(&f)) == S_OK && f)) {
        DXGI_SWAP_CHAIN_DESC sd = {};
        sd.BufferDesc.Width = 64;
        sd.BufferDesc.Height = 48;
        sd.BufferDesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        sd.SampleDesc.Count = 1;
        sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        sd.BufferCount = 2;
        sd.OutputWindow = w;
        sd.Windowed = TRUE;
        IDXGISwapChain *chain = nullptr;
        if (check("swap_chain", f->CreateSwapChain(d, &sd, &chain) == S_OK && chain)) {
            parent = nullptr;
            check("swap_owner", chain->GetDevice(IID_PPV_ARGS(&parent)) == S_OK && parent == d);
            if (parent) parent->Release();
            DXGI_SWAP_CHAIN_DESC actual = {};
            check("discard_two", chain->GetDesc(&actual)==S_OK && actual.BufferCount==2);
            ID3D11Texture2D *hidden = nullptr;
            check("discard_hidden", chain->GetBuffer(1,IID_PPV_ARGS(&hidden))==DXGI_ERROR_INVALID_CALL && !hidden);
            if (hidden) hidden->Release();
            check("discard_test", test_present(chain, 0));
            packed_draw(d, c, chain, false);
            check("discard_count", present_count(chain, 4));
            check("discard_three", chain->ResizeBuffers(3,64,48,DXGI_FORMAT_UNKNOWN,0)==S_OK &&
                  chain->GetDesc(&actual)==S_OK && actual.BufferCount==3);
            check("discard_keep", chain->ResizeBuffers(0,64,48,DXGI_FORMAT_UNKNOWN,0)==S_OK &&
                  chain->GetDesc(&actual)==S_OK && actual.BufferCount==3);
            check("discard_one", chain->ResizeBuffers(1,64,48,DXGI_FORMAT_UNKNOWN,0)==S_OK &&
                  chain->GetDesc(&actual)==S_OK && actual.BufferCount==1);
            check("discard_resize_count", present_count(chain, 4));
            packed_draw(d, c, chain, true);
            check("discard_single_count", present_count(chain, 5));
            surface(d, c, chain);
            check("release_swap", chain->Release() == 0);
        }
        sd.BufferCount = 1;
        creation::run(sd,flags);
        threading::run(sd,f);
        ten::run(sd);
        if (w) { DestroyWindow(w); w = nullptr; }
        cube::run(d, c, f);
        f->Release();
    }
    if (w) DestroyWindow(w);
    // Leave the last reference in the context. Releasing the device must
    // tear down the binding without a device -> child -> device cycle.
    static const float final_data[] = {1,2,3,4};
    auto final_cb = make_buffer(d, final_data, sizeof(final_data), D3D11_BIND_CONSTANT_BUFFER);
    if (check("final_binding", final_cb != nullptr)) {
        c->VSSetConstantBuffers(0, 1, &final_cb);
        final_cb->Release();
    }
    c->Flush();
    check("healthy", d->GetDeviceRemovedReason() == S_OK);
    d->Release();
    parent = nullptr;
    c->GetDevice(&parent);
    check("lifetime", parent == d && parent->GetFeatureLevel() == want);
    c->Release();
    if (parent) check("release_device", parent->Release() == 0);
    ExitProcess(errors);
}
