//! What rdil-net's sockets need beyond std::net (DIL's dil_net_tcp.cpp, dil_net_udp.cpp,
//! dil_net_ifaddr.cpp): waiting on a socket with a timeout (poll / WSAPoll), a datagram
//! socket with SO_REUSEADDR or SO_BROADCAST set before it is bound, and the machine's IPv4
//! interfaces.

use core::ffi::c_void;
#[cfg(windows)]
use core::ptr::null_mut;

/// A socket's raw handle (a SOCKET on Windows, an fd elsewhere).
pub type Raw = u64;

/// One IPv4 interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    /// the address, network order bytes
    pub address: [u8; 4],
    pub prefix: u8,
    pub up: bool,
    pub loopback: bool,
}

#[cfg(windows)]
mod imp {
    use super::*;

    #[repr(C)]
    struct PollFd {
        fd: usize,
        events: i16,
        revents: i16,
    }

    #[repr(C)]
    struct WsaData {
        version: u16,
        high: u16,
        rest: [u8; 400],
    }

    #[repr(C)]
    struct SockaddrIn {
        family: u16,
        port: u16,
        addr: [u8; 4],
        zero: [u8; 8],
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fds: *mut PollFd, n: u32, timeout: i32) -> i32;
        fn WSAStartup(version: u16, data: *mut WsaData) -> i32;
        fn WSASocketW(af: i32, kind: i32, proto: i32, info: *mut c_void, group: u32, flags: u32) -> usize;
        fn setsockopt(s: usize, level: i32, name: i32, val: *const c_void, len: i32) -> i32;
        fn bind(s: usize, addr: *const SockaddrIn, len: i32) -> i32;
        fn closesocket(s: usize) -> i32;
        fn WSAGetLastError() -> i32;
    }

    const POLLRDNORM: i16 = 0x100;
    const POLLWRNORM: i16 = 0x10;
    const POLLERR: i16 = 0x1;
    const POLLHUP: i16 = 0x2;
    const SOL_SOCKET: i32 = 0xffff;
    const SO_REUSEADDR: i32 = 4;
    const SO_BROADCAST: i32 = 0x20;
    const SO_EXCLUSIVEADDRUSE: i32 = !SO_REUSEADDR;
    const INVALID_SOCKET: usize = usize::MAX;
    const WSA_FLAG_OVERLAPPED: u32 = 1;
    const WSA_FLAG_NO_HANDLE_INHERIT: u32 = 0x80;

    pub fn wait(s: Raw, read: bool, write: bool, ms: i32) -> i32 {
        let mut p = PollFd { fd: s as usize, events: (if read { POLLRDNORM } else { 0 }) | (if write { POLLWRNORM } else { 0 }), revents: 0 };
        // SAFETY: one pollfd.
        let r = unsafe { WSAPoll(&mut p, 1, ms) };
        if r > 0 && p.revents & (POLLERR | POLLHUP) != 0 && p.revents & (POLLRDNORM | POLLWRNORM) == 0 {
            return 1; // the next read or write says what went wrong
        }
        r.signum()
    }

    pub fn last_error() -> i32 {
        // SAFETY: a plain call.
        unsafe { WSAGetLastError() }
    }

    pub fn exclusive(s: Raw) {
        let yes: i32 = 1;
        // SAFETY: an int option.
        unsafe { setsockopt(s as usize, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, &yes as *const i32 as *const c_void, 4) };
    }

    pub fn udp(addr: [u8; 4], port: u16, reuse: bool, broadcast: bool) -> Result<Raw, i32> {
        let mut data = WsaData { version: 0, high: 0, rest: [0; 400] };
        // SAFETY: a plain call, balanced by the process's end.
        unsafe { WSAStartup(0x0202, &mut data) };
        // SAFETY: a plain socket call.
        let s = unsafe { WSASocketW(2, 2, 17, null_mut(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
        if s == INVALID_SOCKET {
            return Err(last_error());
        }
        let yes: i32 = 1;
        // SAFETY: int options on a live socket, then a sockaddr_in.
        unsafe {
            if reuse {
                setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &yes as *const i32 as *const c_void, 4);
            }
            if broadcast {
                setsockopt(s, SOL_SOCKET, SO_BROADCAST, &yes as *const i32 as *const c_void, 4);
            }
            let a = SockaddrIn { family: 2, port: port.to_be(), addr, zero: [0; 8] };
            if bind(s, &a, std::mem::size_of::<SockaddrIn>() as i32) != 0 {
                let e = last_error();
                closesocket(s);
                return Err(e);
            }
        }
        Ok(s as Raw)
    }

    #[repr(C)]
    struct SocketAddress {
        sockaddr: *const SockaddrIn,
        len: i32,
    }

    #[repr(C)]
    struct Unicast {
        length: u32,
        flags: u32,
        next: *const Unicast,
        address: SocketAddress,
        prefix_origin: i32,
        suffix_origin: i32,
        dad_state: i32,
        valid: u32,
        preferred: u32,
        lease: u32,
        on_link_prefix: u8,
    }

    #[repr(C)]
    struct Adapter {
        length: u32,
        if_index: u32,
        next: *const Adapter,
        adapter_name: *const u8,
        unicast: *const Unicast,
        anycast: *const c_void,
        multicast: *const c_void,
        dns: *const c_void,
        dns_suffix: *const u16,
        description: *const u16,
        friendly_name: *const u16,
        physical: [u8; 8],
        physical_len: u32,
        flags: u32,
        mtu: u32,
        if_type: u32,
        oper_status: i32,
    }

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersAddresses(family: u32, flags: u32, reserved: *mut c_void, out: *mut c_void, size: *mut u32) -> u32;
    }

    fn wide(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0;
        // SAFETY: a NUL-terminated string the system wrote.
        unsafe {
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        }
    }

    pub fn interfaces() -> Vec<Interface> {
        let mut out = Vec::new();
        let mut size = 16 * 1024u32;
        let mut buf: Vec<u64> = Vec::new();
        let mut rc = 111;
        for _ in 0..3 {
            if rc != 111 {
                break;
            }
            buf = vec![0; (size as usize).div_ceil(8)];
            // SAFETY: `buf` holds `size` bytes, 8-aligned.
            rc = unsafe { GetAdaptersAddresses(2, 0x2 | 0x4 | 0x8, null_mut(), buf.as_mut_ptr() as *mut c_void, &mut size) };
        }
        if rc != 0 {
            return out;
        }
        let mut a = buf.as_ptr() as *const Adapter;
        while !a.is_null() {
            // SAFETY: the list GetAdaptersAddresses wrote into `buf`.
            let ad = unsafe { &*a };
            let mut u = ad.unicast;
            while !u.is_null() {
                // SAFETY: as above.
                let un = unsafe { &*u };
                if !un.address.sockaddr.is_null() {
                    // SAFETY: a sockaddr the system wrote; its family says whether it is IPv4.
                    let sa = unsafe { &*un.address.sockaddr };
                    if sa.family == 2 {
                        out.push(Interface { name: wide(ad.friendly_name), address: sa.addr, prefix: un.on_link_prefix, up: ad.oper_status == 1, loopback: ad.if_type == 24 });
                    }
                }
                u = un.next;
            }
            a = ad.next;
        }
        out
    }
}

