//! rdil-files: what an app that looks after a person's own files asks of the file system,
//! the same way on Windows, Linux and the Mac (DIL's dil/files; the app's FILE_TOOLS, the facade's
//! `file_tools` feature).
//!
//! - scan(): a folder and every folder under it, by several threads
//! - read_all(): a whole file, without changing its last-access time
//! - get_meta(): its times and attributes, to put back later
//! - write_with_meta(): new content, with those times and attributes
//! - trash(): to the Recycle Bin, the freedesktop Trash or the Finder's, and untrash()
//!
//! Paths are UTF-8 with the platform's own separator; everything here may be called from
//! any thread. Times are the platform's own ticks: FILETIME on Windows (100 ns since
//! 1601), nanoseconds since 1970 on Linux.
//!
//! What differs by platform, on purpose:
//! - scan() on Windows skips junctions, links to folders and folders both hidden and
//!   system ($RECYCLE.BIN); on Linux it skips dot-folders and symlinks to folders.
//! - Meta::created cannot be restored on Linux (it is 0 there); Meta::attrs is Windows'
//!   attribute bits, or the mode.
//! - the Mac shares Linux's POSIX half (D92 stage 4): its trash is the Finder's, and
//!   scan() skips dot-folders and symlinks to folders as on Linux.
//! - elsewhere (phones) every call fails, as DIL's dil_files_none.cpp.

// the shared half is the backends': unused where there is none
#![cfg_attr(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))), allow(dead_code))]

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Missing,
    Folder,
    File,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub mtime: i64,
    pub size: u64,
}

/// A file's times and attributes as they were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub created: i64,
    pub accessed: i64,
    pub written: i64,
    pub attrs: u32,
}

/// What became of a write_with_meta().
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// the content reached the disk (flushed)
    pub ok: bool,
    /// the file was opened for writing: after a failure its content may be damaged
    pub touched: bool,
    /// the times and attributes went back
    pub meta_kept: bool,
    /// why not, when it failed or the meta did not go back
    pub err: String,
}

impl Default for Written {
    fn default() -> Written {
        Written { ok: false, touched: false, meta_kept: true, err: String::new() }
    }
}

/// Where a file went in the trash, and what it was like: all untrash() needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trashed {
    /// the trashed content ($R..., or <trash>/files/<name>)
    pub file: String,
    /// what the trash shows of it ($I..., or <trash>/info/<name>.trashinfo)
    pub info: String,
    pub meta: Meta,
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))))]
const NONE: &str = "rdil-files is not available on this platform";

fn err_text(e: &std::io::Error) -> String {
    let mut s = e.to_string();
    // "... (os error 5)" as DIL's FormatMessage text, without the number
    if let Some(i) = s.find(" (os error") {
        s.truncate(i);
    }
    s.trim_end_matches(['.', ' ', '\r', '\n']).to_string()
}

/// The folder holding `path`, a root's trailing separator kept; "" without a separator.
/// A root is its own parent.
pub fn parent(path: &str) -> String {
    #[cfg(windows)]
    {
        let Some(s) = path.rfind(['\\', '/']) else { return String::new() };
        let mut d = path[..s].to_string();
        if d.len() == 2 && d.as_bytes()[1] == b':' {
            d.push('\\');
        } else if d.is_empty() || (d.len() == 3 && d.ends_with(":\\")) {
            // "\x" -> "\" (DIL gives ""), "D:\" -> "D:\"
            return if path.len() <= 3 { path.to_string() } else { d };
        }
        d
    }
    #[cfg(not(windows))]
    {
        match path.rfind('/') {
            None => String::new(),
            Some(0) => "/".into(),
            Some(s) => path[..s].to_string(),
        }
    }
}

/// The last part of `path`.
pub fn file_name(path: &str) -> String {
    #[cfg(windows)]
    let s = path.rfind(['\\', '/']);
    #[cfg(not(windows))]
    let s = path.rfind('/');
    s.map_or(path, |s| &path[s + 1..]).to_string()
}

/// Every file under `root` that `name_ok` accepts (and `entry_ok`, knowing its size and
/// time, when given), listed by `threads` threads in no particular order. A folder that
/// cannot be read is passed over. Blocks until done.
pub fn scan(root: &str, threads: usize, name_ok: &(dyn Fn(&str) -> bool + Sync), entry_ok: Option<&(dyn Fn(&Entry) -> bool + Sync)>) -> Vec<Entry> {
    if !imp::SCANS {
        return Vec::new();
    }
    struct Queue {
        dirs: VecDeque<String>,
        busy: usize,
    }
    let q = Mutex::new(Queue { dirs: VecDeque::from([root.to_string()]), busy: 0 });
    let cv = Condvar::new();
    let work = || {
        let mut mine = Vec::new();
        loop {
            let dir = {
                let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
                g = cv.wait_while(g, |g| g.dirs.is_empty() && g.busy > 0).unwrap_or_else(|e| e.into_inner());
                let Some(d) = g.dirs.pop_front() else { return mine };
                g.busy += 1;
                d
            };
            let sub = imp::list(&dir, name_ok, entry_ok, &mut mine);
            let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
            g.dirs.extend(sub);
            g.busy -= 1;
            drop(g);
            cv.notify_all();
        }
    };
    let n = threads.max(1);
    std::thread::scope(|s| {
        let others: Vec<_> = (1..n).map(|_| s.spawn(work)).collect();
        let mut all = work();
        for h in others {
            all.extend(h.join().unwrap_or_default());
        }
        all
    })
}

