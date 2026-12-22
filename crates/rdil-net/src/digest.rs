//! HTTP Digest authentication (RFC 7616, and RFC 2617's without a qop), and `Any`: answer
//! whichever of Digest and Basic the server asks for (DIL's dil_net_digest.cpp).
//!
//! Above every backend: the challenge parser, the answer, and a small per-origin memory of
//! what each server last asked, so the requests after the first go out already answered
//! with an nc that counts up. Not here: auth-int, SHA-512-256, `userhash`. Credentials go
//! only to the origin the request was made to.

use crate::md::{hex, md5, sha256};
use crate::{base64_encode, detail, AuthScheme, Headers, Request, Response, Url};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Algo {
    None,
    Md5,
    Md5Sess,
    Sha256,
    Sha256Sess,
}

#[derive(Clone, Debug)]
pub(crate) struct Challenge {
    digest: bool,
    known: bool,
    realm: String,
    nonce: String,
    opaque: String,
    algorithm: Algo,
    algorithm_name: String,
    has_qop: bool,
    qop_auth: bool,
    stale: bool,
    userhash: bool,
}

impl Default for Challenge {
    fn default() -> Self {
        Challenge { digest: false, known: true, realm: String::new(), nonce: String::new(), opaque: String::new(), algorithm: Algo::Md5, algorithm_name: "MD5".to_string(), has_qop: false, qop_auth: false, stale: false, userhash: false }
    }
}

