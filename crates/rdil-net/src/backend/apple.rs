//! macOS's backend (DIL's dil_net_apple.mm): NSURLSession, through
//! rdil_sys::macos::urlsession. The hop's worker waits on the task's events (the head,
//! the body in pieces, what was sent, the end) and hands them to the core; a streamed body
//! is pulled here, between events, and fed to the session from a thread of its own.
//! Pins, a CA of the app's own, verification off and a pin to report are checked in the
//! trust challenge (a session of its own); a proxy gets a session of its own too.
//! Redirects are the core's. A proxy that asks for Basic on plain http is answered here
//! (NSURLSession does not for a proxy given per session), as DIL's does.

use super::{Backend, Transfer};
use crate::{base64_encode, Error, Method, Request, Response, Tls, Url};
use rdil_sys::macos::urlsession as us;

pub const BACKEND: Backend = Backend {
    perform,
    log_enabled: super::env_log_enabled,
    log: super::stderr_log,
    reachability: crate::status::apple::reachability,
    watch_reachability: crate::status::apple::watch,
    unwatch_reachability: crate::status::apple::unwatch,
    reachability_foreground: |_| {},
};

/// The certificates of a PEM, as DER.
pub(crate) fn pem_certs(pem: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(b) = pem[at..].find("-----BEGIN CERTIFICATE-----") {
        let body = at + b + 27;
        let Some(e) = pem[body..].find("-----END") else { break };
        let text: String = pem[body..body + e].chars().filter(|c| c.is_ascii_alphanumeric() || *c == '+' || *c == '/' || *c == '=').collect();
        if let Some(der) = crate::base64_decode(&text).filter(|d| !d.is_empty()) {
            out.push(der);
        }
        at = body + e + 5;
    }
    out
}

pub(crate) fn tls_is_special(tls: &Tls) -> bool {
    !tls.pins.is_empty() || !tls.ca_pem.is_empty() || !tls.verify || tls.report_peer_pin
}

/// The trust challenge's check for these options.
pub(crate) fn tls_check(tls: &Tls) -> us::TlsCheck {
    let pins = tls.pins.clone();
    us::TlsCheck {
        verify: tls.verify,
        anchors: pem_certs(&tls.ca_pem),
        leaf: Box::new(move |der: &[u8]| {
            if pins.is_empty() {
                return Ok(());
            }
            let (spki, whole) = crate::md::pins_of(der);
            if !der.is_empty() && pins.iter().any(|p| *p == spki || *p == whole) {
                return Ok(());
            }
            let it = if spki.is_empty() { whole } else { spki };
            Err(format!("the server's certificate does not match any pin{}", if der.is_empty() { String::new() } else { format!(" (it is {it})") }))
        }),
    }
}

fn reason_phrase(s: i32) -> &'static str {
    match s {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        418 => "I'm a teapot",
        422 => "Unprocessable Content",
        425 => "Too Early",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// An NSError as an Error and a sentence.
pub(crate) fn classify(domain: &str, code: i64, text: &str) -> (Error, String) {
    let why = text.to_string();
    if domain == "kCFErrorDomainCFNetwork" && matches!(code, 305 | 306 | 310) {
        return (Error::Connect, why);
    }
    if domain != "NSURLErrorDomain" {
        return (Error::Io, why);
    }
    let e = match code {
        -1000 | -1002 => Error::BadUrl,
        -1003 | -1006 => Error::Resolve,
        -1004 => Error::Connect,
        -1001 => Error::Timeout,
        -1009 | -1020 | -1018 => Error::Offline,
        -1200 | -1201 | -1202 | -1203 | -1204 | -1205 | -1206 => Error::Tls,
        -1022 => return (Error::Unsupported, "App Transport Security refused a plain http:// request: allow http in the app's manifest".into()),
        -999 => Error::Cancelled,
        _ => Error::Io,
    };
    (e, why)
}

fn fail(out: &mut Response, e: Error, message: impl Into<String>) {
    out.error = e;
    out.message = message.into();
    out.status = 0;
    out.body.clear();
}

/// "user:pass@host:port" / "http://host:port/" -> (host, port, login).
fn proxy_parts(spec: &str) -> Option<(String, i32, Option<(String, String)>)> {
    let mut s = spec.split_once("://").map_or(spec, |(_, r)| r).to_string();
    let mut login = None;
    if let Some(at) = s.rfind('@') {
        let cred = s[..at].to_string();
        s = s[at + 1..].to_string();
        let (u, p) = cred.split_once(':').unwrap_or((&cred, ""));
        login = Some((crate::percent_decode(u), crate::percent_decode(p)));
    }
    let s = s.trim_end_matches('/');
    let (host, port) = match s.rfind(':') {
        Some(c) if s.rfind(']').is_none_or(|b| c > b) => (s[..c].to_string(), s[c + 1..].parse().unwrap_or(0)),
        _ => (s.to_string(), 8080),
    };
    (!host.is_empty() && port > 0).then_some((host, port, login))
}

/// The hop's body, as the session's feeder takes it.
struct Source<'a>(&'a mut dyn Transfer);

