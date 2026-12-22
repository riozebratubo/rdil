//! Easing curves (dil_easing.h/.cpp): how far along an animation is, bent.
//!
//! Every curve Easing names, with its amplitude, period and overshoot, and its
//! multi-segment bezierCurve; and the CSS cubic-bezier() that Slint's names and DIL's
//! ease-in, ease-out and ease-in-out are. Each draws the same line it draws, and in
//! DIL: tools/ui-parity holds every one to DIL's, bit for bit.
//!
//! Float rather than double, as DIL's: the difference is far below a pixel.

use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Easing {
    #[default]
    Linear,
    // CSS's curves, by CSS's names: cubic-beziers, not InQuad and the rest. `ease`
    // is CSS's default.
    EaseIn,
    EaseOut,
    EaseInOut,
    Ease,
    InQuad,
    OutQuad,
    InOutQuad,
    OutInQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    OutInCubic,
    InQuart,
    OutQuart,
    InOutQuart,
    OutInQuart,
    InQuint,
    OutQuint,
    InOutQuint,
    OutInQuint,
    InSine,
    OutSine,
    InOutSine,
    OutInSine,
    InExpo,
    OutExpo,
    InOutExpo,
    OutInExpo,
    InCirc,
    OutCirc,
    InOutCirc,
    OutInCirc,
    InElastic,
    OutElastic,
    InOutElastic,
    OutInElastic,
    InBack,
    OutBack,
    InOutBack,
    OutInBack,
    InBounce,
    OutBounce,
    InOutBounce,
    OutInBounce,
    InCurve,
    OutCurve,
    SineCurve,
    CosineCurve,
    /// CSS's cubic-bezier(x1, y1, x2, y2): `points` holds the four numbers.
    CubicBezier,
    /// easing.bezierCurve: segments of three points each -- two control points and
    /// an end point -- the last of which is (1, 1). `points` holds six numbers a segment.
    Bezier,
}

impl Easing {
    /// The curve DIL numbers `n` (its enumerators, in order); Linear for no such number.
    pub fn from_number(n: i32) -> Easing {
        usize::try_from(n).ok().and_then(|i| ALL.get(i).copied()).unwrap_or(Easing::Linear)
    }
}

const ALL: [Easing; 51] = {
    use Easing::*;
    [
        Linear, EaseIn, EaseOut, EaseInOut, Ease, InQuad, OutQuad, InOutQuad, OutInQuad, InCubic, OutCubic, InOutCubic, OutInCubic, InQuart, OutQuart, InOutQuart,
        OutInQuart, InQuint, OutQuint, InOutQuint, OutInQuint, InSine, OutSine, InOutSine, OutInSine, InExpo, OutExpo, InOutExpo, OutInExpo, InCirc, OutCirc,
        InOutCirc, OutInCirc, InElastic, OutElastic, InOutElastic, OutInElastic, InBack, OutBack, InOutBack, OutInBack, InBounce, OutBounce, InOutBounce,
        OutInBounce, InCurve, OutCurve, SineCurve, CosineCurve, CubicBezier, Bezier,
    ]
};

/// A curve and what shapes it. The defaults are the usual ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EasingCurve {
    pub kind: Easing,
    /// Elastic and Bounce
    pub amplitude: f32,
    /// Elastic
    pub period: f32,
    /// Back
    pub overshoot: f32,
    /// CubicBezier and Bezier
    pub points: &'static [f32],
}

impl Default for EasingCurve {
    fn default() -> EasingCurve {
        EasingCurve::of(Easing::Linear)
    }
}

impl EasingCurve {
    pub const fn of(kind: Easing) -> EasingCurve {
        EasingCurve { kind, amplitude: 1.0, period: 0.3, overshoot: 1.70158, points: &[] }
    }
}

impl From<Easing> for EasingCurve {
    fn from(e: Easing) -> EasingCurve {
        EasingCurve::of(e)
    }
}

const HALF_PI: f32 = PI * 0.5;

/// One cubic Bezier segment from p0 to p3. Progress is x; what comes out is y.
struct Segment {
    // x(u) = ((ax u + bx) u + cx) u + dx
    ax: f32,
    bx: f32,
    cx: f32,
    dx: f32,
    ay: f32,
    by: f32,
    cy: f32,
    dy: f32,
}

