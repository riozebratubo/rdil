//! The Linux host's loop (DIL's dil_app_linux.cpp): `start` -> a Wayland or X11 window ->
//! OpenGL (or Vulkan) -> the screen.
//!
//! The same model as the other hosts: it draws only when something asks. A frame is due
//! when an event changed something, when work finished on another thread woke the loop, or
//! when the last frame asked for one (`next`, or a time `at`); otherwise the loop sleeps
//! in poll() and the process does nothing at all.

use crate::portal::Notice;
use crate::clipboard::{self, Shared};
use crate::display::{self, Display, Event, Presenter, WinId, WindowSpec, now};
use crate::options::Options;
use crate::platform::{Request, Requests};
use crate::session;
use crate::windows::{Natives, feed};
use rdil_render::draw::{ClipRect, DamageTracker, DrawList, set_draw_shared};
use rdil_sys::linux::sys;
use rdil_ui::desktop::{self, Desktop};
use rdil_ui::registry::AnyComponent as AnyScreen;
use rdil_ui::screen::app::State;
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect, SessionId};
use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a Linux app is, from its LinuxManifest.json (DIL's generated dil_linux_app.h).
#[derive(Clone, Copy, Debug)]
pub struct AppInfo {
    pub name: &'static str,
    /// the app_id, the .desktop name and the D-Bus name
    pub id: &'static str,
    /// the .desktop file's name without the extension (the manifest's desktop_id, else id)
    pub desktop_id: &'static str,
    pub version: &'static str,
    pub version_code: i32,
    pub single_instance: bool,
    /// dp
    pub min_w: i32,
    pub min_h: i32,
    pub default_w: i32,
    pub default_h: i32,
    /// freedesktop Categories, ';' separated
    pub categories: &'static str,
    pub mime_types: &'static [&'static str],
}

impl AppInfo {
    /// What a build with no manifest is: named after nothing.
    pub const DEFAULT: AppInfo = AppInfo { name: "rdil", id: "rdil", desktop_id: "rdil", version: "0.0.0", version_code: 0, single_instance: false, min_w: 320, min_h: 400, default_w: 960, default_h: 640, categories: "Utility;", mime_types: &[] };
}

const NEVER: f64 = f64::INFINITY;
const GEO_W: &str = "dil.window.w";
const GEO_H: &str = "dil.window.h";
const GEO_MAX: &str = "dil.window.max";

struct Wake {
    fd: sys::WakeFd,
    woken: AtomicBool,
}

static WAKE: std::sync::OnceLock<Arc<Wake>> = std::sync::OnceLock::new();
static QUIT: AtomicBool = AtomicBool::new(false);

fn wake_loop() {
    if let Some(w) = WAKE.get() {
        w.woken.store(true, Ordering::Release);
        w.fd.wake();
    }
}

fn take_woken() -> bool {
    WAKE.get().is_some_and(|w| {
        w.fd.drain();
        w.woken.swap(false, Ordering::AcqRel)
    })
}

/// The app's window as app_window's hooks see it (they run inside a frame).
#[derive(Clone, Copy, Default)]
struct Shown {
    shown: bool,
    want_show: bool,
    want_hide: bool,
}

thread_local! {
    static HOST: RefCell<Option<Box<AppLoop>>> = const { RefCell::new(None) };
    static SHOWN: Cell<Shown> = const { Cell::new(Shown { shown: true, want_show: false, want_hide: false }) };
}

/// The loop's state (DIL's AppLoop).
struct AppLoop {
    info: &'static AppInfo,
    opt: Options,
    cx: Cx,
    screen: Option<Box<dyn AnyScreen>>,
    per_frame: Option<Box<dyn FnMut(&mut Cx)>>,
    dl: DrawList,
    desktop: Desktop,
    display: Shared,
    vulkan: bool,

    dirty: bool,
    /// a drag from outside over a window: where, for the answer after each frame
    drag_at: Option<(WinId, rdil_ui::Vec2)>,
    /// SIGTERM or SIGINT came and the Windows were asked to close; until when they are
    /// waited for (0: not)
    term_asked: bool,
    term_until: f64,
    screens_changed: bool,
    next: bool,
    /// seconds on the host's clock; NEVER for no time
    at: f64,
    /// when the frame tasks run without a frame (tasks_only) next want the time: the frame
    /// itself may wait for the compositor, they do not (DIL's task_at)
    task_at: f64,
    /// A frame that changed nothing is not presented, and presenting is what held the loop
    /// to the display: a skipped frame that wants the next holds it a refresh period.
    hold_until: f64,
    /// presents or binds that failed in a row, and how long the next try waits
    retry: rdil_core::pacing::PresentRetry,
    /// Frames that cannot keep up with every refresh are shown every second one, or third,
    /// evenly, rather than whenever each happens to be ready (rdil-core's FrameDivisor) --
    /// where the window system says what a refresh is (Display::refresh_hz): a period
    /// learned from the frames would follow the divisor it was to judge. `refresh` is that
    /// period, 0 where it is not said; `in_run`: this frame is one of a run, which is what
    /// the divisor is judged by.
    divisor: rdil_core::pacing::FrameDivisor,
    refresh: f64,
    /// the display's rate as it last said it, and when it was asked
    hz: f64,
    hz_asked: f64,
    prev_start: f64,
    in_run: bool,
    /// When the frame after a divided one was to start: frames `divisor` refreshes apart
    /// from one another, not from whenever each happened to begin -- held from its own
    /// start, each frame's lateness was added to every one after it.
    pace_next: f64,
    /// How long this frame waited for the display before it was presented (a swapchain
    /// image, the frame in flight, the buffer's age): the display's pace, not the frame's
    /// work, so not what it cost.
    waited: f64,
    /// the `divisor` switch (DIL_DIVISOR=0 turns it off)
    divisor_on: bool,
    posted: bool,
    fast_next: bool,
    fast_fb: (i32, i32),
    pacer: rdil_core::pacing::FramePacer,
    damage: DamageTracker,
    partial_ok: bool,
    /// other windows drew since the last full frame of this one
    others_drew: bool,

    started: f64,
    first_frame: bool,
    frames: i32,
    frames_shot: i32,
    factor_known: bool,
    asked_factor: f32,
    seen_limits: ((i32, i32), (i32, i32)),
    seen_title: Option<String>,
    /// the accessibility bus: what a screen reader reads the window by
    #[cfg(feature = "accessibility")]
    ax: crate::a11y::Ax,
    /// the editor the input method composes for
    ime_target: Option<ItemId>,
    /// the window last typed or pressed in: where a composition's text goes
    typing: WinId,
    keep_awake: bool,
    quit: bool,
    exit_code: i32,
    requests: Requests,
    natives: Natives,
}

impl AppLoop {
    fn d<R>(&self, f: impl FnOnce(&mut dyn Display) -> R) -> R {
        f(self.display.borrow_mut().as_mut())
    }

    fn screen_root(&self) -> Option<ItemId> {
        self.screen.as_ref().map(|s| s.root())
    }

    fn cx_now(&self) -> f64 {
        use rdil_core::TimerHost;
        self.cx.now_ms() / 1000.0
    }

    fn blocked(&self, win: WinId) -> bool {
        crate::windows::blocked(&self.cx, &self.natives, win)
    }

    // ---- what the display heard ----

    fn events(&mut self) {
        let events = self.d(|d| d.events());
        for e in events {
            self.event(e);
        }
        self.cx.tree.use_session(SessionId::MAIN);
        // any window of ours: a Window's frames are drawn after the main one's
        let mut wins = self.natives.display_windows();
        wins.push(WinId::MAIN);
        let want = self.d(|d| wins.iter().any(|&id| d.window(id).is_some_and(|w| w.wants_frame || w.resized || w.close_requested)));
        self.dirty |= want;
    }

