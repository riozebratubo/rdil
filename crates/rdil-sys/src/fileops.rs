//! The Win32 calls a file manager's own engines make past std (an app's src/fastops.cpp,
//! disks.cpp, sizes.cpp): CopyFile2 with its progress callback, an item deleted or its
//! attributes set through a handle of its own (a link is the link), a folder's listing with
//! reparse tags, the whole file id, the moves that do not replace, the drive's kind and seek
//! penalty, a subst drive's and a mapped drive's targets, a volume's GUID name.
//!
//! Paths are `&OsStr` (exact for any name NTFS allows, a lone surrogate too: D95), taken as
//! given -- long ones in their \\?\ form by the caller, or made so here.
//! Errors are the system's codes (GetLastError's), HRESULTs where CopyFile2 gives one.

use crate::win::wide;
use core::ffi::c_void;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use core::ptr::{null, null_mut};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::AtomicI32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileAttributesExW(path: *const u16, level: i32, data: *mut AttrData) -> i32;
    fn FindNextFileW(h: isize, data: *mut FindData) -> i32;
    fn FindClose(h: isize) -> i32;
    fn GetLastError() -> u32;
    pub(crate) fn GetFileInformationByHandleEx(h: isize, class: i32, info: *mut c_void, size: u32) -> i32;
    pub(crate) fn GetFileInformationByHandle(h: isize, info: *mut ByHandle) -> i32;
    fn SetFileInformationByHandle(h: isize, class: i32, info: *const c_void, size: u32) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn CopyFile2(src: *const u16, dst: *const u16, params: *const CopyParams) -> i32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    pub(crate) fn DeviceIoControl(h: isize, code: u32, input: *const c_void, in_size: u32, out: *mut c_void, out_size: u32, got: *mut u32, ov: *mut c_void) -> i32;
    fn GetVolumeNameForVolumeMountPointW(root: *const u16, out: *mut u16, n: u32) -> i32;
    fn GetVolumePathNameW(path: *const u16, out: *mut u16, n: u32) -> i32;
    fn QueryDosDeviceW(name: *const u16, out: *mut u16, n: u32) -> u32;
    fn FoldStringW(flags: u32, src: *const u16, n: i32, out: *mut u16, out_n: i32) -> i32;
    fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
    fn SetFileTime(h: isize, created: *const u64, accessed: *const u64, written: *const u64) -> i32;
    fn SearchPathW(path: *const u16, name: *const u16, ext: *const u16, n: u32, out: *mut u16, part: *mut *mut u16) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn EncryptFileW(path: *const u16) -> i32;
    fn DecryptFileW(path: *const u16, reserved: u32) -> i32;
}

#[link(name = "mpr")]
unsafe extern "system" {
    fn WNetGetConnectionW(local: *const u16, remote: *mut u16, n: *mut u32) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, a: *const c_void, b: *const c_void);
}

pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_FUNCTION: u32 = 1;
pub const ERROR_NOT_READY: u32 = 21;
pub const ERROR_WRITE_PROTECT: u32 = 19;
pub const ERROR_HANDLE_DISK_FULL: u32 = 39;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_BAD_NETPATH: u32 = 53;
pub const ERROR_UNEXP_NET_ERR: u32 = 59;
pub const ERROR_NETNAME_DELETED: u32 = 64;
pub const ERROR_FILE_EXISTS: u32 = 80;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_DISK_FULL: u32 = 112;
pub const ERROR_DIR_NOT_EMPTY: u32 = 145;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_NO_MORE_FILES: u32 = 18;
pub const ERROR_NETWORK_UNREACHABLE: u32 = 1231;
pub const ERROR_DISK_QUOTA_EXCEEDED: u32 = 1295;
pub const ERROR_DEV_NOT_EXIST: u32 = 55;

/// The pinned and unpinned attributes (OneDrive's "always keep" and "free up space").
pub const ATTR_PINNED: u32 = 0x0008_0000;
pub const ATTR_UNPINNED: u32 = 0x0010_0000;

/// HRESULT_FROM_WIN32.
pub const fn hresult_from_win32(e: u32) -> i32 {
    if e as i32 <= 0 { e as i32 } else { ((e & 0xFFFF) | 0x8007_0000) as i32 }
}

/// A Win32 error's code back from an HRESULT made of one (FACILITY_WIN32); None otherwise.
pub const fn win32_of(hr: i32) -> Option<u32> {
    let h = hr as u32;
    if (h >> 16) & 0x1FFF == 7 && hr < 0 { Some(h & 0xFFFF) } else { None }
}

fn last_error() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetLastError() }
}

/// A path's UTF-16, NUL-terminated; one of 240 units or more without a \\?\ prefix given
/// it (\\?\UNC\ for a share), so the wide calls take it whole.
fn w(path: &OsStr) -> Vec<u16> {
    let mut units: Vec<u16> = path.encode_wide().collect();
    let bs = u16::from(b'\\');
    let prefixed = units.len() >= 4 && units[..4] == [bs, bs, u16::from(b'?'), bs];
    if units.len() >= 240 && !prefixed {
        let head: Vec<u16> = if units.len() > 2 && units[0] == bs && units[1] == bs {
            units.drain(..2);
            "\\\\?\\UNC\\".encode_utf16().collect()
        } else {
            "\\\\?\\".encode_utf16().collect()
        };
        units.splice(0..0, head);
    }
    units.push(0);
    units
}

#[repr(C)]
#[derive(Default)]
struct AttrData {
    attrs: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    size_high: u32,
    size_low: u32,
}

/// A FILETIME's two words as ticks.
fn ticks(ft: [u32; 2]) -> u64 {
    u64::from(ft[0]) | (u64::from(ft[1]) << 32)
}

