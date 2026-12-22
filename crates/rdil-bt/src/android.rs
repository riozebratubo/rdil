//! Android (DIL's dil_bt_android.cpp): Bluetooth through DIL's own DilBluetooth.java
//! (java/dil, dexed by build.rs and loaded from memory). Java subclasses the callbacks and
//! calls the natives registered here, from binder threads; the natives copy what they get
//! and post it to the frame thread, where each scan, discovery, link and stream lives in
//! a registry by number. A GATT link keeps Android's rule of one operation at a time: a
//! queue, each operation with its timeout, status 133 retried, the MTU asked for between
//! the services and on_ready.

use crate::{AccessDone, Advert, Characteristic, Device, Discovery, Done, Gatt, GattEvents, GattOptions, Kind, NotifyFn, OnDevice, OnFound, OnStopped, Outcome, Power, Rfcomm, RfcommOptions, Scan, ScanMode, ScanOptions, Service, State, StreamEvents, WriteType, uuid};
use rdil_core::post::Poster;
use rdil_core::PostHost;
use rdil_sys::android::jni::{Arg, Env, Global, Native, NativeEnv, Obj, Val, take_thrown};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::CString;
use std::rc::{Rc, Weak};
use std::sync::{Mutex, OnceLock};

static BT_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bt.dex"));

const CTX: &str = "(Landroid/content/Context;";

/// Every static the bridge calls, with its signature: all there, or no bridge.
fn methods() -> Vec<(&'static str, String)> {
    vec![
        ("power", format!("{CTX})I")),
        ("requestEnable", "(Landroid/app/Activity;)Z".into()),
        ("watchPower", format!("{CTX})V")),
        ("bonded", format!("{CTX})[Ljava/lang/String;")),
        ("locationOff", format!("{CTX})Z")),
        ("startScan", format!("{CTX}J[Ljava/lang/String;IZ)Ljava/lang/Object;")),
        ("stopScan", format!("{CTX}Ljava/lang/Object;)V")),
        ("startDiscovery", format!("{CTX}J)Ljava/lang/Object;")),
        ("stopDiscovery", format!("{CTX}Ljava/lang/Object;)V")),
        ("gattConnect", format!("{CTX}JLjava/lang/String;Z)Ljava/lang/Object;")),
        ("discover", "(Ljava/lang/Object;)I".into()),
        ("read", "(Ljava/lang/Object;Ljava/lang/String;Ljava/lang/String;)I".into()),
        ("write", "(Ljava/lang/Object;Ljava/lang/String;Ljava/lang/String;[BI)I".into()),
        ("subscribe", "(Ljava/lang/Object;Ljava/lang/String;Ljava/lang/String;Z)I".into()),
        ("requestMtu", "(Ljava/lang/Object;I)I".into()),
        ("readRssi", "(Ljava/lang/Object;)I".into()),
        ("gattClose", "(Ljava/lang/Object;)V".into()),
        ("rfcommConnect", format!("{CTX}JLjava/lang/String;Ljava/lang/String;Z)Ljava/lang/Object;")),
        ("rfcommSend", "(Ljava/lang/Object;[B)V".into()),
        ("rfcommClose", "(Ljava/lang/Object;)V".into()),
    ]
}

