//! Windows of their own (DIL's dil_desktop_windows.cpp, and dil_app_linux.cpp's
//! draw_windows): Window elements as parented toplevels, and popups -- a Menu, a ComboBox's
//! list, a ToolTip, a Dialog -- as borderless windows the display places: an xdg_popup on
//! Wayland, an override-redirect window on X11 (DIL's 2026-10-27; opaque there, no room
//! for a shadow). DIL_INLINE_POPUPS=1, or a display that cannot make them, keeps popups
//! inside the window they were opened from, as on a phone. Each window is drawn in a
//! frame of its own with its own input session (D69).
//!
//! The runtime asks through rdil_ui's `WindowHost` and `PopupHost` from inside a frame;
//! what it asks is noted on a list both sides share and done by the host after the
//! screen's frame.
//!
//! The host's display makes the windows; the preview's reload library, which has no
//! connection of its own, makes them through its shell's calls ([`ChildBoard`]). The
//! preview keeps popups inside its window, as DIL's does.

use crate::display::{ChildSpec, Display, PopupSpec, Window, WinId, now};
use rdil_render::draw::{ClipRect, DamageTracker, DrawList};
use rdil_ui::popup::{Popup, PopupId};
use rdil_ui::window::{WindowId, WindowState};
use rdil_ui::{Ctx, Cx, ItemId, Rect, SessionId};
use std::cell::RefCell;
use std::rc::Rc;

// The window flags (the window type and the hints DIL knows).
const TYPE_MASK: i32 = 0xFF;
const TYPE_DIALOG: i32 = 0x03;
const TYPE_SHEET: i32 = 0x05;
const TYPE_POPUP: i32 = 0x09;
const TYPE_TOOL: i32 = 0x0B;
const TYPE_TOOLTIP: i32 = 0x0D;
const TYPE_SPLASH: i32 = 0x0F;
const FRAMELESS: i32 = 0x800;
const STAYS_ON_TOP: i32 = 0x40000;

/// What a Window element or a popup asks of whoever has the windows: the part of
/// [`Display`] that [`Natives`] uses.
pub trait ChildBoard {
    fn create_child(&mut self, spec: &ChildSpec) -> Option<WinId>;
    fn destroy_child(&mut self, id: WinId);
    fn window(&mut self, id: WinId) -> Option<&mut Window>;
    fn set_title(&mut self, id: WinId, title: &str);
    fn move_to(&mut self, id: WinId, x: i32, y: i32);
    fn resize(&mut self, id: WinId, w: i32, h: i32);
    fn set_fullscreen(&mut self, id: WinId, on: bool);
    fn set_maximised(&mut self, id: WinId, on: bool);
    fn minimise(&mut self, id: WinId);
    fn hide(&mut self, id: WinId);
    fn show(&mut self, id: WinId);
    fn raise(&mut self, id: WinId, token: &str);
    fn set_size_limits(&mut self, id: WinId, min: (i32, i32), max: (i32, i32));
    fn show_cursor(&mut self, id: WinId, dil_shape: i32);
    fn can_draw(&mut self, id: WinId) -> bool;
    fn make_current(&mut self, id: WinId) -> bool;
    fn swap(&mut self, id: WinId) -> bool;
    /// After the windows' frames: see [`Display::release_current`].
    fn release_current(&mut self);
    /// A popup's window ([`Display::create_popup`]); None where popups stay inside.
    fn create_popup(&mut self, _spec: &PopupSpec) -> Option<WinId> {
        None
    }
    fn place_popup(&mut self, _id: WinId, _spec: &PopupSpec) {}
}

impl ChildBoard for Box<dyn Display> {
    fn create_child(&mut self, spec: &ChildSpec) -> Option<WinId> {
        (**self).create_child(spec)
    }
    fn destroy_child(&mut self, id: WinId) {
        (**self).destroy_child(id);
    }
    fn window(&mut self, id: WinId) -> Option<&mut Window> {
        (**self).window(id)
    }
    fn set_title(&mut self, id: WinId, title: &str) {
        (**self).set_title(id, title);
    }
    fn move_to(&mut self, id: WinId, x: i32, y: i32) {
        (**self).move_to(id, x, y);
    }
    fn resize(&mut self, id: WinId, w: i32, h: i32) {
        (**self).resize(id, w, h);
    }
    fn set_fullscreen(&mut self, id: WinId, on: bool) {
        (**self).set_fullscreen(id, on);
    }
    fn set_maximised(&mut self, id: WinId, on: bool) {
        (**self).set_maximised(id, on);
    }
    fn minimise(&mut self, id: WinId) {
        (**self).minimise(id);
    }
    fn hide(&mut self, id: WinId) {
        (**self).hide(id);
    }
    fn show(&mut self, id: WinId) {
        (**self).show(id);
    }
    fn raise(&mut self, id: WinId, token: &str) {
        (**self).raise(id, token);
    }
    fn set_size_limits(&mut self, id: WinId, min: (i32, i32), max: (i32, i32)) {
        (**self).set_size_limits(id, min, max);
    }
    fn show_cursor(&mut self, id: WinId, dil_shape: i32) {
        (**self).show_cursor(id, dil_shape);
    }
    fn can_draw(&mut self, id: WinId) -> bool {
        (**self).can_draw(id)
    }
    fn make_current(&mut self, id: WinId) -> bool {
        (**self).make_current(id)
    }
    fn swap(&mut self, id: WinId) -> bool {
        (**self).swap(id, None)
    }
    fn release_current(&mut self) {
        (**self).release_current();
    }
    fn create_popup(&mut self, spec: &PopupSpec) -> Option<WinId> {
        (**self).create_popup(spec)
    }
    fn place_popup(&mut self, id: WinId, spec: &PopupSpec) {
        (**self).place_popup(id, spec);
    }
}

