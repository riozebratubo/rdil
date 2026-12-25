// DIL's shaders for Direct3D 11: the same programs dil_gl.cpp
// holds as GLSL, in HLSL, compiled at build time by fxc (dil/cmake) into
// dil_d3d11_shaders.h so the run-time needs no d3dcompiler DLL.
//
// One vertex shader and one pixel shader per effect. The pixel shaders' names
// are the entry points fxc is asked for: ps_main, ps_blur, ps_shadow and the
// variants (ps_gradient ...). A ShaderEffect's is dilc's
// translation of its GLSL (dil/compiler/dil_hlsl.cpp), which begins with the
// same prelude (kCustomPreludeHlsl there) so it sees these same registers.
//
// Everything is premultiplied, exactly as in GLSL: see dil_gl.cpp's
// kFragmentBody for why. Rows: the item's top is row 0 of a layer's texture and
// v = 0 samples it, in a layer and on the screen alike, so no pass flips.

cbuffer Frame : register(b0)
{
    float4 uProj;        // xy: scale, zw: offset -- pixels to clip space
    float4 uFlags;       // x: 1 for a layer drawn back (read as every texture is: premultiplied)
                         // y: 1 for the one-channel atlas (read as white at that alpha, premultiplied)
    float4 uEffect;      // xy: uStep (a blur's step as a fraction of the texture), z: uRadius, w: uAmount
    float4 uColor;       // the shadow's or the colorize's colour, straight
    float4 uOffset;      // xy: where the shadow falls, as a fraction of the texture
    float4 uU[4];        // a ShaderEffect's sixteen numbers (u0..u7 the first eight)
    float4 uP0;          // a shader variant's 64 bytes (dil_variant_glsl.h)
    float4 uP1;
    float4 uP2;
    float4 uP3;
};

Texture2D    uTex : register(t0);
SamplerState uSamp : register(s0);

