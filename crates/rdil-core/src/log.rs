//! rdil's log (DIL's `dil_log.h`): one line to the platform's log under a tag -- logcat
//! on Android, stderr as "tag: text" on the desktop, once a host sets its sink.
//!
//! One hook sees every line first (the test framework installs it, for expected-log
//! checks and fail-on-warning). It returns true when it dealt with the line, and then
//! nothing is written. With no hook a line costs the write plus two uncontended locks.
//!
//! Safe from any thread; the hook and the sink are called on the thread that logs.

use std::io::Write;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }
}

/// true: the hook dealt with the line, and it is not written.
pub type Hook = fn(Level, &str, &str) -> bool;
/// Where a line goes when no hook took it.
pub type Sink = fn(Level, &str, &str);

// Logging is not on a hot path: a lock around two function pointers keeps this free of
// `unsafe` (D3). A poisoned lock (a hook panicked) still hands its value out.
static HOOK: Mutex<Option<Hook>> = Mutex::new(None);
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

fn load<F: Copy>(slot: &Mutex<Option<F>>) -> Option<F> {
    *slot.lock().unwrap_or_else(|p| p.into_inner())
}

/// Installs `hook` (`None` removes it) and returns the one it replaces.
pub fn set_hook(hook: Option<Hook>) -> Option<Hook> {
    core::mem::replace(&mut *HOOK.lock().unwrap_or_else(|p| p.into_inner()), hook)
}

/// The host's way to the platform log (logcat, OutputDebugString, ...). `None` puts
/// back the default, stderr.
pub fn set_sink(sink: Option<Sink>) {
    *SINK.lock().unwrap_or_else(|p| p.into_inner()) = sink;
}

fn stderr_sink(_level: Level, tag: &str, text: &str) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(tag.as_bytes());
    let _ = e.write_all(b": ");
    let _ = e.write_all(text.as_bytes());
    let _ = e.write_all(b"\n");
}

/// Logs one line, already written (no formatting happens here).
pub fn text(level: Level, tag: &str, text: &str) {
    if let Some(h) = load(&HOOK)
        && h(level, tag, text)
    {
        return;
    }
    match load(&SINK) {
        Some(s) => s(level, tag, text),
        None => stderr_sink(level, tag, text),
    }
}

pub fn debug(tag: &str, t: &str) {
    text(Level::Debug, tag, t)
}
pub fn info(tag: &str, t: &str) {
    text(Level::Info, tag, t)
}
pub fn warning(tag: &str, t: &str) {
    text(Level::Warning, tag, t)
}
pub fn error(tag: &str, t: &str) {
    text(Level::Error, tag, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn grab(level: Level, tag: &str, text: &str) -> bool {
        SEEN.lock().unwrap().push(crate::text::Text::new().s(level.name()).s(" ").s(tag).s(": ").s(text).into_string());
        true
    }

    #[test]
    fn hook_sees_lines_first() {
        let old = set_hook(Some(grab));
        warning("t", "one");
        error("t", "two");
        let back = set_hook(old);
        assert!(back.is_some());
        let seen = SEEN.lock().unwrap().clone();
        assert!(seen.iter().any(|l| l == "warning t: one"));
        assert!(seen.iter().any(|l| l == "error t: two"));
    }
}
