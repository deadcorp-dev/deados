// A tiled transform with signed and unsigned sources. Use powers of two
// in the test data so the final stored float bits are reproducible.
StructuredBuffer<uint4> points : register(t0);
RWStructuredBuffer<uint4> mapped : register(u0);
cbuffer Transform : register(b0) {
    float4 scale;
    float4 bias;
    uint pitch;
};

[numthreads(4, 4, 1)]
void transform(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID) {
    uint2 xy = group.xy * 4 + local.xy;
    uint index = xy.y * pitch + xy.x;
    uint4 data = points[index];
    float4 v = float4(asint(data.xy), data.zw);
    float4 cell = float4(group.xy, local.xy);
    v = v * scale + cell;
    [unroll] for (uint j = 0; j < 8; ++j) {
        v = (v.yzwx + bias) * 0.5f + v * scale;
    }
    mapped[index] = uint4(asuint(v.xy), asuint((int)v.z), (uint)v.w);
}
