//! A USB interface through IOKit's USB family, no library: what is plugged in, read from the
//! I/O registry; one interface opened by its user client (IOUSBInterfaceInterface300), its
//! pipes read and written with a time limit; and the registry's word that one came or went.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::cf::{self, CFStringRef, CFTypeRef, Cf};
use core::ffi::{CStr, c_char, c_void};
use core::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const INTERFACE: &CStr = c"IOUSBHostInterface";

type Callback = extern "C" fn(*mut c_void, u32);

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    fn IOServiceGetMatchingService(port: u32, matching: CFTypeRef) -> u32;
    fn IOServiceGetMatchingServices(port: u32, matching: CFTypeRef, found: *mut u32) -> i32;
    fn IORegistryEntryIDMatching(entry: u64) -> CFTypeRef;
    fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: CFStringRef, alloc: *const c_void, options: u32) -> CFTypeRef;
    fn IORegistryEntrySearchCFProperty(entry: u32, plane: *const c_char, key: CFStringRef, alloc: *const c_void, options: u32) -> CFTypeRef;
    fn IOIteratorNext(it: u32) -> u32;
    fn IOObjectRelease(o: u32) -> i32;
    fn IOCreatePlugInInterfaceForService(service: u32, plugin: CFTypeRef, interface: CFTypeRef, out: *mut *mut *mut PlugIn, score: *mut i32) -> i32;
    fn IONotificationPortCreate(port: u32) -> *mut c_void;
    fn IONotificationPortGetRunLoopSource(port: *mut c_void) -> *mut c_void;
    fn IOServiceAddMatchingNotification(port: *mut c_void, kind: *const c_char, matching: CFTypeRef, on: Callback, ctx: *mut c_void, found: *mut u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: CFStringRef;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: CFStringRef);
    fn CFRunLoopRun();
    fn CFGetTypeID(v: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFUUIDCreateFromUUIDBytes(alloc: *const c_void, bytes: Uuid) -> CFTypeRef;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Uuid([u8; 16]);

const USER_CLIENT: Uuid = Uuid([0x2d, 0x97, 0x86, 0xc6, 0x9e, 0xf3, 0x11, 0xd4, 0xad, 0x51, 0x00, 0x0a, 0x27, 0x05, 0x28, 0x61]);
const PLUG_IN: Uuid = Uuid([0xc2, 0x44, 0xe8, 0x58, 0x10, 0x9c, 0x11, 0xd4, 0x91, 0xd4, 0x00, 0x50, 0xe4, 0xc6, 0x42, 0x6f]);
const INTERFACE_300: Uuid = Uuid([0xbc, 0xea, 0xad, 0xdc, 0x88, 0x4d, 0x4f, 0x27, 0x83, 0x40, 0x36, 0xd6, 0x9f, 0xab, 0x90, 0xf6]);

type Me = *mut c_void;

/// The start of an IOCFPlugInInterface.
#[repr(C)]
struct PlugIn {
    reserved: *const c_void,
    query: extern "C" fn(Me, Uuid, *mut *mut c_void) -> i32,
    add_ref: extern "C" fn(Me) -> u32,
    release: extern "C" fn(Me) -> u32,
}

#[repr(C)]
struct Request {
    kind: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    data: *mut c_void,
    done: u32,
    no_data_ms: u32,
    all_ms: u32,
}

type Ref = extern "C" fn(Me, u8) -> i32;
type Get = extern "C" fn(Me, *mut u8) -> i32;
type Plain = extern "C" fn(Me) -> i32;

/// IOUSBInterfaceInterface300 as far as it is used (IOUSBLib.h); the functions between are
/// kept by their number.
#[repr(C)]
struct Table {
    reserved: *const c_void,
    query: *const c_void,
    add_ref: *const c_void,
    release: extern "C" fn(Me) -> u32,
    async_4: [*const c_void; 4],
    open: Plain,
    close: Plain,
    class_10: [*const c_void; 7],
    number: Get,
    alternate_18: *const c_void,
    endpoints: Get,
    location_20: [*const c_void; 6],
    pipe: extern "C" fn(Me, u8, *mut u8, *mut u8, *mut u8, *mut u16, *mut u8) -> i32,
    status_27: *const c_void,
    abort: Ref,
    reset_29: [*const c_void; 2],
    read: extern "C" fn(Me, u8, *mut c_void, *mut u32) -> i32,
    write_32: [*const c_void; 5],
    control: extern "C" fn(Me, u8, *mut Request) -> i32,
    control_async_38: *const c_void,
    read_to: extern "C" fn(Me, u8, *mut c_void, *mut u32, u32, u32) -> i32,
    write_to: extern "C" fn(Me, u8, *mut c_void, u32, u32, u32) -> i32,
    async_41: [*const c_void; 3],
    open_seize: Plain,
    clear_both: Ref,
}

const _: () = assert!(core::mem::offset_of!(Table, number) == 17 * 8 && core::mem::offset_of!(Table, pipe) == 26 * 8);
const _: () = assert!(core::mem::offset_of!(Table, control) == 37 * 8 && core::mem::offset_of!(Table, clear_both) == 45 * 8);

// ---- the registry ----

/// One interface of a device plugged in.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// its entry's number, never given twice: plugged in again, it is another
    pub entry: u64,
    pub class: i32,
    pub subclass: i32,
    pub protocol: i32,
    /// the interface's own name, where it has one
    pub label: String,
    /// its device's
    pub manufacturer: String,
    pub product: String,
    pub serial: String,
    pub vendor: u16,
    pub model: u16,
}

