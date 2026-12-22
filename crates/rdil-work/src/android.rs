//! rdil-work on Android (DIL's dil_work_android.cpp): JobScheduler and DownloadManager
//! through dil.DilWork, which the app's BACKGROUND_WORK put in classes.dex, and the two
//! natives DilWorkService calls, registered by the app's JNI_OnLoad through
//! [`register_natives`].

use crate::download::{APP_BASE, DownloadState, DownloadStatus, SystemDownload};
use crate::{Request, Result};
use rdil_host_android::activity::{app_class, attach_headless, with_context};
use rdil_sys::android::jni::{Arg, Env, Native, NativeEnv, Ref, Val, take_thrown};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// DilWork, the env and the Context; None (said once) when the APK has none.
fn java<R>(f: impl FnOnce(Env, &dyn Ref, &dyn Ref) -> R) -> Option<R> {
    with_context(|env, ctx| {
        let Some(cls) = app_class(env, "dil.DilWork") else {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                rdil_core::log::error("dil.work", "dil.DilWork is not in the APK: build with the background_work feature (BACKGROUND_WORK)");
            }
            return None;
        };
        let r = f(env, ctx, &*cls);
        Some(r)
    })
    .flatten()
}

fn checked<T>(v: Option<T>) -> Option<T> {
    if take_thrown().is_some() {
        return None;
    }
    v
}

pub(crate) fn unavailable_reason() -> Option<&'static str> {
    match with_context(|env, _| app_class(env, "dil.DilWork").is_some()) {
        None => Some("no Java VM yet"),
        Some(false) => Some("the APK has no dil.DilWork (BACKGROUND_WORK)"),
        Some(true) => None,
    }
}

pub(crate) fn schedule(r: &Request, tag: &str) -> bool {
    let ok = java(|env, ctx, cls| {
        let (Some(t), Some(k), Some(d)) = (env.jstring(tag), env.jstring(&r.task), env.jstring(&r.data)) else { return false };
        if !r.content_uris.is_empty() {
            let Some(us) = env.strings(&r.content_uris) else { return false };
            return checked(env.s_boolean(
                cls,
                c"scheduleOnContent",
                c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;ZJJZZZ)Z",
                &[Val::L(ctx), Val::L(&t), Val::L(&k), Val::L(&d), Val::L(&us), Val::Z(r.content_descendants), Val::J(r.content_delay_ms), Val::J(r.content_max_delay_ms), Val::Z(r.network), Val::Z(r.unmetered), Val::Z(r.charging)],
            ))
            .unwrap_or(false);
        }
        checked(env.s_boolean(
            cls,
            c"schedule",
            c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JJZZZZZ)Z",
            &[Val::L(ctx), Val::L(&t), Val::L(&k), Val::L(&d), Val::J(r.delay_ms), Val::J(r.period_ms), Val::Z(r.network), Val::Z(r.unmetered), Val::Z(r.charging), Val::Z(r.idle), Val::Z(r.persisted)],
        ))
        .unwrap_or(false)
    })
    .unwrap_or(false);
    if ok {
        rdil_core::log::info("dil.work", &format!("scheduled '{}' as '{tag}'{}", r.task, if r.content_uris.is_empty() { "" } else { " on content changes" }));
    }
    ok
}

pub(crate) fn cancel(tag: &str) {
    java(|env, ctx, cls| {
        if let Some(t) = env.jstring(tag) {
            env.s_void(cls, c"cancel", c"(Landroid/content/Context;Ljava/lang/String;)V", &[Val::L(ctx), Val::L(&t)]);
        }
        let _ = take_thrown();
    });
}

pub(crate) fn scheduled(tag: &str) -> bool {
    java(|env, ctx, cls| {
        let Some(t) = env.jstring(tag) else { return false };
        checked(env.s_boolean(cls, c"pending", c"(Landroid/content/Context;Ljava/lang/String;)Z", &[Val::L(ctx), Val::L(&t)])).unwrap_or(false)
    })
    .unwrap_or(false)
}

