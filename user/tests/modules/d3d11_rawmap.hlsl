// Load four words from a sliding base and update the two interior words.
ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
cbuffer Layout : register(b0) {
    uint skipBytes;
    uint factor;
};

[numthreads(16, 1, 1)]
void rawmap(uint3 id : SV_DispatchThreadID) {
    uint address = id.x * 16;
    uint4 v = src.Load4(address + skipBytes);
    uint2 result = (v.wy * factor + v.xz) ^ id.x;
    dst.Store2(address + 4, result);
}
