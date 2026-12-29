//! The clipboard and drag and drop (DIL's dil_desktop_wayland.cpp, wl_data_device).
//!
//! Reading the selection asks its owner to write into a pipe; what we own ourselves is
//! answered from here, never through the compositor (that would wait for ourselves).

use super::{Wayland, read_pipe};
use crate::display::{Event, WinId};
use rdil_core::keys;
use rdil_sys::linux::wayland::*;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};

use rdil_ui::drop::{COPY_ACTION, MOVE_ACTION};

/// What the clipboard's text is offered and asked for as, best first.
const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING"];

struct Offer {
    id: Id,
    mimes: Vec<String>,
    /// what its source allows (wl_data_offer.source_actions)
    actions: u32,
}

#[derive(Default)]
struct Drag {
    offer: Id,
    win: WinId,
    x: f32,
    y: f32,
    serial: u32,
    /// The keys held during the drag, as far as the compositor's choice of action tells (see
    /// dnd_answer()), what was last said to it, and an answer put off until the frame has
    /// heard of new keys.
    mods: i32,
    said: Option<(u32, u32)>,
    wait: bool,
    /// the compositor's choice, as last said, and the sync that tells it is by what we last
    /// said
    action: u32,
    sync: Id,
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

    /// What the drag over us allows, in Dil.DropAction's.
    fn dnd_supported(&self, offer: Id) -> i32 {
        use wl_data_device_manager::dnd_action as a;
        if self.conn.version(offer) < 3 {
            return COPY_ACTION;
        }
        let theirs = self.data.offers.iter().find(|o| o.id == offer).map_or(0, |o| o.actions);
        let theirs = if theirs == 0 { a::COPY | a::MOVE } else { theirs }; // not said yet
        let s = if theirs & a::COPY != 0 { COPY_ACTION } else { 0 } | if theirs & a::MOVE != 0 { MOVE_ACTION } else { 0 };
        // "ask" alone: a copy is what we can do
        if s == 0 { COPY_ACTION } else { s }
    }

    fn dnd_say_keys(&mut self) {
        let Some((offer, modifiers)) = self.data.drag.as_ref().map(|d| (d.offer, d.mods)) else { return };
        let supported = self.dnd_supported(offer);
        self.events.push(Event::DragKeys { supported, modifiers });
    }

    /// The answer to the drag over us: whether a DropArea would take it, and with which
    /// action (0: refused).
    ///
    /// The keys. A window a drag passes over has not the keyboard, and no key reaches it: the
    /// one word of Ctrl and Shift is the action the compositor picks (wl_data_offer.action) --
    /// the one the keys force when both sides allow it (Ctrl: copy; Shift: move), else the one
    /// we prefer. So we allow copy and move and prefer what the app would do: an action other
    /// than that one is a key held. And while one is thought held we prefer the *other*
    /// action, so that the day it is let go the compositor's choice changes and says so.
    ///
    /// An app that does not follow the key (its verdict stays another action) is not left
    /// allowing both: the other app would be told an action that is not the one done. It
    /// allows its own alone then, and the keys are not looked for until its verdict agrees
    /// again.
    pub(super) fn dnd_answer(&mut self, action: i32, after_frame: bool) {
        use wl_data_device_manager::dnd_action as a;
        let accept = action != 0;
        let Some(d) = self.data.drag.as_mut() else { return };
        if d.wait && !after_frame {
            return; // the frame has the new keys to hear first: the verdict is the old ones'
        }
        d.wait = false;
        let (offer, serial, mods, said) = (d.offer, d.serial, d.mods, d.said);
        let does = if action == MOVE_ACTION { a::MOVE } else { a::COPY };
        let forced = if mods & keys::ShiftModifier != 0 {
            a::MOVE
        } else if mods & keys::ControlModifier != 0 {
            a::COPY
        } else {
            0
        };
        let say = if !accept {
            (a::NONE, a::NONE)
        } else if forced == 0 {
            (a::COPY | a::MOVE, does)
        } else if does == forced {
            (a::COPY | a::MOVE, if forced == a::COPY { a::MOVE } else { a::COPY })
        } else {
            (does, does)
        };
        if after_frame && said == Some(say) {
            return; // nothing new
        }
        let mimes = self.offer_mimes(offer);
        let mime = mimes.iter().find(|m| *m == "text/uri-list").or_else(|| TEXT_MIMES.iter().find_map(|t| mimes.iter().find(|m| m == t))).or_else(|| mimes.first());
        let mime = mime.filter(|_| accept).cloned();
        self.conn.request(offer, wl_data_offer::req::ACCEPT, &[Arg::Uint(serial), Arg::OptStr(mime.as_deref())]);
        if self.conn.version(offer) >= 3 {
            if said != Some(say) {
                self.conn.request(offer, wl_data_offer::req::SET_ACTIONS, &[Arg::Uint(say.0), Arg::Uint(say.1)]);
                // Its choice by this may be the one it had (a key forcing it): no word comes
                // then. So the keys are read once it has heard us, not at its next word alone.
                let sync = self.conn.create(self.conn.display(), wl_display::req::SYNC, &[Arg::NewId], &WL_CALLBACK, 1);
                if let Some(d) = self.data.drag.as_mut() {
                    let old = std::mem::replace(&mut d.sync, sync);
                    if old.is_some() {
                        self.conn.release(old);
                    }
                }
            }
        }
        if let Some(d) = self.data.drag.as_mut() {
            d.said = Some(say);
        }
        self.conn.flush();
    }

