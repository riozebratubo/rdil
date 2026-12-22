//! Bluetooth LE through WinRT's raw ABI (DIL's dil_bt_win32.cpp's calls, R14i): the
//! radio, the advertisement watcher, and a GATT link (device, services, characteristics,
//! read / write / notify, the session's PDU size). Slots and IIDs from the SDK's
//! windows.devices.{radios,bluetooth,bluetooth.advertisement,
//! bluetooth.genericattributeprofile}.h and windows.storage.streams.h (tools/winrt/iface.py;
//! the handlers' IIDs are the headers' `__declspec(uuid)` specializations).
//!
//! Every call here wants a thread in the multithreaded apartment: [`in_mta`] runs one on a
//! helper thread when the caller's is not. rdil-bt keeps each GATT link on a worker
//! thread of its own, as DIL does.

use crate::com::{Com, Guid, Hresult, Obj, SLOT_QUERY, slot};
use crate::winrt::{Hstring, factory, g, get_obj, query, take_string};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const CLASS_RADIO: &str = "Windows.Devices.Radios.Radio";
const CLASS_WATCHER: &str = "Windows.Devices.Bluetooth.Advertisement.BluetoothLEAdvertisementWatcher";
const CLASS_LE_DEVICE: &str = "Windows.Devices.Bluetooth.BluetoothLEDevice";
const CLASS_DEVICE_ID: &str = "Windows.Devices.Bluetooth.BluetoothDeviceId";
const CLASS_SESSION: &str = "Windows.Devices.Bluetooth.GenericAttributeProfile.GattSession";
const CLASS_BUFFER: &str = "Windows.Storage.Streams.Buffer";

