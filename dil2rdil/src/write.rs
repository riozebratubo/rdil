//! The rdil app folder: Cargo.toml (dil_app()'s words as features and
//! `[package.metadata.rdil]`), build.rs (rdilc::build with the app's options), main.rs and
//! android.rs (samples/blank's shape), the manifests (Manifest.json's "dil" key as
//! "rdil"), and the app's files copied.

use crate::project::App;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The keywords the `rdil` facade has as features (its Cargo.toml's `[features]`).
pub fn facade_features(rust: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(rust.join("crates").join("rdil").join("Cargo.toml")).unwrap_or_default();
    let mut out = BTreeSet::new();
    let mut on = false;
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            on = t == "[features]";
            continue;
        }
        if on && let Some((k, _)) = t.split_once('=') {
            let k = k.trim();
            if !k.starts_with('#') && !k.is_empty() {
                out.insert(k.to_string());
            }
        }
    }
    out
}

/// A Cargo package name of the project's.
pub fn package_name(app: &App) -> String {
    let n: String = app.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect();
    if n.is_empty() { "app".into() } else { n }
}

/// The rdil crates a Rust text names (`rdil_net::x` -> rdil-net).
pub fn crates_named(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let b = text.as_bytes();
    let mut i = 0;
    while let Some(p) = text[i..].find("rdil_") {
        let at = i + p;
        let ok_start = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let name: String = text[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if ok_start && text[at + name.len()..].starts_with("::") && name != "rdil_ui" {
            out.insert(name.replace('_', "-"));
        }
        i = at + name.len().max(1);
    }
    out
}

pub struct Out<'a> {
    pub app: &'a App,
    pub dir: PathBuf,
    pub rust: PathBuf,
}

/// A path with `..` and `.` taken out, forward slashes.
fn norm(p: &Path) -> String {
    let mut out: Vec<String> = Vec::new();
    for c in p.to_string_lossy().replace('\\', "/").split('/') {
        match c {
            "." | "" if !out.is_empty() => {}
            ".." => {
                out.pop();
            }
            c => out.push(c.to_string()),
        }
    }
    out.join("/")
}

fn toml_list(xs: &[String]) -> String {
    let q: Vec<String> = xs.iter().map(|x| format!("{x:?}")).collect();
    format!("[{}]", q.join(", "))
}

