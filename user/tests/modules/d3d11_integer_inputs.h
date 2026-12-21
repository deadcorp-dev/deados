namespace integer_inputs {
struct Shader {
    const void *code;
    SIZE_T size;
};
static const Shader uint4Input={viVertexUint40_code,sizeof(viVertexUint40_code)};
static const Shader int4Input={viVertexSint40_code,sizeof(viVertexSint40_code)};
static const Shader float4Input={vfVertex40_code,sizeof(vfVertex40_code)};

struct Sample {
    DXGI_FORMAT format;
    const char *name, *ten;
    const Shader *shader;
    UINT expected[4];
    bool hasAlpha;
};

// All formats read the same 16 bytes. Include signed minima, a word
// beyond float precision and a NaN bit pattern to detect numeric casts.
static const UINT data[]={0xff7f0180,0x7fff8000,0x7f800123,0xffffffff};
#define VI(f,s) DXGI_FORMAT_##f, "vi_" #f, "ten_vi_" #f, &s
static const Sample samples[]={
    {VI(R32G32B32A32_UINT,uint4Input),{0xff7f0180,0x7fff8000,0x7f800123,0xffffffff},true},
    {VI(R32G32B32A32_SINT,int4Input),{0xff7f0180,0x7fff8000,0x7f800123,0xffffffff},true},
    {VI(R32G32B32_UINT,uint4Input),{0xff7f0180,0x7fff8000,0x7f800123,1}},
    {VI(R32G32B32_SINT,int4Input),{0xff7f0180,0x7fff8000,0x7f800123,1}},
    {VI(R32G32_UINT,uint4Input),{0xff7f0180,0x7fff8000,0,1}},
    {VI(R32G32_SINT,int4Input),{0xff7f0180,0x7fff8000,0,1}},
    {VI(R32_UINT,uint4Input),{0xff7f0180,0,0,1}},
    {VI(R32_SINT,int4Input),{0xff7f0180,0,0,1}},
    {VI(R16G16B16A16_UINT,uint4Input),{384,65407,32768,32767},true},
    {VI(R16G16B16A16_SINT,int4Input),{384,0xffffff7f,0xffff8000,32767},true},
    {VI(R16G16_UINT,uint4Input),{384,65407,0,1}},
    {VI(R16G16_SINT,int4Input),{384,0xffffff7f,0,1}},
    {VI(R16_UINT,uint4Input),{384,0,0,1}},
    {VI(R16_SINT,int4Input),{384,0,0,1}},
    {VI(R8G8B8A8_UINT,uint4Input),{128,1,127,255},true},
    {VI(R8G8B8A8_SINT,int4Input),{0xffffff80,1,127,0xffffffff},true},
    {VI(R8G8_UINT,uint4Input),{128,1,0,1}},
    {VI(R8G8_SINT,int4Input),{0xffffff80,1,0,1}},
    {VI(R8_UINT,uint4Input),{128,0,0,1}},
    {VI(R8_SINT,int4Input),{0xffffff80,0,0,1}},
    {VI(R10G10B10A2_UINT,uint4Input),{384,960,1015,3},true},
};
#undef VI

static bool index_format(DXGI_FORMAT f) {
    return f==DXGI_FORMAT_R16_UINT || f==DXGI_FORMAT_R32_UINT;
}

static void ten(ID3D10Device *d) {
    for (const auto &s:samples) {
        D3D10_INPUT_ELEMENT_DESC e={"DATA",0,s.format,0,0,D3D10_INPUT_PER_VERTEX_DATA,0};
        const UINT required=D3D10_FORMAT_SUPPORT_BUFFER|D3D10_FORMAT_SUPPORT_IA_VERTEX_BUFFER;
        UINT flags=0;
        check(s.ten,d->CheckFormatSupport(s.format,&flags)==S_OK && (flags&required)==required &&
              !!(flags&D3D10_FORMAT_SUPPORT_IA_INDEX_BUFFER)==index_format(s.format) &&
              d->CreateInputLayout(&e,1,s.shader->code,s.shader->size,nullptr)==S_FALSE);
    }
    ID3D10VertexShader *vs=nullptr;
    check("ten_vi_mixed",d->CreateVertexShader(viVertexMixed40_code,sizeof(viVertexMixed40_code),&vs)==S_OK && vs);
    if (vs) vs->Release();
}

static void capture(ID3D11Device *d,ID3D11DeviceContext *c) {
    D3D11_SO_DECLARATION_ENTRY field={0,"COLOR",0,0,4,0};
    UINT stride=16,zero=0;
    ID3D11GeometryShader *pass=nullptr;
    auto vb=make_buffer(d,data,sizeof(data),D3D11_BIND_VERTEX_BUFFER);
    const UINT blank[8]={9,9,9,9,9,9,9,9};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    if (check("vi_capture",vb && output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read &&
        d->CreateGeometryShaderWithStreamOutput(vfVertex40_code,sizeof(vfVertex40_code),
        &field,1,&stride,1,0,nullptr,&pass)==S_OK && pass)) {
        ID3D11PixelShader *ps=nullptr;
        c->PSGetShader(&ps,nullptr,nullptr);
        c->PSSetShader(nullptr,nullptr,0);
        c->GSSetShader(pass,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        c->IASetVertexBuffers(0,1,&vb,&stride,&zero);
        auto draw=[&](const Sample &s,UINT missingW) {
            ID3D11VertexShader *vs=nullptr;
            ID3D11InputLayout *layout=nullptr;
            D3D11_INPUT_ELEMENT_DESC e={"DATA",0,s.format,0,0};
            bool ok=d->CreateVertexShader(s.shader->code,s.shader->size,nullptr,&vs)==S_OK && vs &&
                d->CreateInputLayout(&e,1,s.shader->code,s.shader->size,&layout)==S_OK && layout;
            if (ok) {
                c->VSSetShader(vs,nullptr,0);
                c->IASetInputLayout(layout);
                c->UpdateSubresource(output,0,nullptr,blank,0,0);
                c->SOSetTargets(1,&output,&zero);
                c->Draw(2,0);
                c->SOSetTargets(0,nullptr,nullptr);
                c->CopyResource(read,output);
                D3D11_MAPPED_SUBRESOURCE map={};
                ok=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
                if (ok) {
                    auto p=(const UINT *)map.pData;
                    ok=p && p[4]==0 && p[5]==0 && p[6]==0 && p[7]==missingW;
                    for (int i=0;ok && i<4;++i) ok=p[i]==s.expected[i];
                    c->Unmap(read,0);
                }
            }
            if (layout) layout->Release();
            if (vs) vs->Release();
            return ok;
        };
        for (const auto &s:samples) {
            const UINT required=D3D11_FORMAT_SUPPORT_BUFFER|D3D11_FORMAT_SUPPORT_IA_VERTEX_BUFFER;
            UINT flags=0;
            check(s.name,d->CheckFormatSupport(s.format,&flags)==S_OK && (flags&required)==required &&
                  !!(flags&D3D11_FORMAT_SUPPORT_IA_INDEX_BUFFER)==index_format(s.format) &&
                  draw(s,s.hasAlpha?0:1));
        }
        // Reinterpretation preserves the extension and missing w of the stored format.
        check("vi_sint_as_float",draw({DXGI_FORMAT_R8G8_SINT,nullptr,nullptr,&float4Input,
                                      {0xffffff80,1,0,1}},1));
        check("vi_float_as_uint",draw({DXGI_FORMAT_R32_FLOAT,nullptr,nullptr,&uint4Input,
                                      {0xff7f0180,0,0,0x3f800000}},0x3f800000));
        c->GSSetShader(nullptr,nullptr,0);
        c->PSSetShader(ps,nullptr,0);
        if (ps) ps->Release();
    }
    if (pass) pass->Release();
    if (vb) vb->Release();
    if (output) output->Release();
    if (read) read->Release();
}

// The caller saves the original layout, vertex shader and slot zero.
template<class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    capture(d,c);
    const short corners[][2]={{-16,16},{-8,16},{-16,8},{-8,8}};
    struct Instance { signed char x,y; BYTE depth,pad; UINT color; };
    static_assert(sizeof(Instance)==8);
    const Instance instances[]={{},{2,-2,0,99,0xff0000ff},{14,-2,1,99,0xff000040}};
    auto vertices=make_buffer(d,corners,sizeof(corners),D3D11_BIND_VERTEX_BUFFER);
    auto offsets=make_buffer(d,instances,sizeof(instances),D3D11_BIND_VERTEX_BUFFER);
    const auto instance=D3D11_INPUT_PER_INSTANCE_DATA;
    const UINT append=D3D11_APPEND_ALIGNED_ELEMENT;
    D3D11_INPUT_ELEMENT_DESC elems[]={
        {"POSITION",0,DXGI_FORMAT_R16G16_SINT,0,0},
        {"OFFSET",0,DXGI_FORMAT_R8G8_SINT,1,0,instance,1},
        {"DEPTH",0,DXGI_FORMAT_R8_UINT,1,append,instance,1},
        {"COLOR",0,DXGI_FORMAT_R8G8B8A8_UINT,1,append,instance,1},
    };
    ID3D11VertexShader *vs=nullptr;
    ID3D11InputLayout *layout=nullptr;
    bool ok=check("vi_mixed_vs",d->CreateVertexShader(viVertexMixed40_code,
        sizeof(viVertexMixed40_code),nullptr,&vs)==S_OK && vs);
    ok &= check("vi_mixed_layout",d->CreateInputLayout(elems,4,viVertexMixed40_code,
        sizeof(viVertexMixed40_code),&layout)==S_OK && layout);
    if (check("vi_ready",ok && vertices && offsets)) {
        ID3D11Buffer *previous=nullptr;
        UINT stride,offset;
        c->IAGetVertexBuffers(1,1,&previous,&stride,&offset);
        ID3D11Buffer *buffers[]={vertices,offsets};
        const UINT strides[]={sizeof(corners[0]),sizeof(Instance)},starts[]={0,0};
        c->IASetVertexBuffers(0,2,buffers,strides,starts);
        c->VSSetShader(vs,nullptr,0);
        c->IASetInputLayout(layout);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->DrawInstanced(4,2,0,1);
        pixels("vi_instances",[](int x,int y) {
            if (y<2 || y>=10) return -1;
            return x>=2 && x<10 ? 255 : x>=14 && x<22 ? 64 : -1;
        });
        c->IASetVertexBuffers(1,1,&previous,&stride,&offset);
        if (previous) previous->Release();
    }
    if (layout) layout->Release();
    if (vs) vs->Release();
    if (vertices) vertices->Release();
    if (offsets) offsets->Release();
}
}
