//! Win32 for rdil's Windows host (DIL's dil_desktop_win32.cpp, dil_app_win32.cpp,
//! dil_win32_theme.cpp): windows, their messages, input, DPI, monitors, DWM, the input
//! method, the registry and the shell -- only the calls the host makes, each behind a safe
//! function.
//!
//! **The window procedure.** A class is registered with a plain Rust function
//! ([`register_class`]); rdil-sys's own `extern "system"` procedure looks it up by the
//! window's class and hands it a [`Msg`]. A `Msg` is made only here, for the length of
//! one call, and never copied, so the accessors that read what a message's `lParam`
//! points at ([`Msg::min_max`], [`Msg::dpi_rect`], [`Msg::copy_data`], ...) read memory
//! the system lent for exactly that call. The handler answers a [`Reply`]; `Default` is
//! `DefWindowProcW`, called after the handler has returned, so whatever the handler
//! borrowed is let go first (DECISIONS D68: the host's state is borrowed per message and
//! released before DefWindowProc, so the modal size and move loops can draw).
#![allow(non_snake_case, clippy::upper_case_acronyms, clippy::too_many_arguments)]

use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::cell::{Cell, RefCell};

pub use crate::d3d11::Hwnd;

type RawHwnd = *mut c_void;
type Handle = *mut c_void;
type BOOL = i32;

// ---- strings ----------------------------------------------------------------------------

