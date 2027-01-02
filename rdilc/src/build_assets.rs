//! What an app's build packs beside its code (DIL's `<stem>.dil.assets` lists, `FONTS` and
//! `dilc --pack-assets`), and the app's `[package.metadata.rdil]` (DECISIONS D7), where the
//! keywords of DIL's dil_app() that are data live:
//!
//! ```toml
//! [package.metadata.rdil]
//! fonts = ["ui/fonts/Inter.ttf", "ui/fonts/brand.otf=Brand", "ui/more-fonts"]   # FONTS
//! target_sdk = 35                                                              # TARGET_SDK
//! version_name = "1.2"                                                         # VERSION_NAME
//! version_code = 12                                                            # VERSION_CODE
//! ```
//!
//! `$OUT_DIR/dil_assets.txt` is the list, "<path in the app>TAB<file on this machine>" a
//! line: the Android build packs it under assets/, the Windows one into the exe's
//! DILASSETS resource.

use std::path::Path;

pub(crate) fn stop(why: &str) -> ! {
    eprintln!("rdilc: {why}");
    std::process::exit(1);
}

/// `[package.metadata.rdil]` of the crate being built, as cargo reads it (so no TOML parser
/// here); null when it has none.
pub fn app_metadata() -> rdil_json::Value {
    // The preview builds an app's screens in a crate of its own (preview/world): it
    // names the app's folder in RDIL_APP_DIR, and that app's metadata is read instead, its
    // folders and files made absolute (DIL's preview takes the app's configured ICONS/ASSETS/FONTS
    // and TRANSLATIONS).
    println!("cargo:rerun-if-env-changed=RDIL_APP_DIR");
    if let Some(app) = std::env::var_os("RDIL_APP_DIR").filter(|d| !d.is_empty()) {
        let mut meta = read_metadata(Path::new(&app));
        for key in ["icons", "assets", "fonts", "translations"] {
            let items: Vec<String> = meta.get(key).elements().iter().map(|v| v.to_str("").to_string()).collect();
            if items.is_empty() {
                continue;
            }
            let mut list = rdil_json::array();
            for it in items {
                let it = in_rdil(&it);
                let p = Path::new(&it);
                let full = if p.is_absolute() { it.clone() } else { Path::new(&app).join(&it).to_string_lossy().replace('\\', "/") };
                list.push(full.into());
            }
            meta.set(key, list);
        }
        return meta;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into());
    read_metadata(Path::new(&dir))
}