/// What GetFileAttributesExW tells of a path (a link's own, not its target's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub attrs: u32,
    pub size: u64,
    /// FILETIME ticks, UTC
    pub written: u64,
    pub created: u64,
    pub accessed: u64,
}

pub fn stat(path: &OsStr) -> Option<Stat> {
    let p = w(path);
    let mut a = AttrData::default();
    // SAFETY: a NUL-terminated path and a WIN32_FILE_ATTRIBUTE_DATA (GetFileExInfoStandard 0).
    let ok = unsafe { GetFileAttributesExW(p.as_ptr(), 0, &mut a) } != 0;
    ok.then(|| Stat { attrs: a.attrs, size: (u64::from(a.size_high) << 32) | u64::from(a.size_low), written: ticks(a.written), created: ticks(a.created), accessed: ticks(a.accessed) })
}

// WIN32_FILE_ATTRIBUTE_DATA is 36 bytes, its FILETIMEs at 4, 12 and 20 (two words each: a
// u64 would be placed at 8).
const _: () = assert!(core::mem::size_of::<AttrData>() == 36);

use crate::files::{FindData, FindFirstFileExW};

/// One entry of a folder's listing.
#[derive(Clone, Debug)]
pub struct Entry {
    /// exactly as the folder has it (a name with half of a surrogate pair, which NTFS
    /// allows, has no UTF-8 form: `name.to_str()` is None for it)
    pub name: OsString,
    pub attrs: u32,
    /// the reparse tag, when attrs has FILE_ATTRIBUTE_REPARSE_POINT
    pub tag: u32,
    pub size: u64,
    /// FILETIME ticks, UTC
    pub written: u64,
    pub created: u64,
}

impl Entry {
    /// A link or junction: what it names is elsewhere (a name surrogate). Other reparse
    /// points -- cloud placeholders, deduplicated files -- are the files themselves.
    pub fn is_surrogate(&self) -> bool {
        is_surrogate(self.attrs, self.tag)
    }
}

pub fn is_surrogate(attrs: u32, tag: u32) -> bool {
    attrs & crate::files::ATTR_REPARSE_POINT != 0 && tag & 0x2000_0000 != 0
}

fn entry_of(fd: &FindData) -> Entry {
    let n = fd.name.iter().position(|&c| c == 0).unwrap_or(fd.name.len());
    let name = OsString::from_wide(&fd.name[..n]);
    let ticks = |ft: [u32; 2]| u64::from(ft[0]) | (u64::from(ft[1]) << 32);
    Entry { name, attrs: fd.attrs, tag: fd.reserved0, size: (u64::from(fd.size_high) << 32) | u64::from(fd.size_low), written: ticks(fd.written), created: ticks(fd.created) }
}

/// The items in `dir` ("." and ".." left out), in one large fetch. A folder that is not
/// there is Err(ERROR_FILE_NOT_FOUND) or ERROR_PATH_NOT_FOUND; one that cannot be listed
/// whole, its error.
pub fn list_dir(dir: &OsStr) -> Result<Vec<Entry>, u32> {
    list_matching(dir, OsStr::new("*"))
}

/// The items of `dir` whose names match `pattern` ("New folder*"), as the file system
/// filters them; none is Err(ERROR_FILE_NOT_FOUND), as list_dir.
pub fn list_matching(dir: &OsStr, pattern: &OsStr) -> Result<Vec<Entry>, u32> {
    let mut whole = dir.to_os_string();
    if !dir.encode_wide().last().is_some_and(|c| c == u16::from(b'\\')) {
        whole.push("\\");
    }
    whole.push(pattern);
    let p = w(&whole);
    let mut out = Vec::new();
    // SAFETY: FindFirstFileExW (FindExInfoBasic 1, FindExSearchNameMatch 0,
    // FIND_FIRST_EX_LARGE_FETCH 2) fills one WIN32_FIND_DATAW a call; closed below.
    unsafe {
        let mut fd: FindData = core::mem::zeroed();
        let h = FindFirstFileExW(p.as_ptr(), 1, &mut fd, 0, null(), 2);
        if h == -1 {
            return Err(last_error());
        }
        loop {
            let e = entry_of(&fd);
            if e.name != "." && e.name != ".." {
                out.push(e);
            }
            if FindNextFileW(h, &mut fd) == 0 {
                break;
            }
        }
        let e = last_error();
        FindClose(h);
        if e != ERROR_NO_MORE_FILES {
            return Err(e);
        }
    }
    Ok(out)
}

/// The names in `dir`, each with its 8.3 short name ("" for none), "." and ".." left out
/// (FindExInfoStandard, which says the short names). Errors as list_dir.
pub fn list_names(dir: &OsStr) -> Result<Vec<(OsString, OsString)>, u32> {
    let mut whole = dir.to_os_string();
    if !dir.encode_wide().last().is_some_and(|c| c == u16::from(b'\\')) {
        whole.push("\\");
    }
    whole.push("*");
    let p = w(&whole);
    let mut out = Vec::new();
    // SAFETY: FindFirstFileExW (FindExInfoStandard 0, FindExSearchNameMatch 0,
    // FIND_FIRST_EX_LARGE_FETCH 2) fills one WIN32_FIND_DATAW a call; closed below.
    unsafe {
        let mut fd: FindData = core::mem::zeroed();
        let h = FindFirstFileExW(p.as_ptr(), 0, &mut fd, 0, null(), 2);
        if h == -1 {
            return Err(last_error());
        }
        loop {
            let e = entry_of(&fd);
            if e.name != "." && e.name != ".." {
                let n = fd.alt.iter().position(|&c| c == 0).unwrap_or(fd.alt.len());
                out.push((e.name, OsString::from_wide(&fd.alt[..n])));
            }
            if FindNextFileW(h, &mut fd) == 0 {
                break;
            }
        }
        let e = last_error();
        FindClose(h);
        if e != ERROR_NO_MORE_FILES {
            return Err(e);
        }
    }
    Ok(out)
}

