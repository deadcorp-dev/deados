StructuredBuffer<uint> a : register(t0);
StructuredBuffer<uint> b : register(t1);
RWStructuredBuffer<uint> dst : register(u0);

[numthreads(8, 1, 1)]
void shiftWords(uint3 id : SV_DispatchThreadID) {
    dst[id.x] = (a[id.x] << b[id.x]) >> id.x;
}
