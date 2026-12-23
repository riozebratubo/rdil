//! The NDK's android_native_app_glue in Rust (DECISIONS D70): NativeActivity's callbacks,
//! which come on the activity's main thread, handed to a thread of the app's own, with the
//! same commands, the same order and the same waits -- the main thread does not go on until
//! the app has taken a window or an input queue, reached a lifecycle state, or saved its
//! state.
//!
//! [`on_create`] is what an app's exported `ANativeActivity_onCreate` calls: it starts the
//! frame thread and runs the app's `main` there. [`take_app`] hands that thread its [`App`].
//!
//! Also here: the [`Activity`] the rest of the host starts its JNI from, good on any
//! thread, and the pipe that gets a function run on the main thread ([`install_ui`],
//! [`post_ui`]), where a view hierarchy may be touched.

use super::jni::{self, Env, Global};
use super::ndk::{self, *};
use core::ffi::{CStr, c_int, c_void};
use core::ptr::null_mut;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};

/// What happened to the activity, in the glue's numbers (APP_CMD_*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Cmd {
    InputChanged = 0,
    InitWindow,
    TermWindow,
    WindowResized,
    WindowRedrawNeeded,
    ContentRectChanged,
    GainedFocus,
    LostFocus,
    ConfigChanged,
    LowMemory,
    Start,
    Resume,
    SaveState,
    Pause,
    Stop,
    Destroy,
}

const ALL: [Cmd; 16] = [Cmd::InputChanged, Cmd::InitWindow, Cmd::TermWindow, Cmd::WindowResized, Cmd::WindowRedrawNeeded, Cmd::ContentRectChanged, Cmd::GainedFocus, Cmd::LostFocus, Cmd::ConfigChanged, Cmd::LowMemory, Cmd::Start, Cmd::Resume, Cmd::SaveState, Cmd::Pause, Cmd::Stop, Cmd::Destroy];

const LOOPER_ID_MAIN: c_int = 1;
const LOOPER_ID_INPUT: c_int = 2;

/// What the two threads share, under its lock. The handles are numbers here: each is used
/// by one thread, as a pointer, while the other waits for it to let go.
#[derive(Default)]
struct State {
    running: bool,
    destroyed: bool,
    state_saved: bool,
    /// the last of Start, Resume, Pause, Stop the app took
    activity_state: Option<Cmd>,
    input: usize,
    pending_input: usize,
    window: usize,
    pending_window: usize,
    /// what the system kept, until the first resume; then what the app saves for it
    saved: Option<Vec<u8>>,
}

struct Shared {
    state: Mutex<State>,
    cond: Condvar,
    write_fd: c_int,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn send(&self, cmd: Cmd) {
        let b = cmd as u8;
        // SAFETY: one byte to the pipe this holds open.
        if unsafe { write(self.write_fd, (&raw const b).cast(), 1) } != 1 {
            log_write(Priority::Error, "rdil", "glue: a command could not be written");
        }
    }

    /// Sends and waits until `done`.
    fn send_and_wait(&self, cmd: Cmd, done: impl Fn(&State) -> bool) {
        let mut g = self.lock();
        self.send(cmd);
        while !done(&g) {
            g = self.cond.wait(g).unwrap_or_else(|p| p.into_inner());
        }
    }

    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.lock());
        self.cond.notify_all();
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the write end, closed with the last holder.
        unsafe { close(self.write_fd) };
    }
}

// ---- the activity --------------------------------------------------------------------------

/// The activity, for JNI from any thread: its Java object, its SDK level, its folders and
/// its assets. What needs the native struct itself ([`Activity::finish`], the window
/// flags) asks under a lock that the activity's end takes too.
#[derive(Debug)]
pub struct Activity {
    /// the ANativeActivity, 0 once it is destroyed
    ptr: Mutex<usize>,
    pub object: Global,
    pub sdk: i32,
    /// getFilesDir()
    pub internal: String,
    /// getExternalFilesDir(null), empty when there is none
    pub external: String,
    pub assets: Assets,
}

impl Activity {
    fn with_ptr(&self, f: impl FnOnce(*mut ANativeActivity)) {
        let g = self.ptr.lock().unwrap_or_else(|p| p.into_inner());
        if *g != 0 {
            f(*g as *mut ANativeActivity);
        }
    }

