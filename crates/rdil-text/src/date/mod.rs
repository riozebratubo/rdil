//! rdil's `date` value and its calendar (DIL's `dil_date`): what `Date.*`, `Calendar.*`,
//! `Dil.formatDate` and a date's own functions compile to.
//!
//! A date is a moment on a WALL CLOCK: a day and a time in that day, both plain i32s, and
//! the zone whose clock it is. The zone is the machine's own (0, what every date is unless
//! something says otherwise), UTC, a fixed offset ("+05:30") or a named IANA zone
//! ("America/Sao_Paulo"). One type serves for a calendar day and for an instant.
//!
//! Calendar arithmetic (add_days, add_months, start_of_week...) moves the wall clock and
//! keeps the zone; elapsed time (add_ms, ms_to...) goes through the instant, so "two hours
//! from now" is two hours whatever a DST change does in between. A wall-clock time a DST
//! change skips or repeats is resolved when the date becomes an instant: a skipped one is
//! read with the offset before the change, a repeated one is the first.
//!
//! The machine's zone is read through rdil-sys (on Android, by its name through `zone`'s own
//! TZif reader; `set_local_clock` puts a stand-in in its
//! place); the system's 12/24-hour setting is pushed by the host (`set_system_24_hour`).
//!
//! Names, formats and the first day of the week come from the active language: English,
//! Portuguese, Spanish, French, German and Italian built in, or a CLDR
//! locale the app registers (`locale`). Any other language reads as English.

pub mod parse;
pub mod relative;
pub mod zone;

use crate::i18n;
use crate::locale::{self, Data};
use rdil_core::text::{push_i64, push_pad};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, RwLock};

/// Milliseconds in a day.
pub const DAY: i64 = 86_400_000;

/// Locale.LongFormat, ShortFormat and NarrowFormat, and Dil.TextDate, ISODate,
/// RFC2822Date and ISODateWithMs (numbered apart, as DIL passes both as an int).
pub mod format {
    pub const LONG: i32 = 0;
    pub const SHORT: i32 = 1;
    pub const NARROW: i32 = 2;
    pub const TEXT_DATE: i32 = 256;
    pub const ISO_DATE: i32 = 257;
    pub const RFC2822_DATE: i32 = 264;
    pub const ISO_DATE_WITH_MS: i32 = 265;
}

/// A moment on a wall clock (see the module). `days == Date::INVALID`: no date.
#[derive(Clone, Copy, Debug)]
pub struct Date {
    /// days since 1970-01-01 on the zone's calendar
    pub days: i32,
    /// milliseconds since midnight there, 0 .. 86399999
    pub ms: i32,
    /// 0: the machine's zone; else a handle `zone::find` / `zone::named` gave
    pub zone: i32,
}

impl Default for Date {
    fn default() -> Self {
        Date { days: Date::INVALID, ms: 0, zone: 0 }
    }
}

impl Date {
    pub const INVALID: i32 = i32::MIN;

    pub fn invalid() -> Date {
        Date::default()
    }

    pub fn valid(&self) -> bool {
        self.days != Date::INVALID
    }

    fn same_clock(&self, o: &Date) -> bool {
        self.zone == o.zone || !self.valid() || !o.valid()
    }
}

/// Ordered by moment; an invalid date sorts before every real one. Two dates in one zone
/// compare their wall clocks; in two, their instants (moments).
impl PartialEq for Date {
    fn eq(&self, o: &Date) -> bool {
        if self.same_clock(o) {
            self.days == o.days && self.ms == o.ms
        } else {
            compare(self, o) == 0
        }
    }
}

impl Eq for Date {}

