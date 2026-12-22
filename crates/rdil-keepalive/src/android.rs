//! rdil-keepalive on Android (DIL's dil_keepalive_android.cpp): dil.DilKeepAlive and
//! dil.DilBackground through JNI, and the native the service calls when what it watches
//! changed, registered by the app's JNI_OnLoad through [`register_natives`].

use crate::Options;
use rdil_host_android::activity::{app_class, attach_headless, with_context};
use rdil_sys::android::jni::{Arg, Env, Native, NativeEnv, Ref, Val, take_thrown};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

fn class_call<R>(name: &'static str, f: impl FnOnce(Env, &dyn Ref, &dyn Ref) -> R) -> Option<R> {
    with_context(|env, ctx| {
        let cls = app_class(env, name)?;
        let r = f(env, ctx, &*cls);
        let _ = take_thrown();
        Some(r)
    })
    .flatten()
}

fn keep<R>(f: impl FnOnce(Env, &dyn Ref, &dyn Ref) -> R) -> Option<R> {
    let r = class_call("dil.DilKeepAlive", f);
    if r.is_none() && with_context(|_, _| ()).is_some() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            rdil_core::log::error("dil", "dil.DilKeepAlive is not in the APK: build with the keep_alive feature (KEEP_ALIVE)");
        }
    }
    r
}

pub fn available() -> bool {
    keep(|_, _, _| ()).is_some()
}

/// Starts it, or updates its options when it runs. False when unavailable or the system
/// refused (the app not in front on Android 12+).
pub fn start(o: &Options) -> bool {
    keep(|env, ctx, cls| {
        let (Some(us), Some(t), Some(d), Some(ti), Some(tx)) = (env.strings(&o.watch_uris), env.jstring(&o.task), env.jstring(&o.data), env.jstring(&o.title), env.jstring(&o.text)) else { return false };
        env.s_boolean(
            cls,
            c"start",
            c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;JZZ)Z",
            &[Val::L(ctx), Val::L(&t), Val::L(&d), Val::L(&ti), Val::L(&tx), Val::L(&us), Val::J(o.delay_ms), Val::Z(o.restart_on_boot), Val::Z(o.watch_network)],
        )
        .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Stops it, and keeps it stopped after a reboot.
pub fn stop() {
    keep(|env, ctx, cls| env.s_void(cls, c"stop", c"(Landroid/content/Context;)V", &[Val::L(ctx)]));
}

/// Whether it was started and not stopped (as last asked).
pub fn running() -> bool {
    keep(|env, ctx, cls| env.s_boolean(cls, c"enabled", c"(Landroid/content/Context;)Z", &[Val::L(ctx)]).unwrap_or(false)).unwrap_or(false)
}

/// The notification's lines, while it runs.
pub fn set_text(title: &str, text: &str) {
    keep(|env, ctx, cls| {
        if let (Some(a), Some(b)) = (env.jstring(title), env.jstring(text)) {
            env.s_void(cls, c"setText", c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V", &[Val::L(ctx), Val::L(&a), Val::L(&b)]);
        }
    });
}

fn background_bool(name: &'static std::ffi::CStr, fallback: bool) -> bool {
    class_call("dil.DilBackground", |env, ctx, cls| env.s_boolean(cls, name, c"(Landroid/content/Context;)Z", &[Val::L(ctx)]).unwrap_or(fallback)).unwrap_or(fallback)
}

/// Exempt from battery optimisation (always true before Android 6).
pub fn battery_exempt() -> bool {
    background_bool(c"batteryExempt", true)
}

/// The system's dialog (or its list); look at battery_exempt() again when the app comes
/// back to the front.
pub fn request_battery_exemption() -> bool {
    background_bool(c"requestBatteryExemption", false)
}

/// What this phone maker's own screen is called ("Autostart"), or "".
pub fn vendor_screen() -> String {
    class_call("dil.DilBackground", |env, ctx, cls| env.s_obj(cls, c"vendorScreen", c"(Landroid/content/Context;)Ljava/lang/String;", &[Val::L(ctx)]).map(|s| env.text(&s)).unwrap_or_default()).unwrap_or_default()
}

/// Opens that screen, else the app's own info page in Settings.
pub fn open_vendor_screen() -> bool {
    background_bool(c"openVendorScreen", false)
}

// ---- the service's native: what it watches changed ----

static BUSY: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);
static WHAT: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// The task, again while changes kept coming during a run.
fn run_loop() {
    loop {
        AGAIN.store(false, Ordering::SeqCst);
        let (task, data) = WHAT.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if !task.is_empty() {
            rdil_work::run(&task, &data, None);
        }
        if !AGAIN.load(Ordering::SeqCst) {
            break;
        }
    }
    BUSY.store(false, Ordering::SeqCst);
    if AGAIN.load(Ordering::SeqCst) && !BUSY.swap(true, Ordering::SeqCst) {
        std::thread::spawn(run_loop);
    }
}

extern "system" fn native_changed(env: NativeEnv, _cls: Arg, ctx: Arg, task: Arg, data: Arg) {
    let env = env.env();
    attach_headless(env, &ctx);
    if rdil_work::files_dir().is_empty() {
        rdil_work::set_files_dir(&rdil_host_android::activity::files_dir());
    }
    *WHAT.lock().unwrap_or_else(|p| p.into_inner()) = (env.text(&task), env.text(&data));
    AGAIN.store(true, Ordering::SeqCst);
    if !BUSY.swap(true, Ordering::SeqCst) {
        std::thread::spawn(run_loop);
    }
}

/// JNI_OnLoad's: false when DilKeepAlive is not in this APK.
pub fn register_natives(env: Env) -> bool {
    let Some(cls) = env.class(c"dil/DilKeepAlive") else {
        let _ = take_thrown();
        return false;
    };
    let natives = [Native::new(c"nativeChanged", c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V", native_changed as extern "system" fn(_, _, _, _, _))];
    env.register(&cls, &natives)
}
