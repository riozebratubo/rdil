//! Keys as the screen gets them (DIL's dil_desktop_cocoa.mm, "Keys"): the key number for a
//! Mac virtual key code, and the modifier bits for NSEventModifierFlags.
//!
//! The modifiers are physical here (⌘ Meta, ⌃ Control) and the host makes them logical
//! with `rdil_core::keys::from_host`: Ctrl means ⌘, the rule (DIL's decision 9).

use rdil_core::keys::*;
use rdil_sys::macos::appkit::{FLAG_COMMAND, FLAG_CONTROL, FLAG_OPTION, FLAG_SHIFT};

/// NSEventModifierFlags -> modifier bits, physical.
pub fn dil_mods(flags: u64) -> i32 {
    let mut m = 0;
    if flags & FLAG_SHIFT != 0 {
        m |= ShiftModifier;
    }
    if flags & FLAG_CONTROL != 0 {
        m |= ControlModifier;
    }
    if flags & FLAG_OPTION != 0 {
        m |= AltModifier;
    }
    if flags & FLAG_COMMAND != 0 {
        m |= MetaModifier;
    }
    m
}

/// The key number for the key under `code` (a kVK_ code), 0 for none, and whether it is the
/// number pad's. `bare` is what the key types with no modifier: everything that is not a
/// named key is named by it, as is usual (an AZERTY 'A' is Key_A), upper-cased.
pub fn dil_key(code: u16, bare: &str) -> (i32, bool) {
    let named = match code {
        0x24 => Key_Return,
        0x4C => return (Key_Enter, true),
        0x30 => Key_Tab,
        0x31 => Key_Space,
        0x33 => Key_Backspace,
        0x75 => Key_Delete,
        0x35 => Key_Escape,
        // physical: swapped on the Mac (from_host)
        0x37 | 0x36 => Key_Meta,
        0x38 | 0x3C => Key_Shift,
        0x39 => Key_CapsLock,
        0x3A | 0x3D => Key_Alt,
        0x3B | 0x3E => Key_Control,
        0x3F => return (0, false),
        0x7A => Key_F1,
        0x78 => Key_F1 + 1,
        0x63 => Key_F1 + 2,
        0x76 => Key_F1 + 3,
        0x60 => Key_F1 + 4,
        0x61 => Key_F1 + 5,
        0x62 => Key_F1 + 6,
        0x64 => Key_F1 + 7,
        0x65 => Key_F1 + 8,
        0x6D => Key_F1 + 9,
        0x67 => Key_F1 + 10,
        0x6F => Key_F1 + 11,
        0x69 => Key_F1 + 12,
        0x6B => Key_F1 + 13,
        0x71 => Key_F1 + 14,
        0x6A => Key_F1 + 15,
        0x40 => Key_F1 + 16,
        0x4F => Key_F1 + 17,
        0x50 => Key_F1 + 18,
        0x5A => Key_F1 + 19,
        // where Insert is on a PC keyboard
        0x72 => Key_Insert,
        0x73 => Key_Home,
        0x77 => Key_End,
        0x74 => Key_PageUp,
        0x79 => Key_PageDown,
        0x7B => Key_Left,
        0x7C => Key_Right,
        0x7E => Key_Up,
        0x7D => Key_Down,
        0x48 => Key_VolumeUp,
        0x49 => Key_VolumeDown,
        0x4A => Key_VolumeMute,
        _ => 0,
    };
    if named != 0 {
        return (named, false);
    }
    // the number pad's digits and operators: named by what they type, marked as the pad's
    let keypad = matches!(code, 0x52..=0x59 | 0x5B | 0x5C | 0x41 | 0x43 | 0x45 | 0x47 | 0x4B | 0x4E | 0x51);
    let mut chars = bare.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return (0, keypad) };
    if ('\u{F700}'..='\u{F8FF}').contains(&c) || c < ' ' || c == '\u{7f}' {
        return (0, keypad);
    }
    // A letter key is named by its upper case: 'a' -> Key_A, but also é, Cyrillic, Greek
    let up = c.to_uppercase().next().unwrap_or(c);
    (up as i32, keypad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_and_typed() {
        assert_eq!(dil_key(0x24, "\r"), (Key_Return, false));
        assert_eq!(dil_key(0x4C, "\u{3}"), (Key_Enter, true));
        assert_eq!(dil_key(0x00, "a"), ('A' as i32, false));
        assert_eq!(dil_key(0x00, "é"), ('É' as i32, false));
        assert_eq!(dil_key(0x53, "1"), ('1' as i32, true));
        assert_eq!(dil_key(0x7B, "\u{F702}"), (Key_Left, false));
        assert_eq!(dil_key(0x67, ""), (Key_F11, false));
        assert_eq!(dil_key(0x3F, ""), (0, false));
    }

    #[test]
    fn command_is_control() {
        let m = dil_mods(FLAG_COMMAND | FLAG_SHIFT);
        assert_eq!(m, MetaModifier | ShiftModifier);
        assert_eq!(rdil_core::keys::from_host(m), ControlModifier | ShiftModifier);
    }
}