impl Segment {
    #[allow(clippy::too_many_arguments)]
    fn new(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) -> Segment {
        let cx = 3.0 * (x1 - x0);
        let bx = 3.0 * (x2 - x1) - cx;
        let cy = 3.0 * (y1 - y0);
        let by = 3.0 * (y2 - y1) - cy;
        Segment { dx: x0, cx, bx, ax: x3 - x0 - cx - bx, dy: y0, cy, by, ay: y3 - y0 - cy - by }
    }
    fn x(&self, u: f32) -> f32 {
        ((self.ax * u + self.bx) * u + self.cx) * u + self.dx
    }
    fn y(&self, u: f32) -> f32 {
        ((self.ay * u + self.by) * u + self.cy) * u + self.dy
    }
    fn sx(&self, u: f32) -> f32 {
        (3.0 * self.ax * u + 2.0 * self.bx) * u + self.cx
    }
    /// Newton's method converges in a few steps for any sensible curve; the bisection
    /// behind it is for a flat spot where the slope gives no help. x(u) rises from x0 to
    /// x3 for every curve CSS and DIL accept.
    fn at(&self, px: f32, x0: f32, x3: f32) -> f32 {
        let span = x3 - x0;
        let mut u = if span > 0.0 { (px - x0) / span } else { 0.0 };
        for _ in 0..8 {
            let err = self.x(u) - px;
            if err > -1e-5 && err < 1e-5 {
                return self.y(u);
            }
            let d = self.sx(u);
            if d > -1e-6 && d < 1e-6 {
                break;
            }
            u -= err / d;
            if !(0.0..=1.0).contains(&u) {
                break;
            }
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        u = 0.5;
        for _ in 0..40 {
            let xv = self.x(u);
            if xv > px - 1e-6 && xv < px + 1e-6 {
                break;
            }
            if xv < px {
                lo = u;
            } else {
                hi = u;
            }
            u = (lo + hi) * 0.5;
        }
        self.y(u)
    }
}

fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    Segment::new(0.0, 0.0, x1, y1, x2, y2, 1.0, 1.0).at(t, 0.0, 1.0)
}

/// bezierCurve: the segment whose end is the first at or past t.
fn bezier_spline(p: &[f32], t: f32) -> f32 {
    let segments = p.len() / 6;
    if segments == 0 {
        return t;
    }
    let (mut x0, mut y0) = (0.0f32, 0.0f32);
    for s in 0..segments {
        let q = &p[s * 6..s * 6 + 6];
        if t <= q[4] || s == segments - 1 {
            return Segment::new(x0, y0, q[0], q[1], q[2], q[3], q[4], q[5]).at(t, x0, q[4]);
        }
        (x0, y0) = (q[4], q[5]);
    }
    t
}

// ---- named curves ----
//
// Each family is one "in" shape: f(t) leaves 0 slowly and reaches 1. The other three are
// made from it: "out" is f turned end for end, 1 - f(1 - t); "in-out" runs f over the
// first half and "out" over the second; "out-in" runs them the other way round.

/// Turned end for end.
fn mirrored(f: &dyn Fn(f32) -> f32, t: f32) -> f32 {
    1.0 - f(1.0 - t)
}

/// `first` over [0, 1/2), `second` over [1/2, 1], each squeezed into its half.
fn halves(first: &dyn Fn(f32) -> f32, second: &dyn Fn(f32) -> f32, t: f32) -> f32 {
    if t < 0.5 {
        return 0.5 * first(2.0 * t);
    }
    0.5 + 0.5 * second(2.0 * t - 1.0)
}

/// A family given by its "in" shape. form: 0 in, 1 out, 2 in-out, 3 out-in.
fn family(f: &dyn Fn(f32) -> f32, form: i32, t: f32) -> f32 {
    let out = |u: f32| mirrored(f, u);
    match form {
        0 => f(t),
        1 => out(t),
        2 => halves(f, &out, t),
        _ => halves(&out, f, t),
    }
}

fn power(t: f32, n: i32) -> f32 {
    let mut r = t;
    for _ in 1..n {
        r *= t;
    }
    r
}

