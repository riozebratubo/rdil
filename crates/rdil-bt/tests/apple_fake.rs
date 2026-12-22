//! DIL's dil/bt/test/apple/apple_bt_test.mm: the CoreBluetooth backend's hub against a fake
//! Central (D91) -- the adapter's states and the usage string, scanning, a GATT link from
//! connect to notify (both write kinds, flow control), errors, a device that drops,
//! timeouts, the per-host identifiers of Q16 (retrieve, the scan-match fallback, a MAC that
//! matches nothing), and Link on top -- found by scan, dropped, found again by its
//! remembered identifier.
//!
//! The fake answers asynchronously on the hub's own queue, as CoreBluetooth's delegate does.
//! The hub is the process's one, so the cases take turns (LOCK), each from a reset.

#![cfg(target_os = "macos")]
#![allow(clippy::type_complexity)]

use rdil_bt::apple::{self, AdvertInfo, Authorization, Central, CentralState, Event, Platform, Queue, Sink};
use rdil_bt::{Advert, Gatt, GattEvents, GattOptions, Link, LinkConfig, LinkEvents, NOTIFY, Outcome, Power, READ, ScanOptions, State, StreamEvents, WRITE, WRITE_NO_RESPONSE, WriteType, uuid};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const P1: &str = "6F1A2B3C-0000-4000-8000-00000000AA01";
const P2: &str = "6F1A2B3C-0000-4000-8000-00000000AA02";

static LOCK: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Default)]
struct FakeChr {
    h: u64,
    uuid: String,
    props: i32,
    value: Vec<u8>,
    notifying: bool,
}

#[derive(Clone, Default)]
struct FakeSvc {
    h: u64,
    uuid: String,
    chrs: Vec<FakeChr>,
}

#[derive(Clone)]
struct FakePeer {
    id: String,
    name: String,
    rssi: i32,
    adv_services: Vec<String>,
    mfg_id: i32,
    mfg: Vec<u8>,
    /// retrievePeripheralsWithIdentifiers: finds it without a scan
    known: bool,
    /// a scan returned it
    seen: bool,
    connected: bool,
    connecting: bool,
    svcs: Vec<FakeSvc>,
    can_send: bool,
    max_wwr: i32,
}

impl FakePeer {
    fn new(id: &str, name: &str) -> FakePeer {
        FakePeer { id: id.into(), name: name.into(), rssi: -60, adv_services: Vec::new(), mfg_id: -1, mfg: Vec::new(), known: false, seen: false, connected: false, connecting: false, svcs: Vec::new(), can_send: true, max_wwr: 182 }
    }
    fn chr(&mut self, h: u64) -> Option<&mut FakeChr> {
        self.svcs.iter_mut().flat_map(|s| s.chrs.iter_mut()).find(|c| c.h == h)
    }
}

/// The fake world: the hub queue's (the test reaches it through on_q); the switches the
/// test sets before the call that reads them are atomics.
struct WorldState {
    log: Vec<String>,
    state: CentralState,
    peers: BTreeMap<String, FakePeer>,
    sink: Option<Sink>,
    scanning: bool,
    filter: Vec<String>,
}

struct World {
    s: Mutex<WorldState>,
    usage: AtomicBool,
    auth: Mutex<Authorization>,
    made: AtomicI32,
    connect_failures: AtomicI32,
    read_silent: AtomicBool,
    cancel_delay_ms: AtomicI32,
}

impl World {
    fn new(initial: CentralState) -> Arc<World> {
        let mut p = FakePeer::new(P1, "DILSENSOR-1");
        p.adv_services = vec![uuid("ffe0")];
        p.mfg_id = 0x4c4b;
        p.mfg = vec![1, 2, 3];
        p.svcs.push(FakeSvc {
            h: 10,
            uuid: uuid("ffe0"),
            chrs: vec![
                FakeChr { h: 11, uuid: uuid("ffe1"), props: READ | WRITE | WRITE_NO_RESPONSE | NOTIFY, value: b"hello".to_vec(), notifying: false },
                FakeChr { h: 13, uuid: uuid("ffe2"), props: READ, value: b"second".to_vec(), notifying: false },
            ],
        });
        let mut w = FakePeer::new(P2, "Watch");
        w.rssi = -80;
        w.adv_services = vec![uuid("180d")];
        let mut peers = BTreeMap::new();
        peers.insert(P1.to_string(), p);
        peers.insert(P2.to_string(), w);
        Arc::new(World {
            s: Mutex::new(WorldState { log: Vec::new(), state: initial, peers, sink: None, scanning: false, filter: Vec::new() }),
            usage: AtomicBool::new(true),
            auth: Mutex::new(Authorization::Allowed),
            made: AtomicI32::new(0),
            connect_failures: AtomicI32::new(0),
            read_silent: AtomicBool::new(false),
            cancel_delay_ms: AtomicI32::new(20),
        })
    }
    fn note(&self, s: &str) {
        lock(&self.s).log.push(s.into());
    }
    fn log_now(&self) -> Vec<String> {
        lock(&self.s).log.clone()
    }
    fn count(&self, prefix: &str) -> usize {
        self.log_now().iter().filter(|s| s.starts_with(prefix)).count()
    }
    /// `f` on the hub's queue, as a delegate callback would be, waited for.
    fn on_q(&self, mut f: impl FnMut(&mut WorldState)) {
        apple::on_queue(|| f(&mut lock(&self.s)));
    }
    fn platform(self: &Arc<World>) -> Platform {
        let (a, b, c) = (self.clone(), self.clone(), self.clone());
        Platform {
            usage_present: Some(Arc::new(move || a.usage.load(Ordering::Relaxed))),
            authorization: Some(Arc::new(move || *lock(&b.auth))),
            make_central: Some(Arc::new(move |q: Queue| {
                c.made.fetch_add(1, Ordering::Relaxed);
                Box::new(FakeCentral { w: c.clone(), q, alive: Arc::new(AtomicBool::new(true)) }) as Box<dyn Central>
            })),
        }
    }
    fn advertise(&self, id: &str, rssi: i32) {
        let id = id.to_string();
        self.on_q(|w| {
            let (Some(sink), true) = (w.sink, w.scanning) else { return };
            let filter = w.filter.clone();
            let Some(p) = w.peers.get_mut(&id) else { return };
            if !filter.is_empty() && !p.adv_services.iter().any(|u| filter.contains(u)) {
                return;
            }
            p.seen = true;
            sink.emit(Event::Advert(AdvertInfo { id: p.id.clone(), name: p.name.clone(), rssi: if rssi != 0 { rssi } else { p.rssi }, connectable: true, services: p.adv_services.clone(), manufacturer_id: p.mfg_id, manufacturer_data: p.mfg.clone() }));
        });
    }
    fn notify(&self, id: &str, h: u64, value: &[u8]) {
        let (id, value) = (id.to_string(), value.to_vec());
        self.on_q(|w| {
            let Some(sink) = w.sink else { return };
            let Some(p) = w.peers.get_mut(&id) else { return };
            if !p.connected {
                return;
            }
            if p.chr(h).is_some_and(|c| c.notifying) {
                sink.emit(Event::Value(id.clone(), h, value.clone(), String::new()));
            }
        });
    }
    fn drop_link(&self, id: &str) {
        let id = id.to_string();
        self.on_q(|w| {
            let Some(sink) = w.sink else { return };
            let Some(p) = w.peers.get_mut(&id) else { return };
            if !p.connected {
                return;
            }
            p.connected = false;
            sink.emit(Event::Disconnected(id.clone(), "The specified device has disconnected from us.".into()));
        });
    }
    fn set_state(&self, s: CentralState) {
        self.on_q(|w| {
            w.state = s;
            if s != CentralState::PoweredOn {
                // CoreBluetooth says nothing per link
                for p in w.peers.values_mut() {
                    p.connected = false;
                    p.connecting = false;
                }
            }
            if let Some(sink) = w.sink {
                sink.emit(Event::State(s.code()));
            }
        });
    }
    fn with_peer(&self, id: &str, f: impl Fn(&mut FakePeer)) {
        let id = id.to_string();
        self.on_q(|w| {
            if let Some(p) = w.peers.get_mut(&id) {
                f(p);
            }
        });
    }
}

