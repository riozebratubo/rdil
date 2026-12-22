//! PulseLink: everything Pulse does over Bluetooth, in plain Rust (DIL's src/pulse_link.h
//! and .cpp).
//!
//! It knows rdil_bt and the Heart Rate profile (hr_protocol.rs); it does not know the
//! screen. What it learns goes out through PulseEvents, and the bridge (pulse_bridge.rs)
//! copies it into the `Ble` global the .dil reads. That split is what lets
//! tests/pulse_link_test.rs run all of it against rdil_bt::fake with no screen at all
//! (docs/BLUETOOTH.md, "Testing").
//!
//! Threads: the frame thread's, every call and every event -- rdil_bt's rule. The link is
//! shared (`Rc`) because rdil_bt's callbacks hold it weakly, as the C++ lambdas hold
//! `this`; every field is its own Cell or RefCell, borrowed only for a statement, so an
//! event may call straight back into the link.

use super::hr_protocol::*;
use rdil_bt::{Advert, Gatt, GattEvents, GattOptions, Outcome, Power, Scan, ScanOptions, WriteType};
use rdil_core::timer::{TimerHandle, TimerHost};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase {
    /// the adapter is off, or there is no Bluetooth here
    Off,
    /// the permissions are missing
    NoAccess,
    /// nothing to do: no remembered strap, or the person disconnected
    #[default]
    Idle,
    Connecting,
    /// subscribed; beats arrive
    Connected,
    /// lost or failed; a retry is scheduled
    Waiting,
}

pub fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Off => "bluetooth off",
        Phase::NoAccess => "no permission",
        Phase::Idle => "not connected",
        Phase::Connecting => "connecting",
        Phase::Connected => "connected",
        Phase::Waiting => "waiting to retry",
    }
}

/// The strap Pulse remembers between runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedDevice {
    /// a MAC address, or a Mac's per-host identifier
    pub address: String,
    pub name: String,
    /// "only this strap": others are not listed and cannot connect
    pub bound: bool,
}

impl SavedDevice {
    pub fn empty(&self) -> bool {
        self.address.is_empty()
    }
}

/// Where SavedDevice lives. A trait so a test hands in one in memory; the app's is the
/// settings file (device_store.rs).
pub trait DeviceStore {
    fn load(&mut self, cx: &mut Cx) -> SavedDevice;
    fn save(&mut self, cx: &mut Cx, d: &SavedDevice);
}

/// One strap a scan heard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub address: String,
    pub name: String,
    pub rssi: i32,
    /// the remembered one
    pub saved: bool,
}

#[derive(Default)]
pub struct PulseEvents {
    /// phase, device, list or error moved
    pub on_changed: Option<Box<dyn Fn(&mut Cx)>>,
    pub on_heart_rate: Option<Box<dyn Fn(&mut Cx, &HeartRate)>>,
    pub on_battery: Option<Box<dyn Fn(&mut Cx, i32)>>,
    /// "chest", ...
    pub on_location: Option<Box<dyn Fn(&mut Cx, &str)>>,
    /// Device Information's manufacturer name
    pub on_maker: Option<Box<dyn Fn(&mut Cx, &str)>>,
}

