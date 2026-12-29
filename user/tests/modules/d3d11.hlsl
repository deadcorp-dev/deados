// Compiled on the build host. Both systems receive the same Shader Model 4.1 programs.
struct Vertex {
    float4 position : POSITION;
    float4 color : COLOR0;
};
struct Varyings {
    float4 position : SV_Position;
    float4 color : COLOR0;
};
Varyings packedVertex(Vertex v) {
    Varyings o;
    o.position = v.position;
    o.color = v.color;
    return o;
}
cbuffer Parameters : register(b0) {
    float4 scale;
    float4 offset;
};
Varyings vertex(Vertex v) {
    Varyings o;
    o.position = v.position * scale + offset;
    o.color = v.color;
    return o;
}
Varyings instanced(float4 local : POSITION, float4 origin : ORIGIN, float4 color : COLOR0) {
    Varyings o;
    o.position = (local + origin) * scale + offset;
    o.color = color;
    return o;
}
float4 pixel(Varyings input) : SV_Target {
    return input.color.bgra * scale;
}

Texture2DMS<float4, 4> fixedMS : register(t3);
Texture2DMS<float4> dynamicMS : register(t5);
float4 sampleNumber(uint index : SV_SampleIndex) : SV_Target {
    return float4(float(index),0,0,16) / 16;
}

float4 sampleColor(float4 pos : SV_Position, sample float4 color : COLOR0) : SV_Target {
    return color;
}

float4 sampleLinear(float4 pos : SV_Position, sample noperspective float4 color : COLOR0) : SV_Target {
    return color;
}

float4 sampleMixed(Varyings v, uint index : SV_SampleIndex) : SV_Target {
    return float4(v.color.x, float(index)*0.0625, 0, 1);
}

float4 sampleAlpha(uint index : SV_SampleIndex) : SV_Target {
    return float4(float(index)*0.25, 0, 1, float(index)*0.5);
}

struct Coverage {
    float4 color : SV_Target;
    uint mask : SV_Coverage;
};

Coverage outputCoverage() {
    Coverage c;
    c.color = float4(0,1,0,0);
    c.mask = asuint(scale.x);
    return c;
}

Coverage sampleCoverage(uint index : SV_SampleIndex) {
    Coverage c;
    c.color = float4(float(index)*0.25,0,1,1);
    c.mask = 0x44u >> index;
    return c;
}

uint depthCoverage() : SV_Coverage {
    return asuint(scale.x);
}

void selectedCoverage(uint index : SV_SampleIndex, out float4 first : SV_Target0,
                      out float4 second : SV_Target1, out uint mask : SV_Coverage) {
    first = float4(1,0,0,1);
    second = float4(0,0,1,1);
    mask = (1u << index) & asuint(scale.x);
}

float4 inputCoverage(uint mask : SV_Coverage) : SV_Target {
    return float4(float(mask),0,0,1);
}

float4 centroidColor(float4 pos : SV_Position, centroid float4 color : COLOR0) : SV_Target {
    return color;
}

float4 centroidLinear(float4 pos : SV_Position, centroid noperspective float4 color : COLOR0) : SV_Target {
    return color;
}

float4 pixelLinear(float4 pos : SV_Position, noperspective float4 color : COLOR0) : SV_Target {
    return color;
}

float4 centroidMixed(float4 pos : SV_Position, centroid float4 color : COLOR0,
                     uint index : SV_SampleIndex) : SV_Target {
    return float4(color.xy, float(index)*0.25, 1);
}

float4 centroidGradient(float4 pos : SV_Position, centroid float4 color : COLOR0) : SV_Target {
    return ddx(color.xxxx);
}

float4 centroidMask(float4 pos : SV_Position, centroid float4 color : COLOR0,
                    out uint mask : SV_Coverage) : SV_Target {
    mask = 4;
    return color;
}

float4 pixelPosition(float4 p : SV_Position) : SV_Target {
    return p * float4(0.0625,0.0625,1,0.5);
}

float4 positionXY(float4 p : SV_Position) : SV_Target {
    return p.xyxy * 0.03125;
}

float4 centroidPosition(centroid noperspective float4 p : SV_Position) : SV_Target {
    return p * float4(0.0625,0.0625,1,0.5);
}

float4 positionDelta(float4 p : SV_Position) : SV_Target {
    return float4(ddx(p.xy), ddy(p.xy));
}

float4 samplePosition(sample noperspective float4 p : SV_Position) : SV_Target {
    return p * float4(0.0625,0.0625,1,0.5);
}

float4 mixedPosition(float4 p : SV_Position, uint index : SV_SampleIndex) : SV_Target {
    return float4(p.xy * 0.0625, float(index)*0.25, 1);
}

float4 faceColor(bool front : SV_IsFrontFace) : SV_Target {
    return front ? float4(1,0,0,1) : float4(0,0,1,1);
}

float4 faceTint(float4 p : SV_Position, float4 color : COLOR0,
                bool front : SV_IsFrontFace) : SV_Target {
    return front ? color : color.bgra;
}

float4 faceBits(bool front : SV_IsFrontFace) : SV_Target {
    return float(front);
}

float4 faceSample(bool front : SV_IsFrontFace, uint index : SV_SampleIndex) : SV_Target {
    return float4(front ? 1 : 0, float(index)*0.25, front ? 0 : 1, 1);
}

float4 faceMask(bool front : SV_IsFrontFace, out uint mask : SV_Coverage) : SV_Target {
    mask = front ? 0xau : 0x5u;
    return float4(1,1,0,1);
}

float4 primitiveColor(uint id : SV_PrimitiveID) : SV_Target {
    return float4(float(id), 0, 0, 16) / 16;
}

float4 primitiveSample(uint id : SV_PrimitiveID, uint sampleID : SV_SampleIndex,
                       bool front : SV_IsFrontFace) : SV_Target {
    return float4(float(id) * 0.0625, float(sampleID) * 0.25, float(front), 1);
}

struct PrimitiveVertex {
    float4 position : SV_Position;
    uint id : SV_PrimitiveID;
};

[maxvertexcount(4)]
void primitiveStrip(triangle Varyings v[3], uint id : SV_PrimitiveID,
                    inout TriangleStream<PrimitiveVertex> stream) {
    PrimitiveVertex o;
    o.position = v[0].position;
    o.id = id;
    stream.Append(o);
    o.position = v[1].position;
    o.id = 7;
    stream.Append(o);
    o.position = v[2].position;
    o.id = 11;
    stream.Append(o);
    o.position = v[1].position + offset;
    o.id = 13;
    stream.Append(o);
}

float4 primitiveOutput(PrimitiveVertex v) : SV_Target {
    return float4(float(v.id), 0, 0, 16) / 16;
}

float writeDepth() : SV_Depth {
    return scale.x;
}

float4 colorDepth(out float z : SV_Depth) : SV_Target {
    z = scale.x;
    return float4(1,0,0,0);
}

float4 rampDepth(float4 p : SV_Position, out float z : SV_Depth) : SV_Target {
    z = p.x * scale.y + scale.z;
    return float4(0,1,0,1);
}

float4 sampleDepth(uint i : SV_SampleIndex, out float z : SV_Depth) : SV_Target {
    z = float(i) * 0.25;
    return float4(0,0,1,1);
}

float4 maskedDepth(out float z : SV_Depth, out uint mask : SV_Coverage) : SV_Target {
    z = scale.x;
    mask = asuint(scale.w);
    return float4(0,1,0,0);
}

Texture2D<float4> cutout : register(t4);
SamplerState cutoutSampler : register(s1);

float4 alphaClip(Varyings v) : SV_Target {
    float4 color = cutout.Sample(cutoutSampler, v.color.xy);
    clip(color.a - scale.x);
    return color;
}

float4 vectorClip(Varyings v) : SV_Target {
    clip(v.color.xy - scale.xy);
    return float4(1,0,0,1);
}

float4 discardFace(bool front : SV_IsFrontFace) : SV_Target {
    if (!front) discard;
    return float4(0,1,0,1);
}

void discardOnly(float4 p : SV_Position) {
    clip(p.x - 12.5);
}

float4 discardGradient(float4 p : SV_Position) : SV_Target {
    clip(p.x - 11.5);
    clip(13.5 - p.y);
    return float4(ddx(p.x), ddy(p.y), 0, 1);
}

