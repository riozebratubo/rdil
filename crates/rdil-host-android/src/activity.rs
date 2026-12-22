//! The activity as a host sees it (DIL's dil/support/dil_android.cpp, its first half): the
//! Context JNI starts from, where the system bars are, full screen and the bars' icons,
//! keep-awake, and the wake of the frame thread.
//!
//! What touches the view hierarchy runs on the activity's main thread ([`apply_ui_state`],
//! reached through the glue's pipe): View.setSystemUiVisibility() and
//! Window.setAttributes() throw anywhere else. It applies what is wished for now, so the
//! wishes are a handful of atomics rather than a queue.

use crate::{loge, logi};
use rdil_sys::android::glue::{self, Activity};
use rdil_sys::android::jni::{Env, Global, Obj, Ref, Val};
use rdil_sys::android::ndk;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// ---- the wake ------------------------------------------------------------------------------

static WAKER: Mutex<Option<ndk::Waker>> = Mutex::new(None);
static WOKEN: AtomicBool = AtomicBool::new(false);

/// Wakes the frame thread out of its sleep, from any thread, and remembers that it did
/// until [`take_wake`].
pub fn wake() {
    WOKEN.store(true, Ordering::Release);
    if let Some(w) = WAKER.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        w.wake();
    }
}

pub(crate) fn take_wake() -> bool {
    WOKEN.swap(false, Ordering::AcqRel)
}

// ---- which instance is the screen's ------------------------------------------------------------

// Android may start a new activity's frame thread while the one before it in the same
// process is still tearing down. Each has a context and a renderer of its own (they are
// the thread's), but the EGLDisplay, the settings file and the wishes below are the
// process's: only the newest instance may touch them.
static INSTANCE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn new_instance() -> u64 {
    INSTANCE.fetch_add(1, Ordering::AcqRel) + 1
}

pub(crate) fn is_current(id: u64) -> bool {
    INSTANCE.load(Ordering::Acquire) == id
}

// ---- the Context -----------------------------------------------------------------------------------

/// What a process with no activity has (a background job, an alarm, a push message):
/// set once, and only read after.
struct Headless {
    context: Global,
    sdk: i32,
    /// files, cache, external
    dirs: [String; 3],
    package: String,
}

static HEADLESS: OnceLock<Headless> = OnceLock::new();

/// A process with no activity: the system's Java loaded this library itself, and hands
/// over the application Context, so the directories, [`package_id`] and the modules' JNI
/// work there too. Again, or with an activity attached, it changes nothing.
pub fn attach_headless(env: Env, context: &dyn Ref) {
    env.adopt_vm();
    if HEADLESS.get().is_some() {
        return;
    }
    let Some(global) = env.global(context) else { return };
    let sdk = env.class(c"android/os/Build$VERSION").and_then(|c| env.s_get_int(&c, c"SDK_INT")).unwrap_or(0);
    let dir = |o: Option<Obj>| o.and_then(|f| env.path(&f)).unwrap_or_default();
    let dirs = [
        dir(env.obj(context, c"getFilesDir", c"()Ljava/io/File;", &[])),
        dir(env.obj(context, c"getCacheDir", c"()Ljava/io/File;", &[])),
        dir(env.obj(context, c"getExternalFilesDir", c"(Ljava/lang/String;)Ljava/io/File;", &[Val::Null])),
    ];
    let package = env.string(context, c"getPackageName", &[]).unwrap_or_default();
    logi(&format!("headless: attached (sdk {sdk}, {package})"));
    let _ = HEADLESS.set(Headless { context: global, sdk, dirs, package });
}

/// This thread's env and the Context JNI starts from: the activity, else the one
/// [`attach_headless`] was given. None with neither.
pub fn with_context<R>(f: impl FnOnce(Env, &dyn Ref) -> R) -> Option<R> {
    let act = glue::activity();
    let ctx: &dyn Ref = match &act {
        Some(a) => &a.object,
        None => &HEADLESS.get()?.context,
    };
    Some(f(Env::here()?, ctx))
}

/// ...the activity alone.
pub(crate) fn with_activity<R>(f: impl FnOnce(Env, &Activity) -> R) -> Option<R> {
    let a = glue::activity()?;
    Some(f(Env::here()?, &a))
}

/// Build.VERSION.SDK_INT; 0 with no context.
pub fn sdk_version() -> i32 {
    match glue::activity() {
        Some(a) => a.sdk,
        None => HEADLESS.get().map_or(0, |h| h.sdk),
    }
}

