//! An app's Windows identity for its build script (DIL's dil/cmake/dil_windows.cmake):
//! WindowsManifest.json (over Manifest.json) read and checked, and from it
//!
//! - `$OUT_DIR/dil_host_app.rs`: `DIL_WIN_APP` (the host's `AppInfo`, DIL's generated
//!   dil_windows_app.h) and `dil_start(main)`, the app's start (DECISIONS D68);
//! - the application manifest (PerMonitorV2 DPI awareness, common controls 6, UTF-8 as
//!   the code page, Windows 10 declared, long paths, asInvoker or requireAdministrator);
//! - the icon (a PNG made an .ico as `dilc --png-to-ico` makes it) and the version
//!   resource, whose FileDescription is what Task Manager shows -- compiled by the Windows
//!   SDK's rc.exe into a .res the linker takes;
//! - the link arguments: the GUI subsystem with `main` as the entry, no manifest of the
//!   linker's own, and HYBRID_CRT (the app's `hybrid_crt` feature).
//!
//! ```ignore
//! // build.rs
//! fn main() {
//!     rdilc::build::app(&["blank.dil"], &rdilc::build::Options::default());
//!     rdilc::build::windows_app();
//! }
//! // main.rs
//! include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
//! include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));
//! fn main() -> std::process::ExitCode {
//!     dil_start(|app| app.run::<blank::Blank>())
//! }
//! ```

use std::path::{Path, PathBuf};

/// What the manifest said, checked.
#[derive(Clone, Debug)]
pub struct WindowsManifest {
    pub name: String,
    pub id: String,
    pub publisher: String,
    pub description: String,
    pub icon: String,
    pub single_instance: bool,
    pub elevated: bool,
    pub min: (i32, i32),
    pub default: (i32, i32),
    /// (extension, name, mime)
    pub associations: Vec<(String, String, String)>,
    pub version: String,
    pub version_code: i32,
}

const KEYS: &[&str] = &["name", "id", "publisher", "description", "icon", "single_instance", "elevated", "min_size", "default_size", "file_associations", "version", "version_code", "platforms", "rdil"];

fn read_json(p: &Path) -> Option<rdil_json::Value> {
    let text = std::fs::read_to_string(p).ok()?;
    match rdil_json::parse(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("{}: {}", p.display(), e.summary());
            std::process::exit(1);
        }
    }
}

fn truthy(v: &rdil_json::Value) -> bool {
    match v.type_name() {
        "string" => matches!(v.to_str(""), "ON" | "true" | "TRUE"),
        _ => v.to_bool(false),
    }
}

/// DIL's dil_version_code: major * 10000 + minor * 100 + patch.
pub(crate) fn version_code_of(name: &str) -> Option<i32> {
    let parts: Vec<&str> = name.split('.').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let n: Vec<i32> = parts.iter().map(|p| p.parse::<i32>().ok()).collect::<Option<_>>()?;
    let patch = n.get(2).copied().unwrap_or(0);
    if n[1] > 99 || patch > 99 {
        return None;
    }
    Some(n[0] * 10000 + n[1] * 100 + patch)
}

