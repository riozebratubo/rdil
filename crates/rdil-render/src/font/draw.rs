//! Drawing laid-out text and hit-testing it (dil_font.cpp's put*, draw, hit).

use super::atlas::{Raster, Rasterised, SDF_PX, size_bucket};
use super::layout::{ELLIPSIS, HYPHEN, Pen, Resolved, Spans, resolve, small_cap};
use super::{Elide, FaceId, Fonts, Layout, STRIKE_OUT, Span, Style, UNDERLINE, Wrap, cx, line_offset, snap_down, utf8_next, with};
use crate::draw::{Corners, DrawList, Flush, Variant, VariantParams, Vec2};

/// How far a synthetic italic leans: the shift at the top of the line, as a fraction of
/// the pixel size.
const SLANT: f32 = 0.21;

pub const ALIGN_JUSTIFY: i32 = 3;
pub const ALIGN_AUTO: i32 = 4;
/// hit(): between lines, past a line's end or on an ellipsis.
pub const NO_HIT: usize = usize::MAX;

fn v2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

impl Fonts {
    /// An underline and/or a line through, from x0 to x1 for text whose baseline is `base`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_decoration(&mut self, dl: &mut DrawList, f: FaceId, px: f32, bold: i32, deco: u8, x0: f32, x1: f32, base: f32, col: u32) {
        if deco == 0 || x1 <= x0 {
            return;
        }
        let (under, thick) = self.decoration_metrics(f, px, if bold != 0 { 700 } else { 400 });
        let thick = thick.max(1.0);
        if deco & UNDERLINE != 0 {
            let y = (base + under).round();
            dl.add_rect_filled(v2(x0, y), v2(x1, y + thick), col, Corners::all(0.0), Flush::default());
        }
        if deco & STRIKE_OUT != 0 {
            let y = (base - self.ascent(f, px) / 3.0).round();
            dl.add_rect_filled(v2(x0, y), v2(x1, y + thick), col, Corners::all(0.0), Flush::default());
        }
    }

    /// One glyph, on whatever page it landed on.
    pub(crate) fn put_raster(&mut self, dl: &mut DrawList, r: &Resolved, g: &Rasterised, mut x: f32, mut y: f32, col: u32) {
        if g.blank || g.page < 0 || g.page as usize >= self.atlas.pages.len() {
            return;
        }
        let frame = self.atlas.frame;
        let pg = &mut self.atlas.pages[g.page as usize];
        pg.last_used = frame; // not the page to wipe this frame
        let tex = pg.tex;
        if g.kind >= 3 {
            // a hinted glyph is ink on whole pixels: put on whole device pixels
            let (mut tx, mut ty) = (0.0, 0.0);
            if dl.transform_translation_only() {
                tx = dl.transform().tx;
                ty = dl.transform().ty;
            }
            x = (x + tx + 0.5).floor() - tx;
            y = (y + ty + 0.5).floor() - ty;
        }
        let (a, b) = (v2(x + g.x0, y + g.y0), v2(x + g.x1, y + g.y1));
        if !r.slant {
            dl.add_image(tex, a, b, v2(g.u0, g.v0), v2(g.u1, g.v1), col);
        } else {
            // sheared about the baseline, so the foot stays where it is and the head leans
            let base = y + self.baseline(r.face, r.px);
            let ta = (base - a.y) * SLANT;
            let tb = (base - b.y) * SLANT;
            let p = [v2(a.x + ta, a.y), v2(b.x + ta, a.y), v2(b.x + tb, b.y), v2(a.x + tb, b.y)];
            let uv = [v2(g.u0, g.v0), v2(g.u1, g.v0), v2(g.u1, g.v1), v2(g.u0, g.v1)];
            dl.add_image_quad(tex, &p, &uv, col);
        }
    }

    /// A distance-field glyph, scaled from SDF_PX to the size it is drawn at.
    fn put_sdf(&mut self, dl: &mut DrawList, r: &Resolved, g: &Rasterised, x: f32, y: f32, col: u32) {
        if g.blank || g.page < 0 || g.page as usize >= self.atlas.pages.len() {
            return;
        }
        let frame = self.atlas.frame;
        let pg = &mut self.atlas.pages[g.page as usize];
        pg.last_used = frame;
        let tex = pg.tex;
        let k = r.px / SDF_PX;
        let base = y + self.baseline(r.face, r.px);
        let (a, b) = (v2(x + g.x0 * k, base + g.y0 * k), v2(x + g.x1 * k, base + g.y1 * k));
        let ta = if r.slant { (base - a.y) * SLANT } else { 0.0 };
        let tb = if r.slant { (base - b.y) * SLANT } else { 0.0 };
        let p = [v2(a.x + ta, a.y), v2(b.x + ta, a.y), v2(b.x + tb, b.y), v2(a.x + tb, b.y)];
        let uv = [v2(g.u0, g.v0), v2(g.u1, g.v0), v2(g.u1, g.v1), v2(g.u0, g.v1)];
        dl.add_image_quad(tex, &p, &uv, col);
    }

    /// One code point at the pen; the pen's new x. `base`, when not below 0: the baseline
    /// of the line `y` is the top of, which the glyph is put on rather than its own face's.
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, dl: &mut DrawList, r_: &Resolved, mut bucket: u32, cp_: u32, x: f32, mut y: f32, col: u32, base: f32) -> f32 {
        if r_.face.is_none() {
            return x;
        }
        // a small capital: its capital, smaller, with its baseline on the line's
        let (mut r, mut cp) = (*r_, cp_);
        if small_cap(&mut r, &mut cp) {
            bucket = size_bucket(r.px);
            if base < 0.0 {
                y += self.baseline(r_.face, r_.px) - self.baseline(r.face, r.px);
            }
        }
        if base >= 0.0 {
            y += base - self.baseline(r.face, r.px);
        }
        // only under the variant draw() set: a distance field drawn as coverage is a blur
        if r.sdf && self.atlas.sdf && dl.variant() == Variant::SdfText {
            let g = self.rasterise_sdf(r.face, cp, r.bold);
            self.put_sdf(dl, &r, &g, x, y, col);
        } else if dl.variant() == Variant::LcdText {
            let g = self.rasterise_lcd(r.face, bucket, cp, r.bold);
            self.put_raster(dl, &r, &g, x, y, col);
        } else {
            let g = self.rasterise(r.face, bucket, cp, r.bold);
            self.put_raster(dl, &r, &g, x, y, col);
        }
        x + self.glyph_advance(r_, cp_)
    }

    /// A byte range of the text, in whatever spans cover it; the pen's new x.
    #[allow(clippy::too_many_arguments)]
    fn put_range(&mut self, dl: &mut DrawList, st: &Style, spans: &Spans, t: &[u8], from: usize, to: usize, mut x: f32, y: f32, col: u32, line_base: f32, space_extra: f32) -> f32 {
        let (mut s, e) = (from, to);
        // what the spans say holds from one span edge to the next
        let mut r = Resolved::default();
        let mut c = col;
        let mut yr = y; // the run's top: its baseline on the line's
        let mut until = 0usize; // the first byte past which it has to be asked again
        let mut since = 1usize; // ...and the first it holds from (none yet)
        let mut pen = Pen::default();
        // the run's underline or strikeout, drawn from where it started to where the pen
        // is when it ends
        let mut dk = 0u8;
        let (mut dx0, mut dbase, mut dc) = (0.0f32, 0.0f32, 0u32);
        let mut dr = Resolved::default();
        let n = spans.s.len();
        while s < e {
            let (cp, used) = utf8_next(t, s, e);
            let at = s;
            if at >= until || at < since {
                if dk != 0 {
                    self.draw_decoration(dl, dr.face, dr.px, dr.bold, dk, dx0, x, dbase, dc);
                }
                dk = 0;
                r = resolve(st, spans, at);
                c = col;
                yr = if line_base >= 0.0 && r.face.is_some() { y + line_base - self.baseline(r.face, r.px) } else { y };
                until = usize::MAX;
                since = at;
                let (over, next) = spans.at(at);
                if next >= 0 {
                    // in order: the span over it, which ends the run, or the next one
                    if over >= 0 {
                        let sp = &spans.s[over as usize];
                        if sp.has_col {
                            c = sp.col;
                        }
                        dk = sp.deco;
                        until = sp.to;
                    } else if (next as usize) < n {
                        until = spans.s[next as usize].from;
                    }
                } else {
                    let mut found = false;
                    for sp in spans.s {
                        if !found && at >= sp.from && at < sp.to {
                            if sp.has_col {
                                c = sp.col;
                            }
                            dk = sp.deco;
                            found = true;
                        }
                        if sp.from > at && sp.from < until {
                            until = sp.from;
                        }
                        if sp.to > at && sp.to < until {
                            until = sp.to;
                        }
                    }
                }
                if dk != 0 && r.face.is_some() {
                    dr = r;
                    dc = c;
                    dx0 = x;
                    dbase = yr + self.baseline(r.face, r.px);
                } else {
                    dk = 0;
                }
            }

            if cp == 0x0A || cp == 0x0D {
                pen.prev = cp;
            } else {
                let (adv, k) = self.pen_go(&mut pen, &r, cp);
                x += k;
                if cp != 9 && r.face.is_some() && !(HYPHEN && cp == 0xAD) {
                    self.put(dl, &r, size_bucket(r.px), cp, x, yr, c, -1.0);
                }
                if r.face.is_some() {
                    x += adv - k;
                }
                // justified: every space widened
                if cp == 0x20 && space_extra != 0.0 {
                    x += space_extra;
                    pen.x += space_extra;
                }
            }
            s += used;
        }
        if dk != 0 {
            self.draw_decoration(dl, dr.face, dr.px, dr.bold, dk, dx0, x, dbase, dc);
        }
        x
    }

    /// Where line `i` of `lay` starts across, for a box `box_w` wide (0: the layout's own)
    /// whose left edge is `x`: aligned as draw() aligns it and rounded down.
    #[allow(clippy::too_many_arguments)]
    pub fn line_left(&self, st: &Style, lay: &Layout, t: &[u8], i: usize, mut x: f32, mut align: i32, box_w: f32) -> f32 {
        if i >= lay.lines.len() {
            return if st.exact_x { x } else { snap_down(x) };
        }
        let ln = &lay.lines[i];
        let w = if box_w > 0.0 { box_w } else { lay.w };
        if align == ALIGN_AUTO || align == ALIGN_JUSTIFY {
            align = if if ln.complex() { ln.rtl } else { cx::plain_line_rtl(st, t, ln) } { 2 } else { 0 };
        }
        if align == 1 {
            x += (w - ln.width) * 0.5;
        } else if align == 2 {
            x += w - ln.width;
        }
        if st.exact_x { x } else { snap_down(x) }
    }

    /// Draws a layout: `at` is the top-left of the first line's box. `align` is 0 left,
    /// 1 centre, 2 right, 3 justified, 4 by each line's own direction; `box_w` the width
    /// to align inside (0 means the layout's own).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, dl: &mut DrawList, st: &Style, lay: &Layout, t: &[u8], spans: &[Span], at: Vec2, col: u32, align: i32, box_w: f32) {
        if lay.lines.is_empty() || col & 0xFF00_0000 == 0 {
            return;
        }
        let spans = &Spans::new(spans);
        let lh = if st.line_height > 0.0 { st.line_height } else { self.line_height(st.face, st.px) };
        let w = if box_w > 0.0 { box_w } else { lay.w };

        // distance-field glyphs are drawn through their own variant, whose one number is
        // where the outline is
        let sdf = st.sdf && self.atlas.sdf;
        let mut sdf_p = VariantParams::default();
        sdf_p.p[0] = 128.0 / 255.0;
        if sdf {
            dl.set_variant(Variant::SdfText, Some(&sdf_p));
        }

        // ClearType: under nothing but a translation, so each subpixel lands on its own;
        // else (and on a backend without the blend) greyscale
        let lcd = !sdf && self.atlas.raster == Raster::DWriteClearType && self.atlas.sys.is_some_and(|s| (s.lcd_ok)()) && dl.variant() == Variant::None && dl.transform_translation_only();
        if lcd {
            dl.set_variant(Variant::LcdText, Some(&VariantParams::default()));
        }

        // A run starts on whole pixels of the coordinates it is drawn in, rounded down.
        let moved_only = dl.transform_translation_only();
        let oy = if moved_only { dl.transform().ty } else { 0.0 };
        let top = snap_down(at.y);

        let line_y = |i: usize| {
            if lay.lines[i].h > 0.0 { lay.lines[i].top } else { line_offset(i, lh) }
        };
        let line_h = |i: usize| {
            if lay.lines[i].h > 0.0 { lay.lines[i].h } else { lh }
        };

        // the lines inside the clip, give or take one: only under a translation
        let (mut first, mut last) = (0, lay.lines.len());
        if moved_only && lh > 0.0 && lay.lines.len() > 8 {
            let cl = dl.clip();
            let (y0, y1) = (cl.y0 - oy - lh, cl.y1 - oy + lh);
            let (mut lo, mut hi) = (0, lay.lines.len());
            while lo < hi {
                let mid = (lo + hi) / 2;
                if top + line_y(mid) + line_h(mid) <= y0 {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            first = lo;
            hi = lay.lines.len();
            while lo < hi {
                let mid = (lo + hi) / 2;
                if top + line_y(mid) < y1 {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            last = lo;
        }

        for i in first..last {
            let ln = lay.lines[i];
            let mut x = self.line_left(st, lay, t, i, at.x, align, w);
            let y = top + line_y(i);
            let lb = if ln.h > 0.0 { ln.base } else { -1.0 }; // its baseline, for put()
            if ln.complex() {
                // shaped glyphs are ordinary ones
                if sdf || lcd {
                    dl.set_variant(Variant::None, None);
                }
                self.cx_draw_line(dl, lay, &ln, spans, x, y, col);
                if sdf {
                    dl.set_variant(Variant::SdfText, Some(&sdf_p));
                }
                if lcd {
                    dl.set_variant(Variant::LcdText, Some(&VariantParams::default()));
                }
                continue;
            }
            let r = resolve(st, spans, ln.from);
            if ln.ellipsis == 1 {
                x = self.put(dl, &r, size_bucket(r.px), ELLIPSIS, x, y, col, lb);
            }
            let js = justify_space(lay, t, i, align, w) + st.space_extra;
            x = self.put_range(dl, st, spans, t, ln.from, ln.to, x, y, col, lb, js);
            if ln.ellipsis == 2 {
                x = self.put(dl, &r, size_bucket(r.px), ELLIPSIS, x, y, col, lb);
                x = self.put_range(dl, st, spans, t, ln.from2, ln.to2, x, y, col, lb, 0.0);
            } else if ln.ellipsis == 3 {
                x = self.put(dl, &r, size_bucket(r.px), ELLIPSIS, x, y, col, lb);
            }
            if ln.hyphen && ln.to > ln.from {
                let rh = resolve(st, spans, ln.to - 1);
                self.put(dl, &rh, size_bucket(rh.px), 0x2D, x, y, col, lb);
            }
        }
        if sdf || lcd {
            dl.set_variant(Variant::None, None);
        }
    }

    /// Where draw(), given the same arguments, puts the character under `p`: its byte
    /// offset in `t`, or NO_HIT.
    #[allow(clippy::too_many_arguments)]
    pub fn hit(&mut self, st: &Style, lay: &Layout, t: &[u8], spans: &[Span], at: Vec2, align: i32, box_w: f32, p: Vec2) -> usize {
        if lay.lines.is_empty() {
            return NO_HIT;
        }
        let spans = &Spans::new(spans);
        let lh = if st.line_height > 0.0 { st.line_height } else { self.line_height(st.face, st.px) };
        let w = if box_w > 0.0 { box_w } else { lay.w };
        let top = snap_down(at.y);
        if lh <= 0.0 || p.y < top {
            return NO_HIT;
        }
        // the line draw() puts there: the last whose top is at or above the point
        let line_y = |i: usize| {
            if lay.lines[i].h > 0.0 { lay.lines[i].top } else { line_offset(i, lh) }
        };
        let (mut lo, mut hi) = (0, lay.lines.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if line_y(mid) <= p.y - top {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return NO_HIT;
        }
        let li = lo - 1;
        // past the last line: below where a next one would start
        if li + 1 == lay.lines.len() && p.y - top >= (lay.h + 0.5).floor() {
            return NO_HIT;
        }
        let ln = lay.lines[li];
        let mut x = self.line_left(st, lay, t, li, at.x, align, w);
        if p.x < x {
            return NO_HIT;
        }
        if ln.complex() {
            return cx::hit_line(lay, &ln, p.x - x);
        }
        let js = justify_space(lay, t, li, align, w) + st.space_extra; // as draw() widens spaces

        if ln.ellipsis == 1 {
            self.skip_ellipsis(st, spans, ln.from, &mut x);
        }
        let mut at_char = self.hit_walk(st, spans, t, ln.from, ln.to, &mut x, js, p.x);
        if at_char != NO_HIT {
            return at_char;
        }
        if ln.ellipsis == 2 {
            self.skip_ellipsis(st, spans, ln.from, &mut x);
            at_char = self.hit_walk(st, spans, t, ln.from2, ln.to2, &mut x, js, p.x);
        }
        at_char
    }

    fn skip_ellipsis(&mut self, st: &Style, spans: &Spans, from: usize, x: &mut f32) {
        let r = resolve(st, spans, from);
        if r.face.is_some() {
            *x += self.glyph_advance(&r, ELLIPSIS);
        }
    }

    /// A character owns from where it is drawn to where the next one is, so a pair kerned
    /// apart leaves no gap between them that hits neither.
    #[allow(clippy::too_many_arguments)]
    fn hit_walk(&mut self, st: &Style, spans: &Spans, t: &[u8], from: usize, to: usize, x: &mut f32, js: f32, px: f32) -> usize {
        let (mut s, e) = (from, to);
        let mut pen = Pen::default();
        let mut last = NO_HIT; // the character before, drawn from last_x
        let mut last_x = 0.0;
        while s < e {
            let (cp, used) = utf8_next(t, s, e);
            let here = s;
            if cp == 0x0A || cp == 0x0D {
                pen.prev = cp;
            } else {
                let r = resolve(st, spans, here);
                let (a, k) = self.pen_go(&mut pen, &r, cp);
                let adv = if r.face.is_some() { a - k } else { 0.0 };
                *x += k;
                if last != NO_HIT && px >= last_x && px < *x {
                    return last;
                }
                last = here;
                last_x = *x;
                *x += adv;
                if cp == 0x20 && js != 0.0 {
                    *x += js;
                    pen.x += js;
                }
            }
            s += used;
        }
        if last != NO_HIT && px >= last_x && px < *x {
            return last;
        }
        NO_HIT
    }

    /// Code points [from, to) of `s` in a style, laid out as one line and drawn as a plain
    /// Text's is.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled_cps(&mut self, dl: &mut DrawList, st: &Style, at: Vec2, col: u32, s: &[u32], from: usize, to: usize) {
        if st.face.is_none() || from >= to || to > s.len() || col & 0xFF00_0000 == 0 {
            return;
        }
        let mut u8 = Vec::with_capacity((to - from) * 2);
        for &c in &s[from..to] {
            push_utf8(&mut u8, c);
        }
        let mut lay = Layout::default();
        self.lay_out_plain(&mut lay, st, &u8, 0.0, Wrap::None, 0, Elide::None);
        self.draw(dl, st, &lay, &u8, &[], at, col, 0, 0.0);
    }

    /// Text in one face, wrapped at `wrap_w` when that is above 0.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(&mut self, dl: &mut DrawList, f: FaceId, px: f32, at: Vec2, col: u32, t: &[u8], wrap_w: f32) {
        if f.is_none() || t.is_empty() || col & 0xFF00_0000 == 0 {
            return;
        }
        let st = Style::new(f, px);
        let one = [Span { from: 0, to: t.len(), ..Span::default() }];
        let mut lay = Layout::default();
        self.lay_out(&mut lay, &st, t, &one, wrap_w, if wrap_w > 0.0 { Wrap::Word } else { Wrap::None }, 0, Elide::None);
        self.draw(dl, &st, &lay, t, &one, at, col, 0, 0.0);
    }

    /// Code points [from, to) of `s`, the pen starting at `at`: what the text editors use.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cps(&mut self, dl: &mut DrawList, f: FaceId, px: f32, at: Vec2, col: u32, s: &[u32], from: usize, mut to: usize) {
        if f.is_none() || from >= to || from >= s.len() || col & 0xFF00_0000 == 0 {
            return;
        }
        if to > s.len() {
            to = s.len();
        }
        let r = Resolved { face: f, px, ..Resolved::default() };
        let bucket = size_bucket(px);
        let mut x = snap_down(at.x);
        let y = snap_down(at.y);
        let mut pen = Pen::default();
        for &c in &s[from..to] {
            let (adv, k) = self.pen_go(&mut pen, &r, c);
            x += k;
            if c != 9 {
                self.put(dl, &r, bucket, c, x, y, col, -1.0);
            }
            x += adv - k;
        }
    }

    /// One glyph by its index (what a shaper or a path's text produced), at the pen.
    /// One character at the pen on the baseline `base`, from `f` or whichever loaded face
    /// has it: for a caller that places its own glyphs.
    #[allow(clippy::too_many_arguments)]
    pub fn put_char(&mut self, dl: &mut DrawList, f: FaceId, px: f32, cp: u32, bold: i32, slant: bool, x: f32, base: f32, col: u32) {
        let face = self.glyph_face(f, cp);
        let gid = self.glyph_index(face, cp);
        let top = (base + 0.5).floor() - self.ascent(face, px);
        self.put_gid(dl, face, px, gid, bold, slant, x, top, col);
    }

    /// False when there is no room this frame.
    #[allow(clippy::too_many_arguments)]
    pub fn put_gid(&mut self, dl: &mut DrawList, f: FaceId, px: f32, gid: i32, bold: i32, slant: bool, x: f32, y: f32, col: u32) -> bool {
        if self.face(f).is_none() || gid < 0 {
            return false;
        }
        #[cfg(feature = "text-emoji")]
        if self.is_colour_face(f) {
            let cg = self.rasterise_colour(f, size_bucket(px), gid);
            let Some(cg) = cg else { return false };
            if cg.kind == 1 {
                // as it is, the text's own alpha over it
                let r = Resolved { face: f, px, ..Resolved::default() };
                self.put_raster(dl, &r, &cg, x, y, (col & 0xFF00_0000) | 0x00FF_FFFF);
                return true;
            }
        }
        let g = self.rasterise_gid(f, size_bucket(px), gid, bold);
        let r = Resolved { face: f, px, bold, slant, ..Resolved::default() };
        self.put_raster(dl, &r, &g, x, y, col);
        g.blank || g.page >= 0
    }
}

