StructuredBuffer<uint> values : register(t0);
RWStructuredBuffer<uint> result : register(u0);

[numthreads(8, 1, 1)]
void bits(uint3 tid : SV_DispatchThreadID) {
    uint shifted = (values[tid.x] >> 3) & 0x07ff0fffu;
    result[tid.x] = ((shifted | 0x00402010u) << 4) + tid.x;
}