fn cs(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

fn sig(name: &str) -> CString {
    cs(&methods().into_iter().find(|(n, _)| *n == name).map(|(_, s)| s).unwrap_or_default())
}

/// DilBluetooth, its natives registered: looked up once a process; asked again while
/// there is no activity yet.
fn class(env: &Env) -> Option<Obj> {
    static CLS: OnceLock<Mutex<Option<Option<Global>>>> = OnceLock::new();
    let m = CLS.get_or_init(Default::default);
    let mut c = m.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(g) = &*c {
        return g.as_ref().and_then(|g| env.local(g));
    }
    let a = rdil_sys::android::glue::activity()?;
    if BT_DEX.is_empty() {
        rdil_core::log::error("dil.bt", "no DilBluetooth dex in this build (no JDK when it was built)");
        *c = Some(None);
        return None;
    }
    let cls = env.dex_class(&a.object, a.sdk, BT_DEX, "dil.DilBluetooth", "dil_bt.dex");
    let ok = cls.as_ref().is_some_and(|cl| methods().iter().all(|(n, s)| env.has_static(cl, &cs(n), &cs(s))) && env.register(cl, &natives()));
    let _ = take_thrown();
    if !ok {
        rdil_core::log::error("dil.bt", "could not load dil.DilBluetooth, or a method it should have");
    }
    *c = Some(if ok { cls.as_ref().and_then(|cl| env.global(cl)) } else { None });
    if ok { cls } else { None }
}

struct Bridge {
    env: Env,
    cls: Obj,
    ctx: Obj,
}

fn bridge() -> Option<Bridge> {
    let env = Env::here()?;
    let a = rdil_sys::android::glue::activity()?;
    let ctx = env.local(&a.object)?;
    let cls = class(&env)?;
    Some(Bridge { env, cls, ctx })
}

impl Bridge {
    fn int(&self, name: &str, args: &[Val<'_>]) -> Option<i32> {
        let r = self.env.s_int(&self.cls, &cs(name), &sig(name), args);
        if take_thrown().is_some() { None } else { r }
    }
    fn boolean(&self, name: &str, args: &[Val<'_>]) -> Option<bool> {
        let r = self.env.s_boolean(&self.cls, &cs(name), &sig(name), args);
        if take_thrown().is_some() { None } else { r }
    }
    fn void(&self, name: &str, args: &[Val<'_>]) {
        self.env.s_void(&self.cls, &cs(name), &sig(name), args);
        let _ = take_thrown();
    }
    fn obj(&self, name: &str, args: &[Val<'_>]) -> Option<Obj> {
        let r = self.env.s_obj(&self.cls, &cs(name), &sig(name), args);
        if take_thrown().is_some() { None } else { r }
    }
    /// A start call's answer: the Java object, or (a String) why it could not.
    fn started(&self, r: Option<Obj>, otherwise: &str) -> Result<Global, String> {
        let Some(o) = r else { return Err(otherwise.to_string()) };
        if let Some(sc) = self.env.class(c"java/lang/String")
            && self.env.is_instance_of(&o, &sc)
        {
            return Err(self.env.text(&o));
        }
        self.env.global(&o).ok_or_else(|| otherwise.to_string())
    }
    fn strings_of(&self, a: &dyn rdil_sys::android::jni::Ref) -> Vec<String> {
        (0..self.env.array_len(a)).map(|i| self.env.element(a, i).map(|s| self.env.text(&s)).unwrap_or_default()).collect()
    }
}

// ---- the frame thread: its poster, the registries ----

static POSTER: Mutex<Option<Poster<Cx>>> = Mutex::new(None);

/// Keeps the frame thread's poster for the natives: the latest context to call in (a
/// test makes one context after another).
fn keep_poster(cx: &mut Cx) {
    *POSTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(PostHost::posted(cx).poster());
}

fn post(f: impl FnOnce(&mut Cx) + Send + 'static) {
    if let Some(p) = POSTER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        p.post(f);
    }
}

thread_local! {
    static NEXT: Cell<i64> = const { Cell::new(1) };
    static SCANS: RefCell<BTreeMap<i64, Weak<AScan>>> = const { RefCell::new(BTreeMap::new()) };
    static DISCOVERIES: RefCell<BTreeMap<i64, Weak<ADiscovery>>> = const { RefCell::new(BTreeMap::new()) };
    static GATTS: RefCell<BTreeMap<i64, Weak<AGatt>>> = const { RefCell::new(BTreeMap::new()) };
    static RFCOMMS: RefCell<BTreeMap<i64, Weak<ARfcomm>>> = const { RefCell::new(BTreeMap::new()) };
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

fn next_id() -> i64 {
    NEXT.with(|n| {
        let v = n.get();
        n.set(v + 1);
        v
    })
}

fn find<T>(map: &'static std::thread::LocalKey<RefCell<BTreeMap<i64, Weak<T>>>>, id: i64) -> Option<Rc<T>> {
    map.with(|m| m.borrow().get(&id).and_then(Weak::upgrade))
}

fn power_of(state: i32) -> Power {
    match state {
        10 => Power::Off,
        11 => Power::TurningOn,
        12 => Power::On,
        13 => Power::TurningOff,
        _ => Power::Unsupported,
    }
}

fn kind_of(t: i32) -> Kind {
    match t {
        1 => Kind::Classic,
        2 => Kind::Le,
        3 => Kind::Dual,
        _ => Kind::Unknown,
    }
}

/// A row's `parts` fields by tab; the last keeps any tabs of its own (a name).
fn split_tabs(row: &str, parts: usize) -> Vec<String> {
    let mut v: Vec<String> = row.splitn(parts, '\t').map(str::to_string).collect();
    v.resize(parts, String::new());
    v
}

// ---- the adapter ----

pub fn power() -> Power {
    bridge().and_then(|b| b.int("power", &[Val::L(&b.ctx)])).map_or(Power::Unsupported, power_of)
}

pub fn watch_power(cx: &mut Cx, on: bool) {
    keep_poster(cx);
    if !on || LISTENING.with(Cell::get) {
        return;
    }
    if let Some(b) = bridge() {
        b.void("watchPower", &[Val::L(&b.ctx)]);
        LISTENING.with(|l| l.set(true));
    }
}

pub fn request_power_on(cx: &mut Cx) -> bool {
    keep_poster(cx);
    bridge().and_then(|b| b.boolean("requestEnable", &[Val::L(&b.ctx)])).unwrap_or(false)
}

fn sdk() -> i32 {
    rdil_sys::android::glue::activity().map_or(0, |a| a.sdk)
}

pub fn access_permissions() -> Vec<String> {
    if sdk() >= 31 {
        vec!["android.permission.BLUETOOTH_SCAN".into(), "android.permission.BLUETOOTH_CONNECT".into()]
    } else {
        vec!["android.permission.ACCESS_FINE_LOCATION".into()]
    }
}

pub fn has_access() -> bool {
    access_permissions().iter().all(|p| rdil_host_android::permissions::has_permission(p))
}

pub fn request_access(cx: &mut Cx, done: AccessDone) {
    rdil_host_android::permissions::request_permissions(cx, &access_permissions(), done);
}

pub fn scan_needs_location_on() -> bool {
    bridge().and_then(|b| b.boolean("locationOff", &[Val::L(&b.ctx)])).unwrap_or(false)
}

pub fn paired() -> Vec<Device> {
    let Some(b) = bridge() else { return Vec::new() };
    let Some(rows) = b.obj("bonded", &[Val::L(&b.ctx)]) else { return Vec::new() };
    b.strings_of(&rows)
        .iter()
        .map(|row| {
            let f = split_tabs(row, 3);
            Device { address: f[0].clone(), kind: kind_of(f[1].parse().unwrap_or(0)), name: f[2].clone(), rssi: 0 }
        })
        .collect()
}

// ---- scans ----

struct AScan {
    id: i64,
    cb: RefCell<Option<Global>>,
    live: Cell<bool>,
    on_found: RefCell<Option<OnFound>>,
    on_stopped: RefCell<Option<OnStopped>>,
}

impl AScan {
    fn halt(&self) {
        if !self.live.replace(false) {
            return;
        }
        SCANS.with(|m| m.borrow_mut().remove(&self.id));
        if let Some(cb) = self.cb.borrow_mut().take()
            && let Some(b) = bridge()
            && let Some(o) = b.env.local(&cb)
        {
            b.void("stopScan", &[Val::L(&b.ctx), Val::L(&o)]);
        }
    }
    fn finish(&self, cx: &mut Cx, why: &str) {
        if !self.live.get() {
            return;
        }
        let done = self.on_stopped.borrow_mut().take();
        self.halt();
        if let Some(f) = done {
            f(cx, why);
        }
    }
}

impl Scan for AScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        self.on_stopped.borrow_mut().take();
        self.halt();
    }
}

impl Drop for AScan {
    fn drop(&mut self) {
        self.stop();
    }
}

fn scan_failure(code: i32) -> &'static str {
    match code {
        1 => "a scan is running already",
        2 => "the system could not register the app for scanning",
        3 => "internal error",
        4 => "this phone cannot scan",
        5 => "out of hardware resources",
        6 => "scanning too frequently",
        _ => "scan failed",
    }
}

fn scan_ended_later(cx: &mut Cx, id: i64, why: String) {
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if let Some(s) = find(&SCANS, id) {
            s.finish(cx, &why);
        }
    });
}

