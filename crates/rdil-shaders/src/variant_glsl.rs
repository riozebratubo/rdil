//! The shader variants' fragment bodies, in GLSL: DIL's
//! dil/render/dil_variant_glsl.h, written out by tools/rdil-shaders-gen/gen.py.
//! Do not edit: change DIL's header and run the script.
//!
//! A body sees uTex, vUV, vCol, fColor and its parameters uP0..uP3 (four vec4s, 64
//! bytes), and is in the GLSL subset rdilc's front end accepts: no arrays, no early
//! return from main().

/// A gradient through a ramp: uTex is the gradient atlas, vUV the point in
/// gradient space (see dil_gradient.cpp), and
///   uP0 = (kind 0 linear / 1 radial / 2 conical, spread 0 pad / 1 reflect /
///          2 repeat, the ramp's row as a v coordinate, conical start in turns)
///   uP1 = (focus x, focus y, focus radius, 0), radial only, in gradient space
///         where the outer circle is the unit circle at the origin.
/// A radial point takes the larger t whose circle has a radius of 0 or more,
/// as the HTML canvas has it; where neither has (behind a focus that lies
/// outside the outer circle) it is left clear
/// and the canvas spec leave it.
/// The ramp is baked premultiplied (dil_gradient.cpp), so it is drawn as it
/// is, times the vertex alpha, which carries the fringe and the opacity.
pub const GRADIENT: &str = concat!(
    "highp float dil_grad_t(highp vec2 p)\n",
    "{\n",
    "    highp float t = p.x;\n",
    "    if (uP0.x > 1.5)\n",
    "    {\n",
    "        t = fract(atan(-p.y, p.x) * 0.15915494 - uP0.w);\n",
    "    }\n",
    "    else if (uP0.x > 0.5)\n",
    "    {\n",
    "        highp vec2  f  = uP1.xy;\n",
    "        highp float fr = uP1.z;\n",
    "        highp vec2  d  = -f;\n",
    "        highp vec2  pd = p - f;\n",
    "        highp float dr = 1.0 - fr;\n",
    "        highp float a  = dot(d, d) - dr * dr;\n",
    "        highp float b  = dot(pd, d) + fr * dr;\n",
    "        highp float c  = dot(pd, pd) - fr * fr;\n",
    "        if (abs(a) < 0.00001)\n",
    "        {\n",
    "            t = abs(b) > 0.00001 ? c / (2.0 * b) : -100000.0;\n",
    "        }\n",
    "        else\n",
    "        {\n",
    "            highp float disc = b * b - a * c;\n",
    "            if (disc < 0.0)\n",
    "            {\n",
    "                t = -100000.0;\n",
    "            }\n",
    "            else\n",
    "            {\n",
    "                highp float s  = sqrt(disc);\n",
    "                highp float t1 = (b + s) / a;\n",
    "                highp float t2 = (b - s) / a;\n",
    "                t = max(t1, t2);\n",
    "                if (fr + t * dr < 0.0)\n",
    "                {\n",
    "                    t = min(t1, t2);\n",
    "                }\n",
    "            }\n",
    "        }\n",
    "        if (t > -99999.0 && fr + t * dr < 0.0)\n",
    "        {\n",
    "            t = -100000.0;\n",
    "        }\n",
    "    }\n",
    "    return t;\n",
    "}\n",
    "void main()\n",
    "{\n",
    "    highp float t    = dil_grad_t(vUV);\n",
    "    highp float none = t < -99999.0 ? 0.0 : 1.0;\n",
    "    if (uP0.y > 1.5)\n",
    "    {\n",
    "        t = fract(t);\n",
    "    }\n",
    "    else if (uP0.y > 0.5)\n",
    "    {\n",
    "        highp float m = t - 2.0 * floor(t * 0.5);\n",
    "        t = m > 1.0 ? 2.0 - m : m;\n",
    "    }\n",
    "    t = clamp(t, 0.0, 1.0);\n",
    "    lowp vec4 c = texture(uTex, vec2(t * 0.99609375 + 0.001953125, uP0.z));\n",
    "    fColor = c * (vCol.a * none);\n",
    "}\n",
);

