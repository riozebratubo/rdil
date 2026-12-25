//! Box shadows worked out per pixel (DIL's dil_box_shadow.h/.cpp): a rounded rectangle's
//! shadow as one quad through the BoxShadow variant -- a CSS box-shadow, or the one a
//! layer's Shadow effect casts, both a Gaussian -- rather than a layer blurred twice.

use crate::draw::{ClipRect, Corners, DrawIdx, DrawList, Flush, Variant, VariantParams, VariantShader, Vec2, fit_corners, register_variant_shader};

static SHADERS: VariantShader = VariantShader { glsl: Some(rdil_shaders::variant_glsl::BOX_SHADOW), d3d11: crate::gpu::d3d11_code!(PS_BOXSHADOW), spirv: crate::gpu::spirv_code!(BOX_SHADOW_FRAG), msl: crate::gpu::msl_code!(MSL_BOX_SHADOW_FRAG, "dil_BoxShadowFrag").0, msl_entry: crate::gpu::msl_code!(MSL_BOX_SHADOW_FRAG, "dil_BoxShadowFrag").1 };

/// Registers the BoxShadow variant's shaders (the first shadow does).
pub fn use_box_shadow() {
    register_variant_shader(Variant::BoxShadow, Some(&SHADERS));
}

/// A CSS box-shadow (RectangularShadow), in the coordinates being drawn in.
#[derive(Clone, Copy, Debug)]
pub struct RectShadowSpec {
    pub a: Vec2,
    pub b: Vec2,
    pub offset: Vec2,
    pub blur: f32,
    pub spread: f32,
    pub radii: Corners,
    pub color: u32,
    /// CSS's `inset`: the shadow falls inside the box, cast by its edges. The spread then
    /// grows the shadow inwards.
    pub inset: bool,
}

impl Default for RectShadowSpec {
    fn default() -> RectShadowSpec {
        RectShadowSpec { a: Vec2::default(), b: Vec2::default(), offset: Vec2::default(), blur: 10.0, spread: 0.0, radii: Corners::default(), color: 0xFF00_0000, inset: false }
    }
}

/// The quad `a`..`b` through the variant, uv measured from `centre` -- or, with a `hole`
/// strictly inside it, the frame between the two.
fn quad(dl: &mut DrawList, a: Vec2, b: Vec2, centre: Vec2, vp: &VariantParams, color: u32, hole: Option<&ClipRect>) {
    if b.x <= a.x || b.y <= a.y || (color >> 24) == 0 {
        return;
    }
    use_box_shadow();
    dl.set_variant(Variant::BoxShadow, Some(vp));
    dl.prim_begin();
    let i = dl.vtx_index();
    let at = |dl: &mut DrawList, x: f32, y: f32| dl.prim_vtx(Vec2::new(x, y), Vec2::new(x - centre.x, y - centre.y), color);
    match hole {
        Some(h) if h.x0 > a.x && h.y0 > a.y && h.x1 < b.x && h.y1 < b.y && !h.empty() => {
            for (x, y) in [(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y), (h.x0, h.y0), (h.x1, h.y0), (h.x1, h.y1), (h.x0, h.y1)] {
                at(dl, x, y);
            }
            for k in 0..4 as DrawIdx {
                let n = (k + 1) & 3;
                for x in [i + k, i + n, i + 4 + n, i + k, i + 4 + n, i + 4 + k] {
                    dl.prim_idx(x);
                }
            }
        }
        _ => {
            for (x, y) in [(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)] {
                at(dl, x, y);
            }
            for x in [i, i + 1, i + 2, i, i + 2, i + 3] {
                dl.prim_idx(x);
            }
        }
    }
    dl.prim_end();
    dl.set_variant(Variant::None, None);
}

/// A corner of a box grown by `spread`, as CSS box-shadow rounds it (DIL's
/// spread_radius).
fn spread_radius(r: f32, spread: f32) -> f32 {
    if r <= 0.0 {
        0.0
    } else if spread < 0.0 {
        (r + spread).max(0.0)
    } else if r >= spread {
        r + spread
    } else {
        let k = r / spread - 1.0;
        r + spread * (1.0 + k * k * k)
    }
}

