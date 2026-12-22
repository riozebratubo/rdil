//! Paths (DIL's dil_path.h / dil_path.cpp): building one -- curves flattened as they are
//! added -- stroking it and filling it, the SVG path subset, and the optional parts (dash,
//! split crossings, stencil fill, hit test) in modules of their own, as DIL keeps them in
//! translation units of their own.
//!
//! The arithmetic is DIL's statement for statement (`tools/path-parity`).

mod dash;
mod fill;
mod fill_scan;
mod hit;
mod split;
mod stencil;
mod stroke;
mod svg;
mod text;

pub use dash::dash_path;
pub use fill::{fill_path, stroke_overlaps};
pub use hit::path_fill_contains;
pub use split::split_crossings;
pub use stencil::fill_path_stencil;
pub use stroke::stroke_path;
pub use svg::parse_svg_path;
pub use text::add_text_outline;

use crate::draw::{LayerKey, PI, Vec2, f2i};

/// How a stroke ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Cap {
    #[default]
    Flat,
    Square,
    Round,
}

/// How a stroke turns a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Join {
    #[default]
    Miter,
    Bevel,
    Round,
}

/// Which side of a crossing counts as inside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FillRule {
    #[default]
    OddEven,
    Winding,
}

/// Two points closer than this are one point.
pub const SAME_POINT: f32 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    /// SVG's ratio: the miter's length over the width
    pub miter_limit: f32,
    /// past the limit, cut off square (as the reference's stroker does) rather than bevelled
    pub miter_clip: bool,
}

impl Default for StrokeStyle {
    fn default() -> StrokeStyle {
        StrokeStyle { width: 1.0, cap: Cap::Flat, join: Join::Miter, miter_limit: 4.0, miter_clip: false }
    }
}

/// A pen's miterLimit as StrokeStyle::miter_limit.
pub fn miter_from_pen(pen: f32) -> f32 {
    if pen > 0.0 { (4.0 * pen * pen + 1.0).sqrt() } else { 1.0 }
}

pub(crate) fn col_clear(c: u32) -> u32 {
    c & 0x00FF_FFFF
}
pub(crate) fn invisible(c: u32) -> bool {
    (c & 0xFF00_0000) == 0
}
pub(crate) fn len(v: Vec2) -> f32 {
    (v.x * v.x + v.y * v.y).sqrt()
}
pub(crate) fn unit(v: Vec2) -> Vec2 {
    let d = len(v);
    if d > 0.0 { Vec2::new(v.x / d, v.y / d) } else { Vec2::new(0.0, 0.0) }
}
/// The left-hand normal of a direction, y down.
pub(crate) fn left_of(d: Vec2) -> Vec2 {
    Vec2::new(d.y, -d.x)
}
pub(crate) fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Twice the signed area of a polygon, counted from its first point.
pub(crate) fn area2(p: &[Vec2]) -> f32 {
    let n = p.len();
    if n < 3 {
        return 0.0;
    }
    let o = p[0];
    let mut a = 0.0f32;
    let mut i = n - 1;
    for j in 0..n {
        a += (p[i].x - o.x) * (p[j].y - o.y) - (p[j].x - o.x) * (p[i].y - o.y);
        i = j;
    }
    a
}

pub(crate) fn is_number(v: f32) -> bool {
    // DIL's `v - v == 0`: neither infinite nor NaN
    v.is_finite()
}
fn is_point(p: Vec2) -> bool {
    is_number(p.x) && is_number(p.y)
}

/// How many segments a curve needs at a tolerance.
fn curve_steps(deviation: f32, tol: f32) -> i32 {
    if !(deviation > 0.0) {
        return 1;
    }
    let want = (deviation / tol).sqrt().ceil();
    if !(want >= 1.0) {
        return 1;
    }
    if want > 200.0 { 200 } else { f2i(want) }
}

/// The most a flattened curve may turn from one segment to the next.
pub(crate) const SMOOTH_TURN: f32 = 0.5;
/// ...and the cosine of a little more, which the stroker asks of two segments' normals.
pub(crate) const SMOOTH_JOINT: f32 = 0.86;

/// A path: contours of points, curves flattened as they are added.
#[derive(Clone, Debug)]
pub struct Path {
    pts: Vec<Vec2>,
    starts: Vec<i32>,
    closed: Vec<u8>,
    dot: Vec<u8>,
    tol: f32,
    prev_anchor: Vec2,
    prev_by: LayerKey,
    has_prev_anchor: bool,
    touching: bool,
    fold: std::cell::Cell<i8>,
    fold_key: std::cell::Cell<u64>,
}