/// Manifest.json with WindowsManifest.json's keys over it, from `dir`. Stops the build
/// with DIL's words on what is wrong.
pub fn read_manifest(dir: &Path, project: &str, variant: Option<&str>) -> WindowsManifest {
    // a variant with no WindowsManifest.<variant>.json of its own takes the plain one, its
    // name and id suffixed (DIL's dil_variants.cmake)
    let (own_leaf, suffix) = crate::build::variant_manifest(dir, "WindowsManifest", variant);
    let common = read_json(&dir.join("Manifest.json"));
    let own = read_json(&dir.join(&own_leaf));
    if common.is_none() && own.is_none() {
        eprintln!("rdilc: building for Windows needs a Manifest.json or a {own_leaf} in {}: at least {{\"name\": \"My App\", \"id\": \"myapp\"}}.", dir.display());
        std::process::exit(1);
    }
    let leaf = if own.is_some() { own_leaf.as_str() } else { "Manifest.json" };
    let mut json = common.unwrap_or_else(rdil_json::object);
    if let Some(own) = own {
        for (k, v) in own.members() {
            json.set(k, v.clone());
        }
    }
    for (k, _) in json.members() {
        if !KEYS.contains(&k.as_str()) {
            eprintln!("{leaf}: unknown key \"{k}\" (one of: {})", KEYS.join(", "));
            std::process::exit(1);
        }
    }
    let s = |k: &str, def: &str| -> String {
        let v = json.get(k).to_str("");
        if v.is_empty() { def.to_string() } else { v.to_string() }
    };
    let dir_name = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut name = s("name", project);
    let mut id = s("id", &dir_name);
    if let (true, Some(v)) = (suffix, variant) {
        name = format!("{name} ({v})");
        id = format!("{id}-{}", crate::build::variant_label(v));
    }
    let id_ok = id.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !id_ok {
        eprintln!("{leaf}: id \"{id}\" must start with a letter and hold only letters, digits, '.', '_' and '-' -- it names the data folder");
        std::process::exit(1);
    }
    let pair = |k: &str, def: (i32, i32)| -> (i32, i32) {
        let v = json.get(k);
        if v.is_null() {
            return def;
        }
        if v.size() != 2 {
            eprintln!("{leaf}: {k} is [width, height] in dp");
            std::process::exit(1);
        }
        (v.at(0).to_int(0) as i32, v.at(1).to_int(0) as i32)
    };
    let min = pair("min_size", (320, 400));
    let default = pair("default_size", (1024, 720));
    for v in [min.0, min.1, default.0, default.1] {
        if v < 100 {
            eprintln!("{leaf}: sizes are whole numbers of dp, 100 or more");
            std::process::exit(1);
        }
    }
    if default.0 < min.0 || default.1 < min.1 {
        eprintln!("{leaf}: default_size is smaller than min_size");
        std::process::exit(1);
    }
    let mut associations = Vec::new();
    for (i, a) in json.get("file_associations").elements().iter().enumerate() {
        let ext = a.get("extension").to_str("").to_string();
        if !(ext.len() > 1 && ext.starts_with('.') && ext[1..].chars().all(|c| c.is_ascii_alphanumeric())) {
            eprintln!("{leaf}: file_associations[{i}] needs an \"extension\" like \".epub\"");
            std::process::exit(1);
        }
        let an = a.get("name").to_str("");
        let an = if an.is_empty() { format!("{ext} file") } else { an.to_string() };
        associations.push((ext, an, a.get("mime").to_str("").to_string()));
    }
    // the version: the manifest's, else 1.0 (an app with a manifest)
    let version = s("version", "1.0");
    let version_code = match json.get("version_code") {
        v if !v.is_null() => v.to_int(0) as i32,
        _ => match version_code_of(&version) {
            Some(c) => c,
            None => {
                eprintln!("rdilc: version '{version}' is not major.minor[.patch]; give the code explicitly (the manifest's version_code)");
                std::process::exit(1);
            }
        },
    };
    WindowsManifest {
        description: s("description", &name),
        publisher: s("publisher", ""),
        icon: s("icon", ""),
        single_instance: truthy(json.get("single_instance")),
        elevated: truthy(json.get("elevated")),
        name,
        id,
        min,
        default,
        associations,
        version,
        version_code,
    }
}

/// "1.2.3" -> (1, 2, 3, 0); "1.2" -> (1, 2, 0, 0).
fn version_quad(v: &str) -> [u32; 4] {
    let mut q = [0u32; 4];
    let nums: Vec<u32> = v.split('.').map_while(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).collect();
    if nums.len() >= 2 {
        for (i, n) in nums.iter().take(3).enumerate() {
            q[i] = *n;
        }
    }
    q
}

fn rust_str(s: &str) -> String {
    format!("{s:?}")
}

fn rc_str(s: &str) -> String {
    s.replace('"', "\"\"").replace('\\', "\\\\")
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The application manifest's XML.
pub fn manifest_xml(m: &WindowsManifest) -> String {
    let q = version_quad(&m.version);
    let level = if m.elevated { "requireAdministrator" } else { "asInvoker" };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="{id}" version="{a}.{b}.{c}.{d}" processorArchitecture="amd64"/>
  <description>{desc}</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="{level}" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
</assembly>
"#,
        id = m.id,
        a = q[0],
        b = q[1],
        c = q[2],
        d = q[3],
        desc = xml_text(&m.description)
    )
}

