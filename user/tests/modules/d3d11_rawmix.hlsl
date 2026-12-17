ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
cbuffer Layout : register(b0) {
    uint skipBytes;
    uint factor;
};

[numthreads(16, 1, 1)]
void rawmix(uint3 id : SV_DispatchThreadID) {
    uint address = id.x * 16;
    uint4 v = src.Load4(address + skipBytes);
    dst.Store2(address + 4, (v.wy ^ factor) + (v.xz >> 5));
}
