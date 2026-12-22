//! A notice window (D95, an app's ipc_proc): a message-only window of the app's own class, and a
//! hidden top-level one, whose procedure turns what the system says into a safe [`Notice`]
//! handed to the app's callback -- a drive asked to eject, locked or dismounted (each local
//! volume registered for its own notices), volumes and phones coming and going (device
//! interfaces), the clipboard changing, the Recycle Bin changing (the shell's change notice),
//! and another process's WM_COPYDATA. With it, the single-instance pieces such an app needs:
//! a named mutex, finding another instance's window, handing it bytes.
//!
//! Frame thread: one notice window a thread. Its callback runs inside the window procedure,
//! from the thread's message loop. The volume's own handle is closed before the callback is
//! told the drive is asked to go, so the system can go on.
//!
//! The window procedure and the system's structures read through its pointers are
//! UNSAFE_LEDGER row 37.

use crate::shellmenu::WndClassW;
use crate::win::Hwnd;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::cell::RefCell;
use std::collections::HashMap;

type Raw = *mut c_void;
type Wparam = usize;
type Lparam = isize;
type Lresult = isize;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid(u32, u16, u16, [u8; 8]);

#[repr(C)]
struct BroadcastHdr {
    size: u32,
    kind: u32,
    reserved: u32,
}

#[repr(C)]
struct BroadcastInterface {
    size: u32,
    kind: u32,
    reserved: u32,
    class: Guid,
    name: [u16; 1],
}

#[repr(C)]
struct BroadcastHandle {
    size: u32,
    kind: u32,
    reserved: u32,
    handle: Raw,
    notify: Raw,
    event: Guid,
    name_offset: i32,
    data: [u8; 1],
}

#[repr(C)]
struct CopyData {
    mark: usize,
    size: u32,
    data: *const c_void,
}

#[repr(C)]
struct ChangeEntry {
    id_list: *const c_void,
    recursive: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Raw, menu: Raw, inst: Raw, param: Raw) -> Raw;
    fn DestroyWindow(h: Raw) -> i32;
    fn DefWindowProcW(h: Raw, msg: u32, wp: Wparam, lp: Lparam) -> Lresult;
    fn RegisterDeviceNotificationW(h: Raw, filter: *const c_void, flags: u32) -> Raw;
    fn UnregisterDeviceNotification(n: Raw) -> i32;
    fn AddClipboardFormatListener(h: Raw) -> i32;
    fn RemoveClipboardFormatListener(h: Raw) -> i32;
    fn FindWindowExW(parent: Raw, after: Raw, class: *const u16, title: *const u16) -> Raw;
    fn GetWindowThreadProcessId(h: Raw, pid: *mut u32) -> u32;
    fn AllowSetForegroundWindow(pid: u32) -> i32;
    fn SendMessageTimeoutW(h: Raw, msg: u32, wp: Wparam, lp: Lparam, flags: u32, ms: u32, result: *mut usize) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Raw;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: Raw, disposition: u32, flags: u32, template: Raw) -> Raw;
    fn CloseHandle(h: Raw) -> i32;
    fn CreateMutexW(sa: *const c_void, owned: i32, name: *const u16) -> Raw;
    fn ReleaseMutex(h: Raw) -> i32;
    fn WaitForSingleObject(h: Raw, ms: u32) -> u32;
    fn GetLastError() -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderIDList(id: *const Guid, flags: u32, token: Raw, out: *mut Raw) -> i32;
    fn SHChangeNotifyRegister(h: Raw, sources: i32, events: i32, msg: u32, n: i32, entries: *const ChangeEntry) -> u32;
    fn SHChangeNotifyDeregister(id: u32) -> i32;
    fn SHChangeNotification_Lock(change: Raw, pid: u32, ids: *mut *mut Raw, event: *mut i32) -> Raw;
    fn SHChangeNotification_Unlock(lock: Raw) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: Raw);
}