fn number(v: CFTypeRef) -> Option<i32> {
    let v = Cf(v);
    if v.is_null() || unsafe { CFGetTypeID(v.0) != CFNumberGetTypeID() } { None } else { cf::number_value_i32(v.0) }
}

fn text(v: CFTypeRef) -> String {
    let v = Cf(v);
    if v.is_null() || unsafe { CFGetTypeID(v.0) != CFStringGetTypeID() } {
        return String::new();
    }
    cf::string_of(v.0).trim_end_matches([' ', '\0']).to_string()
}

/// The entry's own.
fn own(entry: u32, key: &str) -> CFTypeRef {
    unsafe { IORegistryEntryCreateCFProperty(entry, cf::cf_string(key).0, null_mut(), 0) }
}

/// The entry's or, failing that, of what it is part of (the device).
fn up(entry: u32, key: &str) -> CFTypeRef {
    const RECURSIVELY_PARENTS: u32 = 1 | 2;
    unsafe { IORegistryEntrySearchCFProperty(entry, c"IOService".as_ptr(), cf::cf_string(key).0, null_mut(), RECURSIVELY_PARENTS) }
}

/// The interfaces there are that `keep` takes (told by its class, subclass, protocol and name:
/// the device's own strings are asked for those alone). None: they could not be listed.
pub fn interfaces(keep: impl Fn(&Found) -> bool) -> Option<Vec<Found>> {
    let mut it = 0;
    // (the matching dictionary is consumed by the call)
    if unsafe { IOServiceGetMatchingServices(0, IOServiceMatching(INTERFACE.as_ptr()), &mut it) } != 0 {
        return None;
    }
    let mut out = Vec::new();
    loop {
        let e = unsafe { IOIteratorNext(it) };
        if e == 0 {
            break;
        }
        if let Some(class) = number(own(e, "bInterfaceClass")) {
            let mut f = Found { class, subclass: number(own(e, "bInterfaceSubClass")).unwrap_or(0), protocol: number(own(e, "bInterfaceProtocol")).unwrap_or(0), label: text(own(e, "kUSBString")), ..Found::default() };
            if keep(&f) && unsafe { IORegistryEntryGetRegistryEntryID(e, &mut f.entry) } == 0 {
                f.manufacturer = text(up(e, "USB Vendor Name"));
                f.product = text(up(e, "USB Product Name"));
                f.serial = text(up(e, "USB Serial Number"));
                f.vendor = number(up(e, "idVendor")).unwrap_or(0) as u16;
                f.model = number(up(e, "idProduct")).unwrap_or(0) as u16;
                out.push(f);
            }
        }
        unsafe { IOObjectRelease(e) };
    }
    unsafe { IOObjectRelease(it) };
    Some(out)
}

/// `changed` called whenever an interface may have come or gone. Runs a loop of its own on the
/// calling thread and does not return (but where the notices are refused).
pub fn watch(changed: Box<dyn Fn()>) {
    /// (read to its end, or it tells nothing more)
    fn drain(it: u32) {
        loop {
            let o = unsafe { IOIteratorNext(it) };
            if o == 0 {
                break;
            }
            unsafe { IOObjectRelease(o) };
        }
    }
    extern "C" fn on(ctx: *mut c_void, it: u32) {
        drain(it);
        // SAFETY: the Box leaked below.
        unsafe { (*ctx.cast::<Box<dyn Fn()>>())() };
    }
    unsafe {
        let port = IONotificationPortCreate(0);
        if port.is_null() {
            return;
        }
        let ctx = Box::into_raw(Box::new(changed));
        CFRunLoopAddSource(CFRunLoopGetCurrent(), IONotificationPortGetRunLoopSource(port), kCFRunLoopDefaultMode);
        for kind in [c"IOServiceFirstMatch", c"IOServiceTerminate"] {
            let mut it = 0;
            if IOServiceAddMatchingNotification(port, kind.as_ptr(), IOServiceMatching(INTERFACE.as_ptr()), on, ctx.cast(), &mut it) == 0 {
                drain(it);
            }
        }
        CFRunLoopRun();
    }
}

