struct Pixel {
    float4 position : SV_Position;
    float4 color : COLOR0;
};

Pixel blend_vs(float4 position : POSITION, float4 color : COLOR0) {
    Pixel p;
    p.position = position;
    p.color = color;
    return p;
}

float4 blend_ps(Pixel p) : SV_Target {
    return p.color;
}

float4 product_ps(Pixel p) : SV_Target {
    return p.color.rrgg * p.color.rgrg;
}

Texture1D<float4> ramp : register(t3);
Texture2D<float4> image : register(t3);
SamplerState filtering : register(s2);

Texture2D<float4> other : register(t5);
SamplerState otherFilter : register(s3);

float4 dual_ps(Pixel p) : SV_Target {
    return image.Sample(filtering, p.color.xy) * other.Sample(otherFilter, p.color.yx);
}

float4 tint_first_ps(Pixel p) : SV_Target {
    float4 color = image.Sample(filtering, p.color.xy) * p.color.zwzw;
    return color * other.Sample(otherFilter, p.color.yx);
}

float4 tint_product_ps(Pixel p) : SV_Target {
    return dual_ps(p) * p.color.zwzw;
}

float4 strip_ps(Pixel p) : SV_Target {
    return ramp.Sample(filtering, p.color.x);
}

float4 sample_ps(Pixel p) : SV_Target {
    return image.Sample(filtering, p.color.xy);
}

float4 modulate_ps(Pixel p) : SV_Target {
    return image.Sample(filtering, p.color.xy) * p.color.zwzw;
}

void pair_ps(Pixel p, out float4 first : SV_Target0, out float4 second : SV_Target1) {
    first = p.color;
    second = p.color.bgra * float4(1, 4, 1, 1);
}