pub fn start_scan(cx: &mut Cx, options: ScanOptions, on_found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    keep_poster(cx);
    let id = next_id();
    let s = Rc::new(AScan { id, cb: RefCell::new(None), live: Cell::new(true), on_found: RefCell::new(Some(on_found)), on_stopped: RefCell::new(Some(on_stopped)) });
    SCANS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&s)));
    let Some(b) = bridge() else {
        scan_ended_later(cx, id, "unsupported".into());
        return s;
    };
    let services: Vec<String> = options.services.iter().map(|u| uuid(u)).collect();
    let mode = match options.mode {
        ScanMode::LowPower => 0,
        ScanMode::Balanced => 1,
        ScanMode::LowLatency => 2,
    };
    let Some(js) = b.env.strings(&services) else {
        scan_ended_later(cx, id, "could not scan".into());
        return s;
    };
    let r = b.obj("startScan", &[Val::L(&b.ctx), Val::J(id), Val::L(&js), Val::I(mode), Val::Z(options.every_advert)]);
    match b.started(r, "could not scan") {
        Ok(g) => *s.cb.borrow_mut() = Some(g),
        Err(why) => {
            scan_ended_later(cx, id, why);
            return s;
        }
    }
    if options.duration_ms > 0 {
        rdil_core::timer::after(cx, f64::from(options.duration_ms), move |cx| {
            if let Some(s) = find(&SCANS, id) {
                s.finish(cx, "");
            }
        });
    }
    s
}

/// Adverts waiting for the frame thread: the latest per (scan, address), one drain posted
/// at a time (DIL's g_adverts: a busy band costs one frame, not one per advert).
static PENDING: Mutex<(Vec<(i64, Advert)>, bool)> = Mutex::new((Vec::new(), false));
const ADVERTS_MAX: usize = 256;

fn drain_adverts(cx: &mut Cx) {
    let now = {
        let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        p.1 = false;
        std::mem::take(&mut p.0)
    };
    for (id, a) in now {
        let Some(s) = find(&SCANS, id) else { continue };
        if !s.live.get() {
            continue;
        }
        let f = s.on_found.borrow_mut().take();
        if let Some(mut f) = f {
            f(cx, &a);
            let mut slot = s.on_found.borrow_mut();
            if slot.is_none() {
                *slot = Some(f);
            }
        }
    }
}

// ---- discovery ----

/// The longest a discovery may run before it is ended here (Android's is ~12 s).
const DISCOVERY_LONGEST_MS: f64 = 30000.0;

struct ADiscovery {
    id: i64,
    receiver: RefCell<Option<Global>>,
    live: Cell<bool>,
    on_found: RefCell<Option<OnDevice>>,
    on_finished: RefCell<Option<OnStopped>>,
}

impl ADiscovery {
    fn halt(&self) {
        if !self.live.replace(false) {
            return;
        }
        DISCOVERIES.with(|m| m.borrow_mut().remove(&self.id));
        if let Some(r) = self.receiver.borrow_mut().take()
            && let Some(b) = bridge()
            && let Some(o) = b.env.local(&r)
        {
            b.void("stopDiscovery", &[Val::L(&b.ctx), Val::L(&o)]);
        }
    }
    fn finish(&self, cx: &mut Cx, why: &str) {
        if !self.live.get() {
            return;
        }
        let done = self.on_finished.borrow_mut().take();
        self.halt();
        if let Some(f) = done {
            f(cx, why);
        }
    }
}

impl Discovery for ADiscovery {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        self.on_finished.borrow_mut().take();
        self.halt();
    }
}

