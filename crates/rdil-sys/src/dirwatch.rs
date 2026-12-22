//! What following a folder's changes takes past std (an app's src/watch.cpp, D95):
//! ReadDirectoryChangesW overlapped -- with an event of its own, or on a completion port
//! shared by many -- the volume's change journal (USN), items opened by their file id and
//! asked where they are now, and the events and waits a watch thread sleeps on.
//!
//! A read in flight writes into its reader's buffer and OVERLAPPED until it completes: both
//! are boxed (they never move), and a reader dropped with a read out takes it back and waits
//! for it first (UNSAFE_LEDGER row 32). Everything here is a safe surface; the records the
//! system writes are read from bytes.

use crate::fileops::{ByHandle, DeviceIoControl, ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, GetFileInformationByHandle, GetFileInformationByHandleEx};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};

type Handle = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn CreateEventW(sa: *mut c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn SetEvent(h: Handle) -> i32;
    fn ResetEvent(h: Handle) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn WaitForMultipleObjects(n: u32, h: *const Handle, all: i32, ms: u32) -> u32;
    fn ReadDirectoryChangesW(dir: Handle, buf: *mut c_void, len: u32, subtree: i32, filter: u32, got: *mut u32, ov: *mut Overlapped, routine: *const c_void) -> i32;
    fn GetOverlappedResult(h: Handle, ov: *mut Overlapped, got: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(h: Handle, ov: *mut Overlapped) -> i32;
    fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
    fn GetQueuedCompletionStatus(port: Handle, got: *mut u32, key: *mut usize, ov: *mut *mut Overlapped, ms: u32) -> i32;
    fn PostQueuedCompletionStatus(port: Handle, got: u32, key: usize, ov: *mut Overlapped) -> i32;
    fn GetFinalPathNameByHandleW(h: Handle, out: *mut u16, n: u32, flags: u32) -> u32;
    fn OpenFileById(hint: Handle, id: *const IdDescriptor, access: u32, share: u32, sa: *mut c_void, flags: u32) -> Handle;
    fn GetVolumeInformationW(root: *const u16, name: *mut u16, name_n: u32, serial: *mut u32, max: *mut u32, flags: *mut u32, fs: *mut u16, fs_n: u32) -> i32;
}

const INFINITE: u32 = u32::MAX;
const INVALID: Handle = -1isize as Handle;
const FILE_LIST_DIRECTORY: u32 = 1;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub const ERROR_NOTIFY_ENUM_DIR: u32 = 1022;
pub const ERROR_OPERATION_ABORTED: u32 = 995;
pub const ERROR_IO_INCOMPLETE: u32 = 996;
pub const ERROR_JOURNAL_DELETE_IN_PROGRESS: u32 = 1178;
pub const ERROR_JOURNAL_NOT_ACTIVE: u32 = 1179;
pub const ERROR_JOURNAL_ENTRY_DELETED: u32 = 1181;
pub const ERROR_GEN_FAILURE: u32 = 31;

/// FILE_NOTIFY_CHANGE_*.
pub const CHANGE_FILE_NAME: u32 = 0x1;
pub const CHANGE_DIR_NAME: u32 = 0x2;
pub const CHANGE_ATTRIBUTES: u32 = 0x4;
pub const CHANGE_SIZE: u32 = 0x8;
pub const CHANGE_LAST_WRITE: u32 = 0x10;
pub const CHANGE_CREATION: u32 = 0x40;

/// FILE_ACTION_*.
pub const ACTION_ADDED: u32 = 1;
pub const ACTION_REMOVED: u32 = 2;
pub const ACTION_MODIFIED: u32 = 3;
pub const ACTION_RENAMED_OLD_NAME: u32 = 4;
pub const ACTION_RENAMED_NEW_NAME: u32 = 5;

fn last_error() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetLastError() }
}

fn raw(f: &std::fs::File) -> Handle {
    f.as_raw_handle()
}

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: usize,
}

// ---- events and waits ----

/// An event a watch thread waits on (CreateEventW).
pub struct WaitEvent(Handle);

// SAFETY: an event handle may be set and waited on from any thread.
unsafe impl Send for WaitEvent {}
// SAFETY: as above; SetEvent is thread-safe.
unsafe impl Sync for WaitEvent {}