/// UTF-16 with a terminating NUL, for a W call.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// UTF-16 up to the first NUL (or the end), as UTF-8; unpaired halves become U+FFFD.
pub fn narrow(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

// ---- structs ----------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MinMaxInfo {
    pub reserved: Point,
    pub max_size: Point,
    pub max_position: Point,
    pub min_track: Point,
    pub max_track: Point,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowPos {
    pub hwnd: isize,
    pub insert_after: isize,
    pub x: i32,
    pub y: i32,
    pub cx: i32,
    pub cy: i32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Placement {
    pub length: u32,
    pub flags: u32,
    pub show_cmd: u32,
    pub min_position: Point,
    pub max_position: Point,
    pub normal: Rect,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MonitorInfoExW {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
    device: [u16; 32],
}

#[repr(C)]
struct WndClassExW {
    size: u32,
    style: u32,
    wnd_proc: unsafe extern "system" fn(RawHwnd, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu_name: *const u16,
    class_name: *const u16,
    icon_sm: Handle,
}

/// MSG (shared with sta.rs's loop).
#[repr(C)]
pub(crate) struct RawMsg {
    pub(crate) hwnd: RawHwnd,
    pub(crate) message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
    private: u32,
}

impl RawMsg {
    pub(crate) fn new() -> RawMsg {
        RawMsg { hwnd: core::ptr::null_mut(), message: 0, wparam: 0, lparam: 0, time: 0, pt: Point { x: 0, y: 0 }, private: 0 }
    }
}

#[repr(C)]
struct TrackMouseEventS {
    size: u32,
    flags: u32,
    hwnd: RawHwnd,
    hover_time: u32,
}

#[repr(C)]
struct PaintStruct {
    hdc: Handle,
    erase: BOOL,
    paint: Rect,
    restore: BOOL,
    inc_update: BOOL,
    reserved: [u8; 32],
}

#[repr(C)]
struct CopyDataStruct {
    data: usize,
    size: u32,
    ptr: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PointerInfoRaw {
    pointer_type: u32,
    pointer_id: u32,
    frame_id: u32,
    pointer_flags: u32,
    source_device: Handle,
    hwnd_target: RawHwnd,
    pixel_location: Point,
    himetric_location: Point,
    pixel_location_raw: Point,
    himetric_location_raw: Point,
    time: u32,
    history_count: u32,
    input_data: i32,
    key_states: u32,
    performance_count: u64,
    button_change_type: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PointerTouchInfoRaw {
    info: PointerInfoRaw,
    touch_flags: u32,
    touch_mask: u32,
    contact: Rect,
    contact_raw: Rect,
    orientation: u32,
    pressure: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PointerPenInfoRaw {
    info: PointerInfoRaw,
    pen_flags: u32,
    pen_mask: u32,
    pressure: u32,
    rotation: u32,
    tilt_x: i32,
    tilt_y: i32,
}

// dwmapi.h declares it under pshpack1.h: byte-packed.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct DwmTimingInfo {
    size: u32,
    rate_refresh: [u32; 2],
    qpc_refresh_period: u64,
    rate_compose: [u32; 2],
    qpc_vblank: u64,
    refresh: u64,
    dx_refresh: u32,
    qpc_compose: u64,
    frame: u64,
    dx_present: u32,
    refresh_frame: u64,
    frame_submitted: u64,
    dx_present_submitted: u32,
    frame_confirmed: u64,
    dx_present_confirmed: u32,
    refresh_confirmed: u64,
    dx_refresh_confirmed: u32,
    frames_late: u64,
    frames_outstanding: u32,
    frame_displayed: u64,
    qpc_frame_displayed: u64,
    refresh_frame_displayed: u64,
    frame_complete: u64,
    qpc_frame_complete: u64,
    frame_pending: u64,
    qpc_frame_pending: u64,
    frames_displayed: u64,
    frames_complete: u64,
    frames_pending: u64,
    frames_available: u64,
    frames_dropped: u64,
    frames_missed: u64,
    refresh_next_displayed: u64,
    refresh_next_presented: u64,
    refreshes_displayed: u64,
    refreshes_presented: u64,
    refresh_started: u64,
    pixels_received: u64,
    pixels_drawn: u64,
    buffers_empty: u64,
}

#[repr(C)]
struct CompositionForm {
    style: u32,
    pos: Point,
    area: Rect,
}

#[repr(C)]
struct CandidateForm {
    index: u32,
    style: u32,
    pos: Point,
    area: Rect,
}

// ---- constants, named as the headers name them --------------------------------------------

pub const WM_NULL: u32 = 0x0000;
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_MOVE: u32 = 0x0003;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_ENABLE: u32 = 0x000A;
pub const WM_SETTEXT: u32 = 0x000C;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SHOWWINDOW: u32 = 0x0018;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_ACTIVATEAPP: u32 = 0x001C;
pub const WM_TIMECHANGE: u32 = 0x001E;
pub const WM_CANCELMODE: u32 = 0x001F;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_MOUSEACTIVATE: u32 = 0x0021;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_WINDOWPOSCHANGING: u32 = 0x0046;
pub const WM_WINDOWPOSCHANGED: u32 = 0x0047;
pub const WM_COPYDATA: u32 = 0x004A;
pub const WM_GETOBJECT: u32 = 0x003D;
pub const WM_DISPLAYCHANGE: u32 = 0x007E;
pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_NCDESTROY: u32 = 0x0082;
pub const WM_NCCALCSIZE: u32 = 0x0083;
pub const WM_NCHITTEST: u32 = 0x0084;
pub const WM_NCACTIVATE: u32 = 0x0086;
pub const WM_NCLBUTTONDOWN: u32 = 0x00A1;
pub const WM_NCRBUTTONDOWN: u32 = 0x00A4;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_DEADCHAR: u32 = 0x0103;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_SYSCHAR: u32 = 0x0106;
pub const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
pub const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
pub const WM_IME_COMPOSITION: u32 = 0x010F;
pub const WM_SYSCOMMAND: u32 = 0x0112;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_XBUTTONUP: u32 = 0x020C;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const WM_ENTERMENULOOP: u32 = 0x0211;
pub const WM_EXITMENULOOP: u32 = 0x0212;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_ENTERSIZEMOVE: u32 = 0x0231;
pub const WM_EXITSIZEMOVE: u32 = 0x0232;
pub const WM_POINTERUPDATE: u32 = 0x0245;
pub const WM_POINTERDOWN: u32 = 0x0246;
pub const WM_POINTERUP: u32 = 0x0247;
pub const WM_POINTERENTER: u32 = 0x0249;
pub const WM_POINTERLEAVE: u32 = 0x024A;
pub const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
pub const WM_TOUCH: u32 = 0x0240;
pub const WM_GESTURE: u32 = 0x0119;
pub const WM_IME_SETCONTEXT: u32 = 0x0281;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_THEMECHANGED: u32 = 0x031A;
pub const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
pub const WM_APP: u32 = 0x8000;

pub const SIZE_RESTORED: usize = 0;
pub const SIZE_MINIMIZED: usize = 1;
pub const SIZE_MAXIMIZED: usize = 2;
pub const WA_INACTIVE: usize = 0;
pub const HTCLIENT: isize = 1;
pub const HTTRANSPARENT: isize = -1;
pub const SC_KEYMENU: usize = 0xF100;
pub const XBUTTON1: u16 = 1;
pub const MK_LBUTTON: usize = 0x0001;
pub const MK_RBUTTON: usize = 0x0002;
pub const MK_SHIFT: usize = 0x0004;
pub const MK_CONTROL: usize = 0x0008;
pub const MK_MBUTTON: usize = 0x0010;
pub const WHEEL_DELTA: f32 = 120.0;
pub const GCS_COMPSTR: isize = 0x0008;
pub const GCS_RESULTSTR: isize = 0x0800;
pub const ISC_SHOWUICOMPOSITIONWINDOW: isize = 0x8000_0000_u32 as i32 as isize;

pub const WS_OVERLAPPED: u32 = 0x0000_0000;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_MINIMIZE: u32 = 0x2000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_DISABLED: u32 = 0x0800_0000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_MAXIMIZE: u32 = 0x0100_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub const WS_OVERLAPPEDWINDOW: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
pub const WS_EX_LAYERED: u32 = 0x0008_0000;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
pub const WS_EX_NOREDIRECTIONBITMAP: u32 = 0x0020_0000;
pub const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;

pub const GWL_STYLE: i32 = -16;
pub const GWL_EXSTYLE: i32 = -20;
pub const GWLP_HWNDPARENT: i32 = -8;

pub const SW_HIDE: i32 = 0;
pub const SW_SHOWNORMAL: i32 = 1;
pub const SW_SHOWMINIMIZED: i32 = 2;
pub const SW_SHOWMAXIMIZED: i32 = 3;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const SW_SHOW: i32 = 5;
pub const SW_MINIMIZE: i32 = 6;
pub const SW_SHOWNA: i32 = 8;
pub const SW_RESTORE: i32 = 9;
pub const SW_SHOWDEFAULT: i32 = 10;

pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SWP_FRAMECHANGED: u32 = 0x0020;
pub const SWP_SHOWWINDOW: u32 = 0x0040;
pub const SWP_HIDEWINDOW: u32 = 0x0080;
pub const SWP_NOOWNERZORDER: u32 = 0x0200;
pub const HWND_TOP: isize = 0;
pub const HWND_BOTTOM: isize = 1;
pub const HWND_TOPMOST: isize = -1;
pub const HWND_NOTOPMOST: isize = -2;

pub const SM_CXMAXTRACK: i32 = 59;
pub const SM_CYMAXTRACK: i32 = 60;
pub const SM_CXDOUBLECLK: i32 = 36;
pub const SM_CYDOUBLECLK: i32 = 37;
pub const SM_SHUTTINGDOWN: i32 = 0x2000;

pub const VK_BACK: usize = 0x08;
pub const VK_TAB: usize = 0x09;
pub const VK_RETURN: usize = 0x0D;
pub const VK_SHIFT: usize = 0x10;
pub const VK_CONTROL: usize = 0x11;
pub const VK_MENU: usize = 0x12;
pub const VK_PAUSE: usize = 0x13;
pub const VK_CAPITAL: usize = 0x14;
pub const VK_ESCAPE: usize = 0x1B;
pub const VK_SPACE: usize = 0x20;
pub const VK_PRIOR: usize = 0x21;
pub const VK_NEXT: usize = 0x22;
pub const VK_END: usize = 0x23;
pub const VK_HOME: usize = 0x24;
pub const VK_LEFT: usize = 0x25;
pub const VK_UP: usize = 0x26;
pub const VK_RIGHT: usize = 0x27;
pub const VK_DOWN: usize = 0x28;
pub const VK_SNAPSHOT: usize = 0x2C;
pub const VK_INSERT: usize = 0x2D;
pub const VK_DELETE: usize = 0x2E;
pub const VK_LWIN: usize = 0x5B;
pub const VK_RWIN: usize = 0x5C;
pub const VK_APPS: usize = 0x5D;
pub const VK_NUMPAD0: usize = 0x60;
pub const VK_NUMPAD9: usize = 0x69;
pub const VK_MULTIPLY: usize = 0x6A;
pub const VK_ADD: usize = 0x6B;
pub const VK_SUBTRACT: usize = 0x6D;
pub const VK_DECIMAL: usize = 0x6E;
pub const VK_DIVIDE: usize = 0x6F;
pub const VK_F1: usize = 0x70;
pub const VK_F4: usize = 0x73;
pub const VK_F5: usize = 0x74;
pub const VK_F11: usize = 0x7A;
pub const VK_F12: usize = 0x7B;
pub const VK_F24: usize = 0x87;
pub const VK_NUMLOCK: usize = 0x90;
pub const VK_BROWSER_BACK: usize = 0xA6;
pub const VK_BROWSER_FORWARD: usize = 0xA7;
pub const VK_VOLUME_MUTE: usize = 0xAD;
pub const VK_VOLUME_DOWN: usize = 0xAE;
pub const VK_VOLUME_UP: usize = 0xAF;

pub const PT_POINTER: u32 = 1;
pub const PT_TOUCH: u32 = 2;
pub const PT_PEN: u32 = 3;
pub const PT_MOUSE: u32 = 4;
const POINTER_FLAG_INCONTACT: u32 = 0x0004;
const PEN_MASK_PRESSURE: u32 = 0x0001;
const TOUCH_MASK_PRESSURE: u32 = 0x0004;

const CS_OWNDC: u32 = 0x0020;
const CS_DBLCLKS: u32 = 0x0008;
const PM_REMOVE: u32 = 0x0001;
const PM_NOREMOVE: u32 = 0x0000;
const QS_ALLINPUT: u32 = 0x04FF;
const MWMO_INPUTAVAILABLE: u32 = 0x0004;
const TME_LEAVE: u32 = 0x0002;
const MONITOR_DEFAULTTONULL: u32 = 0;
const MONITOR_DEFAULTTONEAREST: u32 = 2;
const MONITORINFOF_PRIMARY: u32 = 1;
const SPI_GETWORKAREA: u32 = 0x0030;
pub const SPI_SETWORKAREA: usize = 0x002F;
const SPI_GETWHEELSCROLLLINES: u32 = 0x0068;
const LOGPIXELSX: i32 = 88;
const MAPVK_VK_TO_CHAR: u32 = 2;
const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const HKEY_CLASSES_ROOT: isize = 0x8000_0000_u32 as i32 as isize;
const RRF_RT_REG_DWORD: u32 = 0x0000_0018;
const RRF_RT_REG_SZ: u32 = 0x0000_0002;
const RRF_RT_REG_BINARY: u32 = 0x0000_0008;
const KEY_READ: u32 = 0x20019;
const KEY_WRITE: u32 = 0x20006;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const ERROR_SUCCESS: i32 = 0;
const ERROR_NO_MORE_ITEMS: i32 = 259;
const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
const IACE_DEFAULT: u32 = 0x0010;
const NI_COMPOSITIONSTR: u32 = 0x0015;
const CPS_CANCEL: u32 = 0x0004;
const CFS_POINT: u32 = 0x0002;
const CFS_EXCLUDE: u32 = 0x0080;
const SCS_SETSTR: u32 = 0x0009;
const MB_OK: u32 = 0;
const MB_ICONERROR: u32 = 0x10;
const MB_ICONINFORMATION: u32 = 0x40;
const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
const CP_UTF8: u32 = 65001;
const IMAGE_ICON: u32 = 1;
const LR_DEFAULTSIZE: u32 = 0x0040;
const LR_SHARED: u32 = 0x8000;
const GCW_ATOM: i32 = -32;
const GA_ROOT: u32 = 2;
const GA_ROOTOWNER: u32 = 3;
const INFINITE: u32 = 0xFFFF_FFFF;
const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;

// ---- the calls ----------------------------------------------------------------------------

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(wc: *const WndClassExW) -> u16;
    fn UnregisterClassW(class: *const u16, instance: Handle) -> BOOL;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: RawHwnd, menu: Handle, instance: Handle, param: *mut c_void) -> RawHwnd;
    fn DestroyWindow(h: RawHwnd) -> BOOL;
    fn DefWindowProcW(h: RawHwnd, m: u32, w: usize, l: isize) -> isize;
    fn ShowWindow(h: RawHwnd, cmd: i32) -> BOOL;
    fn UpdateWindow(h: RawHwnd) -> BOOL;
    fn IsWindow(h: RawHwnd) -> BOOL;
    fn IsWindowVisible(h: RawHwnd) -> BOOL;
    fn IsWindowEnabled(h: RawHwnd) -> BOOL;
    fn EnableWindow(h: RawHwnd, on: BOOL) -> BOOL;
    fn IsIconic(h: RawHwnd) -> BOOL;
    fn GetTopWindow(h: RawHwnd) -> RawHwnd;
    fn GetWindow(h: RawHwnd, cmd: u32) -> RawHwnd;
    fn IsZoomed(h: RawHwnd) -> BOOL;
    fn GetClientRect(h: RawHwnd, r: *mut Rect) -> BOOL;
    fn GetWindowRect(h: RawHwnd, r: *mut Rect) -> BOOL;
    fn SetWindowPos(h: RawHwnd, after: RawHwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> BOOL;
    fn GetWindowPlacement(h: RawHwnd, p: *mut Placement) -> BOOL;
    fn SetWindowPlacement(h: RawHwnd, p: *const Placement) -> BOOL;
    fn GetWindowLongPtrW(h: RawHwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(h: RawHwnd, index: i32, v: isize) -> isize;
    fn GetClassWord(h: RawHwnd, index: i32) -> u16;
    fn AdjustWindowRectEx(r: *mut Rect, style: u32, menu: BOOL, ex: u32) -> BOOL;
    fn GetDpiForWindow(h: RawHwnd) -> u32;
    fn SetProcessDpiAwarenessContext(ctx: Handle) -> BOOL;
    fn SetProcessDPIAware() -> BOOL;
    fn GetDC(h: RawHwnd) -> Handle;
    fn ReleaseDC(h: RawHwnd, dc: Handle) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> BOOL;
    fn GetSystemMetrics(index: i32) -> i32;
    fn MonitorFromWindow(h: RawHwnd, flags: u32) -> Handle;
    fn MonitorFromRect(r: *const Rect, flags: u32) -> Handle;
    fn MonitorFromPoint(p: Point, flags: u32) -> Handle;
    fn GetMonitorInfoW(m: Handle, mi: *mut MonitorInfoExW) -> BOOL;
    fn EnumDisplayMonitors(dc: Handle, clip: *const Rect, f: unsafe extern "system" fn(Handle, Handle, *mut Rect, isize) -> BOOL, data: isize) -> BOOL;
    fn PeekMessageW(m: *mut RawMsg, h: RawHwnd, min: u32, max: u32, remove: u32) -> BOOL;
    fn TranslateMessage(m: *const RawMsg) -> BOOL;
    fn DispatchMessageW(m: *const RawMsg) -> isize;
    fn MsgWaitForMultipleObjectsEx(n: u32, handles: *const Handle, ms: u32, wake: u32, flags: u32) -> u32;
    fn PostMessageW(h: RawHwnd, m: u32, w: usize, l: isize) -> BOOL;
    fn SendMessageW(h: RawHwnd, m: u32, w: usize, l: isize) -> isize;
    fn PostQuitMessage(code: i32);
    fn SetTimer(h: RawHwnd, id: usize, ms: u32, f: Handle) -> usize;
    fn KillTimer(h: RawHwnd, id: usize) -> BOOL;
    fn SetCapture(h: RawHwnd) -> RawHwnd;
    fn ReleaseCapture() -> BOOL;
    fn GetCapture() -> RawHwnd;
    fn TrackMouseEvent(t: *mut TrackMouseEventS) -> BOOL;
    fn GetKeyState(vk: i32) -> i16;
    fn MapVirtualKeyW(code: u32, map: u32) -> u32;
    fn GetMessageTime() -> i32;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn SetCursor(c: Handle) -> Handle;
    fn GetCursorPos(p: *mut Point) -> BOOL;
    fn WindowFromPoint(p: Point) -> RawHwnd;
    fn SetWindowsHookExW(id: i32, f: unsafe extern "system" fn(i32, usize, isize) -> isize, module: Handle, thread: u32) -> Handle;
    fn UnhookWindowsHookEx(hook: Handle) -> BOOL;
    fn CallNextHookEx(hook: Handle, code: i32, w: usize, l: isize) -> isize;
    fn ScreenToClient(h: RawHwnd, p: *mut Point) -> BOOL;
    fn ClientToScreen(h: RawHwnd, p: *mut Point) -> BOOL;
    fn SetWindowTextW(h: RawHwnd, text: *const u16) -> BOOL;
    fn BeginPaint(h: RawHwnd, ps: *mut PaintStruct) -> Handle;
    fn EndPaint(h: RawHwnd, ps: *const PaintStruct) -> BOOL;
    fn GetForegroundWindow() -> RawHwnd;
    fn SetForegroundWindow(h: RawHwnd) -> BOOL;
    fn AllowSetForegroundWindow(pid: u32) -> BOOL;
    fn GetWindowThreadProcessId(h: RawHwnd, pid: *mut u32) -> u32;
    fn GetPointerType(id: u32, t: *mut u32) -> BOOL;
    fn GetPointerInfo(id: u32, info: *mut PointerInfoRaw) -> BOOL;
    fn GetPointerPenInfo(id: u32, info: *mut PointerPenInfoRaw) -> BOOL;
    fn GetPointerTouchInfo(id: u32, info: *mut PointerTouchInfoRaw) -> BOOL;
    fn LoadImageW(instance: Handle, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> Handle;
    fn MessageBoxW(h: RawHwnd, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn FindWindowW(class: *const u16, name: *const u16) -> RawHwnd;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn GetAncestor(h: RawHwnd, flags: u32) -> RawHwnd;
    fn SetWindowRgn(h: RawHwnd, rgn: Handle, redraw: BOOL) -> i32;
    fn SetActiveWindow(h: RawHwnd) -> RawHwnd;
    fn GetActiveWindow() -> RawHwnd;
    fn GetFocus() -> RawHwnd;
    fn SetFocus(h: RawHwnd) -> RawHwnd;
    fn InvalidateRect(h: RawHwnd, r: *const Rect, erase: BOOL) -> BOOL;
    fn GetDoubleClickTime() -> u32;
    fn BringWindowToTop(h: RawHwnd) -> BOOL;
    fn FlashWindow(h: RawHwnd, invert: BOOL) -> BOOL;
    fn GetWindowTextW(h: RawHwnd, buf: *mut u16, n: i32) -> i32;
    fn GetClassNameW(h: RawHwnd, buf: *mut u16, n: i32) -> i32;
    fn EnumDisplayDevicesW(device: *const u16, i: u32, dd: *mut DisplayDevice, flags: u32) -> BOOL;
    fn EnumDisplaySettingsW(device: *const u16, mode: u32, dm: *mut DevModeW) -> BOOL;
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn GetQueueStatus(flags: u32) -> u32;
}

/// DEVMODEW, of which only the size is written and the display frequency read: 220
/// bytes, held as words so that its alignment is a DWORD's.
#[repr(C)]
struct DevModeW([u32; 55]);

/// dmSize: a WORD at byte 68, the low half of word 17 (dmDriverExtra, the high half, 0).
const DEVMODE_SIZE_WORD: usize = 17;
/// dmDisplayFrequency: a DWORD at byte 184.
const DEVMODE_FREQUENCY_WORD: usize = 46;
const ENUM_CURRENT_SETTINGS: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;
const VK_LBUTTON: i32 = 1;
const VK_RBUTTON: i32 = 2;
const VK_MBUTTON: i32 = 4;

#[repr(C)]
struct DisplayDevice {
    cb: u32,
    name: [u16; 32],
    string: [u16; 128],
    flags: u32,
    id: [u16; 128],
    key: [u16; 128],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetDeviceCaps(dc: Handle, index: i32) -> i32;
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> Handle;
    fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn CreateEventW(attrs: *mut c_void, manual: BOOL, initial: BOOL, name: *const u16) -> Handle;
    fn SetEvent(h: Handle) -> BOOL;
    fn CloseHandle(h: Handle) -> BOOL;
    fn CreateWaitableTimerExW(attrs: *mut c_void, name: *const u16, flags: u32, access: u32) -> Handle;
    fn SetWaitableTimer(h: Handle, due: *const i64, period: i32, f: *mut c_void, arg: *mut c_void, resume: BOOL) -> BOOL;
    fn CancelWaitableTimer(h: Handle) -> BOOL;
    fn QueryPerformanceCounter(c: *mut i64) -> BOOL;
    fn QueryPerformanceFrequency(f: *mut i64) -> BOOL;
    fn GetTickCount() -> u32;
    fn OutputDebugStringA(s: *const u8);
    fn AttachConsole(pid: u32) -> BOOL;
    fn AllocConsole() -> BOOL;
    fn GetStdHandle(which: u32) -> Handle;
    fn GetFileType(h: Handle) -> u32;
    fn GetConsoleMode(h: Handle, mode: *mut u32) -> BOOL;
    fn WriteFile(h: Handle, data: *const u8, n: u32, wrote: *mut u32, overlapped: *mut c_void) -> BOOL;
    fn WriteConsoleW(h: Handle, text: *const u16, n: u32, wrote: *mut u32, reserved: *mut c_void) -> BOOL;
    fn CreateFileW(name: *const u16, access: u32, share: u32, attrs: *mut c_void, how: u32, flags: u32, template: Handle) -> Handle;
    fn GetLocaleInfoEx(name: *const u16, kind: u32, data: *mut u16, n: i32) -> i32;
    fn SetThreadExecutionState(flags: u32) -> u32;
    fn FindResourceW(module: Handle, name: *const u16, kind: *const u16) -> Handle;
    fn LoadResource(module: Handle, res: Handle) -> Handle;
    fn LockResource(h: Handle) -> *const c_void;
    fn SizeofResource(module: Handle, res: Handle) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn GetModuleFileNameW(module: Handle, buf: *mut u16, n: u32) -> u32;
    fn GetUserPreferredUILanguages(flags: u32, count: *mut u32, buf: *mut u16, n: *mut u32) -> BOOL;
    fn WideCharToMultiByte(cp: u32, flags: u32, w: *const u16, wn: i32, out: *mut u8, on: i32, def: *const u8, used: *mut BOOL) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(h: RawHwnd, attr: u32, v: *const c_void, n: u32) -> i32;
    fn DwmGetWindowAttribute(h: RawHwnd, attr: u32, v: *mut c_void, n: u32) -> i32;
    fn DwmGetCompositionTimingInfo(h: RawHwnd, t: *mut DwmTimingInfo) -> i32;
    fn DwmGetColorizationColor(color: *mut u32, opaque: *mut BOOL) -> i32;
}

#[link(name = "imm32")]
unsafe extern "system" {
    fn ImmGetContext(h: RawHwnd) -> Handle;
    fn ImmReleaseContext(h: RawHwnd, ctx: Handle) -> BOOL;
    fn ImmAssociateContextEx(h: RawHwnd, ctx: Handle, flags: u32) -> BOOL;
    fn ImmGetCompositionStringW(ctx: Handle, what: u32, buf: *mut c_void, n: u32) -> i32;
    fn ImmSetCompositionWindow(ctx: Handle, f: *const CompositionForm) -> BOOL;
    fn ImmSetCandidateWindow(ctx: Handle, f: *const CandidateForm) -> BOOL;
    fn ImmNotifyIME(ctx: Handle, action: u32, index: u32, value: u32) -> BOOL;
    fn ImmSetOpenStatus(ctx: Handle, open: BOOL) -> BOOL;
    fn ImmSetCompositionStringW(ctx: Handle, index: u32, comp: *const c_void, n: u32, read: *const c_void, rn: u32) -> BOOL;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, n: *mut u32) -> i32;
    fn RegOpenKeyExW(key: isize, sub: *const u16, options: u32, sam: u32, out: *mut isize) -> i32;
    fn RegCreateKeyExW(key: isize, sub: *const u16, reserved: u32, class: *const u16, options: u32, sam: u32, sec: *const c_void, out: *mut isize, disp: *mut u32) -> i32;
    fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, kind: u32, data: *const u8, n: u32) -> i32;
    fn RegEnumValueW(key: isize, i: u32, name: *mut u16, nn: *mut u32, reserved: *mut u32, kind: *mut u32, data: *mut u8, dn: *mut u32) -> i32;
    fn RegEnumKeyExW(key: isize, i: u32, name: *mut u16, nn: *mut u32, reserved: *mut u32, class: *mut u16, cn: *mut u32, written: *mut u64) -> i32;
    fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
    fn RegDeleteValueW(key: isize, name: *const u16) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(h: RawHwnd, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
}

// ---- the window procedure ------------------------------------------------------------------

/// What a class's handler answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// this, to the system
    Value(isize),
    /// `DefWindowProcW` with the message as it came, called once the handler has returned
    Default,
    /// ...with this `lParam` in place of the message's
    DefaultWithLp(isize),
}

/// One message, lent to a class's handler for the length of the call. Made only by
/// rdil-sys's window procedure: its accessors read what the system lent with it.
pub struct Msg {
    hwnd: Hwnd,
    msg: u32,
    wp: usize,
    lp: isize,
}

impl Msg {
    /// A message a window procedure outside this crate was handed (the preview's shell
    /// passing its window's messages to the reload DLL).
    ///
    /// # Safety
    /// `wp` and `lp` must be what Windows gave that procedure for `msg`, and the result
    /// must not outlive the call: the accessors read structures `lp` points at.
    pub unsafe fn from_raw(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> Msg {
        Msg { hwnd, msg, wp, lp }
    }

    pub fn hwnd(&self) -> Hwnd {
        self.hwnd
    }
    pub fn msg(&self) -> u32 {
        self.msg
    }
    pub fn wp(&self) -> usize {
        self.wp
    }
    pub fn lp(&self) -> isize {
        self.lp
    }
    /// GET_X_LPARAM / GET_Y_LPARAM: the signed words of lParam.
    pub fn x(&self) -> i32 {
        (self.lp & 0xFFFF) as u16 as i16 as i32
    }
    pub fn y(&self) -> i32 {
        ((self.lp >> 16) & 0xFFFF) as u16 as i16 as i32
    }
    /// LOWORD / HIWORD of wParam.
    pub fn wp_lo(&self) -> u16 {
        (self.wp & 0xFFFF) as u16
    }
    pub fn wp_hi(&self) -> u16 {
        ((self.wp >> 16) & 0xFFFF) as u16
    }
    /// LOWORD / HIWORD of lParam.
    pub fn lp_lo(&self) -> u16 {
        (self.lp & 0xFFFF) as u16
    }
    pub fn lp_hi(&self) -> u16 {
        ((self.lp >> 16) & 0xFFFF) as u16
    }
    /// GET_WHEEL_DELTA_WPARAM
    pub fn wheel_delta(&self) -> i16 {
        self.wp_hi() as i16
    }

    /// WM_GETMINMAXINFO's struct.
    pub fn min_max(&mut self) -> Option<&mut MinMaxInfo> {
        if self.msg != WM_GETMINMAXINFO || self.lp == 0 {
            return None;
        }
        // SAFETY: for WM_GETMINMAXINFO lParam points at a MINMAXINFO the system owns for
        // the length of this call; `self` is borrowed for as long as the reference lives
        // and is never handed out beyond the call.
        Some(unsafe { &mut *(self.lp as *mut MinMaxInfo) })
    }

    /// WM_DPICHANGED's suggested rectangle.
    pub fn dpi_rect(&self) -> Option<Rect> {
        if self.msg != WM_DPICHANGED || self.lp == 0 {
            return None;
        }
        // SAFETY: for WM_DPICHANGED lParam points at a RECT valid for this call.
        Some(unsafe { *(self.lp as *const Rect) })
    }

    /// WM_WINDOWPOSCHANGING / WM_WINDOWPOSCHANGED's struct.
    pub fn window_pos(&mut self) -> Option<&mut WindowPos> {
        if (self.msg != WM_WINDOWPOSCHANGING && self.msg != WM_WINDOWPOSCHANGED) || self.lp == 0 {
            return None;
        }
        // SAFETY: for these two messages lParam points at a WINDOWPOS valid for the call.
        Some(unsafe { &mut *(self.lp as *mut WindowPos) })
    }

    /// WM_COPYDATA's number and bytes.
    pub fn copy_data(&self) -> Option<(usize, &[u8])> {
        if self.msg != WM_COPYDATA || self.lp == 0 {
            return None;
        }
        // SAFETY: for WM_COPYDATA lParam points at a COPYDATASTRUCT whose `ptr` holds
        // `size` bytes, both valid until the call returns.
        unsafe {
            let c = &*(self.lp as *const CopyDataStruct);
            let bytes = if c.ptr.is_null() || c.size == 0 { &[][..] } else { core::slice::from_raw_parts(c.ptr as *const u8, c.size as usize) };
            Some((c.data, bytes))
        }
    }

    /// WM_SETTINGCHANGE's area name, if it has one.
    pub fn setting_name(&self) -> Option<String> {
        if self.msg != WM_SETTINGCHANGE || self.lp == 0 {
            return None;
        }
        // SAFETY: for WM_SETTINGCHANGE a non-zero lParam is a NUL-terminated wide string
        // valid for the call; read up to its NUL (capped).
        unsafe {
            let p = self.lp as *const u16;
            let mut n = 0;
            while n < 512 && *p.add(n) != 0 {
                n += 1;
            }
            Some(String::from_utf16_lossy(core::slice::from_raw_parts(p, n)))
        }
    }

    /// WM_PAINT: BeginPaint and EndPaint, so the window is valid again.
    pub fn validate_paint(&self) {
        let mut ps: PaintStruct = PaintStruct { hdc: null_mut(), erase: 0, paint: Rect::default(), restore: 0, inc_update: 0, reserved: [0; 32] };
        // SAFETY: the window the message is for, and a PAINTSTRUCT of the right size.
        unsafe {
            BeginPaint(self.hwnd.raw(), &mut ps);
            EndPaint(self.hwnd.raw(), &ps);
        }
    }
}

/// DefWindowProcW for a message handled later than it came (queued while the host was
/// busy). Only messages whose parameters are plain values reach the system; any other is
/// answered 0 without it, since what its lParam pointed at is gone.
pub fn default_proc_value(h: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
    let plain = matches!(msg, WM_NULL | WM_SIZE | WM_MOVE | WM_ACTIVATE | WM_ACTIVATEAPP | WM_SETFOCUS | WM_KILLFOCUS | WM_CLOSE | WM_DISPLAYCHANGE | WM_TIMECHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED | WM_EXITSIZEMOVE | WM_MOUSELEAVE | WM_TIMER)
        || (msg == WM_SETTINGCHANGE && lp == 0);
    if !plain {
        return 0;
    }
    // SAFETY: one of the messages above, whose wParam and lParam are values.
    unsafe { DefWindowProcW(h.raw(), msg, wp, lp) }
}

/// A class's handler.
pub type Handler = fn(&mut Msg) -> Reply;

thread_local! {
    /// The handlers by class atom.
    static HANDLERS: RefCell<Vec<(u16, Handler)>> = const { RefCell::new(Vec::new()) };
}

impl Default for Hwnd {
    fn default() -> Hwnd {
        Hwnd::NULL
    }
}

impl Hwnd {
    fn raw(self) -> RawHwnd {
        self.0 as RawHwnd
    }
    fn of(h: RawHwnd) -> Hwnd {
        Hwnd(h as isize)
    }
    pub fn is_null(self) -> bool {
        self.0 == 0
    }
    pub const NULL: Hwnd = Hwnd(0);
}

unsafe extern "system" fn proc_(h: RawHwnd, m: u32, w: usize, l: isize) -> isize {
    // SAFETY: a window of a class registered here; GetClassWord reads its atom.
    let atom = unsafe { GetClassWord(h, GCW_ATOM) };
    let handler = HANDLERS.with(|hs| hs.borrow().iter().find(|(a, _)| *a == atom).map(|(_, f)| *f));
    let reply = match handler {
        Some(f) => {
            let mut msg = Msg { hwnd: Hwnd::of(h), msg: m, wp: w, lp: l };
            f(&mut msg)
        }
        None => Reply::Default,
    };
    match reply {
        Reply::Value(v) => v,
        // SAFETY: the default procedure, with the message as it came (or the lParam the
        // handler asked for: a flag word, never a pointer).
        Reply::Default => unsafe { DefWindowProcW(h, m, w, l) },
        // SAFETY: as above.
        Reply::DefaultWithLp(lp) => unsafe { DefWindowProcW(h, m, w, lp) },
    }
}

/// The class's look as it is registered.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClassOptions {
    /// the exe's icon resource 1 as the class's icon
    pub exe_icon: bool,
    /// CS_OWNDC (an OpenGL window's DC kept)
    pub own_dc: bool,
    pub double_clicks: bool,
}

/// Registers `name` with `handler` as its procedure. True when it is (or already was).
pub fn register_class(name: &str, handler: Handler, o: ClassOptions) -> bool {
    let class = wide(name);
    let idc_arrow = 32512usize as *const u16;
    // SAFETY: a WNDCLASSEXW of its own size, with a NUL-terminated name kept alive for the
    // call; the icon and cursor are shared system resources.
    let atom = unsafe {
        let instance = GetModuleHandleW(null());
        let icon = if o.exe_icon { LoadImageW(instance, core::ptr::without_provenance::<u16>(1), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED) } else { null_mut() };
        let wc = WndClassExW {
            size: core::mem::size_of::<WndClassExW>() as u32,
            style: (if o.own_dc { CS_OWNDC } else { 0 }) | (if o.double_clicks { CS_DBLCLKS } else { 0 }),
            wnd_proc: proc_,
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon,
            cursor: LoadCursorW(null_mut(), idc_arrow),
            background: null_mut(),
            menu_name: null(),
            class_name: class.as_ptr(),
            icon_sm: icon,
        };
        RegisterClassExW(&wc)
    };
    if atom == 0 {
        return false;
    }
    HANDLERS.with(|hs| {
        let mut hs = hs.borrow_mut();
        hs.retain(|(a, _)| *a != atom);
        hs.push((atom, handler));
    });
    true
}

pub fn unregister_class(name: &str) {
    let class = wide(name);
    // SAFETY: a NUL-terminated name.
    unsafe { UnregisterClassW(class.as_ptr(), GetModuleHandleW(null())) };
}

/// A window of a registered class. None when it could not be made.
pub fn create_window(ex: u32, class: &str, title: &str, style: u32, x: i32, y: i32, w: i32, h: i32, owner: Hwnd) -> Option<Hwnd> {
    let (c, t) = (wide(class), wide(title));
    // SAFETY: NUL-terminated names kept for the call; messages it sends during creation
    // reach the class's handler.
    let h = unsafe { CreateWindowExW(ex, c.as_ptr(), t.as_ptr(), style, x, y, w, h, owner.raw(), null_mut(), GetModuleHandleW(null()), null_mut()) };
    if h.is_null() { None } else { Some(Hwnd::of(h)) }
}

pub const CW_USEDEFAULT: i32 = 0x8000_0000_u32 as i32;

macro_rules! hwnd_bool {
    ($($(#[$d:meta])* $name:ident => $f:ident;)*) => {$(
        $(#[$d])*
        pub fn $name(h: Hwnd) -> bool {
            // SAFETY: a plain query on a window handle; a stale one answers false.
            unsafe { $f(h.raw()) != 0 }
        }
    )*};
}

hwnd_bool! {
    destroy_window => DestroyWindow;
    is_window => IsWindow;
    is_visible => IsWindowVisible;
    is_enabled => IsWindowEnabled;
    is_iconic => IsIconic;
    is_zoomed => IsZoomed;
    update_window => UpdateWindow;
    set_foreground => SetForegroundWindow;
    bring_to_top => BringWindowToTop;
}

pub fn show_window(h: Hwnd, cmd: i32) -> bool {
    // SAFETY: a plain call on a window handle.
    unsafe { ShowWindow(h.raw(), cmd) != 0 }
}

pub fn enable_window(h: Hwnd, on: bool) -> bool {
    // SAFETY: a plain call on a window handle.
    unsafe { EnableWindow(h.raw(), on as BOOL) != 0 }
}

pub fn client_rect(h: Hwnd) -> Option<Rect> {
    let mut r = Rect::default();
    // SAFETY: a RECT to write.
    (unsafe { GetClientRect(h.raw(), &mut r) } != 0).then_some(r)
}

pub fn window_rect(h: Hwnd) -> Option<Rect> {
    let mut r = Rect::default();
    // SAFETY: a RECT to write.
    (unsafe { GetWindowRect(h.raw(), &mut r) } != 0).then_some(r)
}

/// What the window's frame covers on screen, without the invisible resize borders (DWM).
pub fn visible_frame(h: Hwnd) -> Option<Rect> {
    let mut r = Rect::default();
    // SAFETY: a RECT of the size said.
    (unsafe { DwmGetWindowAttribute(h.raw(), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut Rect as *mut c_void, core::mem::size_of::<Rect>() as u32) } >= 0).then_some(r)
}

pub fn set_window_pos(h: Hwnd, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> bool {
    // SAFETY: a plain call; `after` is one of the HWND_* values or a window.
    unsafe { SetWindowPos(h.raw(), after as RawHwnd, x, y, cx, cy, flags) != 0 }
}

pub fn placement(h: Hwnd) -> Option<Placement> {
    let mut p = Placement { length: core::mem::size_of::<Placement>() as u32, ..Placement::default() };
    // SAFETY: a WINDOWPLACEMENT whose length is set.
    (unsafe { GetWindowPlacement(h.raw(), &mut p) } != 0).then_some(p)
}

pub fn set_placement(h: Hwnd, p: &Placement) -> bool {
    let mut q = *p;
    q.length = core::mem::size_of::<Placement>() as u32;
    // SAFETY: a WINDOWPLACEMENT whose length is set.
    unsafe { SetWindowPlacement(h.raw(), &q) != 0 }
}

pub fn style(h: Hwnd) -> u32 {
    // SAFETY: a plain query.
    unsafe { GetWindowLongPtrW(h.raw(), GWL_STYLE) as u32 }
}

pub fn ex_style(h: Hwnd) -> u32 {
    // SAFETY: a plain query.
    unsafe { GetWindowLongPtrW(h.raw(), GWL_EXSTYLE) as u32 }
}

pub fn set_style(h: Hwnd, v: u32) {
    // SAFETY: a style word.
    unsafe { SetWindowLongPtrW(h.raw(), GWL_STYLE, v as isize) };
}

pub fn set_ex_style(h: Hwnd, v: u32) {
    // SAFETY: an extended style word.
    unsafe { SetWindowLongPtrW(h.raw(), GWL_EXSTYLE, v as isize) };
}

/// GWLP_HWNDPARENT: the window's owner.
pub fn set_owner(h: Hwnd, owner: Hwnd) {
    // SAFETY: a window handle (or null) as the owner.
    unsafe { SetWindowLongPtrW(h.raw(), GWLP_HWNDPARENT, owner.0) };
}

pub fn owner_of(h: Hwnd) -> Hwnd {
    // SAFETY: a plain query.
    Hwnd(unsafe { GetWindowLongPtrW(h.raw(), GWLP_HWNDPARENT) })
}

pub fn root_owner(h: Hwnd) -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { GetAncestor(h.raw(), GA_ROOTOWNER) })
}

pub fn root_of(h: Hwnd) -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { GetAncestor(h.raw(), GA_ROOT) })
}

/// The outer rectangle of a window whose client area is `r`.
pub fn adjust_rect(r: Rect, style: u32, ex: u32) -> Rect {
    let mut r = r;
    // SAFETY: a RECT to adjust.
    unsafe { AdjustWindowRectEx(&mut r, style, 0, ex) };
    r
}

/// Per-monitor v2 where Windows has it, DPI-aware without it otherwise.
pub fn enable_dpi_awareness() {
    // SAFETY: DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 is the pseudo-handle -4.
    unsafe {
        if SetProcessDpiAwarenessContext(-4isize as Handle) == 0 {
            SetProcessDPIAware();
        }
    }
}

/// The window's DPI; the screen's with no window.
pub fn dpi_for_window(h: Hwnd) -> i32 {
    if !h.is_null() {
        // SAFETY: a plain query.
        let d = unsafe { GetDpiForWindow(h.raw()) };
        if d != 0 {
            return d as i32;
        }
    }
    // SAFETY: the screen's DC, released at once.
    let d = unsafe {
        let dc = GetDC(null_mut());
        let d = if dc.is_null() { 96 } else { GetDeviceCaps(dc, LOGPIXELSX) };
        if !dc.is_null() {
            ReleaseDC(null_mut(), dc);
        }
        d
    };
    if d > 0 { d } else { 96 }
}

pub fn work_area() -> Rect {
    let mut r = Rect { left: 0, top: 0, right: 1280, bottom: 800 };
    // SAFETY: a RECT to write.
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut Rect as *mut c_void, 0) };
    r
}

/// The desktop's top-level windows from the top of the z-order down.
pub fn top_level_windows() -> Vec<Hwnd> {
    const GW_HWNDNEXT: u32 = 2;
    let mut out = Vec::new();
    // SAFETY: plain queries walking the z-order.
    let mut h = unsafe { GetTopWindow(null_mut()) };
    while !h.is_null() {
        out.push(Hwnd::of(h));
        // SAFETY: as above.
        h = unsafe { GetWindow(h, GW_HWNDNEXT) };
    }
    out
}

/// SPI_GETCLIENTAREAANIMATION: Settings > Accessibility > Visual effects > "Animation
/// effects". Off is the system's reduce motion; on where it cannot be read.
pub fn client_area_animation() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on: BOOL = 1;
    // SAFETY: a BOOL to write.
    if unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut BOOL as *mut c_void, 0) } == 0 {
        return true;
    }
    on != 0
}

