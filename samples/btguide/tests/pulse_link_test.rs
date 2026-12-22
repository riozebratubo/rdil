//! PulseLink, and the bits of rdil_bt::Link the guide leans on, against rdil_bt::fake
//! (DIL's tst_pulse_link.cpp). Every callback goes through the context's timers and posts,
//! so a case drives time with pump_until(): run what is due, sleep 5 ms, repeat.
//! docs/BLUETOOTH.md, "Testing without a radio".

use btguide_tests::hr_protocol::*;
use btguide_tests::pulse_link::{DeviceStore, Phase, PulseEvents, PulseLink, SavedDevice};
use rdil_bt::fake::{self, Peripheral};
use rdil_bt::{Advert, Link, LinkConfig, LinkEvents, Outcome, Power, ScanOptions};
use rdil_test::{Fixture, compare, rdil_test, rdil_test_f, rdil_test_main, verify};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

fn pump_until(cx: &mut Cx, timeout_ms: u64, mut pred: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < until {
        rdil_core::post::run_posted(cx);
        rdil_core::timer::run_due_timers(cx);
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pred()
}

fn pump_for(cx: &mut Cx, ms: u64) {
    pump_until(cx, ms, || false);
}

/// The remembered strap, in memory instead of the settings file; the case keeps a clone
/// to look at what was saved.
#[derive(Clone, Default)]
struct MemoryStore(Rc<RefCell<Mem>>);

#[derive(Default)]
struct Mem {
    saved: SavedDevice,
    saves: i32,
}

impl MemoryStore {
    fn saved(&self) -> SavedDevice {
        self.0.borrow().saved.clone()
    }
    fn with_address(address: &str) -> MemoryStore {
        let s = MemoryStore::default();
        s.0.borrow_mut().saved.address = address.to_string();
        s
    }
}

impl DeviceStore for MemoryStore {
    fn load(&mut self, _: &mut Cx) -> SavedDevice {
        self.saved()
    }
    fn save(&mut self, _: &mut Cx, d: &SavedDevice) {
        let mut m = self.0.borrow_mut();
        m.saved = d.clone();
        m.saves += 1;
    }
}

/// A heart-rate strap as the fake sees it: Heart Rate with a measurement to subscribe to,
/// a body location and a control point; Battery; Device Information.
fn wire_strap(p: &Peripheral) {
    p.add_characteristic(HEART_RATE_SERVICE, MEASUREMENT, rdil_bt::NOTIFY, b"");
    p.add_characteristic(HEART_RATE_SERVICE, BODY_LOCATION, rdil_bt::READ, &[0x01]); // chest
    p.add_characteristic(HEART_RATE_SERVICE, CONTROL_POINT, rdil_bt::WRITE, b"");
    p.add_characteristic(BATTERY_SERVICE, BATTERY_LEVEL, rdil_bt::READ | rdil_bt::NOTIFY, &[0x55]); // 85 %
    p.add_characteristic(DEVICE_INFO_SERVICE, MANUFACTURER_NAME, rdil_bt::READ, b"Acme");
    let name = p.with(|st| st.name.clone());
    p.add_characteristic(GAP_SERVICE, GAP_DEVICE_NAME, rdil_bt::READ, name.as_bytes());
}

/// What a case watches.
#[derive(Default)]
struct Seen {
    bpm: Cell<i32>,
    beats: Cell<i32>,
    battery: Cell<i32>,
    location: RefCell<String>,
    maker: RefCell<String>,
}

fn watch() -> (Rc<Seen>, PulseEvents) {
    let s = Rc::new(Seen { battery: Cell::new(-1), ..Seen::default() });
    let (a, b, c, d) = (s.clone(), s.clone(), s.clone(), s.clone());
    let ev = PulseEvents {
        on_heart_rate: Some(Box::new(move |_, hr| {
            a.bpm.set(hr.bpm);
            a.beats.set(a.beats.get() + 1);
        })),
        on_battery: Some(Box::new(move |_, p| b.battery.set(p))),
        on_location: Some(Box::new(move |_, w| *c.location.borrow_mut() = w.to_string())),
        on_maker: Some(Box::new(move |_, m| *d.maker.borrow_mut() = m.to_string())),
        ..PulseEvents::default()
    };
    (s, ev)
}

/// A context with the fake radio. A peripheral that goes out of scope at a case's end
/// posts its on_closed; run it now, not inside the next case. And whatever a case did to
/// the fake radio (power, permission), the next starts with it on.
struct Drain {
    cx: Cx,
}

impl Default for Drain {
    fn default() -> Drain {
        let mut cx = Cx::new();
        fake::use_fake(&mut cx);
        Drain { cx }
    }
}

impl Fixture for Drain {
    fn cleanup(&mut self) {
        fake::reset_radio();
        pump_for(&mut self.cx, 50);
    }
}

// ---- the bytes ----

rdil_test!(HeartRateBytes, uint8_with_contact, {
    let hr = parse_heart_rate(&[0x06, 0x48]); // contact supported + detected, 72
    verify!(hr.ok);
    compare!(hr.bpm, 72);
    verify!(hr.contact_supported);
    verify!(hr.contact);
    compare!(hr.energy_kj, -1);
});

rdil_test!(HeartRateBytes, uint16_energy_and_rr, {
    // flags 0x19: uint16 value, energy present, RR present
    let hr = parse_heart_rate(&[0x19, 0x2c, 0x01, 0x10, 0x00, 0x00, 0x04, 0x00, 0x02]);
    verify!(hr.ok);
    compare!(hr.bpm, 300);
    compare!(hr.energy_kj, 16);
    compare!(hr.rr_ms.len(), 2);
    compare!(hr.rr_ms[0], 1000); // 1024/1024 s
    compare!(hr.rr_ms[1], 500);
});

rdil_test!(HeartRateBytes, too_short, {
    verify!(!parse_heart_rate(&[0x01]).ok);
    verify!(!parse_heart_rate(&[0x01, 0x40]).ok); // uint16 promised, one byte given
});

rdil_test!(HeartRateBytes, encode_round_trip, {
    let hr = parse_heart_rate(&encode_heart_rate(64, true, &[937]));
    compare!(hr.bpm, 64);
    verify!(hr.contact);
    compare!(hr.rr_ms.len(), 1);
    verify!(hr.rr_ms[0] >= 936 && hr.rr_ms[0] <= 937); // 1/1024 s steps
});

// ---- PulseLink ----

rdil_test_f!(Drain, nothing_saved_is_idle, |f| {
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::default()), ev);
    link.start(&mut f.cx);
    verify!(link.phase() == Phase::Idle);
});

