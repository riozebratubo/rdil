//! The machine's time zone, as DIL's dil_date.cpp reads it.
//!
//! - Windows: a TZ variable in the C runtime's environment ("EST5EDT") overrides the
//!   machine's zone, as it does for the CRT's localtime/mktime and for others; the CRT
//!   converts 1970..3000 only. Otherwise, and outside that, Win32's time-zone calls,
//!   which run from 1601 to 30827; outside those, the zone's standard offset.
//! - Linux, Android, macOS, iOS: the C library's localtime_r/mktime (localtime64_r and
//!   mktime64 on 32-bit Android, whose time_t stops in 2038).
//!
//! Neither is the C library alone: Microsoft's refuses anything before 1970, and DIL's
//! review 2026-11-02i made a birthday in 1950 as important as a contract in 2045.

#[cfg(any(windows, target_os = "android"))]
use core::ffi::c_char;

/// A UTC moment on the machine's wall clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// ms since 1970-01-01 on the local calendar
    pub local_ms: i64,
    /// daylight-saving time then
    pub dst: bool,
    /// the zone's abbreviation when it is a name ("CEST"); None for "-03" and the like
    pub abbr: Option<String>,
}

/// A moment's local calendar fields (what Task Scheduler's boundaries are written in).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `unix_s` on the machine's wall clock (UTC when the zone cannot be read).
pub fn local_parts(unix_s: i64) -> Parts {
    let local_ms = local_time(unix_s.saturating_mul(1000)).map_or(unix_s.saturating_mul(1000), |t| t.local_ms);
    let secs = local_ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400) as u32;
    // civil from days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    Parts { year: (if m <= 2 { y + 1 } else { y }) as i32, month: m, day: d, hour: sod / 3600, minute: sod / 60 % 60, second: sod % 60 }
}

/// The seconds since 1970-01-01 of calendar fields, as if they were UTC's (local_parts' other
/// way round).
pub fn seconds_of(p: &Parts) -> i64 {
    // days from civil (Howard Hinnant's algorithm)
    let y = i64::from(p.year) - i64::from(p.month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((i64::from(p.month) + 9) % 12) + 2) / 5 + i64::from(p.day) - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    days * 86_400 + i64::from(p.hour) * 3600 + i64::from(p.minute) * 60 + i64::from(p.second)
}

/// `p` as the user's settings write a short date and a time without seconds ("29/12/2026
/// 14:02"). None when the system cannot say it.
///
/// Linux: LC_TIME of the environment, the program's own locale left as it is.
#[cfg(target_os = "linux")]
pub fn short_date_time(p: &Parts) -> Option<String> {
    imp::short_date_time(p)
}
#[cfg(target_os = "macos")]
pub use crate::macos::dates::short_date_time;

/// An abbreviation worth showing: letters only, as "CEST" (not "-03", which tz data
/// gives a zone with no name of its own).
pub fn alphabetic(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphabetic())
}

/// A NUL-terminated C string, read up to its NUL (or the buffer's end).
#[cfg(any(windows, target_os = "android"))]
#[allow(clippy::unnecessary_cast)] // c_char is i8 on x86, u8 on ARM
fn c_text(buf: &[c_char]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    buf[..n].iter().map(|&c| c as u8 as char).collect()
}

// ---- Windows -------------------------------------------------------------------------------

#[cfg(windows)]
mod imp {
    use super::{LocalTime, alphabetic, c_text};
    use crate::win32::*;
    use core::ffi::c_char;

    /// FILETIME counts 100 ns from 1601-01-01 UTC; SYSTEMTIME runs to 30827.
    const MS_FROM_1601: i64 = 11_644_473_600_000;
    /// 30828-01-01 UTC, in unix ms
    const MS_TO_30828: i64 = 910_670_515_200_000;
    /// 3000-12-31 23:59:59 UTC: the CRT's last second
    const CRT_LAST_SEC: i64 = 32_535_215_999;

