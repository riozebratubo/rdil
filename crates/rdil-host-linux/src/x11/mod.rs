//! The X11 backend (DIL's dil_desktop_x11.cpp): the fallback where there is no Wayland (a
//! plain X11 session, XWayland, a nested Xephyr).
//!
//! What it speaks: the _NET_WM_* hints, WM_DELETE_WINDOW and _NET_WM_PING, _NET_WM_STATE
//! for maximise, full screen and minimised, WM_NORMAL_HINTS' limits, WM_CLASS; xkbcommon
//! with the server's keymap; the core buttons (4-7 as wheel notches, 8 as Back), XInput
//! 2.2 for smooth scrolling and touch; Xft.dpi / 96 as the scale; XRandR's screens; the
//! CLIPBOARD selection (INCR for big ones) and XDND both ways (selection.rs).

mod selection;

use crate::display::{ChildSpec, Display, Event, ImeContext, PopupSpec, Presenter, WinId, Window, WindowSpec, now};
use crate::keys;
use rdil_render::draw::ClipRect;
use rdil_sys::linux::egl;
use rdil_sys::linux::x11::{self as x, Atom, Connection, Xid};
use rdil_sys::linux::xkb::Keyboard;
use rdil_ui::desktop::Change;
use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, MIDDLE_BUTTON, PointerDevice, RIGHT_BUTTON};

const EVENT_MASK: i64 = x::EXPOSURE_MASK | x::STRUCTURE_NOTIFY_MASK | x::KEY_PRESS_MASK | x::KEY_RELEASE_MASK | x::BUTTON_PRESS_MASK | x::BUTTON_RELEASE_MASK | x::POINTER_MOTION_MASK | x::ENTER_WINDOW_MASK | x::LEAVE_WINDOW_MASK | x::FOCUS_CHANGE_MASK | x::PROPERTY_CHANGE_MASK;
/// What one side of PMaxSize with no limit says: the protocol's largest size.
const NO_LIMIT: i32 = 32767;
const WM_NAME: Atom = 39;

struct Atoms {
    wm_protocols: Atom,
    wm_delete: Atom,
    net_wm_ping: Atom,
    net_wm_name: Atom,
    utf8: Atom,
    net_wm_state: Atom,
    fullscreen: Atom,
    max_h: Atom,
    max_v: Atom,
    hidden: Atom,
    above: Atom,
    net_wm_pid: Atom,
    net_wm_type: Atom,
    type_normal: Atom,
    type_utility: Atom,
    type_dialog: Atom,
    motif_hints: Atom,
    frame_extents: Atom,
    active_window: Atom,
    workarea: Atom,
    clipboard: Atom,
    targets: Atom,
    text: Atom,
    incr: Atom,
    dil_clip: Atom,
    xdnd_aware: Atom,
    xdnd_enter: Atom,
    xdnd_position: Atom,
    xdnd_status: Atom,
    xdnd_leave: Atom,
    xdnd_drop: Atom,
    xdnd_finished: Atom,
    xdnd_selection: Atom,
    xdnd_copy: Atom,
    xdnd_move: Atom,
    xdnd_link: Atom,
    xdnd_type_list: Atom,
    uri_list: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    dil_dnd: Atom,
}

impl Atoms {
    fn new(c: &Connection) -> Atoms {
        let a = |n: &str| c.atom(n);
        Atoms {
            wm_protocols: a("WM_PROTOCOLS"),
            wm_delete: a("WM_DELETE_WINDOW"),
            net_wm_ping: a("_NET_WM_PING"),
            net_wm_name: a("_NET_WM_NAME"),
            utf8: a("UTF8_STRING"),
            net_wm_state: a("_NET_WM_STATE"),
            fullscreen: a("_NET_WM_STATE_FULLSCREEN"),
            max_h: a("_NET_WM_STATE_MAXIMIZED_HORZ"),
            max_v: a("_NET_WM_STATE_MAXIMIZED_VERT"),
            hidden: a("_NET_WM_STATE_HIDDEN"),
            above: a("_NET_WM_STATE_ABOVE"),
            net_wm_pid: a("_NET_WM_PID"),
            net_wm_type: a("_NET_WM_WINDOW_TYPE"),
            type_normal: a("_NET_WM_WINDOW_TYPE_NORMAL"),
            type_utility: a("_NET_WM_WINDOW_TYPE_UTILITY"),
            type_dialog: a("_NET_WM_WINDOW_TYPE_DIALOG"),
            motif_hints: a("_MOTIF_WM_HINTS"),
            frame_extents: a("_NET_FRAME_EXTENTS"),
            active_window: a("_NET_ACTIVE_WINDOW"),
            workarea: a("_NET_WORKAREA"),
            clipboard: a("CLIPBOARD"),
            targets: a("TARGETS"),
            text: a("TEXT"),
            incr: a("INCR"),
            dil_clip: a("DIL_CLIPBOARD"),
            xdnd_aware: a("XdndAware"),
            xdnd_enter: a("XdndEnter"),
            xdnd_position: a("XdndPosition"),
            xdnd_status: a("XdndStatus"),
            xdnd_leave: a("XdndLeave"),
            xdnd_drop: a("XdndDrop"),
            xdnd_finished: a("XdndFinished"),
            xdnd_selection: a("XdndSelection"),
            xdnd_copy: a("XdndActionCopy"),
            xdnd_move: a("XdndActionMove"),
            xdnd_link: a("XdndActionLink"),
            xdnd_type_list: a("XdndTypeList"),
            uri_list: a("text/uri-list"),
            text_plain_utf8: a("text/plain;charset=utf-8"),
            text_plain: a("text/plain"),
            dil_dnd: a("DIL_DND"),
        }
    }
}

/// One window of ours.
struct XWin {
    xw: Xid,
    win: Window,
    surface: Option<egl::Surface>,
    mapped: bool,
    /// the size hints as they are: px
    min: (i32, i32),
    max: (i32, i32),
    /// a Window element's: what it was made with
    child: Option<ChildSpec>,
    /// a tool window made a normal one while it is maximised or full screen
    tool_plain: bool,
    max_asked: bool,
    full_asked: bool,
    /// state messages the window manager had not taken the window over to hear
    queued: Vec<(Atom, Atom, bool)>,
    /// a popup's: override-redirect, placed by create_popup() and place_popup(), never
    /// focused (DIL's X11Child::popup)
    popup: bool,
}

