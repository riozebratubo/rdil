//! Push on the Mac: APNs (D92 stage 4; DIL's dil_push_apple.mm). The token is the system's
//! (registerForRemoteNotifications), its callbacks added at run time to the class of the
//! host's application delegate; a data push arrives at
//! application:didReceiveRemoteNotification:. A push with a notification part is shown by
//! the system, and its tap reaches usernotify.rs's delegate (a tap with source "push").
//!
//! The app needs the aps-environment entitlement, from a provisioning profile of the
//! developer's: without it the token never comes, and the log says why.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, ClassBuilder, Id, Imp, Sel, msg, sel, string_of};
use std::sync::Mutex;

/// What a push carried: aps.alert's title and body, and every other key as data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Push {
    pub title: String,
    pub body: String,
    pub data: Vec<(String, String)>,
}

struct Hooks {
    token: Option<fn(String)>,
    message: Option<fn(Push)>,
}

static HOOKS: Mutex<Hooks> = Mutex::new(Hooks { token: None, message: None });

fn hooks() -> std::sync::MutexGuard<'static, Hooks> {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A value as text: an NSString as it is, anything else its description.
fn text(v: Id) -> String {
    if v.is_null() {
        return String::new();
    }
    if objc::is_kind(v, c"NSString") { string_of(v) } else { string_of(msg!(Id; v, "description")) }
}

/// A push's user info, read.
pub fn push_of(info: Id) -> Push {
    let mut p = Push::default();
    if info.is_null() {
        return p;
    }
    let aps: Id = msg!(Id; info, "objectForKey:", objc::ns_string("aps") => Id);
    let alert: Id = if aps.is_null() { core::ptr::null_mut() } else { msg!(Id; aps, "objectForKey:", objc::ns_string("alert") => Id) };
    if !alert.is_null() {
        if objc::is_kind(alert, c"NSString") {
            p.body = string_of(alert);
        } else if objc::is_kind(alert, c"NSDictionary") {
            p.title = text(msg!(Id; alert, "objectForKey:", objc::ns_string("title") => Id));
            p.body = text(msg!(Id; alert, "objectForKey:", objc::ns_string("body") => Id));
        }
    }
    for k in objc::array_items(msg!(Id; info, "allKeys")) {
        let key = text(k);
        if key != "aps" {
            p.data.push((key, text(msg!(Id; info, "objectForKey:", k => Id))));
        }
    }
    p
}

extern "C" fn did_register(_this: Id, _sel: Sel, _app: Id, token: Id) {
    let n: usize = msg!(usize; token, "length");
    let p: *const u8 = msg!(*const u8; token, "bytes");
    let bytes = if p.is_null() || n == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(p, n) } };
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let h = hooks().token;
    if let Some(h) = h {
        h(hex);
    }
}

extern "C" fn did_fail(_this: Id, _sel: Sel, _app: Id, err: Id) {
    let why = if err.is_null() { String::new() } else { string_of(msg!(Id; err, "localizedDescription")) };
    eprintln!("rdil: APNs gave no token: {why} (the app needs the aps-environment entitlement, from a provisioning profile)");
}

extern "C" fn did_receive(_this: Id, _sel: Sel, _app: Id, info: Id) {
    let p = push_of(info);
    let h = hooks().message;
    if let Some(h) = h {
        h(p);
    }
}

/// Asks APNs for the token: `token` hears it, `message` each data push, on the main
/// thread. Main thread, after the application's delegate is set.
pub fn start(token: fn(String), message: fn(Push)) -> bool {
    {
        let mut h = hooks();
        h.token = Some(token);
        h.message = Some(message);
    }
    let _pool = objc::Pool::new();
    let app: Id = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    let delegate: Id = if app.is_null() { core::ptr::null_mut() } else { msg!(Id; app, "delegate") };
    if delegate.is_null() {
        return false;
    }
    let mut b = ClassBuilder::existing(objc::class_of(delegate));
    // SAFETY: each function's signature is the one its types encode, AppKit's for the
    // selector; class_addMethod leaves a method the delegate has already.
    unsafe {
        b.add(sel!("application:didRegisterForRemoteNotificationsWithDeviceToken:"), core::mem::transmute::<*const (), Imp>(did_register as *const ()), c"v@:@@");
        b.add(sel!("application:didFailToRegisterForRemoteNotificationsWithError:"), core::mem::transmute::<*const (), Imp>(did_fail as *const ()), c"v@:@@");
        b.add(sel!("application:didReceiveRemoteNotification:"), core::mem::transmute::<*const (), Imp>(did_receive as *const ()), c"v@:@@");
    }
    let _: () = msg!((); app, "registerForRemoteNotifications");
    true
}

/// Gives the token up.
pub fn stop() {
    let _pool = objc::Pool::new();
    let app: Id = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    if !app.is_null() {
        let _: () = msg!((); app, "unregisterForRemoteNotifications");
    }
}
