//! A remembered BLE peripheral (DIL's dil_bt_link.h): scan, connect,
//! reconnect, or let the person pick from a list, on top of start_scan and connect_gatt.
//!
//! The idle loop (start(), and again after every disconnect or rejection):
//! - a remembered address connects directly; after `remembered_attempts` failed attempts
//!   in a row the next round is a scan instead, which takes the remembered address
//!   whatever it advertises as its name (unless its last try connected and on_ready said
//!   no) and any other name-prefix match; the round after it tries the address again;
//! - with nothing remembered, a name-prefix scan connects to the first candidate found;
//! - the loop's scans carry LinkConfig::services as their filter;
//! - `on_ready` decides whether a connected candidate is kept: false is exactly like the
//!   device having never been found;
//! - an attempt that fails before on_ready fires on_connect_failed, then waits
//!   retry_delay_ms; a lost connection restarts the loop at once (the next frame).
//!
//! Selector mode (open_selector) never auto-connects: a continuous scan with no name
//! filter, so a picker can list everything and connect_now() whichever is tapped.
//!
//! Every call is the frame thread's; every event fires there too.

use crate::{Advert, Device, Gatt, GattEvents, GattOptions, Kind, Scan, ScanOptions, connect_gatt, start_scan};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkConfig {
    /// "" accepts any name (still has to pass on_ready); otherwise a case-insensitive
    /// prefix of the advertised name.
    pub name_prefix: String,
    /// How long one normal scan runs before giving up and retrying later.
    pub scan_duration_ms: i32,
    /// Between one failed attempt and the next (not before the first after a loss).
    pub retry_delay_ms: i32,
    /// Failed attempts in a row on the remembered address before a round scans instead;
    /// 0 never scans while something is remembered.
    pub remembered_attempts: i32,
    /// Only devices advertising one of these services: every idle-loop scan's filter.
    pub services: Vec<String>,
    /// Whether selector mode's scan uses `services` too.
    pub selector_uses_services: bool,
    /// Handed to connect_gatt() for every attempt.
    pub gatt: GattOptions,
}

impl Default for LinkConfig {
    fn default() -> LinkConfig {
        LinkConfig { name_prefix: String::new(), scan_duration_ms: 15000, retry_delay_ms: 5000, remembered_attempts: 3, services: Vec::new(), selector_uses_services: false, gatt: GattOptions::default() }
    }
}

/// What a Link says, on the frame thread.
#[derive(Default)]
pub struct LinkEvents {
    /// A candidate is connected and its services known: true keeps it, false rejects it.
    pub on_ready: Option<Box<dyn Fn(&mut Cx, Rc<dyn Gatt>) -> bool>>,
    /// An accepted connection is gone; `why` is the Gatt's on_closed reason.
    pub on_disconnected: Option<Box<dyn Fn(&mut Cx, &str)>>,
    /// An attempt on `address` failed before it was ready.
    pub on_connect_failed: Option<Box<dyn Fn(&mut Cx, &str, &str)>>,
    /// A subscribed characteristic notified, for the life of one accepted connection.
    pub on_notify: Option<Box<dyn Fn(&mut Cx, &str, &str, &[u8])>>,
    pub on_scanning_changed: Option<Box<dyn Fn(&mut Cx)>>,
    /// Selector mode's list moved.
    pub on_discovered_changed: Option<Box<dyn Fn(&mut Cx)>>,
}

#[derive(Default)]
struct Inner {
    config: LinkConfig,
    running: bool,
    selector_open: bool,
    scanning: bool,
    connected: bool,
    scan_matched: bool,
    remembered_failures: i32,
    /// its last try connected, and on_ready said no
    remembered_rejected: bool,
    remembered: String,
    device_name: String,
    device_address: String,
    pending_address: String,
    pending_name: String,
    last_scan_address: String,
    last_scan_name: String,
    discovered: Vec<Device>,
    scan: Option<Rc<dyn Scan>>,
    gatt: Option<Rc<dyn Gatt>>,
    /// moves to cancel the retry timer
    retry_gen: u64,
}

struct Shared {
    st: RefCell<Inner>,
    ev: LinkEvents,
}

/// A remembered BLE peripheral. Dropping it stops everything.
pub struct Link(Rc<Shared>);

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    prefix.is_empty() || (s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes()))
}

impl Link {
    pub fn create(config: LinkConfig, events: LinkEvents) -> Link {
        Link(Rc::new(Shared { st: RefCell::new(Inner { config, ..Default::default() }), ev: events }))
    }

