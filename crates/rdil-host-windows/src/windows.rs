//! Windows of their own: Window elements and popups (DIL's dil_desktop_win32.cpp, its
//! second half, and dil_app_win32.cpp's draw_windows).
//!
//! The runtime asks through two traits, rdil_ui's `WindowHost` and `PopupHost`, from
//! inside a frame while the host is busy. What they ask is noted on a list both sides
//! share ([`Shared`]) and done by the host after the screen's frame ([`Natives::prepare`]):
//! the windows are made, moved and shown there, and each is then drawn in a frame of its
//! own with its own input session (D69). What the traits must answer at once -- a
//! window's session, whether its tree is the host's, its scale, a monitor's work area --
//! comes from what the host left on the shared list after its last frame.

use crate::surface::Surface;
use crate::win32::{self, Chars, KeyOptions, MouseState, PointerInput, Touches};
use rdil_render::draw::{DamageTracker, DrawList};
use rdil_sys::win::{self as w, Hwnd, Msg, Reply};
use rdil_ui::popup::{Popup, PopupId};
use rdil_ui::window::{WindowId, WindowState};
use rdil_ui::{Ctx, Cx, ItemId, Rect, SessionId};
use std::cell::RefCell;
use std::rc::Rc;

pub const CLASS: &str = "DilAppSecondaryWindow";
const SIZING_FRAME_TIMER: usize = 0xD120;

thread_local! {
    /// The windows whose modal-frame timer is on.
    static MODAL_TIMERS: RefCell<Vec<Hwnd>> = const { RefCell::new(Vec::new()) };
}

/// Frames inside Windows' own loops. A border or a title bar dragged, a press held on a
/// title bar's button, the system menu: Windows runs a loop of its own then and the host's
/// stops. A timer that loop dispatches keeps the frames coming; while one is on, the
/// system's timer tick is the fine one (1 ms), or "every 10 ms" came every 15.6 and a drag
/// was drawn at 64 frames a second. Safe to repeat.
pub(crate) fn modal_frames_start(h: Hwnd, timer: usize) {
    if h.is_null() {
        return;
    }
    MODAL_TIMERS.with(|m| {
        let mut m = m.borrow_mut();
        if !m.contains(&h) {
            if m.is_empty() {
                w::fine_timer_tick(true);
            }
            m.push(h);
        }
    });
    w::set_timer(h, timer, 10);
}

/// The end of [`modal_frames_start`]; without one, nothing.
pub(crate) fn modal_frames_stop(h: Hwnd, timer: usize) {
    let was = MODAL_TIMERS.with(|m| {
        let mut m = m.borrow_mut();
        let Some(i) = m.iter().position(|x| *x == h) else { return false };
        m.remove(i);
        if m.is_empty() {
            w::fine_timer_tick(false);
        }
        true
    });
    if was {
        w::kill_timer(h, timer);
    }
}

// The window flags (the window type and the hints DIL knows).
const TYPE_MASK: i32 = 0xFF;
const TYPE_DIALOG: i32 = 0x03;
const TYPE_SHEET: i32 = 0x05;
const TYPE_DRAWER: i32 = 0x07;
const TYPE_POPUP: i32 = 0x09;
const TYPE_TOOL: i32 = 0x0B;
const TYPE_TOOLTIP: i32 = 0x0D;
const TYPE_SPLASH: i32 = 0x0F;
const FRAMELESS: i32 = 0x800;
const STAYS_ON_TOP: i32 = 0x40000;

// What a .dil asked of a Window, kept for its next frame (NativeWin::pending).
const WANT_X: u32 = 1 << 0;
const WANT_Y: u32 = 1 << 1;
const WANT_W: u32 = 1 << 2;
const WANT_H: u32 = 1 << 3;
const WANT_VIS: u32 = 1 << 4;
const WANT_RAISE: u32 = 1 << 5;
const WANT_FOCUS: u32 = 1 << 6;
const WANT_LOWER: u32 = 1 << 7;
pub(crate) const WANT_LIMITS: u32 = 1 << 8;
pub(crate) const WANT_DOCK: u32 = 1 << 9;
pub(crate) const WANT_HOLD: u32 = 1 << 10;
pub(crate) const WANT_KEEP: u32 = 1 << 11;

/// Whose a native window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Window(WindowId),
    Popup(PopupId),
}

/// What the runtime asked, done after the frame.
#[derive(Clone, Debug)]
enum Req {
    Open(Owner),
    Close(Owner),
    Forget(WindowId),
    Changed(WindowId, char),
    /// what the window's taskbar button shows (TASKBAR_PROGRESS)
    Taskbar(WindowId, rdil_ui::taskbar::State),
}

/// What both sides read and write.
#[derive(Default)]
pub struct Shared {
    reqs: Vec<Req>,
    next_session: u32,
    /// each owner's session, made at its first open
    sessions: Vec<(Owner, SessionId)>,
    /// as the host's last frame left them: each session's window, client origin and
    /// scale; and which Windows' trees are the host's
    seen: Vec<(SessionId, Hwnd, f32)>,
    lays_out: Vec<WindowId>,
    /// the main window, whose session is MAIN
    pub main: Hwnd,
    /// the main window's scale (the frame's)
    pub main_scale: f32,
}

impl Shared {
    pub fn reqs_empty(&self) -> bool {
        self.reqs.is_empty()
    }

    fn session_of(&mut self, o: Owner) -> SessionId {
        if let Some(s) = self.sessions.iter().find(|s| s.0 == o) {
            return s.1;
        }
        // well clear of what the tree makes itself
        self.next_session += 1;
        let s = SessionId(0x1000 + self.next_session);
        self.sessions.push((o, s));
        s
    }

    /// The popups up, in a window of their own made yet or still asked for.
    fn popups_up(&self, wins: &[NativeWin]) -> Vec<PopupId> {
        let mut up: Vec<PopupId> = wins.iter().filter(|n| !n.dead).filter_map(|n| if let Owner::Popup(id) = n.owner { Some(id) } else { None }).collect();
        for r in &self.reqs {
            match *r {
                Req::Open(Owner::Popup(id)) if !up.contains(&id) => up.push(id),
                Req::Close(Owner::Popup(id)) => up.retain(|&x| x != id),
                _ => {}
            }
        }
        up
    }

    fn hwnd_of(&self, s: SessionId) -> Hwnd {
        if s == SessionId::MAIN {
            return self.main;
        }
        self.seen.iter().find(|x| x.0 == s).map_or(Hwnd::NULL, |x| x.1)
    }
}

pub type SharedRc = Rc<RefCell<Shared>>;

struct WinHost(SharedRc);

/// rdil-ui's taskbar state onto window `h`'s button.
/// What input is stamped with: the Cx's clock, the frames' `now` (app.rs's cx_now()).
fn cx_seconds(cx: &Cx) -> f64 {
    use rdil_core::TimerHost;
    cx.now_ms() / 1000.0
}

fn apply_taskbar(h: Hwnd, st: rdil_ui::taskbar::State) {
    use rdil_ui::taskbar::Mode as M;
    let mode = match st.mode {
        M::None => crate::taskbar::Mode::None,
        M::Indeterminate => crate::taskbar::Mode::Indeterminate,
        M::Normal => crate::taskbar::Mode::Normal,
        M::Paused => crate::taskbar::Mode::Paused,
        M::Error => crate::taskbar::Mode::Error,
    };
    crate::taskbar::apply(h, crate::taskbar::State { mode, value: st.value });
}

impl rdil_ui::window::WindowHost for WinHost {
    fn open(&mut self, id: WindowId, _w: &WindowState) -> SessionId {
        let mut s = self.0.borrow_mut();
        s.reqs.push(Req::Open(Owner::Window(id)));
        s.session_of(Owner::Window(id))
    }
    fn close(&mut self, id: WindowId, _w: &WindowState) {
        self.0.borrow_mut().reqs.push(Req::Close(Owner::Window(id)));
    }
    fn forget(&mut self, id: WindowId) {
        self.0.borrow_mut().reqs.push(Req::Forget(id));
    }
    fn lays_out(&self, id: WindowId, w: &WindowState) -> bool {
        w.visible && self.0.borrow().lays_out.contains(&id)
    }
    fn scale_for(&self, id: WindowId, _w: &WindowState) -> f32 {
        let s = self.0.borrow();
        let Some(sess) = s.sessions.iter().find(|x| x.0 == Owner::Window(id)).map(|x| x.1) else { return 0.0 };
        s.seen.iter().find(|x| x.0 == sess).map_or(0.0, |x| x.2)
    }
    fn changed(&mut self, id: WindowId, _w: &WindowState, what: char) {
        self.0.borrow_mut().reqs.push(Req::Changed(id, what));
    }
    fn taskbar_available(&self) -> bool {
        true
    }
    fn taskbar(&mut self, id: WindowId, state: rdil_ui::taskbar::State) {
        self.0.borrow_mut().reqs.push(Req::Taskbar(id, state));
    }
}

struct PopHost(SharedRc);