impl Drop for ADiscovery {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start_discovery(cx: &mut Cx, on_found: OnDevice, on_finished: OnStopped) -> Rc<dyn Discovery> {
    keep_poster(cx);
    let id = next_id();
    let d = Rc::new(ADiscovery { id, receiver: RefCell::new(None), live: Cell::new(true), on_found: RefCell::new(Some(on_found)), on_finished: RefCell::new(Some(on_finished)) });
    DISCOVERIES.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&d)));
    let fail = |cx: &mut Cx, why: String| {
        rdil_core::timer::after(cx, 0.0, move |cx| {
            if let Some(d) = find(&DISCOVERIES, id) {
                d.finish(cx, &why);
            }
        });
    };
    let Some(b) = bridge() else {
        fail(cx, "unsupported".into());
        return d;
    };
    let r = b.obj("startDiscovery", &[Val::L(&b.ctx), Val::J(id)]);
    match b.started(r, "could not start discovery") {
        Ok(g) => *d.receiver.borrow_mut() = Some(g),
        Err(why) => {
            fail(cx, why);
            return d;
        }
    }
    rdil_core::timer::after(cx, DISCOVERY_LONGEST_MS, move |cx| {
        if let Some(d) = find(&DISCOVERIES, id) {
            d.finish(cx, "");
        }
    });
    d
}

// ---- GATT ----

const STARTED: i32 = 0;
const NO_CHARACTERISTIC: i32 = 1;
const REFUSED: i32 = 2;
const NO_PERMISSION: i32 = 3;
const DONE: i32 = 9;
const RES_READ: i32 = 0;
const RES_WRITE: i32 = 1;
const RES_NOTIFY: i32 = 2;
const RES_DESCRIPTOR: i32 = 3;
const RES_MTU: i32 = 4;
const RES_RSSI: i32 = 5;
const STATE_DISCONNECTED: i32 = 0;
const STATE_CONNECTED: i32 = 2;

fn start_failure(rc: i32) -> &'static str {
    match rc {
        NO_CHARACTERISTIC => "no such characteristic",
        REFUSED => "the system refused it (busy, or the characteristic does not allow it)",
        NO_PERMISSION => "no permission",
        _ => "failed",
    }
}

fn gatt_status(status: i32) -> String {
    let what = match status {
        1 => "invalid handle",
        2 => "read not permitted",
        3 => "write not permitted",
        5 => "insufficient authentication",
        6 => "request not supported",
        7 => "invalid offset",
        8 => "connection timed out",
        13 => "invalid attribute length",
        15 => "insufficient encryption",
        19 => "the device disconnected",
        22 => "disconnected by the phone",
        34 => "link manager response timeout",
        62 => "the connection failed to establish",
        133 => "the connection failed",
        257 => "GATT failure",
        _ => "",
    };
    if what.is_empty() { format!("GATT status {status}") } else { format!("GATT status {status} ({what})") }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpKind {
    Read,
    Write,
    Subscribe,
    Mtu,
    Rssi,
}

struct Op {
    kind: OpKind,
    svc: String,
    chr: String,
    value: Vec<u8>,
    write_type: i32,
    on: bool,
    number: i32,
    done: Option<Done>,
}

struct Inner {
    opts: GattOptions,
    jg: Option<Global>,
    st: State,
    svcs: Vec<Service>,
    mtu: i32,
    attempts: i32,
    /// failed or closed: nothing more happens
    ended: bool,
    /// ended by close(): no callbacks at all
    by_app: bool,
    /// the MTU asked for between the services and on_ready
    setup_mtu: bool,
    ops: VecDeque<Op>,
    busy: bool,
    serial: u32,
}

struct AGatt {
    id: i64,
    addr: String,
    s: RefCell<Inner>,
    on_ready: RefCell<Option<Box<dyn FnMut(&mut Cx)>>>,
    on_notify: RefCell<Option<Box<NotifyFn>>>,
    on_closed: RefCell<Option<Box<dyn FnMut(&mut Cx, &str)>>>,
}

fn later_done(cx: &mut Cx, done: Done, r: Outcome) {
    let mut d = Some(done);
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if let Some(d) = d.take() {
            d(cx, &r);
        }
    });
}

impl AGatt {
    fn start_java(&self, cx: &mut Cx) {
        let Some(b) = bridge() else { return self.fail_later(cx, "unsupported") };
        let Some(ja) = b.env.jstring(&self.addr) else { return self.fail_later(cx, "could not connect") };
        let auto = self.s.borrow().opts.auto_connect;
        let r = b.obj("gattConnect", &[Val::L(&b.ctx), Val::J(self.id), Val::L(&ja), Val::Z(auto)]);
        match b.started(r, "could not connect") {
            Ok(g) => self.s.borrow_mut().jg = Some(g),
            Err(why) => self.fail_later(cx, &why),
        }
    }

    fn java_close(&self) {
        let jg = self.s.borrow_mut().jg.take();
        if let Some(jg) = jg
            && let Some(b) = bridge()
            && let Some(o) = b.env.local(&jg)
        {
            b.void("gattClose", &[Val::L(&o)]);
        }
    }

    fn fail_later(&self, cx: &mut Cx, why: &str) {
        let (id, why) = (self.id, why.to_string());
        rdil_core::timer::after(cx, 0.0, move |cx| {
            if let Some(g) = find(&GATTS, id) {
                g.fail(cx, &why);
            }
        });
    }

    fn fail(&self, cx: &mut Cx, why: &str) {
        let left = {
            let mut s = self.s.borrow_mut();
            if s.ended {
                return;
            }
            s.ended = true;
            s.st = State::Closed;
            s.busy = false;
            std::mem::take(&mut s.ops)
        };
        self.java_close();
        GATTS.with(|m| m.borrow_mut().remove(&self.id));
        for op in left {
            if let Some(d) = op.done {
                d(cx, &Outcome::failed("disconnected"));
            }
        }
        let f = self.on_closed.borrow_mut().take();
        if let Some(mut f) = f {
            f(cx, why);
        }
    }

