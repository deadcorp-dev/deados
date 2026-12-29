ByteAddressBuffer inputWords : register(t0);
RWByteAddressBuffer outputWords : register(u0);

[numthreads(64, 1, 1)]
void packedRaw(uint3 tid : SV_DispatchThreadID) {
    uint address = tid.x * 4;
    outputWords.Store(address, inputWords.Load(address) + 1u);
}
