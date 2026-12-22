//! WebSocket (RFC 6455), for an rdil app (DIL's dil_net_ws.h / .cpp, dil_net_ws_frame.cpp,
//! dil_net_ws_stream.cpp, dil_net_ws_win32.cpp).
//!
//! ```ignore
//! let sock = ws::Socket::open(cx, "wss://echo.example.org/", ws::Options::default());
//! sock.on_message(cx, |cx, m| { /* m.data */ });
//! sock.send_text("hello");
//! ```
//!
//! open() returns at once; the connection is made on a thread of its own, and every
//! handler runs on the frame thread, at the top of the next frame, in order. Sending never
//! waits: a message is queued and a writer thread puts it on the wire.
//!
//! Under it: WinHTTP's own WebSocket on Windows (it answers pings itself; ping() is
//! refused there); rdil's own framing over an [`h1::Stream`] elsewhere (masking,
//! fragments, ping/pong, the close handshake, UTF-8 checked), tunnelled through a proxy
//! with CONNECT. Not here: permessage-deflate, a server.

use crate::backend::h1::{self, Connector, Proxy, Stream};
use crate::backend::Abort;
use crate::md::sha1;
use crate::{base64_encode, cookies, detail, Error, Headers, Request, Response, Tls, Url};
use rdil_core::post::Poster;
use rdil_core::PostHost;
use rdil_ui::Cx;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connecting,
    Open,
    Closing,
    Closed,
}

pub fn state_name(s: State) -> &'static str {
    match s {
        State::Connecting => "connecting",
        State::Open => "open",
        State::Closing => "closing",
        State::Closed => "closed",
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub headers: Headers,
    pub protocols: Vec<String>,
    pub origin: String,
    pub tls: Tls,
    pub proxy: String,
    pub proxy_user: String,
    pub proxy_password: String,
    pub connect_timeout_ms: i32,
    pub ping_interval_ms: i32,
    pub max_message: usize,
    pub use_cookies: bool,
    pub cookie_jar: Option<Arc<cookies::Jar>>,
}

impl Default for Options {
    fn default() -> Self {
        Options { headers: Headers::default(), protocols: Vec::new(), origin: String::new(), tls: Tls::default(), proxy: String::new(), proxy_user: String::new(), proxy_password: String::new(), connect_timeout_ms: 15000, ping_interval_ms: 0, max_message: 16 << 20, use_cookies: true, cookie_jar: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub binary: bool,
    /// UTF-8 text, or the bytes
    pub data: Vec<u8>,
}

impl Message {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.data).into_owned()
    }
}

pub const NORMAL: i32 = 1000;
pub const GOING_AWAY: i32 = 1001;
pub const PROTOCOL_ERROR: i32 = 1002;
pub const UNSUPPORTED: i32 = 1003;
pub const NO_STATUS: i32 = 1005;
pub const ABNORMAL: i32 = 1006;
pub const INVALID_PAYLOAD: i32 = 1007;
pub const POLICY_VIOLATION: i32 = 1008;
pub const TOO_BIG: i32 = 1009;
pub const INTERNAL_ERROR: i32 = 1011;

//-----------------------------------------------------------------------------
// Framing (dil_net_ws_frame.cpp)
//-----------------------------------------------------------------------------

pub mod frame {
    use super::*;

    pub const CONTINUATION: u8 = 0x0;
    pub const TEXT: u8 = 0x1;
    pub const BINARY: u8 = 0x2;
    pub const CLOSE: u8 = 0x8;
    pub const PING: u8 = 0x9;
    pub const PONG: u8 = 0xA;

    pub(crate) fn random_bytes(n: usize) -> Vec<u8> {
        static SEED: AtomicU64 = AtomicU64::new(0x2545_F491_4F6C_DD1D);
        let mut out = Vec::with_capacity(n);
        let mut x = SEED.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed) ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        while out.len() < n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            out.extend_from_slice(&x.to_le_bytes()[..(n - out.len()).min(8)]);
        }
        out
    }

    /// Sec-WebSocket-Accept for a key.
    pub fn accept_for(key: &str) -> String {
        base64_encode(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()))
    }

    /// UTF-8 as RFC 3629 has it (no surrogates, nothing overlong, nothing past U+10FFFF).
    pub fn valid_utf8(s: &[u8]) -> bool {
        std::str::from_utf8(s).is_ok()
    }

    /// At most `max` bytes, not cutting a character.
    pub fn utf8_prefix(s: &str, max: usize) -> &str {
        if s.len() <= max {
            return s;
        }
        let mut n = max;
        while n > 0 && !s.is_char_boundary(n) {
            n -= 1;
        }
        &s[..n]
    }

    pub fn valid_close_code(code: i32) -> bool {
        (1000..=1003).contains(&code) || (1007..=1014).contains(&code) || (3000..=4999).contains(&code)
    }

    /// A client's frame: always masked.
    pub fn encode(op: u8, payload: &[u8], fin: bool, mask: Option<[u8; 4]>) -> Vec<u8> {
        let mask = mask.unwrap_or_else(|| random_bytes(4).try_into().unwrap_or([0; 4]));
        let mut f = vec![(if fin { 0x80 } else { 0 }) | (op & 0x0f)];
        let n = payload.len() as u64;
        if n < 126 {
            f.push(0x80 | n as u8);
        } else if n <= 0xffff {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            f.push(0x80 | 127);
            f.extend_from_slice(&n.to_be_bytes());
        }
        f.extend_from_slice(&mask);
        f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
        f
    }

    pub struct Frame {
        pub fin: bool,
        pub op: u8,
        pub payload: Vec<u8>,
    }

    /// Frames out of the bytes that arrive.
    #[derive(Default)]
    pub struct FrameReader {
        buf: Vec<u8>,
        at: usize,
    }

    impl FrameReader {
        pub fn add(&mut self, data: &[u8]) {
            self.buf.extend_from_slice(data);
        }

        /// Ok(Some) a frame, Ok(None) more needed, Err((close code, why)) bad.
        pub fn next(&mut self, max_payload: usize) -> Result<Option<Frame>, (i32, String)> {
            if self.at > 64 * 1024 && self.at * 2 > self.buf.len() {
                self.buf.drain(..self.at);
                self.at = 0;
            }
            let avail = self.buf.len() - self.at;
            if avail < 2 {
                return Ok(None);
            }
            let p = &self.buf[self.at..];
            let fin = p[0] & 0x80 != 0;
            if p[0] & 0x70 != 0 {
                return Err((PROTOCOL_ERROR, "a frame with reserved bits set (no extension was agreed)".to_string()));
            }
            let op = p[0] & 0x0f;
            let masked = p[1] & 0x80 != 0;
            let mut len = (p[1] & 0x7f) as u64;
            let mut head = 2;
            if len == 126 {
                if avail < 4 {
                    return Ok(None);
                }
                len = u16::from_be_bytes([p[2], p[3]]) as u64;
                head = 4;
            } else if len == 127 {
                if avail < 10 {
                    return Ok(None);
                }
                len = u64::from_be_bytes(p[2..10].try_into().unwrap_or([0; 8]));
                head = 10;
            }
            if masked {
                return Err((PROTOCOL_ERROR, "the server masked a frame, which a server must not".to_string()));
            }
            let control = op & 0x08 != 0;
            if control && (len > 125 || !fin) {
                return Err((PROTOCOL_ERROR, "a control frame that is fragmented or longer than 125 bytes".to_string()));
            }
            if !matches!(op, CONTINUATION | TEXT | BINARY | CLOSE | PING | PONG) {
                return Err((PROTOCOL_ERROR, "an opcode no version of the protocol defines".to_string()));
            }
            if len > max_payload as u64 {
                return Err((TOO_BIG, format!("a frame of {len} bytes, over the limit")));
            }
            if avail < head || ((avail - head) as u64) < len {
                return Ok(None);
            }
            let payload = p[head..head + len as usize].to_vec();
            self.at += head + len as usize;
            if self.at == self.buf.len() {
                self.buf.clear();
                self.at = 0;
            }
            Ok(Some(Frame { fin, op, payload }))
        }
    }
}

