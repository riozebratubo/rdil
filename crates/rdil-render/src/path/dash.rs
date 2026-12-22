//! Dashed strokes (dil_path_dash.cpp): a path cut into the runs a dash pattern
//! draws, as open contours, before stroking.

use super::*;

/// A run of nothing: a contour a hair long the way the path was going.
const DOT: f32 = 0.001;
/// Periods of the pattern a path may span before it is drawn solid (the reference's
/// limit).
const REPETITION_LIMIT: f32 = 10000.0;

fn append_run(out: &mut Path, run: &[Vec2]) {
    let Some(&first) = run.first() else { return };
    out.move_to(first);
    for &p in &run[1..] {
        out.line_to(p);
    }
}

/// Cuts every contour of `inp` into the runs `pattern` (on, off, ... lengths) draws,
/// starting `offset` into it, as open contours in `out` (cleared first).
pub fn dash_path(inp: &Path, pattern: &[f32], offset: f32, out: &mut Path) {
    out.clear();
    out.set_tolerance(inp.tolerance());
    if pattern.is_empty() {
        return;
    }
    // an odd-length pattern repeats twice over
    let count = pattern.len();
    let mut pat = [0f32; 64];
    let mut n = 0usize;
    let mut total = 0f32;
    for _ in 0..if count & 1 != 0 { 2 } else { 1 } {
        for &p in pattern {
            if n >= 64 {
                break;
            }
            let v = if p > 0.0 { p } else { 0.0 };
            pat[n] = v;
            n += 1;
            total += v;
        }
    }
    if n & 1 != 0 {
        n -= 1;
        total -= pat[n]; // cut short at 64, it still alternates
    }
    if !(total > 0.0) || n < 2 {
        return;
    }
    // a pattern far too fine for the path is drawn solid
    {
        let (mut x0, mut y0, mut x1, mut y1) = (0f32, 0f32, 0f32, 0f32);
        let mut any = false;
        for ci in 0..inp.contour_count() {
            for q in inp.contour(ci) {
                x0 = if any { x0.min(q.x) } else { q.x };
                y0 = if any { y0.min(q.y) } else { q.y };
                x1 = if any { x1.max(q.x) } else { q.x };
                y1 = if any { y1.max(q.y) } else { q.y };
                any = true;
            }
        }
        let extent = (x1 - x0).max(y1 - y0);
        if !(extent / total <= REPETITION_LIMIT) {
            *out = inp.clone();
            return;
        }
    }
    let mut runs: Vec<Vec<Vec2>> = Vec::new();
    let mut used: usize;
    let new_run = |runs: &mut Vec<Vec<Vec2>>, used: &mut usize, p: Vec2| {
        if *used == runs.len() {
            runs.push(Vec::new());
        }
        runs[*used].clear();
        runs[*used].push(p);
        *used += 1;
    };
    for ci in 0..inp.contour_count() {
        let pts = inp.contour(ci);
        let np = pts.len();
        let closed = inp.contour_closed(ci);
        if np < 2 {
            continue;
        }
        // each contour starts the pattern again, at the offset
        let mut pi = 0usize;
        let mut left = pat[0];
        let mut skip = offset % total;
        if skip < 0.0 {
            skip += total;
        }
        while skip > 0.0 {
            if skip < left {
                left -= skip;
                break;
            }
            skip -= left;
            pi = (pi + 1) % n;
            left = pat[pi];
        }
        used = 0;
        let mut drawing = (pi & 1) == 0;
        let start_on = drawing;
        let mut last_dir = Vec2::new(1.0, 0.0);
        if drawing {
            new_run(&mut runs, &mut used, pts[0]);
        }
        let segs = if closed { np } else { np - 1 };
        for s in 0..segs {
            let (a, b) = (pts[s], pts[(s + 1) % np]);
            let d = Vec2::new(b.x - a.x, b.y - a.y);
            let l = (d.x * d.x + d.y * d.y).sqrt();
            if !(l > SAME_POINT) {
                continue;
            }
            let u = Vec2::new(d.x / l, d.y / l);
            last_dir = u;
            let mut t = 0f32;
            loop {
                // an entry ending exactly at the segment's end is carried into the next
                if left >= l - t {
                    left -= l - t;
                    if drawing {
                        runs[used - 1].push(b);
                    }
                    break;
                }
                t += left;
                let at = Vec2::new(a.x + u.x * t, a.y + u.y * t);
                if drawing {
                    let r = &mut runs[used - 1];
                    let p0 = r[r.len() - 1];
                    if r.len() == 1 && (p0.x - at.x).abs() < 1e-6 && (p0.y - at.y).abs() < 1e-6 {
                        r.push(Vec2::new(at.x + u.x * DOT, at.y + u.y * DOT));
                    } else {
                        r.push(at);
                    }
                } else {
                    new_run(&mut runs, &mut used, at);
                }
                drawing = !drawing;
                pi = (pi + 1) % n;
                left = pat[pi];
            }
        }
        // a gap ending where an open contour does, before a dash of no length: a dot there
        if !closed && !drawing && left <= 0.0 && pat[(pi + 1) % n] <= 0.0 {
            new_run(&mut runs, &mut used, pts[np - 1]);
            runs[used - 1].push(Vec2::new(pts[np - 1].x + last_dir.x * DOT, pts[np - 1].y + last_dir.y * DOT));
        }
        // a dash still open of a single point is a dot
        if drawing && used > 0 && runs[used - 1].len() == 1 {
            let p = runs[used - 1][0];
            runs[used - 1].push(Vec2::new(p.x + last_dir.x * DOT, p.y + last_dir.y * DOT));
        }
        // a closed contour drawn the whole way round is the contour, closed
        if closed && start_on && drawing && used == 1 && left > 0.0 && runs[0].len() >= np {
            append_run(out, &runs[0]);
            out.close();
            continue;
        }
        // ending inside a dash that it began inside: one dash through the closing point
        let mut from = 0;
        if closed && start_on && drawing && used >= 2 {
            let head: Vec<Vec2> = runs[0][1..].to_vec();
            runs[used - 1].extend_from_slice(&head);
            from = 1;
        }
        for run in &runs[from..used] {
            append_run(out, run);
        }
    }
}
