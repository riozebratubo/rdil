//! What an AppBarWindow asks of the shell (DIL's dil_desktop_win32.cpp, its AppBarWindow
//! part): SHAppBarMessage, the work area, the top-level windows, WinEvent hooks, cloaking,
//! the shell's window, snapped windows, a window's accent policy.

use crate::win::{Hwnd, Rect};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::cell::RefCell;

type RawHwnd = *mut c_void;

pub const ABM_NEW: u32 = 0x0;
pub const ABM_REMOVE: u32 = 0x1;
pub const ABM_QUERYPOS: u32 = 0x2;
pub const ABM_SETPOS: u32 = 0x3;
pub const ABM_ACTIVATE: u32 = 0x6;
pub const ABM_WINDOWPOSCHANGED: u32 = 0x9;
pub const ABN_POSCHANGED: usize = 0x1;
pub const ABN_FULLSCREENAPP: usize = 0x2;
pub const ABE_LEFT: i32 = 0;
pub const ABE_TOP: i32 = 1;
pub const ABE_RIGHT: i32 = 2;
pub const ABE_BOTTOM: i32 = 3;
pub const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
pub const EVENT_OBJECT_DESTROY: u32 = 0x8001;
pub const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
pub const OBJID_WINDOW: i32 = 0;
pub const CHILDID_SELF: i32 = 0;
const WINEVENT_OUTOFCONTEXT: u32 = 0;
const SPI_SETWORKAREA: u32 = 0x002F;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_NOOWNERZORDER: u32 = 0x0200;
const SWP_ASYNCWINDOWPOS: u32 = 0x4000;
const DWMWA_CLOAKED: u32 = 14;

