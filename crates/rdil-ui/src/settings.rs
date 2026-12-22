//! DIL's settings (dil_settings.h / .cpp): what `persist property` writes to and reads
//! back, so a screen's own state survives the app being killed. The store is the
//! context's, as the globals are (D31).
//!
//! The file is DIL's, byte for byte: a `# dil settings 1` line, then one `key=value` line
//! per setting, sorted by key, with `\`, newline and carriage return escaped (and, in a
//! key, `=` and a leading `#`). A key nobody here knows is kept as it was, so keys and
//! values are held as bytes; [`get_string`] replaces what is not UTF-8 (D32).
//!
//! A write goes to `<path>.new` and is renamed over the file in one step, so a kill at any
//! moment leaves the old file or the new one, whole.

use crate::cx::Cx;
use rdil_core::vecmap::VecMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What the [`Cx`] holds for this module.
#[derive(Debug)]
pub(crate) struct Store {
    /// sorted by key, so the same settings always write the same bytes
    entries: VecMap<Vec<u8>, Vec<u8>>,
    path: Option<PathBuf>,
    loaded: bool,
    dirty: bool,
    autoflush: bool,
    restored: Vec<u8>,
    saver: Option<fn(&Cx) -> Vec<u8>>,
}

impl Default for Store {
    fn default() -> Store {
        Store { entries: VecMap::new(), path: None, loaded: false, dirty: false, autoflush: true, restored: Vec::new(), saver: None }
    }
}

/// `<path>.new`.
fn beside(path: &Path) -> PathBuf {
    let mut s = OsString::from(path.as_os_str());
    s.push(".new");
    PathBuf::from(s)
}

/// `\`, newline and carriage return out, so a line always ends a setting.
fn encode(v: &[u8], out: &mut Vec<u8>) {
    for &c in v {
        match c {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(c),
        }
    }
}

/// A value's escapes, plus `=` (which would end the key early) and a leading `#` (which
/// would make the line a comment).
fn encode_key(k: &[u8], out: &mut Vec<u8>) {
    for (i, &c) in k.iter().enumerate() {
        if c == b'=' || (i == 0 && c == b'#') {
            out.push(b'\\');
        }
        encode(&[c], out);
    }
}

/// Where an encoded key ends: the first `=` that is not escaped.
fn key_end(line: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b'\\' => i += 1,
            b'=' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn decode(v: &[u8]) -> Vec<u8> {
    let mut s = Vec::with_capacity(v.len());
    let mut bytes = v.iter().copied();
    while let Some(c) = bytes.next() {
        if c != b'\\' {
            s.push(c);
            continue;
        }
        match bytes.next() {
            Some(b'n') => s.push(b'\n'),
            Some(b'r') => s.push(b'\r'),
            Some(other) => s.push(other), // `\\`, and anything unknown, is itself
            None => s.push(c),
        }
    }
    s
}

fn parse(file: &[u8]) -> VecMap<Vec<u8>, Vec<u8>> {
    let mut entries = VecMap::new();
    for raw in file.split(|&c| c == b'\n') {
        let line: Vec<u8> = raw.iter().copied().filter(|&c| c != b'\r').collect();
        if line.first().is_none_or(|&c| c == b'#') {
            continue;
        }
        if let Some(eq) = key_end(&line)
            && eq > 0
        {
            // a file edited by hand may say a key twice: the first stands
            let key = decode(&line[..eq]);
            if entries.get(&key).is_none() {
                entries.insert(key, decode(&line[eq + 1..]));
            }
        }
    }
    entries
}

/// Where the file lives; loads it at once, replacing whatever was held. A path that does
/// not exist yet is an empty store, and the first [`flush`] creates it.
pub fn open(cx: &mut Cx, path: impl Into<PathBuf>) {
    let path = path.into();
    let s = &mut cx.settings;
    s.entries.clear();
    s.loaded = false;
    s.dirty = false;
    let file = match std::fs::read(&path) {
        Ok(f) => Some(f),
        // no file, but a new one beside it: written whole, and put back under its own
        // name at the next flush
        Err(_) => std::fs::read(beside(&path)).ok().inspect(|_| s.dirty = true),
    };
    if let Some(file) = file {
        s.loaded = true;
        s.entries = parse(&file);
    }
    s.path = Some(path);
}

/// Whether [`open`] found a file to read. False is a first run, not an error.
pub fn loaded(cx: &Cx) -> bool {
    cx.settings.loaded
}

fn lookup<'a>(cx: &'a Cx, key: &str) -> Option<&'a [u8]> {
    cx.settings.entries.get(key.as_bytes()).map(Vec::as_slice)
}

