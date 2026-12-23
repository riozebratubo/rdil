//! The NDK calls rdil's Android host makes, declared by hand from the NDK's headers
//! (native_activity.h, input.h, looper.h, configuration.h, asset_manager.h, ...), and the
//! small safe pieces that stand on their own: the log, the properties' neighbours, the
//! looper's waker, the assets, the vsync, the performance hint, the cores.

#![allow(non_snake_case)]

use super::jni::{Env, Global, Ref};
use super::jni_raw::{JNIEnv, JavaVM, jobject};
use core::ffi::{CStr, c_char, c_int, c_long, c_void};
use core::ptr::null_mut;

/// native_activity.h's ANativeActivity.
#[repr(C)]
pub struct ANativeActivity {
    pub callbacks: *mut ANativeActivityCallbacks,
    pub vm: *mut JavaVM,
    pub env: *mut JNIEnv,
    pub clazz: jobject,
    pub internalDataPath: *const c_char,
    pub externalDataPath: *const c_char,
    pub sdkVersion: i32,
    pub instance: *mut c_void,
    pub assetManager: *mut c_void,
    pub obbPath: *const c_char,
}

pub(super) type OnActivity = unsafe extern "C" fn(*mut ANativeActivity);
pub(super) type OnFocus = unsafe extern "C" fn(*mut ANativeActivity, c_int);
pub(super) type OnHandle = unsafe extern "C" fn(*mut ANativeActivity, *mut c_void);

/// Every field may be null, and is until the app fills it in.
#[repr(C)]
pub struct ANativeActivityCallbacks {
    pub(super) onStart: Option<OnActivity>,
    pub(super) onResume: Option<OnActivity>,
    pub(super) onSaveInstanceState: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut usize) -> *mut c_void>,
    pub(super) onPause: Option<OnActivity>,
    pub(super) onStop: Option<OnActivity>,
    pub(super) onDestroy: Option<OnActivity>,
    pub(super) onWindowFocusChanged: Option<OnFocus>,
    pub(super) onNativeWindowCreated: Option<OnHandle>,
    pub(super) onNativeWindowResized: Option<OnHandle>,
    pub(super) onNativeWindowRedrawNeeded: Option<OnHandle>,
    pub(super) onNativeWindowDestroyed: Option<OnHandle>,
    pub(super) onInputQueueCreated: Option<OnHandle>,
    pub(super) onInputQueueDestroyed: Option<OnHandle>,
    pub(super) onContentRectChanged: Option<OnHandle>,
    pub(super) onConfigurationChanged: Option<OnActivity>,
    pub(super) onLowMemory: Option<OnActivity>,
}