pub use imp::{absolute, get_meta, is_symlink, kind_with_mtime, move_file, read_all, read_head, remove_file, restore_meta, same_path, set_hidden, show_again, trash, untrash, write_with_meta};

#[cfg(windows)]
pub use imp::{find_in_recycle_bin, read_recycle_info};

/// What is at `path`.
pub fn kind(path: &str) -> Kind {
    kind_with_mtime(path).0
}

/// The default cap of read_all: 2 GiB.
pub const READ_ALL_MAX: u64 = 1 << 31;

#[cfg(windows)]
mod imp {
    use super::{Entry, Kind, Meta, Trashed, Written, err_text};
    use rdil_sys::files as sys;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    pub const SCANS: bool = true;
    const SHARE_ALL: u32 = 0x7;
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;

    /// Opened so that neither a delete nor a writer waits for it, the last-access time
    /// left as it is where the handle may say so.
    fn open_reading(path: &str, flags: u32) -> std::io::Result<File> {
        match OpenOptions::new().read(true).access_mode(GENERIC_READ | FILE_WRITE_ATTRIBUTES).share_mode(SHARE_ALL).custom_flags(flags).open(path) {
            Ok(f) => {
                sys::keep_access_time(&f);
                Ok(f)
            }
            Err(_) => OpenOptions::new().read(true).share_mode(SHARE_ALL).custom_flags(flags).open(path),
        }
    }

    pub fn kind_with_mtime(path: &str) -> (Kind, i64) {
        if path.is_empty() {
            return (Kind::Missing, 0);
        }
        match std::fs::metadata(path) {
            Ok(m) => (if m.is_dir() { Kind::Folder } else { Kind::File }, m.last_write_time() as i64),
            Err(_) => (Kind::Missing, 0),
        }
    }

    /// The absolute form, without a trailing separator but a root's; a stray quote at
    /// the end (what `"D:\pics\"` becomes on a command line) dropped.
    pub fn absolute(path: &str) -> String {
        let p = path.trim_end_matches(['"', ' ']);
        if p.is_empty() {
            return String::new();
        }
        let mut full = sys::full_path(p);
        while full.chars().count() > 3 && full.ends_with(['\\', '/']) {
            full.pop();
        }
        full
    }

    pub fn is_symlink(path: &str) -> bool {
        sys::is_symlink(path)
    }

    /// The same file by name, ignoring case as Windows does.
    pub fn same_path(a: &str, b: &str) -> bool {
        sys::same_name(a, b)
    }

    /// One folder: its files (into `mine`) and the folders under it to list next.
    pub fn list(dir: &str, name_ok: &(dyn Fn(&str) -> bool + Sync), entry_ok: Option<&(dyn Fn(&Entry) -> bool + Sync)>, mine: &mut Vec<Entry>) -> Vec<String> {
        let base = if dir.ends_with('\\') { dir.to_string() } else { format!("{dir}\\") };
        let mut sub = Vec::new();
        let Ok(rd) = std::fs::read_dir(&base) else { return sub };
        for e in rd.flatten() {
            // on Windows the listing's own data: no second call per file
            let Ok(m) = e.metadata() else { continue };
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            let at = m.file_attributes();
            if at & sys::ATTR_DIRECTORY != 0 {
                // junctions, links: could loop or leave the tree; $RECYCLE.BIN and System
                // Volume Information are hidden and system
                if at & sys::ATTR_REPARSE_POINT != 0 || (at & sys::ATTR_HIDDEN != 0 && at & sys::ATTR_SYSTEM != 0) {
                    continue;
                }
                sub.push(format!("{base}{name}"));
                continue;
            }
            if !name_ok(&name) {
                continue;
            }
            let entry = Entry { path: format!("{base}{name}"), mtime: m.last_write_time() as i64, size: m.file_size() };
            if entry_ok.is_some_and(|f| !f(&entry)) {
                continue;
            }
            mine.push(entry);
        }
        sub
    }

    pub fn read_all(path: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        let mut f = open_reading(path, FILE_FLAG_SEQUENTIAL_SCAN).map_err(|e| err_text(&e))?;
        let size = f.metadata().map_err(|e| err_text(&e))?.len();
        if size > max_bytes {
            return Err("the file is too large to read whole".into());
        }
        let mut out = Vec::with_capacity(size as usize);
        // a file that shrank while read: what there was
        f.read_to_end(&mut out).map_err(|e| err_text(&e))?;
        Ok(out)
    }

    pub fn read_head(path: &str, n: usize) -> Result<Vec<u8>, String> {
        let f = open_reading(path, 0).map_err(|e| err_text(&e))?;
        let mut out = Vec::with_capacity(n);
        f.take(n as u64).read_to_end(&mut out).map_err(|e| err_text(&e))?;
        Ok(out)
    }