/// The listing's entry of `path` itself (its reparse tag); None when it cannot be found.
pub fn entry(path: &OsStr) -> Option<Entry> {
    let p = w(path);
    // SAFETY: as list_dir, one entry.
    unsafe {
        let mut fd: FindData = core::mem::zeroed();
        let h = FindFirstFileExW(p.as_ptr(), 1, &mut fd, 0, null(), 0);
        if h == -1 {
            return None;
        }
        FindClose(h);
        Some(entry_of(&fd))
    }
}

const DELETE: u32 = 0x0001_0000;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// The item itself opened (a link is the link; a folder too), sharing all.
fn open_item(path: &OsStr, access: u32) -> Result<std::fs::File, u32> {
    let p = w(path);
    std::fs::OpenOptions::new()
        .access_mode(access)
        .share_mode(7)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(OsString::from_wide(&p[..p.len() - 1]))
        .map_err(|e| e.raw_os_error().map_or(ERROR_INVALID_FUNCTION, |c| c as u32))
}

fn raw(f: &std::fs::File) -> isize {
    f.as_raw_handle() as isize
}

/// What an item is on its volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileId {
    /// FILE_ID_INFO: the volume's serial and the whole 128-bit id (ReFS ids do not fit in
    /// 64 bits)
    Whole { volume: u64, id: [u8; 16] },
    /// a volume that does not answer FileIdInfo: BY_HANDLE_FILE_INFORMATION's 64 bits
    Old { volume: u32, high: u32, low: u32 },
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct ByHandle {
    attrs: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    volume: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    pub(crate) index_high: u32,
    pub(crate) index_low: u32,
}

pub fn file_id(path: &OsStr) -> Option<FileId> {
    let f = open_item(path, 0).ok()?;
    let mut info = [0u8; 24];
    // SAFETY: FileIdInfo (18) fills a FILE_ID_INFO: a ULONGLONG serial and a 16-byte id.
    if unsafe { GetFileInformationByHandleEx(raw(&f), 18, info.as_mut_ptr() as *mut c_void, 24) } != 0 {
        let mut id = [0u8; 16];
        id.copy_from_slice(&info[8..]);
        return Some(FileId::Whole { volume: u64::from_le_bytes(info[..8].try_into().unwrap_or([0; 8])), id });
    }
    let mut b = ByHandle::default();
    // SAFETY: a BY_HANDLE_FILE_INFORMATION to fill.
    (unsafe { GetFileInformationByHandle(raw(&f), &mut b) } != 0).then_some(FileId::Old { volume: b.volume, high: b.index_high, low: b.index_low })
}

/// FILE_BASIC_INFO: four LARGE_INTEGER times (0: left as they are) and the attributes.
#[repr(C)]
#[derive(Default)]
struct BasicInfo {
    created: i64,
    accessed: i64,
    written: i64,
    changed: i64,
    attrs: u32,
}

/// The attributes FileBasicInfo takes.
pub const SETTABLE: u32 = crate::files::SETTABLE | ATTR_PINNED | ATTR_UNPINNED;

fn set_basic(f: &std::fs::File, attrs: u32) -> bool {
    let b = BasicInfo { attrs: if attrs & SETTABLE != 0 { attrs & SETTABLE } else { crate::files::ATTR_NORMAL }, ..BasicInfo::default() };
    // SAFETY: FileBasicInfo (0) with a FILE_BASIC_INFO; zero times are left as they are.
    unsafe { SetFileInformationByHandle(raw(f), 0, &b as *const BasicInfo as *const c_void, core::mem::size_of::<BasicInfo>() as u32) != 0 }
}

/// An item's own attributes set (those FileBasicInfo takes; none left is "normal"),
/// through a handle opened on the item itself: a link is the link, never its target.
pub fn set_item_attrs(path: &OsStr, attrs: u32) -> Result<(), u32> {
    let f = open_item(path, FILE_WRITE_ATTRIBUTES)?;
    if set_basic(&f, attrs) { Ok(()) } else { Err(last_error()) }
}

/// A file, an empty folder or a link (the link itself) deleted through a handle of its own:
/// POSIX semantics (the name goes at once, even while another program holds the file) and
/// read-only ignored (Windows 10 1809+); else the plain disposition, a read-only flag taken
/// off the item's own handle first and put back when it stays. ERROR_DIR_NOT_EMPTY for a
/// folder with something in it.
pub fn delete_item(path: &OsStr) -> Result<(), u32> {
    let (f, attrs_ok) = match open_item(path, DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES) {
        Ok(f) => (f, true),
        // allowed to delete it, not to change it
        Err(ERROR_ACCESS_DENIED) => (open_item(path, DELETE)?, false),
        Err(e) => return Err(e),
    };
    // FILE_DISPOSITION_DELETE | POSIX_SEMANTICS | IGNORE_READONLY_ATTRIBUTE
    let ex: u32 = 0x1 | 0x2 | 0x10;
    // SAFETY: FileDispositionInfoEx (21) with a FILE_DISPOSITION_INFO_EX (one ULONG).
    if unsafe { SetFileInformationByHandle(raw(&f), 21, &ex as *const u32 as *const c_void, 4) } != 0 {
        return Ok(());
    }
    let mut e = last_error();
    // not there (before 1809) or not on this file system (FAT, exFAT, some shares)
    if matches!(e, ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION) {
        let mut b = BasicInfo::default();
        // SAFETY: FileBasicInfo (0) read into a FILE_BASIC_INFO.
        let ro = attrs_ok
            && unsafe { GetFileInformationByHandleEx(raw(&f), 0, &mut b as *mut BasicInfo as *mut c_void, core::mem::size_of::<BasicInfo>() as u32) } != 0
            && b.attrs & crate::files::ATTR_READONLY != 0;
        let was = b.attrs;
        if ro {
            set_basic(&f, was & !crate::files::ATTR_READONLY);
        }
        let del: u8 = 1;
        // SAFETY: FileDispositionInfo (4) with a FILE_DISPOSITION_INFO (one BOOLEAN).
        if unsafe { SetFileInformationByHandle(raw(&f), 4, &del as *const u8 as *const c_void, 1) } != 0 {
            return Ok(());
        }
        e = last_error();
        if ro {
            set_basic(&f, was);
        }
    }
    Err(e)
}