#[link(name = "android")]
unsafe extern "C" {
    pub(super) fn ANativeActivity_finish(a: *mut ANativeActivity);
    pub(super) fn ANativeActivity_setWindowFlags(a: *mut ANativeActivity, add: u32, remove: u32);

    pub(super) fn ALooper_forThread() -> *mut c_void;
    pub(super) fn ALooper_prepare(opts: c_int) -> *mut c_void;
    pub(super) fn ALooper_acquire(l: *mut c_void);
    pub(super) fn ALooper_release(l: *mut c_void);
    pub(super) fn ALooper_pollOnce(timeout_ms: c_int, fd: *mut c_int, events: *mut c_int, data: *mut *mut c_void) -> c_int;
    pub(super) fn ALooper_wake(l: *mut c_void);
    pub(super) fn ALooper_addFd(l: *mut c_void, fd: c_int, ident: c_int, events: c_int, cb: Option<unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int>, data: *mut c_void) -> c_int;

    pub(super) fn AInputQueue_attachLooper(q: *mut c_void, l: *mut c_void, ident: c_int, cb: *mut c_void, data: *mut c_void);
    pub(super) fn AInputQueue_detachLooper(q: *mut c_void);
    pub(super) fn AInputQueue_getEvent(q: *mut c_void, e: *mut *mut c_void) -> i32;
    pub(super) fn AInputQueue_preDispatchEvent(q: *mut c_void, e: *mut c_void) -> i32;
    pub(super) fn AInputQueue_finishEvent(q: *mut c_void, e: *mut c_void, handled: c_int);

    pub(super) fn AInputEvent_getType(e: *const c_void) -> i32;
    pub(super) fn AInputEvent_getDeviceId(e: *const c_void) -> i32;
    pub(super) fn AKeyEvent_getAction(e: *const c_void) -> i32;
    pub(super) fn AKeyEvent_getKeyCode(e: *const c_void) -> i32;
    pub(super) fn AKeyEvent_getMetaState(e: *const c_void) -> i32;
    pub(super) fn AKeyEvent_getRepeatCount(e: *const c_void) -> i32;
    pub(super) fn AKeyEvent_getEventTime(e: *const c_void) -> i64;
    pub(super) fn AMotionEvent_getAction(e: *const c_void) -> i32;
    pub(super) fn AMotionEvent_getButtonState(e: *const c_void) -> i32;
    pub(super) fn AMotionEvent_getEventTime(e: *const c_void) -> i64;
    pub(super) fn AMotionEvent_getPointerCount(e: *const c_void) -> usize;
    pub(super) fn AMotionEvent_getPointerId(e: *const c_void, i: usize) -> i32;
    pub(super) fn AMotionEvent_getToolType(e: *const c_void, i: usize) -> i32;
    pub(super) fn AMotionEvent_getX(e: *const c_void, i: usize) -> f32;
    pub(super) fn AMotionEvent_getY(e: *const c_void, i: usize) -> f32;
    pub(super) fn AMotionEvent_getPressure(e: *const c_void, i: usize) -> f32;
    pub(super) fn AMotionEvent_getAxisValue(e: *const c_void, axis: i32, i: usize) -> f32;

    pub(super) fn ANativeWindow_setBuffersGeometry(w: *mut c_void, width: i32, height: i32, format: i32) -> i32;
    pub(super) fn ANativeWindow_getWidth(w: *mut c_void) -> i32;
    pub(super) fn ANativeWindow_getHeight(w: *mut c_void) -> i32;

    fn AConfiguration_new() -> *mut c_void;
    fn AConfiguration_delete(c: *mut c_void);
    fn AConfiguration_fromAssetManager(c: *mut c_void, am: *mut c_void);
    fn AConfiguration_getLanguage(c: *mut c_void, out: *mut c_char);
    fn AConfiguration_getCountry(c: *mut c_void, out: *mut c_char);

    fn AAssetManager_fromJava(env: *mut JNIEnv, am: jobject) -> *mut c_void;
    fn AAssetManager_open(am: *mut c_void, name: *const c_char, mode: c_int) -> *mut c_void;
    fn AAsset_read(a: *mut c_void, buf: *mut c_void, n: usize) -> c_int;
    fn AAsset_close(a: *mut c_void);
    fn AAsset_getBuffer(a: *mut c_void) -> *const c_void;
    fn AAsset_getLength(a: *mut c_void) -> c_long;
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Timespec {
    sec: c_long,
    nsec: c_long,
}

unsafe extern "C" {
    pub(super) fn pipe(fds: *mut c_int) -> c_int;
    pub(super) fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    pub(super) fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    pub(super) fn close(fd: c_int) -> c_int;
    fn dup2(from: c_int, to: c_int) -> c_int;
    pub(super) fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    pub(super) fn malloc(n: usize) -> *mut c_void;
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    fn clock_gettime(clock: c_int, t: *mut Timespec) -> c_int;
    fn sysconf(name: c_int) -> c_long;
    fn gettid() -> c_int;
    fn sched_setaffinity(pid: c_int, size: usize, set: *const c_void) -> c_int;
    fn sched_getaffinity(pid: c_int, size: usize, set: *mut c_void) -> c_int;
    fn mallinfo() -> MallInfo;
    fn uname(u: *mut UtsName) -> c_int;
}

// ---- the log -----------------------------------------------------------------------------

/// android/log.h's priorities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Debug = 3,
    Info = 4,
    Warn = 5,
    Error = 6,
}

