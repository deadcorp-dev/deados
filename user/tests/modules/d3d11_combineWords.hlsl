StructuredBuffer<uint> a : register(t0);
StructuredBuffer<uint> b : register(t1);
RWStructuredBuffer<uint> dst : register(u0);

[numthreads(8, 1, 1)]
void combineWords(uint3 id : SV_DispatchThreadID) {
    dst[id.x] = (a[id.x] + 17u) ^ (b[id.x] * 3u);
}
