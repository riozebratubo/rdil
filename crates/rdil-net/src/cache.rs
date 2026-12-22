//! The HTTP cache (DIL's dil_net_cache.cpp): rdil's own, on disk, a private cache in RFC
//! 9111's sense. One file per URL, named by the FNV-1a hash of the URL:
//!
//! ```text
//! DHC1
//! url https://api.example.com/items?page=2
//! status 200 OK
//! time 1759262400123
//! vary Accept-Language: en
//! header Content-Type: application/json
//!
//! <the body, as the app saw it>
//! ```
//!
//! Written to a temporary name and renamed over the old one; the directory's sizes and
//! last uses kept in memory so the cache stays under `max_bytes` by dropping the least
//! recently used (the last use is the file's modification time, so the order survives a
//! restart). The same file format as DIL's.

use crate::detail::{self, CacheHooks, CacheVerdict};
use crate::{CacheMode, Headers, Request, Response, Url};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where the files go and how much they may come to.
#[derive(Clone, Debug)]
pub struct Options {
    /// "" is "dil-http" under the platform's cache directory
    pub dir: String,
    pub max_bytes: i64,
    pub max_entry: i64,
}

impl Default for Options {
    fn default() -> Self {
        Options { dir: String::new(), max_bytes: 50 << 20, max_entry: 8 << 20 }
    }
}

const EXT: &str = ".dhc";

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn now_s() -> i64 {
    now_ms() / 1000
}

fn trimmed(s: &str) -> &str {
    s.trim_matches([' ', '\t'])
}

fn make_dirs(path: &str) -> bool {
    let _ = std::fs::create_dir_all(path);
    std::fs::metadata(path).is_ok()
}

fn write_file(path: &str, data: &[u8]) -> bool {
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let pid = std::process::id() as u64;
    let tmp = format!("{path}.tmp{}", (pid << 32) | SERIAL.fetch_add(1, Ordering::Relaxed) as u64);
    if std::fs::write(&tmp, data).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

fn touch(path: &str, unix_s: i64) {
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(unix_s.max(0) as u64));
    }
}

fn mtime_of(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

struct Listed {
    name: String,
    size: i64,
    mtime: i64,
}

fn our_leftover(n: &str) -> bool {
    let b = n.as_bytes();
    if b.len() <= 24 || &n[16..24] != ".dhc.tmp" {
        return false;
    }
    b.iter().enumerate().all(|(i, &c)| if i < 16 { c.is_ascii_digit() || (b'a'..=b'f').contains(&c) } else { i < 24 || c.is_ascii_digit() })
}

fn list_dir(dir: &str) -> Vec<Listed> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            continue;
        }
        let n = e.file_name().to_string_lossy().into_owned();
        let full = format!("{dir}/{n}");
        if our_leftover(&n) {
            if now_s() - mtime_of(&m) >= 60 {
                let _ = std::fs::remove_file(&full);
            }
            continue;
        }
        if n.len() <= 4 || !n.ends_with(EXT) {
            continue;
        }
        out.push(Listed { name: n, size: m.len() as i64, mtime: mtime_of(&m) });
    }
    out
}

fn key_for(url: &str) -> String {
    url.split('#').next().unwrap_or("").to_string()
}

fn file_for(key: &str) -> String {
    let mut h: u64 = 1469598103934665603;
    for c in key.bytes() {
        h ^= c as u64;
        h = h.wrapping_mul(1099511628211);
    }
    format!("{h:016x}{EXT}")
}

/// An HTTP date as unix seconds (years from 1970); None when unreadable.
fn parse_http_date(text: &str) -> Option<i64> {
    crate::cookies::http_date(text, 1970)
}

fn directives(h: &Headers, name: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in h.all(name) {
        let b = line.as_bytes();
        let mut at = 0;
        while at <= b.len() {
            let mut end = at;
            let mut q = false;
            while end < b.len() && (q || b[end] != b',') {
                if b[end] == b'"' {
                    q = !q;
                }
                end += 1;
            }
            let part = trimmed(&line[at..end]);
            if !part.is_empty() {
                let (k, mut v) = match part.find('=') {
                    Some(eq) => (trimmed(&part[..eq]).to_ascii_lowercase(), trimmed(&part[eq + 1..]).to_string()),
                    None => (part.to_ascii_lowercase(), String::new()),
                };
                if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
                    v = v[1..v.len() - 1].to_string();
                }
                out.insert(k, v);
            }
            at = end + 1;
        }
    }
    out
}

fn seconds_of(d: &BTreeMap<String, String>, name: &str) -> Option<i64> {
    let v = d.get(name).filter(|v| !v.is_empty())?;
    let mut n = 0i64;
    for c in v.bytes() {
        if !c.is_ascii_digit() {
            return None;
        }
        n = (n * 10 + (c - b'0') as i64).min(0x7fff_ffff);
    }
    Some(n)
}