struct FakeCentral {
    w: Arc<World>,
    q: Queue,
    alive: Arc<AtomicBool>,
}

impl Drop for FakeCentral {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        lock(&self.w.s).sink = None;
    }
}

impl FakeCentral {
    /// Later on the queue, as CoreBluetooth answers; nothing once this central is gone.
    fn later(&self, ms: i32, f: impl FnOnce(&mut WorldState, Sink) + Send + 'static) {
        let (w, alive) = (self.w.clone(), self.alive.clone());
        self.q.after(i64::from(ms), move || {
            if !alive.load(Ordering::Acquire) {
                return;
            }
            let mut s = lock(&w.s);
            let Some(sink) = s.sink else { return };
            f(&mut s, sink);
        });
    }
}

impl Central for FakeCentral {
    fn start(&mut self, sink: Sink) {
        lock(&self.w.s).sink = Some(sink);
        self.later(1, |w, sink| sink.emit(Event::State(w.state.code())));
    }
    fn scan(&mut self, services: &[String]) {
        let mut s = lock(&self.w.s);
        s.scanning = true;
        s.filter = services.to_vec();
        let f = services.iter().map(|u| u[4..8].to_string()).collect::<Vec<_>>().join(",");
        s.log.push(format!("scan:{f}"));
    }
    fn stop_scan(&mut self) {
        let mut s = lock(&self.w.s);
        s.scanning = false;
        s.log.push("stop".into());
    }
    fn retrieve(&mut self, id: &str) -> Option<String> {
        lock(&self.w.s).peers.get(id).filter(|p| p.known || p.seen).map(|p| p.name.clone())
    }
    fn connect(&mut self, id: &str) {
        self.w.note(&format!("connect:{id}"));
        let fails = self.w.clone();
        let id = id.to_string();
        {
            let mut s = lock(&self.w.s);
            let Some(p) = s.peers.get_mut(&id) else { return };
            p.connecting = true;
        }
        self.later(5, move |w, sink| {
            let Some(p) = w.peers.get_mut(&id) else { return };
            if !p.connecting {
                return;
            }
            p.connecting = false;
            if fails.connect_failures.load(Ordering::Relaxed) > 0 {
                fails.connect_failures.fetch_sub(1, Ordering::Relaxed);
                sink.emit(Event::ConnectFailed(id.clone(), "Failed to connect to the peripheral.".into()));
                return;
            }
            p.connected = true;
            sink.emit(Event::Connected(id.clone()));
        });
    }
    fn cancel(&mut self, id: &str) {
        self.w.note(&format!("cancel:{id}"));
        let id = id.to_string();
        self.later(self.w.cancel_delay_ms.load(Ordering::Relaxed), move |w, sink| {
            let Some(p) = w.peers.get_mut(&id) else { return };
            let was = p.connected || p.connecting;
            p.connected = false;
            p.connecting = false;
            for c in p.svcs.iter_mut().flat_map(|s| s.chrs.iter_mut()) {
                c.notifying = false;
            }
            if was {
                w.log.push(format!("disconnected:{id}"));
                sink.emit(Event::Disconnected(id.clone(), String::new()));
            }
        });
    }
    fn discover_services(&mut self, id: &str) {
        let id = id.to_string();
        self.later(1, move |w, sink| {
            let list = w.peers.get(&id).map(|p| p.svcs.iter().map(|s| (s.h, s.uuid.clone())).collect()).unwrap_or_default();
            sink.emit(Event::Services(id.clone(), list, String::new()));
        });
    }
    fn discover_characteristics(&mut self, id: &str, service: u64) {
        let id = id.to_string();
        self.later(1, move |w, sink| {
            let list = w.peers.get(&id).map(|p| p.svcs.iter().filter(|s| s.h == service).flat_map(|s| s.chrs.iter().map(|c| (c.h, c.uuid.clone(), c.props))).collect()).unwrap_or_default();
            sink.emit(Event::Characteristics(id.clone(), service, list, String::new()));
        });
    }
    fn read(&mut self, id: &str, h: u64) {
        if self.w.read_silent.load(Ordering::Relaxed) {
            return;
        }
        let id = id.to_string();
        self.later(1, move |w, sink| {
            if let Some(v) = w.peers.get_mut(&id).and_then(|p| p.chr(h)).map(|c| c.value.clone()) {
                sink.emit(Event::Value(id.clone(), h, v, String::new()));
            }
        });
    }
    fn write(&mut self, id: &str, h: u64, value: &[u8], with_response: bool) {
        let text = String::from_utf8_lossy(value).into_owned();
        let mut s = lock(&self.w.s);
        let Some(p) = s.peers.get_mut(id) else { return };
        if !with_response && !p.can_send {
            // what CoreBluetooth does with a write it had no room for
            s.log.push(format!("dropped:{text}"));
            return;
        }
        if !with_response {
            if let Some(c) = p.chr(h) {
                c.value = value.to_vec();
            }
            s.log.push(format!("write-cmd:{text}"));
            return;
        }
        s.log.push(format!("write-req:{text}"));
        drop(s);
        let (id, value) = (id.to_string(), value.to_vec());
        self.later(1, move |w, sink| {
            if value == b"FAIL" {
                sink.emit(Event::Wrote(id.clone(), h, "GATT status 3 (Writing is not permitted.)".into()));
                return;
            }
            if let Some(c) = w.peers.get_mut(&id).and_then(|p| p.chr(h)) {
                c.value = value.clone();
            }
            sink.emit(Event::Wrote(id.clone(), h, String::new()));
        });
    }
    fn can_write_without_response(&mut self, id: &str) -> bool {
        lock(&self.w.s).peers.get(id).is_some_and(|p| p.can_send)
    }
    fn max_write(&mut self, id: &str, with_response: bool) -> i32 {
        if with_response { 512 } else { lock(&self.w.s).peers.get(id).map_or(20, |p| p.max_wwr) }
    }
    fn set_notify(&mut self, id: &str, h: u64, on: bool) {
        let id = id.to_string();
        self.later(1, move |w, sink| {
            if let Some(c) = w.peers.get_mut(&id).and_then(|p| p.chr(h)) {
                c.notifying = on;
            }
            sink.emit(Event::NotifyState(id.clone(), h, on, String::new()));
        });
    }
    fn read_rssi(&mut self, id: &str) {
        let id = id.to_string();
        self.later(1, move |w, sink| {
            let r = w.peers.get(&id).map_or(0, |p| p.rssi);
            sink.emit(Event::Rssi(id.clone(), r, String::new()));
        });
    }
}

