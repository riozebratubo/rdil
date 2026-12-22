//! Pointers and keys into the runtime (DIL's dil_android.cpp forward_motion, hold_key and
//! what they need).
//!
//! A key the runtime has a name for is held until the next frame has routed it, and
//! finished then as its handlers left it: the rule for Back and the volume keys. It
//! costs a key the system does act on one frame.

use rdil_core::keys;
use rdil_sys::android::jni::{Env, Global, Val};
use rdil_sys::android::ndk::{Key, MotionEvent, Pointer};
use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, MIDDLE_BUTTON, PointerDevice, RIGHT_BUTTON};
use rdil_ui::item::Tree;
use std::cell::RefCell;

fn device_of(p: &Pointer) -> PointerDevice {
    match p.tool {
        3 => PointerDevice::Mouse,
        2 | 4 => PointerDevice::Stylus, // an eraser too
        _ => PointerDevice::Touch,
    }
}

/// The button a mouse press or release is about; a finger is the left one.
fn button_of(buttons: i32) -> u8 {
    if buttons & 2 != 0 {
        RIGHT_BUTTON
    } else if buttons & 4 != 0 {
        MIDDLE_BUTTON
    } else {
        LEFT_BUTTON
    }
}

/// A motion event: every pointer as presses, moves and releases, with the tool type as the
/// device; a mouse wheel as a wheel.
pub(crate) fn forward_motion(tree: &mut Tree, e: &MotionEvent) {
    const DOWN: i32 = 0;
    const UP: i32 = 1;
    const MOVE: i32 = 2;
    const CANCEL: i32 = 3;
    const POINTER_DOWN: i32 = 5;
    const POINTER_UP: i32 = 6;
    const SCROLL: i32 = 8;
    let time = e.time_ns as f64 / 1.0e9;
    let event = |kind, p: &Pointer, pressure| InputEvent { kind, device: device_of(p), button: button_of(e.buttons), id: p.id, x: p.x, y: p.y, pressure, time, ..InputEvent::default() };
    let about = e.pointers.get(if matches!(e.action, POINTER_DOWN | POINTER_UP) { e.index } else { 0 });
    match (e.action, about) {
        (DOWN | POINTER_DOWN, Some(p)) => tree.push_input(event(InputKind::Press, p, p.pressure)),
        // Only where each pointer is now: the history batched with it would only sharpen a
        // velocity the latest samples already give.
        (MOVE, _) => {
            for p in &e.pointers {
                tree.push_input(InputEvent { button: LEFT_BUTTON, ..event(InputKind::Move, p, p.pressure) });
            }
        }
        (UP | POINTER_UP, Some(p)) => tree.push_input(event(InputKind::Release, p, 1.0)),
        (CANCEL, _) => tree.cancel_input(time),
        // Android's axes already point DIL's way: vertical positive away from the user,
        // horizontal positive to the right.
        (SCROLL, Some(p)) => tree.wheel(p.x, p.y, e.hscroll, e.vscroll, time),
        _ => {} // hover arrives with HoverHandler
    }
}

// AKEYCODE_*, and AMETA_*
const K_A: i32 = 29;
const K_0: i32 = 7;
const K_ENTER: i32 = 66;
const K_NUMPAD_0: i32 = 144;
const K_NUMPAD_ENTER: i32 = 160;
const K_TAB: i32 = 61;
const K_DEL: i32 = 67;
const K_ESCAPE: i32 = 111;
const K_FORWARD_DEL: i32 = 112;
const META_SHIFT: i32 = 0x01;
const META_ALT: i32 = 0x02;
const META_ALT_LEFT: i32 = 0x10;
const META_ALT_RIGHT: i32 = 0x20;
const META_CTRL: i32 = 0x1000;
const META_META: i32 = 0x10000;
const META_CAPS: i32 = 0x10_0000;