/// A system property's value ("" when it is not set): `debug.dil.net` and the like.
pub fn system_property(name: &str) -> String {
    let n: Vec<u8> = name.bytes().filter(|&b| b != 0).chain(Some(0)).collect();
    let mut v = [0u8; 92]; // PROP_VALUE_MAX
    // SAFETY: a NUL-terminated name; the value is written into PROP_VALUE_MAX bytes.
    let len = unsafe { __system_property_get(n.as_ptr().cast(), v.as_mut_ptr().cast()) };
    String::from_utf8_lossy(&v[..(len.max(0) as usize).min(v.len())]).into_owned()
}

/// One line to logcat under `tag`.
pub fn log_write(p: Priority, tag: &str, text: &str) {
    let z = |s: &str| -> Vec<u8> { s.bytes().map(|b| if b == 0 { b' ' } else { b }).chain(Some(0)).collect() };
    let (tag, text) = (z(tag), z(text));
    // SAFETY: two NUL-terminated strings, copied by the call.
    unsafe { __android_log_write(p as c_int, tag.as_ptr().cast(), text.as_ptr().cast()) };
}

// ---- clocks, the process -----------------------------------------------------------------

fn clock(id: c_int) -> f64 {
    let mut t = Timespec::default();
    // SAFETY: writes one timespec.
    unsafe { clock_gettime(id, &mut t) };
    t.sec as f64 + t.nsec as f64 / 1e9
}

/// CLOCK_MONOTONIC, seconds: the clock of input events and of vsyncs.
pub fn now_seconds() -> f64 {
    clock(1)
}

/// Seconds since the process started (field 22 of /proc/self/stat, in clock ticks since
/// boot); None when it cannot be read.
pub fn process_age() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // the command's name (field 2) is in parentheses and may hold spaces
    let ticks = stat[stat.rfind(')')? + 1..].split_whitespace().nth(19)?.parse::<u64>().ok()? as f64;
    // SAFETY: _SC_CLK_TCK; a number comes back.
    let per_second = unsafe { sysconf(6) } as f64;
    (per_second > 0.0).then(|| clock(7) - ticks / per_second)
}

/// stdout and stderr into a pipe for the life of the process, and the end to read what is
/// written from: a native program on Android has nowhere else to print.
pub fn redirect_stdio() -> Option<std::fs::File> {
    use std::os::fd::FromRawFd;
    let mut fds = [-1; 2];
    // SAFETY: two descriptors made here: the write end becomes 1 and 2 and its own number
    // is closed; the read end is the File's alone.
    unsafe {
        if pipe(fds.as_mut_ptr()) != 0 {
            return None;
        }
        dup2(fds[1], 1);
        dup2(fds[1], 2);
        close(fds[1]);
        Some(std::fs::File::from_raw_fd(fds[0]))
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MallInfo {
    v: [usize; 10],
}

/// What malloc says is in use, bytes (mallinfo's uordblks).
pub fn malloc_in_use() -> usize {
    // SAFETY: no arguments, a struct of ten size_t by value (bionic's malloc.h).
    unsafe { mallinfo() }.v[7]
}

#[repr(C)]
struct UtsName {
    f: [[u8; 65]; 6],
}

/// uname()'s node name and machine ("localhost", "aarch64").
pub fn host_and_machine() -> Option<(String, String)> {
    let mut u = UtsName { f: [[0; 65]; 6] };
    // SAFETY: a utsname of Linux's six 65-byte fields, filled by the call.
    if unsafe { uname(&mut u) } != 0 {
        return None;
    }
    let s = |f: &[u8; 65]| CStr::from_bytes_until_nul(f).map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
    Some((s(&u.f[1]), s(&u.f[4])))
}

/// A function of libandroid.so that the oldest Android rdil runs on may lack.
fn libandroid(name: &CStr) -> Option<*mut c_void> {
    // SAFETY: NUL-terminated names; the library stays loaded (it is the process's own).
    let p = unsafe {
        let lib = dlopen(c"libandroid.so".as_ptr(), 2); // RTLD_NOW
        if lib.is_null() { null_mut() } else { dlsym(lib, name.as_ptr()) }
    };
    (!p.is_null()).then_some(p)
}

/// A function of a system library loaded by name (libaaudio.so, ...): None when the
/// library or the function is not on this device.
pub fn library_symbol(lib: &CStr, name: &CStr) -> Option<*mut c_void> {
    // SAFETY: NUL-terminated names; a system library, loaded for the process's life.
    let p = unsafe {
        let l = dlopen(lib.as_ptr(), 2); // RTLD_NOW
        if l.is_null() { null_mut() } else { dlsym(l, name.as_ptr()) }
    };
    (!p.is_null()).then_some(p)
}

/// A GL entry point by name: eglGetProcAddress's answer, else libGLESv3's own.
pub(super) fn gles_symbol(name: &CStr) -> *const c_void {
    // SAFETY: as libandroid().
    unsafe {
        let lib = dlopen(c"libGLESv3.so".as_ptr(), 2);
        if lib.is_null() { null_mut() } else { dlsym(lib, name.as_ptr()) }
    }
}

// ---- the looper's waker --------------------------------------------------------------------

/// Wakes the thread it was made on out of its wait, from any thread. Holds a reference of
/// its own to the looper: one whose thread has gone still takes the write.
pub struct Waker(*mut c_void);

// SAFETY: ALooper_wake may be called from any thread; the reference is counted.
unsafe impl Send for Waker {}
// SAFETY: as above.
unsafe impl Sync for Waker {}

impl Waker {
    /// This thread's; None for a thread with no looper.
    pub fn here() -> Option<Waker> {
        // SAFETY: the calling thread's looper, or null; acquired once here, released in Drop.
        unsafe {
            let l = ALooper_forThread();
            if l.is_null() {
                return None;
            }
            ALooper_acquire(l);
            Some(Waker(l))
        }
    }

    pub fn wake(&self) {
        // SAFETY: a looper this holds a reference to.
        unsafe { ALooper_wake(self.0) };
    }
}

impl Drop for Waker {
    fn drop(&mut self) {
        // SAFETY: the reference taken in here().
        unsafe { ALooper_release(self.0) };
    }
}

impl core::fmt::Debug for Waker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Waker")
    }
}