    fn call_java_op(&self, op: &Op) -> i32 {
        let Some(b) = bridge() else { return REFUSED };
        let Some(jg) = self.s.borrow().jg.as_ref().and_then(|g| b.env.local(g)) else { return REFUSED };
        let r = match op.kind {
            OpKind::Mtu => b.int("requestMtu", &[Val::L(&jg), Val::I(op.number)]),
            OpKind::Rssi => b.int("readRssi", &[Val::L(&jg)]),
            _ => {
                let (Some(s), Some(c)) = (b.env.jstring(&op.svc), b.env.jstring(&op.chr)) else { return REFUSED };
                match op.kind {
                    OpKind::Read => b.int("read", &[Val::L(&jg), Val::L(&s), Val::L(&c)]),
                    OpKind::Subscribe => b.int("subscribe", &[Val::L(&jg), Val::L(&s), Val::L(&c), Val::Z(op.on)]),
                    _ => {
                        let Some(v) = b.env.bytes(&op.value) else { return REFUSED };
                        b.int("write", &[Val::L(&jg), Val::L(&s), Val::L(&c), Val::L(&v), Val::I(op.write_type)])
                    }
                }
            }
        };
        r.unwrap_or(REFUSED)
    }

    fn pump(&self, cx: &mut Cx) {
        loop {
            let rc = {
                let s = self.s.borrow();
                if s.ended || s.busy || s.st != State::Connected || s.ops.is_empty() {
                    return;
                }
                let op = s.ops.front().expect("an op");
                let probe = Op { kind: op.kind, svc: op.svc.clone(), chr: op.chr.clone(), value: op.value.clone(), write_type: op.write_type, on: op.on, number: op.number, done: None };
                drop(s);
                self.call_java_op(&probe)
            };
            if rc == STARTED {
                let (serial, ms) = {
                    let mut s = self.s.borrow_mut();
                    s.busy = true;
                    s.serial += 1;
                    (s.serial, s.opts.op_timeout_ms)
                };
                let id = self.id;
                rdil_core::timer::after(cx, f64::from(ms), move |cx| {
                    if let Some(g) = find(&GATTS, id) {
                        let due = {
                            let s = g.s.borrow();
                            s.busy && s.serial == serial
                        };
                        if due {
                            g.complete_front(cx, Outcome::failed("timed out"));
                        }
                    }
                });
                return;
            }
            let r = if rc == DONE { Outcome { ok: true, ..Default::default() } } else { Outcome::failed(start_failure(rc)) };
            let op = self.s.borrow_mut().ops.pop_front();
            if let Some(d) = op.and_then(|o| o.done) {
                later_done(cx, d, r);
            }
        }
    }

    fn complete_front(&self, cx: &mut Cx, r: Outcome) {
        let op = {
            let mut s = self.s.borrow_mut();
            s.busy = false;
            let op = s.ops.pop_front();
            if let Some(o) = &op
                && o.kind == OpKind::Mtu
                && r.ok
            {
                s.mtu = r.number;
            }
            op
        };
        if let Some(d) = op.and_then(|o| o.done) {
            d(cx, &r);
        }
        self.pump(cx);
    }

    fn enqueue(&self, cx: &mut Cx, op: Op) {
        let (ended, by_app) = {
            let s = self.s.borrow();
            (s.ended, s.by_app)
        };
        if ended {
            if !by_app && let Some(d) = op.done {
                later_done(cx, d, Outcome::failed("disconnected"));
            }
            return;
        }
        self.s.borrow_mut().ops.push_back(op);
        self.pump(cx);
    }

    fn op(kind: OpKind, svc: &str, chr: &str, done: Done) -> Op {
        Op { kind, svc: uuid(svc), chr: uuid(chr), value: Vec::new(), write_type: 2, on: false, number: 0, done: Some(done) }
    }

    fn on_state(&self, cx: &mut Cx, status: i32, state: i32) {
        let (ended, st, attempts, retries) = {
            let s = self.s.borrow();
            (s.ended, s.st, s.attempts, s.opts.retries)
        };
        if ended {
            return;
        }
        if state == STATE_CONNECTED && status == 0 {
            if st != State::Connecting {
                return;
            }
            let rc = bridge().and_then(|b| {
                let jg = self.s.borrow().jg.as_ref().and_then(|g| b.env.local(g))?;
                b.int("discover", &[Val::L(&jg)])
            });
            if rc != Some(STARTED) {
                self.fail(cx, &format!("could not discover services: {}", start_failure(rc.unwrap_or(REFUSED))));
            }
            return;
        }
        if state != STATE_DISCONNECTED && status == 0 {
            // connecting, disconnecting: on the way somewhere
            return;
        }
        if st == State::Connecting && status == 133 && attempts < retries {
            self.s.borrow_mut().attempts += 1;
            self.java_close();
            let id = self.id;
            rdil_core::timer::after(cx, 600.0, move |cx| {
                if let Some(g) = find(&GATTS, id)
                    && !g.s.borrow().ended
                {
                    g.start_java(cx);
                }
            });
            return;
        }
        let why = if st == State::Connected && (status == 0 || status == 19) { String::new() } else { gatt_status(status) };
        self.fail(cx, &why);
    }

