//! rdil-bt's Windows radio (WinRT) on this machine.
//!
//! - power_watch (always; DIL's tests/desktop-system/bt_win32_test.cpp): on_power_changed
//!   polls on a timer, a second call replaces the poll, None stops it.
//! - a_real_peripheral (RDIL_BT_DEVICE=<name prefix>): a scan finds it, a GATT link
//!   connects, discovers, reads the PDU size, subscribes, and with RDIL_BT_PROBE=<line>
//!   writes that line (an app's harmless capability probe) and waits for the
//!   notified reply; then closes, and nothing of it runs after.
//! - with RDIL_BT_POWER=1 as well: the radio switched off (the listener hears Off, a scan
//!   fails, the link closes) and on again.
//!
//! Prints the target's address and the numbers only, never other devices' names.
//!
//!   $env:RDIL_BT_DEVICE='an app'; $env:RDIL_BT_PROBE='command_get_supports channels'
//!   cargo test -p rdil-bt --test windows_radio -- --nocapture --test-threads=1

#![cfg(windows)]

use rdil_bt::{GattEvents, GattOptions, Power, ScanOptions};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

fn pump_until(cx: &mut Cx, ms: u64, mut pred: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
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

#[test]
fn power_watch() {
    let mut cx = Cx::new();
    println!("power: {}", rdil_bt::power_name(rdil_bt::power()));
    assert!(!rdil_bt::win::watching(), "no poll to begin with");
    // the paired LE devices: addresses only, never names
    let paired = rdil_bt::paired();
    println!("paired LE devices: {} {:?}", paired.len(), paired.iter().map(|d| d.address.clone()).collect::<Vec<_>>());
    assert!(paired.iter().all(|d| d.address.len() == 17 && d.address.split(':').count() == 6 && d.kind == rdil_bt::Kind::Le), "{paired:?}");
    rdil_bt::on_power_changed(&mut cx, Some(Box::new(|_, _| {})));
    assert!(rdil_bt::win::watching(), "listening polls");
    let timers = rdil_core::TimerHost::timers(&mut cx).len();
    rdil_bt::on_power_changed(&mut cx, Some(Box::new(|_, _| {})));
    assert_eq!(rdil_core::TimerHost::timers(&mut cx).len(), timers, "a second listener replaces the poll");
    rdil_bt::on_power_changed(&mut cx, None);
    assert!(!rdil_bt::win::watching(), "none stops it");
    assert_eq!(rdil_core::TimerHost::timers(&mut cx).len(), timers - 1);
}

fn wanted() -> Option<String> {
    std::env::var("RDIL_BT_DEVICE").ok().filter(|v| !v.is_empty())
}

/// Scans until a device whose name starts with `prefix` is heard: its address.
fn find(cx: &mut Cx, prefix: &str) -> Option<String> {
    let found = Rc::new(RefCell::new(None::<String>));
    let heard = Rc::new(Cell::new(0));
    let stopped = Rc::new(RefCell::new(None::<String>));
    let (f, h, st, p) = (found.clone(), heard.clone(), stopped.clone(), prefix.to_ascii_lowercase());
    let scan = rdil_bt::start_scan(
        cx,
        ScanOptions { duration_ms: 20000, ..Default::default() },
        Box::new(move |_, a| {
            h.set(h.get() + 1);
            if f.borrow().is_none() && a.name.to_ascii_lowercase().starts_with(&p) {
                println!("found {} at {} ({} dBm, connectable {}, services {:?})", a.name, a.address, a.rssi, a.connectable, a.services);
                *f.borrow_mut() = Some(a.address.clone());
            }
        }),
        Box::new(move |_, why| *st.borrow_mut() = Some(why.to_string())),
    );
    let ok = pump_until(cx, 21000, || found.borrow().is_some() || stopped.borrow().is_some());
    println!("scan: {} adverts handed on, running {}, stopped {:?}", heard.get(), scan.running(), stopped.borrow());
    scan.stop();
    if !ok {
        return None;
    }
    found.borrow().clone()
}

#[test]
fn a_real_peripheral() {
    let Some(prefix) = wanted() else {
        println!("RDIL_BT_DEVICE not set: no real device tried");
        return;
    };
    let mut cx = Cx::new();
    assert_eq!(rdil_bt::power(), Power::On, "the radio is on");
    let address = find(&mut cx, &prefix).unwrap_or_else(|| panic!("no device named {prefix}* heard in 20 s"));

    // ---- GATT ----
    let ready = Rc::new(Cell::new(false));
    let closed = Rc::new(RefCell::new(None::<String>));
    let notes = Rc::new(RefCell::new(Vec::<u8>::new()));
    let (r, c, n) = (ready.clone(), closed.clone(), notes.clone());
    let t0 = Instant::now();
    let g = rdil_bt::connect_gatt(
        &mut cx,
        &address,
        GattOptions::default(),
        GattEvents {
            on_ready: Some(Box::new(move |_| r.set(true))),
            on_notify: Some(Box::new(move |_, _, _, v| n.borrow_mut().extend_from_slice(v))),
            on_closed: Some(Box::new(move |_, why| *c.borrow_mut() = Some(why.to_string()))),
        },
    );
    assert!(pump_until(&mut cx, 30000, || ready.get() || closed.borrow().is_some()), "neither ready nor closed in 30 s");
    assert!(ready.get(), "closed before ready: {:?}", closed.borrow());
    println!("ready in {} ms, state {:?}, mtu {}", t0.elapsed().as_millis(), g.state(), g.mtu());
    for s in g.services() {
        println!("  service {}", s.uuid);
        for ch in &s.characteristics {
            println!("    {} props 0x{:02x}", ch.uuid, ch.properties);
        }
    }
    let rssi = Rc::new(RefCell::new(None));
    let rs = rssi.clone();
    g.read_rssi(&mut cx, Box::new(move |_, o| *rs.borrow_mut() = Some(o.clone())));
    assert!(pump_until(&mut cx, 500, || rssi.borrow().is_some()));
    assert!(rssi.borrow().as_ref().unwrap().error.contains("not available on Windows"));

    // the roaster's serial characteristic, if it is one (an app's ffe0/ffe1)
    let (svc, chr) = ("ffe0", "ffe1");
    if let Some(ch) = g.find(svc, chr) {
        assert!(ch.has(rdil_bt::NOTIFY), "ffe1 notifies");
        let sub = Rc::new(RefCell::new(None));
        let sb = sub.clone();
        g.subscribe(&mut cx, svc, chr, true, Box::new(move |_, o| *sb.borrow_mut() = Some(o.clone())));
        assert!(pump_until(&mut cx, 10000, || sub.borrow().is_some()));
        let o = sub.borrow().clone().unwrap();
        assert!(o.ok, "subscribe: {}", o.error);
        println!("subscribed");
        if let Ok(line) = std::env::var("RDIL_BT_PROBE") {
            notes.borrow_mut().clear();
            let wrote = Rc::new(RefCell::new(None));
            let w = wrote.clone();
            let bytes = format!("{line}\r");
            g.write(&mut cx, svc, chr, bytes.as_bytes(), rdil_bt::WriteType::WithResponse, Box::new(move |_, o| *w.borrow_mut() = Some(o.clone())));
            assert!(pump_until(&mut cx, 10000, || wrote.borrow().is_some()));
            let o = wrote.borrow().clone().unwrap();
            assert!(o.ok, "write: {}", o.error);
            // the reply, notified (an app's lines end with \r or \n)
            let got = pump_until(&mut cx, 5000, || notes.borrow().iter().any(|&b| b == b'\n' || b == b'\r'));
            println!("wrote {line:?}; notified {:?}", String::from_utf8_lossy(&notes.borrow()));
            assert!(got, "no reply notified in 5 s");
        }
        // a read of a characteristic the device has, whatever it answers
        let read = Rc::new(RefCell::new(None));
        let rd = read.clone();
        g.read(&mut cx, svc, chr, Box::new(move |_, o| *rd.borrow_mut() = Some(o.clone())));
        assert!(pump_until(&mut cx, 10000, || read.borrow().is_some()));
        let o = read.borrow().clone().unwrap();
        println!("read ffe1: ok {} ({} bytes) {}", o.ok, o.value.len(), o.error);
    }
    let missing = Rc::new(RefCell::new(None));
    let m = missing.clone();
    g.read(&mut cx, "1234", "5678", Box::new(move |_, o| *m.borrow_mut() = Some(o.clone())));
    assert!(pump_until(&mut cx, 2000, || missing.borrow().is_some()));
    assert_eq!(missing.borrow().as_ref().unwrap().error, "no such characteristic");

    // ---- the radio off and on (RDIL_BT_POWER=1) ----
    if std::env::var("RDIL_BT_POWER").as_deref() == Ok("1") {
        let heard = Rc::new(RefCell::new(Vec::<Power>::new()));
        let h = heard.clone();
        rdil_bt::on_power_changed(&mut cx, Some(Box::new(move |_, p| h.borrow_mut().push(p))));
        assert!(rdil_sys::ble::in_mta(|| rdil_sys::ble::set_radio(false)), "the radio would not switch off");
        assert!(pump_until(&mut cx, 8000, || heard.borrow().contains(&Power::Off)), "Off never heard: {:?}", heard.borrow());
        assert!(pump_until(&mut cx, 15000, || closed.borrow().is_some()), "the link did not close with the radio off");
        println!("radio off: heard {:?}, link closed {:?}", heard.borrow(), closed.borrow());
        assert_eq!(closed.borrow().as_deref(), Some("bluetooth is off"));
        let why = Rc::new(RefCell::new(None::<String>));
        let wy = why.clone();
        let _s = rdil_bt::start_scan(&mut cx, ScanOptions { duration_ms: 3000, ..Default::default() }, Box::new(|_, _| {}), Box::new(move |_, w| *wy.borrow_mut() = Some(w.to_string())));
        assert!(pump_until(&mut cx, 5000, || why.borrow().is_some()));
        println!("a scan with the radio off: {:?}", why.borrow());
        assert_eq!(why.borrow().as_deref(), Some("bluetooth is off"));
        assert!(rdil_bt::request_power_on(&mut cx), "request_power_on");
        assert!(pump_until(&mut cx, 10000, || heard.borrow().last() == Some(&Power::On)), "On never heard: {:?}", heard.borrow());
        println!("radio on again: heard {:?}", heard.borrow());
        rdil_bt::on_power_changed(&mut cx, None);
        // and the device again, once the radio has settled
        assert!(find(&mut cx, &prefix).is_some(), "not heard again after the radio came back");
        return;
    }

    // ---- closed: nothing of it runs after ----
    let late = Rc::new(Cell::new(false));
    let l = late.clone();
    g.read(&mut cx, svc, chr, Box::new(move |_, _| l.set(true)));
    g.close();
    pump_until(&mut cx, 1000, || false);
    assert!(!late.get(), "an answer after close()");
    assert!(closed.borrow().is_none(), "on_closed after close()");
    assert_eq!(g.state(), rdil_bt::State::Closed);
}
