//! Driving the Mac from outside an app's own windows (DIL's an app server
//! pal_macos.mm, the system half; the server's pal_macos.rs is the rest):
//!
//! - keys and text: CGEvent at the HID tap, and NX system-defined events for the media keys.
//!   Posting needs Accessibility, which macOS grants per app.
//! - the layout's characters: UCKeyTranslate over the current keyboard layout (Carbon).
//! - applications: NSWorkspace and NSRunningApplication; processes: libproc.
//! - other applications' windows: the Accessibility API (AXUIElement).
//! - the system: AppleScript (Automation permission), IOKit for the display.
//! - watching: NSWorkspace's activation, sleep and screen notifications, and the
//!   distributed com.apple.screenIsLocked / Unlocked.
//!
//! Carbon and ApplicationServices are opened at run time, the first time they are needed.

#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations)]

use super::cf::{self, CFTypeRef, Cf};
use super::dl::Library;
use super::objc::{self, BlockDescriptor, GlobalBlock, Id, msg, ns_string, string_of};
use core::ffi::{c_char, c_void};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

// ---- CoreGraphics' events (linked already) ----

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> CFTypeRef;
    fn CGEventSetFlags(e: CFTypeRef, flags: u64);
    fn CGEventPost(tap: u32, e: CFTypeRef);
    fn CGEventKeyboardSetUnicodeString(e: CFTypeRef, n: usize, units: *const u16);
}

/// kCGHIDEventTap
const TAP: u32 = 0;

/// CGEventFlags.
pub const FLAG_SHIFT: u64 = 1 << 17;
pub const FLAG_CONTROL: u64 = 1 << 18;
pub const FLAG_OPTION: u64 = 1 << 19;
pub const FLAG_COMMAND: u64 = 1 << 20;

/// A key down or up, with these modifier flags held.
pub fn post_key(code: u16, down: bool, flags: u64) -> bool {
    let e = Cf(unsafe { CGEventCreateKeyboardEvent(core::ptr::null(), code, down) });
    if e.is_null() {
        return false;
    }
    unsafe {
        CGEventSetFlags(e.0, flags);
        CGEventPost(TAP, e.0);
    }
    true
}

/// A key event that types these UTF-16 units, whatever the layout.
pub fn post_unicode(units: &[u16], down: bool, flags: u64) -> bool {
    let e = Cf(unsafe { CGEventCreateKeyboardEvent(core::ptr::null(), 0, down) });
    if e.is_null() {
        return false;
    }
    unsafe {
        CGEventKeyboardSetUnicodeString(e.0, units.len(), units.as_ptr());
        CGEventSetFlags(e.0, flags);
        CGEventPost(TAP, e.0);
    }
    true
}

/// A media key (NX_KEYTYPE_*: play 16, next 17, previous 18, fast 19), as the keyboard
/// sends it: a system-defined event, not a key code.
pub fn post_system_defined(key_type: i32, down: bool) -> bool {
    let _pool = objc::Pool::new();
    let data1 = (key_type << 16) | ((if down { 0x0A } else { 0x0B }) << 8);
    let flags: usize = if down { 0xA00 } else { 0xB00 };
    // NSEventTypeSystemDefined 14, subtype 8
    let e: Id = msg!(Id; objc::class(c"NSEvent"), "otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:",
        14usize => usize, objc::NSPoint { x: 0.0, y: 0.0 } => objc::NSPoint, flags => usize, 0.0f64 => f64, 0isize => isize, core::ptr::null_mut::<c_void>() => Id, 8i16 => i16, data1 as isize => isize, -1isize => isize);
    if e.is_null() {
        return false;
    }
    let cg: CFTypeRef = msg!(CFTypeRef; e, "CGEvent");
    if cg.is_null() {
        return false;
    }
    unsafe { CGEventPost(TAP, cg) };
    true
}

// ---- the layout (Carbon, opened at run time) ----

struct Carbon {
    _lib: Library,
    copy_layout_source: unsafe extern "C" fn() -> CFTypeRef,
    get_property: unsafe extern "C" fn(CFTypeRef, CFTypeRef) -> CFTypeRef,
    layout_data_key: CFTypeRef,
    key_translate: unsafe extern "C" fn(*const c_void, u16, u16, u32, u32, u32, *mut u32, usize, *mut usize, *mut u16) -> i32,
    kbd_type: unsafe extern "C" fn() -> u8,
}