/// Sine: a quarter turn of a cosine; it reaches 1 exactly.
fn sine_in(t: f32) -> f32 {
    if t >= 1.0 { 1.0 } else { 1.0 - (HALF_PI * t).cos() }
}

/// Circ: a quarter circle.
fn circ_in(t: f32) -> f32 {
    1.0 - (1.0 - t * t).sqrt()
}

/// Back: a cubic that dips below 0 by an amount `overshoot` sets.
fn back_in(t: f32, overshoot: f32) -> f32 {
    t * t * ((overshoot + 1.0) * t - overshoot)
}

// Expo: doubles ten times over the move. it starts a thousandth below its curve and
// lifts "out" by a thousandth, so each meets its far end; the ends themselves are exact.
fn expo_in(t: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return if t <= 0.0 { 0.0 } else { 1.0 };
    }
    (10.0 * t - 10.0).exp2() - 0.001
}

fn expo_out(t: f32) -> f32 {
    if t >= 1.0 { 1.0 } else { 1.001 * (1.0 - (-10.0 * t).exp2()) }
}

fn expo_in_out(t: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return if t <= 0.0 { 0.0 } else { 1.0 };
    }
    if t < 0.5 {
        return 0.5 * expo_in(2.0 * t);
    }
    // the second half is stretched by 1.0005 so it meets 1
    1.0005 - 0.50025 * (10.0 - 20.0 * t).exp2()
}

/// Elastic: a sine `period` long whose swing grows 2^10-fold over the move, rising to
/// `size`. A swing smaller than the move is made the move's size, and the sine is shifted
/// so the curve ends where it should. (the swing in use, the shift)
fn elastic_shift(size: f32, swing: f32, period: f32) -> (f32, f32) {
    let swing = if swing < size { size } else { swing };
    (swing, period / (2.0 * PI) * (size / swing).asin())
}

fn elastic_in(t: f32, size: f32, swing: f32, period: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return if t <= 0.0 { 0.0 } else { size };
    }
    let (swing, shift) = elastic_shift(size, swing, period);
    let u = t - 1.0;
    -swing * (10.0 * u).exp2() * (2.0 * PI * (u - shift) / period).sin()
}

fn elastic_out(t: f32, size: f32, swing: f32, period: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return if t <= 0.0 { 0.0 } else { size };
    }
    let (swing, shift) = elastic_shift(size, swing, period);
    size + swing * (-10.0 * t).exp2() * (2.0 * PI * (t - shift) / period).sin()
}

/// Bounce, as an "out": a fall onto `size` by t = 4/11, then three bounces 1/4, 1/16 and
/// 1/64 as high, scaled by `amplitude`, landing at 8/11, 10/11 and 1. Every arc is the
/// same parabola, (11/4)^2 steep.
fn bounce_out(t: f32, size: f32, amplitude: f32) -> f32 {
    let steep = (11.0f32 / 4.0) * (11.0f32 / 4.0);
    if t >= 1.0 {
        return size;
    }
    if t < 4.0 / 11.0 {
        return size * steep * t * t;
    }
    // (where it lands, its top, its height)
    const ARCS: [(f32, f32, f32); 3] = [(8.0 / 11.0, 6.0 / 11.0, 1.0 / 4.0), (10.0 / 11.0, 9.0 / 11.0, 1.0 / 16.0), (1.0, 21.0 / 22.0, 1.0 / 64.0)];
    for (i, &(lands, top, height)) in ARCS.iter().enumerate() {
        if t < lands || i == 2 {
            let d = t - top;
            return size - amplitude * (height - steep * d * d);
        }
    }
    size
}

/// InCurve and OutCurve: a half cosine blended into a straight line, the cosine's
/// share falling from all to none between t = 0.15 and 0.65 (InCurve) or rising over the
/// mirror of that (OutCurve).
fn curve_blend(t: f32, share_at: f32) -> f32 {
    let s = 0.5 - 0.5 * (PI * t).cos();
    let share = (1.3 - 2.0 * share_at).clamp(0.0, 1.0);
    t + share * (s - t)
}

