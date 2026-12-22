//! The points Material 3 Expressive's progress pieces are drawn from (dil_expressive.h): a
//! wave along a line or round a circle, and the seven shapes the LoadingIndicator morphs
//! through.
//!
//! Only a screen that draws one of them calls this (the controls' LoadingIndicator,
//! Material You's ProgressTrack and BusySpinner), and the points are a polyline a Shape's
//! PathPolyline strokes or fills.
//!
//! The shapes are radial functions -- a radius for each angle -- sampled at the same
//! angles, so a morph is the radii blended point by point. Material's own RoundedPolygon
//! morphs match features instead; at 48 dp the two look alike.
//!
//! Every number is a float worked out in DIL's order, so the points are DIL's.

use crate::value_types::Point;
use std::sync::OnceLock;

pub const PI: f32 = core::f32::consts::PI;

/// A sine wave from x0 to x1 about the line y, `amp` high, a crest every `wavelength`,
/// moved `phase` (0..1 of a wavelength) along. The amplitude ramps in over the first
/// wavelength and out over the last when `ramp` is set, as the determinate indicator's
/// does near 0 and 1.
pub fn wave_line(x0: f32, x1: f32, y: f32, amp: f32, mut wavelength: f32, phase: f32, ramp: bool) -> Vec<Point> {
    let mut pts = Vec::new();
    if x1 <= x0 {
        return pts;
    }
    if wavelength < 1.0 {
        wavelength = 1.0;
    }
    let step = 1.5f32;
    let n = ((x1 - x0) / step).ceil() as i32;
    pts.reserve(n.max(0) as usize + 1);
    for i in 0..=n {
        let x = if i == n { x1 } else { x0 + step * i as f32 };
        let mut a = amp;
        if ramp {
            let into = (x - x0) / wavelength;
            let out = (x1 - x) / wavelength;
            let k = 1.0f32.min(into.min(out));
            a *= if k < 0.0 { 0.0 } else { k };
        }
        pts.push(Point { x, y: y + a * (2.0 * PI * (x / wavelength - phase)).sin() });
    }
    pts
}

/// An arc of the circle about (cx, cy), radius r, from `start` turning `sweep` degrees
/// clockwise (0 is up), its radius waving `amp` with `waves` crests round a whole circle,
/// moved `phase` (0..1).
#[allow(clippy::too_many_arguments)]
pub fn wave_arc(cx: f32, cy: f32, r: f32, start: f32, sweep: f32, amp: f32, waves: f32, phase: f32) -> Vec<Point> {
    let mut pts = Vec::new();
    if sweep <= 0.0 {
        return pts;
    }
    let n = (sweep / 3.0).ceil() as i32 + 1;
    pts.reserve(n.max(0) as usize + 1);
    for i in 0..=n {
        let deg = start + sweep * i as f32 / n as f32;
        let th = deg * PI / 180.0;
        let rr = r + amp * (2.0 * PI * (waves * deg / 360.0 - phase)).sin();
        pts.push(Point { x: cx + rr * th.sin(), y: cy - rr * th.cos() });
    }
    pts
}

/// One of the LoadingIndicator's shapes, as its radius at angle `th` (radians), 1 at its
/// widest: 0 soft burst, 1 nine-sided cookie, 2 pentagon, 3 pill, 4 sunny, 5 four-sided
/// cookie, 6 oval -- Material's order.
pub fn shape_radius(shape: i32, th: f32) -> f32 {
    let lobes = |k: i32, depth: f32, sharp: f32| {
        let c = (0.5 + 0.5 * (k as f32 * th).cos()).powf(sharp);
        1.0 - depth + depth * c
    };
    let ellipse = |b: f32, turn: f32| {
        let t = th - turn;
        let (c, s) = (t.cos(), t.sin() / b);
        1.0 / (c * c + s * s).sqrt()
    };
    match shape.rem_euclid(7) {
        0 => lobes(10, 0.16, 1.6),
        1 => lobes(9, 0.12, 1.0),
        2 => {
            let n = 5;
            let seg = 2.0 * PI / n as f32;
            let mut a = (th + PI * 0.5) % seg;
            if a < 0.0 {
                a += seg;
            }
            let poly = (PI / n as f32).cos() / (a - PI / n as f32).cos();
            0.75 * poly + 0.25 * 0.92 // the corners rounded off
        }
        3 => ellipse(0.58, PI * 0.25),
        4 => lobes(8, 0.2, 2.2),
        5 => lobes(4, 0.18, 1.0),
        _ => ellipse(0.82, -PI * 0.25),
    }
}

