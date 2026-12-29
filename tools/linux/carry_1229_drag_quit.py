"""Carries dil's Linux changes of 2026-12-28 into rdil's Linux host: a drag over a window heard
with its keys and answered with the action it would be taken with (Wayland and X11), the files a
drag carries read before the drop, a Window brought forward with a token of the app's own, a token
for a program about to be started, and SIGTERM / SIGINT asking the Windows to close first.

A record of the edit (each anchor must match once, so it runs once). From rdil's root:
    python tools/linux/carry_1229_drag_quit.py [--write]
"""
import sys

WRITE = '--write' in sys.argv
OUT = {}


def edit(path, pairs):
    raw = open(path, encoding='utf-8', newline='').read()
    crlf = '\r\n' in raw
    s = raw.replace('\r\n', '\n')
    for old, new in pairs:
        n = s.count(old)
        if n != 1:
            sys.exit(f'{path}: {n} matches for {old[:90]!r}')
        s = s.replace(old, new)
    print(f'{path}: {len(pairs)} edits')
    OUT[path] = s.replace('\n', '\r\n') if crlf else s


H = 'crates/rdil-host-linux/src/'

edit('crates/rdil-sys/src/linux/sys.rs', [
    ("""/// Whether SIGINT or SIGTERM came.
pub fn quit_signalled() -> bool {
    SIGNALLED.load(Ordering::Acquire) != 0
}""", """/// Whether SIGINT or SIGTERM came since this was last asked.
pub fn take_quit_signal() -> bool {
    SIGNALLED.swap(0, Ordering::AcqRel) != 0
}"""),
])

edit('crates/rdil-sys/src/linux/x11.rs', [
    ("pub const LOCK_MASK: c_uint = 1 << 1;\n", """pub const SHIFT_MASK: c_uint = 1;
pub const LOCK_MASK: c_uint = 1 << 1;
pub const CONTROL_MASK: c_uint = 1 << 2;
pub const MOD1_MASK: c_uint = 1 << 3;
"""),
])

edit(H + 'display.rs', [
    ("""    DragOver { win: WinId, x: f32, y: f32, mimes: Vec<String> },
""", """    DragOver { win: WinId, x: f32, y: f32, mimes: Vec<String> },
    /// What the drag over a window allows and the keys held with it, as far as the window
    /// system tells (the window has not the keyboard): said before the DragOver it goes with,
    /// and by itself when the keys change.
    DragKeys { supported: i32, modifiers: i32 },
    /// The text/uri-list another app's drag carries, read before the drop (Wayland).
    DragCarries { uris: Vec<u8> },
"""),
    ("""    fn drag_accept(&mut self, _accept: bool) {}
""", """    fn drag_accept(&mut self, _accept: bool) {}
    /// ...with the action it would be taken with (Dil.DropAction's; 0: refused).
    /// `after_frame`: said after a frame, which has heard the keys last told.
    fn drag_answer(&mut self, action: i32, _after_frame: bool) {
        self.drag_accept(action != 0);
    }
    /// An xdg-activation token for a program the app is about to start, made with the last
    /// input the app had: handed over as XDG_ACTIVATION_TOKEN, it lets that program's window
    /// come to the front. Waits for the compositor's answer. Empty where there is no such
    /// thing (X11, an old compositor) or no window of the app has had input.
    fn launch_token(&mut self) -> String {
        String::new()
    }
"""),
])

edit(H + 'clipboard.rs', [
    ("""const TEXT: &str = "text/plain;charset=utf-8";
""", """/// A token for a program about to be started (Display::launch_token). The frame thread's.
pub fn launch_token() -> String {
    with(Display::launch_token)
}

const TEXT: &str = "text/plain;charset=utf-8";
"""),
])

edit(H + 'session.rs', [
    ("""/// whether it would be taken. Our own drag is taken whatever it carries.
pub fn drag_over(""", """/// whether it would be taken (the tree's `external_drag_action` says how). Our own drag is
/// taken whatever it carries.
pub fn drag_over("""),
])