/// SPI_GETWHEELSCROLLLINES: lines a notch; -1 for "a screen at a time".
pub fn wheel_lines() -> f32 {
    let mut n: u32 = 3;
    // SAFETY: a UINT to write.
    if unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, &mut n as *mut u32 as *mut c_void, 0) } == 0 {
        return 3.0;
    }
    if n == u32::MAX { -1.0 } else { n as f32 }
}

pub fn system_metric(index: i32) -> i32 {
    // SAFETY: a plain query.
    unsafe { GetSystemMetrics(index) }
}

pub fn double_click_ms() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetDoubleClickTime() }
}

// ---- monitors ----

/// A monitor, as a value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    pub handle: isize,
    pub rect: Rect,
    pub work: Rect,
    pub primary: bool,
    /// "\\.\DISPLAY1"
    pub device: String,
}

fn monitor_info(m: Handle) -> Option<Monitor> {
    if m.is_null() {
        return None;
    }
    let mut mi = MonitorInfoExW { size: core::mem::size_of::<MonitorInfoExW>() as u32, monitor: Rect::default(), work: Rect::default(), flags: 0, device: [0; 32] };
    // SAFETY: a MONITORINFOEXW whose size is set.
    if unsafe { GetMonitorInfoW(m, &mut mi) } == 0 {
        return None;
    }
    Some(Monitor { handle: m as isize, rect: mi.monitor, work: mi.work, primary: mi.flags & MONITORINFOF_PRIMARY != 0, device: narrow(&mi.device) })
}

