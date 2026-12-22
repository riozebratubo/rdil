//! Linux (DIL's dil_bt_bluez.cpp): a BlueZ GATT central over
//! rdil-dbus, behind the same API, with `Link` unchanged.
//!
//! Threads. An rdil-dbus Connection is one thread's, so this backend owns one of its own
//! and a worker thread that polls it. The frame thread's calls become commands the worker
//! runs (a mutex-guarded queue and a wake descriptor); everything the worker learns -- an
//! advert, a notification, an answer -- is posted to the frame thread, where the handlers
//! live in registries by number, as the Windows backend's do: a posted closure carries
//! only what is Send, and no handler runs after its scan's stop() or its link's close().
//!
//! What the worker mirrors. org.bluez's ObjectManager tree (GetManagedObjects at connect,
//! then InterfacesAdded / InterfacesRemoved / PropertiesChanged), as path -> interface ->
//! properties: the adapter (Powered), devices (Address, Name, RSSI, ManufacturerData,
//! UUIDs, Connected, ServicesResolved, Paired), GATT services and characteristics (UUID,
//! Flags, Service, Device, MTU, Value).
//!
//! The mapping:
//! - power(): Adapter1.Powered of the first adapter; Unsupported with no BlueZ or no
//!   adapter, and until BlueZ's first picture has come (it is never waited for: on a
//!   machine with no adapter the bluetooth service never starts, and D-Bus holds a call
//!   to it for as long as it tries).
//! - a scan: Adapter1.SetDiscoveryFilter {Transport: "le", DuplicateData: true} +
//!   StartDiscovery, shared by every scan (counted); an advert is a Device1 that was added,
//!   or whose RSSI / ManufacturerData / ServiceData / UUIDs / Name moved while it has an
//!   RSSI, handed on through the scan's AdvertFilter.
//! - connect: Device1.Connect (retried), then ServicesResolved, both inside the connect
//!   timeout; a device BlueZ has not seen is made with Adapter1.ConnectDevice where offered.
//! - read / write: GattCharacteristic1.ReadValue / WriteValue {type: "request" | "command"},
//!   one at a time per link, each with its own timeout.
//! - subscribe: StartNotify / StopNotify; a notification is a Value change on a subscribed
//!   characteristic (not one a read of ours caused).
//! - Classic: paired() answers from the Paired devices; discovery and RFCOMM say
//!   "unsupported", as DIL's do.

use crate::filter::AdvertFilter;
use crate::{AccessDone, Advert, Characteristic, Device, Done, Gatt, GattEvents, GattOptions, Kind, NotifyFn, OnFound, OnStopped, Outcome, Power, Scan, ScanOptions, Service, State, WriteType, uuid};
use rdil_core::PostHost;
use rdil_core::post::Poster;
use rdil_dbus::{Connection, Kind as MsgKind, Message, Value};
use rdil_sys::linux::sys::{WakeFd, wait};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const SERVICE: &str = "org.bluez.GattService1";
const CHAR: &str = "org.bluez.GattCharacteristic1";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const OBJ_MGR: &str = "org.freedesktop.DBus.ObjectManager";
const DAEMON: &str = "org.freedesktop.DBus";

const GONE: &str = "the bluetooth service went away";
const DISCONNECTED: &str = "disconnected";

static NEXT: AtomicU64 = AtomicU64::new(1);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- what the frame thread and the worker share ----

type Cmd = Box<dyn FnOnce(&mut Bus) + Send>;

struct Shared {
    cmds: Mutex<VecDeque<Cmd>>,
    wake: WakeFd,
    quit: AtomicBool,
    /// BlueZ's first picture has come (or the bus said there is none): the commands run
    populated: AtomicBool,
    power: AtomicU8,
    paired: Mutex<Vec<Device>>,
    poster: Mutex<Option<Poster<Cx>>>,
    /// a power change came before anything could be told of it
    missed_power: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Shared {
    fn post(&self, f: impl FnOnce(&mut Cx) + Send + 'static) -> bool {
        let p = lock(&self.poster).clone();
        match p {
            Some(p) => {
                p.post(f);
                true
            }
            None => false,
        }
    }
}

static BUS: Mutex<Option<Arc<Shared>>> = Mutex::new(None);
/// set_bus_address(); "" for the system bus
static BUS_ADDRESS: Mutex<String> = Mutex::new(String::new());

fn power_code(p: Power) -> u8 {
    match p {
        Power::Unsupported => 0,
        Power::Off => 1,
        Power::TurningOn => 2,
        Power::On => 3,
        Power::TurningOff => 4,
    }
}

fn power_of(c: u8) -> Power {
    match c {
        1 => Power::Off,
        2 => Power::TurningOn,
        3 => Power::On,
        4 => Power::TurningOff,
        _ => Power::Unsupported,
    }
}

/// The worker, started the first time anything asks. Does not wait for BlueZ's first
/// picture (see the module's power()).
fn ensure() -> Arc<Shared> {
    let mut g = lock(&BUS);
    if let Some(s) = g.as_ref() {
        return s.clone();
    }
    let shared = Arc::new(Shared {
        cmds: Mutex::new(VecDeque::new()),
        wake: WakeFd::new().expect("an eventfd for the Bluetooth worker"),
        quit: AtomicBool::new(false),
        populated: AtomicBool::new(false),
        power: AtomicU8::new(power_code(Power::Unsupported)),
        paired: Mutex::new(Vec::new()),
        poster: Mutex::new(None),
        missed_power: AtomicBool::new(false),
        thread: Mutex::new(None),
    });
    let s2 = shared.clone();
    let th = std::thread::Builder::new().name("rdil-bt-bluez".into()).spawn(move || Bus::new(s2).run()).expect("the Bluetooth worker thread");
    *lock(&shared.thread) = Some(th);
    *g = Some(shared.clone());
    shared
}

/// The frame thread's poster, for what the worker tells: the latest context to call in.
fn keep_poster(cx: &mut Cx) -> Arc<Shared> {
    let s = ensure();
    *lock(&s.poster) = Some(PostHost::posted(cx).poster());
    s
}

fn run(cmd: impl FnOnce(&mut Bus) + Send + 'static) {
    let s = ensure();
    lock(&s.cmds).push_back(Box::new(cmd));
    s.wake.wake();
}

/// For tests and hosts (DIL's dil_bt_bluez.h): the bus BlueZ is reached on -- an address
/// ("unix:path=..."), or None for the system bus. `RDIL_BT_BUS_ADDRESS` (or DIL's
/// `DIL_BT_BUS_ADDRESS`) is the same from outside, and the default of this. Takes effect
/// for the next worker start: reset() after changing it.
pub fn set_bus_address(address: Option<&str>) {
    *lock(&BUS_ADDRESS) = address.unwrap_or_default().to_string();
}

/// Stops the worker and forgets every scan, link and cached object, so the next call
/// starts afresh. For tests; an app never needs it. Frame thread (this thread's handlers
/// are dropped too).
pub fn reset() {
    let s = lock(&BUS).take();
    if let Some(s) = s {
        s.quit.store(true, Ordering::Release);
        s.wake.wake();
        let th = lock(&s.thread).take();
        if let Some(th) = th {
            let _ = th.join();
        }
    }
    SCANS.with(|m| m.borrow_mut().clear());
    GATTS.with(|m| m.borrow_mut().clear());
}

// ---- the frame thread's side ----

struct ScanSide {
    scan: Weak<BzScan>,
    on_found: Option<OnFound>,
    on_stopped: Option<OnStopped>,
}

struct GattSide {
    gatt: Weak<BzGatt>,
    on_ready: Option<Box<dyn FnMut(&mut Cx)>>,
    on_notify: Option<Box<NotifyFn>>,
    on_closed: Option<Box<dyn FnMut(&mut Cx, &str)>>,
    dones: HashMap<u64, Done>,
}

thread_local! {
    static SCANS: RefCell<HashMap<u64, ScanSide>> = RefCell::new(HashMap::new());
    static GATTS: RefCell<HashMap<u64, GattSide>> = RefCell::new(HashMap::new());
}

struct BzScan {
    id: u64,
    live: Cell<bool>,
}

impl Scan for BzScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        SCANS.with(|m| m.borrow_mut().remove(&self.id));
        if !self.live.replace(false) {
            return;
        }
        let id = self.id;
        run(move |b| b.stop_scan(id));
    }
}

