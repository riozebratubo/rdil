//! The win32 layer the app host and the preview share (DIL's dil_desktop_win32.cpp, its
//! first half, and dil_win32_theme.cpp): the system theme, pointer, touch and pen input,
//! keys and typed characters, the mouse's Back button, the input method, the cursor and
//! the lifecycle a window's messages say.
//!
//! What a message feeds goes to the tree's input queue (`rdil_ui::item::Tree`), delivered
//! by the next frame's routing, as DIL's dil::input calls are.

use rdil_core::keys::*;
use rdil_sys::win::{self as w, Hwnd, Msg};
use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, MIDDLE_BUTTON, PointerDevice, RIGHT_BUTTON};
use rdil_ui::item::Tree;
use rdil_ui::{Cx, ItemId};

pub use rdil_ui::desktop::{Change, MouseState, PointerInput, feed_pointer};
use rdil_ui::desktop::push;

// ---- the system theme --------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemTheme {
    pub dark: bool,
    pub text_scale: f32,
    /// "Animation effects" off
    pub reduce_motion: bool,
    /// 0xAABBGGRR, 0 for none
    pub accent: u32,
    pub accent_palette: [u32; 7],
}

impl Default for SystemTheme {
    fn default() -> SystemTheme {
        SystemTheme { dark: false, text_scale: 1.0, reduce_motion: false, accent: 0, accent_palette: [0; 7] }
    }
}

pub fn read_system_theme() -> SystemTheme {
    let mut t = SystemTheme::default();
    // 0 = dark, 1 = light. Absent (an older Windows): light.
    if let Some(v) = w::reg_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "AppsUseLightTheme") {
        t.dark = v == 0;
    }
    // A percentage, 100 to 225.
    if let Some(v) = w::reg_dword("Software\\Microsoft\\Accessibility", "TextScaleFactor")
        && (100..=225).contains(&v)
    {
        t.text_scale = v as f32 / 100.0;
    }
    t.reduce_motion = !w::client_area_animation();
    // AccentColor is 0xAABBGGRR, the packing rdil's colours use.
    if let Some(v) = w::reg_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor") {
        t.accent = v | 0xFF00_0000;
    } else if let Some(c) = w::colorization_color() {
        // 0xAARRGGBB -> 0xFFBBGGRR
        t.accent = 0xFF00_0000 | ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
    }
    // Eight RGBA quads, the eighth unused; the alpha bytes are 0, not opacity.
    if let Some(pal) = w::reg_binary("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent", "AccentPalette", 32)
        && pal.len() >= 28
    {
        for i in 0..7 {
            t.accent_palette[i] = 0xFF00_0000 | pal[i * 4] as u32 | ((pal[i * 4 + 1] as u32) << 8) | ((pal[i * 4 + 2] as u32) << 16);
        }
    }
    t
}

// ---- pointer input -----------------------------------------------------------------------


/// What a mouse button's message says is held: Shift and Ctrl from its wParam, Alt and
/// the Windows key as the thread's input state has them at this message.
fn mouse_mods(wp: usize) -> i32 {
    let mut m = 0;
    if wp & w::MK_SHIFT != 0 {
        m |= ShiftModifier;
    }
    if wp & w::MK_CONTROL != 0 {
        m |= ControlModifier;
    }
    if w::key_down(w::VK_MENU) {
        m |= AltModifier;
    }
    if w::key_down(w::VK_LWIN) || w::key_down(w::VK_RWIN) {
        m |= MetaModifier;
    }
    m
}

