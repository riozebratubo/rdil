//! AppBarWindow: a Window docked to an edge of its monitor (DIL's dil_desktop_win32.cpp).
//!
//! What an app learned the hard way is kept: ABM_SETPOS only when the strip really
//! changed (the shell answers every SETPOS with ABN_POSCHANGED to every bar); the work
//! area set silently (a broadcast makes Explorer re-reserve its own strip under ours); and
//! a full-screen app only counted on the bar's own monitor (ABN_FULLSCREENAPP is
//! system-wide, and checked against the window in front).
//!
//! Auto-hide: the bar's window stays where it docks, reserving nothing; what is in sight
//! of it is its window's region, from the strip left at the edge (part 0) to all of it
//! (1). Whether it stays in sight is looked at as its input is fed and as a drag comes
//! over it -- by events, never on a clock. The two timers are the wait before it goes and
//! the slide's frames.

use crate::windows::{Natives, Owner};
use rdil_sys::appbar as ab;
use rdil_sys::win::{self as w, Hwnd, Reply};
use rdil_ui::Cx;
use rdil_ui::window::{WindowId, WindowState};
use std::cell::{Cell, RefCell};

const AUTOHIDE_WAIT_TIMER: usize = 0xD121;
// (its slide is stepped by its frames: autohide_step)
/// Our own wParam on the callback message: dock again, after the message at hand.
const REDOCK: usize = 0x7FFF;
/// ...: the window in front moved or changed, look at it again (the full-screen watch).
const FULL_CHECK: usize = 0x7FFE;

/// A bar's state with the shell (DIL's NativeWin ab_* and ah_*).
#[derive(Clone, Debug)]
pub struct BarState {
    pub registered: bool,
    /// the Explorer it registered with (Shell_TrayWnd's process)
    shell_pid: u32,
    pub applied: bool,
    /// hidden for a full-screen app on its monitor
    hidden: bool,
    /// the shell's ABN_FULLSCREENAPP said one is (checked, not trusted)
    shell_full: bool,
    /// the full-screen window it stands aside for
    full_hwnd: Hwnd,
    edge: i32,
    strip: w::Rect,
    monitor: isize,
    /// px per dp when last docked: at another it docks again (prepare_window)
    pub scale: f32,
    /// its strip is the shell's (ABM_SETPOS); an auto-hide bar's is not
    reserved: bool,
    backdrop: i32,
    /// auto-hide
    pub on: bool,
    clipped: bool,
    part: f32,
    from: f32,
    to: f32,
    t0: f64,
    waiting: bool,
    sliding: bool,
    /// a drag from another program is over it
    drag: bool,
}

impl Default for BarState {
    fn default() -> BarState {
        BarState { registered: false, shell_pid: 0, applied: false, hidden: false, shell_full: false, full_hwnd: Hwnd::NULL, edge: -1, strip: w::Rect::default(), monitor: 0, scale: 0.0, reserved: false, backdrop: -1, on: false, clipped: false, part: 1.0, from: 1.0, to: 1.0, t0: 0.0, waiting: false, sliding: false, drag: false }
    }
}

thread_local! {
    /// the shell's callback message for every bar
    static MSG: Cell<u32> = const { Cell::new(0) };
    /// docking also corrects the monitor's work area (an app that hid Windows' taskbar)
    static WA_FIX: Cell<bool> = const { Cell::new(false) };
    /// inside our own SPI_SETWORKAREA: no re-entry
    static WA_BUSY: Cell<bool> = const { Cell::new(false) };
    static WATCH: RefCell<Watch> = RefCell::new(Watch::default());
}

/// The full-screen watch: while a bar listens, the window in front is looked at again
/// whenever it changes or moves (DIL's g_full_*).
#[derive(Default)]
struct Watch {
    front_hook: isize,
    move_hook: isize,
    move_pid: u32,
    check_due: bool,
    /// a bar to post the look to, and the windows the bars stand aside for, by process
    target: Hwnd,
    held: Vec<Hwnd>,
    held_hooks: Vec<(u32, isize)>,
}

fn callback_msg() -> u32 {
    MSG.with(|m| {
        if m.get() == 0 {
            m.set(w::register_window_message("DilAppBarCallback"));
        }
        m.get()
    })
}

