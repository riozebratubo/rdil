//! The Mac (DIL's dil_bt_apple.mm): a CoreBluetooth LE
//! central behind the same API, with `Link` unchanged. Classic (discovery, RFCOMM,
//! paired()) stays unsupported, as DIL's.
//!
//! Layers. Everything CoreBluetooth is behind [`Central`] (one call per CoreBluetooth call,
//! one [`Event`] per delegate callback, GATT objects by integer handles; rdil-sys
//! macos/corebluetooth.rs is the real one). The logic -- scans shared by count, one link's
//! connect / discover / operation queue / timeouts, a value routed to a read or a
//! notification -- is the hub's, which only ever talks to a Central. Tests put a fake one
//! in with [`set_platform`] (tests/apple_fake.rs, DIL's apple_bt_test).
//!
//! Threads. One CBCentralManager on a private serial dispatch queue, so every delegate
//! callback runs there; the hub and the Central live on it and nowhere else. The frame
//! thread's calls become closures run on the queue; everything the queue learns is posted
//! to the frame thread, where the handlers live in registries by number (bluez.rs's shape):
//! no handler runs after its scan's stop() or its link's close().
//!
//! Mapping (DIL's):
//! - power(): CBCentralManager.state: on, off, resetting -> TurningOn, unsupported,
//!   unauthorized -> Off (has_access() false), unknown (the TCC prompt is up) -> Off. The
//!   first call waits up to a second for the manager's first state. request_power_on() is
//!   false: a Mac app cannot ask.
//! - has_access(): CBManager.authorization == AllowedAlways; request_access() makes the
//!   manager (which is what prompts) and answers once its state settles.
//! - a scan: one CoreBluetooth scan (duplicates allowed) for every Scan and every link
//!   hunting for its device; the services filter goes to CoreBluetooth when every live scan
//!   has one, and is applied per scan here.
//! - connect: retrievePeripheralsWithIdentifiers: (or one a scan returned), connect,
//!   discover services and their characteristics, inside the connect timeout; an identifier
//!   this host does not know is looked for with a scan until heard or timed out. A connect
//!   to a device right after a close waits for that cancel's answer (or 1.5 s).
//! - a write without response waits for room (peripheralIsReadyToSendWriteWithoutResponse)
//!   and fails, rather than being cut short, when longer than the largest the link takes.
//! - mtu / request_mtu: what CoreBluetooth negotiated (maximumWriteValueLength + 3).
//!
//! Addresses. CoreBluetooth never shows a MAC address: a peripheral is
//! known by an identifier this Mac made up for it ("6F1A...", upper-case). A MAC address
//! saved elsewhere matches nothing: connect fails with "unknown device ..." and the app
//! finds the device again by scanning.
//!
//! The usage string. Without NSBluetoothAlwaysUsageDescription in the Info.plist TCC ends an
//! app that touches CoreBluetooth: then no manager is ever made, power() says Unsupported,
//! and every scan and connect fails saying what to add to MacManifest.json.

use crate::filter::AdvertFilter;
use crate::{AccessDone, Advert, Characteristic, Device, Done, Gatt, GattEvents, GattOptions, INDICATE, NOTIFY, NotifyFn, OnFound, OnStopped, Outcome, Power, Scan, ScanOptions, Service, State, WRITE, WriteType, uuid};
use rdil_core::PostHost;
use rdil_core::post::Poster;
use rdil_sys::macos::corebluetooth as cb;
pub use rdil_sys::macos::corebluetooth::{AdvertInfo, Event};
pub use rdil_sys::macos::queue::Queue;
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const TAG: &str = "dil.bt";
pub const NO_USAGE: &str = "bluetooth needs NSBluetoothAlwaysUsageDescription in the app's Info.plist: add \"usage\": {\"bluetooth\": \"<why this app uses Bluetooth>\"} to MacManifest.json";
pub const NO_PERMISSION: &str = "no permission (allow this app in System Settings > Privacy & Security > Bluetooth)";
const OFF: &str = "bluetooth is off";
const UNSUPPORTED: &str = "unsupported";
const DISCONNECTED: &str = "disconnected";

static NEXT: AtomicU64 = AtomicU64::new(1);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- the Central ----

/// CBManagerState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CentralState {
    Unknown,
    Resetting,
    Unsupported,
    Unauthorized,
    PoweredOff,
    PoweredOn,
}

impl CentralState {
    /// CBManagerState's number.
    pub fn code(self) -> i32 {
        match self {
            CentralState::Unknown => 0,
            CentralState::Resetting => 1,
            CentralState::Unsupported => 2,
            CentralState::Unauthorized => 3,
            CentralState::PoweredOff => 4,
            CentralState::PoweredOn => 5,
        }
    }
    fn of(c: i32) -> CentralState {
        match c {
            1 => CentralState::Resetting,
            2 => CentralState::Unsupported,
            3 => CentralState::Unauthorized,
            4 => CentralState::PoweredOff,
            5 => CentralState::PoweredOn,
            _ => CentralState::Unknown,
        }
    }
}

/// CBManagerAuthorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authorization {
    NotDetermined,
    Restricted,
    Denied,
    Allowed,
}

/// What a Central reports through: each event runs on the hub's queue, after the call
/// that caused it.
#[derive(Clone, Copy, Debug)]
pub struct Sink(Queue);

impl Sink {
    pub fn emit(&self, e: Event) {
        self.0.run(move || with_hub(|h| h.on_event(e)));
    }
}