unsafe impl Send for Carbon {}
unsafe impl Sync for Carbon {}

fn carbon() -> Option<&'static Carbon> {
    static C: OnceLock<Option<Carbon>> = OnceLock::new();
    C.get_or_init(|| {
        let lib = Library::open(&[c"/System/Library/Frameworks/Carbon.framework/Carbon"])?;
        unsafe {
            Some(Carbon {
                copy_layout_source: core::mem::transmute(lib.symbol(c"TISCopyCurrentKeyboardLayoutInputSource")?),
                get_property: core::mem::transmute(lib.symbol(c"TISGetInputSourceProperty")?),
                layout_data_key: *(lib.symbol(c"kTISPropertyUnicodeKeyLayoutData")? as *const CFTypeRef),
                key_translate: core::mem::transmute(lib.symbol(c"UCKeyTranslate")?),
                kbd_type: core::mem::transmute(lib.symbol(c"LMGetKbdType")?),
                _lib: lib,
            })
        }
    })
    .as_ref()
}

/// The current layout's characters by the key that types them; rebuilt when it changes.
static LAYOUT: Mutex<(Vec<u8>, BTreeMap<char, u16>)> = Mutex::new((Vec::new(), BTreeMap::new()));

fn refresh_layout(c: &Carbon) {
    let src = Cf(unsafe { (c.copy_layout_source)() });
    if src.is_null() {
        return;
    }
    let data = unsafe { (c.get_property)(src.0, c.layout_data_key) };
    if data.is_null() {
        return;
    }
    let bytes = cf::data_bytes(data);
    let mut l = LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    if l.0 == bytes {
        return;
    }
    let mut map = BTreeMap::new();
    let kbd = unsafe { (c.kbd_type)() };
    // unshifted first, then shifted (modifier state 2 is Shift's, >> 8)
    for modifiers in [0u32, 2] {
        for k in 0u16..128 {
            let (mut dead, mut len) = (0u32, 0usize);
            let mut out = [0u16; 8];
            // kUCKeyActionDown 0, kUCKeyTranslateNoDeadKeysBit 0 -> its mask 1
            let r = unsafe { (c.key_translate)(bytes.as_ptr().cast(), k, 0, modifiers, u32::from(kbd), 1, &mut dead, 8, &mut len, out.as_mut_ptr()) };
            if r != 0 || len != 1 {
                continue;
            }
            if let Some(ch) = char::from_u32(u32::from(out[0])) {
                map.entry(ch).or_insert(k);
            }
        }
    }
    *l = (bytes.to_vec(), map);
}

/// The key on the current layout that types `c` (a lower-case letter for an upper-case one).
pub fn key_code_for_char(c: char) -> Option<u16> {
    let cb = carbon()?;
    refresh_layout(cb);
    let l = LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    l.1.get(&c).or_else(|| if c.is_ascii() { l.1.get(&c.to_ascii_lowercase()) } else { None }).copied()
}

// ---- Accessibility (ApplicationServices, opened at run time) ----

struct Ax {
    _lib: Library,
    trusted_with_options: unsafe extern "C" fn(CFTypeRef) -> bool,
    trusted_prompt_key: CFTypeRef,
    create_application: unsafe extern "C" fn(i32) -> CFTypeRef,
    copy_attribute: unsafe extern "C" fn(CFTypeRef, CFTypeRef, *mut CFTypeRef) -> i32,
    set_attribute: unsafe extern "C" fn(CFTypeRef, CFTypeRef, CFTypeRef) -> i32,
    perform_action: unsafe extern "C" fn(CFTypeRef, CFTypeRef) -> i32,
}

unsafe impl Send for Ax {}
unsafe impl Sync for Ax {}

