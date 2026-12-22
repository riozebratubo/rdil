//! Local notifications through UNUserNotificationCenter (DIL's dil_notify_apple.mm, the
//! part that speaks to the system; rdil-notify's apple.rs is the rest).
//!
//! A notification is a request with a content and a trigger; it carries its payload and id
//! in its user info, so the tap that launches the app (or brings it forward) hands them
//! back even if the process was killed in between. Only an app in a bundle has a centre: a
//! bare executable (a test's) would throw at the first call, so [`available`] is false
//! there and nothing here is called.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, BlockDescriptor, GlobalBlock, Id, Imp, Sel, msg, ns_string, sel, string_of};
use core::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

/// UNAuthorizationStatus, once read (-1 before).
static STATUS: AtomicI32 = AtomicI32::new(-1);

pub const STATUS_DENIED: i32 = 1;
pub const STATUS_AUTHORIZED: i32 = 2;

struct Hooks {
    tap: Option<fn(i32, String)>,
    /// a push's notification tapped (its payload): D92 stage 4
    push_tap: Option<fn(String)>,
    asked: Option<fn(bool)>,
    /// a button of an alarm's notification: (alarm id, action id, payload)
    act: Option<fn(i32, String, String)>,
}

static HOOKS: Mutex<Hooks> = Mutex::new(Hooks { tap: None, push_tap: None, asked: None, act: None });

/// What a tap on a push's notification (shown by the system) runs, on the main thread:
/// its payload, as Android's -- the data's "dil_payload", or all of it as key=value lines.
pub fn set_push_tap_hook(h: Option<fn(String)>) {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner()).push_tap = h;
}
/// The alarms' categories, by alarm id (each its own buttons): what setNotificationCategories
/// is given whole each time one changes. Retained NSObjects, kept while their alarm is.
static CATEGORIES: Mutex<Vec<(i32, usize)>> = Mutex::new(Vec::new());
static DELEGATE: Mutex<usize> = Mutex::new(0);

const PAYLOAD_KEY: &str = "dil.payload";
const ID_KEY: &str = "dil.id";
const KIND_KEY: &str = "dil.kind";

/// Whether this process has a centre: an app in a bundle.
pub fn available() -> bool {
    static BUNDLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BUNDLED.get_or_init(|| {
        let _pool = objc::Pool::new();
        let b: Id = msg!(Id; objc::class(c"NSBundle"), "mainBundle");
        let id: Id = msg!(Id; b, "bundleIdentifier");
        !id.is_null() && !string_of(id).is_empty()
    })
}

fn center() -> Id {
    msg!(Id; objc::class(c"UNUserNotificationCenter"), "currentNotificationCenter")
}

fn ident(id: i32) -> Id {
    ns_string(&format!("dil.{id}"))
}

/// The status as last read: -1 before the first answer.
pub fn status() -> i32 {
    STATUS.load(Ordering::Acquire)
}

extern "C" fn on_settings(_block: Id, settings: Id) {
    let s: isize = msg!(isize; settings, "authorizationStatus");
    STATUS.store(s as i32, Ordering::Release);
}

static SETTINGS_DESC: BlockDescriptor = BlockDescriptor::new(c"v@?@");
static SETTINGS_BLOCK: GlobalBlock = GlobalBlock::new(on_settings as *const c_void, &SETTINGS_DESC);

/// Asks the centre for its settings again; [`status`] has the answer when it comes.
pub fn refresh_status() {
    let _pool = objc::Pool::new();
    let _: () = msg!((); center(), "getNotificationSettingsWithCompletionHandler:", SETTINGS_BLOCK.as_id() => Id);
}

/// What the last authorization said, when it failed (its NSError's description).
static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