float4 discardAll() : SV_Target {
    discard;
    return float4(1,0,0,1);
}

float4 discardZero() : SV_Target {
    if (!asuint(scale.x)) discard;
    return float4(1,0,1,1);
}

float4 discardGE(Varyings v) : SV_Target {
    if (v.color.x>=scale.y) discard;
    return float4(0,0,1,1);
}

float4 discardSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage, out float z : SV_Depth) : SV_Target {
    if (i & 1u) discard;
    mask = asuint(scale.w);
    z = scale.x;
    return float4(0,0,1,1);
}

float4 branchTexture(Varyings v) : SV_Target {
    float4 color = float4(1,0,1,1);
    [branch] if (v.color.x >= 0.1875)
        color = cutout.SampleLevel(cutoutSampler,v.color.xy,0);
    return color;
}

float4 branchNested(float4 p : SV_Position) : SV_Target {
    float4 c;
    [branch] if (p.x < 11.5) {
        [branch] if (p.y < 11.5) c = float4(1,0,0,1);
        else c = float4(0,1,0,1);
    } else {
        c = float4(0,0,1,1);
        [branch] if (p.y >= 11.5) c = float4(1,1,0,1);
    }
    return c;
}

float4 branchZero() : SV_Target {
    float4 c;
    [branch] if (!asuint(scale.x)) c = float4(1,0,0,1);
    else c = float4(0,0,1,1);
    return c;
}

float4 branchGradient(float4 p : SV_Position) : SV_Target {
    float x;
    [branch] if (p.x < 11.5) x = 0;
    else x = 1;
    return float4(ddx(x),x,0,1);
}

float4 branchDepth(float4 p : SV_Position, out float z : SV_Depth) : SV_Target {
    [branch] if (p.x < 13.5) {
        z = 0.125;
        clip(p.y - 11.5);
    } else {
        z = 0.75;
    }
    return float4(1,0,1,1);
}

float4 branchSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    float4 c;
    [branch] if (i & 1u) {
        mask = 8;
        c = float4(1,0,0,1);
    } else {
        mask = 1;
        c = float4(0,1,0,1);
    }
    return c;
}

Varyings branchVertex(Vertex v) {
    Varyings o;
    o.position = v.position * scale + offset;
    [branch] if (v.color.x >= 0.5) o.color = v.color.bgra;
    else o.color = v.color;
    return o;
}

[maxvertexcount(3)]
void branchGeometry(triangle Varyings v[3], uint id : SV_PrimitiveID,
                    inout TriangleStream<Varyings> stream) {
    [branch] if (id) {
        [unroll] for (uint i=0; i<3; ++i) stream.Append(v[i]);
    }
}

float4 returnNested(float4 p : SV_Position) : SV_Target {
    [branch] if (p.x < 13.5) {
        [branch] if (p.y < 11.5) return float4(1,0,0,1);
        [branch] if (p.x < 11.5) return float4(0,1,0,1);
    } else {
        [branch] if (p.y < 11.5) return float4(1,1,0,1);
    }
    return float4(0,0,ddx(p.x),1);
}

float4 returnZero() : SV_Target {
    [branch] if (!asuint(scale.x)) return float4(1,0,0,1);
    return float4(0,0,1,1);
}

float4 returnTexture(Varyings v) : SV_Target {
    [branch] if (v.color.x < 0.1875) return float4(1,0,1,1);
    return cutout.Sample(cutoutSampler,v.color.xy);
}

float4 returnDepth(float4 p : SV_Position, out float z : SV_Depth) : SV_Target {
    [branch] if (p.x >= 13.5) {
        z = 0.75;
        return float4(1,0,1,1);
    }
    clip(p.y - 11.5);
    z = 0.125;
    return float4(1,0,1,1);
}

float4 returnSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    [branch] if (i & 1u) {
        mask = 8;
        return float4(1,0,0,1);
    }
    mask = 1;
    return float4(0,1,0,1);
}

Varyings returnVertex(Vertex v) {
    Varyings o;
    o.position = v.position * scale + offset;
    o.color = v.color;
    [branch] if (v.color.x < 0.5) return o;
    o.color = v.color.bgra;
    return o;
}

[maxvertexcount(3)]
void returnGeometry(triangle Varyings v[3], uint id : SV_PrimitiveID,
                    inout TriangleStream<Varyings> stream) {
    [branch] if (!id) return;
    [unroll] for (uint i=0; i<3; ++i) stream.Append(v[i]);
}

float4 loopColor(float4 p : SV_Position) : SV_Target {
    float x=0;
    [loop] for (int i=0; i<4; ++i) {
        if (p.x < 10.0 + i) break;
        x+=0.25;
    }
    return float4(x,ddx(x),0,1);
}

float4 loopSkip(float4 p : SV_Position) : SV_Target {
    float x=0;
    [loop] for (int i=0; i<4; ++i) {
        if (p.x >= 10.0 + i) continue;
        x+=0.25;
    }
    return float4(0,x,0,1);
}

float4 loopNested(float4 p : SV_Position) : SV_Target {
    float x=0;
    [loop] for (int i=0; i<3; ++i) {
        [loop] for (int j=0; j<2; ++j) {
            if (p.x < 10.0 + j) break;
            x+=0.125;
        }
    }
    return float4(0,x,0,1);
}

Varyings loopVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=0;
    [loop] for (int i=0;i<4;i++) o.color+=0.125*v.color;
    return o;
}

[maxvertexcount(3)]
void loopGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [loop] for (int i=0;i<3;i++) {
        stream.Append(v[i]);
    }
}

float4 loopSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    float x=0;
    [loop] for (uint j=0;j<4;j++) {
        if (j>=i) break;
        x+=0.25;
    }
    mask=1u<<i;
    return float4(x,0,0,1);
}

float4 loopReturn(float4 p : SV_Position) : SV_Target {
    [loop] for (int i=0;i<4;i++) {
        if (p.y < 10.0 + i) return float4(1,0,0,1);
        if (p.x < 10.0 + i) break;
    }
    return float4(0,1,0,1);
}

float4 loopTexture(Varyings v) : SV_Target {
    float4 color=0;
    [loop] for (int i=0;i<4;++i) {
        if (v.color.x*8 < i) break;
        color=cutout.SampleLevel(cutoutSampler,float2((i+0.5)*0.25,0),0);
    }
    return color;
}

float4 switchColor(float4 p : SV_Position) : SV_Target {
    float x;
    [forcecase] switch (uint(p.x)) {
        case 10: x=0; break;
        case 11:
        case 13: x=0.25; break;
        case 12: x=0.5; break;
        default: x=1; break;
    }
    return float4(x,ddx(x),0,1);
}

float4 switchBits() : SV_Target {
    float4 color=float4(0,0,1,1);
    [forcecase] switch (asuint(scale.x)) {
        case 0: color=float4(1,0,0,1); break;
        case 0x80000000u: color=float4(0,1,0,1); break;
        case 0xffffffffu: color=float4(1,1,0,1); break;
    }
    return color;
}

float4 switchNested(float4 p : SV_Position) : SV_Target {
    float4 color;
    [forcecase] switch (int(p.x)-11) {
        case -1:
            [forcecase] switch (uint(p.y)) {
                case 10: color=float4(1,0,0,1); break;
                case 11: color=float4(0,1,0,1); break;
                default: color=float4(1,1,0,1); break;
            }
            break;
        case 0: color=float4(0,0,1,1); break;
        default: color=float4(0,1,1,1); break;
    }
    return color;
}

float4 switchLoop(float4 p : SV_Position) : SV_Target {
    float x=0;
    [loop] for (int i=0;i<4;i++) {
        [forcecase] switch (int(p.x)+i) {
            case 11: x+=0.125; break;
            case 12: x+=0.25; break;
            case 14: return float4(1,0,0,1);
            default: break;
        }
        x+=0.125;
    }
    return float4(0,x,0,1);
}

float4 switchTexture(Varyings v) : SV_Target {
    [forcecase] switch (uint(v.color.x*8)) {
        case 0: return float4(0,1,1,1);
        case 1:
        case 3: return cutout.SampleLevel(cutoutSampler,v.color.xy,0);
        default: return float4(1,1,0,1);
    }
}