struct Env {
    w: Arc<World>,
    cx: Cx,
    _turn: MutexGuard<'static, ()>,
}

impl Env {
    fn new() -> Env {
        Env::with(CentralState::PoweredOn)
    }
    fn with(initial: CentralState) -> Env {
        let turn = lock(&LOCK);
        apple::reset();
        let w = World::new(initial);
        apple::set_platform(w.platform());
        Env { w, cx: Cx::new(), _turn: turn }
    }
    fn until(&mut self, pred: impl FnMut() -> bool) -> bool {
        self.until_ms(4000, pred)
    }
    fn until_ms(&mut self, ms: u64, mut pred: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            rdil_core::post::run_posted(&mut self.cx);
            rdil_core::timer::run_due_timers(&mut self.cx);
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        pred()
    }
    /// Until the fake's log has `n` lines starting with `prefix`.
    fn until_log(&mut self, prefix: &str, n: usize) -> bool {
        let w = self.w.clone();
        self.until(|| w.count(prefix) == n)
    }
    fn wait(&mut self, ms: u64) {
        self.until_ms(ms, || false);
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        rdil_bt::on_power_changed(&mut self.cx, None);
        apple::reset();
        apple::set_platform(Platform::default());
    }
}

fn unset() -> Rc<RefCell<String>> {
    Rc::new(RefCell::new("unset".into()))
}

fn keep(s: &Rc<RefCell<String>>) -> Box<dyn FnOnce(&mut Cx, &str)> {
    let s = s.clone();
    Box::new(move |_, w| *s.borrow_mut() = w.into())
}

fn ignore() -> Box<dyn FnMut(&mut Cx, &Advert)> {
    Box::new(|_, _| {})
}

/// A link's events, kept.
#[derive(Clone, Default)]
struct Probe {
    ready: Rc<Cell<bool>>,
    closed: Rc<RefCell<Option<String>>>,
    notes: Rc<RefCell<Vec<String>>>,
}

impl Probe {
    fn events(&self) -> GattEvents {
        let (r, c, n) = (self.ready.clone(), self.closed.clone(), self.notes.clone());
        GattEvents {
            on_ready: Some(Box::new(move |_| r.set(true))),
            on_notify: Some(Box::new(move |_, s, ch, v| n.borrow_mut().push(format!("{}/{}/{}", &s[4..8], &ch[4..8], String::from_utf8_lossy(v))))),
            on_closed: Some(Box::new(move |_, w| *c.borrow_mut() = Some(w.into()))),
        }
    }
    fn closed(&self) -> Option<String> {
        self.closed.borrow().clone()
    }
}

/// An operation's answer, kept.
fn answer() -> (Rc<RefCell<Option<Outcome>>>, Box<dyn FnOnce(&mut Cx, &Outcome)>) {
    let r: Rc<RefCell<Option<Outcome>>> = Rc::new(RefCell::new(None));
    let r2 = r.clone();
    (r, Box::new(move |_, o| *r2.borrow_mut() = Some(o.clone())))
}

