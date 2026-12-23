//! The Windows host (DIL's dil_app_win32.cpp): `start` -> a resizable, per-monitor DPI
//! aware window -> Direct3D 11 (or OpenGL) -> the screen.
//!
//! The same model as DIL's: it draws only when something asks. A frame is due when a
//! message changed something (input, a size, a focus change, the system theme), when work
//! finished on another thread woke the loop, or when the last frame asked for one (`next`,
//! or a time `at`); otherwise the loop sleeps in MsgWaitForMultipleObjectsEx and the
//! process does nothing at all.
//!
//! **The host's state is borrowed per message** (DECISIONS D68). It lives in a
//! thread-local; each window message borrows it, decides, and lets go before
//! DefWindowProc runs, so the modal size and move loops can draw. A message that arrives
//! while it is borrowed -- sent by the host's own Win32 call in the middle of a frame -- is
//! queued and handled when the borrow ends (D13's re-entry rule); what it must answer at
//! once (WM_GETMINMAXINFO) is answered from a copy kept outside the borrow.

use crate::windows::DISMISS_POPUPS_MSG;
use crate::desktop::{self, Desktop};
use crate::options::Options;
use crate::surface::{Api, Surface, SurfaceOptions};
use crate::win32::{self, Chars, Cursors, Ime, KeyOptions, MouseState, PointerInput, SystemTheme, Touches};
use rdil_core::pacing::{FrameSchedule, NEVER};
use rdil_render::draw::{DamageTracker, DrawList, FrameDamage};
use rdil_sys::win::{self as w, Hwnd, Msg, Reply};
use rdil_ui::hostloop::{FrameLog, PaceTrace, Paced, Switches, Why};
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect};
use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a Windows app is, from its WindowsManifest.json (DIL's generated dil_windows_app.h).
#[derive(Clone, Copy, Debug)]
pub struct AppInfo {
    pub name: &'static str,
    pub id: &'static str,
    pub publisher: &'static str,
    pub version: &'static str,
    pub version_code: i32,
    pub single_instance: bool,
    /// dp of 1/96 in
    pub min_w: i32,
    pub min_h: i32,
    pub default_w: i32,
    pub default_h: i32,
    /// (".epub", "EPUB book", "application/epub+zip")
    pub associations: &'static [(&'static str, &'static str, &'static str)],
    /// KEY_DEBOUNCE's interval in ms (`[package.metadata.rdil] key_debounce_ms`, 40 by
    /// default); read only with the `key_debounce` feature
    pub key_debounce_ms: u32,
}

impl AppInfo {
    /// What a build with no manifest is: named after nothing.
    pub const DEFAULT: AppInfo = AppInfo { name: "rdil", id: "rdil", publisher: "", version: "0.0.0", version_code: 0, single_instance: false, min_w: 320, min_h: 400, default_w: 1024, default_h: 720, associations: &[], key_debounce_ms: 40 };
}

const CLAMP_SIZE_MSG: u32 = w::WM_APP + 0x41;
/// The client area sized to the root item's written width and height, outside the frame
/// that saw them.
const FIT_ROOT_MSG: u32 = w::WM_APP + 0x42;
const MODAL_FRAME_TIMER: usize = 0xD11F;

// The settings keys of the window's remembered geometry; the store is the one
// `persist property` uses.
const GEO_X: &str = "dil.window.x";
const GEO_Y: &str = "dil.window.y";
const GEO_W: &str = "dil.window.w";
const GEO_H: &str = "dil.window.h";
const GEO_MAX: &str = "dil.window.max";

/// The screen, whatever its type (rdil-ui's, which the preview's world uses too).
pub(crate) use rdil_ui::registry::AnyComponent as AnyScreen;

/// What the runtime asked of the host from inside a frame (the PlatformHost's calls),
/// done once the frame is over.
#[derive(Clone, Debug)]
pub(crate) enum Request {
    FullScreen(bool),
    KeepAwake(bool),
    /// the window with this root (None: the main one) to the screen of that index
    MoveToScreen(Option<ItemId>, usize),
}

/// The loop's state (DIL's AppLoop).
pub(crate) struct AppLoop {
    pub(crate) info: &'static AppInfo,
    pub(crate) opt: Options,
    pub(crate) cx: Cx,
    screen: Option<Box<dyn AnyScreen>>,
    per_frame: Option<Box<dyn FnMut(&mut Cx)>>,
    pub(crate) dl: DrawList,
    pub(crate) desktop: Desktop,
    pub(crate) hwnd: Hwnd,
    surface: Option<Surface>,
    fb_w: i32,
    fb_h: i32,
    dpi: i32,

    /// dirty / next / at / hold_until / fast_next, as every host's (rdil-core's
    /// FrameSchedule). Its times are seconds on the Cx's clock (cx_now(), what the frames'
    /// `now` is) -- not now_seconds() (QPC since boot): read against that, a Timer's
    /// deadline was always past and the loop built ~30,000 frames a second until it fired
    /// (2026-12-13). A frame that changed nothing is not presented, and presenting is what
    /// held the loop to the display: a skipped frame that wants the next is held a refresh
    /// period, by the clock -- this host is told of no vsync.
    pub(crate) sched: FrameSchedule,
    /// the monitors changed (or were never read): the screens list is read again
    pub(crate) displays_changed: bool,
    /// the wake was a posted task's
    posted: bool,
    /// presents that failed, or showed nothing, in a row: how long the next try waits. A
    /// present that failed for a reason the next frame did not mend was tried again at
    /// once, for as long as it failed.
    retry: rdil_core::pacing::PresentRetry,
    /// The frame log and the debug switches, as every host's (rdil-ui's hostloop). The
    /// switches are environment variables here, DIL_<NAME> for the switch <name> --
    /// DIL_FRAMES=1, DIL_FORCE=2, DIL_PACE=1, DIL_PARTIAL=0, DIL_FAST=0, DIL_DIVISOR=0,
    /// DIL_CACHE=0, DIL_DYNCACHE=0, DIL_LAYOUT=0, DIL_FLICK=1, DIL_THEME=dark, DIL_MEM=1 --
    /// read once, as the loop starts (switch_from_env; the names they had before this
    /// host shared them still work).
    frame_log: FrameLog,
    switches: Switches,
    pacer: rdil_core::pacing::FramePacer,
    /// Frames that cannot keep up with the display are shown for two refreshes each (or
    /// three, or four), evenly, and the animations stepped by as much (rdil-core's
    /// FrameDivisor): the presents take the divisor as their sync interval, and the pacer
    /// snaps the steps to as many periods (its period stays the display's own).
    /// The `divisor` switch off (DIL_DIVISOR=0): every refresh whatever the frames cost.
    divisor: rdil_core::pacing::FrameDivisor,
    /// the display's own period, last read
    refresh: f64,
    /// when the frame before this one began (the Cx's clock)
    prev_start: f64,
    /// this frame follows another closely: one of a run (an animation, a drag)
    in_run: bool,
    /// DIL_FRAME_COST_MS=<ms>: every frame takes this much longer (a busy loop), to see
    /// how a slow app is paced without having one (tests); seconds
    test_cost: f64,
    /// the `pace` switch (DIL_PACE=1): a line a frame (trace_frame)
    pace_trace: PaceTrace,
    /// the loop waited for the display before this frame
    waited: bool,
    /// what changed from one frame to the next; only that is drawn unless the `partial`
    /// switch is off (DIL_PARTIAL=0: whole frames)
    damage: DamageTracker,
    in_frame: bool,
    /// inside the border-drag modal loop
    sizing: bool,
    /// inside another loop not ours: the system menu's, OLE's drag
    menu_loop: bool,
    /// Waiting for the display before a frame (Surface::frame_handle): since when (the
    /// Cx's clock), 0 for not; and not again before this time, once a wait ran out (a
    /// window the display takes no frames from: covered, the screen locked).
    frame_wait_since: f64,
    frame_wait_off: f64,

    started: f64,
    first_shown: bool,
    /// the "first frame drawn" line was logged
    first_logged: bool,
    frames_shot: i32,
    /// The root item's own width and height, when written one: the client area follows
    /// (ApplicationWindow). Sized only when the written value changes.
    root_w: i32,
    root_h: i32,
    fit_w: i32,
    fit_h: i32,
    fit_pending: bool,

    mouse: PointerInput,
    mouse_state: MouseState,
    tracking: bool,
    touches: Touches,
    chars: Chars,
    ime: Ime,
    cursors: Cursors,

    full: bool,
    placement: w::Placement,
    style_before: u32,
    theme: SystemTheme,
    keep_awake: bool,
    pub(crate) quit: bool,
    exit_code: i32,

    frames: i32,
    dt: f32,
    now: f64,
    factor_known: bool,
    asked_factor: f32,
    seen_limits: [i32; 4],
    seen_title: Option<String>,
    pub(crate) requests: std::rc::Rc<RefCell<Vec<Request>>>,
    /// the pickers' answers, handed to the runtime after the frame
    picks: crate::pick::Answers,
    /// Window elements and popups in windows of their own
    pub(crate) natives: crate::windows::Natives,
}

thread_local! {
    static HOST: RefCell<Option<Box<AppLoop>>> = const { RefCell::new(None) };
    /// Messages that came while the host was borrowed: (window, message, wParam, lParam),
    /// none of them carrying a pointer.
    static QUEUED: RefCell<Vec<(Hwnd, u32, usize, isize)>> = const { RefCell::new(Vec::new()) };
    /// What WM_GETMINMAXINFO answers from while the host is borrowed: the track sizes in
    /// px, outer.
    static LIMITS: Cell<Option<(w::Point, w::Point)>> = const { Cell::new(None) };
    /// Application::quit() or a tray's quit: the WM_CLOSE that follows ends the app even
    /// when closing only hides the window.
    static REALLY_QUIT: Cell<bool> = const { Cell::new(false) };
    /// the app's own window: the one LIMITS are of
    static MAIN_HWND: Cell<Hwnd> = const { Cell::new(Hwnd::NULL) };
}

/// The wake: set by a post from any thread.
struct Wake {
    event: w::Event,
    woken: AtomicBool,
}

static WAKE: std::sync::OnceLock<Arc<Wake>> = std::sync::OnceLock::new();

fn wake_loop() {
    if let Some(wk) = WAKE.get() {
        wk.woken.store(true, Ordering::Release);
        wk.event.set();
    }
}

fn take_woken() -> bool {
    WAKE.get().is_some_and(|wk| wk.woken.swap(false, Ordering::AcqRel))
}

/// Runs `f` on the host, if it is up and not borrowed; then whatever was queued meanwhile.
pub(crate) fn with_host<R>(f: impl FnOnce(&mut AppLoop) -> R) -> Option<R> {
    let r = HOST.with(|h| {
        let mut g = h.try_borrow_mut().ok()?;
        let l = g.as_mut()?;
        Some(f(l))
    });
    if r.is_some() {
        drain_queued();
    }
    r
}

fn drain_queued() {
    loop {
        let batch = QUEUED.with(|q| std::mem::take(&mut *q.borrow_mut()));
        if batch.is_empty() {
            return;
        }
        for (h, msg, wp, lp) in batch {
            let handled = HOST.with(|hh| {
                let Ok(mut g) = hh.try_borrow_mut() else { return None };
                g.as_mut().map(|l| if h == l.hwnd || h.is_null() { l.on_message(h, msg, wp, lp, None) } else { l.native_message(h, msg, wp, lp, None) })
            });
            if let Some(Reply::Default) = handled {
                w::default_proc_value(h, msg, wp, lp);
            }
        }
    }
}