const IID_RADIO_STATICS: Guid = g(0x5fb6a12e, 0x67cb, 0x46ae, [0xaa, 0xe9, 0x65, 0x91, 0x9f, 0x86, 0xef, 0xf4]);
const IID_WATCHER: Guid = g(0xa6ac336f, 0xf3d3, 0x4297, [0x8d, 0x6c, 0xc8, 0x1e, 0xa6, 0x62, 0x3f, 0x40]);
const IID_LE_DEVICE_STATICS: Guid = g(0xc8cf1a19, 0xf0b6, 0x4bf0, [0x86, 0x89, 0x41, 0x30, 0x3d, 0xe2, 0xd9, 0xf4]);
const IID_LE_DEVICE_STATICS2: Guid = g(0x5f12c06b, 0x3bac, 0x43e8, [0xad, 0x16, 0x56, 0x32, 0x71, 0xbd, 0x41, 0xc2]);
const IID_DEVICE_INFO_STATICS: Guid = g(0xc17f100e, 0x3a46, 0x4a78, [0x80, 0x13, 0x76, 0x9d, 0xc9, 0xb9, 0x73, 0x90]);
const CLASS_DEVICE_INFO: &str = "Windows.Devices.Enumeration.DeviceInformation";
const IID_LE_DEVICE3: Guid = g(0xaee9e493, 0x44ac, 0x40dc, [0xaf, 0x33, 0xb2, 0xc1, 0x3c, 0x01, 0xca, 0x46]);
const IID_DEVICE_ID_STATICS: Guid = g(0xa7884e67, 0x3efb, 0x4f31, [0xbb, 0xc2, 0x81, 0x0e, 0x09, 0x97, 0x74, 0x04]);
const IID_SERVICE3: Guid = g(0xb293a950, 0x0c53, 0x437c, [0xa9, 0xb3, 0x5c, 0x32, 0x10, 0xc6, 0xe5, 0x69]);
const IID_CHARACTERISTIC3: Guid = g(0x3f3c663e, 0x93d4, 0x406b, [0xb8, 0x17, 0xdb, 0x81, 0xf8, 0xed, 0x53, 0xb3]);
const IID_SESSION_STATICS: Guid = g(0x2e65b95c, 0x539f, 0x4db7, [0x82, 0xa8, 0x73, 0xbd, 0xbb, 0xf7, 0x3e, 0xbf]);
const IID_BUFFER_FACTORY: Guid = g(0x71af914d, 0xc10f, 0x484b, [0xbc, 0x50, 0x14, 0xbc, 0x62, 0x3b, 0x3a, 0x27]);
const IID_BUFFER_BYTE_ACCESS: Guid = g(0x905a0fef, 0xbc53, 0x11df, [0x8c, 0x49, 0x00, 0x1e, 0x4f, 0xc6, 0x86, 0xda]);
const IID_ASYNC_INFO: Guid = g(0x00000036, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_IUNKNOWN: Guid = g(0x00000000, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_AGILE: Guid = g(0x94ea2b94, 0xe9cc, 0x49e0, [0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f, 0x5b, 0x90]);
// ITypedEventHandler<Watcher, ReceivedEventArgs>, <Watcher, StoppedEventArgs>,
// <BluetoothLEDevice, IInspectable>, <GattCharacteristic, GattValueChangedEventArgs>
const IID_ON_RECEIVED: Guid = g(0x90eb4eca, 0xd465, 0x5ea0, [0xa6, 0x1c, 0x03, 0x3c, 0x8c, 0x5e, 0xce, 0xf2]);
const IID_ON_STOPPED: Guid = g(0x9936a4db, 0xdc99, 0x55c3, [0x9e, 0x9b, 0xbf, 0x48, 0x54, 0xbd, 0x9e, 0xab]);
const IID_ON_CONNECTION: Guid = g(0xa90661e2, 0x372e, 0x5d1e, [0xbb, 0xbb, 0xb8, 0xa2, 0xce, 0x0e, 0x7c, 0x4d]);
const IID_ON_VALUE: Guid = g(0xc1f420f6, 0x6292, 0x5760, [0xa2, 0xc9, 0x9d, 0xdf, 0x98, 0x68, 0x3c, 0xfc]);

const RADIO_KIND_BLUETOOTH: i32 = 3;
const CACHE_UNCACHED: i32 = 1;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoIncrementMTAUsage(cookie: *mut *mut c_void) -> Hresult;
    fn CoGetApartmentType(kind: *mut i32, qualifier: *mut i32) -> Hresult;
}

#[link(name = "runtimeobject")]
unsafe extern "system" {
    fn RoActivateInstance(class: Hstring, out: *mut Obj) -> Hresult;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn Sleep(ms: u32);
}

/// Keeps the process's MTA alive (DIL's keep_mta), once.
fn keep_mta() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut cookie = null_mut();
        // SAFETY: a plain call; the cookie is never handed back (the MTA lives on).
        let _ = unsafe { CoIncrementMTAUsage(&mut cookie) };
    });
}

/// Runs `f` in the multithreaded apartment: here when this thread is in it, else on a
/// helper thread (DIL's in_mta).
pub fn in_mta<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    keep_mta();
    let (mut kind, mut q) = (-1i32, 0i32);
    // SAFETY: plain out-parameters; APTTYPE_MTA is 1.
    if unsafe { CoGetApartmentType(&mut kind, &mut q) } >= 0 && kind == 1 {
        return f();
    }
    std::thread::scope(|s| {
        s.spawn(|| {
            crate::winrt::init_apartment();
            f()
        })
        .join()
        .expect("the MTA helper thread")
    })
}

/// This thread into the MTA (a worker that makes WinRT calls of its own).
pub fn enter_mta() {
    keep_mta();
    crate::winrt::init_apartment();
}

// ---- small calls ----

fn get_value<T: Default>(c: &Com, i: usize) -> Option<T> {
    let mut v = T::default();
    // SAFETY: the caller names a slot writing one T.
    (unsafe { slot::<unsafe extern "system" fn(Obj, *mut T) -> Hresult>(c.0, i)(c.0, &mut v) } >= 0).then_some(v)
}

fn get_string(c: &Com, i: usize) -> String {
    let mut h: Hstring = null_mut();
    // SAFETY: the caller names a slot writing one HSTRING.
    if unsafe { slot::<unsafe extern "system" fn(Obj, *mut Hstring) -> Hresult>(c.0, i)(c.0, &mut h) } < 0 {
        return String::new();
    }
    take_string(h)
}