/// MoveFileExW: `replace` an item there (MOVEFILE_REPLACE_EXISTING), `write_through` on the
/// disk before it returns. Without `replace` an item there is ERROR_ALREADY_EXISTS.
pub fn move_item(from: &OsStr, to: &OsStr, replace: bool, write_through: bool) -> Result<(), u32> {
    let (f, t) = (w(from), w(to));
    let flags = u32::from(replace) | if write_through { 8 } else { 0 };
    // SAFETY: two NUL-terminated paths.
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), flags) } != 0 { Ok(()) } else { Err(last_error()) }
}

/// The 8.3 form of a path that is there ("C:\\PROGRA~1"), in the form it was asked in (long
/// form prefixes as given); None when the volume has none or it is not there.
pub fn short_path(path: &OsStr) -> Option<OsString> {
    let p = w(path);
    // SAFETY: a size query, then a buffer of that size.
    let need = unsafe { GetShortPathNameW(p.as_ptr(), null_mut(), 0) };
    if need == 0 {
        return None;
    }
    let mut buf = vec![0u16; need as usize];
    // SAFETY: the buffer holds `need` units.
    let got = unsafe { GetShortPathNameW(p.as_ptr(), buf.as_mut_ptr(), need) };
    if got == 0 || got >= need {
        return None;
    }
    Some(OsString::from_wide(&buf[..got as usize]))
}

/// Where Windows finds a program called `name` ("notepad.exe", "notepad" with `ext` ".exe"):
/// the folders it searches, in its order. None when it is nowhere.
pub fn search_path(name: &OsStr, ext: &str) -> Option<OsString> {
    let n: Vec<u16> = name.encode_wide().chain(Some(0)).collect();
    let e: Vec<u16> = ext.encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 260];
    for _ in 0..2 {
        // SAFETY: NUL-terminated name and extension; a buffer of the size said (a longer answer
        // is the size it needs, asked again).
        let got = unsafe { SearchPathW(null(), n.as_ptr(), if ext.is_empty() { null() } else { e.as_ptr() }, buf.len() as u32, buf.as_mut_ptr(), null_mut()) } as usize;
        if got == 0 {
            return None;
        }
        if got < buf.len() {
            return Some(OsString::from_wide(&buf[..got]));
        }
        buf.resize(got + 1, 0);
    }
    None
}

/// Whether `path` is a link -- a symbolic link or a junction, a name standing for another
/// item -- not merely a reparse point (a OneDrive placeholder is one too, and it is the file
/// itself).
pub fn is_name_link(path: &OsStr) -> bool {
    const NAME_SURROGATE: u32 = 0x2000_0000;
    let Ok(f) = open_item(path, FILE_READ_ATTRIBUTES) else { return false };
    let mut t = [0u32; 2]; // FILE_ATTRIBUTE_TAG_INFO: attributes, tag
    // SAFETY: FileAttributeTagInfo (9) fills the two DWORDs given.
    let ok = unsafe { GetFileInformationByHandleEx(raw(&f), 9, t.as_mut_ptr() as *mut c_void, 8) } != 0;
    ok && t[0] & 0x400 != 0 && t[1] & NAME_SURROGATE != 0
}

/// NTFS compression on (`compress`) or off, through the item's handle (`link`: the link's own,
/// not what it points to). Err: the system's error.
pub fn set_compression(path: &OsStr, compress: bool, link: bool) -> Result<(), u32> {
    const FSCTL_SET_COMPRESSION: u32 = 0x0009_C040;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    let p = w(path);
    let f = std::fs::OpenOptions::new()
        .access_mode(GENERIC_READ | GENERIC_WRITE)
        .share_mode(7)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | if link { FILE_FLAG_OPEN_REPARSE_POINT } else { 0 })
        .open(OsString::from_wide(&p[..p.len() - 1]))
        .map_err(|e| e.raw_os_error().map_or(ERROR_INVALID_FUNCTION, |c| c as u32))?;
    let format: u16 = if compress { 1 } else { 0 }; // COMPRESSION_FORMAT_DEFAULT / NONE
    let mut got = 0u32;
    // SAFETY: the format's two bytes in, nothing out.
    let ok = unsafe { DeviceIoControl(raw(&f), FSCTL_SET_COMPRESSION, &format as *const u16 as *const c_void, 2, null_mut(), 0, &mut got, null_mut()) } != 0;
    if ok { Ok(()) } else { Err(last_error()) }
}

/// EFS encryption on or off (by path: Windows does it no other way). Err: the system's error.
pub fn set_encrypted(path: &OsStr, on: bool) -> Result<(), u32> {
    let p = w(path);
    // SAFETY: a NUL-terminated path.
    let ok = unsafe { if on { EncryptFileW(p.as_ptr()) } else { DecryptFileW(p.as_ptr(), 0) } } != 0;
    if ok { Ok(()) } else { Err(last_error()) }
}

