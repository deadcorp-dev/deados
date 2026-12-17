StructuredBuffer<float4> left : register(t0);
StructuredBuffer<float4> right : register(t1);
RWStructuredBuffer<float4> result : register(u0);
cbuffer Options : register(b0) { float4 scale; };

[numthreads(16, 1, 1)]
void magnitude(uint3 id : SV_DispatchThreadID) {
    result[id.x] = -abs(left[id.x].yxwz) * abs(scale) - right[id.x].wzyx;
}
