//! CoreBluetooth's LE central (DIL's dil_bt_apple.mm, its CBCentral and delegate): one
//! CBCentralManager on a serial queue of the caller's, every delegate callback on that
//! queue, peripherals by their per-host identifier (the upper-case NSUUID string), GATT
//! services and characteristics by integer handles. What the delegate hears goes to the
//! sink as an [`Event`]; rdil-bt's hub turns those into its API.
//!
//! Every call is made on that queue. CoreBluetooth is opened at run time, so an app that
//! never touches Bluetooth does not load it.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::dl::Library;
use super::objc::{self, Id, Imp, Obj, Sel, msg, ns_string, sel, string_of};
use core::ffi::c_void;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// What a scan heard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdvertInfo {
    pub id: String,
    pub name: String,
    pub rssi: i32,
    pub connectable: bool,
    /// as CoreBluetooth writes them ("FFE0", or the full form)
    pub services: Vec<String>,
    pub manufacturer_id: i32,
    pub manufacturer_data: Vec<u8>,
}

/// A delegate callback, as the hub hears it. `error` is "" for success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// CBManagerState: 0 unknown, 1 resetting, 2 unsupported, 3 unauthorized, 4 off, 5 on
    State(i32),
    Advert(AdvertInfo),
    Connected(String),
    ConnectFailed(String, String),
    /// "" when the disconnect was ours
    Disconnected(String, String),
    /// (handle, uuid) of each
    Services(String, Vec<(u64, String)>, String),
    /// service handle; (handle, uuid, properties) of each
    Characteristics(String, u64, Vec<(u64, String, i32)>, String),
    /// a read's answer or a notification: CoreBluetooth does not say which
    Value(String, u64, Vec<u8>, String),
    Wrote(String, u64, String),
    NotifyState(String, u64, bool, String),
    Rssi(String, i32, String),
    ReadyToWrite(String),
}

struct Peer {
    p: Obj,
    services: BTreeMap<u64, Obj>,
    chars: BTreeMap<u64, Obj>,
}

struct Central {
    manager: Obj,
    delegate: Obj,
    sink: fn(Event),
    peers: BTreeMap<String, Peer>,
    next_handle: u64,
}

// SAFETY: used only on the hub's queue (every CoreBluetooth call and callback is made there).
unsafe impl Send for Central {}

static CENTRAL: Mutex<Option<Central>> = Mutex::new(None);

fn framework() -> bool {
    static L: OnceLock<bool> = OnceLock::new();
    *L.get_or_init(|| {
        let l = Library::open(&[c"/System/Library/Frameworks/CoreBluetooth.framework/CoreBluetooth"]);
        let ok = l.is_some();
        core::mem::forget(l);
        ok
    })
}

/// Whether the Info.plist has NSBluetoothAlwaysUsageDescription: without it TCC ends an
/// app that touches CoreBluetooth.
pub fn usage_present() -> bool {
    let _pool = objc::Pool::new();
    let b: Id = msg!(Id; objc::class(c"NSBundle"), "mainBundle");
    let v: Id = msg!(Id; b, "objectForInfoDictionaryKey:", ns_string("NSBluetoothAlwaysUsageDescription") => Id);
    !v.is_null() && objc::is_kind(v, c"NSString") && msg!(usize; v, "length") > 0
}

/// CBManager.authorization: 0 not determined, 1 restricted, 2 denied, 3 allowed (reading it
/// never prompts).
pub fn authorization() -> i32 {
    if !framework() {
        return 0;
    }
    let c = objc::class(c"CBManager");
    if c.is_null() {
        return 3;
    }
    msg!(isize; c, "authorization") as i32
}

fn with<R>(f: impl FnOnce(&mut Central) -> R) -> Option<R> {
    CENTRAL.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(f)
}

fn text(s: Id) -> String {
    if s.is_null() { String::new() } else { string_of(s) }
}

fn id_of(p: Id) -> String {
    if p.is_null() {
        return String::new();
    }
    let u: Id = msg!(Id; p, "identifier");
    text(msg!(Id; u, "UUIDString")).to_uppercase()
}

fn uuid_text(u: Id) -> String {
    if u.is_null() { String::new() } else { text(msg!(Id; u, "UUIDString")) }
}

fn error_of(e: Id) -> String {
    if e.is_null() {
        return String::new();
    }
    let what = text(msg!(Id; e, "localizedDescription"));
    let domain = text(msg!(Id; e, "domain"));
    let code: isize = msg!(isize; e, "code");
    if domain == "CBATTErrorDomain" {
        return format!("GATT status {code} ({what})");
    }
    if what.is_empty() { format!("{domain} {code}") } else { what }
}