/// One CBCentralManager (DIL's apple::Central). Every call is made on the hub's queue;
/// service and characteristic UUIDs given to it are the full form.
pub trait Central: Send {
    /// Makes the manager; an Event::State follows (at least once).
    fn start(&mut self, sink: Sink);
    /// Starts or retargets the scan: empty for every advert.
    fn scan(&mut self, services: &[String]);
    fn stop_scan(&mut self);
    /// Whether this host knows the peripheral, and its name.
    fn retrieve(&mut self, id: &str) -> Option<String>;
    fn connect(&mut self, id: &str);
    fn cancel(&mut self, id: &str);
    fn discover_services(&mut self, id: &str);
    fn discover_characteristics(&mut self, id: &str, service: u64);
    fn read(&mut self, id: &str, chr: u64);
    fn write(&mut self, id: &str, chr: u64, value: &[u8], with_response: bool);
    fn can_write_without_response(&mut self, id: &str) -> bool;
    fn max_write(&mut self, id: &str, with_response: bool) -> i32;
    fn set_notify(&mut self, id: &str, chr: u64, on: bool);
    fn read_rssi(&mut self, id: &str);
}

/// CoreBluetooth's (rdil-sys).
struct CbCentral;

fn cb_sink(e: Event) {
    Sink(queue()).emit(e);
}

/// The full form -> what CBUUID takes (the base UUID's 16- and 32-bit forms shortened).
fn cb_uuid(s: &str) -> String {
    let s = uuid(s);
    const BASE: &str = "-0000-1000-8000-00805f9b34fb";
    if s.len() == 36 && &s[8..] == BASE {
        return if s.starts_with("0000") { s[4..8].to_string() } else { s[..8].to_string() };
    }
    s
}

impl Central for CbCentral {
    fn start(&mut self, sink: Sink) {
        if !cb::start(queue(), cb_sink) {
            sink.emit(Event::State(CentralState::Unsupported.code()));
        }
    }
    fn scan(&mut self, services: &[String]) {
        cb::scan(&services.iter().map(|s| cb_uuid(s)).collect::<Vec<_>>());
    }
    fn stop_scan(&mut self) {
        cb::stop_scan();
    }
    fn retrieve(&mut self, id: &str) -> Option<String> {
        cb::retrieve(id)
    }
    fn connect(&mut self, id: &str) {
        cb::connect(id);
    }
    fn cancel(&mut self, id: &str) {
        cb::cancel(id);
    }
    fn discover_services(&mut self, id: &str) {
        cb::discover_services(id);
    }
    fn discover_characteristics(&mut self, id: &str, service: u64) {
        cb::discover_characteristics(id, service);
    }
    fn read(&mut self, id: &str, chr: u64) {
        cb::read(id, chr);
    }
    fn write(&mut self, id: &str, chr: u64, value: &[u8], with_response: bool) {
        cb::write(id, chr, value, with_response);
    }
    fn can_write_without_response(&mut self, id: &str) -> bool {
        cb::can_write_without_response(id)
    }
    fn max_write(&mut self, id: &str, with_response: bool) -> i32 {
        cb::max_write(id, with_response)
    }
    fn set_notify(&mut self, id: &str, chr: u64, on: bool) {
        cb::set_notify(id, chr, on);
    }
    fn read_rssi(&mut self, id: &str) {
        cb::read_rssi(id);
    }
}

impl Drop for CbCentral {
    fn drop(&mut self) {
        cb::shutdown();
    }
}

/// What the hub asks of the system; None is CoreBluetooth's own answer (DIL's Platform).
#[derive(Clone, Default)]
pub struct Platform {
    pub usage_present: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    pub authorization: Option<Arc<dyn Fn() -> Authorization + Send + Sync>>,
    pub make_central: Option<Arc<dyn Fn(Queue) -> Box<dyn Central> + Send + Sync>>,
}

/// The hub's queue, made once for the process.
pub fn queue() -> Queue {
    static Q: OnceLock<Queue> = OnceLock::new();
    *Q.get_or_init(|| Queue::new(c"rdil.bt.corebluetooth"))
}

// ---- what the frame thread and the queue share ----

struct Front {
    platform: Platform,
    started: bool,
    settled: bool,
    usage_ok: bool,
    last_power: Power,
    last_state: CentralState,
    /// request_access() calls waiting for the state to settle (their Done, by number)
    access_waiters: Vec<u64>,
    poster: Option<Poster<Cx>>,
    /// a power change with no poster to tell it through
    missed_power: bool,
}

static FRONT: LazyLock<Mutex<Front>> = LazyLock::new(|| Mutex::new(Front { platform: Platform::default(), started: false, settled: false, usage_ok: true, last_power: Power::Unsupported, last_state: CentralState::Unknown, access_waiters: Vec::new(), poster: None, missed_power: false }));
static SETTLED: Condvar = Condvar::new();
static POWER: AtomicU8 = AtomicU8::new(0);

fn power_code(p: Power) -> u8 {
    match p {
        Power::Unsupported => 0,
        Power::Off => 1,
        Power::TurningOn => 2,
        Power::On => 3,
        Power::TurningOff => 4,
    }
}

fn power_of_code(c: u8) -> Power {
    match c {
        1 => Power::Off,
        2 => Power::TurningOn,
        3 => Power::On,
        4 => Power::TurningOff,
        _ => Power::Unsupported,
    }
}

fn power_of(s: CentralState) -> Power {
    match s {
        CentralState::PoweredOn => Power::On,
        CentralState::Resetting => Power::TurningOn,
        CentralState::Unsupported => Power::Unsupported,
        CentralState::PoweredOff | CentralState::Unauthorized | CentralState::Unknown => Power::Off,
    }
}

/// Why nothing can start in this state; "" when it can (On) or may soon (Unknown, Resetting).
fn state_error(s: CentralState) -> &'static str {
    match s {
        CentralState::PoweredOff => OFF,
        CentralState::Unauthorized => NO_PERMISSION,
        CentralState::Unsupported => UNSUPPORTED,
        _ => "",
    }
}

/// To the frame thread; false when there is no frame thread to tell yet.
fn post(f: impl FnOnce(&mut Cx) + Send + 'static) -> bool {
    let p = lock(&FRONT).poster.clone();
    match p {
        Some(p) => {
            p.post(f);
            true
        }
        None => false,
    }
}