/// The last authorization's error; "" when it had none.
pub fn last_error() -> String {
    LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

extern "C" fn on_authorized(_block: Id, granted: objc::Bool, error: Id) {
    let g = objc::is(granted);
    if !error.is_null() {
        let d: Id = msg!(Id; error, "description");
        *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = string_of(d);
    }
    STATUS.store(if g { STATUS_AUTHORIZED } else { STATUS_DENIED }, Ordering::Release);
    let f = HOOKS.lock().unwrap_or_else(|e| e.into_inner()).asked;
    if let Some(f) = f {
        f(g);
    }
}

static AUTH_DESC: BlockDescriptor = BlockDescriptor::new(c"v@?B@");
static AUTH_BLOCK: GlobalBlock = GlobalBlock::new(on_authorized as *const c_void, &AUTH_DESC);

/// Asks the person (alert, sound, badge); `done` hears the answer on the centre's queue.
pub fn request_authorization(done: fn(bool)) {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner()).asked = Some(done);
    let _pool = objc::Pool::new();
    // UNAuthorizationOptionBadge | Sound | Alert
    let _: () = msg!((); center(), "requestAuthorizationWithOptions:completionHandler:", 7usize => usize, AUTH_BLOCK.as_id() => Id);
}

fn number(v: i32) -> Id {
    msg!(Id; objc::class(c"NSNumber"), "numberWithInt:", v => i32)
}

/// Posts `id`'s notification to show in `after_s` seconds (repeating at that interval when
/// `repeats`, which the system allows from a minute).
pub fn post(id: i32, title: &str, body: &str, payload: &str, silent: bool, after_s: f64, repeats: bool) {
    let _pool = objc::Pool::new();
    // released when `content` goes, after the request has taken it
    let content = objc::new_object(c"UNMutableNotificationContent");
    let c = content.id();
    let _: () = msg!((); c, "setTitle:", ns_string(title) => Id);
    let _: () = msg!((); c, "setBody:", ns_string(body) => Id);
    if !silent {
        let s: Id = msg!(Id; objc::class(c"UNNotificationSound"), "defaultSound");
        let _: () = msg!((); c, "setSound:", s => Id);
    }
    let keys = [ns_string(PAYLOAD_KEY), ns_string(ID_KEY)];
    let values = [ns_string(payload), number(id)];
    let info: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObjects:forKeys:count:", values.as_ptr() => *const Id, keys.as_ptr() => *const Id, 2usize => usize);
    let _: () = msg!((); c, "setUserInfo:", info => Id);
    let trigger: Id = msg!(Id; objc::class(c"UNTimeIntervalNotificationTrigger"), "triggerWithTimeInterval:repeats:", after_s => f64, objc::yes(repeats) => objc::Bool);
    let r: Id = msg!(Id; objc::class(c"UNNotificationRequest"), "requestWithIdentifier:content:trigger:", ident(id) => Id, c => Id, trigger => Id);
    let _: () = msg!((); center(), "addNotificationRequest:withCompletionHandler:", r => Id, core::ptr::null_mut::<c_void>() => Id);
}

fn alarm_ident(id: i32) -> Id {
    ns_string(&format!("dil.alarm.{id}"))
}

