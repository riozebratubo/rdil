//! The tessellator (dil_path.cpp 926..3079): rings classified into outlines and holes, holes
//! bridged in, ear clipping (a reflex-vertex grid for many), a fan where every edge is seen
//! from the middle, and a scan fill of y bands where rings cross or the clipping stalls.

use super::*;
use crate::draw::{DrawIdx, DrawList, draw_shared};

/// A contour ready to be cut up.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ring {
    pub pts: Vec<Vec2>,
    pub area: f32,
    pub lo: Vec2,
    pub hi: Vec2,
    pub hole: bool,
    /// filled on both sides: no edge at all
    pub skip: bool,
    /// the ring this one is a hole in
    pub into: i32,
}

pub(crate) fn inside(poly: &[Vec2], q: Vec2) -> bool {
    let mut is_in = false;
    let n = poly.len();
    if n == 0 {
        return false;
    }
    let mut i = n - 1;
    for j in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (b.y > q.y) != (a.y > q.y) {
            let t = (q.y - b.y) / (a.y - b.y);
            if q.x < b.x + t * (a.x - b.x) {
                is_in = !is_in;
            }
        }
        i = j;
    }
    is_in
}

pub(crate) fn same_point(a: Vec2, b: Vec2) -> bool {
    (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4
}

pub(crate) fn tri_area2(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)
}

fn point_in_tri(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let (d0, d1, d2) = (tri_area2(a, b, p), tri_area2(b, c, p), tri_area2(c, a, p));
    let neg = d0 < 0.0 || d1 < 0.0 || d2 < 0.0;
    let pos = d0 > 0.0 || d1 > 0.0 || d2 > 0.0;
    !(neg && pos)
}

