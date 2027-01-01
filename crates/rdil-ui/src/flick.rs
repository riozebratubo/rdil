//! Flickable, and the ScrollView built on it (dil_flick.h / dil_flick.cpp).
//!
//! Flickable: content larger than the viewport, dragged and flicked, with what
//! happens at the edges -- stop, drag past and spring back, or be thrown past and spring
//! back -- chosen by `boundsBehavior`. Its children are placed as an Item places them, in
//! the content's own coordinates, which move by contentX and contentY.
//!
//! ScrollView is one of these with DIL's own names and behaviour: one child, one axis,
//! `offset` for the position.
//!
//! What a flick coasts along is Android's, not a desktop toolkit's: the OverScroller spline in fling.rs,
//! so a list comes to rest where a Java one would. `friction` above zero takes an axis
//! back to an exponential decay.
//!
//! In rdil a Flickable is an item kind of its own (`Kind::Flickable`: a container, and
//! its state in the tree's side arena, DECISIONS D13), with the finger's handler attached.
//!
//! Not here yet: the bars (ScrollBar, ScrollIndicator), the wheel's line setting from the
//! system, and the hooks controls use (gone / born).

use crate::Cx;
use crate::container::Container;
use crate::fling;
use crate::input::{Dispatch, Fire, Handler, HandlerId, HandlerKind, Hook, InputEvent, PointerDevice, What, drag_threshold, grab_exclusive};
use crate::item::{ItemId, Kind, Tree};
use crate::layouts::Axis;
use crate::values::{Constraints, Ctx, Rect, Size, SizeMode, UNBOUNDED, Vec2, bounded, fit};
use rdil_core::Idx;
use rdil_render::draw::{ClipRect, DrawList};

/// A Flickable's state, in the tree's side arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlickId(pub(crate) Idx<Flickable>);

/// How far past its bounds content can be pulled or thrown, in dp.
const OVERSHOOT_LIMIT: f32 = 150.0;
/// A drag further past the bounds moves the content this share of the finger's distance,
/// so pulling it out feels like stretching something.
const DRAG_OVER_RESISTANCE: f32 = 0.5;
// Per second: how hard a flick carried past the bounds is braked, as a share of its speed,
// and how fast the content springs back, as a share of the way left. Exact exponentials,
// with the rates that give, frame for frame, what per-frame steps gave at 60 Hz, so every
// frame rate draws the same curve.
/// the distance braked to: v0 / 18
const OVERSHOOT_BRAKE: f32 = 18.0;
/// 60 ln(1 / 0.7)
const OVERSHOOT_BRAKE_RATE: f32 = 21.4008;
/// 60 ln(1 / (1 - 10 / 60))
const REBOUND_RATE: f32 = 10.9393;
/// The longest step the content's motion takes in one frame, in seconds.
const MAX_STEP: f32 = 1.0 / 30.0;

fn inside(pos: f32, max: f32) -> f32 {
    if pos < 0.0 {
        0.0
    } else if pos > max {
        max
    } else {
        pos
    }
}

/// How far into a timed motion -- a glide, a fling -- this frame is, in seconds. The first
/// step after it starts takes the frame's dt, held to MAX_STEP. Every step after that
/// reads the frame clock: summed dt is what the clock says only while every frame is a
/// full one at its own dt, and a frame that came late left the motion behind. A clock that
/// does not move still steps by dt.
fn motion_time(c: &Ctx, m: &mut Motion, t: f32, dt: f32) -> f32 {
    if !m.clocked {
        m.clocked = true;
        m.clock = c.time - (t + dt) as f64;
        return t + dt;
    }
    let by_clock = (c.time - m.clock) as f32;
    if by_clock > t { by_clock } else { t + dt }
}

/// The distance a stretch past a bound takes up: a finger pulling the content past an end
/// moves it `k` as far, and so does one pushing it back, so the content is back at the
/// bound exactly when the finger is back where it crossed. A move that crosses a bound is
/// split at it. `lo`..`hi` are the bounds.
fn stretched(mut pos: f32, mut d: f32, lo: f32, hi: f32, k: f32) -> f32 {
    if pos < lo {
        let back = (lo - pos) / k; // finger distance back to the bound
        if d <= back {
            return pos + d * k;
        }
        pos = lo;
        d -= back;
    } else if pos > hi {
        let back = (pos - hi) / k;
        if -d <= back {
            return pos + d * k;
        }
        pos = hi;
        d += back;
    }
    let to = pos + d;
    if to < lo {
        return lo + (to - lo) * k;
    }
    if to > hi {
        return hi + (to - hi) * k;
    }
    to
}

fn next_serial(s: f32) -> f32 {
    if s >= 16_777_215.0 { 0.0 } else { s + 1.0 }
}

/// Flickable.boundsBehavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bounds {
    /// the content never leaves its bounds
    StopAtBounds,
    /// a finger can pull it past, and it springs back
    DragOverBounds,
    /// a flick can carry it past, and it springs back
    OvershootBounds,
    /// both: default
    #[default]
    DragAndOvershootBounds,
}

/// Flickable.flickableDirection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// along each axis where the content is not the viewport's size
    #[default]
    Auto,
    Horizontal,
    Vertical,
    HorizontalAndVertical,
    /// AutoFlickIfNeeded: along each axis where the content is bigger than
    /// the viewport. On a ScrollView it keeps its axis and takes a drag only while the
    /// content runs past the viewport (a menu whose rows all fit is not pulled about).
    AutoIfNeeded,
}

/// One axis of motion.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// px
    pub pos: f32,
    /// px per second, positive towards the content's end
    pub vel: f32,
    /// where the content was last arranged
    pub placed: f32,
    pub dragging: bool,
    // On its way to a position of its choosing -- a view snapping to a row, or showing its
    // current one -- easing out over `dur` seconds.
    pub gliding: bool,
    from: f32,
    to: f32,
    t: f32,
    dur: f32,
    // Coasting along Android's fling curve: where the throw started, how far and how long
    // it runs, and how far into it the axis is.
    pub flinging: bool,
    f_from: f32,
    /// signed
    f_dist: f32,
    f_t: f32,
    f_dur: f32,
    /// the frame time a glide's or a fling's time counts from, once its first step has
    /// been taken
    clock: f64,
    clocked: bool,
    /// The end the last step worked against (-1: none yet): an end that came nearer under
    /// an axis at rest puts it there at once.
    seen_max: f32,
}

impl Default for Motion {
    fn default() -> Motion {
        Motion { pos: 0.0, vel: 0.0, placed: 0.0, dragging: false, gliding: false, from: 0.0, to: 0.0, t: 0.0, dur: 0.0, flinging: false, f_from: 0.0, f_dist: 0.0, f_t: 0.0, f_dur: 0.0, clock: 0.0, clocked: false, seen_max: -1.0 }
    }
}

impl Motion {
    /// Whatever was moving it, stopped where it stands.
    pub(crate) fn halt(&mut self) {
        self.vel = 0.0;
        self.gliding = false;
        self.flinging = false;
    }

    /// A glide under way, now headed for `to`.
    pub(crate) fn retarget(&mut self, to: f32) {
        self.to = to;
    }

    /// Moves the axis to `to` over `seconds`, stopping whatever motion it had; a finger on
    /// the content stops it. Says whether a frame is wanted for it.
    pub fn glide(&mut self, to: f32, seconds: f32) -> bool {
        self.halt();
        if seconds <= 0.0 || (to - self.pos).abs() < 0.5 {
            self.pos = to;
            self.gliding = false;
            return false;
        }
        self.gliding = true;
        self.from = self.pos;
        self.to = to;
        self.t = 0.0;
        self.dur = seconds;
        self.clocked = false;
        true
    }
}

/// Pull to refresh's look, asked of the style (DIL's `dil::pull`).
pub mod pull {
    pub use super::PullLook as Look;
    use crate::cx::Cx;

    /// The style's look. A static, so that an app with nothing to pull has none of the
    /// theme's part in it (rdil_core::used::Late).
    static LOOK: rdil_core::used::Late<fn(&Cx) -> Look> = rdil_core::used::Late::new();

    pub(crate) fn has_look() -> bool {
        LOOK.get().is_some()
    }

    /// Where the look comes from: a style gives its Theme's pull* knobs (DIL's
    /// set_look_source; here the context's, registered by the theme module's init, D60).
    pub fn set_look_source(_: &mut Cx, source: fn(&Cx) -> Look) {
        LOOK.set(source);
    }

    /// The look in force.
    pub fn look(cx: &Cx) -> Look {
        LOOK.get().map_or_else(Look::default, |f| f(cx))
    }
}

/// How a Flickable with `pullToRefresh` draws and measures its pull.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PullLook {
    /// 0: Material's -- the content stays put and a disc with a spinner comes down over
    /// it, following the finger at half its speed. 1: iOS's -- the content itself is
    /// pulled down and a spinner shows in the gap.
    pub mode: i32,
    /// dp: let go past this, it refreshes
    pub threshold: f32,
    /// dp: no further than this
    pub max: f32,
    /// dp: the disc (mode 0)
    pub size: f32,
    /// dp: the spinner's line
    pub stroke: f32,
    /// dp: the spinner's width across
    pub spinner: f32,
    pub disc: u32,
    pub arc: u32,
}

impl Default for PullLook {
    fn default() -> PullLook {
        PullLook { mode: 0, threshold: 80.0, max: 120.0, size: 40.0, stroke: 3.0, spinner: 24.0, disc: 0xFFFF_FFFF, arc: 0xFF67_50A4 }
    }
}

/// What makes a Flickable a ScrollView: one child, one axis, padding round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollViewOptions {
    pub axis: Axis,
    pub padding: f32,
}