/// Progress `t`, 0 to 1, bent along the curve. Outside 0..1 it is clamped first, so only
/// the curve itself -- Back, Elastic -- ever leaves 0..1.
pub fn ease(c: &EasingCurve, t: f32) -> f32 {
    use Easing::*;
    // (NaN is 0, as DIL's `!(t > 0)` makes it)
    let t = if t.is_nan() || t <= 0.0 { 0.0 } else { t };
    let t = if t >= 1.0 { 1.0 } else { t };
    // a negative amplitude, period or overshoot is "not set": the default
    let a = if c.amplitude < 0.0 { 1.0 } else { c.amplitude };
    let p = if c.period < 0.0 { 0.3 } else { c.period };
    let o = if c.overshoot < 0.0 { 1.70158 } else { c.overshoot };
    let ends = t <= 0.0 || t >= 1.0;
    // the twelve families laid out in fours: in, out, in-out, out-in
    let form = |first: Easing| c.kind as i32 - first as i32;
    match c.kind {
        Linear => t,
        EaseIn => if ends { t } else { cubic_bezier(0.42, 0.0, 1.0, 1.0, t) },
        EaseOut => if ends { t } else { cubic_bezier(0.0, 0.0, 0.58, 1.0, t) },
        EaseInOut => if ends { t } else { cubic_bezier(0.42, 0.0, 0.58, 1.0, t) },
        Ease => if ends { t } else { cubic_bezier(0.25, 0.1, 0.25, 1.0, t) },
        InQuad | OutQuad | InOutQuad | OutInQuad => family(&|u| power(u, 2), form(InQuad), t),
        InCubic | OutCubic | InOutCubic | OutInCubic => family(&|u| power(u, 3), form(InCubic), t),
        InQuart | OutQuart | InOutQuart | OutInQuart => family(&|u| power(u, 4), form(InQuart), t),
        InQuint | OutQuint | InOutQuint | OutInQuint => family(&|u| power(u, 5), form(InQuint), t),
        InSine | OutSine | InOutSine | OutInSine => family(&sine_in, form(InSine), t),
        InCirc | OutCirc | InOutCirc | OutInCirc => family(&circ_in, form(InCirc), t),
        InExpo => expo_in(t),
        OutExpo => expo_out(t),
        InOutExpo => expo_in_out(t),
        OutInExpo => halves(&expo_out, &expo_in, t),
        InElastic => elastic_in(t, 1.0, a, p),
        OutElastic => elastic_out(t, 1.0, a, p),
        InOutElastic => halves(&|u| elastic_in(u, 1.0, a, p), &|u| elastic_out(u, 1.0, a, p), t),
        // each half is a move of size 1/2 in its own right, not a whole one squeezed
        OutInElastic => {
            if t < 0.5 {
                elastic_out(2.0 * t, 0.5, a, p)
            } else {
                0.5 + elastic_in(2.0 * t - 1.0, 0.5, a, p)
            }
        }
        InBack | OutBack | InOutBack | OutInBack => {
            if ends {
                return t;
            }
            // in-out dips by a 1.525 times larger overshoot
            let s = if c.kind == InOutBack { o * 1.525 } else { o };
            family(&|u| back_in(u, s), form(InBack), t)
        }
        InBounce => mirrored(&|u| bounce_out(u, 1.0, a), t),
        OutBounce => bounce_out(t, 1.0, a),
        InOutBounce => halves(&|u| mirrored(&|v| bounce_out(v, 1.0, a), u), &|u| bounce_out(u, 1.0, a), t),
        // as with elastic, each half bounces a move of size 1/2
        OutInBounce => {
            if t < 0.5 {
                bounce_out(2.0 * t, 0.5, a)
            } else {
                1.0 - bounce_out(2.0 - 2.0 * t, 0.5, a)
            }
        }
        InCurve => curve_blend(t, t),
        OutCurve => curve_blend(t, 1.0 - t),
        SineCurve => 0.5 - 0.5 * (2.0 * PI * t).cos(), // up and back down
        CosineCurve => 0.5 + 0.5 * (2.0 * PI * t).sin(), // from the middle, up, down, back
        CubicBezier => {
            if c.points.len() < 4 || ends {
                return t;
            }
            cubic_bezier(c.points[0], c.points[1], c.points[2], c.points[3], t)
        }
        Bezier => {
            if c.points.len() < 6 {
                return t;
            }
            bezier_spline(c.points, t)
        }
    }
}