impl Drop for BzScan {
    fn drop(&mut self) {
        self.stop();
    }
}

fn scan_heard(cx: &mut Cx, id: u64, a: &Advert) {
    let f = SCANS.with(|m| m.borrow_mut().get_mut(&id).and_then(|s| s.on_found.take()));
    let Some(mut f) = f else { return };
    f(cx, a);
    SCANS.with(|m| {
        if let Some(s) = m.borrow_mut().get_mut(&id)
            && s.on_found.is_none()
        {
            s.on_found = Some(f);
        }
    });
}

/// The scan ended by itself (its time ran out, or why it failed): told once.
fn scan_stopped(cx: &mut Cx, id: u64, why: &str) {
    let side = SCANS.with(|m| m.borrow_mut().remove(&id));
    let Some(side) = side else { return };
    if let Some(s) = side.scan.upgrade() {
        s.live.set(false);
    }
    if let Some(f) = side.on_stopped {
        f(cx, why);
    }
}

#[derive(Clone)]
enum OpKind {
    Read,
    Write(Vec<u8>, WriteType),
    Subscribe(bool),
    Mtu,
    Rssi,
}

struct Op {
    kind: OpKind,
    svc: String,
    chr: String,
    /// the frame thread's Done, by number
    did: u64,
}

struct BzGatt {
    id: u64,
    address: String,
    state: Cell<State>,
    services: RefCell<Vec<Service>>,
    mtu: Cell<i32>,
    /// the link is over (the device's doing or the app's)
    closed: Cell<bool>,
}

impl BzGatt {
    fn queue(&self, cx: &mut Cx, kind: OpKind, svc: &str, chr: &str, done: Done) {
        let did = NEXT.fetch_add(1, Ordering::Relaxed);
        let have = GATTS.with(|m| m.borrow_mut().get_mut(&self.id).map(|g| g.dones.insert(did, done)).is_some());
        if !have {
            // closed by the app: nothing comes back
            return;
        }
        let gid = self.id;
        if self.closed.get() {
            // The device dropped the link (on_closed has run, or is on its way): the call
            // still gets its one answer.
            rdil_core::timer::after(cx, 0.0, move |cx| complete(cx, gid, did, &Outcome::failed(DISCONNECTED)));
            return;
        }
        let op = Op { kind, svc: svc.into(), chr: chr.into(), did };
        run(move |b| b.submit(gid, op));
    }
}

/// An operation's answer, until the app's close(): one that comes after the device
/// dropped the link ("disconnected") is still the call's one answer.
fn complete(cx: &mut Cx, gid: u64, did: u64, r: &Outcome) {
    let d = GATTS.with(|m| m.borrow_mut().get_mut(&gid).and_then(|g| g.dones.remove(&did)));
    if let Some(d) = d {
        d(cx, r);
    }
}

fn became_ready(cx: &mut Cx, gid: u64, services: Vec<Service>, mtu: i32) {
    let side = GATTS.with(|m| m.borrow_mut().get_mut(&gid).map(|g| (g.gatt.clone(), g.on_ready.take())));
    let Some((w, ready)) = side else { return };
    let Some(g) = w.upgrade() else { return };
    if g.closed.get() {
        return;
    }
    *g.services.borrow_mut() = services;
    g.mtu.set(mtu);
    g.state.set(State::Connected);
    drop(g);
    if let Some(mut f) = ready {
        f(cx);
        GATTS.with(|m| {
            if let Some(g) = m.borrow_mut().get_mut(&gid)
                && g.on_ready.is_none()
            {
                g.on_ready = Some(f);
            }
        });
    }
}

fn notified(cx: &mut Cx, gid: u64, svc: &str, chr: &str, value: &[u8]) {
    let open = GATTS.with(|m| m.borrow().get(&gid).and_then(|g| g.gatt.upgrade()).is_some_and(|g| !g.closed.get()));
    if !open {
        return;
    }
    let f = GATTS.with(|m| m.borrow_mut().get_mut(&gid).and_then(|g| g.on_notify.take()));
    if let Some(mut f) = f {
        f(cx, svc, chr, value);
        GATTS.with(|m| {
            if let Some(g) = m.borrow_mut().get_mut(&gid)
                && g.on_notify.is_none()
            {
                g.on_notify = Some(f);
            }
        });
    }
}

fn closed_by_device(cx: &mut Cx, gid: u64, why: &str) {
    let side = GATTS.with(|m| m.borrow_mut().get_mut(&gid).map(|g| (g.gatt.clone(), g.on_closed.take())));
    let Some((w, on_closed)) = side else { return };
    if let Some(g) = w.upgrade() {
        if g.closed.replace(true) {
            return;
        }
        g.state.set(State::Closed);
    }
    if let Some(mut f) = on_closed {
        f(cx, why);
        GATTS.with(|m| {
            if let Some(g) = m.borrow_mut().get_mut(&gid)
                && g.on_closed.is_none()
            {
                g.on_closed = Some(f);
            }
        });
    }
}