/// The resource script: the icon, the manifest, the assets (when there is a pak) and the
/// version (FileDescription = the manifest's description, which is the name unless said;
/// CompanyName = the publisher, empty unless said).
pub fn resource_script(m: &WindowsManifest, manifest: &Path, ico: Option<&Path>, pak: Option<&Path>) -> String {
    let q = version_quad(&m.version);
    let quad = format!("{},{},{},{}", q[0], q[1], q[2], q[3]);
    let dotted = format!("{}.{}.{}.{}", q[0], q[1], q[2], q[3]);
    let p = |x: &Path| x.to_string_lossy().replace('\\', "/");
    let mut rc = String::from("// Generated by rdilc::build::windows_app(). Do not edit.\n");
    if let Some(i) = ico {
        rc.push_str(&format!("1 ICON \"{}\"\n", p(i)));
    }
    rc.push_str(&format!("1 24 \"{}\"\n", p(manifest)));
    if let Some(k) = pak {
        rc.push_str(&format!("DILASSETS RCDATA \"{}\"\n", p(k)));
    }
    rc.push_str(&format!(
        "\n1 VERSIONINFO\n FILEVERSION {quad}\n PRODUCTVERSION {quad}\n FILEFLAGSMASK 0x3fL\n FILEFLAGS 0x0L\n FILEOS 0x40004L\n FILETYPE 0x1L\n FILESUBTYPE 0x0L\nBEGIN\n    BLOCK \"StringFileInfo\"\n    BEGIN\n        BLOCK \"040904b0\"\n        BEGIN\n            VALUE \"CompanyName\", \"{pubr}\"\n            VALUE \"FileDescription\", \"{desc}\"\n            VALUE \"FileVersion\", \"{dotted}\"\n            VALUE \"InternalName\", \"{id}\"\n            VALUE \"OriginalFilename\", \"{id}.exe\"\n            VALUE \"ProductName\", \"{name}\"\n            VALUE \"ProductVersion\", \"{ver}\"\n        END\n    END\n    BLOCK \"VarFileInfo\"\n    BEGIN\n        VALUE \"Translation\", 0x409, 1200\n    END\nEND\n",
        pubr = rc_str(&m.publisher),
        desc = rc_str(&m.description),
        id = rc_str(&m.id),
        name = rc_str(&m.name),
        ver = rc_str(&m.version),
    ));
    rc
}

/// The Rust the host reads: `DIL_WIN_APP` and `dil_start`.
/// DIL's `dil_app(... KEY_DEBOUNCE [ms])` interval: `[package.metadata.rdil]
/// key_debounce_ms`, 1 to 500, 40 when not given. Only read by the host when the app turns
/// on the `key_debounce` feature (the switch; this is its value, D7).
pub fn key_debounce_ms(meta: &rdil_json::Value) -> u32 {
    let v = meta.get("key_debounce_ms");
    if v.is_null() {
        return 40;
    }
    let ms = v.to_int(-1);
    if !(1..=500).contains(&ms) {
        eprintln!("rdilc: [package.metadata.rdil] key_debounce_ms: the interval is in milliseconds, 1 to 500");
        std::process::exit(1);
    }
    ms as u32
}

pub fn app_rs(m: &WindowsManifest) -> String {
    app_rs_with(m, 40)
}

/// [`app_rs`] with KEY_DEBOUNCE's interval.
pub fn app_rs_with(m: &WindowsManifest, key_debounce_ms: u32) -> String {
    let assoc: Vec<String> = m.associations.iter().map(|(e, n, t)| format!("({}, {}, {})", rust_str(e), rust_str(n), rust_str(t))).collect();
    format!(
        "// Generated by rdilc::build::windows_app() from the app's manifest. Do not edit.\n\n/// The app's identity (DIL's dil_windows_app.h).\npub static DIL_WIN_APP: rdil::host::AppInfo = rdil::host::AppInfo {{\n    name: {name},\n    id: {id},\n    publisher: {pubr},\n    version: {ver},\n    version_code: {code},\n    single_instance: {single},\n    min_w: {minw},\n    min_h: {minh},\n    default_w: {defw},\n    default_h: {defh},\n    associations: &[{assoc}],\n    key_debounce_ms: {debounce},\n}};\n\n/// The app's start (DIL's wWinMain -> dil_main): the platform up, the modules' start-up\n/// code run (D60), then `main`.\npub fn dil_start(main: impl FnOnce(&mut rdil::host::Application) -> i32) -> std::process::ExitCode {{\n    rdil::host::start(&DIL_WIN_APP, dil_init_modules, main)\n}}\n",
        name = rust_str(&m.name),
        id = rust_str(&m.id),
        pubr = rust_str(&m.publisher),
        ver = rust_str(&m.version),
        code = m.version_code,
        single = m.single_instance,
        minw = m.min.0,
        minh = m.min.1,
        defw = m.default.0,
        defh = m.default.1,
        assoc = assoc.join(", "),
        debounce = key_debounce_ms,
    )
}

