//! Windows Portable Devices (an app's src/mtp.cpp, D95): phones, cameras and players reached
//! by MTP or PTP through the stock driver -- the manager's device list, a device opened
//! (free-threaded), its properties, SendCommand with the driver's raw MTP extension
//! commands, and its events. The interfaces, their slots and the keys were read from the
//! SDK's PortableDeviceApi.h / PortableDeviceTypes.h / PortableDevice.h.
//!
//! Every object is used on the thread that made it (a device's own thread); the event
//! callback is the one object Windows calls into (UNSAFE_LEDGER row 33).

use crate::com::{Com, Guid, Hresult, Obj, slot};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::com::CoTaskMemFree;

/// PropVariantClear, as wic.rs declares it (its PROPVARIANT has the same 24 bytes).
fn clear(pv: &mut PropVariant) {
    // SAFETY: a variant GetAt filled; the two structs have one size and layout of the type.
    unsafe { crate::wic::PropVariantClear(pv as *mut PropVariant as *mut crate::wic::PropVariant) };
}

/// A PROPERTYKEY.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub fmtid: Guid,
    pub pid: u32,
}

const fn key(fmtid: Guid, pid: u32) -> Key {
    Key { fmtid, pid }
}

const COMMON: Guid = Guid(0xF042_2A9C, 0x5DC8, 0x4440, [0xB5, 0xBD, 0x5D, 0xF2, 0x88, 0x35, 0x65, 0x8A]);
pub const COMMAND_CATEGORY: Key = key(COMMON, 1001);
pub const COMMAND_ID: Key = key(COMMON, 1002);
pub const COMMAND_HRESULT: Key = key(COMMON, 1003);
const CLIENT: Guid = Guid(0x204D_9F0C, 0x2292, 0x4080, [0x9F, 0x42, 0x40, 0x66, 0x4E, 0x70, 0xF8, 0x59]);
pub const CLIENT_NAME: Key = key(CLIENT, 2);
pub const CLIENT_MAJOR_VERSION: Key = key(CLIENT, 3);
pub const CLIENT_MINOR_VERSION: Key = key(CLIENT, 4);
pub const CLIENT_REVISION: Key = key(CLIENT, 5);
pub const CLIENT_SECURITY_QUALITY_OF_SERVICE: Key = key(CLIENT, 8);
pub const CLIENT_DESIRED_ACCESS: Key = key(CLIENT, 9);
const DEVICE: Guid = Guid(0x26D4_979A, 0xE643, 0x4626, [0x9E, 0x2B, 0x73, 0x6D, 0xC0, 0xC9, 0x2F, 0xDC]);
pub const DEVICE_PROTOCOL: Key = key(DEVICE, 6);
pub const DEVICE_MANUFACTURER: Key = key(DEVICE, 7);
pub const DEVICE_MODEL: Key = key(DEVICE, 8);
pub const DEVICE_SERIAL_NUMBER: Key = key(DEVICE, 9);
pub const DEVICE_FRIENDLY_NAME: Key = key(DEVICE, 12);
pub const DEVICE_TYPE: Key = key(DEVICE, 15);
const OBJECT: Guid = Guid(0xEF6B_490D, 0x5CD8, 0x437A, [0xAF, 0xFC, 0xDA, 0x8B, 0x60, 0xEE, 0x4A, 0x3C]);
pub const OBJECT_ID: Key = key(OBJECT, 2);
pub const OBJECT_PARENT_ID: Key = key(OBJECT, 3);
pub const EVENT_ID: Key = key(Guid(0x15AB_1953, 0xF817, 0x4FEF, [0xA9, 0x21, 0x56, 0x76, 0xE8, 0x38, 0xF6, 0xE0]), 3);

pub const EVENT_OBJECT_ADDED: Guid = Guid(0xA726_DA95, 0xE207, 0x4B02, [0x8D, 0x44, 0xBE, 0xF2, 0xE8, 0x6C, 0xBF, 0xFC]);
pub const EVENT_OBJECT_REMOVED: Guid = Guid(0xBE82_AB88, 0xA52C, 0x4823, [0x96, 0xE5, 0xD0, 0x27, 0x26, 0x71, 0xFC, 0x38]);
pub const EVENT_OBJECT_UPDATED: Guid = Guid(0x1445_A759, 0x2E01, 0x485D, [0x9F, 0x27, 0xFF, 0x07, 0xDA, 0xE6, 0x97, 0xAB]);
pub const EVENT_DEVICE_REMOVED: Guid = Guid(0xE4CB_CA1B, 0x6918, 0x48B9, [0x85, 0xEE, 0x02, 0xBE, 0x7C, 0x85, 0x0A, 0xF9]);