edit(H + 'app.rs', [
    ("""    dirty: bool,
    screens_changed: bool,
""", """    dirty: bool,
    /// a drag from outside over a window: where, for the answer after each frame
    drag_at: Option<(WinId, rdil_ui::Vec2)>,
    /// SIGTERM or SIGINT came and the Windows were asked to close; until when they are
    /// waited for (0: not)
    term_asked: bool,
    term_until: f64,
    screens_changed: bool,
"""),
    ("""        dirty: true,
        screens_changed: true,
""", """        dirty: true,
        drag_at: None,
        term_asked: false,
        term_until: 0.0,
        screens_changed: true,
"""),
    ("""                let accept = !self.blocked(win) && session::drag_over(&mut self.cx.tree, root, x, y, &mimes);
                self.d(|d| d.drag_accept(accept));
                self.dirty = true;
            }
            Event::DragLeave { .. } => {
                self.cx.tree.external_drag_leave();
""", """                let accept = !self.blocked(win) && session::drag_over(&mut self.cx.tree, root, x, y, &mimes);
                let action = if accept { self.cx.tree.external_drag_action() } else { 0 };
                self.d(|d| d.drag_answer(action, false));
                self.drag_at = Some((win, rdil_ui::Vec2::new(x, y)));
                self.dirty = true;
            }
            Event::DragKeys { supported, modifiers } => {
                self.cx.tree.external_drag_actions(supported, modifiers);
                self.dirty = true;
            }
            Event::DragCarries { uris } => self.cx.tree.external_drag_carries(clipboard::paths_of(&String::from_utf8_lossy(&uris))),
            Event::DragLeave { .. } => {
                self.drag_at = None;
                self.cx.tree.external_drag_leave();
"""),
    ("""                let root = self.content_root(win);
                session::drop(""", """                self.drag_at = None;
                let root = self.content_root(win);
                session::drop("""),
    ("""        if sys::quit_signalled() || QUIT.load(Ordering::Acquire) {
            return false;
        }
""", """        if QUIT.load(Ordering::Acquire) || self.ended_by_signal() {
            return false;
        }
"""),
    ("""        if self.frame_due() || now() >= self.task_at {
            self.draw_frame();
        }
        !self.quit
    }
""", """        if self.frame_due() || now() >= self.task_at {
            self.draw_frame();
            self.drag_again();
        }
        !self.quit
    }

    /// A drag over us: the answer after the frame that heard of new keys, or in which a
    /// DropArea took another verdict.
    fn drag_again(&mut self) {
        let Some((win, at)) = self.drag_at else { return };
        if !self.cx.tree.external_drag_active() {
            return;
        }
        let action = if !self.blocked(win) && self.cx.tree.external_drag_over(at) { self.cx.tree.external_drag_action() } else { 0 };
        self.d(|d| d.drag_answer(action, true));
    }

    /// Asked to end by a signal (a `kill`, a logout, Ctrl+C in a terminal); true when the app
    /// is to end now. An app of Window elements has its windows asked first, as their close
    /// buttons ask -- it ends by itself once the last is down, having done what it does at its
    /// end (a file manager writes which windows were open). One still up a second later
    /// refused (a question of its own is open: work not saved, a job running) and the app
    /// stays; a second signal ends it whatever is open. With no Window up: at once.
    fn ended_by_signal(&mut self) -> bool {
        use rdil_ui::window;
        if sys::take_quit_signal() {
            if self.term_asked || window::count(&self.cx) == 0 {
                window::before_quit(&mut self.cx);
                return true;
            }
            self.term_asked = true;
            self.term_until = now() + 1.0;
            window::close_all(&mut self.cx);
            self.dirty = true;
        }
        if self.term_until > 0.0 {
            if window::count(&self.cx) == 0 {
                window::before_quit(&mut self.cx);
                return true;
            }
            if now() >= self.term_until {
                self.term_until = 0.0;
            } else {
                self.dirty = true; // frames until then: the closes are done in them
            }
        }
        false
    }
"""),
])