impl Gatt for BzGatt {
    fn state(&self) -> State {
        self.state.get()
    }
    fn address(&self) -> String {
        self.address.clone()
    }
    fn services(&self) -> Vec<Service> {
        self.services.borrow().clone()
    }
    fn mtu(&self) -> i32 {
        self.mtu.get()
    }
    fn read(&self, cx: &mut Cx, service: &str, characteristic: &str, done: Done) {
        self.queue(cx, OpKind::Read, service, characteristic, done);
    }
    fn write(&self, cx: &mut Cx, service: &str, characteristic: &str, value: &[u8], kind: WriteType, done: Done) {
        self.queue(cx, OpKind::Write(value.to_vec(), kind), service, characteristic, done);
    }
    fn subscribe(&self, cx: &mut Cx, service: &str, characteristic: &str, on: bool, done: Done) {
        self.queue(cx, OpKind::Subscribe(on), service, characteristic, done);
    }
    fn request_mtu(&self, cx: &mut Cx, _mtu: i32, done: Done) {
        // BlueZ negotiates it itself: what it settled on
        self.queue(cx, OpKind::Mtu, "", "", done);
    }
    fn read_rssi(&self, cx: &mut Cx, done: Done) {
        self.queue(cx, OpKind::Rssi, "", "", done);
    }
    fn close(&self) {
        // nothing is called again: the handlers, and what waits for an answer, go
        if GATTS.with(|m| m.borrow_mut().remove(&self.id)).is_none() {
            return;
        }
        let was_closed = self.closed.replace(true);
        self.state.set(State::Closed);
        if !was_closed {
            let gid = self.id;
            run(move |b| b.request_disconnect(gid, "", false));
        }
    }
}

impl Drop for BzGatt {
    fn drop(&mut self) {
        self.close();
    }
}

// ---- the API ----

pub fn power() -> Power {
    let s = ensure();
    // read after BlueZ's picture came: the caller knows the state, nothing was missed
    if s.populated.load(Ordering::Acquire) {
        s.missed_power.store(false, Ordering::Release);
    }
    power_of(s.power.load(Ordering::Acquire))
}

/// The listener itself is the facade's; here, a poster for the worker to tell it with,
/// and a change it could not tell before there was one.
pub fn watch_power(cx: &mut Cx, on: bool) {
    let s = keep_poster(cx);
    if on && s.missed_power.swap(false, Ordering::AcqRel) {
        let p = power_of(s.power.load(Ordering::Acquire));
        rdil_core::timer::after(cx, 0.0, move |cx| crate::announce(cx, p));
    }
}

pub fn request_power_on(cx: &mut Cx) -> bool {
    let s = keep_poster(cx);
    // Before BlueZ's first picture nothing says there is no adapter: the request waits for it.
    if s.populated.load(Ordering::Acquire) && power_of(s.power.load(Ordering::Acquire)) == Power::Unsupported {
        return false;
    }
    run(|b| b.set_powered(true));
    true
}

pub fn access_permissions() -> Vec<String> {
    Vec::new()
}

pub fn has_access() -> bool {
    true
}

pub fn request_access(cx: &mut Cx, done: AccessDone) {
    let mut d = Some(done);
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if let Some(d) = d.take() {
            d(cx, true);
        }
    });
}

pub fn scan_needs_location_on() -> bool {
    false
}

pub fn paired() -> Vec<Device> {
    lock(&ensure().paired).clone()
}

/// Classic discovery and RFCOMM: "unsupported", as DIL's (decision 19).
pub use crate::none::{connect_rfcomm, start_discovery};

pub fn start_scan(cx: &mut Cx, options: ScanOptions, on_found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    keep_poster(cx);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let s = Rc::new(BzScan { id, live: Cell::new(true) });
    SCANS.with(|m| m.borrow_mut().insert(id, ScanSide { scan: Rc::downgrade(&s), on_found: Some(on_found), on_stopped: Some(on_stopped) }));
    let sub = ScanSub { services: options.services.iter().map(|u| uuid(u)).collect(), filter: AdvertFilter::new(options.every_advert) };
    run(move |b| b.start_scan(id, sub));
    if options.duration_ms > 0 {
        let w = Rc::downgrade(&s);
        rdil_core::timer::after(cx, f64::from(options.duration_ms), move |cx| {
            let Some(s) = w.upgrade() else { return };
            if !s.live.get() {
                return;
            }
            let done = SCANS.with(|m| m.borrow_mut().get_mut(&s.id).and_then(|x| x.on_stopped.take()));
            s.stop();
            if let Some(f) = done {
                f(cx, "");
            }
        });
    }
    s
}

pub fn connect_gatt(cx: &mut Cx, address: &str, options: GattOptions, events: GattEvents) -> Rc<dyn Gatt> {
    keep_poster(cx);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let g = Rc::new(BzGatt { id, address: address.into(), state: Cell::new(State::Connecting), services: RefCell::new(Vec::new()), mtu: Cell::new(23), closed: Cell::new(false) });
    GATTS.with(|m| m.borrow_mut().insert(id, GattSide { gatt: Rc::downgrade(&g), on_ready: events.on_ready, on_notify: events.on_notify, on_closed: events.on_closed, dones: HashMap::new() }));
    let s = Session::new(id, address, options);
    run(move |b| b.begin_connect(s));
    g
}

// ---- the worker ----

type Props = BTreeMap<String, Value>;

#[derive(Default)]
struct Obj {
    ifaces: BTreeMap<String, Props>,
}

fn prop<'a>(o: &'a Obj, iface: &str, name: &str) -> Option<&'a Value> {
    o.ifaces.get(iface).and_then(|p| p.get(name))
}

fn read_props(dict: &Value, into: &mut Props) {
    for e in dict.items() {
        if let Value::Entry(k, v) = e
            && let Some(k) = k.str()
        {
            into.insert(k.to_string(), v.unwrap().clone());
        }
    }
}

fn bytes_of(v: &Value) -> Vec<u8> {
    match v.unwrap() {
        Value::Bytes(b) => b.clone(),
        other => other.items().iter().filter_map(|x| x.uint().map(|u| u as u8)).collect(),
    }
}

fn str_of(v: Option<&Value>) -> &str {
    v.and_then(Value::str).unwrap_or("")
}

fn is_true(v: Option<&Value>) -> bool {
    v.and_then(Value::bool).unwrap_or(false)
}

fn error_text_of(reply: &Message) -> String {
    let n = reply.error_name.as_str();
    if n == "org.freedesktop.DBus.Error.Disconnected" {
        return DISCONNECTED.into();
    }
    if n == "org.freedesktop.DBus.Error.Timeout" || n == "org.freedesktop.DBus.Error.NoReply" {
        return "timed out".into();
    }
    match reply.body.first().and_then(Value::str) {
        Some(t) if !t.is_empty() => format!("{n}: {t}"),
        _ => n.to_string(),
    }
}