    /// Begins the idle loop. A second call is a no-op until stop().
    pub fn start(&self, cx: &mut Cx) {
        if std::mem::replace(&mut self.0.st.borrow_mut().running, true) {
            return;
        }
        if self.0.st.borrow().selector_open {
            selector_scan(&self.0, cx);
        } else {
            idle(&self.0, cx);
        }
    }

    /// Tears everything down; no event fires again. Safe to call twice.
    pub fn stop(&self) {
        let mut s = self.0.st.borrow_mut();
        s.running = false;
        s.retry_gen += 1;
        if let Some(sc) = s.scan.take() {
            sc.stop();
        }
        s.scanning = false;
        if let Some(g) = s.gatt.take() {
            g.close();
        }
        s.connected = false;
    }

    /// "" forgets the device: the loop falls back to scanning by name_prefix.
    pub fn set_remembered(&self, address: &str) {
        let mut s = self.0.st.borrow_mut();
        if address != s.remembered {
            s.remembered_failures = 0;
            s.remembered_rejected = false;
        }
        s.remembered = address.to_string();
    }

    pub fn remembered(&self) -> String {
        self.0.st.borrow().remembered.clone()
    }

    /// For the next scan.
    pub fn set_name_prefix(&self, prefix: &str) {
        self.0.st.borrow_mut().config.name_prefix = prefix.to_string();
    }

    pub fn set_scan_duration_ms(&self, ms: i32) {
        if ms > 0 {
            self.0.st.borrow_mut().config.scan_duration_ms = ms;
        }
    }

    pub fn set_services(&self, services: &[String]) {
        self.0.st.borrow_mut().config.services = services.to_vec();
    }

    pub fn open_selector(&self, cx: &mut Cx) {
        let sh = &self.0;
        if std::mem::replace(&mut sh.st.borrow_mut().selector_open, true) {
            return;
        }
        sh.st.borrow_mut().discovered.clear();
        fire0(cx, &sh.ev.on_discovered_changed);
        sh.st.borrow_mut().retry_gen += 1;
        stop_scan(sh, cx);
        let was = end_connection(sh);
        if was && let Some(f) = &sh.ev.on_disconnected {
            f(cx, "selector opened");
        }
        if sh.st.borrow().running {
            selector_scan(sh, cx);
        }
    }

    pub fn close_selector(&self, cx: &mut Cx) {
        let sh = &self.0;
        if !std::mem::replace(&mut sh.st.borrow_mut().selector_open, false) {
            return;
        }
        stop_scan(sh, cx);
        if sh.st.borrow().running {
            idle(sh, cx);
        }
    }

    /// Connects straight to `address` (selector mode's "Select"); does not change what
    /// is remembered.
    pub fn connect_now(&self, cx: &mut Cx, address: &str) {
        let sh = &self.0;
        {
            let mut s = sh.st.borrow_mut();
            s.selector_open = false;
            s.retry_gen += 1;
        }
        stop_scan(sh, cx);
        let was = end_connection(sh);
        if was && let Some(f) = &sh.ev.on_disconnected {
            f(cx, "connecting to another device");
        }
        try_connect(sh, cx, address);
    }

    pub fn connected(&self) -> bool {
        self.0.st.borrow().connected
    }

    pub fn scanning(&self) -> bool {
        self.0.st.borrow().scanning
    }

    /// "" while not connected.
    pub fn device_name(&self) -> String {
        self.0.st.borrow().device_name.clone()
    }

    /// Overrides the connected device's display name; a no-op while not connected.
    pub fn set_device_name(&self, name: &str) {
        let mut s = self.0.st.borrow_mut();
        if s.connected && !name.is_empty() {
            s.device_name = name.to_string();
        }
    }

    pub fn device_address(&self) -> String {
        self.0.st.borrow().device_address.clone()
    }

    /// Selector mode's list, by address, in the order first seen.
    pub fn discovered(&self) -> Vec<Device> {
        self.0.st.borrow().discovered.clone()
    }

    /// The live connection, or None (not connected, or a candidate mid-decision).
    pub fn gatt(&self) -> Option<Rc<dyn Gatt>> {
        let s = self.0.st.borrow();
        if s.connected { s.gatt.clone() } else { None }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop();
    }
}

fn fire0(cx: &mut Cx, f: &Option<Box<dyn Fn(&mut Cx)>>) {
    if let Some(f) = f {
        f(cx);
    }
}

