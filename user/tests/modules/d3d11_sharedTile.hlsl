StructuredBuffer<uint4> src : register(t0);
RWStructuredBuffer<uint4> dst : register(u0);
groupshared uint4 tile[24];
cbuffer Layout : register(b0) { uint inPitch, outPitch, factor, key; };

[numthreads(6, 4, 1)]
void sharedTile(uint3 id : SV_DispatchThreadID, uint3 local : SV_GroupThreadID,
                uint lane : SV_GroupIndex) {
    tile[lane] = src[id.y * inPitch + id.x].zxyw ^ key;
    GroupMemoryBarrierWithGroupSync();
    uint4 swapped = tile[local.x * 4 + local.y];
    dst[id.y * outPitch + id.x] = swapped * factor + tile[lane].wzyx;
}