struct Scroll {
    axis: x::ScrollAxis,
    last: Option<f64>,
}

struct X11 {
    c: Connection,
    a: Atoms,
    ctx: Option<egl::Context>,
    visual: u32,
    colormap: Xid,
    scale: f32,
    app_id: String,
    wins: Vec<Option<XWin>>,
    events: Vec<Event>,
    kbd: Option<Keyboard>,
    mods: i32,
    /// keycodes held, to tell a repeat from a press
    down: Vec<u32>,
    scroll: Vec<Scroll>,
    cursors: [Xid; 22],
    screens_px: Vec<x::Output>,
    active: bool,
    suspended: bool,
    sel: selection::Selections,
    presenter: Presenter,
}

/// DIL_FORCE_SCALE=1.25 (tests): the scale the desktop would have said.
fn forced_scale() -> Option<f32> {
    let v: f32 = std::env::var("DIL_FORCE_SCALE").ok()?.parse().ok()?;
    (0.5..=8.0).contains(&v).then_some(v)
}

/// Xft.dpi of the server's resources: what a desktop publishes.
fn xft_dpi(resources: &str) -> Option<f32> {
    let v = resources.lines().find_map(|l| l.strip_prefix("Xft.dpi:"))?;
    let d: f32 = v.trim().parse().ok()?;
    (48.0..=768.0).contains(&d).then_some(d)
}

fn px(v: i32, scale: f32) -> i32 {
    (v as f32 * scale + 0.5) as i32
}

pub(crate) fn open(spec: &WindowSpec) -> Option<Box<dyn Display>> {
    let Some(mut c) = Connection::open() else {
        rdil_core::log::info("x11", &format!("cannot open the X display (DISPLAY={})", std::env::var("DISPLAY").unwrap_or_default()));
        return None;
    };
    let a = Atoms::new(&c);
    let dpi = xft_dpi(&c.resources()).unwrap_or(96.0);
    let scale = forced_scale().unwrap_or(dpi / 96.0);
    // EGL first: its config names the visual the window must have
    // SAFETY: the connection's live Display*; the context is dropped before it (the
    // field order of X11, and Drop below).
    let ctx = match unsafe { egl::Context::create(egl::Platform::X11, c.display_ptr()) } {
        Ok(ctx) => ctx,
        Err(e) => {
            rdil_core::log::error("x11", &e);
            return None;
        }
    };
    let visual = ctx.native_visual();
    let colormap = c.create_colormap(visual);
    if colormap == x::NONE {
        rdil_core::log::error("x11", &format!("no X visual for the EGL config (id {visual})"));
        return None;
    }
    let mut kbd = Keyboard::new();
    if let Some(k) = &mut kbd {
        // the server's keymap through xkbcommon-x11, else the default one
        // SAFETY: the connection's own xcb_connection_t (or null).
        let ok = unsafe { k.set_x11_keymap(c.xcb()) } || k.set_default_keymap();
        if !ok {
            rdil_core::log::error("x11", "no keyboard map: key events will not be named");
        }
    }
    c.detectable_auto_repeat();
    let scroll = c.xi_setup().unwrap_or_default().into_iter().map(|axis| Scroll { axis, last: None }).collect();
    c.randr_setup();
    let mut d = Box::new(X11 { c, a, ctx: Some(ctx), visual, colormap, scale, app_id: spec.app_id.clone(), wins: Vec::new(), events: Vec::new(), kbd, mods: 0, down: Vec::new(), scroll, cursors: [0; 22], screens_px: Vec::new(), active: true, suspended: false, sel: selection::Selections::default(), presenter: Presenter::Egl });
    if !d.make_main(spec) {
        return None;
    }
    d.screens_px = d.c.outputs();
    rdil_core::log::info("rdil", &format!("scale {} (Xft.dpi {}), window {}x{} px", rdil_core::text::fixed(f64::from(scale), 2), dpi.round() as i32, px(spec.width, scale), px(spec.height, scale)));
    Some(d)
}

impl X11 {
    // ---- the table of windows ----

    fn win(&mut self, id: WinId) -> Option<&mut XWin> {
        self.wins.get_mut(id.0 as usize).and_then(Option::as_mut)
    }

    fn win_ref(&self, id: WinId) -> Option<&XWin> {
        self.wins.get(id.0 as usize).and_then(Option::as_ref)
    }

    fn id_of(&self, xw: Xid) -> Option<WinId> {
        self.wins.iter().position(|w| w.as_ref().is_some_and(|w| w.xw == xw)).map(|i| WinId(i as u32))
    }

    fn main_xw(&self) -> Xid {
        self.win_ref(WinId::MAIN).map_or(x::NONE, |w| w.xw)
    }

    fn wake_all(&mut self) {
        for w in self.wins.iter_mut().flatten() {
            w.win.wants_frame = true;
        }
    }

    // ---- making windows ----

    fn new_window(&mut self, x: i32, y: i32, w_px: i32, h_px: i32) -> Option<Xid> {
        let xw = self.c.create_window(x, y, w_px, h_px, self.visual, self.colormap, EVENT_MASK, false)?;
        self.c.set_wm_protocols(xw, &[self.a.wm_delete, self.a.net_wm_ping]);
        self.c.set_property_longs(xw, self.a.net_wm_pid, x::XA_CARDINAL, &[u64::from(std::process::id())]);
        self.c.set_class(xw, &self.app_id);
        // XDND 5: files and text dragged in from other apps, and ours out to them
        self.c.set_property_longs(xw, self.a.xdnd_aware, x::XA_ATOM, &[5]);
        Some(xw)
    }

    fn title(&self, xw: Xid, title: &str) {
        self.c.set_property_bytes(xw, WM_NAME, x::XA_STRING, title.as_bytes());
        self.c.set_property_bytes(xw, self.a.net_wm_name, self.a.utf8, title.as_bytes());
    }

    fn surface_for(&self, xw: Xid) -> Option<egl::Surface> {
        if self.presenter == Presenter::Own {
            return None;
        }
        // SAFETY: our own window, which the surface is destroyed before.
        unsafe { self.ctx.as_ref()?.window_surface(xw as usize) }
    }

