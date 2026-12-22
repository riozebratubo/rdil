//! SystemToast.show() (DIL's dil_system_toast_android.cpp): android.widget.Toast, through
//! dil.DilSystemToast, carried in the library's dex with the `system_toast` feature.

use crate::activity::with_activity;
use crate::ime::INPUT_DEX;
use crate::loge;
use rdil_sys::android::jni::{Env, Global, Val, take_thrown};
use std::sync::OnceLock;

const SHOW: &std::ffi::CStr = c"(Landroid/content/Context;Ljava/lang/String;Z)V";

fn class(env: Env) -> Option<&'static Global> {
    static CLASS: OnceLock<Option<Global>> = OnceLock::new();
    CLASS
        .get_or_init(|| {
            if INPUT_DEX.is_empty() {
                return None; // no JDK at build time
            }
            let cls = with_activity(|env, a| env.dex_class(&a.object, a.sdk, INPUT_DEX, "dil.DilSystemToast", "dil_system_toast.dex")).flatten();
            let cls = cls.filter(|c| env.has_static(c, c"show", SHOW));
            if cls.is_none() {
                loge("no dil.DilSystemToast in the dex");
            }
            let _ = take_thrown();
            env.global(&cls?)
        })
        .as_ref()
}

/// False when the system's could not be shown: DIL's own is drawn.
pub(crate) fn show(text: &str, long: bool) -> bool {
    if text.is_empty() {
        return true; // nothing to say
    }
    with_activity(|env, a| {
        let cls = class(env)?;
        let s = env.jstring(text)?;
        let said = env.s_void(cls, c"show", SHOW, &[Val::L(&a.object), Val::L(&s), Val::Z(long)]);
        (take_thrown().is_none() && said).then_some(())
    })
    .flatten()
    .is_some()
}