    /// Asks the activity to finish, as Back does when nothing took it.
    pub fn finish(&self) {
        // SAFETY: a live activity (with_ptr); the call may come from any thread.
        self.with_ptr(|a| unsafe { ANativeActivity_finish(a) });
    }

    /// WindowManager flags set and cleared on the activity's window, from any thread.
    pub fn set_window_flags(&self, add: u32, remove: u32) {
        // SAFETY: as finish().
        self.with_ptr(|a| unsafe { ANativeActivity_setWindowFlags(a, add, remove) });
    }
}

/// The activity in front: the one attached last and not yet destroyed.
static CURRENT: RwLock<Option<Arc<Activity>>> = RwLock::new(None);

/// The current activity; None before one and after the last.
pub fn activity() -> Option<Arc<Activity>> {
    CURRENT.read().unwrap_or_else(|p| p.into_inner()).clone()
}

fn set_current(a: Option<Arc<Activity>>) {
    *CURRENT.write().unwrap_or_else(|p| p.into_inner()) = a;
}

// ---- the main thread ---------------------------------------------------------------------------

static UI_WRITE: AtomicI32 = AtomicI32::new(-1);
static UI_READY: AtomicBool = AtomicBool::new(false);
/// what runs on the main thread: a `fn()`, as a number; 0 none
static UI_HOOK: AtomicUsize = AtomicUsize::new(0);

/// `apply` runs on the activity's main thread: at its next callback that is about the
/// window (a resume, a focus change, a window made), and after each [`post_ui`]. It applies
/// what is wished for now, so any number of posts may collapse into one run.
pub fn install_ui(apply: fn()) {
    UI_HOOK.store(apply as usize, Ordering::Release);
    post_ui(); // the looper is there already when an activity comes again
}

/// Gets `apply` run on the main thread, from any thread. Nothing before the first
/// main-thread callback, which runs it anyway.
pub fn post_ui() {
    let fd = UI_WRITE.load(Ordering::Acquire);
    if fd >= 0 {
        let one = 1u8;
        // SAFETY: one byte to a pipe that stays open for the life of the process; full, it
        // is refused, and a run is due already.
        unsafe { write(fd, (&raw const one).cast(), 1) };
    }
}

fn run_ui_hook() {
    let f = UI_HOOK.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: the only number stored is a `fn()`'s (install_ui).
        let f: fn() = unsafe { core::mem::transmute::<usize, fn()>(f) };
        f();
    }
}

