//! A backend that is not a network (DIL's tests/net-core/net_fake_backend.h): what the
//! suites perform their requests against, chosen by the URL's path:
//!
//! ```text
//! /ok               200, body "hello"
//! /echo             200, the request's body sent back
//! /big/<n>          200, n bytes, in blocks
//! /slow/<ms>        200 after ms, checking cancellation every 10 ms
//! /pair/<ms>        runs until another /slow/ or /pair/ is running beside it
//! /flaky/<n>        Error::Io for the first n attempts, then 200
//! /status/<code>    that status, with Retry-After: 0 for a 503
//! /redirect/<n>     302 to /redirect/<n-1>, and /redirect/1 to /ok
//! /elsewhere        302 to https://other.example/ok
//! /r307, /r308      that status to /echo
//! /see-other        303 to /seen
//! /resume/<how>     a 20-byte file that honours Range
//! /setcookie        200 with a Set-Cookie from the query
//! /seen             200, the last request recorded
//! /json/<name>      200, application/json, the mapping tests' documents
//! /auth/...         a server that asks for Digest or Basic
//! /firstbyte/<ms>   silent for ms, then 200 (only an abort ends it)
//! /stall/<a>/<b>    answers after a ms, half the body, silent b ms, the rest
//! anything else     Error::Unsupported
//! ```

use crate::backend::{Abort, Backend, Transfer};
use crate::status::{Reachability, Transport};
use crate::{base64_decode, percent_decode, Error, Headers, Method, Request, Url};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

fn g<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the last request that reached the backend looked like.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: Method,
    pub url: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub requests: i32,
    pub read_timeout_ms: i32,
}

pub static SEEN: Mutex<Seen> = Mutex::new(Seen { method: Method::Get, url: String::new(), headers: Headers { entries: Vec::new() }, body: Vec::new(), requests: 0, read_timeout_ms: -1 });
pub static SLOW_NOW: AtomicI32 = AtomicI32::new(0);
pub static SLOW_PEAK: AtomicI32 = AtomicI32::new(0);
pub static ATTEMPTS: AtomicI32 = AtomicI32::new(0);
pub static RESUME_CALLS: AtomicI32 = AtomicI32::new(0);
pub static SLOW_ABORTED: AtomicI32 = AtomicI32::new(0);
pub static SLOW_FINISHED: AtomicI32 = AtomicI32::new(0);

pub fn seen() -> Seen {
    g(&SEEN).clone()
}

/// The network, as the test says it is.
#[derive(Clone, Copy, Debug)]
pub struct Net {
    pub answer: bool,
    pub online: bool,
    pub metered: bool,
    pub transport: Transport,
    pub watching: bool,
    pub queries: i32,
    pub changed: Option<fn()>,
    pub foreground: bool,
    pub foreground_calls: i32,
}

pub static NET: Mutex<Net> = Mutex::new(Net { answer: true, online: true, metered: false, transport: Transport::Wifi, watching: false, queries: 0, changed: None, foreground: true, foreground_calls: 0 });

pub fn net() -> MutexGuard<'static, Net> {
    g(&NET)
}

/// Says the network is now this, and tells the core to come and look.
pub fn set_network(online: bool, metered: bool, t: Transport) {
    let tell = {
        let mut n = net();
        n.online = online;
        n.metered = metered;
        n.transport = t;
        n.changed
    };
    if let Some(f) = tell {
        f();
    }
}

/// The authentication server's memory.
#[derive(Clone, Debug)]
pub struct Auth {
    pub challenges: i32,
    pub accepted: i32,
    pub requests: i32,
    pub ncs: Vec<u32>,
    pub last_authorization: String,
    pub last_algorithm: String,
    pub serial: i32,
    pub stale_next: bool,
    pub forget_next: bool,
    pub password: String,
}

pub static AUTH: Mutex<Option<Auth>> = Mutex::new(None);