fn heuristically_cacheable(status: i32) -> bool {
    matches!(status, 200 | 203 | 204 | 206 | 300 | 301 | 308 | 404 | 405 | 410 | 414 | 501)
}

fn kept_header(name: &str) -> bool {
    const DROP: [&str; 11] = ["connection", "keep-alive", "proxy-connection", "transfer-encoding", "te", "trailer", "upgrade", "set-cookie", "set-cookie2", "content-encoding", "content-length"];
    let l = name.to_ascii_lowercase();
    !DROP.contains(&l.as_str())
}

#[derive(Default)]
struct Entry {
    url: String,
    time_ms: i64,
    vary: Vec<(String, String)>,
    response: Response,
}

fn encode(e: &Entry) -> Vec<u8> {
    let mut out = format!("DHC1\nurl {}\nstatus {} {}\ntime {}\n", e.url, e.response.status, e.response.status_text, e.time_ms);
    for (n, v) in &e.vary {
        out.push_str(&format!("vary {n}: {v}\n"));
    }
    for h in &e.response.headers {
        out.push_str(&format!("header {}: {}\n", h.name, h.value));
    }
    out.push('\n');
    let mut b = out.into_bytes();
    b.extend_from_slice(&e.response.body);
    b
}

fn decode(text: &[u8]) -> Option<Entry> {
    let end = text.windows(2).position(|w| w == b"\n\n")?;
    if !text.starts_with(b"DHC1\n") {
        return None;
    }
    let head = String::from_utf8_lossy(&text[5..end]).into_owned();
    let mut e = Entry::default();
    for line in head.split('\n') {
        let Some(sp) = line.find(' ') else { continue };
        let (what, rest) = (&line[..sp], &line[sp + 1..]);
        match what {
            "url" => e.url = rest.to_string(),
            "status" => {
                let digits: String = rest.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
                e.response.status = digits.parse().unwrap_or(0);
                e.response.status_text = rest.find(' ').map_or(String::new(), |i| rest[i + 1..].to_string());
            }
            "time" => e.time_ms = rest.trim().parse().unwrap_or(0),
            "vary" | "header" => {
                let Some(colon) = rest.find(':') else { continue };
                let (n, v) = (&rest[..colon], trimmed(&rest[colon + 1..]));
                if what == "vary" {
                    e.vary.push((n.to_string(), v.to_string()));
                } else {
                    e.response.headers.add(n, v);
                }
            }
            _ => {}
        }
    }
    e.response.body = text[end + 2..].to_vec();
    (e.response.status > 0 && !e.url.is_empty()).then_some(e)
}

#[derive(Clone, Copy)]
struct Slot {
    size: i64,
    last_used: i64,
}

struct State {
    on: bool,
    dir: String,
    max_bytes: i64,
    max_entry: i64,
    slots: BTreeMap<String, Slot>,
    total: i64,
}

static STATE: Mutex<State> = Mutex::new(State { on: false, dir: String::new(), max_bytes: 50 << 20, max_entry: 8 << 20, slots: BTreeMap::new(), total: 0 });
static MAX_ENTRY: AtomicUsize = AtomicUsize::new(8 << 20);

fn st() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

fn path_of(name: &str) -> String {
    format!("{}/{name}", st().dir)
}

fn evict_locked(s: &mut State) {
    if s.total <= s.max_bytes || s.slots.is_empty() {
        return;
    }
    // oldest first; of two used in the same second, the first by name
    let mut order: Vec<(i64, String)> = s.slots.iter().map(|(n, sl)| (sl.last_used, n.clone())).collect();
    order.sort();
    for (_, name) in order {
        if s.total <= s.max_bytes {
            break;
        }
        let _ = std::fs::remove_file(format!("{}/{name}", s.dir));
        if let Some(sl) = s.slots.remove(&name) {
            s.total -= sl.size;
        }
    }
}

fn note_written(name: &str, size: i64) {
    let mut s = st();
    if let Some(old) = s.slots.get(name).copied() {
        s.total -= old.size;
    }
    s.slots.insert(name.to_string(), Slot { size, last_used: now_s() });
    s.total += size;
    evict_locked(&mut s);
}

fn note_used(name: &str) {
    let now = now_s();
    let path = {
        let mut s = st();
        let Some(sl) = s.slots.get_mut(name) else { return };
        sl.last_used = now;
        format!("{}/{name}", s.dir)
    };
    touch(&path, now);
}

fn forget(name: &str) {
    let mut s = st();
    if let Some(sl) = s.slots.remove(name) {
        let _ = std::fs::remove_file(format!("{}/{name}", s.dir));
        s.total -= sl.size;
    }
}

