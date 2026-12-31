//! What a file manager asks of Linux and macOS past std: renames that refuse to write over,
//! copies made by the kernel, the parts of a sparse file, extended attributes, dates to the
//! nanosecond, users and groups, a volume's space, the list of mounts.
//!
//! Each call is one the C library (or the kernel, by its number) has; paths are the system's
//! own bytes. An error is the call's errno as an `io::Error`.

use std::ffi::{CStr, CString, OsStr, OsString, c_char, c_int, c_long, c_void};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

fn c(path: &OsStr) -> io::Result<CString> {
    CString::new(path.as_bytes()).map_err(|_| io::ErrorKind::InvalidInput.into())
}

fn done(r: c_int) -> io::Result<()> {
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Open flags std has no name for (OpenOptionsExt::custom_flags).
#[cfg(target_os = "macos")]
mod flags {
    pub const O_NONBLOCK: i32 = 0x4;
    pub const O_NOFOLLOW: i32 = 0x100;
    pub const O_DIRECTORY: i32 = 0x10_0000;
    pub(super) const AT_FDCWD: i32 = -2;
    pub(super) const AT_SYMLINK_NOFOLLOW: i32 = 0x20;
    pub(super) const AT_EACCESS: i32 = 0x10;
    pub(super) const UTIME_OMIT: i64 = -2;
    pub(super) const SEEK_HOLE: i32 = 3;
    pub(super) const SEEK_DATA: i32 = 4;
}
#[cfg(target_os = "linux")]
mod flags {
    pub const O_NONBLOCK: i32 = 0x800;
    #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
    pub const O_NOFOLLOW: i32 = 0x8000;
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
    pub const O_NOFOLLOW: i32 = 0x2_0000;
    #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
    pub const O_DIRECTORY: i32 = 0x4000;
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
    pub const O_DIRECTORY: i32 = 0x1_0000;
    /// a file with no name, in the folder opened
    pub const O_TMPFILE: i32 = 0x40_0000 | O_DIRECTORY;
    pub(super) const AT_FDCWD: i32 = -100;
    pub(super) const AT_SYMLINK_NOFOLLOW: i32 = 0x100;
    pub(super) const AT_EACCESS: i32 = 0x200;
    pub(super) const UTIME_OMIT: i64 = (1 << 30) - 2;
    pub(super) const SEEK_DATA: i32 = 3;
    pub(super) const SEEK_HOLE: i32 = 4;
}
use flags::{AT_EACCESS, AT_FDCWD, AT_SYMLINK_NOFOLLOW, SEEK_DATA, SEEK_HOLE, UTIME_OMIT};
#[cfg(target_os = "linux")]
pub use flags::O_TMPFILE;
pub use flags::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};

#[repr(C)]
#[derive(Clone, Copy)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

unsafe extern "C" {
    fn utimensat(dir: c_int, path: *const c_char, ts: *const Timespec, flags: c_int) -> c_int;
    fn futimens(fd: c_int, ts: *const Timespec) -> c_int;
    fn faccessat(dir: c_int, path: *const c_char, mode: c_int, flags: c_int) -> c_int;
    fn lseek(fd: c_int, off: i64, whence: c_int) -> i64;
    fn mkfifo(path: *const c_char, mode: ModeArg) -> c_int;
    fn mkdtemp(template: *mut c_char) -> *mut c_char;
    fn mkstemp(template: *mut c_char) -> c_int;
    fn getuid() -> u32;
    fn getgid() -> u32;
    fn getgroups(n: c_int, list: *mut u32) -> c_int;
    fn getpwuid_r(uid: u32, pw: *mut Passwd, buf: *mut c_char, n: usize, got: *mut *mut Passwd) -> c_int;
    fn getpwnam_r(name: *const c_char, pw: *mut Passwd, buf: *mut c_char, n: usize, got: *mut *mut Passwd) -> c_int;
    fn getgrgid_r(gid: u32, gr: *mut Group, buf: *mut c_char, n: usize, got: *mut *mut Group) -> c_int;
    fn getgrnam_r(name: *const c_char, gr: *mut Group, buf: *mut c_char, n: usize, got: *mut *mut Group) -> c_int;
    fn uname(buf: *mut c_char) -> c_int;
}

/// A mode as the C call takes it (mode_t is 16 bits on macOS; both are passed as a word).
type ModeArg = u32;

// ---- dates ------------------------------------------------------------------------

/// A moment since 1970: seconds, and the nanoseconds after them.
pub type Moment = (i64, i64);

fn times(accessed: Option<Moment>, written: Option<Moment>) -> [Timespec; 2] {
    let one = |m: Option<Moment>| m.map_or(Timespec { sec: 0, nsec: UTIME_OMIT }, |(sec, nsec)| Timespec { sec, nsec });
    [one(accessed), one(written)]
}

/// An item's dates set (None: left as it is); of a link, the link's own.
pub fn set_times(path: &OsStr, accessed: Option<Moment>, written: Option<Moment>) -> io::Result<()> {
    let (p, t) = (c(path)?, times(accessed, written));
    // SAFETY: a NUL-terminated path and two timespecs.
    done(unsafe { utimensat(AT_FDCWD, p.as_ptr(), t.as_ptr(), AT_SYMLINK_NOFOLLOW) })
}

/// The same of an open file.
pub fn set_file_times(f: &impl AsRawFd, accessed: Option<Moment>, written: Option<Moment>) -> io::Result<()> {
    let t = times(accessed, written);
    // SAFETY: an open file and two timespecs.
    done(unsafe { futimens(f.as_raw_fd(), t.as_ptr()) })
}

// ---- names ------------------------------------------------------------------------