impl Challenge {
    fn usable(&self) -> bool {
        if !self.digest {
            return true;
        }
        if self.algorithm == Algo::None || self.nonce.is_empty() || self.userhash {
            return false;
        }
        !self.has_qop || self.qop_auth
    }
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// The challenges in every `header` of `h`: a scheme, then name=value parameters.
pub(crate) fn parse_challenges(h: &Headers, header: &str) -> Vec<Challenge> {
    let mut out: Vec<Challenge> = Vec::new();
    for value in h.all(header) {
        let v = value.as_bytes();
        let n = v.len();
        let mut i = 0;
        let mut cur: Option<usize> = None;
        loop {
            while i < n && (is_space(v[i]) || v[i] == b',') {
                i += 1;
            }
            if i >= n {
                break;
            }
            let start = i;
            while i < n && !is_space(v[i]) && v[i] != b'=' && v[i] != b',' {
                i += 1;
            }
            let token = &value[start..i];
            if token.is_empty() {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < n && is_space(v[j]) {
                j += 1;
            }
            if let (true, Some(ci)) = (j < n && v[j] == b'=', cur) {
                i = j + 1;
                while i < n && is_space(v[i]) {
                    i += 1;
                }
                let mut val: Vec<u8> = Vec::new();
                if i < n && v[i] == b'"' {
                    i += 1;
                    while i < n && v[i] != b'"' {
                        if v[i] == b'\\' && i + 1 < n {
                            i += 1;
                        }
                        val.push(v[i]);
                        i += 1;
                    }
                    if i < n {
                        i += 1;
                    }
                } else {
                    let vs = i;
                    while i < n && v[i] != b',' && !is_space(v[i]) {
                        i += 1;
                    }
                    val.extend_from_slice(&v[vs..i]);
                }
                let val = String::from_utf8_lossy(&val).into_owned();
                let c = &mut out[ci];
                match token.to_ascii_lowercase().as_str() {
                    "realm" => c.realm = val,
                    "nonce" => c.nonce = val,
                    "opaque" => c.opaque = val,
                    "stale" => c.stale = val.eq_ignore_ascii_case("true"),
                    "userhash" => c.userhash = val.eq_ignore_ascii_case("true"),
                    "algorithm" => {
                        c.algorithm = match val.to_ascii_lowercase().as_str() {
                            "md5" => Algo::Md5,
                            "md5-sess" => Algo::Md5Sess,
                            "sha-256" => Algo::Sha256,
                            "sha-256-sess" => Algo::Sha256Sess,
                            _ => Algo::None,
                        };
                        c.algorithm_name = val;
                    }
                    "qop" => {
                        c.has_qop = true;
                        if val.split(',').any(|q| q.trim_matches([' ', '\t']).eq_ignore_ascii_case("auth")) {
                            c.qop_auth = true;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            let scheme = token.to_ascii_lowercase();
            let digest = scheme == "digest";
            out.push(Challenge { digest, known: digest || scheme == "basic", ..Challenge::default() });
            cur = Some(out.len() - 1);
        }
    }
    out.retain(|c| c.known);
    out
}

fn best_digest(all: &[Challenge]) -> Option<&Challenge> {
    let mut best: Option<&Challenge> = None;
    let mut best_r = -1;
    for c in all {
        if !c.digest || !c.usable() {
            continue;
        }
        let rank = if matches!(c.algorithm, Algo::Sha256 | Algo::Sha256Sess) { 2 } else { 1 };
        if rank > best_r {
            best = Some(c);
            best_r = rank;
        }
    }
    best
}

fn first_basic(all: &[Challenge]) -> Option<&Challenge> {
    all.iter().find(|c| !c.digest)
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn hash_hex(a: Algo, input: &str) -> String {
    if matches!(a, Algo::Sha256 | Algo::Sha256Sess) { hex(&sha256(input.as_bytes())) } else { hex(&md5(input.as_bytes())) }
}

fn make_cnonce() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0x243f_6a88_85a3_08d3);
    let n = COUNTER.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let s = format!("{n:x}:{t:x}:{:p}", &COUNTER);
    hex(&sha256(s.as_bytes()))[..16].to_string()
}

struct Entry {
    key: String,
    ch: Challenge,
    nc: u32,
    stamp: u64,
}

struct Cache {
    items: Vec<Entry>,
    clock: u64,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { items: Vec::new(), clock: 0 });
const CACHE_MAX: usize = 32;

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

/// scheme://host:port with the port always spelled.
fn origin_of(url: &str) -> String {
    Url::parse(url).map(|u| format!("{}://{}:{}", u.scheme, u.host, u.effective_port())).unwrap_or_default()
}

/// What goes on the request line.
pub(crate) fn target_of(url: &str) -> String {
    let Some(u) = Url::parse(url) else { return "/".to_string() };
    let mut t = if u.path.is_empty() { "/".to_string() } else { u.path };
    if !u.query.is_empty() {
        t.push('?');
        t.push_str(&u.query);
    }
    t
}

fn digest_response_of(c: &Challenge, user: &str, password: &str, method: &str, uri: &str, nc: u32, cnonce: &str) -> String {
    let mut ha1 = hash_hex(c.algorithm, &format!("{user}:{}:{password}", c.realm));
    if matches!(c.algorithm, Algo::Md5Sess | Algo::Sha256Sess) {
        ha1 = hash_hex(c.algorithm, &format!("{ha1}:{}:{cnonce}", c.nonce));
    }
    let ha2 = hash_hex(c.algorithm, &format!("{method}:{uri}"));
    if c.has_qop {
        return hash_hex(c.algorithm, &format!("{ha1}:{}:{nc:08x}:{cnonce}:auth:{ha2}", c.nonce));
    }
    hash_hex(c.algorithm, &format!("{ha1}:{}:{ha2}", c.nonce))
}

fn digest_header(c: &Challenge, user: &str, password: &str, method: &str, uri: &str, nc: u32) -> String {
    let cnonce = make_cnonce();
    let response = digest_response_of(c, user, password, method, uri, nc, &cnonce);
    let mut h = format!("Digest username={}, realm={}, nonce={}, uri={}, algorithm={}", quote(user), quote(&c.realm), quote(&c.nonce), quote(uri), c.algorithm_name);
    if c.has_qop {
        h.push_str(&format!(", qop=auth, nc={nc:08x}, cnonce={}", quote(&cnonce)));
    }
    h.push_str(&format!(", response={}", quote(&response)));
    if !c.opaque.is_empty() {
        h.push_str(&format!(", opaque={}", quote(&c.opaque)));
    }
    h
}

fn forget(key: &str) {
    let mut c = cache();
    if let Some(i) = c.items.iter().position(|e| e.key == key) {
        c.items.remove(i);
    }
}

fn remember(key: &str, ch: &Challenge) {
    let mut c = cache();
    c.clock += 1;
    let stamp = c.clock;
    if let Some(e) = c.items.iter_mut().find(|e| e.key == key) {
        e.ch = ch.clone();
        e.nc = 0;
        e.stamp = stamp;
        return;
    }
    if c.items.len() >= CACHE_MAX {
        let oldest = (0..c.items.len()).min_by_key(|&i| c.items[i].stamp).unwrap_or(0);
        c.items.remove(oldest);
    }
    c.items.push(Entry { key: key.to_string(), ch: ch.clone(), nc: 0, stamp });
}

fn basic(original: &Request) -> String {
    format!("Basic {}", base64_encode(format!("{}:{}", original.auth_user, original.auth_password).as_bytes()))
}

fn pre(original: &Request, hop: &mut Request) -> bool {
    let origin = origin_of(&hop.url);
    if origin.is_empty() || origin != origin_of(&original.url) {
        return false;
    }
    let key = format!("{origin}\n{}", original.auth_user);
    let (ch, nc) = {
        let mut c = cache();
        c.clock += 1;
        let clock = c.clock;
        let Some(e) = c.items.iter_mut().find(|e| e.key == key) else { return false };
        e.stamp = clock;
        if !e.ch.digest && original.auth_scheme != AuthScheme::Any {
            return false;
        }
        e.nc += 1;
        (e.ch.clone(), e.nc)
    };
    let v = if !ch.digest { basic(original) } else { digest_header(&ch, &original.auth_user, &original.auth_password, hop.method.name(), &target_of(&hop.url), nc) };
    hop.headers.set("Authorization", &v);
    true
}

fn answer(original: &Request, hop: &mut Request, out: &Response, preauthorized: bool, tries: i32) -> bool {
    let origin = origin_of(&hop.url);
    if origin.is_empty() || origin != origin_of(&original.url) {
        return false;
    }
    if original.body_source.is_some() && original.body_open.is_none() {
        return false;
    }
    let key = format!("{origin}\n{}", original.auth_user);
    let all = parse_challenges(&out.headers, "WWW-Authenticate");
    let mut pick = best_digest(&all);
    if pick.is_none() && original.auth_scheme == AuthScheme::Any {
        pick = first_basic(&all);
    }
    let Some(pick) = pick else {
        forget(&key);
        return false;
    };
    if tries >= 1 && !preauthorized && !(pick.digest && pick.stale && tries < 2) {
        forget(&key);
        return false;
    }
    remember(&key, pick);
    let nc = {
        let mut c = cache();
        match c.items.iter_mut().find(|e| e.key == key) {
            Some(e) => {
                e.nc += 1;
                e.nc
            }
            None => 1,
        }
    };
    let v = if !pick.digest { basic(original) } else { digest_header(pick, &original.auth_user, &original.auth_password, hop.method.name(), &target_of(&hop.url), nc) };
    hop.headers.set("Authorization", &v);
    true
}

/// Installs the hooks (what Request::digest / any_auth do).
pub fn enable() {
    detail::set_auth_hooks(Some((pre, answer)));
}

/// The `response` value for a set of facts, as an Authorization header carries it.
pub fn digest_response(algorithm: &str, user: &str, realm: &str, password: &str, method: &str, uri: &str, nonce: &str, nc: u32, cnonce: &str, with_qop: bool) -> String {
    let c = Challenge {
        digest: true,
        realm: realm.to_string(),
        nonce: nonce.to_string(),
        has_qop: with_qop,
        algorithm: match algorithm.to_ascii_lowercase().as_str() {
            "sha-256" => Algo::Sha256,
            "sha-256-sess" => Algo::Sha256Sess,
            "md5-sess" => Algo::Md5Sess,
            _ => Algo::Md5,
        },
        ..Challenge::default()
    };
    digest_response_of(&c, user, password, method, uri, nc, cnonce)
}

/// A proxy's Digest challenge, answered (the caller counts the nc).
pub(crate) fn digest_proxy_answer(challenge: &Headers, user: &str, password: &str, method: &str, uri: &str, nc: &mut i32) -> String {
    let all = parse_challenges(challenge, "Proxy-Authenticate");
    let Some(pick) = best_digest(&all) else { return String::new() };
    *nc += 1;
    digest_header(pick, user, password, method, uri, *nc as u32)
}

/// Forgets everything learnt from any server (a logout, a test).
pub fn digest_forget_all() {
    cache().items.clear();
}

pub fn digest_cache_size() -> usize {
    cache().items.len()
}

pub fn digest_md5_hex(bytes: &[u8]) -> String {
    hex(&md5(bytes))
}

pub fn digest_sha256_hex(bytes: &[u8]) -> String {
    hex(&sha256(bytes))
}
