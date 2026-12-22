//! A build's steps, for the frame logs and a system trace (dil.h's kPhase*, phase_mark):
//! rdilc's `build()` marks its own as they end, the hosts theirs.
//!
//! Off -- the default -- and with no trace recording, a mark reads no clock.

use rdil_core::trace;
use std::cell::{Cell, RefCell};
use std::time::Instant;

/// The steps, in the order they come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Phase {
    /// the host's frame tasks, per-frame hook, pointer
    HostBefore,
    /// build(): dirty checks, the navigation containers' look
    Deferred,
    /// animations stepped
    Anims,
    /// input routed
    Input,
    /// the recompute
    Sync,
    /// change handlers
    Changed,
    /// ticks, timers, the scroll poll
    Tick,
    /// the geometry looked at again
    Geo,
    /// Dil.callLater
    Later,
    /// painting
    Render,
    /// the frame's end: uploads, what it asks of the next
    End,
    /// the host after the build (the accessibility snapshot)
    HostAfter,
}

pub const PHASES: usize = 12;

pub const NAMES: [&str; PHASES] = ["host-before", "deferred", "anims", "input", "sync", "changed", "tick", "geo", "later", "render", "end", "host-after"];

/// What was added up since the last [`take`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steps {
    /// ms a step
    pub ms: [f64; PHASES],
    /// laying out, wherever it was called from
    pub layout_ms: f64,
    pub builds: u32,
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static STEPS: RefCell<(Steps, Option<Instant>)> = const { RefCell::new((Steps { ms: [0.0; PHASES], layout_ms: 0.0, builds: 0 }, None)) };
    /// the step slice open in a system trace; -1 none
    static SLICE: Cell<i32> = const { Cell::new(-1) };
    static LAYOUT_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// The frame log on or off.
pub fn set_on(on: bool) {
    ON.with(|o| o.set(on));
}

fn close_slices() {
    trace::end(); // the step
    trace::end(); // the build
    SLICE.with(|s| s.set(-1));
}

/// The top of a build.
pub fn begin() {
    if SLICE.with(Cell::get) >= 0 {
        close_slices(); // a build left open: closed now
    }
    if trace::enabled() {
        trace::begin("build");
        trace::begin(NAMES[0]);
        SLICE.with(|s| s.set(0));
    }
    if ON.with(Cell::get) {
        STEPS.with(|s| {
            let mut s = s.borrow_mut();
            s.0.builds += 1;
            s.1 = Some(Instant::now());
        });
    }
}

/// The step `p` is over.
pub fn mark(p: Phase) {
    if SLICE.with(Cell::get) >= 0 {
        let next = p as usize + 1;
        if next >= PHASES {
            close_slices();
        } else {
            trace::end();
            trace::begin(NAMES[next]);
            SLICE.with(|s| s.set(next as i32));
        }
    }
    if ON.with(Cell::get) {
        STEPS.with(|s| {
            let mut s = s.borrow_mut();
            let now = Instant::now();
            if let Some(last) = s.1.replace(now) {
                s.0.ms[p as usize] += (now - last).as_secs_f64() * 1000.0;
            }
        });
    }
}

/// Times the outermost layout while it lives.
#[derive(Debug)]
pub(crate) struct LayoutTimer(Option<Instant>);

pub(crate) fn layout_timer() -> LayoutTimer {
    if !ON.with(Cell::get) {
        return LayoutTimer(None);
    }
    let outer = LAYOUT_DEPTH.with(|d| d.replace(d.get() + 1)) == 0;
    LayoutTimer(Some(Instant::now()).filter(|_| outer))
}

impl Drop for LayoutTimer {
    fn drop(&mut self) {
        LAYOUT_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        if let Some(t) = self.0 {
            STEPS.with(|s| s.borrow_mut().0.layout_ms += t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

/// What was added up, and from zero again.
pub fn take() -> Steps {
    STEPS.with(|s| std::mem::take(&mut s.borrow_mut().0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_add_up_only_while_on() {
        begin();
        mark(Phase::HostBefore);
        assert_eq!(take(), Steps::default());
        set_on(true);
        begin();
        std::thread::sleep(std::time::Duration::from_millis(2));
        mark(Phase::Sync);
        let s = take();
        set_on(false);
        assert_eq!(s.builds, 1);
        assert!(s.ms[Phase::Sync as usize] >= 1.0);
    }
}
