//! Audio focus on Android (DIL's dil_audio_focus_android.cpp): dil.DilAudioFocus, a dex of
//! its own in the library (build.rs), whose listener calls back here on the main thread;
//! each change is posted to the frame thread ([`crate::focus`]).

use crate::Usage;
use crate::focus::{self, Change};
use rdil_sys::android::glue::activity;
use rdil_sys::android::jni::{Arg, Env, Global, Native, NativeEnv, Val, take_thrown};
use std::sync::OnceLock;

static FOCUS_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/focus.dex"));

const REQUEST: &std::ffi::CStr = c"(Landroid/content/Context;I)Z";
const ABANDON: &std::ffi::CStr = c"(Landroid/content/Context;)V";

/// AudioManager's numbers into a Change.
fn change(n: i32) -> Option<Change> {
    Some(match n {
        1 => Change::Gained,
        -1 => Change::Lost,
        -2 => Change::LostTransient,
        -3 => Change::LostTransientCanDuck,
        _ => return None,
    })
}

extern "system" fn native_focus(_env: NativeEnv, _cls: Arg, n: i32) {
    if let Some(c) = change(n) {
        crate::post(move |_cx| focus::notify(c));
    }
}

fn load(env: Env) -> Option<Global> {
    if FOCUS_DEX.is_empty() {
        rdil_core::log::error("dil.audio", "no DilAudioFocus dex in this build (no JDK when it was built): focus is not asked for");
        return None;
    }
    let a = activity()?;
    let cls = env.dex_class(&a.object, a.sdk, FOCUS_DEX, "dil.DilAudioFocus", "dil_audio_focus.dex");
    let natives = [Native::new(c"nativeFocus", c"(I)V", native_focus as extern "system" fn(_, _, _))];
    let cls = cls.filter(|c| env.register(c, &natives) && env.has_static(c, c"request", REQUEST) && env.has_static(c, c"abandon", ABANDON));
    if cls.is_none() {
        rdil_core::log::error("dil.audio", "could not load dil.DilAudioFocus");
    }
    let _ = take_thrown();
    env.global(&cls?)
}

static CLASS: OnceLock<Option<Global>> = OnceLock::new();

/// Whether it was granted. With no way to ask, true: play on, as a desktop does.
pub(crate) fn request(usage: Usage) -> bool {
    let (Some(env), Some(a)) = (Env::here(), activity()) else { return true };
    let Some(cls) = CLASS.get_or_init(|| load(env)) else { return true };
    let ok = env.s_boolean(cls, c"request", REQUEST, &[Val::L(&a.object), Val::I(i32::from(usage == Usage::Alarm))]);
    take_thrown().is_some() || ok.unwrap_or(true)
}

pub(crate) fn abandon() {
    let (Some(env), Some(a), Some(Some(cls))) = (Env::here(), activity(), CLASS.get()) else { return };
    env.s_void(cls, c"abandon", ABANDON, &[Val::L(&a.object)]);
    let _ = take_thrown();
}