const HWND_MESSAGE: isize = -3;
const INVALID_HANDLE: isize = -1;
const WM_DEVICECHANGE: u32 = 0x0219;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_COPYDATA: u32 = 0x004A;
const WM_SHELL_CHANGED: u32 = 0x8000 + 0x31;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEQUERYREMOVE: usize = 0x8001;
const DBT_DEVICEQUERYREMOVEFAILED: usize = 0x8002;
const DBT_DEVICEREMOVEPENDING: usize = 0x8003;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
const DBT_CUSTOMEVENT: usize = 0x8006;
const DBT_DEVTYP_DEVICEINTERFACE: u32 = 5;
const DBT_DEVTYP_HANDLE: u32 = 6;
const FILE_SHARE_ALL: u32 = 7;
const OPEN_EXISTING: u32 = 3;
const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const SMTO_ABORTIFHUNG: u32 = 2;
const ERROR_ALREADY_EXISTS: u32 = 183;

const GUID_DEVINTERFACE_VOLUME: Guid = Guid(0x53F5_630D, 0xB6BF, 0x11D0, [0x94, 0xF2, 0x00, 0xA0, 0xC9, 0x1E, 0xFB, 0x8B]);
const GUID_DEVINTERFACE_WPD: Guid = Guid(0x6AC2_7878, 0xA6FA, 0x4155, [0xBA, 0x85, 0xF9, 0x8F, 0x49, 0x1D, 0x4F, 0x33]);
const FOLDERID_RECYCLE_BIN: Guid = Guid(0xB753_4046, 0x3ECB, 0x4C18, [0xBE, 0x4E, 0x64, 0xCD, 0x4C, 0xB7, 0xD6, 0xAC]);
// (ioevent.h's, written out)
const VOLUME_LOCK: Guid = Guid(0x5070_8874, 0xc9af, 0x11d1, [0x8f, 0xef, 0x00, 0xa0, 0xc9, 0xa0, 0x6d, 0x32]);
const VOLUME_LOCK_FAILED: Guid = Guid(0xae2e_ed10, 0x0ba8, 0x11d2, [0x8f, 0xfb, 0x00, 0xa0, 0xc9, 0xa0, 0x6d, 0x32]);
const VOLUME_UNLOCK: Guid = Guid(0x9a8c_3d68, 0xd0cb, 0x11d1, [0x8f, 0xef, 0x00, 0xa0, 0xc9, 0xa0, 0x6d, 0x32]);
const VOLUME_DISMOUNT: Guid = Guid(0xd16a_55e8, 0x1059, 0x11d2, [0x8f, 0xfd, 0x00, 0xa0, 0xc9, 0xa0, 0x6d, 0x32]);
const VOLUME_DISMOUNT_FAILED: Guid = Guid(0xe3c5_b178, 0x105d, 0x11d2, [0x8f, 0xfd, 0x00, 0xa0, 0xc9, 0xa0, 0x6d, 0x32]);
const VOLUME_MOUNT: Guid = Guid(0xb580_4878, 0x1a96, 0x11d2, [0x8f, 0xfd, 0x00, 0xa0, 0xc9, 0xa0, 0x6d, 0x32]);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// What happened to a registered volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeHow {
    /// asked to go (Eject, Safely remove), or locked or dismounted (chkdsk, format): its
    /// handle is closed already; the app lets go of its own
    Leaving,
    /// it stays after all (the remove refused, unlocked, mounted)
    Stays,
    /// it went
    Gone,
}

/// What the system said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// a volume registered with [`watch_volume`]
    Volume { letter: char, how: VolumeHow },
    /// a volume, a phone or a camera came or went (or media into a reader that stays)
    Devices,
    /// what is on the clipboard changed
    Clipboard,
    /// the Recycle Bin changed (through the shell)
    RecycleBin,
    /// another process's WM_COPYDATA
    CopyData { mark: usize, bytes: Vec<u8> },
}

struct Volume {
    /// the volume itself, opened with no access; null once closed (asked to go)
    handle: Raw,
    notify: Raw,
}

