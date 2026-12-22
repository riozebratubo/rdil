//! The Win32 and Universal CRT declarations rdil-sys uses (kernel32, ucrt). Raw: the safe
//! wrappers are in the modules that use them.

#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]

use core::ffi::{c_char, c_int, c_void};

pub type BOOL = i32;
pub type HMODULE = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FILETIME {
    pub dwLowDateTime: u32,
    pub dwHighDateTime: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TIME_ZONE_INFORMATION {
    pub Bias: i32,
    pub StandardName: [u16; 32],
    pub StandardDate: SYSTEMTIME,
    pub StandardBias: i32,
    pub DaylightName: [u16; 32],
    pub DaylightDate: SYSTEMTIME,
    pub DaylightBias: i32,
}

pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn FileTimeToSystemTime(ft: *const FILETIME, st: *mut SYSTEMTIME) -> BOOL;
    pub fn SystemTimeToFileTime(st: *const SYSTEMTIME, ft: *mut FILETIME) -> BOOL;
    /// The first argument is a DYNAMIC_TIME_ZONE_INFORMATION; rdil passes null (the zone
    /// in effect, with its rules for that year).
    pub fn SystemTimeToTzSpecificLocalTimeEx(tz: *const c_void, utc: *const SYSTEMTIME, local: *mut SYSTEMTIME) -> BOOL;
    pub fn TzSpecificLocalTimeToSystemTimeEx(tz: *const c_void, local: *const SYSTEMTIME, utc: *mut SYSTEMTIME) -> BOOL;
    pub fn GetTimeZoneInformation(tz: *mut TIME_ZONE_INFORMATION) -> u32;
    pub fn GetTimeZoneInformationForYear(year: u16, dtz: *const c_void, tz: *mut TIME_ZONE_INFORMATION) -> BOOL;
    pub fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> HMODULE;
    pub fn GetProcAddress(module: HMODULE, name: *const c_char) -> *mut c_void;
}

/// The Microsoft C runtime's `struct tm`: nine ints, no gmtoff or zone.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct tm {
    pub tm_sec: c_int,
    pub tm_min: c_int,
    pub tm_hour: c_int,
    pub tm_mday: c_int,
    pub tm_mon: c_int,
    pub tm_year: c_int,
    pub tm_wday: c_int,
    pub tm_yday: c_int,
    pub tm_isdst: c_int,
}

// The Universal CRT, which Rust's std links on the MSVC targets already.
unsafe extern "C" {
    pub fn getenv_s(required: *mut usize, buf: *mut c_char, size: usize, name: *const c_char) -> c_int;
    pub fn _putenv_s(name: *const c_char, value: *const c_char) -> c_int;
    pub fn _tzset();
    pub fn _localtime64_s(out: *mut tm, t: *const i64) -> c_int;
    pub fn _mktime64(t: *mut tm) -> i64;
    pub fn _mkgmtime64(t: *mut tm) -> i64;
    pub fn _get_tzname(len: *mut usize, buf: *mut c_char, size: usize, index: c_int) -> c_int;
}