fn is_on() -> bool {
    st().on
}

fn load(key: &str) -> Option<Entry> {
    let text = std::fs::read(path_of(&file_for(key))).ok()?;
    decode(&text).filter(|e| e.url == key)
}

fn save(key: &str, e: &Entry) -> bool {
    let name = file_for(key);
    let text = encode(e);
    if !write_file(&path_of(&name), &text) {
        return false;
    }
    note_written(&name, text.len() as i64);
    true
}

fn lifetime_of(r: &Response, received: i64) -> i64 {
    let d = directives(&r.headers, "Cache-Control");
    if let Some(s) = seconds_of(&d, "max-age") {
        return s;
    }
    let mut date = parse_http_date(&r.headers.value("Date"));
    if date.is_none() && !r.headers.has("Date") {
        date = Some(received);
    }
    if r.headers.has("Expires") {
        let Some(expires) = parse_http_date(&r.headers.value("Expires")) else { return 0 };
        return date.map_or(0, |d| expires - d);
    }
    if heuristically_cacheable(r.status) && r.headers.has("Last-Modified") {
        if let (Some(date), Some(modified)) = (date, parse_http_date(&r.headers.value("Last-Modified"))) {
            if date > modified {
                return ((date - modified) / 10).min(86400);
            }
        }
    }
    -1
}

fn age_of(e: &Entry) -> i64 {
    let now = now_s();
    let received = e.time_ms / 1000;
    let apparent = parse_http_date(&e.response.headers.value("Date")).map_or(0, |d| (received - d).max(0));
    let mut age_value = 0i64;
    if let Some(a) = e.response.headers.find("Age") {
        for c in trimmed(a).bytes() {
            if !c.is_ascii_digit() {
                break;
            }
            age_value = age_value * 10 + (c - b'0') as i64;
            if age_value > 0x7fff_ffff {
                age_value = 0x7fff_ffff;
                break;
            }
        }
    }
    apparent.max(age_value) + (now - received).max(0)
}

fn vary_matches(e: &Entry, hop: &Request) -> bool {
    e.vary.iter().all(|(n, v)| trimmed(&hop.headers.value(n)) == v)
}

fn lookup(hop: &Request, stored: &mut Response, conditional: &mut Headers) -> CacheVerdict {
    if !is_on() {
        return CacheVerdict::Miss;
    }
    let mode = hop.cache_mode;
    if matches!(mode, CacheMode::NetworkOnly | CacheMode::NoStore) {
        return CacheVerdict::Miss;
    }
    let miss = if mode == CacheMode::CacheOnly { CacheVerdict::Unavailable } else { CacheVerdict::Miss };
    let req = directives(&hop.headers, "Cache-Control");
    if req.contains_key("no-store") || hop.headers.has("If-None-Match") || hop.headers.has("If-Modified-Since") || hop.headers.has("Range") {
        return miss;
    }
    let req_max_age = seconds_of(&req, "max-age");
    let req_no_cache = req.contains_key("no-cache") || hop.headers.value("Pragma").to_ascii_lowercase().contains("no-cache") || req_max_age == Some(0);
    let key = key_for(&hop.url);
    let Some(e) = load(&key).filter(|e| vary_matches(e, hop)) else { return miss };
    let name = file_for(&key);
    let age = age_of(&e);
    if matches!(mode, CacheMode::PreferCache | CacheMode::CacheOnly) {
        *stored = e.response;
        stored.headers.set("Age", &age.to_string());
        note_used(&name);
        return CacheVerdict::Fresh;
    }
    let resp = directives(&e.response.headers, "Cache-Control");
    let lifetime = lifetime_of(&e.response, e.time_ms / 1000);
    if !req_no_cache && !resp.contains_key("no-cache") && lifetime > age && req_max_age.is_none_or(|m| age <= m) {
        *stored = e.response;
        stored.headers.set("Age", &age.to_string());
        note_used(&name);
        return CacheVerdict::Fresh;
    }
    let etag = e.response.headers.value("ETag");
    let modified = e.response.headers.value("Last-Modified");
    if etag.is_empty() && modified.is_empty() {
        return CacheVerdict::Miss;
    }
    if !etag.is_empty() {
        conditional.set("If-None-Match", &etag);
    }
    if !modified.is_empty() {
        conditional.set("If-Modified-Since", &modified);
    }
    *stored = e.response;
    CacheVerdict::Revalidate
}

fn refresh(hop: &Request, not_modified: &Response, stored: &mut Response) {
    if !is_on() {
        return;
    }
    let key = key_for(&hop.url);
    let Some(mut e) = load(&key) else { return };
    e.response.headers.remove("Age");
    for h in &not_modified.headers {
        if kept_header(&h.name) {
            e.response.headers.set(&h.name, &h.value);
        }
    }
    e.time_ms = now_ms();
    save(&key, &e);
    *stored = e.response;
    stored.headers.set("Age", "0");
}