    fn on_services(&self, cx: &mut Cx, status: i32, rows: Vec<String>) {
        {
            let s = self.s.borrow();
            if s.ended || s.st != State::Connecting {
                return;
            }
        }
        if status != 0 {
            return self.fail(cx, &format!("service discovery failed: {}", gatt_status(status)));
        }
        let mut svcs: Vec<Service> = Vec::new();
        for row in &rows {
            let f = split_tabs(row, 3);
            let su = uuid(&f[0]);
            if svcs.last().is_none_or(|l| l.uuid != su) {
                svcs.push(Service { uuid: su, characteristics: Vec::new() });
            }
            if !f[1].is_empty()
                && let Some(last) = svcs.last_mut()
            {
                last.characteristics.push(Characteristic { uuid: uuid(&f[1]), properties: f[2].trim().parse().unwrap_or(0) });
            }
        }
        let (mtu, op_ms) = {
            let mut s = self.s.borrow_mut();
            s.svcs = svcs;
            (s.opts.mtu, s.opts.op_timeout_ms)
        };
        if mtu > 0 {
            let rc = bridge().and_then(|b| {
                let jg = self.s.borrow().jg.as_ref().and_then(|g| b.env.local(g))?;
                b.int("requestMtu", &[Val::L(&jg), Val::I(mtu)])
            });
            if rc == Some(STARTED) {
                self.s.borrow_mut().setup_mtu = true;
                let id = self.id;
                rdil_core::timer::after(cx, f64::from(op_ms), move |cx| {
                    if let Some(g) = find(&GATTS, id) {
                        let was = std::mem::replace(&mut g.s.borrow_mut().setup_mtu, false);
                        if was {
                            g.become_ready(cx);
                        }
                    }
                });
                return;
            }
        }
        self.become_ready(cx);
    }

    fn become_ready(&self, cx: &mut Cx) {
        {
            let mut s = self.s.borrow_mut();
            if s.ended {
                return;
            }
            s.st = State::Connected;
        }
        let f = self.on_ready.borrow_mut().take();
        if let Some(mut f) = f {
            f(cx);
            let mut slot = self.on_ready.borrow_mut();
            if slot.is_none() {
                *slot = Some(f);
            }
        }
        self.pump(cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn on_result(&self, cx: &mut Cx, kind: i32, status: i32, svc: &str, chr: &str, value: Vec<u8>, number: i32) {
        if self.s.borrow().ended {
            return;
        }
        if kind == RES_NOTIFY {
            let f = self.on_notify.borrow_mut().take();
            if let Some(mut f) = f {
                f(cx, svc, chr, &value);
                let mut slot = self.on_notify.borrow_mut();
                if slot.is_none() {
                    *slot = Some(f);
                }
            }
            return;
        }
        if kind == RES_MTU && self.s.borrow().setup_mtu {
            {
                let mut s = self.s.borrow_mut();
                s.setup_mtu = false;
                if status == 0 {
                    s.mtu = number;
                }
            }
            return self.become_ready(cx);
        }
        {
            let s = self.s.borrow();
            // the answer to one that timed out already
            let Some(front) = s.ops.front() else { return };
            if !s.busy {
                return;
            }
            let want = match kind {
                RES_READ => OpKind::Read,
                RES_WRITE => OpKind::Write,
                RES_DESCRIPTOR => OpKind::Subscribe,
                RES_MTU => OpKind::Mtu,
                RES_RSSI => OpKind::Rssi,
                _ => return,
            };
            if front.kind != want {
                return;
            }
            if matches!(kind, RES_READ | RES_WRITE | RES_DESCRIPTOR) && (front.svc != svc || front.chr != chr) {
                return;
            }
        }
        let r = Outcome { ok: status == 0, value, number, error: if status == 0 { String::new() } else { gatt_status(status) } };
        self.complete_front(cx, r);
    }
}

impl Gatt for AGatt {
    fn state(&self) -> State {
        self.s.borrow().st
    }
    fn address(&self) -> String {
        self.addr.clone()
    }
    fn services(&self) -> Vec<Service> {
        self.s.borrow().svcs.clone()
    }
    fn mtu(&self) -> i32 {
        self.s.borrow().mtu
    }
    fn read(&self, cx: &mut Cx, service: &str, characteristic: &str, done: Done) {
        self.enqueue(cx, AGatt::op(OpKind::Read, service, characteristic, done));
    }
    fn write(&self, cx: &mut Cx, service: &str, characteristic: &str, value: &[u8], kind: WriteType, done: Done) {
        let mut op = AGatt::op(OpKind::Write, service, characteristic, done);
        op.value = value.to_vec();
        op.write_type = match kind {
            WriteType::NoResponse => 1,
            WriteType::WithResponse => 2,
            WriteType::Default => {
                let c = self.find(&op.svc, &op.chr);
                if c.is_some_and(|c| !c.has(crate::WRITE) && c.has(crate::WRITE_NO_RESPONSE)) { 1 } else { 2 }
            }
        };
        self.enqueue(cx, op);
    }
    fn subscribe(&self, cx: &mut Cx, service: &str, characteristic: &str, on: bool, done: Done) {
        let mut op = AGatt::op(OpKind::Subscribe, service, characteristic, done);
        op.on = on;
        self.enqueue(cx, op);
    }
    fn request_mtu(&self, cx: &mut Cx, mtu: i32, done: Done) {
        let mut op = AGatt::op(OpKind::Mtu, "", "", done);
        op.number = mtu;
        self.enqueue(cx, op);
    }
    fn read_rssi(&self, cx: &mut Cx, done: Done) {
        self.enqueue(cx, AGatt::op(OpKind::Rssi, "", "", done));
    }
    fn close(&self) {
        {
            let mut s = self.s.borrow_mut();
            if s.ended {
                return;
            }
            s.ended = true;
            s.by_app = true;
            s.st = State::Closed;
            s.ops.clear();
            s.busy = false;
        }
        self.java_close();
        GATTS.with(|m| m.borrow_mut().remove(&self.id));
    }
}

impl Drop for AGatt {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn connect_gatt(cx: &mut Cx, address: &str, options: GattOptions, events: GattEvents) -> Rc<dyn Gatt> {
    keep_poster(cx);
    let id = next_id();
    let g = Rc::new(AGatt {
        id,
        addr: address.to_string(),
        s: RefCell::new(Inner { opts: options, jg: None, st: State::Connecting, svcs: Vec::new(), mtu: 23, attempts: 0, ended: false, by_app: false, setup_mtu: false, ops: VecDeque::new(), busy: false, serial: 0 }),
        on_ready: RefCell::new(events.on_ready),
        on_notify: RefCell::new(events.on_notify),
        on_closed: RefCell::new(events.on_closed),
    });
    GATTS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&g)));
    if options.connect_timeout_ms > 0 {
        rdil_core::timer::after(cx, f64::from(options.connect_timeout_ms), move |cx| {
            if let Some(g) = find(&GATTS, id)
                && g.s.borrow().st == State::Connecting
            {
                g.fail(cx, "timed out");
            }
        });
    }
    g.start_java(cx);
    g
}

