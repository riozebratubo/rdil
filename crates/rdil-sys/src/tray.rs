//! The notification area (DIL's dil_tray_win32.cpp): Shell_NotifyIcon on a hidden window of
//! the thread's own, an icon made from RGBA at the tray's size now, a popup menu, a
//! balloon. The window is a real (never shown) top-level one: it has to become the
//! foreground window for the menu, and to hear the TaskbarCreated broadcast.

use crate::win::{self as w, Hwnd, Msg, Reply};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::cell::RefCell;

const CALLBACK: u32 = w::WM_APP + 0x7E1;
const ICON_ID: u32 = 1;
const CLASS: &str = "DilTrayWindow";
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_INFO: u32 = 0x10;
const NIF_SHOWTIP: u32 = 0x80;
const NOTIFYICON_VERSION_4: u32 = 4;
const NIN_SELECT: u16 = 0x0400;
const NIN_KEYSELECT: u16 = 0x0401;
const NIN_BALLOONUSERCLICK: u16 = 0x0405;
const WM_CONTEXTMENU: u16 = 0x007B;
const WM_LBUTTONUP: u16 = 0x0202;
const WM_LBUTTONDBLCLK: u16 = 0x0203;
const WM_MBUTTONUP: u16 = 0x0208;
const SPI_SETICONMETRICS: usize = 0x002E;
const SM_CXSMICON: i32 = 49;
const SM_MENUDROPALIGNMENT: i32 = 40;
const MF_STRING: u32 = 0;
const MF_GRAYED: u32 = 1;
const MF_CHECKED: u32 = 8;
const MF_POPUP: u32 = 0x10;
const MF_SEPARATOR: u32 = 0x800;
const TPM_RIGHTALIGN: u32 = 0x8;
const TPM_BOTTOMALIGN: u32 = 0x20;
const TPM_RIGHTBUTTON: u32 = 0x2;
const TPM_RETURNCMD: u32 = 0x100;
const TPM_NONOTIFY: u32 = 0x80;

#[repr(C)]
struct NotifyIconData {
    size: u32,
    hwnd: *mut c_void,
    id: u32,
    flags: u32,
    callback: u32,
    icon: *mut c_void,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: *mut c_void,
}

impl NotifyIconData {
    fn new(hwnd: Hwnd) -> NotifyIconData {
        NotifyIconData { size: core::mem::size_of::<NotifyIconData>() as u32, hwnd: hwnd.0 as *mut c_void, id: ICON_ID, flags: 0, callback: 0, icon: null_mut(), tip: [0; 128], state: 0, state_mask: 0, info: [0; 256], version: 0, info_title: [0; 64], info_flags: 0, guid: [0; 16], balloon_icon: null_mut() }
    }
}

#[repr(C)]
struct IconInfo {
    icon: i32,
    x: u32,
    y: u32,
    mask: *mut c_void,
    color: *mut c_void,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(msg: u32, d: *mut NotifyIconData) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreatePopupMenu() -> *mut c_void;
    fn AppendMenuW(m: *mut c_void, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenuEx(m: *mut c_void, flags: u32, x: i32, y: i32, h: *mut c_void, p: *const c_void) -> i32;
    fn DestroyMenu(m: *mut c_void) -> i32;
    fn CreateIconIndirect(ii: *const IconInfo) -> *mut c_void;
    fn DestroyIcon(i: *mut c_void) -> i32;
    fn LoadImageW(inst: *mut c_void, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void;
    fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
    fn GetSystemMetrics(i: i32) -> i32;
    fn GetSystemMetricsForDpi(i: i32, dpi: u32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, data: *const c_void) -> *mut c_void;
    fn CreateDIBSection(dc: *mut c_void, bi: *const c_void, usage: u32, bits: *mut *mut c_void, sec: *mut c_void, off: u32) -> *mut c_void;
    fn DeleteObject(o: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetTickCount() -> u32;
}

/// A menu item (dil::tray::MenuItem).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuItem {
    pub id: String,
    pub text: String,
    pub enabled: bool,
    pub checkable: bool,
    pub checked: bool,
    pub separator: bool,
    /// the id of the item this one is in; "" the top level
    pub parent: String,
}

/// What the icon shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub visible: bool,
    /// straight RGBA; empty: the exe's own icon
    pub rgba: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub tooltip: String,
    pub title: String,
    pub menu: Vec<MenuItem>,
}

/// What the person did with the icon.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// dil::tray::Reason: 1 the menu was asked for, 2 a double click, 3 a click, 4 a
    /// middle click
    Activated(i32),
    /// a menu item, by id
    Triggered(String),
    MessageClicked,
}

