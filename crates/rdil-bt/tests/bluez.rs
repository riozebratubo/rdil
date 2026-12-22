//! DIL's dil/bt/test/bluez_test.cpp: the BlueZ backend against a mock org.bluez on a
//! private dbus-daemon -- power, scanning, a GATT link from connect to notify, errors, a
//! device that drops, and a bus that disappears. The backend's worker is the process's
//! one, so the cases take turns (LOCK), each from a reset.

#![cfg(all(target_os = "linux", not(target_os = "android")))]
// the mock spells its handlers out, as the crate does
#![allow(clippy::type_complexity)]

use rdil_bt::{Advert, Gatt, GattEvents, GattOptions, Kind, Outcome, Power, ScanOptions, State, WriteType, bluez, uuid};
use rdil_dbus::private_bus::PrivateBus;
use rdil_dbus::{Connection, Kind as MsgKind, Message, NAME_DO_NOT_QUEUE, NAME_PRIMARY_OWNER, Value};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const ADAPTER: &str = "/org/bluez/hci0";
const DEV: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";
const SVC: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF/service0010";
const CHR: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF/service0010/char0011";
const CHR2: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF/service0010/char0013";
const ADDR: &str = "AA:BB:CC:DD:EE:FF";

static LOCK: Mutex<()> = Mutex::new(());

fn pump_until(cx: &mut Cx, ms: u64, mut pred: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        rdil_core::post::run_posted(cx);
        rdil_core::timer::run_due_timers(cx);
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    pred()
}

fn until(cx: &mut Cx, pred: impl FnMut() -> bool) -> bool {
    pump_until(cx, 4000, pred)
}

fn pump_for(cx: &mut Cx, ms: u64) {
    pump_until(cx, ms, || false);
}

/// A private bus the backend is pointed at; the next case starts afresh.
struct Env {
    bus: Option<PrivateBus>,
    _turn: MutexGuard<'static, ()>,
}

impl Env {
    fn new() -> Option<Env> {
        let turn = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        bluez::reset();
        let bus = PrivateBus::start()?;
        bluez::set_bus_address(Some(&bus.address));
        Some(Env { bus: Some(bus), _turn: turn })
    }
    fn address(&self) -> String {
        self.bus.as_ref().map(|b| b.address.clone()).unwrap_or_default()
    }
    fn kill_bus(&mut self) {
        self.bus = None;
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        bluez::reset();
        bluez::set_bus_address(None);
    }
}

macro_rules! env_or_skip {
    () => {
        match Env::new() {
            Some(e) => e,
            None => {
                eprintln!("skipped: dbus-daemon could not be started");
                return;
            }
        }
    };
}

// ---- the mock ----

type Props = BTreeMap<String, Value>;

/// What a case sees of the mock, and the knobs it turns.
#[derive(Default)]
struct Obs {
    writes: Mutex<Vec<String>>,
    start_discovery: AtomicI32,
    stop_discovery: AtomicI32,
    connects: AtomicI32,
    disconnects: AtomicI32,
    power_sets: AtomicI32,
    connect_device: AtomicI32,
    discovery_filter_le: AtomicBool,
    /// ReadValue sleeps this long
    slow_ms: AtomicI32,
    /// GetManagedObjects sleeps this long (a BlueZ slow to answer)
    managed_ms: AtomicI32,
    /// Connect fails this many times first
    connect_failures: AtomicI32,
}

type MockCmd = Box<dyn FnOnce(&mut MockState) + Send>;

struct MockState {
    conn: Connection,
    objs: BTreeMap<String, BTreeMap<String, Props>>,
    notifying: bool,
    value: Vec<u8>,
    device_present: bool,
    timers: Vec<(Instant, Box<dyn FnOnce(&mut MockState)>)>,
    obs: Arc<Obs>,
}

fn dict(p: &Props) -> Value {
    Value::Array("{sv}".into(), p.iter().map(|(k, v)| Value::Entry(Box::new(Value::Str(k.clone())), Box::new(Value::variant(v.clone())))).collect())
}

