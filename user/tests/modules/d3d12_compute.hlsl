// Raw integer and precise float transforms, and a 3D pass over paired records.
#define CS_ROOT "RootConstants(num32BitConstants=2, b1), SRV(t2), UAV(u0)"
#define CS_BUFFER "CBV(b1), SRV(t2), UAV(u0)"
#define CS_TABLE "DescriptorTable(CBV(b1, flags=DESCRIPTORS_VOLATILE, offset=1), " \
    "SRV(t2, flags=DESCRIPTORS_VOLATILE), UAV(u0, flags=DESCRIPTORS_VOLATILE))"

cbuffer Params : register(b1) {
    uint addend;
    uint mask;
};

ByteAddressBuffer src : register(t2);
RWByteAddressBuffer dst : register(u0);

[numthreads(64, 1, 1)]
void raw_cs(uint3 id : SV_DispatchThreadID) {
    uint address = id.x * 4;
    dst.Store(address, (src.Load(address) + addend) ^ mask);
}

[numthreads(64, 1, 1)]
void float_cs(uint3 id : SV_DispatchThreadID) {
    uint address = id.x * 4;
    precise float product = asfloat(src.Load(address)) * asfloat(addend);
    precise float value = product + asfloat(mask);
    dst.Store(address, asuint(value * 2.0f));
}

StructuredBuffer<uint2> pairs : register(t2);
RWStructuredBuffer<uint2> result : register(u0);
groupshared uint2 block[16];

[numthreads(4, 2, 2)]
void pair_cs(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    uint i = id.x + id.y * 8 + id.z * 32;
    block[lane] = pairs[i];
    GroupMemoryBarrierWithGroupSync();
    uint2 other = block[lane ^ 1];
    result[i] = uint2(other.y ^ mask, other.x + addend);
}