    fn key(&mut self, win: WinId, down: bool, key: i32, mods: i32, text: &str, repeat: bool) {
        // a key pressed in a window a modal one blocks is not sent (one let go still is,
        // so nothing stays held)
        if down && self.blocked(win) {
            return;
        }
        self.typing = win;
        if win != WinId::MAIN {
            self.cx.tree.use_session(self.natives.session_of(win));
        } else {
            self.cx.tree.use_session(SessionId::MAIN);
        }
        let taken = self.cx.tree.key(down, key, mods, text, repeat);
        if self.opt.log_input && !repeat {
            rdil_core::log::info("rdil", &format!("key {} code 0x{key:x} text {text:?} -> {taken}", if down { "down" } else { "up" }));
        }
        self.dirty = true;
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Key { win, key, mods, text, down, repeat } => {
                if key == rdil_core::keys::Key_F11 {
                    if down && !repeat {
                        let on = !rdil_ui::screen::platform::full_screen(&self.cx);
                        rdil_ui::screen::platform::set_full_screen(&mut self.cx, on);
                        self.dirty = true;
                    }
                    return;
                }
                self.key(win, down, key, mods, &text, repeat);
            }
            Event::Back { win, down } => self.key(win, down, rdil_core::keys::Key_Back, 0, "", false),
            Event::Modifiers(m) => {
                self.cx.tree.use_session(SessionId::MAIN);
                self.cx.tree.set_held_modifiers(m);
                self.dirty = true;
            }
            Event::Input { win, event } => {
                if self.blocked(win) && event.kind == rdil_ui::input::InputKind::Press {
                    return;
                }
                if self.opt.log_input {
                    rdil_core::log::info("rdil", &format!("{:?} {:?} id {} at {},{}", event.device, event.kind, event.id, event.x.round() as i32, event.y.round() as i32));
                }
                if event.kind == rdil_ui::input::InputKind::Press {
                    self.typing = win;
                }
                self.cx.tree.use_session(self.natives.session_of(win));
                self.cx.tree.push_input(event);
                self.dirty = true;
            }
            Event::Ime { commit, text } => {
                if let Some(id) = self.ime_target {
                    self.cx.tree.use_session(self.natives.session_of(self.typing));
                    self.cx.tree.ime(id, commit, &text);
                    self.dirty = true;
                }
            }
            Event::ImeDelete { before, after } => {
                if let Some(id) = self.ime_target {
                    session::ime_delete(&mut self.cx.tree, id, before as usize, after as usize);
                    self.dirty = true;
                }
            }
            Event::Lifecycle { active, suspended } => {
                let st = if suspended { State::Suspended } else if active { State::Active } else { State::Inactive };
                desktop::set_lifecycle(&mut self.cx, st);
                self.apply_keep_awake();
                if st != State::Active {
                    self.save_geometry();
                }
                self.dirty = true;
            }
            Event::Screens => {
                self.screens_changed = true;
                self.dirty = true;
            }
            Event::DragOver { win, x, y, mimes } => {
                let root = self.content_root(win);
                let accept = !self.blocked(win) && session::drag_over(&mut self.cx.tree, root, x, y, &mimes);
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
                self.dirty = true;
            }
            Event::Drop { win, x, y, data } => {
                self.drag_at = None;
                let root = self.content_root(win);
                session::drop(&mut self.cx.tree, root, x, y, &data);
                self.dirty = true;
            }
            Event::DragOutEnded { taken, moved } => {
                // CopyAction and MoveAction
                self.cx.tree.drag_out_ended_action(if !taken { 0 } else if moved { 2 } else { 1 });
                self.dirty = true;
            }
            Event::DismissPopups => {
                self.dismiss_popups();
                self.dirty = true;
            }
        }
    }

    /// The popups in windows of their own close, as a native menu does (DIL's
    /// dismiss_popup_windows).
    fn dismiss_popups(&mut self) {
        if let Some(s) = self.screen.as_deref_mut() {
            Natives::dismiss_popups(&mut self.cx, s);
        }
    }

    /// The content root of the Window `win` shows; None for the main one.
    fn content_root(&self, win: WinId) -> Option<ItemId> {
        self.natives.window_of(win).and_then(|id| rdil_ui::window::state(&self.cx, id)).and_then(|s| s.root)
    }

    /// The editor with focus, as the input method is told of it.
    fn ime(&mut self) {
        let context = session::ime_context(&mut self.cx.tree, &mut self.ime_target);
        self.d(|d| d.set_ime(context.as_ref()));
    }

    // ---- geometry ----

    fn save_geometry(&mut self) {
        // a window never shown has no size to remember
        if !self.first_frame || self.opt.hidden {
            return;
        }
        let Some((w, h, max, full)) = self.d(|d| d.window(WinId::MAIN).map(|w| (w.logical_w, w.logical_h, w.maximised, w.fullscreen))) else { return };
        if full {
            return;
        }
        let cx = &mut self.cx;
        rdil_ui::settings::set_autoflush(cx, false);
        if !max {
            rdil_ui::settings::set_int(cx, GEO_W, w);
            rdil_ui::settings::set_int(cx, GEO_H, h);
        }
        rdil_ui::settings::set_bool(cx, GEO_MAX, max);
        rdil_ui::settings::flush(cx);
        rdil_ui::settings::set_autoflush(cx, true);
    }

    fn apply_keep_awake(&mut self) {
        // held only while asked for and in the foreground
        let hold = self.keep_awake && rdil_ui::screen::app::state(&self.cx) == State::Active;
        self.d(|d| d.set_keep_awake(hold));
        crate::portal::with(|s| s.set_keep_awake(hold));
    }

    /// What the runtime asked of the host meanwhile.
    fn run_requests(&mut self) {
        let reqs = std::mem::take(&mut *self.requests.borrow_mut());
        for r in reqs {
            match r {
                Request::FullScreen(on) => self.d(|d| d.set_fullscreen(WinId::MAIN, on)),
                Request::KeepAwake(on) => {
                    self.keep_awake = on;
                    self.apply_keep_awake();
                }
                // Wayland places windows itself
                Request::MoveToScreen(root, i) => {
                    let win = self.natives.display_window(&self.cx, root.filter(|r| Some(*r) != self.screen_root()));
                    let at = rdil_ui::screen::screens(&self.cx).get(i).map(|s| (s.avail_x as i32, s.avail_y as i32));
                    if let Some((x, y)) = at {
                        self.d(|d| d.move_to(win, x, y));
                    }
                }
            }
        }
        let s = SHOWN.get();
        if s.want_show {
            self.d(|d| {
                d.show(WinId::MAIN);
                d.raise(WinId::MAIN, "");
            });
            SHOWN.set(Shown { shown: true, want_show: false, want_hide: false });
        } else if s.want_hide {
            self.d(|d| d.hide(WinId::MAIN));
            SHOWN.set(Shown { shown: false, want_show: false, want_hide: false });
        }
    }

    // ---- the frame ----

    /// The screens there are, and which one each window is on.
    fn check_screens(&mut self) {
        if !std::mem::take(&mut self.screens_changed) {
            return;
        }
        let list = self.d(|d| d.screens());
        rdil_ui::screen::set_screens(&mut self.cx, list);
    }

    fn window_screens(&mut self) {
        let mut roots = self.natives.roots(&self.cx);
        if let Some(r) = self.screen_root() {
            roots.push((r, WinId::MAIN));
        }
        for (root, win) in roots {
            let on = self.d(|d| d.screen_of(win));
            rdil_ui::screen::set_window_screen_if(&mut self.cx, root, on);
        }
    }

    /// A full frame's work, up to what it drew. Answers the window colour it is drawn on.
    fn build_frame(&mut self, now: f64, dt: f32) -> u32 {
        self.check_screens();
        self.window_screens();
        // posted work, frame tasks, due timers (DIL's run_frame_tasks)
        rdil_core::post::run_posted(&mut self.cx);
        rdil_core::frame::run_frame_tasks(&mut self.cx);
        // the live inspector's requests, in a debug build (rdil_ui::inspect)
        rdil_ui::inspect::frame(&mut self.cx, self.screen.as_deref_mut());
        rdil_core::timer::run_due_timers(&mut self.cx);
        rdil_core::post::run_posted(&mut self.cx);
        if let Some(f) = self.per_frame.as_mut() {
            f(&mut self.cx);
        }
        // the style's dp from the first frame on, not from the second
        if !self.factor_known {
            self.factor_known = true;
            self.desktop.set_desktop_factor(rdil_ui::screen::window_look(&self.cx).desktop_scale);
        }
        let (fw, fh, k) = self.d(|d| d.window(WinId::MAIN).map_or((1, 1, 1.0), |w| (w.fb_w, w.fb_h, w.scale)));
        self.desktop.set_real_display((96.0 * k + 0.5) as i32);
        let display = Rect::new(0.0, 0.0, fw as f32, fh as f32);
        // rdil's own title bar takes the top of the window
        let bar = self.d(|d| d.titlebar_height()) as f32;
        self.desktop.screen = Rect::new(0.0, bar, display.w, display.h - bar);
        self.desktop.push_screen(&mut self.cx, display);

        // --click: a scripted press and release, one per two frames from the third
        let mut click = None;
        if !self.opt.clicks.is_empty() && self.frames >= 3 && self.frames % 2 == 1 {
            click = Some(self.opt.clicks.remove(0));
            self.next = true;
        }
        // --hover: the pointer moved there with no button held, after any --click
        let mut hover = None;
        if self.opt.clicks.is_empty() && !self.opt.hovers.is_empty() && self.frames >= 3 {
            hover = Some(self.opt.hovers.remove(0));
            self.next = true;
        }
        // which window has the keyboard, for Windows.active() (DIL's sync_active; found
        // missing in R12)
        let main_active = self.d(|d| d.window(WinId::MAIN).is_some_and(|w| w.active));
        let lost = self.natives.sync_active(&mut self.cx, main_active, &mut *self.display.borrow_mut());
        if lost {
            self.dismiss_popups();
        }
        let blocked = self.blocked(WinId::MAIN);
        {
            let mut d = self.display.borrow_mut();
            if let Some(w) = d.window(WinId::MAIN) {
                if let Some((x, y)) = click {
                    let down = rdil_ui::desktop::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 };
                    w.input.changes.push(down);
                    w.input.changes.push(rdil_ui::desktop::Change { down: false, ..down });
                }
                if let Some((x, y)) = click.or(hover) {
                    (w.input.x, w.input.y, w.input.valid) = (x, y, true);
                }
                if blocked {
                    w.input.changes.retain(|c| !c.down);
                }
                w.wants_frame = false;
                w.resized = false;
                feed(w, &mut self.cx.tree, now);
            }
        }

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
        if bar > 0.0 {
            self.d(|d| d.draw_titlebar(&mut dl, bg));
        }
        self.cx.end_drawn_frame(now, &dl);
        self.dl = dl;
        // the shape this frame's hover pass found
        let shape = self.cx.tree.cursor_shape();
        self.d(|d| d.show_cursor(WinId::MAIN, shape));
        self.ime();
        // the screen reader's tree, and the presses it asked for, as clicks in the next frame
        #[cfg(feature = "accessibility")]
        if let (Some(root), Some(s)) = (self.screen.as_ref().map(|s| s.root()), self.screen.as_deref_mut()) {
            // X11 says where the window is and answers in px; Wayland keeps the place to
            // itself and counts in the output's logical px
            let (active, origin, k) = self.display.borrow_mut().window(WinId::MAIN).map_or((false, None, 1.0), |w| (w.active, w.has_pos.then_some((w.x, w.y)), w.scale));
            let window = rdil_dbus::atspi::Window {
                title: self.seen_title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| self.info.name.to_string()),
                active,
                size: (fw as f32, fh as f32),
                origin,
                scale: if origin.is_some() { 1.0 } else { k },
            };
            let taps = self.ax.frame(&mut self.cx, s, &c, root, window);
            if !taps.is_empty() {
                let mut display = self.display.borrow_mut();
                if let Some(w) = display.window(WinId::MAIN) {
                    for (x, y) in taps {
                        let down = rdil_ui::desktop::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 };
                        w.input.changes.push(down);
                        w.input.changes.push(rdil_ui::desktop::Change { down: false, ..down });
                    }
                    w.wants_frame = true;
                }
                self.dirty = true;
            }
        }
        self.take_wants(now);
        self.fast_fb = (fw, fh);

        // --check-layout: what this frame's incremental pass placed differently
        let mism = self.cx.tree.layout_mismatches();
        if !mism.is_empty() {
            for x in mism.iter().take(200) {
                rdil_core::log::info("rdil", &format!("layout check: {x:?}"));
            }
            self.cx.tree.clear_layout_mismatches();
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

    /// ApplicationWindow's limits, title and written root size, to the window.
    fn window_wants(&mut self) {
        let mw = rdil_ui::window::state(&self.cx, rdil_ui::window::WindowId::MAIN).cloned().unwrap_or_default();
        // the larger of the manifest's minimum and the .dil's, logical px
        let factor = self.desktop.factor;
        let dp = |v: i32| (v as f32 * factor + 0.5) as i32;
        let min = (self.info.min_w.max(dp(mw.min_width)), self.info.min_h.max(dp(mw.min_height)));
        let max = (dp(mw.max_width), dp(mw.max_height));
        if (min, max) != self.seen_limits {
            self.seen_limits = (min, max);
            self.d(|d| d.set_size_limits(WinId::MAIN, min, max));
        }
        if self.seen_title.as_deref() != Some(mw.title.as_str()) {
            self.seen_title = Some(mw.title.clone());
            let name = self.info.name;
            self.d(|d| d.set_title(WinId::MAIN, if mw.title.is_empty() { name } else { &mw.title }));
        }
        // The root's written width and height do not size the window here, as DIL's Linux host
        // (only its Windows one has fit_to_root): the window is the manifest's, --size's or
        // the remembered one, whatever ApplicationWindow writes (the user's pick, 2026-12-15).
    }

    /// What the frame asked of the next.
    fn take_wants(&mut self, now: f64) {
        let wanted = self.cx.frame_wanted_in();
        self.fast_next = self.cx.fast_only();
        match wanted {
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

    fn period(&self) -> f64 {
        if self.pacer.period() > 0.0 { self.pacer.period() } else { 1.0 / 60.0 }
    }

    /// Every how many refreshes a frame is shown.
    fn frame_every(&self) -> u32 {
        if self.divisor_on && self.refresh > 0.0 { self.divisor.divisor() } else { 1 }
    }

    fn held(&self) -> bool {
        self.hold_until > 0.0 && now() < self.hold_until
    }

    fn frame_due(&self) -> bool {
        self.dirty || (self.next && !self.held()) || (self.at < NEVER && now() >= self.at)
    }

    /// How long the loop may sleep: None for no limit. A frame that is due but must wait for
    /// the compositor's frame callback sleeps until that arrives (an event on the display's
    /// fd); otherwise until the frame's time, or the frame tasks' (DIL's sleep_ms).
    fn sleep_ms(&self) -> Option<u32> {
        let ms_until = |until: f64| rdil_core::pacing::ms_until(until, now());
        let mut ms = None;
        if self.frame_due() {
            if self.drawable() {
                return Some(0);
            }
        } else {
            let until = if self.next { self.hold_until.min(self.at) } else { self.at };
            if until < NEVER {
                ms = Some(ms_until(until));
            }
        }
        if self.task_at < NEVER {
            let t = ms_until(self.task_at);
            ms = Some(ms.map_or(t, |m: u32| m.min(t)));
        }
        ms
    }

    /// Whether the main window can take a frame now: input waiting is drawn even while a
    /// spinner's frame waits for the compositor (can_draw_for_input).
    fn drawable(&self) -> bool {
        self.d(|d| {
            let input = d.window(WinId::MAIN).is_some_and(|w| w.wants_frame);
            (if input { d.can_draw_for_input(WinId::MAIN) } else { d.can_draw(WinId::MAIN) }) && d.window(WinId::MAIN).is_some_and(|w| w.fb_w > 0 && w.fb_h > 0 && !w.suspended)
        }) && !self.off_screen()
    }

    /// The app has its window off the screen (a tray app that starts hidden, X11's hide()):
    /// nobody sees a frame, and nothing there holds one back -- a hidden Wayland window is
    /// given no buffer and so no frame callback, and an animation in it was built and drawn
    /// thousands of times a second. --hidden and --shot are tests that draw without a window
    /// on purpose.
    fn off_screen(&self) -> bool {
        self.first_frame && !self.opt.hidden && self.opt.shot.is_empty() && !self.d(|d| d.shows())
    }

    /// A present or a bind failed: tried again by a whole frame, at once the first time and
    /// then after a wait -- never back to back, which spent a core for as long as it went on
    /// (rdil-core's PresentRetry).
    fn retry(&mut self) {
        let wait = self.retry.failed();
        self.retry_whole(wait);
    }

    /// The main window's frame failed -- no context, no device, no present: tried again
    /// `wait` from now, by a whole build, and by nothing sooner. What the last frame asked
    /// of the next is dropped: left set, `next` had the loop come straight back for as long
    /// as the failure lasted (an animation running as the device went), and a fast frame
    /// would draw the old list's textures, which a device made again no longer has. The
    /// frame built then asks again. No buffer holds this frame either: the next is whole.
    /// The time is set, not the sooner of it and what stood: a time already past (the
    /// first try's, which is at once) left standing when the failure came before the build
    /// -- which is what takes a new one -- had the loop come back at once for as long as
    /// the device could not be made (review 2026-12-24). And `next` is held until then, for
    /// whatever asks in between (another window's frame, a timer that came due).
    fn retry_whole(&mut self, wait: f64) {
        self.next = false;
        self.fast_next = false;
        self.damage.reset();
        self.cx.drop_frame_wants();
        self.at = now() + wait;
        self.hold_until = self.at;
    }

    /// Nothing to draw into (hidden, or the compositor has not asked for a frame): what
    /// arrived off the frame thread still runs. The frame stays owed for its own reasons --
    /// dirty, next, at, fast_next -- and is drawn when the compositor asks: dropping them
    /// here and asking again when the callback came made every frame of a spinner a full
    /// one (fast=0 of 60 a second; DIL's, 2026-12-13).
    fn tasks_only(&mut self) {
        let t = now();
        self.posted = false;
        // (what every host runs then: rdil_ui::hostloop)
        let wanted = rdil_ui::hostloop::run_tasks_only(&mut self.cx, self.screen.as_deref_mut());
        // a task asking for the next frame is looked at again a refresh period later
        self.task_at = rdil_ui::hostloop::tasks_due_at(wanted, t, self.period());
    }

    fn draw_frame(&mut self) {
        // The main window cannot take a frame (hidden, minimised, on another workspace,
        // behind another window: no frame callback comes) -- but a Window's window or a
        // popup may well be in plain view, and they are drawn after the main one's frame, by
        // the same build of the screen (their bindings are the screen's). So with one up the
        // screen is still built, the main window's frame is neither drawn nor shown and
        // stays owed, and theirs are. Before, nothing was done at all here: a Window
        // maximised over the main one stopped drawing and took no input (GNOME stops a
        // covered window's frame callbacks, then suspends it).
        let unseen = !self.drawable();
        let sized = self.d(|d| d.window(WinId::MAIN).is_some_and(|w| w.fb_w > 0 && w.fb_h > 0));
        if unseen && (self.vulkan || !self.first_frame || !sized || !self.natives.any()) {
            self.tasks_only();
            self.run_requests();
            return;
        }
        // a full frame runs the tasks itself
        self.task_at = NEVER;
        let woken = std::mem::take(&mut self.dirty);
        // Vulkan's device, lost with the frame before (frame_end(), or frame_begin()): made
        // again here, before the screen is built. frame_begin() makes it again too -- but by
        // then the list is built, against a device that was not there: no glyph page and no
        // picture could be uploaded for it (create_texture() answers 0), and the frame went
        // up with its text and pictures missing, to stay until something else changed.
        #[cfg(feature = "vulkan")]
        if self.vulkan && !rdil_render::gpu::vulkan::ready() && !rdil_render::gpu::vulkan::init() {
            // (the posted work and the timers still run: no frame does it meanwhile)
            self.tasks_only();
            self.retry();
            self.run_requests();
            return;
        }
        let now_s = now();
        let cx_now = self.cx_now();
        // The output's own period where the window system says it, and with it the divisor;
        // the wall clock snapped to it (rdil_core::pacing), learned from the frames elsewhere.
        // (Asked once a second, not at every frame: X11 answers by asking the server where
        // the window is, twice over.)
        if now_s - self.hz_asked >= 1.0 || now_s < self.hz_asked {
            self.hz = f64::from(self.d(|d| d.refresh_hz(WinId::MAIN)));
            self.hz_asked = now_s;
        }
        let hz = self.hz;
        if (10.0..=1000.0).contains(&hz) {
            self.pacer.set_period(1.0 / hz);
            rdil_core::pacing::divisor_period(&mut self.divisor, &mut self.refresh, 1.0 / hz);
        } else {
            // not said (any more): whatever is said next is judged afresh
            if self.refresh > 0.0 {
                self.divisor.reset();
            }
            self.refresh = 0.0;
        }
        let dt = self.pacer.step(cx_now, 0.0);
        self.in_run = self.prev_start > 0.0 && rdil_core::pacing::frame_in_run(now_s - self.prev_start, self.refresh, self.frame_every());
        self.waited = 0.0;
        self.prev_start = now_s;
        self.cx.begin_frame_time();
        self.frames += 1;
        let (fw, fh) = self.d(|d| d.window(WinId::MAIN).map_or((1, 1), |w| (w.fb_w, w.fb_h)));

        // Only fast animations asked for this frame and nothing woke the window: last
        // frame's draw list, with what they move rewritten ("Fast frames").
        let due = self.at < NEVER && now_s >= self.at
            // a deadline asked at a time, which "the next frame" hid (R18)
            || self.cx.frame_due_in().is_some_and(|ms| ms <= 0.5);
        let try_fast = self.fast_next && !woken && !due && !unseen && self.per_frame.is_none() && (fw, fh) == self.fast_fb && self.opt.clicks.is_empty() && self.opt.hovers.is_empty() && self.opt.shot.is_empty();
        let mut fast = false;
        if try_fast && let Some(s) = self.screen.as_mut() {
            let display = Rect::new(0.0, 0.0, fw as f32, fh as f32);
            let c = Ctx { scale: self.desktop.scale(), dt, bounds: self.desktop.safe_area(&self.cx, display), px: 1.0, time: now_s, session: Default::default() };
            let mut dl = std::mem::take(&mut self.dl);
            fast = s.fast_frame(&mut self.cx, &c, &mut dl);
            self.dl = dl;
            if fast {
                self.cx.take_tree_wants(now_s);
                let at = self.at;
                self.take_wants(now_s);
                self.at = self.at.min(at);
            }
        }
        let bg = if fast { rdil_ui::screen::window_look(&self.cx).window } else { self.build_frame(now_s, dt) };
        self.posted = false;
        if unseen {
            // The other windows' frames, from this build. The main window's is still owed:
            // `dirty` keeps it, and it is drawn when the window can be again. Nothing here
            // waits on the display, so what asked for the next frame gets it a period later,
            // and a time asked for at that time.
            self.other_windows(dt, bg, false);
            self.task_at = self.at;
            if self.next {
                self.task_at = self.task_at.min(now_s + self.period());
            }
            self.task_at = self.task_at.max(now_s + 0.004);
            self.dirty = true;
            self.run_requests();
            return;
        }
        // the size may have changed under this frame (the root's written size)
        let (nw, nh) = self.d(|d| d.window(WinId::MAIN).map_or((1, 1), |w| (w.fb_w, w.fb_h)));
        if (nw, nh) != (fw, fh) {
            self.damage.reset();
            self.dirty = true;
            return;
        }

        if self.d(|d| d.window(WinId::MAIN).is_some_and(|w| std::mem::take(&mut w.uncovered))) {
            self.damage.reset();
        }
        // P14: what changed since the frame shown last. Nothing: the window shows this
        // frame already.
        let (changed, all) = if fast { self.damage.known(self.cx.tree.fast_frame_damage()) } else { self.damage.frame(&self.dl, fw, fh, bg) };
        let shooting = !self.opt.shot.is_empty();
        let losing = self.opt.lose_at > 0 && self.frames == self.opt.lose_at;
        if !all && changed.empty() && !shooting && !losing && self.first_frame {
            self.damage.not_shown();
            // the window shows this frame already (rdil_ui::frame_shown)
            self.cx.note_frame_shown();
            self.other_windows(dt, bg, fast);
            // (as long as a shown frame would have stayed up)
            if self.next {
                self.hold_until = now_s + self.period() * f64::from(self.frame_every());
            }
            self.run_requests();
            return;
        }
        self.hold_until = 0.0;
        if !self.first_frame {
            self.first_show();
        }
        // What the frame cost this thread when it was shown; None when it was not (a
        // failure, tried again as draw_*() arranged, or a window kept off the screen).
        let cost = if self.vulkan { self.draw_vulkan(fw, fh, bg, shooting, losing, now_s) } else { self.draw_gl(fw, fh, bg, changed, all, shooting, losing, now_s) };
        self.pace_next = match cost {
            Some(cost) => {
                self.retry.shown();
                // On screen, for whoever waits to hear so: said as it is presented, as the
                // Android and Windows hosts say it -- not taken as shown by the start of the
                // next frame, which a present that failed was too. (Not a window kept off
                // the screen: its swap put nothing up.)
                if shooting || self.d(|d| d.shows()) {
                    self.cx.note_frame_shown();
                }
                let mut pace_next = 0.0;
                if self.divisor_on && self.refresh > 0.0 {
                    rdil_core::pacing::note_frame_cost(&mut self.divisor, self.in_run, self.refresh, cost, None, "rdil");
                    let k = self.frame_every();
                    if self.next && k > 1 {
                        // the next frame `k` refreshes after this one was to start
                        // (pace_next, when this is the frame it named; this frame's own
                        // start otherwise)
                        let base = if self.in_run && self.pace_next > 0.0 && (now_s - self.pace_next).abs() < 0.5 * self.refresh { self.pace_next } else { now_s };
                        pace_next = base + f64::from(k) * self.refresh;
                        self.hold_until = pace_next;
                    }
                }
                pace_next
            }
            None => 0.0,
        };
        // Nothing went to the screen to wait on (a window not shown takes no buffer, and so
        // no frame callback): the next frame is held a refresh period, as after a frame
        // that changed nothing. Unheld, --hidden with a spinner on the page spent a core.
        if self.next && !self.d(|d| d.shows()) {
            self.hold_until = now_s + self.period();
        }
        if !self.first_frame {
            self.first_frame = true;
            let what = self.d(|d| d.context().map(rdil_sys::linux::egl::Context::describe)).unwrap_or_else(|| "Vulkan".into());
            rdil_core::log::info("rdil", &format!("first frame drawn {} ms after the app started ({}, {what})", rdil_core::text::fixed((now() - self.started) * 1000.0, 1), self.d(|d| d.name())));
            // a file on the command line ("Open with"): the app's hook
            if !self.opt.open_arg.is_empty() {
                let p = std::mem::take(&mut self.opt.open_arg);
                let abs = std::path::absolute(&p).map_or(p.clone(), |a| a.to_string_lossy().into_owned());
                rdil_ui::screen::platform::deliver_open_file(&mut self.cx, &abs);
                self.dirty = true;
            }
        }
        self.run_requests();
        self.other_windows(dt, bg, fast);
    }

    fn other_windows(&mut self, dt: f32, bg: u32, fast: bool) {
        if fast || self.vulkan || !self.natives.any() {
            return;
        }
        let k = self.d(|d| d.window(WinId::MAIN).map_or(1.0, |w| w.scale));
        let Some(screen) = self.screen.as_deref_mut() else { return };
        if self.natives.draw(&mut self.cx, screen, &self.display, dt, bg, k, self.desktop.scale()) {
            self.next = true;
            // what moves in it is drawn by full frames (DIL's): a fast frame draws no other
            // window, so a menu's show/hide went out in uneven steps (2026-12-13)
            self.fast_next = false;
        }
        // Only when one was drawn or went: said for every one visited, a Window on screen
        // had the main window drawn whole each frame, changed or not.
        if std::mem::take(&mut self.natives.drew) {
            self.others_drew = true;
        }
        if let Some(t) = self.natives.held_at.take() {
            self.at = self.at.min(t);
        }
        if std::mem::take(&mut self.natives.lost) {
            self.lost_context();
            self.dirty = true;
        }
    }

    /// The --shot's turn: true once the picture is written.
    fn shoot(&mut self, read: impl FnOnce() -> Option<Vec<u8>>, w: i32, h: i32) {
        // an idle app draws nothing, so keep drawing until the settled frame
        self.next = true;
        self.frames_shot += 1;
        if self.frames_shot < self.opt.shot_frames || (now() - self.started) * 1000.0 < f64::from(self.opt.shot_delay) {
            return;
        }
        let ok = read().is_some_and(|rgb| write_bmp(&self.opt.shot, &rgb, w, h));
        if ok {
            rdil_core::log::info("rdil", &format!("wrote {} ({w} x {h} px)", self.opt.shot));
        } else {
            rdil_core::log::error("rdil", &format!("could not write {}", self.opt.shot));
            self.exit_code = 1;
        }
        self.quit = true;
    }

    /// The frame through OpenGL, and shown. What it cost this thread, in seconds from
    /// `start` to the present without the waits for the display; None when it was not shown.
    #[allow(clippy::too_many_arguments)]
    fn draw_gl(&mut self, fw: i32, fh: i32, bg: u32, changed: ClipRect, all: bool, shooting: bool, losing: bool, start: f64) -> Option<f64> {
        use rdil_render::gpu::gl;
        if !self.d(|d| d.make_current(WinId::MAIN)) {
            self.retry();
            return None;
        }
        // (asking for the buffer's age is where a frame ahead of the display waits for it)
        let wait0 = now();
        // Asked even when the answer is not used (partial redraw off, another window drawn
        // since): the wait then fell in the first draw call instead, and was counted as the
        // frame's work by the divisor.
        let asked = self.d(|d| d.buffer_age(WinId::MAIN));
        let age = if self.partial_ok && !std::mem::take(&mut self.others_drew) { asked } else { 0 };
        self.waited = now() - wait0;
        let (need, all) = if all { (ClipRect::default(), true) } else { self.damage.for_age(age) };
        let (r, g, b) = ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0);
        if all {
            gl::gl_begin(fw, fh, r, g, b, 1.0);
        } else {
            self.d(|d| d.set_damage(WinId::MAIN, need));
            let [x, y, w, h] = need.gl_rect(fh);
            gl::gl_begin_partial(fw, fh, r, g, b, 1.0, x, y, w, h);
        }
        set_draw_shared(|s| {
            s.partial = !all;
            s.damage = need;
            s.clear = [r, g, b, 1.0];
        });
        rdil_render::gpu::render(&self.dl, fw, fh);
        set_draw_shared(|s| s.partial = false);
        if shooting {
            self.shoot(|| gl::gl_read_rgb(fh, 0, 0, fw, fh), fw, fh);
        }
        if losing {
            rdil_core::log::info("rdil", &format!("simulating a lost context on frame {}", self.frames));
        }
        let swap0 = now();
        if losing || !self.d(|d| d.swap(WinId::MAIN, (!all).then_some(changed))) {
            self.lost_context();
            return None;
        }
        Some(swap0 - start - self.waited)
    }

    /// The window is shown by the first frame it draws: the app's main function has run by
    /// then, and said where (start_on_screen) and whether (a tray app that starts hidden).
    fn first_show(&mut self) {
        if let Some(s) = crate::platform::start_screen() {
            self.d(|d| d.place(s.x + s.w / 4, s.y + s.h / 4));
        }
        if self.opt.hidden || rdil_ui::app_window::start_hidden(&self.cx) {
            SHOWN.set(Shown { shown: false, ..SHOWN.get() });
            self.d(|d| d.stay_hidden());
        } else {
            self.d(|d| d.show(WinId::MAIN));
        }
    }

    /// The frame through Vulkan, and shown: as [`AppLoop::draw_gl`].
    fn draw_vulkan(&mut self, fw: i32, fh: i32, bg: u32, shooting: bool, losing: bool, start: f64) -> Option<f64> {
        #[cfg(feature = "vulkan")]
        {
            use rdil_render::gpu::vulkan as vk;
            let (r, g, b) = ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0);
            rdil_render::gpu::select(rdil_render::gpu::Api::Vulkan);
            // Vulkan presents to the window itself, whatever Display::swap() would have
            // held back: a window that is to stay off the screen (--hidden, a tray app that
            // starts hidden) is given no frame at all, or its first present put it up. (A
            // --shot reads the frame back, so it is drawn.) No buffer holds this frame: the
            // first one shown is whole.
            if !shooting && !self.d(|d| d.shows()) {
                self.damage.reset();
                return None;
            }
            if losing {
                vk::simulate_loss();
            }
            // The swapchain image, acquired; what the build uploaded is recorded at the head
            // of the frame. False skips the frame (a swapchain being made again, a lost
            // device) and asks again shortly: the list was built for nothing, so no buffer
            // holds it -- the next frame is a whole one, and built again (a fast frame would
            // draw this list's textures, which a device made again no longer has). Not back
            // to back, and not counted as a failed present.
            // (Where a frame ahead of the display waits for it -- an image to acquire, the
            // frame in flight: `waited`, not work.)
            let wait0 = now();
            if !vk::frame_begin(fw, fh, r, g, b, 1.0) {
                self.retry_whole(0.03);
                return None;
            }
            self.waited = now() - wait0;
            vk::render(&self.dl, fw, fh);
            if shooting {
                self.shoot(|| vk::frame_read_rgb(fh, 0, 0, fw, fh), fw, fh);
            }
            let swap0 = now();
            self.d(|d| d.begin_present(WinId::MAIN));
            if !vk::frame_end() {
                // the device lost (made again before the next build) or the swapchain no
                // longer the surface's: this frame is on no screen
                self.retry();
                return None;
            }
            Some(swap0 - start - self.waited)
        }
        #[cfg(not(feature = "vulkan"))]
        {
            let _ = (fw, fh, bg, shooting, losing, start);
            None
        }
    }

    /// The GL context is gone (EGL_CONTEXT_LOST), and every texture with it: a new one, the
    /// renderer started again in it, and every window drawn whole. (Before, the renderer was
    /// started again in the lost context, and the next frame asked for at once: back to
    /// back for as long as it failed.)
    fn lost_context(&mut self) {
        rdil_core::log::error("rdil", "the graphics context was lost; starting a new one");
        rdil_render::font::graphics_lost();
        rdil_render::gpu::lost();
        if !self.d(|d| d.renew_context()) {
            rdil_core::log::error("rdil", "no new graphics context could be made");
            self.d(|d| d.make_current(WinId::MAIN));
        }
        if !rdil_render::gpu::init() {
            rdil_core::log::error("rdil", "the renderer could not start again");
        }
        self.natives.all_stale();
        self.retry();
    }

    // ---- the loop ----

    /// Waits for the display, the wake or a timer, and handles what came.
    fn wait(&mut self) {
        let ready_now = !self.d(|d| d.prepare());
        let mut fds = self.d(|d| d.fds());
        let n_display = fds.len();
        if let Some(w) = WAKE.get() {
            fds.push(w.fd.fd());
        }
        // the desktop's services: their socket, and a call's own time limit
        let (bus, bus_timeout) = crate::portal::with(|s| (Some(s.fd()), s.timeout_ms())).unwrap_or_default();
        fds.extend(bus);
        // ...and the accessibility bus: a screen reader's questions
        #[cfg(feature = "accessibility")]
        fds.extend(self.ax.fd());
        let repeat = self.d(|d| d.repeat_timeout_ms());
        let timeout = if ready_now { Some(0) } else { [self.sleep_ms(), repeat, bus_timeout].into_iter().flatten().min() };
        let mut ready = Vec::new();
        sys::wait(&fds, timeout, &mut ready);
        let readable = ready[..n_display].iter().any(|&r| r);
        self.d(|d| {
            d.dispatch(readable);
            if d.repeat_timeout_ms() == Some(0) {
                d.repeat_tick();
            }
        });
        if take_woken() {
            self.dirty = true;
            self.posted = true;
        }
        #[cfg(feature = "accessibility")]
        if self.ax.dispatch() {
            self.dirty = true;
        }
        self.notices();
    }

    /// What the desktop's services said.
    fn notices(&mut self) {
        for n in crate::portal::with(crate::portal::Services::dispatch).unwrap_or_default() {
            match n {
                Notice::Theme(t) => apply_theme(&mut self.desktop, t),
                Notice::Activate { paths, token } => {
                    self.d(|d| {
                        d.show(WinId::MAIN);
                        d.raise(WinId::MAIN, &token);
                    });
                    for p in paths {
                        rdil_ui::screen::platform::deliver_open_file(&mut self.cx, &p);
                    }
                }
                Notice::Picked(ticket, result) => rdil_ui::pick::answer(&mut self.cx, ticket, result),
            }
            self.dirty = true;
        }
    }

    /// One turn of the loop; false when the app is over.
    fn turn(&mut self) -> bool {
        self.wait();
        self.events();
        if QUIT.load(Ordering::Acquire) || self.ended_by_signal() {
            return false;
        }
        let close = self.d(|d| d.window(WinId::MAIN).is_some_and(|w| std::mem::take(&mut w.close_requested)));
        // the user's close: the window's onClosing is asked in the next frame, and may
        // refuse it; the close goes on from there
        let close = close && !rdil_ui::app_window::close_asked(&mut self.cx);
        if close {
            self.save_geometry();
            // a tray icon is up and asked for it: the user's close hides the window
            if rdil_ui::app_window::close_hides(&self.cx) {
                self.d(|d| d.hide(WinId::MAIN));
                SHOWN.set(Shown { shown: false, want_show: false, want_hide: false });
            } else {
                return false;
            }
        }
        // something outside a frame asked for one
        if let Some(ms) = self.cx.frame_wanted_in() {
            if ms <= 0.5 {
                self.next = true;
            } else {
                self.at = self.at.min(now() + ms / 1000.0);
            }
        }
        if self.frame_due() || now() >= self.task_at {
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
}

/// A debug switch set to 0 in the environment: DIL_PARTIAL=0, DIL_FAST=0 -- the names every
/// DIL host reads (dil_host_loop.h's Switches); DIL_NO_PARTIAL and DIL_NO_FAST still work.
fn off(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v.to_string_lossy().starts_with('0'))
}

/// A 24-bit BMP of top-down RGB rows: every host's is one (rdil_ui::hostloop).
pub use rdil_ui::hostloop::write_bmp;

fn with_host<R>(f: impl FnOnce(&mut AppLoop) -> R) -> Option<R> {
    HOST.with(|h| h.try_borrow_mut().ok()?.as_mut().map(|l| f(l)))
}

// ---- Application -------------------------------------------------------------------------

/// What `main` is handed (DIL's dil::Application): the platform is up, the settings store
/// is open. `run` builds the screen and runs until the app is over.
pub struct Application {
    _not_send: std::marker::PhantomData<*const ()>,
}

impl Application {
    /// Builds the screen and runs until the window is closed; the process's exit code.
    pub fn run<S: Component>(&mut self) -> i32 {
        self.run_(|cx| Box::new(S::new_root(cx)), None)
    }

    /// The same, calling `per_frame` at the top of every frame that is built.
    pub fn run_with<S: Component>(&mut self, per_frame: impl FnMut(&mut Cx) + 'static) -> i32 {
        self.run_(|cx| Box::new(S::new_root(cx)), Some(Box::new(per_frame)))
    }

    /// The context, for what an app does before run() (an image provider, a setting).
    pub fn with_cx<R>(&mut self, f: impl FnOnce(&mut Cx) -> R) -> R {
        with_host(|l| f(&mut l.cx)).expect("the host is up")
    }

    /// dp -> px for this display.
    pub fn scale(&self) -> f32 {
        with_host(|l| l.desktop.scale()).unwrap_or(1.0)
    }

    /// Draw one more frame as soon as the loop can.
    pub fn request_frame(&self) {
        wake_loop();
    }

    /// The app ends.
    pub fn quit(&self) {
        quit();
    }

    fn run_(&mut self, make: impl FnOnce(&mut Cx) -> Box<dyn AnyScreen>, per_frame: Option<Box<dyn FnMut(&mut Cx)>>) -> i32 {
        // the screen, built now: building it reads its `persist property`s back
        with_host(|l| {
            // draw_frame() says when a frame is on screen (rdil_ui::frame_shown): said before
            // the first, or a build not drawn yet would count as shown by the next
            l.cx.host_notes_frames_shown();
            let screen = make(&mut l.cx);
            l.screen = Some(screen);
            l.per_frame = per_frame;
            l.dirty = true;
        });
        while with_host(AppLoop::turn) == Some(true) {}
        with_host(|l| {
            l.save_geometry();
            rdil_ui::window::save_all(&mut l.cx);
            // the screen's onDestruction runs now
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

/// The user's languages, from the environment, best first.
fn languages() -> Vec<String> {
    let all = std::env::var("LANGUAGE").ok().filter(|v| !v.is_empty()).or_else(|| ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|x| !x.is_empty()))).unwrap_or_default();
    all.split(':').map(|l| l.split(['.', '@']).next().unwrap_or("").replace('_', "-")).filter(|l| !l.is_empty() && l != "C" && l != "POSIX").collect()
}

/// dil.assets beside the executable (inside the AppImage, beside what AppRun runs); a
/// build that was not packaged has it in the build script's <program>.linux folder.
fn load_assets() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let built = exe.file_name().map(|n| dir.join(format!("{}.linux", n.to_string_lossy())).join("dil.assets"));
    let pak = std::fs::read(dir.join("dil.assets")).ok().or_else(|| std::fs::read(built?).ok());
    if let Some(pak) = pak
        && !pak.is_empty()
    {
        desktop::set_embedded_assets(pak.leak());
    }
}

fn apply_theme(d: &mut Desktop, t: crate::portal::Theme) {
    d.dark = t.dark;
    d.reduce_motion = t.reduce_motion;
    d.accent = t.accent;
    d.accent_palette = t.palette;
    d.font_scale = t.text_scale;
    rdil_core::log::info("rdil", &format!("system theme: {}, text {}, accent #{:06x}", if t.dark { "dark" } else { "light" }, rdil_core::text::fixed(f64::from(t.text_scale), 2), t.accent & 0xFF_FFFF));
}

/// The GL (or Vulkan) renderer on the display just opened. False when neither starts.
fn start_renderer(d: &mut dyn Display, want_vulkan: bool) -> Option<bool> {
    #[cfg(feature = "vulkan")]
    if want_vulkan {
        use rdil_render::gpu::vulkan as vk;
        if let Some(w) = d.native_window(WinId::MAIN) {
            rdil_render::gpu::select(rdil_render::gpu::Api::Vulkan);
            d.set_presenter(Presenter::Own);
            // SAFETY: the display's own window, which lives as long as the renderer: the
            // host shuts the renderer down before it drops the display.
            unsafe { vk::set_native_window(Some(w)) };
            if rdil_render::gpu::init() {
                return Some(true);
            }
        }
        rdil_core::log::error("rdil", "Vulkan could not start on this window");
        return None;
    }
    if want_vulkan {
        rdil_core::log::warning("rdil", "--renderer vulkan: this app was built without the Vulkan renderer; using OpenGL");
    }
    let _ = Presenter::Egl;
    d.make_current(WinId::MAIN);
    let gl = d.context()?.load_gl();
    match gl {
        Ok(g) => rdil_render::gpu::gl::set_gl(g),
        Err(e) => {
            rdil_core::log::error("rdil", &format!("OpenGL: {e}"));
            return None;
        }
    }
    #[cfg(feature = "vulkan")]
    rdil_render::gpu::select(rdil_render::gpu::Api::OpenGl);
    if !rdil_render::gpu::init() {
        rdil_core::log::error("rdil", "rdil's renderer could not start; the window will be blank");
    }
    Some(false)
}

/// DIL's main and AppHost::enter: the platform up, then `main(app)`.
///
/// `init` is the app's `dil_init_modules` (D60), run once on the context before anything
/// is built.
pub fn start(info: &'static AppInfo, init: fn(&mut Cx), main: impl FnOnce(&mut Application) -> i32) -> ExitCode {
    let started = now();
    let opt = crate::options::parse();
    if opt.install_desktop || opt.uninstall_desktop {
        return ExitCode::from(crate::entry::run(info.id, opt.install_desktop));
    }
    crate::log::install(info.id, opt.log_file);
    // what keeps things on the app's behalf (rdil-secret) files them under its id
    rdil_sys::identity::set_app_id(info.id);

    let Some(fd) = sys::WakeFd::new() else {
        rdil_core::log::error("rdil", "cannot make an eventfd");
        return ExitCode::from(1);
    };
    sys::install_signals(&fd);
    let _ = WAKE.set(Arc::new(Wake { fd, woken: AtomicBool::new(false) }));

    let mut cx = Cx::new();
    // posted work from another thread wakes the loop
    rdil_core::PostHost::posted(&mut cx).set_wake(wake_loop);
    // the identity, before anything asks for a directory
    let files = crate::platform::files_dir(info.id);
    rdil_ui::screen::platform::set_files_dir(&mut cx, &files);
    rdil_ui::screen::platform::set_cache_dir(&mut cx, &crate::platform::cache_dir(info.id));
    rdil_ui::settings::open(&mut cx, format!("{files}/dil.settings"));
    load_assets();
    rdil_ui::pictures::set_asset_reader(Some(desktop::read_asset));
    rdil_ui::pictures::set_host_wake(Some(Arc::new(wake_loop)));
    let tags = languages();
    if !tags.is_empty() {
        rdil_text::i18n::system_languages_changed(&tags);
    }
    let requests: Requests = std::rc::Rc::default();
    crate::platform::install(&mut cx, &files, requests.clone());
    rdil_ui::screen::clipboard::HOST.set(|| Box::new(crate::clipboard::Clipboard::host()));
    init(&mut cx);

    // The session bus: the portals and, for an app that asks for it, one instance (a second
    // launch hands its arguments over and goes).
    let mut theme = None;
    if let Some(mut s) = crate::portal::Services::connect(info.id) {
        if info.single_instance && !s.acquire_single_instance(std::slice::from_ref(&opt.open_arg)) {
            return ExitCode::SUCCESS;
        }
        theme = Some(s.theme());
        s.desktop_id = info.desktop_id.to_string();
        crate::portal::install(s);
    }
    // the pickers answer false with no bus; the camera needs none
    rdil_ui::pick::HOST.set(|cx| Box::new(crate::portal::Picker { files: rdil_ui::screen::platform::files_dir(cx).to_string(), poster: Some(rdil_core::PostHost::posted(cx).poster()) }));

    // the window: the manifest's default size, or the remembered one
    let (rw, rh) = (rdil_ui::settings::get_int(&cx, GEO_W, 0), rdil_ui::settings::get_int(&cx, GEO_H, 0));
    let remembered = rw >= info.min_w && rh >= info.min_h;
    let spec = WindowSpec {
        title: info.name.to_string(),
        app_id: info.id.to_string(),
        width: if remembered { rw } else { info.default_w },
        height: if remembered { rh } else { info.default_h },
        min_w: info.min_w,
        min_h: info.min_h,
        maximised: rdil_ui::settings::get_bool(&cx, GEO_MAX, false),
        hidden: true, // until first_show()
    };
    let Some(mut d) = display::open(&spec, &opt.backend) else {
        let var = |v: &str| std::env::var(v).unwrap_or_default();
        rdil_core::log::error("rdil", &format!("no window could be opened: neither a Wayland nor an X11 display is usable (WAYLAND_DISPLAY={} DISPLAY={})", var("WAYLAND_DISPLAY"), var("DISPLAY")));
        return ExitCode::from(1);
    };
    crate::portal::with(|s| {
        s.parent = d.portal_parent();
        let setting = |s: &mut crate::portal::Services, key| s.read_setting("org.gnome.desktop.interface", key);
        if let Some(name) = setting(s, "cursor-theme").as_ref().and_then(|v| v.str()) {
            let size = setting(s, "cursor-size").and_then(|v| v.sint()).unwrap_or(0);
            d.set_cursor_theme(name, size as i32);
        }
    });
    let Some(vulkan) = start_renderer(d.as_mut(), opt.vulkan) else { return ExitCode::from(1) };
    let scale = d.window(WinId::MAIN).map_or(1.0, |w| w.scale);

    let mut desktop_layer = Desktop::default();
    if let Some(t) = theme {
        apply_theme(&mut desktop_layer, t);
    }
    desktop_layer.set_real_display((96.0 * scale + 0.5) as i32);
    crate::fonts::use_system_fonts(16.0 * desktop_layer.scale());
    rdil_render::font::set_default_scale(desktop_layer.scale());
    // the fonts the app bundled, before the first frame
    rdil_ui::fontelems::load_bundled_fonts(None);
    // the app's window for a tray icon: show, hide, shown, quit past close-hides
    rdil_ui::app_window::install(&mut cx, rdil_ui::app_window::Hooks { show: Some(app_window_show), hide: Some(app_window_hide), shown: Some(app_window_shown), quit: Some(quit) });

    // DIL_NO_FAST=1: every frame built in full
    if std::env::var_os("DIL_NO_FAST").is_some() || off("DIL_FAST") {
        cx.tree.set_fast_frames(false);
    }
    desktop::set_lifecycle(&mut cx, State::Active);

    let (popups, see_through) = (d.popups(), d.popups_see_through());
    let display: Shared = std::rc::Rc::new(RefCell::new(d));
    // Window elements -- and popups, where the display can place them -- are windows of
    // their own only when GL presents: with Vulkan presenting the main window they are
    // drawn over it, as on a phone (each would need a swapchain of its own; DIL's).
    let mut natives = Natives::default();
    if !vulkan {
        let work: crate::windows::WorkArea = {
            let display = display.clone();
            // asked from inside a frame, when nothing else holds the display
            std::rc::Rc::new(move |win, at| display.try_borrow_mut().ok()?.work_area(win, at))
        };
        natives.install(&mut cx, popups.then_some((work, see_through)));
        if popups {
            rdil_core::log::info("rdil", "popups in windows of their own");
        }
    }
    clipboard::set_display(Some(display.clone()));
    // Automatic drags go out through the display
    cx.tree.set_drag_out_host(Some(clipboard::drag_out));
    let l = AppLoop {
        info,
        opt,
        cx,
        screen: None,
        per_frame: None,
        dl: DrawList::new(),
        desktop: desktop_layer,
        display,
        vulkan,
        dirty: true,
        drag_at: None,
        term_asked: false,
        term_until: 0.0,
        screens_changed: true,
        next: false,
        at: NEVER,
        task_at: NEVER,
        hold_until: 0.0,
        retry: Default::default(),
        divisor: rdil_core::pacing::FrameDivisor::new(),
        refresh: 0.0,
        hz: 0.0,
        hz_asked: -1.0e9,
        prev_start: 0.0,
        in_run: false,
        pace_next: 0.0,
        waited: 0.0,
        divisor_on: !off("DIL_DIVISOR"),
        posted: false,
        fast_next: false,
        fast_fb: (0, 0),
        pacer: rdil_core::pacing::FramePacer::new(),
        damage: DamageTracker::default(),
        partial_ok: std::env::var_os("DIL_NO_PARTIAL").is_none() && !off("DIL_PARTIAL"),
        others_drew: false,
        started,
        first_frame: false,
        frames: 0,
        frames_shot: 0,
        factor_known: false,
        asked_factor: -1.0,
        seen_limits: ((0, 0), (0, 0)),
        seen_title: None,
        #[cfg(feature = "accessibility")]
        ax: crate::a11y::Ax::connect(info.name),
        ime_target: None,
        typing: WinId::MAIN,
        keep_awake: false,
        quit: false,
        exit_code: 0,
        requests,
        natives,
    };
    HOST.with(|h| *h.borrow_mut() = Some(Box::new(l)));

    let mut app = Application { _not_send: std::marker::PhantomData };
    let rc = main(&mut app);

    // teardown: the settings on disk; the renderer before the display it draws to
    with_host(|l| rdil_ui::settings::flush(&mut l.cx));
    clipboard::set_display(None);
    if let Some(l) = HOST.with(|h| h.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        if l.vulkan {
            rdil_render::gpu::shutdown();
        } else {
            l.d(|d| d.make_current(WinId::MAIN));
            rdil_render::gpu::shutdown();
        }
        rdil_render::gpu::lost();
        rdil_render::font::graphics_lost();
        drop(l);
    }
    ExitCode::from(rc.clamp(0, 255) as u8)
}
