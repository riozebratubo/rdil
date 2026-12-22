//! Linux's backend (DIL's dil_net_curl.cpp): libcurl, loaded when the app first fetches
//! (rdil_sys::linux::curl), one easy handle per hop driven through a multi handle so a
//! cancel wakes it at once. HTTP/2 when the library has it; the system's CA bundle found
//! where the distributions keep it; a custom CA trusted alone (a file of its own and an
//! empty CA directory); pins checked by curl for SPKI pins, by h1 for whole-certificate
//! ones; proxies from the request, the environment (http_proxy, https_proxy, no_proxy,
//! all_proxy) or an app's provider (a desktop's settings). A request with proxy
//! credentials, or a whole-certificate pin, goes through h1 over this connector (std
//! sockets, TLS by a connect-only curl handle) as DIL's does.

use super::h1::{self, Connector, Fail, Proxy, Stream};
use super::{Abort, Backend, Transfer};
use crate::{Error, Method, Request, Response, Tls, Url};
use rdil_sys::linux::curl as c;
use std::sync::{Arc, Mutex, OnceLock};

pub const BACKEND: Backend = Backend {
    perform,
    log_enabled: super::env_log_enabled,
    log: super::stderr_log,
    reachability: crate::status::linux::reachability,
    watch_reachability: crate::status::linux::watch,
    unwatch_reachability: crate::status::linux::unwatch,
    reachability_foreground: |_| {},
};

const MISSING: &str = "libcurl is not installed (the libcurl4 package, or libcurl-gnutls); rdil loads it when it first fetches";

/// Whether libcurl could be loaded, and why not.
pub fn available() -> Result<(), String> {
    c::lib().map(|_| ()).ok_or_else(|| MISSING.to_string())
}

fn classify(code: i32) -> Error {
    match code {
        c::E_COULDNT_RESOLVE_HOST | c::E_COULDNT_RESOLVE_PROXY => Error::Resolve,
        c::E_COULDNT_CONNECT => Error::Connect,
        c::E_OPERATION_TIMEDOUT => Error::Timeout,
        c::E_SSL_CONNECT_ERROR | c::E_PEER_FAILED_VERIFICATION | c::E_SSL_ENGINE_NOTFOUND | c::E_SSL_ENGINE_SETFAILED | c::E_SSL_CERTPROBLEM | c::E_SSL_CIPHER | c::E_SSL_CACERT_BADFILE | c::E_SSL_SHUTDOWN_FAILED | c::E_SSL_CRL_BADFILE | c::E_SSL_ISSUER_ERROR | c::E_SSL_PINNEDPUBKEYNOTMATCH | c::E_SSL_INVALIDCERTSTATUS => Error::Tls,
        c::E_ABORTED_BY_CALLBACK => Error::Cancelled,
        c::E_UNSUPPORTED_PROTOCOL | c::E_URL_MALFORMAT => Error::BadUrl,
        c::E_OUT_OF_MEMORY => Error::Internal,
        _ => Error::Io,
    }
}

fn fail(out: &mut Response, e: Error, message: impl Into<String>) {
    out.error = e;
    out.message = message.into();
    out.status = 0;
    out.body.clear();
}

/// The leaf's pins from its PEM: ("sha256/<spki>", "cert-sha256/<der>").
fn pins_of_pem(pem: &str) -> Option<(String, String)> {
    let begin = pem.find("-----BEGIN")?;
    let start = begin + pem[begin..].find('\n')?;
    let end = begin + pem[begin..].find("-----END")?;
    let body: String = pem.get(start..end)?.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '+' || *c == '/' || *c == '=').collect();
    let der = crate::base64_decode(&body)?;
    let (spki, whole) = crate::md::pins_of(&der);
    (!spki.is_empty()).then_some((spki, whole))
}

