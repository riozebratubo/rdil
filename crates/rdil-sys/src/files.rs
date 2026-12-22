//! The Windows calls rdil-files makes past std (DIL's dil_files_win32.cpp): a handle's
//! times set or kept, attributes, the ordinal compare, the reparse tag, the Recycle Bin
//! through the shell's IFileOperation (with a progress sink that refuses a delete for
//! good), the user's SID and a path's volume.

use crate::com::{Apartment, Com, Guid, Hresult, Obj, slot};
use crate::win::wide;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::os::windows::io::AsRawHandle;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetFileTime(h: isize, created: *const u64, accessed: *const u64, written: *const u64) -> i32;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn SetFileAttributesW(path: *const u16, attrs: u32) -> i32;
    fn CompareStringOrdinal(a: *const u16, an: i32, b: *const u16, bn: i32, ignore_case: i32) -> i32;
    pub(crate) fn FindFirstFileExW(name: *const u16, level: i32, data: *mut FindData, op: i32, filter: *const c_void, flags: u32) -> isize;
    fn FindClose(h: isize) -> i32;
    fn GetVolumePathNameW(path: *const u16, out: *mut u16, n: u32) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn LocalFree(p: *mut c_void) -> *mut c_void;
    fn GetSystemTimeAsFileTime(ft: *mut u64);
    fn GetFullPathNameW(name: *const u16, n: u32, out: *mut u16, file: *mut *mut u16) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(token: *mut c_void, class: i32, info: *mut c_void, len: u32, need: *mut u32) -> i32;
    fn ConvertSidToStringSidW(sid: *mut c_void, out: *mut *mut u16) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, bc: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn SHCreateDirectoryExW(hwnd: isize, path: *const u16, sa: *const c_void) -> i32;
    fn SHChangeNotify(event: i32, flags: u32, a: *const c_void, b: *const c_void);
}

/// WIN32_FIND_DATAW. Its FILETIMEs are two words each: as u64s #[repr(C)] put them at 8,
/// and every field after (the reparse tag in reserved0 among them) was read 4 bytes late
/// -- is_symlink() said no to every link (found 2026-12-17, D95).
#[repr(C)]
pub(crate) struct FindData {
    pub(crate) attrs: u32,
    pub(crate) created: [u32; 2],
    pub(crate) accessed: [u32; 2],
    pub(crate) written: [u32; 2],
    pub(crate) size_high: u32,
    pub(crate) size_low: u32,
    pub(crate) reserved0: u32,
    pub(crate) reserved1: u32,
    pub(crate) name: [u16; 260],
    pub(crate) alt: [u16; 14],
    pub(crate) extra: [u32; 3],
}

// (the real struct is 592 bytes; `extra` is room to spare)
const _: () = assert!(core::mem::offset_of!(FindData, reserved0) == 36 && core::mem::offset_of!(FindData, name) == 44);

pub const INVALID_ATTRIBUTES: u32 = u32::MAX;
pub const ATTR_READONLY: u32 = 0x1;
pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_SYSTEM: u32 = 0x4;
pub const ATTR_DIRECTORY: u32 = 0x10;
pub const ATTR_ARCHIVE: u32 = 0x20;
pub const ATTR_NORMAL: u32 = 0x80;
pub const ATTR_TEMPORARY: u32 = 0x100;
pub const ATTR_REPARSE_POINT: u32 = 0x400;
pub const ATTR_OFFLINE: u32 = 0x1000;
pub const ATTR_NOT_CONTENT_INDEXED: u32 = 0x2000;
const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

/// The attributes a program may set (what Meta keeps).
pub const SETTABLE: u32 = ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_ARCHIVE | ATTR_NOT_CONTENT_INDEXED | ATTR_TEMPORARY | ATTR_OFFLINE;

/// The file's three times (FILETIME ticks); false when they could not be set.
pub fn set_times(f: &std::fs::File, created: i64, accessed: i64, written: i64) -> bool {
    let (c, a, w) = (created as u64, accessed as u64, written as u64);
    // SAFETY: a live handle and three FILETIMEs (a little-endian u64 each).
    unsafe { SetFileTime(f.as_raw_handle() as isize, &c, &a, &w) != 0 }
}

/// Leaves the last-access time as it is for what this handle reads (FILETIME all ones).
pub fn keep_access_time(f: &std::fs::File) {
    let keep = u64::MAX;
    // SAFETY: a live handle opened with FILE_WRITE_ATTRIBUTES.
    unsafe { SetFileTime(f.as_raw_handle() as isize, null(), &keep, null()) };
}

