//! Windows as values (dil_window.h / .cpp), and `Windows`, the registry that looks across
//! them (dil_windows.h): `property Window w`, ownership and modality, focus,
//! requests, remembering, and the layout of the windows no host lays out.
//!
//! There is the app's own window -- on a phone, the screen -- and one for each Window
//! element. A Window is named by its value, the root item of its control; None is the
//! app's own. The states are the context's (as popups are), named by a [`WindowId`] where
//! DIL has a `WindowState*` found by the control's address. ApplicationWindow's header,
//! footer and menu bar are the control's own layout, not the runtime's.
//!
//! DIL's `close_request` and `ask` function pointers are [`Fire`]s: a close button is
//! [`request_close`], and what [`ask`] wants arrives as the one number of an [`Args::Call`], the
//! [`Ask`] bits. Both reach the screen at the top of the next routing. DIL's `WindowHost`,
//! window hook and first-show placer are one trait, [`WindowHost`] (hosts are R9).
//!
//! DIL remembers destroyed Windows' roots so a value kept past its Window reads nothing's
//! window; an [`ItemId`] is generational, so a stale one simply names no item.

use crate::cx::Cx;
use rdil_render::draw::DrawList;
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Tree};
use crate::popup::PopupId;
use crate::screen;
use crate::settings;
use crate::values::{Ctx, Rect};
use rdil_core::TimerHost;

/// Visibility numbers.
pub const WINDOWED: i32 = 2;
pub const MINIMIZED: i32 = 3;
pub const MAXIMIZED: i32 = 4;
pub const FULL_SCREEN: i32 = 5;

/// A Window element's state. The app's own is [`WindowId::MAIN`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowId(u32);

impl WindowId {
    pub const MAIN: WindowId = WindowId(0);
}

/// An AppBarWindow's dock edge: Windows' ABE_* numbers.
pub mod edge {
    pub const LEFT: i32 = 0;
    pub const TOP: i32 = 1;
    pub const RIGHT: i32 = 2;
    pub const BOTTOM: i32 = 3;
    pub const FLOATING: i32 = 4;
}

/// An AppBarWindow's dock, written by its control before it opens and again, with
/// `request(.., 'B')`, when it changes. `edge` < 0: a plain Window.
#[derive(Clone, Debug, PartialEq)]
pub struct AppBar {
    pub edge: i32,
    /// dp across the edge
    pub thickness: f32,
    /// the screen's work area gives up the strip
    pub reserve: bool,
    /// steps aside for a full-screen app on its screen
    pub hide_for_full: bool,
    /// clicks activate it
    pub takes_focus: bool,
    /// docked only: steps off its edge while the pointer is not on it
    pub auto_hide: bool,
    pub hold_shown: bool,
    pub hide_delay_ms: i32,
    pub slide_ms: i32,
    pub hidden_strip: f32,
    pub see_through: bool,
    /// 0 nothing, 1 a blur, 2 acrylic
    pub backdrop: i32,
    /// the screen it docks on, by name; empty: the one the window is on
    pub screen: String,
    // said back by the host, which then calls appbar_changed()
    pub full_app: bool,
    pub shown_part: f32,
    pub docked_x: i32,
    pub docked_y: i32,
    pub docked_w: i32,
    pub docked_h: i32,
    pub on_changed: Option<Fire>,
}