#[derive(Clone, Debug)]
pub struct Flickable {
    /// contentWidth and contentHeight as written, in px; < 0 is not written, and then the
    /// content is as big as the children's extent.
    pub content_width: f32,
    pub content_height: f32,
    pub bounds_behavior: Bounds,
    /// Set on a view that hands a drag towards an end it is at to whatever holding it
    /// scrolls along that axis too, rather than pulling itself past (Android's nested
    /// scrolling).
    pub nested_hand_off: bool,
    /// Set on a view that brings a caret into sight sideways too ([`Tree::flick_reveal`]):
    /// a TextArea's own, whose lines do not wrap. Off, a reveal only ever scrolls up and
    /// down -- a pager's row must not be nudged across by a field on one of its pages
    /// taking the focus.
    pub reveal_h: bool,
    /// Set by a control that takes a pull down at the top for itself: a drag down at the
    /// start is this view's and goes past it even when it stops at its bounds. A count.
    pub nested_pull_top: i32,
    /// How much of a wheel turned back at the start such a control still takes, in dp
    /// (LargeTopAppBar: what it has shrunk by): contentY goes below 0 by no more than that,
    /// for the control to put back in the same frame. 0: a wheel at the start is whatever
    /// holds this view's.
    pub nested_wheel_top: f32,
    /// Counts the vertical wheel notches taken: a wheel leaves no motion behind, so this is
    /// how such a control tells one from the app scrolling the view.
    pub wheels_y: i32,
    // Pull to refresh: on, a drag down at the top end pulls; let go past the threshold and
    // refresh_count() moves on -- what `onRefresh` hears -- and the indicator holds at the
    // threshold for as long as `refreshing` (the app's) says, then goes.
    pub pull_refresh: bool,
    pub refreshing: bool,
    pub pull_paints: bool,
    /// where the pull's look comes from (a style's); the default is Material's
    pub pull_look: PullLook,
    pub flickable_direction: Direction,
    pub interactive: bool,
    /// acceptedButtons: the mouse buttons a drag scrolls it with, as button bits. A
    /// finger and the wheel scroll it whatever this says.
    pub accepted_buttons: i32,
    // In dp per second squared and dp per second. The velocities are Android's, from
    // ViewConfiguration: a lift slower than the minimum throws nothing, and anything above
    // the maximum is clamped to it.
    pub flick_deceleration: f32,
    pub maximum_flick_velocity: f32,
    pub minimum_flick_velocity: f32,
    /// Above zero, the axis leaves Android's fling curve and slows by this share of its
    /// speed each second instead.
    pub friction: f32,
    /// A wheel notch moves the content this share of the viewport.
    pub wheel_step: f32,
    /// The horizontal axis runs right to left on screen: the content starts at the right,
    /// and contentX reads follows there.
    pub flip_x: bool,
    /// a ScrollView's own
    pub scroll: Option<ScrollViewOptions>,
    pub(crate) h: Motion,
    pub(crate) v: Motion,
    pub(crate) content: Size,
    pub(crate) viewport: Rect,
    /// contentWidth and contentHeight as they were when the content was last placed
    pub(crate) placed_cw: f32,
    pub(crate) placed_ch: f32,
    /// A ScrollView's offset was written since the last tick: tick() puts it inside the
    /// content rather than springing it back.
    written_x: bool,
    written_y: bool,
    /// contentX or contentY was written: a ListView on its way to the current row stops
    /// going there.
    pub(crate) content_written: bool,
    /// the display scale the positions are in the pixels of
    pos_scale: f32,
    serial: f32,
    // Pull to refresh: how far pulled (px), whether a refresh was just asked for and the
    // app has not said `refreshing` yet (and for how long), how many were asked for, the
    // spinner's turn.
    pull: f32,
    pull_pending: bool,
    pull_wait: f32,
    refresh_count: u32,
    spin: f32,
    /// counts wheel notches taken: the bars watch it to show for a wheel
    pub(crate) wheel_serial: u32,
    /// Controls that hold this view by its handle (`property element`) hear when it goes
    /// (D62): each control's root and what it runs. [`Tree::flick_on_gone`].
    gone: Vec<(ItemId, Fire)>,
    /// a ScrollBar or a ScrollIndicator along each axis, which attach themselves
    pub(crate) bar_v: Option<ItemId>,
    pub(crate) bar_h: Option<ItemId>,
}

impl Default for Flickable {
    fn default() -> Flickable {
        Flickable {
            content_width: -1.0,
            content_height: -1.0,
            bounds_behavior: Bounds::DragAndOvershootBounds,
            nested_hand_off: false,
            reveal_h: false,
            nested_pull_top: 0,
            nested_wheel_top: 0.0,
            wheels_y: 0,
            pull_refresh: false,
            refreshing: false,
            pull_paints: true,
            pull_look: PullLook::default(),
            flickable_direction: Direction::Auto,
            interactive: true,
            accepted_buttons: 1,
            flick_deceleration: 1500.0,
            maximum_flick_velocity: 8000.0,
            minimum_flick_velocity: 50.0,
            friction: 0.0,
            wheel_step: 0.15,
            flip_x: false,
            scroll: None,
            h: Motion::default(),
            v: Motion::default(),
            content: Size::default(),
            viewport: Rect::default(),
            placed_cw: -1.0,
            placed_ch: -1.0,
            written_x: false,
            written_y: false,
            content_written: false,
            pos_scale: 0.0,
            serial: 0.0,
            pull: 0.0,
            pull_pending: false,
            pull_wait: 0.0,
            refresh_count: 0,
            spin: 0.0,
            wheel_serial: 0,
            gone: Vec::new(),
            bar_v: None,
            bar_h: None,
        }
    }
}

impl Flickable {
    // ---- where the content is ----
    //
    // px from the content's start; negative, or past the end, while it is pulled or thrown
    // beyond its bounds.

    pub fn content_x(&self) -> f32 {
        if self.flip_x { -self.h.pos - self.viewport.w } else { self.h.pos }
    }
    pub fn content_y(&self) -> f32 {
        self.v.pos
    }
    pub fn origin_x(&self) -> f32 {
        if self.flip_x { -self.content.w } else { 0.0 }
    }
    /// How big the content is, as of the last time it was placed, in px.
    pub fn content_size(&self) -> Size {
        self.content
    }
    /// The rectangle the content is seen through: the frame, less a ScrollView's padding.
    pub fn viewport(&self) -> Rect {
        self.viewport
    }
    pub fn max_x(&self) -> f32 {
        (self.content.w - self.viewport.w).max(0.0)
    }
    pub fn max_y(&self) -> f32 {
        (self.content.h - self.viewport.h).max(0.0)
    }

    // ---- what it reports ----

    /// Right to left (flip_x), the left end -- atXBeginning -- is the content's end.
    pub fn at_x_beginning(&self) -> bool {
        if self.flip_x { self.h.pos >= self.max_x() - 0.01 } else { self.h.pos <= 0.01 }
    }
    pub fn at_x_end(&self) -> bool {
        if self.flip_x { self.h.pos <= 0.01 } else { self.h.pos >= self.max_x() - 0.01 }
    }
    pub fn at_y_beginning(&self) -> bool {
        self.v.pos <= 0.01
    }
    pub fn at_y_end(&self) -> bool {
        self.v.pos >= self.max_y() - 0.01
    }
    /// Moving includes springing back from past a bound.
    pub fn moving_h(&self) -> bool {
        self.h.dragging || self.h.vel != 0.0 || self.h.pos < -0.01 || self.h.pos > self.max_x() + 0.01
    }
    pub fn moving_v(&self) -> bool {
        self.v.dragging || self.v.vel != 0.0 || self.v.pos < -0.01 || self.v.pos > self.max_y() + 0.01
    }
    pub fn moving(&self) -> bool {
        self.moving_h() || self.moving_v()
    }
    pub fn flicking_h(&self) -> bool {
        !self.h.dragging && self.h.vel != 0.0
    }
    pub fn flicking_v(&self) -> bool {
        !self.v.dragging && self.v.vel != 0.0
    }
    pub fn flicking(&self) -> bool {
        self.flicking_h() || self.flicking_v()
    }
    pub fn dragging_h(&self) -> bool {
        self.h.dragging
    }
    pub fn dragging_v(&self) -> bool {
        self.v.dragging
    }
    pub fn dragging(&self) -> bool {
        self.h.dragging || self.v.dragging
    }
    /// px per second
    pub fn horizontal_velocity(&self) -> f32 {
        self.h.vel
    }
    pub fn vertical_velocity(&self) -> f32 {
        self.v.vel
    }
    // visibleArea: where the viewport is over the content, and how much of it shows, each
    // as a share of the content.
    pub fn visible_x_position(&self) -> f32 {
        if self.content.w <= 0.0 {
            return 0.0;
        }
        // from the left, as contentX measures it: right to left, the content's start is at its
        // right
        if self.flip_x { (self.content.w - self.h.pos - self.viewport.w) / self.content.w } else { self.h.pos / self.content.w }
    }
    pub fn visible_width_ratio(&self) -> f32 {
        if self.content.w > 0.0 { (self.viewport.w / self.content.w).min(1.0) } else { 1.0 }
    }
    pub fn visible_y_position(&self) -> f32 {
        if self.content.h > 0.0 { self.v.pos / self.content.h } else { 0.0 }
    }
    /// The bar attached to it across that axis, if any (DIL's Flickable::bar).
    pub fn bar(&self, vertical: bool) -> Option<ItemId> {
        if vertical { self.bar_v } else { self.bar_h }
    }
    pub fn visible_height_ratio(&self) -> f32 {
        if self.content.h > 0.0 { (self.viewport.h / self.content.h).min(1.0) } else { 1.0 }
    }
    /// Different after every frame the content moved in: what generated code polls.
    pub fn scroll_serial(&self) -> f32 {
        self.serial
    }
    pub fn pull_px(&self) -> f32 {
        self.pull
    }
    pub fn refresh_count(&self) -> i32 {
        self.refresh_count as i32
    }
    /// the spinner's turn while refreshing, in turns
    pub fn pull_spin(&self) -> f32 {
        self.spin
    }
    /// How far the pull has gone, 0..1 of the threshold (more past it).
    pub fn pull_progress(&self, c: &Ctx) -> f32 {
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        if self.pull_look.threshold > 0.0 { self.pull / (self.pull_look.threshold * dp) } else { 0.0 }
    }