float4 switchLoopInside(float4 p : SV_Position) : SV_Target {
    float x=0;
    [forcecase] switch (int(p.y)) {
        case 10:
            [loop] for (int i=0;i<4;i++) {
                if (p.x < 10.0 + i) break;
                x+=0.25;
            }
            break;
        case 11: x=1; break;
        default: break;
    }
    return float4(x,0,0,1);
}

float4 switchClip(float4 p : SV_Position, out float z : SV_Depth) : SV_Target {
    float4 color;
    [forcecase] switch (uint(p.x)) {
        case 10: z=0.25; color=float4(0,1,1,1); break;
        case 11: clip(p.y-11.5); z=0.5; color=float4(1,1,0,1); break;
        default: z=0.75; color=float4(1,0,0,1); break;
    }
    return color;
}

float4 switchSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    float4 color;
    [forcecase] switch (i) {
        case 0:
        case 3: mask=9; color=float4(1,0,0,1); break;
        case 1: mask=2; color=float4(0,1,0,1); break;
        default: mask=0; color=float4(0,0,1,1); break;
    }
    return color;
}

Varyings switchVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    [forcecase] switch (asuint(v.color.x)) {
        case 0: o.color=v.color; break;
        case 0x3f800000u: o.color=v.color.bgra; break;
        default: o.color=0; break;
    }
    return o;
}

[maxvertexcount(3)]
void switchGeometry(triangle Varyings v[3],uint id : SV_PrimitiveID,inout TriangleStream<Varyings> stream) {
    [forcecase] switch (id) {
        case 0: return;
        case 1: break;
        case 2: return;
    }
    [unroll] for (int i=0;i<3;i++) stream.Append(v[i]);
}

float4 dotColor(Varyings v) : SV_Target {
    return float4(dot(v.color.xy,float2(.5,.25)),
                  dot(v.color.wyx,float3(.25,.5,.125)),
                  dot(v.color.wzyx,float4(.125,.25,.125,.25)),1);
}

float4 dotLighting(Varyings v) : SV_Target {
    float a=saturate(dot(abs(scale.xyz),float3(2,-.5,.25)));
    float b=saturate(dot(-abs(scale.wy),float2(-.5,.25)));
    float c=saturate(dot(-scale.wzyx,float4(.25,.125,-.5,.25)));
    return float4(a,b,c,1);
}

float4 dotDepth(Varyings v,out float depth : SV_Depth) : SV_Target {
    depth=dot(v.color.xyw,float3(.5,.25,.125));
    return float4(1,1,0,1);
}

float4 dotTexture(Varyings v) : SV_Target {
    float4 t=cutout.SampleLevel(cutoutSampler,v.color.xy,0);
    float gray=dot(t.xyz,float3(.5,.25,.125));
    return float4(gray,t.a,gray,1);
}

float4 dotSample(uint i : SV_SampleIndex) : SV_Target {
    float f=dot(float2(float(i),1),float2(.25,.125));
    return float4(f,0,0,1);
}

Varyings dotVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=dot(v.color.xyw,float3(.5,.25,.125));
    return o;
}

[maxvertexcount(3)]
void dotGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=dot(o.color.wzyx,float4(.125,.25,.125,.25));
        stream.Append(o);
    }
}

float4 rootNormal(Varyings v) : SV_Target {
    return float4(normalize(v.color.xy),length(v.color.xy),1);
}

float4 rootInverse() : SV_Target {
    return rsqrt(scale.wzyx);
}

float4 rootClamp() : SV_Target {
    return clamp(rsqrt(abs(scale)),.25,.75);
}

float4 rootSigned() : SV_Target {
    return saturate(sqrt(-scale.yzwx));
}

float4 rootDepth(Varyings v,out float depth : SV_Depth) : SV_Target {
    depth=sqrt(v.color.x);
    return float4(1,1,0,1);
}

float4 rootTexture(Varyings v) : SV_Target {
    float4 t=cutout.SampleLevel(cutoutSampler,v.color.xy,0);
    return float4(sqrt(t.w),t.x,sqrt(t.w),1);
}

float4 rootSample(uint i : SV_SampleIndex) : SV_Target {
    return float4(rsqrt(float(i)+1),0,0,1);
}

Varyings rootVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=.5*length(v.color);
    return o;
}

[maxvertexcount(3)]
void rootGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=normalize(o.color);
        stream.Append(o);
    }
}

float4 fracModes() : SV_Target {
    float4 v=float4(round(scale.x),floor(scale.y),ceil(scale.z),trunc(scale.w));
    return v*.125+.5;
}

float4 fracWrap(Varyings v) : SV_Target {
    return frac(v.color.xyyx*float4(4,2,-2,-4));
}

float4 fracMirror() : SV_Target {
    return frac(-abs(scale.wzyx));
}

float4 fracDepth(Varyings v,out float depth : SV_Depth) : SV_Target {
    depth=frac(-4*v.color.x);
    return float4(1,1,0,1);
}

float4 fracTexture(Varyings v) : SV_Target {
    float2 uv=frac(v.color.xy*float2(2,1)+float2(-.5,0));
    return cutout.SampleLevel(cutoutSampler,uv,0);
}

float4 fracSample(uint i : SV_SampleIndex) : SV_Target {
    return float4(frac(-.375*float(i)),0,0,1);
}

Varyings fracVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=frac(v.color*float4(-.25,-.5,-.75,-.875));
    return o;
}

[maxvertexcount(3)]
void fracGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=ceil(abs(o.color.yxww));
        stream.Append(o);
    }
}

float4 cmpPairs() : SV_Target {
    return float4(scale.x==scale.y,scale.x!=scale.y,scale.x<scale.y,scale.x>=scale.y);
}

float4 cmpVector() : SV_Target {
    return abs(scale.wzyx)==-scale ? float4(.25,.5,.75,1) : float4(1,.75,.5,.25);
}

float4 cmpGate(Varyings v) : SV_Target {
    [branch] if (-abs(v.color.y)==-v.color.x) return float4(1,0,0,1);
    return float4(0,1,0,1);
}

float4 cmpClip(Varyings v,out float depth : SV_Depth) : SV_Target {
    if (v.color.x!=v.color.y) discard;
    depth=v.color.x==.1875 ? .75 : .25;
    return float4(1,1,0,1);
}

float4 cmpTexture(Varyings v) : SV_Target {
    float4 t=cutout.SampleLevel(cutoutSampler,v.color.xy,0);
    return t.r==t.b ? float4(0,1,1,1) : t;
}

float4 cmpSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    float f=float(i);
    mask=f!=2 ? 0xffffffffu : 0u;
    return float4(f==1,1,f>=3,1);
}

Varyings cmpVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=v.color!=float4(1,0,0,1) ? float4(.25,.5,.75,1) : float4(1,.5,.25,1);
    return o;
}

[maxvertexcount(3)]
void cmpGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=o.color.x==o.color.y ? float4(1,0,0,1) : o.color.yxzw;
        stream.Append(o);
    }
}

float4 icPairs() : SV_Target {
    uint x=asuint(scale.x),y=asuint(scale.y);
    return float4(x==y,x!=y,asint(x)<asint(y),x<y);
}

float4 icVector() : SV_Target {
    return asuint(scale.wzyx)<asuint(scale) ? float4(.25,.5,.75,1) : float4(1,.75,.5,.25);
}

float4 icSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    mask=i!=2 ? 0xffffffffu : 0u;
    return float4(i==1,1,i>=3,1);
}

Varyings icVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=asuint(v.color)!=asuint(float4(1,0,0,1)) ? float4(.25,.5,.75,1) : float4(1,.5,.25,1);
    return o;
}

[maxvertexcount(3)]
void icGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=asint(o.color.x)<asint(o.color.y) ? float4(1,0,0,1) : o.color.yxzw;
        stream.Append(o);
    }
}

float4 icLoop(Varyings v) : SV_Target {
    float4 color=v.color;
    [loop] for (int i=-2;i!=2;++i) color.xy+=.125;
    return color;
}

float4 bwShift() : SV_Target {
    uint x=asuint(scale.x),k=asuint(scale.y);
    uint4 words=uint4(asint(x)>>k,x>>k,x<<k,x^asuint(scale.z));
    return ((words>>asuint(scale.w))&255u)*(1.0/255);
}

