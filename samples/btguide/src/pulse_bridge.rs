//! The bridge: PulseLink and SerialLink on one side, the `Ble` global (pulse.dil) on the
//! other (DIL's src/pulse_bridge.cpp). Every event lands on the frame thread, so each one
//! simply calls the global's setters; a setter that does not change the value costs nothing
//! downstream.

use super::device_store::settings_store;
use super::pulse_link::{Phase, PulseEvents, PulseLink, phase_name};
use super::serial_link::{SerialEvents, SerialLink};
use crate::pulse::{Ble, PairedDevice, Strap};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static LINK: RefCell<Option<Rc<PulseLink>>> = const { RefCell::new(None) };
    static SERIAL: RefCell<Option<Rc<SerialLink>>> = const { RefCell::new(None) };
}

fn link() -> Rc<PulseLink> {
    LINK.with_borrow_mut(|l| {
        l.get_or_insert_with(|| {
            let ev = PulseEvents {
                on_changed: Some(Box::new(publish)),
                on_heart_rate: Some(Box::new(|cx: &mut Cx, hr| {
                    Ble::set_bpm(cx, hr.bpm);
                    Ble::set_contact(cx, !hr.contact_supported || hr.contact);
                    if let Some(&rr) = hr.rr_ms.last() {
                        Ble::set_rr_ms(cx, rr);
                    }
                    let beats = Ble::beats(cx);
                    Ble::set_beats(cx, beats + 1);
                })),
                on_battery: Some(Box::new(|cx: &mut Cx, percent| Ble::set_battery(cx, percent))),
                on_location: Some(Box::new(|cx: &mut Cx, w: &str| Ble::set_location(cx, w.to_string()))),
                on_maker: Some(Box::new(|cx: &mut Cx, m: &str| Ble::set_maker(cx, m.to_string()))),
            };
            // Built on first use, after the settings file is open.
            PulseLink::new(settings_store(), ev)
        })
        .clone()
    })
}

/// Everything Ble shows about the BLE side, copied from the link.
fn publish(cx: &mut Cx) {
    let l = link();
    // pulse_link::Phase and the .dil's Phase list the same values in the same order.
    let phase = match l.phase() {
        Phase::Off => crate::pulse::Phase::Off,
        Phase::NoAccess => crate::pulse::Phase::NoAccess,
        Phase::Idle => crate::pulse::Phase::Idle,
        Phase::Connecting => crate::pulse::Phase::Connecting,
        Phase::Connected => crate::pulse::Phase::Connected,
        Phase::Waiting => crate::pulse::Phase::Waiting,
    };
    Ble::set_phase(cx, phase);
    Ble::set_status(cx, phase_name(l.phase()).to_string());
    Ble::set_scanning(cx, l.scanning());
    let (name, address) = (l.device_name(), l.device_address());
    Ble::set_device_name(cx, if name.is_empty() { address.clone() } else { name });
    Ble::set_device_address(cx, address);
    let saved = l.saved();
    Ble::set_saved_address(cx, saved.address.clone());
    Ble::set_saved_name(cx, if saved.name.is_empty() { saved.address.clone() } else { saved.name.clone() });
    Ble::set_bound(cx, saved.bound);
    Ble::set_error(cx, l.last_error());
    let rows: Vec<Strap> = l
        .found()
        .into_iter()
        .map(|f| Strap { name: if f.name.is_empty() { "(no name)".to_string() } else { f.name }, address: f.address, rssi: f.rssi, saved: f.saved })
        .collect();
    Ble::set_found(cx, rows); // a list is one value: the setter compares it whole
    if l.phase() != Phase::Connected {
        Ble::set_bpm(cx, 0);
        Ble::set_battery(cx, -1);
    }
}

fn show_access(cx: &mut Cx) {
    Ble::set_access(cx, rdil_bt::has_access());
    Ble::set_location_off(cx, rdil_bt::scan_needs_location_on());
}

