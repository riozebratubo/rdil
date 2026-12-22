//! Driving the desktop from a program (Windows): synthetic input, other programs' processes
//! and windows, the shell's verbs, the session and power commands, and the notifications a
//! window gets when the display sleeps or the session locks. Safe wrappers over the Win32
//! calls, for apps that control the machine (an app's server PAL, R19).

use crate::win::{Hwnd, narrow, wide};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

type RawHwnd = *mut c_void;
type Handle = *mut c_void;

const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_EXTENDEDKEY: u32 = 0x1;
const KEYEVENTF_KEYUP: u32 = 0x2;
const KEYEVENTF_UNICODE: u32 = 0x4;
const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_TERMINATE: u32 = 0x1;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SEE_MASK_NOASYNC: u32 = 0x100;
const SEE_MASK_FLAG_NO_UI: u32 = 0x400;
const STARTF_USESHOWWINDOW: u32 = 0x1;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const HWND_BROADCAST: isize = 0xffff;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_COMMAND: u32 = 0x0111;
const SC_MONITORPOWER: usize = 0xF170;
const SC_SCREENSAVE: usize = 0xF140;
const SMTO_ABORTIFHUNG: u32 = 0x2;
const EWX_LOGOFF: u32 = 0;
const EWX_POWEROFF: u32 = 0x8;
const EWX_REBOOT: u32 = 0x2;
const EWX_FORCEIFHUNG: u32 = 0x10;
const SHTDN_REASON_MAJOR_OTHER: u32 = 0;
const TOKEN_ADJUST_PRIVILEGES: u32 = 0x20;
const TOKEN_QUERY: u32 = 0x8;
const SE_PRIVILEGE_ENABLED: u32 = 0x2;
const SHERB_NOCONFIRMATION: u32 = 0x1;
const SHERB_NOPROGRESSUI: u32 = 0x2;
const SHERB_NOSOUND: u32 = 0x4;
const NOTIFY_FOR_THIS_SESSION: u32 = 0;
const DEVICE_NOTIFY_WINDOW_HANDLE: u32 = 0;
const WTS_SESSION_INFO_EX: i32 = 25;
const WTS_SESSIONSTATE_LOCK: i32 = 0;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x200;

pub const WM_POWERBROADCAST: u32 = 0x0218;
pub const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
pub const WM_QUERYENDSESSION: u32 = 0x0011;
pub const WM_ENDSESSION: u32 = 0x0016;
pub const PBT_APMSUSPEND: usize = 0x4;
pub const PBT_APMRESUMESUSPEND: usize = 0x7;
pub const PBT_APMRESUMEAUTOMATIC: usize = 0x12;
pub const PBT_POWERSETTINGCHANGE: usize = 0x8013;
pub const WTS_SESSION_LOCK: usize = 0x7;
pub const WTS_SESSION_UNLOCK: usize = 0x8;

#[repr(C)]
#[derive(Clone, Copy)]
struct KeybdInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}

/// INPUT with its union sized for the largest member (MOUSEINPUT).
#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    kind: u32,
    ki: KeybdInput,
    _pad: [u8; 8],
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

#[repr(C)]
struct ShellExecuteInfo {
    size: u32,
    mask: u32,
    hwnd: RawHwnd,
    verb: *const u16,
    file: *const u16,
    params: *const u16,
    dir: *const u16,
    show: i32,
    inst: Handle,
    idlist: *mut c_void,
    class: *const u16,
    hkey: Handle,
    hotkey: u32,
    icon: Handle,
    process: Handle,
}

#[repr(C)]
struct StartupInfo {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    xs: u32,
    ys: u32,
    xc: u32,
    yc: u32,
    fill: u32,
    flags: u32,
    show: u16,
    r2: u16,
    r3: *mut u8,
    stdin: Handle,
    stdout: Handle,
    stderr: Handle,
}