edit(H + 'wayland/data.rs', [
    ("""struct Offer {
    id: Id,
    mimes: Vec<String>,
}
""", """struct Offer {
    id: Id,
    mimes: Vec<String>,
    /// what its source allows (wl_data_offer.source_actions)
    actions: u32,
}
"""),
    ("""    y: f32,
    serial: u32,
}
""", """    y: f32,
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
"""),
    ("""    pub(super) fn dnd_accept(&mut self, accept: bool) {
        let Some(d) = &self.data.drag else { return };
        let (offer, serial) = (d.offer, d.serial);
""", """    /// What the drag over us allows, in Dil.DropAction's.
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
"""),
    ("""            use wl_data_device_manager::dnd_action as a;
            let (actions, preferred) = if accept { (a::COPY | a::MOVE, a::COPY) } else { (a::NONE, a::NONE) };
            self.conn.request(offer, wl_data_offer::req::SET_ACTIONS, &[Arg::Uint(actions), Arg::Uint(preferred)]);
        }
        self.conn.flush();
    }
""", """            if said != Some(say) {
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
"""),
    ("""            "wl_data_offer" => {
                if e.opcode == wl_data_offer::ev::OFFER
                    && let Some(o) = self.data.offers.iter_mut().find(|o| o.id == e.id)
                {
                    o.mimes.push(e.str(0).to_string());
                }
            }
""", """            "wl_data_offer" => match e.opcode {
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
"""),
    ("Offer { id: e.object(0), mimes: Vec::new() }", "Offer { id: e.object(0), mimes: Vec::new(), actions: 0 }"),
    ("y: e.fixed(3) as f32 * k, serial: e.uint(0) };", "y: e.fixed(3) as f32 * k, serial: e.uint(0), ..Drag::default() };"),
    ("""                self.events.push(Event::DragOver { win, x: d.x, y: d.y, mimes });
                self.data.drag = Some(d);
""", """                // Another app's files are read now, not at the drop alone: the app can say what
                // a drop of *these* would do while they are still over it. Ours the tree knows.
                let uris = if self.data.out.is_none() && mimes.iter().any(|m| m == "text/uri-list") { self.receive(d.offer, "text/uri-list").unwrap_or_default() } else { Vec::new() };
                self.events.push(Event::DragCarries { uris });
                let (x, y) = (d.x, d.y);
                self.take_dnd();
                self.data.drag = Some(d);
                self.dnd_say_keys();
                self.events.push(Event::DragOver { win, x, y, mimes });
"""),
    ("""                if let Some(d) = self.data.drag.take() {
                    self.events.push(Event::DragLeave""", """                if let Some(d) = self.take_dnd() {
                    self.events.push(Event::DragLeave"""),
    ("""                let Some(d) = self.data.drag.take() else { return };
                let data =""", """                let Some(d) = self.take_dnd() else { return };
                let data ="""),
    ("""                if self.conn.version(d.offer) >= 3 {
                    self.conn.request(d.offer, wl_data_offer::req::FINISH""", """                // (finishing one we refused is a protocol error)
                if self.conn.version(d.offer) >= 3 && d.said.is_some_and(|s| s.0 != 0) {
                    self.conn.request(d.offer, wl_data_offer::req::FINISH"""),
    ("""use crate::display::{Event, WinId};
""", """use crate::display::{Event, WinId};
use rdil_core::keys;
"""),
    ("""use std::os::fd::{AsFd, AsRawFd, OwnedFd};
""", """use std::os::fd::{AsFd, AsRawFd, OwnedFd};

use rdil_ui::drop::{COPY_ACTION, MOVE_ACTION};
"""),
])

edit(H + 'wayland/input.rs', [
    ("""                self.lifecycle();
            }
            wl_keyboard::ev::LEAVE => {""", """                self.lifecycle();
                self.raise_wanted_now();
            }
            wl_keyboard::ev::LEAVE => {"""),
])

