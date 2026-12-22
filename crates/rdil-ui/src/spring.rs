//! SpringAnimation and SmoothedAnimation (dil_anim_spring.cpp, dil_anim_smoothed.cpp),
//! with DIL's own physics.
//!
//! **Spring.** Each float is a damped oscillator around its target: its offset e from `to`
//! obeys e'' = -k e - c e', with k the stiffness and c the damping, both already divided
//! by the mass. The equation is solved in closed form, so a frame moves the state on by
//! exactly its own time and the motion does not depend on how often it is sampled. A
//! `velocity` cap is the one thing the closed form cannot say: the speed is clamped where
//! it would pass the cap, and the value then moves at the cap for as long as the spring
//! pulls harder than that.
//!
//! **Smoothed.** A move is planned as a speed profile when it starts. Its length in time
//! comes from `velocity` (distance over speed) and is capped by `duration`; the profile
//! then has to start at the speed the value already has, cover the distance in exactly
//! that time and end at rest. With `maximumEasingTime` shorter than the move, half of it
//! eases in, half eases out, and the speed cruises between -- a trapezoid. Otherwise it
//! speeds up and slows down at one rate with no cruise -- a triangle.
//! `maximumEasingTime: 0` is no easing: a steady speed.

use crate::Cx;
use crate::animation::{AnimId, AnimWhat, PropHow, PropertyAnimation, property_begin, property_write_from, property_write_to};
use crate::input::Dispatch;

/// seconds: what the numbers are stated over
const TICK: f64 = 0.016;

/// SpringAnimation. This states `spring`, `damping` and `mass` per 16 ms; they become
/// the stiffness and damping a second that decay and ring at the same rates. At rest once
/// its speed and its distance are both under `epsilon`; `velocity` caps the speed. With no
/// `spring` it moves at `velocity` instead, and with neither it jumps. `modulus` wraps the
/// value, going the short way round. Retargeted while it moves, it keeps its velocity.
#[derive(Clone, Debug, PartialEq)]
pub struct Spring {
    pub from: f32,
    pub to: f32,
    pub has_from: bool,
    pub has_to: bool,
    pub spring: f32,
    /// clamped to 1, 
    pub damping: f32,
    pub mass: f32,
    pub epsilon: f32,
    pub modulus: f32,
    /// `velocity`: units a second, 0 unbounded
    pub max_velocity: f32,
    /// per float, units a second
    vel: Vec<f32>,
    /// per float: moving at the `velocity` cap
    held: Vec<bool>,
    /// seconds a start from rest is ahead
    lead: f32,
    moving: bool,
}