unsafe extern "C" fn ui_readable(fd: c_int, _: c_int, _: *mut c_void) -> c_int {
    let mut buf = [0u8; 64];
    // SAFETY: the pipe's read end, not blocking, into the buffer's own length.
    while unsafe { read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
    run_ui_hook();
    1 // keep listening
}

/// On the main thread: the pipe, once per process (the thread and its looper outlive any
/// one activity), then what has been asked for so far.
fn on_main_thread() {
    if !UI_READY.swap(true, Ordering::AcqRel) {
        let mut fds = [-1; 2];
        // SAFETY: two descriptors made here and never closed; this thread's looper, which
        // is the process's main one, holds the callback for good.
        unsafe {
            if pipe(fds.as_mut_ptr()) == 0 {
                fcntl(fds[0], 4, 0o4000); // F_SETFL, O_NONBLOCK
                fcntl(fds[1], 4, 0o4000);
                let l = ALooper_forThread();
                if !l.is_null() {
                    ALooper_acquire(l);
                    ALooper_addFd(l, fds[0], -2, 1, Some(ui_readable), null_mut()); // ALOOPER_POLL_CALLBACK, EVENT_INPUT
                    UI_WRITE.store(fds[1], Ordering::Release);
                }
            }
        }
    }
    run_ui_hook();
}

// ---- NativeActivity's callbacks, on the main thread ----------------------------------------------

/// # Safety
/// `a` is the live activity on_create() was handed.
unsafe fn shared<'a>(a: *mut ANativeActivity) -> &'a Shared {
    // SAFETY: `instance` holds the Arc on_create() put there, until on_destroy().
    unsafe { &*(*a).instance.cast::<Shared>() }
}

// SAFETY (each of these): called by NativeActivity with the activity on_create() set up.
macro_rules! callbacks {
    ($($name:ident ( $s:ident $(, $arg:ident : $t:ty)* ) $body:block)*) => {
        $(unsafe extern "C" fn $name(a: *mut ANativeActivity $(, $arg: $t)*) {
            // SAFETY: the activity on_create() set up.
            let $s = unsafe { shared(a) };
            $body
        })*
    };
}

callbacks! {
    on_start(s) { state(s, Cmd::Start) }
    on_resume(s) { on_main_thread(); state(s, Cmd::Resume) }
    on_pause(s) { state(s, Cmd::Pause) }
    on_stop(s) { state(s, Cmd::Stop) }
    on_focus(s, focused: c_int) { on_main_thread(); s.send(if focused != 0 { Cmd::GainedFocus } else { Cmd::LostFocus }) }
    on_window_created(s, w: *mut c_void) { on_main_thread(); set_window(s, w as usize) }
    on_window_destroyed(s, _w: *mut c_void) { set_window(s, 0) }
    on_window_resized(s, _w: *mut c_void) { s.send(Cmd::WindowResized) }
    on_window_redraw(s, _w: *mut c_void) { s.send(Cmd::WindowRedrawNeeded) }
    on_queue_created(s, q: *mut c_void) { set_input(s, q as usize) }
    on_queue_destroyed(s, _q: *mut c_void) { set_input(s, 0) }
    on_content_rect(s, _r: *mut c_void) { s.send(Cmd::ContentRectChanged) }
    on_config(s) { s.send(Cmd::ConfigChanged) }
    on_low_memory(s) { s.send(Cmd::LowMemory) }
}

fn state(s: &Shared, cmd: Cmd) {
    s.send_and_wait(cmd, |st| st.activity_state == Some(cmd));
}

fn set_input(s: &Shared, q: usize) {
    s.lock().pending_input = q;
    s.send_and_wait(Cmd::InputChanged, |st| st.input == st.pending_input);
}

fn set_window(s: &Shared, w: usize) {
    let mut g = s.lock();
    if g.pending_window != 0 {
        s.send(Cmd::TermWindow);
    }
    g.pending_window = w;
    if w != 0 {
        s.send(Cmd::InitWindow);
    }
    while g.window != g.pending_window {
        g = s.cond.wait(g).unwrap_or_else(|p| p.into_inner());
    }
}

unsafe extern "C" fn on_save_state(a: *mut ANativeActivity, out_len: *mut usize) -> *mut c_void {
    // SAFETY: the activity on_create() set up.
    let s = unsafe { shared(a) };
    s.lock().state_saved = false;
    s.send_and_wait(Cmd::SaveState, |st| st.state_saved);
    let saved = s.lock().saved.take().unwrap_or_default();
    // SAFETY: the system frees what it is handed with free(), so it is malloc's; `out_len`
    // is the caller's to write.
    unsafe {
        *out_len = 0;
        if saved.is_empty() {
            return null_mut();
        }
        let p = malloc(saved.len());
        if !p.is_null() {
            core::ptr::copy_nonoverlapping(saved.as_ptr(), p.cast(), saved.len());
            *out_len = saved.len();
        }
        p
    }
}

unsafe extern "C" fn on_destroy(a: *mut ANativeActivity) {
    // SAFETY: the Arc put there by on_create(), taken back once: no callback comes after
    // this one.
    let s = unsafe { Arc::from_raw((*a).instance.cast::<Shared>().cast_const()) };
    // SAFETY: as above.
    unsafe { (*a).instance = null_mut() };
    s.send_and_wait(Cmd::Destroy, |st| st.destroyed);
}

// ---- starting --------------------------------------------------------------------------------------

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// The frame thread's [`App`], once: None on any other thread.
pub fn take_app() -> Option<App> {
    APP.with(|a| a.borrow_mut().take())
}

/// # Safety
/// NativeActivity's own call of `ANativeActivity_onCreate`, its arguments handed on.
pub unsafe fn on_create(a: *mut ANativeActivity, saved: *const c_void, saved_len: usize, main: fn()) {
    // SAFETY: a live activity with a table of callbacks to fill in; `saved` is saved_len
    // bytes or null; the strings are NUL-terminated or null.
    unsafe {
        jni::set_vm((*a).vm);
        let mut fds = [-1; 2];
        if pipe(fds.as_mut_ptr()) != 0 {
            log_write(Priority::Error, "rdil", "glue: no pipe could be made");
            return;
        }
        let text = |p: *const core::ffi::c_char| if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
        let saved = (!saved.is_null() && saved_len > 0).then(|| core::slice::from_raw_parts(saved.cast::<u8>(), saved_len).to_vec());
        let sh = Arc::new(Shared { state: Mutex::new(State { saved, ..State::default() }), cond: Condvar::new(), write_fd: fds[1] });

        let env = Env::of((*a).env);
        let me = jni::Borrowed::new((*a).clazz);
        let assets = env.obj(&me, c"getAssets", c"()Landroid/content/res/AssetManager;", &[]).and_then(|m| Assets::new(env, &m));
        let (Some(object), Some(assets)) = (env.global(&me), assets) else {
            log_write(Priority::Error, "rdil", "glue: the activity has no assets");
            return;
        };
        let act = Arc::new(Activity { ptr: Mutex::new(a as usize), object, sdk: (*a).sdkVersion, internal: text((*a).internalDataPath), external: text((*a).externalDataPath), assets });

        let cb = &mut *(*a).callbacks;
        cb.onConfigurationChanged = Some(on_config);
        cb.onContentRectChanged = Some(on_content_rect);
        cb.onDestroy = Some(on_destroy);
        cb.onInputQueueCreated = Some(on_queue_created);
        cb.onInputQueueDestroyed = Some(on_queue_destroyed);
        cb.onLowMemory = Some(on_low_memory);
        cb.onNativeWindowCreated = Some(on_window_created);
        cb.onNativeWindowDestroyed = Some(on_window_destroyed);
        cb.onNativeWindowRedrawNeeded = Some(on_window_redraw);
        cb.onNativeWindowResized = Some(on_window_resized);
        cb.onPause = Some(on_pause);
        cb.onResume = Some(on_resume);
        cb.onSaveInstanceState = Some(on_save_state);
        cb.onStart = Some(on_start);
        cb.onStop = Some(on_stop);
        cb.onWindowFocusChanged = Some(on_focus);
        (*a).instance = Arc::into_raw(sh.clone()).cast_mut().cast();

        let (s2, read_fd) = (sh.clone(), fds[0]);
        let started = std::thread::Builder::new().name("rdil-frames".into()).stack_size(8 << 20).spawn(move || frame_thread(s2, act, read_fd, main));
        if started.is_err() {
            log_write(Priority::Error, "rdil", "glue: the frame thread could not be started");
            sh.change(|st| {
                st.running = true;
                st.destroyed = true;
            });
        }
        // until the thread has its looper
        let mut g = sh.lock();
        while !g.running {
            g = sh.cond.wait(g).unwrap_or_else(|p| p.into_inner());
        }
    }
}

fn frame_thread(sh: Arc<Shared>, act: Arc<Activity>, read_fd: c_int, main: fn()) {
    // SAFETY: this thread's looper, made here; the pipe's read end is the App's, whose
    // thread this is, for as long as the looper polls.
    let looper = unsafe {
        let l = ALooper_prepare(1); // ALLOW_NON_CALLBACKS
        ALooper_addFd(l, read_fd, LOOPER_ID_MAIN, 1, None, null_mut());
        l
    };
    set_current(Some(act.clone()));
    APP.with(|a| *a.borrow_mut() = Some(App { shared: sh.clone(), activity: act.clone(), looper, read_fd, input: null_mut(), window: null_mut(), held: Vec::new(), destroy: false }));
    sh.change(|s| s.running = true);

    main();

    // (an app whose main never took it)
    drop(take_app());
    let cur = activity();
    if cur.is_some_and(|c| Arc::ptr_eq(&c, &act)) {
        set_current(None);
    }
    // nothing asks the native struct anything from here on
    *act.ptr.lock().unwrap_or_else(|p| p.into_inner()) = 0;
    drop(act);
    let queue = std::mem::take(&mut sh.lock().input);
    if queue != 0 {
        // SAFETY: the queue this thread attached; the main thread waits for `destroyed`
        // before the system frees it.
        unsafe { AInputQueue_detachLooper(queue as *mut c_void) };
    }
    sh.change(|s| s.destroyed = true);
}

// ---- the app's side ------------------------------------------------------------------------------------

/// What the looper woke for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Cmd,
    Input,
}