#[repr(C)]
struct ProcessInformation {
    process: Handle,
    thread: Handle,
    pid: u32,
    tid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

#[repr(C)]
struct GuiThreadInfo {
    size: u32,
    flags: u32,
    active: RawHwnd,
    focus: RawHwnd,
    capture: RawHwnd,
    menu_owner: RawHwnd,
    move_size: RawHwnd,
    caret: RawHwnd,
    rc: [i32; 4],
}

#[repr(C)]
struct Luid {
    low: u32,
    high: i32,
}

#[repr(C)]
struct TokenPrivileges {
    count: u32,
    luid: Luid,
    attributes: u32,
}

/// GUID_CONSOLE_DISPLAY_STATE.
const CONSOLE_DISPLAY_STATE: Guid = Guid { d1: 0x6fe6_9556, d2: 0x704a, d3: 0x47a0, d4: [0x8f, 0x24, 0xc2, 0x8d, 0x93, 0x6f, 0xda, 0x47] };

#[link(name = "user32")]
unsafe extern "system" {
    fn SendInput(n: u32, inputs: *const Input, size: i32) -> u32;
    fn GetForegroundWindow() -> RawHwnd;
    fn GetWindowThreadProcessId(h: RawHwnd, pid: *mut u32) -> u32;
    fn GetKeyboardLayout(thread: u32) -> isize;
    fn VkKeyScanExW(c: u16, layout: isize) -> i16;
    fn IsWindow(h: RawHwnd) -> i32;
    fn IsWindowVisible(h: RawHwnd) -> i32;
    fn IsIconic(h: RawHwnd) -> i32;
    fn ShowWindow(h: RawHwnd, cmd: i32) -> i32;
    fn SetForegroundWindow(h: RawHwnd) -> i32;
    fn BringWindowToTop(h: RawHwnd) -> i32;
    fn AttachThreadInput(attach: u32, to: u32, on: i32) -> i32;
    fn GetGUIThreadInfo(thread: u32, info: *mut GuiThreadInfo) -> i32;
    fn SetFocus(h: RawHwnd) -> RawHwnd;
    fn LockWorkStation() -> i32;
    fn SendMessageTimeoutW(h: RawHwnd, msg: u32, wp: usize, lp: isize, flags: u32, timeout: u32, result: *mut usize) -> isize;
    fn SendMessageW(h: RawHwnd, msg: u32, wp: usize, lp: isize) -> isize;
    fn FindWindowW(class: *const u16, title: *const u16) -> RawHwnd;
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
    fn RegisterPowerSettingNotification(h: Handle, guid: *const Guid, flags: u32) -> Handle;
    fn UnregisterPowerSettingNotification(h: Handle) -> i32;
    fn DestroyWindow(h: RawHwnd) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetLastError() -> u32;
    fn MultiByteToWideChar(cp: u32, flags: u32, s: *const u8, n: i32, out: *mut u16, cap: i32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snap: Handle, e: *mut ProcessEntry) -> i32;
    fn Process32NextW(snap: Handle, e: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn QueryFullProcessImageNameW(h: Handle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn TerminateProcess(h: Handle, code: u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: *mut c_void, ta: *mut c_void, inherit: i32, flags: u32, env: *mut c_void, dir: *const u16, si: *mut StartupInfo, pi: *mut ProcessInformation) -> i32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn ExpandEnvironmentStringsW(src: *const u16, dst: *mut u16, size: u32) -> u32;
    fn GetCurrentProcess() -> Handle;
    fn GetProcessTimes(h: Handle, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn GetExitCodeProcess(h: Handle, code: *mut u32) -> i32;
    fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
    fn FormatMessageW(flags: u32, source: *const c_void, id: u32, lang: u32, buf: *mut u16, size: u32, args: *mut c_void) -> u32;
    fn K32GetProcessMemoryInfo(h: Handle, m: *mut MemoryCounters, size: u32) -> i32;
    fn GetDateFormatEx(locale: *const u16, flags: u32, date: *const crate::win32::SYSTEMTIME, format: *const u16, out: *mut u16, n: i32, calendar: *const u16) -> i32;
    fn GetTimeFormatEx(locale: *const u16, flags: u32, time: *const crate::win32::SYSTEMTIME, format: *const u16, out: *mut u16, n: i32) -> i32;
}

/// PROCESS_MEMORY_COUNTERS_EX.
#[repr(C)]
#[derive(Default)]
struct MemoryCounters {
    cb: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quota_peak_paged: usize,
    quota_paged: usize,
    quota_peak_non_paged: usize,
    quota_non_paged: usize,
    pagefile: usize,
    peak_pagefile: usize,
    private: usize,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn LookupPrivilegeValueW(system: *const u16, name: *const u16, luid: *mut Luid) -> i32;
    fn AdjustTokenPrivileges(token: Handle, disable_all: i32, new: *const TokenPrivileges, len: u32, prev: *mut c_void, ret: *mut u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfo) -> i32;
    fn SHEmptyRecycleBinW(h: RawHwnd, root: *const u16, flags: u32) -> i32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn SetSuspendState(hibernate: u8, force: u8, wake_events_disabled: u8) -> u8;
}

#[link(name = "wtsapi32")]
unsafe extern "system" {
    fn WTSRegisterSessionNotification(h: RawHwnd, flags: u32) -> i32;
    fn WTSUnRegisterSessionNotification(h: RawHwnd) -> i32;
    fn WTSQuerySessionInformationW(server: Handle, session: u32, class: i32, buf: *mut *mut u8, bytes: *mut u32) -> i32;
    fn WTSFreeMemory(p: *mut c_void);
}

fn raw(h: Hwnd) -> RawHwnd {
    h.0 as RawHwnd
}

/// The calling thread's last Win32 error.
pub fn last_error() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetLastError() }
}

/// What the system says an error code means ("The system cannot find the file specified").
pub fn error_text(code: u32) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: a buffer of the length said; no inserts.
    let n = unsafe { FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, null(), code, 0, buf.as_mut_ptr(), buf.len() as u32, null_mut()) };
    if n == 0 {
        return format!("error {code}");
    }
    narrow(&buf[..n as usize]).trim_end_matches(['\r', '\n', '.']).to_owned()
}

