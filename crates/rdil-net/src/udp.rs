//! UDP (DIL's dil_net_udp.h / .cpp, dil_net_ifaddr.cpp): a socket that may broadcast,
//! share its port and join a multicast group, its datagrams handed to the frame thread;
//! and the machine's IPv4 interfaces.

use rdil_core::PostHost;
use rdil_sys::sockets as so;
use rdil_ui::Cx;
use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// 0: any free port
    pub bind_port: i32,
    /// "": every interface
    pub bind_address: String,
    /// SO_REUSEADDR (mDNS's 5353)
    pub reuse: bool,
    pub broadcast: bool,
    /// an IPv4 multicast group to join, or ""
    pub join_group: String,
    pub join_interface: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Datagram {
    pub from_host: String,
    pub from_port: i32,
    pub bytes: Vec<u8>,
}

pub struct Socket {
    id: u64,
    sock: UdpSocket,
    port: i32,
    stop: Arc<AtomicBool>,
}

type Handler = Box<dyn FnMut(&mut Cx, &Datagram)>;

#[derive(Default)]
struct Frame {
    handlers: HashMap<u64, Handler>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);

#[cfg(windows)]
fn raw(s: &UdpSocket) -> so::Raw {
    use std::os::windows::io::AsRawSocket;
    s.as_raw_socket()
}
#[cfg(unix)]
fn raw(s: &UdpSocket) -> so::Raw {
    use std::os::fd::AsRawFd;
    s.as_raw_fd() as so::Raw
}

impl Socket {
    /// Opens and binds; each datagram reaches `on_datagram` on the frame thread.
    pub fn open(cx: &mut Cx, o: &Options, on_datagram: impl FnMut(&mut Cx, &Datagram) + 'static) -> Result<Arc<Socket>, String> {
        let addr: Ipv4Addr = if o.bind_address.is_empty() { Ipv4Addr::UNSPECIFIED } else { o.bind_address.parse().map_err(|_| format!("bad bind address '{}'", o.bind_address))? };
        let sock = so::udp_socket(addr.octets(), o.bind_port as u16, o.reuse, o.broadcast).map_err(|e| format!("bind failed: socket error {e}"))?;
        if !o.join_group.is_empty() {
            let group: Ipv4Addr = o.join_group.parse().map_err(|_| "bad multicast address".to_string())?;
            let iface: Ipv4Addr = if o.join_interface.is_empty() { Ipv4Addr::UNSPECIFIED } else { o.join_interface.parse().map_err(|_| "bad multicast address".to_string())? };
            sock.join_multicast_v4(&group, &iface).map_err(|e| format!("could not join {}: {e}", o.join_group))?;
        }
        let port = sock.local_addr().map(|a| a.port() as i32).unwrap_or(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        cx.module::<Frame>().handlers.insert(id, Box::new(on_datagram));
        let stop = Arc::new(AtomicBool::new(false));
        let reader = sock.try_clone().map_err(|e| e.to_string())?;
        let poster = cx.posted().poster();
        let st = stop.clone();
        let queue = Arc::new(Mutex::new(VecDeque::<Datagram>::new()));
        let _ = std::thread::Builder::new().name("dilnet-udp".to_string()).spawn(move || {
            let mut buf = vec![0u8; 65536];
            while !st.load(Ordering::Acquire) {
                if so::wait(raw(&reader), true, false, 50) <= 0 {
                    continue;
                }
                let Ok((n, from)) = reader.recv_from(&mut buf) else { continue };
                let d = Datagram { from_host: from.ip().to_string(), from_port: from.port() as i32, bytes: buf[..n].to_vec() };
                {
                    let mut q = queue.lock().unwrap_or_else(|p| p.into_inner());
                    if q.len() >= 256 {
                        continue; // a flood is not kept
                    }
                    q.push_back(d);
                }
                let (q2, st2) = (queue.clone(), st.clone());
                poster.post(move |cx| {
                    let d = q2.lock().unwrap_or_else(|p| p.into_inner()).pop_front();
                    let Some(d) = d else { return };
                    if st2.load(Ordering::Acquire) {
                        cx.module::<Frame>().handlers.remove(&id);
                        return;
                    }
                    if let Some(mut h) = cx.module::<Frame>().handlers.remove(&id) {
                        h(cx, &d);
                        if !st2.load(Ordering::Acquire) {
                            cx.module::<Frame>().handlers.entry(id).or_insert(h);
                        }
                    }
                });
            }
        });
        Ok(Arc::new(Socket { id, sock, port, stop }))
    }

    pub fn local_port(&self) -> i32 {
        self.port
    }

    pub fn send(&self, host: &str, port: i32, bytes: &[u8]) -> bool {
        if self.stop.load(Ordering::Acquire) {
            return false;
        }
        let Ok(ip) = host.parse::<Ipv4Addr>().or_else(|_| {
            use std::net::ToSocketAddrs;
            (host, port as u16).to_socket_addrs().ok().and_then(|mut a| a.find_map(|a| match a.ip() {
                std::net::IpAddr::V4(v) => Some(v),
                _ => None,
            })).ok_or(())
        }) else { return false };
        self.sock.send_to(bytes, (ip, port as u16)).is_ok_and(|n| n == bytes.len())
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn id(&self) -> u64 {
        self.id
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// One IPv4 interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub address: String,
    pub netmask: String,
    /// "" for a loopback interface
    pub broadcast: String,
    pub up: bool,
    pub loopback: bool,
}

/// The machine's IPv4 interfaces.
pub fn interfaces() -> Vec<Interface> {
    so::interfaces()
        .into_iter()
        .map(|i| {
            let mask: u32 = if i.prefix == 0 { 0 } else { !0u32 << (32 - i.prefix.min(32) as u32) };
            let addr = u32::from_be_bytes(i.address);
            Interface {
                name: i.name,
                address: Ipv4Addr::from(addr).to_string(),
                netmask: Ipv4Addr::from(mask).to_string(),
                broadcast: if i.loopback { String::new() } else { Ipv4Addr::from(addr | !mask).to_string() },
                up: i.up,
                loopback: i.loopback,
            }
        })
        .collect()
}