/// A cloud file's pin (CF_PIN_STATE: 0 unspecified, 1 pinned "always keep on this device", 2
/// unpinned "free up space"), the item itself (not what is inside a folder), through
/// CfSetPinState (Windows 10 1709 on). False when it could not be set.
pub fn set_pin_state(path: &OsStr, state: i32) -> bool {
    type PinFn = unsafe extern "system" fn(isize, i32, u32, *mut c_void) -> i32;
    static PIN: std::sync::OnceLock<Option<PinFn>> = std::sync::OnceLock::new();
    let f = *PIN.get_or_init(|| {
        let name: Vec<u16> = "cldapi.dll\0".encode_utf16().collect();
        // SAFETY: the system's cldapi.dll from System32, kept loaded; its export looked up by
        // name and taken as CfSetPinState's documented signature.
        unsafe {
            let m = crate::win32::LoadLibraryExW(name.as_ptr(), null_mut(), 0x800);
            if m.is_null() {
                return None;
            }
            let p = crate::win32::GetProcAddress(m, c"CfSetPinState".as_ptr());
            (!p.is_null()).then(|| core::mem::transmute::<*mut c_void, PinFn>(p))
        }
    });
    let Some(f) = f else { return false };
    let Ok(h) = open_item(path, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES) else { return false };
    // SAFETY: an open handle with attribute rights; no flags, no OVERLAPPED.
    unsafe { f(raw(&h), state, 0, null_mut()) >= 0 }
}

/// The item's dates set (FILETIME ticks; None leaves one as it is), through its own handle (a
/// link is the link). Err: the system's error.
pub fn set_item_times(path: &OsStr, created: Option<u64>, accessed: Option<u64>, written: Option<u64>) -> Result<(), u32> {
    let f = open_item(path, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)?;
    let ptr = |x: &Option<u64>| x.as_ref().map_or(null(), |v| v as *const u64);
    let (c, a, m) = (created, accessed, written);
    // SAFETY: an open handle with FILE_WRITE_ATTRIBUTES; each FILETIME given or null.
    let ok = unsafe { SetFileTime(raw(&f), ptr(&c), ptr(&a), ptr(&m)) } != 0;
    if ok { Ok(()) } else { Err(last_error()) }
}

// ---- reading a folder fast ----

/// One entry of a folder read with DirReader (FILE_FULL_DIR_INFO's fields).
#[derive(Clone, Copy, Debug)]
pub struct DirInfo<'a> {
    /// as the folder has it, "." and ".." among them
    pub name: &'a [u16],
    pub attrs: u32,
    /// EndOfFile
    pub size: i64,
    /// FILETIME ticks, UTC
    pub mtime: i64,
    pub ctime: i64,
}

/// A folder read a buffer at a time through its own handle (GetFileInformationByHandleEx's
/// FileFullDirectoryInfo): a few thousand entries a trip to the kernel.
pub struct DirReader {
    f: std::fs::File,
    /// 8-aligned for FILE_FULL_DIR_INFO's LARGE_INTEGERs
    buf: Vec<u64>,
    size: usize,
    first: bool,
    name: Vec<u16>,
}

impl DirReader {
    /// The folder opened to list (FILE_LIST_DIRECTORY, sharing all).
    pub fn open(dir: &OsStr) -> Result<DirReader, u32> {
        let p = w(dir);
        let f = std::fs::OpenOptions::new()
            .access_mode(1) // FILE_LIST_DIRECTORY
            .share_mode(7)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(OsString::from_wide(&p[..p.len() - 1]))
            .map_err(|e| e.raw_os_error().map_or(ERROR_INVALID_FUNCTION, |c| c as u32))?;
        Ok(DirReader { f, buf: vec![0; (256 << 10) / 8], size: 256 << 10, first: true, name: Vec::new() })
    }

    /// The next buffer's entries, each handed to `each`. Ok(false) at the end -- a folder
    /// with nothing at all in it (an empty drive's root, without even "." and "..") is an
    /// end, not an error. A server that refuses a buffer over 64 KB (SMB1, a few NAS boxes:
    /// "the parameter is incorrect") is asked again with 64 KB.
    pub fn next_batch(&mut self, each: &mut dyn FnMut(&DirInfo)) -> Result<bool, u32> {
        loop {
            let class = if self.first { 15 } else { 14 }; // FileFullDirectoryRestartInfo / Info
            // SAFETY: the buffer is `size` bytes (size <= its length * 8), 8-aligned.
            let ok = unsafe { GetFileInformationByHandleEx(raw(&self.f), class, self.buf.as_mut_ptr() as *mut c_void, self.size as u32) } != 0;
            if !ok {
                let e = last_error();
                if self.first && e == ERROR_INVALID_PARAMETER && self.size > 64 << 10 {
                    self.size = 64 << 10;
                    continue;
                }
                if e == ERROR_NO_MORE_FILES || (self.first && e == ERROR_FILE_NOT_FOUND) {
                    return Ok(false);
                }
                return Err(e);
            }
            self.first = false;
            break;
        }
        // the records, read from the bytes (no pointer casts): NextEntryOffset @0,
        // CreationTime @8, LastWriteTime @24, EndOfFile @40, FileAttributes @56,
        // FileNameLength @60, FileName @68
        let bytes: Vec<u8> = self.buf[..self.size / 8].iter().flat_map(|w| w.to_le_bytes()).collect();
        let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap_or([0; 4]));
        let i64_at = |o: usize| i64::from_le_bytes(bytes[o..o + 8].try_into().unwrap_or([0; 8]));
        let mut at = 0usize;
        loop {
            if at + 68 > bytes.len() {
                break;
            }
            let next = u32_at(at) as usize;
            let len = (u32_at(at + 60) as usize / 2).min((bytes.len() - at - 68) / 2);
            self.name.clear();
            self.name.extend((0..len).map(|k| u16::from_le_bytes([bytes[at + 68 + 2 * k], bytes[at + 69 + 2 * k]])));
            each(&DirInfo { name: &self.name, attrs: u32_at(at + 56), size: i64_at(at + 40), mtime: i64_at(at + 24), ctime: i64_at(at + 8) });
            if next == 0 {
                break;
            }
            at += next;
        }
        Ok(true)
    }
}