fn bytes_of(d: Id) -> Vec<u8> {
    if d.is_null() {
        return Vec::new();
    }
    let n: usize = msg!(usize; d, "length");
    let p: *const u8 = msg!(*const u8; d, "bytes");
    if p.is_null() || n == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(p, n) }.to_vec() }
}

fn ns_data(b: &[u8]) -> Id {
    msg!(Id; objc::class(c"NSData"), "dataWithBytes:length:", b.as_ptr() => *const u8, b.len() => usize)
}

fn cbuuid(s: &str) -> Id {
    msg!(Id; objc::class(c"CBUUID"), "UUIDWithString:", ns_string(s) => Id)
}

fn number_bool(b: bool) -> Id {
    msg!(Id; objc::class(c"NSNumber"), "numberWithBool:", objc::yes(b) => objc::Bool)
}

fn dict1(k: &str, v: Id) -> Id {
    msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObject:forKey:", v => Id, ns_string(k) => Id)
}

fn emit(c: &Central, e: Event) {
    (c.sink)(e);
}

/// A peripheral's record, made the first time it is seen.
fn remember(c: &mut Central, p: Id) -> String {
    let id = id_of(p);
    c.peers.entry(id.clone()).or_insert_with(|| Peer { p: Obj::retain(p), services: BTreeMap::new(), chars: BTreeMap::new() });
    id
}

/// A long scan in a busy room returns thousands of peripherals: keep the ones in use.
fn prune(c: &mut Central) {
    if c.peers.len() < 1024 {
        return;
    }
    c.peers.retain(|_, x| msg!(isize; x.p.id(), "state") != 0 || !x.services.is_empty());
}

fn handle_of(c: &Central, id: &str, ch: Id) -> u64 {
    c.peers.get(id).and_then(|p| p.chars.iter().find(|(_, o)| o.id() == ch).map(|(h, _)| *h)).unwrap_or(0)
}

// ---- the delegate (the queue) ----

extern "C" fn d_state(_: Id, _: Sel, m: Id) {
    let st: isize = msg!(isize; m, "state");
    with(|c| {
        if st != 5 {
            // Off drops every connection and its GATT objects; below Off every peripheral
            // this manager handed out is invalid too and must be retrieved or scanned again.
            if st == 4 {
                for p in c.peers.values_mut() {
                    p.services.clear();
                    p.chars.clear();
                }
            } else {
                c.peers.clear();
            }
        }
        emit(c, Event::State(st as i32));
    });
}

const KEY_NAME: &str = "kCBAdvDataLocalName";
const KEY_CONNECTABLE: &str = "kCBAdvDataIsConnectable";
const KEY_SERVICES: &str = "kCBAdvDataServiceUUIDs";
const KEY_OVERFLOW: &str = "kCBAdvDataOverflowServiceUUIDs";
const KEY_MANUFACTURER: &str = "kCBAdvDataManufacturerData";

extern "C" fn d_discover(_: Id, _: Sel, _m: Id, p: Id, adv: Id, rssi: Id) {
    let get = |k: &str| -> Id { msg!(Id; adv, "objectForKey:", ns_string(k) => Id) };
    let local = get(KEY_NAME);
    let pname = text(msg!(Id; p, "name"));
    let mut a = AdvertInfo { name: if !local.is_null() && objc::is_kind(local, c"NSString") { text(local) } else { pname.clone() }, manufacturer_id: -1, connectable: true, ..AdvertInfo::default() };
    if a.name.is_empty() {
        a.name = pname;
    }
    let r = if rssi.is_null() { 0 } else { msg!(i32; rssi, "intValue") };
    a.rssi = if r == 127 { 0 } else { r };
    let conn = get(KEY_CONNECTABLE);
    if !conn.is_null() && objc::is_kind(conn, c"NSNumber") {
        a.connectable = objc::is(msg!(objc::Bool; conn, "boolValue"));
    }
    for k in [KEY_SERVICES, KEY_OVERFLOW] {
        let list = get(k);
        if list.is_null() || !objc::is_kind(list, c"NSArray") {
            continue;
        }
        for u in objc::array_items(list) {
            if objc::is_kind(u, c"CBUUID") {
                let s = uuid_text(u);
                if !a.services.contains(&s) {
                    a.services.push(s);
                }
            }
        }
    }
    let m = get(KEY_MANUFACTURER);
    if !m.is_null() && objc::is_kind(m, c"NSData") {
        let b = bytes_of(m);
        if b.len() >= 2 {
            a.manufacturer_id = i32::from(b[0]) | (i32::from(b[1]) << 8);
            a.manufacturer_data = b[2..].to_vec();
        }
    }
    with(|c| {
        prune(c);
        a.id = remember(c, p);
        emit(c, Event::Advert(a));
    });
}

