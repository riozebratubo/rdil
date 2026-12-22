//! The platform as a .dil reads it, on Android (DIL's dil/platform/dil_platform_android.cpp
//! and the hooks dil_android.cpp's attach() installs): what system this is, the battery,
//! vibration, and the runtime's requests of the host.

use crate::activity::{self, with_context};
use crate::{intents, permissions};
use rdil_sys::android::jni::{Env, Obj, Val};
use rdil_sys::android::ndk;
use rdil_sys::time::system_property;
use rdil_ui::Cx;
use rdil_ui::screen::{PlatformHost, SystemInfo};

// ---- what system ------------------------------------------------------------------------------

/// From the system properties, which is what android.os.Build reads its fields from: no
/// JNI, so it works with no activity as well.
pub fn system_info() -> SystemInfo {
    let p = |n| system_property(n).unwrap_or_default();
    let version = p("ro.build.version.release");
    let api_level = p("ro.build.version.sdk").parse().unwrap_or(0);
    let (host_name, machine) = ndk::host_and_machine().unwrap_or_default();
    // the device's processor: a 32-bit build on a 64-bit phone says armv8l
    let arch = match machine.as_str() {
        "aarch64" => "arm64",
        m if m.starts_with("armv8") => "arm64",
        m if m.starts_with("arm") => "arm",
        "i386" | "i486" | "i586" | "i686" => "i386",
        m => m,
    };
    SystemInfo {
        name: if version.is_empty() { "Android".into() } else { format!("Android {version}") },
        product_type: "android".into(),
        model: p("ro.product.model"),
        manufacturer: p("ro.product.manufacturer"),
        arch: arch.into(),
        api_level,
        host_name,
        machine_id: String::new(),
        version,
    }
}

pub use rdil_ui::screen::platform::Power;

/// The battery, as ACTION_BATTERY_CHANGED last said.
pub fn power() -> Power {
    with_context(|env, ctx| {
        let action = env.jstring("android.intent.action.BATTERY_CHANGED")?;
        let filter = env.new_object(&env.class(c"android/content/IntentFilter")?, c"(Ljava/lang/String;)V", &[Val::L(&action)])?;
        // registerReceiver(null, filter) hands back the sticky broadcast itself
        let i = env.obj(ctx, c"registerReceiver", c"(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;", &[Val::Null, Val::L(&filter)])?;
        let extra = |name: &str| env.jstring(name).and_then(|n| env.int(&i, c"getIntExtra", c"(Ljava/lang/String;I)I", &[Val::L(&n), Val::I(-1)])).unwrap_or(-1);
        let (plugged, level, scale) = (extra("plugged"), extra("level"), extra("scale"));
        (plugged >= 0).then_some(Power { known: true, plugged: plugged > 0, level: if level >= 0 && scale > 0 { level * 100 / scale } else { -1 } })
    })
    .flatten()
    .unwrap_or_default()
}

// ---- vibration -----------------------------------------------------------------------------------

/// The system Vibrator, when the device has a motor. Anything Java throws (no permission,
/// no service) is simply not felt: feedback is never worth a crash.
fn vibrator(env: Env, ctx: &dyn rdil_sys::android::jni::Ref) -> Option<Obj> {
    let name = env.jstring("vibrator")?;
    let v = env.obj(ctx, c"getSystemService", c"(Ljava/lang/String;)Ljava/lang/Object;", &[Val::L(&name)])?;
    (env.boolean(&v, c"hasVibrator", c"()Z", &[]) == Some(true)).then_some(v)
}

/// A pulse: VibrationEffect.createOneShot() where the API has it (26), else vibrate(long).
/// Tried rather than chosen by the SDK level, so one APK runs on both.
pub fn vibrate(ms: i32) {
    if ms <= 0 {
        return;
    }
    with_context(|env, ctx| {
        let v = vibrator(env, ctx)?;
        let new = || -> Option<()> {
            let cls = env.class(c"android/os/VibrationEffect")?;
            // -1 is DEFAULT_AMPLITUDE
            let e = env.s_obj(&cls, c"createOneShot", c"(JI)Landroid/os/VibrationEffect;", &[Val::J(ms as i64), Val::I(-1)])?;
            env.void(&v, c"vibrate", c"(Landroid/os/VibrationEffect;)V", &[Val::L(&e)]).then_some(())
        };
        new().or_else(|| env.void(&v, c"vibrate", c"(J)V", &[Val::J(ms as i64)]).then_some(()))
    });
}

