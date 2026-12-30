//! A D-Bus client of rdil's own (DIL's dil_dbus.cpp): the wire protocol over a Unix
//! socket, and nothing else (no libdbus, no sd-bus, no GIO). The Linux host reaches the XDG
//! portals and single instance through it.
//!
//! The connection is driven from the host's event loop: [`Connection::fd`] is the socket
//! to poll, [`Connection::dispatch`] reads what has arrived without blocking and hands the
//! messages back; the caller matches replies by serial and signals by their names.
//!
//! The reader parses untrusted input (the bus relays what other processes send): every read
//! is bounds-checked, and a message that is truncated, oversized, nested too deep,
//! mis-aligned or of a bad signature ends the connection.

//!
//! The values, the messages and [`atspi`] (the accessibility protocol's objects, which
//! are messages in and messages out) build on every system, so their tests run wherever
//! the workspace's do; the connection, and what rides on it, is Linux's.

#![forbid(unsafe_code)]

mod wire;
/// ACCESSIBILITY's objects on the accessibility bus (a host's `accessibility` feature).
#[cfg(feature = "atspi")]
pub mod atspi;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod systemd;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[doc(hidden)]
pub mod private_bus;

#[cfg(all(target_os = "linux", not(target_os = "android")))]
use std::collections::VecDeque;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use std::io::{Read, Write};
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use std::os::fd::{AsRawFd, RawFd};
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use std::os::linux::net::SocketAddrExt;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use std::os::unix::net::{SocketAddr, UnixStream};
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use std::time::{Duration, Instant};

pub use wire::{Value, decode, encode};

pub const BUS: &str = "org.freedesktop.DBus";
pub const BUS_PATH: &str = "/org/freedesktop/DBus";

pub const NO_REPLY_EXPECTED: u8 = 0x1;
pub const NO_AUTO_START: u8 = 0x2;

/// RequestName's flag and answers.
pub const NAME_DO_NOT_QUEUE: u32 = 0x4;
pub const NAME_PRIMARY_OWNER: u32 = 1;
pub const NAME_ALREADY_OWNER: u32 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Invalid,
    Call,
    Return,
    Error,
    Signal,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub kind: Kind,
    pub flags: u8,
    /// set by the connection on send
    pub serial: u32,
    /// a return or an error
    pub reply_serial: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error_name: String,
    pub destination: String,
    pub sender: String,
    pub body: Vec<Value>,
}

impl Message {
    pub fn call(destination: &str, path: &str, interface: &str, member: &str, body: Vec<Value>) -> Message {
        Message { kind: Kind::Call, destination: destination.into(), path: path.into(), interface: interface.into(), member: member.into(), body, ..Message::default() }
    }

    pub fn signal(path: &str, interface: &str, member: &str, body: Vec<Value>) -> Message {
        Message { kind: Kind::Signal, flags: NO_REPLY_EXPECTED, path: path.into(), interface: interface.into(), member: member.into(), body, ..Message::default() }
    }

    pub fn reply_to(call: &Message, body: Vec<Value>) -> Message {
        Message { kind: Kind::Return, flags: NO_REPLY_EXPECTED, reply_serial: call.serial, destination: call.sender.clone(), body, ..Message::default() }
    }

    pub fn error_to(call: &Message, name: &str, text: &str) -> Message {
        Message { kind: Kind::Error, flags: NO_REPLY_EXPECTED, reply_serial: call.serial, destination: call.sender.clone(), error_name: name.into(), body: vec![Value::Str(text.into())], ..Message::default() }
    }

    pub fn is_error(&self) -> bool {
        self.kind == Kind::Error
    }