/// The distribution's CA bundle (SSL_CERT_FILE / CURL_CA_BUNDLE first); "" leaves curl's own.
fn system_ca_bundle() -> &'static str {
    static B: OnceLock<String> = OnceLock::new();
    B.get_or_init(|| {
        let is_file = |p: &str| std::fs::metadata(p).is_ok_and(|m| m.is_file());
        for e in ["SSL_CERT_FILE", "CURL_CA_BUNDLE"] {
            if let Ok(v) = std::env::var(e) {
                if !v.is_empty() && is_file(&v) {
                    return v;
                }
            }
        }
        ["/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt", "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem", "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem"].into_iter().find(|k| is_file(k)).unwrap_or_default().to_string()
    })
}

/// A directory of this user's alone (0700): an empty CA directory, and where a request's
/// own CA file is written. "" when none could be made.
fn private_dir() -> &'static str {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        // /proc/self is the process's own uid's
        let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
        let base = std::env::var("XDG_RUNTIME_DIR").ok().filter(|v| !v.is_empty());
        let path = match base {
            Some(b) => format!("{b}/dil-no-ca"),
            None => format!("/tmp/dil-no-ca-{}", uid.unwrap_or(0)),
        };
        let _ = std::fs::DirBuilder::new().mode(0o700).create(&path);
        let ok = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && Some(m.uid()) == uid && m.permissions().mode() & 0o077 == 0);
        if ok { path } else { String::new() }
    })
}

/// A request's CA, written for it and removed with it.
struct CaFile(String);

impl CaFile {
    fn write(pem: &str) -> Option<CaFile> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = private_dir();
        if dir.is_empty() {
            return None;
        }
        let path = format!("{dir}/ca-{}-{}.pem", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).ok()?;
        f.write_all(pem.as_bytes()).ok()?;
        Some(CaFile(path))
    }
}

impl Drop for CaFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What TLS checks for these options; the CA file (if any) to keep until the hop is over.
fn tls_setup(tls: &Tls, certinfo: bool) -> (c::TlsSetup, Option<CaFile>) {
    let mut s = c::TlsSetup { verify: tls.verify, certinfo, ..Default::default() };
    let mut file = None;
    if tls.verify && !tls.ca_pem.is_empty() {
        file = CaFile::write(&tls.ca_pem);
        s.ca_file = file.as_ref().map_or_else(|| "/nonexistent/dil-ca-not-written".to_string(), |f| f.0.clone());
        s.ca_dir = private_dir().to_string();
    } else if tls.verify {
        s.bundle = system_ca_bundle().to_string();
    }
    (s, file)
}

fn matches_pins(tls: &Tls, spki: &str, whole: &str) -> bool {
    tls.pins.iter().any(|w| w == spki || w == whole)
}

// ---- proxies ----

/// An app's own answer for a URL's proxy (a desktop's settings), asked when the
/// environment names none.
pub type ProxyProvider = fn(url: &str) -> Option<String>;

static PROVIDER: Mutex<Option<ProxyProvider>> = Mutex::new(None);