impl WaitEvent {
    /// `manual`: stays set until reset (else one wait takes it).
    pub fn new(manual: bool) -> Option<WaitEvent> {
        // SAFETY: an unnamed event.
        let h = unsafe { CreateEventW(null_mut(), i32::from(manual), 0, null()) };
        (!h.is_null()).then_some(WaitEvent(h))
    }
    pub fn set(&self) {
        // SAFETY: the event this made.
        unsafe { SetEvent(self.0) };
    }
    pub fn reset(&self) {
        // SAFETY: as above.
        unsafe { ResetEvent(self.0) };
    }
}

impl Drop for WaitEvent {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// What wait_any() waits on.
pub enum Waitable<'a> {
    Event(&'a WaitEvent),
    /// a reader's read (its own event: ChangeReader::open with `event`)
    Read(&'a ChangeReader),
}

/// Until one of `what` is set (its index), or `ms` pass (None; no limit: never None).
pub fn wait_any(what: &[Waitable], ms: Option<u32>) -> Option<usize> {
    let hs: Vec<Handle> = what
        .iter()
        .map(|w| match w {
            Waitable::Event(e) => e.0,
            Waitable::Read(r) => r.event.as_ref().map_or(null_mut(), |e| e.0),
        })
        .collect();
    // SAFETY: live handles, as many as said.
    let r = unsafe { WaitForMultipleObjects(hs.len() as u32, hs.as_ptr(), 0, ms.unwrap_or(INFINITE)) };
    ((r as usize) < hs.len()).then_some(r as usize)
}

// ---- the change reader ----

/// A folder opened for its changes, with a buffer and the read that may be out on it.
pub struct ChangeReader {
    f: std::fs::File,
    buf: Box<[u64]>,
    ov: Box<Overlapped>,
    event: Option<WaitEvent>,
    reading: bool,
}

// SAFETY: the reader is used by one thread at a time (moved whole to a watch's thread or the
// pool's); its handle, buffer and OVERLAPPED belong to it alone.
unsafe impl Send for ChangeReader {}

impl ChangeReader {
    /// `dir` opened to list its changes (overlapped; sharing all). `buffer_bytes`: the
    /// system's buffer (64 KB the most a share takes). `event`: its reads complete on an
    /// event of its own (wait_any); else on a Port it is added to.
    pub fn open(dir: &OsStr, buffer_bytes: usize, event: bool) -> Result<ChangeReader, u32> {
        let f = std::fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .share_mode(7)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(dir)
            .map_err(|e| e.raw_os_error().map_or(ERROR_INVALID_FUNCTION, |c| c as u32))?;
        let event = if event { Some(WaitEvent::new(true).ok_or_else(last_error)?) } else { None };
        let mut ov = Box::new(Overlapped::default());
        ov.event = event.as_ref().map_or(0, |e| e.0 as usize);
        Ok(ChangeReader { f, buf: vec![0u64; buffer_bytes.div_ceil(8)].into_boxed_slice(), ov, event, reading: false })
    }

    /// The next read. The system's error when the folder can no longer be watched.
    pub fn issue(&mut self, subtree: bool, filter: u32) -> Result<(), u32> {
        if self.reading {
            return Ok(());
        }
        if let Some(e) = &self.event {
            e.reset();
        }
        // SAFETY: the buffer and the OVERLAPPED are boxed and outlive the read (Drop takes
        // it back and waits for it).
        let ok = unsafe { ReadDirectoryChangesW(raw(&self.f), self.buf.as_mut_ptr() as *mut c_void, (self.buf.len() * 8) as u32, i32::from(subtree), filter, null_mut(), &mut *self.ov, null()) } != 0;
        self.reading = ok;
        if ok { Ok(()) } else { Err(last_error()) }
    }

    pub fn reading(&self) -> bool {
        self.reading
    }

    /// The read out, as it stands: None still out (with `wait` false); Some(Ok(bytes)) --
    /// 0: more than the buffer held (ERROR_NOTIFY_ENUM_DIR); Some(Err(e)) it failed.
    pub fn result(&mut self, wait: bool) -> Option<Result<u32, u32>> {
        if !self.reading {
            return None;
        }
        let mut got = 0u32;
        // SAFETY: the OVERLAPPED of the read out on this handle.
        let ok = unsafe { GetOverlappedResult(raw(&self.f), &mut *self.ov, &mut got, i32::from(wait)) } != 0;
        if !ok {
            let e = last_error();
            if e == ERROR_IO_INCOMPLETE {
                return None;
            }
            self.reading = false;
            return Some(if e == ERROR_NOTIFY_ENUM_DIR { Ok(0) } else { Err(e) });
        }
        self.reading = false;
        Some(Ok(got))
    }

    /// A read the port said came back (its token): it is no longer out.
    pub fn completed(&mut self) {
        self.reading = false;
    }

    /// The read out taken back; returns once it has come back (its result dropped).
    pub fn cancel(&mut self) {
        if self.reading {
            // SAFETY: the OVERLAPPED of the read out; then waited for.
            unsafe { CancelIoEx(raw(&self.f), &mut *self.ov) };
            let mut got = 0u32;
            // SAFETY: as above.
            unsafe { GetOverlappedResult(raw(&self.f), &mut *self.ov, &mut got, 1) };
            self.reading = false;
        }
    }

    /// The read out taken back without waiting: it comes back aborted on its port.
    pub fn cancel_soon(&mut self) {
        if self.reading {
            // SAFETY: the OVERLAPPED of the read out.
            unsafe { CancelIoEx(raw(&self.f), &mut *self.ov) };
        }
    }

    /// What its port's completions name it by.
    pub fn token(&self) -> usize {
        &*self.ov as *const Overlapped as usize
    }

    /// The records the last read brought (`got` bytes): each change's FILE_ACTION_* and its
    /// path under the folder, as UTF-16 units.
    pub fn records(&self, got: u32) -> Vec<(u32, Vec<u16>)> {
        let n = (got as usize).min(self.buf.len() * 8);
        let bytes: Vec<u8> = self.buf.iter().flat_map(|w| w.to_le_bytes()).take(n).collect();
        let u32_at = |o: usize| bytes.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let mut out = Vec::new();
        let mut at = 0usize;
        while at + 12 <= bytes.len() {
            let next = u32_at(at) as usize;
            let len = (u32_at(at + 8) as usize / 2).min((bytes.len() - at - 12) / 2);
            let name: Vec<u16> = (0..len).map(|k| u16::from_le_bytes([bytes[at + 12 + 2 * k], bytes[at + 13 + 2 * k]])).collect();
            out.push((u32_at(at + 4), name));
            if next == 0 {
                break;
            }
            at += next;
        }
        out
    }

    /// Where the folder is now, as the system names it ("\\?\D:\a\b").
    pub fn final_path(&self) -> Option<OsString> {
        final_path(&self.f)
    }

    /// Its file ids: the 64-bit index and the whole FILE_ID_INFO id.
    pub fn ids(&self) -> Option<(u64, Option<[u8; 16]>)> {
        ids_of(&self.f)
    }
}

impl Drop for ChangeReader {
    fn drop(&mut self) {
        self.cancel(); // (the system writes into the buffer until the read is back)
    }
}

// ---- the completion port ----

/// A completion port many readers' reads complete on (one thread serves them all).
pub struct Port(Handle);

// SAFETY: a completion port may be posted to and waited on from any thread.
unsafe impl Send for Port {}
// SAFETY: as above.
unsafe impl Sync for Port {}

/// What Port::wait() brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortEvent {
    Timeout,
    /// a post(): something to look at
    Woken,
    /// a read came back: its reader's token, and its bytes (Ok(0): more than the buffer
    /// held) or the system's error
    Read(usize, Result<u32, u32>),
}

impl Port {
    pub fn new() -> Option<Port> {
        // SAFETY: a new port, for one thread.
        let h = unsafe { CreateIoCompletionPort(INVALID, null_mut(), 0, 1) };
        (!h.is_null()).then_some(Port(h))
    }

