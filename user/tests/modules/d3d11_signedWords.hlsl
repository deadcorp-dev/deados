StructuredBuffer<int> a : register(t0);
StructuredBuffer<int> b : register(t1);
RWStructuredBuffer<int> dst : register(u0);

[numthreads(8, 1, 1)]
void signedWords(uint3 id : SV_DispatchThreadID) {
    dst[id.x] = clamp(a[id.x] >> b[id.x], -617283, 1234567);
}
