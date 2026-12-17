StructuredBuffer<float4> left : register(t0);
StructuredBuffer<float4> right : register(t1);
RWStructuredBuffer<float4> result : register(u0);
cbuffer Weights : register(b0) { float4 weight; };

[numthreads(16, 1, 1)]
void weightedSum(uint3 id : SV_DispatchThreadID) {
    float4 a = left[id.x].yxwz * weight;
    float4 b = right[id.x].wzyx * weight.zwxy;
    result[id.x] = a + b;
}