fn props(list: Vec<(&str, Value)>) -> Props {
    list.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn strings(list: &[&str]) -> Value {
    Value::Array("s".into(), list.iter().map(|s| Value::Str((*s).into())).collect())
}

impl MockState {
    fn ifaces(&self, path: &str) -> Value {
        let all = self.objs.get(path).map(|o| o.iter().map(|(i, p)| Value::Entry(Box::new(Value::Str(i.clone())), Box::new(dict(p)))).collect()).unwrap_or_default();
        Value::Array("{sa{sv}}".into(), all)
    }
    fn managed(&self) -> Value {
        Value::Array("{oa{sa{sv}}}".into(), self.objs.keys().map(|p| Value::Entry(Box::new(Value::Path(p.clone())), Box::new(self.ifaces(p)))).collect())
    }
    fn changed(&mut self, path: &str, iface: &str, p: Props) {
        let o = self.objs.entry(path.into()).or_default().entry(iface.into()).or_default();
        for (k, v) in &p {
            o.insert(k.clone(), v.clone());
        }
        self.conn.send(Message::signal(path, "org.freedesktop.DBus.Properties", "PropertiesChanged", vec![Value::Str(iface.into()), dict(&p), Value::Array("s".into(), Vec::new())]));
    }
    fn added(&mut self, path: &str) {
        let ifaces = self.ifaces(path);
        self.conn.send(Message::signal("/", "org.freedesktop.DBus.ObjectManager", "InterfacesAdded", vec![Value::Path(path.into()), ifaces]));
    }
    fn later(&mut self, ms: u64, f: impl FnOnce(&mut MockState) + 'static) {
        self.timers.push((Instant::now() + Duration::from_millis(ms), Box::new(f)));
    }

    fn build(&mut self, with_paired_device: bool) {
        self.objs.entry(ADAPTER.into()).or_default().insert("org.bluez.Adapter1".into(), props(vec![("Powered", Value::Bool(true))]));
        if with_paired_device {
            let d = props(vec![("Address", Value::Str("11:22:33:44:55:66".into())), ("Name", Value::Str("Headset".into())), ("Paired", Value::Bool(true)), ("Class", Value::U32(0x240404))]);
            self.objs.entry("/org/bluez/hci0/dev_11_22_33_44_55_66".into()).or_default().insert("org.bluez.Device1".into(), d);
        }
    }

    fn make_gatt(&mut self) {
        let s = props(vec![("UUID", Value::Str("0000ffe0-0000-1000-8000-00805f9b34fb".into())), ("Device", Value::Path(DEV.into())), ("Primary", Value::Bool(true))]);
        self.objs.entry(SVC.into()).or_default().insert("org.bluez.GattService1".into(), s);
        let c = props(vec![
            ("UUID", Value::Str("0000ffe1-0000-1000-8000-00805f9b34fb".into())),
            ("Service", Value::Path(SVC.into())),
            ("Flags", strings(&["read", "write", "write-without-response", "notify"])),
            ("MTU", Value::U16(185)),
        ]);
        self.objs.entry(CHR.into()).or_default().insert("org.bluez.GattCharacteristic1".into(), c);
        let c2 = props(vec![("UUID", Value::Str("0000ffe2-0000-1000-8000-00805f9b34fb".into())), ("Service", Value::Path(SVC.into())), ("Flags", strings(&["read"]))]);
        self.objs.entry(CHR2.into()).or_default().insert("org.bluez.GattCharacteristic1".into(), c2);
        self.added(SVC);
        self.added(CHR);
        self.added(CHR2);
    }

    /// The answer's body, or the error's name and text.
    fn handle(&mut self, call: &Message) -> Result<Vec<Value>, (String, String)> {
        let (i, mem, path) = (call.interface.as_str(), call.member.as_str(), call.path.as_str());
        let o = &self.obs;
        match (i, mem) {
            ("org.freedesktop.DBus.ObjectManager", "GetManagedObjects") => {
                let ms = o.managed_ms.load(Ordering::Relaxed);
                if ms > 0 {
                    std::thread::sleep(Duration::from_millis(ms as u64));
                }
                return Ok(vec![self.managed()]);
            }
            ("org.freedesktop.DBus.Properties", "Set") if call.body.len() == 3 && path == ADAPTER && call.body[1].str() == Some("Powered") => {
                o.power_sets.fetch_add(1, Ordering::Relaxed);
                let v = call.body[2].unwrap().clone();
                self.changed(ADAPTER, "org.bluez.Adapter1", props(vec![("Powered", v)]));
                return Ok(Vec::new());
            }
            ("org.bluez.Adapter1", "SetDiscoveryFilter") => {
                let le = call.body.first().and_then(|d| d.get("Transport")).and_then(Value::str) == Some("le");
                o.discovery_filter_le.store(le, Ordering::Relaxed);
                return Ok(Vec::new());
            }
            ("org.bluez.Adapter1", "StartDiscovery") => {
                o.start_discovery.fetch_add(1, Ordering::Relaxed);
                return Ok(Vec::new());
            }
            ("org.bluez.Adapter1", "StopDiscovery") => {
                o.stop_discovery.fetch_add(1, Ordering::Relaxed);
                return Ok(Vec::new());
            }
            ("org.bluez.Adapter1", "ConnectDevice") => {
                o.connect_device.fetch_add(1, Ordering::Relaxed);
                return Err(("org.bluez.Error.NotSupported".into(), "no".into()));
            }
            ("org.bluez.Device1", "Connect") => {
                o.connects.fetch_add(1, Ordering::Relaxed);
                if o.connect_failures.load(Ordering::Relaxed) > 0 {
                    o.connect_failures.fetch_sub(1, Ordering::Relaxed);
                    return Err(("org.bluez.Error.Failed".into(), "le-connection-abort-by-local".into()));
                }
                self.changed(DEV, "org.bluez.Device1", props(vec![("Connected", Value::Bool(true))]));
                if !self.objs.contains_key(SVC) {
                    self.make_gatt();
                }
                self.later(30, |m| m.changed(DEV, "org.bluez.Device1", props(vec![("ServicesResolved", Value::Bool(true))])));
                return Ok(Vec::new());
            }
            ("org.bluez.Device1", "Disconnect") => {
                o.disconnects.fetch_add(1, Ordering::Relaxed);
                self.changed(DEV, "org.bluez.Device1", props(vec![("ServicesResolved", Value::Bool(false)), ("Connected", Value::Bool(false))]));
                return Ok(Vec::new());
            }
            _ => {}
        }
        if i == "org.bluez.GattCharacteristic1" && path == CHR {
            match mem {
                "ReadValue" => {
                    let ms = o.slow_ms.load(Ordering::Relaxed);
                    if ms > 0 {
                        std::thread::sleep(Duration::from_millis(ms as u64));
                    }
                    // BlueZ updates its cached Value and says so, before the reply
                    let v = self.value.clone();
                    self.changed(CHR, "org.bluez.GattCharacteristic1", props(vec![("Value", Value::Bytes(v.clone()))]));
                    return Ok(vec![Value::Bytes(v)]);
                }
                "WriteValue" if call.body.len() == 2 => {
                    let t = call.body[1].get("type").and_then(Value::str).unwrap_or("?").to_string();
                    let v = match &call.body[0] {
                        Value::Bytes(b) => b.clone(),
                        _ => Vec::new(),
                    };
                    o.writes.lock().unwrap().push(format!("{t}:{}", String::from_utf8_lossy(&v)));
                    if v == b"FAIL" {
                        return Err(("org.bluez.Error.NotPermitted".into(), "Write not permitted".into()));
                    }
                    self.value = v;
                    return Ok(Vec::new());
                }
                "StartNotify" => {
                    self.notifying = true;
                    return Ok(Vec::new());
                }
                "StopNotify" => {
                    self.notifying = false;
                    return Ok(Vec::new());
                }
                _ => {}
            }
        }
        if i == "org.bluez.GattCharacteristic1" && mem == "ReadValue" {
            return Ok(vec![Value::Bytes(b"second".to_vec())]);
        }
        Err(("org.freedesktop.DBus.Error.UnknownMethod".into(), mem.into()))
    }
}

/// A mock org.bluez: one adapter, one device with one service and two characteristics.
struct Mock {
    obs: Arc<Obs>,
    cmds: Arc<Mutex<VecDeque<MockCmd>>>,
    stop: Arc<AtomicBool>,
    th: Option<JoinHandle<()>>,
}

impl Mock {
    fn start(address: &str, paired_device: bool) -> Option<Mock> {
        let obs = Arc::new(Obs::default());
        let cmds: Arc<Mutex<VecDeque<MockCmd>>> = Arc::new(Mutex::new(VecDeque::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (a, o, c, s) = (address.to_string(), obs.clone(), cmds.clone(), stop.clone());
        let th = std::thread::spawn(move || {
            let Ok(mut conn) = Connection::open(&a) else { return tx.send(false).unwrap_or(()) };
            if conn.request_name("org.bluez", NAME_DO_NOT_QUEUE) != NAME_PRIMARY_OWNER {
                return tx.send(false).unwrap_or(());
            }
            let mut m = MockState { conn, objs: BTreeMap::new(), notifying: false, value: b"hello".to_vec(), device_present: false, timers: Vec::new(), obs: o };
            m.build(paired_device);
            let _ = tx.send(true);
            while !s.load(Ordering::Relaxed) {
                let now: Vec<MockCmd> = c.lock().unwrap().drain(..).collect();
                for f in now {
                    f(&mut m);
                }
                let t = Instant::now();
                let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut m.timers).into_iter().partition(|(at, _)| *at <= t);
                m.timers = keep;
                for (_, f) in due {
                    f(&mut m);
                }
                rdil_sys::linux::sys::readable(m.conn.fd(), 5);
                for call in m.conn.dispatch() {
                    if call.kind != MsgKind::Call {
                        continue;
                    }
                    let reply = match m.handle(&call) {
                        Ok(body) => Message::reply_to(&call, body),
                        Err((name, text)) => Message::error_to(&call, &name, &text),
                    };
                    m.conn.send(reply);
                }
                if !m.conn.connected() {
                    break;
                }
            }
        });
        if !rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false) {
            return None;
        }
        Some(Mock { obs, cmds, stop, th: Some(th) })
    }

    fn post(&self, f: impl FnOnce(&mut MockState) + Send + 'static) {
        self.cmds.lock().unwrap().push_back(Box::new(f));
    }

    /// The device as discovery hears it.
    fn advertise(&self, name: &str, rssi: i16) {
        let name = name.to_string();
        self.post(move |m| {
            if m.device_present {
                return m.changed(DEV, "org.bluez.Device1", props(vec![("RSSI", Value::I16(rssi))]));
            }
            m.device_present = true;
            let mfg = Value::Array("{qv}".into(), vec![Value::Entry(Box::new(Value::U16(0x4c4b)), Box::new(Value::variant(Value::Bytes(vec![1, 2, 3]))))]);
            let d = props(vec![
                ("Address", Value::Str(ADDR.into())),
                ("AddressType", Value::Str("public".into())),
                ("Name", Value::Str(name)),
                ("RSSI", Value::I16(rssi)),
                ("Connected", Value::Bool(false)),
                ("ServicesResolved", Value::Bool(false)),
                ("Paired", Value::Bool(false)),
                ("UUIDs", strings(&["0000ffe0-0000-1000-8000-00805f9b34fb"])),
                ("ManufacturerData", mfg),
            ]);
            m.objs.entry(DEV.into()).or_default().insert("org.bluez.Device1".into(), d);
            m.added(DEV);
        });
    }

    fn notify(&self, v: &str) {
        let v = v.as_bytes().to_vec();
        self.post(move |m| {
            if m.notifying {
                m.changed(CHR, "org.bluez.GattCharacteristic1", props(vec![("Value", Value::Bytes(v))]));
            }
        });
    }

    fn drop_link(&self) {
        self.post(|m| m.changed(DEV, "org.bluez.Device1", props(vec![("ServicesResolved", Value::Bool(false)), ("Connected", Value::Bool(false))])));
    }

    fn set_powered_remote(&self, on: bool) {
        self.post(move |m| m.changed(ADAPTER, "org.bluez.Adapter1", props(vec![("Powered", Value::Bool(on))])));
    }

    fn writes(&self) -> Vec<String> {
        self.obs.writes.lock().unwrap().clone()
    }

    fn count(&self, f: impl Fn(&Obs) -> &AtomicI32) -> i32 {
        f(&self.obs).load(Ordering::Relaxed)
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(th) = self.th.take() {
            let _ = th.join();
        }
    }
}

fn shared<T: Default>() -> Rc<RefCell<T>> {
    Rc::new(RefCell::new(T::default()))
}

fn unset() -> Rc<RefCell<String>> {
    Rc::new(RefCell::new("unset".to_string()))
}

fn keep(s: &Rc<RefCell<String>>) -> rdil_bt::OnStopped {
    let s = s.clone();
    Box::new(move |_, w| *s.borrow_mut() = w.to_string())
}

fn ignore_found() -> rdil_bt::OnFound {
    Box::new(|_, _| {})
}

fn connect(cx: &mut Cx, opt: GattOptions) -> (Rc<dyn Gatt>, Rc<Cell<bool>>, Rc<RefCell<String>>) {
    let (ready, closed) = (Rc::new(Cell::new(false)), unset());
    let (r, c) = (ready.clone(), closed.clone());
    let ev = GattEvents { on_ready: Some(Box::new(move |_| r.set(true))), on_notify: None, on_closed: Some(Box::new(move |_, w| *c.borrow_mut() = w.to_string())) };
    (rdil_bt::connect_gatt(cx, ADDR, opt, ev), ready, closed)
}

/// An Outcome slot and the Done that fills it.
fn answer() -> (Rc<RefCell<Option<Outcome>>>, rdil_bt::Done) {
    let slot: Rc<RefCell<Option<Outcome>>> = shared();
    let s = slot.clone();
    (slot, Box::new(move |_, r| *s.borrow_mut() = Some(r.clone())))
}

// ---- the cases ----

#[test]
fn power_and_paired_follow_the_adapter() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), true).expect("the mock bluez");
    // power() does not wait for BlueZ's first picture: it says so when it has come
    assert!(until(&mut cx, || rdil_bt::power() == Power::On));
    let p = rdil_bt::paired();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].name, "Headset");
    assert_eq!(p[0].address, "11:22:33:44:55:66");
    assert_eq!(p[0].kind, Kind::Classic);

    let seen: Rc<RefCell<Vec<Power>>> = shared();
    let s = seen.clone();
    rdil_bt::on_power_changed(&mut cx, Some(Box::new(move |_, x| s.borrow_mut().push(x))));
    mock.set_powered_remote(false);
    assert!(until(&mut cx, || !seen.borrow().is_empty()));
    assert_eq!(*seen.borrow().last().unwrap(), Power::Off);
    assert!(rdil_bt::request_power_on(&mut cx));
    assert!(until(&mut cx, || seen.borrow().len() >= 2));
    assert_eq!(*seen.borrow().last().unwrap(), Power::On);
    assert_eq!(mock.count(|o| &o.power_sets), 1);
    rdil_bt::on_power_changed(&mut cx, None);
}

