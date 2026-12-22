//! Whether a point is inside a path's fill (dil_path_hit.cpp): Shape.FillContains,
//! Context2D's isPointInPath().

use super::*;

/// Whether `q` is inside the fill of `p` under `rule`, every contour taken as closed.
pub fn path_fill_contains(p: &Path, q: Vec2, rule: FillRule) -> bool {
    let (mut w, mut crossings) = (0i32, 0i32);
    for ci in 0..p.contour_count() {
        let pts = p.contour(ci);
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let mut i = n - 1;
        for j in 0..n {
            let (a, b) = (pts[i], pts[j]);
            let c = (b.x - a.x) * (q.y - a.y) - (q.x - a.x) * (b.y - a.y);
            if a.y <= q.y {
                if b.y > q.y && c > 0.0 {
                    w += 1;
                    crossings += 1;
                }
            } else if b.y <= q.y && c < 0.0 {
                w -= 1;
                crossings += 1;
            }
            i = j;
        }
    }
    if rule == FillRule::Winding { w != 0 } else { (crossings & 1) != 0 }
}