/// C's `strtol`/`strtoul` as far as they go here: the sign, and the digits of `radix` at
/// the start, saturating.
fn leading_int(v: &[u8], radix: u32) -> (bool, u64) {
    let mut s = v.trim_ascii_start();
    let negative = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'+' | b'-')) {
        s = &s[1..];
    }
    if radix == 16 && s.len() > 2 && s[0] == b'0' && (s[1] | 0x20) == b'x' && s[2].is_ascii_hexdigit() {
        s = &s[2..];
    }
    let mut n = 0u64;
    for &c in s {
        let Some(d) = char::from(c).to_digit(radix) else { break };
        n = n.saturating_mul(u64::from(radix)).saturating_add(u64::from(d));
    }
    (negative, n)
}

/// C's `strtod`: the longest number at the start, 0 when there is none. (Hexadecimal
/// floats, which nothing here writes, are not read.)
fn leading_real(v: &[u8]) -> f64 {
    let s = v.trim_ascii_start();
    // what a number, "inf", "infinity" or "nan" can be made of
    let n = s.iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')).count();
    let word = |t: &str| {
        let (sign, w) = match t.as_bytes().first() {
            Some(b'-') => (-1.0, &t[1..]),
            Some(b'+') => (1.0, &t[1..]),
            _ => (1.0, t),
        };
        match () {
            () if w.eq_ignore_ascii_case("inf") || w.eq_ignore_ascii_case("infinity") => Some(sign * f64::INFINITY),
            () if w.eq_ignore_ascii_case("nan") => Some(f64::NAN.copysign(sign)),
            () => None,
        }
    };
    (1..=n).rev().find_map(|end| std::str::from_utf8(&s[..end]).ok().and_then(|t| rdil_sys::parse_f64(t).or_else(|| word(t)))).unwrap_or(0.0)
}

pub fn get_bool(cx: &Cx, key: &str, fallback: bool) -> bool {
    lookup(cx, key).map_or(fallback, |v| v == b"true" || v == b"1")
}

pub fn get_int(cx: &Cx, key: &str, fallback: i32) -> i32 {
    match lookup(cx, key) {
        Some(v) if !v.is_empty() => {
            let (negative, n) = leading_int(v, 10);
            let n = i64::try_from(n).unwrap_or(i64::MAX);
            let n = if negative { -n } else { n };
            n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        }
        _ => fallback,
    }
}

pub fn get_real(cx: &Cx, key: &str, fallback: f64) -> f64 {
    match lookup(cx, key) {
        Some(v) if !v.is_empty() => leading_real(v),
        _ => fallback,
    }
}

pub fn get_string(cx: &Cx, key: &str, fallback: &str) -> String {
    lookup(cx, key).map_or_else(|| fallback.to_string(), |v| String::from_utf8_lossy(v).into_owned())
}

pub fn get_color(cx: &Cx, key: &str, fallback: u32) -> u32 {
    match lookup(cx, key) {
        Some(v) if !v.is_empty() => {
            let (negative, n) = leading_int(v, 16);
            match u32::try_from(n) {
                Ok(n) if negative => n.wrapping_neg(),
                Ok(n) => n,
                Err(_) => u32::MAX,
            }
        }
        _ => fallback,
    }
}