// ---- RFCOMM ----

struct ARfcomm {
    id: i64,
    link: RefCell<Option<Global>>,
    st: Cell<State>,
    ended: Cell<bool>,
    ev: RefCell<StreamEvents>,
}

impl ARfcomm {
    fn java_close(&self) {
        if let Some(l) = self.link.borrow_mut().take()
            && let Some(b) = bridge()
            && let Some(o) = b.env.local(&l)
        {
            b.void("rfcommClose", &[Val::L(&o)]);
        }
    }
    fn finish(&self, cx: &mut Cx, why: &str) {
        if self.ended.get() {
            return;
        }
        let f = self.ev.borrow_mut().on_closed.take();
        self.close();
        if let Some(mut f) = f {
            f(cx, why);
        }
    }
    fn on_stream(&self, cx: &mut Cx, kind: i32, data: Vec<u8>, message: String) {
        if self.ended.get() {
            return;
        }
        match kind {
            0 => {
                self.st.set(State::Connected);
                let f = self.ev.borrow_mut().on_connected.take();
                if let Some(mut f) = f {
                    f(cx);
                    let mut ev = self.ev.borrow_mut();
                    if ev.on_connected.is_none() {
                        ev.on_connected = Some(f);
                    }
                }
            }
            1 => {
                let f = self.ev.borrow_mut().on_data.take();
                if let Some(mut f) = f {
                    f(cx, &data);
                    let mut ev = self.ev.borrow_mut();
                    if ev.on_data.is_none() {
                        ev.on_data = Some(f);
                    }
                }
            }
            _ => self.finish(cx, &message),
        }
    }
}

impl Rfcomm for ARfcomm {
    fn state(&self) -> State {
        self.st.get()
    }
    fn send(&self, bytes: &[u8]) -> bool {
        if self.st.get() != State::Connected || bytes.is_empty() {
            return false;
        }
        let Some(b) = bridge() else { return false };
        let Some(l) = self.link.borrow().as_ref().and_then(|g| b.env.local(g)) else { return false };
        let Some(a) = b.env.bytes(bytes) else { return false };
        b.env.s_void(&b.cls, c"rfcommSend", &sig("rfcommSend"), &[Val::L(&l), Val::L(&a)]);
        take_thrown().is_none()
    }
    fn close(&self) {
        if self.ended.replace(true) {
            return;
        }
        self.st.set(State::Closed);
        self.java_close();
        RFCOMMS.with(|m| m.borrow_mut().remove(&self.id));
    }
}

impl Drop for ARfcomm {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn connect_rfcomm(cx: &mut Cx, address: &str, options: RfcommOptions, events: StreamEvents) -> Rc<dyn Rfcomm> {
    keep_poster(cx);
    let id = next_id();
    let r = Rc::new(ARfcomm { id, link: RefCell::new(None), st: Cell::new(State::Connecting), ended: Cell::new(false), ev: RefCell::new(events) });
    RFCOMMS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&r)));
    let fail = |cx: &mut Cx, why: String| {
        rdil_core::timer::after(cx, 0.0, move |cx| {
            if let Some(r) = find(&RFCOMMS, id) {
                r.finish(cx, &why);
            }
        });
    };
    let Some(b) = bridge() else {
        fail(cx, "unsupported".into());
        return r;
    };
    let (Some(ja), Some(ju)) = (b.env.jstring(address), b.env.jstring(&uuid(&options.uuid))) else {
        fail(cx, "could not connect".into());
        return r;
    };
    let l = b.obj("rfcommConnect", &[Val::L(&b.ctx), Val::J(id), Val::L(&ja), Val::L(&ju), Val::Z(options.secure)]);
    match b.started(l, "could not connect") {
        Ok(g) => *r.link.borrow_mut() = Some(g),
        Err(why) => {
            fail(cx, why);
            return r;
        }
    }
    if options.connect_timeout_ms > 0 {
        rdil_core::timer::after(cx, f64::from(options.connect_timeout_ms), move |cx| {
            if let Some(r) = find(&RFCOMMS, id)
                && r.st.get() == State::Connecting
            {
                r.finish(cx, "timed out");
            }
        });
    }
    r
}

// ---- the natives: copy, post ----