// A machine with no adapter has bluetooth.service enabled but never started: D-Bus holds
// the call to org.bluez for as long as it tries to. power() must not wait for it.
#[test]
fn power_does_not_wait_for_a_slow_bluez() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), true).expect("the mock bluez");
    mock.obs.managed_ms.store(1500, Ordering::Relaxed);
    let seen: Rc<RefCell<Vec<Power>>> = shared();
    let s = seen.clone();
    rdil_bt::on_power_changed(&mut cx, Some(Box::new(move |_, x| s.borrow_mut().push(x))));

    let t0 = Instant::now();
    let first = rdil_bt::power();
    assert!(t0.elapsed() < Duration::from_millis(500), "power() returned at once, not after bluez answered");
    assert_eq!(first, Power::Unsupported);
    assert!(rdil_bt::paired().is_empty());

    // what is asked meanwhile waits for the picture, then goes through
    let scan = rdil_bt::start_scan(&mut cx, ScanOptions { duration_ms: 0, ..Default::default() }, ignore_found(), Box::new(|_, _| {}));
    assert!(pump_until(&mut cx, 6000, || !seen.borrow().is_empty()));
    assert_eq!(*seen.borrow().last().unwrap(), Power::On);
    assert_eq!(rdil_bt::power(), Power::On);
    assert!(scan.running());
    scan.stop();
    rdil_bt::on_power_changed(&mut cx, None);
}

