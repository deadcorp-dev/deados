// Exercise both outputs of UDIV before a dependent, in-place swizzle.
StructuredBuffer<uint4> numerators : register(t0);
StructuredBuffer<uint4> controls : register(t1);
RWStructuredBuffer<uint4> result : register(u0);

[numthreads(16, 1, 1)]
void integer(uint3 id : SV_DispatchThreadID) {
    uint4 a = numerators[id.x];
    uint4 b = controls[id.x];
    uint4 divisor = b & 15;
    uint4 q = a / divisor;
    uint4 r = a % divisor;
    int4 x = asint(a);
    int4 y = asint(b);
    int4 lo = min(x,y);
    int4 hi = max(x,y);
    uint4 range = min(a,b) ^ max(a,b).wzyx;
    uint4 signedBits = asuint(lo >> (b & 31)) ^ asuint(-hi);
    result[id.x] = (q ^ r.yzwx) + (x < y ? signedBits : ~range);
}
