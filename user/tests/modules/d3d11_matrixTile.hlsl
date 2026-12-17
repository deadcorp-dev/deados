StructuredBuffer<float4> a : register(t0);
StructuredBuffer<float4> b : register(t1);
RWStructuredBuffer<float4> dst : register(u0);
cbuffer Layout : register(b0) { uint pitchA, pitchB, pitchOut, start; };

[numthreads(8, 4, 1)]
void matrixTile(uint3 id : SV_DispatchThreadID) {
    uint i = id.y * pitchA + id.x;
    uint j = id.x * pitchB + id.y;
    dst[id.y * pitchOut + id.x + start] = a[i].zxyw * 0.5 + b[j].wzyx;
}
