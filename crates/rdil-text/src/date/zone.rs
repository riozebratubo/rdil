//! Named time zones: "Europe/Paris" read from the system's own tz data (DIL's
//! dil_date_zone.cpp).
//!
//! Android, Linux and macOS keep the IANA database as TZif files (RFC 8536): Android all
//! of them in one tzdata file with an index (bionic's format), the others one file per
//! zone under /usr/share/zoneinfo. They are read here: the transitions they list, then the
//! POSIX TZ rule in their footer for the years after the last one. Windows has no TZif
//! files, but since Windows 10 1903 ships ICU (icu.dll), which knows the same zones
//! (rdil-sys::icu); an older Windows has no named zones.
//!
//! An app that never names a zone calls nothing here but `machine_zone_name` (the "tttt"
//! token), so LTO drops the rest.

use super::{NamedZone, civil_from_days, days_from_civil, days_in_month, fixed_zone, find_zone, is_leap_year, register_zone, weekday_of};
use std::collections::BTreeSet;
use std::sync::Mutex;

// ---- TZif ----------------------------------------------------------------------------------

fn be32(p: &[u8]) -> i64 {
    i32::from_be_bytes([p[0], p[1], p[2], p[3]]) as i64
}

fn be64(p: &[u8]) -> i64 {
    i64::from_be_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]])
}

/// One rule date of a POSIX TZ string: "M3.2.0" (the 2nd Sunday of March), "J60" (the
/// 60th day, never counting February 29) or "59" (from 0, counting it), at a time of day
/// that may be negative or past 24 hours.
#[derive(Clone, Copy, Debug, Default)]
struct RuleDate {
    /// b'M', b'J' or b'n'
    kind: u8,
    m: i32,
    w: i32,
    d: i32,
    n: i32,
    secs: i64,
}

impl RuleDate {
    /// The moment it names in `year`, in seconds on the clock it is read on.
    fn at(&self, year: i32) -> i64 {
        let day = match self.kind {
            b'M' => {
                let first = days_from_civil(year as i64, self.m, 1);
                let mut dd = (self.d - weekday_of(first) + 7) % 7 + (self.w - 1) * 7;
                let len = days_in_month(year, self.m - 1);
                while dd >= len {
                    dd -= 7;
                }
                first as i64 + dd as i64
            }
            b'J' => days_from_civil(year as i64, 1, 1) as i64 + self.n as i64 - 1 + i64::from(is_leap_year(year) && self.n >= 60),
            _ => days_from_civil(year as i64, 1, 1) as i64 + self.n as i64,
        };
        day * 86400 + self.secs
    }
}

/// The footer of a TZif file: "CET-1CEST,M3.5.0,M10.5.0/3", "<-03>3".
#[derive(Clone, Debug, Default)]
struct PosixRule {
    valid: bool,
    has_dst: bool,
    /// seconds east of UTC
    std_off: i64,
    dst_off: i64,
    std_abbr: String,
    dst_abbr: String,
    start: RuleDate,
    end: RuleDate,
}

struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn done(&self) -> bool {
        self.i >= self.s.len()
    }
    fn num(&mut self) -> Option<i64> {
        let b = self.i;
        let mut v: i64 = 0;
        while let Some(c @ b'0'..=b'9') = self.peek() {
            v = v.saturating_mul(10).saturating_add((c - b'0') as i64);
            self.i += 1;
        }
        (self.i > b).then_some(v)
    }
    fn name(&mut self) -> Option<String> {
        if self.peek() == Some(b'<') {
            let e = self.s[self.i..].iter().position(|&c| c == b'>')? + self.i;
            let out = String::from_utf8_lossy(&self.s[self.i + 1..e]).into_owned();
            self.i = e + 1;
            return Some(out);
        }
        let b = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        (self.i - b >= 3).then(|| String::from_utf8_lossy(&self.s[b..self.i]).into_owned())
    }
    /// [+-]hh[:mm[:ss]], in seconds
    fn offset(&mut self) -> Option<i64> {
        let mut sign = 1;
        if let Some(c @ (b'+' | b'-')) = self.peek() {
            sign = if c == b'-' { -1 } else { 1 };
            self.i += 1;
        }
        let mut parts = [0i64; 3];
        for (k, part) in parts.iter_mut().enumerate() {
            if k > 0 {
                if self.peek() != Some(b':') {
                    break;
                }
                self.i += 1;
            }
            *part = self.num()?;
        }
        Some(sign * (parts[0] * 3600 + parts[1] * 60 + parts[2]))
    }
    fn rule(&mut self) -> Option<RuleDate> {
        let mut r = RuleDate { secs: 7200, ..RuleDate::default() };
        match self.peek() {
            Some(b'M') => {
                self.i += 1;
                r.kind = b'M';
                r.m = self.num()? as i32;
                if self.peek() != Some(b'.') {
                    return None;
                }
                self.i += 1;
                r.w = self.num()? as i32;
                if self.peek() != Some(b'.') {
                    return None;
                }
                self.i += 1;
                r.d = self.num()? as i32;
                if !(1..=12).contains(&r.m) || !(1..=5).contains(&r.w) || r.d > 6 {
                    return None;
                }
            }
            Some(b'J') => {
                self.i += 1;
                r.kind = b'J';
                r.n = self.num()? as i32;
                if !(1..=365).contains(&r.n) {
                    return None;
                }
            }
            _ => {
                r.kind = b'n';
                r.n = self.num()? as i32;
                if r.n > 365 {
                    return None;
                }
            }
        }
        if self.peek() == Some(b'/') {
            self.i += 1;
            r.secs = self.offset()?;
        }
        Some(r)
    }
}

