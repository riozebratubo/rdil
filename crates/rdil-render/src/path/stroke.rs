//! The stroker (dil_path.cpp 402..924): a polyline becomes a strip of stations -- two opaque
//! rails and two clear ones -- with corner stations where it turns and caps where it stops.

use super::*;
use crate::draw::{DrawIdx, DrawList, draw_shared};

/// One cross-section of the stroke: left-clear, left-opaque, right-opaque, right-clear.
#[derive(Clone, Copy, Debug, Default)]
struct Station {
    lo: Vec2,
    li: Vec2,
    ri: Vec2,
    ro: Vec2,
}

/// The averaged corner normal lengthened by its squared length (IM_FIXNORMAL2F), clamped.
pub(crate) fn corner_normal(n0: Vec2, n1: Vec2) -> Vec2 {
    let mut m = Vec2::new((n0.x + n1.x) * 0.5, (n0.y + n1.y) * 0.5);
    let d2 = m.x * m.x + m.y * m.y;
    if d2 > 0.000001 {
        let mut inv = 1.0 / d2;
        if inv > 100.0 {
            inv = 100.0;
        }
        m.x *= inv;
        m.y *= inv;
    }
    m
}

fn plain(p: Vec2, n: Vec2, half_in: f32, half_out: f32) -> Station {
    Station { lo: Vec2::new(p.x + n.x * half_out, p.y + n.y * half_out), li: Vec2::new(p.x + n.x * half_in, p.y + n.y * half_in), ri: Vec2::new(p.x - n.x * half_in, p.y - n.y * half_in), ro: Vec2::new(p.x - n.x * half_out, p.y - n.y * half_out) }
}

/// How many steps a round join or cap of this radius needs to look round.
fn round_steps(radius: f32, sweep: f32, tol: f32) -> i32 {
    let mut step = if radius > tol { 2.0 * (1.0 - tol / radius).acos() } else { PI };
    if !(step > 0.0001) {
        step = 0.0001;
    }
    f2i((sweep / step).ceil()).clamp(1, 64)
}

