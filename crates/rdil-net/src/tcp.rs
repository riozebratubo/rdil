//! Asynchronous TCP (DIL's dil_net_tcp.h / .cpp): a client socket and a listening server,
//! each with a thread of its own and events on the frame thread, in order.
//!
//! send() never blocks: what the kernel will not take yet is kept and written by the
//! socket's thread, and on_drained says when it is all out.

use rdil_core::post::Poster;
use rdil_core::PostHost;
use rdil_sys::sockets as so;
use rdil_ui::Cx;
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(windows)]
fn raw(s: &TcpStream) -> so::Raw {
    use std::os::windows::io::AsRawSocket;
    s.as_raw_socket()
}
#[cfg(unix)]
fn raw(s: &TcpStream) -> so::Raw {
    use std::os::fd::AsRawFd;
    s.as_raw_fd() as so::Raw
}
#[cfg(windows)]
fn raw_l(s: &TcpListener) -> so::Raw {
    use std::os::windows::io::AsRawSocket;
    s.as_raw_socket()
}
#[cfg(unix)]
fn raw_l(s: &TcpListener) -> so::Raw {
    use std::os::fd::AsRawFd;
    s.as_raw_fd() as so::Raw
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub connect_timeout_ms: i32,
    pub no_delay: bool,
    pub keep_alive: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { connect_timeout_ms: 4000, no_delay: true, keep_alive: true }
    }
}

/// What a socket says, on the frame thread.
#[derive(Default)]
pub struct Events {
    pub on_connected: Option<Box<dyn FnMut(&mut Cx)>>,
    pub on_data: Option<Box<dyn FnMut(&mut Cx, &[u8])>>,
    /// why; "" for the peer closing cleanly
    pub on_closed: Option<Box<dyn FnMut(&mut Cx, &str)>>,
    pub on_drained: Option<Box<dyn FnMut(&mut Cx)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    Closed,
}

enum Ev {
    Connected,
    Data(Vec<u8>),
    Closed(String),
    Drained,
}

struct Out {
    pending: Vec<u8>,
    sent: usize,
}

/// One connection.
pub struct Socket {
    id: u64,
    stream: Mutex<Option<TcpStream>>,
    stop: AtomicBool,
    connected: AtomicBool,
    want_drained: AtomicBool,
    shown: AtomicU8,
    peer: Mutex<String>,
    out: Mutex<Out>,
    poster: Poster<Cx>,
}

#[derive(Default)]
struct Frame {
    handlers: HashMap<u64, Events>,
    accept: HashMap<u64, Box<dyn FnMut(&mut Cx, Arc<Socket>)>>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);

fn error_text(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => "connection refused".to_string(),
        ErrorKind::TimedOut => "timed out".to_string(),
        ErrorKind::ConnectionReset => "connection reset".to_string(),
        _ => e.to_string(),
    }
}

impl Socket {
    fn new(cx: &mut Cx) -> Arc<Socket> {
        Arc::new(Socket { id: NEXT.fetch_add(1, Ordering::Relaxed), stream: Mutex::new(None), stop: AtomicBool::new(false), connected: AtomicBool::new(false), want_drained: AtomicBool::new(false), shown: AtomicU8::new(0), peer: Mutex::new(String::new()), out: Mutex::new(Out { pending: Vec::new(), sent: 0 }), poster: cx.posted().poster() })
    }

    fn post(self: &Arc<Self>, e: Ev) {
        let s = self.clone();
        self.poster.post(move |cx| deliver(cx, s, e));
    }

    /// Connects on a thread of its own; `events` arrive on the frame thread.
    pub fn connect(cx: &mut Cx, host: &str, port: i32, options: Options, events: Events) -> Arc<Socket> {
        let s = Socket::new(cx);
        cx.module::<Frame>().handlers.insert(s.id, events);
        let (t, host) = (s.clone(), host.to_string());
        let _ = std::thread::Builder::new().name("dilnet-tcp".to_string()).spawn(move || {
            let why = t.connect_now(&host, port, &options);
            if t.stop.load(Ordering::Acquire) {
                return;
            }
            if let Some(why) = why {
                t.post(Ev::Closed(why));
                return;
            }
            t.connected.store(true, Ordering::Release);
            t.post(Ev::Connected);
            t.run();
        });
        s
    }

