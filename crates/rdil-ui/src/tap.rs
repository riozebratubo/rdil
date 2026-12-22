//! TapHandler (dil_tap.cpp): a press that lifts inside its item without having travelled
//! past the drag threshold.
//!
//! `onClicked` on an element is one of these with accept_press set, which is what keeps a
//! tap on the top item of a stack from reaching the ones beneath.

use crate::Cx;
use crate::input::{Args, Dispatch, EventPoint, Fire, HandlerId, Hook, What, drag_threshold, fire, grab_exclusive};
use crate::values::Ctx;

/// TapHandler.gesturePolicy: what ends the gesture without a tap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TapPolicy {
    /// moving further than the threshold gives the point up, so a list underneath can
    /// scroll (the default)
    #[default]
    DragThreshold,
    /// the point is this handler's until it leaves the item
    WithinBounds,
    /// the point is its own wherever it goes; a tap needs the release to be inside
    ReleaseWithinBounds,
    /// as WithinBounds, and dragging does not end it either
    DragWithinBounds,
}

#[derive(Clone, Debug)]
pub struct TapHandler {
    pub policy: TapPolicy,
    /// ms; 0 turns long presses off. Unwritten (< 0): 800 ms for a TapHandler
    /// element, and 400 for the one `onClicked` writes.
    pub long_press_threshold: f32,
    /// ms between two taps to make a double
    pub double_tap_interval: f32,
    pub on_tapped: Option<Fire>,
    pub on_double_tapped: Option<Fire>,
    pub on_long_pressed: Option<Fire>,
    pub on_pressed_changed: Option<Fire>,
    /// Whether `onClicked` wrote this handler, which takes the press so that nothing
    /// underneath is tapped by the same finger.
    pub accept_press: bool,
    point: i32,
    taps: i32,
    held: f32,
    long_fired: bool,
    /// time_held() has been read: a held press then wants every frame
    held_read: std::cell::Cell<bool>,
    last_tap: f64,
    last_tap_x: f32,
    last_tap_y: f32,
}

impl Default for TapHandler {
    fn default() -> TapHandler {
        TapHandler { policy: TapPolicy::DragThreshold, long_press_threshold: -1.0, double_tap_interval: 400.0, on_tapped: None, on_double_tapped: None, on_long_pressed: None, on_pressed_changed: None, accept_press: false, point: -1, taps: 0, held: 0.0, long_fired: false, held_read: std::cell::Cell::new(false), last_tap: -1.0e9, last_tap_x: 0.0, last_tap_y: 0.0 }
    }
}

impl TapHandler {
    pub fn pressed(&self) -> bool {
        self.point >= 0
    }
    pub fn tap_count(&self) -> i32 {
        self.taps
    }
    /// Seconds, 0 when nothing is pressed. Reading it says it is shown: from then on a
    /// held press wants every frame, so the reading grows smoothly.
    pub fn time_held(&self) -> f32 {
        self.held_read.set(true);
        self.held
    }
    fn threshold_ms(&self) -> f32 {
        if self.long_press_threshold >= 0.0 {
            return self.long_press_threshold;
        }
        if self.accept_press { 400.0 } else { 800.0 }
    }
}

impl crate::Tree {
    /// A TapHandler's own state, to read `pressed` and the rest.
    pub fn tap_handler(&self, h: HandlerId) -> Option<&TapHandler> {
        match &self.handler(h)?.what {
            What::Tap(t) => Some(t),
            _ => None,
        }
    }
}

fn tap(cx: &mut Cx, h: HandlerId) -> Option<&mut TapHandler> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Tap(t) => Some(t),
        _ => None,
    }
}

/// `pressed` is a property a screen can bind to, so a change in it is announced.
fn set_pressed(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, id: i32) {
    let Some(t) = tap(cx, h) else { return };
    let was = t.point >= 0;
    t.point = id;
    let f = t.on_pressed_changed;
    if (id >= 0) != was {
        fire(cx, d, f, Args::None);
    }
}