fn store(cx: &mut Cx, key: &str, v: &[u8]) {
    let s = &mut cx.settings;
    match s.entries.get_mut(key.as_bytes()) {
        Some(held) if held.as_slice() == v => return, // unchanged: no write
        Some(held) => *held = v.to_vec(),
        None => {
            s.entries.insert(key.as_bytes().to_vec(), v.to_vec());
        }
    }
    s.dirty = true;
    if s.autoflush {
        flush(cx);
    }
}

pub fn set_bool(cx: &mut Cx, key: &str, v: bool) {
    store(cx, key, if v { b"true" } else { b"false" });
}

pub fn set_int(cx: &mut Cx, key: &str, v: i32) {
    store(cx, key, v.to_string().as_bytes());
}

/// C's `%.*g`.
fn general(v: f64, digits: usize) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    let sci = format!("{:.*e}", digits - 1, v);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trimmed = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if exp < -4 || exp >= digits as i32 {
        return format!("{}e{}{:02}", trimmed(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    trimmed(&format!("{:.*}", (digits as i32 - 1 - exp) as usize, v))
}

pub fn set_real(cx: &mut Cx, key: &str, v: f64) {
    // the fewest of 15, 16 or 17 digits that read back as the same double
    let mut text = general(v, 15);
    for digits in [16, 17] {
        if rdil_sys::parse_f64(&text) == Some(v) {
            break;
        }
        text = general(v, digits);
    }
    store(cx, key, text.as_bytes());
}

pub fn set_string(cx: &mut Cx, key: &str, v: &str) {
    store(cx, key, v.as_bytes());
}

pub fn set_color(cx: &mut Cx, key: &str, v: u32) {
    store(cx, key, format!("{v:08x}").as_bytes());
}

/// Off makes the setters only mark the store; [`flush`] then writes. On by default.
pub fn set_autoflush(cx: &mut Cx, on: bool) {
    cx.settings.autoflush = on;
    if on && cx.settings.dirty {
        flush(cx);
    }
}

/// Writes the file if anything changed. True when it is up to date afterwards.
pub fn flush(cx: &mut Cx) -> bool {
    let s = &mut cx.settings;
    if !s.dirty {
        return true;
    }
    let Some(path) = &s.path else { return false };
    let mut out = b"# dil settings 1\n".to_vec();
    for (k, v) in s.entries.iter() {
        encode_key(k, &mut out);
        out.push(b'=');
        encode(v, &mut out);
        out.push(b'\n');
    }
    // Not synced: a persisted slider writes on every frame it moves. std's rename
    // replaces the old file in one step, on Windows too.
    let tmp = beside(path);
    if std::fs::write(&tmp, &out).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, path).is_err() {
        return false;
    }
    s.dirty = false;
    s.loaded = true;
    true
}

/// Forgets everything held, without touching the file.
pub fn clear(cx: &mut Cx) {
    cx.settings.entries.clear();
    cx.settings.dirty = false;
    cx.settings.loaded = false;
}

// ---- instance state: what Android keeps for a task it killed in the background ----

/// The host's: what it was given back at start.
pub fn set_restored_state(cx: &mut Cx, bytes: &[u8]) {
    cx.settings.restored = bytes.to_vec();
}

pub fn restored_state(cx: &Cx) -> &[u8] {
    &cx.settings.restored
}

pub fn set_state_saver(cx: &mut Cx, saver: Option<fn(&Cx) -> Vec<u8>>) {
    cx.settings.saver = saver;
}

/// None: nothing to save.
pub fn save_state(cx: &Cx) -> Option<Vec<u8>> {
    cx.settings.saver.map(|f| f(cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, removed when it ends.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("rdil-settings-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&d).expect("a temporary folder");
            Dir(d)
        }
        fn file(&self) -> PathBuf {
            self.0.join("settings.txt")
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_file_is_dils() {
        let dir = Dir::new("format");
        let mut cx = Cx::manual();
        open(&mut cx, dir.file());
        assert!(!loaded(&cx));
        set_string(&mut cx, "Main.user", "Ada\nLovelace\\\r");
        set_int(&mut cx, "Main.page", -12);
        set_bool(&mut cx, "#a=b", true);
        set_color(&mut cx, "Main.tint", 0xff00_12ab);
        set_real(&mut cx, "Main.x", 0.1);
        let written = std::fs::read(dir.file()).expect("written through");
        assert_eq!(
            written,
            b"# dil settings 1\n\\#a\\=b=true\nMain.page=-12\nMain.tint=ff0012ab\nMain.user=Ada\\nLovelace\\\\\\r\nMain.x=0.1\n"
        );
        let mut again = Cx::manual();
        open(&mut again, dir.file());
        assert!(loaded(&again));
        assert_eq!(get_string(&again, "Main.user", ""), "Ada\nLovelace\\\r");
        assert_eq!(get_int(&again, "Main.page", 0), -12);
        assert!(get_bool(&again, "#a=b", false));
        assert_eq!(get_color(&again, "Main.tint", 0), 0xff00_12ab);
        assert_eq!(get_real(&again, "Main.x", 0.0), 0.1);
        assert_eq!(get_int(&again, "no.such", 7), 7);
    }

    #[test]
    fn what_it_does_not_know_stays_as_it_was() {
        let dir = Dir::new("unknown");
        std::fs::write(dir.file(), b"# by hand\r\nz=\xff\r\na=1\na=2\n=none\nplain\n").expect("write");
        let mut cx = Cx::manual();
        open(&mut cx, dir.file());
        assert_eq!(get_int(&cx, "a", 0), 1);
        assert_eq!(get_string(&cx, "z", ""), "\u{fffd}");
        set_int(&mut cx, "m", 3);
        assert_eq!(std::fs::read(dir.file()).expect("read"), b"# dil settings 1\na=1\nm=3\nz=\xff\n");
    }

    #[test]
    fn writes_wait_when_told_and_a_stray_new_file_is_read() {
        let dir = Dir::new("flush");
        let mut cx = Cx::manual();
        open(&mut cx, dir.file());
        set_autoflush(&mut cx, false);
        set_int(&mut cx, "k", 1);
        assert!(!dir.file().exists());
        assert!(flush(&mut cx));
        assert!(dir.file().exists());
        std::fs::rename(dir.file(), beside(&dir.file())).expect("rename");
        open(&mut cx, dir.file());
        assert_eq!(get_int(&cx, "k", 0), 1);
        assert!(flush(&mut cx));
        assert!(dir.file().exists() && !beside(&dir.file()).exists());
        clear(&mut cx);
        assert_eq!(get_int(&cx, "k", 0), 0);
    }

    #[test]
    fn numbers_as_c_reads_and_writes_them() {
        let mut cx = Cx::manual(); // no path: held in memory
        set_string(&mut cx, "k", "  12abc");
        assert_eq!((get_int(&cx, "k", 0), get_real(&cx, "k", 0.0), get_color(&cx, "k", 0)), (12, 12.0, 0x12abc));
        set_string(&mut cx, "k", "-99999999999999999999");
        assert_eq!(get_int(&cx, "k", 0), i32::MIN);
        set_string(&mut cx, "k", "1.5e2x");
        assert_eq!(get_real(&cx, "k", 0.0), 150.0);
        set_string(&mut cx, "k", "word");
        assert_eq!((get_int(&cx, "k", 5), get_real(&cx, "k", 5.0)), (0, 0.0));
        for (v, text) in [(3.0, "3"), (12.345_678_901_2, "12.3456789012"), (1.0e20, "1e+20"), (1.0e-7, "1e-07"), (0.1 + 0.2, "0.30000000000000004")] {
            set_real(&mut cx, "r", v);
            assert_eq!(get_string(&cx, "r", ""), text);
        }
        assert!(!flush(&mut cx));
    }

    #[test]
    fn instance_state() {
        let mut cx = Cx::manual();
        assert_eq!(save_state(&cx), None);
        set_restored_state(&mut cx, b"abc");
        assert_eq!(restored_state(&cx), b"abc");
        set_state_saver(&mut cx, Some(|cx| restored_state(cx).to_vec()));
        assert_eq!(save_state(&cx), Some(b"abc".to_vec()));
    }
}