    pub fn get_meta(path: &str) -> Result<Meta, String> {
        let m = std::fs::metadata(path).map_err(|e| err_text(&e))?;
        Ok(Meta { created: m.creation_time() as i64, accessed: m.last_access_time() as i64, written: m.last_write_time() as i64, attrs: m.file_attributes() & sys::SETTABLE })
    }

    fn put_attrs(path: &str, attrs: u32) -> bool {
        sys::set_attributes(path, if attrs != 0 { attrs } else { sys::ATTR_NORMAL })
    }

    pub fn write_with_meta(path: &str, data: &[u8], meta: &Meta, create: bool) -> Written {
        let mut w = Written::default();
        sys::clear_readonly(path);
        match OpenOptions::new().write(true).create(create).share_mode(SHARE_ALL).open(path) {
            Err(e) => w.err = err_text(&e),
            Ok(mut f) => {
                w.touched = true;
                match f.write_all(data).and_then(|()| f.set_len(data.len() as u64)).and_then(|()| f.sync_all()) {
                    Err(e) => w.err = err_text(&e),
                    Ok(()) => {
                        w.ok = true;
                        if !sys::set_times(&f, meta.created, meta.accessed, meta.written) {
                            w.err = err_text(&std::io::Error::last_os_error());
                            w.meta_kept = false;
                        }
                    }
                }
            }
        }
        if !put_attrs(path, meta.attrs) && w.ok && w.meta_kept {
            w.err = err_text(&std::io::Error::last_os_error());
            w.meta_kept = false;
        }
        w
    }

    /// By name, on one volume: `to` replaced when it is there (read-only or not).
    pub fn move_file(from: &str, to: &str) -> Result<(), String> {
        sys::clear_readonly(to);
        std::fs::rename(from, to).map_err(|e| err_text(&e))
    }

    /// Deleted for good; a missing file is Ok.
    pub fn remove_file(path: &str) -> Result<(), String> {
        if sys::attributes(path).is_none() {
            return Ok(());
        }
        sys::clear_readonly(path);
        std::fs::remove_file(path).map_err(|e| err_text(&e))
    }

    pub fn set_hidden(path: &str) {
        if let Some(a) = sys::attributes(path) {
            sys::set_attributes(path, (a & sys::SETTABLE) | sys::ATTR_HIDDEN);
        }
    }

    pub fn show_again(path: &str) {
        if let Some(a) = sys::attributes(path) {
            put_attrs(path, a & sys::SETTABLE & !sys::ATTR_HIDDEN);
        }
    }

    fn open_attrs(path: &str) -> std::io::Result<File> {
        OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).share_mode(SHARE_ALL).open(path)
    }

    pub fn restore_meta(path: &str, meta: &Meta) -> Result<(), String> {
        let f = open_attrs(path).map_err(|e| err_text(&e))?;
        let ok = sys::set_times(&f, meta.created, meta.accessed, meta.written);
        let err = (!ok).then(|| err_text(&std::io::Error::last_os_error()));
        drop(f);
        put_attrs(path, meta.attrs);
        err.map_or(Ok(()), Err)
    }

    /// A $I file's (deleted at, original path): version 1 (a fixed 260 characters) or 2
    /// (a counted path).
    pub fn read_recycle_info(b: &[u8]) -> Option<(i64, String)> {
        if b.len() < 24 {
            return None;
        }
        let ver = u64::from_le_bytes(b[0..8].try_into().ok()?);
        let deleted = i64::from_le_bytes(b[16..24].try_into().ok()?);
        let (at, mut chars) = match ver {
            1 => (24, 260),
            2 if b.len() >= 28 => (28, u32::from_le_bytes(b[24..28].try_into().ok()?) as usize),
            _ => return None,
        };
        if at + chars * 2 > b.len() {
            chars = (b.len() - at) / 2;
        }
        let w: Vec<u16> = b[at..at + chars * 2].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        let from = String::from_utf16_lossy(&w);
        (!from.is_empty()).then_some((deleted, from))
    }

    /// The newest entry in this user's Recycle Bin on `path`'s drive that came from
    /// `path`, deleted at `after` (FILETIME) or later: ($R file, $I file).
    pub fn find_in_recycle_bin(path: &str, after: i64) -> Option<(String, String)> {
        let sid = sys::user_sid()?;
        let vol = sys::volume_of(path)?;
        let bin = format!("{vol}$Recycle.Bin\\{sid}\\");
        let mut best: Option<(i64, String, String)> = None;
        for e in std::fs::read_dir(&bin).ok()?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("$I") else { continue };
            let ip = format!("{bin}{name}");
            let Some((when, from)) = super::read_all(&ip, 1 << 16).ok().and_then(|b| read_recycle_info(&b)) else { continue };
            if when < after || best.as_ref().is_some_and(|b| when <= b.0) || !sys::same_name(&from, path) {
                continue;
            }
            best = Some((when, format!("{bin}$R{rest}"), ip));
        }
        best.map(|(_, r, i)| (r, i))
    }

    /// Into the Recycle Bin, with no dialog; never deleted for good (a drive with no bin
    /// is an error and the file stays). Can take seconds: not the frame thread.
    pub fn trash(path: &str) -> Result<Trashed, String> {
        let meta = get_meta(path)?;
        let started = sys::now_filetime();
        match sys::recycle(path) {
            Err(sys::RecycleError::NoBin) => Err("this drive has no Recycle Bin; the file was left as it is".into()),
            Err(sys::RecycleError::Aborted) => Err("the delete was stopped".into()),
            Err(sys::RecycleError::Failed(hr)) => Err(err_text(&std::io::Error::from_raw_os_error(hr))),
            Ok(in_bin) => {
                let mut t = Trashed { meta, ..Default::default() };
                let named = in_bin.and_then(|r| {
                    let cut = r.rfind('\\')?;
                    let rest = r[cut + 1..].strip_prefix("$R")?.to_string();
                    Some((r.clone(), format!("{}$I{rest}", &r[..=cut])))
                });
                // 2 s of clock slack when the shell did not say
                if let Some((f, i)) = named.or_else(|| find_in_recycle_bin(path, started - 20_000_000)) {
                    t.file = f;
                    t.info = i;
                }
                Ok(t)
            }
        }
    }

    /// The file back at `path` (replacing what has the name now), its folder made again
    /// if it has gone, the times and attributes as they were.
    pub fn untrash(path: &str, from: &Trashed) -> Result<(), String> {
        if from.file.is_empty() {
            return Err("where it went in the Recycle Bin is not known".into());
        }
        if sys::attributes(&from.file).is_none() {
            return Err("it is no longer in the Recycle Bin".into());
        }
        let dir = super::parent(path);
        if !dir.is_empty() {
            sys::make_dirs(&dir);
        }
        sys::clear_readonly(path);
        std::fs::rename(&from.file, path).map_err(|e| err_text(&e))?;
        if !from.info.is_empty() {
            let _ = std::fs::remove_file(&from.info);
        }
        if let Ok(f) = open_attrs(path) {
            sys::set_times(&f, from.meta.created, from.meta.accessed, from.meta.written);
        }
        put_attrs(path, from.meta.attrs);
        sys::notify_moved(&from.file, path);
        Ok(())
    }
}