/// `from` renamed to `to`, refused (AlreadyExists) when that is there. Err with `asked` false:
/// the system cannot refuse in one step here (an old kernel, a volume that does not), and
/// nothing was done.
pub fn rename_new(from: &OsStr, to: &OsStr) -> Result<(), (io::Error, bool)> {
    let (a, b) = (c(from).map_err(|e| (e, true))?, c(to).map_err(|e| (e, true))?);
    const EINVAL: i32 = 22;
    #[cfg(target_os = "linux")]
    let (r, unknown) = {
        #[cfg(target_arch = "x86_64")]
        const RENAMEAT2: c_long = 316;
        #[cfg(not(target_arch = "x86_64"))]
        const RENAMEAT2: c_long = 276;
        // SAFETY: renameat2 with two NUL-terminated paths; RENAME_NOREPLACE is 1.
        (unsafe { syscall(RENAMEAT2, AT_FDCWD, a.as_ptr(), AT_FDCWD, b.as_ptr(), 1u32) } as c_int, 38) // ENOSYS
    };
    #[cfg(target_os = "macos")]
    let (r, unknown) = {
        unsafe extern "C" {
            fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> c_int;
        }
        // SAFETY: two NUL-terminated paths; RENAME_EXCL is 4.
        (unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 4) }, 45) // ENOTSUP
    };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    let asked = !matches!(e.raw_os_error(), Some(n) if n == unknown || n == EINVAL);
    Err((e, asked))
}

/// The program process `pid` runs ("" when it cannot be told; one replaced while it runs is
/// named by its old path). None: no such process, or another user's.
pub fn program_of(pid: u32) -> Option<OsString> {
    unsafe extern "C" {
        fn kill(pid: c_int, sig: c_int) -> c_int;
    }
    // SAFETY: signal 0 only asks.
    if unsafe { kill(pid as c_int, 0) } != 0 {
        return None;
    }
    #[cfg(target_os = "linux")]
    return Some(std::fs::read_link(format!("/proc/{pid}/exe")).map_or_else(
        |_| OsString::new(),
        |p| {
            let p = p.into_os_string().into_vec();
            OsString::from_vec(p.strip_suffix(b" (deleted)").map_or_else(|| p.clone(), <[u8]>::to_vec))
        },
    ));
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn proc_pidpath(pid: c_int, buf: *mut c_void, n: u32) -> c_int;
        }
        let mut buf = vec![0u8; 4096];
        // SAFETY: the buffer's own length.
        let n = unsafe { proc_pidpath(pid as c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
        buf.truncate(n.max(0) as usize);
        Some(OsString::from_vec(buf))
    }
}

/// Whether this program (as the user it runs as) may write `path`.
pub fn writable(path: &OsStr) -> io::Result<()> {
    let p = c(path)?;
    // SAFETY: a NUL-terminated path; W_OK is 2.
    done(unsafe { faccessat(AT_FDCWD, p.as_ptr(), 2, AT_EACCESS) })
}

/// Whether this program may put items into the folder `path`, and enter it.
pub fn enterable(path: &OsStr) -> bool {
    // SAFETY: as `writable`; W_OK | X_OK is 3.
    c(path).is_ok_and(|p| unsafe { faccessat(AT_FDCWD, p.as_ptr(), 3, AT_EACCESS) } == 0)
}

/// Whether this user may run `path` (or enter it, a folder).
pub fn runnable(path: &OsStr) -> bool {
    // SAFETY: as `writable`; X_OK is 1.
    c(path).is_ok_and(|p| unsafe { faccessat(AT_FDCWD, p.as_ptr(), 1, AT_EACCESS) } == 0)
}

/// A pipe with a name.
pub fn make_fifo(path: &OsStr, mode: u32) -> io::Result<()> {
    let p = c(path)?;
    // SAFETY: a NUL-terminated path.
    done(unsafe { mkfifo(p.as_ptr(), mode) })
}

/// A pipe, a socket or a device made at `path` as `mode` and `device` say (an item's own
/// st_mode and st_rdev).
pub fn make_node(path: &OsStr, mode: u32, device: u64) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    type Dev = i32;
    #[cfg(not(target_os = "macos"))]
    type Dev = u64;
    unsafe extern "C" {
        fn mknod(path: *const c_char, mode: ModeArg, dev: Dev) -> c_int;
    }
    let p = c(path)?;
    // SAFETY: a NUL-terminated path.
    done(unsafe { mknod(p.as_ptr(), mode, device as Dev) })
}