fn error_reply(name: &str) -> Message {
    Message { kind: MsgKind::Error, error_name: name.into(), ..Message::default() }
}

fn properties_of(flags: Option<&Value>) -> i32 {
    let Some(flags) = flags else { return 0 };
    let mut p = 0;
    for f in flags.items() {
        p |= match f.str().unwrap_or("") {
            "broadcast" => crate::BROADCAST,
            "read" | "encrypt-read" | "encrypt-authenticated-read" | "secure-read" => crate::READ,
            "write-without-response" => crate::WRITE_NO_RESPONSE,
            "write" | "encrypt-write" | "encrypt-authenticated-write" | "secure-write" => crate::WRITE,
            "notify" => crate::NOTIFY,
            "indicate" => crate::INDICATE,
            "authenticated-signed-writes" => crate::SIGNED_WRITE,
            "extended-properties" => crate::EXTENDED,
            _ => 0,
        };
    }
    p
}

struct ScanSub {
    services: Vec<String>,
    /// what is news to this scan
    filter: AdvertFilter,
}

/// The worker's side of one link (the frame thread's BzGatt has the same number).
struct Session {
    gid: u64,
    address: String,
    dev_path: String,
    opt: GattOptions,
    connecting: bool,
    ready: bool,
    busy: bool,
    connected: bool,
    retries_left: i32,
    deadline: u64,
    ops: VecDeque<Op>,
    /// characteristic paths
    subscribed: BTreeSet<String>,
    /// the path a read of ours is outstanding on
    reading: String,
    /// the operation on the wire: "disconnected" if the link ends first
    inflight: Option<u64>,
}

impl Session {
    fn new(gid: u64, address: &str, opt: GattOptions) -> Session {
        Session { gid, address: address.into(), dev_path: String::new(), opt, connecting: true, ready: false, busy: false, connected: false, retries_left: opt.retries, deadline: 0, ops: VecDeque::new(), subscribed: BTreeSet::new(), reading: String::new(), inflight: None }
    }
}

type Reply = Box<dyn FnOnce(&mut Bus, &Message)>;

struct Pending {
    due: Instant,
    reply: Reply,
}

struct Deadline {
    id: u64,
    due: Instant,
    f: Box<dyn FnOnce(&mut Bus)>,
}

struct Bus {
    shared: Arc<Shared>,
    conn: Option<Connection>,
    objs: BTreeMap<String, Obj>,
    scans: BTreeMap<u64, ScanSub>,
    discovery_refs: i32,
    sessions: BTreeMap<u64, Session>,
    pending: HashMap<u32, Pending>,
    deadlines: Vec<Deadline>,
    next_deadline: u64,
    retry_after: Instant,
    last_power: Power,
}

fn connect_timeout(o: &GattOptions) -> u64 {
    if o.connect_timeout_ms > 0 { o.connect_timeout_ms as u64 } else { 20000 }
}

fn op_timeout(o: &GattOptions) -> u64 {
    if o.op_timeout_ms > 0 { o.op_timeout_ms as u64 } else { 10000 }
}

impl Bus {
    fn new(shared: Arc<Shared>) -> Bus {
        Bus { shared, conn: None, objs: BTreeMap::new(), scans: BTreeMap::new(), discovery_refs: 0, sessions: BTreeMap::new(), pending: HashMap::new(), deadlines: Vec::new(), next_deadline: 1, retry_after: Instant::now(), last_power: Power::Unsupported }
    }

    fn post(&self, f: impl FnOnce(&mut Cx) + Send + 'static) {
        self.shared.post(f);
    }

    fn run(mut self) {
        loop {
            // The bus first, then the commands: they need the picture of BlueZ it brings, so
            // they are held until it has come (or the bus has said there is none).
            if self.conn.is_none() && Instant::now() >= self.retry_after {
                self.connect_bus();
            }
            if self.shared.quit.load(Ordering::Acquire) {
                return;
            }
            if self.shared.populated.load(Ordering::Acquire) {
                let cmds: Vec<Cmd> = lock(&self.shared.cmds).drain(..).collect();
                for c in cmds {
                    c(&mut self);
                }
            }
            let now = Instant::now();
            let mut soonest: Option<Instant> = None;
            let mut sooner = |t: Instant| soonest = Some(soonest.map_or(t, |s: Instant| s.min(t)));
            self.pending.values().for_each(|p| sooner(p.due));
            self.deadlines.iter().for_each(|d| sooner(d.due));
            if self.conn.is_none() {
                // look for the bus again now and then
                sooner(self.retry_after.max(now + Duration::from_millis(50)));
            }
            let timeout = soonest.map(|t| t.saturating_duration_since(now).as_millis().min(u128::from(u32::MAX)) as u32);
            let mut fds = vec![self.shared.wake.fd()];
            if let Some(c) = &self.conn {
                fds.push(c.fd());
            }
            let mut ready = Vec::new();
            wait(&fds, timeout, &mut ready);
            if ready.first() == Some(&true) {
                self.shared.wake.drain();
            }
            if self.conn.is_some() {
                let msgs = self.conn.as_mut().map(Connection::dispatch).unwrap_or_default();
                for m in msgs {
                    self.on_message(m);
                }
                if self.conn.as_ref().is_some_and(|c| !c.connected()) {
                    self.lost(GONE);
                }
            }
            // calls that got no answer in time
            let now = Instant::now();
            let late: Vec<u32> = self.pending.iter().filter(|(_, p)| p.due <= now).map(|(s, _)| *s).collect();
            for serial in late {
                if let Some(p) = self.pending.remove(&serial) {
                    (p.reply)(&mut self, &error_reply("org.freedesktop.DBus.Error.NoReply"));
                }
            }
            let mut due = Vec::new();
            let mut i = 0;
            while i < self.deadlines.len() {
                if self.deadlines[i].due <= now {
                    due.push(self.deadlines.remove(i));
                } else {
                    i += 1;
                }
            }
            for d in due {
                (d.f)(&mut self);
            }
        }
    }

    // ---- calls ----

    /// Sends `m`; `reply` with its answer, or a NoReply error after `timeout_ms`, or a
    /// Disconnected one now when it could not be sent. Dropped with the connection.
    fn call(&mut self, m: Message, timeout_ms: u64, reply: impl FnOnce(&mut Bus, &Message) + 'static) {
        let serial = self.conn.as_mut().map_or(0, |c| c.send(m));
        if serial == 0 {
            reply(self, &error_reply("org.freedesktop.DBus.Error.Disconnected"));
            return;
        }
        self.pending.insert(serial, Pending { due: Instant::now() + Duration::from_millis(timeout_ms), reply: Box::new(reply) });
    }

    fn ignore_reply(&mut self, m: Message) {
        self.call(m, 5000, |_, _| {});
    }

