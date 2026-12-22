//! The kernel's routing socket, watched (DIL's dil_net_status_android.cpp and
//! dil_net_status_linux.cpp): an rtnetlink socket that hears links and addresses move, and
//! a pipe that wakes the thread waiting on it. Android 11+ refuses an app the bind (the
//! caller then asks on a timer instead, as DIL does).

use core::ffi::{c_int, c_void};

const AF_NETLINK: c_int = 16;
const SOCK_DGRAM: c_int = 2;
const SOCK_RAW: c_int = 3;
const SOCK_CLOEXEC: c_int = 0o2000000;
const SOCK_NONBLOCK: c_int = 0o4000;
const O_CLOEXEC: c_int = 0o2000000;
const O_NONBLOCK: c_int = 0o4000;
const NETLINK_ROUTE: c_int = 0;
const RTMGRP_LINK: u32 = 1;
const RTMGRP_IPV4_IFADDR: u32 = 0x10;
const RTMGRP_IPV6_IFADDR: u32 = 0x100;
const RTMGRP_IPV4_ROUTE: u32 = 0x40;
const RTMGRP_IPV6_ROUTE: u32 = 0x400;
const SOL_NETLINK: c_int = 270;
const NETLINK_ADD_MEMBERSHIP: c_int = 1;
const RTNLGRP_LINK: c_int = 1;
const RTNLGRP_IPV4_IFADDR: c_int = 5;
const RTNLGRP_IPV6_IFADDR: c_int = 9;
const POLLIN: i16 = 1;
const EINTR: c_int = 4;

#[repr(C)]
struct SockaddrNl {
    nl_family: u16,
    nl_pad: u16,
    nl_pid: u32,
    nl_groups: u32,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, proto: i32) -> i32;
    fn bind(s: i32, addr: *const c_void, len: u32) -> i32;
    fn setsockopt(s: i32, level: i32, name: i32, val: *const c_void, len: u32) -> i32;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn read(fd: c_int, buf: *mut c_void, len: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, len: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn pipe2(fds: *mut c_int, flags: c_int) -> c_int;
    fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
    fn shutdown(fd: c_int, how: c_int) -> c_int;
    fn send(fd: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
    fn if_indextoname(index: u32, name: *mut u8) -> *mut u8;
    #[cfg_attr(target_os = "android", link_name = "__errno")]
    #[cfg_attr(not(target_os = "android"), link_name = "__errno_location")]
    fn errno_location() -> *mut c_int;
}

fn errno() -> c_int {
    // SAFETY: the thread's errno slot.
    unsafe { *errno_location() }
}

/// An rtnetlink socket subscribed to links and addresses (and, with `routes`, routes).
pub struct RouteWatch(c_int);

impl RouteWatch {
    /// None when the kernel will not let this process bind one (Android 11+ for apps).
    pub fn open(routes: bool) -> Option<RouteWatch> {
        let mut groups = RTMGRP_LINK | RTMGRP_IPV4_IFADDR | RTMGRP_IPV6_IFADDR;
        if routes {
            groups |= RTMGRP_IPV4_ROUTE | RTMGRP_IPV6_ROUTE;
        }
        // SAFETY: plain socket calls on a descriptor this owns; the address is a local
        // sockaddr_nl of the right size.
        unsafe {
            let mut fd = socket(AF_NETLINK, SOCK_DGRAM | SOCK_CLOEXEC | SOCK_NONBLOCK, NETLINK_ROUTE);
            if fd < 0 {
                fd = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC | SOCK_NONBLOCK, NETLINK_ROUTE);
            }
            if fd < 0 {
                return None;
            }
            let addr = SockaddrNl { nl_family: AF_NETLINK as u16, nl_pad: 0, nl_pid: 0, nl_groups: groups };
            if bind(fd, (&addr as *const SockaddrNl).cast(), size_of::<SockaddrNl>() as u32) == 0 {
                return Some(RouteWatch(fd));
            }
            // the groups by number instead, as some kernels want
            let plain = SockaddrNl { nl_family: AF_NETLINK as u16, nl_pad: 0, nl_pid: 0, nl_groups: 0 };
            if bind(fd, (&plain as *const SockaddrNl).cast(), size_of::<SockaddrNl>() as u32) != 0 {
                close(fd);
                return None;
            }
            let joined = [RTNLGRP_LINK, RTNLGRP_IPV4_IFADDR, RTNLGRP_IPV6_IFADDR].iter().filter(|g| setsockopt(fd, SOL_NETLINK, NETLINK_ADD_MEMBERSHIP, (*g as *const c_int).cast(), 4) == 0).count();
            if joined == 0 {
                close(fd);
                return None;
            }
            Some(RouteWatch(fd))
        }
    }

    /// Reads and drops what is waiting.
    fn drain(&self) {
        let mut buf = [0u8; 4096];
        // SAFETY: a nonblocking read into a local buffer of its length.
        while unsafe { recv(self.0, buf.as_mut_ptr().cast(), buf.len(), 0) } > 0 {}
    }
}

