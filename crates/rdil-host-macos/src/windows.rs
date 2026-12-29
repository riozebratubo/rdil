//! Windows of their own: Window elements and popups (DIL's dil_desktop_windows.cpp over
//! dil_desktop_cocoa.mm's CocoaChild, and dil_app_macos.mm's draw_windows). The Mac
//! follows the Windows model: a Menu, a ComboBox's list or a ToolTip is a child window of
//! its own (a non-activating panel), so it can reach past its window's edges; a Window
//! element is a window kept above its owner.
//!
//! The runtime asks through rdil_ui's `WindowHost` and `PopupHost` from inside a frame;
//! what it asks is noted on a list both sides share and done by the host after the
//! screen's frame, and each window is then drawn in a frame of its own with its own input
//! session (D69).

use crate::input::{WinInput, feed};
use rdil_render::draw::{ClipRect, DamageTracker, DrawList};
use rdil_sys::macos::appkit::{self as ak, ChildSpec, PopupSpec, Surface, ViewId};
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

/// Whose a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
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
    /// as the host's last frame left them: each session's view and scale
    seen: Vec<(SessionId, ViewId, f32)>,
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

    fn view_of(&self, s: SessionId) -> Option<ViewId> {
        if s == SessionId::MAIN {
            return Some(ViewId::MAIN);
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
    /// TASKBAR_PROGRESS: the Dock tile (DIL's dil_taskbar_progress_macos.mm). One icon for
    /// the app: the last change for any window is what shows.
    #[cfg(feature = "taskbar_progress")]
    fn taskbar_available(&self) -> bool {
        true
    }
    #[cfg(feature = "taskbar_progress")]
    fn taskbar(&mut self, _id: WindowId, state: rdil_ui::taskbar::State) {
        use rdil_sys::macos::dock::Mode as D;
        use rdil_ui::taskbar::Mode as M;
        let mode = match state.mode {
            M::None => D::None,
            M::Indeterminate => D::Indeterminate,
            M::Normal => D::Normal,
            M::Paused => D::Paused,
            M::Error => D::Error,
        };
        rdil_sys::macos::dock::set(mode, state.value);
    }
}

struct PopHost(Rc<RefCell<Shared>>);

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
        let v = self.0.borrow().view_of(session)?;
        let r = ak::work_area(Some(v), at.map(|r| (r.x, r.y, r.w, r.h)))?;
        Some(Rect::new(r.0, r.1, r.2, r.3))
    }
    /// A popup's window is the popup's size, with AppKit's shadow round it: room left for
    /// a shadow of rdil's would take the clicks meant for what is under it (DIL's
    /// popups_see_through, 2026-12-03).
    fn see_through(&self) -> bool {
        false
    }
}

struct NativeWin {
    owner: Owner,
    session: SessionId,
    view: Option<ViewId>,
    input: WinInput,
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
    /// an AppBarWindow's: the dp -> points factor it was last docked at (0: not yet)
    dock_k: f32,
}

impl NativeWin {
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
    /// the style's desktop factor: a Window's dp -> points
    factor: f32,
    /// dp -> px on the main window's screen
    scale: f32,
    pub surface: Surface,
    /// when a held new window is to be looked at again (the loop's clock)
    pub held_at: Option<f64>,
}

/// Whether the window `view` shows is blocked by a modal Window.
pub fn blocked(cx: &Cx, natives: &Natives, view: ViewId) -> bool {
    let id = if view == ViewId::MAIN { Some(WindowId::MAIN) } else { natives.window_of(view) };
    id.is_some_and(|id| rdil_ui::window::blocker(cx, id).is_some())
}

impl Natives {
    pub fn new(surface: Surface) -> Natives {
        Natives { surface, ..Natives::default() }
    }

    pub fn install(&self, cx: &mut Cx, popups: bool) {
        rdil_ui::window::set_host(cx, Box::new(WinHost(self.shared.clone())));
        if popups {
            rdil_ui::popup::set_host(cx, Some(Box::new(PopHost(self.shared.clone()))));
        }
    }

    pub fn any(&self) -> bool {
        self.wins.iter().any(|w| !w.dead) || !self.shared.borrow().reqs.is_empty()
    }

    fn find(&self, o: Owner) -> Option<usize> {
        self.wins.iter().position(|w| w.owner == o && !w.dead)
    }

    fn find_view(&self, v: ViewId) -> Option<usize> {
        self.wins.iter().position(|w| w.view == Some(v) && !w.dead)
    }

