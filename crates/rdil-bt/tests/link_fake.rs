//! DIL's dil/bt/test/fake/link_fake_test.cpp: Link's idle loop and the fake's radio
//! knobs -- the remembered address's scan fallback, the immediate first reconnect,
//! on_connect_failed, the scan's service filter, the adapter switching off, the
//! permission refused. Every callback goes through the context's timers, so a case
//! drives time with pump_until(): run what is due, sleep 2 ms, repeat. Each test runs on
//! a thread of its own, so each has a radio of its own.

use rdil_bt::fake::{self, Peripheral};
use rdil_bt::{Advert, Gatt, GattEvents, GattOptions, Link, LinkConfig, LinkEvents, Power, ScanOptions};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const HR: &str = "180d";
const HRM: &str = "2a37";

fn radio() -> Cx {
    let mut cx = Cx::new();
    fake::use_fake(&mut cx);
    cx
}

fn pump_until(cx: &mut Cx, ms: u64, mut pred: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        rdil_core::post::run_posted(cx);
        rdil_core::timer::run_due_timers(cx);
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    pred()
}

fn pump_for(cx: &mut Cx, ms: u64) {
    pump_until(cx, ms, || false);
}

fn wire_hr(p: &Peripheral) {
    p.add_characteristic(HR, HRM, rdil_bt::NOTIFY, b"");
}

fn quick(prefix: &str) -> LinkConfig {
    LinkConfig { name_prefix: prefix.into(), scan_duration_ms: 200, retry_delay_ms: 50, ..Default::default() }
}

fn keep_all() -> LinkEvents {
    LinkEvents { on_ready: Some(Box::new(|_, _| true)), ..Default::default() }
}

// ---- the remembered address and its scan fallback ----

#[test]
fn remembered_falls_back_to_a_scan_after_n_failures() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:01", "Acme HR 1");
    wire_hr(&strap);
    let cfg = LinkConfig { remembered_attempts: 2, ..quick("Acme") };
    let failed_on_gone = Rc::new(Cell::new(0));
    let f = failed_on_gone.clone();
    let ev = LinkEvents {
        on_connect_failed: Some(Box::new(move |_, address, _| {
            if address == "C0:00:00:00:00:99" {
                f.set(f.get() + 1);
            }
        })),
        ..keep_all()
    };
    let link = Link::create(cfg, ev);
    link.set_remembered("C0:00:00:00:00:99"); // gone for good
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 2000, || link.connected()));
    assert_eq!(link.device_address(), strap.address()); // found by the fallback scan
    assert_eq!(failed_on_gone.get(), 2); // exactly N tries first
    assert_eq!(link.remembered(), "C0:00:00:00:00:99"); // remembering stays the app's
    link.stop();
}

#[test]
fn remembered_attempts_zero_never_scans() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:02", "Acme HR 2");
    wire_hr(&strap);
    let scans = Rc::new(Cell::new(0));
    let s = scans.clone();
    let ev = LinkEvents { on_scanning_changed: Some(Box::new(move |_| s.set(s.get() + 1))), ..keep_all() };
    let link = Link::create(LinkConfig { remembered_attempts: 0, ..quick("Acme") }, ev);
    link.set_remembered("C0:00:00:00:00:98");
    link.start(&mut cx);
    pump_for(&mut cx, 600);
    assert!(!link.connected());
    assert_eq!(scans.get(), 0);
    link.stop();
}

#[test]
fn fallback_scan_takes_the_remembered_address_whatever_its_name() {
    let mut cx = radio();
    // Its name matches no prefix: only its address makes it a candidate.
    let mine = Peripheral::new("C0:00:00:00:00:03", "zz-renamed");
    wire_hr(&mine);
    mine.set_connectable(false); // the first, direct attempt fails...
    let scanned = Rc::new(Cell::new(false));
    let link_slot: Rc<RefCell<Option<Rc<Link>>>> = Rc::new(RefCell::new(None));
    let (m2, sc, ls) = (mine.clone(), scanned.clone(), link_slot.clone());
    let ev = LinkEvents {
        on_connect_failed: Some(Box::new(move |_, _, _| m2.set_connectable(true))),
        on_scanning_changed: Some(Box::new(move |_| {
            if ls.borrow().as_ref().is_some_and(|l| l.scanning()) {
                sc.set(true);
            }
        })),
        ..keep_all()
    };
    let link = Rc::new(Link::create(LinkConfig { remembered_attempts: 1, ..quick("Acme") }, ev));
    *link_slot.borrow_mut() = Some(link.clone());
    link.set_remembered(&mine.address());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 2000, || link.connected())); // ...the scan round finds it by address
    assert!(scanned.get());
    assert_eq!(link.device_address(), mine.address());
    assert_eq!(link.device_name(), "zz-renamed");
    link.stop();
    link_slot.borrow_mut().take();
}