struct State {
    hwnd: Raw,
    media: Raw,
    handler: Box<dyn FnMut(Notice)>,
    volumes: HashMap<char, Volume>,
    devices: Vec<Raw>,
    bin: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The handler called with a notice, the state not borrowed meanwhile (it may register a
/// volume again).
fn tell(n: Notice) {
    let handler = STATE.with(|s| s.borrow_mut().as_mut().map(|st| std::mem::replace(&mut st.handler, Box::new(|_| {}))));
    let Some(mut handler) = handler else { return };
    handler(n);
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.handler = handler;
        }
    });
}

fn volume_notice(what: usize, b: &BroadcastHandle) -> Option<(char, VolumeHow)> {
    let letter = STATE.with(|s| s.borrow().as_ref().and_then(|st| st.volumes.iter().find(|(_, v)| v.notify == b.notify).map(|(l, _)| *l)))?;
    let how = match what {
        DBT_DEVICEQUERYREMOVE => VolumeHow::Leaving,
        DBT_DEVICEQUERYREMOVEFAILED => VolumeHow::Stays,
        DBT_DEVICEREMOVEPENDING | DBT_DEVICEREMOVECOMPLETE => VolumeHow::Gone,
        DBT_CUSTOMEVENT if b.event == VOLUME_LOCK || b.event == VOLUME_DISMOUNT => VolumeHow::Leaving,
        DBT_CUSTOMEVENT if [VOLUME_LOCK_FAILED, VOLUME_UNLOCK, VOLUME_DISMOUNT_FAILED, VOLUME_MOUNT].contains(&b.event) => VolumeHow::Stays,
        _ => return None,
    };
    if how == VolumeHow::Leaving {
        // its handle closed before the answer (still registered: what comes of it is told)
        STATE.with(|s| {
            if let Some(v) = s.borrow_mut().as_mut().and_then(|st| st.volumes.get_mut(&letter))
                && !v.handle.is_null()
            {
                // SAFETY: the volume's handle, ours, closed once.
                unsafe { CloseHandle(v.handle) };
                v.handle = null_mut();
            }
        });
    }
    Some((letter, how))
}

