//! Animation: a value on its way from where it is to where it was last told (dil_anim.h,
//! dil_anim.cpp).
//!
//! rdilc gives every animated property one of these as a member of the component, next to
//! the element or the property storage it moves. A binding that recomputes, a handler that
//! assigns and a state that changes all say `to()`; the component advances every animation
//! once at the top of each frame and writes what it reached into the element, then marks
//! whatever reads that property dirty, so a running animation is an ordinary slot that
//! re-dirties itself until it arrives.
//!
//! The clock is real time: each frame advances by that frame's `dt`, so an animation takes
//! as long at 120 Hz as at 60.
//!
//! Where DIL reads the frame clock and asks for frames through globals, these take the
//! tree and the frame's `Ctx`.

use crate::animation::AnimId;
use crate::easing::{EasingCurve, ease};
use crate::item::Tree;
use crate::values::{Color, Ctx};

/// How a change moves: over how long, along which curve, after how long a wait, how many
/// times and which way round. No duration is a jump; a negative one is a Behavior's, which
/// moves the way its own animation says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimSpec {
    pub ms: f32,
    pub easing: EasingCurve,
    /// ms before anything moves
    pub delay: f32,
    /// Slint's iteration-count; negative for ever
    pub iterations: i32,
    /// 0 normal, 1 reverse, 2 alternate, 3 alternate-reverse
    pub direction: u8,
    /// hold(): the transition moving it
    pub holder: Option<AnimId>,
}

impl Default for AnimSpec {
    fn default() -> AnimSpec {
        AnimSpec { ms: 0.0, easing: EasingCurve::default(), delay: 0.0, iterations: 1, direction: 0, holder: None }
    }
}

impl AnimSpec {
    /// A Behavior's: it moves the way its own animation says.
    pub fn follow() -> AnimSpec {
        AnimSpec { ms: -1.0, ..AnimSpec::default() }
    }
    /// A state change a running transition moves: the value is only aimed.
    pub fn hold(by: Option<AnimId>) -> AnimSpec {
        AnimSpec { ms: -2.0, holder: by, ..AnimSpec::default() }
    }
    pub fn is_hold(&self) -> bool {
        self.ms < -1.5
    }
}

/// How far back a delay's count may reach before the step that starts it: a frame or two
/// at the slowest, never an idle spell -- as a Timer's.
const FRESH_ASK: f64 = 0.1;

/// Which way iteration `k` runs: forwards, or from the end back to the start.
fn forwards(direction: u8, k: i32) -> bool {
    match direction {
        1 => false,          // reverse
        2 => k & 1 == 0,     // alternate
        3 => k & 1 == 1,     // alternate-reverse
        _ => true,
    }
}

/// Up to four floats: one for a real, two for a width's fraction and offset, four for a
/// colour.
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    pub(crate) cur: [f32; 4],
    pub(crate) from: [f32; 4],
    pub(crate) to: [f32; 4],
    /// ms since the delay ran out
    elapsed: f32,
    // The delay still to wait out, in ms, and the frame time it is counted from (< 0 until
    // the first step after it was set): on the frame clock, not by adding up dt, as a Timer
    // is. `asked` is the frame time the move was asked at, which the first step counts from
    // when it is fresh.
    delay: f32,
    delay_from: f64,
    delay_asked: f64,
    ms: f32,
    easing: EasingCurve,
    iterations: i32,
    direction: u8,
    pub(crate) n: u8,
    pub(crate) has: bool,
    pub(crate) running: bool,
}

impl Default for Anim {
    fn default() -> Anim {
        Anim { cur: [0.0; 4], from: [0.0; 4], to: [0.0; 4], elapsed: 0.0, delay: 0.0, delay_from: -1.0, delay_asked: -1.0, ms: 0.0, easing: EasingCurve::default(), iterations: 1, direction: 0, n: 0, has: false, running: false }
    }
}

