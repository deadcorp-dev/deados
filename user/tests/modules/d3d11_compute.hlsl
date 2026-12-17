StructuredBuffer<uint> values : register(t0);
RWStructuredBuffer<uint> result : register(u0);
cbuffer Params : register(b0) {
    uint factor;
    uint bias;
};

[numthreads(8, 1, 1)]
void compute(uint3 tid : SV_DispatchThreadID) {
    result[tid.x] = (values[tid.x] * factor + bias) ^ tid.x;
}