fn set_scanning(sh: &Shared, cx: &mut Cx, v: bool) {
    if std::mem::replace(&mut sh.st.borrow_mut().scanning, v) != v {
        fire0(cx, &sh.ev.on_scanning_changed);
    }
}

fn stop_scan(sh: &Shared, cx: &mut Cx) {
    let sc = sh.st.borrow_mut().scan.take();
    if let Some(sc) = sc {
        sc.stop();
    }
    set_scanning(sh, cx, false);
}

/// Closes the GATT link; whether it was a connection (on_ready had said yes).
fn end_connection(sh: &Shared) -> bool {
    let (g, was) = {
        let mut s = sh.st.borrow_mut();
        (s.gatt.take(), std::mem::replace(&mut s.connected, false))
    };
    if let Some(g) = g {
        g.close();
    }
    was
}

fn schedule(sh: &Rc<Shared>, cx: &mut Cx, ms: i32) {
    let turn = {
        let mut s = sh.st.borrow_mut();
        s.retry_gen += 1;
        s.retry_gen
    };
    let w = Rc::downgrade(sh);
    rdil_core::timer::after(cx, f64::from(ms), move |cx| {
        let Some(sh) = w.upgrade() else { return };
        let go = {
            let s = sh.st.borrow();
            s.retry_gen == turn && s.running && !s.selector_open && !s.connected
        };
        if go {
            idle(&sh, cx);
        }
    });
}

fn idle(sh: &Rc<Shared>, cx: &mut Cx) {
    let target = {
        let mut s = sh.st.borrow_mut();
        if !s.running || s.connected || s.selector_open {
            return;
        }
        if s.remembered.is_empty() {
            None
        } else {
            let limit = s.config.remembered_attempts;
            if limit <= 0 || s.remembered_failures < limit {
                Some(s.remembered.clone())
            } else {
                s.remembered_failures = 0;
                None
            }
        }
    };
    match target {
        Some(a) => try_connect(sh, cx, &a),
        None => scan_for_prefix(sh, cx),
    }
}

fn scan_for_prefix(sh: &Rc<Shared>, cx: &mut Cx) {
    stop_scan(sh, cx);
    let opts = {
        let mut s = sh.st.borrow_mut();
        s.scan_matched = false;
        s.last_scan_address.clear();
        s.last_scan_name.clear();
        ScanOptions { duration_ms: s.config.scan_duration_ms, services: s.config.services.clone(), ..Default::default() }
    };
    let (w1, w2) = (Rc::downgrade(sh), Rc::downgrade(sh));
    let scan = start_scan(
        cx,
        opts,
        Box::new(move |cx, a: &Advert| {
            let Some(sh) = w1.upgrade() else { return };
            {
                let mut s = sh.st.borrow_mut();
                if s.scan_matched {
                    return;
                }
                let is_remembered = !s.remembered.is_empty() && a.address == s.remembered && !s.remembered_rejected;
                if !is_remembered && !starts_with_ci(&a.name, &s.config.name_prefix) {
                    return;
                }
                s.scan_matched = true;
                s.last_scan_address = a.address.clone();
                s.last_scan_name = a.name.clone();
            }
            stop_scan(&sh, cx);
            try_connect(&sh, cx, &a.address);
        }),
        Box::new(move |cx, _why: &str| {
            let Some(sh) = w2.upgrade() else { return };
            sh.st.borrow_mut().scan = None;
            set_scanning(&sh, cx, false);
            if !sh.st.borrow().scan_matched {
                let ms = sh.st.borrow().config.retry_delay_ms;
                schedule(&sh, cx, ms);
            }
        }),
    );
    sh.st.borrow_mut().scan = Some(scan);
    set_scanning(sh, cx, true);
}

