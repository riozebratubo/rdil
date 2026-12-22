//! The clipboard and drag and drop (DIL's dil_desktop_wayland.cpp, wl_data_device).
//!
//! Reading the selection asks its owner to write into a pipe; what we own ourselves is
//! answered from here, never through the compositor (that would wait for ourselves).

use super::{Wayland, read_pipe};
use crate::display::{Event, WinId};
use rdil_sys::linux::wayland::*;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};

/// What the clipboard's text is offered and asked for as, best first.
const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING"];

struct Offer {
    id: Id,
    mimes: Vec<String>,
}

#[derive(Default)]
struct Drag {
    offer: Id,
    win: WinId,
    x: f32,
    y: f32,
    serial: u32,
}

#[derive(Default)]
pub(super) struct Data {
    pub(super) app_id: String,
    device: Id,
    offers: Vec<Offer>,
    /// the selection's offer
    selection: Id,
    /// ours, while we own the selection
    source: Id,
    items: Vec<(String, Vec<u8>)>,
    /// a drag over a window of ours
    drag: Option<Drag>,
    /// a drag of ours going out
    out: Id,
    out_items: Vec<(String, Vec<u8>)>,
    out_move: bool,
}

impl Data {
    pub(super) fn window_gone(&mut self, id: WinId) {
        if self.drag.as_ref().is_some_and(|d| d.win == id) {
            self.drag = None;
        }
    }
}

/// The item of that type, a text type standing for the others.
fn item<'a>(items: &'a [(String, Vec<u8>)], mime: &str) -> Option<&'a [u8]> {
    let found = items.iter().find(|(m, _)| m == mime);
    let found = found.or_else(|| if TEXT_MIMES.contains(&mime) { items.iter().find(|(m, _)| TEXT_MIMES.contains(&m.as_str())) } else { None });
    found.map(|(_, d)| d.as_slice())
}

/// A short answer goes straight into the pipe; a long one, which could block this thread
/// on a slow reader, goes from a thread of its own.
fn send(fd: OwnedFd, data: Vec<u8>) {
    let short = data.len() < 32 * 1024;
    let write = move || {
        // (a whole write_all into a non-blocking pipe stops at the first full one)
        rdil_sys::linux::sys::set_blocking(fd.as_raw_fd());
        let _ = std::fs::File::from(fd).write_all(&data);
    };
    if short {
        write();
    } else {
        std::thread::spawn(write);
    }
}

impl Wayland {
    pub(super) fn bind_data_device(&mut self) {
        if self.g.data.is_some() && self.g.seat.is_some() {
            let v = self.conn.version(self.g.data);
            self.data.device = self.conn.create(self.g.data, wl_data_device_manager::req::GET_DATA_DEVICE, &[Arg::NewId, Arg::Object(self.g.seat)], &WL_DATA_DEVICE, v);
        }
    }

    fn offer_mimes(&self, offer: Id) -> Vec<String> {
        self.data.offers.iter().find(|o| o.id == offer).map(|o| o.mimes.clone()).unwrap_or_default()
    }

    fn drop_offer(&mut self, offer: Id) {
        if offer.is_some() {
            self.data.offers.retain(|o| o.id != offer);
            self.conn.destroy(offer, Some(wl_data_offer::req::DESTROY));
        }
    }

    pub(super) fn clip_types(&mut self) -> Vec<String> {
        if self.data.source.is_some() {
            return self.data.items.iter().map(|(m, _)| m.clone()).collect();
        }
        self.offer_mimes(self.data.selection)
    }

    pub(super) fn clip_read(&mut self, mime: &str) -> Option<Vec<u8>> {
        if self.data.source.is_some() {
            return item(&self.data.items, mime).map(<[u8]>::to_vec);
        }
        let offer = self.data.selection;
        let mimes = self.offer_mimes(offer);
        let mime = if mimes.iter().any(|m| m == mime) {
            mime.to_string()
        } else if TEXT_MIMES.contains(&mime) {
            TEXT_MIMES.iter().find(|t| mimes.iter().any(|m| m == *t))?.to_string()
        } else {
            return None;
        };
        self.receive(offer, &mime)
    }

    fn receive(&mut self, offer: Id, mime: &str) -> Option<Vec<u8>> {
        let (r, w) = std::io::pipe().ok()?;
        self.conn.request(offer, wl_data_offer::req::RECEIVE, &[Arg::Str(mime), Arg::Fd(w.as_fd())]);
        self.conn.flush();
        drop(w);
        read_pipe(r, 64 << 20)
    }