    /// Whether the content can move along an axis now.
    /// A ScrollView: its one axis, always -- or, written Flickable.AutoFlickIfNeeded,
    /// only while the content runs past the viewport along it.
    pub fn can_flick_h(&self) -> bool {
        let over = self.content.w - self.viewport.w;
        if let Some(s) = self.scroll {
            return s.axis == Axis::Horizontal && (self.flickable_direction != Direction::AutoIfNeeded || over > 0.5);
        }
        match self.flickable_direction {
            Direction::Horizontal | Direction::HorizontalAndVertical => true,
            Direction::Vertical => false,
            Direction::Auto => over.abs() > 0.5,
            Direction::AutoIfNeeded => over > 0.5,
        }
    }
    pub fn can_flick_v(&self) -> bool {
        let over = self.content.h - self.viewport.h;
        if let Some(s) = self.scroll {
            return s.axis == Axis::Vertical && (self.flickable_direction != Direction::AutoIfNeeded || over > 0.5);
        }
        match self.flickable_direction {
            Direction::Vertical | Direction::HorizontalAndVertical => true,
            Direction::Horizontal => false,
            Direction::Auto => over.abs() > 0.5,
            Direction::AutoIfNeeded => over > 0.5,
        }
    }

    fn allows_drag_over(&self) -> bool {
        matches!(self.bounds_behavior, Bounds::DragOverBounds | Bounds::DragAndOvershootBounds)
    }
    fn allows_overshoot(&self) -> bool {
        matches!(self.bounds_behavior, Bounds::OvershootBounds | Bounds::DragAndOvershootBounds)
    }

    /// A ScrollView's `offset`: contentY, or contentX when horizontal. In device px.
    pub fn offset(&self) -> f32 {
        if self.scroll.is_some_and(|s| s.axis == Axis::Horizontal) { self.content_x() } else { self.content_y() }
    }
    pub fn max_offset(&self) -> f32 {
        if self.scroll.is_some_and(|s| s.axis == Axis::Horizontal) { self.max_x() } else { self.max_y() }
    }

    /// The position moved since the content was placed, or a content size was written
    /// since: no binding's geometry either, so nothing marks the view for it.
    fn placement_stale(&self) -> bool {
        self.h.pos != self.h.placed || self.v.pos != self.v.placed || self.content_width != self.placed_cw || self.content_height != self.placed_ch
    }

    /// Whether an axis is `h` (the pull and the bounds ask).
    fn max_of(&self, vertical: bool) -> f32 {
        if vertical { self.max_y() } else { self.max_x() }
    }

    /// A throw, the way Android measures one: too slow and nothing is left behind, too
    /// fast and it is clamped, and in between the OverScroller spline says how far it goes
    /// and how long it takes. An axis that has opted out of the curve -- `friction` above
    /// zero -- just keeps the velocity and decays it in step().
    fn start_fling(&mut self, c: &Ctx, vertical: bool, mut v: f32) {
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let top = self.maximum_flick_velocity * dp;
        let (max, friction, min) = (self.max_of(vertical), self.friction, self.minimum_flick_velocity);
        let m = if vertical { &mut self.v } else { &mut self.h };
        m.gliding = false;
        m.flinging = false;
        v = fit(v, -top, top);
        if v.abs() < min * dp {
            m.vel = 0.0;
            return;
        }
        m.vel = v;
        // Thrown from past a bound back towards the content: OverScroller's
        // startAfterEdge() flings it in when the throw would carry it past the bound, and
        // otherwise only springs it back.
        let over = if m.pos < 0.0 {
            -m.pos
        } else if m.pos > max {
            m.pos - max
        } else {
            0.0
        };
        if friction > 0.0 {
            if over > 0.0 && v.abs() / friction <= over {
                m.vel = 0.0; // how far the decay carries it
            }
            return;
        }
        m.f_from = m.pos;
        m.f_dur = fling::duration(v.abs(), dp);
        m.f_dist = fling::distance(v.abs(), dp) * if v > 0.0 { 1.0 } else { -1.0 };
        m.f_t = 0.0;
        m.clocked = false;
        m.flinging = m.f_dur > 0.0;
        if over > 0.0 && m.f_dist.abs() <= over {
            m.flinging = false;
            m.vel = 0.0;
        }
    }

    fn step(&mut self, c: &Ctx, vertical: bool, mut max: f32, can: bool) {
        let (drag_over, overshoot, friction, decel) = (self.allows_drag_over(), self.allows_overshoot(), self.friction, self.flick_deceleration);
        let m = if vertical { &mut self.v } else { &mut self.h };
        // An extent that is not a number made the position NaN in the formulas below, and
        // from NaN none of them comes back. Such a position starts over at the top.
        if !max.is_finite() {
            max = 0.0;
        }
        if !m.pos.is_finite() || !m.vel.is_finite() {
            m.pos = 0.0;
            m.halt();
        }
        // The content got shorter or the viewport taller under an axis at rest: it is put
        // at the new end at once, as usual, Immediate when nothing moves it. Only a
        // finger or a throw past an end springs back.
        if !m.dragging && !m.gliding && !m.flinging && m.vel == 0.0 && m.seen_max >= 0.0 && max < m.seen_max && m.pos > max && m.pos <= m.seen_max + 0.5 {
            m.pos = max;
        }
        m.seen_max = max;
        if m.dragging {
            m.gliding = false;
            m.flinging = false;
            return; // the finger moves it; see drag_by()
        }
        // A finger held still past an end asks for no frames, so the first one after it
        // lifts can come hundreds of milliseconds after the last. No step moves it further
        // than one at MAX_STEP would.
        let dt = c.dt.min(MAX_STEP);
        // easing out towards where it was sent
        if m.gliding {
            m.t = motion_time(c, m, m.t, dt);
            let u = if m.t >= m.dur { 1.0 } else { m.t / m.dur };
            let e = 1.0 - (1.0 - u) * (1.0 - u) * (1.0 - u);
            m.pos = m.from + (m.to - m.from) * e;
            m.vel = 0.0;
            if u >= 1.0 {
                m.gliding = false;
            }
            return;
        }
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        if !can {
            m.vel = 0.0;
            m.flinging = false;
            m.pos = inside(m.pos, max);
            return;
        }
        let below = m.pos < 0.0;
        let above = m.pos > max;
        // A throw from past a bound back into the content goes on into it: the curve or
        // the decay has it, not the spring.
        let heading_in = if m.flinging { (below && m.f_dist > 0.0) || (above && m.f_dist < 0.0) } else { (below && m.vel > 0.0) || (above && m.vel < 0.0) };
        if (below || above) && !heading_in {
            let bound = if below { 0.0 } else { max };
            // Past a bound the spring has it, not the curve: whatever speed the curve had
            // reached is what the brake below works on.
            m.flinging = false;
            // Past a bound it may not be past at all: straight back.
            if !drag_over && !overshoot {
                m.pos = bound;
                m.vel = 0.0;
                return;
            }
            // A flick still carrying it further out is braked hard -- where a flick may
            // carry it past at all; DragOverBounds only lets a finger pull it...
            if overshoot && ((below && m.vel < 0.0) || (above && m.vel > 0.0)) {
                // v(t) = v0 e^(-kt), exact, so any frame rate draws one curve
                let decay = (-OVERSHOOT_BRAKE_RATE * dt).exp();
                m.pos += m.vel * (1.0 - decay) / OVERSHOOT_BRAKE;
                m.vel *= decay;
                let limit = OVERSHOOT_LIMIT * dp;
                if m.pos < -limit {
                    m.pos = -limit;
                    m.vel = 0.0;
                }
                if m.pos > max + limit {
                    m.pos = max + limit;
                    m.vel = 0.0;
                }
                if m.vel.abs() < 20.0 * dp {
                    m.vel = 0.0;
                }
                return;
            }
            // ...and then it springs back, quickly at first and gently at the end.
            m.vel = 0.0;
            m.pos = bound + (m.pos - bound) * (-REBOUND_RATE * dt).exp();
            if (bound - m.pos).abs() < 0.5 {
                m.pos = bound;
            }
            return;
        }
        // Coasting along Android's curve. The spline says where the content is as a share
        // of the whole throw, and how fast it is going there; the end the throw heads for,
        // once the curve runs into it, takes it over -- stopping it, or handing the speed
        // to the overshoot brake on the next frame.
        if m.flinging {
            m.f_t = motion_time(c, m, m.f_t, dt);
            let u = if m.f_dur > 0.0 { m.f_t / m.f_dur } else { 1.0 };
            let (share, speed) = fling::sample(u);
            let to = m.f_from + m.f_dist * share;
            m.vel = if m.f_dur > 0.0 { speed * m.f_dist / m.f_dur } else { 0.0 };
            if u >= 1.0 {
                m.flinging = false;
                m.vel = 0.0;
            }
            if if m.f_dist > 0.0 { to > max } else { to < 0.0 } {
                m.flinging = false;
                if overshoot {
                    // Onto the edge, at the speed the curve had reached, never the whole
                    // rest of the throw, and the part of this step after the curve crossed
                    // it spent in the brake above.
                    let edge = if m.f_dist > 0.0 { max } else { 0.0 };
                    let span = to - m.pos;
                    let past = if span != 0.0 { ((to - edge) / span).clamp(0.0, 1.0) } else { 0.0 };
                    let rest = (-OVERSHOOT_BRAKE_RATE * dt * past).exp();
                    m.pos = edge + m.vel * (1.0 - rest) / OVERSHOOT_BRAKE;
                    m.vel *= rest;
                } else {
                    m.pos = inside(to, max);
                    m.vel = 0.0;
                }
                return;
            }
            m.pos = to;
            return;
        }
        if m.vel == 0.0 {
            return;
        }
        if friction > 0.0 {
            // v(t) = v0 e^(-friction t), stepped exactly
            let decay = (-friction * dt).exp();
            m.pos += m.vel * (1.0 - decay) / friction;
            m.vel *= decay;
            if m.vel.abs() < 8.0 * dp {
                m.vel = 0.0;
            }
        } else {
            // Constant deceleration, its distance worked out rather than stepped, so a
            // step that brings it to rest stops it where it would have.
            let a = decel * dp;
            let s = if m.vel > 0.0 { 1.0 } else { -1.0 };
            if a <= 0.0 {
                m.pos += m.vel * dt;
            } else if m.vel.abs() <= a * dt {
                m.pos += m.vel * m.vel / (2.0 * a) * s;
                m.vel = 0.0;
            } else {
                m.pos += m.vel * dt - s * a * dt * dt * 0.5;
                m.vel -= s * a * dt;
            }
        }
        // An end it may not be thrown past stops it.
        if !overshoot && !heading_in && (m.pos < 0.0 || m.pos > max) {
            m.pos = inside(m.pos, max);
            m.vel = 0.0;
        }
    }