    fn add_deadline(&mut self, ms: u64, f: impl FnOnce(&mut Bus) + 'static) -> u64 {
        let id = self.next_deadline;
        self.next_deadline += 1;
        self.deadlines.push(Deadline { id, due: Instant::now() + Duration::from_millis(ms), f: Box::new(f) });
        id
    }

    fn cancel_deadline(&mut self, id: u64) {
        if id != 0 {
            self.deadlines.retain(|d| d.id != id);
        }
    }

    fn on_message(&mut self, m: Message) {
        match m.kind {
            MsgKind::Return | MsgKind::Error => {
                if let Some(p) = self.pending.remove(&m.reply_serial) {
                    (p.reply)(self, &m);
                }
            }
            MsgKind::Signal => self.on_signal(&m),
            _ => {}
        }
    }

    // ---- the connection and the picture ----

    fn connect_bus(&mut self) {
        let mut addr = lock(&BUS_ADDRESS).clone();
        if addr.is_empty() {
            addr = std::env::var("RDIL_BT_BUS_ADDRESS").or_else(|_| std::env::var("DIL_BT_BUS_ADDRESS")).unwrap_or_default();
        }
        let conn = if addr.is_empty() { Connection::system() } else { Connection::open(&addr) };
        let Ok(mut conn) = conn else {
            self.retry_after = Instant::now() + Duration::from_secs(1);
            // no bus: the answer is Unsupported, and callers need not wait
            self.shared.populated.store(true, Ordering::Release);
            return;
        };
        // PropertiesChanged and ObjectManager come from org.bluez; NameOwnerChanged says it went
        conn.add_match("type='signal',sender='org.bluez',interface='org.freedesktop.DBus.ObjectManager'");
        conn.add_match("type='signal',sender='org.bluez',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'");
        conn.add_match("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.bluez'");
        self.conn = Some(conn);
        self.populate();
    }

    fn populate(&mut self) {
        self.objs.clear();
        self.call(Message::call(BLUEZ, "/", OBJ_MGR, "GetManagedObjects", Vec::new()), 5000, |b, r| {
            if !r.is_error()
                && let Some(all) = r.body.first()
            {
                for e in all.items() {
                    if let Value::Entry(k, v) = e
                        && let Some(path) = k.str()
                    {
                        b.on_added(path, v, false);
                    }
                }
            }
            b.publish();
            b.shared.populated.store(true, Ordering::Release);
        });
    }

    fn lost(&mut self, why: &str) {
        self.conn = None;
        self.pending.clear();
        self.retry_after = Instant::now() + Duration::from_millis(500);
        self.objs.clear();
        self.fail_all(why);
        self.publish();
    }

    /// Every scan and link ends, with `why`.
    fn fail_all(&mut self, why: &str) {
        let ids: Vec<u64> = std::mem::take(&mut self.scans).into_keys().collect();
        self.discovery_refs = 0;
        for id in ids {
            let why = why.to_string();
            self.post(move |cx| scan_stopped(cx, id, &why));
        }
        let gids: Vec<u64> = self.sessions.keys().copied().collect();
        for gid in gids {
            self.end_session(gid, why, true);
        }
    }

    fn adapter_path(&self) -> String {
        self.objs.iter().find(|(_, o)| o.ifaces.contains_key(ADAPTER)).map(|(p, _)| p.clone()).unwrap_or_default()
    }

    fn find_device(&self, address: &str) -> String {
        self.objs.iter().find(|(_, o)| prop(o, DEVICE, "Address").and_then(Value::str).is_some_and(|a| a.eq_ignore_ascii_case(address))).map(|(p, _)| p.clone()).unwrap_or_default()
    }

    /// The characteristic's path on the session's device, and its service's.
    fn find_char(&self, dev_path: &str, svc: &str, chr: &str) -> Option<(String, String)> {
        let (su, cu) = (uuid(svc), uuid(chr));
        for (path, o) in &self.objs {
            let (Some(u), Some(sp)) = (prop(o, CHAR, "UUID").and_then(Value::str), prop(o, CHAR, "Service").and_then(Value::str)) else { continue };
            if uuid(u) != cu {
                continue;
            }
            let Some(so) = self.objs.get(sp) else { continue };
            if uuid(str_of(prop(so, SERVICE, "UUID"))) == su && str_of(prop(so, SERVICE, "Device")) == dev_path {
                return Some((path.clone(), sp.to_string()));
            }
        }
        None
    }

    fn device_mtu(&self, dev_path: &str) -> i32 {
        let mut mtu = 23;
        for o in self.objs.values() {
            let (Some(sp), Some(m)) = (prop(o, CHAR, "Service").and_then(Value::str), prop(o, CHAR, "MTU").and_then(Value::uint)) else { continue };
            if self.objs.get(sp).is_some_and(|so| str_of(prop(so, SERVICE, "Device")) == dev_path) {
                mtu = mtu.max(m as i32);
            }
        }
        mtu
    }

    /// The picture the frame thread reads: the adapter's power, and the paired devices.
    fn publish(&mut self) {
        let ap = self.adapter_path();
        let p = if self.conn.is_some() && !ap.is_empty() {
            if is_true(self.objs.get(&ap).and_then(|o| prop(o, ADAPTER, "Powered"))) { Power::On } else { Power::Off }
        } else {
            Power::Unsupported
        };
        let mut paired = Vec::new();
        for o in self.objs.values() {
            if !is_true(prop(o, DEVICE, "Paired")) {
                continue;
            }
            // BlueZ gives every device an AddressType ("public" for BR/EDR too), so that
            // alone made every classic device Dual. What only LE has: a random address, an
            // Appearance, advertising flags or data.
            let le = str_of(prop(o, DEVICE, "AddressType")) == "random" || prop(o, DEVICE, "Appearance").is_some() || prop(o, DEVICE, "AdvertisingFlags").is_some() || prop(o, DEVICE, "AdvertisingData").is_some();
            let classic = prop(o, DEVICE, "Class").is_some();
            let kind = match (le, classic) {
                (true, true) => Kind::Dual,
                (true, false) => Kind::Le,
                (false, true) => Kind::Classic,
                _ => Kind::Unknown,
            };
            paired.push(Device { address: str_of(prop(o, DEVICE, "Address")).into(), name: str_of(prop(o, DEVICE, "Name")).into(), kind, rssi: 0 });
        }
        *lock(&self.shared.paired) = paired;
        self.shared.power.store(power_code(p), Ordering::Release);
        if p != self.last_power {
            self.last_power = p;
            if !self.shared.post(move |cx| crate::announce(cx, p)) {
                self.shared.missed_power.store(true, Ordering::Release);
            }
        }
    }

    // ---- signals ----