/// The mouse's messages into `inp`. True when the message was one of them.
pub fn pointer_message(m: &Msg, inp: &mut PointerInput) -> bool {
    match m.msg() {
        w::WM_MOUSEMOVE => {
            inp.x = m.x() as f32;
            inp.y = m.y() as f32;
            inp.valid = true;
            true
        }
        w::WM_LBUTTONDOWN | w::WM_LBUTTONUP => {
            let down = m.msg() == w::WM_LBUTTONDOWN;
            let (x, y) = (m.x() as f32, m.y() as f32);
            if down {
                w::set_capture(m.hwnd());
            } else {
                w::release_capture();
            }
            inp.left_down = down;
            inp.x = x; // a click can arrive without a move before it
            inp.y = y;
            inp.valid = true;
            // bounded: 256 transitions is far more than a hand makes between frames
            if inp.changes.len() < 256 {
                inp.changes.push(Change { down, x, y, button: LEFT_BUTTON, mods: mouse_mods(m.wp()) });
            }
            if inp.log_buttons {
                rdil_core::log::info("rdilapp", &format!("mouse {} at {},{}", if down { "down" } else { "up" }, x.round() as i32, y.round() as i32));
            }
            true
        }
        w::WM_RBUTTONDOWN | w::WM_RBUTTONUP | w::WM_MBUTTONDOWN | w::WM_MBUTTONUP => {
            if m.msg() == w::WM_RBUTTONDOWN {
                inp.right_clicked = true;
            }
            if !inp.all_buttons {
                return m.msg() == w::WM_RBUTTONDOWN;
            }
            let down = m.msg() == w::WM_RBUTTONDOWN || m.msg() == w::WM_MBUTTONDOWN;
            let button = if m.msg() == w::WM_RBUTTONDOWN || m.msg() == w::WM_RBUTTONUP { RIGHT_BUTTON } else { MIDDLE_BUTTON };
            let (x, y) = (m.x() as f32, m.y() as f32);
            if down {
                w::set_capture(m.hwnd());
            } else if m.wp() & (w::MK_LBUTTON | w::MK_RBUTTON | w::MK_MBUTTON) == 0 {
                w::release_capture();
            }
            inp.x = x;
            inp.y = y;
            inp.valid = true;
            if inp.changes.len() < 256 {
                inp.changes.push(Change { down, x, y, button, mods: mouse_mods(m.wp()) });
            }
            true
        }
        w::WM_MOUSEWHEEL => {
            inp.wheel_y += m.wheel_delta() as f32 / w::WHEEL_DELTA;
            inp.wheel_mods = mouse_mods(m.wp());
            true
        }
        w::WM_MOUSEHWHEEL => {
            inp.wheel_x += m.wheel_delta() as f32 / w::WHEEL_DELTA;
            inp.wheel_mods = mouse_mods(m.wp());
            true
        }
        _ => false,
    }
}


// ---- touch and pen -----------------------------------------------------------------------

/// A contact the tree has been told is down, so a cancel can end it.
#[derive(Clone, Copy, Debug)]
struct Contact {
    pointer: u32,
}

/// The touch and pen contacts of a window.
#[derive(Clone, Debug, Default)]
pub struct Touches {
    contacts: Vec<Contact>,
}

impl Touches {
    fn has(&self, id: u32) -> bool {
        self.contacts.iter().any(|c| c.pointer == id)
    }

    /// Every contact down is over: cancelled, not released (a release is a click on what
    /// is under the finger).
    pub fn cancel_all(&mut self, t: f64, tree: &mut Tree) {
        if !self.contacts.is_empty() {
            self.contacts.clear();
            tree.cancel_input(t);
        }
    }
}

