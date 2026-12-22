//! Fills whose contours cross (dil_path_split.cpp): every segment cut where
//! another crosses or touches it, points on top of one another merged, each piece kept if
//! the rule fills one side of it and not the other (turned with the fill on its left), and
//! the kept pieces walked into closed contours that no longer cross.

use super::*;
use crate::msvc_sort::{sort_by, unique_by};

fn cross2(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

#[derive(Clone, Copy, Debug, Default)]
struct Seg {
    a: i32,
    b: i32,
    lo_x: f32,
    hi_x: f32,
    first: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cut {
    t: f32,
    v: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Piece {
    a: i32,
    b: i32,
}

/// How many times the pieces wind round the two sides of one of them, counted exactly by
/// a ray from its middle, the pieces filed in bands of y and of x.
struct PieceWinding<'v> {
    verts: &'v [Vec2],
    pieces: &'v [Piece],
    band: [Vec<u32>; 2],
    start: [Vec<u32>; 2],
    bands: [i32; 2],
    lo: [f64; 2],
    step: [f64; 2],
}

impl<'v> PieceWinding<'v> {
    fn coord(&self, v: i32, ax: usize) -> f64 {
        let p = self.verts[v as usize];
        if ax == 0 { p.x as f64 } else { p.y as f64 }
    }

    fn band_of(&self, c: f64, ax: usize) -> i32 {
        let f = (c - self.lo[ax]) / self.step[ax];
        let n = self.bands[ax];
        if !(f > 0.0) {
            0
        } else if f >= n as f64 {
            n - 1
        } else {
            crate::truetype::d2i(f)
        }
    }

    fn held(&self, band: i32, ax: usize) -> usize {
        (self.start[ax][band as usize + 1] - self.start[ax][band as usize]) as usize
    }

    fn new(verts: &'v [Vec2], pieces: &'v [Piece]) -> PieceWinding<'v> {
        let mut w = PieceWinding { verts, pieces, band: [Vec::new(), Vec::new()], start: [Vec::new(), Vec::new()], bands: [1, 1], lo: [0.0, 0.0], step: [1.0, 1.0] };
        if pieces.is_empty() {
            return w;
        }
        let (mut lo, mut hi) = ([1e300f64, 1e300], [-1e300f64, -1e300]);
        for e in pieces {
            for v in [e.a, e.b] {
                for ax in 0..2 {
                    let c = w.coord(v, ax);
                    lo[ax] = if c < lo[ax] { c } else { lo[ax] };
                    hi[ax] = if c > hi[ax] { c } else { hi[ax] };
                }
            }
        }
        for ax in 0..2 {
            // about three places a piece
            let mut reach = 0f64;
            for e in pieces {
                reach += (w.coord(e.b, ax) - w.coord(e.a, ax)).abs();
            }
            let range = hi[ax] - lo[ax];
            let n = pieces.len() as f64;
            let mut want = if range > 0.0 && reach > 0.0 { 3.0 * n * range / reach } else { 1.0 };
            want = if want > n * 0.5 { n * 0.5 } else { want };
            let bands = if want < 1.0 {
                1
            } else if want > 65536.0 {
                65536
            } else {
                crate::truetype::d2i(want)
            };
            w.lo[ax] = lo[ax];
            w.step[ax] = range / bands as f64;
            if !(w.step[ax] > 0.0) {
                w.step[ax] = 1.0;
            }
            w.bands[ax] = bands;
            let mut start = vec![0u32; bands as usize + 1];
            for e in pieces {
                let (ca, cb) = (w.coord(e.a, ax), w.coord(e.b, ax));
                let (i0, i1) = (w.band_of(if ca < cb { ca } else { cb }, ax), w.band_of(if ca < cb { cb } else { ca }, ax));
                for i in i0..=i1 {
                    start[i as usize + 1] += 1;
                }
            }
            for i in 0..bands as usize {
                start[i + 1] += start[i];
            }
            let mut band = vec![0u32; start[bands as usize] as usize];
            let mut fill: Vec<u32> = start[..bands as usize].to_vec();
            for (k, e) in pieces.iter().enumerate() {
                let (ca, cb) = (w.coord(e.a, ax), w.coord(e.b, ax));
                let (i0, i1) = (w.band_of(if ca < cb { ca } else { cb }, ax), w.band_of(if ca < cb { cb } else { ca }, ax));
                for i in i0..=i1 {
                    band[fill[i as usize] as usize] = k as u32;
                    fill[i as usize] += 1;
                }
            }
            w.start[ax] = start;
            w.band[ax] = band;
        }
        w
    }

    /// The winding just left (y down: the side (d.y, -d.x) points to) and just right of
    /// piece `k`; only whether each is 0, or odd, is meant.
    fn sides(&self, k: usize) -> (i32, i32) {
        let me = self.pieces[k];
        let dx = self.coord(me.b, 0) - self.coord(me.a, 0);
        let dy = self.coord(me.b, 1) - self.coord(me.a, 1);
        let mut along = if dx.abs() <= dy.abs() { 0usize } else { 1 };
        {
            let ray = [self.held(self.band_of((self.coord(me.a, 1) + self.coord(me.b, 1)) * 0.5, 1), 1), self.held(self.band_of((self.coord(me.a, 0) + self.coord(me.b, 0)) * 0.5, 0), 0)];
            if ray[along] > 32 && ray[along] > ray[1 - along] * 4 {
                along = 1 - along;
            }
        }
        let level = 1 - along;
        let q_along = (self.coord(me.a, along) + self.coord(me.b, along)) * 0.5;
        let q_level = (self.coord(me.a, level) + self.coord(me.b, level)) * 0.5;
        let beside = self.coord(me.a, level) == self.coord(me.b, level);
        let left_passes = if along == 0 { dy < 0.0 } else { dx > 0.0 };
        let (mut others, mut own) = (0i32, 0i32);
        let band = self.band_of(q_level, level);
        let first = self.start[level][band as usize] as usize;
        for &pi in &self.band[level][first..first + self.held(band, level)] {
            let e = self.pieces[pi as usize];
            let same = (e.a == me.a && e.b == me.b) || (e.a == me.b && e.b == me.a);
            if beside && same {
                own += if e.a == me.a { 1 } else { -1 };
                continue;
            }
            let (al, bl) = (self.coord(e.a, level), self.coord(e.b, level));
            let up = if al <= q_level && bl > q_level {
                1
            } else if bl <= q_level && al > q_level {
                -1
            } else {
                0
            };
            if up == 0 {
                continue;
            }
            if same {
                own += up;
                continue;
            }
            let (aa, ba) = (self.coord(e.a, along), self.coord(e.b, along));
            let cr = (ba - aa) * (q_level - al) - (bl - al) * (q_along - aa);
            if if up > 0 { cr > 0.0 } else { cr < 0.0 } {
                others += up;
            }
        }
        if !beside {
            return (others + if left_passes { own } else { 0 }, others + if left_passes { 0 } else { own });
        }
        let step = if along == 1 { own } else { -own };
        let ray_left = if along == 1 { dy > 0.0 } else { dx < 0.0 };
        if ray_left { (others, others - step) } else { (others + step, others) }
    }
}

fn filled(w: i32, rule: FillRule) -> bool {
    if rule == FillRule::Winding { w != 0 } else { (w & 1) != 0 }
}

fn find_root(parent: &mut [i32], mut v: i32) -> i32 {
    while parent[v as usize] != v {
        parent[v as usize] = parent[parent[v as usize] as usize];
        v = parent[v as usize];
    }
    v
}

/// When contours of `inp` cross one another or themselves: the outline of what `rule`
/// fills, as contours that do not cross, into `out` (filled OddEven), and true. False with
/// `out` untouched when nothing crosses.
pub fn split_crossings(inp: &Path, rule: FillRule, out: &mut Path) -> bool {
    // ---- the vertices and segments ----
    let mut verts: Vec<Vec2> = Vec::new();
    let mut segs: Vec<Seg> = Vec::new();
    for ci in 0..inp.contour_count() {
        let pts = inp.contour(ci);
        let mut n = pts.len();
        if n >= 2 && (pts[0].x - pts[n - 1].x).abs() < SAME_POINT && (pts[0].y - pts[n - 1].y).abs() < SAME_POINT {
            n -= 1; // written closed
        }
        if n < 3 {
            continue;
        }
        let base = verts.len() as i32;
        verts.extend_from_slice(&pts[..n]);
        for i in 0..n as i32 {
            let (a, b) = (base + i, base + (i + 1) % n as i32);
            let (pa, pb) = (verts[a as usize], verts[b as usize]);
            segs.push(Seg { a, b, lo_x: if pa.x < pb.x { pa.x } else { pb.x }, hi_x: if pa.x > pb.x { pa.x } else { pb.x }, first: 0 });
        }
    }
    if segs.len() < 3 {
        return false;
    }
    // ---- where they cross: bands of y, swept along x in each ----
    let mut bands = f2i((segs.len() as f32).sqrt()).clamp(1, 256);
    let (mut y_lo, mut y_hi) = (1e30f32, -1e30f32);
    for sg in &segs {
        let (ya, yb) = (verts[sg.a as usize].y, verts[sg.b as usize].y);
        y_lo = y_lo.min(ya.min(yb));
        y_hi = y_hi.max(ya.max(yb));
    }
    let band_h = (y_hi - y_lo) / bands as f32;
    if !(band_h > 0.0) {
        bands = 1;
    }
    let band_of = |y: f32| {
        if bands == 1 {
            return 0;
        }
        f2i((y - y_lo) / band_h).clamp(0, bands - 1)
    };
    let last_band = |sg: &Seg, verts: &[Vec2]| {
        let (ya, yb) = (verts[sg.a as usize].y, verts[sg.b as usize].y);
        band_of((if ya > yb { ya } else { yb }) + 1e-4)
    };
    let mut band_start = vec![0i32; bands as usize + 1];
    for k in 0..segs.len() {
        let (ya, yb) = (verts[segs[k].a as usize].y, verts[segs[k].b as usize].y);
        segs[k].first = band_of((if ya < yb { ya } else { yb }) - 1e-4);
        for b in segs[k].first..=last_band(&segs[k], &verts) {
            band_start[b as usize + 1] += 1;
        }
    }
    for k in 0..bands as usize {
        band_start[k + 1] += band_start[k];
    }
    let mut order = vec![0i32; band_start[bands as usize] as usize];
    let mut band_fill: Vec<i32> = band_start[..bands as usize].to_vec();
    for (i, sg) in segs.iter().enumerate() {
        for k in sg.first..=last_band(sg, &verts) {
            order[band_fill[k as usize] as usize] = i as i32;
            band_fill[k as usize] += 1;
        }
    }
    let mut crossed = false;
    let mut touch = false;
    let eps = 1e-5f32;
    let mut reach = 0f32;
    for v in &verts {
        reach = reach.max(v.x.abs().max(v.y.abs()));
    }
    let line_tol = 1e-3f32.max(reach * 2.4e-7);
    let line_tol2 = line_tol * line_tol;
    let mut cuts: Vec<Vec<Cut>> = Vec::new();
    let first_cut = |crossed: &mut bool, cuts: &mut Vec<Vec<Cut>>| {
        if *crossed {
            return;
        }
        cuts.clear();
        cuts.resize(segs.len(), Vec::new());
        *crossed = true;
    };
    for band in 0..bands {
        let (blo, bhi) = (band_start[band as usize] as usize, band_start[band as usize + 1] as usize);
        sort_by(&mut order[blo..bhi], |&x, &y| segs[x as usize].lo_x < segs[y as usize].lo_x);
        for oi in blo..bhi {
            let i = order[oi];
            let si = segs[i as usize];
            let p = verts[si.a as usize];
            let r = Vec2::new(verts[si.b as usize].x - p.x, verts[si.b as usize].y - p.y);
            let lo_y = if p.y < p.y + r.y { p.y } else { p.y + r.y };
            let hi_y = if p.y > p.y + r.y { p.y } else { p.y + r.y };
            for oj in oi + 1..bhi {
                let j = order[oj];
                let sj = segs[j as usize];
                if sj.lo_x > si.hi_x + 1e-4 {
                    break; // sorted on lo_x
                }
                if si.first.max(sj.first) != band {
                    continue; // met in an earlier band
                }
                let neighbours = sj.a == si.b || sj.b == si.a || sj.a == si.a || sj.b == si.b;
                let q = verts[sj.a as usize];
                let s = Vec2::new(verts[sj.b as usize].x - q.x, verts[sj.b as usize].y - q.y);
                let qlo = if q.y < q.y + s.y { q.y } else { q.y + s.y };
                let qhi = if q.y > q.y + s.y { q.y } else { q.y + s.y };
                if qlo > hi_y + 1e-4 || qhi < lo_y - 1e-4 {
                    continue;
                }
                let den = cross2(r, s);
                let qp = Vec2::new(q.x - p.x, q.y - p.y);
                // along one line: both ends of the shorter within line_tol of the longer's
                let (rr, ss) = (r.x * r.x + r.y * r.y, s.x * s.x + s.y * s.y);
                let d0 = if rr >= ss { cross2(qp, r) } else { cross2(qp, s) };
                let d1 = if rr >= ss { cross2(Vec2::new(qp.x + s.x, qp.y + s.y), r) } else { cross2(Vec2::new(qp.x - r.x, qp.y - r.y), s) };
                let ll = if rr >= ss { rr } else { ss };
                let along = d0 * d0 <= line_tol2 * ll && d1 * d1 <= line_tol2 * ll;
                if along || den.abs() < 1e-12 {
                    if rr <= 0.0 || ss <= 0.0 || !along {
                        continue;
                    }
                    let ta = (qp.x * r.x + qp.y * r.y) / rr;
                    let tb = ((qp.x + s.x) * r.x + (qp.y + s.y) * r.y) / rr;
                    let (lo, hi) = if ta < tb { (ta, tb) } else { (tb, ta) };
                    if hi <= eps || lo >= 1.0 - eps {
                        touch = touch || (!neighbours && hi >= -eps && lo <= 1.0 + eps);
                        continue;
                    }
                    first_cut(&mut crossed, &mut cuts);
                    if ta > eps && ta < 1.0 - eps {
                        cuts[i as usize].push(Cut { t: ta, v: sj.a });
                    }
                    if tb > eps && tb < 1.0 - eps {
                        cuts[i as usize].push(Cut { t: tb, v: sj.b });
                    }
                    let ua = -(qp.x * s.x + qp.y * s.y) / ss;
                    let ub = ((r.x - qp.x) * s.x + (r.y - qp.y) * s.y) / ss;
                    if ua > eps && ua < 1.0 - eps {
                        cuts[j as usize].push(Cut { t: ua, v: si.a });
                    }
                    if ub > eps && ub < 1.0 - eps {
                        cuts[j as usize].push(Cut { t: ub, v: si.b });
                    }
                    continue;
                }
                if neighbours {
                    continue;
                }
                // an end of one lying on the other is where they meet
                {
                    let mut met = false;
                    let mut end_on = |e: Vec2, dir: Vec2, dd: f32, seg: i32, vert: i32, crossed: &mut bool, cuts: &mut Vec<Vec<Cut>>, touch: &mut bool| {
                        let c = cross2(e, dir);
                        if c * c > line_tol2 * dd {
                            return;
                        }
                        let at = (e.x * dir.x + e.y * dir.y) / dd;
                        let slack = line_tol / dd.sqrt();
                        if at < -slack || at > 1.0 + slack {
                            return;
                        }
                        met = true;
                        if at > eps && at < 1.0 - eps {
                            first_cut(crossed, cuts);
                            cuts[seg as usize].push(Cut { t: at, v: vert });
                        } else {
                            *touch = true;
                        }
                    };
                    if rr > 0.0 {
                        end_on(qp, r, rr, i, sj.a, &mut crossed, &mut cuts, &mut touch);
                        end_on(Vec2::new(qp.x + s.x, qp.y + s.y), r, rr, i, sj.b, &mut crossed, &mut cuts, &mut touch);
                    }
                    if ss > 0.0 {
                        end_on(Vec2::new(-qp.x, -qp.y), s, ss, j, si.a, &mut crossed, &mut cuts, &mut touch);
                        end_on(Vec2::new(r.x - qp.x, r.y - qp.y), s, ss, j, si.b, &mut crossed, &mut cuts, &mut touch);
                    }
                    if met {
                        continue;
                    }
                }
                let t = cross2(qp, s) / den;
                let u = cross2(qp, r) / den;
                if t < -eps || t > 1.0 + eps || u < -eps || u > 1.0 + eps {
                    continue;
                }
                let t_in = t > eps && t < 1.0 - eps;
                let u_in = u > eps && u < 1.0 - eps;
                if !t_in && !u_in {
                    touch = true; // end on end
                    continue;
                }
                let v = verts.len() as i32;
                verts.push(Vec2::new(p.x + r.x * t, p.y + r.y * t));
                first_cut(&mut crossed, &mut cuts);
                if t_in {
                    cuts[i as usize].push(Cut { t, v });
                }
                if u_in {
                    cuts[j as usize].push(Cut { t: u, v });
                }
            }
        }
    }
    if !crossed && touch {
        first_cut(&mut crossed, &mut cuts);
    }
    if !crossed {
        return false;
    }
    // ---- points on top of one another are one vertex ----
    let mut parent: Vec<i32> = (0..verts.len() as i32).collect();
    {
        let tol = line_tol;
        let cell = tol as f64;
        #[derive(Clone, Copy)]
        struct At {
            cx: i64,
            cy: i64,
            v: i32,
        }
        let mut at: Vec<At> = verts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let fl = |x: f64| {
                    let f = x.floor();
                    if f.is_nan() || f >= 9.223_372_036_854_776e18 || f < -9.223_372_036_854_776e18 { i64::MIN } else { f as i64 }
                };
                At { cx: fl(p.x as f64 / cell), cy: fl(p.y as f64 / cell), v: i as i32 }
            })
            .collect();
        let before = |a: &At, b: &At| {
            if a.cx != b.cx { a.cx < b.cx } else { a.cy < b.cy }
        };
        sort_by(&mut at, before);
        let near = |a: i32, b: i32| {
            let (pa, pb) = (verts[a as usize], verts[b as usize]);
            (pb.x - pa.x).abs() <= tol && (pb.y - pa.y).abs() <= tol
        };
        let mut g = 0usize;
        while g < at.len() {
            let mut e = g + 1;
            while e < at.len() && at[e].cx == at[g].cx && at[e].cy == at[g].cy {
                e += 1;
            }
            for k in g + 1..e {
                let (ra, rb) = (find_root(&mut parent, at[g].v), find_root(&mut parent, at[k].v));
                if ra != rb {
                    parent[rb as usize] = ra;
                }
            }
            // half the neighbours, each pair of cells once
            for d in [(0i64, 1i64), (1, -1), (1, 0), (1, 1)] {
                let key = At { cx: at[g].cx + d.0, cy: at[g].cy + d.1, v: 0 };
                let mut h = at.partition_point(|x| before(x, &key));
                if h >= at.len() || at[h].cx != key.cx || at[h].cy != key.cy {
                    continue;
                }
                let mut one = find_root(&mut parent, at[g].v) == find_root(&mut parent, at[h].v);
                while !one && h < at.len() && at[h].cx == key.cx && at[h].cy == key.cy {
                    let mut k = g;
                    while k < e && !one {
                        if near(at[k].v, at[h].v) {
                            let (ra, rb) = (find_root(&mut parent, at[k].v), find_root(&mut parent, at[h].v));
                            if ra != rb {
                                parent[rb as usize] = ra;
                            }
                            one = true;
                        }
                        k += 1;
                    }
                    h += 1;
                }
            }
            g = e;
        }
    }
    // ---- the pieces, and which of them bound the fill ----
    #[derive(Clone, Copy)]
    struct Edge {
        from: i32,
        to: i32,
        used: bool,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for k in 0..segs.len() {
        let c = &mut cuts[k];
        sort_by(c, |x, y| x.t < y.t);
        let mut prev = find_root(&mut parent, segs[k].a);
        for m in 0..=c.len() {
            let next = find_root(&mut parent, if m < c.len() { c[m].v } else { segs[k].b });
            if next != prev {
                let (a, b) = (verts[prev as usize], verts[next as usize]);
                if a.x != b.x || a.y != b.y {
                    pieces.push(Piece { a: prev, b: next });
                }
            }
            prev = next;
        }
    }
    let mut edges: Vec<Edge> = Vec::new();
    {
        let winding = PieceWinding::new(&verts, &pieces);
        for (k, pc) in pieces.iter().enumerate() {
            let (wl, wr) = winding.sides(k);
            let (fl, fr) = (filled(wl, rule), filled(wr, rule));
            if fl != fr {
                edges.push(if fl { Edge { from: pc.a, to: pc.b, used: false } } else { Edge { from: pc.b, to: pc.a, used: false } });
            }
        }
    }
    // the same piece kept twice is one boundary
    sort_by(&mut edges, |a, b| if a.from != b.from { a.from < b.from } else { a.to < b.to });
    unique_by(&mut edges, |a, b| a.from == b.from && a.to == b.to);
    // ---- walked into contours ----
    let mut outgoing: Vec<Vec<i32>> = vec![Vec::new(); verts.len()];
    for (k, e) in edges.iter().enumerate() {
        outgoing[e.from as usize].push(k as i32);
    }
    out.clear();
    out.set_tolerance(inp.tolerance());
    out.set_touching(true);
    for k0 in 0..edges.len() {
        if edges[k0].used {
            continue;
        }
        let start = edges[k0].from;
        out.move_to(verts[start as usize]);
        let mut k = k0 as i32;
        let mut guard = 0usize;
        while guard <= edges.len() {
            edges[k as usize].used = true;
            let at = edges[k as usize].to;
            if at == start {
                break;
            }
            out.line_to(verts[at as usize]);
            // the way on that turns furthest left
            let fv = verts[edges[k as usize].from as usize];
            let din = Vec2::new(verts[at as usize].x - fv.x, verts[at as usize].y - fv.y);
            let (mut best, mut best_turn) = (-1i32, 0f32);
            for &cand in &outgoing[at as usize] {
                if edges[cand as usize].used {
                    continue;
                }
                let tv = verts[edges[cand as usize].to as usize];
                let dout = Vec2::new(tv.x - verts[at as usize].x, tv.y - verts[at as usize].y);
                let turn = cross2(din, dout).atan2(din.x * dout.x + din.y * dout.y);
                if best < 0 || turn < best_turn {
                    best = cand;
                    best_turn = turn;
                }
            }
            if best < 0 {
                break; // an open end: close here
            }
            k = best;
            guard += 1;
        }
        out.close();
    }
    true
}
