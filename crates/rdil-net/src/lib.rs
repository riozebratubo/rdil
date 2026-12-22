//! rdil-net: HTTP and the rest of the network, for an rdil app (DIL's dil/net, dil_net.h).
//!
//! A complete client over whatever the platform already has: WinHTTP on Windows,
//! java.net.HttpURLConnection through JNI on Android, libcurl (loaded at run time) on
//! Linux, NSURLSession on Apple.
//!
//! ```ignore
//! rdil_net::get(cx, "https://example.com/api", |cx, r| {
//!     if r.ok() { /* r.status, r.text() */ }
//! });
//! ```
//!
//! Async by default. The request runs on a worker; the handler runs on the frame thread, at
//! the top of the next frame, with the app's `Cx` (D74), so it may touch a screen. An idle
//! app draws nothing while the request is in flight and one frame when it lands.
//!
//! One thread rule: every callback rdil-net makes -- the handler, progress, a chunk of a
//! streamed body -- runs on the frame thread, in order. The exceptions are what a request
//! pulls its body from ([`BodySource`]) and the [`Transform`] it runs on the worker: both
//! say so where they are declared.
//!
//! Nothing here panics on bad input: every failure is a value, [`Response::error`].
//!
//! Pay for what you use: the jar, the cache, Digest, the watchdog and the proxy answers
//! reach the core only through hooks their own `enable` installs, so an app that never
//! names them carries none of them (the link-time optimizer drops what nothing reaches).

#![allow(clippy::too_many_arguments)]

mod core;
/// The JSON crate a generated .req mapping reads through (so an app names rdil-net alone).
pub use rdil_json as json;
pub mod backend;
pub mod body;
pub mod cache;
pub mod client;
pub mod cookies;
pub mod digest;
pub mod ifaddr;
pub mod image;
pub mod md;
pub mod ntlm;
pub mod proxyauth;
pub mod psl;
pub mod req;
pub mod sock;
pub mod status;
pub mod tcp;
pub mod udp;
pub mod watchdog;
pub mod ws;
pub mod ws_object;
#[cfg(feature = "fake")]
pub mod fake;

pub use crate::core::{download, get, get_with, head, del, in_flight, max_workers, patch, post, pump, put, response, send, send_blocking, send_blocking_cancellable, send_fire, set_max_workers, upload, Cancel, Handle, Status, SyncHooks};
pub use body::{content_type_for_path, Multipart};
pub use client::Client;

use std::sync::{Arc, Mutex};

//-----------------------------------------------------------------------------
// Methods
//-----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    #[default]
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    /// "GET", "HEAD", ...: what goes on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }

    /// GET, HEAD, PUT and DELETE: the ones a server is entitled to see twice.
    pub fn is_idempotent(self) -> bool {
        matches!(self, Method::Get | Method::Head | Method::Put | Method::Delete)
    }
}

pub fn method_name(m: Method) -> &'static str {
    m.name()
}

pub fn method_is_idempotent(m: Method) -> bool {
    m.is_idempotent()
}

//-----------------------------------------------------------------------------
// Errors
//-----------------------------------------------------------------------------

/// Why a request did not come back with a response. A server that answered 404 is not an
/// error: that is `Error::None` with status 404.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Error {
    #[default]
    None,
    BadUrl,
    Offline,
    Resolve,
    Connect,
    Timeout,
    Tls,
    Io,
    TooManyRedirects,
    Cancelled,
    Unsupported,
    Internal,
}

/// "timeout", "tls", ...: short, lower case, for a log or a screen.
pub fn error_name(e: Error) -> &'static str {
    match e {
        Error::None => "none",
        Error::BadUrl => "bad url",
        Error::Offline => "offline",
        Error::Resolve => "resolve",
        Error::Connect => "connect",
        Error::Timeout => "timeout",
        Error::Tls => "tls",
        Error::Io => "io",
        Error::TooManyRedirects => "too many redirects",
        Error::Cancelled => "cancelled",
        Error::Unsupported => "unsupported",
        Error::Internal => "internal",
    }
}

//-----------------------------------------------------------------------------
// Escaping, base64, queries
//-----------------------------------------------------------------------------

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Percent-escapes everything but A-Z a-z 0-9 and the bytes in `keep` (RFC 3986).
pub fn percent_encode_keep(s: &[u8], keep: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &c in s {
        if c.is_ascii_alphanumeric() || (c != 0 && keep.as_bytes().contains(&c)) {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 15) as usize] as char);
        }
    }
    out
}

/// The unreserved set kept: what a query value or a path segment wants.
pub fn percent_encode(s: &str) -> String {
    percent_encode_keep(s.as_bytes(), "-_.~")
}

