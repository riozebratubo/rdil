//! Android's fling curve (dil_fling.h / .cpp): a transcription of
//! android.widget.OverScroller.SplineOverScroller, constants and all, so that the numbers
//! can be checked against the platform rather than tuned by eye.

use std::sync::OnceLock;

/// dp per second: a lift slower than this throws nothing (ViewConfiguration).
pub const MIN_VELOCITY: f32 = 50.0;
/// ...and anything above this is clamped to it.
pub const MAX_VELOCITY: f32 = 8000.0;

/// OverScroller's NB_SAMPLES
const SAMPLES: usize = 100;
// Where the two tension lines cross, and ViewConfiguration's scroll friction.
const INFLEXION: f32 = 0.35;
const FRICTION: f32 = 0.015;
const START_TENSION: f32 = 0.5;
const END_TENSION: f32 = 1.0;
const P1: f32 = START_TENSION * INFLEXION;
const P2: f32 = 1.0 - END_TENSION * (1.0 - INFLEXION);

/// OverScroller's DECELERATION_RATE: ln(0.78) / ln(0.9), about 2.358.
fn rate() -> f32 {
    static R: OnceLock<f32> = OnceLock::new();
    *R.get_or_init(|| 0.78f32.ln() / 0.9f32.ln())
}

/// The spline OverScroller builds once when it is first loaded: for each hundredth of the
/// duration, the share of the distance covered by then. The lower bound of the search
/// carries from one sample to the next, since the curve only ever climbs -- which is how
/// the platform does it too.
fn table() -> &'static [f32; SAMPLES + 1] {
    static T: OnceLock<[f32; SAMPLES + 1]> = OnceLock::new();
    T.get_or_init(|| {
        let mut spline = [0.0f32; SAMPLES + 1];
        let mut x_min = 0.0f32;
        for (i, out) in spline.iter_mut().enumerate().take(SAMPLES) {
            let alpha = i as f32 / SAMPLES as f32;
            let mut x_max = 1.0f32;
            let (mut x, mut coef) = (0.0f32, 0.0f32);
            for _ in 0..64 {
                x = x_min + (x_max - x_min) / 2.0;
                coef = 3.0 * x * (1.0 - x);
                let tx = coef * ((1.0 - x) * P1 + x * P2) + x * x * x;
                if (tx - alpha).abs() < 1e-5 {
                    break;
                }
                if tx > alpha {
                    x_max = x;
                } else {
                    x_min = x;
                }
            }
            *out = coef * ((1.0 - x) * START_TENSION + x) + x * x * x;
        }
        spline[SAMPLES] = 1.0;
        spline
    })
}

/// SensorManager.GRAVITY_EARTH, in inches a second squared, over the screen's dots per
/// inch, with the platform's fudge factor of 0.84.
fn physical(scale: f32) -> f32 {
    let dp = if scale > 0.0 { scale } else { 1.0 };
    let ppi = 160.0 * dp;
    9.80665 * 39.37 * ppi * 0.84
}

/// OverScroller's getSplineDeceleration().
fn deceleration(velocity_px: f32, scale: f32) -> f32 {
    let v = if velocity_px > 1.0 { velocity_px } else { 1.0 };
    (INFLEXION * v / (FRICTION * physical(scale))).ln()
}

/// How long a throw at `velocity_px` px a second runs, in seconds.
pub fn duration(velocity_px: f32, scale: f32) -> f32 {
    // the platform's is in milliseconds: 1000 * exp(l / (RATE - 1))
    (deceleration(velocity_px, scale) / (rate() - 1.0)).exp()
}

/// ...and how far it goes, in px.
pub fn distance(velocity_px: f32, scale: f32) -> f32 {
    let l = deceleration(velocity_px, scale);
    FRICTION * physical(scale) * (rate() / (rate() - 1.0) * l).exp()
}

/// At `t` of the duration (0..1): the share of the distance covered, and the speed there
/// as a share of distance over duration.
pub fn sample(t: f32) -> (f32, f32) {
    if t >= 1.0 {
        return (1.0, 0.0);
    }
    let t = if t < 0.0 { 0.0 } else { t };
    let s = table();
    let index = (SAMPLES as f32 * t) as usize;
    let t_inf = index as f32 / SAMPLES as f32;
    let v = (s[index + 1] - s[index]) * SAMPLES as f32;
    (s[index] + (t - t_inf) * v, v)
}
