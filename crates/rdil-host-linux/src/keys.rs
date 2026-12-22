//! Keys as the screen gets them (DIL's dil_desktop_linux.cpp): the key number for an X
//! keysym, a keyboard that makes a press into one, and a cursor shape's name.

use rdil_core::keys::*;
use rdil_sys::linux::xkb::{Keyboard, keysym_to_utf32};

const XK_ISO_LEFT_TAB: u32 = 0xfe20;

/// The key number for an X keysym (0 when there is none), and whether it is the number pad's.
/// The keysym is the key's own, with no modifier: a key is named by what it types
/// unshifted.
pub fn dil_key_from_keysym(sym: u32) -> (i32, bool) {
    let plain = |k: i32| (k, false);
    let pad = |k: i32| (k, true);
    match sym {
        0x61..=0x7a => return plain((sym - 0x20) as i32),
        0x41..=0x5a | 0x30..=0x39 => return plain(sym as i32),
        0xffb0..=0xffb9 => return pad(('0' as u32 + (sym - 0xffb0)) as i32),
        0xffbe..=0xffd5 => return plain(Key_F1 + (sym - 0xffbe) as i32),
        _ => {}
    }
    match sym {
        0xff1b => plain(Key_Escape),
        0xff09 => plain(Key_Tab),
        XK_ISO_LEFT_TAB => plain(Key_Backtab),
        0xff08 => plain(Key_Backspace),
        0xff0d => plain(Key_Return),
        0xff8d => pad(Key_Enter),
        0xff63 => plain(Key_Insert),
        0xffff => plain(Key_Delete),
        0xff13 => plain(Key_Pause),
        0xff61 => plain(Key_Print),
        0xff50 => plain(Key_Home),
        0xff57 => plain(Key_End),
        0xff51 => plain(Key_Left),
        0xff52 => plain(Key_Up),
        0xff53 => plain(Key_Right),
        0xff54 => plain(Key_Down),
        0xff55 => plain(Key_PageUp),
        0xff56 => plain(Key_PageDown),
        0xff95 => pad(Key_Home),
        0xff9c => pad(Key_End),
        0xff96 => pad(Key_Left),
        0xff97 => pad(Key_Up),
        0xff98 => pad(Key_Right),
        0xff99 => pad(Key_Down),
        0xff9a => pad(Key_PageUp),
        0xff9b => pad(Key_PageDown),
        0xff9e => pad(Key_Insert),
        0xff9f => pad(Key_Delete),
        0xffe1 | 0xffe2 => plain(Key_Shift),
        0xffe3 | 0xffe4 => plain(Key_Control),
        0xffe9 | 0xffea | 0xfe03 => plain(Key_Alt),
        0xffeb | 0xffec | 0xffe7 | 0xffe8 => plain(Key_Meta),
        0xffe5 => plain(Key_CapsLock),
        0xff7f => plain(Key_NumLock),
        0xff67 => plain(Key_Menu),
        0x1008_ff26 => plain(Key_Back),
        0x1008_ff27 => plain(Key_Forward),
        0x1008_ff11 => plain(Key_VolumeDown),
        0x1008_ff12 => plain(Key_VolumeMute),
        0x1008_ff13 => plain(Key_VolumeUp),
        0x20 => plain(Key_Space),
        0xff80 => pad(Key_Space),
        0xffaa => pad('*' as i32),
        0xffab => pad('+' as i32),
        0xffad => pad('-' as i32),
        0xffae | 0xffac => pad('.' as i32),
        0xffaf => pad('/' as i32),
        0xffbd => pad('=' as i32),
        // printable ASCII punctuation is its own code
        0x21..=0x7e => plain(sym as i32),
        // anything else with a Unicode value: such a key is named by the character
        0x0100_0100..=0x0110_ffff => plain((sym - 0x0100_0000) as i32),
        _ => plain(0),
    }
}

/// A key press made into what the screen is told.
#[derive(Clone, Debug, Default)]
pub struct Key {
    /// Its number, 0 when there is none
    pub key: i32,
    pub mods: i32,
    pub text: String,
    pub repeats: bool,
    /// part of a compose sequence: no key event
    pub dead: bool,
}

