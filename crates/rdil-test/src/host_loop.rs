//! The host's side of a test program (DIL's dil_test_loop): what a test gets from a running
//! loop. [`pump`] is one turn of the frame loop's code half -- the posted work, the
//! frame-task hooks, the due timers -- without building a frame.
//!
//! These take the host's context; `rdil_test::wait_until` (no context) is what the `try_`
//! checks and the spies use, turning whatever `rdil_test::set_pump` installed.
//!
//! [`wait`] and [`wait_until`] run on real time, for tests whose answers come from
//! threads (a fake network, a worker pool). A screen's own clock is virtual: a `TestCase`
//! hands [`wait_until_with`] the frame it runs each turn.

use rdil_core::frame::{FrameHost, run_frame_tasks};
use rdil_core::post::run_posted;
use rdil_core::timer::run_due_timers;
use rdil_core::{PostHost, TimerHost};
use std::time::{Duration, Instant};

/// One turn: posted work, frame tasks, due timers, posted work again.
pub fn pump<C: PostHost + TimerHost + FrameHost>(cx: &mut C) {
    run_posted(cx);
    run_frame_tasks(cx);
    run_due_timers(cx);
    run_posted(cx);
}

/// Pumps for `ms` milliseconds of real time.
pub fn wait<C: PostHost + TimerHost + FrameHost>(cx: &mut C, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        pump(cx);
        std::thread::sleep(Duration::from_millis(1));
        if Instant::now() >= until {
            break;
        }
    }
}

/// Pumps until `done` or `timeout_ms` of real time has passed; true if it came true.
pub fn wait_until<C: PostHost + TimerHost + FrameHost>(cx: &mut C, mut done: impl FnMut(&mut C) -> bool, timeout_ms: u64) -> bool {
    let until = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        pump(cx);
        if done(cx) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// [`wait_until`] inside a screen's test: each turn also runs one of the screen's frames
/// (`frame`, which returns its virtual time in seconds after it), so an animation, a Timer
/// or a binding the test waits on moves on the screen's clock. It gives up only once both
/// clocks -- the virtual one, and real time for an answer coming from a thread -- have
/// passed `timeout_ms`.
pub fn wait_until_with<C: PostHost + TimerHost + FrameHost>(cx: &mut C, mut done: impl FnMut(&mut C) -> bool, timeout_ms: u64, mut frame: impl FnMut(&mut C) -> f64) -> bool {
    let until = Instant::now() + Duration::from_millis(timeout_ms);
    if done(cx) {
        return true;
    }
    let start = frame(cx); // (the frame's own pump runs the frame tasks too)
    let mut now = start;
    loop {
        pump(cx);
        if done(cx) {
            return true;
        }
        let virtual_over = now - start >= timeout_ms as f64 / 1000.0;
        if virtual_over && Instant::now() >= until {
            return false;
        }
        // past the virtual deadline only real time is left to wait for (a thread's
        // answer): stop spinning frames as fast as they build
        if virtual_over {
            std::thread::sleep(Duration::from_millis(1));
        }
        now = frame(cx);
    }
}