/// Bytes in a code page made UTF-16 (CP_OEMCP 1, 437, CP_UTF8 65001...), as Windows reads
/// them: what has no character there becomes U+FFFD.
pub fn decode_code_page(bytes: &[u8], cp: u32) -> Vec<u16> {
    if bytes.is_empty() || bytes.len() > i32::MAX as usize {
        return Vec::new();
    }
    // SAFETY: a size query, then a buffer of that size.
    let n = unsafe { MultiByteToWideChar(cp, 0, bytes.as_ptr(), bytes.len() as i32, null_mut(), 0) };
    if n <= 0 {
        return Vec::new();
    }
    let mut out = vec![0u16; n as usize];
    // SAFETY: the buffer holds the `n` units asked for.
    let got = unsafe { MultiByteToWideChar(cp, 0, bytes.as_ptr(), bytes.len() as i32, out.as_mut_ptr(), n) };
    out.truncate(got.max(0) as usize);
    out
}

/// %VARIABLES% expanded as the shell does.
pub fn expand_environment(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let src = wide(text);
    // SAFETY: a size query, then a buffer of that size.
    let need = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), null_mut(), 0) };
    if need == 0 {
        return text.to_owned();
    }
    let mut out = vec![0u16; need as usize];
    // SAFETY: as above.
    let got = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), out.as_mut_ptr(), need) };
    if got == 0 || got > need {
        return text.to_owned();
    }
    narrow(&out[..got as usize - 1])
}

// ---- input ----

/// One synthetic keyboard event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyInput {
    /// a virtual key down or up (extended keys flagged here)
    Key { vk: u16, up: bool },
    /// a UTF-16 unit typed
    Unicode { unit: u16, up: bool },
}