/// A new folder only this user may enter: `start` and six letters of the system's.
pub fn make_temp_dir(start: &OsStr) -> io::Result<OsString> {
    let mut t = start.as_bytes().to_vec();
    t.extend(b"XXXXXX\0");
    // SAFETY: a writable NUL-terminated template ending in six X's.
    if unsafe { mkdtemp(t.as_mut_ptr().cast()) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    t.pop();
    Ok(OsString::from_vec(t))
}

/// A new file only this user may read: `start` and six letters, open; and its path.
pub fn make_temp_file(start: &OsStr) -> io::Result<(std::fs::File, OsString)> {
    let mut t = start.as_bytes().to_vec();
    t.extend(b"XXXXXX\0");
    // SAFETY: as make_temp_dir.
    let fd = unsafe { mkstemp(t.as_mut_ptr().cast()) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    t.pop();
    // SAFETY: a descriptor just made, this file's alone.
    Ok((unsafe { std::fs::File::from_raw_fd(fd) }, OsString::from_vec(t)))
}

// ---- copying ----------------------------------------------------------------------

/// The next part of `f` from `at` on that was ever written: (start, end). Ok(None): nothing
/// from there to its end. Err: the volume cannot say. The file's own place is moved.
pub fn next_data(f: &std::fs::File, at: u64) -> io::Result<Option<(u64, u64)>> {
    const ENXIO: i32 = 6;
    // SAFETY: an open file's place asked for.
    let data = unsafe { lseek(f.as_raw_fd(), at as i64, SEEK_DATA) };
    if data < 0 {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(ENXIO) { Ok(None) } else { Err(e) };
    }
    // SAFETY: as above.
    let hole = unsafe { lseek(f.as_raw_fd(), data, SEEK_HOLE) };
    if hole < 0 { Err(io::Error::last_os_error()) } else { Ok(Some((data as u64, hole as u64))) }
}

/// `f` read from the disk itself from here on: what the kernel keeps of it in memory is put on
/// the disk and let go.
pub fn read_past_cache(f: &std::fs::File) {
    #[cfg(target_os = "linux")]
    {
        const DONTNEED: c_int = 4;
        let _ = f.sync_data();
        // SAFETY: an open file, the whole of it.
        unsafe { posix_fadvise(f.as_raw_fd(), 0, 0, DONTNEED) };
    }
    #[cfg(target_os = "macos")]
    {
        const F_NOCACHE: c_int = 48;
        let _ = f.sync_all();
        // SAFETY: an open file; the call takes one int.
        unsafe { fcntl(f.as_raw_fd(), F_NOCACHE, 1 as c_int) };
    }
    read_ahead(f);
}

/// `f` is about to be read from its start to its end.
pub fn read_ahead(f: &std::fs::File) {
    #[cfg(target_os = "linux")]
    {
        const SEQUENTIAL: c_int = 2;
        // SAFETY: an open file, the whole of it.
        unsafe { posix_fadvise(f.as_raw_fd(), 0, 0, SEQUENTIAL) };
    }
    #[cfg(target_os = "macos")]
    {
        const F_RDAHEAD: c_int = 45;
        // SAFETY: an open file; the call takes one int.
        unsafe { fcntl(f.as_raw_fd(), F_RDAHEAD, 1 as c_int) };
    }
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn posix_fadvise(fd: c_int, off: i64, len: i64, advice: c_int) -> c_int;
}
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
    fn ioctl(fd: c_int, request: std::ffi::c_ulong, ...) -> c_int;
}

/// The whole of `from` as `to`'s own blocks, shared until one is written (FICLONE).
#[cfg(target_os = "linux")]
pub fn clone_blocks(from: &std::fs::File, to: &std::fs::File) -> io::Result<()> {
    const FICLONE: std::ffi::c_ulong = 0x4004_9409;
    // SAFETY: two open files; FICLONE takes the source's descriptor.
    done(unsafe { ioctl(to.as_raw_fd(), FICLONE, from.as_raw_fd()) })
}

/// Up to `len` bytes copied by the kernel from where `from` is to where `to` is, both moved on
/// (copy_file_range). 0: the end.
#[cfg(target_os = "linux")]
pub fn copy_range(from: &std::fs::File, to: &std::fs::File, len: usize) -> io::Result<usize> {
    #[cfg(target_arch = "x86_64")]
    const COPY_FILE_RANGE: c_long = 326;
    #[cfg(not(target_arch = "x86_64"))]
    const COPY_FILE_RANGE: c_long = 285;
    let none = std::ptr::null_mut::<i64>();
    // SAFETY: two open files; no offsets (their own places are used), no flags.
    let n = unsafe { syscall(COPY_FILE_RANGE, from.as_raw_fd(), none, to.as_raw_fd(), none, len, 0u32) };
    if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;

    unsafe extern "C" {
        fn clonefile(from: *const c_char, to: *const c_char, flags: u32) -> c_int;
        fn fcopyfile(from: c_int, to: c_int, state: *mut c_void, flags: u32) -> c_int;
        fn copyfile(from: *const c_char, to: *const c_char, state: *mut c_void, flags: u32) -> c_int;
        fn copyfile_state_alloc() -> *mut c_void;
        fn copyfile_state_free(state: *mut c_void) -> c_int;
        fn copyfile_state_get(state: *mut c_void, what: u32, to: *mut c_void) -> c_int;
        fn copyfile_state_set(state: *mut c_void, what: u32, from: *const c_void) -> c_int;
        fn chflags(path: *const c_char, flags: u32) -> c_int;
        fn lchflags(path: *const c_char, flags: u32) -> c_int;
        fn pathconf(path: *const c_char, name: c_int) -> c_long;
    }

    const ACL: u32 = 1;
    const XATTR: u32 = 4;
    const DATA: u32 = 8;
    const NOFOLLOW: u32 = (1 << 18) | (1 << 19);

    /// The whole item as the original's own blocks, made in one step with its mode, dates and
    /// attributes (clonefile). `owner`: its owner and group too.
    pub fn clone_item(from: &OsStr, to: &OsStr, owner: bool) -> io::Result<()> {
        let (a, b) = (c(from)?, c(to)?);
        // SAFETY: two NUL-terminated paths; CLONE_NOFOLLOW 1, CLONE_NOOWNERCOPY 2.
        done(unsafe { clonefile(a.as_ptr(), b.as_ptr(), if owner { 1 } else { 3 }) })
    }

    /// The attributes and the access list of an open file, onto another.
    pub fn carry_attributes(from: &std::fs::File, to: &std::fs::File) {
        // SAFETY: two open files, no state.
        unsafe { fcopyfile(from.as_raw_fd(), to.as_raw_fd(), std::ptr::null_mut(), XATTR | ACL) };
    }

    /// The same by path; of a link, the link's own.
    pub fn carry_attributes_at(from: &OsStr, to: &OsStr) {
        if let (Ok(a), Ok(b)) = (c(from), c(to)) {
            // SAFETY: two NUL-terminated paths, no state.
            unsafe { copyfile(a.as_ptr(), b.as_ptr(), std::ptr::null_mut(), XATTR | ACL | NOFOLLOW) };
        }
    }

    struct Told<'a> {
        on: &'a mut dyn FnMut(u64) -> bool,
        every: u64,
        last: u64,
        stopped: bool,
        failed: Option<io::Error>,
    }

    /// copyfile's word on how far it is.
    unsafe extern "C" fn said(what: c_int, stage: c_int, state: *mut c_void, _: *const c_char, _: *const c_char, ctx: *mut c_void) -> c_int {
        const COPY_DATA: c_int = 4;
        const GO: c_int = 0;
        const QUIT: c_int = 2;
        const ERR: c_int = 3;
        const PROGRESS: c_int = 4;
        // SAFETY: the context `copy_data` gave, on that call's stack while it runs.
        let t = unsafe { &mut *ctx.cast::<Told>() };
        // What went wrong ends the copy here: told to go on, it tries the same write again and
        // again (a full disk never ended).
        if stage == ERR {
            t.failed = Some(io::Error::last_os_error());
            return QUIT;
        }
        if what != COPY_DATA || stage != PROGRESS {
            return GO;
        }
        let mut done = 0i64;
        // SAFETY: COPYFILE_STATE_COPIED (8) fills an off_t.
        if unsafe { copyfile_state_get(state, 8, (&raw mut done).cast()) } != 0 || (done as u64) < t.last + t.every {
            return GO;
        }
        t.last = done as u64;
        if (t.on)(t.last) {
            return GO;
        }
        t.stopped = true;
        QUIT
    }

    /// How `copy_data` ended.
    pub enum Copied {
        /// all of it; the bytes last told of
        Whole(u64),
        /// `on` answered false
        Stopped,
        Failed(io::Error),
        /// this copy is not one the system makes (another kind of volume): nothing was said
        Refused,
    }

    /// The file's bytes by the system's own copy, `on` told every `every` bytes how far it is;
    /// its answer false stops it.
    pub fn copy_data(from: &std::fs::File, to: &std::fs::File, every: u64, on: &mut dyn FnMut(u64) -> bool) -> Copied {
        let mut t = Told { on, every, last: 0, stopped: false, failed: None };
        // SAFETY: the state is made, set and freed here; STATUS_CB (6) takes the function and
        // STATUS_CTX (7) the context, which outlives the call.
        let (r, e) = unsafe {
            let state = copyfile_state_alloc();
            copyfile_state_set(state, 6, said as *const c_void);
            copyfile_state_set(state, 7, (&raw mut t).cast_const().cast());
            let r = fcopyfile(from.as_raw_fd(), to.as_raw_fd(), state, DATA);
            let e = io::Error::last_os_error();
            copyfile_state_free(state);
            (r, e)
        };
        if t.stopped {
            return Copied::Stopped;
        }
        if r == 0 {
            return Copied::Whole(t.last);
        }
        if let Some(e) = t.failed {
            return Copied::Failed(e);
        }
        match e.raw_os_error() {
            Some(45 | 22) => Copied::Refused, // ENOTSUP, EINVAL
            _ => Copied::Failed(e),
        }
    }

    /// Kept out of sight by the system's own file manager (UF_HIDDEN in st_flags).
    pub const UF_HIDDEN: u32 = 0x8000;
    /// Not on this computer: reading it brings it down (SF_DATALESS).
    pub const SF_DATALESS: u32 = 0x4000_0000;

    /// An item's st_flags; `link`: a link's own.
    pub fn set_flags(path: &OsStr, flags: u32, link: bool) -> io::Result<()> {
        let p = c(path)?;
        // SAFETY: a NUL-terminated path.
        done(unsafe { if link { lchflags(p.as_ptr(), flags) } else { chflags(p.as_ptr(), flags) } })
    }

    /// Whether the volume `path` is on tells names apart by their case. None: it does not say.
    pub fn case_sensitive(path: &OsStr) -> Option<bool> {
        let p = c(path).ok()?;
        // SAFETY: a NUL-terminated path; _PC_CASE_SENSITIVE is 11.
        match unsafe { pathconf(p.as_ptr(), 11) } {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }

    #[repr(C)]
    struct AttrList {
        count: u16,
        reserved: u16,
        common: u32,
        volume: u32,
        dir: u32,
        file: u32,
        fork: u32,
    }

    /// Whether the volume `path` is on keeps extended attributes itself. On one that does not
    /// (FAT) the system keeps an item's in a file beside it, "._name". None: not told.
    pub fn keeps_attributes(path: &OsStr) -> Option<bool> {
        const ATTR_VOL_INFO: u32 = 0x8000_0000;
        const ATTR_VOL_CAPABILITIES: u32 = 0x0002_0000;
        const INTERFACES: usize = 1;
        const EXTENDED_ATTR: u32 = 0x4000;
        unsafe extern "C" {
            fn getattrlist(path: *const c_char, want: *const AttrList, buf: *mut u32, bytes: usize, options: u32) -> c_int;
        }
        let at = c(&mount_at(path)?.at).ok()?;
        let want = AttrList { count: 5, reserved: 0, common: 0, volume: ATTR_VOL_INFO | ATTR_VOL_CAPABILITIES, dir: 0, file: 0, fork: 0 };
        // the answer's length, then the four sets of abilities, then which of them are told
        let mut got = [0u32; 9];
        // SAFETY: a NUL-terminated path, and a buffer of the size said.
        if unsafe { getattrlist(at.as_ptr(), &want, got.as_mut_ptr(), core::mem::size_of_val(&got), 0) } != 0 {
            return None;
        }
        Some(got[1 + INTERFACES] & got[5 + INTERFACES] & EXTENDED_ATTR != 0)
    }

    #[repr(C)]
    #[derive(Clone)]
    struct StatFs {
        bsize: u32,
        iosize: i32,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        fsid: [i32; 2],
        owner: u32,
        kind: u32,
        flags: u32,
        subtype: u32,
        type_name: [u8; 16],
        on: [u8; 1024],
        from: [u8; 1024],
        flags_ext: u32,
        reserved: [u32; 7],
    }
    const _: () = assert!(core::mem::size_of::<StatFs>() == 2168);

    unsafe extern "C" {
        #[cfg_attr(target_arch = "x86_64", link_name = "getfsstat$INODE64")]
        fn getfsstat(buf: *mut StatFs, bytes: c_int, flags: c_int) -> c_int;
        #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
        fn statfs(path: *const c_char, buf: *mut StatFs) -> c_int;
    }

    fn text(b: &[u8]) -> OsString {
        let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        OsString::from_vec(b[..n].to_vec())
    }

    /// A volume mounted into the tree.
    #[derive(Clone, Debug)]
    pub struct Mount {
        pub at: OsString,
        /// what is mounted there ("/dev/disk3s1", "//user@server/share")
        pub from: OsString,
        /// "apfs", "smbfs"
        pub kind: String,
        pub id: u64,
        /// MNT_*
        pub flags: u32,
    }

    pub const MNT_RDONLY: u32 = 0x1;
    pub const MNT_REMOVABLE: u32 = 0x200;
    pub const MNT_LOCAL: u32 = 0x1000;
    pub const MNT_DONTBROWSE: u32 = 0x10_0000;

    fn mount_of(s: &StatFs) -> Mount {
        Mount { at: text(&s.on), from: text(&s.from), kind: text(&s.type_name).to_string_lossy().into_owned(), id: (u64::from(s.fsid[0] as u32) << 32) | u64::from(s.fsid[1] as u32), flags: s.flags }
    }

    /// The volumes mounted, as the system last knew them (none is asked anything).
    pub fn mounts() -> Vec<Mount> {
        const MNT_NOWAIT: c_int = 2;
        // SAFETY: no buffer: the count.
        let n = unsafe { getfsstat(std::ptr::null_mut(), 0, MNT_NOWAIT) };
        if n <= 0 {
            return Vec::new();
        }
        let mut all: Vec<StatFs> = Vec::with_capacity(n as usize + 8);
        // SAFETY: a buffer of the bytes said; the call fills the count it returns.
        unsafe {
            let got = getfsstat(all.as_mut_ptr(), (all.capacity() * core::mem::size_of::<StatFs>()) as c_int, MNT_NOWAIT);
            all.set_len((got.max(0) as usize).min(all.capacity()));
        }
        all.iter().map(mount_of).collect()
    }

    fn stat_fs(path: &OsStr) -> Option<StatFs> {
        let p = c(path).ok()?;
        let mut s = std::mem::MaybeUninit::<StatFs>::uninit();
        // SAFETY: a statfs to fill, read only when it was.
        unsafe { (statfs(p.as_ptr(), s.as_mut_ptr()) == 0).then(|| s.assume_init()) }
    }

    /// Where what `f` opened is now.
    pub fn path_of(f: &std::fs::File) -> Option<OsString> {
        const F_GETPATH: c_int = 50;
        const MAXPATHLEN: usize = 1024;
        unsafe extern "C" {
            fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        }
        let mut buf = [0u8; MAXPATHLEN];
        // SAFETY: the system writes a NUL-terminated path of MAXPATHLEN bytes at most.
        let r = unsafe { fcntl(f.as_raw_fd(), F_GETPATH, buf.as_mut_ptr()) };
        let n = buf.iter().position(|&b| b == 0).filter(|&n| r == 0 && n > 0)?;
        Some(OsStr::from_bytes(&buf[..n]).to_os_string())
    }

    /// An item's name as its volume spells it (`path` may differ from it by case). A link: its
    /// own. None: it is not there, or its volume does not say.
    pub fn spelled_name(path: &OsStr) -> Option<OsString> {
        unsafe extern "C" {
            fn getattrlist(path: *const c_char, want: *const AttrList, buf: *mut u32, bytes: usize, options: u32) -> c_int;
        }
        const ATTR_CMN_NAME: u32 = 1;
        const FSOPT_NOFOLLOW: u32 = 1;
        let p = c(path).ok()?;
        let want = AttrList { count: 5, reserved: 0, common: ATTR_CMN_NAME, volume: 0, dir: 0, file: 0, fork: 0 };
        let mut buf = [0u32; 260];
        // SAFETY: a NUL-terminated path, one attribute asked, the buffer's own size.
        if unsafe { getattrlist(p.as_ptr(), &want, buf.as_mut_ptr(), size_of_val(&buf), FSOPT_NOFOLLOW) } != 0 {
            return None;
        }
        name_in(&buf)
    }

    /// A volume's own name, as the Finder shows it, by where it is mounted. None: it has none,
    /// or does not say. (A share that stopped answering can hold the call.)
    pub fn volume_name(at: &OsStr) -> Option<OsString> {
        unsafe extern "C" {
            fn getattrlist(path: *const c_char, want: *const AttrList, buf: *mut u32, bytes: usize, options: u32) -> c_int;
        }
        const ATTR_VOL_INFO: u32 = 0x8000_0000;
        const ATTR_VOL_NAME: u32 = 0x2000;
        let p = c(at).ok()?;
        let want = AttrList { count: 5, reserved: 0, common: 0, volume: ATTR_VOL_INFO | ATTR_VOL_NAME, dir: 0, file: 0, fork: 0 };
        let mut buf = [0u32; 260];
        // SAFETY: a NUL-terminated path, one attribute asked, the buffer's own size.
        if unsafe { getattrlist(p.as_ptr(), &want, buf.as_mut_ptr(), size_of_val(&buf), 0) } != 0 {
            return None;
        }
        name_in(&buf)
    }

    /// The one name an answer holds: after its whole length, where the name is, from that very
    /// word, and its length with its NUL.
    fn name_in(buf: &[u32]) -> Option<OsString> {
        let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let at = 4 + buf[1] as usize;
        let name = bytes.get(at..at.checked_add(buf[2] as usize)?)?;
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
        (!name.is_empty()).then(|| OsStr::from_bytes(name).to_os_string())
    }

    /// A folder's items with what each is, many in one call (getattrlistbulk).
    pub struct BulkDir {
        dir: std::fs::File,
        // (words: the system writes its records four bytes apart)
        buf: Vec<u32>,
    }

    impl BulkDir {
        pub fn open(dir: &OsStr) -> io::Result<BulkDir> {
            use std::os::unix::fs::OpenOptionsExt;
            let dir = std::fs::OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(dir)?;
            Ok(BulkDir { dir, buf: vec![0; 64 * 1024] })
        }

        /// The next items, each handed to `each`. Ok(false) at the end. ENOTSUP or
        /// EINVAL from the first call: the volume cannot be read so.
        pub fn next(&mut self, each: &mut dyn FnMut(crate::bulkdir::Item)) -> io::Result<bool> {
            use crate::bulkdir as b;
            unsafe extern "C" {
                fn getattrlistbulk(dir: c_int, want: *const AttrList, buf: *mut c_void, bytes: usize, options: u64) -> c_int;
            }
            const FSOPT_PACK_INVAL_ATTRS: u64 = 8;
            let want = AttrList { count: 5, reserved: 0, common: b::COMMON, volume: 0, dir: b::DIR_MOUNTSTATUS, file: b::FILE_DATALENGTH, fork: 0 };
            let n = loop {
                // SAFETY: an open folder, and a buffer of the bytes said.
                let n = unsafe { getattrlistbulk(self.dir.as_raw_fd(), &want, self.buf.as_mut_ptr().cast(), size_of_val(&self.buf[..]), FSOPT_PACK_INVAL_ATTRS) };
                if n >= 0 {
                    break n as usize;
                }
                let e = io::Error::last_os_error();
                if e.kind() != io::ErrorKind::Interrupted {
                    return Err(e);
                }
            };
            // SAFETY: the buffer's own words as bytes; every one was written at its making.
            let bytes = unsafe { std::slice::from_raw_parts(self.buf.as_ptr().cast::<u8>(), size_of_val(&self.buf[..])) };
            b::items(bytes, n, each);
            Ok(n > 0)
        }
    }

    /// A folder followed until it goes: `changed(gone)` for each change of what it holds
    /// (kqueue); on the caller's thread, which it keeps. Err: it may not be opened.
    pub fn follow_folder(path: &OsStr, changed: &mut dyn FnMut(bool)) -> io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Kevent {
            ident: usize,
            filter: i16,
            flags: u16,
            fflags: u32,
            data: isize,
            udata: *mut c_void,
        }
        unsafe extern "C" {
            fn kqueue() -> c_int;
            fn kevent(kq: c_int, want: *const Kevent, n: c_int, got: *mut Kevent, room: c_int, timeout: *const c_void) -> c_int;
        }
        const O_EVTONLY: i32 = 0x8000;
        const DELETE: u32 = 0x1;
        const WRITE: u32 = 0x2;
        const EXTEND: u32 = 0x4;
        const RENAME: u32 = 0x20;
        let f = std::fs::OpenOptions::new().read(true).custom_flags(O_EVTONLY).open(path)?;
        // SAFETY: a new queue, this function's alone.
        let kq = unsafe {
            let fd = kqueue();
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            std::os::fd::OwnedFd::from_raw_fd(fd)
        };
        // EVFILT_VNODE; EV_ADD | EV_CLEAR
        let want = Kevent { ident: f.as_raw_fd() as usize, filter: -4, flags: 0x21, fflags: DELETE | WRITE | EXTEND | RENAME, data: 0, udata: std::ptr::null_mut() };
        // SAFETY: one change given, none taken.
        done(unsafe { kevent(kq.as_raw_fd(), &want, 1, std::ptr::null_mut(), 0, std::ptr::null()) })?;
        loop {
            let mut got = want;
            // SAFETY: room for one; no limit of time.
            let n = unsafe { kevent(kq.as_raw_fd(), std::ptr::null(), 0, &mut got, 1, std::ptr::null()) };
            if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if n <= 0 {
                return Ok(());
            }
            let gone = got.fflags & (DELETE | RENAME) != 0;
            changed(gone);
            if gone {
                return Ok(());
            }
        }
    }

    /// The volume `path` is on.
    pub fn mount_at(path: &OsStr) -> Option<Mount> {
        stat_fs(path).as_ref().map(mount_of)
    }

    pub(super) fn space(path: &OsStr) -> Option<super::Space> {
        let s = stat_fs(path)?;
        let b = u64::from(s.bsize);
        Some(super::Space { available: s.bavail * b, total: s.blocks * b, read_only: s.flags & MNT_RDONLY != 0, no_programs: s.flags & 0x4 != 0 })
    }
}
#[cfg(target_os = "macos")]
pub use mac::*;