#[cfg(any(target_os = "macos", all(target_os = "linux", not(target_os = "android"))))]
mod imp {
    #[cfg(target_os = "linux")]
    use super::file_name;
    use super::{Entry, Kind, Meta, Trashed, Written, err_text, parent};
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    pub const SCANS: bool = true;
    #[cfg(target_os = "linux")]
    const O_NOATIME: i32 = 0o1000000;
    /// (the Mac has none)
    #[cfg(target_os = "macos")]
    const O_NOATIME: i32 = 0;
    const EPERM: i32 = 1;
    const EACCES: i32 = 13;
    #[cfg(target_os = "linux")]
    const EXDEV: i32 = 18;

    fn ns_of(s: i64, ns: i64) -> i64 {
        s * 1_000_000_000 + ns
    }

    fn time_of(ns: i64) -> SystemTime {
        if ns >= 0 { UNIX_EPOCH + Duration::from_nanos(ns as u64) } else { UNIX_EPOCH - Duration::from_nanos(ns.unsigned_abs()) }
    }

    /// O_NOATIME when the file is ours (EPERM otherwise: then without).
    fn open_reading(path: &str) -> std::io::Result<File> {
        match OpenOptions::new().read(true).custom_flags(O_NOATIME).open(path) {
            Err(e) if e.raw_os_error() == Some(EPERM) => File::open(path),
            r => r,
        }
    }

    pub fn kind_with_mtime(path: &str) -> (Kind, i64) {
        if path.is_empty() {
            return (Kind::Missing, 0);
        }
        match std::fs::metadata(path) {
            Ok(m) => (if m.is_dir() { Kind::Folder } else { Kind::File }, ns_of(m.mtime(), m.mtime_nsec())),
            Err(_) => (Kind::Missing, 0),
        }
    }

    /// Absolute and normalised by its text ("." and ".." folded; links not followed).
    pub fn absolute(path: &str) -> String {
        if path.is_empty() {
            return String::new();
        }
        let full = if path.starts_with('/') { path.to_string() } else { format!("{}/{path}", std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()) };
        let mut parts: Vec<&str> = Vec::new();
        for p in full.split('/') {
            match p {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                p => parts.push(p),
            }
        }
        if parts.is_empty() { "/".into() } else { parts.iter().map(|p| format!("/{p}")).collect() }
    }

