// Different lanes take different branches and may also exit the loop
// at different times. All lanes reconverge for the group exchange.
StructuredBuffer<uint4> left : register(t0);
StructuredBuffer<uint4> right : register(t1);
RWStructuredBuffer<uint4> result : register(u0);
groupshared uint4 scratch[16];
cbuffer Settings : register(b0) {
    uint rounds;
};

[numthreads(16, 1, 1)]
void vectors(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    uint4 a = left[id.x];
    uint4 b = right[id.x];
    uint limit = (a.w & 3) + rounds;
    [loop] for (uint j = 0; j < limit; ++j) {
        [branch] if (a.x & 1) {
            a = a.yzwx + b;
        } else {
            a = a.wxyz ^ b;
        }
    }
    scratch[lane] = a;
    GroupMemoryBarrierWithGroupSync();
    result[id.x] = a + scratch[lane ^ 15].wzyx;
}
