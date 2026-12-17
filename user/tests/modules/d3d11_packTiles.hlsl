StructuredBuffer<uint> src : register(t0);
RWStructuredBuffer<uint> dst : register(u0);
cbuffer Layout : register(b0) { uint width, height, pitch, tileStride; };

[numthreads(6, 4, 1)]
void packTiles(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID,
               uint3 local : SV_GroupThreadID, uint lane : SV_GroupIndex) {
    if (id.x >= width || id.y >= height)
        return;
    uint tile = group.y * pitch + group.x;
    uint key = local.x * 4 + local.y;
    dst[tile * tileStride + lane] = src[id.y * width + id.x] * 13u ^ key;
}
