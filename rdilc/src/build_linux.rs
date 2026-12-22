//! An app's Linux identity for its build script (DIL's dil/cmake/dil_linux.cmake):
//! LinuxManifest.json (over Manifest.json) read and checked, and from it
//!
//! - `$OUT_DIR/dil_host_app.rs`: `DIL_LINUX_APP` (the host's `AppInfo`, DIL's generated
//!   dil_linux_app.h) and `dil_start(main)`;
//! - `<profile>/<package>.linux/`: what ships beside the program -- `dil.assets`,
//!   `<id>.desktop`, `<id>.png` and the hicolor icons. The packaging copies this folder
//!   and puts the binary in it; a development run reads its assets from there.
//!
//! ```ignore
//! // build.rs
//! fn main() {
//!     rdilc::build::app(&["blank.dil"], &rdilc::build::Options::default());
//!     rdilc::build::linux_app();
//! }
//! ```

use crate::build_windows::{box_scale, square_icon, version_code_of};
use std::path::{Path, PathBuf};

/// What the manifest said, checked.
#[derive(Clone, Debug)]
pub struct LinuxManifest {
    pub name: String,
    /// reverse-DNS: the app_id, the .desktop file's name and the D-Bus name
    pub id: String,
    pub desktop_id: String,
    pub description: String,
    pub comment: String,
    pub keywords: Vec<String>,
    pub icon: String,
    pub categories: String,
    pub single_instance: bool,
    pub min: (i32, i32),
    pub default: (i32, i32),
    pub mimes: Vec<String>,
    pub version: String,
    pub version_code: i32,
}

const KEYS: &[&str] = &["name", "id", "description", "icon", "categories", "mime_types", "single_instance", "min_size", "default_size", "file_associations", "comment", "keywords", "desktop_id", "version", "version_code", "platforms"];

fn read_json(p: &Path) -> Option<rdil_json::Value> {
    let text = std::fs::read_to_string(p).ok()?;
    match rdil_json::parse(&text) {
        Ok(v) => Some(v),
        Err(e) => stop(&format!("{}: {}", p.display(), e.summary())),
    }
}

fn stop(why: &str) -> ! {
    eprintln!("rdilc: {why}");
    std::process::exit(1);
}

fn is_reverse_dns(id: &str) -> bool {
    let part = |p: &str| p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    id.contains('.') && id.split('.').all(part)
}