/// The monitor the window is on (the nearest).
pub fn monitor_of_window(h: Hwnd) -> Option<Monitor> {
    // SAFETY: a plain query.
    monitor_info(unsafe { MonitorFromWindow(h.raw(), MONITOR_DEFAULTTONEAREST) })
}

/// The monitor a rectangle is on; None when it is on none.
pub fn monitor_of_rect(r: Rect) -> Option<Monitor> {
    // SAFETY: a RECT to read.
    monitor_info(unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) })
}

pub fn monitor_of_point(x: i32, y: i32) -> Option<Monitor> {
    // SAFETY: a plain query.
    monitor_info(unsafe { MonitorFromPoint(Point { x, y }, MONITOR_DEFAULTTONEAREST) })
}

pub fn monitor_by_handle(handle: isize) -> Option<Monitor> {
    monitor_info(handle as Handle)
}

unsafe extern "system" fn add_monitor(m: Handle, _dc: Handle, _r: *mut Rect, data: isize) -> BOOL {
    // SAFETY: `data` is the Vec enum_monitors() lent for this enumeration.
    let out = unsafe { &mut *(data as *mut Vec<Monitor>) };
    if let Some(mi) = monitor_info(m) {
        out.push(mi);
    }
    1
}

/// Every monitor, in the system's order.
pub fn monitors() -> Vec<Monitor> {
    let mut out: Vec<Monitor> = Vec::new();
    // SAFETY: the callback writes only into `out`, which outlives the call.
    unsafe { EnumDisplayMonitors(null_mut(), null(), add_monitor, &mut out as *mut Vec<Monitor> as isize) };
    out
}

/// The handle of the monitor the window is on (the nearest), 0 for none: cheap, to tell
/// when a window has changed monitor.
pub fn monitor_handle_of_window(h: Hwnd) -> isize {
    // SAFETY: a plain query.
    (unsafe { MonitorFromWindow(h.raw(), MONITOR_DEFAULTTONEAREST) }) as isize
}

/// A monitor's refresh rate in Hz, as its current mode says (a whole number: 59 for
/// 59.94). `device` is [`Monitor::device`]. None when the mode cannot be read or says
/// "the hardware's default" (0 or 1).
pub fn monitor_refresh_hz(device: &str) -> Option<u32> {
    let name = wide(device);
    let mut dm = DevModeW([0; 55]);
    dm.0[DEVMODE_SIZE_WORD] = core::mem::size_of::<DevModeW>() as u32;
    // SAFETY: a NUL-terminated device name and a DEVMODEW whose size is set.
    if unsafe { EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) } == 0 {
        return None;
    }
    let hz = dm.0[DEVMODE_FREQUENCY_WORD];
    (hz > 1).then_some(hz)
}