// ---- an interface opened ----

/// Why an interface was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shut {
    /// another program has it
    Held,
    Denied,
    Gone,
    Failed,
}

/// What a transfer that moved nothing says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Timeout,
    Stall,
    Gone,
    Error,
}

const NO_DEVICE: u32 = 0xE000_02C0;
const NOT_PRIVILEGED: u32 = 0xE000_02C1;
const EXCLUSIVE: u32 = 0xE000_02C5;
const NOT_OPEN: u32 = 0xE000_02CD;
const TIMEOUT: u32 = 0xE000_02D6;
const NOT_ATTACHED: u32 = 0xE000_02D9;
const NOT_PERMITTED: u32 = 0xE000_02E2;
const NOT_RESPONDING: u32 = 0xE000_02ED;
const PIPE_STALLED: u32 = 0xE000_404F;
const TRANSACTION_TIMEOUT: u32 = 0xE000_4051;

fn result(r: i32) -> Result<(), Fault> {
    match r as u32 {
        0 => Ok(()),
        TIMEOUT | TRANSACTION_TIMEOUT => Err(Fault::Timeout),
        PIPE_STALLED => Err(Fault::Stall),
        NO_DEVICE | NOT_RESPONDING | NOT_OPEN | NOT_ATTACHED => Err(Fault::Gone),
        _ => Err(Fault::Error),
    }
}

/// A pipe of the interface: its number there, the size of a full packet.
#[derive(Clone, Copy, Debug, Default)]
struct Pipe {
    at: u8,
    packet: u32,
}

/// An interface that is this program's until dropped, with its first bulk pipe each way and
/// its first interrupt pipe.
#[derive(Debug)]
pub struct Interface {
    itf: *mut *const Table,
    bulk_in: Pipe,
    bulk_out: Pipe,
    irq: Pipe,
    stopped: AtomicBool,
}

// SAFETY: the user client's calls may be made from any thread, several at once (one pipe each).
unsafe impl Send for Interface {}
unsafe impl Sync for Interface {}

/// Opens the interface of this entry; `seize`: asked for though another program has it (which
/// that program may answer).
pub fn open(entry: u64, seize: bool) -> Result<Interface, Shut> {
    let service = unsafe { IOServiceGetMatchingService(0, IORegistryEntryIDMatching(entry)) };
    if service == 0 {
        return Err(Shut::Gone);
    }
    let uuid = |u: Uuid| Cf(unsafe { CFUUIDCreateFromUUIDBytes(null_mut(), u) });
    let (mut plug, mut score) = (null_mut::<*mut PlugIn>(), 0);
    let made = unsafe { IOCreatePlugInInterfaceForService(service, uuid(USER_CLIENT).0, uuid(PLUG_IN).0, &mut plug, &mut score) };
    unsafe { IOObjectRelease(service) };
    if made != 0 || plug.is_null() {
        return Err(Shut::Failed);
    }
    let mut itf: *mut c_void = null_mut();
    // SAFETY: a plug-in's own table, released once done with.
    unsafe {
        ((**plug).query)(plug.cast(), INTERFACE_300, &mut itf);
        ((**plug).release)(plug.cast());
    }
    if itf.is_null() {
        return Err(Shut::Failed);
    }
    let mut i = Interface { itf: itf.cast(), bulk_in: Pipe::default(), bulk_out: Pipe::default(), irq: Pipe::default(), stopped: AtomicBool::new(false) };
    let mut r = (i.table().open)(i.me()) as u32;
    if r == EXCLUSIVE && seize {
        r = (i.table().open_seize)(i.me()) as u32;
    }
    match r {
        0 if i.find_pipes() => Ok(i),
        EXCLUSIVE => Err(Shut::Held),
        NOT_PERMITTED | NOT_PRIVILEGED => Err(Shut::Denied),
        NO_DEVICE => Err(Shut::Gone),
        _ => Err(Shut::Failed),
    }
}

