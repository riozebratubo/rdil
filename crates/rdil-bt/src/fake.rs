//! A scriptable in-process BLE peripheral standing in for the real radio (DIL's
//! dil_bt_fake.h), so code written against rdil-bt ([`crate::Link`] included) runs in a
//! desktop test unchanged.
//!
//! ```text
//! rdil_bt::fake::use_fake(cx);
//! let peer = Peripheral::new("AA:BB:CC:DD:EE:FF", "an app");
//! peer.add_characteristic("180d", "2a37", rdil_bt::NOTIFY | rdil_bt::READ, b"");
//! // ... start the code under test ...
//! peer.notify("180d", "2a37", b"\x01\x02");
//! assert_eq!(peer.write_log().len(), 1);
//! peer.disconnect_now("out of range");
//! ```
//!
//! DIL picks the fake at link time; here [`use_fake`] switches this thread's calls to it
//! (and installs the 1 ms timer its deferred callbacks run from), so a workspace build
//! never swaps a real app's radio. Every live Peripheral advertises and accepts
//! connections; dropping its last handle withdraws it (a connected Gatt is closed with
//! "peripheral gone"). Callbacks run through the context's timers: a test drives them
//! with run_posted / run_due_timers, as it would the real thing.

use crate::{AccessDone, Advert, Characteristic, Done, NotifyFn, OnFound, OnStopped, Gatt, GattEvents, GattOptions, Outcome, Power, Scan, ScanOptions, Service, Slot, State, WriteType, uuid};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// One write the fake received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteLogEntry {
    pub service: String,
    pub characteristic: String,
    pub value: Vec<u8>,
    pub with_response: bool,
}

struct CharState {
    service: String,
    characteristic: String,
    properties: i32,
    value: Vec<u8>,
    subscribed: bool,
}

/// The knobs a script sets (DIL's public fields).
pub struct PeerState {
    pub address: String,
    pub name: String,
    pub rssi: i32,
    /// false: Scan never reports it
    pub advertising: bool,
    /// false: the next connect attempt fails at once
    pub connectable: bool,
    /// one-shot; cleared after it fires
    pub fail_next_connect: bool,
    /// negotiated, unless GattOptions.mtu asks higher
    pub mtu: i32,
    /// 0 = the next frame
    pub connect_delay_ms: i32,
    /// What its advertisement carries; empty: every service declared.
    pub advertised_services: Vec<String>,
    chars: Vec<CharState>,
    log: Vec<WriteLogEntry>,
    sink: Weak<FakeGatt>,
}

impl PeerState {
    fn find(&mut self, service: &str, characteristic: &str) -> Option<&mut CharState> {
        let (s, c) = (uuid(service), uuid(characteristic));
        self.chars.iter_mut().find(|st| st.service == s && st.characteristic == c)
    }

    /// The full-form UUIDs it advertises right now.
    pub fn advertised(&self) -> Vec<String> {
        if !self.advertised_services.is_empty() {
            return self.advertised_services.iter().map(|u| uuid(u)).collect();
        }
        let mut out: Vec<String> = Vec::new();
        for st in &self.chars {
            if !out.contains(&st.service) {
                out.push(st.service.clone());
            }
        }
        out
    }

    fn service_table(&self) -> Vec<Service> {
        let mut out: Vec<Service> = Vec::new();
        for st in &self.chars {
            let i = match out.iter().position(|sv| sv.uuid == st.service) {
                Some(i) => i,
                None => {
                    out.push(Service { uuid: st.service.clone(), characteristics: Vec::new() });
                    out.len() - 1
                }
            };
            out[i].characteristics.push(Characteristic { uuid: st.characteristic.clone(), properties: st.properties });
        }
        out
    }
}

struct Peer {
    st: RefCell<PeerState>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(g) = self.st.borrow().sink.upgrade() {
            g.force_close("peripheral gone");
        }
    }
}

/// A fake peripheral; clones are the same one. Dropping the last withdraws it.
#[derive(Clone)]
pub struct Peripheral(Rc<Peer>);

impl Peripheral {
    pub fn new(address: &str, name: &str) -> Peripheral {
        let p = Rc::new(Peer {
            st: RefCell::new(PeerState { address: address.into(), name: name.into(), rssi: -50, advertising: true, connectable: true, fail_next_connect: false, mtu: 23, connect_delay_ms: 0, advertised_services: Vec::new(), chars: Vec::new(), log: Vec::new(), sink: Weak::new() }),
        });
        radio(|r| {
            r.peers.retain(|w| w.strong_count() > 0);
            r.peers.push(Rc::downgrade(&p));
        });
        Peripheral(p)
    }

