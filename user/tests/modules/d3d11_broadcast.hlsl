ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
groupshared uint tile[24];
cbuffer Layout : register(b0) { uint sourcePitch, destPitch, leader, key; };

[numthreads(6, 4, 1)]
void broadcast(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    tile[lane] = src.Load(id.y * sourcePitch + id.x * 16);
    GroupMemoryBarrierWithGroupSync();
    uint v = tile[leader];
    dst.Store(id.y * destPitch + id.x * 16 + 4, (v ^ key) + tile[lane]);
}