    pub fn is_symlink(path: &str) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }

    pub fn same_path(a: &str, b: &str) -> bool {
        a == b
    }

    pub fn list(dir: &str, name_ok: &(dyn Fn(&str) -> bool + Sync), entry_ok: Option<&(dyn Fn(&Entry) -> bool + Sync)>, mine: &mut Vec<Entry>) -> Vec<String> {
        let base = if dir.ends_with('/') { dir.to_string() } else { format!("{dir}/") };
        let mut sub = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else { return sub };
        for e in rd.flatten() {
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !name.starts_with('.') {
                    sub.push(format!("{base}{name}"));
                }
                continue;
            }
            if !t.is_file() && !t.is_symlink() {
                continue;
            }
            if !name_ok(&name) {
                continue;
            }
            // followed: a link to a file is the file
            let Ok(m) = std::fs::metadata(e.path()) else { continue };
            if !m.is_file() {
                continue;
            }
            let entry = Entry { path: format!("{base}{name}"), mtime: ns_of(m.mtime(), m.mtime_nsec()), size: m.size() };
            if entry_ok.is_some_and(|f| !f(&entry)) {
                continue;
            }
            mine.push(entry);
        }
        sub
    }

    pub fn read_all(path: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        let mut f = open_reading(path).map_err(|e| err_text(&e))?;
        let size = f.metadata().map_err(|e| err_text(&e))?.len();
        if size > max_bytes {
            return Err("the file is too large to read whole".into());
        }
        let mut out = Vec::with_capacity(size as usize);
        f.read_to_end(&mut out).map_err(|e| err_text(&e))?;
        Ok(out)
    }

    pub fn read_head(path: &str, n: usize) -> Result<Vec<u8>, String> {
        let f = open_reading(path).map_err(|e| err_text(&e))?;
        let mut out = Vec::with_capacity(n);
        f.take(n as u64).read_to_end(&mut out).map_err(|e| err_text(&e))?;
        Ok(out)
    }

    pub fn get_meta(path: &str) -> Result<Meta, String> {
        let m = std::fs::metadata(path).map_err(|e| err_text(&e))?;
        // nothing could put a birth time back
        Ok(Meta { created: 0, accessed: ns_of(m.atime(), m.atime_nsec()), written: ns_of(m.mtime(), m.mtime_nsec()), attrs: m.mode() & 0o7777 })
    }

    fn times(meta: &Meta) -> std::fs::FileTimes {
        std::fs::FileTimes::new().set_accessed(time_of(meta.accessed)).set_modified(time_of(meta.written))
    }

    pub fn write_with_meta(path: &str, data: &[u8], meta: &Meta, create: bool) -> Written {
        let mut w = Written::default();
        let mode = if meta.attrs != 0 { meta.attrs } else { 0o644 };
        let open = || OpenOptions::new().write(true).create(create).mode(mode).open(path);
        let f = match open() {
            // a read-only file is written all the same: owner-writable for the while
            Err(e) if e.raw_os_error() == Some(EACCES) => match std::fs::metadata(path) {
                Ok(m) if std::fs::set_permissions(path, std::fs::Permissions::from_mode((m.mode() & 0o7777) | 0o200)).is_ok() => {
                    let r = open();
                    if r.is_err() {
                        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(m.mode() & 0o7777));
                    }
                    r
                }
                _ => Err(e),
            },
            r => r,
        };
        let mut f = match f {
            Ok(f) => f,
            Err(e) => {
                w.err = err_text(&e);
                return w;
            }
        };
        w.touched = true;
        match f.write_all(data).and_then(|()| f.set_len(data.len() as u64)).and_then(|()| f.sync_all()) {
            Err(e) => w.err = err_text(&e),
            Ok(()) => w.ok = true,
        }
        if meta.attrs != 0
            && let Err(e) = f.set_permissions(std::fs::Permissions::from_mode(meta.attrs))
            && w.ok
        {
            w.err = err_text(&e);
            w.meta_kept = false;
        }
        if w.ok
            && let Err(e) = f.set_times(times(meta))
        {
            w.err = err_text(&e);
            w.meta_kept = false;
        }
        w
    }

    pub fn move_file(from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(from, to).map_err(|e| err_text(&e))
    }

    pub fn remove_file(path: &str) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(err_text(&e)),
            _ => Ok(()),
        }
    }

    /// A name that starts with a dot already is out of listings: nothing to do.
    pub fn set_hidden(_path: &str) {}
    pub fn show_again(_path: &str) {}

    pub fn restore_meta(path: &str, meta: &Meta) -> Result<(), String> {
        if meta.attrs != 0 {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(meta.attrs)).map_err(|e| err_text(&e))?;
        }
        File::open(path).and_then(|f| f.set_times(times(meta))).map_err(|e| err_text(&e))
    }

    // ---- the freedesktop Trash ----

    #[cfg(target_os = "linux")]
    struct TrashDir {
        /// holds files/ and info/
        dir: String,
        /// the volume's top: Path= is relative to it; empty for the home trash
        top: String,
    }

    #[cfg(target_os = "linux")]
    fn home_trash() -> String {
        match std::env::var("XDG_DATA_HOME") {
            Ok(x) if x.starts_with('/') => format!("{x}/Trash"),
            _ => std::env::var("HOME").ok().filter(|h| !h.is_empty()).map(|h| format!("{h}/.local/share/Trash")).unwrap_or_default(),
        }
    }

    fn make_dirs(path: &str, mode: u32) -> bool {
        let _ = std::fs::DirBuilder::new().recursive(true).mode(mode).create(path);
        std::fs::metadata(path).is_ok_and(|m| m.is_dir())
    }

    #[cfg(target_os = "linux")]
    /// files/ and info/ there, files/ on the same device.
    fn usable(dir: &str, dev: u64) -> bool {
        make_dirs(&format!("{dir}/files"), 0o700) && make_dirs(&format!("{dir}/info"), 0o700) && std::fs::metadata(format!("{dir}/files")).is_ok_and(|m| m.dev() == dev)
    }

    #[cfg(target_os = "linux")]
    /// Made (or there), a real folder, and this user's.
    fn mine(dir: &str) -> bool {
        let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
        std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == rdil_sys::linux::sys::uid())
    }

    #[cfg(target_os = "linux")]
    /// The longest mount point in /proc/self/mountinfo holding `resolved`.
    pub(super) fn mount_point_in(mountinfo: &str, resolved: &str) -> String {
        let mut best = String::new();
        for line in mountinfo.lines() {
            let Some(field) = line.split(' ').nth(4) else { continue };
            // octal escapes (\040 a space)
            let b = field.as_bytes();
            let mut m = Vec::new();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
                    m.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
                    i += 4;
                } else {
                    m.push(b[i]);
                    i += 1;
                }
            }
            let m = String::from_utf8_lossy(&m).into_owned();
            let inside = m == "/" || (resolved.starts_with(&m) && (resolved.len() == m.len() || resolved.as_bytes()[m.len()] == b'/'));
            if inside && m.len() > best.len() {
                best = m;
            }
        }
        best
    }

    #[cfg(target_os = "linux")]
    fn volume_top(path: &str, dev: u64) -> String {
        let mounted = std::fs::read_to_string("/proc/self/mountinfo").map(|t| mount_point_in(&t, path)).unwrap_or_default();
        if !mounted.is_empty() {
            return mounted;
        }
        let mut at = parent(path);
        while at.len() > 1 {
            let up = parent(&at);
            if up.is_empty() || std::fs::metadata(&up).map_or(true, |m| m.dev() != dev) {
                break;
            }
            at = up;
        }
        at
    }

    #[cfg(target_os = "linux")]
    fn pick_trash(path: &str, dev: u64, skip_home: bool) -> Option<TrashDir> {
        let home = if skip_home { String::new() } else { home_trash() };
        if !home.is_empty() && usable(&home, dev) {
            return Some(TrashDir { dir: home, top: String::new() });
        }
        let top = volume_top(path, dev);
        let uid = rdil_sys::linux::sys::uid();
        let shared = format!("{top}/.Trash");
        // the sticky shared one, not a link
        if std::fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0) {
            let d = format!("{shared}/{uid}");
            if mine(&d) && usable(&d, dev) {
                return Some(TrashDir { dir: d, top });
            }
        }
        let own = format!("{top}/.Trash-{uid}");
        (mine(&own) && usable(&own, dev)).then_some(TrashDir { dir: own, top })
    }

    #[cfg(target_os = "linux")]
    /// Path= as the spec escapes it.
    pub(super) fn escaped(s: &str) -> String {
        let mut out = String::new();
        for &c in s.as_bytes() {
            if c.is_ascii_alphanumeric() || b"/-_.~".contains(&c) {
                out.push(c as char);
            } else {
                out.push_str(&format!("%{c:02X}"));
            }
        }
        out
    }

    #[cfg(target_os = "linux")]
    /// "name", "name.2.ext", ...: the i-th name tried.
    pub(super) fn nth_name(base: &str, i: u32) -> String {
        if i == 1 {
            return base.to_string();
        }
        match base.rfind('.') {
            Some(d) if d > 0 => format!("{}.{i}{}", &base[..d], &base[d..]),
            _ => format!("{base}.{i}"),
        }
    }

    #[cfg(target_os = "linux")]
    /// Ok, or Err(why, crossed: the home trash is on another device).
    fn trash_once(path: &str, skip_home: bool) -> Result<Trashed, (String, bool)> {
        let st = std::fs::symlink_metadata(path).map_err(|e| (err_text(&e), false))?;
        let meta = get_meta(path).map_err(|e| (e, false))?;
        let resolved = match std::fs::canonicalize(parent(path)) {
            Ok(d) => {
                let d = d.to_string_lossy().into_owned();
                format!("{}/{}", if d == "/" { "" } else { &d }, file_name(path))
            }
            Err(_) => path.to_string(),
        };
        let Some(where_) = pick_trash(&resolved, st.dev(), skip_home) else {
            return Err(("this drive has no usable Trash; the file was left as it is".into(), false));
        };
        let shown = if where_.top.is_empty() {
            resolved.clone()
        } else if where_.top == "/" {
            resolved[1..].to_string()
        } else {
            resolved.strip_prefix(&format!("{}/", where_.top)).map_or(resolved.clone(), str::to_string)
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let p = rdil_sys::time::local_parts(now);
        let date = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", p.year, p.month, p.day, p.hour, p.minute, p.second);
        let body = format!("[Trash Info]\nPath={}\nDeletionDate={date}\n", escaped(&shown));
        let base = file_name(path);
        let mut i = 1;
        let (name, info) = loop {
            let name = nth_name(&base, i);
            let info = format!("{}/info/{name}.trashinfo", where_.dir);
            match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info) {
                Ok(mut f) => {
                    if std::fs::symlink_metadata(format!("{}/files/{name}", where_.dir)).is_ok() {
                        drop(f);
                        let _ = std::fs::remove_file(&info);
                    } else {
                        if let Err(e) = f.write_all(body.as_bytes()) {
                            drop(f);
                            let _ = std::fs::remove_file(&info);
                            return Err((err_text(&e), false));
                        }
                        break (name, info);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && i <= 100_000 => {}
                Err(e) => return Err((err_text(&e), false)),
            }
            i += 1;
        };
        let file = format!("{}/files/{name}", where_.dir);
        if let Err(e) = std::fs::rename(path, &file) {
            let _ = std::fs::remove_file(&info);
            return Err((err_text(&e), e.raw_os_error() == Some(EXDEV) && where_.top.is_empty()));
        }
        Ok(Trashed { file, info, meta })
    }

    /// Into the Finder's Trash (NSFileManager's trashItemAtURL), never deleted for good;
    /// where it went is the Trashed's file, which untrash() moves back.
    #[cfg(target_os = "macos")]
    pub fn trash(path: &str) -> Result<Trashed, String> {
        let meta = get_meta(path)?;
        let file = rdil_sys::macos::files::trash(path)?;
        Ok(Trashed { file, info: String::new(), meta })
    }

    #[cfg(target_os = "linux")]
    /// Into the trash, never deleted for good; a home trash on another device is passed
    /// over for the volume's own.
    pub fn trash(path: &str) -> Result<Trashed, String> {
        match trash_once(path, false) {
            Ok(t) => Ok(t),
            Err((_, true)) => trash_once(path, true).map_err(|e| e.0),
            Err((e, false)) => Err(e),
        }
    }

    pub fn untrash(path: &str, from: &Trashed) -> Result<(), String> {
        if from.file.is_empty() {
            return Err("where it went in the Trash is not known".into());
        }
        if std::fs::symlink_metadata(&from.file).is_err() {
            return Err("it is no longer in the Trash".into());
        }
        let dir = parent(path);
        if !dir.is_empty() {
            make_dirs(&dir, 0o755);
        }
        std::fs::rename(&from.file, path).map_err(|e| err_text(&e))?;
        if !from.info.is_empty() {
            let _ = std::fs::remove_file(&from.info);
        }
        let _ = restore_meta(path, &from.meta);
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))))]
mod imp {
    use super::{Entry, Kind, Meta, NONE, Trashed, Written};