impl Anim {
    /// Where it is and where it is heading, with nothing in between: the value a component
    /// starts with.
    pub fn set(&mut self, v: &[f32]) {
        self.n = v.len().min(4) as u8;
        for (i, &x) in v.iter().take(4).enumerate() {
            (self.cur[i], self.from[i], self.to[i]) = (x, x, x);
        }
        self.has = true;
        self.running = false;
    }

    /// Heads for `v`. The same target again changes nothing, so a binding recomputed to the
    /// value it already had does not restart anything. A new one starts from wherever the
    /// value is now and takes the whole duration again. The first target it is ever given,
    /// and any change with no duration, is a jump: nothing animates into the first frame.
    pub fn to(&mut self, t: &mut Tree, c: &Ctx, v: &[f32], spec: AnimSpec) {
        let n = v.len().min(4);
        if self.has && n == self.n as usize && self.to[..n] == v[..n] {
            return;
        }
        // ...and so is any change made while a view hands a reused copy its new row: what
        // it shows is another row, not a change.
        if !self.has || spec.ms <= 0.0 || spec.iterations == 0 || t.anim_snapping() {
            self.set(v);
            return;
        }
        self.start(t, c, v, spec);
    }

    /// From wherever the value is now to `v`, along the spec's curve (DIL's move()).
    pub(crate) fn start(&mut self, t: &mut Tree, c: &Ctx, v: &[f32], spec: AnimSpec) {
        self.n = v.len().min(4) as u8;
        for (i, &x) in v.iter().take(4).enumerate() {
            self.from[i] = self.cur[i];
            self.to[i] = x;
        }
        self.elapsed = 0.0;
        self.delay = spec.delay;
        self.delay_from = -1.0;
        self.delay_asked = if t.frame_serial() != 0 { c.time } else { -1.0 };
        self.ms = spec.ms;
        self.easing = spec.easing;
        self.iterations = spec.iterations;
        self.direction = spec.direction;
        self.running = true;
        t.want_next_frame();
    }