// ---- extended attributes ------------------------------------------------------------

/// The attributes an item carries beside its bytes, copied from one open file to another as
/// far as the other's volume takes them.
#[cfg(target_os = "linux")]
pub fn carry_attributes(from: &std::fs::File, to: &std::fs::File) {
    unsafe extern "C" {
        fn flistxattr(fd: c_int, list: *mut c_char, n: usize) -> isize;
        fn fgetxattr(fd: c_int, name: *const c_char, value: *mut c_void, n: usize) -> isize;
        fn fsetxattr(fd: c_int, name: *const c_char, value: *const c_void, n: usize, flags: c_int) -> c_int;
    }
    let (a, b) = (from.as_raw_fd(), to.as_raw_fd());
    // SAFETY: open files; each buffer with its own length.
    carry(
        &mut |buf| unsafe { flistxattr(a, buf.as_mut_ptr().cast(), buf.len()) },
        &mut |name, buf| unsafe { fgetxattr(a, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) },
        &mut |name, v| {
            unsafe { fsetxattr(b, name.as_ptr(), v.as_ptr().cast(), v.len(), 0) };
        },
    );
}

/// The same by path; of a link, the link's own.
#[cfg(target_os = "linux")]
pub fn carry_attributes_at(from: &OsStr, to: &OsStr) {
    unsafe extern "C" {
        fn llistxattr(path: *const c_char, list: *mut c_char, n: usize) -> isize;
        fn lgetxattr(path: *const c_char, name: *const c_char, value: *mut c_void, n: usize) -> isize;
        fn lsetxattr(path: *const c_char, name: *const c_char, value: *const c_void, n: usize, flags: c_int) -> c_int;
    }
    let (Ok(a), Ok(b)) = (c(from), c(to)) else { return };
    // SAFETY: NUL-terminated paths; each buffer with its own length.
    carry(
        &mut |buf| unsafe { llistxattr(a.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) },
        &mut |name, buf| unsafe { lgetxattr(a.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) },
        &mut |name, v| {
            unsafe { lsetxattr(b.as_ptr(), name.as_ptr(), v.as_ptr().cast(), v.len(), 0) };
        },
    );
}