/// A square RGBA picture of `side` px box-filtered down to n x n, on premultiplied alpha
/// so a transparent edge does not bleed its colour (DIL's box_scale).
pub fn box_scale(sq: &[u8], side: i32, n: i32) -> Vec<u8> {
    let mut out = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        let y0 = (y as i64 * side as i64 / n as i64) as i32;
        let y1 = (y0 + 1).max(((y + 1) as i64 * side as i64 / n as i64) as i32);
        for x in 0..n {
            let x0 = (x as i64 * side as i64 / n as i64) as i32;
            let x1 = (x0 + 1).max(((x + 1) as i64 * side as i64 / n as i64) as i32);
            let (mut r, mut g, mut b, mut a) = (0f64, 0f64, 0f64, 0f64);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = &sq[((yy * side + xx) * 4) as usize..];
                    let al = p[3] as f64 / 255.0;
                    r += p[0] as f64 * al;
                    g += p[1] as f64 * al;
                    b += p[2] as f64 * al;
                    a += al;
                }
            }
            let cnt = ((y1 - y0) * (x1 - x0)) as f64;
            let o = &mut out[((y * n + x) * 4) as usize..];
            o[3] = (a / cnt * 255.0 + 0.5) as u8;
            if a > 0.0 {
                o[0] = (r / a + 0.5).min(255.0) as u8;
                o[1] = (g / a + 0.5).min(255.0) as u8;
                o[2] = (b / a + 0.5).min(255.0) as u8;
            }
        }
    }
    out
}

/// The PNG as a square RGBA picture: a non-square one fitted, centred, on transparent.
pub fn square_icon(png: &[u8]) -> Result<(Vec<u8>, i32), String> {
    let d = rdil_image::png::decode_png(png)?;
    if d.width < 16 || d.height < 16 {
        return Err("an icon needs to be a PNG of at least 16 x 16 px".into());
    }
    let side = d.width.max(d.height);
    let mut sq = vec![0u8; (side * side * 4) as usize];
    for y in 0..d.height {
        let src = &d.rgba[(y * d.width * 4) as usize..((y + 1) * d.width * 4) as usize];
        let at = (((y + (side - d.height) / 2) * side + (side - d.width) / 2) * 4) as usize;
        sq[at..at + src.len()].copy_from_slice(src);
    }
    Ok((sq, side))
}

/// `dilc --png-to-ico`: one PNG image in an .ico, made at most 256 px (box-filtered,
/// fitted square) where it is larger.
pub fn png_to_ico(png: &[u8]) -> Result<Vec<u8>, String> {
    if png.len() < 33 || &png[1..4] != b"PNG" {
        return Err("not a PNG".into());
    }
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    let (mut w, mut h) = (be(16), be(20));
    let mut png = png.to_vec();
    if w > 256 || h > 256 {
        let (sq, side) = square_icon(&png)?;
        png = rdil_image::encode::encode_png(&box_scale(&sq, side, 256), 256, 256, 9);
        w = 256;
        h = 256;
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // icon
    ico.extend_from_slice(&1u16.to_le_bytes()); // one image
    ico.push(if w >= 256 { 0 } else { w as u8 });
    ico.push(if h >= 256 { 0 } else { h as u8 });
    ico.push(0); // no palette
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes()); // offset: 6 + 16
    ico.extend_from_slice(&png);
    Ok(ico)
}

/// The Windows SDK's rc.exe: the newest under Windows Kits\10\bin, x64.
pub fn find_rc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RDIL_RC") {
        return Some(PathBuf::from(p));
    }
    let pf = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let bin = Path::new(&pf).join("Windows Kits").join("10").join("bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&bin).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("x64").join("rc.exe").is_file()).collect();
    versions.sort();
    versions.pop().map(|v| v.join("x64").join("rc.exe"))
}

fn write_if_changed(p: &Path, bytes: &[u8]) {
    if std::fs::read(p).ok().as_deref() == Some(bytes) {
        return;
    }
    if let Err(e) = std::fs::write(p, bytes) {
        eprintln!("rdilc: cannot write {}: {e}", p.display());
        std::process::exit(1);
    }
}

/// For build.rs, after [`crate::build::app`]: the app's Windows identity, from the crate's
/// own directory. Does nothing when the target is not Windows.
pub fn windows_app() {
    windows_app_for(None);
}

