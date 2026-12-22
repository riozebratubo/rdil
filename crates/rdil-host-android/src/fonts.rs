//! The phone's fonts (DIL's dil_android.cpp, "System fonts").
//!
//! Android keeps its faces in /system/fonts under a naming convention rather than in a
//! registry an app can query without Java: Roboto-Regular.ttf, Roboto-BoldItalic.ttf,
//! NotoSerif-Bold.ttf. So a family DIL has not been given is looked for by that
//! convention, once per family, weight and slant; the font system remembers the answer, a
//! miss included.

use rdil_render::font::{FaceId, Fonts};
use std::cell::RefCell;

const DIR: &str = "/system/fonts";

/// What a screen means by the generic families, as Android ships them.
fn concrete_family(f: &str) -> &str {
    match f {
        "sans-serif" | "sans" => "Roboto",
        "serif" => "NotoSerif",
        "monospace" | "mono" => "RobotoMono",
        "sans-serif-condensed" => "RobotoCondensed",
        f => f,
    }
}

/// The name Android's files use for the weight nearest to the one asked.
fn weight_name(weight: i32) -> &'static str {
    const NAMES: [(i32, &str); 9] = [(100, "Thin"), (200, "ExtraLight"), (300, "Light"), (400, "Regular"), (500, "Medium"), (600, "SemiBold"), (700, "Bold"), (800, "ExtraBold"), (900, "Black")];
    NAMES.iter().min_by_key(|n| (n.0 - weight).abs()).map_or("Regular", |n| n.1)
}

fn try_file(fonts: &mut Fonts, name: &str) -> FaceId {
    let path = format!("{DIR}/{name}");
    if std::fs::metadata(&path).is_ok_and(|m| m.is_file()) { fonts.load_file(&path) } else { FaceId::NONE }
}

fn resolve(fonts: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId {
    if family.is_empty() {
        return FaceId::NONE;
    }
    let (fam, wn) = (concrete_family(family), weight_name(weight));
    let it = if italic { "Italic" } else { "" };
    // the weight and slant asked for; Roboto-Italic.ttf rather than -RegularItalic; the
    // weight without the slant; the family's plain face; the file named after the family
    // alone, which is how a few vendors ship one
    let mut names = vec![format!("{fam}-{wn}{it}.ttf")];
    if italic && wn == "Regular" {
        names.push(format!("{fam}-Italic.ttf"));
    }
    names.extend([format!("{fam}-{wn}.ttf"), format!("{fam}-Regular.ttf"), format!("{fam}.ttf")]);
    names.iter().map(|n| try_file(fonts, n)).find(|f| f.is_some()).unwrap_or(FaceId::NONE)
}

/// Which of the phone's faces carry a script, by the names Android's Noto files have, best
/// first. A vendor that names them otherwise loses nothing it had: the character is a box.
const SCRIPTS: &[(u32, u32, &[&str])] = &[
    (0x0530, 0x058F, &["NotoSansArmenian"]),
    (0x0590, 0x05FF, &["NotoSansHebrew", "NotoSerifHebrew"]),
    (0x0600, 0x06FF, &["NotoNaskhArabic", "NotoSansArabic", "NotoKufiArabic"]),
    (0x0700, 0x074F, &["NotoSansSyriac", "NotoSansArabic"]),
    (0x0750, 0x077F, &["NotoNaskhArabic", "NotoSansArabic"]),
    (0x0780, 0x07BF, &["NotoSansThaana"]),
    (0x07C0, 0x07FF, &["NotoSansNKo"]),
    (0x08A0, 0x08FF, &["NotoNaskhArabic", "NotoSansArabic"]),
    (0x0900, 0x097F, &["NotoSansDevanagari"]),
    (0x0980, 0x09FF, &["NotoSansBengali"]),
    (0x0A00, 0x0A7F, &["NotoSansGurmukhi"]),
    (0x0A80, 0x0AFF, &["NotoSansGujarati"]),
    (0x0B00, 0x0B7F, &["NotoSansOriya"]),
    (0x0B80, 0x0BFF, &["NotoSansTamil"]),
    (0x0C00, 0x0C7F, &["NotoSansTelugu"]),
    (0x0C80, 0x0CFF, &["NotoSansKannada"]),
    (0x0D00, 0x0D7F, &["NotoSansMalayalam"]),
    (0x0D80, 0x0DFF, &["NotoSansSinhala"]),
    (0x0E00, 0x0E7F, &["NotoSansThai"]),
    (0x0E80, 0x0EFF, &["NotoSansLao"]),
    (0x0F00, 0x0FFF, &["NotoSerifTibetan", "NotoSansTibetan"]),
    (0x1000, 0x109F, &["NotoSansMyanmar"]),
    (0x10A0, 0x10FF, &["NotoSansGeorgian"]),
    (0x1200, 0x139F, &["NotoSansEthiopic"]),
    (0x1780, 0x17FF, &["NotoSansKhmer"]),
    (0xFB1D, 0xFB4F, &["NotoSansHebrew"]),
    (0xFB50, 0xFDFF, &["NotoNaskhArabic", "NotoSansArabic"]),
    (0xFE70, 0xFEFF, &["NotoNaskhArabic", "NotoSansArabic"]),
    (0x1100, 0x11FF, &["NotoSansCJK", "NotoSerifCJK"]),
    (0x2E80, 0x9FFF, &["NotoSansCJK", "NotoSerifCJK"]),
    (0xAC00, 0xD7AF, &["NotoSansCJK", "NotoSerifCJK"]),
    (0xF900, 0xFAFF, &["NotoSansCJK", "NotoSerifCJK"]),
    (0xFF00, 0xFFEF, &["NotoSansCJK", "NotoSerifCJK"]),
    (0x20000, 0x2FFFF, &["NotoSansCJK", "NotoSerifCJK"]),
    (0x1F000, 0x1FAFF, &["NotoColorEmoji", "NotoSansSymbols2"]),
    (0x2190, 0x2BFF, &["NotoSansSymbols", "NotoSansSymbols2", "NotoColorEmoji"]),
    (0x0300, 0x036F, &["NotoSans-", "Roboto-"]),
];

/// Files past this are not opened just to look for a glyph in the second pass: a loaded
/// file is kept for good, and the CJK collections are ~20 MB each -- one unassigned code
/// point in their range loaded every weight of every one. A face the first (Regular) pass
/// wants is loaded however big.
const SECOND_PASS_MAX: u64 = 4 << 20;

#[derive(Default)]
struct Known {
    /// the files of /system/fonts, sorted; read once
    files: Option<Vec<String>>,
    /// code points no phone face has, so a text drawn every frame with one in it does not
    /// walk the table and the files again
    none: Vec<u32>,
}

thread_local! {
    static KNOWN: RefCell<Known> = RefCell::new(Known::default());
}

fn files() -> Vec<String> {
    KNOWN.with(|k| {
        k.borrow_mut()
            .files
            .get_or_insert_with(|| {
                let mut v: Vec<String> = std::fs::read_dir(DIR).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| [".ttf", ".otf", ".ttc"].iter().any(|x| n.len() > 4 && n.ends_with(x))).collect();
                v.sort();
                v
            })
            .clone()
    })
}

