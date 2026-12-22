//! The Wayland client, over libwayland-client loaded at run time (DIL's dil_wl.{h,cpp}
//! and the code wl_scan.py generates), with a safe surface.
//!
//! **Ids, not proxies** (D3). The connection owns every `wl_proxy` in an arena and hands
//! out [`Id`]s; a stale id is refused. **Every request is checked** against its message's
//! signature before libwayland sees it, so a wrong argument is a panic in a debug build and
//! a dropped request in release, never a bad read. **Events are queued**: one dispatcher
//! decodes each into an [`Event`] of owned values, which the host takes after
//! [`Connection::dispatch_pending`] and handles with nothing borrowed.

mod client;
mod protocols;

pub use client::*;
pub use protocols::*;

use super::dl::library;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr::{null, null_mut};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::os::fd::{FromRawFd, OwnedFd};

type Raw = *mut c_void;

/// wl_message: a request's or an event's name, signature and the interfaces of its
/// object arguments.
#[repr(C)]
pub struct Message {
    name: *const c_char,
    signature: *const c_char,
    types: *const *const Interface,
}

impl core::fmt::Debug for Interface {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// wl_interface.
#[repr(C)]
pub struct Interface {
    name: *const c_char,
    version: c_int,
    method_count: c_int,
    methods: *const Message,
    event_count: c_int,
    events: *const Message,
}

/// A message's table of argument interfaces.
pub struct Types<const N: usize>([*const Interface; N]);

// SAFETY: the three are read-only tables of pointers to 'static data.
unsafe impl Sync for Message {}
// SAFETY: as above.
unsafe impl Sync for Interface {}
// SAFETY: as above.
unsafe impl<const N: usize> Sync for Types<N> {}

impl Message {
    const fn new(name: &'static CStr, signature: &'static CStr, types: &'static [*const Interface]) -> Message {
        Message { name: name.as_ptr(), signature: signature.as_ptr(), types: types.as_ptr() }
    }
}

impl Interface {
    const fn new(name: &'static CStr, version: c_int, methods: &'static [Message], events: &'static [Message]) -> Interface {
        Interface { name: name.as_ptr(), version, method_count: methods.len() as c_int, methods: methods.as_ptr(), event_count: events.len() as c_int, events: events.as_ptr() }
    }

    pub fn name(&self) -> &'static str {
        // SAFETY: a literal of the generated table.
        unsafe { CStr::from_ptr(self.name) }.to_str().unwrap_or("")
    }

    pub fn version(&self) -> u32 {
        self.version as u32
    }

    fn requests(&self) -> &'static [Message] {
        // SAFETY: the generated table's own length.
        unsafe { core::slice::from_raw_parts(self.methods, self.method_count as usize) }
    }
}

impl Message {
    fn signature(&self) -> &'static [u8] {
        // SAFETY: a literal of the generated table.
        unsafe { CStr::from_ptr(self.signature) }.to_bytes()
    }
}

/// wl_argument.
#[repr(C)]
#[derive(Clone, Copy)]
union WlArgument {
    i: i32,
    u: u32,
    f: i32,
    s: *const c_char,
    o: Raw,
    n: u32,
    a: *const WlArray,
    h: i32,
}

#[repr(C)]
struct WlArray {
    size: usize,
    alloc: usize,
    data: *const c_void,
}

type Dispatcher = unsafe extern "C" fn(*const c_void, Raw, u32, *const Message, *mut WlArgument) -> c_int;

library! {
    struct WaylandClient = ["libwayland-client.so.0"] {
        fn wl_display_connect(*const c_char) -> Raw;
        fn wl_display_disconnect(Raw);
        fn wl_display_get_fd(Raw) -> c_int;
        fn wl_display_dispatch_pending(Raw) -> c_int;
        fn wl_display_flush(Raw) -> c_int;
        fn wl_display_roundtrip(Raw) -> c_int;
        fn wl_display_prepare_read(Raw) -> c_int;
        fn wl_display_read_events(Raw) -> c_int;
        fn wl_display_cancel_read(Raw);
        fn wl_display_get_error(Raw) -> c_int;
        fn wl_proxy_add_dispatcher(Raw, Dispatcher, *const c_void, *mut c_void) -> c_int;
        fn wl_proxy_destroy(Raw);
        fn wl_proxy_get_version(Raw) -> u32;
        fn wl_proxy_marshal_array(Raw, u32, *mut WlArgument);
        fn wl_proxy_marshal_array_constructor_versioned(Raw, u32, *mut WlArgument, *const Interface, u32) -> Raw;
    }
}

