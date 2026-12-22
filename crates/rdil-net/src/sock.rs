//! Blocking sockets (DIL's dil_net_sock.h / .cpp): a TCP stream, a listener with an accept
//! timeout and a datagram socket, for code that already runs on a thread of its own (a
//! worker, a background job). close() from another thread breaks a blocked call.

use rdil_sys::sockets as so;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn text(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => "connection refused".to_string(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "timed out".to_string(),
        ErrorKind::ConnectionReset => "connection reset".to_string(),
        _ => e.to_string(),
    }
}

fn is_loopback(host: &str) -> bool {
    host.parse::<IpAddr>().is_ok_and(|a| a.is_loopback()) || host == "localhost"
}

/// A connected TCP stream.
#[derive(Default)]
pub struct Stream {
    s: Option<TcpStream>,
    peer_host: String,
    peer_port: i32,
    error: Arc<Mutex<String>>,
    down: Arc<AtomicBool>,
}

impl Stream {
    /// Connects, giving up after `timeout_ms`. An invalid stream on failure (`error()`).
    pub fn connect(host: &str, port: i32, timeout_ms: i32) -> Result<Stream, String> {
        let addrs: Vec<SocketAddr> = (host, port as u16).to_socket_addrs().map_err(|_| format!("cannot resolve {host}"))?.collect();
        let mut why = format!("cannot resolve {host}");
        let started = Instant::now();
        for a in addrs {
            let left = timeout_ms as i64 - started.elapsed().as_millis() as i64;
            if left <= 0 {
                why = "timed out".to_string();
                break;
            }
            match TcpStream::connect_timeout(&a, Duration::from_millis(left as u64)) {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return Ok(Stream { s: Some(s), peer_host: a.ip().to_string(), peer_port: a.port() as i32, ..Stream::default() });
                }
                Err(e) => why = text(&e),
            }
        }
        Err(why)
    }

    fn from_accepted(s: TcpStream, a: SocketAddr) -> Stream {
        let _ = s.set_nodelay(true);
        Stream { s: Some(s), peer_host: a.ip().to_string(), peer_port: a.port() as i32, ..Stream::default() }
    }

    pub fn valid(&self) -> bool {
        self.s.is_some() && !self.down.load(Ordering::Acquire)
    }

    pub fn set_timeouts(&self, read_ms: i32, write_ms: i32) {
        if let Some(s) = &self.s {
            let _ = s.set_read_timeout((read_ms > 0).then(|| Duration::from_millis(read_ms as u64)));
            let _ = s.set_write_timeout((write_ms > 0).then(|| Duration::from_millis(write_ms as u64)));
        }
    }

    pub fn set_no_delay(&self, on: bool) {
        if let Some(s) = &self.s {
            let _ = s.set_nodelay(on);
        }
    }

    /// Kernel buffer sizes: std has no call for them; left to the system.
    pub fn set_buffers(&self, _send_bytes: i32, _recv_bytes: i32) {}

    fn fail(&self, e: &std::io::Error) {
        *self.error.lock().unwrap_or_else(|p| p.into_inner()) = text(e);
    }

    /// Up to `out.len()` bytes: how many, 0 at the end, -1 on a failure.
    pub fn read_some(&mut self, out: &mut [u8]) -> i64 {
        let Some(s) = self.s.as_mut() else { return -1 };
        if self.down.load(Ordering::Acquire) {
            return -1;
        }
        loop {
            match s.read(out) {
                Ok(n) => return n as i64,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => {
                    *self.error.lock().unwrap_or_else(|p| p.into_inner()) = text(&e);
                    return -1;
                }
            }
        }
    }

    /// Exactly `out.len()` bytes, or false.
    pub fn read_exact(&mut self, out: &mut [u8]) -> bool {
        let mut at = 0;
        while at < out.len() {
            let r = self.read_some(&mut out[at..]);
            if r <= 0 {
                return false;
            }
            at += r as usize;
        }
        true
    }

    pub fn write_all(&mut self, data: &[u8]) -> bool {
        let Some(s) = self.s.as_mut() else { return false };
        match s.write_all(data) {
            Ok(()) => true,
            Err(e) => {
                let s2 = self.s.take();
                self.fail(&e);
                self.s = s2;
                false
            }
        }
    }

    /// No more writes; the peer reads its end.
    pub fn shutdown(&self) {
        if let Some(s) = &self.s {
            let _ = s.shutdown(Shutdown::Write);
        }
    }

    /// Closes it (a read blocked in another thread on a clone returns).
    pub fn close(&mut self) {
        self.down.store(true, Ordering::Release);
        if let Some(s) = self.s.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    pub fn peer_host(&self) -> &str {
        &self.peer_host
    }

    pub fn peer_port(&self) -> i32 {
        self.peer_port
    }

    pub fn peer_is_loopback(&self) -> bool {
        is_loopback(&self.peer_host)
    }

    pub fn error(&self) -> String {
        if self.s.is_none() && !self.down.load(Ordering::Acquire) {
            return "not connected".to_string();
        }
        self.error.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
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
#[cfg(windows)]
fn raw_u(s: &UdpSocket) -> so::Raw {
    use std::os::windows::io::AsRawSocket;
    s.as_raw_socket()
}
#[cfg(unix)]
fn raw_u(s: &UdpSocket) -> so::Raw {
    use std::os::fd::AsRawFd;
    s.as_raw_fd() as so::Raw
}

/// A listening TCP socket.
#[derive(Default)]
pub struct Listener {
    l: Option<TcpListener>,
    port: i32,
    down: Arc<AtomicBool>,
}

impl Listener {
    /// Listens on `port` (0: any free one) at `address` ("": every interface).
    pub fn listen(port: i32, address: &str) -> Result<Listener, String> {
        let ip: Ipv4Addr = if address.is_empty() { Ipv4Addr::UNSPECIFIED } else { address.parse().map_err(|_| format!("not an IPv4 address: {address}"))? };
        let l = TcpListener::bind((ip, port as u16)).map_err(|e| text(&e))?;
        let _ = l.set_nonblocking(true);
        let port = l.local_addr().map(|a| a.port() as i32).unwrap_or(0);
        Ok(Listener { l: Some(l), port, down: Arc::new(AtomicBool::new(false)) })
    }

    pub fn valid(&self) -> bool {
        self.l.is_some() && !self.down.load(Ordering::Acquire)
    }

    pub fn local_port(&self) -> i32 {
        self.port
    }

    /// The next connection, or an invalid stream after `timeout_ms` (or a close).
    pub fn accept(&self, timeout_ms: i32) -> Stream {
        let Some(l) = &self.l else { return Stream::default() };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        loop {
            if self.down.load(Ordering::Acquire) {
                return Stream::default();
            }
            match l.accept() {
                Ok((s, a)) => {
                    let _ = s.set_nonblocking(false);
                    return Stream::from_accepted(s, a);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => return Stream::default(),
            }
            let left = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
            if left <= 0 {
                return Stream::default();
            }
            so::wait(raw_l(l), true, false, left.min(50));
        }
    }

    /// Closes it; an accept() waiting in another thread returns.
    pub fn close(&self) {
        self.down.store(true, Ordering::Release);
    }

    pub fn closed(&self) -> bool {
        self.down.load(Ordering::Acquire)
    }
}

/// A UDP socket.
#[derive(Default)]
pub struct Datagram {
    s: Option<UdpSocket>,
    port: i32,
    down: Arc<AtomicBool>,
}

impl Datagram {
    pub fn open(port: i32, broadcast: bool, reuse: bool) -> Result<Datagram, String> {
        let s = so::udp_socket([0, 0, 0, 0], port as u16, reuse, broadcast).map_err(|e| format!("socket error {e}"))?;
        let port = s.local_addr().map(|a| a.port() as i32).unwrap_or(0);
        Ok(Datagram { s: Some(s), port, down: Arc::new(AtomicBool::new(false)) })
    }

    pub fn valid(&self) -> bool {
        self.s.is_some() && !self.down.load(Ordering::Acquire)
    }

    pub fn local_port(&self) -> i32 {
        self.port
    }

    pub fn send_to(&self, host: &str, port: i32, bytes: &[u8]) -> bool {
        let Some(s) = &self.s else { return false };
        s.send_to(bytes, (host, port as u16)).is_ok_and(|n| n == bytes.len())
    }

    /// The next datagram within `timeout_ms`: (bytes, from host, from port).
    pub fn receive(&self, timeout_ms: i32) -> Option<(Vec<u8>, String, i32)> {
        let s = self.s.as_ref()?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        let mut buf = vec![0u8; 65536];
        loop {
            if self.down.load(Ordering::Acquire) {
                return None;
            }
            let left = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
            if so::wait(raw_u(s), true, false, left.clamp(0, 50)) > 0 {
                if let Ok((n, from)) = s.recv_from(&mut buf) {
                    return Some((buf[..n].to_vec(), from.ip().to_string(), from.port() as i32));
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    pub fn close(&self) {
        self.down.store(true, Ordering::Release);
    }
}