    /// The compositor has heard what we last said of the drag's actions; false when the
    /// callback is not that one.
    pub(super) fn dnd_synced(&mut self, callback: Id) -> bool {
        let Some(d) = self.data.drag.as_mut().filter(|d| d.sync == callback) else { return false };
        d.sync = Id::NONE;
        self.conn.release(callback);
        self.dnd_read_keys();
        true
    }

    /// The compositor's choice (see dnd_answer()). It says something of the keys only while we
    /// allow both, and only once it is its choice by what we last said: one made by an older
    /// preference would read as a key.
    fn dnd_read_keys(&mut self) {
        use wl_data_device_manager::dnd_action as a;
        let Some(d) = self.data.drag.as_mut() else { return };
        let Some((mine, pref)) = d.said else { return };
        if mine != a::COPY | a::MOVE || (d.action != a::COPY && d.action != a::MOVE) {
            return;
        }
        let mods = if d.action == pref {
            0
        } else if d.action == a::COPY {
            keys::ControlModifier
        } else {
            keys::ShiftModifier
        };
        if mods == d.mods {
            return;
        }
        d.mods = mods;
        d.wait = true;
        let win = d.win;
        // the DropArea hears the new proposal at its next tick; the answer follows it
        self.dnd_say_keys();
        if let Some(s) = self.surf(win) {
            s.win.wants_frame = true;
        }
    }

    /// The drag over us is over: its sync with it.
    fn take_dnd(&mut self) -> Option<Drag> {
        let mut d = self.data.drag.take()?;
        if d.sync.is_some() {
            self.conn.release(std::mem::replace(&mut d.sync, Id::NONE));
        }
        Some(d)
    }

    pub(super) fn data_event(&mut self, e: &mut rdil_sys::linux::wayland::Event) {
        match e.interface.name() {
            "wl_data_device" => self.device_event(e),
            "wl_data_offer" => match e.opcode {
                wl_data_offer::ev::OFFER => {
                    if let Some(o) = self.data.offers.iter_mut().find(|o| o.id == e.id) {
                        o.mimes.push(e.str(0).to_string());
                    }
                }
                wl_data_offer::ev::SOURCE_ACTIONS => {
                    if let Some(o) = self.data.offers.iter_mut().find(|o| o.id == e.id) {
                        o.actions = e.uint(0);
                    }
                }
                wl_data_offer::ev::ACTION => {
                    if let Some(d) = self.data.drag.as_mut().filter(|d| d.offer == e.id) {
                        d.action = e.uint(0);
                        if d.sync.is_none() {
                            self.dnd_read_keys();
                        }
                    }
                }
                _ => {}
            },
            "wl_data_source" => self.source_event(e),
            _ => {}
        }
    }

    fn device_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            wl_data_device::ev::DATA_OFFER => self.data.offers.push(Offer { id: e.object(0), mimes: Vec::new(), actions: 0 }),
            wl_data_device::ev::SELECTION => {
                let old = std::mem::replace(&mut self.data.selection, e.object(0));
                if old != self.data.selection {
                    self.drop_offer(old);
                }
            }
            wl_data_device::ev::ENTER => {
                let win = self.window_of_surface(e.object(1)).unwrap_or(WinId::MAIN);
                let k = self.surf_ref(win).map_or(1.0, |s| s.win.scale);
                let d = Drag { offer: e.object(4), win, x: e.fixed(2) as f32 * k, y: e.fixed(3) as f32 * k, serial: e.uint(0), ..Drag::default() };
                // our own drag back over us carries what we know
                let mimes = if self.data.out.is_some() { self.data.out_items.iter().map(|(m, _)| m.clone()).collect() } else { self.offer_mimes(d.offer) };
                // Another app's files are read now, not at the drop alone: the app can say what
                // a drop of *these* would do while they are still over it. Ours the tree knows.
                let uris = if self.data.out.is_none() && mimes.iter().any(|m| m == "text/uri-list") { self.receive(d.offer, "text/uri-list").unwrap_or_default() } else { Vec::new() };
                self.events.push(Event::DragCarries { uris });
                let (x, y) = (d.x, d.y);
                self.take_dnd();
                self.data.drag = Some(d);
                self.dnd_say_keys();
                self.events.push(Event::DragOver { win, x, y, mimes });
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
                if let Some(d) = self.take_dnd() {
                    self.events.push(Event::DragLeave { win: d.win });
                    self.drop_offer(d.offer);
                }
            }
            wl_data_device::ev::DROP => {
                let Some(d) = self.take_dnd() else { return };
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
                // (finishing one we refused is a protocol error)
                if self.conn.version(d.offer) >= 3 && d.said.is_some_and(|s| s.0 != 0) {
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