/// A layer drawn back through a rounded-rectangle mask (
/// clipRadius). uTex is the layer, premultiplied; vUV spans the box drawn back.
///   uP0 = the clip rectangle (x0, y0, x1, y1), in the layer's pixels
///   uP1 = the corner radii (top-left, top-right, bottom-right, bottom-left)
///   uP2 = (the box's width, its height, one device pixel in the layer's
///          pixels, 0)
/// The mask is a signed distance to the rounded rectangle, faded over a pixel.
pub const ROUND_CLIP: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp vec2  p  = vUV * uP2.xy;\n",
    "    highp vec2  c  = (uP0.xy + uP0.zw) * 0.5;\n",
    "    highp vec2  hs = (uP0.zw - uP0.xy) * 0.5;\n",
    "    highp float r  = p.x < c.x ? (p.y < c.y ? uP1.x : uP1.w) : (p.y < c.y ? uP1.y : uP1.z);\n",
    "    r = clamp(r, 0.0, min(hs.x, hs.y));\n",
    "    highp vec2  q  = abs(p - c) - hs + vec2(r, r);\n",
    "    highp float d  = length(max(q, vec2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;\n",
    "    highp float k  = clamp(0.5 - d / max(uP2.z, 0.0001), 0.0, 1.0);\n",
    "    fColor = texture(uTex, vUV) * (vCol.a * k);\n",
    "}\n",
);