impl PosixRule {
    fn parse(s: &str) -> PosixRule {
        Self::try_parse(s).unwrap_or_default()
    }

    fn try_parse(s: &str) -> Option<PosixRule> {
        let mut c = Cursor { s: s.as_bytes(), i: 0 };
        let mut r = PosixRule { std_abbr: c.name()?, ..PosixRule::default() };
        r.std_off = -c.offset()?; // POSIX counts west
        r.valid = true;
        if c.done() {
            return Some(r);
        }
        r.dst_abbr = c.name()?;
        r.dst_off = r.std_off + 3600;
        if !c.done() && c.peek() != Some(b',') {
            r.dst_off = -c.offset()?;
        }
        r.has_dst = true;
        if c.done() {
            // no rule: the US one, as tzcode assumes
            r.start = RuleDate { kind: b'M', m: 3, w: 2, d: 0, n: 0, secs: 7200 };
            r.end = RuleDate { kind: b'M', m: 11, w: 1, d: 0, n: 0, secs: 7200 };
            return Some(r);
        }
        if c.peek() != Some(b',') {
            return None;
        }
        c.i += 1;
        r.start = c.rule()?;
        if c.peek() != Some(b',') {
            return None;
        }
        c.i += 1;
        r.end = c.rule()?;
        c.done().then_some(r)
    }

    /// Seconds east of UTC at the UTC second `t`; daylight time; the abbreviation.
    fn at(&self, t: i64) -> (i64, bool, &str) {
        if !self.has_dst {
            return (self.std_off, false, &self.std_abbr);
        }
        let (y, _, _) = civil_from_days((t + self.std_off).div_euclid(86400) as i32);
        let s = self.start.at(y) - self.std_off; // the change to daylight time, on the standard clock
        let e = self.end.at(y) - self.dst_off; // and back, on the daylight one
        let dst = if s < e { t >= s && t < e } else { !(t >= e && t < s) };
        if dst { (self.dst_off, true, &self.dst_abbr) } else { (self.std_off, false, &self.std_abbr) }
    }
}

#[derive(Clone, Debug, Default)]
struct Type {
    off: i64,
    dst: bool,
    abbr: String,
}

/// A zone read from a TZif file.
#[derive(Debug, Default)]
struct TzifZone {
    trans: Vec<i64>,
    idx: Vec<u8>,
    types: Vec<Type>,
    footer: PosixRule,
}

fn is_name(s: &str) -> bool {
    rdil_sys::time::alphabetic(s)
}

