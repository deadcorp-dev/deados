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

Pair directions(float4 position : POSITION0, float2 uv : TEXCOORD0) {
    Pair result;
    result.position = position;
    float3 normal = normalize(adjust.xyz);
    float3 axis = cross(normal, transform[0].xyz);
    float2 split = float2(uv.x >= normal.z, uv.y < -axis.x);
    result.uv = float2(split.x, 1.0 - split.y);
    result.other = uv.yx * (abs(adjust.w) / transform[1].w);
    return result;
}

float4 mapping : register(c255);

struct Mapped {
    float2 transposed : TEXCOORD1;
    float4 position : POSITION0;
    float4 tint : COLOR0;
    float2 uv : TEXCOORD0;
};

Mapped mapped_vertex(float4 position : POSITION0, float2 uv : TEXCOORD0) {
    Mapped v;
    v.position = position;
    v.tint = mapping;
    v.uv = uv;
    v.transposed = uv.yx;
    return v;
}

bool flip : register(b15);

Mapped mapped_branch_vertex(float4 position : POSITION0, float2 uv : TEXCOORD0) {
    Mapped v = mapped_vertex(position, uv);
    [branch] if (flip) {
        v.uv = 1.0 - uv;
    }
    v.tint = float4(uv, 0.0, 1.0);
    return v;
}

int steps : register(i15);
float4 terms[8] : register(c120);
Mapped mapped_loop_vertex(float4 position : POSITION0, float2 uv : TEXCOORD0) {
    Mapped v = mapped_vertex(position, uv);
    [loop] for (int i = 0; i < steps; ++i)
        v.tint += terms[i];
    return v;
}