/// The window being drawn into, good until [`Cmd::TermWindow`] has been handled.
#[derive(Clone, Copy, Debug)]
pub struct Window<'a>(*mut c_void, core::marker::PhantomData<&'a App>);

impl Window<'_> {
    pub(super) fn raw(&self) -> *mut c_void {
        self.0
    }
    /// The buffers' pixel format, matched to an EGLConfig's.
    pub fn set_format(&self, format: i32) {
        // SAFETY: a live window; 0 x 0 keeps its own size.
        unsafe { ANativeWindow_setBuffersGeometry(self.0, 0, 0, format) };
    }
    /// The window's size, px, as of the last frame handed over: a surface made for it takes
    /// a new one only with the frame after.
    pub fn size(&self) -> (i32, i32) {
        // SAFETY: a live window.
        unsafe { (ANativeWindow_getWidth(self.0), ANativeWindow_getHeight(self.0)) }
    }
}

/// The frame thread's end of the glue (the NDK's android_app).
pub struct App {
    shared: Arc<Shared>,
    activity: Arc<Activity>,
    looper: *mut c_void,
    read_fd: c_int,
    input: *mut c_void,
    window: *mut c_void,
    /// key events kept until a frame has routed them, each under its number
    held: Vec<(u32, *mut c_void)>,
    destroy: bool,
}