//-----------------------------------------------------------------------------
// What a backend gives the core
//-----------------------------------------------------------------------------

/// Where the socket is going.
#[derive(Clone)]
pub(crate) struct Target {
    pub url: String,
    pub u: Url,
    pub secure: bool,
    pub cookie: String,
    pub options: Options,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InKind {
    Text,
    Binary,
    Close,
    Failed,
}

pub(crate) struct Incoming {
    pub kind: InKind,
    pub data: Vec<u8>,
    pub code: i32,
    pub reason: String,
    pub err: Error,
    pub why: String,
}

impl Default for Incoming {
    fn default() -> Self {
        Incoming { kind: InKind::Failed, data: Vec::new(), code: 0, reason: String::new(), err: Error::Io, why: String::new() }
    }
}

/// An open connection: the reader thread receives, the writer thread sends.
pub(crate) trait Conn: Send + Sync {
    fn send(&self, binary: bool, data: &[u8]) -> bool;
    /// False: unsupported here.
    fn ping(&self, payload: &[u8]) -> bool;
    fn close(&self, code: i32, reason: &str) -> bool;
    fn receive(&self, input: &mut Incoming);
    fn abort(&self);
    fn protocol(&self) -> String;
    fn headers(&self) -> Headers;
}

#[derive(Default)]
pub(crate) struct OpenError {
    pub err: Error,
    pub why: String,
    pub status: i32,
    pub headers: Headers,
}

/// Where a connecting backend registers what an abort closes.
#[derive(Default)]
pub(crate) struct AbortSlot {
    target: Mutex<Option<Abort>>,
    fired: AtomicBool,
}

impl AbortSlot {
    pub(crate) fn set(&self, a: Option<Abort>) {
        let mut g = lock(&self.target);
        *g = a;
        if self.fired.load(Ordering::Acquire) {
            if let Some(a) = g.as_ref() {
                a(); // too late to be let in: break it at once
            }
        }
    }
    fn fire(&self) {
        let g = lock(&self.target);
        self.fired.store(true, Ordering::Release);
        if let Some(a) = g.as_ref() {
            a();
        }
    }
}

fn has_token(list: &str, token: &str) -> bool {
    list.to_ascii_lowercase().split(',').any(|t| t.trim_matches(' ') == token)
}

//-----------------------------------------------------------------------------
// rdil's own framing over a stream (dil_net_ws_stream.cpp)
//-----------------------------------------------------------------------------

struct Recv {
    s: Box<dyn Stream>,
    frames: frame::FrameReader,
    assembling: bool,
    binary: bool,
    message: Vec<u8>,
}

struct StreamConn {
    write: Mutex<(Box<dyn Stream>, bool)>,
    recv: Mutex<Recv>,
    closer: Abort,
    max: usize,
    protocol: String,
    headers: Headers,
}

impl StreamConn {
    fn write_frame(&self, f: &[u8], even_after_close: bool) -> bool {
        let mut w = lock(&self.write);
        if w.1 && !even_after_close {
            return false;
        }
        w.0.write(f).is_ok()
    }