impl Drop for RouteWatch {
    fn drop(&mut self) {
        // SAFETY: this owns the descriptor.
        unsafe { close(self.0) };
    }
}

/// A pipe that wakes the waiting thread (and tells it to look at its stop flag).
pub struct WakePipe {
    r: c_int,
    w: c_int,
}

impl WakePipe {
    pub fn new() -> Option<WakePipe> {
        let mut fds = [-1 as c_int; 2];
        // SAFETY: two ints for the two ends.
        (unsafe { pipe2(fds.as_mut_ptr(), O_CLOEXEC | O_NONBLOCK) } == 0).then_some(WakePipe { r: fds[0], w: fds[1] })
    }

    /// From any thread.
    pub fn poke(&self) {
        let c = 1u8;
        // SAFETY: one byte into a pipe this owns; a full pipe is already a wake.
        let _ = unsafe { write(self.w, (&c as *const u8).cast(), 1) };
    }

    fn drain(&self) {
        let mut c = [0u8; 64];
        // SAFETY: a nonblocking read into a local buffer of its length.
        while unsafe { read(self.r, c.as_mut_ptr().cast(), c.len()) } > 0 {}
    }
}

impl Drop for WakePipe {
    fn drop(&mut self) {
        // SAFETY: this owns both ends.
        unsafe {
            close(self.r);
            close(self.w);
        }
    }
}

/// What a wait saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Woke {
    /// the extra descriptor is readable (or hung up)
    pub extra: bool,
    /// the routing socket spoke (and was drained)
    pub changed: bool,
    /// the pipe was poked (and drained)
    pub poked: bool,
    /// the wait itself failed
    pub failed: bool,
}

/// Waits up to `timeout_ms` (-1: for ever) for the routing socket or the pipe.
pub fn wait(watch: Option<&RouteWatch>, wake: &WakePipe, timeout_ms: i32) -> Woke {
    wait_with(watch, wake, -1, timeout_ms)
}

/// wait(), and one more descriptor of the caller's (a D-Bus connection's), not drained.
pub fn wait_with(watch: Option<&RouteWatch>, wake: &WakePipe, extra: i32, timeout_ms: i32) -> Woke {
    // a negative fd is ignored by poll
    let mut fds = [PollFd { fd: wake.r, events: POLLIN, revents: 0 }, PollFd { fd: watch.map_or(-1, |w| w.0), events: POLLIN, revents: 0 }, PollFd { fd: extra, events: POLLIN, revents: 0 }];
    // SAFETY: three pollfds of ours.
    let rc = unsafe { poll(fds.as_mut_ptr(), 3, timeout_ms) };
    let mut out = Woke::default();
    if rc < 0 {
        out.failed = errno() != EINTR;
        return out;
    }
    if fds[0].revents != 0 {
        wake.drain();
        out.poked = true;
    }
    if let Some(w) = watch {
        if fds[1].revents & POLLIN != 0 {
            w.drain();
            out.changed = true;
        }
    }
    out.extra = extra >= 0 && fds[2].revents != 0;
    out
}

const POLLOUT: i16 = 4;

/// Waits for `fd` to be readable (or, `write`, writable) or for the pipe: 1 ready, 0 timed
/// out, 2 woken, -1 failed.
pub fn wait_fd(fd: i32, write: bool, wake: &WakePipe, timeout_ms: i32) -> i32 {
    let mut fds = [PollFd { fd, events: if write { POLLOUT } else { POLLIN }, revents: 0 }, PollFd { fd: wake.r, events: POLLIN, revents: 0 }];
    loop {
        // SAFETY: two pollfds of ours.
        let rc = unsafe { poll(fds.as_mut_ptr(), 2, timeout_ms) };
        if rc < 0 && errno() == EINTR {
            continue;
        }
        return match rc {
            r if r < 0 => -1,
            0 => 0,
            _ if fds[1].revents & POLLIN != 0 => 2,
            _ => 1,
        };
    }
}

