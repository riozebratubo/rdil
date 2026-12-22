//! What btprobe.dil's `native { }` blocks reach for (DIL's btprobe_app.h and
//! btprobe_rows.cpp), finished by hand from dil2rdil's conversion: the whole of the probe's
//! Bluetooth code. Every rdil_bt callback runs on the frame thread; one that writes the
//! screen reaches it through `me().with(..)` (D77), which runs on the next frame with the
//! screen's native view, so each writes the screen's properties exactly as an onClicked
//! would.

use crate::btprobe::{BtProbeNative, Row};
use rdil_bt::{Advert, Device, Discovery, Gatt, GattEvents, GattOptions, Outcome, Rfcomm, RfcommOptions, Scan, ScanOptions, StreamEvents};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

type Screen<'a, 'b> = &'a mut BtProbeNative<'b>;

#[derive(Clone, Default)]
pub struct ChrRef {
    pub svc: String,
    pub chr: String,
    pub props: i32,
}

#[derive(Default)]
pub struct State {
    // BLE
    pub scan: Option<Rc<dyn Scan>>,
    /// addresses, in the found list's order
    pub found: Vec<String>,
    pub gatt: Option<Rc<dyn Gatt>>,
    /// the characteristics list's rows
    pub chrs: Vec<ChrRef>,
    /// the characteristic acted on
    pub sel: i32,

    // Classic
    pub discovery: Option<Rc<dyn Discovery>>,
    /// addresses, in the list's order
    pub classic: Vec<String>,
    pub link: Option<Rc<dyn Rfcomm>>,

    pub log: String,
}

thread_local! {
    pub static STATE: RefCell<State> = RefCell::new(State { sel: -1, ..State::default() });
}

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

// ---- the three lists the screen repeats (btprobe_rows.cpp) ----

#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    kFound = 0,
    kChars = 1,
    kClassic = 2,
}

thread_local! {
    static FOUND: rdil_ui::model::AppModelSlot<Row> = const { std::cell::Cell::new(None) };
    static CHARS: rdil_ui::model::AppModelSlot<Row> = const { std::cell::Cell::new(None) };
    static CLASSIC: rdil_ui::model::AppModelSlot<Row> = const { std::cell::Cell::new(None) };
}

/// Created on first use, in the context.
fn list(cx: &mut Cx, which: Which) -> rdil_ui::model::AppRows<'_, Row> {
    match which {
        Which::kFound => rdil_ui::model::app_model(cx, &FOUND),
        Which::kChars => rdil_ui::model::app_model(cx, &CHARS),
        Which::kClassic => rdil_ui::model::app_model(cx, &CLASSIC),
    }
}

pub fn rows(cx: &mut Cx, which: i32) -> Option<rdil_ui::model::ModelId<Row>> {
    let w = match which {
        0 => Which::kFound,
        1 => Which::kChars,
        _ => Which::kClassic,
    };
    list(cx, w).id()
}

fn rows_put(cx: &mut Cx, which: Which, index: usize, title: &str, detail: &str) {
    let mut m = list(cx, which);
    let r = Row { title: title.to_string(), detail: detail.to_string() };
    if index as i32 >= m.count() {
        m.append(r);
    } else if m.row(index as i32).is_some_and(|was| was.title != r.title || was.detail != r.detail) {
        m.set(index as i32, r);
    }
}

fn rows_clear(cx: &mut Cx, which: Which) {
    list(cx, which).clear();
}

// ---- little helpers ----

fn clock_text() -> String {
    thread_local! {
        static START: std::time::Instant = std::time::Instant::now();
    }
    let ms = START.with(|s| s.elapsed().as_millis()) as u64;
    format!("{}.{:03}", (ms / 1000) % 10000, ms % 1000)
}

/// Newest first, capped, so the Log tab stays cheap to lay out.
fn log(s: Screen, line: &str) {
    let text = state(|st| {
        st.log = format!("{}  {line}\n{}", clock_text(), st.log);
        if st.log.len() > 6000 {
            let cut = st.log[..5000].rfind('\n').map_or(5000, |c| c + 1);
            st.log.truncate(cut);
        }
        st.log.clone()
    });
    s.set_log_text(text);
    s.set_last_line(line.to_string());
}