    pub(super) fn clip_put(&mut self, items: Vec<(String, Vec<u8>)>) {
        if self.data.device.is_none() {
            return;
        }
        let v = self.conn.version(self.g.data);
        let source = self.conn.create(self.g.data, wl_data_device_manager::req::CREATE_DATA_SOURCE, &[Arg::NewId], &WL_DATA_SOURCE, v);
        for (mime, _) in &items {
            self.conn.request(source, wl_data_source::req::OFFER, &[Arg::Str(mime)]);
            if mime == TEXT_MIMES[0] || mime == TEXT_MIMES[1] {
                for alias in TEXT_MIMES.iter().filter(|a| !items.iter().any(|(m, _)| m == *a)) {
                    self.conn.request(source, wl_data_source::req::OFFER, &[Arg::Str(alias)]);
                }
            }
        }
        self.conn.destroy(self.data.source, Some(wl_data_source::req::DESTROY));
        self.data.source = source;
        self.data.items = items;
        self.conn.request(self.data.device, wl_data_device::req::SET_SELECTION, &[Arg::Object(source), Arg::Uint(self.input_serial)]);
        self.conn.flush();
    }

    pub(super) fn start_drag(&mut self, items: Vec<(String, Vec<u8>)>, allow_move: bool) -> bool {
        let Some(origin) = self.surf_ref(self.seat.focus).or_else(|| self.surf_ref(WinId::MAIN)).map(|s| s.surface) else { return false };
        if self.data.device.is_none() || items.is_empty() {
            return false;
        }
        let v = self.conn.version(self.g.data);
        let source = self.conn.create(self.g.data, wl_data_device_manager::req::CREATE_DATA_SOURCE, &[Arg::NewId], &WL_DATA_SOURCE, v);
        for (mime, _) in &items {
            self.conn.request(source, wl_data_source::req::OFFER, &[Arg::Str(mime)]);
        }
        if v >= 3 {
            use wl_data_device_manager::dnd_action as a;
            let actions = if allow_move { a::COPY | a::MOVE } else { a::COPY };
            self.conn.request(source, wl_data_source::req::SET_ACTIONS, &[Arg::Uint(actions)]);
        }
        self.data.out = source;
        self.data.out_items = items;
        self.data.out_move = false;
        self.conn.request(self.data.device, wl_data_device::req::START_DRAG, &[Arg::Object(source), Arg::Object(origin), Arg::Object(Id::NONE), Arg::Uint(self.input_serial)]);
        self.conn.flush();
        // the pointer is the compositor's now: what is held ends as a cancel
        for s in self.surfs.iter_mut().flatten() {
            s.win.cancel = true;
            s.win.wants_frame = true;
        }
        true
    }

    pub(super) fn dnd_accept(&mut self, accept: bool) {
        let Some(d) = &self.data.drag else { return };
        let (offer, serial) = (d.offer, d.serial);
        let mimes = self.offer_mimes(offer);
        let mime = mimes.iter().find(|m| *m == "text/uri-list").or_else(|| TEXT_MIMES.iter().find_map(|t| mimes.iter().find(|m| m == t))).or_else(|| mimes.first());
        let mime = mime.filter(|_| accept).cloned();
        self.conn.request(offer, wl_data_offer::req::ACCEPT, &[Arg::Uint(serial), Arg::OptStr(mime.as_deref())]);
        if self.conn.version(offer) >= 3 {
            use wl_data_device_manager::dnd_action as a;
            let (actions, preferred) = if accept { (a::COPY | a::MOVE, a::COPY) } else { (a::NONE, a::NONE) };
            self.conn.request(offer, wl_data_offer::req::SET_ACTIONS, &[Arg::Uint(actions), Arg::Uint(preferred)]);
        }
        self.conn.flush();
    }

    pub(super) fn data_event(&mut self, e: &mut rdil_sys::linux::wayland::Event) {
        match e.interface.name() {
            "wl_data_device" => self.device_event(e),
            "wl_data_offer" => {
                if e.opcode == wl_data_offer::ev::OFFER
                    && let Some(o) = self.data.offers.iter_mut().find(|o| o.id == e.id)
                {
                    o.mimes.push(e.str(0).to_string());
                }
            }
            "wl_data_source" => self.source_event(e),
            _ => {}
        }
    }