/// The app's package name; empty before there is a context.
pub fn package_id() -> String {
    static NAME: OnceLock<String> = OnceLock::new();
    if let Some(n) = NAME.get() {
        return n.clone();
    }
    match with_activity(|env, a| env.string(&a.object, c"getPackageName", &[])).flatten() {
        Some(n) => NAME.get_or_init(|| n).clone(),
        None => HEADLESS.get().map_or(String::new(), |h| h.package.clone()),
    }
}

/// The app's private files.
pub fn files_dir() -> String {
    match glue::activity() {
        Some(a) => a.internal.clone(),
        None => HEADLESS.get().map_or(String::new(), |h| h.dirs[0].clone()),
    }
}

/// What the system may delete when it needs the room.
pub fn cache_dir() -> String {
    if glue::activity().is_none() {
        return HEADLESS.get().map_or(String::new(), |h| h.dirs[1].clone());
    }
    let asked = with_activity(|env, a| env.obj(&a.object, c"getCacheDir", c"()Ljava/io/File;", &[]).and_then(|f| env.path(&f))).flatten();
    // ".../files" -> ".../cache", which is where Android puts it
    asked.filter(|c| !c.is_empty()).unwrap_or_else(|| {
        let files = files_dir();
        match files.rfind('/') {
            Some(s) => format!("{}/cache", &files[..s]),
            None => files,
        }
    })
}

/// The app's folder on the shared storage; its private files where there is none.
pub fn external_dir() -> String {
    let ext = match glue::activity() {
        Some(a) if !a.external.is_empty() => a.external.clone(),
        Some(a) => Env::here().and_then(|env| env.obj(&a.object, c"getExternalFilesDir", c"(Ljava/lang/String;)Ljava/io/File;", &[Val::Null]).and_then(|f| env.path(&f))).unwrap_or_default(),
        None => HEADLESS.get().map_or(String::new(), |h| h.dirs[2].clone()),
    };
    if ext.is_empty() { files_dir() } else { ext }
}

/// A class out of the APK's own classes.dex, through the Context's class loader (a thread
/// the VM did not start sees only the framework's). Looked up once a name, a miss included.
pub fn app_class(env: Env, name: &'static str) -> Option<Arc<Global>> {
    type Known = Vec<(&'static str, Option<Arc<Global>>)>;
    static KNOWN: Mutex<Known> = Mutex::new(Vec::new());
    let lock = || KNOWN.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, c)) = lock().iter().find(|k| k.0 == name) {
        return c.clone();
    }
    let loader = with_context(|env, ctx| env.obj(ctx, c"getClassLoader", c"()Ljava/lang/ClassLoader;", &[])).flatten()?;
    let found = env.load_class(&loader, name).and_then(|c| env.global(&c)).map(Arc::new);
    lock().push((name, found.clone()));
    found
}

// ---- attach ----------------------------------------------------------------------------------------------

/// Device pixels covered by the system on each edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Insets {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Insets {
    pub fn is_empty(&self) -> bool {
        *self == Insets::default()
    }
}

/// The frame thread's own.
#[derive(Default)]
struct State {
    insets: Insets,
    countdown: i32,
    overridden: bool,
    /// the decor view says when its insets change: 0 not tried, 1 listening, -1 not
    /// available (no dex), and then the settle window it is
    insets_watch: i32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Wires up this thread's activity (DIL's dil::android::attach()).
pub(crate) fn attach() {
    STATE.with(|s| *s.borrow_mut() = State::default()); // asks on the next poll()
    *WAKER.lock().unwrap_or_else(|p| p.into_inner()) = ndk::Waker::here();
    crate::ime::forget_target();
    // a new activity starts with nothing applied to its window
    APPLIED_FULL.store(-1, Ordering::Release);
    APPLIED_EDGE.store(-1, Ordering::Release);
    APPLIED_LIGHT.store(-1, Ordering::Release); // from API 30 the icons' colour is the window's own
    glue::install_ui(apply_ui_state);
}

// ---- the insets --------------------------------------------------------------------------------------------

/// Until when (monotonic ms) poll() reads the insets again every frame and keeps frames
/// coming: the bars slide in or out a while after the flags that asked for it, and hiding
/// the navigation bar alone resizes nothing, so no command says the insets moved.
static SETTLE_UNTIL: AtomicI64 = AtomicI64::new(0);
static INSETS_DIRTY: AtomicBool = AtomicBool::new(false);

fn monotonic_ms() -> i64 {
    (ndk::now_seconds() * 1000.0) as i64
}

/// DilInputView.nativeInsets(), on the UI thread: read them in the next frame.
pub(crate) fn insets_changed() {
    INSETS_DIRTY.store(true, Ordering::Release);
    wake();
}