float4 bwLogic() : SV_Target {
    uint x=asuint(scale.x),y=asuint(scale.y);
    uint4 words=uint4(x&y,x|y,~x,x^y);
    return ((words>>asuint(scale.w))&255u)*(1.0/255);
}

float4 bwVector() : SV_Target {
    return asfloat(asint(scale.wzyx)>>asuint(scale.y));
}

float4 bwLoop(Varyings v) : SV_Target {
    float4 color=v.color;
    [loop] for (int n=-16;n!=-1;n>>=1) color.xy+=.125;
    return color;
}

Varyings bwVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    uint4 bits=(~asuint(v.color))&0x3f800000u;
    o.color=asfloat(bits|uint4(0,0,0,0x3f800000u));
    return o;
}

[maxvertexcount(3)]
void bwGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        uint4 bits=asuint(asint(asuint(o.color)<<2)>>31);
        o.color=asfloat((bits.yxzw^uint4(0,0xffffffffu,0,0))&0x3f800000u);
        stream.Append(o);
    }
}

float4 bwSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    mask=(1u<<i)^10u;
    return float4(i==0,1,i==2,1);
}

float4 imProducts() : SV_Target {
    uint x=asuint(scale.x),y=asuint(scale.y),z=asuint(scale.z);
    uint4 words=uint4(x*y,x*z+y,asint(x)*-asint(y)+asint(z),-asint(x));
    return ((words>>asuint(scale.w))&255u)*(1.0/255);
}

float4 imBounds() : SV_Target {
    uint x=asuint(scale.x),y=asuint(scale.y);
    uint4 words=uint4(min(asint(x),asint(y)),max(asint(x),asint(y)),min(x,y),max(x,y));
    return ((words>>asuint(scale.w))&255u)*(1.0/255);
}

float4 imDivide() : SV_Target {
    uint x=asuint(scale.x),y=asuint(scale.y);
    uint4 words=uint4(x/y,x%y,y/x,y%x);
    return ((words>>asuint(scale.w))&255u)*(1.0/255);
}

float4 imVector() : SV_Target {
    return asfloat(asint(scale.wzyx)*asint(scale));
}

float4 imLoop(Varyings v) : SV_Target {
    float4 color=v.color;
    [loop] for (int n=1;n<81;n*=3) color.xy+=.125;
    return color;
}

Varyings imVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    int4 bits=asint(v.color);
    o.color=asfloat(max(-bits,-1065353216));
    return o;
}

[maxvertexcount(3)]
void imGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=asfloat(min(-asint(o.color.yxzw),1065353216));
        stream.Append(o);
    }
}

float4 imSample(uint i : SV_SampleIndex, out uint mask : SV_Coverage) : SV_Target {
    mask=i*3+1;
    return float4(i==0,1,i==2,1);
}

float4 trExp() : SV_Target {
    return exp2(scale);
}

float4 trLog() : SV_Target {
    return log2(scale);
}

float4 trSin() : SV_Target {
    return sin(scale);
}

float4 trCos() : SV_Target {
    return cos(scale);
}

float4 trPair() : SV_Target {
    float4 s,c;
    sincos(scale.wzyx,s,c);
    return s*.25+c*.5;
}

float4 trMods() : SV_Target {
    return float4(saturate(exp2(-abs(scale.x))),saturate(log2(abs(scale.y))),
                  saturate(sin(-scale.z)),saturate(cos(scale.w)));
}

float4 trPower(Varyings v) : SV_Target {
    return float4(pow(abs(v.color.xy),1.5),0,1);
}

Varyings trVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=exp2(v.color);
    return o;
}

[maxvertexcount(3)]
void trGeometry(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=log2(o.color.yxzw);
        stream.Append(o);
    }
}

float4 trSample(uint i : SV_SampleIndex) : SV_Target {
    float s,c;
    sincos(float(i),s,c);
    return float4(s,c,0,1);
}

