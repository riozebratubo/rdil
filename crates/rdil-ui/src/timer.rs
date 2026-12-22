//! Timer (dil_timer.cpp): in the tree, but no part of the picture. It counts on the
//! frame clock and drops missed intervals.
//!
//! This is the element. A delayed call from native code (DIL's dil_after) is rdil-core's
//! `after` / `every`.
//!
//! In rdil it is an Item that takes no room, with its state beside the tree, as a Shortcut
//! is. DIL's list of every Timer alive is the Tree's.
//!
//! `on_trigger` is a [`Fire`]. What fires inside a tick reaches the screen at once (D29).
//! `triggeredOnStart` from `start()` is different: DIL calls the handler from inside
//! start(), and the caller here is the component itself, so [`Tree::timer_start`] answers
//! that its handler is due, the caller runs it and then says [`Tree::timer_started`].

use crate::Cx;
use crate::container::Container;
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Ctx, SizeMode};

/// How far back a Timer's count may reach before the tick that starts it.
const FRESH_START: f64 = 0.1;
/// The longest dt that is one frame's and not a wait for something to happen.
const ONE_FRAME: f64 = 0.05;

#[derive(Clone, Debug)]
pub struct Timer {
    /// milliseconds
    pub interval: f32,
    pub repeat: bool,
    pub running: bool,
    /// fire once as soon as it starts, as well as after each interval
    pub triggered_on_start: bool,
    pub on_trigger: Option<Fire>,
    /// the frame time the count runs from, or < 0 until the first tick after a start
    since: f64,
    /// the frame time start() was called at, or < 0
    started_at: f64,
    /// with no frames counted (serial 0), the dt it is given adds up here
    own_clock: f64,
    was_running: bool,
    /// the frame serial it last counted in
    ticked_in: u64,
    /// inside start()'s own triggeredOnStart call
    in_start: bool,
    // the interval and repeat the count runs for
    seen_interval: f32,
    seen_repeat: bool,
}

impl Default for Timer {
    fn default() -> Timer {
        Timer { interval: 1000.0, repeat: false, running: false, triggered_on_start: false, on_trigger: None, since: -1.0, started_at: -1.0, own_clock: 0.0, was_running: false, ticked_in: 0, in_start: false, seen_interval: 1000.0, seen_repeat: false }
    }
}

/// The tree's Timers.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    /// every one, in the order they were made; one destroyed is a hole until the next
    /// compaction (a screen torn down drops thousands, front first)
    all: Vec<Option<(ItemId, Timer)>>,
    /// holes in `all`
    holes: usize,
    /// where each is in `all`: every item of the tree asks whether it is a Timer each
    /// frame, and a screen of buttons holds thousands of them
    at: std::collections::HashMap<ItemId, usize>,
    /// the frame time as the frame's routing began, which a start() between ticks counts
    /// from
    pub(crate) frame_time: f64,
}

impl Tree {
    /// A Timer: an item that takes no room, paints nothing and hears no tap.
    pub fn create_timer(&mut self, timer: Timer) -> ItemId {
        let it = self.create(Kind::Item(Container::default()));
        if let Some(n) = self.get_mut(it) {
            n.no_layout = true;
            n.w_mode = SizeMode::Affine;
            n.h_mode = SizeMode::Affine;
        }
        self.timers.at.insert(it, self.timers.all.len());
        self.timers.all.push(Some((it, timer)));
        it
    }

    pub fn timer_of(&self, it: ItemId) -> Option<&Timer> {
        self.timers.at.get(&it).and_then(|&i| self.timers.all[i].as_ref()).map(|t| &t.1)
    }

    fn timer_of_mut(&mut self, it: ItemId) -> Option<&mut Timer> {
        self.timers.at.get(&it).and_then(|&i| self.timers.all[i].as_mut()).map(|t| &mut t.1)
    }

    /// The Timer `it` is, for generated code.
    pub fn timer(&mut self, it: ItemId) -> &mut Timer {
        self.timer_of_mut(it).expect("a Timer")
    }