impl rdil_ui::popup::PopupHost for PopHost {
    fn open(&mut self, id: PopupId, _p: &Popup) -> SessionId {
        let mut s = self.0.borrow_mut();
        s.reqs.push(Req::Open(Owner::Popup(id)));
        s.session_of(Owner::Popup(id))
    }
    fn close(&mut self, id: PopupId, _p: &Popup) {
        self.0.borrow_mut().reqs.push(Req::Close(Owner::Popup(id)));
    }
    fn work_area(&self, session: SessionId, at: Option<Rect>) -> Option<Rect> {
        let h = self.0.borrow().hwnd_of(session);
        if h.is_null() {
            return None;
        }
        let o = w::client_to_screen(h, w::Point { x: 0, y: 0 });
        let m = match at {
            Some(r) => w::monitor_of_point(o.x + (r.x + r.w / 2.0) as i32, o.y + (r.y + r.h / 2.0) as i32)?,
            None => w::monitor_of_window(h)?,
        };
        let wa = m.work;
        Some(Rect::new((wa.left - o.x) as f32, (wa.top - o.y) as f32, wa.width() as f32, wa.height() as f32))
    }
}

/// One window of its own.
pub struct NativeWin {
    pub owner: Owner,
    pub hwnd: Hwnd,
    pub session: SessionId,
    pub fb_w: i32,
    pub fb_h: i32,
    pub dpi: i32,
    pub input: PointerInput,
    pub mouse: MouseState,
    pub touches: Touches,
    pub chars: Chars,
    pub tracking: bool,
    /// WM_MOUSELEAVE came, for its next frame
    left: bool,
    /// ...and this frame told it: one more frame is drawn
    left_fed: bool,
    pub surface: Option<Surface>,
    /// the empty item its frames are routed from
    root: Option<ItemId>,
    dl: DrawList,
    damage: DamageTracker,
    pub shown: bool,
    /// must be presented: new, resized, uncovered
    pub stale: bool,
    /// a Window's own width and height as written, dp, last seen
    declared_w: f32,
    declared_h: f32,
    /// px per dp when its place was last told to the .dil (report(); 0: not yet)
    reported_scale: f32,
    pub full: bool,
    pub sizing: bool,
    /// its system menu is up (another loop of Windows')
    menu_loop: bool,
    placement: w::Placement,
    /// what its modality disabled, to enable again
    disabled: Vec<Hwnd>,
    pub pending: u32,
    pub dead: bool,
    pub see_through: bool,
    pub appbar: crate::appbar::BarState,
}

impl NativeWin {
    fn new(owner: Owner, session: SessionId) -> NativeWin {
        NativeWin {
            owner,
            hwnd: Hwnd::NULL,
            session,
            fb_w: 0,
            fb_h: 0,
            dpi: 96,
            input: PointerInput { all_buttons: true, wheel_mods: -1, ..PointerInput::default() },
            mouse: MouseState::default(),
            touches: Touches::default(),
            chars: Chars::default(),
            tracking: false,
            left: false,
            left_fed: false,
            surface: None,
            root: None,
            dl: DrawList::new(),
            damage: DamageTracker::default(),
            shown: false,
            stale: true,
            declared_w: 0.0,
            declared_h: 0.0,
            reported_scale: 0.0,
            full: false,
            sizing: false,
            menu_loop: false,
            placement: w::Placement::default(),
            disabled: Vec::new(),
            pending: 0,
            dead: false,
            see_through: false,
            appbar: crate::appbar::BarState::default(),
        }
    }

    pub fn window(&self) -> Option<WindowId> {
        match self.owner {
            Owner::Window(id) => Some(id),
            Owner::Popup(_) => None,
        }
    }

    pub fn is_popup(&self) -> bool {
        matches!(self.owner, Owner::Popup(_))
    }
}

/// Posted to the main window: a press landed on no window of ours, so what is open over
/// the app closes (popup_mouse).
pub(crate) const DISMISS_POPUPS_MSG: u32 = w::WM_APP + 0x43;

thread_local! {
    /// The main window, for popup_mouse (the host may be busy when a press is told).
    static POPUP_MOUSE_TO: std::cell::Cell<Hwnd> = const { std::cell::Cell::new(Hwnd::NULL) };
}

/// A press on another program's window (DIL's popup_mouse_proc). Out of the hook first: it
/// has to return at once, and a popup closing is a frame's work.
fn popup_mouse(at: w::Point) {
    if !w::own_window(w::root_of(w::window_from_point(at))) {
        w::post_message(POPUP_MOUSE_TO.get(), DISMISS_POPUPS_MSG, 0, 0);
    }
}

/// The host's windows of their own, and the modal counts.
#[derive(Default)]
pub struct Natives {
    pub wins: Vec<NativeWin>,
    /// the main window's scale and DPI as the last frame had them
    pub main_scale: f32,
    pub main_dpi: i32,
    pub shared: SharedRc,
    /// how many modal Windows hold each window disabled
    held: Vec<(Hwnd, i32)>,
    pub titles_dark: bool,
    /// when a held new window is to be looked at again, or the soonest time a window's
    /// frame asked one at (seconds, the loop's clock)
    pub held_at: Option<f64>,
    /// draw()'s last run presented a window that waited for the display in the main
    /// window's place (its `pace`): the loop was held by that, and needs no hold of its own
    pub paced: bool,
}

/// The style a Window's flags ask for.
fn styles_for(flags: i32) -> (u32, u32) {
    let ty = flags & TYPE_MASK;
    let mut ex = 0;
    let mut style = if flags & FRAMELESS != 0 || ty == TYPE_POPUP || ty == TYPE_TOOLTIP || ty == TYPE_SPLASH {
        w::WS_POPUP | w::WS_BORDER
    } else if ty == TYPE_TOOL {
        ex |= w::WS_EX_TOOLWINDOW;
        w::WS_CAPTION | w::WS_SYSMENU | w::WS_THICKFRAME
    } else if ty == TYPE_DIALOG || ty == TYPE_SHEET || ty == TYPE_DRAWER {
        w::WS_CAPTION | w::WS_SYSMENU | w::WS_THICKFRAME // a dialog: no minimise, no maximise
    } else {
        w::WS_OVERLAPPEDWINDOW
    };
    if flags & FRAMELESS != 0 {
        style &= !w::WS_BORDER;
    }
    // Dil.Tool stays a tool window when frameless too: off the taskbar and Alt+Tab
    if ty == TYPE_TOOL {
        ex |= w::WS_EX_TOOLWINDOW;
    }
    if flags & STAYS_ON_TOP != 0 {
        ex |= w::WS_EX_TOPMOST;
    }
    (style, ex)
}

/// Moves a window so its client area is cw x ch px with its top-left at x, y.
pub(crate) fn place_client(h: Hwnd, mv: bool, x: i32, y: i32, size: bool, cw: i32, ch: i32) {
    let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: cw, bottom: ch }, w::style(h), w::ex_style(h));
    let mut f = w::SWP_NOZORDER | w::SWP_NOACTIVATE;
    if !mv {
        f |= w::SWP_NOMOVE;
    }
    if !size {
        f |= w::SWP_NOSIZE;
    }
    w::set_window_pos(h, 0, x + r.left, y + r.top, r.width(), r.height(), f);
}

/// Where a Window with x and y unwritten first goes: centred over the window that owns it,
/// inside that one's monitor's work area.
fn centre_over_owner(owner: Hwnd, main: Hwnd, ow: i32, oh: i32) -> (i32, i32) {
    let o = if owner.is_null() { main } else { owner };
    let own = if o.is_null() { w::Rect { left: 0, top: 0, right: 1280, bottom: 800 } } else { w::window_rect(o).unwrap_or_default() };
    let wa = w::monitor_of_point((own.left + own.right) / 2, (own.top + own.bottom) / 2).map_or(own, |m| m.work);
    let mut x = own.left + (own.width() - ow) / 2;
    let mut y = own.top + (own.height() - oh) / 2;
    if x + ow > wa.right {
        x = wa.right - ow;
    }
    if y + oh > wa.bottom {
        y = wa.bottom - oh;
    }
    (x.max(wa.left), y.max(wa.top))
}

fn written(cx: &Cx, root: Option<ItemId>) -> (Option<f32>, Option<f32>) {
    root.map_or((None, None), |r| cx.tree.written_size(r))
}

impl Natives {
    pub fn new(main: Hwnd) -> Natives {
        let shared = Rc::new(RefCell::new(Shared { main, main_scale: 1.0, ..Shared::default() }));
        Natives { wins: Vec::new(), main_scale: 1.0, main_dpi: 96, shared, held: Vec::new(), titles_dark: false, held_at: None, paced: false }
    }

    /// The hosts the runtime asks, installed on the context.
    pub fn install(&self, cx: &mut Cx) {
        rdil_ui::window::set_host(cx, Box::new(WinHost(self.shared.clone())));
        rdil_ui::popup::set_host(cx, Some(Box::new(PopHost(self.shared.clone()))));
    }