    pub fn views(&self) -> Vec<ViewId> {
        self.wins.iter().filter(|w| !w.dead).filter_map(|w| w.view).collect()
    }

    /// The Window a view shows (None: a popup's, or none).
    pub fn window_of(&self, v: ViewId) -> Option<WindowId> {
        self.find_view(v).and_then(|k| self.wins[k].window())
    }

    pub fn session_of(&self, v: ViewId) -> SessionId {
        if v == ViewId::MAIN {
            return SessionId::MAIN;
        }
        self.find_view(v).map_or(SessionId::MAIN, |k| self.wins[k].session)
    }

    pub fn is_popup(&self, v: ViewId) -> bool {
        self.find_view(v).is_some_and(|k| self.wins[k].is_popup())
    }

    pub fn input(&mut self, v: ViewId) -> Option<&mut WinInput> {
        let k = self.find_view(v)?;
        Some(&mut self.wins[k].input)
    }

    /// The view of the Window whose content root is `root`.
    pub fn view_of_root(&self, cx: &Cx, root: Option<ItemId>) -> ViewId {
        root.and_then(|r| self.wins.iter().filter(|w| !w.dead).find(|w| w.window().and_then(|id| rdil_ui::window::state(cx, id)).and_then(|s| s.root) == Some(r)).and_then(|w| w.view)).unwrap_or(ViewId::MAIN)
    }

    /// (content root, view) of each Window, for which screen it is on.
    pub fn roots(&self, cx: &Cx) -> Vec<(ItemId, ViewId)> {
        self.wins.iter().filter(|w| !w.dead).filter_map(|w| Some((rdil_ui::window::state(cx, w.window()?)?.root?, w.view?))).collect()
    }

    /// A Window's content root (for a drop on its window).
    pub fn content_root(&self, cx: &Cx, v: ViewId) -> Option<ItemId> {
        self.window_of(v).and_then(|id| rdil_ui::window::state(cx, id)).and_then(|s| s.root)
    }

    fn logical(&self, dp: i32) -> i32 {
        (dp as f32 * self.factor).round() as i32
    }

    fn owner_view(&self, st: &WindowState) -> Option<ViewId> {
        match st.owner {
            Some(o) if o != WindowId::MAIN => self.find(Owner::Window(o)).and_then(|k| self.wins[k].view),
            _ => None,
        }
    }

    fn spec(&self, st: &WindowState) -> ChildSpec {
        let kind = st.flags & TYPE_MASK;
        ChildSpec {
            title: st.title.clone(),
            width: self.logical(if st.width > 0 { st.width } else { 640 }),
            height: self.logical(if st.height > 0 { st.height } else { 480 }),
            placed: st.placed.then_some((self.logical(st.x), self.logical(st.y))),
            frameless: st.flags & FRAMELESS != 0 || matches!(kind, TYPE_POPUP | TYPE_TOOLTIP | TYPE_SPLASH),
            tool: matches!(kind, TYPE_TOOL | TYPE_TOOLTIP),
            dialog: matches!(kind, TYPE_DIALOG | TYPE_SHEET),
            stay_on_top: st.flags & STAYS_ON_TOP != 0,
            owner: if st.independent || st.is_appbar() { None } else { self.owner_view(st) },
            independent: st.independent,
            appbar: st.is_appbar(),
            appbar_takes_focus: st.appbar.takes_focus,
        }
    }

    fn limits(&self, v: ViewId, st: &WindowState) {
        ak::set_size_limits(v, (self.logical(st.min_width), self.logical(st.min_height)), (self.logical(st.max_width), self.logical(st.max_height)));
    }

    fn destroy_native(&mut self, cx: &mut Cx, k: usize) {
        let w = &mut self.wins[k];
        if let Some(v) = w.view.take() {
            if w.input.mouse.held != 0 {
                cx.tree.use_session(w.session);
                cx.tree.cancel_input(ak::now());
                cx.tree.use_session(SessionId::MAIN);
            }
            w.input = WinInput::default();
            ak::destroy(v);
        }
        w.shown = false;
    }

    /// Every window gone, with its tree (the preview's world before it is let go).
    pub fn destroy_all(&mut self, cx: &mut Cx) {
        self.shared.borrow_mut().reqs.clear();
        for w in &mut self.wins {
            w.dead = true;
        }
        self.reap(cx);
    }