/// What each space inside line `i` is widened by when `align` is ALIGN_JUSTIFY: 0 for any
/// other alignment, a paragraph's last line, an elided or a shaped one, or a line with no
/// space inside it.
pub fn justify_space(lay: &Layout, t: &[u8], i: usize, align: i32, box_w: f32) -> f32 {
    if align != ALIGN_JUSTIFY || i + 1 >= lay.lines.len() {
        return 0.0;
    }
    let ln = &lay.lines[i];
    if ln.complex() || ln.ellipsis != 0 || ln.to <= ln.from {
        return 0.0;
    }
    // a paragraph's last line: a line break ends it, or comes before the next
    let next = lay.lines[i + 1].from;
    if (ln.to - 1..next).any(|k| t[k] == b'\n' || t[k] == b'\r') {
        return 0.0;
    }
    let mut e = ln.to;
    while e > ln.from && t[e - 1] == b' ' {
        e -= 1;
    }
    let spaces = t[ln.from..e].iter().filter(|&&c| c == b' ').count();
    let w = if box_w > 0.0 { box_w } else { lay.w };
    if spaces > 0 && w > ln.width { (w - ln.width) / spaces as f32 } else { 0.0 }
}

/// A code point as UTF-8, as DIL's editors write theirs (a surrogate as three bytes).
pub(crate) fn push_utf8(out: &mut Vec<u8>, c: u32) {
    if c < 0x80 {
        out.push(c as u8);
    } else if c < 0x800 {
        out.push((0xC0 | (c >> 6)) as u8);
        out.push((0x80 | (c & 0x3F)) as u8);
    } else if c < 0x10000 {
        out.push((0xE0 | (c >> 12)) as u8);
        out.push((0x80 | ((c >> 6) & 0x3F)) as u8);
        out.push((0x80 | (c & 0x3F)) as u8);
    } else {
        out.push((0xF0 | (c >> 18)) as u8);
        out.push((0x80 | ((c >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((c >> 6) & 0x3F)) as u8);
        out.push((0x80 | (c & 0x3F)) as u8);
    }
}

// ---- DIL's free functions ----

#[allow(clippy::too_many_arguments)]
pub fn put_char(dl: &mut DrawList, f: FaceId, px: f32, cp: u32, bold: i32, slant: bool, x: f32, base: f32, col: u32) {
    with(|s| s.put_char(dl, f, px, cp, bold, slant, x, base, col));
}
#[allow(clippy::too_many_arguments)]
pub fn draw_decoration(dl: &mut DrawList, f: FaceId, px: f32, bold: i32, deco: u8, x0: f32, x1: f32, base: f32, col: u32) {
    with(|s| s.draw_decoration(dl, f, px, bold, deco, x0, x1, base, col));
}
pub fn line_left(st: &Style, lay: &Layout, t: &[u8], i: usize, x: f32, align: i32, box_w: f32) -> f32 {
    with(|s| s.line_left(st, lay, t, i, x, align, box_w))
}
#[allow(clippy::too_many_arguments)]
pub fn draw(dl: &mut DrawList, st: &Style, lay: &Layout, t: &[u8], spans: &[Span], at: Vec2, col: u32, align: i32, box_w: f32) {
    with(|s| s.draw(dl, st, lay, t, spans, at, col, align, box_w));
}
#[allow(clippy::too_many_arguments)]
pub fn hit(st: &Style, lay: &Layout, t: &[u8], spans: &[Span], at: Vec2, align: i32, box_w: f32, p: Vec2) -> usize {
    with(|s| s.hit(st, lay, t, spans, at, align, box_w, p))
}
pub fn draw_styled_cps(dl: &mut DrawList, st: &Style, at: Vec2, col: u32, s: &[u32], from: usize, to: usize) {
    with(|f| f.draw_styled_cps(dl, st, at, col, s, from, to));
}
pub fn draw_text(dl: &mut DrawList, f: FaceId, px: f32, at: Vec2, col: u32, t: &[u8], wrap_w: f32) {
    with(|s| s.draw_text(dl, f, px, at, col, t, wrap_w));
}
#[allow(clippy::too_many_arguments)]
pub fn draw_cps(dl: &mut DrawList, f: FaceId, px: f32, at: Vec2, col: u32, s: &[u32], from: usize, to: usize) {
    with(|fo| fo.draw_cps(dl, f, px, at, col, s, from, to));
}