#[derive(Default)]
struct Tray {
    hwnd: Hwnd,
    created: u32,
    added: bool,
    last_trigger: u32,
    icon: usize,
    own_icon: bool,
    destroy: bool,
    icon_rgba: Vec<u8>,
    state: State,
    events: Vec<Event>,
}

thread_local! {
    static TRAY: RefCell<Tray> = RefCell::new(Tray::default());
}

fn copy_into(dst: &mut [u16], s: &str) {
    let mut w: Vec<u16> = s.encode_utf16().collect();
    if w.len() >= dst.len() {
        w.truncate(dst.len() - 1);
        // not half a character: a high surrogate left last loses its pair
        if w.last().is_some_and(|&c| (0xD800..=0xDBFF).contains(&c)) {
            w.pop();
        }
    }
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

/// The small-icon size at the taskbar's DPI now (the primary monitor's).
fn small_icon_px() -> i32 {
    let dpi = w::monitor_of_point(0, 0).map_or(96, |m| w::monitor_dpi(m.handle));
    // SAFETY: plain queries.
    unsafe {
        let n = GetSystemMetricsForDpi(SM_CXSMICON, dpi as u32);
        if n > 0 { n } else { GetSystemMetrics(SM_CXSMICON) }
    }
}

/// An HICON from straight RGBA, at a little over the tray's size, fitted square, shrunk
/// by averaging (weighted by alpha) or grown by the nearest pixel.
fn icon_from_rgba(rgba: &[u8], w: i32, h: i32) -> usize {
    let cs = (small_icon_px() * 2).max(32);
    let mut bi = [0u8; 124];
    let put = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut bi, 0, 124);
    put(&mut bi, 4, cs as u32);
    put(&mut bi, 8, (-cs) as u32);
    bi[12] = 1; // planes
    bi[14] = 32; // bits
    put(&mut bi, 16, 3); // BI_BITFIELDS
    put(&mut bi, 40, 0x00FF_0000);
    put(&mut bi, 44, 0x0000_FF00);
    put(&mut bi, 48, 0x0000_00FF);
    put(&mut bi, 52, 0xFF00_0000);
    let mut out = vec![0u32; (cs * cs) as usize];
    let sc = cs as f64 / w.max(h) as f64;
    let (ow, oh) = ((w as f64 * sc) as i32, (h as f64 * sc) as i32);
    let (ox, oy) = ((cs - ow) / 2, (cs - oh) / 2);
    let span = |i: i32, limit: i32| {
        let mut from = (i as f64 / sc) as i32;
        let mut to = ((i + 1) as f64 / sc) as i32;
        if from >= limit {
            from = limit - 1;
        }
        if to <= from {
            to = from + 1;
        }
        (from, to.min(limit))
    };
    for y in 0..cs {
        for x in 0..cs {
            if x < ox || x >= ox + ow || y < oy || y >= oy + oh {
                continue;
            }
            let (x0, x1) = span(x - ox, w);
            let (y0, y1) = span(y - oy, h);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &rgba[((sy * w + sx) * 4) as usize..];
                    r += p[0] as u64 * p[3] as u64;
                    g += p[1] as u64 * p[3] as u64;
                    b += p[2] as u64 * p[3] as u64;
                    a += p[3] as u64;
                    n += 1;
                }
            }
            if a > 0 {
                let ra = ((a + n / 2) / n) as u32;
                out[(y * cs + x) as usize] = (ra << 24) | (((r + a / 2) / a) as u32) << 16 | (((g + a / 2) / a) as u32) << 8 | ((b + a / 2) / a) as u32;
            }
        }
    }
    // SAFETY: a top-down 32-bit DIB section of cs x cs filled from `out`; a zeroed mask;
    // both bitmaps deleted once the icon has its copies.
    unsafe {
        let mut bits: *mut c_void = null_mut();
        let color = CreateDIBSection(null_mut(), bi.as_ptr() as *const c_void, 0, &mut bits, null_mut(), 0);
        if color.is_null() || bits.is_null() {
            return 0;
        }
        core::ptr::copy_nonoverlapping(out.as_ptr(), bits as *mut u32, out.len());
        let zeros = vec![0u8; (((cs + 15) / 16 * 2) * cs) as usize];
        let mask = CreateBitmap(cs, cs, 1, 1, zeros.as_ptr() as *const c_void);
        let ii = IconInfo { icon: 1, x: 0, y: 0, mask, color };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(mask);
        DeleteObject(color);
        icon as usize
    }
}

impl Tray {
    fn drop_icon(&mut self) {
        if self.destroy && self.icon != 0 {
            // SAFETY: an icon this module made or loaded unshared.
            unsafe { DestroyIcon(self.icon as *mut c_void) };
        }
        self.icon = 0;
        self.own_icon = false;
        self.destroy = false;
        self.icon_rgba.clear();
    }