    fn take_requests(&mut self, cx: &mut Cx) {
        let reqs = std::mem::take(&mut self.shared.borrow_mut().reqs);
        for r in reqs {
            match r {
                Req::Open(o) => {
                    let session = self.shared.borrow_mut().session_of(o);
                    if self.find(o).is_none() {
                        self.wins.push(NativeWin { owner: o, session, view: None, input: WinInput::default(), root: None, dl: DrawList::new(), damage: DamageTracker::default(), shown: false, stale: true, declared: (0.0, 0.0), reported_scale: 0.0, dead: false, dock_k: 0.0 });
                    }
                }
                Req::Close(o) => {
                    if let Some(k) = self.find(o) {
                        self.destroy_native(cx, k);
                        if matches!(o, Owner::Popup(_)) {
                            self.wins[k].dead = true;
                        }
                    }
                }
                Req::Forget(id) => {
                    if let Some(k) = self.find(Owner::Window(id)) {
                        self.destroy_native(cx, k);
                        self.wins[k].dead = true;
                    }
                }
                Req::Changed(id, what) => {
                    let Some(k) = self.find(Owner::Window(id)) else { continue };
                    let Some(v) = self.wins[k].view else { continue };
                    let Some(st) = rdil_ui::window::state(cx, id).cloned() else { continue };
                    // docked, a bar is where its dock puts it: the .dil's place and size are not heard
                    let docked = st.docked() && st.appbar.docked_w > 0;
                    match what {
                        't' => ak::set_title(v, &st.title),
                        'B' | 'F' => {
                            self.apply_dock(cx, k, id);
                        }
                        'x' | 'y' if !docked => ak::move_to(v, self.logical(st.x), self.logical(st.y)),
                        'w' | 'h' if !docked => ak::resize(v, self.logical(st.width.max(1)), self.logical(st.height.max(1))),
                        'V' => apply_visibility(v, st.visibility),
                        'r' | 'a' => ak::raise(v),
                        'm' | 'n' | 'M' | 'N' => self.limits(v, &st),
                        _ => {}
                    }
                }
            }
        }
    }

    fn reap(&mut self, cx: &mut Cx) {
        let mut k = self.wins.len();
        while k > 0 {
            k -= 1;
            if !self.wins[k].dead {
                continue;
            }
            self.destroy_native(cx, k);
            let w = self.wins.remove(k);
            if let Some(r) = w.root {
                cx.tree.destroy_instance(Some(r));
            }
            cx.tree.delete_session(w.session);
            self.shared.borrow_mut().sessions.retain(|s| s.1 != w.session);
        }
    }

    fn popup_spec(&self, cx: &Cx, p: &Popup) -> Option<PopupSpec> {
        let f = p.window_frame();
        if f.w <= 0.0 || f.h <= 0.0 {
            return None;
        }
        let owner = self.shared.borrow().view_of(p.owner_session()).or_else(|| (p.owner_session() == SessionId::MAIN).then_some(ViewId::MAIN))?;
        let _ = cx;
        Some(PopupSpec { owner: Some(owner), x: f.x, y: f.y, w: f.w, h: f.h, pad: p.window_pad(), passive: p.passive })
    }

    fn prepare_popup(&mut self, cx: &mut Cx, k: usize, pid: PopupId) {
        let Some(p) = rdil_ui::popup::get(cx, pid).cloned() else { return };
        if !p.opened() {
            return;
        }
        let Some(spec) = self.popup_spec(cx, &p) else { return };
        match self.wins[k].view {
            None => {
                let Some(v) = ak::create_popup(&spec, self.surface) else {
                    rdil_core::log::error("rdil", "cannot create a popup's window");
                    return;
                };
                let w = &mut self.wins[k];
                w.view = Some(v);
                w.stale = true;
                w.shown = false;
                w.damage.reset();
                if w.root.is_none() {
                    w.root = Some(cx.tree.create(rdil_ui::item::Kind::Item(rdil_ui::Container::default())));
                }
            }
            Some(v) => ak::place_popup(v, &spec),
        }
    }