/// Touch and pen contacts (the mouse keeps the legacy messages). True when the message
/// was one of WM_POINTER*'s for a touch or a pen.
pub fn touch_message(m: &Msg, t: f64, touches: &mut Touches, tree: &mut Tree, log: bool) -> bool {
    let msg = m.msg();
    if !matches!(msg, w::WM_POINTERDOWN | w::WM_POINTERUPDATE | w::WM_POINTERUP | w::WM_POINTERCAPTURECHANGED | w::WM_POINTERLEAVE | w::WM_POINTERENTER) {
        return false;
    }
    let id = m.wp_lo() as u32;
    let kind = w::pointer_type(id);
    if log && msg == w::WM_POINTERDOWN {
        rdil_core::log::info("rdilapp", &format!("pointer {id} down, type {}", kind.map_or(-1, |k| k as i32)));
    }
    let Some(kind) = kind else { return false };
    if kind != w::PT_TOUCH && kind != w::PT_PEN {
        return false; // the mouse: the legacy messages carry it
    }
    let dev = if kind == w::PT_PEN { PointerDevice::Stylus } else { PointerDevice::Touch };
    let Some(info) = w::pointer_contact(id) else { return true };
    let p = w::screen_to_client(m.hwnd(), w::Point { x: info.x, y: info.y });
    let (x, y) = (p.x as f32, p.y as f32);
    // rdil's id for a contact is small and never 0, which is the mouse's
    let did = (id & 0xFFFF) as i32 + 1;
    match msg {
        w::WM_POINTERDOWN => {
            // Windows hands pointer ids out again: one still listed is an old contact
            // whose end never came here, and this press is its own now
            if !touches.has(id) {
                touches.contacts.push(Contact { pointer: id });
            }
            push(tree, InputKind::Press, did, x, y, t, dev, LEFT_BUTTON, info.pressure);
            if log {
                rdil_core::log::info("rdilapp", &format!("{} down id {did} at {},{} pressure {}", if kind == w::PT_PEN { "pen" } else { "touch" }, x.round() as i32, y.round() as i32, rdil_core::text::fixed(f64::from(info.pressure), 2)));
            }
        }
        w::WM_POINTERUPDATE => {
            if w::pointer_in_contact_wp(m.wp()) && touches.has(id) {
                push(tree, InputKind::Move, did, x, y, t, dev, LEFT_BUTTON, info.pressure);
            } else if kind == w::PT_PEN && !w::pointer_in_contact_wp(m.wp()) {
                tree.push_input(InputEvent { kind: InputKind::Hover, device: dev, x, y, time: t, ..InputEvent::default() });
            }
        }
        w::WM_POINTERUP => {
            if touches.has(id) {
                push(tree, InputKind::Release, did, x, y, t, dev, LEFT_BUTTON, 1.0);
                touches.contacts.retain(|c| c.pointer != id);
                if log {
                    rdil_core::log::info("rdilapp", &format!("{} up id {did} at {},{}", if kind == w::PT_PEN { "pen" } else { "touch" }, x.round() as i32, y.round() as i32));
                }
            }
        }
        w::WM_POINTERCAPTURECHANGED => {
            // the system took the contact away: the gesture is cancelled, 
            // handleTouchCancelEvent does
            if touches.has(id) {
                touches.cancel_all(t, tree);
            }
        }
        w::WM_POINTERLEAVE => {
            if kind == w::PT_PEN {
                tree.leave(t);
            }
        }
        _ => {}
    }
    true
}

// ---- keys --------------------------------------------------------------------------------