    fn current_icon(&mut self) -> usize {
        let want_own = !self.state.rgba.is_empty();
        if want_own && self.own_icon && self.icon != 0 && self.icon_rgba == self.state.rgba {
            return self.icon;
        }
        if !want_own && !self.own_icon && self.icon != 0 {
            return self.icon;
        }
        self.drop_icon();
        if want_own {
            self.icon = icon_from_rgba(&self.state.rgba, self.state.w, self.state.h);
            if self.icon != 0 {
                self.own_icon = true;
                self.destroy = true;
                self.icon_rgba = self.state.rgba.clone();
            }
        }
        if self.icon == 0 {
            // the exe's own icon at the tray's size now, loaded unshared (a shared load
            // returns the first size cached)
            let px = small_icon_px();
            // SAFETY: resource 1 of the exe; IDI_APPLICATION (shared) when it has none.
            unsafe {
                self.icon = LoadImageW(GetModuleHandleW(null()), core::ptr::without_provenance::<u16>(1), 1, px, px, 0) as usize;
                self.destroy = self.icon != 0;
                if self.icon == 0 {
                    self.icon = LoadIconW(null_mut(), 32512usize as *const u16) as usize;
                }
            }
        }
        self.icon
    }

    fn fill(&mut self) -> NotifyIconData {
        let mut nd = NotifyIconData::new(self.hwnd);
        nd.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nd.callback = CALLBACK;
        nd.icon = self.current_icon() as *mut c_void;
        let tip = if self.state.title.is_empty() {
            self.state.tooltip.clone()
        } else if self.state.tooltip.is_empty() {
            self.state.title.clone()
        } else {
            format!("{}\n{}", self.state.title, self.state.tooltip)
        };
        copy_into(&mut nd.tip, &tip);
        nd
    }

    fn add(&mut self) {
        let mut nd = self.fill();
        // SAFETY: a NOTIFYICONDATAW of its own size.
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &mut nd) != 0 {
                self.added = true;
                nd.version = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &mut nd);
            }
        }
    }

    fn remove(&mut self) {
        if !self.added {
            return;
        }
        let mut nd = NotifyIconData::new(self.hwnd);
        // SAFETY: as add().
        unsafe { Shell_NotifyIconW(NIM_DELETE, &mut nd) };
        self.added = false;
    }
}

/// The menu, built from the state each time it is shown; commands are the items' index + 1.
/// Nested only so deep, and an item whose id is already a submenu above it opens none.
fn build_menu(items: &[MenuItem], parent: &str, level: i32, above: &mut Vec<String>) -> *mut c_void {
    // SAFETY: a menu made here, its items appended, handed back to the caller.
    let m = unsafe { CreatePopupMenu() };
    for (i, it) in items.iter().enumerate() {
        if it.parent != parent {
            continue;
        }
        if it.separator {
            // SAFETY: a separator item.
            unsafe { AppendMenuW(m, MF_SEPARATOR, 0, null()) };
            continue;
        }
        let has_children = level + 1 < 16 && !it.id.is_empty() && !above.contains(&it.id) && items.iter().any(|c| c.parent == it.id);
        let flags = MF_STRING | if it.enabled { 0 } else { MF_GRAYED } | if it.checkable && it.checked { MF_CHECKED } else { 0 };
        let text = w::wide(&it.text);
        if has_children {
            above.push(it.id.clone());
            let sub = build_menu(items, &it.id, level + 1, above);
            above.pop();
            // SAFETY: a submenu handle, owned by its parent from here on.
            unsafe { AppendMenuW(m, flags | MF_POPUP, sub as usize, text.as_ptr()) };
        } else {
            // SAFETY: a plain item with a NUL-terminated text.
            unsafe { AppendMenuW(m, flags, i + 1, text.as_ptr()) };
        }
    }
    m
}

fn show_menu(x: i32, y: i32) {
    let (hwnd, menu) = TRAY.with(|t| {
        let t = t.borrow();
        (t.hwnd, t.state.menu.clone())
    });
    if menu.is_empty() {
        return;
    }
    let m = build_menu(&menu, "", 0, &mut Vec::new());
    w::set_foreground(hwnd);
    // SAFETY: the menu just built, shown modally on our window, destroyed after.
    let cmd = unsafe {
        let align = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 { TPM_RIGHTALIGN } else { 0 };
        let cmd = TrackPopupMenuEx(m, align | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, x, y, hwnd.0 as *mut c_void, null());
        w::post_message(hwnd, w::WM_NULL, 0, 0);
        DestroyMenu(m);
        cmd
    };
    if cmd > 0 && (cmd as usize) <= menu.len() {
        let id = menu[cmd as usize - 1].id.clone();
        TRAY.with(|t| t.borrow_mut().events.push(Event::Triggered(id)));
    }
}

