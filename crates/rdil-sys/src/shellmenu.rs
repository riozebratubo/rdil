//! The Windows shell's own context menu -- every installed extension's entries (7-Zip,
//! Git, Send to, Open with...) -- and the Properties sheet (an app's shellmenu.cpp, D95). Each
//! runs on the calling thread, which owns a window of its own for it and serves the
//! messages of what the command opened until it is closed: call them on a thread of their
//! own.
//!
//! Slots and IIDs as the SDK has them. The owner
//! window's procedure and EnumThreadWindows' callback reach their state through thread-locals,
//! never through a pointer handed to the system (UNSAFE_LEDGER row 35).

use crate::com::{Apartment, Com, Guid, Hresult, Obj, slot};
use crate::win::RawMsg;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::cell::Cell;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};

type RawHwnd = *mut c_void;

#[repr(C)]
pub(crate) struct WndClassW {
    pub(crate) style: u32,
    pub(crate) proc_: unsafe extern "system" fn(RawHwnd, u32, usize, isize) -> isize,
    pub(crate) cls_extra: i32,
    pub(crate) wnd_extra: i32,
    pub(crate) instance: *mut c_void,
    pub(crate) icon: *mut c_void,
    pub(crate) cursor: *mut c_void,
    pub(crate) background: *mut c_void,
    pub(crate) menu_name: *const u16,
    pub(crate) class_name: *const u16,
}

/// CMINVOKECOMMANDINFOEX.
#[repr(C)]
struct InvokeEx {
    size: u32,
    mask: u32,
    hwnd: RawHwnd,
    verb: *const u8,
    params: *const u8,
    dir: *const u8,
    show: i32,
    hotkey: u32,
    icon: *mut c_void,
    title: *const u8,
    verb_w: *const u16,
    params_w: *const u16,
    dir_w: *const u16,
    title_w: *const u16,
    pt: [i32; 2],
}