/// An alarm's notification (rdil-alarm's, D92 stage 4), shown now: time-sensitive, silent
/// (the app rings), with `actions` (id, label) as its buttons; one of them pressed reaches
/// the hook set with [`set_act_hook`], a tap the tap hook.
pub fn post_alarm(id: i32, title: &str, body: &str, payload: &str, actions: &[(String, String)]) {
    let _pool = objc::Pool::new();
    let cat_id = format!("dil.alarm.{id}");
    {
        let mut cats = CATEGORIES.lock().unwrap_or_else(|e| e.into_inner());
        let buttons: Vec<Id> = actions
            .iter()
            .take(4)
            .map(|(aid, label)| msg!(Id; objc::class(c"UNNotificationAction"), "actionWithIdentifier:title:options:", ns_string(aid) => Id, ns_string(label) => Id, 0usize => usize))
            .collect();
        let empty = objc::ns_array(&[]);
        let cat: Id = msg!(Id; objc::class(c"UNNotificationCategory"), "categoryWithIdentifier:actions:intentIdentifiers:options:", ns_string(&cat_id) => Id, objc::ns_array(&buttons) => Id, empty => Id, 0usize => usize);
        let kept = objc::retain(cat);
        if let Some(i) = cats.iter().position(|c| c.0 == id) {
            objc::release(cats[i].1 as Id);
            cats[i].1 = kept as usize;
        } else {
            cats.push((id, kept as usize));
        }
        let all: Vec<Id> = cats.iter().map(|c| c.1 as Id).collect();
        let set: Id = msg!(Id; objc::class(c"NSSet"), "setWithArray:", objc::ns_array(&all) => Id);
        let _: () = msg!((); center(), "setNotificationCategories:", set => Id);
    }
    let content = objc::new_object(c"UNMutableNotificationContent");
    let c = content.id();
    let _: () = msg!((); c, "setTitle:", ns_string(title) => Id);
    let _: () = msg!((); c, "setBody:", ns_string(body) => Id);
    let _: () = msg!((); c, "setCategoryIdentifier:", ns_string(&cat_id) => Id);
    if objc::is(msg!(objc::Bool; c, "respondsToSelector:", sel!("setInterruptionLevel:") => Sel)) {
        // UNNotificationInterruptionLevelTimeSensitive (macOS 12)
        let _: () = msg!((); c, "setInterruptionLevel:", 2usize => usize);
    }
    let keys = [ns_string(PAYLOAD_KEY), ns_string(ID_KEY), ns_string(KIND_KEY)];
    let values = [ns_string(payload), number(id), ns_string("alarm")];
    let info: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObjects:forKeys:count:", values.as_ptr() => *const Id, keys.as_ptr() => *const Id, 3usize => usize);
    let _: () = msg!((); c, "setUserInfo:", info => Id);
    let r: Id = msg!(Id; objc::class(c"UNNotificationRequest"), "requestWithIdentifier:content:trigger:", alarm_ident(id) => Id, c => Id, core::ptr::null_mut::<c_void>() => Id);
    let _: () = msg!((); center(), "addNotificationRequest:withCompletionHandler:", r => Id, core::ptr::null_mut::<c_void>() => Id);
}

/// Takes an alarm's notification away, and its buttons' category.
pub fn remove_alarm(id: i32) {
    let _pool = objc::Pool::new();
    let a = objc::ns_array(&[alarm_ident(id)]);
    let c = center();
    let _: () = msg!((); c, "removePendingNotificationRequestsWithIdentifiers:", a => Id);
    let _: () = msg!((); c, "removeDeliveredNotificationsWithIdentifiers:", a => Id);
    let mut cats = CATEGORIES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = cats.iter().position(|x| x.0 == id) {
        objc::release(cats[i].1 as Id);
        cats.remove(i);
    }
}

/// What a button of an alarm's notification runs (on the main thread).
pub fn set_act_hook(act: Option<fn(i32, String, String)>) {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner()).act = act;
}

/// Takes `id`'s away, waiting or shown.
pub fn remove(id: i32) {
    let _pool = objc::Pool::new();
    let a = objc::ns_array(&[ident(id)]);
    let c = center();
    let _: () = msg!((); c, "removePendingNotificationRequestsWithIdentifiers:", a => Id);
    let _: () = msg!((); c, "removeDeliveredNotificationsWithIdentifiers:", a => Id);
}

/// Takes every one of the app's away.
pub fn remove_all() {
    let _pool = objc::Pool::new();
    let c = center();
    let _: () = msg!((); c, "removeAllPendingNotificationRequests");
    let _: () = msg!((); c, "removeAllDeliveredNotifications");
}

// ---- the delegate ----

