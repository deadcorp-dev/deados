StructuredBuffer<uint> values : register(t0);
RWStructuredBuffer<uint> result : register(u0);

[numthreads(8,1,1)]
void icbCompute(uint3 tid : SV_DispatchThreadID) {
    static const uint2 keys[8]={
        uint2(0x7fc00123,3), uint2(0x80000000,5),
        uint2(0xffffffff,7), uint2(0x13579bdf,11),
        uint2(0x01234567,13), uint2(0xff800000,17),
        uint2(0x80000001,19), uint2(0x76543210,23)
    };
    uint i=tid.x&7;
    result[tid.x]=(values[tid.x]^keys[i].x)+keys[(i+3)&7].y;
}