impl us::Feed for Source<'_> {
    fn pull(&mut self, buf: &mut [u8]) -> usize {
        self.0.pull(buf)
    }
    fn rewind(&mut self) -> bool {
        self.0.rewind()
    }
}

fn perform_once(r: &Request, t: &mut dyn Transfer, swallow_407: bool) {
    let Some(url) = Url::parse(&r.url).filter(|u| u.scheme == "http" || u.scheme == "https") else {
        return fail(t.out(), Error::BadUrl, format!("not an http or https URL: {}", r.url));
    };
    let secure = url.scheme == "https";
    let proxy = if r.proxy.is_empty() {
        None
    } else {
        match proxy_parts(&r.proxy) {
            Some(p) => Some(p),
            None => return fail(t.out(), Error::BadUrl, format!("not a proxy address: {}", r.proxy)),
        }
    };
    let login = (!r.proxy_user.is_empty()).then(|| (r.proxy_user.clone(), r.proxy_password.clone())).or_else(|| proxy.as_ref().and_then(|p| p.2.clone()));
    let whole = !r.body.is_empty() && r.upload_from.is_empty() && r.body_source.is_none();
    let length = t.length();
    let streamed = !whole && length != 0;
    let body = if streamed {
        us::Body::Streamed(length)
    } else if whole && r.method != Method::Head {
        us::Body::Whole(r.body.clone())
    } else if matches!(r.method, Method::Post | Method::Put | Method::Patch) {
        us::Body::Whole(Vec::new())
    } else {
        us::Body::None
    };
    let tmo = if r.read_timeout_ms > 0 { r.read_timeout_ms } else { r.connect_timeout_ms };
    let spec = us::Spec {
        url: r.url.clone(),
        method: r.method.name().to_string(),
        headers: r.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect(),
        timeout: if tmo > 0 { tmo as f64 / 1000.0 } else { 0.0 },
        body,
        proxy: proxy.as_ref().map(|p| (p.0.clone(), p.1)),
        proxy_login: login,
        tls: (secure && tls_is_special(&r.tls)).then(|| tls_check(&r.tls)),
    };
    let task = match us::start(spec) {
        Ok(task) => task,
        Err(why) => return fail(t.out(), Error::BadUrl, why),
    };
    t.abortable(Some(task.canceller()));
    let (mut status, mut status_text, mut headers) = (0, String::new(), crate::Headers::default());
    let (mut total, mut got) = (-1i64, 0i64);
    let (mut head_in, mut stopped, mut aborted) = (false, false, false);
    let finish = loop {
        if streamed {
            task.feed(&mut Source(&mut *t));
        }
        let Some(e) = task.next(100) else {
            if t.cancelled() && !stopped {
                (aborted, stopped) = (true, true);
                task.cancel();
            }
            continue;
        };
        match e {
            us::Event::Head(s, h, expected) => {
                status = s;
                status_text = reason_phrase(s).to_string();
                headers = crate::Headers::default();
                for (n, v) in h {
                    headers.add(&n, &v);
                }
                total = expected;
                head_in = true;
                t.answering();
            }
            us::Event::Data(d) => {
                if stopped || (swallow_407 && status == 407) {
                    continue;
                }
                if !t.push(&d) {
                    stopped = true;
                    task.cancel();
                    continue;
                }
                got += d.len() as i64;
                t.received(got, total);
                if t.cancelled() && !stopped {
                    (aborted, stopped) = (true, true);
                    task.cancel();
                }
            }
            us::Event::Sent(a, b) => t.sent(a, b),
            us::Event::Done(e) => break e,
        }
    };
    t.abortable(None);
    task.stop();
    let trust = task.trust();
    drop(task);
    let out = t.out();
    if let Some((leaf, _)) = &trust {
        if !leaf.is_empty() {
            let (spki, whole) = crate::md::pins_of(leaf);
            out.peer_pin = if spki.is_empty() { whole.clone() } else { spki };
            out.peer_cert = whole;
        }
    }
    out.url = url.str();
    if aborted {
        return fail(out, Error::Cancelled, "cancelled");
    }
    if stopped {
        if head_in {
            (out.status, out.status_text, out.headers) = (status, status_text, headers);
        }
        return;
    }
    if let Some((domain, code, text)) = finish {
        if let Some((_, Err(why))) = trust {
            return fail(out, Error::Tls, why);
        }
        let (e, mut why) = classify(&domain, code, &text);
        if e == Error::Tls {
            why = format!("the secure connection failed: {why}");
        }
        if head_in && !matches!(e, Error::Tls | Error::Resolve | Error::Connect | Error::Unsupported) {
            (out.status, out.status_text, out.headers) = (status, status_text, headers);
            out.error = e;
            out.message = format!("reading the answer: {why}");
            out.body.clear();
            return;
        }
        return fail(out, e, why);
    }
    (out.status, out.status_text, out.headers) = (status, status_text, headers);
    if out.status <= 0 {
        fail(out, Error::Io, "no status line came back");
    }
}

