ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
cbuffer Layout : register(b0) { uint pitchIn, pitchOut, start, factor; };

[numthreads(8, 4, 1)]
void rawTile(uint3 id : SV_DispatchThreadID) {
    uint address = id.y * pitchIn + id.x * 16;
    uint4 v = src.Load4(address + start);
    uint transposed = id.x * pitchOut + id.y * 16;
    dst.Store2(transposed + 4, (v.wy * factor) ^ id.y);
}