    fn device_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            wl_data_device::ev::DATA_OFFER => self.data.offers.push(Offer { id: e.object(0), mimes: Vec::new() }),
            wl_data_device::ev::SELECTION => {
                let old = std::mem::replace(&mut self.data.selection, e.object(0));
                if old != self.data.selection {
                    self.drop_offer(old);
                }
            }
            wl_data_device::ev::ENTER => {
                let win = self.window_of_surface(e.object(1)).unwrap_or(WinId::MAIN);
                let k = self.surf_ref(win).map_or(1.0, |s| s.win.scale);
                let d = Drag { offer: e.object(4), win, x: e.fixed(2) as f32 * k, y: e.fixed(3) as f32 * k, serial: e.uint(0) };
                // our own drag back over us carries what we know
                let mimes = if self.data.out.is_some() { self.data.out_items.iter().map(|(m, _)| m.clone()).collect() } else { self.offer_mimes(d.offer) };
                self.events.push(Event::DragOver { win, x: d.x, y: d.y, mimes });
                self.data.drag = Some(d);
            }
            wl_data_device::ev::MOTION => {
                let Some(win) = self.data.drag.as_ref().map(|d| d.win) else { return };
                let k = self.surf_ref(win).map_or(1.0, |s| s.win.scale);
                let own: Vec<String> = self.data.out_items.iter().map(|(m, _)| m.clone()).collect();
                let outgoing = self.data.out.is_some();
                let Some(d) = self.data.drag.as_mut() else { return };
                d.x = e.fixed(1) as f32 * k;
                d.y = e.fixed(2) as f32 * k;
                let (x, y, offer) = (d.x, d.y, d.offer);
                let mimes = if outgoing { own } else { self.offer_mimes(offer) };
                self.events.push(Event::DragOver { win, x, y, mimes });
            }
            wl_data_device::ev::LEAVE => {
                if let Some(d) = self.data.drag.take() {
                    self.events.push(Event::DragLeave { win: d.win });
                    self.drop_offer(d.offer);
                }
            }
            wl_data_device::ev::DROP => {
                let Some(d) = self.data.drag.take() else { return };
                let data = if self.data.out.is_some() {
                    self.data.out_items.clone()
                } else {
                    let mimes = self.offer_mimes(d.offer);
                    let mut data = Vec::new();
                    for m in ["text/uri-list", TEXT_MIMES[0], TEXT_MIMES[1], TEXT_MIMES[2]] {
                        if mimes.iter().any(|x| x == m)
                            && (m == "text/uri-list" || !data.iter().any(|(t, _): &(String, Vec<u8>)| t != "text/uri-list"))
                            && let Some(b) = self.receive(d.offer, m)
                        {
                            data.push((m.to_string(), b));
                        }
                    }
                    data
                };
                self.events.push(Event::Drop { win: d.win, x: d.x, y: d.y, data });
                if self.conn.version(d.offer) >= 3 {
                    self.conn.request(d.offer, wl_data_offer::req::FINISH, &[]);
                }
                self.drop_offer(d.offer);
                self.conn.flush();
            }
            _ => {}
        }
    }

    fn source_event(&mut self, e: &mut rdil_sys::linux::wayland::Event) {
        match e.opcode {
            wl_data_source::ev::SEND => {
                let mime = e.str(0).to_string();
                let items = if e.id == self.data.out { &self.data.out_items } else { &self.data.items };
                let data = item(items, &mime).map(<[u8]>::to_vec).unwrap_or_default();
                if let Some(fd) = e.take_fd(1) {
                    send(fd, data);
                }
            }
            wl_data_source::ev::CANCELLED => {
                if e.id == self.data.out {
                    self.end_drag(false);
                } else if e.id == self.data.source {
                    self.conn.destroy(e.id, Some(wl_data_source::req::DESTROY));
                    self.data.source = Id::NONE;
                    self.data.items.clear();
                }
            }
            wl_data_source::ev::ACTION => {
                if e.id == self.data.out {
                    self.data.out_move = e.uint(0) == wl_data_device_manager::dnd_action::MOVE;
                }
            }
            wl_data_source::ev::DND_FINISHED
                if e.id == self.data.out => {
                    self.end_drag(true);
                }
            _ => {}
        }
    }

    fn end_drag(&mut self, taken: bool) {
        let moved = taken && self.data.out_move;
        self.conn.destroy(self.data.out, Some(wl_data_source::req::DESTROY));
        self.data.out = Id::NONE;
        self.data.out_items.clear();
        self.events.push(Event::DragOutEnded { taken, moved });
        if let Some(s) = self.surf(WinId::MAIN) {
            s.win.wants_frame = true;
        }
    }
}