    /// An error's text, else its name.
    pub fn error_text(&self) -> String {
        self.body.first().and_then(Value::str).map_or_else(|| self.error_name.clone(), str::to_string)
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[derive(Debug)]
pub struct Connection {
    sock: UnixStream,
    serial: u32,
    input: Vec<u8>,
    queue: VecDeque<Message>,
    dead: bool,
    unique_name: String,
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn address_of(entry: &str) -> Option<SocketAddr> {
    let rest = entry.strip_prefix("unix:")?;
    for pair in rest.split(',') {
        let (k, v) = pair.split_once('=')?;
        let v = unescape(v);
        match k {
            "path" => return SocketAddr::from_pathname(v).ok(),
            "abstract" => return SocketAddr::from_abstract_name(v.as_bytes()).ok(),
            _ => {}
        }
    }
    None
}

/// %xx in an address's values.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn unescape(v: &str) -> String {
    let b = v.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One line of the SASL handshake.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn read_line(s: &mut UnixStream) -> Option<String> {
    let mut line = Vec::new();
    let mut c = [0u8];
    while line.len() < 1024 {
        s.read_exact(&mut c).ok()?;
        if c[0] == b'\n' {
            return Some(String::from_utf8_lossy(&line).trim_end().to_string());
        }
        line.push(c[0]);
    }
    None
}

/// The user's id, for AUTH EXTERNAL: the owner of /proc/self.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").map_or(0, |m| m.uid())
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
impl Connection {
    /// $DBUS_SESSION_BUS_ADDRESS, else /run/user/<uid>/bus.
    pub fn session() -> Result<Connection, String> {
        let a = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|a| !a.is_empty()).unwrap_or_else(|| format!("unix:path=/run/user/{}/bus", uid()));
        Connection::open(&a)
    }

    /// The system bus: $DBUS_SYSTEM_BUS_ADDRESS, else /run/dbus/system_bus_socket.
    pub fn system() -> Result<Connection, String> {
        let a = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok().filter(|a| !a.is_empty()).unwrap_or_else(|| "unix:path=/run/dbus/system_bus_socket;unix:path=/var/run/dbus/system_bus_socket".to_string());
        Connection::open(&a)
    }

    /// A bus address as the daemon prints it; authenticates and says Hello().
    pub fn open(address: &str) -> Result<Connection, String> {
        let mut last = format!("no usable address in \"{address}\"");
        for entry in address.split(';') {
            let Some(addr) = address_of(entry) else { continue };
            match UnixStream::connect_addr(&addr) {
                Ok(s) => return Connection::handshake(s),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }

    fn handshake(mut s: UnixStream) -> Result<Connection, String> {
        let failed = || "bus handshake failed".to_string();
        let timeout = Some(Duration::from_secs(10));
        s.set_read_timeout(timeout).map_err(|_| failed())?;
        s.set_write_timeout(timeout).map_err(|_| failed())?;
        let hex: String = uid().to_string().bytes().map(|b| format!("{b:02x}")).collect();
        s.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).map_err(|_| failed())?;
        let line = read_line(&mut s).ok_or_else(failed)?;
        if !line.starts_with("OK") {
            return Err(format!("bus refused authentication: {line}"));
        }
        s.write_all(b"BEGIN\r\n").map_err(|_| failed())?;
        let mut c = Connection { sock: s, serial: 0, input: Vec::new(), queue: VecDeque::new(), dead: false, unique_name: String::new() };
        let reply = c.call(Message::call(BUS, BUS_PATH, BUS, "Hello", Vec::new()), 10000)?;
        c.unique_name = reply.body.first().and_then(Value::str).filter(|_| !reply.is_error()).ok_or_else(|| format!("Hello failed: {}", reply.error_text()))?.to_string();
        Ok(c)
    }

    pub fn fd(&self) -> RawFd {
        self.sock.as_raw_fd()
    }

    pub fn connected(&self) -> bool {
        !self.dead
    }

    pub fn unique_name(&self) -> &str {
        &self.unique_name
    }

    /// Sends `m` with the next serial, which it answers; 0 on failure.
    pub fn send(&mut self, mut m: Message) -> u32 {
        if self.dead {
            return 0;
        }
        self.serial = self.serial.wrapping_add(1).max(1);
        m.serial = self.serial;
        let Some(bytes) = encode(&m) else { return 0 };
        if self.sock.write_all(&bytes).is_err() {
            self.dead = true;
            return 0;
        }
        self.serial
    }

    /// One read of what is there (it must be readable), into messages.
    fn fill(&mut self) {
        let mut chunk = [0u8; 16 * 1024];
        match self.sock.read(&mut chunk) {
            Ok(0) => self.dead = true,
            Ok(n) => self.input.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => {}
            Err(_) => self.dead = true,
        }
        let mut at = 0;
        loop {
            match decode(&self.input[at..]) {
                Ok(Some((m, used))) => {
                    at += used;
                    self.take(m);
                }
                Ok(None) => break,
                Err(()) => {
                    self.dead = true;
                    break;
                }
            }
        }
        self.input.drain(..at);
    }

    /// The peer interface is answered here; everything else is the caller's.
    fn take(&mut self, m: Message) {
        if m.kind == Kind::Call && m.interface == "org.freedesktop.DBus.Peer" {
            let reply = if m.member == "Ping" { Message::reply_to(&m, Vec::new()) } else { Message::error_to(&m, "org.freedesktop.DBus.Error.UnknownMethod", &m.member) };
            self.send(reply);
            return;
        }
        self.queue.push_back(m);
    }

    /// What has arrived, without blocking.
    pub fn dispatch(&mut self) -> Vec<Message> {
        while !self.dead && rdil_sys::linux::sys::readable(self.fd(), 0) {
            self.fill();
        }
        self.queue.drain(..).collect()
    }

    /// Whether messages are already read and waiting for [`Self::dispatch`].
    pub fn has_queued(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Sends a call and waits for its answer (a return or an error); other messages that
    /// arrive meanwhile are kept for [`Self::dispatch`].
    pub fn call(&mut self, m: Message, timeout_ms: u32) -> Result<Message, String> {
        let serial = self.send(m);
        if serial == 0 {
            return Err("not connected to the bus".to_string());
        }
        let until = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        loop {
            if let Some(i) = self.queue.iter().position(|r| r.reply_serial == serial && matches!(r.kind, Kind::Return | Kind::Error)) {
                return Ok(self.queue.remove(i).unwrap_or_default());
            }
            if self.dead {
                return Err("the bus connection is gone".to_string());
            }
            let left = until.saturating_duration_since(Instant::now()).as_millis() as u32;
            if left == 0 || !rdil_sys::linux::sys::readable(self.fd(), left) {
                if Instant::now() >= until {
                    return Err("the call timed out".to_string());
                }
                continue;
            }
            self.fill();
        }
    }

    /// Signals satisfying `rule` are sent here from now on.
    pub fn add_match(&mut self, rule: &str) {
        let mut m = Message::call(BUS, BUS_PATH, BUS, "AddMatch", vec![Value::Str(rule.into())]);
        m.flags = NO_REPLY_EXPECTED;
        self.send(m);
    }

    pub fn remove_match(&mut self, rule: &str) {
        let mut m = Message::call(BUS, BUS_PATH, BUS, "RemoveMatch", vec![Value::Str(rule.into())]);
        m.flags = NO_REPLY_EXPECTED;
        self.send(m);
    }

    /// Gives a name up.
    pub fn release_name(&mut self, name: &str) {
        let mut m = Message::call(BUS, BUS_PATH, BUS, "ReleaseName", vec![Value::Str(name.into())]);
        m.flags = NO_REPLY_EXPECTED;
        self.send(m);
    }

    /// org.freedesktop.DBus.RequestName's answer, 0 on failure.
    pub fn request_name(&mut self, name: &str, flags: u32) -> u32 {
        let m = Message::call(BUS, BUS_PATH, BUS, "RequestName", vec![Value::Str(name.into()), Value::U32(flags)]);
        self.call(m, 5000).ok().filter(|r| !r.is_error()).and_then(|r| r.body.first().and_then(Value::uint)).map_or(0, |v| v as u32)
    }
}

#[cfg(all(test, target_os = "linux", not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert!(address_of("unix:path=/run/user/1000/bus,guid=ab").is_some());
        assert!(address_of("unix:abstract=/tmp/dbus-x").is_some());
        assert!(address_of("tcp:host=localhost").is_none());
        assert_eq!(unescape("a%20b%2"), "a b%2");
    }
}