    pub(crate) fn timer_forget(&mut self, it: ItemId) {
        let Some(i) = self.timers.at.remove(&it) else { return };
        let t = &mut self.timers;
        t.all[i] = None;
        t.holes += 1;
        // compacted once the holes are most of it: each removal stays O(1) on average
        if t.holes > 32 && t.holes * 2 > t.all.len() {
            t.all.retain(Option::is_some);
            t.holes = 0;
            t.at.clear();
            for (j, (id, _)) in t.all.iter().flatten().enumerate() {
                t.at.insert(*id, j);
            }
        }
    }

    /// start(): nothing on a running Timer. True when `triggeredOnStart` says its
    /// handler is due now, after which comes [`Tree::timer_started`].
    pub fn timer_start(&mut self, it: ItemId) -> bool {
        let serial = self.frame_serial();
        let time = self.timers.frame_time;
        let Some(t) = self.timer_of_mut(it) else { return false };
        if t.running {
            return false;
        }
        t.running = true;
        t.seen_interval = t.interval;
        t.seen_repeat = t.repeat;
        t.was_running = true;
        t.since = -1.0;
        // The frame it was started in: a tap is routed after that frame's tick, so the
        // next tick counts from here rather than a frame late.
        t.started_at = if serial != 0 { time } else { -1.0 };
        // Not from inside that very call: an onTriggered that says restart() would call
        // itself until the stack ran out.
        let due = t.triggered_on_start && t.on_trigger.is_some() && !t.in_start;
        t.in_start |= due;
        self.want_next_frame();
        due
    }

    pub fn timer_started(&mut self, it: ItemId) {
        if let Some(t) = self.timer_of_mut(it) {
            t.in_start = false;
        }
    }

    pub fn timer_stop(&mut self, it: ItemId) {
        if let Some(t) = self.timer_of_mut(it) {
            t.running = false;
            t.was_running = false;
            t.since = -1.0;
            t.started_at = -1.0;
        }
    }

    /// restart(): off, then on. As [`Tree::timer_start`] answers.
    pub fn timer_restart(&mut self, it: ItemId) -> bool {
        if let Some(t) = self.timer_of_mut(it) {
            t.running = false;
        }
        self.timer_start(it)
    }

    /// Whether a Timer was turned on, or given another interval or repeat, since its tick
    /// of this frame: its count starts at the next tick, so the frame asks for one.
    pub(crate) fn timers_restless(&self) -> bool {
        let serial = self.frame_serial();
        self.timers.all.iter().flatten().any(|(_, t)| t.running && t.interval > 0.0 && t.ticked_in != 0 && t.ticked_in == serial && (!t.was_running || t.interval != t.seen_interval || t.repeat != t.seen_repeat))
    }
}

fn fire(cx: &mut Cx, d: Dispatch<'_>, f: Option<Fire>) {
    if let Some(f) = f {
        d(cx, f, &mut Args::None);
    }
}

