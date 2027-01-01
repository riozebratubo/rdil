//! The Mac host's loop (DIL's dil_app_macos.mm): `start` -> NSApplication -> an NSWindow
//! with rdil's view -> Metal (CAMetalLayer) or OpenGL 4.1 core -> the screen.
//!
//! The same model as the other hosts: it draws only when something asks. `[NSApp run]`
//! owns the thread; just before the run loop would sleep, AppKit's layer calls [`tick`],
//! which draws if a frame is due -- an event changed something, work on another thread
//! woke the loop, or the last frame asked for one (`next`, which runs the display link, or
//! a time `at`, which sets a timer). Otherwise the process does nothing at all.

use crate::input::{self, Pointer, WinInput};
use crate::options::{Options, Step};
use crate::platform::{Request, Requests};
use crate::windows::Natives;
use rdil_render::draw::{DamageTracker, DrawList, set_draw_shared};
use rdil_sys::macos::app as mac_app;
use rdil_sys::macos::appkit::{self as ak, Event, Surface, ViewId, WindowSpec};
use rdil_ui::desktop::{self, Desktop};
use rdil_ui::registry::AnyComponent as AnyScreen;
use rdil_ui::screen::app::State;
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect, SessionId};
use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a Mac app is, from its MacManifest.json (DIL's generated dil_macos_app.h).
#[derive(Clone, Copy, Debug)]
pub struct AppInfo {
    pub name: &'static str,
    /// the bundle id: the data folder's name
    pub id: &'static str,
    pub version: &'static str,
    pub version_code: i32,
    /// points
    pub min_w: i32,
    pub min_h: i32,
    pub default_w: i32,
    pub default_h: i32,
    pub transparent_titlebar: bool,
    /// no Dock icon and no menu bar of its own
    pub agent: bool,
}

impl AppInfo {
    /// What a build with no manifest is: named after nothing.
    pub const DEFAULT: AppInfo = AppInfo { name: "rdil", id: "rdil", version: "0.0.0", version_code: 0, min_w: 320, min_h: 400, default_w: 960, default_h: 640, transparent_titlebar: false, agent: false };
}

const NEVER: f64 = f64::INFINITY;
const GEO_X: &str = "dil.window.x";
const GEO_Y: &str = "dil.window.y";
const GEO_W: &str = "dil.window.w";
const GEO_H: &str = "dil.window.h";
const GEO_MAX: &str = "dil.window.max";

static WOKEN: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);

fn wake_loop() {
    WOKEN.store(true, Ordering::Release);
    ak::request();
}

#[derive(Clone, Copy, Default)]
struct Shown {
    shown: bool,
    want_show: bool,
    want_hide: bool,
}

thread_local! {
    // ManuallyDrop: the loop is taken out and dropped by start() itself; a destructor for the
    // thread-local would be a second copy of all the loop's drop code
    static HOST: RefCell<std::mem::ManuallyDrop<Option<Box<AppLoop>>>> = const { RefCell::new(std::mem::ManuallyDrop::new(None)) };
    static SHOWN: Cell<Shown> = const { Cell::new(Shown { shown: false, want_show: false, want_hide: false }) };
    /// --shot's path, for the other windows' pictures (<shot>.w<n>.bmp)
    static SHOT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// What runs at the top of every frame that is built (`run_with`).
type PerFrame = Box<dyn FnMut(&mut Cx)>;

/// The loop's state (DIL's AppLoop).
struct AppLoop {
    info: &'static AppInfo,
    opt: Options,
    cx: Cx,
    screen: Option<Box<dyn AnyScreen>>,
    per_frame: Option<PerFrame>,
    dl: DrawList,
    desktop: Desktop,
    metal: bool,
    input: WinInput,
    natives: Natives,
    #[cfg(feature = "accessibility")]
    ax: crate::a11y::Ax,

    dirty: bool,
    next: bool,
    at: f64,
    /// a frame was presented while the display link ran: the next waits for a tick
    tick_wait: bool,
    last_tick: u64,
    /// the last frame was drawn for input, ahead of its tick (can_draw_for_input)
    early: bool,
    /// only fast animations asked for the next frame, and the size the last full frame was
    /// built for ("Fast frames"; the Mac had none, as DIL's had none, 2026-12-14)
    fast_next: bool,
    fast_fb: (i32, i32),
    pacer: rdil_core::pacing::FramePacer,
    damage: DamageTracker,
    #[cfg_attr(not(feature = "metal"), allow(dead_code))]
    partial_ok: bool,

    started: f64,
    first_frame: bool,
    frames: i32,
    frames_shot: i32,
    factor_known: bool,
    asked_factor: f32,
    seen_limits: ((i32, i32), (i32, i32)),
    seen_title: Option<String>,
    dark_title: Option<bool>,
    menus_seen: u32,
    menu_items: Vec<ItemId>,
    screens_changed: bool,
    ime_target: Option<ItemId>,
    typing: ViewId,
    app_active: bool,
    app_hidden: bool,
    keep_awake: bool,
    quit: bool,
    ended: bool,
    /// The system's quit, held while the app's windows are asked to close: until when (0:
    /// none is held), and the answer to give it once the loop's turn is over.
    quit_asked_until: f64,
    quit_answer: Option<bool>,
    exit_code: i32,
    requests: Requests,
}

fn colour(bg: u32) -> (f32, f32, f32) {
    ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0)
}

/// A window's frame begins: its GL context current and cleared, or its Metal drawable.
/// False skips the frame.
pub(crate) fn frame_begin(v: ViewId, metal: bool, w: i32, h: i32, c: (f32, f32, f32, f32)) -> bool {
    #[cfg(feature = "metal")]
    if metal {
        let (layer, _) = ak::metal_layer(v);
        // SAFETY: the view's own CAMetalLayer, which lives as long as the view; the host
        // tells the backend again before each window's frame and never after the view goes.
        unsafe { rdil_render::gpu::metal::set_native_window(Some(rdil_sys::metal::Layer(layer as usize))) };
        return rdil_render::gpu::metal::frame_begin(w, h, c.0, c.1, c.2, c.3);
    }
    let _ = metal;
    if !ak::gl_make_current(v) {
        return false;
    }
    rdil_render::gpu::gl::gl_begin(w, h, c.0, c.1, c.2, c.3)
}

/// ...and is shown.
pub(crate) fn frame_end(v: ViewId, metal: bool) -> bool {
    #[cfg(feature = "metal")]
    if metal {
        return rdil_render::gpu::metal::frame_end();
    }
    let _ = metal;
    ak::gl_flush(v);
    true
}

fn read_rgb(metal: bool, w: i32, h: i32) -> Option<Vec<u8>> {
    #[cfg(feature = "metal")]
    if metal {
        return rdil_render::gpu::metal::frame_read_rgb(h, 0, 0, w, h);
    }
    let _ = metal;
    rdil_render::gpu::gl::gl_read_rgb(h, 0, 0, w, h)
}

/// --shot: another window's picture beside the main one's, the last frame it drew.
pub(crate) fn shoot_window(k: usize, w: i32, h: i32) {
    let shot = SHOT.with(|s| s.borrow().clone());
    if shot.is_empty() {
        return;
    }
    let metal = with_host_flag();
    if let Some(rgb) = read_rgb(metal, w, h) {
        write_bmp(&format!("{shot}.w{k}.bmp"), &rgb, w, h);
    }
}