[maxvertexcount(3)]
void gaGeometryDivide(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=(o.color+float4(.25,.5,.75,1))/(o.color.wwww+1);
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gaGeometrySigned(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        int4 t=int4(o.color*4-1.75);
        o.color=float4(t+1)*.25;
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gaGeometryUnsigned(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        uint4 t=uint4(o.color*8-2.25);
        o.color=float4(t)*.125;
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gaGeometryClamp(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=saturate(-abs(o.color.yxzw)*2+float4(1,.75,.5,2));
        stream.Append(o);
    }
}

Varyings gaVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=saturate(abs(v.color)*1.5-.25);
    return o;
}

float4 gaPixel(Varyings v) : SV_Target {
    return saturate(abs(v.color.yxzw)*2-.25);
}

float4 gaSample(uint i : SV_SampleIndex) : SV_Target {
    return saturate(float4(i,3-i,2,4)*.5-.25);
}

float4 trDepth(Varyings v,out float depth : SV_Depth) : SV_Target {
    depth=sin(v.color.x);
    return float4(1,1,0,1);
}

float4 msRead() : SV_Target {
    return fixedMS.Load(int2(11,11), 1).bgra;
}
float4 msOffset() : SV_Target {
    return dynamicMS.Load(asint(scale.xy), asint(scale.z), int2(1,-1));
}
float4 msInfo() : SV_Target {
    uint w, h, samples;
    dynamicMS.GetDimensions(w,h,samples);
    return float4(w,h,samples,256) / 256;
}
Varyings msVertex(Vertex v) {
    Varyings o = vertex(v);
    o.color = dynamicMS.Load(int2(11,11), 2) * v.color;
    return o;
}

Texture2D<float4> image : register(t0);
SamplerState filtering : register(s0);

Texture2D<float> shadowMap : register(t6);
SamplerComparisonState shadowTest : register(s2);

float4 shadowRead() : SV_Target {
    return shadowMap.Load(int3(0,0,0));
}
float4 shadowCompare() : SV_Target {
    return shadowMap.SampleCmp(shadowTest, scale.xy, scale.z);
}
float4 shadowOffset() : SV_Target {
    return shadowMap.SampleCmpLevelZero(shadowTest, scale.xy, scale.z, int2(1,0));
}
float4 shadowLinear() : SV_Target {
    return shadowMap.SampleLevel(filtering, scale.xy, 0);
}
Varyings shadowVertex(Vertex v) {
    Varyings o = vertex(v);
    o.color = v.color * shadowMap.SampleCmpLevelZero(shadowTest, offset.zw, 0.125);
    return o;
}
float4 shadowMS() : SV_Target {
    return float4(dynamicMS.Load(int2(1,0), 0).r, dynamicMS.Load(int2(1,0), 1).r, 0, 1);
}

Texture2DArray<float> cascadeMap : register(t7);
Texture2DMSArray<float> cascadeMS : register(t8);
float4 cascadeRead() : SV_Target {
    return cascadeMap.Load(asint(scale));
}
float4 cascadeTest() : SV_Target {
    return cascadeMap.SampleCmpLevelZero(shadowTest, scale.xyz, scale.w);
}
float4 cascadeMSRead() : SV_Target {
    return cascadeMS.Load(asint(scale.xyz), asint(scale.w));
}

float4 textured(Varyings input) : SV_Target {
    return image.Sample(filtering, input.color.xy) * scale;
}

struct Targets {
    float4 shaded : SV_Target0;
    float4 material : SV_Target1;
};

Targets layered(Varyings input) {
    Targets result;
    result.shaded = image.SampleLevel(filtering, input.color.xy, offset.x) * scale;
    result.material = scale;
    return result;
}

struct ViewportVertex {
    float4 position : SV_Position;
    uint vp : SV_ViewportArrayIndex;
};

[maxvertexcount(3)]
void viewportTriangle(triangle Varyings v[3], inout TriangleStream<ViewportVertex> stream) {
    ViewportVertex o;
    [unroll] for (uint i = 0; i < 3; ++i) {
        o.position = v[i].position;
        o.vp = asuint(scale.x);
        stream.Append(o);
    }
}

float4 viewportColor(ViewportVertex v) : SV_Target {
    return float4(float(v.vp), 0, 0, 16) / 16;
}

struct MultiViewVertex {
    float4 position : SV_Position;
    float4 color : COLOR0;
    uint layer : SV_RenderTargetArrayIndex;
    uint vp : SV_ViewportArrayIndex;
};

[maxvertexcount(4)]
void viewportStrip(triangle Varyings v[3], inout TriangleStream<MultiViewVertex> stream) {
    MultiViewVertex o;
    o.color = v[0].color;
    o.position = v[0].position;
    o.layer = asuint(scale.z);
    o.vp = asuint(scale.x);
    stream.Append(o);
    o.position = v[1].position;
    o.layer = asuint(scale.w);
    o.vp = asuint(scale.y);
    stream.Append(o);
    o.position = v[2].position;
    o.layer = 0;
    o.vp = 0;
    stream.Append(o);
    o.position = v[1].position + offset;
    o.layer = 0;
    o.vp = 0;
    stream.Append(o);
}

float4 multiViewColor(MultiViewVertex v) : SV_Target {
    return float4(float(v.vp), float(v.layer), 0, 16) / 16;
}

struct LayerVertex {
    float4 position : SV_Position;
    float4 color : COLOR0;
    uint layer : SV_RenderTargetArrayIndex;
};

[maxvertexcount(4)]
void layerStrip(triangle Varyings v[3], inout TriangleStream<LayerVertex> stream) {
    LayerVertex o;
    o.color = v[0].color;
    o.position = v[0].position;
    o.layer = asuint(scale.x);
    stream.Append(o);
    o.position = v[1].position;
    o.layer = asuint(scale.y);
    stream.Append(o);
    o.position = v[2].position;
    o.layer = 53;
    stream.Append(o);
    o.position = v[1].position + offset;
    o.layer = 78;
    stream.Append(o);
}

float4 layerColor(LayerVertex v) : SV_Target {
    return v.color * (float(v.layer) * 0.125);
}

[maxvertexcount(6)]
void geometry(triangle Varyings v[3], inout TriangleStream<Varyings> stream) {
    Varyings o;
    [unroll] for (uint i = 0; i < 3; ++i) {
        o.position = v[i].position * scale + offset;
        o.color = v[i].color;
        stream.Append(o);
    }
    stream.RestartStrip();
    [unroll] for (uint j = 0; j < 3; ++j) {
        o.position = v[j].position * scale + offset.yxzw;
        o.color = v[j].color;
        stream.Append(o);
    }
}

// Generate a tile without a vertex buffer. One indexed quad uses the
// four combinations of the two low bits of SV_VertexID.
Varyings tiles(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    float2 corner = uint2(vertexID & 1, (vertexID >> 1) & 1);
    float2 cell = uint2(instanceID & 7, instanceID >> 3);
    Varyings o;
    o.position = float4(cell * float2(0.25, -0.5) + corner * float2(0.1875, -0.375)
                      + float2(-0.96875, 0.9375), 0, 1);
    o.color = float4(1 - cell.x / 8, 1 - cell.y / 4, cell.x / 4, 1);
    return o;
}

Varyings shifted(uint instanceID : SV_InstanceID, float4 delta : SHIFT, uint vertexID : SV_VertexID) {
    Varyings o = tiles(vertexID, instanceID);
    o.position += delta;
    return o;
}

// The shader reads a static corner table and two views into one dispatch result.
Buffer<float4> corners : register(t125);
Buffer<float4> origins : register(t126);
Buffer<float4> colors : register(t127);

Varyings fetch(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o;
    o.position = corners[vertexID] + origins[instanceID];
    o.color = colors[instanceID].bgra;
    return o;
}

// Interpret the fourth component of b0 as an integer, view-relative mip.
Varyings texels(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o = tiles(vertexID, instanceID);
    o.color = image.Load(int3(instanceID & 7, instanceID >> 3, asuint(scale.w))).bgra;
    return o;
}

Texture2D paletteTex : register(t11);
SamplerState paletteSampler : register(s15);

Varyings filtered(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o = tiles(vertexID, instanceID);
    float2 cell = uint2(instanceID & 7, instanceID >> 3);
    float2 uv = cell * float2(0.125, 0.25) + scale.xy;
    o.color = paletteTex.SampleLevel(paletteSampler, uv, scale.w).bgra;
    return o;
}

Texture2D baseMap : register(t126);
Texture2D detailMap : register(t127);
SamplerState baseSampler : register(s15);
SamplerState detailSampler : register(s14);

float4 combined(Varyings input) : SV_Target {
    float4 base = baseMap.Sample(baseSampler, input.color.xy);
    float4 detail = detailMap.Sample(detailSampler, input.color.yx);
    return base * scale + detail;
}

float4 weighted(Varyings input) : SV_Target {
    float4 base = baseMap.Sample(baseSampler, input.color.xy);
    float4 detail = detailMap.Sample(detailSampler, input.color.yx);
    return base * scale + detail * offset;
}

float4 reorder(Varyings input) : SV_Target {
    float4 base = baseMap.Sample(baseSampler, input.color.xy);
    float4 detail = detailMap.Sample(detailSampler, input.color.yx);
    return base.bgra * scale - detail.argb;
}

float4 splitChannels(Varyings input) : SV_Target {
    float4 base = baseMap.Sample(baseSampler, input.color.xy);
    float4 detail = detailMap.Sample(detailSampler, input.color.yx);
    float4 color;
    color.xz = base.zx * scale.xz - detail.wy;
    color.yw = base.yw * scale.yw + detail.xz;
    return color;
}

// Encode the dimensions and visible level count without sampling any texels.
float4 dimensions(Varyings input) : SV_Target {
    uint w, h, levels;
    detailMap.GetDimensions(asuint(scale.x), w, h, levels);
    return float4(w, h, levels, levels) * scale.yzww;
}

float4 firstSize(Varyings input) : SV_Target {
    float w, h;
    detailMap.GetDimensions(w, h);
    return float4(h, w, h, w) * scale;
}

float4 texelSize(Varyings input) : SV_Target {
    float w, h;
    detailMap.GetDimensions(w, h);
    return scale / float4(w, h, h, w);
}

float4 neighbor(Varyings input) : SV_Target {
    float w, h;
    detailMap.GetDimensions(w, h);
    float2 uv = input.color.xy + 1.0 / float2(w, h);
    return detailMap.SampleLevel(detailSampler, uv, 0);
}

Varyings dimensionGrid(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o = tiles(vertexID, instanceID);
    uint w, h, levels;
    paletteTex.GetDimensions(instanceID >> 3, w, h, levels);
    o.color = float4(levels, h, w, 1) * float4(64./255, 48./255, 24./255, 1);
    return o;
}

float4 scaledUV(Varyings input) : SV_Target {
    float2 uv = input.color.xy * scale.xy + scale.zw;
    return detailMap.Sample(detailSampler, uv);
}

float4 curvedUV(Varyings input) : SV_Target {
    float2 uv = input.color.xy * input.color.xy;
    return detailMap.Sample(detailSampler, uv * scale.xy + scale.zw);
}

float4 lookupUV(Varyings input) : SV_Target {
    float2 uv = baseMap.Sample(baseSampler, input.color.xy).rg;
    return detailMap.Sample(detailSampler, uv);
}

float4 directedUV(Varyings input) : SV_Target {
    float2 uv = input.color.xy;
    return detailMap.SampleGrad(detailSampler, uv, ddx(uv) * scale.xy, ddy(uv) * scale.zw);
}

float4 perPixelUV(Varyings input) : SV_Target {
    float2 uv = baseMap.Sample(baseSampler, input.color.xy).bb;
    return detailMap.SampleGrad(detailSampler, input.color.xy, uv, scale.xy);
}

float4 biased(Varyings input) : SV_Target {
    return detailMap.SampleBias(detailSampler, input.color.xy, scale.x);
}

float4 varyingBias(Varyings input) : SV_Target {
    float bias = input.color.x * scale.x;
    return detailMap.SampleBias(detailSampler, input.color.xy, bias, int2(-8,7));
}

float4 offsetSample(Varyings input) : SV_Target {
    return detailMap.Sample(detailSampler, input.color.xy, int2(7,-8));
}

float4 offsetLevel(Varyings input) : SV_Target {
    return detailMap.SampleLevel(detailSampler, scale.xy, scale.w, int2(3,-2));
}

float4 offsetGrad(Varyings input) : SV_Target {
    return detailMap.SampleGrad(detailSampler, input.color.xy, scale.xy, scale.zw, int2(-3,2));
}

float4 offsetLoad(Varyings input) : SV_Target {
    return detailMap.Load(asint(scale.xyw), int2(-3,2));
}

Texture2DArray arrayMap : register(t13);

float4 arrayLoad(Varyings input) : SV_Target {
    return arrayMap.Load(asint(scale), int2(1,-1));
}

float4 arrayLevel(Varyings input) : SV_Target {
    return arrayMap.SampleLevel(detailSampler, scale.xyz, scale.w);
}

float4 arrayInfo(Varyings input) : SV_Target {
    uint w, h, slices, levels;
    arrayMap.GetDimensions(asuint(scale.x), w, h, slices, levels);
    return float4(w, h, slices, levels) * scale.yzww;
}

float4 arrayUV(Varyings input) : SV_Target {
    float layer = input.color.x * scale.z + scale.w;
    return arrayMap.Sample(detailSampler, float3(input.color.xy, layer));
}

Targets arrayPair(Varyings input) {
    Targets result;
    result.shaded = arrayUV(input);
    result.material = result.shaded.bgra;
    return result;
}

Varyings arrayGrid(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o = tiles(vertexID, instanceID);
    o.color = arrayMap.Load(int4(instanceID & 7, 0, instanceID >> 3, 0)).bgra;
    return o;
}

Varyings shiftedLoad(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o = tiles(vertexID, instanceID);
    o.color = image.Load(int3(instanceID & 7, instanceID >> 3, asuint(scale.w)), int2(-1,1)).bgra;
    return o;
}

Varyings shiftedLevel(uint vertexID : SV_VertexID, uint instanceID : SV_InstanceID) {
    Varyings o = tiles(vertexID, instanceID);
    o.color = paletteTex.SampleLevel(paletteSampler, scale.xy, scale.w, int2(2,-1)).bgra;
    return o;
}

[maxvertexcount(3)]
void gtGeometryLoad(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=detailMap.Load(int3(0,1,1),int2(1,-1));
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gtGeometryLevel(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=detailMap.SampleLevel(baseSampler,float2(1.25,.25),v[i].color.w);
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gtGeometryInfo(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        uint w,h,levels;
        detailMap.GetDimensions(1,w,h,levels);
        o.color=float4(w,h,levels,4)*.25;
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gtGeometryArray(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=arrayMap.Load(int4(0,0,1,0));
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gtGeometryBuffer(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=colors[1];
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gtGeometryShadow(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        o.color=shadowMap.SampleCmpLevelZero(shadowTest,float2(.25,.25),.125);
        stream.Append(o);
    }
}

[maxvertexcount(3)]
void gtGeometryMS(triangle Varyings v[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;i++) {
        Varyings o=v[i];
        uint w,h,samples;
        dynamicMS.GetDimensions(w,h,samples);
        o.color=dynamicMS.Load(int2(10,12),2,int2(1,-1));
        o.color.z=float(samples)*.125;
        stream.Append(o);
    }
}

[maxvertexcount(4)]
void gpGeometryExpand(point Varyings v[1],inout TriangleStream<Varyings> stream) {
    Varyings o=v[0];
    o.color=float4(v[0].color.x,0,0,1);
    stream.Append(o);
    o.position.x+=.5;
    stream.Append(o);
    o.position.xy-=.5;
    stream.Append(o);
    o.position.x+=.5;
    stream.Append(o);
}

[maxvertexcount(2)]
void gpGeometryEnds(line Varyings v[2],inout PointStream<Varyings> stream) {
    stream.Append(v[1]);
    stream.Append(v[0]);
}

[maxvertexcount(6)]
void gpGeometryEdges(triangle Varyings v[3],inout LineStream<Varyings> stream) {
    stream.Append(v[0]);
    stream.Append(v[1]);
    stream.Append(v[2]);
    stream.RestartStrip();
    Varyings o=v[0];
    o.position.y-=.5;
    stream.Append(o);
    stream.Append(v[2]);
    stream.RestartStrip();
    stream.Append(v[0]);
}

[maxvertexcount(2)]
void gpGeometryLoop(line Varyings v[2],inout LineStream<Varyings> stream) {
    [loop] for (uint i=0;i<2;++i) stream.Append(v[i]);
}

[maxvertexcount(4)]
void gjGeometryLine(lineadj Varyings v[4],inout PointStream<Varyings> stream) {
    [unroll] for (uint i=0;i<4;++i) stream.Append(v[i]);
}

[maxvertexcount(6)]
void gjGeometryTriangle(triangleadj Varyings v[6],inout PointStream<Varyings> stream) {
    [unroll] for (uint i=0;i<6;++i) stream.Append(v[i]);
}

[maxvertexcount(6)]
void gjGeometryLoop(triangleadj Varyings v[6],inout PointStream<Varyings> stream) {
    [loop] for (uint i=0;i<6;++i) stream.Append(v[i]);
}

[maxvertexcount(3)]
void gjGeometryFace(triangleadj Varyings v[6],inout TriangleStream<Varyings> stream) {
    [unroll] for (uint i=0;i<6;i+=2) {
        Varyings o=v[i];
        o.color=v[i+1].color;
        stream.Append(o);
    }
}

[maxvertexcount(1)]
void gjGeometryID(triangleadj Varyings v[6],uint id : SV_PrimitiveID,
                  inout PointStream<PrimitiveVertex> stream) {
    PrimitiveVertex o;
    o.position=v[0].position;
    o.id=id;
    stream.Append(o);
}

Varyings vfVertex(float4 value : DATA0) {
    Varyings o;
    o.position=float4(0,0,0,1);
    o.color=value;
    return o;
}

Varyings vfVertexShort(float3 p : POSITION, float2 shift : TEXCOORD,
                       float w : WEIGHT, float4 color : COLOR0) {
    Varyings o;
    o.position=float4(p.xy+shift,p.z,w);
    o.color=color;
    return o;
}

Varyings viVertexUint(uint4 value : DATA0) {
    Varyings o;
    o.position=float4(0,0,0,1);
    o.color=asfloat(value);
    return o;
}

Varyings viVertexSint(int4 value : DATA0) {
    Varyings o;
    o.position=float4(0,0,0,1);
    o.color=asfloat(value);
    return o;
}

Varyings viVertexMixed(int2 corner : POSITION, int2 shift : OFFSET,
                       uint depth : DEPTH, uint4 color : COLOR0) {
    Varyings o;
    o.position=float4(float2(corner+shift)/16,float(depth),1);
    o.color=float4(color)/255;
    return o;
}

Buffer<float4> tbFloats : register(t125);
Buffer<int4> tbSigned : register(t126);
Buffer<uint4> tbUnsigned : register(t127);

Varyings tbVertexFloat(uint id : SV_VertexID) {
    Varyings o;
    o.position=float4(0,0,0,1);
    o.color=tbFloats[id];
    return o;
}

Varyings tbVertexSint(uint id : SV_VertexID) {
    Varyings o;
    o.position=float4(0,0,0,1);
    o.color=asfloat(tbSigned[id]);
    return o;
}

Varyings tbVertexUint(uint id : SV_VertexID) {
    Varyings o;
    o.position=float4(0,0,0,1);
    o.color=asfloat(tbUnsigned[id]);
    return o;
}

[maxvertexcount(3)]
void tbGeometry(point Varyings p[1],inout PointStream<Varyings> stream) {
    Varyings o=p[0];
    [unroll] for (uint i=0;i<3;++i) {
        o.color=asfloat(tbSigned[i].yxwz);
        stream.Append(o);
    }
}

float4 tbPixel(Varyings v) : SV_Target {
    uint i=tbUnsigned[uint(v.position.x)-10].x;
    float blue=tbFloats[i].x+float(tbSigned[i].x)/255;
    return float4(0,0,blue,1);
}

struct Compact {
    float4 position : SV_Position;
    float3 tint : COLOR0;
    float weight : WEIGHT;
    float2 uv : TEXCOORD0;
    float2 shift : TEXCOORD1;
    noperspective float2 edge : EDGE;
};

Compact cvVertex(Vertex v) {
    Compact o;
    float2 xy=v.position.xy*32-2.5;
    o.position=v.position*scale+offset;
    o.tint=float3(xy,3);
    o.weight=5;
    o.uv=xy.yx;
    o.shift=float2(11,13);
    o.edge=float2(17,19);
    return o;
}

[maxvertexcount(3)]
void cvGeometry(triangle Compact p[3],inout TriangleStream<Compact> stream) {
    [unroll] for (uint i=0;i<3;++i) {
        Compact o=p[i];
        o.tint+=float3(1,2,3);
        o.weight+=4;
        o.shift+=float2(1,2);
        o.edge+=float2(2,1);
        stream.Append(o);
    }
}

float4 cvPixel(Compact v) : SV_Target {
    float blue=dot(v.tint,float3(1,2,1))+v.weight+v.uv.x+v.uv.y+
               v.shift.x+v.shift.y+v.edge.x+v.edge.y;
    return float4(0,0,blue/256,1);
}

float4 cvPartial(Compact v) : SV_Target {
    return float4(0,0,(v.weight+v.shift.y+v.uv.x)/256,1);
}

struct FlatFields {
    float4 position : SV_Position;
    nointerpolation uint code : CODE;
    nointerpolation int delta : DELTA;
    nointerpolation float gain : GAIN;
    float coord : COORD;
};

FlatFields flatVertex(float4 position : POSITION, uint id : SV_VertexID) {
    FlatFields o;
    o.position=position*scale+offset;
    o.code=0x7fc00101u+id;
    o.delta=-2-int(id);
    o.gain=7+float(id);
    o.coord=position.x*32-2.5;
    return o;
}

[maxvertexcount(3)]
void flatGeometry(triangle FlatFields p[3],inout TriangleStream<FlatFields> stream) {
    [unroll] for (uint i=0;i<3;++i) {
        FlatFields o=p[(i+1)%3];
        o.delta-=4;
        stream.Append(o);
    }
}

float4 flatPixel(FlatFields v) : SV_Target {
    float blue=float(v.code^0x7fc00100u)*4-float(v.delta)+v.gain;
    return float4(0,0,blue/255,1);
}

float4 flatMixed(FlatFields v, uint id : SV_PrimitiveID) : SV_Target {
    float blue=float(v.code^0x7fc00100u)*4-float(v.delta)+v.gain+v.coord+float(id)*32;
    return float4(0,0,blue/255,1);
}

float4 flatSample(FlatFields v, uint i : SV_SampleIndex) : SV_Target {
    float blue=float(v.code^0x7fc00100u)*4-float(v.delta)+v.gain+float(i)*32;
    return float4(0,0,blue/255,1);
}

// Keep several independent vectors live across dependent operations.
uint4 wideFields(uint4 x) {
    uint4 a=x*3+1;
    uint4 b=a.yzwx^x;
    uint4 c=b.zwxy*5+a;
    uint4 d=c.wxyz^b;
    uint4 e=d*7+c;
    uint4 f=e.yzwx^d;
    uint4 g=f*11+e;
    uint4 h=g.zwxy^f;
    [unroll] for (uint i=0;i<20;++i) {
        h=h*13+(i+1);
        h^=h>>9;
    }
    return (((((h+a)^b)+c)^d)+e)^(f+g);
}

Varyings wideVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=asfloat(wideFields(asuint(v.position)));
    return o;
}

[maxvertexcount(1)]
void wideGeometry(point Varyings p[1],inout PointStream<Varyings> stream) {
    Varyings o=p[0];
    o.color=asfloat(wideFields(asuint(o.color)));
    stream.Append(o);
}

float4 widePixel(Varyings v) : SV_Target {
    uint4 words=wideFields(uint4(v.position.xy,3,7));
    return float4(0,0,float((words.x^words.y^words.z^words.w)&255)/255,1);
}

float4 wideLoop(Varyings v) : SV_Target {
    uint s=uint(v.position.x)+uint(v.position.y)*17;
    [loop] for (uint j=0;j<2;++j) {
        [unroll] for (uint i=0;i<90;++i) {
            s=s*1664525u+(1013904223u+i);
            s^=s>>11;
        }
        [forcecase] switch (s&3) {
        case 0: s+=13; break;
        case 1: s^=29; break;
        case 2: s-=11; break;
        default: s+=41; break;
        }
    }
    return float4(0,0,float(s&255)/255,1);
}

// Exercise the same high slots with different data at each stage.
cbuffer LocalTerms : register(b12) { float4 cbgLocal[5]; };
cbuffer LastTerms : register(b13) { float4 cbgLast[4096]; };
cbuffer Gates : register(b7) { uint4 cbgGate[9]; };

float cbgTerm() {
    return cbgLocal[4].x + cbgLast[4095].y;
}

Varyings cbgVertex(Vertex v) {
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=float4(0,0,cbgTerm(),1);
    return o;
}

[maxvertexcount(3)]
void cbgGeometry(triangle Varyings p[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;++i) {
        Varyings o=p[i];
        o.color.z+=cbgTerm();
        stream.Append(o);
    }
}

float4 cbgPixel(Varyings v) : SV_Target {
    float blue=v.color.z+cbgTerm()+cbgLast[0].z;
    [branch] if (cbgGate[8].z) blue+=101;
    return float4(0,0,blue/255,1);
}

// Row-major transforms and a palette share the same per-vertex index.
cbuffer Transforms : register(b5) { row_major float4x4 dynBones[4]; };
cbuffer Palette : register(b6) {
    uint4 dynBase;
    float4 dynTerms[8];
};

Varyings dynVertex(Vertex v) {
    Varyings o;
    uint2 xy=uint2(v.position.xy*32)>>3;
    uint corner=xy.x+xy.y*2;
    o.position=mul(dynBones[corner],v.position);
    o.color=dynTerms[corner];
    return o;
}

[maxvertexcount(3)]
void dynGeometry(triangle Varyings p[3],inout TriangleStream<Varyings> stream) {
    [unroll] for (int i=0;i<3;++i) {
        Varyings o=p[i];
        o.color.z=o.color.y+cbgLast[uint(o.color.x)].y;
        stream.Append(o);
    }
}

float4 dynPixel(Varyings v) : SV_Target {
    uint i=(uint(v.position.x)+uint(v.position.y)*3)&7;
    float blue=v.color.z+cbgLast[dynBase.x+i].y-dynTerms[dynBase.y+i].z;
    [branch] if (asuint(dynTerms[i].w)) blue+=97;
    return float4(0,0,blue/255,1);
}

// Constant arrays embedded in three different shader programs.
Varyings icbVertex(Vertex v) {
    static const float4 corners[4]={
        float4(3,19,7,1), float4(0,29,7,1),
        float4(2,21,7,1), float4(1,27,7,1)
    };
    uint2 xy=uint2(v.position.xy*32)>>3;
    Varyings o;
    o.position=v.position*scale+offset;
    o.color=corners[xy.x+xy.y*2];
    return o;
}

[maxvertexcount(3)]
void icbGeometry(triangle Varyings p[3],inout TriangleStream<Varyings> stream) {
    static const float weights[4]={3,5,11,13};
    [unroll] for (int i=0;i<3;++i) {
        Varyings o=p[i];
        o.color.z=o.color.y+weights[uint(o.color.x)];
        stream.Append(o);
    }
}

float4 icbPixel(Varyings v) : SV_Target {
    static const float4 colors[8]={
        float4(1,0,9,0), float4(3,0,21,1),
        float4(0,0,17,1), float4(5,0,30,0),
        float4(2,0,33,1), float4(8,0,55,0),
        float4(4,0,50,0), float4(6,0,65,1)
    };
    uint i=((uint(v.position.x)+uint(v.position.y)*3)&7)+asuint(scale.x);
    float blue=v.color.z+colors[i].z-colors[i].x;
    [branch] if (asuint(colors[i].w)) blue+=97;
    return float4(0,0,blue/255,1);
}

// SM4.0 can expand 16 vertex registers to 32 at the geometry stage.
// SM4.1 permits the same wide signature through the whole pipeline.
struct IoShort {
    float4 position : SV_Position;
    float4 data[15] : TEXCOORD0;
};
struct IoWide {
    float4 position : SV_Position;
    float4 data[29] : TEXCOORD0;
    noperspective float4 screen : TEXCOORD29;
    nointerpolation float4 tag : TEXCOORD30;
};

IoShort ioVertex(float4 position : POSITION, float4 data[15] : TEXCOORD0) {
    IoShort o;
    o.position=position*scale+offset;
    o.data=data;
    return o;
}

[maxvertexcount(3)]
void ioGeometry(triangle IoShort p[3],inout TriangleStream<IoWide> stream) {
    [unroll] for (int i=0;i<3;++i) {
        IoWide o;
        o.position=p[i].position;
        [unroll] for (int j=0;j<29;++j) o.data[j]=p[i].data[j%15];
        o.screen=p[i].data[13];
        o.tag=p[i].data[14];
        stream.Append(o);
    }
}

IoWide ioWideVertex(float4 position : POSITION, float4 data[31] : TEXCOORD0) {
    IoWide o;
    o.position=position*scale+offset;
    [unroll] for (int j=0;j<29;++j) o.data[j]=data[j];
    o.screen=data[29];
    o.tag=data[30];
    return o;
}

[maxvertexcount(3)]
void ioWideGeometry(triangle IoWide p[3],inout TriangleStream<IoWide> stream) {
    [unroll] for (int i=0;i<3;++i) {
        IoWide o=p[i];
        o.tag.w+=11;
        stream.Append(o);
    }
}

float4 ioPixel(IoWide v) : SV_Target {
    float blue=v.data[0].x+v.data[14].y+v.data[28].z+v.screen.x+v.tag.w;
    return float4(0,0,blue/255,1);
}

// A full-screen strip with a distinct byte pattern in each render target.
float4 mrtVertex(uint id : SV_VertexID) : SV_Position {
    float2 uv=float2(id&1,id>>1);
    return float4(uv*float2(2,-2)+float2(-1,1),0,1);
}

void mrtPixel(out float4 targets[8] : SV_Target0) {
    [unroll] for (int i=0;i<8;++i)
        targets[i]=float4(16+i,32+2*i,64+3*i,128+i)/255;
}

float4 mrtLast() : SV_Target7 {
    return float4(1,2,3,4)/255;
}

// Opposing ramps exercise signed colors and independent write masks.
Varyings r32Vertex(uint id : SV_VertexID) {
    float2 uv=float2(id&1,id>>1);
    Varyings o;
    o.position=float4(uv*float2(2,-2)+float2(-1,1),0,1);
    o.color=float4((uv.x+uv.y)*8-5.125,6.25-4*uv.x-8*uv.y,2.125+2*uv.x-4*uv.y,0.5);
    return o;
}

float4 r32Color(Varyings v) : SV_Target {
    return v.color;
}

float4 r32Read(Varyings v) : SV_Target {
    float4 value=image.Load(int3(v.position.xy,0));
    return value.x+value.y+value.z+value.w;
}

// An affine ramp whose low two bits would be lost on an RGBA8 path.
Varyings rgbVertex(uint id : SV_VertexID) {
    float2 uv=float2(id&1,id>>1);
    Varyings o;
    o.position=float4(uv*float2(2,-2)+float2(-1,1),0,1);
    float2 delta=uv*16;
    o.color=float4(delta.x-1,199+delta.y,999-delta.x-delta.y,682)/1023;
    return o;
}

Varyings rgbUV(uint id : SV_VertexID) {
    float2 uv=float2(id&1,id>>1);
    Varyings o;
    o.position=float4(uv*float2(2,-2)+float2(-1,1),0,1);
    o.color=float4(uv+scale.xy,0,1);
    return o;
}

float4 rgbSample(Varyings v) : SV_Target {
    return image.Sample(filtering,v.color.xy);
}

float4 rgbRead(Varyings v) : SV_Target {
    return image.Load(int3(v.position.xy,0));
}

Texture1D<float4> lineImage : register(t2);
Texture1DArray<float4> lineArray : register(t2);
float4 lineDirect(Varyings v) : SV_Target {
    return lineImage.Sample(filtering, v.color.y);
}
float4 lineLevel(Varyings v) : SV_Target {
    return lineImage.SampleLevel(filtering, v.color.x, 0);
}
float4 lineLoad(Varyings v) : SV_Target {
    return lineImage.Load(int2(uint(v.position.x),0), -1);
}
float4 lineFetch(Varyings v) : SV_Target {
    return lineArray.Load(int3(uint(v.position.x),1,0), 1);
}
float4 lineInfo(Varyings v) : SV_Target {
    uint width, layers, levels;
    lineArray.GetDimensions(uint(v.position.x), width, layers, levels);
    return float4(width, layers, levels, 255) / 255.0;
}
float4 lineGrad(Varyings v) : SV_Target {
    return lineArray.SampleGrad(filtering, float2(0.25, 1.25), 0.25, 0, 1);
}
float4 lineAuto(Varyings v) : SV_Target {
    return lineArray.Sample(filtering, float2(v.color.x, v.color.y*10-2.5));
}

Texture3D<float4> volumeImage : register(t2);
float4 volumeLoad(Varyings v) : SV_Target {
    return volumeImage.Load(int4(uint(v.position.x),0,3,0),int3(0,0,-1));
}
float4 volumeLevel(Varyings v) : SV_Target {
    return volumeImage.SampleLevel(filtering, float3(0.5, 0.5, v.color.x), 0);
}
float4 volumeGrad(Varyings v) : SV_Target {
    return volumeImage.SampleGrad(filtering, float3(0.25, 0.5, 0.125),
                                  float3(0,0,0.25), float3(0,0,0), int3(0,0,1));
}
float4 volumeAuto(Varyings v) : SV_Target {
    return volumeImage.Sample(filtering, float3(0.25,0.5,v.color.x));
}

TextureCube<float4> environment : register(t2);
cbuffer CubeDirections : register(b1) { float4 directions[24]; };

float4 cubeLevel(Varyings v) : SV_Target {
    float4 d = directions[uint(v.position.x)];
    return environment.SampleLevel(filtering, d.xyz, d.w);
}

float4 cubeGrad(Varyings v) : SV_Target {
    return environment.SampleGrad(filtering, float3(2, 1, -1), float3(0, 0, -2), float3(0, -2, 0));
}

float4 cubeAuto(Varyings v) : SV_Target {
    return environment.Sample(filtering, float3(1, 1 - 2*v.color.y, 1 - 2*v.color.x));
}

TextureCubeArray<float4> skies : register(t2);
float4 cubeArrayLevel(Varyings v) : SV_Target {
    return skies.SampleLevel(filtering, directions[uint(v.position.x)], 0);
}

float4 cubeArrayGrad(Varyings v) : SV_Target {
    return skies.SampleGrad(filtering, float4(2, 1, -1, 1), float3(0, 0, -2), float3(0, -2, 0));
}

float4 cubeArrayAuto(Varyings v) : SV_Target {
    // At 2x2 the direction moves by one texel while the cube index jumps by two.
    return skies.Sample(filtering, float4(1, 0.5 - v.color.y, 0.5 - v.color.x, 2*v.position.x - 1));
}

// The two views share the same compressed bytes. Map both ranges into
// UNORM16 so a negative value survives the render-target write.
float4 bcSigned(Varyings v) : SV_Target {
    float2 loaded=image.Load(int3(v.position.xy,0)).rg;
    float2 filtered=paletteTex.Sample(filtering,v.color.xy).rg;
    return float4(loaded,filtered)*0.5+0.5;
}

// Opposing horizontal ramps make the two byte lanes distinguishable.
Varyings r8Vertex(uint id : SV_VertexID) {
    float2 uv=float2(id&1,id>>1);
    Varyings o;
    o.position=float4(uv*float2(2,-2)+float2(-1,1),0,1);
    float2 codes=float2(8,126)+float2(40,-80)*uv.x+float2(72,48)*uv.y;
    o.color=float4(codes/255,0.25,0.5);
    return o;
}

// Put the same ramp in alpha, with nonzero RGB to expose wrong-lane writes.
Varyings a8Vertex(uint id : SV_VertexID) {
    Varyings o=r8Vertex(id);
    o.color=o.color.yzwx;
    return o;
}

// Preserve increments smaller than a single UNORM8 step on two viewport sizes.
Varyings r16Vertex(uint id : SV_VertexID) {
    float2 uv=float2(id&1,id>>1);
    Varyings o;
    o.position=float4(uv*float2(2,-2)+float2(-1,1),0,1);
    float3 codes=float3(994,30002,58000)+float3(40,-80,120)*uv.x+float3(24,48,-24)*uv.y;
    o.color=float4(codes/65535,0.5);
    return o;
}