/// The stations for a corner where the stroke turns.
#[allow(clippy::too_many_arguments)]
fn corner_stations(out: &mut Vec<Station>, p: Vec2, n0: Vec2, n1: Vec2, half_in: f32, half_out: f32, mut join: Join, miter_limit: f32, tol: f32, reach: f32, miter_clip: bool) {
    // a joint as shallow as a flattened curve's is rounded whatever the join
    if join != Join::Round && n0.x * n1.x + n0.y * n1.y >= SMOOTH_JOINT {
        join = Join::Round;
    }
    let m = corner_normal(n0, n1);
    let along = |k: f32| half_out * (k * k - 1.0).max(0.0).sqrt();
    let left_outer = cross(n0, n1) > 0.0;
    let a = if left_outer { n0 } else { Vec2::new(-n0.x, -n0.y) };
    let b = if left_outer { n1 } else { Vec2::new(-n1.x, -n1.y) };
    let (mut tip, mut tip_d, mut tip_k) = (false, Vec2::default(), 1.0f32);
    let (mut cut, mut cut_d0, mut cut_d1, mut cut_k) = (false, Vec2::default(), Vec2::default(), 1.0f32);
    if join == Join::Miter {
        // the true miter, unclamped: its length is the ratio the limit is against
        let mut mt = Vec2::new((n0.x + n1.x) * 0.5, (n0.y + n1.y) * 0.5);
        let d2 = mt.x * mt.x + mt.y * mt.y;
        if d2 > 1e-12 {
            mt.x /= d2;
            mt.y /= d2;
            let k = len(mt);
            if k <= miter_limit {
                if along(k) <= reach {
                    out.push(plain(p, mt, half_in, half_out));
                    return;
                }
                tip = true;
                tip_k = k;
                tip_d = if left_outer { Vec2::new(mt.x / k, mt.y / k) } else { Vec2::new(-mt.x / k, -mt.y / k) };
            } else if miter_clip {
                let half = (half_in + half_out) * 0.5;
                let lim = (miter_limit * miter_limit - 1.0).max(0.0).sqrt();
                let (d0, d1) = (Vec2::new(-n0.y, n0.x), Vec2::new(-n1.y, n1.x));
                let oa = if left_outer { n0 } else { Vec2::new(-n0.x, -n0.y) };
                let ob = if left_outer { n1 } else { Vec2::new(-n1.x, -n1.y) };
                let c0 = Vec2::new(oa.x + d0.x * lim, oa.y + d0.y * lim);
                let c1 = Vec2::new(ob.x - d1.x * lim, ob.y - d1.y * lim);
                let (l0, l1) = (len(c0), len(c1));
                if l0 > 1e-6 && l1 > 1e-6 && half > 0.0 {
                    cut = true;
                    cut_d0 = Vec2::new(c0.x / l0, c0.y / l0);
                    cut_d1 = Vec2::new(c1.x / l1, c1.y / l1);
                    cut_k = l0;
                }
            }
        }
    }
    // where the inner rails really meet
    let (mut mi, mut meets) = (m, false);
    {
        let mt = Vec2::new((n0.x + n1.x) * 0.5, (n0.y + n1.y) * 0.5);
        let d2 = mt.x * mt.x + mt.y * mt.y;
        if d2 > 1e-12 {
            mi = Vec2::new(mt.x / d2, mt.y / d2);
            meets = true;
        }
    }
    let stands = !tip && meets && along(len(mi)) <= reach;
    let in_i = if left_outer { Vec2::new(p.x - mi.x * half_in, p.y - mi.y * half_in) } else { Vec2::new(p.x + mi.x * half_in, p.y + mi.y * half_in) };
    let in_o = if left_outer { Vec2::new(p.x - mi.x * half_out, p.y - mi.y * half_out) } else { Vec2::new(p.x + mi.x * half_out, p.y + mi.y * half_out) };
    let station = |out: &mut Vec<Station>, d: Vec2, k: f32| {
        let oi = Vec2::new(p.x + d.x * k * half_in, p.y + d.y * k * half_in);
        let oo = Vec2::new(p.x + d.x * k * half_out, p.y + d.y * k * half_out);
        let ii = if stands { in_i } else { Vec2::new(p.x - d.x * half_in, p.y - d.y * half_in) };
        let io = if stands { in_o } else { Vec2::new(p.x - d.x * half_out, p.y - d.y * half_out) };
        out.push(if left_outer { Station { lo: oo, li: oi, ri: ii, ro: io } } else { Station { lo: io, li: ii, ri: oi, ro: oo } });
    };
    if tip {
        station(out, a, 1.0);
        station(out, tip_d, tip_k);
        station(out, b, 1.0);
        return;
    }
    if cut {
        station(out, a, 1.0);
        station(out, cut_d0, cut_k);
        station(out, cut_d1, cut_k);
        station(out, b, 1.0);
        return;
    }
    let mut dot = a.x * b.x + a.y * b.y;
    dot = if dot < -1.0 {
        -1.0
    } else if dot > 1.0 {
        1.0
    } else {
        dot
    };
    let sweep = dot.acos();
    let steps = if join == Join::Round { round_steps(half_out, sweep, tol) } else { 1 };
    // the way round that goes past the tip
    let cr = cross(a, b);
    let turn = if cr < 0.0 || (cr == 0.0 && !left_outer && dot < 0.0) { -sweep } else { sweep };
    for i in 0..=steps {
        let t = turn * (i as f32 / steps as f32);
        let (ct, st) = (t.cos(), t.sin());
        station(out, Vec2::new(a.x * ct - a.y * st, a.x * st + a.y * ct), 1.0);
    }
}

/// The strip between consecutive stations: a core and a fringe along each long side.
fn emit_strip(dl: &mut DrawList, st: &[Station], closed: bool, col: u32) {
    let n = st.len();
    if n < 2 {
        return;
    }
    let uv = draw_shared().white_uv;
    let colt = col_clear(col);
    let base = dl.vtx_index();
    let segs = if closed { n } else { n - 1 };
    for s in st {
        dl.prim_vtx(s.lo, uv, colt);
        dl.prim_vtx(s.li, uv, col);
        dl.prim_vtx(s.ri, uv, col);
        dl.prim_vtx(s.ro, uv, colt);
    }
    for i in 0..segs {
        let a = base + (i * 4) as DrawIdx;
        let b = base + ((if i + 1 == n { 0 } else { i + 1 }) * 4) as DrawIdx;
        for k in 0..3 {
            for x in [a + k, b + k, b + k + 1, b + k + 1, a + k + 1, a + k] {
                dl.prim_idx(x);
            }
        }
    }
}

/// A fringe across the flat end of an open stroke.
fn emit_end_fringe(dl: &mut DrawList, s: &Station, away: Vec2, aa: f32, col: u32) {
    let uv = draw_shared().white_uv;
    let colt = col_clear(col);
    let d = Vec2::new(away.x * aa, away.y * aa);
    let base = dl.vtx_index();
    dl.prim_vtx(s.lo, uv, colt);
    dl.prim_vtx(s.li, uv, col);
    dl.prim_vtx(s.ri, uv, col);
    dl.prim_vtx(s.ro, uv, colt);
    dl.prim_vtx(Vec2::new(s.li.x + d.x, s.li.y + d.y), uv, colt);
    dl.prim_vtx(Vec2::new(s.ri.x + d.x, s.ri.y + d.y), uv, colt);
    for k in [1, 2, 5, 5, 4, 1, 0, 1, 4, 2, 3, 5] {
        dl.prim_idx(base + k);
    }
}

