//! rdil-bt: Bluetooth, BLE central (scan, GATT client) and Classic RFCOMM (DIL's dil/bt;
//! the facade's `bluetooth` feature).
//!
//! What an app that talks to a gadget needs: find it, connect, and exchange bytes.
//!
//! ```text
//! // BLE: a heart-rate strap
//! let scan = rdil_bt::start_scan(cx, ScanOptions::default(), Box::new(|cx, a| ...), Box::new(|cx, why| ...));
//! let dev = rdil_bt::connect_gatt(cx, "AA:BB:..", GattOptions::default(), GattEvents { on_ready: .., .. });
//! dev.subscribe(cx, "180d", "2a37", true, Box::new(|cx, r| ...));
//! ```
//!
//! Threads: every call is the frame thread's, and every callback runs there, never
//! inside the call that caused it. Lifetimes: the Rc a start/connect returns is what
//! keeps it alive; dropping the last one closes it, as close() does, and after close()
//! no callback of it runs again -- not even on_closed.
//!
//! UUIDs are strings, and a short one ("180d", "0x2A37") means the Bluetooth base UUID's
//! 16- or 32-bit form; what comes back is always the full lower-case form ([`uuid`]).
//!
//! Backends: the scriptable fake ([`fake`], once a test calls `fake::use_fake`), else the
//! platform's: Android's, Windows' WinRT, Linux's BlueZ ([`bluez`]), the Mac's CoreBluetooth
//! ([`apple`]). Where there is none,
//! power() says Unsupported and every start or connect fails on the next frame with
//! "unsupported".

// the event structs spell their handlers out, the way DIL's headers do
#![allow(clippy::type_complexity)]

pub mod fake;
pub mod filter;
pub mod link;
mod none;
#[cfg(windows)]
pub mod win;
#[cfg(target_os = "android")]
mod android;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod bluez;
#[cfg(target_os = "macos")]
pub mod apple;
#[cfg(windows)]
use win as radio;
#[cfg(target_os = "android")]
use android as radio;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use bluez as radio;
#[cfg(target_os = "macos")]
use apple as radio;
#[cfg(not(any(windows, target_os = "android", target_os = "linux", target_os = "macos")))]
use none as radio;

pub use link::{Link, LinkConfig, LinkEvents};

use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

/// The adapter's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// no Bluetooth on this device (or this platform)
    Unsupported,
    Off,
    TurningOn,
    On,
    TurningOff,
}

pub fn power_name(p: Power) -> &'static str {
    match p {
        Power::Unsupported => "unsupported",
        Power::Off => "off",
        Power::TurningOn => "turning on",
        Power::On => "on",
        Power::TurningOff => "turning off",
    }
}

/// "0000180d-0000-1000-8000-00805f9b34fb" for "180d", "0x180D" or the full form in any
/// case. Anything that is not a UUID comes back lower-cased.
pub fn uuid(input: &str) -> String {
    let mut s: String = input.chars().filter(|c| !matches!(c, ' ' | '\t' | '{' | '}')).map(|c| c.to_ascii_lowercase()).collect();
    if s.len() > 2 && s.starts_with("0x") {
        s.drain(..2);
    }
    let hex = !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit());
    const BASE: &str = "-0000-1000-8000-00805f9b34fb";
    match s.len() {
        4 if hex => format!("0000{s}{BASE}"),
        8 if hex => format!("{s}{BASE}"),
        _ => s,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Unknown,
    Classic,
    Le,
    Dual,
}

/// A device the phone knows, or one discovery found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// "00:11:22:AA:BB:CC"
    pub address: String,
    /// may be empty
    pub name: String,
    pub kind: Kind,
    /// dBm, 0 when not known (paired())
    pub rssi: i32,
}

/// One advertisement heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advert {
    pub address: String,
    /// from the advert, else the system's; may be empty
    pub name: String,
    pub rssi: i32,
    pub connectable: bool,
    /// advertised service UUIDs, full form
    pub services: Vec<String>,
    /// the first manufacturer data's company id; -1 none
    pub manufacturer_id: i32,
    pub manufacturer_data: Vec<u8>,
}

