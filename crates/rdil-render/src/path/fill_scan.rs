//! The fill of closed rings cut into trapezoids (dil_path.cpp 1240..2117): scan_fill_bands()
//! a band of y at a time, sweep_fill() by a sweep down the rings that only looks at what
//! changes, and scan_fill() -- the sweep, the bands when it gives up. Filled is where the
//! rings wind positively; `out` gets three corners a triangle. MSVC's sort and heap
//! (msvc_sort) order the ties as DIL's build does.

use super::*;
use crate::msvc_sort::{pop_heap, push_heap, sort_by, unique_by};

#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    w: i32,
}

fn edges_of(rings: &[&[Vec2]], es: &mut Vec<Edge>, ys: Option<&mut Vec<f32>>) {
    let mut ys = ys;
    for r in rings {
        let n = r.len();
        if n < 3 {
            continue;
        }
        let mut i = n - 1;
        for j in 0..n {
            let (a, b) = (r[i], r[j]);
            if let Some(ys) = ys.as_deref_mut() {
                ys.push(b.y);
            }
            if a.y < b.y {
                es.push(Edge { x0: a.x, y0: a.y, x1: b.x, y1: b.y, w: -1 });
            } else if b.y < a.y {
                es.push(Edge { x0: b.x, y0: b.y, x1: a.x, y1: a.y, w: 1 });
            }
            i = j;
        }
    }
}

fn x_at(e: &Edge, y: f32) -> f32 {
    if y <= e.y0 {
        e.x0
    } else if y >= e.y1 {
        e.x1
    } else {
        e.x0 + (e.x1 - e.x0) * ((y - e.y0) / (e.y1 - e.y0))
    }
}

fn trapezoid(out: &mut Vec<Vec2>, lt: Vec2, rt: Vec2, rb: Vec2, lb: Vec2) {
    if rt.x > lt.x {
        out.extend_from_slice(&[lt, rt, rb]);
    }
    if rb.x > lb.x {
        out.extend_from_slice(&[lt, rb, lb]);
    }
}

