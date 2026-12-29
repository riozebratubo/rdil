//! An app's Mac identity for its build script (DIL's dil/cmake/dil_macos.cmake):
//! MacManifest.json (over Manifest.json) read and checked, and from it
//!
//! - `$OUT_DIR/dil_host_app.rs`: `DIL_MACOS_APP` (the host's `AppInfo`, DIL's generated
//!   dil_macos_app.h) and `dil_start(main)`;
//! - `<profile>/<package>.macos/`: what the bundle is made of -- `Info.plist`,
//!   `AppIcon.icns`, `dil.assets`. `build.sh --platform macos` puts the binary beside them
//!   in `<App>.app`; a development run reads its assets from there.
//!
//! ```ignore
//! // build.rs
//! fn main() {
//!     rdilc::build::app(&["blank.dil"], &rdilc::build::Options::default());
//!     rdilc::build::macos_app();
//! }
//! ```

use crate::build_windows::{box_scale, square_icon, version_code_of};
use std::path::{Path, PathBuf};

/// One document type the app opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocType {
    /// with its dot: ".epub"
    pub extension: String,
    pub name: String,
    pub mime: String,
    pub uti: String,
    /// Viewer, Editor or None
    pub role: String,
}

/// What the manifest said, checked.
#[derive(Clone, Debug, Default)]
pub struct MacManifest {
    pub name: String,
    /// the CFBundleIdentifier, the Keychain service and the data folder's name
    pub bundle_id: String,
    pub description: String,
    pub icon: String,
    pub category: String,
    pub copyright: String,
    pub transparent_titlebar: bool,
    pub allow_http: bool,
    /// no Dock icon and no menu bar of its own (LSUIElement)
    pub agent: bool,
    /// (camera | microphone | bluetooth | apple_events, the sentence)
    pub usage: Vec<(String, String)>,
    pub docs: Vec<DocType>,
    /// points
    pub min: (i32, i32),
    pub default: (i32, i32),
    pub version: String,
    pub version_code: i32,
}

const KEYS: &[&str] = &["name", "id", "bundle_id", "description", "icon", "category", "copyright", "min_size", "default_size", "file_associations", "usage", "titlebar", "allow_http", "single_instance", "agent", "version", "version_code", "platforms"];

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

fn is_bundle_id(id: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    id.contains('.') && id.split('.').all(part)
}

fn flag(v: &rdil_json::Value) -> bool {
    match v.type_name() {
        "string" => matches!(v.to_str(""), "ON" | "true" | "TRUE"),
        _ => v.to_bool(false),
    }
}