    /// The reader's reads complete here from now on (before its first issue()).
    pub fn add(&self, r: &ChangeReader) -> Result<(), u32> {
        // SAFETY: the reader's handle, opened overlapped.
        let ok = !unsafe { CreateIoCompletionPort(raw(&r.f), self.0, 1, 0) }.is_null();
        if ok { Ok(()) } else { Err(last_error()) }
    }

    pub fn post(&self) {
        // SAFETY: a wake-up with no OVERLAPPED.
        unsafe { PostQueuedCompletionStatus(self.0, 0, 0, null_mut()) };
    }

    /// The next completion, or a post, or None after `ms` (None: no limit).
    pub fn wait(&self, ms: Option<u32>) -> PortEvent {
        let (mut got, mut key, mut ov) = (0u32, 0usize, null_mut::<Overlapped>());
        // SAFETY: out-parameters to fill.
        let ok = unsafe { GetQueuedCompletionStatus(self.0, &mut got, &mut key, &mut ov, ms.unwrap_or(INFINITE)) } != 0;
        let err = if ok { 0 } else { last_error() };
        if ov.is_null() {
            return if ok { PortEvent::Woken } else { PortEvent::Timeout };
        }
        let r = if ok {
            Ok(got)
        } else if err == ERROR_NOTIFY_ENUM_DIR {
            Ok(0)
        } else {
            Err(err)
        };
        PortEvent::Read(ov as usize, r)
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { CloseHandle(self.0) };
    }
}

// ---- items by id ----

fn final_path(f: &std::fs::File) -> Option<OsString> {
    let mut out = vec![0u16; 1024];
    loop {
        // SAFETY: a buffer and its length (FILE_NAME_NORMALIZED | VOLUME_NAME_DOS: 0).
        let n = unsafe { GetFinalPathNameByHandleW(raw(f), out.as_mut_ptr(), out.len() as u32, 0) } as usize;
        if n == 0 {
            return None;
        }
        if n < out.len() {
            return Some(OsString::from_wide(&out[..n]));
        }
        out = vec![0u16; n + 1];
    }
}

fn ids_of(f: &std::fs::File) -> Option<(u64, Option<[u8; 16]>)> {
    let mut b = ByHandle::default();
    // SAFETY: a BY_HANDLE_FILE_INFORMATION to fill.
    if unsafe { GetFileInformationByHandle(raw(f) as isize, &mut b) } == 0 {
        return None;
    }
    let fid = (u64::from(b.index_high) << 32) | u64::from(b.index_low);
    let mut info = [0u8; 24];
    // SAFETY: FileIdInfo (18): a ULONGLONG serial and a 16-byte id.
    let whole = (unsafe { GetFileInformationByHandleEx(raw(f) as isize, 18, info.as_mut_ptr() as *mut c_void, 24) } != 0).then(|| {
        let mut id = [0u8; 16];
        id.copy_from_slice(&info[8..]);
        id
    });
    Some((fid, whole))
}

/// A drive's root folder ("D:\") opened for its attributes only: what items are opened by
/// id through, and the change journal asked through.
pub fn open_root(drive: char) -> Result<std::fs::File, u32> {
    std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(7)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(format!("{drive}:\\"))
        .map_err(|e| e.raw_os_error().map_or(ERROR_INVALID_FUNCTION, |c| c as u32))
}

/// FILE_ID_DESCRIPTOR: its size, the kind of id, and the id (8 or 16 bytes).
#[repr(C)]
struct IdDescriptor {
    size: u32,
    kind: i32,
    id: [u64; 2],
}

/// The item with that id on `hint`'s volume, opened for its attributes (a link is the link).
fn open_by(hint: &std::fs::File, kind: i32, id: [u64; 2]) -> Option<std::fs::File> {
    let d = IdDescriptor { size: core::mem::size_of::<IdDescriptor>() as u32, kind, id };
    // SAFETY: a live volume handle and a filled descriptor.
    let h = unsafe { OpenFileById(raw(hint), &d, FILE_READ_ATTRIBUTES, 7, null_mut(), FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT) };
    if h == INVALID || h.is_null() {
        return None;
    }
    // SAFETY: a handle this call just opened, owned by the File from here on.
    Some(unsafe { std::fs::File::from_raw_handle(h) })
}

/// Where the item with 64-bit file id `fid` is now ("\\?\D:\a\b"); None when it is gone.
pub fn path_by_id(hint: &std::fs::File, fid: u64) -> Option<OsString> {
    final_path(&open_by(hint, 0, [fid, 0])?)
}

/// The same by the whole id (FILE_ID_INFO's: ReFS ids do not fit in 64 bits).
pub fn path_by_id128(hint: &std::fs::File, fid: &[u8; 16]) -> Option<OsString> {
    let lo = u64::from_le_bytes(fid[..8].try_into().unwrap_or([0; 8]));
    let hi = u64::from_le_bytes(fid[8..].try_into().unwrap_or([0; 8]));
    final_path(&open_by(hint, 2, [lo, hi])?)
}

/// The name of the item with that id (the last part of its path from the volume's root,
/// which names no link above it); None when it is gone or cannot be opened.
pub fn leaf_by_id(hint: &std::fs::File, fid: u64) -> Option<Vec<u16>> {
    let f = open_by(hint, 0, [fid, 0])?;
    let mut buf = vec![0u32; (4 + 2 * 32768) / 4 + 1];
    // SAFETY: FileNameInfo (2): a length, then the name, in a buffer of that many bytes.
    if unsafe { GetFileInformationByHandleEx(raw(&f) as isize, 2, buf.as_mut_ptr() as *mut c_void, (buf.len() * 4) as u32) } == 0 {
        return None;
    }
    let len = (buf[0] as usize / 2).min((buf.len() - 1) * 2);
    let units: Vec<u16> = buf[1..].iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).take(len).collect();
    let cut = units.iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |c| c + 1);
    Some(units[cut..].to_vec())
}