fn ax() -> Option<&'static Ax> {
    static A: OnceLock<Option<Ax>> = OnceLock::new();
    A.get_or_init(|| {
        let lib = Library::open(&[c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices"])?;
        unsafe {
            Some(Ax {
                trusted_with_options: core::mem::transmute(lib.symbol(c"AXIsProcessTrustedWithOptions")?),
                trusted_prompt_key: *(lib.symbol(c"kAXTrustedCheckOptionPrompt")? as *const CFTypeRef),
                create_application: core::mem::transmute(lib.symbol(c"AXUIElementCreateApplication")?),
                copy_attribute: core::mem::transmute(lib.symbol(c"AXUIElementCopyAttributeValue")?),
                set_attribute: core::mem::transmute(lib.symbol(c"AXUIElementSetAttributeValue")?),
                perform_action: core::mem::transmute(lib.symbol(c"AXUIElementPerformAction")?),
                _lib: lib,
            })
        }
    })
    .as_ref()
}

/// Whether macOS lets this app post events and act on other apps' windows; `prompt` asks
/// the person (System Settings opens) when it does not.
pub fn accessibility_trusted(prompt: bool) -> bool {
    let Some(a) = ax() else { return false };
    let v = unsafe { if prompt { cf::kCFBooleanTrue } else { cf::kCFBooleanFalse } };
    let opts = cf::dict(&[(a.trusted_prompt_key, v)]);
    unsafe { (a.trusted_with_options)(opts.0) }
}

fn ax_copy(e: CFTypeRef, attribute: &str) -> Cf {
    let Some(a) = ax() else { return Cf(core::ptr::null()) };
    let name = cf::cf_string(attribute);
    let mut v: CFTypeRef = core::ptr::null();
    if unsafe { (a.copy_attribute)(e, name.0, &mut v) } != 0 {
        return Cf(core::ptr::null());
    }
    Cf(v)
}

/// The application's window `index` in its list, or its front one (focused, else main)
/// for None.
fn copy_window(pid: i32, index: Option<usize>) -> Cf {
    let Some(a) = ax() else { return Cf(core::ptr::null()) };
    let app = Cf(unsafe { (a.create_application)(pid) });
    if app.is_null() {
        return app;
    }
    match index {
        None => {
            let w = ax_copy(app.0, "AXFocusedWindow");
            if w.is_null() { ax_copy(app.0, "AXMainWindow") } else { w }
        }
        Some(i) => {
            let list = ax_copy(app.0, "AXWindows");
            if list.is_null() || (unsafe { cf::CFArrayGetCount(list.0) }) as usize <= i {
                return Cf(core::ptr::null());
            }
            let w = unsafe { cf::CFArrayGetValueAtIndex(list.0, i as isize) };
            Cf(unsafe { cf::CFRetain(w) })
        }
    }
}

/// A window's title; None when there is no such window, "" when it has none.
pub fn window_title(pid: i32, index: Option<usize>) -> Option<String> {
    let w = copy_window(pid, index);
    if w.is_null() {
        return None;
    }
    let t = ax_copy(w.0, "AXTitle");
    Some(if t.is_null() { String::new() } else { cf::string_of(t.0) })
}

pub fn window_set_minimized(pid: i32, index: Option<usize>, on: bool) -> bool {
    let (Some(a), w) = (ax(), copy_window(pid, index)) else { return false };
    if w.is_null() {
        return false;
    }
    let name = cf::cf_string("AXMinimized");
    let v = unsafe { if on { cf::kCFBooleanTrue } else { cf::kCFBooleanFalse } };
    unsafe { (a.set_attribute)(w.0, name.0, v) == 0 }
}

pub fn window_raise(pid: i32, index: Option<usize>) -> bool {
    let (Some(a), w) = (ax(), copy_window(pid, index)) else { return false };
    if w.is_null() {
        return false;
    }
    let act = cf::cf_string("AXRaise");
    unsafe { (a.perform_action)(w.0, act.0) == 0 }
}

/// Presses one of the window's title-bar buttons ("AXZoomButton", "AXCloseButton").
pub fn window_press(pid: i32, index: Option<usize>, button: &str) -> bool {
    let (Some(a), w) = (ax(), copy_window(pid, index)) else { return false };
    if w.is_null() {
        return false;
    }
    let b = ax_copy(w.0, button);
    if b.is_null() {
        return false;
    }
    let act = cf::cf_string("AXPress");
    unsafe { (a.perform_action)(b.0, act.0) == 0 }
}

/// Whether `pid` has a window `index` (None: a front one) at all.
pub fn has_window(pid: i32, index: Option<usize>) -> bool {
    !copy_window(pid, index).is_null()
}

// ---- applications ----

/// A running application and the names it answers to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub pid: i32,
    pub bundle_id: String,
    /// the bundle's file name ("VLC.app")
    pub bundle_name: String,
    pub localized: String,
    /// the executable's file name
    pub executable: String,
    /// an ordinary app (in the Dock), not an agent or a background one
    pub regular: bool,
}

