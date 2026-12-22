//! xkbcommon (DIL's dil_desktop_linux.cpp, Keyboard): a keymap, the modifiers the window
//! system says are down, compose sequences (dead keys, the Compose key), and what a key
//! press means.

use super::dl::library;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr::null;
use std::ffi::CString;
use std::io::{Read, Seek};
use std::os::fd::OwnedFd;

type Raw = *mut c_void;

#[repr(C)]
struct RuleNames {
    rules: *const c_char,
    model: *const c_char,
    layout: *const c_char,
    variant: *const c_char,
    options: *const c_char,
}

library! {
    struct Xkb = ["libxkbcommon.so.0"] {
        fn xkb_context_new(c_int) -> Raw;
        fn xkb_context_unref(Raw);
        fn xkb_keymap_new_from_string(Raw, *const c_char, c_int, c_int) -> Raw;
        fn xkb_keymap_new_from_names(Raw, *const RuleNames, c_int) -> Raw;
        fn xkb_keymap_unref(Raw);
        fn xkb_state_new(Raw) -> Raw;
        fn xkb_state_unref(Raw);
        fn xkb_state_update_mask(Raw, u32, u32, u32, u32, u32, u32) -> u32;
        fn xkb_state_key_get_utf8(Raw, u32, *mut c_char, usize) -> c_int;
        fn xkb_state_key_get_one_sym(Raw, u32) -> u32;
        fn xkb_state_key_get_layout(Raw, u32) -> u32;
        fn xkb_state_mod_name_is_active(Raw, *const c_char, c_int) -> c_int;
        fn xkb_keymap_key_repeats(Raw, u32) -> c_int;
        fn xkb_keymap_key_get_syms_by_level(Raw, u32, u32, u32, *mut *const u32) -> c_int;
        fn xkb_keysym_to_utf32(u32) -> u32;
        fn xkb_compose_table_new_from_locale(Raw, *const c_char, c_int) -> Raw;
        fn xkb_compose_table_unref(Raw);
        fn xkb_compose_state_new(Raw, c_int) -> Raw;
        fn xkb_compose_state_unref(Raw);
        fn xkb_compose_state_feed(Raw, u32) -> c_int;
        fn xkb_compose_state_get_status(Raw) -> c_int;
        fn xkb_compose_state_get_utf8(Raw, *mut c_char, usize) -> c_int;
        fn xkb_compose_state_reset(Raw);
    }
}

library! {
    struct XkbX11 = ["libxkbcommon-x11.so.0"] {
        fn xkb_x11_setup_xkb_extension(Raw, u16, u16, c_int, *mut u16, *mut u16, *mut u8, *mut u8) -> c_int;
        fn xkb_x11_get_core_keyboard_device_id(Raw) -> i32;
        fn xkb_x11_keymap_new_from_device(Raw, Raw, i32, c_int) -> Raw;
        fn xkb_x11_state_new_from_device(Raw, Raw, i32) -> Raw;
    }
}

const KEYMAP_FORMAT_TEXT_V1: c_int = 1;
const STATE_MODS_EFFECTIVE: c_int = 1 << 3;
const COMPOSE_COMPOSING: c_int = 1;
const COMPOSE_COMPOSED: c_int = 2;
const COMPOSE_CANCELLED: c_int = 3;

/// What a key press means.
#[derive(Clone, Debug, Default)]
pub struct Press {
    /// the key's own symbol with no modifier (layout level 0): how the key is named
    pub base: u32,
    /// the symbol with the modifiers applied
    pub sym: u32,
    /// what it types (empty for none): composed, or the key's own
    pub text: String,
    /// holding it repeats
    pub repeats: bool,
    /// part of a compose sequence: no key event
    pub composing: bool,
}

#[derive(Debug)]
pub struct Keyboard {
    x: &'static Xkb,
    ctx: Raw,
    keymap: Raw,
    state: Raw,
    compose_table: Raw,
    compose: Raw,
}