impl Interface {
    fn me(&self) -> Me {
        self.itf.cast()
    }

    fn table(&self) -> &Table {
        // SAFETY: the interface's table, there until it is released (drop).
        unsafe { &**self.itf }
    }

    /// False when it has not the two bulk ones.
    fn find_pipes(&mut self) -> bool {
        const BULK: u8 = 2;
        const INTERRUPT: u8 = 3;
        let mut count = 0;
        if (self.table().endpoints)(self.me(), &mut count) != 0 {
            return false;
        }
        for at in 1..=count {
            let (mut dir, mut number, mut kind, mut packet, mut interval) = (0u8, 0u8, 0u8, 0u16, 0u8);
            if (self.table().pipe)(self.me(), at, &mut dir, &mut number, &mut kind, &mut packet, &mut interval) != 0 {
                continue;
            }
            let (which, usual) = match (kind, dir) {
                (BULK, 1) => (&mut self.bulk_in, 512),
                (BULK, 0) => (&mut self.bulk_out, 512),
                (INTERRUPT, 1) => (&mut self.irq, 64),
                _ => continue,
            };
            if which.at == 0 {
                *which = Pipe { at, packet: if packet == 0 { usual } else { u32::from(packet) } };
            }
        }
        self.bulk_in.at != 0 && self.bulk_out.at != 0
    }

    pub fn packet_in(&self) -> u32 {
        self.bulk_in.packet
    }

    pub fn packet_out(&self) -> u32 {
        self.bulk_out.packet
    }

    fn clear(&self, p: Pipe) {
        (self.table().clear_both)(self.me(), p.at);
    }

    pub fn clear_in(&self) {
        self.clear(self.bulk_in);
    }

    pub fn clear_out(&self) {
        self.clear(self.bulk_out);
    }

    /// (A transfer given up leaves the pipe stopped here: cleared.)
    fn after(&self, p: Pipe, r: i32) -> Result<(), Fault> {
        if r as u32 == TRANSACTION_TIMEOUT {
            self.clear(p);
        }
        result(r)
    }

    /// All of it to the device (none: an empty packet).
    pub fn write(&self, from: &[u8], ms: u32) -> Result<usize, Fault> {
        let r = (self.table().write_to)(self.me(), self.bulk_out.at, from.as_ptr().cast_mut().cast(), from.len() as u32, ms, ms);
        self.after(self.bulk_out, r).map(|()| from.len())
    }

    /// What one transfer of the device's brings.
    pub fn read(&self, to: &mut [u8], ms: u32) -> Result<usize, Fault> {
        let mut n = to.len() as u32;
        let r = (self.table().read_to)(self.me(), self.bulk_in.at, to.as_mut_ptr().cast(), &mut n, ms, ms);
        self.after(self.bulk_in, r).map(|()| n as usize)
    }

    /// ...of its interrupt pipe, which takes no time limit: until something comes, the device
    /// goes, or `stop_event` gives it up. (`ms`: how long it waits where there is no such pipe.)
    pub fn read_event(&self, to: &mut [u8], ms: u32) -> Result<usize, Fault> {
        let p = self.irq;
        if p.at == 0 || (to.len() as u32) < p.packet || self.stopped.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(u64::from(ms)));
            return Err(Fault::Timeout);
        }
        let mut n = to.len() as u32 / p.packet * p.packet;
        let r = result((self.table().read)(self.me(), p.at, to.as_mut_ptr().cast(), &mut n));
        if r == Err(Fault::Stall) {
            self.clear(p);
        }
        r.map(|()| n as usize)
    }

    pub fn stop_event(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if self.irq.at != 0 {
            (self.table().abort)(self.me(), self.irq.at);
        }
    }

    /// A request to the interface, `data` going or coming as its type says.
    pub fn control(&self, kind: u8, request: u8, value: u16, data: &mut [u8], ms: u32) -> Result<usize, Fault> {
        let mut number = 0;
        (self.table().number)(self.me(), &mut number);
        let mut q = Request { kind, request, value, index: u16::from(number), length: data.len() as u16, data: data.as_mut_ptr().cast(), done: 0, no_data_ms: ms, all_ms: ms };
        result((self.table().control)(self.me(), 0, &mut q)).map(|()| q.done as usize)
    }
}

impl Drop for Interface {
    fn drop(&mut self) {
        (self.table().close)(self.me());
        (self.table().release)(self.me());
    }
}
