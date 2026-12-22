TextureCube<float4> environment : register(t2);
SamplerState state : register(s15);
RWStructuredBuffer<uint4> output : register(u0);

[numthreads(1, 1, 1)]
void cubeRead(uint3 id : SV_DispatchThreadID) {
    uint w, h, levels;
    environment.GetDimensions(1, w, h, levels);
    output[id.x] = uint4(w, h, levels, 0);
    float4 color = environment.SampleLevel(state, float3(-1, -1, -2), 1);
    output[id.x+1] = (uint4)round(color * 255);
    color = environment.SampleGrad(state, float3(2, 1, -1), float3(0, 0, -2), float3(0, -2, 0));
    output[id.x+2] = (uint4)round(color * 255);
}
