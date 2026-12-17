// Independent component chains with a second column and immediate operands.
StructuredBuffer<float4> left : register(t0);
StructuredBuffer<float4> right : register(t1);
RWStructuredBuffer<float4> outputValues : register(u0);
cbuffer Options : register(b0) {
    float4 bias;
};

[numthreads(16, 1, 1)]
void floats(uint3 id : SV_DispatchThreadID) {
    float4 value = left[id.x].yzwx * right[id.x].wzyx + bias.zwxy;
    outputValues[id.x] = value.wxyz * 0.5 + 0.125;
}