fn last_component(url: Id) -> String {
    if url.is_null() { String::new() } else { string_of(msg!(Id; url, "lastPathComponent")) }
}

fn app_of(a: Id) -> App {
    App {
        pid: msg!(i32; a, "processIdentifier"),
        bundle_id: string_of(msg!(Id; a, "bundleIdentifier")),
        bundle_name: last_component(msg!(Id; a, "bundleURL")),
        localized: string_of(msg!(Id; a, "localizedName")),
        executable: last_component(msg!(Id; a, "executableURL")),
        regular: msg!(isize; a, "activationPolicy") == 0,
    }
}

fn workspace() -> Id {
    msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace")
}

pub fn running_apps() -> Vec<App> {
    let _pool = objc::Pool::new();
    objc::array_items(msg!(Id; workspace(), "runningApplications")).into_iter().map(app_of).collect()
}

/// The application in front; None when there is none.
pub fn frontmost() -> Option<App> {
    let _pool = objc::Pool::new();
    let a: Id = msg!(Id; workspace(), "frontmostApplication");
    (!a.is_null()).then(|| app_of(a))
}

fn running(pid: i32) -> Id {
    msg!(Id; objc::class(c"NSRunningApplication"), "runningApplicationWithProcessIdentifier:", pid => i32)
}

/// Whether `pid` is an application still running.
pub fn app_alive(pid: i32) -> bool {
    let _pool = objc::Pool::new();
    let a = running(pid);
    !a.is_null() && !objc::is(msg!(objc::Bool; a, "isTerminated"))
}

/// Brings the application forward, all its windows.
pub fn activate(pid: i32) -> bool {
    let _pool = objc::Pool::new();
    let a = running(pid);
    if a.is_null() {
        return false;
    }
    // NSApplicationActivateAllWindows (1), and IgnoringOtherApps (2) before macOS 14
    objc::is(msg!(objc::Bool; a, "activateWithOptions:", 3usize => usize))
}

/// Asks the application to quit (`force`: ends it).
pub fn terminate_app(pid: i32, force: bool) -> bool {
    let _pool = objc::Pool::new();
    let a = running(pid);
    if a.is_null() {
        return false;
    }
    if force { objc::is(msg!(objc::Bool; a, "forceTerminate")) } else { objc::is(msg!(objc::Bool; a, "terminate")) }
}

/// The application with this bundle id, installed; its path.
pub fn app_path_for_bundle_id(id: &str) -> Option<String> {
    let _pool = objc::Pool::new();
    let u: Id = msg!(Id; workspace(), "URLForApplicationWithBundleIdentifier:", ns_string(id) => Id);
    (!u.is_null()).then(|| string_of(msg!(Id; u, "path")))
}