    fn add(&mut self, xw: Xid, w_px: i32, h_px: i32, logical: (i32, i32), child: Option<ChildSpec>, popup: bool) -> WinId {
        let surface = self.surface_for(xw);
        let win = Window { fb_w: w_px, fb_h: h_px, scale: self.scale, logical_w: logical.0, logical_h: logical.1, configured: true, wants_frame: true, active: child.is_none() && !popup, ..Window::default() };
        let entry = Some(XWin { xw, win, surface, mapped: false, min: (1, 1), max: (0, 0), child, tool_plain: false, max_asked: false, full_asked: false, queued: Vec::new(), popup });
        let i = self.wins.iter().position(Option::is_none).unwrap_or(self.wins.len());
        if i == self.wins.len() {
            self.wins.push(entry);
        } else {
            self.wins[i] = entry;
        }
        WinId(i as u32)
    }

    fn make_main(&mut self, spec: &WindowSpec) -> bool {
        let (w_px, h_px) = (px(spec.width, self.scale).max(1), px(spec.height, self.scale).max(1));
        let Some(xw) = self.new_window(0, 0, w_px, h_px) else { return false };
        self.title(xw, &spec.title);
        self.c.set_property_longs(xw, self.a.net_wm_type, x::XA_ATOM, &[self.a.type_normal]);
        let min = (px(spec.min_w, self.scale).max(1), px(spec.min_h, self.scale).max(1));
        self.c.set_normal_hints(xw, &x::SizeHints { flags: x::P_MIN_SIZE | x::P_SIZE, width: w_px, height: h_px, min, ..x::SizeHints::default() });
        if spec.maximised {
            // before mapping, the state is a property
            self.c.set_property_longs(xw, self.a.net_wm_state, x::XA_ATOM, &[self.a.max_h, self.a.max_v]);
        }
        self.c.xi_select(xw, !self.scroll.is_empty());
        let id = self.add(xw, w_px, h_px, (spec.width, spec.height), None, false);
        if let Some(w) = self.win(id) {
            w.min = min;
        }
        if !self.make_current(id) {
            return false;
        }
        if let Some(c) = &self.ctx {
            c.swap_interval(1);
        }
        if !spec.hidden {
            self.show(id);
        }
        true
    }

    // ---- _NET_WM_STATE ----

    fn read_atoms(&self, xw: Xid, prop: Atom) -> Vec<Atom> {
        self.c.property(xw, prop, x::XA_ATOM, 32, false).map_or_else(Vec::new, x::Property::longs)
    }

    /// Adds or takes the states away: a message to the window manager once it has the
    /// window, the property until then.
    fn state(&mut self, id: WinId, first: Atom, second: Atom, add: bool) {
        let Some(w) = self.win_ref(id) else { return };
        let (xw, mapped) = (w.xw, w.mapped);
        let managed = mapped && self.c.property(xw, self.a.frame_extents, x::XA_CARDINAL, 4, false).is_some_and(|p| p.longs().len() == 4);
        if !managed {
            let mut st = self.read_atoms(xw, self.a.net_wm_state);
            for s in [first, second] {
                if s != x::NONE {
                    st.retain(|&v| v != s);
                    if add {
                        st.push(s);
                    }
                }
            }
            self.c.set_property_longs(xw, self.a.net_wm_state, x::XA_ATOM, &st);
            self.c.flush();
            // ... and said again once it has, for one that read the property too early
            if mapped && let Some(w) = self.win(id) {
                w.queued.push((first, second, add));
            }
            return;
        }
        let data = [i64::from(add), first as i64, second as i64, 1, 0];
        self.c.send_client_message(self.c.root(), xw, self.a.net_wm_state, data, x::SUBSTRUCTURE_NOTIFY_MASK | x::SUBSTRUCTURE_REDIRECT_MASK);
    }

    /// A utility window is not allowed to maximise or go full screen: a tool window that
    /// is asked to is a normal one for as long as it is.
    fn tool_type(&mut self, id: WinId, plain: bool) {
        let (normal, utility, prop) = (self.a.type_normal, self.a.type_utility, self.a.net_wm_type);
        let Some(w) = self.win(id) else { return };
        if !w.child.as_ref().is_some_and(|c| c.tool && !c.dialog) || w.tool_plain == plain {
            return;
        }
        w.tool_plain = plain;
        let xw = w.xw;
        self.c.set_property_longs(xw, prop, x::XA_ATOM, &[if plain { normal } else { utility }]);
    }

    fn read_wm_state(&mut self, id: WinId) {
        let Some(xw) = self.win_ref(id).map(|w| w.xw) else { return };
        let st = self.read_atoms(xw, self.a.net_wm_state);
        let has = |a: Atom| st.contains(&a);
        let (maximised, fullscreen, hidden) = (has(self.a.max_h) && has(self.a.max_v), has(self.a.fullscreen), has(self.a.hidden));
        let Some(w) = self.win(id) else { return };
        w.win.maximised = maximised;
        w.win.fullscreen = fullscreen;
        w.win.suspended = hidden;
        w.win.wants_frame = true;
        if id == WinId::MAIN && hidden != self.suspended {
            self.suspended = hidden;
            self.lifecycle();
        }
    }

    fn lifecycle(&mut self) {
        self.events.push(Event::Lifecycle { active: self.active, suspended: self.suspended });
    }

    // ---- events ----

    fn size_changed(&mut self, id: WinId, w_px: i32, h_px: i32) {
        let scale = self.scale;
        let Some(w) = self.win(id) else { return };
        if w_px == w.win.fb_w && h_px == w.win.fb_h {
            return;
        }
        w.win.fb_w = w_px.max(1);
        w.win.fb_h = h_px.max(1);
        w.win.logical_w = ((w_px as f32 / scale + 0.5) as i32).max(1);
        w.win.logical_h = ((h_px as f32 / scale + 0.5) as i32).max(1);
        w.win.resized = true;
        w.win.wants_frame = true;
    }

    fn note_position(&mut self, id: WinId) {
        let Some(xw) = self.win_ref(id).map(|w| w.xw) else { return };
        let Some((rx, ry, _)) = self.c.translate(xw, self.c.root(), 0, 0) else { return };
        let Some(w) = self.win(id) else { return };
        if (w.win.x, w.win.y) != (rx, ry) || !w.win.has_pos {
            (w.win.x, w.win.y, w.win.has_pos) = (rx, ry, true);
            w.win.resized = true; // reported with the size
            w.win.wants_frame = true;
        }
    }