/// The volume's FILE_* flags (FILE_FILE_COMPRESSION 0x10, FILE_SUPPORTS_ENCRYPTION 0x20000...)
/// by its root ("C:\\", a long-form root); 0 when it cannot be asked.
pub fn volume_flags(root: &std::ffi::OsStr) -> u32 {
    use std::os::windows::ffi::OsStrExt;
    let r: Vec<u16> = root.encode_wide().chain(Some(0)).collect();
    let mut flags = 0u32;
    // SAFETY: a NUL-terminated root; the flags written.
    let ok = unsafe { GetVolumeInformationW(r.as_ptr(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0) } != 0;
    if ok { flags } else { 0 }
}

/// The volume's file system's name ("NTFS", "ReFS", "FAT32") of a root ("D:\").
pub fn file_system(root: &str) -> Option<String> {
    let r: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
    let mut fs = [0u16; 261];
    // SAFETY: a root and a buffer of MAX_PATH + 1 for the name.
    let ok = unsafe { GetVolumeInformationW(r.as_ptr(), null_mut(), 0, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), 261) } != 0;
    ok.then(|| {
        let n = fs.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&fs[..n])
    })
}

// ---- the change journal ----

/// Whether the volume `root` is on keeps a change journal: its id and where its next
/// record goes.
pub fn query_journal(root: &std::fs::File) -> Option<(u64, i64)> {
    let mut jd = [0u64; 7]; // USN_JOURNAL_DATA_V0
    let mut got = 0u32;
    // SAFETY: FSCTL_QUERY_USN_JOURNAL, no input, a USN_JOURNAL_DATA_V0 out.
    let ok = unsafe { DeviceIoControl(raw(root) as isize, 0x0009_00F4, null(), 0, jd.as_mut_ptr() as *mut c_void, 56, &mut got, null_mut()) } != 0;
    ok.then_some((jd[0], jd[2] as i64))
}