fn give_up(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, pi: usize) {
    set_pressed(cx, d, h, -1);
    if let Some(t) = tap(cx, h) {
        t.held = 0.0;
        t.long_fired = false;
    }
    cx.tree.input.points[pi].ungrab(h);
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let Some(t) = tap(cx, h) else { return };
    if t.point >= 0 {
        return; // one finger at a time
    }
    t.held = 0.0;
    t.long_fired = false;
    let (policy, accept) = (t.policy, t.accept_press);
    let id = cx.tree.input.points[pi].id;
    set_pressed(cx, d, h, id);
    // DragThreshold holds the point passively, so a list underneath can take a drag away;
    // every other policy makes the point this handler's at once.
    if policy == TapPolicy::DragThreshold {
        cx.tree.input.points[pi].grab_passive(h);
    } else {
        grab_exclusive(cx, d, h, c, pi);
    }
    if accept {
        cx.tree.input.points[pi].accepted = true;
    }
}

fn travelled(c: &Ctx, p: &EventPoint) -> bool {
    let t = drag_threshold(c);
    let (dx, dy) = (p.pos.x - p.press_pos.x, p.pos.y - p.press_pos.y);
    dx * dx + dy * dy > t * t
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(t) = cx.tree.tap_handler(h) else { return };
    if p.id != t.point {
        return;
    }
    let policy = t.policy;
    match hook {
        Hook::Move => match policy {
            // a drag, not a tap: let whatever scrolls or drags have it
            TapPolicy::DragThreshold if travelled(c, &p) => give_up(cx, d, h, pi),
            TapPolicy::WithinBounds if !cx.tree.handler_contains(h, p.pos) => give_up(cx, d, h, pi),
            // ReleaseWithinBounds and DragWithinBounds keep the point
            _ => {}
        },
        Hook::Hold => {
            let held = (c.time - p.press_frame) as f32;
            let (threshold, long_fired, held_read, on_long) = (t.threshold_ms(), t.long_fired, t.held_read.get(), t.on_long_pressed);
            if let Some(t) = tap(cx, h) {
                t.held = held;
            }
            let waiting = !long_fired && threshold > 0.0;
            // timeHeld is a reading that grows while the finger is down: every frame while
            // something reads it. Nothing reading it, only the frame the long press is due
            // in.
            if held_read {
                cx.tree.want_next_frame();
            } else if waiting && held * 1000.0 < threshold {
                cx.tree.want_frame_at(p.press_frame + threshold as f64 / 1000.0);
            }
            if !waiting || held * 1000.0 < threshold {
                return;
            }
            if let Some(t) = tap(cx, h) {
                t.long_fired = true;
            }
            fire(cx, d, on_long, Args::None);
        }
        Hook::Release => {
            // Held past the threshold, it was a long press and not a tap
            // TapHandler has it. The TapHandler `onClicked` writes clicks after a hold
            // unless onPressAndHold took it, as MouseArea does.
            let was_long = t.long_fired && (!t.accept_press || t.on_long_pressed.is_some());
            let (taps, last_tap, last_x, last_y, interval, on_tapped, on_double) = (t.taps, t.last_tap, t.last_tap_x, t.last_tap_y, t.double_tap_interval, t.on_tapped, t.on_double_tapped);
            set_pressed(cx, d, h, -1);
            if let Some(t) = tap(cx, h) {
                t.held = 0.0;
                t.long_fired = false;
            }
            let moved = policy == TapPolicy::DragThreshold && travelled(c, &p);
            let inside = cx.tree.handler_contains(h, p.pos);
            if moved || !inside {
                if let Some(t) = tap(cx, h) {
                    t.taps = 0;
                }
                return;
            }
            if was_long {
                return; // taps as it was, and so tapCount
            }
            // A second tap soon after the first, and near it, is a double tap. "Near" is
            // twice the drag threshold, so two taps by one finger count even when the
            // finger does not land in exactly the same place.
            let slop = drag_threshold(c) * 2.0;
            let (dx, dy) = (p.pos.x - last_x, p.pos.y - last_y);
            let near = dx * dx + dy * dy <= slop * slop;
            let quick = (c.time - last_tap) * 1000.0 <= interval as f64;
            let now = if near && quick { taps + 1 } else { 1 };
            if let Some(t) = tap(cx, h) {
                (t.taps, t.last_tap, t.last_tap_x, t.last_tap_y) = (now, c.time, p.pos.x, p.pos.y);
            }
            fire(cx, d, on_tapped, Args::None);
            if now == 2 {
                fire(cx, d, on_double, Args::None);
            }
        }
        Hook::Cancel => {
            set_pressed(cx, d, h, -1);
            if let Some(t) = tap(cx, h) {
                t.held = 0.0;
                t.long_fired = false;
            }
        }
    }
}