/// DIL's set_appbar_work_area_fix: docking also sets the monitor's work area (an app that
/// took over Windows' taskbar).
pub fn set_work_area_fix(on: bool) {
    WA_FIX.with(|f| f.set(on));
}

fn state(cx: &Cx, n: &Natives, k: usize) -> Option<(WindowId, WindowState)> {
    let id = n.wins[k].window()?;
    rdil_ui::window::state(cx, id).cloned().map(|s| (id, s))
}

fn tell(cx: &mut Cx, n: &Natives, k: usize) {
    if let Some(id) = n.wins[k].window() {
        rdil_ui::window::appbar_changed(cx, id);
    }
    cx.tree.want_next_frame();
}

/// The Explorer that keeps the appbars: Shell_TrayWnd's process; 0 for none.
fn shell_pid() -> u32 {
    let tray = w::find_window("Shell_TrayWnd");
    if tray.is_null() { 0 } else { w::window_process(tray) }
}

fn stale(n: &Natives, k: usize) -> bool {
    let b = &n.wins[k].appbar;
    b.registered && b.shell_pid != shell_pid()
}

pub fn remove(n: &mut Natives, k: usize) {
    let h = n.wins[k].hwnd;
    let b = &mut n.wins[k].appbar;
    if !b.registered || h.is_null() {
        b.registered = false;
        return;
    }
    ab::message(ab::ABM_REMOVE, h, 0, 0, w::Rect::default());
    b.registered = false;
    b.applied = false;
    b.reserved = false;
}

/// The monitor a screen name ("\\.\DISPLAY2") stands for.
fn monitor_named(name: &str) -> Option<w::Monitor> {
    if name.is_empty() {
        return None;
    }
    w::monitors().into_iter().find(|m| m.device == name)
}

/// dp -> px on a monitor, as a window's scale is for a window on it.
fn scale_on(n: &Natives, handle: isize) -> f32 {
    let dpi = w::monitor_dpi(handle);
    n.main_scale * dpi as f32 / if n.main_dpi > 0 { n.main_dpi } else { 96 } as f32
}

fn strip_for_edge(r: &mut w::Rect, edge: i32, t: i32) {
    match edge {
        ab::ABE_LEFT => r.right = r.left + t,
        ab::ABE_TOP => r.bottom = r.top + t,
        ab::ABE_RIGHT => r.left = r.right - t,
        _ => r.top = r.bottom - t,
    }
}

fn carve_edge(r: &mut w::Rect, edge: i32, t: i32) {
    match edge {
        ab::ABE_LEFT => r.left += t,
        ab::ABE_TOP => r.top += t,
        ab::ABE_RIGHT => r.right -= t,
        _ => r.bottom -= t,
    }
}

/// Maximised windows on the monitor to `work`: a silent SPI_SETWORKAREA does not move
/// them. Those already there are left alone.
fn refit_maximized(monitor: isize, work: w::Rect) {
    for h in ab::top_level_windows() {
        if w::is_visible(h) && w::is_zoomed(h) && w::monitor_of_window(h).is_some_and(|m| m.handle == monitor) && w::window_rect(h).is_some_and(|r| r != work) {
            ab::move_async(h, work);
        }
    }
}

/// Snapped windows on the monitor whose edge stops within `margin` px of the work area's
/// (snapped against the old reservation), moved out to it, measured on what is seen of
/// them.
fn refit_arranged(monitor: isize, work: w::Rect, margin: i32) {
    for h in ab::top_level_windows() {
        if !w::is_visible(h) || w::is_iconic(h) || w::is_zoomed(h) || !ab::is_arranged(h) || w::monitor_of_window(h).is_none_or(|m| m.handle != monitor) {
            continue;
        }
        let Some(cur) = w::window_rect(h) else { continue };
        let seen = w::visible_frame(h).unwrap_or(cur);
        let mut to = cur;
        if seen.left - work.left > 0 && seen.left - work.left <= margin {
            to.left = work.left - (seen.left - cur.left);
        }
        if seen.top - work.top > 0 && seen.top - work.top <= margin {
            to.top = work.top - (seen.top - cur.top);
        }
        if work.right - seen.right > 0 && work.right - seen.right <= margin {
            to.right = work.right + (cur.right - seen.right);
        }
        if work.bottom - seen.bottom > 0 && work.bottom - seen.bottom <= margin {
            to.bottom = work.bottom + (cur.bottom - seen.bottom);
        }
        if to != cur {
            ab::move_async(h, to);
        }
    }
}