/// WPD_DEVICE_TYPE_*.
pub const TYPE_CAMERA: u32 = 1;
pub const TYPE_MEDIA_PLAYER: u32 = 2;
pub const TYPE_PHONE: u32 = 3;
pub const TYPE_VIDEO: u32 = 4;
pub const TYPE_AUDIO_RECORDER: u32 = 6;

/// The driver's MTP extension commands (WpdMtpExtensions.h).
pub const MTP_EXT: Guid = Guid(0x4d54_5058, 0x1a2e, 0x4106, [0xa3, 0x57, 0x77, 0x1e, 0x08, 0x19, 0xfc, 0x56]);

const CLSID_MANAGER: Guid = Guid(0x0af1_0cec, 0x2ecd, 0x4b92, [0x95, 0x81, 0x34, 0xf6, 0xae, 0x06, 0x37, 0xf3]);
const IID_MANAGER: Guid = Guid(0xa156_7595, 0x4c2f, 0x4574, [0xa6, 0xfa, 0xec, 0xef, 0x91, 0x7b, 0x9a, 0x40]);
const CLSID_DEVICE_FTM: Guid = Guid(0xf7c0_039a, 0x4762, 0x488a, [0xb4, 0xb3, 0x76, 0x0e, 0xf9, 0xa1, 0xba, 0x9b]);
const IID_DEVICE: Guid = Guid(0x625e_2df8, 0x6392, 0x4cf0, [0x9a, 0xd1, 0x3c, 0xfa, 0x5f, 0x17, 0x77, 0x5c]);
const IID_EVENT_CALLBACK: Guid = Guid(0xa879_2a31, 0xf385, 0x493c, [0xa8, 0x93, 0x40, 0xf6, 0x4e, 0xb4, 0x5f, 0x6e]);
const CLSID_VALUES: Guid = Guid(0x0c15_d503, 0xd017, 0x47ce, [0x90, 0x16, 0x7b, 0x3f, 0x97, 0x87, 0x21, 0xcc]);
const IID_VALUES: Guid = Guid(0x6848_f6f2, 0x3155, 0x4f86, [0xb6, 0xf5, 0x26, 0x3e, 0xee, 0xab, 0x31, 0x43]);
const CLSID_KEYS: Guid = Guid(0xde2d_022d, 0x2480, 0x43be, [0x97, 0xf0, 0xd1, 0xfa, 0x2c, 0xf9, 0x8f, 0x4f]);
const IID_KEYS: Guid = Guid(0xdada_2357, 0xe0ad, 0x492e, [0x98, 0xdb, 0xdd, 0x61, 0xc5, 0x3b, 0xa3, 0x53]);
const CLSID_VARIANTS: Guid = Guid(0x08a9_9e2f, 0x6d6d, 0x4b80, [0xaf, 0x5a, 0xba, 0xf2, 0xbc, 0xbe, 0x4c, 0xb9]);
const IID_VARIANTS: Guid = Guid(0x89b2_e422, 0x4f1b, 0x4316, [0xbc, 0xef, 0xa4, 0x4a, 0xfe, 0xa8, 0x3e, 0xb3]);
const IID_UNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

pub const E_FAIL: Hresult = crate::com::E_FAIL;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const VT_UI4: u16 = 19;

/// A PROPVARIANT (24 bytes on 64-bit Windows: the type, three reserved words, the value).
#[repr(C)]
#[derive(Default)]
struct PropVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    val: [u64; 2],
}

// ---- values ----

/// An IPortableDeviceValues: what a command takes and gives back.
pub struct Values(Com);

