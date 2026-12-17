// Write two tables of 32 float4 records relative to the raw output view.
RWByteAddressBuffer tables : register(u0);
cbuffer Palette : register(b0) {
    uint phase;
};

[numthreads(8, 1, 1)]
void palette(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    uint x = i & 7;
    uint y = i >> 3;
    float4 origin = float4(x / 4.0f - 0.96875f, 0.9375f - y / 2.0f, 0, 1);
    float4 color = float4((x ^ phase) / 4.0f, y / 4.0f, (x ^ y) / 8.0f, 1);
    tables.Store4(16 * i, asuint(origin));
    tables.Store4(512 + 16 * i, asuint(color));
}
