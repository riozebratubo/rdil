//! The desktop layer (rdil-ui's `desktop`, shared with the Linux host) and the fonts
//! Windows provides.

pub use rdil_ui::desktop::{Desktop, Insets, add_asset_root, asset_roots, pak_lookup, read_asset, set_embedded_assets, set_lifecycle};

use rdil_render::font::{FaceId, Fonts};
use std::cell::{Cell, RefCell};

// ---- system fonts ----------------------------------------------------------------------

thread_local! {
    /// The Fluent style asked for its faces (the resolver is a plain fn: it reads this).
    static FLUENT_FACES: Cell<bool> = const { Cell::new(false) };
    static REG_FACES: RefCell<Option<Vec<RegFace>>> = const { RefCell::new(None) };
}

pub fn use_fluent_faces(on: bool) {
    FLUENT_FACES.with(|f| f.set(on));
}

fn fonts_dir_system() -> String {
    let w = std::env::var("WINDIR").or_else(|_| std::env::var("SystemRoot")).unwrap_or_else(|_| "C:/Windows".into());
    format!("{w}/Fonts")
}

fn fonts_dir_user() -> Option<String> {
    std::env::var("LOCALAPPDATA").ok().map(|l| format!("{l}/Microsoft/Windows/Fonts"))
}

fn font_exists(p: &str) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

/// The first of the files there is, loaded.
fn try_files(fonts: &mut Fonts, names: &[&str]) -> FaceId {
    let sys = fonts_dir_system();
    let usr = fonts_dir_user();
    for n in names {
        let p = format!("{sys}/{n}");
        if font_exists(&p) {
            let f = fonts.load_file(&p);
            if f.is_some() {
                return f;
            }
        }
        if let Some(u) = &usr {
            let p = format!("{u}/{n}");
            if font_exists(&p) {
                let f = fonts.load_file(&p);
                if f.is_some() {
                    return f;
                }
            }
        }
    }
    FaceId::NONE
}

/// The first of the files that has a glyph for `cp`.
fn try_files_for(fonts: &mut Fonts, names: &[&str], cp: u32) -> FaceId {
    for n in names {
        let f = try_files(fonts, &[n]);
        if f.is_some() && fonts.has_glyph(f, cp) {
            return f;
        }
    }
    FaceId::NONE
}

/// The fonts Windows lists (HKLM, then HKCU's), each face with its family and style:
/// "Calibri Bold Italic (TrueType)" = calibriz.ttf is Calibri, bold + italic. .ttf only.
#[derive(Clone, Debug)]
struct RegFace {
    /// lower case, no spaces
    family: String,
    /// the file's name without .ttf, lower case
    stem: String,
    /// a bare name in the Fonts folder, or a whole path
    file: String,
    /// 1 bold, 2 italic
    style: i32,
}

fn squeezed(s: &str) -> String {
    s.chars().filter(|&c| c != ' ').map(|c| c.to_ascii_lowercase()).collect()
}

fn read_registry_faces() -> Vec<RegFace> {
    let mut out = Vec::new();
    for machine in [true, false] {
        for (name, file) in rdil_sys::win::reg_strings(machine, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts") {
            if file.len() <= 4 || squeezed(&file[file.len() - 4..]) != ".ttf" {
                continue;
            }
            let slash = file.rfind(['\\', '/']).map_or(0, |s| s + 1);
            let stem = squeezed(&file[slash..file.len() - 4]);
            let mut label = name.clone();
            if let Some(paren) = label.rfind(" (") {
                label.truncate(paren); // " (TrueType)"
            }
            // each of "A & B", its style words taken off the end
            for part in label.split(" & ") {
                let mut low = part.to_ascii_lowercase();
                let mut style = 0;
                loop {
                    let mut cut = false;
                    for (word, bit) in [(" bold", 1), (" italic", 2), (" oblique", 2), (" regular", 0)] {
                        if low.len() > word.len() && low.ends_with(word) {
                            low.truncate(low.len() - word.len());
                            style |= bit;
                            cut = true;
                        }
                    }
                    if !cut {
                        break;
                    }
                }
                let family = squeezed(&low);
                if !family.is_empty() {
                    out.push(RegFace { family, stem: stem.clone(), file: file.clone(), style });
                }
            }
        }
    }
    out
}