/// A method taking one value and writing an interface (an Async call, mostly).
fn call_val_obj<T>(c: &Com, i: usize, v: T) -> Option<Com> {
    let mut out = null_mut();
    // SAFETY: the caller names a slot of shape (T, **out).
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, T, *mut Obj) -> Hresult>(c.0, i)(c.0, v, &mut out) };
    Com::made(hr, out).ok()
}

fn call0(c: &Com, i: usize) -> bool {
    // SAFETY: the caller names a slot taking nothing.
    unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(c.0, i)(c.0) >= 0 }
}

/// IVectorView / IVector's size (slot 7) and items (GetAt, slot 6) as interfaces.
fn vector_objs(v: &Com) -> Vec<Com> {
    let n: u32 = get_value(v, 7).unwrap_or(0);
    (0..n).filter_map(|i| call_val_obj(v, 6, i)).collect()
}

/// IVector<GUID>'s items.
fn vector_guids(v: &Com) -> Vec<Guid> {
    let n: u32 = get_value(v, 7).unwrap_or(0);
    (0..n)
        .filter_map(|i| {
            let mut gd = Guid::default();
            // SAFETY: IVector<GUID>::GetAt (slot 6): (index, *GUID).
            (unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Guid) -> Hresult>(v.0, 6)(v.0, i, &mut gd) } >= 0).then_some(gd)
        })
        .collect()
}

/// Waits for an IAsyncOperation<T> at most `ms` and calls GetResults (slot 8) into `out`;
/// cancelled when it runs out.
fn wait_async<T>(op: &Com, out: *mut T, ms: u64) -> Result<(), &'static str> {
    let info = query(op, &IID_ASYNC_INFO).ok_or("not an async operation")?;
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        let st: i32 = get_value(&info, 7).ok_or("the operation's status")?;
        match st {
            // Completed
            1 => {
                // SAFETY: IAsyncOperation<T>::GetResults (slot 8) writes one T.
                let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut T) -> Hresult>(op.0, 8)(op.0, out) };
                return if hr >= 0 { Ok(()) } else { Err("failed") };
            }
            0 => {}
            2 => return Err("cancelled"),
            _ => return Err("failed"),
        }
        if Instant::now() >= until {
            call0(&info, 9);
            return Err("timed out");
        }
        // SAFETY: a plain call.
        unsafe { Sleep(2) };
    }
}

pub(crate) fn wait_obj(op: Option<Com>, ms: u64) -> Result<Com, &'static str> {
    let op = op.ok_or("failed")?;
    let mut out: Obj = null_mut();
    wait_async(&op, &mut out, ms)?;
    Com::made(0, out).map_err(|_| "failed")
}

/// "0000180d-0000-1000-8000-00805f9b34fb"
pub fn guid_string(gd: &Guid) -> String {
    let d = gd.3;
    format!("{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}", gd.0, gd.1, gd.2, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7])
}

/// The full form back into a GUID.
pub fn parse_guid(s: &str) -> Option<Guid> {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    if h.len() != 32 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = |a: usize, b: usize| u64::from_str_radix(&h[a..b], 16).unwrap_or(0);
    let mut d = [0u8; 8];
    for (i, x) in d.iter_mut().enumerate() {
        *x = n(16 + i * 2, 18 + i * 2) as u8;
    }
    Some(Guid(n(0, 8) as u32, n(8, 12) as u16, n(12, 16) as u16, d))
}

/// An IBuffer's bytes.
fn buffer_bytes(buf: &Com) -> Vec<u8> {
    let len: u32 = get_value(buf, 7).unwrap_or(0);
    if len == 0 {
        return Vec::new();
    }
    let Some(access) = query(buf, &IID_BUFFER_BYTE_ACCESS) else { return Vec::new() };
    let mut p: *mut u8 = null_mut();
    // SAFETY: IBufferByteAccess::Buffer (slot 3, after IUnknown's) writes the data pointer.
    if unsafe { slot::<unsafe extern "system" fn(Obj, *mut *mut u8) -> Hresult>(access.0, 3)(access.0, &mut p) } < 0 || p.is_null() {
        return Vec::new();
    }
    // SAFETY: the buffer holds `len` bytes while it lives, which `buf` keeps it doing.
    unsafe { core::slice::from_raw_parts(p, len as usize) }.to_vec()
}