#[test]
fn a_rejected_remembered_device_counts_toward_the_fallback() {
    let mut cx = radio();
    let wrong = Peripheral::new("C0:00:00:00:00:04", "Lamp"); // no heart rate
    let strap = Peripheral::new("C0:00:00:00:00:05", "Acme HR 5");
    wire_hr(&strap);
    let ev = LinkEvents { on_ready: Some(Box::new(|_, g: Rc<dyn Gatt>| g.find(HR, HRM).is_some())), ..Default::default() };
    let link = Link::create(LinkConfig { remembered_attempts: 2, ..quick("Acme") }, ev);
    link.set_remembered(&wrong.address());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 2000, || link.connected()));
    assert_eq!(link.device_address(), strap.address());
    link.stop();
}

// ---- reconnecting after a loss ----

#[test]
fn reconnect_after_a_loss_is_immediate() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:06", "Acme HR 6");
    wire_hr(&strap);
    let lost = Rc::new(RefCell::new(Vec::<String>::new()));
    let l = lost.clone();
    // a long retry delay: a reconnect inside it is the immediate one
    let link = Link::create(LinkConfig { retry_delay_ms: 5000, ..quick("Acme") }, LinkEvents { on_disconnected: Some(Box::new(move |_, why| l.borrow_mut().push(why.into()))), ..keep_all() });
    link.set_remembered(&strap.address());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || link.connected()));
    strap.disconnect_now("out of range");
    assert!(pump_until(&mut cx, 500, || lost.borrow().len() == 1));
    assert_eq!(lost.borrow()[0], "out of range");
    assert!(pump_until(&mut cx, 1000, || link.connected()));
    link.stop();
}

#[test]
fn a_failed_first_reconnect_waits_retry_delay() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:07", "Acme HR 7");
    wire_hr(&strap);
    let failures = Rc::new(Cell::new(0));
    let f = failures.clone();
    // address only, so every attempt is a connect
    let cfg = LinkConfig { retry_delay_ms: 600, remembered_attempts: 0, ..quick("Acme") };
    let link = Link::create(cfg, LinkEvents { on_connect_failed: Some(Box::new(move |_, _, _| f.set(f.get() + 1))), ..keep_all() });
    link.set_remembered(&strap.address());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || link.connected()));
    strap.set_connectable(false);
    strap.disconnect_now("out of range");
    assert!(pump_until(&mut cx, 300, || failures.get() == 1)); // the immediate attempt, failed
    pump_for(&mut cx, 250);
    assert_eq!(failures.get(), 1); // and the next waits
    assert!(pump_until(&mut cx, 1500, || failures.get() == 2));
    link.stop();
}

#[test]
fn on_connect_failed_names_the_address_and_why() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:08", "Acme HR 8");
    wire_hr(&strap);
    strap.set_fail_next_connect(true);
    let got = Rc::new(RefCell::new((String::new(), String::new())));
    let g = got.clone();
    let link = Link::create(quick("Acme"), LinkEvents { on_connect_failed: Some(Box::new(move |_, a, w| *g.borrow_mut() = (a.into(), w.into()))), ..keep_all() });
    link.start(&mut cx);
    link.connect_now(&mut cx, &strap.address());
    assert!(pump_until(&mut cx, 1000, || !got.borrow().1.is_empty()));
    assert_eq!(got.borrow().0, strap.address());
    assert_eq!(got.borrow().1, "connection failed");
    assert!(pump_until(&mut cx, 2000, || link.connected())); // and it carried on
    link.stop();
}