    /// The modifier bits of an event's state, into the keyboard: Shift, Control, Mod1
    /// (Alt), Mod4 (Super) down; Lock and Mod2 (NumLock) locked; the group in bits 13-14.
    fn apply_modifiers(&mut self, state: u32) {
        let locks = x::LOCK_MASK | x::MOD2_MASK;
        let Some(k) = &mut self.kbd else { return };
        k.update_mask(state & 0xFF & !locks, 0, state & locks, (state >> 13) & 3);
        let m = keys::modifiers(k);
        if m != self.mods {
            self.mods = m;
            self.events.push(Event::Modifiers(m));
        }
    }

    fn key(&mut self, win: WinId, keycode: u32, down: bool, repeat: bool) {
        let Some(k) = &mut self.kbd else { return };
        let Some(k) = keys::press(k, keycode.saturating_sub(8), down) else { return };
        if k.dead {
            return;
        }
        let (key, mods) = keys::back_for_alt_left(k.key, k.mods);
        let text = if key == rdil_core::keys::Key_Back { String::new() } else { k.text };
        self.events.push(Event::Key { win, key, mods, text, down, repeat });
    }

    fn pointer_at(&mut self, id: WinId, x: f32, y: f32) {
        let Some(w) = self.win(id) else { return };
        (w.win.input.x, w.win.input.y, w.win.input.valid) = (x, y, true);
        w.win.wants_frame = true;
    }

    fn button(&mut self, id: WinId, down: bool, button: u32, at: (i32, i32)) {
        let mods = self.mods;
        let core_wheel = self.scroll.is_empty();
        self.pointer_at(id, at.0 as f32, at.1 as f32);
        match button {
            4..=7 => {
                if down && core_wheel && let Some(w) = self.win(id) {
                    match button {
                        4 => w.win.input.wheel_y += 1.0,
                        5 => w.win.input.wheel_y -= 1.0,
                        6 => w.win.input.wheel_x -= 1.0,
                        _ => w.win.input.wheel_x += 1.0,
                    }
                    w.win.input.wheel_mods = mods;
                }
            }
            8 => self.events.push(Event::Back { win: id, down }),
            _ => {
                let b = match button {
                    1 => LEFT_BUTTON,
                    2 => MIDDLE_BUTTON,
                    3 => RIGHT_BUTTON,
                    _ => return,
                };
                if let Some(w) = self.win(id)
                    && w.win.input.changes.len() < 256
                {
                    w.win.input.changes.push(Change { down, x: at.0 as f32, y: at.1 as f32, button: b, mods });
                    w.win.input.left_down = if b == LEFT_BUTTON { down } else { w.win.input.left_down };
                }
            }
        }
    }

    fn xi_motion(&mut self, id: WinId, device: i32, at: (f64, f64), emulated: bool, valuators: &[(i32, f64)]) {
        // emulated from a touch, it is the touch's: the mouse stays where it was
        if !emulated {
            self.pointer_at(id, at.0 as f32, at.1 as f32);
        }
        let mods = self.mods;
        let (mut dx, mut dy) = (0.0f32, 0.0f32);
        for &(number, value) in valuators {
            for s in self.scroll.iter_mut().filter(|s| s.axis.device == device && s.axis.number == number) {
                if let Some(last) = s.last {
                    let notches = ((value - last) / s.axis.increment) as f32;
                    // down is positive here, the wheel is the other way
                    if s.axis.vertical {
                        dy -= notches;
                    } else {
                        dx += notches;
                    }
                }
                s.last = Some(value);
            }
        }
        if (dx, dy) != (0.0, 0.0)
            && let Some(w) = self.win(id)
        {
            w.win.input.wheel_x += dx;
            w.win.input.wheel_y += dy;
            w.win.input.wheel_mods = mods;
            w.win.wants_frame = true;
        }
    }

