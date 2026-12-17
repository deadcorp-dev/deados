// Each group exchanges words twice. Preserve the first read across a
// barrier so that no lane overwrites a value before all readers finish.
ByteAddressBuffer source : register(t0);
RWByteAddressBuffer destination : register(u0);
groupshared uint tile[32];
cbuffer Layout : register(b0) {
    uint pitch;
    uint distance;
};

[numthreads(8, 4, 1)]
void exchange(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    uint index = id.y * pitch + id.x;
    uint address = index * 4;
    tile[lane] = source.Load(address);
    GroupMemoryBarrierWithGroupSync();
    uint neighbor = tile[(lane + distance) & 31];
    GroupMemoryBarrierWithGroupSync();
    tile[lane] = neighbor ^ index;
    GroupMemoryBarrierWithGroupSync();
    destination.Store(address, tile[lane ^ 31] + neighbor);
}