/// "0a 1b ff  |..A|": the bytes, and what of them is printable.
fn show_bytes(b: &[u8]) -> String {
    if b.is_empty() {
        return "(empty)".to_string();
    }
    let hex: Vec<String> = b.iter().map(|c| format!("{c:02x}")).collect();
    let text: String = b.iter().map(|&c| if (32..127).contains(&c) { c as char } else { '.' }).collect();
    format!("{}  |{text}|", hex.join(" "))
}

/// "0x01ff" or "hex: 01 ff" is bytes; anything else is sent as its text.
fn parse_payload(input: &str) -> Vec<u8> {
    let body = if let Some(b) = input.strip_prefix("0x") {
        b
    } else if let Some(b) = input.strip_prefix("hex:") {
        b
    } else {
        return input.as_bytes().to_vec();
    };
    let mut out = Vec::new();
    let mut nibble: Option<u8> = None;
    for c in body.chars() {
        let Some(v) = c.to_digit(16) else { continue };
        match nibble.take() {
            None => nibble = Some(v as u8),
            Some(n) => out.push(n * 16 + v as u8),
        }
    }
    out
}

fn props_text(p: i32) -> String {
    let names = [(rdil_bt::READ, "read"), (rdil_bt::WRITE, "write"), (rdil_bt::WRITE_NO_RESPONSE, "write-nr"), (rdil_bt::NOTIFY, "notify"), (rdil_bt::INDICATE, "indicate")];
    let s: Vec<&str> = names.iter().filter(|(bit, _)| p & bit != 0).map(|(_, n)| *n).collect();
    if s.is_empty() { "-".to_string() } else { s.join(" ") }
}

/// The base UUID's 16-bit ones as "0x2a37", the rest in full.
fn short_uuid(u: &str) -> String {
    const BASE: &str = "-0000-1000-8000-00805f9b34fb";
    if u.len() == 36 && u.starts_with("0000") && &u[8..] == BASE {
        return format!("0x{}", &u[4..8]);
    }
    u.to_string()
}

// ---- the adapter and the permissions ----

fn show_access(s: Screen) {
    s.set_access(rdil_bt::has_access());
    s.set_location_off(rdil_bt::scan_needs_location_on());
}

pub fn init(s: Screen) {
    let me = s.me();
    s.set_power(rdil_bt::power_name(rdil_bt::power()).to_string());
    show_access(s);
    rdil_bt::on_power_changed(
        s.cx(),
        Some(Box::new(move |cx: &mut Cx, p| {
            me.with(cx, move |s| {
                s.set_power(rdil_bt::power_name(p).to_string());
                log(s, &format!("adapter: {}", rdil_bt::power_name(p)));
            });
        })),
    );
    let perms: Vec<String> = rdil_bt::access_permissions().iter().map(|p| p[p.rfind('.').map_or(0, |i| i + 1)..].to_string()).collect();
    log(s, &format!("started; power {}, needs {}", rdil_bt::power_name(rdil_bt::power()), perms.join(", ")));
}

pub fn request_access(s: Screen) {
    let me = s.me();
    log(s, "asking for access (rdil_bt::request_access)");
    rdil_bt::request_access(
        s.cx(),
        Box::new(move |cx: &mut Cx, granted| {
            me.with(cx, move |s| {
                show_access(s);
                log(s, if granted { "access granted" } else { "access refused" });
            });
        }),
    );
}

pub fn power_on(s: Screen) {
    let asked = rdil_bt::request_power_on(s.cx());
    log(s, if asked { "asked to turn Bluetooth on" } else { "could not ask to turn Bluetooth on" });
}

// ---- BLE: scan ----

pub fn stop_scan(s: Screen) {
    if let Some(sc) = state(|st| st.scan.take()) {
        sc.stop();
    }
    s.set_scanning(false);
}

