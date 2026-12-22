// rdil-bt on the phone (DIL's dil::bt on Android, through DilBluetooth.java), against a
// real peripheral: an app, the roaster the user has (service ffe0, characteristic
// ffe1, lines ending "\r"). Runs only with the Bluetooth permissions granted:
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs BtPhone -Grant BLUETOOTH_SCAN,BLUETOOTH_CONNECT
//
// The one write is the app's own harmless capability probe, "command_get_supports
// channels"; its reply arrives notified. Other devices' names are never printed.

use rdil_bt::{GattEvents, GattOptions, Power, ScanOptions, WriteType};
use rdil_test::*;
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The peripheral's name, lower case, or its first letters: RDIL_BT_TEST_DEVICE when the suite is
/// built. Without it the suite has no peripheral to look for and checks nothing.
const TARGET: &str = match option_env!("RDIL_BT_TEST_DEVICE") {
    Some(name) => name,
    None => "",
};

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

fn allowed() -> bool {
    if rdil_bt::has_access() {
        return true;
    }
    note!(format!("no Bluetooth permission ({:?}): skipped", rdil_bt::access_permissions()));
    false
}

/// The roaster's address, by a scan.
fn find(cx: &mut Cx) -> Option<String> {
    let found = Rc::new(RefCell::new(None::<String>));
    let stopped = Rc::new(RefCell::new(None::<String>));
    let heard = Rc::new(Cell::new(0));
    let (f, st, h) = (found.clone(), stopped.clone(), heard.clone());
    let scan = rdil_bt::start_scan(
        cx,
        ScanOptions { duration_ms: 20000, mode: rdil_bt::ScanMode::LowLatency, ..Default::default() },
        Box::new(move |_, a| {
            h.set(h.get() + 1);
            if f.borrow().is_none() && a.name.to_ascii_lowercase().starts_with(TARGET) {
                note!(format!("found {} at {} ({} dBm, services {:?})", a.name, a.address, a.rssi, a.services));
                *f.borrow_mut() = Some(a.address.clone());
            }
        }),
        Box::new(move |_, why| *st.borrow_mut() = Some(why.to_string())),
    );
    pump_until(cx, 21000, || found.borrow().is_some() || stopped.borrow().is_some());
    note!(format!("scan: {} adverts handed on, stopped {:?}", heard.get(), stopped.borrow()));
    scan.stop();
    let r = found.borrow().clone();
    r
}

rdil_test!(BtPhone, the_adapter, {
    if !allowed() {
        return;
    }
    compare!(rdil_bt::power(), Power::On);
    verify!(!rdil_bt::scan_needs_location_on());
    let paired = rdil_bt::paired();
    note!(format!("paired: {} device(s)", paired.len()));
    verify!(paired.iter().all(|d| d.address.len() == 17));
});

rdil_test!(BtPhone, the_roaster, {
    if !allowed() || TARGET.is_empty() {
        return;
    }
    let mut cx = Cx::new();
    let Some(address) = find(&mut cx) else {
        verify2!(false, format!("no {TARGET} heard in 20 s"));
        return;
    };
    let ready = Rc::new(Cell::new(false));
    let closed = Rc::new(RefCell::new(None::<String>));
    let notes = Rc::new(RefCell::new(Vec::<u8>::new()));
    let (r, c, n) = (ready.clone(), closed.clone(), notes.clone());
    let t0 = Instant::now();
    // an MTU asked for, as most apps do: the path between the services and on_ready
    let g = rdil_bt::connect_gatt(
        &mut cx,
        &address,
        GattOptions { mtu: 247, ..Default::default() },
        GattEvents {
            on_ready: Some(Box::new(move |_| r.set(true))),
            on_notify: Some(Box::new(move |_, _, _, v| n.borrow_mut().extend_from_slice(v))),
            on_closed: Some(Box::new(move |_, why| *c.borrow_mut() = Some(why.to_string()))),
        },
    );
    verify!(pump_until(&mut cx, 30000, || ready.get() || closed.borrow().is_some()));
    verify2!(ready.get(), format!("closed before ready: {:?}", closed.borrow()));
    note!(format!("ready in {} ms, mtu {}, {} services", t0.elapsed().as_millis(), g.mtu(), g.services().len()));
    verify!(g.mtu() > 23);
    let ch = g.find("ffe0", "ffe1");
    verify2!(ch.as_ref().is_some_and(|c| c.has(rdil_bt::NOTIFY)), format!("{:?}", g.services()));

    let sub = Rc::new(RefCell::new(None));
    let sb = sub.clone();
    g.subscribe(&mut cx, "ffe0", "ffe1", true, Box::new(move |_, o| *sb.borrow_mut() = Some(o.clone())));
    verify!(pump_until(&mut cx, 10000, || sub.borrow().is_some()));
    let o = sub.borrow().clone().unwrap();
    verify2!(o.ok, o.error);

    let wrote = Rc::new(RefCell::new(None));
    let w = wrote.clone();
    g.write(&mut cx, "ffe0", "ffe1", b"command_get_supports channels\r", WriteType::WithResponse, Box::new(move |_, o| *w.borrow_mut() = Some(o.clone())));
    verify!(pump_until(&mut cx, 10000, || wrote.borrow().is_some()));
    let o = wrote.borrow().clone().unwrap();
    verify2!(o.ok, o.error);
    verify!(pump_until(&mut cx, 5000, || notes.borrow().windows(4).any(|w| w == b"rsp:")));
    note!(format!("notified {:?}", String::from_utf8_lossy(&notes.borrow())));

    // the connection's signal strength (Android has it; Windows does not)
    let rssi = Rc::new(RefCell::new(None));
    let rs = rssi.clone();
    g.read_rssi(&mut cx, Box::new(move |_, o| *rs.borrow_mut() = Some(o.clone())));
    verify!(pump_until(&mut cx, 5000, || rssi.borrow().is_some()));
    let o = rssi.borrow().clone().unwrap();
    verify2!(o.ok && o.number < 0, format!("{o:?}"));
    note!(format!("rssi {} dBm", o.number));

    // a characteristic it lacks: refused at once
    let missing = Rc::new(RefCell::new(None));
    let m = missing.clone();
    g.read(&mut cx, "1234", "5678", Box::new(move |_, o| *m.borrow_mut() = Some(o.clone())));
    verify!(pump_until(&mut cx, 2000, || missing.borrow().is_some()));
    compare!(missing.borrow().as_ref().unwrap().error.clone(), "no such characteristic".to_string());

    // closed: nothing of it runs after
    let late = Rc::new(Cell::new(false));
    let l = late.clone();
    g.read_rssi(&mut cx, Box::new(move |_, _| l.set(true)));
    g.close();
    pump_until(&mut cx, 1500, || false);
    verify!(!late.get());
    verify!(closed.borrow().is_none());
    compare!(g.state(), rdil_bt::State::Closed);
});