pub fn insets() -> Insets {
    STATE.with(|s| s.borrow().insets)
}

/// Overrides whatever the platform said; once set, poll() stops overwriting it.
pub fn set_insets(i: Insets) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.insets = i;
        s.overridden = true;
    });
}

fn overridden() -> bool {
    STATE.with(|s| s.borrow().overridden)
}

/// activity.getWindow()
fn window_of(env: Env, a: &Activity) -> Option<Obj> {
    env.obj(&a.object, c"getWindow", c"()Landroid/view/Window;", &[])
}

fn decor_of(env: Env, a: &Activity) -> Option<Obj> {
    env.obj(&window_of(env, a)?, c"getDecorView", c"()Landroid/view/View;", &[])
}

fn read_insets(env: Env, a: &Activity) -> Option<Insets> {
    let decor = decor_of(env, a)?;
    // null while the decor view is not attached yet; poll() will try again
    let wi = env.obj(&decor, c"getRootWindowInsets", c"()Landroid/view/WindowInsets;", &[])?;
    // API 30+. systemBars() covers the status and navigation bars but not the cutout, and
    // on an edge-to-edge window a punch-hole camera sits on top of content: both.
    let modern = || -> Option<Insets> {
        let ty = env.class(c"android/view/WindowInsets$Type")?;
        let mut mask = env.s_int(&ty, c"systemBars", c"()I", &[])?;
        mask |= env.s_int(&ty, c"displayCutout", c"()I", &[]).unwrap_or(0);
        let i = env.obj(&wi, c"getInsets", c"(I)Landroid/graphics/Insets;", &[Val::I(mask)])?;
        Some(Insets { left: env.get_int(&i, c"left")?, top: env.get_int(&i, c"top")?, right: env.get_int(&i, c"right")?, bottom: env.get_int(&i, c"bottom")? })
    };
    if a.sdk >= 30
        && let Some(i) = modern()
    {
        return Some(i);
    }
    let one = |name| env.int(&wi, name, c"()I", &[]);
    let old = || Some(Insets { left: one(c"getSystemWindowInsetLeft")?, top: one(c"getSystemWindowInsetTop")?, right: one(c"getSystemWindowInsetRight")?, bottom: one(c"getSystemWindowInsetBottom")? });
    Some(old().unwrap_or_default())
}

/// Asks the platform where the system bars are: the window is edge to edge, so without it
/// a layout runs underneath the navigation bar and the camera.
pub fn refresh_insets() {
    let Some(now) = with_activity(read_insets).flatten() else { return };
    if now != insets() {
        logi(&format!("insets l={} t={} r={} b={}", now.left, now.top, now.right, now.bottom));
        STATE.with(|s| s.borrow_mut().insets = now);
        wake(); // the next frame lays out in the new safe area
    }
}

/// Once a frame: the insets and the configuration are read again every `every` frames.
pub(crate) fn poll(cx: &mut Cx, every: i32) {
    if INSETS_DIRTY.swap(false, Ordering::AcqRel) && !overridden() {
        refresh_insets();
    }
    // A bar change in flight (apply_ui_state). With DIL's dex in the app the listener
    // reports it, so that is started once and the window dropped; without it, every frame
    // and another after this one, until it has had time to land.
    if !overridden() && monotonic_ms() < SETTLE_UNTIL.load(Ordering::Relaxed) {
        if STATE.with(|s| s.borrow().insets_watch) == 0 {
            let on = crate::ime::start_insets_watch();
            STATE.with(|s| s.borrow_mut().insets_watch = if on { 1 } else { -1 });
        }
        if STATE.with(|s| s.borrow().insets_watch) > 0 {
            SETTLE_UNTIL.store(0, Ordering::Relaxed);
        } else {
            refresh_insets();
            wake();
            return;
        }
    }
    let due = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.countdown -= 1;
        if s.countdown > 0 {
            return false;
        }
        s.countdown = every.max(1);
        true
    });
    if !due {
        return;
    }
    if IMMERSIVE.load(Ordering::Relaxed) || HIDE_NAVIGATION.load(Ordering::Relaxed) {
        glue::post_ui(); // Android restores the bars on its own
    }
    if overridden() {
        return;
    }
    refresh_insets();
    crate::config::refresh(cx, false);
}

// ---- full screen, the bars and their icons --------------------------------------------------------------------

static IMMERSIVE: AtomicBool = AtomicBool::new(false);
static HIDE_NAVIGATION: AtomicBool = AtomicBool::new(false);
static EDGE_TO_EDGE: AtomicBool = AtomicBool::new(false);
/// -1 not said yet, 0 light icons (a dark app), 1 dark ones (a light app)
static LIGHT_BARS: AtomicI32 = AtomicI32::new(-1);