    fn handle(&mut self, ev: x::Event) {
        if self.out_event(&ev) || self.selection_event(&ev) {
            return;
        }
        // what is still queued for a window already gone is not the main window's
        match ev {
            x::Event::Configure { window, w, h, synthetic } => {
                let Some(id) = self.id_of(window) else { return };
                // A window of ours moved by the window manager (a synthetic
                // ConfigureNotify): what is open over it in windows of its own closes, as
                // a native menu does -- it would be left behind.
                if synthetic && !self.win_ref(id).is_some_and(|w| w.popup) {
                    self.events.push(Event::DismissPopups);
                }
                self.size_changed(id, w, h);
                self.note_position(id);
            }
            x::Event::Expose { window } | x::Event::Map { window } => {
                let Some(id) = self.id_of(window) else { return };
                if let Some(w) = self.win(id) {
                    (w.win.wants_frame, w.win.uncovered) = (true, true);
                }
            }
            x::Event::ClientMessage { window, message_type, data } => {
                let Some(id) = self.id_of(window) else { return };
                if message_type == self.a.wm_protocols {
                    let what = data[0] as Atom;
                    if what == self.a.wm_delete {
                        if let Some(w) = self.win(id) {
                            w.win.close_requested = true;
                            w.win.wants_frame = true;
                        }
                    } else if what == self.a.net_wm_ping {
                        // the window manager asks whether we are alive
                        let root = self.c.root();
                        self.c.send_client_message(root, root, message_type, data, x::SUBSTRUCTURE_NOTIFY_MASK | x::SUBSTRUCTURE_REDIRECT_MASK);
                    }
                } else {
                    self.dnd_message(id, message_type, data);
                }
            }
            x::Event::Property { window, atom, .. } => {
                let Some(id) = self.id_of(window) else { return };
                if atom == self.a.frame_extents {
                    // the window manager has it: what was asked before is asked again
                    for (a, b, add) in self.win(id).map(|w| std::mem::take(&mut w.queued)).unwrap_or_default() {
                        self.state(id, a, b, add);
                    }
                }
                if atom == self.a.net_wm_state {
                    self.read_wm_state(id);
                }
            }
            x::Event::Focus { window, focused, mode } => {
                if mode == x::NOTIFY_GRAB || mode == x::NOTIFY_UNGRAB {
                    return;
                }
                let Some(id) = self.id_of(window) else { return };
                if let Some(w) = self.win(id) {
                    w.win.active = focused;
                    w.win.wants_frame = true;
                    if !focused {
                        w.win.cancel = true;
                        w.win.input.changes.clear();
                        w.win.input.left_down = false;
                    }
                }
                if !focused {
                    self.down.clear();
                }
                self.active = focused;
                self.lifecycle();
            }
            x::Event::Key { window, down, keycode, state, .. } => {
                let Some(id) = self.id_of(window) else { return };
                self.apply_modifiers(state);
                let held = self.down.iter().position(|&k| k == keycode);
                if down {
                    if held.is_none() {
                        self.down.push(keycode);
                    }
                    self.key(id, keycode, true, held.is_some());
                } else {
                    if let Some(i) = held {
                        self.down.remove(i);
                    }
                    self.key(id, keycode, false, false);
                }
                if let Some(w) = self.win(id) {
                    w.win.wants_frame = true;
                }
            }
            x::Event::Button { window, down, button, x, y, state, .. } => {
                let Some(id) = self.id_of(window) else { return };
                self.apply_modifiers(state);
                self.button(id, down, button, (x, y));
            }
            x::Event::Motion { window, x, y, .. } | x::Event::Enter { window, x, y } => {
                let Some(id) = self.id_of(window) else { return };
                self.pointer_at(id, x as f32, y as f32);
            }
            x::Event::Leave { window, mode } => {
                let Some(id) = self.id_of(window) else { return };
                if mode == x::NOTIFY_NORMAL
                    && let Some(w) = self.win(id)
                {
                    w.win.pointer_left = true;
                    w.win.wants_frame = true;
                }
            }
            // XI_Enter and XI_Motion come instead of the core ones on our windows
            x::Event::XiEnter { window, x, y } => {
                for s in &mut self.scroll {
                    s.last = None; // valuator positions start again
                }
                let Some(id) = self.id_of(window) else { return };
                self.pointer_at(id, x as f32, y as f32);
            }
            x::Event::XiMotion { window, device, x, y, emulated, valuators } => {
                let Some(id) = self.id_of(window) else { return };
                self.xi_motion(id, device, (x, y), emulated, &valuators);
            }
            x::Event::XiTouch { window, touch, id: contact, x, y } => {
                let Some(id) = self.id_of(window) else { return };
                let kind = match touch {
                    x::Touch::Begin => InputKind::Press,
                    x::Touch::Update => InputKind::Move,
                    x::Touch::End => InputKind::Release,
                };
                let event = InputEvent { kind, device: PointerDevice::Touch, button: LEFT_BUTTON, id: contact + 1, x: x as f32, y: y as f32, pressure: 1.0, time: now(), ..InputEvent::default() };
                self.events.push(Event::Input { win: id, event });
                if let Some(w) = self.win(id) {
                    w.win.wants_frame = true;
                }
            }
            x::Event::Screens => {
                self.screens_px = self.c.outputs();
                self.events.push(Event::Screens);
                self.wake_all();
            }
            x::Event::SelectionRequest { .. } | x::Event::SelectionClear { .. } | x::Event::SelectionNotify { .. } => {}
        }
    }

    /// Where a popup's window goes on the root, and its size, px: its frame is in its
    /// owner's pixels.
    fn popup_rect(&self, spec: &PopupSpec) -> Option<(i32, i32, i32, i32)> {
        let ow = self.win_ref(spec.owner)?.xw;
        let (ox, oy, _) = self.c.translate(ow, self.c.root(), 0, 0)?;
        let f = spec.frame;
        Some((ox + f.x as i32, oy + f.y as i32, ((f.w + 0.5) as i32).max(1), ((f.h + 0.5) as i32).max(1)))
    }

    /// The screen holding the window's centre.
    fn screen_index(&self, id: WinId) -> usize {
        let Some(w) = self.win_ref(id) else { return 0 };
        let Some((ww, wh)) = self.c.size_of_window(w.xw) else { return 0 };
        let Some((cx, cy, _)) = self.c.translate(w.xw, self.c.root(), ww / 2, wh / 2) else { return 0 };
        self.screens_px.iter().position(|s| cx >= s.x && cx < s.x + s.w && cy >= s.y && cy < s.y + s.h).unwrap_or(0)
    }
}

/// X11/cursorfont.h's glyph for a Dil.CursorShape; -1: the parent's (the arrow).
const GLYPHS: [i32; 22] = [-1, 114, 34, 150, 152, 116, 108, 12, 14, 52, -1, 116, 108, 60, 24, 92, 150, 58, 52, -1, -1, -1];
const BLANK_CURSOR: usize = 10;

