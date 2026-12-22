//! The cookie jars (DIL's dil_net_cookies.cpp): one for the process, as a browser has one,
//! and as many more as the app makes -- rdil's own rather than the platform's, so the same
//! code stores and sends cookies everywhere, and a persisted jar is a line in the settings
//! store.
//!
//! The core's hooks run on pool workers, so a jar's state is under its mutex. The
//! settings store is the frame thread's: a change marks the jar dirty, and a frame task
//! writes every dirty persisted jar at the top of the next frame.

use crate::{detail, percent_decode, percent_encode, psl, Headers, Url};
use rdil_ui::Cx;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// One cookie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// no leading dot; matches subdomains unless host_only
    pub domain: String,
    pub path: String,
    /// unix seconds; 0 dies with the session
    pub expires: i64,
    pub secure: bool,
    pub http_only: bool,
    pub host_only: bool,
}

impl Default for Cookie {
    fn default() -> Self {
        Cookie { name: String::new(), value: String::new(), domain: String::new(), path: "/".to_string(), expires: 0, secure: false, http_only: false, host_only: false }
    }
}

impl Cookie {
    pub fn session(&self) -> bool {
        self.expires == 0
    }
}

const SETTINGS_KEY: &str = "dil.net.cookies";
const PER_DOMAIN: usize = 50;
const TOTAL: usize = 3000;
const MAX_AGE_CAP: i64 = 100 * 366 * 86400;

fn now_seconds() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn is_ip_host(host: &str) -> bool {
    host.contains(':') || (!host.is_empty() && host.bytes().all(|c| c.is_ascii_digit() || c == b'.'))
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn trimmed(s: &str) -> &str {
    s.trim_matches([' ', '\t'])
}

fn domain_matches(c: &Cookie, host: &str) -> bool {
    if c.domain.is_empty() {
        return false;
    }
    if c.domain == host {
        return true;
    }
    if c.host_only || host.len() <= c.domain.len() {
        return false;
    }
    host.ends_with(c.domain.as_str()) && host.as_bytes()[host.len() - c.domain.len() - 1] == b'.'
}

fn domain_within(domain: &str, host: &str) -> bool {
    if same(domain, host) {
        return true;
    }
    if host.len() <= domain.len() {
        return false;
    }
    let tail = &host.as_bytes()[host.len() - domain.len()..];
    tail.eq_ignore_ascii_case(domain.as_bytes()) && host.as_bytes()[host.len() - domain.len() - 1] == b'.'
}

fn path_matches(cookie_path: &str, path: &str) -> bool {
    if cookie_path.is_empty() || cookie_path == "/" {
        return true;
    }
    if !path.starts_with(cookie_path) {
        return false;
    }
    if path.len() == cookie_path.len() {
        return true;
    }
    cookie_path.ends_with('/') || path.as_bytes()[cookie_path.len()] == b'/'
}

fn default_path(path: &str) -> String {
    match path.rfind('/') {
        None | Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
    }
}

/// "Wed, 21 Oct 2015 07:28:00 GMT" and the two older forms, as unix seconds.
pub fn parse_http_date(text: &str) -> Option<i64> {
    http_date(text, 100)
}

/// The date, refusing a year before `min_year` (the jar takes 100 on, the cache 1970 on).
pub(crate) fn http_date(text: &str, min_year: i64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut day, mut month, mut year, mut hour, mut minute, mut second) = (0i64, -1i64, 0i64, 0i64, 0i64, 0i64);
    let (mut have_day, mut have_time) = (false, false);
    for t in text.split([' ', ',', '-', '\t']).filter(|t| !t.is_empty()) {
        if t.contains(':') {
            // sscanf("%d:%d:%d") >= 2
            let parts: Vec<&str> = t.split(':').collect();
            let num = |s: &str| -> Option<i64> {
                let d: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '+').collect();
                d.parse().ok()
            };
            if let (Some(h), Some(m)) = (parts.first().and_then(|s| num(s)), parts.get(1).and_then(|s| num(s))) {
                hour = h;
                minute = m;
                second = parts.get(2).and_then(|s| num(s)).unwrap_or(second);
                have_time = true;
            }
            continue;
        }
        if t.bytes().all(|c| c.is_ascii_digit()) {
            let v: i64 = t.parse().unwrap_or(0);
            if t.len() >= 3 || v > 31 || have_day {
                year = if v < 100 { v + if v < 70 { 2000 } else { 1900 } } else { v };
            } else {
                day = v;
                have_day = true;
            }
            continue;
        }
        let lt = t.to_ascii_lowercase();
        let lt = &lt[..lt.len().min(3)];
        if let Some(i) = MONTHS.iter().position(|m| *m == lt) {
            month = i as i64;
        }
    }
    if !have_day || month < 0 || year < min_year || !have_time {
        return None;
    }
    let m = month + 1;
    let y = year - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