/// loading_outline() samples at these angles every animated frame, and the radius depends
/// only on the shape and the angle -- the turn is applied after -- so the seven outlines
/// are sampled once into a table and a frame is two lookups and a blend per point instead
/// of shape_radius()'s powf and cosf twice per point.
pub const LOADING_POINTS: usize = 96;

fn loading_shape_table(shape: i32) -> &'static [f32] {
    static TAB: OnceLock<Vec<f32>> = OnceLock::new();
    let tab = TAB.get_or_init(|| {
        let mut v = vec![0.0f32; 7 * (LOADING_POINTS + 1)];
        for s in 0..7 {
            for i in 0..=LOADING_POINTS {
                v[s * (LOADING_POINTS + 1) + i] = shape_radius(s as i32, 2.0 * PI * i as f32 / LOADING_POINTS as f32);
            }
        }
        v
    });
    let at = shape.rem_euclid(7) as usize * (LOADING_POINTS + 1);
    &tab[at..at + LOADING_POINTS + 1]
}

/// The unit circle at the same angles, for the same reason: a frame turns the whole
/// outline by one angle, so it needs that angle's sine and cosine once, not a sinf and a
/// cosf per point.
fn loading_circle_table() -> &'static [f32] {
    static TAB: OnceLock<Vec<f32>> = OnceLock::new();
    TAB.get_or_init(|| {
        let mut v = vec![0.0f32; 2 * (LOADING_POINTS + 1)];
        for i in 0..=LOADING_POINTS {
            let th = 2.0 * PI * i as f32 / LOADING_POINTS as f32;
            v[2 * i] = th.cos();
            v[2 * i + 1] = th.sin();
        }
        v
    })
}

/// Shape `from` blended `e` of the way to the next, turned by `turn` radians; centred in
/// w x h, `scale` of its shorter side across.
pub fn loading_outline(from: i32, e: f32, turn: f32, w: f32, h: f32, scale: f32) -> Vec<Point> {
    let big = 0.5 * w.min(h) * scale;
    let (cx, cy) = (w * 0.5, h * 0.5);
    let (ta, tb, uc) = (loading_shape_table(from), loading_shape_table(from + 1), loading_circle_table());
    // cos(th + turn) and sin(th + turn) from the table and the one turn.
    let (ct, st) = (turn.cos(), turn.sin());
    let mut pts = Vec::with_capacity(LOADING_POINTS + 1);
    for i in 0..=LOADING_POINTS {
        let (a, b) = (ta[i], tb[i]);
        let r = big * (a + (b - a) * e);
        let (c, s) = (uc[2 * i], uc[2 * i + 1]);
        pts.push(Point { x: cx + r * (c * ct - s * st), y: cy + r * (s * ct + c * st) });
    }
    pts
}

/// The outline at time `t` (0..7, a shape a unit): shape floor(t) morphing to the next,
/// with a spring's overshoot, the whole turning as it goes.
pub fn loading_points(t: f32, w: f32, h: f32, scale: f32) -> Vec<Point> {
    let from = t.floor() as i32;
    let p = t - from as f32;
    // Morph in the first 60% of each unit, then hold: a spring that settles.
    let mut m = p / 0.6;
    if m > 1.0 {
        m = 1.0;
    }
    let e = 1.0 - (-6.0 * m).exp() * (9.0 * m).cos(); // overshoots a little, settles at 1
    let turn = from as f32 * (2.0 * PI / 7.0) * 1.4 + e * 0.9 + p * 0.35;
    loading_outline(from, e, turn, w, h, scale)
}

/// The spring of a morph `m` (0..1) of the way through: overshoots a little and ends at
/// exactly 1, so the next shape starts where this one stopped.
pub fn loading_spring(m: f32) -> f32 {
    let m = 0.0f32.max(m.min(1.0));
    static END: OnceLock<f32> = OnceLock::new();
    let end = *END.get_or_init(|| 1.0 - (-6.0f32).exp() * 9.0f32.cos());
    (1.0 - (-6.0 * m).exp() * (9.0 * m).cos()) / end
}