/// A monitor's DPI (GetDpiForMonitor, from shcore, loaded here when first asked).
pub fn monitor_dpi(handle: isize) -> i32 {
    type GetDpi = unsafe extern "system" fn(Handle, u32, *mut u32, *mut u32) -> i32;
    thread_local! {
        static F: Option<GetDpi> = {
            let f = crate::win32_proc("shcore.dll", c"GetDpiForMonitor");
            // SAFETY: GetDpiForMonitor's signature.
            f.map(|p| unsafe { core::mem::transmute::<*mut c_void, GetDpi>(p) })
        };
    }
    let (mut x, mut y) = (96u32, 96u32);
    // SAFETY: MDT_EFFECTIVE_DPI (0) and two UINTs to write.
    let ok = F.with(|f| f.is_some_and(|f| unsafe { f(handle as Handle, 0, &mut x, &mut y) } >= 0));
    if ok && x > 0 { x as i32 } else { 96 }
}

// ---- the loop ----

/// An auto-reset event another thread may set: what wakes the loop.
pub struct Event(Handle);

// SAFETY: an event handle may be signalled and waited on from any thread.
unsafe impl Send for Event {}
// SAFETY: as above; SetEvent is thread-safe.
unsafe impl Sync for Event {}

impl Event {
    pub fn new() -> Option<Event> {
        // SAFETY: an unnamed auto-reset event.
        let h = unsafe { CreateEventW(null_mut(), 0, 0, null()) };
        if h.is_null() { None } else { Some(Event(h)) }
    }
    pub fn set(&self) {
        // SAFETY: the event this made.
        unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Sleeps until a message arrives, `event` is set, or `ms` pass (None: no limit).
pub fn wait_messages(event: Option<&Event>, ms: Option<u32>) {
    let handles = [event.map_or(null_mut(), |e| e.0)];
    let n = if event.is_some() { 1 } else { 0 };
    // SAFETY: zero or one live handle.
    unsafe { MsgWaitForMultipleObjectsEx(n, handles.as_ptr(), ms.unwrap_or(INFINITE), QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
}

/// As [`wait_messages`], with one more handle to wait on, which goes first: true when it
/// is what ended the wait (of several things ready at once the wait answers the first,
/// so an event set over and over cannot hide it). `first` is a live handle's value -- a
/// swap chain's frame wait (`d3d11::FrameWait::raw`).
pub fn wait_messages_first(first: isize, event: Option<&Event>, ms: Option<u32>) -> bool {
    let handles = [first as Handle, event.map_or(null_mut(), |e| e.0)];
    let n = if event.is_some() { 2 } else { 1 };
    // SAFETY: one or two live handles (the caller's word for the first).
    unsafe { MsgWaitForMultipleObjectsEx(n, handles.as_ptr(), ms.unwrap_or(INFINITE), QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_OBJECT_0 }
}

/// As [`wait_messages`] for a short sleep of `seconds`, kept by a timer finer than the
/// system's tick (a high-resolution waitable timer, Windows 10 1803; without one, the
/// plain wait). The wait's own timeout is in whole ticks of 15.6 ms, so "a refresh" (5.6 ms
/// at 180 Hz, 16.7 at 60) came out as one to three of them.
pub fn wait_messages_precise(event: Option<&Event>, seconds: f64) {
    const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 2;
    const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
    thread_local! {
        // SAFETY: an unnamed auto-reset timer of this thread's, kept for its life.
        static TIMER: isize = unsafe { CreateWaitableTimerExW(null_mut(), null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) } as isize;
    }
    let timer = TIMER.with(|t| *t) as Handle;
    let ms = (seconds * 1000.0).ceil().max(1.0) as u32;
    // (relative, in 100 ns)
    let due = -((seconds * 1e7) as i64).max(1);
    // SAFETY: the timer made above (when there is one), a due time that outlives the call.
    if timer.is_null() || unsafe { SetWaitableTimer(timer, &due, 0, null_mut(), null_mut(), 0) } == 0 {
        wait_messages(event, Some(ms));
        return;
    }
    let handles = [timer, event.map_or(null_mut(), |e| e.0)];
    let n = if event.is_some() { 2 } else { 1 };
    // SAFETY: one or two live handles; the timeout is the fallback should the timer not come.
    unsafe {
        MsgWaitForMultipleObjectsEx(n, handles.as_ptr(), ms + 16, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        CancelWaitableTimer(timer);
    }
}

/// Whether anything waits in the thread's message queue (input, a posted or sent message,
/// a timer due, a paint).
pub fn queue_has_messages() -> bool {
    // SAFETY: a plain query; the high word is what is in the queue now.
    (unsafe { GetQueueStatus(QS_ALLINPUT) }) >> 16 != 0
}

/// Whether no mouse button is held down, whatever window has the pointer.
pub fn mouse_buttons_up() -> bool {
    // SAFETY: plain queries.
    let (l, r, m) = unsafe { (GetAsyncKeyState(VK_LBUTTON), GetAsyncKeyState(VK_RBUTTON), GetAsyncKeyState(VK_MBUTTON)) };
    l >= 0 && r >= 0 && m >= 0
}

/// The system's timer tick made the fine one (1 ms) for this process, or given back
/// (timeBeginPeriod / timeEndPeriod, from winmm, loaded here when first asked). Each `true`
/// is to be matched by a `false`.
pub fn fine_timer_tick(on: bool) {
    type Period = unsafe extern "system" fn(u32) -> u32;
    thread_local! {
        static F: (Option<Period>, Option<Period>) = {
            let get = |name: &core::ffi::CStr| {
                // SAFETY: timeBeginPeriod's and timeEndPeriod's signature.
                crate::win32_proc("winmm.dll", name).map(|p| unsafe { core::mem::transmute::<*mut c_void, Period>(p) })
            };
            (get(c"timeBeginPeriod"), get(c"timeEndPeriod"))
        };
    }
    if let Some(f) = F.with(|f| if on { f.0 } else { f.1 }) {
        // SAFETY: a period of 1 ms, begun and ended in pairs by the caller.
        unsafe { f(1) };
    }
}

/// Takes the next waiting message of the thread and dispatches it (TranslateMessage too).
/// Answers None when none waits, `Some(Some(code))` for WM_QUIT, `Some(None)` otherwise.
pub fn pump_one() -> Option<Option<i32>> {
    let mut m = RawMsg { hwnd: null_mut(), message: 0, wparam: 0, lparam: 0, time: 0, pt: Point::default(), private: 0 };
    // SAFETY: a MSG to write; dispatched as it came.
    unsafe {
        if PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) == 0 {
            return None;
        }
        if m.message == WM_QUIT {
            return Some(Some(m.wparam as i32));
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    Some(None)
}

/// The WM_CHAR (or WM_SYSCHAR) waiting behind a key-down, without taking it: `(char, is
/// WM_CHAR)`.
pub fn peek_char(h: Hwnd) -> Option<(u16, bool)> {
    let mut m = RawMsg { hwnd: null_mut(), message: 0, wparam: 0, lparam: 0, time: 0, pt: Point::default(), private: 0 };
    // SAFETY: a MSG to write, nothing removed.
    unsafe {
        if PeekMessageW(&mut m, h.raw(), WM_CHAR, WM_CHAR, PM_NOREMOVE) != 0 {
            return Some((m.wparam as u16, true));
        }
        if PeekMessageW(&mut m, h.raw(), WM_SYSCHAR, WM_SYSCHAR, PM_NOREMOVE) != 0 {
            return Some((m.wparam as u16, false));
        }
    }
    None
}

pub fn post_message(h: Hwnd, msg: u32, wp: usize, lp: isize) -> bool {
    // SAFETY: a message whose parameters carry no pointers (rdil posts only such).
    unsafe { PostMessageW(h.raw(), msg, wp, lp) != 0 }
}

/// A message sent with no pointer in it.
pub fn send_message(h: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: as post_message.
    unsafe { SendMessageW(h.raw(), msg, wp, lp) }
}

/// WM_COPYDATA to another window: `data` with its number.
pub fn send_copy_data(to: Hwnd, from: Hwnd, number: usize, data: &[u8]) -> isize {
    let c = CopyDataStruct { data: number, size: data.len() as u32, ptr: data.as_ptr() as *const c_void };
    // SAFETY: the struct and its bytes live across the (synchronous) send.
    unsafe { SendMessageW(to.raw(), WM_COPYDATA, from.0 as usize, &c as *const CopyDataStruct as isize) }
}

/// WM_GETMINMAXINFO sent to a window, as the system would.
pub fn ask_min_max(h: Hwnd) -> MinMaxInfo {
    let mut mm = MinMaxInfo { max_track: Point { x: system_metric(SM_CXMAXTRACK), y: system_metric(SM_CYMAXTRACK) }, ..MinMaxInfo::default() };
    // SAFETY: the struct lives across the synchronous send.
    unsafe { SendMessageW(h.raw(), WM_GETMINMAXINFO, 0, &mut mm as *mut MinMaxInfo as isize) };
    mm
}

pub fn post_quit(code: i32) {
    // SAFETY: a plain call.
    unsafe { PostQuitMessage(code) };
}

pub fn set_timer(h: Hwnd, id: usize, ms: u32) {
    // SAFETY: a timer that posts WM_TIMER to the window.
    unsafe { SetTimer(h.raw(), id, ms, null_mut()) };
}

pub fn kill_timer(h: Hwnd, id: usize) {
    // SAFETY: a plain call.
    unsafe { KillTimer(h.raw(), id) };
}

// ---- the pointer and keys ----

pub fn set_capture(h: Hwnd) {
    // SAFETY: a plain call.
    unsafe { SetCapture(h.raw()) };
}

pub fn release_capture() {
    // SAFETY: a plain call.
    unsafe { ReleaseCapture() };
}

pub fn capture() -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { GetCapture() })
}

/// TrackMouseEvent(TME_LEAVE): WM_MOUSELEAVE when the pointer goes.
pub fn track_leave(h: Hwnd) -> bool {
    let mut t = TrackMouseEventS { size: core::mem::size_of::<TrackMouseEventS>() as u32, flags: TME_LEAVE, hwnd: h.raw(), hover_time: 0 };
    // SAFETY: a struct whose size is set.
    unsafe { TrackMouseEvent(&mut t) != 0 }
}

/// Whether a key is held (GetKeyState's high bit).
pub fn key_down(vk: usize) -> bool {
    // SAFETY: a plain query.
    (unsafe { GetKeyState(vk as i32) } as u16 & 0x8000) != 0
}

/// MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR).
pub fn vk_to_char(vk: usize) -> u32 {
    // SAFETY: a plain query.
    unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) }
}

pub fn message_time() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetMessageTime() as u32 }
}

pub fn tick_count() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetTickCount() }
}

/// Dil.CursorShape -> the system's cursor; set now.
pub fn set_cursor_shape(shape: i32) {
    let id: usize = match shape {
        1 => 32516,       // IDC_UPARROW
        2 => 32515,       // IDC_CROSS
        3 => 32514,       // IDC_WAIT
        4 => 32513,       // IDC_IBEAM
        5 | 11 => 32645,  // IDC_SIZENS
        6 | 12 => 32644,  // IDC_SIZEWE
        7 => 32643,       // IDC_SIZENESW
        8 => 32642,       // IDC_SIZENWSE
        9 | 17 | 18 => 32646, // IDC_SIZEALL
        10 => 0,          // BlankCursor
        13 => 32649,      // IDC_HAND
        14 => 32648,      // IDC_NO
        15 => 32651,      // IDC_HELP
        16 => 32650,      // IDC_APPSTARTING
        _ => 32512,       // IDC_ARROW
    };
    // SAFETY: a shared system cursor (or none).
    unsafe {
        let c = if id == 0 { null_mut() } else { LoadCursorW(null_mut(), id as *const u16) };
        SetCursor(c);
    }
}

pub fn cursor_pos() -> Option<Point> {
    let mut p = Point::default();
    // SAFETY: a POINT to write.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some(p)
}

pub fn window_from_point(p: Point) -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { WindowFromPoint(p) })
}

const WH_MOUSE_LL: i32 = 14;

/// A press hook: its handle, and what it tells.
type PressHook = (Handle, Option<fn(Point)>);