/// A layer drawn back over a copy of what is under it, mixed by a blend mode
/// that needs the backdrop (layer.blendMode). Drawn with blending
/// off: it writes the finished pixel. uTex is the layer, uTex1 the backdrop
/// copy (both premultiplied), and
///   uP0 = (the mode, as BlendMode's number, 0, 0, 0)
///   uP1, uP2 = the backdrop's uv from the layer's: (m00, m01, m10, m11) and
///          (tx, ty), an affine map the backend works out from the quad
/// The formulas are the W3C compositing spec's, source-over.
pub const BLEND_SHADER: &str = concat!(
    "highp float dil_lum(highp vec3 c) { return dot(c, vec3(0.3, 0.59, 0.11)); }\n",
    "highp vec3 dil_clip_color(highp vec3 c)\n",
    "{\n",
    "    highp float l = dil_lum(c);\n",
    "    highp float n = min(min(c.r, c.g), c.b);\n",
    "    highp float x = max(max(c.r, c.g), c.b);\n",
    "    if (n < 0.0)\n",
    "    {\n",
    "        c = vec3(l, l, l) + (c - vec3(l, l, l)) * l / max(l - n, 0.00001);\n",
    "    }\n",
    "    if (x > 1.0)\n",
    "    {\n",
    "        c = vec3(l, l, l) + (c - vec3(l, l, l)) * (1.0 - l) / max(x - l, 0.00001);\n",
    "    }\n",
    "    return c;\n",
    "}\n",
    "highp vec3 dil_set_lum(highp vec3 c, highp float l)\n",
    "{\n",
    "    highp float d = l - dil_lum(c);\n",
    "    return dil_clip_color(c + vec3(d, d, d));\n",
    "}\n",
    "highp float dil_sat(highp vec3 c) { return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b); }\n",
    "highp vec3 dil_set_sat(highp vec3 c, highp float s)\n",
    "{\n",
    "    highp float n = min(min(c.r, c.g), c.b);\n",
    "    highp float x = max(max(c.r, c.g), c.b);\n",
    "    highp vec3  r = vec3(0.0, 0.0, 0.0);\n",
    "    if (x > n)\n",
    "    {\n",
    "        r = (c - vec3(n, n, n)) * s / (x - n);\n",
    "    }\n",
    "    return r;\n",
    "}\n",
    "highp float dil_soft(highp float s, highp float d)\n",
    "{\n",
    "    highp float dd = d <= 0.25 ? ((16.0 * d - 12.0) * d + 4.0) * d : sqrt(d);\n",
    "    return s <= 0.5 ? d - (1.0 - 2.0 * s) * d * (1.0 - d) : d + (2.0 * s - 1.0) * (dd - d);\n",
    "}\n",
    "highp float dil_hard(highp float s, highp float d)\n",
    "{\n",
    "    return s <= 0.5 ? 2.0 * s * d : 1.0 - 2.0 * (1.0 - s) * (1.0 - d);\n",
    "}\n",
    "highp float dil_dodge(highp float s, highp float d)\n",
    "{\n",
    "    highp float r = 1.0;\n",
    "    if (d <= 0.0)\n",
    "    {\n",
    "        r = 0.0;\n",
    "    }\n",
    "    else if (s < 1.0)\n",
    "    {\n",
    "        r = min(1.0, d / (1.0 - s));\n",
    "    }\n",
    "    return r;\n",
    "}\n",
    "highp float dil_burn(highp float s, highp float d)\n",
    "{\n",
    "    highp float r = 0.0;\n",
    "    if (d >= 1.0)\n",
    "    {\n",
    "        r = 1.0;\n",
    "    }\n",
    "    else if (s > 0.0)\n",
    "    {\n",
    "        r = 1.0 - min(1.0, (1.0 - d) / s);\n",
    "    }\n",
    "    return r;\n",
    "}\n",
    "highp vec3 dil_blend(highp float m, highp vec3 s, highp vec3 d)\n",
    "{\n",
    "    highp vec3 b = s;\n",
    "    if (m < 4.5)\n",
    "    {\n",
    "        b = min(s, d);\n",
    "    }\n",
    "    else if (m < 5.5)\n",
    "    {\n",
    "        b = max(s, d);\n",
    "    }\n",
    "    else if (m < 6.5)\n",
    "    {\n",
    "        b = vec3(dil_hard(d.r, s.r), dil_hard(d.g, s.g), dil_hard(d.b, s.b));\n",
    "    }\n",
    "    else if (m < 7.5)\n",
    "    {\n",
    "        b = vec3(dil_soft(s.r, d.r), dil_soft(s.g, d.g), dil_soft(s.b, d.b));\n",
    "    }\n",
    "    else if (m < 8.5)\n",
    "    {\n",
    "        b = vec3(dil_hard(s.r, d.r), dil_hard(s.g, d.g), dil_hard(s.b, d.b));\n",
    "    }\n",
    "    else if (m < 9.5)\n",
    "    {\n",
    "        b = vec3(dil_dodge(s.r, d.r), dil_dodge(s.g, d.g), dil_dodge(s.b, d.b));\n",
    "    }\n",
    "    else if (m < 10.5)\n",
    "    {\n",
    "        b = vec3(dil_burn(s.r, d.r), dil_burn(s.g, d.g), dil_burn(s.b, d.b));\n",
    "    }\n",
    "    else if (m < 11.5)\n",
    "    {\n",
    "        b = abs(s - d);\n",
    "    }\n",
    "    else if (m < 12.5)\n",
    "    {\n",
    "        b = s + d - 2.0 * s * d;\n",
    "    }\n",
    "    else if (m < 13.5)\n",
    "    {\n",
    "        b = dil_set_lum(dil_set_sat(s, dil_sat(d)), dil_lum(d));\n",
    "    }\n",
    "    else if (m < 14.5)\n",
    "    {\n",
    "        b = dil_set_lum(dil_set_sat(d, dil_sat(s)), dil_lum(d));\n",
    "    }\n",
    "    else if (m < 15.5)\n",
    "    {\n",
    "        b = dil_set_lum(s, dil_lum(d));\n",
    "    }\n",
    "    else\n",
    "    {\n",
    "        b = dil_set_lum(d, dil_lum(s));\n",
    "    }\n",
    "    return b;\n",
    "}\n",
    "void main()\n",
    "{\n",
    "    highp vec4 src = texture(uTex, vUV) * vCol.a;\n",
    "    highp vec2 bd  = vec2(uP1.x * vUV.x + uP1.y * vUV.y + uP2.x,\n",
    "                          uP1.z * vUV.x + uP1.w * vUV.y + uP2.y);\n",
    "    highp vec4 dst = texture(uTex1, bd);\n",
    "    highp float sa = src.a;\n",
    "    highp float da = dst.a;\n",
    "    highp vec3  sc = sa > 0.0001 ? src.rgb / sa : vec3(0.0, 0.0, 0.0);\n",
    "    highp vec3  dc = da > 0.0001 ? dst.rgb / da : vec3(0.0, 0.0, 0.0);\n",
    "    highp vec3  b  = clamp(dil_blend(uP0.x, sc, dc), 0.0, 1.0);\n",
    "    fColor = vec4((1.0 - da) * src.rgb + (1.0 - sa) * dst.rgb + sa * da * b, sa + da - sa * da);\n",
    "}\n",
);