/// What LoadingIndicator draws: shape `shape` morphing `m` of the way to the next, turned
/// a seventh of a circle for each shape it has been and by the spring as it morphs --
/// seven make one whole turn, so shape 6 into 0 is seamless. The steady turn is not here:
/// the control turns the outline with a RotationAnimator, so the outline is the same while
/// a shape holds and those frames are fast frames.
pub fn loading_morph_points(shape: i32, m: f32, w: f32, h: f32, scale: f32) -> Vec<Point> {
    let from = shape.rem_euclid(7);
    let e = loading_spring(m);
    let turn = (from as f32 + e) * (2.0 * PI / 7.0);
    loading_outline(from, e, turn, w, h, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_runs_from_end_to_end() {
        let pts = wave_line(0.0, 30.0, 10.0, 4.0, 12.0, 0.0, true);
        assert_eq!(pts.len(), 21); // a point every 1.5, and the last at x1
        assert_eq!((pts[0].x, pts[0].y), (0.0, 10.0)); // ramped in: no height at the start
        assert_eq!(pts[20].x, 30.0);
        assert!((pts[20].y - 10.0).abs() < 1e-4); // ...and none at the end
        assert!(wave_line(5.0, 5.0, 0.0, 1.0, 8.0, 0.0, false).is_empty());
        assert!(wave_arc(0.0, 0.0, 10.0, 0.0, 0.0, 1.0, 4.0, 0.0).is_empty());
        // 0 degrees is up
        let arc = wave_arc(50.0, 50.0, 20.0, 0.0, 90.0, 0.0, 0.0, 0.0);
        assert!((arc[0].x - 50.0).abs() < 1e-4 && (arc[0].y - 30.0).abs() < 1e-4);
        let last = arc[arc.len() - 1];
        assert!((last.x - 70.0).abs() < 1e-3 && (last.y - 50.0).abs() < 1e-3);
    }

    #[test]
    fn the_loading_shapes_close_and_the_spring_ends_at_one() {
        for shape in -1..8 {
            let pts = loading_morph_points(shape, 0.3, 48.0, 48.0, 38.0 / 48.0);
            assert_eq!(pts.len(), LOADING_POINTS + 1);
            let (a, b) = (pts[0], pts[LOADING_POINTS]);
            assert!((a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3, "shape {shape} does not close");
        }
        assert_eq!(loading_spring(1.0), 1.0);
        assert_eq!(loading_spring(0.0), 0.0);
        assert!(shape_radius(3, PI * 0.25) > 0.99); // the pill is widest along its turn
    }

    // Controls review 31 #6 (DIL's controls_1122e_dtest.cpp R31Loading): a morph ends
    // where the next begins, 6 -> 0 included.
    #[test]
    fn a_morph_ends_where_the_next_begins() {
        let mut worst = 0.0f32;
        for k in 0..7 {
            let (a, b) = (loading_morph_points(k, 1.0, 48.0, 48.0, 38.0 / 48.0), loading_morph_points(k + 1, 0.0, 48.0, 48.0, 38.0 / 48.0));
            assert_eq!(a.len(), b.len());
            for (p, q) in a.iter().zip(&b) {
                worst = worst.max((p.x - q.x).abs().max((p.y - q.y).abs()));
            }
        }
        assert!(worst < 0.01, "worst seam {worst} dp");
    }

    // Controls review 24 #9 (DIL's controls_1121b_dtest.cpp R24Loading): the table's points
    // agree with the trigonometry they replaced.
    #[test]
    fn table_points_match_the_direct_formula() {
        let mut worst = 0.0f32;
        for k in 0..=70 {
            let t = 0.1 * k as f32;
            let got = loading_points(t, 48.0, 48.0, 38.0 / 48.0);
            // the formula as it was before the table
            let from = t.floor() as i32;
            let p = t - from as f32;
            let m = (p / 0.6).min(1.0);
            let e = 1.0 - (-6.0 * m).exp() * (9.0 * m).cos();
            let turn = from as f32 * (2.0 * PI / 7.0) * 1.4 + e * 0.9 + p * 0.35;
            let r0 = 0.5 * 48.0 * (38.0 / 48.0);
            let (ta, tb) = (loading_shape_table(from), loading_shape_table(from + 1));
            assert_eq!(got.len(), LOADING_POINTS + 1);
            for i in 0..=LOADING_POINTS {
                let th = 2.0 * PI * i as f32 / LOADING_POINTS as f32;
                let r = r0 * (ta[i] + (tb[i] - ta[i]) * e);
                let (wx, wy) = (24.0 + r * (th + turn).cos(), 24.0 + r * (th + turn).sin());
                worst = worst.max((got[i].x - wx).abs().max((got[i].y - wy).abs()));
            }
        }
        assert!(worst < 0.001, "worst difference {worst} dp");
    }
}
