//! rdil_core::worker::SerialWorker: tasks in order, the tick, and stop() or dropping it from
//! one of its own tasks -- which in DIL joined the worker's own thread ("resource deadlock
//! would occur", then std::terminate; review 2026-11-01). DIL's
//! tests/runtime-threads/worker_test.cpp. A task that reaches its own worker holds it
//! through an `Arc<Mutex<..>>`, as Rust asks.

use rdil_core::worker::SerialWorker;
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

fn wait_for(flag: &AtomicBool, ms: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while !flag.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
    }
    flag.load(Ordering::SeqCst)
}

rdil_test!(SerialWorker, tasks_run_in_order_on_one_thread, {
    let mut w = SerialWorker::new();
    let seen = Arc::new(Mutex::new(String::new()));
    let ids: Arc<Mutex<[Option<ThreadId>; 2]>> = Arc::default();
    let done = Arc::new(AtomicBool::new(false));
    for i in 0..5 {
        let (seen, ids) = (seen.clone(), ids.clone());
        w.post(move || {
            seen.lock().unwrap().push(char::from(b'0' + i as u8));
            ids.lock().unwrap()[if i == 0 { 0 } else { 1 }] = Some(std::thread::current().id());
        });
    }
    let d = done.clone();
    w.post(move || d.store(true, Ordering::SeqCst));
    verify!(wait_for(&done, 3000));
    compare!(seen.lock().unwrap().clone(), "01234");
    let ids = *ids.lock().unwrap();
    verify!(ids[0] == ids[1]);
    verify!(ids[0] != Some(std::thread::current().id()));
});

rdil_test!(SerialWorker, tick_repeats_until_cancelled, {
    let mut w = SerialWorker::new();
    let n = Arc::new(AtomicI32::new(0));
    let m = n.clone();
    w.tick(5, move || {
        m.fetch_add(1, Ordering::SeqCst);
    });
    let end = Instant::now() + Duration::from_secs(3);
    while n.load(Ordering::SeqCst) < 3 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
    }
    verify!(n.load(Ordering::SeqCst) >= 3);
    w.cancel_tick();
});

rdil_test!(SerialWorker, stop_from_its_own_task, {
    let after = Arc::new(AtomicBool::new(false));
    let later = Arc::new(AtomicBool::new(false));
    {
        let w = Arc::new(Mutex::new(SerialWorker::new()));
        let (me, a) = (w.clone(), after.clone());
        w.lock().unwrap().post(move || {
            me.lock().unwrap().stop(); // no self-join: returns, and the task goes on
            a.store(true, Ordering::SeqCst);
        });
        let l = later.clone();
        w.lock().unwrap().post(move || l.store(true, Ordering::SeqCst)); // dropped: stop() drops what is queued
        verify!(wait_for(&after, 3000));
        let l = later.clone();
        w.lock().unwrap().post(move || l.store(true, Ordering::SeqCst)); // refused once stopped
    } // dropped, after a stop() from inside: no join of a thread already let go
    std::thread::sleep(Duration::from_millis(50));
    verify!(!later.load(Ordering::SeqCst));
});

rdil_test!(SerialWorker, dropped_from_its_own_task, {
    let after = Arc::new(AtomicBool::new(false));
    let w: Arc<Mutex<Option<SerialWorker>>> = Arc::new(Mutex::new(Some(SerialWorker::new())));
    let (me, a) = (w.clone(), after.clone());
    w.lock().unwrap().as_mut().unwrap().post(move || {
        let gone = me.lock().unwrap().take();
        drop(gone); // the thread keeps what it runs on until this task returns
        a.store(true, Ordering::SeqCst);
    });
    verify!(wait_for(&after, 3000));
});

rdil_test_main!();