/// The work area a popup opened from a window may cover ([`Display::work_area`]), asked
/// by the runtime from inside a frame.
pub type WorkArea = Rc<dyn Fn(WinId, Option<Rect>) -> Option<Rect>>;

/// Whose a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Window(WindowId),
    Popup(PopupId),
}

#[derive(Clone, Debug)]
enum Req {
    Open(Owner),
    Close(Owner),
    Forget(WindowId),
    Changed(WindowId, char),
}

#[derive(Default)]
struct Shared {
    reqs: Vec<Req>,
    next_session: u32,
    sessions: Vec<(Owner, SessionId)>,
    /// as the host's last frame left them: each session's window and scale
    seen: Vec<(SessionId, WinId, f32)>,
    /// the Windows whose trees are the host's to lay out
    lays_out: Vec<WindowId>,
}

impl Shared {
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

    fn win_of(&self, s: SessionId) -> Option<WinId> {
        if s == SessionId::MAIN {
            return Some(WinId::MAIN);
        }
        self.seen.iter().find(|x| x.0 == s).map(|x| x.1)
    }
}

struct WinHost(Rc<RefCell<Shared>>);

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
    /// TASKBAR_PROGRESS: one icon for the app, so the last change for any window is what
    /// shows. Nothing says whether a dock listens, so there always is one (DIL's).
    #[cfg(feature = "taskbar_progress")]
    fn taskbar_available(&self) -> bool {
        true
    }
    #[cfg(feature = "taskbar_progress")]
    fn taskbar(&mut self, _id: WindowId, state: rdil_ui::taskbar::State) {
        crate::portal::with(|s| s.launcher_progress(state));
    }
}

struct PopHost {
    shared: Rc<RefCell<Shared>>,
    work: WorkArea,
    see_through: bool,
}

impl rdil_ui::popup::PopupHost for PopHost {
    fn open(&mut self, id: PopupId, _p: &Popup) -> SessionId {
        let mut s = self.shared.borrow_mut();
        s.reqs.push(Req::Open(Owner::Popup(id)));
        s.session_of(Owner::Popup(id))
    }
    fn close(&mut self, id: PopupId, _p: &Popup) {
        self.shared.borrow_mut().reqs.push(Req::Close(Owner::Popup(id)));
    }
    fn work_area(&self, session: SessionId, at: Option<Rect>) -> Option<Rect> {
        let win = self.shared.borrow().win_of(session)?;
        (self.work)(win, at)
    }
    fn see_through(&self) -> bool {
        self.see_through
    }
}

struct NativeWin {
    owner: Owner,
    session: SessionId,
    win: Option<WinId>,
    /// the empty item its frames are routed from
    root: Option<ItemId>,
    dl: DrawList,
    damage: DamageTracker,
    shown: bool,
    stale: bool,
    /// a Window's own width and height as written, dp
    declared: (f32, f32),
    /// px per dp when its place was last told to the .dil (report(); 0: not yet)
    reported_scale: f32,
    dead: bool,
}

impl NativeWin {
    fn new(owner: Owner, session: SessionId) -> NativeWin {
        NativeWin { owner, session, win: None, root: None, dl: DrawList::new(), damage: DamageTracker::default(), shown: false, stale: true, declared: (0.0, 0.0), reported_scale: 0.0, dead: false }
    }
    fn window(&self) -> Option<WindowId> {
        match self.owner {
            Owner::Window(id) => Some(id),
            Owner::Popup(_) => None,
        }
    }
    fn is_popup(&self) -> bool {
        matches!(self.owner, Owner::Popup(_))
    }
}

