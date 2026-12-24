#define DRAW_ROOT "RootFlags(ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT), RootConstants(num32BitConstants=8, b0)"

cbuffer Draw : register(b0) {
    float4 scaleOffset;
    float4 tint;
};

struct Pixel {
    float4 position : SV_Position;
    float4 color : COLOR0;
};

Pixel vs(float2 xy : POSITION, float4 rgba : COLOR0) {
    Pixel p;
    p.position = float4(xy * scaleOffset.xy + scaleOffset.zw, 0.5, 1);
    p.color = rgba;
    return p;
}

float4 ps(Pixel p) : SV_Target {
    return p.color * tint;
}

float4 square(Pixel p) : SV_Target {
    return p.color * p.color * tint;
}

#define TABLES "RootFlags(ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT), " \
    "DescriptorTable(SRV(t3, offset=1), visibility=SHADER_VISIBILITY_PIXEL), " \
    "RootConstants(num32BitConstants=4, b0), " \
    "DescriptorTable(Sampler(s2), visibility=SHADER_VISIBILITY_PIXEL)"
#define STATIC_TABLE "RootFlags(ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT), " \
    "DescriptorTable(SRV(t3, numDescriptors=2, offset=1)), " \
    "RootConstants(num32BitConstants=4, b0), " \
    "StaticSampler(s1, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, " \
    "addressV=TEXTURE_ADDRESS_CLAMP, visibility=SHADER_VISIBILITY_PIXEL), " \
    "StaticSampler(s2, filter=FILTER_MIN_MAG_MIP_POINT, addressU=TEXTURE_ADDRESS_CLAMP, " \
    "addressV=TEXTURE_ADDRESS_CLAMP, visibility=SHADER_VISIBILITY_PIXEL)"

struct QuadPixel {
    float4 position : SV_Position;
    float2 uv : TEXCOORD;
};

QuadPixel quad(float4 xyuv : POSITION) {
    QuadPixel p;
    p.position = float4(xyuv.xy, .5, 1);
    p.uv = xyuv.zw * scaleOffset.xy + scaleOffset.zw;
    return p;
}

Texture2D first : register(t3);
Texture2D second : register(t4);
SamplerState pointSampler : register(s2);

float4 sampled(QuadPixel p) : SV_Target {
    return first.Sample(pointSampler, p.uv);
}

float4 pair(QuadPixel p) : SV_Target {
    return first.Sample(pointSampler, p.uv) + second.Sample(pointSampler, p.uv);
}

float4 tint_first(QuadPixel p) : SV_Target {
    float4 color = first.Sample(pointSampler, p.uv) * float4(.75, .25, .5, .25);
    return color * second.Sample(pointSampler, p.uv);
}

float4 tint_product(QuadPixel p) : SV_Target {
    float4 color = first.Sample(pointSampler, p.uv) * second.Sample(pointSampler, p.uv);
    return color * float4(.75, .25, .5, .25);
}

SamplerState linearSampler : register(s1);

float4 mixed_pair(QuadPixel p) : SV_Target {
    return first.Sample(pointSampler, p.uv) + second.Sample(linearSampler, p.uv);
}

QuadPixel loaded(float4 xyuv : POSITION) {
    QuadPixel p;
    p.position = float4(xyuv.xy, .5, 1);
    p.uv = second.Load(int3(0, 0, 0)).gb * .5;
    return p;
}

float4 filtered(QuadPixel p) : SV_Target {
    return first.Sample(linearSampler, p.uv);
}

float4 modulate(QuadPixel p) : SV_Target {
    return first.Sample(pointSampler, p.uv) * scaleOffset.zwzw;
}

float4 outputs_vs(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2(id & 1, id >> 1);
    return float4(uv * float2(2, -2) + float2(-1, 1), .5, 1);
}

void outputs_ps(out float4 targets[8] : SV_Target0) {
    [unroll] for (int i = 0; i < 8; ++i)
        targets[i] = float4(16 + i, 32 + 2*i, 64 + 3*i, 128 + i) / 255;
}

float4 last_ps() : SV_Target7 {
    return float4(1, 2, 3, 4) / 255;
}

void colors_ps(out float4 a : SV_Target0, out float4 b : SV_Target1) {
    a = scaleOffset;
    b = tint;
}

void product_ps(out float4 a : SV_Target0, out float4 b : SV_Target1) {
    a = scaleOffset;
    b = scaleOffset * tint;
}

