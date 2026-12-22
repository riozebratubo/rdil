// The draw-parity scripts' ShaderEffect sources (g0..g2 fragment stages, g3 a vertex stage;
// draw_run.cpp names their GLSL) as Direct3D 11 shaders, in the frame dilc's translator
// wraps one in (dil/compiler/dil_hlsl.cpp, hlsl_program and hlsl_vertex_program): the same
// registers as the backend's own shaders. Compiled by ../d3d_setup.py --shaders into the
// .cso files beside this one, which both runners register (register_shader).
cbuffer Frame : register(b0)
{
    float4 uProj;
    float4 uFlags;
    float4 uEffect;
    float4 uColor;
    float4 uOffset;
    float4 uU[4];
};
cbuffer EffectVS : register(b1)
{
    float4x4 dil_Matrix;
};
Texture2D    uTex : register(t0);
SamplerState uSamp : register(s0);
Texture2D    uTex1 : register(t1);
struct VSIn  { float2 pos : POSITION; float2 uv : TEXCOORD0; float4 col : COLOR0; };
struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; float4 col : COLOR0; };
#define u0 (uU[0].x)
#define u1 (uU[0].y)
#define u2 (uU[0].z)
#define u3 (uU[0].w)
float4 dil_tex(float2 uv) { return uTex.SampleLevel(uSamp, uv, 0); }
float4 dil_tex1(float2 uv) { return uTex1.SampleLevel(uSamp, uv, 0); }

// void main() { fColor = texture(source, dil_TexCoord0).bgra; }
float4 ps_g0(VSOut i) : SV_Target
{
    return dil_tex(i.uv).bgra;
}

// void main() { lowp vec4 c = texture(source, dil_TexCoord0); fColor = vec4(c.rgb * (0.5 + u0 * 0.01), c.a) * dil_Opacity; }
float4 ps_g1(VSOut i) : SV_Target
{
    float4 c = dil_tex(i.uv);
    return float4(c.rgb * (0.5 + u0 * 0.01), c.a);
}

// void main() { fColor = texture(source, dil_TexCoord0 + vec2(u1, u2) * 0.001) * 0.75 + texture(uTex1, dil_TexCoord0) * 0.25; }
float4 ps_g2(VSOut i) : SV_Target
{
    return dil_tex(i.uv + float2(u1, u2) * 0.001) * 0.75 + dil_tex1(i.uv) * 0.25;
}

// void main() { dil_TexCoord0 = dil_MultiTexCoord0; gl_Position = dil_Matrix * (dil_Vertex + vec4(u3, 0.0, 0.0, 0.0)); }
VSOut vs_g3(VSIn i)
{
    VSOut o;
    o.pos = mul(dil_Matrix, float4(i.pos, 0.0, 1.0) + float4(u3, 0.0, 0.0, 0.0));
    o.uv  = i.uv;
    o.col = i.col;
    return o;
}