/// One Timer's tick: once a frame, whoever asks -- the tree, then the sweep for the rest.
pub(crate) fn tick(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, c: &Ctx) {
    let serial = cx.tree.frame_serial();
    let Some(t) = cx.tree.timer_of_mut(it) else { return };
    let now = if serial != 0 {
        if t.ticked_in == serial {
            return;
        }
        t.ticked_in = serial;
        c.time
    } else {
        t.own_clock += f64::from(c.dt);
        t.own_clock
    };

    // `running` is an ordinary field, so a binding can turn it on and off without
    // start(); a change either way restarts the count.
    if t.running != t.was_running {
        t.was_running = t.running;
        t.since = -1.0;
        t.started_at = -1.0;
        if t.running && t.triggered_on_start {
            let f = t.on_trigger;
            fire(cx, d, f);
        }
    }
    // (the handler may have destroyed it)
    let Some(t) = cx.tree.timer_of_mut(it) else { return };

    // a new interval or repeat while it runs: the count starts over from this frame
    if t.running && (t.interval != t.seen_interval || t.repeat != t.seen_repeat) {
        t.since = -1.0;
        t.started_at = -1.0;
    }
    t.seen_interval = t.interval;
    t.seen_repeat = t.repeat;
    if !t.running || !(t.interval > 0.0) {
        return;
    }

    // on the frame clock, not by adding up dt: fast frames tick nothing
    if t.since < 0.0 {
        // Started in this frame, before this tick: this frame's dt counts -- unless it is
        // an idle spell's. Started in the frame before, after its tick: from that frame.
        // Older: its frame time is stale.
        let this_frame = if f64::from(c.dt) <= ONE_FRAME { now - f64::from(c.dt) } else { now };
        t.since = if t.started_at < 0.0 || t.started_at == now {
            this_frame
        } else if t.started_at < now && now - t.started_at <= FRESH_START {
            t.started_at
        } else {
            now
        };
        t.started_at = -1.0;
    }
    // a hair under the interval counts
    let due = t.since + f64::from(t.interval) / 1000.0;
    if now < due - 1e-6 {
        cx.tree.want_frame_at(due);
        return;
    }

    // At most once a frame. A frame only a little late keeps the beat: the next is due an
    // interval after this one was due.
    let every = f64::from(t.interval) / 1000.0;
    t.since = if now - due < every { due } else { now };
    if !t.repeat {
        t.running = false;
        t.was_running = false;
        t.since = -1.0;
    }
    let f = t.on_trigger;
    fire(cx, d, f);
    // the handler may have changed the interval, stopped or restarted it
    let Some(t) = cx.tree.timer_of(it) else { return };
    if t.running && t.interval > 0.0 && t.since >= 0.0 {
        let at = t.since + f64::from(t.interval) / 1000.0;
        if at > now {
            cx.tree.want_frame_at(at);
        } else {
            cx.tree.want_next_frame();
        }
    }
}