#[derive(Default)]
struct Impl {
    items: Vec<Cookie>,
    on: bool,
    persist: bool,
    dirty: bool,
    key: String,
}

/// A jar. The process's is [`process_jar`]; [`Jar::make`] makes one of the app's own.
pub struct Jar {
    m: Mutex<Impl>,
}

impl std::fmt::Debug for Jar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Jar({} cookies)", self.count())
    }
}

fn put(j: &mut Impl, c: Cookie) {
    let now = now_seconds();
    if let Some(i) = j.items.iter().position(|e| e.name == c.name && same(&e.domain, &c.domain) && e.path == c.path) {
        if c.expires != 0 && c.expires <= now {
            j.items.remove(i);
        } else {
            j.items[i] = c;
        }
        j.dirty = true;
        return;
    }
    if c.expires != 0 && c.expires <= now {
        return;
    }
    if j.items.iter().filter(|e| same(&e.domain, &c.domain)).count() >= PER_DOMAIN {
        if let Some(i) = j.items.iter().position(|e| same(&e.domain, &c.domain)) {
            j.items.remove(i);
        }
    }
    if j.items.len() >= TOTAL {
        j.items.remove(0);
    }
    j.items.push(c);
    j.dirty = true;
}

fn serialise(items: &[Cookie]) -> String {
    let now = now_seconds();
    let mut out = String::new();
    for c in items {
        if c.session() || c.expires <= now {
            continue;
        }
        let flags = (c.secure as u8) + 2 * (c.http_only as u8) + 4 * (c.host_only as u8);
        out.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\n", percent_encode(&c.name), percent_encode(&c.value), percent_encode(&c.domain), percent_encode(&c.path), c.expires, (b'0' + flags) as char));
    }
    out
}

fn parse_into(text: &str, out: &mut Vec<Cookie>) {
    let now = now_seconds();
    for line in text.split('\n').filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.splitn(7, '\t').collect();
        if f.len() < 6 {
            continue;
        }
        let flags = f[5].bytes().next().map_or(0, |b| b.wrapping_sub(b'0'));
        let c = Cookie {
            name: percent_decode(f[0]),
            value: percent_decode(f[1]),
            domain: percent_decode(f[2]),
            path: percent_decode(f[3]),
            expires: f[4].trim().parse::<i64>().unwrap_or(0),
            secure: flags & 1 != 0,
            http_only: flags & 2 != 0,
            host_only: flags & 4 != 0,
        };
        if c.name.is_empty() || c.domain.is_empty() || c.expires <= now {
            continue;
        }
        out.push(c);
    }
}

static PERSISTING: Mutex<Vec<Weak<Jar>>> = Mutex::new(Vec::new());
static PROCESS: Mutex<Option<Arc<Jar>>> = Mutex::new(None);

fn g<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn load(cx: &mut Cx, j: &Jar) {
    let key = g(&j.m).key.clone();
    let text = rdil_ui::settings::get_string(cx, &key, "");
    let mut loaded = Vec::new();
    parse_into(&text, &mut loaded);
    let mut im = g(&j.m);
    for c in loaded {
        put(&mut im, c);
    }
    im.dirty = false;
}

fn flush_one(cx: &mut Cx, j: &Jar) {
    let (key, text) = {
        let mut im = g(&j.m);
        if !im.persist || !im.dirty {
            return;
        }
        im.dirty = false;
        (im.key.clone(), serialise(&im.items))
    };
    rdil_ui::settings::set_string(cx, &key, &text);
}

fn flush_all_dirty(cx: &mut Cx) {
    let live: Vec<Arc<Jar>> = {
        let mut p = g(&PERSISTING);
        p.retain(|w| w.strong_count() > 0);
        p.iter().filter_map(Weak::upgrade).collect()
    };
    for j in live {
        flush_one(cx, &j);
    }
}