// what the window was last given, on the main thread; -1 nothing yet
static APPLIED_FULL: AtomicI32 = AtomicI32::new(-1);
static APPLIED_EDGE: AtomicI32 = AtomicI32::new(-1);
static APPLIED_LIGHT: AtomicI32 = AtomicI32::new(-1);

const FLAG_FULLSCREEN: u32 = 0x400;
const FLAG_KEEP_SCREEN_ON: u32 = 0x80;

// View.SYSTEM_UI_FLAG_*, the combination Android's own "immersive full-screen mode" guide
// recommends: LAYOUT_STABLE | LAYOUT_HIDE_NAVIGATION | LAYOUT_FULLSCREEN | HIDE_NAVIGATION
// | FULLSCREEN | IMMERSIVE_STICKY.
const IMMERSIVE_FLAGS: i32 = 0x100 | 0x200 | 0x400 | 0x2 | 0x4 | 0x1000;
/// The navigation bar alone: without FULLSCREEN and LAYOUT_FULLSCREEN, so the status bar
/// stays.
const HIDE_NAVIGATION_FLAGS: i32 = 0x100 | 0x200 | 0x2 | 0x1000;

/// Hides the status and navigation bars (sticky: a swipe from the edge peeks them).
pub fn set_immersive(on: bool) {
    IMMERSIVE.store(on, Ordering::Relaxed);
    glue::post_ui();
}

pub fn immersive() -> bool {
    IMMERSIVE.load(Ordering::Relaxed)
}

pub(crate) fn set_hide_navigation(on: bool) {
    HIDE_NAVIGATION.store(on, Ordering::Relaxed);
    glue::post_ui();
}

pub(crate) fn set_edge_to_edge(on: bool) {
    EDGE_TO_EDGE.store(on, Ordering::Relaxed);
    glue::post_ui();
}

/// Dark bar icons over a light app, light ones over a dark one. The host says it every
/// frame; only a change reaches the main thread.
pub fn set_light_system_bars(light: bool) {
    if LIGHT_BARS.swap(light as i32, Ordering::Relaxed) != light as i32 {
        glue::post_ui();
    }
}

fn apply_system_ui_visibility(env: Env, a: &Activity, mut flags: i32, changed: bool) {
    // SYSTEM_UI_FLAG_LIGHT_STATUS_BAR (API 23) and _NAVIGATION_BAR (API 26): part of every
    // call, which replaces the whole set; from API 30 the insets controller says it
    if LIGHT_BARS.load(Ordering::Relaxed) == 1 {
        flags |= (if a.sdk >= 23 { 0x2000 } else { 0 }) | (if a.sdk >= 26 { 0x10 } else { 0 });
    }
    let Some(decor) = decor_of(env, a) else { return };
    if !env.loud().void(&decor, c"setSystemUiVisibility", c"(I)V", &[Val::I(flags)]) {
        // said once, not every poll: a refusal here is otherwise invisible
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            loge(&format!("setSystemUiVisibility(0x{flags:x}) was refused"));
        }
    }
    // Leaving full screen, the window kept the old flags until something else laid it out
    // (Android 14): the pass is asked for.
    if changed {
        env.void(&decor, c"requestApplyInsets", c"()V", &[]);
    }
}

/// API 30 and later: WindowInsetsController.setSystemBarsAppearance(). Once an app has said
/// it here, the old LIGHT_* flags no longer count.
fn apply_bar_appearance(env: Env, a: &Activity, light: bool) {
    if a.sdk < 30 {
        return;
    }
    const MASK: i32 = 0x8 | 0x10; // APPEARANCE_LIGHT_STATUS_BARS | _NAVIGATION_BARS
    let Some(w) = window_of(env, a) else { return };
    let Some(ctl) = env.obj(&w, c"getInsetsController", c"()Landroid/view/WindowInsetsController;", &[]) else { return };
    if !env.loud().void(&ctl, c"setSystemBarsAppearance", c"(II)V", &[Val::I(if light { MASK } else { 0 }), Val::I(MASK)]) {
        loge("setSystemBarsAppearance could not be set");
    }
}

fn attributes(env: Env, w: &Obj) -> Option<Obj> {
    env.obj(w, c"getAttributes", c"()Landroid/view/WindowManager$LayoutParams;", &[])
}