fn make_buffer(bytes: &[u8]) -> Option<Com> {
    let f = factory(CLASS_BUFFER, &IID_BUFFER_FACTORY)?;
    let buf = call_val_obj(&f, 6, bytes.len().max(1) as u32)?;
    let access = query(&buf, &IID_BUFFER_BYTE_ACCESS)?;
    let mut p: *mut u8 = null_mut();
    // SAFETY: as in buffer_bytes; the buffer's capacity is at least bytes.len().
    unsafe {
        if slot::<unsafe extern "system" fn(Obj, *mut *mut u8) -> Hresult>(access.0, 3)(access.0, &mut p) < 0 || p.is_null() {
            return None;
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        // IBuffer::put_Length (slot 8)
        slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(buf.0, 8)(buf.0, bytes.len() as u32);
    }
    Some(buf)
}

// ---- handlers ----

pub(crate) type Handler = Box<dyn Fn(Obj, Obj) + Send + Sync>;

/// A WinRT delegate made here whose Invoke (slot 3) calls a closure with the sender and
/// the args (borrowed: neither is counted for it). Agile.
#[repr(C)]
struct Delegate {
    vtbl: *const DelegateVtbl,
    refs: AtomicU32,
    iid: Guid,
    f: Handler,
}

#[repr(C)]
struct DelegateVtbl {
    query: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
    invoke: unsafe extern "system" fn(Obj, Obj, Obj) -> Hresult,
}

static DELEGATE_VTBL: DelegateVtbl = DelegateVtbl { query: d_query, add_ref: d_add_ref, release: d_release, invoke: d_invoke };

unsafe extern "system" fn d_query(this: Obj, iid: *const Guid, out: *mut Obj) -> Hresult {
    // SAFETY: `this` is a Delegate; `iid` and `out` the caller's.
    unsafe {
        if out.is_null() {
            return 0x8000_4003_u32 as i32;
        }
        let d = &*(this as *const Delegate);
        let want = *iid;
        if want == IID_IUNKNOWN || want == d.iid || want == IID_AGILE {
            d.refs.fetch_add(1, Ordering::Relaxed);
            *out = this;
            return 0;
        }
        *out = null_mut();
        0x8000_4002_u32 as i32
    }
}

unsafe extern "system" fn d_add_ref(this: Obj) -> u32 {
    // SAFETY: a live Delegate.
    unsafe { (*(this as *const Delegate)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn d_release(this: Obj) -> u32 {
    // SAFETY: a live Delegate made by Box::into_raw; freed at the last count.
    unsafe {
        let left = (*(this as *const Delegate)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut Delegate));
        }
        left
    }
}

unsafe extern "system" fn d_invoke(this: Obj, sender: Obj, args: Obj) -> Hresult {
    // SAFETY: a live Delegate; the source holds sender and args across the call.
    unsafe { ((*(this as *const Delegate)).f)(sender, args) };
    0
}

/// add_X (slot `add`) with a new delegate of interface `iid`: the token.
pub(crate) fn subscribe(c: &Com, add: usize, iid: Guid, f: Handler) -> Option<i64> {
    let d = Com(Box::into_raw(Box::new(Delegate { vtbl: &DELEGATE_VTBL, refs: AtomicU32::new(1), iid, f })) as Obj);
    let mut token = 0i64;
    // SAFETY: an add_ method: (handler, *token); the source keeps its own count.
    (unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *mut i64) -> Hresult>(c.0, add)(c.0, d.0, &mut token) } >= 0).then_some(token)
}

fn unsubscribe(c: &Com, remove: usize, token: i64) {
    // SAFETY: a remove_ method taking the token.
    unsafe { slot::<unsafe extern "system" fn(Obj, i64) -> Hresult>(c.0, remove)(c.0, token) };
}