fn mark_known(env: &Env, id: &str) {
    env.w.with_peer(id, |p| p.known = true);
}

// ---- the adapter ----

#[test]
fn power_follows_the_central_state() {
    let mut env = Env::new();
    assert_eq!(rdil_bt::power(), Power::On);
    assert_eq!(env.w.made.load(Ordering::Relaxed), 1);
    assert!(rdil_bt::has_access());
    assert!(!rdil_bt::request_power_on(&mut env.cx));
    assert!(rdil_bt::access_permissions().is_empty());
    assert!(rdil_bt::paired().is_empty());
    let seen: Rc<RefCell<Vec<Power>>> = Rc::default();
    let s = seen.clone();
    rdil_bt::on_power_changed(&mut env.cx, Some(Box::new(move |_, p| s.borrow_mut().push(p))));
    env.w.set_state(CentralState::PoweredOff);
    assert!(env.until(|| !seen.borrow().is_empty()));
    assert_eq!(*seen.borrow().last().unwrap(), Power::Off);
    assert_eq!(rdil_bt::power(), Power::Off);
    env.w.set_state(CentralState::Resetting);
    assert!(env.until(|| seen.borrow().len() >= 2));
    assert_eq!(*seen.borrow().last().unwrap(), Power::TurningOn);
    env.w.set_state(CentralState::PoweredOn);
    assert!(env.until(|| seen.borrow().len() >= 3));
    assert_eq!(*seen.borrow().last().unwrap(), Power::On);
    env.w.set_state(CentralState::Unsupported);
    assert!(env.until(|| rdil_bt::power() == Power::Unsupported));
}

#[test]
fn a_missing_usage_string_fails_every_call_and_never_makes_a_manager() {
    let mut env = Env::new();
    env.w.usage.store(false, Ordering::Relaxed);
    assert_eq!(rdil_bt::power(), Power::Unsupported);
    assert!(!rdil_bt::has_access());
    let granted = Rc::new(Cell::new(-1));
    let g2 = granted.clone();
    rdil_bt::request_access(&mut env.cx, Box::new(move |_, g| g2.set(i32::from(g))));
    let scan_why = unset();
    let s = rdil_bt::start_scan(&mut env.cx, ScanOptions::default(), ignore(), keep(&scan_why));
    let probe = Probe::default();
    let g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    let (op, done) = answer();
    g.read(&mut env.cx, "ffe0", "ffe1", done);
    assert!(env.until(|| granted.get() != -1 && *scan_why.borrow() != "unset" && probe.closed().is_some()));
    assert_eq!(granted.get(), 0);
    assert!(scan_why.borrow().contains("NSBluetoothAlwaysUsageDescription"));
    assert!(scan_why.borrow().contains("MacManifest.json"));
    assert_eq!(probe.closed().as_deref(), Some(scan_why.borrow().as_str()));
    assert!(!s.running());
    assert_eq!(g.state(), State::Closed);
    env.wait(50);
    // the read asked before the close is answered "disconnected", as every backend's
    assert!(op.borrow().as_ref().is_none_or(|o| o.error == "disconnected"));
    // TCC never saw a CBCentralManager
    assert_eq!(env.w.made.load(Ordering::Relaxed), 0);
}

#[test]
fn unauthorized_says_no_permission() {
    let mut env = Env::with(CentralState::Unauthorized);
    *lock(&env.w.auth) = Authorization::Denied;
    assert_eq!(rdil_bt::power(), Power::Off);
    assert!(!rdil_bt::has_access());
    let granted = Rc::new(Cell::new(-1));
    let g2 = granted.clone();
    rdil_bt::request_access(&mut env.cx, Box::new(move |_, g| g2.set(i32::from(g))));
    let scan_why = unset();
    let _s = rdil_bt::start_scan(&mut env.cx, ScanOptions::default(), ignore(), keep(&scan_why));
    let probe = Probe::default();
    let _g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    assert!(env.until(|| granted.get() != -1 && *scan_why.borrow() != "unset" && probe.closed().is_some()));
    assert_eq!(granted.get(), 0);
    assert!(scan_why.borrow().starts_with("no permission"));
    assert!(scan_why.borrow().contains("Privacy & Security"));
    assert_eq!(probe.closed().as_deref(), Some(scan_why.borrow().as_str()));
}

#[test]
fn request_access_answers_once_the_prompt_is_answered() {
    // the TCC prompt is up
    let mut env = Env::with(CentralState::Unknown);
    *lock(&env.w.auth) = Authorization::NotDetermined;
    assert_eq!(rdil_bt::power(), Power::Off);
    let granted = Rc::new(Cell::new(-1));
    let g2 = granted.clone();
    rdil_bt::request_access(&mut env.cx, Box::new(move |_, g| g2.set(i32::from(g))));
    env.wait(50);
    assert_eq!(granted.get(), -1);
    // the person said yes
    *lock(&env.w.auth) = Authorization::Allowed;
    env.w.set_state(CentralState::PoweredOn);
    assert!(env.until(|| granted.get() != -1));
    assert_eq!(granted.get(), 1);
    assert!(rdil_bt::has_access());
}

#[test]
fn powered_off_says_so() {
    let mut env = Env::with(CentralState::PoweredOff);
    assert_eq!(rdil_bt::power(), Power::Off);
    let scan_why = unset();
    let _s = rdil_bt::start_scan(&mut env.cx, ScanOptions::default(), ignore(), keep(&scan_why));
    let probe = Probe::default();
    let _g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    assert!(env.until(|| *scan_why.borrow() != "unset" && probe.closed().is_some()));
    assert_eq!(*scan_why.borrow(), "bluetooth is off");
    assert_eq!(probe.closed().as_deref(), Some("bluetooth is off"));
}