    fn on_signal(&mut self, m: &Message) {
        let body = &m.body;
        match (m.interface.as_str(), m.member.as_str()) {
            (OBJ_MGR, "InterfacesAdded") if body.len() >= 2 => {
                if let Some(path) = body[0].str() {
                    self.on_added(path, &body[1], true);
                }
            }
            (OBJ_MGR, "InterfacesRemoved") if body.len() >= 2 => {
                if let Some(path) = body[0].str() {
                    self.on_removed(path, &body[1]);
                }
            }
            (PROPS, "PropertiesChanged") if body.len() >= 2 => {
                if let Some(iface) = body[0].str() {
                    self.on_properties_changed(&m.path, iface, &body[1]);
                }
            }
            (DAEMON, "NameOwnerChanged") if body.len() >= 3 => {
                if str_of(Some(&body[2])).is_empty() {
                    self.objs.clear();
                    self.fail_all(GONE);
                    self.publish();
                } else {
                    self.populate();
                }
            }
            _ => {}
        }
    }

    /// `publish_now`: the adapter's power and the paired devices are worked out again when
    /// the object is one of those; populate() says no for each of the objects it is handed
    /// and publishes once after them (walking every object each time was quadratic in what
    /// BlueZ holds).
    fn on_added(&mut self, path: &str, ifaces: &Value, publish_now: bool) {
        let mut keys = BTreeSet::new();
        let (mut device, mut adapter) = (false, false);
        {
            let o = self.objs.entry(path.to_string()).or_default();
            for e in ifaces.items() {
                if let Value::Entry(k, v) = e
                    && let Some(name) = k.str()
                {
                    let mut fresh = Props::new();
                    read_props(v, &mut fresh);
                    let p = o.ifaces.entry(name.to_string()).or_default();
                    for (k, v) in fresh {
                        keys.insert(k.clone());
                        p.insert(k, v);
                    }
                    device |= name == DEVICE;
                    adapter |= name == ADAPTER;
                }
            }
        }
        if device {
            self.maybe_advert(path, &keys);
        }
        let o = &self.objs[path];
        let paired = device && is_true(prop(o, DEVICE, "Paired"));
        let service_of = prop(o, SERVICE, "Device").and_then(Value::str).map(str::to_string);
        if publish_now && (adapter || paired) {
            self.publish();
        }
        // a link waiting for its services
        if let Some(dev) = service_of {
            self.check_session_state(&dev);
        }
    }

    fn on_removed(&mut self, path: &str, names: &Value) {
        let Some(o) = self.objs.get_mut(path) else { return };
        let device_gone = names.items().iter().any(|n| n.str() == Some(DEVICE));
        for n in names.items() {
            if let Some(n) = n.str() {
                o.ifaces.remove(n);
            }
        }
        if o.ifaces.is_empty() {
            self.objs.remove(path);
        }
        if device_gone {
            let gids: Vec<u64> = self.sessions.values().filter(|s| s.dev_path == path).map(|s| s.gid).collect();
            for gid in gids {
                self.end_session(gid, "device removed", true);
            }
        }
        self.publish();
    }

    fn on_properties_changed(&mut self, path: &str, iface: &str, changed: &Value) {
        let mut fresh = Props::new();
        read_props(changed, &mut fresh);
        let keys: BTreeSet<String> = fresh.keys().cloned().collect();
        {
            let Some(o) = self.objs.get_mut(path) else { return };
            let p = o.ifaces.entry(iface.to_string()).or_default();
            for (k, v) in &fresh {
                p.insert(k.clone(), v.clone());
            }
        }
        if iface == ADAPTER {
            self.publish();
        } else if iface == DEVICE {
            self.maybe_advert(path, &keys);
            if keys.contains("Paired") || keys.contains("Name") {
                self.publish();
            }
            self.check_session_state(path);
        } else if iface == CHAR && keys.contains("Value") {
            // a notification, for the link that subscribed -- unless a read of ours made the
            // value move
            let o = &self.objs[path];
            let (Some(sp), Some(cu)) = (prop(o, CHAR, "Service").and_then(Value::str), prop(o, CHAR, "UUID").and_then(Value::str)) else { return };
            let Some(so) = self.objs.get(sp) else { return };
            let (Some(dev), Some(su)) = (prop(so, SERVICE, "Device").and_then(Value::str), prop(so, SERVICE, "UUID").and_then(Value::str)) else { return };
            let (svc, chr) = (uuid(su), uuid(cu));
            let value = fresh.get("Value").map(bytes_of).unwrap_or_default();
            for s in self.sessions.values() {
                if s.dev_path == dev && s.subscribed.contains(path) && s.reading != path {
                    let (gid, svc, chr, value) = (s.gid, svc.clone(), chr.clone(), value.clone());
                    self.shared.post(move |cx| notified(cx, gid, &svc, &chr, &value));
                }
            }
        }
    }

    // ---- scanning ----

    fn maybe_advert(&mut self, path: &str, keys: &BTreeSet<String>) {
        if self.scans.is_empty() {
            return;
        }
        let heard = ["RSSI", "ManufacturerData", "ServiceData", "UUIDs", "Name"].iter().any(|k| keys.contains(*k));
        let Some(o) = self.objs.get(path) else { return };
        let Some(rssi) = prop(o, DEVICE, "RSSI").and_then(Value::sint) else { return };
        if !heard {
            return;
        }
        let mut a = Advert { address: str_of(prop(o, DEVICE, "Address")).into(), name: str_of(prop(o, DEVICE, "Name")).into(), rssi: rssi as i32, ..Advert::default() };
        if let Some(u) = prop(o, DEVICE, "UUIDs") {
            a.services = u.items().iter().filter_map(Value::str).map(uuid).collect();
        }
        if let Some(Value::Entry(k, v)) = prop(o, DEVICE, "ManufacturerData").and_then(|m| m.items().first())
            && let Some(id) = k.uint()
        {
            a.manufacturer_id = id as i32;
            a.manufacturer_data = bytes_of(v);
        }
        for (&id, sub) in &self.scans {
            if !sub.services.is_empty() && !sub.services.iter().any(|w| a.services.contains(w)) {
                continue;
            }
            // nothing new from this address: no frame for it
            let mut one = a.clone();
            if !sub.filter.pass(&mut one) {
                continue;
            }
            self.shared.post(move |cx| scan_heard(cx, id, &one));
        }
    }