/// An object of the connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Id {
    index: u32,
    generation: u32,
}

impl Id {
    /// No object (a nullable argument left empty).
    pub const NONE: Id = Id { index: 0, generation: 0 };

    pub fn is_none(self) -> bool {
        self.generation == 0
    }

    pub fn is_some(self) -> bool {
        self.generation != 0
    }
}

/// A request's argument.
#[derive(Debug)]
pub enum Arg<'a> {
    Int(i32),
    Uint(u32),
    Fixed(f64),
    Str(&'a str),
    /// a string that may be left out
    OptStr(Option<&'a str>),
    Object(Id),
    /// where the new object goes in the argument list
    NewId,
    Fd(std::os::fd::BorrowedFd<'a>),
}

/// An event's argument.
#[derive(Debug)]
pub enum Value {
    Int(i32),
    Uint(u32),
    Fixed(f64),
    Str(String),
    Object(Id),
    Array(Vec<u8>),
    Fd(Option<OwnedFd>),
}

#[derive(Debug)]
pub struct Event {
    pub id: Id,
    pub interface: &'static Interface,
    pub opcode: u32,
    pub args: Vec<Value>,
}

impl Event {
    pub fn int(&self, i: usize) -> i32 {
        match self.args.get(i) {
            Some(Value::Int(v)) => *v,
            Some(Value::Uint(v)) => *v as i32,
            _ => 0,
        }
    }

    pub fn uint(&self, i: usize) -> u32 {
        match self.args.get(i) {
            Some(Value::Uint(v)) => *v,
            Some(Value::Int(v)) => *v as u32,
            _ => 0,
        }
    }

    pub fn fixed(&self, i: usize) -> f64 {
        match self.args.get(i) {
            Some(Value::Fixed(v)) => *v,
            _ => 0.0,
        }
    }

    pub fn str(&self, i: usize) -> &str {
        match self.args.get(i) {
            Some(Value::Str(s)) => s,
            _ => "",
        }
    }

    pub fn object(&self, i: usize) -> Id {
        match self.args.get(i) {
            Some(Value::Object(o)) => *o,
            _ => Id::NONE,
        }
    }

    pub fn array_u32(&self, i: usize) -> Vec<u32> {
        match self.args.get(i) {
            Some(Value::Array(a)) => a.as_chunks::<4>().0.iter().map(|b| u32::from_ne_bytes(*b)).collect(),
            _ => Vec::new(),
        }
    }

    pub fn take_fd(&mut self, i: usize) -> Option<OwnedFd> {
        match self.args.get_mut(i) {
            Some(Value::Fd(f)) => f.take(),
            _ => None,
        }
    }

    /// Whether the event is `opcode` of `interface`.
    pub fn is(&self, interface: &'static Interface, opcode: u32) -> bool {
        core::ptr::eq(self.interface, interface) && self.opcode == opcode
    }
}

struct Slot {
    proxy: Raw,
    generation: u32,
    interface: &'static Interface,
    /// made by libwayland or a helper library: not ours to destroy
    foreign: bool,
}

#[derive(Default)]
struct Objects {
    slots: Vec<Option<Slot>>,
    free: Vec<u32>,
    generation: u32,
    /// proxy address -> id, for the object arguments of events
    by_proxy: HashMap<usize, Id>,
    events: VecDeque<Event>,
}

impl Objects {
    fn insert(&mut self, proxy: Raw, interface: &'static Interface, foreign: bool) -> Id {
        self.generation += 1;
        let slot = Slot { proxy, generation: self.generation, interface, foreign };
        let index = match self.free.pop() {
            Some(i) => {
                self.slots[i as usize] = Some(slot);
                i
            }
            None => {
                self.slots.push(Some(slot));
                self.slots.len() as u32 - 1
            }
        };
        let id = Id { index, generation: self.generation };
        self.by_proxy.insert(proxy.addr(), id);
        id
    }

    fn get(&self, id: Id) -> Option<&Slot> {
        self.slots.get(id.index as usize)?.as_ref().filter(|s| s.generation == id.generation)
    }

    fn remove(&mut self, id: Id) -> Option<Slot> {
        self.get(id)?;
        let s = self.slots[id.index as usize].take()?;
        self.by_proxy.remove(&s.proxy.addr());
        self.free.push(id.index);
        Some(s)
    }
}

struct Shared {
    w: &'static WaylandClient,
    objects: RefCell<Objects>,
}

/// Called by libwayland for each event of an object rdil made a dispatcher for.
unsafe extern "C" fn dispatch(implementation: *const c_void, target: Raw, opcode: u32, message: *const Message, args: *mut WlArgument) -> c_int {
    // SAFETY: `implementation` is the Shared given to add_dispatcher, which outlives every
    // proxy (the Connection destroys them before it goes); `message` is of our tables.
    let (shared, message) = unsafe { (&*implementation.cast::<Shared>(), &*message) };
    let mut o = shared.objects.borrow_mut();
    let Some(&id) = o.by_proxy.get(&target.addr()) else { return 0 };
    let Some(interface) = o.get(id).map(|s| s.interface) else { return 0 };
    let types = message.types;
    let mut out = Vec::new();
    let mut n = 0;
    for &c in message.signature() {
        if c.is_ascii_digit() || c == b'?' {
            continue;
        }
        // SAFETY: libwayland hands one argument a signature letter, and the types table
        // has one entry a letter (the generator's).
        let (a, t) = unsafe { (*args.add(n), *types.add(n)) };
        n += 1;
        // SAFETY: the union member the letter names.
        out.push(unsafe {
            match c {
                b'i' => Value::Int(a.i),
                b'u' => Value::Uint(a.u),
                b'f' => Value::Fixed(f64::from(a.f) / 256.0),
                b's' => Value::Str(if a.s.is_null() { String::new() } else { CStr::from_ptr(a.s).to_string_lossy().into_owned() }),
                b'o' => Value::Object(o.by_proxy.get(&a.o.addr()).copied().unwrap_or(Id::NONE)),
                // an object the compositor made: libwayland has made its proxy, and it
                // needs its dispatcher before its first event is dispatched
                b'n' => {
                    if a.o.is_null() || t.is_null() {
                        Value::Object(Id::NONE)
                    } else {
                        let new = o.insert(a.o, &*t, false);
                        (shared.w.wl_proxy_add_dispatcher)(a.o, dispatch, implementation, null_mut());
                        Value::Object(new)
                    }
                }
                b'a' => {
                    let arr = a.a;
                    let bytes = if arr.is_null() || (*arr).size == 0 { Vec::new() } else { core::slice::from_raw_parts((*arr).data.cast::<u8>(), (*arr).size).to_vec() };
                    Value::Array(bytes)
                }
                // ours to close now
                b'h' => Value::Fd((a.h >= 0).then(|| OwnedFd::from_raw_fd(a.h))),
                _ => Value::Int(0),
            }
        });
    }
    o.events.push_back(Event { id, interface, opcode, args: out });
    0
}

/// A connection to the compositor.
pub struct Connection {
    display: Raw,
    /// boxed: its address is every proxy's implementation pointer
    shared: Box<Shared>,
    display_id: Id,
}

impl core::fmt::Debug for Connection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Connection")
    }
}