rdil_test_f!(Drain, scan_pick_connect_remember, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:01", "Acme HR 1");
    wire_strap(&strap);
    let store = MemoryStore::default();
    let (seen, ev) = watch();
    let link = PulseLink::new(Box::new(store.clone()), ev);
    link.start(cx);

    link.scan(cx);
    verify!(link.scanning());
    verify!(pump_until(cx, 1000, || link.found().len() == 1));
    compare!(link.found()[0].name, "Acme HR 1");

    link.connect(cx, &link.found()[0].address);
    verify!(!link.scanning()); // connecting stops the scan
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    verify!(pump_until(cx, 1000, || seen.battery.get() == 85 && *seen.location.borrow() == "chest" && *seen.maker.borrow() == "Acme"));
    verify!(strap.is_subscribed(HEART_RATE_SERVICE, MEASUREMENT));

    // Remembered, with its name, unbound.
    compare!(store.saved().address, "C0:FF:EE:00:00:01");
    compare!(store.saved().name, "Acme HR 1");
    verify!(!store.saved().bound);

    strap.notify(HEART_RATE_SERVICE, MEASUREMENT, &encode_heart_rate(71, true, &[]));
    verify!(pump_until(cx, 1000, || seen.bpm.get() == 71));
    strap.notify(BATTERY_SERVICE, BATTERY_LEVEL, &[0x50]);
    verify!(pump_until(cx, 1000, || seen.battery.get() == 80));
});