impl core::fmt::Debug for App {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("App").field("window", &!self.window.is_null()).field("destroy", &self.destroy).finish()
    }
}

impl App {
    pub fn activity(&self) -> &Arc<Activity> {
        &self.activity
    }

    /// Waits up to `timeout_ms` (-1: for good) and says what woke it; None for a timeout, a
    /// wake, or a callback that has run.
    pub fn poll(&self, timeout_ms: i32) -> Option<Source> {
        // SAFETY: this thread's looper; the out parameters are not wanted.
        match unsafe { ALooper_pollOnce(timeout_ms, null_mut(), null_mut(), null_mut()) } {
            LOOPER_ID_MAIN => Some(Source::Cmd),
            LOOPER_ID_INPUT => Some(Source::Input),
            _ => None,
        }
    }

    /// The next command, after a [`Source::Cmd`]. Between [`App::begin`] and [`App::end`]
    /// is where the host handles it.
    pub fn next_cmd(&mut self) -> Option<Cmd> {
        let mut b = 0u8;
        // SAFETY: one byte from the pipe's read end.
        if unsafe { read(self.read_fd, (&raw mut b).cast(), 1) } != 1 {
            log_write(Priority::Error, "rdil", "glue: no data on the command pipe");
            return None;
        }
        ALL.get(b as usize).copied()
    }

    /// Before the host handles `cmd`. Keys still held are let go first when the window or
    /// the input queue goes away, while their queue exists.
    pub fn begin(&mut self, cmd: Cmd) {
        if matches!(cmd, Cmd::InputChanged | Cmd::TermWindow | Cmd::Destroy) {
            self.finish_held(|_| false);
        }
        match cmd {
            Cmd::InputChanged => {
                let pending = self.shared.lock().pending_input as *mut c_void;
                // SAFETY: the old queue is live until the main thread hears it is let go of
                // (below); the new one until the next InputChanged.
                unsafe {
                    if !self.input.is_null() {
                        AInputQueue_detachLooper(self.input);
                    }
                    self.input = pending;
                    if !self.input.is_null() {
                        AInputQueue_attachLooper(self.input, self.looper, LOOPER_ID_INPUT, null_mut(), null_mut());
                    }
                }
                self.shared.change(|s| s.input = pending as usize);
            }
            Cmd::InitWindow => {
                let w = self.shared.lock().pending_window;
                self.window = w as *mut c_void;
                self.shared.change(|s| s.window = w);
            }
            Cmd::Start | Cmd::Resume | Cmd::Pause | Cmd::Stop => self.shared.change(|s| s.activity_state = Some(cmd)),
            Cmd::Destroy => self.destroy = true,
            _ => {}
        }
    }