fn keep_persisting(cx: &mut Cx, jar: &Arc<Jar>) {
    {
        let mut p = g(&PERSISTING);
        if !p.iter().any(|w| w.upgrade().is_some_and(|j| Arc::ptr_eq(&j, jar))) {
            p.push(Arc::downgrade(jar));
        }
    }
    rdil_core::FrameHost::frame_tasks(cx).add(flush_all_dirty);
}

fn jar_for(named: Option<&Arc<Jar>>) -> Option<Arc<Jar>> {
    match named {
        Some(j) => Some(j.clone()),
        None => g(&PROCESS).clone(),
    }
}

fn apply_hook(url: &str, out: &mut Headers, named: Option<&Arc<Jar>>) {
    let Some(jar) = jar_for(named) else { return };
    let line = jar.header_for(url);
    if line.is_empty() {
        return;
    }
    match out.find("Cookie").map(str::to_string) {
        Some(had) => out.set("Cookie", &format!("{had}; {line}")),
        None => out.set("Cookie", &line),
    }
}

fn store_hook(url: &str, input: &Headers, named: Option<&Arc<Jar>>) {
    let Some(jar) = jar_for(named) else { return };
    for line in input.all("Set-Cookie") {
        jar.set_from(url, &line);
    }
}

fn install_hooks() {
    detail::set_cookie_hooks(Some((apply_hook, store_hook)));
}

impl Jar {
    fn new() -> Jar {
        Jar { m: Mutex::new(Impl::default()) }
    }

    /// A new, empty jar, on from the start. With `persist_key`, loaded from the settings
    /// store under that key and written back whenever it changes. Frame thread.
    pub fn make(cx: &mut Cx, persist_key: &str) -> Arc<Jar> {
        let j = Arc::new(Jar::new());
        g(&j.m).on = true;
        install_hooks();
        if !persist_key.is_empty() {
            {
                let mut im = g(&j.m);
                im.persist = true;
                im.key = persist_key.to_string();
            }
            load(cx, &j);
            keep_persisting(cx, &j);
        }
        j
    }

    pub fn persist_key(&self) -> String {
        g(&self.m).key.clone()
    }

    /// What a request to this URL should send, "a=1; b=2", or empty.
    pub fn header_for(&self, url: &str) -> String {
        let Some(u) = Url::parse(url) else { return String::new() };
        let mut j = g(&self.m);
        if !j.on {
            return String::new();
        }
        let now = now_seconds();
        let before = j.items.len();
        j.items.retain(|c| c.session() || c.expires > now);
        if j.items.len() != before {
            j.dirty = true;
        }
        let mut sent: Vec<&Cookie> = j.items.iter().filter(|c| (!c.secure || u.secure()) && domain_matches(c, &u.host) && path_matches(&c.path, &u.path)).collect();
        // longer paths first, then the older first (stable)
        sent.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        let mut out = String::new();
        for c in sent {
            if !out.is_empty() {
                out.push_str("; ");
            }
            out.push_str(&c.name);
            out.push('=');
            out.push_str(&c.value);
        }
        out
    }