fn keep_poster(cx: &mut Cx) {
    lock(&FRONT).poster = Some(PostHost::posted(cx).poster());
}

fn authorization() -> Authorization {
    let f = lock(&FRONT).platform.authorization.clone();
    match f {
        Some(f) => f(),
        None => match cb::authorization() {
            3 => Authorization::Allowed,
            2 => Authorization::Denied,
            1 => Authorization::Restricted,
            _ => Authorization::NotDetermined,
        },
    }
}

/// Starts the Central once, and waits (up to a second) for its first state. Only the first
/// call waits: while the TCC prompt is up the state stays Unknown.
fn ensure() {
    let mut f = lock(&FRONT);
    if f.started {
        return;
    }
    f.started = true;
    f.settled = false;
    f.usage_ok = match &f.platform.usage_present {
        Some(u) => u(),
        None => cb::usage_present(),
    };
    if !f.usage_ok {
        // never make a CBCentralManager: TCC would end the process
        rdil_core::log::error(TAG, NO_USAGE);
        f.settled = true;
        f.last_power = Power::Unsupported;
        POWER.store(power_code(Power::Unsupported), Ordering::Release);
        return;
    }
    let make = f.platform.make_central.clone();
    let q = queue();
    q.run(move || {
        with_hub(|h| {
            let mut c: Box<dyn Central> = match &make {
                Some(m) => m(q),
                None => Box::new(CbCentral),
            };
            c.start(Sink(q));
            h.central = Some(c);
        });
    });
    let _ = SETTLED.wait_timeout_while(f, Duration::from_millis(1000), |f| !f.settled);
}

fn usage_ok() -> bool {
    ensure();
    lock(&FRONT).usage_ok
}

// ---- the frame thread's side ----

struct ScanSide {
    scan: Weak<CbScan>,
    on_found: Option<OnFound>,
    on_stopped: Option<OnStopped>,
}

struct GattSide {
    gatt: Weak<CbGatt>,
    on_ready: Option<Box<dyn FnMut(&mut Cx)>>,
    on_notify: Option<Box<NotifyFn>>,
    on_closed: Option<Box<dyn FnMut(&mut Cx, &str)>>,
    dones: HashMap<u64, Done>,
}

thread_local! {
    static SCANS: RefCell<HashMap<u64, ScanSide>> = RefCell::new(HashMap::new());
    static GATTS: RefCell<HashMap<u64, GattSide>> = RefCell::new(HashMap::new());
    static ACCESS: RefCell<HashMap<u64, AccessDone>> = RefCell::new(HashMap::new());
}

struct CbScan {
    id: u64,
    live: Cell<bool>,
}

impl Scan for CbScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        SCANS.with(|m| m.borrow_mut().remove(&self.id));
        if !self.live.replace(false) {
            return;
        }
        let id = self.id;
        queue().run(move || with_hub(|h| h.stop_scan(id)));
    }
}