thread_local! {
    static METAL: Cell<bool> = const { Cell::new(false) };
}

fn with_host_flag() -> bool {
    METAL.get()
}

impl AppLoop {
    fn screen_root(&self) -> Option<ItemId> {
        self.screen.as_ref().map(|s| s.root())
    }

    fn blocked(&self, v: ViewId) -> bool {
        crate::windows::blocked(&self.cx, &self.natives, v)
    }

    fn win_input(&mut self, v: ViewId) -> Option<&mut WinInput> {
        if v == ViewId::MAIN { Some(&mut self.input) } else { self.natives.input(v) }
    }

    // ---- what AppKit heard ----

    fn key(&mut self, view: ViewId, down: bool, key: i32, mods: i32, text: &str, repeat: bool) {
        // a key pressed in a window a modal one blocks is not sent (one let go still is)
        if down && self.blocked(view) {
            return;
        }
        self.typing = view;
        self.cx.tree.use_session(self.natives.session_of(view));
        let taken = self.cx.tree.key(down, key, mods, text, repeat);
        if self.opt.log_input && !repeat {
            rdil_core::log::info("rdil", &format!("key {} code 0x{key:x} mods 0x{mods:x} text {text:?} -> {taken}", if down { "down" } else { "up" }));
        }
        self.dirty = true;
    }

    fn event(&mut self, e: Event) {
        let now = ak::now();
        match e {
            Event::Button { view, .. } | Event::Move { view, .. } | Event::Exit { view } | Event::Wheel { view, .. } | Event::DoubleClick { view, .. } | Event::Touch { view, .. } => {
                let press = matches!(e, Event::Button { down: true, .. });
                if press && self.blocked(view) {
                    return;
                }
                if press {
                    self.typing = view;
                }
                if self.opt.log_input && let Event::Button { down, button, x, y, .. } = e {
                    rdil_core::log::info("rdil", &format!("button {button} {} at {},{}", if down { "down" } else { "up" }, x.round() as i32, y.round() as i32));
                }
                let Some(w) = self.win_input(view) else { return };
                match input::pointer(w, &e, now) {
                    Pointer::Side(back, down) => {
                        let k = if back { rdil_core::keys::Key_Back } else { rdil_core::keys::Key_Forward };
                        self.key(view, down, k, 0, "", false);
                    }
                    Pointer::Touch(ev) => {
                        self.cx.tree.use_session(self.natives.session_of(view));
                        self.cx.tree.push_input(ev);
                        self.cx.tree.use_session(SessionId::MAIN);
                    }
                    Pointer::Fed | Pointer::Not => {}
                }
                self.dirty = true;
            }
            Event::SwipeBack { view } => {
                self.key(view, true, rdil_core::keys::Key_Back, 0, "", false);
                self.key(view, false, rdil_core::keys::Key_Back, 0, "", false);
            }
            Event::Key { view, down, code, bare, text, flags, repeat } => {
                let (mut key, keypad) = crate::keys::dil_key(code, &bare);
                let mut mods = crate::keys::dil_mods(flags);
                if keypad {
                    mods |= rdil_core::keys::KeypadModifier;
                }
                self.cx.tree.use_session(self.natives.session_of(view));
                self.cx.tree.set_held_modifiers(rdil_core::keys::from_host(mods & !rdil_core::keys::KeypadModifier));
                if key == 0 {
                    return;
                }
                if key == rdil_core::keys::Key_Tab && mods & rdil_core::keys::ShiftModifier != 0 {
                    key = rdil_core::keys::Key_Backtab;
                }
                mods = rdil_core::keys::from_host(mods);
                if input::is_back_shortcut(key, mods) {
                    key = rdil_core::keys::Key_Back;
                    mods = 0;
                }
                // F11 is native full screen, as ⌃⌘F is
                if key == rdil_core::keys::Key_F11 {
                    if down && !repeat {
                        let v = if view == ViewId::MAIN || self.natives.is_popup(view) { ViewId::MAIN } else { view };
                        ak::set_fullscreen(v, !ak::is_fullscreen(v));
                        self.dirty = true;
                    }
                    return;
                }
                self.key(view, down, key, mods, &text, repeat);
            }
            Event::ImeCommit(text) | Event::ImePreedit(text) if self.ime_target.is_none() => {
                let _ = text;
            }
            Event::ImeCommit(text) => {
                if let Some(id) = self.ime_target {
                    self.cx.tree.use_session(self.natives.session_of(self.typing));
                    self.cx.tree.ime(id, true, &text);
                    self.dirty = true;
                }
            }
            Event::ImePreedit(text) => {
                if let Some(id) = self.ime_target {
                    self.cx.tree.use_session(self.natives.session_of(self.typing));
                    self.cx.tree.ime(id, false, &text);
                    self.dirty = true;
                }
            }
            Event::Edit(c) => {
                let (k, m) = input::edit_key(c);
                let v = self.typing;
                self.key(v, true, k, m, "", false);
                self.key(v, false, k, m, "", false);
            }
            Event::DragOver { view, x, y } => {
                let root = self.natives.content_root(&self.cx, view);
                let accept = !self.blocked(view) && drag_over(&mut self.cx.tree, root, x, y);
                ak::set_drag_verdict(accept);
                self.dirty = true;
            }
            Event::DragExit { .. } => {
                self.cx.tree.external_drag_leave();
                self.dirty = true;
            }
            Event::Drop { view, x, y, files, text } => {
                let root = self.natives.content_root(&self.cx, view);
                self.cx.tree.external_drag_in(root);
                self.cx.tree.external_drag_drop(rdil_ui::Vec2::new(x, y), &files, &text);
                self.dirty = true;
            }
            Event::DragOutEnded { taken } => {
                // AppKit's loop had the mouse: what the tree held ended as a cancel
                self.input.cancel = true;
                self.cx.tree.drag_out_ended_action(if taken { 1 } else { 0 });
                self.dirty = true;
            }
            Event::AppActive(on) => {
                self.app_active = on;
                self.dirty = true;
            }
            Event::AppHidden(on) => {
                self.app_hidden = on;
                self.dirty = true;
            }
            Event::Appearance => {
                apply_appearance(&mut self.desktop, &mut self.cx);
                self.dirty = true;
            }
            Event::OpenFiles(paths) => {
                if self.first_frame {
                    for p in paths {
                        rdil_ui::screen::platform::deliver_open_file(&mut self.cx, &p);
                    }
                } else {
                    self.opt.open_args.extend(paths);
                }
                ak::activate_app();
                self.dirty = true;
            }
            // a link in one of the app's schemes (LINKS): before the first frame it is the
            // one that started the app (DIL's cb.open_url)
            Event::OpenUrl(url) => {
                if rdil_ui::inbound::is_link(&url) {
                    rdil_ui::inbound::deliver_link(&url, !self.first_frame);
                    ak::activate_app();
                    self.dirty = true;
                } else {
                    rdil_core::log::info("rdil", &format!("asked to open {url}, which is not in the app's LINKS"));
                }
            }
            Event::MenuItem(id) => {
                if let Some(&me) = self.menu_items.get(id as usize)
                    && let Some(s) = self.screen.as_deref_mut()
                {
                    let c = Ctx::default();
                    s.dispatch_with(&mut self.cx, &c, &mut |cx, d| rdil_ui::menubar::trigger(cx, d, me));
                }
                self.dirty = true;
            }
            Event::Screens => {
                self.screens_changed = true;
                self.dirty = true;
            }
            Event::DismissPopups => {
                if let Some(s) = self.screen.as_deref_mut() {
                    self.natives.dismiss_popups(&mut self.cx, s);
                }
                self.dirty = true;
            }
            Event::Reopen => {
                ak::show(ViewId::MAIN);
                SHOWN.set(Shown { shown: true, ..SHOWN.get() });
                self.dirty = true;
            }
            Event::Picked { ticket, paths } => {
                if crate::pick::OPENED.on() {
                    crate::pick::finish(&mut self.cx, ticket, paths);
                    self.dirty = true;
                }
            }
        }
        self.cx.tree.use_session(SessionId::MAIN);
    }