impl Default for AppBar {
    fn default() -> AppBar {
        AppBar { edge: -1, thickness: 40.0, reserve: true, hide_for_full: true, takes_focus: false, auto_hide: false, hold_shown: false, hide_delay_ms: 400, slide_ms: 160, hidden_strip: 2.0, see_through: false, backdrop: 0, screen: String::new(), full_app: false, shown_part: 1.0, docked_x: 0, docked_y: 0, docked_w: 0, docked_h: 0, on_changed: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    /// what the window shows: None for the app's own, which shows the screen
    pub root: Option<ItemId>,
    pub x: i32,
    pub y: i32,
    /// dp; the app's own reads the screen's while 0
    pub width: i32,
    pub height: i32,
    pub visibility: i32,
    /// how small or large the user may drag it, dp; 0 is no limit
    pub min_width: i32,
    pub min_height: i32,
    pub max_width: i32,
    pub max_height: i32,
    pub title: String,
    pub visible: bool,
    /// Window flags
    pub flags: i32,
    /// Dil.NonModal, Dil.WindowModal, Dil.ApplicationModal
    pub modality: i32,
    /// x and y say where it goes rather than leaving that to the host
    pub placed: bool,
    /// whose it is (the transient parent); None for the app's own window
    pub owner: Option<WindowId>,
    /// owned by nothing
    pub independent: bool,
    /// kept between runs under this name ("" for not at all)
    pub remember: String,
    /// looked for already, this run
    pub restored: bool,
    // where it was the last time it was Windowed, dp
    pub normal_x: i32,
    pub normal_y: i32,
    pub normal_w: i32,
    pub normal_h: i32,
    pub has_normal: bool,
    pub normal_max: bool,
    /// when it was last shown: the newest modal one answers first
    pub shown_seq: u32,
    /// moved by every change, for the generated polls
    pub revision: u32,
    /// a Window element's: the layer it is drawn in
    pub layer: Option<PopupId>,
    /// its onClosing: asks whether it may close, and closes it when it may
    pub on_close_request: Option<Fire>,
    /// the rest of what may be asked of it from outside its own handlers
    pub on_ask: Option<Fire>,
    pub appbar: AppBar,
}

impl Default for WindowState {
    fn default() -> WindowState {
        WindowState { root: None, x: 0, y: 0, width: 0, height: 0, visibility: WINDOWED, min_width: 0, min_height: 0, max_width: 0, max_height: 0, title: String::new(), visible: false, flags: 1, modality: 0, placed: false, owner: None, independent: false, remember: String::new(), restored: false, normal_x: 0, normal_y: 0, normal_w: 0, normal_h: 0, has_normal: false, normal_max: false, shown_seq: 0, revision: 1, layer: None, on_close_request: None, on_ask: None, appbar: AppBar::default() }
    }
}

impl WindowState {
    pub fn is_appbar(&self) -> bool {
        self.appbar.edge >= 0
    }
    pub fn docked(&self) -> bool {
        self.appbar.edge >= 0 && self.appbar.edge != edge::FLOATING
    }
}

/// A host that shows a Window element as a window of its own -- the desktop. Without one,
/// a Window is drawn over the whole screen, modal, as a phone shows one.
pub trait WindowHost {
    /// The window goes up: make one `width` by `height` dp, titled `title`, and hand back
    /// the input session its frames run with (D69).
    fn open(&mut self, id: WindowId, w: &WindowState) -> crate::values::SessionId;
    /// It goes away.
    fn close(&mut self, id: WindowId, w: &WindowState);
    /// The state is about to be destroyed: let go of what was kept for it.
    fn forget(&mut self, _id: WindowId) {}
    /// Whether `w`'s tree is the host's now, not the runtime's.
    fn lays_out(&self, _id: WindowId, w: &WindowState) -> bool {
        w.visible
    }
    /// The scale `w` is drawn at as it is shown; 0 for the frame's own.
    fn scale_for(&self, _id: WindowId, _w: &WindowState) -> f32 {
        0.0
    }
    /// A change a .dil made -- the characters [`read`] takes, 't' for the title -- or what
    /// it asked: 'r' raise, 'a' activate, 'l' lower; an AppBarWindow's 'B' dock, 'F'
    /// hideForFullScreen, 'H' hold.
    fn changed(&mut self, _id: WindowId, _w: &WindowState, _what: char) {}
    /// Whether windows here have a taskbar button that shows progress (TASKBAR_PROGRESS).
    fn taskbar_available(&self) -> bool {
        false
    }
    /// What window `id`'s taskbar button shows now (crate::taskbar).
    fn taskbar(&mut self, _id: WindowId, _state: crate::taskbar::State) {}
}

#[derive(Clone, Copy, Debug)]
struct Hold {
    token: i32,
    /// ms on the context's clock
    until: f64,
    /// the host's own number for the window that took it
    window: Option<u64>,
}

/// The context's windows (dil_window.cpp's globals).
pub(crate) struct Windows {
    main: WindowState,
    /// states made and not destroyed
    owned: Vec<(WindowId, WindowState)>,
    /// the registered ones, in the order they were built
    list: Vec<WindowId>,
    made: u32,
    host: Option<Box<dyn WindowHost>>,
    revision: u32,
    shown_seq: u32,
    /// what `Windows.revision` follows (DIL's plain function pointer: a global has no
    /// dispatch a Fire could reach)
    listener: Option<fn(&mut Cx, u32)>,
    /// each Window control's state, by its root (DIL's window_state_for(owner))
    by_control: Vec<(ItemId, WindowId)>,
    /// the one with the keyboard
    active: WindowId,
    app_active: bool,
    /// the Windows that had the keyboard, the latest first (by_use())
    used: Vec<WindowId>,
    /// what the app does as it is about to be ended from outside (set_before_quit())
    before_quit: Option<fn(&mut Cx)>,
    holds: Vec<Hold>,
    next_hold: i32,
    /// a Window element was ever built: until then every item's window counts as the
    /// active one (DIL installs its window hooks at the first register_window)
    hooked: bool,
    /// what each window's taskbar button shows (crate::taskbar's)
    pub(crate) taskbar: Vec<(WindowId, crate::taskbar::State)>,
}

impl Default for Windows {
    fn default() -> Windows {
        Windows { main: WindowState::default(), owned: Vec::new(), list: Vec::new(), made: 0, host: None, revision: 1, shown_seq: 0, listener: None, by_control: Vec::new(), active: WindowId::MAIN, app_active: true, used: Vec::new(), before_quit: None, holds: Vec::new(), next_hold: 0, hooked: false, taskbar: Vec::new() }
    }
}

impl Windows {
    pub(crate) fn host_mut(&mut self) -> Option<&mut Box<dyn WindowHost>> {
        self.host.as_mut()
    }
    pub(crate) fn host_ref(&self) -> Option<&dyn WindowHost> {
        self.host.as_deref()
    }
    /// Whether `id` is a window that still is (the app's own always is).
    pub(crate) fn alive(&self, id: WindowId) -> bool {
        id == WindowId::MAIN || self.list.contains(&id)
    }

    /// The window that has the keyboard (the app's own: MAIN).
    pub(crate) fn active_id(&self) -> WindowId {
        self.active
    }
    pub(crate) fn get(&self, id: WindowId) -> Option<&WindowState> {
        if id == WindowId::MAIN {
            return Some(&self.main);
        }
        self.owned.iter().find(|w| w.0 == id).map(|w| &w.1)
    }

    fn get_mut(&mut self, id: WindowId) -> Option<&mut WindowState> {
        if id == WindowId::MAIN {
            return Some(&mut self.main);
        }
        self.owned.iter_mut().find(|w| w.0 == id).map(|w| &mut w.1)
    }

    fn registered(&self) -> impl Iterator<Item = (WindowId, &WindowState)> {
        self.list.iter().filter_map(|&id| self.get(id).map(|w| (id, w)))
    }

    /// Whether `w` belongs to `owner`, at any remove.
    fn belongs_to(&self, w: WindowId, owner: WindowId) -> bool {
        let mut at = w;
        for _ in 0..64 {
            let Some(s) = self.get(at) else { return false };
            if s.independent {
                return false;
            }
            match s.owner {
                Some(o) if o == owner => return true,
                Some(o) => at = o,
                None => return false,
            }
        }
        false
    }

    /// The top of the hierarchy `w` is in: the independent window it belongs to, or the
    /// app's own.
    fn top_of(&self, w: WindowId) -> WindowId {
        let mut at = w;
        for _ in 0..64 {
            let Some(s) = self.get(at) else { break };
            if s.independent {
                return at;
            }
            match s.owner {
                Some(o) => at = o,
                None => break,
            }
        }
        WindowId::MAIN
    }

    /// Whether the modal `m` blocks `w`.
    fn blocks(&self, m: WindowId, w: WindowId) -> bool {
        let Some(s) = self.get(m) else { return false };
        if !s.visible || s.modality == 0 {
            return false;
        }
        // WindowModal: its own hierarchy. ApplicationModal: every window.
        let top = self.top_of(m);
        if w == WindowId::MAIN {
            return s.modality != 1 || top == WindowId::MAIN;
        }
        w != m && !self.belongs_to(w, m) && (s.modality != 1 || self.top_of(w) == top)
    }
}

// ---- the states ----

/// A Window control's state, made as the control is built. [`destroy`] lets it go.
pub fn create(cx: &mut Cx) -> WindowId {
    cx.windows.made += 1;
    let id = WindowId(cx.windows.made);
    cx.windows.owned.push((id, WindowState::default()));
    id
}

/// The control is going: taken down first when it is up, then forgotten.
pub fn destroy(cx: &mut Cx, id: WindowId) {
    if id == WindowId::MAIN || cx.windows.get(id).is_none() {
        return;
    }
    went_down(cx, id);
    if let Some(h) = cx.windows.host.as_mut() {
        h.forget(id);
    }
    unregister(cx, id);
    cx.windows.owned.retain(|w| w.0 != id);
}

/// The state of the Window control rooted at `control`, made the first time it is asked for
/// (DIL's window_state_for(&self)).
pub fn state_for(cx: &mut Cx, control: ItemId) -> WindowId {
    if let Some(&(_, id)) = cx.windows.by_control.iter().find(|x| x.0 == control) {
        return id;
    }
    let id = create(cx);
    cx.windows.by_control.push((control, id));
    id
}

/// The control is going (DIL's window_state_drop): its state taken down and forgotten.
pub fn state_drop(cx: &mut Cx, control: ItemId) {
    let Some(at) = cx.windows.by_control.iter().position(|x| x.0 == control) else { return };
    let (_, id) = cx.windows.by_control.remove(at);
    destroy(cx, id);
}

pub fn state(cx: &Cx, id: WindowId) -> Option<&WindowState> {
    cx.windows.get(id)
}

/// ...to write what a control writes before it opens. Followed by [`touch_state`].
pub fn state_mut(cx: &mut Cx, id: WindowId) -> Option<&mut WindowState> {
    cx.windows.get_mut(id)
}

pub fn touch_state(cx: &mut Cx, id: WindowId) {
    if let Some(w) = cx.windows.get_mut(id) {
        w.revision = w.revision.wrapping_add(1);
    }
    touch(cx);
    cx.tree.want_next_frame();
}

pub fn set_host(cx: &mut Cx, host: Box<dyn WindowHost>) {
    cx.windows.host = Some(host);
}

pub fn has_host(cx: &Cx) -> bool {
    cx.windows.host.is_some()
}

rdil_core::optional!(WindowState);

/// Whether a Window element was ever built: a host's windows for them go from an app with
/// none.
#[inline(always)]
pub fn used() -> bool {
    <WindowState as rdil_core::used::Optional>::used().on()
}

/// A Window element's state, from when it is built until it is gone.
pub fn register(cx: &mut Cx, id: WindowId) {
    if id == WindowId::MAIN {
        return;
    }
    <WindowState as rdil_core::used::Optional>::used().set();
    if !cx.windows.list.contains(&id)
        && let Some(w) = cx.windows.get_mut(id)
    {
        w.revision = w.revision.wrapping_add(1);
        cx.windows.list.push(id);
    }
    cx.windows.hooked = true;
    touch(cx);
}

pub fn unregister(cx: &mut Cx, id: WindowId) {
    rdil_core::vecmap::remove_all(&mut cx.windows.list, id);
    // nothing goes on naming it: what belonged to it is the app's now
    for w in &mut cx.windows.owned {
        if w.1.owner == Some(id) {
            w.1.owner = None;
        }
    }
    if cx.windows.active == id {
        cx.windows.active = WindowId::MAIN;
    }
    rdil_core::vecmap::remove_all(&mut cx.windows.used, id);
    touch(cx);
}

/// The window control puts it up: tells the host, which makes a window for it.
pub fn host_open(cx: &mut Cx, id: WindowId) {
    let Some(mut host) = cx.windows.host.take() else { return };
    let opened = cx.windows.get(id).map(|w| (host.open(id, w), w.layer));
    cx.windows.host = Some(host);
    // its layer is drawn in its window's frames only (DIL's p_.claim(h_->open(w_)))
    if let Some((session, Some(layer))) = opened {
        crate::popup::claim(cx, layer, session);
    }
}

/// One frame of a window of the host's own -- a Window element's, a popup's -- run with
/// its session (`c.session`) and its root, an empty item of the host's (DIL's
/// draw_windows: route_input, overlay::layout, end): what is drawn in that session's
/// frames is routed, laid out and painted into `dl`.
pub fn host_frame(cx: &mut Cx, c: &Ctx, dl: &mut DrawList, root: ItemId, d: Dispatch<'_>) {
    crate::input::route_input(cx, c, root, &mut *d);
    crate::popup::overlay::layout(cx, c, &mut *d);
    crate::popup::overlay::paint_layers(cx, c, dl, d);
}

fn tell_host(cx: &mut Cx, id: WindowId, what: char) {
    let Some(mut host) = cx.windows.host.take() else { return };
    if let Some(w) = cx.windows.get(id) {
        host.changed(id, w, what);
    }
    cx.windows.host = Some(host);
}

/// A Window going down: not visible, its host window closed. It stays on the list, read as
/// the hidden window it now is.
pub fn went_down(cx: &mut Cx, id: WindowId) {
    if !cx.windows.get(id).is_some_and(|w| w.visible) {
        return;
    }
    save(cx, id);
    if let Some(w) = cx.windows.get_mut(id) {
        w.visible = false;
        w.revision = w.revision.wrapping_add(1);
    }
    if let Some(mut host) = cx.windows.host.take() {
        if let Some(w) = cx.windows.get(id) {
            host.close(id, w);
        }
        cx.windows.host = Some(host);
    }
    if cx.windows.active == id {
        cx.windows.active = WindowId::MAIN;
    }
    // what belongs to it goes down with it: hidden, not asked
    let owned: Vec<Option<Fire>> = cx.windows.registered().filter(|(_, w)| w.owner == Some(id) && !w.independent && w.visible).map(|(_, w)| w.on_ask).collect();
    for f in owned {
        cx.tree.fire_later(f, ask_args(Ask::HIDE));
    }
    touch(cx);
    cx.tree.want_next_frame();
}

// ---- through a Window value ----

/// The window `it` is shown in: the Window element whose content holds it, or the app's
/// own (None too). None for a value kept past its item.
pub fn window_of(cx: &Cx, it: Option<ItemId>) -> Option<WindowId> {
    let Some(it) = it else { return Some(WindowId::MAIN) };
    cx.tree.get(it)?;
    let mut at = Some(it);
    while let Some(p) = at {
        if let Some((id, _)) = cx.windows.registered().find(|(_, w)| w.root == Some(p)) {
            return Some(id);
        }
        at = cx.tree.get(p).and_then(|n| n.parent);
    }
    Some(WindowId::MAIN)
}

/// Whether that window has the keyboard, and the app the system's -- an AppBarWindow that
/// never takes the keyboard counts as active, or no tip of it would ever show.
pub fn window_active(cx: &Cx, id: WindowId) -> bool {
    if cx.windows.get(id).is_some_and(|w| w.is_appbar() && !w.appbar.takes_focus) {
        return true;
    }
    cx.windows.app_active && id == cx.windows.active
}

/// Whether the window `it` is in has the keyboard (DIL's item_window_active): what a
/// window's shared tip asks before it shows. True while the app has built no Window
/// element at all.
pub fn item_window_active(cx: &Cx, it: Option<ItemId>) -> bool {
    if !cx.windows.hooked {
        return true;
    }
    window_active(cx, window_of(cx, it).unwrap_or(WindowId::MAIN))
}

/// Through a Window: 'x' 'y' 'w' 'h' (dp), 'V' visibility, 'v' visible, and the limits as
/// [`set`] takes them: 'm' 'n' the minimum width and height, 'M' 'N' the maximum.
pub fn read(cx: &Cx, it: Option<ItemId>, what: char) -> f64 {
    let none = WindowState::default();
    let found = window_of(cx, it);
    let main = found == Some(WindowId::MAIN);
    let w = found.and_then(|id| cx.windows.get(id)).unwrap_or(&none);
    f64::from(match what {
        'x' => w.x,
        'y' => w.y,
        'w' if main && w.width <= 0 => return f64::from(screen::metrics(cx).width),
        'h' if main && w.height <= 0 => return f64::from(screen::metrics(cx).height),
        'w' => w.width,
        'h' => w.height,
        // the app's own follows what was last asked of the platform
        'V' if main => {
            if screen::platform::full_screen(cx) { FULL_SCREEN } else if w.visibility == FULL_SCREEN { WINDOWED } else { w.visibility }
        }
        'V' => w.visibility,
        'v' => i32::from(main || w.visible),
        // the size limits (dp, 0 for none): what a host reads, as DIL's main_window()
        'm' => w.min_width,
        'n' => w.min_height,
        'M' => w.max_width,
        'N' => w.max_height,
        _ => 0,
    })
}

pub fn title(cx: &Cx, it: Option<ItemId>) -> String {
    window_of(cx, it).and_then(|id| cx.windows.get(id)).map_or_else(String::new, |w| w.title.clone())
}

fn changed(cx: &mut Cx, id: WindowId, what: char) {
    if let Some(w) = cx.windows.get_mut(id) {
        w.revision = w.revision.wrapping_add(1);
    }
    tell_host(cx, id, what);
    touch(cx);
    cx.tree.want_next_frame();
}

/// What a .dil writes: [`read`]'s characters, and 'm' 'n' the minimum width and height,
/// 'M' 'N' the maximum (dp, 0 for none).
pub fn set(cx: &mut Cx, it: Option<ItemId>, what: char, v: f64) {
    let Some(id) = window_of(cx, it) else { return };
    let n = v as i32; // (saturates, a NaN is 0)
    let Some(w) = cx.windows.get_mut(id) else { return };
    let put = |field: &mut i32| std::mem::replace(field, n) != n;
    let did = match what {
        'x' | 'y' => {
            let placed = std::mem::replace(&mut w.placed, true);
            put(if what == 'x' { &mut w.x } else { &mut w.y }) || !placed
        }
        'w' => put(&mut w.width),
        'h' => put(&mut w.height),
        'V' => put(&mut w.visibility),
        'v' => std::mem::replace(&mut w.visible, v != 0.0) != (v != 0.0),
        'm' => put(&mut w.min_width),
        'n' => put(&mut w.min_height),
        'M' => put(&mut w.max_width),
        'N' => put(&mut w.max_height),
        _ => false,
    };
    if !did {
        return;
    }
    if what == 'V' && id == WindowId::MAIN {
        screen::platform::set_full_screen(cx, n == FULL_SCREEN);
    }
    changed(cx, id, what);
}

pub fn set_title(cx: &mut Cx, it: Option<ItemId>, title: &str) {
    let Some(id) = window_of(cx, it) else { return };
    let Some(w) = cx.windows.get_mut(id) else { return };
    if w.title == title {
        return;
    }
    w.title = title.to_string();
    changed(cx, id, 't');
}

/// What a .dil asks of the window `it` is in that is not a value.
pub fn request(cx: &mut Cx, it: Option<ItemId>, what: char) {
    let Some(id) = window_of(cx, it) else { return };
    tell_host(cx, id, what);
    cx.tree.want_next_frame();
}

/// The host: where a window it shows went, how big it is (dp) and its visibility. Read
/// back at once, and not handed back to the host.
pub fn moved(cx: &mut Cx, id: WindowId, x: i32, y: i32, width: i32, height: i32, visibility: i32) {
    let Some(w) = cx.windows.get_mut(id) else { return };
    if (w.x, w.y, w.width, w.height, w.visibility) == (x, y, width, height, visibility) {
        return;
    }
    (w.x, w.y, w.width, w.height, w.visibility) = (x, y, width, height, visibility);
    if visibility == WINDOWED {
        (w.normal_x, w.normal_y, w.normal_w, w.normal_h) = (x, y, width, height);
        w.has_normal = true;
    }
    if visibility == WINDOWED || visibility == MAXIMIZED {
        w.normal_max = visibility == MAXIMIZED;
    }
    touch_state(cx, id);
}

/// The host: the window is on screen `index` now.
pub fn on_screen(cx: &mut Cx, id: WindowId, index: usize) {
    if let Some(root) = cx.windows.get(id).and_then(|w| w.root) {
        screen::set_window_screen(cx, root, index);
        cx.tree.want_next_frame();
    }
}

/// The host: the user asked to close it (its close button).
pub fn request_close(cx: &mut Cx, id: WindowId) {
    let f = cx.windows.get(id).and_then(|w| w.on_close_request);
    cx.tree.fire_later(f, Args::None);
    cx.tree.want_next_frame();
}

/// The host: what it said back of a dock changed.
pub fn appbar_changed(cx: &mut Cx, id: WindowId) {
    let f = cx.windows.get(id).and_then(|w| w.appbar.on_changed);
    cx.tree.fire_later(f, Args::None);
    touch_state(cx, id);
}

/// What a binding that reads through `it` compares once a frame.
pub fn window_revision(cx: &Cx, it: Option<ItemId>) -> u32 {
    let Some(id) = window_of(cx, it) else { return 0 };
    let Some(w) = cx.windows.get(id) else { return 0 };
    // the app's own is as big as the screen, which turns under it
    if id == WindowId::MAIN {
        return w.revision.wrapping_add(screen::version(cx).wrapping_mul(7919)).wrapping_add(u32::from(screen::platform::full_screen(cx)));
    }
    // which window it is, too
    w.revision.wrapping_mul(2_654_435_761).wrapping_add(id.0.wrapping_mul(40503)).wrapping_add(1)
}

/// Through any element: 'x' 'y' (from its parent), 'w' 'h' in px; 'v' its effective
/// visible, 'o' its opacity; through a Flickable also 'C' contentY, 'K' contentHeight, 'd'
/// dragging, 'm' moving, 'b' atYBeginning, 'P' pullDistance, 'Q' refreshCount, 'R'
/// refreshing. No element reads 0.
pub fn through_read(t: &Tree, it: Option<ItemId>, what: char) -> f64 {
    let Some((id, n)) = it.and_then(|id| t.get(id).map(|n| (id, n))) else { return 0.0 };
    let parent = || n.parent.map_or(Rect::default(), |p| t.frame(p));
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    match what {
        'x' => f64::from(n.frame.x - parent().x),
        'y' => f64::from(n.frame.y - parent().y),
        'w' => f64::from(n.frame.w),
        'h' => f64::from(n.frame.h),
        'v' => flag(t.effective_visible(id)),
        'o' => f64::from(n.opacity),
        _ => {
            let Some(f) = t.flickable(id) else { return 0.0 };
            match what {
                'C' => f64::from(f.content_y()),
                'K' => f64::from(f.content_size().h),
                'd' => flag(f.dragging_v()),
                'm' => flag(f.moving_v()),
                'b' => flag(f.at_y_beginning()),
                'P' => f64::from(f.pull_px()),
                'Q' => f64::from(f.refresh_count()),
                'R' => flag(f.refreshing),
                _ => 0.0,
            }
        }
    }
}

// ---- layout ----

/// A Window laid out at its own size, as its window will show it. `own_scale`: at its
/// monitor's scale, as it opens; otherwise at the frame's.
fn lay_out_at(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, id: WindowId, own_scale: bool) {
    let Some(w) = cx.windows.get(id) else { return };
    let Some(root) = w.root else { return };
    if w.docked() {
        return;
    }
    let mut wc = *c;
    let mut r = c.bounds;
    if let Some(host) = &cx.windows.host {
        let mut s = if own_scale { host.scale_for(id, w) } else { 0.0 };
        if s <= 0.0 {
            s = if c.scale > 0.0 { c.scale } else { 1.0 };
        }
        let wd = if w.width > 0 { w.width } else { 640 };
        let ht = if w.height > 0 { w.height } else { 480 };
        r = Rect { x: 0.0, y: 0.0, w: wd as f32 * s, h: ht as f32 * s };
        wc.scale = s;
        // in window pixels, as the host lays its windows out
        wc.px = 1.0;
    }
    wc.bounds = r;
    Tree::arrange_to(cx, root, &wc, r, d);
}

/// What Window.dil_open calls as it is shown: a Window is never one that has not been laid
/// out.
pub fn lay_out_window(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, id: WindowId) {
    lay_out_at(cx, d, c, id, true);
}

/// Every Window its host does not lay out itself: run with the frame's layout.
pub fn lay_out_unhosted_windows(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx) {
    for id in cx.windows.list.clone() {
        let Some(w) = cx.windows.get(id) else { continue };
        // without a host (a phone), one that is up is the screen's own layer
        let theirs = match &cx.windows.host {
            Some(h) => h.lays_out(id, w),
            None => w.visible,
        };
        if !theirs && w.root.is_some() {
            lay_out_at(cx, d, c, id, false);
        }
    }
}

// ---- the registry: the list ----

/// Moved by every change to any window.
pub fn revision(cx: &Cx) -> u32 {
    cx.windows.revision
}

/// What `Windows.revision` follows: called with the revision now and at every change.
pub fn set_listener(cx: &mut Cx, f: Option<fn(&mut Cx, u32)>) {
    cx.windows.listener = f;
    if let Some(f) = f {
        f(cx, cx.windows.revision);
    }
}

pub fn touch(cx: &mut Cx) {
    cx.tree.window_roots = cx.windows.list.iter().filter_map(|&id| cx.windows.get(id).and_then(|w| w.root)).collect();
    cx.windows.revision = cx.windows.revision.wrapping_add(1);
    if let Some(f) = cx.windows.listener {
        f(cx, cx.windows.revision);
    }
}

/// Every Window built, shown or hidden, in the order they were built.
pub fn all(cx: &Cx) -> Vec<ItemId> {
    cx.windows.registered().filter_map(|(_, w)| w.root).collect()
}

/// ...those up now.
pub fn shown(cx: &Cx) -> Vec<ItemId> {
    cx.windows.registered().filter(|(_, w)| w.visible).filter_map(|(_, w)| w.root).collect()
}

pub fn count(cx: &Cx) -> i32 {
    shown(cx).len() as i32
}

/// The state of the Window `window` names; None when it names none, the app's own included.
pub fn state_of(cx: &Cx, window: Option<ItemId>) -> Option<WindowId> {
    let window = window?;
    cx.windows.registered().find(|(_, w)| w.root == Some(window)).map(|(id, _)| id)
}

/// The Window value of `w`: its root, or None for the app's own.
pub fn item_of(cx: &Cx, w: Option<WindowId>) -> Option<ItemId> {
    w.filter(|&id| id != WindowId::MAIN).and_then(|id| cx.windows.get(id)).and_then(|w| w.root)
}

/// The first Window built with that title, shown or not.
pub fn find(cx: &Cx, title: &str) -> Option<ItemId> {
    cx.windows.registered().find(|(_, w)| w.root.is_some() && w.title == title).and_then(|(_, w)| w.root)
}

// ---- focus ----

/// The host: `w` has the keyboard now, or, None, the app lost it.
pub fn activated(cx: &mut Cx, w: Option<WindowId>) {
    let app = w.is_some();
    let w = w.unwrap_or(cx.windows.active); // the one that had it gets it back
    if app && w != WindowId::MAIN && cx.windows.used.first() != Some(&w) {
        rdil_core::vecmap::remove_all(&mut cx.windows.used, w);
        cx.windows.used.insert(0, w);
    }
    if w == cx.windows.active && app == cx.windows.app_active {
        return;
    }
    cx.windows.active = w;
    cx.windows.app_active = app;
    touch(cx);
    cx.tree.want_next_frame();
}

/// The window that has the keyboard: None for the app's own, and when it has not got it.
pub fn active(cx: &Cx) -> Option<ItemId> {
    if cx.windows.app_active { item_of(cx, Some(cx.windows.active)) } else { None }
}

pub fn app_active(cx: &Cx) -> bool {
    cx.windows.app_active
}

/// The Windows in the order they last had the keyboard, the latest first: what tells which was
/// used last when none has it now (the app is behind another, or the one that had it has just
/// been closed -- a closed Window stays in the order for as long as it is built). One that
/// never had the keyboard is not among them, nor is the app's own window.
pub fn by_use(cx: &Cx) -> Vec<ItemId> {
    cx.windows.used.iter().filter_map(|&w| item_of(cx, Some(w))).collect()
}

/// Called once as the app is about to end by the system's word and not by its own (the Mac's
/// Quit, a logout, a signal), after every Window agreed to close: its last saves, its workers
/// told to stop. One hook; a later call replaces it.
pub fn set_before_quit(cx: &mut Cx, f: Option<fn(&mut Cx)>) {
    cx.windows.before_quit = f;
}

pub fn before_quit(cx: &mut Cx) {
    if let Some(f) = cx.windows.before_quit {
        f(cx);
    }
}

// ---- ownership and modality ----

/// Who `w` belongs to. One that is not up cannot own it, nor itself, nor one of its own.
pub fn set_owner(cx: &mut Cx, w: WindowId, owner: Option<WindowId>, independent: bool) {
    let owner = owner.filter(|&o| !independent && o != WindowId::MAIN && o != w && !cx.windows.belongs_to(o, w) && cx.windows.get(o).is_some_and(|s| s.visible));
    let Some(s) = cx.windows.get_mut(w) else { return };
    if s.owner == owner && s.independent == independent {
        return;
    }
    s.owner = owner;
    s.independent = independent;
    s.revision = s.revision.wrapping_add(1);
    touch(cx);
}

/// The Window `window` belongs to: None for the app's own and for an independent one.
pub fn owner(cx: &Cx, window: Option<ItemId>) -> Option<ItemId> {
    let w = state_of(cx, window)?;
    item_of(cx, cx.windows.get(w)?.owner)
}

pub fn independent(cx: &Cx, window: Option<ItemId>) -> bool {
    state_of(cx, window).and_then(|w| cx.windows.get(w)).is_some_and(|w| w.independent)
}

/// A Window is being shown: stamped as the newest.
pub fn opened(cx: &mut Cx, id: WindowId) {
    cx.windows.shown_seq += 1;
    let seq = cx.windows.shown_seq;
    if let Some(w) = cx.windows.get_mut(id) {
        w.shown_seq = seq;
    }
}

/// What a modal Window blocks while it is up.
pub fn blocked_by(cx: &Cx, m: WindowId) -> Vec<WindowId> {
    std::iter::once(WindowId::MAIN).chain(cx.windows.list.iter().copied()).filter(|&w| w != m && cx.windows.blocks(m, w)).collect()
}

pub fn blocked(cx: &Cx, w: WindowId) -> bool {
    blocker(cx, w).is_some()
}

/// The modal Window that blocks `w` (blockingWindow): the newest answers first.
pub fn blocker(cx: &Cx, w: WindowId) -> Option<WindowId> {
    let ws = &cx.windows;
    if w != WindowId::MAIN && !ws.list.contains(&w) {
        return None;
    }
    let mut modal: Vec<(u32, WindowId)> = ws.registered().filter(|(_, s)| s.visible && s.modality != 0).map(|(id, s)| (s.shown_seq, id)).collect();
    modal.sort_by_key(|m| std::cmp::Reverse(m.0));
    for (_, m) in modal {
        if m == w || ws.belongs_to(w, m) {
            return None;
        }
        if ws.blocks(m, w) {
            return Some(m);
        }
    }
    None
}

// ---- requests ----

/// What a Window's control is asked to do in a handler of its own.
pub struct Ask;

impl Ask {
    pub const SHOW: i32 = 1 << 0;
    pub const SHOW_MAXIMIZED: i32 = 1 << 1;
    pub const SHOW_MINIMIZED: i32 = 1 << 2;
    pub const SHOW_FULL_SCREEN: i32 = 1 << 3;
    pub const HIDE: i32 = 1 << 4;
    pub const CLOSE: i32 = 1 << 5;
}

/// What `on_ask` is fired with: the [`Ask`] bits, as the one argument of the control's
/// function the Fire names (D59).
fn ask_args(what: i32) -> Args {
    Args::Call(Box::new(crate::call::Call::new().num(f64::from(what))))
}

/// Asks the Window `window` names; false when it names none. Done in the next frame.
pub fn ask(cx: &mut Cx, window: Option<ItemId>, what: i32) -> bool {
    let Some(f) = state_of(cx, window).and_then(|w| cx.windows.get(w)).and_then(|w| w.on_ask) else { return false };
    cx.tree.fire_later(Some(f), ask_args(what));
    cx.tree.want_next_frame();
    true
}

fn up_request(cx: &mut Cx, window: Option<ItemId>, what: char) {
    if state_of(cx, window).and_then(|w| cx.windows.get(w)).is_some_and(|w| w.visible) {
        request(cx, window, what);
    }
}

pub fn raise(cx: &mut Cx, window: Option<ItemId>) {
    up_request(cx, window, 'r');
}

pub fn activate(cx: &mut Cx, window: Option<ItemId>) {
    up_request(cx, window, 'a');
}

pub fn lower(cx: &mut Cx, window: Option<ItemId>) {
    up_request(cx, window, 'l');
}

pub fn close_all(cx: &mut Cx) {
    for it in shown(cx) {
        ask(cx, Some(it), Ask::CLOSE);
    }
}

pub fn hide_all(cx: &mut Cx) {
    for it in shown(cx) {
        ask(cx, Some(it), Ask::HIDE);
    }
}

/// Every Windowed one up, stepped `step` dp right and down from the first, and raised.
pub fn cascade(cx: &mut Cx, step: i32) {
    let (mut x, mut y, mut n) = (0, 0, 0);
    for it in shown(cx) {
        let Some(w) = state_of(cx, Some(it)).and_then(|w| cx.windows.get(w)).filter(|w| w.visibility == WINDOWED) else { continue };
        if n == 0 {
            (x, y) = (w.x, w.y);
        }
        set(cx, Some(it), 'x', f64::from(x + n * step));
        set(cx, Some(it), 'y', f64::from(y + n * step));
        request(cx, Some(it), 'r');
        n += 1;
    }
}

// ---- remembering ----

fn key(remember: &str, what: &str) -> String {
    format!("dil.window.{remember}.{what}")
}

/// Where a Window with `remember` set was left, put back the first time it is shown in a
/// run. True when something was there.
pub fn restore(cx: &mut Cx, id: WindowId) -> bool {
    let Some(w) = cx.windows.get_mut(id) else { return false };
    if w.remember.is_empty() || w.restored {
        return false;
    }
    w.restored = true;
    let name = w.remember.clone();
    let ww = settings::get_int(cx, &key(&name, "w"), 0);
    let wh = settings::get_int(cx, &key(&name, "h"), 0);
    if ww <= 0 || wh <= 0 {
        return false;
    }
    let x = settings::get_int(cx, &key(&name, "x"), 0);
    let y = settings::get_int(cx, &key(&name, "y"), 0);
    let max = settings::get_bool(cx, &key(&name, "max"), false);
    let Some(w) = cx.windows.get_mut(id) else { return false };
    (w.x, w.y, w.width, w.height) = (x, y, ww, wh);
    w.placed = true;
    (w.normal_x, w.normal_y, w.normal_w, w.normal_h) = (x, y, ww, wh);
    w.has_normal = true;
    if max {
        w.visibility = MAXIMIZED;
    }
    w.revision = w.revision.wrapping_add(1);
    true
}

/// ...and kept: written when it goes down.
pub fn save(cx: &mut Cx, id: WindowId) {
    let Some(w) = cx.windows.get(id) else { return };
    if w.remember.is_empty() || !w.visible {
        return;
    }
    // where it was Windowed last; one never Windowed keeps the size it has
    if !w.has_normal && (w.width <= 0 || w.height <= 0) {
        return;
    }
    let at = if w.has_normal { [w.normal_x, w.normal_y, w.normal_w, w.normal_h] } else { [w.x, w.y, w.width, w.height] };
    let max = w.visibility == MAXIMIZED || (w.visibility == MINIMIZED && w.normal_max);
    let name = w.remember.clone();
    settings::set_autoflush(cx, false);
    for (what, v) in ["x", "y", "w", "h"].into_iter().zip(at) {
        settings::set_int(cx, &key(&name, what), v);
    }
    settings::set_bool(cx, &key(&name, "max"), max);
    settings::flush(cx);
    settings::set_autoflush(cx, true);
}

/// For every one up as the app quits.
pub fn save_all(cx: &mut Cx) {
    for id in cx.windows.list.clone() {
        save(cx, id);
    }
}

// ---- holding a new window's first showing ----

/// The next new window's first frame waits until this is released, or `max_ms`. 0 when
/// nothing was held.
pub fn hold_first_show(cx: &mut Cx, max_ms: i32) -> i32 {
    if max_ms <= 0 {
        return 0;
    }
    let until = cx.now_ms() + f64::from(max_ms);
    cx.windows.next_hold = cx.windows.next_hold.checked_add(1).unwrap_or(1);
    let token = cx.windows.next_hold;
    cx.windows.holds.push(Hold { token, until, window: None });
    token
}

pub fn release_first_show(cx: &mut Cx, token: i32) {
    let n = cx.windows.holds.len();
    cx.windows.holds.retain(|h| h.token != token);
    if cx.windows.holds.len() != n {
        cx.tree.want_next_frame();
    }
}

/// For a host, about a window not shown yet (`window`: its own number for it): ms until
/// its hold ends, 0 when it has none -- it takes a hold no window has yet.
pub fn first_show_held_ms(cx: &mut Cx, window: u64) -> i32 {
    let now = cx.now_ms();
    let holds = &mut cx.windows.holds;
    holds.retain(|h| h.until > now); // lasted as long as it may
    // its own hold, else the oldest no window has taken
    let at = holds.iter().position(|h| h.window == Some(window)).or_else(|| holds.iter().position(|h| h.window.is_none()));
    let Some(h) = at.map(|i| &mut holds[i]) else { return 0 };
    h.window = Some(window);
    (h.until - now) as i32 + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Kind;

    fn window(cx: &mut Cx, modality: i32) -> (WindowId, ItemId) {
        let root = cx.tree.create(Kind::Item(Default::default()));
        let id = create(cx);
        let w = state_mut(cx, id).unwrap();
        (w.root, w.modality, w.visible) = (Some(root), modality, true);
        register(cx, id);
        opened(cx, id);
        (id, root)
    }

    #[test]
    fn modality_blocks() {
        let mut cx = Cx::manual();
        let (a, _) = window(&mut cx, 0);
        let (m, _) = window(&mut cx, 1);
        set_owner(&mut cx, m, Some(a), false);
        assert_eq!(blocked_by(&cx, m), [WindowId::MAIN, a]);
        assert_eq!((blocker(&cx, a), blocker(&cx, m)), (Some(m), None));
        let (free, _) = window(&mut cx, 0);
        set_owner(&mut cx, free, None, true);
        assert!(!blocked(&cx, free));
        // an owner cannot belong to what it owns
        set_owner(&mut cx, a, Some(m), false);
        assert_eq!(state(&cx, a).unwrap().owner, None);
    }

    #[test]
    fn values_read_back_and_stale_ones_name_nothing() {
        let mut cx = Cx::manual();
        let (a, root) = window(&mut cx, 0);
        set(&mut cx, Some(root), 'x', 10.0);
        set_title(&mut cx, Some(root), "Doc");
        assert_eq!((read(&cx, Some(root), 'x'), read(&cx, Some(root), 'v'), title(&cx, Some(root)).as_str()), (10.0, 1.0, "Doc"));
        assert_eq!(find(&cx, "Doc"), Some(root));
        assert!(state(&cx, a).unwrap().placed);
        destroy(&mut cx, a);
        cx.tree.destroy(root);
        assert_eq!((window_of(&cx, Some(root)), count(&cx)), (None, 0));
        assert_eq!(window_of(&cx, None), Some(WindowId::MAIN));
    }

    #[test]
    fn a_hold_is_the_next_new_windows() {
        let mut cx = Cx::manual();
        let token = hold_first_show(&mut cx, 100);
        assert!(first_show_held_ms(&mut cx, 1) > 0);
        assert_eq!(first_show_held_ms(&mut cx, 2), 0);
        release_first_show(&mut cx, token);
        assert_eq!(first_show_held_ms(&mut cx, 1), 0);
    }
}