    /// Takes in one Set-Cookie line, as it arrived, for that URL.
    pub fn set_from(&self, url: &str, set_cookie: &str) {
        let Some(u) = Url::parse(url) else { return };
        let mut c = Cookie { domain: u.host.clone(), host_only: true, path: default_path(&u.path), ..Cookie::default() };
        let mut parts = set_cookie.split(';');
        let pair = trimmed(parts.next().unwrap_or(""));
        let Some(eq) = pair.find('=') else { return };
        c.name = trimmed(&pair[..eq]).to_string();
        c.value = trimmed(&pair[eq + 1..]).to_string();
        if c.name.is_empty() {
            return;
        }
        let (mut max_age, mut have_maxage) = (0i64, false);
        for attr in parts {
            let attr = trimmed(attr);
            if attr.is_empty() {
                continue;
            }
            let (name, value) = match attr.find('=') {
                Some(s) => (trimmed(&attr[..s]), trimmed(&attr[s + 1..])),
                None => (attr, ""),
            };
            if same(name, "Domain") && !value.is_empty() {
                let mut domain = value.strip_prefix('.').unwrap_or(value).to_ascii_lowercase();
                while domain.ends_with('.') {
                    domain.pop();
                }
                if domain.is_empty() {
                    continue;
                }
                if domain == u.host {
                    if !is_ip_host(&domain) && domain.contains('.') && !psl::is_public_suffix(&domain) {
                        c.host_only = false;
                    }
                    c.domain = domain;
                    continue;
                }
                let inside = u.host.len() > domain.len() && u.host.ends_with(domain.as_str()) && u.host.as_bytes()[u.host.len() - domain.len() - 1] == b'.';
                if !inside || is_ip_host(&u.host) || !domain.contains('.') || psl::is_public_suffix(&domain) {
                    return;
                }
                c.domain = domain;
                c.host_only = false;
            } else if same(name, "Path") && value.starts_with('/') {
                c.path = value.to_string();
            } else if same(name, "Max-Age") && !value.is_empty() {
                let neg = value.starts_with('-');
                let digits = &value[neg as usize..];
                if !digits.is_empty() && digits.bytes().all(|d| d.is_ascii_digit()) {
                    let mut v = 0i64;
                    for d in digits.bytes() {
                        if v < MAX_AGE_CAP {
                            v = v * 10 + (d - b'0') as i64;
                        }
                    }
                    max_age = if neg { -v } else { v.min(MAX_AGE_CAP) };
                    have_maxage = true;
                }
            } else if same(name, "Expires") && !value.is_empty() && !have_maxage {
                if let Some(when) = parse_http_date(value) {
                    c.expires = if when > 0 { when } else { -1 };
                }
            } else if same(name, "Secure") {
                c.secure = true;
            } else if same(name, "HttpOnly") {
                c.http_only = true;
            }
        }
        if c.secure && !u.secure() {
            return;
        }
        if have_maxage {
            c.expires = if max_age <= 0 { now_seconds() - 1 } else { now_seconds() + max_age };
        }
        let mut j = g(&self.m);
        if !j.on {
            return;
        }
        if !c.secure && !u.secure() && j.items.iter().any(|e| e.secure && e.name == c.name && (domain_within(&e.domain, &c.domain) || domain_within(&c.domain, &e.domain)) && path_matches(&e.path, &c.path)) {
            return;
        }
        put(&mut j, c);
    }

    pub fn set(&self, c: &Cookie) {
        if c.name.is_empty() || c.domain.is_empty() {
            return;
        }
        put(&mut g(&self.m), c.clone());
    }

    pub fn all(&self) -> Vec<Cookie> {
        g(&self.m).items.clone()
    }

    pub fn count(&self) -> usize {
        g(&self.m).items.len()
    }

    pub fn clear(&self) {
        let mut j = g(&self.m);
        j.items.clear();
        j.dirty = true;
    }

    pub fn clear_session(&self) {
        g(&self.m).items.retain(|c| !c.session());
    }

    /// Writes the jar out now; true when the store is up to date.
    pub fn flush(&self, cx: &mut Cx) -> bool {
        flush_one(cx, self);
        if !g(&self.m).persist {
            return true;
        }
        rdil_ui::settings::flush(cx)
    }
}

/// The process's jar: what a request with no cookie_jar uses. Off until [`enable`].
pub fn process_jar() -> Arc<Jar> {
    g(&PROCESS).get_or_insert_with(|| Arc::new(Jar::new())).clone()
}

/// Start keeping cookies; with `persist`, loaded from the settings store now and written
/// back whenever it changes.
pub fn enable(cx: &mut Cx, persist: bool) {
    let j = process_jar();
    {
        let mut im = g(&j.m);
        im.on = true;
        im.persist = persist;
        im.key = SETTINGS_KEY.to_string();
    }
    if persist {
        load(cx, &j);
        keep_persisting(cx, &j);
    }
    install_hooks();
}

pub fn enabled() -> bool {
    g(&process_jar().m).on
}

pub fn header_for(url: &str) -> String {
    process_jar().header_for(url)
}
pub fn set_from(url: &str, line: &str) {
    process_jar().set_from(url, line)
}
pub fn set(c: &Cookie) {
    process_jar().set(c)
}
pub fn all() -> Vec<Cookie> {
    process_jar().all()
}
pub fn count() -> usize {
    process_jar().count()
}
pub fn clear() {
    process_jar().clear()
}
pub fn clear_session() {
    process_jar().clear_session()
}
pub fn flush(cx: &mut Cx) -> bool {
    process_jar().flush(cx)
}

pub use psl::{is_public_suffix, public_suffix, registrable_domain};