    fn events(&mut self) {
        for e in ak::take_events() {
            self.event(e);
        }
    }

    /// The editor with focus, as the input method and the Edit menu are told of it.
    fn ime(&mut self) {
        for (id, n) in self.cx.tree.take_ime_notices() {
            match n {
                rdil_ui::textinput::ImeNotice::Show => self.ime_target = Some(id),
                rdil_ui::textinput::ImeNotice::Hide => {
                    if self.ime_target == Some(id) {
                        self.ime_target = None;
                        // composition ends with the focus: what was composed is dropped
                        self.cx.tree.ime(id, false, "");
                    }
                }
                rdil_ui::textinput::ImeNotice::Update { .. } => {}
            }
        }
        let state = self.ime_target.and_then(|id| {
            let st = self.cx.tree.ime_state(id)?;
            let caret = self.cx.tree.ime_caret_rect(id);
            let ti = self.cx.tree.text_input(id)?;
            let password = st.echo_mode != rdil_ui::textinput::EchoMode::Normal;
            Some(ak::ImeState {
                text: if password { String::new() } else { st.text.clone() },
                sel_start: st.sel_start,
                sel_end: st.sel_end,
                cursor: ti.cursor_position(),
                caret: (caret.x, caret.y, caret.w, caret.h),
                can_undo: ti.can_undo(),
                can_redo: ti.can_redo(),
                can_paste: ti.can_paste(),
            })
        });
        ak::set_ime(state);
    }

    // ---- geometry and the lifecycle ----

    fn save_geometry(&mut self) {
        // a window never shown has no size to remember
        if !self.first_frame || self.opt.hidden || self.opt.size.is_some() {
            return;
        }
        let Some((x, y, w, h)) = ak::content_frame(ViewId::MAIN) else { return };
        let max = ak::state(ViewId::MAIN, |s| s.maximised).unwrap_or(false);
        let cx = &mut self.cx;
        rdil_ui::settings::set_autoflush(cx, false);
        if !max {
            rdil_ui::settings::set_int(cx, GEO_X, x);
            rdil_ui::settings::set_int(cx, GEO_Y, y);
            rdil_ui::settings::set_int(cx, GEO_W, w);
            rdil_ui::settings::set_int(cx, GEO_H, h);
        }
        rdil_ui::settings::set_bool(cx, GEO_MAX, max);
        rdil_ui::settings::flush(cx);
        rdil_ui::settings::set_autoflush(cx, true);
    }

    /// Key window -> active; resigned -> inactive; minimised or hidden -> suspended.
    fn lifecycle(&mut self) {
        let (active, suspended) = ak::state(ViewId::MAIN, |s| (s.active, s.suspended)).unwrap_or((false, false));
        let st = if self.app_hidden || suspended {
            State::Suspended
        } else if !self.app_active || !active {
            State::Inactive
        } else {
            State::Active
        };
        if st != rdil_ui::screen::app::state(&self.cx) {
            desktop::set_lifecycle(&mut self.cx, st);
            self.apply_keep_awake();
            if st != State::Active {
                self.save_geometry();
            }
            self.dirty = true;
        }
    }

    fn apply_keep_awake(&mut self) {
        // held only while asked for and in the foreground
        ak::set_keep_awake(self.keep_awake && rdil_ui::screen::app::state(&self.cx) == State::Active);
    }

    fn run_requests(&mut self) {
        let reqs = std::mem::take(&mut *self.requests.borrow_mut());
        for r in reqs {
            match r {
                Request::FullScreen(on) => ak::set_fullscreen(ViewId::MAIN, on),
                Request::KeepAwake(on) => {
                    self.keep_awake = on;
                    self.apply_keep_awake();
                }
                Request::MoveToScreen(root, i) => {
                    let v = self.natives.view_of_root(&self.cx, root.filter(|r| Some(*r) != self.screen_root()));
                    ak::move_to_screen(v, i);
                    self.screens_changed = true;
                }
            }
        }
        let s = SHOWN.get();
        if s.want_show {
            ak::show(ViewId::MAIN);
            SHOWN.set(Shown { shown: true, want_show: false, want_hide: false });
        } else if s.want_hide {
            ak::order_out(ViewId::MAIN);
            SHOWN.set(Shown { shown: false, want_show: false, want_hide: false });
        }
    }

    fn check_screens(&mut self) {
        if std::mem::take(&mut self.screens_changed) {
            rdil_ui::screen::set_screens(&mut self.cx, screen_list());
        }
        let mut roots = self.natives.roots(&self.cx);
        if let Some(r) = self.screen_root() {
            roots.push((r, ViewId::MAIN));
        }
        for (root, v) in roots {
            rdil_ui::screen::set_window_screen_if(&mut self.cx, root, ak::screen_index(v));
        }
    }

    // ---- the frame ----