// ---- auto-hide ----

/// A popup of the bar's is up (a menu: not a tooltip, which lets the pointer through).
fn has_popup(n: &Natives, cx: &Cx, k: usize) -> bool {
    let Some(bar) = n.wins[k].window() else { return false };
    n.wins.iter().any(|p| {
        let Owner::Popup(id) = p.owner else { return false };
        !p.dead && rdil_ui::popup::get(cx, id).is_some_and(|q| !q.passive) && n.bar_of_popup(cx, id) == Some(bar)
    })
}

/// What keeps it in sight: the app's word, a button of its held, the pointer on it, a
/// drag from another program over it, a popup of its own.
fn stays(n: &Natives, cx: &Cx, k: usize) -> bool {
    let nw = &n.wins[k];
    let hold = state(cx, n, k).is_some_and(|(_, s)| s.appbar.hold_shown);
    hold || nw.mouse.held != 0 || nw.tracking || nw.appbar.drag || has_popup(n, cx, k)
}

/// The part in sight made the window's region, and told to its control.
fn show_part(n: &mut Natives, cx: &mut Cx, k: usize) {
    let Some((id, st)) = state(cx, n, k) else { return };
    let h = n.wins[k].hwnd;
    let rc = w::client_rect(h).unwrap_or_default();
    let (ww, hh) = (rc.width(), rc.height());
    let scale = n.window_scale(k, n.main_scale, n.main_dpi);
    let b = &mut n.wins[k].appbar;
    if !b.on || b.part >= 1.0 || ww <= 0 || hh <= 0 {
        if b.clipped {
            w::set_window_region(h, None);
            b.clipped = false;
        }
    } else {
        let sideways = st.appbar.edge == ab::ABE_LEFT || st.appbar.edge == ab::ABE_RIGHT;
        let across = if sideways { ww } else { hh };
        let strip = across.min(((st.appbar.hidden_strip * scale).round() as i32).max(1));
        let seen = strip + ((across - strip) as f32 * b.part.max(0.0)).round() as i32;
        let mut r = w::Rect { left: 0, top: 0, right: ww, bottom: hh };
        match st.appbar.edge {
            ab::ABE_LEFT => r.right = seen,
            ab::ABE_TOP => r.bottom = seen,
            ab::ABE_RIGHT => r.left = ww - seen,
            _ => r.top = hh - seen,
        }
        w::set_window_region(h, Some((r, 0)));
        b.clipped = true;
    }
    n.wins[k].stale = true;
    let part = n.wins[k].appbar.part;
    if st.appbar.shown_part != part {
        if let Some(m) = rdil_ui::window::state_mut(cx, id) {
            m.appbar.shown_part = part;
        }
        tell(cx, n, k);
    } else {
        cx.tree.want_next_frame();
    }
}

fn slide_to(n: &mut Natives, cx: &mut Cx, k: usize, to: f32) {
    let slide_ms = state(cx, n, k).map_or(0, |(_, s)| s.appbar.slide_ms);
    let b = &mut n.wins[k].appbar;
    if b.to == to && (b.sliding || b.part == to) {
        return;
    }
    b.to = to;
    b.from = b.part;
    b.t0 = w::now_seconds();
    if slide_ms <= 0 || b.part == to {
        b.sliding = false;
        b.part = to;
        show_part(n, cx, k);
        return;
    }
    // Stepped by its frames from here (autohide_step), one asked for now. It was a 10 ms
    // timer's: steps at the system's tick, each one's region set a frame before the picture
    // that goes with it was shown.
    b.sliding = true;
    cx.tree.want_next_frame();
}

/// A step of its slide, at its frame's top: how far it is by the clock, and the region for
/// that.
pub fn autohide_step(n: &mut Natives, cx: &mut Cx, k: usize) {
    if !n.wins[k].appbar.sliding {
        return;
    }
    let ms = state(cx, n, k).map_or(1, |(_, s)| s.appbar.slide_ms).max(1) as f32;
    let b = &mut n.wins[k].appbar;
    let t = ((w::now_seconds() - b.t0) * 1000.0) as f32 / ms;
    if !b.on || t >= 1.0 {
        b.sliding = false;
        b.part = if b.on { b.to } else { 1.0 };
    } else {
        let left = 1.0 - t.max(0.0);
        b.part = b.from + (b.to - b.from) * (1.0 - left * left * left); // eased out
    }
    show_part(n, cx, k);
}

