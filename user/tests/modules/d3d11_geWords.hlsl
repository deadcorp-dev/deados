StructuredBuffer<uint> a : register(t0);
StructuredBuffer<uint> b : register(t1);
RWStructuredBuffer<uint> dst : register(u0);

[numthreads(8, 1, 1)]
void geWords(uint3 id : SV_DispatchThreadID) {
    dst[id.x] = (asint(a[id.x]) >= asint(b[id.x]*1234567u)) ? 0xffaabbccu : 0u;
}
