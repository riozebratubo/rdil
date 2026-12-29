//! The seat (DIL's dil_desktop_wayland.cpp, pointer, keyboard, touch, gestures, pen).
//!
//! A touch contact is a pointer of its own (pinch, MultiPointTouchArea and fling work on
//! it); the mouse keeps id 0 and the contacts are id + 1. A trackpad pinch is two virtual
//! contacts that move apart and turn with the gesture, so PinchHandler needs no second
//! path; a three-finger swipe right is Back.

use super::Wayland;
use crate::display::{Event, WinId, now};
use crate::keys;
use rdil_sys::linux::wayland::*;
use rdil_sys::linux::xkb::Keyboard;
use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, MIDDLE_BUTTON, PointerDevice, RIGHT_BUTTON};
use rdil_ui::desktop::Change;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const BTN_SIDE: u32 = 0x113;
const BTN_BACK: u32 = 0x116;
const PINCH_A: i32 = 1000;
const PINCH_B: i32 = 1001;
const PEN: i32 = 1100;

struct Touch {
    id: i32,
    win: WinId,
    x: f32,
    y: f32,
}

#[derive(Default)]
struct Pinch {
    on: bool,
    win: WinId,
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
    /// half the distance between the two contacts, as a vector
    ox: f32,
    oy: f32,
    angle: f64,
}

#[derive(Default)]
struct Pen {
    near: bool,
    down: bool,
    pressed: bool,
    win: WinId,
    x: f32,
    y: f32,
    pressure: f32,
}

pub(super) struct Seat {
    pointer: Id,
    cursor_device: Id,
    keyboard: Id,
    touch: Id,
    pinch_gesture: Id,
    swipe_gesture: Id,
    tablet_seat: Id,
    kbd: Option<Keyboard>,

    /// the window the pointer is over; None over a surface not ours
    over: Option<WinId>,
    pub(super) enter_serial: u32,
    /// the cursor asked for last, so a move does not ask again
    shown: String,
    pub(super) theme_name: String,
    pub(super) theme_size: i32,
    theme: Option<(CursorTheme, i32)>,
    cursor_surface: Id,
    axis_source: u32,
    /// the next plain axis event is a value120's twin
    axis_twin: [bool; 2],

    pub(super) focus: WinId,
    pub(super) focused: bool,
    leave_pending: bool,
    repeat_code: Option<u32>,
    repeat_next: f64,
    repeat_rate: i32,
    repeat_delay: i32,
    mods: i32,

    touches: Vec<Touch>,
    pinch: Pinch,
    swipe: (u32, f64, f64),
    pen: Pen,
}

impl Seat {
    pub(super) fn new() -> Seat {
        let mut kbd = Keyboard::new();
        if let Some(k) = &mut kbd {
            k.set_default_keymap(); // until the compositor's own arrives
        }
        Seat {
            pointer: Id::NONE,
            cursor_device: Id::NONE,
            keyboard: Id::NONE,
            touch: Id::NONE,
            pinch_gesture: Id::NONE,
            swipe_gesture: Id::NONE,
            tablet_seat: Id::NONE,
            kbd,
            over: None,
            enter_serial: 0,
            shown: String::new(),
            theme_name: String::new(),
            theme_size: 0,
            theme: None,
            cursor_surface: Id::NONE,
            axis_source: 0,
            axis_twin: [false; 2],
            focus: WinId::MAIN,
            focused: false,
            leave_pending: false,
            repeat_code: None,
            repeat_next: 0.0,
            repeat_rate: 25,
            repeat_delay: 600,
            mods: 0,
            touches: Vec::new(),
            pinch: Pinch::default(),
            swipe: (0, 0.0, 0.0),
            pen: Pen::default(),
        }
    }

    pub(super) fn window_gone(&mut self, id: WinId) {
        if self.over == Some(id) {
            self.over = None;
        }
        if self.focus == id {
            self.focus = WinId::MAIN;
        }
        self.touches.retain(|t| t.win != id);
        if self.pinch.win == id {
            self.pinch.on = false;
        }
        if self.pen.win == id {
            self.pen = Pen::default();
        }
    }

