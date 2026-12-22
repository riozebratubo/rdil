//! HTTP/1.1 over a byte stream (DIL's dil_net_h1.cpp): a request through a proxy that
//! wants to be answered, the CONNECT tunnel, and the reading of a response -- what
//! Android's HttpURLConnection cannot do for a proxy that asks for NTLM or Digest, and
//! what a WebSocket needs (the connection itself after the handshake).
//!
//! Small on purpose: one exchange per connection, no pipelining, no Accept-Encoding sent;
//! chunked, length-framed and close-framed bodies read. Portable: it knows only [`Stream`]
//! and [`Connector`]. [`TcpConnector`] is std's sockets (plain only); the phone's connector
//! adds TLS through SSLSocket.

use super::{Abort, Transfer};
use crate::proxyauth::ProxyAuth;
use crate::{Error, Headers, Method, Request, Response, Tls, Url};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

const BLOCK: usize = 16 * 1024;

/// A failure: what kind, and what was said.
pub type Fail = (Error, String);

/// A connection. `closer()` breaks a blocked read from another thread.
pub trait Stream: Send {
    /// Up to `buf.len()` bytes; Ok(0) at the end of the stream.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Fail>;
    fn write(&mut self, data: &[u8]) -> Result<(), Fail>;
    fn close(&mut self);
    fn closer(&self) -> Abort;
    /// A second handle to the same connection, usable from another thread at once (a
    /// WebSocket reads on one thread and writes on another).
    fn try_clone(&self) -> Option<Box<dyn Stream>>;
    /// The stream as itself, for a connector that made it (Android's secure() wraps its own
    /// socket). None unless the type says so.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// Makes connections: what a platform supplies.
pub trait Connector {
    /// A TCP connection, with a read timeout on it (0: none).
    fn connect(&mut self, host: &str, port: i32, connect_timeout_ms: i32, read_timeout_ms: i32) -> Result<Box<dyn Stream>, Fail>;
    /// TLS over `plain`; the server's pins into `out` when asked, a pin that does not
    /// match refused before anything is written.
    fn secure(&mut self, plain: Box<dyn Stream>, host: &str, port: i32, tls: &Tls, read_timeout_ms: i32, out: &mut Response) -> Result<Box<dyn Stream>, Fail>;
}

/// A proxy's address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proxy {
    pub host: String,
    pub port: i32,
}

impl Proxy {
    pub fn is_empty(&self) -> bool {
        self.host.is_empty()
    }
}

