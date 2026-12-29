//! The CLIPBOARD selection (ICCCM, with INCR for what one request cannot carry) and XDND,
//! drags from other apps and ours going out (DIL's dil_desktop_x11.cpp).

use super::X11;
use crate::display::{Event, WinId, now};
use rdil_core::keys;
use rdil_sys::linux::sys;
use rdil_sys::linux::x11::{self as x, Atom, Xid};
use rdil_ui::drop::{COPY_ACTION, LINK_ACTION, MOVE_ACTION};

/// A selection's answer bigger than one request may carry: the property says INCR, and
/// each time the requestor deletes it the next piece is put there, then an empty one.
struct IncrOut {
    requestor: Xid,
    prop: Atom,
    type_: Atom,
    data: Vec<u8>,
    at: usize,
    started: f64,
}

/// A drag over one of our windows from another app.
struct DragIn {
    source: Xid,
    version: i64,
    window: Xid,
    /// what a drop asks for: the URI list or text
    take: Atom,
    mimes: Vec<String>,
    at: (f32, f32),
    entered: bool,
    /// the action it would be taken with, as last answered (0: refused)
    action: i32,
    /// the action the source's last position asked for
    asked: Atom,
    /// dropped: the data is being converted
    dropped: bool,
}

/// Our drag, while it is out.
struct DragOut {
    types: Vec<Atom>,
    /// the XdndAware window under the pointer, and its version
    target: Xid,
    version: i64,
    /// one of ours: no XDND, the host's own events
    ours: bool,
    accepted: bool,
    /// an XdndPosition not yet answered, and a newer one to send when it is
    waiting: bool,
    pending: bool,
    root: (i32, i32),
    time: u64,
    /// the pointer in the target, for one of ours
    at: (f32, f32),
}

#[derive(Default)]
pub(super) struct Selections {
    /// the clipboard while we own it: each target's bytes
    clip: Vec<(Atom, Vec<u8>)>,
    owner: bool,
    /// the owner's answer to our request: the property (NONE: refused)
    arrived: Option<Atom>,
    incr_out: Vec<IncrOut>,
    /// what XdndSelection gives, by target
    drag_items: Vec<(Atom, Vec<u8>)>,
    drag_in: Option<DragIn>,
    drag_out: Option<DragOut>,
}

impl X11 {
    // ---- the clipboard ----

    pub(super) fn put_clipboard(&mut self, items: Vec<(String, Vec<u8>)>) {
        let mut clip: Vec<(Atom, Vec<u8>)> = items.iter().map(|(m, b)| (self.c.atom(m), b.clone())).collect();
        // the names older X programs ask text by
        if let Some(text) = clip.iter().find(|i| i.0 == self.a.text_plain_utf8).map(|i| i.1.clone()) {
            for name in [self.a.utf8, x::XA_STRING, self.a.text] {
                if !clip.iter().any(|i| i.0 == name) {
                    clip.push((name, text.clone()));
                }
            }
        }
        self.sel.clip = clip;
        self.sel.owner = true;
        self.c.set_selection_owner(self.a.clipboard, self.main_xw(), 0);
        self.c.flush();
    }