fn store(hop: &Request, answer: &Response, body: &[u8], complete: bool) {
    if !is_on() || !complete || hop.cache_mode == CacheMode::NoStore {
        return;
    }
    let key = key_for(&hop.url);
    let req = directives(&hop.headers, "Cache-Control");
    let resp = directives(&answer.headers, "Cache-Control");
    if req.contains_key("no-store") || hop.headers.has("Range") {
        return;
    }
    if resp.contains_key("no-store") || answer.headers.value("Vary").contains('*') || !heuristically_cacheable(answer.status) || answer.status == 206 {
        if resp.contains_key("no-store") {
            forget(&file_for(&key));
        }
        return;
    }
    let validators = answer.headers.has("ETag") || answer.headers.has("Last-Modified");
    if lifetime_of(answer, now_s()) <= 0 && !validators {
        return;
    }
    if body.len() as i64 > st().max_entry {
        return;
    }
    let mut e = Entry { url: key.clone(), time_ms: now_ms(), ..Entry::default() };
    e.response.status = answer.status;
    e.response.status_text = answer.status_text.clone();
    for h in &answer.headers {
        if kept_header(&h.name) {
            e.response.headers.add(&h.name, &h.value);
        }
    }
    e.response.headers.set("Content-Length", &body.len().to_string());
    e.response.body = body.to_vec();
    for line in answer.headers.all("Vary") {
        for n in line.split(',') {
            let n = trimmed(n);
            if !n.is_empty() {
                e.vary.push((n.to_string(), trimmed(&hop.headers.value(n)).to_string()));
            }
        }
    }
    save(&key, &e);
}

fn invalidate(hop: &Request, answer: &Response) {
    if !is_on() {
        return;
    }
    forget(&file_for(&key_for(&hop.url)));
    let Some(base) = Url::parse(&hop.url) else { return };
    for h in ["Location", "Content-Location"] {
        if let Some(target) = answer.headers.find(h).and_then(|v| Url::resolve(&base, v)) {
            if target.origin() == base.origin() {
                forget(&file_for(&key_for(&target.str())));
            }
        }
    }
}

const HOOKS: CacheHooks = CacheHooks { lookup, refresh, store, invalidate, max_entry: || MAX_ENTRY.load(Ordering::Relaxed) };

fn turn_off() {
    let mut s = st();
    s.on = false;
    s.dir.clear();
    s.slots.clear();
    s.total = 0;
}

/// Turns the cache on (`cx` names the platform's cache directory when `options.dir` is
/// empty). A directory that cannot be made or used leaves it off.
pub fn enable(cx: &rdil_ui::Cx, options: &Options) {
    let mut dir = options.dir.clone();
    if dir.is_empty() {
        let base = rdil_ui::screen::platform::cache_dir(cx);
        if base.is_empty() {
            return turn_off();
        }
        dir = format!("{base}/dil-http");
    }
    while dir.len() > 1 && (dir.ends_with('/') || dir.ends_with('\\')) {
        dir.pop();
    }
    if !make_dirs(&dir) {
        return turn_off();
    }
    let found = list_dir(&dir);
    {
        let mut s = st();
        s.dir = dir;
        s.max_bytes = if options.max_bytes > 0 { options.max_bytes } else { 50 << 20 };
        s.max_entry = if options.max_entry > 0 { options.max_entry } else { 8 << 20 }.min(s.max_bytes);
        s.slots.clear();
        s.total = 0;
        for l in found {
            s.total += l.size;
            s.slots.insert(l.name, Slot { size: l.size, last_used: l.mtime });
        }
        evict_locked(&mut s);
        s.on = true;
        MAX_ENTRY.store(s.max_entry as usize, Ordering::Relaxed);
    }
    detail::set_cache_hooks(Some(HOOKS));
}

pub fn enabled() -> bool {
    is_on()
}

/// Everything, gone -- files and all.
pub fn clear() {
    let mut s = st();
    if s.dir.is_empty() {
        return;
    }
    for l in list_dir(&s.dir) {
        let _ = std::fs::remove_file(format!("{}/{}", s.dir, l.name));
    }
    s.slots.clear();
    s.total = 0;
}

pub fn size() -> i64 {
    st().total
}

pub fn count() -> usize {
    st().slots.len()
}

/// Forgets one URL's answer; true if there was one.
pub fn remove(url: &str) -> bool {
    let name = file_for(&key_for(url));
    if !st().slots.contains_key(&name) {
        return false;
    }
    forget(&name);
    true
}

pub fn directory() -> String {
    st().dir.clone()
}