/// Names listed, each read and put. A call with an empty buffer answers the length wanted.
#[cfg(target_os = "linux")]
fn carry(list: &mut dyn FnMut(&mut [u8]) -> isize, get: &mut dyn FnMut(&CStr, &mut [u8]) -> isize, put: &mut dyn FnMut(&CStr, &[u8])) {
    let len = list(&mut []);
    if len <= 0 {
        return;
    }
    let mut names = vec![0u8; len as usize];
    let got = list(&mut names);
    if got <= 0 {
        return;
    }
    let mut value = Vec::new();
    for name in names[..got as usize].split_inclusive(|&b| b == 0) {
        let Ok(name) = CStr::from_bytes_with_nul(name) else { continue };
        let n = get(name, &mut []);
        if n < 0 {
            continue;
        }
        value.resize(n as usize, 0);
        if get(name, &mut value) == n {
            put(name, &value);
        }
    }
}

// ---- volumes ------------------------------------------------------------------------

/// A volume's room.
#[derive(Clone, Copy, Debug)]
pub struct Space {
    /// bytes this user may still write
    pub available: u64,
    pub total: u64,
    pub read_only: bool,
    /// programs on it are not run
    pub no_programs: bool,
}

/// The room on the volume `path` is on. A share that stopped answering can hold the call.
pub fn space(path: &OsStr) -> Option<Space> {
    #[cfg(target_os = "macos")]
    return mac::space(path);
    #[cfg(target_os = "linux")]
    {
        #[repr(C)]
        #[derive(Default)]
        struct StatVfs {
            bsize: c_ulong,
            frsize: c_ulong,
            blocks: u64,
            bfree: u64,
            bavail: u64,
            files: u64,
            ffree: u64,
            favail: u64,
            fsid: c_ulong,
            flag: c_ulong,
            namemax: c_ulong,
            spare: [c_int; 6],
        }
        use std::ffi::c_ulong;
        unsafe extern "C" {
            fn statvfs(path: *const c_char, buf: *mut StatVfs) -> c_int;
        }
        let p = c(path).ok()?;
        let mut s = StatVfs::default();
        // SAFETY: a NUL-terminated path and a statvfs to fill.
        if unsafe { statvfs(p.as_ptr(), &mut s) } != 0 {
            return None;
        }
        let b = s.frsize as u64;
        Some(Space { available: s.bavail * b, total: s.blocks * b, read_only: s.flag & 1 != 0, no_programs: s.flag & 8 != 0 })
    }
}