extern "C" fn d_connected(_: Id, _: Sel, _m: Id, p: Id) {
    with(|c| emit(c, Event::Connected(id_of(p))));
}

extern "C" fn d_failed(_: Id, _: Sel, _m: Id, p: Id, e: Id) {
    let why = if e.is_null() { "connect failed".to_string() } else { error_of(e) };
    with(|c| emit(c, Event::ConnectFailed(id_of(p), why)));
}

extern "C" fn d_disconnected(_: Id, _: Sel, _m: Id, p: Id, e: Id) {
    let id = id_of(p);
    with(|c| {
        if let Some(x) = c.peers.get_mut(&id) {
            x.services.clear();
            x.chars.clear();
        }
        emit(c, Event::Disconnected(id, error_of(e)));
    });
}

extern "C" fn p_services(_: Id, _: Sel, p: Id, e: Id) {
    let id = id_of(p);
    with(|c| {
        let mut next = c.next_handle;
        let Some(x) = c.peers.get_mut(&id) else { return };
        x.services.clear();
        x.chars.clear();
        let mut list = Vec::new();
        if e.is_null() {
            for s in objc::array_items(msg!(Id; p, "services")) {
                x.services.insert(next, Obj::retain(s));
                list.push((next, uuid_text(msg!(Id; s, "UUID"))));
                next += 1;
            }
        }
        c.next_handle = next;
        emit(c, Event::Services(id, list, error_of(e)));
    });
}

extern "C" fn p_characteristics(_: Id, _: Sel, p: Id, s: Id, e: Id) {
    let id = id_of(p);
    with(|c| {
        let mut next = c.next_handle;
        let Some(x) = c.peers.get_mut(&id) else { return };
        let Some(sh) = x.services.iter().find(|(_, o)| o.id() == s).map(|(h, _)| *h) else { return };
        let mut list = Vec::new();
        if e.is_null() {
            for ch in objc::array_items(msg!(Id; s, "characteristics")) {
                x.chars.insert(next, Obj::retain(ch));
                let props: usize = msg!(usize; ch, "properties");
                list.push((next, uuid_text(msg!(Id; ch, "UUID")), (props & 0xff) as i32));
                next += 1;
            }
        }
        c.next_handle = next;
        emit(c, Event::Characteristics(id, sh, list, error_of(e)));
    });
}

extern "C" fn p_value(_: Id, _: Sel, p: Id, ch: Id, e: Id) {
    let id = id_of(p);
    let v = bytes_of(msg!(Id; ch, "value"));
    with(|c| {
        let h = handle_of(c, &id, ch);
        if h != 0 {
            emit(c, Event::Value(id, h, v, error_of(e)));
        }
    });
}

extern "C" fn p_wrote(_: Id, _: Sel, p: Id, ch: Id, e: Id) {
    let id = id_of(p);
    with(|c| {
        let h = handle_of(c, &id, ch);
        if h != 0 {
            emit(c, Event::Wrote(id, h, error_of(e)));
        }
    });
}

extern "C" fn p_notify_state(_: Id, _: Sel, p: Id, ch: Id, e: Id) {
    let id = id_of(p);
    let on = objc::is(msg!(objc::Bool; ch, "isNotifying"));
    with(|c| {
        let h = handle_of(c, &id, ch);
        if h != 0 {
            emit(c, Event::NotifyState(id, h, on, error_of(e)));
        }
    });
}

extern "C" fn p_rssi(_: Id, _: Sel, p: Id, rssi: Id, e: Id) {
    let r = if rssi.is_null() { 0 } else { msg!(i32; rssi, "intValue") };
    with(|c| emit(c, Event::Rssi(id_of(p), r, error_of(e))));
}

extern "C" fn p_ready(_: Id, _: Sel, p: Id) {
    with(|c| emit(c, Event::ReadyToWrite(id_of(p))));
}