/// `[package.metadata.rdil]` of the crate in `dir` (an empty object for none).
fn read_metadata(dir: &Path) -> rdil_json::Value {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let toml = dir.join("Cargo.toml");
    // (most apps have none: cargo is not asked)
    if !std::fs::read_to_string(&toml).is_ok_and(|t| t.contains("metadata.rdil")) {
        return rdil_json::object();
    }
    let out = std::process::Command::new(cargo).args(["metadata", "--no-deps", "--offline", "--format-version", "1", "--manifest-path"]).arg(&toml).output();
    let Ok(out) = out else { stop("cargo metadata could not be run") };
    let Ok(json) = rdil_json::parse(&String::from_utf8_lossy(&out.stdout)) else {
        stop(&format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    };
    let same = |p: &str| std::fs::canonicalize(p).ok() == std::fs::canonicalize(&toml).ok();
    for p in json.get("packages").elements() {
        if same(p.get("manifest_path").to_str("")) {
            let m = p.get("metadata").get("rdil");
            if !m.is_null() {
                return m.clone();
            }
        }
    }
    rdil_json::object()
}

/// The folders `key` names (relative to the crate), each file under them with the name an
/// app asks for it by: its path from the directory of the .dil above it (DIL's ASSETS and
/// ICONS rule). A file under no .dil's directory stops the build.
fn under_dils(meta: &rdil_json::Value, key: &str, dil_dirs: &[std::path::PathBuf], keep: &dyn Fn(&Path) -> bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // (absolute and without `.`: a file's path is compared with each)
    let dils: Vec<std::path::PathBuf> = dil_dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()).collect();
    for item in meta.get(key).elements() {
        let dir = item.to_str("");
        println!("cargo:rerun-if-changed={dir}");
        let p = Path::new(dir);
        if !p.is_dir() {
            stop(&format!("{key}: {dir} is not a directory"));
        }
        let mut files = Vec::new();
        walk(p, &mut files);
        files.sort();
        for f in files.into_iter().filter(|f| keep(f)) {
            let abs = std::fs::canonicalize(&f).unwrap_or(f.clone());
            let Some(rel) = dils.iter().find_map(|d| abs.strip_prefix(d).ok()) else {
                stop(&format!("{key}: {} is not under the directory of any .dil, so there is no path the app could ask for it by", abs.display()));
            };
            let file = absolute(&f);
            out.push((rel.to_string_lossy().replace('\\', "/"), file));
        }
    }
    out
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// `assets`: DIL's ASSETS, folders packed whole.
pub fn assets(meta: &rdil_json::Value, dil_dirs: &[std::path::PathBuf]) -> Vec<(String, String)> {
    under_dils(meta, "assets", dil_dirs, &|_| true)
}

/// `icons`: DIL's ICONS, the SVGs under each folder compiled into `<out>/dil_icons.rs`
/// (`--compile-icons`' module). False when the app names none.
pub fn icons(meta: &rdil_json::Value, dil_dirs: &[std::path::PathBuf], out: &Path) -> bool {
    let list = under_dils(meta, "icons", dil_dirs, &|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")));
    if meta.get("icons").elements().is_empty() {
        return false;
    }
    for (_, f) in &list {
        println!("cargo:rerun-if-changed={f}");
    }
    let manifest = out.join("app.dil.icons");
    let text: String = list.iter().map(|(n, f)| format!("{n}\t{f}\n")).collect();
    crate::build::write_or_stop(&manifest, &text);
    if crate::icons_mode::compile_icons(&manifest, out, None) != 0 {
        stop("the app's icons did not compile");
    }
    true
}

/// A font the app bundles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Font {
    /// "fonts/Inter.ttf"
    pub asset: String,
    pub file: String,
    /// empty: the file's own
    pub family: String,
    /// `GLYPHS` after it: cut to the characters the app writes (Some(true) for
    /// `GLYPHS LIGATURES`), DECISIONS D88
    pub cut: Option<bool>,
}

/// An entry's words after its path: (the rest, None | Some(ligatures)). Only `GLYPHS` and
/// `GLYPHS LIGATURES` are words; anything else is part of the path.
pub fn cut_words(item: &str) -> (&str, Option<bool>) {
    let t = item.trim_end();
    if let Some(r) = t.strip_suffix("GLYPHS LIGATURES").filter(|r| r.ends_with(char::is_whitespace)) {
        return (r.trim_end(), Some(true));
    }
    if let Some(r) = t.strip_suffix("GLYPHS").filter(|r| r.ends_with(char::is_whitespace)) {
        return (r.trim_end(), Some(false));
    }
    if t.ends_with("LIGATURES") && t[..t.len() - 9].ends_with(char::is_whitespace) {
        stop(&format!("fonts: \"{item}\": LIGATURES goes after GLYPHS (\"<file> GLYPHS LIGATURES\")"));
    }
    (t, None)
}

/// `fonts`: each "<file>", "<file>=<family>" or a folder of them, packed under fonts/ by its
/// file name; `GLYPHS` (or `GLYPHS LIGATURES`) after it marks a font to cut (DIL's FONTS).
/// `more`: the build script's own (`Options::fonts`).
pub fn fonts(meta: &rdil_json::Value, more: &[String]) -> Vec<Font> {
    let mut out: Vec<Font> = Vec::new();
    for item in meta.get("fonts").elements().iter().map(|v| v.to_str("")).chain(more.iter().map(String::as_str)) {
        let item = in_rdil(item);
        let (item, cut) = cut_words(&item);
        // The family is after the last '=' and holds no slash, so a folder with '=' in it
        // stays whole.
        let (path, family) = match item.rsplit_once('=') {
            Some((p, f)) if !f.is_empty() && !f.contains(['/', '\\']) => (p, f),
            _ => (item, ""),
        };
        println!("cargo:rerun-if-changed={path}");
        let p = Path::new(path);
        let files: Vec<std::path::PathBuf> = if p.is_dir() {
            let mut v = Vec::new();
            collect_fonts(p, &mut v);
            v.sort();
            if v.is_empty() {
                stop(&format!("fonts: {path} has no .ttf, .otf or .ttc in it"));
            }
            v
        } else if p.is_file() {
            vec![p.to_path_buf()]
        } else {
            stop(&format!("fonts: {path} does not exist"))
        };
        for f in files {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let file = absolute(&f);
            let asset = format!("fonts/{name}");
            match out.iter().find(|o| o.asset == asset) {
                Some(o) if o.file != file => stop(&format!("fonts: {file} and {} would both be packed as {asset}", o.file)),
                Some(_) => {}
                None => out.push(Font { asset, file, family: family.to_string(), cut }),
            }
        }
    }
    out
}

/// A path with `${RDIL_DIR}` in it: rdil's own tree, wherever the app is.
fn in_rdil(path: &str) -> String {
    path.replace("${RDIL_DIR}", &crate::build::rdil_dir().to_string_lossy().replace('\\', "/"))
}

fn collect_fonts(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_fonts(&p, out);
        } else if p.extension().is_some_and(|x| ["ttf", "otf", "ttc"].contains(&x.to_string_lossy().to_lowercase().as_str())) {
            out.push(p);
        }
    }
}

