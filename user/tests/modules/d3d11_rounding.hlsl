StructuredBuffer<float4> fractions : register(t0);
RWStructuredBuffer<float4> rounded : register(u0);

[numthreads(8, 1, 1)]
void rounding(uint3 id : SV_DispatchThreadID) {
    float4 v = fractions[id.x];
    rounded[id.x] = float4(round(v.x), floor(v.y), ceil(v.z), trunc(v.w));
}