/// Opens a URL, a document or an application (`app`), with `args` for an application, in
/// front unless `hidden`.
pub fn open(target: &str, is_url: bool, app: bool, args: &[String], hidden: bool) -> bool {
    let _pool = objc::Pool::new();
    let s = ns_string(target);
    let url: Id = if is_url { msg!(Id; objc::class(c"NSURL"), "URLWithString:", s => Id) } else { msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", s => Id) };
    if url.is_null() {
        return false;
    }
    let conf: Id = msg!(Id; objc::class(c"NSWorkspaceOpenConfiguration"), "configuration");
    msg!((); conf, "setActivates:", objc::yes(!hidden) => objc::Bool);
    msg!((); conf, "setHides:", objc::yes(hidden) => objc::Bool);
    if !args.is_empty() {
        let items: Vec<Id> = args.iter().map(|a| ns_string(a)).collect();
        msg!((); conf, "setArguments:", objc::ns_array(&items) => Id);
    }
    if app {
        msg!((); workspace(), "openApplicationAtURL:configuration:completionHandler:", url => Id, conf => Id, core::ptr::null_mut::<c_void>() => Id);
    } else {
        msg!((); workspace(), "openURL:configuration:completionHandler:", url => Id, conf => Id, core::ptr::null_mut::<c_void>() => Id);
    }
    true
}

// ---- processes (libproc) ----

#[link(name = "System")]
unsafe extern "C" {
    fn proc_listpids(kind: u32, info: u32, buf: *mut c_void, size: i32) -> i32;
    fn proc_name(pid: i32, buf: *mut c_void, size: u32) -> i32;
}

/// Every process id.
pub fn all_pids() -> Vec<i32> {
    // PROC_ALL_PIDS
    let n = unsafe { proc_listpids(1, 0, core::ptr::null_mut(), 0) };
    if n <= 0 {
        return Vec::new();
    }
    let mut pids = vec![0i32; n as usize / 4 + 64];
    let got = unsafe { proc_listpids(1, 0, pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) };
    if got <= 0 {
        return Vec::new();
    }
    pids.truncate(got as usize / 4);
    pids.retain(|&p| p > 0);
    pids
}

/// A process's short name ("" when it cannot be read).
pub fn process_name(pid: i32) -> String {
    let mut buf = [0u8; 2 * 16 + 1];
    let n = unsafe { proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf8_lossy(&buf[..n as usize]).into_owned()
}

// ---- the system ----

/// `tell application "<app>" to <verb>`; the error's message when it failed (macOS refused
/// it: Automation permission).
pub fn apple_script(source: &str) -> Result<(), String> {
    let _pool = objc::Pool::new();
    let a: Id = msg!(Id; objc::class(c"NSAppleScript"), "alloc");
    let script = objc::Obj(msg!(Id; a, "initWithSource:", ns_string(source) => Id));
    let mut err: Id = core::ptr::null_mut();
    let _: Id = msg!(Id; script.id(), "executeAndReturnError:", &mut err => *mut Id);
    if err.is_null() {
        return Ok(());
    }
    let m: Id = msg!(Id; err, "objectForKey:", ns_string("NSAppleScriptErrorMessage") => Id);
    Err(if m.is_null() { String::new() } else { string_of(m) })
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    fn IOServiceGetMatchingService(port: u32, matching: CFTypeRef) -> u32;
    fn IORegistryEntrySetCFProperty(entry: u32, name: CFTypeRef, value: CFTypeRef) -> i32;
    fn IOObjectRelease(o: u32) -> i32;
}

/// The display to sleep now (IODisplayWrangler's IORequestIdle); false when that is refused.
pub fn display_sleep() -> bool {
    // the matching dictionary is consumed by the call
    let w = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(c"IODisplayWrangler".as_ptr())) };
    if w == 0 {
        return false;
    }
    let name = cf::cf_string("IORequestIdle");
    let r = unsafe { IORegistryEntrySetCFProperty(w, name.0, cf::kCFBooleanTrue) };
    unsafe { IOObjectRelease(w) };
    r == 0
}

// ---- watching ----

/// What the workspace said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Activated,
    ScreensSlept,
    ScreensWoke,
    WillSleep,
    DidWake,
    WillPowerOff,
    Locked,
    Unlocked,
}

const NOTICES: [(Notice, &str, bool); 8] = [
    (Notice::Activated, "NSWorkspaceDidActivateApplicationNotification", false),
    (Notice::ScreensSlept, "NSWorkspaceScreensDidSleepNotification", false),
    (Notice::ScreensWoke, "NSWorkspaceScreensDidWakeNotification", false),
    (Notice::WillSleep, "NSWorkspaceWillSleepNotification", false),
    (Notice::DidWake, "NSWorkspaceDidWakeNotification", false),
    (Notice::WillPowerOff, "NSWorkspaceWillPowerOffNotification", false),
    (Notice::Locked, "com.apple.screenIsLocked", true),
    (Notice::Unlocked, "com.apple.screenIsUnlocked", true),
];

static HANDLER: Mutex<Option<fn(Notice)>> = Mutex::new(None);
/// (center, observer token, notice) of each observer in place
static OBSERVERS: Mutex<Vec<(usize, usize, Notice)>> = Mutex::new(Vec::new());