type SetU32 = unsafe extern "system" fn(Obj, *const Key, u32) -> Hresult;
type GetU32 = unsafe extern "system" fn(Obj, *const Key, *mut u32) -> Hresult;
type SetU64 = unsafe extern "system" fn(Obj, *const Key, u64) -> Hresult;
type GetU64 = unsafe extern "system" fn(Obj, *const Key, *mut u64) -> Hresult;
type SetStr = unsafe extern "system" fn(Obj, *const Key, *const u16) -> Hresult;
type GetStr = unsafe extern "system" fn(Obj, *const Key, *mut *mut u16) -> Hresult;
type GetErr = unsafe extern "system" fn(Obj, *const Key, *mut Hresult) -> Hresult;
type SetUnk = unsafe extern "system" fn(Obj, *const Key, Obj) -> Hresult;
type GetUnk = unsafe extern "system" fn(Obj, *const Key, *mut Obj) -> Hresult;
type SetGuid = unsafe extern "system" fn(Obj, *const Key, *const Guid) -> Hresult;
type GetGuid = unsafe extern "system" fn(Obj, *const Key, *mut Guid) -> Hresult;
type SetBuf = unsafe extern "system" fn(Obj, *const Key, *const u8, u32) -> Hresult;
type GetBuf = unsafe extern "system" fn(Obj, *const Key, *mut *mut u8, *mut u32) -> Hresult;
type Qi = unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult;

/// A NUL-terminated wide string the system allocated, taken (UTF-16 units) and freed.
fn take_wide(p: *mut u16) -> Vec<u16> {
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: a NUL-terminated CoTaskMem string, read to its NUL and freed once.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let out = core::slice::from_raw_parts(p, n).to_vec();
        CoTaskMemFree(p as *mut c_void);
        out
    }
}

fn wz(s: &[u16]) -> Vec<u16> {
    s.iter().copied().chain(Some(0)).collect()
}

impl Values {
    pub fn new() -> Result<Values, Hresult> {
        Com::create(&CLSID_VALUES, &IID_VALUES, true).map(Values)
    }

    /// A command's values: its category and id set.
    pub fn command(category: Guid, id: u32) -> Result<Values, Hresult> {
        let v = Values::new()?;
        v.set_guid(&COMMAND_CATEGORY, &category);
        v.set_u32(&COMMAND_ID, id);
        Ok(v)
    }

    pub fn set_u32(&self, k: &Key, v: u32) {
        // SAFETY: SetUnsignedIntegerValue (slot 9).
        unsafe { slot::<SetU32>(self.0.0, 9)(self.0.0, k, v) };
    }
    pub fn u32(&self, k: &Key) -> Option<u32> {
        let mut v = 0;
        // SAFETY: GetUnsignedIntegerValue (slot 10).
        (unsafe { slot::<GetU32>(self.0.0, 10)(self.0.0, k, &mut v) } >= 0).then_some(v)
    }
    pub fn set_u64(&self, k: &Key, v: u64) {
        // SAFETY: SetUnsignedLargeIntegerValue (slot 13).
        unsafe { slot::<SetU64>(self.0.0, 13)(self.0.0, k, v) };
    }
    pub fn u64(&self, k: &Key) -> Option<u64> {
        let mut v = 0;
        // SAFETY: GetUnsignedLargeIntegerValue (slot 14).
        (unsafe { slot::<GetU64>(self.0.0, 14)(self.0.0, k, &mut v) } >= 0).then_some(v)
    }
    /// A string, as UTF-16 units (no NUL).
    pub fn set_wide(&self, k: &Key, s: &[u16]) {
        let w = wz(s);
        // SAFETY: SetStringValue (slot 7), a NUL-terminated string it copies.
        unsafe { slot::<SetStr>(self.0.0, 7)(self.0.0, k, w.as_ptr()) };
    }
    pub fn set_str(&self, k: &Key, s: &str) {
        self.set_wide(k, &s.encode_utf16().collect::<Vec<_>>());
    }
    pub fn wide(&self, k: &Key) -> Option<Vec<u16>> {
        let mut p = null_mut();
        // SAFETY: GetStringValue (slot 8): a CoTaskMem string ours to free.
        let hr = unsafe { slot::<GetStr>(self.0.0, 8)(self.0.0, k, &mut p) };
        if hr < 0 {
            return None;
        }
        Some(take_wide(p))
    }
    pub fn error(&self, k: &Key) -> Option<Hresult> {
        let mut v = 0;
        // SAFETY: GetErrorValue (slot 20).
        (unsafe { slot::<GetErr>(self.0.0, 20)(self.0.0, k, &mut v) } >= 0).then_some(v)
    }
    pub fn set_guid(&self, k: &Key, g: &Guid) {
        // SAFETY: SetGuidValue (slot 27).
        unsafe { slot::<SetGuid>(self.0.0, 27)(self.0.0, k, g) };
    }
    pub fn guid(&self, k: &Key) -> Option<Guid> {
        let mut g = Guid::default();
        // SAFETY: GetGuidValue (slot 28).
        (unsafe { slot::<GetGuid>(self.0.0, 28)(self.0.0, k, &mut g) } >= 0).then_some(g)
    }
    pub fn set_buffer(&self, k: &Key, b: &[u8]) {
        // SAFETY: SetBufferValue (slot 29): it copies the bytes.
        unsafe { slot::<SetBuf>(self.0.0, 29)(self.0.0, k, b.as_ptr(), b.len() as u32) };
    }
    pub fn buffer(&self, k: &Key) -> Option<Vec<u8>> {
        let (mut p, mut n) = (null_mut::<u8>(), 0u32);
        // SAFETY: GetBufferValue (slot 30): a CoTaskMem buffer of n bytes, ours to free.
        if unsafe { slot::<GetBuf>(self.0.0, 30)(self.0.0, k, &mut p, &mut n) } < 0 {
            return None;
        }
        if p.is_null() {
            return Some(Vec::new());
        }
        // SAFETY: as above, read then freed once.
        let out = unsafe { core::slice::from_raw_parts(p, n as usize).to_vec() };
        // SAFETY: as above.
        unsafe { CoTaskMemFree(p as *mut c_void) };
        Some(out)
    }