impl PartialOrd for Date {
    fn partial_cmp(&self, o: &Date) -> Option<core::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Date {
    fn cmp(&self, o: &Date) -> core::cmp::Ordering {
        let c = if self.same_clock(o) {
            if !self.valid() || !o.valid() {
                (self.valid() as i32) - (o.valid() as i32)
            } else {
                match (self.days, self.ms).cmp(&(o.days, o.ms)) {
                    core::cmp::Ordering::Less => -1,
                    core::cmp::Ordering::Equal => 0,
                    core::cmp::Ordering::Greater => 1,
                }
            }
        } else {
            compare(self, o)
        };
        c.cmp(&0)
    }
}

/// By instant, for two dates in different zones: -1, 0 or 1.
pub fn compare(a: &Date, b: &Date) -> i32 {
    if !a.valid() || !b.valid() {
        return (a.valid() as i32) - (b.valid() as i32);
    }
    if a.zone == b.zone {
        return match (a.days, a.ms).cmp(&(b.days, b.ms)) {
            core::cmp::Ordering::Less => -1,
            core::cmp::Ordering::Equal => 0,
            core::cmp::Ordering::Greater => 1,
        };
    }
    let (x, y) = (a.to_epoch_ms(), b.to_epoch_ms());
    (x > y) as i32 - (x < y) as i32
}

// ---- the civil calendar -------------------------------------------------------------

/// Floor division (every divisor here is positive, where floor and Euclid agree).
pub(crate) fn floor_div(a: i64, b: i64) -> i64 {
    debug_assert!(b > 0);
    a.div_euclid(b)
}

/// Days since 1970-01-01 for a proleptic Gregorian year, month 1..12, day 1..31 (Howard
/// Hinnant's algorithm).
pub(crate) fn days_from_civil(y: i64, m: i32, d: i32) -> i32 {
    let y = y - i64::from(m <= 2);
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mm = m as i64;
    let doy = (153 * (if mm > 2 { mm - 3 } else { mm + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146097 + doe - 719468) as i32
}

/// (year, month 1..12, day 1..31) of days since 1970-01-01.
pub(crate) fn civil_from_days(z: i32) -> (i32, i32, i32) {
    let zz = z as i64 + 719468;
    let era = (if zz >= 0 { zz } else { zz - 146096 }) / 146097;
    let doe = zz - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as i32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as i32;
    ((yoe + era * 400 + i64::from(m <= 2)) as i32, m, d)
}

/// 0 Sunday .. 6 Saturday (1970-01-01 was a Thursday).
pub(crate) fn weekday_of(days: i32) -> i32 {
    ((days as i64 % 7 + 7 + 4) % 7) as i32
}

/// A date from days and milliseconds that may run over, on `zone`'s clock; invalid far
/// outside any calendar.
pub(crate) fn make(days: i64, ms: i64, zone: i32) -> Date {
    let days = days + floor_div(ms, DAY);
    let ms = ms - floor_div(ms, DAY) * DAY;
    if !(-1_000_000_000..=1_000_000_000).contains(&days) {
        return Date::invalid();
    }
    Date { days: days as i32, ms: ms as i32, zone }
}

fn local_ms(d: &Date) -> i64 {
    d.days as i64 * DAY + d.ms as i64
}

pub(crate) fn from_local_ms(local: i64, zone: i32) -> Date {
    make(floor_div(local, DAY), local - floor_div(local, DAY) * DAY, zone)
}

pub fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_year(y: i32) -> i32 {
    if is_leap_year(y) { 366 } else { 365 }
}

/// The days of a month (0-based, free to run over as in `from_ymd`).
pub fn days_in_month(year: i32, month: i32) -> i32 {
    const DAYS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let months = year as i64 * 12 + month as i64;
    let y = floor_div(months, 12) as i32;
    let m = (months - y as i64 * 12) as usize;
    if m == 1 && is_leap_year(y) { 29 } else { DAYS[m] }
}

/// ISO 8601: 52 or 53 (December 28 is always in the last week).
pub fn weeks_in_year(year: i32) -> i32 {
    let dec28 = from_ymd(year, 11, 28, 0, 0, 0, 0);
    if dec28.valid() { dec28.iso_week() } else { 0 }
}

// ---- the machine's clock --------------------------------------------------------------

/// A stand-in for the machine's time zone (a test pinning one). Without one, the
/// machine's own is read through rdil-sys, as DIL reads the C runtime's.
pub trait LocalClock: Send + Sync {
    /// UTC ms -> the wall clock there (ms since 1970-01-01 on the local calendar), and
    /// whether it is daylight time and the zone's abbreviation ("CEST"; None when it has
    /// only a number). None when the moment cannot be converted.
    fn local_of(&self, utc_ms: i64) -> Option<(i64, bool, Option<String>)>;
    /// A wall-clock moment (year, month 1..12, day, ms of the day) -> UTC ms, a time a
    /// DST change skips or repeats taken as the zone's rules say.
    fn utc_of(&self, y: i32, m: i32, d: i32, ms_of_day: i32) -> i64;
    /// The machine's zone by IANA name ("America/Sao_Paulo"); "" when unknown.
    fn zone_name(&self) -> String;
}

static LOCAL: RwLock<Option<Box<dyn LocalClock>>> = RwLock::new(None);
static SYSTEM_24: AtomicI32 = AtomicI32::new(-1);

/// Puts a stand-in in place of the machine's zone (None: the machine's again).
pub fn set_local_clock(c: Option<Box<dyn LocalClock>>) {
    *LOCAL.write().unwrap_or_else(|e| e.into_inner()) = c;
}

/// The system's 12/24-hour setting, which the host pushes: 1 24-hour, 0 12-hour, -1 unsaid.
pub fn set_system_24_hour(v: i32) {
    SYSTEM_24.store(v, Ordering::Relaxed);
}

/// UTC ms -> the machine's wall clock; None when the system cannot convert it.
fn local_of(utc_ms: i64) -> Option<(i64, bool, Option<String>)> {
    let g = LOCAL.read().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(c) => c.local_of(utc_ms),
        None => {
            drop(g);
            if let Some(z) = machine_named_zone() {
                let (off, dst, abbr) = zone_offset(z, utc_ms);
                return Some((utc_ms + off, dst, abbr));
            }
            rdil_sys::time::local_time(utc_ms).map(|l| (l.local_ms, l.dst, l.abbr))
        }
    }
}

fn utc_of_local(local: i64) -> i64 {
    let days = floor_div(local, DAY);
    let (y, m, d) = civil_from_days(days as i32);
    let ms = (local - days * DAY) as i32;
    let g = LOCAL.read().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(c) => c.utc_of(y, m, d, ms),
        None => {
            drop(g);
            match machine_named_zone() {
                Some(z) => zone_utc(z, local),
                None => rdil_sys::time::utc_of_local(local, y, m, d, ms),
            }
        }
    }
}

/// Android: the machine's zone read by its name (persist.sys.timezone) through rdil's own
/// TZif reader, as a named zone is. Bionic's 64-bit-time shim on the 32-bit ABIs
/// (localtime64_r, mktime64) is wrong around 1970 (a two-hour offset, then a year's jump:
/// found on the phone 2026-12-05), and one code path serves both ABIs. None elsewhere, and
/// when the name is unknown: the C library then.
fn machine_named_zone() -> Option<i32> {
    #[cfg(target_os = "android")]
    {
        let name = zone::machine_zone_name();
        if name.is_empty() {
            return None;
        }
        zone::find(&name).filter(|&z| z > 0)
    }
    #[cfg(not(target_os = "android"))]
    None
}

pub(crate) fn local_zone_name() -> String {
    let g = LOCAL.read().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(c) => c.zone_name(),
        None => zone::machine_zone_name(),
    }
}

/// The machine's zone by IANA name; "" when the system does not say.
pub fn local_zone() -> String {
    local_zone_name()
}

// ---- the zones' registry ----------------------------------------------------------------

/// A named zone's rules (zone.rs reads them from the system's tz data).
pub trait NamedZone: Send + Sync {
    /// Local minus UTC, in ms, at the UTC instant; whether it is daylight time; and the
    /// abbreviation the tz data gives ("CEST", "-03").
    fn offset_at(&self, utc_ms: i64) -> (i64, bool, Option<String>);
}

struct ZoneRec {
    id: String,
    /// local minus UTC, for a fixed zone
    fixed: i64,
    named: Option<Box<dyn NamedZone>>,
}

/// Append-only: a handle names the same zone for the life of the process. 0 is the
/// machine's zone and has no entry.
static ZONES: RwLock<Vec<ZoneRec>> = RwLock::new(Vec::new());
static ZONE_MU: Mutex<()> = Mutex::new(());

fn with_zone<R>(zone: i32, f: impl FnOnce(&ZoneRec) -> R) -> Option<R> {
    if zone <= 0 {
        return None;
    }
    let z = ZONES.read().unwrap_or_else(|e| e.into_inner());
    z.get(zone as usize - 1).map(f)
}

/// Registers a zone (once per id; later calls return its handle). -1 when full.
pub(crate) fn register_zone(id: &str, fixed: i64, named: Option<Box<dyn NamedZone>>) -> i32 {
    let _g = ZONE_MU.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = find_zone(id) {
        return i;
    }
    let mut z = ZONES.write().unwrap_or_else(|e| e.into_inner());
    if z.len() >= 64 * 64 - 1 {
        return -1;
    }
    z.push(ZoneRec { id: id.into(), fixed, named });
    z.len() as i32
}

/// The handle of a zone already registered, or None.
pub(crate) fn find_zone(id: &str) -> Option<i32> {
    let z = ZONES.read().unwrap_or_else(|e| e.into_inner());
    z.iter().position(|r| r.id == id).map(|i| i as i32 + 1)
}

pub(crate) fn zone_id(zone: i32) -> String {
    with_zone(zone, |r| r.id.clone()).unwrap_or_default()
}

/// The handle UTC always has.
pub fn utc_zone() -> i32 {
    static UTC: AtomicI32 = AtomicI32::new(0);
    let z = UTC.load(Ordering::Acquire);
    if z != 0 {
        return z;
    }
    let z = register_zone("UTC", 0, None);
    UTC.store(z, Ordering::Release);
    z
}