struct VSIn
{
    float2 pos : POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

struct VSOut
{
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

VSOut vs_main(VSIn i)
{
    VSOut o;
    o.pos = float4(i.pos * uProj.xy + uProj.zw, 0.0, 1.0);
    o.uv  = i.uv;
    o.col = i.col;
    return o;
}

float3 straight(float4 p) { return p.a > 0.0001 ? p.rgb / p.a : float3(0.0, 0.0, 0.0); }

float4 ps_main(VSOut i) : SV_Target
{
    float4 t = uTex.Sample(uSamp, i.uv);
    if (uFlags.y > 0.5)
        t = t.rrrr;
    // The vertex colour and every texture are premultiplied. See dil_gl.cpp's
    // kFragmentBody.
    return i.col * t;
}

// A Gaussian along one axis, walked outwards from the centre in pairs and
// stopped at three sigma (kBlurReach radii).
float4 ps_blur(VSOut i) : SV_Target
{
    float  r   = max(uEffect.z, 0.0);
    float  s   = max(r * 0.5, 0.5);
    float  inv = 1.0 / (2.0 * s * s);
    float4 sum = uTex.SampleLevel(uSamp, i.uv, 0);
    float  wsum = 1.0;
    [loop]
    for (int k = 1; k <= 24; ++k)
    {
        float d = (float)k;
        if (d > r * 1.5)   // three sigma: kBlurReach
            break;
        float w = exp(-d * d * inv);
        sum  += (uTex.SampleLevel(uSamp, i.uv + uEffect.xy * d, 0) + uTex.SampleLevel(uSamp, i.uv - uEffect.xy * d, 0)) * w;
        wsum += 2.0 * w;
    }
    return i.col * (sum / wsum);
}

// The blurred alpha, shifted to where the shadow falls, in the shadow's colour.
float4 ps_shadow(VSOut i) : SV_Target
{
    float a = uTex.Sample(uSamp, i.uv - uOffset.xy).a * uColor.a;
    return i.col * float4(uColor.rgb * a, a);
}

//-- shader variants: the GLSL is dil_variant_glsl.h's --------------

// A gradient through a ramp in the gradient atlas; see kGradient there.
float dil_grad_t(float2 p)
{
    float t = p.x;
    if (uP0.x > 1.5)
    {
        float a = atan2(-p.y, p.x) * 0.15915494 - uP0.w;
        t = a - floor(a);
    }
    else if (uP0.x > 0.5)
    {
        float2 f  = uP1.xy;
        float  fr = uP1.z;
        float2 d  = -f;
        float2 pd = p - f;
        float  dr = 1.0 - fr;
        float  a  = dot(d, d) - dr * dr;
        float  b  = dot(pd, d) + fr * dr;
        float  c  = dot(pd, pd) - fr * fr;
        if (abs(a) < 0.00001)
        {
            t = abs(b) > 0.00001 ? c / (2.0 * b) : -100000.0;
        }
        else
        {
            float disc = b * b - a * c;
            if (disc < 0.0)
            {
                t = -100000.0;
            }
            else
            {
                float s  = sqrt(disc);
                float t1 = (b + s) / a;
                float t2 = (b - s) / a;
                t = max(t1, t2);
                if (fr + t * dr < 0.0)
                    t = min(t1, t2);
            }
        }
        if (t > -99999.0 && fr + t * dr < 0.0)
            t = -100000.0;
    }
    return t;
}

// A layer drawn back over a copy of what is under it; see
// kBlendShader in dil_variant_glsl.h.
Texture2D uTex1 : register(t1);

float dil_lum(float3 c) { return dot(c, float3(0.3, 0.59, 0.11)); }
float3 dil_clip_color(float3 c)
{
    float l = dil_lum(c);
    float n = min(min(c.r, c.g), c.b);
    float x = max(max(c.r, c.g), c.b);
    if (n < 0.0)
        c = float3(l, l, l) + (c - float3(l, l, l)) * l / max(l - n, 0.00001);
    if (x > 1.0)
        c = float3(l, l, l) + (c - float3(l, l, l)) * (1.0 - l) / max(x - l, 0.00001);
    return c;
}
float3 dil_set_lum(float3 c, float l) { float d = l - dil_lum(c); return dil_clip_color(c + float3(d, d, d)); }
float  dil_sat(float3 c) { return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b); }
float3 dil_set_sat(float3 c, float s)
{
    float n = min(min(c.r, c.g), c.b);
    float x = max(max(c.r, c.g), c.b);
    return x > n ? (c - float3(n, n, n)) * s / (x - n) : float3(0.0, 0.0, 0.0);
}
float dil_soft(float s, float d)
{
    float dd = d <= 0.25 ? ((16.0 * d - 12.0) * d + 4.0) * d : sqrt(d);
    return s <= 0.5 ? d - (1.0 - 2.0 * s) * d * (1.0 - d) : d + (2.0 * s - 1.0) * (dd - d);
}
float dil_hard(float s, float d) { return s <= 0.5 ? 2.0 * s * d : 1.0 - 2.0 * (1.0 - s) * (1.0 - d); }
float dil_dodge(float s, float d) { return d <= 0.0 ? 0.0 : (s < 1.0 ? min(1.0, d / (1.0 - s)) : 1.0); }
float dil_burn(float s, float d) { return d >= 1.0 ? 1.0 : (s > 0.0 ? 1.0 - min(1.0, (1.0 - d) / s) : 0.0); }
float3 dil_blend(float m, float3 s, float3 d)
{
    if (m < 4.5)  return min(s, d);
    if (m < 5.5)  return max(s, d);
    if (m < 6.5)  return float3(dil_hard(d.r, s.r), dil_hard(d.g, s.g), dil_hard(d.b, s.b));
    if (m < 7.5)  return float3(dil_soft(s.r, d.r), dil_soft(s.g, d.g), dil_soft(s.b, d.b));
    if (m < 8.5)  return float3(dil_hard(s.r, d.r), dil_hard(s.g, d.g), dil_hard(s.b, d.b));
    if (m < 9.5)  return float3(dil_dodge(s.r, d.r), dil_dodge(s.g, d.g), dil_dodge(s.b, d.b));
    if (m < 10.5) return float3(dil_burn(s.r, d.r), dil_burn(s.g, d.g), dil_burn(s.b, d.b));
    if (m < 11.5) return abs(s - d);
    if (m < 12.5) return s + d - 2.0 * s * d;
    if (m < 13.5) return dil_set_lum(dil_set_sat(s, dil_sat(d)), dil_lum(d));
    if (m < 14.5) return dil_set_lum(dil_set_sat(d, dil_sat(s)), dil_lum(d));
    if (m < 15.5) return dil_set_lum(s, dil_lum(d));
    return dil_set_lum(d, dil_lum(s));
}

float4 ps_blendshader(VSOut i) : SV_Target
{
    float4 src = uTex.Sample(uSamp, i.uv) * i.col.a;
    float2 bd  = float2(uP1.x * i.uv.x + uP1.y * i.uv.y + uP2.x, uP1.z * i.uv.x + uP1.w * i.uv.y + uP2.y);
    float4 dst = uTex1.Sample(uSamp, bd);
    float  sa  = src.a;
    float  da  = dst.a;
    float3 sc  = sa > 0.0001 ? src.rgb / sa : float3(0.0, 0.0, 0.0);
    float3 dc  = da > 0.0001 ? dst.rgb / da : float3(0.0, 0.0, 0.0);
    float3 b   = clamp(dil_blend(uP0.x, sc, dc), 0.0, 1.0);
    return float4((1.0 - da) * src.rgb + (1.0 - sa) * dst.rgb + sa * da * b, sa + da - sa * da);
}

// The colour matrix; see kColorMatrix in dil_variant_glsl.h.
float4 ps_colormatrix(VSOut i) : SV_Target
{
    float4 p  = uTex.Sample(uSamp, i.uv);
    float3 c  = straight(p);
    float4 c4 = float4(c, 1.0);
    float3 o  = clamp(float3(dot(uP0, c4), dot(uP1, c4), dot(uP2, c4)), 0.0, 1.0);
    o = pow(o, float3(uP3.x, uP3.x, uP3.x));
    return i.col * float4(o * p.a, p.a);
}

// The opacity mask; see kOpacityMask there.
float4 ps_opacitymask(VSOut i) : SV_Target
{
    float4 p = uTex.Sample(uSamp, i.uv);
    float  m = uTex1.Sample(uSamp, i.uv * uP2.zw + uP2.xy).a;
    float k = m;
    if (uP1.y < 0.5)
    {
        k = smoothstep(uP0.x, uP0.y, m) * smoothstep(uP0.z, uP0.w, 1.0 - m);
        if (uP1.x > 0.5)
            k = 1.0 - k;
    }
    return i.col * p * k;
}

// An inner shadow's last pass; see kInnerShadow there.
float4 ps_innershadow(VSOut i) : SV_Target
{
    float4 src = uTex1.Sample(uSamp, i.uv);
    float  b   = uTex.Sample(uSamp, i.uv - uP1.xy).a;
    float  ia  = uP0.a * (1.0 - b);
    return i.col * float4(src.rgb * (1.0 - ia) + uP0.rgb * ia * src.a, src.a);
}

// A Canvas pattern; see kPattern in dil_variant_glsl.h.
float4 ps_pattern(VSOut i) : SV_Target
{
    float2 t    = i.uv;
    float  in_x = uP0.x > 0.5 ? 1.0 : step(0.0, t.x) * step(t.x, 1.0);
    float  in_y = uP0.y > 0.5 ? 1.0 : step(0.0, t.y) * step(t.y, 1.0);
    float2 f    = t - floor(t);
    float4 p    = uTex.Sample(uSamp, f);
    return p * (i.col.a * in_x * in_y);
}

// A rounded rectangle's shadow worked out per pixel; see kBoxShadow there.
float dil_erf(float x)
{
    float a = abs(x);
    float t = 1.0 / (1.0 + 0.3275911 * a);
    float y = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    return sign(x) * (1.0 - y * exp(-a * a));
}

float dil_cdf(float t)
{
    return clamp(0.5 + 0.5 * 1.00270712 * dil_erf(t * 0.70710678), 0.0, 1.0);
}

float dil_inset(float d, float r)
{
    return r - sqrt(max(r * r - d * d, 0.0));
}

float4 ps_boxshadow(VSOut i) : SV_Target
{
    float2 p = i.uv;
    float2 h = uP0.xy;
    float  a = 0.0;
    float s  = max(uP0.z, 0.0001);
    float y0 = clamp(p.y - 3.0 * s, -h.y, h.y);
    float y1 = clamp(p.y + 3.0 * s, -h.y, h.y);
    float st = (y1 - y0) / 12.0;
    float y  = y0 + st * 0.5;
    [loop] for (int k = 0; k < 12; ++k)
    {
        float hl = h.x - max(dil_inset(max(uP1.x - h.y - y, 0.0), uP1.x),
                             dil_inset(max(y - h.y + uP1.w, 0.0), uP1.w));
        float hr = h.x - max(dil_inset(max(uP1.y - h.y - y, 0.0), uP1.y),
                             dil_inset(max(y - h.y + uP1.z, 0.0), uP1.z));
        float cx = dil_cdf((p.x + hl) / s) - dil_cdf((p.x - hr) / s);
        float t  = (p.y - y) / s;
        a += cx * exp(-0.5 * t * t) * st;
        y += st;
    }
    a = a * 0.40002228 / s;
    float2 q  = p - uP2.xy;
    float  r  = q.x < 0.0 ? (q.y < 0.0 ? uP3.x : uP3.w) : (q.y < 0.0 ? uP3.y : uP3.z);
    float2 e  = abs(q) - uP2.zw + float2(r, r);
    float  d  = length(max(e, float2(0.0, 0.0))) + min(max(e.x, e.y), 0.0) - r;
    float  kk = clamp(0.5 - d / max(uP0.w, 0.0001), 0.0, 1.0);
    a = uP0.w > 0.0 ? (1.0 - a) * kk : a;
    return i.col * a;
}

// Distance-field glyphs; see kSdfText there. The atlas is R8 here, so the
// distance is the red channel.
float4 ps_sdftext(VSOut i) : SV_Target
{
    float d = uTex.Sample(uSamp, i.uv).r;
    float w = max(length(float2(ddx(d), ddy(d))), 0.0001);
    float a = clamp((d - uP0.x) / w + 0.5, 0.0, 1.0);
    return i.col * a;
}

// ClearType glyphs (dil_font_dwrite.cpp): the page holds each subpixel's
// coverage in R, G, B (A their most). Two outputs for dual-source blending
// (blend_lcd in dil_d3d11.cpp: ONE, INV_SRC1_COLOR): the text's colour by
// each channel's coverage, and how much of what is under it each channel
// hides. The vertex colour is premultiplied.
struct LcdOut
{
    float4 c0 : SV_Target0;
    float4 c1 : SV_Target1;
};
LcdOut ps_lcdtext(VSOut i)
{
    float4 t = uTex.Sample(uSamp, i.uv);
    LcdOut o;
    o.c0 = float4(i.col.rgb * t.rgb, i.col.a * t.a);
    o.c1 = float4(t.rgb * i.col.a, t.a * i.col.a);
    return o;
}

// A layer drawn back through a rounded-rectangle mask; see kRoundClip there.
float4 ps_roundclip(VSOut i) : SV_Target
{
    float2 p  = i.uv * uP2.xy;
    float2 c  = (uP0.xy + uP0.zw) * 0.5;
    float2 hs = (uP0.zw - uP0.xy) * 0.5;
    float  r  = p.x < c.x ? (p.y < c.y ? uP1.x : uP1.w) : (p.y < c.y ? uP1.y : uP1.z);
    r = clamp(r, 0.0, min(hs.x, hs.y));
    float2 q  = abs(p - c) - hs + float2(r, r);
    float  d  = length(max(q, float2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
    float  k  = clamp(0.5 - d / max(uP2.z, 0.0001), 0.0, 1.0);
    return uTex.Sample(uSamp, i.uv) * (i.col.a * k);
}

float4 ps_gradient(VSOut i) : SV_Target
{
    float t    = dil_grad_t(i.uv);
    float none = t < -99999.0 ? 0.0 : 1.0;
    if (uP0.y > 1.5)
    {
        t = t - floor(t);
    }
    else if (uP0.y > 0.5)
    {
        float m = t - 2.0 * floor(t * 0.5);
        t = m > 1.0 ? 2.0 - m : m;
    }
    t = clamp(t, 0.0, 1.0);
    // The ramp is baked premultiplied (dil_gradient.cpp).
    float4 c = uTex.SampleLevel(uSamp, float2(t * 0.99609375 + 0.001953125, uP0.z), 0);
    return c * (i.col.a * none);
}
