//! rdil-tray: an icon in the desktop's system tray, with a tooltip, a menu, clicks and
//! messages (DIL's dil/tray; the app's SYSTEM_TRAY, the facade's `system_tray` feature),
//! and the `SystemTrayIcon { }` element's class ([`TrayIconClient`],
//! controls/tray/system_tray_icon.dil).
//!
//! The shared half (dil_tray.cpp) keeps what the icon shows and hands every change to
//! the platform's backend; the person's clicks come back on the frame thread (a frame
//! task collects them). One icon per app.
//!
//! - Windows: Shell_NotifyIconW (rdil-sys's tray.rs), put back when Explorer restarts.
//! - macOS: an NSStatusItem in the menu bar with its menu (rdil-sys macos/statusitem.rs,
//!   DIL's dil_tray_macos.mm); no balloon messages.
//! - Linux: a StatusNotifierItem and its menu over D-Bus (linux.rs), where the desktop has a
//!   tray (KDE, and GNOME with its AppIndicator extension). available() is false elsewhere.

#![allow(non_snake_case)]

use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// The activation reason (dil::tray::Reason).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Unknown = 0,
    /// the menu was asked for (the tray shows it itself)
    Context = 1,
    DoubleClick = 2,
    /// a click
    Trigger = 3,
    MiddleClick = 4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    /// what `triggered` hands back
    pub id: String,
    pub text: String,
    pub enabled: bool,
    pub checkable: bool,
    pub checked: bool,
    /// a line; id and text ignored
    pub separator: bool,
    /// the id of the item this one is in (a submenu); "" the top level
    pub parent: String,
}

impl Default for MenuItem {
    fn default() -> MenuItem {
        MenuItem { id: String::new(), text: String::new(), enabled: true, checkable: false, checked: false, separator: false, parent: String::new() }
    }
}

/// What the icon shows (dil::tray::detail::State).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub visible: bool,
    /// straight RGBA; empty: the app's own icon
    pub rgba: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub tooltip: String,
    /// Linux's Title, the tooltip's heading elsewhere
    pub title: String,
    pub menu: Vec<MenuItem>,
    /// moves on every change
    pub revision: u32,
}

/// What the person did, handed to the app's handlers.
#[derive(Default)]
pub struct Events {
    pub activated: Option<Box<dyn Fn(Reason)>>,
    pub triggered: Option<Box<dyn Fn(&str)>>,
    pub message_clicked: Option<Box<dyn Fn()>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static EVENTS: RefCell<Rc<Events>> = RefCell::new(Rc::new(Events::default()));
}

fn changed() {
    let s = STATE.with(|st| {
        let mut st = st.borrow_mut();
        st.revision = st.revision.wrapping_add(1);
        st.clone()
    });
    backend::update(&s);
}

/// Whether this desktop has a tray to show it in.
pub fn available() -> bool {
    backend::available()
}

/// False when unavailable; the icon comes when it can.
pub fn show() -> bool {
    if !STATE.with(|s| s.borrow().visible) {
        STATE.with(|s| s.borrow_mut().visible = true);
        changed();
    }
    available()
}

pub fn hide() {
    if STATE.with(|s| s.borrow().visible) {
        STATE.with(|s| s.borrow_mut().visible = false);
        changed();
    }
}

/// Asked to be shown (not whether a tray is there to show it).
pub fn shown() -> bool {
    STATE.with(|s| s.borrow().visible)
}

/// Straight RGBA; a size that does not match is the app's own icon.
pub fn set_icon_rgba(rgba: Vec<u8>, w: i32, h: i32) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if w <= 0 || h <= 0 || rgba.len() != (w as usize) * (h as usize) * 4 {
            s.rgba.clear();
            s.w = 0;
            s.h = 0;
        } else {
            s.rgba = rgba;
            s.w = w;
            s.h = h;
        }
    });
    changed();
}