    pub(super) fn types_of_clipboard(&mut self) -> Vec<String> {
        let atoms: Vec<Atom> = if self.sel.owner {
            self.sel.clip.iter().map(|i| i.0).collect()
        } else {
            let Some(raw) = self.convert(self.a.targets) else { return Vec::new() };
            raw.as_chunks::<8>().0.iter().map(|b| u64::from_ne_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])).collect()
        };
        atoms.into_iter().filter_map(|a| self.c.atom_name(a)).collect()
    }

    pub(super) fn read_clipboard(&mut self, mime: &str) -> Option<Vec<u8>> {
        let want = self.c.atom(mime);
        let text = want == self.a.text_plain_utf8;
        if self.sel.owner {
            return self.sel.clip.iter().find(|i| i.0 == want).map(|i| i.1.clone());
        }
        let got = self.convert(want).filter(|b| !b.is_empty());
        if got.is_none() && text { self.convert(self.a.utf8).filter(|b| !b.is_empty()) } else { got }
    }

    /// Handles events until `done` or `until`; false on time.
    fn pump_until(&mut self, until: f64, done: impl Fn(&Selections) -> bool) -> bool {
        while !done(&self.sel) {
            let left = until - now();
            if left <= 0.0 {
                return false;
            }
            if !self.c.pending() && !sys::readable(self.c.fd(), (left * 1000.0) as u32 + 1) {
                return false;
            }
            while self.c.pending() && !done(&self.sel) {
                if let Some(ev) = self.c.next_event() {
                    self.handle(ev);
                }
            }
        }
        true
    }

    /// The clipboard converted to `target` by its owner: format 8 as bytes, format 32 as
    /// the longs the property holds.
    fn convert(&mut self, target: Atom) -> Option<Vec<u8>> {
        if self.c.selection_owner(self.a.clipboard) == x::NONE {
            return None;
        }
        let (main, prop) = (self.main_xw(), self.a.dil_clip);
        self.sel.arrived = None;
        self.c.delete_property(main, prop);
        self.c.convert_selection(self.a.clipboard, target, prop, main, 0);
        self.c.flush();
        // the other events go on being handled meanwhile
        if !self.pump_until(now() + 1.5, |s| s.arrived.is_some()) || self.sel.arrived == Some(x::NONE) {
            return None;
        }
        let first = self.c.property(main, prop, x::ANY_PROPERTY_TYPE, 1 << 24, true)?;
        if first.type_ != self.a.incr {
            return Some(bytes_of(first.data));
        }
        // INCR: the delete above said "ready"; each piece is a new value of the same
        // property, read with delete on to ask for the next, until an empty one
        let until = now() + 10.0;
        let mut out = Vec::new();
        loop {
            self.sel.arrived = None;
            if !self.pump_until(until, |s| s.arrived.is_some()) {
                return None;
            }
            let Some(piece) = self.c.property(main, prop, x::ANY_PROPERTY_TYPE, 1 << 24, true) else { continue };
            let bytes = bytes_of(piece.data);
            if bytes.is_empty() {
                return (!out.is_empty()).then_some(out);
            }
            out.extend(bytes);
        }
    }

    /// What one change may carry, less room for the request itself; at most 256 KiB, so a
    /// requestor reading pieces is never kept long.
    fn piece_bytes(&self) -> usize {
        let bytes = self.c.max_request_bytes();
        let room = if bytes > 4096 { bytes - 4096 } else { bytes / 2 };
        room.min(256 * 1024)
    }

    fn ours(&self, w: Xid) -> bool {
        self.id_of(w).is_some()
    }

    fn put_answer(&mut self, requestor: Xid, prop: Atom, type_: Atom, data: Vec<u8>) {
        if data.len() <= self.piece_bytes() {
            self.c.set_property_bytes(requestor, prop, type_, &data);
            return;
        }
        // a requestor that went away never deletes again: what it left goes after a while
        let t = now();
        self.sel.incr_out.retain(|o| t - o.started <= 30.0 && !(o.requestor == requestor && o.prop == prop));
        // the deletes are heard only with PropertyChangeMask there; ours have it already
        if !self.ours(requestor) {
            self.c.select_input(requestor, x::PROPERTY_CHANGE_MASK);
        }
        let size = data.len() as u64;
        self.sel.incr_out.push(IncrOut { requestor, prop, type_, data, at: 0, started: t });
        self.c.set_property_longs(requestor, prop, self.a.incr, &[size]);
    }

    /// The requestor deleted an INCR property: the next piece, or the empty one that ends
    /// it. False when it is no transfer of ours.
    fn incr_deleted(&mut self, window: Xid, atom: Atom) -> bool {
        let Some(i) = self.sel.incr_out.iter().position(|o| o.requestor == window && o.prop == atom) else { return false };
        let piece = self.piece_bytes();
        let o = &mut self.sel.incr_out[i];
        let n = piece.min(o.data.len() - o.at);
        self.c.set_property_bytes(o.requestor, o.prop, o.type_, &o.data[o.at..o.at + n]);
        o.at += n;
        if n == 0 {
            let w = o.requestor;
            self.sel.incr_out.remove(i);
            if !self.sel.incr_out.iter().any(|o| o.requestor == w) && !self.ours(w) {
                self.c.select_input(w, 0);
            }
        }
        self.c.flush();
        true
    }

    fn answer_request(&mut self, requestor: Xid, selection: Atom, target: Atom, property: Atom, time: u64) {
        let prop = if property != x::NONE { property } else { target };
        let items = if selection == self.a.xdnd_selection {
            Some(&self.sel.drag_items)
        } else if selection == self.a.clipboard && self.sel.owner {
            Some(&self.sel.clip)
        } else {
            None
        };
        let mut given = x::NONE;
        if let Some(items) = items.filter(|i| !i.is_empty()) {
            if target == self.a.targets {
                let mut t = vec![self.a.targets];
                t.extend(items.iter().map(|i| i.0));
                self.c.set_property_longs(requestor, prop, x::XA_ATOM, &t);
                given = prop;
            } else if let Some(data) = items.iter().find(|i| i.0 == target).map(|i| i.1.clone()) {
                let type_ = if target == self.a.text { self.a.utf8 } else { target };
                self.put_answer(requestor, prop, type_, data);
                given = prop;
            }
        }
        self.c.send_selection_notify(requestor, selection, target, given, time);
    }

    /// The selection protocol's events; true when the event was one of them.
    pub(super) fn selection_event(&mut self, ev: &x::Event) -> bool {
        match *ev {
            x::Event::SelectionRequest { requestor, selection, target, property, time } => {
                self.answer_request(requestor, selection, target, property, time);
                true
            }
            x::Event::SelectionClear { selection } => {
                if selection == self.a.xdnd_selection {
                    self.sel.drag_items.clear(); // another drag took it
                } else if selection == self.a.clipboard {
                    self.sel.owner = false;
                    self.sel.clip.clear();
                }
                true
            }
            x::Event::SelectionNotify { selection, property } => {
                if selection == self.a.xdnd_selection {
                    self.drop_arrived(property);
                } else {
                    self.sel.arrived = Some(property);
                }
                true
            }
            x::Event::Property { window, atom, new_value } => {
                if !new_value && self.incr_deleted(window, atom) {
                    return true;
                }
                // a piece of an INCR transfer to us
                if window == self.main_xw() && atom == self.a.dil_clip {
                    if new_value {
                        self.sel.arrived = Some(atom);
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    // ---- drags from other apps ----

    /// The keys held, for the drag over a window of ours (another app's, or ours out on the
    /// display): the window has not the keyboard, but the server says what is down with the
    /// pointer's place. A DropArea proposes by them, and the answer to the source is the
    /// action it took.
    fn say_drag_keys(&mut self) {
        let mask = self.c.query_pointer().map_or(0, |p| p.2);
        let mut modifiers = 0;
        for (bit, key) in [(x::SHIFT_MASK, keys::ShiftModifier), (x::CONTROL_MASK, keys::ControlModifier), (x::MOD1_MASK, keys::AltModifier)] {
            if mask & bit != 0 {
                modifiers |= key;
            }
        }
        // Under Xwayland, with the drag come from a Wayland program, the X server has not the
        // keyboard and its word of the keys is an old one. What the compositor's bridge does
        // pass on is the action the keys forced, as the one the source asks for: a move asked
        // for is Shift held (a copy says nothing: it is also what is asked for with no key).
        if self.sel.drag_out.is_none() && self.sel.drag_in.as_ref().is_some_and(|d| d.asked == self.a.xdnd_move) && modifiers & keys::ControlModifier == 0 {
            modifiers |= keys::ShiftModifier;
        }
        self.events.push(Event::DragKeys { supported: COPY_ACTION | MOVE_ACTION | LINK_ACTION, modifiers });
    }

    fn action_atom(&self, action: i32) -> i64 {
        match action {
            0 => 0,
            MOVE_ACTION => self.a.xdnd_move as i64,
            LINK_ACTION => self.a.xdnd_link as i64,
            _ => self.a.xdnd_copy as i64,
        }
    }

    /// The end of a drag from outside, with the action it was taken with (0: it was not).
    fn finished(&self, d_source: Xid, window: Xid, action: i32) {
        let data = [window as i64, i64::from(action != 0), self.action_atom(action), 0, 0];
        self.c.send_client_message(d_source, d_source, self.a.xdnd_finished, data, 0);
    }

    pub(super) fn dnd_message(&mut self, id: WinId, message_type: Atom, data: [i64; 5]) {
        let Some(window) = self.win_ref(id).map(|w| w.xw) else { return };
        if message_type == self.a.xdnd_status {
            self.drag_status(data);
            return;
        }
        let source = data[0] as Xid;
        if message_type == self.a.xdnd_enter {
            let types: Vec<Atom> = if data[1] & 1 != 0 {
                self.c.property(source, self.a.xdnd_type_list, x::XA_ATOM, 1024, false).map_or_else(Vec::new, x::Property::longs)
            } else {
                data[2..5].iter().filter(|&&t| t != 0).map(|&t| t as Atom).collect()
            };
            let take = [self.a.uri_list, self.a.utf8, self.a.text_plain_utf8, self.a.text_plain].into_iter().find(|w| types.contains(w)).unwrap_or(x::NONE);
            let mimes = types.iter().filter_map(|&t| self.c.atom_name(t)).collect();
            self.sel.drag_in = Some(DragIn { source, version: (data[1] >> 24) & 0xFF, window, take, mimes, at: (0.0, 0.0), entered: false, action: 0, asked: x::NONE, dropped: false });
            return;
        }
        let Some(d) = self.sel.drag_in.as_mut().filter(|d| d.source == source) else { return };
        if message_type == self.a.xdnd_position {
            let (rx, ry) = (((data[2] >> 16) & 0xFFFF) as i32, (data[2] & 0xFFFF) as i32);
            let window = d.window;
            let (wx, wy) = self.c.translate(self.c.root(), window, rx, ry).map_or((0, 0), |t| (t.0, t.1));
            let Some(d) = self.sel.drag_in.as_mut() else { return };
            d.at = (wx as f32, wy as f32);
            d.asked = if d.version >= 2 { data[4] as Atom } else { x::NONE };
            if d.take == x::NONE {
                self.answer_drag(0);
                return;
            }
            d.entered = true;
            let mimes = d.mimes.clone();
            self.say_drag_keys();
            self.events.push(Event::DragOver { win: id, x: wx as f32, y: wy as f32, mimes });
        } else if message_type == self.a.xdnd_leave {
            // Let go over us and its data asked for: a source that says Leave before the data
            // has come (the compositor's bridge from Wayland does) has not taken the drop back.
            if d.dropped {
                return;
            }
            if d.entered {
                self.events.push(Event::DragLeave { win: id });
            }
            self.sel.drag_in = None;
        } else if message_type == self.a.xdnd_drop {
            if d.take == x::NONE || d.action == 0 {
                let (source, window, entered) = (d.source, d.window, d.entered);
                if entered {
                    self.events.push(Event::DragLeave { win: id });
                }
                self.finished(source, window, 0);
                self.sel.drag_in = None;
                return;
            }
            // the data comes as a SelectionNotify
            d.dropped = true;
            let (take, version) = (d.take, d.version);
            let time = if version >= 1 { data[2] as u64 } else { 0 };
            // the keys are read now, as it is let go: by the time the data has come they may
            // be up
            self.say_drag_keys();
            let (main, prop) = (self.main_xw(), self.a.dil_dnd);
            self.c.delete_property(main, prop);
            self.c.convert_selection(self.a.xdnd_selection, take, prop, main, time);
            self.c.flush();
        }
    }

    /// The host's word on the drag over our window: the action it would be taken with (0: it
    /// would not).
    pub(super) fn answer_drag(&mut self, action: i32) {
        let accept = action != 0;
        // our own drag over our own window
        if let Some(o) = self.sel.drag_out.as_mut().filter(|o| o.ours) {
            o.accepted = accept;
            return;
        }
        let atom = self.action_atom(action);
        let Some(d) = self.sel.drag_in.as_mut().filter(|d| !d.dropped) else { return };
        d.action = action;
        // 2: send positions even inside the same rectangle
        let data = [d.window as i64, i64::from(accept) | 2, 0, 0, atom];
        let source = d.source;
        self.c.send_client_message(source, source, self.a.xdnd_status, data, 0);
    }

    fn drop_arrived(&mut self, property: Atom) {
        let Some(d) = self.sel.drag_in.take() else { return };
        if !d.dropped {
            return;
        }
        let body = if property != x::NONE { self.c.property(self.main_xw(), self.a.dil_dnd, x::ANY_PROPERTY_TYPE, 1 << 24, true).map_or_else(Vec::new, x::Property::bytes) } else { Vec::new() };
        let Some(win) = self.id_of(d.window) else { return };
        let mime = if d.take == self.a.uri_list { "text/uri-list" } else { "text/plain" };
        let took = !body.is_empty();
        if took {
            self.events.push(Event::Drop { win, x: d.at.0, y: d.at.1, data: vec![(mime.to_string(), body)] });
        } else {
            self.events.push(Event::DragLeave { win });
        }
        self.finished(d.source, d.window, if took { d.action } else { 0 });
        if let Some(w) = self.win(win) {
            w.win.wants_frame = true;
        }
    }

    // ---- our drag going out ----

    pub(super) fn start_drag(&mut self, data: Vec<(String, Vec<u8>)>) -> bool {
        let Some((rx, ry, mask)) = self.c.query_pointer() else { return false };
        // let go already, or a touch: it stays in the app
        if self.sel.drag_out.is_some() || data.is_empty() || mask & x::BUTTON_MASKS == 0 {
            return false;
        }
        let mut items: Vec<(Atom, Vec<u8>)> = Vec::new();
        for (m, b) in &data {
            if m.starts_with("text/plain") {
                for name in [self.a.utf8, self.a.text_plain_utf8, self.a.text_plain] {
                    if !items.iter().any(|i| i.0 == name) {
                        items.push((name, b.clone()));
                    }
                }
            } else {
                items.push((self.c.atom(m), b.clone()));
            }
        }
        let main = self.main_xw();
        // The grab is taken on a window that is on screen: the main one is not when the program
        // shows only Window elements, and a grab on it was refused as not viewable -- no drag
        // out ever began. The one the pointer is in, then.
        let on = self.wins.iter().flatten().filter(|w| w.mapped).find(|w| w.win.mouse.held != 0 || w.win.mouse.hovering).map_or(main, |w| w.xw);
        if !self.c.grab(on) {
            return false;
        }
        let types: Vec<Atom> = items.iter().map(|i| i.0).collect();
        self.c.set_property_longs(main, self.a.xdnd_type_list, x::XA_ATOM, &types);
        self.c.set_selection_owner(self.a.xdnd_selection, main, 0);
        self.sel.drag_items = items;
        self.sel.drag_out = Some(DragOut { types, target: x::NONE, version: 0, ours: false, accepted: false, waiting: false, pending: false, root: (rx, ry), time: 0, at: (0.0, 0.0) });
        // the grab has the pointer from here: what each of our windows held is cancelled
        for w in self.wins.iter_mut().flatten() {
            w.win.cancel = true;
            w.win.wants_frame = true;
        }
        self.drag_motion((rx, ry), 0);
        self.c.flush();
        true
    }

    /// The events our grab brings while we drag; true when the event was the drag's.
    pub(super) fn out_event(&mut self, ev: &x::Event) -> bool {
        if self.sel.drag_out.is_none() {
            return false;
        }
        match *ev {
            x::Event::Motion { x_root, y_root, time, .. } => {
                self.drag_motion((x_root, y_root), time);
                true
            }
            x::Event::Button { down, button, x_root, y_root, time, .. } => {
                // a wheel notch is not the end of it
                if !down && !(4..=7).contains(&button) {
                    self.drag_release((x_root, y_root), time);
                }
                true
            }
            x::Event::Key { down, keycode, .. } => {
                const XK_ESCAPE: u32 = 0xFF1B;
                if down && keycode == self.c.keycode_of(XK_ESCAPE) {
                    self.drag_leave();
                    self.drag_finish(false);
                }
                true
            }
            x::Event::XiMotion { .. } => true,
            _ => false,
        }
    }

    /// The XdndAware window under the root point, below its window manager's frame, and the
    /// version it speaks.
    fn xdnd_target(&self, at: (i32, i32)) -> (Xid, i64) {
        let mut w = self.c.root();
        for _ in 0..16 {
            let Some((_, _, child)) = self.c.translate(self.c.root(), w, at.0, at.1) else { break };
            if child == x::NONE {
                break;
            }
            w = child;
            if let Some(v) = self.c.property(w, self.a.xdnd_aware, x::XA_ATOM, 1, false).and_then(|p| p.longs().first().copied())
                && v >= 3
            {
                return (w, v as i64);
            }
        }
        (x::NONE, 0)
    }

    fn drag_send(&self, to: Xid, type_: Atom, l1: i64, l2: i64, l3: i64, l4: i64) {
        self.c.send_client_message(to, to, type_, [self.main_xw() as i64, l1, l2, l3, l4], 0);
    }

    fn drag_motion(&mut self, at: (i32, i32), time: u64) {
        let (target, version) = self.xdnd_target(at);
        let ours_id = self.id_of(target);
        let Some(o) = self.sel.drag_out.as_mut() else { return };
        o.root = at;
        o.time = time;
        if target != o.target {
            self.drag_leave();
            let Some(o) = self.sel.drag_out.as_mut() else { return };
            o.target = target;
            o.version = version.min(5);
            o.ours = ours_id.is_some();
            o.accepted = false;
            o.waiting = false;
            o.pending = false;
            if target != x::NONE && !o.ours {
                let n = o.types.len();
                let t = |i: usize| o.types.get(i).map_or(0, |&a| a as i64);
                let (l1, l2, l3, l4) = ((o.version << 24) | i64::from(n > 3), t(0), t(1), t(2));
                self.drag_send(target, self.a.xdnd_enter, l1, l2, l3, l4);
            }
        }
        if target == x::NONE {
            return;
        }
        if let Some(id) = ours_id {
            let (wx, wy) = self.c.translate(self.c.root(), target, at.0, at.1).map_or((0, 0), |t| (t.0, t.1));
            let mimes: Vec<String> = self.sel.drag_items.iter().filter_map(|i| self.c.atom_name(i.0)).collect();
            if let Some(o) = self.sel.drag_out.as_mut() {
                o.at = (wx as f32, wy as f32);
            }
            self.say_drag_keys();
            self.events.push(Event::DragOver { win: id, x: wx as f32, y: wy as f32, mimes });
            if let Some(w) = self.win(id) {
                w.win.wants_frame = true;
            }
        } else if let Some(o) = self.sel.drag_out.as_mut() {
            if o.waiting {
                o.pending = true;
            } else {
                self.drag_position();
            }
        }
    }

    fn drag_position(&mut self) {
        let Some(o) = self.sel.drag_out.as_mut() else { return };
        o.waiting = true;
        let (target, at, time) = (o.target, o.root, o.time);
        let xy = (i64::from(at.0) << 16) | i64::from(at.1 & 0xFFFF);
        self.drag_send(target, self.a.xdnd_position, 0, xy, time as i64, self.a.xdnd_copy as i64);
    }

    fn drag_status(&mut self, data: [i64; 5]) {
        let Some(o) = self.sel.drag_out.as_mut().filter(|o| o.target == data[0] as Xid) else { return };
        o.waiting = false;
        o.accepted = data[1] & 1 != 0;
        if std::mem::take(&mut o.pending) {
            self.drag_position();
        }
    }

    fn drag_leave(&mut self) {
        let Some(o) = self.sel.drag_out.as_mut() else { return };
        let target = std::mem::replace(&mut o.target, x::NONE);
        let ours = o.ours;
        if target == x::NONE {
            return;
        }
        if ours {
            if let Some(win) = self.id_of(target) {
                self.events.push(Event::DragLeave { win });
            }
        } else {
            self.drag_send(target, self.a.xdnd_leave, 0, 0, 0, 0);
        }
    }

    fn drag_release(&mut self, at: (i32, i32), time: u64) {
        self.drag_motion(at, time);
        let Some(o) = self.sel.drag_out.as_ref() else { return };
        let (target, ours, accepted, pos) = (o.target, o.ours, o.accepted, o.at);
        let mut taken = false;
        if target != x::NONE && ours {
            // the tree decides: whether anything is there to take it
            if let Some(win) = self.id_of(target) {
                let data = self.sel.drag_items.iter().filter_map(|i| Some((self.c.atom_name(i.0)?, i.1.clone()))).collect();
                self.events.push(Event::Drop { win, x: pos.0, y: pos.1, data });
                taken = accepted;
            }
        } else if target != x::NONE && accepted {
            self.drag_send(target, self.a.xdnd_drop, 0, time as i64, 0, 0);
            taken = true;
        } else {
            self.drag_leave();
        }
        self.drag_finish(taken);
    }

    /// The drop is reported as soon as it is sent: the other app's XdndFinished is not
    /// waited for.
    fn drag_finish(&mut self, taken: bool) {
        self.c.ungrab();
        self.c.flush();
        self.sel.drag_out = None;
        self.events.push(Event::DragOutEnded { taken, moved: false });
        self.wake_all();
    }
}

fn bytes_of(d: x::PropData) -> Vec<u8> {
    match d {
        x::PropData::Bytes(b) => b,
        x::PropData::Longs(l) => l.iter().flat_map(|v| v.to_ne_bytes()).collect(),
    }
}