#[test]
fn no_bluez_on_the_bus_is_unsupported() {
    let _env = env_or_skip!();
    let mut cx = Cx::new();
    assert_eq!(rdil_bt::power(), Power::Unsupported);
    // until the bus has said there is no bluez, the request waits for it; after, it is refused
    assert!(until(&mut cx, || !rdil_bt::request_power_on(&mut Cx::new())));
    let why = unset();
    let s = rdil_bt::start_scan(&mut cx, ScanOptions::default(), ignore_found(), keep(&why));
    assert!(until(&mut cx, || *why.borrow() != "unset"));
    assert_eq!(*why.borrow(), "no bluetooth adapter");
    assert!(!s.running());
}

#[test]
fn a_scan_hears_adverts_and_stops() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    let heard: Rc<RefCell<Vec<Advert>>> = shared();
    let stopped = unset();
    let h = heard.clone();
    // by default a repeat that says nothing new is dropped (a_scan_drops_repeats_that_say_nothing_new)
    let o = ScanOptions { services: vec!["ffe0".into()], every_advert: true, duration_ms: 0, ..Default::default() };
    let s = rdil_bt::start_scan(&mut cx, o, Box::new(move |_, a| h.borrow_mut().push(a.clone())), keep(&stopped));
    assert!(until(&mut cx, || mock.count(|o| &o.start_discovery) == 1));
    assert!(mock.obs.discovery_filter_le.load(Ordering::Relaxed));
    mock.advertise("DILSENSOR", -60);
    assert!(until(&mut cx, || !heard.borrow().is_empty()));
    {
        let a = &heard.borrow()[0];
        assert_eq!(a.address, ADDR);
        assert_eq!(a.name, "DILSENSOR");
        assert_eq!(a.rssi, -60);
        assert_eq!(a.manufacturer_id, 0x4c4b);
        assert_eq!(a.manufacturer_data, vec![1, 2, 3]);
        assert_eq!(a.services, vec![uuid("ffe0")]);
    }
    mock.advertise("DILSENSOR", -42); // a repeat advert: the RSSI moves
    assert!(until(&mut cx, || heard.borrow().len() >= 2));
    assert_eq!(heard.borrow().last().unwrap().rssi, -42);
    assert!(s.running());
    s.stop();
    s.stop();
    assert!(!s.running());
    assert!(until(&mut cx, || mock.count(|o| &o.stop_discovery) == 1));
    mock.advertise("DILSENSOR", -10);
    pump_for(&mut cx, 100);
    assert_eq!(heard.borrow().len(), 2, "nothing after stop()");
    assert_eq!(*stopped.borrow(), "unset", "stop() is silent");
}