/// Edge to edge: the window may draw into a camera cutout on the short edges --
/// layoutInDisplayCutoutMode SHORT_EDGES (1), API 28 and later; DEFAULT (0) when off.
fn apply_cutout_mode(env: Env, a: &Activity, on: bool) {
    let Some(w) = window_of(env, a) else { return };
    let Some(at) = attributes(env, &w) else { return };
    // (below 28 there is no such field, and nothing to do)
    let Some(was) = env.get_int(&at, c"layoutInDisplayCutoutMode") else { return };
    if was != on as i32 && env.set_int(&at, c"layoutInDisplayCutoutMode", on as i32) && !env.loud().void(&w, c"setAttributes", c"(Landroid/view/WindowManager$LayoutParams;)V", &[Val::L(&at)]) {
        loge("layoutInDisplayCutoutMode could not be set");
    }
}

/// On the activity's main thread.
fn apply_ui_state() {
    let (Some(a), Some(env)) = (glue::activity(), Env::here()) else { return };

    // The bars' icons. A new wish sends the visibility flags again too, which carry it
    // below API 30.
    let light = LIGHT_BARS.load(Ordering::Relaxed);
    let light_changed = light >= 0 && light != APPLIED_LIGHT.load(Ordering::Relaxed);
    if light_changed {
        apply_bar_appearance(env, &a, light == 1);
        APPLIED_LIGHT.store(light, Ordering::Relaxed);
    }

    // The bars: every time while any are hidden (the system brings them back after its own
    // UI), and once on the way out. 2 is both hidden, 1 the navigation bar alone.
    let full = if IMMERSIVE.load(Ordering::Relaxed) { 2 } else { HIDE_NAVIGATION.load(Ordering::Relaxed) as i32 };
    let was = APPLIED_FULL.load(Ordering::Relaxed);
    if was != full {
        // The navigation bar alone hidden promises the status bar, but an activity theme
        // of Theme.NoTitleBar.Fullscreen (samples/blank's) sets FLAG_FULLSCREEN, which
        // hides it whatever the visibility flags say: lifted while in that mode.
        static LIFTED: AtomicBool = AtomicBool::new(false);
        if full == 1 && !LIFTED.load(Ordering::Relaxed) {
            let flags = window_of(env, &a).and_then(|w| attributes(env, &w)).and_then(|at| env.get_int(&at, c"flags")).unwrap_or(0);
            if flags as u32 & FLAG_FULLSCREEN != 0 {
                a.set_window_flags(0, FLAG_FULLSCREEN);
                LIFTED.store(true, Ordering::Relaxed);
            }
        } else if full != 1 && LIFTED.swap(false, Ordering::Relaxed) {
            a.set_window_flags(FLAG_FULLSCREEN, 0);
        }
    }
    if full != 0 || was != full || light_changed {
        apply_system_ui_visibility(env, &a, [0, HIDE_NAVIGATION_FLAGS, IMMERSIVE_FLAGS][full as usize], was != full);
        if was != full {
            SETTLE_UNTIL.store(monotonic_ms() + 1000, Ordering::Relaxed);
            wake();
        }
        APPLIED_FULL.store(full, Ordering::Relaxed);
    }

    let edge = EDGE_TO_EDGE.load(Ordering::Relaxed) as i32;
    if APPLIED_EDGE.swap(edge, Ordering::Relaxed) != edge {
        apply_cutout_mode(env, &a, edge != 0);
    }

    crate::permissions::send_pending(env, &a);
}

// ---- keep awake -----------------------------------------------------------------------------------------------

static AWAKE_WANTED: AtomicBool = AtomicBool::new(false);
static AWAKE_ACTIVE: AtomicBool = AtomicBool::new(false);

/// FLAG_KEEP_SCREEN_ON on the activity's window, held only while asked for and in the
/// foreground: a screen that asked for it and is then backgrounded can never keep the
/// display from sleeping.
pub(crate) fn reapply_keep_awake(active: bool) {
    let want = AWAKE_WANTED.load(Ordering::Relaxed) && active;
    if AWAKE_ACTIVE.swap(want, Ordering::Relaxed) != want
        && let Some(a) = glue::activity()
    {
        a.set_window_flags(if want { FLAG_KEEP_SCREEN_ON } else { 0 }, if want { 0 } else { FLAG_KEEP_SCREEN_ON });
    }
}

pub(crate) fn want_keep_awake(on: bool, active: bool) {
    AWAKE_WANTED.store(on, Ordering::Relaxed);
    reapply_keep_awake(active);
}

pub fn keep_awake() -> bool {
    AWAKE_ACTIVE.load(Ordering::Relaxed)
}

/// A new activity's window has no flag yet.
pub(crate) fn forget_keep_awake() {
    AWAKE_ACTIVE.store(false, Ordering::Relaxed);
}