// ---- assets and the configuration ----------------------------------------------------------

/// The APK's assets, readable from any thread: the native manager, and the Java one it
/// belongs to, kept alive beside it.
#[derive(Debug)]
pub struct Assets {
    am: *mut c_void,
    _java: Global,
}

// SAFETY: AAssetManager may be used from any thread (asset_manager.h), and the Java object
// behind it lives as long as this does.
unsafe impl Send for Assets {}
// SAFETY: as above.
unsafe impl Sync for Assets {}

impl Assets {
    /// `java` is an android.content.res.AssetManager.
    pub fn new(env: Env, java: &dyn Ref) -> Option<Assets> {
        let java = env.global(java)?;
        // SAFETY: an AssetManager of this VM's, kept by the global reference.
        let am = unsafe { AAssetManager_fromJava(env.raw_ptr(), java.raw()) };
        (!am.is_null()).then_some(Assets { am, _java: java })
    }

    /// A packed file's bytes.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let name = std::ffi::CString::new(path).ok()?;
        // SAFETY: a live manager and a NUL-terminated name; the read is into room for the
        // whole length, and the asset is closed once.
        unsafe {
            let a = AAssetManager_open(self.am, name.as_ptr(), 3); // AASSET_MODE_BUFFER
            if a.is_null() {
                return None;
            }
            let n = AAsset_getLength(a).max(0) as usize;
            let mut v = vec![0u8; n];
            let got = AAsset_read(a, v.as_mut_ptr().cast(), n);
            AAsset_close(a);
            (n > 0 && got as usize == n).then_some(v)
        }
    }

    /// A packed file mapped for good: a stored (uncompressed) entry is the APK's own pages,
    /// which is how a font is packed; a deflated one is inflated into a buffer that lives as
    /// long. The asset is never closed.
    pub fn map(&self, path: &str) -> Option<&'static [u8]> {
        let name = std::ffi::CString::new(path).ok()?;
        // SAFETY: a live manager and name. The asset is left open and its manager leaked
        // with it (a reference of the process's), so the buffer is never unmapped.
        unsafe {
            let a = AAssetManager_open(self.am, name.as_ptr(), 3);
            if a.is_null() {
                return None;
            }
            let (p, n) = (AAsset_getBuffer(a), AAsset_getLength(a));
            if p.is_null() || n <= 0 {
                AAsset_close(a);
                return None;
            }
            Some(core::slice::from_raw_parts(p.cast(), n as usize))
        }
    }

    /// The current configuration's language and country: "pt_BR", "de", "" for none.
    pub fn locale(&self) -> String {
        let (mut lang, mut country) = ([0u8; 2], [0u8; 2]);
        // SAFETY: a configuration made and deleted here; each getter writes two bytes.
        unsafe {
            let c = AConfiguration_new();
            if c.is_null() {
                return String::new();
            }
            AConfiguration_fromAssetManager(c, self.am);
            AConfiguration_getLanguage(c, lang.as_mut_ptr().cast());
            AConfiguration_getCountry(c, country.as_mut_ptr().cast());
            AConfiguration_delete(c);
        }
        let s = |b: [u8; 2]| -> String { b.iter().take_while(|c| **c != 0).map(|c| *c as char).collect() };
        if lang[0] == 0 {
            return String::new();
        }
        if country[0] == 0 { s(lang) } else { format!("{}_{}", s(lang), s(country)) }
    }
}

