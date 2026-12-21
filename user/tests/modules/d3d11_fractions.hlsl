StructuredBuffer<float4> vectors : register(t0);
RWStructuredBuffer<float4> results : register(u0);

[numthreads(8, 1, 1)]
void fractions(uint3 id : SV_DispatchThreadID) {
    results[id.x] = frac(vectors[id.x]);
}