rdil_test_f!(Drain, saved_strap_connects_without_a_scan, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:02", "Acme HR 2");
    wire_strap(&strap);
    strap.set_advertising(false); // a scan would never hear it: only the address can reach it
    let store = MemoryStore::with_address(&strap.address());
    store.0.borrow_mut().saved.name = "Acme HR 2".into();
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(store), ev);
    link.start(cx);
    verify!(link.phase() == Phase::Connecting);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
});

rdil_test_f!(Drain, reconnects_after_a_loss, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:03", "Acme HR 3");
    wire_strap(&strap);
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::with_address(&strap.address())), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));

    strap.disconnect_now("out of range");
    verify!(pump_until(cx, 500, || link.phase() == Phase::Waiting));
    compare!(link.last_error(), "lost: out of range");
    // The first back-off step is a second.
    verify!(pump_until(cx, 3000, || link.phase() == Phase::Connected));
    compare!(link.last_error(), "");
    verify!(strap.is_subscribed(HEART_RATE_SERVICE, MEASUREMENT)); // subscribed again: a new link starts clean
});

rdil_test_f!(Drain, comes_back_when_the_strap_appears, |f| {
    let cx = &mut f.cx;
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::with_address("C0:FF:EE:00:00:04")), ev);
    link.start(cx); // nobody there yet
    verify!(pump_until(cx, 500, || link.phase() == Phase::Waiting));
    verify!(link.last_error().starts_with("could not connect"));

    pump_for(cx, 1200);
    let strap = Peripheral::new("C0:FF:EE:00:00:04", "Late");
    wire_strap(&strap);
    verify!(pump_until(cx, 6000, || link.phase() == Phase::Connected));
    verify!(link.attempts() == 0);
});

rdil_test!(Backoff, steps, {
    compare!(PulseLink::backoff_ms(0), 1000);
    compare!(PulseLink::backoff_ms(1), 2000);
    compare!(PulseLink::backoff_ms(2), 5000);
    compare!(PulseLink::backoff_ms(3), 10000);
    compare!(PulseLink::backoff_ms(9), 30000);
});

rdil_test_f!(Drain, a_picked_device_that_is_not_a_strap, |f| {
    let cx = &mut f.cx;
    let lamp = Peripheral::new("C0:FF:EE:00:00:05", "Lamp");
    lamp.add_characteristic("ffe0", "ffe1", rdil_bt::WRITE, b"");
    let store = MemoryStore::default();
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(store.clone()), ev);
    link.start(cx);
    link.connect(cx, &lamp.address());
    verify!(pump_until(cx, 1000, || link.phase() == Phase::Idle && !link.last_error().is_empty()));
    compare!(link.last_error(), "that device is not a heart-rate monitor");
    verify!(store.saved().empty()); // not remembered
});

rdil_test_f!(Drain, a_picked_strap_that_fails_does_not_retry, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:06", "Flaky");
    wire_strap(&strap);
    strap.set_fail_next_connect(true);
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::default()), ev);
    link.start(cx);
    link.connect(cx, &strap.address());
    verify!(pump_until(cx, 1000, || link.phase() == Phase::Idle && !link.last_error().is_empty()));
    pump_for(cx, 1500);
    verify!(link.phase() == Phase::Idle); // the person is told, not overruled
});

rdil_test_f!(Drain, the_person_disconnecting_stays_disconnected, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:07", "Acme HR 7");
    wire_strap(&strap);
    let store = MemoryStore::with_address(&strap.address());
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(store.clone()), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    link.disconnect(cx);
    verify!(link.phase() == Phase::Idle);
    pump_for(cx, 1500);
    verify!(link.phase() == Phase::Idle);
    verify!(!store.saved().empty()); // still remembered: the Connect button brings it back
});