/// A span filled since `y` (xl..xr then), going on down while the same two edges bound it.
#[derive(Clone, Copy, Debug, Default)]
struct Open {
    le: i32,
    re: i32,
    y: f32,
    xl: f32,
    xr: f32,
    kept: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cross {
    xt: f32,
    xb: f32,
    w: i32,
    e: i32,
}

/// The fill a band of y at a time.
pub(crate) fn scan_fill_bands(rings: &[&[Vec2]], out: &mut Vec<Vec2>) {
    let mut es: Vec<Edge> = Vec::new();
    let mut ys: Vec<f32> = Vec::new();
    edges_of(rings, &mut es, Some(&mut ys));
    sort_by(&mut ys, |a, b| a < b);
    unique_by(&mut ys, |a, b| a == b);
    sort_by(&mut es, |a, b| a.y0 < b.y0);
    let mut active: Vec<i32> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut begun: Vec<Open> = Vec::new();
    let mut open_at = vec![0i32; es.len()];
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    let mut xs: Vec<Cross> = Vec::new();
    let close = |s: &Open, y: f32, out: &mut Vec<Vec2>, open_at: &mut [i32]| {
        if y > s.y {
            let (re, le) = (&es[s.re as usize], &es[s.le as usize]);
            trapezoid(out, Vec2::new(s.xl, s.y), Vec2::new(s.xr, s.y), Vec2::new(x_at(re, y), y), Vec2::new(x_at(le, y), y));
        }
        open_at[s.le as usize] = 0;
    };
    let mut next = 0usize;
    let nys = ys.len();
    for k in 0..nys.saturating_sub(1) {
        let (y0, y1) = (ys[k], ys[k + 1]);
        active.retain(|&i| es[i as usize].y1 > y0);
        while next < es.len() && es[next].y0 <= y0 {
            if es[next].y1 > y0 {
                active.push(next as i32);
            }
            next += 1;
        }
        if active.len() < 2 {
            for s in &open {
                close(s, y0, out, &mut open_at);
            }
            open.clear();
            continue;
        }
        pieces.clear();
        pieces.push((y0, y1));
        let mut cuts: i32 = 0;
        let mut whole = true;
        while let Some((p0, p1)) = pieces.pop() {
            xs.clear();
            for &i in &active {
                let e = &es[i as usize];
                let h = e.y1 - e.y0;
                let xt = if p0 <= e.y0 { e.x0 } else { e.x0 + (e.x1 - e.x0) * ((p0 - e.y0) / h) };
                let xb = if p1 >= e.y1 { e.x1 } else { e.x0 + (e.x1 - e.x0) * ((p1 - e.y0) / h) };
                xs.push(Cross { xt, xb, w: e.w, e: i });
            }
            sort_by(&mut xs, |a, b| {
                let (ma, mb) = (a.xt + a.xb, b.xt + b.xb);
                if ma != mb { ma < mb } else { a.xt < b.xt }
            });
            if cuts < (active.len() * active.len()) as i32 {
                let tol = 0.0005f32;
                let mut at = p0;
                for i in 0..xs.len().saturating_sub(1) {
                    let top = xs[i + 1].xt - xs[i].xt;
                    let bottom = xs[i + 1].xb - xs[i].xb;
                    if (top < -tol && bottom > 0.0) || (bottom < -tol && top > 0.0) {
                        let ym = p0 + (p1 - p0) * (top / (top - bottom));
                        if ym > p0 && ym < p1 {
                            at = ym;
                            break;
                        }
                    }
                }
                if at > p0 {
                    cuts += 1;
                    if whole {
                        for s in &open {
                            close(s, y0, out, &mut open_at);
                        }
                        open.clear();
                    }
                    whole = false;
                    pieces.push((at, p1));
                    pieces.push((p0, at));
                    continue;
                }
            }
            let mut w = 0;
            let mut left = Cross::default();
            begun.clear();
            for x in &xs {
                let was = w;
                w += x.w;
                if was <= 0 && w > 0 {
                    left = *x;
                } else if was > 0 && w <= 0 {
                    if !whole {
                        trapezoid(out, Vec2::new(left.xt, p0), Vec2::new(x.xt, p0), Vec2::new(x.xb, p1), Vec2::new(left.xb, p1));
                        continue;
                    }
                    // a span above between the same two edges goes on
                    let at = open_at[left.e as usize];
                    if at > 0 && open[at as usize - 1].re == x.e && !open[at as usize - 1].kept {
                        open[at as usize - 1].kept = true;
                    } else {
                        begun.push(Open { le: left.e, re: x.e, y: p0, xl: left.xt, xr: x.xt, kept: false });
                    }
                }
            }
            if whole {
                let mut keep = 0;
                for i in 0..open.len() {
                    if !open[i].kept {
                        let s = open[i];
                        close(&s, y0, out, &mut open_at);
                        continue;
                    }
                    open[i].kept = false;
                    open[keep] = open[i];
                    keep += 1;
                }
                open.truncate(keep);
                open.extend_from_slice(&begun);
                for (i, s) in open.iter().enumerate() {
                    open_at[s.le as usize] = i as i32 + 1;
                }
            }
        }
    }
    if let Some(&last) = ys.last() {
        for s in &open {
            close(s, last, out, &mut open_at);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Span {
    le: i32,
    re: i32,
    y: f32,
    xl: f32,
    xr: f32,
    keep: bool,
    live: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct SweepCross {
    y: f32,
    a: i32,
    b: i32,
}

/// The heap's order: Cross::operator< is `y > o.y`, the lowest y first.
fn cross_less(l: &SweepCross, r: &SweepCross) -> bool {
    l.y > r.y
}

/// Where along the row something happens: an edge that ends or one of two that cross, at
/// `at`; or `come`, an edge that starts and goes in before the one at `at`.
#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    at: i32,
    come: i32,
    w: i32,
}

struct Sweep<'o> {
    es: Vec<Edge>,
    row: Vec<i32>,
    spans: Vec<Span>,
    free_spans: Vec<i32>,
    heap: Vec<SweepCross>,
    span_left: Vec<i32>,
    span_right: Vec<i32>,
    due_with: Vec<i32>,
    due_y: Vec<f32>,
    wind_left: Vec<i32>,
    in_reach: Vec<i32>,
    going: Vec<i32>,
    olds: Vec<i32>,
    spots: Vec<Spot>,
    budget: i64,
    step: i32,
    pass: i32,
    out: &'o mut Vec<Vec2>,
}

impl Sweep<'_> {
    fn x_at(&self, i: i32, y: f32) -> f32 {
        x_at(&self.es[i as usize], y)
    }

    fn close(&mut self, si: i32, y: f32) {
        let s = self.spans[si as usize];
        if !s.live {
            return;
        }
        if y > s.y {
            let (rb, lb) = (self.x_at(s.re, y), self.x_at(s.le, y));
            trapezoid(self.out, Vec2::new(s.xl, s.y), Vec2::new(s.xr, s.y), Vec2::new(rb, y), Vec2::new(lb, y));
        }
        if self.span_left[s.le as usize] == si {
            self.span_left[s.le as usize] = -1;
        }
        if self.span_right[s.re as usize] == si {
            self.span_right[s.re as usize] = -1;
        }
        self.spans[si as usize].live = false;
        self.free_spans.push(si);
    }

    /// An edge's place in the row, or -1: near where its x at `y` falls.
    fn place_of(&self, e: i32, y: f32) -> i32 {
        let x = self.x_at(e, y);
        let (mut a, mut b) = (0i32, self.row.len() as i32);
        while a < b {
            let m = (a + b) / 2;
            if self.x_at(self.row[m as usize], y) < x {
                a = m + 1;
            } else {
                b = m;
            }
        }
        for d in 0..32 {
            if a + d < self.row.len() as i32 && self.row[(a + d) as usize] == e {
                return a + d;
            }
            if a - d > 0 && self.row[(a - d - 1) as usize] == e {
                return a - d - 1;
            }
        }
        self.row.iter().position(|&r| r == e).map_or(-1, |p| p as i32)
    }

    /// Asked for once: a crossing of `a` and `b` at `at`.
    fn push(&mut self, y: f32, at: f32, a: i32, b: i32) {
        if self.due_with[a as usize] == b && self.due_y[a as usize] > y && self.due_y[a as usize] <= at {
            return;
        }
        self.due_with[a as usize] = b;
        self.due_y[a as usize] = at;
        self.heap.push(SweepCross { y: at, a, b });
        push_heap(&mut self.heap, cross_less);
        self.budget -= 1;
    }

    /// The edges of the spots in [from, to) that end go from the row between `at_lo` and
    /// `end`, those that start come in at `at_lo`; what was bound by one that ended is
    /// noted. How many more edges the stretch has.
    fn change(&mut self, from: usize, to: usize, at_lo: i32, end: i32) -> i32 {
        let mut kept = at_lo;
        for i in at_lo..end {
            let e = self.row[i as usize];
            if self.going[e as usize] != self.pass {
                self.row[kept as usize] = e;
                kept += 1;
                continue;
            }
            self.in_reach[e as usize] = self.step;
            if self.span_left[e as usize] >= 0 {
                self.olds.push(self.span_left[e as usize]);
            }
            if self.span_right[e as usize] >= 0 {
                self.olds.push(self.span_right[e as usize]);
            }
        }
        let mut more = kept - end;
        self.row.drain(kept as usize..end as usize);
        for k in from..to {
            if self.spots[k].come >= 0 {
                self.row.insert(at_lo as usize, self.spots[k].come);
                more += 1;
            }
        }
        more
    }

    /// The spots further left whose stretches reach this one's left end join it.
    fn take_left(&mut self, spot_from: &mut usize, net: &mut i32, lo: &mut i32, hi: &mut i32, mut changed_from: i32) -> bool {
        let mut any = false;
        while *spot_from > 0 && (*net != 0 || self.spots[*spot_from - 1].at + 1 >= *lo - 1) {
            let was_from = *spot_from;
            *spot_from -= 1;
            *net += self.spots[*spot_from].w;
            while *spot_from > 0 && self.spots[*spot_from - 1].at == self.spots[*spot_from].at {
                *spot_from -= 1;
                *net += self.spots[*spot_from].w;
            }
            let mut new_lo = self.spots[*spot_from].at - 1;
            new_lo = if new_lo < 0 { 0 } else { new_lo };
            *lo = if new_lo < *lo { new_lo } else { *lo };
            if changed_from >= 0 {
                *hi += self.change(*spot_from, was_from, *lo, changed_from);
                changed_from = *lo;
            }
            any = true;
        }
        any
    }
}

/// The same fill by a sweep down the rings. False when it gave up, `out` as it found it.
pub(crate) fn sweep_fill(rings: &[&[Vec2]], out: &mut Vec<Vec2>) -> bool {
    let mut es: Vec<Edge> = Vec::new();
    edges_of(rings, &mut es, None);
    let e_n = es.len() as i32;
    if e_n < 2 {
        return true;
    }
    let out_was = out.len();
    let eu = e_n as usize;
    let mut by_start: Vec<i32> = (0..e_n).collect();
    let mut by_end: Vec<i32> = (0..e_n).collect();
    sort_by(&mut by_start, |&a, &b| es[a as usize].y0 < es[b as usize].y0);
    sort_by(&mut by_end, |&a, &b| es[a as usize].y1 < es[b as usize].y1);
    // half a thousandth of a pixel, or two of the steps the furthest numbers go in
    let mut reach = 0f32;
    for e in &es {
        reach = reach.max(e.x0.abs().max(e.x1.abs()).max(e.y0.abs().max(e.y1.abs())));
    }
    let sliver = 0.0005f32.max(reach * 2.4e-7);
    let far = 3.0e38f32;
    let mut s = Sweep {
        es,
        row: Vec::new(),
        spans: Vec::new(),
        free_spans: Vec::new(),
        heap: Vec::new(),
        span_left: vec![-1; eu],
        span_right: vec![-1; eu],
        due_with: vec![-1; eu],
        due_y: vec![0.0; eu],
        wind_left: vec![0; eu],
        in_reach: vec![-1; eu],
        going: vec![-1; eu],
        olds: Vec::new(),
        spots: Vec::new(),
        budget: 4 * e_n as i64 * e_n as i64 + 4096,
        step: 0,
        pass: 0,
        out,
    };
    let give_up = |s: &mut Sweep| {
        s.out.truncate(out_was);
        false
    };
    let mut gone: Vec<i32> = Vec::new();
    let mut come: Vec<i32> = Vec::new();
    let mut keys: Vec<f32> = Vec::new();
    let mut pairs: Vec<i32> = Vec::new();
    let (mut si, mut ei) = (0usize, 0usize);
    while ei < eu {
        let mut y = s.es[by_end[ei] as usize].y1;
        if si < eu && s.es[by_start[si] as usize].y0 < y {
            y = s.es[by_start[si] as usize].y0;
        }
        if let Some(h) = s.heap.first()
            && h.y < y
        {
            y = h.y;
        }
        // ---- what happens at y, and where along the row ----
        gone.clear();
        come.clear();
        s.spots.clear();
        s.pass += 1;
        while ei < eu && s.es[by_end[ei] as usize].y1 <= y {
            gone.push(by_end[ei]);
            ei += 1;
        }
        while si < eu && s.es[by_start[si] as usize].y0 <= y {
            come.push(by_start[si]);
            si += 1;
        }
        while let Some(&c) = s.heap.first() {
            if !(c.y <= y) {
                break;
            }
            pop_heap(&mut s.heap, cross_less);
            s.heap.pop();
            // only while the two are still side by side
            let (ea, eb) = (s.es[c.a as usize], s.es[c.b as usize]);
            let here = ea.y1 > y && ea.y0 < y && eb.y1 > y && eb.y0 < y;
            let pa = if here { s.place_of(c.a, y) } else { -1 };
            let pb = if here { s.place_of(c.b, y) } else { -1 };
            if pa >= 0 && pb >= 0 && (pa - pb == 1 || pb - pa == 1) {
                s.spots.push(Spot { at: pa, come: -1, w: 0 });
                s.spots.push(Spot { at: pb, come: -1, w: 0 });
            } else if s.due_with[c.a as usize] == c.b {
                s.due_with[c.a as usize] = -1;
            }
        }
        for &e in &gone {
            let at = s.place_of(e, y);
            if at < 0 {
                continue; // never in the row
            }
            s.going[e as usize] = s.pass;
            s.spots.push(Spot { at, come: -1, w: -s.es[e as usize].w });
        }
        for &e in &come {
            let x = s.es[e as usize].x0;
            let (mut a, mut b) = (0i32, s.row.len() as i32);
            while a < b {
                let m = (a + b) / 2;
                if s.x_at(s.row[m as usize], y) < x {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            s.spots.push(Spot { at: a, come: e, w: s.es[e as usize].w });
        }
        if s.spots.is_empty() {
            continue;
        }
        sort_by(&mut s.spots, |l, r| l.at < r.at);
        // the next height anything happens at
        let mut next = far;
        if ei < eu {
            next = s.es[by_end[ei] as usize].y1;
        }
        if si < eu && s.es[by_start[si] as usize].y0 < next {
            next = s.es[by_start[si] as usize].y0;
        }
        if let Some(h) = s.heap.first()
            && h.y < next
        {
            next = h.y;
        }
        // from the right, so the places further left stay where the spots say
        let mut spot_end = s.spots.len();
        while spot_end > 0 {
            let mut spot_from = spot_end - 1;
            let mut lo = s.spots[spot_from].at - 1;
            let mut hi = s.spots[spot_end - 1].at + 1;
            let mut net = s.spots[spot_from].w;
            lo = if lo < 0 { 0 } else { lo };
            s.take_left(&mut spot_from, &mut net, &mut lo, &mut hi, -1);
            hi = if hi > s.row.len() as i32 - 1 { s.row.len() as i32 - 1 } else { hi };
            // edges exactly where the outermost of these stand go with them
            let mut more = true;
            while more {
                more = false;
                while lo > 0 && lo < s.row.len() as i32 && s.x_at(s.row[lo as usize], y) - s.x_at(s.row[lo as usize - 1], y) <= 0.0 {
                    lo -= 1;
                    more = true;
                }
                more = s.take_left(&mut spot_from, &mut net, &mut lo, &mut hi, -1) || more;
            }
            while hi >= 0 && hi + 1 < s.row.len() as i32 && s.x_at(s.row[hi as usize + 1], y) - s.x_at(s.row[hi as usize], y) <= 0.0 {
                hi += 1;
            }
            let spot_to = spot_end;
            spot_end = spot_from;
            s.olds.clear();
            s.step += 1;
            let end = if hi + 1 < s.row.len() as i32 { hi + 1 } else { s.row.len() as i32 };
            hi += s.change(spot_from, spot_to, lo, end);
            if s.row.is_empty() {
                let olds = std::mem::take(&mut s.olds);
                for &sp in &olds {
                    s.close(sp, y);
                }
                s.olds = olds;
                continue;
            }
            if next >= far {
                return give_up(&mut s); // edges in the row and nothing to end them
            }
            // ---- the order from here to the next height ----
            let mut tries = 0i32;
            loop {
                if s.budget < 0 || tries > 8 * s.row.len() as i32 + 256 {
                    return give_up(&mut s);
                }
                tries += 1;
                let probe = y + (next - y) * 0.5;
                if lo <= hi {
                    keys.clear();
                    for i in lo..=hi {
                        keys.push(s.x_at(s.row[i as usize], probe));
                    }
                    for i in lo + 1..=hi {
                        // nearly in order already
                        let k = keys[(i - lo) as usize];
                        let e = s.row[i as usize];
                        let mut j = i;
                        while j > lo && keys[(j - 1 - lo) as usize] > k {
                            keys[(j - lo) as usize] = keys[(j - 1 - lo) as usize];
                            s.row[j as usize] = s.row[j as usize - 1];
                            j -= 1;
                        }
                        keys[(j - lo) as usize] = k;
                        s.row[j as usize] = e;
                    }
                }
                let mut again = false;
                let mut i = if lo > 0 { lo - 1 } else { 0 };
                while i <= hi && i + 1 < s.row.len() as i32 {
                    let (a, b) = (s.row[i as usize], s.row[i as usize + 1]);
                    let gp = s.x_at(b, probe) - s.x_at(a, probe);
                    if gp < -sliver {
                        if i < lo {
                            let was_lo = lo;
                            lo = i;
                            s.take_left(&mut spot_from, &mut net, &mut lo, &mut hi, was_lo);
                        } else if i + 1 > hi {
                            hi = i + 1;
                        }
                        again = true;
                        break;
                    }
                    let gy = s.x_at(b, y) - s.x_at(a, y);
                    if gy < -sliver {
                        // the other way round at y: they change places before the probe
                        let mut at = y + (probe - y) * (gy / (gy - if gp > 0.0 { gp } else { 0.0 }));
                        if !(at > y) {
                            at = y.next_up();
                        }
                        if at < next {
                            s.push(y, at, a, b);
                            let top = s.heap[0].y;
                            next = if top < at { top } else { at };
                            again = true;
                            break;
                        }
                        i += 1;
                        continue;
                    }
                    let ye = if s.es[a as usize].y1 < s.es[b as usize].y1 { s.es[a as usize].y1 } else { s.es[b as usize].y1 };
                    if ye > probe {
                        let ge = s.x_at(b, ye) - s.x_at(a, ye);
                        if ge < -sliver {
                            let g0 = if gp > 0.0 { gp } else { 0.0 };
                            let mut at = probe + (ye - probe) * (g0 / (g0 - ge));
                            if !(at > y) {
                                at = y.next_up();
                            }
                            s.push(y, at, a, b);
                        }
                    }
                    i += 1;
                }
                if !again {
                    break;
                }
            }
            spot_end = spot_from;
            // ---- the spans across the reach ----
            let before = if lo > 0 {
                let e = s.row[lo as usize - 1];
                s.wind_left[e as usize] + s.es[e as usize].w
            } else {
                0
            };
            for i in lo..=hi {
                let e = s.row[i as usize];
                s.in_reach[e as usize] = s.step;
                if s.span_left[e as usize] >= 0 {
                    s.olds.push(s.span_left[e as usize]);
                }
                if s.span_right[e as usize] >= 0 {
                    s.olds.push(s.span_right[e as usize]);
                }
            }
            let (mut le_out, mut re_out) = (-1i32, -1i32);
            for k in 0..s.olds.len() {
                let sp = s.olds[k] as usize;
                s.spans[sp].keep = false;
                let o = s.spans[sp];
                if !o.live {
                    continue;
                }
                if s.in_reach[o.le as usize] != s.step {
                    le_out = o.le;
                }
                if s.in_reach[o.re as usize] != s.step {
                    re_out = o.re;
                }
            }
            pairs.clear();
            let mut w = before;
            let mut left = if before > 0 { -2 } else { -1 };
            for i in lo..=hi {
                let e = s.row[i as usize];
                let was = w;
                s.wind_left[e as usize] = was;
                w += s.es[e as usize].w;
                if was <= 0 && w > 0 {
                    left = e;
                } else if was > 0 && w <= 0 {
                    pairs.push(left);
                    pairs.push(e);
                    left = -1;
                }
            }
            if w > 0 {
                pairs.push(left);
                pairs.push(-2);
            }
            if s.olds.is_empty() && pairs.len() == 2 && pairs[0] == -2 && pairs[1] == -2 {
                continue;
            }
            if (before > 0 && le_out < 0) || (w > 0 && re_out < 0) {
                if before <= 0 {
                    return give_up(&mut s);
                }
                let mut i = lo - 1;
                while i > 0 && s.wind_left[s.row[i as usize] as usize] > 0 {
                    i -= 1;
                }
                let over = if i >= 0 { s.span_left[s.row[i as usize] as usize] } else { -1 };
                if over < 0 {
                    return give_up(&mut s);
                }
                s.spans[over as usize].keep = false;
                s.olds.push(over);
                if le_out < 0 {
                    le_out = s.spans[over as usize].le;
                }
                if re_out < 0 {
                    re_out = s.spans[over as usize].re;
                }
            }
            let mut k = 0;
            while k + 1 < pairs.len() {
                if pairs[k] == -2 {
                    pairs[k] = le_out;
                }
                if pairs[k + 1] == -2 {
                    pairs[k + 1] = re_out;
                }
                if pairs[k] < 0 || pairs[k + 1] < 0 {
                    return give_up(&mut s);
                }
                // the same two edges as before: it goes on
                let was = s.span_left[pairs[k] as usize];
                if was >= 0 && s.spans[was as usize].live && s.spans[was as usize].re == pairs[k + 1] {
                    s.spans[was as usize].keep = true;
                    pairs[k] = -1;
                }
                k += 2;
            }
            let olds = std::mem::take(&mut s.olds);
            for &sp in &olds {
                if !s.spans[sp as usize].keep {
                    s.close(sp, y);
                }
            }
            s.olds = olds;
            let mut k = 0;
            while k + 1 < pairs.len() {
                if pairs[k] < 0 {
                    k += 2;
                    continue;
                }
                let (l, r) = (pairs[k], pairs[k + 1]);
                let n = match s.free_spans.pop() {
                    Some(n) => n,
                    None => {
                        s.spans.push(Span::default());
                        s.spans.len() as i32 - 1
                    }
                };
                s.spans[n as usize] = Span { le: l, re: r, y, xl: s.x_at(l, y), xr: s.x_at(r, y), keep: true, live: true };
                s.span_left[l as usize] = n;
                s.span_right[r as usize] = n;
                k += 2;
            }
        }
    }
    true
}

/// The fill of closed rings: by the sweep, and by bands if the sweep gives up. Down the
/// screen, or across it where a level line meets more edges than an upright one -- the
/// same sweep with x and y changed over, each ring backwards to wind as it did.
pub(crate) fn scan_fill(rings: &[&[Vec2]], out: &mut Vec<Vec2>) {
    let (mut sum_w, mut sum_h) = (0f64, 0f64);
    let (mut lo, mut hi) = (Vec2::default(), Vec2::default());
    let mut any = false;
    for r in rings {
        let n = r.len();
        if n < 3 {
            continue;
        }
        let mut i = n - 1;
        for j in 0..n {
            let (a, b) = (r[i], r[j]);
            sum_w += (b.x as f64 - a.x as f64).abs();
            sum_h += (b.y as f64 - a.y as f64).abs();
            if !any {
                lo = a;
                hi = a;
            }
            any = true;
            lo.x = if a.x < lo.x { a.x } else { lo.x };
            lo.y = if a.y < lo.y { a.y } else { lo.y };
            hi.x = if a.x > hi.x { a.x } else { hi.x };
            hi.y = if a.y > hi.y { a.y } else { hi.y };
            i = j;
        }
    }
    let w = hi.x as f64 - lo.x as f64;
    let h = hi.y as f64 - lo.y as f64;
    let across = any && w > 0.0 && h > 0.0 && sum_h / h > 16.0 && sum_w / w * 2.0 < sum_h / h;
    if !across {
        if !sweep_fill(rings, out) {
            scan_fill_bands(rings, out);
        }
        return;
    }
    let turned: Vec<Vec<Vec2>> = rings.iter().map(|r| r.iter().rev().map(|p| Vec2::new(p.y, p.x)).collect()).collect();
    let turned_rings: Vec<&[Vec2]> = turned.iter().map(|r| r.as_slice()).collect();
    let was = out.len();
    if !sweep_fill(&turned_rings, out) {
        scan_fill_bands(&turned_rings, out);
    }
    // back the way it lies, each triangle wound as the sweep winds them
    let mut k = was;
    while k + 2 < out.len() {
        let (a, b, c) = (out[k], out[k + 1], out[k + 2]);
        out[k] = Vec2::new(a.y, a.x);
        out[k + 1] = Vec2::new(c.y, c.x);
        out[k + 2] = Vec2::new(b.y, b.x);
        k += 3;
    }
}

/// Whether segment (h, o) properly crosses an edge of the closed ring `r`, leaving out
/// the edges that meet at r[skip] (usize::MAX for none).
pub(crate) fn crosses_ring(h: Vec2, o: Vec2, r: &[Vec2], skip: usize) -> bool {
    let n = r.len();
    if n == 0 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        if i == skip || j == skip {
            j = i;
            continue;
        }
        let (a, b) = (r[j], r[i]);
        let (d1, d2) = (super::fill::tri_area2(h, o, a), super::fill::tri_area2(h, o, b));
        let (d3, d4) = (super::fill::tri_area2(a, b, h), super::fill::tri_area2(a, b, o));
        if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) {
            return true;
        }
        j = i;
    }
    false
}

/// Cuts a hole into the ring around it, through a bridge from the hole's rightmost point
/// to the nearest outer point it can see past the outer ring, the hole and `pending`.
pub(crate) fn bridge_hole(outer: &mut Vec<Vec2>, hole: &[Vec2], pending: &[&[Vec2]]) {
    if hole.len() < 3 || outer.len() < 3 {
        return;
    }
    let mut hi = 0usize;
    for i in 1..hole.len() {
        if hole[i].x > hole[hi].x {
            hi = i;
        }
    }
    let h = hole[hi];
    let mut order: Vec<(f32, usize)> = outer
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let (dx, dy) = (p.x - h.x, p.y - h.y);
            (dx * dx + dy * dy, i)
        })
        .collect();
    // std::pair's operator<
    sort_by(&mut order, |a, b| a.0 < b.0 || (!(b.0 < a.0) && a.1 < b.1));
    let mut pick = order.first().map_or(0, |o| o.1);
    for cand in &order {
        let o = outer[cand.1];
        let mut blocked = crosses_ring(h, o, outer, cand.1) || crosses_ring(h, o, hole, hi);
        let mut k = 0;
        while k < pending.len() && !blocked {
            blocked = crosses_ring(h, o, pending[k], usize::MAX);
            k += 1;
        }
        if !blocked {
            pick = cand.1;
            break;
        }
    }
    let mut merged = Vec::with_capacity(outer.len() + hole.len() + 2);
    merged.extend_from_slice(&outer[..=pick]);
    for k in 0..hole.len() {
        merged.push(hole[(hi + k) % hole.len()]);
    }
    merged.push(h);
    merged.extend_from_slice(&outer[pick..]);
    *outer = merged;
}

