//! Colour glyphs (DIL's dil_textcolor.h / .cpp): what makes an emoji a picture rather than
//! a shape.
//!
//! Opt-in (`text-emoji`, which needs `text-shaping`): a face is asked whether it has
//! colour tables, and a glyph of one is painted into a bitmap -- COLR v0 layers and v1
//! paint graphs through HarfBuzz's paint API onto a small software compositor (gradients,
//! transforms, clips, blend modes), CBDT and sbix bitmaps by decoding the PNG and scaling
//! it -- which `atlas` then packs into an RGBA page. Plain faces never get here.

use super::cx::hb;
use super::{FaceId, Fonts};
use crate::draw::f2i;
use rdil_harfbuzz::paint::{self, ColorLine, ColorStop, Extents, Op, Outline, Painter, mode};

/// A painted glyph: straight alpha, top row first.
pub(crate) struct Bitmap {
    pub w: i32,
    pub h: i32,
    /// of the bitmap's left edge from the pen, px
    pub left: f32,
    /// of its top edge from the face's baseline, px (up is negative)
    pub top: f32,
    pub rgba: Vec<u8>,
}

// std::min / std::max as C++ has them (which one a NaN picks is part of the arithmetic)
fn fmin(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}
fn fmax(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

/// x' = a x + c y + e; y' = b x + d y + f
#[derive(Clone, Copy)]
struct Mat {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Mat {
    /// this applied after `t`: p -> this(t(p))
    fn after(&self, t: &Mat) -> Mat {
        Mat { a: self.a * t.a + self.c * t.b, b: self.b * t.a + self.d * t.b, c: self.a * t.c + self.c * t.d, d: self.b * t.c + self.d * t.d, e: self.a * t.e + self.c * t.f + self.e, f: self.b * t.e + self.d * t.f + self.f }
    }
    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
    fn invert(&self) -> Option<Mat> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return None;
        }
        let k = 1.0 / det;
        let (a, b, c, d) = (self.d * k, -self.b * k, -self.c * k, self.a * k);
        Some(Mat { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }
}

#[derive(Clone, Copy)]
struct Pt {
    x: f32,
    y: f32,
}

fn flatten(p: &Outline, m: &Mat) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    let mut pen = Pt { x: 0.0, y: 0.0 };
    let mut k = 0;
    let tx = |x: f32, y: f32| {
        let (x, y) = m.apply(x, y);
        Pt { x, y }
    };
    fn flush(cur: &mut Vec<Pt>, out: &mut Vec<Vec<Pt>>) {
        if cur.len() >= 2 {
            out.push(cur.clone());
        }
        cur.clear();
    }
    let steps = |len: f32, most: i32| {
        let n = f2i((len.sqrt() * 1.2).ceil());
        2.max(if n < most { n } else { most })
    };
    for op in &p.ops {
        match op {
            Op::Move => {
                flush(&mut cur, &mut out);
                pen = tx(p.v[k], p.v[k + 1]);
                k += 2;
                cur.push(pen);
            }
            Op::Line => {
                pen = tx(p.v[k], p.v[k + 1]);
                k += 2;
                cur.push(pen);
            }
            Op::Quad => {
                let (c, t) = (tx(p.v[k], p.v[k + 1]), tx(p.v[k + 2], p.v[k + 3]));
                k += 4;
                let len = (c.x - pen.x).abs() + (c.y - pen.y).abs() + (t.x - c.x).abs() + (t.y - c.y).abs();
                let n = steps(len, 24);
                for i in 1..=n {
                    let s = i as f32 / n as f32;
                    let u = 1.0 - s;
                    cur.push(Pt { x: u * u * pen.x + 2.0 * u * s * c.x + s * s * t.x, y: u * u * pen.y + 2.0 * u * s * c.y + s * s * t.y });
                }
                pen = t;
            }
            Op::Cubic => {
                let (c1, c2, t) = (tx(p.v[k], p.v[k + 1]), tx(p.v[k + 2], p.v[k + 3]), tx(p.v[k + 4], p.v[k + 5]));
                k += 6;
                let len = (c1.x - pen.x).abs() + (c1.y - pen.y).abs() + (c2.x - c1.x).abs() + (c2.y - c1.y).abs() + (t.x - c2.x).abs() + (t.y - c2.y).abs();
                let n = steps(len, 32);
                for i in 1..=n {
                    let s = i as f32 / n as f32;
                    let u = 1.0 - s;
                    cur.push(Pt { x: u * u * u * pen.x + 3.0 * u * u * s * c1.x + 3.0 * u * s * s * c2.x + s * s * s * t.x, y: u * u * u * pen.y + 3.0 * u * u * s * c1.y + 3.0 * u * s * s * c2.y + s * s * s * t.y });
                }
                pen = t;
            }
            Op::Close => flush(&mut cur, &mut out),
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// Coverage of a set of closed polygons in a w x h bitmap, 0..255. Signed-area
/// accumulation: exact for non-overlapping contours, which is what outlines are.
fn fill(polys: &[Vec<Pt>], w: i32, h: i32) -> Vec<u8> {
    let stride = (w + 2) as usize;
    let mut acc = vec![0.0f32; stride * h as usize];
    let (wf, hf) = (w as f32, h as f32);

    let mut line = |mut p0: Pt, mut p1: Pt| {
        if p0.y == p1.y {
            return;
        }
        let mut dir = 1.0f32;
        if p0.y > p1.y {
            std::mem::swap(&mut p0, &mut p1);
            dir = -1.0;
        }
        if p1.y <= 0.0 || p0.y >= hf {
            return;
        }
        let dxdy = (p1.x - p0.x) / (p1.y - p0.y);
        let mut x = p0.x;
        if p0.y < 0.0 {
            x -= p0.y * dxdy;
            p0.y = 0.0;
        }
        if p1.y > hf {
            p1.y = hf;
        }
        let (y0, y1) = (f2i(p0.y.floor()), f2i(p1.y.ceil()));
        let mut y = y0;
        while y < y1 && y < h {
            let row = &mut acc[y as usize * stride..(y as usize + 1) * stride];
            let dy = fmin((y + 1) as f32, p1.y) - fmax(y as f32, p0.y);
            let xn = x + dxdy * dy;
            let d = dy * dir;
            let (mut xa, mut xb) = (fmin(x, xn), fmax(x, xn));
            // outside to the left, all of it lands in column 0; to the right, past the last
            xa = fmax(0.0, fmin(wf, xa));
            xb = fmax(0.0, fmin(wf, xb));
            let xaf = xa.floor();
            let xai = f2i(xaf) as usize;
            let xbc = xb.ceil();
            let xbi = f2i(xbc) as usize;
            if xbi <= xai + 1 {
                let xmf = 0.5 * (xa + xb) - xaf;
                row[xai] += d - d * xmf;
                row[xai + 1] += d * xmf;
            } else {
                let s = 1.0 / (xb - xa);
                let x0f = xa - xaf;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = xb - xbc + 1.0;
                let am = 0.5 * s * x1f * x1f;
                row[xai] += d * a0;
                if xbi == xai + 2 {
                    row[xai + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    row[xai + 1] += d * (a1 - a0);
                    for v in &mut row[xai + 2..xbi - 1] {
                        *v += d * s;
                    }
                    let a2 = a1 + (xbi as i32 - xai as i32 - 3) as f32 * s;
                    row[xbi - 1] += d * (1.0 - a2 - am);
                }
                row[xbi] += d * am;
            }
            x = xn;
            y += 1;
        }
    };

    for poly in polys {
        for i in 0..poly.len() {
            line(poly[i], poly[(i + 1) % poly.len()]);
        }
    }

    let mut mask = vec![0u8; (w * h) as usize];
    for y in 0..h as usize {
        let mut sum = 0.0f32;
        for x in 0..w as usize {
            sum += acc[y * stride + x];
            let c = fmin(1.0, sum.abs());
            mask[y * w as usize + x] = f2i(c * 255.0 + 0.5) as u8;
        }
    }
    mask
}

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

const NONE: Rgba = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

// hb_color_t is BGRA, unpremultiplied
fn alpha(c: u32) -> f32 {
    (c & 0xFF) as f32
}
fn red(c: u32) -> f32 {
    ((c >> 8) & 0xFF) as f32
}
fn green(c: u32) -> f32 {
    ((c >> 16) & 0xFF) as f32
}
fn blue(c: u32) -> f32 {
    ((c >> 24) & 0xFF) as f32
}

fn from_hb(c: u32, is_foreground: bool, fg: u32) -> Rgba {
    if is_foreground { Rgba { r: red(fg) / 255.0, g: green(fg) / 255.0, b: blue(fg) / 255.0, a: alpha(fg) / 255.0 * alpha(c) / 255.0 } } else { Rgba { r: red(c) / 255.0, g: green(c) / 255.0, b: blue(c) / 255.0, a: alpha(c) / 255.0 } }
}

/// Source-over of one premultiplied pixel, scaled by `cov`, onto dst.
fn over(dst: &mut [f32], mut sr: f32, mut sg: f32, mut sb: f32, mut sa: f32, cov: f32) {
    sr *= cov;
    sg *= cov;
    sb *= cov;
    sa *= cov;
    let k = 1.0 - sa;
    dst[0] = sr + dst[0] * k;
    dst[1] = sg + dst[1] * k;
    dst[2] = sb + dst[2] * k;
    dst[3] = sa + dst[3] * k;
}

/// The canvas the paint graph is drawn on.
struct Canvas {
    w: i32,
    h: i32,
    fg: u32,
    xf: Vec<Mat>,
    /// the product so far, one per push
    clip: Vec<Vec<u8>>,
    /// premultiplied RGBA, w * h * 4 each
    layers: Vec<Vec<f32>>,
}

struct Stops {
    s: Vec<ColorStop>,
    extend: i32,
    min: f32,
    max: f32,
}

fn read_stops(cl: &ColorLine) -> Stops {
    let (mut s, extend) = cl.stops();
    let (mut min, mut max) = (0.0, 1.0);
    if !s.is_empty() {
        (min, max) = paint::normalize_color_line(&mut s);
    }
    Stops { s, extend, min, max }
}

fn stop_colour(st: &Stops, mut t: f32, fg: u32) -> Rgba {
    let (Some(first), Some(last)) = (st.s.first(), st.s.last()) else {
        return NONE;
    };
    match st.extend {
        paint::EXTEND_REPEAT => t -= t.floor(),
        paint::EXTEND_REFLECT => {
            t = t.abs();
            let k = t - 2.0 * (t * 0.5).floor();
            t = if k > 1.0 { 2.0 - k } else { k };
        }
        _ => t = fmax(0.0, fmin(1.0, t)),
    }
    // premultiplied interpolation between the two stops round t
    let pm = |s: &ColorStop| {
        let c = from_hb(s.color, s.is_foreground != 0, fg);
        Rgba { r: c.r * c.a, g: c.g * c.a, b: c.b * c.a, a: c.a }
    };
    let out = if t <= first.offset {
        pm(first)
    } else if t >= last.offset {
        pm(last)
    } else {
        let mut i = 1;
        while i < st.s.len() && st.s[i].offset < t {
            i += 1;
        }
        let (a, b) = (pm(&st.s[i - 1]), pm(&st.s[i]));
        let span = st.s[i].offset - st.s[i - 1].offset;
        let u = if span > 0.0 { (t - st.s[i - 1].offset) / span } else { 1.0 };
        Rgba { r: a.r + (b.r - a.r) * u, g: a.g + (b.g - a.g) * u, b: a.b + (b.b - a.b) * u, a: a.a + (b.a - a.a) * u }
    };
    if out.a <= 0.0 {
        return NONE;
    }
    Rgba { r: out.r / out.a, g: out.g / out.a, b: out.b / out.a, a: out.a }
}

fn blend_channel(m: i32, cs: f32, cb: f32) -> f32 {
    match m {
        mode::MULTIPLY => cs * cb,
        mode::SCREEN => cb + cs - cb * cs,
        mode::OVERLAY => {
            if cb <= 0.5 {
                2.0 * cs * cb
            } else {
                1.0 - 2.0 * (1.0 - cs) * (1.0 - cb)
            }
        }
        mode::DARKEN => fmin(cs, cb),
        mode::LIGHTEN => fmax(cs, cb),
        mode::COLOR_DODGE => {
            if cb == 0.0 {
                0.0
            } else if cs >= 1.0 {
                1.0
            } else {
                fmin(1.0, cb / (1.0 - cs))
            }
        }
        mode::COLOR_BURN => {
            if cb >= 1.0 {
                1.0
            } else if cs <= 0.0 {
                0.0
            } else {
                1.0 - fmin(1.0, (1.0 - cb) / cs)
            }
        }
        mode::HARD_LIGHT => {
            if cs <= 0.5 {
                2.0 * cs * cb
            } else {
                1.0 - 2.0 * (1.0 - cs) * (1.0 - cb)
            }
        }
        mode::SOFT_LIGHT => {
            if cs <= 0.5 {
                return cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb);
            }
            let dd = if cb <= 0.25 { ((16.0 * cb - 12.0) * cb + 4.0) * cb } else { cb.sqrt() };
            cb + (2.0 * cs - 1.0) * (dd - cb)
        }
        mode::DIFFERENCE => (cs - cb).abs(),
        mode::EXCLUSION => cb + cs - 2.0 * cb * cs,
        _ => cs,
    }
}

/// Halves an RGBA (premultiplied) image by averaging 2x2.
fn halve(img: &mut Vec<f32>, w: &mut i32, h: &mut i32) {
    let (nw, nh) = (1.max(*w / 2), 1.max(*h / 2));
    let mut out = vec![0.0f32; (nw * nh) as usize * 4];
    for y in 0..nh {
        for x in 0..nw {
            for k in 0..4 {
                let mut s = 0.0f32;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let (sx, sy) = ((*w - 1).min(x * 2 + dx), (*h - 1).min(y * 2 + dy));
                        s += img[(sy * *w + sx) as usize * 4 + k];
                    }
                }
                out[(y * nw + x) as usize * 4 + k] = s / 4.0;
            }
        }
    }
    *img = out;
    *w = nw;
    *h = nh;
}

impl Canvas {
    fn m(&self) -> Mat {
        *self.xf.last().expect("the base transform")
    }

    /// Pushes the clip a path makes, in the current transform.
    fn push_clip_from(&mut self, p: &Outline) {
        let polys = flatten(p, &self.m());
        let mut mask = fill(&polys, self.w, self.h);
        if let Some(prev) = self.clip.last() {
            for (m, p) in mask.iter_mut().zip(prev) {
                *m = ((*m as u32 * *p as u32 + 127) / 255) as u8;
            }
        }
        self.clip.push(mask);
    }

    /// Fills the clip with whatever `colour_at(x, y)` says, source-over.
    fn paint_region(&mut self, colour_at: impl Fn(f32, f32) -> Rgba) {
        let (w, h) = (self.w as usize, self.h as usize);
        let mask = self.clip.last();
        let dst = self.layers.last_mut().expect("the base layer");
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let cov = mask.map_or(1.0, |m| m[i] as f32 / 255.0);
                if cov <= 0.0 {
                    continue;
                }
                let s = colour_at(x as f32 + 0.5, y as f32 + 0.5);
                if s.a <= 0.0 {
                    continue;
                }
                over(&mut dst[i * 4..i * 4 + 4], s.r * s.a, s.g * s.a, s.b * s.a, s.a, cov);
            }
        }
    }
}