// ---- numbers as text, without core::fmt (no fmt in release paths) -----

/// `n` in decimal.
pub(crate) fn num(n: i64) -> String {
    let mut s = String::new();
    push_i64(&mut s, n);
    s
}

/// `n` with at least `width` digits ("%0*d"; a negative `n` gets its sign first).
pub(crate) fn pad(n: i64, width: usize) -> String {
    let mut s = String::new();
    pad_to(&mut s, n, width);
    s
}

pub(crate) fn pad_to(out: &mut String, n: i64, width: usize) {
    if n < 0 {
        out.push('-');
    }
    push_pad(out, n.unsigned_abs(), width);
}

/// "+05:30" (colon) or "+0530".
pub(crate) fn offset_text(offset_ms: i64, colon: bool) -> String {
    let mins = floor_div(offset_ms, 60000);
    let a = mins.abs();
    let mut s = String::with_capacity(6);
    s.push(if mins < 0 { '-' } else { '+' });
    pad_to(&mut s, a / 60, 2);
    if colon {
        s.push(':');
    }
    pad_to(&mut s, a % 60, 2);
    s
}

/// "GMT-3", "GMT+5:30", "GMT": an offset with no abbreviation, as ICU writes it.
pub(crate) fn gmt_name(offset_ms: i64) -> String {
    let mins = floor_div(offset_ms, 60000);
    let mut s = String::from("GMT");
    if mins == 0 {
        return s;
    }
    let a = mins.abs();
    s.push(if mins < 0 { '-' } else { '+' });
    push_i64(&mut s, a / 60);
    if a % 60 != 0 {
        s.push(':');
        pad_to(&mut s, a % 60, 2);
    }
    s
}

/// "UTC", "Z", "GMT", "+05:30", "-0300", "+02", "UTC+2", "GMT-3": the fixed zone's handle;
/// None when `text` is none of those forms.
pub(crate) fn fixed_zone(text: &str) -> Option<i32> {
    if matches!(text, "Z" | "UTC" | "GMT" | "z" | "utc" | "Etc/UTC" | "Etc/GMT") {
        return Some(utc_zone());
    }
    let s = text.strip_prefix("UTC").or_else(|| text.strip_prefix("GMT")).unwrap_or(text);
    let b = s.as_bytes();
    if b.len() < 2 || !matches!(b[0], b'+' | b'-') {
        return None;
    }
    let mut i = 1;
    while i < b.len() && b[i].is_ascii_digit() && i - 1 < 4 {
        i += 1;
    }
    let digits = i - 1;
    let num = &s[1..i];
    let (h, m): (i64, i64);
    if i < b.len() && b[i] == b':' {
        if !(1..=2).contains(&digits) || b.len() != i + 3 || !b[i + 1].is_ascii_digit() || !b[i + 2].is_ascii_digit() {
            return None;
        }
        h = num.parse().ok()?;
        m = s[i + 1..].parse().ok()?;
    } else if i != b.len() {
        return None;
    } else if (1..=2).contains(&digits) {
        h = num.parse().ok()?;
        m = 0;
    } else if digits == 4 {
        h = num[..2].parse().ok()?;
        m = num[2..].parse().ok()?;
    } else {
        return None;
    }
    if h > 18 || m > 59 {
        return None;
    }
    let off = if b[0] == b'-' { -1 } else { 1 } * (h * 3_600_000 + m * 60_000);
    if off == 0 {
        return Some(utc_zone());
    }
    let z = register_zone(&offset_text(off, true), off, None);
    (z >= 0).then_some(z)
}

/// Local minus UTC at the instant, in the zone; whether daylight time; the abbreviation.
pub(crate) fn zone_offset(zone: i32, utc_ms: i64) -> (i64, bool, Option<String>) {
    if zone == 0 {
        return match local_of(utc_ms) {
            Some((local, dst, abbr)) => (local - utc_ms, dst, abbr),
            None => (0, false, None),
        };
    }
    with_zone(zone, |r| match &r.named {
        Some(n) => n.offset_at(utc_ms),
        None => (r.fixed, false, (r.fixed == 0).then(|| String::from("UTC"))),
    })
    .unwrap_or((0, false, None))
}

/// The instant of a wall-clock moment in a zone known only by its offsets: of the (at
/// most two) offsets a day either side, the one that reads back as that wall clock (the
/// earlier when both do); the one before the change when neither does.
fn resolve_named(z: &dyn NamedZone, local: i64) -> i64 {
    let before = z.offset_at(local - DAY).0;
    let after = z.offset_at(local + DAY).0;
    let (u1, u2) = (local - before, local - after);
    let ok1 = z.offset_at(u1).0 == before;
    let ok2 = z.offset_at(u2).0 == after;
    match (ok1, ok2) {
        (true, true) => u1.min(u2),
        (true, false) => u1,
        (false, true) => u2,
        _ => u1,
    }
}

/// The instant of a wall-clock moment (ms since 1970-01-01 on the zone's calendar).
pub(crate) fn zone_utc(zone: i32, local: i64) -> i64 {
    if zone == 0 {
        return utc_of_local(local);
    }
    with_zone(zone, |r| match &r.named {
        Some(n) => resolve_named(n.as_ref(), local),
        None => local - r.fixed,
    })
    .unwrap_or(local)
}

// ---- making -----------------------------------------------------------------------------

/// `new Date(year, month, day, hour, minute, second, ms)` as JavaScript reads it: month
/// 0-based, every field free to run over or under. On the machine's clock.
pub fn from_ymd(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32, ms: i32) -> Date {
    let months = year as i64 * 12 + month as i64;
    let y = floor_div(months, 12);
    let m = (months - y * 12) as i32;
    if !(-5_000_000..=5_000_000).contains(&y) {
        return Date::invalid();
    }
    let days = days_from_civil(y, m + 1, 1) as i64 + day as i64 - 1;
    let time = hour as i64 * 3_600_000 + minute as i64 * 60_000 + second as i64 * 1000 + ms as i64;
    make(days, time, 0)
}

/// Whole milliseconds since 1970-01-01T00:00:00Z, through the machine's zone.
pub fn from_epoch_ms(utc_ms: i64) -> Date {
    match local_of(utc_ms) {
        Some((local, _, _)) => from_local_ms(local, 0),
        None => Date::invalid(),
    }
}

/// ...through `zone`.
pub fn from_epoch_ms_in(utc_ms: i64, zone: i32) -> Date {
    if zone == 0 {
        return from_epoch_ms(utc_ms);
    }
    if with_zone(zone, |_| ()).is_none() {
        return Date::invalid();
    }
    from_local_ms(utc_ms + zone_offset(zone, utc_ms).0, zone)
}

thread_local! {
    static TEST_NOW_MS: std::cell::Cell<i64> = const { std::cell::Cell::new(-1) };
}