/// The colour effects as one colour matrix: Brightness, Contrast,
/// Colorize, Saturation, Desaturate, ColorOverlay, Gamma and MultiEffect's
/// colour, each a 3x4 matrix the CPU works out (dil_layer_fx.cpp). On straight
/// colour, then clamped, then raised to 1/gamma; premultiplied in and out.
///   uP0, uP1, uP2 = the matrix's rows (r, g, b), the fourth number of each the
///                   offset; uP3.x = 1 / gamma
pub const COLOR_MATRIX: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp vec4 p = texture(uTex, vUV);\n",
    "    highp vec3 c = p.a > 0.0001 ? p.rgb / p.a : vec3(0.0, 0.0, 0.0);\n",
    "    highp vec4 c4 = vec4(c, 1.0);\n",
    "    highp vec3 o = clamp(vec3(dot(uP0, c4), dot(uP1, c4), dot(uP2, c4)), 0.0, 1.0);\n",
    "    o = pow(o, vec3(uP3.x, uP3.x, uP3.x));\n",
    "    fColor = vCol * vec4(o * p.a, p.a);\n",
    "}\n",
);

/// The layer through a mask's alpha (Layer.OpacityMask,
/// MultiEffect's mask). uTex1 is the mask's layer, stretched over this one.
///   uP0 = the two ramps' edges, as multieffect.frag's `mask` uniform: the
///         alpha through (x, y), and one less the alpha through (z, w)
///         (dil_effects.cpp works them out from the thresholds and spreads)
///   uP1 = (1 when inverted, 1 for the plain alpha with no thresholds, 0, 0)
///   uP2 = where the item lies in the box (end_layer's map_frame): the mask
///         is read at vUV * uP2.zw + uP2.xy
/// Inverted is the result turned over, not the alpha.
pub const OPACITY_MASK: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp vec4  p = texture(uTex, vUV);\n",
    "    highp float m = texture(uTex1, vUV * uP2.zw + uP2.xy).a;\n",
    "    highp float k = m;\n",
    "    if (uP1.y < 0.5)\n",
    "    {\n",
    "        k = smoothstep(uP0.x, uP0.y, m) * smoothstep(uP0.z, uP0.w, 1.0 - m);\n",
    "        if (uP1.x > 0.5)\n",
    "        {\n",
    "            k = 1.0 - k;\n",
    "        }\n",
    "    }\n",
    "    fColor = vCol * p * k;\n",
    "}\n",
);

/// An inner shadow's last pass: uTex is the layer blurred, uTex1
/// the layer itself; the shadow is where the blurred shape, moved, does not
/// reach, inside the shape.
///   uP0 = the shadow's colour, straight; uP1.xy = where it falls, in uv
pub const INNER_SHADOW: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp vec4  src = texture(uTex1, vUV);\n",
    "    highp float b   = texture(uTex, vUV - uP1.xy).a;\n",
    "    highp float ia  = uP0.a * (1.0 - b);\n",
    "    fColor = vCol * vec4(src.rgb * (1.0 - ia) + uP0.rgb * ia * src.a, src.a);\n",
    "}\n",
);

/// A Canvas pattern: a picture repeated. uv is pattern space --
/// one picture spans 0..1 -- and the picture's texels are premultiplied, as
/// every texture's are.
///   uP0.xy = 1 where it repeats across, down; outside a picture that does
///            not, nothing
pub const PATTERN: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp vec2  t  = vUV;\n",
    "    highp float in_x = uP0.x > 0.5 ? 1.0 : step(0.0, t.x) * step(t.x, 1.0);\n",
    "    highp float in_y = uP0.y > 0.5 ? 1.0 : step(0.0, t.y) * step(t.y, 1.0);\n",
    "    highp vec2  f  = t - floor(t);\n",
    "    highp vec4  p  = texture(uTex, f);\n",
    "    fColor = p * (vCol.a * in_x * in_y);\n",
    "}\n",
);