    /// Advances by the frame's `dt`. True when the value moved, which is the component's
    /// cue to write it and dirty what reads it.
    pub fn step(&mut self, t: &mut Tree, c: &Ctx) -> bool {
        if !self.running {
            return false;
        }
        let dt = c.dt;
        if self.delay > 0.0 && t.frame_serial() == 0 {
            // no frame clock (a program that never says a frame began): the dt it is given
            self.delay -= dt * 1000.0;
            if self.delay > 0.0 {
                t.want_frame_at(c.time + (self.delay / 1000.0) as f64);
                return false;
            }
            self.elapsed = -self.delay;
            self.delay = 0.0;
        } else if self.delay > 0.0 {
            // Still waiting out its delay. It sleeps until then, so fast frames may draw
            // meanwhile, and they step nothing here: measured on the frame clock, as a sum
            // of dt would come up short. Asked in this frame (a binding, before the
            // steps): this frame's dt counts, but no more than a frame or two of it. Asked
            // in the frame before, after its steps (a handler): from that frame. Older: a
            // call between frames after an idle spell, whose time is stale.
            let now = c.time;
            if self.delay_from < 0.0 {
                self.delay_from = if self.delay_asked < 0.0 || self.delay_asked == now {
                    now - (dt as f64).min(FRESH_ASK)
                } else if self.delay_asked < now && now - self.delay_asked <= FRESH_ASK {
                    self.delay_asked
                } else {
                    now
                };
            }
            let past = (now - self.delay_from) * 1000.0 - self.delay as f64;
            if past < -1e-3 {
                t.want_frame_at(c.time + -past / 1000.0);
                return false;
            }
            self.delay = 0.0;
            self.elapsed = if past > 0.0 { past as f32 } else { 0.0 }; // what this frame ran on past it
        } else {
            self.elapsed += dt * 1000.0;
        }
        // One that repeats forever keeps its time within two iterations (two, so an
        // alternate one stays on the same leg): a float of ms that only grew lost the
        // frame's dt to rounding.
        if self.iterations < 0 && self.ms > 0.0 && self.elapsed >= 2.0 * self.ms {
            self.elapsed %= 2.0 * self.ms;
        }
        let whole = if self.iterations > 0 { self.iterations } else { 1 };
        let at = if self.ms > 0.0 { self.elapsed / self.ms } else { whole as f32 };
        let n = self.n as usize;
        if self.iterations >= 0 && at >= whole as f32 {
            // exactly where the last iteration ends, not wherever float rounding leaves it
            let fwd = forwards(self.direction, whole - 1);
            for i in 0..n {
                self.cur[i] = if fwd { self.to[i] } else { self.from[i] };
            }
            self.running = false;
            return true;
        }
        let k = at as i32;
        let p = at - k as f32;
        let e = ease(&self.easing, if forwards(self.direction, k) { p } else { 1.0 - p });
        for i in 0..n {
            self.cur[i] = self.from[i] + (self.to[i] - self.from[i]) * e;
        }
        t.want_next_frame();
        true
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// The same place in other terms: an x whose item has just moved to another parent.
    /// Where it is, where it came from and where it was going all move by `d`, so nothing
    /// on the screen jumps.
    pub fn shift(&mut self, d: f32) {
        self.cur[0] += d;
        self.from[0] += d;
        self.to[0] += d;
    }

    pub fn current(&self) -> f32 {
        self.cur[0]
    }
}

/// A colour as four floats, premultiplied, so fading in from transparent does not pass
/// through a darker shade of the target on the way.
pub fn premul_split(c: Color) -> [f32; 4] {
    let a = ((c.v >> 24) & 0xFF) as f32;
    [(c.v & 0xFF) as f32 * a / 255.0, ((c.v >> 8) & 0xFF) as f32 * a / 255.0, ((c.v >> 16) & 0xFF) as f32 * a / 255.0, a]
}

pub fn premul_join(v: &[f32; 4]) -> Color {
    // (a float past a byte's ends stops at them; DIL adds the half first)
    let byte = |f: f32| -> u8 {
        let f = f + 0.5;
        if f <= 0.0 {
            0
        } else if f >= 255.0 {
            255
        } else {
            f as u8
        }
    };
    let a = v[3];
    if a <= 0.0 {
        return Color::rgba(0, 0, 0, 0);
    }
    Color::rgba(byte(v[0] * 255.0 / a), byte(v[1] * 255.0 / a), byte(v[2] * 255.0 / a), byte(a))
}

/// Taking a double -- what a .dil's real is -- as one float; it moves in floats, as
/// everything drawn does.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimReal(pub Anim);

impl AnimReal {
    /// (the tree is not asked anything: taken so that a value a Behavior's tree moves is
    /// written the same way)
    pub fn set(&mut self, _t: &mut Tree, v: f64) {
        self.0.set(&[v as f32]);
    }
    pub fn to(&mut self, t: &mut Tree, c: &Ctx, v: f64, spec: AnimSpec) {
        self.0.to(t, c, &[v as f32], spec);
    }
    pub fn value(&self) -> f32 {
        self.0.cur[0]
    }
    /// The same place in other terms: see [`Anim::shift`].
    pub fn shift(&mut self, d: f32) {
        self.0.shift(d);
    }
    pub fn current(&self) -> f32 {
        self.0.current()
    }
    pub fn step(&mut self, t: &mut Tree, c: &Ctx) -> bool {
        self.0.step(t, c)
    }
    pub fn running(&self) -> bool {
        self.0.running
    }
}

/// A width or a height: the fraction of the available space and the offset in dp, moved
/// together, so `50%` to `100% - 40` animates along a straight line.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimSize(pub Anim);

impl AnimSize {
    pub fn set(&mut self, _t: &mut Tree, frac: f64, off: f64) {
        self.0.set(&[frac as f32, off as f32]);
    }
    pub fn to(&mut self, t: &mut Tree, c: &Ctx, frac: f64, off: f64, spec: AnimSpec) {
        self.0.to(t, c, &[frac as f32, off as f32], spec);
    }
    pub fn frac(&self) -> f32 {
        self.0.cur[0]
    }
    pub fn off(&self) -> f32 {
        self.0.cur[1]
    }
    pub fn step(&mut self, t: &mut Tree, c: &Ctx) -> bool {
        self.0.step(t, c)
    }
    pub fn running(&self) -> bool {
        self.0.running
    }
}

/// Interpolated premultiplied.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimColor(pub Anim);

impl AnimColor {
    pub fn set(&mut self, _t: &mut Tree, c: Color) {
        self.0.set(&premul_split(c));
    }
    pub fn to(&mut self, t: &mut Tree, cx: &Ctx, c: Color, spec: AnimSpec) {
        self.0.to(t, cx, &premul_split(c), spec);
    }
    pub fn value(&self) -> Color {
        premul_join(&self.0.cur)
    }
    pub fn step(&mut self, t: &mut Tree, c: &Ctx) -> bool {
        self.0.step(t, c)
    }
    pub fn running(&self) -> bool {
        self.0.running
    }
}

// ---- Behavior ----

/// What `Behavior { }` itself holds: whether it is on. Everything else about it is the
/// animation written inside, and the AnimTree rdilc puts beside the property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behavior {
    pub enabled: bool,
}