impl Drop for CbScan {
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

fn answer_access(cx: &mut Cx, id: u64, granted: bool) {
    let d = ACCESS.with(|m| m.borrow_mut().remove(&id));
    if let Some(d) = d {
        d(cx, granted);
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

struct CbGatt {
    id: u64,
    address: String,
    state: Cell<State>,
    services: RefCell<Vec<Service>>,
    mtu: Cell<i32>,
    /// the link is over (the device's doing or the app's)
    closed: Cell<bool>,
}

impl CbGatt {
    fn queue(&self, cx: &mut Cx, kind: OpKind, svc: &str, chr: &str, done: Done) {
        let did = NEXT.fetch_add(1, Ordering::Relaxed);
        let have = GATTS.with(|m| m.borrow_mut().get_mut(&self.id).map(|g| g.dones.insert(did, done)).is_some());
        if !have {
            // closed by the app: nothing comes back
            return;
        }
        let gid = self.id;
        if self.closed.get() {
            // the device dropped the link: the call still gets its one answer
            rdil_core::timer::after(cx, 0.0, move |cx| complete(cx, gid, did, &Outcome::failed(DISCONNECTED)));
            return;
        }
        let op = Op { kind, svc: svc.into(), chr: chr.into(), did };
        queue().run(move || with_hub(|h| h.submit(gid, op)));
    }
}

/// An operation's answer, until the app's close().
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

impl Gatt for CbGatt {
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
    /// CoreBluetooth negotiates the ATT MTU itself and an app cannot ask: what it settled on.
    fn request_mtu(&self, cx: &mut Cx, _mtu: i32, done: Done) {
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
            queue().run(move || with_hub(|h| h.request_disconnect(gid)));
        }
    }
}

impl Drop for CbGatt {
    fn drop(&mut self) {
        self.close();
    }
}

// ---- the API ----

pub fn power() -> Power {
    ensure();
    power_of_code(POWER.load(Ordering::Acquire))
}

/// The listener itself is the facade's; here, a poster to tell it with, and a change it
/// could not tell before there was one.
pub fn watch_power(cx: &mut Cx, on: bool) {
    keep_poster(cx);
    let missed = on && std::mem::take(&mut lock(&FRONT).missed_power);
    if missed {
        let p = power_of_code(POWER.load(Ordering::Acquire));
        rdil_core::timer::after(cx, 0.0, move |cx| crate::announce(cx, p));
    }
}

/// There is no API for an app to switch a Mac's Bluetooth on.
pub fn request_power_on(_cx: &mut Cx) -> bool {
    false
}

/// No Android-style permission name: TCC's is the usage string's.
pub fn access_permissions() -> Vec<String> {
    Vec::new()
}

pub fn has_access() -> bool {
    usage_ok() && authorization() == Authorization::Allowed
}

pub fn request_access(cx: &mut Cx, done: AccessDone) {
    keep_poster(cx);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    ACCESS.with(|m| m.borrow_mut().insert(id, done));
    let answer_now = |cx: &mut Cx, granted: bool| rdil_core::timer::after(cx, 0.0, move |cx| answer_access(cx, id, granted));
    if !usage_ok() {
        answer_now(cx, false);
        return;
    }
    let a = authorization();
    if a != Authorization::NotDetermined {
        answer_now(cx, a == Authorization::Allowed);
        return;
    }
    // not asked yet: the manager (ensure() made it) is showing the prompt; the answer is its
    // next settled state
    {
        let mut f = lock(&FRONT);
        if !f.settled || f.last_state == CentralState::Resetting {
            f.access_waiters.push(id);
            return;
        }
    }
    answer_now(cx, authorization() == Authorization::Allowed);
}

pub fn scan_needs_location_on() -> bool {
    false
}

pub fn paired() -> Vec<Device> {
    Vec::new()
}

/// Classic discovery and RFCOMM: "unsupported", as DIL's (decision 16).
pub use crate::none::{connect_rfcomm, start_discovery};

pub fn start_scan(cx: &mut Cx, options: ScanOptions, on_found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    keep_poster(cx);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let s = Rc::new(CbScan { id, live: Cell::new(true) });
    SCANS.with(|m| m.borrow_mut().insert(id, ScanSide { scan: Rc::downgrade(&s), on_found: Some(on_found), on_stopped: Some(on_stopped) }));
    if !usage_ok() {
        rdil_core::timer::after(cx, 0.0, move |cx| scan_stopped(cx, id, NO_USAGE));
        return s;
    }
    let sub = ScanSub { services: options.services.iter().map(|u| uuid(u)).collect(), filter: AdvertFilter::new(options.every_advert) };
    queue().run(move || with_hub(|h| h.start_scan(id, sub)));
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
    let g = Rc::new(CbGatt { id, address: address.into(), state: Cell::new(State::Connecting), services: RefCell::new(Vec::new()), mtu: Cell::new(23), closed: Cell::new(false) });
    GATTS.with(|m| m.borrow_mut().insert(id, GattSide { gatt: Rc::downgrade(&g), on_ready: events.on_ready, on_notify: events.on_notify, on_closed: events.on_closed, dones: HashMap::new() }));
    if !usage_ok() {
        rdil_core::timer::after(cx, 0.0, move |cx| closed_by_device(cx, id, NO_USAGE));
        return g;
    }
    let s = Session::new(id, address, options);
    queue().run(move || with_hub(|h| h.begin_connect(s)));
    g
}

// ---- test hooks ----

/// What the hub asks of the system, for a test (DIL's apple::set_platform): before the
/// first call, or after [`reset`]. Frame thread.
pub fn set_platform(p: Platform) {
    lock(&FRONT).platform = p;
}

/// Ends every scan and link without a word, drops the Central, and forgets the adapter's
/// state, so the next call starts afresh. For tests; an app never needs it. Frame thread.
pub fn reset() {
    let started = lock(&FRONT).started;
    if started {
        let mut gone: Option<Box<dyn Central>> = None;
        queue().sync(|| {
            gone = with_hub(|h| {
                h.epoch += 1;
                h.sessions.clear();
                h.scans.clear();
                h.cancelling.clear();
                h.late_cancels.clear();
                h.scanning = false;
                h.scan_filter.clear();
                h.cstate = None;
                h.central.take()
            });
        });
        // the Central goes outside the hub's lock (CoreBluetooth's shutdown cancels links)
        queue().sync(|| drop(gone.take()));
    }
    let mut f = lock(&FRONT);
    f.started = false;
    f.settled = false;
    f.usage_ok = true;
    f.last_state = CentralState::Unknown;
    f.last_power = Power::Unsupported;
    f.access_waiters.clear();
    f.missed_power = false;
    drop(f);
    POWER.store(power_code(Power::Unsupported), Ordering::Release);
    SCANS.with(|m| m.borrow_mut().clear());
    GATTS.with(|m| m.borrow_mut().clear());
    ACCESS.with(|m| m.borrow_mut().clear());
}

/// `f` on the hub's queue, waited for (a test's world changed as a delegate callback would).
pub fn on_queue(mut f: impl FnMut()) {
    queue().sync(&mut f);
}

// ---- the hub (the queue only) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// for the adapter to settle (Unknown / Resetting)
    Waiting,
    /// for an earlier link's cancel of this device to finish
    WaitingCancel,
    /// for a scan to hear this identifier
    Hunting,
    Connecting,
    Discovering,
    Ready,
}

struct ChrRec {
    handle: u64,
    svc: String,
    uuid: String,
    props: i32,
}

struct Session {
    gid: u64,
    /// upper-cased
    id: String,
    opt: GattOptions,
    phase: Phase,
    retries_left: i32,
    services: Vec<Service>,
    /// service handle -> services[]
    service_index: BTreeMap<u64, usize>,
    chrs: Vec<ChrRec>,
    /// characteristic discoveries outstanding
    discovering: usize,
    ops: VecDeque<Op>,
    inflight: Option<Op>,
    inflight_chr: u64,
    /// a write without response waiting for room
    inflight_waits_ready: bool,
    op_gen: u64,
    subscribed: BTreeSet<u64>,
}

impl Session {
    fn new(gid: u64, address: &str, opt: GattOptions) -> Session {
        Session { gid, id: address.to_uppercase(), opt, phase: Phase::Waiting, retries_left: opt.retries, services: Vec::new(), service_index: BTreeMap::new(), chrs: Vec::new(), discovering: 0, ops: VecDeque::new(), inflight: None, inflight_chr: 0, inflight_waits_ready: false, op_gen: 0, subscribed: BTreeSet::new() }
    }
    fn linked(&self) -> bool {
        matches!(self.phase, Phase::Connecting | Phase::Discovering | Phase::Ready)
    }
    fn find(&self, svc: &str, chr: &str) -> Option<&ChrRec> {
        let (su, cu) = (uuid(svc), uuid(chr));
        self.chrs.iter().find(|c| c.svc == su && c.uuid == cu)
    }
}

struct ScanSub {
    services: Vec<String>,
    /// what is news to this scan
    filter: AdvertFilter,
}

#[derive(Default)]
struct Hub {
    central: Option<Box<dyn Central>>,
    cstate: Option<CentralState>,
    scans: BTreeMap<u64, ScanSub>,
    sessions: Vec<Session>,
    /// id -> the cancel's generation
    cancelling: BTreeMap<String, u64>,
    /// cancels whose 1.5 s wait ran out before CoreBluetooth answered: that answer (a
    /// disconnect with no error) may still come, and belongs to the old link
    late_cancels: BTreeMap<String, i32>,
    cancel_gen: u64,
    /// reset() moves it: timers from before do nothing
    epoch: u64,
    scanning: bool,
    scan_filter: Vec<String>,
}

static HUB: LazyLock<Mutex<Hub>> = LazyLock::new(|| Mutex::new(Hub::default()));

fn with_hub<R>(f: impl FnOnce(&mut Hub) -> R) -> R {
    f(&mut lock(&HUB))
}

/// `f` on the hub in `ms`, unless reset() came between.
fn hub_after(epoch: u64, ms: i32, f: impl FnOnce(&mut Hub) + Send + 'static) {
    queue().after(i64::from(ms), move || {
        with_hub(|h| {
            if h.epoch == epoch {
                f(h);
            }
        });
    });
}

impl Hub {
    fn state(&self) -> CentralState {
        self.cstate.unwrap_or(CentralState::Unknown)
    }