/// [`windows_app`] for some of the package's programs only: the others (an app's
/// plugins, built beside its server) stay console programs with no resources of the app's.
pub fn windows_app_bins(bins: &[&str]) {
    windows_app_for(Some(bins));
}

fn windows_app_for(bins: Option<&[&str]>) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let project = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    let variant = crate::build::variant();
    let (own_leaf, _) = crate::build::variant_manifest(&dir, "WindowsManifest", variant.as_deref());
    for f in ["Manifest.json", "WindowsManifest.json", own_leaf.as_str()] {
        super::build::watch_optional(&dir, f);
    }
    let m = read_manifest(&dir, &project, variant.as_deref());
    let debounce = key_debounce_ms(&crate::build_assets::app_metadata());
    write_if_changed(&out.join("dil_host_app.rs"), app_rs_with(&m, debounce).as_bytes());
    // the exe's name for build.ps1 (DIL's DIL_WINDOWS_ID): out\<app>-win64\<id>.exe
    write_if_changed(&out.join("rdil_windows_id.txt"), m.id.as_bytes());

    let mf = out.join(format!("{}.exe.manifest", m.id));
    write_if_changed(&mf, manifest_xml(&m).as_bytes());
    let ico = if m.icon.is_empty() {
        None
    } else {
        let src = dir.join(&m.icon);
        println!("cargo:rerun-if-changed={}", src.display());
        let Ok(bytes) = std::fs::read(&src) else {
            eprintln!("WindowsManifest.json: icon {} does not exist", m.icon);
            std::process::exit(1);
        };
        let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let ico = match ext.as_str() {
            "ico" => bytes,
            "png" => png_to_ico(&bytes).unwrap_or_else(|e| {
                eprintln!("rdilc: {}: {e}", src.display());
                std::process::exit(1);
            }),
            _ => {
                eprintln!("WindowsManifest.json: icon must be a .png or an .ico");
                std::process::exit(1);
            }
        };
        let p = out.join(format!("{}.ico", m.id));
        write_if_changed(&p, &ico);
        Some(p)
    };
    // the pictures and fonts the app packs (build_assets.rs): in the exe
    let pak = crate::build_assets::pak(&out).map(|bytes| {
        let p = out.join(format!("{}.assets.pak", m.id));
        write_if_changed(&p, &bytes);
        p
    });
    let rc = out.join(format!("{}.rc", m.id));
    write_if_changed(&rc, resource_script(&m, &mf, ico.as_deref(), pak.as_deref()).as_bytes());
    let res = out.join(format!("{}.res", m.id));
    let Some(rc_exe) = find_rc() else {
        eprintln!("rdilc: the Windows SDK's rc.exe was not found (set RDIL_RC to it)");
        std::process::exit(1);
    };
    let st = std::process::Command::new(&rc_exe).arg("/nologo").arg("/fo").arg(&res).arg(&rc).status();
    if !st.is_ok_and(|s| s.success()) {
        eprintln!("rdilc: {} failed on {}", rc_exe.display(), rc.display());
        std::process::exit(1);
    }
    let link = |arg: &str| match bins {
        None => println!("cargo:rustc-link-arg-bins={arg}"),
        Some(names) => names.iter().for_each(|b| println!("cargo:rustc-link-arg-bin={b}={arg}")),
    };
    link(&res.display().to_string());
    link("/MANIFEST:NO");
    // a window, not a console: Rust's `main` is still the entry
    link("/SUBSYSTEM:WINDOWS");
    link("/ENTRY:mainCRTStartup");
    // HYBRID_CRT: the UCRT from Windows (ucrtbase.dll), vcruntime static; only with the
    // static CRT (`-C target-feature=+crt-static`), as DIL's needs /MT
    if std::env::var_os("CARGO_FEATURE_HYBRID_CRT").is_some() {
        let crt_static = std::env::var("CARGO_CFG_TARGET_FEATURE").is_ok_and(|f| f.split(',').any(|x| x == "crt-static"));
        if crt_static {
            link("/NODEFAULTLIB:libucrt.lib");
            link("ucrt.lib");
        } else {
            println!("cargo:warning=hybrid_crt needs the static CRT (-C target-feature=+crt-static): left as it is");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_codes() {
        assert_eq!(version_code_of("1.2.3"), Some(10203));
        assert_eq!(version_code_of("1.0"), Some(10000));
        assert_eq!(version_code_of("1x2"), None);
        assert_eq!(version_quad("1.2"), [1, 2, 0, 0]);
        assert_eq!(version_quad("3.4.5"), [3, 4, 5, 0]);
    }
}