impl Display for X11 {
    fn name(&self) -> &'static str {
        "x11"
    }

    fn window(&mut self, id: WinId) -> Option<&mut Window> {
        self.win(id).map(|w| &mut w.win)
    }

    fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn fds(&self) -> Vec<std::os::fd::RawFd> {
        vec![self.c.fd()]
    }

    fn prepare(&mut self) -> bool {
        self.c.flush();
        !self.c.pending() && self.events.is_empty()
    }

    fn dispatch(&mut self, _readable: bool) {
        while self.c.pending() {
            if let Some(ev) = self.c.next_event() {
                self.handle(ev);
            }
        }
    }

    // the server repeats keys
    fn repeat_timeout_ms(&self) -> Option<u32> {
        None
    }

    fn repeat_tick(&mut self) {}

    fn create_child(&mut self, spec: &ChildSpec) -> Option<WinId> {
        let (w_px, h_px) = (px(spec.width, self.scale).max(1), px(spec.height, self.scale).max(1));
        let (x, y) = spec.position.map_or((0, 0), |(x, y)| (px(x, self.scale), px(y, self.scale)));
        let xw = self.new_window(x, y, w_px, h_px)?;
        self.title(xw, &spec.title);
        if spec.position.is_some() {
            self.c.set_normal_hints(xw, &x::SizeHints { flags: x::US_POSITION | x::US_SIZE | x::P_WIN_GRAVITY, x, y, width: w_px, height: h_px, gravity: x::STATIC_GRAVITY, ..x::SizeHints::default() });
        }
        // transient for the window of the Window it belongs to, or the main one; an
        // independent one for none
        if !spec.independent {
            let owner = spec.owner.and_then(|o| self.win_ref(o)).map_or(self.main_xw(), |w| w.xw);
            self.c.set_transient_for(xw, owner);
        }
        let kind = if spec.dialog { self.a.type_dialog } else if spec.tool { self.a.type_utility } else { self.a.type_normal };
        self.c.set_property_longs(xw, self.a.net_wm_type, x::XA_ATOM, &[kind]);
        if spec.frameless {
            // _MOTIF_WM_HINTS: no decorations
            self.c.set_property_longs(xw, self.a.motif_hints, self.a.motif_hints, &[2, 0, 0, 0, 0]);
        }
        if spec.stay_on_top {
            self.c.set_property_longs(xw, self.a.net_wm_state, x::XA_ATOM, &[self.a.above]);
        }
        self.c.xi_select(xw, !self.scroll.is_empty());
        let id = self.add(xw, w_px, h_px, (spec.width, spec.height), Some(spec.clone()), false);
        self.show(id);
        Some(id)
    }

    fn destroy_child(&mut self, id: WinId) {
        if id == WinId::MAIN {
            return;
        }
        let Some(w) = self.wins.get_mut(id.0 as usize).and_then(Option::take) else { return };
        if let (Some(s), Some(c)) = (w.surface, &self.ctx) {
            c.destroy_surface(s);
        }
        self.c.destroy_window(w.xw);
        self.c.flush();
    }

    fn popups(&self) -> bool {
        !crate::display::inline_popups()
    }

    /// Opaque, made exactly the popup's size: no room for a shadow.
    fn popups_see_through(&self) -> bool {
        false
    }

    /// An override-redirect window at the popup's place on the root, mapped once its first
    /// frame is drawn (show()).
    fn create_popup(&mut self, spec: &PopupSpec) -> Option<WinId> {
        let (x, y, w_px, h_px) = self.popup_rect(spec)?;
        let mask = x::EXPOSURE_MASK | x::STRUCTURE_NOTIFY_MASK | x::BUTTON_PRESS_MASK | x::BUTTON_RELEASE_MASK | x::POINTER_MOTION_MASK | x::ENTER_WINDOW_MASK | x::LEAVE_WINDOW_MASK;
        let xw = self.c.create_window(x, y, w_px, h_px, self.visual, self.colormap, mask, true)?;
        // what it is, for a compositor that shadows or animates by type
        let kind = self.c.atom(if spec.passive { "_NET_WM_WINDOW_TYPE_TOOLTIP" } else { "_NET_WM_WINDOW_TYPE_POPUP_MENU" });
        self.c.set_property_longs(xw, self.a.net_wm_type, x::XA_ATOM, &[kind]);
        self.c.xi_select(xw, !self.scroll.is_empty());
        let logical = (((w_px as f32 / self.scale) + 0.5) as i32, ((h_px as f32 / self.scale) + 0.5) as i32);
        let id = self.add(xw, w_px, h_px, logical, None, true);
        if std::env::var_os("DIL_LOG_WINDOWS").is_some() {
            rdil_core::log::info("rdil", &format!("popup window {w_px}x{h_px} px at {x},{y} (root)"));
        }
        Some(id)
    }

    fn place_popup(&mut self, id: WinId, spec: &PopupSpec) {
        let Some((x, y, w, h)) = self.popup_rect(spec) else { return };
        let Some(xw) = self.win_ref(id).map(|w| w.xw) else { return };
        self.c.move_resize(xw, x, y, w, h);
        self.c.flush();
        let scale = self.scale;
        let Some(xwin) = self.win(id) else { return };
        if (w, h) != (xwin.win.fb_w, xwin.win.fb_h) {
            xwin.win.fb_w = w;
            xwin.win.fb_h = h;
            xwin.win.logical_w = ((w as f32 / scale + 0.5) as i32).max(1);
            xwin.win.logical_h = ((h as f32 / scale + 0.5) as i32).max(1);
            xwin.win.resized = true;
            xwin.win.wants_frame = true;
        }
    }

    /// The monitor the owner is on (XRandR's), in the owner's pixels -- with `at`, the one
    /// that rectangle covers most of; the whole root window without XRandR.
    fn work_area(&mut self, owner: WinId, at: Option<rdil_ui::Rect>) -> Option<rdil_ui::Rect> {
        let ow = self.win_ref(owner)?.xw;
        let (ox, oy, _) = self.c.translate(ow, self.c.root(), 0, 0)?;
        if !self.screens_px.is_empty() {
            let mut best = (0i64, None);
            if let Some(a) = at {
                let (nx0, ny0) = (i64::from(ox) + a.x.floor() as i64, i64::from(oy) + a.y.floor() as i64);
                let (nx1, ny1) = (i64::from(ox) + (a.x + a.w.max(1.0)).ceil() as i64, i64::from(oy) + (a.y + a.h.max(1.0)).ceil() as i64);
                for (k, r) in self.screens_px.iter().enumerate() {
                    let w = nx1.min(i64::from(r.x + r.w)) - nx0.max(i64::from(r.x));
                    let h = ny1.min(i64::from(r.y + r.h)) - ny0.max(i64::from(r.y));
                    if w > 0 && h > 0 && w * h > best.0 {
                        best = (w * h, Some(k));
                    }
                }
            }
            let i = best.1.unwrap_or_else(|| self.screen_index(owner).min(self.screens_px.len() - 1));
            let r = &self.screens_px[i];
            return Some(rdil_ui::Rect::new((r.x - ox) as f32, (r.y - oy) as f32, r.w as f32, r.h as f32));
        }
        let (rw, rh) = self.c.size_of_window(self.c.root())?;
        Some(rdil_ui::Rect::new(-ox as f32, -oy as f32, rw as f32, rh as f32))
    }

    fn set_title(&mut self, id: WinId, title: &str) {
        if let Some(xw) = self.win_ref(id).map(|w| w.xw) {
            self.title(xw, title);
            self.c.flush();
        }
    }

    fn set_fullscreen(&mut self, id: WinId, on: bool) {
        if on {
            self.tool_type(id, true);
        }
        let a = self.a.fullscreen;
        self.state(id, a, x::NONE, on);
        let Some(w) = self.win(id) else { return };
        w.full_asked = on;
        if !on && !w.max_asked {
            self.tool_type(id, false);
        }
    }

    fn set_maximised(&mut self, id: WinId, on: bool) {
        if on {
            self.tool_type(id, true);
        }
        let (a, b) = (self.a.max_h, self.a.max_v);
        self.state(id, a, b, on);
        let Some(w) = self.win(id) else { return };
        w.max_asked = on;
        if !on && !w.full_asked {
            self.tool_type(id, false);
        }
    }

    fn minimise(&mut self, id: WinId) {
        if let Some(xw) = self.win_ref(id).map(|w| w.xw) {
            self.c.iconify(xw);
            self.c.flush();
        }
    }

    fn show(&mut self, id: WinId) {
        let Some(w) = self.win(id) else { return };
        if !w.mapped {
            w.mapped = true;
            let (xw, popup) = (w.xw, w.popup);
            // a popup's goes on top of what is there: no window manager stacks it
            self.c.map(xw, popup);
            self.c.flush();
        }
    }

    fn hide(&mut self, id: WinId) {
        let Some(w) = self.win(id) else { return };
        if w.mapped {
            w.mapped = false;
            let xw = w.xw;
            self.c.unmap(xw); // ICCCM: the window manager withdraws it
            self.c.flush();
        }
    }

    fn raise(&mut self, id: WinId, _token: &str) {
        let Some(xw) = self.win_ref(id).map(|w| w.xw) else { return };
        // _NET_ACTIVE_WINDOW from an application: the window manager decides
        self.c.send_client_message(self.c.root(), xw, self.a.active_window, [1, 0, 0, 0, 0], x::SUBSTRUCTURE_NOTIFY_MASK | x::SUBSTRUCTURE_REDIRECT_MASK);
        self.c.raise(xw);
        self.c.flush();
    }

    /// A window already outside them is resized into them: a window manager only stops
    /// the user's drags.
    fn set_size_limits(&mut self, id: WinId, min: (i32, i32), max: (i32, i32)) {
        let scale = self.scale;
        let Some(w) = self.win(id) else { return };
        let min = (px(min.0, scale).max(1), px(min.1, scale).max(1));
        let limited = max.0 > 0 || max.1 > 0;
        let max = if limited {
            (if max.0 > 0 { px(max.0, scale).max(min.0) } else { NO_LIMIT }, if max.1 > 0 { px(max.1, scale).max(min.1) } else { NO_LIMIT })
        } else {
            (0, 0)
        };
        (w.min, w.max) = (min, max);
        let (xw, now_w, now_h) = (w.xw, w.win.fb_w, w.win.fb_h);
        let flags = x::P_MIN_SIZE | if limited { x::P_MAX_SIZE } else { 0 };
        self.c.set_normal_hints(xw, &x::SizeHints { flags, min, max, ..x::SizeHints::default() });
        if now_w > 0 && now_h > 0 {
            let (mut nw, mut nh) = (now_w.max(min.0), now_h.max(min.1));
            if limited {
                (nw, nh) = (nw.min(max.0), nh.min(max.1));
            }
            if (nw, nh) != (now_w, now_h) {
                self.c.resize(xw, nw, nh);
            }
        }
        self.c.flush();
    }

    fn resize(&mut self, id: WinId, w: i32, h: i32) {
        let scale = self.scale;
        if let Some(xw) = self.win_ref(id).map(|w| w.xw) {
            self.c.resize(xw, px(w, scale), px(h, scale));
            self.c.flush();
        }
    }

    fn move_to(&mut self, id: WinId, x: i32, y: i32) {
        let scale = self.scale;
        let Some(w) = self.win_ref(id) else { return };
        if w.mapped {
            self.c.move_resize(w.xw, px(x, scale), px(y, scale), w.win.fb_w, w.win.fb_h);
        } else {
            self.c.move_window(w.xw, px(x, scale), px(y, scale));
        }
        self.c.flush();
    }

    fn place(&mut self, x: i32, y: i32) {
        let Some(w) = self.win_ref(WinId::MAIN) else { return };
        let (width, height) = (w.win.fb_w, w.win.fb_h);
        // US_POSITION: asked for, so the window manager does not place it elsewhere
        let flags = x::US_POSITION | x::P_SIZE | x::P_MIN_SIZE | if w.max.0 > 0 { x::P_MAX_SIZE } else { 0 };
        self.c.set_normal_hints(w.xw, &x::SizeHints { flags, x, y, width, height, min: w.min, max: w.max, ..x::SizeHints::default() });
        if w.mapped {
            self.c.move_resize(w.xw, x, y, width, height);
        } else {
            self.c.move_window(w.xw, x, y);
        }
        self.c.flush();
    }

    fn show_cursor(&mut self, id: WinId, dil_shape: i32) {
        let shape = usize::try_from(dil_shape).ok().filter(|&s| s < GLYPHS.len()).unwrap_or(0);
        let Some(w) = self.win(id) else { return };
        if w.win.cursor == shape as i32 {
            return;
        }
        w.win.cursor = shape as i32;
        let xw = w.xw;
        if self.cursors[shape] == x::NONE {
            self.cursors[shape] = if shape == BLANK_CURSOR { self.c.blank_cursor() } else if GLYPHS[shape] >= 0 { self.c.font_cursor(GLYPHS[shape] as u32) } else { x::NONE };
        }
        self.c.define_cursor(xw, self.cursors[shape]);
        self.c.flush();
    }

    fn context(&self) -> Option<&egl::Context> {
        self.ctx.as_ref()
    }

    fn make_current(&mut self, id: WinId) -> bool {
        let Some(s) = self.win_ref(id).and_then(|w| w.surface) else { return false };
        self.ctx.as_ref().is_some_and(|c| c.make_current(Some(s)))
    }

    fn renew_context(&mut self) -> bool {
        if !self.ctx.as_mut().is_some_and(egl::Context::renew) || !self.make_current(WinId::MAIN) {
            return false;
        }
        if let Some(c) = &self.ctx {
            c.swap_interval(1);
        }
        true
    }

    fn shows(&self) -> bool {
        self.win_ref(WinId::MAIN).is_some_and(|w| w.mapped)
    }

    fn can_draw(&mut self, id: WinId) -> bool {
        let own = self.presenter == Presenter::Own;
        self.win_ref(id).is_some_and(|w| w.win.configured && (w.surface.is_some() || own))
    }

    fn begin_present(&mut self, _id: WinId) {}

    fn swap(&mut self, id: WinId, changed: Option<ClipRect>) -> bool {
        let Some(w) = self.win_ref(id) else { return true };
        let (Some(s), Some(c)) = (w.surface, self.ctx.as_ref()) else { return true };
        match changed {
            Some(r) => c.swap_with_damage(s, r.gl_rect(w.win.fb_h)),
            None => c.swap(s),
        }
    }

    fn buffer_age(&mut self, id: WinId) -> i32 {
        let s = self.win_ref(id).and_then(|w| w.surface);
        s.zip(self.ctx.as_ref()).map_or(0, |(s, c)| c.buffer_age(s))
    }

    fn set_damage(&mut self, id: WinId, r: ClipRect) {
        let Some(w) = self.win_ref(id) else { return };
        if let (Some(s), Some(c)) = (w.surface, self.ctx.as_ref()) {
            c.set_damage(s, r.gl_rect(w.win.fb_h));
        }
    }

    fn set_presenter(&mut self, p: Presenter) {
        self.presenter = p;
        if p == Presenter::Own
            && let Some(c) = self.ctx.take()
        {
            // Vulkan presents to the window itself
            for w in self.wins.iter_mut().flatten() {
                if let Some(s) = w.surface.take() {
                    c.destroy_surface(s);
                }
            }
        }
    }

    fn native_window(&mut self, id: WinId) -> Option<rdil_sys::vulkan::NativeWindow> {
        let w = self.win_ref(id)?;
        Some(rdil_sys::vulkan::NativeWindow::Xlib { display: self.c.display_ptr() as usize, window: w.xw })
    }

    fn set_keep_awake(&mut self, _on: bool) {}

    fn clipboard_types(&mut self) -> Vec<String> {
        self.types_of_clipboard()
    }

    fn clipboard_read(&mut self, mime: &str) -> Option<Vec<u8>> {
        self.read_clipboard(mime)
    }

    fn clipboard_put(&mut self, items: Vec<(String, Vec<u8>)>) {
        self.put_clipboard(items);
    }

    fn portal_parent(&self) -> String {
        format!("x11:{:x}", self.main_xw())
    }

    fn set_ime(&mut self, _context: Option<&ImeContext>) {}

    fn screens(&mut self) -> Vec<rdil_ui::screen::Info> {
        let k = self.scale;
        // the desktop's work area, which a panel leaves
        let wa = self.c.property(self.c.root(), self.a.workarea, x::XA_CARDINAL, 4, false).map_or_else(Vec::new, x::Property::longs);
        self.screens_px
            .iter()
            .map(|o| {
                let (mut ax, mut ay, mut ar, mut ab) = (o.x, o.y, o.x + o.w, o.y + o.h);
                if wa.len() >= 4 && wa[2] > 0 && wa[3] > 0 {
                    let (l, t) = (ax.max(wa[0] as i32), ay.max(wa[1] as i32));
                    let (r, b) = (ar.min((wa[0] + wa[2]) as i32), ab.min((wa[1] + wa[3]) as i32));
                    if r > l && b > t {
                        (ax, ay, ar, ab) = (l, t, r, b);
                    }
                }
                let mut s = rdil_ui::screen::Info {
                    name: o.name.clone(),
                    x: o.x as f32 / k,
                    y: o.y as f32 / k,
                    width: o.w as f32 / k,
                    height: o.h as f32 / k,
                    avail_x: ax as f32 / k,
                    avail_y: ay as f32 / k,
                    avail_width: (ar - ax) as f32 / k,
                    avail_height: (ab - ay) as f32 / k,
                    device_pixel_ratio: k,
                    pixel_density: if o.mm_width > 0 { o.w as f32 / o.mm_width as f32 } else { 0.0 },
                    ..rdil_ui::screen::Info::default()
                };
                parse_edid(&o.edid, &mut s);
                s
            })
            .collect()
    }

    fn screen_of(&mut self, id: WinId) -> usize {
        self.screen_index(id)
    }

    fn refresh_hz(&mut self, id: WinId) -> f32 {
        let on = self.screen_index(id);
        self.screens_px.get(on).map_or(0.0, |o| o.refresh_hz)
    }

    fn drag_accept(&mut self, accept: bool) {
        self.answer_drag(i32::from(accept));
    }

    fn drag_answer(&mut self, action: i32, _after_frame: bool) {
        self.answer_drag(action);
    }

    fn drag_out(&mut self, data: Vec<(String, Vec<u8>)>, _allow_move: bool) -> bool {
        self.start_drag(data)
    }
}