// ---- vsync (P13) ---------------------------------------------------------------------------

/// AChoreographer's frame callback, asked for one vsync at a time: the time of each, on
/// CLOCK_MONOTONIC. Looked up at run time: postFrameCallback64 is API 29, postFrameCallback
/// API 24 (whose `long` is only wide enough on a 64-bit build). What was heard is this
/// thread's, as the callback comes on this thread's looper.
pub mod vsync {
    use super::{c_long, c_void, libandroid};
    use core::cell::{Cell, OnceCell};

    type Get = unsafe extern "C" fn() -> *mut c_void;
    type Post64 = unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(i64, *mut c_void), *mut c_void);
    type PostLong = unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(c_long, *mut c_void), *mut c_void);
    type RegisterRate = unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(i64, *mut c_void), *mut c_void);

    #[derive(Clone, Copy)]
    struct Api {
        get: Get,
        post64: Option<Post64>,
        post_long: Option<PostLong>,
        /// AChoreographer_registerRefreshRateCallback (API 30)
        register_rate: Option<RegisterRate>,
    }

    thread_local! {
        static API: OnceCell<Option<Api>> = const { OnceCell::new() };
        /// a callback asked for and not yet heard
        static PENDING: Cell<bool> = const { Cell::new(false) };
        static LAST: Cell<f64> = const { Cell::new(0.0) };
        static HEARD: Cell<u32> = const { Cell::new(0) };
        /// the display's refresh period, seconds; 0 until it is known
        static PERIOD: Cell<f64> = const { Cell::new(0.0) };
        /// the choreographer was asked to say it, and has
        static RATE_ASKED: Cell<bool> = const { Cell::new(false) };
        static RATE_TOLD: Cell<bool> = const { Cell::new(false) };
    }

    unsafe extern "C" fn rate(period_ns: i64, _: *mut c_void) {
        if period_ns > 2_000_000 && period_ns < 100_000_000 {
            PERIOD.with(|p| p.set(period_ns as f64 / 1e9));
            RATE_TOLD.with(|t| t.set(true));
        }
    }

    unsafe extern "C" fn heard64(ns: i64, _: *mut c_void) {
        let t = ns as f64 / 1e9;
        let last = LAST.with(Cell::get);
        // (told by the choreographer: not guessed)
        if !RATE_TOLD.with(Cell::get) && last > 0.0 {
            let d = t - last;
            if d > 0.002 && d < 0.1 {
                // Shorter than what is known: that is the period. About the same: followed
                // (a little, each time). A multiple of it: a vsync or more went unheard
                // between the two, which says nothing.
                PERIOD.with(|p| {
                    let known = p.get();
                    if known <= 0.0 || d < 0.8 * known {
                        p.set(d);
                    } else if d < 1.2 * known {
                        p.set(known + 0.1 * (d - known));
                    }
                });
            }
        }
        PENDING.with(|p| p.set(false));
        LAST.with(|l| l.set(t));
        HEARD.with(|h| h.set(h.get().wrapping_add(1)));
    }

    unsafe extern "C" fn heard_long(ns: c_long, d: *mut c_void) {
        // SAFETY: the same callback, its time widened.
        unsafe { heard64(ns as i64, d) }
    }

    fn look() -> Option<Api> {
        let get = libandroid(c"AChoreographer_getInstance")?;
        let p64 = libandroid(c"AChoreographer_postFrameCallback64");
        let plong = if size_of::<c_long>() == 8 { libandroid(c"AChoreographer_postFrameCallback") } else { None };
        if p64.is_none() && plong.is_none() {
            return None;
        }
        // SAFETY: each non-null symbol is the function of that name, whose signature is
        // android/choreographer.h's.
        unsafe {
            Some(Api {
                get: core::mem::transmute::<*mut c_void, Get>(get),
                post64: p64.map(|p| core::mem::transmute::<*mut c_void, Post64>(p)),
                post_long: plong.map(|p| core::mem::transmute::<*mut c_void, PostLong>(p)),
                register_rate: libandroid(c"AChoreographer_registerRefreshRateCallback").map(|p| core::mem::transmute::<*mut c_void, RegisterRate>(p)),
            })
        }
    }

    /// Asks for the next vsync's time. False where the platform cannot say: no callback is
    /// coming.
    pub fn ask() -> bool {
        let Some(api) = API.with(|a| *a.get_or_init(look)) else { return false };
        if PENDING.with(Cell::get) {
            return true;
        }
        // SAFETY: this thread has a looper (the glue prepared it), so it has a
        // choreographer; the callbacks touch only this thread's cells.
        unsafe {
            let ch = (api.get)();
            if ch.is_null() {
                return false;
            }
            if let Some(f) = api.register_rate
                && !RATE_ASKED.with(|a| a.replace(true))
            {
                f(ch, rate, core::ptr::null_mut());
            }
            PENDING.with(|p| p.set(true));
            if let Some(f) = api.post64 {
                f(ch, heard64, core::ptr::null_mut());
            } else if let Some(f) = api.post_long {
                f(ch, heard_long, core::ptr::null_mut());
            }
        }
        true
    }

    /// The latest vsync heard, seconds; 0 before the first.
    pub fn last() -> f64 {
        LAST.with(Cell::get)
    }

    /// How many have been heard.
    pub fn heard() -> u32 {
        HEARD.with(Cell::get)
    }

    /// The display's refresh period, seconds; 0 until it is known. A host used to learn it
    /// from its frames' own steps, which is the frames' rate, not the display's: an app
    /// whose frames took two periods each taught it a period twice too long, and what is
    /// sized by the period -- the performance hint's target, a skipped frame's hold, whether
    /// frames can keep up at all -- was sized wrong. The choreographer says it where it can
    /// (AChoreographer_registerRefreshRateCallback, API 30), and again when the display
    /// changes rate; before that, and where it cannot, the vsyncs' own times do -- the
    /// shortest step between two of them, since every other is a whole number of those.
    pub fn period() -> f64 {
        PERIOD.with(Cell::get)
    }
}