/// SHELLEXECUTEINFOW.
#[repr(C)]
struct ExecInfo {
    size: u32,
    mask: u32,
    hwnd: RawHwnd,
    verb: *const u16,
    file: *const u16,
    params: *const u16,
    dir: *const u16,
    show: i32,
    inst_app: *mut c_void,
    id_list: *mut c_void,
    class: *const u16,
    hkey_class: *mut c_void,
    hotkey: u32,
    icon: *mut c_void,
    process: *mut c_void,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(wc: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: RawHwnd, menu: *mut c_void, inst: *mut c_void, param: *mut c_void) -> RawHwnd;
    fn DefWindowProcW(h: RawHwnd, m: u32, w: usize, l: isize) -> isize;
    fn DestroyWindow(h: RawHwnd) -> i32;
    fn CreatePopupMenu() -> *mut c_void;
    fn DestroyMenu(m: *mut c_void) -> i32;
    fn GetMenuItemCount(m: *mut c_void) -> i32;
    fn SetForegroundWindow(h: RawHwnd) -> i32;
    fn TrackPopupMenuEx(m: *mut c_void, flags: u32, x: i32, y: i32, h: RawHwnd, params: *const c_void) -> i32;
    fn PostMessageW(h: RawHwnd, m: u32, w: usize, l: isize) -> i32;
    fn GetKeyState(vk: i32) -> i16;
    fn PeekMessageW(m: *mut RawMsg, h: RawHwnd, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(m: *const RawMsg) -> i32;
    fn DispatchMessageW(m: *const RawMsg) -> isize;
    fn MsgWaitForMultipleObjects(n: u32, handles: *const *mut c_void, all: i32, ms: u32, wake: u32) -> u32;
    fn EnumThreadWindows(tid: u32, f: unsafe extern "system" fn(RawHwnd, isize) -> i32, l: isize) -> i32;
    fn IsWindowVisible(h: RawHwnd) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetCurrentThreadId() -> u32;
    fn GetLastError() -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHParseDisplayName(name: *const u16, bc: Obj, out: *mut *mut c_void, want: u32, got: *mut u32) -> Hresult;
    fn SHCreateShellItemArrayFromIDLists(n: u32, ids: *const *mut c_void, out: *mut Obj) -> Hresult;
    fn SHCreateItemFromParsingName(path: *const u16, bc: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn SHGetDesktopFolder(out: *mut Obj) -> Hresult;
    fn SHMultiFileProperties(data: Obj, flags: u32) -> Hresult;
    fn ShellExecuteExW(info: *mut ExecInfo) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
}

const IID_SHELL_ITEM: Guid = Guid(0x4382_6d1e, 0xe718, 0x42ee, [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe]);
const IID_SHELL_FOLDER: Guid = Guid(0x0002_14E6, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_CONTEXT_MENU: Guid = Guid(0x0002_14e4, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_CONTEXT_MENU2: Guid = Guid(0x0002_14F4, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_CONTEXT_MENU3: Guid = Guid(0xbcfc_e0a0, 0xec17, 0x11d0, [0x8d, 0x10, 0x00, 0xa0, 0xc9, 0x0f, 0x27, 0x19]);
const IID_DATA_OBJECT: Guid = Guid(0x0000_010E, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const BHID_SF_OBJECT: Guid = Guid(0x3981_e224, 0xf559, 0x11d3, [0x8e, 0x3a, 0x00, 0xc0, 0x4f, 0x68, 0x37, 0xd5]);
const BHID_SF_UI_OBJECT: Guid = Guid(0x3981_e225, 0xf559, 0x11d3, [0x8e, 0x3a, 0x00, 0xc0, 0x4f, 0x68, 0x37, 0xd5]);
const BHID_DATA_OBJECT: Guid = Guid(0xb8c0_bd9f, 0xed24, 0x455c, [0x83, 0xe6, 0xd5, 0x39, 0x0c, 0x4f, 0xe8, 0xc4]);

const WM_NULL: u32 = 0;
const WM_DRAWITEM: u32 = 0x002B;
const WM_MEASUREITEM: u32 = 0x002C;
const WM_INITMENUPOPUP: u32 = 0x0117;
const WM_MENUCHAR: u32 = 0x0120;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_POPUP: u32 = 0x8000_0000;
const CMF_EXTENDEDVERBS: u32 = 0x100;
const TPM_RIGHTBUTTON: u32 = 0x2;
const TPM_RETURNCMD: u32 = 0x100;
const CMIC_MASK_UNICODE: u32 = 0x4000;
const CMIC_MASK_SHIFT_DOWN: u32 = 0x1000_0000;
const CMIC_MASK_PTINVOKE: u32 = 0x2000_0000;
const CMIC_MASK_CONTROL_DOWN: u32 = 0x4000_0000;
const SEE_MASK_INVOKEIDLIST: u32 = 0xC;
const SEE_MASK_NOASYNC: u32 = 0x100;
const SW_SHOWNORMAL: i32 = 1;
const QS_ALLINPUT: u32 = 0x4FF;
const PM_REMOVE: u32 = 1;
const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const FIRST: u32 = 1;
const LAST: u32 = 0x7FFF;

thread_local! {
    /// The menu being shown, for the owner window's messages: an extension that draws its
    /// own entries or fills a submenu when it opens ("Send to", "Open with") is told through
    /// these. One menu a thread.
    static MENU2: Cell<Obj> = const { Cell::new(null_mut()) };
    static MENU3: Cell<Obj> = const { Cell::new(null_mut()) };
    /// EnumThreadWindows' answer: the window not counted, and whether another is shown.
    static ASK: Cell<(RawHwnd, bool)> = const { Cell::new((null_mut(), false)) };
}

fn wz(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

unsafe extern "system" fn owner_proc(w: RawHwnd, msg: u32, wp: usize, lp: isize) -> isize {
    let (m2, m3) = (MENU2.with(Cell::get), MENU3.with(Cell::get));
    match msg {
        WM_MENUCHAR | WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM => {
            if !m3.is_null() {
                let mut r = 0isize;
                // SAFETY: IContextMenu3::HandleMenuMsg2 (slot 7) on the menu this thread holds
                // while it is shown.
                if unsafe { slot::<unsafe extern "system" fn(Obj, u32, usize, isize, *mut isize) -> Hresult>(m3, 7)(m3, msg, wp, lp, &mut r) } >= 0 {
                    return match msg {
                        WM_MENUCHAR => r,
                        WM_INITMENUPOPUP => 0,
                        _ => 1,
                    };
                }
            } else if !m2.is_null()
                && msg != WM_MENUCHAR
                // SAFETY: IContextMenu2::HandleMenuMsg (slot 6), as above.
                && unsafe { slot::<unsafe extern "system" fn(Obj, u32, usize, isize) -> Hresult>(m2, 6)(m2, msg, wp, lp) } >= 0
            {
                return if msg == WM_INITMENUPOPUP { 0 } else { 1 };
            }
        }
        _ => {}
    }
    // SAFETY: the default for the rest.
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}

unsafe extern "system" fn count_window(w: RawHwnd, _: isize) -> i32 {
    let (but, _) = ASK.with(Cell::get);
    // SAFETY: a window the system hands over.
    if w != but && unsafe { IsWindowVisible(w) } != 0 {
        ASK.with(|a| a.set((but, true)));
        return 0;
    }
    1
}

/// Whether a window of this thread other than `but` is on screen: a dialog or a sheet a
/// command opened.
fn thread_has_windows(but: RawHwnd) -> bool {
    ASK.with(|a| a.set((but, false)));
    // SAFETY: the callback reads and writes this thread's ASK only.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), count_window, 0) };
    ASK.with(Cell::get).1
}

fn pump_once() {
    let mut msg = RawMsg::new();
    // SAFETY: this thread's messages, read and dispatched.
    unsafe {
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Each path's ID list, freed when this goes.
struct Ids(Vec<*mut c_void>);

impl Ids {
    fn of(paths: &[OsString]) -> Ids {
        let mut ids = Vec::new();
        for p in paths {
            let w = wz(p);
            let mut id = null_mut();
            // SAFETY: a NUL-terminated name; an ID list ours (freed in drop).
            if unsafe { SHParseDisplayName(w.as_ptr(), null_mut(), &mut id, 0, null_mut()) } >= 0 && !id.is_null() {
                ids.push(id);
            }
        }
        Ids(ids)
    }

    fn array(&self) -> Option<Com> {
        if self.0.is_empty() {
            return None;
        }
        let mut p = null_mut();
        // SAFETY: the ID lists, as many as said; an array ours.
        let hr = unsafe { SHCreateShellItemArrayFromIDLists(self.0.len() as u32, self.0.as_ptr(), &mut p) };
        Com::made(hr, p).ok()
    }
}

impl Drop for Ids {
    fn drop(&mut self) {
        for &id in &self.0 {
            // SAFETY: each made by SHParseDisplayName, freed once.
            unsafe { CoTaskMemFree(id) };
        }
    }
}

type BindToHandler = unsafe extern "system" fn(Obj, Obj, *const Guid, *const Guid, *mut Obj) -> Hresult;

/// The menu object for the items, or for the folder's background.
fn menu_for(paths: &[OsString], dir: &OsStr, owner: RawHwnd) -> Option<Com> {
    if paths.is_empty() {
        let w = wz(dir);
        let mut f = null_mut();
        // SAFETY: the folder's IShellItem, its IShellFolder (BindToHandler, slot 3), whose
        // CreateViewObject (slot 8) gives the background's menu.
        unsafe {
            let folder = Com::made(SHCreateItemFromParsingName(w.as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut f), f).ok()?;
            let mut s = null_mut();
            let sf = Com::made(slot::<BindToHandler>(folder.0, 3)(folder.0, null_mut(), &BHID_SF_OBJECT, &IID_SHELL_FOLDER, &mut s), s).ok()?;
            let mut cm = null_mut();
            let hr = slot::<unsafe extern "system" fn(Obj, RawHwnd, *const Guid, *mut Obj) -> Hresult>(sf.0, 8)(sf.0, owner, &IID_CONTEXT_MENU, &mut cm);
            return Com::made(hr, cm).ok();
        }
    }
    // every item, or no menu: one the shell no longer finds was left out, and Delete or
    // Send to acted on part of the selection without a word
    let ids = Ids::of(paths);
    if ids.0.len() != paths.len() {
        return None;
    }
    if let Some(items) = ids.array() {
        let mut cm = null_mut();
        // SAFETY: IShellItemArray::BindToHandler (slot 3): BHID_SFUIObject, IContextMenu.
        let hr = unsafe { slot::<BindToHandler>(items.0, 3)(items.0, null_mut(), &BHID_SF_UI_OBJECT, &IID_CONTEXT_MENU, &mut cm) };
        if let Ok(c) = Com::made(hr, cm) {
            return Some(c);
        }
    }
    // Items of several folders (a search of the subfolders): an array asks their common
    // parent, and they have none. The desktop takes whole ID lists as its children.
    let mut d = null_mut();
    // SAFETY: the desktop's IShellFolder; GetUIObjectOf (slot 10) with the ID lists.
    unsafe {
        let desktop = Com::made(SHGetDesktopFolder(&mut d), d).ok()?;
        let mut cm = null_mut();
        let hr = slot::<unsafe extern "system" fn(Obj, RawHwnd, u32, *const *mut c_void, *const Guid, *mut u32, *mut Obj) -> Hresult>(desktop.0, 10)(desktop.0, owner, ids.0.len() as u32, ids.0.as_ptr(), &IID_CONTEXT_MENU, null_mut(), &mut cm);
        Com::made(hr, cm).ok()
    }
}

/// The shell's menu for `paths` (whole paths or parsing names), or with none the menu of
/// the folder `dir` itself (its background: New, Paste, Properties...), shown at `at`
/// (physical screen pixels); `extended`: the entries Shift adds; `start_in`: the folder a
/// started program begins in ("" none). `ran` is called once an entry was picked and ran
/// (what ran at once has run) -- not when the menu was dismissed. Then the windows the
/// command opened on this thread are served until they are closed. False when no menu could
/// be made for them (also when one of them is no longer found).
pub fn context_menu(paths: &[OsString], dir: &OsStr, extended: bool, at: (i32, i32), start_in: &OsStr, ran: impl FnOnce()) -> bool {
    let _apartment = Apartment::new();
    let class: Vec<u16> = "RdilShellMenuOwner\0".encode_utf16().collect();
    // SAFETY: a class of this module's procedure (again on a later menu: refused, and the
    // class is there) and a window of it, destroyed below.
    let owner = unsafe {
        let wc = WndClassW { style: 0, proc_: owner_proc, cls_extra: 0, wnd_extra: 0, instance: GetModuleHandleW(null()), icon: null_mut(), cursor: null_mut(), background: null_mut(), menu_name: null(), class_name: class.as_ptr() };
        RegisterClassW(&wc);
        let title = [0u16];
        CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), title.as_ptr(), WS_POPUP, at.0, at.1, 0, 0, null_mut(), null_mut(), wc.instance, null_mut())
    };
    if owner.is_null() {
        return false;
    }
    let mut made = false;
    if let Some(cm) = menu_for(paths, dir, owner) {
        // SAFETY: a popup menu of ours, destroyed below; the menu object's slots
        // (QueryContextMenu 3, InvokeCommand 4; QueryInterface for its 2 and 3); the thread's
        // MENU2/MENU3 set only while the menu is tracked, each holding a count let go after.
        unsafe {
            let menu = CreatePopupMenu();
            if !menu.is_null() {
                let flags = if extended { CMF_EXTENDEDVERBS } else { 0 };
                // made only once the menu has its entries
                if slot::<unsafe extern "system" fn(Obj, *mut c_void, u32, u32, u32, u32) -> Hresult>(cm.0, 3)(cm.0, menu, 0, FIRST, LAST, flags) >= 0 && GetMenuItemCount(menu) > 0 {
                    made = true;
                    let qi = slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(cm.0, 0);
                    let (mut m3, mut m2) = (null_mut(), null_mut());
                    if qi(cm.0, &IID_CONTEXT_MENU3, &mut m3) < 0 {
                        m3 = null_mut();
                        if qi(cm.0, &IID_CONTEXT_MENU2, &mut m2) < 0 {
                            m2 = null_mut();
                        }
                    }
                    let (m3, m2) = (Com::made(0, m3).ok(), Com::made(0, m2).ok());
                    MENU3.with(|c| c.set(m3.as_ref().map_or(null_mut(), |c| c.0)));
                    MENU2.with(|c| c.set(m2.as_ref().map_or(null_mut(), |c| c.0)));
                    // a menu closes on a click elsewhere only if its owner is in front
                    SetForegroundWindow(owner);
                    let cmd = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.0, at.1, owner, null()) as u32;
                    // (as the documentation asks of a menu whose owner was put in front)
                    PostMessageW(owner, WM_NULL, 0, 0);
                    // the keys held as the entry was picked: verbs read them as Explorer gives them
                    let shift = GetKeyState(VK_SHIFT) as u16 & 0x8000 != 0;
                    let ctrl = GetKeyState(VK_CONTROL) as u16 & 0x8000 != 0;
                    MENU3.with(|c| c.set(null_mut()));
                    MENU2.with(|c| c.set(null_mut()));
                    drop((m3, m2));
                    if cmd >= FIRST {
                        let start = wz(start_in);
                        let info = InvokeEx {
                            size: core::mem::size_of::<InvokeEx>() as u32,
                            mask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE | if shift { CMIC_MASK_SHIFT_DOWN } else { 0 } | if ctrl { CMIC_MASK_CONTROL_DOWN } else { 0 },
                            hwnd: owner,
                            verb: (cmd - FIRST) as usize as *const u8,
                            params: null(),
                            dir: null(),
                            show: SW_SHOWNORMAL,
                            hotkey: 0,
                            icon: null_mut(),
                            title: null(),
                            verb_w: (cmd - FIRST) as usize as *const u16,
                            params_w: null(),
                            dir_w: if start_in.is_empty() { null() } else { start.as_ptr() },
                            title_w: null(),
                            pt: [at.0, at.1],
                        };
                        let ok = slot::<unsafe extern "system" fn(Obj, *const InvokeEx) -> Hresult>(cm.0, 4)(cm.0, &info) >= 0;
                        // what the command started (a dialog, a copy) may still post to this thread
                        let t0 = Instant::now();
                        while t0.elapsed() < Duration::from_millis(300) {
                            pump_once();
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        if ok {
                            ran();
                        }
                        // A window the command opened (Share, an extension's own dialog) is owned by
                        // `owner` and lives on this thread: served until it is closed (no time
                        // limit: it is the user's).
                        while thread_has_windows(owner) {
                            pump_once();
                            MsgWaitForMultipleObjects(0, null(), 0, 100, QS_ALLINPUT);
                        }
                        pump_once();
                    }
                }
                DestroyMenu(menu);
            }
        }
    }
    // SAFETY: the window made above.
    unsafe { DestroyWindow(owner) };
    made
}

/// The Properties sheet of a file or a folder; of several, one sheet for all (as Explorer's
/// "12 Files, 3 Folders"). `missing` is told how many of several the shell could not find
/// (gone or renamed meanwhile), before the sheet is served. The sheet lives on this thread:
/// served until it is closed.
pub fn properties(paths: &[OsString], missing: impl FnOnce(usize)) {
    if paths.is_empty() {
        return;
    }
    let _apartment = Apartment::new();
    let shown = if paths.len() == 1 {
        let verb: Vec<u16> = "properties\0".encode_utf16().collect();
        let file = wz(&paths[0]);
        let mut info = ExecInfo { size: core::mem::size_of::<ExecInfo>() as u32, mask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC, hwnd: null_mut(), verb: verb.as_ptr(), file: file.as_ptr(), params: null(), dir: null(), show: SW_SHOWNORMAL, inst_app: null_mut(), id_list: null_mut(), class: null(), hkey_class: null_mut(), hotkey: 0, icon: null_mut(), process: null_mut() };
        // SAFETY: a filled SHELLEXECUTEINFOW whose strings outlive the call.
        unsafe { ShellExecuteExW(&mut info) != 0 }
    } else {
        let ids = Ids::of(paths);
        let mut shown = false;
        if let Some(items) = ids.array() {
            let mut d = null_mut();
            // SAFETY: IShellItemArray::BindToHandler (slot 3): BHID_DataObject, IDataObject;
            // SHMultiFileProperties over it.
            unsafe {
                if let Ok(data) = Com::made(slot::<BindToHandler>(items.0, 3)(items.0, null_mut(), &BHID_DATA_OBJECT, &IID_DATA_OBJECT, &mut d), d) {
                    shown = SHMultiFileProperties(data.0, 0) >= 0;
                }
            }
        }
        // the sheet counts what it was given: said when that is fewer than were selected
        if ids.0.len() < paths.len() {
            missing(paths.len() - ids.0.len());
        }
        shown
    };
    if shown {
        // its messages, until it is closed (no window of the thread left)
        let t0 = Instant::now();
        loop {
            pump_once();
            if !thread_has_windows(null_mut()) && t0.elapsed() > Duration::from_millis(1500) {
                break;
            }
            // SAFETY: a plain wait.
            unsafe { MsgWaitForMultipleObjects(0, null(), 0, 100, QS_ALLINPUT) };
        }
    }
}

/// `program` started by the shell (a .bat, a .lnk and a document work as a program does)
/// with `params`, in `dir` ("" none), shown normally, no error box: Err the system's error.
/// Waits until the shell has handed it over (SEE_MASK_NOASYNC): call it off the frame thread,
/// in an apartment.
pub fn shell_run(program: &OsStr, params: &OsStr, dir: &OsStr) -> Result<(), u32> {
    const SEE_MASK_FLAG_NO_UI: u32 = 0x400;
    let (f, p, d) = (wz(program), wz(params), wz(dir));
    let mut info = ExecInfo { size: core::mem::size_of::<ExecInfo>() as u32, mask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI, hwnd: null_mut(), verb: null(), file: f.as_ptr(), params: p.as_ptr(), dir: if dir.is_empty() { null() } else { d.as_ptr() }, show: SW_SHOWNORMAL, inst_app: null_mut(), id_list: null_mut(), class: null(), hkey_class: null_mut(), hotkey: 0, icon: null_mut(), process: null_mut() };
    // SAFETY: a filled SHELLEXECUTEINFOW whose strings outlive the call.
    if unsafe { ShellExecuteExW(&mut info) } != 0 { Ok(()) } else { Err(unsafe { GetLastError() }) }
}

/// `file` opened by the shell with its default verb, in `dir` ("" none: Windows picks), what
/// the shell shows of its own ("How do you want to open this file?") owned by `owner` (one
/// of ours, or NULL). Waits until the shell has handed it over: call it off the frame thread,
/// in an apartment.
pub fn shell_open(file: &OsStr, dir: &OsStr, owner: crate::win::Hwnd) -> bool {
    let (f, d) = (wz(file), wz(dir));
    let mut info = ExecInfo { size: core::mem::size_of::<ExecInfo>() as u32, mask: SEE_MASK_NOASYNC, hwnd: owner.0 as _, verb: null(), file: f.as_ptr(), params: null(), dir: if dir.is_empty() { null() } else { d.as_ptr() }, show: SW_SHOWNORMAL, inst_app: null_mut(), id_list: null_mut(), class: null(), hkey_class: null_mut(), hotkey: 0, icon: null_mut(), process: null_mut() };
    // SAFETY: a filled SHELLEXECUTEINFOW whose strings outlive the call.
    unsafe { ShellExecuteExW(&mut info) != 0 }
}