/// Ear clipping of a ring wound the way area2 reports positive. False when it went round
/// the whole ring without an ear (crossing, or degenerate): `tris` is then not to be drawn.
pub(crate) fn ear_clip(poly: &[Vec2], tris: &mut Vec<i32>) -> bool {
    let n = poly.len() as i32;
    if n < 3 {
        return true;
    }
    let nu = n as usize;
    let mut prev: Vec<i32> = (0..n).map(|i| if i == 0 { n - 1 } else { i - 1 }).collect();
    let mut next: Vec<i32> = (0..n).map(|i| if i + 1 == n { 0 } else { i + 1 }).collect();
    let mut remaining = n;
    let mut reflex = vec![0u8; nu];
    let mut reflex_ids: Vec<i32> = Vec::new();
    let classify = |id: i32, reflex: &mut Vec<u8>, reflex_ids: &mut Vec<i32>, prev: &[i32], next: &[i32]| {
        let was = reflex[id as usize] != 0;
        let now = tri_area2(poly[prev[id as usize] as usize], poly[id as usize], poly[next[id as usize] as usize]) <= 0.0;
        reflex[id as usize] = now as u8;
        if now && !was {
            reflex_ids.push(id);
        }
    };
    for i in 0..n {
        classify(i, &mut reflex, &mut reflex_ids, &prev, &next);
    }
    // with many reflex vertices, a grid over them
    let gridded = reflex_ids.len();
    let mut gw: i32 = 0;
    let (mut gx0, mut gy0, mut gsx, mut gsy) = (0f32, 0f32, 0f32, 0f32);
    let mut cell_start: Vec<i32> = Vec::new();
    let mut cell_items: Vec<i32> = Vec::new();
    if gridded > 64 {
        let (mut lo, mut hi) = (poly[0], poly[0]);
        for q in poly {
            lo.x = if q.x < lo.x { q.x } else { lo.x };
            lo.y = if q.y < lo.y { q.y } else { lo.y };
            hi.x = if q.x > hi.x { q.x } else { hi.x };
            hi.y = if q.y > hi.y { q.y } else { hi.y };
        }
        gw = f2i((gridded as f32).sqrt());
        gw = gw.clamp(1, 256);
        gx0 = lo.x;
        gy0 = lo.y;
        gsx = if hi.x > lo.x { gw as f32 / (hi.x - lo.x) } else { 0.0 };
        gsy = if hi.y > lo.y { gw as f32 / (hi.y - lo.y) } else { 0.0 };
        cell_start = vec![0; (gw * gw) as usize + 1];
        cell_items = vec![0; gridded];
        let cell_of = |q: Vec2| {
            let cx = f2i((q.x - gx0) * gsx).clamp(0, gw - 1);
            let cy = f2i((q.y - gy0) * gsy).clamp(0, gw - 1);
            cy * gw + cx
        };
        for &id in &reflex_ids[..gridded] {
            cell_start[cell_of(poly[id as usize]) as usize + 1] += 1;
        }
        for k in 1..cell_start.len() {
            cell_start[k] += cell_start[k - 1];
        }
        let mut fill: Vec<i32> = cell_start[..cell_start.len() - 1].to_vec();
        for &id in &reflex_ids[..gridded] {
            let c = cell_of(poly[id as usize]) as usize;
            cell_items[fill[c] as usize] = id;
            fill[c] += 1;
        }
    }
    // a polygon that cannot be cut must still stop
    let mut guard: i64 = n as i64 * n as i64 + 16;
    let mut ib: i32 = 0;
    let mut missed: i32 = 0;
    let mut dropped: usize = 0;
    loop {
        if !(remaining > 3) {
            break;
        }
        let g = guard;
        guard -= 1;
        if !(g > 0) {
            break;
        }
        if missed >= remaining {
            return false; // round the whole ring without a cut
        }
        let ia = prev[ib as usize];
        let ic = next[ib as usize];
        let (a, b, c) = (poly[ia as usize], poly[ib as usize], poly[ic as usize]);
        let blocks = |ik: i32, reflex: &[u8]| {
            if reflex[ik as usize] == 0 || ik == ia || ik == ib || ik == ic {
                return false;
            }
            let q = poly[ik as usize];
            if same_point(q, a) || same_point(q, b) || same_point(q, c) {
                return false;
            }
            point_in_tri(q, a, b, c)
        };
        // a flat vertex between its neighbours holds no area: it goes, with nothing drawn
        if reflex[ib as usize] != 0 && tri_area2(a, b, c) == 0.0 && (a.x - b.x) * (c.x - b.x) + (a.y - b.y) * (c.y - b.y) < 0.0 {
            next[ia as usize] = ic;
            prev[ic as usize] = ia;
            reflex[ib as usize] = 0;
            dropped += 1;
            remaining -= 1;
            let (ra, rc) = (reflex[ia as usize] != 0, reflex[ic as usize] != 0);
            classify(ia, &mut reflex, &mut reflex_ids, &prev, &next);
            classify(ic, &mut reflex, &mut reflex_ids, &prev, &next);
            dropped += (ra && reflex[ia as usize] == 0) as usize + (rc && reflex[ic as usize] == 0) as usize;
            ib = ic;
            missed = 0;
            continue;
        }
        let mut clear = reflex[ib as usize] == 0;
        if clear && gw > 0 {
            let x0 = a.x.min(b.x.min(c.x));
            let x1 = a.x.max(b.x.max(c.x));
            let y0 = a.y.min(b.y.min(c.y));
            let y1 = a.y.max(b.y.max(c.y));
            let span = |v: f32| f2i(v).clamp(0, gw - 1);
            let (cx0, cx1) = (span((x0 - gx0) * gsx), span((x1 - gx0) * gsx));
            let (cy0, cy1) = (span((y0 - gy0) * gsy), span((y1 - gy0) * gsy));
            let mut cy = cy0;
            while clear && cy <= cy1 {
                let mut cx = cx0;
                while clear && cx <= cx1 {
                    let cell = (cy * gw + cx) as usize;
                    let mut k = cell_start[cell];
                    while clear && k < cell_start[cell + 1] {
                        if blocks(cell_items[k as usize], &reflex) {
                            clear = false;
                        }
                        k += 1;
                    }
                    cx += 1;
                }
                cy += 1;
            }
            let mut k = gridded;
            while clear && k < reflex_ids.len() {
                if blocks(reflex_ids[k], &reflex) {
                    clear = false;
                }
                k += 1;
            }
        } else {
            let mut k = 0;
            while clear && k < reflex_ids.len() {
                if blocks(reflex_ids[k], &reflex) {
                    clear = false;
                }
                k += 1;
            }
        }
        if !clear {
            ib = ic;
            missed += 1;
            continue;
        }
        tris.extend_from_slice(&[ia, ib, ic]);
        next[ia as usize] = ic;
        prev[ic as usize] = ia;
        reflex[ib as usize] = 0;
        remaining -= 1;
        let (ra, rc) = (reflex[ia as usize] != 0, reflex[ic as usize] != 0);
        classify(ia, &mut reflex, &mut reflex_ids, &prev, &next);
        classify(ic, &mut reflex, &mut reflex_ids, &prev, &next);
        dropped += (ra && reflex[ia as usize] == 0) as usize + (rc && reflex[ic as usize] == 0) as usize;
        if gw == 0 && dropped > 64 && dropped * 2 > reflex_ids.len() {
            reflex_ids.retain(|&id| reflex[id as usize] != 0);
            dropped = 0;
        }
        ib = ic;
        missed = 0;
    }
    let mut k = 1;
    let mut at = next[ib as usize];
    while k + 1 < remaining {
        tris.extend_from_slice(&[ib, at, next[at as usize]]);
        k += 1;
        at = next[at as usize];
    }
    guard >= 0
}