/// A test's clock (DIL's date_test_set_now): on this thread now() answers this instant
/// until it is moved; -1 is the system's again.
pub fn test_set_now(utc_ms: i64) {
    TEST_NOW_MS.with(|t| t.set(utc_ms));
}

pub fn now() -> Date {
    let set = TEST_NOW_MS.with(std::cell::Cell::get);
    if set >= 0 {
        return from_epoch_ms(set);
    }
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    from_epoch_ms(ms)
}

pub fn today() -> Date {
    now().start_of_day()
}

#[derive(Clone, Copy)]
struct Ymd {
    y: i32,
    /// 0..11
    m: i32,
    d: i32,
}

fn ymd_of(d: &Date) -> Ymd {
    let (y, m, dd) = civil_from_days(d.days);
    Ymd { y, m: m - 1, d: dd }
}

/// A date's fields replaced, the day clamped to its month's last when `clamp`.
fn rebuild(d: &Date, year: i64, month: i64, day: i32, ms: i64, clamp: bool) -> Date {
    let months = year * 12 + month;
    let ny = floor_div(months, 12);
    let nm = (months - ny * 12) as i32;
    if !(-5_000_000..=5_000_000).contains(&ny) {
        return Date::invalid();
    }
    let day = if clamp { day.min(days_in_month(ny as i32, nm)) } else { day };
    make(days_from_civil(ny, nm + 1, 1) as i64 + day as i64 - 1, ms, d.zone)
}

/// The Thursday of the date's ISO week: its year is the week's year.
fn iso_thursday(days: i32) -> i32 {
    days - (weekday_of(days) + 6) % 7 + 3
}

impl Date {
    pub fn to_epoch_ms(&self) -> i64 {
        if !self.valid() {
            return 0;
        }
        zone_utc(self.zone, local_ms(self))
    }

    // ---- reading: 0 for an invalid date ----

    pub fn year(&self) -> i32 {
        if self.valid() { ymd_of(self).y } else { 0 }
    }
    /// 0..11
    pub fn month(&self) -> i32 {
        if self.valid() { ymd_of(self).m } else { 0 }
    }
    /// 1..31
    pub fn day(&self) -> i32 {
        if self.valid() { ymd_of(self).d } else { 0 }
    }
    /// 0 Sunday .. 6 Saturday
    pub fn weekday(&self) -> i32 {
        if self.valid() { weekday_of(self.days) } else { 0 }
    }
    pub fn hours(&self) -> i32 {
        if self.valid() { self.ms / 3_600_000 } else { 0 }
    }
    pub fn minutes(&self) -> i32 {
        if self.valid() { self.ms / 60_000 % 60 } else { 0 }
    }
    pub fn seconds(&self) -> i32 {
        if self.valid() { self.ms / 1000 % 60 } else { 0 }
    }
    pub fn millis(&self) -> i32 {
        if self.valid() { self.ms % 1000 } else { 0 }
    }
    /// 1..366
    pub fn day_of_year(&self) -> i32 {
        if !self.valid() {
            return 0;
        }
        self.days - days_from_civil(ymd_of(self).y as i64, 1, 1) + 1
    }
    /// ISO 8601, 1..53
    pub fn iso_week(&self) -> i32 {
        if !self.valid() {
            return 0;
        }
        let th = iso_thursday(self.days);
        let (y, _, _) = civil_from_days(th);
        (th - days_from_civil(y as i64, 1, 1)) / 7 + 1
    }
    /// the year the ISO week belongs to
    pub fn iso_week_year(&self) -> i32 {
        if self.valid() { civil_from_days(iso_thursday(self.days)).0 } else { 0 }
    }

    /// Minutes east of UTC then, in the date's zone (-180 in Sao Paulo).
    pub fn utc_offset(&self) -> i32 {
        if !self.valid() {
            return 0;
        }
        floor_div(zone_offset(self.zone, self.to_epoch_ms()).0, 60000) as i32
    }

    pub fn is_dst(&self) -> bool {
        self.valid() && zone_offset(self.zone, self.to_epoch_ms()).1
    }

    // ---- arithmetic: an invalid date stays invalid ----

    pub fn start_of_day(&self) -> Date {
        Date { ms: 0, ..*self }
    }
    pub fn end_of_day(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        Date { ms: (DAY - 1) as i32, ..*self }
    }
    /// midnight of the active language's first day of the week
    pub fn start_of_week(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        let back = (weekday_of(self.days) - first_day_of_week() + 7) % 7;
        make(self.days as i64 - back as i64, 0, self.zone)
    }
    pub fn end_of_week(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        make(self.start_of_week().days as i64 + 6, DAY - 1, self.zone)
    }
    pub fn start_of_month(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        make(self.days as i64 - (ymd_of(self).d as i64 - 1), 0, self.zone)
    }
    pub fn end_of_month(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = ymd_of(self);
        make(self.days as i64 - t.d as i64 + days_in_month(t.y, t.m) as i64, DAY - 1, self.zone)
    }
    pub fn start_of_year(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        make(days_from_civil(ymd_of(self).y as i64, 1, 1) as i64, 0, self.zone)
    }
    pub fn end_of_year(&self) -> Date {
        if !self.valid() {
            return *self;
        }
        make(days_from_civil(ymd_of(self).y as i64, 12, 31) as i64, DAY - 1, self.zone)
    }
    pub fn add_days(&self, n: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        make(self.days as i64 + n as i64, self.ms as i64, self.zone)
    }
    /// The same day of the month, clamped to the month's last day.
    pub fn add_months(&self, n: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = ymd_of(self);
        rebuild(self, t.y as i64, t.m as i64 + n as i64, t.d, self.ms as i64, true)
    }
    pub fn add_years(&self, n: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = ymd_of(self);
        rebuild(self, t.y as i64 + n as i64, t.m as i64, t.d, self.ms as i64, true)
    }
    pub fn with_year(&self, year: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = ymd_of(self);
        rebuild(self, year as i64, t.m as i64, t.d, self.ms as i64, true)
    }
    pub fn with_month(&self, month: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = ymd_of(self);
        rebuild(self, t.y as i64, month as i64, t.d, self.ms as i64, true)
    }
    pub fn with_day(&self, day: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = ymd_of(self);
        rebuild(self, t.y as i64, t.m as i64, day, self.ms as i64, false)
    }
    pub fn with_time(&self, hour: i32, minute: i32, second: i32, ms: i32) -> Date {
        if !self.valid() {
            return *self;
        }
        let t = hour as i64 * 3_600_000 + minute as i64 * 60_000 + second as i64 * 1000 + ms as i64;
        make(self.days as i64, t, self.zone)
    }
    /// Elapsed time, through the instant.
    pub fn add_ms(&self, ms: i64) -> Date {
        if !self.valid() {
            return *self;
        }
        if self.zone != 0 && with_zone(self.zone, |r| r.named.is_none()).unwrap_or(false) {
            return from_local_ms(local_ms(self) + ms, self.zone); // a fixed offset: no conversion
        }
        from_epoch_ms_in(self.to_epoch_ms() + ms, self.zone)
    }