/// GetFileAttributesW; None when there is nothing there.
pub fn attributes(path: &str) -> Option<u32> {
    let w = wide(&verbatim(path));
    // SAFETY: a NUL-terminated path.
    let a = unsafe { GetFileAttributesW(w.as_ptr()) };
    (a != INVALID_ATTRIBUTES).then_some(a)
}

pub fn set_attributes(path: &str, attrs: u32) -> bool {
    let w = wide(&verbatim(path));
    // SAFETY: as above.
    unsafe { SetFileAttributesW(w.as_ptr(), attrs) != 0 }
}

/// The read-only attribute taken off, when it is on (a write or a replace goes through).
pub fn clear_readonly(path: &str) {
    if let Some(a) = attributes(path)
        && a & ATTR_READONLY != 0
    {
        set_attributes(path, a & SETTABLE & !ATTR_READONLY);
    }
}

/// The same name, ignoring case as the file system does.
pub fn same_name(a: &str, b: &str) -> bool {
    let (x, y) = (wide(a), wide(b));
    // SAFETY: two NUL-terminated strings; CSTR_EQUAL is 2.
    unsafe { CompareStringOrdinal(x.as_ptr(), -1, y.as_ptr(), -1, 1) == 2 }
}

/// Whether `path` is itself a symbolic link (not a junction).
pub fn is_symlink(path: &str) -> bool {
    let w = wide(&verbatim(path));
    // SAFETY: FindFirstFileExW (FindExInfoBasic 1, FindExSearchNameMatch 0) fills one
    // WIN32_FIND_DATAW; closed below.
    unsafe {
        let mut fd: FindData = core::mem::zeroed();
        let h = FindFirstFileExW(w.as_ptr(), 1, &mut fd, 0, null(), 0);
        if h == -1 {
            return false;
        }
        FindClose(h);
        fd.attrs & ATTR_REPARSE_POINT != 0 && fd.reserved0 == IO_REPARSE_TAG_SYMLINK
    }
}

/// GetFullPathNameW.
pub fn full_path(path: &str) -> String {
    let w = wide(path);
    // SAFETY: sized, then filled.
    unsafe {
        let need = GetFullPathNameW(w.as_ptr(), 0, null_mut(), null_mut());
        if need == 0 {
            return path.to_string();
        }
        let mut out = vec![0u16; need as usize];
        let got = GetFullPathNameW(w.as_ptr(), need, out.as_mut_ptr(), null_mut());
        if got == 0 || got >= need {
            return path.to_string();
        }
        String::from_utf16_lossy(&out[..got as usize])
    }
}

/// A long path as the API takes it (\\?\ or \\?\UNC\); short ones as they are.
pub fn verbatim(p: &str) -> String {
    if p.encode_utf16().count() < 240 || p.starts_with("\\\\?\\") {
        return p.to_string();
    }
    let full = full_path(p).replace('/', "\\");
    match full.strip_prefix("\\\\") {
        Some(rest) => format!("\\\\?\\UNC\\{rest}"),
        None => format!("\\\\?\\{full}"),
    }
}

/// The FILETIME now.
pub fn now_filetime() -> i64 {
    let mut ft = 0u64;
    // SAFETY: a FILETIME to fill.
    unsafe { GetSystemTimeAsFileTime(&mut ft) };
    ft as i64
}

/// This user's SID as text ("S-1-5-21-...").
pub fn user_sid() -> Option<String> {
    // SAFETY: the token is closed below; the TOKEN_USER buffer is sized by the first call
    // (TokenUser is 1, TOKEN_QUERY 8); its first field is the SID pointer.
    unsafe {
        let mut tok: *mut c_void = null_mut();
        if OpenProcessToken(GetCurrentProcess(), 8, &mut tok) == 0 {
            return None;
        }
        let mut need = 0u32;
        GetTokenInformation(tok, 1, null_mut(), 0, &mut need);
        let mut buf = vec![0u64; (need as usize).div_ceil(8).max(1)];
        let mut out = None;
        if GetTokenInformation(tok, 1, buf.as_mut_ptr() as *mut c_void, need, &mut need) != 0 {
            let sid = *(buf.as_ptr() as *const *mut c_void);
            let mut text: *mut u16 = null_mut();
            if ConvertSidToStringSidW(sid, &mut text) != 0 && !text.is_null() {
                let mut n = 0;
                while *text.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(core::slice::from_raw_parts(text, n)));
                LocalFree(text as *mut c_void);
            }
        }
        CloseHandle(tok);
        out
    }
}

/// The volume's root that holds `path` ("C:\\").
pub fn volume_of(path: &str) -> Option<String> {
    let w = wide(path);
    let mut out = [0u16; 261];
    // SAFETY: a buffer of MAX_PATH + 1.
    (unsafe { GetVolumePathNameW(w.as_ptr(), out.as_mut_ptr(), 261) } != 0).then(|| {
        let n = out.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&out[..n])
    })
}

