// Pixel shader model 2.0 exercises using a fixed-function vertex stage.
float4 scale : register(c3);
float4 bias : register(c4);
sampler2D image : register(s0);
sampler2D detail : register(s15);

float4 dual(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * scale + tex2D(detail, other);
}

float4 weighted(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * scale + tex2D(detail, other) * bias;
}

float4 reorder(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv).bgra * scale - tex2D(detail, other).argb;
}

float4 tinted(float4 color : COLOR0, float2 uv : TEXCOORD0) : COLOR0 {
    float4 t = tex2D(image, uv);
    return saturate(t.bgra * scale + bias) * color;
}

float4 projected(float4 color : COLOR0) : COLOR0 {
    float luminance = dot(color.rgb, float3(0.25, 0.5, 0.25));
    return float4(luminance, 1.0 - color.r, max(color.b, scale.b), 1.0);
}
