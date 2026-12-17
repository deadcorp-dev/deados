// Image input and structured buffer output on DirectCompute 4.x.
Texture2D<float4> image : register(t0);
Texture2DArray<float4> layers : register(t127);
SamplerState state : register(s15);
RWStructuredBuffer<uint4> output : register(u0);

[numthreads(8, 8, 1)]
void images(uint3 id : SV_DispatchThreadID) {
    uint index = id.y * 32 + id.x;
    float4 color = image.Load(int3(id.xy, 0), int2(-1, 0));
    output[index] = (uint4)round(color.bgra * 255);
    uint slice = id.x >> 3;
    uint mip = id.y >> 2;
    uint w, h, count, levels;
    layers.GetDimensions(mip, w, h, count, levels);
    output[index + 512] = uint4(w, h, count, levels);
    float4 raw = layers.Load(int4(id.x & 7, id.y & 3, slice, mip));
    output[index + 1024] = (uint4)round(raw * 255);
    float3 coord = float3(float2(id.x & 7, id.y & 3) * float2(0.125, 0.25), slice);
    float4 filtered = layers.SampleLevel(state, coord, 0, int2(1, 0));
    output[index + 1536] = (uint4)round(filtered * 255);
    float3 next = float3(float2(id.x & 3, id.y & 1) * float2(0.25, 0.5), slice);
    float4 coarse = layers.SampleGrad(state, next, float2(0.25, 0), float2(0, 0.5), int2(1, 0));
    output[index + 2048] = (uint4)round(coarse * 255);
}