thread_local! {
    /// The press hook of this thread: it, and what it tells.
    static PRESSES: Cell<PressHook> = const { Cell::new((null_mut(), None)) };
}

unsafe extern "system" fn on_press(code: i32, wp: usize, lp: isize) -> isize {
    let down = matches!(wp as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN);
    // HC_ACTION
    if code == 0
        && down
        && let Some(f) = PRESSES.get().1
    {
        // SAFETY: for HC_ACTION lParam points at an MSLLHOOKSTRUCT, valid for the call,
        // whose first field is the pointer's place.
        f(unsafe { *(lp as *const Point) });
    }
    // SAFETY: the hook's own arguments handed on, as a hook must (the handle is ignored).
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

/// Every mouse press anywhere on the desktop told to `f` (screen px), on this thread, as it
/// pumps messages; None stops. `f` has to return at once: the press waits for it.
pub fn watch_presses(f: Option<fn(Point)>) {
    let hook = PRESSES.get().0;
    let hook = match (f, hook.is_null()) {
        // SAFETY: a low-level hook with this module's procedure, which outlives it.
        (Some(_), true) => unsafe { SetWindowsHookExW(WH_MOUSE_LL, on_press, GetModuleHandleW(null()), 0) },
        (None, false) => {
            // SAFETY: the hook this module set, on this thread.
            unsafe { UnhookWindowsHookEx(hook) };
            null_mut()
        }
        _ => hook,
    };
    PRESSES.set((hook, f));
}

/// Whether watch_presses is on, on this thread.
pub fn watching_presses() -> bool {
    !PRESSES.get().0.is_null()
}

pub fn screen_to_client(h: Hwnd, p: Point) -> Point {
    let mut q = p;
    // SAFETY: a POINT to convert.
    unsafe { ScreenToClient(h.raw(), &mut q) };
    q
}

pub fn client_to_screen(h: Hwnd, p: Point) -> Point {
    let mut q = p;
    // SAFETY: a POINT to convert.
    unsafe { ClientToScreen(h.raw(), &mut q) };
    q
}

/// A touch or pen contact, as GetPointer*Info has it.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerContact {
    /// PT_TOUCH, PT_PEN, PT_MOUSE...
    pub kind: u32,
    /// screen px
    pub x: i32,
    pub y: i32,
    pub in_contact: bool,
    /// 0..1; 1 when the digitiser says nothing
    pub pressure: f32,
}

/// The pointer's type alone (PT_*), or None.
pub fn pointer_type(id: u32) -> Option<u32> {
    let mut t = PT_POINTER;
    // SAFETY: a UINT to write.
    (unsafe { GetPointerType(id, &mut t) } != 0).then_some(t)
}

pub fn pointer_contact(id: u32) -> Option<PointerContact> {
    let kind = pointer_type(id)?;
    let mut info = PointerInfoRaw::default();
    // SAFETY: a POINTER_INFO to write.
    if unsafe { GetPointerInfo(id, &mut info) } == 0 {
        return None;
    }
    let mut pressure = 1.0f32;
    if kind == PT_PEN {
        let mut pen = PointerPenInfoRaw::default();
        // SAFETY: a POINTER_PEN_INFO to write.
        if unsafe { GetPointerPenInfo(id, &mut pen) } != 0 && pen.pen_mask & PEN_MASK_PRESSURE != 0 {
            pressure = pen.pressure as f32 / 1024.0;
        }
    } else if kind == PT_TOUCH {
        let mut touch = PointerTouchInfoRaw::default();
        // SAFETY: a POINTER_TOUCH_INFO to write.
        if unsafe { GetPointerTouchInfo(id, &mut touch) } != 0 && touch.touch_mask & TOUCH_MASK_PRESSURE != 0 && touch.pressure > 0 {
            pressure = touch.pressure as f32 / 1024.0;
        }
    }
    Some(PointerContact { kind, x: info.pixel_location.x, y: info.pixel_location.y, in_contact: info.pointer_flags & POINTER_FLAG_INCONTACT != 0, pressure: pressure.min(1.0) })
}

/// IS_POINTER_INCONTACT_WPARAM
pub fn pointer_in_contact_wp(wp: usize) -> bool {
    ((wp >> 16) as u32 & POINTER_FLAG_INCONTACT) != 0
}

// ---- titles, foreground, processes ----

pub fn set_window_text(h: Hwnd, text: &str) {
    let t = wide(text);
    // SAFETY: a NUL-terminated string kept for the call.
    unsafe { SetWindowTextW(h.raw(), t.as_ptr()) };
}

pub fn window_text(h: Hwnd) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: a buffer of the size said.
    let n = unsafe { GetWindowTextW(h.raw(), buf.as_mut_ptr(), buf.len() as i32) };
    narrow(&buf[..n.max(0) as usize])
}

pub fn class_name(h: Hwnd) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a buffer of the size said.
    let n = unsafe { GetClassNameW(h.raw(), buf.as_mut_ptr(), buf.len() as i32) };
    narrow(&buf[..n.max(0) as usize])
}

pub fn foreground() -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { GetForegroundWindow() })
}

pub fn active_window() -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { GetActiveWindow() })
}

pub fn set_active_window(h: Hwnd) {
    // SAFETY: a plain call.
    unsafe { SetActiveWindow(h.raw()) };
}

pub fn focus() -> Hwnd {
    // SAFETY: a plain query.
    Hwnd::of(unsafe { GetFocus() })
}

pub fn set_focus(h: Hwnd) {
    // SAFETY: a plain call.
    unsafe { SetFocus(h.raw()) };
}

pub fn allow_set_foreground_any() {
    // SAFETY: ASFW_ANY.
    unsafe { AllowSetForegroundWindow(u32::MAX) };
}

pub fn invalidate(h: Hwnd) {
    // SAFETY: the whole client area.
    unsafe { InvalidateRect(h.raw(), null(), 0) };
}

pub fn flash(h: Hwnd) {
    // SAFETY: a plain call.
    unsafe { FlashWindow(h.raw(), 1) };
}

/// The process that made the window.
pub fn window_process(h: Hwnd) -> u32 {
    let mut pid = 0u32;
    // SAFETY: a DWORD to write.
    unsafe { GetWindowThreadProcessId(h.raw(), &mut pid) };
    pid
}

pub fn current_process_id() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetCurrentProcessId() }
}

/// Whether the window is one of this process's.
pub fn own_window(h: Hwnd) -> bool {
    !h.is_null() && window_process(h) == current_process_id()
}

pub fn find_window(class: &str) -> Hwnd {
    let c = wide(class);
    // SAFETY: a NUL-terminated name.
    Hwnd::of(unsafe { FindWindowW(c.as_ptr(), null()) })
}

pub fn register_window_message(name: &str) -> u32 {
    let n = wide(name);
    // SAFETY: a NUL-terminated name.
    unsafe { RegisterWindowMessageW(n.as_ptr()) }
}

/// A window's shape: a rectangle with rounded corners of `radius` px (0: square), or
/// None for the whole window again.
pub fn set_window_region(h: Hwnd, r: Option<(Rect, i32)>) {
    // SAFETY: a region handed to the window, which owns it from then on.
    unsafe {
        let rgn = match r {
            None => null_mut(),
            Some((r, 0)) => CreateRectRgn(r.left, r.top, r.right, r.bottom),
            Some((r, rad)) => CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, rad * 2, rad * 2),
        };
        SetWindowRgn(h.raw(), rgn, 1);
    }
}

fn message_box(text: &str, caption: &str, icon: u32) {
    let (t, c) = (wide(text), wide(caption));
    // SAFETY: NUL-terminated strings.
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | icon) };
}

pub fn message_box_error(text: &str, caption: &str) {
    message_box(text, caption, MB_ICONERROR);
}

pub fn message_box_info(text: &str, caption: &str) {
    message_box(text, caption, MB_ICONINFORMATION);
}

// ---- DWM ----

/// DWMWA_USE_IMMERSIVE_DARK_MODE: 20 from Windows 10 20H1, 19 before it.
pub fn set_title_bar_dark(h: Hwnd, dark: bool) {
    if h.is_null() {
        return;
    }
    let on: BOOL = dark as BOOL;
    // SAFETY: a BOOL of the size said.
    unsafe {
        if DwmSetWindowAttribute(h.raw(), 20, &on as *const BOOL as *const c_void, 4) < 0 {
            DwmSetWindowAttribute(h.raw(), 19, &on as *const BOOL as *const c_void, 4);
        }
    }
}

/// A DWORD window attribute (corner preference, backdrop, border colour...).
pub fn set_dwm_attribute(h: Hwnd, attr: u32, v: u32) -> bool {
    // SAFETY: a DWORD of the size said.
    unsafe { DwmSetWindowAttribute(h.raw(), attr, &v as *const u32 as *const c_void, 4) >= 0 }
}

/// DWM's last vblank and its refresh period: `(seconds since that vblank, period)`.
pub fn composition_timing() -> Option<(f64, f64)> {
    let mut t = DwmTimingInfo { size: core::mem::size_of::<DwmTimingInfo>() as u32, ..DwmTimingInfo::default() };
    // SAFETY: a DWM_TIMING_INFO whose size is set.
    if unsafe { DwmGetCompositionTimingInfo(null_mut(), &mut t) } < 0 || t.qpc_vblank == 0 || { t.rate_refresh }[0] == 0 {
        return None;
    }
    let (f, q) = (qpc_frequency(), qpc());
    if f <= 0 {
        return None;
    }
    let (vblank, rate) = (t.qpc_vblank, t.rate_refresh);
    let age = (q - vblank as i64) as f64 / f as f64;
    Some((age, rate[1] as f64 / rate[0] as f64))
}

/// DwmGetColorizationColor, 0xAARRGGBB.
pub fn colorization_color() -> Option<u32> {
    let (mut c, mut o) = (0u32, 0);
    // SAFETY: two words to write.
    (unsafe { DwmGetColorizationColor(&mut c, &mut o) } >= 0).then_some(c)
}

// ---- time ----

pub fn qpc() -> i64 {
    let mut c = 0i64;
    // SAFETY: an i64 to write.
    unsafe { QueryPerformanceCounter(&mut c) };
    c
}

pub fn qpc_frequency() -> i64 {
    let mut f = 0i64;
    // SAFETY: an i64 to write.
    unsafe { QueryPerformanceFrequency(&mut f) };
    f
}

/// Seconds on the performance counter: the host's clock.
pub fn now_seconds() -> f64 {
    thread_local! {
        static FREQ: f64 = qpc_frequency() as f64;
    }
    qpc() as f64 / FREQ.with(|f| *f)
}

// ---- the input method ----

/// The window's input context, taken and released around `f`; None when it has none.
fn with_imc<R>(h: Hwnd, f: impl FnOnce(Handle) -> R) -> Option<R> {
    // SAFETY: the window's context, released after `f`.
    unsafe {
        let ctx = ImmGetContext(h.raw());
        if ctx.is_null() {
            return None;
        }
        let r = f(ctx);
        ImmReleaseContext(h.raw(), ctx);
        Some(r)
    }
}

/// Gives the window the default input context (`on`), or none.
pub fn ime_associate(h: Hwnd, on: bool) {
    // SAFETY: a plain call; null context with flags 0 takes it away.
    unsafe { ImmAssociateContextEx(h.raw(), null_mut(), if on { IACE_DEFAULT } else { 0 }) };
}

/// The composition's string (GCS_COMPSTR) or result (GCS_RESULTSTR).
pub fn ime_string(h: Hwnd, what: isize) -> Option<String> {
    with_imc(h, |ctx| {
        // SAFETY: asked for the size first, then a buffer of that size.
        unsafe {
            let bytes = ImmGetCompositionStringW(ctx, what as u32, null_mut(), 0);
            if bytes <= 0 {
                return String::new();
            }
            let mut w = vec![0u16; bytes as usize / 2];
            ImmGetCompositionStringW(ctx, what as u32, w.as_mut_ptr() as *mut c_void, bytes as u32);
            String::from_utf16_lossy(&w)
        }
    })
}

/// The composition dropped (focus going).
pub fn ime_cancel(h: Hwnd) {
    with_imc(h, |ctx| {
        // SAFETY: a plain call on the context.
        unsafe { ImmNotifyIME(ctx, NI_COMPOSITIONSTR, CPS_CANCEL, 0) };
    });
}

/// The composition window and the candidate list beside the caret at (x, y), `h` px tall.
pub fn ime_place(h: Hwnd, x: i32, y: i32, height: i32) {
    with_imc(h, |ctx| {
        let cf = CompositionForm { style: CFS_POINT, pos: Point { x, y }, area: Rect::default() };
        let cand = CandidateForm { index: 0, style: CFS_EXCLUDE, pos: Point { x, y }, area: Rect { left: x, top: y, right: x + 1, bottom: y + height } };
        // SAFETY: the structs live for the calls.
        unsafe {
            ImmSetCompositionWindow(ctx, &cf);
            ImmSetCandidateWindow(ctx, &cand);
        }
    });
}

