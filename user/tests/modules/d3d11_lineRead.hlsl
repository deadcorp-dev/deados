Texture1DArray<float4> image : register(t2);
SamplerState state : register(s15);
RWStructuredBuffer<uint4> output : register(u0);

[numthreads(1,1,1)]
void lineRead(uint3 id : SV_DispatchThreadID) {
    uint width, layers, levels;
    image.GetDimensions(1,width,layers,levels);
    output[id.x] = uint4(width,layers,levels,0);
    float4 color = image.Load(int3(0,2,1), 1);
    output[id.x+1] = (uint4)round(color * 255);
    color = image.SampleGrad(state,float2(0.375,1),0.25,0);
    output[id.x+2] = (uint4)round(color * 255);
}
