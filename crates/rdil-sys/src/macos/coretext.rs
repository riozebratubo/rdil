//! CoreText for the system's faces (DIL's dil/support/apple/dil_fonts_apple.mm): which font
//! is a family at a weight and slant, which one draws a code point, and a face's tables
//! copied out and laid out as an sfnt of its own (a Mac font is often one face of a
//! collection, or a variable font, and rdil's font reader reads a file's first face).

#![allow(clippy::undocumented_unsafe_blocks, unused_unsafe)]

use super::cf::{self, CFArrayRef, CFDataRef, CFStringRef, CFTypeRef, Cf};
use super::objc::{self, Id, msg};
use core::ffi::c_void;
use core::ptr::null;

type CTFontRef = *const c_void;
type CGFontRef = *const c_void;

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    static kCTFontFamilyNameAttribute: CFStringRef;
    static kCTFontTraitsAttribute: CFStringRef;
    static kCTFontWeightTrait: CFStringRef;
    static kCTFontSymbolicTrait: CFStringRef;
    static kCTFontURLAttribute: CFStringRef;
    fn CTFontCreateUIFontForLanguage(ui: u32, size: f64, lang: CFStringRef) -> CTFontRef;
    fn CTFontCopyPostScriptName(f: CTFontRef) -> CFStringRef;
    fn CTFontCopyFamilyName(f: CTFontRef) -> CFStringRef;
    fn CTFontCopyGraphicsFont(f: CTFontRef, attrs: *mut c_void) -> CGFontRef;
    fn CTFontCreateCopyWithSymbolicTraits(f: CTFontRef, size: f64, matrix: *const c_void, value: u32, mask: u32) -> CTFontRef;
    fn CTFontCopyAttribute(f: CTFontRef, attr: CFStringRef) -> CFTypeRef;
    fn CTFontDescriptorCreateWithAttributes(attrs: *const c_void) -> *const c_void;
    fn CTFontCreateWithFontDescriptor(d: *const c_void, size: f64, matrix: *const c_void) -> CTFontRef;
    fn CTFontCreateForString(base: CTFontRef, s: CFStringRef, range: cf::CFRange) -> CTFontRef;
    fn CTFontGetGlyphsForCharacters(f: CTFontRef, chars: *const u16, glyphs: *mut u16, n: isize) -> u8;
    fn CTFontCopyDefaultCascadeListForLanguages(f: CTFontRef, langs: CFArrayRef) -> CFArrayRef;
    fn CTFontCreateWithName(name: CFStringRef, size: f64, matrix: *const c_void) -> CTFontRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGFontCopyTableTags(f: CGFontRef) -> CFArrayRef;
    fn CGFontCopyTableForTag(f: CGFontRef, tag: u32) -> CFDataRef;
}

const UI_FONT_SYSTEM: u32 = 2;
const TRAIT_ITALIC: u32 = 1;
const TRAIT_BOLD: u32 = 2;

/// A CoreText font rdil holds.
#[derive(Debug)]
pub struct Font(Cf);

impl Font {
    fn new(f: CTFontRef) -> Option<Font> {
        (!f.is_null()).then(|| Font(Cf(f)))
    }

    fn raw(&self) -> CTFontRef {
        self.0.0
    }

    pub fn postscript_name(&self) -> String {
        let n = Cf(unsafe { CTFontCopyPostScriptName(self.raw()) });
        cf::string_of(n.0)
    }

    pub fn family_name(&self) -> String {
        let n = Cf(unsafe { CTFontCopyFamilyName(self.raw()) });
        cf::string_of(n.0)
    }

    /// Whether it has a glyph for every unit of `units` (one code point, UTF-16).
    pub fn has(&self, units: &[u16]) -> bool {
        let mut g = [0u16; 2];
        let n = units.len().min(2);
        unsafe { CTFontGetGlyphsForCharacters(self.raw(), units.as_ptr(), g.as_mut_ptr(), n as isize) != 0 && g[0] != 0 }
    }

    fn has_table(&self, tag: u32) -> bool {
        let cg = Cf(unsafe { CTFontCopyGraphicsFont(self.raw(), core::ptr::null_mut()) });
        if cg.is_null() {
            return false;
        }
        let t = Cf(unsafe { CGFontCopyTableForTag(cg.0, tag) });
        !t.is_null()
    }

    /// Whether `other` is this font's own file at another instance of its variation axes:
    /// a variable font (it has `fvar`) read from the same file.
    pub fn same_variable_file(&self, other: &Font) -> bool {
        let ua = Cf(unsafe { CTFontCopyAttribute(self.raw(), kCTFontURLAttribute) });
        let ub = Cf(unsafe { CTFontCopyAttribute(other.raw(), kCTFontURLAttribute) });
        let same = !ua.is_null() && !ub.is_null() && unsafe { cf::CFEqual(ua.0, ub.0) } != 0;
        same && self.has_table(u32::from_be_bytes(*b"fvar"))
    }