    /// A list of 32-bit numbers (an MTP operation's parameters): a collection of VT_UI4s.
    pub fn set_u32s(&self, k: &Key, list: &[u32]) {
        let Ok(c) = Com::create(&CLSID_VARIANTS, &IID_VARIANTS, true) else { return };
        for &v in list {
            let pv = PropVariant { vt: VT_UI4, val: [u64::from(v), 0], ..PropVariant::default() };
            // SAFETY: IPortableDevicePropVariantCollection::Add (slot 5) copies the variant.
            unsafe { slot::<unsafe extern "system" fn(Obj, *const PropVariant) -> Hresult>(c.0, 5)(c.0, &pv) };
        }
        // SAFETY: SetIUnknownValue (slot 25): it takes its own reference.
        unsafe { slot::<SetUnk>(self.0.0, 25)(self.0.0, k, c.0) };
    }

    /// The list a command gave back (its VT_UI4s; another type counts as 0).
    pub fn u32s(&self, k: &Key) -> Vec<u32> {
        let mut u = null_mut();
        // SAFETY: GetIUnknownValue (slot 26): a reference ours.
        if unsafe { slot::<GetUnk>(self.0.0, 26)(self.0.0, k, &mut u) } < 0 || u.is_null() {
            return Vec::new();
        }
        let unk = Com(u);
        let mut c = null_mut();
        // SAFETY: QueryInterface (slot 0) for the collection.
        let hr = unsafe { slot::<Qi>(unk.0, 0)(unk.0, &IID_VARIANTS, &mut c) };
        let Ok(c) = Com::made(hr, c) else { return Vec::new() };
        let mut n = 0u32;
        // SAFETY: GetCount (slot 3).
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(c.0, 3)(c.0, &mut n) };
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            let mut pv = PropVariant::default();
            // SAFETY: GetAt (slot 4) fills a variant we clear after.
            let ok = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut PropVariant) -> Hresult>(c.0, 4)(c.0, i, &mut pv) } >= 0;
            out.push(if ok && pv.vt == VT_UI4 { pv.val[0] as u32 } else { 0 });
            clear(&mut pv);
        }
        out
    }
}

// ---- the manager ----