    /// The script's knobs.
    pub fn with<R>(&self, f: impl FnOnce(&mut PeerState) -> R) -> R {
        f(&mut self.0.st.borrow_mut())
    }

    pub fn address(&self) -> String {
        self.0.st.borrow().address.clone()
    }

    pub fn set_connectable(&self, on: bool) {
        self.with(|p| p.connectable = on);
    }

    pub fn set_fail_next_connect(&self, on: bool) {
        self.with(|p| p.fail_next_connect = on);
    }

    pub fn set_advertising(&self, on: bool) {
        self.with(|p| p.advertising = on);
    }

    pub fn set_advertised_services(&self, v: &[&str]) {
        self.with(|p| p.advertised_services = v.iter().map(|s| s.to_string()).collect());
    }

    /// Declares a characteristic (`properties`: crate::READ | NOTIFY ...). Declaring it
    /// again replaces its properties and keeps its value and subscription.
    pub fn add_characteristic(&self, service: &str, characteristic: &str, properties: i32, initial: &[u8]) {
        self.with(|p| {
            if let Some(st) = p.find(service, characteristic) {
                st.properties = properties;
                return;
            }
            p.chars.push(CharState { service: uuid(service), characteristic: uuid(characteristic), properties, value: initial.to_vec(), subscribed: false });
        });
    }

    /// What a read returns from now on.
    pub fn set_value(&self, service: &str, characteristic: &str, value: &[u8]) {
        self.with(|p| {
            if let Some(st) = p.find(service, characteristic) {
                st.value = value.to_vec();
            }
        });
    }

    /// Pushes a notify to whichever central is subscribed; a no-op with none.
    pub fn notify(&self, service: &str, characteristic: &str, value: &[u8]) {
        let sink = self.with(|p| {
            let st = p.find(service, characteristic)?;
            if !st.subscribed {
                return None;
            }
            st.value = value.to_vec();
            p.sink.upgrade()
        });
        if let Some(g) = sink {
            g.deliver_notify(&uuid(service), &uuid(characteristic), value);
        }
    }

    pub fn is_subscribed(&self, service: &str, characteristic: &str) -> bool {
        self.with(|p| p.find(service, characteristic).is_some_and(|s| s.subscribed))
    }

    /// Every write received, in order.
    pub fn write_log(&self) -> Vec<WriteLogEntry> {
        self.0.st.borrow().log.clone()
    }

    pub fn clear_write_log(&self) {
        self.with(|p| p.log.clear());
    }

    /// As if the peer walked out of range: a connected Gatt gets on_closed(why).
    pub fn disconnect_now(&self, why: &str) {
        let sink = self.with(|p| std::mem::take(&mut p.sink).upgrade());
        if let Some(g) = sink {
            g.force_close(why);
        }
    }
}

// ---- the radio ----

type Later = Box<dyn FnOnce(&mut Cx)>;

struct Radio {
    active: bool,
    power: Power,
    power_on_answer: bool,
    access: bool,
    access_answer: bool,
    scans: Vec<Weak<FakeScan>>,
    gatts: Vec<Weak<FakeGatt>>,
    peers: Vec<Weak<Peer>>,
    /// (delay ms, due once stamped on the context's clock, what)
    queue: Vec<(f64, Option<f64>, Later)>,
}

thread_local! {
    static RADIO: RefCell<Radio> = RefCell::new(Radio { active: false, power: Power::On, power_on_answer: true, access: true, access_answer: true, scans: Vec::new(), gatts: Vec::new(), peers: Vec::new(), queue: Vec::new() });
}

fn radio<R>(f: impl FnOnce(&mut Radio) -> R) -> R {
    RADIO.with(|r| f(&mut r.borrow_mut()))
}

/// Runs `f` `ms` from now (DIL's dil::after in the fake): through the 1 ms timer.
fn later(ms: f64, f: impl FnOnce(&mut Cx) + 'static) {
    radio(|r| r.queue.push((ms, None, Box::new(f))));
}