/// A borrowed interface pointer, counted for as long as the Com lives.
pub(crate) fn borrowed(p: Obj) -> Option<Com> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a live interface the caller was handed; AddRef (slot 1) for this Com.
    unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(p, 1)(p) };
    Some(Com(p))
}

// ---- the radio ----

fn bluetooth_radio() -> Option<Com> {
    let f = factory(CLASS_RADIO, &IID_RADIO_STATICS)?;
    let list = wait_obj(get_obj(&f, 6), 3000).ok()?;
    vector_objs(&list).into_iter().find(|r| get_value::<i32>(r, 11) == Some(RADIO_KIND_BLUETOOTH))
}

/// The Bluetooth radio's state (Windows' RadioState: 1 on, 2 off, 3 disabled), or None
/// with no radio. MTA.
pub fn radio_state() -> Option<i32> {
    let r = bluetooth_radio()?;
    get_value::<i32>(&r, 9).filter(|s| *s != 0)
}

/// Asks for the radio's access, then switches it on or off: whether Windows took it
/// (RadioAccessStatus Allowed). MTA; waits up to 5 s.
pub fn set_radio(on: bool) -> bool {
    let Some(r) = bluetooth_radio() else { return false };
    if let Some(f) = factory(CLASS_RADIO, &IID_RADIO_STATICS)
        && let Some(op) = get_obj(&f, 9)
    {
        let mut st = 0i32;
        if wait_async(&op, &mut st, 5000).is_err() || st != 1 {
            return false;
        }
    }
    let Some(op) = call_val_obj(&r, 6, if on { 1i32 } else { 2i32 }) else { return false };
    let mut st = 0i32;
    wait_async(&op, &mut st, 5000).is_ok() && st == 1
}

/// The paired (bonded) LE devices, as Windows' device list has them: (id, name). The id
/// ends with the address ("BluetoothLE#BluetoothLE<radio>-<address>"). MTA; waits up to 5 s.
pub fn paired_le() -> Vec<(String, String)> {
    let (Some(info), Some(le)) = (factory(CLASS_DEVICE_INFO, &IID_DEVICE_INFO_STATICS), factory(CLASS_LE_DEVICE, &IID_LE_DEVICE_STATICS)) else { return Vec::new() };
    let Some(le2) = query(&le, &IID_LE_DEVICE_STATICS2) else { return Vec::new() };
    let mut sel: Hstring = null_mut();
    // SAFETY: GetDeviceSelectorFromPairingState (slot 6): (boolean, *HSTRING).
    if unsafe { slot::<unsafe extern "system" fn(Obj, u8, *mut Hstring) -> Hresult>(le2.0, 6)(le2.0, 1, &mut sel) } < 0 {
        return Vec::new();
    }
    let selector = crate::winrt::HString(sel);
    // FindAllAsyncAqsFilter (slot 10): the collection is an IVectorView<DeviceInformation>
    let Ok(list) = wait_obj(call_val_obj(&info, 10, selector.0), 5000) else { return Vec::new() };
    vector_objs(&list).iter().map(|d| (get_string(d, 6), get_string(d, 7))).collect()
}

// ---- advertisements ----

/// One advertisement, as the watcher reported it.
#[derive(Clone, Debug, Default)]
pub struct RawAdvert {
    pub address: u64,
    pub rssi: i16,
    /// BluetoothLEAdvertisementType: 0/1 connectable, 4 a scan response
    pub kind: i32,
    pub name: String,
    pub services: Vec<String>,
    pub manufacturer: Option<(u16, Vec<u8>)>,
}

fn read_advert(args: &Com) -> RawAdvert {
    let mut a = RawAdvert { rssi: get_value(args, 6).unwrap_or(0), address: get_value(args, 7).unwrap_or(0), kind: get_value(args, 8).unwrap_or(0), ..Default::default() };
    if let Some(adv) = get_obj(args, 10) {
        a.name = get_string(&adv, 8);
        if let Some(u) = get_obj(&adv, 10) {
            a.services = vector_guids(&u).iter().map(guid_string).collect();
        }
        if let Some(m) = get_obj(&adv, 11)
            && let Some(first) = vector_objs(&m).into_iter().next()
        {
            let id: u16 = get_value(&first, 6).unwrap_or(0);
            let data = get_obj(&first, 8).map(|b| buffer_bytes(&b)).unwrap_or_default();
            a.manufacturer = Some((id, data));
        }
    }
    a
}

