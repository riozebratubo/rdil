//! A USB device spoken to through the kernel's own door (usbfs: /dev/bus/usb/BBB/DDD), no
//! library: an interface claimed, each transfer one ioctl. And the kernel's word that
//! something was plugged in or out (its uevent socket: what udev listens to, any user may).

use core::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn socket(domain: c_int, kind: c_int, proto: c_int) -> c_int;
    fn bind(fd: c_int, addr: *const c_void, len: c_uint) -> c_int;
    fn recv(fd: c_int, buf: *mut c_void, n: usize, flags: c_int) -> isize;
}

const USBDEVFS_CONTROL: c_ulong = 0xC018_5500;
const USBDEVFS_BULK: c_ulong = 0xC018_5502;
const USBDEVFS_GETDRIVER: c_ulong = 0x4104_5508;
const USBDEVFS_CLAIMINTERFACE: c_ulong = 0x8004_550F;
const USBDEVFS_RELEASEINTERFACE: c_ulong = 0x8004_5510;
const USBDEVFS_IOCTL: c_ulong = 0xC010_5512;
const USBDEVFS_CLEAR_HALT: c_ulong = 0x8004_5515;
const USBDEVFS_DISCONNECT: c_int = 0x5516;

#[repr(C)]
struct ControlTransfer {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout: u32,
    data: *mut c_void,
}

#[repr(C)]
struct BulkTransfer {
    ep: c_uint,
    len: c_uint,
    timeout: c_uint,
    data: *mut c_void,
}

#[repr(C)]
struct GetDriver {
    interface: c_uint,
    driver: [c_char; 256],
}

#[repr(C)]
struct ToDriver {
    interface: c_int,
    code: c_int,
    data: *mut c_void,
}

/// A device's node, open. Its transfers may be asked for from several threads at once (one
/// pipe each).
#[derive(Debug)]
pub struct Device(File);

fn done(rc: c_int) -> io::Result<usize> {
    if rc < 0 { Err(io::Error::last_os_error()) } else { Ok(rc as usize) }
}

impl Device {
    pub fn open(node: &Path) -> io::Result<Device> {
        std::fs::OpenOptions::new().read(true).write(true).open(node).map(Device)
    }

    fn with_number(&self, request: c_ulong, mut n: c_uint) -> io::Result<()> {
        // SAFETY: these requests read one unsigned int.
        done(unsafe { ioctl(self.0.as_raw_fd(), request, &mut n as *mut c_uint) }).map(|_| ())
    }

    /// EBUSY: a driver, or another program, has it.
    pub fn claim(&self, interface: u32) -> io::Result<()> {
        self.with_number(USBDEVFS_CLAIMINTERFACE, interface)
    }

    pub fn release(&self, interface: u32) {
        let _ = self.with_number(USBDEVFS_RELEASEINTERFACE, interface);
    }

    /// The driver on the interface ("usbfs": another program); None: no driver.
    pub fn driver(&self, interface: u32) -> Option<String> {
        let mut g = GetDriver { interface, driver: [0; 256] };
        // SAFETY: a usbdevfs_getdriver to fill.
        done(unsafe { ioctl(self.0.as_raw_fd(), USBDEVFS_GETDRIVER, &mut g as *mut GetDriver) }).ok()?;
        Some(g.driver.iter().take_while(|&&c| c != 0).map(|&c| char::from(c as u8)).collect())
    }

    /// The kernel's own driver taken off the interface.
    pub fn detach_driver(&self, interface: u32) {
        let mut d = ToDriver { interface: interface as c_int, code: USBDEVFS_DISCONNECT, data: std::ptr::null_mut() };
        // SAFETY: a usbdevfs_ioctl whose request takes no data.
        unsafe { ioctl(self.0.as_raw_fd(), USBDEVFS_IOCTL, &mut d as *mut ToDriver) };
    }