/// One waiting read of the change journal from `start` (FSCTL_READ_UNPRIVILEGED_USN_JOURNAL:
/// no administrator rights; it waits until something is there). The bytes: where the next
/// read starts (a USN), then the records (USN_RECORD_V2 and later).
pub fn read_journal(root: &std::fs::File, start: i64, journal: u64, buf: &mut Vec<u64>) -> Result<Vec<u8>, u32> {
    if buf.len() < (64 << 10) / 8 {
        buf.resize((64 << 10) / 8, 0);
    }
    // READ_USN_JOURNAL_DATA_V0: StartUsn, ReasonMask (all), ReturnOnlyOnClose 0, Timeout 0,
    // BytesToWaitFor 1, UsnJournalID
    let req: [u64; 5] = [start as u64, 0xFFFF_FFFF, 0, 1, journal];
    let mut got = 0u32;
    // SAFETY: the request in, an 8-aligned buffer out, sized.
    let ok = unsafe { DeviceIoControl(raw(root) as isize, 0x0009_03AB, req.as_ptr() as *const c_void, 40, buf.as_mut_ptr() as *mut c_void, (buf.len() * 8) as u32, &mut got, null_mut()) } != 0;
    if !ok {
        return Err(last_error());
    }
    Ok(buf.iter().flat_map(|w| w.to_le_bytes()).take(got as usize).collect())
}

/// Every read out on `f` (another thread's waiting journal read) taken back: it fails with
/// ERROR_OPERATION_ABORTED.
pub fn cancel_reads(f: &std::fs::File) {
    // SAFETY: a live handle; every I/O on it.
    unsafe { CancelIoEx(raw(f), null_mut()) };
}

/// A journal record (USN_RECORD_V2), read from bytes.
#[derive(Clone, Copy, Debug)]
pub struct UsnRecord {
    pub major: u16,
    pub file: u64,
    pub parent: u64,
    pub reason: u32,
    pub attrs: u32,
}