/// The host's windows of their own.
#[derive(Default)]
pub struct Natives {
    wins: Vec<NativeWin>,
    shared: Rc<RefCell<Shared>>,
    /// the style's desktop factor: a Window's dp -> the display's logical px
    factor: f32,
    /// dp -> physical px on the main window's screen
    scale: f32,
    /// popups' windows are see-through round their content (Wayland's)
    see_through: bool,
    /// when a held new window is to be looked at again (the loop's clock)
    pub held_at: Option<f64>,
    /// A window's surface was drawn or destroyed by the last draw(): what the main
    /// surface's buffer holds is no longer what its age says, and its next frame is whole.
    pub drew: bool,
    /// A swap said the context is lost: the host makes a new one.
    pub lost: bool,
}

/// Whether the window `win` shows is blocked by a modal Window: a Window's that a modal
/// one blocks, or a popup's opened from such a window (DIL's input_blocked).
pub fn blocked(cx: &Cx, natives: &Natives, win: WinId) -> bool {
    let id = if win == WinId::MAIN { Some(WindowId::MAIN) } else { natives.blocking_window(cx, win) };
    id.is_some_and(|id| rdil_ui::window::blocker(cx, id).is_some())
}

impl Natives {
    /// The runtime's hosts. `popups`: the display's work area, and whether its popups'
    /// windows are see-through, when popups get windows of their own.
    pub fn install(&mut self, cx: &mut Cx, popups: Option<(WorkArea, bool)>) {
        rdil_ui::window::set_host(cx, Box::new(WinHost(self.shared.clone())));
        if let Some((work, see_through)) = popups {
            self.see_through = see_through;
            rdil_ui::popup::set_host(cx, Some(Box::new(PopHost { shared: self.shared.clone(), work, see_through })));
        }
    }

    /// Every window gone, with its tree: the preview's world before it is let go.
    pub fn destroy_all(&mut self, cx: &mut Cx, d: &mut dyn ChildBoard) {
        self.shared.borrow_mut().reqs.clear();
        for w in &mut self.wins {
            w.dead = true;
        }
        self.reap(cx, d);
    }

    /// Every window drawn again, changed or not (a new graphics context).
    pub fn all_stale(&mut self) {
        for w in &mut self.wins {
            w.stale = true;
        }
    }

    pub fn any(&self) -> bool {
        self.wins.iter().any(|w| !w.dead) || !self.shared.borrow().reqs.is_empty()
    }

    fn find(&self, o: Owner) -> Option<usize> {
        self.wins.iter().position(|w| w.owner == o && !w.dead)
    }

    fn find_win(&self, win: WinId) -> Option<usize> {
        self.wins.iter().position(|w| w.win == Some(win) && !w.dead)
    }

    /// Every display window of ours but the main one.
    pub fn display_windows(&self) -> Vec<WinId> {
        self.wins.iter().filter(|w| !w.dead).filter_map(|w| w.win).collect()
    }

    /// The Window a display window shows (None: a popup's, or none).
    pub fn window_of(&self, win: WinId) -> Option<WindowId> {
        self.find_win(win).and_then(|k| self.wins[k].window())
    }

    pub fn is_popup(&self, win: WinId) -> bool {
        self.find_win(win).is_some_and(|k| self.wins[k].is_popup())
    }

    pub fn session_of(&self, win: WinId) -> SessionId {
        if win == WinId::MAIN {
            return SessionId::MAIN;
        }
        self.find_win(win).map_or(SessionId::MAIN, |k| self.wins[k].session)
    }

    /// The window a session's frames are drawn in: the main one's, a Window's or a popup's.
    fn win_of_session(&self, s: SessionId) -> Option<WinId> {
        if s == SessionId::MAIN {
            return Some(WinId::MAIN);
        }
        self.wins.iter().find(|w| w.session == s && !w.dead).and_then(|w| w.win)
    }

    /// The Window whose blocking `win` follows: its own, or for a popup the one it was
    /// opened from (the main one's: MAIN).
    fn blocking_window(&self, cx: &Cx, win: WinId) -> Option<WindowId> {
        let k = self.find_win(win)?;
        match self.wins[k].owner {
            Owner::Window(id) => Some(id),
            Owner::Popup(pid) => {
                let s = rdil_ui::popup::get(cx, pid)?.owner_session();
                if s == SessionId::MAIN {
                    return Some(WindowId::MAIN);
                }
                self.wins.iter().find(|w| w.session == s && !w.dead).and_then(NativeWin::window)
            }
        }
    }

    fn win_of_root(&self, cx: &Cx, root: ItemId) -> Option<WinId> {
        self.wins.iter().filter(|w| !w.dead).find(|w| w.window().and_then(|id| rdil_ui::window::state(cx, id)).and_then(|s| s.root) == Some(root)).and_then(|w| w.win)
    }