/// A running BluetoothLEAdvertisementWatcher; stopped when dropped.
pub struct Watcher {
    w: Com,
    received: Option<i64>,
    stopped: Option<i64>,
}

// SAFETY: the watcher is an agile WinRT object (callable from any thread); the tokens are
// plain numbers.
unsafe impl Send for Watcher {}

impl Watcher {
    /// Starts one: `active` asks scan responses too; `services` (full form) filters.
    /// `on_advert` and `on_stopped(BluetoothError)` run on WinRT's threads. MTA.
    pub fn start(active: bool, services: &[String], on_advert: Box<dyn Fn(RawAdvert) + Send + Sync>, on_stopped: Box<dyn Fn(i32) + Send + Sync>) -> Result<Watcher, String> {
        let name = crate::winrt::HString::new(CLASS_WATCHER);
        let mut out = null_mut();
        // SAFETY: writes one IInspectable reference or nothing.
        let insp = Com::made(unsafe { RoActivateInstance(name.0, &mut out) }, out).map_err(|_| "bluetooth is not available".to_string())?;
        let w = query(&insp, &IID_WATCHER).ok_or("bluetooth is not available")?;
        // put_ScanningMode (slot 12): 1 active, 0 passive
        // SAFETY: (i32) setter.
        unsafe { slot::<unsafe extern "system" fn(Obj, i32) -> Hresult>(w.0, 12)(w.0, i32::from(active)) };
        if !services.is_empty()
            && let Some(filter) = get_obj(&w, 15)
            && let Some(adv) = get_obj(&filter, 6)
            && let Some(uuids) = get_obj(&adv, 10)
        {
            for s in services {
                if let Some(gd) = parse_guid(s) {
                    // SAFETY: IVector<GUID>::Append (slot 13).
                    unsafe { slot::<unsafe extern "system" fn(Obj, Guid) -> Hresult>(uuids.0, 13)(uuids.0, gd) };
                }
            }
        }
        let received = subscribe(&w, 19, IID_ON_RECEIVED, Box::new(move |_s, args| {
            if let Some(a) = borrowed(args) {
                on_advert(read_advert(&a));
            }
        }));
        let stopped = subscribe(&w, 21, IID_ON_STOPPED, Box::new(move |_s, args| {
            let err = borrowed(args).and_then(|a| get_value::<i32>(&a, 6)).unwrap_or(0);
            on_stopped(err);
        }));
        let me = Watcher { w, received, stopped };
        if !call0(&me.w, 17) {
            return Err("the scan could not start".into());
        }
        Ok(me)
    }