/// A path on this machine, whole, with forward slashes.
pub fn absolute(p: &Path) -> String {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('\\', "/")
}

/// `dil_assets.txt` and the fonts' table for `dil_app.rs`. Two files that want one place in
/// the app stop the build.
pub fn write_list(out: &Path, pictures: &[(String, String)], fonts: &[Font]) {
    let mut list: Vec<(String, String)> = Vec::new();
    for (path, file) in pictures.iter().cloned().chain(fonts.iter().map(|f| (f.asset.clone(), f.file.clone()))) {
        let file = absolute(Path::new(&file));
        match list.iter().find(|l| l.0 == path) {
            Some(l) if l.1 != file => stop(&format!("two files both want assets/{path}: {} and {file}", l.1)),
            Some(_) => {}
            None => list.push((path, file)),
        }
    }
    // OCR on Android (D92 stage 4): Tesseract's models into the APK's assets, which rdil-ocr
    // copies out at first use (on a desktop they go beside the program instead)
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_OCR");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") && std::env::var_os("CARGO_FEATURE_OCR").is_some() {
        let td = std::env::var_os("RDIL_TESSERACT_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../third_party/tesseract")).join("tessdata");
        for e in std::fs::read_dir(&td).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "traineddata") {
                list.push((format!("tessdata/{}", e.file_name().to_string_lossy()), absolute(&e.path())));
            }
        }
    }
    list.sort();
    let text: String = list.iter().map(|(p, f)| format!("{p}\t{f}\n")).collect();
    crate::build::write_or_stop(&out.join("dil_assets.txt"), &text);
}

/// The list as one file (DIL's dil_pack.cpp): "DILP", u32 version 1, u32 count; per entry u16
/// path length, the path, u32 offset, u32 size; then the files, each 16-byte aligned and
/// stored as it is: a font must stay readable in place, and pictures are compressed already.
/// None when there is nothing to pack.
pub fn pak(out: &Path) -> Option<Vec<u8>> {
    let text = std::fs::read_to_string(out.join("dil_assets.txt")).ok()?;
    let entries: Vec<(&str, Vec<u8>)> = text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(p, f)| {
            println!("cargo:rerun-if-changed={f}");
            (p, std::fs::read(f).unwrap_or_else(|_| stop(&format!("there is no file at {f} (asset {p})"))))
        })
        .collect();
    (!entries.is_empty()).then(|| pack(&entries))
}

fn pack(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let align = |n: usize| (n + 15) & !15;
    let index = 12 + entries.iter().map(|e| 2 + e.0.len() + 8).sum::<usize>();
    let mut at = align(index);
    let mut v = b"DILP".to_vec();
    v.extend(1u32.to_le_bytes());
    v.extend((entries.len() as u32).to_le_bytes());
    let mut offsets = Vec::new();
    for (p, b) in entries {
        let (Ok(len), Ok(off), Ok(size)) = (u16::try_from(p.len()), u32::try_from(at), u32::try_from(b.len())) else {
            stop(&format!("asset {p} does not fit the pak format (paths to 65535 bytes, 4 GB in all)"));
        };
        v.extend(len.to_le_bytes());
        v.extend(p.as_bytes());
        v.extend(off.to_le_bytes());
        v.extend(size.to_le_bytes());
        offsets.push(at);
        at = align(at + b.len());
    }
    for ((_, b), off) in entries.iter().zip(offsets) {
        v.resize(off, 0);
        v.extend(b);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_words_after_the_path() {
        assert_eq!(cut_words("ui/fa.otf"), ("ui/fa.otf", None));
        assert_eq!(cut_words("ui/fa.otf GLYPHS"), ("ui/fa.otf", Some(false)));
        assert_eq!(cut_words("ui/mi.ttf=icons  GLYPHS LIGATURES "), ("ui/mi.ttf=icons", Some(true)));
        assert_eq!(cut_words("ui/MYGLYPHS"), ("ui/MYGLYPHS", None));
    }

    #[test]
    fn a_pak_reads_back() {
        let v = pack(&[("a.png", vec![1, 2, 3]), ("fonts/b.ttf", vec![9; 20])]);
        assert_eq!(&v[..12], b"DILP\x01\0\0\0\x02\0\0\0");
        let off = u32::from_le_bytes(v[12 + 2 + 5..12 + 2 + 5 + 4].try_into().unwrap()) as usize;
        assert_eq!((off % 16, &v[off..off + 3]), (0, &[1u8, 2, 3][..]));
        assert_eq!(v.len(), off + 16 + 20);
    }
}