/// Manifest.json with LinuxManifest.json's keys over it, from `dir`; neither is DIL's
/// defaults under org.dil.<folder>. Stops the build with what is wrong.
pub fn read_manifest(dir: &Path, project: &str, version_name: &str, variant: Option<&str>) -> LinuxManifest {
    // a variant with no LinuxManifest.<variant>.json of its own takes the plain one, its
    // identity suffixed (DIL's dil_variants.cmake)
    let (own_leaf, suffix) = crate::build::variant_manifest(dir, "LinuxManifest", variant);
    let common = read_json(&dir.join("Manifest.json"));
    let own = read_json(&dir.join(&own_leaf));
    let leaf = if own.is_some() { own_leaf.as_str() } else { "Manifest.json" };
    let mut json = common.unwrap_or_else(rdil_json::object);
    if let Some(own) = own {
        for (k, v) in own.members() {
            if !KEYS.contains(&k.as_str()) {
                stop(&format!("{leaf}: unknown key \"{k}\" (one of: {})", KEYS.join(", ")));
            }
            json.set(k, v.clone());
        }
    }
    let s = |k: &str, def: &str| -> String {
        let v = json.get(k).to_str("");
        if v.is_empty() { def.to_string() } else { v.to_string() }
    };
    let dir_id: String = dir.file_name().map(|n| n.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()).unwrap_or_default();
    let mut name = s("name", project);
    let mut id = s("id", &format!("org.dil.{dir_id}"));
    let seg = variant.filter(|_| suffix).map(crate::build::variant_segment);
    if let (Some(v), Some(seg)) = (variant, &seg) {
        name = format!("{name} ({v})");
        id = format!("{id}.{seg}");
    }
    if !is_reverse_dns(&id) {
        stop(&format!("{leaf}: id \"{id}\" must be reverse-DNS (org.example.App): it is the Wayland app_id, the .desktop file's name and the D-Bus name"));
    }
    let mut desktop_id = s("desktop_id", &id);
    if let Some(seg) = &seg
        && desktop_id != id
    {
        desktop_id = format!("{desktop_id}.{seg}");
    }
    if !desktop_id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        stop(&format!("{leaf}: desktop_id \"{desktop_id}\" is the .desktop file's name without \".desktop\" (letters, digits, '.', '_' and '-')"));
    }
    let pair = |k: &str, def: (i32, i32)| -> (i32, i32) {
        let v = json.get(k);
        if v.is_null() {
            return def;
        }
        if v.size() != 2 {
            stop(&format!("{leaf}: {k} is [width, height] in dp"));
        }
        (v.at(0).to_int(0) as i32, v.at(1).to_int(0) as i32)
    };
    let min = pair("min_size", (320, 400));
    let default = pair("default_size", (1024, 720));
    if [min.0, min.1, default.0, default.1].iter().any(|&v| v < 100) {
        stop(&format!("{leaf}: sizes are whole numbers of dp, 100 or more"));
    }
    if default.0 < min.0 || default.1 < min.1 {
        stop(&format!("{leaf}: default_size is smaller than min_size"));
    }
    let mut mimes: Vec<String> = json.get("mime_types").elements().iter().map(|m| m.to_str("").to_string()).filter(|m| !m.is_empty()).collect();
    for (i, a) in json.get("file_associations").elements().iter().enumerate() {
        let ext = a.get("extension").to_str("");
        if !(ext.len() > 1 && ext.starts_with('.') && ext[1..].chars().all(|c| c.is_ascii_alphanumeric())) {
            stop(&format!("{leaf}: file_associations[{i}] needs an \"extension\" like \".epub\""));
        }
        let mime = a.get("mime").to_str("");
        if !mime.is_empty() {
            mimes.push(mime.to_string());
        }
    }
    let mut seen = std::collections::HashSet::new();
    mimes.retain(|m| seen.insert(m.clone()));
    let version = s("version", if version_name.is_empty() { "1.0" } else { version_name });
    let version_code = match json.get("version_code") {
        v if !v.is_null() => v.to_int(0) as i32,
        _ => version_code_of(&version).unwrap_or_else(|| stop(&format!("version '{version}' is not major.minor[.patch]; give the code explicitly (the manifest's version_code)"))),
    };
    let single = json.get("single_instance");
    let single_instance = match single.type_name() {
        "string" => matches!(single.to_str(""), "ON" | "true" | "TRUE"),
        _ => single.to_bool(false),
    };
    let description = s("description", &name);
    let mut categories = s("categories", "Utility;");
    if !categories.ends_with(';') {
        categories.push(';');
    }
    let keywords = json.get("keywords").elements().iter().map(|k| k.to_str("").to_string()).filter(|k| !k.is_empty()).collect();
    LinuxManifest { comment: s("comment", &description), keywords, icon: s("icon", ""), single_instance, name, id, desktop_id, description, categories, min, default, mimes, version, version_code }
}