    /// The display window of the Window whose content root is `root`.
    pub(crate) fn display_window(&self, cx: &Cx, root: Option<ItemId>) -> WinId {
        root.and_then(|r| self.win_of_root(cx, r)).unwrap_or(WinId::MAIN)
    }

    /// (content root, display window) of each Window, for which screen it is on.
    pub(crate) fn roots(&self, cx: &Cx) -> Vec<(ItemId, WinId)> {
        self.wins.iter().filter(|w| !w.dead).filter_map(|w| Some((rdil_ui::window::state(cx, w.window()?)?.root?, w.win?))).collect()
    }

    fn destroy_native(&mut self, cx: &mut Cx, k: usize, d: &mut dyn ChildBoard) {
        let w = &mut self.wins[k];
        if let Some(win) = w.win.take() {
            let held = d.window(win).is_some_and(|x| x.mouse.held != 0);
            cx.tree.use_session(w.session);
            if held {
                cx.tree.cancel_input(now());
            }
            cx.tree.use_session(SessionId::MAIN);
            d.destroy_child(win);
        }
        w.shown = false;
    }

    fn owner_win(&self, st: &WindowState) -> Option<WinId> {
        match st.owner {
            Some(o) if o != WindowId::MAIN => self.find(Owner::Window(o)).and_then(|k| self.wins[k].win).or(Some(WinId::MAIN)),
            _ => Some(WinId::MAIN),
        }
    }

    fn spec(&self, st: &WindowState) -> ChildSpec {
        let kind = st.flags & TYPE_MASK;
        ChildSpec {
            title: st.title.clone(),
            width: self.logical(if st.width > 0 { st.width } else { 640 }),
            height: self.logical(if st.height > 0 { st.height } else { 480 }),
            position: st.placed.then_some((self.logical(st.x), self.logical(st.y))),
            frameless: st.flags & FRAMELESS != 0 || matches!(kind, TYPE_POPUP | TYPE_TOOLTIP | TYPE_SPLASH),
            tool: matches!(kind, TYPE_TOOL | TYPE_TOOLTIP),
            dialog: matches!(kind, TYPE_DIALOG | TYPE_SHEET),
            stay_on_top: st.flags & STAYS_ON_TOP != 0,
            owner: if st.independent { None } else { self.owner_win(st) },
            independent: st.independent,
        }
    }

    /// A .dil's dp as the display's logical px.
    fn logical(&self, dp: i32) -> i32 {
        (dp as f32 * self.factor).round() as i32
    }

    fn limits(&self, d: &mut dyn ChildBoard, win: WinId, st: &WindowState) {
        d.set_size_limits(win, (self.logical(st.min_width), self.logical(st.min_height)), (self.logical(st.max_width), self.logical(st.max_height)));
    }

    /// What the runtime asked since the last frame.
    fn take_requests(&mut self, cx: &mut Cx, d: &mut dyn ChildBoard) {
        let reqs = std::mem::take(&mut self.shared.borrow_mut().reqs);
        for r in reqs {
            match r {
                Req::Open(o) => {
                    let session = self.shared.borrow_mut().session_of(o);
                    if self.find(o).is_none() {
                        self.wins.push(NativeWin::new(o, session));
                    }
                }
                Req::Close(o) => {
                    if let Some(k) = self.find(o) {
                        self.destroy_native(cx, k, d);
                        // a popup's record goes; a Window's stays for its next open
                        if matches!(o, Owner::Popup(_)) {
                            self.wins[k].dead = true;
                        }
                    }
                }
                Req::Forget(id) => {
                    if let Some(k) = self.find(Owner::Window(id)) {
                        self.destroy_native(cx, k, d);
                        self.wins[k].dead = true;
                    }
                }
                Req::Changed(id, what) => {
                    let Some(win) = self.find(Owner::Window(id)).and_then(|k| self.wins[k].win) else { continue };
                    let Some(st) = rdil_ui::window::state(cx, id).cloned() else { continue };
                    // a maximised or full-screen window keeps its size (DIL's prepare)
                    let filled = d.window(win).is_some_and(|x| x.maximised || x.fullscreen);
                    match what {
                        't' => d.set_title(win, &st.title),
                        'x' | 'y' => d.move_to(win, self.logical(st.x), self.logical(st.y)),
                        'w' | 'h' if !filled => d.resize(win, self.logical(st.width.max(1)), self.logical(st.height.max(1))),
                        'V' => apply_visibility(d, win, st.visibility),
                        'r' | 'a' => d.raise(win, ""),
                        'm' | 'n' | 'M' | 'N' => self.limits(d, win, &st),
                        _ => {}
                    }
                }
            }
        }
    }

