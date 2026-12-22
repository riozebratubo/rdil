//! The system's faces (DIL's dil/support/apple/dil_fonts_apple.mm): CoreText says which font is a family at a weight and slant and which font has a
//! code point; the face it picked is handed to rdil's fonts as an sfnt of its own, named
//! "coretext:<PostScript name>" so it is copied once.
//!
//! A variable font (SF) comes over at its default instance; its other weights are that
//! face, thickened and slanted by rdil's fonts. Apple Color Emoji (`sbix`) and macOS 26's
//! `hvgl` faces are never handed over: rdil cannot draw them.

use rdil_render::font::{FaceId, Fonts};
use rdil_sys::macos::coretext::{self, Font};

/// The face of a CoreText font, loaded once.
fn face_of(fonts: &mut Fonts, f: &Font) -> FaceId {
    let ps = f.postscript_name();
    if ps.is_empty() || ps.contains("AppleColorEmoji") {
        return FaceId::NONE;
    }
    let name = format!("coretext:{ps}");
    let known = fonts.find_named(&name);
    if known.is_some() {
        return known;
    }
    match f.sfnt() {
        Some(bytes) => fonts.load_named(&name, &bytes),
        None => FaceId::NONE,
    }
}

fn mac_family(family: &str) -> &str {
    match family {
        "serif" => "Times New Roman",
        "monospace" | "mono" => "Menlo",
        "cursive" => "Apple Chancery",
        "fantasy" => "Papyrus",
        f => f,
    }
}

fn system_family(f: &str) -> bool {
    matches!(f, "sans-serif" | "sans" | "system-ui" | "-apple-system" | "SF Pro" | "SF Pro Text" | "SF Pro Display" | "Segoe UI" | "Segoe UI Variable")
}

/// A family at a weight and slant; NONE when CoreText would only offer another family.
pub fn system_face(fonts: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId {
    if family.is_empty() {
        return FaceId::NONE;
    }
    let plain = weight == 400 && !italic;
    let (f, regular) = if system_family(family) {
        let Some(ui) = coretext::system_ui() else { return FaceId::NONE };
        match (!plain).then(|| coretext::with_traits(&ui, weight >= 600, italic)).flatten() {
            Some(g) => (g, Some(ui)),
            None => (ui, None),
        }
    } else {
        let name = mac_family(family);
        let Some(f) = coretext::named(name, weight, italic) else { return FaceId::NONE };
        let regular = if plain { None } else { coretext::named(name, 400, false) };
        (f, regular)
    };
    // another weight of the same variable file is drawn at its default instance anyway:
    // the regular face instead, which rdil thickens and slants
    let f = match regular {
        Some(r) if r.same_variable_file(&f) => r,
        _ => f,
    };
    face_of(fonts, &f)
}

/// The font CoreText would draw the code point with, then the families that have long
/// carried CJK and symbols with drawable outlines.
pub fn fallback_face(fonts: &mut Fonts, cp: u32) -> FaceId {
    let (units, candidates) = coretext::fallbacks(cp);
    if units.is_empty() {
        return FaceId::NONE;
    }
    for f in &candidates {
        if f.has(&units) {
            let face = face_of(fonts, f);
            if face.is_some() {
                return face;
            }
        }
    }
    for fam in ["Hiragino Sans", "Hiragino Sans GB", "Apple SD Gothic Neo", "Songti SC", "Heiti SC", "Arial Unicode MS", "Apple Symbols", "STIXGeneral"] {
        if let Some(f) = coretext::by_name(fam)
            && f.has(&units)
        {
            let face = face_of(fonts, &f);
            if face.is_some() {
                return face;
            }
        }
    }
    FaceId::NONE
}

/// The system's faces as the default (sans-serif) at `default_px`, the resolver and the
/// fallbacks. False when CoreText gave no face at all.
pub fn use_system_fonts(default_px: f32) -> bool {
    rdil_render::font::with(|fonts| {
        fonts.set_fallback_loader(Some(fallback_face));
        let mut def = system_face(fonts, "sans-serif", 400, false);
        if def.is_none() {
            def = system_face(fonts, "Helvetica Neue", 400, false);
        }
        if def.is_none() {
            rdil_core::log::error("rdil", "no system font could be read through CoreText");
            return false;
        }
        fonts.set_default(def, default_px);
        fonts.set_default_family("sans-serif");
        fonts.set_resolver(Some(system_face));
        fonts.register_face("sans-serif", 400, false, def);
        true
    })
}

/// The system's faces behind whatever is the default (the preview's resolver of its own).
pub fn use_system_fallback_fonts() {
    rdil_render::font::with(|fonts| fonts.set_fallback_loader(Some(fallback_face)));
}