    pub(super) fn repeat_timeout_ms(&self) -> Option<u32> {
        self.repeat_code?;
        if self.repeat_rate <= 0 {
            return None;
        }
        let ms = (self.repeat_next - now()) * 1000.0;
        Some(if ms <= 0.0 { 0 } else { ms as u32 + 1 })
    }
}

fn input(kind: InputKind, id: i32, x: f32, y: f32, device: PointerDevice, pressure: f32) -> InputEvent {
    InputEvent { kind, device, button: LEFT_BUTTON, id, x, y, pressure, time: now(), ..InputEvent::default() }
}

impl Wayland {
    /// The pointer's and keyboard's extensions, once the globals are all known.
    pub(super) fn bind_seat_extras(&mut self) {
        if self.g.seat.is_some() && self.g.tablets.is_some() {
            self.seat.tablet_seat = self.conn.create(self.g.tablets, zwp_tablet_manager_v2::req::GET_TABLET_SEAT, &[Arg::NewId, Arg::Object(self.g.seat)], &ZWP_TABLET_SEAT_V2, 1);
        }
        self.bind_text_input();
        self.bind_data_device();
        self.bind_gestures();
        self.roundtrip();
    }

    fn bind_gestures(&mut self) {
        if self.seat.pointer.is_some() && self.g.gestures.is_some() && self.seat.pinch_gesture.is_none() {
            let p = self.seat.pointer;
            self.seat.pinch_gesture = self.conn.create(self.g.gestures, zwp_pointer_gestures_v1::req::GET_PINCH_GESTURE, &[Arg::NewId, Arg::Object(p)], &ZWP_POINTER_GESTURE_PINCH_V1, 1);
            self.seat.swipe_gesture = self.conn.create(self.g.gestures, zwp_pointer_gestures_v1::req::GET_SWIPE_GESTURE, &[Arg::NewId, Arg::Object(p)], &ZWP_POINTER_GESTURE_SWIPE_V1, 1);
        }
    }

    fn capabilities(&mut self, caps: u32) {
        let seat = self.g.seat;
        let v = self.conn.version(seat);
        if caps & wl_seat::capability::POINTER != 0 && self.seat.pointer.is_none() {
            self.seat.pointer = self.conn.create(seat, wl_seat::req::GET_POINTER, &[Arg::NewId], &WL_POINTER, v);
            if self.g.cursor_shapes.is_some() {
                let p = self.seat.pointer;
                self.seat.cursor_device = self.conn.create(self.g.cursor_shapes, wp_cursor_shape_manager_v1::req::GET_POINTER, &[Arg::NewId, Arg::Object(p)], &WP_CURSOR_SHAPE_DEVICE_V1, 1);
            }
        } else if caps & wl_seat::capability::POINTER == 0 && self.seat.pointer.is_some() {
            self.conn.destroy(self.seat.pointer, (v >= 3).then_some(wl_pointer::req::RELEASE));
            self.seat.pointer = Id::NONE;
        }
        if caps & wl_seat::capability::TOUCH != 0 && self.seat.touch.is_none() {
            self.seat.touch = self.conn.create(seat, wl_seat::req::GET_TOUCH, &[Arg::NewId], &WL_TOUCH, v);
        } else if caps & wl_seat::capability::TOUCH == 0 && self.seat.touch.is_some() {
            // (a touchscreen that comes back is asked for again)
            self.conn.destroy(self.seat.touch, (v >= 3).then_some(wl_touch::req::RELEASE));
            self.seat.touch = Id::NONE;
            self.seat.touches.clear();
        }
        if caps & wl_seat::capability::KEYBOARD != 0 && self.seat.keyboard.is_none() {
            self.seat.keyboard = self.conn.create(seat, wl_seat::req::GET_KEYBOARD, &[Arg::NewId], &WL_KEYBOARD, v);
        } else if caps & wl_seat::capability::KEYBOARD == 0 && self.seat.keyboard.is_some() {
            self.conn.destroy(self.seat.keyboard, (v >= 3).then_some(wl_keyboard::req::RELEASE));
            self.seat.keyboard = Id::NONE;
        }
        self.bind_gestures();
    }