fn drain(cx: &mut Cx) {
    let now = rdil_core::TimerHost::now_ms(cx);
    let due: Vec<Later> = radio(|r| {
        for q in &mut r.queue {
            if q.1.is_none() {
                q.1 = Some(now + q.0);
            }
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < r.queue.len() {
            if r.queue[i].1.is_some_and(|d| d <= now) {
                out.push(r.queue.remove(i).2);
            } else {
                i += 1;
            }
        }
        out
    });
    for f in due {
        f(cx);
    }
}

/// Switches this thread's rdil-bt calls to the fake, and has `cx` run its callbacks.
/// Once per context.
pub fn use_fake(cx: &mut Cx) {
    radio(|r| r.active = true);
    rdil_core::timer::every(cx, 1.0, drain);
}

pub(crate) fn active() -> bool {
    radio(|r| r.active)
}

fn find_peer(address: &str) -> Option<Rc<Peer>> {
    radio(|r| r.peers.iter().filter_map(|w| w.upgrade()).find(|p| p.st.borrow().address == address))
}

fn refusal() -> Option<&'static str> {
    radio(|r| {
        if !r.access {
            Some("no permission")
        } else if r.power != Power::On {
            Some("bluetooth is off")
        } else {
            None
        }
    })
}

fn announce_power() {
    let p = radio(|r| r.power);
    later(0.0, move |cx| crate::announce(cx, p));
}

/// The adapter's state. Off or TurningOff ends every running Scan and closes every Gatt
/// ("bluetooth is off"); while not On, new ones fail on the next frame with that.
pub fn set_power(p: Power) {
    if radio(|r| std::mem::replace(&mut r.power, p)) == p {
        return;
    }
    if matches!(p, Power::Off | Power::TurningOff | Power::Unsupported) {
        let (scans, gatts) = radio(|r| (r.scans.clone(), r.gatts.clone()));
        for s in scans.iter().filter_map(Weak::upgrade) {
            s.end("bluetooth is off");
        }
        for g in gatts.iter().filter_map(Weak::upgrade) {
            if let Some(peer) = g.peer.borrow().upgrade() {
                let mut st = peer.st.borrow_mut();
                if st.sink.upgrade().is_some_and(|s| Rc::ptr_eq(&s, &g)) {
                    st.sink = Weak::new();
                }
            }
            g.force_close("bluetooth is off");
        }
        radio(|r| {
            r.scans.retain(|w| w.strong_count() > 0);
            r.gatts.retain(|w| w.strong_count() > 0);
        });
    }
    announce_power();
}

/// What request_power_on() does while Off: true is "Allow" (TurningOn, then On, a frame
/// apart), false "Deny".
pub fn set_power_on_answer(allow: bool) {
    radio(|r| r.power_on_answer = allow);
}

/// Whether access_permissions() are granted.
pub fn set_access(granted: bool) {
    radio(|r| r.access = granted);
}

/// What request_access() answers.
pub fn set_access_answer(grant: bool) {
    radio(|r| r.access_answer = grant);
}

/// Power On, access granted, both answers "yes": the fake's starting state.
pub fn reset_radio() {
    radio(|r| {
        r.power_on_answer = true;
        r.access = true;
        r.access_answer = true;
    });
    if radio(|r| r.power) != Power::On {
        set_power(Power::On);
    }
}

pub(crate) fn power() -> Power {
    radio(|r| r.power)
}

pub(crate) fn request_power_on(_cx: &mut Cx) -> bool {
    let (p, allow) = radio(|r| (r.power, r.power_on_answer));
    if p == Power::Unsupported {
        return false;
    }
    if p == Power::Off && allow {
        later(0.0, |_| {
            if power() != Power::Off {
                return;
            }
            set_power(Power::TurningOn);
            later(1.0, |_| {
                if power() == Power::TurningOn {
                    set_power(Power::On);
                }
            });
        });
    }
    true
}

pub(crate) fn access_permissions() -> Vec<String> {
    vec!["android.permission.BLUETOOTH_SCAN".into(), "android.permission.BLUETOOTH_CONNECT".into()]
}

pub(crate) fn has_access() -> bool {
    radio(|r| r.access)
}

pub(crate) fn request_access(_cx: &mut Cx, done: AccessDone) {
    let granted = radio(|r| {
        if r.access_answer {
            r.access = true;
        }
        r.access
    });
    later(0.0, move |cx| done(cx, granted));
}

// ---- Scan ----

struct FakeScan {
    live: Cell<bool>,
    on_stopped: RefCell<Option<OnStopped>>,
}

impl FakeScan {
    fn end(&self, why: &str) {
        if !self.live.replace(false) {
            return;
        }
        if let Some(f) = self.on_stopped.borrow_mut().take() {
            let why = why.to_string();
            later(0.0, move |cx| f(cx, &why));
        }
    }
}

impl Scan for FakeScan {
    fn running(&self) -> bool {
        self.live.get()
    }
    fn stop(&self) {
        self.live.set(false);
        self.on_stopped.borrow_mut().take();
    }
}

