//! rdil-keepalive: keep the app running in the background behind a quiet notification,
//! and run an rdil-work task whenever some content changes (DIL's dil/keepalive; the app's
//! KEEP_ALIVE, the facade's `keep_alive` feature): what a backup app needs to react to a new
//! photo in seconds rather than when JobScheduler gets round to it.
//!
//! Android: a foreground service (dil.DilKeepAlive, type specialUse) with a low-importance
//! notification; it watches the URIs with ContentObservers and runs the task in the app's
//! process, on a thread of its own, `delay_ms` after the changes stop. It is sticky and
//! started again after a reboot while it was on. Android 12+ lets a foreground service start
//! only while the app is in front: call start() from the app.
//!
//! Elsewhere available() is false and start() answers false: a desktop app is a process that
//! keeps running anyway.

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// a registered rdil-work task
    pub task: String,
    /// its Task::data()
    pub data: String,
    /// the notification's
    pub title: String,
    pub text: String,
    /// content:// URIs; their descendants count
    pub watch_uris: Vec<String>,
    /// after the last change
    pub delay_ms: i64,
    pub restart_on_boot: bool,
    /// also run the task when a network comes up or changes
    pub watch_network: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { task: String::new(), data: String::new(), title: String::new(), text: String::new(), watch_uris: Vec::new(), delay_ms: 3000, restart_on_boot: true, watch_network: false }
    }
}

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub use android::{available, battery_exempt, open_vendor_screen, request_battery_exemption, running, set_text, start, stop, vendor_screen};

#[cfg(not(target_os = "android"))]
mod none {
    use super::Options;
    pub fn available() -> bool {
        false
    }
    pub fn start(_o: &Options) -> bool {
        false
    }
    pub fn stop() {}
    pub fn running() -> bool {
        false
    }
    pub fn set_text(_title: &str, _text: &str) {}
    /// Exempt from battery optimisation (always, where there is none).
    pub fn battery_exempt() -> bool {
        true
    }
    pub fn request_battery_exemption() -> bool {
        false
    }
    /// This phone maker's own screen ("Autostart"), or "".
    pub fn vendor_screen() -> String {
        String::new()
    }
    pub fn open_vendor_screen() -> bool {
        false
    }
}
#[cfg(not(target_os = "android"))]
pub use none::*;