/// A virtual key as it is named; `keypad` when it is the number pad's.
pub fn key_from_vk(vk: usize, extended: bool, shift: bool, keypad: &mut bool) -> i32 {
    *keypad = false;
    if (b'A' as usize..=b'Z' as usize).contains(&vk) || (b'0' as usize..=b'9' as usize).contains(&vk) {
        return vk as i32;
    }
    if (w::VK_NUMPAD0..=w::VK_NUMPAD9).contains(&vk) {
        *keypad = true;
        return b'0' as i32 + (vk - w::VK_NUMPAD0) as i32;
    }
    if (w::VK_F1..=w::VK_F24).contains(&vk) {
        return Key_F1 + (vk - w::VK_F1) as i32;
    }
    match vk {
        w::VK_ESCAPE => return Key_Escape,
        w::VK_TAB => return if shift { Key_Backtab } else { Key_Tab },
        w::VK_BACK => return Key_Backspace,
        w::VK_RETURN => {
            *keypad = extended;
            return if extended { Key_Enter } else { Key_Return };
        }
        w::VK_INSERT => return Key_Insert,
        w::VK_DELETE => return Key_Delete,
        w::VK_PAUSE => return Key_Pause,
        w::VK_SNAPSHOT => return Key_Print,
        w::VK_HOME => return Key_Home,
        w::VK_END => return Key_End,
        w::VK_LEFT => return Key_Left,
        w::VK_UP => return Key_Up,
        w::VK_RIGHT => return Key_Right,
        w::VK_DOWN => return Key_Down,
        w::VK_PRIOR => return Key_PageUp,
        w::VK_NEXT => return Key_PageDown,
        w::VK_SHIFT => return Key_Shift,
        w::VK_CONTROL => return Key_Control,
        w::VK_MENU => return Key_Alt,
        w::VK_LWIN | w::VK_RWIN => return Key_Meta,
        w::VK_CAPITAL => return Key_CapsLock,
        w::VK_NUMLOCK => return Key_NumLock,
        w::VK_APPS => return Key_Menu,
        w::VK_BROWSER_BACK => return Key_Back,
        w::VK_BROWSER_FORWARD => return Key_Forward,
        w::VK_VOLUME_DOWN => return Key_VolumeDown,
        w::VK_VOLUME_MUTE => return Key_VolumeMute,
        w::VK_VOLUME_UP => return Key_VolumeUp,
        w::VK_SPACE => return Key_Space,
        w::VK_MULTIPLY => {
            *keypad = true;
            return b'*' as i32;
        }
        w::VK_ADD => {
            *keypad = true;
            return b'+' as i32;
        }
        w::VK_SUBTRACT => {
            *keypad = true;
            return b'-' as i32;
        }
        w::VK_DECIMAL => {
            *keypad = true;
            return b'.' as i32;
        }
        w::VK_DIVIDE => {
            *keypad = true;
            return b'/' as i32;
        }
        _ => {}
    }
    // Punctuation: what the key types unshifted, which is how it is named.
    let raw = w::vk_to_char(vk);
    let dead = raw & 0x8000_0000 != 0;
    let ch = raw & 0x7fff_ffff;
    if ch > 0x20 && ch < 0x7f {
        return (ch as u8).to_ascii_uppercase() as i32;
    }
    // A key of its own beyond ASCII (ABNT2's c-cedilla, an umlaut): it is named by its
    // upper case.
    if !dead && (0xA0..=0xFFFF).contains(&ch) && !(0xD800..=0xDFFF).contains(&ch) {
        return rdil_text::ucase::to_upper(ch) as i32;
    }
    0
}

/// The characters a key-down typed itself, and the half of a surrogate pair waiting for
/// its second.
#[derive(Clone, Debug, Default)]
pub struct Chars {
    /// the WM_CHAR a key-down peeked and typed (0 none): char_message() swallows it
    taken: u16,
    high: u16,
}

fn high_surrogate(c: u16) -> bool {
    (0xD800..=0xDBFF).contains(&c)
}
fn low_surrogate(c: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&c)
}

impl Chars {
    /// What the key-down being handled types: the WM_CHAR TranslateMessage has queued
    /// behind it (a dead key queues WM_DEADCHAR instead, and types nothing).
    fn queued(&mut self, h: Hwnd) -> String {
        let Some((c, is_char)) = w::peek_char(h) else { return String::new() };
        // half a surrogate pair is no character: char_message() types the pair whole
        if high_surrogate(c) || low_surrogate(c) {
            return String::new();
        }
        if is_char {
            self.taken = c;
        }
        String::from_utf16_lossy(&[c])
    }
}

/// KEY_DEBOUNCE's interval (the app's `key_debounce_ms`), set at start.
#[cfg(feature = "key_debounce")]
pub fn set_key_debounce_ms(ms: u32) {
    debounce::MS.with(|m| m.set(ms as f64));
}

/// KEY_DEBOUNCE (DIL's dil_desktop_win32.cpp): a press of a key that starts within the
/// interval of that key's release is its switch bouncing, not a finger -- dropped, and its
/// release with it. Per virtual key; a key pressed in one window and released in another
/// is still the one key.
///
/// Two clocks, as DIL's. The gap is timed on the performance counter as each message is
/// handled (to the microsecond, and right while messages arrive as they are made). The
/// message's own time moves in steps of the system tick, ~15.6 ms, so alone a 17 ms bounce
/// reads as 16 or 31; it is kept as the check for a thread that was busy: a release and a
/// press made well apart but handled back to back are a real press, which the message
/// times show (their gap past the interval by more than a tick).
#[cfg(feature = "key_debounce")]
mod debounce {
    use rdil_sys::win as w;
    use std::cell::{Cell, RefCell};

    /// GetMessageTime's step, rounded up
    const TICK_MS: u32 = 16;