/// Android and Linux hand back "AA:BB:...", a Mac its own identifier in upper case; what
/// was saved may have been typed or come from elsewhere, so compare without the case.
fn same_address(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

pub struct PulseLink {
    me: Weak<PulseLink>,
    store: RefCell<Box<dyn DeviceStore>>,
    ev: PulseEvents,
    saved: RefCell<SavedDevice>,
    phase: Cell<Phase>,
    running: Cell<bool>,
    scan: RefCell<Option<Rc<dyn Scan>>>,
    /// a scan only looking for saved.address
    scan_for_saved: Cell<bool>,
    found: RefCell<Vec<Found>>,
    gatt: RefCell<Option<Rc<dyn Gatt>>>,
    /// a callback of an older attempt is ignored
    attempt: Cell<i32>,
    /// this attempt reached Connected
    was_up: Cell<bool>,
    /// this attempt is the person's, not a retry
    picked: Cell<bool>,
    address: RefCell<String>,
    name: RefCell<String>,
    /// in a row, for the back-off
    failures: Cell<i32>,
    retry_timer: Cell<Option<TimerHandle>>,
    error: RefCell<String>,
}

impl Drop for PulseLink {
    fn drop(&mut self) {
        // stop()'s part that needs no context: nothing of the radio calls back again.
        if let Some(s) = self.scan.get_mut().take() {
            s.stop();
        }
        if let Some(g) = self.gatt.get_mut().take() {
            g.close();
        }
    }
}

impl PulseLink {
    pub fn new(store: Box<dyn DeviceStore>, events: PulseEvents) -> Rc<PulseLink> {
        Rc::new_cyclic(|me| PulseLink {
            me: me.clone(),
            store: RefCell::new(store),
            ev: events,
            saved: RefCell::default(),
            phase: Cell::new(Phase::Idle),
            running: Cell::new(false),
            scan: RefCell::new(None),
            scan_for_saved: Cell::new(false),
            found: RefCell::default(),
            gatt: RefCell::new(None),
            attempt: Cell::new(0),
            was_up: Cell::new(false),
            picked: Cell::new(false),
            address: RefCell::default(),
            name: RefCell::default(),
            failures: Cell::new(0),
            retry_timer: Cell::new(None),
            error: RefCell::default(),
        })
    }

    pub fn phase(&self) -> Phase {
        self.phase.get()
    }
    /// the person's list scan
    pub fn scanning(&self) -> bool {
        self.scan.borrow().is_some() && !self.scan_for_saved.get()
    }
    pub fn device_address(&self) -> String {
        self.address.borrow().clone()
    }
    pub fn device_name(&self) -> String {
        self.name.borrow().clone()
    }
    pub fn saved(&self) -> SavedDevice {
        self.saved.borrow().clone()
    }
    pub fn found(&self) -> Vec<Found> {
        self.found.borrow().clone()
    }
    pub fn last_error(&self) -> String {
        self.error.borrow().clone()
    }
    pub fn attempts(&self) -> i32 {
        self.failures.get()
    }

    /// How long the next retry waits: 1, 2, 5, 10, then 30 seconds.
    pub fn backoff_ms(failures: i32) -> i32 {
        const STEPS: [i32; 5] = [1000, 2000, 5000, 10000, 30000];
        STEPS[failures.clamp(0, STEPS.len() as i32 - 1) as usize]
    }

    fn set_error(&self, e: impl Into<String>) {
        *self.error.borrow_mut() = e.into();
    }

    fn cancel_retry(&self, cx: &mut Cx) {
        if let Some(h) = self.retry_timer.take() {
            cx.timers().cancel(h);
        }
    }

    // ---- starting, stopping, the adapter ----

    /// Reads the remembered strap and connects to it, when there is one. Call once access
    /// is granted and whenever the adapter comes back on.
    pub fn start(&self, cx: &mut Cx) {
        self.running.set(true);
        let saved = self.store.borrow_mut().load(cx);
        *self.saved.borrow_mut() = saved;
        self.error.borrow_mut().clear();
        self.failures.set(0);
        // Access before power: on a Mac the adapter reads "off" until the person has
        // answered the permission prompt, which request_access() is what shows.
        let p = rdil_bt::power();
        if p == Power::Unsupported {
            self.set_phase(cx, Phase::Off);
        } else if !rdil_bt::has_access() {
            self.set_phase(cx, Phase::NoAccess);
        } else if p != Power::On {
            self.set_phase(cx, Phase::Off);
        } else if !self.saved.borrow().empty() {
            let a = self.saved.borrow().address.clone();
            self.open(cx, &a, false); // no scan first: a known address connects directly
        } else {
            self.set_phase(cx, Phase::Idle);
        }
    }

    /// Closes everything; nothing fires again until start().
    pub fn stop(&self, cx: &mut Cx) {
        self.running.set(false);
        self.cancel_retry(cx);
        self.stop_scan(cx);
        self.close_gatt();
        self.phase.set(Phase::Idle);
    }

    /// The adapter moved (rdil_bt::on_power_changed).
    pub fn power_changed(&self, cx: &mut Cx, p: Power) {
        if !self.running.get() {
            return;
        }
        if p == Power::On && self.phase.get() == Phase::Off {
            self.start(cx); // the adapter is back: carry on where we were
        } else if p == Power::Off || p == Power::Unsupported {
            // Every link and scan ends by itself (on_closed / on_stopped with a reason);
            // closing them here first keeps those from scheduling retries.
            self.cancel_retry(cx);
            self.stop_scan(cx);
            self.close_gatt();
            self.set_phase(cx, Phase::Off);
        }
    }

    // ---- scanning: the list the person picks from ----

    pub fn scan(&self, cx: &mut Cx) {
        self.stop_scan(cx);
        self.found.borrow_mut().clear();
        self.error.borrow_mut().clear();

        let o = ScanOptions {
            // straps only; also what Android allows with the screen off
            services: vec![HEART_RATE_SERVICE.to_string()],
            // one long scan beats several short ones (the 5-in-30-s throttle)
            duration_ms: 20000,
            // the list shows each strap's signal as it moves
            every_advert: true,
            ..ScanOptions::default()
        };
        self.scan_for_saved.set(false);
        let (me, me2) = (self.me.clone(), self.me.clone());
        let s = rdil_bt::start_scan(
            cx,
            o,
            Box::new(move |cx: &mut Cx, a: &Advert| {
                let Some(l) = me.upgrade() else { return };
                // Bound to one strap: the others are not even shown.
                {
                    let saved = l.saved.borrow();
                    if saved.bound && !same_address(&a.address, &saved.address) {
                        return;
                    }
                }
                let mut moved = None;
                for f in l.found.borrow_mut().iter_mut() {
                    if same_address(&f.address, &a.address) {
                        // The same strap again, many times a second: only say so when
                        // something the list shows really moved.
                        let named = f.name.is_empty() && !a.name.is_empty();
                        if !named && (f.rssi - a.rssi).abs() < 4 {
                            moved = Some(false);
                            break;
                        }
                        if named {
                            f.name = a.name.clone();
                        }
                        f.rssi = a.rssi;
                        moved = Some(true);
                        break;
                    }
                }
                match moved {
                    Some(true) => l.changed(cx),
                    Some(false) => {}
                    None => {
                        let saved = same_address(&a.address, &l.saved.borrow().address);
                        l.found.borrow_mut().push(Found { address: a.address.clone(), name: a.name.clone(), rssi: a.rssi, saved });
                        l.changed(cx);
                    }
                }
            }),
            Box::new(move |cx: &mut Cx, why: &str| {
                let Some(l) = me2.upgrade() else { return };
                l.scan.borrow_mut().take();
                if !why.is_empty() {
                    l.set_error(format!("scan: {why}"));
                }
                l.changed(cx);
            }),
        );
        *self.scan.borrow_mut() = Some(s);
        self.changed(cx);
    }

    pub fn stop_scan(&self, cx: &mut Cx) {
        let Some(s) = self.scan.borrow_mut().take() else { return };
        s.stop(); // no callback of it runs again
        self.scan_for_saved.set(false);
        self.changed(cx);
    }

    /// The fallback when a direct connect keeps failing: listen for the saved strap
    /// (filtered to Heart Rate, so it is cheap) and connect the moment it is heard. It is
    /// also the only way back on a Mac that has forgotten the identifier.
    fn scan_for_saved(&self, cx: &mut Cx) {
        self.stop_scan(cx);
        let o = ScanOptions { services: vec![HEART_RATE_SERVICE.to_string()], duration_ms: 15000, ..ScanOptions::default() };
        self.scan_for_saved.set(true);
        let (me, me2) = (self.me.clone(), self.me.clone());
        let s = rdil_bt::start_scan(
            cx,
            o,
            Box::new(move |cx: &mut Cx, a: &Advert| {
                let Some(l) = me.upgrade() else { return };
                if !same_address(&a.address, &l.saved.borrow().address) {
                    return;
                }
                let address = a.address.clone(); // stop() below frees the advert's scan
                l.stop_scan(cx);
                l.open(cx, &address, false);
            }),
            Box::new(move |cx: &mut Cx, why: &str| {
                let Some(l) = me2.upgrade() else { return };
                l.scan.borrow_mut().take();
                l.scan_for_saved.set(false);
                if !why.is_empty() {
                    l.set_error(format!("scan: {why}"));
                }
                l.schedule_retry(cx); // not heard this time either
            }),
        );
        *self.scan.borrow_mut() = Some(s);
        self.changed(cx);
    }

    // ---- connecting ----

    /// From the list: it becomes the remembered strap.
    pub fn connect(&self, cx: &mut Cx, address: &str) {
        let refusal = {
            let saved = self.saved.borrow();
            (saved.bound && !same_address(address, &saved.address))
                .then(|| format!("bound to {}: unbind it first", if saved.name.is_empty() { &saved.address } else { &saved.name }))
        };
        if let Some(e) = refusal {
            self.set_error(e);
            self.changed(cx);
            return;
        }
        self.stop_scan(cx);
        self.cancel_retry(cx);
        self.failures.set(0);
        self.open(cx, address, true);
    }

    fn name_of(&self, address: &str) -> String {
        if let Some(f) = self.found.borrow().iter().find(|f| same_address(&f.address, address) && !f.name.is_empty()) {
            return f.name.clone();
        }
        let saved = self.saved.borrow();
        if same_address(address, &saved.address) { saved.name.clone() } else { String::new() }
    }

    fn open(&self, cx: &mut Cx, address: &str, picked: bool) {
        self.close_gatt();
        let attempt = self.attempt.get() + 1;
        self.attempt.set(attempt);
        self.was_up.set(false);
        self.picked.set(picked);
        *self.address.borrow_mut() = address.to_string();
        *self.name.borrow_mut() = self.name_of(address);

        let o = GattOptions {
            connect_timeout_ms: 15000, // a strap out of range fails here, not never
            // mtu stays 0: a Heart Rate notification fits the default 20 bytes.
            ..GattOptions::default()
        };

        let (me, me2, me3) = (self.me.clone(), self.me.clone(), self.me.clone());
        let ev = GattEvents {
            on_ready: Some(Box::new(move |cx: &mut Cx| {
                if let Some(l) = me.upgrade() {
                    l.on_ready(cx, attempt);
                }
            })),
            on_notify: Some(Box::new(move |cx: &mut Cx, _svc: &str, chr: &str, value: &[u8]| {
                let Some(l) = me2.upgrade() else { return };
                if attempt != l.attempt.get() {
                    return;
                }
                // What rdil_bt hands back is the full lower-case UUID; uuid() makes the
                // short ones the same shape.
                if chr == rdil_bt::uuid(MEASUREMENT) {
                    let hr = parse_heart_rate(value);
                    if hr.ok {
                        if let Some(f) = &l.ev.on_heart_rate {
                            f(cx, &hr);
                        }
                    }
                } else if chr == rdil_bt::uuid(BATTERY_LEVEL) && !value.is_empty() {
                    if let Some(f) = &l.ev.on_battery {
                        f(cx, value[0] as i32);
                    }
                }
            })),
            on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
                if let Some(l) = me3.upgrade() {
                    l.on_closed(cx, attempt, why);
                }
            })),
        };

        self.set_phase(cx, Phase::Connecting);
        let g = rdil_bt::connect_gatt(cx, address, o, ev);
        *self.gatt.borrow_mut() = Some(g);
    }

    fn gatt(&self) -> Option<Rc<dyn Gatt>> {
        self.gatt.borrow().clone()
    }

    /// A Done that runs `f` with the link, when it still exists.
    fn done(&self, f: impl FnOnce(&PulseLink, &mut Cx, &Outcome) + 'static) -> rdil_bt::Done {
        let me = self.me.clone();
        Box::new(move |cx: &mut Cx, r: &Outcome| {
            if let Some(l) = me.upgrade() {
                f(&l, cx, r);
            }
        })
    }

    fn on_ready(&self, cx: &mut Cx, attempt: i32) {
        if attempt != self.attempt.get() {
            return;
        }
        let Some(g) = self.gatt() else { return };

        // Is it what we want? A device that connects is not necessarily a strap.
        if g.find(HEART_RATE_SERVICE, MEASUREMENT).is_none() {
            self.close_gatt();
            self.set_error("that device is not a heart-rate monitor");
            if self.picked.get() {
                self.set_phase(cx, Phase::Idle);
            } else {
                self.schedule_retry(cx);
            }
            return;
        }
        // Bound: the identity check belongs here too, not only in the list.
        let not_bound = {
            let saved = self.saved.borrow();
            saved.bound && !same_address(&g.address(), &saved.address)
        };
        if not_bound {
            self.close_gatt();
            self.set_error("not the bound strap");
            self.set_phase(cx, Phase::Idle);
            return;
        }

        // Operations queue, so these may be asked all at once.
        g.subscribe(
            cx,
            HEART_RATE_SERVICE,
            MEASUREMENT,
            true,
            self.done(move |l, cx, r| {
                if attempt != l.attempt.get() || r.ok {
                    return;
                }
                // Connected but deaf is worse than disconnected: give it up and retry.
                l.set_error(format!("subscribe: {}", r.error));
                l.close_gatt();
                l.schedule_retry(cx);
            }),
        );
        if g.find(HEART_RATE_SERVICE, BODY_LOCATION).is_some() {
            g.read(
                cx,
                HEART_RATE_SERVICE,
                BODY_LOCATION,
                self.done(move |l, cx, r| {
                    if attempt == l.attempt.get() && r.ok && !r.value.is_empty() {
                        if let Some(f) = &l.ev.on_location {
                            f(cx, body_location_name(r.value[0] as i32));
                        }
                    }
                }),
            );
        }
        if let Some(battery) = g.find(BATTERY_SERVICE, BATTERY_LEVEL) {
            self.read_battery(cx);
            if battery.has(rdil_bt::NOTIFY) {
                g.subscribe(cx, BATTERY_SERVICE, BATTERY_LEVEL, true, Box::new(|_: &mut Cx, _: &Outcome| {}));
            }
        }
        // A strap that advertised no name, or one connected straight from its address with
        // nothing remembered: ask the device itself (GAP Device Name).
        if self.name.borrow().is_empty() && g.find(GAP_SERVICE, GAP_DEVICE_NAME).is_some() {
            g.read(
                cx,
                GAP_SERVICE,
                GAP_DEVICE_NAME,
                self.done(move |l, cx, r| {
                    if attempt != l.attempt.get() || !r.ok || r.value.is_empty() {
                        return;
                    }
                    let name = String::from_utf8_lossy(&r.value).into_owned();
                    *l.name.borrow_mut() = name.clone();
                    let address = l.address.borrow().clone();
                    l.remember(cx, &address, &name);
                    l.changed(cx);
                }),
            );
        }
        if g.find(DEVICE_INFO_SERVICE, MANUFACTURER_NAME).is_some() {
            g.read(
                cx,
                DEVICE_INFO_SERVICE,
                MANUFACTURER_NAME,
                self.done(move |l, cx, r| {
                    if attempt == l.attempt.get() && r.ok {
                        if let Some(f) = &l.ev.on_maker {
                            f(cx, &String::from_utf8_lossy(&r.value));
                        }
                    }
                }),
            );
        }

        self.was_up.set(true);
        self.failures.set(0);
        self.error.borrow_mut().clear();
        let name = self.name.borrow().clone();
        self.remember(cx, &g.address(), &name);
        self.set_phase(cx, Phase::Connected);
    }

    fn on_closed(&self, cx: &mut Cx, attempt: i32, why: &str) {
        if attempt != self.attempt.get() {
            return;
        }
        self.gatt.borrow_mut().take();
        if self.was_up.get() {
            self.set_error(if why.is_empty() { "the strap disconnected".to_string() } else { format!("lost: {why}") });
        } else {
            self.set_error(format!("could not connect: {}", if why.is_empty() { "no answer" } else { why }));
        }

        // The person picked a strap and it never came up: tell them, do not insist.
        if self.picked.get() && !self.was_up.get() {
            self.set_phase(cx, Phase::Idle);
            return;
        }
        self.schedule_retry(cx);
    }

    fn schedule_retry(&self, cx: &mut Cx) {
        if !self.running.get() || self.phase.get() == Phase::Off {
            return;
        }
        if self.saved.borrow().empty() {
            self.set_phase(cx, Phase::Idle);
            return;
        }
        let wait = Self::backoff_ms(self.failures.get());
        self.failures.set(self.failures.get() + 1);
        self.cancel_retry(cx);
        let me = self.me.clone();
        let h = rdil_core::timer::after(cx, wait as f64, move |cx: &mut Cx| {
            if let Some(l) = me.upgrade() {
                l.retry_timer.set(None);
                l.retry(cx);
            }
        });
        self.retry_timer.set(Some(h));
        self.set_phase(cx, Phase::Waiting);
    }

    /// Two straight connects to the saved address, then a scan for it every third try --
    /// and at once when the platform no longer knows the address at all.
    fn retry(&self, cx: &mut Cx) {
        if !self.running.get() || self.saved.borrow().empty() {
            return;
        }
        if rdil_bt::power() != Power::On {
            self.set_phase(cx, Phase::Off);
            return;
        }
        if self.failures.get() % 3 == 0 || self.error.borrow().contains("unknown device") {
            self.scan_for_saved(cx);
        } else {
            let a = self.saved.borrow().address.clone();
            self.open(cx, &a, false);
        }
    }

    /// Skip the back-off (the app came to the front).
    pub fn retry_now(&self, cx: &mut Cx) {
        if self.phase.get() != Phase::Waiting {
            return;
        }
        self.cancel_retry(cx);
        self.retry(cx);
    }

    // ---- the person's other actions ----

    /// And stay disconnected.
    pub fn disconnect(&self, cx: &mut Cx) {
        self.cancel_retry(cx);
        if self.scan_for_saved.get() {
            self.stop_scan(cx);
        }
        self.close_gatt();
        self.error.borrow_mut().clear();
        self.set_phase(cx, Phase::Idle);
    }

    /// Drop the remembered strap.
    pub fn forget(&self, cx: &mut Cx) {
        self.disconnect(cx);
        *self.saved.borrow_mut() = SavedDevice::default();
        self.store.borrow_mut().save(cx, &SavedDevice::default());
        for f in self.found.borrow_mut().iter_mut() {
            f.saved = false;
        }
        self.changed(cx);
    }

    pub fn set_bound(&self, cx: &mut Cx, on: bool) {
        let saved = {
            let mut s = self.saved.borrow_mut();
            if s.empty() || s.bound == on {
                return;
            }
            s.bound = on;
            s.clone()
        };
        self.store.borrow_mut().save(cx, &saved);
        if on {
            self.found.borrow_mut().retain(|f| f.saved);
        }
        self.changed(cx);
    }

    /// A write to the control point.
    pub fn reset_energy(&self, cx: &mut Cx) {
        if self.phase.get() != Phase::Connected {
            return;
        }
        let Some(g) = self.gatt() else { return };
        if g.find(HEART_RATE_SERVICE, CONTROL_POINT).is_none() {
            self.set_error("this strap has no control point");
            self.changed(cx);
            return;
        }
        let attempt = self.attempt.get();
        g.write(
            cx,
            HEART_RATE_SERVICE,
            CONTROL_POINT,
            &[0x01],
            WriteType::WithResponse,
            self.done(move |l, cx, r| {
                if attempt != l.attempt.get() {
                    return;
                }
                l.set_error(if r.ok { String::new() } else { format!("reset: {}", r.error) });
                l.changed(cx);
            }),
        );
    }

    /// A read.
    pub fn read_battery(&self, cx: &mut Cx) {
        let Some(g) = self.gatt() else { return };
        if g.find(BATTERY_SERVICE, BATTERY_LEVEL).is_none() {
            return;
        }
        let attempt = self.attempt.get();
        g.read(
            cx,
            BATTERY_SERVICE,
            BATTERY_LEVEL,
            self.done(move |l, cx, r| {
                if attempt == l.attempt.get() && r.ok && !r.value.is_empty() {
                    if let Some(f) = &l.ev.on_battery {
                        f(cx, r.value[0] as i32);
                    }
                }
            }),
        );
    }

    // ---- little things ----

    fn close_gatt(&self) {
        let Some(g) = self.gatt.borrow_mut().take() else { return };
        self.attempt.set(self.attempt.get() + 1); // whatever of the old one is still in flight is now stale
        g.close(); // and no callback of it runs again anyway
    }

    fn remember(&self, cx: &mut Cx, address: &str, name: &str) {
        let saved = {
            let mut s = self.saved.borrow_mut();
            let same = same_address(address, &s.address);
            s.address = address.to_string();
            if !name.is_empty() {
                s.name = name.to_string();
            } else if !same {
                s.name.clear();
            }
            if !same {
                s.bound = false; // binding is to one strap; a new one starts unbound
            }
            s.clone()
        };
        self.store.borrow_mut().save(cx, &saved);
        for f in self.found.borrow_mut().iter_mut() {
            f.saved = same_address(&f.address, address);
        }
    }

    fn set_phase(&self, cx: &mut Cx, p: Phase) {
        self.phase.set(p);
        self.changed(cx);
    }

    fn changed(&self, cx: &mut Cx) {
        if let Some(f) = &self.ev.on_changed {
            f(cx);
        }
    }
}