/// A PNG or JPEG file (a path or a file:// URL); "" the app's own icon. False when it
/// cannot be read.
pub fn set_icon_file(path: &str) -> bool {
    let p = rdil_ui::pictures::local_path(path);
    if p.is_empty() {
        set_icon_rgba(Vec::new(), 0, 0);
        return true;
    }
    let Ok(bytes) = std::fs::read(&p) else { return false };
    if bytes.is_empty() || bytes.len() >= 64 << 20 {
        return false;
    }
    match rdil_ui::pictures::decode_image_bytes(&bytes, 256, 256) {
        Ok((rgba, w, h)) => {
            set_icon_rgba(rgba, w, h);
            true
        }
        Err(_) => false,
    }
}

pub fn set_tooltip(text: &str) {
    if STATE.with(|s| s.borrow().tooltip == text) {
        return;
    }
    STATE.with(|s| s.borrow_mut().tooltip = text.to_string());
    changed();
}

pub fn set_title(text: &str) {
    if STATE.with(|s| s.borrow().title == text) {
        return;
    }
    STATE.with(|s| s.borrow_mut().title = text.to_string());
    changed();
}

pub fn set_menu(items: Vec<MenuItem>) {
    STATE.with(|s| s.borrow_mut().menu = items);
    changed();
}

/// A balloon by the icon: `kind` 0 information, 1 warning, 2 error, 3 none. False with
/// no icon up.
pub fn show_message(title: &str, text: &str, kind: i32) -> bool {
    shown() && backend::message(title, text, kind)
}

pub fn set_events(ev: Events) {
    EVENTS.with(|e| *e.borrow_mut() = Rc::new(ev));
}

/// What the icon shows now.
pub fn state() -> State {
    STATE.with(|s| s.borrow().clone())
}

// ---- what a backend calls (dil::tray::detail) ----

fn events() -> Rc<Events> {
    EVENTS.with(|e| e.borrow().clone())
}

pub fn activated(r: Reason) {
    if let Some(f) = &events().activated {
        f(r);
    }
}

pub fn triggered(id: &str) {
    if let Some(f) = &events().triggered {
        f(id);
    }
}

pub fn message_clicked() {
    if let Some(f) = &events().message_clicked {
        f();
    }
}

fn icon_is_up(_cx: &Cx) -> bool {
    shown() && available()
}

/// At start (dil_init_modules): the frame task that hands the icon's events over, and
/// close-hides-the-window only while an icon is up.
pub fn install(cx: &mut Cx) {
    rdil_ui::app_window::set_close_hides_guard(cx, Some(icon_is_up));
    let shown = rdil_ui::app_window::hooks(cx).shown;
    SHOWN_HOOK.with(|h| h.set(shown));
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    backend::install(cx);
    rdil_core::FrameHost::frame_tasks(cx).add(|_cx| backend::pump());
}

#[cfg(windows)]
mod backend {
    use super::{MenuItem, Reason, State};
    use rdil_sys::tray as sys;

    pub fn available() -> bool {
        true
    }

    pub fn update(s: &State) {
        let item = |m: &MenuItem| sys::MenuItem { id: m.id.clone(), text: m.text.clone(), enabled: m.enabled, checkable: m.checkable, checked: m.checked, separator: m.separator, parent: m.parent.clone() };
        sys::update(&sys::State { visible: s.visible, rgba: s.rgba.clone(), w: s.w, h: s.h, tooltip: s.tooltip.clone(), title: s.title.clone(), menu: s.menu.iter().map(item).collect() });
    }

    pub fn message(title: &str, text: &str, kind: i32) -> bool {
        sys::message(title, text, kind)
    }