// Review 2026-11-06b: connect_now() while connected ends the old link first.
#[test]
fn connect_now_while_connected_ends_the_old_link_first() {
    let mut cx = radio();
    let a = Peripheral::new("C0:00:00:00:00:13", "Acme HR 13");
    let b = Peripheral::new("C0:00:00:00:00:14", "Acme HR 14");
    wire_hr(&a);
    wire_hr(&b);
    let lost = Rc::new(RefCell::new(Vec::<String>::new()));
    let failed = Rc::new(RefCell::new(Vec::<String>::new()));
    let (l, f) = (lost.clone(), failed.clone());
    let ev = LinkEvents { on_disconnected: Some(Box::new(move |_, why| l.borrow_mut().push(why.into()))), on_connect_failed: Some(Box::new(move |_, addr, _| f.borrow_mut().push(addr.into()))), ..keep_all() };
    let link = Link::create(quick("Acme"), ev);
    link.set_remembered(&a.address());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || link.connected()));
    assert_eq!(link.device_address(), a.address());
    b.set_fail_next_connect(true);
    link.connect_now(&mut cx, &b.address());
    assert!(!link.connected()); // the attempt is not a connection
    assert!(link.gatt().is_none());
    assert_eq!(lost.borrow().len(), 1); // the old link said goodbye, once
    assert!(pump_until(&mut cx, 1000, || !failed.borrow().is_empty()));
    assert_eq!(failed.borrow()[0], b.address()); // a failed connect, not a second loss
    assert_eq!(lost.borrow().len(), 1);
    link.stop();
}

#[test]
fn a_rejected_candidate_is_not_a_connect_failure() {
    let mut cx = radio();
    let _lamp = Peripheral::new("C0:00:00:00:00:09", "Acme Lamp");
    let (failures, readies) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (f, r) = (failures.clone(), readies.clone());
    let ev = LinkEvents {
        on_ready: Some(Box::new(move |_, _| {
            r.set(r.get() + 1);
            false
        })),
        on_connect_failed: Some(Box::new(move |_, _, _| f.set(f.get() + 1))),
        ..Default::default()
    };
    let link = Link::create(quick("Acme"), ev);
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || readies.get() >= 1));
    assert_eq!(failures.get(), 0);
    link.stop();
}

// ---- scanning by service ----

#[test]
fn link_scans_by_service() {
    let mut cx = radio();
    // Both match the prefix; the kettle does not advertise Heart Rate.
    let kettle = Peripheral::new("C0:00:00:00:00:0A", "Acme Kettle");
    kettle.add_characteristic("ffe0", "ffe1", rdil_bt::WRITE, b"");
    let strap = Peripheral::new("C0:00:00:00:00:0B", "Acme HR B");
    wire_hr(&strap);
    let link = Link::create(LinkConfig { services: vec![HR.into()], ..quick("Acme") }, keep_all());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || link.connected()));
    assert_eq!(link.device_address(), strap.address());
    link.stop();
}

#[test]
fn selector_ignores_services_unless_asked() {
    let mut cx = radio();
    let kettle = Peripheral::new("C0:00:00:00:00:0C", "Kettle");
    kettle.add_characteristic("ffe0", "ffe1", rdil_bt::WRITE, b"");
    let strap = Peripheral::new("C0:00:00:00:00:0D", "Strap");
    wire_hr(&strap);
    let cfg = LinkConfig { services: vec![HR.into()], ..quick("") };
    let link = Link::create(cfg.clone(), keep_all());
    link.open_selector(&mut cx);
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || link.discovered().len() == 2));
    link.stop();
    let filtered = Link::create(LinkConfig { selector_uses_services: true, ..cfg }, keep_all());
    filtered.open_selector(&mut cx);
    filtered.start(&mut cx);
    pump_for(&mut cx, 150);
    assert_eq!(filtered.discovered().len(), 1);
    assert_eq!(filtered.discovered()[0].address, strap.address());
    filtered.stop();
}