impl Default for Behavior {
    fn default() -> Behavior {
        Behavior { enabled: true }
    }
}

/// How an [`AnimTree`] moves this frame: what `begin_step` tells the component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TreeStep {
    /// nothing more to step: whether the value moved since the last step
    Done(bool),
    /// along a curve: `step_curve`
    Curve,
    /// its Behavior's tree: tick it, then `end_tree_step`
    Tree(AnimId),
}

/// A property a Behavior moves through its own animation tree (dil_behavior.cpp). The
/// tree's property animations that name no target write into it, read where the property
/// is from it and ask it where the change is going; the component then writes the value
/// into the property, as it does for an Anim.
///
/// Retargeted while it runs, the tree starts again from where the value is; a
/// SpringAnimation keeps its velocity through that. A state's transition
/// naming the property takes over for that change, along its curve.
///
/// Where DIL's `step()` ticks the tree itself, here the component does, between
/// `begin_step` and `end_tree_step`: the tree's writes come back through the component's
/// own dispatch (D29), which this value is a member of.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimTree {
    pub a: Anim,
    root: Option<AnimId>,
    /// the transition holding it
    holder: Option<AnimId>,
    /// the Behavior's tree is moving it, rather than a curve
    tree: bool,
    /// a transition is moving it
    held: bool,
    /// ...and did, since the last step
    wrote: bool,
}

impl AnimTree {
    pub fn bind(&mut self, root: AnimId) {
        self.root = Some(root);
    }

    fn stop_tree(&mut self, t: &mut Tree) {
        if self.tree
            && let Some(r) = self.root
        {
            t.anim_stop(r);
        }
        self.tree = false;
    }

    pub fn set(&mut self, t: &mut Tree, v: &[f32]) {
        self.a.set(v);
        self.stop_tree(t);
        self.held = false;
    }