pub(crate) fn start_scan(_cx: &mut Cx, options: ScanOptions, on_found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    let s = Rc::new(FakeScan { live: Cell::new(true), on_stopped: RefCell::new(Some(on_stopped)) });
    if let Some(why) = refusal() {
        s.end(why);
        return s;
    }
    radio(|r| {
        r.scans.retain(|w| w.strong_count() > 0);
        r.scans.push(Rc::downgrade(&s));
    });
    let wanted: Rc<Vec<String>> = Rc::new(options.services.iter().map(|u| uuid(u)).collect());
    let passes = {
        let wanted = wanted.clone();
        move |p: &PeerState| wanted.is_empty() || p.advertised().iter().any(|u| wanted.contains(u))
    };
    let addresses: Vec<String> = radio(|r| r.peers.iter().filter_map(Weak::upgrade).filter(|p| { let st = p.st.borrow(); st.advertising && passes(&st) }).map(|p| p.st.borrow().address.clone()).collect());
    let on_found = Rc::new(RefCell::new(on_found));
    for (i, address) in addresses.into_iter().enumerate() {
        let (w, on_found, passes) = (Rc::downgrade(&s), on_found.clone(), passes.clone());
        later(i as f64 * 5.0 + 1.0, move |cx| {
            let Some(s) = w.upgrade() else { return };
            if !s.live.get() {
                return;
            }
            let Some(peer) = find_peer(&address) else { return };
            let a = {
                let st = peer.st.borrow();
                if !st.advertising || !passes(&st) {
                    return;
                }
                Advert { address: st.address.clone(), name: st.name.clone(), rssi: st.rssi, connectable: st.connectable, services: st.advertised(), ..Default::default() }
            };
            (on_found.borrow_mut())(cx, &a);
        });
    }
    let duration = if options.duration_ms > 0 { options.duration_ms } else { 15000 };
    // 0 in DIL's fake is 15 s as well (a real scan runs until stopped); the tests that
    // want "until stopped" stop it themselves
    let w = Rc::downgrade(&s);
    later(f64::from(duration), move |cx| {
        let Some(s) = w.upgrade() else { return };
        if !s.live.replace(false) {
            return;
        }
        let f = s.on_stopped.borrow_mut().take();
        if let Some(f) = f {
            f(cx, "");
        }
    });
    s
}

// ---- Gatt ----

struct FakeGatt {
    me: Weak<FakeGatt>,
    addr: String,
    opts: GattOptions,
    st: Cell<State>,
    svc: RefCell<Vec<Service>>,
    mtu: Cell<i32>,
    ended: Cell<bool>,
    peer: RefCell<Weak<Peer>>,
    on_ready: Slot<dyn FnMut(&mut Cx)>,
    on_notify: Slot<NotifyFn>,
    on_closed: Slot<dyn FnMut(&mut Cx, &str)>,
}

impl FakeGatt {
    fn finish(&self, done: Done, r: Outcome) {
        let w = self.me.clone();
        later(0.0, move |cx| {
            if w.upgrade().is_some_and(|g| !g.ended.get()) {
                done(cx, &r);
            }
        });
    }

    fn peer(&self) -> Option<Rc<Peer>> {
        self.peer.borrow().upgrade()
    }

    fn deliver_notify(&self, service: &str, characteristic: &str, value: &[u8]) {
        if self.ended.get() {
            return;
        }
        let (w, s, c, v) = (self.me.clone(), service.to_string(), characteristic.to_string(), value.to_vec());
        later(0.0, move |cx| {
            let Some(g) = w.upgrade() else { return };
            if g.ended.get() {
                return;
            }
            if let Some(mut f) = g.on_notify.take() {
                f(cx, &s, &c, &v);
                g.on_notify.put(f);
            }
        });
    }

    fn force_close(&self, why: &str) {
        if self.ended.replace(true) {
            return;
        }
        self.st.set(State::Closed);
        *self.peer.borrow_mut() = Weak::new();
        // the event is the link's last word: it runs even though the link is ended
        let cb = self.on_closed.take();
        let why = why.to_string();
        if let Some(mut f) = cb {
            later(0.0, move |cx| f(cx, &why));
        }
    }
}