    /// A vertical drag's `delta` (finger px, down positive) at the top end, while pulling
    /// to refresh: true when the pull took it all. The second answer: a frame is wanted.
    fn pull_drag(&mut self, c: &Ctx, delta: f32, max: f32) -> (bool, bool) {
        let l = self.pull_look;
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let mx = l.max * dp;
        if l.mode == 1 {
            // iOS: the content itself comes down, stretched as any pull past the start is,
            // even in a view that stops at its bounds.
            let d = -delta;
            if self.v.pos < 0.0 || (self.v.pos <= 0.0 && d < 0.0) {
                self.v.pos = stretched(self.v.pos, d, 0.0, max, DRAG_OVER_RESISTANCE).max(-mx).min(max);
                self.pull = (-self.v.pos).max(0.0);
                return (true, true);
            }
            self.pull = 0.0;
            return (false, false);
        }
        // Material: the content stays, and the indicator follows the finger at half its
        // speed; going back up takes the pull in first.
        if delta > 0.0 && self.v.pos <= 0.0 {
            self.pull = (self.pull + delta * 0.5).min(mx);
            return (true, true);
        }
        if delta < 0.0 && self.pull > 0.0 {
            let need = self.pull * 2.0;
            if -delta <= need {
                self.pull += delta * 0.5;
                return (true, true);
            }
            self.pull = 0.0;
            // what is left of the move scrolls the content
            let rest = delta + need;
            self.v.pos = inside(self.v.pos - rest, max);
            return (true, false);
        }
        (false, false)
    }

    /// Settling: the indicator (or the iOS gap) goes back, or holds at the threshold while
    /// refreshing. (it moved the content itself, a frame is wanted)
    fn pull_tick(&mut self, c: &Ctx) -> (bool, bool) {
        if !self.pull_refresh {
            self.pull = 0.0;
            self.pull_pending = false;
            return (false, false);
        }
        let l = self.pull_look;
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let dt = if c.dt > 0.0 { c.dt.min(0.1) } else { 0.016 };
        let mut want = false;
        if self.refreshing {
            self.pull_pending = false;
        } else if self.pull_pending {
            self.pull_wait += dt;
            if self.pull_wait > 0.5 {
                self.pull_pending = false; // asked for, and the app never said it was refreshing
            }
        }
        let holding = self.refreshing || self.pull_pending;
        let hold = if holding { l.threshold * dp } else { 0.0 };
        if holding {
            self.spin += dt * 1.1;
            self.spin -= self.spin.floor();
            want = true;
        }
        if self.v.dragging {
            return (false, want);
        }
        if l.mode == 1 {
            // the content rests with the gap open while refreshing -- also when the app
            // began the refresh with the list at its top and no pull: the gap stayed shut
            // and the spinner was drawn half above the list's edge (controls audit
            // 2027-01-01). Scrolled down, the list is left where it is.
            if holding && (self.v.pos < 0.0 || (self.refreshing && self.v.pos == 0.0)) && !self.v.flinging {
                self.v.vel = 0.0;
                self.v.pos = -hold + (self.v.pos + hold) * (-12.0 * dt).exp();
                if (self.v.pos + hold).abs() < 0.5 {
                    self.v.pos = -hold;
                }
                self.pull = -self.v.pos;
                return (true, true);
            }
            self.pull = (-self.v.pos).max(0.0);
            return (false, want);
        }
        if self.pull != hold {
            self.pull = hold + (self.pull - hold) * (-12.0 * dt).exp();
            if (self.pull - hold).abs() < 0.5 {
                self.pull = hold;
            }
            want = true;
        }
        (false, want)
    }

    /// The finger moved `delta` px along an axis.
    fn drag_by(&mut self, c: &Ctx, vertical: bool, delta: f32, max: f32) -> bool {
        if self.pull_refresh && vertical {
            let (took, want) = self.pull_drag(c, delta, max);
            if took {
                return want;
            }
        }
        // The content follows the finger: a finger moving down moves the content down,
        // which takes the position back towards the start.
        let d = -delta;
        let (drag_over, nested_top) = (self.allows_drag_over(), self.nested_pull_top);
        let limit = OVERSHOOT_LIMIT * if c.scale > 0.0 { c.scale } else { 1.0 };
        let m = if vertical { &mut self.v } else { &mut self.h };
        if !drag_over {
            // A control above takes the pull at the top: the content goes past its start
            // for it, freely, as far as the limit.
            if nested_top > 0 && vertical && m.pos + d < 0.0 {
                m.pos = fit(m.pos + d, -limit, max);
                return false;
            }
            m.pos = inside(m.pos + d, max);
            return false;
        }
        // Past a bound the finger stretches it, both ways (see stretched()).
        m.pos = fit(stretched(m.pos, d, 0.0, max, DRAG_OVER_RESISTANCE), -limit, max + limit);
        false
    }
}

/// The finger: a filter, so it hears presses its children take, and takes the gesture over
/// once it is a drag along an axis the content can move on.
#[derive(Clone, Debug)]
pub struct FlickHandler {
    point: i32,
    dragging: bool,
    /// a second finger came down before a drag began
    multi: bool,
    last: Vec2,
}

impl Default for FlickHandler {
    fn default() -> FlickHandler {
        FlickHandler { point: -1, dragging: false, multi: false, last: Vec2::default() }
    }
}

impl FlickHandler {
    /// A drag already under way keeps its finger -- except from a pinch, as
    /// Flickable lets a PinchHandler have it: a second finger landing a moment after the
    /// first had started to scroll is a zoom.
    pub(crate) fn approves_takeover(&self, taker: HandlerKind) -> bool {
        !self.dragging || taker == HandlerKind::Pinch
    }
}

/// Read, where the content is; written, a move to there as it is let go, which a finger
/// then moves on from.
#[derive(Debug)]
pub struct ContentTo<'a> {
    tree: &'a mut Tree,
    id: ItemId,
    at: f32,
    y: bool,
    wrote: bool,
}

impl std::ops::Deref for ContentTo<'_> {
    type Target = f32;
    fn deref(&self) -> &f32 {
        &self.at
    }
}

impl std::ops::DerefMut for ContentTo<'_> {
    fn deref_mut(&mut self) -> &mut f32 {
        self.wrote = true;
        &mut self.at
    }
}

impl Drop for ContentTo<'_> {
    fn drop(&mut self) {
        if self.wrote {
            if self.y { self.tree.set_content_y(self.id, self.at) } else { self.tree.set_content_x(self.id, self.at) }
        }
    }
}

impl Tree {
    /// A Flickable.
    pub fn create_flickable(&mut self, f: Flickable) -> ItemId {
        let scroll = f.scroll.is_some();
        let mut f = f;
        f.pull_look = self.pull_look; // the style's, as it is now
        let payload = FlickId(self.flicks.insert(f));
        let id = self.create(Kind::Flickable(Container::default(), payload));
        // The controls looking for a view inside them look again (D62: delivered later in
        // the frame; DIL's are told from the constructor and look later themselves).
        let born: Vec<Fire> = self.flick_born.iter().map(|b| b.1).collect();
        self.notes.extend(born.into_iter().map(|f| (f, crate::input::Args::None)));
        if let Some(n) = self.get_mut(id) {
            n.h_mode = SizeMode::Fill;
        }
        // Pulled past its ends and thrown past them, springing back, as every view is; a
        // ScrollView clips.
        if scroll && let Some(Kind::Flickable(k, _)) = self.get_mut(id).map(|n| &mut n.kind) {
            k.clip = true;
        }
        let mut h = Handler::tap(crate::tap::TapHandler::default());
        crate::input::making::<FlickHandler>();
        (h.kind, h.filters, h.item_like, h.what) = (HandlerKind::Flick, true, true, What::Flick(FlickHandler::default()));
        self.attach_handler(id, h);
        self.watch_placement(id); // a finger moves the content between layouts
        id
    }

    /// A clipping viewport over one oversized child, along one axis: DIL's own names on a
    /// Flickable.
    pub fn create_scroll_view(&mut self, axis: Axis, padding: f32) -> ItemId {
        self.create_flickable(Flickable { scroll: Some(ScrollViewOptions { axis, padding }), ..Flickable::default() })
    }

