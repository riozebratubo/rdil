//! The system's clocks, where there is a system.
//!
//! On a target with no operating system the standard library has no clock behind it, and
//! asking it for the time is a panic. Everything in rdil that reads a clock on its own
//! account asks here instead: the monotonic one is then simply not there (None: a duration
//! nobody measures), and the wall clock is whatever the host said it is ([`set_wall_clock`],
//! a board with a real-time clock), 1970 until it does.

use std::sync::Mutex;
use std::time::Instant;

/// `Instant::now()`; None where there is no clock to ask.
pub fn instant_now() -> Option<Instant> {
    if cfg!(any(windows, unix)) { Some(Instant::now()) } else { None }
}

static WALL: Mutex<Option<fn() -> i64>> = Mutex::new(None);

/// The wall clock of a host that has one and no operating system to ask: ms since 1970.
pub fn set_wall_clock(now_ms: fn() -> i64) {
    if let Ok(mut w) = WALL.lock() {
        *w = Some(now_ms);
    }
}

/// Milliseconds since 1970 (UTC).
pub fn unix_ms() -> i64 {
    if let Some(f) = WALL.lock().ok().and_then(|w| *w) {
        return f();
    }
    #[cfg(any(windows, unix))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
    #[cfg(not(any(windows, unix)))]
    0
}