pub fn start_scan(s: Screen, only_named: bool) {
    stop_scan(s);
    state(|st| st.found.clear());
    rows_clear(s.cx(), Which::kFound);
    s.set_found_count(0);
    let me = s.me();

    let o = ScanOptions { duration_ms: 20000, ..ScanOptions::default() };
    let sc = rdil_bt::start_scan(
        s.cx(),
        o,
        Box::new(move |cx: &mut Cx, a: &Advert| {
            if only_named && a.name.is_empty() {
                return;
            }
            let (i, added) = state(|st| match st.found.iter().position(|f| *f == a.address) {
                Some(i) => (i, None),
                None => {
                    st.found.push(a.address.clone());
                    (st.found.len() - 1, Some(st.found.len() as i32))
                }
            });
            if let Some(n) = added {
                me.with(cx, move |s| s.set_found_count(n));
            }
            let mut detail = format!("{}  {} dBm", a.address, a.rssi);
            if !a.connectable {
                detail += "  not connectable";
            }
            for u in &a.services {
                detail += &format!("  {}", short_uuid(u));
            }
            if a.manufacturer_id >= 0 {
                detail += &format!("  mfr 0x{:04x}", a.manufacturer_id);
            }
            rows_put(cx, Which::kFound, i, if a.name.is_empty() { "(no name)" } else { &a.name }, &detail);
        }),
        Box::new(move |cx: &mut Cx, why: &str| {
            let why = why.to_string();
            me.with(cx, move |s| {
                s.set_scanning(false);
                log(s, &if why.is_empty() { "scan finished".to_string() } else { format!("scan stopped: {why}") });
            });
        }),
    );
    state(|st| st.scan = Some(sc));
    s.set_scanning(true);
    log(s, "scanning");
}

// ---- BLE: a connection ----

fn show_selected(s: Screen) {
    let c = state(|st| if st.sel >= 0 && (st.sel as usize) < st.chrs.len() { Some(st.chrs[st.sel as usize].clone()) } else { None });
    s.set_sel_name(c.as_ref().map_or(String::new(), |c| format!("{} in {}", short_uuid(&c.chr), short_uuid(&c.svc))));
    s.set_sel_read(c.as_ref().is_some_and(|c| c.props & rdil_bt::READ != 0));
    s.set_sel_write(c.as_ref().is_some_and(|c| c.props & (rdil_bt::WRITE | rdil_bt::WRITE_NO_RESPONSE) != 0));
    s.set_sel_notify(c.as_ref().is_some_and(|c| c.props & (rdil_bt::NOTIFY | rdil_bt::INDICATE) != 0));
}

pub fn disconnect_ble(s: Screen) {
    if let Some(g) = state(|st| st.gatt.take()) {
        g.close();
        log(s, "disconnected (by the app)");
    }
    state(|st| {
        st.chrs.clear();
        st.sel = -1;
    });
    rows_clear(s.cx(), Which::kChars);
    s.set_gatt_state("not connected".to_string());
    s.set_device(String::new());
    s.set_mtu(0);
    show_selected(s);
}

pub fn connect_ble(s: Screen, index: i32) {
    let Some(address) = state(|st| usize::try_from(index).ok().and_then(|i| st.found.get(i).cloned())) else { return };
    stop_scan(s);
    disconnect_ble(s);
    let me = s.me();

    let o = GattOptions { mtu: 247, ..GattOptions::default() };
    let ev = GattEvents {
        on_ready: Some(Box::new(move |cx: &mut Cx| {
            let Some(g) = state(|st| st.gatt.clone()) else { return };
            state(|st| st.chrs.clear());
            rows_clear(cx, Which::kChars);
            let services = g.services();
            for sv in &services {
                for c in &sv.characteristics {
                    let n = state(|st| {
                        st.chrs.push(ChrRef { svc: sv.uuid.clone(), chr: c.uuid.clone(), props: c.properties });
                        st.chrs.len() - 1
                    });
                    rows_put(cx, Which::kChars, n, &short_uuid(&c.uuid), &format!("in {}  {}", short_uuid(&sv.uuid), props_text(c.properties)));
                }
            }
            let (mtu, chrs) = (g.mtu(), state(|st| st.chrs.len()));
            me.with(cx, move |s| {
                s.set_gatt_state("connected".to_string());
                s.set_mtu(mtu);
                s.set_tab(1);
                log(s, &format!("ready: {} services, {chrs} characteristics, MTU {mtu}", services.len()));
            });
        })),
        on_notify: Some(Box::new(move |cx: &mut Cx, _svc: &str, chr: &str, value: &[u8]| {
            let (chr, shown) = (short_uuid(chr), show_bytes(value));
            me.with(cx, move |s| {
                s.set_last_value(shown.clone());
                let n = s.notify_count();
                s.set_notify_count(n + 1);
                log(s, &format!("notify {chr}: {shown}"));
            });
        })),
        on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
            let why = why.to_string();
            me.with(cx, move |s| {
                s.set_gatt_state(if why.is_empty() { "disconnected".to_string() } else { format!("closed: {why}") });
                log(s, &if why.is_empty() { "the device disconnected".to_string() } else { format!("connection closed: {why}") });
            });
        })),
    };
    let g = rdil_bt::connect_gatt(s.cx(), &address, o, ev);
    state(|st| st.gatt = Some(g));
    s.set_device(address.clone());
    s.set_gatt_state("connecting".to_string());
    s.set_notify_count(0);
    s.set_last_value(String::new());
    log(s, &format!("connecting to {address}"));
}