/// Whether it is on its way in or out: its next frame steps it on, so one is wanted.
pub fn sliding(n: &Natives, k: usize) -> bool {
    n.wins[k].appbar.sliding
}

/// Whether it stays, looked at now: into sight at once, or -- nothing keeping it -- out of
/// sight once its wait is over.
pub fn autohide_look(n: &mut Natives, cx: &mut Cx, k: usize) {
    if !n.wins[k].appbar.on || n.wins[k].hwnd.is_null() {
        return;
    }
    let Some((_, st)) = state(cx, n, k) else { return };
    if stays(n, cx, k) {
        let h = n.wins[k].hwnd;
        if n.wins[k].appbar.waiting {
            w::kill_timer(h, AUTOHIDE_WAIT_TIMER);
            n.wins[k].appbar.waiting = false;
        }
        slide_to(n, cx, k, 1.0);
    } else if n.wins[k].appbar.to > 0.0 && !n.wins[k].appbar.waiting {
        w::set_timer(n.wins[k].hwnd, AUTOHIDE_WAIT_TIMER, st.appbar.hide_delay_ms.max(10) as u32);
        n.wins[k].appbar.waiting = true;
    }
}

/// A bar's own timer: the wait before it goes. True when `id` was it.
pub fn timer(n: &mut Natives, cx: &mut Cx, k: usize, id: usize) -> bool {
    let h = n.wins[k].hwnd;
    if id == AUTOHIDE_WAIT_TIMER {
        w::kill_timer(h, AUTOHIDE_WAIT_TIMER);
        n.wins[k].appbar.waiting = false;
        if n.wins[k].appbar.on && !stays(n, cx, k) {
            slide_to(n, cx, k, 0.0);
        }
        return true;
    }
    false
}

/// Auto-hide on or off. On: in sight until its first look finds nothing keeping it. Off:
/// all of it there again, at once.
pub fn autohide_set(n: &mut Natives, cx: &mut Cx, k: usize, on: bool) {
    let h = n.wins[k].hwnd;
    let b = &mut n.wins[k].appbar;
    if on == b.on {
        return;
    }
    b.on = on;
    if b.waiting {
        w::kill_timer(h, AUTOHIDE_WAIT_TIMER);
    }
    b.waiting = false;
    b.sliding = false;
    b.part = 1.0;
    b.from = 1.0;
    b.to = 1.0;
    show_part(n, cx, k);
}

/// The drop target's word: a drag from another program over a bar, or gone from it.
pub fn external_drag(n: &mut Natives, cx: &mut Cx, h: Hwnd, over: bool) {
    let Some(k) = n.find(h) else { return };
    if n.wins[k].is_popup() || n.wins[k].appbar.drag == over {
        return;
    }
    n.wins[k].appbar.drag = over;
    autohide_look(n, cx, k);
    cx.tree.want_next_frame();
}

/// What the system draws behind a see-through bar: a blur or acrylic, through the
/// window's accent policy (what works for a window that never takes activation).
pub fn backdrop(n: &mut Natives, cx: &Cx, k: usize) {
    let want = if n.wins[k].see_through { state(cx, n, k).map_or(0, |(_, s)| s.appbar.backdrop) } else { 0 };
    let h = n.wins[k].hwnd;
    if want == n.wins[k].appbar.backdrop || h.is_null() {
        return;
    }
    n.wins[k].appbar.backdrop = want;
    // 3: blur behind; 4: acrylic, the faintest tint there is; 0: none
    ab::set_accent(h, match want {
        1 => 3,
        2 => 4,
        _ => 0,
    }, if want == 2 { 0x0100_0000 } else { 0 });
}

// ---- docking ----

