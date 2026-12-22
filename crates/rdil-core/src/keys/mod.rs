//! Key codes and modifier bits, with their values (DIL's dil_keycodes.h), and key
//! sequences from their text (dil_keyseq.h).
//!
//! What a Keys handler compares `key` and `modifiers` against, what `Dil.Key_Left` and
//! `Dil.ControlModifier` compile to, and what every host turns its own key codes into, so
//! one screen reads the same key everywhere. rdilc uses this too, for the names.
//!
//! The constants are generated from dil_keycodes.h into `codes.rs`
//! (tools/rdilc-port/gen_sema_tables.py); the rest is written here as DIL writes it.

#![allow(non_upper_case_globals)]

mod codes;
pub mod seq;

pub use codes::*;

/// Which physical key a modifier of a shortcut is, per platform: `Ctrl+S` means the
/// platform's command key -- Control on Android, Windows and Linux, Command on the Mac
/// The two tables are identity everywhere but the Mac.
pub const fn swap_ctrl_meta(mods: i32) -> i32 {
    (mods & !(ControlModifier | MetaModifier))
        | (if mods & ControlModifier != 0 { MetaModifier } else { 0 })
        | (if mods & MetaModifier != 0 { ControlModifier } else { 0 })
}

pub const fn from_host_on(mods: i32, mac: bool) -> i32 {
    if mac { swap_ctrl_meta(mods) } else { mods }
}

pub const fn to_host_on(mods: i32, mac: bool) -> i32 {
    if mac { swap_ctrl_meta(mods) } else { mods }
}

pub const HOST_IS_MAC: bool = cfg!(target_vendor = "apple");

pub const fn from_host(mods: i32) -> i32 {
    from_host_on(mods, HOST_IS_MAC)
}

pub const fn to_host(mods: i32) -> i32 {
    to_host_on(mods, HOST_IS_MAC)
}

/// A `Dil.<name>` the compiler turns into a number.
#[derive(Clone, Copy, Debug)]
pub struct Named {
    pub name: &'static str,
    pub code: i32,
}

const fn n(name: &'static str, code: i32) -> Named {
    Named { name, code }
}

/// Every `Dil.<name>` the compiler turns into a number. The digits and the letters are ASCII
/// too, and ASCII: Dil.Key_7 is '7', Dil.Key_Q is 'Q'.
pub static NAMED: &[Named] = &[
    n("Key_Escape", Key_Escape), n("Key_Tab", Key_Tab), n("Key_Backtab", Key_Backtab),
    n("Key_Backspace", Key_Backspace), n("Key_Return", Key_Return), n("Key_Enter", Key_Enter),
    n("Key_Insert", Key_Insert), n("Key_Delete", Key_Delete), n("Key_Pause", Key_Pause),
    n("Key_Print", Key_Print), n("Key_Home", Key_Home), n("Key_End", Key_End),
    n("Key_Left", Key_Left), n("Key_Up", Key_Up), n("Key_Right", Key_Right),
    n("Key_Down", Key_Down), n("Key_PageUp", Key_PageUp), n("Key_PageDown", Key_PageDown),
    n("Key_Shift", Key_Shift), n("Key_Control", Key_Control), n("Key_Meta", Key_Meta),
    n("Key_Alt", Key_Alt), n("Key_CapsLock", Key_CapsLock), n("Key_NumLock", Key_NumLock),
    n("Key_F1", Key_F1), n("Key_F2", Key_F2), n("Key_F3", Key_F3), n("Key_F4", Key_F4),
    n("Key_F5", Key_F5), n("Key_F6", Key_F6), n("Key_F7", Key_F7), n("Key_F8", Key_F8),
    n("Key_F9", Key_F9), n("Key_F10", Key_F10), n("Key_F11", Key_F11), n("Key_F12", Key_F12),
    n("Key_Menu", Key_Menu), n("Key_Back", Key_Back), n("Key_Forward", Key_Forward),
    n("Key_VolumeDown", Key_VolumeDown), n("Key_VolumeMute", Key_VolumeMute),
    n("Key_VolumeUp", Key_VolumeUp),
    n("Key_Select", Key_Select), n("Key_Yes", Key_Yes), n("Key_No", Key_No),
    n("Key_Cancel", Key_Cancel),
    n("Key_Context1", Key_Context1), n("Key_Context2", Key_Context2),
    n("Key_Context3", Key_Context3), n("Key_Context4", Key_Context4),
    n("Key_Call", Key_Call), n("Key_Hangup", Key_Hangup), n("Key_Flip", Key_Flip),
    n("Key_Space", Key_Space), n("Key_Asterisk", Key_Asterisk), n("Key_Plus", Key_Plus),
    n("Key_Comma", Key_Comma), n("Key_Minus", Key_Minus), n("Key_Period", Key_Period),
    n("Key_Slash", Key_Slash),
    n("Key_0", b'0' as i32), n("Key_1", b'1' as i32), n("Key_2", b'2' as i32), n("Key_3", b'3' as i32),
    n("Key_4", b'4' as i32), n("Key_5", b'5' as i32), n("Key_6", b'6' as i32), n("Key_7", b'7' as i32),
    n("Key_8", b'8' as i32), n("Key_9", b'9' as i32),
    n("Key_A", b'A' as i32), n("Key_B", b'B' as i32), n("Key_C", b'C' as i32), n("Key_D", b'D' as i32),
    n("Key_E", b'E' as i32), n("Key_F", b'F' as i32), n("Key_G", b'G' as i32), n("Key_H", b'H' as i32),
    n("Key_I", b'I' as i32), n("Key_J", b'J' as i32), n("Key_K", b'K' as i32), n("Key_L", b'L' as i32),
    n("Key_M", b'M' as i32), n("Key_N", b'N' as i32), n("Key_O", b'O' as i32), n("Key_P", b'P' as i32),
    n("Key_Q", b'Q' as i32), n("Key_R", b'R' as i32), n("Key_S", b'S' as i32), n("Key_T", b'T' as i32),
    n("Key_U", b'U' as i32), n("Key_V", b'V' as i32), n("Key_W", b'W' as i32), n("Key_X", b'X' as i32),
    n("Key_Y", b'Y' as i32), n("Key_Z", b'Z' as i32),
    n("NoModifier", NoModifier), n("ShiftModifier", ShiftModifier),
    n("ControlModifier", ControlModifier), n("AltModifier", AltModifier),
    n("MetaModifier", MetaModifier), n("KeypadModifier", KeypadModifier),
    n("KeyboardModifierMask", KeyboardModifierMask),
    // Dil.DropAction: Drag.supportedActions, Drag.proposedAction, a drop's action
    n("IgnoreAction", 0), n("CopyAction", 1), n("MoveAction", 2), n("LinkAction", 4),
];