pub fn select_chr(s: Screen, index: i32) {
    state(|st| st.sel = index);
    show_selected(s);
}

/// What every operation's answer does: say so.
fn report(s: Screen, what: String) -> rdil_bt::Done {
    let me = s.me();
    Box::new(move |cx: &mut Cx, r: &Outcome| {
        let r = r.clone();
        let mtu = state(|st| st.gatt.as_ref().map(|g| g.mtu()));
        me.with(cx, move |s| {
            if !r.ok {
                log(s, &format!("{what} failed: {}", r.error));
                return;
            }
            let mut more = String::new();
            if !r.value.is_empty() {
                more = format!(": {}", show_bytes(&r.value));
                s.set_last_value(show_bytes(&r.value));
            } else if r.number != 0 {
                more = format!(": {}", r.number);
            }
            log(s, &format!("{what} ok{more}"));
            if let Some(mtu) = mtu {
                s.set_mtu(mtu);
            }
        });
    })
}

fn selected() -> Option<(Rc<dyn Gatt>, ChrRef)> {
    state(|st| {
        let g = st.gatt.clone()?;
        let c = usize::try_from(st.sel).ok().and_then(|i| st.chrs.get(i).cloned())?;
        Some((g, c))
    })
}

pub fn read_chr(s: Screen) {
    if let Some((g, c)) = selected() {
        let done = report(s, format!("read {}", short_uuid(&c.chr)));
        g.read(s.cx(), &c.svc, &c.chr, done);
    }
}

pub fn write_chr(s: Screen, text: &str) {
    if let Some((g, c)) = selected() {
        let bytes = parse_payload(text);
        let done = report(s, format!("write {} ({} bytes)", short_uuid(&c.chr), bytes.len()));
        g.write(s.cx(), &c.svc, &c.chr, &bytes, rdil_bt::WriteType::Default, done);
    }
}

pub fn subscribe_chr(s: Screen, on: bool) {
    if let Some((g, c)) = selected() {
        let done = report(s, format!("{}{}", if on { "subscribe " } else { "unsubscribe " }, short_uuid(&c.chr)));
        g.subscribe(s.cx(), &c.svc, &c.chr, on, done);
    }
}

pub fn read_rssi(s: Screen) {
    if let Some(g) = state(|st| st.gatt.clone()) {
        let done = report(s, "rssi".to_string());
        g.read_rssi(s.cx(), done);
    }
}

// ---- Classic ----

fn kind_text(k: rdil_bt::Kind) -> &'static str {
    match k {
        rdil_bt::Kind::Classic => "classic",
        rdil_bt::Kind::Le => "le",
        rdil_bt::Kind::Dual => "dual",
        rdil_bt::Kind::Unknown => "?",
    }
}