    /// The person's clicks since the last frame, to the handlers.
    pub fn pump() {
        for e in sys::take_events() {
            match e {
                sys::Event::Activated(r) => super::activated(match r {
                    1 => Reason::Context,
                    2 => Reason::DoubleClick,
                    3 => Reason::Trigger,
                    4 => Reason::MiddleClick,
                    _ => Reason::Unknown,
                }),
                sys::Event::Triggered(id) => super::triggered(&id),
                sys::Event::MessageClicked => super::message_clicked(),
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod backend {
    use super::{MenuItem, Reason, State};
    use rdil_sys::macos::statusitem as sys;

    pub fn available() -> bool {
        true
    }

    pub fn update(s: &State) {
        let item = |m: &MenuItem| sys::MenuItem { id: m.id.clone(), text: m.text.clone(), enabled: m.enabled, checkable: m.checkable, checked: m.checked, separator: m.separator, parent: m.parent.clone() };
        sys::update(&sys::State { visible: s.visible, rgba: s.rgba.clone(), w: s.w, h: s.h, tooltip: s.tooltip.clone(), title: s.title.clone(), menu: s.menu.iter().map(item).collect() });
    }

    /// No balloon messages on the Mac (DIL's).
    pub fn message(_title: &str, _text: &str, _kind: i32) -> bool {
        false
    }

    /// The person's clicks since the last frame, to the handlers.
    pub fn pump() {
        for e in sys::take_events() {
            match e {
                sys::Event::Clicked => super::activated(Reason::Trigger),
                sys::Event::Triggered(id) => super::triggered(&id),
            }
        }
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[path = "linux.rs"]
mod backend;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod backend {
    use super::State;
    pub fn available() -> bool {
        false
    }
    pub fn update(_s: &State) {}
    pub fn message(_title: &str, _text: &str, _kind: i32) -> bool {
        false
    }
    pub fn pump() {}
}

// ---- the element's class (dil_tray_object.cpp) ----

type Slots<A> = RefCell<Vec<Box<dyn Fn(A)>>>;

#[derive(Default)]
struct Signals {
    activated: Slots<i32>,
    triggered: Slots<String>,
    message: Slots<()>,
}

fn raise<A: Clone>(s: &Slots<A>, a: A) {
    for f in s.borrow().iter() {
        f(a.clone());
    }
}

#[derive(Default)]
struct Inner {
    sig: Signals,
}

thread_local! {
    /// the client the icon's events go to (one icon per app)
    static OWNER: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
}

/// The class system_tray_icon.dil names.
#[derive(Default)]
pub struct TrayIconClient {
    inner: Rc<Inner>,
}

impl Drop for TrayIconClient {
    fn drop(&mut self) {
        if self.owns() {
            OWNER.with(|o| *o.borrow_mut() = Weak::new());
            set_events(Events::default());
            hide();
            // close-hides goes with the icon (the guard says no from now on as well)
        }
    }
}

impl TrayIconClient {
    fn owns(&self) -> bool {
        OWNER.with(|o| o.borrow().upgrade().is_some_and(|i| Rc::ptr_eq(&i, &self.inner)))
    }

    fn own(&self) {
        if self.owns() {
            return;
        }
        OWNER.with(|o| *o.borrow_mut() = Rc::downgrade(&self.inner));
        let (a, t, m) = (Rc::downgrade(&self.inner), Rc::downgrade(&self.inner), Rc::downgrade(&self.inner));
        set_events(Events {
            activated: Some(Box::new(move |r| {
                if let Some(i) = a.upgrade() {
                    raise(&i.sig.activated, r as i32);
                }
            })),
            triggered: Some(Box::new(move |id| {
                if let Some(i) = t.upgrade() {
                    raise(&i.sig.triggered, id.to_string());
                }
            })),
            message_clicked: Some(Box::new(move || {
                if let Some(i) = m.upgrade() {
                    raise(&i.sig.message, ());
                }
            })),
        });
    }

    pub fn getAvailable(&self) -> bool {
        available()
    }

    pub fn getWindowShown(&self) -> bool {
        // the frame's context is not at hand in a getter: the host's hook, kept at install
        SHOWN_HOOK.with(|h| h.get()).is_none_or(|f| f())
    }

    pub fn setVisible(&self, _cx: &mut Cx, on: bool) {
        if on {
            self.own();
            show();
        } else if self.owns() {
            hide();
        }
    }

    pub fn setIcon(&self, _cx: &mut Cx, source: String) -> bool {
        if set_icon_file(&source) {
            return true;
        }
        set_icon_rgba(Vec::new(), 0, 0);
        false
    }

    pub fn setToolTip(&self, _cx: &mut Cx, text: String) {
        set_tooltip(&text);
    }

    pub fn setTitle(&self, _cx: &mut Cx, text: String) {
        set_title(&text);
    }

    /// The menu, flattened: one entry of each list per item. flags: 1 enabled, 2
    /// checkable, 4 checked, 8 separator.
    pub fn setMenu(&self, _cx: &mut Cx, ids: Vec<String>, texts: Vec<String>, flags: Vec<i32>, parents: Vec<String>) {
        set_menu(menu_of(&ids, &texts, &flags, &parents));
    }

    pub fn showMessage(&self, _cx: &mut Cx, title: String, text: String, kind: i32) -> bool {
        show_message(&title, &text, kind)
    }

    pub fn showWindow(&self, cx: &mut Cx) {
        rdil_ui::app_window::show(cx);
    }

    pub fn hideWindow(&self, cx: &mut Cx) {
        rdil_ui::app_window::hide(cx);
    }

    pub fn toggleWindow(&self, cx: &mut Cx) {
        if rdil_ui::app_window::shown(cx) {
            self.hideWindow(cx);
        } else {
            self.showWindow(cx);
        }
    }

    pub fn setCloseHidesWindow(&self, cx: &mut Cx, on: bool) {
        rdil_ui::app_window::set_close_hides(cx, on);
    }

    pub fn quit(&self, cx: &mut Cx) {
        rdil_ui::app_window::quit(cx);
    }

    pub fn on_activated(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.activated.borrow_mut().push(f);
    }
    pub fn on_triggered(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.triggered.borrow_mut().push(f);
    }
    pub fn on_message_clicked(&self, f: Box<dyn Fn()>) {
        self.inner.sig.message.borrow_mut().push(Box::new(move |()| f()));
    }
}

thread_local! {
    /// the host's "is the app's window shown" (app_window's hook), kept at install
    static SHOWN_HOOK: std::cell::Cell<Option<fn() -> bool>> = const { std::cell::Cell::new(None) };
}

/// setMenu's lists as items (a list shorter than the ids: its defaults).
pub fn menu_of(ids: &[String], texts: &[String], flags: &[i32], parents: &[String]) -> Vec<MenuItem> {
    ids.iter()
        .enumerate()
        .map(|(i, id)| {
            let f = flags.get(i).copied().unwrap_or(1);
            MenuItem { id: id.clone(), text: texts.get(i).cloned().unwrap_or_default(), enabled: f & 1 != 0, checkable: f & 2 != 0, checked: f & 4 != 0, separator: f & 8 != 0, parent: parents.get(i).cloned().unwrap_or_default() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_unflattens() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let m = menu_of(&s(&["a", "", "q", "sub"]), &s(&["A", "", "Quiet"]), &[1, 8, 7], &s(&["", "", "", "a"]));
        assert_eq!(m.len(), 4);
        assert!(m[1].separator);
        assert!(m[2].checkable && m[2].checked && m[2].enabled);
        assert_eq!(m[3].text, "");
        assert!(m[3].enabled, "no flag: enabled");
        assert_eq!(m[3].parent, "a");
    }

    #[test]
    fn state_moves_only_on_change() {
        let r0 = state().revision;
        set_tooltip("x");
        set_tooltip("x");
        assert_eq!(state().revision, r0.wrapping_add(1));
        set_icon_rgba(vec![0; 3], 1, 1);
        assert!(state().rgba.is_empty(), "a size that does not match: the app's icon");
        set_icon_rgba(vec![1; 16], 2, 2);
        assert_eq!((state().w, state().h), (2, 2));
        assert!(!show_message("t", "x", 0), "no icon up");
    }

    #[test]
    fn events_reach_the_owner_only() {
        let a = TrayIconClient::default();
        let got = Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        a.on_triggered(Box::new(move |id| g.borrow_mut().push(id)));
        a.own();
        triggered("quit");
        let b = TrayIconClient::default();
        b.own();
        triggered("other");
        assert_eq!(*got.borrow(), vec!["quit".to_string()]);
        drop(b);
        triggered("none");
        assert_eq!(got.borrow().len(), 1);
    }
}