    fn reap(&mut self, cx: &mut Cx, d: &mut dyn ChildBoard) {
        let mut k = self.wins.len();
        while k > 0 {
            k -= 1;
            if !self.wins[k].dead {
                continue;
            }
            self.destroy_native(cx, k, d);
            let w = self.wins.remove(k);
            if let Some(r) = w.root {
                cx.tree.destroy_instance(Some(r));
            }
            cx.tree.delete_session(w.session);
            self.shared.borrow_mut().sessions.retain(|s| s.1 != w.session);
        }
    }

    /// A popup's window made, or moved to where its popup now is (DIL's prepare_popup).
    fn prepare_popup(&mut self, cx: &mut Cx, k: usize, pid: PopupId, d: &mut dyn ChildBoard) {
        let Some(p) = rdil_ui::popup::get(cx, pid).cloned() else { return };
        if !p.opened() {
            return;
        }
        let frame = p.window_frame();
        // opened from a window that is not up (yet), or nowhere to go
        let Some(owner) = self.win_of_session(p.owner_session()) else { return };
        if frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        let spec = PopupSpec { owner, frame, pad: p.window_pad(), passive: p.passive };
        match self.wins[k].win {
            None => {
                let Some(win) = d.create_popup(&spec) else {
                    rdil_core::log::error("rdil", "cannot create a popup's window");
                    return;
                };
                let w = &mut self.wins[k];
                w.win = Some(win);
                w.stale = true;
                w.shown = false;
                w.damage.reset();
                if w.root.is_none() {
                    w.root = Some(cx.tree.create(rdil_ui::item::Kind::Item(rdil_ui::Container::default())));
                }
            }
            Some(win) => {
                d.place_popup(win, &spec);
                if d.window(win).is_some_and(|x| std::mem::take(&mut x.remapped)) {
                    self.wins[k].stale = true;
                    self.wins[k].damage.reset();
                }
            }
        }
    }

    /// A Window's window made, and its written size followed.
    fn prepare_window(&mut self, cx: &mut Cx, k: usize, id: WindowId, d: &mut dyn ChildBoard) {
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        if self.wins[k].win.is_none() {
            if !st.visible {
                return;
            }
            // Its root's width or height written while it was down: the size it opens
            // at. Opened again: only what changed since it was last up, so a size the
            // user left it at stays. The first time: unless it is a remembered Window,
            // which comes back as it was left.
            let mut st = st.clone();
            let (was_w, was_h) = self.wins[k].declared;
            let again = was_w > 0.0;
            if let Some(root) = st.root
                && (again || st.remember.is_empty())
            {
                let (dw, dh) = cx.tree.written_size(root);
                let to = |v: Option<f32>, was: f32| v.map(|v| v / self.scale).filter(|&v| v > 0.0 && (!again || (v - was).abs() > 0.5)).map(|v| v.round() as i32);
                let (nw, nh) = (to(dw, was_w), to(dh, was_h));
                if let Some(m) = rdil_ui::window::state_mut(cx, id) {
                    m.width = nw.unwrap_or(m.width);
                    m.height = nh.unwrap_or(m.height);
                    st = m.clone();
                }
            }
            let spec = self.spec(&st);
            let Some(win) = d.create_child(&spec) else {
                rdil_core::log::error("rdil", &format!("cannot create the Window \"{}\"", st.title));
                self.wins[k].dead = true;
                return;
            };
            if st.min_width | st.min_height | st.max_width | st.max_height != 0 {
                self.limits(d, win, &st);
            }
            let w = &mut self.wins[k];
            w.win = Some(win);
            w.shown = false;
            w.stale = true;
            w.damage.reset();
            // what the .dil declared, not the size a remembered Window comes back at
            w.declared = (spec.width as f32 / self.factor, spec.height as f32 / self.factor);
            if let Some(root) = st.root {
                let (dw, dh) = cx.tree.written_size(root);
                w.declared = (dw.map_or(w.declared.0, |v| v / self.scale), dh.map_or(w.declared.1, |v| v / self.scale));
            }
            rdil_core::log::info("rdil", &format!("Window \"{}\" opened, {}x{}", st.title, spec.width, spec.height));
            if w.root.is_none() {
                w.root = Some(cx.tree.create(rdil_ui::item::Kind::Item(rdil_ui::Container::default())));
            }
            apply_visibility(d, win, st.visibility);
            return;
        }
        let Some(win) = self.wins[k].win else { return };
        // The scale moved under it with no move and no resize (Theme.desktopScale written: an
        // app's zoom setting). The window keeps its size, which is other dp now: told to the
        // .dil below, and held to its limits, which are dp.
        let was = self.wins[k].reported_scale;
        let rescaled = self.wins[k].shown && was > 0.0 && d.window(win).is_some_and(|x| (x.scale * self.factor - was).abs() > 0.0005);
        if rescaled && st.min_width | st.min_height | st.max_width | st.max_height != 0 {
            self.limits(d, win, &st);
        }
        // its own width and height written again by the .dil: what the window is
        let (dw, dh) = st.root.map_or((None, None), |r| cx.tree.written_size(r));
        let want = (dw.map(|v| v / self.scale), dh.map(|v| v / self.scale));
        let w = &mut self.wins[k];
        let mut resize = false;
        if let Some(v) = want.0
            && (v - w.declared.0).abs() > 0.5
        {
            w.declared.0 = v;
            resize = true;
        }
        if let Some(v) = want.1
            && (v - w.declared.1).abs() > 0.5
        {
            w.declared.1 = v;
            resize = true;
        }
        let filled = d.window(win).is_some_and(|x| x.maximised || x.fullscreen);
        if resize && !filled {
            let (cw, ch) = ((w.declared.0 * self.factor).round() as i32, (w.declared.1 * self.factor).round() as i32);
            d.resize(win, cw, ch);
        } else if !resize && (rescaled || d.window(win).is_some_and(|x| x.resized)) {
            // What the window system did to it (a drag, a move, its first size on
            // screen), told to the .dil -- but not over a size the .dil has just written:
            // the report after the resize says what it got. A frame that changes nothing
            // is not drawn, so it is said here and not only after one.
            self.report(cx, k, d);
        }
    }