/// A debug switch's value from the environment: DIL_<NAME> for the switch <name>, or the
/// name it had before this host shared them (one that turned something off reads as "0").
fn switch_from_env(name: &str) -> String {
    let var = |n: &str| std::env::var(n).ok();
    let set = |n: &str, as_: &str| std::env::var_os(n).map(|_| as_.to_string());
    let v = var(&format!("DIL_{}", name.to_ascii_uppercase())).or_else(|| match name {
        "force" => var("DIL_FORCE_BUILD"),
        "pace" => set("DIL_TRACE_PACE", "1"),
        "partial" => set("DIL_NO_PARTIAL", "0"),
        "fast" => set("DIL_NO_FAST", "0"),
        "divisor" => set("DIL_NO_DIVISOR", "0"),
        _ => None,
    });
    match v {
        // (DIL_FRAMES set to nothing at all was "on" before: it still is)
        Some(v) if v.is_empty() && name == "frames" => "1".into(),
        Some(v) => v,
        None => String::new(),
    }
}

fn now_seconds() -> f64 {
    w::now_seconds()
}

thread_local! {
    static START: Cell<f64> = const { Cell::new(0.0) };
    static TRACE_START: bool = std::env::var_os("DIL_TRACE_START").is_some() || std::env::var_os("RDIL_TRACE_START").is_some();
}

/// DIL_TRACE_START: a line at each step of the start, with the ms since the process began.
pub(crate) fn start_mark(what: &str) {
    if TRACE_START.with(|t| *t) {
        let ms = (now_seconds() - START.with(Cell::get)) * 1000.0;
        rdil_core::log::info("rdilstart", &format!("{:>8} ms  {what}", rdil_core::text::fixed(ms, 1)));
    }
}

/// An Automatic drag leaving the app, run here and not in the frame that asked for it:
/// OLE's loop is modal, takes the pointer (the release never reaches us, so what the app
/// held ends as a cancel), and calls our drop targets back -- so it runs with the host not
/// borrowed, and frames go on by the timer, as in a border drag.
fn run_drag_out(h: Hwnd) -> Reply {
    let out = with_host(|l| {
        let t = now_seconds();
        l.cx.tree.use_session(rdil_ui::SessionId::MAIN);
        if l.mouse_state.held != 0 {
            l.cx.tree.cancel_input(t);
            l.mouse_state.held = 0;
        }
        l.mouse.changes.clear();
        l.mouse.left_down = false;
        l.natives.release_pointers(&mut l.cx);
        l.menu_loop = true; // (the timer's handler keeps it while this is set)
        crate::windows::modal_frames_start(h, MODAL_FRAME_TIMER);
        (crate::drop::take_modal(), crate::drop::take_waiting())
    });
    let (modal, out) = out.unwrap_or((None, None));
    // an app's own drag first (run_modal_drag), then the runtime's, if one waits too
    if let Some(run) = modal {
        run();
    }
    let effect = out.as_ref().map_or(0, crate::drop::run);
    with_host(|l| {
        crate::windows::modal_frames_stop(h, MODAL_FRAME_TIMER);
        l.menu_loop = false;
        if out.is_some() {
            l.cx.tree.drag_out_ended_action(effect as i32);
        }
        l.sched.dirty = true;
    });
    Reply::Value(0)
}

/// The main window's procedure.
fn wnd_proc(m: &mut Msg) -> Reply {
    // the shell made this window's taskbar button (again): a progress bar on it is put back
    if crate::taskbar::button_message(m.hwnd(), m.msg()) {
        return Reply::Value(0);
    }
    if m.msg() == crate::drop::drag_out_message() {
        return run_drag_out(m.hwnd());
    }
    // UI Automation: Narrator, Inspect and the like ask the window for its tree (answered
    // from the providers' snapshot, the host busy or not)
    #[cfg(feature = "accessibility")]
    if m.msg() == w::WM_GETOBJECT
        && let Some(r) = crate::uia::on_getobject(m.hwnd(), m.wp(), m.lp())
    {
        return Reply::Value(r);
    }
    let r = HOST.with(|h| match h.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(l) => {
                let (h, msg, wp, lp) = (m.hwnd(), m.msg(), m.wp(), m.lp());
                Some(l.on_message(h, msg, wp, lp, Some(m)))
            }
            None => Some(Reply::Default),
        },
        Err(_) => None,
    });
    match r {
        Some(reply) => {
            drain_queued();
            reply
        }
        None => reentrant(m),
    }
}

/// A window of its own's procedure (a Window element's, a popup's).
fn native_proc(m: &mut Msg) -> Reply {
    if crate::taskbar::button_message(m.hwnd(), m.msg()) {
        return Reply::Value(0);
    }
    #[cfg(feature = "accessibility")]
    if m.msg() == w::WM_GETOBJECT
        && let Some(r) = crate::uia::on_getobject(m.hwnd(), m.wp(), m.lp())
    {
        return Reply::Value(r);
    }
    let r = HOST.with(|h| match h.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(l) => {
                let (h, msg, wp, lp) = (m.hwnd(), m.msg(), m.wp(), m.lp());
                Some(l.native_message(h, msg, wp, lp, Some(m)))
            }
            None => Some(Reply::Default),
        },
        Err(_) => None,
    });
    match r {
        Some(reply) => {
            drain_queued();
            reply
        }
        None => reentrant(m),
    }
}

/// A message that came while the host was borrowed.
fn reentrant(m: &mut Msg) -> Reply {
    match m.msg() {
        w::WM_GETMINMAXINFO => {
            // another window's limits are its own (a Window's, as it is made): the system's
            if m.hwnd() != MAIN_HWND.with(Cell::get) {
                return Reply::Default;
            }
            if let (Some((min, max)), Some(mm)) = (LIMITS.with(Cell::get), m.min_max()) {
                mm.min_track = min;
                if max.x > 0 {
                    mm.max_track.x = max.x;
                }
                if max.y > 0 {
                    mm.max_track.y = max.y;
                }
            }
            Reply::Value(0)
        }
        w::WM_DPICHANGED => {
            if let Some(r) = m.dpi_rect() {
                w::set_window_pos(m.hwnd(), 0, r.left, r.top, r.width(), r.height(), w::SWP_NOZORDER | w::SWP_NOACTIVATE);
            }
            // The message itself, less its rectangle (used just above): its wParam is the
            // new DPI, which the window's handler keeps. This comes while the host is busy
            // whenever the host itself moves a window to a monitor of another scale -- the
            // usual way -- and queued as a bare "look again" it told a window of its own
            // nothing: that one went on drawing at the old scale.
            QUEUED.with(|q| q.borrow_mut().push((m.hwnd(), w::WM_DPICHANGED, m.wp(), 0)));
            Reply::Value(0)
        }
        w::WM_SIZE | w::WM_MOVE | w::WM_ACTIVATE | w::WM_ACTIVATEAPP | w::WM_KILLFOCUS | w::WM_SETFOCUS | w::WM_DISPLAYCHANGE | w::WM_TIMECHANGE | w::WM_THEMECHANGED | w::WM_DWMCOLORIZATIONCOLORCHANGED | w::WM_EXITSIZEMOVE | w::WM_MOUSELEAVE | CLAMP_SIZE_MSG | FIT_ROOT_MSG | DISMISS_POPUPS_MSG => {
            QUEUED.with(|q| q.borrow_mut().push((m.hwnd(), m.msg(), m.wp(), m.lp())));
            if m.msg() == w::WM_ACTIVATE { Reply::Default } else { Reply::Value(0) }
        }
        w::WM_SETTINGCHANGE => {
            QUEUED.with(|q| q.borrow_mut().push((m.hwnd(), m.msg(), m.wp(), 0)));
            Reply::Value(0)
        }
        w::WM_ERASEBKGND => Reply::Value(1),
        w::WM_PAINT => {
            m.validate_paint();
            // (validated here; the handler, with no message to read, marks the window to
            // be drawn again -- a window of its own made nothing of a bare WM_NULL)
            QUEUED.with(|q| q.borrow_mut().push((m.hwnd(), w::WM_PAINT, 0, 0)));
            Reply::Value(0)
        }
        _ => Reply::Default,
    }
}

impl AppLoop {
    /// A window of its own's message.
    fn native_message(&mut self, h: Hwnd, msg: u32, wp: usize, lp: isize, m: Option<&mut Msg>) -> Reply {
        let Some(k) = self.natives.find(h) else { return Reply::Default };
        let (scale, dpi) = (self.desktop.scale(), self.dpi);
        let mut dirty = false;
        let mut sizing: Option<bool> = None;
        // what is open over the app closes when a window is moved or pressed outside its
        // client area, as a native menu does
        if matches!(msg, w::WM_ENTERSIZEMOVE | w::WM_NCLBUTTONDOWN | w::WM_NCRBUTTONDOWN)
            && let Some(sc) = self.screen.as_deref_mut()
        {
            self.natives.dismiss_popups(&mut self.cx, sc);
        }
        let r = self.natives.on_message(&mut self.cx, k, h, msg, wp, lp, m, scale, dpi, &mut self.cursors, &mut dirty, &mut sizing);
        if dirty {
            self.sched.dirty = true;
        }
        // a Window's border dragged (Windows' modal loop runs, not ours): a resize drawn
        // at once with the frames it takes to settle, otherwise a frame when one is due
        match sizing {
            Some(true) if !self.in_frame => {
                self.after_messages();
                self.sched.dirty = true;
                self.draw_frame();
                let mut extra = 0;
                while self.sched.next && extra < 3 {
                    self.draw_frame();
                    extra += 1;
                }
            }
            Some(false) => self.modal_tick(),
            _ => {}
        }
        r
    }

    /// Every window of its own, each in a frame of its own after the main one. `pace`,
    /// when not 0: the main window presented nothing this frame, so the first of them that
    /// presents waits for the display in its place, shown for that many refreshes
    /// (Natives::draw). True when one did.
    fn other_windows(&mut self, now: f64, fast: bool, pace: u32) -> bool {
        if fast {
            return false;
        }
        let reqs_or_wins = self.natives.any() || !self.natives.shared.borrow().reqs_empty();
        if !reqs_or_wins {
            return false;
        }
        let (Some(screen), Some(main)) = (self.screen.as_deref_mut(), self.surface.as_ref()) else { return false };
        self.natives.take_requests(&mut self.cx, &mut self.cursors);
        let bg = rdil_ui::screen::window_look(&self.cx).window;
        let next = self.natives.draw(&mut self.cx, screen, self.hwnd, main, self.desktop.scale(), self.dpi, now, self.dt, bg, &mut self.cursors, pace);
        if next {
            self.sched.next = true;
            // what moves in it is drawn by full frames (DIL's draw_windows): a fast frame
            // draws no other window, so a menu growing in its own window while its opener's
            // ripple ran fast was drawn only when a fast frame happened to be refused --
            // a few uneven steps of its show/hide (2026-12-13)
            self.sched.fast_next = false;
        }
        // a new window held back (hold_first_show): looked at again when its hold ends
        if let Some(t) = self.natives.held_at.take() {
            self.sched.at = self.sched.at.min(t);
        }
        self.natives.paced
    }

    fn screen_root(&self) -> Option<ItemId> {
        self.screen.as_ref().map(|s| s.root())
    }

    // ---- geometry (decision 17) ----