#[test]
fn fake_scan_honours_the_service_filter() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:0E", "Strap");
    wire_hr(&strap);
    strap.add_characteristic("180f", "2a19", rdil_bt::READ, b""); // Battery: declared...
    let quiet = Peripheral::new("C0:00:00:00:00:0F", "Quiet");
    wire_hr(&quiet);
    quiet.set_advertised_services(&["180f"]); // ...but this one advertises only it
    let seen = Rc::new(RefCell::new(Vec::<Advert>::new()));
    let stopped = Rc::new(Cell::new(false));
    let (s, st) = (seen.clone(), stopped.clone());
    // any spelling of a short UUID
    let opts = ScanOptions { services: vec!["0x180D".into()], duration_ms: 100, ..Default::default() };
    let _scan = rdil_bt::start_scan(&mut cx, opts, Box::new(move |_, a| s.borrow_mut().push(a.clone())), Box::new(move |_, _| st.set(true)));
    assert!(pump_until(&mut cx, 500, || stopped.get()));
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].address, strap.address());
    assert_eq!(seen[0].services.len(), 2); // everything it declared
    assert_eq!(seen[0].services[0], rdil_bt::uuid(HR));
}

// ---- the adapter switching off, and permissions ----

#[test]
fn power_off_ends_scans_and_connections() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:10", "Strap");
    wire_hr(&strap);
    let heard = Rc::new(RefCell::new(Vec::<Power>::new()));
    let h = heard.clone();
    rdil_bt::on_power_changed(&mut cx, Some(Box::new(move |_, p| h.borrow_mut().push(p))));
    let opts = ScanOptions { duration_ms: 0, ..Default::default() };
    let scan_why = Rc::new(RefCell::new("-".to_string()));
    let sw = scan_why.clone();
    let scan = rdil_bt::start_scan(&mut cx, opts.clone(), Box::new(|_, _| {}), Box::new(move |_, w| *sw.borrow_mut() = w.into()));
    let closed_why = Rc::new(RefCell::new("-".to_string()));
    let ready = Rc::new(Cell::new(false));
    let (cw, rd) = (closed_why.clone(), ready.clone());
    let _gatt = rdil_bt::connect_gatt(&mut cx, &strap.address(), GattOptions::default(), GattEvents { on_ready: Some(Box::new(move |_| rd.set(true))), on_closed: Some(Box::new(move |_, w| *cw.borrow_mut() = w.into())), ..Default::default() });
    assert!(pump_until(&mut cx, 500, || ready.get()));
    fake::set_power(Power::Off);
    assert_eq!(rdil_bt::power(), Power::Off);
    assert!(pump_until(&mut cx, 500, || *scan_why.borrow() != "-" && *closed_why.borrow() != "-" && !heard.borrow().is_empty()));
    assert_eq!(*scan_why.borrow(), "bluetooth is off");
    assert_eq!(*closed_why.borrow(), "bluetooth is off");
    assert_eq!(heard.borrow().last(), Some(&Power::Off));
    assert!(!scan.running());
    // while off, a new scan fails on the next frame with the same words
    let again = Rc::new(RefCell::new("-".to_string()));
    let a = again.clone();
    let _s2 = rdil_bt::start_scan(&mut cx, opts, Box::new(|_, _| {}), Box::new(move |_, w| *a.borrow_mut() = w.into()));
    assert!(pump_until(&mut cx, 200, || *again.borrow() != "-"));
    assert_eq!(*again.borrow(), "bluetooth is off");
    rdil_bt::on_power_changed(&mut cx, None);
}

#[test]
fn request_power_on_follows_the_scripted_answer() {
    let mut cx = radio();
    let heard = Rc::new(RefCell::new(Vec::<Power>::new()));
    let h = heard.clone();
    rdil_bt::on_power_changed(&mut cx, Some(Box::new(move |_, p| h.borrow_mut().push(p))));
    fake::set_power(Power::Off);
    assert!(pump_until(&mut cx, 200, || heard.borrow().len() == 1));
    fake::set_power_on_answer(false); // "Deny"
    assert!(rdil_bt::request_power_on(&mut cx));
    pump_for(&mut cx, 100);
    assert_eq!(rdil_bt::power(), Power::Off);
    fake::set_power_on_answer(true); // "Allow"
    assert!(rdil_bt::request_power_on(&mut cx));
    assert!(pump_until(&mut cx, 500, || rdil_bt::power() == Power::On && heard.borrow().len() == 3));
    assert_eq!(heard.borrow()[1], Power::TurningOn);
    assert_eq!(heard.borrow()[2], Power::On);
    rdil_bt::on_power_changed(&mut cx, None);
}

