//! rdil_test's pump / wait / wait_until over the headless host (DIL's dil_test_loop).

use rdil_core::frame::FrameHost;
use rdil_core::timer::after;
use rdil_core::{PostHost, TimerHost};
use rdil_host_headless::Headless;
use rdil_test::host_loop::{pump, wait, wait_until, wait_until_with};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

static HOOK_RUNS: AtomicU32 = AtomicU32::new(0);

fn hook(_: &mut Headless) {
    HOOK_RUNS.fetch_add(1, Ordering::Relaxed);
}

#[test]
fn a_turn_runs_posted_work_hooks_and_due_timers() {
    let mut h = Headless::manual();
    let seen = Arc::new(AtomicU32::new(0));
    h.frame_tasks().add(hook);
    let s = seen.clone();
    h.posted().post_local(move |h: &mut Headless| {
        s.fetch_add(1, Ordering::Relaxed);
        // posted while the turn runs: the turn's second drain takes it
        let s = s.clone();
        h.posted().post_local(move |_| {
            s.fetch_add(10, Ordering::Relaxed);
        });
    });
    let s = seen.clone();
    after(&mut h, 5.0, move |_: &mut Headless| {
        s.fetch_add(100, Ordering::Relaxed);
    });
    let before = HOOK_RUNS.load(Ordering::Relaxed);
    pump(&mut h);
    assert_eq!(seen.load(Ordering::Relaxed), 11);
    assert_eq!(HOOK_RUNS.load(Ordering::Relaxed), before + 1);
    h.advance(5.0);
    pump(&mut h);
    assert_eq!(seen.load(Ordering::Relaxed), 111);
}

#[test]
fn wait_until_takes_an_answer_from_a_thread() {
    let mut h = Headless::new();
    let got = Arc::new(AtomicU32::new(0));
    let poster = h.posted().poster();
    let g = got.clone();
    let worker = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        poster.post(move |_: &mut Headless| g.store(7, Ordering::Relaxed));
    });
    let g = got.clone();
    assert!(wait_until(&mut h, move |_| g.load(Ordering::Relaxed) == 7, 5000));
    worker.join().unwrap();
    assert!(!wait_until(&mut h, |_| false, 20));
    let t0 = h.now_ms();
    wait(&mut h, 15);
    assert!(h.now_ms() - t0 >= 15.0);
}

#[test]
fn wait_until_with_moves_the_screen_clock() {
    // a timer on the virtual clock, which only the frame handed in moves: 16 ms a turn
    let mut h = Headless::manual();
    let done = Arc::new(AtomicU32::new(0));
    let d = done.clone();
    after(&mut h, 100.0, move |_: &mut Headless| d.store(1, Ordering::Relaxed));
    let d = done.clone();
    let frame = |h: &mut Headless| {
        h.advance(16.0);
        h.begin_frame();
        h.now_ms() / 1000.0
    };
    assert!(wait_until_with(&mut h, move |_| d.load(Ordering::Relaxed) == 1, 5000, frame));
    assert!(h.now_ms() >= 100.0 && h.now_ms() < 200.0);
    assert!(h.frame_serial() >= 7);
}