#[test]
fn classic_is_unsupported() {
    let mut env = Env::new();
    let why = unset();
    let _d = rdil_bt::start_discovery(&mut env.cx, Box::new(|_, _| {}), keep(&why));
    let rf = unset();
    let r2 = rf.clone();
    let r = rdil_bt::connect_rfcomm(&mut env.cx, "00:11:22:33:44:55", rdil_bt::RfcommOptions::default(), StreamEvents { on_closed: Some(Box::new(move |_, w| *r2.borrow_mut() = w.into())), ..Default::default() });
    assert!(env.until(|| *why.borrow() != "unset" && *rf.borrow() != "unset"));
    assert_eq!(*why.borrow(), "unsupported");
    assert_eq!(*rf.borrow(), "unsupported");
    assert!(!r.send(b"x"));
}

// ---- scanning ----

#[test]
fn a_scan_hears_adverts_and_stops() {
    let mut env = Env::new();
    let heard: Rc<RefCell<Vec<Advert>>> = Rc::default();
    let h = heard.clone();
    let stopped = unset();
    let o = ScanOptions { services: vec!["FFE0".into()], every_advert: true, duration_ms: 0, ..Default::default() };
    let s = rdil_bt::start_scan(&mut env.cx, o, Box::new(move |_, a| h.borrow_mut().push(a.clone())), keep(&stopped));
    assert!(env.until_log("scan:", 1));
    // the filter reaches CoreBluetooth
    assert_eq!(env.w.log_now()[0], "scan:ffe0");
    env.w.advertise(P1, -60);
    // 180d: CoreBluetooth's filter drops it
    env.w.advertise(P2, 0);
    assert!(env.until(|| !heard.borrow().is_empty()));
    {
        let a = &heard.borrow()[0];
        // Q16: the per-host identifier
        assert_eq!(a.address, P1);
        assert_eq!(a.name, "DILSENSOR-1");
        assert_eq!(a.rssi, -60);
        assert_eq!(a.manufacturer_id, 0x4c4b);
        assert_eq!(a.manufacturer_data, vec![1, 2, 3]);
        assert_eq!(a.services, vec!["0000ffe0-0000-1000-8000-00805f9b34fb".to_string()]);
    }
    // a repeat advert: the RSSI moves
    env.w.advertise(P1, -42);
    assert!(env.until(|| heard.borrow().len() >= 2));
    assert_eq!(heard.borrow().last().unwrap().rssi, -42);
    assert!(s.running());
    s.stop();
    s.stop();
    assert!(!s.running());
    assert!(env.until_log("stop", 1));
    env.w.advertise(P1, -10);
    env.wait(50);
    // nothing after stop(), and stop() is silent
    assert_eq!(heard.borrow().len(), 2);
    assert_eq!(*stopped.borrow(), "unset");
}

#[test]
fn scans_share_one_central_scan_and_filter_their_own() {
    let mut env = Env::new();
    let (a_heard, b_heard): (Rc<RefCell<Vec<String>>>, Rc<RefCell<Vec<String>>>) = (Rc::default(), Rc::default());
    let (ah, bh) = (a_heard.clone(), b_heard.clone());
    let a = rdil_bt::start_scan(&mut env.cx, ScanOptions { services: vec!["180d".into()], duration_ms: 0, ..Default::default() }, Box::new(move |_, x| ah.borrow_mut().push(x.name.clone())), Box::new(|_, _| {}));
    let b = rdil_bt::start_scan(&mut env.cx, ScanOptions { duration_ms: 0, ..Default::default() }, Box::new(move |_, x| bh.borrow_mut().push(x.name.clone())), Box::new(|_, _| {}));
    assert!(env.until_log("scan:", 2));
    // one scan has no filter: CoreBluetooth gets none
    assert_eq!(env.w.log_now().last().unwrap(), "scan:");
    env.w.advertise(P1, 0);
    env.w.advertise(P2, 0);
    assert!(env.until(|| b_heard.borrow().len() == 2 && a_heard.borrow().len() == 1));
    assert_eq!(a_heard.borrow()[0], "Watch");
    b.stop();
    assert!(env.until_log("scan:", 3));
    assert_eq!(env.w.log_now().last().unwrap(), "scan:180d");
    a.stop();
    assert!(env.until_log("stop", 1));
}

#[test]
fn a_scan_ends_after_its_duration_and_waits_for_the_adapter() {
    let mut env = Env::with(CentralState::Unknown);
    let stopped = unset();
    let heard = Rc::new(Cell::new(0));
    let h = heard.clone();
    let _s = rdil_bt::start_scan(&mut env.cx, ScanOptions { duration_ms: 400, ..Default::default() }, Box::new(move |_, _| h.set(h.get() + 1)), keep(&stopped));
    env.wait(50);
    // not before PoweredOn
    assert_eq!(env.w.count("scan:"), 0);
    env.w.set_state(CentralState::PoweredOn);
    assert!(env.until_log("scan:", 1));
    env.w.advertise(P2, 0);
    assert!(env.until(|| *stopped.borrow() != "unset"));
    assert_eq!(*stopped.borrow(), "");
    assert_eq!(heard.get(), 1);
    assert!(env.until_log("stop", 1));
}

// ---- GATT ----