/// Whether every edge of a ring is seen from the mean of its points, going round once:
/// then a fan from there is the ring exactly. The mean, in f64 as DIL sums it.
pub(crate) fn seen_from_middle(poly: &[Vec2]) -> Option<Vec2> {
    let n = poly.len();
    if n < 3 {
        return None;
    }
    let (mut sx, mut sy) = (0f64, 0f64);
    for q in poly {
        sx += q.x as f64;
        sy += q.y as f64;
    }
    let (cx, cy) = (sx / n as f64, sy / n as f64);
    let mut turns = 0;
    let mut i = n - 1;
    for j in 0..n {
        let (ax, ay) = (poly[i].x as f64 - cx, poly[i].y as f64 - cy);
        let (bx, by) = (poly[j].x as f64 - cx, poly[j].y as f64 - cy);
        if !(ax * by - ay * bx > 0.0) {
            return None;
        }
        if ay < 0.0 && by >= 0.0 {
            turns += 1;
        }
        i = j;
    }
    if turns == 1 { Some(Vec2::new(cx as f32, cy as f32)) } else { None }
}

/// The two offset copies of one contour: `inn` half a pixel towards the filled side, `out`
/// half a pixel away; `from` the contour point each pair stands at; `core` is `inn` with
/// no point said twice.
#[derive(Clone, Debug, Default)]
struct Offset {
    inn: Vec<Vec2>,
    out: Vec<Vec2>,
    core: Vec<Vec2>,
    from: Vec<i32>,
}

impl Offset {
    fn pair(&mut self, i: Vec2, o: Vec2, at: i32) {
        self.inn.push(i);
        self.out.push(o);
        self.from.push(at);
    }
    fn set_core(&mut self) {
        self.core.clear();
        for &v in &self.inn {
            if self.core.last().is_none_or(|b| b.x != v.x || b.y != v.y) {
                self.core.push(v);
            }
        }
        while self.core.len() > 1 && self.core[0].x == self.core[self.core.len() - 1].x && self.core[0].y == self.core[self.core.len() - 1].y {
            self.core.pop();
        }
    }
}

/// A corner counts as sharp when its miter would stand more than twice the fringe off.
const SHARP_CORNER: f32 = 0.25;