#[test]
fn a_scan_drops_repeats_that_say_nothing_new() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    let heard = Rc::new(Cell::new(0));
    let h = heard.clone();
    let o = ScanOptions { services: vec!["ffe0".into()], duration_ms: 0, ..Default::default() };
    let s = rdil_bt::start_scan(&mut cx, o, Box::new(move |_, _| h.set(h.get() + 1)), Box::new(|_, _| {}));
    assert!(until(&mut cx, || mock.count(|o| &o.start_discovery) == 1));
    mock.advertise("DILSENSOR", -60);
    assert!(until(&mut cx, || heard.get() > 0));
    mock.advertise("DILSENSOR", -42); // only the RSSI moved: no frame for it
    pump_for(&mut cx, 200);
    assert_eq!(heard.get(), 1);
    s.stop();
}

#[test]
fn a_scan_filters_by_service_and_ends_after_its_duration() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    let heard = Rc::new(Cell::new(0));
    let stopped = unset();
    let h = heard.clone();
    // the mock device advertises ffe0 only
    let o = ScanOptions { services: vec!["180d".into()], duration_ms: 300, ..Default::default() };
    let _s = rdil_bt::start_scan(&mut cx, o, Box::new(move |_, _| h.set(h.get() + 1)), keep(&stopped));
    assert!(until(&mut cx, || mock.count(|o| &o.start_discovery) == 1));
    mock.advertise("DILSENSOR", -60);
    assert!(until(&mut cx, || *stopped.borrow() != "unset"));
    assert_eq!(*stopped.borrow(), "");
    assert_eq!(heard.get(), 0);
    assert!(until(&mut cx, || mock.count(|o| &o.stop_discovery) == 1));
}