/// Docks the bar: its strip on its monitor's edge, reserved with the shell when it
/// reserves, the window put there. Idempotent; `force` re-sends the strip.
pub fn dock(n: &mut Natives, cx: &mut Cx, k: usize, force: bool) {
    let h = n.wins[k].hwnd;
    let Some((id, st)) = state(cx, n, k) else { return };
    if h.is_null() || !st.docked() {
        return;
    }
    let a = &st.appbar;
    // an auto-hide bar reserves nothing, but stays on the shell's list: it is still told
    // of a full-screen app
    let reserve = a.reserve && !a.auto_hide;
    let listed = reserve || a.auto_hide;
    // its own screen when it names one
    let Some(mon) = monitor_named(&a.screen).or_else(|| w::monitor_of_window(h)) else { return };
    let s = scale_on(n, mon.handle);
    let t = ((a.thickness * s).round() as i32).max(1);
    n.wins[k].appbar.scale = n.window_scale(k, n.main_scale, n.main_dpi);
    let mut strip = mon.rect;
    strip_for_edge(&mut strip, a.edge, t);

    let b = &n.wins[k].appbar;
    let same = b.applied && !force && b.edge == a.edge && b.monitor == mon.handle && b.strip == strip && b.registered == listed && b.reserved == reserve;
    if !same {
        // a bar's styles, also for a window that opened before its control said it was one
        let (sty, ex) = (w::style(h), w::ex_style(h));
        let want_st = (sty & w::WS_VISIBLE) | w::WS_POPUP;
        let want_ex = (ex & !(w::WS_EX_APPWINDOW | w::WS_EX_NOACTIVATE)) | w::WS_EX_TOOLWINDOW | w::WS_EX_TOPMOST | if a.takes_focus { 0 } else { w::WS_EX_NOACTIVATE };
        if sty != want_st {
            w::set_style(h, want_st);
        }
        if ex != want_ex {
            w::set_ex_style(h, want_ex);
        }
        let mut at = strip;
        // a strip the shell holds for it that it no longer reserves (it turned
        // auto-hide): given back by leaving the shell's list, and joined again below
        if n.wins[k].appbar.registered && n.wins[k].appbar.reserved && !reserve {
            remove(n, k);
        }
        if listed && !n.wins[k].appbar.registered {
            let (r, _) = ab::message(ab::ABM_NEW, h, callback_msg(), 0, w::Rect::default());
            n.wins[k].appbar.registered = r != 0;
            n.wins[k].appbar.shell_pid = if r != 0 { shell_pid() } else { 0 };
        }
        if reserve {
            let (_, mut rc) = ab::message(ab::ABM_QUERYPOS, h, 0, a.edge, strip);
            // QUERYPOS may have moved it off another bar; our thickness kept
            strip_for_edge(&mut rc, a.edge, t);
            let (_, rc) = ab::message(ab::ABM_SETPOS, h, 0, a.edge, rc);
            at = rc;
            // with the shell's own bars taken over: the whole edge
            if WA_FIX.with(Cell::get) {
                if a.edge == ab::ABE_LEFT || a.edge == ab::ABE_RIGHT {
                    at.top = strip.top;
                    at.bottom = strip.bottom;
                } else {
                    at.left = strip.left;
                    at.right = strip.right;
                }
            }
        } else if !listed {
            remove(n, k);
        }
        let b = &mut n.wins[k].appbar;
        b.reserved = reserve && b.registered;
        b.edge = a.edge;
        b.strip = strip;
        b.monitor = mon.handle;
        b.applied = true;
        w::set_window_pos(h, w::HWND_TOPMOST, at.left, at.top, at.width(), at.height(), w::SWP_NOACTIVATE | w::SWP_FRAMECHANGED);
        // where it went, in dp on the desktop as a Window's x and y are
        if let Some(m) = rdil_ui::window::state_mut(cx, id) {
            m.appbar.docked_x = (at.left as f32 / s).round() as i32;
            m.appbar.docked_y = (at.top as f32 / s).round() as i32;
            m.appbar.docked_w = (at.width() as f32 / s).round() as i32;
            m.appbar.docked_h = (at.height() as f32 / s).round() as i32;
        }
        tell(cx, n, k);
    }
    // auto-hide switched, its part cut again; the backdrop a see-through bar asks for
    autohide_set(n, cx, k, a.auto_hide);
    if n.wins[k].appbar.on && !same {
        show_part(n, cx, k);
    }
    backdrop(n, cx, k);
    // every dock, not only a changed one: the shell re-stacks its own strip under ours
    if WA_FIX.with(Cell::get) && reserve && !WA_BUSY.with(Cell::get) {
        let mut want = mon.rect;
        carve_edge(&mut want, a.edge, t);
        if mon.work != want {
            WA_BUSY.with(|b| b.set(true));
            ab::set_work_area(want);
            refit_maximized(mon.handle, want);
            refit_arranged(mon.handle, want, t + 100);
            WA_BUSY.with(|b| b.set(false));
        }
    }
}