unsafe extern "system" fn proc_(h: Raw, msg: u32, wp: Wparam, lp: Lparam) -> Lresult {
    match msg {
        WM_DEVICECHANGE if lp != 0 && matches!(wp, DBT_DEVICEQUERYREMOVE | DBT_DEVICEQUERYREMOVEFAILED | DBT_DEVICEREMOVEPENDING | DBT_DEVICEREMOVECOMPLETE | DBT_CUSTOMEVENT) && {
            // SAFETY: with these events the system passes a DEV_BROADCAST_HDR.
            unsafe { (*(lp as *const BroadcastHdr)).kind == DBT_DEVTYP_HANDLE }
        } =>
        {
            // SAFETY: a DEV_BROADCAST_HANDLE, by its type, for the length of the call.
            if let Some((letter, how)) = volume_notice(wp, unsafe { &*(lp as *const BroadcastHandle) }) {
                tell(Notice::Volume { letter, how });
            }
            1
        }
        WM_DEVICECHANGE if wp == DBT_DEVICEARRIVAL || wp == DBT_DEVICEREMOVECOMPLETE => {
            tell(Notice::Devices);
            1
        }
        WM_CLIPBOARDUPDATE => {
            tell(Notice::Clipboard);
            0
        }
        WM_SHELL_CHANGED => {
            let (mut ids, mut event) = (null_mut(), 0);
            // SAFETY: the shell's notice handle and process id as it delivered them; locked and
            // let go of at once (what changed is not read: the bin is read again).
            unsafe {
                let lock = SHChangeNotification_Lock(wp as Raw, lp as u32, &mut ids, &mut event);
                if !lock.is_null() {
                    SHChangeNotification_Unlock(lock);
                }
            }
            tell(Notice::RecycleBin);
            0
        }
        WM_COPYDATA if lp != 0 => {
            // SAFETY: the sender's COPYDATASTRUCT and its bytes, alive for this call.
            let bytes = unsafe {
                let cd = &*(lp as *const CopyData);
                let data = if cd.data.is_null() || cd.size == 0 { &[][..] } else { core::slice::from_raw_parts(cd.data as *const u8, cd.size as usize) };
                (cd.mark, data.to_vec())
            };
            tell(Notice::CopyData { mark: bytes.0, bytes: bytes.1 });
            1
        }
        // SAFETY: the default for everything else.
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

unsafe extern "system" fn media_proc(h: Raw, msg: u32, wp: Wparam, lp: Lparam) -> Lresult {
    if msg == WM_DEVICECHANGE && (wp == DBT_DEVICEARRIVAL || wp == DBT_DEVICEREMOVECOMPLETE) {
        tell(Notice::Devices);
        return 1;
    }
    // SAFETY: the default for everything else.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// The thread's notice window, while it lives.
pub struct NoticeWindow(());

impl NoticeWindow {
    /// The message-only window of class `class` (what another process finds with
    /// [`find_window`]), told volumes and phones coming and going, the clipboard changing and
    /// the Recycle Bin changing; and a hidden top-level window for media put into a reader
    /// that stays (broadcast only). None when it could not be made, or one is already up on
    /// this thread.
    pub fn new(class: &str, handler: Box<dyn FnMut(Notice)>) -> Option<NoticeWindow> {
        if STATE.with(|s| s.borrow().is_some()) {
            return None;
        }
        let name = wide(class);
        let media_name = wide(&format!("{class}-media"));
        let empty = wide("");
        // SAFETY: classes of NUL-terminated names with our procedures, windows made of them;
        // registrations whose structures live for the calls; all let go of in Drop.
        let st = unsafe {
            let inst = GetModuleHandleW(null());
            let wc = WndClassW { style: 0, proc_, cls_extra: 0, wnd_extra: 0, instance: inst, icon: null_mut(), cursor: null_mut(), background: null_mut(), menu_name: null(), class_name: name.as_ptr() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(0, name.as_ptr(), empty.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE as Raw, null_mut(), inst, null_mut());
            if hwnd.is_null() {
                return None;
            }
            // volumes and phones coming and going: a message-only window hears no broadcast
            let mut devices = Vec::new();
            for g in [GUID_DEVINTERFACE_VOLUME, GUID_DEVINTERFACE_WPD] {
                let want = BroadcastInterface { size: core::mem::size_of::<BroadcastInterface>() as u32, kind: DBT_DEVTYP_DEVICEINTERFACE, reserved: 0, class: g, name: [0] };
                let n = RegisterDeviceNotificationW(hwnd, &want as *const _ as *const c_void, 0);
                if !n.is_null() {
                    devices.push(n);
                }
            }
            // media in a reader that stays: broadcast, so heard by a top-level window (never
            // shown; a tool window keeps it off the taskbar and Alt+Tab)
            let mc = WndClassW { style: 0, proc_: media_proc, cls_extra: 0, wnd_extra: 0, instance: inst, icon: null_mut(), cursor: null_mut(), background: null_mut(), menu_name: null(), class_name: media_name.as_ptr() };
            RegisterClassW(&mc);
            let media = CreateWindowExW(WS_EX_TOOLWINDOW, media_name.as_ptr(), empty.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null_mut());
            // the Recycle Bin's changes, from anything that goes through the shell
            let mut bin = 0;
            let mut id = null_mut();
            if SHGetKnownFolderIDList(&FOLDERID_RECYCLE_BIN, 0, null_mut(), &mut id) >= 0 && !id.is_null() {
                const SHCNRF_INTERRUPT: i32 = 1;
                const SHCNRF_SHELL: i32 = 2;
                const SHCNRF_NEW_DELIVERY: i32 = 0x8000;
                // create, delete, mkdir, rmdir, rename item / folder, update dir / item / image
                const EVENTS: i32 = 0x2 | 0x4 | 0x8 | 0x10 | 0x1 | 0x20000 | 0x1000 | 0x2000 | 0x8000;
                let entry = ChangeEntry { id_list: id, recursive: 1 };
                bin = SHChangeNotifyRegister(hwnd, SHCNRF_SHELL | SHCNRF_INTERRUPT | SHCNRF_NEW_DELIVERY, EVENTS, WM_SHELL_CHANGED, 1, &entry);
                if bin == 0 {
                    // a virtual folder may take the shell's own notices only
                    bin = SHChangeNotifyRegister(hwnd, SHCNRF_SHELL | SHCNRF_NEW_DELIVERY, EVENTS, WM_SHELL_CHANGED, 1, &entry);
                }
                CoTaskMemFree(id);
            }
            AddClipboardFormatListener(hwnd);
            State { hwnd, media, handler, volumes: HashMap::new(), devices, bin }
        };
        STATE.with(|s| *s.borrow_mut() = Some(st));
        Some(NoticeWindow(()))
    }

    pub fn hwnd(&self) -> Hwnd {
        STATE.with(|s| s.borrow().as_ref().map_or(Hwnd::NULL, |st| Hwnd(st.hwnd as isize)))
    }
}

impl Drop for NoticeWindow {
    fn drop(&mut self) {
        let Some(st) = STATE.with(|s| s.borrow_mut().take()) else { return };
        // SAFETY: what new() and watch_volume() made, each let go of once.
        unsafe {
            for v in st.volumes.values() {
                UnregisterDeviceNotification(v.notify);
                if !v.handle.is_null() {
                    CloseHandle(v.handle);
                }
            }
            for n in st.devices {
                UnregisterDeviceNotification(n);
            }
            if st.bin != 0 {
                SHChangeNotifyDeregister(st.bin);
            }
            RemoveClipboardFormatListener(st.hwnd);
            if !st.media.is_null() {
                DestroyWindow(st.media);
            }
            DestroyWindow(st.hwnd);
        }
    }
}

/// Opens drive `letter`'s volume with no access (nothing is read): Some when it opens.
fn open_volume(letter: char) -> Option<Raw> {
    let device = wide(&format!("\\\\.\\{letter}:"));
    // SAFETY: a NUL-terminated device name; no access asked.
    let h = unsafe { CreateFileW(device.as_ptr(), 0, FILE_SHARE_ALL, null_mut(), OPEN_EXISTING, 0, null_mut()) };
    (h as isize != INVALID_HANDLE).then_some(h)
}

/// Whether drive `letter`'s volume can be opened now (not locked).
pub fn volume_opens(letter: char) -> bool {
    open_volume(letter).map(|h| {
        // SAFETY: the handle just opened, closed once.
        unsafe { CloseHandle(h) };
    }).is_some()
}

/// Drive `letter`'s volume registered for its own notices (asked to go, locked, dismounted):
/// told as [`Notice::Volume`]. False when it could not be (no window, the volume does not
/// open), or it is already.
pub fn watch_volume(letter: char) -> bool {
    let Some(hwnd) = STATE.with(|s| s.borrow().as_ref().filter(|st| !st.volumes.contains_key(&letter)).map(|st| st.hwnd)) else { return false };
    let Some(handle) = open_volume(letter) else { return false };
    let want = BroadcastHandle { size: core::mem::size_of::<BroadcastHandle>() as u32, kind: DBT_DEVTYP_HANDLE, reserved: 0, handle, notify: null_mut(), event: Guid(0, 0, 0, [0; 8]), name_offset: 0, data: [0] };
    // SAFETY: a DEV_BROADCAST_HANDLE for our window, alive for the call.
    let notify = unsafe { RegisterDeviceNotificationW(hwnd, &want as *const _ as *const c_void, 0) };
    if notify.is_null() {
        // SAFETY: the handle just opened, closed once.
        unsafe { CloseHandle(handle) };
        return false;
    }
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.volumes.insert(letter, Volume { handle, notify });
        }
    });
    true
}

/// Drive `letter`'s volume no longer registered; its handle closed.
pub fn unwatch_volume(letter: char) {
    let Some(v) = STATE.with(|s| s.borrow_mut().as_mut().and_then(|st| st.volumes.remove(&letter))) else { return };
    // SAFETY: what watch_volume() made, let go of once.
    unsafe {
        UnregisterDeviceNotification(v.notify);
        if !v.handle.is_null() {
            CloseHandle(v.handle);
        }
    }
}

/// Whether drive `letter`'s volume is registered.
pub fn volume_watched(letter: char) -> bool {
    STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.volumes.contains_key(&letter)))
}