fn is_extended(vk: u16) -> bool {
    // Insert, Delete, Home, End, PgUp, PgDn, arrows, NumLock, PrintScreen, Divide, RCtrl,
    // RAlt, the Windows keys, Apps
    matches!(vk, 0x2D | 0x2E | 0x24 | 0x23 | 0x21 | 0x22 | 0x25..=0x28 | 0x90 | 0x2C | 0x6F | 0xA3 | 0xA5 | 0x5B | 0x5C | 0x5D)
}

fn to_input(k: KeyInput) -> Input {
    let ki = match k {
        KeyInput::Key { vk, up } => KeybdInput { vk, scan: 0, flags: (if up { KEYEVENTF_KEYUP } else { 0 }) | if is_extended(vk) { KEYEVENTF_EXTENDEDKEY } else { 0 }, time: 0, extra: 0 },
        KeyInput::Unicode { unit, up } => KeybdInput { vk: 0, scan: unit, flags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, extra: 0 },
    };
    Input { kind: INPUT_KEYBOARD, ki, _pad: [0; 8] }
}

/// The events sent; true when all were. When the system took only some (a more privileged
/// window in front), every key that went down and not up is released, so none is left stuck.
pub fn send_input(events: &[KeyInput]) -> bool {
    if events.is_empty() {
        return true;
    }
    let inputs: Vec<Input> = events.iter().copied().map(to_input).collect();
    // SAFETY: an array of INPUTs of the size said.
    let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), core::mem::size_of::<Input>() as i32) } as usize;
    if sent == inputs.len() {
        return true;
    }
    let mut held: Vec<u16> = Vec::new();
    for e in &events[..sent.min(events.len())] {
        if let KeyInput::Key { vk, up } = *e {
            match (up, held.iter().position(|&h| h == vk)) {
                (true, Some(i)) => {
                    held.remove(i);
                }
                (false, None) => held.push(vk),
                _ => {}
            }
        }
    }
    let repair: Vec<Input> = held.iter().rev().map(|&vk| to_input(KeyInput::Key { vk, up: true })).collect();
    if !repair.is_empty() {
        // SAFETY: as above.
        unsafe { SendInput(repair.len() as u32, repair.as_ptr(), core::mem::size_of::<Input>() as i32) };
    }
    false
}

/// The keyboard layout of the window in front.
pub fn foreground_layout() -> isize {
    // SAFETY: plain queries.
    unsafe {
        let w = GetForegroundWindow();
        let thread = if w.is_null() { 0 } else { GetWindowThreadProcessId(w, null_mut()) };
        GetKeyboardLayout(thread)
    }
}

/// The virtual key that makes `c` on `layout`; None when there is none (or it is past the BMP).
pub fn vk_for_char(c: char, layout: isize) -> Option<u16> {
    let unit = u16::try_from(c as u32).ok()?;
    // SAFETY: a plain query.
    let scan = unsafe { VkKeyScanExW(unit, layout) };
    (scan != -1).then_some((scan & 0xFF) as u16)
}

// ---- processes ----

/// Every process: (pid, exe file name).
pub fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // SAFETY: a snapshot walked with an entry of its own size, then closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return out;
        }
        let mut e: ProcessEntry = core::mem::zeroed();
        e.size = core::mem::size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let len = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
            out.push((e.pid, narrow(&e.exe[..len])));
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// One running process: its id, its parent's, its exe file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

/// Every process with its parent (a snapshot: a parent may have gone since).
pub fn process_table() -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    // SAFETY: as processes().
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return out;
        }
        let mut e: ProcessEntry = core::mem::zeroed();
        e.size = core::mem::size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let len = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
            out.push(ProcessInfo { pid: e.pid, parent: e.parent, exe: narrow(&e.exe[..len]) });
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// When a process started (FILETIME ticks), which names it apart from a later one given
/// the same id; None when it cannot be asked.
pub fn process_started(pid: u32) -> Option<u64> {
    // SAFETY: a handle opened, queried, closed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let (mut c, mut x, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
        let ok = GetProcessTimes(h, &mut c, &mut x, &mut k, &mut u) != 0;
        CloseHandle(h);
        ok.then_some(c)
    }
}

