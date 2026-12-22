//! The running instance, as another process of the same app finds it (D92 stage 4; DIL's
//! dil_instance_port.mm): a CFMessagePort named "<app id>.DilInstance" on the main run
//! loop. What the bus name is on Linux and WM_COPYDATA on Windows: a launch by launchd
//! hands its alarm over with [`send`], and the instance's [`serve`] handler takes it, on
//! the main thread.
//!
//! A message is a number (what it is: Fire, Due, ...) and a few bytes.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::cf::{CFDataRef, CFIndex, CFRunLoopRef, CFStringRef, Cf, cf_string};
use core::ffi::c_void;
use std::sync::Mutex;

type CFMessagePortRef = *mut c_void;
type Callout = extern "C" fn(CFMessagePortRef, i32, CFDataRef, *mut c_void) -> CFDataRef;

#[repr(C)]
struct PortContext {
    version: CFIndex,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: CFStringRef;
    fn CFRunLoopGetMain() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: *mut c_void, mode: CFStringRef);
    fn CFMessagePortCreateLocal(alloc: *const c_void, name: CFStringRef, callout: Callout, ctx: *mut PortContext, should_free: *mut u8) -> CFMessagePortRef;
    fn CFMessagePortCreateRemote(alloc: *const c_void, name: CFStringRef) -> CFMessagePortRef;
    fn CFMessagePortCreateRunLoopSource(alloc: *const c_void, port: CFMessagePortRef, order: CFIndex) -> *mut c_void;
    fn CFMessagePortSendRequest(port: CFMessagePortRef, msgid: i32, data: CFDataRef, send_timeout: f64, rcv_timeout: f64, reply_mode: CFStringRef, reply: *mut CFDataRef) -> i32;
    fn CFDataCreate(alloc: *const c_void, bytes: *const u8, n: CFIndex) -> CFDataRef;
    fn CFDataGetLength(d: CFDataRef) -> CFIndex;
    fn CFDataGetBytePtr(d: CFDataRef) -> *const u8;
}

/// The port's name for an app.
pub fn port_name(app_id: &str) -> String {
    format!("{app_id}.DilInstance")
}

static HANDLER: Mutex<Option<fn(i32, Vec<u8>)>> = Mutex::new(None);
/// The local port, kept for the process once made (0 before).
static PORT: Mutex<usize> = Mutex::new(0);

extern "C" fn callout(_port: CFMessagePortRef, msgid: i32, data: CFDataRef, _info: *mut c_void) -> CFDataRef {
    let bytes = if data.is_null() {
        Vec::new()
    } else {
        let n = unsafe { CFDataGetLength(data) }.max(0) as usize;
        let p = unsafe { CFDataGetBytePtr(data) };
        if p.is_null() { Vec::new() } else { unsafe { core::slice::from_raw_parts(p, n) }.to_vec() }
    };
    if let Some(h) = *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
        h(msgid, bytes);
    }
    core::ptr::null()
}

/// This process answers as the app's instance; `handler` is called on the main thread with
/// each message. False when another process already does (or the port could not be made).
/// Main thread.
pub fn serve(app_id: &str, handler: fn(i32, Vec<u8>)) -> bool {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    let mut port = PORT.lock().unwrap_or_else(|e| e.into_inner());
    if *port != 0 {
        return true;
    }
    let name = cf_string(&port_name(app_id));
    let mut ctx = PortContext { version: 0, info: core::ptr::null_mut(), retain: core::ptr::null(), release: core::ptr::null(), copy_description: core::ptr::null() };
    let mut should_free = 0u8;
    // the port and its source are the process's: never released
    let p = unsafe { CFMessagePortCreateLocal(core::ptr::null(), name.0, callout, &mut ctx, &mut should_free) };
    if p.is_null() {
        return false; // the name is taken: another instance serves
    }
    let src = unsafe { CFMessagePortCreateRunLoopSource(core::ptr::null(), p, 0) };
    if src.is_null() {
        return false;
    }
    unsafe { CFRunLoopAddSource(CFRunLoopGetMain(), src, kCFRunLoopCommonModes) };
    *port = p as usize;
    true
}

/// Hands `msgid` and `data` to the app's running instance: true when one took it.
pub fn send(app_id: &str, msgid: i32, data: &[u8]) -> bool {
    let name = cf_string(&port_name(app_id));
    let remote = Cf(unsafe { CFMessagePortCreateRemote(core::ptr::null(), name.0) });
    if remote.is_null() {
        return false;
    }
    let d = Cf(unsafe { CFDataCreate(core::ptr::null(), data.as_ptr(), data.len() as CFIndex) });
    // kCFMessagePortSuccess is 0; no reply asked for
    unsafe { CFMessagePortSendRequest(remote.0 as CFMessagePortRef, msgid, d.0, 5.0, 0.0, core::ptr::null(), core::ptr::null_mut()) == 0 }
}