/// A value on one line of a .desktop file.
fn value(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

/// `<id>.desktop`: what a launcher reads. Exec names the binary; the AppImage's AppRun
/// and `--install-desktop` rewrite it to the path it lives at.
pub fn desktop_entry(m: &LinuxManifest) -> String {
    let exec = if m.mimes.is_empty() { m.id.clone() } else { format!("{} %F", m.id) };
    let mut d = format!(
        "[Desktop Entry]\nType=Application\nVersion=1.5\nName={}\nComment={}\nExec={exec}\nIcon={id}\nTerminal=false\nStartupNotify=true\nCategories={}\nStartupWMClass={id}\n",
        value(&m.name),
        value(&m.comment),
        value(&m.categories),
        id = m.id
    );
    if !m.keywords.is_empty() {
        d.push_str(&format!("Keywords={};\n", value(&m.keywords.join(";"))));
    }
    if !m.mimes.is_empty() {
        d.push_str(&format!("MimeType={};\n", value(&m.mimes.join(";"))));
    }
    d.push_str(&format!("X-AppImage-Version={}\n", value(&m.version)));
    d
}

/// The Rust the host reads: `DIL_LINUX_APP` and `dil_start`.
pub fn app_rs(m: &LinuxManifest) -> String {
    let mimes: Vec<String> = m.mimes.iter().map(|t| format!("{t:?}")).collect();
    format!(
        "// Generated by rdilc::build::linux_app() from the app's manifest. Do not edit.\n\n/// The app's identity (DIL's dil_linux_app.h).\npub static DIL_LINUX_APP: rdil::host::AppInfo = rdil::host::AppInfo {{\n    name: {name:?},\n    id: {id:?},\n    desktop_id: {desktop_id:?},\n    version: {version:?},\n    version_code: {code},\n    single_instance: {single},\n    min_w: {minw},\n    min_h: {minh},\n    default_w: {defw},\n    default_h: {defh},\n    categories: {categories:?},\n    mime_types: &[{mimes}],\n}};\n\n/// The app's start (DIL's main -> dil_main): the platform up, the modules' start-up code\n/// run (D60), then `main`.\npub fn dil_start(main: impl FnOnce(&mut rdil::host::Application) -> i32) -> std::process::ExitCode {{\n    rdil::host::start(&DIL_LINUX_APP, dil_init_modules, main)\n}}\n",
        name = m.name,
        id = m.id,
        desktop_id = m.desktop_id,
        version = m.version,
        code = m.version_code,
        single = m.single_instance,
        minw = m.min.0,
        minh = m.min.1,
        defw = m.default.0,
        defh = m.default.1,
        categories = m.categories,
        mimes = mimes.join(", "),
    )
}

const ICON_SIZES: [i32; 12] = [16, 22, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512];

/// The icon set: `<out>/<id>.png` (the source as it is) and the hicolor sizes up to the
/// source's own (never scaled up), box-filtered from it.
fn icons(out: &Path, id: &str, png: &[u8]) -> Result<(), String> {
    let (sq, side) = square_icon(png)?;
    write(&out.join(format!("{id}.png")), png);
    for n in ICON_SIZES.into_iter().filter(|&n| n <= side) {
        let dir = out.join(format!("icons/hicolor/{n}x{n}/apps"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let at = dir.join(format!("{id}.png"));
        // encoding is the slow part: only when the source is newer
        if !at.is_file() || std::fs::read(out.join(".icon-source")).ok().as_deref() != Some(png) {
            write(&at, &rdil_image::encode::encode_png(&box_scale(&sq, side, n), n, n, 9));
        }
    }
    write(&out.join(".icon-source"), png);
    Ok(())
}

fn write(p: &Path, bytes: &[u8]) {
    if std::fs::read(p).ok().as_deref() == Some(bytes) {
        return;
    }
    if let Err(e) = std::fs::write(p, bytes) {
        stop(&format!("cannot write {}: {e}", p.display()));
    }
}

/// For build.rs, after [`crate::build::app`]: the app's Linux identity, from the crate's
/// own directory. Does nothing when the target is not desktop Linux.
pub fn linux_app() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    // what ships beside the binary (libpdfium.so) is found there, as DIL's RUNPATH $ORIGIN:
    // a library crate's link-arg reaches only that crate's own targets, so the app says it
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let project = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    let variant = crate::build::variant();
    let (own_leaf, _) = crate::build::variant_manifest(&dir, "LinuxManifest", variant.as_deref());
    for f in ["Manifest.json", "LinuxManifest.json", own_leaf.as_str()] {
        super::build::watch_optional(&dir, f);
    }
    let meta = crate::build_assets::app_metadata();
    let m = read_manifest(&dir, &project, meta.get("version_name").to_str(""), variant.as_deref());
    write(&out.join("dil_host_app.rs"), app_rs(&m).as_bytes());

    // OUT_DIR is <profile>/build/<package>.../out, how deep depending on cargo's layout
    let Some(profile) = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(Path::parent) else { stop("OUT_DIR is not under a target folder") };
    let stage = profile.join(format!("{project}.linux"));
    if let Err(e) = std::fs::create_dir_all(&stage) {
        stop(&format!("cannot make {}: {e}", stage.display()));
    }
    // one entry: an id the manifest had before would leave a second, and the packaging
    // reads the app's id from it
    let entry = stage.join(format!("{}.desktop", m.id));
    for old in std::fs::read_dir(&stage).into_iter().flatten().flatten().map(|e| e.path()) {
        if old.extension().is_some_and(|e| e == "desktop") && old != entry {
            let _ = std::fs::remove_file(old);
        }
    }
    write(&entry, desktop_entry(&m).as_bytes());
    // the manifest's icon, else the Android launcher icon the app already has, else rdil's
    let launcher = dir.join("res/mipmap-xxxhdpi/ic_launcher.png");
    let src = if !m.icon.is_empty() {
        Some(dir.join(&m.icon))
    } else if launcher.is_file() {
        Some(launcher)
    } else {
        None
    };
    let png = match &src {
        Some(src) => {
            println!("cargo:rerun-if-changed={}", src.display());
            std::fs::read(src).unwrap_or_else(|_| stop(&format!("LinuxManifest.json: icon {} does not exist", m.icon)))
        }
        None => include_bytes!("../assets/default-icon.png").to_vec(),
    };
    if let Err(e) = icons(&stage, &m.id, &png) {
        stop(&format!("icon: {e}"));
    }
    // the pictures and fonts the app packs (build_assets.rs): beside the program
    let pak = stage.join("dil.assets");
    match crate::build_assets::pak(&out) {
        Some(bytes) => write(&pak, &bytes),
        None => {
            let _ = std::fs::remove_file(&pak);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(is_reverse_dns("org.dil.sample_1"));
        assert!(!is_reverse_dns("blank"));
        assert!(!is_reverse_dns("org.1x"));
        assert!(!is_reverse_dns("org..x"));
    }
}