    fn on_my_clock(&self, b: &Date) -> Date {
        if b.zone == self.zone { *b } else { b.to_zone(self.zone) }
    }

    /// Whole calendar days to `b` (put on this date's clock first).
    pub fn days_to(&self, b: &Date) -> i32 {
        if !self.valid() || !b.valid() {
            return 0;
        }
        self.on_my_clock(b).days - self.days
    }
    /// Whole months: one is whole once its day of the month and time of day are reached.
    pub fn months_to(&self, b: &Date) -> i32 {
        if !self.valid() || !b.valid() {
            return 0;
        }
        let c = self.on_my_clock(b);
        let (x, y) = (ymd_of(self), ymd_of(&c));
        let mut n = (y.y as i64 * 12 + y.m as i64) - (x.y as i64 * 12 + x.m as i64);
        let (ax, cy) = (x.d as i64 * DAY + self.ms as i64, y.d as i64 * DAY + c.ms as i64);
        if n > 0 && cy < ax {
            n -= 1;
        } else if n < 0 && cy > ax {
            n += 1;
        }
        n as i32
    }
    pub fn years_to(&self, b: &Date) -> i32 {
        self.months_to(b) / 12
    }
    /// Elapsed milliseconds to `b`, through the instants.
    pub fn ms_to(&self, b: &Date) -> i64 {
        if self.valid() && b.valid() { b.to_epoch_ms() - self.to_epoch_ms() } else { 0 }
    }
    pub fn same_day(&self, b: &Date) -> bool {
        self.valid() && b.valid() && self.days == self.on_my_clock(b).days
    }

    // ---- zones ----

    /// The same instant on another zone's clock; invalid for a zone that is none.
    pub fn to_zone(&self, zone: i32) -> Date {
        if !self.valid() || zone < 0 {
            return Date::invalid();
        }
        if zone == self.zone {
            return *self;
        }
        from_epoch_ms_in(self.to_epoch_ms(), zone)
    }
    pub fn to_zone_named(&self, name: &str) -> Date {
        match zone::find(name) {
            Some(z) => self.to_zone(z),
            None => Date::invalid(),
        }
    }
    /// The same wall clock, read as another zone's.
    pub fn with_zone(&self, name: &str) -> Date {
        match zone::find(name) {
            Some(z) if self.valid() => Date { zone: z, ..*self },
            _ => Date::invalid(),
        }
    }
    pub fn to_utc(&self) -> Date {
        self.to_zone(utc_zone())
    }
    pub fn to_local(&self) -> Date {
        self.to_zone(0)
    }
    /// The zone's name: an IANA name, "UTC", or an offset as "+05:30"; for the machine's
    /// zone, its IANA name.
    pub fn zone_id(&self) -> String {
        if !self.valid() {
            String::new()
        } else if self.zone == 0 {
            local_zone_name()
        } else {
            zone_id(self.zone)
        }
    }
}

/// The wall clock now in a zone; invalid when there is none of that name.
pub fn now_in(zone_name: &str) -> Date {
    now().to_zone_named(zone_name)
}

// ---- languages ---------------------------------------------------------------------------