    /// The Window elements' host alone: what DIL's preview installs, where a popup stays
    /// drawn over the simulated phone (its screen) and a Window is a window of its own.
    pub fn install_windows(&self, cx: &mut Cx) {
        rdil_ui::window::set_host(cx, Box::new(WinHost(self.shared.clone())));
    }

    /// Every window of its own closed and let go of (the preview's world stopping for a
    /// reload: the class's procedure is about to go with its DLL).
    pub fn destroy_all(&mut self, cx: &mut Cx, cursors: &mut win32::Cursors) {
        for nw in &mut self.wins {
            nw.dead = true;
        }
        self.reap(cx, cursors);
    }

    pub fn find(&self, h: Hwnd) -> Option<usize> {
        if h.is_null() {
            return None;
        }
        self.wins.iter().position(|n| n.hwnd == h)
    }

    fn find_owner(&self, o: Owner) -> Option<usize> {
        self.wins.iter().position(|n| n.owner == o && !n.dead)
    }

    fn hwnd_for_state(&self, main: Hwnd, id: Option<WindowId>) -> Hwnd {
        match id {
            None => main,
            Some(i) if i == WindowId::MAIN => main,
            Some(i) => self.find_owner(Owner::Window(i)).map_or(Hwnd::NULL, |k| self.wins[k].hwnd),
        }
    }

    pub fn hwnd_for_session(&self, main: Hwnd, s: SessionId) -> Hwnd {
        if s == SessionId::MAIN {
            return main;
        }
        self.wins.iter().find(|n| !n.dead && n.session == s).map_or(Hwnd::NULL, |n| n.hwnd)
    }

    /// The scale a window is drawn at: the main window's scale times its DPI over the
    /// main window's.
    pub fn window_scale(&self, k: usize, main_scale: f32, main_dpi: i32) -> f32 {
        main_scale * self.wins[k].dpi as f32 / if main_dpi > 0 { main_dpi } else { 96 } as f32
    }

    fn native_scale(&self, cx: &Cx, k: usize, main_scale: f32, main_dpi: i32) -> f32 {
        if let Owner::Popup(pid) = self.wins[k].owner {
            let owner = rdil_ui::popup::get(cx, pid).map(|p| p.owner_session());
            if let Some(o) = owner.and_then(|s| self.wins.iter().position(|n| !n.dead && n.session == s && !n.is_popup())) {
                return self.window_scale(o, main_scale, main_dpi);
            }
            return main_scale;
        }
        self.window_scale(k, main_scale, main_dpi)
    }

    /// What the window says about a Window, read back by the .dil: where it is in dp on
    /// the desktop, its client size and visibility.
    fn report(&mut self, cx: &mut Cx, k: usize, main_scale: f32, main_dpi: i32) {
        let s = self.window_scale(k, main_scale, main_dpi);
        let nw = &mut self.wins[k];
        let Some(id) = nw.window() else { return };
        if nw.hwnd.is_null() {
            return;
        }
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        nw.reported_scale = s;
        if w::is_iconic(nw.hwnd) {
            rdil_ui::window::moved(cx, id, st.x, st.y, st.width, st.height, 3);
            return;
        }
        let rc = w::client_rect(nw.hwnd).unwrap_or_default();
        let o = w::client_to_screen(nw.hwnd, w::Point { x: 0, y: 0 });
        // not shown yet: what was asked (minimised, maximised) stays until it is on screen
        let vis = if !nw.shown && (st.visibility == 3 || st.visibility == 4) {
            st.visibility
        } else if nw.full {
            5
        } else if w::is_zoomed(nw.hwnd) {
            4
        } else {
            2
        };
        rdil_ui::window::moved(cx, id, (o.x as f32 / s).round() as i32, (o.y as f32 / s).round() as i32, (rc.width() as f32 / s).round() as i32, (rc.height() as f32 / s).round() as i32, vis);
        if let Some(st) = rdil_ui::window::state_mut(cx, id) {
            st.placed = true;
        }
    }

    // ---- modality ----

    fn hold_disabled(&mut self, k: usize, h: Hwnd) {
        if let Some(e) = self.held.iter_mut().find(|e| e.0 == h) {
            e.1 += 1;
            self.wins[k].disabled.push(h);
            return;
        }
        if !w::is_enabled(h) {
            return; // something else disabled it (a system dialog)
        }
        w::enable_window(h, false);
        self.held.push((h, 1));
        self.wins[k].disabled.push(h);
    }

    fn block_for(&mut self, cx: &Cx, main: Hwnd, k: usize) {
        let Some(id) = self.wins[k].window() else { return };
        if rdil_ui::window::state(cx, id).is_none_or(|s| s.modality == 0) {
            return;
        }
        for b in rdil_ui::window::blocked_by(cx, id) {
            let h = self.hwnd_for_state(main, Some(b));
            if !h.is_null() && h != self.wins[k].hwnd {
                self.hold_disabled(k, h);
            }
        }
    }

    fn block_new(&mut self, cx: &Cx, k: usize) {
        let Some(id) = self.wins[k].window() else { return };
        let Some(b) = rdil_ui::window::blocker(cx, id) else { return };
        if let Some(m) = self.find_owner(Owner::Window(b))
            && m != k
            && !self.wins[m].hwnd.is_null()
        {
            let h = self.wins[k].hwnd;
            self.hold_disabled(m, h);
        }
    }

    fn unblock_for(&mut self, k: usize) {
        for h in std::mem::take(&mut self.wins[k].disabled) {
            if let Some(i) = self.held.iter().position(|e| e.0 == h) {
                self.held[i].1 -= 1;
                if self.held[i].1 <= 0 {
                    self.held.remove(i);
                    if w::is_window(h) {
                        w::enable_window(h, true);
                    }
                }
            }
        }
    }

    fn forget_held(&mut self, h: Hwnd) {
        self.held.retain(|e| e.0 != h);
        for m in &mut self.wins {
            m.disabled.retain(|&x| x != h);
        }
    }

    // ---- making and taking down ----

    /// The window was made: what every one needs before its first frame.
    fn made(&mut self, cx: &mut Cx, k: usize, main: &Surface) {
        let nw = &mut self.wins[k];
        nw.dpi = w::dpi_for_window(nw.hwnd);
        let rc = w::client_rect(nw.hwnd).unwrap_or_default();
        nw.fb_w = rc.width();
        nw.fb_h = rc.height();
        nw.stale = true;
        nw.shown = false;
        // no input method until an editor in it takes focus
        w::ime_associate(nw.hwnd, false);
        if !nw.is_popup() {
            w::set_title_bar_dark(nw.hwnd, self.titles_dark);
            // drags from other apps, and ours, onto its DropAreas
            crate::drop::install(&mut cx.tree, nw.hwnd, nw.window());
        }
        let transparent = nw.is_popup() || nw.see_through;
        nw.surface = Surface::create(main, nw.hwnd, transparent);
        if nw.root.is_none() {
            nw.root = Some(cx.tree.create(rdil_ui::item::Kind::Item(rdil_ui::Container::default())));
        }
    }