    /// Where a surface-local point is in a window's px.
    fn to_px(&self, win: WinId, x: f64, y: f64) -> (f32, f32) {
        let k = self.surf_ref(win).map_or(1.0, |s| s.win.scale);
        (x as f32 * k, y as f32 * k)
    }

    fn send_input(&mut self, win: WinId, event: InputEvent) {
        self.events.push(Event::Input { win, event });
        self.want(win);
    }

    fn want(&mut self, win: WinId) {
        if let Some(s) = self.surf(win) {
            s.win.wants_frame = true;
        }
    }

    fn set_modifiers(&mut self) {
        let m = self.seat.kbd.as_ref().map_or(0, keys::modifiers);
        if m != self.seat.mods {
            self.seat.mods = m;
            self.events.push(Event::Modifiers(m));
        }
    }

    fn key(&mut self, code: u32, down: bool, repeat: bool) -> Option<bool> {
        let kbd = self.seat.kbd.as_mut()?;
        let k = keys::press(kbd, code, down)?;
        if k.dead {
            return Some(false);
        }
        let (key, mods) = keys::back_for_alt_left(k.key, k.mods);
        let text = if key == rdil_core::keys::Key_Back { String::new() } else { k.text };
        let win = self.seat.focus;
        self.events.push(Event::Key { win, key, mods, text, down, repeat });
        Some(k.repeats)
    }

    pub(super) fn seat_repeat_tick(&mut self) {
        let Some(code) = self.seat.repeat_code else { return };
        if self.seat.repeat_rate <= 0 {
            return;
        }
        let t = now();
        let step = 1.0 / f64::from(self.seat.repeat_rate);
        let mut guard = 0;
        while self.seat.repeat_next <= t && guard < 8 {
            guard += 1;
            self.key(code, true, true);
            self.seat.repeat_next += step;
        }
        if self.seat.repeat_next <= t {
            self.seat.repeat_next = t + step;
        }
        self.want(WinId::MAIN);
    }

    /// Leaving one of the app's windows for another is not the app going inactive: an
    /// enter in the same batch cancels this.
    pub(super) fn finish_keyboard_leave(&mut self) {
        if !std::mem::take(&mut self.seat.leave_pending) {
            return;
        }
        for s in self.surfs.iter_mut().flatten() {
            s.win.active = false;
            // a release that would go to another program: let go of what is held
            s.win.cancel = true;
            s.win.wants_frame = true;
        }
        self.seat.focused = false;
        self.lifecycle();
    }

    pub(super) fn update_cursor(&mut self) {
        // a surface not ours has its cursor set by whoever made it (libdecor's borders)
        if self.seat.pointer.is_none() {
            return;
        }
        let Some(win) = self.seat.over else { return };
        let Some(s) = self.surf_ref(win) else { return };
        let mut name = keys::cursor_name(s.win.cursor);
        if win == WinId::MAIN
            && s.csd
            && let Some(edge) = self.csd_cursor()
        {
            name = Some(edge);
        }
        let wanted = name.unwrap_or("none");
        if wanted == self.seat.shown {
            return;
        }
        self.seat.shown = wanted.to_string();
        let scale = self.surf_ref(win).map_or(1, |s| (s.win.scale.ceil() as i32).max(1));
        self.apply_cursor(name, scale);
    }