    pub(crate) fn save_geometry(&mut self) {
        // a window never shown has no place to remember
        let h = self.hwnd;
        if h.is_null() || self.full || w::is_iconic(h) || !w::is_visible(h) {
            return;
        }
        let Some(p) = w::placement(h) else { return };
        // rcNormalPosition is the restored rectangle even while maximised, but in
        // workspace coordinates; a window in its normal state simply says where it is
        let mut r = p.normal;
        if p.show_cmd == w::SW_SHOWNORMAL as u32 {
            if let Some(wr) = w::window_rect(h) {
                r = wr;
            }
        } else if let Some(m) = w::monitor_of_window(h) {
            let (dx, dy) = (m.work.left - m.rect.left, m.work.top - m.rect.top);
            r = w::Rect { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
        }
        let cx = &mut self.cx;
        rdil_ui::settings::set_autoflush(cx, false);
        rdil_ui::settings::set_int(cx, GEO_X, r.left);
        rdil_ui::settings::set_int(cx, GEO_Y, r.top);
        rdil_ui::settings::set_int(cx, GEO_W, r.width());
        rdil_ui::settings::set_int(cx, GEO_H, r.height());
        rdil_ui::settings::set_bool(cx, GEO_MAX, p.show_cmd == w::SW_SHOWMAXIMIZED as u32);
        rdil_ui::settings::flush(cx);
        rdil_ui::settings::set_autoflush(cx, true);
    }

    /// The remembered rectangle, if there is one and it is still on a monitor.
    fn restore_geometry(&self) -> Option<(w::Rect, bool)> {
        let cx = &self.cx;
        let (gw, gh) = (rdil_ui::settings::get_int(cx, GEO_W, 0), rdil_ui::settings::get_int(cx, GEO_H, 0));
        if gw <= 0 || gh <= 0 {
            return None;
        }
        let (x, y) = (rdil_ui::settings::get_int(cx, GEO_X, 0), rdil_ui::settings::get_int(cx, GEO_Y, 0));
        let maximised = rdil_ui::settings::get_bool(cx, GEO_MAX, false);
        // at least a title-bar's worth of the top edge must be on a monitor
        let probe = w::Rect { left: x, top: y, right: x + gw, bottom: y + 48 };
        let mon = w::monitor_of_rect(probe)?;
        let wa = mon.work;
        let ow = gw.min(wa.width());
        let oh = gh.min(wa.height());
        let mut l = x.max(wa.left);
        let mut t = y.max(wa.top);
        if l + ow > wa.right {
            l = wa.right - ow;
        }
        if t + oh > wa.bottom {
            t = wa.bottom - oh;
        }
        Some((w::Rect { left: l, top: t, right: l + ow, bottom: t + oh }, maximised))
    }

    // ---- system theme, keep-awake, full screen ----

    fn read_theme(&mut self, force: bool) {
        let now = win32::read_system_theme();
        if !force && now == self.theme {
            return;
        }
        self.theme = now;
        rdil_core::log::info("rdilapp", &format!("system theme: {}, text {}, accent #{:06x}", if now.dark { "dark" } else { "light" }, rdil_core::text::fixed(f64::from(now.text_scale), 2), now.accent & 0xFF_FFFF));
        self.desktop.dark = now.dark;
        self.desktop.font_scale = now.text_scale;
        self.desktop.accent = now.accent;
        self.desktop.accent_palette = now.accent_palette;
        w::set_title_bar_dark(self.hwnd, now.dark);
        self.sched.dirty = true;
    }

    fn apply_execution_state(&self) {
        // held only while asked for and in the foreground: a backgrounded app cannot keep
        // the display awake
        let hold = self.keep_awake && rdil_ui::screen::app::state(&self.cx) == rdil_ui::screen::app::State::Active;
        w::keep_awake(hold);
    }

    fn set_full_screen(&mut self, on: bool) {
        let h = self.hwnd;
        if h.is_null() || on == self.full {
            return;
        }
        if on {
            if let Some(p) = w::placement(h) {
                self.placement = p;
            }
            self.style_before = w::style(h);
            if let Some(m) = w::monitor_of_window(h) {
                w::set_style(h, self.style_before & !w::WS_OVERLAPPEDWINDOW);
                let r = m.rect;
                w::set_window_pos(h, w::HWND_TOP, r.left, r.top, r.width(), r.height(), w::SWP_NOOWNERZORDER | w::SWP_FRAMECHANGED);
            }
        } else {
            w::set_style(h, self.style_before);
            w::set_placement(h, &self.placement);
            w::set_window_pos(h, 0, 0, 0, 0, 0, w::SWP_NOMOVE | w::SWP_NOSIZE | w::SWP_NOZORDER | w::SWP_NOOWNERZORDER | w::SWP_FRAMECHANGED);
        }
        self.full = on;
        self.sched.dirty = true;
    }

    /// What the runtime asked of the host meanwhile.
    fn run_requests(&mut self) {
        let answers = std::mem::take(&mut *self.picks.borrow_mut());
        for (ticket, r) in answers {
            rdil_ui::pick::answer(&mut self.cx, ticket, r);
            self.sched.next = true;
        }
        let reqs = std::mem::take(&mut *self.requests.borrow_mut());
        for r in reqs {
            match r {
                Request::FullScreen(on) => self.set_full_screen(on),
                Request::KeepAwake(on) => {
                    self.keep_awake = on;
                    self.apply_execution_state();
                }
                Request::MoveToScreen(root, i) => {
                    let h = match root {
                        Some(r) if Some(r) != self.screen_root() => self.natives.hwnd_of_root(&self.cx, r),
                        _ => self.hwnd,
                    };
                    if !h.is_null() {
                        crate::screens::move_window(h, i);
                        self.sched.dirty = true;
                    }
                }
            }
        }
    }

    /// The min/max track sizes WM_GETMINMAXINFO answers, kept outside the borrow too.
    fn limits(&self) -> (w::Point, w::Point) {
        let s = self.dpi as f32 / 96.0;
        let ui = s * self.desktop.factor;
        let mw = rdil_ui::window::state(&self.cx, rdil_ui::window::WindowId::MAIN).cloned().unwrap_or_default();
        let min_w = (self.info.min_w as f32 * s).max(mw.min_width as f32 * ui);
        let min_h = (self.info.min_h as f32 * s).max(mw.min_height as f32 * ui);
        let (style, ex) = (w::style(self.hwnd), w::ex_style(self.hwnd));
        let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: (min_w + 0.5) as i32, bottom: (min_h + 0.5) as i32 }, style, ex);
        let min = w::Point { x: r.width(), y: r.height() };
        let mut max = w::Point { x: 0, y: 0 };
        if mw.max_width > 0 || mw.max_height > 0 {
            let m = w::adjust_rect(w::Rect { left: 0, top: 0, right: (mw.max_width as f32 * ui + 0.5) as i32, bottom: (mw.max_height as f32 * ui + 0.5) as i32 }, style, ex);
            if mw.max_width > 0 {
                max.x = m.width().max(min.x);
            }
            if mw.max_height > 0 {
                max.y = m.height().max(min.y);
            }
        }
        (min, max)
    }

    // ---- the window procedure ----

    /// One message. `m` is the message itself when it came now (its pointers readable),
    /// None when it was queued.
    fn on_message(&mut self, h: Hwnd, msg: u32, wp: usize, lp: isize, m: Option<&mut Msg>) -> Reply {
        let t = self.cx_now();
        // what the main window feeds is the screen's own session's
        self.cx.tree.use_session(rdil_ui::SessionId::MAIN);
        // what is open over the app in windows of its own closes when the app loses the
        // foreground, when its window is moved, and on a press outside its client area.
        // A bar's menus are up while the app is not active anyway (the bar never takes the
        // foreground): its losing it is no reason to close them -- a bar's menu opened as
        // the app's own window closed, the app lost the foreground, and the new menu went
        // with it (DIL's fix, 2026-12-14). A press elsewhere still closes them (popup_mouse).
        let lost = msg == w::WM_ACTIVATEAPP && wp == 0 && !self.natives.only_bar_popups(&self.cx);
        if (lost || matches!(msg, w::WM_ENTERSIZEMOVE | w::WM_NCLBUTTONDOWN | w::WM_NCRBUTTONDOWN | w::WM_MOVE | DISMISS_POPUPS_MSG))
            && let Some(sc) = self.screen.as_deref_mut()
        {
            self.natives.dismiss_popups(&mut self.cx, sc);
        }
        if let Some(m) = m.as_deref()
            && win32::pointer_message(m, &mut self.mouse)
        {
            self.sched.dirty = true;
            // enter/leave for hover: ask Windows to tell us when the pointer goes
            if msg == w::WM_MOUSEMOVE && !self.tracking {
                self.tracking = w::track_leave(h);
            }
            return Reply::Value(0);
        }
        if self.opt.log_input && ((0x0240..=0x0250).contains(&msg) || msg == w::WM_TOUCH || msg == w::WM_GESTURE) {
            rdil_core::log::info("rdilapp", &format!("message 0x{msg:04x}"));
        }
        if let Some(m) = m.as_deref()
            && win32::touch_message(m, t, &mut self.touches, &mut self.cx.tree, self.opt.log_input)
        {
            self.sched.dirty = true;
            return Reply::Value(0);
        }
        // the input method: an editor's preedit and result, inline
        if let Some(m) = m.as_deref() {
            if let Some(r) = self.ime.message(m, &mut self.cx.tree) {
                self.sched.dirty = true;
                return Reply::Value(r);
            }
            if msg == w::WM_IME_SETCONTEXT {
                return Reply::DefaultWithLp(lp & !w::ISC_SHOWUICOMPOSITIONWINDOW);
            }
        }

        match msg {
            w::WM_SETCURSOR => {
                if self.cursors.message(h, lp) {
                    return Reply::Value(1);
                }
            }
            w::WM_MOUSELEAVE => {
                self.tracking = false;
                if self.mouse_state.hovering {
                    self.cx.tree.leave(t);
                    self.mouse_state.hovering = false;
                }
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_XBUTTONDOWN | w::WM_XBUTTONUP => {
                if let Some(m) = m.as_deref()
                    && win32::back_button_message(m, &mut self.cx.tree)
                {
                    if self.opt.log_input {
                        rdil_core::log::info("rdilapp", &format!("mouse X1 {} -> Key_Back", if msg == w::WM_XBUTTONDOWN { "down" } else { "up" }));
                    }
                    self.sched.dirty = true;
                    return Reply::Value(1);
                }
            }
            w::WM_SIZE => {
                if wp != w::SIZE_MINIMIZED {
                    self.fb_w = (lp & 0xFFFF) as i32;
                    self.fb_h = ((lp >> 16) & 0xFFFF) as i32;
                    if let Some(s) = self.surface.as_mut() {
                        s.resize(self.fb_w, self.fb_h);
                    }
                }
                win32::size_lifecycle(&mut self.cx, h, wp);
                self.apply_execution_state();
                self.sched.dirty = true;
                // inside the border-drag modal loop nothing else runs: draw now, with the
                // frames a resize takes to settle
                if self.sizing && wp != w::SIZE_MINIMIZED && !self.in_frame {
                    self.draw_frame();
                    let mut extra = 0;
                    while self.sched.next && extra < 3 {
                        self.draw_frame();
                        extra += 1;
                    }
                }
                return Reply::Value(0);
            }
            w::WM_ENTERSIZEMOVE => {
                self.sizing = true;
                // the modal loop runs instead of ours: a timer it dispatches keeps the
                // frames going
                crate::windows::modal_frames_start(h, MODAL_FRAME_TIMER);
                return Reply::Value(0);
            }
            w::WM_EXITSIZEMOVE => {
                crate::windows::modal_frames_stop(h, MODAL_FRAME_TIMER);
                self.sizing = false;
                self.save_geometry();
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            // the system menu (a right click on the title bar, Alt+Space): another loop of
            // Windows', with the same timer
            w::WM_ENTERMENULOOP => {
                self.menu_loop = true;
                crate::windows::modal_frames_start(h, MODAL_FRAME_TIMER);
            }
            w::WM_EXITMENULOOP => {
                self.menu_loop = false;
                if !self.sizing {
                    crate::windows::modal_frames_stop(h, MODAL_FRAME_TIMER);
                }
                self.sched.dirty = true;
            }
            w::WM_TIMER => {
                if wp == MODAL_FRAME_TIMER {
                    // started by a press on the frame that no loop followed (or whose loop
                    // is over): done once nothing is held any more
                    if !self.sizing && !self.menu_loop && w::mouse_buttons_up() {
                        crate::windows::modal_frames_stop(h, MODAL_FRAME_TIMER);
                    } else {
                        self.modal_tick();
                    }
                    return Reply::Value(0);
                }
            }
            CLAMP_SIZE_MSG => {
                if self.full || w::is_zoomed(h) || w::is_iconic(h) {
                    return Reply::Value(0);
                }
                let (min, max) = self.limits();
                LIMITS.with(|l| l.set(Some((min, max))));
                if let Some(wr) = w::window_rect(h) {
                    let (ww, hh) = (wr.width(), wr.height());
                    let mx = if max.x > 0 { max.x } else { w::system_metric(w::SM_CXMAXTRACK) };
                    let my = if max.y > 0 { max.y } else { w::system_metric(w::SM_CYMAXTRACK) };
                    let (nw, nh) = (ww.max(min.x).min(mx), hh.max(min.y).min(my));
                    if nw != ww || nh != hh {
                        w::set_window_pos(h, 0, 0, 0, nw, nh, w::SWP_NOMOVE | w::SWP_NOZORDER | w::SWP_NOACTIVATE);
                    }
                }
                return Reply::Value(0);
            }
            DISMISS_POPUPS_MSG => {
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            FIT_ROOT_MSG => {
                self.fit_to_root();
                return Reply::Value(0);
            }
            w::WM_GETMINMAXINFO => {
                let (min, max) = self.limits();
                LIMITS.with(|l| l.set(Some((min, max))));
                if let Some(mm) = m.and_then(|m| m.min_max()) {
                    mm.min_track = min;
                    if max.x > 0 {
                        mm.max_track.x = max.x;
                    }
                    if max.y > 0 {
                        mm.max_track.y = max.y;
                    }
                }
                return Reply::Value(0);
            }
            w::WM_DPICHANGED => {
                self.dpi = ((wp >> 16) & 0xFFFF) as i32;
                self.displays_changed = true;
                if let Some(r) = m.and_then(|m| m.dpi_rect()) {
                    w::set_window_pos(h, 0, r.left, r.top, r.width(), r.height(), w::SWP_NOZORDER | w::SWP_NOACTIVATE);
                }
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_ACTIVATE => {
                win32::activate_lifecycle(&mut self.cx, wp, lp, None);
                self.apply_execution_state();
                self.sched.dirty = true;
                if wp & 0xFFFF == w::WA_INACTIVE {
                    self.save_geometry();
                }
                return Reply::Default;
            }
            w::WM_KILLFOCUS => {
                // a release that would go to another window: let go of what is held
                if self.mouse_state.held != 0 {
                    self.cx.tree.cancel_input(t);
                    self.mouse_state.held = 0;
                }
                self.touches.cancel_all(t, &mut self.cx.tree);
            }
            w::WM_ACTIVATEAPP => {
                if wp == 0 {
                    self.sched.dirty = true;
                }
            }
            w::WM_NCLBUTTONDOWN | w::WM_NCRBUTTONDOWN | w::WM_MOVE => {
                self.sched.dirty = true;
                // A press on the frame: Windows holds the thread from here until it knows
                // what the press is (a drag begun, a click on a title bar's button let go)
                // -- frames by the timer meanwhile, where that loop dispatches it; its
                // handler stops it when nothing is held any more.
                if msg != w::WM_MOVE {
                    crate::windows::modal_frames_start(h, MODAL_FRAME_TIMER);
                }
            }
            w::WM_DISPLAYCHANGE => {
                self.displays_changed = true;
                self.sched.dirty = true;
                // (...and a device drawing in software for want of a hardware one looks
                // for it again)
                if let Some(s) = self.surface.as_ref() {
                    s.displays_changed();
                }
            }
            w::WM_COPYDATA => {
                // an opt-in module's: a toast's tap, an alarm's launch
                if let Some((n, d)) = m.as_deref().and_then(|m| m.copy_data()) {
                    let hook = COPY_HOOKS.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|x| x.0 == n).map(|x| x.1);
                    if let Some(f) = hook {
                        f(&mut self.cx, d);
                        self.sched.dirty = true;
                        return Reply::Value(1);
                    }
                }
                // a second launch's file
                if let Some(path) = m.as_deref().and_then(|m| m.copy_data()).and_then(|(n, d)| crate::instance::copied_file(n, d)) {
                    if rdil_ui::inbound::is_link(&path) {
                        rdil_ui::inbound::deliver_link(&path, false);
                        self.sched.dirty = true;
                    } else if !path.is_empty() {
                        rdil_ui::screen::platform::deliver_open_file(&mut self.cx, &path);
                        self.sched.dirty = true;
                    }
                    return Reply::Value(1);
                }
            }
            w::WM_TIMECHANGE => {
                rdil_ui::screen::platform::clock_changed(&mut self.cx);
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_SETTINGCHANGE | w::WM_THEMECHANGED | w::WM_DWMCOLORIZATIONCOLORCHANGED => {
                if msg == w::WM_SETTINGCHANGE {
                    rdil_ui::screen::platform::clock_changed(&mut self.cx);
                    // a work area moved (the taskbar): Screen.desktopAvailable*
                    if wp == w::SPI_SETWORKAREA {
                        self.displays_changed = true;
                    }
                }
                self.read_theme(false);
                // a reorder that keeps the first language is a change too (DIL's locale_changed)
                let tags = w::user_ui_languages();
                if !tags.is_empty() && tags != rdil_text::i18n::system_languages() {
                    rdil_text::i18n::system_languages_changed(&tags);
                }
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_KEYDOWN | w::WM_SYSKEYDOWN => {
                let repeat = (lp & (1 << 30)) != 0;
                if !repeat && wp == w::VK_F11 {
                    let on = !rdil_ui::screen::platform::full_screen(&self.cx);
                    rdil_ui::screen::platform::set_full_screen(&mut self.cx, on);
                    self.sched.dirty = true;
                    return Reply::Value(0);
                }
                if let Some(m) = m.as_deref() {
                    let key = win32::key_message(m, &mut self.chars, KeyOptions { back_keys: true, ..KeyOptions::default() }, &mut self.cx.tree);
                    if self.opt.log_input && !repeat {
                        rdil_core::log::info("rdilapp", &format!("key down vk 0x{wp:02x} -> key 0x{key:x}"));
                    }
                }
                self.sched.dirty = true;
                // Alt+F4 and the system menu keys still reach DefWindowProc
                if msg == w::WM_SYSKEYDOWN && (wp == w::VK_F4 || wp == w::VK_SPACE) {
                    return Reply::Default;
                }
                return Reply::Value(0);
            }
            w::WM_CHAR => {
                if let Some(m) = m.as_deref() {
                    win32::char_message(m, &mut self.chars, &mut self.cx.tree);
                }
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_KEYUP | w::WM_SYSKEYUP => {
                if wp == w::VK_F11 {
                    return Reply::Value(0);
                }
                if let Some(m) = m.as_deref() {
                    win32::key_message(m, &mut self.chars, KeyOptions { back_keys: true, ..KeyOptions::default() }, &mut self.cx.tree);
                }
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_SYSCOMMAND => {
                if wp & 0xFFF0 == w::SC_KEYMENU {
                    return Reply::Value(0); // no ALT menu
                }
            }
            w::WM_NULL => {
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_ERASEBKGND => return Reply::Value(1), // the frame paints every pixel
            w::WM_PAINT => {
                if let Some(m) = m.as_deref() {
                    m.validate_paint();
                }
                self.sched.dirty = true;
                return Reply::Value(0);
            }
            w::WM_CLOSE => {
                // the user's close (not a quit): the window's onClosing is asked in the
                // next frame, and may refuse it; the close goes on from there
                if !REALLY_QUIT.with(Cell::get) && rdil_ui::app_window::close_asked(&mut self.cx) {
                    self.sched.dirty = true;
                    return Reply::Value(0);
                }
                self.save_geometry();
                // a tray icon is up and asked for it: the user's close hides the window;
                // only a quit ends the app
                if !REALLY_QUIT.with(Cell::get) && rdil_ui::app_window::close_hides(&self.cx) {
                    w::show_window(h, w::SW_HIDE);
                    return Reply::Value(0);
                }
                rdil_ui::window::save_all(&mut self.cx);
            }
            w::WM_DESTROY => {
                crate::windows::modal_frames_stop(h, MODAL_FRAME_TIMER);
                #[cfg(feature = "accessibility")]
                crate::uia::detach(h);
                w::post_quit(0);
                return Reply::Value(0);
            }
            _ => {}
        }
        Reply::Default
    }

    // ---- the frame ----

    /// A full frame's work, up to what it drew: the frame tasks, the app's own callback,
    /// the scripted input, the screen built, and what it asks of the next frame. Answers
    /// the window colour the frame is drawn on (0xAABBGGRR).
    fn build_frame(&mut self, now: f64, why: Why) -> u32 {
        let b0 = now_seconds();
        self.frame_log.before_build(&mut self.cx.tree);
        // the screens there are, and which one each window is on
        let mut wins = vec![(self.hwnd, self.screen_root())];
        wins.extend(self.natives.window_roots(&self.cx));
        crate::screens::check(&mut self.cx, std::mem::take(&mut self.displays_changed), &wins);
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
        desktop::use_fluent_faces(rdil_ui::screen::platform::fluent_faces(&self.cx));

        // the monitor: its DPI is the scale, the client area is the screen
        self.dpi = w::dpi_for_window(self.hwnd);
        self.desktop.set_real_display(self.dpi);
        let display = Rect::new(0.0, 0.0, self.fb_w as f32, self.fb_h as f32);
        self.desktop.screen = display;
        self.desktop.push_screen(&mut self.cx, display);

        // --click: a scripted press and release, one per two frames from the third
        if !self.opt.clicks.is_empty() && self.frames >= 3 && self.frames % 2 == 1 {
            let (x, y) = self.opt.clicks.remove(0);
            self.mouse.changes.push(win32::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 });
            self.mouse.changes.push(win32::Change { down: false, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 });
            (self.mouse.x, self.mouse.y, self.mouse.valid) = (x, y, true);
            self.sched.next = true;
        }
        // --hover: the pointer moved there with no button held, after any --click
        if self.opt.clicks.is_empty() && !self.opt.hovers.is_empty() && self.frames >= 3 {
            let (x, y) = self.opt.hovers.remove(0);
            (self.mouse.x, self.mouse.y, self.mouse.valid) = (x, y, true);
            self.sched.next = true;
        }
        // --ime-sim: what an input method does, through IMM32 itself
        if !self.opt.ime_sim.is_empty() && self.frames == 10 {
            match w::ime_simulate(self.hwnd, &self.opt.ime_sim) {
                Some(ok) => rdil_core::log::info("rdilapp", &format!("ime-sim: ImmSetCompositionString {}", if ok { "accepted" } else { "refused" })),
                None => rdil_core::log::info("rdilapp", "ime-sim: the window has no input method context"),
            }
        }
        win32::feed_pointer(&mut self.mouse, &mut self.mouse_state, now, &mut self.cx.tree);

        let bg = rdil_ui::screen::window_look(&self.cx).window;
        let scale = self.desktop.scale();
        let bounds = self.desktop.safe_area(&self.cx, display);
        let c = Ctx { scale, dt: self.dt, bounds, px: 1.0, time: now, session: Default::default() };
        self.cx.set_scale(scale);
        let mut dl = std::mem::take(&mut self.dl);
        self.cx.begin_drawn_frame(scale, display, &mut dl);
        rdil_ui::phase::mark(rdil_ui::phase::Phase::HostBefore);
        if let Some(s) = self.screen.as_mut() {
            s.build(&mut self.cx, &c, &mut dl);
        }
        self.cx.end_drawn_frame(now, &dl);
        rdil_ui::phase::mark(rdil_ui::phase::Phase::End);
        self.dl = dl;
        // the shape this frame's hover pass found
        self.cursors.show(self.hwnd, self.cx.tree.cursor_shape());
        self.ime.notices(&mut self.cx);
        self.ime.poll(&mut self.cx);
        #[cfg(feature = "accessibility")]
        let tapped = self.accessibility(&c);
        #[cfg(not(feature = "accessibility"))]
        let tapped = false;

        self.take_wants(now);
        // a client's tap is pressed in the next frame, which it must get
        if tapped {
            self.sched.next = true;
            self.sched.fast_next = false;
        }
        self.sched.fast_fb = (self.fb_w, self.fb_h);

        // --check-layout: what this frame's incremental pass placed differently
        let mism = self.cx.tree.layout_mismatches();
        if !mism.is_empty() {
            for x in mism.iter().take(200) {
                rdil_core::log::info("rdilapp", &format!("layout check: {x:?}"));
            }
            self.cx.tree.clear_layout_mismatches();
        }

        // Theme.desktopScale: a change takes effect from the next frame's display
        let factor = rdil_ui::screen::window_look(&self.cx).desktop_scale;
        if factor != self.asked_factor {
            self.asked_factor = factor;
            self.desktop.set_desktop_factor(factor);
            self.sched.next = true;
        }

        // ApplicationWindow's minimumWidth and the rest: the window is put inside them
        // once the frame is done
        let mw = rdil_ui::window::state(&self.cx, rdil_ui::window::WindowId::MAIN).cloned().unwrap_or_default();
        let limits = [mw.min_width, mw.min_height, mw.max_width, mw.max_height];
        LIMITS.with(|l| l.set(Some(self.limits())));
        if limits != self.seen_limits {
            self.seen_limits = limits;
            w::post_message(self.hwnd, CLAMP_SIZE_MSG, 0, 0);
        }

        // the root's written width and height: the window follows when they change
        if let Some(root) = self.screen_root() {
            let (want_w, want_h) = self.cx.tree.written_size(root);
            let (want_w, want_h) = (want_w.map_or(0, |v| (v + 0.5) as i32), want_h.map_or(0, |v| (v + 0.5) as i32));
            if want_w != self.root_w || want_h != self.root_h {
                self.root_w = want_w;
                self.root_h = want_h;
                if (want_w != 0 && want_w != self.fb_w) || (want_h != 0 && want_h != self.fb_h) {
                    self.fit_w = want_w;
                    self.fit_h = want_h;
                    self.fit_pending = true;
                    w::post_message(self.hwnd, FIT_ROOT_MSG, 0, 0);
                }
            }
        }

        // ApplicationWindow's title: the caption; "" is the manifest's name again
        if self.seen_title.as_deref() != Some(mw.title.as_str()) {
            self.seen_title = Some(mw.title.clone());
            let t = if mw.title.is_empty() { self.info.name } else { mw.title.as_str() };
            w::set_window_text(self.hwnd, t);
            #[cfg(feature = "accessibility")]
            crate::uia::attach(self.hwnd, t);
        }
        rdil_ui::phase::mark(rdil_ui::phase::Phase::HostAfter);
        self.frame_log.built((now_seconds() - b0) * 1000.0, why, &self.dl);
        bg
    }

    /// UI Automation after the frame: names worked out once a client has asked, the
    /// snapshot published, the sliders a client moved to given the keyboard, and the taps
    /// it asked for pressed in the next frame. True when there were taps.
    #[cfg(feature = "accessibility")]
    fn accessibility(&mut self, c: &Ctx) -> bool {
        let asked = crate::uia::active();
        if asked != self.cx.tree.names_wanted() {
            self.cx.tree.set_names_wanted(asked);
            if asked {
                self.cx.tree.want_next_frame();
            }
        }
        let Some(root) = self.screen_root() else { return false };
        let items = crate::uia::take_focus_items(self.hwnd);
        if !items.is_empty()
            && let Some(sc) = self.screen.as_deref_mut()
        {
            let layers = rdil_ui::popup::overlay::a11y_layers(&self.cx, root);
            for it in items {
                sc.dispatch_with(&mut self.cx, c, &mut |cx, d| {
                    rdil_ui::a11y::adjust_item(cx, d, c, root, &layers, it, 0);
                });
            }
        }
        crate::uia::update(&mut self.cx, self.hwnd, root);
        let taps = crate::uia::take_taps(self.hwnd);
        for &(x, y) in &taps {
            self.mouse.changes.push(win32::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 });
            self.mouse.changes.push(win32::Change { down: false, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 });
            (self.mouse.x, self.mouse.y, self.mouse.valid) = (x, y, true);
        }
        !taps.is_empty()
    }

    /// What the frame asked of the next: `next` (as soon as may be), `at` (a time), and
    /// whether only fast animations asked.
    fn take_wants(&mut self, now: f64) {
        self.sched.take(self.cx.frame_wanted_in(), self.cx.fast_only(), now);
    }

    /// The client area made fit_w x fit_h px (0: that side as it is), the frame around it
    /// kept, and the window kept on its monitor's work area.
    fn fit_to_root(&mut self) {
        self.fit_pending = false;
        self.sched.dirty = true;
        if !self.first_shown {
            self.damage.reset();
        }
        let h = self.hwnd;
        if self.full || w::is_zoomed(h) || w::is_iconic(h) {
            return;
        }
        let (Some(cr), Some(wr)) = (w::client_rect(h), w::window_rect(h)) else { return };
        let cw = if self.fit_w > 0 { self.fit_w } else { cr.width() };
        let ch = if self.fit_h > 0 { self.fit_h } else { cr.height() };
        if cw == cr.width() && ch == cr.height() {
            return;
        }
        let mut ww = cw + wr.width() - cr.width();
        let mut hh = ch + wr.height() - cr.height();
        let (mut x, mut y) = (wr.left, wr.top);
        if let Some(m) = w::monitor_of_window(h) {
            let wa = m.work;
            ww = ww.min(wa.width());
            hh = hh.min(wa.height());
            if x + ww > wa.right {
                x = wa.right - ww;
            }
            if y + hh > wa.bottom {
                y = wa.bottom - hh;
            }
            x = x.max(wa.left);
            y = y.max(wa.top);
        }
        w::set_window_pos(h, 0, x, y, ww, hh, w::SWP_NOZORDER | w::SWP_NOACTIVATE);
    }

    /// DIL_TRACE_PACE=1: a log line a frame -- how long after the one before it began, its
    /// dt, whether the loop waited for the display first, what became of it (shown,
    /// skipped) and how long its present took.
    fn trace_frame(&mut self, start: f64, dt: f32, what: &str, present_ms: f64) {
        let f = Paced { start, dt, waited: self.waited, what, present_ms, next: self.sched.next, held: self.held() };
        self.pace_trace.frame("rdilapp", f);
    }

    /// A frame took `seconds` of this thread to make. Of a run of frames (an animation, a
    /// drag): the divisor is judged again -- a frame on its own, after a quiet spell, says
    /// nothing about whether frames can keep up.
    fn note_cost(&mut self, seconds: f64) {
        if !self.switches.divisor || !self.in_run || self.refresh <= 0.0 {
            return;
        }
        let was = self.divisor.divisor();
        let now = self.divisor.frame(seconds, self.refresh);
        if now != was {
            use rdil_core::text::fixed;
            rdil_core::log::info("rdilapp", &format!("frames are shown every {now} refresh(es) now: they take {} ms, a refresh is {} ms", fixed(self.divisor.average() * 1000.0, 1), fixed(self.refresh * 1000.0, 1)));
        }
    }

    fn held(&self) -> bool {
        self.sched.held(self.cx_now())
    }

    pub(crate) fn frame_due(&self) -> bool {
        self.sched.due(self.cx_now())
    }

    /// What the loop looks at once the waiting messages are dispatched, before it asks
    /// whether a frame is due -- the run loop's, and the timer that stands in for it inside
    /// a loop of Windows' own (modal_tick), which looked only at the wake: what a message's
    /// handler asked for outside a frame waited there for the drag to end.
    fn after_messages(&mut self) {
        if take_woken() {
            self.sched.dirty = true;
            self.posted = true;
        }
        // something those messages ran wants a frame (asked for outside a frame)
        self.sched.asked_between_frames(self.cx.frame_wanted_in(), self.cx_now());
    }

    /// The frame loop's turn from inside a loop of Windows' own (a border or title bar
    /// dragged, the system menu, a drag going out), by the timer that loop dispatches. A
    /// frame when one is due -- and, while frames go on being asked for and nothing waits
    /// in the queue, the next ones too, each held to the display by its own present: the
    /// timer alone comes 10 ms apart at best, 100 frames a second where the display may
    /// show 144.
    fn modal_tick(&mut self) {
        if self.in_frame {
            return;
        }
        self.after_messages();
        let mut n = 0;
        while n < 4 && self.frame_due() {
            self.draw_frame();
            if w::queue_has_messages() {
                break;
            }
            n += 1;
        }
    }

    /// The handle to wait on before the frame that is due (Surface::frame_handle), or
    /// None: none, the window not in sight (the display takes no frames from a window that
    /// is hidden or minimised, so the wait would only run out), or a wait ran out a moment
    /// ago.
    fn frame_handle(&self) -> Option<isize> {
        let h = self.hwnd;
        if !self.first_shown || self.cx_now() < self.frame_wait_off || !w::is_visible(h) || w::is_iconic(h) {
            return None;
        }
        self.surface.as_ref().and_then(|s| s.frame_handle())
    }

    /// How long the loop may sleep, exactly, in seconds: 0 for not at all, None for no
    /// limit (sleep_ms() is this in whole milliseconds, rounded up).
    fn sleep_seconds(&self) -> Option<f64> {
        self.sched.sleep_seconds(self.cx_now())
    }

    /// How long the loop may sleep: None for no limit.
    fn sleep_ms(&self) -> Option<u32> {
        self.sched.sleep_ms(self.cx_now())
    }

    pub(crate) fn draw_frame(&mut self) {
        if self.in_frame {
            return;
        }
        let h = self.hwnd;
        // Minimised -- but with a window of its own still up that is owned by nothing (an
        // independent Window): the frames go on, built and not drawn for the app's window
        // (`main_down` below), drawn for the others. What a Window shows is worked out in
        // the screen's build, so that is not skipped.
        let iconic = w::is_iconic(h);
        let main_down = iconic && self.surface.is_some() && self.fb_w > 0 && self.fb_h > 0 && self.natives.need_frames(&self.cx);
        if self.surface.is_none() || self.fb_w <= 0 || self.fb_h <= 0 || (iconic && !main_down) {
            // Nothing to draw into (minimised): what arrived off the frame thread still
            // runs, and the loop then sleeps until the soonest of it is due. Returning
            // with `dirty` still set spun a core for as long as the window was down.
            self.posted = false;
            self.in_frame = true;
            let now = self.cx_now();
            rdil_core::post::run_posted(&mut self.cx);
            rdil_core::frame::run_frame_tasks(&mut self.cx);
            // the live inspector's requests, in a debug build (rdil_ui::inspect)
            rdil_ui::inspect::frame(&mut self.cx, self.screen.as_deref_mut());
            rdil_core::timer::run_due_timers(&mut self.cx);
            // a task asking for the next frame is looked at again a refresh period later,
            // not at once
            let p = if self.pacer.period() > 0.0 { self.pacer.period() } else { 1.0 / 60.0 };
            self.sched.take_idle(self.cx.frame_wanted_in(), now, p);
            self.in_frame = false;
            return;
        }
        self.in_frame = true;
        let woken = std::mem::take(&mut self.sched.dirty);

        let now = self.cx_now();
        // the wall clock snapped to the refresh period (dil_pacing.h, P13); not DWM's vblank
        // time, which goes stale when DWM does not compose. The period is the window's own
        // monitor's: DWM's figure is the primary display's, and a window on a monitor of
        // another rate was snapped to the wrong one -- not at all, that is.
        if let Some(p) = crate::surface::window_refresh_period(h) {
            // (another display, another rate: what the frames cost is judged afresh)
            if self.refresh > 0.0 && (p - self.refresh).abs() > 0.05 * self.refresh {
                self.divisor.reset();
            }
            self.refresh = p;
            self.pacer.set_period(p);
        }
        let mut dt = self.pacer.step(now, 0.0);
        self.in_run = self.prev_start > 0.0 && now - self.prev_start < 0.1;
        // A frame of a run begun sooner than a refresh after the one before it is still
        // shown a refresh after that one, whenever it was built -- so that is how far its
        // animations move. (The frame that puts the loop a frame ahead of the display
        // again after a pause begins right after the one before it, and the one after that
        // part of a refresh later: by the clock they moved next to nothing, and showed
        // nearly the same picture again.) With a divisor, `divisor` refreshes. Never less
        // than the clock says: a frame that came late moved as far as it took.
        let step = self.refresh * f64::from(self.divisor.divisor());
        if self.in_run && self.refresh > 0.0 && now - self.prev_start < step {
            dt = step as f32;
        }
        self.prev_start = now;
        self.frame_log.paced(self.divisor.divisor(), f64::from(dt) * 1000.0);
        // what the frame costs this thread is counted from here (not from `now`, the Cx's
        // clock, which a frame reads once)
        let c0 = now_seconds();
        if self.test_cost > 0.0 {
            while now_seconds() < c0 + self.test_cost {}
        }
        self.cx.begin_frame_time();
        self.dt = dt;
        self.now = now;
        self.frames += 1;

        // Only fast animations asked for this frame and nothing woke the window: last
        // frame's draw list, with what they move rewritten ("Fast frames").
        let due = self.sched.timed(now)
            // a deadline asked at a time, which "the next frame" hid (R18)
            || self.cx.frame_due_in().is_some_and(|ms| ms <= 0.5);
        let scripted = !self.opt.clicks.is_empty() || !self.opt.hovers.is_empty() || !self.opt.shot.is_empty();
        let try_fast = self.sched.may_fast(woken, due, (self.fb_w, self.fb_h), self.per_frame.is_some() || scripted);
        let mut fast = false;
        if try_fast && let Some(s) = self.screen.as_mut() {
            let display = Rect::new(0.0, 0.0, self.fb_w as f32, self.fb_h as f32);
            let c = Ctx { scale: self.desktop.scale(), dt, bounds: self.desktop.safe_area(&self.cx, display), px: 1.0, time: now, session: Default::default() };
            let mut dl = std::mem::take(&mut self.dl);
            let f0 = now_seconds();
            fast = s.fast_frame(&mut self.cx, &c, &mut dl);
            self.dl = dl;
            self.frame_log.fast_frame((now_seconds() - f0) * 1000.0, fast);
            if fast {
                // `at` stays the last full frame's, unless something sooner was asked
                self.cx.take_tree_wants(now);
                self.sched.take_fast(self.cx.frame_wanted_in(), self.cx.fast_only(), now);
            }
        }
        let why = if self.posted {
            Why::Post
        } else if woken {
            Why::Msg
        } else if due {
            Why::Due
        } else {
            Why::Asked
        };
        let b0 = now_seconds();
        let bg = if fast { rdil_ui::screen::window_look(&self.cx).window } else { self.build_frame(now, why) };
        let build_ms = if fast { 0.0 } else { (now_seconds() - b0) * 1000.0 };
        self.posted = false;
        // DIL_FORCE_BUILD: every frame built (2 and up: drawn whole)
        if !fast && self.frame_log.force > 0 {
            (self.sched.next, self.sched.fast_next) = (true, false);
            if self.frame_log.force >= 2 {
                self.damage.reset();
            }
        }

        // P14: what changed since the frame shown last. Nothing: the window shows this
        // frame already. (The sequence is every host's: rdil-render's FrameDamage.)
        let d0 = now_seconds();
        let fast_damage = fast.then(|| self.cx.tree.fast_frame_damage());
        let mut dmg = FrameDamage::begin(&mut self.damage, fast_damage, &self.dl, self.fb_w, self.fb_h, bg);
        self.frame_log.damage((now_seconds() - d0) * 1000.0);
        let shooting = !self.opt.shot.is_empty();
        let losing = self.opt.lose_at > 0 && self.frames == self.opt.lose_at;
        let unchanged = dmg.unchanged() && !shooting && !losing;
        if unchanged || main_down {
            self.frame_log.skipped();
            self.frame_log.tick(now_seconds() * 1000.0);
            if unchanged {
                dmg.skipped(&mut self.damage);
            } else {
                // worked out and not shown: nothing to compare the next with
                self.damage.reset();
            }
            self.cx.note_frame_shown(); // the window shows this frame already
            // nothing of the app's window is presented: what paces the loop is the first
            // other window that presents, if one does
            let c1 = now_seconds();
            let paced = self.other_windows(now, fast, self.divisor.divisor());
            // (a window that waited for the display in there: its wait is no cost)
            self.note_cost((c1 - c0) + if paced { 0.0 } else { now_seconds() - c1 });
            self.sched.release();
            // (as long as a shown frame would have stayed up: `divisor` refreshes)
            if self.sched.next && !paced {
                let p = if self.pacer.period() > 0.0 { self.pacer.period() } else { 1.0 / 60.0 };
                self.sched.hold(now + p * f64::from(self.divisor.divisor()));
            }
            self.trace_frame(now, dt, if main_down { "down" } else { "skipped" }, 0.0);
            self.run_requests();
            self.in_frame = false;
            return;
        }
        self.sched.release();
        // The graphics device still being made on its thread: this frame is not drawn, nor
        // its windows', and the loop goes on meanwhile. That thread wakes the loop when it
        // is done, and the next frame is drawn whole.
        if rdil_render::gpu::d3d11::device_pending() {
            self.damage.reset();
            self.sched.next = false;
            self.sched.fast_next = false;
            self.sched.at = NEVER;
            // (what the frame asked of the host is still done: it waited for a later frame)
            self.run_requests();
            self.in_frame = false;
            return;
        }
        let age = if self.switches.partial { self.surface.as_ref().map_or(0, |s| s.buffer_age()) } else { 0 };
        dmg.age(&self.damage, age);

        let (cr, cg, cb) = ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0);
        let (fw, fh) = (self.fb_w, self.fb_h);
        let surface = self.surface.as_mut().expect("checked above");
        let generation = rdil_render::gpu::generation();
        // lost device: nothing was shown, the next frame is drawn whole. A device begin()
        // had to make again is lost too, for this frame: it was built against the old
        // one's textures (the atlas pages are made again at the next frame's top), and a
        // partial frame after it would never repaint what it drew wrong
        let begun = surface.begin(fw, fh, cr, cg, cb, !dmg.all);
        if !begun || rdil_render::gpu::generation() != generation {
            self.damage.reset();
            self.sched.next = true;
            // Nothing to draw into, and no telling for how long (no device could be made
            // again, no swap chain for the window): tried again in a while, not at once --
            // `next` alone had the loop try without a pause, a core spent for as long as it
            // went on. (A device that was made again is drawn with at once: that is the
            // other half of the test.)
            if !begun {
                self.sched.hold(now + 0.1);
            }
            self.run_requests();
            self.in_frame = false;
            return;
        }
        // only the damage is drawn when the buffer kept the rest, cleared first by the backend
        dmg.draw_begin(Some([cr, cg, cb, 1.0]));
        let g0 = now_seconds();
        surface.render(&self.dl, fw, fh);
        dmg.draw_end();
        let gpu_ms = (now_seconds() - g0) * 1000.0;

        if self.frames <= 3 {
            start_mark(&format!("frame {} drawn", self.frames));
            let note = rdil_render::gpu::d3d11::start_note();
            if self.frames == 1 && !note.is_empty() {
                start_mark(&note);
            }
        }
        // once, as DIL's: the frame that is drawn first (the window may show a frame later)
        // (not "frame 1": that one is not drawn when the device was still being made)
        if !std::mem::replace(&mut self.first_logged, true) {
            rdil_core::log::info("rdilapp", &format!("first frame drawn {} ms after the app started ({})", rdil_core::text::fixed((now_seconds() - self.started) * 1000.0, 1), surface.description()));
        }

        // --shot: an idle app draws nothing, so keep drawing until the settled frame that
        // is the picture
        if shooting {
            self.sched.next = true;
            self.frames_shot += 1;
            if self.frames_shot >= self.opt.shot_frames {
                let ok = match surface.read(0, 0, fw, fh) {
                    Some(rgb) => {
                        let ok = write_bmp(&self.opt.shot, &rgb, fw, fh);
                        if ok {
                            rdil_core::log::info("rdilapp", &format!("wrote {} ({fw} x {fh} px, {})", self.opt.shot, surface.description()));
                        }
                        ok
                    }
                    None => false,
                };
                if !ok {
                    self.exit_code = 1;
                }
                self.quit = true;
                w::post_quit(0);
            }
        }
        if losing {
            rdil_core::log::info("rdilapp", &format!("simulating a lost device on frame {}", self.frames));
            surface.simulate_device_loss();
        }
        // (shown for `divisor` refreshes when the frames cannot keep up with one)
        let k = self.divisor.divisor();
        let c1 = now_seconds();
        let presented = surface.present_sync(dmg.dirty(), (k > 1).then_some(k));
        let c2 = now_seconds();
        // Nothing takes the window's frames -- the screen is locked, the display off: the
        // present came straight back, having waited for nothing, and with an animation
        // running the loop built and presented without a pause, a core for as long as it
        // lasted. Its frames come a few a second now, each a whole one (what the buffers
        // hold is no longer known).
        let occluded = presented && surface.occluded();
        if !presented {
            // Device lost: drawn again once it has been made again -- at once the first
            // time, then not back to back (PresentRetry), for a present that fails for a
            // reason the next frame does not mend.
            self.sched.next = true;
            self.damage.reset();
            let wait = self.retry.failed();
            if wait > 0.0 {
                self.sched.hold(now + (c2 - c0) + wait);
            }
        } else {
            self.retry.shown();
            self.cx.note_frame_shown();
            if occluded {
                self.damage.reset();
                if self.sched.next {
                    self.sched.hold(now + (c2 - c0) + 0.25);
                }
            }
        }
        self.frame_log.shown(build_ms, gpu_ms, (c2 - c1) * 1000.0, !dmg.all, dmg.share(fw, fh));
        self.frame_log.tick(now_seconds() * 1000.0);
        if std::mem::take(&mut self.switches.mem_changed) {
            rdil_ui::hostloop::log_memory(&self.cx, &self.dl, None);
        }
        self.run_requests();
        self.other_windows(now, fast, 0);
        // what the frame cost this thread: all of it but the present, which may have
        // waited for the display
        self.note_cost((c1 - c0) + (now_seconds() - c2));
        self.trace_frame(now, dt, if fast { "fast" } else { "shown" }, (c2 - c1) * 1000.0);

        // the first show waits for a size the root asked for
        if !self.first_shown && !self.fit_pending {
            self.first_shown = true;
            // a file on the command line ("Open with", a double-click): the app's hook
            if !self.opt.open_arg.is_empty() {
                let abs = w::full_path(&std::mem::take(&mut self.opt.open_arg));
                rdil_ui::screen::platform::deliver_open_file(&mut self.cx, &abs);
            }
            if !self.opt.hidden && !rdil_ui::app_window::start_hidden(&self.cx) && !w::is_visible(h) {
                w::show_window(h, w::SW_SHOW);
            }
        }
        self.in_frame = false;
    }

    fn cx_now(&self) -> f64 {
        use rdil_core::TimerHost;
        self.cx.now_ms() / 1000.0
    }
}

/// A 24-bit BMP, bottom row first as the format wants.
/// A 24-bit BMP of top-down RGB rows (what Surface::read answers).
pub fn write_bmp(path: &str, rgb: &[u8], w: i32, h: i32) -> bool {
    let stride = ((w * 3 + 3) & !3) as usize;
    let size = stride * h as usize;
    let mut out = Vec::with_capacity(54 + size);
    let off = 54u32;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(off + size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&off.to_le_bytes());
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
        for px in row.chunks_exact(3) {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        out.resize(out.len() + stride - w as usize * 3, 0);
    }
    std::fs::write(path, out).is_ok()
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

    /// Draw one more frame as soon as the loop can. Safe from any thread through
    /// [`request_frame_from_anywhere`].
    pub fn request_frame(&self) {
        wake_loop();
    }

    /// Asks the window to close, the way its close button does; the app ends even where
    /// closing only hides the window.
    pub fn quit(&self) {
        quit();
    }

    fn run_(&mut self, make: impl FnOnce(&mut Cx) -> Box<dyn AnyScreen>, per_frame: Option<Box<dyn FnMut(&mut Cx)>>) -> i32 {
        // The screen, built now: building it is when its `persist property`s are read
        // back, and the settings store is open by here.
        start_mark("the screen built");
        with_host(|l| {
            let screen = make(&mut l.cx);
            l.screen = Some(screen);
            l.per_frame = per_frame;
            l.sched.dirty = true;
        });
        start_mark("the screen made; the loop");
        // A frame that is due waits for the display first, here, along with the messages --
        // not inside its present, which held the thread with the frame already built (its
        // input a frame old by the time it showed) and the pump asleep. The swap chain
        // keeps one frame waiting at most, and its handle says when it can take another;
        // it is signalled already when nothing was presented lately, so a frame after a
        // quiet spell waits for nothing. A wait that does not come through in
        // FRAME_WAIT_MS is given up on for a second (AppLoop::frame_handle).
        const FRAME_WAIT_MS: f64 = 50.0;
        loop {
            // (the sleep, and the handle to wait on when a frame is due now)
            let (timeout, for_display, short) = with_host(|l| {
                let timeout = l.sleep_ms();
                if timeout != Some(0) {
                    // A short sleep -- a frame held a refresh because the one before it
                    // changed nothing, a timer due in a moment -- is by a timer finer than
                    // the system's tick (wait_messages_precise): every frame of an animation
                    // that moved less than a pixel was followed by a pause the eye could see.
                    let short = timeout.filter(|ms| *ms <= 40).and_then(|_| l.sleep_seconds()).filter(|s| *s > 0.0);
                    return (timeout, None, short);
                }
                let Some(fh) = l.frame_handle() else { return (timeout, None, None) };
                let now = l.cx_now();
                if l.frame_wait_since <= 0.0 {
                    l.frame_wait_since = now;
                }
                let left = FRAME_WAIT_MS - (now - l.frame_wait_since) * 1000.0;
                if left > 0.0 {
                    (Some(left.ceil() as u32), Some(fh), None)
                } else {
                    l.frame_wait_off = now + 1.0;
                    l.frame_wait_since = 0.0;
                    (timeout, None, None)
                }
            })
            .unwrap_or((None, None, None));
            let event = WAKE.get().map(|wk| &wk.event);
            // the display is ready (the frame is built now), or only messages or a wake
            // came: those are seen to, and the wait goes on next time round
            let display_ready = match for_display {
                Some(fh) => {
                    let came = w::wait_messages_first(fh, event, timeout);
                    if came {
                        with_host(|l| {
                            if let Some(s) = l.surface.as_ref() {
                                s.frame_waited();
                            }
                        });
                    }
                    came
                }
                None => {
                    match short {
                        Some(s) => w::wait_messages_precise(event, s),
                        None => w::wait_messages(event, timeout),
                    }
                    true
                }
            };
            let waited = for_display.is_some();
            while let Some(m) = w::pump_one() {
                if m.is_some() {
                    // WM_QUIT: the screen's onDestruction runs now
                    return with_host(|l| {
                        let t0 = now_seconds();
                        if let Some(mut s) = l.screen.take() {
                            s.destroy(&mut l.cx);
                        }
                        let ms = (now_seconds() - t0) * 1000.0;
                        if ms >= 100.0 {
                            rdil_core::log::info("rdilapp", &format!("the screen took {} ms to destroy", rdil_core::text::fixed(ms, 1)));
                        }
                        l.save_geometry();
                        l.exit_code
                    })
                    .unwrap_or(0);
                }
            }
            with_host(|l| {
                l.after_messages();
                if display_ready && l.frame_due() {
                    l.frame_wait_since = 0.0;
                    l.waited = waited;
                    l.draw_frame();
                    l.waited = false;
                }
            });
        }
    }
}

/// Draw one more frame as soon as the loop can, from any thread.
pub fn request_frame_from_anywhere() {
    wake_loop();
}

/// The app ends: the window closes even where closing only hides it.
pub fn quit() {
    REALLY_QUIT.with(|q| q.set(true));
    // The main window as the thread keeps it: quit() is mostly called from the app's own
    // code inside a frame, where the host is borrowed (buildall's restart, from a
    // process's exit callback, posted nothing before: found 2026-12-13).
    let h = Some(main_hwnd()).filter(|h| *h != Hwnd::NULL);
    let h = h.or_else(|| HOST.with(|h| h.try_borrow().ok().and_then(|g| g.as_ref().map(|l| l.hwnd))));
    if let Some(h) = h {
        w::post_message(h, w::WM_CLOSE, 0, 0);
    }
}

pub(crate) fn main_hwnd() -> Hwnd {
    MAIN_HWND.with(Cell::get)
}

/// The app's main window, for what the platform shows over it (the share UI).
#[allow(dead_code)]
pub(crate) fn main_window() -> *mut core::ffi::c_void {
    main_hwnd().0 as *mut core::ffi::c_void
}

fn app_window_show() {
    let h = main_hwnd();
    if h.is_null() {
        return;
    }
    w::show_window(h, if w::is_iconic(h) { w::SW_RESTORE } else { w::SW_SHOW });
    w::set_foreground(h);
    request_frame_from_anywhere();
}

fn app_window_hide() {
    let h = main_hwnd();
    if !h.is_null() {
        w::show_window(h, w::SW_HIDE);
    }
}

fn app_window_shown() -> bool {
    let h = main_hwnd();
    !h.is_null() && w::is_visible(h) && !w::is_iconic(h)
}

// ---- the entry -----------------------------------------------------------------------------

fn main_class(info: &AppInfo) -> String {
    format!("DilApp.{}", info.id)
}

/// The app's manifest, once start() has it (the opt-in modules ask: the id a toast is
/// raised under, the name it shows).
pub fn app_info() -> Option<&'static AppInfo> {
    INFO.get().copied()
}

static INFO: std::sync::OnceLock<&'static AppInfo> = std::sync::OnceLock::new();

/// The class of the app's main window: what a second launch looks for to hand something
/// to the instance already running.
pub fn main_window_class() -> Option<String> {
    app_info().map(main_class)
}

type CopyHook = fn(&mut Cx, &[u8]);
static COPY_HOOKS: std::sync::Mutex<Vec<(usize, CopyHook)>> = std::sync::Mutex::new(Vec::new());

/// An opt-in module's WM_COPYDATA: what a second launch hands over marked `mark` (DIL's
/// kCopyDataTap, kCopyDataFire) runs `f` on the frame thread, with the bytes as sent.
pub fn add_copydata_hook(mark: usize, f: CopyHook) {
    let mut h = COPY_HOOKS.lock().unwrap_or_else(|p| p.into_inner());
    if !h.iter().any(|x| x.0 == mark) {
        h.push((mark, f));
    }
}

/// DIL's wWinMain and AppHost::enter: the platform up, then `main(app)`.
///
/// `init` is the app's `dil_init_modules` (D60), run once on the context before anything
/// is built.
pub fn start(info: &'static AppInfo, init: fn(&mut Cx), main: impl FnOnce(&mut Application) -> i32) -> ExitCode {
    let started = now_seconds();
    START.with(|s| s.set(started));
    let _ = INFO.set(info);
    // the app's id, process-wide (what rdil-secret, rdil-autostart, rdil-work file under)
    rdil_sys::identity::set_app_id(info.id);
    let opt = crate::options::parse();
    if opt.console {
        w::attach_console();
    }
    crate::log::install(&opt, info);
    // GLYPH_SMOOTHING UNHINTED|GASP (DIL's dil_app_win32.cpp): which faces DirectWrite
    // smooths both ways, before any glyph is drawn
    #[cfg(feature = "glyph_smoothing_gasp")]
    rdil_render::font::set_smoothing(rdil_render::font::Smoothing::Gasp);
    #[cfg(all(feature = "glyph_smoothing_unhinted", not(feature = "glyph_smoothing_gasp")))]
    rdil_render::font::set_smoothing(rdil_render::font::Smoothing::Unhinted);
    #[cfg(feature = "key_debounce")]
    crate::win32::set_key_debounce_ms(info.key_debounce_ms);
    // --unregister: the file types taken out again (an uninstaller's), and out
    if opt.unregister {
        crate::instance::unregister_associations(info.id, info.associations);
        crate::instance::unregister_schemes(info.id);
        return ExitCode::SUCCESS;
    }
    // a second launch of a single-instance app hands its file to the first and goes
    if info.single_instance && !crate::instance::acquire(&main_class(info), info.id, &opt.open_arg) {
        return ExitCode::SUCCESS;
    }
    // the mouse settings' "lines to scroll at a time", for an app whose wheel follows the
    // system's (rdil_ui::flick::WheelScroll); read at each notch, so a change applies at once
    rdil_ui::flick::set_wheel_lines_hook(Some(w::wheel_lines));
    w::enable_dpi_awareness();

    let so = SurfaceOptions { api: if opt.gl && crate::surface::HAS_GL { Api::OpenGl } else { Api::D3d11 }, warp: opt.warp, vsync: true };
    if opt.gl && !crate::surface::HAS_GL {
        rdil_core::log::warning("rdil", "--renderer gl: this app was built without the OpenGL renderer (OPENGL_FALLBACK); using Direct3D 11");
    }

    let wake = Arc::new(Wake { event: w::Event::new().expect("an event"), woken: AtomicBool::new(false) });
    let _ = WAKE.set(wake);
    rdil_sys::tray::set_wake(wake_loop);
    // The graphics device, begun on a thread now: it is made while the window, the fonts
    // and the app's first frame are. DIL_NO_EARLY_DEVICE: made where the window is.
    if so.api == Api::D3d11 && std::env::var_os("DIL_NO_EARLY_DEVICE").is_none() {
        rdil_render::gpu::d3d11::start_device(so.warp, !crate::surface::HAS_GL, wake_loop);
        start_mark("graphics device begun on a thread");
    }

    start_mark("options, log, DPI awareness");
    let mut cx = Cx::new();
    cx.host_notes_frames_shown(); // draw_frame says so as it presents
    // posted work from another thread wakes the loop
    rdil_core::PostHost::posted(&mut cx).set_wake(wake_loop);
    // the identity, before anything asks for a directory
    let files = crate::platform::files_dir(info.id);
    rdil_ui::screen::platform::set_files_dir(&mut cx, &files);
    rdil_ui::screen::platform::set_cache_dir(&mut cx, &crate::platform::cache_dir(info.id));
    rdil_ui::settings::open(&mut cx, format!("{files}\\dil.settings"));
    if let Some(pak) = w::exe_rcdata("DILASSETS") {
        desktop::set_embedded_assets(pak);
    }
    rdil_ui::pictures::set_asset_reader(Some(desktop::read_asset));
    // a picture that is ready asks for a frame; none is drawn only to look whether it is
    rdil_ui::pictures::set_host_wake(Some(Arc::new(wake_loop)));
    rdil_text::i18n::system_languages_changed(&w::user_ui_languages());
    let requests = std::rc::Rc::new(RefCell::new(Vec::new()));
    crate::platform::install(&mut cx, requests.clone());
    let picks: crate::pick::Answers = std::rc::Rc::new(RefCell::new(Vec::new()));
    let poster = rdil_core::PostHost::posted(&mut cx).poster();
    rdil_ui::pick::set_host(&mut cx, Some(Box::new(crate::pick::Picker { answers: picks.clone(), poster, files: files.clone() })));
    start_mark("settings, assets, platform hooks");
    init(&mut cx);
    start_mark("the modules' start-up code");
    // LINKS (set by the start-up code): a link on the command line goes to the app already
    // running, single instance or not -- a link means the app, not another window of it;
    // else it is what started this one, delivered before the first screen is built
    let mut opt = opt;
    if rdil_ui::inbound::is_link(&opt.open_arg) {
        if crate::instance::forward_link(&main_class(info), &opt.open_arg) {
            return ExitCode::SUCCESS;
        }
        let url = std::mem::take(&mut opt.open_arg);
        rdil_ui::inbound::deliver_link(&url, true);
    }

    let l = AppLoop {
        info,
        opt,
        cx,
        screen: None,
        per_frame: None,
        dl: DrawList::new(),
        desktop: Desktop::default(),
        hwnd: Hwnd::NULL,
        surface: None,
        fb_w: 0,
        fb_h: 0,
        dpi: 96,
        sched: FrameSchedule::new(),
        displays_changed: true,
        posted: false,
        retry: rdil_core::pacing::PresentRetry::default(),
        frame_log: FrameLog::default(),
        switches: Switches::default(),
        pacer: rdil_core::pacing::FramePacer::new(),
        divisor: rdil_core::pacing::FrameDivisor::new(),
        refresh: 0.0,
        prev_start: 0.0,
        in_run: false,
        pace_trace: PaceTrace::default(),
        waited: false,
        test_cost: std::env::var("DIL_FRAME_COST_MS").ok().and_then(|v| v.trim().parse::<f64>().ok()).map_or(0.0, |ms| ms / 1000.0),
        damage: DamageTracker::default(),
        in_frame: false,
        sizing: false,
        menu_loop: false,
        frame_wait_since: 0.0,
        frame_wait_off: 0.0,
        started,
        first_shown: false,
        first_logged: false,
        frames_shot: 0,
        root_w: 0,
        root_h: 0,
        fit_w: 0,
        fit_h: 0,
        fit_pending: false,
        mouse: PointerInput { all_buttons: true, wheel_mods: -1, ..PointerInput::default() },
        mouse_state: MouseState::default(),
        tracking: false,
        touches: Touches::default(),
        chars: Chars::default(),
        ime: Ime::default(),
        cursors: Cursors::default(),
        full: false,
        placement: w::Placement::default(),
        style_before: 0,
        theme: SystemTheme::default(),
        keep_awake: false,
        quit: false,
        exit_code: 0,
        frames: 0,
        dt: 0.0,
        now: 0.0,
        factor_known: false,
        asked_factor: -1.0,
        seen_limits: [0; 4],
        seen_title: None,
        requests,
        picks,
        natives: crate::windows::Natives::default(),
    };
    let mut l = l;
    // the debug switches, once: the environment does not change
    l.switches.flick = Some(|line| rdil_core::log::info("dilflick", line));
    l.switches.read(&mut l.cx, switch_from_env);
    l.frame_log.set(&l.switches);
    l.pace_trace.on = l.switches.pace;
    HOST.with(|h| *h.borrow_mut() = Some(Box::new(l)));

    // The window: the manifest's default size (dp) at the monitor's DPI, or the
    // remembered rectangle.
    let class = main_class(info);
    w::register_class(&class, wnd_proc, w::ClassOptions { exe_icon: true, own_dc: true, double_clicks: false });
    w::register_class(crate::windows::CLASS, native_proc, w::ClassOptions { exe_icon: true, own_dc: true, double_clicks: false });
    let made = with_host(|l| {
        let dpi0 = w::dpi_for_window(Hwnd::NULL);
        l.dpi = dpi0;
        let (outer, maximised) = match l.restore_geometry() {
            Some(g) => g,
            None => {
                let work = w::work_area();
                let s = dpi0 as f32 / 96.0;
                // at most 80 % of the work area
                let cw = ((info.default_w as f32 * s + 0.5) as i32).min((work.width() as f32 * 0.8) as i32);
                let ch = ((info.default_h as f32 * s + 0.5) as i32).min((work.height() as f32 * 0.8) as i32);
                let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: cw, bottom: ch }, w::WS_OVERLAPPEDWINDOW, 0);
                let (ow, oh) = (r.width(), r.height());
                let left = work.left + (work.width() - ow) / 2;
                let top = work.top + (work.height() - oh) / 2;
                (w::Rect { left, top, right: left + ow, bottom: top + oh }, false)
            }
        };
        (outer, maximised)
    });
    let Some((outer, maximised)) = made else { return ExitCode::from(1) };
    start_mark("window class, geometry");
    // made with the host not borrowed: the messages CreateWindowEx sends reach it
    let Some(hwnd) = w::create_window(0, &class, info.name, w::WS_OVERLAPPEDWINDOW, outer.left, outer.top, outer.width(), outer.height(), Hwnd::NULL) else {
        rdil_core::log::error("rdilapp", "cannot create the window");
        return ExitCode::from(1);
    };
    MAIN_HWND.with(|m| m.set(hwnd));
    start_mark("window made; its surface");
    let ok = with_host(|l| {
        l.hwnd = hwnd;
        l.dpi = w::dpi_for_window(hwnd);
        if let Some(r) = w::client_rect(hwnd) {
            l.fb_w = r.width();
            l.fb_h = r.height();
        }
        l.surface = Surface::create_main(hwnd, &so);
        if l.surface.is_none() {
            return false;
        }
        start_mark("surface made");
        l.desktop.set_real_display(l.dpi);
        // a style's own faces (Fluent's Segoe UI Variable, asked in the theme's module init)
        // before the default face is picked: DIL asks in a static initializer, before
        // use_system_fonts. Only copied per frame until R20, the default face was the
        // classic Segoe UI and fluent's text measured a little narrower than DIL's
        desktop::use_fluent_faces(rdil_ui::screen::platform::fluent_faces(&l.cx));
        desktop::use_system_fonts(16.0 * l.desktop.scale());
        rdil_render::font::set_default_scale(l.desktop.scale());
        // the fonts the app bundled, before the first frame so every screen has them at once
        rdil_ui::fontelems::load_bundled_fonts(None);
        start_mark("system fonts");
        l.ime.install(hwnd);
        // the app's window for a tray icon: show, hide, shown, quit past close-hides
        rdil_ui::app_window::install(&mut l.cx, rdil_ui::app_window::Hooks { show: Some(app_window_show), hide: Some(app_window_hide), shown: Some(app_window_shown), quit: Some(quit) });
        #[cfg(feature = "accessibility")]
        crate::uia::attach(hwnd, info.name);
        // files and text dragged in from other apps, onto a DropArea
        crate::drop::install(&mut l.cx.tree, hwnd, None);
        // the file types the manifest names: once per version, per user
        // the schemes LINKS names, the same way: once per version, per user
        if !rdil_ui::inbound::link_schemes().is_empty() && rdil_ui::settings::get_string(&l.cx, "dil.links.version", "") != info.version {
            let schemes = rdil_ui::inbound::link_schemes();
            crate::instance::register_schemes(info.id, info.name, &schemes, &w::exe_path());
            rdil_ui::settings::set_string(&mut l.cx, "dil.links.version", info.version);
        }
        if !info.associations.is_empty() && rdil_ui::settings::get_string(&l.cx, "dil.assoc.version", "") != info.version {
            crate::instance::register_associations(info.id, info.name, info.associations, &w::exe_path());
            rdil_ui::settings::set_string(&mut l.cx, "dil.assoc.version", info.version);
        }
        // Window elements and popups in windows of their own: the same surface family
        l.natives = crate::windows::Natives::new(hwnd);
        l.natives.install(&mut l.cx);
        if let Some(fmt) = w::user_short_time_format() {
            rdil_ui::screen::platform::set_system_24_hour(&mut l.cx, if fmt.contains('H') { 1 } else { 0 });
        }
        // what system this is (Dil.platform.*): DIL's fill_system
        rdil_ui::screen::platform::set_system_info(&mut l.cx, crate::platform::system_info());
        l.read_theme(true);
        desktop::set_lifecycle(&mut l.cx, rdil_ui::screen::app::State::Active);
        true
    });
    if ok != Some(true) {
        rdil_core::log::error("rdilapp", "no graphics device could be made");
        w::message_box_error("No graphics device could be created.", info.name);
        return ExitCode::from(1);
    }
    let hidden = with_host(|l| l.opt.hidden || rdil_ui::app_window::start_hidden(&l.cx)).unwrap_or(false);
    if maximised && !hidden {
        w::show_window(hwnd, w::SW_SHOWMAXIMIZED); // the remembered state wins over a flash
    }

    start_mark("main");
    let mut app = Application { _not_send: std::marker::PhantomData };
    let rc = main(&mut app);

    // teardown: the settings are on disk, the tray's icon gone with the process
    w::keep_awake(false);
    rdil_sys::tray::remove();
    with_host(|l| {
        rdil_ui::settings::flush(&mut l.cx);
    });
    HOST.with(|h| {
        if let Ok(mut g) = h.try_borrow_mut()
            && let Some(mut l) = g.take()
        {
            l.surface = None;
        }
    });
    ExitCode::from(rc.clamp(0, 255) as u8)
}
