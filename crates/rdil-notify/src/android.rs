//! rdil-notify on Android (DIL's dil_notify_android.cpp): dil.DilNotify, which the app's
//! NOTIFICATIONS put in the APK's classes.dex, through JNI. Taps are queued by the tap
//! trampoline (DilNotifyTap) and taken each time the activity comes to the front.

use crate::{Backend, Channel, Notification, Tap};
use rdil_host_android::activity::{app_class, sdk_version, with_context};
use rdil_sys::android::jni::{Env, Ref, Val, take_thrown};
use rdil_ui::Cx;
use std::sync::Arc;

/// DilNotify, the env and the Context to call it with; None when the APK has none.
fn java<R>(f: impl FnOnce(Env, &dyn Ref, &dyn Ref) -> R) -> Option<R> {
    with_context(|env, ctx| {
        let cls: Arc<_> = app_class(env, "dil.DilNotify")?;
        Some(f(env, ctx, &*cls))
    })
    .flatten()
}

/// A call's answer, or None when it threw (told to the log and cleared).
fn checked<T>(v: Option<T>) -> Option<T> {
    if take_thrown().is_some() {
        return None;
    }
    v
}

pub(crate) fn install(cx: &mut Cx) {
    let known = java(|_, _, _| ()).is_some();
    if !known {
        rdil_core::log::error("dil.notify", "dil.DilNotify is not in the APK: build with the notifications feature (NOTIFICATIONS)");
        return;
    }
    rdil_ui::screen::notify::set_backend(cx, Some(Box::new(Android)));
    rdil_host_android::add_resume_hook(take_taps);
    take_taps(cx); // the one that started the app
}

/// What the tap trampoline queued: (id, source, payload) triples.
fn take_taps(cx: &mut Cx) {
    let taps = java(|env, ctx, cls| {
        let a = env.s_obj(cls, c"takeTaps", c"(Landroid/content/Context;)[Ljava/lang/String;", &[Val::L(ctx)]);
        let a = checked(a)?;
        let n = env.array_len(&a);
        let mut out = Vec::new();
        let mut i = 0;
        while i + 2 < n {
            let get = |k: i32| env.element(&a, k).map(|o| env.text(&o)).unwrap_or_default();
            out.push(Tap { id: get(i).parse().unwrap_or(0), source: get(i + 1), payload: get(i + 2) });
            i += 3;
        }
        Some(out)
    })
    .flatten()
    .unwrap_or_default();
    for t in taps {
        rdil_ui::screen::notify::deliver(cx, t);
    }
}

struct Android;

impl Backend for Android {
    fn create_channel(&mut self, c: &Channel) {
        java(|env, ctx, cls| {
            let (Some(id), Some(n), Some(d)) = (env.jstring(&c.id), env.jstring(&c.name), env.jstring(&c.description)) else { return };
            env.s_void(cls, c"createChannel", c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I)V", &[Val::L(ctx), Val::L(&id), Val::L(&n), Val::L(&d), Val::I(c.importance as i32)]);
            let _ = take_thrown();
        });
    }

    fn show(&mut self, n: &Notification) -> i32 {
        java(|env, ctx, cls| {
            let (Some(ch), Some(t), Some(b), Some(p)) = (env.jstring(&n.channel), env.jstring(&n.title), env.jstring(&n.body), env.jstring(&n.payload)) else { return 0 };
            let id = env.s_int(
                cls,
                c"show",
                c"(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IIZZ)I",
                &[Val::L(ctx), Val::I(n.id), Val::L(&ch), Val::L(&t), Val::L(&b), Val::L(&p), Val::I(n.progress), Val::I(n.progress_max), Val::Z(n.ongoing), Val::Z(n.silent)],
            );
            checked(id).unwrap_or(0)
        })
        .unwrap_or(0)
    }

    fn schedule(&mut self, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32 {
        java(|env, ctx, cls| {
            let (Some(ch), Some(t), Some(b), Some(p)) = (env.jstring(&n.channel), env.jstring(&n.title), env.jstring(&n.body), env.jstring(&n.payload)) else { return 0 };
            let id = env.s_int(
                cls,
                c"schedule",
                c"(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZJJ)I",
                &[Val::L(ctx), Val::I(n.id), Val::L(&ch), Val::L(&t), Val::L(&b), Val::L(&p), Val::Z(n.silent), Val::J(at_unix_ms), Val::J(repeat_ms)],
            );
            checked(id).unwrap_or(0)
        })
        .unwrap_or(0)
    }

    fn cancel(&mut self, id: i32) {
        java(|env, ctx, cls| {
            env.s_void(cls, c"cancel", c"(Landroid/content/Context;I)V", &[Val::L(ctx), Val::I(id)]);
            let _ = take_thrown();
        });
    }

    fn cancel_all(&mut self) {
        java(|env, ctx, cls| {
            env.s_void(cls, c"cancelAll", c"(Landroid/content/Context;)V", &[Val::L(ctx)]);
            let _ = take_thrown();
        });
    }

    fn permitted(&self) -> bool {
        java(|env, ctx, cls| checked(env.s_boolean(cls, c"permitted", c"(Landroid/content/Context;)Z", &[Val::L(ctx)])).unwrap_or(false)).unwrap_or(false)
    }

    fn request_permission(&mut self) -> Option<&'static str> {
        // a runtime permission from Android 13 on; before, permitted() already answers
        (sdk_version() >= 33).then_some("android.permission.POST_NOTIFICATIONS")
    }

    fn can_schedule_exact(&self) -> bool {
        java(|env, ctx, cls| checked(env.s_boolean(cls, c"canScheduleExact", c"(Landroid/content/Context;)Z", &[Val::L(ctx)])).unwrap_or(false)).unwrap_or(false)
    }

    fn open_exact_alarm_settings(&mut self) {
        java(|env, ctx, cls| {
            env.s_void(cls, c"openExactAlarmSettings", c"(Landroid/content/Context;)V", &[Val::L(ctx)]);
            let _ = take_thrown();
        });
    }
}