/// Whether the process still runs; with `started` (process_started's), only if the id still
/// belongs to the process that started then. One that cannot be opened for want of rights
/// is alive (it is there).
pub fn process_alive(pid: u32, started: Option<u64>) -> bool {
    const ERROR_ACCESS_DENIED: u32 = 5;
    const STILL_ACTIVE: u32 = 259;
    if pid == 0 {
        return false;
    }
    // SAFETY: a handle opened, queried, closed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut code = 0u32;
        let mut alive = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE;
        if alive && let Some(want) = started {
            let (mut c, mut x, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
            if GetProcessTimes(h, &mut c, &mut x, &mut k, &mut u) != 0 {
                alive = c == want;
            }
        }
        CloseHandle(h);
        alive
    }
}

/// What a process id stands for now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessState {
    /// no process has it (or it has ended)
    Gone,
    /// there, and not ours to look into
    Denied,
    /// running: its exe's file name ("an app's program") when it could be told
    Running(Option<String>),
}

/// Whether process `pid` runs, and which program it is.
/// A local date and time in the user's short date format and time without seconds ("18/12/2026
/// 14:02"). None when the system cannot say it.
pub fn user_date_time(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> Option<String> {
    const DATE_SHORTDATE: u32 = 1;
    const TIME_NOSECONDS: u32 = 2;
    let st = crate::win32::SYSTEMTIME { wYear: year as u16, wMonth: month as u16, wDay: day as u16, wHour: hour as u16, wMinute: minute as u16, ..Default::default() };
    let (mut d, mut t) = ([0u16; 64], [0u16; 64]);
    // SAFETY: buffers of the lengths said; the user's default locale (null).
    let (nd, nt) = unsafe { (GetDateFormatEx(null(), DATE_SHORTDATE, &st, null(), d.as_mut_ptr(), 64, null()), GetTimeFormatEx(null(), TIME_NOSECONDS, &st, null(), t.as_mut_ptr(), 64)) };
    (nd > 1 && nt > 1).then(|| format!("{} {}", narrow(&d[..nd as usize - 1]), narrow(&t[..nt as usize - 1])))
}

/// This process's memory: (private bytes, working set). None when it cannot be asked.
pub fn process_memory() -> Option<(u64, u64)> {
    let mut m = MemoryCounters { cb: size_of::<MemoryCounters>() as u32, ..MemoryCounters::default() };
    // SAFETY: a counters block of the size said; the pseudo handle needs no closing.
    (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb) } != 0).then_some((m.private as u64, m.working_set as u64))
}

pub fn process_state(pid: u32) -> ProcessState {
    const ERROR_ACCESS_DENIED: u32 = 5;
    const STILL_ACTIVE: u32 = 259;
    if pid == 0 {
        return ProcessState::Gone;
    }
    // SAFETY: a handle opened, queried into buffers of the sizes said, closed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return if GetLastError() == ERROR_ACCESS_DENIED { ProcessState::Denied } else { ProcessState::Gone };
        }
        let mut code = 0u32;
        let running = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE;
        let mut buf = vec![0u16; 32768];
        let mut size = buf.len() as u32;
        let named = running && QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) != 0;
        CloseHandle(h);
        if !running {
            return ProcessState::Gone;
        }
        ProcessState::Running(named.then(|| {
            let path = narrow(&buf[..size as usize]);
            path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned()
        }))
    }
}

/// A path's 8.3 short form, when the volume keeps one; None otherwise.
pub fn short_path_name(path: &str) -> Option<String> {
    let long = wide(path);
    // SAFETY: a size query, then a buffer of that size.
    let need = unsafe { GetShortPathNameW(long.as_ptr(), null_mut(), 0) };
    if need == 0 {
        return None;
    }
    let mut buf = vec![0u16; need as usize];
    // SAFETY: as above.
    let got = unsafe { GetShortPathNameW(long.as_ptr(), buf.as_mut_ptr(), need) };
    (got != 0 && got < need).then(|| narrow(&buf[..got as usize]))
}