    struct Keys {
        /// the key's last release, handled (performance counter, ms)
        up_qms: [f64; 256],
        /// ...and made (message time)
        up_at: [u32; 256],
        /// ...and that there was one
        up_seen: [bool; 256],
        /// a bounce's press was dropped: drop its release
        bouncing: [bool; 256],
    }

    thread_local! {
        pub(super) static MS: Cell<f64> = const { Cell::new(40.0) };
        static KEYS: RefCell<Keys> = const { RefCell::new(Keys { up_qms: [0.0; 256], up_at: [0; 256], up_seen: [false; 256], bouncing: [false; 256] }) };
        static FREQ: f64 = w::qpc_frequency() as f64;
    }

    /// Whether this key message is a bounce's, to be dropped.
    pub(super) fn bounced(vk: usize, down: bool, repeat: bool) -> bool {
        if vk >= 256 {
            return false;
        }
        let bounce = MS.with(Cell::get);
        let qms = w::qpc() as f64 * 1000.0 / FREQ.with(|f| *f);
        let now = w::message_time();
        KEYS.with(|k| {
            let mut k = k.borrow_mut();
            if down && !repeat && k.up_seen[vk] && qms - k.up_qms[vk] < bounce && now.wrapping_sub(k.up_at[vk]) <= bounce as u32 + TICK_MS {
                k.bouncing[vk] = true;
                return true;
            }
            if !down {
                k.up_qms[vk] = qms;
                k.up_at[vk] = now;
                k.up_seen[vk] = true;
                if k.bouncing[vk] {
                    k.bouncing[vk] = false;
                    return true;
                }
            }
            false
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_press_right_after_a_release_is_dropped_with_its_release() {
            MS.with(|m| m.set(40.0));
            let vk = 0x27; // Right
            assert!(!bounced(vk, true, false)); // a press
            assert!(!bounced(vk, false, false)); // its release
            assert!(bounced(vk, true, false)); // pressed again at once: the switch
            assert!(bounced(vk, false, false)); // and that press's release
            // another key is its own
            assert!(!bounced(0x25, true, false));
        }
    }
}

/// Options of the key path.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyOptions {
    pub skip_f5_f12: bool,
    /// Alt+Left is Back, as in a browser and in Explorer
    pub back_keys: bool,
}

/// A key's down or up into the tree. Answers the key sent (0 for none).
pub fn key_message(m: &Msg, chars: &mut Chars, opt: KeyOptions, tree: &mut Tree) -> i32 {
    let wp = m.wp();
    if opt.skip_f5_f12 && (wp == w::VK_F5 || wp == w::VK_F12) {
        return 0;
    }
    let down = m.msg() == w::WM_KEYDOWN || m.msg() == w::WM_SYSKEYDOWN;
    let repeat = down && (m.lp() & (1 << 30)) != 0;
    if down {
        chars.taken = 0;
    }
    #[cfg(feature = "key_debounce")]
    if debounce::bounced(wp, down, repeat) {
        if down {
            // what it would type goes with it (char_message skips it)
            let _ = chars.queued(m.hwnd());
        }
        return 0;
    }
    let mut mods = 0;
    if w::key_down(w::VK_SHIFT) {
        mods |= ShiftModifier;
    }
    if w::key_down(w::VK_CONTROL) {
        mods |= ControlModifier;
    }
    if w::key_down(w::VK_MENU) {
        mods |= AltModifier;
    }
    if w::key_down(w::VK_LWIN) || w::key_down(w::VK_RWIN) {
        mods |= MetaModifier;
    }
    let mut keypad = false;
    let mut key = key_from_vk(wp, (m.lp() & (1 << 24)) != 0, mods & ShiftModifier != 0, &mut keypad);
    // Alt+Left is Back; the Alt is dropped so a handler for Back sees no modifier
    if opt.back_keys && wp == w::VK_LEFT && mods & AltModifier != 0 && mods & (ControlModifier | ShiftModifier) == 0 && !keypad {
        key = Key_Back;
        mods = 0;
    }
    if key == 0 {
        return 0;
    }
    if keypad {
        mods |= KeypadModifier;
    }
    let text = if down && key != Key_Back { chars.queued(m.hwnd()) } else { String::new() };
    tree.key(down, key, mods, &text, repeat);
    key
}

/// Text no key-down typed (SendInput's unicode, Alt+Numpad, a surrogate pair); what a
/// key-down typed is swallowed here.
pub fn char_message(m: &Msg, chars: &mut Chars, tree: &mut Tree) -> bool {
    if m.msg() != w::WM_CHAR {
        return false;
    }
    let c = m.wp() as u16;
    if chars.taken != 0 && c == chars.taken {
        chars.taken = 0; // its key-down typed it
        return true;
    }
    chars.taken = 0;
    let units: Vec<u16> = if high_surrogate(c) {
        chars.high = c;
        return true;
    } else if low_surrogate(c) {
        if chars.high == 0 {
            return true; // a second half with no first
        }
        vec![chars.high, c]
    } else {
        if c < 0x20 || c == 0x7f {
            chars.high = 0;
            return true; // a control character types nothing; its key said what it does
        }
        vec![c]
    };
    chars.high = 0;
    let text = String::from_utf16_lossy(&units);
    tree.key(true, 0, 0, &text, false);
    tree.key(false, 0, 0, "", false);
    true
}

/// The mouse's X1 button is Back: one key event on the press, one on the release.
pub fn back_button_message(m: &Msg, tree: &mut Tree) -> bool {
    if m.msg() != w::WM_XBUTTONDOWN && m.msg() != w::WM_XBUTTONUP {
        return false;
    }
    if m.wp_hi() != w::XBUTTON1 {
        return false;
    }
    tree.key(m.msg() == w::WM_XBUTTONDOWN, Key_Back, 0, "", false);
    true
}

// ---- the input method --------------------------------------------------------------------

/// The input method's state: which window composes, for which editor (DIL's g_ime_*).
#[derive(Clone, Debug, Default)]
pub struct Ime {
    /// the host's own window
    pub hwnd: Hwnd,
    /// the one composing for `target`
    pub active: Hwnd,
    pub target: Option<ItemId>,
}

impl Ime {
    /// No input method until an editor takes focus.
    pub fn install(&mut self, h: Hwnd) {
        self.hwnd = h;
        w::ime_associate(h, false);
    }

