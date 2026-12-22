//! What a backend supplies (DIL's dil::net::backend): one hop of HTTP on the calling
//! thread, logging, and reachability's platform half.
//!
//! The platform's backend is the default; a test installs its own with [`set`] (the fake
//! server of DIL's tests/net-core/net_fake_backend.h is `crate::fake`).

use crate::status::Reachability;
use crate::{Request, Response};
use std::sync::{Arc, RwLock};

#[cfg(windows)]
pub mod win32;
#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub mod socket_android;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod curl;
#[cfg(target_os = "macos")]
pub mod apple;
pub mod h1;

/// A Content-Length's value; -1 when there is none or it is not a number.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn content_length(h: &crate::Headers) -> i64 {
    let Some(len) = h.find("Content-Length") else { return -1 };
    let (mut v, mut digits) = (0i64, false);
    for c in len.bytes() {
        if c == b' ' {
            continue;
        }
        if !c.is_ascii_digit() || v > (i64::MAX - 9) / 10 {
            return -1;
        }
        digits = true;
        v = v * 10 + (c - b'0') as i64;
    }
    if digits { v } else { -1 }
}

/// What breaks a hop out of a blocking read, from another thread.
pub type Abort = Arc<dyn Fn() + Send + Sync>;

/// The bytes of one hop, in and out, and what the core must be able to do to a hop that
/// is already moving (DIL's backend::Transfer). Called on the worker performing it.
pub trait Transfer {
    /// The answer being filled.
    fn out(&mut self) -> &mut Response;
    /// How long the body is, or -1 (send it chunked).
    fn length(&self) -> i64;
    /// Fills up to `buf.len()` bytes of the body; 0 at its end.
    fn pull(&mut self, buf: &mut [u8]) -> usize;
    /// The answer's bytes, in order. False stops the transfer (the core fills in why).
    fn push(&mut self, data: &[u8]) -> bool;
    fn sent(&mut self, n: i64, total: i64);
    fn received(&mut self, n: i64, total: i64);
    /// Polled before each block; true means stop.
    fn cancelled(&mut self) -> bool;
    /// The status line and headers are in (once per hop, before the first `received`).
    fn answering(&mut self);
    /// Registers what another thread can abort (None clears it, before it goes away).
    fn abortable(&mut self, abort: Option<Abort>);
    /// The body again from its first byte; false when it cannot be.
    fn rewind(&mut self) -> bool;
}

/// A platform's (or a test's) side.
#[derive(Clone, Copy)]
pub struct Backend {
    /// One hop. Never follows a redirect: it returns the 3xx with its Location.
    pub perform: fn(r: &Request, t: &mut dyn Transfer),
    pub log_enabled: fn() -> bool,
    pub log: fn(text: &str),
    /// What the network is now; false when the platform could not be asked.
    pub reachability: fn(out: &mut Reachability) -> bool,
    /// Start listening; `changed` may be called from any thread.
    pub watch_reachability: fn(changed: fn()),
    pub unwatch_reachability: fn(),
    pub reachability_foreground: fn(visible: bool),
}

static OVERRIDE: RwLock<Option<Backend>> = RwLock::new(None);

/// Installs a backend in place of the platform's (a test's); None goes back.
pub fn set(b: Option<Backend>) {
    *OVERRIDE.write().unwrap_or_else(|p| p.into_inner()) = b;
}

pub(crate) fn current() -> Backend {
    if let Some(b) = *OVERRIDE.read().unwrap_or_else(|p| p.into_inner()) {
        return b;
    }
    platform()
}

fn platform() -> Backend {
    #[cfg(windows)]
    return win32::BACKEND;
    #[cfg(target_os = "android")]
    return android::BACKEND;
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    return curl::BACKEND;
    #[cfg(target_os = "macos")]
    return apple::BACKEND;
    #[allow(unreachable_code)]
    NONE
}

/// What a target with no network has: every request is Unsupported.
pub const NONE: Backend = Backend {
    perform: |_, t| {
        t.out().error = crate::Error::Unsupported;
        t.out().message = "no network backend on this platform".to_string();
    },
    log_enabled: env_log_enabled,
    log: stderr_log,
    reachability: |_| false,
    watch_reachability: |_| {},
    unwatch_reachability: || {},
    reachability_foreground: |_| {},
};

/// A log's switch, read once a request: the system property `prop` on Android (`adb shell
/// setprop debug.dil.net 1`), the environment variable `env` elsewhere. Set, and not to 0.
pub(crate) fn switched_on(env: &str, prop: &str) -> bool {
    #[cfg(target_os = "android")]
    let v = {
        let _ = env;
        rdil_sys::android::ndk::system_property(prop)
    };
    #[cfg(not(target_os = "android"))]
    let v = {
        let _ = prop;
        std::env::var(env).unwrap_or_default()
    };
    !v.is_empty() && !v.starts_with('0')
}

/// debug.dil.net / DIL_NET_LOG.
pub fn env_log_enabled() -> bool {
    switched_on("DIL_NET_LOG", "debug.dil.net")
}

/// One line under the "dilnet" tag.
pub fn stderr_log(text: &str) {
    rdil_core::log::info("dilnet", text);
}

pub fn perform(r: &Request, t: &mut dyn Transfer) {
    (current().perform)(r, t)
}

pub fn log_enabled() -> bool {
    (current().log_enabled)()
}

pub fn log(text: &str) {
    (current().log)(text)
}