    fn fail_with(&self, input: &mut Incoming, code: i32, why: String) {
        self.close(code, "");
        input.kind = InKind::Failed;
        input.err = Error::Io;
        input.why = why;
        input.code = code;
    }
}

impl Conn for StreamConn {
    fn send(&self, binary: bool, data: &[u8]) -> bool {
        self.write_frame(&frame::encode(if binary { frame::BINARY } else { frame::TEXT }, data, true, None), false)
    }
    fn ping(&self, payload: &[u8]) -> bool {
        self.write_frame(&frame::encode(frame::PING, &payload[..payload.len().min(125)], true, None), false)
    }
    fn close(&self, code: i32, reason: &str) -> bool {
        {
            let mut w = lock(&self.write);
            if w.1 {
                return true;
            }
            w.1 = true;
        }
        let mut payload = Vec::new();
        if code > 0 {
            payload.extend_from_slice(&(code as u16).to_be_bytes());
            payload.extend_from_slice(frame::utf8_prefix(reason, 123).as_bytes());
        }
        self.write_frame(&frame::encode(frame::CLOSE, &payload, true, None), true)
    }
    fn abort(&self) {
        (self.closer)();
    }
    fn protocol(&self) -> String {
        self.protocol.clone()
    }
    fn headers(&self) -> Headers {
        self.headers.clone()
    }
    fn receive(&self, input: &mut Incoming) {
        let mut r = lock(&self.recv);
        loop {
            let f = match r.frames.next(self.max) {
                Err((code, why)) => {
                    drop(r);
                    return self.fail_with(input, code, why);
                }
                Ok(None) => {
                    let mut buf = vec![0u8; 16384];
                    match r.s.read(&mut buf) {
                        Ok(0) => {
                            input.kind = InKind::Failed;
                            input.err = Error::Io;
                            input.why = "the connection closed without a close frame".to_string();
                            return;
                        }
                        Ok(n) => {
                            r.frames.add(&buf[..n]);
                            continue;
                        }
                        Err((e, why)) => {
                            input.kind = InKind::Failed;
                            input.err = e;
                            input.why = if why.is_empty() { "the connection failed".to_string() } else { why };
                            return;
                        }
                    }
                }
                Ok(Some(f)) => f,
            };
            match f.op {
                frame::PING => {
                    self.write_frame(&frame::encode(frame::PONG, &f.payload, true, None), false);
                    continue;
                }
                frame::PONG => continue,
                frame::CLOSE => {
                    let mut c = NO_STATUS;
                    let mut reason = Vec::new();
                    if f.payload.len() == 1 {
                        drop(r);
                        return self.fail_with(input, PROTOCOL_ERROR, "a close frame one byte long".to_string());
                    }
                    if f.payload.len() >= 2 {
                        c = u16::from_be_bytes([f.payload[0], f.payload[1]]) as i32;
                        reason = f.payload[2..].to_vec();
                        if !frame::valid_close_code(c) {
                            drop(r);
                            return self.fail_with(input, PROTOCOL_ERROR, format!("a close frame with code {c}, which no close may carry"));
                        }
                        if !frame::valid_utf8(&reason) {
                            drop(r);
                            return self.fail_with(input, INVALID_PAYLOAD, "a close reason that is not UTF-8".to_string());
                        }
                    }
                    drop(r);
                    self.close(if c == NO_STATUS { 0 } else { c }, "");
                    input.kind = InKind::Close;
                    input.code = c;
                    input.reason = String::from_utf8_lossy(&reason).into_owned();
                    return;
                }
                frame::TEXT | frame::BINARY => {
                    if r.assembling {
                        drop(r);
                        return self.fail_with(input, PROTOCOL_ERROR, "a new message began before the last one ended".to_string());
                    }
                    r.assembling = true;
                    r.binary = f.op == frame::BINARY;
                    r.message = f.payload;
                }
                _ => {
                    if !r.assembling {
                        drop(r);
                        return self.fail_with(input, PROTOCOL_ERROR, "a continuation frame with no message to continue".to_string());
                    }
                    if r.message.len() + f.payload.len() > self.max {
                        drop(r);
                        return self.fail_with(input, TOO_BIG, "a message over the limit".to_string());
                    }
                    r.message.extend_from_slice(&f.payload);
                }
            }
            if !f.fin {
                continue;
            }
            r.assembling = false;
            let message = std::mem::take(&mut r.message);
            if !r.binary && !frame::valid_utf8(&message) {
                drop(r);
                return self.fail_with(input, INVALID_PAYLOAD, "a text message that is not UTF-8".to_string());
            }
            input.kind = if r.binary { InKind::Binary } else { InKind::Text };
            input.data = message;
            return;
        }
    }
}

/// Reads what remains of a stream before the stream itself: the bytes the handshake's
/// reader took past the head.
struct Prefixed {
    rest: Vec<u8>,
    at: usize,
    s: Box<dyn Stream>,
}

impl Stream for Prefixed {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, h1::Fail> {
        if self.at < self.rest.len() {
            let n = (self.rest.len() - self.at).min(buf.len());
            buf[..n].copy_from_slice(&self.rest[self.at..self.at + n]);
            self.at += n;
            return Ok(n);
        }
        self.s.read(buf)
    }
    fn write(&mut self, data: &[u8]) -> Result<(), h1::Fail> {
        self.s.write(data)
    }
    fn close(&mut self) {
        self.s.close()
    }
    fn closer(&self) -> Abort {
        self.s.closer()
    }
    fn try_clone(&self) -> Option<Box<dyn Stream>> {
        self.s.try_clone()
    }
}

fn random_key() -> String {
    base64_encode(&frame::random_bytes(16))
}

/// A connection over a stream the connector makes: the handshake, then rdil's framing.
pub(crate) fn open_over_stream(t: &Target, c: &mut dyn Connector, proxy: &Proxy, e: &mut OpenError, abort: &AbortSlot) -> Option<Box<dyn Conn>> {
    let o = &t.options;
    let port = if t.u.port != 0 { t.u.port } else if t.secure { 443 } else { 80 };
    struct Reg<'a>(&'a AbortSlot, Response);
    impl crate::backend::Transfer for Reg<'_> {
        fn out(&mut self) -> &mut Response {
            &mut self.1
        }
        fn length(&self) -> i64 {
            0
        }
        fn pull(&mut self, _: &mut [u8]) -> usize {
            0
        }
        fn push(&mut self, _: &[u8]) -> bool {
            true
        }
        fn sent(&mut self, _: i64, _: i64) {}
        fn received(&mut self, _: i64, _: i64) {}
        fn cancelled(&mut self) -> bool {
            false
        }
        fn answering(&mut self) {}
        fn abortable(&mut self, a: Option<Abort>) {
            self.0.set(a);
        }
        fn rewind(&mut self) -> bool {
            false
        }
    }
    let mut reg = Reg(abort, Response::new());
    let mut tunnel = Response::new();
    let s = match h1::open(&t.u.host, port, t.secure, &o.tls, proxy, &o.proxy_user, &o.proxy_password, o.connect_timeout_ms, 0, c, &mut tunnel, Some(&mut reg)) {
        Ok(s) => s,
        Err((err, why)) => {
            e.status = tunnel.status;
            e.headers = tunnel.headers;
            e.err = if tunnel.status == 407 { Error::None } else { err };
            e.why = why;
            return None;
        }
    };
    let mut s = s;
    abort.set(Some(s.closer()));
    let key = random_key();
    let mut target = if t.u.path.is_empty() { "/".to_string() } else { t.u.path.clone() };
    if !t.u.query.is_empty() {
        target.push('?');
        target.push_str(&t.u.query);
    }
    let default_port = t.u.port == 0 || t.u.port == if t.secure { 443 } else { 80 };
    let mut req = format!("GET {target} HTTP/1.1\r\nHost: {}{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n", t.u.host, if default_port { String::new() } else { format!(":{}", t.u.port) });
    if !o.origin.is_empty() {
        req.push_str(&format!("Origin: {}\r\n", o.origin));
    }
    if !o.protocols.is_empty() {
        req.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", o.protocols.join(", ")));
    }
    let mut cookie = o.headers.value("Cookie");
    if !t.cookie.is_empty() {
        cookie = if cookie.is_empty() { t.cookie.clone() } else { format!("{cookie}; {}", t.cookie) };
    }
    if !cookie.is_empty() {
        req.push_str(&format!("Cookie: {cookie}\r\n"));
    }
    for h in &o.headers {
        let n = h.name.to_ascii_lowercase();
        if matches!(n.as_str(), "host" | "upgrade" | "connection" | "cookie") || n.starts_with("sec-websocket-") {
            continue;
        }
        req.push_str(&format!("{}: {}\r\n", h.name, h.value));
    }
    if !o.headers.has("User-Agent") {
        req.push_str("User-Agent: DIL/1.0\r\n");
    }
    req.push_str("\r\n");
    if let Err((err, why)) = h1::send_all(&mut *s, req.as_bytes()) {
        e.err = err;
        e.why = if why.is_empty() { "the handshake could not be sent".to_string() } else { why };
        abort.set(None);
        return None;
    }
    let (status, text, h, rest) = {
        let mut rd = h1::Reader::new(&mut *s);
        match rd.head() {
            Ok((st, tx, h)) => (st, tx, h, rd.into_rest()),
            Err((err, why)) => {
                e.err = err;
                e.why = why;
                abort.set(None);
                return None;
            }
        }
    };
    e.status = status;
    e.headers = h.clone();
    abort.set(None);
    let fail = |e: &mut OpenError, why: String| {
        e.err = Error::Io;
        e.why = why;
        None
    };
    if status != 101 {
        return fail(e, format!("the server answered {status} {text} rather than switching to WebSocket"));
    }
    if !h.value("Upgrade").eq_ignore_ascii_case("websocket") || !has_token(&h.value("Connection"), "upgrade") {
        return fail(e, "the server's 101 did not upgrade to websocket".to_string());
    }
    if h.value("Sec-WebSocket-Accept") != frame::accept_for(&key) {
        return fail(e, "the server's Sec-WebSocket-Accept is wrong".to_string());
    }
    if !h.value("Sec-WebSocket-Extensions").is_empty() {
        return fail(e, "the server agreed an extension nobody asked for".to_string());
    }
    let chosen = h.value("Sec-WebSocket-Protocol");
    if !chosen.is_empty() && !o.protocols.iter().any(|p| *p == chosen) {
        return fail(e, format!("the server chose a subprotocol that was not offered: {chosen}"));
    }
    let Some(writer) = s.try_clone() else { return fail(e, "the connection cannot be shared between a reader and a writer".to_string()) };
    let closer = s.closer();
    let reader: Box<dyn Stream> = Box::new(Prefixed { rest, at: 0, s });
    Some(Box::new(StreamConn { write: Mutex::new((writer, false)), recv: Mutex::new(Recv { s: reader, frames: frame::FrameReader::default(), assembling: false, binary: false, message: Vec::new() }), closer, max: o.max_message, protocol: chosen, headers: h }))
}