impl Painter for Canvas {
    fn push_transform(&mut self, xx: f32, yx: f32, xy: f32, yy: f32, dx: f32, dy: f32) {
        let t = Mat { a: xx, b: yx, c: xy, d: yy, e: dx, f: dy };
        self.xf.push(self.m().after(&t));
    }

    fn pop_transform(&mut self) {
        self.xf.pop();
    }

    fn push_clip_outline(&mut self, outline: &Outline) {
        self.push_clip_from(outline);
    }

    fn push_clip_rectangle(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.push_clip_from(&Outline { ops: vec![Op::Move, Op::Line, Op::Line, Op::Line, Op::Close], v: vec![x0, y0, x1, y0, x1, y1, x0, y1] });
    }

    fn pop_clip(&mut self) {
        self.clip.pop();
    }

    fn color(&mut self, is_foreground: bool, color: u32) {
        let s = from_hb(color, is_foreground, self.fg);
        self.paint_region(|_, _| s);
    }

    fn linear_gradient(&mut self, line: &ColorLine, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        let st = read_stops(line);
        let Some(inv) = self.m().invert() else { return };
        let (ax, ay, bx, by) = paint::reduce_linear_anchors(x0, y0, x1, y1, x2, y2);
        let (dx, dy) = (bx - ax, by - ay);
        let (px0, py0) = (ax + st.min * dx, ay + st.min * dy);
        let (ddx, ddy) = ((st.max - st.min) * dx, (st.max - st.min) * dy);
        let len2 = ddx * ddx + ddy * ddy;
        let fg = self.fg;
        self.paint_region(|x, y| {
            let (lx, ly) = inv.apply(x, y);
            let t = if len2 > 0.0 { ((lx - px0) * ddx + (ly - py0) * ddy) / len2 } else { 0.0 };
            stop_colour(&st, t, fg)
        });
    }