/// EDID 1.3: the manufacturer's PNP id, the display-name and serial descriptors (else the
/// serial number field).
fn parse_edid(e: &[u8], s: &mut rdil_ui::screen::Info) {
    if e.len() < 128 {
        return;
    }
    let v = (u16::from(e[8]) << 8) | u16::from(e[9]);
    let letter = |n: u16| (b'A' - 1 + (n & 31) as u8) as char;
    s.manufacturer = [letter(v >> 10), letter(v >> 5), letter(v)].iter().collect();
    for d in (54..=108).step_by(18) {
        if e[d] != 0 || e[d + 1] != 0 || e[d + 2] != 0 {
            continue;
        }
        let t: String = e[d + 5..d + 18].iter().take_while(|&&c| c != 0x0A && c != 0).map(|&c| c as char).collect();
        let t = t.trim_end().to_string();
        match e[d + 3] {
            0xFC => s.model = t,
            0xFF => s.serial_number = t,
            _ => {}
        }
    }
    if s.serial_number.is_empty() {
        let n = u32::from_le_bytes([e[12], e[13], e[14], e[15]]);
        if n != 0 {
            s.serial_number = n.to_string();
        }
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        // the surfaces and the context before the connection (field order: ctx after c is
        // not enough, so they go here)
        if let Some(c) = self.ctx.take() {
            for w in self.wins.iter_mut().flatten() {
                if let Some(s) = w.surface.take() {
                    c.destroy_surface(s);
                }
            }
        }
        for w in self.wins.iter().flatten() {
            self.c.destroy_window(w.xw);
        }
        self.c.free_colormap(self.colormap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_of_resources() {
        assert_eq!(xft_dpi("Xft.antialias:\t1\nXft.dpi:\t144\n"), Some(144.0));
        assert_eq!(xft_dpi("Xft.dpi:\t3\n"), None);
    }
}
