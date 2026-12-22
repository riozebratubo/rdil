//! Windows (DIL's dil_bt_win32.cpp): BLE through WinRT (rdil_sys::ble). The radio's power
//! polled every 2 s while someone listens; a scan is an advertisement watcher whose
//! adverts are filtered on WinRT's thread and posted; each GATT link runs on a worker
//! thread of its own (connect, discover, then one operation at a time), its answers
//! posted to the frame thread, where the handlers live in a registry by number -- a
//! posted closure carries only what is Send. Classic RFCOMM and discovery answer
//! "unsupported", as DIL's do.

use crate::filter::AdvertFilter;
use crate::{AccessDone, Advert, Device, Done, Gatt, GattEvents, GattOptions, NotifyFn, OnFound, OnStopped, Outcome, Power, Scan, ScanMode, ScanOptions, Service, State, WriteType, uuid};
use rdil_core::post::Poster;
use rdil_core::PostHost;
use rdil_sys::ble;
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

static NEXT: AtomicU64 = AtomicU64::new(1);

fn poster(cx: &mut Cx) -> Poster<Cx> {
    PostHost::posted(cx).poster()
}

pub fn address_string(a: u64) -> String {
    (0..6).rev().map(|i| format!("{:02X}", (a >> (i * 8)) & 0xFF)).collect::<Vec<_>>().join(":")
}

pub fn parse_address(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    parts.iter().try_fold(0u64, |acc, p| Some((acc << 8) | u64::from(u8::from_str_radix(p, 16).ok()?)))
}

// ---- power ----

fn state_power(s: Option<i32>) -> Power {
    match s {
        None => Power::Unsupported,
        Some(1) => Power::On,
        Some(_) => Power::Off,
    }
}

pub fn power() -> Power {
    state_power(ble::in_mta(ble::radio_state))
}

thread_local! {
    static WATCH: RefCell<Option<(rdil_core::timer::TimerHandle, Power)>> = const { RefCell::new(None) };
}

/// The 2-second poll while a listener is set (DIL: a second call replaces it, none stops it).
pub fn watch_power(cx: &mut Cx, on: bool) {
    if let Some((t, _)) = WATCH.with(|w| w.borrow_mut().take()) {
        rdil_core::TimerHost::timers(cx).cancel(t);
    }
    if !on {
        return;
    }
    let seen = power();
    let t = rdil_core::timer::every(cx, 2000.0, |cx| {
        let now = power();
        let changed = WATCH.with(|w| match w.borrow_mut().as_mut() {
            Some(slot) if slot.1 != now => {
                slot.1 = now;
                true
            }
            _ => false,
        });
        if changed {
            crate::announce(cx, now);
        }
    });
    WATCH.with(|w| *w.borrow_mut() = Some((t, seen)));
}

/// Whether a poll is running (tests: DIL's bt_win32_test).
pub fn watching() -> bool {
    WATCH.with(|w| w.borrow().is_some())
}

pub fn request_power_on(_cx: &mut Cx) -> bool {
    ble::in_mta(|| ble::set_radio(true))
}

pub fn request_access(cx: &mut Cx, done: AccessDone) {
    let mut d = Some(done);
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if let Some(d) = d.take() {
            d(cx, true);
        }
    });
}

pub fn access_permissions() -> Vec<String> {
    Vec::new()
}

pub fn has_access() -> bool {
    true
}

pub fn scan_needs_location_on() -> bool {
    false
}

/// Classic discovery and RFCOMM: "unsupported" on Windows, as DIL's.
pub use crate::none::{connect_rfcomm, start_discovery};

/// The paired LE devices (DIL's paired() on Windows: the device list's id ends with the
/// address, upper-cased here; kind Le; no signal strength).
pub fn paired() -> Vec<Device> {
    ble::in_mta(ble::paired_le)
        .into_iter()
        .map(|(id, name)| {
            let address = if id.len() >= 17 { id[id.len() - 17..].to_string() } else { id };
            Device { address: address.to_ascii_uppercase(), name, kind: crate::Kind::Le, rssi: 0 }
        })
        .collect()
}

/// "bluetooth is off" while the radio is (the words the API and the other backends use),
/// else what the call said.
fn off_or(why: &str) -> String {
    if power() == Power::Off { "bluetooth is off".to_string() } else { why.to_string() }
}

// ---- scans ----