    fn radial_gradient(&mut self, line: &ColorLine, x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32) {
        let st = read_stops(line);
        let Some(inv) = self.m().invert() else { return };
        let (cx0, cy0, rr0) = (x0 + st.min * (x1 - x0), y0 + st.min * (y1 - y0), r0 + st.min * (r1 - r0));
        let (cx1, cy1, rr1) = (x0 + st.max * (x1 - x0), y0 + st.max * (y1 - y0), r0 + st.max * (r1 - r0));
        let (dcx, dcy, dr) = (cx1 - cx0, cy1 - cy0, rr1 - rr0);
        let a = dcx * dcx + dcy * dcy - dr * dr;
        let fg = self.fg;
        self.paint_region(|x, y| {
            let (lx, ly) = inv.apply(x, y);
            let (pdx, pdy) = (lx - cx0, ly - cy0);
            let b = pdx * dcx + pdy * dcy + rr0 * dr;
            let cc = pdx * pdx + pdy * pdy - rr0 * rr0;
            let mut s = 0.0f32;
            let mut ok = false;
            if a.abs() < 1e-9 {
                if b.abs() > 1e-9 {
                    s = cc / (2.0 * b);
                    ok = rr0 + s * dr >= 0.0;
                }
            } else {
                let disc = b * b - a * cc;
                if disc >= 0.0 {
                    let sq = disc.sqrt();
                    let (s1, s2) = ((b + sq) / a, (b - sq) / a);
                    let (hi, lo) = (fmax(s1, s2), fmin(s1, s2));
                    if rr0 + hi * dr >= 0.0 {
                        s = hi;
                        ok = true;
                    } else if rr0 + lo * dr >= 0.0 {
                        s = lo;
                        ok = true;
                    }
                }
            }
            if !ok {
                return NONE;
            }
            stop_colour(&st, s, fg)
        });
    }