impl Connection {
    /// To the compositor WAYLAND_DISPLAY names. None when there is none, or no library.
    pub fn connect() -> Option<Connection> {
        let w = WaylandClient::get()?;
        // SAFETY: null asks for the display the environment names.
        let display = unsafe { (w.wl_display_connect)(null()) };
        if display.is_null() {
            return None;
        }
        let shared = Box::new(Shared { w, objects: RefCell::new(Objects::default()) });
        let display_id = shared.objects.borrow_mut().insert(display, &WL_DISPLAY, true);
        Some(Connection { display, shared, display_id })
    }

    /// The wl_display object.
    pub fn display(&self) -> Id {
        self.display_id
    }

    fn lib(&self) -> &'static WaylandClient {
        self.shared.w
    }

    pub fn alive(&self, id: Id) -> bool {
        self.shared.objects.borrow().get(id).is_some()
    }

    /// The proxy's address, for the helper libraries of this crate (EGL, libdecor,
    /// libwayland-cursor): null for a stale id.
    pub(crate) fn raw(&self, id: Id) -> Raw {
        self.shared.objects.borrow().get(id).map_or(null_mut(), |s| s.proxy)
    }

    /// The wl_display*, for EGL and Vulkan.
    pub fn display_ptr(&self) -> *mut c_void {
        self.display
    }

    /// The proxy of `id`, for Vulkan's surface. Null for a stale id.
    pub fn proxy_ptr(&self, id: Id) -> *mut c_void {
        self.raw(id)
    }

    /// A proxy a helper library made (a cursor's wl_buffer, libdecor's xdg_toplevel): it
    /// may be an argument and take requests, and is not destroyed here.
    pub(crate) fn adopt(&self, proxy: Raw, interface: &'static Interface) -> Id {
        if proxy.is_null() {
            return Id::NONE;
        }
        let mut o = self.shared.objects.borrow_mut();
        if let Some(&id) = o.by_proxy.get(&proxy.addr()) {
            return id;
        }
        o.insert(proxy, interface, true)
    }

    /// A foreign proxy's id let go of (its owner destroyed it).
    pub(crate) fn forget(&self, id: Id) {
        self.shared.objects.borrow_mut().remove(id);
    }

    pub fn version(&self, id: Id) -> u32 {
        let p = self.raw(id);
        if p.is_null() || id == self.display_id {
            return u32::from(!p.is_null());
        }
        // SAFETY: a live proxy.
        unsafe { (self.lib().wl_proxy_get_version)(p) }
    }

    /// The arguments as libwayland takes them, checked against the signature. `strings`
    /// keeps the C strings alive until the call.
    fn marshal(&self, message: &Message, args: &[Arg<'_>], strings: &mut Vec<std::ffi::CString>) -> Option<Vec<WlArgument>> {
        let mut out = Vec::with_capacity(args.len());
        let mut it = args.iter();
        let mut nullable = false;
        for &c in message.signature() {
            if c.is_ascii_digit() {
                continue;
            }
            if c == b'?' {
                nullable = true;
                continue;
            }
            let a = it.next()?;
            let v = match (c, a) {
                (b'i', Arg::Int(v)) => WlArgument { i: *v },
                (b'u', Arg::Uint(v)) => WlArgument { u: *v },
                (b'f', Arg::Fixed(v)) => WlArgument { f: (*v * 256.0) as i32 },
                (b's', Arg::Str(s)) => {
                    strings.push(std::ffi::CString::new(s.split('\0').next().unwrap_or("")).ok()?);
                    WlArgument { s: strings.last()?.as_ptr() }
                }
                (b's', Arg::OptStr(s)) if nullable || s.is_some() => match s {
                    Some(s) => {
                        strings.push(std::ffi::CString::new(s.split('\0').next().unwrap_or("")).ok()?);
                        WlArgument { s: strings.last()?.as_ptr() }
                    }
                    None => WlArgument { s: null() },
                },
                (b'o', Arg::Object(id)) => {
                    let p = self.raw(*id);
                    if p.is_null() && !nullable {
                        return None;
                    }
                    WlArgument { o: p }
                }
                (b'n', Arg::NewId) => WlArgument { o: null_mut() },
                (b'h', Arg::Fd(fd)) => WlArgument { h: std::os::fd::AsRawFd::as_raw_fd(fd) },
                _ => return None,
            };
            out.push(v);
            nullable = false;
        }
        it.next().is_none().then_some(out)
    }

    /// A request that makes no object.
    pub fn request(&self, id: Id, opcode: u32, args: &[Arg<'_>]) {
        let p = self.raw(id);
        let Some(interface) = self.shared.objects.borrow().get(id).map(|s| s.interface) else { return };
        let Some(message) = interface.requests().get(opcode as usize) else { return };
        let mut strings = Vec::with_capacity(2);
        let Some(mut a) = self.marshal(message, args, &mut strings) else {
            debug_assert!(false, "{}: bad arguments for request {opcode}", interface.name());
            return;
        };
        if message.signature().contains(&b'n') {
            debug_assert!(false, "{}: request {opcode} makes an object", interface.name());
            return;
        }
        // SAFETY: a live proxy, and arguments checked against the message's signature.
        unsafe { (self.lib().wl_proxy_marshal_array)(p, opcode, a.as_mut_ptr()) };
    }

    /// A request that makes an object of `interface` at `version`.
    pub fn create(&self, id: Id, opcode: u32, args: &[Arg<'_>], interface: &'static Interface, version: u32) -> Id {
        let p = self.raw(id);
        let Some(own) = self.shared.objects.borrow().get(id).map(|s| s.interface) else { return Id::NONE };
        let Some(message) = own.requests().get(opcode as usize) else { return Id::NONE };
        let mut strings = Vec::with_capacity(2);
        let Some(mut a) = self.marshal(message, args, &mut strings) else {
            debug_assert!(false, "{}: bad arguments for request {opcode}", own.name());
            return Id::NONE;
        };
        // SAFETY: as in request(); the new proxy's interface and version are given.
        let new = unsafe { (self.lib().wl_proxy_marshal_array_constructor_versioned)(p, opcode, a.as_mut_ptr(), interface, version.min(interface.version())) };
        if new.is_null() {
            return Id::NONE;
        }
        let nid = self.shared.objects.borrow_mut().insert(new, interface, false);
        let data = (&raw const *self.shared).cast::<c_void>();
        // SAFETY: a proxy just made, with no listener; Shared outlives it.
        unsafe { (self.lib().wl_proxy_add_dispatcher)(new, dispatch, data, null_mut()) };
        nid
    }

    /// wl_registry.bind: the global `name` as `interface`.
    pub fn bind(&self, registry: Id, name: u32, interface: &'static Interface, version: u32) -> Id {
        let version = version.min(interface.version());
        self.create(registry, wl_registry::req::BIND, &[Arg::Uint(name), Arg::Str(interface.name()), Arg::Uint(version), Arg::NewId], interface, version)
    }

    /// The destructor request (when the object has one: give its opcode), then the proxy.
    pub fn destroy(&self, id: Id, destructor: Option<u32>) {
        if !self.alive(id) || id == self.display_id {
            return;
        }
        if let Some(op) = destructor {
            self.request(id, op, &[]);
        }
        self.release(id);
    }

    /// The proxy alone (after a destructor request with arguments).
    pub fn release(&self, id: Id) {
        let slot = self.shared.objects.borrow_mut().remove(id);
        if let Some(s) = slot
            && !s.foreign
        {
            // SAFETY: the proxy this connection made, now unknown to the arena.
            unsafe { (self.lib().wl_proxy_destroy)(s.proxy) };
        }
    }

    // ---- the loop ----

    pub fn fd(&self) -> c_int {
        // SAFETY: a live display.
        unsafe { (self.lib().wl_display_get_fd)(self.display) }
    }

    /// Dispatches what is queued and takes the read intent. True: poll the fd now, and
    /// then call [`Connection::read`] or [`Connection::cancel_read`]. False: events were
    /// queued; handle them and call again.
    pub fn prepare_read(&self) -> bool {
        // SAFETY: a live display; the dispatcher borrows only the arena.
        unsafe {
            while (self.lib().wl_display_prepare_read)(self.display) != 0 {
                let n = (self.lib().wl_display_dispatch_pending)(self.display);
                if n != 0 {
                    return false;
                }
            }
        }
        true
    }

    pub fn read(&self) -> bool {
        // SAFETY: after prepare_read() answered true.
        unsafe { (self.lib().wl_display_read_events)(self.display) == 0 }
    }

    pub fn cancel_read(&self) {
        // SAFETY: as above.
        unsafe { (self.lib().wl_display_cancel_read)(self.display) };
    }

    pub fn dispatch_pending(&self) {
        // SAFETY: a live display.
        unsafe { (self.lib().wl_display_dispatch_pending)(self.display) };
    }

    /// False when the requests could not all be written yet.
    pub fn flush(&self) -> bool {
        // SAFETY: a live display.
        unsafe { (self.lib().wl_display_flush)(self.display) >= 0 }
    }

    /// Waits until the compositor has handled everything sent; its events are queued.
    pub fn roundtrip(&self) -> bool {
        // SAFETY: a live display; not inside a dispatch (the dispatcher only queues).
        unsafe { (self.lib().wl_display_roundtrip)(self.display) >= 0 }
    }

    /// The protocol or socket error that ended the connection, 0 for none.
    pub fn error(&self) -> i32 {
        // SAFETY: a live display.
        unsafe { (self.lib().wl_display_get_error)(self.display) }
    }

    pub fn next_event(&self) -> Option<Event> {
        self.shared.objects.borrow_mut().events.pop_front()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let proxies: Vec<Raw> = self.shared.objects.borrow().slots.iter().flatten().filter(|s| !s.foreign).map(|s| s.proxy).collect();
        for p in proxies {
            // SAFETY: proxies this connection made and still holds.
            unsafe { (self.lib().wl_proxy_destroy)(p) };
        }
        // SAFETY: the display connect() opened; nothing of it is used afterwards.
        unsafe { (self.lib().wl_display_disconnect)(self.display) };
    }
}
