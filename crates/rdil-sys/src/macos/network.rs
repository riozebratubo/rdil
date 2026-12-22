//! Network.framework's path monitor (DIL's dil_net_status_apple.mm): what the system says
//! the network is, kept up to date on a serial queue of its own.

use super::objc::{BlockDescriptor, GlobalBlock};
use core::ffi::{c_char, c_void};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
    fn nw_path_monitor_set_update_handler(monitor: *mut c_void, handler: *mut c_void);
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_get_status(path: *mut c_void) -> i32;
    fn nw_path_is_expensive(path: *mut c_void) -> bool;
    fn nw_path_is_constrained(path: *mut c_void) -> bool;
    fn nw_path_uses_interface_type(path: *mut c_void, kind: i32) -> bool;
}

#[link(name = "System")]
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *mut c_void) -> *mut c_void;
}

const STATUS_SATISFIED: i32 = 1;
const IF_OTHER: i32 = 0;
const IF_WIFI: i32 = 1;
const IF_CELLULAR: i32 = 2;
const IF_WIRED: i32 = 3;

/// What a path is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Wifi,
    Wired,
    Cellular,
    /// a VPN's utun, a Thunderbolt bridge, an iPhone over USB
    Other,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Path {
    pub online: bool,
    pub metered: bool,
    pub kind: Kind,
}

struct State {
    last: Option<Path>,
    changed: Option<fn()>,
}

static STATE: Mutex<State> = Mutex::new(State { last: None, changed: None });
static FIRST: Condvar = Condvar::new();

extern "C" fn on_path(_block: *mut c_void, path: *mut c_void) {
    // SAFETY: the path the monitor hands its handler, alive for the call.
    let p = unsafe {
        let online = nw_path_get_status(path) == STATUS_SATISFIED;
        let kind = if !online {
            Kind::None
        } else if nw_path_uses_interface_type(path, IF_WIFI) {
            Kind::Wifi
        } else if nw_path_uses_interface_type(path, IF_WIRED) {
            Kind::Wired
        } else if nw_path_uses_interface_type(path, IF_CELLULAR) {
            Kind::Cellular
        } else if nw_path_uses_interface_type(path, IF_OTHER) {
            Kind::Other
        } else {
            Kind::Unknown
        };
        Path { online, metered: online && (nw_path_is_expensive(path) || nw_path_is_constrained(path)), kind }
    };
    let cb = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.last = Some(p);
        s.changed
    };
    FIRST.notify_all();
    if let Some(cb) = cb {
        cb();
    }
}

static DESC: BlockDescriptor = BlockDescriptor::new(c"v@?@");
static HANDLER: GlobalBlock = GlobalBlock::new(on_path as *const c_void, &DESC);

/// Starts the monitor once, and waits up to half a second for its first answer.
fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        // SAFETY: a monitor of the process's, never released; its handler is a global block
        // whose function reads only statics.
        unsafe {
            let q = dispatch_queue_create(c"rdil.net.reachability".as_ptr(), core::ptr::null_mut());
            let m = nw_path_monitor_create();
            nw_path_monitor_set_queue(m, q);
            nw_path_monitor_set_update_handler(m, HANDLER.as_id().cast());
            nw_path_monitor_start(m);
        }
        let s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = FIRST.wait_timeout_while(s, Duration::from_millis(500), |s| s.last.is_none());
    });
}

/// What the network is now; None before the system has said.
pub fn now() -> Option<Path> {
    start();
    STATE.lock().unwrap_or_else(|e| e.into_inner()).last
}

/// `changed` is called (on the monitor's queue) whenever the path moves; None stops it.
pub fn watch(changed: Option<fn()>) {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).changed = changed;
    start();
}
