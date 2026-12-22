//! fontconfig (DIL's dil_fonts_linux.cpp): which file is a family at a weight, and which
//! font has a code point.

use super::dl::library;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr::null_mut;
use std::ffi::CString;

type Raw = *mut c_void;

#[repr(C)]
struct FontSet {
    nfont: c_int,
    sfont: c_int,
    fonts: *const Raw,
}

library! {
    struct Fontconfig = ["libfontconfig.so.1"] {
        fn FcInit() -> c_int;
        fn FcPatternCreate() -> Raw;
        fn FcPatternDestroy(Raw);
        fn FcPatternAddString(Raw, *const c_char, *const u8) -> c_int;
        fn FcPatternAddInteger(Raw, *const c_char, c_int) -> c_int;
        fn FcPatternAddCharSet(Raw, *const c_char, Raw) -> c_int;
        fn FcPatternGetString(Raw, *const c_char, c_int, *mut *const c_char) -> c_int;
        fn FcPatternGetInteger(Raw, *const c_char, c_int, *mut c_int) -> c_int;
        fn FcPatternGetCharSet(Raw, *const c_char, c_int, *mut Raw) -> c_int;
        fn FcCharSetCreate() -> Raw;
        fn FcCharSetDestroy(Raw);
        fn FcCharSetAddChar(Raw, u32) -> c_int;
        fn FcCharSetHasChar(Raw, u32) -> c_int;
        fn FcConfigSubstitute(Raw, Raw, c_int) -> c_int;
        fn FcDefaultSubstitute(Raw);
        fn FcFontMatch(Raw, Raw, *mut c_int) -> Raw;
        fn FcFontSort(Raw, Raw, c_int, *mut Raw, *mut c_int) -> *mut FontSet;
        fn FcFontSetDestroy(*mut FontSet);
    }
}

const MATCH_PATTERN: c_int = 0;
const RESULT_MATCH: c_int = 0;

/// A font file, and which face of it (a .ttc holds several).
#[derive(Clone, Debug)]
pub struct FontFile {
    pub path: String,
    pub index: i32,
    pub family: String,
}

fn lib() -> Option<&'static Fontconfig> {
    static INIT: std::sync::Once = std::sync::Once::new();
    let f = Fontconfig::get()?;
    // SAFETY: no arguments; once.
    INIT.call_once(|| unsafe {
        (f.FcInit)();
    });
    Some(f)
}

/// OpenType weight to fontconfig's scale.
fn fc_weight(weight: i32) -> c_int {
    const T: [(i32, i32); 11] = [(100, 0), (200, 40), (300, 50), (350, 55), (380, 75), (400, 80), (500, 100), (600, 180), (700, 200), (800, 205), (900, 210)];
    for i in 1..T.len() {
        if weight <= T[i].0 {
            let span = (T[i].0 - T[i - 1].0).max(1);
            return T[i - 1].1 + (T[i].1 - T[i - 1].1) * (weight - T[i - 1].0).max(0) / span;
        }
    }
    210
}

/// # Safety
/// `pattern` is a live FcPattern.
unsafe fn file_of(f: &Fontconfig, pattern: Raw) -> Option<FontFile> {
    // SAFETY: a live pattern; the strings are its own, copied here.
    unsafe {
        let mut file: *const c_char = core::ptr::null();
        if (f.FcPatternGetString)(pattern, c"file".as_ptr(), 0, &mut file) != RESULT_MATCH || file.is_null() {
            return None;
        }
        let mut family: *const c_char = core::ptr::null();
        let family = if (f.FcPatternGetString)(pattern, c"family".as_ptr(), 0, &mut family) == RESULT_MATCH && !family.is_null() { CStr::from_ptr(family).to_string_lossy().into_owned() } else { String::new() };
        let mut index = 0;
        (f.FcPatternGetInteger)(pattern, c"index".as_ptr(), 0, &mut index);
        Some(FontFile { path: CStr::from_ptr(file).to_str().ok()?.to_string(), index, family })
    }
}

/// The best match for a family at a weight and slant, whatever family that is (the caller
/// compares [`FontFile::family`] when only that family will do).
pub fn find(family: &str, weight: i32, italic: bool) -> Option<FontFile> {
    let f = lib()?;
    let family = CString::new(family).ok()?;
    // SAFETY: a pattern made, filled with NUL-terminated names and destroyed here, and
    // the match likewise.
    unsafe {
        let p = (f.FcPatternCreate)();
        if p.is_null() {
            return None;
        }
        (f.FcPatternAddString)(p, c"family".as_ptr(), family.as_ptr().cast());
        (f.FcPatternAddInteger)(p, c"weight".as_ptr(), fc_weight(weight));
        (f.FcPatternAddInteger)(p, c"slant".as_ptr(), if italic { 100 } else { 0 });
        (f.FcConfigSubstitute)(null_mut(), p, MATCH_PATTERN);
        (f.FcDefaultSubstitute)(p);
        let mut result = 0;
        let m = (f.FcFontMatch)(null_mut(), p, &mut result);
        let out = if m.is_null() { None } else { file_of(f, m) };
        if !m.is_null() {
            (f.FcPatternDestroy)(m);
        }
        (f.FcPatternDestroy)(p);
        out
    }
}

/// The first font fontconfig lists for the user's language that has the code point.
pub fn fallback(cp: u32) -> Option<FontFile> {
    let f = lib()?;
    // SAFETY: a pattern, a char set and a sorted set made and destroyed here; the set's
    // fonts are read while it lives.
    unsafe {
        let p = (f.FcPatternCreate)();
        let cs = (f.FcCharSetCreate)();
        if p.is_null() || cs.is_null() {
            return None;
        }
        (f.FcCharSetAddChar)(cs, cp);
        (f.FcPatternAddCharSet)(p, c"charset".as_ptr(), cs);
        (f.FcConfigSubstitute)(null_mut(), p, MATCH_PATTERN);
        (f.FcDefaultSubstitute)(p);
        let mut result = 0;
        // no union char set asked for: one returned would be the caller's to destroy
        let set = (f.FcFontSort)(null_mut(), p, 1, null_mut(), &mut result);
        let mut out = None;
        if !set.is_null() {
            let n = (*set).nfont.max(0) as usize;
            let fonts = if n == 0 { &[][..] } else { core::slice::from_raw_parts((*set).fonts, n) };
            for &font in fonts {
                let mut have: Raw = null_mut();
                if (f.FcPatternGetCharSet)(font, c"charset".as_ptr(), 0, &mut have) == RESULT_MATCH && !have.is_null() && (f.FcCharSetHasChar)(have, cp) != 0 {
                    out = file_of(f, font);
                    if out.is_some() {
                        break;
                    }
                }
            }
            (f.FcFontSetDestroy)(set);
        }
        (f.FcCharSetDestroy)(cs);
        (f.FcPatternDestroy)(p);
        out
    }
}