    pub(crate) fn flick_id(&self, id: ItemId) -> Option<FlickId> {
        match self.get(id)?.kind {
            Kind::Flickable(_, f) => Some(f),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn flickable(&self, id: ItemId) -> Option<&Flickable> {
        if <Flickable as rdil_core::used::Optional>::used().on() { self.flickable_made(id) } else { None }
    }

    fn flickable_made(&self, id: ItemId) -> Option<&Flickable> {
        self.flicks.get(self.flick_id(id)?.0)
    }

    #[inline(always)]
    pub fn flickable_mut(&mut self, id: ItemId) -> Option<&mut Flickable> {
        if <Flickable as rdil_core::used::Optional>::used().on() { self.flickable_mut_made(id) } else { None }
    }

    fn flickable_mut_made(&mut self, id: ItemId) -> Option<&mut Flickable> {
        let f = self.flick_id(id)?;
        self.flicks.get_mut(f.0)
    }

    #[inline(always)]
    pub(crate) fn flick_forget(&mut self, id: ItemId) {
        if <Flickable as rdil_core::used::Optional>::used().on() {
            self.flick_forget_made(id)
        }
    }

    fn flick_forget_made(&mut self, id: ItemId) {
        if let Some(f) = self.flick_id(id) {
            // its bars let go of it
            if let Some(gone) = self.flicks.remove(f.0) {
                self.bars_of_gone(id, [gone.bar_v, gone.bar_h]);
                // ...and the controls holding it, as soon as a dispatcher is at hand (D62)
                self.notes.extend(gone.gone.iter().map(|g| (g.1, crate::input::Args::None)));
            }
            self.unwatch_placement(id);
            self.views.remove(&id);
            self.tables.remove(&id);
        }
    }

    // ---- positions written from outside ----
    //
    // A position written from a handler moves the serial at once: what reads contentX is
    // polled on the serial, and one moved only by the next tick was read a frame late.

    /// The positions brought to the pixels of `scale`, once for each change of it: the
    /// display's scale changed (a window on another monitor, an app's zoom), and the
    /// content keeps showing what it showed.
    fn flick_follow_scale(&mut self, id: ItemId, scale: f32) {
        let Some(f) = self.flickable_mut(id) else { return };
        if f.pos_scale == scale {
            return;
        }
        let was = std::mem::replace(&mut f.pos_scale, scale);
        if was <= 0.0 || scale <= 0.0 {
            return;
        }
        let k = scale / was;
        for m in [&mut f.h, &mut f.v] {
            m.pos *= k;
            m.placed *= k;
            m.vel *= k;
            m.from *= k;
            m.to *= k;
            m.f_from *= k;
            m.f_dist *= k;
        }
        // What reads contentX or contentY is polled on the serial: in dp they are what they
        // were, but they were read before this, as the old pixels over the new scale.
        f.serial = next_serial(f.serial);
        // ...and so are a view's measured rows
        if let Some(v) = self.views.get_mut(&id) {
            v.scale_changed(k);
        }
        self.want_next_frame();
    }

    /// What is written is in the frame's pixels, and a view not laid out since the scale
    /// changed -- hidden, or in this frame's bindings and handlers, before its layout --
    /// still has the old scale's: brought along first, or the written position would be too
    /// when the view is next arranged (a SwipeView under a settings page that zooms came
    /// back between two pages, 2026-12-29).
    fn flick_before_write(&mut self, id: ItemId) {
        // 0: never arranged, nothing to bring along
        if self.flickable(id).is_some_and(|f| f.pos_scale > 0.0) {
            self.flick_follow_scale(id, rdil_render::font::frame_scale());
        }
    }

    /// contentX, set: whatever motion there was stops; the next frame keeps it inside the
    /// bounds.
    pub fn set_content_x(&mut self, id: ItemId, px: f32) {
        let Some(f) = self.flickable(id) else { return };
        let to = if f.flip_x { -px - f.viewport.w } else { px };
        self.set_scroll_x(id, to);
    }

    /// h's position, from the content's start, whichever way it runs (a ScrollBar's).
    pub fn set_scroll_x(&mut self, id: ItemId, px: f32) {
        self.flick_before_write(id);
        let Some(f) = self.flickable_mut(id) else { return };
        f.content_written = true;
        f.h.pos = px;
        f.h.halt();
        f.serial = next_serial(f.serial);
        self.want_next_frame();
    }

    /// Moves the content by `px` down its axis wherever it is -- a fling or a glide under
    /// way moves with it: what a control that took part of a pull past the top puts back
    /// (BottomSheet, LargeTopAppBar).
    /// The style's pull look, as asked at the top of a drawn frame (DIL asks it each time
    /// it draws or measures a pull): every Flickable takes it when it changed.
    pub(crate) fn set_pull_look(&mut self, l: PullLook) {
        if l == self.pull_look {
            return;
        }
        self.pull_look = l;
        for (_, f) in self.flicks.iter_mut() {
            f.pull_look = l;
        }
        self.want_next_frame();
    }

    pub fn shift_y(&mut self, id: ItemId, px: f32) {
        if px == 0.0 {
            return;
        }
        self.flick_before_write(id);
        let Some(f) = self.flickable_mut(id) else { return };
        f.v.pos += px;
        if f.v.flinging {
            f.v.f_from += px;
        }
        if f.v.gliding {
            f.v.from += px;
            f.v.to += px;
        }
        f.serial = next_serial(f.serial);
        self.want_next_frame();
    }

    /// A control holding view `id` by its handle hears when it goes: `owner` is the
    /// control's root, `f` what it runs (D62). Said again, nothing more is added.
    pub fn flick_on_gone(&mut self, id: ItemId, owner: ItemId, f: Fire) {
        let Some(k) = self.flickable_mut(id) else { return };
        if !k.gone.contains(&(owner, f)) {
            k.gone.push((owner, f));
        }
    }

    /// ...and no longer: what the control says at its own end, or when it lets go.
    pub fn flick_forget_gone(&mut self, id: ItemId, owner: ItemId) {
        if let Some(k) = self.flickable_mut(id) {
            k.gone.retain(|g| g.0 != owner);
        }
    }

    /// A control that looks for a view inside it (BottomSheet, PullToRefresh) hears when
    /// any Flickable is made, and looks again then -- a view in an `if` or a Loader that
    /// comes later -- rather than polling.
    pub fn flick_on_born(&mut self, owner: ItemId, f: Fire) {
        if !self.flick_born.contains(&(owner, f)) {
            self.flick_born.push((owner, f));
        }
    }

    pub fn flick_forget_born(&mut self, owner: ItemId) {
        self.flick_born.retain(|b| b.0 != owner);
    }

    pub fn set_content_y(&mut self, id: ItemId, px: f32) {
        self.flick_before_write(id);
        let Some(f) = self.flickable_mut(id) else { return };
        f.content_written = true;
        f.v.pos = px;
        f.v.halt();
        f.serial = next_serial(f.serial);
        self.want_next_frame();
    }

    /// `contentX`, `contentY` as a place an animation, a Behavior, a state or an alias of it
    /// reads and writes (DIL's Flickable::ContentTo).
    pub fn content_x_to(&mut self, id: ItemId) -> ContentTo<'_> {
        ContentTo { at: self.flickable(id).map_or(0.0, |f| f.content_x()), tree: self, id, y: false, wrote: false }
    }

    pub fn content_y_to(&mut self, id: ItemId) -> ContentTo<'_> {
        ContentTo { at: self.flickable(id).map_or(0.0, |f| f.content_y()), tree: self, id, y: true, wrote: false }
    }

    /// A ScrollView's offset, set. It takes effect on the next tick(), which re-places the
    /// content and keeps it inside what the content allows.
    pub fn set_scroll_offset(&mut self, id: ItemId, v: f32) {
        let Some(horizontal) = self.flickable(id).map(|f| f.scroll.is_some_and(|s| s.axis == Axis::Horizontal)) else { return };
        if horizontal {
            self.set_content_x(id, v);
        } else {
            self.set_content_y(id, v);
        }
        if let Some(f) = self.flickable_mut(id) {
            if horizontal {
                f.written_x = true;
            } else {
                f.written_y = true;
            }
        }
    }

    /// Moves the content by `px` along y WITHOUT stopping what moves it: a finger dragging
    /// it goes on from the new place, a fling or a glide runs on shifted by the same
    /// amount. What something that takes part of a scroll for itself uses.
    pub fn flick_shift_y(&mut self, id: ItemId, px: f32) {
        if px == 0.0 {
            return;
        }
        self.flick_before_write(id);
        let Some(f) = self.flickable_mut(id) else { return };
        f.v.pos += px;
        if f.v.flinging {
            f.v.f_from += px;
        }
        if f.v.gliding {
            f.v.from += px;
            f.v.to += px;
        }
        f.serial = next_serial(f.serial);
        self.want_next_frame();
    }

    /// Moves the content, if it can move that way, so `r` is inside the viewport with
    /// `margin` to spare; where it cannot all fit, its top is what shows.
    pub fn flick_reveal(&mut self, id: ItemId, r: Rect, margin: f32) -> bool {
        let Some(f) = self.flickable(id) else { return false };
        if f.viewport.w <= 0.0 || f.viewport.h <= 0.0 {
            return false;
        }
        let vp = f.viewport;
        // Sideways, where the view says so (reveal_h): a caret on a line that does not
        // wrap. The left edge wins when the two cannot both show.
        let mut to_x = None;
        if f.reveal_h && f.can_flick_h() && !f.h.dragging && r.w < vp.w - 2.0 * margin {
            let mut dx = 0.0;
            if r.x + r.w + margin > vp.x + vp.w {
                dx = r.x + r.w + margin - (vp.x + vp.w);
            }
            if r.x - dx < vp.x + margin {
                dx = r.x - vp.x - margin;
            }
            let to = (f.h.pos + dx).max(0.0).min(f.max_x());
            if (to - f.h.pos).abs() >= 0.5 {
                to_x = Some(to);
            }
        }
        let mut to_y = None;
        if f.can_flick_v() && !f.v.dragging {
            let mut dy = 0.0;
            if r.y + r.h + margin > vp.y + vp.h {
                dy = r.y + r.h + margin - (vp.y + vp.h);
            }
            if r.y - dy < vp.y + margin {
                dy = r.y - vp.y - margin;
            }
            let to = (f.v.pos + dy).max(0.0).min(f.max_y());
            if (to - f.v.pos).abs() >= 0.5 {
                to_y = Some(to);
            }
        }
        if let Some(to) = to_x {
            self.set_content_x(id, to);
        }
        if let Some(to) = to_y {
            self.set_content_y(id, to);
        }
        to_x.is_some() || to_y.is_some()
    }

    /// The list a control built round one follows (BottomSheet, PullToRefresh): the first
    /// view under `holder`, depth first, that is shown, is laid out with what holds it (not
    /// a popup's content written there: a ComboBox's list), may scroll up and down, and is
    /// not an editor's own text (nested_hand_off: a TextArea). The first Flickable of any
    /// kind used to be taken -- a TabBar's row, a TextArea, a popup's list written above
    /// the real one (controls review 2026-12-25).
    pub fn flick_first_list_in(&self, holder: ItemId) -> Option<ItemId> {
        for i in 0..self.child_count(holder) {
            let Some(ch) = self.child_at(holder, i) else { continue };
            if !self.get(ch).is_some_and(|n| n.visible && !n.no_layout) {
                continue;
            }
            if let Some(f) = self.flickable(ch) {
                if f.flickable_direction != Direction::Horizontal && !f.nested_hand_off {
                    return Some(ch);
                }
                continue; // not what scrolls here, and nothing inside it is
            }
            if let Some(found) = self.flick_first_list_in(ch) {
                return Some(found);
            }
        }
        None
    }

    /// What bindings reading the content see has changed without it moving.
    /// A line for every tick that moved a Flickable, or None: the default.
    pub fn set_flick_trace(&mut self, sink: Option<fn(&str)>) {
        self.flick_trace = sink;
    }

    pub(crate) fn flick_bump_serial(&mut self, id: ItemId) {
        if let Some(f) = self.flickable_mut(id) {
            f.serial = next_serial(f.serial);
        }
    }

    /// Something holding this one scrolls along that axis now.
    pub fn flick_ancestor_scrolls(&self, id: ItemId, vertical: bool) -> bool {
        let mut at = self.get(id).and_then(|n| n.parent);
        while let Some(it) = at {
            if let Some(f) = self.flickable(it)
                && f.interactive
                && (if vertical { f.can_flick_v() } else { f.can_flick_h() })
            {
                return true;
            }
            at = self.get(it).and_then(|n| n.parent);
        }
        false
    }