impl Gatt for FakeGatt {
    fn state(&self) -> State {
        self.st.get()
    }
    fn address(&self) -> String {
        self.addr.clone()
    }
    fn services(&self) -> Vec<Service> {
        self.svc.borrow().clone()
    }
    fn mtu(&self) -> i32 {
        self.mtu.get()
    }
    fn read(&self, _cx: &mut Cx, service: &str, characteristic: &str, done: Done) {
        if self.ended.get() {
            return;
        }
        let v = self.peer().and_then(|p| p.st.borrow_mut().find(service, characteristic).map(|s| s.value.clone()));
        self.finish(done, match v {
            Some(value) => Outcome { ok: true, value, ..Default::default() },
            None => Outcome::failed("no such characteristic"),
        });
    }
    fn write(&self, _cx: &mut Cx, service: &str, characteristic: &str, value: &[u8], kind: WriteType, done: Done) {
        if self.ended.get() {
            return;
        }
        let wrote = self.peer().is_some_and(|p| {
            let mut st = p.st.borrow_mut();
            let Some(c) = st.find(service, characteristic) else { return false };
            c.value = value.to_vec();
            let (s, ch) = (c.service.clone(), c.characteristic.clone());
            st.log.push(WriteLogEntry { service: s, characteristic: ch, value: value.to_vec(), with_response: kind != WriteType::NoResponse });
            true
        });
        self.finish(done, if wrote { Outcome { ok: true, ..Default::default() } } else { Outcome::failed("no such characteristic") });
    }
    fn subscribe(&self, _cx: &mut Cx, service: &str, characteristic: &str, on: bool, done: Done) {
        if self.ended.get() {
            return;
        }
        let ok = self.peer().is_some_and(|p| p.st.borrow_mut().find(service, characteristic).map(|c| c.subscribed = on).is_some());
        self.finish(done, if ok { Outcome { ok: true, ..Default::default() } } else { Outcome::failed("no such characteristic") });
    }
    fn request_mtu(&self, _cx: &mut Cx, m: i32, done: Done) {
        if self.ended.get() {
            return;
        }
        self.mtu.set(m.clamp(23, 517));
        self.finish(done, Outcome { ok: true, number: self.mtu.get(), ..Default::default() });
    }
    fn read_rssi(&self, _cx: &mut Cx, done: Done) {
        let n = self.peer().map_or(-60, |p| p.st.borrow().rssi);
        self.finish(done, Outcome { ok: true, number: n, ..Default::default() });
    }
    fn close(&self) {
        if self.ended.replace(true) {
            return;
        }
        self.st.set(State::Closed);
        if let Some(p) = self.peer() {
            let mut st = p.st.borrow_mut();
            if st.sink.upgrade().is_some_and(|s| std::ptr::eq(Rc::as_ptr(&s), self)) {
                st.sink = Weak::new();
            }
        }
        *self.peer.borrow_mut() = Weak::new();
    }
}

impl Drop for FakeGatt {
    fn drop(&mut self) {
        self.close();
    }
}

pub(crate) fn connect_gatt(_cx: &mut Cx, address: &str, options: GattOptions, events: GattEvents) -> Rc<dyn Gatt> {
    let g = Rc::new_cyclic(|me| FakeGatt {
        me: me.clone(),
        addr: address.into(),
        opts: options,
        st: Cell::new(State::Connecting),
        svc: RefCell::new(Vec::new()),
        mtu: Cell::new(23),
        ended: Cell::new(false),
        peer: RefCell::new(Weak::new()),
        on_ready: Slot::new(events.on_ready),
        on_notify: Slot::new(events.on_notify),
        on_closed: Slot::new(events.on_closed),
    });
    radio(|r| {
        r.gatts.retain(|w| w.strong_count() > 0);
        r.gatts.push(Rc::downgrade(&g));
    });
    let delay = find_peer(address).map_or(0, |p| p.st.borrow().connect_delay_ms.max(0));
    let (w, address) = (Rc::downgrade(&g), address.to_string());
    later(f64::from(delay), move |cx| {
        let Some(g) = w.upgrade() else { return };
        if g.ended.get() {
            return;
        }
        if let Some(why) = refusal() {
            return g.force_close(why);
        }
        let p = find_peer(&address);
        let refused = p.as_ref().is_none_or(|p| {
            let mut st = p.st.borrow_mut();
            let no = !st.connectable || st.fail_next_connect;
            st.fail_next_connect = false;
            no
        });
        if refused {
            return g.force_close(if p.is_some() { "connection failed" } else { "no such device" });
        }
        let Some(p) = p else { return };
        {
            let mut st = p.st.borrow_mut();
            st.sink = Rc::downgrade(&g);
            g.mtu.set(if g.opts.mtu > 0 { g.opts.mtu.clamp(23, 517) } else { st.mtu });
            *g.svc.borrow_mut() = st.service_table();
        }
        *g.peer.borrow_mut() = Rc::downgrade(&p);
        g.st.set(State::Connected);
        if let Some(mut f) = g.on_ready.take() {
            f(cx);
            g.on_ready.put(f);
        }
    });
    g
}