/// Half a disc on the end of an open stroke, a fan about li over the arc (review
/// 2026-11-15d).
#[allow(clippy::too_many_arguments)]
fn emit_round_cap(dl: &mut DrawList, s: &Station, p: Vec2, n: Vec2, away: Vec2, half_in: f32, half_out: f32, tol: f32, col: u32) {
    let uv = draw_shared().white_uv;
    let colt = col_clear(col);
    let n_st = round_steps(half_out, PI, tol);
    let a0 = n.y.atan2(n.x);
    let turn = if cross(n, away) > 0.0 { PI } else { -PI };
    let base = dl.vtx_index();
    for i in 0..=n_st {
        if i == 0 {
            dl.prim_vtx(s.li, uv, col);
            dl.prim_vtx(s.lo, uv, colt);
            continue;
        }
        if i == n_st {
            dl.prim_vtx(s.ri, uv, col);
            dl.prim_vtx(s.ro, uv, colt);
            continue;
        }
        let t = a0 + turn * (i as f32 / n_st as f32);
        let d = Vec2::new(t.cos(), t.sin());
        dl.prim_vtx(Vec2::new(p.x + d.x * half_in, p.y + d.y * half_in), uv, col);
        dl.prim_vtx(Vec2::new(p.x + d.x * half_out, p.y + d.y * half_out), uv, colt);
    }
    for i in 0..n_st {
        let a = base + (i * 2) as DrawIdx;
        let b = a + 2;
        if i > 0 {
            for x in [base, a, b] {
                dl.prim_idx(x);
            }
        }
        for x in [a, b, b + 1, b + 1, a + 1, a] {
            dl.prim_idx(x);
        }
    }
}

/// Strokes every contour of `p`.
/// One piece of a stroke's outline into `pts`, wound the way every other piece is: the
/// renderer fills where the pieces wind, and two that overlap wound opposite ways would
/// cancel where they should cover.
#[cfg(feature = "soft")]
fn add_piece(pts: &mut Vec<Vec2>, sizes: &mut Vec<usize>, r: &[Vec2]) {
    let a = area2(r);
    if r.len() < 3 || a == 0.0 || !is_number(a) {
        return;
    }
    if a > 0.0 {
        pts.extend_from_slice(r);
    } else {
        pts.extend(r.iter().rev());
    }
    sizes.push(r.len());
}

#[cfg(feature = "soft")]
fn add_disc(pts: &mut Vec<Vec2>, sizes: &mut Vec<usize>, c: Vec2, radius: f32, tol: f32) {
    let n = round_steps(radius, PI * 2.0, tol).max(8) as usize;
    let mut r = [Vec2::default(); 64];
    for (i, p) in r.iter_mut().enumerate().take(n) {
        let t = PI * 2.0 * i as f32 / n as f32;
        *p = Vec2::new(c.x + t.cos() * radius, c.y + t.sin() * radius);
    }
    add_piece(pts, sizes, &r[..n]);
}