/// A CSS box-shadow of the box: it grown by the spread, its corners by CSS's
/// rule, under the Gaussian of the blur. With `inset`, the shadow inside the box instead.
pub fn draw_rect_shadow(dl: &mut DrawList, s: &RectShadowSpec) {
    let (w, h) = (s.b.x - s.a.x, s.b.y - s.a.y);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = fit_corners(w, h, s.radii);
    if s.inset {
        // The hole the light comes through: the box moved by the offset and shrunk by the
        // spread. The shader draws what its Gaussian leaves, inside the box's own outline
        // (uP2, uP3), over the box and one device pixel more for that outline's soft edge.
        let px = dl.fringe_px().max(0.001);
        let (hw, hh) = ((w * 0.5 - s.spread).max(0.0), (h * 0.5 - s.spread).max(0.0));
        let hole = fit_corners(hw * 2.0, hh * 2.0, Corners::new(spread_radius(r.tl, -s.spread), spread_radius(r.tr, -s.spread), spread_radius(r.br, -s.spread), spread_radius(r.bl, -s.spread)));
        let c = Vec2::new((s.a.x + s.b.x) * 0.5 + s.offset.x, (s.a.y + s.b.y) * 0.5 + s.offset.y);
        let mut vp = VariantParams::default();
        vp.p[0] = hw;
        vp.p[1] = hh;
        // (no blur is a hard edge here, as CSS draws it: a third of a pixel of sigma is its
        // anti-aliasing, where the outer shadow's half pixel would ring the whole box)
        vp.p[2] = (s.blur * 0.5).max(0.35 * px);
        vp.p[3] = px;
        vp.p[4] = hole.tl;
        vp.p[5] = hole.tr;
        vp.p[6] = hole.br;
        vp.p[7] = hole.bl;
        vp.p[8] = -s.offset.x;
        vp.p[9] = -s.offset.y;
        vp.p[10] = w * 0.5;
        vp.p[11] = h * 0.5;
        vp.p[12] = r.tl;
        vp.p[13] = r.tr;
        vp.p[14] = r.br;
        vp.p[15] = r.bl;
        quad(dl, Vec2::new(s.a.x - px, s.a.y - px), Vec2::new(s.b.x + px, s.b.y + px), c, &vp, s.color, None);
        return;
    }
    let grown = Corners::new(spread_radius(r.tl, s.spread), spread_radius(r.tr, s.spread), spread_radius(r.br, s.spread), spread_radius(r.bl, s.spread));
    draw_gaussian_shadow(dl, Vec2::new(s.a.x - s.spread, s.a.y - s.spread), Vec2::new(s.b.x + s.spread, s.b.y + s.spread), grown, s.blur, s.offset, s.color, false);
}

/// The shadow a layer's Shadow effect of `radius` casts from the rounded rectangle a..b:
/// kBlur's Gaussian. `covered`: the shape is drawn over it next, opaque, so what lies under
/// it is left out.
#[allow(clippy::too_many_arguments)]
pub fn draw_gaussian_shadow(dl: &mut DrawList, a: Vec2, b: Vec2, radii: Corners, radius: f32, offset: Vec2, color: u32, covered: bool) {
    let (hw, hh) = ((b.x - a.x) * 0.5, (b.y - a.y) * 0.5);
    if hw <= 0.0 || hh <= 0.0 {
        return;
    }
    let r = fit_corners(hw * 2.0, hh * 2.0, radii);
    // no blur: the shape itself, moved and tinted
    if !(radius > 0.0) {
        if (color >> 24) != 0 {
            dl.add_rect_filled(Vec2::new(a.x + offset.x, a.y + offset.y), Vec2::new(b.x + offset.x, b.y + offset.y), color, r, Flush::default());
        }
        return;
    }
    let sigma = if radius * 0.5 > 0.5 { radius * 0.5 } else { 0.5 };
    let reach = sigma * 3.0 + 1.0;
    let c = Vec2::new((a.x + b.x) * 0.5 + offset.x, (a.y + b.y) * 0.5 + offset.y);
    let mut vp = VariantParams::default();
    vp.p[0] = hw;
    vp.p[1] = hh;
    vp.p[2] = sigma;
    vp.p[4] = r.tl;
    vp.p[5] = r.tr;
    vp.p[6] = r.br;
    vp.p[7] = r.bl;
    let hole = covered.then(|| {
        let m = 2.0 * dl.fringe_px();
        let k = 0.2929f32;
        let (in_l, in_r) = (r.tl.max(r.bl) * k + m, r.tr.max(r.br) * k + m);
        let (in_t, in_b) = (r.tl.max(r.tr) * k + m, r.bl.max(r.br) * k + m);
        ClipRect::new(a.x + in_l, a.y + in_t, b.x - in_r, b.y - in_b)
    });
    quad(dl, Vec2::new(c.x - hw - reach, c.y - hh - reach), Vec2::new(c.x + hw + reach, c.y + hh + reach), c, &vp, color, hole.as_ref());
}