/// What Windows takes a composed letter apart into (FoldStringW, MAP_COMPOSITE): "é" ->
/// "e" + U+0301. None when it cannot say.
pub fn decompose(c: u16) -> Option<Vec<u16>> {
    let mut out = [0u16; 8];
    // SAFETY: one unit in, a buffer of 8 out.
    let n = unsafe { FoldStringW(0x40, &c, 1, out.as_mut_ptr(), 8) };
    (n > 0).then(|| out[..n as usize].to_vec())
}

// ---- CopyFile2 ----

#[repr(C)]
struct CopyParams {
    size: u32,
    flags: u32,
    cancel: *mut i32,
    progress: Option<unsafe extern "system" fn(*const c_void, *mut c_void) -> i32>,
    context: *mut c_void,
}

/// What a copy's progress callback answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyStep {
    Continue = 0,
    /// the copy cancelled, its partial file removed
    Cancel = 1,
    /// stopped: a restartable copy keeps what it has
    Stop = 2,
}

/// CopyFile2's flags.
#[derive(Clone, Copy, Debug, Default)]
pub struct CopyFlags {
    /// COPY_FILE_FAIL_IF_EXISTS
    pub fail_if_exists: bool,
    /// COPY_FILE_RESTARTABLE: the progress kept in the target, a cut-off copy carried on
    pub restartable: bool,
}

struct Ctx<'a> {
    on: &'a mut dyn FnMut(Option<u64>) -> CopyStep,
}

/// CopyFile2's callback: a finished chunk's total bytes so far, or a poll (None).
unsafe extern "system" fn on_message(msg: *const c_void, ctx: *mut c_void) -> i32 {
    // SAFETY: CopyFile2 hands back the context `copy_file` gave it, a `Ctx` on that call's
    // stack, only while that call runs; the message is a COPYFILE2_MESSAGE: its Type (an
    // int) at 0 and, for CHUNK_FINISHED (2), uliTotalBytesTransferred at 8 + 64.
    unsafe {
        let c = &mut *(ctx as *mut Ctx);
        let kind = *(msg as *const i32);
        let done = (kind == 2).then(|| *((msg as *const u8).add(72) as *const u64));
        (c.on)(done) as i32
    }
}

/// CopyFile2: attributes, times and streams come along. `on(Some(total))` after each
/// chunk (the bytes done so far of the file), `on(None)` at other moments; its answer goes
/// on, cancels or stops. `cancel` set to non-zero by any thread cancels too (its partial
/// file removed). The HRESULT (0: done).
pub fn copy_file(src: &OsStr, dst: &OsStr, flags: CopyFlags, cancel: &AtomicI32, on: &mut dyn FnMut(Option<u64>) -> CopyStep) -> i32 {
    let (s, d) = (w(src), w(dst));
    let mut ctx = Ctx { on };
    let p = CopyParams {
        size: core::mem::size_of::<CopyParams>() as u32,
        flags: u32::from(flags.fail_if_exists) | if flags.restartable { 2 } else { 0 },
        cancel: cancel.as_ptr(),
        progress: Some(on_message),
        context: &mut ctx as *mut Ctx as *mut c_void,
    };
    // SAFETY: two NUL-terminated paths; the parameters, the context and the cancel flag
    // outlive the call (the flag is an AtomicI32, which CopyFile2 reads as a BOOL while
    // other threads write it); the callback runs only inside it.
    unsafe { CopyFile2(s.as_ptr(), d.as_ptr(), &p) }
}

// ---- a server's shares ----

#[link(name = "netapi32")]
unsafe extern "system" {
    fn NetShareEnum(server: *const u16, level: u32, buf: *mut *mut u8, max: u32, read: *mut u32, total: *mut u32, resume: *mut u32) -> u32;
    fn NetApiBufferFree(buf: *mut c_void) -> u32;
}

/// SHARE_INFO_1.
#[repr(C)]
struct ShareInfo1 {
    netname: *const u16,
    kind: u32,
    remark: *const u16,
}

/// A share of a server: its name, and its type (STYPE_*: 0 a disk, 0x8000_0000 special).
pub struct Share {
    pub name: OsString,
    pub kind: u32,
}

/// The shares of `server` ("\\server"), as NetShareEnum lists them, and its NET_API
/// status (0 when all were read; what was read before a failure is kept).
pub fn net_shares(server: &OsStr) -> (Vec<Share>, u32) {
    const MAX_PREFERRED_LENGTH: u32 = u32::MAX;
    const ERROR_MORE_DATA: u32 = 234;
    let s = w(server);
    let mut out = Vec::new();
    let mut resume = 0u32;
    loop {
        let (mut buf, mut got, mut total) = (null_mut::<u8>(), 0u32, 0u32);
        // SAFETY: level 1 answers `got` SHARE_INFO_1s in a buffer the call allocated, freed
        // below once their names are copied.
        let st = unsafe { NetShareEnum(s.as_ptr(), 1, &mut buf, MAX_PREFERRED_LENGTH, &mut got, &mut total, &mut resume) };
        if (st == 0 || st == ERROR_MORE_DATA) && !buf.is_null() {
            // SAFETY: as above.
            let infos = unsafe { core::slice::from_raw_parts(buf as *const ShareInfo1, got as usize) };
            for i in infos {
                if i.netname.is_null() {
                    continue;
                }
                // SAFETY: a NUL-terminated name inside the buffer.
                let n = unsafe { (0..).take_while(|&k| *i.netname.add(k) != 0).count() };
                // SAFETY: those `n` units.
                out.push(Share { name: OsString::from_wide(unsafe { core::slice::from_raw_parts(i.netname, n) }), kind: i.kind });
            }
        }
        if !buf.is_null() {
            // SAFETY: the buffer the call gave, freed once.
            unsafe { NetApiBufferFree(buf as *mut c_void) };
        }
        if st != ERROR_MORE_DATA {
            return (out, st);
        }
    }
}