/// shutdown(fd, SHUT_RDWR): a blocked read on it returns.
pub fn shutdown_fd(fd: i32) {
    // SAFETY: a plain call; a closed descriptor only fails.
    unsafe { shutdown(fd, 2) };
}

/// The interfaces of the main table's default routes (IPv4 and IPv6), each with its metric:
/// a dump of RTM_GETROUTE over a netlink socket of its own (one second at most).
pub fn default_routes() -> Vec<(String, i32)> {
    const RTM_NEWROUTE: u16 = 24;
    const RTM_GETROUTE: u16 = 26;
    const NLMSG_DONE: u16 = 3;
    const NLMSG_ERROR: u16 = 2;
    const NLM_F_REQUEST: u16 = 1;
    const NLM_F_DUMP: u16 = 0x300;
    const RT_TABLE_MAIN: u8 = 254;
    const RTN_UNICAST: u8 = 1;
    const RTA_OIF: u16 = 4;
    const RTA_PRIORITY: u16 = 6;
    const SOL_SOCKET: c_int = 1;
    const SO_RCVTIMEO: c_int = 20;
    let mut out = Vec::new();
    // SAFETY: a socket of ours; requests built in a local buffer; every reply read is parsed
    // within the bytes recv() said it wrote, each length checked before it is followed.
    unsafe {
        let fd = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
        if fd < 0 {
            return out;
        }
        let tv: [i64; 2] = [1, 0];
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, tv.as_ptr().cast(), 16);
        for family in [2u8, 10u8] {
            // nlmsghdr (16) + rtgenmsg (1), padded to 20
            let mut req = [0u8; 20];
            req[0..4].copy_from_slice(&17u32.to_ne_bytes());
            req[4..6].copy_from_slice(&RTM_GETROUTE.to_ne_bytes());
            req[6..8].copy_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
            req[8..12].copy_from_slice(&1u32.to_ne_bytes());
            req[16] = family;
            if send(fd, req.as_ptr().cast(), 17, 0) < 0 {
                break;
            }
            let mut done = false;
            let mut buf = vec![0u8; 16384];
            while !done {
                let n = recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0);
                if n <= 0 {
                    break;
                }
                let got = &buf[..n as usize];
                let mut at = 0usize;
                while at + 16 <= got.len() {
                    let len = u32::from_ne_bytes([got[at], got[at + 1], got[at + 2], got[at + 3]]) as usize;
                    let ty = u16::from_ne_bytes([got[at + 4], got[at + 5]]);
                    if len < 16 || at + len > got.len() {
                        break;
                    }
                    if ty == NLMSG_DONE || ty == NLMSG_ERROR {
                        done = true;
                        break;
                    }
                    // rtmsg: family, dst_len, src_len, tos, table, protocol, scope, type, flags(4)
                    let m = &got[at + 16..at + len];
                    if ty == RTM_NEWROUTE && m.len() >= 12 && m[1] == 0 && m[4] == RT_TABLE_MAIN && m[7] == RTN_UNICAST {
                        let (mut oif, mut metric) = (0i32, 0i32);
                        let mut a = 12usize;
                        while a + 4 <= m.len() {
                            let alen = u16::from_ne_bytes([m[a], m[a + 1]]) as usize;
                            let aty = u16::from_ne_bytes([m[a + 2], m[a + 3]]);
                            if alen < 4 || a + alen > m.len() {
                                break;
                            }
                            if alen >= 8 && (aty == RTA_OIF || aty == RTA_PRIORITY) {
                                let v = i32::from_ne_bytes([m[a + 4], m[a + 5], m[a + 6], m[a + 7]]);
                                if aty == RTA_OIF { oif = v } else { metric = v }
                            }
                            a += (alen + 3) & !3;
                        }
                        let mut name = [0u8; 16];
                        if oif > 0 && !if_indextoname(oif as u32, name.as_mut_ptr()).is_null() {
                            let end = name.iter().position(|&b| b == 0).unwrap_or(16);
                            out.push((String::from_utf8_lossy(&name[..end]).into_owned(), metric));
                        }
                    }
                    at += (len + 3) & !3;
                }
            }
        }
        close(fd);
    }
    out
}