    fn prepare_window(&mut self, cx: &mut Cx, k: usize, id: WindowId) {
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        if self.wins[k].view.is_none() {
            if !st.visible {
                return;
            }
            // its root's width or height written while it was down: the size it opens at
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
            let Some(v) = ak::create_child(&spec, self.surface) else {
                rdil_core::log::error("rdil", &format!("cannot create the Window \"{}\"", st.title));
                self.wins[k].dead = true;
                return;
            };
            if st.min_width | st.min_height | st.max_width | st.max_height != 0 {
                self.limits(v, &st);
            }
            let w = &mut self.wins[k];
            w.view = Some(v);
            w.shown = false;
            w.stale = true;
            w.damage.reset();
            w.declared = (spec.width as f32 / self.factor, spec.height as f32 / self.factor);
            if let Some(root) = st.root {
                let (dw, dh) = cx.tree.written_size(root);
                w.declared = (dw.map_or(w.declared.0, |v| v / self.scale), dh.map_or(w.declared.1, |v| v / self.scale));
            }
            rdil_core::log::info("rdil", &format!("Window \"{}\" opened, {}x{}", st.title, spec.width, spec.height));
            if w.root.is_none() {
                w.root = Some(cx.tree.create(rdil_ui::item::Kind::Item(rdil_ui::Container::default())));
            }
            if st.is_appbar() {
                self.apply_dock(cx, k, id);
            }
            return;
        }
        let Some(v) = self.wins[k].view else { return };
        if st.is_appbar() && (ak::dock_stale(v) || (self.wins[k].dock_k > 0.0 && (self.factor - self.wins[k].dock_k).abs() > 1e-4)) {
            self.apply_dock(cx, k, id);
        }
        if st.docked() && st.appbar.docked_w > 0 {
            return;
        }
        // The scale moved under it with no move and no resize (Theme.desktopScale written: an
        // app's zoom setting). The window keeps its size, which is other dp now: told to the
        // .dil below, and held to its limits, which are dp.
        let was = self.wins[k].reported_scale;
        let rescaled = self.wins[k].shown && was > 0.0 && ak::state(v, |s| s.scale).is_some_and(|b| (b * self.factor - was).abs() > 0.0005);
        if rescaled && st.min_width | st.min_height | st.max_width | st.max_height != 0 {
            self.limits(v, &st);
        }
        // its own width and height written again by the .dil: what the window is
        let (dw, dh) = st.root.map_or((None, None), |r| cx.tree.written_size(r));
        let want = (dw.map(|x| x / self.scale), dh.map(|x| x / self.scale));
        let w = &mut self.wins[k];
        let mut resize = false;
        if let Some(x) = want.0
            && (x - w.declared.0).abs() > 0.5
        {
            w.declared.0 = x;
            resize = true;
        }
        if let Some(x) = want.1
            && (x - w.declared.1).abs() > 0.5
        {
            w.declared.1 = x;
            resize = true;
        }
        if resize {
            let (cw, ch) = ((w.declared.0 * self.factor).round() as i32, (w.declared.1 * self.factor).round() as i32);
            ak::resize(v, cw, ch);
        } else if rescaled {
            self.report(cx, k);
        }
    }

    /// Each window made, placed and sized as asked, before the frames.
    fn prepare(&mut self, cx: &mut Cx) {
        for k in 0..self.wins.len() {
            if self.wins[k].dead {
                continue;
            }
            match self.wins[k].owner {
                Owner::Popup(pid) => self.prepare_popup(cx, k, pid),
                Owner::Window(id) => self.prepare_window(cx, k, id),
            }
        }
        // what the runtime's questions are answered from until the next frame
        let mut seen = Vec::new();
        let mut lays = Vec::new();
        for w in &self.wins {
            let Some(v) = w.view.filter(|_| !w.dead) else { continue };
            let Some((fw, scale)) = ak::state(v, |s| (s.fb_w, s.scale)) else { continue };
            let k = self.native_scale(cx, w, scale);
            seen.push((w.session, v, k));
            if let Some(id) = w.window()
                && fw > 0
            {
                lays.push(id);
            }
        }
        let mut sh = self.shared.borrow_mut();
        sh.seen = seen;
        sh.lays_out = lays;
    }

    /// dp -> px in a window: its backing scale times the desktop factor; a popup's is its
    /// owner's.
    fn native_scale(&self, cx: &Cx, w: &NativeWin, backing: f32) -> f32 {
        if let Owner::Popup(pid) = w.owner
            && let Some(o) = rdil_ui::popup::get(cx, pid).map(|p| p.owner_session())
            && o == SessionId::MAIN
        {
            return self.scale;
        }
        backing * self.factor
    }

