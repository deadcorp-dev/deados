StructuredBuffer<float4> vectors : register(t0);
RWStructuredBuffer<float4> projected : register(u0);

cbuffer Axes : register(b0) {
    float4 horizontal;
    float4 normal;
};
cbuffer Weights : register(b1) {
    float4 factors;
};
cbuffer Exposure : register(b13) {
    float4 levels[6];
};

[numthreads(8, 1, 1)]
void project(uint3 id : SV_DispatchThreadID) {
    float4 v = vectors[id.x];
    projected[id.x] = float4(dot(v.xy, -horizontal.xy),
                            dot(abs(v.xyz), normal.xyz),
                            dot(v, factors),
                            saturate(levels[5].x - abs(v.w)));
}