/// "host:port" / "http://host:port" -> the address.
pub fn parse_proxy(text: &str) -> Option<Proxy> {
    let mut rest = text.split_once("://").map_or(text, |(_, r)| r);
    if let Some(at) = rest.rfind('@') {
        rest = &rest[at + 1..];
    }
    if let Some(slash) = rest.find('/') {
        rest = &rest[..slash];
    }
    let colon = rest.rfind(':').filter(|&c| c > 0)?;
    let digits: String = rest[colon + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let port: i32 = digits.parse().unwrap_or(0);
    (port > 0 && port <= 65535).then(|| Proxy { host: rest[..colon].to_string(), port })
}

fn trimmed(s: &str) -> &str {
    s.trim_start_matches([' ', '\t']).trim_end_matches([' ', '\t', '\r'])
}

fn content_length_of(v: Option<&str>) -> i64 {
    let Some(v) = v else { return -1 };
    let (mut n, mut digits) = (0i64, false);
    for c in v.bytes() {
        if c == b' ' || c == b'\t' {
            continue;
        }
        if !c.is_ascii_digit() || n > (i64::MAX - 9) / 10 {
            return -1;
        }
        digits = true;
        n = n * 10 + (c - b'0') as i64;
    }
    if digits { n } else { -1 }
}

/// Writes all of it.
pub fn send_all(s: &mut dyn Stream, bytes: &[u8]) -> Result<(), Fail> {
    if bytes.is_empty() { Ok(()) } else { s.write(bytes) }
}

/// Reads what arrives: a response head, then a body however it is framed. Buffered.
pub struct Reader<'a> {
    s: &'a mut dyn Stream,
    buf: Vec<u8>,
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(s: &'a mut dyn Stream) -> Reader<'a> {
        Reader { s, buf: Vec::new(), at: 0 }
    }

    fn fill(&mut self) -> Result<(), Fail> {
        if self.at > 0 && self.at >= self.buf.len() {
            self.buf.clear();
            self.at = 0;
        }
        let mut tmp = vec![0u8; BLOCK];
        match self.s.read(&mut tmp)? {
            0 => Err((Error::Io, "the connection closed".to_string())),
            n => {
                self.buf.extend_from_slice(&tmp[..n]);
                Ok(())
            }
        }
    }

    fn line(&mut self) -> Result<String, Fail> {
        loop {
            if let Some(nl) = self.buf[self.at..].iter().position(|&c| c == b'\n') {
                let mut l = &self.buf[self.at..self.at + nl];
                if l.last() == Some(&b'\r') {
                    l = &l[..l.len() - 1];
                }
                let out = String::from_utf8_lossy(l).into_owned();
                self.at += nl + 1;
                return Ok(out);
            }
            if self.buf.len() - self.at > 64 * 1024 {
                return Err((Error::Io, "a header line longer than 64 KB".to_string()));
            }
            self.fill()?;
        }
    }

    /// The status line and headers; a 1xx other than 101 is skipped.
    pub fn head(&mut self) -> Result<(i32, String, Headers), Fail> {
        const MAX_HEAD: usize = 256 * 1024;
        const MAX_INTERIM: i32 = 32;
        let mut interim = 0;
        loop {
            if interim > MAX_INTERIM {
                return Err((Error::Io, format!("more than {MAX_INTERIM} interim (1xx) answers")));
            }
            interim += 1;
            let first = self.line()?;
            if !first.starts_with("HTTP/") {
                return Err((Error::Io, format!("not an HTTP answer: {}", first.chars().take(60).collect::<String>())));
            }
            let sp = first.find(' ');
            let status = sp.map_or(0, |sp| {
                let d: String = first[sp + 1..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
                d.parse().unwrap_or(0)
            });
            let text = sp.and_then(|sp| first[sp + 1..].find(' ').map(|s2| first[sp + 1 + s2 + 1..].to_string())).unwrap_or_default();
            let mut got: Vec<(String, String)> = Vec::new();
            let mut head_bytes = 0;
            loop {
                let l = self.line()?;
                if l.is_empty() {
                    break;
                }
                head_bytes += l.len() + 2;
                if head_bytes > MAX_HEAD {
                    return Err((Error::Io, "a head of headers longer than 256 KB".to_string()));
                }
                if l.starts_with([' ', '\t']) && !got.is_empty() {
                    let more = trimmed(&l).to_string();
                    let last = got.last_mut().expect("checked");
                    last.1.push(' ');
                    last.1.push_str(&more);
                    continue;
                }
                let Some(colon) = l.find(':') else { continue };
                got.push((trimmed(&l[..colon]).to_string(), trimmed(&l[colon + 1..]).to_string()));
            }
            let mut headers = Headers::default();
            for (n, v) in got {
                headers.add(&n, &v);
            }
            if (100..200).contains(&status) && status != 101 {
                continue;
            }
            if !(100..=999).contains(&status) {
                return Err((Error::Io, format!("a status line with no status: {}", first.chars().take(60).collect::<String>())));
            }
            return Ok((status, text, headers));
        }
    }

    /// Up to `buf.len()` bytes of what follows the head, raw: the buffered ones first.
    pub fn raw(&mut self, buf: &mut [u8]) -> Result<usize, Fail> {
        if self.at < self.buf.len() {
            let k = (self.buf.len() - self.at).min(buf.len());
            buf[..k].copy_from_slice(&self.buf[self.at..self.at + k]);
            self.at += k;
            return Ok(k);
        }
        self.s.read(buf)
    }

    /// What was read past the head and not handed out yet.
    pub fn into_rest(self) -> Vec<u8> {
        self.buf[self.at..].to_vec()
    }

    pub fn keeps_alive(h: &Headers) -> bool {
        let c = format!("{},{}", h.value("Connection"), h.value("Proxy-Connection")).to_ascii_lowercase();
        !c.contains("close")
    }

    /// The body of a response to `method`, through the transfer when there is one (to
    /// nowhere when there is not: a body drained).
    pub fn body(&mut self, method: &str, status: i32, headers: &Headers, mut t: Option<&mut dyn Transfer>) -> Result<(), Fail> {
        if method == "HEAD" || status == 204 || status == 304 || (method == "CONNECT" && status / 100 == 2) {
            return Ok(());
        }
        let mut got = 0i64;
        let chunked = headers.value("Transfer-Encoding").to_ascii_lowercase().contains("chunked");
        if chunked {
            loop {
                if t.as_deref_mut().is_some_and(|t| t.cancelled()) {
                    return Ok(());
                }
                let size_line = self.line()?;
                let hexd: String = size_line.trim_start().chars().take_while(|c| c.is_ascii_hexdigit()).collect();
                let Ok(size) = i64::from_str_radix(&hexd, 16) else { return Err((Error::Io, "a chunk of no size".to_string())) };
                if size == 0 {
                    while !self.line()?.is_empty() {}
                    return Ok(());
                }
                let mut left = size;
                while left > 0 {
                    if self.at >= self.buf.len() {
                        self.fill()?;
                    }
                    let k = ((self.buf.len() - self.at) as i64).min(left) as usize;
                    got += k as i64;
                    if let Some(t) = t.as_deref_mut() {
                        if !t.push(&self.buf[self.at..self.at + k]) {
                            return Ok(());
                        }
                        t.received(got, -1);
                    }
                    self.at += k;
                    left -= k as i64;
                }
                self.line()?;
            }
        }
        let length = content_length_of(headers.find("Content-Length"));
        let mut tmp = vec![0u8; BLOCK];
        loop {
            if length >= 0 && got >= length {
                return Ok(());
            }
            if t.as_deref_mut().is_some_and(|t| t.cancelled()) {
                return Ok(());
            }
            let mut want = BLOCK;
            if length >= 0 && want as i64 > length - got {
                want = (length - got) as usize;
            }
            let n = self.raw(&mut tmp[..want])?;
            if n == 0 {
                if length < 0 {
                    return Ok(());
                }
                return Err((Error::Io, format!("the connection closed {} bytes short", length - got)));
            }
            got += n as i64;
            if let Some(t) = t.as_deref_mut() {
                if !t.push(&tmp[..n]) {
                    return Ok(());
                }
                t.received(got, length);
            }
        }
    }
}

/// Drains a refused answer's body; whether the connection can carry the next try.
fn drain(rd: &mut Reader<'_>, method: &str, status: i32, h: &Headers) -> bool {
    if rd.body(method, status, h, None).is_err() {
        return false;
    }
    let bodiless = method == "HEAD" || status == 204 || status == 304;
    let framed = bodiless || h.value("Transfer-Encoding").to_ascii_lowercase().contains("chunked") || content_length_of(h.find("Content-Length")) >= 0;
    framed && Reader::keeps_alive(h)
}

/// Registers the stream's closer with the transfer while it is in use.
fn register(t: &mut Option<&mut dyn Transfer>, s: Option<&dyn Stream>) {
    if let Some(t) = t.as_deref_mut() {
        t.abortable(s.map(|s| s.closer()));
    }
}

/// Everything up to a request: a connection (through `proxy` with CONNECT, answering its
/// 407s), then TLS when `secure`. Err with `out.status` 407 when the proxy's 407 was the
/// failure.
#[allow(clippy::too_many_arguments)]
pub fn open(host: &str, port: i32, secure: bool, tls: &Tls, proxy: &Proxy, proxy_user: &str, proxy_password: &str, connect_timeout_ms: i32, read_timeout_ms: i32, c: &mut dyn Connector, out: &mut Response, mut t: Option<&mut dyn Transfer>) -> Result<Box<dyn Stream>, Fail> {
    let (where_, wport) = if proxy.is_empty() { (host, port) } else { (proxy.host.as_str(), proxy.port) };
    let mut s = c.connect(where_, wport, connect_timeout_ms, read_timeout_ms)?;
    register(&mut t, Some(&*s));
    let r = (|| {
        if !proxy.is_empty() {
            let mut auth = ProxyAuth::new(proxy_user, proxy_password);
            let target = format!("{host}:{port}");
            let mut answer = String::new();
            let mut round = 0;
            loop {
                let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Connection: keep-alive\r\n");
                if !answer.is_empty() {
                    req.push_str(&format!("Proxy-Authorization: {answer}\r\n"));
                }
                req.push_str("\r\n");
                send_all(&mut *s, req.as_bytes()).map_err(|(e, w)| (e, if w.is_empty() { "the proxy closed the connection".to_string() } else { w }))?;
                let mut rd = Reader::new(&mut *s);
                let (status, text, h) = rd.head().map_err(|(e, w)| (e, format!("the proxy said nothing sensible: {w}")))?;
                if status / 100 == 2 {
                    break;
                }
                if status == 407 {
                    answer = if round < 4 { auth.next(&h, "CONNECT", &target) } else { String::new() };
                    if answer.is_empty() {
                        out.status = 407;
                        out.status_text = text;
                        out.headers = h;
                        return Err((Error::None, "the proxy wants credentials it was not given, or refused them".to_string()));
                    }
                    let alive = drain(&mut rd, "CONNECT", status, &h);
                    if !alive {
                        if auth.connection_bound() && round > 0 {
                            return Err((Error::Connect, "the proxy closed the connection in the middle of NTLM".to_string()));
                        }
                        register(&mut t, None);
                        s = c.connect(where_, wport, connect_timeout_ms, read_timeout_ms)?;
                        register(&mut t, Some(&*s));
                    }
                    round += 1;
                    continue;
                }
                return Err((Error::Connect, format!("the proxy would not open a tunnel to {target}: {status} {text}")));
            }
        }
        Ok(())
    })();
    register(&mut t, None);
    r?;
    if secure {
        return c.secure(s, host, port, tls, read_timeout_ms, out);
    }
    Ok(s)
}

fn request_target(u: &Url, absolute: bool) -> String {
    let mut target = String::new();
    if absolute {
        target = format!("{}://{}", u.scheme, u.host);
        if u.port != 0 {
            target.push_str(&format!(":{}", u.port));
        }
    }
    target.push_str(if u.path.is_empty() { "/" } else { &u.path });
    if !u.query.is_empty() {
        target.push('?');
        target.push_str(&u.query);
    }
    target
}

fn request_head(r: &Request, u: &Url, absolute: bool, length: i64, proxy_answer: &str) -> String {
    let mut h = format!("{} {} HTTP/1.1\r\n", r.method.name(), request_target(u, absolute));
    h.push_str(&format!("Host: {}{}\r\n", u.host, if u.port != 0 { format!(":{}", u.port) } else { String::new() }));
    for e in &r.headers {
        let n = e.name.to_ascii_lowercase();
        if matches!(n.as_str(), "host" | "content-length" | "transfer-encoding" | "connection" | "proxy-connection" | "proxy-authorization" | "accept-encoding") {
            continue;
        }
        h.push_str(&format!("{}: {}\r\n", e.name, e.value));
    }
    if !r.headers.has("User-Agent") {
        h.push_str("User-Agent: DIL/1.0\r\n");
    }
    if !proxy_answer.is_empty() {
        h.push_str(&format!("Proxy-Authorization: {proxy_answer}\r\n"));
    }
    if absolute {
        h.push_str("Proxy-Connection: keep-alive\r\n");
    }
    let may_have_body = matches!(r.method, Method::Post | Method::Put | Method::Patch);
    if length > 0 || (length == 0 && may_have_body) {
        h.push_str(&format!("Content-Length: {length}\r\n"));
    } else if length < 0 {
        h.push_str("Transfer-Encoding: chunked\r\n");
    }
    h.push_str("\r\n");
    h
}

fn send_body(s: &mut dyn Stream, t: &mut dyn Transfer, length: i64) -> Result<(), Fail> {
    if length == 0 {
        return Ok(());
    }
    let mut buf = vec![0u8; BLOCK];
    let mut sent = 0i64;
    loop {
        if t.cancelled() {
            return Err((Error::Cancelled, String::new()));
        }
        let n = t.pull(&mut buf);
        if n == 0 {
            if t.cancelled() {
                return Err((Error::Cancelled, String::new()));
            }
            break;
        }
        if length < 0 {
            send_all(s, format!("{n:x}\r\n").as_bytes())?;
            s.write(&buf[..n])?;
            send_all(s, b"\r\n")?;
        } else {
            s.write(&buf[..n])?;
        }
        sent += n as i64;
        t.sent(sent, length);
    }
    if length < 0 { send_all(s, b"0\r\n\r\n") } else { Ok(()) }
}

fn fail(t: &mut dyn Transfer, e: Error, why: String) {
    let out = t.out();
    out.error = e;
    out.message = why;
    out.status = 0;
    out.status_text.clear();
    out.body.clear();
}

/// One hop through `proxy` (or straight to the server when it is empty): CONNECT for
/// https, the absolute form for http, answering the proxy's 407s.
pub fn perform(r: &Request, t: &mut dyn Transfer, c: &mut dyn Connector, proxy: &Proxy) {
    let Some(u) = Url::parse(&r.url) else { return fail(t, Error::BadUrl, format!("not a URL: {}", r.url)) };
    let secure = u.secure();
    let port = u.effective_port();
    let mut s: Option<Box<dyn Stream>> = None;
    let mut answer = String::new();
    let mut auth = ProxyAuth::new(&r.proxy_user, &r.proxy_password);
    let mut round = 0;
    loop {
        if s.is_none() {
            if secure {
                let mut tunnel = Response::new();
                match open(&u.host, port, true, &r.tls, proxy, &r.proxy_user, &r.proxy_password, r.connect_timeout_ms, r.read_timeout_ms, c, &mut tunnel, Some(&mut *t)) {
                    Ok(st) => s = Some(st),
                    Err((e, why)) => {
                        if tunnel.status == 407 {
                            let out = t.out();
                            out.status = 407;
                            out.status_text = tunnel.status_text;
                            out.headers = tunnel.headers;
                            t.answering();
                            return;
                        }
                        return fail(t, e, why);
                    }
                }
                t.out().peer_pin = tunnel.peer_pin;
                t.out().peer_cert = tunnel.peer_cert;
            } else {
                let r2 = if proxy.is_empty() { c.connect(&u.host, port, r.connect_timeout_ms, r.read_timeout_ms) } else { c.connect(&proxy.host, proxy.port, r.connect_timeout_ms, r.read_timeout_ms) };
                match r2 {
                    Ok(st) => s = Some(st),
                    Err((e, why)) => return fail(t, e, why),
                }
            }
            t.abortable(s.as_ref().map(|s| s.closer()));
        }
        if t.cancelled() {
            t.abortable(None);
            return;
        }
        let stream = s.as_mut().expect("made above");
        let absolute = !secure && !proxy.is_empty();
        let length = t.length();
        let head = request_head(r, &u, absolute, length, if absolute { &answer } else { "" });
        if let Err((e, why)) = send_all(&mut **stream, head.as_bytes()).and_then(|_| send_body(&mut **stream, t, length)) {
            t.abortable(None);
            if t.cancelled() {
                return;
            }
            return fail(t, if e == Error::None { Error::Io } else { e }, if why.is_empty() { "the request could not be sent".to_string() } else { why });
        }
        let mut rd = Reader::new(&mut **stream);
        let (status, text, h) = match rd.head() {
            Ok(x) => x,
            Err((e, why)) => {
                drop(rd);
                t.abortable(None);
                if t.cancelled() {
                    return;
                }
                return fail(t, e, why);
            }
        };
        if absolute && status == 407 && round < 4 {
            let next = auth.next(&h, r.method.name(), &request_target(&u, absolute));
            if !next.is_empty() && t.rewind() {
                answer = next;
                let alive = drain(&mut rd, r.method.name(), status, &h);
                drop(rd);
                if !alive {
                    if auth.connection_bound() && round > 0 {
                        t.abortable(None);
                        return fail(t, Error::Connect, "the proxy closed the connection in the middle of NTLM".to_string());
                    }
                    t.abortable(None);
                    s = None;
                }
                round += 1;
                continue;
            }
        }
        {
            let out = t.out();
            out.status = status;
            out.status_text = text;
            out.headers = h.clone();
            if out.url.is_empty() {
                out.url = r.url.clone();
            }
        }
        t.answering();
        let total = content_length_of(h.find("Content-Length"));
        t.received(0, total);
        if let Err((e, why)) = rd.body(r.method.name(), status, &h, Some(&mut *t)) {
            if !t.cancelled() {
                let out = t.out();
                out.error = e;
                out.message = why;
                out.body.clear();
            }
        }
        t.abortable(None);
        stream.close();
        return;
    }
}

//-----------------------------------------------------------------------------
// std's sockets
//-----------------------------------------------------------------------------

/// A plain TCP stream. A read waits in short slices and looks at the abort flag between
/// them: on Windows a socket shut down from another thread does not wake a blocked recv.
pub struct Tcp {
    s: TcpStream,
    aborted: Arc<std::sync::atomic::AtomicBool>,
    /// the longest silence a read may wait out (None: no limit)
    read_timeout: Option<Duration>,
}

const SLICE: Duration = Duration::from_millis(50);

fn io_fail(e: std::io::Error) -> Fail {
    use std::io::ErrorKind as K;
    let kind = match e.kind() {
        K::TimedOut | K::WouldBlock => Error::Timeout,
        K::ConnectionRefused => Error::Connect,
        _ => Error::Io,
    };
    (kind, e.to_string())
}

impl Tcp {
    pub fn new(s: TcpStream, read_timeout: Option<Duration>) -> Tcp {
        let _ = s.set_read_timeout(Some(SLICE));
        Tcp { s, aborted: Arc::new(std::sync::atomic::AtomicBool::new(false)), read_timeout }
    }

    /// The socket (a connector that layers TLS over it takes a duplicate).
    pub fn socket(&self) -> &TcpStream {
        &self.s
    }
}

impl Stream for Tcp {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Fail> {
        use std::sync::atomic::Ordering;
        let start = std::time::Instant::now();
        loop {
            if self.aborted.load(Ordering::Acquire) {
                return Err((Error::Io, "the connection was closed".to_string()));
            }
            match self.s.read(buf) {
                Ok(n) => return Ok(n),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    if self.read_timeout.is_some_and(|t| start.elapsed() >= t) {
                        return Err((Error::Timeout, "the read timed out".to_string()));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_fail(e)),
            }
        }
    }
    fn write(&mut self, data: &[u8]) -> Result<(), Fail> {
        if self.aborted.load(std::sync::atomic::Ordering::Acquire) {
            return Err((Error::Io, "the connection was closed".to_string()));
        }
        self.s.write_all(data).map_err(io_fail)
    }
    fn close(&mut self) {
        self.aborted.store(true, std::sync::atomic::Ordering::Release);
        let _ = self.s.shutdown(Shutdown::Both);
    }
    fn try_clone(&self) -> Option<Box<dyn Stream>> {
        self.s.try_clone().ok().map(|s| Box::new(Tcp { s, aborted: self.aborted.clone(), read_timeout: self.read_timeout }) as Box<dyn Stream>)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn closer(&self) -> Abort {
        let flag = self.aborted.clone();
        let s = self.s.try_clone().ok();
        Arc::new(move || {
            flag.store(true, std::sync::atomic::Ordering::Release);
            if let Some(s) = &s {
                let _ = s.shutdown(Shutdown::Both);
            }
        })
    }
}

/// std's sockets, plain only (TLS is the platform's connector's).
#[derive(Default)]
pub struct TcpConnector;

impl Connector for TcpConnector {
    fn connect(&mut self, host: &str, port: i32, connect_timeout_ms: i32, read_timeout_ms: i32) -> Result<Box<dyn Stream>, Fail> {
        let h = host.trim_start_matches('[').trim_end_matches(']');
        let addrs: Vec<_> = (h, port as u16).to_socket_addrs().map_err(|e| (Error::Resolve, format!("{host} does not resolve: {e}")))?.collect();
        let mut last = (Error::Resolve, format!("{host} does not resolve"));
        for a in addrs {
            let r = if connect_timeout_ms > 0 { TcpStream::connect_timeout(&a, Duration::from_millis(connect_timeout_ms as u64)) } else { TcpStream::connect(a) };
            match r {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return Ok(Box::new(Tcp::new(s, (read_timeout_ms > 0).then(|| Duration::from_millis(read_timeout_ms as u64)))));
                }
                Err(e) => {
                    let (k, w) = io_fail(e);
                    last = (if k == Error::Io { Error::Connect } else { k }, w);
                }
            }
        }
        Err(last)
    }

    fn secure(&mut self, _plain: Box<dyn Stream>, _host: &str, _port: i32, _tls: &Tls, _read_timeout_ms: i32, _out: &mut Response) -> Result<Box<dyn Stream>, Fail> {
        Err((Error::Unsupported, "no TLS over a plain socket here".to_string()))
    }
}