/// What the tree did not reach this frame -- a Timer in a hidden item, a closed popup --
/// counts on. Called after the tree's tick.
pub fn tick_unreached(cx: &mut Cx, c: &Ctx, d: Dispatch<'_>) {
    crate::loader::tick_unreached(cx, c, &mut *d);
    if cx.tree.frame_serial() == 0 {
        return; // no frames counted: nothing tells the tree's ticks from these
    }
    // by index: a handler may make or drop Timers
    let mut i = 0;
    while let Some(slot) = cx.tree.timers.all.get(i).map(|t| t.as_ref().map(|t| t.0)) {
        if let Some(it) = slot {
            tick(cx, &mut *d, it, c);
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(cx: &mut Cx, time: f64, fired: &mut u32) {
        cx.begin_frame();
        let c = Ctx { scale: 1.0, dt: 0.016, bounds: Default::default(), px: 1.0, time, session: crate::values::SessionId::MAIN };
        cx.tree.timers.frame_time = time;
        tick_unreached(cx, &c, &mut |_, _, _| *fired += 1);
    }

    #[test]
    fn it_fires_on_the_beat_once_a_frame() {
        let mut cx = Cx::manual();
        let t = cx.tree.create_timer(Timer { interval: 40.0, repeat: true, running: true, on_trigger: Some(Fire { owner: 1, index: 0 }), ..Timer::default() });
        let mut fired = 0;
        for i in 1..=10 {
            // (not from 0: a count starting a hair before it reads as not started, as DIL's)
            frame(&mut cx, 1.0 + f64::from(i) * 0.016, &mut fired);
        }
        assert_eq!(fired, 4);
        frame(&mut cx, 10.0, &mut fired); // missed intervals are gone
        assert_eq!(fired, 5);
        cx.tree.timer_stop(t);
        frame(&mut cx, 20.0, &mut fired);
        assert_eq!(fired, 5);
    }

    /// A frame at `time` whose dt is `dt` (DIL's at_time() then t.tick()).
    fn frame_dt(cx: &mut Cx, time: f64, dt: f32, fired: &mut u32) {
        cx.begin_frame();
        let c = Ctx { scale: 1.0, dt, bounds: Default::default(), px: 1.0, time, session: crate::values::SessionId::MAIN };
        cx.tree.timers.frame_time = time;
        tick_unreached(cx, &c, &mut |_, _, _| *fired += 1);
    }

    // DIL's tests/runtime-fast-frames a_timer_started_between_frames_does_not_count_the_idle_time:
    // a start() between frames after an idle spell has only the last frame's time to go
    // by, long past; it counts from the next frame instead, and a start() inside a frame
    // from that frame.
    #[test]
    fn a_timer_started_between_frames_does_not_count_the_idle_time() {
        let mut cx = Cx::manual();
        let t = cx.tree.create_timer(Timer { interval: 500.0, on_trigger: Some(Fire { owner: 1, index: 0 }), ..Timer::default() });
        let mut fired = 0;
        frame_dt(&mut cx, 200.0, 0.016, &mut fired); // a frame, then ten seconds of nothing
        cx.tree.timer_start(t); // between frames: the frame time is 200.0
        frame_dt(&mut cx, 210.0, 10.0, &mut fired);
        assert_eq!(fired, 0, "not fired by the frame that ends the idle spell");
        frame_dt(&mut cx, 210.3, 0.016, &mut fired);
        assert_eq!(fired, 0, "nor 300 ms after it");
        frame_dt(&mut cx, 210.5, 0.016, &mut fired);
        assert_eq!(fired, 1, "fired 500 ms after it");
        // started inside a frame (a handler after the tick): from that frame
        cx.tree.timer_start(t);
        frame_dt(&mut cx, 210.516, 0.016, &mut fired);
        frame_dt(&mut cx, 211.0, 0.016, &mut fired);
        assert_eq!(fired, 2, "500 ms from the frame it was started in, not the next");
    }

    // DIL's a_repeating_timer_keeps_its_beat_between_frames (review 2026-11-13c): the next
    // tick is due an interval after this one WAS due; only a frame late by a whole interval
    // or more starts the count over.
    #[test]
    fn a_repeating_timer_keeps_its_beat_between_frames() {
        let mut cx = Cx::manual();
        let t = cx.tree.create_timer(Timer { interval: 40.0, repeat: true, on_trigger: Some(Fire { owner: 1, index: 0 }), ..Timer::default() });
        let mut fired = 0;
        let f = 1.0 / 60.0;
        frame_dt(&mut cx, 300.0, f as f32, &mut fired);
        cx.tree.timer_start(t);
        for i in 1..=600 {
            frame_dt(&mut cx, 300.0 + f64::from(i) * f, f as f32, &mut fired); // ten seconds of frames
        }
        assert!((248..=250).contains(&fired), "40 ms for ten seconds at 60 Hz: 250 times ({fired})");

        // a frame late by more than an interval: one tick for it, and from there
        cx.tree.timer_stop(t);
        fired = 0;
        cx.tree.timer_of_mut(t).unwrap().interval = 100.0;
        frame_dt(&mut cx, 400.0, f as f32, &mut fired);
        cx.tree.timer_start(t);
        frame_dt(&mut cx, 400.0 + f, f as f32, &mut fired);
        frame_dt(&mut cx, 401.0, 1.0, &mut fired); // a stall of nearly ten intervals
        assert_eq!(fired, 1, "a stalled frame: one tick, not ten");
        frame_dt(&mut cx, 401.05, f as f32, &mut fired);
        assert_eq!(fired, 1, "...and the next a whole interval after it");
        frame_dt(&mut cx, 401.1, f as f32, &mut fired);
        assert_eq!(fired, 2, "...which then comes");
    }

    #[test]
    fn triggered_on_start_is_not_taken_from_inside_itself() {
        let mut cx = Cx::manual();
        let t = cx.tree.create_timer(Timer { triggered_on_start: true, on_trigger: Some(Fire { owner: 1, index: 0 }), ..Timer::default() });
        assert!(cx.tree.timer_start(t));
        assert!(!cx.tree.timer_restart(t));
        cx.tree.timer_started(t);
        assert!(!cx.tree.timer_start(t)); // running already
        assert!(cx.tree.timer_restart(t));
    }
}
