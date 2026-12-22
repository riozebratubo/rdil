//! Text as a path (dil_path_text.cpp; PathText, Context2D's text): the glyphs' own
//! outlines, read from the font by `truetype`.

use super::Path;
use crate::draw::Vec2;
use crate::font::{self, FaceId, Fonts};
use crate::truetype::{VCURVE, VLINE, VMOVE};

impl Fonts {
    /// `text` in a font, as glyph outlines added to `out`, placed so that the top of its
    /// box is at `top_left.y` and its pen starts at `top_left.x`. `px` is the font's pixel
    /// size (0: the default); an empty family is the default one. No shaping: one glyph
    /// per code point, kerned. With `on_baseline`, `top_left` is where the baseline starts.
    #[allow(clippy::too_many_arguments)]
    pub fn add_text_outline(&mut self, out: &mut Path, family: &str, px: f32, weight: i32, italic: bool, text: &[u8], top_left: Vec2, on_baseline: bool) {
        // (a C string in DIL: it ends at the first NUL)
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        if end == 0 {
            return;
        }
        let px = self.size_px(px);
        let sel = self.select(Some(family), weight, italic);
        if sel.face.is_none() {
            return;
        }
        // built at the origin first: where the box's top is is only known once every
        // glyph is in
        let mut local = Path::new();
        local.set_tolerance(out.tolerance());
        let mut s = 0;
        let mut pen = 0.0f32;
        let mut prev_gid = -1;
        let mut prev_face = FaceId::NONE;
        // a slant made up for a face with no italic of its own, as the atlas does
        let slant = if sel.fake_italic { 0.2f32 } else { 0.0 };

        while s < end {
            let (cp, used) = font::utf8_next(text, s, end);
            s += used;
            let f = self.glyph_face(sel.face, cp);
            let gid = self.f(f).info.find_glyph_index(cp as i32);
            let k = self.scale_for(f, px);
            if f == prev_face && prev_gid >= 0 && self.f(f).kern_src != 0 {
                pen += self.f(f).kern_units(prev_gid, gid) as f32 * k;
            }
            // font units have y up; the screen's go down. Baseline at 0.
            let at = |x: i16, y: i16| {
                let yy = -(y as f32) * k;
                Vec2 { x: pen + x as f32 * k - yy * slant, y: yy }
            };
            for p in self.f(f).info.glyph_shape(gid) {
                match p.kind {
                    VMOVE => {
                        if local.has_current() {
                            local.close();
                        }
                        local.move_to(at(p.x, p.y));
                    }
                    VLINE => local.line_to(at(p.x, p.y)),
                    VCURVE => local.quad_to(at(p.cx, p.cy), at(p.x, p.y)),
                    _ => local.cubic_to(at(p.cx, p.cy), at(p.cx1, p.cy1), at(p.x, p.y)),
                }
            }
            if local.has_current() {
                local.close();
            }
            pen += self.advance_unscaled(f, gid) as f32 * k;
            prev_gid = gid;
            prev_face = f;
        }

        if local.empty() {
            return;
        }
        let (lo, _hi) = local.bounds();
        let d = Vec2 { x: top_left.x, y: if on_baseline { top_left.y } else { top_left.y - lo.y } };
        for ci in 0..local.contour_count() {
            let q = local.contour(ci);
            if q.len() < 2 {
                continue;
            }
            out.move_to(Vec2 { x: q[0].x + d.x, y: q[0].y + d.y });
            for p in &q[1..] {
                out.line_to(Vec2 { x: p.x + d.x, y: p.y + d.y });
            }
            if local.contour_closed(ci) {
                out.close();
            }
        }
    }
}

/// [`Fonts::add_text_outline`] on this thread's fonts.
#[allow(clippy::too_many_arguments)]
pub fn add_text_outline(out: &mut Path, family: &str, px: f32, weight: i32, italic: bool, text: &[u8], top_left: Vec2, on_baseline: bool) {
    font::with(|f| f.add_text_outline(out, family, px, weight, italic, text, top_left, on_baseline));
}