#[test]
fn a_scan_with_the_adapter_off_says_so() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    mock.set_powered_remote(false);
    assert!(until(&mut cx, || rdil_bt::power() == Power::Off));
    let why = unset();
    let _s = rdil_bt::start_scan(&mut cx, ScanOptions::default(), ignore_found(), keep(&why));
    assert!(until(&mut cx, || *why.borrow() != "unset"));
    assert_eq!(*why.borrow(), "bluetooth is off");
}

#[test]
fn a_gatt_link_from_connect_to_notify() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    mock.advertise("DILSENSOR", -60);
    let (ready, notes, closed) = (Rc::new(Cell::new(false)), shared::<Vec<String>>(), unset());
    let (r, n, c) = (ready.clone(), notes.clone(), closed.clone());
    let ev = GattEvents {
        on_ready: Some(Box::new(move |_| r.set(true))),
        on_notify: Some(Box::new(move |_, s, ch, v| n.borrow_mut().push(format!("{s}/{ch}/{}", String::from_utf8_lossy(v))))),
        on_closed: Some(Box::new(move |_, w| *c.borrow_mut() = w.to_string())),
    };
    assert!(until(&mut cx, || rdil_bt::power() == Power::On));
    pump_for(&mut cx, 100); // the advert reaches the worker's picture
    let g = rdil_bt::connect_gatt(&mut cx, ADDR, GattOptions::default(), ev);
    assert_eq!(g.state(), State::Connecting);

    // operations asked before on_ready wait for it, and run in order
    let order = shared::<Vec<String>>();
    let (o1, o2, o3) = (order.clone(), order.clone(), order.clone());
    g.read(&mut cx, "ffe0", "ffe1", Box::new(move |_, r| o1.borrow_mut().push(format!("read:{}", if r.ok { String::from_utf8_lossy(&r.value).into_owned() } else { r.error.clone() }))));
    g.write(&mut cx, "ffe0", "ffe1", b"abc", WriteType::Default, Box::new(move |_, r| o2.borrow_mut().push(if r.ok { "w1".into() } else { format!("w1!{}", r.error) })));
    g.write(&mut cx, "ffe0", "ffe1", b"xyz", WriteType::NoResponse, Box::new(move |_, r| o3.borrow_mut().push(if r.ok { "w2".into() } else { format!("w2!{}", r.error) })));
    assert!(until(&mut cx, || ready.get()));
    assert_eq!(g.state(), State::Connected);
    assert!(until(&mut cx, || order.borrow().len() == 3));
    assert_eq!(*order.borrow(), vec!["read:hello", "w1", "w2"]);
    // Default with a write-capable characteristic: with response
    assert_eq!(mock.writes(), vec!["request:abc", "command:xyz"]);
    assert!(notes.borrow().is_empty(), "the read made BlueZ's cached Value move: that is not a notification");

    // the services, UUIDs in full, properties from the Flags
    assert_eq!(g.services().len(), 1);
    assert_eq!(g.services()[0].uuid, uuid("ffe0"));
    let c = g.find("ffe0", "0xFFE1").expect("ffe1");
    assert!(c.has(rdil_bt::READ) && c.has(rdil_bt::WRITE) && c.has(rdil_bt::WRITE_NO_RESPONSE) && c.has(rdil_bt::NOTIFY));
    assert!(!c.has(rdil_bt::INDICATE));
    assert_eq!(g.find("ffe0", "ffe2").map(|c| c.properties), Some(rdil_bt::READ));
    assert!(g.find("ffe0", "ffe9").is_none());
    assert_eq!(g.mtu(), 185);

    // an explicit write type, and an error from the device
    let (wr, d) = answer();
    g.write(&mut cx, "ffe0", "ffe1", b"FAIL", WriteType::WithResponse, d);
    assert!(until(&mut cx, || wr.borrow().is_some()));
    let w = wr.borrow().clone().unwrap();
    assert!(!w.ok && w.error.contains("NotPermitted"), "{}", w.error);
    // a characteristic the device does not have
    let (nr, d) = answer();
    g.read(&mut cx, "ffe0", "ffe9", d);
    assert!(until(&mut cx, || nr.borrow().is_some()));
    assert_eq!(nr.borrow().as_ref().unwrap().error, "no such characteristic");
    // a second characteristic, and the MTU and RSSI operations
    let (r2, d) = answer();
    g.read(&mut cx, "ffe0", "ffe2", d);
    assert!(until(&mut cx, || r2.borrow().is_some()));
    assert_eq!(r2.borrow().as_ref().unwrap().value, b"second");
    let ((mr, d1), (rr, d2)) = (answer(), answer());
    g.request_mtu(&mut cx, 247, d1);
    g.read_rssi(&mut cx, d2);
    assert!(until(&mut cx, || mr.borrow().is_some() && rr.borrow().is_some()));
    assert!(mr.borrow().as_ref().unwrap().ok);
    assert_eq!(mr.borrow().as_ref().unwrap().number, 185);
    assert!(rr.borrow().as_ref().unwrap().ok);
    assert_eq!(rr.borrow().as_ref().unwrap().number, -60);

    // notifications
    let (sr, d) = answer();
    g.subscribe(&mut cx, "ffe0", "ffe1", true, d);
    assert!(until(&mut cx, || sr.borrow().is_some()));
    assert!(sr.borrow().as_ref().unwrap().ok);
    mock.notify("n1");
    mock.notify("n2");
    assert!(until(&mut cx, || notes.borrow().len() == 2));
    let prefix = format!("{}/{}/", uuid("ffe0"), uuid("ffe1"));
    assert_eq!(*notes.borrow(), vec![format!("{prefix}n1"), format!("{prefix}n2")]);
    let (ur, d) = answer();
    g.subscribe(&mut cx, "ffe0", "ffe1", false, d);
    assert!(until(&mut cx, || ur.borrow().is_some()));
    mock.notify("n3");
    pump_for(&mut cx, 100);
    assert_eq!(notes.borrow().len(), 2);

    // close(): Disconnect goes out, and nothing is called after it
    let after_close = Rc::new(Cell::new(false));
    let ac = after_close.clone();
    g.read(&mut cx, "ffe0", "ffe1", Box::new(move |_, _| ac.set(true)));
    g.close();
    g.close();
    assert_eq!(g.state(), State::Closed);
    assert!(until(&mut cx, || mock.count(|o| &o.disconnects) == 1));
    pump_for(&mut cx, 100);
    assert!(!after_close.get());
    assert_eq!(*closed.borrow(), "unset");
}