#[repr(C)]
struct AppBarData {
    size: u32,
    hwnd: RawHwnd,
    callback: u32,
    edge: u32,
    rc: Rect,
    lparam: isize,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHAppBarMessage(msg: u32, data: *mut AppBarData) -> usize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(f: unsafe extern "system" fn(RawHwnd, isize) -> i32, data: isize) -> i32;
    fn SetWinEventHook(min: u32, max: u32, module: *mut c_void, f: unsafe extern "system" fn(isize, u32, RawHwnd, i32, i32, u32, u32), pid: u32, tid: u32, flags: u32) -> isize;
    fn UnhookWinEvent(hook: isize) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> i32;
    fn SetWindowPos(h: RawHwnd, after: RawHwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetShellWindow() -> RawHwnd;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(h: RawHwnd, attr: u32, v: *mut c_void, n: u32) -> i32;
}

/// SHAppBarMessage with an APPBARDATA of the window, its callback message, its edge and a
/// rectangle; answers the call's result and the rectangle as the shell left it.
pub fn message(msg: u32, h: Hwnd, callback: u32, edge: i32, rc: Rect) -> (usize, Rect) {
    let mut d = AppBarData { size: core::mem::size_of::<AppBarData>() as u32, hwnd: h.0 as RawHwnd, callback, edge: edge as u32, rc, lparam: 0 };
    // SAFETY: an APPBARDATA of its own size.
    let r = unsafe { SHAppBarMessage(msg, &mut d) };
    (r, d.rc)
}

unsafe extern "system" fn add_window(h: RawHwnd, data: isize) -> i32 {
    // SAFETY: `data` is the Vec top_level_windows() lent for this enumeration.
    let out = unsafe { &mut *(data as *mut Vec<Hwnd>) };
    out.push(Hwnd(h as isize));
    1
}

/// Every top-level window, in the system's order.
pub fn top_level_windows() -> Vec<Hwnd> {
    let mut out: Vec<Hwnd> = Vec::new();
    // SAFETY: the callback writes only into `out`, which outlives the call.
    unsafe { EnumWindows(add_window, &mut out as *mut Vec<Hwnd> as isize) };
    out
}

/// A window moved without being activated, reordered or waited for (what refitting other
/// programs' windows to a new work area takes).
pub fn move_async(h: Hwnd, r: Rect) {
    // SAFETY: a plain call on another process's window.
    unsafe { SetWindowPos(h.0 as RawHwnd, null_mut(), r.left, r.top, r.width(), r.height(), SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
}

/// The work area set silently (no WM_SETTINGCHANGE broadcast).
pub fn set_work_area(r: Rect) {
    let mut r = r;
    // SAFETY: a RECT to read.
    unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, &mut r as *mut Rect as *mut c_void, 0) };
}

/// Whether the window is cloaked (on another virtual desktop, a suspended app's).
pub fn cloaked(h: Hwnd) -> bool {
    let mut v = 0u32;
    // SAFETY: a DWORD of the size said.
    unsafe { DwmGetWindowAttribute(h.0 as RawHwnd, DWMWA_CLOAKED, &mut v as *mut u32 as *mut c_void, 4) >= 0 && v != 0 }
}

pub fn shell_window() -> Hwnd {
    // SAFETY: a plain query.
    Hwnd(unsafe { GetShellWindow() } as isize)
}

/// IsWindowArranged (snapped), where user32 has it.
pub fn is_arranged(h: Hwnd) -> bool {
    type F = unsafe extern "system" fn(RawHwnd) -> i32;
    thread_local! {
        static P: Option<F> = {
            // SAFETY: IsWindowArranged's signature.
            crate::win32_proc("user32.dll", c"IsWindowArranged").map(|p| unsafe { core::mem::transmute::<*mut c_void, F>(p) })
        };
    }
    // SAFETY: a plain query on a window handle.
    P.with(|p| p.is_some_and(|f| unsafe { f(h.0 as RawHwnd) } != 0))
}

/// What the system draws behind a see-through window (user32's undocumented
/// SetWindowCompositionAttribute, WCA_ACCENT_POLICY): 0 none, 3 blur, 4 acrylic with
/// `color` (0xAABBGGRR). False where Windows refused or has none.
pub fn set_accent(h: Hwnd, state: i32, color: u32) -> bool {
    #[repr(C)]
    struct Policy {
        state: i32,
        flags: i32,
        color: u32,
        animation: i32,
    }
    #[repr(C)]
    struct Data {
        attribute: i32,
        data: *mut c_void,
        size: usize,
    }
    type F = unsafe extern "system" fn(RawHwnd, *mut Data) -> i32;
    thread_local! {
        static P: Option<F> = {
            // SAFETY: SetWindowCompositionAttribute's signature.
            crate::win32_proc("user32.dll", c"SetWindowCompositionAttribute").map(|p| unsafe { core::mem::transmute::<*mut c_void, F>(p) })
        };
    }
    let mut policy = Policy { state, flags: 0, color, animation: 0 };
    let mut data = Data { attribute: 19, data: &mut policy as *mut Policy as *mut c_void, size: core::mem::size_of::<Policy>() };
    // SAFETY: the structs live for the call, with their sizes said.
    P.with(|p| p.is_some_and(|f| unsafe { f(h.0 as RawHwnd, &mut data) } != 0))
}

/// A WinEvent hook's handler: (event, window, object, child).
pub type EventHandler = fn(u32, Hwnd, i32, i32);

thread_local! {
    static HOOKS: RefCell<Vec<(isize, EventHandler)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn on_event(hook: isize, event: u32, h: RawHwnd, obj: i32, child: i32, _thread: u32, _time: u32) {
    let f = HOOKS.with(|hs| hs.borrow().iter().find(|x| x.0 == hook).map(|x| x.1));
    if let Some(f) = f {
        f(event, Hwnd(h as isize), obj, child);
    }
}

/// An out-of-context WinEvent hook for events min..=max of process `pid` (0: every
/// process), delivered by this thread's message loop to `f`. 0 when refused.
pub fn hook_events(min: u32, max: u32, pid: u32, f: EventHandler) -> isize {
    // SAFETY: an out-of-context hook with this module's callback, which outlives it.
    let h = unsafe { SetWinEventHook(min, max, null_mut(), on_event, pid, 0, WINEVENT_OUTOFCONTEXT) };
    if h != 0 {
        HOOKS.with(|hs| hs.borrow_mut().push((h, f)));
    }
    h
}

pub fn unhook_events(hook: isize) {
    if hook == 0 {
        return;
    }
    // SAFETY: a hook this module made.
    unsafe { UnhookWinEvent(hook) };
    HOOKS.with(|hs| hs.borrow_mut().retain(|x| x.0 != hook));
}