pub fn auth() -> Auth {
    g(&AUTH).get_or_insert_with(auth_default).clone()
}

fn auth_default() -> Auth {
    Auth { challenges: 0, accepted: 0, requests: 0, ncs: Vec::new(), last_authorization: String::new(), last_algorithm: String::new(), serial: 0, stale_next: false, forget_next: false, password: "secret".to_string() }
}

pub fn reset_auth() {
    *g(&AUTH) = Some(auth_default());
}

pub fn reset() {
    ATTEMPTS.store(0, Ordering::SeqCst);
    RESUME_CALLS.store(0, Ordering::SeqCst);
    SLOW_PEAK.store(0, Ordering::SeqCst);
    let mut s = g(&SEEN);
    s.requests = 0;
    s.url.clear();
    s.headers.clear();
    s.body.clear();
}

/// Installs the fake as the backend.
pub fn install() {
    crate::backend::set(Some(BACKEND));
}

pub const BACKEND: Backend = Backend {
    perform,
    log_enabled: || false,
    log: |_| {},
    reachability,
    watch_reachability: |changed| {
        let mut n = net();
        n.changed = Some(changed);
        n.watching = true;
    },
    unwatch_reachability: || {
        let mut n = net();
        n.changed = None;
        n.watching = false;
    },
    reachability_foreground: |visible| {
        let mut n = net();
        n.foreground = visible;
        n.foreground_calls += 1;
    },
};

fn reachability(out: &mut Reachability) -> bool {
    let mut n = net();
    n.queries += 1;
    if !n.answer {
        return false;
    }
    out.online = n.online;
    out.metered = n.metered;
    out.transport = n.transport;
    true
}

fn path_of(url: &str) -> String {
    Url::parse(url).map(|u| u.path).unwrap_or_default()
}

fn query_of(url: &str) -> String {
    Url::parse(url).map(|u| u.query).unwrap_or_default()
}

fn atol(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, d) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let digits: String = d.chars().take_while(|c| c.is_ascii_digit()).collect();
    let v: i64 = digits.parse().unwrap_or(0);
    if neg { -v } else { v }
}

fn tail_number(path: &str) -> i64 {
    path.rfind('/').map_or(-1, |s| atol(&path[s + 1..]))
}

fn drain(t: &mut dyn Transfer) -> Vec<u8> {
    let mut out = Vec::new();
    let mut block = [0u8; 4096];
    let mut total = 0i64;
    loop {
        let n = t.pull(&mut block);
        if n == 0 {
            break;
        }
        out.extend_from_slice(&block[..n]);
        total += n as i64;
        let len = t.length();
        t.sent(total, len);
    }
    out
}

fn deliver(t: &mut dyn Transfer, body: &[u8]) {
    let total = body.len() as i64;
    t.answering();
    t.received(0, total);
    let mut at = 0;
    while at < body.len() {
        if t.cancelled() {
            return;
        }
        let n = (body.len() - at).min(4096);
        if !t.push(&body[at..at + n]) {
            return;
        }
        at += n;
        t.received(at as i64, total);
    }
}

/// A wait only the backend's abort can end.
struct Registration {
    hit: Arc<AtomicBool>,
}

impl Registration {
    fn new(t: &mut dyn Transfer) -> Registration {
        let hit = Arc::new(AtomicBool::new(false));
        let h = hit.clone();
        let a: Abort = Arc::new(move || h.store(true, Ordering::SeqCst));
        t.abortable(Some(a));
        Registration { hit }
    }