    // ---- what the tree's passes ask ----

    pub(crate) fn flick_placement_stale(&self, id: ItemId) -> bool {
        self.flickable(id).is_some_and(|f| f.placement_stale()) || self.list_view(id).is_some_and(|v| v.placement_stale()) || self.table_view(id).is_some_and(|t| t.placement_stale())
    }

    /// Children are placed in the content, moved by where it was last placed.
    pub(crate) fn flick_child_origin(&self, id: ItemId) -> Option<Vec2> {
        self.flickable(id).map(|f| Vec2::new(f.viewport.x - f.h.placed, f.viewport.y - f.v.placed))
    }

    /// A ScrollView's viewport: what a fills_view child's background is placed on.
    pub(crate) fn flick_view_rect(&self, id: ItemId) -> Option<Rect> {
        self.flickable(id).filter(|f| f.scroll.is_some()).map(|f| f.viewport)
    }

    pub(crate) fn flick_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        // A viewport takes whatever room it is given: 0 x 0 on its own.
        let Some(s) = self.flickable(id).and_then(|f| f.scroll) else { return Size::default() };
        let Some(first) = self.child_at(id, 0).filter(|&k| self.get(k).is_some_and(|n| n.laid_out())) else { return Size::default() };
        let vert = s.axis == Axis::Vertical;
        let pad2 = s.padding * 2.0;
        // The scrolling axis is free -- that is the whole point -- so the child is
        // measured unbounded along it and clipped later.
        let child = if vert {
            Constraints { max_w: if bounded(con.max_w) { (con.max_w - pad2).max(0.0) } else { UNBOUNDED }, max_h: UNBOUNDED, ..Constraints::default() }
        } else {
            Constraints { max_w: UNBOUNDED, max_h: if bounded(con.max_h) { (con.max_h - pad2).max(0.0) } else { UNBOUNDED }, ..Constraints::default() }
        };
        let m = self.measure(first, c, child);
        // A viewport asks for the cross extent it needs and no more along the scrolling
        // axis: it takes whatever it is given there.
        if vert { Size { w: m.w + pad2, h: 0.0 } } else { Size { w: 0.0, h: m.h + pad2 } }
    }

    /// Records the position as placed; one that moved since the last placing moves the
    /// serial too, whoever placed it (the layout pass, or tick()). And a moved position is
    /// new drawing for the view.
    pub(crate) fn flick_note_placed(&mut self, id: ItemId) {
        let Some(f) = self.flickable_mut(id) else { return };
        let moved = f.h.pos != f.h.placed || f.v.pos != f.v.placed;
        if moved {
            f.serial = next_serial(f.serial);
        }
        f.h.placed = f.h.pos;
        f.v.placed = f.v.pos;
        if moved {
            self.repaint(id);
            self.want_next_frame(); // for what reads the position, polled on the serial
        }
    }

    /// Measures what is inside, sets the content's size, and arranges it at the current
    /// position. The frame is put back afterwards by whoever calls it.
    fn flick_place_content(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
        // a view's content is its rows (DIL's ListView::place_content override)
        if cx.tree.list_view(id).is_some() {
            return crate::listview::arrange_rows(cx, d, id, c);
        }
        if cx.tree.table_view(id).is_some() {
            return crate::tableview::arrange_cells(cx, d, id, c);
        }
        let Some(f) = cx.tree.flickable(id) else { return };
        let (vp, scroll, cw, ch, dir) = (f.viewport, f.scroll, f.content_width, f.content_height, f.flickable_direction);
        if let Some(s) = scroll {
            cx.tree.flick_note_placed(id);
            if let Some(f) = cx.tree.flickable_mut(id) {
                (f.placed_cw, f.placed_ch) = (cw, ch);
            }
            let Some(first) = cx.tree.child_at(id, 0).filter(|&k| cx.tree.get(k).is_some_and(|n| n.laid_out())) else {
                if let Some(f) = cx.tree.flickable_mut(id) {
                    f.content = Size::default();
                }
                return;
            };
            let vert = s.axis == Axis::Vertical;
            let child = if vert { Constraints { max_w: vp.w, max_h: UNBOUNDED, ..Constraints::default() } } else { Constraints { max_w: UNBOUNDED, max_h: vp.h, ..Constraints::default() } };
            let m = cx.tree.measure(first, c, child);
            let (pass_mirror, pass_inherit) = cx.tree.get(id).map_or((false, false), |n| (n.pass_mirror, n.pass_inherit));
            let fills = cx.tree.get(first).is_some_and(|n| n.fills_view);
            if let Some(n) = cx.tree.get_mut(first) {
                n.resolve_mirror(pass_mirror, pass_inherit);
            }
            // A child that fills the view (a TextArea) is at least the view's size.
            let (cw, ch) = if fills { (m.w.max(vp.w), m.h.max(vp.h)) } else { (m.w, m.h) };
            let Some(f) = cx.tree.flickable_mut(id) else { return };
            f.content = if fills { Size { w: cw, h: ch } } else { m };
            let (hp, vpos) = (f.h.pos, f.v.pos);
            if vert {
                Tree::arrange_to(cx, first, c, Rect { x: vp.x, y: vp.y - vpos.round(), w: vp.w, h: ch }, &mut *d);
            } else {
                Tree::arrange_to(cx, first, c, Rect { x: vp.x - hp.round(), y: vp.y, w: cw, h: vp.h }, &mut *d);
            }
            return;
        }
        let any_h = matches!(dir, Direction::Horizontal | Direction::HorizontalAndVertical);
        let any_v = dir != Direction::Horizontal;
        // Along an axis the content may run on, it is as big as it likes; across one it
        // may not, it is given the viewport, so a column fills the width.
        let child = Constraints { max_w: if any_h { UNBOUNDED } else { vp.w }, max_h: if any_v { UNBOUNDED } else { vp.h }, ..Constraints::default() };
        let extent = cx.tree.container_measure_content(id, c, child);
        let Some(f) = cx.tree.flickable_mut(id) else { return };
        f.content.w = if cw >= 0.0 { cw } else { extent.w };
        f.content.h = if ch >= 0.0 { ch } else { extent.h };
        (f.placed_cw, f.placed_ch) = (cw, ch);
        let (content, bars) = (f.content, [f.bar_v, f.bar_h]);
        cx.tree.flick_note_placed(id);
        // A bar written as an element of its own is arranged by its container, which has
        // no other way to know that the handle has moved.
        for bar in bars.into_iter().flatten() {
            if cx.tree.bar_is_standalone(bar) {
                cx.tree.rearrange(bar);
            }
        }
        // The children go where an Item would put them, in the content's own rectangle --
        // at least the viewport, so what is anchored to the bottom of short content sits
        // at the bottom of what shows -- moved by the position. And at least as big as
        // they measured to along an axis they may run on.
        let box_w = content.w.max(vp.w).max(if any_h { extent.w } else { 0.0 });
        let box_h = content.h.max(vp.h).max(if any_v { extent.h } else { 0.0 });
        let Some(f) = cx.tree.flickable(id) else { return };
        // at whole pixels of scroll
        let at = Rect { x: vp.x - f.h.pos.round(), y: vp.y - f.v.pos.round(), w: box_w, h: box_h };
        Tree::container_arrange(cx, id, c, at, &mut *d);
    }

    fn flick_replace(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
        let keep = cx.tree.frame(id);
        Tree::flick_place_content(cx, id, c, &mut *d);
        if let Some(n) = cx.tree.get_mut(id) {
            n.frame = keep;
        }
    }

    /// Places the content again now, outside a layout pass, and says so to what polls
    /// scroll_serial(): a view whose rows changed.
    pub(crate) fn flick_replace_now(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
        Tree::flick_replace(cx, id, c, &mut *d);
        cx.tree.flick_bump_serial(id);
    }

    pub(crate) fn flick_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        cx.tree.flick_follow_scale(id, c.scale);
        let Some(f) = cx.tree.flickable_mut(id) else { return };
        f.viewport = match f.scroll {
            Some(s) => final_rect.deflate(s.padding),
            None => final_rect,
        };
        if let Some(n) = cx.tree.get_mut(id) {
            n.frame = final_rect;
        }
        Tree::flick_replace(cx, id, c, &mut *d);
        // The bars are the view's own parts: mirrored as its children are, so a vertical
        // one goes to the left edge right to left.
        let (bars, pass) = (cx.tree.flickable(id).map_or([None, None], |f| [f.bar_v, f.bar_h]), cx.tree.get(id).map_or((false, false), |n| (n.pass_mirror, n.pass_inherit)));
        for bar in bars.into_iter().flatten() {
            if !cx.tree.bar_is_standalone(bar) {
                if let Some(n) = cx.tree.get_mut(bar) {
                    n.resolve_mirror(pass.0, pass.1);
                }
                Tree::bar_arrange(cx, bar, c, final_rect, &mut *d);
            }
        }
    }

    /// The frame's tick of a Flickable, before its children's.
    pub(crate) fn flick_tick(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
        if !cx.tree.get(id).is_some_and(|n| n.visible) {
            return;
        }
        let trace = cx.tree.flick_trace;
        let Some(f) = cx.tree.flickable_mut(id) else { return };
        // A contentWidth or contentHeight written since the content was placed is the
        // extent from now on, before the step: a zoom that writes the size and the
        // position together put the position past the old end, and the step read that as
        // overshoot.
        if f.content_width >= 0.0 {
            f.content.w = f.content_width;
        }
        if f.content_height >= 0.0 {
            f.content.h = f.content_height;
        }
        // A ScrollView's offset written past an end is held at that end, now: only a
        // finger or a fling takes the content past a bound and lets it spring back. Not
        // before the view is laid out, when where the end is is not known yet.
        if f.viewport.w > 0.0 && f.viewport.h > 0.0 {
            if f.written_x && !f.h.dragging {
                f.h.pos = inside(f.h.pos, f.max_x());
            }
            if f.written_y && !f.v.dragging {
                f.v.pos = inside(f.v.pos, f.max_y());
            }
            f.written_x = false;
            f.written_y = false;
        }
        let (was_x, was_y) = (f.h.pos, f.v.pos);
        let (held, mut want) = f.pull_tick(c);
        let (max_x, can_h) = (f.max_x(), f.can_flick_h());
        f.step(c, false, max_x, can_h);
        if !held {
            let (max_y, can_v) = (f.max_y(), f.can_flick_v());
            f.step(c, true, max_y, can_v);
        }
        let line = trace.filter(|_| f.v.pos != was_y || f.v.dragging || f.v.pos != f.v.placed || f.v.flinging || f.v.vel != 0.0).map(|sink| (sink, format!("tick {} t {:.1} dt {:.1} y {was_y:.1}->{:.1} placed {:.1} vel {:.0} max {:.1} ch {:.1} vh {:.1} drag {} fling {} glide {}", id.0.index(), c.time * 1000.0, c.dt * 1000.0, f.v.pos, f.v.placed, f.v.vel, f.max_y(), f.content.h, f.viewport.h, f.v.dragging as i32, f.v.flinging as i32, f.v.gliding as i32)));
        if let Some((sink, l)) = line {
            sink(&l);
        }
        if f.h.pos != was_x || f.v.pos != was_y {
            want = true; // coasting, or springing back into bounds
        } else if (!f.h.dragging && (f.h.gliding || f.h.flinging || f.h.vel != 0.0 || f.h.pos < -0.01 || f.h.pos > f.max_x() + 0.01)) || (!f.v.dragging && (f.v.gliding || f.v.flinging || f.v.vel != 0.0 || f.v.pos < -0.01 || f.v.pos > f.max_y() + 0.01)) {
            // Still past a bound, or still on its way, with no finger on it: the next
            // frame too, even when this one did not move it.
            want = true;
        }
        // A drag or a flick this frame, and a position set from a handler since the last
        // one, alike.
        let stale = f.placement_stale();
        if want {
            cx.tree.want_next_frame();
        }
        if stale {
            Tree::flick_replace(cx, id, c, &mut *d);
            cx.tree.flick_bump_serial(id);
            cx.tree.want_next_frame(); // for what reads the position, polled on the serial
        }
        let bars = cx.tree.flickable(id).map_or([None, None], |f| [f.bar_v, f.bar_h]);
        for bar in bars.into_iter().flatten() {
            if !cx.tree.bar_is_standalone(bar) {
                cx.tree.bar_tick(bar, c);
            }
        }
    }

    pub(crate) fn flick_paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        // a ListView's or a TableView's rows that changed after the tick (DIL's paint)
        crate::listview::before_paint(cx, &mut *d, id, c);
        let Some(n) = cx.tree.get(id) else { return };
        if !n.visible {
            return;
        }
        let (frame, clip_rect) = (n.frame, n.has_view_clip_rect.then_some(n.view_clip_rect));
        let clip = cx.tree.clips(id);
        let as_clip = |r: Rect| ClipRect { x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h };
        // Painted even with nothing inside, so an empty list still shows the panel it
        // lives in.
        cx.tree.paint_panel_of(id, c, dl);
        if clip {
            dl.push_clip(as_clip(frame), true);
        }
        // pinned in a ScrollView, a TextArea's text stops at its box
        if let Some(r) = clip_rect {
            dl.push_clip(as_clip(r), true);
        }
        Tree::paint_kids(cx, id, c, dl, crate::paint::ZPass::All, &mut *d);
        if clip_rect.is_some() {
            dl.pop_clip();
        }
        if clip {
            dl.pop_clip();
        }
        if cx.tree.flickable(id).is_some_and(|f| f.pull_refresh && f.pull_paints) {
            cx.tree.flick_pull_paint(id, c, dl);
        }
        let bars = cx.tree.flickable(id).map_or([None, None], |f| [f.bar_v, f.bar_h]);
        for bar in bars.into_iter().flatten() {
            if cx.tree.get(bar).is_some_and(|n| n.visible) && !cx.tree.bar_is_standalone(bar) {
                Tree::render(cx, bar, c, dl, &mut *d);
            }
        }
    }

    fn flick_pull_paint(&self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        let Some(f) = self.flickable(id) else { return };
        if f.pull < 0.5 && !f.refreshing {
            return;
        }
        let faded = |col: u32, k: f32| {
            let k = k.clamp(0.0, 1.0);
            let a = ((col >> 24) as f32 * k + 0.5) as u32;
            (col & 0x00FF_FFFF) | (a << 24)
        };
        let frame = self.frame(id);
        let l = f.pull_look;
        // In the gap there is nothing to draw in while it is shut (a refreshing list
        // scrolled down): the spinner stood half over the first row.
        if l.mode == 1 && f.pull < 0.5 {
            return;
        }
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let thr = (l.threshold * dp).max(1.0);
        let k = (f.pull / thr).min(1.0);
        let cx = frame.x + frame.w * 0.5;
        let r_arc = l.spinner * dp * 0.5 - l.stroke * dp * 0.5;
        let spin = f.refreshing || f.pull_pending;
        dl.push_clip(ClipRect { x0: frame.x, y0: frame.y, x1: frame.x + frame.w, y1: frame.y + frame.h }, true);
        let cy = if l.mode == 1 {
            frame.y + f.pull * 0.5
        } else {
            let r = l.size * dp * 0.5;
            let cy = frame.y - r + f.pull;
            dl.add_circle_filled(rdil_render::draw::Vec2::new(cx, cy + 1.0 * dp), r + 0.5 * dp, faded(0x3000_0000, k), 0);
            dl.add_circle_filled(rdil_render::draw::Vec2::new(cx, cy), r, faded(l.disc, k.max(if spin { 1.0 } else { 0.0 })), 0);
            cy
        };
        // The arc: grows with the pull up to most of a turn, then turns on its own while
        // refreshing.
        let two_pi = std::f32::consts::TAU;
        let (a0, a1) = if spin {
            let a0 = f.spin * two_pi - two_pi * 0.25;
            (a0, a0 + two_pi * 0.75)
        } else {
            let a0 = -two_pi * 0.25 + k * two_pi * 0.25;
            (a0, a0 + two_pi * 0.8 * k)
        };
        if a1 - a0 > 0.01 {
            dl.path_clear();
            dl.path_arc_to(rdil_render::draw::Vec2::new(cx, cy), r_arc, a0, a1, 0);
            dl.path_stroke(faded(l.arc, if spin { 1.0 } else { 0.3 + 0.7 * k }), false, l.stroke * dp);
        }
        dl.pop_clip();
    }
}