    fn start_scan(&mut self, id: u64, sub: ScanSub) {
        let fail = |b: &Bus, why: &'static str| b.post(move |cx| scan_stopped(cx, id, why));
        if self.conn.is_none() {
            return fail(self, "bluetooth service unavailable");
        }
        let ap = self.adapter_path();
        if ap.is_empty() {
            return fail(self, "no bluetooth adapter");
        }
        if !is_true(self.objs.get(&ap).and_then(|o| prop(o, ADAPTER, "Powered"))) {
            return fail(self, "bluetooth is off");
        }
        self.scans.insert(id, sub);
        self.discovery_refs += 1;
        if self.discovery_refs > 1 {
            return;
        }
        let filter = Value::dict(vec![("Transport", Value::Str("le".into())), ("DuplicateData", Value::Bool(true))]);
        // a filter BlueZ refuses is not fatal
        self.call(Message::call(BLUEZ, &ap, ADAPTER, "SetDiscoveryFilter", vec![filter]), 5000, move |b, _| {
            b.call(Message::call(BLUEZ, &ap, ADAPTER, "StartDiscovery", Vec::new()), 5000, |b, r| {
                if !r.is_error() || r.error_name == "org.bluez.Error.InProgress" {
                    return;
                }
                // every scan open now shares this one discovery, those that joined while it
                // was being started too: all of them have stopped
                let why = error_text_of(r);
                let ids: Vec<u64> = std::mem::take(&mut b.scans).into_keys().collect();
                b.discovery_refs = 0;
                for id in ids {
                    let why = why.clone();
                    b.post(move |cx| scan_stopped(cx, id, &why));
                }
            });
        });
    }

    fn stop_scan(&mut self, id: u64) {
        if self.scans.remove(&id).is_none() {
            return;
        }
        self.discovery_refs -= 1;
        if self.discovery_refs > 0 || self.conn.is_none() {
            return;
        }
        self.discovery_refs = 0;
        let ap = self.adapter_path();
        if !ap.is_empty() {
            self.ignore_reply(Message::call(BLUEZ, &ap, ADAPTER, "StopDiscovery", Vec::new()));
        }
    }

    fn set_powered(&mut self, on: bool) {
        let ap = self.adapter_path();
        if ap.is_empty() || self.conn.is_none() {
            return;
        }
        self.ignore_reply(Message::call(BLUEZ, &ap, PROPS, "Set", vec![Value::Str(ADAPTER.into()), Value::Str("Powered".into()), Value::variant(Value::Bool(on))]));
    }

    // ---- links ----

    fn end_session(&mut self, gid: u64, why: &str, tell: bool) {
        let Some(s) = self.sessions.remove(&gid) else { return };
        self.cancel_deadline(s.deadline);
        // whatever was waiting fails; the operation in flight too
        let dids: Vec<u64> = s.inflight.filter(|_| s.busy).into_iter().chain(s.ops.iter().map(|o| o.did)).collect();
        for did in dids {
            self.post(move |cx| complete(cx, gid, did, &Outcome::failed(DISCONNECTED)));
        }
        if tell {
            let why = why.to_string();
            self.post(move |cx| closed_by_device(cx, gid, &why));
        }
    }

    /// Ends the link, and asks BlueZ to drop the device -- also while a Connect is still
    /// out, which Disconnect cancels: left alone, it could come up later with no link to
    /// own it. `tell` reports `why` to the handle (a timeout does; the app's close() not).
    fn request_disconnect(&mut self, gid: u64, why: &str, tell: bool) {
        let Some(s) = self.sessions.get_mut(&gid) else { return };
        s.subscribed.clear();
        if !s.dev_path.is_empty() && (s.connected || s.connecting) && self.conn.is_some() {
            let dev = s.dev_path.clone();
            self.ignore_reply(Message::call(BLUEZ, &dev, DEVICE, "Disconnect", Vec::new()));
        }
        self.end_session(gid, why, tell);
    }

    /// Device1.Connect, again after a failure while there are retries left.
    fn connect_attempt(&mut self, gid: u64) {
        let Some(s) = self.sessions.get(&gid) else { return };
        let (dev, ms) = (s.dev_path.clone(), connect_timeout(&s.opt));
        self.call(Message::call(BLUEZ, &dev, DEVICE, "Connect", Vec::new()), ms, move |b, r| {
            let Some(s) = b.sessions.get_mut(&gid) else { return };
            if r.is_error() {
                let retry = s.retries_left > 0;
                s.retries_left -= 1;
                if retry && r.error_name != "org.freedesktop.DBus.Error.Disconnected" {
                    return b.connect_attempt(gid);
                }
                let d = std::mem::take(&mut s.deadline);
                b.cancel_deadline(d);
                return b.end_session(gid, &error_text_of(r), true);
            }
            s.connected = true;
            let dev = s.dev_path.clone();
            b.check_session_state(&dev);
        });
    }

    fn begin_connect(&mut self, mut s: Session) {
        let gid = s.gid;
        if self.conn.is_none() || self.adapter_path().is_empty() {
            let why = if self.conn.is_none() { "bluetooth service unavailable" } else { "no bluetooth adapter" };
            self.sessions.insert(gid, s);
            return self.end_session(gid, why, true);
        }
        let ap = self.adapter_path();
        s.dev_path = self.find_device(&s.address);
        let ms = connect_timeout(&s.opt);
        s.deadline = self.add_deadline(ms, move |b| {
            let Some(s) = b.sessions.get_mut(&gid) else { return };
            s.deadline = 0;
            if !s.ready {
                // one call: a request_disconnect() and then an end_session() ended the
                // session quietly first, and "timed out" never reached the handle
                b.request_disconnect(gid, "timed out", true);
            }
        });
        let (dev, address) = (s.dev_path.clone(), s.address.clone());
        self.sessions.insert(gid, s);
        if dev.is_empty() {
            // BlueZ has not seen it: Adapter1.ConnectDevice (BlueZ run with --experimental)
            // makes it and connects
            let args = Value::dict(vec![("Address", Value::Str(address.clone()))]);
            self.call(Message::call(BLUEZ, &ap, ADAPTER, "ConnectDevice", vec![args]), ms, move |b, r| {
                if !b.sessions.contains_key(&gid) {
                    return;
                }
                if r.is_error() {
                    let d = b.sessions.get_mut(&gid).map(|s| std::mem::take(&mut s.deadline)).unwrap_or(0);
                    b.cancel_deadline(d);
                    return b.end_session(gid, &format!("unknown device {address} (scan for it first)"), true);
                }
                let path = r.body.first().and_then(Value::str).map(str::to_string).unwrap_or_else(|| b.find_device(&address));
                if let Some(s) = b.sessions.get_mut(&gid) {
                    s.dev_path = path.clone();
                    s.connected = true;
                }
                b.check_session_state(&path);
            });
            return;
        }
        // the device may already be up (another program connected it)
        let up = is_true(self.objs.get(&dev).and_then(|o| prop(o, DEVICE, "Connected")));
        if let Some(s) = self.sessions.get_mut(&gid) {
            s.connecting = true;
            s.connected = up;
        }
        if up {
            self.check_session_state(&dev);
        } else {
            self.connect_attempt(gid);
        }
    }