    fn build_frame(&mut self, now: f64, dt: f32, fw: i32, fh: i32, k: f32) -> u32 {
        self.check_screens();
        rdil_core::post::run_posted(&mut self.cx);
        rdil_core::frame::run_frame_tasks(&mut self.cx);
        // the live inspector's requests, in a debug build (rdil_ui::inspect)
        rdil_ui::inspect::frame(&mut self.cx, self.screen.as_deref_mut());
        rdil_core::timer::run_due_timers(&mut self.cx);
        rdil_core::post::run_posted(&mut self.cx);
        if let Some(f) = self.per_frame.as_mut() {
            f(&mut self.cx);
        }
        if !self.factor_known {
            self.factor_known = true;
            self.desktop.set_desktop_factor(rdil_ui::screen::window_look(&self.cx).desktop_scale);
        }
        // 1 dp is 1 point: the backing scale is the density
        self.desktop.set_real_display((96.0 * k + 0.5) as i32);
        let display = Rect::new(0.0, 0.0, fw as f32, fh as f32);
        self.desktop.screen = display;
        self.desktop.push_screen(&mut self.cx, display);

        // --menu: the menu bar's item performed, as a click on it, one per frame from the fourth
        if !self.opt.menus.is_empty() && self.frames >= 4 {
            let m = self.opt.menus.remove(0);
            let ok = mac_app::perform_menu(&m);
            rdil_core::log::info("rdil", &format!("menu {m}: {}", if ok { "performed" } else { "not there, or disabled" }));
            self.next = true;
        }
        // --click / --wheel: one per two frames from the third
        if !self.opt.steps.is_empty() && self.frames >= 3 && self.frames % 2 == 1 {
            let step = self.opt.steps.remove(0);
            let (x, y) = match step {
                Step::Click(x, y) => {
                    let down = rdil_ui::desktop::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 };
                    self.input.input.changes.push(down);
                    self.input.input.changes.push(rdil_ui::desktop::Change { down: false, ..down });
                    (x, y)
                }
                Step::Wheel(x, y, n) => {
                    self.input.input.wheel_y += n;
                    (x, y)
                }
            };
            (self.input.input.x, self.input.input.y, self.input.input.valid) = (x, y, true);
            self.next = true;
        }
        if self.opt.steps.is_empty() && !self.opt.hovers.is_empty() && self.frames >= 3 {
            let (x, y) = self.opt.hovers.remove(0);
            (self.input.input.x, self.input.input.y, self.input.input.valid) = (x, y, true);
            self.next = true;
        }
        // which window has the keyboard, for Windows.active()
        let main_active = ak::state(ViewId::MAIN, |s| s.active).unwrap_or(false);
        if self.natives.sync_active(&mut self.cx, main_active)
            && let Some(s) = self.screen.as_deref_mut()
        {
            self.natives.dismiss_popups(&mut self.cx, s);
        }
        if self.blocked(ViewId::MAIN) {
            self.input.input.changes.retain(|c| !c.down);
            if self.input.mouse.held != 0 {
                self.input.cancel = true;
            }
        }
        input::feed(&mut self.input, &mut self.cx.tree, now);