/// The offset rings of every contour; `sharp`: the sharp corners cut square.
fn offset_rings(rings: &[Ring], offs: &mut [Offset], aa: f32, sharp: bool) {
    for (i, r) in rings.iter().enumerate() {
        let q = &r.pts;
        let n = q.len();
        let mut edges = vec![Vec2::default(); n];
        let mut a0 = n - 1;
        for b in 0..n {
            edges[a0] = unit(left_of(Vec2::new(q[b].x - q[a0].x, q[b].y - q[a0].y)));
            a0 = b;
        }
        let o = &mut offs[i];
        o.inn.clear();
        o.out.clear();
        o.from.clear();
        let mut a0 = n - 1;
        for b in 0..n {
            let (n0, n1, at) = (edges[a0], edges[b], q[b]);
            let avg = Vec2::new((n0.x + n1.x) * 0.5, (n0.y + n1.y) * 0.5);
            let d2 = avg.x * avg.x + avg.y * avg.y;
            let (prev, next) = (q[a0], q[(b + 1) % n]);
            let len0 = len(Vec2::new(at.x - prev.x, at.y - prev.y));
            let len1 = len(Vec2::new(next.x - at.x, next.y - at.y));
            let room = if len0 < len1 { len0 } else { len1 };
            let along = if d2 > 1.0e-7 { aa * ((1.0 - d2) / d2).sqrt() } else { 1.0e30 };
            if sharp && d2 < SHARP_CORNER && along <= room {
                // the outer side cut square, the inner standing where the offsets meet
                let inv = 1.0 / d2;
                let far = Vec2::new(avg.x * inv * aa, avg.y * inv * aa);
                let convex = (next.x - at.x) * n0.x + (next.y - at.y) * n0.y < 0.0;
                if convex {
                    let tip = Vec2::new(at.x - far.x, at.y - far.y);
                    o.pair(tip, Vec2::new(at.x + n0.x * aa, at.y + n0.y * aa), b as i32);
                    o.pair(tip, Vec2::new(at.x + n1.x * aa, at.y + n1.y * aa), b as i32);
                } else {
                    let tip = Vec2::new(at.x + far.x, at.y + far.y);
                    o.pair(Vec2::new(at.x - n0.x * aa, at.y - n0.y * aa), tip, b as i32);
                    o.pair(Vec2::new(at.x - n1.x * aa, at.y - n1.y * aa), tip, b as i32);
                }
                a0 = b;
                continue;
            }
            let m = super::stroke::corner_normal(n0, n1);
            // the tip of a notch thin all the way: the opaque ring cut square
            if sharp && d2 < SHARP_CORNER && (next.x - at.x) * n0.x + (next.y - at.y) * n0.y > 0.0 {
                let out = Vec2::new(at.x + m.x * aa, at.y + m.y * aa);
                o.pair(Vec2::new(at.x - n0.x * aa, at.y - n0.y * aa), out, b as i32);
                o.pair(Vec2::new(at.x - n1.x * aa, at.y - n1.y * aa), out, b as i32);
                a0 = b;
                continue;
            }
            o.pair(Vec2::new(at.x - m.x * aa, at.y - m.y * aa), Vec2::new(at.x + m.x * aa, at.y + m.y * aa), b as i32);
            a0 = b;
        }
        o.set_core();
    }
}