    /// A device property moved (or a GATT object arrived): what a link waiting on it does next.
    fn check_session_state(&mut self, dev_path: &str) {
        let gids: Vec<u64> = self.sessions.values().filter(|s| s.dev_path == dev_path).map(|s| s.gid).collect();
        let o = self.objs.get(dev_path);
        let c = o.and_then(|o| prop(o, DEVICE, "Connected"));
        let connected = is_true(c);
        let have_c = c.is_some();
        let resolved = is_true(o.and_then(|o| prop(o, DEVICE, "ServicesResolved")));
        for gid in gids {
            let Some(s) = self.sessions.get_mut(&gid) else { continue };
            if !connected && (s.ready || (s.connected && s.connecting && have_c)) {
                // lost: while up, or while waiting for its services after Connect said yes
                let d = std::mem::take(&mut s.deadline);
                self.cancel_deadline(d);
                self.end_session(gid, DISCONNECTED, true);
                continue;
            }
            if connected && resolved && !s.ready {
                self.finish_ready(gid);
            }
        }
    }

    fn finish_ready(&mut self, gid: u64) {
        let Some(s) = self.sessions.get_mut(&gid) else { return };
        s.ready = true;
        s.connecting = false;
        let d = std::mem::take(&mut s.deadline);
        let dev = s.dev_path.clone();
        self.cancel_deadline(d);
        let mut services = Vec::new();
        for (path, o) in &self.objs {
            let (Some(sd), Some(su)) = (prop(o, SERVICE, "Device").and_then(Value::str), prop(o, SERVICE, "UUID").and_then(Value::str)) else { continue };
            if sd != dev {
                continue;
            }
            let characteristics = self
                .objs
                .values()
                .filter(|c| prop(c, CHAR, "Service").and_then(Value::str) == Some(path.as_str()))
                .filter_map(|c| prop(c, CHAR, "UUID").and_then(Value::str).map(|u| Characteristic { uuid: uuid(u), properties: properties_of(prop(c, CHAR, "Flags")) }))
                .collect();
            services.push(Service { uuid: uuid(su), characteristics });
        }
        let mtu = self.device_mtu(&dev);
        self.post(move |cx| became_ready(cx, gid, services, mtu));
        self.pump(gid);
    }

    fn submit(&mut self, gid: u64, op: Op) {
        let Some(s) = self.sessions.get_mut(&gid) else {
            let did = op.did;
            return self.post(move |cx| complete(cx, gid, did, &Outcome::failed(DISCONNECTED)));
        };
        s.ops.push_back(op);
        self.pump(gid);
    }

    fn pump(&mut self, gid: u64) {
        let Some(s) = self.sessions.get_mut(&gid) else { return };
        if s.busy || !s.ready {
            return;
        }
        let Some(op) = s.ops.pop_front() else { return };
        s.busy = true;
        s.inflight = Some(op.did);
        self.run_op(gid, op);
    }

    fn op_done(&mut self, gid: u64, did: u64, r: Outcome) {
        // the link ended first: end_session() answered it already
        let Some(s) = self.sessions.get_mut(&gid) else { return };
        s.inflight = None;
        s.busy = false;
        s.reading.clear();
        self.post(move |cx| complete(cx, gid, did, &r));
        self.pump(gid);
    }

    fn run_op(&mut self, gid: u64, op: Op) {
        let did = op.did;
        let fail = |b: &mut Bus, why: &str| b.op_done(gid, did, Outcome::failed(why));
        if self.conn.is_none() {
            return fail(self, DISCONNECTED);
        }
        let Some(s) = self.sessions.get(&gid) else { return };
        let (dev, timeout) = (s.dev_path.clone(), op_timeout(&s.opt));
        match op.kind {
            OpKind::Mtu => {
                let number = self.device_mtu(&dev);
                return self.op_done(gid, did, Outcome { ok: true, number, ..Default::default() });
            }
            OpKind::Rssi => {
                return match self.objs.get(&dev).and_then(|o| prop(o, DEVICE, "RSSI")).and_then(Value::sint) {
                    Some(v) => self.op_done(gid, did, Outcome { ok: true, number: v as i32, ..Default::default() }),
                    None => fail(self, "rssi not available"),
                };
            }
            _ => {}
        }
        let Some((cp, _)) = self.find_char(&dev, &op.svc, &op.chr) else {
            return fail(self, "no such characteristic");
        };
        let flags = properties_of(self.objs.get(&cp).and_then(|o| prop(o, CHAR, "Flags")));
        let answer = move |b: &mut Bus, r: &Message, value: bool| {
            let out = if r.is_error() { Outcome::failed(&error_text_of(r)) } else { Outcome { ok: true, value: if value { r.body.first().map(bytes_of).unwrap_or_default() } else { Vec::new() }, ..Default::default() } };
            b.op_done(gid, did, out);
        };
        match op.kind {
            OpKind::Read => {
                if let Some(s) = self.sessions.get_mut(&gid) {
                    s.reading = cp.clone();
                }
                self.call(Message::call(BLUEZ, &cp, CHAR, "ReadValue", vec![Value::dict(Vec::new())]), timeout, move |b, r| answer(b, r, true));
            }
            OpKind::Write(v, kind) => {
                let with_response = kind == WriteType::WithResponse || (kind == WriteType::Default && flags & crate::WRITE != 0);
                let opts = Value::dict(vec![("type", Value::Str(if with_response { "request" } else { "command" }.into()))]);
                self.call(Message::call(BLUEZ, &cp, CHAR, "WriteValue", vec![Value::Bytes(v), opts]), timeout, move |b, r| answer(b, r, false));
            }
            OpKind::Subscribe(on) => {
                let path = cp.clone();
                self.call(Message::call(BLUEZ, &cp, CHAR, if on { "StartNotify" } else { "StopNotify" }, Vec::new()), timeout, move |b, r| {
                    let refused = r.is_error() && !(on && r.error_name == "org.bluez.Error.InProgress");
                    if let Some(s) = b.sessions.get_mut(&gid) {
                        // A StartNotify BlueZ refused gives back the path taken early below, or
                        // its Value changes (a read's, another program's notify) kept arriving
                        // as notifications of a subscription that failed.
                        if refused {
                            if on {
                                s.subscribed.remove(&path);
                            }
                        } else if on {
                            s.subscribed.insert(path);
                        } else {
                            s.subscribed.remove(&path);
                        }
                    }
                    let out = if refused { Outcome::failed(&error_text_of(r)) } else { Outcome { ok: true, ..Default::default() } };
                    b.op_done(gid, did, out);
                });
                if on && let Some(s) = self.sessions.get_mut(&gid) {
                    // a value that races the reply is still a notification
                    s.subscribed.insert(cp);
                }
            }
            OpKind::Mtu | OpKind::Rssi => {}
        }
    }
}