#[test]
fn refused_permission_fails_scans_until_granted() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:11", "Strap");
    wire_hr(&strap);
    fake::set_access(false);
    assert!(!rdil_bt::has_access());
    assert_eq!(rdil_bt::access_permissions().len(), 2);
    let opts = ScanOptions { duration_ms: 100, ..Default::default() };
    let why = Rc::new(RefCell::new("-".to_string()));
    let w = why.clone();
    let _scan = rdil_bt::start_scan(&mut cx, opts.clone(), Box::new(|_, _| {}), Box::new(move |_, x| *w.borrow_mut() = x.into()));
    assert!(pump_until(&mut cx, 200, || *why.borrow() != "-"));
    assert_eq!(*why.borrow(), "no permission");
    let closed = Rc::new(RefCell::new("-".to_string()));
    let c = closed.clone();
    let _gatt = rdil_bt::connect_gatt(&mut cx, &strap.address(), GattOptions::default(), GattEvents { on_closed: Some(Box::new(move |_, x| *c.borrow_mut() = x.into())), ..Default::default() });
    assert!(pump_until(&mut cx, 200, || *closed.borrow() != "-"));
    assert_eq!(*closed.borrow(), "no permission");
    let answer = Rc::new(Cell::new(-1));
    fake::set_access_answer(false); // the dialog: "Don't allow"
    let a = answer.clone();
    rdil_bt::request_access(&mut cx, Box::new(move |_, g| a.set(i32::from(g))));
    assert!(pump_until(&mut cx, 200, || answer.get() != -1));
    assert_eq!(answer.get(), 0);
    assert!(!rdil_bt::has_access());
    answer.set(-1);
    fake::set_access_answer(true); // "Allow"
    let a = answer.clone();
    rdil_bt::request_access(&mut cx, Box::new(move |_, g| a.set(i32::from(g))));
    assert!(pump_until(&mut cx, 200, || answer.get() != -1));
    assert_eq!(answer.get(), 1);
    assert!(rdil_bt::has_access());
    let found = Rc::new(Cell::new(0));
    let f = found.clone();
    let _s2 = rdil_bt::start_scan(&mut cx, opts, Box::new(move |_, _| f.set(f.get() + 1)), Box::new(|_, _| {}));
    assert!(pump_until(&mut cx, 300, || found.get() == 1));
}

#[test]
fn link_rides_out_a_power_cycle() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:12", "Acme HR 12");
    wire_hr(&strap);
    let lost = Rc::new(RefCell::new(String::new()));
    let l = lost.clone();
    let link = Link::create(quick("Acme"), LinkEvents { on_disconnected: Some(Box::new(move |_, why| *l.borrow_mut() = why.into())), ..keep_all() });
    link.set_remembered(&strap.address());
    link.start(&mut cx);
    assert!(pump_until(&mut cx, 1000, || link.connected()));
    fake::set_power(Power::Off);
    assert!(pump_until(&mut cx, 500, || !lost.borrow().is_empty()));
    assert_eq!(*lost.borrow(), "bluetooth is off");
    pump_for(&mut cx, 300); // retries while off fail, quietly
    assert!(!link.connected());
    fake::set_power(Power::On);
    assert!(pump_until(&mut cx, 2000, || link.connected()));
    link.stop();
}

// ---- the GATT operations themselves (beyond DIL's file: the fake's own surface) ----