/// The key number for an Android key, and whether it is one of the
/// number pad's; None for a key DIL has no name for, which stays the system's.
fn dil_key(kc: i32) -> Option<(i32, bool)> {
    let ch = |c: char| c as i32;
    let one = match kc {
        K_A..=54 => 'A' as i32 + (kc - K_A),
        K_0..=16 => '0' as i32 + (kc - K_0),
        131..=142 => keys::Key_F1 + (kc - 131),
        K_NUMPAD_0..=153 => return Some(('0' as i32 + (kc - K_NUMPAD_0), true)),
        1 => keys::Key_Left,  // SOFT_LEFT
        2 => keys::Key_Right, // SOFT_RIGHT
        4 => keys::Key_Back,
        5 => keys::Key_Call,
        6 => keys::Key_Hangup,
        17 => ch('*'),
        18 => ch('#'),
        19 => keys::Key_Up,
        20 => keys::Key_Down,
        21 => keys::Key_Left,
        22 => keys::Key_Right,
        23 => keys::Key_Enter, // DPAD_CENTER
        24 => keys::Key_VolumeUp,
        25 => keys::Key_VolumeDown,
        164 => keys::Key_VolumeMute,
        55 => ch(','),
        56 => ch('.'),
        57 | 58 => keys::Key_Alt,
        59 | 60 => keys::Key_Shift,
        K_TAB => keys::Key_Tab,
        62 => keys::Key_Space,
        63 | 117 | 118 => keys::Key_Meta, // SYM, META_LEFT, META_RIGHT
        K_ENTER => keys::Key_Return,
        K_DEL => keys::Key_Backspace,
        68 => ch('`'),
        69 => ch('-'),
        70 => ch('='),
        71 => ch('['),
        72 => ch(']'),
        73 => ch('\\'),
        74 => ch(';'),
        75 => ch('\''),
        76 => ch('/'),
        77 => ch('@'),
        81 => ch('+'),
        82 => keys::Key_Menu,
        92 => keys::Key_PageUp,
        93 => keys::Key_PageDown,
        K_ESCAPE => keys::Key_Escape,
        K_FORWARD_DEL => keys::Key_Delete,
        113 | 114 => keys::Key_Control,
        115 => keys::Key_CapsLock,
        120 => keys::Key_Print, // SYSRQ
        121 => keys::Key_Pause, // BREAK
        122 => keys::Key_Home,
        123 => keys::Key_End,
        124 => keys::Key_Insert,
        125 => keys::Key_Forward,
        143 => keys::Key_NumLock,
        154 => return Some((ch('/'), true)),
        155 => return Some((ch('*'), true)),
        156 => return Some((ch('-'), true)),
        157 => return Some((ch('+'), true)),
        158 => return Some((ch('.'), true)),
        K_NUMPAD_ENTER => return Some((keys::Key_Enter, true)),
        _ => return None,
    };
    Some((one, false))
}

/// What a key types, as a US keyboard types it, and the control characters given
/// Return, Tab, Backspace, Escape and Delete. Nothing with Ctrl, Alt or Meta held.
fn text_of(kc: i32, meta: i32) -> Option<char> {
    if meta & (META_CTRL | META_ALT | META_META) != 0 {
        return None;
    }
    let shift = meta & META_SHIFT != 0;
    let pick = |plain, shifted| if shift { shifted } else { plain };
    Some(match kc {
        K_A..=54 => {
            let c = (b'a' + (kc - K_A) as u8) as char;
            if shift != (meta & META_CAPS != 0) { c.to_ascii_uppercase() } else { c }
        }
        K_0..=16 => pick((b'0' + (kc - K_0) as u8) as char, b")!@#$%^&*("[(kc - K_0) as usize] as char),
        K_NUMPAD_0..=153 => (b'0' + (kc - K_NUMPAD_0) as u8) as char,
        62 => ' ',
        55 => pick(',', '<'),
        56 => pick('.', '>'),
        69 => pick('-', '_'),
        70 => pick('=', '+'),
        71 => pick('[', '{'),
        72 => pick(']', '}'),
        73 => pick('\\', '|'),
        74 => pick(';', ':'),
        75 => pick('\'', '"'),
        76 => pick('/', '?'),
        68 => pick('`', '~'),
        77 => '@',
        18 => '#',
        17 | 155 => '*',
        81 | 157 => '+',
        154 => '/',
        156 => '-',
        158 => '.',
        K_ENTER | K_NUMPAD_ENTER => '\r',
        K_TAB => '\t',
        K_DEL => '\u{8}',
        K_ESCAPE => '\u{1b}',
        K_FORWARD_DEL => '\u{7f}',
        _ => return None,
    })
}

/// What a hardware keyboard types, as its own layout says: KeyCharacterMap.get() for the
/// device the key came from, so an AZERTY or ABNT2 keyboard's letters, its AltGr
/// characters and its dead keys (´ then e is é) type what is printed on them.
#[derive(Default)]
struct Layout {
    class: Option<Global>,
    tried: bool,
    /// the last device's map
    map: Option<(i32, Global)>,
    /// an accent waiting for its letter
    dead: u32,
}

thread_local! {
    static LAYOUT: RefCell<Layout> = RefCell::new(Layout::default());
}