impl Default for Path {
    fn default() -> Path {
        Path {
            pts: Vec::new(),
            starts: Vec::new(),
            closed: Vec::new(),
            dot: Vec::new(),
            tol: 0.25,
            prev_anchor: Vec2::default(),
            prev_by: LayerKey::NONE,
            has_prev_anchor: false,
            touching: false,
            fold: std::cell::Cell::new(-1),
            fold_key: std::cell::Cell::new(0),
        }
    }
}

impl Path {
    pub fn new() -> Path {
        Path::default()
    }

    /// The greatest distance a flattened curve may stray from the true one, in pixels.
    pub fn set_tolerance(&mut self, px: f32) {
        self.tol = if px > 0.001 { px } else { 0.001 };
    }
    pub fn tolerance(&self) -> f32 {
        self.tol
    }

    /// Contours that meet at points without crossing (what split_crossings() writes).
    pub fn set_touching(&mut self, on: bool) {
        self.touching = on;
    }
    pub fn touching(&self) -> bool {
        self.touching
    }

    pub fn clear(&mut self) {
        self.pts.clear();
        self.starts.clear();
        self.closed.clear();
        self.dot.clear();
        self.has_prev_anchor = false;
        self.touching = false;
    }

    pub fn empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// The anchor point before current(), for a Catmull-Rom curve's tangent; `by` names
    /// the kind of element that ended at current().
    pub fn set_prev_anchor(&mut self, p: Vec2, by: LayerKey) {
        self.prev_anchor = p;
        self.prev_by = by;
        self.has_prev_anchor = true;
    }
    pub fn prev_anchor(&self) -> Vec2 {
        if self.has_prev_anchor { self.prev_anchor } else { self.current() }
    }
    pub fn prev_anchor_by(&self) -> LayerKey {
        if self.has_prev_anchor { self.prev_by } else { LayerKey::NONE }
    }

    pub fn close_contour(&mut self, i: usize) {
        self.closed[i] = 1;
    }

    pub fn current(&self) -> Vec2 {
        self.pts.last().copied().unwrap_or_default()
    }
    pub fn has_current(&self) -> bool {
        !self.pts.is_empty() && !self.starts.is_empty()
    }

    pub fn contour_count(&self) -> usize {
        self.starts.len()
    }
    pub fn contour(&self, i: usize) -> &[Vec2] {
        let from = self.starts[i] as usize;
        &self.pts[from..from + self.contour_size(i)]
    }
    pub fn contour_size(&self, i: usize) -> usize {
        let from = self.starts[i];
        let to = if i + 1 < self.starts.len() { self.starts[i + 1] } else { self.pts.len() as i32 };
        (to - from) as usize
    }
    pub fn contour_closed(&self, i: usize) -> bool {
        self.closed[i] != 0
    }
    /// A contour of one point that had a line of no length drawn: a round cap's dot.
    pub fn contour_dot(&self, i: usize) -> bool {
        self.dot[i] != 0
    }

    /// The box every point falls in.
    pub fn bounds(&self) -> (Vec2, Vec2) {
        let Some(&first) = self.pts.first() else {
            return (Vec2::default(), Vec2::default());
        };
        let (mut lo, mut hi) = (first, first);
        for p in &self.pts {
            lo.x = if p.x < lo.x { p.x } else { lo.x };
            lo.y = if p.y < lo.y { p.y } else { lo.y };
            hi.x = if p.x > hi.x { p.x } else { hi.x };
            hi.y = if p.y > hi.y { p.y } else { hi.y };
        }
        (lo, hi)
    }

    /// What fill_path() found the last time: whether the inset rings fold, for `key`.
    pub fn fold_known(&self, key: u64) -> Option<bool> {
        if self.fold_key.get() == key && self.fold.get() >= 0 { Some(self.fold.get() != 0) } else { None }
    }
    pub fn set_fold(&self, key: u64, folded: bool) {
        self.fold_key.set(key);
        self.fold.set(folded as i8);
    }

    fn start_if_needed(&mut self) {
        if self.starts.is_empty() {
            self.move_to(Vec2::new(0.0, 0.0));
        }
    }