//-----------------------------------------------------------------------------
// The platform's open
//-----------------------------------------------------------------------------

/// A test's (or a platform's) way to open, in place of the default.
pub(crate) type OpenFn = fn(t: &Target, e: &mut OpenError, abort: &AbortSlot) -> Option<Box<dyn Conn>>;

static OPEN: Mutex<Option<(OpenFn, bool)>> = Mutex::new(None);

/// Uses rdil's own framing over std's plain sockets (what the suites run against a local
/// server, and what a target with no other way does): (proxy from the options only).
pub fn use_plain_sockets() {
    *lock(&OPEN) = Some((open_plain, true));
}

fn open_plain(t: &Target, e: &mut OpenError, abort: &AbortSlot) -> Option<Box<dyn Conn>> {
    let proxy = if t.options.proxy.is_empty() {
        Proxy::default()
    } else {
        match h1::parse_proxy(&t.options.proxy) {
            Some(p) => p,
            None => {
                e.err = Error::BadUrl;
                e.why = format!("not a proxy address: {}", t.options.proxy);
                return None;
            }
        }
    };
    open_over_stream(t, &mut h1::TcpConnector, &proxy, e, abort)
}

fn platform_open() -> (OpenFn, bool) {
    if let Some(o) = *lock(&OPEN) {
        return o;
    }
    #[cfg(windows)]
    return (win32::open, false);
    #[cfg(target_os = "android")]
    return (crate::backend::socket_android::ws_open, true);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    return (crate::backend::curl::ws_open, true);
    #[cfg(target_os = "macos")]
    return (crate::backend::apple::ws_open, false);
    #[allow(unreachable_code)]
    (open_plain, true)
}

//-----------------------------------------------------------------------------
// The socket
//-----------------------------------------------------------------------------

static OPEN_COUNT: AtomicI32 = AtomicI32::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

enum OutKind {
    Text,
    Binary,
    Ping,
    Close,
}

struct Outgoing {
    kind: OutKind,
    data: Vec<u8>,
    code: i32,
}

struct Inner {
    state: State,
    protocol: String,
    status: i32,
    headers: Headers,
    close_code: i32,
    close_reason: String,
    queued_bytes: i64,
    conn: Option<Arc<dyn Conn>>,
    out: VecDeque<Outgoing>,
    close_asked: bool,
    close_sent: bool,
    close_by: Instant,
    open_by: Instant,
    reader_done: bool,
    counted: bool,
}

struct Impl {
    id: u64,
    url: String,
    target: Mutex<Target>,
    m: Mutex<Inner>,
    wake: Condvar,
    abort: AbortSlot,
    detached: AtomicBool,
    poster: Poster<Cx>,
}

