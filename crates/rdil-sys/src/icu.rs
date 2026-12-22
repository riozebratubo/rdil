//! Windows' own ICU (icu.dll, Windows 10 1903 and later): the IANA zones Windows has no
//! TZif files for. Loaded the first time it is needed; on an older Windows nothing here
//! is available and the callers have no named zones.

use crate::win32::{GetProcAddress, HMODULE, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use core::ffi::{c_char, c_void};
use std::sync::{Mutex, OnceLock};

type UChar = u16;
type UErrorCode = i32;

const UCAL_GREGORIAN: i32 = 1;
const UCAL_ZONE_OFFSET: i32 = 15;
const UCAL_DST_OFFSET: i32 = 16;
const UCAL_SHORT_STANDARD: i32 = 1;
const UCAL_SHORT_DST: i32 = 3;
const UCAL_ZONE_TYPE_CANONICAL_LOCATION: i32 = 2;

struct Icu {
    open: unsafe extern "C" fn(*const UChar, i32, *const c_char, i32, *mut UErrorCode) -> *mut c_void,
    close: unsafe extern "C" fn(*mut c_void),
    set_millis: unsafe extern "C" fn(*mut c_void, f64, *mut UErrorCode),
    get: unsafe extern "C" fn(*const c_void, i32, *mut UErrorCode) -> i32,
    canonical: unsafe extern "C" fn(*const UChar, i32, *mut UChar, i32, *mut i8, *mut UErrorCode) -> i32,
    default_zone: unsafe extern "C" fn(*mut UChar, i32, *mut UErrorCode) -> i32,
    zone_ids: unsafe extern "C" fn(i32, *const c_char, *const i32, *mut UErrorCode) -> *mut c_void,
    next: unsafe extern "C" fn(*mut c_void, *mut i32, *mut UErrorCode) -> *const c_char,
    enum_close: unsafe extern "C" fn(*mut c_void),
    display_name: unsafe extern "C" fn(*const c_void, i32, *const c_char, *mut UChar, i32, *mut UErrorCode) -> i32,
}

fn icu() -> Option<&'static Icu> {
    static ICU: OnceLock<Option<Icu>> = OnceLock::new();
    ICU.get_or_init(|| {
        let name: Vec<u16> = "icu.dll\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated name; System32 only, so no planted DLL is picked up.
        let m: HMODULE = unsafe { LoadLibraryExW(name.as_ptr(), core::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if m.is_null() {
            return None;
        }
        let f = |n: &[u8]| -> Option<*mut c_void> {
            // SAFETY: `m` is a loaded module; `n` is NUL-terminated.
            let p = unsafe { GetProcAddress(m, n.as_ptr().cast()) };
            (!p.is_null()).then_some(p)
        };
        #[allow(clippy::missing_transmute_annotations)] // each target type is the field's
        // SAFETY: each pointer is ICU's exported C function of that name, whose
        // signature (ICU's stable C API, unversioned in Windows' icu.dll) is the one cast to.
        unsafe {
            Some(Icu {
                open: core::mem::transmute::<*mut c_void, _>(f(b"ucal_open\0")?),
                close: core::mem::transmute::<*mut c_void, _>(f(b"ucal_close\0")?),
                set_millis: core::mem::transmute::<*mut c_void, _>(f(b"ucal_setMillis\0")?),
                get: core::mem::transmute::<*mut c_void, _>(f(b"ucal_get\0")?),
                canonical: core::mem::transmute::<*mut c_void, _>(f(b"ucal_getCanonicalTimeZoneID\0")?),
                default_zone: core::mem::transmute::<*mut c_void, _>(f(b"ucal_getDefaultTimeZone\0")?),
                zone_ids: core::mem::transmute::<*mut c_void, _>(f(b"ucal_openTimeZoneIDEnumeration\0")?),
                next: core::mem::transmute::<*mut c_void, _>(f(b"uenum_next\0")?),
                enum_close: core::mem::transmute::<*mut c_void, _>(f(b"uenum_close\0")?),
                display_name: core::mem::transmute::<*mut c_void, _>(f(b"ucal_getTimeZoneDisplayName\0")?),
            })
        }
    })
    .as_ref()
}

/// Whether this Windows has ICU.
pub fn available() -> bool {
    icu().is_some()
}

/// Zone names are ASCII.
fn to_u16(s: &str) -> Vec<UChar> {
    s.bytes().map(UChar::from).collect()
}

fn from_u16(s: &[UChar]) -> String {
    s.iter().map(|&c| if c < 0x80 { c as u8 as char } else { '?' }).collect()
}

/// A Gregorian calendar on one zone: what a named zone's offsets are read from.
pub struct Calendar {
    /// a UCalendar is one thread's at a time
    cal: Mutex<CalPtr>,
}

struct CalPtr(*mut c_void);

// SAFETY: a UCalendar is not tied to the thread that opened it; the Mutex keeps its use
// to one thread at a time, as ICU requires.
unsafe impl Send for CalPtr {}

impl Calendar {
    /// The calendar of an IANA zone ICU knows as a system zone; None for any other name.
    pub fn open(zone: &str) -> Option<Calendar> {
        let icu = icu()?;
        let id = to_u16(zone);
        let mut canon: [UChar; 128] = [0; 128];
        let (mut system, mut st) = (0i8, 0);
        // SAFETY: `id` is `id.len()` UChars; `canon` holds 128.
        unsafe { (icu.canonical)(id.as_ptr(), id.len() as i32, canon.as_mut_ptr(), 128, &mut system, &mut st) };
        if st > 0 || system == 0 {
            return None;
        }
        // SAFETY: `id` as above; "en" is NUL-terminated.
        let cal = unsafe { (icu.open)(id.as_ptr(), id.len() as i32, c"en".as_ptr(), UCAL_GREGORIAN, &mut st) };
        if st > 0 || cal.is_null() {
            return None;
        }
        Some(Calendar { cal: Mutex::new(CalPtr(cal)) })
    }

    /// Local minus UTC in ms at the UTC moment, whether it is daylight time, and the
    /// zone's English short name then when it is letters ("CEST").
    pub fn offset_at(&self, utc_ms: i64) -> (i64, bool, Option<String>) {
        let Some(icu) = icu() else {
            return (0, false, None);
        };
        let g = self.cal.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = 0;
        // SAFETY: `g.0` is an open UCalendar, used by this thread alone under the lock.
        let (zone, d) = unsafe {
            (icu.set_millis)(g.0, utc_ms as f64, &mut st);
            ((icu.get)(g.0, UCAL_ZONE_OFFSET, &mut st), (icu.get)(g.0, UCAL_DST_OFFSET, &mut st))
        };
        if st > 0 {
            return (0, false, None);
        }
        let mut buf: [UChar; 64] = [0; 64];
        let mut s2 = 0;
        let kind = if d != 0 { UCAL_SHORT_DST } else { UCAL_SHORT_STANDARD };
        // SAFETY: `buf` holds 64 UChars, as passed; "en" is NUL-terminated.
        let n = unsafe { (icu.display_name)(g.0, kind, c"en".as_ptr(), buf.as_mut_ptr(), 64, &mut s2) };
        let abbr = (s2 <= 0 && n > 0 && n < 64).then(|| from_u16(&buf[..n as usize])).filter(|a| crate::time::alphabetic(a));
        (zone as i64 + d as i64, d != 0, abbr)
    }
}

impl Drop for Calendar {
    fn drop(&mut self) {
        if let Some(icu) = icu() {
            let g = self.cal.get_mut().unwrap_or_else(|e| e.into_inner());
            // SAFETY: `g.0` was opened by ucal_open and is closed once.
            unsafe { (icu.close)(g.0) };
        }
    }
}

/// The machine's zone by IANA name; None without ICU.
pub fn default_zone() -> Option<String> {
    let icu = icu()?;
    let mut buf: [UChar; 128] = [0; 128];
    let mut st = 0;
    // SAFETY: `buf` holds 128 UChars, as passed.
    let n = unsafe { (icu.default_zone)(buf.as_mut_ptr(), 128, &mut st) };
    (st <= 0 && n > 0 && n < 128).then(|| from_u16(&buf[..n as usize]))
}

/// ICU's canonical location zones ("Europe/Paris"); empty without ICU.
pub fn zone_ids() -> Vec<String> {
    let mut out = Vec::new();
    let Some(icu) = icu() else { return out };
    let mut st = 0;
    // SAFETY: null region and offset are "any".
    let e = unsafe { (icu.zone_ids)(UCAL_ZONE_TYPE_CANONICAL_LOCATION, core::ptr::null(), core::ptr::null(), &mut st) };
    if e.is_null() {
        return out;
    }
    loop {
        let mut n = 0;
        // SAFETY: `e` is an open enumeration; the result is `n` bytes ICU keeps until the next call.
        let p = unsafe { (icu.next)(e, &mut n, &mut st) };
        if p.is_null() {
            break;
        }
        // SAFETY: as above.
        let bytes = unsafe { core::slice::from_raw_parts(p.cast::<u8>(), n.max(0) as usize) };
        out.push(String::from_utf8_lossy(bytes).into_owned());
    }
    // SAFETY: `e` was opened above and is closed once.
    unsafe { (icu.enum_close)(e) };
    out
}