rdil_test_f!(Drain, bound_hides_and_refuses_other_straps, |f| {
    let cx = &mut f.cx;
    let mine = Peripheral::new("C0:FF:EE:00:00:08", "Mine");
    let theirs = Peripheral::new("C0:FF:EE:00:00:09", "Theirs");
    wire_strap(&mine);
    wire_strap(&theirs);
    let store = MemoryStore::with_address(&mine.address());
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(store.clone()), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    // Connected from the bare address, so the name came from GAP Device Name.
    verify!(pump_until(cx, 1000, || store.saved().name == "Mine"));

    link.set_bound(cx, true);
    verify!(store.saved().bound);
    link.scan(cx);
    pump_for(cx, 200); // both have been heard by now
    compare!(link.found().len(), 1);
    compare!(link.found()[0].address, mine.address());

    link.connect(cx, &theirs.address());
    verify!(link.last_error().starts_with("bound to Mine"));
    verify!(link.phase() == Phase::Connected); // and nothing was dropped

    link.set_bound(cx, false);
    link.connect(cx, &theirs.address());
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected && store.saved().address == theirs.address()));
    verify!(!store.saved().bound); // a new strap starts unbound
});

rdil_test_f!(Drain, forget_drops_the_strap, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:0A", "Acme HR A");
    wire_strap(&strap);
    let store = MemoryStore::with_address(&strap.address());
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(store.clone()), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    link.forget(cx);
    verify!(link.phase() == Phase::Idle);
    verify!(store.saved().empty());
});

rdil_test_f!(Drain, reset_energy_writes_the_control_point, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:00:0B", "Acme HR B");
    wire_strap(&strap);
    let (_seen, ev) = watch();
    let link = PulseLink::new(Box::new(MemoryStore::with_address(&strap.address())), ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.phase() == Phase::Connected));
    strap.clear_write_log();
    link.reset_energy(cx);
    verify!(pump_until(cx, 1000, || !strap.write_log().is_empty()));
    let log = strap.write_log();
    compare!(log[0].characteristic, rdil_bt::uuid(CONTROL_POINT));
    compare!(log[0].value, vec![0x01u8]);
    verify!(log[0].with_response);
});

// ---- rdil_bt::Link, as the guide describes it ----

fn keep_all() -> LinkEvents {
    LinkEvents { on_ready: Some(Box::new(|_, _| true)), ..LinkEvents::default() }
}

rdil_test_f!(Drain, link_finds_by_prefix_and_forwards_notifications, |f| {
    let cx = &mut f.cx;
    let other = Peripheral::new("C0:FF:EE:00:01:01", "Kettle");
    let strap = Peripheral::new("C0:FF:EE:00:01:02", "acme hr 12");
    other.add_characteristic("ffe0", "ffe1", rdil_bt::WRITE, b"");
    wire_strap(&strap);

    // name_prefix is case-insensitive
    let cfg = LinkConfig { name_prefix: "ACME HR".into(), scan_duration_ms: 500, retry_delay_ms: 100, ..LinkConfig::default() };
    let bpm = Rc::new(Cell::new(0));
    let up = Rc::new(Cell::new(false));
    let (b, u) = (bpm.clone(), up.clone());
    let ev = LinkEvents {
        on_ready: Some(Box::new(move |cx, g| {
            if g.find(HEART_RATE_SERVICE, MEASUREMENT).is_none() {
                return false;
            }
            g.subscribe(cx, HEART_RATE_SERVICE, MEASUREMENT, true, Box::new(|_: &mut Cx, _: &Outcome| {}));
            u.set(true);
            true
        })),
        on_notify: Some(Box::new(move |_, _, chr, v| {
            if chr == rdil_bt::uuid(MEASUREMENT) {
                b.set(parse_heart_rate(v).bpm);
            }
        })),
        ..LinkEvents::default()
    };
    let link = Link::create(cfg, ev);
    link.start(cx);
    verify!(pump_until(cx, 2000, || link.connected()));
    verify!(up.get());
    compare!(link.device_address(), strap.address());
    compare!(link.device_name(), "acme hr 12");
    strap.notify(HEART_RATE_SERVICE, MEASUREMENT, &encode_heart_rate(99, true, &[]));
    verify!(pump_until(cx, 1000, || bpm.get() == 99));
    link.stop();
});