    fn wait(&self, ms: i64) -> bool {
        let until = Instant::now() + Duration::from_millis(ms.max(0) as u64);
        while Instant::now() < until {
            if self.hit.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        !self.hit.load(Ordering::SeqCst)
    }

    fn done(self, t: &mut dyn Transfer) {
        t.abortable(None);
    }
}

pub(crate) fn target_of(url: &str) -> String {
    crate::digest::target_of(url)
}

fn params_of(s: &str) -> Vec<(String, String)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] == b' ' || b[i] == b',') {
            i += 1;
        }
        let ns = i;
        while i < b.len() && b[i] != b'=' {
            i += 1;
        }
        let name = s[ns..i].to_string();
        if i < b.len() {
            i += 1;
        }
        let mut val = Vec::new();
        if i < b.len() && b[i] == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                }
                val.push(b[i]);
                i += 1;
            }
            if i < b.len() {
                i += 1;
            }
        } else {
            let vs = i;
            while i < b.len() && b[i] != b',' {
                i += 1;
            }
            val.extend_from_slice(&b[vs..i]);
        }
        out.push((name, String::from_utf8_lossy(&val).into_owned()));
    }
    out
}

fn param(p: &[(String, String)], name: &str) -> String {
    p.iter().find(|kv| kv.0 == name).map(|kv| kv.1.clone()).unwrap_or_default()
}

fn serve_auth(r: &Request, mode: &str, t: &mut dyn Transfer) {
    let mut guard = g(&AUTH);
    let a = guard.get_or_insert_with(auth_default);
    let ok = |t: &mut dyn Transfer, body: &str| {
        let out = t.out();
        out.status = 200;
        out.status_text = "OK".to_string();
        out.headers.set("Content-Type", "text/plain");
        deliver(t, body.as_bytes());
    };
    if mode == "hop" {
        let out = t.out();
        out.status = 302;
        out.status_text = "Found".to_string();
        out.headers.set("Location", "https://other.example/auth/md5");
        return deliver(t, b"moved");
    }
    if mode == "expire" {
        a.stale_next = true;
        a.serial += 1;
        return ok(t, "expired");
    }
    if mode == "restart" {
        a.forget_next = true;
        a.serial += 1;
        return ok(t, "restarted");
    }
    if let Some(pw) = mode.strip_prefix("password/") {
        a.password = pw.to_string();
        return ok(t, "changed");
    }
    a.requests += 1;
    let header = r.headers.value("Authorization");
    a.last_authorization = header.clone();
    let nonce = format!("nonce{}", a.serial);
    let offers_basic = mode == "basic" || mode == "any";
    let offers_md5 = matches!(mode, "md5" | "both" | "any" | "legacy");
    let offers_sha256 = matches!(mode, "sha256" | "both");
    let offers_sess = mode == "sess";
    let challenge = |a: &mut Auth, t: &mut dyn Transfer, stale: bool| {
        a.challenges += 1;
        let tail = format!(", nonce=\"{nonce}\", opaque=\"op1\"{}", if stale { ", stale=true" } else { "" });
        let out = t.out();
        out.status = 401;
        out.status_text = "Unauthorized".to_string();
        if mode == "any" {
            out.headers.add("WWW-Authenticate", "Basic realm=\"fake\"");
        }
        if offers_basic && mode == "basic" {
            out.headers.add("WWW-Authenticate", "Basic realm=\"fake\"");
        }
        if mode == "legacy" {
            out.headers.add("WWW-Authenticate", &format!("Digest realm=\"fake\"{tail}"));
        } else if offers_md5 {
            out.headers.add("WWW-Authenticate", &format!("Digest realm=\"fake\", qop=\"auth,auth-int\", algorithm=MD5{tail}"));
        }
        if offers_sha256 {
            out.headers.add("WWW-Authenticate", &format!("Digest realm=\"fake\", qop=\"auth\", algorithm=SHA-256{tail}"));
        }
        if offers_sess {
            out.headers.add("WWW-Authenticate", &format!("Digest realm=\"fake\", qop=\"auth\", algorithm=MD5-sess{tail}"));
        }
        out.headers.set("Content-Type", "text/plain");
        deliver(t, b"no");
    };
    if header.is_empty() {
        return challenge(a, t, false);
    }
    if let Some(b) = header.strip_prefix("Basic ") {
        let decoded = base64_decode(b).unwrap_or_default();
        if offers_basic && decoded == format!("calibre:{}", a.password).as_bytes() {
            a.accepted += 1;
            a.last_algorithm = "basic".to_string();
            return ok(t, "basic ok");
        }
        return challenge(a, t, false);
    }
    let Some(rest) = header.strip_prefix("Digest ") else { return challenge(a, t, false) };
    let p = params_of(rest);
    let algo = if param(&p, "algorithm").is_empty() { "MD5".to_string() } else { param(&p, "algorithm") };
    let qop = param(&p, "qop") == "auth";
    let realm = param(&p, "realm");
    let nc = u32::from_str_radix(&param(&p, "nc"), 16).unwrap_or(0);
    let offered = (algo == "MD5" && offers_md5) || (algo == "SHA-256" && offers_sha256) || (algo == "MD5-sess" && offers_sess);
    if !offered || param(&p, "username") != "calibre" || realm != "fake" {
        return challenge(a, t, false);
    }
    if param(&p, "nonce") != nonce {
        let stale = a.stale_next;
        a.stale_next = false;
        a.forget_next = false;
        return challenge(a, t, stale);
    }
    if param(&p, "uri") != target_of(&r.url) {
        return challenge(a, t, false);
    }
    let want = crate::digest::digest_response(&algo, "calibre", "fake", &a.password, r.method.name(), &target_of(&r.url), &nonce, nc, &param(&p, "cnonce"), qop);
    if param(&p, "response") != want {
        return challenge(a, t, false);
    }
    a.accepted += 1;
    a.ncs.push(nc);
    a.last_algorithm = algo;
    ok(t, "digest ok");
}