// On screen the banner still shows (the Android shade's counterpart).
extern "C" fn will_present(_this: Id, _sel: Sel, _center: Id, _n: Id, done: Id) {
    // UNNotificationPresentationOptionBanner | List | Sound
    // SAFETY: the system's completion handler, a block taking an NSUInteger.
    unsafe {
        let f: extern "C" fn(Id, usize) = core::mem::transmute(objc::block_invoke(done));
        f(done, 16 | 8 | 2);
    }
}

extern "C" fn did_receive(_this: Id, _sel: Sel, _center: Id, response: Id, done: Id) {
    let n: Id = msg!(Id; response, "notification");
    let r: Id = msg!(Id; n, "request");
    let c: Id = msg!(Id; r, "content");
    let info: Id = msg!(Id; c, "userInfo");
    let id_v: Id = msg!(Id; info, "objectForKey:", ns_string(ID_KEY) => Id);
    let id = if id_v.is_null() { 0 } else { msg!(i32; id_v, "intValue") };
    let p: Id = msg!(Id; info, "objectForKey:", ns_string(PAYLOAD_KEY) => Id);
    let payload = string_of(p);
    let kind = string_of(msg!(Id; info, "objectForKey:", ns_string(KIND_KEY) => Id));
    let action = string_of(msg!(Id; response, "actionIdentifier"));
    let (tap, act, push_tap) = {
        let h = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        (h.tap, h.act, h.push_tap)
    };
    let aps: Id = msg!(Id; info, "objectForKey:", ns_string("aps") => Id);
    if !aps.is_null() {
        let p = super::apns::push_of(info);
        let payload = p.data.iter().find(|d| d.0 == "dil_payload").map_or_else(|| p.data.iter().map(|(k, v)| format!("{k}={v}\n")).collect(), |d| d.1.clone());
        if let Some(h) = push_tap {
            h(payload);
        }
    } else if kind == "alarm" && action.starts_with("com.apple.UNNotificationDismiss") {
        // swiped away: nothing to hand on
    } else if kind == "alarm" && !action.starts_with("com.apple.UNNotification") {
        if let Some(a) = act {
            a(id, action, payload);
        }
    } else if let Some(f) = tap {
        f(id, payload);
    }
    // SAFETY: the system's completion handler, a block taking nothing.
    unsafe {
        let f: extern "C" fn(Id) = core::mem::transmute(objc::block_invoke(done));
        f(done);
    }
}

/// Puts the centre's delegate in place (once) and has `tap` hear each tap, on the main
/// thread. Before the app finishes launching, for the tap that launched it to arrive.
pub fn start_taps(tap: fn(i32, String)) {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner()).tap = Some(tap);
    let mut d = DELEGATE.lock().unwrap_or_else(|e| e.into_inner());
    if *d != 0 {
        return;
    }
    static MARK: u8 = 0;
    let name = std::ffi::CString::new(format!("RdilNotifyDelegate_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
    let cls = match objc::ClassBuilder::new(&name, c"NSObject") {
        Some(mut b) => {
            b.add_protocol(c"UNUserNotificationCenterDelegate");
            // SAFETY: each function's signature is the one its types encode.
            unsafe {
                b.add(sel!("userNotificationCenter:willPresentNotification:withCompletionHandler:"), core::mem::transmute::<*const (), Imp>(will_present as *const ()), c"v@:@@@?");
                b.add(sel!("userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:"), core::mem::transmute::<*const (), Imp>(did_receive as *const ()), c"v@:@@@?");
            }
            b.register()
        }
        None => objc::class(&name),
    };
    let _pool = objc::Pool::new();
    let a: Id = msg!(Id; cls, "alloc");
    let o: Id = msg!(Id; a, "init");
    // the centre holds its delegate weakly: this one is kept for the process
    let _: () = msg!((); center(), "setDelegate:", o => Id);
    *d = o as usize;
    drop(d);
    refresh_status();
}