// A remembered address that keeps failing: after remembered_attempts tries (3 by default)
// one round scans by name prefix instead, and finds the strap. on_connect_failed hears
// each failed try.
rdil_test_f!(Drain, link_remembered_address_falls_back_to_a_scan, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:01:03", "Acme HR 13");
    wire_strap(&strap);

    let cfg = LinkConfig { name_prefix: "Acme".into(), scan_duration_ms: 300, retry_delay_ms: 100, ..LinkConfig::default() };
    let failed = Rc::new(Cell::new(0));
    let fl = failed.clone();
    let ev = LinkEvents { on_connect_failed: Some(Box::new(move |_, _, _| fl.set(fl.get() + 1))), ..keep_all() };
    let link = Link::create(cfg, ev);
    link.set_remembered("C0:FF:EE:00:01:99"); // gone for good
    link.start(cx);
    verify!(pump_until(cx, 3000, || link.connected()));
    compare!(link.device_address(), strap.address());
    compare!(failed.get(), 3);
    compare!(link.remembered(), "C0:FF:EE:00:01:99"); // updating it is the app's job
    link.stop();
});

// remembered_attempts = 0 keeps the address-only loop: no scan while something is
// remembered (forgetting it is what lets the prefix scan run).
rdil_test_f!(Drain, link_remembered_attempts_zero_never_scans, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:01:06", "Acme HR 16");
    wire_strap(&strap);

    let cfg = LinkConfig { name_prefix: "Acme".into(), scan_duration_ms: 300, retry_delay_ms: 100, remembered_attempts: 0, ..LinkConfig::default() };
    let link = Link::create(cfg, keep_all());
    link.set_remembered("C0:FF:EE:00:01:98");
    link.start(cx);
    pump_for(cx, 800);
    verify!(!link.connected());
    verify!(!link.scanning());

    link.set_remembered("");
    verify!(pump_until(cx, 2000, || link.connected()));
    compare!(link.device_address(), strap.address());
    link.stop();
});

// A lost connection reconnects at once; retry_delay_ms only spaces failures.
rdil_test_f!(Drain, link_reconnects_at_once_after_a_loss, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:01:07", "Acme HR 17");
    wire_strap(&strap);

    let cfg = LinkConfig { name_prefix: "Acme".into(), retry_delay_ms: 5000, ..LinkConfig::default() };
    let link = Link::create(cfg, keep_all());
    link.set_remembered(&strap.address());
    link.start(cx);
    verify!(pump_until(cx, 1000, || link.connected()));
    strap.disconnect_now("out of range");
    verify!(pump_until(cx, 500, || !link.connected()));
    verify!(pump_until(cx, 1000, || link.connected())); // well inside the 5 s
    link.stop();
});

// LinkConfig::services: the scan only hears devices advertising Heart Rate, so a
// prefix-matching kettle heard first is never a candidate.
rdil_test_f!(Drain, link_scans_by_service, |f| {
    let cx = &mut f.cx;
    let kettle = Peripheral::new("C0:FF:EE:00:01:08", "Acme Kettle");
    kettle.add_characteristic("ffe0", "ffe1", rdil_bt::WRITE, b"");
    let strap = Peripheral::new("C0:FF:EE:00:01:09", "Acme HR 19");
    wire_strap(&strap);

    let cfg = LinkConfig { name_prefix: "Acme".into(), scan_duration_ms: 300, retry_delay_ms: 100, services: vec![HEART_RATE_SERVICE.into()], ..LinkConfig::default() };
    let readies = Rc::new(Cell::new(0));
    let r = readies.clone();
    let ev = LinkEvents {
        on_ready: Some(Box::new(move |_, _| {
            r.set(r.get() + 1);
            true
        })),
        ..LinkEvents::default()
    };
    let link = Link::create(cfg, ev);
    link.start(cx);
    verify!(pump_until(cx, 1000, || link.connected()));
    compare!(link.device_address(), strap.address());
    compare!(readies.get(), 1); // the kettle was never even tried
    link.stop();
});