fn answer(t: &mut dyn Transfer, code: i32, text: &str, payload: &[u8]) {
    let out = t.out();
    out.status = code;
    out.status_text = text.to_string();
    out.headers.set("Content-Type", "text/plain");
    deliver(t, payload);
}

fn io(t: &mut dyn Transfer, why: &str) {
    t.out().error = Error::Io;
    t.out().message = why.to_string();
}

fn range_from(r: &Request) -> usize {
    let range = r.headers.value("Range");
    range.strip_prefix("bytes=").map_or(0, |v| atol(v).max(0) as usize)
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let path = path_of(&r.url);
    let body = drain(t);
    {
        let mut s = g(&SEEN);
        s.method = r.method;
        s.url = r.url.clone();
        s.headers = r.headers.clone();
        s.body = body.clone();
        s.read_timeout_ms = r.read_timeout_ms;
        s.requests += 1;
    }
    if path == "/ok" {
        return answer(t, 200, "OK", b"hello");
    }
    if path == "/echo" {
        return answer(t, 200, "OK", &body);
    }
    if path.starts_with("/big/") {
        let n = tail_number(&path).max(0) as usize;
        return answer(t, 200, "OK", &vec![b'x'; n]);
    }
    let pair = path.starts_with("/pair/");
    if path.starts_with("/slow/") || pair {
        let now = SLOW_NOW.fetch_add(1, Ordering::SeqCst) + 1;
        SLOW_PEAK.fetch_max(now, Ordering::SeqCst);
        let ms = tail_number(&path).max(0);
        let end = Instant::now() + Duration::from_millis(ms as u64);
        let mut cancelled = false;
        loop {
            if t.cancelled() {
                cancelled = true;
                break;
            }
            let now = Instant::now();
            if now >= end {
                break;
            }
            if pair && SLOW_PEAK.load(Ordering::SeqCst) >= 2 {
                break;
            }
            std::thread::sleep((end - now).min(Duration::from_millis(10)));
        }
        SLOW_NOW.fetch_sub(1, Ordering::SeqCst);
        if cancelled {
            return io(t, "the connection was closed");
        }
        return answer(t, 200, "OK", b"slow");
    }
    if path.starts_with("/flaky/") {
        let fails = tail_number(&path);
        if (ATTEMPTS.fetch_add(1, Ordering::SeqCst) as i64) < fails {
            return io(t, "the connection broke");
        }
        return answer(t, 200, "OK", b"eventually");
    }
    if path.starts_with("/status/") {
        let code = tail_number(&path) as i32;
        let out = t.out();
        if code == 503 {
            out.headers.set("Retry-After", "0");
        }
        out.status = code;
        out.status_text = "Told So".to_string();
        return deliver(t, b"no");
    }
    if path.starts_with("/redirect/") {
        let n = tail_number(&path);
        let out = t.out();
        out.status = 302;
        out.status_text = "Found".to_string();
        let loc = if n <= 1 { "/ok".to_string() } else { format!("/redirect/{}", n - 1) };
        out.headers.set("Location", &loc);
        return deliver(t, b"moved");
    }
    if path == "/r307" || path == "/r308" {
        let out = t.out();
        out.status = if path == "/r307" { 307 } else { 308 };
        out.status_text = "Moved".to_string();
        out.headers.set("Location", "/echo");
        return deliver(t, b"moved");
    }
    if path == "/see-other" {
        let out = t.out();
        out.status = 303;
        out.status_text = "See Other".to_string();
        out.headers.set("Location", "/seen");
        return deliver(t, b"moved");
    }
    const CONTENT: &[u8] = b"0123456789ABCDEFGHIJ";
    if path == "/resume/changed" {
        RESUME_CALLS.fetch_add(1, Ordering::SeqCst);
        let from = range_from(r);
        t.out().headers.set("ETag", "\"v2\"");
        if from > 0 && from < CONTENT.len() && r.headers.value("If-Range") == "\"v2\"" {
            let out = t.out();
            out.status = 206;
            out.status_text = "Partial Content".to_string();
            out.headers.set("Content-Range", &format!("bytes {from}-19/20"));
            return deliver(t, &CONTENT[from..]);
        }
        t.out().status = 200;
        t.out().status_text = "OK".to_string();
        deliver(t, &CONTENT[..8]);
        return io(t, "the connection dropped");
    }
    if path == "/resume/shrunk" {
        RESUME_CALLS.fetch_add(1, Ordering::SeqCst);
        let from = range_from(r);
        if from >= CONTENT.len() {
            let out = t.out();
            out.status = 416;
            out.status_text = "Range Not Satisfiable".to_string();
            out.headers.set("Content-Range", "bytes */20");
            return deliver(t, b"");
        }
        let out = t.out();
        out.status = if from > 0 { 206 } else { 200 };
        out.status_text = if from > 0 { "Partial Content" } else { "OK" }.to_string();
        if from > 0 {
            out.headers.set("Content-Range", &format!("bytes {from}-19/20"));
        }
        return deliver(t, &CONTENT[from..]);
    }
    if path.starts_with("/resume/") {
        let call = RESUME_CALLS.fetch_add(1, Ordering::SeqCst);
        if path == "/resume/fail-first" && call == 0 {
            t.out().status = 503;
            t.out().status_text = "Busy".to_string();
            return deliver(t, b"<html>busy</html>");
        }
        let from = range_from(r).min(CONTENT.len());
        let mut b = &CONTENT[from..];
        let out = t.out();
        if from > 0 {
            out.status = 206;
            out.status_text = "Partial Content".to_string();
            out.headers.set("Content-Range", &format!("bytes {from}-19/20"));
        } else {
            out.status = 200;
            out.status_text = "OK".to_string();
        }
        let cut = path == "/resume/breaks" && call < 2;
        if cut {
            b = &b[..(if call == 0 { 8 } else { 6 }).min(b.len())];
        }
        deliver(t, b);
        if cut {
            io(t, "the connection dropped");
        }
        return;
    }
    if path == "/elsewhere" {
        let out = t.out();
        out.status = 302;
        out.status_text = "Found".to_string();
        out.headers.set("Location", "https://other.example/ok");
        return deliver(t, b"moved");
    }
    if path == "/setcookie" {
        let out = t.out();
        out.status = 200;
        out.status_text = "OK".to_string();
        out.headers.add("Set-Cookie", &percent_decode(&query_of(&r.url)));
        return deliver(t, b"set");
    }
    if path == "/seen" {
        return answer(t, 200, "OK", b"seen");
    }
    if let Some(mode) = path.strip_prefix("/auth/") {
        return serve_auth(r, mode, t);
    }
    if path.starts_with("/firstbyte/") {
        let reg = Registration::new(t);
        let ok = reg.wait(tail_number(&path));
        reg.done(t);
        if !ok {
            SLOW_ABORTED.fetch_add(1, Ordering::SeqCst);
            return io(t, "the connection was closed");
        }
        SLOW_FINISHED.fetch_add(1, Ordering::SeqCst);
        return answer(t, 200, "OK", b"late");
    }
    if let Some(rest) = path.strip_prefix("/stall/") {
        let first = atol(rest);
        let gap = rest.find('/').map_or(0, |s| atol(&rest[s + 1..]));
        let reg = Registration::new(t);
        if !reg.wait(first) {
            reg.done(t);
            SLOW_ABORTED.fetch_add(1, Ordering::SeqCst);
            return io(t, "the connection was closed");
        }
        let out = t.out();
        out.status = 200;
        out.status_text = "OK".to_string();
        out.headers.set("Content-Type", "text/plain");
        t.answering();
        let half = vec![b'x'; 2048];
        t.received(0, 4096);
        t.push(&half);
        t.received(2048, 4096);
        if !reg.wait(gap) {
            reg.done(t);
            SLOW_ABORTED.fetch_add(1, Ordering::SeqCst);
            io(t, "the connection was closed");
            t.out().body.clear();
            return;
        }
        reg.done(t);
        t.push(&half);
        t.received(4096, 4096);
        SLOW_FINISHED.fetch_add(1, Ordering::SeqCst);
        return;
    }
    if let Some(name) = path.strip_prefix("/json/") {
        let doc: &str = match name {
            "person" => r#"{"person":{"age":42,"name":"Ada","score":1.5,"active":true,"home":{"city":"Lisbon","zip":"1000-001"},"tags":[{"name":"red","weight":1},{"name":"green","weight":2}],"words":["one","two"]},"extra":"ignored"}"#,
            "loose" => r#"{"person":{"age":"42","name":7,"score":"1.5","active":1,"rank":null,"home":{"city":"Porto"},"tags":[],"words":[]}}"#,
            "nomember" => r#"{"person":{"name":"Ada","score":1.5,"active":true,"tags":[],"words":[]}}"#,
            "wrong" => r#"{"person":{"age":{"no":1},"name":"Ada","score":1.5,"active":true,"tags":[],"words":[]}}"#,
            "null" => r#"{"person":{"age":null,"name":null,"score":null,"active":null,"tags":[],"words":[]}}"#,
            "notobject" => "[1, 2, 3]",
            "bad" => "{this is not json",
            "people" => r#"{"people":[{"id":"a","name":"Ann","age":30},{"id":"b","name":"Bob","age":40}]}"#,
            "people2" => r#"{"people":[{"id":"b","name":"Bobby","age":41},{"id":"c","name":"Cid","age":50}]}"#,
            "nopeople" => r#"{"nothing":true}"#,
            "badrow" => r#"{"people":[{"id":"a","name":"Ann","age":30},{"id":"b","age":40}]}"#,
            _ => r#"{"hello":"world","n":7,"deep":{"list":[1,2,3]}}"#,
        };
        let out = t.out();
        out.status = 200;
        out.status_text = "OK".to_string();
        out.headers.set("Content-Type", "application/json");
        return deliver(t, doc.as_bytes());
    }
    t.out().error = Error::Unsupported;
    t.out().message = format!("the fake backend has no {path}");
}
