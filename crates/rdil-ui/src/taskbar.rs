//! The progress bar on a window's taskbar button (DIL's dil_taskbar_progress.cpp, the
//! shared half; the app's TASKBAR_PROGRESS): `Dil.taskbarProgress.start()`, `.set(40)`,
//! `.pause()`, `.error()`, `.end()`, each for a Window when given one (none is the app's
//! own), and `.available()`. What each window shows is kept here and handed to the
//! window host ([`crate::window::WindowHost::taskbar`]), which draws it (the Windows host's
//! ITaskbarList3; DIL's Linux and Mac backends are owed, as is a phone's: available() is
//! false there and every call does nothing).

use crate::cx::Cx;
use crate::window::{WindowId, window_of};
use crate::item::ItemId;

/// What a button shows (dil::taskbar_progress::detail::Mode).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    None,
    Indeterminate,
    Normal,
    Paused,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub mode: Mode,
    /// 0..100
    pub value: f64,
}

/// Whether this platform shows one.
pub fn available(cx: &Cx) -> bool {
    cx.windows.host_ref().is_some_and(|h| h.taskbar_available())
}

/// 0..100; NaN is 0.
fn clamp_percent(v: f64) -> f64 {
    if v >= 0.0 { v.min(100.0) } else { 0.0 }
}

fn change(cx: &mut Cx, window: Option<ItemId>, how: impl FnOnce(&mut State)) {
    if !available(cx) {
        return;
    }
    let w = window_of(cx, window).unwrap_or(WindowId::MAIN);
    let ws = &mut cx.windows;
    // windows that went: their entries with them
    let live: Vec<bool> = ws.taskbar.iter().map(|e| ws.alive(e.0)).collect();
    let mut i = 0;
    ws.taskbar.retain(|_| {
        i += 1;
        live[i - 1]
    });
    let at = match ws.taskbar.iter().position(|e| e.0 == w) {
        Some(at) => at,
        None => {
            ws.taskbar.push((w, State::default()));
            ws.taskbar.len() - 1
        }
    };
    let before = ws.taskbar[at].1;
    how(&mut ws.taskbar[at].1);
    let now = ws.taskbar[at].1;
    if now == before {
        return;
    }
    if let Some(h) = ws.host_mut() {
        h.taskbar(w, now);
    }
}

/// Indeterminate: busy, no end known.
pub fn start(cx: &mut Cx, window: Option<ItemId>) {
    change(cx, window, |s| *s = State { mode: Mode::Indeterminate, value: 0.0 });
}

/// `percent` done (0..100).
pub fn set(cx: &mut Cx, percent: f64, window: Option<ItemId>) {
    let v = clamp_percent(percent);
    change(cx, window, |s| *s = State { mode: Mode::Normal, value: v });
}

/// Paused, or failed: the bar's colour, at its value (full when it had none).
fn colour(s: &mut State, m: Mode) {
    if matches!(s.mode, Mode::None | Mode::Indeterminate) {
        s.value = 100.0;
    }
    s.mode = m;
}

pub fn pause(cx: &mut Cx, window: Option<ItemId>) {
    change(cx, window, |s| colour(s, Mode::Paused));
}

pub fn error(cx: &mut Cx, window: Option<ItemId>) {
    change(cx, window, |s| colour(s, Mode::Error));
}

/// No bar.
pub fn end(cx: &mut Cx, window: Option<ItemId>) {
    change(cx, window, |s| *s = State::default());
}

/// What window `w` shows now.
pub fn current(cx: &Cx, w: WindowId) -> State {
    cx.windows.taskbar.iter().find(|e| e.0 == w).map_or_else(State::default, |e| e.1)
}