/// A rounded rectangle's shadow, worked out per pixel rather than blurred from
/// a layer (dil_box_shadow.cpp). vUV is the point in the box's own space, from
/// its centre; vCol the shadow's colour. Nothing is sampled.
///   uP0 = (half the box's width, half its height, sigma, 0 -- or, for an
///          inset shadow, one device pixel in the box's space)
///   uP1 = the corner radii (top-left, top-right, bottom-right, bottom-left)
///   uP2, uP3 = an inset shadow's frame: (its centre from the box's, half its
///          width, half its height) and its corner radii
/// An inset shadow (CSS's `inset`) is the other side of the same sum: the box
/// is the hole the light comes through, so the shadow is what the Gaussian
/// leaves, 1 - a, and it is drawn inside the frame only, whose edge is a
/// signed distance faded over a pixel.
/// A Gaussian (sigma = the blur, cut off at three sigma and made up to 1) of the
/// rounded box: across, the integral of the kernel over the box's width at each
/// height -- exact, by erf -- and down, that summed over twelve heights of the
/// box, which follows the corners' curve. Each side at a height is in by the
/// deeper of its two corners' arcs there, so a corner taller than half the box
/// (radii as fit_corners() leaves them) keeps its whole curve.
pub const BOX_SHADOW: &str = concat!(
    "highp float dil_erf(highp float x)\n",
    "{\n",
    "    highp float a = abs(x);\n",
    "    highp float t = 1.0 / (1.0 + 0.3275911 * a);\n",
    "    highp float y = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;\n",
    "    return sign(x) * (1.0 - y * exp(-a * a));\n",
    "}\n",
    "highp float dil_cdf(highp float t)\n",
    "{\n",
    "    return clamp(0.5 + 0.5 * 1.00270712 * dil_erf(t * 0.70710678), 0.0, 1.0);\n",
    "}\n",
    "highp float dil_inset(highp float d, highp float r)\n",
    "{\n",
    "    return r - sqrt(max(r * r - d * d, 0.0));\n",
    "}\n",
    "void main()\n",
    "{\n",
    "    highp vec2  p = vUV;\n",
    "    highp vec2  h = uP0.xy;\n",
    "    highp float a = 0.0;\n",
    "    highp float s  = max(uP0.z, 0.0001);\n",
    "    highp float y0 = clamp(p.y - 3.0 * s, -h.y, h.y);\n",
    "    highp float y1 = clamp(p.y + 3.0 * s, -h.y, h.y);\n",
    "    highp float st = (y1 - y0) / 12.0;\n",
    "    highp float y  = y0 + st * 0.5;\n",
    "    for (int i = 0; i < 12; ++i)\n",
    "    {\n",
    "        highp float hl = h.x - max(dil_inset(max(uP1.x - h.y - y, 0.0), uP1.x),\n",
    "                                   dil_inset(max(y - h.y + uP1.w, 0.0), uP1.w));\n",
    "        highp float hr = h.x - max(dil_inset(max(uP1.y - h.y - y, 0.0), uP1.y),\n",
    "                                   dil_inset(max(y - h.y + uP1.z, 0.0), uP1.z));\n",
    "        highp float cx = dil_cdf((p.x + hl) / s) - dil_cdf((p.x - hr) / s);\n",
    "        highp float t  = (p.y - y) / s;\n",
    "        a += cx * exp(-0.5 * t * t) * st;\n",
    "        y += st;\n",
    "    }\n",
    "    a = a * 0.40002228 / s;\n",
    "    highp vec2  q  = p - uP2.xy;\n",
    "    highp float r  = q.x < 0.0 ? (q.y < 0.0 ? uP3.x : uP3.w) : (q.y < 0.0 ? uP3.y : uP3.z);\n",
    "    highp vec2  e  = abs(q) - uP2.zw + vec2(r, r);\n",
    "    highp float d  = length(max(e, vec2(0.0, 0.0))) + min(max(e.x, e.y), 0.0) - r;\n",
    "    highp float k  = clamp(0.5 - d / max(uP0.w, 0.0001), 0.0, 1.0);\n",
    "    a = uP0.w > 0.0 ? (1.0 - a) * k : a;\n",
    "    fColor = vCol * a;\n",
    "}\n",
);

/// Distance-field glyphs (dil_font.cpp, Style::sdf): uTex is an atlas page,
/// read as white with the byte as the alpha, and the byte is how far the texel
/// is from the outline -- uP0.x on it, more inside. The coverage is that
/// distance in device pixels, from how fast it changes across the screen, so
/// the edge is a pixel wide at any size and under any transform.
pub const SDF_TEXT: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp float d = texture(uTex, vUV).a;\n",
    "    highp float w = max(length(vec2(dFdx(d), dFdy(d))), 0.0001);\n",
    "    highp float a = clamp((d - uP0.x) / w + 0.5, 0.0, 1.0);\n",
    "    fColor = vCol * a;\n",
    "}\n",
);