// The same b3 is a root CBV in the vertex stage and a table CBV
// in the pixel stage. Register numbers in different namespaces may match.
#define CB_ROOT "CBV(b0)"
#define CB_TABLES "CBV(b3, visibility=SHADER_VISIBILITY_VERTEX, flags=DATA_VOLATILE), " \
    "RootConstants(num32BitConstants=2, b5, visibility=SHADER_VISIBILITY_VERTEX), " \
    "RootConstants(num32BitConstants=2, b6, visibility=SHADER_VISIBILITY_VERTEX), " \
    "DescriptorTable(SRV(t3, offset=1, flags=DESCRIPTORS_VOLATILE), " \
    "CBV(b3, numDescriptors=2, flags=DESCRIPTORS_VOLATILE | DATA_VOLATILE), " \
    "CBV(b13, flags=DESCRIPTORS_VOLATILE | DATA_VOLATILE), visibility=SHADER_VISIBILITY_PIXEL), " \
    "StaticSampler(s2, filter=FILTER_MIN_MAG_MIP_POINT, addressU=TEXTURE_ADDRESS_CLAMP, " \
    "addressV=TEXTURE_ADDRESS_CLAMP, visibility=SHADER_VISIBILITY_PIXEL)"

cbuffer Control : register(b3) { float4 control : packoffset(c17); };
cbuffer Mask : register(b4) { float4 maskColor; };
cbuffer Origin : register(b5) { float2 shift; };
cbuffer Correction : register(b6) { float2 correction; };
cbuffer Tail : register(b13) { float4 lastColor : packoffset(c4095); };

QuadPixel cb_vs(uint id : SV_VertexID) {
    QuadPixel p;
    p.uv = float2(id & 1, id >> 1);
    float2 xy = p.uv * float2(2, -2) + float2(-1, 1);
    p.position = float4(xy * control.xy + control.zw + shift + correction, .5, 1);
    return p;
}

float4 cb_tint() : SV_Target { return tint; }
float4 cb_tail() : SV_Target { return lastColor; }
float4 cb_mask() : SV_Target { return control * maskColor; }
float4 cb_texture(QuadPixel p) : SV_Target { return first.Sample(pointSampler, p.uv) * control; }

// Pull quad positions from t5. A disjoint pixel table can use the
// same register with a different format, element range and allocation.
#define PULL_SHARED "DescriptorTable(SRV(t5)), RootConstants(num32BitConstants=1, b9)"
#define PULL_TABLES "DescriptorTable(SRV(t5, flags=DESCRIPTORS_VOLATILE), visibility=SHADER_VISIBILITY_VERTEX), " \
    "DescriptorTable(SRV(t5, numDescriptors=2, offset=1, flags=DESCRIPTORS_VOLATILE), " \
    "SRV(t127, flags=DESCRIPTORS_VOLATILE), visibility=SHADER_VISIBILITY_PIXEL), " \
    "RootConstants(num32BitConstants=1, b9, visibility=SHADER_VISIBILITY_PIXEL)"

Buffer<float4> elements : register(t5);
Buffer<uint4> unsignedValues : register(t6);
Buffer<int4> signedValues : register(t127);
cbuffer Lookup : register(b9) { uint element; };

float4 pull_vs(uint id : SV_VertexID) : SV_Position {
    return float4(elements[id].xy, .5, 1);
}

float4 pull_float() : SV_Target { return elements.Load(element); }
float4 pull_uint() : SV_Target { return float4(unsignedValues[element]) / 255; }
float4 pull_sint() : SV_Target { return float4(signedValues[element] + 128) / 255; }

float4 pull_pixel(float4 location : SV_Position) : SV_Target {
    return elements[uint(location.x)];
}

float4 pull_row(float4 location : SV_Position) : SV_Target {
    return elements[uint(location.y)];
}

#define WORD_ROOT "SRV(t8, flags=DATA_VOLATILE), SRV(t9, flags=DATA_VOLATILE), " \
    "RootConstants(num32BitConstants=2, b10)"
#define WORD_TABLE "DescriptorTable(SRV(t8, numDescriptors=2)), RootConstants(num32BitConstants=2, b10)"

struct Record {
    float4 position;
    float4 color;
    uint4 padding;
};

ByteAddressBuffer raw : register(t8);
StructuredBuffer<Record> records : register(t9);
cbuffer WordIndex : register(b10) { uint byteIndex; uint recordIndex; };

float4 raw_vs(uint id : SV_VertexID) : SV_Position {
    return float4(asfloat(raw.Load2(id * 8)), .5, 1);
}

float4 record_vs(uint id : SV_VertexID) : SV_Position {
    return records[id].position;
}