/// The exe file name of a process; None when it cannot be asked.
pub fn image_name_of(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: a handle opened, queried into a buffer of the size said, closed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) != 0;
        CloseHandle(h);
        if !ok {
            return None;
        }
        let path = narrow(&buf[..size as usize]);
        Some(path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned())
    }
}

/// Ended outright; false when it could not be opened or refused.
pub fn terminate(pid: u32) -> bool {
    // SAFETY: a handle opened, used, closed.
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 0) != 0;
        CloseHandle(h);
        ok
    }
}

// ---- windows ----

pub fn foreground_window() -> Hwnd {
    // SAFETY: a plain query.
    Hwnd(unsafe { GetForegroundWindow() } as isize)
}

pub fn is_window(h: Hwnd) -> bool {
    // SAFETY: a plain query on any handle value.
    h.0 != 0 && unsafe { IsWindow(raw(h)) } != 0
}

pub fn is_visible(h: Hwnd) -> bool {
    // SAFETY: as above.
    unsafe { IsWindowVisible(raw(h)) != 0 }
}

/// Brought to the front, restored first when minimised; the input queues joined for the
/// moment it takes, which is what lets a background program take the foreground.
pub fn focus_window(h: Hwnd) -> bool {
    if !is_window(h) {
        return false;
    }
    // SAFETY: plain calls on window handles and thread ids; the join is undone.
    unsafe {
        if IsIconic(raw(h)) != 0 {
            ShowWindow(raw(h), 9); // SW_RESTORE
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, null_mut());
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
        let ok = SetForegroundWindow(raw(h)) != 0;
        BringWindowToTop(raw(h));
        if attached {
            AttachThreadInput(me, fg_thread, 0);
        }
        ok
    }
}

/// The control inside a window that has the keyboard (0 when it cannot be asked).
pub fn focus_control_of(h: Hwnd) -> Hwnd {
    // SAFETY: a GUITHREADINFO of its own size.
    unsafe {
        let thread = GetWindowThreadProcessId(raw(h), null_mut());
        let mut info: GuiThreadInfo = core::mem::zeroed();
        info.size = core::mem::size_of::<GuiThreadInfo>() as u32;
        if thread != 0 && GetGUIThreadInfo(thread, &mut info) != 0 { Hwnd(info.focus as isize) } else { Hwnd(0) }
    }
}

/// The keyboard given back to a control of another program's window.
pub fn restore_control_focus(control: Hwnd) {
    if !is_window(control) {
        return;
    }
    // SAFETY: the queues joined only for the call.
    unsafe {
        let target = GetWindowThreadProcessId(raw(control), null_mut());
        let me = GetCurrentThreadId();
        if target == 0 || target == me || AttachThreadInput(me, target, 1) == 0 {
            return;
        }
        SetFocus(raw(control));
        AttachThreadInput(me, target, 0);
    }
}

/// A window of this thread destroyed.
pub fn destroy_window(h: Hwnd) {
    if is_window(h) {
        // SAFETY: a window handle; DestroyWindow refuses another thread's window.
        unsafe { DestroyWindow(raw(h)) };
    }
}

/// The pid of a window's process.
pub fn window_pid(h: Hwnd) -> u32 {
    let mut pid = 0u32;
    // SAFETY: a plain query.
    unsafe { GetWindowThreadProcessId(raw(h), &mut pid) };
    pid
}

// ---- programs ----

/// ShellExecuteEx's default verb on a file, folder, document or URL; Err(the Win32 error).
pub fn shell_execute(file: &str, params: &str, dir: &str, show: i32) -> Result<(), u32> {
    let (f, p, d) = (wide(file), wide(params), wide(dir));
    let mut info = ShellExecuteInfo {
        size: core::mem::size_of::<ShellExecuteInfo>() as u32,
        mask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: null_mut(),
        verb: null(),
        file: f.as_ptr(),
        params: if params.is_empty() { null() } else { p.as_ptr() },
        dir: if dir.is_empty() { null() } else { d.as_ptr() },
        show,
        inst: null_mut(),
        idlist: null_mut(),
        class: null(),
        hkey: null_mut(),
        hotkey: 0,
        icon: null_mut(),
        process: null_mut(),
    };
    // SAFETY: a SHELLEXECUTEINFOW of its own size; the strings outlive the call.
    if unsafe { ShellExecuteExW(&mut info) } != 0 { Ok(()) } else { Err(last_error()) }
}

