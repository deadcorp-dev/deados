// Shader Model 2 and 3 pixel programs for the Direct3D 9 probes.
float4 scale : register(c3);
float4 bias : register(c4);
sampler2D image : register(s0);
sampler2D detail : register(s15);

float4 lightmap(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * tex2D(detail, other);
}

float4 addmap(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) + tex2D(detail, other);
}

float4 layer_tint(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * tex2D(detail, other) * scale;
}

float4 layer_first(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * scale * tex2D(detail, other);
}

float4 layer_defined(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * (tex2D(detail, other) * float4(.288, .061, .935, .5));
}

float4 layer_diffuse(float4 color : COLOR0, float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * color * tex2D(detail, other);
}

float4 one_diffuse(float4 color : COLOR0, float2 uv : TEXCOORD0) : COLOR0 {
    return tex2D(image, uv) * color;
}

float4 one_tint(float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(detail, other) * scale;
}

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

// Preserve runtime constants so the same compiled program can change
// the mixing factor without changing either texture binding.
float4 layer_fraction(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * tex2D(detail, other) * frac(abs(scale));
}

float4 select_channels(float4 color : COLOR0) : COLOR0 {
    float4 v = color * scale + bias;
    return v >= 0.0 ? frac(v) : abs(v);
}

float4 metrics(float4 color : COLOR0) : COLOR0 {
    float2 v = color.xy;
    float2 factors = scale.xy;
    return float4(dot(v, factors) + scale.z, color.z / scale.w,
                  rsqrt(abs(bias.z)) * color.w, 1.0);
}

float4 mix_normal(float4 color : COLOR0) : COLOR0 {
    return lerp(float4(normalize(scale.xyz), 1.0), bias, color);
}

float4 last_pixel : register(c223);

float4 mapped_pixel(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    return tex2D(image, uv) * tex2D(detail, other) * last_pixel;
}

float4 mapped_color(float2 other : TEXCOORD1, float4 tint : COLOR0, float2 uv : TEXCOORD0) : COLOR0 {
    return tex2D(image, uv) * (tex2D(detail, other) * tint);
}

float4 mapped_range(float4 tint : COLOR0) : COLOR0 {
    return abs(tint) * last_pixel;
}

bool select_bias : register(b15);
int iterations : register(i15);

float4 mapped_branch_pixel(float2 uv : TEXCOORD0, float2 other : TEXCOORD1) : COLOR0 {
    float4 factor = scale;
    [branch] if (select_bias) {
        factor = bias;
    }
    [loop] for (int i = 0; i < iterations; ++i) {
        factor *= last_pixel;
    }
    return tex2D(image, uv) * tex2D(detail, other) * factor;
}

float4 mapped_diverge(float4 tint : COLOR0) : COLOR0 {
    [branch] if (tint.x < last_pixel.x) {
        [branch] if (tint.y < last_pixel.y) return scale;
        else return bias;
    }
    return last_pixel;
}