// ---- the finger ----

fn handler(cx: &mut Cx, h: HandlerId) -> Option<&mut FlickHandler> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Flick(x) => Some(x),
        _ => None,
    }
}

fn view_of(cx: &Cx, h: HandlerId) -> Option<ItemId> {
    cx.tree.handler(h).and_then(|hd| hd.parent)
}

fn stop(cx: &mut Cx, h: HandlerId) {
    if let Some(x) = handler(cx, h) {
        (x.point, x.dragging, x.multi) = (-1, false, false);
    }
    if let Some(f) = view_of(cx, h).and_then(|it| cx.tree.flickable_mut(it)) {
        f.h.dragging = false;
        f.v.dragging = false;
    }
}

impl crate::item::Tree {
    /// Components are being taken apart (generated `dil_destroy` running their
    /// Component.onDestruction): what they send that finds no owner waits (D67).
    pub fn begin_teardown(&mut self) {
        self.tearing_down += 1;
    }

    pub fn end_teardown(&mut self) {
        self.tearing_down = self.tearing_down.saturating_sub(1);
    }

    pub fn tearing_down(&self) -> bool {
        self.tearing_down > 0
    }

    /// A fire a component being taken apart sent and nothing above it could place (its
    /// copy's teardown has no holder chain): delivered this frame by [`deliver_notes`],
    /// with its arguments, through the frame's dispatcher (D67; DIL calls it at once).
    pub fn note_fire(&mut self, f: crate::input::Fire, args: crate::input::Args) {
        self.notes.push((f, args));
    }
}

