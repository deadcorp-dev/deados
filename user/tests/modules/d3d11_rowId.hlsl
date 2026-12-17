StructuredBuffer<uint> src : register(t0);
RWStructuredBuffer<uint> dst : register(u0);
cbuffer Layout : register(b0) { uint width, factor; };

[numthreads(8, 4, 1)]
void rowId(uint3 id : SV_DispatchThreadID) {
    uint i = id.y * width + id.x;
    dst[i] = (src[i] * factor) ^ i;
}
