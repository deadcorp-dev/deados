// Update the middle of a structured record without touching the guards.
StructuredBuffer<uint4> left : register(t0);
StructuredBuffer<uint4> right : register(t1);
RWStructuredBuffer<uint4> outputWords : register(u0);

[numthreads(16, 1, 1)]
void fields(uint3 id : SV_DispatchThreadID) {
    uint2 v = left[id.x].zy + uint2(21, 4369);
    outputWords[id.x].yz = v ^ right[id.x].yx;
}