    pub fn to(&mut self, t: &mut Tree, c: &Ctx, v: &[f32], spec: AnimSpec) {
        let n = v.len().min(4);
        // A reused copy taking its new row: there at once, its tree stopped -- what it
        // shows is another row, not a change to animate.
        if t.anim_snapping() && !spec.is_hold() {
            self.stop_tree(t);
            self.held = false;
            self.a.set(v);
            self.wrote = true;
            return;
        }
        // a transition's: aimed, and moved by it
        if spec.is_hold() {
            if !self.a.has {
                self.set(t, v);
                return;
            }
            self.stop_tree(t);
            self.a.running = false;
            self.a.n = n as u8;
            self.a.to[..n].copy_from_slice(&v[..n]);
            self.held = true;
            self.holder = spec.holder;
            return;
        }
        // Aimed again where it is already going, a held value stays held: the transition
        // carries on.
        if self.held {
            let same = n == self.a.n as usize && self.a.to[..n] == v[..n];
            if same && self.holder.is_some_and(|h| t.anim_running(h)) {
                return;
            }
            self.held = false;
            if same {
                // its transition was stopped short: straight to where it was sent
                let to = self.a.to;
                self.a.cur[..n].copy_from_slice(&to[..n]);
                self.wrote = true;
                return;
            }
            // from where the transition left it
            if spec.ms > 0.0 && spec.iterations != 0 {
                self.a.start(t, c, v, spec);
                return;
            }
            if !(spec.ms < 0.0 && self.root.is_some()) {
                self.a.set(v);
                return;
            }
            for i in 0..n {
                self.a.to[i] = self.a.cur[i] + 1.0; // unlike `v`, so the Behavior's tree starts below
            }
        }
        // a curve: a jump, or a transition's animation taking over
        if spec.ms >= 0.0 || self.root.is_none() {
            if self.tree && self.root.is_some() {
                self.stop_tree(t);
                // From where the tree left it, along the transition's curve, whatever the
                // tree was heading for.
                if self.a.has && spec.ms > 0.0 && spec.iterations != 0 {
                    self.a.start(t, c, v, spec);
                    return;
                }
                // A jump (its Behavior switched off, a snap): straight to `v`. Anim::to
                // compares `v` with what it was heading for, which still holds where the
                // tree was going: sent there again, it kept the value where the tree was
                // stopped, for good.
                self.a.set(v);
                self.wrote = true;
                return;
            }
            self.a.to(t, c, v, spec);
            return;
        }
        if self.a.has && n == self.a.n as usize && self.a.to[..n] == v[..n] {
            return;
        }
        if !self.a.has {
            self.set(t, v);
            return;
        }
        self.a.n = n as u8;
        self.a.to[..n].copy_from_slice(&v[..n]);
        self.a.running = false; // the curve, if one was running, gives way to the tree
        self.tree = true;
        if let Some(r) = self.root {
            t.anim_restart(r);
        }
    }

    /// The start of DIL's step(): what is left for the component to do this frame.
    pub fn begin_step(&mut self) -> TreeStep {
        if self.held || self.wrote {
            let moved = self.wrote;
            self.wrote = false;
            if self.held {
                return TreeStep::Done(moved);
            }
            if moved && !self.tree && !self.a.running {
                return TreeStep::Done(true); // settled by to() since the last step
            }
        }
        match self.root.filter(|_| self.tree) {
            Some(r) => TreeStep::Tree(r),
            None => TreeStep::Curve,
        }
    }

    /// `TreeStep::Curve`: along its curve, as an Anim.
    pub fn step_curve(&mut self, t: &mut Tree, c: &Ctx) -> bool {
        self.a.step(t, c)
    }

    /// `TreeStep::Tree`, once the tree has been ticked.
    pub fn end_tree_step(&mut self, t: &Tree) {
        if !self.root.is_some_and(|r| t.anim_running(r)) {
            self.tree = false;
        }
    }

    pub fn running(&self, t: &Tree) -> bool {
        if self.held {
            return false; // the transition holding it is what runs
        }
        if self.tree { self.root.is_some_and(|r| t.anim_running(r)) } else { self.a.running }
    }

    // ---- what the tree's animations do with it (DIL's *_cb functions) ----

