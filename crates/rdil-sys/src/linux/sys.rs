//! The C library's few calls the host makes that std does not: poll, an eventfd to wake
//! the loop, and the signals that close the app.

use core::ffi::{c_int, c_short, c_ulong, c_void};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicI32, Ordering};

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

const POLLIN: c_short = 1;
const POLLERR: c_short = 8;
const POLLHUP: c_short = 16;
const EFD_NONBLOCK: c_int = 0o4000;
const EFD_CLOEXEC: c_int = 0o2000000;
const SIGINT: c_int = 2;
const SIGPIPE: c_int = 13;
const SIGTERM: c_int = 15;
const SIG_IGN: usize = 1;

unsafe extern "C" {
    fn getuid() -> u32;
    fn poll(fds: *mut PollFd, n: c_ulong, timeout: c_int) -> c_int;
    fn eventfd(initial: u32, flags: c_int) -> c_int;
    fn signal(signum: c_int, handler: usize) -> usize;
    fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_NONBLOCK: c_int = 0o4000;

/// Writes to `fd` wait for room rather than fail: a pipe another process handed us may
/// be non-blocking.
pub fn set_blocking(fd: RawFd) {
    // SAFETY: two commands on a descriptor, with the int F_SETFL takes.
    unsafe {
        let flags = fcntl(fd, F_GETFL);
        if flags >= 0 && flags & O_NONBLOCK != 0 {
            fcntl(fd, F_SETFL, flags & !O_NONBLOCK);
        }
    }
}

/// Waits for input on any of `fds`, `timeout_ms` at most (None: no limit). `ready` says
/// which have something to read (or have hung up). A signal ends the wait too.
pub fn wait(fds: &[RawFd], timeout_ms: Option<u32>, ready: &mut Vec<bool>) {
    let mut p: Vec<PollFd> = fds.iter().map(|&fd| PollFd { fd, events: POLLIN, revents: 0 }).collect();
    let timeout = timeout_ms.map_or(-1, |t| t.min(i32::MAX as u32) as c_int);
    // SAFETY: the array's own length.
    let n = unsafe { poll(p.as_mut_ptr(), p.len() as c_ulong, timeout) };
    ready.clear();
    ready.extend(p.iter().map(|p| n > 0 && p.revents & (POLLIN | POLLERR | POLLHUP) != 0));
}

/// Whether `fd` has something to read within `timeout_ms`.
/// This process's real user id.
pub fn uid() -> u32 {
    // SAFETY: a plain call that cannot fail.
    unsafe { getuid() }
}

pub fn readable(fd: RawFd, timeout_ms: u32) -> bool {
    let mut ready = Vec::new();
    wait(&[fd], Some(timeout_ms), &mut ready);
    ready.first() == Some(&true)
}

/// A counter another thread (or a signal) bumps to wake a [`wait`].
#[derive(Debug)]
pub struct WakeFd {
    fd: OwnedFd,
}

impl WakeFd {
    pub fn new() -> Option<WakeFd> {
        // SAFETY: no pointers.
        let fd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
        // SAFETY: a descriptor just made, owned by nothing else.
        (fd >= 0).then(|| WakeFd { fd: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    pub fn wake(&self) {
        wake_raw(self.fd.as_raw_fd());
    }

    /// Empties it.
    pub fn drain(&self) {
        let mut v = 0u64;
        // SAFETY: eight bytes of ours.
        unsafe { read(self.fd.as_raw_fd(), (&raw mut v).cast(), 8) };
    }
}

fn wake_raw(fd: c_int) {
    let one = 1u64;
    // SAFETY: eight bytes of ours; a closed descriptor only fails. Async-signal-safe.
    unsafe { write(fd, (&raw const one).cast(), 8) };
}

static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);
static SIGNALLED: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(n: c_int) {
    SIGNALLED.store(n, Ordering::Release);
    let fd = SIGNAL_FD.load(Ordering::Acquire);
    if fd >= 0 {
        wake_raw(fd);
    }
}

/// SIGPIPE ignored (a clipboard or D-Bus peer that goes away is an error, not the end),
/// and SIGINT and SIGTERM noted, waking `wake`.
pub fn install_signals(wake: &WakeFd) {
    SIGNAL_FD.store(wake.fd(), Ordering::Release);
    // SAFETY: the handler only stores to atomics and writes to a descriptor.
    unsafe {
        signal(SIGPIPE, SIG_IGN);
        signal(SIGINT, on_signal as *const () as usize);
        signal(SIGTERM, on_signal as *const () as usize);
    }
}

/// Whether SIGINT or SIGTERM came since this was last asked.
pub fn take_quit_signal() -> bool {
    SIGNALLED.swap(0, Ordering::AcqRel) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake() {
        let w = WakeFd::new().unwrap();
        assert!(!readable(w.fd(), 0));
        w.wake();
        assert!(readable(w.fd(), 1000));
        w.drain();
        assert!(!readable(w.fd(), 0));
    }
}

/// SIGPIPE ignored: a peer that hangs up is an error from send(), not the end of the
/// process (what libcurl's users must arrange; the host does it too).
pub fn ignore_sigpipe() {
    // SAFETY: setting a signal's disposition to SIG_IGN.
    unsafe { signal(SIGPIPE, SIG_IGN) };
}