fn with_registry_faces<R>(f: impl FnOnce(&[RegFace]) -> R) -> R {
    REG_FACES.with(|r| {
        let mut r = r.borrow_mut();
        let faces = r.get_or_insert_with(read_registry_faces);
        f(faces)
    })
}

/// `fam`'s own face for the style as Windows lists it: by its family name in any case or
/// spacing, or by its regular file's name. NONE when Windows lists none.
fn registry_face(fonts: &mut Fonts, fam: &str, bold: bool, italic: bool) -> FaceId {
    let key = squeezed(fam);
    let want = (if bold { 1 } else { 0 }) | (if italic { 2 } else { 0 });
    let files: Vec<String> = with_registry_faces(|faces| {
        let family = faces.iter().find(|f| f.family == key).map(|f| f.family.clone()).or_else(|| faces.iter().find(|f| f.style == 0 && f.stem == key).map(|f| f.family.clone()));
        let Some(family) = family else { return Vec::new() };
        faces.iter().filter(|f| f.family == family && f.style == want).map(|f| f.file.clone()).collect()
    });
    for file in files {
        let whole = file.contains(':') || file.starts_with("\\\\");
        if whole {
            if font_exists(&file) {
                let f = fonts.load_file(&file);
                if f.is_some() {
                    return f;
                }
            }
            continue;
        }
        let f = try_files(fonts, &[&file]);
        if f.is_some() {
            return f;
        }
    }
    FaceId::NONE
}