/// A stroke as what it covers, in pieces (DIL's stroke_outline()): a rectangle a segment,
/// and at each corner what the join adds outside them -- a disc, a wedge to the bevel, or
/// to the miter's point while that is within the limit. Pieces overlap freely; filled
/// together, where any of them winds, the stroke is covered once, so a translucent one is
/// even over its corners and where it crosses itself.
#[cfg(feature = "soft")]
fn stroke_outline(dl: &mut DrawList, p: &Path, col: u32, width: f32, style: &StrokeStyle) {
    let (mut pts, mut sizes): (Vec<Vec2>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut line: Vec<Vec2> = Vec::new();
    let hw = width * 0.5;
    let tol = p.tolerance();
    for ci in 0..p.contour_count() {
        let src = p.contour(ci);
        let n = src.len();
        let closed = p.contour_closed(ci);
        if n < 1 {
            continue;
        }
        // points on top of the one before have no direction to give
        line.clear();
        for &q in src {
            if line.last().is_none_or(|l| (q.x - l.x).abs() >= SAME_POINT || (q.y - l.y).abs() >= SAME_POINT) {
                line.push(q);
            }
        }
        if closed && line.len() > 2 && (line[0].x - line[line.len() - 1].x).abs() < SAME_POINT && (line[0].y - line[line.len() - 1].y).abs() < SAME_POINT {
            line.pop();
        }
        let m = line.len();
        if m < 2 {
            // a dot: only a round cap shows it
            if n == 1 && style.cap == Cap::Round && (closed || p.contour_dot(ci)) {
                add_disc(&mut pts, &mut sizes, src[0], hw, tol);
            }
            continue;
        }
        let looped = closed && m > 2;
        let segs = if looped { m } else { m - 1 };
        let dir = |i: usize| -> Vec2 {
            let (a, b) = (line[i], line[(i + 1) % m]);
            let d = Vec2::new(b.x - a.x, b.y - a.y);
            let l = (d.x * d.x + d.y * d.y).sqrt();
            if l > 0.0 { Vec2::new(d.x / l, d.y / l) } else { Vec2::new(1.0, 0.0) }
        };
        for i in 0..segs {
            let (mut a, mut b) = (line[i], line[(i + 1) % m]);
            let d = dir(i);
            let nr = Vec2::new(d.y * hw, -d.x * hw);
            if !looped && style.cap == Cap::Square {
                if i == 0 {
                    a = Vec2::new(a.x - d.x * hw, a.y - d.y * hw);
                }
                if i == segs - 1 {
                    b = Vec2::new(b.x + d.x * hw, b.y + d.y * hw);
                }
            }
            add_piece(&mut pts, &mut sizes, &[Vec2::new(a.x + nr.x, a.y + nr.y), Vec2::new(b.x + nr.x, b.y + nr.y), Vec2::new(b.x - nr.x, b.y - nr.y), Vec2::new(a.x - nr.x, a.y - nr.y)]);
        }
        // the corners: every point of a loop, the inner ones of an open line
        let (j0, j1) = if looped { (0, m) } else { (1, m - 1) };
        for j in j0..j1 {
            let c = line[j];
            let (d0, d1) = (dir((j + m - 1) % m), dir(j));
            let cross = d0.x * d1.y - d0.y * d1.x;
            let dot = d0.x * d1.x + d0.y * d1.y;
            if cross.abs() < 1e-5 && dot > 0.0 {
                continue; // straight on
            }
            if style.join == Join::Round {
                add_disc(&mut pts, &mut sizes, c, hw, tol);
                continue;
            }
            // the side the corner opens on, and the two segments' rails' ends there
            let s = if cross > 0.0 { 1.0 } else { -1.0 };
            let (n0, n1) = (Vec2::new(d0.y * s, -d0.x * s), Vec2::new(d1.y * s, -d1.x * s));
            let (a, b) = (Vec2::new(c.x + n0.x * hw, c.y + n0.y * hw), Vec2::new(c.x + n1.x * hw, c.y + n1.y * hw));
            let k = 1.0 + n0.x * n1.x + n0.y * n1.y;
            if style.join == Join::Miter && k > 1e-4 && (2.0 / k).sqrt() <= style.miter_limit {
                let tip = Vec2::new(c.x + (n0.x + n1.x) * hw / k, c.y + (n0.y + n1.y) * hw / k);
                add_piece(&mut pts, &mut sizes, &[c, a, tip, b]);
            } else {
                add_piece(&mut pts, &mut sizes, &[c, a, b]);
            }
        }
        if !looped && style.cap == Cap::Round {
            add_disc(&mut pts, &mut sizes, line[0], hw, tol);
            add_disc(&mut pts, &mut sizes, line[m - 1], hw, tol);
        }
    }
    dl.add_path_fill(&pts, &sizes, col, false);
}

#[cfg_attr(feature = "soft", allow(unreachable_code, unused_variables))]
pub fn stroke_path(dl: &mut DrawList, p: &Path, mut col: u32, style: &StrokeStyle) {
    if invisible(col) || !(style.width > 0.0) || !is_number(style.width) || p.empty() {
        return;
    }
    let aa = dl.fringe_px();
    // thinner than a pixel: a pixel wide and faded
    let mut width = style.width;
    if width < aa {
        let f = width / aa;
        let a = crate::draw::f2u(((col >> 24) & 0xFF) as f32 * f + 0.5);
        col = (col & 0x00FF_FFFF) | (a << 24);
        width = aa;
        if invisible(col) {
            return;
        }
    }
    // the software renderer: the stroke's outline, filled (stroke_outline())
    #[cfg(feature = "soft")]
    {
        stroke_outline(dl, p, col, width, style);
        return;
    }
    let half_in = (width - aa) * 0.5;
    let half_out = half_in + aa;
    let tol = p.tolerance();
    let mut line: Vec<Vec2> = Vec::new();
    let mut st: Vec<Station> = Vec::new();
    dl.prim_begin();
    for ci in 0..p.contour_count() {
        let src = p.contour(ci);
        let mut n = src.len();
        let mut closed = p.contour_closed(ci);
        if n < 2 {
            // a dot, which only a round cap shows: two half-discs back to back
            if n == 1 && style.cap == Cap::Round && (closed || p.contour_dot(ci)) {
                let one = plain(src[0], Vec2::new(1.0, 0.0), half_in, half_out);
                let two = Station { lo: one.ro, li: one.ri, ri: one.li, ro: one.lo };
                emit_round_cap(dl, &one, src[0], Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), half_in, half_out, tol, col);
                emit_round_cap(dl, &two, src[0], Vec2::new(-1.0, 0.0), Vec2::new(0.0, -1.0), half_in, half_out, tol, col);
            }
            continue;
        }
        line.clear();
        line.extend_from_slice(src);
        if closed && n > 2 && (line[0].x - line[n - 1].x).abs() < SAME_POINT && (line[0].y - line[n - 1].y).abs() < SAME_POINT {
            line.pop();
            n = line.len();
        }
        if n < 2 {
            continue;
        }
        if n == 2 && closed {
            closed = false; // there and back is a line
        }
        // a square cap is a flat one half a width further at each end
        if !closed && style.cap == Cap::Square {
            let d0 = unit(Vec2::new(line[0].x - line[1].x, line[0].y - line[1].y));
            let d1 = unit(Vec2::new(line[n - 1].x - line[n - 2].x, line[n - 1].y - line[n - 2].y));
            let reach = width * 0.5;
            line[0] = Vec2::new(line[0].x + d0.x * reach, line[0].y + d0.y * reach);
            line[n - 1] = Vec2::new(line[n - 1].x + d1.x * reach, line[n - 1].y + d1.y * reach);
        }
        // a flat or square end fades across half a fringe inside it
        if !closed && style.cap != Cap::Round {
            let pull_in = |line: &mut Vec<Vec2>, at: usize, toward: usize| {
                let d = Vec2::new(line[toward].x - line[at].x, line[toward].y - line[at].y);
                let l = len(d);
                if !(l > 0.0) {
                    return;
                }
                let k = (aa * 0.5).min(l * 0.45) / l;
                line[at] = Vec2::new(line[at].x + d.x * k, line[at].y + d.y * k);
            };
            pull_in(&mut line, 0, 1);
            pull_in(&mut line, n - 1, n - 2);
        }
        st.clear();
        for i in 0..n {
            let (first, last) = (i == 0, i == n - 1);
            let ip = if i > 0 { i - 1 } else { n - 1 };
            let inx = if i + 1 == n { 0 } else { i + 1 };
            let d_prev = if first && !closed { Vec2::default() } else { unit(Vec2::new(line[i].x - line[ip].x, line[i].y - line[ip].y)) };
            let d_next = if last && !closed { Vec2::default() } else { unit(Vec2::new(line[inx].x - line[i].x, line[inx].y - line[i].y)) };
            if first && !closed {
                st.push(plain(line[0], left_of(d_next), half_in, half_out));
            } else if last && !closed {
                st.push(plain(line[i], left_of(d_prev), half_in, half_out));
            } else {
                let (at, prev, next) = (line[i], line[ip], line[inx]);
                let reach = len(Vec2::new(at.x - prev.x, at.y - prev.y)).min(len(Vec2::new(next.x - at.x, next.y - at.y)));
                corner_stations(&mut st, at, left_of(d_prev), left_of(d_next), half_in, half_out, style.join, style.miter_limit, tol, reach, style.miter_clip);
            }
        }
        emit_strip(dl, &st, closed, col);
        if !closed && !st.is_empty() {
            let back = unit(Vec2::new(line[0].x - line[1].x, line[0].y - line[1].y));
            let ahead = unit(Vec2::new(line[n - 1].x - line[n - 2].x, line[n - 1].y - line[n - 2].y));
            let (front, end) = (st[0], st[st.len() - 1]);
            if style.cap == Cap::Round {
                emit_round_cap(dl, &front, line[0], left_of(Vec2::new(-back.x, -back.y)), back, half_in, half_out, tol, col);
                emit_round_cap(dl, &end, line[n - 1], left_of(ahead), ahead, half_in, half_out, tol, col);
            } else {
                emit_end_fringe(dl, &front, back, aa, col);
                emit_end_fringe(dl, &end, ahead, aa, col);
            }
        }
    }
    dl.prim_end();
}