    fn sweep_gradient(&mut self, line: &ColorLine, x0: f32, y0: f32, a0: f32, a1: f32) {
        let st = read_stops(line);
        let Some(inv) = self.m().invert() else { return };
        let (s0, s1) = (a0 + st.min * (a1 - a0), a0 + st.max * (a1 - a0));
        let span = s1 - s0;
        let two_pi = std::f32::consts::TAU;
        let fg = self.fg;
        self.paint_region(|x, y| {
            let (lx, ly) = inv.apply(x, y);
            let mut ang = (ly - y0).atan2(lx - x0);
            if ang < 0.0 {
                ang += two_pi;
            }
            // the angle is not wrapped past 2 pi: only the part of the colour line that
            // falls in [0, 2 pi) is painted, the rest by its extend
            let t = if span.abs() > 1e-9 { (ang - s0) / span } else { 0.0 };
            stop_colour(&st, t, fg)
        });
    }

    fn push_group(&mut self) {
        self.layers.push(vec![0.0; (self.w * self.h) as usize * 4]);
    }

    fn pop_group(&mut self, m: i32) {
        if self.layers.len() < 2 {
            return;
        }
        let src = self.layers.pop().expect("two layers");
        let mask = self.clip.last();
        let dst = self.layers.last_mut().expect("one layer");
        for i in 0..(self.w * self.h) as usize {
            let cov = mask.map_or(1.0, |k| k[i] as f32 / 255.0);
            let s = &src[i * 4..i * 4 + 4];
            let o = &mut dst[i * 4..i * 4 + 4];
            let (sa, da) = (s[3] * cov, o[3]);
            let (sr, sg, sb) = (s[0] * cov, s[1] * cov, s[2] * cov);
            // Porter-Duff factors for src and dst
            let factors = match m {
                mode::CLEAR => Some((0.0, 0.0)),
                mode::SRC => Some((1.0, 0.0)),
                mode::DEST => Some((0.0, 1.0)),
                mode::SRC_OVER => Some((1.0, 1.0 - sa)),
                mode::DEST_OVER => Some((1.0 - da, 1.0)),
                mode::SRC_IN => Some((da, 0.0)),
                mode::DEST_IN => Some((0.0, sa)),
                mode::SRC_OUT => Some((1.0 - da, 0.0)),
                mode::DEST_OUT => Some((0.0, 1.0 - sa)),
                mode::SRC_ATOP => Some((da, 1.0 - sa)),
                mode::DEST_ATOP => Some((1.0 - da, sa)),
                mode::XOR => Some((1.0 - da, 1.0 - sa)),
                mode::PLUS => Some((1.0, 1.0)),
                // not separable: drawn over
                mode::HSL_HUE | mode::HSL_SATURATION | mode::HSL_COLOR | mode::HSL_LUMINOSITY => Some((1.0, 1.0 - sa)),
                _ => None,
            };
            if let Some((fa, fb)) = factors {
                o[0] = fmin(1.0, sr * fa + o[0] * fb);
                o[1] = fmin(1.0, sg * fa + o[1] * fb);
                o[2] = fmin(1.0, sb * fa + o[2] * fb);
                o[3] = fmin(1.0, sa * fa + da * fb);
                continue;
            }
            // separable blend modes, on straight colours, composed source-over
            let ra = sa + da - sa * da;
            let bs = [if sa > 0.0 { sr / sa } else { 0.0 }, if sa > 0.0 { sg / sa } else { 0.0 }, if sa > 0.0 { sb / sa } else { 0.0 }];
            let bd = [if da > 0.0 { o[0] / da } else { 0.0 }, if da > 0.0 { o[1] / da } else { 0.0 }, if da > 0.0 { o[2] / da } else { 0.0 }];
            for k in 0..3 {
                let b = blend_channel(m, bs[k], bd[k]);
                let mix = (1.0 - da) * bs[k] + da * b;
                o[k] = sa * mix + (1.0 - sa) * o[k];
            }
            o[3] = ra;
        }
    }