// ---- a system trace --------------------------------------------------------------------------

/// ATrace (android/trace.h, API 23; the counter API 29), looked up at run time.
pub mod atrace {
    use super::{c_char, c_void, libandroid};
    use std::ffi::CString;
    use std::sync::OnceLock;

    struct Api {
        enabled: unsafe extern "C" fn() -> bool,
        begin: unsafe extern "C" fn(*const c_char),
        end: unsafe extern "C" fn(),
        counter: Option<unsafe extern "C" fn(*const c_char, i64)>,
    }

    fn api() -> Option<&'static Api> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(|| {
            let (e, b, n) = (libandroid(c"ATrace_isEnabled")?, libandroid(c"ATrace_beginSection")?, libandroid(c"ATrace_endSection")?);
            // SAFETY: each symbol is the function of that name, with trace.h's signature.
            unsafe {
                Some(Api {
                    enabled: core::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> bool>(e),
                    begin: core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_char)>(b),
                    end: core::mem::transmute::<*mut c_void, unsafe extern "C" fn()>(n),
                    counter: libandroid(c"ATrace_setCounter").map(|c| core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_char, i64)>(c)),
                })
            }
        })
        .as_ref()
    }

    pub fn enabled() -> bool {
        // SAFETY: no arguments.
        api().is_some_and(|a| unsafe { (a.enabled)() })
    }

    pub fn begin(name: &str) {
        if let (Some(a), Ok(n)) = (api(), CString::new(name)) {
            // SAFETY: a NUL-terminated name, copied by the call.
            unsafe { (a.begin)(n.as_ptr()) };
        }
    }

    pub fn end() {
        if let Some(a) = api() {
            // SAFETY: ends the innermost section, if there is one.
            unsafe { (a.end)() };
        }
    }

    pub fn counter(name: &str, value: i64) {
        if let (Some(f), Ok(n)) = (api().and_then(|a| a.counter), CString::new(name)) {
            // SAFETY: as begin().
            unsafe { f(n.as_ptr(), value) };
        }
    }
}