fn heard(n: Notice) {
    let h = *HANDLER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = h {
        h(n);
    }
}

macro_rules! notice_block {
    ($f:ident, $b:ident, $n:expr) => {
        extern "C" fn $f(_block: Id, _n: Id) {
            heard($n);
        }
        static $b: GlobalBlock = GlobalBlock::new($f as *const c_void, &DESC);
    };
}

static DESC: BlockDescriptor = BlockDescriptor::new(c"v@?@");
notice_block!(n_activated, B_ACTIVATED, Notice::Activated);
notice_block!(n_slept, B_SLEPT, Notice::ScreensSlept);
notice_block!(n_woke, B_WOKE, Notice::ScreensWoke);
notice_block!(n_will_sleep, B_WILL_SLEEP, Notice::WillSleep);
notice_block!(n_did_wake, B_DID_WAKE, Notice::DidWake);
notice_block!(n_power_off, B_POWER_OFF, Notice::WillPowerOff);
notice_block!(n_locked, B_LOCKED, Notice::Locked);
notice_block!(n_unlocked, B_UNLOCKED, Notice::Unlocked);

fn block_of(n: Notice) -> &'static GlobalBlock {
    match n {
        Notice::Activated => &B_ACTIVATED,
        Notice::ScreensSlept => &B_SLEPT,
        Notice::ScreensWoke => &B_WOKE,
        Notice::WillSleep => &B_WILL_SLEEP,
        Notice::DidWake => &B_DID_WAKE,
        Notice::WillPowerOff => &B_POWER_OFF,
        Notice::Locked => &B_LOCKED,
        Notice::Unlocked => &B_UNLOCKED,
    }
}

/// `handler` hears each of `which`, on the main thread. Again for one already watched does
/// nothing.
pub fn watch(handler: fn(Notice), which: &[Notice]) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    let _pool = objc::Pool::new();
    let ws: Id = msg!(Id; workspace(), "notificationCenter");
    let dist: Id = msg!(Id; objc::class(c"NSDistributedNotificationCenter"), "defaultCenter");
    let main_q: Id = msg!(Id; objc::class(c"NSOperationQueue"), "mainQueue");
    let mut obs = OBSERVERS.lock().unwrap_or_else(|e| e.into_inner());
    for &(n, name, distributed) in NOTICES.iter().filter(|x| which.contains(&x.0)) {
        if obs.iter().any(|o| o.2 == n) {
            continue;
        }
        let center = if distributed { dist } else { ws };
        let token: Id = msg!(Id; center, "addObserverForName:object:queue:usingBlock:", ns_string(name) => Id, core::ptr::null_mut::<c_void>() => Id, main_q => Id, block_of(n).as_id() => Id);
        if !token.is_null() {
            obs.push((center as usize, objc::retain(token) as usize, n));
        }
    }
}

/// Stops hearing `which`.
pub fn unwatch(which: &[Notice]) {
    let _pool = objc::Pool::new();
    let mut obs = OBSERVERS.lock().unwrap_or_else(|e| e.into_inner());
    obs.retain(|&(center, token, n)| {
        if !which.contains(&n) {
            return true;
        }
        msg!((); center as Id, "removeObserver:", token as Id => Id);
        objc::release(token as Id);
        false
    });
}

/// How many of `which` are watched.
pub fn watched(which: &[Notice]) -> usize {
    OBSERVERS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|o| which.contains(&o.2)).count()
}

// ---- one process's record (proc_pidinfo's PROC_PIDTBSDINFO) ----

#[repr(C)]
struct BsdInfo {
    flags: u32,
    status: u32,
    xstatus: u32,
    pid: u32,
    ppid: u32,
    uid: u32,
    gid: u32,
    ruid: u32,
    rgid: u32,
    svuid: u32,
    svgid: u32,
    rfu: u32,
    comm: [u8; 16],
    name: [u8; 32],
    nfiles: u32,
    pgid: u32,
    pjobc: u32,
    tdev: u32,
    tpgid: u32,
    nice: i32,
    start_sec: u64,
    start_usec: u64,
}

#[link(name = "System")]
unsafe extern "C" {
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buf: *mut c_void, size: i32) -> i32;
}

