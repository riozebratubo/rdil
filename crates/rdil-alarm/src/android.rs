//! rdil-alarm on Android (DIL's dil_alarm_android.cpp): dil.DilAlarm, which the app's
//! ALARMS put in classes.dex, and the two natives DilAlarmService calls, registered by the
//! app's JNI_OnLoad through [`register_natives`].

use crate::{Acted, Alarm, Fired};
use rdil_host_android::activity::{app_class, attach_headless, with_context};
use rdil_sys::android::jni::{Arg, Env, Native, NativeEnv, Ref, Val, take_thrown};

fn java<R>(f: impl FnOnce(Env, &dyn Ref, &dyn Ref) -> R) -> Option<R> {
    with_context(|env, ctx| {
        let cls = app_class(env, "dil.DilAlarm")?;
        Some(f(env, ctx, &*cls))
    })
    .flatten()
}

fn checked<T>(v: Option<T>) -> Option<T> {
    if take_thrown().is_some() {
        return None;
    }
    v
}

pub(crate) fn available() -> bool {
    let known = java(|_, _, _| ()).is_some();
    if !known && with_context(|_, _| ()).is_some() {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            rdil_core::log::error("dil.alarm", "dil.DilAlarm is not in the APK: build with the alarms feature (ALARMS)");
        }
    }
    known
}

pub(crate) fn set(a: &Alarm) -> bool {
    if a.id == 0 {
        rdil_core::log::error("dil.alarm", "set: an alarm needs an id other than 0");
        return false;
    }
    let ok = java(|env, ctx, cls| {
        let flat: Vec<String> = a.actions.iter().flat_map(|x| [x.id.clone(), x.label.clone()]).collect();
        let (Some(acts), Some(t), Some(b), Some(p), Some(k), Some(ch)) = (env.strings(&flat), env.jstring(&a.title), env.jstring(&a.body), env.jstring(&a.payload), env.jstring(&a.task), env.jstring(&a.channel)) else { return false };
        checked(env.s_boolean(
            cls,
            c"set",
            c"(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;J)Z",
            &[Val::L(ctx), Val::I(a.id), Val::L(&t), Val::L(&b), Val::L(&p), Val::L(&k), Val::L(&ch), Val::L(&acts), Val::J(a.at_unix_ms)],
        ))
        .unwrap_or(false)
    })
    .unwrap_or(false);
    if ok {
        rdil_core::log::info("dil.alarm", &format!("set alarm {} at {} ({})", a.id, a.at_unix_ms, a.payload));
    }
    ok
}

fn void_call(name: &std::ffi::CStr, sig: &std::ffi::CStr, arg: Option<Val<'_>>) {
    java(|env, ctx, cls| {
        let mut args = vec![Val::L(ctx)];
        if let Some(a) = arg {
            args.push(a);
        }
        env.s_void(cls, name, sig, &args);
        let _ = take_thrown();
    });
}

pub(crate) fn cancel(id: i32) {
    void_call(c"cancel", c"(Landroid/content/Context;I)V", Some(Val::I(id)));
}

pub(crate) fn cancel_all() {
    void_call(c"cancelAll", c"(Landroid/content/Context;)V", None);
}

pub(crate) fn can_use_full_screen() -> bool {
    java(|env, ctx, cls| checked(env.s_boolean(cls, c"canUseFullScreenIntent", c"(Landroid/content/Context;)Z", &[Val::L(ctx)])).unwrap_or(true)).unwrap_or(true)
}

pub(crate) fn open_full_screen_settings() {
    void_call(c"openFullScreenIntentSettings", c"(Landroid/content/Context;)V", None);
}

/// The context is the activity when there is one; DilAlarm.setLockScreenMode() does
/// nothing for any other.
pub(crate) fn show_over_lock_screen(on: bool) {
    void_call(c"setLockScreenMode", c"(Landroid/content/Context;Z)V", Some(Val::Z(on)));
}

pub(crate) fn dismiss_notification(id: i32) {
    void_call(c"dismissNotification", c"(Landroid/content/Context;I)V", Some(Val::I(id)));
}

// ---- DilAlarmService's natives ----

extern "system" fn native_fire(env: NativeEnv, _cls: Arg, ctx: Arg, id: i32, payload: Arg, task: Arg) -> i32 {
    let env = env.env();
    attach_headless(env, &ctx);
    if rdil_work::files_dir().is_empty() {
        rdil_work::set_files_dir(&rdil_host_android::activity::files_dir());
    }
    let f = Fired { id, payload: env.text(&payload) };
    crate::deliver_fired(f.clone());
    let task = env.text(&task);
    rdil_core::log::info("dil.alarm", &format!("alarm {id} fell due: task '{task}'"));
    let r = rdil_work::run(&task, &f.payload, None);
    rdil_core::log::info("dil.alarm", &format!("alarm {id}: task '{task}' over ({r:?})"));
    if r == rdil_work::Result::Failure { 2 } else { 0 }
}

extern "system" fn native_action(env: NativeEnv, _cls: Arg, id: i32, action: Arg, payload: Arg) {
    let env = env.env();
    let a = Acted { id, action: env.text(&action), payload: env.text(&payload) };
    rdil_core::log::info("dil.alarm", &format!("alarm {id}: action '{}'", a.action));
    crate::deliver_acted(a);
}

/// JNI_OnLoad's: false when DilAlarmService is not in this APK.
pub fn register_natives(env: Env) -> bool {
    let Some(cls) = env.class(c"dil/DilAlarmService") else {
        let _ = take_thrown();
        return false;
    };
    let natives = [
        Native::new(c"nativeFire", c"(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;)I", native_fire as extern "system" fn(_, _, _, _, _, _) -> i32),
        Native::new(c"nativeAction", c"(ILjava/lang/String;Ljava/lang/String;)V", native_action as extern "system" fn(_, _, _, _, _)),
    ];
    env.register(&cls, &natives)
}
