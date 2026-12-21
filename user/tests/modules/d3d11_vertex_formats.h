namespace vertex_formats {
struct Sample {
    DXGI_FORMAT format;
    const char *name, *ten;
    UINT data[4];
    float value[4];
    bool alpha;
};
// Capture values before clipping or color conversion. Unused source bytes
// and the X component of BGRX must not reach the shader.
#define VF(f) DXGI_FORMAT_##f, "vf_" #f, "ten_vf_" #f
static const Sample samples[]={
    {VF(R32G32B32A32_FLOAT),{0x3fc00000,0xbf800000,0x40000000,0x3f000000},{1.5f,-1,2,.5f},true},
    {VF(R32G32B32_FLOAT),{0x3fc00000,0xbf800000,0x40000000,0x3f000000},{1.5f,-1,2,1}},
    {VF(R32G32_FLOAT),{0x3fc00000,0xbf800000,0x40000000},{1.5f,-1,0,1}},
    {VF(R32_FLOAT),{0x3fc00000,0xbf800000},{1.5f,0,0,1}},
    {VF(R16G16B16A16_FLOAT),{0xbc003e00,0x38004000},{1.5f,-1,2,.5f},true},
    {VF(R16G16_FLOAT),{0xbc003e00,0x38004000},{1.5f,-1,0,1}},
    {VF(R16_FLOAT),{0xbc003e00},{1.5f,0,0,1}},
    {VF(R11G11B10_FLOAT),{992u|(1024u<<11)|(416u<<22)},{1.5f,2,.25f,1}},
    {VF(R16G16B16A16_UNORM),{0xffff4000,0x80000000},{16384/65535.f,1,0,32768/65535.f},true},
    {VF(R16G16_UNORM),{0xffff4000},{16384/65535.f,1,0,1}},
    {VF(R16_UNORM),{0xffff4000},{16384/65535.f,0,0,1}},
    {VF(R16G16B16A16_SNORM),{0x7fff8000,0x80014000},{-1,1,16384/32767.f,-1},true},
    {VF(R16G16_SNORM),{0x7fff8000},{-1,1,0,1}},
    {VF(R16_SNORM),{0x7fffc000},{-16384/32767.f,0,0,1}},
    {VF(R10G10B10A2_UNORM),{1u|(1023u<<10)|(512u<<20)|(2u<<30)},{1/1023.f,1,512/1023.f,2/3.f},true},
    {VF(R8G8B8A8_UNORM),{0x8040ff01},{1/255.f,1,64/255.f,128/255.f},true},
    {VF(R8G8_UNORM),{0x8040ff01},{1/255.f,1,0,1}},
    {VF(R8_UNORM),{0x8040ff01},{1/255.f,0,0,1}},
    {VF(R8G8B8A8_SNORM),{0x81407f80},{-1,1,64/127.f,-1},true},
    {VF(R8G8_SNORM),{0x81407f80},{-1,1,0,1}},
    {VF(R8_SNORM),{0x81407fc0},{-64/127.f,0,0,1}},
    {VF(B8G8R8A8_UNORM),{0x8040ff01},{64/255.f,1,1/255.f,128/255.f},true},
    {VF(B8G8R8X8_UNORM),{0x8040ff01},{64/255.f,1,1/255.f,1}},
};
#undef VF

static void ten(ID3D10Device *d,bool newer) {
    integer_inputs::ten(d);
    for (const auto &s:samples) {
        D3D10_INPUT_ELEMENT_DESC e={"DATA",0,s.format,0,0,D3D10_INPUT_PER_VERTEX_DATA,0};
        UINT flags=~0u;
        const UINT required=D3D10_FORMAT_SUPPORT_BUFFER|D3D10_FORMAT_SUPPORT_IA_VERTEX_BUFFER;
        HRESULT support=d->CheckFormatSupport(s.format,&flags);
        HRESULT layout=d->CreateInputLayout(&e,1,vfVertex40_code,sizeof(vfVertex40_code),nullptr);
        if (!newer && (s.format==DXGI_FORMAT_B8G8R8A8_UNORM || s.format==DXGI_FORMAT_B8G8R8X8_UNORM))
            check(s.ten,support==E_FAIL && !flags && layout==E_INVALIDARG);
        else check(s.ten,support==S_OK && (flags&required)==required && layout==S_FALSE);
    }
    ID3D10VertexShader *vs=nullptr;
    check("ten_vf_short",d->CreateVertexShader(vfVertexShort40_code,sizeof(vfVertexShort40_code),&vs)==S_OK && vs);
    if (vs) vs->Release();
}

static void capture(ID3D11Device *d,ID3D11DeviceContext *c) {
    ID3D11VertexShader *vs=nullptr;
    ID3D11GeometryShader *pass=nullptr;
    D3D11_SO_DECLARATION_ENTRY field={0,"COLOR",0,0,4,0};
    UINT stride=16,zero=0;
    const float blank[8]={9,9,9,9,9,9,9,9};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    if (check("vf_capture",output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read &&
        d->CreateVertexShader(vfVertex40_code,sizeof(vfVertex40_code),nullptr,&vs)==S_OK && vs &&
        d->CreateGeometryShaderWithStreamOutput(vfVertex40_code,sizeof(vfVertex40_code),
        &field,1,&stride,1,0,nullptr,&pass)==S_OK && pass)) {
        c->VSSetShader(vs,nullptr,0);
        c->GSSetShader(pass,nullptr,0);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        for (const auto &s:samples) {
            D3D11_INPUT_ELEMENT_DESC e={"DATA",0,s.format,0,0,D3D11_INPUT_PER_VERTEX_DATA,0};
            ID3D11InputLayout *layout=nullptr;
            UINT flags=0;
            auto vb=make_buffer(d,s.data,sizeof(s.data),D3D11_BIND_VERTEX_BUFFER);
            const UINT required=D3D11_FORMAT_SUPPORT_BUFFER|D3D11_FORMAT_SUPPORT_IA_VERTEX_BUFFER;
            bool ok=vb && d->CheckFormatSupport(s.format,&flags)==S_OK && (flags&required)==required &&
                d->CreateInputLayout(&e,1,vfVertex40_code,sizeof(vfVertex40_code),&layout)==S_OK && layout;
            if (ok) {
                c->IASetInputLayout(layout);
                c->IASetVertexBuffers(0,1,&vb,&stride,&zero);
                c->UpdateSubresource(output,0,nullptr,blank,0,0);
                c->SOSetTargets(1,&output,&zero);
                c->Draw(2,0);
                c->SOSetTargets(0,nullptr,nullptr);
                c->CopyResource(read,output);
                D3D11_MAPPED_SUBRESOURCE map={};
                ok=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
                if (ok) {
                    const auto p=(const float *)map.pData;
                    // The second vertex is entirely beyond the buffer.
                    ok=p && p[4]==0 && p[5]==0 && p[6]==0 && p[7]==(s.alpha?0:1);
                    for (int i=0;ok && i<4;++i) {
                        float delta=p[i]-s.value[i];
                        ok=delta>=-1e-7f && delta<=1e-7f;
                    }
                    c->Unmap(read,0);
                }
            }
            check(s.name,ok);
            if (ok && s.format==DXGI_FORMAT_R32G32B32_FLOAT) {
                for (UINT tail=0;tail<2;++tail) {
                    ID3D11Buffer *src=tail?vb:nullptr;
                    UINT offset=tail?12:0;
                    c->IASetVertexBuffers(0,1,&src,&stride,&offset);
                    c->SOSetTargets(1,&output,&zero);
                    c->Draw(1,0);
                    c->SOSetTargets(0,nullptr,nullptr);
                    c->CopyResource(read,output);
                    D3D11_MAPPED_SUBRESOURCE map={};
                    bool mapped=c->Map(read,0,D3D11_MAP_READ,0,&map)==S_OK;
                    auto p=(const float *)map.pData;
                    check(tail?"vf_partial":"vf_unbound",mapped && p &&
                          p[0]==0 && p[1]==0 && p[2]==0 && p[3]==1);
                    if (mapped) c->Unmap(read,0);
                }
            }
            if (vb) vb->Release();
            if (layout) layout->Release();
        }
        c->GSSetShader(nullptr,nullptr,0);
    }
    if (pass) pass->Release();
    if (vs) vs->Release();
    if (read) read->Release();
    if (output) output->Release();
}

template<class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11InputLayout *previous=nullptr,*layout=nullptr;
    ID3D11VertexShader *shader=nullptr,*vs=nullptr;
    ID3D11Buffer *buffer=nullptr;
    UINT stride,offset;
    c->IAGetInputLayout(&previous);
    c->VSGetShader(&shader,nullptr,nullptr);
    c->IAGetVertexBuffers(0,1,&buffer,&stride,&offset);
    capture(d,c);

    // One byte followed by padding, two half floats, a float3 and RGBA8.
    // The declaration order differs from the shader's register order.
    struct Vertex { UINT weight,shift; float x,y,z; UINT color; };
    static_assert(sizeof(Vertex)==24);
    const Vertex data[]={
        {255,0xb0003000,-1,1,0,0xff0000ff},{255,0xb0003000,-.5f,1,0,0xff0000ff},
        {255,0xb0003000,-1,.5f,0,0xff0000ff},{255,0xb0003000,-.5f,.5f,0,0xff0000ff},
    };
    auto vb=make_buffer(d,data,sizeof(data),D3D11_BIND_VERTEX_BUFFER);
    D3D11_INPUT_ELEMENT_DESC elems[]={
        {"WEIGHT",0,DXGI_FORMAT_R8_UNORM,0,0},
        {"TEXCOORD",0,DXGI_FORMAT_R16G16_FLOAT,0,D3D11_APPEND_ALIGNED_ELEMENT},
        {"POSITION",0,DXGI_FORMAT_R32G32B32_FLOAT,0,D3D11_APPEND_ALIGNED_ELEMENT},
        {"COLOR",0,DXGI_FORMAT_R8G8B8A8_UNORM,0,D3D11_APPEND_ALIGNED_ELEMENT},
    };
    auto make=[&](ID3D11InputLayout **out) {
        return d->CreateInputLayout(elems,4,vfVertexShort40_code,sizeof(vfVertexShort40_code),out);
    };
    bool ready=check("vf_short",d->CreateVertexShader(vfVertexShort40_code,
        sizeof(vfVertexShort40_code),nullptr,&vs)==S_OK && vs);
    ready &= check("vf_append",make(&layout)==S_OK && layout);
    elems[1].AlignedByteOffset=2;
    check("vf_alignment",make(nullptr)==E_INVALIDARG);
    elems[1].AlignedByteOffset=4;
    check("vf_validate",make(nullptr)==S_FALSE);
    if (check("vf_ready",ready && vb)) {
        UINT size=sizeof(Vertex),zero=0;
        c->VSSetShader(vs,nullptr,0);
        c->IASetInputLayout(layout);
        c->IASetVertexBuffers(0,1,&vb,&size,&zero);
        begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c->Draw(4,0);
        pixels("vf_quad",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? 255 : -1;
        });
    }
    integer_inputs::draws(d,c,begin,pixels);
    c->IASetVertexBuffers(0,1,&buffer,&stride,&offset);
    c->VSSetShader(shader,nullptr,0);
    c->IASetInputLayout(previous);
    if (layout) layout->Release();
    if (vb) vb->Release();
    if (vs) vs->Release();
    if (previous) previous->Release();
    if (shader) shader->Release();
    if (buffer) buffer->Release();
}
}