pub fn set_proxy_provider(p: Option<ProxyProvider>) {
    *PROVIDER.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

fn host_in_no_proxy(host: &str, list: &str) -> bool {
    let h = host.to_ascii_lowercase();
    for e in list.split(',') {
        let mut e = e.trim().to_ascii_lowercase();
        if e.is_empty() {
            continue;
        }
        if e == "*" {
            return true;
        }
        if let Some(colon) = e.rfind(':') {
            if !e.contains(']') && e.find(':') == Some(colon) {
                e.truncate(colon);
            }
        }
        let e = e.trim_start_matches('*').trim_start_matches('.');
        if e.is_empty() {
            continue;
        }
        if h == e || (h.len() > e.len() && h.ends_with(e) && h.as_bytes()[h.len() - e.len() - 1] == b'.') {
            return true;
        }
    }
    false
}

fn env_either(lower: &str, upper: &str) -> Option<String> {
    std::env::var(lower).ok().filter(|v| !v.is_empty()).or_else(|| std::env::var(upper).ok().filter(|v| !v.is_empty()))
}

/// The proxy for a URL, as written: the environment's, or the provider's.
fn proxy_spec_for(url: &str) -> Option<String> {
    let u = Url::parse(url)?;
    if env_either("no_proxy", "NO_PROXY").is_some_and(|no| host_in_no_proxy(&u.host, &no)) {
        return None;
    }
    let v = if u.scheme == "https" || u.scheme == "wss" {
        env_either("https_proxy", "HTTPS_PROXY")
    } else {
        // HTTP_PROXY is not trusted in a CGI-like setting: curl ignores it too
        std::env::var("http_proxy").ok().filter(|v| !v.is_empty())
    };
    v.or_else(|| env_either("all_proxy", "ALL_PROXY")).or_else(|| PROVIDER.lock().unwrap_or_else(|e| e.into_inner()).and_then(|p| p(url)))
}

/// The proxy a URL goes through here, parsed.
pub fn proxy_for(url: &str) -> Option<Proxy> {
    proxy_spec_for(url).and_then(|s| h1::parse_proxy(&s))
}

// ---- the h1 connector: std sockets, TLS through a connect-only handle ----

struct TlsStream {
    conn: Arc<c::TlsConn>,
    read_ms: i32,
}

impl Stream for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Fail> {
        match self.conn.recv(buf, self.read_ms) {
            c::Io::Done(n) => Ok(n),
            c::Io::TimedOut => Err((Error::Timeout, "timed out waiting for the server".into())),
            c::Io::Closed => Err((Error::Io, "closed".into())),
            c::Io::Failed(w) => Err((Error::Io, w)),
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Fail> {
        match self.conn.send(data) {
            c::Io::Done(_) => Ok(()),
            c::Io::Closed => Err((Error::Io, "closed".into())),
            c::Io::TimedOut => Err((Error::Timeout, "timed out".into())),
            c::Io::Failed(w) => Err((Error::Io, w)),
        }
    }

    fn close(&mut self) {
        self.conn.close();
    }

    fn closer(&self) -> Abort {
        let conn = self.conn.clone();
        Arc::new(move || conn.close())
    }

    fn try_clone(&self) -> Option<Box<dyn Stream>> {
        Some(Box::new(TlsStream { conn: self.conn.clone(), read_ms: self.read_ms }))
    }
}

/// std's sockets, and TLS by libcurl over them.
pub struct CurlConnector;

impl Connector for CurlConnector {
    fn connect(&mut self, host: &str, port: i32, connect_timeout_ms: i32, read_timeout_ms: i32) -> Result<Box<dyn Stream>, Fail> {
        h1::TcpConnector.connect(host, port, connect_timeout_ms, read_timeout_ms)
    }

    fn secure(&mut self, plain: Box<dyn Stream>, host: &str, port: i32, tls: &Tls, read_timeout_ms: i32, out: &mut Response) -> Result<Box<dyn Stream>, Fail> {
        available().map_err(|w| (Error::Unsupported, w))?;
        let Some(tcp) = plain.as_any().and_then(|a| a.downcast_ref::<h1::Tcp>()) else { return Err((Error::Internal, "not a socket of this connector's".into())) };
        let dup = tcp.socket().try_clone().map_err(|e| (Error::Io, format!("the connection was already closed: {e}")))?;
        let _ = dup.set_read_timeout(None);
        drop(plain);
        let want_cert = !tls.pins.is_empty() || tls.report_peer_pin;
        let (setup, _ca) = tls_setup(tls, want_cert);
        let conn = c::TlsConn::start(std::os::fd::OwnedFd::from(dup), host, port, &setup).map_err(|(rc, w)| (classify(rc), w))?;
        if want_cert {
            match conn.leaf_pem().as_deref().and_then(pins_of_pem) {
                None if !tls.pins.is_empty() => return Err((Error::Tls, "the server's certificate could not be read".into())),
                None => {}
                Some((spki, whole)) => {
                    out.peer_pin = if spki.is_empty() { whole.clone() } else { spki.clone() };
                    out.peer_cert = whole.clone();
                    if !tls.pins.is_empty() && !matches_pins(tls, &spki, &whole) {
                        return Err((Error::Tls, format!("the server's certificate does not match any pin (it is {})", out.peer_pin)));
                    }
                }
            }
        }
        Ok(Box::new(TlsStream { conn: Arc::new(conn), read_ms: read_timeout_ms }))
    }
}

/// A WebSocket's connection (DIL's dil_net_ws_curl.cpp): rdil's framing over this
/// connector; the proxy is the options' or the environment's for the http(s) form.
pub(crate) fn ws_open(t: &crate::ws::Target, e: &mut crate::ws::OpenError, abort: &crate::ws::AbortSlot) -> Option<Box<dyn crate::ws::Conn>> {
    let proxy = if !t.options.proxy.is_empty() {
        match h1::parse_proxy(&t.options.proxy) {
            Some(p) => p,
            None => {
                e.err = Error::BadUrl;
                e.why = format!("not a proxy address: {}", t.options.proxy);
                return None;
            }
        }
    } else {
        let as_http = format!("{}{}", if t.secure { "https" } else { "http" }, &t.url[if t.secure { 3 } else { 2 }..]);
        proxy_for(&as_http).unwrap_or_default()
    };
    crate::ws::open_over_stream(t, &mut CurlConnector, &proxy, e, abort)
}

// ---- a hop ----

struct Xfer<'a> {
    r: &'a Request,
    t: &'a mut dyn Transfer,
    status: i32,
    status_text: String,
    headers: crate::Headers,
    head_done: bool,
    total_in: i64,
    got: i64,
    stopped: bool,
    sent: i64,
    own_body: bool,
    body_at: usize,
}

impl Xfer<'_> {
    fn begin_answer(&mut self) {
        if self.head_done {
            return;
        }
        self.head_done = true;
        self.total_in = super::content_length(&self.headers);
        self.t.answering();
        self.t.received(0, self.total_in);
    }
}