/// A command line started directly (no shell), hidden or shown, waited for `wait_ms` at most.
pub fn create_process(command_line: &str, hidden: bool, wait_ms: u32) -> Result<(), u32> {
    let mut cmd = wide(command_line);
    // SAFETY: zeroed structures of their own sizes; the command line is a writable buffer
    // that outlives the call; the handles are closed.
    unsafe {
        let mut si: StartupInfo = core::mem::zeroed();
        si.cb = core::mem::size_of::<StartupInfo>() as u32;
        si.flags = STARTF_USESHOWWINDOW;
        si.show = if hidden { 0 } else { 1 };
        let mut pi: ProcessInformation = core::mem::zeroed();
        if CreateProcessW(null(), cmd.as_mut_ptr(), null_mut(), null_mut(), 0, if hidden { CREATE_NO_WINDOW } else { 0 }, null_mut(), null(), &mut si, &mut pi) == 0 {
            return Err(last_error());
        }
        if wait_ms > 0 {
            WaitForSingleObject(pi.process, wait_ms);
        }
        CloseHandle(pi.process);
        CloseHandle(pi.thread);
    }
    Ok(())
}

// ---- the system ----

pub fn lock_workstation() -> bool {
    // SAFETY: a plain call.
    unsafe { LockWorkStation() != 0 }
}

fn broadcast_syscommand(cmd: usize, lp: isize) {
    let mut r = 0usize;
    // SAFETY: a broadcast with a timeout, so a hung window cannot hold it.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST as RawHwnd, WM_SYSCOMMAND, cmd, lp, SMTO_ABORTIFHUNG, 1000, &mut r) };
}

pub fn display_off() {
    broadcast_syscommand(SC_MONITORPOWER, 2);
}

pub fn start_screensaver() {
    broadcast_syscommand(SC_SCREENSAVE, 0);
}

/// Sleep, or hibernate.
pub fn suspend(hibernate: bool) -> bool {
    // SAFETY: a plain call.
    unsafe { SetSuspendState(u8::from(hibernate), 0, 0) != 0 }
}

/// What ExitWindowsEx is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEnd {
    Shutdown,
    Restart,
    Logoff,
}

/// SeShutdownPrivilege enabled for this process.
fn acquire_shutdown_privilege() -> bool {
    let name = wide("SeShutdownPrivilege");
    // SAFETY: the token opened, adjusted with a TOKEN_PRIVILEGES of one entry, closed.
    unsafe {
        let mut token: Handle = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut tp = TokenPrivileges { count: 1, luid: Luid { low: 0, high: 0 }, attributes: SE_PRIVILEGE_ENABLED };
        let mut ok = LookupPrivilegeValueW(null(), name.as_ptr(), &mut tp.luid) != 0;
        if ok {
            AdjustTokenPrivileges(token, 0, &tp, 0, null_mut(), null_mut());
            ok = GetLastError() == 0;
        }
        CloseHandle(token);
        ok
    }
}

/// The session ended, the machine shut down or restarted; Err(what to tell the user).
pub fn end_session(what: SessionEnd) -> Result<(), &'static str> {
    if what != SessionEnd::Logoff && !acquire_shutdown_privilege() {
        return Err("This account cannot shut the machine down");
    }
    let flags = match what {
        SessionEnd::Shutdown => EWX_POWEROFF,
        SessionEnd::Restart => EWX_REBOOT,
        SessionEnd::Logoff => EWX_LOGOFF,
    };
    // SAFETY: a plain call.
    if unsafe { ExitWindowsEx(flags | EWX_FORCEIFHUNG, SHTDN_REASON_MAJOR_OTHER) } != 0 { Ok(()) } else { Err("Windows refused the shutdown request") }
}

