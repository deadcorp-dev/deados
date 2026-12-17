// Rebuild each .dxbc with Windows SDK fxc /nologo /Qstrip_reflect
// /E <entry> /T <profile> /Fo <entry>.dxbc tests.hlsl.
// vertex / vs_4_0, pixel / ps_4_0, compute / cs_4_1.
// Also build vertex and pixel with vs_4_1 and ps_4_1 into <entry>41.dxbc.
struct Varyings {
    float4 position : SV_Position;
    float4 color : COLOR0;
};

Varyings vertex(float4 position : POSITION, float4 color : COLOR0) {
    Varyings result = {position, color};
    return result;
}

float4 pixel(Varyings value) : SV_Target {
    return value.color;
}

StructuredBuffer<uint> source : register(t0);
RWStructuredBuffer<uint> destination : register(u0);

[numthreads(8, 1, 1)]
void compute(uint3 tid : SV_DispatchThreadID) {
    destination[tid.x] = (source[tid.x] * 17u + 91u) ^ tid.x;
}