// ---- the performance hint (ADPF) ------------------------------------------------------------

type HintSession = *mut c_void;

/// This thread's performance-hint session (android/performance_hint.h, API 33), looked up
/// at run time.
#[derive(Debug)]
pub struct HintSessionOf {
    session: HintSession,
    update: unsafe extern "C" fn(HintSession, i64) -> c_int,
    report: unsafe extern "C" fn(HintSession, i64) -> c_int,
    close: unsafe extern "C" fn(HintSession),
}

impl HintSessionOf {
    /// A session for the calling thread at `target_ns` a frame; None before API 33, or on a
    /// phone whose power HAL has no hint support.
    pub fn new(target_ns: i64) -> Option<HintSessionOf> {
        let get = libandroid(c"APerformanceHint_getManager")?;
        let create = libandroid(c"APerformanceHint_createSession")?;
        let update = libandroid(c"APerformanceHint_updateTargetWorkDuration")?;
        let report = libandroid(c"APerformanceHint_reportActualWorkDuration")?;
        let close = libandroid(c"APerformanceHint_closeSession")?;
        // SAFETY: each symbol is the function of that name (performance_hint.h's
        // signatures); the thread id is this thread's.
        unsafe {
            let get: unsafe extern "C" fn() -> *mut c_void = core::mem::transmute(get);
            let create: unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> HintSession = core::mem::transmute(create);
            let m = get();
            if m.is_null() {
                return None;
            }
            let tid = gettid();
            let session = create(m, &tid, 1, target_ns);
            if session.is_null() {
                return None;
            }
            Some(HintSessionOf {
                session,
                update: core::mem::transmute::<*mut c_void, unsafe extern "C" fn(HintSession, i64) -> c_int>(update),
                report: core::mem::transmute::<*mut c_void, unsafe extern "C" fn(HintSession, i64) -> c_int>(report),
                close: core::mem::transmute::<*mut c_void, unsafe extern "C" fn(HintSession)>(close),
            })
        }
    }

    pub fn update_target(&self, ns: i64) {
        // SAFETY: a live session.
        unsafe { (self.update)(self.session, ns) };
    }

    pub fn report(&self, ns: i64) {
        // SAFETY: a live session.
        unsafe { (self.report)(self.session, ns) };
    }
}

impl Drop for HintSessionOf {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { (self.close)(self.session) };
    }
}

// ---- the cores ------------------------------------------------------------------------------

// bionic's cpu_set_t: 1024 bits on a 64-bit build, 32 on a 32-bit one
const SET_WORDS: usize = if cfg!(target_pointer_width = "64") { 16 } else { 1 };
type CpuSet = [usize; SET_WORDS];

fn cpu_set(cores: &[usize]) -> CpuSet {
    let mut set = [0usize; SET_WORDS];
    for &c in cores {
        if let Some(w) = set.get_mut(c / usize::BITS as usize) {
            *w |= 1 << (c % usize::BITS as usize);
        }
    }
    set
}

/// The set thread `tid` may run on (0: the calling thread); None when the system does not say.
fn affinity_of(tid: c_int) -> Option<CpuSet> {
    let mut set = [0usize; SET_WORDS];
    // SAFETY: a set of its own size to fill.
    (unsafe { sched_getaffinity(tid, size_of_val(&set), set.as_mut_ptr().cast()) } == 0).then_some(set)
}