    /// Each window made, placed and sized as asked, before the frames.
    fn prepare(&mut self, cx: &mut Cx, d: &mut dyn ChildBoard) {
        for k in 0..self.wins.len() {
            if self.wins[k].dead {
                continue;
            }
            match self.wins[k].owner {
                Owner::Popup(pid) => self.prepare_popup(cx, k, pid, d),
                Owner::Window(id) => self.prepare_window(cx, k, id, d),
            }
        }
        // what the runtime's questions are answered from until the next frame
        let mut seen = Vec::new();
        let mut lays = Vec::new();
        for w in &self.wins {
            let Some(win) = w.win.filter(|_| !w.dead) else { continue };
            let Some(x) = d.window(win) else { continue };
            let (fw, suspended, backing) = (x.fb_w, x.suspended, x.scale);
            seen.push((w.session, win, self.native_scale(cx, w, backing)));
            // up with a size, or minimised: its tree keeps the size it had (DIL's win_lays_out)
            if let Some(id) = w.window()
                && (fw > 0 || suspended)
            {
                lays.push(id);
            }
        }
        let mut sh = self.shared.borrow_mut();
        sh.seen = seen;
        sh.lays_out = lays;
    }

    /// dp -> px in a window: its scale times the desktop factor. A popup is drawn at the
    /// scale of the window it was opened from: the main one's is the frame's own.
    fn native_scale(&self, cx: &Cx, w: &NativeWin, backing: f32) -> f32 {
        if let Owner::Popup(pid) = w.owner
            && rdil_ui::popup::get(cx, pid).is_some_and(|p| p.owner_session() == SessionId::MAIN)
        {
            return self.scale;
        }
        backing * self.factor
    }

    /// Whether the .dil wrote a size for the Window that prepare() has not applied yet
    /// (a binding that settled only in this frame): the next frame is owed (DIL's
    /// native_window_size_pending).
    fn size_pending(&self, cx: &Cx, k: usize) -> bool {
        let w = &self.wins[k];
        let Some(id) = w.window() else { return false };
        if w.dead || w.win.is_none() {
            return false;
        }
        let Some(root) = rdil_ui::window::state(cx, id).and_then(|s| s.root) else { return false };
        let (dw, dh) = cx.tree.written_size(root);
        dw.is_some_and(|v| (v / self.scale - w.declared.0).abs() > 0.5) || dh.is_some_and(|v| (v / self.scale - w.declared.1).abs() > 0.5)
    }

    /// What the window says about a Window, read back by the .dil.
    fn report(&mut self, cx: &mut Cx, k: usize, d: &mut dyn ChildBoard) {
        let Some(id) = self.wins[k].window() else { return };
        let Some(win) = self.wins[k].win else { return };
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        let Some(x) = d.window(win) else { return };
        self.wins[k].reported_scale = x.scale * self.factor;
        // not up yet: how it was asked to be is not what the window system says
        let vis = if !self.wins[k].shown {
            st.visibility
        } else if x.fullscreen {
            5
        } else if x.maximised {
            4
        } else if x.suspended {
            3
        } else {
            2
        };
        let s = (x.scale * self.factor).max(0.1);
        let (px, py) = if x.has_pos && self.wins[k].shown { ((x.x as f32 / s).round() as i32, (x.y as f32 / s).round() as i32) } else { (st.x, st.y) };
        let dp = |v: i32| (v as f32 / self.factor).round() as i32;
        rdil_ui::window::moved(cx, id, px, py, dp(x.logical_w), dp(x.logical_h), vis);
    }