        let bg = rdil_ui::screen::window_look(&self.cx).window;
        let scale = self.desktop.scale();
        let bounds = self.desktop.safe_area(&self.cx, display);
        let c = Ctx { scale, dt, bounds, px: 1.0, time: now, session: Default::default() };
        self.cx.set_scale(scale);
        let mut dl = std::mem::take(&mut self.dl);
        self.cx.begin_drawn_frame(scale, display, &mut dl);
        if let Some(s) = self.screen.as_mut() {
            s.build(&mut self.cx, &c, &mut dl);
        }
        self.cx.end_drawn_frame(now, &dl);
        self.dl = dl;
        let shape = self.cx.tree.cursor_shape();
        if ak::state(ViewId::MAIN, |s| s.pointer_inside).unwrap_or(false) {
            ak::set_cursor(shape);
        }
        self.ime();
        self.sync_menus();
        // VoiceOver's tree, and the presses it asked for, as clicks in the next frame
        #[cfg(feature = "accessibility")]
        if let (Some(root), Some(s)) = (self.screen.as_ref().map(|s| s.root()), self.screen.as_deref_mut()) {
            for (x, y) in self.ax.frame(&mut self.cx, s, &c, root) {
                let down = rdil_ui::desktop::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 };
                self.input.input.changes.push(down);
                self.input.input.changes.push(rdil_ui::desktop::Change { down: false, ..down });
                self.next = true;
            }
        }
        self.take_wants(now);
        self.fast_fb = (fw, fh);

        let mism = self.cx.tree.layout_mismatches();
        if !mism.is_empty() {
            for x in mism.iter().take(200) {
                rdil_core::log::info("rdil", &format!("layout check: {x:?}"));
            }
            self.cx.tree.clear_layout_mismatches();
        }
        if !self.opt.steps.is_empty() || !self.opt.hovers.is_empty() || !self.opt.menus.is_empty() {
            self.next = true;
        }
        // the title bar follows the app's own light or dark: its window colour's luminance
        let (r, g, b) = colour(bg);
        let dark = 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5;
        if self.dark_title != Some(dark) {
            self.dark_title = Some(dark);
            ak::set_dark_titlebar(ViewId::MAIN, dark);
        }
        // Theme.desktopScale: a change takes effect from the next frame's display
        let factor = rdil_ui::screen::window_look(&self.cx).desktop_scale;
        if factor != self.asked_factor {
            self.asked_factor = factor;
            self.desktop.set_desktop_factor(factor);
            self.next = true;
        }
        self.window_wants();
        bg
    }

    /// A declared MenuBar, in the screen's menu bar: built again when it reads differently.
    fn sync_menus(&mut self) {
        let v = rdil_ui::menubar::version(&self.cx);
        if v == self.menus_seen {
            return;
        }
        self.menus_seen = v;
        let Some(s) = self.screen.as_deref_mut() else { return };
        let c = Ctx::default();
        let mut model = None;
        s.dispatch_with(&mut self.cx, &c, &mut |cx, d| model = rdil_ui::menubar::model(cx, d));
        let mut items = Vec::new();
        fn convert(n: &rdil_ui::menubar::Node, items: &mut Vec<ItemId>) -> mac_app::MenuItem {
            let id = n.me.map_or(-1, |me| {
                items.push(me);
                items.len() as i32 - 1
            });
            mac_app::MenuItem { title: n.title.clone(), shortcut: String::new(), enabled: n.enabled, checkable: n.checkable, checked: n.checked, separator: n.separator, id, children: n.children.iter().map(|k| convert(k, items)).collect() }
        }
        let menus: Vec<mac_app::MenuItem> = model.unwrap_or_default().iter().map(|n| convert(n, &mut items)).collect();
        if std::env::var_os("DIL_LOG_WINDOWS").is_some() {
            let line: Vec<String> = menus.iter().map(|m| format!("{} [{}]", m.title, m.children.iter().map(|c| if c.separator { "---".to_string() } else { c.title.clone() }).collect::<Vec<_>>().join("; "))).collect();
            rdil_core::log::info("rdil", &format!("native menus: {}", line.join(" ")));
        }
        mac_app::set_app_menus(&menus);
        self.menu_items = items;
    }

    fn window_wants(&mut self) {
        let mw = rdil_ui::window::state(&self.cx, rdil_ui::window::WindowId::MAIN).cloned().unwrap_or_default();
        let f = self.desktop.factor;
        let dp = |v: i32| (v as f32 * f + 0.5) as i32;
        let min = (self.info.min_w.max(dp(mw.min_width)), self.info.min_h.max(dp(mw.min_height)));
        let max = (dp(mw.max_width), dp(mw.max_height));
        if (min, max) != self.seen_limits {
            self.seen_limits = (min, max);
            ak::set_size_limits(ViewId::MAIN, min, max);
        }
        if self.seen_title.as_deref() != Some(mw.title.as_str()) {
            self.seen_title = Some(mw.title.clone());
            ak::set_title(ViewId::MAIN, if mw.title.is_empty() { self.info.name } else { &mw.title });
        }
        // The root's written width and height do not size the window here, as DIL's Mac host
        // (only its Windows one has fit_to_root): the window is the manifest's, --size's or
        // the remembered one, whatever ApplicationWindow writes (the user's pick, 2026-12-15).
    }

    fn take_wants(&mut self, now: f64) {
        self.fast_next = self.cx.fast_only();
        match self.cx.frame_wanted_in() {
            Some(ms) if ms <= 0.5 => {
                self.next = true;
                self.at = NEVER;
            }
            Some(ms) => {
                self.next = false;
                self.at = now + ms / 1000.0;
            }
            None => {
                self.next = false;
                self.at = NEVER;
            }
        }
    }

    fn frame_due(&self) -> bool {
        let views = self.natives.views();
        let wants = views.iter().chain([ViewId::MAIN].iter()).any(|&v| ak::state(v, |s| s.wants_frame).unwrap_or(false));
        self.dirty || self.next || wants || (self.at < NEVER && ak::now() >= self.at)
    }

    /// Animating: one frame per display-link tick. A frame for anything else never waits,
    /// and nothing waits for a tick from a link that has stopped.
    fn can_draw(&self) -> bool {
        ak::resize_frame() || !self.tick_wait || !ak::link_on() || ak::ticks() != self.last_tick
    }

    /// Input (the view's wants_frame, which AppKit's events set) does not wait for the tick:
    /// one frame ahead of it, no more. Without it, input while a spinner turned waited for
    /// the next tick (DIL's, 2026-12-14; Wayland's, 2026-12-13).
    fn can_draw_for_input(&self) -> bool {
        self.can_draw() || !self.early
    }

    /// Whether the frame due may be drawn now: an input frame by can_draw_for_input.
    fn drawable(&self) -> bool {
        if ak::state(ViewId::MAIN, |s| s.wants_frame).unwrap_or(false) { self.can_draw_for_input() } else { self.can_draw() }
    }

    fn draw_frame(&mut self) {
        let Some((fw, fh, k, suspended)) = ak::state(ViewId::MAIN, |s| (s.fb_w, s.fb_h, s.scale, s.suspended)) else { return };
        if fw <= 0 || fh <= 0 || !self.drawable() {
            return;
        }
        let _ = suspended;
        // input, a wake from another thread, or a window's own event: a full frame (a fast
        // frame reads no input)
        let views = self.natives.views();
        let backend = views.iter().chain([ViewId::MAIN].iter()).any(|&v| ak::state(v, |s| s.wants_frame).unwrap_or(false));
        let woken = std::mem::take(&mut self.dirty) || backend;
        ak::state(ViewId::MAIN, |s| s.wants_frame = false);
        let now = ak::now();
        let dt = {
            use rdil_core::TimerHost;
            self.pacer.step(self.cx.now_ms() / 1000.0, 0.0)
        };
        self.cx.begin_frame_time();
        self.frames += 1;
        // Only fast animations asked for this frame and nothing woke the window or came due:
        // last frame's draw list, with what they move rewritten ("Fast frames"). Not with a
        // scripted check running.
        let due = self.at < NEVER && now >= self.at
            // a deadline asked at a time, which "the next frame" hid (R18)
            || self.cx.frame_due_in().is_some_and(|ms| ms <= 0.5);
        let try_fast = self.fast_next && !woken && !due && self.first_frame && self.per_frame.is_none() && (fw, fh) == self.fast_fb && self.opt.steps.is_empty() && self.opt.hovers.is_empty() && self.opt.menus.is_empty() && self.opt.shot.is_empty();
        let mut fast = false;
        if try_fast && let Some(s) = self.screen.as_mut() {
            let display = Rect::new(0.0, 0.0, fw as f32, fh as f32);
            let c = Ctx { scale: self.desktop.scale(), dt, bounds: self.desktop.safe_area(&self.cx, display), px: 1.0, time: now, session: Default::default() };
            let mut dl = std::mem::take(&mut self.dl);
            fast = s.fast_frame(&mut self.cx, &c, &mut dl);
            self.dl = dl;
            if fast {
                self.cx.take_tree_wants(now);
                let at = self.at;
                self.take_wants(now);
                self.at = self.at.min(at);
            }
        }
        let bg = if fast { rdil_ui::screen::window_look(&self.cx).window } else { self.build_frame(now, dt, fw, fh, k) };
        // the size changed under this frame (the root's written size)
        let (nw, nh) = ak::state(ViewId::MAIN, |s| (s.fb_w, s.fb_h)).unwrap_or((fw, fh));
        if (nw, nh) != (fw, fh) {
            self.damage.reset();
            self.dirty = true;
            return;
        }
        let shooting = !self.opt.shot.is_empty();
        let losing = self.opt.lose_at > 0 && self.frames == self.opt.lose_at;
        // P14: what changed since the frame shown last; nothing, and the window shows it
        let (changed, all) = if fast { self.damage.known(self.cx.tree.fast_frame_damage()) } else { self.damage.frame(&self.dl, fw, fh, bg) };
        if !all && changed.empty() && !shooting && !losing && self.first_frame {
            self.damage.not_shown();
            self.other_windows(dt, bg, k, fast);
            self.run_requests();
            return;
        }
        let (r, g, b) = colour(bg);
        if self.metal {
            #[cfg(feature = "metal")]
            rdil_render::gpu::metal::set_retained(self.partial_ok && !shooting);
        }
        if !frame_begin(ViewId::MAIN, self.metal, fw, fh, (r, g, b, 1.0)) {
            self.damage.reset();
            self.at = now + 0.03;
            return;
        }
        // Metal draws only what changed, into a retained texture; GL draws the whole
        #[cfg(feature = "metal")]
        let age = if self.metal && self.partial_ok { rdil_render::gpu::metal::retained_age() } else { 0 };
        #[cfg(not(feature = "metal"))]
        let age = 0;
        let (need, all) = if all { (Default::default(), true) } else { self.damage.for_age(age) };
        set_draw_shared(|s| {
            s.partial = self.metal && !all;
            s.damage = need;
            s.clear = [r, g, b, 1.0];
        });
        rdil_render::gpu::render(&self.dl, fw, fh);
        set_draw_shared(|s| s.partial = false);
        if losing {
            rdil_core::log::info("rdil", &format!("simulating a lost device on frame {}", self.frames));
            rdil_render::font::graphics_lost();
            rdil_render::gpu::lost();
            rdil_render::gpu::init();
            self.damage.reset();
            self.next = true;
        }
        if shooting {
            self.next = true;
            self.frames_shot += 1;
            if self.frames_shot >= self.opt.shot_frames && (now - self.started) * 1000.0 >= f64::from(self.opt.shot_delay) {
                let ok = read_rgb(self.metal, fw, fh).is_some_and(|rgb| write_bmp(&self.opt.shot, &rgb, fw, fh));
                if ok {
                    rdil_core::log::info("rdil", &format!("wrote {} ({fw} x {fh} px, {})", self.opt.shot, if self.metal { "Metal" } else { "OpenGL" }));
                } else {
                    rdil_core::log::error("rdil", &format!("could not write {}", self.opt.shot));
                    self.exit_code = 1;
                }
                self.quit = true;
            }
        }
        if !frame_end(ViewId::MAIN, self.metal) {
            self.next = true;
        }
        // drawn before the tick the last frame waited for: an input frame, ahead of the display
        self.early = self.tick_wait && ak::link_on() && ak::ticks() == self.last_tick;
        self.last_tick = ak::ticks();
        self.tick_wait = ak::link_on();
        if !self.first_frame {
            self.first_frame = true;
            rdil_core::log::info("rdil", &format!("first frame drawn {} ms after the app started ({})", rdil_core::text::fixed((ak::now() - self.started) * 1000.0, 1), if self.metal { "Metal" } else { "OpenGL" }));
            for p in std::mem::take(&mut self.opt.open_args) {
                // a link on the command line is what started the app
                if rdil_ui::inbound::is_link(&p) {
                    rdil_ui::inbound::deliver_link(&p, true);
                    continue;
                }
                let abs = std::path::absolute(&p).map_or(p.clone(), |a| a.to_string_lossy().into_owned());
                rdil_ui::screen::platform::deliver_open_file(&mut self.cx, &abs);
            }
            if !self.opt.hidden && !rdil_ui::app_window::start_hidden(&self.cx) {
                ak::show(ViewId::MAIN);
                SHOWN.set(Shown { shown: true, ..SHOWN.get() });
            }
            self.dirty = true;
        }
        self.run_requests();
        self.other_windows(dt, bg, k, fast);
    }

    /// Not in a fast frame, which changed nothing in them.
    fn other_windows(&mut self, dt: f32, bg: u32, k: f32, fast: bool) {
        // an app that never makes a popup or a Window has none of this code
        if fast || !(rdil_ui::popup::used() || rdil_ui::window::used()) || !self.natives.any() {
            return;
        }
        let Some(screen) = self.screen.as_deref_mut() else { return };
        if self.natives.draw(&mut self.cx, screen, dt, bg, k, self.desktop.scale(), self.metal) {
            self.next = true;
            // what moves in it is drawn by full frames (DIL's): a fast frame draws no other window
            self.fast_next = false;
        }
        if let Some(t) = self.natives.held_at.take() {
            self.at = self.at.min(t);
        }
        // the main window's context again
        if !self.metal {
            ak::gl_make_current(ViewId::MAIN);
        }
    }

    /// The run loop is about to sleep: draw if a frame is due, then say when to wake.
    /// False when the app is over.
    fn tick(&mut self) -> bool {
        if self.ended {
            return false;
        }
        if WOKEN.swap(false, Ordering::AcqRel) {
            self.dirty = true;
        }
        self.events();
        let (resized, close) = ak::state(ViewId::MAIN, |s| (std::mem::take(&mut s.resized), std::mem::take(&mut s.close_requested))).unwrap_or((false, false));
        if resized {
            self.dirty = true;
            self.save_geometry();
        }
        self.lifecycle();
        // the user's close: the window's onClosing is asked in the next frame, and may
        // refuse it; the close goes on from there
        let close = close && !rdil_ui::app_window::close_asked(&mut self.cx);
        if close {
            // a tray icon is up and asked for it: the close hides the window
            if rdil_ui::app_window::close_hides(&self.cx) {
                ak::order_out(ViewId::MAIN);
                SHOWN.set(Shown { shown: false, ..SHOWN.get() });
            } else {
                self.quit = true;
            }
        }
        if QUIT.load(Ordering::Acquire) {
            self.quit = true;
        }
        if let Some(ms) = self.cx.frame_wanted_in() {
            if ms <= 0.5 {
                self.next = true;
            } else {
                self.at = self.at.min(ak::now() + ms / 1000.0);
            }
        }
        if !self.quit && self.frame_due() {
            self.draw_frame();
        }
        if self.quit || QUIT.load(Ordering::Acquire) {
            if self.quit_asked_until > 0.0 {
                // The app ended itself over the closes the system's quit asked for (its last
                // window went): the quit goes on, and Cocoa ends the process.
                self.quit_asked_until = 0.0;
                self.quit_answer = Some(true);
                return true;
            }
            self.ended = true;
            return false;
        }
        if self.quit_asked_until > 0.0 {
            // Every window down: the quit goes on. One still up after its moment: it refused (a
            // question of its own is open), and the quit is off.
            if rdil_ui::window::count(&self.cx) == 0 {
                self.quit_asked_until = 0.0;
                self.quit_answer = Some(true);
                return true;
            }
            if ak::now() >= self.quit_asked_until {
                self.quit_asked_until = 0.0;
                self.quit_answer = Some(false);
            } else {
                self.dirty = true; // frames until then: the closes are done in them
            }
        }
        let due_again = self.next || self.dirty || self.frame_due();
        ak::animate(due_again);
        if due_again && !self.drawable() {
            ak::wake_at(NEVER);
        } else if due_again {
            ak::request();
        } else {
            ak::wake_at(self.at);
        }
        true
    }
}

