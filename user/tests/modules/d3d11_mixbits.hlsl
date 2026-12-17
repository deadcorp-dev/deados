StructuredBuffer<uint4> left : register(t0);
StructuredBuffer<uint4> right : register(t1);
RWStructuredBuffer<uint4> result : register(u0);
cbuffer Options : register(b0) { uint4 bias; };

[numthreads(16, 1, 1)]
void mixbits(uint3 id : SV_DispatchThreadID) {
    uint4 a = (left[id.x].zxyw ^ bias) * 17u;
    uint4 b = (right[id.x].wzyx + id.x) >> 3;
    result[id.x] = (a ^ b) + bias.yzwx;
}