/// Born and gone, delivered (D62), and what else waits on the notes (D67): every control
/// told since the last delivery, in the order it happened, through the frame's
/// dispatcher. The root's build runs it at the top
/// of the frame and again right after the recompute, recomputing once more when it
/// delivered anything. Says whether it did.
pub fn deliver_notes(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    if cx.tree.notes.is_empty() {
        return false;
    }
    // (bounded: a control that makes a view each time it is told cannot hang the frame)
    for _ in 0..8 {
        let notes = std::mem::take(&mut cx.tree.notes);
        if notes.is_empty() {
            break;
        }
        for (f, mut args) in notes {
            match args {
                // (born / gone and a tip's hide: called with nothing)
                crate::input::Args::None => {
                    crate::call::call(cx, &mut *d, Some(f), crate::call::Call::new());
                }
                // a fire a component being taken apart sent, as it sent it (D67)
                _ => d(cx, f, &mut args),
            }
        }
    }
    true
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(it) = view_of(cx, h) else { return };
    let Some(f) = cx.tree.flickable(it) else { return };
    if !f.interactive {
        return;
    }
    // a mouse button it is not dragged with (acceptedButtons): not its gesture
    if p.device == PointerDevice::Mouse && f.accepted_buttons & p.button as i32 == 0 {
        return;
    }
    let Some(x) = handler(cx, h) else { return };
    // A second finger before the first has started a drag: a pinch, or some other thing
    // two fingers do, and not this one's to scroll. One already scrolling keeps scrolling.
    if x.point >= 0 {
        if !x.dragging {
            x.multi = true;
        }
        return;
    }
    (x.point, x.dragging, x.multi, x.last) = (p.id, false, false, p.pos);
    cx.tree.input.points[pi].grab_passive(h);
    // A finger on content that is still coasting, or springing back, holds it where it is,
    // and that is all the press does: nothing inside hears a tap.
    let Some(f) = cx.tree.flickable_mut(it) else { return };
    let fast = 50.0 * c.scale;
    let coasting = f.h.vel.abs() > fast || f.v.vel.abs() > fast || f.h.gliding || f.v.gliding;
    let outside = f.h.pos < -0.5 || f.h.pos > f.max_x() + 0.5 || f.v.pos < -0.5 || f.v.pos > f.max_y() + 0.5;
    // A finger down stops the content where it stands, the way ACTION_DOWN stops an
    // Android scroller. Only a press that caught it actually moving takes the gesture with
    // it, though: one that lands on a list all but at rest is still a tap on whatever is
    // under it.
    f.h.halt();
    f.v.halt();
    if !coasting && !outside {
        return;
    }
    if !grab_exclusive(cx, d, h, c, pi) {
        return;
    }
    if let Some(x) = handler(cx, h) {
        x.dragging = true;
    }
    if let Some(f) = cx.tree.flickable_mut(it) {
        f.h.dragging = f.can_flick_h();
        f.v.dragging = f.can_flick_v();
    }
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(x) = handler(cx, h).map(|x| x.clone()) else { return };
    if p.id != x.point {
        return;
    }
    let Some(it) = view_of(cx, h) else { return };
    match hook {
        Hook::Move => {
            if x.multi {
                return;
            }
            let Some(f) = cx.tree.flickable(it) else { return };
            let (can_h, can_v, flip) = (f.can_flick_h(), f.can_flick_v(), f.flip_x);
            // Where the finger is, went down and last was, in the view's own coordinates:
            // inside something turned or scaled, what it went along the view's own axes,
            // in the view's own units.
            let (at, down, was) = (cx.tree.to_local(it, p.pos), cx.tree.to_local(it, p.press_pos), cx.tree.to_local(it, x.last));
            let sign = if flip { -1.0 } else { 1.0 };
            if !x.dragging {
                // right to left, a finger going right moves on towards the end
                let away_x = (at.x - down.x) * sign;
                let away_y = at.y - down.y;
                let dx = if can_h { away_x } else { 0.0 };
                let dy = if can_v { away_y } else { 0.0 };
                let t = drag_threshold(c);
                if dx.abs() <= t && dy.abs() <= t {
                    return;
                }
                // Android's rule, from ItemTouchHelper: the axis the finger has gone
                // furthest along decides whose gesture this is, and one this content
                // cannot move along is not its own -- which is what leaves a row free to
                // be swiped sideways out of a list that scrolls up and down.
                let (went_x, went_y) = (away_x.abs(), away_y.abs());
                if (went_x > went_y && !can_h) || (went_y > went_x && !can_v) {
                    return;
                }
                // Towards an end the content is already at, where it may not be pulled
                // past -- or, for a view that hands off, where something holding it
                // scrolls that way too: whatever holds this one may have the drag instead.
                let across_now = dx.abs() > dy.abs();
                // A pull to refresh at the top is this view's even where it stops at its
                // bounds.
                let pull_ok = (f.pull_refresh || f.nested_pull_top > 0) && !across_now && dy > 0.0 && f.v.pos <= 0.0;
                let hands_off = f.nested_hand_off && cx.tree.flick_ancestor_scrolls(it, !across_now);
                if (!f.allows_drag_over() || hands_off) && p.exclusive != Some(h) && !pull_ok {
                    let (dd, pos, max) = if across_now { (dx, f.h.pos, f.max_x()) } else { (dy, f.v.pos, f.max_y()) };
                    if (dd > 0.0 && pos <= 0.0) || (dd < 0.0 && pos >= max) {
                        return;
                    }
                }
                if !grab_exclusive(cx, d, h, c, pi) {
                    return;
                }
                if let Some(x) = handler(cx, h) {
                    x.dragging = true;
                    x.last = p.pos; // from here, so the content does not jump by the threshold
                }
                if let Some(f) = cx.tree.flickable_mut(it) {
                    f.h.dragging = can_h;
                    f.v.dragging = can_v;
                    f.h.halt();
                    f.v.halt();
                }
                return;
            }
            if p.exclusive != Some(h) {
                return;
            }
            let Some(f) = cx.tree.flickable_mut(it) else { return };
            let mut want = false;
            if f.h.dragging {
                let max = f.max_x();
                want |= f.drag_by(c, false, (at.x - was.x) * sign, max);
            }
            if f.v.dragging {
                let max = f.max_y();
                want |= f.drag_by(c, true, at.y - was.y, max);
            }
            f.h.vel = 0.0;
            f.v.vel = 0.0;
            if want {
                cx.tree.want_next_frame();
            }
            if let Some(x) = handler(cx, h) {
                x.last = p.pos;
            }
        }
        Hook::Release => {
            let Some(f) = cx.tree.flickable_mut(it) else { return };
            // Let go past the pull's threshold: a refresh is asked for. A pull let go
            // throws nothing.
            let mut pulled = false;
            if x.dragging && p.exclusive == Some(h) && f.pull_refresh && f.pull > 0.5 {
                pulled = true;
                let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
                if f.pull >= f.pull_look.threshold * dp && !f.refreshing {
                    f.refresh_count += 1;
                    f.pull_pending = true;
                    f.pull_wait = 0.0;
                    f.serial = next_serial(f.serial);
                }
                f.v.vel = 0.0;
                cx.tree.want_next_frame();
            }
            if x.dragging && p.exclusive == Some(h) && !pulled {
                // Thrown with the finger's speed as it lifted, along the view's own axes,
                // as the moves were read. Let go past an end while still pulling
                // outwards, it is not thrown further out.
                let at = cx.tree.to_local(it, p.pos);
                let on = cx.tree.to_local(it, Vec2::new(p.pos.x + p.velocity.x, p.pos.y + p.velocity.y));
                let vel = Vec2::new(on.x - at.x, on.y - at.y);
                let Some(f) = cx.tree.flickable_mut(it) else { return };
                for vertical in [false, true] {
                    let (m, v, max) = if vertical { (f.v, -vel.y, f.max_y()) } else { (f.h, if f.flip_x { vel.x } else { -vel.x }, f.max_x()) };
                    if !m.dragging {
                        continue;
                    }
                    if (m.pos < 0.0 && v < 0.0) || (m.pos > max && v > 0.0) {
                        if vertical {
                            f.v.vel = 0.0;
                        } else {
                            f.h.vel = 0.0;
                        }
                    } else {
                        f.start_fling(c, vertical, v);
                    }
                }
            }
            stop(cx, h);
        }
        Hook::Cancel => stop(cx, h),
        Hook::Hold => {}
    }
}

/// How far a wheel notch scrolls every view of the app (DIL's dil::WheelScroll): `scale`
/// times the view's own step; or, with `line_dp` > 0, lines of that height -- `lines` of them,
/// or the system's (< 0; a page a notch when the system says a screen at a time).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelScroll {
    pub scale: f32,
    pub line_dp: f32,
    pub lines: f32,
}

impl Default for WheelScroll {
    fn default() -> WheelScroll {
        WheelScroll { scale: 1.0, line_dp: 0.0, lines: -1.0 }
    }
}

/// The system's lines a notch: what WheelScroll asks when `lines` < 0. A desktop host
/// installs where it reads them; without one, 3. < 0 back from it: a page a notch.
pub type WheelLinesHook = fn() -> f32;

thread_local! {
    static WHEEL: std::cell::Cell<WheelScroll> = std::cell::Cell::new(WheelScroll::default());
    static WHEEL_LINES: std::cell::Cell<Option<WheelLinesHook>> = const { std::cell::Cell::new(None) };
}

pub fn set_wheel_scroll(w: WheelScroll) {
    WHEEL.with(|c| c.set(w));
}

pub fn wheel_scroll() -> WheelScroll {
    WHEEL.with(|c| c.get())
}

pub fn set_wheel_lines_hook(hook: Option<WheelLinesHook>) {
    WHEEL_LINES.with(|c| c.set(hook));
}

pub fn system_wheel_lines() -> f32 {
    WHEEL_LINES.with(|c| c.get()).map_or(3.0, |h| h())
}

pub(crate) fn wheel(cx: &mut Cx, h: HandlerId, c: &Ctx, e: &InputEvent) -> bool {
    let Some(it) = view_of(cx, h) else { return false };
    let Some(f) = cx.tree.flickable(it) else { return false };
    if !f.interactive {
        return false;
    }
    // A vertical wheel moves content that runs vertically; content that only runs sideways
    // turns a plain wheel sideways too.
    let (can_h, can_v) = (f.can_flick_h(), f.can_flick_v());
    let (vertical, n, span, max) = if can_v && e.wheel_y != 0.0 {
        (true, e.wheel_y, f.viewport.h, f.max_y())
    } else if can_h && (e.wheel_x != 0.0 || (!can_v && e.wheel_y != 0.0 && !cx.tree.flick_ancestor_scrolls(it, true))) {
        // ...unless something holding it runs vertically: the wheel is that one's then. A
        // sideways wheel moves the content the way it turns; right to left, that is the
        // other way along it.
        let n = if e.wheel_x != 0.0 {
            if f.flip_x { e.wheel_x } else { -e.wheel_x }
        } else {
            e.wheel_y
        };
        (false, n, f.viewport.w, f.max_x())
    } else {
        return false;
    };
    if n == 0.0 {
        return false;
    }
    let pos = if vertical { f.v.pos } else { f.h.pos };
    // what a control above takes of a wheel past the start, in px (nested_wheel_top)
    let past = if vertical { f.nested_wheel_top.max(0.0) * if c.scale > 0.0 { c.scale } else { 1.0 } } else { 0.0 };
    // at that end already: whatever holds this one may scroll instead
    if (n > 0.0 && pos <= 0.0 && past <= 0.0) || (n < 0.0 && pos >= max) {
        return false;
    }
    // A wheel is a jump, not a throw: no velocity is left behind, and a notch during a
    // flick stops it where the wheel puts it.
    // How far a notch goes: the app's WheelScroll -- lines of a height, so many or the
    // system's, else a share of the viewport.
    let ws = wheel_scroll();
    let mut notch = span * f.wheel_step * ws.scale;
    if ws.line_dp > 0.0 {
        let lines = if ws.lines < 0.0 { system_wheel_lines() } else { ws.lines };
        notch = if lines < 0.0 { span } else { lines * ws.line_dp * if c.scale > 0.0 { c.scale } else { 1.0 } };
    }
    let Some(f) = cx.tree.flickable_mut(it) else { return false };
    let m = if vertical { &mut f.v } else { &mut f.h };
    let to = m.pos - n * notch;
    m.pos = if n > 0.0 && to < 0.0 { to.max(-past) } else { inside(to, max) };
    m.halt();
    f.wheel_serial += 1;
    if vertical {
        f.wheels_y = f.wheels_y.wrapping_add(1);
        // The control above takes its part before this frame is laid out: seen only after
        // the tick, the rows jumped by it for a frame.
        if f.nested_pull_top > 0 {
            f.serial = next_serial(f.serial);
            cx.tree.want_next_frame();
        }
    }
    true
}