/// A drag from another app over a window whose content root is `root` (None: the main
/// one); whether it would be taken.
fn drag_over(tree: &mut rdil_ui::item::Tree, root: Option<ItemId>, x: f32, y: f32) -> bool {
    tree.external_drag_in(root);
    let at = rdil_ui::Vec2::new(x, y);
    if tree.external_drag_active() {
        tree.external_drag_move(at);
    } else {
        tree.external_drag_enter(at);
    }
    tree.external_drag_over(at)
}

/// The screens as rdil_ui lists them.
fn screen_list() -> Vec<rdil_ui::screen::Info> {
    ak::screens()
        .into_iter()
        .map(|s| rdil_ui::screen::Info {
            name: s.name,
            manufacturer: s.manufacturer,
            model: s.model,
            serial_number: s.serial,
            x: s.frame.0,
            y: s.frame.1,
            width: s.frame.2,
            height: s.frame.3,
            avail_x: s.visible.0,
            avail_y: s.visible.1,
            avail_width: s.visible.2,
            avail_height: s.visible.3,
            device_pixel_ratio: s.scale,
            pixel_density: s.px_per_mm,
            ..rdil_ui::screen::Info::default()
        })
        .collect()
}

/// The accent's seven shades (what Windows gives), by mixing with white and black.
fn accent_shades(accent: u32) -> [u32; 7] {
    let (r, g, b) = ((accent & 0xFF) as f32, ((accent >> 8) & 0xFF) as f32, ((accent >> 16) & 0xFF) as f32);
    let mut out = [0; 7];
    for (i, k) in [0.6f32, 0.4, 0.2, 0.0, -0.2, -0.4, -0.6].into_iter().enumerate() {
        let ch = |c: f32| -> u32 {
            let v = if k >= 0.0 { c + (255.0 - c) * k } else { c * (1.0 + k) };
            (v.clamp(0.0, 255.0) + 0.5) as u32
        };
        out[i] = 0xFF00_0000 | (ch(b).min(255) << 16) | (ch(g).min(255) << 8) | ch(r).min(255);
    }
    out
}

fn apply_appearance(d: &mut Desktop, cx: &mut Cx) {
    let a = mac_app::appearance();
    d.dark = a.dark;
    d.reduce_motion = a.reduce_motion;
    if a.accent != 0 {
        d.accent = a.accent;
        d.accent_palette = accent_shades(a.accent);
    }
    rdil_ui::screen::platform::set_system_24_hour(cx, if a.clock_24h { 1 } else { -1 });
    let langs = rdil_sys::macos::cf::preferred_languages();
    if !langs.is_empty() {
        rdil_text::i18n::system_languages_changed(&langs);
    }
}