/// Whether a Proxy-Authenticate value offers Basic (a scheme at the start of a challenge,
/// not a word inside a quoted value).
fn offers_basic(v: &str) -> bool {
    let b = v.as_bytes();
    let (mut quoted, mut at_start, mut i) = (false, true, 0);
    while i < b.len() {
        let ch = b[i];
        if quoted {
            if ch == b'\\' && i + 1 < b.len() {
                i += 1;
            } else if ch == b'"' {
                quoted = false;
            }
            i += 1;
            continue;
        }
        match ch {
            b'"' => {
                quoted = true;
                at_start = false;
                i += 1;
            }
            b',' => {
                at_start = true;
                i += 1;
            }
            b' ' | b'\t' => i += 1,
            _ => {
                let mut e = i;
                while e < b.len() && !matches!(b[e], b' ' | b'\t' | b',' | b'=' | b'"') {
                    e += 1;
                }
                if at_start && e - i == 5 && v[i..e].eq_ignore_ascii_case("Basic") && (e == b.len() || b[e] != b'=') {
                    return true;
                }
                at_start = false;
                i = e.max(i + 1);
            }
        }
    }
    false
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let may_answer = !r.proxy.is_empty() && !r.proxy_user.is_empty() && !r.headers.has("Proxy-Authorization") && r.url.starts_with("http://");
    perform_once(r, t, may_answer);
    let out = t.out();
    if !may_answer || out.error != Error::None || out.status != 407 {
        return;
    }
    let basic = out.headers.iter().any(|e| e.name.eq_ignore_ascii_case("Proxy-Authenticate") && offers_basic(&e.value));
    if !basic || (t.length() != 0 && !t.rewind()) {
        return;
    }
    let mut again = r.clone();
    again.headers.set("Proxy-Authorization", &format!("Basic {}", base64_encode(format!("{}:{}", r.proxy_user, r.proxy_password).as_bytes())));
    let out = t.out();
    out.status = 0;
    out.status_text.clear();
    out.headers = crate::Headers::default();
    out.body.clear();
    perform_once(&again, t, false);
}