#[test]
fn a_gatt_link_from_connect_to_notify() {
    let mut env = Env::new();
    mark_known(&env, P1);
    let probe = Probe::default();
    // lower case: the identifier is compared in either case
    let lower = P1.to_lowercase();
    let g = rdil_bt::connect_gatt(&mut env.cx, &lower, GattOptions::default(), probe.events());
    assert_eq!(g.state(), State::Connecting);
    assert_eq!(g.address(), lower);

    // operations asked before on_ready wait for it, and run in order
    let order: Rc<RefCell<Vec<String>>> = Rc::default();
    let (o1, o2, o3) = (order.clone(), order.clone(), order.clone());
    g.read(&mut env.cx, "ffe0", "ffe1", Box::new(move |_, r| o1.borrow_mut().push(format!("read:{}", if r.ok { String::from_utf8_lossy(&r.value).into_owned() } else { r.error.clone() }))));
    g.write(&mut env.cx, "ffe0", "ffe1", b"abc", WriteType::Default, Box::new(move |_, r| o2.borrow_mut().push(if r.ok { "w1".into() } else { format!("w1!{}", r.error) })));
    g.write(&mut env.cx, "ffe0", "ffe1", b"xyz", WriteType::NoResponse, Box::new(move |_, r| o3.borrow_mut().push(if r.ok { "w2".into() } else { format!("w2!{}", r.error) })));
    assert!(env.until(|| probe.ready.get()));
    assert_eq!(g.state(), State::Connected);
    assert!(env.until(|| order.borrow().len() == 3));
    assert_eq!(*order.borrow(), vec!["read:hello", "w1", "w2"]);
    // Default with a write-capable characteristic: with a response
    assert_eq!(env.w.count("write-req:abc"), 1);
    assert_eq!(env.w.count("write-cmd:xyz"), 1);
    // retrieve() knew it: no scan
    assert_eq!(env.w.count("scan:"), 0);
    // a read's value is not a notification
    assert!(probe.notes.borrow().is_empty());

    // the services, UUIDs in full, properties CoreBluetooth's
    assert_eq!(g.services().len(), 1);
    assert_eq!(g.services()[0].uuid, uuid("ffe0"));
    let c = g.find("ffe0", "0xFFE1").expect("ffe1");
    assert!(c.has(READ) && c.has(WRITE) && c.has(WRITE_NO_RESPONSE) && c.has(NOTIFY));
    assert!(!c.has(rdil_bt::INDICATE));
    assert_eq!(g.find("ffe0", "ffe2").map(|c| c.properties), Some(READ));
    assert!(g.find("ffe0", "ffe9").is_none());
    // maximumWriteValueLength(WithoutResponse) + 3
    assert_eq!(g.mtu(), 185);

    // an error from the device, a characteristic it does not have, a second characteristic
    let (wr, d1) = answer();
    let (nr, d2) = answer();
    let (r2, d3) = answer();
    g.write(&mut env.cx, "ffe0", "ffe1", b"FAIL", WriteType::WithResponse, d1);
    g.read(&mut env.cx, "ffe0", "ffe9", d2);
    g.read(&mut env.cx, "ffe0", "ffe2", d3);
    assert!(env.until(|| wr.borrow().is_some() && nr.borrow().is_some() && r2.borrow().is_some()));
    assert!(!wr.borrow().as_ref().unwrap().ok);
    assert_eq!(wr.borrow().as_ref().unwrap().error, "GATT status 3 (Writing is not permitted.)");
    assert_eq!(nr.borrow().as_ref().unwrap().error, "no such characteristic");
    assert_eq!(r2.borrow().as_ref().unwrap().value, b"second");
    // too long for one write without response: refused, not cut short
    let (lr, d) = answer();
    g.write(&mut env.cx, "ffe0", "ffe1", &[b'x'; 200], WriteType::NoResponse, d);
    assert!(env.until(|| lr.borrow().is_some()));
    assert!(!lr.borrow().as_ref().unwrap().ok && lr.borrow().as_ref().unwrap().error.contains("at most 182"));

    // MTU and RSSI
    let (mr, d1) = answer();
    let (rr, d2) = answer();
    g.request_mtu(&mut env.cx, 247, d1);
    g.read_rssi(&mut env.cx, d2);
    assert!(env.until(|| mr.borrow().is_some() && rr.borrow().is_some()));
    // what the system negotiated, not what was asked
    assert_eq!(mr.borrow().as_ref().map(|r| (r.ok, r.number)), Some((true, 185)));
    assert_eq!(rr.borrow().as_ref().map(|r| (r.ok, r.number)), Some((true, -60)));

    // notifications; a read-only characteristic cannot
    let (sr, d1) = answer();
    let (bad, d2) = answer();
    g.subscribe(&mut env.cx, "ffe0", "ffe1", true, d1);
    g.subscribe(&mut env.cx, "ffe0", "ffe2", true, d2);
    assert!(env.until(|| sr.borrow().is_some() && bad.borrow().is_some()));
    assert!(sr.borrow().as_ref().unwrap().ok);
    assert!(!bad.borrow().as_ref().unwrap().ok);
    env.w.notify(P1, 11, b"n1");
    env.w.notify(P1, 11, b"n2");
    assert!(env.until(|| probe.notes.borrow().len() == 2));
    assert_eq!(*probe.notes.borrow(), vec!["ffe0/ffe1/n1", "ffe0/ffe1/n2"]);
    let (ud, d) = answer();
    g.subscribe(&mut env.cx, "ffe0", "ffe1", false, d);
    assert!(env.until(|| ud.borrow().is_some()));
    env.w.notify(P1, 11, b"n3");
    env.wait(50);
    assert_eq!(probe.notes.borrow().len(), 2);

    // close(): the cancel goes out, and nothing is called after it
    let (after, d) = answer();
    g.read(&mut env.cx, "ffe0", "ffe1", d);
    g.close();
    g.close();
    assert_eq!(g.state(), State::Closed);
    assert!(env.until_log("disconnected:", 1));
    env.wait(50);
    assert!(after.borrow().is_none());
    assert!(probe.closed().is_none());
}

#[test]
fn a_write_without_response_waits_for_room() {
    let mut env = Env::new();
    mark_known(&env, P1);
    let probe = Probe::default();
    let g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    assert!(env.until(|| probe.ready.get()));
    // CoreBluetooth's queue is full
    env.w.with_peer(P1, |p| p.can_send = false);
    let done: Rc<RefCell<Vec<String>>> = Rc::default();
    let (a, b) = (done.clone(), done.clone());
    g.write(&mut env.cx, "ffe0", "ffe1", b"a", WriteType::NoResponse, Box::new(move |_, r| a.borrow_mut().push(if r.ok { "a".into() } else { r.error.clone() })));
    g.write(&mut env.cx, "ffe0", "ffe1", b"b", WriteType::NoResponse, Box::new(move |_, r| b.borrow_mut().push(if r.ok { "b".into() } else { r.error.clone() })));
    env.wait(80);
    assert!(done.borrow().is_empty());
    // nothing was handed over without room
    assert_eq!(env.w.count("dropped:"), 0);
    env.w.on_q(|w| {
        if let Some(p) = w.peers.get_mut(P1) {
            p.can_send = true;
        }
        // peripheralIsReadyToSendWriteWithoutResponse:
        if let Some(s) = w.sink {
            s.emit(Event::ReadyToWrite(P1.into()));
        }
    });
    assert!(env.until(|| done.borrow().len() == 2));
    assert_eq!(*done.borrow(), vec!["a", "b"]);
    assert_eq!(env.w.count("write-cmd:"), 2);
}