/// Win+D through the taskbar's own command.
pub fn show_desktop() -> bool {
    let class = wide("Shell_TrayWnd");
    // SAFETY: a window looked up by class and sent a command.
    unsafe {
        let tray = FindWindowW(class.as_ptr(), null());
        if tray.is_null() {
            return false;
        }
        SendMessageW(tray, WM_COMMAND, 419, 0);
    }
    true
}

pub fn empty_recycle_bin() -> bool {
    // SAFETY: every drive's bin, no UI.
    unsafe { SHEmptyRecycleBinW(null_mut(), null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) >= 0 }
}

// ---- the session and the display ----

/// The session is locked now.
pub fn session_locked() -> bool {
    // SAFETY: WTSINFOEXW read through the buffer WTS allocated, then freed. Its union is
    // 8-aligned, so level 1 starts at 8: SessionId, SessionState, then SessionFlags at 16.
    unsafe {
        let mut buf: *mut u8 = null_mut();
        let mut bytes = 0u32;
        if WTSQuerySessionInformationW(null_mut(), 0xFFFF_FFFF, WTS_SESSION_INFO_EX, &mut buf, &mut bytes) == 0 || buf.is_null() {
            return false;
        }
        let level = core::ptr::read_unaligned(buf as *const u32);
        let locked = level == 1 && bytes >= 20 && core::ptr::read_unaligned(buf.add(16) as *const i32) == WTS_SESSIONSTATE_LOCK;
        WTSFreeMemory(buf as *mut c_void);
        locked
    }
}

/// A window subscribed to the display's power state and the session's lock changes; dropped
/// unsubscribes.
pub struct PowerSubscription {
    window: Hwnd,
    display: Handle,
    session: bool,
}

impl PowerSubscription {
    /// Subscribes `window` (a top-level window: WM_POWERBROADCAST goes to those) to the
    /// console display state and its session's changes.
    pub fn new(window: Hwnd) -> PowerSubscription {
        // SAFETY: a GUID that lives for the program; a window handle.
        let display = unsafe { RegisterPowerSettingNotification(raw(window) as Handle, &CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE) };
        // SAFETY: as above.
        let session = unsafe { WTSRegisterSessionNotification(raw(window), NOTIFY_FOR_THIS_SESSION) } != 0;
        PowerSubscription { window, display, session }
    }

    pub fn display_subscribed(&self) -> bool {
        !self.display.is_null()
    }

    pub fn session_subscribed(&self) -> bool {
        self.session
    }
}

impl Drop for PowerSubscription {
    fn drop(&mut self) {
        // SAFETY: what new() registered, released once.
        unsafe {
            if !self.display.is_null() {
                UnregisterPowerSettingNotification(self.display);
            }
            if self.session {
                WTSUnRegisterSessionNotification(raw(self.window));
            }
        }
    }
}

/// A WM_POWERBROADCAST PBT_POWERSETTINGCHANGE's display state: Some(on) when the setting is
/// the console display's (0 off, 1 on, 2 dimmed: dimmed is on).
pub fn display_state_of(lparam: isize) -> Option<bool> {
    if lparam == 0 {
        return None;
    }
    // SAFETY: the system's POWERBROADCAST_SETTING for the message being handled: a GUID, a
    // DWORD length, then the data.
    unsafe {
        let p = lparam as *const u8;
        let guid = core::ptr::read_unaligned(p as *const Guid);
        let len = core::ptr::read_unaligned(p.add(16) as *const u32);
        let same = guid.d1 == CONSOLE_DISPLAY_STATE.d1 && guid.d2 == CONSOLE_DISPLAY_STATE.d2 && guid.d3 == CONSOLE_DISPLAY_STATE.d3 && guid.d4 == CONSOLE_DISPLAY_STATE.d4;
        if !same || len < 4 {
            return None;
        }
        Some(core::ptr::read_unaligned(p.add(20) as *const u32) != 0)
    }
}