/// Manifest.json with MacManifest.json's keys over it, from `dir`. Stops the build with
/// what is wrong (DIL's _dil_read_macos_manifest, message for message).
pub fn read_manifest(dir: &Path, project: &str, version_name: &str, variant: Option<&str>) -> MacManifest {
    // a variant with no MacManifest.<variant>.json of its own takes the plain one, its
    // identity suffixed (DIL's dil_variants.cmake)
    let (own_leaf, suffix) = crate::build::variant_manifest(dir, "MacManifest", variant);
    let common = read_json(&dir.join("Manifest.json"));
    let own = read_json(&dir.join(&own_leaf));
    let leaf = if own.is_some() { own_leaf.as_str() } else { "Manifest.json" };
    if common.is_none() && own.is_none() {
        stop(&format!("no Manifest.json or MacManifest.json in {}: a Mac build requires one (tools/linux/make-manifests.py --mac writes it from the LinuxManifest.json)", dir.display()));
    }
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
    let id = s("id", &format!("org.dil.{dir_id}"));
    let mut bundle_id = s("bundle_id", &id);
    // (DIL suffixes the id too; only the bundle id is read after this)
    if let (true, Some(v)) = (suffix, variant) {
        name = format!("{name} ({v})");
        bundle_id = format!("{bundle_id}.{}", crate::build::variant_label(v));
    }
    if !is_bundle_id(&bundle_id) {
        stop(&format!("{leaf}: bundle_id \"{bundle_id}\" must be reverse-DNS of letters, digits and hyphens (org.example.App): it is the CFBundleIdentifier, the Keychain service and the data folder"));
    }
    let category = s("category", "public.app-category.utilities");
    let cat_ok = category.strip_prefix("public.app-category.").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase() || c == '-'));
    if !cat_ok {
        stop(&format!("{leaf}: category \"{category}\" is an LSApplicationCategoryType (public.app-category.productivity, ...)"));
    }
    let titlebar = s("titlebar", "standard");
    if titlebar != "standard" && titlebar != "transparent" {
        stop(&format!("{leaf}: titlebar is \"standard\" or \"transparent\""));
    }
    let pair = |k: &str, def: (i32, i32)| -> (i32, i32) {
        let v = json.get(k);
        if v.is_null() {
            return def;
        }
        if v.size() != 2 {
            stop(&format!("{leaf}: {k} is [width, height] in points"));
        }
        (v.at(0).to_int(0) as i32, v.at(1).to_int(0) as i32)
    };
    let min = pair("min_size", (320, 400));
    let default = pair("default_size", (1024, 720));
    if [min.0, min.1, default.0, default.1].iter().any(|&v| v < 100) {
        stop(&format!("{leaf}: sizes are whole numbers of points, 100 or more"));
    }
    if default.0 < min.0 || default.1 < min.1 {
        stop(&format!("{leaf}: default_size is smaller than min_size"));
    }
    let mut usage = Vec::new();
    let u = json.get("usage");
    if !u.is_null() {
        if u.type_name() != "object" {
            stop(&format!("{leaf}: usage is {{ \"camera\": \"why\", \"microphone\": ..., \"bluetooth\": ..., \"apple_events\": ... }}"));
        }
        for (k, v) in u.members() {
            if !matches!(k.as_str(), "camera" | "microphone" | "bluetooth" | "apple_events") {
                stop(&format!("{leaf}: usage.{k}: the usages are camera, microphone, bluetooth and apple_events"));
            }
            let t = v.to_str("");
            if t.is_empty() {
                stop(&format!("{leaf}: usage.{k} needs the sentence the permission prompt shows"));
            }
            usage.push((k.clone(), t.to_string()));
        }
    }
    let mut docs = Vec::new();
    for (i, a) in json.get("file_associations").elements().iter().enumerate() {
        let ext = a.get("extension").to_str("").to_string();
        if !(ext.len() > 1 && ext.starts_with('.') && ext[1..].chars().all(|c| c.is_ascii_alphanumeric())) {
            stop(&format!("{leaf}: file_associations[{i}] needs an \"extension\" like \".epub\""));
        }
        let name = a.get("name").to_str("");
        let role = a.get("role").to_str("Viewer");
        if !matches!(role, "Viewer" | "Editor" | "None") {
            stop(&format!("{leaf}: file_associations[{i}].role is Viewer, Editor or None"));
        }
        docs.push(DocType { name: if name.is_empty() { format!("{ext} file") } else { name.to_string() }, extension: ext, mime: a.get("mime").to_str("").to_string(), uti: a.get("uti").to_str("").to_string(), role: role.to_string() });
    }
    let version = s("version", if version_name.is_empty() { "1.0" } else { version_name });
    let version_code = match json.get("version_code") {
        v if !v.is_null() => v.to_int(0) as i32,
        _ => version_code_of(&version).unwrap_or_else(|| stop(&format!("version '{version}' is not major.minor[.patch]; give the code explicitly (the manifest's version_code)"))),
    };
    MacManifest {
        description: s("description", &name),
        icon: s("icon", ""),
        copyright: s("copyright", ""),
        transparent_titlebar: titlebar == "transparent",
        allow_http: flag(json.get("allow_http")),
        agent: flag(json.get("agent")),
        name,
        bundle_id,
        category,
        usage,
        docs,
        min,
        default,
        version,
        version_code,
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The Info.plist, from the manifest and the version.
pub fn info_plist(m: &MacManifest, exe: &str) -> String {
    info_plist_with(m, exe, &[])
}

/// The Info.plist, with LINKS' custom schemes as CFBundleURLTypes (DIL's
/// dil_inbound_apple_url_types).
pub fn info_plist_with(m: &MacManifest, exe: &str, schemes: &[String]) -> String {
    let mut p = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n");
    let mut kv = |k: &str, v: &str| p.push_str(&format!("\t<key>{k}</key>\n\t<string>{v}</string>\n"));
    let name = xml(&m.name);
    kv("CFBundleDevelopmentRegion", "en");
    kv("CFBundleExecutable", exe);
    kv("CFBundleIdentifier", &m.bundle_id);
    kv("CFBundleInfoDictionaryVersion", "6.0");
    kv("CFBundleName", &name);
    kv("CFBundleDisplayName", &name);
    kv("CFBundlePackageType", "APPL");
    kv("CFBundleShortVersionString", &m.version);
    kv("CFBundleVersion", &m.version_code.to_string());
    kv("CFBundleIconFile", "AppIcon");
    kv("LSApplicationCategoryType", &m.category);
    kv("LSMinimumSystemVersion", "12.0");
    kv("NSHumanReadableCopyright", &xml(&m.copyright));
    kv("NSPrincipalClass", "NSApplication");
    kv("CFBundleGetInfoString", &xml(&m.description));
    for (k, t) in &m.usage {
        let key = match k.as_str() {
            "camera" => "NSCameraUsageDescription",
            "microphone" => "NSMicrophoneUsageDescription",
            "bluetooth" => "NSBluetoothAlwaysUsageDescription",
            _ => "NSAppleEventsUsageDescription",
        };
        kv(key, &xml(t));
    }
    p.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n\t<key>NSSupportsAutomaticGraphicsSwitching</key>\n\t<true/>\n");
    if m.agent {
        p.push_str("\t<key>LSUIElement</key>\n\t<true/>\n");
    }
    if m.allow_http {
        p.push_str("\t<key>NSAppTransportSecurity</key>\n\t<dict>\n\t\t<key>NSAllowsArbitraryLoads</key>\n\t\t<true/>\n\t</dict>\n");
    }
    if !m.docs.is_empty() {
        p.push_str("\t<key>CFBundleDocumentTypes</key>\n\t<array>\n");
        let mut exports = String::new();
        for d in &m.docs {
            let bare = &d.extension[1..];
            let aname = xml(&d.name);
            p.push_str(&format!("\t\t<dict>\n\t\t\t<key>CFBundleTypeName</key>\n\t\t\t<string>{aname}</string>\n\t\t\t<key>CFBundleTypeRole</key>\n\t\t\t<string>{}</string>\n\t\t\t<key>LSHandlerRank</key>\n\t\t\t<string>Alternate</string>\n\t\t\t<key>CFBundleTypeExtensions</key>\n\t\t\t<array><string>{bare}</string></array>\n", d.role));
            if !d.mime.is_empty() {
                p.push_str(&format!("\t\t\t<key>CFBundleTypeMIMETypes</key>\n\t\t\t<array><string>{}</string></array>\n", d.mime));
            }
            if !d.uti.is_empty() {
                p.push_str(&format!("\t\t\t<key>LSItemContentTypes</key>\n\t\t\t<array><string>{}</string></array>\n", d.uti));
                exports.push_str(&format!("\t\t<dict>\n\t\t\t<key>UTTypeIdentifier</key>\n\t\t\t<string>{}</string>\n\t\t\t<key>UTTypeDescription</key>\n\t\t\t<string>{aname}</string>\n\t\t\t<key>UTTypeConformsTo</key>\n\t\t\t<array><string>public.data</string></array>\n\t\t\t<key>UTTypeTagSpecification</key>\n\t\t\t<dict>\n\t\t\t\t<key>public.filename-extension</key>\n\t\t\t\t<array><string>{bare}</string></array>\n", d.uti));
                if !d.mime.is_empty() {
                    exports.push_str(&format!("\t\t\t\t<key>public.mime-type</key>\n\t\t\t\t<array><string>{}</string></array>\n", d.mime));
                }
                exports.push_str("\t\t\t</dict>\n\t\t</dict>\n");
            }
            p.push_str("\t\t</dict>\n");
        }
        p.push_str("\t</array>\n");
        if !exports.is_empty() {
            p.push_str(&format!("\t<key>UTImportedTypeDeclarations</key>\n\t<array>\n{exports}\t</array>\n"));
        }
    }
    if !schemes.is_empty() {
        p.push_str(&format!("\t<key>CFBundleURLTypes</key>\n\t<array>\n\t\t<dict>\n\t\t\t<key>CFBundleURLName</key>\n\t\t\t<string>{}</string>\n\t\t\t<key>CFBundleURLSchemes</key>\n\t\t\t<array>\n", m.bundle_id));
        for s in schemes {
            p.push_str(&format!("\t\t\t\t<string>{}</string>\n", xml(s)));
        }
        p.push_str("\t\t\t</array>\n\t\t</dict>\n\t</array>\n");
    }
    p.push_str("</dict>\n</plist>\n");
    p
}

/// The Rust the host reads: `DIL_MACOS_APP` and `dil_start`.
pub fn app_rs(m: &MacManifest) -> String {
    format!(
        "// Generated by rdilc::build::macos_app() from the app's manifest. Do not edit.\n\n/// The app's identity (DIL's dil_macos_app.h).\npub static DIL_MACOS_APP: rdil::host::AppInfo = rdil::host::AppInfo {{\n    name: {name:?},\n    id: {id:?},\n    version: {version:?},\n    version_code: {code},\n    min_w: {minw},\n    min_h: {minh},\n    default_w: {defw},\n    default_h: {defh},\n    transparent_titlebar: {tt},\n    agent: {agent},\n}};\n\n/// The app's start (DIL's main -> dil_main): the platform up, the modules' start-up code\n/// run (D60), then `main`.\npub fn dil_start(main: impl FnOnce(&mut rdil::host::Application) -> i32) -> std::process::ExitCode {{\n    rdil::host::start(&DIL_MACOS_APP, dil_init_modules, main)\n}}\n",
        name = m.name,
        id = m.bundle_id,
        version = m.version,
        code = m.version_code,
        minw = m.min.0,
        minh = m.min.1,
        defw = m.default.0,
        defh = m.default.1,
        tt = m.transparent_titlebar,
        agent = m.agent,
    )
}

/// One channel of an RGBA picture, packed the icns way: a byte below 128 is that many + 1
/// literal bytes, one from 128 up is the next byte repeated (it - 125) times, 3 to 130.
fn icns_rle(out: &mut Vec<u8>, rgba: &[u8], channel: usize) {
    let v: Vec<u8> = rgba.chunks_exact(4).map(|p| p[channel]).collect();
    let n = v.len();
    let mut i = 0;
    while i < n {
        let mut run = 1;
        while i + run < n && run < 130 && v[i + run] == v[i] {
            run += 1;
        }
        if run >= 3 {
            out.push((run + 125) as u8);
            out.push(v[i]);
            i += run;
            continue;
        }
        // Literals, up to 128 of them, until a run of three starts.
        let from = i;
        while i < n && i - from < 128 && !(i + 2 < n && v[i] == v[i + 1] && v[i] == v[i + 2]) {
            i += 1;
        }
        out.push((i - from - 1) as u8);
        out.extend_from_slice(&v[from..i]);
    }
}

fn icns_argb(rgba: &[u8]) -> Vec<u8> {
    let mut out = b"ARGB".to_vec();
    for channel in [3, 0, 1, 2] {
        icns_rle(&mut out, rgba, channel);
    }
    out
}

/// The Mac's icon: an .icns at the sizes Finder and the Dock ask for, 16 to 1024 px with
/// the Retina types, each box-filtered from the source and none larger than it, but the
/// small sizes every icon needs (DIL's png_to_icns_main). Every entry is a PNG but the 16
/// and 32 px ones: those are ic04 and ic05, "ARGB" then the four channels run-length
/// packed, as iconutil writes them. A PNG there (under icp4, icp5) is read by macOS as raw
/// pixels and drawn as noise in every list and title bar.
pub fn icns(png: &[u8]) -> Result<Vec<u8>, String> {
    let (sq, side) = square_icon(png)?;
    let square = rdil_image::png::decode_png(png).is_ok_and(|d| d.width == d.height && d.width == side);
    const KINDS: [(&[u8; 4], i32, bool); 10] = [(b"ic04", 16, true), (b"ic05", 32, true), (b"ic07", 128, false), (b"ic08", 256, false), (b"ic09", 512, false), (b"ic10", 1024, false), (b"ic11", 32, false), (b"ic12", 64, false), (b"ic13", 256, false), (b"ic14", 512, false)];
    let mut out = b"icns\0\0\0\0".to_vec();
    for (ty, px, argb) in KINDS {
        if px > side && px > 128 {
            continue;
        }
        let enc = if argb {
            icns_argb(&box_scale(&sq, side, px))
        } else if px == side && square {
            png.to_vec()
        } else {
            rdil_image::encode::encode_png(&box_scale(&sq, side, px), px, px, 9)
        };
        out.extend_from_slice(ty);
        out.extend_from_slice(&(enc.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(&enc);
    }
    let total = out.len() as u32;
    out[4..8].copy_from_slice(&total.to_be_bytes());
    Ok(out)
}

fn write(p: &Path, bytes: &[u8]) {
    if std::fs::read(p).ok().as_deref() == Some(bytes) {
        return;
    }
    if let Err(e) = std::fs::write(p, bytes) {
        stop(&format!("cannot write {}: {e}", p.display()));
    }
}

/// For build.rs, after [`crate::build::app`]: the app's Mac identity, from the crate's own
/// directory. Does nothing when the target is not macOS.
pub fn macos_app() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let project = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    let variant = crate::build::variant();
    let (own_leaf, _) = crate::build::variant_manifest(&dir, "MacManifest", variant.as_deref());
    for f in ["Manifest.json", "MacManifest.json", own_leaf.as_str()] {
        super::build::watch_optional(&dir, f);
    }
    let meta = crate::build_assets::app_metadata();
    let m = read_manifest(&dir, &project, meta.get("version_name").to_str(""), variant.as_deref());
    write(&out.join("dil_host_app.rs"), app_rs(&m).as_bytes());
    // a library shipped beside the program (libpdfium.dylib, @rpath/...) is found there: a
    // library crate's rustc-link-arg never reaches the app, so every app says so (linux_app's
    // $ORIGIN)
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path");

    let Some(profile) = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(Path::parent) else { stop("OUT_DIR is not under a target folder") };
    let stage = profile.join(format!("{project}.macos"));
    if let Err(e) = std::fs::create_dir_all(&stage) {
        stop(&format!("cannot make {}: {e}", stage.display()));
    }
    // LINKS' schemes, which build::app() left in OUT_DIR
    let schemes: Vec<String> = std::fs::read_to_string(out.join("dil_link_schemes.txt")).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(str::to_string).collect();
    write(&stage.join("Info.plist"), info_plist_with(&m, &project, &schemes).as_bytes());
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
            std::fs::read(src).unwrap_or_else(|_| stop(&format!("MacManifest.json: icon {} does not exist", m.icon)))
        }
        None => include_bytes!("../assets/default-icon.png").to_vec(),
    };
    // encoding is the slow part: only when the source is newer
    let icon_at = stage.join("AppIcon.icns");
    if !icon_at.is_file() || std::fs::read(stage.join(".icon-source")).ok().as_deref() != Some(&png[..]) {
        match icns(&png) {
            Ok(b) => write(&icon_at, &b),
            Err(e) => stop(&format!("icon: {e}")),
        }
        write(&stage.join(".icon-source"), &png);
    }
    push_profile(&dir, &meta, &stage, &m.usage);
    let pak = stage.join("dil.assets");
    match crate::build_assets::pak(&out) {
        Some(bytes) => write(&pak, &bytes),
        None => {
            let _ = std::fs::remove_file(&pak);
        }
    }
}