    pub fn write(&mut self, v: &[f32; 4]) {
        let n = self.a.n as usize;
        self.a.cur[..n].copy_from_slice(&v[..n]);
    }
    pub fn read(&self) -> [f32; 4] {
        self.a.cur
    }
    pub fn target(&self) -> [f32; 4] {
        self.a.to
    }
    /// A transition's animations write through this: only while the change they belong to
    /// holds the value, so an animation left running by a later, unrelated change moves
    /// nothing.
    pub fn held_write(&mut self, v: &[f32; 4]) {
        if !self.held {
            return;
        }
        self.write(v);
        self.wrote = true;
    }
    /// A PropertyAction jumps it to where it is going.
    pub fn held_jump(&mut self) {
        if !self.held {
            return;
        }
        let to = self.a.to;
        self.write(&to);
        self.wrote = true;
    }

    // ---- as a real, a size or a colour ----

    pub fn set_real(&mut self, t: &mut Tree, v: f64) {
        self.set(t, &[v as f32]);
    }
    pub fn to_real(&mut self, t: &mut Tree, c: &Ctx, v: f64, spec: AnimSpec) {
        self.to(t, c, &[v as f32], spec);
    }
    pub fn value(&self) -> f32 {
        self.a.cur[0]
    }
    /// Kept as (offset, fraction), so a NumberAnimation's `from` and `to`, which are dp,
    /// land on the offset.
    pub fn set_size(&mut self, t: &mut Tree, frac: f64, off: f64) {
        self.set(t, &[off as f32, frac as f32]);
    }
    pub fn to_size(&mut self, t: &mut Tree, c: &Ctx, frac: f64, off: f64, spec: AnimSpec) {
        self.to(t, c, &[off as f32, frac as f32], spec);
    }
    pub fn frac(&self) -> f32 {
        self.a.cur[1]
    }
    pub fn off(&self) -> f32 {
        self.a.cur[0]
    }
    pub fn set_color(&mut self, t: &mut Tree, c: Color) {
        self.set(t, &premul_split(c));
    }
    pub fn to_color(&mut self, t: &mut Tree, cx: &Ctx, c: Color, spec: AnimSpec) {
        self.to(t, cx, &premul_split(c), spec);
    }
    pub fn color(&self) -> Color {
        premul_join(&self.a.cur)
    }
}

/// A real a Behavior's tree moves: written as an [`AnimReal`] is.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimTreeReal(pub AnimTree);

impl AnimTreeReal {
    pub fn set(&mut self, t: &mut Tree, v: f64) {
        self.0.set_real(t, v);
    }
    pub fn shift(&mut self, d: f32) {
        self.0.a.shift(d);
    }
    pub fn current(&self) -> f32 {
        self.0.a.current()
    }
    pub fn to(&mut self, t: &mut Tree, c: &Ctx, v: f64, spec: AnimSpec) {
        self.0.to_real(t, c, v, spec);
    }
    pub fn value(&self) -> f32 {
        self.0.value()
    }
}

/// A width or a height a Behavior's tree moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimTreeSize(pub AnimTree);

impl AnimTreeSize {
    pub fn set(&mut self, t: &mut Tree, frac: f64, off: f64) {
        self.0.set_size(t, frac, off);
    }
    pub fn to(&mut self, t: &mut Tree, c: &Ctx, frac: f64, off: f64, spec: AnimSpec) {
        self.0.to_size(t, c, frac, off, spec);
    }
    pub fn frac(&self) -> f32 {
        self.0.frac()
    }
    pub fn off(&self) -> f32 {
        self.0.off()
    }
}

/// A colour a Behavior's tree moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimTreeColor(pub AnimTree);

impl AnimTreeColor {
    pub fn set(&mut self, t: &mut Tree, c: Color) {
        self.0.set_color(t, c);
    }
    pub fn to(&mut self, t: &mut Tree, cx: &Ctx, c: Color, spec: AnimSpec) {
        self.0.to_color(t, cx, c, spec);
    }
    pub fn value(&self) -> Color {
        self.0.color()
    }
}