impl Keyboard {
    /// None when there is no libxkbcommon. No keymap yet.
    pub fn new() -> Option<Keyboard> {
        let x = Xkb::get()?;
        // SAFETY: no flags.
        let ctx = unsafe { (x.xkb_context_new)(0) };
        if ctx.is_null() {
            return None;
        }
        // Compose sequences for the user's locale.
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).unwrap_or_else(|| "C".to_string());
        let locale = CString::new(locale).unwrap_or_default();
        // SAFETY: the live context and a NUL-terminated name; a null table is handled.
        let (table, compose) = unsafe {
            let t = (x.xkb_compose_table_new_from_locale)(ctx, locale.as_ptr(), 0);
            let s = if t.is_null() { core::ptr::null_mut() } else { (x.xkb_compose_state_new)(t, 0) };
            (t, s)
        };
        Some(Keyboard { x, ctx, keymap: core::ptr::null_mut(), state: core::ptr::null_mut(), compose_table: table, compose })
    }

    pub fn has_keymap(&self) -> bool {
        !self.state.is_null()
    }

    fn adopt(&mut self, keymap: Raw, state: Raw) -> bool {
        if keymap.is_null() || state.is_null() {
            if !keymap.is_null() {
                // SAFETY: the keymap just made.
                unsafe { (self.x.xkb_keymap_unref)(keymap) };
            }
            return false;
        }
        // SAFETY: the objects this value holds, replaced.
        unsafe {
            if !self.state.is_null() {
                (self.x.xkb_state_unref)(self.state);
            }
            if !self.keymap.is_null() {
                (self.x.xkb_keymap_unref)(self.keymap);
            }
        }
        self.keymap = keymap;
        self.state = state;
        true
    }

    fn adopt_keymap(&mut self, keymap: Raw) -> bool {
        if keymap.is_null() {
            return false;
        }
        // SAFETY: a keymap just made.
        let state = unsafe { (self.x.xkb_state_new)(keymap) };
        self.adopt(keymap, state)
    }

    /// wl_keyboard.keymap's: a file of `size` bytes with the keymap's text.
    pub fn set_keymap_fd(&mut self, fd: OwnedFd, size: u32) -> bool {
        // (read, not mapped: a compositor's keymap is under a megabyte, and it is sealed
        // or private either way)
        let mut file = std::fs::File::from(fd);
        let mut text = Vec::with_capacity(size as usize);
        if file.rewind().is_err() {
            // a pipe: read from where it is
        }
        if file.take(u64::from(size)).read_to_end(&mut text).is_err() {
            return false;
        }
        if let Some(n) = text.iter().position(|&b| b == 0) {
            text.truncate(n);
        }
        let Ok(text) = CString::new(text) else { return false };
        // SAFETY: the live context and a NUL-terminated keymap.
        let keymap = unsafe { (self.x.xkb_keymap_new_from_string)(self.ctx, text.as_ptr(), KEYMAP_FORMAT_TEXT_V1, 0) };
        self.adopt_keymap(keymap)
    }

    /// The system's default keymap (XKB_DEFAULT_* in the environment, else "us").
    pub fn set_default_keymap(&mut self) -> bool {
        let names = RuleNames { rules: null(), model: null(), layout: null(), variant: null(), options: null() };
        // SAFETY: the live context; all-null names mean the defaults.
        let keymap = unsafe { (self.x.xkb_keymap_new_from_names)(self.ctx, &names, 0) };
        self.adopt_keymap(keymap)
    }

    /// The X server's keymap for the core keyboard, over its xcb connection.
    ///
    /// # Safety
    /// `connection` is a live xcb_connection_t*.
    pub unsafe fn set_x11_keymap(&mut self, connection: *mut c_void) -> bool {
        let Some(kx) = XkbX11::get() else { return false };
        if connection.is_null() {
            return false;
        }
        let (mut major, mut minor, mut ev, mut er) = (0, 0, 0, 0);
        // SAFETY: the caller's live connection.
        unsafe {
            if (kx.xkb_x11_setup_xkb_extension)(connection, 1, 0, 0, &mut major, &mut minor, &mut ev, &mut er) == 0 {
                return false;
            }
            let dev = (kx.xkb_x11_get_core_keyboard_device_id)(connection);
            if dev < 0 {
                return false;
            }
            let keymap = (kx.xkb_x11_keymap_new_from_device)(self.ctx, connection, dev, 0);
            if keymap.is_null() {
                return false;
            }
            let state = (kx.xkb_x11_state_new_from_device)(keymap, connection, dev);
            self.adopt(keymap, state)
        }
    }

    /// wl_keyboard.modifiers.
    pub fn update_mask(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if !self.state.is_null() {
            // SAFETY: the live state.
            unsafe { (self.x.xkb_state_update_mask)(self.state, depressed, latched, locked, 0, 0, group) };
        }
    }

    fn mod_active(&self, name: &CStr) -> bool {
        // SAFETY: the live state and a NUL-terminated name.
        !self.state.is_null() && unsafe { (self.x.xkb_state_mod_name_is_active)(self.state, name.as_ptr(), STATE_MODS_EFFECTIVE) } > 0
    }

    /// (shift, control, alt, logo)
    pub fn modifiers(&self) -> (bool, bool, bool, bool) {
        (self.mod_active(c"Shift"), self.mod_active(c"Control"), self.mod_active(c"Mod1"), self.mod_active(c"Mod4"))
    }

    /// A key going down or up. `code` is the evdev code: the XKB keycode is code + 8.
    pub fn press(&mut self, code: u32, down: bool) -> Option<Press> {
        if self.state.is_null() {
            return None;
        }
        let kc = code + 8;
        let mut out = Press::default();
        let x = self.x;
        // SAFETY: the live keymap and state; `syms` is the keymap's own array.
        unsafe {
            out.repeats = (x.xkb_keymap_key_repeats)(self.keymap, kc) != 0;
            out.sym = (x.xkb_state_key_get_one_sym)(self.state, kc);
            let layout = (x.xkb_state_key_get_layout)(self.state, kc);
            let mut syms: *const u32 = null();
            let n = (x.xkb_keymap_key_get_syms_by_level)(self.keymap, kc, layout, 0, &mut syms);
            out.base = if n > 0 && !syms.is_null() { *syms } else { out.sym };
        }
        if !down {
            return Some(out);
        }
        let mut buf = [0u8; 32];
        // What it types: compose first, else the key's own text.
        if !self.compose.is_null() {
            // SAFETY: the live compose state; the buffer's own length.
            unsafe {
                (x.xkb_compose_state_feed)(self.compose, out.sym);
                match (x.xkb_compose_state_get_status)(self.compose) {
                    COMPOSE_COMPOSING => out.composing = true,
                    COMPOSE_COMPOSED => {
                        (x.xkb_compose_state_get_utf8)(self.compose, buf.as_mut_ptr().cast(), buf.len());
                        (x.xkb_compose_state_reset)(self.compose);
                    }
                    COMPOSE_CANCELLED => (x.xkb_compose_state_reset)(self.compose),
                    _ => {}
                }
            }
        }
        if out.composing {
            return Some(out);
        }
        if buf[0] == 0 {
            // SAFETY: as above.
            unsafe { (x.xkb_state_key_get_utf8)(self.state, kc, buf.as_mut_ptr().cast(), buf.len()) };
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        out.text = String::from_utf8_lossy(&buf[..end]).into_owned();
        Some(out)
    }
}

/// The character a keysym stands for, 0 for none.
pub fn keysym_to_utf32(sym: u32) -> u32 {
    match Xkb::get() {
        // SAFETY: any number is a keysym.
        Some(x) => unsafe { (x.xkb_keysym_to_utf32)(sym) },
        None => 0,
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        let x = self.x;
        // SAFETY: this value's own objects, each once.
        unsafe {
            if !self.compose.is_null() {
                (x.xkb_compose_state_unref)(self.compose);
            }
            if !self.compose_table.is_null() {
                (x.xkb_compose_table_unref)(self.compose_table);
            }
            if !self.state.is_null() {
                (x.xkb_state_unref)(self.state);
            }
            if !self.keymap.is_null() {
                (x.xkb_keymap_unref)(self.keymap);
            }
            (x.xkb_context_unref)(self.ctx);
        }
    }
}