/// The WPD devices connected now (their PnP ids), the list refreshed first. Asked twice
/// (its count, then the ids): a device that came between the two failed the second call,
/// so it is asked again (three times at most). Err: no list could be had.
pub fn device_ids() -> Result<Vec<Vec<u16>>, Hresult> {
    let mgr = Com::create(&CLSID_MANAGER, &IID_MANAGER, true)?;
    // SAFETY: RefreshDeviceList (slot 4).
    unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(mgr.0, 4)(mgr.0) };
    type GetDevices = unsafe extern "system" fn(Obj, *mut *mut u16, *mut u32) -> Hresult;
    let mut last = E_FAIL;
    for _ in 0..3 {
        let mut n = 0u32;
        // SAFETY: GetDevices (slot 3) with no array: the count.
        let hr = unsafe { slot::<GetDevices>(mgr.0, 3)(mgr.0, null_mut(), &mut n) };
        if hr < 0 {
            return Err(hr);
        }
        let mut ids = vec![null_mut::<u16>(); n as usize];
        if n > 0 {
            // SAFETY: an array of n to fill with CoTaskMem strings.
            let hr = unsafe { slot::<GetDevices>(mgr.0, 3)(mgr.0, ids.as_mut_ptr(), &mut n) };
            if hr < 0 {
                last = hr;
                for p in ids {
                    take_wide(p);
                }
                continue;
            }
        }
        return Ok(ids.into_iter().take(n as usize).filter(|p| !p.is_null()).map(take_wide).collect());
    }
    Err(last)
}

// ---- a device ----

/// An opened device (free-threaded: CLSID_PortableDeviceFTM).
pub struct Device(Com);

impl Device {
    /// `pnp` opened with `client`'s values (its name, version, access).
    pub fn open(pnp: &[u16], client: &Values) -> Result<Device, Hresult> {
        let d = Com::create(&CLSID_DEVICE_FTM, &IID_DEVICE, true)?;
        let id = wz(pnp);
        // SAFETY: Open (slot 3): a NUL-terminated id and the client's values.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, Obj) -> Hresult>(d.0, 3)(d.0, id.as_ptr(), client.0.0) };
        if hr < 0 { Err(hr) } else { Ok(Device(d)) }
    }

    /// SendCommand: the results, or the failure (the command's own HRESULT counts).
    pub fn send(&self, params: &Values) -> Result<Values, Hresult> {
        let mut out = null_mut();
        // SAFETY: SendCommand (slot 4): flags, the parameters, a results reference ours.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, Obj, *mut Obj) -> Hresult>(self.0.0, 4)(self.0.0, 0, params.0.0, &mut out) };
        let v = Values(Com::made(hr, out)?);
        match v.error(&COMMAND_HRESULT) {
            Some(inner) if inner < 0 => Err(inner),
            _ => Ok(v),
        }
    }

    /// The device object's ("DEVICE") properties asked for.
    pub fn device_props(&self, keys: &[Key]) -> Result<Values, Hresult> {
        let mut c = null_mut();
        // SAFETY: Content (slot 5).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(self.0.0, 5)(self.0.0, &mut c) };
        let content = Com::made(hr, c)?;
        let mut p = null_mut();
        // SAFETY: IPortableDeviceContent::Properties (slot 4).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(content.0, 4)(content.0, &mut p) };
        let props = Com::made(hr, p)?;
        let kc = Com::create(&CLSID_KEYS, &IID_KEYS, true)?;
        for k in keys {
            // SAFETY: IPortableDeviceKeyCollection::Add (slot 5) copies the key.
            unsafe { slot::<unsafe extern "system" fn(Obj, *const Key) -> Hresult>(kc.0, 5)(kc.0, k) };
        }
        let id = wz(&"DEVICE".encode_utf16().collect::<Vec<_>>());
        let mut v = null_mut();
        // SAFETY: IPortableDeviceProperties::GetValues (slot 5).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, Obj, *mut Obj) -> Hresult>(props.0, 5)(props.0, id.as_ptr(), kc.0, &mut v) };
        Com::made(hr, v).map(Values)
    }

