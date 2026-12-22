//! The two-phase read timeout (DIL's dil_net_watchdog.cpp): one thread that knows every
//! hop's clock and, when a phase runs out, breaks the hop out of what it is blocked in
//! through the same registration a cancel uses. The thread exists only while there is a
//! watch, and goes after a few idle seconds.
//!
//! first byte: from the hop's start, pushed back when request bytes go out; ends when the
//! headers are in. stall: from then, pushed back when body bytes arrive. touch() is a
//! relaxed store that never wakes the thread.

use crate::detail::{self, Watch, WatchFire};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

fn now_ms() -> i64 {
    static T0: LazyLock<Instant> = LazyLock::new(Instant::now);
    T0.elapsed().as_millis() as i64
}

const THREAD_IDLE_MS: i64 = 5000;

struct Clock {
    fire: WatchFire,
    first: i32,
    stall: i32,
    last: AtomicI64,
    phase: AtomicI32,
    /// guarded by the manager's lock in DIL; atomics here
    fired: AtomicBool,
    firing: AtomicBool,
}

impl Clock {
    fn deadline(&self) -> i64 {
        let limit = if self.phase.load(Ordering::Acquire) == 0 { self.first } else { self.stall };
        if limit <= 0 {
            return -1;
        }
        self.last.load(Ordering::Relaxed) + limit as i64
    }
}

struct Manager {
    watches: Vec<Arc<Clock>>,
    running: bool,
}

static M: Mutex<Manager> = Mutex::new(Manager { watches: Vec::new(), running: false });
static WAKE: Condvar = Condvar::new();
static SETTLED: Condvar = Condvar::new();

fn lock() -> std::sync::MutexGuard<'static, Manager> {
    M.lock().unwrap_or_else(|p| p.into_inner())
}

fn thread_main() {
    let mut g = lock();
    let mut idle_since = -1i64;
    loop {
        let now = now_ms();
        let mut next = -1i64;
        let mut due: Option<Arc<Clock>> = None;
        for w in &g.watches {
            if w.fired.load(Ordering::Relaxed) {
                continue;
            }
            let d = w.deadline();
            if d < 0 {
                continue;
            }
            if d <= now {
                due = Some(w.clone());
                break;
            }
            if next < 0 || d < next {
                next = d;
            }
        }
        if let Some(w) = due {
            w.fired.store(true, Ordering::Relaxed);
            w.firing.store(true, Ordering::Relaxed);
            let phase = w.phase.load(Ordering::Acquire);
            drop(g);
            (w.fire)(phase);
            g = lock();
            w.firing.store(false, Ordering::Relaxed);
            SETTLED.notify_all();
            continue;
        }
        if g.watches.is_empty() {
            if idle_since < 0 {
                idle_since = now;
            } else if now - idle_since >= THREAD_IDLE_MS {
                g.running = false;
                return;
            }
            g = WAKE.wait_timeout(g, Duration::from_millis(THREAD_IDLE_MS as u64)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        idle_since = -1;
        g = if next < 0 { WAKE.wait(g).unwrap_or_else(|e| e.into_inner()) } else { WAKE.wait_timeout(g, Duration::from_millis((next - now + 1) as u64)).unwrap_or_else(|e| e.into_inner()).0 };
    }
}

struct Handle(Arc<Clock>);

impl Watch for Handle {
    fn touch(&self) {
        self.0.last.store(now_ms(), Ordering::Relaxed);
    }
    fn answering(&self) {
        self.0.last.store(now_ms(), Ordering::Relaxed);
        self.0.phase.store(1, Ordering::Release);
        WAKE.notify_all();
    }
    fn stop(&self) {
        let mut g = lock();
        while self.0.firing.load(Ordering::Relaxed) {
            g = SETTLED.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        g.watches.retain(|w| !Arc::ptr_eq(w, &self.0));
        let none_left = g.watches.is_empty();
        drop(g);
        if none_left {
            WAKE.notify_all();
        }
    }
}

fn start(first_ms: i32, stall_ms: i32, fire: WatchFire) -> Arc<dyn Watch> {
    let c = Arc::new(Clock { fire, first: first_ms.max(0), stall: stall_ms.max(0), last: AtomicI64::new(now_ms()), phase: AtomicI32::new(0), fired: AtomicBool::new(false), firing: AtomicBool::new(false) });
    let spawn = {
        let mut g = lock();
        g.watches.push(c.clone());
        !std::mem::replace(&mut g.running, true)
    };
    if spawn {
        let _ = std::thread::Builder::new().name("dilnet-watchdog".to_string()).spawn(thread_main);
    } else {
        WAKE.notify_all();
    }
    Arc::new(Handle(c))
}

/// Installs the hooks (what Request::phases does).
pub fn enable() {
    detail::set_watch_hooks(Some(start));
}
