// Input and output use raw bit patterns so the host can check signed,
// unsigned and floating-point limits without performing undefined casts.
StructuredBuffer<uint4> bits : register(t0);
RWStructuredBuffer<uint4> converted : register(u0);

[numthreads(8, 1, 1)]
void convert(uint3 id : SV_DispatchThreadID) {
    uint4 v = bits[id.x];
    converted[id.x] = uint4(asuint((int)asfloat(v.x)), (uint)asfloat(v.y),
                            asuint((float)asint(v.z)), asuint((float)v.w));
}
