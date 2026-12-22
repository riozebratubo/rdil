//! A progress bar on a window's taskbar button (DIL's dil_taskbar_progress_win32.cpp and
//! dil_taskbar_progress.cpp's per-window state): what the TASKBAR_PROGRESS module (R14)
//! drives. A button exists only once the shell has made it -- the window's first showing,
//! after a hide to the tray, an Explorer restart -- and the shell says so with
//! "TaskbarButtonCreated", on which what the window shows is put back. A call made before
//! the button exists waits for that message.

use rdil_sys::taskbar as tb;
use rdil_sys::win::{self as w, Hwnd};
use std::cell::RefCell;

/// What a window's bar shows (dil::taskbar_progress::detail::Mode).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

thread_local! {
    static SHOWN: RefCell<Vec<(Hwnd, State)>> = const { RefCell::new(Vec::new()) };
    static FILTERED: RefCell<Vec<Hwnd>> = const { RefCell::new(Vec::new()) };
}

/// "TaskbarButtonCreated"'s number.
pub fn button_created_id() -> u32 {
    thread_local! {
        static ID: u32 = w::register_window_message("TaskbarButtonCreated");
    }
    ID.with(|i| *i)
}

fn show(h: Hwnd, s: State) {
    match s.mode {
        Mode::None => tb::set(h, tb::TBPF_NOPROGRESS, None),
        Mode::Indeterminate => tb::set(h, tb::TBPF_INDETERMINATE, None),
        Mode::Normal | Mode::Paused | Mode::Error => {
            let st = match s.mode {
                Mode::Paused => tb::TBPF_PAUSED,
                Mode::Error => tb::TBPF_ERROR,
                _ => tb::TBPF_NORMAL,
            };
            tb::set(h, st, Some((s.value * 100.0).round().clamp(0.0, 10000.0) as u64));
        }
    }
}

/// The bar of window `h` as `s` says.
pub fn apply(h: Hwnd, s: State) {
    SHOWN.with(|v| {
        let mut v = v.borrow_mut();
        v.retain(|x| w::is_window(x.0));
        match v.iter_mut().find(|x| x.0 == h) {
            Some(x) => x.1 = s,
            None => v.push((h, s)),
        }
    });
    if h.is_null() {
        return;
    }
    // an elevated app gets the message from a non-elevated Explorer only when it lets it
    FILTERED.with(|f| {
        let mut f = f.borrow_mut();
        f.retain(|x| w::is_window(*x));
        if !f.contains(&h) {
            f.push(h);
            tb::allow_message(h, button_created_id());
        }
    });
    show(h, s);
}

pub fn current(h: Hwnd) -> State {
    SHOWN.with(|v| v.borrow().iter().find(|x| x.0 == h).map_or(State::default(), |x| x.1))
}

/// A window's message: true when it was "TaskbarButtonCreated", and what the window shows
/// was put back (the taskbar object made afresh: it may be a gone Explorer's).
pub fn button_message(h: Hwnd, msg: u32) -> bool {
    let id = button_created_id();
    if id == 0 || msg != id {
        return false;
    }
    let s = current(h);
    if s.mode != Mode::None {
        tb::drop_list();
        show(h, s);
    }
    true
}