/// Modifier bits for the keyboard's state.
pub fn modifiers(k: &Keyboard) -> i32 {
    let (shift, ctrl, alt, logo) = k.modifiers();
    let mut m = 0;
    if shift {
        m |= ShiftModifier;
    }
    if ctrl {
        m |= ControlModifier;
    }
    if alt {
        m |= AltModifier;
    }
    if logo {
        m |= MetaModifier;
    }
    m
}

/// `code` is the evdev code. None when there is nothing to send.
pub fn press(k: &mut Keyboard, code: u32, down: bool) -> Option<Key> {
    let p = k.press(code, down)?;
    let (mut key, mut keypad) = dil_key_from_keysym(p.base);
    // Shift+Tab is its own key in the key numbers
    if p.sym == XK_ISO_LEFT_TAB {
        key = Key_Backtab;
    }
    // a key with a number-pad level only under NumLock: the effective symbol says
    let mut pad2 = false;
    if key == 0 {
        (key, pad2) = dil_key_from_keysym(p.sym);
    }
    // a letter outside the Unicode keysym range (Latin-1 and the legacy blocks): by its
    // character, upper-cased
    if key == 0 {
        let mut u = keysym_to_utf32(p.base);
        if u < 0x20 || u == 0x7f || (0x80..0xa0).contains(&u) {
            u = keysym_to_utf32(p.sym);
        }
        if (0xa0..=0x10_ffff).contains(&u) {
            key = char::from_u32(u).map_or(0, |c| c.to_uppercase().next().map_or(u as i32, |c| c as i32));
        }
    }
    keypad |= pad2;
    let mut mods = modifiers(k);
    if keypad {
        mods |= KeypadModifier;
    }
    let mut out = Key { key, mods, text: String::new(), repeats: p.repeats, dead: false };
    if !down {
        return (key != 0).then_some(out);
    }
    if p.composing {
        out.dead = true;
        return Some(out);
    }
    // control characters are not text: Ctrl+C is a shortcut, Enter and Tab are keys
    let control = p.text.chars().next().is_none_or(|c| c < ' ' || c == '\u{7f}');
    if !control && mods & (ControlModifier | AltModifier | MetaModifier) == 0 {
        out.text = p.text;
    }
    (key != 0 || !out.text.is_empty()).then_some(out)
}

/// Alt+Left is Key_Back, as in a browser and in Explorer; the Alt is dropped so that a Back
/// handler does not see a modified key.
pub fn back_for_alt_left(key: i32, mods: i32) -> (i32, i32) {
    if key == Key_Left && mods & AltModifier != 0 && mods & (ControlModifier | ShiftModifier | KeypadModifier) == 0 { (Key_Back, 0) } else { (key, mods) }
}

/// A Dil.CursorShape as the cursor themes name it (the CSS names); None for BlankCursor.
pub fn cursor_name(dil_shape: i32) -> Option<&'static str> {
    Some(match dil_shape {
        2 => "crosshair",
        3 => "wait",
        4 => "text",
        5 => "ns-resize",
        6 => "ew-resize",
        7 => "nesw-resize",
        8 => "nwse-resize",
        9 | 20 => "move",
        10 => return None,
        11 => "row-resize",
        12 => "col-resize",
        13 => "pointer",
        14 => "not-allowed",
        15 => "help",
        16 => "progress",
        17 => "grab",
        18 => "grabbing",
        19 => "copy",
        21 => "alias",
        _ => "default",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms() {
        assert_eq!(dil_key_from_keysym('a' as u32), (Key_A, false));
        assert_eq!(dil_key_from_keysym(0xffb5), ('5' as i32, true));
        assert_eq!(dil_key_from_keysym(0xff51), (Key_Left, false));
        assert_eq!(dil_key_from_keysym(0x0100_20ac), (0x20ac, false));
        assert_eq!(back_for_alt_left(Key_Left, AltModifier), (Key_Back, 0));
        assert_eq!(back_for_alt_left(Key_Left, AltModifier | ShiftModifier), (Key_Left, AltModifier | ShiftModifier));
    }
}