    /// A variable of the C runtime's own environment (which `_putenv_s` changes and
    /// `GetEnvironmentVariableW` does not see); None when unset or empty.
    pub fn crt_env(name: &str) -> Option<String> {
        let mut key: Vec<u8> = name.bytes().collect();
        key.push(0);
        let mut n = 0usize;
        // SAFETY: a null buffer of size 0 asks only for the length; `key` is NUL-terminated.
        if unsafe { getenv_s(&mut n, core::ptr::null_mut(), 0, key.as_ptr().cast()) } != 0 || n <= 1 {
            return None;
        }
        let mut buf: Vec<c_char> = vec![0; n];
        // SAFETY: `buf` holds the `n` bytes the first call asked for.
        if unsafe { getenv_s(&mut n, buf.as_mut_ptr(), buf.len(), key.as_ptr().cast()) } != 0 {
            return None;
        }
        Some(c_text(&buf))
    }

    /// The zone's standard offset, local minus UTC in ms: for a moment outside what
    /// Windows converts.
    pub fn standard_offset_ms() -> i64 {
        let mut tz = TIME_ZONE_INFORMATION::default();
        // SAFETY: `tz` is a valid out-parameter.
        unsafe { GetTimeZoneInformation(&mut tz) };
        -(tz.Bias as i64) * 60_000
    }

    fn crt_zone_set() -> bool {
        crt_env("TZ").is_some()
    }

    fn file_time_ms(ft: &FILETIME) -> i64 {
        (((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64) / 10_000) as i64 - MS_FROM_1601
    }

    pub fn local_time(utc_ms: i64) -> Option<LocalTime> {
        if crt_zone_set() {
            let secs = utc_ms.div_euclid(1000);
            let mut t = tm::default();
            // SAFETY: valid in and out pointers; the CRT rejects what it cannot convert.
            if (0..=CRT_LAST_SEC).contains(&secs) && unsafe { _localtime64_s(&mut t, &secs) } == 0 {
                let dst = t.tm_isdst > 0;
                let mut copy = t;
                // SAFETY: `copy` is a valid tm; _mkgmtime64 reads its fields as UTC.
                let local_secs = unsafe { _mkgmtime64(&mut copy) };
                let mut name: [c_char; 64] = [0; 64];
                let mut n = 0usize;
                // SAFETY: `name` holds 64 bytes, as passed.
                let abbr = (unsafe { _get_tzname(&mut n, name.as_mut_ptr(), name.len(), i32::from(dst)) } == 0).then(|| c_text(&name)).filter(|a| alphabetic(a));
                return Some(LocalTime { local_ms: local_secs * 1000 + (utc_ms - secs * 1000), dst, abbr });
            }
        }
        if (-MS_FROM_1601..MS_TO_30828).contains(&utc_ms) {
            let v = ((utc_ms + MS_FROM_1601) as u64) * 10_000;
            let ft = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
            let (mut u, mut l, mut lf) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
            // SAFETY: valid in and out pointers; a null zone is the one in effect.
            let ok = unsafe { FileTimeToSystemTime(&ft, &mut u) != 0 && SystemTimeToTzSpecificLocalTimeEx(core::ptr::null(), &u, &mut l) != 0 && SystemTimeToFileTime(&l, &mut lf) != 0 };
            if ok {
                let local_ms = file_time_ms(&lf);
                // Daylight time: an offset other than that year's standard one, in a year
                // that has a change at all.
                let mut tz = TIME_ZONE_INFORMATION::default();
                // SAFETY: valid out-parameter; a null zone is the one in effect.
                let has = unsafe { GetTimeZoneInformationForYear(l.wYear, core::ptr::null(), &mut tz) } != 0;
                let dst = has && tz.DaylightDate.wMonth != 0 && local_ms - utc_ms != -((tz.Bias + tz.StandardBias) as i64) * 60_000;
                return Some(LocalTime { local_ms, dst, abbr: None });
            }
        }
        Some(LocalTime { local_ms: utc_ms + standard_offset_ms(), dst: false, abbr: None })
    }

    pub fn utc_of_local(local_ms: i64, y: i32, m: i32, d: i32, ms_of_day: i32) -> i64 {
        if crt_zone_set() && (1970..=3000).contains(&y) {
            let mut t = tm { tm_year: y - 1900, tm_mon: m - 1, tm_mday: d, tm_hour: ms_of_day / 3_600_000, tm_min: ms_of_day / 60_000 % 60, tm_sec: ms_of_day / 1000 % 60, tm_isdst: -1, ..tm::default() };
            // SAFETY: `t` is a valid tm.
            let secs = unsafe { _mktime64(&mut t) };
            if secs != -1 {
                return secs * 1000 + (ms_of_day % 1000) as i64;
            }
        }
        if (1601..=30827).contains(&y) {
            let l = SYSTEMTIME {
                wYear: y as u16,
                wMonth: m as u16,
                wDayOfWeek: 0,
                wDay: d as u16,
                wHour: (ms_of_day / 3_600_000) as u16,
                wMinute: (ms_of_day / 60_000 % 60) as u16,
                wSecond: (ms_of_day / 1000 % 60) as u16,
                wMilliseconds: (ms_of_day % 1000) as u16,
            };
            let (mut u, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
            // SAFETY: valid in and out pointers; a null zone is the one in effect.
            if unsafe { TzSpecificLocalTimeToSystemTimeEx(core::ptr::null(), &l, &mut u) != 0 && SystemTimeToFileTime(&u, &mut ft) != 0 } {
                return file_time_ms(&ft);
            }
        }
        local_ms - standard_offset_ms()
    }
}

// ---- Linux, Android, Apple ---------------------------------------------------------------

#[cfg(unix)]
mod imp {
    use super::{LocalTime, alphabetic};
    use core::ffi::{CStr, c_char, c_int, c_long};

    /// glibc's, musl's, bionic's and Apple's `struct tm`: with gmtoff and zone.
    #[repr(C)]
    struct Tm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: c_long,
        tm_zone: *const c_char,
    }

    impl Tm {
        fn zeroed() -> Tm {
            Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 0, tm_mon: 0, tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0, tm_gmtoff: 0, tm_zone: core::ptr::null() }
        }
    }