/// The aps-environment a provisioning profile grants ("development", "production"): its
/// plist is in the clear inside the signed envelope.
pub fn aps_environment(profile: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(profile);
    let at = text.find("aps-environment</key>")?;
    let rest = &text[at..];
    let s = rest.find("<string>")? + "<string>".len();
    let e = rest[s..].find("</string>")?;
    Some(rest[s..s + e].trim().to_string()).filter(|v| !v.is_empty())
}

/// PUSH on the Mac (D92 stage 4): `push_config` names the app's provisioning profile, which
/// goes into the stage as embedded.provisionprofile, with an entitlements.plist holding the
/// aps-environment it grants (what build-macos.sh embeds and signs with), and what the
/// hardened runtime wants for each usage the app says it has. Each removed when there is no
/// need of it.
fn push_profile(dir: &Path, meta: &rdil_json::Value, stage: &Path, usage: &[(String, String)]) {
    let mut keys = String::new();
    for (k, _) in usage {
        let key = match k.as_str() {
            "camera" => "com.apple.security.device.camera",
            "microphone" => "com.apple.security.device.audio-input",
            "bluetooth" => "com.apple.security.device.bluetooth",
            // without it every Apple Event the app sends is refused
            _ => "com.apple.security.automation.apple-events",
        };
        keys.push_str(&format!("\t<key>{key}</key>\n\t<true/>\n"));
    }
    let plist = |keys: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n{keys}</dict>\n</plist>\n");
    let (prov, ent) = (stage.join("embedded.provisionprofile"), stage.join("entitlements.plist"));
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_PUSH");
    if std::env::var_os("CARGO_FEATURE_PUSH").is_none() {
        let _ = std::fs::remove_file(&prov);
        if keys.is_empty() {
            let _ = std::fs::remove_file(&ent);
        } else {
            write(&ent, plist(&keys).as_bytes());
        }
        return;
    }
    let cfg = meta.get("push_config").to_str("").to_string();
    if !cfg.ends_with(".provisionprofile") {
        stop("the push feature on the Mac needs the app's provisioning profile: [package.metadata.rdil] push_config = \"<name>.provisionprofile\" (from the Apple developer account, with Push Notifications on for the app's id)");
    }
    let path = dir.join(&cfg);
    println!("cargo:rerun-if-changed={}", path.display());
    let bytes = std::fs::read(&path).unwrap_or_else(|e| stop(&format!("{}: {e}", path.display())));
    let Some(env) = aps_environment(&bytes) else { stop(&format!("{} does not grant aps-environment (is Push Notifications on for the app's id, and the profile made again since?)", path.display())) };
    write(&prov, &bytes);
    keys.push_str(&format!("\t<key>com.apple.developer.aps-environment</key>\n\t<string>{env}</string>\n"));
    write(&ent, plist(&keys).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profiles_aps_environment() {
        let p = b"\x30\x80junk<plist><dict><key>Entitlements</key><dict><key>com.apple.developer.aps-environment</key>\n\t\t<string>development</string></dict></dict></plist>\x00\x00";
        assert_eq!(aps_environment(p).as_deref(), Some("development"));
        assert_eq!(aps_environment(b"<key>other</key><string>x</string>"), None);
    }

    #[test]
    fn link_schemes_are_url_types() {
        let m = MacManifest { bundle_id: "org.x.link".into(), ..MacManifest::default() };
        let p = info_plist_with(&m, "linkapp", &["myapp".into(), "other".into()]);
        assert!(p.contains("<key>CFBundleURLTypes</key>"));
        assert!(p.contains("\t\t\t\t<string>myapp</string>\n\t\t\t\t<string>other</string>\n"));
        assert!(!info_plist(&m, "linkapp").contains("CFBundleURLTypes"));
    }

    #[test]
    fn bundle_ids() {
        assert!(is_bundle_id("org.dil.blank"));
        assert!(is_bundle_id("org.dil.my-app"));
        assert!(!is_bundle_id("org.dil.my_app"));
        assert!(!is_bundle_id("blank"));
        assert!(!is_bundle_id("org..x"));
    }

    #[test]
    fn plist_escapes_and_documents() {
        let m = MacManifest {
            name: "A & B".into(),
            bundle_id: "org.x.ab".into(),
            description: "d".into(),
            icon: String::new(),
            category: "public.app-category.utilities".into(),
            copyright: "<c>".into(),
            transparent_titlebar: false,
            allow_http: true,
            agent: false,
            usage: vec![("camera".into(), "to scan".into())],
            docs: vec![DocType { extension: ".epub".into(), name: "EPUB".into(), mime: "application/epub+zip".into(), uti: "org.idpf.epub-container".into(), role: "Viewer".into() }],
            min: (320, 400),
            default: (800, 600),
            version: "1.2".into(),
            version_code: 10200,
        };
        let p = info_plist(&m, "ab");
        assert!(p.contains("<string>A &amp; B</string>"));
        assert!(p.contains("<string>&lt;c&gt;</string>"));
        assert!(p.contains("NSCameraUsageDescription"));
        assert!(p.contains("NSAllowsArbitraryLoads"));
        assert!(p.contains("<array><string>epub</string></array>"));
        assert!(p.contains("UTImportedTypeDeclarations"));
    }

    #[test]
    fn icns_has_its_sizes() {
        let png = include_bytes!("../assets/default-icon.png");
        let b = icns(png).expect("icon");
        assert_eq!(&b[..4], b"icns");
        assert_eq!(u32::from_be_bytes([b[4], b[5], b[6], b[7]]) as usize, b.len());
        // walk the entries
        let mut at = 8;
        let mut kinds = Vec::new();
        while at < b.len() {
            kinds.push(String::from_utf8_lossy(&b[at..at + 4]).into_owned());
            at += u32::from_be_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        }
        assert_eq!(at, b.len());
        assert!(kinds.iter().any(|k| k == "ic04") && kinds.iter().any(|k| k == "ic07"));
        // No PNG under the small types: macOS draws one there as noise.
        assert!(!kinds.iter().any(|k| k.starts_with("icp")));
        assert_eq!(&b[16..20], b"ARGB");
    }
}