/// A face for the character no loaded face has: the scripts Roboto lacks, emoji, CJK.
pub(crate) fn fallback(fonts: &mut Fonts, cp: u32) -> FaceId {
    if KNOWN.with(|k| k.borrow().none.contains(&cp)) {
        return FaceId::NONE;
    }
    let files = files();
    for (_, _, names) in SCRIPTS.iter().filter(|s| (s.0..=s.1).contains(&cp)) {
        for name in *names {
            // Regular first, then whatever else carries the name
            for pass in 0..2 {
                for f in files.iter().filter(|f| f.starts_with(name) && (pass == 1 || f.contains("Regular"))) {
                    let path = format!("{DIR}/{f}");
                    if pass == 1 && !std::fs::metadata(&path).is_ok_and(|m| m.len() <= SECOND_PASS_MAX) {
                        continue;
                    }
                    let face = fonts.load_file(&path);
                    if face.is_some() && fonts.has_glyph(face, cp) {
                        return face;
                    }
                }
            }
        }
    }
    KNOWN.with(|k| {
        let mut k = k.borrow_mut();
        if k.none.len() < 512 {
            k.none.push(cp);
        }
    });
    FaceId::NONE
}

/// The phone's UI face as the default at `default_px`, and the font system taught where the
/// rest are. False when the phone has no readable .ttf at all.
pub(crate) fn use_system_fonts(default_px: f32) -> bool {
    rdil_render::font::with(|fonts| {
        fonts.set_fallback_loader(Some(fallback));
        // the names a phone is known to use, newest first; then whatever .ttf the vendor
        // happened to ship
        let mut def = fonts.load_first(&["/system/fonts/Roboto-Regular.ttf", "/system/fonts/NotoSans-Regular.ttf", "/system/fonts/DroidSans.ttf"]);
        if def.is_none() {
            def = files().iter().filter(|f| f.ends_with(".ttf")).map(|f| fonts.load_file(&format!("{DIR}/{f}"))).find(|f| f.is_some()).unwrap_or(FaceId::NONE);
        }
        fonts.set_default(def, default_px);
        fonts.set_default_family("sans-serif");
        fonts.set_resolver(Some(resolve));
        if def.is_some() {
            fonts.register_face("sans-serif", 400, false, def);
        }
        def.is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_have_android_names() {
        assert_eq!([100, 350, 400, 450, 650, 900].map(weight_name), ["Thin", "Light", "Regular", "Regular", "SemiBold", "Black"]);
    }
}
