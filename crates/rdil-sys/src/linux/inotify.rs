//! Following folders' changes: inotify, and the kernel's own word that a volume was mounted
//! or let go (/proc/self/mountinfo).

use std::ffi::{CString, OsStr, c_char, c_int, c_short, c_ulong, c_void};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;

pub const MODIFY: u32 = 0x2;
pub const ATTRIB: u32 = 0x4;
pub const CLOSE_WRITE: u32 = 0x8;
pub const MOVED_FROM: u32 = 0x40;
pub const MOVED_TO: u32 = 0x80;
pub const CREATE: u32 = 0x100;
pub const DELETE: u32 = 0x200;
/// the folder followed itself
pub const DELETE_SELF: u32 = 0x400;
pub const MOVE_SELF: u32 = 0x800;
/// said, never asked for: its volume went, too much happened to be told, the watch is over
pub const UNMOUNT: u32 = 0x2000;
pub const Q_OVERFLOW: u32 = 0x4000;
pub const IGNORED: u32 = 0x8000;
/// asked with: only when it is a folder
pub const ONLYDIR: u32 = 0x0100_0000;
/// said beside the rest: the item is a folder
pub const ISDIR: u32 = 0x4000_0000;

const NONBLOCK: c_int = 0o4000;
const CLOEXEC: c_int = 0o2000000;

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    fn poll(fds: *mut PollFd, n: c_ulong, timeout: c_int) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

/// One change: in the folder of watch `wd`, of the item `name` ("" for the folder itself).
/// `cookie`: the same number on the two halves of one move.
#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    pub wd: i32,
    pub mask: u32,
    pub cookie: u32,
    pub name: &'a OsStr,
}

/// The changes of the folders it is told to follow.
#[derive(Debug)]
pub struct Inotify {
    fd: OwnedFd,
}

impl Inotify {
    pub fn new() -> io::Result<Inotify> {
        // SAFETY: no pointers.
        let fd = unsafe { inotify_init1(NONBLOCK | CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a descriptor just made, owned by nothing else.
        Ok(Inotify { fd: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Follows `path`: the watch's number (the same one again for a folder followed already).
    pub fn add(&self, path: &OsStr, mask: u32) -> io::Result<i32> {
        let p = CString::new(path.as_bytes())?;
        // SAFETY: a NUL-terminated path.
        let wd = unsafe { inotify_add_watch(self.fd(), p.as_ptr(), mask) };
        if wd < 0 { Err(io::Error::last_os_error()) } else { Ok(wd) }
    }

    pub fn remove(&self, wd: i32) {
        // SAFETY: no pointers; a watch that is gone is only an error.
        unsafe { inotify_rm_watch(self.fd(), wd) };
    }

    /// What was told and not read yet (never waits). False: there was nothing.
    pub fn take(&self, each: &mut dyn FnMut(Change)) -> bool {
        const HEAD: usize = 16;
        let mut buf = vec![0u8; 16 * 1024];
        // SAFETY: the buffer's own length.
        let got = unsafe { read(self.fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if got <= 0 {
            return false;
        }
        let mut rest = &buf[..got as usize];
        while rest.len() >= HEAD {
            let word = |i: usize| u32::from_ne_bytes([rest[i], rest[i + 1], rest[i + 2], rest[i + 3]]);
            let end = (HEAD + word(12) as usize).min(rest.len());
            let name = &rest[HEAD..end];
            // (padded with zeros)
            let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
            each(Change { wd: word(0) as i32, mask: word(4), cookie: word(8), name: OsStr::from_bytes(name) });
            rest = &rest[end..];
        }
        true
    }
}

/// The kernel's list of what is mounted, which says when it changes.
#[derive(Debug)]
pub struct Mounts(File);

impl Mounts {
    pub fn open() -> io::Result<Mounts> {
        File::open("/proc/self/mountinfo").map(Mounts)
    }

    /// Read to its end, so that the next change is told.
    pub fn read_again(&mut self) {
        let mut all = Vec::new();
        let _ = self.0.seek(SeekFrom::Start(0));
        let _ = self.0.read_to_end(&mut all);
    }
}

/// Waits until a folder followed has changed or a volume came or went (either may be), or
/// `also` has something to read, `timeout_ms` at most (None: no limit). None: it cannot wait.
pub fn wait(folders: &Inotify, mounts: Option<&Mounts>, also: Option<RawFd>, timeout_ms: Option<u32>) -> Option<(bool, bool, bool)> {
    const IN: c_short = 1;
    const PRI: c_short = 2;
    const ERR: c_short = 8;
    let of = |fd: Option<RawFd>, events| PollFd { fd: fd.unwrap_or(-1), events, revents: 0 }; // (-1: passed over)
    let mut p = [of(Some(folders.fd()), IN), of(mounts.map(|m| m.0.as_raw_fd()), PRI | ERR), of(also, IN)];
    // SAFETY: three of them.
    let n = unsafe { poll(p.as_mut_ptr(), 3, timeout_ms.map_or(-1, |t| t.min(i32::MAX as u32) as c_int)) };
    if n < 0 {
        return (io::Error::last_os_error().kind() == io::ErrorKind::Interrupted).then_some((false, false, false));
    }
    Some((p[0].revents & IN != 0, p[1].revents & (PRI | ERR) != 0, p[2].revents != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_is_told() {
        let dir = std::env::temp_dir().join(format!("rdil-inotify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let i = Inotify::new().unwrap();
        let wd = i.add(dir.as_os_str(), CREATE | DELETE | ONLYDIR).unwrap();
        assert!(!i.take(&mut |_| {}));
        std::fs::write(dir.join("a name.txt"), b"x").unwrap();
        assert_eq!(wait(&i, None, None, Some(5000)), Some((true, false, false)));
        let mut told = Vec::new();
        i.take(&mut |c| told.push((c.wd, c.mask, c.name.to_os_string())));
        assert_eq!(told, [(wd, CREATE, "a name.txt".into())]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