    #[cfg(all(target_os = "android", target_pointer_width = "32"))]
    unsafe extern "C" {
        fn localtime64_r(t: *const i64, out: *mut Tm) -> *mut Tm;
        fn mktime64(t: *mut Tm) -> i64;
    }
    #[cfg(not(all(target_os = "android", target_pointer_width = "32")))]
    unsafe extern "C" {
        fn localtime_r(t: *const c_long, out: *mut Tm) -> *mut Tm;
        fn mktime(t: *mut Tm) -> c_long;
    }

    #[cfg(target_os = "linux")]
    pub fn short_date_time(p: &super::Parts) -> Option<String> {
        use std::sync::OnceLock;
        type Locale = *mut core::ffi::c_void;
        unsafe extern "C" {
            fn newlocale(mask: c_int, name: *const c_char, base: Locale) -> Locale;
            fn nl_langinfo_l(item: c_int, l: Locale) -> *const c_char;
            fn strftime_l(out: *mut c_char, room: usize, format: *const c_char, t: *const Tm, l: Locale) -> usize;
        }
        // glibc's and musl's
        const LC_TIME_MASK: c_int = 1 << 2;
        const T_FMT: c_int = 0x2002A;
        /// (the locale, kept for good; whether its hours are twelve)
        static LOCALE: OnceLock<(usize, bool)> = OnceLock::new();
        let &(locale, half) = LOCALE.get_or_init(|| {
            // SAFETY: the environment's own locale, for the times alone; no base.
            let l = unsafe { newlocale(LC_TIME_MASK, c"".as_ptr(), core::ptr::null_mut()) };
            if l.is_null() {
                return (0, false);
            }
            // SAFETY: a locale just made; the text is the C library's, or null.
            let format = unsafe { nl_langinfo_l(T_FMT, l) };
            // SAFETY: as above.
            let format = if format.is_null() { String::new() } else { unsafe { CStr::from_ptr(format) }.to_string_lossy().into_owned() };
            (l as usize, ["%r", "%I", "%l"].iter().any(|f| format.contains(f)))
        });
        if locale == 0 {
            return None;
        }
        let mut t = Tm::zeroed();
        (t.tm_year, t.tm_mon, t.tm_mday) = (p.year - 1900, p.month as c_int - 1, p.day as c_int);
        (t.tm_hour, t.tm_min, t.tm_sec) = (p.hour as c_int, p.minute as c_int, p.second as c_int);
        let write = |format: &CStr| {
            let mut buf = [0u8; 96];
            // SAFETY: a buffer of the room said, a format ended by its NUL, fields in range.
            let n = unsafe { strftime_l(buf.as_mut_ptr().cast(), buf.len(), format.as_ptr(), &t, locale as Locale) };
            (n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned())
        };
        Some(format!("{} {}", write(c"%x")?, write(if half { c"%I:%M %p" } else { c"%H:%M" })?))
    }