/// A pattern (off, on, off, ...; from `repeat_from` again, or -1 once), with the alarm's
/// audio attributes: the buzz follows the alarm channel, so a silenced ringer or Do Not
/// Disturb keeps it.
pub fn vibrate_pattern(ms: &[i32], repeat_from: i32) {
    with_context(|env, ctx| {
        let v = vibrator(env, ctx)?;
        let arr = env.longs(&ms.iter().map(|m| *m as i64).collect::<Vec<_>>())?;
        let new = || -> Option<()> {
            if activity::sdk_version() < 26 {
                return None;
            }
            let cls = env.class(c"android/os/VibrationEffect")?;
            let e = env.s_obj(&cls, c"createWaveform", c"([JI)Landroid/os/VibrationEffect;", &[Val::L(&arr), Val::I(repeat_from)])?;
            let attrs = || -> Option<Obj> {
                const BUILDER: &std::ffi::CStr = c"(I)Landroid/media/AudioAttributes$Builder;";
                let b = env.new_object(&env.class(c"android/media/AudioAttributes$Builder")?, c"()V", &[])?;
                let b = env.obj(&b, c"setUsage", BUILDER, &[Val::I(4)])?; // USAGE_ALARM
                env.obj(&b, c"build", c"()Landroid/media/AudioAttributes;", &[])
            };
            let ok = match attrs() {
                Some(a) => env.void(&v, c"vibrate", c"(Landroid/os/VibrationEffect;Landroid/media/AudioAttributes;)V", &[Val::L(&e), Val::L(&a)]),
                None => env.void(&v, c"vibrate", c"(Landroid/os/VibrationEffect;)V", &[Val::L(&e)]),
            };
            ok.then_some(())
        };
        new().or_else(|| env.void(&v, c"vibrate", c"([JI)V", &[Val::L(&arr), Val::I(repeat_from)]).then_some(()))
    });
}

pub fn stop_vibration() {
    with_context(|env, ctx| vibrator(env, ctx).map(|v| env.void(&v, c"cancel", c"()V", &[])));
}

// ---- the runtime's host ----------------------------------------------------------------------------

struct Host;

impl PlatformHost for Host {
    fn set_full_screen(&mut self, on: bool) {
        activity::set_immersive(on);
    }
    fn set_keep_awake(&mut self, on: bool) {
        activity::want_keep_awake(on, crate::app::is_active());
    }
    fn set_edge_to_edge(&mut self, on: bool) {
        activity::set_edge_to_edge(on);
    }
    fn set_hide_navigation(&mut self, on: bool) {
        activity::set_hide_navigation(on);
    }
    fn vibrate(&mut self, ms: i32) {
        vibrate(ms);
    }
    fn vibrate_pattern(&mut self, ms: &[i32], repeat_from: i32) {
        vibrate_pattern(ms, repeat_from);
    }
    fn stop_vibration(&mut self) {
        stop_vibration();
    }
    fn has_permission(&self, name: &str) -> bool {
        permissions::has_permission(name)
    }
    fn request_permissions(&mut self, names: &[String]) {
        permissions::ask(names);
    }
    fn open_url(&mut self, url: &str) -> bool {
        intents::open_url(url)
    }

    #[cfg(feature = "system_toast")]
    fn system_toast(&mut self, text: &str, duration: i32) -> bool {
        crate::system_toast::show(text, duration == rdil_ui::toast::LONG)
    }
    fn share(&mut self, paths_under_files_dir: &[String], mime: &str, text: &str, title: &str) -> bool {
        intents::share_files(paths_under_files_dir, mime, text, title)
    }
}

pub(crate) fn install(cx: &mut Cx) {
    rdil_ui::screen::set_host(cx, Box::new(Host));
    rdil_ui::screen::clipboard::HOST.set(|| Box::new(crate::clipboard::Clipboard));
    rdil_ui::screen::platform::set_system_info(cx, system_info());
    rdil_ui::screen::platform::set_files_dir(cx, &activity::files_dir());
    rdil_ui::screen::platform::set_cache_dir(cx, &activity::cache_dir());
}