// ---- Classic ----

fn serial_log(cx: &mut Cx, line: &str) {
    let mut text = format!("{}{line}\n", Ble::serial_log(cx));
    if text.len() > 4000 {
        let mut cut = text.len() - 4000;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        text.drain(..cut);
    }
    Ble::set_serial_log(cx, text);
}

fn serial() -> Rc<SerialLink> {
    SERIAL.with_borrow_mut(|s| {
        s.get_or_insert_with(|| {
            SerialLink::new(SerialEvents {
                on_state: Some(Box::new(|cx: &mut Cx, s: &str| {
                    Ble::set_serial_state(cx, s.to_string());
                    serial_log(cx, &format!("-- {s}"));
                })),
                on_line: Some(Box::new(|cx: &mut Cx, line: &str| serial_log(cx, &format!("< {line}")))),
            })
        })
        .clone()
    })
}

// ---- the adapter and the permissions ----

/// Once, from the root's Component.onCompleted.
pub fn start(cx: &mut Cx) {
    Ble::set_power(cx, rdil_bt::power_name(rdil_bt::power()).to_string());
    show_access(cx);
    rdil_bt::on_power_changed(
        cx,
        Some(Box::new(|cx: &mut Cx, p| {
            Ble::set_power(cx, rdil_bt::power_name(p).to_string());
            link().power_changed(cx, p);
        })),
    );
    link().start(cx);
}

pub fn request_access(cx: &mut Cx) {
    rdil_bt::request_access(
        cx,
        Box::new(|cx: &mut Cx, granted| {
            show_access(cx);
            if granted {
                link().start(cx); // NoAccess -> connect to the remembered strap, if any
            }
        }),
    );
}

pub fn power_on(cx: &mut Cx) {
    if !rdil_bt::request_power_on(cx) {
        Ble::set_error(cx, "could not ask to turn Bluetooth on".to_string());
    }
}

/// The root's onActivated.
pub fn app_activated(cx: &mut Cx) {
    // Back from Settings: a permission or the adapter may have changed.
    show_access(cx);
    if link().phase() == Phase::NoAccess && rdil_bt::has_access() {
        link().start(cx);
    }
    link().retry_now(cx);
}

// ---- BLE ----

pub fn scan(cx: &mut Cx) {
    link().scan(cx);
}
pub fn stop_scan(cx: &mut Cx) {
    link().stop_scan(cx);
}
pub fn connect(cx: &mut Cx, address: &str) {
    link().connect(cx, address);
}
pub fn disconnect(cx: &mut Cx) {
    link().disconnect(cx);
}
pub fn reconnect(cx: &mut Cx) {
    let saved = link().saved();
    if !saved.empty() {
        link().connect(cx, &saved.address);
    }
}
pub fn forget(cx: &mut Cx) {
    link().forget(cx);
}
pub fn set_bound(cx: &mut Cx, on: bool) {
    link().set_bound(cx, on);
}
pub fn reset_energy(cx: &mut Cx) {
    link().reset_energy(cx);
}
pub fn read_battery(cx: &mut Cx) {
    link().read_battery(cx);
}

// ---- Classic ----

pub fn list_paired(cx: &mut Cx) {
    let rows: Vec<PairedDevice> = SerialLink::paired_devices()
        .into_iter()
        .map(|d| PairedDevice { name: if d.name.is_empty() { d.address.clone() } else { d.name }, address: d.address })
        .collect();
    Ble::set_paired(cx, rows);
}
pub fn serial_connect(cx: &mut Cx, address: &str, secure: bool) {
    serial().connect(cx, address, secure);
}
pub fn serial_send(cx: &mut Cx, text: &str) {
    if serial().send_line(text) {
        serial_log(cx, &format!("> {text}"));
    } else {
        serial_log(cx, "-- not connected");
    }
}
pub fn serial_close(cx: &mut Cx) {
    serial().close(cx);
}