#[cfg(unix)]
mod imp {
    use super::*;

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    #[repr(C)]
    struct SockaddrIn {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        len: u8,
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        family: u8,
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        family: u16,
        port: u16,
        addr: [u8; 4],
        zero: [u8; 8],
    }

    #[repr(C)]
    struct IfAddrs {
        next: *const IfAddrs,
        name: *const u8,
        flags: u32,
        addr: *const SockaddrIn,
        netmask: *const SockaddrIn,
        broad: *const c_void,
        data: *const c_void,
    }

    unsafe extern "C" {
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
        fn socket(domain: i32, kind: i32, proto: i32) -> i32;
        fn setsockopt(s: i32, level: i32, name: i32, val: *const c_void, len: u32) -> i32;
        fn bind(s: i32, addr: *const c_void, len: u32) -> i32;
        fn close(fd: i32) -> i32;
        fn getifaddrs(out: *mut *const IfAddrs) -> i32;
        fn freeifaddrs(p: *const IfAddrs);
    }

    const POLLIN: i16 = 1;
    const POLLOUT: i16 = 4;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const SOL_SOCKET: i32 = 0xffff;
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    const SOL_SOCKET: i32 = 1;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const SO_REUSEADDR: i32 = 4;
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    const SO_REUSEADDR: i32 = 2;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const SO_BROADCAST: i32 = 0x20;
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    const SO_BROADCAST: i32 = 6;
    const IFF_UP: u32 = 1;
    const IFF_LOOPBACK: u32 = 8;

    pub fn wait(s: Raw, read: bool, write: bool, ms: i32) -> i32 {
        let mut p = PollFd { fd: s as i32, events: (if read { POLLIN } else { 0 }) | (if write { POLLOUT } else { 0 }), revents: 0 };
        // SAFETY: one pollfd.
        unsafe { poll(&mut p, 1, ms) }.signum()
    }