struct ScanSide {
    on_found: OnFound,
    on_stopped: Option<OnStopped>,
}

struct GattSide {
    gatt: Weak<WinGatt>,
    on_ready: Option<Box<dyn FnMut(&mut Cx)>>,
    on_notify: Option<Box<NotifyFn>>,
    on_closed: Option<Box<dyn FnMut(&mut Cx, &str)>>,
    dones: HashMap<u64, Done>,
}

thread_local! {
    static SCANS: RefCell<HashMap<u64, ScanSide>> = RefCell::new(HashMap::new());
    static GATTS: RefCell<HashMap<u64, GattSide>> = RefCell::new(HashMap::new());
}

struct WinScan {
    id: u64,
    live: Cell<bool>,
    watcher: RefCell<Option<ble::Watcher>>,
}

impl WinScan {
    fn halt(&self) {
        self.live.set(false);
        if let Some(mut w) = self.watcher.borrow_mut().take() {
            ble::in_mta(move || w.stop());
        }
    }
}

impl Scan for WinScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        SCANS.with(|s| s.borrow_mut().remove(&self.id));
        self.halt();
    }
}

impl Drop for WinScan {
    fn drop(&mut self) {
        self.stop();
    }
}

fn scan_ended(cx: &mut Cx, id: u64, why: &str) {
    let side = SCANS.with(|s| s.borrow_mut().remove(&id));
    if let Some(f) = side.and_then(|s| s.on_stopped) {
        f(cx, why);
    }
}

fn error_words(err: i32) -> &'static str {
    match err {
        0 => "",
        1 => "bluetooth is off",
        5 | 7 => "bluetooth is disabled",
        6 => "bluetooth LE is not supported",
        _ => "scan failed",
    }
}

pub fn start_scan(cx: &mut Cx, options: ScanOptions, on_found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let s = Rc::new(WinScan { id, live: Cell::new(true), watcher: RefCell::new(None) });
    SCANS.with(|m| m.borrow_mut().insert(id, ScanSide { on_found, on_stopped: Some(on_stopped) }));
    let (p1, p2) = (poster(cx), poster(cx));
    let filter = Arc::new(AdvertFilter::new(options.every_advert));
    let services: Vec<String> = options.services.iter().map(|u| uuid(u)).collect();
    let active = options.mode != ScanMode::LowPower;
    let started = ble::in_mta(move || {
        ble::Watcher::start(
            active,
            &services,
            Box::new(move |r: ble::RawAdvert| {
                let mut a = Advert { address: address_string(r.address), name: r.name, rssi: i32::from(r.rssi), connectable: matches!(r.kind, 0 | 1 | 4), services: r.services, ..Default::default() };
                if let Some((mid, data)) = r.manufacturer {
                    a.manufacturer_id = i32::from(mid);
                    a.manufacturer_data = data;
                }
                if !filter.pass(&mut a) {
                    return;
                }
                p1.post(move |cx| {
                    let f = SCANS.with(|m| m.borrow_mut().get_mut(&id).map(|s| std::mem::replace(&mut s.on_found, Box::new(|_, _| {}))));
                    if let Some(mut f) = f {
                        f(cx, &a);
                        SCANS.with(|m| {
                            if let Some(s) = m.borrow_mut().get_mut(&id) {
                                s.on_found = f;
                            }
                        });
                    }
                });
            }),
            Box::new(move |err| {
                let why = error_words(err);
                p2.post(move |cx| scan_ended(cx, id, why));
            }),
        )
    });
    match started {
        Ok(w) => *s.watcher.borrow_mut() = Some(w),
        Err(why) => {
            s.live.set(false);
            let why = off_or(&why);
            rdil_core::timer::after(cx, 0.0, move |cx| scan_ended(cx, id, &why));
            return s;
        }
    }
    if options.duration_ms > 0 {
        let w = Rc::downgrade(&s);
        rdil_core::timer::after(cx, f64::from(options.duration_ms), move |cx| {
            let Some(s) = w.upgrade() else { return };
            if !s.live.get() {
                return;
            }
            s.halt();
            scan_ended(cx, s.id, "");
        });
    }
    s
}

// ---- GATT ----

enum Job {
    Read(String, u64),
    Write(String, Vec<u8>, bool, u64),
    Subscribe(String, String, String, bool, bool, u64),
}