#[test]
fn a_device_that_drops_closes_the_link_and_fails_what_waits() {
    let mut env = Env::new();
    mark_known(&env, P1);
    let probe = Probe::default();
    let g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    assert!(env.until(|| probe.ready.get()));
    env.w.read_silent.store(true, Ordering::Relaxed);
    let res: Rc<RefCell<Vec<String>>> = Rc::default();
    for _ in 0..2 {
        let r = res.clone();
        g.read(&mut env.cx, "ffe0", "ffe1", Box::new(move |_, o| r.borrow_mut().push(if o.ok { "ok".into() } else { o.error.clone() })));
    }
    env.wait(30);
    env.w.drop_link(P1);
    assert!(env.until(|| probe.closed().is_some()));
    assert_eq!(probe.closed().as_deref(), Some("disconnected"));
    assert_eq!(g.state(), State::Closed);
    // each operation was answered once, "disconnected"
    assert_eq!(*res.borrow(), vec!["disconnected", "disconnected"]);
    // one after the drop still gets its one answer
    let (late, d) = answer();
    g.read(&mut env.cx, "ffe0", "ffe1", d);
    assert!(env.until(|| late.borrow().is_some()));
    assert_eq!(late.borrow().as_ref().unwrap().error, "disconnected");
}

#[test]
fn the_adapter_going_off_ends_links_and_scans() {
    let mut env = Env::new();
    mark_known(&env, P1);
    let probe = Probe::default();
    let _g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    assert!(env.until(|| probe.ready.get()));
    let scan_end = unset();
    let _s = rdil_bt::start_scan(&mut env.cx, ScanOptions::default(), ignore(), keep(&scan_end));
    assert!(env.until_log("scan:", 1));
    env.w.set_state(CentralState::PoweredOff);
    assert!(env.until(|| *scan_end.borrow() != "unset" && probe.closed().is_some()));
    assert_eq!(*scan_end.borrow(), "bluetooth is off");
    assert_eq!(probe.closed().as_deref(), Some("bluetooth is off"));
}

#[test]
fn an_operation_that_gets_no_answer_times_out() {
    let mut env = Env::new();
    mark_known(&env, P1);
    let probe = Probe::default();
    let g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions { op_timeout_ms: 100, ..Default::default() }, probe.events());
    assert!(env.until(|| probe.ready.get()));
    env.w.read_silent.store(true, Ordering::Relaxed);
    let (r, d) = answer();
    g.read(&mut env.cx, "ffe0", "ffe1", d);
    assert!(env.until(|| r.borrow().is_some()));
    assert_eq!(r.borrow().as_ref().unwrap().error, "timed out");
    // the next operation goes
    env.w.read_silent.store(false, Ordering::Relaxed);
    let (r2, d) = answer();
    g.read(&mut env.cx, "ffe0", "ffe2", d);
    assert!(env.until(|| r2.borrow().is_some()));
    assert_eq!(r2.borrow().as_ref().unwrap().value, b"second");
}

#[test]
fn a_failed_connect_is_retried() {
    let mut env = Env::new();
    mark_known(&env, P1);
    env.w.connect_failures.store(2, Ordering::Relaxed);
    let probe = Probe::default();
    let g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions { retries: 2, ..Default::default() }, probe.events());
    assert!(env.until(|| probe.ready.get()));
    assert_eq!(env.w.count("connect:"), 3);
    g.close();
    env.w.connect_failures.store(5, Ordering::Relaxed);
    let p2 = Probe::default();
    let _g2 = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions { retries: 1, ..Default::default() }, p2.events());
    assert!(env.until(|| p2.closed().is_some()));
    assert_eq!(p2.closed().as_deref(), Some("Failed to connect to the peripheral."));
}

// ---- Q16: per-host identifiers ----

#[test]
fn a_mac_address_matches_nothing() {
    let mut env = Env::new();
    let probe = Probe::default();
    let _g = rdil_bt::connect_gatt(&mut env.cx, "AA:BB:CC:DD:EE:FF", GattOptions::default(), probe.events());
    assert!(env.until(|| probe.closed().is_some()));
    let why = probe.closed().unwrap();
    assert!(why.starts_with("unknown device AA:BB:CC:DD:EE:FF"), "{why}");
    assert!(why.contains("per-host identifier"));
    assert_eq!(env.w.count("connect:"), 0);
}

#[test]
fn an_identifier_this_host_does_not_know_is_found_by_scanning() {
    // P1 is neither retrievable nor seen yet
    let mut env = Env::new();
    let probe = Probe::default();
    let _g = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), probe.events());
    assert!(env.until_log("scan:", 1));
    assert_eq!(env.w.count("connect:"), 0);
    // someone else
    env.w.advertise(P2, 0);
    env.wait(30);
    assert_eq!(env.w.count("connect:"), 0);
    env.w.advertise(P1, 0);
    assert!(env.until(|| probe.ready.get()));
    assert_eq!(env.w.count("connect:"), 1);
    // the hunt's scan ends with it
    assert!(env.until_log("stop", 1));

    // one that never shows up gives up at the connect timeout, with why
    let p2 = Probe::default();
    let _g2 = rdil_bt::connect_gatt(&mut env.cx, "6F1A2B3C-0000-4000-8000-0000000000FF", GattOptions { connect_timeout_ms: 150, ..Default::default() }, p2.events());
    assert!(env.until(|| p2.closed().is_some()));
    assert!(p2.closed().unwrap().starts_with("unknown device"));
}