pub const USN_REASON_FILE_CREATE: u32 = 0x100;
pub const USN_REASON_FILE_DELETE: u32 = 0x200;
pub const USN_REASON_RENAME_OLD_NAME: u32 = 0x1000;
pub const USN_REASON_RENAME_NEW_NAME: u32 = 0x2000;

/// The records of a read_journal() answer (after its first 8 bytes), in order; a record
/// cut short ends them.
pub fn usn_records(bytes: &[u8]) -> Vec<UsnRecord> {
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap_or([0; 4]));
    let u64_at = |o: usize| u64::from_le_bytes(bytes[o..o + 8].try_into().unwrap_or([0; 8]));
    let mut out = Vec::new();
    let mut off = 8usize;
    while off + 64 <= bytes.len() {
        let len = u32_at(off) as usize;
        if len == 0 || off + len > bytes.len() {
            break;
        }
        out.push(UsnRecord { major: u16_at(off + 4), file: u64_at(off + 8), parent: u64_at(off + 16), reason: u32_at(off + 40), attrs: u32_at(off + 52) });
        off += len;
    }
    out
}

/// The USN a read_journal() answer says the next read starts at.
pub fn next_usn(bytes: &[u8]) -> Option<i64> {
    bytes.get(..8).map(|b| i64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
}

/// ERROR_NOT_SUPPORTED, for a drive with no journal.
pub const NOT_SUPPORTED: u32 = ERROR_NOT_SUPPORTED;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_heard_and_an_item_found_by_id() {
        let dir = std::env::temp_dir().join(format!("rdil-dirwatch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = ChangeReader::open(dir.as_os_str(), 64 << 10, true).unwrap();
        r.issue(false, CHANGE_FILE_NAME | CHANGE_LAST_WRITE).unwrap();
        std::fs::write(dir.join("new.txt"), "x").unwrap();
        assert_eq!(wait_any(&[Waitable::Read(&r)], Some(5000)), Some(0));
        let got = r.result(false).unwrap().unwrap();
        let recs = r.records(got);
        assert!(recs.iter().any(|(a, n)| *a == ACTION_ADDED && String::from_utf16_lossy(n) == "new.txt"), "{recs:?}");
        // on a port: the token says whose read came back
        let port = Port::new().unwrap();
        let mut p = ChangeReader::open(dir.as_os_str(), 8 << 10, false).unwrap();
        port.add(&p).unwrap();
        p.issue(false, CHANGE_FILE_NAME).unwrap();
        std::fs::remove_file(dir.join("new.txt")).unwrap();
        match port.wait(Some(5000)) {
            PortEvent::Read(t, Ok(got)) => {
                assert_eq!(t, p.token());
                p.completed();
                assert!(p.records(got).iter().any(|(a, _)| *a == ACTION_REMOVED));
            }
            other => panic!("{other:?}"),
        }
        port.post();
        assert_eq!(port.wait(Some(1000)), PortEvent::Woken);
        assert_eq!(port.wait(Some(10)), PortEvent::Timeout);
        // where a folder is by its id
        let (fid, _) = r.ids().unwrap();
        let drive = dir.to_string_lossy().chars().next().unwrap();
        let root = open_root(drive).unwrap();
        let here = path_by_id(&root, fid).unwrap();
        assert!(here.to_string_lossy().to_lowercase().ends_with(&dir.file_name().unwrap().to_string_lossy().to_lowercase()));
        assert_eq!(leaf_by_id(&root, fid).map(|l| String::from_utf16_lossy(&l)), Some(dir.file_name().unwrap().to_string_lossy().into_owned()));
        assert!(final_path(&root).is_some());
        drop(p);
        r.issue(false, CHANGE_FILE_NAME).unwrap();
        drop(r); // (a read out: taken back before the buffer goes)
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_journal_of_the_system_drive() {
        let sys = std::env::var("SystemDrive").unwrap_or("C:".into());
        let drive = sys.chars().next().unwrap();
        if file_system(&format!("{drive}:\\")).as_deref() != Some("NTFS") {
            return;
        }
        let root = open_root(drive).unwrap();
        let Some((id, next)) = query_journal(&root) else { return };
        let dir = std::env::temp_dir().join(format!("rdil-usn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let mut buf = Vec::new();
        let bytes = read_journal(&root, next, id, &mut buf).unwrap();
        assert!(next_usn(&bytes).is_some_and(|n| n > next));
        assert!(usn_records(&bytes).iter().any(|r| r.major >= 2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
