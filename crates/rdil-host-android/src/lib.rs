//! rdil's Android host (DIL's dil_app_android.cpp, dil/support/dil_android.cpp and
//! dil/platform's Android half): NativeActivity with no Java source of the app's and no
//! classes.dex -> EGL + GLES 3 -> the screen, drawn only when something asks.
//!
//! An app's main is the same file as on the desktop (DECISIONS D68, D70): rdilc's glue
//! exports `ANativeActivity_onCreate`, which starts the frame thread here ([`on_create`]),
//! and the app's `main()` runs on it.
//!
//! The JNI, the NDK and EGL are rdil-sys's (`rdil_sys::android`): this crate has no unsafe
//! of its own.

#![cfg(target_os = "android")]

mod a11y_switch;
pub mod activity;
mod app;
pub mod clipboard;
pub mod config;
mod debug_wait;
mod diag;
mod fonts;
pub mod ime;
mod input;
pub mod inbound;
pub mod intents;
pub mod permissions;
pub mod pick;
pub mod platform;
mod surface;
#[cfg(feature = "system_toast")]
mod system_toast;
pub mod testing;

pub use app::{Application, add_resume_hook, quit, read_asset, request_frame_from_anywhere, start};
pub use rdil_sys::android::glue::on_create;
pub use rdil_sys::android::ndk::ANativeActivity;

pub(crate) fn logi(t: &str) {
    rdil_core::log::info("rdil", t);
}

pub(crate) fn loge(t: &str) {
    rdil_core::log::error("rdil", t);
}

/// The app's JNI_OnLoad (generated for an app whose Java calls into libmain.so: a
/// JobService, an FCM service, the alarm clock's service): the VM kept, and each module's
/// natives registered; a module whose class this APK lacks says so.
///
/// # Safety
/// `vm` is the process's Java VM, as JNI_OnLoad is given it.
pub unsafe fn jni_on_load(vm: *mut core::ffi::c_void, registers: &[(&str, fn(rdil_sys::android::jni::Env) -> bool)]) -> i32 {
    // SAFETY: the caller's VM.
    unsafe { rdil_sys::android::jni::set_vm(vm.cast()) };
    if let Some(env) = rdil_sys::android::jni::Env::here() {
        for (what, register) in registers {
            if !register(env) {
                rdil_core::log::error("dil", &format!("JNI_OnLoad: no {what} natives registered"));
            }
        }
    }
    0x0001_0006 // JNI_VERSION_1_6
}