/// Docked again once what changed has settled (a DPI change: its strip is its thickness
/// at the new scale, not the rectangle Windows suggests).
pub fn redock_later(n: &Natives, cx: &Cx, k: usize) {
    if state(cx, n, k).is_some_and(|(_, s)| s.docked()) {
        w::post_message(n.wins[k].hwnd, callback_msg(), REDOCK, 0);
    }
}

// ---- full-screen apps ----

/// Whether `win` (a top-level window) is full screen on the bar's monitor: its frame
/// covers the whole monitor; a maximized one only when its frame is exactly the monitor,
/// and then only while the work area is not the whole monitor or it counted already.
fn full_screen_on_bar_monitor(n: &Natives, k: usize, full_app: bool, win: Hwnd) -> bool {
    if win.is_null() || !w::is_window(win) || !w::is_visible(win) || w::is_iconic(win) || ab::cloaked(win) {
        return false;
    }
    let Some(mon) = w::monitor_of_window(n.wins[k].hwnd) else { return false };
    if w::monitor_of_rect(w::window_rect(win).unwrap_or_default()).is_none_or(|m| m.handle != mon.handle) {
        return false;
    }
    let Some(wr) = w::window_rect(win) else { return false };
    let m = mon.rect;
    let covers = wr.left <= m.left && wr.top <= m.top && wr.right >= m.right && wr.bottom >= m.bottom;
    if !covers || !w::is_zoomed(win) {
        return covers;
    }
    wr == m && (mon.work != mon.rect || full_app)
}

/// What the window in front says about the bar's monitor: Some(Some(front)) full screen
/// there, Some(None) there and not, None it says nothing of it (none, one of ours, the
/// desktop, another monitor's).
fn front_full_screen_here(n: &Natives, k: usize, full_app: bool) -> Option<Option<Hwnd>> {
    let fg = w::foreground();
    if fg.is_null() {
        return None;
    }
    let fg = w::root_of(fg);
    if w::own_window(fg) || fg == ab::shell_window() {
        return None;
    }
    let cls = w::class_name(fg);
    if cls == "WorkerW" || cls == "Progman" {
        return None;
    }
    let mon = w::monitor_of_window(n.wins[k].hwnd)?;
    if w::monitor_of_rect(w::window_rect(fg).unwrap_or_default()).is_none_or(|m| m.handle != mon.handle) {
        return None;
    }
    Some(full_screen_on_bar_monitor(n, k, full_app, fg).then_some(fg))
}

fn listens_full(n: &Natives, cx: &Cx, k: usize) -> bool {
    let nw = &n.wins[k];
    !nw.hwnd.is_null() && !nw.is_popup() && state(cx, n, k).is_some_and(|(_, s)| s.is_appbar() && (nw.appbar.shell_full || s.appbar.full_app))
}

fn watch_post() {
    WATCH.with(|wt| {
        let mut wt = wt.borrow_mut();
        if wt.check_due || wt.target.is_null() {
            return;
        }
        wt.check_due = w::post_message(wt.target, callback_msg(), FULL_CHECK, 0);
    });
}

fn follow_front() {
    let fg = w::foreground();
    let mut pid = if fg.is_null() { 0 } else { w::window_process(fg) };
    if pid == w::current_process_id() {
        pid = 0; // our own windows never count
    }
    WATCH.with(|wt| {
        let mut wt = wt.borrow_mut();
        if pid == wt.move_pid && (wt.move_hook != 0) == (pid != 0) {
            return;
        }
        ab::unhook_events(wt.move_hook);
        wt.move_hook = if pid != 0 { ab::hook_events(ab::EVENT_OBJECT_LOCATIONCHANGE, ab::EVENT_OBJECT_LOCATIONCHANGE, pid, on_watch_event) } else { 0 };
        wt.move_pid = if wt.move_hook != 0 { pid } else { 0 };
    });
}

