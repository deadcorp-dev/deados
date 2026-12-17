// One group per bar. Four lanes emit the corners and lane zero emits
// the two clockwise triangles into a separate range of the same view.
RWByteAddressBuffer mesh : register(u0);
cbuffer Animation : register(b0) {
    uint phase;
};

[numthreads(2, 2, 1)]
void bars(uint3 group : SV_GroupID, uint3 corner : SV_GroupThreadID, uint lane : SV_GroupIndex) {
    uint bar = group.x;
    uint height = (bar ^ phase) + 1;
    uint first = bar * 4;
    uint vertex = (first + lane) * 32;
    uint x = 4 + bar * 7 + corner.x * 5;
    uint y = corner.y ? 32 : 32 - height * 4;
    float4 position = float4(x / 64.0f, y / 32.0f, 0, 1);
    float4 color = float4(1 - bar / 8.0f, height / 8.0f, bar / 4.0f, 1);
    mesh.Store4(vertex, asuint(position));
    mesh.Store4(vertex + 16, asuint(color));
    if (lane == 0) {
        uint indices = 1024 + bar * 24;
        mesh.Store4(indices, first + uint4(0, 1, 2, 2));
        mesh.Store2(indices + 16, first + uint2(1, 3));
    }
}