    /// After the host handled `cmd`.
    pub fn end(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::TermWindow => {
                self.window = null_mut();
                self.shared.change(|s| s.window = 0);
            }
            Cmd::SaveState => self.shared.change(|s| s.state_saved = true),
            Cmd::Resume => self.shared.lock().saved = None,
            _ => {}
        }
    }

    /// The activity is being destroyed: the thread should end.
    pub fn destroy_requested(&self) -> bool {
        self.destroy
    }

    pub fn window(&self) -> Option<Window<'_>> {
        (!self.window.is_null()).then_some(Window(self.window, core::marker::PhantomData))
    }

    /// What the system kept for a task it killed and brought back, until the first resume.
    pub fn saved_state(&self) -> Vec<u8> {
        self.shared.lock().saved.clone().unwrap_or_default()
    }

    /// What to keep, while handling [`Cmd::SaveState`].
    pub fn save_state(&self, bytes: Vec<u8>) {
        self.shared.lock().saved = Some(bytes);
    }

    /// The next event, after a [`Source::Input`]; None when the queue is empty. One the
    /// input method has taken (Back closes the keyboard) is [`Input::Taken`].
    pub fn next_input(&mut self) -> Option<Input<'_>> {
        if self.input.is_null() {
            return None;
        }
        let mut e: *mut c_void = null_mut();
        // SAFETY: the attached queue; an event got is either pre-dispatched away or
        // finished once (Event's Drop, or finish_held).
        unsafe {
            if AInputQueue_getEvent(self.input, &mut e) < 0 {
                return None;
            }
            if AInputQueue_preDispatchEvent(self.input, e) != 0 {
                return Some(Input::Taken);
            }
        }
        Some(Input::Event(Event { app: self, e, handled: false }))
    }

    /// Finishes every key held, each as `accepted` says of its number.
    pub fn finish_held(&mut self, accepted: impl Fn(u32) -> bool) {
        for (serial, e) in std::mem::take(&mut self.held) {
            // SAFETY: an event of the queue still attached (begin() lets them go before a
            // queue changes), finished once.
            unsafe { AInputQueue_finishEvent(self.input, e, accepted(serial) as c_int) };
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.finish_held(|_| false);
        // SAFETY: the read end, closed once; its looper ends with this thread.
        unsafe { close(self.read_fd) };
    }
}

/// What [`App::next_input`] got.
#[derive(Debug)]
pub enum Input<'a> {
    Taken,
    Event(Event<'a>),
}

/// An event of the input queue: finished as [`Event::finish`] says, or as not handled when
/// dropped, or kept ([`Event::hold`]) until [`App::finish_held`].
pub struct Event<'a> {
    app: &'a mut App,
    e: *mut c_void,
    handled: bool,
}

impl core::fmt::Debug for Event<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Event")
    }
}

impl Event<'_> {
    pub fn key(&self) -> Option<ndk::Key> {
        // SAFETY: a live event, read as the kind it says it is.
        unsafe { (AInputEvent_getType(self.e) == 1).then(|| ndk::Key::read(self.e)) }
    }

    pub fn motion(&self) -> Option<MotionEvent> {
        // SAFETY: as key().
        unsafe { (AInputEvent_getType(self.e) == 2).then(|| ndk::motion(self.e)) }
    }

    pub fn finish(mut self, handled: bool) {
        self.handled = handled;
    }

    /// Kept under `serial`: the system hears about it only from [`App::finish_held`].
    pub fn hold(mut self, serial: u32) {
        let e = std::mem::replace(&mut self.e, null_mut());
        self.app.held.push((serial, e));
    }
}

impl Drop for Event<'_> {
    fn drop(&mut self) {
        if !self.e.is_null() {
            // SAFETY: an event of the attached queue, finished once.
            unsafe { AInputQueue_finishEvent(self.app.input, self.e, self.handled as c_int) };
        }
    }
}