fn on_watch_event(event: u32, h: Hwnd, obj: i32, child: i32) {
    if h.is_null() || obj != ab::OBJID_WINDOW || child != ab::CHILDID_SELF {
        return;
    }
    if event == ab::EVENT_SYSTEM_FOREGROUND {
        follow_front();
    } else {
        // a move of the window in front itself
        let fg = w::foreground();
        if fg.is_null() || w::root_of(fg) != h {
            return;
        }
    }
    watch_post();
}

fn on_held_event(_event: u32, h: Hwnd, obj: i32, child: i32) {
    if !h.is_null() && obj == ab::OBJID_WINDOW && child == ab::CHILDID_SELF && WATCH.with(|wt| wt.borrow().held.contains(&h)) {
        watch_post();
    }
}

/// The watch on while any bar listens, off when none does; the held windows' processes
/// hooked, no others.
fn watch_update(n: &Natives, cx: &Cx) {
    let listening: Vec<usize> = (0..n.wins.len()).filter(|&k| !n.wins[k].dead && listens_full(n, cx, k)).collect();
    let held: Vec<Hwnd> = listening.iter().map(|&k| n.wins[k].appbar.full_hwnd).filter(|h| !h.is_null()).collect();
    let mut pids: Vec<u32> = held.iter().map(|&h| w::window_process(h)).filter(|&p| p != 0).collect();
    pids.sort_unstable();
    pids.dedup();
    let any = !listening.is_empty();
    let target = listening.first().map_or(Hwnd::NULL, |&k| n.wins[k].hwnd);
    let start = WATCH.with(|wt| {
        let mut wt = wt.borrow_mut();
        wt.target = target;
        wt.held = held;
        let gone: Vec<(u32, isize)> = wt.held_hooks.iter().filter(|x| !pids.contains(&x.0)).copied().collect();
        for (_, hk) in gone {
            ab::unhook_events(hk);
        }
        wt.held_hooks.retain(|x| pids.contains(&x.0));
        for &pid in &pids {
            if !wt.held_hooks.iter().any(|x| x.0 == pid) {
                let hk = ab::hook_events(ab::EVENT_OBJECT_DESTROY, ab::EVENT_OBJECT_LOCATIONCHANGE, pid, on_held_event);
                if hk != 0 {
                    wt.held_hooks.push((pid, hk));
                }
            }
        }
        if any && wt.front_hook == 0 {
            wt.front_hook = ab::hook_events(ab::EVENT_SYSTEM_FOREGROUND, ab::EVENT_SYSTEM_FOREGROUND, 0, on_watch_event);
            true
        } else {
            if !any && wt.front_hook != 0 {
                ab::unhook_events(wt.front_hook);
                ab::unhook_events(wt.move_hook);
                wt.front_hook = 0;
                wt.move_hook = 0;
                wt.move_pid = 0;
            }
            false
        }
    });
    if start {
        follow_front();
    }
}

/// The bar out of the way while a full-screen app is up on its monitor and it is to step
/// aside for one; back otherwise. Only a bar hidden here is shown here.
pub fn apply_hold(n: &mut Natives, cx: &mut Cx, k: usize) {
    let Some((_, st)) = state(cx, n, k) else { return };
    let h = n.wins[k].hwnd;
    let b = &mut n.wins[k].appbar;
    if st.appbar.full_app && st.appbar.hide_for_full {
        if !b.hidden && w::is_visible(h) {
            w::show_window(h, w::SW_HIDE);
            b.hidden = true;
        }
    } else if b.hidden {
        // above the full-screen app, never taking focus from what is in front
        w::set_window_pos(h, w::HWND_TOPMOST, 0, 0, 0, 0, w::SWP_NOMOVE | w::SWP_NOSIZE | w::SWP_NOACTIVATE | w::SWP_SHOWWINDOW);
        b.hidden = false;
    }
}

