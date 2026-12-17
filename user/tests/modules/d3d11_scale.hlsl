StructuredBuffer<float> source : register(t0);
RWStructuredBuffer<float> result : register(u0);
cbuffer Options : register(b0) { float4 gain; };

[numthreads(8, 1, 1)]
void scale(uint3 id : SV_DispatchThreadID) {
    result[id.x] = source[id.x] * gain.x + gain.z;
}