    fn connect_now(&self, host: &str, port: i32, o: &Options) -> Option<String> {
        let started = Instant::now();
        let addrs: Vec<SocketAddr> = match (host, port as u16).to_socket_addrs() {
            Ok(a) => a.collect(),
            Err(_) => return Some(format!("cannot resolve {host}")),
        };
        if addrs.is_empty() {
            return Some(format!("cannot resolve {host}"));
        }
        let mut why = "cannot connect".to_string();
        for a in addrs {
            if self.stop.load(Ordering::Acquire) {
                return Some("closed".to_string());
            }
            let left = o.connect_timeout_ms as i64 - started.elapsed().as_millis() as i64;
            if left <= 0 {
                break;
            }
            match TcpStream::connect_timeout(&a, Duration::from_millis(left as u64)) {
                Ok(st) => {
                    let _ = st.set_nodelay(o.no_delay);
                    let _ = st.set_nonblocking(true);
                    *lock(&self.peer) = st.peer_addr().map(|p| p.to_string()).unwrap_or_default();
                    *lock(&self.stream) = Some(st);
                    return None;
                }
                Err(e) => why = error_text(&e),
            }
        }
        Some(why)
    }

    fn flush_locked(&self, st: &TcpStream, out: &mut Out) -> Result<(), std::io::Error> {
        let mut w = st;
        while out.sent < out.pending.len() {
            match w.write(&out.pending[out.sent..]) {
                Ok(0) => return Err(std::io::Error::from(ErrorKind::WriteZero)),
                Ok(n) => out.sent += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if out.sent > 64 * 1024 && out.sent * 2 > out.pending.len() {
                        out.pending.drain(..out.sent);
                        out.sent = 0;
                    }
                    return Ok(());
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        out.pending.clear();
        out.sent = 0;
        Ok(())
    }

    fn run(self: &Arc<Self>) {
        let Some(st) = lock(&self.stream).as_ref().and_then(|s| s.try_clone().ok()) else { return };
        let mut buf = vec![0u8; 65536];
        while !self.stop.load(Ordering::Acquire) {
            let want_write = {
                let o = lock(&self.out);
                o.sent < o.pending.len()
            };
            let r = so::wait(raw(&st), true, want_write, 50);
            if r < 0 {
                self.connected.store(false, Ordering::Release);
                self.post(Ev::Closed(format!("socket error {}", so::last_error())));
                return;
            }
            if r == 0 {
                continue;
            }
            if want_write {
                let drained = {
                    let mut o = lock(&self.out);
                    if let Err(e) = self.flush_locked(&st, &mut o) {
                        self.connected.store(false, Ordering::Release);
                        self.post(Ev::Closed(error_text(&e)));
                        return;
                    }
                    o.sent >= o.pending.len()
                };
                if drained && self.want_drained.swap(false, Ordering::AcqRel) {
                    self.post(Ev::Drained);
                }
            }
            match (&st).read(&mut buf) {
                Ok(0) => {
                    self.connected.store(false, Ordering::Release);
                    if !self.stop.load(Ordering::Acquire) {
                        self.post(Ev::Closed(String::new()));
                    }
                    return;
                }
                Ok(n) => self.post(Ev::Data(buf[..n].to_vec())),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(e) => {
                    self.connected.store(false, Ordering::Release);
                    if !self.stop.load(Ordering::Acquire) {
                        self.post(Ev::Closed(error_text(&e)));
                    }
                    return;
                }
            }
        }
    }

    pub fn state(&self) -> State {
        match self.shown.load(Ordering::Acquire) {
            0 => State::Connecting,
            1 => State::Connected,
            _ => State::Closed,
        }
    }

    /// Queues bytes; false when not connected.
    pub fn send(&self, bytes: &[u8]) -> bool {
        if self.state() != State::Connected || !self.connected.load(Ordering::Acquire) || bytes.is_empty() {
            return false;
        }
        let g = lock(&self.stream);
        let Some(st) = g.as_ref() else { return false };
        let mut o = lock(&self.out);
        let queued_already = o.sent < o.pending.len();
        o.pending.extend_from_slice(bytes);
        if queued_already {
            return true;
        }
        let ok = self.flush_locked(st, &mut o).is_ok();
        if ok && o.sent < o.pending.len() {
            self.want_drained.store(true, Ordering::Release);
        }
        ok
    }

    pub fn close(&self) {
        if self.stop.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(st) = lock(&self.stream).take() {
            let _ = st.shutdown(Shutdown::Both);
        }
        self.shown.store(2, Ordering::Release);
    }

    pub fn queued(&self) -> usize {
        let o = lock(&self.out);
        o.pending.len() - o.sent
    }

    pub fn peer(&self) -> String {
        lock(&self.peer).clone()
    }

    pub fn set_events(&self, cx: &mut Cx, events: Events) {
        if !self.stop.load(Ordering::Acquire) {
            cx.module::<Frame>().handlers.insert(self.id, events);
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(st) = lock(&self.stream).take() {
            let _ = st.shutdown(Shutdown::Both);
        }
    }
}

fn deliver(cx: &mut Cx, s: Arc<Socket>, e: Ev) {
    if s.stop.load(Ordering::Acquire) {
        cx.module::<Frame>().handlers.remove(&s.id);
        return;
    }
    let Some(mut h) = cx.module::<Frame>().handlers.remove(&s.id) else { return };
    match e {
        Ev::Connected => {
            s.shown.store(1, Ordering::Release);
            if let Some(f) = h.on_connected.as_mut() {
                f(cx);
            }
        }
        Ev::Data(d) => {
            if let Some(f) = h.on_data.as_mut() {
                f(cx, &d);
            }
        }
        Ev::Closed(why) => {
            s.shown.store(2, Ordering::Release);
            if let Some(f) = h.on_closed.as_mut() {
                f(cx, &why);
            }
        }
        Ev::Drained => {
            if let Some(f) = h.on_drained.as_mut() {
                f(cx);
            }
        }
    }
    if !s.stop.load(Ordering::Acquire) {
        cx.module::<Frame>().handlers.entry(s.id).or_insert(h);
    }
}

#[derive(Clone, Debug)]
pub struct ServerOptions {
    pub address: String,
    pub backlog: i32,
    pub no_delay: bool,
    pub keep_alive: bool,
}

impl Default for ServerOptions {
    fn default() -> Self {
        ServerOptions { address: "127.0.0.1".to_string(), backlog: 16, no_delay: true, keep_alive: true }
    }
}

/// A listening socket; each connection arrives on the frame thread, connected.
pub struct Server {
    id: u64,
    port: i32,
    address: String,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// Listens on `port` (0: any free one). Err(why) when it cannot.
    pub fn listen(cx: &mut Cx, port: i32, options: ServerOptions, on_accept: impl FnMut(&mut Cx, Arc<Socket>) + 'static) -> Result<Arc<Server>, String> {
        if !(0..=65535).contains(&port) {
            return Err(format!("port {port} is out of range"));
        }
        let a = if options.address.is_empty() { "0.0.0.0" } else { &options.address };
        let ip: std::net::Ipv4Addr = a.parse().map_err(|_| format!("not an IPv4 address: {a}"))?;
        let l = TcpListener::bind((ip, port as u16)).map_err(|e| if e.kind() == ErrorKind::AddrInUse || e.kind() == ErrorKind::PermissionDenied { format!("port {port} is in use") } else { e.to_string() })?;
        let _ = l.set_nonblocking(true);
        let bound = l.local_addr().map(|a| a.port() as i32).unwrap_or(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        cx.module::<Frame>().accept.insert(id, Box::new(on_accept));
        let stop = Arc::new(AtomicBool::new(false));
        let poster = cx.posted().poster();
        let (st, opts) = (stop.clone(), options.clone());
        let _ = std::thread::Builder::new().name("dilnet-tcp-server".to_string()).spawn(move || {
            while !st.load(Ordering::Acquire) {
                if so::wait(raw_l(&l), true, false, 50) <= 0 {
                    continue;
                }
                let Ok((c, _)) = l.accept() else { continue };
                let _ = c.set_nonblocking(true);
                let _ = c.set_nodelay(opts.no_delay);
                let st2 = st.clone();
                poster.post(move |cx| accepted(cx, id, c, st2));
            }
        });
        Ok(Arc::new(Server { id, port: bound, address: options.address, stop }))
    }

    pub fn port(&self) -> i32 {
        self.port
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn accepted(cx: &mut Cx, id: u64, c: TcpStream, stop: Arc<AtomicBool>) {
    if stop.load(Ordering::Acquire) {
        cx.module::<Frame>().accept.remove(&id);
        return;
    }
    let s = Socket::new(cx);
    *lock(&s.peer) = c.peer_addr().map(|p| p.to_string()).unwrap_or_default();
    *lock(&s.stream) = Some(c);
    s.connected.store(true, Ordering::Release);
    s.shown.store(1, Ordering::Release);
    cx.module::<Frame>().handlers.insert(s.id, Events::default());
    let Some(mut cb) = cx.module::<Frame>().accept.remove(&id) else { return };
    cb(cx, s.clone());
    if !stop.load(Ordering::Acquire) {
        cx.module::<Frame>().accept.entry(id).or_insert(cb);
    }
    if !s.stop.load(Ordering::Acquire) {
        let t = s.clone();
        let _ = std::thread::Builder::new().name("dilnet-tcp".to_string()).spawn(move || t.run());
    }
}

/// What is still queued across every socket (for a test).
pub fn pending_events(cx: &mut Cx) -> usize {
    let f = cx.module::<Frame>();
    f.handlers.len() + f.accept.len()
}