// ---- drives ----

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetVolumeInformationW(root: *const u16, label: *mut u16, label_n: u32, serial: *mut u32, max_comp: *mut u32, flags: *mut u32, fs: *mut u16, fs_n: u32) -> i32;
    fn GetDiskFreeSpaceExW(root: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32;
}

/// A volume's label (None: it did not answer; "" none given) and its space (available to
/// the caller, total; None: not known), asked with the system's "insert a disk" boxes off for
/// this thread only. A sleeping or a network drive can hold the call for seconds.
pub fn volume_space(root: &OsStr) -> (Option<OsString>, Option<(u64, u64)>) {
    const SEM_FAILCRITICALERRORS: u32 = 1;
    let r = w(root);
    let mut label = [0u16; 261];
    let (mut avail, mut total) = (0u64, 0u64);
    let mut old = 0u32;
    // SAFETY: buffers of the sizes said; this thread's error mode put back after.
    let (has, sized) = unsafe {
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut old);
        let has = GetVolumeInformationW(r.as_ptr(), label.as_mut_ptr(), 261, null_mut(), null_mut(), null_mut(), null_mut(), 0) != 0;
        let sized = GetDiskFreeSpaceExW(r.as_ptr(), &mut avail, &mut total, null_mut()) != 0;
        SetThreadErrorMode(old, null_mut());
        (has, sized)
    };
    let n = label.iter().position(|&c| c == 0).unwrap_or(label.len());
    (has.then(|| OsString::from_wide(&label[..n])), sized.then_some((avail, total)))
}

/// GetDriveTypeW of a root ("C:\"): 2 removable, 3 fixed, 4 remote, 5 CD, 6 RAM disk; 0/1
/// not known / not there.
pub fn drive_type(root: &str) -> u32 {
    let r = wide(root);
    // SAFETY: a NUL-terminated root.
    unsafe { GetDriveTypeW(r.as_ptr()) }
}

/// Whether the disk under drive `letter` seeks (a hard disk): None when it cannot be
/// asked (a volume over several disks, an odd driver).
pub fn seek_penalty(letter: char) -> Option<bool> {
    let f = std::fs::OpenOptions::new().access_mode(0).share_mode(3).open(format!("\\\\.\\{letter}:")).ok()?;
    // STORAGE_PROPERTY_QUERY: StorageDeviceSeekPenaltyProperty (7), PropertyStandardQuery
    let q: [u32; 3] = [7, 0, 0];
    // DEVICE_SEEK_PENALTY_DESCRIPTOR: Version, Size, IncursSeekPenalty
    let mut d = [0u32; 3];
    let mut got = 0u32;
    // SAFETY: IOCTL_STORAGE_QUERY_PROPERTY with its query in and its descriptor out, sized.
    let ok = unsafe { DeviceIoControl(raw(&f), 0x002D_1400, q.as_ptr() as *const c_void, 12, d.as_mut_ptr() as *mut c_void, 12, &mut got, null_mut()) } != 0;
    (ok && got >= 9).then_some(d[2] & 0xFF != 0)
}

fn os_out(buf: &[u16]) -> OsString {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..n])
}

