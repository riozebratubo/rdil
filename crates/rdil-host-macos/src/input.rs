//! A window's pointer as the frames take it (DIL's host::Window's `in`, `held`, `at`,
//! `hovering`): AppKit's events written into it as they come, the tree told once a frame.

use rdil_core::keys::{ControlModifier, ShiftModifier};
use rdil_sys::macos::appkit::Event;
use rdil_ui::desktop::{Change, MouseState, PointerInput};
use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, MIDDLE_BUTTON, PointerDevice, RIGHT_BUTTON};

#[derive(Debug)]
pub struct WinInput {
    pub input: PointerInput,
    pub mouse: MouseState,
    /// AppKit took the pointer (a drag out): what is held ends as a cancel
    pub cancel: bool,
    /// the pointer went out: told once
    pub pointer_left: bool,
}

impl Default for WinInput {
    fn default() -> WinInput {
        WinInput { input: PointerInput { all_buttons: true, wheel_mods: -1, ..PointerInput::default() }, mouse: MouseState::default(), cancel: false, pointer_left: false }
    }
}

/// A window's pointer, as the tree hears it.
pub fn feed(w: &mut WinInput, tree: &mut rdil_ui::item::Tree, t: f64) {
    if std::mem::take(&mut w.cancel) {
        if w.mouse.held != 0 {
            tree.cancel_input(t);
            w.mouse.held = 0;
        }
        w.input.changes.clear();
    }
    rdil_ui::desktop::feed_pointer(&mut w.input, &mut w.mouse, t, tree);
    if std::mem::take(&mut w.pointer_left) {
        if w.mouse.hovering {
            tree.leave(t);
            w.mouse.hovering = false;
        }
        w.mouse.at = (-1.0e9, -1.0e9);
        w.input.valid = false;
    }
}

/// What a pointer event is for the tree.
pub enum Pointer {
    /// written into the window's PointerInput
    Fed,
    /// a side button: Back (`true`) or Forward, down or up
    Side(bool, bool),
    /// a touch point (a trackpad pinch or rotation)
    Touch(InputEvent),
    Not,
}

/// One of AppKit's pointer events into a window's input. `mods` are logical.
pub fn pointer(w: &mut WinInput, e: &Event, t: f64) -> Pointer {
    let at = |w: &mut WinInput, x: f32, y: f32| {
        (w.input.x, w.input.y, w.input.valid) = (x, y, true);
    };
    match *e {
        Event::Button { down, button, x, y, flags, .. } => {
            let b = match button {
                0 => LEFT_BUTTON,
                1 => RIGHT_BUTTON,
                2 => MIDDLE_BUTTON,
                3 => return Pointer::Side(true, down),
                4 => return Pointer::Side(false, down),
                _ => return Pointer::Not,
            };
            let mods = rdil_core::keys::from_host(crate::keys::dil_mods(flags));
            // capped: a host that draws no frames (minimised) takes none of them
            if w.input.changes.len() < 256 {
                w.input.changes.push(Change { down, x, y, button: b, mods });
            }
            at(w, x, y);
            Pointer::Fed
        }
        Event::Move { x, y, .. } => {
            at(w, x, y);
            Pointer::Fed
        }
        Event::Exit { .. } => {
            w.pointer_left = true;
            Pointer::Fed
        }
        Event::Wheel { x, y, dx, dy, .. } => {
            at(w, x, y);
            w.input.wheel_y += dy;
            w.input.wheel_x += dx;
            Pointer::Fed
        }
        Event::DoubleClick { x, y, .. } => {
            for _ in 0..2 {
                if w.input.changes.len() < 254 {
                    w.input.changes.push(Change { down: true, x, y, button: LEFT_BUTTON, mods: -1 });
                    w.input.changes.push(Change { down: false, x, y, button: LEFT_BUTTON, mods: -1 });
                }
            }
            at(w, x, y);
            Pointer::Fed
        }
        Event::Touch { id, phase, x, y, .. } => {
            let kind = match phase {
                0 => InputKind::Press,
                1 => InputKind::Move,
                _ => InputKind::Release,
            };
            Pointer::Touch(InputEvent { kind, device: PointerDevice::Touch, button: LEFT_BUTTON, id, x, y, pressure: 1.0, time: t, ..InputEvent::default() })
        }
        _ => Pointer::Not,
    }
}

/// ⌘[ is Back, as in Safari and Finder (DIL's decision 11).
pub fn is_back_shortcut(key: i32, logical_mods: i32) -> bool {
    key == '[' as i32 && logical_mods & !ShiftModifier == ControlModifier
}

/// The Edit menu's commands, as the keys that do them (Ctrl is ⌘).
pub fn edit_key(c: rdil_sys::macos::appkit::EditCommand) -> (i32, i32) {
    use rdil_sys::macos::appkit::EditCommand as E;
    match c {
        E::Undo => ('Z' as i32, ControlModifier),
        E::Redo => ('Z' as i32, ControlModifier | ShiftModifier),
        E::Cut => ('X' as i32, ControlModifier),
        E::Copy => ('C' as i32, ControlModifier),
        E::Paste => ('V' as i32, ControlModifier),
        E::SelectAll => ('A' as i32, ControlModifier),
    }
}
