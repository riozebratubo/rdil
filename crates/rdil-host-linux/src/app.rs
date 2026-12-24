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
    /// presents or binds that failed in a row (retry)
    fails: u32,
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
                self.d(|d| d.drag_accept(accept));
                self.dirty = true;
            }
            Event::DragLeave { .. } => {
                self.cx.tree.external_drag_leave();
                self.dirty = true;
            }
            Event::Drop { win, x, y, data } => {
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
        let ms_until = |until: f64| ((until - now()) * 1000.0).clamp(0.0, 3_600_000.0).ceil() as u32;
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
    /// (DIL's PresentRetry).
    fn retry(&mut self) {
        self.fails += 1;
        let wait = if self.fails <= 1 { 0.0 } else if self.fails <= 4 { 0.1 } else { 1.0 };
        self.damage.reset();
        self.at = self.at.min(now() + wait);
    }

    /// Nothing to draw into (hidden, or the compositor has not asked for a frame): what
    /// arrived off the frame thread still runs. The frame stays owed for its own reasons --
    /// dirty, next, at, fast_next -- and is drawn when the compositor asks: dropping them
    /// here and asking again when the callback came made every frame of a spinner a full
    /// one (fast=0 of 60 a second; DIL's, 2026-12-13).
    fn tasks_only(&mut self) {
        let t = now();
        self.posted = false;
        rdil_core::post::run_posted(&mut self.cx);
        rdil_core::frame::run_frame_tasks(&mut self.cx);
        // the live inspector's requests, in a debug build (rdil_ui::inspect)
        rdil_ui::inspect::frame(&mut self.cx, self.screen.as_deref_mut());
        rdil_core::timer::run_due_timers(&mut self.cx);
        // a task asking for the next frame is looked at again a refresh period later
        let wanted = self.cx.frame_wanted_in();
        self.task_at = wanted.map_or(NEVER, |ms| t + (ms / 1000.0).max(self.period()));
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
        let now_s = now();
        let cx_now = self.cx_now();
        let dt = self.pacer.step(cx_now, 0.0);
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
            self.other_windows(dt, bg, fast);
            if self.next {
                self.hold_until = now_s + self.period();
            }
            self.run_requests();
            return;
        }
        self.hold_until = 0.0;
        if !self.first_frame {
            self.first_show();
        }
        if self.vulkan {
            self.draw_vulkan(fw, fh, bg, shooting, losing);
        } else {
            self.draw_gl(fw, fh, bg, changed, all, shooting, losing);
        }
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

    #[allow(clippy::too_many_arguments)]
    fn draw_gl(&mut self, fw: i32, fh: i32, bg: u32, changed: ClipRect, all: bool, shooting: bool, losing: bool) {
        use rdil_render::gpu::gl;
        if !self.d(|d| d.make_current(WinId::MAIN)) {
            self.retry();
            return;
        }
        let age = if self.partial_ok && !std::mem::take(&mut self.others_drew) { self.d(|d| d.buffer_age(WinId::MAIN)) } else { 0 };
        let (need, all) = if all { (ClipRect::default(), true) } else { self.damage.for_age(age) };
        let (r, g, b) = ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0);
        if all {
            gl::gl_begin(fw, fh, r, g, b, 1.0);
        } else {
            self.d(|d| d.set_damage(WinId::MAIN, need));
            let x = need.x0.floor() as i32;
            let (y, w, h) = (fh - need.y1.ceil() as i32, need.x1.ceil() as i32 - x, need.y1.ceil() as i32 - need.y0.floor() as i32);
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
        if losing || !self.d(|d| d.swap(WinId::MAIN, (!all).then_some(changed))) {
            self.lost_context();
        } else {
            self.fails = 0;
        }
    }

    /// The window is shown by the first frame it draws: the app's main function has run by
    /// then, and said where (start_on_screen) and whether (a tray app that starts hidden).
    fn first_show(&mut self) {
        if let Some(s) = crate::platform::start_screen() {
            self.d(|d| d.place(s.x + s.w / 4, s.y + s.h / 4));
        }
        if self.opt.hidden || rdil_ui::app_window::start_hidden(&self.cx) {
            SHOWN.set(Shown { shown: false, ..SHOWN.get() });
        } else {
            self.d(|d| d.show(WinId::MAIN));
        }
    }

    fn draw_vulkan(&mut self, fw: i32, fh: i32, bg: u32, shooting: bool, losing: bool) {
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
                return;
            }
            if losing {
                vk::simulate_loss();
            }
            if !vk::frame_begin(fw, fh, r, g, b, 1.0) {
                self.retry();
                return;
            }
            vk::render(&self.dl, fw, fh);
            if shooting {
                self.shoot(|| vk::frame_read_rgb(fh, 0, 0, fw, fh), fw, fh);
            }
            self.d(|d| d.begin_present(WinId::MAIN));
            if vk::frame_end() {
                self.fails = 0;
            } else {
                self.retry();
            }
        }
        #[cfg(not(feature = "vulkan"))]
        let _ = (fw, fh, bg, shooting, losing);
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
        if sys::quit_signalled() || QUIT.load(Ordering::Acquire) {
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
        }
        !self.quit
    }
}

/// A debug switch set to 0 in the environment: DIL_PARTIAL=0, DIL_FAST=0 -- the names every
/// DIL host reads (dil_host_loop.h's Switches); DIL_NO_PARTIAL and DIL_NO_FAST still work.
fn off(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v.to_string_lossy().starts_with('0'))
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
        screens_changed: true,
        next: false,
        at: NEVER,
        task_at: NEVER,
        hold_until: 0.0,
        fails: 0,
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