    /// The editors' notices (rdil_ui::textinput::ImeNotice) since the last frame.
    pub fn notices(&mut self, cx: &mut Cx) {
        for (id, n) in cx.tree.take_ime_notices() {
            match n {
                rdil_ui::textinput::ImeNotice::Show => {
                    self.target = Some(id);
                    let h = self.hwnd;
                    if !self.active.is_null() && self.active != h {
                        w::ime_associate(self.active, false);
                    }
                    self.active = h;
                    if !h.is_null() {
                        w::ime_associate(h, true);
                    }
                }
                rdil_ui::textinput::ImeNotice::Hide => {
                    if self.target != Some(id) {
                        continue;
                    }
                    self.target = None;
                    let h = std::mem::replace(&mut self.active, Hwnd::NULL);
                    if h.is_null() || !w::is_window(h) {
                        continue;
                    }
                    // composition ends with the focus: what was composed is dropped
                    w::ime_cancel(h);
                    w::ime_associate(h, false);
                }
                rdil_ui::textinput::ImeNotice::Update { .. } => {}
            }
        }
    }

    /// Once a frame while an editor has focus: the candidate list goes beside its caret.
    pub fn poll(&self, cx: &mut Cx) {
        let Some(id) = self.target else { return };
        if self.active.is_null() || !w::is_window(self.active) {
            return;
        }
        let r = cx.tree.ime_caret_rect(id);
        w::ime_place(self.active, r.x as i32, r.y as i32, r.h as i32);
    }