    fn bulk(&self, ep: u32, data: *mut u8, len: usize, ms: u32) -> io::Result<usize> {
        loop {
            let mut b = BulkTransfer { ep, len: len as c_uint, timeout: ms.max(1), data: data.cast() };
            // SAFETY: `len` bytes at `data`, the caller's slice, for the call's time.
            let r = done(unsafe { ioctl(self.0.as_raw_fd(), USBDEVFS_BULK, &mut b as *mut BulkTransfer) });
            if !r.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::Interrupted) {
                return r;
            }
        }
    }

    /// One transfer from an endpoint (bulk or interrupt; its address has 0x80). ENOMEM: too
    /// long for the kernel's own buffer.
    pub fn read(&self, ep: u32, to: &mut [u8], ms: u32) -> io::Result<usize> {
        self.bulk(ep, to.as_mut_ptr(), to.len(), ms)
    }

    /// ...and to one (none: an empty packet).
    pub fn write(&self, ep: u32, from: &[u8], ms: u32) -> io::Result<usize> {
        self.bulk(ep, from.as_ptr().cast_mut(), from.len(), ms)
    }

    /// A control request, `data` going or coming as its type says.
    pub fn control(&self, request_type: u8, request: u8, value: u16, index: u16, data: &mut [u8], ms: u32) -> io::Result<usize> {
        let mut c = ControlTransfer { request_type, request, value, index, length: data.len() as u16, timeout: ms.max(1), data: data.as_mut_ptr().cast() };
        // SAFETY: a usbdevfs_ctrltransfer over the caller's slice.
        done(unsafe { ioctl(self.0.as_raw_fd(), USBDEVFS_CONTROL, &mut c as *mut ControlTransfer) })
    }

    pub fn clear_halt(&self, ep: u32) {
        let _ = self.with_number(USBDEVFS_CLEAR_HALT, ep);
    }
}

/// The kernel's notices of devices.
#[derive(Debug)]
pub struct Notices(OwnedFd);

impl Notices {
    /// (Refused in some sandboxes.)
    pub fn open() -> io::Result<Notices> {
        #[repr(C)]
        struct Addr {
            family: u16,
            pad: u16,
            pid: u32,
            groups: u32,
        }
        const AF_NETLINK: c_int = 16;
        const DGRAM_CLOEXEC: c_int = 2 | 0o2000000;
        const KOBJECT_UEVENT: c_int = 15;
        let a = Addr { family: AF_NETLINK as u16, pad: 0, pid: 0, groups: 1 };
        // SAFETY: a new socket, owned at once; a sockaddr_nl of its size.
        unsafe {
            let fd = socket(AF_NETLINK, DGRAM_CLOEXEC, KOBJECT_UEVENT);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let s = OwnedFd::from_raw_fd(fd);
            done(bind(fd, (&a as *const Addr).cast(), size_of::<Addr>() as c_uint))?;
            Ok(Notices(s))
        }
    }

    fn next(&self, buf: &mut [u8], flags: c_int) -> io::Result<usize> {
        // SAFETY: at most the slice's length is written.
        let n = unsafe { recv(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), flags) };
        if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
    }

    /// Waits for a notice of a USB device; Err: no more will come.
    pub fn wait_usb(&self) -> io::Result<()> {
        const ENOBUFS: i32 = 105; // (some were lost)
        const USB: &[u8] = b"SUBSYSTEM=usb\0"; // (with its zero: not "usbmisc")
        let mut buf = [0u8; 8192];
        loop {
            match self.next(&mut buf, 0) {
                Ok(n) if buf[..n].windows(USB.len()).any(|w| w == USB) => return Ok(()),
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted || e.raw_os_error() == Some(ENOBUFS) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// What came already, passed over.
    pub fn drain(&self) {
        const MSG_DONTWAIT: c_int = 0x40;
        let mut buf = [0u8; 8192];
        while self.next(&mut buf, MSG_DONTWAIT).is_ok_and(|n| n > 0) {}
    }
}
