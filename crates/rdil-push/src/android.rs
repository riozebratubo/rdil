//! rdil-push on Android (DIL's dil_push_android.cpp): dil.DilFcm through JNI, taking the
//! token and the queued messages each time the activity comes to the front, and when
//! DilFcmService says something arrived (the native registered by the app's JNI_OnLoad).

use crate::{Message, deliver_message, deliver_token, parse_data};
use rdil_host_android::activity::{app_class, with_context};
use rdil_sys::android::jni::{Arg, Env, Native, NativeEnv, Ref, Val, take_thrown};
use rdil_ui::Cx;

fn fcm<R>(f: impl FnOnce(Env, &dyn Ref, &dyn Ref) -> R) -> Option<R> {
    with_context(|env, ctx| {
        let cls = app_class(env, "dil.DilFcm")?;
        let r = f(env, ctx, &*cls);
        let _ = take_thrown();
        Some(r)
    })
    .flatten()
}

pub(crate) fn available() -> bool {
    fcm(|_, _, _| ()).is_some()
}

/// The token and what DilFcmService queued: (id, from, title, body, data) fives.
fn take() {
    let (token, msgs) = fcm(|env, ctx, cls| {
        let token = env.s_obj(cls, c"token", c"(Landroid/content/Context;)Ljava/lang/String;", &[Val::L(ctx)]).map(|t| env.text(&t)).unwrap_or_default();
        let _ = take_thrown();
        let mut msgs = Vec::new();
        if let Some(a) = env.s_obj(cls, c"takeMessages", c"(Landroid/content/Context;)[Ljava/lang/String;", &[Val::L(ctx)]) {
            let n = env.array_len(&a);
            let mut i = 0;
            while i + 4 < n {
                let f: Vec<String> = (0..5).map(|k| env.element(&a, i + k).map(|s| env.text(&s)).unwrap_or_default()).collect();
                msgs.push(Message { id: f[0].clone(), from: f[1].clone(), title: f[2].clone(), body: f[3].clone(), data: parse_data(&f[4]) });
                i += 5;
            }
        }
        (token, msgs)
    })
    .unwrap_or_default();
    if !token.is_empty() {
        deliver_token(&token);
    }
    for m in msgs {
        deliver_message(m);
    }
}

fn take_on_resume(_cx: &mut Cx) {
    take();
}

pub(crate) fn call_topic(name: &std::ffi::CStr, topic: &str) {
    fcm(|env, _ctx, cls| {
        if let Some(t) = env.jstring(topic) {
            env.s_void(cls, name, c"(Ljava/lang/String;)V", &[Val::L(&t)]);
        }
    });
}

pub(crate) fn call_ctx(name: &std::ffi::CStr) {
    fcm(|env, ctx, cls| env.s_void(cls, name, c"(Landroid/content/Context;)V", &[Val::L(ctx)]));
}

pub(crate) fn start() {
    if !available() {
        rdil_core::log::error("dil.push", "dil.DilFcm is not in the APK: build with the push feature and PUSH_CONFIG (google-services.json)");
        return;
    }
    rdil_host_android::add_resume_hook(take_on_resume);
    call_ctx(c"requestToken");
    take();
}

extern "system" fn native_arrived(_env: NativeEnv, _cls: Arg) {
    // with the activity up, taken at once; otherwise at the next resume
    if rdil_sys::android::glue::activity().is_some() {
        take();
    }
}

/// JNI_OnLoad's: false when DilFcm is not in this APK.
pub fn register_natives(env: Env) -> bool {
    let Some(cls) = env.class(c"dil/DilFcm") else {
        let _ = take_thrown();
        return false;
    };
    env.register(&cls, &[Native::new(c"nativeArrived", c"()V", native_arrived as extern "system" fn(_, _))])
}
