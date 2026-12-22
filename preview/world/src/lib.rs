//! The preview's reload DLL (DECISIONS D68, D72; a shared object on Linux): the whole
//! world -- the runtime, the previewed app's screens, the panel -- behind a few
//! `extern "C"` calls the shell (preview/shell) makes. A hot reload stops this world, the shell loads the DLL
//! built again and starts the new world with what the old one handed over.
//!
//! The world lives in a thread-local, borrowed per call (D68's rule for the host's state):
//! a window message that arrives while a frame has it -- one the frame's own Win32 call
//! sent -- is not the world's, and goes to DefWindowProc.

#![cfg(any(windows, target_os = "linux", target_os = "macos"))]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_registry.rs"));
include!(concat!(env!("OUT_DIR"), "/preview_app.rs"));
// the app's own Rust modules (tools/preview.ps1 reads its main.rs)
include!(concat!(env!("OUT_DIR"), "/preview_rust.rs"));
// (crates there for what an app's Rust may call, used or not by the one previewed)
use {rdil_audio as _, rdil_bt as _, rdil_doc as _, rdil_notify as _, rdil_secret as _, rdil_sql as _, rdil_work as _};

mod bridge;
// (not `fonts`: an app may have a fonts.dil, whose module sits at this crate's root too)
#[path = "fonts.rs"]
mod preview_fonts;
mod inspect;
mod layout_editor;
mod options;
mod presets;
mod world;

#[cfg_attr(windows, path = "exports_windows.rs")]
#[cfg_attr(any(target_os = "linux", target_os = "macos"), path = "exports_linux.rs")]
mod exports;

use rdil_preview_abi::{Handover, NOTE_BUILD_FAILED, NOTE_BUILDING, NOTE_WATCH_ON, NOTE_WATCHING};
use std::cell::RefCell;
use world::World;

pub(crate) use exports::wake_shell;
#[cfg(windows)]
pub(crate) use exports::native_proc;

thread_local! {
    static WORLD: RefCell<Option<World>> = const { RefCell::new(None) };
}

fn with_world<R>(f: impl FnOnce(&mut World) -> R) -> Option<R> {
    WORLD.with(|cell| cell.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// See rdil_preview_abi::StopFn.
///
/// # Safety
/// `handover` is null or points at a Handover the shell owns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_stop(handover: *mut Handover) {
    let Some(wd) = WORLD.with(|cell| cell.borrow_mut().take()) else { return };
    let text = wd.stop();
    if !handover.is_null() {
        // SAFETY: the shell's Handover, alive for the call.
        unsafe { (*handover).set_text(&text) };
    }
    exports::stopped();
}

/// See rdil_preview_abi::NoteFn.
///
/// # Safety
/// `text` points at `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_note(kind: u32, text: *const u8, len: usize) {
    // SAFETY: the shell's bytes, alive for the call.
    let t = if text.is_null() { String::new() } else { String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(text, len) }).into_owned() };
    with_world(|wd| match kind {
        NOTE_BUILD_FAILED => {
            wd.building = false;
            wd.build_failed = true;
            wd.build_log = t;
        }
        NOTE_BUILDING => wd.building = true,
        NOTE_WATCHING => wd.watch_count = t.parse().unwrap_or(0),
        NOTE_WATCH_ON => wd.watching = t == "1",
        _ => {}
    });
}

/// See rdil_preview_abi::TakeRequestFn.
#[unsafe(no_mangle)]
pub extern "C" fn rdil_world_take_request() -> u32 {
    with_world(|wd| wd.take_requests()).unwrap_or(0)
}