/// Keeps the calling thread on the cores whose index is in `cores` (sched_setaffinity).
/// False when the system refuses.
pub fn set_affinity(cores: &[usize]) -> bool {
    let set = cpu_set(cores);
    // SAFETY: the calling thread, and a set of its own size.
    unsafe { sched_setaffinity(0, size_of_val(&set), set.as_ptr().cast()) == 0 }
}

/// The cores the calling thread may run on (sched_getaffinity); None when the system does
/// not say.
pub fn affinity() -> Option<Vec<usize>> {
    let set = affinity_of(0)?;
    Some((0..SET_WORDS * usize::BITS as usize).filter(|c| set[c / usize::BITS as usize] >> (c % usize::BITS as usize) & 1 != 0).collect())
}

/// Gives every other thread of the process that is kept on exactly the cores `from` the
/// cores `to`: a thread is born with the set of the thread that started it, and keeps it.
pub fn free_threads(from: &[usize], to: &[usize]) {
    let (from, to) = (cpu_set(from), cpu_set(to));
    // SAFETY: no arguments.
    let me = unsafe { gettid() };
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return };
    for tid in tasks.flatten().filter_map(|e| e.file_name().to_str()?.parse::<c_int>().ok()) {
        if tid > 0 && tid != me && affinity_of(tid) == Some(from) {
            // SAFETY: a thread of this process, and a set of its own size; refused, it stays.
            unsafe { sched_setaffinity(tid, size_of_val(&to), to.as_ptr().cast()) };
        }
    }
}

// ---- events -----------------------------------------------------------------------------------

/// A key event, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// AKEY_EVENT_ACTION_*: 0 down, 1 up, 2 multiple
    pub action: i32,
    pub code: i32,
    pub meta: i32,
    pub repeat: i32,
    pub device: i32,
    /// CLOCK_MONOTONIC, ns
    pub time_ns: i64,
}

impl Key {
    /// # Safety
    /// `e` is a live key event.
    pub(super) unsafe fn read(e: *const c_void) -> Key {
        // SAFETY: the caller's promise.
        unsafe { Key { action: AKeyEvent_getAction(e), code: AKeyEvent_getKeyCode(e), meta: AKeyEvent_getMetaState(e), repeat: AKeyEvent_getRepeatCount(e), device: AInputEvent_getDeviceId(e), time_ns: AKeyEvent_getEventTime(e) } }
    }
}

/// One pointer of a motion event.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub id: i32,
    /// AMOTION_EVENT_TOOL_TYPE_*: 1 finger, 2 stylus, 3 mouse, 4 eraser
    pub tool: i32,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// A motion event's facts, copied out of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MotionEvent {
    /// AMOTION_EVENT_ACTION_*, masked
    pub action: i32,
    /// the pointer the action is about
    pub index: usize,
    pub buttons: i32,
    pub time_ns: i64,
    pub pointers: Vec<Pointer>,
    /// SCROLL: the first pointer's axes
    pub hscroll: f32,
    pub vscroll: f32,
}

/// # Safety
/// `e` is a live motion event.
pub(super) unsafe fn motion(e: *const c_void) -> MotionEvent {
    // SAFETY: the caller's promise; every index is below the pointer count.
    unsafe {
        let a = AMotionEvent_getAction(e);
        let n = AMotionEvent_getPointerCount(e);
        let action = a & 0xff;
        MotionEvent {
            action,
            index: ((a & 0xff00) >> 8) as usize,
            buttons: AMotionEvent_getButtonState(e),
            time_ns: AMotionEvent_getEventTime(e),
            pointers: (0..n).map(|i| Pointer { id: AMotionEvent_getPointerId(e, i), tool: AMotionEvent_getToolType(e, i), x: AMotionEvent_getX(e, i), y: AMotionEvent_getY(e, i), pressure: AMotionEvent_getPressure(e, i) }).collect(),
            hscroll: if action == 8 && n > 0 { AMotionEvent_getAxisValue(e, 10, 0) } else { 0.0 },
            vscroll: if action == 8 && n > 0 { AMotionEvent_getAxisValue(e, 9, 0) } else { 0.0 },
        }
    }
}