    fn image(&mut self, data: &[u8], width: u32, height: u32, format: u32, extents: Option<Extents>) -> bool {
        let Some(ext) = extents else { return false };
        if data.is_empty() {
            return false;
        }
        let mut img: Vec<f32>; // premultiplied
        let (mut iw, mut ih);
        if format == paint::IMAGE_FORMAT_PNG {
            let Ok(d) = rdil_image::png::decode_png(data) else {
                return false;
            };
            (iw, ih) = (d.width, d.height);
            img = vec![0.0; (iw * ih) as usize * 4];
            for i in 0..(iw * ih) as usize {
                let a = d.rgba[i * 4 + 3] as f32 / 255.0;
                img[i * 4] = d.rgba[i * 4] as f32 / 255.0 * a;
                img[i * 4 + 1] = d.rgba[i * 4 + 1] as f32 / 255.0 * a;
                img[i * 4 + 2] = d.rgba[i * 4 + 2] as f32 / 255.0 * a;
                img[i * 4 + 3] = a;
            }
        } else if format == paint::IMAGE_FORMAT_BGRA && width != 0 && height != 0 && width <= 4096 && height <= 4096 && data.len() as u64 >= width as u64 * height as u64 * 4 {
            (iw, ih) = (width as i32, height as i32);
            img = vec![0.0; (iw * ih) as usize * 4];
            for i in 0..(iw * ih) as usize {
                img[i * 4] = data[i * 4 + 2] as f32 / 255.0;
                img[i * 4 + 1] = data[i * 4 + 1] as f32 / 255.0;
                img[i * 4 + 2] = data[i * 4] as f32 / 255.0;
                img[i * 4 + 3] = data[i * 4 + 3] as f32 / 255.0;
            }
        } else {
            return false;
        }

        // where it goes in local space: x_bearing, y_bearing (top, up), width, height (negative)
        let (lx0, ly_top) = (ext.x_bearing as f32, ext.y_bearing as f32);
        let (lx1, ly_bot) = (lx0 + ext.width as f32, ly_top + ext.height as f32);
        let m = self.m();
        let Some(inv) = m.invert() else { return false };
        if lx1 == lx0 || ly_top == ly_bot {
            return false;
        }
        // how much smaller than the picture the destination is, to average down first
        let (sx, sy) = m.apply(lx0, ly_top);
        let (ex, ey) = m.apply(lx1, ly_bot);
        let (dest_w, dest_h) = ((ex - sx).abs(), (ey - sy).abs());
        while dest_w > 0.0 && dest_h > 0.0 && iw as f32 > dest_w * 2.0 && ih as f32 > dest_h * 2.0 && iw > 1 && ih > 1 {
            halve(&mut img, &mut iw, &mut ih);
        }

        self.paint_region(|x, y| {
            let (lx, ly) = inv.apply(x, y);
            let (u, v) = ((lx - lx0) / (lx1 - lx0), (ly - ly_top) / (ly_bot - ly_top));
            if u < 0.0 || u >= 1.0 || v < 0.0 || v >= 1.0 {
                return NONE;
            }
            let (fx, fy) = (u * iw as f32 - 0.5, v * ih as f32 - 0.5);
            let (x0, y0) = (f2i(fx.floor()), f2i(fy.floor()));
            let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
            let mut acc = [0.0f32; 4];
            for j in 0..2 {
                for i in 0..2 {
                    let (px, py) = (0.max((iw - 1).min(x0 + i)), 0.max((ih - 1).min(y0 + j)));
                    let wgt = (if i != 0 { tx } else { 1.0 - tx }) * (if j != 0 { ty } else { 1.0 - ty });
                    for (k, a) in acc.iter_mut().enumerate() {
                        *a += img[(py * iw + px) as usize * 4 + k] * wgt;
                    }
                }
            }
            if acc[3] <= 0.0 {
                return NONE;
            }
            Rgba { r: acc[0] / acc[3], g: acc[1] / acc[3], b: acc[2] / acc[3], a: acc[3] }
        });
        true
    }
}

