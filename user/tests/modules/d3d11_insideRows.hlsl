StructuredBuffer<uint> src : register(t0);
RWStructuredBuffer<uint> dst : register(u0);
cbuffer Layout : register(b0) { uint width, height, bias; };

[numthreads(8, 4, 1)]
void insideRows(uint3 id : SV_DispatchThreadID) {
    if (id.x < width && id.y < height) {
        uint i = id.y * width + id.x;
        dst[i] = (src[i] + bias) ^ id.y;
    }
}
