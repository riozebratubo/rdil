//! The C side of the Mac rdil calls: CoreFoundation's run loop (a source any thread can
//! signal, an observer before each wait, a timer), CVDisplayLink, IOKit's power
//! assertions, CoreGraphics' display numbers, libdispatch's function variants, and the
//! CFString / CFArray / CFData handling the rest needs.
//!
//! The loop's pieces are made once and kept for the process (DIL's dil_desktop_cocoa.mm
//! `loop`): [`Loop`] is the main thread's; [`Waker`] is the one handle another thread
//! holds.

#![allow(clippy::undocumented_unsafe_blocks)]

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};

pub type CFTypeRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFArrayRef = *const c_void;
pub type CFDataRef = *const c_void;
pub type CFDictionaryRef = *const c_void;
pub type CFRunLoopRef = *mut c_void;
pub type CFIndex = isize;

#[repr(C)]
struct CFRunLoopSourceContext {
    version: CFIndex,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
    equal: *const c_void,
    hash: *const c_void,
    schedule: *const c_void,
    cancel: *const c_void,
    perform: Option<extern "C" fn(*mut c_void)>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CFRange {
    pub location: CFIndex,
    pub length: CFIndex,
}

const K_CF_RUN_LOOP_BEFORE_WAITING: usize = 1 << 5;
pub const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: CFStringRef;
    fn CFRunLoopGetMain() -> CFRunLoopRef;
    fn CFRunLoopSourceCreate(alloc: *const c_void, order: CFIndex, ctx: *mut CFRunLoopSourceContext) -> *mut c_void;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: *mut c_void, mode: CFStringRef);
    fn CFRunLoopSourceSignal(source: *mut c_void);
    fn CFRunLoopWakeUp(rl: CFRunLoopRef);
    fn CFRunLoopObserverCreate(alloc: *const c_void, activities: usize, repeats: u8, order: CFIndex, cb: extern "C" fn(*mut c_void, usize, *mut c_void), ctx: *const c_void) -> *mut c_void;
    fn CFRunLoopAddObserver(rl: CFRunLoopRef, obs: *mut c_void, mode: CFStringRef);
    fn CFRunLoopTimerCreate(alloc: *const c_void, fire: f64, interval: f64, flags: usize, order: CFIndex, cb: extern "C" fn(*mut c_void, *mut c_void), ctx: *const c_void) -> *mut c_void;
    fn CFRunLoopAddTimer(rl: CFRunLoopRef, timer: *mut c_void, mode: CFStringRef);
    fn CFRunLoopTimerInvalidate(timer: *mut c_void);
    fn CFAbsoluteTimeGetCurrent() -> f64;
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    pub fn CFStringCreateWithBytes(alloc: *const c_void, bytes: *const u8, n: CFIndex, encoding: u32, external: u8) -> CFStringRef;
    pub fn CFStringCreateWithCharacters(alloc: *const c_void, chars: *const u16, n: CFIndex) -> CFStringRef;
    fn CFStringGetLength(s: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(n: CFIndex, encoding: u32) -> CFIndex;
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    pub fn CFArrayGetCount(a: CFArrayRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(a: CFArrayRef, i: CFIndex) -> *const c_void;
    pub fn CFDataGetLength(d: CFDataRef) -> CFIndex;
    pub fn CFDataGetBytePtr(d: CFDataRef) -> *const u8;
    pub fn CFLocaleCopyPreferredLanguages() -> CFArrayRef;
    pub fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVDisplayLinkCreateWithActiveCGDisplays(out: *mut *mut c_void) -> i32;
    fn CVDisplayLinkSetOutputCallback(link: *mut c_void, cb: extern "C" fn(*mut c_void, *const c_void, *const c_void, u64, *mut u64, *mut c_void) -> i32, ctx: *mut c_void) -> i32;
    fn CVDisplayLinkSetCurrentCGDisplay(link: *mut c_void, display: u32) -> i32;
    fn CVDisplayLinkStart(link: *mut c_void) -> i32;
    fn CVDisplayLinkStop(link: *mut c_void) -> i32;
    fn CVDisplayLinkGetActualOutputVideoRefreshPeriod(link: *mut c_void) -> f64;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, out: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayVendorNumber(d: u32) -> u32;
    fn CGDisplayModelNumber(d: u32) -> u32;
    fn CGDisplaySerialNumber(d: u32) -> u32;
    fn CGDisplayScreenSize(d: u32) -> CGSize;
    fn CGDisplayCopyDisplayMode(d: u32) -> *mut c_void;
    fn CGDisplayModeGetRefreshRate(m: *mut c_void) -> f64;
    fn CGDisplayModeRelease(m: *mut c_void);
}

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_after_f(when: u64, queue: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

// ---- strings ----

/// A CFString of `s`; the caller releases it ([`Cf`]).
pub fn cf_string(s: &str) -> Cf {
    Cf(unsafe { CFStringCreateWithBytes(null_mut(), s.as_ptr(), s.len() as CFIndex, K_CF_STRING_ENCODING_UTF8, 0) })
}

pub(crate) fn string_of(s: CFStringRef) -> String {
    if s.is_null() {
        return String::new();
    }
    let n = unsafe { CFStringGetMaximumSizeForEncoding(CFStringGetLength(s), K_CF_STRING_ENCODING_UTF8) } + 1;
    let mut buf = vec![0u8; n.max(1) as usize];
    if unsafe { CFStringGetCString(s, buf.as_mut_ptr().cast(), n, K_CF_STRING_ENCODING_UTF8) } == 0 {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// A CoreFoundation object rdil owns: released when dropped.
#[derive(Debug)]
pub struct Cf(pub CFTypeRef);

impl Cf {
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

// ---- dictionaries and numbers ----

#[repr(C)]
pub struct DictCallBacks {
    _private: [u8; 0],
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: DictCallBacks;
    static kCFTypeDictionaryValueCallBacks: DictCallBacks;
    pub static kCFBooleanTrue: CFTypeRef;
    pub static kCFBooleanFalse: CFTypeRef;
    fn CFDictionaryCreate(alloc: *const c_void, keys: *const CFTypeRef, values: *const CFTypeRef, n: CFIndex, kcb: *const DictCallBacks, vcb: *const DictCallBacks) -> CFDictionaryRef;
    pub fn CFDictionaryGetValue(d: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberCreate(alloc: *const c_void, kind: CFIndex, v: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(n: CFTypeRef, kind: CFIndex, out: *mut c_void) -> u8;
}

const NUMBER_SINT32: CFIndex = 3;
const NUMBER_SINT64: CFIndex = 4;
const NUMBER_DOUBLE: CFIndex = 13;

/// A dictionary of these pairs; the standard callbacks retain what it keeps.
pub(crate) fn dict(pairs: &[(CFTypeRef, CFTypeRef)]) -> Cf {
    let keys: Vec<CFTypeRef> = pairs.iter().map(|p| p.0).collect();
    let values: Vec<CFTypeRef> = pairs.iter().map(|p| p.1).collect();
    Cf(unsafe { CFDictionaryCreate(null_mut(), keys.as_ptr(), values.as_ptr(), pairs.len() as CFIndex, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks) })
}

/// A CFNumber of `v`.
pub fn number_i64(v: i64) -> Cf {
    Cf(unsafe { CFNumberCreate(null_mut(), NUMBER_SINT64, &v as *const i64 as *const c_void) })
}

/// A CFNumber of `v`.
pub fn number_f64(v: f64) -> Cf {
    Cf(unsafe { CFNumberCreate(null_mut(), NUMBER_DOUBLE, &v as *const f64 as *const c_void) })
}

/// A CFNumber's value as i32 (None: not a number).
pub(crate) fn number_value_i32(n: CFTypeRef) -> Option<i32> {
    let mut v = 0i32;
    (!n.is_null() && unsafe { CFNumberGetValue(n, NUMBER_SINT32, &mut v as *mut i32 as *mut c_void) } != 0).then_some(v)
}

/// A CFNumber's value as f64 (None: not a number).
pub(crate) fn number_value_f64(n: CFTypeRef) -> Option<f64> {
    let mut v = 0f64;
    (!n.is_null() && unsafe { CFNumberGetValue(n, NUMBER_DOUBLE, &mut v as *mut f64 as *mut c_void) } != 0).then_some(v)
}

/// `d[key]`, borrowed (None: absent).
pub(crate) fn dict_get(d: CFDictionaryRef, key: CFTypeRef) -> Option<CFTypeRef> {
    if d.is_null() {
        return None;
    }
    let v = unsafe { CFDictionaryGetValue(d, key) };
    (!v.is_null()).then_some(v)
}

/// A CFData's bytes.
pub(crate) fn data_bytes(d: CFDataRef) -> &'static [u8] {
    if d.is_null() {
        return &[];
    }
    let n = unsafe { CFDataGetLength(d) };
    let p = unsafe { CFDataGetBytePtr(d) };
    if p.is_null() || n <= 0 { &[] } else { unsafe { core::slice::from_raw_parts(p, n as usize) } }
}

/// The user's languages, best first ("en-US", "pt-BR").
pub fn preferred_languages() -> Vec<String> {
    let a = Cf(unsafe { CFLocaleCopyPreferredLanguages() });
    if a.is_null() {
        return Vec::new();
    }
    let n = unsafe { CFArrayGetCount(a.0) };
    (0..n).map(|i| string_of(unsafe { CFArrayGetValueAtIndex(a.0, i) })).collect()
}

// ---- the loop ----

static SOURCE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static TICKS: AtomicU64 = AtomicU64::new(0);
static LINK_ON: AtomicBool = AtomicBool::new(false);

extern "C" fn perform(_: *mut c_void) {}

extern "C" fn before_waiting(_: *mut c_void, _: usize, _: *mut c_void) {
    crate::macos::appkit::loop_turn();
}

extern "C" fn timer_fired(_: *mut c_void, _: *mut c_void) {
    crate::macos::appkit::timer_fired();
}

extern "C" fn link_tick(_: *mut c_void, _: *const c_void, _: *const c_void, _: u64, _: *mut u64, _: *mut c_void) -> i32 {
    TICKS.fetch_add(1, Ordering::Relaxed);
    wake();
    0
}

/// Wakes the main run loop from any thread: the observer runs before it waits again.
pub fn wake() {
    let s = SOURCE.load(Ordering::Acquire);
    if !s.is_null() {
        unsafe {
            CFRunLoopSourceSignal(s);
            CFRunLoopWakeUp(CFRunLoopGetMain());
        }
    }
}

/// Display-link ticks so far.
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn link_on() -> bool {
    LINK_ON.load(Ordering::Relaxed)
}

/// The main thread's loop pieces.
pub(crate) struct Loop {
    timer: *mut c_void,
    timer_at: f64,
    link: *mut c_void,
    idle_ticks: u32,
    seen_ticks: u64,
}

impl Loop {
    pub(crate) const fn new() -> Loop {
        Loop { timer: null_mut(), timer_at: f64::INFINITY, link: null_mut(), idle_ticks: 0, seen_ticks: 0 }
    }

    /// The wake source and the observer, on the main run loop in every common mode (the
    /// default one, live resize, a modal panel's).
    pub(crate) fn install(&mut self) {
        if !SOURCE.load(Ordering::Acquire).is_null() {
            return;
        }
        let rl = unsafe { CFRunLoopGetMain() };
        let mut ctx = CFRunLoopSourceContext { version: 0, info: null_mut(), retain: core::ptr::null(), release: core::ptr::null(), copy_description: core::ptr::null(), equal: core::ptr::null(), hash: core::ptr::null(), schedule: core::ptr::null(), cancel: core::ptr::null(), perform: Some(perform) };
        let s = unsafe { CFRunLoopSourceCreate(null_mut(), 0, &mut ctx) };
        unsafe {
            CFRunLoopAddSource(rl, s, kCFRunLoopCommonModes);
            let obs = CFRunLoopObserverCreate(null_mut(), K_CF_RUN_LOOP_BEFORE_WAITING, 1, 0, before_waiting, core::ptr::null());
            CFRunLoopAddObserver(rl, obs, kCFRunLoopCommonModes);
        }
        SOURCE.store(s, Ordering::Release);
    }

    /// The observer runs again at `t` (seconds on [`crate::macos::appkit::now`]'s clock)
    /// at the latest; infinity cancels.
    pub(crate) fn wake_at(&mut self, t: f64, now: f64) {
        if t == self.timer_at {
            return;
        }
        if !self.timer.is_null() {
            unsafe {
                CFRunLoopTimerInvalidate(self.timer);
                CFRelease(self.timer);
            }
            self.timer = null_mut();
        }
        self.timer_at = t;
        if !t.is_finite() {
            return;
        }
        let at = unsafe { CFAbsoluteTimeGetCurrent() } + (t - now).max(0.0);
        unsafe {
            self.timer = CFRunLoopTimerCreate(null_mut(), at, 0.0, 0, 0, timer_fired, core::ptr::null());
            CFRunLoopAddTimer(CFRunLoopGetMain(), self.timer, kCFRunLoopCommonModes);
        }
    }

    pub(crate) fn timer_done(&mut self) {
        self.timer_at = f64::INFINITY;
    }

    /// While on, the display link ticks once a refresh and each tick wakes the loop. Off
    /// once 30 ticks went by with nothing to animate (DIL's: starting and stopping every
    /// frame costs more). `display` is the CGDirectDisplayID the main window is on.
    pub(crate) fn animate(&mut self, on: bool, display: u32) {
        if on {
            self.idle_ticks = 0;
            if LINK_ON.load(Ordering::Relaxed) {
                return;
            }
            if self.link.is_null() {
                let mut l = null_mut();
                if unsafe { CVDisplayLinkCreateWithActiveCGDisplays(&mut l) } != 0 || l.is_null() {
                    return;
                }
                unsafe { CVDisplayLinkSetOutputCallback(l, link_tick, null_mut()) };
                self.link = l;
            }
            if display != 0 {
                unsafe { CVDisplayLinkSetCurrentCGDisplay(self.link, display) };
            }
            unsafe { CVDisplayLinkStart(self.link) };
            LINK_ON.store(true, Ordering::Relaxed);
            return;
        }
        let now = ticks();
        if now == self.seen_ticks {
            return;
        }
        self.seen_ticks = now;
        if LINK_ON.load(Ordering::Relaxed) {
            self.idle_ticks += 1;
            if self.idle_ticks > 30 {
                unsafe { CVDisplayLinkStop(self.link) };
                LINK_ON.store(false, Ordering::Relaxed);
            }
        }
    }

    /// The link's refresh period, seconds (0 unknown).
    pub(crate) fn period(&self) -> f64 {
        if self.link.is_null() { 0.0 } else { unsafe { CVDisplayLinkGetActualOutputVideoRefreshPeriod(self.link) } }
    }
}

// ---- keeping the display awake ----

/// An assertion that keeps the display from sleeping while it is held.
#[derive(Debug, Default)]
pub struct Awake(u32);

impl Awake {
    pub fn set(&mut self, on: bool, why: &str) {
        if on && self.0 == 0 {
            let kind = cf_string("PreventUserIdleDisplaySleep");
            let name = cf_string(why);
            let mut id = 0u32;
            // kIOPMAssertionLevelOn = 255
            if unsafe { IOPMAssertionCreateWithName(kind.0, 255, name.0, &mut id) } == 0 {
                self.0 = id;
            }
        } else if !on && self.0 != 0 {
            unsafe { IOPMAssertionRelease(self.0) };
            self.0 = 0;
        }
    }
    pub fn held(&self) -> bool {
        self.0 != 0
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.set(false, "");
    }
}

// ---- displays ----

/// What CoreGraphics says of a display: the EDID's maker (three letters), model and serial
/// numbers, its size in millimetres and its refresh rate.
#[derive(Clone, Debug, Default)]
pub struct DisplayFacts {
    pub manufacturer: String,
    pub model: u32,
    pub serial: u32,
    pub mm_w: f64,
    pub refresh_hz: f64,
}

pub fn display_facts(d: u32) -> DisplayFacts {
    let mut f = DisplayFacts::default();
    if d == 0 {
        return f;
    }
    let v = unsafe { CGDisplayVendorNumber(d) } & 0xFFFF;
    if v != 0 && v != 0xFFFF {
        let c = |s: u32| char::from(b'A' - 1 + ((v >> s) & 31) as u8);
        f.manufacturer = [c(10), c(5), c(0)].iter().collect();
    }
    f.model = unsafe { CGDisplayModelNumber(d) };
    f.serial = unsafe { CGDisplaySerialNumber(d) };
    f.mm_w = unsafe { CGDisplayScreenSize(d) }.width;
    let m = unsafe { CGDisplayCopyDisplayMode(d) };
    if !m.is_null() {
        f.refresh_hz = unsafe { CGDisplayModeGetRefreshRate(m) };
        unsafe { CGDisplayModeRelease(m) };
    }
    f
}

// ---- dispatch ----

/// `f` on the main queue, after the current turn of the loop.
pub fn main_async(f: extern "C" fn(*mut c_void), ctx: usize) {
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx as *mut c_void, f) };
}

/// `f` on the main queue in `ms` milliseconds.
pub fn main_after(ms: u64, f: extern "C" fn(*mut c_void), ctx: usize) {
    unsafe {
        let when = dispatch_time(0, (ms * 1_000_000) as i64);
        dispatch_after_f(when, &raw const _dispatch_main_q, ctx as *mut c_void, f);
    }
}
