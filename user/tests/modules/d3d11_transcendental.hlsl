StructuredBuffer<float4> vectors : register(t0);
RWStructuredBuffer<float4> results : register(u0);

[numthreads(8, 1, 1)]
void transcendental(uint3 id : SV_DispatchThreadID) {
    float4 v=vectors[id.x];
    float s,c;
    sincos(v.z,s,c);
    results[id.x]=float4(exp2(v.x),log2(v.y),s,c);
}