    pub fn local_time(utc_ms: i64) -> Option<LocalTime> {
        let secs = utc_ms.div_euclid(1000);
        let mut t = Tm::zeroed();
        #[cfg(all(target_os = "android", target_pointer_width = "32"))]
        // SAFETY: valid in and out pointers.
        let ok = unsafe { !localtime64_r(&secs, &mut t).is_null() };
        #[cfg(not(all(target_os = "android", target_pointer_width = "32")))]
        let ok = {
            let st = secs as c_long;
            // SAFETY: valid in and out pointers.
            st as i64 == secs && unsafe { !localtime_r(&st, &mut t).is_null() }
        };
        if !ok {
            return None;
        }
        let abbr = if t.tm_zone.is_null() {
            None
        } else {
            // SAFETY: the C library points tm_zone at a NUL-terminated name it keeps.
            let s = unsafe { CStr::from_ptr(t.tm_zone) }.to_string_lossy().into_owned();
            alphabetic(&s).then_some(s)
        };
        #[allow(clippy::useless_conversion)] // c_long is i32 on the 32-bit targets
        let gmtoff = i64::from(t.tm_gmtoff);
        Some(LocalTime { local_ms: utc_ms + gmtoff * 1000, dst: t.tm_isdst > 0, abbr })
    }

    pub fn utc_of_local(local_ms: i64, y: i32, m: i32, d: i32, ms_of_day: i32) -> i64 {
        let mut t = Tm::zeroed();
        t.tm_year = y - 1900;
        t.tm_mon = m - 1;
        t.tm_mday = d;
        t.tm_hour = ms_of_day / 3_600_000;
        t.tm_min = ms_of_day / 60_000 % 60;
        t.tm_sec = ms_of_day / 1000 % 60;
        t.tm_isdst = -1; // whatever the zone says it was then
        #[cfg(all(target_os = "android", target_pointer_width = "32"))]
        // SAFETY: `t` is a valid tm.
        let secs = unsafe { mktime64(&mut t) };
        #[cfg(not(all(target_os = "android", target_pointer_width = "32")))]
        // SAFETY: `t` is a valid tm.
        let secs = unsafe { mktime(&mut t) } as i64;
        // -1 is a real moment too (1969-12-31 23:59:59 UTC): not taken as a failure --
        // unless that moment is not this wall clock: then mktime refused the date. Apple's
        // does for any year before 1900 (glibc's takes them all). The zone's offset there,
        // as localtime_r has it (which reaches those years), gives the moment instead: read
        // at the wall clock taken as UTC, then again at the moment that gives (DIL's
        // utc_ms_of, the same fix; R12, 2026-12-11).
        let genuine = || local_time(-1000).is_some_and(|l| l.local_ms == local_ms.div_euclid(1000) * 1000);
        if secs == -1 && !genuine() {
            let off = |utc: i64| local_time(utc).map_or(0, |l| l.local_ms - utc);
            let guess = local_ms - off(local_ms);
            return local_ms - off(guess);
        }
        secs * 1000 + (ms_of_day % 1000) as i64
    }
}