edit(H + 'wayland/mod.rs', [
    ("""    /// the popups with an xdg_popup, bottom first: xdg-shell's popups are a stack
    popup_stack: Vec<WinId>,
}
""", """    /// the popups with an xdg_popup, bottom first: xdg-shell's popups are a stack
    popup_stack: Vec<WinId>,
    /// A Window asked forward while no window of the app had the keyboard -- the windows a
    /// session opens at the start, one of them the one used last: asked again once one has it
    /// (a compositor lets a window come forward only for a token made with the keyboard's own
    /// serial).
    raise_wanted: Option<WinId>,
    /// a token asked for to bring a window of ours forward, and which
    raise_token: Option<(Id, WinId)>,
    /// a token asked for a program about to be started, and it once it came
    launch: Option<(Id, Option<String>)>,
}
"""),
    ("""            popup_stack: Vec::new(),
        };
""", """            popup_stack: Vec::new(),
            raise_wanted: None,
            raise_token: None,
            launch: None,
        };
"""),
    ("""            "wl_callback" => {
                let main = WinId::MAIN.0 as usize;
""", """            "xdg_activation_token_v1" => {
                if e.opcode == xdg_activation_token_v1::ev::DONE {
                    self.token_came(e.id, e.str(0).to_string());
                }
            }
            "wl_callback" => {
                if self.dnd_synced(e.id) {
                    return;
                }
                let main = WinId::MAIN.0 as usize;
"""),
    ("""    fn export_main(&mut self) {""", """    /// A token asked for with the last input's serial, for the window with the keyboard.
    fn ask_token(&mut self) -> Id {
        let t = self.conn.create(self.g.activation, xdg_activation_v1::req::GET_ACTIVATION_TOKEN, &[Arg::NewId], &XDG_ACTIVATION_TOKEN_V1, 1);
        self.conn.request(t, xdg_activation_token_v1::req::SET_SERIAL, &[Arg::Uint(self.input_serial), Arg::Object(self.g.seat)]);
        if let Some(s) = self.surf_ref(self.seat.focus).map(|s| s.surface) {
            self.conn.request(t, xdg_activation_token_v1::req::SET_SURFACE, &[Arg::Object(s)]);
        }
        self.conn.request(t, xdg_activation_token_v1::req::COMMIT, &[]);
        t
    }

    fn drop_token(&mut self, t: Id) {
        self.conn.destroy(t, Some(xdg_activation_token_v1::req::DESTROY));
    }

    fn token_came(&mut self, id: Id, token: String) {
        if let Some(l) = self.launch.as_mut().filter(|l| l.0 == id) {
            l.1 = Some(token);
        } else if let Some((t, win)) = self.raise_token.take_if(|r| r.0 == id) {
            self.drop_token(t);
            self.raise(win, &token);
        }
    }

    /// A window of ours asked forward by the app itself: with a token of our own.
    fn raise_by_input(&mut self, id: WinId) {
        if self.popup_stack.contains(&id) || self.surf_ref(id).is_none() {
            return;
        }
        // No window of the app has the keyboard yet (the start): there is nothing to make a
        // token with that a compositor would honour. Asked again when one has it.
        if !self.seat.focused || self.input_serial == 0 || self.g.seat.is_none() {
            self.raise_wanted = Some(id);
            return;
        }
        self.raise_wanted = None;
        // asked again before the last answer: that one is not wanted now
        if let Some((old, _)) = self.raise_token.take() {
            self.drop_token(old);
        }
        let t = self.ask_token();
        self.raise_token = Some((t, id));
        self.conn.flush();
    }

    fn raise_wanted_now(&mut self) {
        if let Some(id) = self.raise_wanted.take() {
            self.raise_by_input(id);
        }
    }

    fn export_main(&mut self) {"""),
    ("""        if token.is_empty() || self.g.activation.is_none() {
            return;
        }
""", """        if self.g.activation.is_none() {
            return;
        }
        if token.is_empty() {
            self.raise_by_input(id);
            return;
        }
"""),
    ("""        self.dnd_accept(accept);
    }
""", """        self.dnd_answer(i32::from(accept), false);
    }

    fn drag_answer(&mut self, action: i32, after_frame: bool) {
        self.dnd_answer(action, after_frame);
    }

    fn launch_token(&mut self) -> String {
        if self.g.activation.is_none() || self.g.seat.is_none() || self.input_serial == 0 {
            return String::new();
        }
        let t = self.ask_token();
        self.launch = Some((t, None));
        // the compositor answers a token request at once: two round trips at most
        for _ in 0..2 {
            self.roundtrip();
            if self.dead || self.launch.as_ref().is_none_or(|l| l.1.is_some()) {
                break;
            }
        }
        self.drop_token(t);
        self.launch.take().and_then(|l| l.1).unwrap_or_default()
    }
"""),
])

edit(H + 'x11/mod.rs', [
    ("    xdnd_copy: Atom,\n", "    xdnd_copy: Atom,\n    xdnd_move: Atom,\n    xdnd_link: Atom,\n"),
    ("""            xdnd_copy: a("XdndActionCopy"),
""", """            xdnd_copy: a("XdndActionCopy"),
            xdnd_move: a("XdndActionMove"),
            xdnd_link: a("XdndActionLink"),
"""),
    ("""        self.accept_drag(accept);
    }
""", """        self.answer_drag(i32::from(accept));
    }

    fn drag_answer(&mut self, action: i32, _after_frame: bool) {
        self.answer_drag(action);
    }
"""),
])