/// The row of one device, and the list's new length.
fn put_classic(cx: &mut Cx, d: &Device, place: &str) -> i32 {
    let (i, n) = state(|st| {
        let i = st.classic.iter().position(|a| *a == d.address).unwrap_or_else(|| {
            st.classic.push(d.address.clone());
            st.classic.len() - 1
        });
        (i, st.classic.len() as i32)
    });
    let mut detail = format!("{}  {}  {place}", d.address, kind_text(d.kind));
    if d.rssi != 0 {
        detail += &format!("  {} dBm", d.rssi);
    }
    rows_put(cx, Which::kClassic, i, if d.name.is_empty() { "(no name)" } else { &d.name }, &detail);
    n
}

pub fn list_paired(s: Screen) {
    state(|st| st.classic.clear());
    rows_clear(s.cx(), Which::kClassic);
    let devices = rdil_bt::paired();
    for d in &devices {
        put_classic(s.cx(), d, "paired");
    }
    s.set_classic_count(state(|st| st.classic.len() as i32));
    log(s, &format!("{} paired devices", devices.len()));
}

pub fn discover(s: Screen) {
    if let Some(d) = state(|st| st.discovery.take()) {
        d.stop();
    }
    let me = s.me();
    let d = rdil_bt::start_discovery(
        s.cx(),
        Box::new(move |cx: &mut Cx, d: &Device| {
            let n = put_classic(cx, d, "found");
            me.with(cx, move |s| s.set_classic_count(n));
        }),
        Box::new(move |cx: &mut Cx, why: &str| {
            let why = why.to_string();
            me.with(cx, move |s| {
                s.set_discovering(false);
                log(s, &if why.is_empty() { "discovery finished".to_string() } else { format!("discovery: {why}") });
            });
        }),
    );
    state(|st| st.discovery = Some(d));
    s.set_discovering(true);
    log(s, "discovering");
}

pub fn close_classic(s: Screen) {
    if let Some(l) = state(|st| st.link.take()) {
        l.close();
        log(s, "link closed (by the app)");
    }
    s.set_link_state("not connected".to_string());
}

pub fn connect_classic(s: Screen, index: i32, secure: bool) {
    let Some(address) = state(|st| usize::try_from(index).ok().and_then(|i| st.classic.get(i).cloned())) else { return };
    if let Some(d) = state(|st| st.discovery.clone()) {
        d.stop();
    }
    s.set_discovering(false);
    close_classic(s);
    let me = s.me();

    let o = RfcommOptions { secure, ..RfcommOptions::default() };
    let ev = StreamEvents {
        on_connected: Some(Box::new(move |cx: &mut Cx| {
            me.with(cx, |s| {
                s.set_link_state("connected".to_string());
                log(s, "rfcomm connected");
            });
        })),
        on_data: Some(Box::new(move |cx: &mut Cx, bytes: &[u8]| {
            let bytes = bytes.to_vec();
            me.with(cx, move |s| {
                let mut rx = format!("{}{}", s.rx_text(), String::from_utf8_lossy(&bytes));
                if rx.len() > 3000 {
                    let mut cut = rx.len() - 3000;
                    while !rx.is_char_boundary(cut) {
                        cut += 1;
                    }
                    rx.drain(..cut);
                }
                s.set_rx_text(rx);
                log(s, &format!("rx {}", show_bytes(&bytes)));
            });
        })),
        on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
            let why = why.to_string();
            me.with(cx, move |s| {
                s.set_link_state(if why.is_empty() { "closed by the device".to_string() } else { format!("closed: {why}") });
                log(s, &if why.is_empty() { "rfcomm closed by the device".to_string() } else { format!("rfcomm closed: {why}") });
            });
        })),
    };
    let l = rdil_bt::connect_rfcomm(s.cx(), &address, o, ev);
    state(|st| st.link = Some(l));
    s.set_link_state("connecting".to_string());
    s.set_link_device(address.clone());
    log(s, &format!("rfcomm {} connect to {address}", if secure { "secure" } else { "insecure" }));
}

pub fn send_classic(s: Screen, text: &str, crlf: bool) {
    let Some(l) = state(|st| st.link.clone()) else { return };
    let mut bytes = parse_payload(text);
    if crlf {
        bytes.extend_from_slice(b"\r\n");
    }
    log(s, &if l.send(&bytes) { format!("tx {}", show_bytes(&bytes)) } else { "tx refused: not connected".to_string() });
}
