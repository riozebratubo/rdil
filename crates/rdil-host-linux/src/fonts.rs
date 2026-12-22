//! The system's faces (DIL's dil_fonts_linux.cpp): fontconfig says
//! which file is a family at a weight and which font has a code point. Without fontconfig
//! (a minimal container) a few well-known files are tried.

use rdil_render::font::{FaceId, Fonts};
use rdil_sys::linux::fontconfig as fc;

const PATHS: [&str; 8] = [
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
];

fn generic(f: &str) -> bool {
    matches!(f, "sans-serif" | "sans" | "serif" | "monospace" | "mono" | "system-ui" | "cursive" | "fantasy")
}

fn fc_name(family: &str) -> &str {
    match family {
        "sans" | "system-ui" | "Segoe UI" | "Segoe UI Variable" => "sans-serif",
        "mono" => "monospace",
        _ => family,
    }
}

/// A system face by family, weight and slant; NONE when fontconfig would only offer
/// another family in a named one's place.
pub fn system_face(fonts: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId {
    if family.is_empty() {
        return FaceId::NONE;
    }
    let asked = fc_name(family);
    let Some(found) = fc::find(asked, weight, italic) else { return FaceId::NONE };
    if !generic(asked) && !found.family.eq_ignore_ascii_case(asked) {
        return FaceId::NONE;
    }
    fonts.load_file(&found.path)
}

fn fallback_face(fonts: &mut Fonts, cp: u32) -> FaceId {
    fc::fallback(cp).map_or(FaceId::NONE, |f| fonts.load_file(&f.path))
}

/// The system's faces behind whatever is the default, for the code points it lacks.
pub fn use_system_fallback_fonts() {
    rdil_render::font::with(|fonts| fonts.set_fallback_loader(Some(fallback_face)));
}

fn from_paths(fonts: &mut Fonts) -> FaceId {
    for p in PATHS {
        let f = fonts.load_file(p);
        if f.is_some() {
            return f;
        }
    }
    FaceId::NONE
}

/// The desktop's faces as the default (sans-serif) at `default_px`, the resolver and the
/// fallbacks. False when there is no sans-serif face at all.
pub fn use_system_fonts(default_px: f32) -> bool {
    rdil_render::font::with(|fonts| {
        fonts.set_fallback_loader(Some(fallback_face));
        let mut def = system_face(fonts, "sans-serif", 400, false);
        if def.is_none() {
            def = from_paths(fonts);
        }
        if def.is_none() {
            rdil_core::log::error("rdil", "no system font could be found (fontconfig missing, and none of the usual files)");
            return false;
        }
        fonts.set_default(def, default_px);
        fonts.set_default_family("sans-serif");
        fonts.set_resolver(Some(system_face));
        fonts.register_face("sans-serif", 400, false, def);
        true
    })
}