    fn apply_cursor(&mut self, name: Option<&str>, scale: i32) {
        let serial = self.seat.enter_serial;
        let pointer = self.seat.pointer;
        let hide = |c: &Connection| c.request(pointer, wl_pointer::req::SET_CURSOR, &[Arg::Uint(serial), Arg::Object(Id::NONE), Arg::Int(0), Arg::Int(0)]);
        let Some(name) = name else {
            hide(&self.conn);
            return;
        };
        if self.seat.cursor_device.is_some() {
            self.conn.request(self.seat.cursor_device, wp_cursor_shape_device_v1::req::SET_SHAPE, &[Arg::Uint(serial), Arg::Uint(cursor_shape_of(name))]);
            return;
        }
        // no cursor-shape protocol: the theme's cursor on a surface of our own
        if self.g.shm.is_none() {
            return;
        }
        if self.seat.theme.as_ref().is_some_and(|(_, k)| *k != scale)
            && let Some((t, _)) = self.seat.theme.take()
        {
            t.destroy(&self.conn);
        }
        if self.seat.theme.is_none() {
            let size = std::env::var("XCURSOR_SIZE").ok().and_then(|v| v.parse().ok()).filter(|&v: &i32| v > 0).unwrap_or(if self.seat.theme_size > 0 { self.seat.theme_size } else { 24 });
            let theme = std::env::var("XCURSOR_THEME").ok().unwrap_or_else(|| self.seat.theme_name.clone());
            let Some(t) = CursorTheme::load(&self.conn, Some(&theme), size * scale, self.g.shm) else { return };
            self.seat.theme = Some((t, scale));
        }
        if self.seat.cursor_surface.is_none() {
            let v = self.conn.version(self.g.compositor);
            self.seat.cursor_surface = self.conn.create(self.g.compositor, wl_compositor::req::CREATE_SURFACE, &[Arg::NewId], &WL_SURFACE, v);
        }
        let Some((theme, _)) = &self.seat.theme else { return };
        // a theme with only the X names (DMZ-White) has other names for these
        let x_name = match name {
            "col-resize" | "ew-resize" => "sb_h_double_arrow",
            "row-resize" | "ns-resize" => "sb_v_double_arrow",
            "nesw-resize" => "fd_double_arrow",
            "nwse-resize" => "bd_double_arrow",
            "n-resize" => "top_side",
            "s-resize" => "bottom_side",
            "w-resize" => "left_side",
            "e-resize" => "right_side",
            "nw-resize" => "top_left_corner",
            "ne-resize" => "top_right_corner",
            "sw-resize" => "bottom_left_corner",
            "se-resize" => "bottom_right_corner",
            "text" => "xterm",
            "pointer" => "hand2",
            "crosshair" => "cross",
            "wait" => "watch",
            "progress" => "left_ptr_watch",
            "move" | "grabbing" => "fleur",
            "not-allowed" => "crossed_circle",
            "help" => "question_arrow",
            "grab" => "hand1",
            _ => "left_ptr",
        };
        let Some(img) = theme.image(&self.conn, name).or_else(|| theme.image(&self.conn, x_name)).or_else(|| theme.image(&self.conn, "left_ptr")) else { return };
        let s = self.seat.cursor_surface;
        let c = &self.conn;
        c.request(s, wl_surface::req::SET_BUFFER_SCALE, &[Arg::Int(scale)]);
        c.request(s, wl_surface::req::ATTACH, &[Arg::Object(img.buffer), Arg::Int(0), Arg::Int(0)]);
        c.request(s, wl_surface::req::DAMAGE, &[Arg::Int(0), Arg::Int(0), Arg::Int(img.width / scale), Arg::Int(img.height / scale)]);
        c.request(s, wl_surface::req::COMMIT, &[]);
        c.request(pointer, wl_pointer::req::SET_CURSOR, &[Arg::Uint(serial), Arg::Object(s), Arg::Int(img.hotspot_x / scale), Arg::Int(img.hotspot_y / scale)]);
    }

    pub(super) fn input_event(&mut self, e: &mut rdil_sys::linux::wayland::Event) {
        match e.interface.name() {
            "wl_seat" => {
                if e.opcode == wl_seat::ev::CAPABILITIES {
                    self.capabilities(e.uint(0));
                }
            }
            "wl_pointer" => self.pointer_event(e),
            "wl_keyboard" => self.keyboard_event(e),
            "wl_touch" => self.touch_event(e),
            "zwp_pointer_gesture_pinch_v1" => self.pinch_event(e),
            "zwp_pointer_gesture_swipe_v1" => self.swipe_event(e),
            "zwp_tablet_seat_v2" => {} // a tool's proxy has its dispatcher already
            "zwp_tablet_tool_v2" => self.tool_event(e),
            _ => {}
        }
    }