    /// Its events handed to `on` (on a thread of WPD's own) until unadvise(): the cookie.
    pub fn advise(&self, on: Box<dyn Fn(&Values) + Send + Sync>) -> Result<Vec<u16>, Hresult> {
        let sink = Box::into_raw(Box::new(Sink { vtbl: &SINK_VTBL, refs: AtomicU32::new(1), on }));
        let mut cookie = null_mut::<u16>();
        // SAFETY: Advise (slot 9): flags, our callback (it takes its own reference), no
        // parameters, a CoTaskMem cookie ours.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, Obj, Obj, *mut *mut u16) -> Hresult>(self.0.0, 9)(self.0.0, 0, sink as Obj, null_mut(), &mut cookie) };
        // our own reference goes: the device holds the callback while advised
        // SAFETY: a live sink with our count.
        unsafe { s_release(sink as Obj) };
        if hr < 0 { Err(hr) } else { Ok(take_wide(cookie)) }
    }

    pub fn unadvise(&self, cookie: &[u16]) {
        let c = wz(cookie);
        // SAFETY: Unadvise (slot 10).
        unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(self.0.0, 10)(self.0.0, c.as_ptr()) };
    }

    pub fn close(&self) {
        // SAFETY: Close (slot 8).
        unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(self.0.0, 8)(self.0.0) };
    }
}

// ---- the event callback ----

#[repr(C)]
struct Sink {
    vtbl: *const SinkVtbl,
    refs: AtomicU32,
    on: Box<dyn Fn(&Values) + Send + Sync>,
}

#[repr(C)]
struct SinkVtbl {
    query: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
    on_event: unsafe extern "system" fn(Obj, Obj) -> Hresult,
}

static SINK_VTBL: SinkVtbl = SinkVtbl { query: s_query, add_ref: s_add_ref, release: s_release, on_event: s_on_event };

unsafe extern "system" fn s_query(this: Obj, iid: *const Guid, out: *mut Obj) -> Hresult {
    // SAFETY: `this` is a Sink; `iid` and `out` the caller's.
    unsafe {
        if out.is_null() {
            return 0x8000_4003_u32 as i32;
        }
        let want = *iid;
        if want == IID_UNKNOWN || want == IID_EVENT_CALLBACK {
            (*(this as *const Sink)).refs.fetch_add(1, Ordering::Relaxed);
            *out = this;
            return 0;
        }
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn s_add_ref(this: Obj) -> u32 {
    // SAFETY: a live Sink.
    unsafe { (*(this as *const Sink)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn s_release(this: Obj) -> u32 {
    // SAFETY: a live Sink, made by Box::into_raw; freed at the last count.
    unsafe {
        let left = (*(this as *const Sink)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut Sink));
        }
        left
    }
}

unsafe extern "system" fn s_on_event(this: Obj, values: Obj) -> Hresult {
    // SAFETY: a live Sink; the values are the caller's for this call (one more count taken
    // while we read them).
    unsafe {
        if let Some(v) = Com::borrowed(values) {
            ((*(this as *const Sink)).on)(&Values(v));
        }
    }
    0
}

const _: () = assert!(core::mem::size_of::<PropVariant>() == 24 && core::mem::size_of::<Key>() == 20);

#[cfg(test)]
mod tests {
    use super::*;

    /// The manager answers (a phone need not be plugged in); values keep what is set.
    #[test]
    fn manager_and_values() {
        let _mta = crate::com::Apartment::multithreaded();
        assert!(device_ids().is_ok());
        let v = Values::command(MTP_EXT, 12).unwrap();
        assert_eq!(v.u32(&COMMAND_ID), Some(12));
        assert_eq!(v.guid(&COMMAND_CATEGORY), Some(MTP_EXT));
        let k = key(MTP_EXT, 1002);
        v.set_u32s(&k, &[1, 0xFFFF_FFFF, 7]);
        assert_eq!(v.u32s(&k), vec![1, 0xFFFF_FFFF, 7]);
        v.set_buffer(&key(MTP_EXT, 1012), &[1, 2, 3]);
        assert_eq!(v.buffer(&key(MTP_EXT, 1012)), Some(vec![1, 2, 3]));
        v.set_str(&key(MTP_EXT, 1006), "ctx");
        assert_eq!(v.wide(&key(MTP_EXT, 1006)).map(|w| String::from_utf16_lossy(&w)), Some("ctx".into()));
        v.set_u64(&key(MTP_EXT, 1007), 5 << 33);
        assert_eq!(v.u64(&key(MTP_EXT, 1007)), Some(5 << 33));
    }
}