    /// An AppBarWindow docked, and what its dock says written back to the control (DIL's
    /// apply_dock). True: docked, so its place and size are the dock's and not the .dil's.
    fn apply_dock(&mut self, cx: &mut Cx, k: usize, id: WindowId) -> bool {
        let Some(v) = self.wins[k].view else { return false };
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return false };
        if !st.docked() {
            return false;
        }
        let f = self.factor;
        let t = ((st.appbar.thickness * f).round() as i32).max(1);
        let Some(d) = ak::dock(v, st.appbar.edge, t, st.appbar.hide_for_full, &st.appbar.screen) else { return false };
        self.wins[k].dock_k = f;
        let dp = |x: i32| (x as f32 / f).round() as i32;
        if let Some(m) = rdil_ui::window::state_mut(cx, id) {
            m.appbar.full_app = d.full_app;
            m.appbar.docked_x = dp(d.x);
            m.appbar.docked_y = dp(d.y);
            m.appbar.docked_w = dp(d.w);
            m.appbar.docked_h = dp(d.h);
        }
        rdil_ui::window::appbar_changed(cx, id);
        true
    }

    /// What the window says about a Window, read back by the .dil.
    fn report(&mut self, cx: &mut Cx, k: usize) {
        let Some(id) = self.wins[k].window() else { return };
        let Some(v) = self.wins[k].view else { return };
        let Some(st) = rdil_ui::window::state(cx, id).cloned() else { return };
        let Some(x) = ak::state(v, |s| s.clone()) else { return };
        self.wins[k].reported_scale = x.scale * self.factor;
        let vis = if x.fullscreen {
            5
        } else if x.suspended && !ak::is_visible(v) {
            3
        } else if x.maximised {
            4
        } else {
            2
        };
        let s = (x.scale * self.factor).max(0.1);
        let (px, py) = if x.has_pos { ((x.x as f32 / s).round() as i32, (x.y as f32 / s).round() as i32) } else { (st.x, st.y) };
        let dp = |v: i32| (v as f32 / self.factor).round() as i32;
        rdil_ui::window::moved(cx, id, px, py, dp(x.logical_w), dp(x.logical_h), vis);
    }

    /// Each window's frame, after the main one's. Answers whether one asked for another.
    /// `bg` is the window colour a Window is cleared to (a popup's is see-through).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent, dt: f32, bg: u32, main_backing: f32, desktop_scale: f32, metal: bool) -> bool {
        let mut next = false;
        self.factor = (desktop_scale / main_backing.max(0.1)).max(0.1);
        self.scale = desktop_scale.max(0.1);
        self.take_requests(cx);
        self.prepare(cx);
        let t = ak::now();
        let mut i = 0;
        while i < self.wins.len() {
            let k = i;
            i += 1;
            let Some(v) = self.wins[k].view.filter(|_| !self.wins[k].dead) else { continue };
            let Some(x) = ak::state(v, |s| {
                let close = std::mem::take(&mut s.close_requested);
                (close, s.fb_w, s.fb_h, s.scale, s.suspended)
            }) else {
                continue;
            };
            let (close, fw, fh, backing, suspended) = x;
            if close && let Some(id) = self.wins[k].window() {
                rdil_ui::window::request_close(cx, id);
                next = true;
            }
            if fw <= 0 || fh <= 0 || suspended {
                continue;
            }
            let scale = self.native_scale(cx, &self.wins[k], backing);
            let session = self.wins[k].session;
            cx.tree.use_session(session);
            feed(&mut self.wins[k].input, &mut cx.tree, t);
            ak::state(v, |s| {
                s.wants_frame = false;
                s.resized = false;
            });
            let r = Rect::new(0.0, 0.0, fw as f32, fh as f32);
            let c = Ctx { scale, dt, bounds: r, px: 1.0, time: t, session };
            let root = self.wins[k].root.expect("made");
            let mut dl = std::mem::take(&mut self.wins[k].dl);
            dl.begin(ClipRect { x0: 0.0, y0: 0.0, x1: r.w, y1: r.h });
            rdil_render::font::set_frame_scale(scale);
            screen.window_frame(cx, &c, &mut dl, root);
            rdil_render::font::flush_uploads();
            let shape = cx.tree.cursor_shape();
            cx.tree.use_session(SessionId::MAIN);
            if ak::state(v, |s| s.pointer_inside).unwrap_or(false) {
                ak::set_cursor(shape);
            }
            let (wnext, wat) = cx.tree.take_frame_wants();
            next |= wnext;
            // a time it asked a frame at: the loop's `at` takes it, as DIL's does (2026-12-13)
            if let Some(at) = wat {
                self.held_at = Some(self.held_at.map_or(at, |a| a.min(at)));
            }
            // closed by its own frame (a menu item chosen)
            if self.wins[k].dead || self.wins[k].view.is_none() {
                self.wins[k].dl = dl;
                continue;
            }
            let popup = self.wins[k].is_popup();
            // not up yet, and the app holds new windows: built, not drawn until then
            if !self.wins[k].shown && !popup {
                let held = rdil_ui::window::first_show_held_ms(cx, u64::from(v.0));
                if held > 0 {
                    self.wins[k].stale = true;
                    self.wins[k].dl = dl;
                    let at = t + f64::from(held) / 1000.0;
                    self.held_at = Some(self.held_at.map_or(at, |a| a.min(at)));
                    continue;
                }
            }
            let stale = std::mem::replace(&mut self.wins[k].stale, false);
            let key = if popup { 0 } else { bg };
            let (changed, all) = self.wins[k].damage.frame(&dl, fw, fh, key);
            // (pass 0 is the screen, which every list has: a layer is a pass past it)
            let effects = dl.passes().len() > 1 || !dl.customs().is_empty();
            if !stale && !all && changed.empty() && !effects {
                self.wins[k].damage.not_shown();
                self.wins[k].dl = dl;
                self.presented(cx, k);
                continue;
            }
            let (cr, cg, cb, ca) = if popup { (0.0, 0.0, 0.0, 0.0) } else { ((bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0, 1.0) };
            if !crate::app::frame_begin(v, metal, fw, fh, (cr, cg, cb, ca)) {
                self.wins[k].stale = true;
                self.wins[k].dl = dl;
                next = true;
                continue;
            }
            rdil_render::gpu::render(&dl, fw, fh);
            crate::app::shoot_window(k, fw, fh);
            crate::app::frame_end(v, metal);
            if popup {
                // AppKit casts a see-through window's shadow from what it last showed
                ak::invalidate_shadow_later(v);
            }
            self.wins[k].dl = dl;
            self.presented(cx, k);
        }
        rdil_render::font::set_frame_scale(desktop_scale);
        self.reap(cx);
        next
    }

    /// Shown for the first time after its first frame.
    fn presented(&mut self, cx: &mut Cx, k: usize) {
        let w = &mut self.wins[k];
        let Some(v) = w.view else { return };
        if !w.shown {
            w.shown = true;
            if w.is_popup() {
                ak::show(v);
                return;
            }
            let vis = w.window().and_then(|id| rdil_ui::window::state(cx, id)).map_or(2, |s| s.visibility);
            apply_visibility(v, vis);
        }
        self.report(cx, k);
    }

    /// Which window has the keyboard, for rdil_ui's Windows.active() (DIL's sync_active).
    /// True when the app lost the keyboard to another's while it had it: the popups in
    /// windows of their own are to close, as a native menu does.
    pub fn sync_active(&self, cx: &mut Cx, main_active: bool) -> bool {
        if main_active {
            rdil_ui::window::activated(cx, Some(WindowId::MAIN));
            return false;
        }
        for w in self.wins.iter().filter(|w| !w.dead) {
            if let (Some(id), Some(v)) = (w.window(), w.view)
                && ak::state(v, |s| s.active).unwrap_or(false)
            {
                rdil_ui::window::activated(cx, Some(id));
                return false;
            }
        }
        let had = rdil_ui::window::app_active(cx);
        rdil_ui::window::activated(cx, None);
        had
    }

    /// Every menu-like popup in a window of its own closes (the app lost the foreground,
    /// its window moved, a press outside the app).
    pub fn dismiss_popups(&self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent) {
        if rdil_ui::popup::any_open(cx) {
            let c = Ctx::default();
            screen.dispatch_with(cx, &c, &mut |cx, d| rdil_ui::popup::overlay::dismiss_windows(cx, d));
        }
    }
}

fn apply_visibility(v: ViewId, vis: i32) {
    match vis {
        5 => {
            ak::show(v);
            ak::set_fullscreen(v, true);
        }
        4 => {
            ak::set_fullscreen(v, false);
            ak::show(v);
            ak::set_zoomed(v, true);
        }
        3 => ak::miniaturize(v),
        0 => ak::order_out(v),
        _ => {
            ak::set_fullscreen(v, false);
            ak::set_zoomed(v, false);
            ak::show(v);
        }
    }
}