    fn pointer_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            wl_pointer::ev::ENTER => {
                self.seat.enter_serial = e.uint(0);
                let over = self.window_of_surface(e.object(1));
                self.seat.over = over;
                self.seat.shown.clear(); // an enter leaves the cursor undefined
                if let Some(w) = over {
                    let (x, y) = self.to_px(w, e.fixed(2), e.fixed(3));
                    if let Some(s) = self.surf(w) {
                        (s.win.input.x, s.win.input.y, s.win.input.valid) = (x, y, true);
                        s.win.wants_frame = true;
                    }
                    self.update_cursor();
                }
            }
            wl_pointer::ev::LEAVE => {
                if let Some(w) = self.seat.over.take()
                    && let Some(s) = self.surf(w)
                {
                    s.win.pointer_left = true;
                    s.win.input.valid = false;
                    s.win.wants_frame = true;
                }
            }
            wl_pointer::ev::MOTION => {
                let Some(w) = self.seat.over else { return };
                let (x, y) = self.to_px(w, e.fixed(1), e.fixed(2));
                if let Some(s) = self.surf(w) {
                    (s.win.input.x, s.win.input.y, s.win.input.valid) = (x, y, true);
                    s.win.wants_frame = true;
                }
                if w == WinId::MAIN {
                    self.csd_motion();
                }
                self.update_cursor();
            }
            wl_pointer::ev::BUTTON => {
                let (serial, button, down) = (e.uint(0), e.uint(2), e.uint(3) == wl_pointer::button_state::PRESSED);
                self.input_serial = serial;
                let Some(w) = self.seat.over else { return };
                if w == WinId::MAIN && self.csd_button(serial, button, down) {
                    return;
                }
                if button == BTN_SIDE || button == BTN_BACK {
                    self.events.push(Event::Back { win: w, down });
                    self.want(w);
                    return;
                }
                let b = match button {
                    BTN_LEFT => LEFT_BUTTON,
                    BTN_RIGHT => RIGHT_BUTTON,
                    BTN_MIDDLE => MIDDLE_BUTTON,
                    _ => return,
                };
                let mods = self.seat.mods;
                if let Some(s) = self.surf(w) {
                    let (x, y) = (s.win.input.x, s.win.input.y);
                    if s.win.input.changes.len() < 256 {
                        s.win.input.changes.push(Change { down, x, y, button: b, mods });
                    }
                    s.win.input.valid = true;
                    s.win.wants_frame = true;
                }
            }
            wl_pointer::ev::AXIS_SOURCE => self.seat.axis_source = e.uint(0),
            // value120 carries a wheel's clicks (120 a notch); the plain axis event that
            // follows it is the same motion and is skipped
            wl_pointer::ev::AXIS_VALUE120 => {
                let axis = e.uint(0);
                self.seat.axis_twin[(axis != 0) as usize] = true;
                self.wheel(axis, e.int(1) as f32 / 120.0);
            }
            wl_pointer::ev::AXIS => {
                let (axis, value) = (e.uint(1), e.fixed(2));
                if std::mem::take(&mut self.seat.axis_twin[(axis != 0) as usize]) {
                    return;
                }
                // a wheel without value120 sends 10 units a click; a finger, surface px
                let notches = if self.seat.axis_source == wl_pointer::axis_source::WHEEL { value / 10.0 } else { value / 40.0 };
                self.wheel(axis, notches as f32);
            }
            _ => {}
        }
    }

    fn wheel(&mut self, axis: u32, notches: f32) {
        let mods = self.seat.mods;
        let Some(w) = self.seat.over else { return };
        if let Some(s) = self.surf(w) {
            // vertical: positive is down, which scrolls the content up
            if axis == wl_pointer::axis::VERTICAL_SCROLL {
                s.win.input.wheel_y -= notches;
            } else {
                s.win.input.wheel_x += notches;
            }
            s.win.input.wheel_mods = mods;
            s.win.wants_frame = true;
        }
    }

    fn keyboard_event(&mut self, e: &mut rdil_sys::linux::wayland::Event) {
        match e.opcode {
            wl_keyboard::ev::KEYMAP => {
                let (format, size) = (e.uint(0), e.uint(2));
                if let (Some(fd), Some(k)) = (e.take_fd(1), self.seat.kbd.as_mut())
                    && format == wl_keyboard::keymap_format::XKB_V1
                    && !k.set_keymap_fd(fd, size)
                {
                    rdil_core::log::error("rdil", "cannot read the compositor's keymap; keeping the default");
                }
            }
            wl_keyboard::ev::ENTER => {
                self.input_serial = e.uint(0);
                self.seat.leave_pending = false;
                let w = self.window_of_surface(e.object(1)).unwrap_or(WinId::MAIN);
                self.seat.focus = w;
                self.seat.focused = true;
                self.seat.repeat_code = None;
                for (i, s) in self.surfs.iter_mut().enumerate() {
                    if let Some(s) = s {
                        s.win.active = i == w.0 as usize;
                        s.win.wants_frame = true;
                    }
                }
                self.lifecycle();
                self.raise_wanted_now();
            }
            wl_keyboard::ev::LEAVE => {
                self.seat.repeat_code = None;
                self.seat.leave_pending = true;
            }
            wl_keyboard::ev::KEY => {
                let (serial, code, down) = (e.uint(0), e.uint(2), e.uint(3) == wl_keyboard::key_state::PRESSED);
                self.input_serial = serial;
                let repeats = self.key(code, down, false);
                if down && repeats == Some(true) && self.seat.repeat_rate > 0 {
                    self.seat.repeat_code = Some(code);
                    self.seat.repeat_next = now() + f64::from(self.seat.repeat_delay) / 1000.0;
                } else if !down && self.seat.repeat_code == Some(code) {
                    self.seat.repeat_code = None;
                }
                let focus = self.seat.focus;
                self.want(focus);
            }
            wl_keyboard::ev::MODIFIERS => {
                if let Some(k) = self.seat.kbd.as_mut() {
                    k.update_mask(e.uint(1), e.uint(2), e.uint(3), e.uint(4));
                }
                self.set_modifiers();
            }
            wl_keyboard::ev::REPEAT_INFO => {
                self.seat.repeat_rate = e.int(0);
                self.seat.repeat_delay = e.int(1);
            }
            _ => {}
        }
    }

    fn touch_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            wl_touch::ev::DOWN => {
                self.input_serial = e.uint(0);
                let Some(w) = self.window_of_surface(e.object(2)) else { return };
                let id = e.int(3) + 1;
                let (x, y) = self.to_px(w, e.fixed(4), e.fixed(5));
                self.seat.touches.retain(|t| t.id != id); // a down without its up
                self.seat.touches.push(Touch { id, win: w, x, y });
                self.send_input(w, input(InputKind::Press, id, x, y, PointerDevice::Touch, 1.0));
            }
            wl_touch::ev::MOTION => {
                let id = e.int(1) + 1;
                let Some(w) = self.seat.touches.iter().find(|t| t.id == id).map(|t| t.win) else { return };
                let (x, y) = self.to_px(w, e.fixed(2), e.fixed(3));
                if let Some(t) = self.seat.touches.iter_mut().find(|t| t.id == id) {
                    (t.x, t.y) = (x, y);
                }
                self.send_input(w, input(InputKind::Move, id, x, y, PointerDevice::Touch, 1.0));
            }
            wl_touch::ev::UP => {
                let id = e.int(2) + 1;
                let Some(i) = self.seat.touches.iter().position(|t| t.id == id) else { return };
                // the up has no position: where it last moved to
                let t = self.seat.touches.remove(i);
                self.send_input(t.win, input(InputKind::Release, id, t.x, t.y, PointerDevice::Touch, 1.0));
            }
            wl_touch::ev::CANCEL => {
                let mut done: Vec<WinId> = self.seat.touches.drain(..).map(|t| t.win).collect();
                done.dedup();
                for w in done {
                    self.send_input(w, input(InputKind::Cancel, 0, 0.0, 0.0, PointerDevice::Touch, 0.0));
                }
            }
            _ => {}
        }
    }

    fn pinch_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            zwp_pointer_gesture_pinch_v1::ev::BEGIN => {
                let w = self.seat.over.unwrap_or(WinId::MAIN);
                let Some(s) = self.surf_ref(w) else { return };
                let (cx, cy) = if s.win.input.valid { (s.win.input.x, s.win.input.y) } else { (s.win.fb_w as f32 * 0.5, s.win.fb_h as f32 * 0.5) };
                let half = 80.0 * s.win.scale;
                self.seat.pinch = Pinch { on: true, win: w, cx, cy, ox: half, ..Pinch::default() };
                self.send_input(w, input(InputKind::Press, PINCH_A, cx - half, cy, PointerDevice::Touch, 1.0));
                self.send_input(w, input(InputKind::Press, PINCH_B, cx + half, cy, PointerDevice::Touch, 1.0));
            }
            zwp_pointer_gesture_pinch_v1::ev::UPDATE => {
                if !self.seat.pinch.on {
                    return;
                }
                let w = self.seat.pinch.win;
                let k = self.surf_ref(w).map_or(1.0, |s| s.win.scale);
                let (dx, dy, scale, rotation) = (e.fixed(1), e.fixed(2), e.fixed(3), e.fixed(4));
                let p = &mut self.seat.pinch;
                p.dx += dx as f32 * k;
                p.dy += dy as f32 * k;
                let half = 80.0 * f64::from(k) * scale.max(0.05);
                // the scale is from the gesture's start, the rotation from the last event
                p.angle += rotation;
                let th = p.angle.to_radians(); // clockwise on a y-down screen
                (p.ox, p.oy) = ((half * th.cos()) as f32, (half * th.sin()) as f32);
                let (cx, cy, ox, oy) = (p.cx + p.dx, p.cy + p.dy, p.ox, p.oy);
                self.send_input(w, input(InputKind::Move, PINCH_A, cx - ox, cy - oy, PointerDevice::Touch, 1.0));
                self.send_input(w, input(InputKind::Move, PINCH_B, cx + ox, cy + oy, PointerDevice::Touch, 1.0));
            }
            zwp_pointer_gesture_pinch_v1::ev::END => {
                if !std::mem::take(&mut self.seat.pinch.on) {
                    return;
                }
                let p = &self.seat.pinch;
                let (w, cx, cy, ox, oy) = (p.win, p.cx + p.dx, p.cy + p.dy, p.ox, p.oy);
                if e.int(2) != 0 {
                    self.send_input(w, input(InputKind::Cancel, 0, 0.0, 0.0, PointerDevice::Touch, 0.0));
                } else {
                    self.send_input(w, input(InputKind::Release, PINCH_A, cx - ox, cy - oy, PointerDevice::Touch, 1.0));
                    self.send_input(w, input(InputKind::Release, PINCH_B, cx + ox, cy + oy, PointerDevice::Touch, 1.0));
                }
            }
            _ => {}
        }
    }

    fn swipe_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            zwp_pointer_gesture_swipe_v1::ev::BEGIN => self.seat.swipe = (e.uint(3), 0.0, 0.0),
            zwp_pointer_gesture_swipe_v1::ev::UPDATE => {
                self.seat.swipe.1 += e.fixed(1);
                self.seat.swipe.2 += e.fixed(2);
            }
            zwp_pointer_gesture_swipe_v1::ev::END => {
                // three fingers to the right: Back, as on the phone
                let (fingers, dx, dy) = std::mem::take(&mut self.seat.swipe);
                if e.int(2) == 0 && fingers == 3 && dx > 90.0 && dy.abs() < dx * 0.6 {
                    let w = self.seat.over.unwrap_or(WinId::MAIN);
                    self.events.push(Event::Back { win: w, down: true });
                    self.events.push(Event::Back { win: w, down: false });
                    self.want(w);
                }
            }
            _ => {}
        }
    }

    fn tool_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            zwp_tablet_tool_v2::ev::PROXIMITY_IN => {
                self.input_serial = e.uint(0);
                if let Some(w) = self.window_of_surface(e.object(2)) {
                    self.seat.pen.near = true;
                    self.seat.pen.win = w;
                }
            }
            zwp_tablet_tool_v2::ev::PROXIMITY_OUT => {
                let p = std::mem::take(&mut self.seat.pen);
                if p.down {
                    self.send_input(p.win, input(InputKind::Release, PEN, p.x, p.y, PointerDevice::Stylus, 0.0));
                }
                self.send_input(p.win, input(InputKind::Leave, PEN, -1.0e9, -1.0e9, PointerDevice::Stylus, 0.0));
            }
            zwp_tablet_tool_v2::ev::DOWN => self.seat.pen.pressed = true,
            zwp_tablet_tool_v2::ev::UP => self.seat.pen.pressed = false,
            zwp_tablet_tool_v2::ev::MOTION => {
                let (x, y) = self.to_px(self.seat.pen.win, e.fixed(0), e.fixed(1));
                (self.seat.pen.x, self.seat.pen.y) = (x, y);
            }
            zwp_tablet_tool_v2::ev::PRESSURE => self.seat.pen.pressure = e.uint(0) as f32 / 65535.0,
            // the pen's state is batched into frames: acted on then
            zwp_tablet_tool_v2::ev::FRAME => {
                let p = &mut self.seat.pen;
                if !p.near {
                    return;
                }
                let (kind, pressure) = if p.pressed && !p.down {
                    p.down = true;
                    (InputKind::Press, if p.pressure > 0.0 { p.pressure } else { 1.0 })
                } else if p.down && !p.pressed {
                    p.down = false;
                    (InputKind::Release, 0.0)
                } else if p.down {
                    (InputKind::Move, p.pressure)
                } else {
                    (InputKind::Hover, 0.0)
                };
                let (w, x, y) = (p.win, p.x, p.y);
                self.send_input(w, input(kind, PEN, x, y, PointerDevice::Stylus, pressure));
            }
            _ => {}
        }
    }
}