    /// Stops it; no handler of it runs after (as far as WinRT lets go of them).
    pub fn stop(&mut self) {
        if let Some(t) = self.received.take() {
            unsubscribe(&self.w, 20, t);
        }
        if let Some(t) = self.stopped.take() {
            unsubscribe(&self.w, 22, t);
        }
        call0(&self.w, 18);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---- GATT ----

/// GattCommunicationStatus in words, as DIL says it.
fn status_text(st: i32, what: &str) -> String {
    match st {
        1 => format!("{what}: device unreachable"),
        2 => format!("{what}: GATT protocol error"),
        3 => format!("{what}: access denied"),
        _ => format!("{what}: failed"),
    }
}

/// A discovered service: its UUID and its characteristics' (UUID, properties).
#[derive(Clone, Debug, Default)]
pub struct ServiceInfo {
    pub uuid: String,
    pub characteristics: Vec<(String, i32)>,
}

/// One device's GATT link, used from the thread that made it (an MTA worker).
pub struct GattLink {
    device: Com,
    session: Option<Com>,
    /// "svc|chr", full forms
    chars: HashMap<String, Com>,
    tokens: HashMap<String, i64>,
    status_token: Option<i64>,
}

// SAFETY: WinRT's Bluetooth objects are agile; rdil-bt keeps the link on its worker.
unsafe impl Send for GattLink {}

impl GattLink {
    /// BluetoothLEDevice.FromBluetoothAddressAsync, `attempts` times; `on_disconnected`
    /// runs on WinRT's thread when the link drops.
    pub fn connect(address: u64, timeout_ms: u64, attempts: i32, on_disconnected: Box<dyn Fn() + Send + Sync>) -> Result<GattLink, String> {
        let statics = factory(CLASS_LE_DEVICE, &IID_LE_DEVICE_STATICS).ok_or("bluetooth is not available")?;
        let mut device = None;
        for _ in 0..attempts.max(1) {
            if let Ok(d) = wait_obj(call_val_obj(&statics, 7, address), timeout_ms) {
                device = Some(d);
                break;
            }
        }
        let device = device.ok_or("the device could not be reached")?;
        let status_token = subscribe(&device, 16, IID_ON_CONNECTION, Box::new(move |sender, _| {
            // BluetoothConnectionStatus (slot 9): 0 disconnected
            if let Some(d) = borrowed(sender)
                && get_value::<i32>(&d, 9) == Some(0)
            {
                on_disconnected();
            }
        }));
        Ok(GattLink { device, session: None, chars: HashMap::new(), tokens: HashMap::new(), status_token })
    }

    /// Every service and characteristic, uncached.
    pub fn discover(&mut self, timeout_ms: u64) -> Result<Vec<ServiceInfo>, String> {
        let dev3 = query(&self.device, &IID_LE_DEVICE3).ok_or("this Windows cannot discover GATT services")?;
        let res = wait_obj(call_val_obj(&dev3, 9, CACHE_UNCACHED), timeout_ms).map_err(|e| if e == "timed out" { "timed out discovering services".to_string() } else { "discovery: failed".to_string() })?;
        let st: i32 = get_value(&res, 6).unwrap_or(-1);
        if st != 0 {
            return Err(status_text(st, "discovery"));
        }
        let mut out = Vec::new();
        for svc in get_obj(&res, 8).map(|l| vector_objs(&l)).unwrap_or_default() {
            let sg: Guid = get_value(&svc, 9).unwrap_or_default();
            let mut info = ServiceInfo { uuid: guid_string(&sg), characteristics: Vec::new() };
            let Some(svc3) = query(&svc, &IID_SERVICE3) else { continue };
            let Ok(cres) = wait_obj(call_val_obj(&svc3, 12, CACHE_UNCACHED), timeout_ms) else { continue };
            for ch in get_obj(&cres, 8).map(|l| vector_objs(&l)).unwrap_or_default() {
                let cg: Guid = get_value(&ch, 11).unwrap_or_default();
                let props: u32 = get_value(&ch, 7).unwrap_or(0);
                let cu = guid_string(&cg);
                info.characteristics.push((cu.clone(), (props & 0xFF) as i32));
                self.chars.insert(format!("{}|{cu}", info.uuid), ch);
            }
            out.push(info);
        }
        Ok(out)
    }

    /// The session's PDU size (23 when not known), the session kept connected.
    pub fn mtu(&mut self) -> i32 {
        let id = get_string(&self.device, 6);
        let session = factory(CLASS_DEVICE_ID, &IID_DEVICE_ID_STATICS).and_then(|ids| {
            let h = crate::winrt::HString::new(&id);
            let did = call_val_obj(&ids, 6, h.0)?;
            let ss = factory(CLASS_SESSION, &IID_SESSION_STATICS)?;
            wait_obj(call_val_obj(&ss, 6, did.0), 5000).ok()
        });
        let mut mtu = 23;
        if let Some(s) = &session {
            // put_MaintainConnection (slot 8)
            // SAFETY: (boolean) setter.
            unsafe { slot::<unsafe extern "system" fn(Obj, u8) -> Hresult>(s.0, 8)(s.0, 1) };
            if let Some(p) = get_value::<u16>(s, 10)
                && p >= 23
            {
                mtu = i32::from(p);
            }
        }
        self.session = session;
        mtu
    }

    fn ch(&self, key: &str) -> Result<&Com, String> {
        self.chars.get(key).ok_or_else(|| "no such characteristic".to_string())
    }

    pub fn read(&self, key: &str, timeout_ms: u64) -> Result<Vec<u8>, String> {
        let ch = self.ch(key)?;
        let res = wait_obj(call_val_obj(ch, 15, CACHE_UNCACHED), timeout_ms).map_err(|e| if e == "timed out" { e.to_string() } else { "read failed".to_string() })?;
        let st: i32 = get_value(&res, 6).unwrap_or(-1);
        if st != 0 {
            return Err(status_text(st, "read"));
        }
        Ok(get_obj(&res, 7).map(|b| buffer_bytes(&b)).unwrap_or_default())
    }

    fn write_result(op: Option<Com>, timeout_ms: u64, what: &str) -> Result<(), String> {
        let res = wait_obj(op, timeout_ms).map_err(|e| if e == "timed out" { e.to_string() } else { format!("{what} failed") })?;
        let st: i32 = get_value(&res, 6).unwrap_or(-1);
        if st != 0 { Err(status_text(st, what)) } else { Ok(()) }
    }

    pub fn write(&self, key: &str, bytes: &[u8], no_response: bool, timeout_ms: u64) -> Result<(), String> {
        let ch3 = query(self.ch(key)?, &IID_CHARACTERISTIC3).ok_or("write is not supported by this Windows")?;
        let buf = make_buffer(bytes).ok_or("write failed")?;
        let mut out = null_mut();
        // SAFETY: WriteValueWithResultAndOptionAsync (slot 11): (IBuffer*, GattWriteOption, **op).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, i32, *mut Obj) -> Hresult>(ch3.0, 11)(ch3.0, buf.0, i32::from(no_response), &mut out) };
        Self::write_result(Com::made(hr, out).ok(), timeout_ms, "write")
    }

    /// Notifications (or indications, `notify` false) on or off; `on_value` runs on
    /// WinRT's thread with each value.
    pub fn subscribe(&mut self, key: &str, on: bool, notify: bool, on_value: Box<dyn Fn(Vec<u8>) + Send + Sync>, timeout_ms: u64) -> Result<(), String> {
        let ch = self.ch(key)?.clone();
        if on && !self.tokens.contains_key(key) {
            let token = subscribe(&ch, 20, IID_ON_VALUE, Box::new(move |_s, args| {
                if let Some(a) = borrowed(args) {
                    on_value(get_obj(&a, 6).map(|b| buffer_bytes(&b)).unwrap_or_default());
                }
            }));
            if let Some(t) = token {
                self.tokens.insert(key.to_string(), t);
            }
        }
        let ch3 = query(&ch, &IID_CHARACTERISTIC3).ok_or("subscribe is not supported by this Windows")?;
        let v = if !on { 0 } else if notify { 1 } else { 2 };
        Self::write_result(call_val_obj(&ch3, 12, v), timeout_ms, "subscribe")?;
        if !on && let Some(t) = self.tokens.remove(key) {
            unsubscribe(&ch, 21, t);
        }
        Ok(())
    }
}

impl Drop for GattLink {
    fn drop(&mut self) {
        for (k, t) in self.tokens.drain() {
            if let Some(ch) = self.chars.get(&k) {
                unsubscribe(ch, 21, t);
            }
        }
        if let Some(t) = self.status_token.take() {
            unsubscribe(&self.device, 17, t);
        }
        self.chars.clear();
        self.session = None;
        // the device's last reference goes with this: Windows closes the link when no
        // one holds the device or its services (BluetoothLEDevice has no Close in the ABI
        // DIL uses either)
        let _ = SLOT_QUERY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_round_trip() {
        let s = "0000180d-0000-1000-8000-00805f9b34fb";
        assert_eq!(guid_string(&parse_guid(s).unwrap()), s);
        assert!(parse_guid("180d").is_none());
    }
}