    pub fn last_error() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    pub fn exclusive(s: Raw) {
        let yes: i32 = 1;
        // SAFETY: an int option.
        unsafe { setsockopt(s as i32, SOL_SOCKET, SO_REUSEADDR, &yes as *const i32 as *const c_void, 4) };
    }

    pub fn udp(addr: [u8; 4], port: u16, reuse: bool, broadcast: bool) -> Result<Raw, i32> {
        // SAFETY: a plain socket call (AF_INET, SOCK_DGRAM).
        let s = unsafe { socket(2, 2, 0) };
        if s < 0 {
            return Err(last_error());
        }
        let yes: i32 = 1;
        // SAFETY: int options on a live socket, then a sockaddr_in.
        unsafe {
            if reuse {
                setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &yes as *const i32 as *const c_void, 4);
            }
            if broadcast {
                setsockopt(s, SOL_SOCKET, SO_BROADCAST, &yes as *const i32 as *const c_void, 4);
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            let a = SockaddrIn { len: 16, family: 2, port: port.to_be(), addr, zero: [0; 8] };
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            let a = SockaddrIn { family: 2, port: port.to_be(), addr, zero: [0; 8] };
            if bind(s, (&a as *const SockaddrIn).cast(), 16) != 0 {
                let e = last_error();
                close(s);
                return Err(e);
            }
        }
        Ok(s as Raw)
    }

    pub fn interfaces() -> Vec<Interface> {
        let mut out = Vec::new();
        let mut head: *const IfAddrs = core::ptr::null();
        // SAFETY: getifaddrs writes a list freed below.
        if unsafe { getifaddrs(&mut head) } != 0 {
            return out;
        }
        let mut a = head;
        while !a.is_null() {
            // SAFETY: the list getifaddrs made, alive until freeifaddrs.
            let i = unsafe { &*a };
            // SAFETY: as above; an address whose family says IPv4 is a sockaddr_in.
            unsafe {
                if !i.addr.is_null() && (*i.addr).family as u16 == 2 {
                    let mask = if i.netmask.is_null() { [0; 4] } else { (*i.netmask).addr };
                    let prefix = u32::from_be_bytes(mask).count_ones() as u8;
                    let name = std::ffi::CStr::from_ptr(i.name as *const core::ffi::c_char).to_string_lossy().into_owned();
                    out.push(Interface { name, address: (*i.addr).addr, prefix, up: i.flags & IFF_UP != 0, loopback: i.flags & IFF_LOOPBACK != 0 });
                }
            }
            a = i.next;
        }
        // SAFETY: from getifaddrs.
        unsafe { freeifaddrs(head) };
        out
    }
}

/// Waits until the socket can be read (or written), at most `ms`: 1 ready, 0 not yet,
/// -1 failed.
pub fn wait(s: Raw, read: bool, write: bool, ms: i32) -> i32 {
    imp::wait(s, read, write, ms)
}

/// The thread's last socket error.
pub fn last_error() -> i32 {
    imp::last_error()
}

/// SO_EXCLUSIVEADDRUSE on Windows, SO_REUSEADDR elsewhere: what a listening socket wants
/// before it is bound.
pub fn listener_option(s: Raw) {
    imp::exclusive(s)
}

/// A UDP socket bound to `addr:port`, with SO_REUSEADDR / SO_BROADCAST set first. The raw
/// handle is the caller's (std's `from_raw_socket` / `from_raw_fd`).
pub fn udp_bound(addr: [u8; 4], port: u16, reuse: bool, broadcast: bool) -> Result<Raw, i32> {
    imp::udp(addr, port, reuse, broadcast)
}

/// The machine's IPv4 interfaces.
pub fn interfaces() -> Vec<Interface> {
    imp::interfaces()
}

/// [`udp_bound`], as std's socket.
pub fn udp_socket(addr: [u8; 4], port: u16, reuse: bool, broadcast: bool) -> Result<std::net::UdpSocket, i32> {
    let r = imp::udp(addr, port, reuse, broadcast)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::FromRawSocket;
        // SAFETY: a socket just made here, owned by nothing else.
        Ok(unsafe { std::net::UdpSocket::from_raw_socket(r) })
    }
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;
        // SAFETY: a socket just made here, owned by nothing else.
        Ok(unsafe { std::net::UdpSocket::from_raw_fd(r as i32) })
    }
}