#[test]
fn a_device_that_drops_closes_the_link_and_fails_what_waits() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    mock.advertise("DILSENSOR", -60);
    pump_for(&mut cx, 100);
    let (g, ready, closed) = connect(&mut cx, GattOptions::default());
    assert!(until(&mut cx, || ready.get()));
    mock.obs.slow_ms.store(300, Ordering::Relaxed);
    let res = shared::<Vec<String>>();
    for _ in 0..2 {
        let r = res.clone();
        g.read(&mut cx, "ffe0", "ffe1", Box::new(move |_, o| r.borrow_mut().push(if o.ok { "ok".into() } else { o.error.clone() })));
    }
    pump_for(&mut cx, 30);
    mock.drop_link();
    assert!(until(&mut cx, || *closed.borrow() != "unset"));
    assert_eq!(*closed.borrow(), "disconnected");
    assert_eq!(g.state(), State::Closed);
    pump_for(&mut cx, 500);
    // each operation was answered once, "disconnected", before on_closed; nothing after it
    let res = res.borrow();
    assert_eq!(res.len(), 2);
    // (the mock thread is busy in the slow read when the drop is posted, so the first may well have answered)
    assert!(res[0] == "ok" || res[0] == "disconnected", "{}", res[0]);
    assert_eq!(res[1], "disconnected");
}