edit(H + 'x11/selection.rs', [
    ("""    entered: bool,
    accepted: bool,
    /// dropped: the data is being converted
""", """    entered: bool,
    /// the action it would be taken with, as last answered (0: refused)
    action: i32,
    /// the action the source's last position asked for
    asked: Atom,
    /// dropped: the data is being converted
"""),
    ("""    fn finished(&self, d_source: Xid, window: Xid, took: bool) {
        let data = [window as i64, i64::from(took), if took { self.a.xdnd_copy as i64 } else { 0 }, 0, 0];
""", """    /// The keys held, for the drag over a window of ours (another app's, or ours out on the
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
"""),
    ("entered: false, accepted: false, dropped: false });", "entered: false, action: 0, asked: x::NONE, dropped: false });"),
    ("""            d.at = (wx as f32, wy as f32);
            if d.take == x::NONE {
                self.accept_drag(false);
                return;
            }
            d.entered = true;
            let mimes = d.mimes.clone();
""", """            d.at = (wx as f32, wy as f32);
            d.asked = if d.version >= 2 { data[4] as Atom } else { x::NONE };
            if d.take == x::NONE {
                self.answer_drag(0);
                return;
            }
            d.entered = true;
            let mimes = d.mimes.clone();
            self.say_drag_keys();
"""),
    ("""        } else if message_type == self.a.xdnd_leave {
            if d.entered {""", """        } else if message_type == self.a.xdnd_leave {
            // Let go over us and its data asked for: a source that says Leave before the data
            // has come (the compositor's bridge from Wayland does) has not taken the drop back.
            if d.dropped {
                return;
            }
            if d.entered {"""),
    ("            if d.take == x::NONE || !d.accepted {", "            if d.take == x::NONE || d.action == 0 {"),
    ("                self.finished(source, window, false);", "                self.finished(source, window, 0);"),
    ("""            let time = if version >= 1 { data[2] as u64 } else { 0 };
            let (main, prop)""", """            let time = if version >= 1 { data[2] as u64 } else { 0 };
            // the keys are read now, as it is let go: by the time the data has come they may
            // be up
            self.say_drag_keys();
            let (main, prop)"""),
    ("""    /// The host's word on the drag over our window.
    pub(super) fn accept_drag(&mut self, accept: bool) {""", """    /// The host's word on the drag over our window: the action it would be taken with (0: it
    /// would not).
    pub(super) fn answer_drag(&mut self, action: i32) {
        let accept = action != 0;"""),
    ("""        let Some(d) = self.sel.drag_in.as_mut() else { return };
        d.accepted = accept;
        // 2: send positions even inside the same rectangle
        let data = [d.window as i64, i64::from(accept) | 2, 0, 0, if accept { self.a.xdnd_copy as i64 } else { 0 }];
        let source = d.source;
""", """        let atom = self.action_atom(action);
        let Some(d) = self.sel.drag_in.as_mut().filter(|d| !d.dropped) else { return };
        d.action = action;
        // 2: send positions even inside the same rectangle
        let data = [d.window as i64, i64::from(accept) | 2, 0, 0, atom];
        let source = d.source;
"""),
    ("        self.finished(d.source, d.window, took);", "        self.finished(d.source, d.window, if took { d.action } else { 0 });"),
    ("""        let main = self.main_xw();
        if !self.c.grab(main) {
            return false;
        }
""", """        let main = self.main_xw();
        // The grab is taken on a window that is on screen: the main one is not when the program
        // shows only Window elements, and a grab on it was refused as not viewable -- no drag
        // out ever began. The one the pointer is in, then.
        let on = self.wins.iter().flatten().filter(|w| w.mapped).find(|w| w.win.mouse.held != 0 || w.win.mouse.hovering).map_or(main, |w| w.xw);
        if !self.c.grab(on) {
            return false;
        }
"""),
    ("""                o.at = (wx as f32, wy as f32);
            }
            self.events.push(Event::DragOver""", """                o.at = (wx as f32, wy as f32);
            }
            self.say_drag_keys();
            self.events.push(Event::DragOver"""),
    ("""use crate::display::{Event, WinId, now};
""", """use crate::display::{Event, WinId, now};
use rdil_core::keys;
"""),
    ("""use rdil_sys::linux::x11::{self as x, Atom, Xid};
""", """use rdil_sys::linux::x11::{self as x, Atom, Xid};
use rdil_ui::drop::{COPY_ACTION, LINK_ACTION, MOVE_ACTION};
"""),
])

edit('preview/shell/src/linux.rs', [
    ("                Event::Screens | Event::DismissPopups => {}", "                Event::Screens | Event::DismissPopups | Event::DragKeys { .. } | Event::DragCarries { .. } => {}"),
])

if WRITE:
    for path, s in OUT.items():
        open(path, 'w', encoding='utf-8', newline='').write(s)
    print('written')