pub(crate) fn system_download(d: &SystemDownload) -> i64 {
    let id = java(|env, ctx, cls| {
        let flat: Vec<String> = d.headers.iter().flat_map(|(k, v)| [k.clone(), v.clone()]).collect();
        let (Some(hs), Some(u), Some(p), Some(t), Some(k)) = (env.strings(&flat), env.jstring(&d.url), env.jstring(&d.path), env.jstring(&d.title), env.jstring(&d.on_done_task)) else { return 0 };
        checked(env.s_long(
            cls,
            c"systemDownload",
            c"(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;ZZLjava/lang/String;)J",
            &[Val::L(ctx), Val::L(&u), Val::L(&p), Val::L(&t), Val::L(&hs), Val::Z(d.unmetered_only), Val::Z(d.show_progress), Val::L(&k)],
        ))
        .unwrap_or(0)
    })
    .unwrap_or(0);
    // not ours to tell apart (never seen in practice: row ids)
    if id >= APP_BASE { 0 } else { id }
}

pub(crate) fn system_status(id: i64) -> DownloadStatus {
    let mut s = DownloadStatus { id, ..DownloadStatus::default() };
    java(|env, ctx, cls| {
        let a = checked(env.s_obj(cls, c"systemStatus", c"(Landroid/content/Context;J)[J", &[Val::L(ctx), Val::J(id)]));
        if let Some(v) = a.map(|a| env.read_longs(&a))
            && v.len() >= 4
        {
            const STATES: [DownloadState; 6] = [DownloadState::Unknown, DownloadState::Queued, DownloadState::Running, DownloadState::Paused, DownloadState::Done, DownloadState::Failed];
            s.state = usize::try_from(v[0]).ok().and_then(|i| STATES.get(i).copied()).unwrap_or(DownloadState::Unknown);
            s.received = v[1];
            s.total = if v[2] > 0 { v[2] } else { -1 };
            if s.state == DownloadState::Failed {
                s.error = format!("DownloadManager reason {}", v[3]);
            }
        }
        if let Some(p) = checked(env.s_obj(cls, c"systemPath", c"(Landroid/content/Context;J)Ljava/lang/String;", &[Val::L(ctx), Val::J(id)])) {
            s.path = env.text(&p);
        }
    });
    s
}

pub(crate) fn system_cancel(id: i64) {
    java(|env, ctx, cls| {
        env.s_void(cls, c"systemCancel", c"(Landroid/content/Context;J)V", &[Val::L(ctx), Val::J(id)]);
        let _ = take_thrown();
    });
}

// ---- the JobService's natives ----

/// The stop flags of the jobs running in this process, by job id (one id may be running
/// twice at once: stopped and started again before its run returned).
static STOPS: Mutex<Vec<(i32, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

extern "system" fn native_run(env: NativeEnv, _cls: Arg, ctx: Arg, job_id: i32, task: Arg, data: Arg) -> i32 {
    let env = env.env();
    attach_headless(env, &ctx);
    if crate::files_dir().is_empty() {
        crate::set_files_dir(&rdil_host_android::activity::files_dir());
    }
    let stop = Arc::new(AtomicBool::new(false));
    STOPS.lock().unwrap_or_else(|p| p.into_inner()).push((job_id, stop.clone()));
    let r = crate::run(&env.text(&task), &env.text(&data), Some(stop.clone()));
    STOPS.lock().unwrap_or_else(|p| p.into_inner()).retain(|s| !Arc::ptr_eq(&s.1, &stop));
    match r {
        Result::Retry => 1,
        Result::Failure => 2,
        _ => 0,
    }
}

extern "system" fn native_stop(_env: NativeEnv, _cls: Arg, job_id: i32) {
    for (_, s) in STOPS.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|s| s.0 == job_id) {
        s.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// JNI_OnLoad's: false when DilWorkService is not in this APK.
pub fn register_natives(env: Env) -> bool {
    let Some(cls) = env.class(c"dil/DilWorkService") else {
        let _ = take_thrown();
        return false;
    };
    let natives = [
        Native::new(c"nativeRun", c"(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;)I", native_run as extern "system" fn(_, _, _, _, _, _) -> i32),
        Native::new(c"nativeStop", c"(I)V", native_stop as extern "system" fn(_, _, _)),
    ];
    env.register(&cls, &natives)
}