float4 raw_ps() : SV_Target { return asfloat(raw.Load4(byteIndex)).bgra; }
float4 record_ps() : SV_Target { return records[recordIndex].color; }

float4 raw_pair() : SV_Target {
    return records[recordIndex].color * asfloat(raw.Load4(byteIndex));
}

float4 record_pixel(float4 location : SV_Position) : SV_Target {
    return records[uint(location.x)].color;
}

float4 raw_pixel(float4 location : SV_Position) : SV_Target {
    return asfloat(raw.Load4(uint(location.x) * 16));
}

#define STRIP_TABLE STATIC_TABLE \
    ", StaticSampler(s3, filter=FILTER_MIN_MAG_POINT_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, " \
    "minLOD=0.25, visibility=SHADER_VISIBILITY_PIXEL), " \
    "StaticSampler(s4, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, " \
    "addressV=TEXTURE_ADDRESS_CLAMP, maxLOD=0.5, visibility=SHADER_VISIBILITY_PIXEL), " \
    "StaticSampler(s5, filter=FILTER_MIN_MAG_POINT_MIP_LINEAR, addressU=TEXTURE_ADDRESS_MIRROR_ONCE, " \
    "addressV=TEXTURE_ADDRESS_MIRROR_ONCE, minLOD=0.25, maxLOD=0.5, visibility=SHADER_VISIBILITY_PIXEL), " \
    "StaticSampler(s6, filter=FILTER_MIN_MAG_MIP_POINT, addressU=TEXTURE_ADDRESS_BORDER, " \
    "borderColor=STATIC_BORDER_COLOR_OPAQUE_WHITE, visibility=SHADER_VISIBILITY_PIXEL), " \
    "StaticSampler(s7, filter=FILTER_MIN_MAG_MIP_POINT, addressU=TEXTURE_ADDRESS_BORDER, " \
    "borderColor=STATIC_BORDER_COLOR_TRANSPARENT_BLACK, visibility=SHADER_VISIBILITY_PIXEL)"

// The same register can hold different dimensions in different pipelines.
Texture1D<float4> ramp : register(t3);

QuadPixel strip_vs(uint id : SV_VertexID) {
    QuadPixel p;
    p.position = outputs_vs(id);
    float2 corner = float2(id & 1, id >> 1);
    p.uv = corner * scaleOffset.xy + scaleOffset.zw;
    return p;
}

float4 strip_point(QuadPixel p) : SV_Target {
    return ramp.Sample(pointSampler, p.uv.x);
}

float4 strip_linear(QuadPixel p) : SV_Target {
    return ramp.Sample(linearSampler, p.uv.x);
}

float4 strip_mix(QuadPixel p) : SV_Target {
    return ramp.Sample(pointSampler, p.uv.x) + second.Sample(pointSampler, p.uv);
}

SamplerState rampBlend : register(s3);
SamplerState planeBlend : register(s4);

float4 strip_first(QuadPixel p) : SV_Target {
    return ramp.Sample(rampBlend, p.uv.x) * second.Sample(pointSampler, p.uv);
}

float4 strip_second(QuadPixel p) : SV_Target {
    return ramp.Sample(pointSampler, p.uv.x) + second.Sample(planeBlend, p.uv);
}

float4 strip_both(QuadPixel p) : SV_Target {
    return ramp.Sample(rampBlend, p.uv.x) + second.Sample(planeBlend, p.uv);
}

SamplerState once : register(s5);
SamplerState whiteEdge : register(s6);
SamplerState clearEdge : register(s7);

float4 strip_once(QuadPixel p) : SV_Target {
    return ramp.Sample(once, p.uv.x) + second.Sample(once, p.uv);
}

float4 strip_edges(QuadPixel p) : SV_Target {
    return ramp.Sample(whiteEdge, p.uv.x) * second.Sample(clearEdge, p.uv);
}

float4 strip_edges_add(QuadPixel p) : SV_Target {
    return ramp.Sample(whiteEdge, p.uv.x) + second.Sample(clearEdge, p.uv);
}

Texture1D<float4> otherRamp : register(t4);

float4 strip_alias(QuadPixel p) : SV_Target {
    return ramp.Sample(pointSampler, p.uv.x) * otherRamp.Sample(rampBlend, p.uv.x);
}

Pixel strip_info(uint id : SV_VertexID) {
    Pixel p;
    p.position = outputs_vs(id);
    uint width, levels;
    ramp.GetDimensions(0, width, levels);
    p.color = float4(ramp.Load(int2(1, 0)).rg, width / 255.0, levels / 255.0);
    return p;
}

float4 strip_color(Pixel p) : SV_Target {
    return p.color;
}