impl Out<'_> {
    /// A path of the DIL app's CMakeLists as the converted app reaches it: the same relative
    /// path inside the app, else a path from the output folder (forward slashes).
    pub fn from_here(&self, p: &str) -> String {
        let rel = self.app.rel(p);
        if !Path::new(&rel).is_absolute() && !rel.starts_with("..") {
            return rel;
        }
        let abs = norm(&self.app.path(&rel));
        let here = norm(&std::path::absolute(&self.dir).unwrap_or_else(|_| self.dir.clone()));
        let (a, h): (Vec<&str>, Vec<&str>) = (abs.split('/').collect(), here.split('/').collect());
        let common = a.iter().zip(&h).take_while(|(x, y)| x.eq_ignore_ascii_case(y)).count();
        if common == 0 {
            return abs;
        }
        let mut parts: Vec<&str> = std::iter::repeat_n("..", h.len() - common).collect();
        parts.extend(&a[common..]);
        parts.join("/")
    }

    pub fn write(&self, rel: &str, text: &str) -> Result<(), String> {
        let p = self.dir.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// Cargo.toml. `features` are dil_app()'s keywords the facade has; `crates` the rdil
    /// crates the translated Rust names.
    pub fn cargo_toml(&self, features: &[String], crates: &BTreeSet<String>, unknown: &[String]) -> Result<(), String> {
        let app = self.app;
        let name = package_name(app);
        let mut s = format!(
            "# {name}: converted from DIL by dil2rdil (D77). See dil2rdil-report.md for\n# what was not translated.\n#\n#     build.ps1 -Project <this folder>          # Windows\n#     build.ps1 -Project <this folder> -Platform android\n[package]\nname = \"{name}\"\nversion = \"{}\"\nedition = \"2024\"\npublish = false\n\n# its own workspace: rdil's crates are reached through rdil-install's patches (D76)\n[workspace]\n\n[[bin]]\nname = \"{name}\"\npath = \"main.rs\"\n\n# the same app on Android: libmain.so (build.ps1 builds it)\n[[example]]\nname = \"main\"\npath = \"android.rs\"\ncrate-type = [\"cdylib\"]\nrequired-features = [\"android\"]\n\n[features]\ndefault = {}\nandroid = []\n",
            app.one.get("VERSION_NAME").cloned().map(|v| semver(&v)).unwrap_or_else(|| "1.0.0".into()),
            toml_list(features)
        );
        for f in features {
            s.push_str(&format!("{f} = [\"rdil/{f}\"]\n"));
        }
        if !unknown.is_empty() {
            s.push_str(&format!("# dil_app() words rdil has no feature for: {}\n", unknown.join(", ")));
        }
        s.push_str("\n[dependencies]\nrdil = \"1\"\nrdil-ui = \"1\"\nrdil-core = \"1\"\nrdil-render = \"1\"\n");
        for c in crates {
            if !matches!(c.as_str(), "rdil" | "rdil-ui" | "rdil-core" | "rdil-render") {
                s.push_str(&format!("{c} = \"1\"\n"));
            }
        }
        s.push_str("\n[build-dependencies]\nrdilc = \"1\"\n\n[package.metadata.rdil]\n");
        s.push_str(&format!("version_name = {:?}\n", app.one.get("VERSION_NAME").cloned().unwrap_or_else(|| "1.0".into())));
        s.push_str(&format!("version_code = {}\n", app.one.get("VERSION_CODE").cloned().unwrap_or_else(|| "1".into())));
        if !app.list("LOCALES").is_empty() {
            s.push_str(&format!("locales = {}\n", toml_list(app.list("LOCALES"))));
        }
        if !app.list("TRANSLATIONS").is_empty() {
            let t: Vec<String> = app.list("TRANSLATIONS").iter().map(|p| app.rel(p)).collect();
            s.push_str(&format!("translations = {}\n", toml_list(&t)));
        }
        if app.has("LINT") {
            s.push_str("lint = true\n");
        }
        // ASSETS, ICONS and FONTS: folders and files, as paths from the converted app (a
        // path outside the DIL app is reached from where the rdil app is)
        for (word, key) in [("ASSETS", "assets"), ("ICONS", "icons"), ("FONTS", "fonts")] {
            // FONTS' GLYPHS / LIGATURES are words after the font they follow (D88)
            let mut xs: Vec<String> = Vec::new();
            for x in app.list(word) {
                match (x.as_str(), xs.last_mut()) {
                    ("GLYPHS" | "LIGATURES", Some(last)) => {
                        last.push(' ');
                        last.push_str(x);
                    }
                    ("GLYPHS" | "LIGATURES", None) => {}
                    _ => xs.push(self.from_here(x)),
                }
            }
            if !xs.is_empty() {
                s.push_str(&format!("{key} = {}\n", toml_list(&xs)));
            }
        }
        if let Some(f) = app.one.get("FONT") {
            s.push_str(&format!("# dil2rdil: FONT {f:?}: name it in `fonts` and the app's Theme\n"));
        }
        if !app.variants.is_empty() {
            let styles = ["material", "materialyou", "cupertino", "fluent", "simple", "material2", "materialp"];
            // every style is "${DIL_STYLES}", and a variant of the app's own (a brand) stays beside it
            let v: Vec<String> = if styles.iter().all(|s| app.variants.iter().any(|v| v == s)) {
                std::iter::once("${DIL_STYLES}".to_string()).chain(app.variants.iter().filter(|v| !styles.contains(&v.as_str())).cloned()).collect()
            } else {
                app.variants.clone()
            };
            s.push_str(&format!("variants = {}\n", toml_list(&v)));
        }
        self.write("Cargo.toml", &s)
    }

    pub fn build_rs(&self, dils: &[String]) -> Result<(), String> {
        let app = self.app;
        let mut opts = Vec::new();
        let rel = |xs: &[String]| -> Vec<String> { xs.iter().map(|x| format!("{:?}.to_string()", app.rel(x))).collect() };
        if !app.list("REQUESTS").is_empty() {
            opts.push(format!("requests: vec![{}]", rel(app.list("REQUESTS")).join(", ")));
        }
        if !app.list("QUERIES").is_empty() {
            opts.push(format!("queries: vec![{}]", rel(app.list("QUERIES")).join(", ")));
        }
        if !app.list("ROUTES").is_empty() {
            opts.push(format!("routes: vec![{}]", rel(app.list("ROUTES")).join(", ")));
        }
        if !app.list("LINKS").is_empty() {
            let l: Vec<String> = app.list("LINKS").iter().map(|x| format!("{x:?}.to_string()")).collect();
            opts.push(format!("links: vec![{}]", l.join(", ")));
        }
        if !app.list("SHARE_IN").is_empty() {
            let l: Vec<String> = app.list("SHARE_IN").iter().map(|x| format!("{x:?}.to_string()")).collect();
            opts.push(format!("share_in: vec![{}]", l.join(", ")));
        }
        if app.has("REGEX") || app.has("REGEX_UNICODE") {
            opts.push("regex: true".into());
        }
        if app.one.get("COLORS").is_some_and(|c| c.eq_ignore_ascii_case("argb")) {
            opts.push("argb_colors: true".into());
        }
        if app.one.get("FONT_SIZES").is_some_and(|c| c.eq_ignore_ascii_case("em")) {
            opts.push("em_font_sizes: true".into());
        }
        if let Some(n) = app.one.get("MAX_LAYOUT_PASSES").and_then(|n| n.parse::<i32>().ok()) {
            opts.push(format!("max_layout_passes: {n}"));
        }
        if app.one.get("SQLITE").is_some_and(|s| s.eq_ignore_ascii_case("system")) {
            opts.push("sqlite_android: true".into());
        }
        let styles = ["material", "materialyou", "cupertino", "fluent", "simple", "material2", "materialp"];
        if !app.variants.is_empty() && app.variants.iter().all(|v| styles.contains(&v.as_str())) {
            // a variant per style (DIL_APP_VARIANTS ${DIL_STYLES}): the variant built is the style
            let d = app.one.get("STYLE").cloned().unwrap_or_else(|| "material".into());
            opts.push(format!("style: rdilc::build::variant().unwrap_or_else(|| {d:?}.to_string())"));
        } else if !app.variants.is_empty() && app.variants.iter().any(|v| styles.contains(&v.as_str())) {
            // styles and variants of the app's own: what the CMakeLists decided for each (an
            // if() on DIL_APP_VARIANT) is the person's to write over this
            let d = app.one.get("STYLE").filter(|s| styles.contains(&s.as_str())).cloned().unwrap_or_else(|| "material".into());
            opts.push(format!(
                "// dil2rdil: the variants {:?} chose their style in CMakeLists.txt; write what each builds here\n            style: rdilc::build::variant().filter(|v| [{}].contains(&v.as_str())).unwrap_or_else(|| {d:?}.to_string())",
                app.variants,
                styles.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ")
            ));
        } else if let Some(st) = app.one.get("STYLE") {
            opts.push(format!("style: {st:?}.to_string()"));
        }
        let mut modules = Vec::new();
        if app.lists.contains_key("AUDIO") || app.has("AUDIO") {
            modules.push("audio");
        }
        if app.has("SYSTEM_TRAY") {
            modules.push("tray");
        }
        if !app.list("LINKS").is_empty() || app.has("SHARE_IN") {
            modules.push("inbound");
        }
        if app.has("DYNAMIC") {
            modules.push("dynamic");
        }
        if app.has("TASKBAR_PROGRESS") {
            modules.push("taskbar");
        }
        if !modules.is_empty() {
            let m: Vec<String> = modules.iter().map(|x| format!("{x:?}.to_string()")).collect();
            opts.push(format!("modules: vec![{}]", m.join(", ")));
        }
        // DYNAMIC A B: the components a document may name
        if !app.list("DYNAMIC").is_empty() {
            let names: Vec<String> = app.list("DYNAMIC").iter().map(|x| format!("{x:?}.to_string()")).collect();
            opts.push(format!("dyn_components: vec![{}]", names.join(", ")));
        }
        if app.has("ACCESSIBILITY") {
            opts.push("accessibility: true".into());
        }
        let options = if opts.is_empty() { "rdilc::build::Options::default()".to_string() } else { format!("rdilc::build::Options {{\n            {},\n            ..Default::default()\n        }}", opts.join(",\n            ")) };
        let files: Vec<String> = dils.iter().map(|d| format!("{d:?}")).collect();
        let s = format!(
            "// The app's .dil files compiled into OUT_DIR (with every control they reach), and its\n// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from\n// CMakeLists.txt).\nfn main() {{\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    rdilc::build::app(\n        &[{}],\n        &{options},\n    );\n    rdilc::build::windows_app();\n    rdilc::build::android_app();\n    rdilc::build::linux_app();\n    rdilc::build::macos_app();\n}}\n",
            files.join(", ")
        );
        self.write("build.rs", &s)
    }

    /// main.rs: `mods` the app's own modules, `body` dil_main()'s statements before run,
    /// `run` the run call.
    pub fn main_rs(&self, mods: &[String], body: &str) -> Result<(), String> {
        let mut m = String::new();
        for x in mods {
            m.push_str(&format!("mod {x};\n"));
        }
        let s = format!(
            "// {}: the app's entry (DIL's main.cpp, converted by dil2rdil).\n//\n// dil_start() brings the platform up and calls the closure, as DIL's host calls\n// dil_main(); run() builds the screen and does not return until the app is closed.\n\ninclude!(concat!(env!(\"OUT_DIR\"), \"/dil_app.rs\"));\ninclude!(concat!(env!(\"OUT_DIR\"), \"/dil_host_app.rs\"));\n\n{m}\n#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]\nfn main() -> std::process::ExitCode {{\n    dil_start(|app| {{\n{body}    }})\n}}\n",
            self.app.name
        );
        self.write("main.rs", &s)?;
        self.write("android.rs", "// The app as Android loads it: the same main.rs, whose main() runs on the activity's\n// frame thread (dil_host_app.rs exports ANativeActivity_onCreate, which calls it).\ninclude!(\"main.rs\");\n")
    }

    /// The manifests, the .req/.qry/.nav files, assets, icons, fonts, translations: copied.
    /// Returns what was copied (relative paths).
    pub fn copy_files(&self) -> Result<Vec<String>, String> {
        let app = self.app;
        let mut done = Vec::new();
        for m in ["WindowsManifest.json", "AndroidManifest.xml", "AndroidManifest.json", "LinuxManifest.json", "MacManifest.json", "IosManifest.json", "README.md"] {
            let p = app.dir.join(m);
            if p.exists() {
                copy(&p, &self.dir.join(m))?;
                done.push(m.to_string());
            }
        }
        let mf = app.dir.join("Manifest.json");
        if mf.exists() {
            let text = std::fs::read_to_string(&mf).map_err(|e| e.to_string())?;
            self.write("Manifest.json", &text.replacen("\"dil\":", "\"rdil\":", 1))?;
            done.push("Manifest.json".into());
        } else if !app.dir.join("WindowsManifest.json").exists() {
            // (rdilc's Windows build wants one; DIL's took the project's name)
            let id = package_name(app);
            self.write("WindowsManifest.json", &format!("{{\n  \"name\": {:?},\n  \"id\": {id:?}\n}}\n", app.name))?;
            done.push("WindowsManifest.json (written: the app had none)".into());
        }
        let mut names: Vec<String> = Vec::new();
        for w in ["REQUESTS", "QUERIES", "ROUTES", "ASSETS", "ICONS", "FONTS", "TRANSLATIONS"] {
            names.extend(app.list(w).iter().cloned());
        }
        if let Some(f) = app.one.get("FONT") {
            names.push(f.clone());
        }
        if let Some(f) = app.one.get("PUSH_CONFIG") {
            names.push(f.clone());
        }
        for n in names {
            let rel = app.rel(&n);
            let from = app.path(&rel);
            if Path::new(&rel).is_absolute() || rel.starts_with("..") {
                continue; // outside the app: the report says so
            }
            if from.is_dir() {
                copy_dir(&from, &self.dir.join(&rel))?;
            } else if from.exists() {
                copy(&from, &self.dir.join(&rel))?;
            } else {
                continue;
            }
            done.push(rel);
        }
        // every .dil/.req/.qry/.nav/.po of the app's folder (an imported file is not named
        // in dil_app()); .dil files are written by the converter itself
        for f in walk(&app.dir) {
            let rel = f.strip_prefix(&app.dir).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let ext = f.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
            // everything but the C++ and the CMake (a picture, a font, a .req, a .po...)
            let cmake = rel.ends_with("CMakeLists.txt") || rel.ends_with(".cmake");
            let cxx = matches!(ext.as_str(), "cpp" | "cc" | "cxx" | "h" | "hpp" | "hh" | "inl" | "mm" | "m" | "dil");
            if !cmake && !cxx && !self.dir.join(&rel).exists() {
                copy(&f, &self.dir.join(&rel))?;
                done.push(rel);
            }
        }
        Ok(done)
    }
}

fn semver(v: &str) -> String {
    let parts: Vec<&str> = v.split('.').filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty()).collect();
    match parts.len() {
        0 => "1.0.0".into(),
        1 => format!("{}.0.0", parts[0]),
        2 => format!("{}.{}.0", parts[0], parts[1]),
        _ => parts[..3].join("."),
    }
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", from.display()))
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    for f in walk(from) {
        let rel = f.strip_prefix(from).map_err(|e| e.to_string())?;
        copy(&f, &to.join(rel))?;
    }
    Ok(())
}

/// The files under `dir`, build folders skipped.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    let mut es: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    es.sort();
    for p in es {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if p.is_dir() {
            if matches!(name.as_str(), "build" | "out" | "target" | ".git" | "node_modules") || name.starts_with('.') {
                continue;
            }
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crates() {
        let c = crates_named("rdil_net::get(cx, &u, move |cx, r: &rdil_net::Response| { rdil_json::object(); my_rdil_x::y(); rdil_ui::Cx })");
        assert_eq!(c.into_iter().collect::<Vec<_>>(), vec!["rdil-json".to_string(), "rdil-net".to_string()]);
        assert_eq!(semver("2.1"), "2.1.0");
    }
}