/// What an input method does, through IMM32 itself (--ime-sim): the composition set to
/// `text`. False when refused or the window has no context.
pub fn ime_simulate(h: Hwnd, text: &str) -> Option<bool> {
    let w: Vec<u16> = text.encode_utf16().collect();
    with_imc(h, |ctx| {
        // SAFETY: the UTF-16 text and its length in bytes.
        unsafe {
            ImmSetOpenStatus(ctx, 1);
            ImmSetCompositionStringW(ctx, SCS_SETSTR, w.as_ptr() as *const c_void, (w.len() * 2) as u32, null(), 0) != 0
        }
    })
}

// ---- the registry ----

fn reg_root(machine: bool) -> isize {
    if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

/// A DWORD under HKEY_CURRENT_USER.
pub fn reg_dword(sub: &str, name: &str) -> Option<u32> {
    let (s, n) = (wide(sub), wide(name));
    let (mut kind, mut v, mut size) = (0u32, 0u32, 4u32);
    // SAFETY: a DWORD of the size said.
    (unsafe { RegGetValueW(HKEY_CURRENT_USER, s.as_ptr(), n.as_ptr(), RRF_RT_REG_DWORD, &mut kind, &mut v as *mut u32 as *mut c_void, &mut size) } == ERROR_SUCCESS).then_some(v)
}

/// A DWORD under HKEY_LOCAL_MACHINE.
pub fn reg_machine_dword(sub: &str, name: &str) -> Option<u32> {
    let (s, n) = (wide(sub), wide(name));
    let (mut kind, mut v, mut size) = (0u32, 0u32, 4u32);
    // SAFETY: a DWORD of the size said.
    (unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, s.as_ptr(), n.as_ptr(), RRF_RT_REG_DWORD, &mut kind, &mut v as *mut u32 as *mut c_void, &mut size) } == ERROR_SUCCESS).then_some(v)
}

/// A binary value under HKEY_CURRENT_USER, up to `max` bytes.
pub fn reg_binary(sub: &str, name: &str, max: usize) -> Option<Vec<u8>> {
    let (s, n) = (wide(sub), wide(name));
    let mut buf = vec![0u8; max];
    let (mut kind, mut size) = (0u32, max as u32);
    // SAFETY: a buffer of the size said.
    if unsafe { RegGetValueW(HKEY_CURRENT_USER, s.as_ptr(), n.as_ptr(), RRF_RT_REG_BINARY, &mut kind, buf.as_mut_ptr() as *mut c_void, &mut size) } != ERROR_SUCCESS {
        return None;
    }
    buf.truncate(size as usize);
    Some(buf)
}

/// A string value (HKCU or HKLM); None when absent.
pub fn reg_string(machine: bool, sub: &str, name: &str) -> Option<String> {
    let (s, n) = (wide(sub), wide(name));
    let mut buf = vec![0u16; 2048];
    let (mut kind, mut size) = (0u32, (buf.len() * 2) as u32);
    // SAFETY: a buffer of the size said; RRF_RT_REG_SZ terminates it.
    if unsafe { RegGetValueW(reg_root(machine), s.as_ptr(), if name.is_empty() { null() } else { n.as_ptr() }, RRF_RT_REG_SZ, &mut kind, buf.as_mut_ptr() as *mut c_void, &mut size) } != ERROR_SUCCESS {
        return None;
    }
    Some(narrow(&buf))
}

/// A string value under HKLM in the 64-bit view or the 32-bit one (WOW6432Node: where a
/// 32-bit program's installer wrote); None when absent.
pub fn reg_machine_string_view(sub: &str, name: &str, view32: bool) -> Option<String> {
    const RRF_SUBKEY_WOW6464KEY: u32 = 0x0001_0000;
    const RRF_SUBKEY_WOW6432KEY: u32 = 0x0002_0000;
    let (s, n) = (wide(sub), wide(name));
    let mut buf = vec![0u16; 2048];
    let (mut kind, mut size) = (0u32, (buf.len() * 2) as u32);
    let view = if view32 { RRF_SUBKEY_WOW6432KEY } else { RRF_SUBKEY_WOW6464KEY };
    // SAFETY: a buffer of the size said; RRF_RT_REG_SZ terminates it.
    if unsafe { RegGetValueW(reg_root(true), s.as_ptr(), if name.is_empty() { null() } else { n.as_ptr() }, RRF_RT_REG_SZ | view, &mut kind, buf.as_mut_ptr() as *mut c_void, &mut size) } != ERROR_SUCCESS {
        return None;
    }
    Some(narrow(&buf))
}

/// The system's own version (RtlGetVersion: GetVersionEx answers 6.2 to an app whose
/// manifest names no Windows 10): (major, minor, build, a workstation rather than a server).
pub fn os_version() -> Option<(u32, u32, u32, bool)> {
    #[repr(C)]
    struct OsVersionInfoEx {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
        sp_major: u16,
        sp_minor: u16,
        suite: u16,
        product_type: u8,
        reserved: u8,
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoEx) -> i32;
    }
    const VER_NT_WORKSTATION: u8 = 1;
    // SAFETY: an OSVERSIONINFOEXW of its own size, filled.
    unsafe {
        let mut v: OsVersionInfoEx = core::mem::zeroed();
        v.size = core::mem::size_of::<OsVersionInfoEx>() as u32;
        (RtlGetVersion(&mut v) == 0).then_some((v.major, v.minor, v.build, v.product_type == VER_NT_WORKSTATION))
    }
}

/// The machine's DNS host name ("" when it cannot be had).
pub fn computer_host_name() -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetComputerNameExW(kind: i32, buf: *mut u16, size: *mut u32) -> i32;
    }
    const COMPUTER_NAME_DNS_HOSTNAME: i32 = 1;
    let mut buf = [0u16; 256];
    let mut n = buf.len() as u32;
    // SAFETY: a buffer of the length said; the length written back excludes the NUL.
    if unsafe { GetComputerNameExW(COMPUTER_NAME_DNS_HOSTNAME, buf.as_mut_ptr(), &mut n) } == 0 {
        return String::new();
    }
    narrow(&buf[..n as usize])
}

/// The machine's own processor ("arm64", "x86_64", "i386"), not the one an x64 build is
/// emulated as on an ARM PC; None when the system cannot say (before Windows 10 1709).
pub fn native_arch() -> Option<&'static str> {
    type Wow64Process2 = unsafe extern "system" fn(Handle, *mut u16, *mut u16) -> i32;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
    }
    let kernel = wide("kernel32.dll");
    // SAFETY: kernel32's function looked up by name and, when there, called with two
    // out-parameters of the size it writes.
    unsafe {
        let module = GetModuleHandleW(kernel.as_ptr());
        if module.is_null() {
            return None;
        }
        let f = crate::win32::GetProcAddress(module as _, c"IsWow64Process2".as_ptr());
        if f.is_null() {
            return None;
        }
        let f: Wow64Process2 = core::mem::transmute(f);
        let (mut process, mut native) = (0u16, 0u16);
        if f(GetCurrentProcess(), &mut process, &mut native) == 0 {
            return None;
        }
        match native {
            0xAA64 => Some("arm64"),
            0x8664 => Some("x86_64"),
            0x014C => Some("i386"),
            _ => None,
        }
    }
}

/// Whether the key exists.
pub fn reg_key_exists(machine: bool, sub: &str) -> bool {
    let s = wide(sub);
    let mut k: isize = 0;
    // SAFETY: a key handle to write, closed at once.
    unsafe {
        if RegOpenKeyExW(reg_root(machine), s.as_ptr(), 0, KEY_READ, &mut k) != ERROR_SUCCESS {
            return false;
        }
        RegCloseKey(k);
    }
    true
}

/// A display device's (`\\.\DISPLAY1`) first monitor: (its device id -- with
/// `interface_name`, the interface path `\\?\DISPLAY#DEL4066#...` --, its description).
pub fn display_device(device: &str, interface_name: bool) -> Option<(String, String)> {
    let d = wide(device);
    let mut dd = DisplayDevice { cb: core::mem::size_of::<DisplayDevice>() as u32, name: [0; 32], string: [0; 128], flags: 0, id: [0; 128], key: [0; 128] };
    // SAFETY: a DISPLAY_DEVICEW whose size is set; EDD_GET_DEVICE_INTERFACE_NAME is 1.
    (unsafe { EnumDisplayDevicesW(d.as_ptr(), 0, &mut dd, interface_name as u32) } != 0).then(|| (narrow(&dd.id), narrow(&dd.string)))
}

/// A binary value of a key under HKEY_LOCAL_MACHINE (a monitor's EDID).
pub fn reg_binary_machine(sub: &str, name: &str) -> Option<Vec<u8>> {
    let (s, n) = (wide(sub), wide(name));
    let mut size = 0u32;
    // SAFETY: sized first, then a buffer of that size.
    unsafe {
        if RegGetValueW(HKEY_LOCAL_MACHINE, s.as_ptr(), n.as_ptr(), RRF_RT_REG_BINARY, null_mut(), null_mut(), &mut size) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if RegGetValueW(HKEY_LOCAL_MACHINE, s.as_ptr(), n.as_ptr(), RRF_RT_REG_BINARY, null_mut(), buf.as_mut_ptr() as *mut c_void, &mut size) != ERROR_SUCCESS {
            return None;
        }
        buf.truncate(size as usize);
        Some(buf)
    }
}

/// Every string value of a key: (name, data).
pub fn reg_strings(machine: bool, sub: &str) -> Vec<(String, String)> {
    let s = wide(sub);
    let mut out = Vec::new();
    let mut k: isize = 0;
    // SAFETY: buffers of the sizes said; the key is closed after.
    unsafe {
        if RegOpenKeyExW(reg_root(machine), s.as_ptr(), 0, KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 512];
            let mut data = [0u16; 1024];
            let (mut nn, mut dn, mut kind) = (512u32, (data.len() * 2) as u32, 0u32);
            let r = RegEnumValueW(k, i, name.as_mut_ptr(), &mut nn, null_mut(), &mut kind, data.as_mut_ptr() as *mut u8, &mut dn);
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r != ERROR_SUCCESS || (kind != REG_SZ && kind != REG_EXPAND_SZ) {
                continue;
            }
            let dl = ((dn / 2) as usize).min(data.len());
            out.push((narrow(&name[..nn as usize]), narrow(&data[..dl])));
        }
        RegCloseKey(k);
    }
    out
}

/// The names of a key's subkeys under HKEY_CURRENT_USER.
pub fn reg_subkeys(sub: &str) -> Vec<String> {
    let s = wide(sub);
    let mut out = Vec::new();
    let mut k: isize = 0;
    // SAFETY: a name buffer of the size said; the key is closed after.
    unsafe {
        if RegOpenKeyExW(reg_root(false), s.as_ptr(), 0, KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut nn = 256u32;
            let r = RegEnumKeyExW(k, i, name.as_mut_ptr(), &mut nn, null_mut(), null_mut(), null_mut(), null_mut());
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r == ERROR_SUCCESS {
                out.push(narrow(&name[..nn as usize]));
            }
        }
        RegCloseKey(k);
    }
    out
}