    pub fn move_to(&mut self, p: Vec2) {
        if !is_point(p) {
            return;
        }
        // a move straight after a move replaces it
        if let (Some(&s), Some(&c), Some(&d)) = (self.starts.last(), self.closed.last(), self.dot.last())
            && self.pts.len() as i32 - s == 1
            && c == 0
            && d == 0
        {
            *self.pts.last_mut().expect("a point") = p;
            return;
        }
        self.starts.push(self.pts.len() as i32);
        self.closed.push(0);
        self.dot.push(0);
        self.pts.push(p);
    }

    pub fn line_to(&mut self, p: Vec2) {
        if !is_point(p) {
            return;
        }
        self.start_if_needed();
        let last = *self.pts.last().expect("a point");
        if (p.x - last.x).abs() < SAME_POINT && (p.y - last.y).abs() < SAME_POINT {
            // a line of no length from where a contour starts is a dot
            if self.pts.len() as i32 - self.starts.last().expect("a contour") == 1 {
                *self.dot.last_mut().expect("a contour") = 1;
            }
            return;
        }
        self.pts.push(p);
    }

    pub fn close(&mut self) {
        if let Some(c) = self.closed.last_mut() {
            *c = 1;
        }
    }

    /// The curve from t0 to t1 as one segment, or as its halves while it turns more than
    /// SMOOTH_TURN.
    fn flatten_span(&mut self, t0: f32, t1: f32, at: &dyn Fn(f32) -> Vec2, dir: &dyn Fn(f32) -> Vec2, depth: i32) {
        if depth < 10 {
            let (d0, d1) = (dir(t0), dir(t1));
            let turn = (d0.x * d1.y - d0.y * d1.x).atan2(d0.x * d1.x + d0.y * d1.y).abs();
            let (a, b) = (at(t0), at(t1));
            if turn > SMOOTH_TURN * 0.7 && len(d0) > 1.0e-4 && len(d1) > 1.0e-4 && len(Vec2::new(b.x - a.x, b.y - a.y)) > 0.002 {
                let mid = (t0 + t1) * 0.5;
                self.flatten_span(t0, mid, at, dir, depth + 1);
                self.flatten_span(mid, t1, at, dir, depth + 1);
                return;
            }
        }
        self.line_to(at(t1));
    }

    pub fn quad_to(&mut self, c: Vec2, p: Vec2) {
        if !is_point(c) || !is_point(p) {
            return;
        }
        self.start_if_needed();
        let a = *self.pts.last().expect("a point");
        let mid = Vec2::new((a.x + p.x) * 0.5, (a.y + p.y) * 0.5);
        let dev = len(Vec2::new(c.x - mid.x, c.y - mid.y)) * 0.5;
        let n = curve_steps(dev, self.tol);
        let at = move |t: f32| {
            let u = 1.0 - t;
            Vec2::new(u * u * a.x + 2.0 * u * t * c.x + t * t * p.x, u * u * a.y + 2.0 * u * t * c.y + t * t * p.y)
        };
        let dir = move |t: f32| {
            let u = 1.0 - t;
            Vec2::new(u * (c.x - a.x) + t * (p.x - c.x), u * (c.y - a.y) + t * (p.y - c.y))
        };
        for i in 1..=n {
            self.flatten_span((i - 1) as f32 / n as f32, i as f32 / n as f32, &at, &dir, 0);
        }
    }

    pub fn cubic_to(&mut self, c0: Vec2, c1: Vec2, p: Vec2) {
        if !is_point(c0) || !is_point(c1) || !is_point(p) {
            return;
        }
        self.start_if_needed();
        let a = *self.pts.last().expect("a point");
        // how sharply it bends, from the control polygon's second differences
        let l0 = len(Vec2::new(a.x - 2.0 * c0.x + c1.x, a.y - 2.0 * c0.y + c1.y));
        let l1 = len(Vec2::new(c0.x - 2.0 * c1.x + p.x, c0.y - 2.0 * c1.y + p.y));
        let dev = (if l0 > l1 { l0 } else { l1 }) * 0.75;
        let n = curve_steps(dev, self.tol);
        let at = move |t: f32| {
            let u = 1.0 - t;
            let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            Vec2::new(b0 * a.x + b1 * c0.x + b2 * c1.x + b3 * p.x, b0 * a.y + b1 * c0.y + b2 * c1.y + b3 * p.y)
        };
        let dir = move |t: f32| {
            let u = 1.0 - t;
            let (b0, b1, b2) = (u * u, 2.0 * u * t, t * t);
            Vec2::new(b0 * (c0.x - a.x) + b1 * (c1.x - c0.x) + b2 * (p.x - c1.x), b0 * (c0.y - a.y) + b1 * (c1.y - c0.y) + b2 * (p.y - c1.y))
        };
        for i in 1..=n {
            self.flatten_span((i - 1) as f32 / n as f32, i as f32 / n as f32, &at, &dir, 0);
        }
    }

