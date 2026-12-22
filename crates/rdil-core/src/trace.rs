//! Trace markers for a system trace (DIL's dil_trace.h): named slices on the calling
//! thread, which Perfetto and systrace show beside the scheduler and the graphics stack.
//!
//! Only a host with something to trace into hands its calls over ([`set_api`]: Android's,
//! ATrace); elsewhere, and while nothing records, a marker costs the read of one flag, so
//! the markers stay in release builds.
//!
//! ```ignore
//! let _t = trace::scope("decode picture");   // a slice to the end of the block
//! ```

use std::sync::OnceLock;

/// The platform's calls. `begin` and `end` pair on one thread.
#[derive(Clone, Copy, Debug)]
pub struct Api {
    /// whether a trace is recording this app now
    pub enabled: fn() -> bool,
    pub begin: fn(&str),
    pub end: fn(),
    /// a value over time
    pub counter: fn(&str, i64),
}

static API: OnceLock<Api> = OnceLock::new();

/// The host's, once.
pub fn set_api(api: Api) {
    let _ = API.set(api);
}

pub fn enabled() -> bool {
    API.get().is_some_and(|a| (a.enabled)())
}

pub fn begin(name: &str) {
    if let Some(a) = API.get() {
        (a.begin)(name);
    }
}

pub fn end() {
    if let Some(a) = API.get() {
        (a.end)();
    }
}

pub fn counter(name: &str, value: i64) {
    if enabled()
        && let Some(a) = API.get()
    {
        (a.counter)(name, value);
    }
}

/// A slice open until it is dropped.
#[derive(Debug)]
pub struct Scope(bool);

#[must_use]
pub fn scope(name: &str) -> Scope {
    let on = enabled();
    if on {
        begin(name);
    }
    Scope(on)
}

impl Drop for Scope {
    fn drop(&mut self) {
        if self.0 {
            end();
        }
    }
}