impl Fonts {
    /// Whether the face has any colour table at all. Cached per face.
    pub(crate) fn is_colour_face(&self, f: FaceId) -> bool {
        let Some(face) = self.face(f) else {
            return false;
        };
        hb::with(face.id, face.data, |h| {
            if h.colour < 0 {
                h.colour = h.font.as_ref().is_some_and(|font| font.is_colour()) as i8;
            }
            h.colour > 0
        })
    }

    /// Paints glyph `gid` of `f` at `px`; None when this glyph has no colour form (a
    /// digit in an emoji font), which then draws as an ordinary shape.
    pub(crate) fn colour_render(&mut self, f: FaceId, gid: i32, px: f32) -> Option<Bitmap> {
        let (id, data) = self.face(f).map(|face| (face.id, face.data))?;
        if gid <= 0 || !hb::with(id, data, |h| h.font.is_some()) {
            return None;
        }
        let k = self.scale_for(f, px); // px per font unit
        let upem = f2i(1.0 / self.f(f).info.scale_for_mapping_em_to_pixels(1.0) + 0.5);
        let adv = fmax(self.advance_unscaled(f, gid) as f32 * k, upem as f32 * k * 0.5);
        // the box the glyph is painted into: its advance wide, from the descent to the
        // ascent, with a pixel to spare on every side
        let asc = fmax(self.ascent(f, px), 1.0);
        let desc = self.descent(f, px); // negative
        let pad = 1.0f32;
        let left = -pad;
        let top_up = asc + pad;
        let w = 1.max(f2i((adv + 2.0 * pad).ceil()));
        let h = 1.max(f2i((asc - desc + 2.0 * pad).ceil()));
        if w > 512 || h > 512 {
            return None;
        }
        let mut c = Canvas { w, h, fg: 0xFF00_0000, xf: vec![Mat { a: k, b: 0.0, c: 0.0, d: -k, e: -left, f: top_up }], clip: Vec::new(), layers: vec![vec![0.0; (w * h) as usize * 4]] };
        if !hb::with(id, data, |hf| hf.font.as_ref().is_some_and(|font| font.paint_glyph(gid as u32, &mut c, 0, 0xFF00_0000))) {
            return None;
        }
        let mut out = Bitmap { w, h, left, top: -top_up, rgba: vec![0; (w * h) as usize * 4] };
        let px0 = &c.layers[0];
        let mut any = false;
        for i in 0..(w * h) as usize {
            let a = px0[i * 4 + 3];
            if a <= 0.0 {
                continue;
            }
            any = true;
            for q in 0..3 {
                out.rgba[i * 4 + q] = f2i(fmin(255.0, px0[i * 4 + q] / a * 255.0 + 0.5)) as u8;
            }
            out.rgba[i * 4 + 3] = f2i(fmin(255.0, a * 255.0 + 0.5)) as u8;
        }
        if any { Some(out) } else { None }
    }
}