impl TzifZone {
    fn parse(p: &[u8]) -> Option<TzifZone> {
        let n = p.len();
        if n < 44 || &p[..4] != b"TZif" {
            return None;
        }
        let version = p[4];
        let mut z = TzifZone::default();
        // The version 1 block, with 32-bit times; only measured when a 64-bit one follows.
        let mut block = |h: usize, tsize: usize| -> Option<usize> {
            if h + 44 > n {
                return None;
            }
            let hd = &p[h..];
            let (isut, isstd, leap) = (be32(&hd[20..]), be32(&hd[24..]), be32(&hd[28..]));
            let (timecnt, typecnt, charcnt) = (be32(&hd[32..]), be32(&hd[36..]), be32(&hd[40..]));
            if isut < 0 || isstd < 0 || leap < 0 || timecnt < 0 || typecnt <= 0 || charcnt < 0 || typecnt > 256 {
                return None;
            }
            let ts = tsize as i64;
            let body = timecnt * ts + timecnt + typecnt * 6 + charcnt + leap * (ts + 4) + isstd + isut;
            if body > (n - h - 44) as i64 {
                return None;
            }
            let end = h + 44 + body as usize;
            if tsize == 4 && version >= b'2' {
                return Some(end);
            }
            let (timecnt, typecnt, charcnt) = (timecnt as usize, typecnt as usize, charcnt as usize);
            let mut q = h + 44;
            z.trans = (0..timecnt).map(|i| if tsize == 8 { be64(&p[q + i * 8..]) } else { be32(&p[q + i * 4..]) }).collect();
            q += timecnt * tsize;
            z.idx = p[q..q + timecnt].to_vec();
            if z.idx.iter().any(|&i| i as usize >= typecnt) {
                return None;
            }
            q += timecnt;
            let chars = &p[q + typecnt * 6..q + typecnt * 6 + charcnt];
            z.types = (0..typecnt)
                .map(|i| {
                    let t = &p[q + i * 6..];
                    let a = t[5] as usize;
                    let abbr = if a < charcnt {
                        let s = &chars[a..];
                        String::from_utf8_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]).into_owned()
                    } else {
                        String::new()
                    };
                    Type { off: be32(t), dst: t[4] != 0, abbr }
                })
                .collect();
            Some(end)
        };
        let mut end = block(0, 4)?;
        if version >= b'2' {
            end = block(end, 8)?;
            // the footer: "\n" TZ "\n"
            if end < n && p[end] == b'\n' {
                let f = &p[end + 1..];
                if let Some(e) = f.iter().position(|&c| c == b'\n')
                    && e > 0
                {
                    z.footer = PosixRule::parse(&String::from_utf8_lossy(&f[..e]));
                }
            }
        }
        Some(z)
    }

    fn footer_at(&self, t: i64) -> (i64, bool, Option<String>) {
        let (o, d, a) = self.footer.at(t);
        (o * 1000, d, is_name(a).then(|| a.to_string()))
    }
}

impl NamedZone for TzifZone {
    fn offset_at(&self, utc_ms: i64) -> (i64, bool, Option<String>) {
        let t = utc_ms.div_euclid(1000);
        let ty = if self.trans.is_empty() || t < self.trans[0] {
            // Before the first change: the first type, or the rule when the file lists no
            // changes at all (a "slim" one for a fixed zone).
            if self.trans.is_empty() && self.footer.valid {
                return self.footer_at(t);
            }
            &self.types[0]
        } else {
            let i = self.trans.partition_point(|&x| x <= t) - 1;
            if i + 1 == self.trans.len() && self.footer.valid {
                return self.footer_at(t);
            }
            &self.types[self.idx[i] as usize]
        };
        (ty.off * 1000, ty.dst, is_name(&ty.abbr).then(|| ty.abbr.clone()))
    }
}

// ---- where the TZif data is ------------------------------------------------------------------

fn read_file(path: &str, offset: u64, length: Option<u64>) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let length = match length {
        Some(l) => l,
        None => f.metadata().ok()?.len().checked_sub(offset)?,
    };
    if length > 64 << 20 {
        return None;
    }
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut out = vec![0; length as usize];
    f.read_exact(&mut out).ok()?;
    Some(out)
}

fn is_dir(path: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_dir())
}

/// Android's tzdata: "tzdata2026c\0", then the index's and the data's offsets, and 52
/// bytes an entry: the name in 40, the TZif's start (from the data) and length.
struct Bundle {
    path: String,
    data: u64,
    /// sorted by name: (name, start, length)
    index: Vec<(String, u64, u64)>,
}

impl Bundle {
    fn open(p: &str) -> Option<Bundle> {
        let head = read_file(p, 0, Some(24))?;
        if &head[..6] != b"tzdata" {
            return None;
        }
        let (index_at, data_at) = (be32(&head[12..]), be32(&head[16..]));
        if index_at < 24 || data_at < index_at || (data_at - index_at) % 52 != 0 {
            return None;
        }
        let raw = read_file(p, index_at as u64, Some((data_at - index_at) as u64))?;
        let mut index: Vec<(String, u64, u64)> = raw
            .as_chunks::<52>()
            .0
            .iter()
            .map(|e| {
                let name = &e[..40];
                let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(40)];
                (String::from_utf8_lossy(name).into_owned(), be32(&e[40..]) as u64, be32(&e[44..]) as u64)
            })
            .collect();
        index.sort();
        Some(Bundle { path: p.into(), data: data_at as u64, index })
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let i = self.index.binary_search_by(|e| e.0.as_str().cmp(name)).ok()?;
        let (_, at, len) = &self.index[i];
        read_file(&self.path, self.data + at, Some(*len))
    }
}

