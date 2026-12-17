row_major float4x4 transform : register(c4);
float4 adjust : register(c12);
struct Pair {
    float4 position : POSITION0;
    float2 uv : TEXCOORD0;
    float2 other : TEXCOORD1;
};

Pair paired(float4 position : POSITION0, float2 uv : TEXCOORD0) {
    Pair result;
    result.position = position;
    result.uv = uv;
    result.other = uv.yx;
    return result;
}

struct Draw {
    float4 position : POSITION0;
    float4 color : COLOR0;
    float2 uv : TEXCOORD0;
};
Draw position(float3 position : POSITION0, float4 color : COLOR0, float2 uv : TEXCOORD0) {
    Draw result;
    result.position = mul(transform, float4(position, 1));
    result.color = color.bgra;
    result.uv = uv * adjust.xy + adjust.zw;
    return result;
}

Draw instanced(float3 pos : POSITION0, float2 delta : TEXCOORD1, float4 color : COLOR0) {
    Draw result;
    result.position = float4(pos.xy + delta, pos.z, 1);
    result.color = color;
    result.uv = float2(0.25, 0.25);
    return result;
}