impl Default for Spring {
    fn default() -> Spring {
        Spring { from: 0.0, to: 0.0, has_from: false, has_to: false, spring: 0.0, damping: 0.0, mass: 1.0, epsilon: 0.01, modulus: 0.0, max_velocity: 0.0, vel: Vec::new(), held: Vec::new(), lead: 0.0, moving: false }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Oscillator {
    /// stiffness over mass, 1/s^2
    k: f64,
    /// damping over mass, 1/s
    c: f64,
}

/// A spring is stated per 16 ms tick: over a tick the speed keeps 1 - damping/mass of
/// itself and gains spring/mass times the distance to go, then the value moves on at that
/// speed. That is a linear map of (offset, speed) whose determinant is 1 - damping/mass,
/// and whose two growth factors z (the roots of z^2 - tr z + det) say how fast the motion
/// decays and turns each tick. The continuous spring with roots log(z) / tick decays and
/// turns at the same rates, so it rings, peaks and settles as its numbers mean it to.
fn per_second(spring: f64, damping: f64, mass: f64) -> Oscillator {
    let keep = 1.0 - damping / mass;
    let det = if keep > 1e-4 { keep } else { 1e-4 }; // all speed lost: as near as a log allows
    let tr = 1.0 - TICK * spring / mass + det;
    let disc = 0.25 * tr * tr - det;
    if disc < 0.0 {
        // factors r e^(+-i th): rings
        let r = det.sqrt();
        let ct = tr / (2.0 * r);
        #[allow(clippy::manual_clamp)] // as DIL writes it: a NaN passes through
        let ct = if ct < -1.0 {
            -1.0
        } else if ct > 1.0 {
            1.0
        } else {
            ct
        };
        let th = ct.acos() / TICK;
        let lr = r.ln() / TICK;
        return Oscillator { k: lr * lr + th * th, c: -2.0 * lr };
    }
    let root = disc.sqrt();
    let (z1, z2) = (0.5 * tr + root, 0.5 * tr - root);
    if z2 > 0.0 {
        // two real factors: creeps in
        let (s1, s2) = (z1.ln() / TICK, z2.ln() / TICK);
        return Oscillator { k: s1 * s2, c: -(s1 + s2) };
    }
    // A tick so stiff that a factor turns negative has no smooth twin; take the numbers as
    // rates a tick.
    Oscillator { k: spring / (mass * TICK), c: damping / (mass * TICK) }
}

/// The offset from `to` the short way round when values wrap at `modulus`.
fn offset_of(x: f64, to: f64, modulus: f64) -> f64 {
    let mut e = x - to;
    if modulus > 0.0 {
        e %= modulus;
        if e > 0.5 * modulus {
            e -= modulus;
        } else if e < -0.5 * modulus {
            e += modulus;
        }
    }
    e
}

fn wrapped(mut x: f64, modulus: f64) -> f64 {
    if modulus > 0.0 {
        x %= modulus;
        if x < 0.0 {
            x += modulus;
        }
    }
    x
}

/// Moves (e, v) on by t seconds of free motion.
fn evolve(o: &Oscillator, e: &mut f64, v: &mut f64, t: f64) {
    let half = 0.5 * o.c;
    let disc = o.k - half * half; // > 0 rings, < 0 creeps, 0 critical
    let tol = 1e-9 * o.k;
    if disc > tol {
        let w = disc.sqrt();
        let env = (-half * t).exp();
        let (cw, sw) = ((w * t).cos(), (w * t).sin());
        let e1 = env * (*e * cw + (*v + half * *e) / w * sw);
        let v1 = env * (*v * cw - (o.k * *e + half * *v) / w * sw);
        (*e, *v) = (e1, v1);
    } else if disc < -tol {
        let q = (-disc).sqrt();
        let (r1, r2) = (-half + q, -half - q); // both negative
        let c1 = (*v - r2 * *e) / (r1 - r2);
        let c2 = *e - c1;
        let (x1, x2) = ((r1 * t).exp(), (r2 * t).exp());
        *e = c1 * x1 + c2 * x2;
        *v = r1 * c1 * x1 + r2 * c2 * x2;
    } else {
        let env = (-half * t).exp();
        let lean = *v + half * *e;
        let e1 = env * (*e + lean * t);
        *v = env * (*v - half * lean * t);
        *e = e1;
    }
}

/// One float over t seconds, honouring a speed cap when `cap` > 0 (DIL's move()).
fn spring_move(o: &Oscillator, cap: f64, e: &mut f64, v: &mut f64, held: &mut bool, mut t: f64) {
    if cap > 0.0 && v.abs() > cap {
        *v = if *v < 0.0 { -cap } else { cap };
    }
    let mut round = 0;
    while t > 0.0 && round < 8 {
        round += 1;
        if *held {
            // At the cap the value moves in a straight line, and the spring's pull along
            // the motion shrinks as it nears the target; it lets go where that pull would
            // start to slow it down.
            let release = -(*e + o.c * *v / o.k) / *v;
            if release <= 0.0 {
                *held = false;
                continue;
            }
            let h = if release < t { release } else { t };
            *e += *v * h;
            t -= h;
            if release <= h {
                *held = false;
            }
            continue;
        }
        if cap <= 0.0 {
            evolve(o, e, v, t);
            return;
        }
        // Free motion, watched at eight points for the speed passing the cap by more than
        // rounding, so a speed just let go at the cap is not caught again.
        const LOOKS: i32 = 8;
        let over = cap * (1.0 + 1e-7);
        let (mut lo, mut hi) = (0.0f64, -1.0f64);
        for i in 1..=LOOKS {
            let at = t * i as f64 / LOOKS as f64;
            let (mut ee, mut vv) = (*e, *v);
            evolve(o, &mut ee, &mut vv, at);
            if vv.abs() > over {
                hi = at;
                break;
            }
            lo = at;
        }
        if hi < 0.0 {
            evolve(o, e, v, t);
            return;
        }
        // where between the last look under the cap and the first over it
        for _ in 0..30 {
            let mid = 0.5 * (lo + hi);
            let (mut ee, mut vv) = (*e, *v);
            evolve(o, &mut ee, &mut vv, mid);
            if vv.abs() > over {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        evolve(o, e, v, lo);
        *v = if *v < 0.0 { -cap } else { cap };
        *held = true;
        t -= lo;
    }
    if t > 0.0 {
        // only after many turns in one frame: finish it free
        evolve(o, e, v, t);
        if cap > 0.0 && v.abs() > cap {
            *v = if *v < 0.0 { -cap } else { cap };
        }
    }
}

fn prop(cx: &mut Cx, id: AnimId) -> Option<&mut PropertyAnimation> {
    match &mut cx.tree.animation_mut(id)?.what {
        AnimWhat::Property(p) => Some(p),
        _ => None,
    }
}

/// Whether it is on its way already: begun then, `from` is where the value is.
fn carried_begin(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    // From where the value is, unless `from` was written and it is not already on its
    // way: retargeted mid-move, it carries on from where it is.
    let Some(p) = prop(cx, id) else { return };
    let had_from = match &mut p.how {
        PropHow::Spring(s) => {
            let had = s.has_from;
            if s.moving {
                s.has_from = false;
            }
            had
        }
        PropHow::Smoothed(s) => {
            let had = s.has_from;
            if s.moving {
                s.has_from = false;
            }
            had
        }
        _ => false,
    };
    property_begin(cx, d, id);
    if let Some(p) = prop(cx, id) {
        match &mut p.how {
            PropHow::Spring(s) => s.has_from = had_from,
            PropHow::Smoothed(s) => s.has_from = had_from,
            _ => {}
        }
    }
}

pub(crate) fn spring_begin(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    carried_begin(cx, d, id);
    let Some(p) = prop(cx, id) else { return };
    let n = p.from.len();
    let PropHow::Spring(s) = &mut p.how else { return };
    if !s.moving || s.vel.len() != n {
        s.vel = vec![0.0; n];
        s.held = vec![false; n];
        // The tick speeds a value up before it moves it, which puts a spring that starts
        // from rest half a tick ahead of the smooth motion. A spring already moving
        // carries its own speed and gets no lead.
        s.lead = 0.5 * TICK as f32;
    }
}

pub(crate) fn spring_advance(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, ms: f32) -> f32 {
    let Some(p) = prop(cx, id) else { return ms };
    let PropHow::Spring(s) = &mut p.how else { return ms };
    // no spring and no speed: tracking mode, which is a jump
    if s.spring <= 0.0 && s.max_velocity <= 0.0 {
        spring_finish(cx, d, id);
        return ms;
    }
    s.moving = true;
    let n = p.from.len();
    let secs = ms as f64 / 1000.0 + (if s.spring > 0.0 { s.lead } else { 0.0 }) as f64;
    let modulus = if s.modulus > 0.0 { s.modulus as f64 } else { 0.0 };
    s.lead = 0.0;
    let mut rest = true;
    let mut left = ms; // velocity mode: ms since the last float arrived
    if s.spring > 0.0 {
        let m = if s.mass > 0.0 { s.mass as f64 } else { 1.0 };
        let damp = if s.damping < 0.0 {
            0.0
        } else if s.damping > 1.0 {
            1.0
        } else {
            s.damping as f64
        };
        let o = per_second(s.spring as f64, damp, m);
        let cap = if s.max_velocity > 0.0 { s.max_velocity as f64 } else { 0.0 };
        for k in 0..n {
            let (to, mut e, mut v) = (p.to[k], offset_of(p.from[k] as f64, p.to[k] as f64, modulus), s.vel[k] as f64);
            spring_move(&o, cap, &mut e, &mut v, &mut s.held[k], secs);
            if v.abs() < s.epsilon as f64 && e.abs() < s.epsilon as f64 {
                (e, v) = (0.0, 0.0);
                s.held[k] = false;
            } else {
                rest = false;
            }
            p.from[k] = if e == 0.0 {
                if modulus > 0.0 { wrapped(to as f64, modulus) as f32 } else { to }
            } else {
                wrapped(to as f64 + e, modulus) as f32
            };
            s.vel[k] = v as f32;
        }
        left = 0.0;
    } else {
        // at a set speed, straight to the target
        let reach = s.max_velocity as f64 * secs;
        for k in 0..n {
            let to = p.to[k];
            let e = offset_of(p.from[k] as f64, to as f64, modulus);
            if e == 0.0 {
                continue;
            }
            if e.abs() <= reach {
                p.from[k] = if modulus > 0.0 { wrapped(to as f64, modulus) as f32 } else { to };
                let after = ms - (e.abs() / s.max_velocity as f64 * 1000.0) as f32;
                left = if after < left { after } else { left };
            } else {
                p.from[k] = wrapped(to as f64 + if e > 0.0 { e - reach } else { e + reach }, modulus) as f32;
                rest = false;
            }
        }
    }
    property_write_from(cx, d, id);
    if !rest {
        return -1.0;
    }
    if let Some(PropHow::Spring(s)) = prop(cx, id).map(|p| &mut p.how) {
        s.moving = false;
    }
    if left > 0.0 { left } else { 0.0 }
}

pub(crate) fn spring_finish(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    let Some(p) = prop(cx, id) else { return };
    let PropHow::Spring(s) = &mut p.how else { return };
    for k in 0..p.from.len() {
        p.from[k] = p.to[k];
        if k < s.vel.len() {
            s.vel[k] = 0.0;
            s.held[k] = false;
        }
    }
    s.moving = false;
    property_write_to(cx, d, id);
}

// ---- SmoothedAnimation ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reversing {
    #[default]
    Eased,
    Immediate,
    Sync,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Leg {
    secs: f32,
    accel: f32,
}

/// One float's move, planned when it starts: a speed to start at, then up to three
/// stretches of steady acceleration that end at rest on the target.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// where the move began
    start: f32,
    /// +1 towards larger values, -1 towards smaller
    sign: f32,
    /// how far, always >= 0
    dist: f32,
    /// the speed it starts with, along the move
    speed0: f32,
    /// seconds
    total: f32,
    legs: [Leg; 3],
    nlegs: u8,
    /// its speed now, in value units a second, signed
    vel: f32,
    live: bool,
}

impl Default for Run {
    fn default() -> Run {
        Run { start: 0.0, sign: 1.0, dist: 0.0, speed0: 0.0, total: 0.0, legs: [Leg::default(); 3], nlegs: 0, vel: 0.0, live: false }
    }
}

/// SmoothedAnimation: eases in to `velocity`, cruises, and eases out onto `to`,
/// taking at most `duration` ms when one is given. Retargeted while it moves, it starts
/// from the speed it has; turned round, `reversingMode` says whether it eases through the
/// turn, turns at once, or jumps to the end.
#[derive(Clone, Debug, PartialEq)]
pub struct Smoothed {
    pub from: f32,
    pub to: f32,
    pub has_from: bool,
    pub has_to: bool,
    /// units a second
    pub velocity: f32,
    /// `duration`; negative: none
    pub max_ms: f32,
    /// maximumEasingTime; negative: none
    pub max_easing_ms: f32,
    pub reversing: Reversing,
    runs: Vec<Run>,
    /// seconds
    time: f32,
    moving: bool,
}

impl Default for Smoothed {
    fn default() -> Smoothed {
        Smoothed { from: 0.0, to: 0.0, has_from: false, has_to: false, velocity: 200.0, max_ms: -1.0, max_easing_ms: -1.0, reversing: Reversing::Eased, runs: Vec::new(), time: 0.0, moving: false }
    }
}

fn plan(r: &mut Run, velocity: f32, max_ms: f32, max_easing_ms: f32) -> bool {
    let s = r.dist as f64;
    let mut u = r.speed0 as f64; // along the move; negative while still heading away
    let secs = if velocity > 0.0 {
        let mut secs = s / velocity as f64;
        if max_ms >= 0.0 && secs > max_ms as f64 / 1000.0 {
            secs = max_ms as f64 / 1000.0;
        }
        secs
    } else if max_ms >= 0.0 {
        max_ms as f64 / 1000.0
    } else {
        return false;
    };
    if secs.is_nan() || secs <= 0.0 {
        return false;
    }
    r.total = secs as f32;
    r.nlegs = 0;
    let leg = |r: &mut Run, t: f64, a: f64| {
        r.legs[r.nlegs as usize] = Leg { secs: t as f32, accel: a as f32 };
        r.nlegs += 1;
    };
    if max_easing_ms == 0.0 {
        r.speed0 = (s / secs) as f32;
        leg(r, secs, 0.0);
        return true;
    }
    let ease = max_easing_ms as f64 / 1000.0;
    if max_easing_ms > 0.0 && secs > ease {
        // Trapezoid: ramps of ease/2 each way around a cruise at `top`. The area under the
        // speed is u*h/2 + top*(secs - h) for ramps h long, so `top` follows from the
        // distance. Arriving faster than the ramp can absorb would need a negative cruise;
        // start no faster than that instead.
        let h = 0.5 * ease;
        if u > 2.0 * s / h {
            u = 2.0 * s / h;
        }
        let top = (s - 0.5 * u * h) / (secs - h);
        r.speed0 = u as f32;
        leg(r, h, (top - u) / h);
        leg(r, secs - 2.0 * h, 0.0);
        leg(r, h, -top / h);
        return true;
    }
    // Triangle: up from u to `top` at rate a, then down to rest at the same rate, in
    // `secs` all told. Then a = (2 top - u) / secs, and the distance gives
    // 2 secs top^2 - 4 s top + u (2 s - u secs) = 0, whose larger root is `top`. A start
    // faster than 2 s / secs cannot be slowed onto the target at one rate; it starts at
    // that speed instead, slowing all the way.
    if u > 2.0 * s / secs {
        u = 2.0 * s / secs;
    }
    let top = (s + (s * s - s * u * secs + 0.5 * u * u * secs * secs).sqrt()) / secs;
    let a = (2.0 * top - u) / secs;
    r.speed0 = u as f32;
    leg(r, (top - u) / a, a);
    leg(r, top / a, -a);
    true
}

fn along(r: &mut Run, t: f32) -> f32 {
    if t >= r.total {
        r.vel = 0.0;
        r.live = false;
        return r.dist;
    }
    let (mut x, mut v, mut left) = (0.0f64, r.speed0 as f64, t as f64);
    #[allow(clippy::needless_range_loop)] // only the first `nlegs` of the legs are live
    for i in 0..r.nlegs as usize {
        if left <= 0.0 {
            break;
        }
        let h = if left < r.legs[i].secs as f64 { left } else { r.legs[i].secs as f64 };
        let a = r.legs[i].accel as f64;
        x += v * h + 0.5 * a * h * h;
        v += a * h;
        left -= h;
    }
    r.vel = (v * r.sign as f64) as f32;
    x as f32
}

pub(crate) fn smoothed_begin(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    carried_begin(cx, d, id);
    let Some(p) = prop(cx, id) else { return };
    let n = p.from.len();
    let PropHow::Smoothed(s) = &mut p.how else { return };
    if !s.moving || s.runs.len() != n {
        s.runs = vec![Run::default(); n];
    }
    s.time = 0.0;
    for k in 0..n {
        let (here, dest) = (p.from[k], p.to[k]);
        let r = &mut s.runs[k];
        let at_end = |r: &mut Run| {
            (r.live, r.vel, r.start, r.dist, r.sign) = (false, 0.0, dest, 0.0, 1.0);
        };
        if s.velocity == 0.0 || dest == here {
            at_end(r); // nothing to move, or no speed to move at
            continue;
        }
        r.sign = if dest < here { -1.0 } else { 1.0 };
        let mut u = r.vel * r.sign; // what it carries, measured along the new way
        if u < 0.0 {
            // still heading away from the new target: turned round
            if s.reversing == Reversing::Sync {
                at_end(r);
                continue;
            }
            if s.reversing == Reversing::Immediate {
                u = 0.0;
            }
            // Eased keeps the speed and slows through the turn.
        }
        r.start = here;
        r.dist = (dest - here) * r.sign;
        r.speed0 = u;
        r.live = plan(r, s.velocity, s.max_ms, s.max_easing_ms);
        if !r.live {
            at_end(r);
        }
    }
}

pub(crate) fn smoothed_advance(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, ms: f32) -> f32 {
    let Some(p) = prop(cx, id) else { return ms };
    let PropHow::Smoothed(s) = &mut p.how else { return ms };
    s.moving = true;
    s.time += ms / 1000.0;
    let (mut longest, mut done) = (0.0f32, true);
    for k in 0..s.runs.len().min(p.from.len()) {
        let r = &mut s.runs[k];
        if !r.live {
            p.from[k] = r.start + r.sign * r.dist;
            continue;
        }
        p.from[k] = r.start + r.sign * along(r, s.time);
        if r.live {
            done = false;
        } else if r.total > longest {
            longest = r.total;
        }
    }
    let time = s.time;
    if done {
        property_write_to(cx, d, id);
    } else {
        property_write_from(cx, d, id);
    }
    if !done {
        return -1.0;
    }
    if let Some(PropHow::Smoothed(s)) = prop(cx, id).map(|p| &mut p.how) {
        s.moving = false;
    }
    let left = time * 1000.0 - longest * 1000.0;
    if left > 0.0 { left } else { 0.0 }
}

pub(crate) fn smoothed_finish(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    let Some(p) = prop(cx, id) else { return };
    let PropHow::Smoothed(s) = &mut p.how else { return };
    for r in &mut s.runs {
        (r.vel, r.live) = (0.0, false);
    }
    s.moving = false;
    property_write_to(cx, d, id);
}