#[derive(Default)]
struct Source {
    /// use_tzdata()'s path
    over: String,
    resolved: bool,
    /// Android's file, or the override's
    bundle: Option<Bundle>,
    /// or a zoneinfo directory
    dir: String,
    /// names looked for and not found
    missing: BTreeSet<String>,
}

static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

impl Source {
    /// Where TZif data is read from, decided once (and again after use_tzdata).
    fn resolve(&mut self) {
        if self.resolved {
            return;
        }
        self.resolved = true;
        self.bundle = None;
        self.dir.clear();
        let mut try_path = |p: &str| -> bool {
            if p.is_empty() {
                return false;
            }
            if is_dir(p) {
                self.dir = p.into();
                return true;
            }
            self.bundle = Bundle::open(p);
            self.bundle.is_some()
        };
        if !self.over.is_empty() {
            let p = self.over.clone();
            try_path(&p);
            return;
        }
        #[cfg(target_os = "android")]
        for p in ["/apex/com.android.tzdata/etc/tz/tzdata", "/data/misc/zoneinfo/current/tzdata", "/system/usr/share/zoneinfo/tzdata"] {
            if try_path(p) {
                return;
            }
        }
        #[cfg(all(unix, not(target_os = "android")))]
        {
            if try_path(&rdil_sys::time::env("TZDIR").unwrap_or_default()) {
                return;
            }
            for p in ["/usr/share/zoneinfo", "/var/db/timezone/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo"] {
                if try_path(p) {
                    return;
                }
            }
        }
        #[cfg(windows)]
        let _ = &mut try_path;
    }

    fn load_tzif(&mut self, name: &str) -> Option<Box<dyn NamedZone>> {
        self.resolve();
        let bytes = if let Some(b) = &self.bundle {
            b.read(name)?
        } else if !self.dir.is_empty() {
            read_file(&[self.dir.as_str(), "/", name].concat(), 0, None)?
        } else {
            return None;
        };
        Some(Box::new(TzifZone::parse(&bytes)?))
    }
}

fn with_source<R>(f: impl FnOnce(&mut Source) -> R) -> R {
    let mut g = SOURCE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Source::default))
}

/// A name the tz database could have: letters, digits, "/", "_", "-", "+", and no way
/// out of the directory.
fn plausible_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && !n.starts_with('/')
        && !n.contains("..")
        && n.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'_' | b'-' | b'+'))
}

/// The zones a picker would offer: the IANA database's places and UTC, leaving out its
/// legacy names ("US/Eastern", "EST5EDT", "Etc/GMT+3").
fn listed_zone(n: &str) -> bool {
    const AREAS: [&str; 10] =
        ["Africa/", "America/", "Antarctica/", "Arctic/", "Asia/", "Atlantic/", "Australia/", "Europe/", "Indian/", "Pacific/"];
    AREAS.iter().any(|a| n.starts_with(a)) || n == "UTC"
}

#[cfg(not(windows))]
fn walk_dir(root: &str, rel: &str, out: &mut Vec<String>, depth: i32) {
    if depth > 3 {
        return;
    }
    let path = if rel.is_empty() { root.to_string() } else { [root, "/", rel].concat() };
    let Ok(rd) = std::fs::read_dir(path) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.is_empty() || n.starts_with('.') {
            continue;
        }
        let r = if rel.is_empty() { n } else { [rel, "/", &n].concat() };
        if is_dir(&[root, "/", &r].concat()) {
            walk_dir(root, &r, out, depth + 1);
        } else if listed_zone(&r) {
            out.push(r);
        }
    }
}

#[cfg(windows)]
struct IcuZone(rdil_sys::icu::Calendar);

#[cfg(windows)]
impl NamedZone for IcuZone {
    fn offset_at(&self, utc_ms: i64) -> (i64, bool, Option<String>) {
        self.0.offset_at(utc_ms)
    }
}