/// The number that names a file system's kind (statfs' f_type: tmpfs 0x01021994).
#[cfg(target_os = "linux")]
pub fn fs_magic(path: &OsStr) -> Option<u64> {
    unsafe extern "C" {
        fn statfs(path: *const c_char, buf: *mut c_long) -> c_int;
    }
    let p = c(path).ok()?;
    let mut s = [0 as c_long; 32]; // (struct statfs is 120 bytes; f_type its first word)
    // SAFETY: a NUL-terminated path and more room than the structure takes.
    (unsafe { statfs(p.as_ptr(), s.as_mut_ptr()) } == 0).then_some(s[0] as u64)
}

// ---- users and groups ------------------------------------------------------------------

#[repr(C)]
struct Passwd {
    name: *const c_char,
    passwd: *const c_char,
    uid: u32,
    gid: u32,
    #[cfg(target_os = "macos")]
    change: i64,
    #[cfg(target_os = "macos")]
    class: *const c_char,
    gecos: *const c_char,
    dir: *const c_char,
    shell: *const c_char,
    #[cfg(target_os = "macos")]
    expire: i64,
}

#[repr(C)]
struct Group {
    name: *const c_char,
    passwd: *const c_char,
    gid: u32,
    members: *const *const c_char,
}

/// What a lookup's record is asked for, while its texts are there. `call` fills the record.
fn looked<R, T>(call: impl FnOnce(*mut R, *mut c_char, usize, *mut *mut R) -> c_int, of: impl FnOnce(&R) -> T) -> Option<T> {
    let mut buf = vec![0u8; 16384];
    let mut r = std::mem::MaybeUninit::<R>::uninit();
    let mut got = std::ptr::null_mut::<R>();
    if call(r.as_mut_ptr(), buf.as_mut_ptr().cast(), buf.len(), &mut got) != 0 || got.is_null() {
        return None;
    }
    // SAFETY: the call said it filled the record, whose texts are in `buf`.
    Some(of(unsafe { &*got }))
}