/// The cursor-shape protocol's number for a CSS name.
fn cursor_shape_of(name: &str) -> u32 {
    use wp_cursor_shape_device_v1::shape as s;
    match name {
        "crosshair" => s::CROSSHAIR,
        "wait" => s::WAIT,
        "text" => s::TEXT,
        "ns-resize" => s::NS_RESIZE,
        "ew-resize" => s::EW_RESIZE,
        "nesw-resize" => s::NESW_RESIZE,
        "nwse-resize" => s::NWSE_RESIZE,
        "move" => s::MOVE,
        "row-resize" => s::ROW_RESIZE,
        "col-resize" => s::COL_RESIZE,
        "pointer" => s::POINTER,
        "not-allowed" => s::NOT_ALLOWED,
        "help" => s::HELP,
        "progress" => s::PROGRESS,
        "grab" => s::GRAB,
        "grabbing" => s::GRABBING,
        "copy" => s::COPY,
        "alias" => s::ALIAS,
        "n-resize" => s::N_RESIZE,
        "s-resize" => s::S_RESIZE,
        "w-resize" => s::W_RESIZE,
        "e-resize" => s::E_RESIZE,
        "nw-resize" => s::NW_RESIZE,
        "ne-resize" => s::NE_RESIZE,
        "sw-resize" => s::SW_RESIZE,
        "se-resize" => s::SE_RESIZE,
        _ => s::DEFAULT,
    }
}