#[test]
fn a_reconnect_right_after_close_waits_for_the_cancel() {
    let mut env = Env::new();
    mark_known(&env, P1);
    let p1 = Probe::default();
    let g1 = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), p1.events());
    assert!(env.until(|| p1.ready.get()));
    g1.close();
    let p2 = Probe::default();
    let _g2 = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), p2.events());
    assert!(env.until(|| p2.ready.get()));
    let seq: Vec<String> = env.w.log_now().into_iter().filter(|s| s.contains(P1)).map(|s| s.split(':').next().unwrap_or_default().to_string()).collect();
    // the cancel's answer arrived first, then the new connect went out
    assert_eq!(seq, vec!["connect", "cancel", "disconnected", "connect"]);
    assert!(p1.closed().is_none());
}

#[test]
fn a_cancel_answered_after_its_wait_does_not_end_the_next_link() {
    // The cancel's disconnect comes after the 1.5 s the new link waits for it: the new link
    // connects meanwhile, and the late answer is the old link's (dilc review 2026-11-04h).
    let mut env = Env::new();
    mark_known(&env, P1);
    env.w.cancel_delay_ms.store(2200, Ordering::Relaxed);
    let p1 = Probe::default();
    let g1 = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), p1.events());
    assert!(env.until(|| p1.ready.get()));
    g1.close();
    let p2 = Probe::default();
    let g2 = rdil_bt::connect_gatt(&mut env.cx, P1, GattOptions::default(), p2.events());
    assert!(env.until(|| p2.ready.get()));
    // the late answer
    assert!(env.until_log("disconnected:", 1));
    env.wait(50);
    assert!(p2.closed().is_none());
    assert_eq!(g2.state(), State::Connected);
    // a real drop of the new link still ends it (the fake's cancel cleared it)
    env.w.with_peer(P1, |p| p.connected = true);
    env.w.drop_link(P1);
    assert!(env.until(|| p2.closed().is_some()));
    assert_eq!(p2.closed().as_deref(), Some("disconnected"));
}

// ---- Link on top, unchanged ----

#[test]
fn link_finds_by_scan_and_reconnects_by_remembered_identifier() {
    let mut env = Env::new();
    let cfg = LinkConfig { name_prefix: "dilsensor".into(), scan_duration_ms: 3000, retry_delay_ms: 50, ..Default::default() };
    let readies = Rc::new(Cell::new(0));
    let notes: Rc<RefCell<Vec<String>>> = Rc::default();
    let drops: Rc<RefCell<Vec<String>>> = Rc::default();
    let (r, n, d) = (readies.clone(), notes.clone(), drops.clone());
    let ev = LinkEvents {
        on_ready: Some(Box::new(move |cx, g: Rc<dyn Gatt>| {
            if g.find("ffe0", "ffe1").is_none() {
                return false;
            }
            g.subscribe(cx, "ffe0", "ffe1", true, Box::new(|_, _| {}));
            r.set(r.get() + 1);
            true
        })),
        on_notify: Some(Box::new(move |_, _, _, v| n.borrow_mut().push(String::from_utf8_lossy(v).into_owned()))),
        on_disconnected: Some(Box::new(move |_, why| d.borrow_mut().push(why.into()))),
        ..Default::default()
    };
    let link = Link::create(cfg, ev);
    link.start(&mut env.cx);
    assert!(env.until_log("scan:", 1));
    assert!(link.scanning());
    // wrong name
    env.w.advertise(P2, 0);
    env.w.advertise(P1, 0);
    assert!(env.until(|| link.connected()));
    assert_eq!(readies.get(), 1);
    assert_eq!(link.device_address(), P1);
    assert_eq!(link.device_name(), "DILSENSOR-1");
    let w = env.w.clone();
    assert!(env.until(|| {
        let mut on = false;
        w.on_q(|s| on = s.peers[P1].svcs[0].chrs[0].notifying);
        on
    }));
    env.w.notify(P1, 11, b"t=200");
    assert!(env.until(|| notes.borrow().len() == 1));
    assert_eq!(notes.borrow()[0], "t=200");

    // the app saves the identifier; the device drops; Link finds it again by that
    // identifier, no scan needed
    link.set_remembered(&link.device_address());
    let scans_before = env.w.count("scan:");
    env.w.drop_link(P1);
    assert!(env.until(|| !drops.borrow().is_empty()));
    assert_eq!(drops.borrow()[0], "disconnected");
    assert!(env.until(|| link.connected()));
    assert_eq!(readies.get(), 2);
    assert_eq!(env.w.count("scan:"), scans_before);
    assert_eq!(env.w.count("connect:"), 2);
    env.w.notify(P1, 11, b"t=210");
    assert!(env.until(|| notes.borrow().len() == 2));

    link.stop();
    assert!(!link.connected());
    assert!(env.until_log("cancel:", 1));
}

#[test]
fn link_selector_lists_devices_and_connects_the_chosen_one() {
    let mut env = Env::new();
    let cfg = LinkConfig { retry_delay_ms: 50, ..Default::default() };
    let ev = LinkEvents { on_ready: Some(Box::new(|_, _| true)), ..Default::default() };
    let link = Link::create(cfg, ev);
    link.open_selector(&mut env.cx);
    link.start(&mut env.cx);
    assert!(env.until_log("scan:", 1));
    env.w.advertise(P1, 0);
    env.w.advertise(P2, 0);
    env.w.advertise(P1, 0);
    assert!(env.until(|| link.discovered().len() == 2));
    assert_eq!(link.discovered()[1].address, P2);
    // a device a scan returned is retrievable from then on
    link.connect_now(&mut env.cx, P2);
    assert!(env.until(|| link.connected()));
    assert_eq!(link.device_name(), "Watch");
    link.stop();
}