/// Fills every contour of `p` as one shape, closing any open ones, `rule` where they
/// overlap: holes bridged in, ear clipping or a fan, bands where rings touch or fold, and
/// a fringe strip round every ring.
#[cfg_attr(feature = "soft", allow(unreachable_code))]
pub fn fill_path(dl: &mut DrawList, p: &Path, col: u32, rule: FillRule) {
    if invisible(col) || p.empty() {
        return;
    }
    // The software renderer fills an outline as it is, by its fill rule
    // (DrawList::add_path_fill()): nothing below, which cuts it into the triangles a GPU
    // wants, is reached in such a build.
    #[cfg(feature = "soft")]
    {
        let (mut pts, mut sizes): (Vec<Vec2>, Vec<usize>) = (Vec::new(), Vec::new());
        for ci in 0..p.contour_count() {
            let src = p.contour(ci);
            if src.len() >= 3 {
                pts.extend_from_slice(src);
                sizes.push(src.len());
            }
        }
        dl.add_path_fill(&pts, &sizes, col, rule == FillRule::OddEven);
        return;
    }
    // ---- the contours ----
    let mut rings: Vec<Ring> = Vec::new();
    for ci in 0..p.contour_count() {
        let src = p.contour(ci);
        if src.len() < 3 {
            continue;
        }
        let mut r = Ring { pts: src.to_vec(), into: -1, ..Ring::default() };
        let (f, l) = (r.pts[0], r.pts[r.pts.len() - 1]);
        if r.pts.len() > 3 && (f.x - l.x).abs() < SAME_POINT && (f.y - l.y).abs() < SAME_POINT {
            r.pts.pop();
        }
        // out and back along one line encloses nothing
        let mut k = 0usize;
        while r.pts.len() > 3 && k < r.pts.len() {
            let m = r.pts.len();
            let (prev, next) = (r.pts[(k + m - 1) % m], r.pts[(k + 1) % m]);
            if (prev.x - next.x).abs() < SAME_POINT && (prev.y - next.y).abs() < SAME_POINT {
                let first = if k + 1 < m { k } else { 0 };
                r.pts.remove(if k + 1 < m { k + 1 } else { k });
                r.pts.remove(first);
                k = if k > 1 { k - 2 } else { 0 };
                continue;
            }
            k += 1;
        }
        if r.pts.len() < 3 {
            continue;
        }
        r.area = area2(&r.pts);
        if r.area.abs() < 1e-6 {
            continue;
        }
        r.lo = r.pts[0];
        r.hi = r.pts[0];
        for q in &r.pts {
            r.lo.x = if q.x < r.lo.x { q.x } else { r.lo.x };
            r.lo.y = if q.y < r.lo.y { q.y } else { r.lo.y };
            r.hi.x = if q.x > r.hi.x { q.x } else { r.hi.x };
            r.hi.y = if q.y > r.hi.y { q.y } else { r.hi.y };
        }
        rings.push(r);
    }
    if rings.is_empty() {
        return;
    }
    // ---- which of them are holes: rings filed in bands along the longer side ----
    let ring_count = rings.len() as i32;
    let banded = ring_count > 48;
    let mut band_on_y = false;
    let (mut band_lo, mut band_step) = (0f32, 1f32);
    let mut band_count = 1i32;
    let mut band_start: Vec<i32> = Vec::new();
    let mut band_rings: Vec<i32> = Vec::new();
    let band_of = |at: f32, band_lo: f32, band_step: f32, band_count: i32| {
        let f = (at - band_lo) / band_step;
        if !(f > 0.0) {
            0
        } else if f >= band_count as f32 {
            band_count - 1
        } else {
            f2i(f)
        }
    };
    if banded {
        let (mut lo, mut hi) = (rings[0].lo, rings[0].hi);
        for r in &rings {
            lo.x = if r.lo.x < lo.x { r.lo.x } else { lo.x };
            lo.y = if r.lo.y < lo.y { r.lo.y } else { lo.y };
            hi.x = if r.hi.x > hi.x { r.hi.x } else { hi.x };
            hi.y = if r.hi.y > hi.y { r.hi.y } else { hi.y };
        }
        band_on_y = hi.y - lo.y > hi.x - lo.x;
        band_lo = if band_on_y { lo.y } else { lo.x };
        band_count = f2i((ring_count as f32).sqrt()).wrapping_mul(2);
        band_count = if band_count > 2048 { 2048 } else { band_count };
        band_step = ((if band_on_y { hi.y } else { hi.x }) - band_lo) / band_count as f32;
        if !(band_step > 0.0) {
            band_step = 1.0;
            band_count = 1;
        }
        band_start = vec![0; band_count as usize + 1];
        let span = |r: &Ring| {
            let (a, b) = if band_on_y { (r.lo.y, r.hi.y) } else { (r.lo.x, r.hi.x) };
            (band_of(a, band_lo, band_step, band_count), band_of(b, band_lo, band_step, band_count))
        };
        for r in &rings {
            let (k0, k1) = span(r);
            for k in k0..=k1 {
                band_start[k as usize + 1] += 1;
            }
        }
        for k in 0..band_count as usize {
            band_start[k + 1] += band_start[k];
        }
        band_rings = vec![0; band_start[band_count as usize] as usize];
        let mut band_fill: Vec<i32> = band_start[..band_count as usize].to_vec();
        for (i, r) in rings.iter().enumerate() {
            let (k0, k1) = span(r);
            for k in k0..=k1 {
                band_rings[band_fill[k as usize] as usize] = i as i32;
                band_fill[k as usize] += 1;
            }
        }
    }
    // the rings whose box holds `q`, in the order they were written
    let holding = |rings: &[Ring], q: Vec2| -> Vec<i32> {
        let holds = |j: i32| {
            let r = &rings[j as usize];
            q.x >= r.lo.x && q.x <= r.hi.x && q.y >= r.lo.y && q.y <= r.hi.y
        };
        if !banded {
            return (0..ring_count).filter(|&j| holds(j)).collect();
        }
        let k = band_of(if band_on_y { q.y } else { q.x }, band_lo, band_step, band_count) as usize;
        band_rings[band_start[k] as usize..band_start[k + 1] as usize].iter().copied().filter(|&j| holds(j)).collect()
    };
    for i in 0..rings.len() {
        let (a, b) = (rings[i].pts[0], rings[i].pts[1]);
        let q = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let (mut count, mut winding) = (0i32, 0i32);
        for j in holding(&rings, q) {
            if j as usize == i || !inside(&rings[j as usize].pts, q) {
                continue;
            }
            count += 1;
            winding += if rings[j as usize].area > 0.0 { 1 } else { -1 };
        }
        let (filled_out, filled_in) = if rule == FillRule::OddEven {
            let o = (count % 2) != 0;
            (o, !o)
        } else {
            (winding != 0, winding + if rings[i].area > 0.0 { 1 } else { -1 } != 0)
        };
        rings[i].skip = filled_out == filled_in;
        rings[i].hole = filled_out && !filled_in;
    }
    for i in 0..rings.len() {
        if !rings[i].hole {
            continue;
        }
        let (a, b) = (rings[i].pts[0], rings[i].pts[1]);
        let q = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        // the smallest outline containing it (of two as small, the one written first)
        let mut best = 0f32;
        for j in holding(&rings, q) {
            let ju = j as usize;
            if ju == i || rings[ju].hole || rings[ju].skip {
                continue;
            }
            let a2 = rings[ju].area.abs();
            let into = rings[i].into;
            if into >= 0 && (a2 > best || (a2 == best && j > into)) {
                continue;
            }
            if !inside(&rings[ju].pts, q) {
                continue;
            }
            rings[i].into = j;
            best = a2;
        }
    }
    for r in rings.iter_mut() {
        if r.hole && r.into < 0 {
            r.hole = false; // a hole with nothing around it is a shape
        }
    }
    let uv = draw_shared().white_uv;
    let colt = col_clear(col);
    let aa = dl.fringe_px() * 0.5;
    // wound so left_of points away from the filled region
    for r in rings.iter_mut() {
        let a = area2(&r.pts);
        if (a < 0.0) != r.hole {
            r.pts.reverse();
        }
    }
    let mut offs = vec![Offset::default(); rings.len()];
    offset_rings(&rings, &mut offs, aa, true);

    let draw_scanned = |dl: &mut DrawList, scanned: &[Vec2]| {
        if scanned.is_empty() {
            return;
        }
        let base = dl.vtx_index();
        for (k, &v) in scanned.iter().enumerate() {
            dl.prim_vtx(v, uv, col);
            dl.prim_idx(base + k as DrawIdx);
        }
    };
    dl.prim_begin();
    // the fold, found once for a path that stays as it is
    let mut key: u64 = 0x9E37_79B9_7F4A_7C15 ^ if rule == FillRule::OddEven { 1 } else { 2 };
    {
        let mut mix = |v: u32| {
            key = (key ^ v as u64).wrapping_mul(0x0100_0000_01B3);
            key ^= key >> 29;
        };
        mix(aa.to_bits());
        for ci in 0..p.contour_count() {
            let pts = p.contour(ci);
            mix(pts.len() as u32);
            for q in pts {
                mix(q.x.to_bits());
                mix(q.y.to_bits());
            }
        }
    }
    let middle = if rings.len() == 1 && !rings[0].skip && !p.touching() { seen_from_middle(&offs[0].core) } else { None };
    let fanned = middle.is_some();
    let mut folded = false;
    if !fanned {
        match p.fold_known(key) {
            Some(f) => folded = f,
            None => {
                let scan_rings: Vec<&[Vec2]> = rings.iter().zip(&offs).filter(|(r, _)| !r.skip).map(|(_, o)| o.core.as_slice()).collect();
                folded = super::fill_scan::rings_cross(&scan_rings);
                // ...or a ring turned inside out without crossing anything
                for (r, o) in rings.iter().zip(&offs) {
                    if folded {
                        break;
                    }
                    if !r.skip {
                        folded = o.core.len() < 3 || (area2(&r.pts) > 0.0) != (area2(&o.core) > 0.0);
                    }
                }
                p.set_fold(key, folded);
            }
        }
    }
    if folded {
        // the sharp corners mitered like the rest, the opaque ring no more than half a
        // fringe in
        offset_rings(&rings, &mut offs, aa, false);
        for (r, o) in rings.iter().zip(offs.iter_mut()) {
            for k in 0..o.inn.len() {
                let at = r.pts[o.from[k] as usize];
                let d = Vec2::new(at.x - o.inn[k].x, at.y - o.inn[k].y);
                let l = len(d);
                if l > aa {
                    o.inn[k] = Vec2::new(at.x - d.x * (aa / l), at.y - d.y * (aa / l));
                }
            }
            o.set_core();
        }
    }
    // contours that touch (split_crossings): all of them at once, by bands
    let by_bands = p.touching() || folded;
    let mut scanned: Vec<Vec2> = Vec::new();
    if by_bands {
        let scan_rings: Vec<&[Vec2]> = rings.iter().zip(&offs).filter(|(r, _)| !r.skip).map(|(_, o)| o.core.as_slice()).collect();
        super::fill_scan::scan_fill(&scan_rings, &mut scanned);
        draw_scanned(dl, &scanned);
    }
    // ---- the interiors ----
    let mut first_hole = vec![-1i32; rings.len()];
    let mut next_hole = vec![-1i32; rings.len()];
    if !by_bands {
        for j in (0..rings.len()).rev() {
            if rings[j].hole && rings[j].into >= 0 {
                next_hole[j] = first_hole[rings[j].into as usize];
                first_hole[rings[j].into as usize] = j as i32;
            }
        }
    }
    let mut tris: Vec<i32> = Vec::new();
    for i in 0..rings.len() {
        if by_bands {
            break;
        }
        if rings[i].hole || rings[i].skip {
            continue;
        }
        let mut poly = offs[i].core.clone();
        // its holes, each bridged clear of the ones still to come
        let mut pending: Vec<&[Vec2]> = Vec::new();
        let mut j = first_hole[i];
        while j >= 0 {
            pending.push(&offs[j as usize].core);
            j = next_hole[j as usize];
        }
        while !pending.is_empty() {
            let hole = pending.remove(0);
            super::fill_scan::bridge_hole(&mut poly, hole, &pending);
        }
        let np = poly.len();
        if np < 3 {
            continue;
        }
        // a ring with no hole that is seen from its middle: a fan
        let fan_at = if fanned {
            middle
        } else if first_hole[i] < 0 && np > 4 {
            seen_from_middle(&poly)
        } else {
            None
        };
        if let Some(c) = fan_at {
            let base = dl.vtx_index();
            for &v in &poly {
                dl.prim_vtx(v, uv, col);
            }
            dl.prim_vtx(c, uv, col);
            let mut a0 = np - 1;
            for b in 0..np {
                dl.prim_idx(base + np as DrawIdx);
                dl.prim_idx(base + a0 as DrawIdx);
                dl.prim_idx(base + b as DrawIdx);
                a0 = b;
            }
            continue;
        }
        tris.clear();
        if !ear_clip(&poly, &mut tris) {
            // no ear: by bands, the bridges and all
            scanned.clear();
            super::fill_scan::scan_fill(&[poly.as_slice()], &mut scanned);
            draw_scanned(dl, &scanned);
            continue;
        }
        let base = dl.vtx_index();
        for &v in &poly {
            dl.prim_vtx(v, uv, col);
        }
        for t in tris.as_chunks::<3>().0 {
            for &k in t {
                dl.prim_idx(base + k as DrawIdx);
            }
        }
    }
    // ---- the fringes: one strip per contour, holes included ----
    for (r, o) in rings.iter().zip(&offs) {
        let n = o.inn.len();
        if n < 3 || r.skip {
            continue;
        }
        let base = dl.vtx_index();
        for k in 0..n {
            dl.prim_vtx(o.inn[k], uv, col);
            dl.prim_vtx(o.out[k], uv, colt);
        }
        let mut a0 = n - 1;
        for b in 0..n {
            let (ia, ib) = (base + (a0 * 2) as DrawIdx, base + (b * 2) as DrawIdx);
            let (oa, ob) = (ia + 1, ib + 1);
            for x in [ib, ia, oa, oa, ob, ib] {
                dl.prim_idx(x);
            }
            a0 = b;
        }
    }
    dl.prim_end();
}

