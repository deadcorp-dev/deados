StructuredBuffer<float4> vectors : register(t0);
RWStructuredBuffer<float4> results : register(u0);

[numthreads(8, 1, 1)]
void roots(uint3 id : SV_DispatchThreadID) {
    float4 v=vectors[id.x];
    results[id.x]=float4(sqrt(v.xy),rsqrt(abs(v.z)),-rsqrt(-v.w));
}