/// A language's names and patterns: built in (recorded for en_US, pt_BR, es_ES, fr_FR,
/// de_DE, it_IT) or made from a registered CLDR locale.
#[derive(Clone)]
pub(crate) struct Lang {
    pub code: &'static str,
    /// standalone, long
    pub months: [&'static str; 12],
    /// standalone, short
    pub months_short: [&'static str; 12],
    /// inside a date, short; None: as months_short
    pub months_short_fmt: Option<[&'static str; 12]>,
    pub days: [&'static str; 7],
    pub days_short: [&'static str; 7],
    pub days_short_fmt: Option<[&'static str; 7]>,
    /// None: the first letter of the long name
    pub days_narrow: [Option<&'static str>; 7],
    pub long_format: &'static str,
    pub short_format: &'static str,
    pub first_day: i32,
    /// long, inside a date (a CLDR locale's); None: months
    pub months_fmt: Option<[&'static str; 12]>,
    pub months_narrow: Option<[&'static str; 12]>,
    pub am: &'static str,
    pub pm: &'static str,
    /// short, long
    pub time24: [Option<&'static str>; 2],
    pub time12: [Option<&'static str>; 2],
    /// 1 the locale's clock is 24-hour, 0 12-hour, -1 by language
    pub h24_default: i32,
    pub loc: Option<&'static Data>,
}

const NO7: [Option<&str>; 7] = [None; 7];

#[allow(clippy::too_many_arguments)] // one row of the table
const fn builtin(
    code: &'static str,
    months: [&'static str; 12],
    months_short: [&'static str; 12],
    months_short_fmt: Option<[&'static str; 12]>,
    days: [&'static str; 7],
    days_short: [&'static str; 7],
    days_short_fmt: Option<[&'static str; 7]>,
    days_narrow: [Option<&'static str>; 7],
    long_format: &'static str,
    short_format: &'static str,
    first_day: i32,
) -> Lang {
    Lang {
        code,
        months,
        months_short,
        months_short_fmt,
        days,
        days_short,
        days_short_fmt,
        days_narrow,
        long_format,
        short_format,
        first_day,
        months_fmt: None,
        months_narrow: None,
        am: "AM",
        pm: "PM",
        time24: [None, None],
        time12: [None, None],
        h24_default: -1,
        loc: None,
    }
}

static LANGS: [Lang; 6] = [
    builtin(
        "en",
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
        None,
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
        None,
        NO7,
        "dddd, MMMM d, yyyy",
        "M/d/yy",
        0,
    ),
    builtin(
        "pt",
        ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."],
        None,
        ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"],
        ["dom.", "seg.", "ter.", "qua.", "qui.", "sex.", "sáb."],
        None,
        NO7,
        "dddd, d 'de' MMMM 'de' yyyy",
        "dd/MM/yyyy",
        0,
    ),
    builtin(
        "es",
        ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"],
        None,
        ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"],
        ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
        None,
        [None, None, None, Some("X"), None, None, None],
        "dddd, d 'de' MMMM 'de' yyyy",
        "d/M/yy",
        1,
    ),
    builtin(
        "fr",
        ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
        None,
        ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"],
        ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
        None,
        NO7,
        "dddd d MMMM yyyy",
        "dd/MM/yyyy",
        1,
    ),
    builtin(
        "de",
        ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"],
        ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
        Some(["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."]),
        ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"],
        ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
        Some(["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."]),
        NO7,
        "dddd, d. MMMM yyyy",
        "dd.MM.yy",
        1,
    ),
    builtin(
        "it",
        ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
        ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"],
        None,
        ["domenica", "lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato"],
        ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
        None,
        NO7,
        "dddd d MMMM yyyy",
        "dd/MM/yy",
        1,
    ),
];

fn lang_of(d: &'static Data) -> Lang {
    Lang {
        code: d.tag,
        months: d.months_standalone,
        months_short: d.months_short_standalone,
        months_short_fmt: Some(d.months_short),
        days: d.days,
        days_short: d.days_short,
        days_short_fmt: None,
        days_narrow: d.days_narrow.map(Some),
        long_format: d.date_long,
        short_format: d.date_short,
        first_day: d.first_day as i32,
        months_fmt: Some(d.months),
        months_narrow: Some(d.months_narrow),
        am: d.am,
        pm: d.pm,
        time24: [Some(d.time_short_24), Some(d.time_long_24)],
        time12: [Some(d.time_short_12), Some(d.time_long_12)],
        h24_default: d.time_24_default as i32,
        loc: Some(d),
    }
}

/// A language's row: a registered locale when one is, else one of the six built in;
/// English when it is none of them.
pub(crate) fn lang_for(code: &str) -> Lang {
    if code == "C" {
        return LANGS[0].clone();
    }
    if let Some(d) = locale::find(code) {
        return lang_of(d);
    }
    let b = code.as_bytes();
    if b.len() >= 2 {
        for l in &LANGS {
            if b[..2].eq_ignore_ascii_case(l.code.as_bytes()) {
                return l.clone();
            }
        }
    }
    LANGS[0].clone()
}

pub(crate) fn lang() -> Lang {
    lang_for(&i18n::current_language())
}

pub(crate) fn english() -> &'static Lang {
    &LANGS[0]
}

fn native_digits_of(l: &Lang, ascii: &str) -> String {
    match l.loc.and_then(|d| d.digits) {
        None => ascii.into(),
        Some(dg) => {
            let mut out = String::with_capacity(ascii.len() * 2);
            for c in ascii.chars() {
                if c.is_ascii_digit() {
                    out.push_str(dg[(c as u8 - b'0') as usize]);
                } else {
                    out.push(c);
                }
            }
            out
        }
    }
}

/// ASCII digits in the active language's own ones.
pub(crate) fn native_digits(ascii: &str) -> String {
    native_digits_of(&lang(), ascii)
}

/// The first letter of a name, in capitals when it is ASCII: the narrow form.
fn narrow_of(s: &str) -> String {
    match s.chars().next() {
        Some(c) if c.is_ascii() => String::from(c.to_ascii_uppercase()),
        Some(c) => String::from(c),
        None => String::new(),
    }
}

fn short_month(l: &Lang, m: usize, in_date: bool) -> &'static str {
    match (in_date, l.months_short_fmt) {
        (true, Some(f)) => f[m],
        _ => l.months_short[m],
    }
}

fn short_day(l: &Lang, d: usize, in_date: bool) -> &'static str {
    match (in_date, l.days_short_fmt) {
        (true, Some(f)) => f[d],
        _ => l.days_short[d],
    }
}

/// "%04d" of the year, its sign first when negative ("-0050").
fn year_text(y: i32) -> String {
    pad(y as i64, 4)
}

/// 0 Sunday or 1 Monday (or the locale's own).
pub fn first_day_of_week() -> i32 {
    lang().first_day
}

/// A month (0..11) by name, standalone, in a `format::*` width.
pub fn month_name(month: i32, format: i32) -> String {
    if !(0..12).contains(&month) {
        return String::new();
    }
    let l = lang();
    let m = month as usize;
    match format {
        format::SHORT => l.months_short[m].into(),
        format::NARROW => l.months_narrow.map_or_else(|| narrow_of(l.months[m]), |n| n[m].into()),
        _ => l.months[m].into(),
    }
}

/// A weekday (0 Sunday .. 6) by name, standalone.
pub fn day_name(day: i32, format: i32) -> String {
    if !(0..7).contains(&day) {
        return String::new();
    }
    let l = lang();
    let d = day as usize;
    match format {
        format::SHORT => l.days_short[d].into(),
        format::NARROW => l.days_narrow[d].map_or_else(|| narrow_of(l.days[d]), String::from),
        _ => l.days[d].into(),
    }
}

/// Dil.locale(name).monthName and standaloneMonthName ("" is the active language).
pub fn month_name_in(locale: &str, month: i32, format: i32, standalone: bool) -> String {
    if !(0..12).contains(&month) {
        return String::new();
    }
    // The "C" locale has no narrow month names: the number
    if format == format::NARROW && !locale.is_empty() && i18n::dil_locale_name(locale) == "C" {
        return num(month as i64 + 1);
    }
    let l = if locale.is_empty() { lang() } else { lang_for(locale) };
    let m = month as usize;
    match format {
        format::SHORT => if standalone { l.months_short[m] } else { short_month(&l, m, true) }.into(),
        format::NARROW => l.months_narrow.map_or_else(|| narrow_of(l.months[m]), |n| n[m].into()),
        _ => match (standalone, l.months_fmt) {
            (false, Some(f)) => f[m].into(),
            _ => l.months[m].into(),
        },
    }
}

/// Dil.locale(name).dayName and standaloneDayName.
pub fn day_name_in(locale: &str, day: i32, format: i32, standalone: bool) -> String {
    if !(0..7).contains(&day) {
        return String::new();
    }
    let l = if locale.is_empty() { lang() } else { lang_for(locale) };
    let d = day as usize;
    match format {
        format::SHORT => if standalone { l.days_short[d] } else { short_day(&l, d, true) }.into(),
        format::NARROW => l.days_narrow[d].map_or_else(|| narrow_of(l.days[d]), String::from),
        _ => l.days[d].into(),
    }
}

// ---- formatting --------------------------------------------------------------------------

fn is_fixed_format(f: i32) -> bool {
    matches!(f, format::TEXT_DATE | format::ISO_DATE | format::ISO_DATE_WITH_MS | format::RFC2822_DATE)
}

/// Fixed formats, in English whatever the language. `what`: 1 date, 2 time, 3 both.
fn fixed_format(d: &Date, f: i32, what: i32) -> String {
    let en = english();
    let t = ymd_of(d);
    let wd = weekday_of(d.days) as usize;
    let hms = hms_of(d.ms);
    match f {
        format::ISO_DATE | format::ISO_DATE_WITH_MS => {
            if t.y < 0 || t.y > 9999 {
                return String::new();
            }
            let date = ymd_text(t.y, t.m + 1, t.d);
            let mut time = hms;
            if f == format::ISO_DATE_WITH_MS {
                time.push('.');
                pad_to(&mut time, (d.ms % 1000) as i64, 3);
            }
            match what {
                1 => date,
                2 => time,
                _ => {
                    let mut s = date;
                    s.push('T');
                    s += &time;
                    if d.zone == utc_zone() {
                        s.push('Z');
                    } else if d.zone != 0 {
                        s += &offset_text(zone_offset(d.zone, d.to_epoch_ms()).0, true);
                    }
                    s
                }
            }
        }
        format::RFC2822_DATE => {
            let mut date = pad(t.d as i64, 2);
            date.push(' ');
            date += en.months_short[t.m as usize];
            date.push(' ');
            date += &year_text(t.y);
            match what {
                1 => date,
                2 => hms,
                _ => {
                    let mut s = date;
                    s.push(' ');
                    s += &hms;
                    s.push(' ');
                    s += &offset_text(zone_offset(d.zone, d.to_epoch_ms()).0, false);
                    s
                }
            }
        }
        _ => {
            // "Mon Sep 21 2026" / "Mon Sep 21 14:05:09 2026 GMT-03:00"
            let mut s = String::new();
            s += en.days_short[wd];
            s.push(' ');
            s += en.months_short[t.m as usize];
            s.push(' ');
            push_i64(&mut s, t.d as i64);
            s.push(' ');
            match what {
                1 => {
                    push_i64(&mut s, t.y as i64);
                    s
                }
                2 => hms,
                _ => {
                    s += &hms;
                    s.push(' ');
                    push_i64(&mut s, t.y as i64);
                    if d.zone == utc_zone() {
                        s += " GMT";
                    } else if d.zone != 0 {
                        s += " GMT";
                        s += &offset_text(zone_offset(d.zone, d.to_epoch_ms()).0, true);
                    }
                    s
                }
            }
        }
    }
}

/// "14:05:09"
fn hms_of(ms: i32) -> String {
    let mut s = String::with_capacity(12);
    pad_to(&mut s, (ms / 3_600_000) as i64, 2);
    s.push(':');
    pad_to(&mut s, (ms / 60_000 % 60) as i64, 2);
    s.push(':');
    pad_to(&mut s, (ms / 1000 % 60) as i64, 2);
    s
}

/// "2026-09-21" (the year "%04d")
fn ymd_text(y: i32, m: i32, d: i32) -> String {
    let mut s = year_text(y);
    s.push('-');
    pad_to(&mut s, m as i64, 2);
    s.push('-');
    pad_to(&mut s, d as i64, 2);
    s
}

impl Date {
    /// Dil.formatDate(d, Locale.LongFormat / ShortFormat / a fixed format).
    pub fn format(&self, f: i32) -> String {
        if is_fixed_format(f) {
            return if self.valid() { fixed_format(self, f, 1) } else { String::new() };
        }
        let l = lang();
        self.format_pattern(if f == format::LONG { l.long_format } else { l.short_format })
    }

    /// Dil.formatDateTime(d, format).
    pub fn format_date_time(&self, f: i32) -> String {
        if is_fixed_format(f) {
            return if self.valid() { fixed_format(self, f, 3) } else { String::new() };
        }
        if !self.valid() {
            return String::new();
        }
        let mut s = self.format(f);
        s.push(' ');
        s += &self.time_format(f);
        s
    }

    /// Dil.formatTime(d, format): the time of day in the system's or the language's clock.
    pub fn time_format(&self, f: i32) -> String {
        if is_fixed_format(f) {
            return if self.valid() { fixed_format(self, f, 2) } else { String::new() };
        }
        self.format_pattern(&time_pattern(f))
    }

    /// JavaScript's toISOString(): the instant in UTC, "2026-09-21T17:05:09.045Z".
    pub fn to_iso_string(&self) -> String {
        if !self.valid() {
            return String::new();
        }
        let u = self.to_utc();
        let t = ymd_of(&u);
        // JavaScript's expanded years: six digits and a sign outside 0..9999
        let mut s = String::with_capacity(27);
        if t.y < 0 || t.y > 9999 {
            s.push(if t.y < 0 { '-' } else { '+' });
            pad_to(&mut s, t.y.unsigned_abs() as i64, 6);
        } else {
            pad_to(&mut s, t.y as i64, 4);
        }
        s.push('-');
        pad_to(&mut s, (t.m + 1) as i64, 2);
        s.push('-');
        pad_to(&mut s, t.d as i64, 2);
        s.push('T');
        s += &hms_of(u.ms);
        s.push('.');
        pad_to(&mut s, (u.ms % 1000) as i64, 3);
        s.push('Z');
        s
    }

    /// Dil.formatDate(d, pattern). Tokens: d dd ddd dddd, M MM MMM MMMM, yy yyyy, h hh H HH
    /// m mm s ss z zzz, AP ap A a, t tt ttt tttt, and 'quoted text'.
    pub fn format_pattern(&self, p: &str) -> String {
        if !self.valid() {
            return String::new();
        }
        let l = lang();
        let nd = |n: &str| native_digits_of(&l, n);
        let (y, m, day) = civil_from_days(self.days);
        let wd = weekday_of(self.days) as usize;
        let hour = self.ms / 3_600_000;
        let pb: Vec<char> = p.chars().collect();
        // "h" is a 12-hour clock when an AM/PM marker is written anywhere
        let meridiem = {
            let mut quoted = false;
            let mut any = false;
            for &c in &pb {
                if c == '\'' {
                    quoted = !quoted;
                } else if !quoted && (c == 'A' || c == 'a') {
                    any = true;
                }
            }
            any
        };
        let mut zone_cache: Option<(i64, Option<String>)> = None;
        let mut zone_info = || zone_cache.get_or_insert_with(|| {
            let (o, _, a) = zone_offset(self.zone, self.to_epoch_ms());
            (o, a)
        }).clone();
        let mut out = String::new();
        let mut i = 0;
        while i < pb.len() {
            let c = pb[i];
            if c == '\'' {
                if i + 1 < pb.len() && pb[i + 1] == '\'' {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                i += 1;
                while i < pb.len() {
                    if pb[i] != '\'' {
                        out.push(pb[i]);
                    } else if i + 1 < pb.len() && pb[i + 1] == '\'' {
                        out.push('\'');
                        i += 1;
                    } else {
                        break;
                    }
                    i += 1;
                }
                if i < pb.len() {
                    i += 1;
                }
                continue;
            }
            let mut run = 1;
            while i + run < pb.len() && pb[i + run] == c {
                run += 1;
            }
            match c {
                'd' => {
                    match run {
                        1 => out += &nd(&num(day as i64)),
                        2 => out += &nd(&pad(day as i64, 2)),
                        3 => out += short_day(&l, wd, true),
                        _ => out += l.days[wd],
                    }
                    i += run.min(4);
                    continue;
                }
                'M' => {
                    match run {
                        1 => out += &nd(&num(m as i64)),
                        2 => out += &nd(&pad(m as i64, 2)),
                        3 => out += short_month(&l, m as usize - 1, true),
                        _ => out += l.months_fmt.map_or(l.months[m as usize - 1], |f| f[m as usize - 1]),
                    }
                    i += run.min(4);
                    continue;
                }
                'y' => {
                    // four or more take "yyyy", two or three "yy", the rest read again
                    if run >= 4 {
                        if y > 9999 {
                            out.push('+');
                        }
                        out += &nd(&year_text(y));
                        i += 4;
                        continue;
                    }
                    if run >= 2 {
                        out += &nd(&pad(((y % 100 + 100) % 100) as i64, 2));
                        i += 2;
                        continue;
                    }
                }
                'h' | 'H' => {
                    let v = if c == 'h' && meridiem { if hour % 12 == 0 { 12 } else { hour % 12 } } else { hour };
                    out += &nd(&pad(v as i64, run.min(2)));
                    i += run.min(2);
                    continue;
                }
                'm' => {
                    let v = self.ms / 60_000 % 60;
                    out += &nd(&pad(v as i64, run.min(2)));
                    i += run.min(2);
                    continue;
                }
                's' => {
                    let v = self.ms / 1000 % 60;
                    out += &nd(&pad(v as i64, run.min(2)));
                    i += run.min(2);
                    continue;
                }
                'z' => {
                    // The ms as the fraction of the second, "z"/"zz" without trailing zeros
                    let mut f = pad((self.ms % 1000) as i64, 3);
                    if run < 3 {
                        while f.len() > 1 && f.ends_with('0') {
                            f.pop();
                        }
                    }
                    out += &nd(&f);
                    i += run.min(3);
                    continue;
                }
                't' => {
                    let (offset, abbr) = zone_info();
                    let n = run.min(4);
                    let fallback = || abbr.clone().unwrap_or_else(|| gmt_name(offset));
                    match n {
                        1 => out += &fallback(),
                        2 => out += &offset_text(offset, false),
                        3 => out += &offset_text(offset, true),
                        _ => {
                            let name = if self.zone != 0 { zone_id(self.zone) } else { local_zone_name() };
                            out += &if name.is_empty() { fallback() } else { name };
                        }
                    }
                    i += n;
                    continue;
                }
                'A' | 'a' => {
                    let two = i + 1 < pb.len() && matches!(pb[i + 1], 'P' | 'p');
                    let t = if hour >= 12 { l.pm } else { l.am };
                    if c == 'A' {
                        out += t;
                    } else {
                        out.extend(t.chars().map(|ch| ch.to_ascii_lowercase()));
                    }
                    i += if two { 2 } else { 1 };
                    continue;
                }
                _ => {}
            }
            // not a token: written as it is
            for _ in 0..run {
                out.push(c);
            }
            i += run;
        }
        out
    }
}

/// Dil.locale().timeFormat(format): "HH:mm" or "h:mm AP" by the system's setting when the
/// host gave one, else the language's habit; ":ss" in the long format.
pub fn time_pattern(f: i32) -> String {
    let l = lang();
    let mut h24 = if l.h24_default >= 0 { l.h24_default == 1 } else { l.code != "en" };
    let system = SYSTEM_24.load(Ordering::Relaxed);
    if system >= 0 {
        h24 = system == 1;
    }
    let secs = f == format::LONG;
    if let Some(p) = (if h24 { l.time24 } else { l.time12 })[usize::from(secs)] {
        return p.into();
    }
    match (h24, secs) {
        (true, true) => "HH:mm:ss",
        (true, false) => "HH:mm",
        (false, true) => "h:mm:ss AP",
        (false, false) => "h:mm AP",
    }
    .into()
}

// ---- calendar ------------------------------------------------------------------------------

/// One cell of Calendar.days().
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CalendarDay {
    /// 1..31
    pub day: i32,
    /// 0..11, of the cell's own date
    pub month: i32,
    pub year: i32,
    /// midnight of that day
    pub date: Date,
    pub today: bool,
    /// ISO 8601 week of that day
    pub week_number: i32,
}

/// One entry of Calendar.weekdays().
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WeekdayName {
    /// 0 Sunday .. 6 Saturday
    pub day: i32,
    pub short_name: String,
    pub narrow_name: String,
    pub long_name: String,
}

/// Calendar.days(year, month): the 42 cells (six weeks) a month is drawn in, from the
/// first day of the week on or before the 1st, always with at least one day of the month
/// before, as MonthGrid draws it.
pub fn calendar_days(year: i32, month: i32) -> Vec<CalendarDay> {
    let first = from_ymd(year, month, 1, 0, 0, 0, 0);
    if !first.valid() {
        return vec![];
    }
    let mut lead = (weekday_of(first.days) - first_day_of_week() + 7) % 7;
    if lead == 0 {
        lead = 7;
    }
    let today = now();
    (0..42)
        .map(|i| {
            let date = Date { days: first.days - lead + i, ms: 0, zone: 0 };
            let (y, m, d) = civil_from_days(date.days);
            CalendarDay { day: d, month: m - 1, year: y, date, today: date.days == today.days, week_number: date.iso_week() }
        })
        .collect()
}

/// Calendar.weekdays(): the seven weekdays in the order a week is drawn.
pub fn calendar_weekdays() -> Vec<WeekdayName> {
    let first = first_day_of_week();
    (0..7)
        .map(|i| {
            let day = (first + i) % 7;
            WeekdayName {
                day,
                short_name: day_name(day, format::SHORT),
                narrow_name: day_name(day, format::NARROW),
                long_name: day_name(day, format::LONG),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for days in [-800_000, -1, 0, 1, 19_000, 2_932_896] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y as i64, m, d), days);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(weekday_of(0), 4);
        assert_eq!(floor_div(-1, 1000), -1);
        assert_eq!(floor_div(-1000, 1000), -1);
        assert_eq!(floor_div(999, 1000), 0);
    }

    #[test]
    fn js_like_fields_run_over() {
        let d = from_ymd(2026, 12, 1, 0, 0, 0, 0);
        assert_eq!((d.year(), d.month(), d.day()), (2027, 0, 1));
        let d = from_ymd(2026, 8, 0, 0, 0, 0, 0);
        assert_eq!((d.month(), d.day()), (7, 31));
        let jan31 = from_ymd(2026, 0, 31, 0, 0, 0, 0);
        assert_eq!(jan31.add_months(1).day(), 28);
        assert_eq!(from_ymd(2024, 1, 29, 0, 0, 0, 0).add_years(1).day(), 28);
        assert_eq!(jan31.months_to(&from_ymd(2026, 1, 28, 0, 0, 0, 0)), 0);
        assert_eq!(weeks_in_year(2026), 53);
        assert_eq!(from_ymd(2027, 0, 1, 0, 0, 0, 0).iso_week_year(), 2026);
    }

    #[test]
    fn fixed_zones() {
        let z = fixed_zone("+05:30").unwrap();
        assert_eq!(zone_id(z), "+05:30");
        assert_eq!(fixed_zone("GMT-3").map(zone_id), Some("-03:00".into()));
        assert_eq!(fixed_zone("UTC"), Some(utc_zone()));
        assert_eq!(fixed_zone("+0530"), Some(z));
        assert_eq!(fixed_zone("+19"), None);
        assert_eq!(fixed_zone("12"), None);
        assert_eq!(gmt_name(-3 * 3_600_000), "GMT-3");
        assert_eq!(gmt_name(19_800_000), "GMT+5:30");
    }
}
