//! The app's own window, as something to show, hide and quit from native code (DIL's
//! dil_app_window.h): what a tray icon needs -- "Show" brings the window back, closing it
//! only hides it while the icon is up, "Exit" really quits.
//!
//! A desktop host installs its hooks once; with none (Android, iOS, the preview, a test)
//! every call answers false and changes nothing. The hooks are plain functions: a host
//! reaches its own window without the context.

use crate::cx::Cx;

#[derive(Clone, Copy, Debug, Default)]
pub struct Hooks {
    /// shown, restored if minimised, and brought to the front
    pub show: Option<fn()>,
    /// off the screen and the taskbar, the app still running
    pub hide: Option<fn()>,
    pub shown: Option<fn() -> bool>,
    /// closes the app for real, whatever close_hides() says
    pub quit: Option<fn()>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AppWindow {
    hooks: Hooks,
    close_hides: bool,
    start_hidden: bool,
    guard: Option<fn(&Cx) -> bool>,
}

/// The host's, once.
pub fn install(cx: &mut Cx, h: Hooks) {
    cx.app_window.hooks = h;
}

/// The host's hooks (plain functions: callable where the context is not at hand).
pub fn hooks(cx: &Cx) -> Hooks {
    cx.app_window.hooks
}

pub fn available(cx: &Cx) -> bool {
    cx.app_window.hooks.show.is_some()
}

pub fn show(cx: &Cx) -> bool {
    cx.app_window.hooks.show.map(|f| f()).is_some()
}

pub fn hide(cx: &Cx) -> bool {
    cx.app_window.hooks.hide.map(|f| f()).is_some()
}

pub fn shown(cx: &Cx) -> bool {
    cx.app_window.hooks.shown.is_none_or(|f| f())
}

/// Ends the app: the host's own quit, past close_hides().
pub fn quit(cx: &Cx) -> bool {
    cx.app_window.hooks.quit.map(|f| f()).is_some()
}

/// While on, the user closing the app's window hides it instead of ending the app.
pub fn set_close_hides(cx: &mut Cx, on: bool) {
    cx.app_window.close_hides = on;
}

pub fn close_hides(cx: &Cx) -> bool {
    let a = &cx.app_window;
    a.close_hides && a.hooks.hide.is_some() && a.guard.is_none_or(|g| g(cx))
}

/// Asked by close_hides() as the window closes: false and the close really closes (the
/// tray sets it to "an icon is in the tray").
pub fn set_close_hides_guard(cx: &mut Cx, ok: Option<fn(&Cx) -> bool>) {
    cx.app_window.guard = ok;
}

/// Before run(): the window is not shown when the app starts.
pub fn set_start_hidden(cx: &mut Cx, on: bool) {
    cx.app_window.start_hidden = on;
}

pub fn start_hidden(cx: &Cx) -> bool {
    cx.app_window.start_hidden
}
