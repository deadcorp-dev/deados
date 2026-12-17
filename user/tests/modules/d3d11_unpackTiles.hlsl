ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
cbuffer Layout : register(b0) { uint pitch, tileBytes, rowBytes, factor; };

[numthreads(6, 4, 1)]
void unpackTiles(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID,
                 uint3 local : SV_GroupThreadID, uint lane : SV_GroupIndex) {
    uint tile = group.y * pitch + group.x;
    uint address = tile * tileBytes + (local.x * 4 + local.y) * 16;
    uint2 v = src.Load2(address);
    dst.Store2(id.y * rowBytes + id.x * 16 + 4, v.yx * factor + lane);
}