/// The machine's zone by IANA name; "" when the system does not say.
pub(crate) fn machine_zone_name() -> String {
    if let Some(mut s) = rdil_sys::time::env("TZ") {
        if let Some(r) = s.strip_prefix(':') {
            s = r.to_string();
        }
        if let Some(z) = s.find("zoneinfo/") {
            s = s[z + 9..].to_string();
        }
        if plausible_name(&s) && s.contains('/') {
            return s;
        }
    }
    #[cfg(windows)]
    return rdil_sys::icu::default_zone().unwrap_or_default();
    #[cfg(target_os = "android")]
    return rdil_sys::time::system_property("persist.sys.timezone").unwrap_or_default();
    #[cfg(all(unix, not(target_os = "android")))]
    {
        if let Ok(p) = std::fs::read_link("/etc/localtime") {
            let p = p.to_string_lossy().into_owned();
            if let Some(z) = p.find("zoneinfo/") {
                return p[z + 9..].to_string();
            }
        }
        if let Some(line) = read_file("/etc/timezone", 0, None) {
            let s = String::from_utf8_lossy(&line);
            let s = s.lines().next().unwrap_or("").trim_end();
            if plausible_name(s) {
                return s.to_string();
            }
        }
        String::new()
    }
    // (no operating system to say)
    #[cfg(not(any(windows, unix)))]
    String::new()
}

// ---- the interface ---------------------------------------------------------------------------

/// A zone's handle by name: an IANA name ("Europe/Paris"), "UTC", or an offset ("+05:30",
/// "-0300", "GMT-3"). Some(0) for "" (the machine's zone); None when there is no zone of
/// that name.
pub fn find(name: &str) -> Option<i32> {
    if name.is_empty() {
        return Some(0);
    }
    if let Some(z) = fixed_zone(name) {
        return Some(z);
    }
    if let Some(z) = find_zone(name) {
        return Some(z);
    }
    if !plausible_name(name) {
        return None;
    }
    let z = with_source(|s| {
        if s.missing.contains(name) {
            return None;
        }
        let z = s.load_tzif(name);
        #[cfg(windows)]
        let z = z.or_else(|| {
            if s.over.is_empty() { rdil_sys::icu::Calendar::open(name).map(|c| Box::new(IcuZone(c)) as Box<dyn NamedZone>) } else { None }
        });
        if z.is_none() {
            s.missing.insert(name.to_string());
        }
        z
    })?;
    let h = register_zone(name, 0, Some(z));
    (h >= 0).then_some(h)
}

/// A zone's name by handle ("+05:30", "Europe/Paris"); "" for 0 and for no zone.
pub fn id(zone: i32) -> String {
    super::zone_id(zone)
}

/// Local minus UTC in ms, in a zone (0: the machine's) at a UTC instant; 0 for no zone.
pub fn offset(zone: i32, utc_ms: i64) -> i64 {
    super::zone_offset(zone, utc_ms).0
}

/// Every zone a picker would offer (the system's places and UTC), sorted.
pub fn zones() -> Vec<String> {
    let mut out = with_source(|s| {
        s.resolve();
        let mut out = Vec::new();
        if let Some(b) = &s.bundle {
            out.extend(b.index.iter().filter(|e| listed_zone(&e.0)).map(|e| e.0.clone()));
        } else {
            #[cfg(not(windows))]
            if !s.dir.is_empty() {
                walk_dir(&s.dir, "", &mut out, 0);
            }
            #[cfg(windows)]
            if s.over.is_empty() {
                out.extend(rdil_sys::icu::zone_ids().into_iter().filter(|n| listed_zone(n)));
            }
        }
        out
    });
    out.push("UTC".into());
    out.sort();
    out.dedup();
    out
}

/// Reads tz data from `path` from now on (a zoneinfo directory or an Android tzdata file),
/// in place of the system's; "" goes back to the system's. False when `path` is neither.
/// Zones already found keep the rules they were read with.
pub fn use_tzdata(path: &str) -> bool {
    with_source(|s| {
        s.over = path.to_string();
        s.resolved = false;
        s.missing.clear();
        s.resolve();
        path.is_empty() || s.bundle.is_some() || !s.dir.is_empty()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_rules() {
        let r = PosixRule::parse("CET-1CEST,M3.5.0,M10.5.0/3");
        assert!(r.valid && r.has_dst);
        assert_eq!((r.std_off, r.dst_off), (3600, 7200));
        // 2026-07-01 12:00 UTC: summer
        assert_eq!(r.at(1_782_907_200).0, 7200);
        // 2026-01-15: winter
        assert_eq!(r.at(1_768_478_400).0, 3600);
        let r = PosixRule::parse("<-03>3");
        assert!(r.valid && !r.has_dst && r.std_off == -10800 && r.std_abbr == "-03");
        assert!(!PosixRule::parse("CET-1CEST,M13.5.0,M10.5.0").valid);
        assert!(plausible_name("America/Sao_Paulo") && !plausible_name("../etc/passwd"));
        assert!(listed_zone("Europe/Paris") && !listed_zone("US/Eastern"));
    }
}