    pub const SCANS: bool = false;

    pub fn kind_with_mtime(_path: &str) -> (Kind, i64) {
        (Kind::Missing, 0)
    }
    pub fn absolute(path: &str) -> String {
        path.to_string()
    }
    pub fn is_symlink(_path: &str) -> bool {
        false
    }
    pub fn same_path(a: &str, b: &str) -> bool {
        a == b
    }
    pub fn list(_d: &str, _n: &(dyn Fn(&str) -> bool + Sync), _e: Option<&(dyn Fn(&Entry) -> bool + Sync)>, _m: &mut Vec<Entry>) -> Vec<String> {
        Vec::new()
    }
    pub fn read_all(_path: &str, _max: u64) -> Result<Vec<u8>, String> {
        Err(NONE.into())
    }
    pub fn read_head(_path: &str, _n: usize) -> Result<Vec<u8>, String> {
        Err(NONE.into())
    }
    pub fn get_meta(_path: &str) -> Result<Meta, String> {
        Err(NONE.into())
    }
    pub fn write_with_meta(_path: &str, _data: &[u8], _meta: &Meta, _create: bool) -> Written {
        Written { err: NONE.into(), ..Default::default() }
    }
    pub fn move_file(_from: &str, _to: &str) -> Result<(), String> {
        Err(NONE.into())
    }
    pub fn remove_file(_path: &str) -> Result<(), String> {
        Err(NONE.into())
    }
    pub fn set_hidden(_path: &str) {}
    pub fn show_again(_path: &str) {}
    pub fn restore_meta(_path: &str, _meta: &Meta) -> Result<(), String> {
        Err(NONE.into())
    }
    pub fn trash(_path: &str) -> Result<Trashed, String> {
        Err(NONE.into())
    }
    pub fn untrash(_path: &str, _from: &Trashed) -> Result<(), String> {
        Err(NONE.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("rdil-files-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().into_owned()
    }

    fn sep() -> char {
        if cfg!(windows) { '\\' } else { '/' }
    }

    #[test]
    fn paths() {
        #[cfg(windows)]
        {
            assert_eq!(parent("D:\\pics\\a.jpg"), "D:\\pics");
            assert_eq!(parent("D:\\pics"), "D:\\");
            assert_eq!(parent("D:\\"), "D:\\", "a root is its own parent");
            assert_eq!(parent("a.jpg"), "");
            assert_eq!(absolute("C:\\pics\\\""), "C:\\pics", "a stray quote dropped");
            assert_eq!(absolute("C:\\"), "C:\\");
            assert!(same_path("C:\\A\\b.txt", "c:\\a\\B.TXT"));
        }
        #[cfg(not(windows))]
        {
            assert_eq!(parent("/a/b"), "/a");
            assert_eq!(parent("/a"), "/");
            assert_eq!(parent("/"), "/");
            // Linux's backend folds it; elsewhere (the Mac) there is none, as DIL's
            #[cfg(target_os = "linux")]
            assert_eq!(absolute("/a/./b/../c/"), "/a/c");
        }
        assert_eq!(file_name(&format!("x{}y.txt", sep())), "y.txt");
    }

    #[cfg(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android"))))]
    #[test]
    fn scan_write_meta_trash() {
        let d = scratch("a");
        let s = sep();
        for (i, sub) in ["", "one", "one/two", "three"].iter().enumerate() {
            let dir = if sub.is_empty() { d.clone() } else { format!("{d}{s}{}", sub.replace('/', &s.to_string())) };
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(format!("{dir}{s}f{i}.jpg"), [i as u8; 10]).unwrap();
            std::fs::write(format!("{dir}{s}f{i}.txt"), b"no").unwrap();
        }
        let mut found = scan(&d, 3, &|n| n.ends_with(".jpg"), None);
        found.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|e| e.size == 10 && e.mtime != 0));
        let big = scan(&d, 1, &|_| true, Some(&|e: &Entry| e.size > 5));
        assert_eq!(big.len(), 4);

        let f = format!("{d}{s}keep.bin");
        std::fs::write(&f, b"old content").unwrap();
        let m = get_meta(&f).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let w = write_with_meta(&f, b"new", &m, false);
        assert!(w.ok && w.touched && w.meta_kept, "{w:?}");
        assert_eq!(read_all(&f, READ_ALL_MAX).unwrap(), b"new");
        let m2 = get_meta(&f).unwrap();
        assert_eq!(m2.written, m.written, "the time went back");
        #[cfg(windows)]
        assert_eq!(m2.created, m.created);
        assert_eq!(read_head(&f, 2).unwrap(), b"ne");
        assert!(read_all(&f, 2).is_err(), "too large");
        let missing = write_with_meta(&format!("{d}{s}none.bin"), b"x", &m, false);
        assert!(!missing.ok && !missing.touched);
        let (k, mt) = kind_with_mtime(&f);
        assert_eq!((k, mt), (Kind::File, m.written));
        assert_eq!(kind(&d), Kind::Folder);

        #[cfg(windows)]
        {
            set_hidden(&f);
            assert!(get_meta(&f).unwrap().attrs & 0x2 != 0);
            show_again(&f);
            assert!(get_meta(&f).unwrap().attrs & 0x2 == 0);
            // a read-only file is written all the same, and comes back read-only
            let ro = Meta { attrs: 0x1, ..m };
            assert!(write_with_meta(&f, b"ro", &ro, false).ok);
            assert!(get_meta(&f).unwrap().attrs & 0x1 != 0);
            assert!(write_with_meta(&f, b"again", &ro, false).ok);
            assert!(restore_meta(&f, &m).is_ok());
        }

        let g = format!("{d}{s}moved.bin");
        move_file(&f, &g).unwrap();
        assert_eq!(kind(&f), Kind::Missing);
        remove_file(&g).unwrap();
        remove_file(&g).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Into the real Recycle Bin / Trash and back.
    #[cfg(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android"))))]
    #[test]
    fn trash_and_back() {
        let d = scratch("t");
        let f = format!("{d}{}rdil files trash test.txt", sep());
        std::fs::write(&f, b"trash me").unwrap();
        let t = match trash(&f) {
            Ok(t) => t,
            Err(e) if e.contains("no Recycle Bin") || e.contains("no usable Trash") => {
                eprintln!("{e}: skipped");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        assert_eq!(kind(&f), Kind::Missing, "gone from its folder");
        assert!(!t.file.is_empty(), "where it went is known: {t:?}");
        assert_eq!(kind(&t.file), Kind::File);
        untrash(&f, &t).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"trash me");
        assert_eq!(get_meta(&f).unwrap().written, t.meta.written);
        assert_eq!(kind(&t.info), Kind::Missing, "its info is gone too");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn recycle_info_versions() {
        let mut v2 = Vec::new();
        v2.extend(2u64.to_le_bytes());
        v2.extend(10u64.to_le_bytes());
        v2.extend(1234i64.to_le_bytes());
        let p: Vec<u16> = "C:\\x.txt\0".encode_utf16().collect();
        v2.extend((p.len() as u32).to_le_bytes());
        v2.extend(p.iter().flat_map(|c| c.to_le_bytes()));
        assert_eq!(read_recycle_info(&v2), Some((1234, "C:\\x.txt".into())));
        let mut v1 = v2[..24].to_vec();
        v1[0] = 1;
        v1.extend(p.iter().flat_map(|c| c.to_le_bytes()));
        v1.resize(24 + 520, 0);
        assert_eq!(read_recycle_info(&v1), Some((1234, "C:\\x.txt".into())));
        assert_eq!(read_recycle_info(&v1[..10]), None);
    }

    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    #[test]
    fn trash_spec_text() {
        assert_eq!(imp::escaped("a b/ü.txt"), "a%20b/%C3%BC.txt");
        assert_eq!(imp::nth_name("a.txt", 2), "a.2.txt");
        assert_eq!(imp::nth_name(".bashrc", 3), ".bashrc.3");
        let mi = "36 35 98:0 / /mnt1 rw - ext3 /dev/root rw\n37 35 98:0 / /mnt\\040x rw - ext3 /dev/root rw\n1 0 8:1 / / rw - ext4 /dev/sda1 rw\n";
        assert_eq!(imp::mount_point_in(mi, "/mnt x/a"), "/mnt x");
        assert_eq!(imp::mount_point_in(mi, "/mnt1x/a"), "/");
    }
}