/// The bytes, `%XX` turned back; a `%` not followed by two hex digits stays.
pub fn percent_decode_bytes(s: &str) -> Vec<u8> {
    fn hex(c: u8) -> i32 {
        match c {
            b'0'..=b'9' => (c - b'0') as i32,
            b'a'..=b'f' => (c - b'a' + 10) as i32,
            b'A'..=b'F' => (c - b'A' + 10) as i32,
            _ => -1,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let (a, c) = (hex(b[i + 1]), hex(b[i + 2]));
            if a >= 0 && c >= 0 {
                out.push((a * 16 + c) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// As text: bytes that are not UTF-8 become U+FFFD (D32).
pub fn percent_decode(s: &str) -> String {
    lossy(percent_decode_bytes(s))
}

pub(crate) fn lossy(v: Vec<u8>) -> String {
    match String::from_utf8(v) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64, without line breaks.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let v = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        for s in [18, 12, 6, 0] {
            out.push(B64[((v >> s) & 63) as usize] as char);
        }
        i += 3;
    }
    if i < bytes.len() {
        let two = bytes.len() - i == 2;
        let v = ((bytes[i] as u32) << 16) | if two { (bytes[i + 1] as u32) << 8 } else { 0 };
        out.push(B64[((v >> 18) & 63) as usize] as char);
        out.push(B64[((v >> 12) & 63) as usize] as char);
        out.push(if two { B64[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push('=');
    }
    out
}

/// Base64 or its URL-safe alphabet; padding and white space are skipped. None for any
/// other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0i32);
    for c in text.bytes() {
        if matches!(c, b'=' | b'\r' | b'\n' | b' ' | b'\t') {
            continue;
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// name=value pairs.
pub type Fields = Vec<(String, String)>;

/// name=value&name=value, each side escaped (%20 for a space, never `+`).
pub fn query_string(fields: &[(String, String)]) -> String {
    let mut out = String::new();
    for (n, v) in fields {
        if !out.is_empty() {
            out.push('&');
        }
        out.push_str(&percent_encode(n));
        out.push('=');
        out.push_str(&percent_encode(v));
    }
    out
}

//-----------------------------------------------------------------------------
// URLs
//-----------------------------------------------------------------------------

/// A URL taken apart, for rdil's own questions; the platform is handed the whole string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub user: String,
    pub password: String,
    pub host: String,
    pub port: i32,
    pub path: String,
    pub query: String,
    pub fragment: String,
}

fn has_control(s: &str) -> bool {
    s.bytes().any(|c| c < 0x20 || c == 0x7f)
}

impl Url {
    /// None for anything that is not `<scheme>://<host>...`.
    pub fn parse(text: &str) -> Option<Url> {
        // a control character (CR and LF among them) would end a request line
        if has_control(text) {
            return None;
        }
        let scheme_end = text.find("://").filter(|&i| i > 0)?;
        let mut out = Url { scheme: text[..scheme_end].to_ascii_lowercase(), ..Url::default() };
        if !out.scheme.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'+' || c == b'-' || c == b'.') {
            return None;
        }
        let p = scheme_end + 3;
        let auth_end = text[p..].find(['/', '?', '#']).map_or(text.len(), |i| p + i);
        let mut authority = text[p..auth_end].to_string();
        if authority.contains(' ') {
            return None;
        }
        if let Some(at) = authority.rfind('@') {
            let userinfo = authority[..at].to_string();
            authority = authority[at + 1..].to_string();
            match userinfo.find(':') {
                Some(c) => {
                    out.user = percent_decode(&userinfo[..c]);
                    out.password = percent_decode(&userinfo[c + 1..]);
                }
                None => out.user = percent_decode(&userinfo),
            }
        }
        // an IPv6 literal keeps its brackets, and its colons are not the port's
        let port_colon = if authority.starts_with('[') {
            let close = authority.find(']')?;
            (authority.as_bytes().get(close + 1) == Some(&b':')).then_some(close + 1)
        } else {
            authority.find(':')
        };
        if let Some(pc) = port_colon {
            let digits = &authority[pc + 1..];
            if digits.is_empty() {
                return None;
            }
            let mut port = 0i32;
            for c in digits.bytes() {
                if !c.is_ascii_digit() {
                    return None;
                }
                port = port * 10 + (c - b'0') as i32;
                if port > 65535 {
                    return None;
                }
            }
            out.port = port;
            authority.truncate(pc);
        }
        out.host = authority.to_ascii_lowercase();
        if out.host.is_empty() {
            return None;
        }
        let rest = &text[auth_end..];
        let (before_hash, frag) = match rest.find('#') {
            Some(h) => (&rest[..h], Some(&rest[h + 1..])),
            None => (rest, None),
        };
        if let Some(f) = frag {
            out.fragment = f.to_string();
        }
        match before_hash.find('?') {
            Some(q) => {
                out.query = before_hash[q + 1..].to_string();
                out.path = before_hash[..q].to_string();
            }
            None => out.path = before_hash.to_string(),
        }
        if out.path.is_empty() {
            out.path = "/".to_string();
        }
        Some(out)
    }

    pub fn is_empty(&self) -> bool {
        self.host.is_empty() && self.scheme.is_empty()
    }

    pub fn secure(&self) -> bool {
        self.scheme == "https"
    }

    /// 443, 80, or the explicit one.
    pub fn effective_port(&self) -> i32 {
        if self.port != 0 {
            self.port
        } else if self.scheme == "https" {
            443
        } else if self.scheme == "http" {
            80
        } else {
            0
        }
    }

    fn default_port(&self) -> bool {
        (self.scheme == "https" && self.port == 443) || (self.scheme == "http" && self.port == 80)
    }

    /// scheme://host[:port]
    pub fn origin(&self) -> String {
        let mut out = format!("{}://{}", self.scheme, self.host);
        if self.port != 0 && !self.default_port() {
            out.push_str(&format!(":{}", self.port));
        }
        out
    }

    /// Put back together.
    pub fn str(&self) -> String {
        let mut out = format!("{}://", self.scheme);
        if !self.user.is_empty() {
            out.push_str(&percent_encode(&self.user));
            if !self.password.is_empty() {
                out.push(':');
                out.push_str(&percent_encode(&self.password));
            }
            out.push('@');
        }
        out.push_str(&self.host);
        if self.port != 0 && !self.default_port() {
            out.push_str(&format!(":{}", self.port));
        }
        out.push_str(if self.path.is_empty() { "/" } else { &self.path });
        if !self.query.is_empty() {
            out.push('?');
            out.push_str(&self.query);
        }
        if !self.fragment.is_empty() {
            out.push('#');
            out.push_str(&self.fragment);
        }
        out
    }

    /// One query parameter, escaped, with the '&' if it is needed.
    pub fn add_param(&mut self, name: &str, value: &str) {
        if !self.query.is_empty() {
            self.query.push('&');
        }
        self.query.push_str(&percent_encode(name));
        self.query.push('=');
        self.query.push_str(&percent_encode(value));
    }

    /// `r` against this URL, as RFC 3986 5.2 resolves it. None for a reference with
    /// another scheme and no "//host" ("mailto:x").
    pub fn resolve(base: &Url, r: &str) -> Option<Url> {
        if r.is_empty() {
            let mut out = base.clone();
            out.fragment.clear();
            return (!base.host.is_empty()).then_some(out);
        }
        if has_control(r) {
            return None;
        }
        if let Some(u) = Url::parse(r) {
            return Some(u);
        }
        if base.host.is_empty() {
            return None;
        }
        // a scheme of its own makes the reference absolute
        let rb = r.as_bytes();
        if rb[0].is_ascii_alphabetic() {
            let mut i = 0;
            while i < rb.len() && (rb[i].is_ascii_alphanumeric() || matches!(rb[i], b'+' | b'-' | b'.')) {
                i += 1;
            }
            if i < rb.len() && rb[i] == b':' {
                return None;
            }
        }
        let mut out = base.clone();
        out.fragment.clear();
        if rb[0] != b'#' && rb[0] != b'?' {
            out.query.clear();
        }
        let mut rest = r.to_string();
        if rest.starts_with("//") {
            return Url::parse(&format!("{}:{}", base.scheme, rest));
        }
        if let Some(h) = rest.find('#') {
            out.fragment = rest[h + 1..].to_string();
            rest.truncate(h);
        }
        if let Some(q) = rest.find('?') {
            out.query = rest[q + 1..].to_string();
            rest.truncate(q);
        }
        if rest.is_empty() {
            return Some(out);
        }
        if rest.starts_with('/') {
            out.path = rest;
        } else {
            let mut dir = base.path.clone();
            dir.truncate(dir.rfind('/').map_or(0, |c| c + 1));
            if dir.is_empty() {
                dir = "/".to_string();
            }
            out.path = dir + &rest;
        }
        // remove_dot_segments, in a rooted path too; a last "." or ".." leaves the directory
        let mut parts: Vec<String> = Vec::new();
        let path = out.path.clone();
        let mut i = 1;
        while i <= path.len() {
            let slash = path[i..].find('/').map(|s| s + i);
            let stop = slash.unwrap_or(path.len());
            let seg = &path[i..stop];
            if seg == ".." {
                parts.pop();
            } else if seg != "." {
                parts.push(seg.to_string());
            }
            match slash {
                None => {
                    if seg == "." || seg == ".." {
                        parts.push(String::new());
                    }
                    break;
                }
                Some(s) => i = s + 1,
            }
        }
        out.path = format!("/{}", parts.join("/"));
        Some(out)
    }
}

//-----------------------------------------------------------------------------
// Headers
//-----------------------------------------------------------------------------

/// One header.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub value: String,
}

/// An ordered list, looked up without case: a header may appear more than once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers {
    entries: Vec<Entry>,
}

impl Headers {
    /// Case-insensitive ASCII compare, which is what a header name is.
    pub fn same_name(a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
    }

    /// Replaces every one of that name (the first keeps its place).
    pub fn set(&mut self, name: &str, value: &str) {
        let mut written = false;
        self.entries.retain_mut(|e| {
            if !Headers::same_name(&e.name, name) {
                return true;
            }
            if written {
                return false;
            }
            e.value = value.to_string();
            written = true;
            true
        });
        if !written {
            self.entries.push(Entry { name: name.to_string(), value: value.to_string() });
        }
    }

    /// Appends another.
    pub fn add(&mut self, name: &str, value: &str) {
        self.entries.push(Entry { name: name.to_string(), value: value.to_string() });
    }

    pub fn remove(&mut self, name: &str) {
        self.entries.retain(|e| !Headers::same_name(&e.name, name));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// The first one of that name.
    pub fn find(&self, name: &str) -> Option<&str> {
        self.entries.iter().find(|e| Headers::same_name(&e.name, name)).map(|e| e.value.as_str())
    }

    pub fn value(&self, name: &str) -> String {
        self.find(name).unwrap_or_default().to_string()
    }

    pub fn value_or(&self, name: &str, fallback: &str) -> String {
        self.find(name).unwrap_or(fallback).to_string()
    }

    /// Every one of that name, in order.
    pub fn all(&self, name: &str) -> Vec<String> {
        self.entries.iter().filter(|e| Headers::same_name(&e.name, name)).map(|e| e.value.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Entry> {
        self.entries.iter()
    }
}

impl std::ops::Index<usize> for Headers {
    type Output = Entry;
    fn index(&self, i: usize) -> &Entry {
        &self.entries[i]
    }
}

impl<'a> IntoIterator for &'a Headers {
    type Item = &'a Entry;
    type IntoIter = std::slice::Iter<'a, Entry>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

//-----------------------------------------------------------------------------
// How far along
//-----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub sent: i64,
    pub to_send: i64,
    pub received: i64,
    pub to_receive: i64,
    pub attempt: i32,
    pub status: i32,
}

impl Default for Progress {
    fn default() -> Self {
        Progress { sent: 0, to_send: -1, received: 0, to_receive: -1, attempt: 1, status: 0 }
    }
}

impl Progress {
    /// 0..1 for whichever half is moving, or -1 when the total is not known.
    pub fn fraction(&self) -> f32 {
        if self.received > 0 || self.to_receive > 0 {
            return if self.to_receive > 0 { (self.received as f64 / self.to_receive as f64) as f32 } else { -1.0 };
        }
        if self.to_send > 0 {
            return (self.sent as f64 / self.to_send as f64) as f32;
        }
        -1.0
    }
}

/// How far along, on the frame thread, at most once a frame drawn.
pub type ProgressHandler = Arc<Mutex<dyn FnMut(&mut rdil_ui::Cx, &Progress) + Send>>;

/// A piece of the response body, in order, on the frame thread. Setting one means the body
/// is not kept.
pub type ChunkHandler = Arc<Mutex<dyn FnMut(&mut rdil_ui::Cx, &[u8]) + Send>>;

/// Where a request's body comes from when it is not bytes in hand: fill `buf` and return
/// how many, 0 to end it, or [`BODY_FAILED`]. **Runs on the worker thread.**
pub type BodySource = Arc<Mutex<dyn FnMut(&mut [u8]) -> usize + Send>>;

/// What a [`BodySource`] returns when it cannot go on: the request fails with `Error::Io`
/// rather than going out with a short body.
pub const BODY_FAILED: usize = usize::MAX;

/// A fresh source for each send of a body that can be had again from its first byte.
pub type BodyOpen = Arc<dyn Fn() -> Option<BodySource> + Send + Sync>;

/// The answer, on the worker that fetched it, before the completion is queued: where bytes
/// become something the frame thread can use. **Runs on the worker thread.**
pub type Transform = Arc<dyn Fn(&mut Response) + Send + Sync>;

pub fn chunk_handler(f: impl FnMut(&mut rdil_ui::Cx, &[u8]) + Send + 'static) -> ChunkHandler {
    let a = Arc::new(Mutex::new(f));
    a
}

pub fn progress_handler(f: impl FnMut(&mut rdil_ui::Cx, &Progress) + Send + 'static) -> ProgressHandler {
    let a = Arc::new(Mutex::new(f));
    a
}

pub fn body_source(f: impl FnMut(&mut [u8]) -> usize + Send + 'static) -> BodySource {
    let a = Arc::new(Mutex::new(f));
    a
}

//-----------------------------------------------------------------------------
// Retrying, TLS, auth, the cache
//-----------------------------------------------------------------------------

/// Off unless asked for (`attempts` > 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Retry {
    pub attempts: i32,
    pub initial_backoff_ms: i32,
    pub multiplier: f64,
    pub max_backoff_ms: i32,
    pub jitter: bool,
    pub respect_retry_after: bool,
    pub idempotent_only: bool,
}

impl Default for Retry {
    fn default() -> Self {
        Retry { attempts: 0, initial_backoff_ms: 500, multiplier: 2.0, max_backoff_ms: 30000, jitter: true, respect_retry_after: true, idempotent_only: true }
    }
}

impl Retry {
    pub fn on(&self) -> bool {
        self.attempts > 0
    }
}

/// Pins, a CA of the app's own, cleartext, trust-on-first-use (see dil_net.h's Tls).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tls {
    /// "sha256/<base64>" (the leaf's SPKI) or "cert-sha256/<base64>" (the whole leaf)
    pub pins: Vec<String>,
    pub ca_pem: String,
    pub allow_cleartext: bool,
    pub report_peer_pin: bool,
    pub verify: bool,
}

impl Default for Tls {
    fn default() -> Self {
        Tls { pins: Vec::new(), ca_pem: String::new(), allow_cleartext: false, report_peer_pin: false, verify: true }
    }
}

impl Tls {
    pub fn is_empty(&self) -> bool {
        self.pins.is_empty() && self.ca_pem.is_empty() && !self.allow_cleartext && !self.report_peer_pin && self.verify
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthScheme {
    #[default]
    None,
    Digest,
    Any,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CacheMode {
    #[default]
    Default,
    PreferCache,
    CacheOnly,
    NetworkOnly,
    NoStore,
}

//-----------------------------------------------------------------------------
// The request
//-----------------------------------------------------------------------------

/// One request. Clone is cheap for what it holds by `Arc` (the callbacks).
#[derive(Clone)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Headers,
    /// the bytes to send; ignored when upload_from or body_source is set
    pub body: Vec<u8>,
    pub connect_timeout_ms: i32,
    pub read_timeout_ms: i32,
    /// the two-phase read timeout (0: read_timeout_ms for that phase)
    pub first_byte_timeout_ms: i32,
    pub stall_timeout_ms: i32,
    pub follow_redirects: bool,
    pub max_redirects: i32,
    pub proxy: String,
    pub proxy_user: String,
    pub proxy_password: String,
    pub proxy_system_credentials: bool,
    pub use_cookies: bool,
    pub cookie_jar: Option<Arc<cookies::Jar>>,
    pub cache_mode: CacheMode,
    pub retry: Retry,
    pub tls: Tls,
    pub auth_scheme: AuthScheme,
    pub auth_user: String,
    pub auth_password: String,
    pub on_chunk: Option<ChunkHandler>,
    pub download_to: String,
    pub upload_from: String,
    pub body_source: Option<BodySource>,
    pub body_length: i64,
    pub body_open: Option<BodyOpen>,
    pub on_progress: Option<ProgressHandler>,
    pub on_worker: Option<Transform>,
}

impl Default for Request {
    fn default() -> Self {
        Request {
            method: Method::Get,
            url: String::new(),
            headers: Headers::default(),
            body: Vec::new(),
            connect_timeout_ms: 15000,
            read_timeout_ms: 30000,
            first_byte_timeout_ms: 0,
            stall_timeout_ms: 0,
            follow_redirects: true,
            max_redirects: 10,
            proxy: String::new(),
            proxy_user: String::new(),
            proxy_password: String::new(),
            proxy_system_credentials: false,
            use_cookies: true,
            cookie_jar: None,
            cache_mode: CacheMode::Default,
            retry: Retry::default(),
            tls: Tls::default(),
            auth_scheme: AuthScheme::None,
            auth_user: String::new(),
            auth_password: String::new(),
            on_chunk: None,
            download_to: String::new(),
            upload_from: String::new(),
            body_source: None,
            body_length: -1,
            body_open: None,
            on_progress: None,
            on_worker: None,
        }
    }
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request").field("method", &self.method).field("url", &self.url).finish_non_exhaustive()
    }
}

impl Request {
    pub fn new(method: Method, url: impl Into<String>) -> Request {
        Request { method, url: url.into(), ..Request::default() }
    }

    pub fn header(mut self, name: &str, value: &str) -> Request {
        self.headers.set(name, value);
        self
    }

    /// The body, and the Content-Type that goes with it.
    pub fn content(mut self, bytes: impl Into<Vec<u8>>, content_type: &str) -> Request {
        self.body = bytes.into();
        self.headers.set("Content-Type", content_type);
        self
    }

    /// One query parameter, escaped, appended to the URL.
    pub fn param(mut self, name: &str, value: &str) -> Request {
        self.add_param(name, value);
        self
    }

    pub fn add_param(&mut self, name: &str, value: &str) {
        self.url.push(if self.url.contains('?') { '&' } else { '?' });
        self.url.push_str(&percent_encode(name));
        self.url.push('=');
        self.url.push_str(&percent_encode(value));
    }

    /// application/x-www-form-urlencoded.
    pub fn form(self, fields: &[(String, String)]) -> Request {
        self.content(query_string(fields), "application/x-www-form-urlencoded")
    }

    pub fn basic(self, user: &str, password: &str) -> Request {
        let v = basic_auth(user, password);
        self.header("Authorization", &v)
    }

    pub fn bearer(self, token: &str) -> Request {
        let v = bearer_auth(token);
        self.header("Authorization", &v)
    }

    /// Answer a Digest challenge.
    pub fn digest(mut self, user: &str, password: &str) -> Request {
        digest::enable();
        self.auth_scheme = AuthScheme::Digest;
        self.auth_user = user.to_string();
        self.auth_password = password.to_string();
        self
    }

    /// Answer whichever challenge the server sends.
    pub fn any_auth(mut self, user: &str, password: &str) -> Request {
        digest::enable();
        self.auth_scheme = AuthScheme::Any;
        self.auth_user = user.to_string();
        self.auth_password = password.to_string();
        self
    }

    pub fn timeout(mut self, connect_ms: i32, read_ms: i32) -> Request {
        self.connect_timeout_ms = connect_ms;
        self.read_timeout_ms = read_ms;
        self
    }

    /// The two-phase read timeout.
    pub fn phases(mut self, first_byte_ms: i32, stall_ms: i32) -> Request {
        watchdog::enable();
        self.first_byte_timeout_ms = first_byte_ms;
        self.stall_timeout_ms = stall_ms;
        self
    }

    pub fn retries(mut self, attempts: i32) -> Request {
        self.retry.attempts = attempts;
        self
    }

    pub fn pin(mut self, p: &str) -> Request {
        self.tls.pins.push(p.to_string());
        self
    }

    pub fn proxy_login(mut self, user: &str, password: &str) -> Request {
        proxyauth::enable();
        self.proxy_user = user.to_string();
        self.proxy_password = password.to_string();
        self
    }

    pub fn on_chunk(mut self, f: impl FnMut(&mut rdil_ui::Cx, &[u8]) + Send + 'static) -> Request {
        self.on_chunk = Some(chunk_handler(f));
        self
    }

    pub fn on_progress(mut self, f: impl FnMut(&mut rdil_ui::Cx, &Progress) + Send + 'static) -> Request {
        self.on_progress = Some(progress_handler(f));
        self
    }
}

//-----------------------------------------------------------------------------
// The response
//-----------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub status: i32,
    pub status_text: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub error: Error,
    pub message: String,
    pub url: String,
    pub elapsed_ms: f64,
    pub receiving_ms: f64,
    pub downloaded: i64,
    pub uploaded: i64,
    pub attempts: i32,
    pub saved_to: String,
    pub peer_pin: String,
    pub peer_cert: String,
    pub from_cache: bool,
    pub revalidated: bool,
}

impl Response {
    /// What a fresh answer starts as (one attempt).
    pub fn new() -> Response {
        Response { attempts: 1, ..Response::default() }
    }

    /// An answer, and one the server is happy with.
    pub fn ok(&self) -> bool {
        self.error == Error::None && (200..300).contains(&self.status)
    }

    pub fn failed(&self) -> bool {
        self.error != Error::None
    }

    /// The body as text (bytes that are not UTF-8 read as U+FFFD).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn data(&self) -> &[u8] {
        &self.body
    }

    pub fn size(&self) -> usize {
        self.body.len()
    }

    pub fn header(&self, name: &str) -> String {
        self.headers.value(name)
    }

    /// "200 OK", or "timeout: ...".
    pub fn summary(&self) -> String {
        if self.error != Error::None {
            let mut s = error_name(self.error).to_string();
            if !self.message.is_empty() {
                s.push_str(": ");
                s.push_str(&self.message);
            }
            return s;
        }
        format!("{} {}", self.status, self.status_text)
    }

    /// The body, parsed (a body that is not JSON is a null value, and `Err` says where the
    /// parse stopped).
    pub fn json(&self) -> Result<rdil_json::Value, rdil_json::Error> {
        rdil_json::parse_with(&self.body, rdil_json::Options::default())
    }
}

//-----------------------------------------------------------------------------
// Bodies' headers
//-----------------------------------------------------------------------------

/// "Basic <base64 of user:password>".
pub fn basic_auth(user: &str, password: &str) -> String {
    format!("Basic {}", base64_encode(format!("{user}:{password}").as_bytes()))
}

/// "Bearer <token>".
pub fn bearer_auth(token: &str) -> String {
    format!("Bearer {token}")
}

/// For generated code that fills a request's fields directly: these install what does
/// the work.
pub fn enable_digest() {
    digest::enable();
}

pub fn enable_phase_timeouts() {
    watchdog::enable();
}

//-----------------------------------------------------------------------------
// Logging
//-----------------------------------------------------------------------------

use std::sync::atomic::{AtomicI32, Ordering};

/// -1 follow the platform (DIL_NET_LOG / debug.dil.net), 0/1 told to.
static LOG_OVERRIDE: AtomicI32 = AtomicI32::new(-1);

/// Request logging, under the "dilnet" tag.
pub fn set_logging(on: bool) {
    LOG_OVERRIDE.store(on as i32, Ordering::Relaxed);
}

pub fn logging() -> bool {
    match LOG_OVERRIDE.load(Ordering::Relaxed) {
        -1 => backend::log_enabled(),
        v => v != 0,
    }
}

pub(crate) fn log_line(text: &str) {
    backend::log(text);
}

//-----------------------------------------------------------------------------
// Between the core and the parts that are not always there
//-----------------------------------------------------------------------------

pub mod detail {
    //! The hooks the optional parts install (DIL's dil::net::detail), and the helpers they
    //! share with the core.
    use super::*;
    use std::sync::RwLock;

    pub type CookieApply = fn(url: &str, out: &mut Headers, jar: Option<&Arc<cookies::Jar>>);
    pub type CookieStore = fn(url: &str, input: &Headers, jar: Option<&Arc<cookies::Jar>>);
    pub type AuthPre = fn(original: &Request, hop: &mut Request) -> bool;
    pub type AuthAnswer = fn(original: &Request, hop: &mut Request, out: &Response, preauthorized: bool, tries: i32) -> bool;

    /// A watch on one hop's two-phase clock.
    pub trait Watch: Send + Sync {
        fn touch(&self);
        fn answering(&self);
        /// Stops it; does not return while a fire is running.
        fn stop(&self);
    }
    pub type WatchFire = Arc<dyn Fn(i32) + Send + Sync>;
    pub type WatchStart = fn(first_byte_ms: i32, stall_ms: i32, fire: WatchFire) -> Arc<dyn Watch>;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CacheVerdict {
        Miss,
        Fresh,
        Revalidate,
        Unavailable,
    }

    #[derive(Clone, Copy)]
    pub struct CacheHooks {
        pub lookup: fn(hop: &Request, stored: &mut Response, conditional: &mut Headers) -> CacheVerdict,
        pub refresh: fn(hop: &Request, not_modified: &Response, stored: &mut Response),
        pub store: fn(hop: &Request, answer: &Response, body: &[u8], complete: bool),
        pub invalidate: fn(hop: &Request, answer: &Response),
        pub max_entry: fn() -> usize,
    }

    #[derive(Clone, Copy)]
    pub struct ProxyHooks {
        pub fill: fn(hop: &mut Request),
        pub refused: fn(hop: &Request, out: &Response),
    }

    #[derive(Default)]
    pub(crate) struct Hooks {
        pub cookie: Option<(CookieApply, CookieStore)>,
        pub auth: Option<(AuthPre, AuthAnswer)>,
        pub watch: Option<WatchStart>,
        pub cache: Option<CacheHooks>,
        pub proxy: Option<ProxyHooks>,
    }

    pub(crate) static HOOKS: RwLock<Hooks> = RwLock::new(Hooks { cookie: None, auth: None, watch: None, cache: None, proxy: None });

    pub(crate) fn hooks() -> std::sync::RwLockReadGuard<'static, Hooks> {
        HOOKS.read().unwrap_or_else(|p| p.into_inner())
    }

    fn hooks_mut() -> std::sync::RwLockWriteGuard<'static, Hooks> {
        HOOKS.write().unwrap_or_else(|p| p.into_inner())
    }

    pub fn set_cookie_hooks(h: Option<(CookieApply, CookieStore)>) {
        hooks_mut().cookie = h;
    }
    pub fn set_auth_hooks(h: Option<(AuthPre, AuthAnswer)>) {
        hooks_mut().auth = h;
    }
    pub fn set_watch_hooks(h: Option<WatchStart>) {
        hooks_mut().watch = h;
    }
    pub fn set_cache_hooks(h: Option<CacheHooks>) {
        hooks_mut().cache = h;
    }
    /// Whether proxy auth was enabled (Android sends a request with proxy credentials
    /// through h1 then; DIL's g_proxy_path).
    pub fn proxy_auth_enabled() -> bool {
        hooks().proxy.is_some()
    }

    pub fn set_proxy_hooks(h: Option<ProxyHooks>) {
        hooks_mut().proxy = h;
    }

    /// The jar's cookies for a connection that is not a request (the WebSocket handshake).
    pub fn apply_cookies(url: &str, out: &mut Headers, jar: Option<&Arc<cookies::Jar>>) {
        let h = hooks().cookie;
        if let Some((apply, _)) = h {
            apply(url, out, jar);
        }
    }

    pub fn store_cookies(url: &str, input: &Headers, jar: Option<&Arc<cookies::Jar>>) {
        let h = hooks().cookie;
        if let Some((_, store)) = h {
            store(url, input, jar);
        }
    }

    /// "http://user:password@host:port" -> the credentials into their own fields and the
    /// proxy without them. True if there were any.
    pub(crate) fn split_proxy_credentials(r: &mut Request) -> bool {
        let Some(at) = r.proxy.rfind('@') else { return false };
        let from = match r.proxy.find("://") {
            Some(s) if s <= at => s + 3,
            _ => 0,
        };
        let who = r.proxy[from..at].to_string();
        if r.proxy_user.is_empty() {
            match who.find(':') {
                Some(c) => {
                    r.proxy_user = percent_decode(&who[..c]);
                    r.proxy_password = percent_decode(&who[c + 1..]);
                }
                None => {
                    r.proxy_user = percent_decode(&who);
                    r.proxy_password.clear();
                }
            }
        }
        r.proxy = format!("{}{}", &r.proxy[..from], &r.proxy[at + 1..]);
        true
    }

    /// The stored proxy credentials, for a connection that is not a request.
    pub fn fill_proxy_credentials(r: &mut Request) {
        split_proxy_credentials(r);
        let p = hooks().proxy;
        if let (Some(p), true) = (p, r.proxy_user.is_empty()) {
            (p.fill)(r);
        }
    }

    /// A name that is an RFC 9110 token, and a value with no control character but a tab.
    pub fn header_fits(name: &str, value: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        if name.bytes().any(|u| u <= 0x20 || u >= 0x7f || b"\"(),/:;<=>?@[\\]{}".contains(&u)) {
            return false;
        }
        !value.bytes().any(|u| (u < 0x20 && u != b'\t') || u == 0x7f)
    }

    /// A space and bytes past ASCII %-escaped, for a request line.
    pub fn escape_wire(s: &str) -> String {
        if !s.bytes().any(|c| c == b' ' || c >= 0x80) {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len() + 8);
        for c in s.bytes() {
            if c == b' ' || c >= 0x80 {
                out.push('%');
                out.push(HEX[(c >> 4) as usize] as char);
                out.push(HEX[(c & 15) as usize] as char);
            } else {
                out.push(c as char);
            }
        }
        out
    }

    /// The Url form: escapes its path and query; true if anything changed.
    pub fn escape_wire_url(u: &mut Url) -> bool {
        let (p, q) = (escape_wire(&u.path), escape_wire(&u.query));
        let changed = p != u.path || q != u.query;
        u.path = p;
        u.query = q;
        changed
    }

    /// Files by UTF-8 path: 0 nothing there, 1 a file, 2 a directory.
    pub fn path_kind(path: &str) -> i32 {
        if path.is_empty() {
            return 0;
        }
        match std::fs::metadata(path) {
            Ok(m) if m.is_dir() => 2,
            Ok(m) if m.is_file() => 1,
            _ => 0,
        }
    }

    pub fn make_dir(path: &str) -> bool {
        std::fs::create_dir(path).is_ok() || path_kind(path) == 2
    }

    pub fn remove_file(path: &str) {
        let _ = std::fs::remove_file(path);
    }
}

//-----------------------------------------------------------------------------
// JSON, streamed from a response (DIL's dil_json_net_stream.cpp)
//-----------------------------------------------------------------------------

/// A request's body streamed into an ElementStream: sets `r.on_chunk`, so the body is
/// never whole in memory and each element reaches `each` on the frame thread, in order.
/// The request's own handler calls `finish()` on what comes back (only it knows the body
/// is over) and reads `error()`.
pub fn stream_elements(r: &mut Request, pointer: &str, each: impl FnMut(rdil_json::Value) -> bool + Send + 'static, options: rdil_json::Options) -> Arc<Mutex<rdil_json::stream::ElementStream<'static>>> {
    let s = Arc::new(Mutex::new(rdil_json::stream::ElementStream::new(pointer, each, options)));
    let feed = s.clone();
    r.on_chunk = Some(chunk_handler(move |_, data| {
        feed.lock().unwrap_or_else(|p| p.into_inner()).feed(data);
    }));
    s
}

/// The same for newline-delimited JSON.
pub fn stream_ndjson(r: &mut Request, each: impl FnMut(rdil_json::Value) -> bool + Send + 'static, options: rdil_json::Options) -> Arc<Mutex<rdil_json::stream::ElementStream<'static>>> {
    let s = Arc::new(Mutex::new(rdil_json::stream::ElementStream::ndjson(each, options)));
    let feed = s.clone();
    r.on_chunk = Some(chunk_handler(move |_, data| {
        feed.lock().unwrap_or_else(|p| p.into_inner()).feed(data);
    }));
    s
}