struct WinGatt {
    id: u64,
    address: String,
    live: Arc<AtomicBool>,
    connected: Cell<bool>,
    services: RefCell<Vec<Service>>,
    mtu: Cell<i32>,
    jobs: Mutex<Option<Sender<Job>>>,
}

fn key_of(s: &str, c: &str) -> String {
    format!("{}|{}", uuid(s), uuid(c))
}

/// The frame thread's side of a posted answer.
fn finish(cx: &mut Cx, gid: u64, done: u64, r: Outcome) {
    let d = GATTS.with(|m| m.borrow_mut().get_mut(&gid).and_then(|g| g.dones.remove(&done)));
    if let Some(d) = d {
        d(cx, &r);
    }
}

fn closed(cx: &mut Cx, gid: u64, why: &str) {
    let side = GATTS.with(|m| m.borrow_mut().remove(&gid));
    let Some(mut side) = side else { return };
    // a link the radio took down says so, as a connect tried with it off does
    let why = off_or(why);
    if let Some(g) = side.gatt.upgrade() {
        g.live.store(false, Ordering::Relaxed);
        g.connected.set(false);
        g.jobs.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    // the operations still waiting each hear "disconnected"
    for (_, d) in side.dones.drain() {
        d(cx, &Outcome::failed("disconnected"));
    }
    if let Some(f) = side.on_closed.as_mut() {
        f(cx, &why);
    }
}

impl WinGatt {
    fn enqueue(&self, cx: &mut Cx, job: impl FnOnce(u64) -> Job, done: Done) {
        let did = NEXT.fetch_add(1, Ordering::Relaxed);
        let have = GATTS.with(|m| m.borrow_mut().get_mut(&self.id).map(|g| g.dones.insert(did, done)).is_some());
        if !have {
            return;
        }
        let sent = self.live.load(Ordering::Relaxed) && self.jobs.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|tx| tx.send(job(did)).is_ok());
        if !sent {
            let gid = self.id;
            rdil_core::timer::after(cx, 0.0, move |cx| finish(cx, gid, did, Outcome::failed("disconnected")));
        }
    }

    fn later(cx: &mut Cx, done: Done, r: Outcome) {
        let mut d = Some(done);
        rdil_core::timer::after(cx, 0.0, move |cx| {
            if let Some(d) = d.take() {
                d(cx, &r);
            }
        });
    }
}