/// The bar hidden or shown for a full-screen app: the shell's word, checked against the
/// window in front.
fn apply_full(n: &mut Natives, cx: &mut Cx, k: usize) {
    let Some((id, st)) = state(cx, n, k) else { return };
    let full = match front_full_screen_here(n, k, st.appbar.full_app) {
        Some(front) => {
            let full = n.wins[k].appbar.shell_full && front.is_some();
            n.wins[k].appbar.full_hwnd = if full { front.unwrap_or(Hwnd::NULL) } else { Hwnd::NULL };
            full
        }
        None => {
            let full = st.appbar.full_app && full_screen_on_bar_monitor(n, k, true, n.wins[k].appbar.full_hwnd);
            if !full {
                n.wins[k].appbar.full_hwnd = Hwnd::NULL;
            }
            full
        }
    };
    let changed = full != st.appbar.full_app;
    if let Some(m) = rdil_ui::window::state_mut(cx, id) {
        m.appbar.full_app = full;
    }
    watch_update(n, cx);
    if !changed {
        return;
    }
    apply_hold(n, cx, k);
    tell(cx, n, k);
}

fn callback(n: &mut Natives, cx: &mut Cx, k: usize, code: usize, lp: isize) {
    if state(cx, n, k).is_none_or(|(_, s)| !s.is_appbar()) {
        return;
    }
    match code {
        FULL_CHECK => {
            // the watch's look: one for every bar that listens
            WATCH.with(|wt| wt.borrow_mut().check_due = false);
            for o in 0..n.wins.len() {
                if !n.wins[o].dead && listens_full(n, cx, o) {
                    apply_full(n, cx, o);
                }
            }
        }
        ab::ABN_POSCHANGED => dock(n, cx, k, false),
        REDOCK => dock(n, cx, k, true),
        ab::ABN_FULLSCREENAPP => {
            n.wins[k].appbar.shell_full = lp != 0;
            apply_full(n, cx, k);
        }
        _ => {}
    }
}

/// A bar window's messages that are the shell's or about the shell. Some when the message
/// was handled here and is to go no further.
pub fn message(n: &mut Natives, cx: &mut Cx, k: usize, msg: u32, wp: usize, lp: isize) -> Option<Reply> {
    let (_, st) = state(cx, n, k)?;
    if !st.is_appbar() {
        return None;
    }
    let h = n.wins[k].hwnd;
    // Explorer started again: the new one knows none of the bars the old one had
    thread_local! {
        static TASKBAR_CREATED: u32 = w::register_window_message("TaskbarCreated");
    }
    if msg != 0 && msg == TASKBAR_CREATED.with(|t| *t) {
        let is_stale = !n.wins[k].appbar.registered || stale(n, k);
        if is_stale {
            remove(n, k);
            if st.docked() {
                w::post_message(h, callback_msg(), REDOCK, 0);
            }
        }
        return Some(Reply::Value(0));
    }
    if msg == callback_msg() {
        callback(n, cx, k, wp, lp);
        return Some(Reply::Value(0));
    }
    match msg {
        w::WM_ACTIVATE => {
            if n.wins[k].appbar.registered {
                ab::message(ab::ABM_ACTIVATE, h, 0, 0, w::Rect::default());
            }
        }
        w::WM_WINDOWPOSCHANGED => {
            if n.wins[k].appbar.registered {
                ab::message(ab::ABM_WINDOWPOSCHANGED, h, 0, 0, w::Rect::default());
            }
            // moved to another monitor: dock there
            if n.wins[k].appbar.applied && st.docked() && w::monitor_of_window(h).is_some_and(|m| m.handle != n.wins[k].appbar.monitor) {
                w::post_message(h, callback_msg(), REDOCK, 0);
            }
        }
        w::WM_DISPLAYCHANGE | w::WM_SETTINGCHANGE => {
            // a monitor's size or the work area changed: dock again once it settled
            const SPI_SETWORKAREA: usize = 0x002F;
            if st.docked() && (msg == w::WM_DISPLAYCHANGE || wp == SPI_SETWORKAREA) {
                w::post_message(h, callback_msg(), REDOCK, 0);
            }
        }
        _ => {}
    }
    None
}

/// Explorer came back (TaskbarCreated reached the app's own window first): every bar
/// still counting itself registered with the old one docks afresh.
pub fn redock_with_new_shell(n: &mut Natives, cx: &mut Cx) {
    for k in 0..n.wins.len() {
        if !n.wins[k].dead && n.wins[k].appbar.registered && stale(n, k) {
            remove(n, k);
            dock(n, cx, k, true);
        }
    }
}