    /// The step an arc of radius `r` is cut at, from the tolerance.
    fn arc_step(&self, r: f32) -> f32 {
        let mut step = if r > self.tol { 2.0 * (1.0 - self.tol / r).acos() } else { PI };
        if !(step > 0.0001) {
            step = 0.0001;
        }
        if step > SMOOTH_TURN { SMOOTH_TURN } else { step }
    }

    /// A circular arc about a centre.
    pub fn arc_centre(&mut self, centre: Vec2, radius: f32, from_deg: f32, to_deg: f32) {
        if !is_point(centre) || !is_number(radius) || !is_number(from_deg) || !is_number(to_deg) {
            return;
        }
        let a0 = from_deg * PI / 180.0;
        let a1 = to_deg * PI / 180.0;
        let sweep = (a1 - a0).abs();
        let step = self.arc_step(radius);
        let n = f2i((sweep / step).ceil()).clamp(1, 512);
        for i in 0..=n {
            let t = a0 + (a1 - a0) * (i as f32 / n as f32);
            let q = Vec2::new(centre.x + t.cos() * radius, centre.y + t.sin() * radius);
            if i == 0 && self.starts.is_empty() {
                self.move_to(q);
            } else {
                self.line_to(q);
            }
        }
    }

    /// An elliptical arc as SVG writes one (F.6.5's endpoint-to-centre conversion).
    pub fn arc_to(&mut self, to: Vec2, mut rx: f32, mut ry: f32, x_rotation_deg: f32, large_arc: bool, sweep: bool) {
        if !is_point(to) || !is_number(rx) || !is_number(ry) || !is_number(x_rotation_deg) {
            return;
        }
        self.start_if_needed();
        let from = *self.pts.last().expect("a point");
        if (to.x - from.x).abs() < SAME_POINT && (to.y - from.y).abs() < SAME_POINT {
            return; // an arc that ends where it starts is omitted (F.6.2)
        }
        rx = rx.abs();
        ry = ry.abs();
        if rx < 1e-6 || ry < 1e-6 {
            self.line_to(to);
            return;
        }
        let phi = x_rotation_deg * PI / 180.0;
        let (cp, sp) = (phi.cos(), phi.sin());
        let (dx2, dy2) = ((from.x - to.x) * 0.5, (from.y - to.y) * 0.5);
        let x1 = cp * dx2 + sp * dy2;
        let y1 = -sp * dx2 + cp * dy2;
        // radii too small to reach are scaled up until they just do
        let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lam > 1.0 {
            let s = lam.sqrt();
            rx *= s;
            ry *= s;
        }
        let (rxs, rys) = (rx * rx, ry * ry);
        let mut num = rxs * rys - rxs * y1 * y1 - rys * x1 * x1;
        let den = rxs * y1 * y1 + rys * x1 * x1;
        if num < 0.0 {
            num = 0.0;
        }
        let mut co = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
        if large_arc == sweep {
            co = -co;
        }
        let cx1 = co * rx * y1 / ry;
        let cy1 = -co * ry * x1 / rx;
        let c = Vec2::new(cp * cx1 - sp * cy1 + (from.x + to.x) * 0.5, sp * cx1 + cp * cy1 + (from.y + to.y) * 0.5);
        let (ux, uy) = ((x1 - cx1) / rx, (y1 - cy1) / ry);
        let (vx, vy) = ((-x1 - cx1) / rx, (-y1 - cy1) / ry);
        let a0 = uy.atan2(ux);
        let mut da = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if !sweep && da > 0.0 {
            da -= 2.0 * PI;
        } else if sweep && da < 0.0 {
            da += 2.0 * PI;
        }
        let r = if rx > ry { rx } else { ry };
        let step = self.arc_step(r);
        let n = f2i((da.abs() / step).ceil()).clamp(1, 512);
        for i in 1..=n {
            let t = a0 + da * (i as f32 / n as f32);
            let (ex, ey) = (rx * t.cos(), ry * t.sin());
            self.line_to(Vec2::new(c.x + cp * ex - sp * ey, c.y + sp * ex + cp * ey));
        }
        // the arc ends where it was told to
        *self.pts.last_mut().expect("a point") = to;
    }
}