impl Layout {
    /// The map of `device` made the current one; false when it cannot be had.
    fn load(&mut self, env: Env, device: i32) -> bool {
        if !self.tried {
            self.tried = true;
            self.class = env.class(c"android/view/KeyCharacterMap").and_then(|c| env.global(&c));
        }
        let Some(cls) = &self.class else { return false };
        if self.map.as_ref().is_some_and(|m| m.0 == device) {
            return true;
        }
        // (UnavailableException: a device already gone)
        let m = env.s_obj(cls, c"load", c"(I)Landroid/view/KeyCharacterMap;", &[Val::I(device)]).and_then(|m| env.global(&m));
        match m {
            Some(m) => {
                self.map = Some((device, m));
                true
            }
            None => false,
        }
    }

    /// The text a key types; None when the map could not be asked: text_of() answers.
    fn text(&mut self, k: &Key, down: bool) -> Option<String> {
        // control characters, whatever the layout
        if matches!(k.code, K_ENTER | K_NUMPAD_ENTER | K_TAB | K_DEL | K_ESCAPE | K_FORWARD_DEL) {
            self.dead = 0;
            return None;
        }
        let env = Env::here()?;
        if !self.load(env, k.device) {
            return None;
        }
        // Ctrl and Meta type nothing; Alt alone neither -- AltGr (right Alt) is how many
        // layouts type their third character on a key
        if k.meta & (META_CTRL | META_META) != 0 || (k.meta & META_ALT_LEFT != 0 && k.meta & META_ALT_RIGHT == 0) {
            return Some(String::new());
        }
        let map = &self.map.as_ref()?.1;
        let got = env.int(map, c"get", c"(II)I", &[Val::I(k.code), Val::I(k.meta)])? as u32;
        if got == 0 {
            return Some(String::new()); // a key that types nothing (Shift): a waiting accent stays
        }
        const COMBINING_ACCENT: u32 = 0x8000_0000;
        if got & COMBINING_ACCENT != 0 {
            if down {
                self.dead = got & !COMBINING_ACCENT;
            }
            return Some(String::new());
        }
        let (mut c, mut out) = (got, String::new());
        if down && self.dead != 0 {
            let both = env.s_int(self.class.as_ref()?, c"getDeadChar", c"(II)I", &[Val::I(self.dead as i32), Val::I(c as i32)]).unwrap_or(0);
            if both != 0 {
                c = both as u32;
            } else {
                out.extend(char::from_u32(self.dead)); // no letter takes it: the accent, then the key's own
            }
            self.dead = 0;
        }
        if c >= 0x20 && c != 0x7F {
            out.extend(char::from_u32(c));
        }
        Some(out)
    }
}

/// A key event into the runtime: the serial it is held under, or None for one that stays
/// the system's.
pub(crate) fn key(tree: &mut Tree, k: &Key) -> Option<u32> {
    if k.action != 0 && k.action != 1 {
        return None;
    }
    let (mut code, keypad) = dil_key(k.code)?;
    let mut mods = if keypad { keys::KeypadModifier } else { 0 };
    for (bit, m) in [(META_SHIFT, keys::ShiftModifier), (META_CTRL, keys::ControlModifier), (META_ALT, keys::AltModifier), (META_META, keys::MetaModifier)] {
        if k.meta & bit != 0 {
            mods |= m;
        }
    }
    // Shift+Tab is Backtab, as the desktop's keyboards give it
    if code == keys::Key_Tab && mods & keys::ShiftModifier != 0 {
        code = keys::Key_Backtab;
    }
    let down = k.action == 0;
    let text = LAYOUT.with(|l| l.borrow_mut().text(k, down)).unwrap_or_else(|| text_of(k.code, k.meta).map_or(String::new(), String::from));
    Some(tree.key(down, code, mods, &text, down && k.repeat > 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_their_numbers() {
        assert_eq!(dil_key(29), Some(('A' as i32, false)));
        assert_eq!(dil_key(54), Some(('Z' as i32, false)));
        assert_eq!(dil_key(153), Some(('9' as i32, true)));
        assert_eq!(dil_key(4), Some((keys::Key_Back, false)));
        assert_eq!(dil_key(142), Some((keys::Key_F12, false)));
        assert_eq!(dil_key(3), None); // Home is the system's
    }

    #[test]
    fn a_us_keyboard() {
        assert_eq!(text_of(29, 0), Some('a'));
        assert_eq!(text_of(29, META_SHIFT), Some('A'));
        assert_eq!(text_of(29, META_SHIFT | META_CAPS), Some('a'));
        assert_eq!(text_of(9, META_SHIFT), Some('@'));
        assert_eq!(text_of(29, META_CTRL), None);
        assert_eq!(text_of(K_DEL, 0), Some('\u{8}'));
    }
}