/// The resolver: a family, a weight and a slant to a file Windows has.
fn resolve_windows_face(fonts: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId {
    if family.is_empty() {
        return FaceId::NONE;
    }
    let fam = family;
    let bold = weight >= 600;
    let light = weight < 350;
    // The Fluent style's faces: Segoe UI Variable for the upright regular, Segoe UI
    // Semibold for Fluent's 600. Windows 10 has no Segoe UI Variable; the classic files
    // stand in.
    if FLUENT_FACES.with(|f| f.get()) && !italic && matches!(fam, "sans-serif" | "sans" | "system-ui" | "Segoe UI Variable") {
        if (550..650).contains(&weight) {
            let f = try_files(fonts, &["seguisb.ttf", "segoeuib.ttf"]);
            if f.is_some() {
                return f;
            }
        } else if (350..550).contains(&weight) {
            let f = try_files(fonts, &["SegUIVar.ttf", "segoeui.ttf"]);
            if f.is_some() {
                return f;
            }
        }
    }
    if matches!(fam, "sans-serif" | "sans" | "Segoe UI" | "system-ui" | "Segoe UI Variable") {
        let one = if italic {
            if bold { "segoeuiz.ttf" } else { "segoeuii.ttf" }
        } else if bold {
            "segoeuib.ttf"
        } else if light {
            "segoeuil.ttf"
        } else {
            "segoeui.ttf"
        };
        return try_files(fonts, &[one, "segoeui.ttf", "arial.ttf"]);
    }
    if matches!(fam, "serif" | "Georgia") {
        let one = if italic {
            if bold { "georgiaz.ttf" } else { "georgiai.ttf" }
        } else if bold {
            "georgiab.ttf"
        } else {
            "georgia.ttf"
        };
        return try_files(fonts, &[one, "georgia.ttf", "times.ttf"]);
    }
    if matches!(fam, "monospace" | "mono" | "Consolas") {
        let one = if italic {
            if bold { "consolaz.ttf" } else { "consolai.ttf" }
        } else if bold {
            "consolab.ttf"
        } else {
            "consola.ttf"
        };
        return try_files(fonts, &[one, "consola.ttf", "cour.ttf"]);
    }
    // Any other family: its face as Windows lists it, then the classic names: "Arial" ->
    // arial.ttf, arialbd.ttf, ariali.ttf, arialbi.ttf.
    let f = registry_face(fonts, fam, bold, italic);
    if f.is_some() {
        return f;
    }
    let low: String = fam.chars().filter(|&c| c != ' ').map(|c| c.to_ascii_lowercase()).collect();
    let a = format!("{low}{}.ttf", if bold { if italic { "bi" } else { "bd" } } else if italic { "i" } else { "" });
    let b = format!("{low}.ttf");
    try_files(fonts, &[&a, &b])
}

/// A face for a code point no loaded face has: kana and ideographs from a CJK face,
/// Hangul from Malgun, symbols and emoji from Segoe's, the complex scripts from the face
/// Windows ships for each. Loaded the first time one is asked for.
fn fallback_face(fonts: &mut Fonts, cp: u32) -> FaceId {
    let cjk = ["YuGothR.ttc", "msyh.ttc", "meiryo.ttc", "msgothic.ttc", "simsun.ttc"];
    if (0x1100..=0x11FF).contains(&cp) || (0xAC00..=0xD7AF).contains(&cp) || (0x3130..=0x318F).contains(&cp) {
        return try_files(fonts, &["malgun.ttf"]);
    }
    if (0x2E80..=0x9FFF).contains(&cp) || (0xF900..=0xFAFF).contains(&cp) || (0xFE30..=0xFE4F).contains(&cp) || (0xFF00..=0xFFEF).contains(&cp) || (0x20000..=0x2FFFF).contains(&cp) {
        return try_files_for(fonts, &cjk, cp);
    }
    if (0x2190..=0x2BFF).contains(&cp) || (0x1F000..=0x1FAFF).contains(&cp) {
        // emoji first for the pictograph planes, text symbols first for arrows and the like
        return if cp >= 0x1F000 { try_files_for(fonts, &["seguiemj.ttf", "seguisym.ttf"], cp) } else { try_files_for(fonts, &["seguisym.ttf", "seguiemj.ttf"], cp) };
    }
    if (0x0590..=0x08FF).contains(&cp) || (0xFB1D..=0xFDFF).contains(&cp) || (0xFE70..=0xFEFF).contains(&cp) || (0x1EE00..=0x1EEFF).contains(&cp) {
        return try_files(fonts, &["segoeui.ttf", "tahoma.ttf", "arial.ttf"]);
    }
    if (0x0900..=0x0DFF).contains(&cp) || (0xA8E0..=0xA8FF).contains(&cp) || (0x11000..=0x111FF).contains(&cp) {
        return try_files(fonts, &["Nirmala.ttc"]);
    }
    if (0x0E00..=0x0EFF).contains(&cp) || (0x1780..=0x17FF).contains(&cp) || (0x19E0..=0x19FF).contains(&cp) {
        return try_files(fonts, &["LeelawUI.ttf", "leelawui.ttf", "tahoma.ttf", "Nirmala.ttc"]);
    }
    if (0x0F00..=0x0FFF).contains(&cp) {
        return try_files(fonts, &["himalaya.ttf"]);
    }
    if (0x1000..=0x109F).contains(&cp) {
        return try_files(fonts, &["mmrtext.ttf"]);
    }
    if (0x1200..=0x139F).contains(&cp) || (0x2D80..=0x2DDF).contains(&cp) {
        return try_files(fonts, &["nyala.ttf"]);
    }
    if (0x1800..=0x18AF).contains(&cp) {
        return try_files(fonts, &["monbaiti.ttf"]);
    }
    if (0x0300..=0x2BFF).contains(&cp) {
        return try_files(fonts, &["segoeui.ttf", "seguisym.ttf", "arial.ttf"]);
    }
    FaceId::NONE
}

/// Windows' own faces as the default (sans-serif) at `default_px`, its resolver and its
/// fallbacks. False when there is no sans-serif face.
pub fn use_system_fonts(default_px: f32) -> bool {
    rdil_render::font::with(|fonts| {
        fonts.set_fallback_loader(Some(fallback_face));
        let def = resolve_windows_face(fonts, "sans-serif", 400, false);
        fonts.set_default(def, default_px);
        fonts.set_default_family("sans-serif");
        fonts.set_resolver(Some(resolve_windows_face));
        if def.is_some() {
            fonts.register_face("sans-serif", 400, false, def);
        }
        def.is_some()
    })
}

pub fn use_system_fallback_fonts() {
    rdil_render::font::with(|fonts| fonts.set_fallback_loader(Some(fallback_face)));
}