fn natives() -> [Native; 9] {
    [
        Native::new(c"nativePower", c"(I)V", n_power as extern "system" fn(_, _, _)),
        Native::new(c"nativeScanResult", c"(JLjava/lang/String;Ljava/lang/String;IZ[Ljava/lang/String;I[B)V", n_scan_result as extern "system" fn(_, _, _, _, _, _, _, _, _, _)),
        Native::new(c"nativeScanFailed", c"(JI)V", n_scan_failed as extern "system" fn(_, _, _, _)),
        Native::new(c"nativeFound", c"(JLjava/lang/String;Ljava/lang/String;II)V", n_found as extern "system" fn(_, _, _, _, _, _, _)),
        Native::new(c"nativeDiscoveryDone", c"(J)V", n_discovery_done as extern "system" fn(_, _, _)),
        Native::new(c"nativeGattState", c"(JII)V", n_gatt_state as extern "system" fn(_, _, _, _, _)),
        Native::new(c"nativeGattServices", c"(JI[Ljava/lang/String;)V", n_gatt_services as extern "system" fn(_, _, _, _, _)),
        Native::new(c"nativeGattResult", c"(JIILjava/lang/String;Ljava/lang/String;[BI)V", n_gatt_result as extern "system" fn(_, _, _, _, _, _, _, _, _)),
        Native::new(c"nativeStream", c"(JI[BLjava/lang/String;)V", n_stream as extern "system" fn(_, _, _, _, _, _)),
    ]
}

fn text(env: &Env, a: &Arg) -> String {
    if a.is_null() { String::new() } else { env.text(a) }
}

fn bytes(env: &Env, a: &Arg) -> Vec<u8> {
    if a.is_null() { Vec::new() } else { env.read_bytes(a, usize::MAX) }
}

fn strings(env: &Env, a: &Arg) -> Vec<String> {
    if a.is_null() {
        return Vec::new();
    }
    (0..env.array_len(a)).map(|i| env.element(a, i).map(|s| env.text(&s)).unwrap_or_default()).collect()
}

extern "system" fn n_power(_env: NativeEnv, _cls: Arg, state: i32) {
    let p = power_of(state);
    post(move |cx| crate::announce(cx, p));
}

#[allow(clippy::too_many_arguments)]
extern "system" fn n_scan_result(env: NativeEnv, _cls: Arg, id: i64, address: Arg, name: Arg, rssi: i32, connectable: u8, services: Arg, mfr: i32, mfr_data: Arg) {
    let env = env.env();
    let a = Advert {
        address: text(&env, &address),
        name: text(&env, &name),
        rssi,
        connectable: connectable != 0,
        services: strings(&env, &services).iter().map(|s| uuid(s)).collect(),
        manufacturer_id: mfr,
        manufacturer_data: bytes(&env, &mfr_data),
    };
    let posted = {
        let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = p.0.iter_mut().find(|(i, x)| *i == id && x.address == a.address) {
            slot.1 = a;
        } else {
            if p.0.len() >= ADVERTS_MAX {
                // the oldest waiting address goes
                p.0.remove(0);
            }
            p.0.push((id, a));
        }
        std::mem::replace(&mut p.1, true)
    };
    if !posted {
        post(drain_adverts);
    }
}

extern "system" fn n_scan_failed(_env: NativeEnv, _cls: Arg, id: i64, code: i32) {
    let why = scan_failure(code);
    post(move |cx| {
        if let Some(s) = find(&SCANS, id) {
            s.finish(cx, why);
        }
    });
}

extern "system" fn n_found(env: NativeEnv, _cls: Arg, id: i64, address: Arg, name: Arg, rssi: i32, kind: i32) {
    let env = env.env();
    let d = Device { address: text(&env, &address), name: text(&env, &name), rssi, kind: kind_of(kind) };
    post(move |cx| {
        if let Some(disc) = find(&DISCOVERIES, id)
            && disc.live.get()
        {
            let f = disc.on_found.borrow_mut().take();
            if let Some(mut f) = f {
                f(cx, &d);
                let mut slot = disc.on_found.borrow_mut();
                if slot.is_none() {
                    *slot = Some(f);
                }
            }
        }
    });
}

extern "system" fn n_discovery_done(_env: NativeEnv, _cls: Arg, id: i64) {
    post(move |cx| {
        if let Some(d) = find(&DISCOVERIES, id) {
            d.finish(cx, "");
        }
    });
}

extern "system" fn n_gatt_state(_env: NativeEnv, _cls: Arg, id: i64, status: i32, state: i32) {
    post(move |cx| {
        if let Some(g) = find(&GATTS, id) {
            g.on_state(cx, status, state);
        }
    });
}

extern "system" fn n_gatt_services(env: NativeEnv, _cls: Arg, id: i64, status: i32, rows: Arg) {
    let rows = strings(&env.env(), &rows);
    post(move |cx| {
        if let Some(g) = find(&GATTS, id) {
            g.on_services(cx, status, rows);
        }
    });
}

#[allow(clippy::too_many_arguments)]
extern "system" fn n_gatt_result(env: NativeEnv, _cls: Arg, id: i64, kind: i32, status: i32, service: Arg, characteristic: Arg, value: Arg, number: i32) {
    let env = env.env();
    let (svc, chr, v) = (uuid(&text(&env, &service)), uuid(&text(&env, &characteristic)), bytes(&env, &value));
    post(move |cx| {
        if let Some(g) = find(&GATTS, id) {
            g.on_result(cx, kind, status, &svc, &chr, v, number);
        }
    });
}

extern "system" fn n_stream(env: NativeEnv, _cls: Arg, id: i64, kind: i32, data: Arg, message: Arg) {
    let env = env.env();
    let (d, m) = (bytes(&env, &data), text(&env, &message));
    post(move |cx| {
        if let Some(r) = find(&RFCOMMS, id) {
            r.on_stream(cx, kind, d, m);
        }
    });
}