impl Inner {
    fn closed_now(&mut self) {
        if self.state != State::Closed {
            self.state = State::Closed;
            if self.counted {
                self.counted = false;
                OPEN_COUNT.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

enum Event {
    Opened(String),
    Got(Message),
    Failed(Error, String),
    Closed(i32, String),
}

type OnOpen = Box<dyn FnMut(&mut Cx, &str)>;
type OnMessage = Box<dyn FnMut(&mut Cx, &Message)>;
type OnClose = Box<dyn FnMut(&mut Cx, i32, &str)>;
type OnError = Box<dyn FnMut(&mut Cx, Error, &str)>;

#[derive(Default)]
struct Handlers {
    on_open: Option<OnOpen>,
    on_message: Option<OnMessage>,
    on_close: Option<OnClose>,
    on_error: Option<OnError>,
}

/// The frame thread's side: each socket's handlers.
#[derive(Default)]
struct Frame {
    by_id: HashMap<u64, Handlers>,
}

fn post(s: &Arc<Impl>, e: Event) {
    let s2 = s.clone();
    s.poster.post(move |cx| deliver(cx, s2, e));
}

fn deliver(cx: &mut Cx, s: Arc<Impl>, e: Event) {
    if s.detached.load(Ordering::Acquire) {
        cx.module::<Frame>().by_id.remove(&s.id);
        return;
    }
    let Some(mut h) = cx.module::<Frame>().by_id.remove(&s.id) else { return };
    let closed = matches!(e, Event::Closed(..));
    match e {
        Event::Opened(p) => {
            if let Some(f) = h.on_open.as_mut() {
                f(cx, &p);
            }
        }
        Event::Got(m) => {
            if let Some(f) = h.on_message.as_mut() {
                f(cx, &m);
            }
        }
        Event::Failed(err, why) => {
            if let Some(f) = h.on_error.as_mut() {
                f(cx, err, &why);
            }
        }
        Event::Closed(code, reason) => {
            if let Some(f) = h.on_close.as_mut() {
                f(cx, code, &reason);
            }
        }
    }
    // a handler may have set another while it ran: that one wins
    let f = cx.module::<Frame>();
    let now = f.by_id.remove(&s.id);
    if !closed {
        let mut merged = h;
        if let Some(n) = now {
            merged.on_open = n.on_open.or(merged.on_open);
            merged.on_message = n.on_message.or(merged.on_message);
            merged.on_close = n.on_close.or(merged.on_close);
            merged.on_error = n.on_error.or(merged.on_error);
        }
        f.by_id.insert(s.id, merged);
    }
}

fn reader(s: Arc<Impl>) {
    let mut e = OpenError::default();
    let (open, _) = platform_open();
    let target = lock(&s.target).clone();
    let conn = open(&target, &mut e, &s.abort);
    let Some(conn) = conn else {
        let (by_app, code, reason) = {
            let mut g = lock(&s.m);
            g.status = e.status;
            g.headers = e.headers.clone();
            let by_app = g.close_asked;
            let code = if by_app { g.close_code } else { ABNORMAL };
            let reason = if by_app { g.close_reason.clone() } else { String::new() };
            g.closed_now();
            g.reader_done = true;
            (by_app, code, reason)
        };
        s.wake.notify_all();
        if !by_app {
            post(&s, Event::Failed(if e.status == 407 { Error::None } else { e.err }, e.why));
        }
        post(&s, Event::Closed(code, reason));
        return;
    };
    let conn: Arc<dyn Conn> = Arc::from(conn);
    if target.options.use_cookies {
        let http = format!("{}{}", if target.secure { "https" } else { "http" }, &target.url[if target.secure { 3 } else { 2 }..]);
        detail::store_cookies(&http, &conn.headers(), target.options.cookie_jar.as_ref());
    }
    {
        let mut g = lock(&s.m);
        g.conn = Some(conn.clone());
        g.protocol = conn.protocol();
        g.headers = conn.headers();
        g.status = 101;
        if g.state == State::Connecting {
            g.state = State::Open;
        }
    }
    s.wake.notify_all();
    post(&s, Event::Opened(conn.protocol()));
    loop {
        let mut input = Incoming::default();
        conn.receive(&mut input);
        if matches!(input.kind, InKind::Text | InKind::Binary) {
            post(&s, Event::Got(Message { binary: input.kind == InKind::Binary, data: input.data }));
            continue;
        }
        let (code, reason, report) = {
            let mut g = lock(&s.m);
            let (code, reason, report) = if input.kind == InKind::Close {
                (input.code, input.reason.clone(), false)
            } else {
                (if input.code != 0 { input.code } else { ABNORMAL }, String::new(), !(g.close_sent && s.abort.fired.load(Ordering::Acquire)))
            };
            g.close_code = code;
            g.close_reason = reason.clone();
            g.closed_now();
            g.reader_done = true;
            (code, reason, report)
        };
        s.wake.notify_all();
        if report {
            post(&s, Event::Failed(input.err, input.why));
        }
        post(&s, Event::Closed(code, reason));
        break;
    }
}

fn writer(s: Arc<Impl>) {
    let ping_ms = lock(&s.target).options.ping_interval_ms;
    let mut last_sent = Instant::now();
    let mut g = lock(&s.m);
    loop {
        if g.reader_done {
            break;
        }
        if g.state == State::Connecting && g.conn.is_none() && Instant::now() >= g.open_by {
            drop(g);
            s.abort.fire();
            g = lock(&s.m);
            g = s.wake.wait_timeout(g, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        if g.close_asked && g.conn.is_none() {
            drop(g);
            s.abort.fire();
            g = lock(&s.m);
            g = s.wake.wait_timeout(g, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        if g.close_sent && Instant::now() >= g.close_by {
            let c = g.conn.clone();
            s.abort.fired.store(true, Ordering::Release);
            drop(g);
            if let Some(c) = c {
                c.abort();
            }
            g = lock(&s.m);
            g = s.wake.wait_timeout(g, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        if g.conn.is_some() && !g.out.is_empty() && !g.close_sent {
            let o = g.out.pop_front().expect("checked");
            if !matches!(o.kind, OutKind::Close) {
                g.queued_bytes -= o.data.len() as i64;
            }
            let c = g.conn.clone().expect("checked");
            if matches!(o.kind, OutKind::Close) {
                g.close_sent = true;
                g.close_by = Instant::now() + Duration::from_secs(5);
                if g.state == State::Open {
                    g.state = State::Closing;
                }
            }
            drop(g);
            let ok = match o.kind {
                OutKind::Text => c.send(false, &o.data),
                OutKind::Binary => c.send(true, &o.data),
                OutKind::Ping => c.ping(&o.data),
                OutKind::Close => c.close(o.code, &String::from_utf8_lossy(&o.data)),
            };
            last_sent = Instant::now();
            if !ok && !matches!(o.kind, OutKind::Ping) {
                c.abort();
            }
            g = lock(&s.m);
            continue;
        }
        if ping_ms > 0 && g.state == State::Open && last_sent.elapsed() >= Duration::from_millis(ping_ms as u64) {
            if let Some(c) = g.conn.clone() {
                drop(g);
                c.ping(&[]);
                last_sent = Instant::now();
                g = lock(&s.m);
                continue;
            }
        }
        let mut until: Option<Instant> = None;
        let mut sooner = |t: Instant| until = Some(until.map_or(t, |u| u.min(t)));
        if g.state == State::Connecting && g.conn.is_none() {
            sooner(g.open_by);
        }
        if g.close_sent {
            sooner(g.close_by);
        }
        if ping_ms > 0 && g.conn.is_some() && g.state == State::Open {
            sooner(last_sent + Duration::from_millis(ping_ms as u64));
        }
        g = match until {
            Some(t) => s.wake.wait_timeout(g, t.saturating_duration_since(Instant::now())).unwrap_or_else(|e| e.into_inner()).0,
            None => s.wake.wait(g).unwrap_or_else(|e| e.into_inner()),
        };
    }
    g.conn = None;
}

fn queue(s: &Impl, o: Outgoing) -> bool {
    {
        let mut g = lock(&s.m);
        if g.close_asked || !matches!(g.state, State::Open | State::Connecting) {
            return false;
        }
        g.queued_bytes += o.data.len() as i64;
        g.out.push_back(o);
    }
    s.wake.notify_all();
    true
}

struct Owner {
    s: Arc<Impl>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        let s = &self.s;
        s.detached.store(true, Ordering::Release);
        {
            let mut g = lock(&s.m);
            if !g.close_asked && g.state != State::Closed {
                g.close_asked = true;
                g.close_code = GOING_AWAY;
                g.out.push_back(Outgoing { kind: OutKind::Close, data: Vec::new(), code: GOING_AWAY });
            }
        }
        s.wake.notify_all();
    }
}

/// A copyable handle; when the last copy goes the connection is closed (1001) and no
/// handler runs again.
#[derive(Clone, Default)]
pub struct Socket {
    o: Option<Arc<Owner>>,
}

impl std::fmt::Debug for Socket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Socket({})", state_name(self.state()))
    }
}

impl Socket {
    fn imp(&self) -> Option<&Arc<Impl>> {
        self.o.as_ref().map(|o| &o.s)
    }

    /// Starts connecting: ws:// or wss://. Frame thread.
    pub fn open(cx: &mut Cx, url: &str, options: Options) -> Socket {
        let mut u = Url::parse(url).unwrap_or_default();
        let ok = Url::parse(url).is_some() && (u.scheme == "ws" || u.scheme == "wss");
        let secure = u.scheme == "wss";
        let mut target_url = url.to_string();
        if ok && detail::escape_wire_url(&mut u) {
            target_url = u.str();
        }
        let now = Instant::now();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        cx.module::<Frame>().by_id.insert(id, Handlers::default());
        let s = Arc::new(Impl {
            id,
            url: url.to_string(),
            target: Mutex::new(Target { url: target_url, u: u.clone(), secure, cookie: String::new(), options: options.clone() }),
            m: Mutex::new(Inner { state: State::Connecting, protocol: String::new(), status: 0, headers: Headers::default(), close_code: ABNORMAL, close_reason: String::new(), queued_bytes: 0, conn: None, out: VecDeque::new(), close_asked: false, close_sent: false, close_by: now, open_by: now + Duration::from_millis(if options.connect_timeout_ms > 0 { options.connect_timeout_ms as u64 } else { 15000 }), reader_done: false, counted: true }),
            wake: Condvar::new(),
            abort: AbortSlot::default(),
            detached: AtomicBool::new(false),
            poster: cx.posted().poster(),
        });
        OPEN_COUNT.fetch_add(1, Ordering::SeqCst);
        let out = Socket { o: Some(Arc::new(Owner { s: s.clone() })) };
        let refuse = |err: Error, why: String| {
            {
                let mut g = lock(&s.m);
                g.closed_now();
                g.reader_done = true;
            }
            post(&s, Event::Failed(err, why));
            post(&s, Event::Closed(ABNORMAL, String::new()));
        };
        if !ok {
            refuse(Error::BadUrl, format!("not a ws:// or wss:// URL: {url}"));
            return out;
        }
        if !secure && !options.tls.allow_cleartext {
            refuse(Error::Unsupported, format!("plain ws:// is off; set tls.allow_cleartext for {}", u.host));
            return out;
        }
        for h in &options.headers {
            if !detail::header_fits(&h.name, &h.value) {
                refuse(Error::Unsupported, format!("the header \"{}\" has a line break or a character no header may carry", h.name.chars().take(60).collect::<String>()));
                return out;
            }
        }
        if !detail::header_fits("Origin", &options.origin) {
            refuse(Error::Unsupported, "the origin has a line break or a control character".to_string());
            return out;
        }
        for p in &options.protocols {
            if !detail::header_fits(p, "") {
                refuse(Error::Unsupported, format!("the subprotocol \"{}\" is not a token", p.chars().take(60).collect::<String>()));
                return out;
            }
        }
        {
            let mut probe = Request { proxy: options.proxy.clone(), proxy_user: options.proxy_user.clone(), proxy_password: options.proxy_password.clone(), ..Request::default() };
            detail::fill_proxy_credentials(&mut probe);
            let mut t = lock(&s.target);
            t.options.proxy = probe.proxy;
            t.options.proxy_user = probe.proxy_user;
            t.options.proxy_password = probe.proxy_password;
        }
        if options.use_cookies {
            let mut h = Headers::default();
            let http = format!("{}{}", if secure { "https" } else { "http" }, &url[if secure { 3 } else { 2 }..]);
            detail::apply_cookies(&http, &mut h, options.cookie_jar.as_ref());
            lock(&s.target).cookie = h.value("Cookie");
        }
        let (r, w) = (s.clone(), s.clone());
        let _ = std::thread::Builder::new().name("dilnet-ws-read".to_string()).spawn(move || reader(r));
        let _ = std::thread::Builder::new().name("dilnet-ws-write".to_string()).spawn(move || writer(w));
        out
    }

    pub fn valid(&self) -> bool {
        self.o.is_some()
    }

    fn handlers<'c>(&self, cx: &'c mut Cx) -> Option<&'c mut Handlers> {
        let id = self.imp()?.id;
        Some(cx.module::<Frame>().by_id.entry(id).or_default())
    }

    pub fn on_open(&self, cx: &mut Cx, f: impl FnMut(&mut Cx, &str) + 'static) {
        if let Some(h) = self.handlers(cx) {
            h.on_open = Some(Box::new(f));
        }
    }

    pub fn on_message(&self, cx: &mut Cx, f: impl FnMut(&mut Cx, &Message) + 'static) {
        if let Some(h) = self.handlers(cx) {
            h.on_message = Some(Box::new(f));
        }
    }

    pub fn on_close(&self, cx: &mut Cx, f: impl FnMut(&mut Cx, i32, &str) + 'static) {
        if let Some(h) = self.handlers(cx) {
            h.on_close = Some(Box::new(f));
        }
    }

    pub fn on_error(&self, cx: &mut Cx, f: impl FnMut(&mut Cx, Error, &str) + 'static) {
        if let Some(h) = self.handlers(cx) {
            h.on_error = Some(Box::new(f));
        }
    }

    pub fn send_text(&self, utf8: &str) -> bool {
        self.imp().is_some_and(|s| queue(s, Outgoing { kind: OutKind::Text, data: utf8.as_bytes().to_vec(), code: 0 }))
    }

    pub fn send_binary(&self, bytes: &[u8]) -> bool {
        self.imp().is_some_and(|s| queue(s, Outgoing { kind: OutKind::Binary, data: bytes.to_vec(), code: 0 }))
    }

    /// False where the platform keeps the connection alive itself (Windows).
    pub fn ping(&self, payload: &[u8]) -> bool {
        if !platform_open().1 {
            return false;
        }
        self.imp().is_some_and(|s| queue(s, Outgoing { kind: OutKind::Ping, data: payload[..payload.len().min(125)].to_vec(), code: 0 }))
    }

    /// The closing handshake (five seconds for the server's close). Idempotent.
    pub fn close(&self, code: i32, reason: &str) {
        let Some(s) = self.imp() else { return };
        {
            let mut g = lock(&s.m);
            if g.close_asked || g.state == State::Closed {
                return;
            }
            g.close_asked = true;
            g.close_code = code;
            g.close_reason = reason.to_string();
            g.out.push_back(Outgoing { kind: OutKind::Close, data: reason.as_bytes().to_vec(), code });
        }
        s.wake.notify_all();
    }

    pub fn state(&self) -> State {
        self.imp().map_or(State::Closed, |s| lock(&s.m).state)
    }
    pub fn url(&self) -> String {
        self.imp().map(|s| s.url.clone()).unwrap_or_default()
    }
    pub fn protocol(&self) -> String {
        self.imp().map(|s| lock(&s.m).protocol.clone()).unwrap_or_default()
    }
    pub fn handshake_status(&self) -> i32 {
        self.imp().map_or(0, |s| lock(&s.m).status)
    }
    pub fn handshake_headers(&self) -> Headers {
        self.imp().map(|s| lock(&s.m).headers.clone()).unwrap_or_default()
    }
    pub fn buffered(&self) -> i64 {
        self.imp().map_or(0, |s| lock(&s.m).queued_bytes)
    }
    pub fn close_code(&self) -> i32 {
        self.imp().map_or(0, |s| lock(&s.m).close_code)
    }
    pub fn close_reason(&self) -> String {
        self.imp().map(|s| lock(&s.m).close_reason.clone()).unwrap_or_default()
    }
}

/// Sockets not yet Closed, across the app.
pub fn open_count() -> i32 {
    OPEN_COUNT.load(Ordering::SeqCst)
}

//-----------------------------------------------------------------------------
// WinHTTP's WebSocket (dil_net_ws_win32.cpp)
//-----------------------------------------------------------------------------

#[cfg(windows)]
mod win32 {
    use super::*;
    use crate::backend::win32 as w;
    use rdil_sys::winhttp as wh;

    struct WinConn {
        ws: wh::WebSocket,
        abort: wh::WsAborter,
        max: usize,
        write: Mutex<bool>,
        protocol: String,
        headers: Headers,
    }

    impl Conn for WinConn {
        fn send(&self, binary: bool, data: &[u8]) -> bool {
            let sent_close = lock(&self.write);
            if *sent_close {
                return false;
            }
            self.ws.send(binary, data).is_ok()
        }
        fn ping(&self, _: &[u8]) -> bool {
            false
        }
        fn close(&self, code: i32, reason: &str) -> bool {
            let mut sent_close = lock(&self.write);
            if *sent_close {
                return true;
            }
            *sent_close = true;
            let r = frame::utf8_prefix(reason, 123);
            self.ws.shutdown(if code > 0 { code as u16 } else { 1000 }, r.as_bytes()).is_ok()
        }
        fn abort(&self) {
            self.abort.abort();
        }
        fn protocol(&self) -> String {
            self.protocol.clone()
        }
        fn headers(&self) -> Headers {
            self.headers.clone()
        }
        fn receive(&self, input: &mut Incoming) {
            let mut message = Vec::new();
            let mut buf = vec![0u8; 16384];
            loop {
                let (n, kind) = match self.ws.receive(&mut buf) {
                    Ok(x) => x,
                    Err(e) => {
                        input.kind = InKind::Failed;
                        input.err = w::classify(e);
                        input.why = w::message_for(e, "reading from the WebSocket");
                        return;
                    }
                };
                if kind == 4 {
                    let (status, reason) = self.ws.close_status().map_or((NO_STATUS as u16, Vec::new()), |(s, r)| (s, r));
                    self.close(if status as i32 == NO_STATUS { NORMAL } else { status as i32 }, "");
                    input.kind = InKind::Close;
                    input.code = if status != 0 { status as i32 } else { NO_STATUS };
                    input.reason = String::from_utf8_lossy(&reason).into_owned();
                    return;
                }
                message.extend_from_slice(&buf[..n]);
                if message.len() > self.max {
                    self.close(TOO_BIG, "");
                    input.kind = InKind::Failed;
                    input.err = Error::Io;
                    input.why = "a message over the limit".to_string();
                    input.code = TOO_BIG;
                    return;
                }
                if kind == 1 || kind == 3 {
                    continue;
                }
                input.kind = if kind == 0 { InKind::Binary } else { InKind::Text };
                input.data = message;
                return;
            }
        }
    }

    pub(super) fn open(t: &Target, e: &mut OpenError, abort: &AbortSlot) -> Option<Box<dyn Conn>> {
        let o = &t.options;
        let Some(sess) = wh::session(&o.proxy) else {
            e.err = Error::Internal;
            e.why = w::message_for(std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32, "WinHTTP would not start");
            return None;
        };
        let port = if t.u.port != 0 { t.u.port } else if t.secure { 443 } else { 80 };
        let mut target = if t.u.path.is_empty() { "/".to_string() } else { t.u.path.clone() };
        if !t.u.query.is_empty() {
            target.push('?');
            target.push_str(&t.u.query);
        }
        let req = match wh::Request::open(sess, &t.u.host, port as u16, "GET", &target, t.secure) {
            Ok(r) => r,
            Err(code) => {
                e.err = w::classify(code);
                e.why = w::message_for(code, "opening the handshake");
                return None;
            }
        };
        req.upgrade_to_websocket();
        req.no_redirects_or_cookies();
        req.all_timeouts(if o.connect_timeout_ms > 0 { o.connect_timeout_ms } else { 15000 });
        if o.ping_interval_ms > 0 {
            req.websocket_keepalive(o.ping_interval_ms as u32);
        }
        if !o.tls.ca_pem.is_empty() || !o.tls.verify {
            let mut relax = wh::SECURITY_FLAG_IGNORE_UNKNOWN_CA;
            if !o.tls.verify {
                relax |= wh::SECURITY_FLAG_IGNORE_CERT_CN_INVALID | wh::SECURITY_FLAG_IGNORE_CERT_DATE_INVALID | wh::SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;
            }
            req.security_flags(relax);
        }
        let probe = Request { tls: o.tls.clone(), ..Request::default() };
        if let Some((f, _)) = w::tls_check(&probe) {
            req.set_tls_check(f);
        }
        let mut h = "Sec-WebSocket-Version: 13\r\n".to_string();
        if !o.origin.is_empty() {
            h.push_str(&format!("Origin: {}\r\n", o.origin));
        }
        if !o.protocols.is_empty() {
            h.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", o.protocols.join(", ")));
        }
        let mut cookie = o.headers.value("Cookie");
        if !t.cookie.is_empty() {
            cookie = if cookie.is_empty() { t.cookie.clone() } else { format!("{cookie}; {}", t.cookie) };
        }
        if !cookie.is_empty() {
            h.push_str(&format!("Cookie: {cookie}\r\n"));
        }
        for x in &o.headers {
            if !Headers::same_name(&x.name, "Cookie") {
                h.push_str(&format!("{}: {}\r\n", x.name, x.value));
            }
        }
        let ab = req.aborter();
        abort.set(Some(Arc::new(move || ab.abort())));
        let give_up = |e: &mut OpenError, err: Error, why: String| {
            abort.set(None);
            e.err = err;
            e.why = why;
            None
        };
        let proxy_creds = !o.proxy_user.is_empty();
        let mut status;
        let mut round = 0;
        loop {
            req.tls_recheck();
            if let Err(code) = req.send(&h, 0) {
                if let Some(why) = req.tls_refused() {
                    return give_up(e, Error::Tls, why);
                }
                let err = w::classify(code);
                let why = if err == Error::Tls && req.secure_flags() != 0 { format!("the secure connection failed: {}", w::secure_text(req.secure_flags())) } else { w::message_for(code, "sending the handshake") };
                return give_up(e, err, why);
            }
            if let Err(why) = req.tls_check_now() {
                return give_up(e, Error::Tls, why);
            }
            if let Err(code) = req.receive() {
                return give_up(e, w::classify(code), w::message_for(code, "waiting for the handshake's answer"));
            }
            status = req.status_code();
            if status == 407 && proxy_creds && round < 3 {
                let scheme = req.auth_schemes().filter(|a| a.2 == wh::AUTH_TARGET_PROXY).map_or(0, |(s, _, _)| {
                    if s & wh::AUTH_SCHEME_NEGOTIATE != 0 {
                        wh::AUTH_SCHEME_NEGOTIATE
                    } else if s & wh::AUTH_SCHEME_NTLM != 0 {
                        wh::AUTH_SCHEME_NTLM
                    } else if s & wh::AUTH_SCHEME_DIGEST != 0 {
                        wh::AUTH_SCHEME_DIGEST
                    } else if s & wh::AUTH_SCHEME_BASIC != 0 {
                        wh::AUTH_SCHEME_BASIC
                    } else {
                        0
                    }
                });
                if scheme != 0 && req.set_proxy_credentials(scheme, Some((&o.proxy_user, &o.proxy_password))) {
                    round += 1;
                    continue;
                }
            }
            break;
        }
        let mut answer = Headers::default();
        w::parse_headers(&req.query_text(wh::QUERY_RAW_HEADERS_CRLF), &mut answer);
        e.status = status;
        e.headers = answer.clone();
        if status != 101 {
            let text = req.query_text(wh::QUERY_STATUS_TEXT);
            return give_up(e, if status == 407 { Error::None } else { Error::Io }, format!("the server answered {status} {text} rather than switching to WebSocket"));
        }
        let chosen = answer.value("Sec-WebSocket-Protocol");
        if !chosen.is_empty() && !o.protocols.iter().any(|p| *p == chosen) {
            return give_up(e, Error::Io, format!("the server chose a subprotocol that was not offered: {chosen}"));
        }
        let ws = match req.complete_upgrade() {
            Ok(ws) => ws,
            Err(code) => return give_up(e, w::classify(code), w::message_for(code, "completing the upgrade")),
        };
        abort.set(None);
        let ab = ws.aborter();
        Some(Box::new(WinConn { ws, abort: ab, max: o.max_message, write: Mutex::new(false), protocol: chosen, headers: answer }))
    }
}