    fn central(&mut self) -> &mut Box<dyn Central> {
        self.central.as_mut().expect("the Central")
    }

    fn session(&mut self, gid: u64) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.gid == gid)
    }

    /// The live link to `id` (connecting, discovering or ready).
    fn linked(&self, id: &str) -> Option<u64> {
        self.sessions.iter().find(|s| s.id == id && s.linked()).map(|s| s.gid)
    }

    fn on_event(&mut self, e: Event) {
        match e {
            Event::State(s) => self.on_state(CentralState::of(s)),
            Event::Advert(a) => self.on_advert(a),
            Event::Connected(id) => self.on_connected(&id),
            Event::ConnectFailed(id, why) => self.on_connect_failed(&id, &why),
            Event::Disconnected(id, why) => self.on_disconnected(&id, &why),
            Event::Services(id, list, why) => self.on_services(&id, list, &why),
            Event::Characteristics(id, s, list, why) => self.on_characteristics(&id, s, list, &why),
            Event::Value(id, h, v, why) => self.on_value(&id, h, v, &why),
            Event::Wrote(id, h, why) => self.on_wrote(&id, h, &why),
            Event::NotifyState(id, h, on, why) => self.on_notify_state(&id, h, on, &why),
            Event::Rssi(id, r, why) => self.on_rssi(&id, r, &why),
            Event::ReadyToWrite(id) => self.on_ready_to_write(&id),
        }
    }

    // ---- the adapter ----

    fn publish(&self, s: CentralState) {
        let p = power_of(s);
        let (changed, waiters) = {
            let mut f = lock(&FRONT);
            let changed = p != f.last_power;
            f.last_power = p;
            f.last_state = s;
            POWER.store(power_code(p), Ordering::Release);
            let mut waiters = Vec::new();
            if s != CentralState::Unknown {
                f.settled = true;
                if s != CentralState::Resetting {
                    waiters = std::mem::take(&mut f.access_waiters);
                }
            }
            (changed, waiters)
        };
        SETTLED.notify_all();
        if changed && !post(move |cx| crate::announce(cx, p)) {
            lock(&FRONT).missed_power = true;
        }
        if !waiters.is_empty() {
            let granted = s != CentralState::Unauthorized && authorization() == Authorization::Allowed;
            post(move |cx| {
                for id in waiters {
                    answer_access(cx, id, granted);
                }
            });
        }
    }

    fn on_state(&mut self, s: CentralState) {
        let was = self.cstate;
        self.cstate = Some(s);
        self.publish(s);
        if Some(s) == was {
            return;
        }
        let why = state_error(s);
        if !why.is_empty() {
            self.fail_everything(why);
            return;
        }
        match s {
            CentralState::Resetting => {
                // CoreBluetooth drops every connection and the scan; scans resume when it is back
                self.scanning = false;
                let linked: Vec<u64> = self.sessions.iter().filter(|x| x.linked()).map(|x| x.gid).collect();
                for g in linked {
                    self.end_session(g, DISCONNECTED, true);
                }
            }
            CentralState::PoweredOn => {
                // whatever ran before is gone
                self.scanning = false;
                self.update_scan();
                self.kick_waiting("", Phase::Waiting);
            }
            _ => {}
        }
    }

    /// The adapter can no longer be used: every scan and every link ends with `why`.
    fn fail_everything(&mut self, why: &'static str) {
        let subs: Vec<u64> = std::mem::take(&mut self.scans).into_keys().collect();
        self.scanning = false;
        self.scan_filter.clear();
        for sid in subs {
            post(move |cx| scan_stopped(cx, sid, why));
        }
        // the adapter's connections are gone, answers and all
        self.cancelling.clear();
        self.late_cancels.clear();
        let all: Vec<u64> = self.sessions.iter().map(|s| s.gid).collect();
        for g in all {
            self.end_session(g, why, true);
        }
    }

    // ---- scanning ----

    /// One CoreBluetooth scan for every Scan and every link hunting for its device. The
    /// filter goes to CoreBluetooth only when every Scan has one (and no link is hunting).
    fn update_scan(&mut self) {
        if self.central.is_none() || self.state() != CentralState::PoweredOn {
            return;
        }
        let hunting = self.sessions.iter().any(|s| s.phase == Phase::Hunting);
        if !hunting && self.scans.is_empty() {
            if self.scanning {
                self.central().stop_scan();
            }
            self.scanning = false;
            self.scan_filter.clear();
            return;
        }
        let mut filter: Vec<String> = Vec::new();
        let mut all_filtered = !hunting;
        for sub in self.scans.values() {
            if sub.services.is_empty() {
                all_filtered = false;
            }
            for u in &sub.services {
                if !filter.contains(u) {
                    filter.push(u.clone());
                }
            }
        }
        if !all_filtered {
            filter.clear();
        }
        filter.sort();
        if self.scanning && filter == self.scan_filter {
            return;
        }
        self.scanning = true;
        self.central().scan(&filter);
        self.scan_filter = filter;
    }

    fn start_scan(&mut self, sid: u64, sub: ScanSub) {
        let why = state_error(self.state());
        if self.central.is_none() || !why.is_empty() {
            let w = if self.central.is_some() { why } else { UNSUPPORTED };
            post(move |cx| scan_stopped(cx, sid, w));
            return;
        }
        self.scans.insert(sid, sub);
        // waits for PoweredOn when the adapter has not settled
        self.update_scan();
    }

    fn stop_scan(&mut self, sid: u64) {
        if self.scans.remove(&sid).is_some() {
            self.update_scan();
        }
    }

    fn on_advert(&mut self, a: AdvertInfo) {
        // a link hunting for this identifier connects now
        let mut found = false;
        let id = a.id.to_uppercase();
        let hunting: Vec<u64> = self.sessions.iter().filter(|s| s.phase == Phase::Hunting && s.id == id).map(|s| s.gid).collect();
        for g in hunting {
            if let Some(s) = self.session(g) {
                s.phase = Phase::Connecting;
            }
            self.central().connect(&id);
            found = true;
        }
        if found {
            self.update_scan();
        }
        let advert = Advert { address: a.id, name: a.name, rssi: a.rssi, connectable: a.connectable, services: a.services.iter().map(|u| uuid(u)).collect(), manufacturer_id: a.manufacturer_id, manufacturer_data: a.manufacturer_data };
        for (&sid, sub) in &self.scans {
            if !sub.services.is_empty() && !sub.services.iter().any(|w| advert.services.contains(w)) {
                continue;
            }
            // nothing new from this address: no frame for it
            let mut one = advert.clone();
            if !sub.filter.pass(&mut one) {
                continue;
            }
            post(move |cx| scan_heard(cx, sid, &one));
        }
    }

    // ---- links ----

    fn begin_connect(&mut self, s: Session) {
        let (gid, timeout, id) = (s.gid, s.opt.connect_timeout_ms, s.id.clone());
        self.sessions.push(s);
        if self.central.is_none() {
            return self.end_session(gid, UNSUPPORTED, true);
        }
        if self.sessions.iter().any(|o| o.gid != gid && o.id == id) {
            return self.end_session(gid, "already connected to this device (one Gatt per device)", true);
        }
        hub_after(self.epoch, if timeout > 0 { timeout } else { 20000 }, move |h| {
            let Some(x) = h.sessions.iter().find(|x| x.gid == gid) else { return };
            if x.phase == Phase::Ready {
                return;
            }
            let (linked, hunting, xid) = (x.linked(), x.phase == Phase::Hunting, x.id.clone());
            if linked {
                h.cancel_link(&xid);
            }
            let why = if hunting { format!("unknown device {xid} (not heard before the timeout)") } else { "timed out".into() };
            h.end_session_owned(gid, why, true);
            if hunting {
                h.update_scan();
            }
        });
        self.attempt(gid);
    }

    fn attempt(&mut self, gid: u64) {
        let why = state_error(self.state());
        if !why.is_empty() {
            return self.end_session(gid, why, true);
        }
        let Some(id) = self.session(gid).map(|s| s.id.clone()) else { return };
        let set = |h: &mut Hub, p: Phase| {
            if let Some(s) = h.session(gid) {
                s.phase = p;
            }
        };
        if self.state() != CentralState::PoweredOn {
            // kick_waiting() on PoweredOn
            return set(self, Phase::Waiting);
        }
        if self.cancelling.contains_key(&id) {
            // kick_waiting() when that cancel's disconnect comes
            return set(self, Phase::WaitingCancel);
        }
        if self.central().retrieve(&id).is_some() {
            set(self, Phase::Connecting);
            self.central().connect(&id);
            return;
        }
        if !uuid_shaped(&id) {
            return self.end_session_owned(gid, format!("unknown device {id} (a Mac knows a device by a per-host identifier, not its address: scan for it)"), true);
        }
        // not known to this host yet: the scan-match fallback
        set(self, Phase::Hunting);
        self.update_scan();
    }

    fn kick_waiting(&mut self, id: &str, phase: Phase) {
        let waiting: Vec<u64> = self.sessions.iter().filter(|s| s.phase == phase && (id.is_empty() || s.id == id)).map(|s| s.gid).collect();
        for g in waiting {
            self.attempt(g);
        }
    }

    fn end_session(&mut self, gid: u64, why: &'static str, tell: bool) {
        self.end_session_owned(gid, why.to_string(), tell);
    }

    /// The link is over: what waits is answered "disconnected", and (`tell`) the owner hears
    /// why.
    fn end_session_owned(&mut self, gid: u64, why: String, tell: bool) {
        let Some(k) = self.sessions.iter().position(|s| s.gid == gid) else { return };
        let mut s = self.sessions.remove(k);
        let mut ops: Vec<Op> = s.inflight.take().into_iter().collect();
        ops.extend(s.ops.drain(..));
        for op in ops {
            let did = op.did;
            post(move |cx| complete(cx, gid, did, &Outcome::failed(DISCONNECTED)));
        }
        if tell {
            post(move |cx| closed_by_device(cx, gid, &why));
        }
    }

    /// cancelPeripheralConnection:, remembered so that a connect to the same device waits
    /// for this cancel's disconnect (or for 1.5 s, should CoreBluetooth send none).
    fn cancel_link(&mut self, id: &str) {
        if self.central.is_none() {
            return;
        }
        self.central().cancel(id);
        self.cancel_gen += 1;
        let gen_ = self.cancel_gen;
        self.cancelling.insert(id.to_string(), gen_);
        let id = id.to_string();
        hub_after(self.epoch, 1500, move |h| {
            if h.cancelling.get(&id) != Some(&gen_) {
                return;
            }
            h.cancelling.remove(&id);
            // its answer, should it still come, is not the next link's
            *h.late_cancels.entry(id.clone()).or_insert(0) += 1;
            h.kick_waiting(&id, Phase::WaitingCancel);
        });
    }

    fn request_disconnect(&mut self, gid: u64) {
        let Some(s) = self.session(gid) else { return };
        let (hunting, linked, id) = (s.phase == Phase::Hunting, s.linked(), s.id.clone());
        if linked {
            self.cancel_link(&id);
        }
        self.end_session_owned(gid, String::new(), false);
        if hunting {
            self.update_scan();
        }
    }

    fn on_connected(&mut self, id: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g).filter(|s| s.phase == Phase::Connecting) else { return };
        s.phase = Phase::Discovering;
        s.services.clear();
        s.service_index.clear();
        s.chrs.clear();
        self.central().discover_services(id);
    }

    fn on_connect_failed(&mut self, id: &str, why: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g).filter(|s| s.phase == Phase::Connecting) else { return };
        if s.retries_left > 0 {
            s.retries_left -= 1;
            self.central().connect(id);
            return;
        }
        self.end_session_owned(g, if why.is_empty() { "connect failed".into() } else { why.into() }, true);
    }

    fn on_disconnected(&mut self, id: &str, why: &str) {
        if self.cancelling.remove(id).is_some() {
            // our own cancel's answer: whoever waited on it may connect now
            self.kick_waiting(id, Phase::WaitingCancel);
            return;
        }
        // a cancel's answer that came after its wait ran out: an error-free disconnect is
        // our own, and a link to the device made since must not end with it
        if why.is_empty()
            && let Some(n) = self.late_cancels.get_mut(id)
        {
            *n -= 1;
            if *n <= 0 {
                self.late_cancels.remove(id);
            }
            return;
        }
        let Some(g) = self.linked(id) else { return };
        if !why.is_empty() {
            rdil_core::log::info(TAG, &format!("{id} disconnected: {why}"));
        }
        self.end_session(g, DISCONNECTED, true);
    }

    fn on_services(&mut self, id: &str, list: Vec<(u64, String)>, why: &str) {
        let Some(g) = self.linked(id) else { return };
        if self.session(g).is_none_or(|s| s.phase != Phase::Discovering) {
            return;
        }
        if !why.is_empty() {
            self.cancel_link(id);
            return self.end_session_owned(g, format!("service discovery failed: {why}"), true);
        }
        let s = self.session(g).expect("the session");
        for (h, u) in &list {
            s.service_index.insert(*h, s.services.len());
            s.services.push(Service { uuid: uuid(u), characteristics: Vec::new() });
        }
        s.discovering = list.len();
        if list.is_empty() {
            return self.finish_ready(g);
        }
        for (h, _) in list {
            self.central().discover_characteristics(id, h);
        }
    }

    fn on_characteristics(&mut self, id: &str, service: u64, list: Vec<(u64, String, i32)>, why: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g).filter(|s| s.phase == Phase::Discovering) else { return };
        let Some(&at) = s.service_index.get(&service) else { return };
        if !why.is_empty() {
            self.cancel_link(id);
            return self.end_session_owned(g, format!("characteristic discovery failed: {why}"), true);
        }
        let svc_uuid = s.services[at].uuid.clone();
        for (h, u, props) in list {
            let u = uuid(&u);
            s.services[at].characteristics.push(Characteristic { uuid: u.clone(), properties: props });
            s.chrs.push(ChrRec { handle: h, svc: svc_uuid.clone(), uuid: u, props });
        }
        s.discovering = s.discovering.saturating_sub(1);
        if s.discovering == 0 {
            self.finish_ready(g);
        }
    }

    fn finish_ready(&mut self, gid: u64) {
        let Some(id) = self.session(gid).map(|s| s.id.clone()) else { return };
        let mtu = self.central().max_write(&id, false) + 3;
        let s = self.session(gid).expect("the session");
        s.phase = Phase::Ready;
        let services = s.services.clone();
        post(move |cx| became_ready(cx, gid, services, mtu));
        self.pump(gid);
    }

    // ---- operations, one at a time per link ----

    fn submit(&mut self, gid: u64, op: Op) {
        let Some(s) = self.session(gid) else {
            let did = op.did;
            post(move |cx| complete(cx, gid, did, &Outcome::failed(DISCONNECTED)));
            return;
        };
        s.ops.push_back(op);
        self.pump(gid);
    }

    fn pump(&mut self, gid: u64) {
        let epoch = self.epoch;
        let Some(s) = self.session(gid) else { return };
        if s.inflight.is_some() || s.phase != Phase::Ready {
            return;
        }
        let Some(op) = s.ops.pop_front() else { return };
        s.inflight = Some(op);
        s.inflight_chr = 0;
        s.inflight_waits_ready = false;
        s.op_gen += 1;
        let gen_ = s.op_gen;
        let t = if s.opt.op_timeout_ms > 0 { s.opt.op_timeout_ms } else { 10000 };
        hub_after(epoch, t, move |h| {
            if h.session(gid).is_some_and(|x| x.inflight.is_some() && x.op_gen == gen_) {
                h.complete_op(gid, Outcome::failed("timed out"));
            }
        });
        self.run_op(gid);
    }

    fn complete_op(&mut self, gid: u64, r: Outcome) {
        let Some(s) = self.session(gid) else { return };
        let Some(op) = s.inflight.take() else { return };
        s.inflight_chr = 0;
        s.inflight_waits_ready = false;
        let did = op.did;
        post(move |cx| complete(cx, gid, did, &r));
        self.pump(gid);
    }

    fn ok() -> Outcome {
        Outcome { ok: true, ..Outcome::default() }
    }

    fn run_op(&mut self, gid: u64) {
        let Some(s) = self.session(gid) else { return };
        let id = s.id.clone();
        let Some(op) = s.inflight.as_ref() else { return };
        let (kind, svc, chr) = (op.kind.clone(), op.svc.clone(), op.chr.clone());
        match kind {
            OpKind::Mtu => {
                let n = self.central().max_write(&id, false) + 3;
                return self.complete_op(gid, Outcome { ok: true, number: n, ..Outcome::default() });
            }
            OpKind::Rssi => return self.central().read_rssi(&id),
            _ => {}
        }
        let Some((h, props)) = s.find(&svc, &chr).map(|c| (c.handle, c.props)) else {
            return self.complete_op(gid, Outcome::failed("no such characteristic"));
        };
        s.inflight_chr = h;
        match kind {
            OpKind::Read => self.central().read(&id, h),
            OpKind::Write(value, wt) => {
                let with_response = wt == WriteType::WithResponse || (wt == WriteType::Default && props & WRITE != 0);
                if with_response {
                    return self.central().write(&id, h, &value, true);
                }
                let max = self.central().max_write(&id, false);
                if value.len() as i32 > max {
                    return self.complete_op(gid, Outcome::failed(&format!("value too long for a write without response ({} bytes, at most {max})", value.len())));
                }
                if !self.central().can_write_without_response(&id) {
                    // on_ready_to_write sends it
                    if let Some(s) = self.session(gid) {
                        s.inflight_waits_ready = true;
                    }
                    return;
                }
                self.central().write(&id, h, &value, false);
                self.complete_op(gid, Hub::ok());
            }
            OpKind::Subscribe(on) => {
                if on && props & (NOTIFY | INDICATE) == 0 {
                    return self.complete_op(gid, Outcome::failed("the characteristic cannot notify"));
                }
                if on && let Some(s) = self.session(gid) {
                    // a value that races the answer is still a notification
                    s.subscribed.insert(h);
                }
                self.central().set_notify(&id, h, on);
            }
            OpKind::Mtu | OpKind::Rssi => {}
        }
    }

    fn on_value(&mut self, id: &str, chr: u64, value: Vec<u8>, why: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g).filter(|s| s.phase == Phase::Ready) else { return };
        if matches!(s.inflight.as_ref().map(|o| &o.kind), Some(OpKind::Read)) && s.inflight_chr == chr {
            let ok = why.is_empty();
            return self.complete_op(g, Outcome { ok, value: if ok { value } else { Vec::new() }, error: why.into(), ..Outcome::default() });
        }
        if !why.is_empty() || !s.subscribed.contains(&chr) {
            return;
        }
        let Some((svc, cu)) = s.chrs.iter().find(|c| c.handle == chr).map(|c| (c.svc.clone(), c.uuid.clone())) else { return };
        post(move |cx| notified(cx, g, &svc, &cu, &value));
    }

    fn on_wrote(&mut self, id: &str, chr: u64, why: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g) else { return };
        if !matches!(s.inflight.as_ref().map(|o| &o.kind), Some(OpKind::Write(..))) || s.inflight_chr != chr || s.inflight_waits_ready {
            return;
        }
        self.complete_op(g, Outcome { ok: why.is_empty(), error: why.into(), ..Outcome::default() });
    }

    fn on_notify_state(&mut self, id: &str, chr: u64, on: bool, why: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g) else { return };
        if !matches!(s.inflight.as_ref().map(|o| &o.kind), Some(OpKind::Subscribe(_))) || s.inflight_chr != chr {
            return;
        }
        let ok = why.is_empty();
        if !ok || !on {
            s.subscribed.remove(&chr);
        }
        self.complete_op(g, Outcome { ok, error: why.into(), ..Outcome::default() });
    }

    fn on_rssi(&mut self, id: &str, rssi: i32, why: &str) {
        let Some(g) = self.linked(id) else { return };
        if !self.session(g).is_some_and(|s| matches!(s.inflight.as_ref().map(|o| &o.kind), Some(OpKind::Rssi))) {
            return;
        }
        let ok = why.is_empty();
        self.complete_op(g, Outcome { ok, number: if ok { rssi } else { 0 }, error: why.into(), ..Outcome::default() });
    }

    fn on_ready_to_write(&mut self, id: &str) {
        let Some(g) = self.linked(id) else { return };
        let Some(s) = self.session(g).filter(|s| s.inflight.is_some() && s.inflight_waits_ready) else { return };
        let h = s.inflight_chr;
        let Some(OpKind::Write(value, _)) = s.inflight.as_ref().map(|o| o.kind.clone()) else { return };
        if !self.central().can_write_without_response(id) {
            return;
        }
        self.central().write(id, h, &value, false);
        self.complete_op(g, Hub::ok());
    }
}

/// "6F1A2B3C-...": what an NSUUID string looks like (8-4-4-4-12).
fn uuid_shaped(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn identifiers_and_short_uuids() {
        assert!(super::uuid_shaped("6F1A2B3C-0000-4000-8000-00000000AA01"));
        assert!(!super::uuid_shaped("AA:BB:CC:DD:EE:FF"));
        assert_eq!(super::cb_uuid("ffe0"), "ffe0");
        assert_eq!(super::cb_uuid("0x12345678"), "12345678");
        assert_eq!(super::cb_uuid("6f1a2b3c-0000-4000-8000-00000000aa01"), "6f1a2b3c-0000-4000-8000-00000000aa01");
    }
}