fn text_at(p: *const c_char) -> OsString {
    if p.is_null() {
        return OsString::new();
    }
    // SAFETY: a NUL-terminated text of the record.
    OsString::from_vec(unsafe { CStr::from_ptr(p) }.to_bytes().to_vec())
}

pub fn user_name(uid: u32) -> Option<OsString> {
    // SAFETY: a record and a buffer of the length said.
    looked(|r, b, n, g| unsafe { getpwuid_r(uid, r, b, n, g) }, |p: &Passwd| text_at(p.name))
}

pub fn group_name(gid: u32) -> Option<OsString> {
    // SAFETY: as user_name.
    looked(|r, b, n, g| unsafe { getgrgid_r(gid, r, b, n, g) }, |p: &Group| text_at(p.name))
}

pub fn user_id(name: &str) -> Option<u32> {
    let c = CString::new(name).ok()?;
    // SAFETY: as user_name, with a NUL-terminated name.
    looked(|r, b, n, g| unsafe { getpwnam_r(c.as_ptr(), r, b, n, g) }, |p: &Passwd| p.uid)
}

pub fn group_id(name: &str) -> Option<u32> {
    let c = CString::new(name).ok()?;
    // SAFETY: as user_name, with a NUL-terminated name.
    looked(|r, b, n, g| unsafe { getgrnam_r(c.as_ptr(), r, b, n, g) }, |p: &Group| p.gid)
}