// ---- WebSocket (DIL's dil_net_ws_apple.mm) ----

use crate::ws::{AbortSlot, Conn, InKind, Incoming, OpenError, Target};
use rdil_sys::macos::websocket as wsk;

struct AppleConn {
    task: wsk::WsTask,
}

impl Conn for AppleConn {
    fn send(&self, binary: bool, data: &[u8]) -> bool {
        self.task.send(binary, data)
    }
    fn ping(&self, _payload: &[u8]) -> bool {
        self.task.ping()
    }
    fn close(&self, code: i32, reason: &str) -> bool {
        self.task.close(code, reason);
        true
    }
    fn receive(&self, input: &mut Incoming) {
        match self.task.receive() {
            wsk::Received::Text(t) => {
                input.kind = InKind::Text;
                input.data = t.into_bytes();
            }
            wsk::Received::Binary(b) => {
                input.kind = InKind::Binary;
                input.data = b;
            }
            wsk::Received::Closed(code, reason) => {
                input.kind = InKind::Close;
                input.code = code;
                input.reason = reason;
            }
            wsk::Received::Failed(why) => {
                input.kind = InKind::Failed;
                input.err = Error::Io;
                input.why = why;
            }
        }
    }
    fn abort(&self) {
        self.task.abort();
    }
    fn protocol(&self) -> String {
        self.task.protocol.clone()
    }
    fn headers(&self) -> crate::Headers {
        let mut h = crate::Headers::default();
        for (n, v) in &self.task.headers {
            h.add(n, v);
        }
        h
    }
}

pub(crate) fn ws_open(t: &Target, e: &mut OpenError, abort: &AbortSlot) -> Option<Box<dyn Conn>> {
    let o = &t.options;
    let mut headers: Vec<(String, String)> = o.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
    if !t.cookie.is_empty() && !o.headers.has("Cookie") {
        headers.push(("Cookie".into(), t.cookie.clone()));
    }
    if !o.origin.is_empty() {
        headers.push(("Origin".into(), o.origin.clone()));
    }
    if !o.protocols.is_empty() {
        headers.push(("Sec-WebSocket-Protocol".into(), o.protocols.join(", ")));
    }
    let spec = wsk::OpenSpec {
        url: t.url.clone(),
        headers,
        timeout: if o.connect_timeout_ms > 0 { o.connect_timeout_ms as f64 / 1000.0 } else { 15.0 },
        max_message: o.max_message,
        tls: (t.secure && tls_is_special(&o.tls)).then(|| tls_check(&o.tls)),
    };
    let mut hand = |c: Option<std::sync::Arc<wsk::Canceller>>| abort.set(c.map(|c| std::sync::Arc::new(move || c.cancel()) as super::Abort));
    match wsk::open(spec, &mut hand) {
        Ok(task) => Some(Box::new(AppleConn { task })),
        Err(f) => {
            e.status = f.status;
            for (n, v) in f.headers {
                e.headers.add(&n, &v);
            }
            if let Some(why) = f.tls {
                e.err = Error::Tls;
                e.why = why;
            } else if let Some((domain, code, text)) = f.error {
                let (err, why) = classify(&domain, code as i64, &text);
                e.err = if err == Error::Unsupported { Error::Io } else { err };
                e.why = if err == Error::Cancelled { "cancelled".into() } else { why };
            } else {
                e.err = Error::Io;
                e.why = if e.status != 0 { format!("the server answered {} to the upgrade", e.status) } else { "the handshake failed".into() };
            }
            None
        }
    }
}