fn proc_(m: &mut Msg) -> Reply {
    let msg = m.msg();
    if msg == CALLBACK {
        // NOTIFYICON_VERSION_4: the event in LOWORD(lp), the anchor in wp
        let (x, y) = (m.wp_lo() as i16 as i32, m.wp_hi() as i16 as i32);
        let push = |e: Event| TRAY.with(|t| t.borrow_mut().events.push(e));
        match m.lp_lo() {
            NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONUP => {
                // SAFETY: a plain query.
                let now = unsafe { GetTickCount() };
                let fire = TRAY.with(|t| {
                    let mut t = t.borrow_mut();
                    let f = now.wrapping_sub(t.last_trigger) > 300;
                    t.last_trigger = now;
                    f
                });
                if fire {
                    push(Event::Activated(3));
                }
            }
            WM_LBUTTONDBLCLK => push(Event::Activated(2)),
            WM_MBUTTONUP => push(Event::Activated(4)),
            WM_CONTEXTMENU => {
                push(Event::Activated(1));
                show_menu(x, y);
            }
            NIN_BALLOONUSERCLICK => push(Event::MessageClicked),
            _ => {}
        }
        wake();
        return Reply::Value(0);
    }
    if msg == w::WM_DPICHANGED || msg == w::WM_DISPLAYCHANGE || (msg == w::WM_SETTINGCHANGE && m.wp() == SPI_SETICONMETRICS) {
        // the icon was made at the old scale: made again
        TRAY.with(|t| {
            let mut t = t.borrow_mut();
            t.drop_icon();
            if t.added {
                let mut nd = t.fill();
                // SAFETY: as Tray::add.
                unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut nd) };
            }
        });
        return Reply::Default;
    }
    let created = TRAY.with(|t| t.borrow().created);
    if created != 0 && msg == created {
        TRAY.with(|t| {
            let mut t = t.borrow_mut();
            t.added = false;
            if t.state.visible {
                t.add();
            }
        });
        return Reply::Value(0);
    }
    Reply::Default
}

thread_local! {
    static WAKE: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

fn wake() {
    if let Some(f) = WAKE.with(|w| w.get()) {
        f();
    }
}

/// What the host calls when an event is waiting (its wake).
pub fn set_wake(f: fn()) {
    WAKE.with(|w| w.set(Some(f)));
}

fn ensure_window() -> bool {
    if TRAY.with(|t| !t.borrow().hwnd.is_null()) {
        return true;
    }
    w::register_class(CLASS, proc_, w::ClassOptions::default());
    let Some(h) = w::create_window(w::WS_EX_TOOLWINDOW, CLASS, "", w::WS_POPUP, 0, 0, 0, 0, Hwnd::NULL) else { return false };
    let created = w::register_window_message("TaskbarCreated");
    TRAY.with(|t| {
        let mut t = t.borrow_mut();
        t.hwnd = h;
        t.created = created;
    });
    true
}

/// Show, change or hide the icon.
pub fn update(s: &State) {
    TRAY.with(|t| t.borrow_mut().state = s.clone());
    if !s.visible {
        TRAY.with(|t| t.borrow_mut().remove());
        return;
    }
    if !ensure_window() {
        return;
    }
    TRAY.with(|t| {
        let mut t = t.borrow_mut();
        if !t.added {
            t.add();
            return;
        }
        let mut nd = t.fill();
        // SAFETY: as Tray::add.
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut nd) } == 0 {
            t.added = false;
            t.add();
        }
    });
}

/// A balloon: `kind` 0 information, 1 warning, 2 error, 3 none. False with no icon up.
pub fn message(title: &str, text: &str, kind: i32) -> bool {
    TRAY.with(|t| {
        let t = t.borrow();
        if !t.added {
            return false;
        }
        let mut nd = NotifyIconData::new(t.hwnd);
        nd.flags = NIF_INFO;
        nd.info_flags = match kind {
            3 => 0,
            2 => 3,
            1 => 2,
            _ => 1,
        };
        copy_into(&mut nd.info_title, title);
        copy_into(&mut nd.info, if text.is_empty() { " " } else { text });
        // SAFETY: as Tray::add.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut nd) != 0 }
    })
}

/// What the person did since the last call.
pub fn take_events() -> Vec<Event> {
    TRAY.with(|t| std::mem::take(&mut t.borrow_mut().events))
}

/// The icon goes with the process, not when the user next hovers where it was.
pub fn remove() {
    TRAY.with(|t| t.borrow_mut().remove());
}