/// SHCreateDirectoryExW: the folder and the ones above it.
pub fn make_dirs(path: &str) {
    let w = wide(path);
    // SAFETY: a NUL-terminated path.
    unsafe { SHCreateDirectoryExW(0, w.as_ptr(), null()) };
}

/// Tells the shell one item went (SHCNE_DELETE) and one came (SHCNE_CREATE).
pub fn notify_moved(gone: &str, came: &str) {
    let (g, c) = (wide(gone), wide(came));
    // SAFETY: NUL-terminated paths (SHCNF_PATHW 5 | SHCNF_FLUSHNOWAIT 0x3000).
    unsafe {
        SHChangeNotify(4, 0x3005, g.as_ptr() as *const c_void, null());
        SHChangeNotify(2, 0x3005, c.as_ptr() as *const c_void, null());
    }
}

// ---- the Recycle Bin ----

const CLSID_FILE_OPERATION: Guid = Guid(0x3ad05575, 0x8857, 0x4850, [0x92, 0x77, 0x11, 0xb8, 0x5b, 0xdb, 0x8e, 0x09]);
const IID_FILE_OPERATION: Guid = Guid(0x947aab5f, 0x0a5c, 0x4c13, [0xb4, 0xd6, 0x4b, 0xf7, 0x83, 0x6f, 0xc9, 0xf8]);
const IID_SINK: Guid = Guid(0x04b0f1a7, 0x9490, 0x44bc, [0x96, 0xe1, 0x42, 0x96, 0xa3, 0x12, 0x52, 0xe2]);
const IID_SHELL_ITEM: Guid = Guid(0x43826d1e, 0xe718, 0x42ee, [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe]);
const IID_UNKNOWN: Guid = Guid(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const E_ABORT: Hresult = 0x8000_4004_u32 as i32;
const TSF_DELETE_RECYCLE_IF_POSSIBLE: u32 = 0x80;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

/// IFileOperationProgressSink, on the stack for one operation: it refuses a delete that
/// would not go to the bin, and keeps the $R path the item became.
#[repr(C)]
struct Sink {
    vtbl: *const SinkVtbl,
    refused: bool,
    in_bin: Option<String>,
}

unsafe extern "system" fn s_query(this: Obj, iid: *const Guid, out: *mut Obj) -> Hresult {
    // SAFETY: the caller's iid and out.
    unsafe {
        if *iid == IID_UNKNOWN || *iid == IID_SINK {
            *out = this;
            return 0;
        }
        *out = null_mut();
        0x8000_4002_u32 as i32
    }
}
unsafe extern "system" fn s_ref(_this: Obj) -> u32 {
    1
}
unsafe extern "system" fn s_ok0(_this: Obj) -> Hresult {
    0
}
unsafe extern "system" fn s_ok1(_this: Obj, _a: usize) -> Hresult {
    0
}
unsafe extern "system" fn s_ok2(_this: Obj, _a: usize, _b: usize) -> Hresult {
    0
}
unsafe extern "system" fn s_ok3(_this: Obj, _a: usize, _b: usize, _c: usize) -> Hresult {
    0
}
unsafe extern "system" fn s_ok4(_this: Obj, _a: usize, _b: usize, _c: usize, _d: usize) -> Hresult {
    0
}
unsafe extern "system" fn s_ok5(_this: Obj, _a: usize, _b: usize, _c: usize, _d: usize, _e: usize) -> Hresult {
    0
}
unsafe extern "system" fn s_ok6(_this: Obj, _a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize) -> Hresult {
    0
}
unsafe extern "system" fn s_pre_delete(this: Obj, flags: u32, _item: Obj) -> Hresult {
    if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE == 0 {
        // SAFETY: `this` is the Sink of the running operation.
        unsafe { (*(this as *mut Sink)).refused = true };
        return E_ABORT;
    }
    0
}
unsafe extern "system" fn s_post_delete(this: Obj, _flags: u32, _item: Obj, hr: Hresult, made: Obj) -> Hresult {
    if hr >= 0 && !made.is_null() {
        let mut p: *mut u16 = null_mut();
        // SAFETY: IShellItem::GetDisplayName (slot 5); the string freed with CoTaskMemFree.
        unsafe {
            if slot::<unsafe extern "system" fn(Obj, u32, *mut *mut u16) -> Hresult>(made, 5)(made, SIGDN_FILESYSPATH, &mut p) >= 0 && !p.is_null() {
                (*(this as *mut Sink)).in_bin = Some(crate::com::take_co_string(p));
            }
        }
    }
    0
}

// The sink's methods, by slot; the ones that only say yes take what they are given and
// look at none of it.
type Ok0 = unsafe extern "system" fn(Obj) -> Hresult;
type Ok1 = unsafe extern "system" fn(Obj, usize) -> Hresult;
type Ok2 = unsafe extern "system" fn(Obj, usize, usize) -> Hresult;
type Ok3 = unsafe extern "system" fn(Obj, usize, usize, usize) -> Hresult;
type Ok4 = unsafe extern "system" fn(Obj, usize, usize, usize, usize) -> Hresult;
type Ok5 = unsafe extern "system" fn(Obj, usize, usize, usize, usize, usize) -> Hresult;
type Ok6 = unsafe extern "system" fn(Obj, usize, usize, usize, usize, usize, usize) -> Hresult;
type Ok7 = unsafe extern "system" fn(Obj, usize, usize, usize, usize, usize, usize, usize) -> Hresult;

#[repr(C)]
struct SinkVtbl {
    query: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
    start: Ok0,
    finish: Ok1,
    pre_rename: Ok3,
    post_rename: Ok5,
    pre_move: Ok4,
    post_move: Ok6,
    pre_copy: Ok4,
    post_copy: Ok6,
    pre_delete: unsafe extern "system" fn(Obj, u32, Obj) -> Hresult,
    post_delete: unsafe extern "system" fn(Obj, u32, Obj, Hresult, Obj) -> Hresult,
    pre_new: Ok3,
    post_new: Ok7,
    progress: Ok2,
    reset: Ok0,
    pause: Ok0,
    resume: Ok0,
}

unsafe extern "system" fn s_ok7(_this: Obj, _a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize) -> Hresult {
    0
}

static SINK_VTBL: SinkVtbl = SinkVtbl {
    query: s_query,
    add_ref: s_ref,
    release: s_ref,
    start: s_ok0,
    finish: s_ok1,
    pre_rename: s_ok3,
    post_rename: s_ok5,
    pre_move: s_ok4,
    post_move: s_ok6,
    pre_copy: s_ok4,
    post_copy: s_ok6,
    pre_delete: s_pre_delete,
    post_delete: s_post_delete,
    pre_new: s_ok3,
    post_new: s_ok7,
    progress: s_ok2,
    reset: s_ok0,
    pause: s_ok0,
    resume: s_ok0,
};

/// Why a recycle did not happen.
#[derive(Debug, PartialEq, Eq)]
pub enum RecycleError {
    /// the drive has no Recycle Bin: nothing was deleted
    NoBin,
    /// stopped by the system
    Aborted,
    Failed(Hresult),
}

/// Into the Recycle Bin, no dialog; the $R path the shell says it became (None when it
/// did not say).
pub fn recycle(path: &str) -> Result<Option<String>, RecycleError> {
    let _apartment = Apartment::new();
    let op = Com::create(&CLSID_FILE_OPERATION, &IID_FILE_OPERATION, false).map_err(RecycleError::Failed)?;
    let mut sink = Sink { vtbl: &SINK_VTBL, refused: false, in_bin: None };
    let sp = &mut sink as *mut Sink as Obj;
    let w = wide(path);
    let mut item = null_mut();
    let mut cookie = 0u32;
    let mut aborted = 0i32;
    // SAFETY: IFileOperation's methods by slot; the sink outlives the operation (Unadvise
    // before it goes); the item is released by its Com.
    let hr = unsafe {
        // FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT |
        // FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE
        let mut hr = slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(op.0, 5)(op.0, 0x40 | 0x10 | 0x400 | 0x4 | 0x80000 | 0x100000);
        let mut it = None;
        if hr >= 0 {
            hr = SHCreateItemFromParsingName(w.as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut item);
            it = Com::made(hr, item).ok();
        }
        if hr >= 0 {
            hr = slot::<unsafe extern "system" fn(Obj, Obj, *mut u32) -> Hresult>(op.0, 3)(op.0, sp, &mut cookie);
        }
        if let (true, Some(i)) = (hr >= 0, &it) {
            hr = slot::<unsafe extern "system" fn(Obj, Obj, Obj) -> Hresult>(op.0, 18)(op.0, i.0, null_mut());
        }
        if hr >= 0 {
            hr = slot::<unsafe extern "system" fn(Obj) -> Hresult>(op.0, 21)(op.0);
        }
        if hr >= 0 {
            slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(op.0, 22)(op.0, &mut aborted);
        }
        if cookie != 0 {
            slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(op.0, 4)(op.0, cookie);
        }
        hr
    };
    drop(op);
    if sink.refused {
        return Err(RecycleError::NoBin);
    }
    if hr < 0 {
        return Err(RecycleError::Failed(hr));
    }
    if aborted != 0 {
        return Err(RecycleError::Aborted);
    }
    Ok(sink.in_bin)
}