// A device with no operating system has no time zone to ask for: its clock is UTC.
#[cfg(not(any(windows, unix)))]
mod imp {
    use super::LocalTime;

    pub fn local_time(utc_ms: i64) -> Option<LocalTime> {
        Some(LocalTime { local_ms: utc_ms, dst: false, abbr: None })
    }

    pub fn utc_of_local(local_ms: i64, _y: i32, _m: i32, _d: i32, _ms_of_day: i32) -> i64 {
        local_ms
    }
}

/// The machine's wall clock at a UTC moment. None when the system cannot convert it
/// (a 32-bit time_t past 2038).
pub fn local_time(utc_ms: i64) -> Option<LocalTime> {
    imp::local_time(utc_ms)
}

/// The UTC moment of a wall-clock one on the machine's clock: `local_ms` and its fields
/// (year, month 1..12, day, ms of the day). A time a DST change skips or repeats is taken
/// as the zone's rules say (mktime's tm_isdst = -1, Windows' own choice).
pub fn utc_of_local(local_ms: i64, y: i32, m: i32, d: i32, ms_of_day: i32) -> i64 {
    imp::utc_of_local(local_ms, y, m, d, ms_of_day)
}

/// An environment variable, as the time functions see it: on Windows the C runtime's
/// copy (which `_putenv_s` changes), elsewhere the process's. None when unset or empty.
pub fn env(name: &str) -> Option<String> {
    #[cfg(windows)]
    return imp::crt_env(name);
    #[cfg(not(windows))]
    return std::env::var(name).ok().filter(|v| !v.is_empty());
}

/// Android's system property ("persist.sys.timezone"); None when unset.
#[cfg(target_os = "android")]
pub fn system_property(name: &str) -> Option<String> {
    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> core::ffi::c_int;
    }
    let mut key: Vec<u8> = name.bytes().collect();
    key.push(0);
    let mut value: [c_char; 92] = [0; 92]; // PROP_VALUE_MAX
    // SAFETY: `key` is NUL-terminated; `value` holds PROP_VALUE_MAX bytes.
    let n = unsafe { __system_property_get(key.as_ptr().cast(), value.as_mut_ptr()) };
    (n > 0).then(|| c_text(&value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_as_seconds() {
        assert_eq!(seconds_of(&Parts { year: 1970, month: 1, day: 1, ..Parts::default() }), 0);
        assert_eq!(seconds_of(&Parts { year: 2000, month: 2, day: 29, hour: 12, minute: 30, second: 5 }), 951_827_405);
        assert_eq!(seconds_of(&Parts { year: 1950, month: 12, day: 31, ..Parts::default() }), -599_702_400);
    }

    #[test]
    fn round_trips_through_the_machine_zone() {
        // 2026-07-01 12:00:00.250 UTC
        let utc = 1_782_907_200_250;
        let l = local_time(utc).unwrap();
        let days = l.local_ms.div_euclid(86_400_000);
        let ms = (l.local_ms - days * 86_400_000) as i32;
        // 2026-07-01 is day 20635; the local day is that one or a neighbour
        assert!((20634..=20636).contains(&days));
        let (y, m, d) = match days {
            20634 => (2026, 6, 30),
            20635 => (2026, 7, 1),
            _ => (2026, 7, 2),
        };
        assert_eq!(utc_of_local(l.local_ms, y, m, d, ms), utc);
        assert!(alphabetic("CEST") && !alphabetic("-03") && !alphabetic(""));
    }
}
