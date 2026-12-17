StructuredBuffer<float4> palette : register(t0);
StructuredBuffer<float4> detail : register(t1);
RWStructuredBuffer<float4> dst : register(u0);
cbuffer Layout : register(b0) { uint pitch, row; };

[numthreads(6, 4, 1)]
void groupColor(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID, uint lane : SV_GroupIndex) {
    uint2 pos = group.xy * uint2(6, 4) + local.xy;
    dst[pos.y * row + pos.x] = palette[group.y * pitch + group.x].wzyx + detail[lane].yzwx * 0.25;
}