fn wide_out(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// The volume's GUID name ("\\?\Volume{...}\") of a root.
pub fn volume_guid(root: &str) -> Option<String> {
    let r = wide(root);
    let mut out = [0u16; 64];
    // SAFETY: a NUL-terminated root and a buffer of 64.
    (unsafe { GetVolumeNameForVolumeMountPointW(r.as_ptr(), out.as_mut_ptr(), 64) } != 0).then(|| wide_out(&out))
}

/// The disks under a volume ("\\?\Volume{...}\" as volume_guid gives it), in the order
/// its extents name them, each once; None when it cannot be asked.
pub fn volume_disks(guid: &str) -> Option<Vec<u32>> {
    let dev = guid.strip_suffix('\\').unwrap_or(guid); // without its last '\' it opens the volume
    let f = std::fs::OpenOptions::new().access_mode(0).share_mode(3).open(dev).ok()?;
    // VOLUME_DISK_EXTENTS: a count (padded to 8), then 24-byte DISK_EXTENTs whose first word
    // is the disk's number; room for 32
    let mut buf = [0u64; 1 + 32 * 3];
    let mut got = 0u32;
    // SAFETY: IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS with no input and a sized, 8-aligned output.
    let ok = unsafe { DeviceIoControl(raw(&f), 0x0056_0000, null(), 0, buf.as_mut_ptr() as *mut c_void, (buf.len() * 8) as u32, &mut got, null_mut()) } != 0;
    if !ok {
        return None;
    }
    let n = (buf[0] as u32).min(32) as usize;
    let mut out = Vec::new();
    for i in 0..n {
        let disk = buf[1 + i * 3] as u32;
        if !out.contains(&disk) {
            out.push(disk);
        }
    }
    Some(out)
}

/// The volume root a path is on, of any length (as it comes back: a \\?\ path's keeps it).
pub fn volume_root(path: &OsStr) -> Option<OsString> {
    let p = w(path);
    let mut out = vec![0u16; p.len() + 2];
    // SAFETY: the root is never longer than the path asked; sized to it.
    if unsafe { GetVolumePathNameW(p.as_ptr(), out.as_mut_ptr(), out.len() as u32) } != 0 {
        return Some(os_out(&out));
    }
    out = vec![0u16; 32768];
    // SAFETY: as above, the largest buffer.
    (unsafe { GetVolumePathNameW(p.as_ptr(), out.as_mut_ptr(), out.len() as u32) } != 0).then(|| os_out(&out))
}

/// QueryDosDeviceW of a drive ("X:"): a subst drive's "\??\C:\work", a volume's
/// "\Device\HarddiskVolume3".
pub fn dos_device(drive: &str) -> Option<String> {
    let d = wide(drive);
    let mut out = vec![0u16; 1024];
    // SAFETY: a NUL-terminated name and a buffer of 1024.
    (unsafe { QueryDosDeviceW(d.as_ptr(), out.as_mut_ptr(), 1024) } != 0).then(|| wide_out(&out))
}

/// The share a mapped drive ("Z:") stands for ("\\server\share").
pub fn mapped_share(drive: &str) -> Option<String> {
    let d = wide(drive);
    let mut out = vec![0u16; 1024];
    let mut n = 1024u32;
    // SAFETY: a NUL-terminated name, a buffer and its length.
    (unsafe { WNetGetConnectionW(d.as_ptr(), out.as_mut_ptr(), &mut n) } == 0).then(|| wide_out(&out))
}

/// Explorer windows told a folder changed (SHCNE_UPDATEDIR).
pub fn notify_dir_changed(dir: &OsStr) {
    let d = w(dir);
    // SAFETY: a NUL-terminated path (SHCNF_PATHW 5 | SHCNF_FLUSHNOWAIT 0x3000).
    unsafe { SHChangeNotify(0x1000, 0x3005, d.as_ptr() as *const c_void, null()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI32;

    fn o(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    #[test]
    fn copy_delete_attrs_ids() {
        let dir = std::env::temp_dir().join(format!("rdil-fileops-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_string_lossy().into_owned();
        let a = format!("{d}\\a.bin");
        let b = format!("{d}\\b.bin");
        std::fs::write(&a, vec![7u8; 3 << 20]).unwrap();
        let stop = AtomicI32::new(0);
        let mut last = 0;
        let hr = copy_file(o(&a), o(&b), CopyFlags { fail_if_exists: true, restartable: false }, &stop, &mut |t| {
            if let Some(t) = t {
                last = t;
            }
            CopyStep::Continue
        });
        assert_eq!(hr, 0);
        assert_eq!(last, 3 << 20);
        // there already
        let hr = copy_file(o(&a), o(&b), CopyFlags { fail_if_exists: true, restartable: false }, &stop, &mut |_| CopyStep::Continue);
        assert_eq!(win32_of(hr), Some(ERROR_FILE_EXISTS));
        assert_eq!(stat(o(&b)).map(|s| s.size), Some(3 << 20));
        assert!(stat(o(&a)).unwrap().written.abs_diff(stat(o(&b)).unwrap().written) < 20_000_000);
        assert!(file_id(o(&a)).is_some() && file_id(o(&a)) != file_id(o(&b)) && file_id(o(&a)) == file_id(o(&a)));
        set_item_attrs(o(&b), crate::files::ATTR_READONLY).unwrap();
        assert!(stat(o(&b)).unwrap().attrs & crate::files::ATTR_READONLY != 0);
        assert_eq!(move_item(o(&a), o(&b), false, false), Err(ERROR_ALREADY_EXISTS));
        delete_item(o(&b)).unwrap();
        assert!(stat(o(&b)).is_none());
        let names: Vec<OsString> = list_dir(o(&d)).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec![OsString::from("a.bin")]);
        assert_eq!(delete_item(o(&d)), Err(ERROR_DIR_NOT_EMPTY));
        delete_item(o(&a)).unwrap();
        delete_item(o(&d)).unwrap();
        assert!(matches!(list_dir(o(&d)), Err(2 | 3)));
        let mut r = DirReader::open(o(&std::env::temp_dir().to_string_lossy())).unwrap();
        let mut n = 0;
        while r.next_batch(&mut |e| n += usize::from(!e.name.is_empty())).unwrap() {}
        assert!(n >= 2); // ("." and ".." at least)
        assert_eq!(decompose(0xE9), Some(vec![u16::from(b'e'), 0x301]));
        assert_eq!(hresult_from_win32(80), 0x8007_0050u32 as i32);
        let sys = std::env::var("SystemDrive").unwrap_or("C:".into()) + "\\";
        let g = volume_guid(&sys).unwrap();
        assert!(g.starts_with("\\\\?\\Volume{"), "{g}");
        assert!(volume_disks(&g).is_some_and(|d| !d.is_empty()));
        assert_eq!(drive_type(&sys), 3);
    }

    /// The reparse tag read where WIN32_FIND_DATAW has it (files.rs read it 4 bytes late
    /// until 2026-12-17): a link is a name surrogate, and is_symlink says so. A junction is
    /// made without rights; a symbolic link only where this Windows allows it.
    #[test]
    fn links_are_seen() {
        let dir = std::env::temp_dir().join(format!("rdil-fileops-links-{}", std::process::id()));
        let target = dir.join("target");
        std::fs::create_dir_all(&target).unwrap();
        let j = dir.join("junction");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&j).arg(&target).output().is_ok_and(|o| o.status.success());
        if made {
            let e = entry(j.as_os_str()).unwrap();
            assert!(e.is_surrogate(), "{:x} {:x}", e.attrs, e.tag);
            assert_eq!(e.tag, 0xA000_0003);
            assert!(!crate::files::is_symlink(&j.to_string_lossy()));
            delete_item(j.as_os_str()).unwrap();
            assert!(target.exists());
        }
        let s = dir.join("link.txt");
        std::fs::write(target.join("f.txt"), "x").unwrap();
        if std::os::windows::fs::symlink_file(target.join("f.txt"), &s).is_ok() {
            assert!(crate::files::is_symlink(&s.to_string_lossy()));
            assert!(entry(s.as_os_str()).unwrap().is_surrogate());
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(made, "no junction made");
    }
}