    fn create_window_for(&mut self, cx: &mut Cx, k: usize, main_hwnd: Hwnd, main: &Surface, main_scale: f32, main_dpi: i32) {
        let Some(id) = self.wins[k].window() else { return };
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        let (mut style, mut ex) = styles_for(st.flags);
        if st.is_appbar() {
            // a borderless tool window over everything, which no click activates unless
            // it takes focus
            style = w::WS_POPUP;
            ex = w::WS_EX_TOOLWINDOW | w::WS_EX_TOPMOST | if st.appbar.takes_focus { 0 } else { w::WS_EX_NOACTIVATE };
            self.wins[k].see_through = st.appbar.see_through;
            if st.appbar.see_through {
                ex |= main.transparent_ex_style();
            }
        } else {
            self.wins[k].see_through = false;
        }
        let owner = if st.independent { Hwnd::NULL } else { let h = self.hwnd_for_state(main_hwnd, st.owner); if h.is_null() { main_hwnd } else { h } };
        // owned by none: a taskbar button of its own, which a tool window lacks
        if st.independent && ex & w::WS_EX_TOOLWINDOW == 0 {
            ex |= w::WS_EX_APPWINDOW;
        }
        let s = main_scale;
        let ww = if st.width > 0 { st.width } else { 640 };
        let wh = if st.height > 0 { st.height } else { 480 };
        let (cw, ch) = ((ww as f32 * s + 0.5) as i32, (wh as f32 * s + 0.5) as i32);
        let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: cw, bottom: ch }, style, ex);
        let (ow, oh) = (r.width(), r.height());
        let mut placed = st.placed;
        let (mut x, mut y) = (0, 0);
        if placed {
            x = (st.x as f32 * s).round() as i32 + r.left;
            y = (st.y as f32 * s).round() as i32 + r.top;
            // put back on a monitor that is gone, or with too little of its title bar on a
            // work area to drag: centred instead
            let probe = w::Rect { left: x, top: y, right: x + ow, bottom: y + 48 };
            let ok = w::monitor_of_point(x + ow / 2, y + 24).is_some_and(|m| {
                let i = w::Rect { left: probe.left.max(m.work.left), top: probe.top.max(m.work.top), right: probe.right.min(m.work.right), bottom: probe.bottom.min(m.work.bottom) };
                i.width() >= 48 && i.height() >= 24
            });
            if !ok {
                placed = false;
            }
        }
        if !placed {
            (x, y) = centre_over_owner(owner, main_hwnd, ow, oh);
        }
        let Some(h) = w::create_window(ex, CLASS, &st.title, style, x, y, ow, oh, owner) else {
            rdil_core::log::error("rdilapp", &format!("cannot create the Window \"{}\"", st.title));
            return;
        };
        // a UI Automation root of its own: Narrator reads what the Window shows
        #[cfg(feature = "accessibility")]
        crate::uia::attach(h, &st.title);
        self.wins[k].hwnd = h;
        // what its taskbar button was told before there was a window (its button's
        // "TaskbarButtonCreated" shows it)
        if let Owner::Window(id) = self.wins[k].owner {
            let st = rdil_ui::taskbar::current(cx, id);
            if st.mode != rdil_ui::taskbar::Mode::None {
                apply_taskbar(h, st);
            }
        }
        self.made(cx, k, main);
        // on a monitor of another scale than the one it was sized for
        let real = self.window_scale(k, main_scale, main_dpi);
        if (real - s).abs() > 0.001 {
            place_client(h, false, 0, 0, true, (ww as f32 * real + 0.5) as i32, (wh as f32 * real + 0.5) as i32);
            let rc = w::client_rect(h).unwrap_or_default();
            self.wins[k].fb_w = rc.width();
            self.wins[k].fb_h = rc.height();
            if let Some(sf) = self.wins[k].surface.as_mut() {
                sf.resize(rc.width(), rc.height());
            }
        }
        let nw = &mut self.wins[k];
        nw.declared_w = ww as f32;
        nw.declared_h = wh as f32;
        let (dw, dh) = written(cx, st.root);
        let main_s = if main_scale > 0.0 { main_scale } else { 1.0 };
        if let Some(v) = dw {
            nw.declared_w = v / main_s;
        }
        if let Some(v) = dh {
            nw.declared_h = v / main_s;
        }
        // made at the size it asked for: brought into its limits before its first frame
        nw.pending = if st.min_width | st.min_height | st.max_width | st.max_height != 0 { WANT_LIMITS } else { 0 };
        if st.docked() {
            nw.pending = 0; // the dock owns its size
            crate::appbar::dock(self, cx, k, true);
        }
        self.block_for(cx, main_hwnd, k);
        self.block_new(cx, k);
        self.report(cx, k, main_scale, main_dpi);
    }

    /// The window going, from here (its Window closed, its popup shut).
    fn destroy_native(&mut self, cx: &mut Cx, k: usize, cursors: &mut win32::Cursors) {
        self.unblock_for(k);
        let h = self.wins[k].hwnd;
        if h.is_null() {
            return;
        }
        cursors.forget(h);
        modal_frames_stop(h, SIZING_FRAME_TIMER);
        self.wins[k].sizing = false;
        self.wins[k].menu_loop = false;
        if !self.wins[k].is_popup() {
            #[cfg(feature = "accessibility")]
            crate::uia::detach(h);
            crate::drop::remove(&mut cx.tree, h);
            crate::appbar::remove(self, k);
            self.wins[k].appbar = crate::appbar::BarState::default();
            self.wins[k].see_through = false;
            if let Some(id) = self.wins[k].window()
                && let Some(st) = rdil_ui::window::state_mut(cx, id)
            {
                st.appbar.shown_part = 1.0;
                st.appbar.full_app = false;
            }
        }
        let t = cx_seconds(cx);
        let nw = &mut self.wins[k];
        nw.surface = None;
        nw.hwnd = Hwnd::NULL;
        nw.shown = false;
        nw.full = false;
        nw.tracking = false;
        nw.mouse.hovering = false;
        nw.input.changes.clear();
        let (held, session) = (nw.mouse.held, nw.session);
        nw.mouse.held = 0;
        cx.tree.use_session(session);
        if held != 0 {
            cx.tree.cancel_input(t);
        }
        self.wins[k].touches.cancel_all(t, &mut cx.tree);
        cx.tree.use_session(SessionId::MAIN);
        w::destroy_window(h);
        self.forget_held(h);
    }

    /// What the runtime asked since the last frame.
    pub fn take_requests(&mut self, cx: &mut Cx, cursors: &mut win32::Cursors) -> Vec<(Owner, bool)> {
        let reqs = std::mem::take(&mut self.shared.borrow_mut().reqs);
        let mut opened = Vec::new();
        for r in reqs {
            match r {
                Req::Open(o) => {
                    let session = self.shared.borrow_mut().session_of(o);
                    if self.find_owner(o).is_none() {
                        self.wins.push(NativeWin::new(o, session));
                    }
                    opened.push((o, true));
                }
                Req::Close(o) => {
                    if let Some(k) = self.find_owner(o) {
                        self.destroy_native(cx, k, cursors);
                        if matches!(o, Owner::Popup(_)) {
                            self.wins[k].dead = true;
                        }
                    }
                }
                Req::Forget(id) => {
                    if let Some(k) = self.find_owner(Owner::Window(id)) {
                        self.destroy_native(cx, k, cursors);
                        self.wins[k].dead = true;
                    }
                }
                Req::Taskbar(id, st) => {
                    let h = if id == WindowId::MAIN { self.shared.borrow().main } else { self.find_owner(Owner::Window(id)).map_or(Hwnd::NULL, |k| self.wins[k].hwnd) };
                    // a window not made yet: its button's "TaskbarButtonCreated" puts it back
                    if !h.is_null() {
                        apply_taskbar(h, st);
                    }
                }
                Req::Changed(id, what) => {
                    let Some(k) = self.find_owner(Owner::Window(id)) else { continue };
                    let h = self.wins[k].hwnd;
                    if h.is_null() {
                        continue;
                    }
                    let bit = match what {
                        't' => {
                            if let Some(st) = rdil_ui::window::state(cx, id) {
                                w::set_window_text(h, &st.title);
                                #[cfg(feature = "accessibility")]
                                crate::uia::attach(h, &st.title);
                            }
                            0
                        }
                        'x' => WANT_X,
                        'y' => WANT_Y,
                        'w' => WANT_W,
                        'h' => WANT_H,
                        'V' => WANT_VIS,
                        'r' => WANT_RAISE,
                        'a' => WANT_FOCUS,
                        'l' => WANT_LOWER,
                        'm' | 'n' | 'M' | 'N' => WANT_LIMITS,
                        'B' => WANT_DOCK,
                        'F' => WANT_HOLD,
                        'H' => WANT_KEEP,
                        _ => 0,
                    };
                    self.wins[k].pending |= bit;
                }
            }
        }
        self.popup_mouse_follow();
        opened
    }

    /// The windows that closed: let go of, sessions and all.
    pub fn reap(&mut self, cx: &mut Cx, cursors: &mut win32::Cursors) {
        let mut k = self.wins.len();
        while k > 0 {
            k -= 1;
            if !self.wins[k].dead {
                continue;
            }
            self.destroy_native(cx, k, cursors);
            let nw = self.wins.remove(k);
            if let Some(r) = nw.root {
                cx.tree.destroy_instance(Some(r));
            }
            cx.tree.delete_session(nw.session);
            let mut sh = self.shared.borrow_mut();
            sh.sessions.retain(|s| s.1 != nw.session);
        }
    }

    // ---- before each frame ----

    fn prepare_popup(&mut self, cx: &mut Cx, k: usize, main_hwnd: Hwnd, main: &Surface) {
        let Owner::Popup(pid) = self.wins[k].owner else { return };
        let Some(p) = rdil_ui::popup::get(cx, pid).cloned() else { return };
        if !p.opened() {
            return;
        }
        let owner = self.hwnd_for_session(main_hwnd, p.owner_session());
        let f = p.window_frame();
        if owner.is_null() || f.w <= 0.0 || f.h <= 0.0 {
            return;
        }
        let o = w::client_to_screen(owner, w::Point { x: 0, y: 0 });
        let (x, y) = (o.x + f.x.round() as i32, o.y + f.y.round() as i32);
        let (ww, hh) = (f.w.round() as i32, f.h.round() as i32);
        if self.wins[k].hwnd.is_null() {
            let mut ex = w::WS_EX_NOACTIVATE | w::WS_EX_TOOLWINDOW | main.transparent_ex_style();
            if w::ex_style(owner) & w::WS_EX_TOPMOST != 0 {
                ex |= w::WS_EX_TOPMOST;
            }
            let Some(h) = w::create_window(ex, CLASS, "", w::WS_POPUP, x, y, ww, hh, owner) else { return };
            // no rounded corners or border of DWM's: the popup's own shape is drawn
            w::set_dwm_attribute(h, 33, 1);
            w::set_dwm_attribute(h, 34, 0xFFFF_FFFE);
            self.wins[k].hwnd = h;
            self.made(cx, k, main);
            return;
        }
        let h = self.wins[k].hwnd;
        if let Some(r) = w::window_rect(h)
            && (r.left != x || r.top != y || r.width() != ww || r.height() != hh)
        {
            w::set_window_pos(h, 0, x, y, ww, hh, w::SWP_NOZORDER | w::SWP_NOACTIVATE);
        }
    }

    fn apply_visibility(&mut self, k: usize, flags: i32, vis: i32) {
        let h = self.wins[k].hwnd;
        if h.is_null() {
            return;
        }
        if vis == 5 {
            self.set_full(k, flags, true);
            w::show_window(h, w::SW_SHOW);
            return;
        }
        self.set_full(k, flags, false);
        w::show_window(h, match vis {
            4 => w::SW_SHOWMAXIMIZED,
            3 => w::SW_SHOWMINIMIZED,
            0 => w::SW_HIDE,
            _ => w::SW_SHOWNORMAL,
        });
    }

    fn set_full(&mut self, k: usize, flags: i32, on: bool) {
        let nw = &mut self.wins[k];
        if nw.hwnd.is_null() || on == nw.full {
            return;
        }
        let h = nw.hwnd;
        if on {
            if let Some(p) = w::placement(h) {
                nw.placement = p;
            }
            if let Some(m) = w::monitor_of_window(h) {
                w::set_style(h, (w::style(h) & !w::WS_OVERLAPPEDWINDOW) | w::WS_POPUP);
                let r = m.rect;
                w::set_window_pos(h, w::HWND_TOP, r.left, r.top, r.width(), r.height(), w::SWP_NOOWNERZORDER | w::SWP_FRAMECHANGED);
            }
        } else {
            let (style, _) = styles_for(flags);
            w::set_style(h, style | if w::is_visible(h) { w::WS_VISIBLE } else { 0 });
            w::set_placement(h, &nw.placement);
            w::set_window_pos(h, 0, 0, 0, 0, 0, w::SWP_NOMOVE | w::SWP_NOSIZE | w::SWP_NOZORDER | w::SWP_NOOWNERZORDER | w::SWP_FRAMECHANGED);
        }
        nw.full = on;
        nw.stale = true;
    }

    fn prepare_window(&mut self, cx: &mut Cx, k: usize, main_scale: f32, main_dpi: i32) {
        let Some(id) = self.wins[k].window() else { return };
        if self.wins[k].hwnd.is_null() {
            return;
        }
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        let s = self.window_scale(k, main_scale, main_dpi);
        // The scale moved under it with no move and no resize (Theme.desktopScale written: an
        // app's zoom setting). The window keeps its pixels, which are other dp now: told to
        // the .dil -- its x, y, width and height stayed the old scale's until the next drag
        // -- and held to its limits, which are dp.
        let nw = &mut self.wins[k];
        if nw.shown && nw.reported_scale > 0.0 && (s - nw.reported_scale).abs() > 0.0005 {
            if st.min_width | st.min_height | st.max_width | st.max_height != 0 {
                nw.pending |= WANT_LIMITS;
            }
            if nw.pending & (WANT_X | WANT_Y | WANT_W | WANT_H) == 0 {
                self.report(cx, k, main_scale, main_dpi);
            }
        }
        // A docked bar's strip is its thickness in dp: docked again at the new scale, or it
        // kept the old one's pixels.
        let nw = &mut self.wins[k];
        if st.docked() && nw.appbar.applied && (s - nw.appbar.scale).abs() > 0.0005 {
            nw.pending |= WANT_DOCK;
        }
        // its own width and height written again by the .dil: what the window is
        let main_s = if main_scale > 0.0 { main_scale } else { 1.0 };
        let (dw, dh) = written(cx, st.root);
        if let Some(v) = dw {
            let v = v / main_s;
            if (v - self.wins[k].declared_w).abs() > 0.5 {
                self.wins[k].declared_w = v;
                if let Some(m) = rdil_ui::window::state_mut(cx, id) {
                    m.width = v.round() as i32;
                }
                self.wins[k].pending |= WANT_W;
            }
        }
        if let Some(v) = dh {
            let v = v / main_s;
            if (v - self.wins[k].declared_h).abs() > 0.5 {
                self.wins[k].declared_h = v;
                if let Some(m) = rdil_ui::window::state_mut(cx, id) {
                    m.height = v.round() as i32;
                }
                self.wins[k].pending |= WANT_H;
            }
        }
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        let mut want = std::mem::take(&mut self.wins[k].pending);
        // a docked AppBarWindow's place and size are the dock's
        if st.docked() {
            want &= !(WANT_X | WANT_Y | WANT_W | WANT_H | WANT_LIMITS);
        }
        if want == 0 {
            return;
        }
        let h = self.wins[k].hwnd;
        if want & WANT_DOCK != 0 {
            if st.docked() {
                crate::appbar::dock(self, cx, k, true);
            } else {
                // floating now: off the shell's list, placed by its x, y, width and height
                crate::appbar::remove(self, k);
                self.wins[k].appbar.applied = false;
                crate::appbar::autohide_set(self, cx, k, false);
                crate::appbar::backdrop(self, cx, k);
                want |= WANT_X | WANT_Y | WANT_W | WANT_H;
            }
        }
        if want & WANT_VIS != 0 {
            self.apply_visibility(k, st.flags, st.visibility);
        }
        if want & WANT_HOLD != 0 && st.is_appbar() {
            crate::appbar::apply_hold(self, cx, k);
        }
        if want & WANT_KEEP != 0 && st.is_appbar() {
            crate::appbar::autohide_look(self, cx, k);
        }
        let full = self.wins[k].full;
        if want & (WANT_X | WANT_Y | WANT_W | WANT_H) != 0 && !full && !w::is_zoomed(h) && !w::is_iconic(h) {
            let mv = want & (WANT_X | WANT_Y) != 0;
            let size = want & (WANT_W | WANT_H) != 0;
            place_client(h, mv, (st.x as f32 * s).round() as i32, (st.y as f32 * s).round() as i32, size, (st.width.max(1) as f32 * s).round() as i32, (st.height.max(1) as f32 * s).round() as i32);
        }
        if want & WANT_RAISE != 0 {
            w::set_window_pos(h, w::HWND_TOP, 0, 0, 0, 0, w::SWP_NOMOVE | w::SWP_NOSIZE);
            w::set_foreground(h);
        }
        if want & WANT_FOCUS != 0 {
            w::set_foreground(h);
        }
        if want & WANT_LOWER != 0 {
            w::set_window_pos(h, w::HWND_BOTTOM, 0, 0, 0, 0, w::SWP_NOMOVE | w::SWP_NOSIZE | w::SWP_NOACTIVATE);
        }
        // new limits: a window already outside them is brought in
        if want & WANT_LIMITS != 0 && !full && !w::is_zoomed(h) && !w::is_iconic(h) {
            let cr = w::client_rect(h).unwrap_or_default();
            let (mut cw, mut ch) = (cr.width(), cr.height());
            if st.min_width > 0 {
                cw = cw.max((st.min_width as f32 * s).round() as i32);
            }
            if st.min_height > 0 {
                ch = ch.max((st.min_height as f32 * s).round() as i32);
            }
            if st.max_width > 0 {
                cw = cw.min((st.max_width as f32 * s).round() as i32);
            }
            if st.max_height > 0 {
                ch = ch.min((st.max_height as f32 * s).round() as i32);
            }
            if cw != cr.width() || ch != cr.height() {
                place_client(h, false, 0, 0, true, cw, ch);
            }
        }
        self.report(cx, k, main_scale, main_dpi);
    }

    /// Every window of its own made, moved and sized as asked, before the frames.
    pub fn prepare(&mut self, cx: &mut Cx, main_hwnd: Hwnd, main: &Surface, main_scale: f32, main_dpi: i32) {
        self.main_scale = main_scale;
        self.main_dpi = main_dpi;
        for k in 0..self.wins.len() {
            if self.wins[k].dead {
                continue;
            }
            match self.wins[k].owner {
                Owner::Popup(_) => self.prepare_popup(cx, k, main_hwnd, main),
                Owner::Window(id) => {
                    // made while it is up: a Window closed keeps its entry for its next
                    // show(), and was made again, empty, at the next frame (an app's
                    // settings, 2026-12-18)
                    if self.wins[k].hwnd.is_null() && rdil_ui::window::state(cx, id).is_some_and(|w| w.visible) {
                        self.create_window_for(cx, k, main_hwnd, main, main_scale, main_dpi);
                    }
                    self.prepare_window(cx, k, main_scale, main_dpi);
                }
            }
        }
        self.publish(cx, main_scale, main_dpi);
    }

    /// What the runtime's questions are answered from until the next frame.
    fn publish(&self, cx: &Cx, main_scale: f32, main_dpi: i32) {
        let mut seen = Vec::new();
        let mut lays = Vec::new();
        for (k, nw) in self.wins.iter().enumerate() {
            if nw.dead || nw.hwnd.is_null() {
                continue;
            }
            seen.push((nw.session, nw.hwnd, self.native_scale(cx, k, main_scale, main_dpi)));
            if let Some(id) = nw.window()
                && (w::is_iconic(nw.hwnd) || (nw.fb_w > 0 && nw.fb_h > 0))
            {
                lays.push(id);
            }
        }
        let mut sh = self.shared.borrow_mut();
        sh.seen = seen;
        sh.lays_out = lays;
        sh.main_scale = main_scale;
    }

    /// Each window's frame, after the main one's: built, compared with what it shows,
    /// presented when it changed. Answers whether one asked for another frame.
    ///
    /// `pace`, when not 0: the main window presented nothing this frame (nothing changed in
    /// it, or it is minimised), so the first of these that presents waits for the display
    /// in its place -- shown for `pace` refreshes, the host's frame divisor -- and
    /// `self.paced` says one did. Without it, what moved only in a window of
    /// its own was stepped by the loop's hold -- a wait of a refresh period that the
    /// system's 15.6 ms tick rounded up to two, about 32 frames a second on a 60 Hz display.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent, main_hwnd: Hwnd, main: &Surface, main_scale: f32, main_dpi: i32, now: f64, dt: f32, bg: u32, cursors: &mut win32::Cursors, pace: u32) -> bool {
        let mut next = false;
        self.paced = false;
        // not while the device is still being made: its thread wakes the loop
        if rdil_render::gpu::d3d11::device_pending() {
            return false;
        }
        self.prepare(cx, main_hwnd, main, main_scale, main_dpi);
        let (cr, cg, cb) = ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0);
        let mut k = 0;
        while k < self.wins.len() {
            let i = k;
            k += 1;
            let (dead, hwnd, fbw, fbh) = (self.wins[i].dead, self.wins[i].hwnd, self.wins[i].fb_w, self.wins[i].fb_h);
            if dead || hwnd.is_null() || self.wins[i].surface.is_none() || fbw <= 0 || fbh <= 0 || w::is_iconic(hwnd) {
                continue;
            }
            let scale = self.native_scale(cx, i, main_scale, main_dpi);
            let session = self.wins[i].session;
            // its input, into its session
            cx.tree.use_session(session);
            {
                let nw = &mut self.wins[i];
                win32::feed_pointer(&mut nw.input, &mut nw.mouse, now, &mut cx.tree);
                if nw.left {
                    nw.left = false;
                    if nw.mouse.hovering {
                        cx.tree.leave(now);
                        nw.mouse.hovering = false;
                    }
                    nw.mouse.at = (-1.0e9, -1.0e9);
                    nw.input.valid = false;
                    nw.left_fed = true;
                }
            }
            if std::mem::replace(&mut self.wins[i].left_fed, false) {
                next = true;
            }
            if self.wins[i].appbar.on {
                // an auto-hide bar: this frame's step of its slide, and whether it stays in
                // sight; on its way, the next frame steps it on
                crate::appbar::autohide_step(self, cx, i);
                crate::appbar::autohide_look(self, cx, i);
                if crate::appbar::sliding(self, i) {
                    next = true;
                }
            }
            let r = Rect::new(0.0, 0.0, fbw as f32, fbh as f32);
            let c = Ctx { scale, dt, bounds: r, px: 1.0, time: now, session };
            let root = self.wins[i].root.expect("made");
            let mut dl = std::mem::take(&mut self.wins[i].dl);
            dl.begin(rdil_render::draw::ClipRect { x0: 0.0, y0: 0.0, x1: r.w, y1: r.h });
            rdil_render::font::set_frame_scale(scale);
            screen.window_frame(cx, &c, &mut dl, root);
            rdil_render::font::flush_uploads();
            // the shape its hover pass found
            let shape = cx.tree.cursor_shape();
            cx.tree.use_session(SessionId::MAIN);
            cursors.show(hwnd, shape);
            let (wnext, wat) = cx.tree.take_frame_wants();
            next |= wnext;
            // a time it asked a frame at (a caret's blink, a delay in it): the loop's `at`
            // takes it, as DIL's draw_windows does -- dropped, it waited for whatever woke
            // the window next (2026-12-13)
            if let Some(t) = wat {
                self.held_at = Some(self.held_at.map_or(t, |a| a.min(t)));
            }
            // a Window's own UI Automation tree, and the taps a client asked of it (popups
            // are read in their opener's tree)
            #[cfg(feature = "accessibility")]
            if let Some(content) = self.wins[i].window().and_then(|id| rdil_ui::window::state(cx, id)).and_then(|s| s.root) {
                crate::uia::update(cx, hwnd, content);
                for (x, y) in crate::uia::take_taps(hwnd) {
                    let inp = &mut self.wins[i].input;
                    inp.changes.push(win32::Change { down: true, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 });
                    inp.changes.push(win32::Change { down: false, x, y, button: rdil_ui::input::LEFT_BUTTON, mods: -1 });
                    next = true;
                }
            }
            // closed by its own frame (a menu item chosen)
            if self.wins[i].dead || self.wins[i].hwnd.is_null() {
                self.wins[i].dl = dl;
                continue;
            }
            // not up yet, and the app holds new windows (hold_first_show): built, not drawn
            // or shown until the hold ends -- then drawn whole, with what it waited for
            if !self.wins[i].shown && !self.wins[i].is_popup() {
                let held = rdil_ui::window::first_show_held_ms(cx, self.wins[i].hwnd.0 as u64);
                if held > 0 {
                    self.wins[i].stale = true;
                    self.wins[i].dl = dl;
                    let t = now + f64::from(held) / 1000.0;
                    self.held_at = Some(self.held_at.map_or(t, |a| a.min(t)));
                    crate::app::start_mark(&format!("a new window held {held} ms more"));
                    continue;
                }
            }
            // not presented again when it came out as it was
            let stale = std::mem::replace(&mut self.wins[i].stale, false);
            let (changed, all) = self.wins[i].damage.frame(&dl, fbw, fbh, bg);
            // a layer or an effect may change with nothing else doing so: always drawn.
            // (Pass 0 is the screen, which every list has: asking whether there were any
            // passes at all was always true, and every window was drawn and presented
            // again at every frame.)
            let effects = dl.passes().len() > 1 || !dl.customs().is_empty();
            if !stale && !all && changed.empty() && !effects {
                self.wins[i].damage.not_shown();
                self.wins[i].dl = dl;
                self.presented(cx, i, main_scale, main_dpi);
                continue;
            }
            let sf = self.wins[i].surface.as_mut().expect("checked");
            if !sf.begin(fbw, fbh, cr, cg, cb, false) {
                self.wins[i].stale = true;
                self.wins[i].damage.reset();
                next = true;
                self.wins[i].dl = dl;
                continue;
            }
            sf.render(&dl, fbw, fbh);
            // the main window presented nothing this frame: this one waits for the display
            // in its place, the rest do not
            let sync = pace > 0 && !self.paced;
            let shown = sf.present_sync(None, sync.then_some(pace));
            self.wins[i].dl = dl;
            if !shown {
                // The device was lost here (the main window's own present finds it first,
                // when it presents): drawn again once it is made again. Before, nothing
                // asked for that frame.
                self.wins[i].stale = true;
                self.wins[i].damage.reset();
                next = true;
                continue;
            }
            if sync {
                self.paced = true;
            }
            self.presented(cx, i, main_scale, main_dpi);
        }
        rdil_render::font::set_frame_scale(main_scale);
        self.reap(cx, cursors);
        next
    }

    /// Whether one of these windows needs frames although the host's own window is
    /// minimised: an independent Window (owned by nothing, so it stays up), or one asked
    /// for and not shown yet. The host goes on building its frames then -- what a Window
    /// shows is worked out in the screen's build -- and draws only the windows; before,
    /// such a window stood still until the app's was back.
    pub fn need_frames(&self, cx: &Cx) -> bool {
        self.wins.iter().any(|nw| {
            let independent = nw.window().and_then(|id| rdil_ui::window::state(cx, id)).is_some_and(|s| s.independent);
            // not made or not shown yet (its first frame shows it), or up and not
            // minimised itself
            !nw.dead && independent && (nw.hwnd.is_null() || !nw.shown || (w::is_visible(nw.hwnd) && !w::is_iconic(nw.hwnd)))
        })
    }

    /// Shown for the first time after its first frame.
    fn presented(&mut self, cx: &mut Cx, k: usize, main_scale: f32, main_dpi: i32) {
        let nw = &mut self.wins[k];
        if nw.shown || nw.hwnd.is_null() {
            return;
        }
        nw.shown = true;
        let h = nw.hwnd;
        if nw.is_popup() {
            // shown and put on top without lifting its owner with it
            w::set_window_pos(h, w::HWND_TOP, 0, 0, 0, 0, w::SWP_NOMOVE | w::SWP_NOSIZE | w::SWP_NOACTIVATE | w::SWP_NOOWNERZORDER | w::SWP_SHOWWINDOW);
            return;
        }
        let (flags, vis) = nw.window().and_then(|id| rdil_ui::window::state(cx, id)).map_or((1, 2), |s| (s.flags, s.visibility));
        self.apply_visibility(k, flags, vis);
        self.report(cx, k, main_scale, main_dpi);
    }

    /// The bar a popup was opened from, through the popups between (a menu's submenu): None
    /// when it was opened from no bar.
    pub fn bar_of_popup(&self, cx: &Cx, popup: PopupId) -> Option<WindowId> {
        let sh = self.shared.borrow();
        let mut at = Owner::Popup(popup);
        for _ in 0..16 {
            match at {
                Owner::Popup(id) => {
                    let s = rdil_ui::popup::get(cx, id)?.owner_session();
                    at = sh.sessions.iter().find(|x| x.1 == s)?.0;
                }
                Owner::Window(id) => return rdil_ui::window::state(cx, id).is_some_and(WindowState::is_appbar).then_some(id),
            }
        }
        None
    }

    /// Whether every popup up was opened from an AppBarWindow (or from a popup of one) --
    /// none at all counts too.
    pub fn only_bar_popups(&self, cx: &Cx) -> bool {
        let up = self.shared.borrow().popups_up(&self.wins);
        up.into_iter().all(|id| self.bar_of_popup(cx, id).is_some())
    }

    /// The press watch follows the popups: on with the first, off with the last. A bar's
    /// menus are up while the app is not active, so nothing else tells of a press on
    /// another program's window.
    fn popup_mouse_follow(&self) {
        let any = self.wins.iter().any(|n| n.is_popup() && !n.dead);
        POPUP_MOUSE_TO.set(self.shared.borrow().main);
        w::watch_presses(any.then_some(popup_mouse as fn(w::Point)));
    }

    /// Every menu-like popup in a window of its own closes (the app lost the foreground,
    /// its window was moved, pressed outside its client area).
    pub fn dismiss_popups(&self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent) {
        // every popup the host was asked to show (DIL's popup_dismiss_windows looks at the
        // popups with a window session, made yet or not)
        if rdil_ui::popup::any_open(cx) {
            let c = Ctx::default();
            screen.dispatch_with(cx, &c, &mut |cx, d| rdil_ui::popup::overlay::dismiss_windows(cx, d));
        }
    }

    /// The host's Windows (not popups) and their content roots, for which screen each is on.
    pub fn window_roots(&self, cx: &Cx) -> Vec<(Hwnd, Option<ItemId>)> {
        self.wins
            .iter()
            .filter(|n| !n.dead && !n.hwnd.is_null())
            .filter_map(|n| n.window().map(|id| (n.hwnd, rdil_ui::window::state(cx, id).and_then(|s| s.root))))
            .collect()
    }

    /// The window showing the Window whose content root is `root`.
    pub fn hwnd_of_root(&self, cx: &Cx, root: ItemId) -> Hwnd {
        self.wins
            .iter()
            .filter(|n| !n.dead)
            .find(|n| n.window().and_then(|id| rdil_ui::window::state(cx, id)).and_then(|s| s.root) == Some(root))
            .map_or(Hwnd::NULL, |n| n.hwnd)
    }

    pub fn any(&self) -> bool {
        self.wins.iter().any(|n| !n.dead)
    }

    pub fn release_pointers(&mut self, cx: &mut Cx) {
        let t = cx_seconds(cx);
        for nw in &mut self.wins {
            if nw.mouse.held != 0 {
                cx.tree.use_session(nw.session);
                cx.tree.cancel_input(t);
                nw.mouse.held = 0;
            }
            nw.input.changes.clear();
            nw.input.left_down = false;
        }
        cx.tree.use_session(SessionId::MAIN);
    }

    // ---- the windows' procedure ----

    /// One message of a window of its own. `m` when it came now (its pointers readable).
    #[allow(clippy::too_many_arguments)]
    pub fn on_message(&mut self, cx: &mut Cx, k: usize, h: Hwnd, msg: u32, wp: usize, lp: isize, m: Option<&mut Msg>, main_scale: f32, main_dpi: i32, cursors: &mut win32::Cursors, dirty: &mut bool, sizing_frame: &mut Option<bool>) -> Reply {
        let popup = self.wins[k].is_popup();
        let t = cx_seconds(cx);
        let session = self.wins[k].session;
        match msg {
            w::WM_NCHITTEST => {
                // a tooltip lets the pointer through to what it describes; so does the
                // see-through room round a popup, left for its shadow
                if let Owner::Popup(pid) = self.wins[k].owner
                    && let Some(p) = rdil_ui::popup::get(cx, pid)
                {
                    if p.passive {
                        return Reply::Value(w::HTTRANSPARENT);
                    }
                    let pt = w::screen_to_client(h, w::Point { x: (lp & 0xFFFF) as u16 as i16 as i32, y: ((lp >> 16) & 0xFFFF) as u16 as i16 as i32 });
                    let (d, f) = (p.window_pad(), p.frame());
                    if (pt.x as f32) < d || (pt.y as f32) < d || pt.x as f32 >= d + f.w || pt.y as f32 >= d + f.h {
                        return Reply::Value(w::HTTRANSPARENT);
                    }
                }
            }
            // a popup never takes activation: its keys go on arriving in the window it was
            // opened from, as a native menu's do; nor does an AppBarWindow unless it says so
            w::WM_MOUSEACTIVATE | 0x024B /* WM_POINTERACTIVATE */ => {
                let bar_no_focus = self.wins[k].window().and_then(|id| rdil_ui::window::state(cx, id)).is_some_and(|s| s.is_appbar() && !s.appbar.takes_focus);
                if popup || bar_no_focus {
                    return Reply::Value(3); // MA_NOACTIVATE / PA_NOACTIVATE
                }
            }
            _ => {}
        }
        if !popup && let Some(r) = crate::appbar::message(self, cx, k, msg, wp, lp) {
            return r;
        }
        cx.tree.use_session(session);
        let r = self.on_message_in_session(cx, k, h, msg, wp, lp, m, main_scale, main_dpi, cursors, dirty, sizing_frame, popup, t);
        cx.tree.use_session(SessionId::MAIN);
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn on_message_in_session(&mut self, cx: &mut Cx, k: usize, h: Hwnd, msg: u32, wp: usize, lp: isize, m: Option<&mut Msg>, main_scale: f32, main_dpi: i32, cursors: &mut win32::Cursors, dirty: &mut bool, sizing_frame: &mut Option<bool>, popup: bool, t: f64) -> Reply {
        if let Some(m) = m.as_deref() {
            let nw = &mut self.wins[k];
            if win32::pointer_message(m, &mut nw.input) {
                if msg == w::WM_MOUSEMOVE && !nw.tracking {
                    nw.tracking = w::track_leave(h);
                }
                *dirty = true;
                return Reply::Value(0);
            }
            if win32::touch_message(m, t, &mut nw.touches, &mut cx.tree, false) {
                *dirty = true;
                return Reply::Value(0);
            }
        }
        match msg {
            w::WM_SETCURSOR => {
                if cursors.message(h, lp) {
                    return Reply::Value(1);
                }
            }
            w::WM_MOUSELEAVE => {
                self.wins[k].tracking = false;
                self.wins[k].left = true; // told in its next frame, after its moves
                *dirty = true;
                return Reply::Value(0);
            }
            w::WM_XBUTTONDOWN | w::WM_XBUTTONUP => {
                if !popup && let Some(m) = m.as_deref() && win32::back_button_message(m, &mut cx.tree) {
                    *dirty = true;
                    return Reply::Value(1);
                }
            }
            w::WM_CHAR => {
                if !popup {
                    if let Some(m) = m.as_deref() {
                        win32::char_message(m, &mut self.wins[k].chars, &mut cx.tree);
                    }
                    *dirty = true;
                    return Reply::Value(0);
                }
            }
            w::WM_KEYDOWN | w::WM_SYSKEYDOWN | w::WM_KEYUP | w::WM_SYSKEYUP => {
                if !popup {
                    if let Some(m) = m.as_deref() {
                        win32::key_message(m, &mut self.wins[k].chars, KeyOptions { back_keys: true, ..KeyOptions::default() }, &mut cx.tree);
                    }
                    *dirty = true;
                    if msg == w::WM_SYSKEYDOWN && (wp == w::VK_F4 || wp == w::VK_SPACE) {
                        return Reply::Default;
                    }
                    return Reply::Value(0);
                }
            }
            w::WM_SYSCOMMAND => {
                if wp & 0xFFF0 == w::SC_KEYMENU {
                    return Reply::Value(0);
                }
            }
            w::WM_GETMINMAXINFO => {
                // a Window's minimum and maximum size (dp) at its own scale, plus the frame
                if let (false, Some(id)) = (popup, self.wins[k].window())
                    && let Some(st) = rdil_ui::window::state(cx, id).cloned()
                    && let Some(mm) = m.and_then(|m| m.min_max())
                {
                    let s = self.window_scale(k, main_scale, main_dpi);
                    let (style, ex) = (w::style(h), w::ex_style(h));
                    if st.min_width > 0 || st.min_height > 0 {
                        let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: (st.min_width.max(1) as f32 * s + 0.5) as i32, bottom: (st.min_height.max(1) as f32 * s + 0.5) as i32 }, style, ex);
                        if st.min_width > 0 {
                            mm.min_track.x = r.width();
                        }
                        if st.min_height > 0 {
                            mm.min_track.y = r.height();
                        }
                    }
                    if st.max_width > 0 || st.max_height > 0 {
                        let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: (st.max_width.max(1) as f32 * s + 0.5) as i32, bottom: (st.max_height.max(1) as f32 * s + 0.5) as i32 }, style, ex);
                        if st.max_width > 0 {
                            mm.max_track.x = r.width();
                        }
                        if st.max_height > 0 {
                            mm.max_track.y = r.height();
                        }
                    }
                    return Reply::Value(0);
                }
            }
            w::WM_SIZE => {
                if wp != w::SIZE_MINIMIZED {
                    let (ww, hh) = ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32);
                    let nw = &mut self.wins[k];
                    if ww != nw.fb_w || hh != nw.fb_h {
                        nw.fb_w = ww;
                        nw.fb_h = hh;
                        if let Some(sf) = nw.surface.as_mut() {
                            sf.resize(ww, hh);
                        }
                    }
                    nw.stale = true;
                }
                self.report(cx, k, main_scale, main_dpi);
                *dirty = true;
                if self.wins[k].sizing && wp != w::SIZE_MINIMIZED {
                    *sizing_frame = Some(true);
                }
                return Reply::Value(0);
            }
            w::WM_ENTERSIZEMOVE => {
                self.wins[k].sizing = true;
                modal_frames_start(h, SIZING_FRAME_TIMER);
                return Reply::Value(0);
            }
            w::WM_EXITSIZEMOVE => {
                modal_frames_stop(h, SIZING_FRAME_TIMER);
                self.wins[k].sizing = false;
                *dirty = true;
                return Reply::Value(0);
            }
            // its system menu: another loop of Windows', with the same timer
            w::WM_ENTERMENULOOP => {
                self.wins[k].menu_loop = true;
                modal_frames_start(h, SIZING_FRAME_TIMER);
            }
            w::WM_EXITMENULOOP => {
                self.wins[k].menu_loop = false;
                if !self.wins[k].sizing {
                    modal_frames_stop(h, SIZING_FRAME_TIMER);
                }
                *dirty = true;
            }
            w::WM_TIMER => {
                if wp == SIZING_FRAME_TIMER {
                    // started by a press on its frame that no loop followed (or whose
                    // loop is over): done once nothing is held any more
                    if !self.wins[k].sizing && !self.wins[k].menu_loop && w::mouse_buttons_up() {
                        modal_frames_stop(h, SIZING_FRAME_TIMER);
                    } else {
                        *sizing_frame = Some(false);
                    }
                    return Reply::Value(0);
                }
                if !popup && crate::appbar::timer(self, cx, k, wp) {
                    return Reply::Value(0);
                }
            }
            w::WM_MOVE => {
                self.report(cx, k, main_scale, main_dpi);
                return Reply::Value(0);
            }
            w::WM_DPICHANGED => {
                self.wins[k].dpi = ((wp >> 16) & 0xFFFF) as i32;
                if let Some(r) = m.and_then(|m| m.dpi_rect()) {
                    w::set_window_pos(h, 0, r.left, r.top, r.width(), r.height(), w::SWP_NOZORDER | w::SWP_NOACTIVATE);
                }
                crate::appbar::redock_later(self, cx, k);
                self.wins[k].stale = true;
                *dirty = true;
                return Reply::Value(0);
            }
            w::WM_ACTIVATE => {
                if !popup {
                    win32::activate_lifecycle(cx, wp, lp, self.wins[k].window());
                }
                *dirty = true;
            }
            w::WM_KILLFOCUS => {
                let nw = &mut self.wins[k];
                if nw.mouse.held != 0 {
                    cx.tree.cancel_input(t);
                    nw.mouse.held = 0;
                }
                nw.touches.cancel_all(t, &mut cx.tree);
                *dirty = true;
            }
            w::WM_NCLBUTTONDOWN | w::WM_NCRBUTTONDOWN => {
                *dirty = true;
                // Windows holds the thread from here until it knows what the press is (a
                // drag, a click on a title bar's button): frames by the timer meanwhile,
                // where that loop dispatches it. Its handler stops it.
                if !popup {
                    modal_frames_start(h, SIZING_FRAME_TIMER);
                }
            }
            w::WM_ERASEBKGND => return Reply::Value(1),
            w::WM_PAINT => {
                if let Some(m) = m.as_deref() {
                    m.validate_paint();
                }
                self.wins[k].stale = true;
                *dirty = true;
                return Reply::Value(0);
            }
            // the close button asks the Window, whose onClosing may keep it up
            w::WM_CLOSE => {
                if let (false, Some(id)) = (popup, self.wins[k].window()) {
                    rdil_ui::window::request_close(cx, id);
                }
                *dirty = true;
                return Reply::Value(0);
            }
            // taken down by its owner going -- the app closing: nothing left to draw into
            w::WM_DESTROY => {
                modal_frames_stop(h, SIZING_FRAME_TIMER);
                self.wins[k].sizing = false;
                self.wins[k].menu_loop = false;
                self.unblock_for(k);
                self.forget_held(h);
                if !popup {
                    crate::appbar::remove(self, k);
                }
                let nw = &mut self.wins[k];
                if nw.mouse.held != 0 {
                    cx.tree.cancel_input(t);
                    nw.mouse.held = 0;
                }
                nw.touches.cancel_all(t, &mut cx.tree);
                nw.input.changes.clear();
                nw.surface = None;
                nw.hwnd = Hwnd::NULL;
                nw.shown = false;
                return Reply::Value(0);
            }
            _ => {}
        }
        Reply::Default
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A popup asked for from `from`'s frames, as the runtime leaves it.
    fn popup_from(n: &Natives, cx: &mut Cx, from: SessionId) -> (PopupId, SessionId) {
        let id = rdil_ui::popup::create(cx);
        rdil_ui::popup::claim(cx, id, from);
        let mut sh = n.shared.borrow_mut();
        sh.reqs.push(Req::Open(Owner::Popup(id)));
        (id, sh.session_of(Owner::Popup(id)))
    }

    fn window(n: &Natives, cx: &mut Cx, bar: bool) -> (WindowId, SessionId) {
        let id = rdil_ui::window::create(cx);
        if bar && let Some(s) = rdil_ui::window::state_mut(cx, id) {
            s.appbar.edge = 1;
        }
        (id, n.shared.borrow_mut().session_of(Owner::Window(id)))
    }

    #[test]
    fn a_bars_menu_is_told_from_the_apps_own() {
        let (mut cx, n) = (Cx::new(), Natives::default());
        assert!(n.only_bar_popups(&cx), "none up counts");
        let (bar, bar_session) = window(&n, &mut cx, true);
        let (menu, menu_session) = popup_from(&n, &mut cx, bar_session);
        let (sub, _) = popup_from(&n, &mut cx, menu_session);
        assert_eq!(n.bar_of_popup(&cx, menu), Some(bar));
        assert_eq!(n.bar_of_popup(&cx, sub), Some(bar), "through the menu between");
        assert!(n.only_bar_popups(&cx));
        // the main window's, beside them
        let (own, _) = popup_from(&n, &mut cx, SessionId::MAIN);
        assert_eq!(n.bar_of_popup(&cx, own), None);
        assert!(!n.only_bar_popups(&cx));
        n.shared.borrow_mut().reqs.push(Req::Close(Owner::Popup(own)));
        assert!(n.only_bar_popups(&cx), "its closing asked for is enough");
        // a Window that is no bar
        let (_, plain) = window(&n, &mut cx, false);
        popup_from(&n, &mut cx, plain);
        assert!(!n.only_bar_popups(&cx));
    }

    #[test]
    fn presses_are_watched_while_a_popup_is_up() {
        let (mut cx, mut n) = (Cx::new(), Natives::default());
        let mut cursors = win32::Cursors::default();
        let (_, s) = window(&n, &mut cx, true);
        let (menu, _) = popup_from(&n, &mut cx, s);
        assert!(!w::watching_presses());
        n.take_requests(&mut cx, &mut cursors);
        assert!(w::watching_presses());
        assert!(n.only_bar_popups(&cx), "the same once its window is made");
        n.shared.borrow_mut().reqs.push(Req::Close(Owner::Popup(menu)));
        n.take_requests(&mut cx, &mut cursors);
        assert!(!w::watching_presses());
    }
}
