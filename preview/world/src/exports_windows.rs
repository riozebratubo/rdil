//! The world's calls on Windows: the shell's window and its messages.

use super::*;
use rdil_preview_abi::FRAME_GO_ON;
use rdil_sys::win::{self as w, Hwnd, Msg};
use world::Step;

/// Posted work from another thread wakes the shell's loop, which waits on its window's
/// messages.
static SHELL_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub(crate) fn wake_shell() {
    let h = SHELL_HWND.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        w::post_message(Hwnd(h), w::WM_NULL, 0, 0);
    }
}

pub(crate) fn stopped() {
    SHELL_HWND.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// A Window element's own window's procedure (the world's: the host's class, registered
/// by the world). A message that comes while a frame has the world goes to DefWindowProc.
pub(crate) fn native_proc(m: &mut Msg) -> w::Reply {
    WORLD.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map_or(w::Reply::Default, |wd| wd.native_message(m)),
        Err(_) => w::Reply::Default,
    })
}

/// See rdil_preview_abi::StartFn.
///
/// # Safety
/// `args` points at `args_len` bytes; `handover` is null or a live Handover.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_start(hwnd: isize, args: *const u8, args_len: usize, handover: *const Handover) -> i32 {
    // SAFETY: the shell hands its arguments' bytes, alive for the call.
    let bytes = if args.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(args, args_len) } };
    let args: Vec<String> = bytes.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    // SAFETY: null, or the shell's Handover, alive for the call.
    let kept = if handover.is_null() { String::new() } else { unsafe { (*handover).text().to_string() } };
    let h = Hwnd(hwnd);
    SHELL_HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
    match World::start(world::Window(h), &args, &kept, DIL_REGISTRY, DIL_GLOBALS) {
        Ok(wd) => {
            WORLD.with(|cell| *cell.borrow_mut() = Some(wd));
            rdil_preview_abi::STARTED
        }
        Err(code) => code.max(0),
    }
}

/// See rdil_preview_abi::MessageFn.
///
/// # Safety
/// `wp` and `lp` are what Windows gave the shell's window procedure for `msg`; `result`
/// points at an isize.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_message(hwnd: isize, msg: u32, wp: usize, lp: isize, result: *mut isize) -> i32 {
    // SAFETY: the shell's window procedure's own message, alive for this call.
    let m = unsafe { Msg::from_raw(Hwnd(hwnd), msg, wp, lp) };
    match with_world(|wd| wd.message(&m)).flatten() {
        Some(r) => {
            if !result.is_null() {
                // SAFETY: the shell's out slot.
                unsafe { *result = r };
            }
            1
        }
        None => 0,
    }
}

/// See rdil_preview_abi::FrameFn.
#[unsafe(no_mangle)]
pub extern "C" fn rdil_world_frame() -> i32 {
    match with_world(|wd| wd.frame()) {
        Some(Step::Exit(code)) => code,
        _ => FRAME_GO_ON,
    }
}
