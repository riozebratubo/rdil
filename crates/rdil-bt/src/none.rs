//! Where there is no radio (DIL's dil_bt_none.cpp): power() Unsupported, and every start
//! or connect fails on the next frame with "unsupported", so an app that uses Bluetooth
//! still builds and runs.

// (where a radio backend exists, only the calls it has none for come here)
#![cfg_attr(any(windows, target_os = "android", target_os = "linux", target_os = "macos"), allow(dead_code))]

use crate::{AccessDone, Device, Discovery, Done, OnFound, OnStopped, Gatt, GattEvents, GattOptions, Outcome, Power, Rfcomm, Scan, ScanOptions, Service, State, StreamEvents, WriteType};
use rdil_ui::Cx;
use std::cell::Cell;
use std::rc::Rc;

const UNSUPPORTED: &str = "unsupported";

struct NoScan {
    live: Cell<bool>,
}

impl Scan for NoScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        self.live.set(false);
    }
}

impl Discovery for NoScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        self.live.set(false);
    }
}

pub fn power() -> Power {
    Power::Unsupported
}

pub fn watch_power(_cx: &mut Cx, _on: bool) {}

pub fn request_power_on(_cx: &mut Cx) -> bool {
    false
}

pub fn access_permissions() -> Vec<String> {
    Vec::new()
}

pub fn has_access() -> bool {
    true
}

pub fn request_access(cx: &mut Cx, done: AccessDone) {
    let mut d = Some(done);
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if let Some(d) = d.take() {
            d(cx, true);
        }
    });
}

pub fn paired() -> Vec<Device> {
    Vec::new()
}

/// `on_end(why)` on the next frame, unless stopped first.
fn ends_unsupported(cx: &mut Cx, on_end: OnStopped) -> Rc<NoScan> {
    let s = Rc::new(NoScan { live: Cell::new(true) });
    let w = Rc::downgrade(&s);
    let mut f = Some(on_end);
    rdil_core::timer::after(cx, 0.0, move |cx| {
        let Some(s) = w.upgrade() else { return };
        if !s.live.replace(false) {
            return;
        }
        if let Some(f) = f.take() {
            f(cx, UNSUPPORTED);
        }
    });
    s
}

pub fn start_scan(cx: &mut Cx, _o: ScanOptions, _found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    ends_unsupported(cx, on_stopped)
}

pub fn scan_needs_location_on() -> bool {
    false
}

pub fn start_discovery(cx: &mut Cx, _found: crate::OnDevice, on_finished: OnStopped) -> Rc<dyn Discovery> {
    ends_unsupported(cx, on_finished)
}

struct NoGatt {
    address: String,
    alive: Rc<Cell<bool>>,
}

impl NoGatt {
    fn fail(&self, cx: &mut Cx, done: Done) {
        let alive = self.alive.clone();
        let mut d = Some(done);
        rdil_core::timer::after(cx, 0.0, move |cx| {
            if alive.get()
                && let Some(d) = d.take()
            {
                d(cx, &Outcome::failed(UNSUPPORTED));
            }
        });
    }
}

impl Gatt for NoGatt {
    fn state(&self) -> State {
        State::Closed
    }
    fn address(&self) -> String {
        self.address.clone()
    }
    fn services(&self) -> Vec<Service> {
        Vec::new()
    }
    fn mtu(&self) -> i32 {
        23
    }
    fn read(&self, cx: &mut Cx, _s: &str, _c: &str, done: Done) {
        self.fail(cx, done);
    }
    fn write(&self, cx: &mut Cx, _s: &str, _c: &str, _v: &[u8], _k: WriteType, done: Done) {
        self.fail(cx, done);
    }
    fn subscribe(&self, cx: &mut Cx, _s: &str, _c: &str, _on: bool, done: Done) {
        self.fail(cx, done);
    }
    fn request_mtu(&self, cx: &mut Cx, _m: i32, done: Done) {
        self.fail(cx, done);
    }
    fn read_rssi(&self, cx: &mut Cx, done: Done) {
        self.fail(cx, done);
    }
    fn close(&self) {
        self.alive.set(false);
    }
}

pub fn connect_gatt(cx: &mut Cx, address: &str, _o: GattOptions, events: GattEvents) -> Rc<dyn Gatt> {
    let g = Rc::new(NoGatt { address: address.into(), alive: Rc::new(Cell::new(true)) });
    let alive = g.alive.clone();
    let mut closed = events.on_closed;
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if alive.replace(false)
            && let Some(f) = closed.as_mut()
        {
            f(cx, UNSUPPORTED);
        }
    });
    g
}

struct NoRfcomm {
    alive: Rc<Cell<bool>>,
}

impl Rfcomm for NoRfcomm {
    fn state(&self) -> State {
        State::Closed
    }
    fn send(&self, _b: &[u8]) -> bool {
        false
    }
    fn close(&self) {
        self.alive.set(false);
    }
}

pub fn connect_rfcomm(cx: &mut Cx, _address: &str, _options: crate::RfcommOptions, events: StreamEvents) -> Rc<dyn Rfcomm> {
    let r = Rc::new(NoRfcomm { alive: Rc::new(Cell::new(true)) });
    let alive = r.alive.clone();
    let mut closed = events.on_closed;
    rdil_core::timer::after(cx, 0.0, move |cx| {
        if alive.replace(false)
            && let Some(f) = closed.as_mut()
        {
            f(cx, UNSUPPORTED);
        }
    });
    r
}