/// Whether a stroke of `p`, `width` wide, may cover a pixel more than once: each contour's
/// sides stood half a width off the line, mitered and squared off, asked whether any two
/// edges cross; then whether one contour's line lies inside another's.
pub fn stroke_overlaps(p: &Path, width: f32) -> bool {
    let hw = width * 0.5;
    if !(hw > 0.0) || p.empty() {
        return false;
    }
    #[derive(Default)]
    struct Sides {
        a: Vec<Vec2>,
        b: Vec<Vec2>,
        closed: bool,
        on: Vec2,
        lo: Vec2,
        hi: Vec2,
    }
    let mut all: Vec<Sides> = Vec::new();
    let mut line: Vec<Vec2> = Vec::new();
    for ci in 0..p.contour_count() {
        let src = p.contour(ci);
        let mut closed = p.contour_closed(ci);
        line.clear();
        for &q in src {
            if line.last().is_none_or(|l| (q.x - l.x).abs() > SAME_POINT || (q.y - l.y).abs() > SAME_POINT) {
                line.push(q);
            }
        }
        if closed && line.len() > 2 {
            let (f, l) = (line[0], line[line.len() - 1]);
            if (f.x - l.x).abs() <= SAME_POINT && (f.y - l.y).abs() <= SAME_POINT {
                line.pop();
            }
        }
        let n = line.len();
        if n == 0 {
            continue;
        }
        let mut s = Sides { on: line[0], ..Sides::default() };
        if n == 1 {
            // a dot: the square its cap fits in
            let c = line[0];
            s.a = vec![Vec2::new(c.x - hw, c.y - hw), Vec2::new(c.x + hw, c.y - hw), Vec2::new(c.x + hw, c.y + hw), Vec2::new(c.x - hw, c.y + hw)];
            all.push(s);
            continue;
        }
        if n == 2 {
            closed = false;
        }
        let mut lft = Vec::with_capacity(n);
        let mut rgt = Vec::with_capacity(n);
        for i in 0..n {
            let (has_prev, has_next) = (closed || i > 0, closed || i + 1 < n);
            let here = line[i];
            let (mut d0, mut d1) = (Vec2::default(), Vec2::default());
            let (mut l0, mut l1) = (1e30f32, 1e30f32);
            if has_prev {
                let q = line[(i + n - 1) % n];
                d0 = Vec2::new(here.x - q.x, here.y - q.y);
                l0 = (d0.x * d0.x + d0.y * d0.y).sqrt();
                d0 = unit(d0);
            }
            if has_next {
                let q = line[(i + 1) % n];
                d1 = Vec2::new(q.x - here.x, q.y - here.y);
                l1 = (d1.x * d1.x + d1.y * d1.y).sqrt();
                d1 = unit(d1);
            }
            if !has_prev {
                d0 = d1;
            }
            if !has_next {
                d1 = d0;
            }
            let dot = d0.x * d1.x + d0.y * d1.y;
            if dot < -0.94 {
                return true; // doubling back
            }
            if has_prev && has_next && dot < 0.9999 && hw * ((1.0 - dot) / (1.0 + dot)).sqrt() > 0.5 * l0.min(l1) {
                return true; // the inside of a corner reaches past half a leg
            }
            let nrm = unit(Vec2::new(-(d0.y + d1.y), d0.x + d1.x));
            let k = hw / ((1.0 + dot) * 0.5).sqrt();
            let mut at = here;
            if !has_prev {
                at = Vec2::new(at.x - d1.x * hw, at.y - d1.y * hw);
            }
            if !has_next {
                at = Vec2::new(at.x + d0.x * hw, at.y + d0.y * hw);
            }
            lft.push(Vec2::new(at.x + nrm.x * k, at.y + nrm.y * k));
            rgt.push(Vec2::new(at.x - nrm.x * k, at.y - nrm.y * k));
        }
        s.closed = closed;
        if closed {
            s.a = lft;
            s.b = rgt;
        } else {
            s.a = lft;
            s.a.extend(rgt.iter().rev());
        }
        all.push(s);
    }
    if all.is_empty() {
        return false;
    }
    let mut rings: Vec<&[Vec2]> = Vec::new();
    for s in &all {
        rings.push(&s.a);
        if s.closed {
            rings.push(&s.b);
        }
    }
    if super::fill_scan::rings_cross(&rings) {
        return true;
    }
    if all.len() < 2 {
        return false;
    }
    let crossings = |r: &[Vec2], q: Vec2| {
        let mut c = 0;
        let n = r.len();
        if n == 0 {
            return 0;
        }
        let mut i = n - 1;
        for j in 0..n {
            let (a, b) = (r[i], r[j]);
            if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                c += 1;
            }
            i = j;
        }
        c
    };
    for sd in all.iter_mut() {
        sd.lo = Vec2::new(1e30, 1e30);
        sd.hi = Vec2::new(-1e30, -1e30);
        for q in sd.a.iter().chain(sd.b.iter()) {
            sd.lo = Vec2::new(sd.lo.x.min(q.x), sd.lo.y.min(q.y));
            sd.hi = Vec2::new(sd.hi.x.max(q.x), sd.hi.y.max(q.y));
        }
    }
    for i in 0..all.len() {
        for j in 0..all.len() {
            if i == j || all[i].lo.x > all[j].hi.x || all[j].lo.x > all[i].hi.x || all[i].lo.y > all[j].hi.y || all[j].lo.y > all[i].hi.y {
                continue;
            }
            let inside = |q: Vec2| {
                let mut c = crossings(&all[j].a, q);
                if all[j].closed {
                    c += crossings(&all[j].b, q);
                }
                (c & 1) != 0
            };
            if inside(all[i].on) {
                return true;
            }
            for r in [&all[i].a, &all[i].b] {
                let n = r.len();
                let step = if n > 16 { n / 16 } else { 1 };
                let mut k = 0;
                while k < n {
                    let (a, b) = (r[k], r[(k + 1) % n]);
                    if inside(Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)) {
                        return true;
                    }
                    k += step;
                }
            }
        }
    }
    false
}