/// A 24-bit BMP of top-down RGB rows.
pub fn write_bmp(path: &str, rgb: &[u8], w: i32, h: i32) -> bool {
    let stride = ((w * 3 + 3) & !3) as usize;
    let size = stride * h as usize;
    let mut out = Vec::with_capacity(54 + size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for y in (0..h as usize).rev() {
        let row = &rgb[y * w as usize * 3..(y + 1) * w as usize * 3];
        for px in row.as_chunks::<3>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        out.resize(out.len() + stride - w as usize * 3, 0);
    }
    std::fs::write(path, out).is_ok()
}

fn with_host<R>(f: impl FnOnce(&mut AppLoop) -> R) -> Option<R> {
    HOST.with(|h| h.try_borrow_mut().ok()?.as_mut().map(|l| f(l)))
}

/// The run loop's turn (AppKit's layer calls it before each wait).
fn tick() {
    if with_host(AppLoop::tick) == Some(false) {
        ak::stop();
    }
    // outside the loop's turn: it asks should_quit(), which takes the loop
    if let Some(go) = with_host(|l| l.quit_answer.take()).flatten() {
        mac_app::quit_answer(go);
    }
}

/// The system's quit: every Window up is asked as its close button asks (onClosing may refuse,
/// to ask about work not saved); tick() answers once they are down, or says no when one stays.
fn quit_asks() -> bool {
    with_host(|l| {
        if l.ended || rdil_ui::window::count(&l.cx) == 0 {
            return false;
        }
        rdil_ui::window::close_all(&mut l.cx);
        l.quit_asked_until = ak::now() + 1.0;
        l.dirty = true;
        ak::request();
        true
    })
    .unwrap_or(false)
}

/// ⌘Q, the Dock's Quit, logout: saved, then the app goes. Asked while a frame runs (a
/// menu performed from inside it), the loop ends on its own instead.
fn should_quit() -> bool {
    let saved = with_host(|l| {
        rdil_ui::window::before_quit(&mut l.cx);
        rdil_ui::window::save_all(&mut l.cx);
        l.save_geometry();
        l.ended = true;
        desktop::set_lifecycle(&mut l.cx, State::Suspended);
        rdil_ui::settings::flush(&mut l.cx);
    });
    if saved.is_none() {
        QUIT.store(true, Ordering::Release);
        wake_loop();
        return false;
    }
    true
}

// ---- Application -------------------------------------------------------------------------

/// What `main` is handed (DIL's dil::Application): the platform is up, the settings store
/// is open. `run` builds the screen and runs until the app is over.
pub struct Application {
    _not_send: std::marker::PhantomData<*const ()>,
}

impl Application {
    pub fn run<S: Component>(&mut self) -> i32 {
        self.run_(|cx| Box::new(S::new_root(cx)), None)
    }

    pub fn run_with<S: Component>(&mut self, per_frame: impl FnMut(&mut Cx) + 'static) -> i32 {
        self.run_(|cx| Box::new(S::new_root(cx)), Some(Box::new(per_frame)))
    }

    pub fn with_cx<R>(&mut self, f: impl FnOnce(&mut Cx) -> R) -> R {
        with_host(|l| f(&mut l.cx)).expect("the host is up")
    }

    pub fn scale(&self) -> f32 {
        with_host(|l| l.desktop.scale()).unwrap_or(1.0)
    }

    pub fn request_frame(&self) {
        wake_loop();
    }

    pub fn quit(&self) {
        quit();
    }

    fn run_(&mut self, make: impl FnOnce(&mut Cx) -> Box<dyn AnyScreen>, per_frame: Option<PerFrame>) -> i32 {
        with_host(|l| {
            let screen = make(&mut l.cx);
            l.screen = Some(screen);
            l.per_frame = per_frame;
            l.dirty = true;
        });
        ak::run(tick);
        with_host(|l| {
            l.save_geometry();
            rdil_ui::window::save_all(&mut l.cx);
            if let Some(mut s) = l.screen.take() {
                s.destroy(&mut l.cx);
            }
            l.exit_code
        })
        .unwrap_or(0)
    }
}

/// Draw one more frame as soon as the loop can, from any thread.
pub fn request_frame_from_anywhere() {
    wake_loop();
}

/// The app ends, even where closing only hides the window. From any thread.
pub fn quit() {
    QUIT.store(true, Ordering::Release);
    wake_loop();
}

fn app_window_show() {
    SHOWN.set(Shown { want_show: true, want_hide: false, ..SHOWN.get() });
    wake_loop();
}

fn app_window_hide() {
    SHOWN.set(Shown { want_hide: true, want_show: false, ..SHOWN.get() });
    wake_loop();
}

fn app_window_shown() -> bool {
    SHOWN.get().shown
}

// ---- the entry -----------------------------------------------------------------------------

/// dil.assets in the bundle's Resources, else beside the executable, else in the build's
/// <program>.macos folder.
fn load_assets() {
    let mut places = Vec::new();
    if let Some(r) = mac_app::bundle_resources() {
        places.push(std::path::PathBuf::from(r).join("dil.assets"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        places.push(dir.join("dil.assets"));
        if let Some(n) = exe.file_name() {
            places.push(dir.join(format!("{}.macos", n.to_string_lossy())).join("dil.assets"));
        }
    }
    for p in places {
        if let Ok(pak) = std::fs::read(&p)
            && !pak.is_empty()
        {
            desktop::set_embedded_assets(pak.leak());
            return;
        }
    }
}

/// Metal when built with it and there is a device; else OpenGL. The window is made here.
fn open_window(spec: &mut WindowSpec, want_metal: bool) -> Option<bool> {
    if want_metal && cfg!(feature = "metal") {
        spec.surface = Surface::Metal;
        if let Some(_v) = ak::open_main(spec) {
            #[cfg(feature = "metal")]
            {
                let (layer, device) = ak::metal_layer(ViewId::MAIN);
                if !device.is_null() {
                    // SAFETY: the main view's layer, alive until the host shuts the renderer
                    // down before the window goes.
                    unsafe { rdil_render::gpu::metal::set_native_window(Some(rdil_sys::metal::Layer(layer as usize))) };
                    rdil_render::gpu::select(rdil_render::gpu::Api::Metal);
                    if rdil_render::gpu::init() {
                        return Some(true);
                    }
                    rdil_core::log::info("rdil", "Metal could not be set up (the backend did not start): OpenGL instead");
                } else {
                    rdil_core::log::info("rdil", "Metal could not be set up (no Metal device): OpenGL instead");
                }
            }
            ak::destroy(ViewId::MAIN);
        }
    }
    spec.surface = Surface::Gl;
    ak::open_main(spec)?;
    ak::gl_make_current(ViewId::MAIN);
    match ak::load_gl() {
        Ok(g) => rdil_render::gpu::gl::set_gl(g),
        Err(e) => {
            rdil_core::log::error("rdil", &format!("OpenGL: {e}"));
            return None;
        }
    }
    #[cfg(feature = "metal")]
    rdil_render::gpu::select(rdil_render::gpu::Api::OpenGl);
    if !rdil_render::gpu::init() {
        rdil_core::log::error("rdil", "the graphics context could not be set up");
        return None;
    }
    Some(false)
}

/// DIL's main and AppHost::enter: the platform up, then `main(app)`.
pub fn start(info: &'static AppInfo, init: fn(&mut Cx), main: impl FnOnce(&mut Application) -> i32) -> ExitCode {
    let pool = ak::AutoreleasePool::new();
    let started = ak::now();
    let opt = crate::options::parse();
    crate::log::install(info.id, opt.log_file);
    // what keeps things on the app's behalf (rdil-secret) files them under its id
    rdil_sys::identity::set_app_id(info.id);
    SHOT.with(|s| *s.borrow_mut() = opt.shot.clone());

    // the application, its delegate and its menus, before anything else
    mac_app::start(info.name, !info.agent && !opt.hidden, should_quit);
    mac_app::set_quit_asks(quit_asks);
    #[cfg(feature = "accessibility")]
    rdil_sys::macos::ax::install();

    let mut cx = Cx::new();
    rdil_core::PostHost::posted(&mut cx).set_wake(wake_loop);
    let files = crate::platform::files_dir(info.id);
    rdil_ui::screen::platform::set_files_dir(&mut cx, &files);
    rdil_ui::screen::platform::set_cache_dir(&mut cx, &crate::platform::cache_dir(info.id));
    rdil_ui::settings::open(&mut cx, format!("{files}/dil.settings"));
    load_assets();
    rdil_ui::pictures::set_asset_reader(Some(desktop::read_asset));
    rdil_ui::pictures::set_host_wake(Some(Arc::new(wake_loop)));
    // a click on the tray's status item (rdil-tray) draws a frame for it
    rdil_sys::macos::statusitem::set_wake(wake_loop);
    let requests: Requests = std::rc::Rc::default();
    crate::platform::install(&mut cx, requests.clone(), info.id);
    rdil_ui::screen::clipboard::HOST.set(|| Box::new(crate::clipboard::Clipboard));
    rdil_ui::pick::HOST.set(|cx| Box::new(crate::pick::Picker { files: rdil_ui::screen::platform::files_dir(cx).to_string(), poster: rdil_core::PostHost::posted(cx).poster() }));
    let mut desktop_layer = Desktop::default();
    apply_appearance(&mut desktop_layer, &mut cx);
    init(&mut cx);

    // the window: the manifest's default size (at most 80 % of the visible frame), or the
    // remembered geometry when it is still on a screen
    let vis = ak::screens().first().map_or((1280.0, 800.0), |s| (s.visible.2, s.visible.3));
    let mut spec = WindowSpec {
        title: info.name.to_string(),
        width: info.default_w.min((vis.0 * 0.8) as i32).max(info.min_w),
        height: info.default_h.min((vis.1 * 0.8) as i32).max(info.min_h),
        min_w: info.min_w,
        min_h: info.min_h,
        placed: None,
        maximised: rdil_ui::settings::get_bool(&cx, GEO_MAX, false),
        transparent_titlebar: info.transparent_titlebar,
        surface: Surface::Gl,
    };
    let (rw, rh) = (rdil_ui::settings::get_int(&cx, GEO_W, 0), rdil_ui::settings::get_int(&cx, GEO_H, 0));
    let (rx, ry) = (rdil_ui::settings::get_int(&cx, GEO_X, -100_000), rdil_ui::settings::get_int(&cx, GEO_Y, -100_000));
    if let Some((w, h)) = opt.size {
        (spec.width, spec.height, spec.maximised) = (w, h, false);
    } else if rw >= info.min_w && rh >= info.min_h {
        (spec.width, spec.height) = (rw, rh);
        if ak::on_a_screen(rx, ry, rw, rh) {
            spec.placed = Some((rx, ry));
        }
    }
    let Some(metal) = open_window(&mut spec, !opt.gl) else {
        rdil_core::log::error("rdil", "no window could be opened");
        return ExitCode::from(1);
    };
    METAL.set(metal);
    let scale = ak::state(ViewId::MAIN, |s| s.scale).unwrap_or(1.0);
    desktop_layer.set_real_display((96.0 * scale + 0.5) as i32);
    crate::fonts::use_system_fonts(16.0 * desktop_layer.scale());
    rdil_render::font::set_default_scale(desktop_layer.scale());
    rdil_ui::fontelems::load_bundled_fonts(None);
    rdil_ui::app_window::install(&mut cx, rdil_ui::app_window::Hooks { show: Some(app_window_show), hide: Some(app_window_hide), shown: Some(app_window_shown), quit: Some(quit) });
    // a declared MenuBar goes to the screen's menu bar
    rdil_ui::menubar::set_native(&mut cx, true);

    let natives = Natives::new(if metal { Surface::Metal } else { Surface::Gl });
    natives.install(&mut cx, true);
    if std::env::var_os("DIL_NO_FAST").is_some() {
        cx.tree.set_fast_frames(false);
    }
    if opt.no_incremental_layout {
        cx.tree.set_incremental_layout(false);
    }
    if opt.check_layout {
        cx.tree.set_layout_check(true);
    }
    desktop::set_lifecycle(&mut cx, State::Active);
    cx.tree.set_drag_out_host(Some(crate::clipboard::drag_out));

    let l = AppLoop {
        info,
        opt,
        cx,
        screen: None,
        per_frame: None,
        dl: DrawList::new(),
        desktop: desktop_layer,
        metal,
        input: WinInput::default(),
        natives,
        #[cfg(feature = "accessibility")]
        ax: crate::a11y::Ax::default(),
        dirty: true,
        next: false,
        at: NEVER,
        tick_wait: false,
        last_tick: 0,
        early: false,
        fast_next: false,
        fast_fb: (0, 0),
        pacer: rdil_core::pacing::FramePacer::new(),
        damage: DamageTracker::default(),
        partial_ok: std::env::var_os("DIL_NO_PARTIAL").is_none(),
        started,
        first_frame: false,
        frames: 0,
        frames_shot: 0,
        factor_known: false,
        asked_factor: -1.0,
        seen_limits: ((0, 0), (0, 0)),
        seen_title: None,
        dark_title: None,
        menus_seen: u32::MAX,
        menu_items: Vec::new(),
        screens_changed: true,
        ime_target: None,
        typing: ViewId::MAIN,
        app_active: true,
        app_hidden: false,
        keep_awake: false,
        quit: false,
        ended: false,
        quit_asked_until: 0.0,
        quit_answer: None,
        exit_code: 0,
        requests,
    };
    HOST.with(|h| **h.borrow_mut() = Some(Box::new(l)));

    let mut app = Application { _not_send: std::marker::PhantomData };
    let rc = main(&mut app);

    // teardown: the settings on disk; the renderer before the window it draws to
    with_host(|l| rdil_ui::settings::flush(&mut l.cx));
    if let Some(l) = HOST.with(|h| h.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        if !l.metal {
            ak::gl_make_current(ViewId::MAIN);
        }
        rdil_render::gpu::shutdown();
        rdil_render::gpu::lost();
        rdil_render::font::graphics_lost();
        drop(l);
    }
    ak::set_keep_awake(false);
    // the window goes now, not with the thread's state at exit
    ak::destroy(ViewId::MAIN);
    drop(pool);
    ExitCode::from(rc.clamp(0, 255) as u8)
}

#[cfg(test)]
mod tests {
    #[test]
    fn accent_shades_run_light_to_dark() {
        let p = super::accent_shades(0xFF80_4020);
        assert_eq!(p[3], 0xFF80_4020);
        assert!((p[0] & 0xFF) > (p[3] & 0xFF) && (p[6] & 0xFF) < (p[3] & 0xFF));
    }
}