// ---- one instance ----

/// A named mutex owned while it lives: "the app is running".
pub struct InstanceLock(Raw);

/// What waiting on another instance's lock said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockWait {
    /// still held (the other is coming up)
    Held,
    /// the other ended: this one owns it now
    Ours,
    Failed,
}

impl InstanceLock {
    /// The mutex `name` made and owned; `already`: another process made it first (it is not
    /// owned then -- wait() for it).
    pub fn acquire(name: &str) -> Option<(InstanceLock, bool)> {
        let n = wide(name);
        // SAFETY: a NUL-terminated name; the error read right after the call.
        let (h, err) = unsafe {
            let h = CreateMutexW(null(), 1, n.as_ptr());
            (h, GetLastError())
        };
        (!h.is_null()).then(|| (InstanceLock(h), err == ERROR_ALREADY_EXISTS))
    }

    /// Waits `ms` for the other instance to let go of it.
    pub fn wait(&self, ms: u32) -> LockWait {
        // SAFETY: our mutex handle.
        match unsafe { WaitForSingleObject(self.0, ms) } {
            0 | 0x80 => LockWait::Ours,
            0x102 => LockWait::Held,
            _ => LockWait::Failed,
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // SAFETY: our mutex, released (if owned) and closed once.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// Another process's message-only window of class `class`.
pub fn find_window(class: &str) -> Option<Hwnd> {
    let c = wide(class);
    // SAFETY: a NUL-terminated class name, among message-only windows.
    let h = unsafe { FindWindowExW(HWND_MESSAGE as Raw, null_mut(), c.as_ptr(), null()) };
    (!h.is_null()).then_some(Hwnd(h as isize))
}

/// `bytes` handed to window `to` as WM_COPYDATA `mark`, that process let bring a window to the
/// front first; within `ms` (one that is stuck does not hold the caller). Whether it answered.
pub fn send_copy_data(to: Hwnd, mark: usize, bytes: &[u8], ms: u32) -> bool {
    let h = to.0 as Raw;
    let cd = CopyData { mark, size: bytes.len() as u32, data: bytes.as_ptr() as *const c_void };
    let mut pid = 0;
    let mut answer = 0usize;
    // SAFETY: the window's process id; a COPYDATASTRUCT and its bytes alive for the
    // synchronous send.
    unsafe {
        GetWindowThreadProcessId(h, &mut pid);
        AllowSetForegroundWindow(pid);
        SendMessageTimeoutW(h, WM_COPYDATA, 0, &cd as *const CopyData as Lparam, SMTO_ABORTIFHUNG, ms, &mut answer) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_data_reaches_the_window() {
        let got = std::rc::Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        let class = format!("rdil-noticewin-test-{}", std::process::id());
        let w = NoticeWindow::new(&class, Box::new(move |n| g.borrow_mut().push(n))).expect("made");
        assert!(!w.hwnd().is_null());
        let to = find_window(&class).expect("found");
        assert!(send_copy_data(to, 0x4658_4F50, b"C:\\x\0", 1000));
        assert_eq!(got.borrow().as_slice(), &[Notice::CopyData { mark: 0x4658_4F50, bytes: b"C:\\x\0".to_vec() }]);
        let (lock, already) = InstanceLock::acquire(&format!("Local\\{class}")).expect("mutex");
        assert!(!already);
        drop(lock);
        drop(w);
        assert!(find_window(&class).is_none());
    }
}