fn selector_scan(sh: &Rc<Shared>, cx: &mut Cx) {
    stop_scan(sh, cx);
    let opts = {
        let s = sh.st.borrow();
        ScanOptions { duration_ms: s.config.scan_duration_ms, services: if s.config.selector_uses_services { s.config.services.clone() } else { Vec::new() }, ..Default::default() }
    };
    let (w1, w2) = (Rc::downgrade(sh), Rc::downgrade(sh));
    let scan = start_scan(
        cx,
        opts,
        Box::new(move |cx, a: &Advert| {
            let Some(sh) = w1.upgrade() else { return };
            {
                let mut s = sh.st.borrow_mut();
                if s.discovered.iter().any(|d| d.address == a.address) {
                    return;
                }
                s.discovered.push(Device { address: a.address.clone(), name: a.name.clone(), kind: Kind::Le, rssi: a.rssi });
            }
            fire0(cx, &sh.ev.on_discovered_changed);
        }),
        Box::new(move |cx, _why: &str| {
            let Some(sh) = w2.upgrade() else { return };
            sh.st.borrow_mut().scan = None;
            set_scanning(&sh, cx, false);
            let again = {
                let s = sh.st.borrow();
                s.selector_open && s.running
            };
            if again {
                let turn = {
                    let mut s = sh.st.borrow_mut();
                    s.retry_gen += 1;
                    s.retry_gen
                };
                let w = Rc::downgrade(&sh);
                rdil_core::timer::after(cx, 1000.0, move |cx| {
                    let Some(sh) = w.upgrade() else { return };
                    let go = {
                        let s = sh.st.borrow();
                        s.retry_gen == turn && s.selector_open && s.running
                    };
                    if go {
                        selector_scan(&sh, cx);
                    }
                });
            }
        }),
    );
    sh.st.borrow_mut().scan = Some(scan);
    set_scanning(sh, cx, true);
}

fn note_failure(s: &mut Inner, address: &str) {
    if !s.remembered.is_empty() && address == s.remembered {
        s.remembered_failures += 1;
    }
}

fn try_connect(sh: &Rc<Shared>, cx: &mut Cx, address: &str) {
    let _ = end_connection(sh);
    {
        let mut s = sh.st.borrow_mut();
        let mut name = s.discovered.iter().find(|d| d.address == address).map(|d| d.name.clone()).unwrap_or_default();
        if name.is_empty() && address == s.last_scan_address {
            name = s.last_scan_name.clone();
        }
        s.pending_address = address.to_string();
        s.pending_name = name;
    }
    let (wn, wr, wc): (Weak<Shared>, Weak<Shared>, Weak<Shared>) = (Rc::downgrade(sh), Rc::downgrade(sh), Rc::downgrade(sh));
    let ev = GattEvents {
        on_notify: Some(Box::new(move |cx, s, c, v| {
            if let Some(sh) = wn.upgrade()
                && let Some(f) = &sh.ev.on_notify
            {
                f(cx, s, c, v);
            }
        })),
        on_ready: Some(Box::new(move |cx| {
            let Some(sh) = wr.upgrade() else { return };
            let Some(g) = sh.st.borrow().gatt.clone() else { return };
            let keep = sh.ev.on_ready.as_ref().is_some_and(|f| f(cx, g));
            if !keep {
                let _ = end_connection(&sh);
                let ms = {
                    let mut s = sh.st.borrow_mut();
                    let a = s.pending_address.clone();
                    note_failure(&mut s, &a);
                    if a == s.remembered {
                        s.remembered_rejected = true;
                    }
                    s.config.retry_delay_ms
                };
                schedule(&sh, cx, ms);
                return;
            }
            let mut s = sh.st.borrow_mut();
            s.device_address = s.pending_address.clone();
            s.device_name = if s.pending_name.is_empty() { s.pending_address.clone() } else { s.pending_name.clone() };
            s.connected = true;
            if s.pending_address == s.remembered {
                s.remembered_failures = 0;
                s.remembered_rejected = false;
            }
        })),
        on_closed: Some(Box::new(move |cx, why| {
            let Some(sh) = wc.upgrade() else { return };
            let was = {
                let mut s = sh.st.borrow_mut();
                s.gatt = None;
                std::mem::replace(&mut s.connected, false)
            };
            if was {
                if let Some(f) = &sh.ev.on_disconnected {
                    f(cx, why);
                }
                let again = {
                    let s = sh.st.borrow();
                    s.running && !s.selector_open
                };
                if again {
                    schedule(&sh, cx, 0);
                }
                return;
            }
            let address = {
                let mut s = sh.st.borrow_mut();
                let a = s.pending_address.clone();
                note_failure(&mut s, &a);
                if a == s.remembered {
                    s.remembered_rejected = false;
                }
                a
            };
            if let Some(f) = &sh.ev.on_connect_failed {
                f(cx, &address, why);
            }
            let (again, ms) = {
                let s = sh.st.borrow();
                (s.running && !s.selector_open, s.config.retry_delay_ms)
            };
            if again {
                schedule(&sh, cx, ms);
            }
        })),
    };
    let opts = sh.st.borrow().config.gatt;
    let g = connect_gatt(cx, address, opts, ev);
    sh.st.borrow_mut().gatt = Some(g);
}
