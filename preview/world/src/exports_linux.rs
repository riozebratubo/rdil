//! The world's calls on Linux and the Mac (rdil_preview_abi::linux, which both shells speak): the shell has the window, and
//! calls these on its one thread with the OpenGL context current.

use super::*;
use rdil_preview_abi::FRAME_GO_ON;
use rdil_preview_abi::linux as abi;
use std::sync::OnceLock;
use world::Step;

static HOST: OnceLock<&'static abi::Host> = OnceLock::new();

/// Posted work from another thread wakes the shell's loop.
pub(crate) fn wake_shell() {
    if let Some(h) = HOST.get() {
        // SAFETY: the shell's call, which any thread may make.
        unsafe { (h.wake)() };
    }
}

pub(crate) fn stopped() {}

/// See rdil_preview_abi::linux::StartFn.
///
/// # Safety
/// `host` lives as long as the shell; `info` is a live Info; `args` points at `args_len`
/// bytes; `handover` is null or a live Handover.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_start(host: *const abi::Host, info: *const abi::Info, args: *const u8, args_len: usize, handover: *const Handover) -> i32 {
    // SAFETY: the shell's table, which it keeps for as long as it runs.
    let host: &'static abi::Host = unsafe { &*host };
    let _ = HOST.set(host);
    // SAFETY: the shell's Info, alive for the call.
    let info = unsafe { *info };
    // SAFETY: the shell hands its arguments' bytes, alive for the call.
    let bytes = if args.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(args, args_len) } };
    let args: Vec<String> = bytes.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    // SAFETY: null, or the shell's Handover, alive for the call.
    let kept = if handover.is_null() { String::new() } else { unsafe { (*handover).text().to_string() } };
    // the system's languages and faces, as an app's host sets them
    #[cfg(target_os = "linux")]
    rdil_host_linux::fonts::use_system_fonts(16.0);
    #[cfg(target_os = "macos")]
    rdil_host_macos::fonts::use_system_fonts(16.0);
    match World::start(world::Window { host, info }, &args, &kept, DIL_REGISTRY, DIL_GLOBALS) {
        Ok(wd) => {
            WORLD.with(|cell| *cell.borrow_mut() = Some(wd));
            rdil_preview_abi::STARTED
        }
        Err(code) => code.max(0),
    }
}

/// See rdil_preview_abi::linux::PointerFn.
///
/// # Safety
/// `pointer` is a live Pointer whose changes are as many as it says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_pointer(pointer: *const abi::Pointer) {
    // SAFETY: the shell's struct, alive for the call.
    let p = unsafe { &*pointer };
    // SAFETY: the shell's changes, alive for the call.
    let changes = if p.changes.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(p.changes, p.count) } };
    with_world(|wd| wd.pointer(p.win, p.flags, (p.x, p.y), p.valid != 0, (p.wheel_x, p.wheel_y), changes));
}

/// See rdil_preview_abi::linux::EventFn.
///
/// # Safety
/// `event` is a live Event whose text is `len` bytes and whose items are `count`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_event(event: *const abi::Event) {
    // SAFETY: the shell's struct, alive for the call.
    let e = unsafe { &*event };
    // SAFETY: the shell's bytes, alive for the call.
    let text = if e.text.is_null() { String::new() } else { String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(e.text, e.len) }).into_owned() };
    // SAFETY: the shell's items and their bytes, alive for the call.
    let items: Vec<(String, Vec<u8>)> = if e.items.is_null() {
        Vec::new()
    } else {
        // SAFETY: as above.
        unsafe { std::slice::from_raw_parts(e.items, e.count) }
            .iter()
            // SAFETY: as above.
            .map(|i| unsafe { (String::from_utf8_lossy(std::slice::from_raw_parts(i.mime, i.mime_len)).into_owned(), std::slice::from_raw_parts(i.data, i.data_len).to_vec()) })
            .collect()
    };
    with_world(|wd| match e.kind {
        abi::EVENT_KEY => wd.key(e.win, e.down != 0, e.key, e.mods, &text, e.repeat != 0),
        abi::EVENT_MODIFIERS => wd.modifiers(e.mods),
        abi::EVENT_TOUCH => wd.touch(e),
        abi::EVENT_ACTIVE => wd.active(e.down != 0, e.repeat != 0),
        abi::EVENT_IME => wd.ime(e.down != 0, &text),
        abi::EVENT_IME_DELETE => wd.ime_delete(e.key.max(0) as usize, e.mods.max(0) as usize),
        abi::EVENT_DRAG_OVER => wd.drag_over(e.win, e.x, e.y, &text.lines().map(str::to_string).collect::<Vec<_>>()),
        abi::EVENT_DRAG_LEAVE => wd.drag_leave(),
        abi::EVENT_DROP => wd.dropped(e.win, e.x, e.y, &items),
        abi::EVENT_DRAG_ENDED => wd.drag_ended(e.down != 0, e.repeat != 0),
        _ => {}
    });
}

/// See rdil_preview_abi::linux::FrameFn.
///
/// # Safety
/// `info` is a live Info.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rdil_world_frame(info: *const abi::Info) -> i32 {
    // SAFETY: the shell's Info, alive for the call.
    let info = unsafe { *info };
    match with_world(|wd| {
        wd.window_is(info);
        wd.frame()
    }) {
        Some(Step::Exit(code)) => code,
        _ => FRAME_GO_ON,
    }
}