/// What the kernel keeps of a process: its parent, its name (pbi_name, else the 16-letter
/// pbi_comm) and when it started, in microseconds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessInfo {
    pub ppid: i32,
    pub name: String,
    pub started_us: i64,
}

pub fn process_info(pid: i32) -> Option<ProcessInfo> {
    let mut b: BsdInfo = unsafe { core::mem::zeroed() };
    let n = size_of::<BsdInfo>() as i32;
    // PROC_PIDTBSDINFO
    if unsafe { proc_pidinfo(pid, 3, 0, (&mut b as *mut BsdInfo).cast(), n) } != n {
        return None;
    }
    let text = |s: &[u8]| String::from_utf8_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]).into_owned();
    let name = if b.name[0] != 0 { text(&b.name) } else { text(&b.comm) };
    Some(ProcessInfo { ppid: b.ppid as i32, name, started_us: b.start_sec as i64 * 1_000_000 + b.start_usec as i64 })
}

// ---- an application bundle ----

/// What a person calls the application at `path` (CFBundleDisplayName, else CFBundleName,
/// else the folder's name) and its bundle id ("" when it has none).
pub fn bundle_names(path: &str) -> (String, String) {
    let _pool = objc::Pool::new();
    let url: Id = msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", ns_string(path) => Id);
    let b: Id = msg!(Id; objc::class(c"NSBundle"), "bundleWithURL:", url => Id);
    let folder = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".app").to_string();
    if b.is_null() {
        return (folder, String::new());
    }
    let key = |k: &str| -> String {
        let v: Id = msg!(Id; b, "objectForInfoDictionaryKey:", ns_string(k) => Id);
        if !v.is_null() && objc::is_kind(v, c"NSString") { string_of(v) } else { String::new() }
    };
    let name = [key("CFBundleDisplayName"), key("CFBundleName")].into_iter().find(|n| !n.is_empty()).unwrap_or(folder);
    (name, string_of(msg!(Id; b, "bundleIdentifier")))
}

/// The Finder's icon for the file at `path`, drawn `size` px square, as PNG.
pub fn icon_png(path: &str, size: i32) -> Option<Vec<u8>> {
    if size <= 0 {
        return None;
    }
    let _pool = objc::Pool::new();
    let icon: Id = msg!(Id; workspace(), "iconForFile:", ns_string(path) => Id);
    if icon.is_null() {
        return None;
    }
    // drawn into a bitmap of the size asked for: a workspace icon's TIFF is its largest
    let a: Id = msg!(Id; objc::class(c"NSBitmapImageRep"), "alloc");
    let rep = objc::Obj(msg!(Id; a, "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:",
        core::ptr::null_mut::<*mut u8>() => *mut *mut u8, size as isize => isize, size as isize => isize, 8isize => isize, 4isize => isize,
        objc::YES => objc::Bool, objc::NO => objc::Bool, ns_string("NSCalibratedRGBColorSpace") => Id, 0isize => isize, 0isize => isize));
    if rep.is_null() {
        return None;
    }
    let gc = objc::class(c"NSGraphicsContext");
    let ctx: Id = msg!(Id; gc, "graphicsContextWithBitmapImageRep:", rep.id() => Id);
    if ctx.is_null() {
        return None;
    }
    msg!((); gc, "saveGraphicsState");
    msg!((); gc, "setCurrentContext:", ctx => Id);
    let r = objc::NSRect::new(0.0, 0.0, f64::from(size), f64::from(size));
    // NSCompositingOperationSourceOver
    msg!((); icon, "drawInRect:fromRect:operation:fraction:", r => objc::NSRect, objc::NSRect::new(0.0, 0.0, 0.0, 0.0) => objc::NSRect, 2usize => usize, 1.0f64 => f64);
    msg!((); gc, "restoreGraphicsState");
    let empty: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionary");
    // NSBitmapImageFileTypePNG
    let png: Id = msg!(Id; rep.id(), "representationUsingType:properties:", 4usize => usize, empty => Id);
    if png.is_null() {
        return None;
    }
    let n: usize = msg!(usize; png, "length");
    let p: *const u8 = msg!(*const u8; png, "bytes");
    (n > 0 && !p.is_null()).then(|| unsafe { core::slice::from_raw_parts(p, n) }.to_vec())
}