impl Default for Advert {
    fn default() -> Advert {
        Advert { address: String::new(), name: String::new(), rssi: 0, connectable: true, services: Vec::new(), manufacturer_id: -1, manufacturer_data: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScanMode {
    LowPower,
    /// what a scan uses: the radio listens about a quarter of the time
    #[default]
    Balanced,
    LowLatency,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanOptions {
    /// Only devices advertising one of these services. Empty hears everything, which
    /// Android refuses to do while the screen is off.
    pub services: Vec<String>,
    pub mode: ScanMode,
    /// Stops on its own after this long (then on_stopped("")); 0 runs until stop().
    pub duration_ms: i32,
    /// False: each address handed on once, and again only when its name, services,
    /// manufacturer data or connectability change (device discovered). True: every
    /// advert heard.
    pub every_advert: bool,
}

impl Default for ScanOptions {
    fn default() -> ScanOptions {
        ScanOptions { services: Vec::new(), mode: ScanMode::Balanced, duration_ms: 15000, every_advert: false }
    }
}

/// A running BLE scan.
pub trait Scan {
    fn running(&self) -> bool;
    /// Stops it; no callback of it runs again. Safe to call twice.
    fn stop(&self);
}

/// A Classic inquiry.
pub trait Discovery {
    fn running(&self) -> bool;
    fn stop(&self);
}

/// A characteristic's properties (the specification's bits).
pub const BROADCAST: i32 = 0x01;
pub const READ: i32 = 0x02;
pub const WRITE_NO_RESPONSE: i32 = 0x04;
pub const WRITE: i32 = 0x08;
pub const NOTIFY: i32 = 0x10;
pub const INDICATE: i32 = 0x20;
pub const SIGNED_WRITE: i32 = 0x40;
pub const EXTENDED: i32 = 0x80;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Characteristic {
    /// full form
    pub uuid: String,
    pub properties: i32,
}

impl Characteristic {
    pub fn has(&self, p: i32) -> bool {
        self.properties & p != 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Service {
    pub uuid: String,
    pub characteristics: Vec<Characteristic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connecting,
    /// Gatt: connected and services discovered
    Connected,
    Closed,
}

/// What an operation came back with (DIL's bt::Result): `value` for a read, `number` for
/// an MTU or an RSSI, `error` when !ok.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub ok: bool,
    pub value: Vec<u8>,
    pub number: i32,
    pub error: String,
}

impl Outcome {
    pub fn failed(why: &str) -> Outcome {
        Outcome { error: why.into(), ..Default::default() }
    }
}

/// A scan's advert handler.
pub type OnFound = Box<dyn FnMut(&mut Cx, &Advert)>;
/// A scan's or a discovery's end, with why ("" when it ran out).
pub type OnStopped = Box<dyn FnOnce(&mut Cx, &str)>;
/// request_access's answer.
pub type AccessDone = Box<dyn FnOnce(&mut Cx, bool)>;
/// A notification: service, characteristic, value.
pub type NotifyFn = dyn FnMut(&mut Cx, &str, &str, &[u8]);
/// A device discovery found.
pub type OnDevice = Box<dyn FnMut(&mut Cx, &Device)>;

/// An operation's answer, exactly once (except after close()).
pub type Done = Box<dyn FnOnce(&mut Cx, &Outcome)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GattOptions {
    /// Android's autoConnect: wait for the device to come into range.
    pub auto_connect: bool,
    /// From connect() to on_ready.
    pub connect_timeout_ms: i32,
    /// Asked for right after discovery, before on_ready; 0 keeps the default 23.
    pub mtu: i32,
    /// How long one operation may wait for its answer.
    pub op_timeout_ms: i32,
    /// Android's status 133 retried this many times before on_closed.
    pub retries: i32,
}

impl Default for GattOptions {
    fn default() -> GattOptions {
        GattOptions { auto_connect: false, connect_timeout_ms: 20000, mtu: 0, op_timeout_ms: 10000, retries: 2 }
    }
}

/// What a GATT link says, on the frame thread.
#[derive(Default)]
pub struct GattEvents {
    /// connected, services discovered
    pub on_ready: Option<Box<dyn FnMut(&mut Cx)>>,
    pub on_notify: Option<Box<NotifyFn>>,
    /// "" for the device disconnecting cleanly
    pub on_closed: Option<Box<dyn FnMut(&mut Cx, &str)>>,
}

/// Writes go with a response when the characteristic allows one, unless asked otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WriteType {
    #[default]
    Default,
    WithResponse,
    NoResponse,
}

/// A BLE device's GATT link.
pub trait Gatt {
    fn state(&self) -> State;
    fn address(&self) -> String;
    /// once on_ready has run
    fn services(&self) -> Vec<Service>;
    fn mtu(&self) -> i32;
    /// The characteristic, when the device has it.
    fn find(&self, service: &str, characteristic: &str) -> Option<Characteristic> {
        let (s, c) = (uuid(service), uuid(characteristic));
        self.services().into_iter().filter(|sv| sv.uuid == s).flat_map(|sv| sv.characteristics).find(|ch| ch.uuid == c)
    }
    fn read(&self, cx: &mut Cx, service: &str, characteristic: &str, done: Done);
    fn write(&self, cx: &mut Cx, service: &str, characteristic: &str, value: &[u8], kind: WriteType, done: Done);
    /// Notifications, or indications when that is all it has; through on_notify.
    fn subscribe(&self, cx: &mut Cx, service: &str, characteristic: &str, on: bool, done: Done);
    fn request_mtu(&self, cx: &mut Cx, mtu: i32, done: Done);
    fn read_rssi(&self, cx: &mut Cx, done: Done);
    /// Disconnects; no callback runs again. Safe to call twice.
    fn close(&self);
}

/// The Serial Port Profile's UUID.
pub const SERIAL_PORT_UUID: &str = "00001101-0000-1000-8000-00805f9b34fb";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RfcommOptions {
    pub uuid: String,
    /// An encrypted, authenticated link (pairs first when needed).
    pub secure: bool,
    pub connect_timeout_ms: i32,
}

impl Default for RfcommOptions {
    fn default() -> RfcommOptions {
        RfcommOptions { uuid: SERIAL_PORT_UUID.into(), secure: true, connect_timeout_ms: 15000 }
    }
}

/// rdil-net tcp's shape, so a protocol spoken over one is spoken over the other.
#[derive(Default)]
pub struct StreamEvents {
    pub on_connected: Option<Box<dyn FnMut(&mut Cx)>>,
    pub on_data: Option<Box<dyn FnMut(&mut Cx, &[u8])>>,
    /// why; "" for the peer closing
    pub on_closed: Option<Box<dyn FnMut(&mut Cx, &str)>>,
}

/// Classic Bluetooth's serial stream.
pub trait Rfcomm {
    fn state(&self) -> State;
    /// Queues the bytes, in order. False when not connected.
    fn send(&self, bytes: &[u8]) -> bool;
    fn close(&self);
}

// ---- the power listener, shared by the backends ----

type PowerListener = Rc<RefCell<Option<Box<dyn FnMut(&mut Cx, Power)>>>>;

thread_local! {
    static LISTENER: PowerListener = Rc::new(RefCell::new(None));
}

/// Calls the listener with `p` (a backend's, on the frame thread).
pub(crate) fn announce(cx: &mut Cx, p: Power) {
    let l = LISTENER.with(|l| l.clone());
    let f = l.borrow_mut().take();
    if let Some(mut f) = f {
        f(cx, p);
        let mut slot = l.borrow_mut();
        if slot.is_none() {
            *slot = Some(f);
        }
    }
}

/// Called on the frame thread whenever the adapter's state changes. One listener; a
/// second call replaces it, None stops listening (and Windows' 2-second poll with it).
pub fn on_power_changed(cx: &mut Cx, f: Option<Box<dyn FnMut(&mut Cx, Power)>>) {
    let on = f.is_some();
    LISTENER.with(|l| *l.borrow_mut() = f);
    if !fake::active() {
        radio::watch_power(cx, on);
    }
}

// ---- the calls, to whichever backend is in use ----

/// As the system says now. Never waits.
pub fn power() -> Power {
    if fake::active() { fake::power() } else { radio::power() }
}

/// The system's "allow this app to turn on Bluetooth?" prompt; false when it could not
/// be shown. The answer arrives through on_power_changed().
pub fn request_power_on(cx: &mut Cx) -> bool {
    if fake::active() { fake::request_power_on(cx) } else { radio::request_power_on(cx) }
}

/// The runtime permissions scanning and connecting need on this Android version.
pub fn access_permissions() -> Vec<String> {
    if fake::active() { fake::access_permissions() } else { radio::access_permissions() }
}

pub fn has_access() -> bool {
    if fake::active() { fake::has_access() } else { radio::has_access() }
}

/// Asks for access_permissions(); `done` on the frame thread with whether all were granted.
pub fn request_access(cx: &mut Cx, done: AccessDone) {
    if fake::active() { fake::request_access(cx, done) } else { radio::request_access(cx, done) }
}

/// Before Android 12 a BLE scan also needs location on; true when that is what stops one.
pub fn scan_needs_location_on() -> bool {
    !fake::active() && radio::scan_needs_location_on()
}

/// The paired (bonded) devices.
pub fn paired() -> Vec<Device> {
    if fake::active() { Vec::new() } else { radio::paired() }
}

/// Starts a BLE scan. `on_stopped` comes once: "" when duration_ms ran out, or why it
/// failed ("bluetooth is off", "no permission", ...).
pub fn start_scan(cx: &mut Cx, options: ScanOptions, on_found: OnFound, on_stopped: OnStopped) -> Rc<dyn Scan> {
    if fake::active() { fake::start_scan(cx, options, on_found, on_stopped) } else { radio::start_scan(cx, options, on_found, on_stopped) }
}

/// The system's Classic inquiry, about twelve seconds.
pub fn start_discovery(cx: &mut Cx, on_found: OnDevice, on_finished: OnStopped) -> Rc<dyn Discovery> {
    if fake::active() { none::start_discovery(cx, on_found, on_finished) } else { radio::start_discovery(cx, on_found, on_finished) }
}

pub fn connect_gatt(cx: &mut Cx, address: &str, options: GattOptions, events: GattEvents) -> Rc<dyn Gatt> {
    if fake::active() { fake::connect_gatt(cx, address, options, events) } else { radio::connect_gatt(cx, address, options, events) }
}

pub fn connect_rfcomm(cx: &mut Cx, address: &str, options: RfcommOptions, events: StreamEvents) -> Rc<dyn Rfcomm> {
    if fake::active() { none::connect_rfcomm(cx, address, options, events) } else { radio::connect_rfcomm(cx, address, options, events) }
}

/// Shared by the backends: a slot of callbacks called with no borrow held across the call
/// (a handler may call back into what owns it).
pub(crate) struct Slot<F: ?Sized>(RefCell<Option<Box<F>>>);

impl<F: ?Sized> Slot<F> {
    pub(crate) fn new(f: Option<Box<F>>) -> Slot<F> {
        Slot(RefCell::new(f))
    }
    pub(crate) fn take(&self) -> Option<Box<F>> {
        self.0.borrow_mut().take()
    }
    /// Puts it back, unless something replaced it meanwhile.
    pub(crate) fn put(&self, f: Box<F>) {
        let mut s = self.0.borrow_mut();
        if s.is_none() {
            *s = Some(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids() {
        assert_eq!(uuid("180d"), "0000180d-0000-1000-8000-00805f9b34fb");
        assert_eq!(uuid("0x2A37"), "00002a37-0000-1000-8000-00805f9b34fb");
        assert_eq!(uuid("{0000180D-0000-1000-8000-00805F9B34FB}"), "0000180d-0000-1000-8000-00805f9b34fb");
        assert_eq!(uuid("12345678"), "12345678-0000-1000-8000-00805f9b34fb");
        assert_eq!(uuid("Not A UUID"), "notauuid");
        assert_eq!(power_name(Power::TurningOn), "turning on");
    }
}