/// Whether two edges of these closed rings cross where neither has a point: edges filed
/// into bands of y, each band sorted on left ends (MSVC's sort: the ties decide which pairs
/// are tried).
pub(crate) fn rings_cross(rings: &[&[Vec2]]) -> bool {
    #[derive(Clone, Copy)]
    struct Seg {
        a: Vec2,
        b: Vec2,
        lo: f32,
        hi: f32,
        first: i32,
    }
    let mut segs: Vec<Seg> = Vec::new();
    let (mut y_lo, mut y_hi) = (1e30f32, -1e30f32);
    for r in rings {
        let n = r.len();
        if n < 3 {
            continue;
        }
        let mut i = n - 1;
        for j in 0..n {
            let (a, b) = (r[i], r[j]);
            segs.push(Seg { a, b, lo: if a.x < b.x { a.x } else { b.x }, hi: if a.x < b.x { b.x } else { a.x }, first: 0 });
            y_lo = y_lo.min(a.y.min(b.y));
            y_hi = y_hi.max(a.y.max(b.y));
            i = j;
        }
    }
    if segs.len() < 4 {
        return false;
    }
    let mut bands = f2i((segs.len() as f32).sqrt()).clamp(1, 256);
    let step = (y_hi - y_lo) / bands as f32;
    if !(step > 0.0) {
        bands = 1;
    }
    let band_of = |y: f32| {
        if bands == 1 {
            return 0;
        }
        f2i((y - y_lo) / step).clamp(0, bands - 1)
    };
    let mut start = vec![0i32; bands as usize + 1];
    for sg in segs.iter_mut() {
        let (k0, k1) = (band_of(sg.a.y.min(sg.b.y)), band_of(sg.a.y.max(sg.b.y)));
        sg.first = k0;
        for k in k0..=k1 {
            start[k as usize + 1] += 1;
        }
    }
    for k in 0..bands as usize {
        start[k + 1] += start[k];
    }
    let mut order = vec![0i32; start[bands as usize] as usize];
    let mut fill: Vec<i32> = start[..bands as usize].to_vec();
    for (i, sg) in segs.iter().enumerate() {
        let k1 = band_of(sg.a.y.max(sg.b.y));
        for k in sg.first..=k1 {
            order[fill[k as usize] as usize] = i as i32;
            fill[k as usize] += 1;
        }
    }
    let side = |a: Vec2, b: Vec2, q: Vec2| (b.x - a.x) as f64 * (q.y - a.y) as f64 - (q.x - a.x) as f64 * (b.y - a.y) as f64;
    for k in 0..bands {
        let (lo, hi) = (start[k as usize] as usize, start[k as usize + 1] as usize);
        sort_by(&mut order[lo..hi], |&x, &y| segs[x as usize].lo < segs[y as usize].lo);
        for i in lo..hi {
            let sg = segs[order[i] as usize];
            let (s_lo, s_hi) = if sg.a.y < sg.b.y { (sg.a.y, sg.b.y) } else { (sg.b.y, sg.a.y) };
            let mut j = i + 1;
            while j < hi && segs[order[j] as usize].lo < sg.hi {
                let t = segs[order[j] as usize];
                j += 1;
                if sg.first.max(t.first) != k {
                    continue; // met in an earlier band
                }
                if (t.a.y < s_lo && t.b.y < s_lo) || (t.a.y > s_hi && t.b.y > s_hi) {
                    continue;
                }
                let (d0, d1) = (side(sg.a, sg.b, t.a), side(sg.a, sg.b, t.b));
                if !((d0 > 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 > 0.0)) {
                    continue;
                }
                let (d2, d3) = (side(t.a, t.b, sg.a), side(t.a, t.b, sg.b));
                if (d2 > 0.0 && d3 < 0.0) || (d2 < 0.0 && d3 > 0.0) {
                    return true;
                }
            }
        }
    }
    false
}