impl Gatt for WinGatt {
    fn state(&self) -> State {
        if !self.live.load(Ordering::Relaxed) {
            State::Closed
        } else if self.connected.get() {
            State::Connected
        } else {
            State::Connecting
        }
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
        let k = key_of(service, characteristic);
        self.enqueue(cx, |d| Job::Read(k, d), done);
    }
    fn write(&self, cx: &mut Cx, service: &str, characteristic: &str, value: &[u8], kind: WriteType, done: Done) {
        let k = key_of(service, characteristic);
        let has_write = self.find(service, characteristic).is_some_and(|c| c.has(crate::WRITE));
        let no_response = kind == WriteType::NoResponse || (kind == WriteType::Default && !has_write);
        let v = value.to_vec();
        self.enqueue(cx, |d| Job::Write(k, v, no_response, d), done);
    }
    fn subscribe(&self, cx: &mut Cx, service: &str, characteristic: &str, on: bool, done: Done) {
        let k = key_of(service, characteristic);
        let notify = self.find(service, characteristic).is_some_and(|c| c.has(crate::NOTIFY));
        let (s, c) = (uuid(service), uuid(characteristic));
        self.enqueue(cx, |d| Job::Subscribe(k, s, c, on, notify, d), done);
    }
    fn request_mtu(&self, cx: &mut Cx, _mtu: i32, done: Done) {
        // Windows negotiates it itself: what it settled on
        WinGatt::later(cx, done, Outcome { ok: true, number: self.mtu.get(), ..Default::default() });
    }
    fn read_rssi(&self, cx: &mut Cx, done: Done) {
        WinGatt::later(cx, done, Outcome::failed("the signal strength of a connection is not available on Windows"));
    }
    fn close(&self) {
        self.live.store(false, Ordering::Relaxed);
        self.connected.set(false);
        GATTS.with(|m| m.borrow_mut().remove(&self.id));
        // the worker sees its queue end and lets go of the device
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

impl Drop for WinGatt {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn connect_gatt(cx: &mut Cx, address: &str, options: GattOptions, events: GattEvents) -> Rc<dyn Gatt> {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = channel::<Job>();
    let g = Rc::new(WinGatt { id, address: address.into(), live: Arc::new(AtomicBool::new(true)), connected: Cell::new(false), services: RefCell::new(Vec::new()), mtu: Cell::new(23), jobs: Mutex::new(Some(tx)) });
    GATTS.with(|m| m.borrow_mut().insert(id, GattSide { gatt: Rc::downgrade(&g), on_ready: events.on_ready, on_notify: events.on_notify, on_closed: events.on_closed, dones: HashMap::new() }));
    let Some(addr) = parse_address(address) else {
        rdil_core::timer::after(cx, 0.0, move |cx| closed(cx, id, "not a Bluetooth address"));
        return g;
    };
    let p = poster(cx);
    let live = g.live.clone();
    let _ = std::thread::Builder::new().name("rdil-bt-gatt".into()).spawn(move || {
        ble::enter_mta();
        let give_up = |why: String| p.post(move |cx| closed(cx, id, &why));
        let connect_ms = if options.connect_timeout_ms > 0 { options.connect_timeout_ms as u64 } else { 20000 };
        let op_ms = if options.op_timeout_ms > 0 { options.op_timeout_ms as u64 } else { 10000 };
        let pd = p.clone();
        let link = ble::GattLink::connect(addr, connect_ms, 1 + options.retries.max(0), Box::new(move || pd.post(move |cx| closed(cx, id, ""))));
        let mut link = match link {
            Ok(l) => l,
            Err(e) => return give_up(e),
        };
        let found = match link.discover(connect_ms) {
            Ok(s) => s,
            Err(e) => return give_up(e),
        };
        let mtu = link.mtu();
        if !live.load(Ordering::Relaxed) {
            return;
        }
        let services: Vec<Service> = found.into_iter().map(|s| Service { uuid: s.uuid, characteristics: s.characteristics.into_iter().map(|(u, props)| crate::Characteristic { uuid: u, properties: props }).collect() }).collect();
        p.post(move |cx| {
            let side = GATTS.with(|m| m.borrow_mut().get_mut(&id).map(|g| (g.gatt.clone(), g.on_ready.take())));
            let Some((w, ready)) = side else { return };
            if let Some(g) = w.upgrade() {
                *g.services.borrow_mut() = services;
                g.mtu.set(mtu);
                g.connected.set(true);
            }
            if let Some(mut f) = ready {
                f(cx);
                GATTS.with(|m| {
                    if let Some(g) = m.borrow_mut().get_mut(&id)
                        && g.on_ready.is_none()
                    {
                        g.on_ready = Some(f);
                    }
                });
            }
        });
        // one operation at a time, until the queue's sender goes (close)
        while let Ok(job) = rx.recv() {
            if !live.load(Ordering::Relaxed) {
                break;
            }
            let (did, r) = match job {
                Job::Read(k, d) => (d, match link.read(&k, op_ms) {
                    Ok(value) => Outcome { ok: true, value, ..Default::default() },
                    Err(e) => Outcome::failed(&e),
                }),
                Job::Write(k, v, nr, d) => (d, match link.write(&k, &v, nr, op_ms) {
                    Ok(()) => Outcome { ok: true, ..Default::default() },
                    Err(e) => Outcome::failed(&e),
                }),
                Job::Subscribe(k, s, c, on, notify, d) => {
                    let pn = p.clone();
                    let on_value = Box::new(move |v: Vec<u8>| {
                        let (s, c) = (s.clone(), c.clone());
                        pn.post(move |cx| {
                            let f = GATTS.with(|m| m.borrow_mut().get_mut(&id).and_then(|g| g.on_notify.take()));
                            if let Some(mut f) = f {
                                f(cx, &s, &c, &v);
                                GATTS.with(|m| {
                                    if let Some(g) = m.borrow_mut().get_mut(&id)
                                        && g.on_notify.is_none()
                                    {
                                        g.on_notify = Some(f);
                                    }
                                });
                            }
                        });
                    });
                    (d, match link.subscribe(&k, on, notify, on_value, op_ms) {
                        Ok(()) => Outcome { ok: true, ..Default::default() },
                        Err(e) => Outcome::failed(&e),
                    })
                }
            };
            p.post(move |cx| finish(cx, id, did, r));
        }
        drop(link);
    });
    g
}