fn delegate_class() -> objc::Class {
    static C: OnceLock<usize> = OnceLock::new();
    *C.get_or_init(|| {
        static MARK: u8 = 0;
        let name = std::ffi::CString::new(format!("RdilBtCentralDelegate_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
        let Some(mut b) = objc::ClassBuilder::new(&name, c"NSObject") else { return objc::class(&name) as usize };
        b.add_protocol(c"CBCentralManagerDelegate");
        b.add_protocol(c"CBPeripheralDelegate");
        macro_rules! m {
            ($s:literal, $f:expr, $t:literal) => {
                unsafe { b.add(sel!($s), core::mem::transmute::<*const (), Imp>($f as *const ()), $t) }
            };
        }
        m!("centralManagerDidUpdateState:", d_state as extern "C" fn(Id, Sel, Id), c"v@:@");
        m!("centralManager:didDiscoverPeripheral:advertisementData:RSSI:", d_discover as extern "C" fn(Id, Sel, Id, Id, Id, Id), c"v@:@@@@");
        m!("centralManager:didConnectPeripheral:", d_connected as extern "C" fn(Id, Sel, Id, Id), c"v@:@@");
        m!("centralManager:didFailToConnectPeripheral:error:", d_failed as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("centralManager:didDisconnectPeripheral:error:", d_disconnected as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("peripheral:didDiscoverServices:", p_services as extern "C" fn(Id, Sel, Id, Id), c"v@:@@");
        m!("peripheral:didDiscoverCharacteristicsForService:error:", p_characteristics as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("peripheral:didUpdateValueForCharacteristic:error:", p_value as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("peripheral:didWriteValueForCharacteristic:error:", p_wrote as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("peripheral:didUpdateNotificationStateForCharacteristic:error:", p_notify_state as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("peripheral:didReadRSSI:error:", p_rssi as extern "C" fn(Id, Sel, Id, Id, Id), c"v@:@@@");
        m!("peripheralIsReadyToSendWriteWithoutResponse:", p_ready as extern "C" fn(Id, Sel, Id), c"v@:@");
        b.register() as usize
    }) as objc::Class
}

// ---- the calls (the queue) ----

/// Makes the manager on `queue`; `sink` hears every event, on it. False when CoreBluetooth
/// is not there.
pub fn start(queue: super::queue::Queue, sink: fn(Event)) -> bool {
    if !framework() {
        return false;
    }
    let _pool = objc::Pool::new();
    let da: Id = msg!(Id; delegate_class(), "alloc");
    let d = Obj(msg!(Id; da, "init"));
    let opts = dict1("kCBInitOptionShowPowerAlert", number_bool(false));
    let a: Id = msg!(Id; objc::class(c"CBCentralManager"), "alloc");
    // the state callback can come during init: the record is there first
    *CENTRAL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Central { manager: Obj::NONE, delegate: Obj::NONE, sink, peers: BTreeMap::new(), next_handle: 1 });
    let m: Id = msg!(Id; a, "initWithDelegate:queue:options:", d.id() => Id, queue.raw() => *mut c_void, opts => Id);
    with(|c| {
        c.manager = Obj(m);
        c.delegate = d;
    });
    true
}

/// Lets the manager go: the scan stopped, every link cancelled, no event after.
pub fn shutdown() {
    let Some(c) = CENTRAL.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let _pool = objc::Pool::new();
    let m = c.manager.id();
    if !m.is_null() {
        if objc::is(msg!(objc::Bool; m, "isScanning")) {
            msg!((); m, "stopScan");
        }
        for x in c.peers.values() {
            msg!((); x.p.id(), "setDelegate:", core::ptr::null_mut::<c_void>() => Id);
            let st: isize = msg!(isize; x.p.id(), "state");
            if st == 1 || st == 2 {
                msg!((); m, "cancelPeripheralConnection:", x.p.id() => Id);
            }
        }
        msg!((); m, "setDelegate:", core::ptr::null_mut::<c_void>() => Id);
    }
}

/// Scans (allowing duplicates, so RSSI moves arrive); `services` (CBUUID strings) filters.
pub fn scan(services: &[String]) {
    let _pool = objc::Pool::new();
    with(|c| {
        let list: Vec<Id> = services.iter().map(|s| cbuuid(s)).filter(|u| !u.is_null()).collect();
        let l = if list.is_empty() { core::ptr::null_mut() } else { objc::ns_array(&list) };
        let opts = dict1("kCBScanOptionAllowDuplicates", number_bool(true));
        msg!((); c.manager.id(), "scanForPeripheralsWithServices:options:", l => Id, opts => Id);
    });
}

pub fn stop_scan() {
    with(|c| msg!((); c.manager.id(), "stopScan"));
}

/// Whether this host knows the peripheral (one a scan returned, or
/// retrievePeripheralsWithIdentifiers:), and its name.
pub fn retrieve(id: &str) -> Option<String> {
    let _pool = objc::Pool::new();
    with(|c| {
        if !c.peers.contains_key(id) {
            let a: Id = msg!(Id; objc::class(c"NSUUID"), "alloc");
            let u: Id = msg!(Id; a, "initWithUUIDString:", ns_string(id) => Id);
            if u.is_null() {
                return None;
            }
            let u = Obj(u);
            let found: Id = msg!(Id; c.manager.id(), "retrievePeripheralsWithIdentifiers:", objc::ns_array(&[u.id()]) => Id);
            let first = objc::array_items(found).into_iter().next()?;
            remember(c, first);
        }
        c.peers.get(id).map(|x| text(msg!(Id; x.p.id(), "name")))
    })
    .flatten()
}

fn peripheral(c: &Central, id: &str) -> Id {
    c.peers.get(id).map_or(core::ptr::null_mut(), |x| x.p.id())
}

fn characteristic(c: &Central, id: &str, h: u64) -> Id {
    c.peers.get(id).and_then(|x| x.chars.get(&h)).map_or(core::ptr::null_mut(), Obj::id)
}

pub fn connect(id: &str) {
    with(|c| {
        let p = peripheral(c, id);
        if p.is_null() {
            emit(c, Event::ConnectFailed(id.into(), "unknown device".into()));
            return;
        }
        msg!((); p, "setDelegate:", c.delegate.id() => Id);
        msg!((); c.manager.id(), "connectPeripheral:options:", p => Id, core::ptr::null_mut::<c_void>() => Id);
    });
}

pub fn cancel(id: &str) {
    with(|c| {
        let p = peripheral(c, id);
        if !p.is_null() {
            msg!((); c.manager.id(), "cancelPeripheralConnection:", p => Id);
        }
    });
}

pub fn discover_services(id: &str) {
    with(|c| {
        let p = peripheral(c, id);
        if !p.is_null() {
            msg!((); p, "discoverServices:", core::ptr::null_mut::<c_void>() => Id);
        }
    });
}

pub fn discover_characteristics(id: &str, service: u64) {
    with(|c| {
        let Some(x) = c.peers.get(id) else { return };
        if let Some(s) = x.services.get(&service) {
            msg!((); x.p.id(), "discoverCharacteristics:forService:", core::ptr::null_mut::<c_void>() => Id, s.id() => Id);
        }
    });
}

pub fn read(id: &str, h: u64) {
    with(|c| {
        let ch = characteristic(c, id, h);
        if ch.is_null() {
            emit(c, Event::Value(id.into(), h, Vec::new(), "no such characteristic".into()));
            return;
        }
        msg!((); peripheral(c, id), "readValueForCharacteristic:", ch => Id);
    });
}

/// CBCharacteristicWriteType: with a response 0, without 1.
pub fn write(id: &str, h: u64, value: &[u8], with_response: bool) {
    let _pool = objc::Pool::new();
    with(|c| {
        let ch = characteristic(c, id, h);
        if ch.is_null() {
            if with_response {
                emit(c, Event::Wrote(id.into(), h, "no such characteristic".into()));
            }
            return;
        }
        msg!((); peripheral(c, id), "writeValue:forCharacteristic:type:", ns_data(value) => Id, ch => Id, isize::from(!with_response) => isize);
    });
}

pub fn can_write_without_response(id: &str) -> bool {
    with(|c| {
        let p = peripheral(c, id);
        !p.is_null() && objc::is(msg!(objc::Bool; p, "canSendWriteWithoutResponse"))
    })
    .unwrap_or(false)
}

pub fn max_write(id: &str, with_response: bool) -> i32 {
    with(|c| {
        let p = peripheral(c, id);
        if p.is_null() { 20 } else { msg!(usize; p, "maximumWriteValueLengthForType:", isize::from(!with_response) => isize) as i32 }
    })
    .unwrap_or(20)
}

pub fn set_notify(id: &str, h: u64, on: bool) {
    with(|c| {
        let ch = characteristic(c, id, h);
        if ch.is_null() {
            emit(c, Event::NotifyState(id.into(), h, on, "no such characteristic".into()));
            return;
        }
        msg!((); peripheral(c, id), "setNotifyValue:forCharacteristic:", objc::yes(on) => objc::Bool, ch => Id);
    });
}

pub fn read_rssi(id: &str) {
    with(|c| {
        let p = peripheral(c, id);
        if p.is_null() {
            emit(c, Event::Rssi(id.into(), 0, "unknown device".into()));
            return;
        }
        msg!((); p, "readRSSI");
    });
}