/// The user's own folder as the system's list of users has it.
pub fn home_of(uid: u32) -> Option<OsString> {
    // SAFETY: as user_name.
    looked(|r, b, n, g| unsafe { getpwuid_r(uid, r, b, n, g) }, |p: &Passwd| text_at(p.dir)).filter(|d| !d.is_empty())
}

pub fn uid() -> u32 {
    // SAFETY: no arguments; always answers.
    unsafe { getuid() }
}

/// The groups this program's user is in, their own first.
pub fn groups() -> Vec<u32> {
    // SAFETY: no arguments; then a list of the length said.
    unsafe {
        let mut out = vec![getgid()];
        let mut all = vec![0u32; 1024];
        let n = getgroups(all.len() as c_int, all.as_mut_ptr());
        out.extend(all.into_iter().take(n.max(0) as usize).filter(|&g| g != out[0]).collect::<Vec<_>>());
        out
    }
}

/// What the system counts against this process (its "memory" in Activity Monitor), and what of
/// it is in memory now.
#[cfg(target_os = "macos")]
pub fn memory_use() -> Option<(u64, u64)> {
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: u32, info: *mut u32, count: *mut u32) -> c_int;
    }
    const TASK_VM_INFO: u32 = 22;
    // task_vm_info_data_t, packed to 4 bytes: virtual_size @0, region_count and page_size @8,
    // resident_size @16 ... phys_footprint @144 (its first revision's last field)
    let mut info = [0u32; 128];
    let mut count = info.len() as u32;
    // SAFETY: this process's own task, and a buffer of the count said.
    if unsafe { task_info(mach_task_self_, TASK_VM_INFO, info.as_mut_ptr(), &mut count) } != 0 || count < 38 {
        return None;
    }
    let at = |byte: usize| u64::from(info[byte / 4]) | u64::from(info[byte / 4 + 1]) << 32;
    Some((at(144), at(16)))
}

/// The kernel's name and release ("Linux 6.8.0", "Darwin 24.1.0").
pub fn kernel() -> Option<String> {
    #[cfg(target_os = "macos")]
    const FIELD: usize = 256;
    #[cfg(not(target_os = "macos"))]
    const FIELD: usize = 65;
    let mut buf = vec![0u8; FIELD * 8];
    // SAFETY: a utsname is five or six fields of FIELD bytes.
    if unsafe { uname(buf.as_mut_ptr().cast()) } != 0 {
        return None;
    }
    let field = |i: usize| String::from_utf8_lossy(buf[i * FIELD..(i + 1) * FIELD].split(|&b| b == 0).next().unwrap_or(&[])).into_owned();
    Some(format!("{} {}", field(0), field(2)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn names_dates_and_users() {
        let dir = make_temp_dir(std::env::temp_dir().join("unixfs-").as_os_str()).unwrap();
        let at = |n: &str| std::path::Path::new(&dir).join(n).into_os_string();
        std::fs::write(at("a"), "one").unwrap();
        std::fs::write(at("b"), "two").unwrap();
        match rename_new(&at("a"), &at("b")) {
            Err((e, true)) => assert_eq!(e.kind(), io::ErrorKind::AlreadyExists),
            Err((_, false)) => {}
            Ok(()) => panic!("written over"),
        }
        set_times(&at("a"), None, Some((1_000_000_000, 500))).unwrap();
        let m = std::fs::metadata(at("a")).unwrap();
        assert_eq!((m.mtime(), m.uid()), (1_000_000_000, uid()));
        let me = user_name(uid()).unwrap();
        assert_eq!(user_id(me.to_str().unwrap()), Some(uid()));
        assert!(space(&dir).is_some_and(|s| s.total > 0 && s.available <= s.total));
        assert!(writable(&at("a")).is_ok() && enterable(&dir) && kernel().is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_written_parts_of_a_file() {
        use std::io::{Seek, Write};
        let (mut f, path) = make_temp_file(std::env::temp_dir().join("unixfs-").as_os_str()).unwrap();
        f.seek(io::SeekFrom::Start(8 << 20)).unwrap();
        f.write_all(&[1; 4096]).unwrap();
        f.sync_all().unwrap();
        if let Ok(Some((from, to))) = next_data(&f, 0) {
            assert!(from <= 8 << 20 && to >= (8 << 20) + 4096);
        }
        assert!(next_data(&f, (8 << 20) + 4096).is_ok_and(|p| p.is_none()));
        std::fs::remove_file(path).unwrap();
    }
}
