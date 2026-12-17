StructuredBuffer<uint> src : register(t0);
RWStructuredBuffer<uint> dst : register(u0);

[numthreads(17, 1, 1)]
void groupRow(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID, uint lane : SV_GroupIndex) {
    uint offset = group.x * 17 + local.x;
    dst[offset] = (src[group.x] ^ src[lane + 23]) + offset;
}
