StructuredBuffer<float4> src : register(t0);
RWStructuredBuffer<float4> dst : register(u0);
groupshared float4 tile[24];

[numthreads(6, 4, 1)]
void sharedRow(uint3 id : SV_DispatchThreadID, uint3 local : SV_GroupThreadID,
               uint lane : SV_GroupIndex) {
    uint i = id.y * 24 + id.x;
    tile[lane] = src[i];
    GroupMemoryBarrierWithGroupSync();
    float4 head = tile[local.y * 6];
    dst[i] = tile[lane].wxyz * 0.25 + head.zyxw * 0.5;
}