#[test]
fn gatt_reads_writes_and_notifies() {
    let mut cx = radio();
    let strap = Peripheral::new("C0:00:00:00:00:20", "Strap");
    strap.add_characteristic(HR, HRM, rdil_bt::NOTIFY | rdil_bt::READ, b"\x00\x48");
    strap.add_characteristic("ffe0", "ffe1", rdil_bt::WRITE | rdil_bt::WRITE_NO_RESPONSE, b"");
    let notes = Rc::new(RefCell::new(Vec::<(String, Vec<u8>)>::new()));
    let ready = Rc::new(Cell::new(false));
    let (n, r) = (notes.clone(), ready.clone());
    let g = rdil_bt::connect_gatt(&mut cx, &strap.address(), GattOptions { mtu: 247, ..Default::default() }, GattEvents { on_ready: Some(Box::new(move |_| r.set(true))), on_notify: Some(Box::new(move |_, _, c, v| n.borrow_mut().push((c.into(), v.to_vec())))), ..Default::default() });
    assert!(pump_until(&mut cx, 500, || ready.get()));
    assert_eq!(g.mtu(), 247);
    assert_eq!(g.services().len(), 2);
    assert!(g.find("0x180D", "2A37").is_some_and(|c| c.has(rdil_bt::NOTIFY)));
    assert!(g.find(HR, "ffff").is_none());
    let read = Rc::new(RefCell::new(None));
    let rr = read.clone();
    g.read(&mut cx, HR, HRM, Box::new(move |_, o| *rr.borrow_mut() = Some(o.clone())));
    assert!(read.borrow().is_none(), "never inside the call");
    assert!(pump_until(&mut cx, 200, || read.borrow().is_some()));
    assert_eq!(read.borrow().as_ref().unwrap().value, b"\x00\x48");
    let wrote = Rc::new(Cell::new(0));
    let w = wrote.clone();
    g.write(&mut cx, "ffe0", "ffe1", b"AT", rdil_bt::WriteType::NoResponse, Box::new(move |_, o| w.set(if o.ok { 1 } else { 2 })));
    let w = wrote.clone();
    g.write(&mut cx, "ffe0", "nope", b"AT", rdil_bt::WriteType::Default, Box::new(move |_, o| {
        assert_eq!(o.error, "no such characteristic");
        w.set(w.get() + 10)
    }));
    assert!(pump_until(&mut cx, 200, || wrote.get() == 11));
    let log = strap.write_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].value, b"AT");
    assert!(!log[0].with_response);
    // not subscribed: a notify goes nowhere
    strap.notify(HR, HRM, b"\x00\x50");
    pump_for(&mut cx, 20);
    assert!(notes.borrow().is_empty());
    let subbed = Rc::new(Cell::new(false));
    let s = subbed.clone();
    g.subscribe(&mut cx, HR, HRM, true, Box::new(move |_, o| s.set(o.ok)));
    assert!(pump_until(&mut cx, 200, || subbed.get()));
    assert!(strap.is_subscribed(HR, HRM));
    strap.notify(HR, HRM, b"\x00\x51");
    assert!(pump_until(&mut cx, 200, || notes.borrow().len() == 1));
    assert_eq!(notes.borrow()[0], (rdil_bt::uuid(HRM), b"\x00\x51".to_vec()));
    // closed: no callback of it runs again
    let late = Rc::new(Cell::new(false));
    let l = late.clone();
    g.read(&mut cx, HR, HRM, Box::new(move |_, _| l.set(true)));
    g.close();
    pump_for(&mut cx, 30);
    assert!(!late.get());
    // the peripheral dropped while connected: "peripheral gone"
    let closed = Rc::new(RefCell::new(String::new()));
    let c = closed.clone();
    let p2 = Peripheral::new("C0:00:00:00:00:21", "Two");
    let ready2 = Rc::new(Cell::new(false));
    let r2 = ready2.clone();
    let _g2 = rdil_bt::connect_gatt(&mut cx, &p2.address(), GattOptions::default(), GattEvents { on_ready: Some(Box::new(move |_| r2.set(true))), on_closed: Some(Box::new(move |_, w| *c.borrow_mut() = w.into())), ..Default::default() });
    assert!(pump_until(&mut cx, 200, || ready2.get()));
    drop(p2);
    assert!(pump_until(&mut cx, 200, || !closed.borrow().is_empty()));
    assert_eq!(*closed.borrow(), "peripheral gone");
}
