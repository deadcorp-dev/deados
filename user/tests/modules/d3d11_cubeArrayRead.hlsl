TextureCubeArray<float4> skies : register(t2);
SamplerState state : register(s15);
RWStructuredBuffer<uint4> output : register(u0);

[numthreads(1, 1, 1)]
void cubeArrayRead(uint3 id : SV_DispatchThreadID) {
    uint w, h, count, levels;
    skies.GetDimensions(1, w, h, count, levels);
    output[id.x] = uint4(w, h, count, levels);
    float4 color = skies.SampleLevel(state, float4(-1, -1, -2, 0), 1);
    output[id.x+1] = (uint4)round(color * 255);
    color = skies.SampleGrad(state, float4(2, 1, -1, 1), float3(0, 0, -2), float3(0, -2, 0));
    output[id.x+2] = (uint4)round(color * 255);
}