impl c::Hop for Xfer<'_> {
    fn header(&mut self, line: &[u8]) -> bool {
        let line = String::from_utf8_lossy(line);
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("HTTP/") {
            self.headers = crate::Headers::default();
            self.head_done = false;
            let mut parts = rest.splitn(3, ' ');
            let _ = parts.next();
            self.status = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            self.status_text = parts.next().unwrap_or("").trim().to_string();
            return true;
        }
        if line.is_empty() {
            if self.status >= 200 {
                self.begin_answer();
            }
            return true;
        }
        if let Some((n, v)) = line.split_once(':') {
            self.headers.add(n.trim(), v.trim());
        }
        true
    }

    fn write(&mut self, data: &[u8]) -> bool {
        self.begin_answer();
        if self.t.cancelled() {
            self.stopped = true;
            return false;
        }
        self.got += data.len() as i64;
        if !self.t.push(data) {
            self.stopped = true;
            return false;
        }
        self.t.received(self.got, self.total_in);
        true
    }

    fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
        if self.t.cancelled() {
            self.stopped = true;
            return None;
        }
        let n = if !self.own_body {
            let n = self.t.pull(buf);
            if n == 0 && self.t.cancelled() {
                self.stopped = true;
                return None;
            }
            n
        } else {
            let n = (self.r.body.len() - self.body_at).min(buf.len());
            buf[..n].copy_from_slice(&self.r.body[self.body_at..self.body_at + n]);
            self.body_at += n;
            n
        };
        if n > 0 {
            self.sent += n as i64;
            let length = self.t.length();
            self.t.sent(self.sent, length);
        }
        Some(n)
    }

    fn progress(&mut self) -> bool {
        if self.t.cancelled() {
            self.stopped = true;
            return false;
        }
        true
    }
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let Some(url) = Url::parse(&r.url).filter(|u| u.scheme == "http" || u.scheme == "https") else {
        return fail(t.out(), Error::BadUrl, format!("not an http or https URL: {}", r.url));
    };
    if c::lib().is_none() {
        return fail(t.out(), Error::Unsupported, MISSING);
    }
    let mut proxy_spec = String::new();
    let proxy = if !r.proxy.is_empty() {
        h1::parse_proxy(&r.proxy)
    } else {
        proxy_spec = proxy_spec_for(&r.url).unwrap_or_default();
        h1::parse_proxy(&proxy_spec)
    };
    let whole_cert_pin = r.tls.pins.iter().any(|p| p.starts_with("cert-sha256/"));
    if whole_cert_pin || (!r.proxy_user.is_empty() && proxy.is_some()) {
        if !r.proxy.is_empty() && proxy.is_none() {
            return fail(t.out(), Error::BadUrl, format!("not a proxy address: {}", r.proxy));
        }
        return h1::perform(r, t, &mut CurlConnector, &proxy.unwrap_or_default());
    }
    let Some(mut h) = c::Easy::new() else { return fail(t.out(), Error::Internal, "libcurl would not make a handle") };
    // the bytes in r.body; a file body (upload_from) or a source is pulled through t, as
    // the other backends do
    let own_body = r.body_source.is_none() && r.upload_from.is_empty();
    let length = t.length();
    let has_body = length != 0 || matches!(r.method, Method::Post | Method::Put | Method::Patch);
    let body_length = if own_body { r.body.len() as i64 } else { length };
    let chunked = has_body && body_length < 0;
    h.text(c::CURLOPT_URL, &r.url);
    h.long(c::CURLOPT_FOLLOWLOCATION, 0);
    h.long(c::CURLOPT_SUPPRESS_CONNECT_HEADERS, 1);
    h.text(c::CURLOPT_ACCEPT_ENCODING, "");
    h.text(c::CURLOPT_USERAGENT, "DIL/1.0");
    h.long(c::CURLOPT_HTTP_VERSION, if c::http2() { c::HTTP_VERSION_2TLS } else { c::HTTP_VERSION_1_1 });
    h.shared();
    match r.method {
        Method::Get if has_body => {
            h.text(c::CURLOPT_CUSTOMREQUEST, "GET");
        }
        Method::Get => {}
        Method::Head => {
            h.long(c::CURLOPT_NOBODY, 1);
        }
        m => {
            h.text(c::CURLOPT_CUSTOMREQUEST, m.name());
        }
    }
    let upload = has_body && r.method != Method::Head;
    if upload && body_length >= 0 {
        h.long(c::CURLOPT_INFILESIZE_LARGE, body_length);
    }
    let mut lines: Vec<String> = r.headers.iter().map(|e| if e.value.is_empty() { format!("{};", e.name) } else { format!("{}: {}", e.name, e.value) }).collect();
    if !r.headers.has("Expect") {
        lines.push("Expect:".into());
    }
    if chunked && !r.headers.has("Transfer-Encoding") {
        lines.push("Transfer-Encoding: chunked".into());
    }
    h.headers(&lines);
    if r.connect_timeout_ms > 0 {
        h.long(c::CURLOPT_CONNECTTIMEOUT_MS, r.connect_timeout_ms as i64);
    }
    if r.read_timeout_ms > 0 {
        h.long(c::CURLOPT_LOW_SPEED_LIMIT, 1);
        h.long(c::CURLOPT_LOW_SPEED_TIME, ((r.read_timeout_ms + 999) / 1000) as i64);
    }
    if !r.proxy.is_empty() {
        h.text(c::CURLOPT_PROXY, &r.proxy);
        if !r.proxy_user.is_empty() {
            h.text(c::CURLOPT_PROXYUSERNAME, &r.proxy_user);
            h.text(c::CURLOPT_PROXYPASSWORD, &r.proxy_password);
            h.long(c::CURLOPT_PROXYAUTH, c::AUTH_ANY);
        }
    } else if !proxy_spec.is_empty() {
        h.text(c::CURLOPT_PROXY, &proxy_spec);
    }
    let secure = url.scheme == "https";
    let want_cert = secure && (!r.tls.pins.is_empty() || r.tls.report_peer_pin);
    let mut _ca = None;
    if secure {
        let (setup, ca) = tls_setup(&r.tls, want_cert);
        _ca = ca;
        c::apply_tls(&mut h, &setup);
        let spki: Vec<String> = r.tls.pins.iter().filter_map(|p| p.strip_prefix("sha256/")).map(|b| format!("sha256//{b}")).collect();
        if !spki.is_empty() {
            h.text(c::CURLOPT_PINNEDPUBLICKEY, &spki.join(";"));
        }
        if !r.tls.pins.is_empty() || !r.tls.ca_pem.is_empty() || !r.tls.verify || r.tls.report_peer_pin {
            h.long(c::CURLOPT_FRESH_CONNECT, 1);
            h.long(c::CURLOPT_FORBID_REUSE, 1);
            h.long(c::CURLOPT_SSL_SESSIONID_CACHE, 0);
        }
    }
    let stopper = c::Stopper::default();
    {
        let s = stopper.clone();
        t.abortable(Some(Arc::new(move || s.stop())));
    }
    let mut x = Xfer { r, t, status: 0, status_text: String::new(), headers: Default::default(), head_done: false, total_in: -1, got: 0, stopped: false, sent: 0, own_body, body_at: 0 };
    let (res, aborted) = h.perform(&mut x, upload, &stopper);
    let Xfer { t, status: x_status, status_text, headers, head_done, stopped, .. } = x;
    t.abortable(None);
    let status = h.info_long(c::CURLINFO_RESPONSE_CODE) as i32;
    let (connect_code, proxy_auth) = if secure && (proxy.is_some() || !r.proxy.is_empty()) { (h.info_long(c::CURLINFO_HTTP_CONNECTCODE), h.info_long(c::CURLINFO_PROXYAUTH_AVAIL)) } else { (0, 0) };
    let cert = if want_cert { h.leaf_pem().as_deref().and_then(pins_of_pem) } else { None };
    let why_text = h.error_text(res);
    drop(h);
    let out = t.out();
    if let Some((spki, whole)) = &cert {
        out.peer_pin = if spki.is_empty() { whole.clone() } else { spki.clone() };
        out.peer_cert = whole.clone();
    }
    out.url = url.str();
    if aborted {
        return fail(out, Error::Cancelled, "cancelled");
    }
    let head_in = head_done || (status > 0 && x_status > 0);
    if stopped && matches!(res, c::E_OK | c::E_WRITE_ERROR | c::E_ABORTED_BY_CALLBACK | c::E_READ_ERROR | c::E_RECV_ERROR) {
        if head_in {
            out.status = x_status;
            out.status_text = status_text;
            out.headers = headers;
        }
        return;
    }
    if res != c::E_OK {
        if connect_code == 407 {
            out.status = 407;
            out.status_text = "Proxy Authentication Required".into();
            for (bit, name) in [(c::AUTH_NEGOTIATE, "Negotiate"), (c::AUTH_NTLM, "NTLM"), (c::AUTH_DIGEST, "Digest"), (c::AUTH_BASIC, "Basic")] {
                if proxy_auth & bit != 0 {
                    out.headers.add("Proxy-Authenticate", name);
                }
            }
            out.error = Error::None;
            out.message.clear();
            out.body.clear();
            return;
        }
        let e = classify(res);
        let why = if res == c::E_SSL_PINNEDPUBKEYNOTMATCH {
            format!("the server's certificate does not match any pin{}", if cert.is_some() { format!(" (it is {})", out.peer_pin) } else { String::new() })
        } else if e == Error::Tls {
            format!("the secure connection failed: {why_text}")
        } else {
            format!("{why_text} (curl {res})")
        };
        if head_in && !matches!(e, Error::Tls | Error::Resolve | Error::Connect) {
            out.status = x_status;
            out.status_text = status_text;
            out.headers = headers;
            out.error = e;
            out.message = format!("reading the answer: {why}");
            out.body.clear();
            return;
        }
        return fail(out, e, why);
    }
    out.status = if x_status > 0 { x_status } else { status };
    out.status_text = status_text;
    out.headers = headers;
    if out.status <= 0 {
        fail(out, Error::Io, "no status line came back");
    }
}