    /// The window's IME messages: the composition drawn by the editor, inline. Some(result)
    /// when the message was one of them.
    pub fn message(&mut self, m: &Msg, tree: &mut Tree) -> Option<isize> {
        match m.msg() {
            // the system's own composition window is what answering (not DefWindowProc)
            // suppresses
            w::WM_IME_STARTCOMPOSITION => Some(0),
            w::WM_IME_ENDCOMPOSITION => {
                if let Some(id) = self.target {
                    tree.ime(id, false, "");
                }
                Some(0)
            }
            w::WM_IME_COMPOSITION => {
                let lp = m.lp();
                if let Some(id) = self.target {
                    if lp & w::GCS_RESULTSTR != 0 {
                        let done = w::ime_string(m.hwnd(), w::GCS_RESULTSTR).unwrap_or_default();
                        tree.ime(id, true, &done);
                    }
                    if lp & w::GCS_COMPSTR != 0 {
                        let comp = w::ime_string(m.hwnd(), w::GCS_COMPSTR).unwrap_or_default();
                        tree.ime(id, false, &comp);
                    } else if lp & w::GCS_RESULTSTR == 0 {
                        tree.ime(id, false, "");
                    }
                }
                Some(0)
            }
            _ => None,
        }
    }
}

// ---- cursor ------------------------------------------------------------------------------

/// Each window's shape; few windows, so a list. Absent: the arrow.
#[derive(Clone, Debug, Default)]
pub struct Cursors {
    shapes: Vec<(Hwnd, i32)>,
}

impl Cursors {
    fn of(&self, h: Hwnd) -> i32 {
        self.shapes.iter().find(|c| c.0 == h).map_or(0, |c| c.1)
    }

    /// The shape the frame's hover pass found; set at once where the pointer is over the
    /// window's client area (the next WM_SETCURSOR only comes when it moves).
    pub fn show(&mut self, h: Hwnd, shape: i32) {
        if h.is_null() {
            return;
        }
        let shape = shape.max(0);
        if self.of(h) == shape {
            return;
        }
        match self.shapes.iter_mut().find(|c| c.0 == h) {
            Some(c) => c.1 = shape,
            None => self.shapes.push((h, shape)),
        }
        let Some(at) = w::cursor_pos() else { return };
        if w::window_from_point(at) != h {
            return;
        }
        let cap = w::capture();
        if !cap.is_null() && cap != h {
            return; // a drag going on elsewhere
        }
        let p = w::screen_to_client(h, at);
        if w::client_rect(h).is_some_and(|r| r.contains(p.x, p.y)) {
            w::set_cursor_shape(shape);
        }
    }

    /// WM_SETCURSOR: true when the window's own shape was set.
    pub fn message(&self, h: Hwnd, lp: isize) -> bool {
        let shape = self.of(h);
        if (lp & 0xFFFF) != w::HTCLIENT || shape == 0 {
            return false;
        }
        w::set_cursor_shape(shape);
        true
    }

    pub fn forget(&mut self, h: Hwnd) {
        self.shapes.retain(|c| c.0 != h);
    }
}

// ---- lifecycle ---------------------------------------------------------------------------

use rdil_ui::screen::app::State;

/// Minimised is "suspended", so a screen's onSuspended and onActivated can be tried
/// without a phone.
pub fn size_lifecycle(cx: &mut Cx, h: Hwnd, size_type: usize) {
    if size_type == w::SIZE_MINIMIZED {
        crate::desktop::set_lifecycle(cx, State::Suspended);
    } else if rdil_ui::screen::app::state(cx) == State::Suspended {
        crate::desktop::set_lifecycle(cx, if w::foreground() == h { State::Active } else { State::Inactive });
    }
}

/// WM_ACTIVATE: which of the app's windows has the keyboard, and the lifecycle -- not
/// when the keyboard went to another of the app's own windows, which says so itself.
pub fn activate_lifecycle(cx: &mut Cx, wp: usize, other: isize, who: Option<rdil_ui::window::WindowId>) {
    let inactive = (wp & 0xFFFF) == w::WA_INACTIVE;
    let other = Hwnd(other);
    if !inactive {
        rdil_ui::window::activated(cx, Some(who.unwrap_or(rdil_ui::window::WindowId::MAIN)));
    } else if !w::own_window(other) {
        rdil_ui::window::activated(cx, None);
    }
    if inactive && w::own_window(other) {
        return;
    }
    // not while minimised: WM_SIZE says that
    if (wp >> 16) & 0xFFFF == 0 {
        crate::desktop::set_lifecycle(cx, if inactive { State::Inactive } else { State::Active });
    }
}
