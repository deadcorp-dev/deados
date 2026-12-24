Texture3D<float4> image : register(t2);
SamplerState state : register(s15);
RWStructuredBuffer<uint4> output : register(u0);

[numthreads(1,1,1)]
void volumeRead(uint3 id : SV_DispatchThreadID) {
    uint w, h, depth, levels;
    image.GetDimensions(1,w,h,depth,levels);
    output[id.x] = uint4(w,h,depth,levels);
    float4 color = image.Load(int4(1,0,0,1), int3(0,0,2));
    output[id.x+1] = (uint4)round(color * 255);
    color = image.SampleGrad(state,float3(0.25,0.5,0.375),float3(0,0,0.25),float3(0,0,0));
    output[id.x+2] = (uint4)round(color * 255);
}
