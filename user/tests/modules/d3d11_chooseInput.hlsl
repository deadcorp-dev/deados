StructuredBuffer<uint> a : register(t0);
StructuredBuffer<uint> b : register(t1);
RWStructuredBuffer<uint> dst : register(u0);

[numthreads(8, 1, 1)]
void chooseInput(uint3 id : SV_DispatchThreadID) {
    dst[id.x] = a[id.x] < 0x91234567u ? 0x1234aaaau : b[id.x] + 17u;
}