#[test]
fn an_operation_that_gets_no_answer_times_out() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    mock.advertise("DILSENSOR", -60);
    pump_for(&mut cx, 100);
    let (g, ready, _) = connect(&mut cx, GattOptions { op_timeout_ms: 100, ..Default::default() });
    assert!(until(&mut cx, || ready.get()));
    mock.obs.slow_ms.store(600, Ordering::Relaxed);
    let (r, d) = answer();
    g.read(&mut cx, "ffe0", "ffe1", d);
    assert!(until(&mut cx, || r.borrow().is_some()));
    let r = r.borrow().clone().unwrap();
    assert!(!r.ok);
    assert_eq!(r.error, "timed out");
}

#[test]
fn an_unknown_device_fails_to_connect() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    let closed = unset();
    let c = closed.clone();
    let ev = GattEvents { on_closed: Some(Box::new(move |_, w| *c.borrow_mut() = w.to_string())), ..Default::default() };
    let _g = rdil_bt::connect_gatt(&mut cx, "01:02:03:04:05:06", GattOptions::default(), ev);
    assert!(until(&mut cx, || *closed.borrow() != "unset"));
    assert!(closed.borrow().contains("unknown device"), "{}", closed.borrow());
    assert_eq!(mock.count(|o| &o.connect_device), 1, "BlueZ was asked to make it, and refused");
}

#[test]
fn a_bus_that_disappears_ends_scans_and_links() {
    let mut env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    mock.advertise("DILSENSOR", -60);
    pump_for(&mut cx, 100);
    let (_g, ready, link_end) = connect(&mut cx, GattOptions::default());
    assert!(until(&mut cx, || ready.get()));
    let scan_end = unset();
    let _s = rdil_bt::start_scan(&mut cx, ScanOptions { duration_ms: 0, ..Default::default() }, ignore_found(), keep(&scan_end));
    assert!(until(&mut cx, || mock.count(|o| &o.start_discovery) == 1));
    assert_eq!(rdil_bt::power(), Power::On);

    env.kill_bus();
    assert!(until(&mut cx, || *scan_end.borrow() != "unset" && *link_end.borrow() != "unset"));
    assert_eq!(*scan_end.borrow(), "the bluetooth service went away");
    assert_eq!(*link_end.borrow(), "the bluetooth service went away");
    assert!(until(&mut cx, || rdil_bt::power() == Power::Unsupported));
    // a new scan says why instead of hanging
    let why = unset();
    let _s2 = rdil_bt::start_scan(&mut cx, ScanOptions::default(), ignore_found(), keep(&why));
    assert!(until(&mut cx, || *why.borrow() != "unset"));
    let w = why.borrow().clone();
    assert!(w == "bluetooth service unavailable" || w == "no bluetooth adapter", "{w}");
    drop(mock);
}

#[test]
fn a_failed_connect_is_retried_and_then_reported() {
    let env = env_or_skip!();
    let mut cx = Cx::new();
    let mock = Mock::start(&env.address(), false).expect("the mock bluez");
    mock.advertise("DILSENSOR", -60);
    pump_for(&mut cx, 100);
    {
        // GattOptions::retries is 2: the third attempt connects
        mock.obs.connect_failures.store(2, Ordering::Relaxed);
        let (g, ready, _) = connect(&mut cx, GattOptions::default());
        assert!(until(&mut cx, || ready.get()));
        assert_eq!(mock.count(|o| &o.connects), 3);
        g.close();
        assert!(until(&mut cx, || mock.count(|o| &o.disconnects) == 1));
    }
    {
        mock.obs.connect_failures.store(10, Ordering::Relaxed);
        let (_g, _, closed) = connect(&mut cx, GattOptions::default());
        assert!(until(&mut cx, || *closed.borrow() != "unset"));
        assert!(closed.borrow().contains("le-connection-abort-by-local"), "{}", closed.borrow());
        assert_eq!(mock.count(|o| &o.connects), 6, "three more attempts");
    }
}
