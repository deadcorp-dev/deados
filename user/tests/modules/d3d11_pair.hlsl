// Independent component chains using two separately addressed SRVs.
StructuredBuffer<uint4> left : register(t0);
StructuredBuffer<uint4> right : register(t1);
RWStructuredBuffer<uint4> outputWords : register(u0);
cbuffer Options : register(b0) {
    uint4 bias;
};

[numthreads(16, 1, 1)]
void pair(uint3 id : SV_DispatchThreadID) {
    uint4 v = left[id.x].yzwx * right[id.x].wzyx + bias.zwxy;
    outputWords[id.x] = (v.wxyz ^ id.x) + 0x7fffffffu;
}