    /// Shown for the first time after its first frame (DIL's native_window_presented).
    fn presented(&mut self, cx: &mut Cx, k: usize, d: &mut dyn ChildBoard) {
        let Some(win) = self.wins[k].win else { return };
        if !self.wins[k].shown {
            self.wins[k].shown = true;
            d.show(win);
            if self.wins[k].is_popup() {
                return;
            }
        }
        self.report(cx, k, d);
    }

    /// Each window's frame, after the main one's. Answers whether one asked for another.
    /// `bg` is the window colour a Window is cleared to; a popup's window is cleared to
    /// nothing where it is see-through. The display is borrowed around each use and never
    /// while the app's code runs: a frame's handlers read the clipboard and start drags,
    /// which borrow it themselves.
    #[allow(clippy::too_many_arguments)]
    pub fn draw<B: ChildBoard>(&mut self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent, display: &RefCell<B>, dt: f32, bg: u32, main_scale: f32, desktop_scale: f32) -> bool {
        let mut next = false;
        self.factor = (desktop_scale / main_scale.max(0.1)).max(0.1);
        self.scale = desktop_scale.max(0.1);
        let mut d = display.borrow_mut();
        self.take_requests(cx, &mut *d);
        self.prepare(cx, &mut *d);
        let t = now();
        // walked by index: a frame may open another
        let mut i = 0;
        while i < self.wins.len() {
            let k = i;
            i += 1;
            let Some(win) = self.wins[k].win.filter(|_| !self.wins[k].dead) else { continue };
            let input_blocked = blocked(cx, self, win);
            let Some(x) = d.window(win) else { continue };
            // The window closed itself (its close button): asked of the .dil, whose
            // onClosing may keep it up. One a modal Window blocks does not close, as a
            // disabled owner on Windows does not.
            if std::mem::take(&mut x.close_requested)
                && let Some(id) = self.wins[k].window()
                && !input_blocked
            {
                drop(d);
                rdil_ui::window::request_close(cx, id);
                d = display.borrow_mut();
                next = true;
            }
            let Some(x) = d.window(win) else { continue };
            let (fw, fh, backing) = (x.fb_w, x.fb_h, x.scale);
            if fw <= 0 || fh <= 0 || x.suspended {
                // Owed, and drawn when it is back (its configure, or its state, asks again).
                // Left set, a minimised Window had every frame of the main window's built in
                // full -- none fast -- for as long as it was down.
                if x.suspended {
                    x.wants_frame = false;
                    self.wins[k].stale = true;
                }
                continue;
            }
            // a modal Window blocks it: its presses are not heard until that one is gone
            if input_blocked {
                x.input.changes.retain(|c| !c.down);
            }
            let scale = self.native_scale(cx, &self.wins[k], backing);
            let session = self.wins[k].session;
            cx.tree.use_session(session);
            feed(x, &mut cx.tree, t);
            if !d.can_draw(win) {
                cx.tree.use_session(SessionId::MAIN);
                continue;
            }
            if let Some(x) = d.window(win) {
                x.wants_frame = false;
                x.resized = false;
            }
            let r = Rect::new(0.0, 0.0, fw as f32, fh as f32);
            let c = Ctx { scale, dt, bounds: r, px: 1.0, time: t, session };
            let root = self.wins[k].root.expect("made");
            let mut dl = std::mem::take(&mut self.wins[k].dl);
            dl.begin(ClipRect { x0: 0.0, y0: 0.0, x1: r.w, y1: r.h });
            rdil_render::font::set_frame_scale(scale);
            drop(d);
            screen.window_frame(cx, &c, &mut dl, root);
            d = display.borrow_mut();
            rdil_render::font::flush_uploads();
            let shape = cx.tree.cursor_shape();
            cx.tree.use_session(SessionId::MAIN);
            let (wnext, wat) = cx.tree.take_frame_wants();
            next |= wnext;
            // a time it asked a frame at: the loop's `at` takes it, as DIL's does (2026-12-13)
            if let Some(at) = wat {
                self.held_at = Some(self.held_at.map_or(at, |a| a.min(at)));
            }
            // its frame changed the size it declares: applied before the next frame
            if self.size_pending(cx, k) {
                next = true;
            }
            // Closed by its own frame (a menu item's onTriggered closing its popup): its
            // window is gone, and nothing more is done with it.
            if self.wins[k].dead || self.wins[k].win != Some(win) {
                self.wins[k].dl = dl;
                continue;
            }
            d.show_cursor(win, shape);
            let popup = self.wins[k].is_popup();
            // not up yet, and the app holds new windows: built, not drawn until then
            if !self.wins[k].shown && !popup {
                let held = rdil_ui::window::first_show_held_ms(cx, u64::from(win.0));
                if held > 0 {
                    self.wins[k].stale = true;
                    self.wins[k].dl = dl;
                    let at = t + f64::from(held) / 1000.0;
                    self.held_at = Some(self.held_at.map_or(at, |a| a.min(at)));
                    continue;
                }
            }
            let clear = popup && self.see_through;
            let key = if clear { 0 } else { bg };
            // What the screen shows of it is not the frame drawn last (X11: exposed, or
            // mapped again): drawn again though nothing in it changed. Only the main
            // window's was read before, and where the server keeps no contents an unchanged
            // Window stayed as the server left it.
            if d.window(win).is_some_and(|x| std::mem::take(&mut x.uncovered)) {
                self.wins[k].stale = true;
            }
            let stale = std::mem::replace(&mut self.wins[k].stale, false);
            let (changed, all) = self.wins[k].damage.frame(&dl, fw, fh, key);
            // (pass 0 is the screen, which every list has: a layer is a pass past it)
            let effects = dl.passes().len() > 1 || !dl.customs().is_empty();
            if !stale && !all && changed.empty() && !effects {
                self.wins[k].damage.not_shown();
                self.wins[k].dl = dl;
                self.presented(cx, k, &mut *d);
                continue;
            }
            if !d.make_current(win) {
                self.wins[k].stale = true;
                self.wins[k].dl = dl;
                next = true;
                continue;
            }
            let (cr, cg, cb, ca) = if clear { (0.0, 0.0, 0.0, 0.0) } else { ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0, 1.0) };
            rdil_render::gpu::gl::gl_begin(fw, fh, cr, cg, cb, ca);
            rdil_render::gpu::render(&dl, fw, fh);
            self.drew = true;
            self.wins[k].dl = dl;
            if !d.swap(win) {
                // the context is lost: the host makes a new one, and every window is owed
                // its frame (asking for the next one here drew into the lost one for good)
                self.lost = true;
                break;
            }
            self.presented(cx, k, &mut *d);
        }
        rdil_render::font::set_frame_scale(desktop_scale);
        d.release_current();
        let before = self.wins.len();
        self.reap(cx, &mut *d);
        // (a surface that went unbinds the context)
        self.drew |= self.wins.len() != before;
        next
    }

    /// Which window has the keyboard, for rdil_ui's Windows.active() (DIL's sync_active).
    /// True when the app lost the keyboard to another's while it had it: the popups in
    /// windows of their own are to close, as a native menu does (a press outside every
    /// window of ours is one no frame of ours sees).
    pub fn sync_active(&self, cx: &mut Cx, main_active: bool, d: &mut dyn ChildBoard) -> bool {
        if main_active {
            rdil_ui::window::activated(cx, Some(WindowId::MAIN));
            return false;
        }
        for w in self.wins.iter().filter(|w| !w.dead) {
            if let (Some(id), Some(win)) = (w.window(), w.win)
                && d.window(win).is_some_and(|x| x.active)
            {
                rdil_ui::window::activated(cx, Some(id));
                return false;
            }
        }
        let had = rdil_ui::window::app_active(cx);
        rdil_ui::window::activated(cx, None);
        had && self.wins.iter().any(|w| !w.dead && w.is_popup())
    }

    /// Every menu-like popup in a window of its own closes (DIL's dismiss_popup_windows):
    /// the app lost the foreground, a window of ours moved, the compositor took one down.
    pub fn dismiss_popups(cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent) {
        if rdil_ui::popup::any_open(cx) {
            let c = Ctx::default();
            screen.dispatch_with(cx, &c, &mut |cx, d| rdil_ui::popup::overlay::dismiss_windows(cx, d));
        }
    }
}

/// A window's pointer, as the tree hears it.
pub(crate) fn feed(x: &mut crate::display::Window, tree: &mut rdil_ui::item::Tree, t: f64) {
    if std::mem::take(&mut x.cancel) {
        if x.mouse.held != 0 {
            tree.cancel_input(t);
            x.mouse.held = 0;
        }
        x.input.changes.clear();
    }
    rdil_ui::desktop::feed_pointer(&mut x.input, &mut x.mouse, t, tree);
    if std::mem::take(&mut x.pointer_left) {
        if x.mouse.hovering {
            tree.leave(t);
            x.mouse.hovering = false;
        }
        x.mouse.at = (-1.0e9, -1.0e9);
        x.input.valid = false;
    }
}

fn apply_visibility(d: &mut dyn ChildBoard, win: WinId, vis: i32) {
    match vis {
        5 => d.set_fullscreen(win, true),
        4 => {
            d.set_fullscreen(win, false);
            d.set_maximised(win, true);
        }
        3 => d.minimise(win),
        0 => d.hide(win),
        _ => {
            d.set_fullscreen(win, false);
            d.set_maximised(win, false);
            d.show(win);
        }
    }
}