    /// The face as an sfnt of its own: every table CoreText has for it, 4-byte aligned,
    /// checksums left zero. None when its outlines are neither TrueType nor CFF (Apple
    /// Color Emoji's `sbix`, macOS 26's `hvgl` faces), which rdil cannot draw.
    pub fn sfnt(&self) -> Option<Vec<u8>> {
        let cg = Cf(unsafe { CTFontCopyGraphicsFont(self.raw(), core::ptr::null_mut()) });
        if cg.is_null() {
            return None;
        }
        let tags = Cf(unsafe { CGFontCopyTableTags(cg.0) });
        if tags.is_null() {
            return None;
        }
        let n = unsafe { cf::CFArrayGetCount(tags.0) };
        let mut tables: Vec<(u32, Cf)> = Vec::new();
        let (mut cff, mut glyf) = (false, false);
        for i in 0..n {
            let tag = unsafe { cf::CFArrayGetValueAtIndex(tags.0, i) } as usize as u32;
            let d = Cf(unsafe { CGFontCopyTableForTag(cg.0, tag) });
            if d.is_null() {
                continue;
            }
            cff |= tag == u32::from_be_bytes(*b"CFF ");
            glyf |= tag == u32::from_be_bytes(*b"glyf");
            tables.push((tag, d));
        }
        if tables.is_empty() || !(glyf || cff) {
            return None;
        }
        tables.sort_by_key(|t| t.0);
        let count = tables.len() as u32;
        let (mut pow2, mut log2) = (1u32, 0u32);
        while pow2 * 2 <= count {
            pow2 *= 2;
            log2 += 1;
        }
        let mut out = Vec::new();
        let p32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_be_bytes());
        let p16 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&(x as u16).to_be_bytes());
        p32(&mut out, if cff { 0x4F54_544F } else { 0x0001_0000 });
        p16(&mut out, count);
        p16(&mut out, pow2 * 16);
        p16(&mut out, log2);
        p16(&mut out, count * 16 - pow2 * 16);
        let mut at = 12 + 16 * count;
        for (tag, d) in &tables {
            let len = cf::data_bytes(d.0).len() as u32;
            p32(&mut out, *tag);
            p32(&mut out, 0);
            p32(&mut out, at);
            p32(&mut out, len);
            at += (len + 3) & !3;
        }
        for (_, d) in &tables {
            out.extend_from_slice(cf::data_bytes(d.0));
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        Some(out)
    }
}

/// CoreText's weight trait (-1..1) for an OpenType weight.
fn ct_weight(w: i32) -> f64 {
    match w {
        ..=100 => -0.8,
        101..=200 => -0.6,
        201..=300 => -0.4,
        301..=400 => 0.0,
        401..=500 => 0.23,
        501..=600 => 0.3,
        601..=700 => 0.4,
        701..=800 => 0.56,
        _ => 0.62,
    }
}

/// The system UI font (SF), at 13 points.
pub fn system_ui() -> Option<Font> {
    Font::new(unsafe { CTFontCreateUIFontForLanguage(UI_FONT_SYSTEM, 13.0, null()) })
}

/// The system UI font with these symbolic traits, where CoreText has a face for them.
pub fn with_traits(f: &Font, bold: bool, italic: bool) -> Option<Font> {
    let want = if italic { TRAIT_ITALIC } else { 0 } | if bold { TRAIT_BOLD } else { 0 };
    if want == 0 {
        return None;
    }
    Font::new(unsafe { CTFontCreateCopyWithSymbolicTraits(f.raw(), 0.0, null(), want, want) })
}

/// A named family at a weight and slant; None when it is not installed (CoreText would
/// offer some other family).
pub fn named(family: &str, weight: i32, italic: bool) -> Option<Font> {
    let _pool = objc::Pool::new();
    let num = |v: f64| -> Id { msg!(Id; objc::class(c"NSNumber"), "numberWithDouble:", v => f64) };
    let dict = |k: &[Id], v: &[Id]| -> Id { msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObjects:forKeys:count:", v.as_ptr() => *const Id, k.as_ptr() => *const Id, k.len() => usize) };
    let traits = unsafe { dict(&[kCTFontWeightTrait as Id, kCTFontSymbolicTrait as Id], &[num(ct_weight(weight)), msg!(Id; objc::class(c"NSNumber"), "numberWithUnsignedInt:", if italic { TRAIT_ITALIC } else { 0 } => u32)]) };
    let attrs = unsafe { dict(&[kCTFontFamilyNameAttribute as Id, kCTFontTraitsAttribute as Id], &[objc::ns_string(family), traits]) };
    let d = Cf(unsafe { CTFontDescriptorCreateWithAttributes(attrs.cast_const()) });
    if d.is_null() {
        return None;
    }
    let f = Font::new(unsafe { CTFontCreateWithFontDescriptor(d.0, 13.0, null()) })?;
    f.family_name().eq_ignore_ascii_case(family).then_some(f)
}

/// A font by its name.
pub fn by_name(name: &str) -> Option<Font> {
    let n = cf::cf_string(name);
    Font::new(unsafe { CTFontCreateWithName(n.0, 13.0, null()) })
}

/// The fonts that may draw `cp`, best first: CoreText's own choice after the system UI
/// font, then the system's cascade list for the user's languages.
pub fn fallbacks(cp: u32) -> (Vec<u16>, Vec<Font>) {
    let mut units = [0u16; 2];
    let units = char::from_u32(cp).map_or(&[][..], |c| &*c.encode_utf16(&mut units)).to_vec();
    let mut out = Vec::new();
    let Some(base) = system_ui() else { return (units, out) };
    if units.is_empty() {
        return (units, out);
    }
    let s = Cf(unsafe { cf::CFStringCreateWithCharacters(null(), units.as_ptr(), units.len() as isize) });
    if let Some(f) = Font::new(unsafe { CTFontCreateForString(base.raw(), s.0, cf::CFRange { location: 0, length: units.len() as isize }) }) {
        out.push(f);
    }
    let langs = Cf(unsafe { cf::CFLocaleCopyPreferredLanguages() });
    let list = Cf(unsafe { CTFontCopyDefaultCascadeListForLanguages(base.raw(), langs.0) });
    if !list.is_null() {
        let n = unsafe { cf::CFArrayGetCount(list.0) };
        for i in 0..n {
            let d = unsafe { cf::CFArrayGetValueAtIndex(list.0, i) };
            if let Some(f) = Font::new(unsafe { CTFontCreateWithFontDescriptor(d, 13.0, null()) }) {
                out.push(f);
            }
        }
    }
    (units, out)
}