/// Writes a string value under HKEY_CURRENT_USER, making the key. `name` "" is the
/// key's default value.
pub fn reg_set_string(sub: &str, name: &str, value: &str) -> bool {
    let (s, n, v) = (wide(sub), wide(name), wide(value));
    let mut k: isize = 0;
    // SAFETY: the key made or opened, written, closed; the data is the NUL-terminated
    // UTF-16 with its length in bytes.
    unsafe {
        if RegCreateKeyExW(HKEY_CURRENT_USER, s.as_ptr(), 0, null(), 0, KEY_WRITE, null(), &mut k, null_mut()) != ERROR_SUCCESS {
            return false;
        }
        let r = RegSetValueExW(k, if name.is_empty() { null() } else { n.as_ptr() }, 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        RegCloseKey(k);
        r == ERROR_SUCCESS
    }
}

/// Writes a binary value under HKEY_CURRENT_USER, making the key.
pub fn reg_set_binary(sub: &str, name: &str, value: &[u8]) -> bool {
    let (s, n) = (wide(sub), wide(name));
    let mut k: isize = 0;
    // SAFETY: as reg_set_string; REG_BINARY is 3.
    unsafe {
        if RegCreateKeyExW(HKEY_CURRENT_USER, s.as_ptr(), 0, null(), 0, KEY_WRITE, null(), &mut k, null_mut()) != ERROR_SUCCESS {
            return false;
        }
        let r = RegSetValueExW(k, n.as_ptr(), 0, 3, value.as_ptr(), value.len() as u32);
        RegCloseKey(k);
        r == ERROR_SUCCESS
    }
}

pub fn reg_set_dword(sub: &str, name: &str, value: u32) -> bool {
    let (s, n) = (wide(sub), wide(name));
    let mut k: isize = 0;
    // SAFETY: as reg_set_string, with a DWORD.
    unsafe {
        if RegCreateKeyExW(HKEY_CURRENT_USER, s.as_ptr(), 0, null(), 0, KEY_WRITE, null(), &mut k, null_mut()) != ERROR_SUCCESS {
            return false;
        }
        let r = RegSetValueExW(k, n.as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4);
        RegCloseKey(k);
        r == ERROR_SUCCESS
    }
}

/// Deletes a key under HKEY_CURRENT_USER with everything under it.
pub fn reg_delete_tree(sub: &str) -> bool {
    let s = wide(sub);
    // SAFETY: a NUL-terminated path.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, s.as_ptr()) == ERROR_SUCCESS }
}

/// Deletes one value under HKEY_CURRENT_USER.
pub fn reg_delete_value(sub: &str, name: &str) -> bool {
    let (s, n) = (wide(sub), wide(name));
    let mut k: isize = 0;
    // SAFETY: as reg_set_string.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, s.as_ptr(), 0, KEY_WRITE, &mut k) != ERROR_SUCCESS {
            return false;
        }
        let r = RegDeleteValueW(k, n.as_ptr());
        RegCloseKey(k);
        r == ERROR_SUCCESS
    }
}

// ---- the process ----

/// SetThreadExecutionState: the display and the system kept awake (`hold`), or not.
pub fn keep_awake(hold: bool) {
    // SAFETY: a plain call.
    unsafe { SetThreadExecutionState(if hold { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
}

/// A line to the debugger, as DIL writes it: OutputDebugStringA with the UTF-8 bytes.
pub fn debug_output(line: &str) {
    let mut b: Vec<u8> = line.bytes().filter(|&c| c != 0).collect();
    b.push(0);
    // SAFETY: a NUL-terminated byte string.
    unsafe { OutputDebugStringA(b.as_ptr()) };
}

/// The parent's console, or a new one; true when there is one.
pub fn attach_console() -> bool {
    // SAFETY: plain calls.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 || AllocConsole() != 0 }
}

/// `text` said where the program was started from: its standard output when that is a file
/// or a pipe, else -- a program with windows has none -- the console of the program that
/// started it, when there is one (never a new one). Nowhere to say it: not said. For an
/// answer to `--version` or `--help`, after which the program ends.
pub fn say_out(text: &str) {
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const FILE_TYPE_UNKNOWN: u32 = 0;
    const ERROR_ACCESS_DENIED: u32 = 5;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const INVALID: isize = -1;
    let mut n = 0u32;
    // SAFETY: plain calls; every pointer is to a local or to `text`, with its length.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0u32;
        if !out.is_null() && out as isize != INVALID && GetFileType(out) != FILE_TYPE_UNKNOWN && GetConsoleMode(out, &mut mode) == 0 {
            WriteFile(out, text.as_ptr(), text.len() as u32, &mut n, std::ptr::null_mut());
            return;
        }
        // (ERROR_ACCESS_DENIED: a console is attached already)
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 && GetLastError() != ERROR_ACCESS_DENIED {
            return;
        }
        let con = CreateFileW(wide("CONOUT$").as_ptr(), GENERIC_WRITE, 3, std::ptr::null_mut(), 3, 0, std::ptr::null_mut());
        if con.is_null() || con as isize == INVALID {
            return;
        }
        // (the prompt is back already -- a program with windows is not waited for: a line first)
        let said: Vec<u16> = format!("\n{text}").encode_utf16().collect();
        WriteConsoleW(con, said.as_ptr(), said.len() as u32, &mut n, std::ptr::null_mut());
        CloseHandle(con);
    }
}

/// The user's short time format (LOCALE_SSHORTTIME).
pub fn user_short_time_format() -> Option<String> {
    const LOCALE_SSHORTTIME: u32 = 0x0079;
    let mut buf = [0u16; 80];
    // SAFETY: LOCALE_NAME_USER_DEFAULT is null; a buffer of the size said.
    let n = unsafe { GetLocaleInfoEx(null(), LOCALE_SSHORTTIME, buf.as_mut_ptr(), buf.len() as i32) };
    (n > 0).then(|| narrow(&buf))
}

/// The person's UI languages in their order: pt-BR, en-US.
pub fn user_ui_languages() -> Vec<String> {
    const MUI_LANGUAGE_NAME: u32 = 0x8;
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: with no buffer it writes the length wanted, and only that.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, null_mut(), &mut len) } == 0 || len == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: a buffer of the length said.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len) } == 0 {
        return Vec::new();
    }
    // each NUL-ended, and a NUL after the last
    buf.split(|&u| u == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// An RCDATA resource of the exe, by name: its bytes live as long as the process.
pub fn exe_rcdata(name: &str) -> Option<&'static [u8]> {
    let n = wide(name);
    // SAFETY: a resource of the exe's own image, mapped for the life of the process; the
    // slice covers exactly the size the system reports.
    unsafe {
        let res = FindResourceW(null_mut(), n.as_ptr(), 10usize as *const u16);
        if res.is_null() {
            return None;
        }
        let h = LoadResource(null_mut(), res);
        let p = if h.is_null() { null() } else { LockResource(h) };
        let size = SizeofResource(null_mut(), res);
        if p.is_null() || size == 0 {
            return None;
        }
        Some(core::slice::from_raw_parts(p as *const u8, size as usize))
    }
}

/// The exe's path.
pub fn exe_path() -> String {
    let mut buf = vec![0u16; 32768];
    // SAFETY: a buffer of the size said.
    let n = unsafe { GetModuleFileNameW(null_mut(), buf.as_mut_ptr(), buf.len() as u32) };
    narrow(&buf[..n as usize])
}

/// ShellExecuteW "open" on a file or a URL; true when the shell took it.
pub fn shell_open(target: &str) -> bool {
    let (op, t) = (wide("open"), wide(target));
    // SAFETY: NUL-terminated strings; above 32 is success.
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), t.as_ptr(), null(), null(), SW_SHOWNORMAL) > 32 }
}

/// Explorer with `path` selected in its folder (DIL's share_file without a share UI: the
/// file is one drag or one Send-to away); true when the shell took it.
pub fn show_in_explorer(path: &str) -> bool {
    let (op, exe, args) = (wide("open"), wide("explorer.exe"), wide(&format!("/select,\"{path}\"")));
    // SAFETY: NUL-terminated strings; above 32 is success.
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), exe.as_ptr(), args.as_ptr(), null(), SW_SHOWNORMAL) > 32 }
}

/// UTF-16 to UTF-8 the way the system's code page conversion does (lossy halves dropped).
pub fn utf8_of_utf16(w: &[u16]) -> String {
    if w.is_empty() {
        return String::new();
    }
    // SAFETY: sized first, then a buffer of that size.
    unsafe {
        let n = WideCharToMultiByte(CP_UTF8, 0, w.as_ptr(), w.len() as i32, null_mut(), 0, null(), null_mut());
        if n <= 0 {
            return String::new();
        }
        let mut out = vec![0u8; n as usize];
        WideCharToMultiByte(CP_UTF8, 0, w.as_ptr(), w.len() as i32, out.as_mut_ptr(), n, null(), null_mut());
        String::from_utf8_lossy(&out).into_owned()
    }
}

/// Waits on a handle other modules own (a thread): true when it is signalled.
#[allow(dead_code)]
pub(crate) fn wait_handle(h: Handle, ms: u32) -> bool {
    // SAFETY: a live handle the caller owns.
    unsafe { WaitForSingleObject(h, ms) == 0 }
}

// ---- single instance, file associations ----

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(attrs: *const c_void, owner: BOOL, name: *const u16) -> Handle;
    fn GetLastError() -> u32;
    fn GetFullPathNameW(name: *const u16, n: u32, buf: *mut u16, file: *mut *mut u16) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, a: *const c_void, b: *const c_void);
}

/// A named mutex, held for the life of the process: true when this call made it (the
/// first instance), false when one was there already.
pub fn hold_named_mutex(name: &str) -> bool {
    let n = wide(name);
    // SAFETY: a NUL-terminated name; the handle is left open on purpose, for the process.
    unsafe {
        CreateMutexW(null(), 0, n.as_ptr());
        GetLastError() != 183 // ERROR_ALREADY_EXISTS
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReleaseMutex(h: Handle) -> BOOL;
}

/// A named mutex held until dropped (rdil-work's state file, shared with the process BITS
/// starts). An abandoned one (its holder died) is held all the same.
pub struct NamedMutex(Handle);

impl NamedMutex {
    /// Waits up to `ms` for it; held anyway after that (a stuck holder is gone ahead of
    /// rather than waited on for good). None when the system made none.
    pub fn hold(name: &str, ms: u32) -> Option<NamedMutex> {
        let n = wide(name);
        // SAFETY: a NUL-terminated name; the handle is this value's.
        let h = unsafe { CreateMutexW(null(), 0, n.as_ptr()) };
        if h.is_null() {
            return None;
        }
        // SAFETY: the handle just made.
        unsafe { WaitForSingleObject(h, ms) };
        Some(NamedMutex(h))
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        // SAFETY: the handle this holds, released and closed once.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// A path made absolute against the current folder; the path as it was when that fails.
pub fn full_path(p: &str) -> String {
    let w = wide(p);
    let mut buf = vec![0u16; 32768];
    // SAFETY: a buffer of the size said; the answer is the length written, or more than
    // the buffer when it did not fit.
    let got = unsafe { GetFullPathNameW(w.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), null_mut()) } as usize;
    if got == 0 || got >= buf.len() {
        return p.to_string();
    }
    String::from_utf16_lossy(&buf[..got])
}

/// The default value of a key under HKEY_CLASSES_ROOT (the merged view of the user's and
/// the machine's classes); None when it has none or it is empty.
pub fn reg_classes_default(sub: &str) -> Option<String> {
    let s = wide(sub);
    let mut buf = vec![0u16; 260];
    let (mut kind, mut size) = (0u32, (buf.len() * 2) as u32);
    // SAFETY: as reg_string.
    if unsafe { RegGetValueW(HKEY_CLASSES_ROOT, s.as_ptr(), null(), RRF_RT_REG_SZ, &mut kind, buf.as_mut_ptr() as *mut c_void, &mut size) } != ERROR_SUCCESS {
        return None;
    }
    Some(narrow(&buf)).filter(|v| !v.is_empty())
}

/// A value of no type and no data under HKEY_CURRENT_USER (an OpenWithProgids entry),
/// making the key.
pub fn reg_set_none(sub: &str, name: &str) -> bool {
    let (s, n) = (wide(sub), wide(name));
    let mut k: isize = 0;
    // SAFETY: as reg_set_string, with REG_NONE (0) and no data.
    unsafe {
        if RegCreateKeyExW(HKEY_CURRENT_USER, s.as_ptr(), 0, null(), 0, KEY_WRITE, null(), &mut k, null_mut()) != ERROR_SUCCESS {
            return false;
        }
        let r = RegSetValueExW(k, n.as_ptr(), 0, 0, null(), 0);
        RegCloseKey(k);
        r == ERROR_SUCCESS
    }
}

/// Tells the shell the file associations changed (SHCNE_ASSOCCHANGED).
pub fn associations_changed() {
    // SAFETY: SHCNE_ASSOCCHANGED with SHCNF_IDLIST and no items.
    unsafe { SHChangeNotify(0x0800_0000, 0, null(), null()) };
}

// ---- the process's age ----

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcessTimes(p: Handle, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> BOOL;
    fn GetSystemTimePreciseAsFileTime(t: *mut u64);
    fn GetCurrentProcess() -> Handle;
}

/// Seconds since this process was made (DIL's clock that starts with the process: a DLL
/// loaded later, the preview's world, counts from the same point).
pub fn process_uptime() -> f64 {
    let (mut created, mut x, mut k, mut u, mut now) = (0u64, 0u64, 0u64, 0u64, 0u64);
    // SAFETY: FILETIMEs (100 ns units) to write, for our own process.
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut created, &mut x, &mut k, &mut u) == 0 {
            return 0.0;
        }
        GetSystemTimePreciseAsFileTime(&mut now);
    }
    now.saturating_sub(created) as f64 / 1.0e7
}