// The fake's radio knobs: Bluetooth switched off ends the link with "bluetooth is off";
// switched back on, Link finds the strap again by itself.
rdil_test_f!(Drain, link_rides_out_bluetooth_switched_off, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:01:0A", "Acme HR 1A");
    wire_strap(&strap);

    let cfg = LinkConfig { name_prefix: "Acme".into(), scan_duration_ms: 300, retry_delay_ms: 100, ..LinkConfig::default() };
    let lost = Rc::new(RefCell::new(String::new()));
    let l = lost.clone();
    let ev = LinkEvents { on_disconnected: Some(Box::new(move |_, why| *l.borrow_mut() = why.to_string())), ..keep_all() };
    let link = Link::create(cfg, ev);
    link.set_remembered(&strap.address());
    link.start(cx);
    verify!(pump_until(cx, 1000, || link.connected()));

    fake::set_power(Power::Off);
    verify!(pump_until(cx, 500, || !lost.borrow().is_empty()));
    compare!(*lost.borrow(), "bluetooth is off");

    fake::set_power(Power::On);
    verify!(pump_until(cx, 2000, || link.connected()));
    link.stop();
});

// A refused permission: scans fail with "no permission" until the dialog (scripted with
// set_access_answer) grants it.
rdil_test_f!(Drain, refused_permission_until_the_dialog_grants_it, |f| {
    let cx = &mut f.cx;
    let strap = Peripheral::new("C0:FF:EE:00:01:0B", "Acme HR 1B");
    wire_strap(&strap);
    fake::set_access(false);
    fake::set_access_answer(true);
    verify!(!rdil_bt::has_access());

    let why = Rc::new(RefCell::new("-".to_string()));
    let w = why.clone();
    let opts = ScanOptions { duration_ms: 100, ..ScanOptions::default() };
    let _scan = rdil_bt::start_scan(cx, opts, Box::new(|_: &mut Cx, _: &Advert| {}), Box::new(move |_: &mut Cx, s: &str| *w.borrow_mut() = s.to_string()));
    verify!(pump_until(cx, 300, || *why.borrow() != "-"));
    compare!(*why.borrow(), "no permission");

    let granted = Rc::new(Cell::new(-1));
    let g = granted.clone();
    rdil_bt::request_access(cx, Box::new(move |_, ok| g.set(if ok { 1 } else { 0 })));
    verify!(pump_until(cx, 300, || granted.get() != -1));
    compare!(granted.get(), 1);
    verify!(rdil_bt::has_access());
});

rdil_test_f!(Drain, link_selector_lists_and_connects_now, |f| {
    let cx = &mut f.cx;
    let a = Peripheral::new("C0:FF:EE:00:01:04", "Acme HR 14");
    let b = Peripheral::new("C0:FF:EE:00:01:05", "Acme HR 15");
    wire_strap(&a);
    wire_strap(&b);

    let cfg = LinkConfig { name_prefix: "Acme".into(), scan_duration_ms: 300, retry_delay_ms: 100, ..LinkConfig::default() };
    let link = Link::create(cfg, keep_all());
    link.open_selector(cx);
    link.start(cx);
    verify!(pump_until(cx, 1000, || link.discovered().len() == 2));
    verify!(!link.connected()); // a selector never auto-connects
    link.connect_now(cx, &b.address());
    verify!(pump_until(cx, 1000, || link.connected()));
    compare!(link.device_address(), b.address());
    compare!(link.remembered(), ""); // remembering is the app's job
    link.stop();
});

rdil_test_main!();
