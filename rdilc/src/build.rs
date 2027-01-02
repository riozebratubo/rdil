//! rdilc for a build script (DECISIONS D15): the app crate's build.rs compiles its `.dil`
//! files into `OUT_DIR`, and the app `include!`s the result.
//!
//! ```ignore
//! // build.rs
//! fn main() {
//!     rdilc::build::screens(&["ui/counter.dil"], &rdilc::build::Options::default());
//! }
//! // src/main.rs
//! mod counter {
//!     include!(concat!(env!("OUT_DIR"), "/counter.rs"));
//! }
//! ```
//!
//! A plain `cargo build` then works, and cargo runs the script again when a `.dil` changes.
//!
//! An app that uses the controls library (R8) asks for the whole of it instead:
//!
//! ```ignore
//! // build.rs
//! fn main() {
//!     rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { style: "fluent".into(), ..Default::default() });
//! }
//! // src/main.rs
//! include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));   // one module a .dil, and dil_init_modules()
//! ```
//!
//! `app()` compiles the app's files and every file of the controls library they reach, each
//! into a module of its own (D49: what a file imports is a sibling module), and writes
//! `dil_app.rs`, which declares them and has `dil_init_modules(cx)`: what the app calls
//! once for each context before it makes a screen (D60).

pub use crate::build_android::android_app;
pub use crate::build_linux::linux_app;
pub use crate::build_macos::macos_app;
pub use crate::build_windows::{windows_app, windows_app_bins};
use crate::diag::Diags;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// DIL's styles (dil/CMakeLists.txt's DIL_STYLES), what `${DIL_STYLES}` stands for in a
/// variant list.
pub const STYLES: &[&str] = &["material", "simple", "material2", "materialp", "fluent", "cupertino", "materialyou", "neu"];

/// The variants `[package.metadata.rdil] variants` lists (DIL's DIL_APP_VARIANTS), with
/// `"${DIL_STYLES}"` (or `"${RDIL_STYLES}"`) standing for every style; None when the app
/// lists none (any variant is taken then, as DIL's).
pub fn variants() -> Option<Vec<String>> {
    let meta = crate::build_assets::app_metadata();
    let list = meta.get("variants");
    if list.is_null() {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for v in list.elements() {
        let s = v.to_str("");
        let add: Vec<String> = if s == "${DIL_STYLES}" || s == "${RDIL_STYLES}" { STYLES.iter().map(|s| s.to_string()).collect() } else { vec![s.to_string()] };
        for a in add {
            if !a.is_empty() && !out.contains(&a) {
                out.push(a);
            }
        }
    }
    Some(out)
}

/// The variant this build is for (build.ps1 -Variant / build.sh --variant hand it over as
/// RDIL_APP_VARIANT, DIL's -DDIL_APP_VARIANT), refused when the app's list does not name
/// it, and handed on to the app's own code as `env!("RDIL_APP_VARIANT")` ("" for none).
pub fn variant() -> Option<String> {
    println!("cargo:rerun-if-env-changed=RDIL_APP_VARIANT");
    let v = std::env::var("RDIL_APP_VARIANT").ok().filter(|v| !v.is_empty());
    println!("cargo:rustc-env=RDIL_APP_VARIANT={}", v.as_deref().unwrap_or(""));
    let v = v?;
    if let Some(all) = variants()
        && !all.contains(&v)
    {
        eprintln!("rdilc: no variant \"{v}\"; this project's variants are {}", all.join(", "));
        std::process::exit(1);
    }
    Some(v)
}

/// The variant as an identifier segment: letters, digits and '_', never starting with a
/// digit (DIL's dil_variant_segment).
pub fn variant_segment(v: &str) -> String {
    let s: String = v.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.starts_with(|c: char| c.is_ascii_digit()) { format!("v{s}") } else { s }
}

/// The variant as a reverse-DNS label: letters, digits and '-' (dil_variant_label).
pub fn variant_label(v: &str) -> String {
    v.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect()
}

/// The manifest a desktop platform reads (`<stem>.<variant>.json` when the app has one,
/// else `<stem>.json`), and whether the identity read from it takes the variant (the
/// fallback): DIL's dil_variant_manifest.
pub fn variant_manifest(dir: &Path, stem: &str, variant: Option<&str>) -> (String, bool) {
    match variant {
        Some(v) if dir.join(format!("{stem}.{v}.json")).is_file() => (format!("{stem}.{v}.json"), false),
        Some(_) => (format!("{stem}.json"), true),
        None => (format!("{stem}.json"), false),
    }
}

/// What a build script asks of the compiler.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Write the reflection too (`rdilc --hooks`): what a test or the preview works through.
    pub hooks: bool,
    /// `native { }` bodies are C++ (dilc's own sources); Rust otherwise.
    pub native_cxx: bool,
    /// `--no-app-font`: a Text does not follow the app's font.
    pub no_app_font: bool,
    /// [`app`]: fonts packed beside the ones `[package.metadata.rdil]` lists, written the same
    /// way ("ui/fonts/icons.ttf=Icons"): what one platform's build alone has (an icon font in
    /// the place of a face only Windows brings), as the build script finds it from
    /// `CARGO_CFG_TARGET_OS`.
    pub fonts: Vec<String>,
    /// `--controls`: where the controls library is. Empty: none for [`screens`], rdil's own
    /// (`controls`, beside rdilc) for [`app`].
    pub controls: String,
    /// `--style`: the style whose folder is searched first. Empty: material.
    pub style: String,
    /// `--module audio`: the opt-in element sets the app asked for.
    pub modules: Vec<String>,
    /// The compiled components a document may name (DIL's `dil_app(... DYNAMIC A B)`): each
    /// is registered with the dynamic module, and compiled with reflection.
    pub dyn_components: Vec<String>,
    /// `--accessibility`
    pub accessibility: bool,
    /// `--no-tips`
    pub no_tips: bool,
    /// A folder under `OUT_DIR` the files go in ("" for `OUT_DIR` itself): a crate that
    /// builds the library in several styles keeps each in its own.
    pub out_sub: String,
    /// [`app`]: every file of the library in this style, not only what the app's files
    /// reach (a suite that checks the library itself).
    pub all_controls: bool,
    /// [`app`]: a file rdilc cannot emit yet is reported as a cargo warning and left out
    /// (its module is empty) instead of stopping the build. For rdil's own suites while
    /// the emitter grows.
    pub tolerant: bool,
    /// [`app`]: the files (as given) whose components `dil_registry.rs` lists, by name,
    /// for a host that picks a screen at run time (DIL's `dilc --registry`: the preview).
    /// Empty: no registry is written.
    pub registry: Vec<String>,
    /// DIL's REQUESTS: the .req files the app declares its requests in (paths from the
    /// crate's directory). Each compiles to a module `req_<file>`, re-exported from `req`,
    /// and the .dil's Request elements are checked against them.
    pub requests: Vec<String>,
    /// DIL's QUERIES: the .qry files (paths from the crate's directory). Each compiles to a
    /// module `qry_<file>`, re-exported from `qry`, and the .dil's Query elements are
    /// checked against them.
    /// The app says REGEX: RegExp() may take a pattern made while running (dilc --regex).
    pub regex: bool,
    /// DIL's COLORS argb: the app's own files read an eight-digit colour,
    /// `#aarrggbb` (the shipped controls keep CSS's `#rrggbbaa`); `--argb-colors`.
    pub argb_colors: bool,
    /// DIL's FONT_SIZES em: a font size is the em,  (`rdil_render::font::
    /// set_em_sizes(true)` as the app starts), for an app ported.
    pub em_font_sizes: bool,
    /// DIL's MAX_LAYOUT_PASSES: how many layout passes a component may need in a frame
    /// before rdilc refuses it (0: the default, 3); `--max-layout-passes`.
    pub max_layout_passes: i32,
    pub queries: Vec<String>,
    /// DIL's SQLITE system: the queries are checked against Android's SQLite (3.22.0), and
    /// a column statement is written the way it reads.
    pub sqlite_android: bool,
    /// Where the app's types a .qry names (`entity: native "app::Post"`) live: "crate"
    /// when empty. A crate holding several apps' queries gives each its own module.
    pub qry_native_root: String,
    /// DIL's ROUTES: the .nav files the app declares its routes in. Each is lowered to a
    /// global (`<stem>.nav.dil`, compiled as the module `<stem>_nav`), the app's own files
    /// are compiled against them, and the app gets the Navigator (controls/nav).
    pub routes: Vec<String>,
    /// DIL's LINKS: the prefixes the app is opened by ("myapp:", "https://example.com/app");
    /// the first is what a route's <route>Url() builds.
    pub links: Vec<String>,
    /// DIL's SHARE_IN: the MIME types other apps' share sheets may send this one
    /// ("text/plain", "image/*", "*/*"); with the app's `share_in` feature.
    pub share_in: Vec<String>,
    /// DIL's LOCALES: the languages whose collation tailorings the app links (sorting
    /// and localeCompare by "sv" put "ä" after "z"); with `[package.metadata.rdil] locales`.
    /// Any other language sorts by the root order.
    pub locales: Vec<String>,
    /// DIL's TRANSLATIONS: translated .po files (from the crate's own directory), each
    /// compiled into a catalog (`--compile-catalog`) that the app registers as it starts;
    /// with `[package.metadata.rdil] translations`.
    pub translations: Vec<String>,
    /// `--debug-lines` (R15): each generated `<module>.rs` gets a `<module>.rs.dilmap`
    /// beside it, the .dil lines and names a debugger shows. On by itself in a build with
    /// debug info (cargo's `DEBUG`), or with `RDIL_DEBUG_LINES=1`.
    pub debug_lines: bool,
    /// DIL's LINT: the linter's rules over the app's own files as they compile (findings are
    /// cargo warnings; a rule `.dillint` makes an error stops the build). Also
    /// `[package.metadata.rdil] lint = true`.
    pub lint: bool,
}

/// Whether the build script runs for a build with debug info (cargo's `DEBUG` is "true"
/// or a level), or `RDIL_DEBUG_LINES` asks: the .dilmap is written.
fn debug_lines_env() -> bool {
    let on = |v: Option<String>| v.is_some_and(|v| !v.is_empty() && v != "0" && v != "false" && v != "none");
    on(std::env::var("RDIL_DEBUG_LINES").ok()) || on(std::env::var("DEBUG").ok())
}

/// A debug build of the app (`build.ps1 -Debug`, `build.sh --debug`, rdbg's builds set
/// RDIL_INSPECT=1): the live inspector's server is started and every component has its
/// reflection, as DIL's -Debug defines DIL_INSPECT and DIL_HOOKS (D88).
fn inspect_env() -> bool {
    println!("cargo:rerun-if-env-changed=RDIL_INSPECT");
    std::env::var("RDIL_INSPECT").is_ok_and(|v| !v.is_empty() && v != "0" && v != "false")
}

/// The map of the file compile_with_assets() compiled last, for its writer (the compile
/// runs on a thread of its own, with the compiler's stack).
static LAST_MAP: std::sync::Mutex<Option<(String, crate::emit::DebugMap)>> = std::sync::Mutex::new(None);

/// Writes a module, and its `.dilmap` when the last compile made one.
fn write_module(to: &Path, text: &str) {
    write_or_stop(to, text);
    if let Some((source, map)) = LAST_MAP.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let rs = std::path::absolute(to).unwrap_or_else(|_| to.to_path_buf()).to_string_lossy().replace('\\', "/");
        let mut dm = to.as_os_str().to_os_string();
        dm.push(".dilmap");
        write_or_stop(Path::new(&dm), &map.json(&source, &rs));
    } else {
        // (a map from an earlier build with debug lines would name lines this one moved)
        let mut dm = to.as_os_str().to_os_string();
        dm.push(".dilmap");
        let _ = std::fs::remove_file(dm);
    }
}

/// TRANSLATIONS: each .po compiled into `$OUT_DIR<sub>/<lang>.catalog.rs`; the module names
/// and files, in order (DIL refuses two files for one language, and so does this).
fn compile_translations(opt: &Options, out: &Path) -> Vec<(String, String)> {
    let mut pos = opt.translations.clone();
    pos.extend(crate::build_assets::app_metadata().get("translations").elements().iter().map(|v| v.to_str("").to_string()));
    let mut done: Vec<(String, String)> = Vec::new();
    for po in pos.iter().filter(|p| !p.is_empty()) {
        println!("cargo:rerun-if-changed={po}");
        let lang = Path::new(po).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if done.iter().any(|(_, f)| *f == format!("{lang}.catalog.rs")) {
            eprintln!("rdilc: TRANSLATIONS has two files named {lang}.po");
            std::process::exit(1);
        }
        if crate::catalog::compile_catalog(Path::new(po), out, None, false) != 0 {
            eprintln!("rdilc: TRANSLATIONS: {po} did not compile");
            std::process::exit(1);
        }
        let module = format!("catalog_{}", lang.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>());
        done.push((module, format!("{lang}.catalog.rs")));
    }
    done
}

/// The languages rdil-text has a collation tailoring for (its tables/coll modules).
const TAILORINGS: &[&str] = &["ar", "bg", "bn", "cs", "da", "el", "es", "et", "fa", "fi", "fil", "he", "hi", "hr", "hu", "ko", "lt", "lv", "mr", "nb", "ne", "pl", "ro", "ru", "sk", "sl", "sr", "sv", "ta", "te", "th", "tr", "uk", "ur", "vi"];

/// The tailoring modules for `locales` ("sv-SE" is "sv"; "no" and "nn" are "nb"),
/// each once, in order.
fn tailorings(locales: &[String]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for l in locales {
        let base = l.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        let base = if base == "no" || base == "nn" { "nb".to_string() } else { base };
        if let Some(t) = TAILORINGS.iter().find(|t| **t == base)
            && !out.contains(t)
        {
            out.push(*t);
        }
    }
    out
}

/// The rdil tree this rdilc is part of (`controls`, `from-dil`...): what an app that may be
/// anywhere reaches rdil's own files by. `${RDIL_DIR}` in `[package.metadata.rdil]`'s paths.
pub fn rdil_dir() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.parent().unwrap_or(here).to_path_buf()
}

/// rdil's own controls library: beside rdilc in the source tree. (An installed rdil
/// finds it under its home; R16.)
pub fn default_controls() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("controls").to_string_lossy().replace('\\', "/")
}

/// One `.dil` file as Rust. The error is what rdilc would have printed: every diagnostic, a
/// line each.
pub fn compile(dil: &Path, opt: &Options) -> Result<String, String> {
    compile_with_assets(dil, opt).map(|(text, _)| text)
}

/// The same, with the pictures it names: (the path the .dil asked for, the file), what the
/// app's build packs (DIL's `<stem>.dil.assets`).
pub fn compile_with_assets(dil: &Path, opt: &Options) -> Result<(String, Vec<(String, String)>), String> {
    let (dil, opt) = (dil.to_path_buf(), opt.clone());
    crate::stack::run_with_stack(crate::stack::COMPILER_STACK, move || compile_here(&dil, &opt))
}

/// What a ShaderEffect carries for the target's GPU backend (DIL's dil_add_ui): Windows its
/// Direct3D 11 bytecode (the Windows SDK's fxc compiles the translated HLSL), Linux its
/// SPIR-V for Vulkan, macOS and iOS its MSL. Outside a build script (no target): nothing.
fn shader_options() -> crate::sema::info::SemaOptions {
    let mut o = crate::sema::info::SemaOptions::default();
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => {
            if let Some(fxc) = find_fxc() {
                (o.hlsl, o.hlsl_fxc) = (true, fxc);
            }
        }
        Ok("linux") => (o.hlsl, o.spirv_embed) = (true, true),
        Ok("macos" | "ios") => (o.hlsl, o.msl_embed) = (true, true),
        _ => {}
    }
    o
}

/// fxc.exe: where the Visual Studio environment says the SDK's tools are, else the newest
/// Windows 10/11 SDK installed. None (said once) leaves the app's ShaderEffects without
/// Direct3D 11 code: they draw their source unchanged, and the log says so.
fn find_fxc() -> Option<String> {
    static FXC: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FXC.get_or_init(|| {
        println!("cargo:rerun-if-env-changed=RDIL_FXC");
        if let Ok(p) = std::env::var("RDIL_FXC")
            && Path::new(&p).is_file()
        {
            return Some(p);
        }
        for var in ["WindowsSdkVerBinPath", "WindowsSdkBinPath"] {
            if let Ok(d) = std::env::var(var) {
                let p = Path::new(&d).join("x64").join("fxc.exe");
                if p.is_file() {
                    return Some(p.to_string_lossy().into_owned());
                }
            }
        }
        let pf = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
        let bin = Path::new(&pf).join("Windows Kits").join("10").join("bin");
        let mut found: Vec<PathBuf> = std::fs::read_dir(&bin).into_iter().flatten().flatten().map(|e| e.path().join("x64").join("fxc.exe")).filter(|p| p.is_file()).collect();
        // (10.0.26100.0 after 10.0.22621.0: compared part by part)
        found.sort_by_key(|p| p.parent().and_then(Path::parent).and_then(Path::file_name).map(|n| n.to_string_lossy().split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()).unwrap_or_default());
        let fxc = found.pop().map(|p| p.to_string_lossy().into_owned());
        if fxc.is_none() {
            println!("cargo:warning=fxc.exe (the Windows SDK's shader compiler) was not found: ShaderEffects will have no Direct3D 11 code (set RDIL_FXC)");
        }
        fxc
    })
    .clone()
}

fn settings_of(opt: &Options) -> crate::loader::Settings {
    let mut s = crate::loader::Settings { no_app_font: opt.no_app_font, argb_colors: opt.argb_colors, max_layout_passes: opt.max_layout_passes, native: if opt.native_cxx { crate::lexer::NativeLang::Cxx } else { crate::lexer::NativeLang::Rust }, ..Default::default() };
    s.controls.clone_from(&opt.controls);
    if !opt.style.is_empty() {
        s.style.clone_from(&opt.style);
    }
    s.modules.clone_from(&opt.modules);
    s.accessibility = opt.accessibility;
    s.no_tips = opt.no_tips;
    // DIL's IMAGE_WEBP / IMAGE_AVIF / IMAGE_HEIC: the app crate's features of those names
    // (a packed picture in one of them is refused without)
    for (feature, word) in [("CARGO_FEATURE_IMAGE_WEBP", "webp"), ("CARGO_FEATURE_IMAGE_AVIF", "avif"), ("CARGO_FEATURE_IMAGE_HEIC", "heic")] {
        if std::env::var_os(feature).is_some() {
            s.image_formats.push(word.to_string());
        }
    }
    s
}


/// The cargo target folder this build script writes under: the one called `target` (build.ps1
/// and the Linux and Mac builders keep folders of their own in it), else the one above
/// `build`, the profile and, when cargo was given one, the target's triple.
fn target_dir() -> Option<PathBuf> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR")?);
    if let Some(target) = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "target")) {
        return Some(target.to_path_buf());
    }
    let root = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build"))?.parent()?.parent()?;
    let crossed = std::env::var_os("TARGET").is_some_and(|t| root.file_name() == Some(t.as_os_str()));
    Some(if crossed { root.parent()? } else { root }.to_path_buf())
}

/// The same requests as something a person can run by hand (req/http.rs), where one finds
/// them: `target/rdil-req/<app>/<stem>.req.http` and `.req.curl.sh`. Compiled into nothing,
/// with credentials redacted; a build is not stopped for them.
fn runnable_requests(file: &crate::req::ast::ReqFile, input: &str) {
    use crate::req::http::{ReqHttpOptions, req_emit_http};
    let (Some(dir), Ok(app)) = (target_dir(), std::env::var("CARGO_PKG_NAME")) else { return };
    let Some(name) = Path::new(input).file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
    let dir = dir.join("rdil-req").join(app);
    let text = req_emit_http(file, &ReqHttpOptions { source_name: name.clone(), secrets: false });
    let _ = std::fs::create_dir_all(&dir);
    for (ext, text) in [("http", &text.http), ("curl.sh", &text.curl)] {
        let _ = std::fs::write(dir.join(format!("{name}.{ext}")), crate::loader::source_bytes(text));
    }
}

/// What ship() was told so far, by name.
static SHIPPED: std::sync::Mutex<std::collections::BTreeMap<String, PathBuf>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Something the app needs beside its program when it runs -- programs it starts, data it
/// reads from where it is installed rather than from its files folder (DIL's `dil_ship()`).
/// For build.rs:
///
/// ```ignore
/// rdilc::build::ship("plugins", "plugins-built");
/// ```
///
/// `path` is a folder, whose contents are copied, or a file, from the crate's directory; it
/// may not exist yet, since what fills it may be built with the app. build.ps1,
/// build-linux.sh and build-macos.sh copy it to `name` (`/` between folders): beside the
/// program, and on the Mac into the bundle's Contents/Resources. A folder that is always the
/// same needs no call: `ship = { plugins = "plugins" }` under `[package.metadata.rdil]`. Not
/// on Android or iOS, whose packages hold no free-standing folders.
pub fn ship(name: &str, path: impl AsRef<Path>) {
    let ok = !name.is_empty() && !name.contains(['\t', '\n', '\\', ':']) && name.split('/').all(|p| !matches!(p, "" | "." | ".."));
    if !ok {
        crate::build_assets::stop(&format!("ship: '{name}' is not a name beside the program"));
    }
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    SHIPPED.lock().unwrap_or_else(|p| p.into_inner()).insert(name.to_string(), dir.join(path));
    write_shipped();
}

/// `$OUT_DIR/rdil_ship.txt`, as the packaging scripts read it ("name<TAB>path" a line). With
/// nothing to ship there is none: one an earlier build left would still be read.
fn write_shipped() {
    let Some(out) = std::env::var_os("OUT_DIR") else { return };
    let to = PathBuf::from(out).join("rdil_ship.txt");
    let list = SHIPPED.lock().unwrap_or_else(|p| p.into_inner());
    if list.is_empty() {
        let _ = std::fs::remove_file(&to);
        return;
    }
    write_or_stop(&to, &list.iter().map(|(name, path)| format!("{name}\t{}\n", path.display())).collect::<String>());
}

/// Each .req through the same lex, parse and resolve that compiling it does (dilc's
/// load_requests), and its Rust written beside the .dil modules: `req_<ns>.rs`. Returns the
/// modules, or the diagnostics.
fn load_requests(files: &[String], out: Option<&Path>) -> Result<(Vec<String>, crate::req::ast::ReqCatalog), String> {
    use crate::req::{ast::*, emit::*, parser::req_parse, req_file_ns, sema::req_analyze};
    let mut cat = ReqCatalog::default();
    let mut modules = Vec::new();
    for input in files {
        if out.is_some() {
            println!("cargo:rerun-if-changed={input}");
        }
        let bytes = std::fs::read(input).map_err(|_| format!("rdilc: cannot read {input}\n"))?;
        let mut diags = Diags::new(input);
        let toks = crate::lexer::lex(&crate::loader::source_text(&bytes), &mut diags, crate::lexer::LexOptions { native: crate::lexer::NativeLang::Rust, ..Default::default() });
        let mut file = req_parse(&toks, &mut diags);
        let dir = Path::new(input).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let ns = req_file_ns(input);
        let sopt = ReqSemaOptions { dir, file_ns: ns.clone() };
        if !req_analyze(&mut file, &mut diags, &sopt) || diags.failed() {
            let mut text = String::new();
            for e in diags.items() {
                text.push_str(&format!("{input}:{}:{}: error: {}\n", e.loc.line, e.loc.col, e.msg));
            }
            return Err(text);
        }
        let source = input.replace('\\', "/");
        let module = format!("req_{ns}");
        if let Some(out) = out {
            let text = req_emit_rust(&file, &ReqEmitOptions { source_name: Path::new(input).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), file_ns: ns.clone() });
            write_or_stop(&out.join(format!("{module}.rs")), &text);
            runnable_requests(&file, input);
        }
        modules.push(module.clone());
        let file = std::rc::Rc::new(file);
        for (bi, b) in file.blocks.iter().enumerate() {
            if let Some(seen) = cat.find(&b.id) {
                return Err(format!("{input}: error: two requests have the id '{}'; the other is in {}\n", b.id, cat.entries[seen].source));
            }
            cat.entries.push(ReqCatalogEntry { file: file.clone(), block: bi, header: format!("{module}.rs"), ns: "req".into(), source: source.clone() });
        }
    }
    Ok((modules, cat))
}

/// The app's .qry files, against the engine it asked for.
fn load_queries_here(opt: &Options, out: Option<&Path>) -> Result<(Vec<String>, crate::qry::ast::QryCatalog), String> {
    crate::qry::qry_use_sqlite(if opt.sqlite_android { "android" } else { "bundled" });
    crate::qry::load_queries(&opt.queries, "qry", crate::lexer::NativeLang::Rust, out.map(|o| (o, opt.qry_native_root.as_str())))
}

/// For build.rs: only the .qry files, each into `$OUT_DIR/qry_<file>.rs`, and
/// `$OUT_DIR/dil_qry.rs`, which declares their modules, `qry` re-exporting them, and
/// `dil_register_queries()`. (A crate with no screens: a suite of the runtime.)
pub fn queries(opt: &Options) {
    let out = out_dir(opt);
    let _ = std::fs::create_dir_all(&out);
    let modules = match load_queries_here(opt, Some(&out)) {
        Ok((m, _)) => m,
        Err(said) => {
            eprint!("{said}");
            std::process::exit(1);
        }
    };
    let sub = if opt.out_sub.is_empty() { String::new() } else { format!("/{}", opt.out_sub) };
    let mut glue = String::from("// Generated by rdilc's build glue (rdilc::build::queries). Do not edit.\n\n");
    glue.push_str(&qry_glue(&modules, &sub));
    glue.push_str("\n/// Registers every block (the string-keyed run() finds them).\npub fn dil_register_queries() {\n");
    for m in &modules {
        glue.push_str(&format!("    {m}::dil_register_queries();\n"));
    }
    glue.push_str("}\n");
    write_or_stop(&out.join("dil_qry.rs"), &glue);
}

fn qry_glue(modules: &[String], sub: &str) -> String {
    let mut glue = String::new();
    for m in modules {
        glue.push_str(&format!("#[allow(clippy::all, unused, non_snake_case, non_camel_case_types, non_upper_case_globals)]\npub mod {m} {{\n    include!(concat!(env!(\"OUT_DIR\"), \"{sub}/{m}.rs\"));\n}}\n"));
    }
    if !modules.is_empty() {
        glue.push_str("/// The classes the app's .qry files compiled to (DIL's namespace `qry`).\npub mod qry {\n");
        for m in modules {
            glue.push_str(&format!("    pub use super::{m}::*;\n"));
        }
        glue.push_str("}\n");
    }
    glue
}

/// The .nav files, loaded, and each one's lowered global put where the loader reads it.
fn load_navs(opt: &Options) -> Result<Vec<std::rc::Rc<crate::nav::NavFile>>, String> {
    load_routes(&opt.routes, &opt.links)
}

/// The same for rdilc's `--routes` (and a .nav compiled on its own).
pub fn load_routes(routes: &[String], links: &[String]) -> Result<Vec<std::rc::Rc<crate::nav::NavFile>>, String> {
    let mut out: Vec<std::rc::Rc<crate::nav::NavFile>> = Vec::new();
    for input in routes {
        let nf = crate::nav::nav_load(input)?;
        if out.iter().any(|o| o.name == nf.name) {
            return Err(format!("{input}: error: two .nav files declare `routes {}`\n", nf.name));
        }
        crate::loader::set_overlay(Path::new(&crate::nav::nav_virtual_path(&nf)), crate::nav::nav_global_text(&nf, links, None));
        out.push(nf);
    }
    Ok(out)
}

/// `--routes app.nav` (dilc's add_routes): each .nav's global joins the .dil being compiled,
/// as an import would bring it, and every Navigator the file writes is lowered against the
/// tables.
pub fn add_routes(navs: &[std::rc::Rc<crate::nav::NavFile>], path: &Path, file: &mut crate::ast::File, diags: &mut Diags, say_notes: bool) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let me = canon(path);
    let mut cat = crate::nav::NavCatalog::default();
    for nf in navs {
        // the .nav imports this file for its types: a file that calls no route needs no
        // table, and the global would bring it in twice. One that does is a routed screen:
        // the global copies its enums and structs in rather than importing it (RN-7)
        let dir = Path::new(&nf.source).parent().unwrap_or(Path::new("")).to_path_buf();
        let (mut imported_by_nav, mut self_routed) = (false, false);
        for (i, imp) in nf.imports.iter().enumerate() {
            if canon(&dir.join(imp)) == me {
                if nf.import_calls.get(i).copied().unwrap_or(0) != 0 {
                    self_routed = true;
                } else {
                    imported_by_nav = true;
                }
            }
        }
        if imported_by_nav {
            continue;
        }
        cat.files.push(nf.clone());
        let vpath = crate::nav::nav_virtual_path(nf);
        let (before, before_e, before_s) = (file.globals.len(), file.enums.len(), file.structs.len());
        let mut stack = Vec::new();
        if !crate::loader::load_file(Path::new(&vpath), file, diags, &mut stack, true) {
            return false;
        }
        for g in &mut file.globals[before..] {
            if g.name == nf.name {
                g.routes = true;
            }
        }
        // a routed screen's types, copied into the global, are here twice now: one stays
        if nf.import_calls.iter().any(|&c| c != 0) {
            fn dedupe<T>(v: &mut Vec<T>, from: usize, self_routed: bool, name: impl Fn(&T) -> &str, imported: impl Fn(&mut T) -> &mut bool) {
                let mut i = from;
                while i < v.len() {
                    let had = (0..from).rfind(|&k| name(&v[k]) == name(&v[i]));
                    match had {
                        Some(k) if *imported(&mut v[k]) || self_routed => {
                            *imported(&mut v[k]) = true;
                            v.remove(i);
                        }
                        _ => i += 1,
                    }
                }
            }
            dedupe(&mut file.enums, before_e, self_routed, |e| e.name.as_str(), |e| &mut e.imported);
            dedupe(&mut file.structs, before_s, self_routed, |s| s.name.as_str(), |s| &mut s.imported);
        }
        // (the global's module, `use`d as an import's: <stem>.nav.h, as dilc includes it)
        let header = format!("{}.nav.h", nf.stem);
        if !file.headers.contains(&header) {
            file.headers.push(header);
        }
    }
    let mut notes = Vec::new();
    let ok = crate::nav::lower::nav_lower(file, &cat, diags, &mut notes);
    if say_notes || std::env::var("RDILC_NAV_NOTES").is_ok_and(|v| !v.is_empty() && v != "0") {
        for n in notes {
            eprintln!("rdilc: {n}");
        }
    }
    ok
}

fn compile_here(path: &Path, opt: &Options) -> Result<(String, Vec<(String, String)>), String> {
    let input = path.to_string_lossy().replace('\\', "/");
    crate::loader::set_settings(settings_of(opt));
    crate::lexer::set_renamed(Vec::new());
    // the requests the .req files declare, for the sema and the emitter (read again here:
    // this runs on the compiler's own thread, and what was read is not Send)
    let requests = std::rc::Rc::new(if opt.requests.is_empty() { Default::default() } else { load_requests(&opt.requests, None)?.1 });
    let queries = std::rc::Rc::new(if opt.queries.is_empty() { Default::default() } else { load_queries_here(opt, None)?.1 });
    let said = |d: &Diags| {
        let mut out = String::new();
        for w in d.warnings() {
            out.push_str(&format!("{}:{}:{}: warning: {}\n", d.file(), w.loc.line, w.loc.col, w.msg));
        }
        for e in d.items() {
            let file = crate::diag::loc_file_name(e.loc.file).unwrap_or_else(|| d.file().to_string());
            out.push_str(&format!("{file}:{}:{}: error: {}\n", e.loc.line, e.loc.col, e.msg));
        }
        out
    };
    let is_control = crate::loader::under_controls(path);
    // Read once as written; and when a type is named like something the generated Rust
    // needs (D53), once more with it renamed (as main.rs does).
    let mut renamed = false;
    // (once: a second reading, renamed, says the same)
    let mut linted = false;
    loop {
        let mut diags = Diags::new(&input);
        let mut file = crate::ast::File::default();
        let mut stack = Vec::new();
        if !crate::loader::load_file(path, &mut file, &mut diags, &mut stack, false) {
            let text = said(&diags);
            return Err(if text.is_empty() { format!("rdilc: cannot read {input}\n") } else { text });
        }
        // the routes: a .nav's own global (only its table is the routes'), or an app file
        // compiled against them (the controls name none)
        if !opt.routes.is_empty() {
            let navs = load_navs(opt)?;
            if let Some(nf) = navs.iter().find(|nf| Path::new(&crate::nav::nav_virtual_path(nf)) == path) {
                for g in &mut file.globals {
                    if g.name == nf.name {
                        g.routes = true;
                    }
                }
                let mut td = Diags::new(&nf.source);
                if !crate::nav::nav_check_types(nf, &file, &mut td) {
                    return Err(said(&td));
                }
            } else if !is_control && !add_routes(&navs, path, &mut file, &mut diags, false) {
                return Err(said(&diags));
            }
        }
        let sopt = crate::sema::info::SemaOptions {
            control_names: crate::loader::control_names(),
            dil_names: is_control || opt.no_app_font,
            requests: Some(requests.clone()),
            queries: Some(queries.clone()),
            regex_runtime: opt.regex,
            argb_colors: opt.argb_colors && !is_control && !opt.no_app_font,
            max_layout_passes: if opt.max_layout_passes > 0 { opt.max_layout_passes } else { 3 },
            ..shader_options()
        };
        crate::sema::tail::set_argb_colors(sopt.argb_colors);
        let mut infos = Vec::new();
        let analyzed = crate::sema::run::Sema::new(&mut diags, &sopt).run(&mut file, &mut infos);
        if !analyzed || diags.failed() {
            crate::lexer::set_renamed(Vec::new());
            return Err(said(&diags));
        }
        // LINT: the rules, over the file just checked (not over the controls)
        if opt.lint && !is_control && !linted {
            linted = true;
            let native = if opt.native_cxx { crate::lexer::NativeLang::Cxx } else { crate::lexer::NativeLang::Rust };
            let source = crate::loader::read_file(path).unwrap_or_default();
            let cfg = crate::lint::lint_config_for(&input);
            for p in &cfg.problems {
                println!("cargo:warning={input}: .dillint: {p}");
            }
            let mut errors = String::new();
            for x in crate::lint::lint_file(&file, &input, &source, &cfg, native) {
                let line = format!("{input}:{}:{}: {} [{}]", x.loc.line, x.loc.col, x.message, x.rule);
                if x.level == crate::lint::LintLevel::Error {
                    errors.push_str(&format!("{input}:{}:{}: error: {} [{}]\n", x.loc.line, x.loc.col, x.message, x.rule));
                } else {
                    println!("cargo:warning={line}");
                }
            }
            if !errors.is_empty() {
                crate::lexer::set_renamed(Vec::new());
                return Err(errors);
            }
        }
        if !renamed {
            let hiding = crate::emit::hiding_names(&file);
            if !hiding.is_empty() {
                crate::lexer::set_renamed(hiding);
                renamed = true;
                continue;
            }
        }
        let eopt = crate::emit::EmitOptions { dyn_components: opt.dyn_components.clone(), source_name: input.clone(), app_file: !(is_control || opt.no_app_font), hooks: opt.hooks, requests: Some(requests.clone()), queries: Some(queries.clone()), debug_lines: opt.debug_lines || debug_lines_env(), em_font_sizes: opt.em_font_sizes && !(is_control || opt.no_app_font) };
        let out = crate::emit::emit_debug(&file, &infos, &eopt).map_err(|missing| missing.iter().map(|m| format!("{input}: rdilc: {m} is not emitted yet\n")).collect());
        crate::lexer::set_renamed(Vec::new());
        let pictures = file.images.iter().map(|a| (a.path.clone(), a.file.clone())).collect();
        return out.map(|(text, map)| {
            if eopt.debug_lines && !map.lines.is_empty() {
                let source = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().replace('\\', "/");
                *LAST_MAP.lock().unwrap_or_else(|e| e.into_inner()) = Some((source, map));
            }
            (text, pictures)
        });
    }
}

fn out_dir(opt: &Options) -> PathBuf {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_string()));
    if opt.out_sub.is_empty() { out } else { out.join(&opt.out_sub) }
}

/// The same file, however the two paths are spelled (relative, absolute, slashes).
fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    norm(a) == norm(b)
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The module a generated file is: its stem with what a Rust name cannot hold replaced
/// (emit/imports.rs names what a file imports the same way).
fn module_of(stem: &str) -> String {
    let m: String = stem.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    // (`req` and `qry` are the re-exports of the .req and .qry modules: a .dil of that name
    // -- DIL's qry sample -- is `qry_dil`)
    if m == "req" || m == "qry" { format!("{m}_dil") } else { m }
}

pub(crate) fn write_or_stop(to: &Path, text: &str) {
    // (left alone when it says the same: what includes it is not compiled again)
    if std::fs::read_to_string(to).is_ok_and(|old| old == text) {
        return;
    }
    if let Err(e) = std::fs::write(to, text) {
        eprintln!("rdilc: cannot write {}: {e}", to.display());
        std::process::exit(1);
    }
}

/// For build.rs: compiles each file (a path from the crate's own directory) into
/// `$OUT_DIR/<stem>.rs`, tells cargo to run the script again when one changes, and stops
/// the build with rdilc's diagnostics when one does not compile.
pub fn screens(files: &[&str], opt: &Options) {
    let out = out_dir(opt);
    let _ = std::fs::create_dir_all(&out);
    for f in files {
        println!("cargo:rerun-if-changed={f}");
        let path = Path::new(f);
        match compile(path, opt) {
            Ok(text) => write_module(&out.join(format!("{}.rs", stem_of(path))), &text),
            Err(said) => {
                eprint!("{said}");
                std::process::exit(1);
            }
        }
    }
}

/// The folders of the library a style's files come from, in the order a name is looked
/// up in: the style's own, the shared ones, then each opt-in module asked for.
fn control_folders(opt: &Options) -> Vec<String> {
    let style = if opt.style.is_empty() { "material".to_string() } else { opt.style.clone() };
    // (the style, the styles it stands on -- base.txt -- then the shared ones)
    let mut v = crate::loader::style_dirs(&opt.controls, &style);
    v.push("common".to_string());
    v.extend(opt.modules.iter().cloned());
    v
}

/// The library's file a module is made from, if it is one of the library's.
fn control_file(opt: &Options, module: &str) -> Option<PathBuf> {
    control_folders(opt).iter().map(|d| Path::new(&opt.controls).join(d).join(format!("{module}.dil"))).find(|p| p.is_file())
}

/// Every file of the library in the style asked for: a style's own file takes the place
/// of the shared one of the same name.
fn all_control_files(opt: &Options) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for d in control_folders(opt) {
        let Ok(rd) = std::fs::read_dir(Path::new(&opt.controls).join(&d)) else { continue };
        let mut files: Vec<PathBuf> = rd.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "dil")).collect();
        files.sort();
        for p in files {
            if seen.insert(stem_of(&p)) {
                out.push(p);
            }
        }
    }
    out
}

/// What a generated file brings in from its siblings: `use super::<module>::*;`.
fn uses_of(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.strip_prefix("use super::")?.strip_suffix("::*;")).map(str::to_string).collect()
}

/// Whether a .dil writes the attached ToolTip (DIL's regex: a line that is not a comment
/// naming ToolTip.text, .visible, .delay, .timeout, .show or .hide).
fn writes_tips(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else { return true };
    text.lines().any(|l| {
        let t = l.trim_start();
        !t.starts_with("//") && ["text", "visible", "delay", "timeout", "show", "hide"].iter().any(|w| t.contains(&format!("ToolTip.{w}")))
    })
}

/// For build.rs: the app's files (paths from the crate's own directory) and every file of
/// the controls library they reach, each compiled into `$OUT_DIR/<stem>.rs`, and
/// The app crate's features whose facade module starts with the app: (feature, module).
const OPT_IN_STARTS: &[(&str, &str)] = &[("notifications", "notify"), ("background_work", "work"), ("alarms", "alarm"), ("system_tray", "tray"), ("audio", "audio")];

/// `$OUT_DIR/dil_app.rs`, which declares one module a file and `dil_init_modules(cx)`.
/// Returns the modules written, the app's own first.
pub fn app(files: &[&str], opt: &Options) -> Vec<String> {
    let mut opt = opt.clone();
    if opt.controls.is_empty() {
        opt.controls = default_controls();
    }
    // DIL's dil_app(... ACCESSIBILITY): the app crate's `accessibility` feature, which also
    // turns on the host's bridge (rdil/accessibility), keeps Accessible.* (--accessibility)
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_ACCESSIBILITY");
    if std::env::var_os("CARGO_FEATURE_ACCESSIBILITY").is_some() {
        opt.accessibility = true;
    }
    // the variant (build.ps1 -Variant), checked and handed to the app's code
    let _ = variant();
    // a debug build: the live inspector reads every component through its reflection
    let inspect = inspect_env();
    if inspect {
        opt.hooks = true;
    }
    // the app's version, handed to its code as env!("RDIL_APP_VERSION") and
    // env!("RDIL_APP_VERSION_CODE"): what the platforms' packages say (DIL's apps wrote a
    // header from project(VERSION) for this)
    {
        let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
        let (name, code) = crate::build_android::version(&dir, &crate::build_assets::app_metadata()).unwrap_or_else(|| ("1.0".to_string(), 10000));
        println!("cargo:rustc-env=RDIL_APP_VERSION={name}");
        println!("cargo:rustc-env=RDIL_APP_VERSION_CODE={code}");
        watch_optional(&dir, "Manifest.json");
    }
    // DIL's dil_ship(): `[package.metadata.rdil] ship = { plugins = "plugins" }`, and what
    // build.rs itself ships (before this call or after it)
    let folders = crate::build_assets::app_metadata().get("ship").clone();
    for (name, path) in folders.members() {
        ship(name, path.to_str(""));
    }
    write_shipped();
    // DIL's dil_app(... LINT): `[package.metadata.rdil] lint = true`
    if !opt.lint && crate::build_assets::app_metadata().get("lint").to_bool(false) {
        opt.lint = true;
    }
    // DIL's dil_app() rule (dil/CMakeLists.txt): an app none of whose own files writes
    // ToolTip.text, .visible, .delay, .timeout, .show or .hide has no use for the shared tip
    // every window holds, and it is left out (--no-tips): no ToolTip linked. (Missing here
    // until the size work after R12: 8 KB of blank's on the Mac.)
    if !opt.no_tips && !files.iter().any(|f| writes_tips(Path::new(f))) {
        opt.no_tips = true;
    }
    let out = out_dir(&opt);
    let _ = std::fs::create_dir_all(&out);
    // (a new file, or one renamed, changes what there is to compile)
    for d in control_folders(&opt) {
        // (a module with no controls of its own has no folder: see watch_optional)
        let folder = Path::new(&opt.controls).join(d);
        if folder.is_dir() {
            println!("cargo:rerun-if-changed={}", folder.to_string_lossy().replace('\\', "/"));
        }
    }
    // an app with routes has the Navigator (controls/nav, opt-in like controls/inbound),
    // and each .nav's global is a module of its own
    if !opt.routes.is_empty() && !opt.modules.iter().any(|m| m == "nav") {
        opt.modules.push("nav".into());
    }
    let navs = match load_navs(&opt) {
        Ok(n) => n,
        Err(said) => {
            eprint!("{said}");
            std::process::exit(1);
        }
    };
    for r in &opt.routes {
        println!("cargo:rerun-if-changed={r}");
    }
    let mut due: Vec<PathBuf> = files.iter().rev().map(PathBuf::from).collect();
    // (first: what an app file `use`s of it is then already there)
    for nf in &navs {
        due.push(PathBuf::from(crate::nav::nav_virtual_path(nf)));
    }
    if opt.all_controls {
        due.splice(0..0, all_control_files(&opt).into_iter().rev());
    }
    // DIL's dil_app(... DYNAMIC Name): a control a document may name is compiled though no
    // file of the app writes it
    for n in &opt.dyn_components {
        if let Some(p) = control_file(&opt, &crate::emit::snake_plain(n))
            && !due.contains(&p)
        {
            due.insert(0, p);
        }
    }
    let req_modules = match load_requests(&opt.requests, Some(&out)) {
        Ok((m, _)) => m,
        Err(said) => {
            eprint!("{said}");
            std::process::exit(1);
        }
    };
    let qry_modules = match load_queries_here(&opt, Some(&out)) {
        Ok((m, _)) => m,
        Err(said) => {
            eprint!("{said}");
            std::process::exit(1);
        }
    };
    let mut modules: Vec<String> = Vec::new();
    let mut empty: Vec<String> = Vec::new();
    let mut pictures: Vec<(String, String)> = Vec::new();
    // every .dil compiled, the controls' included: what a GLYPHS font is cut to
    let mut sources: Vec<PathBuf> = Vec::new();
    // DIL's dil_app() rule (dil/CMakeLists.txt, _dil_controls): a control the app declares
    // itself wins, and the shipped one is left out entirely -- samples/customstyleguide's
    // brand style replaces CheckIndicator with ui/brand/check_indicator.dil. The app's
    // file is the same module, so a control reached first must not take its place.
    let app_modules: Vec<String> = files.iter().map(|f| module_of(&stem_of(Path::new(f)))).collect();
    while let Some(path) = due.pop() {
        let module = module_of(&stem_of(&path));
        if modules.contains(&module) {
            continue;
        }
        if app_modules.contains(&module) && !files.iter().any(|f| same_file(Path::new(f), &path)) {
            if let Some(own) = files.iter().find(|f| module_of(&stem_of(Path::new(f))) == module) {
                due.push(PathBuf::from(own));
            }
            continue;
        }
        // (a .nav's global is an overlay, no file: its .nav is watched instead)
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.to_string_lossy().replace('\\', "/"));
            sources.push(path.clone());
        }
        let text = match compile_with_assets(&path, &opt) {
            Ok((text, named)) => {
                pictures.extend(named);
                text
            }
            Err(said) if opt.tolerant => {
                for l in said.lines() {
                    println!("cargo:warning={l}");
                }
                empty.push(module.clone());
                format!("// {}: not compiled (see the build's warnings)\n#[allow(unused_imports)]\nuse rdil_ui::generated::*;\npub mod dil_types {{}}\n#[allow(dead_code)]\npub fn dil_module_init(cx: &mut Cx) {{\n    let _ = cx;\n}}\n", path.to_string_lossy().replace('\\', "/"))
            }
            Err(said) => {
                eprint!("{said}");
                std::process::exit(1);
            }
        };
        for m in uses_of(&text) {
            if !modules.contains(&m) {
                match control_file(&opt, &m) {
                    Some(p) => due.push(p),
                    // a file the app itself imports: where its `import` line says, from the
                    // file that names it ("lib/counter.dil"), else beside it
                    None => due.push(imported_path(&path, &m).unwrap_or_else(|| path.with_file_name(format!("{m}.dil")))),
                }
            }
        }
        write_module(&out.join(format!("{module}.rs")), &text);
        modules.push(module);
    }
    // A tolerant build: what brings in a file that was not compiled cannot compile
    // either, and is left out with it, and so on up.
    if opt.tolerant {
        let stub = |m: &str, why: &str| format!("// {m}: not compiled ({why})\n#[allow(unused_imports)]\nuse rdil_ui::generated::*;\npub mod dil_types {{}}\n#[allow(dead_code)]\npub fn dil_module_init(cx: &mut Cx) {{\n    let _ = cx;\n}}\n");
        loop {
            let mut more = Vec::new();
            for m in modules.iter().filter(|m| !empty.contains(m)) {
                let Ok(text) = std::fs::read_to_string(out.join(format!("{m}.rs"))) else { continue };
                if let Some(on) = uses_of(&text).into_iter().find(|u| empty.contains(u)) {
                    println!("cargo:warning={m}: left out, it needs {on}, which was not compiled");
                    write_or_stop(&out.join(format!("{m}.rs")), &stub(m, &format!("it needs {on}")));
                    more.push(m.clone());
                }
            }
            if more.is_empty() {
                break;
            }
            empty.extend(more);
        }
    }
    let sub = if opt.out_sub.is_empty() { String::new() } else { format!("/{}", opt.out_sub) };
    let mut glue = String::from("// Generated by rdilc's build glue (rdilc::build::app). Do not edit.\n//\n// One module a .dil file (DECISIONS D49), and what the app calls once for each context\n// before it makes a screen (D60).\n\n");
    for m in &modules {
        glue.push_str(&format!("#[allow(clippy::all, unused, non_snake_case, non_camel_case_types)]\npub mod {m} {{\n    include!(concat!(env!(\"OUT_DIR\"), \"{sub}/{m}.rs\"));\n}}\n"));
    }
    for m in &req_modules {
        glue.push_str(&format!("#[allow(clippy::all, unused, non_snake_case, non_camel_case_types, non_upper_case_globals)]\npub mod {m} {{\n    include!(concat!(env!(\"OUT_DIR\"), \"{sub}/{m}.rs\"));\n}}\n"));
    }
    if !req_modules.is_empty() {
        glue.push_str("/// The classes the app's .req files compiled to (DIL's namespace `req`).\npub mod req {\n");
        for m in &req_modules {
            glue.push_str(&format!("    pub use super::{m}::*;\n"));
        }
        glue.push_str("}\n");
    }
    let catalogs = compile_translations(&opt, &out);
    for (m, file) in &catalogs {
        glue.push_str(&format!("#[allow(clippy::all, unused, non_upper_case_globals)]\npub mod {m} {{\n    include!(concat!(env!(\"OUT_DIR\"), \"{sub}/{file}\"));\n}}\n"));
    }
    glue.push_str(&qry_glue(&qry_modules, &sub));
    glue.push_str("\n/// What each file does as the program starts (DIL's static initializers).\npub fn dil_init_modules(cx: &mut rdil_ui::cx::Cx) {\n");
    if inspect {
        glue.push_str("    // a debug build's live inspector (rdil_ui::inspect, DIL's dil_inspect)\n    rdil_ui::inspect::install(cx);\n");
    }
    for m in &qry_modules {
        glue.push_str(&format!("    {m}::dil_register_queries();\n"));
    }
    for m in &req_modules {
        glue.push_str(&format!("    {m}::dil_register_requests();\n"));
    }
    for m in &modules {
        glue.push_str(&format!("    {m}::dil_module_init(cx);\n"));
    }
    // LINKS' custom schemes ("myapp:"), so a host tells a link from a file (DIL's generated
    // gen/dil_links.cpp, install_links); an https link is a phone's verified link
    let schemes: Vec<String> = opt.links.iter().filter(|l| !l.starts_with("http://") && !l.starts_with("https://")).map(|l| l.trim_end_matches(':').to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
    if !schemes.is_empty() {
        glue.push_str(&format!("    rdil_ui::inbound::set_link_schemes(&{schemes:?});\n"));
    }
    // ... and for the Mac's Info.plist (CFBundleURLTypes, macos_app() after this)
    write_or_stop(&out.join("dil_link_schemes.txt"), &schemes.join("\n"));
    // LINKS / SHARE_IN on Android: DilInbound's manifest entry with its filters (merged by
    // build.ps1, as DIL's gen/dil_inbound_manifest.xml), and the queue drained at start
    // and on every return (DIL's inbound_host_start)
    let inbound = std::env::var_os("CARGO_FEATURE_LINKS").is_some() || std::env::var_os("CARGO_FEATURE_SHARE_IN").is_some();
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_LINKS");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_SHARE_IN");
    if inbound && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let dir = out.join("dil_android");
        let _ = std::fs::create_dir_all(&dir);
        write_or_stop(&dir.join("inbound_manifest.xml"), &crate::build_android::inbound_manifest(&opt.links, &opt.share_in));
        glue.push_str("    rdil::host::inbound::start(cx);\n");
    }
    // TRANSLATIONS: the catalogs, registered before anything asks dTr
    for (m, _) in &catalogs {
        glue.push_str(&format!("    {m}::register();\n"));
    }
    // LOCALES: the collation tailorings the app links (DIL's generated registrations)
    let mut locales = opt.locales.clone();
    locales.extend(crate::build_assets::app_metadata().get("locales").elements().iter().map(|v| v.to_str("").to_string()));
    for t in tailorings(&locales) {
        glue.push_str(&format!("    rdil_ui::generated::collate::register_tailoring(&rdil_ui::generated::tailorings::{t}::TAILORING, rdil_ui::generated::normalize::nfd);\n"));
    }
    // the opt-in modules an app turned on that hook into the platform at start (DIL links
    // their backends in by flag): the app crate's feature, the facade's module
    for (feature, module) in OPT_IN_STARTS {
        let var = format!("CARGO_FEATURE_{}", feature.to_uppercase());
        println!("cargo:rerun-if-env-changed={var}");
        if std::env::var_os(var).is_some() {
            glue.push_str(&format!("    rdil::{module}::install(cx);\n"));
        }
    }
    // what the build packs beside the code: the pictures the screens name, the app's fonts,
    // its ASSETS folders whole (named from the .dil above each file, DIL's rule)
    let meta = crate::build_assets::app_metadata();
    let mut fonts = crate::build_assets::fonts(&meta, &opt.fonts);
    cut_fonts(&mut fonts, &sources, &out);
    let dil_dirs: Vec<PathBuf> = files.iter().map(|f| Path::new(f).parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), Path::to_path_buf)).collect();
    pictures.extend(crate::build_assets::assets(&meta, &dil_dirs));
    crate::build_assets::write_list(&out, &pictures, &fonts);
    // ICONS: the SVGs the app names while running, compiled into dil_icons.rs (DIL's
    // dil_icons.cpp) and registered as the app starts
    if crate::build_assets::icons(&meta, &dil_dirs, &out) {
        glue.push_str("    dil_icons::register(cx);\n");
    }
    if !fonts.is_empty() {
        glue.push_str("    rdil_ui::fontelems::add_bundled_fonts(&[\n");
        for f in &fonts {
            glue.push_str(&format!("        rdil_ui::fontelems::BundledFont {{ asset: {:?}, family: {:?} }},\n", f.asset, f.family));
        }
        glue.push_str("    ]);\n");
    }
    glue.push_str("    let _ = cx;\n}\n\n");
    if out.join("dil_icons.rs").exists() && glue.contains("dil_icons::register(cx);") {
        glue.push_str(&format!("/// The app's ICONS (rdilc's --compile-icons).\n#[allow(clippy::all, unused)]\npub mod dil_icons {{\n    include!(concat!(env!(\"OUT_DIR\"), \"{sub}/dil_icons.rs\"));\n}}\n\n"));
    }
    glue.push_str("/// The files rdilc could not compile (a tolerant build only): their modules are empty.\npub const DIL_NOT_COMPILED: &[&str] = &[");
    glue.push_str(&empty.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", "));
    glue.push_str("];\n");
    write_or_stop(&out.join("dil_app.rs"), &glue);
    if !opt.registry.is_empty() {
        write_or_stop(&out.join("dil_registry.rs"), &registry(&out, &opt, &modules));
    }
    modules
}

/// The fonts marked GLYPHS, cut by `rdilc --subset-font`'s code to the characters every .dil
/// compiled writes (DIL's dil_app(): `<gen>/fonts/<name>`), and packed from there. The
/// preview (RDIL_APP_DIR) reads them whole, as DIL's does.
fn cut_fonts(fonts: &mut [crate::build_assets::Font], sources: &[PathBuf], out: &Path) {
    if fonts.iter().all(|f| f.cut.is_none()) || std::env::var_os("RDIL_APP_DIR").is_some_and(|d| !d.is_empty()) {
        return;
    }
    let dir = out.join("fonts");
    let _ = std::fs::create_dir_all(&dir);
    for f in fonts.iter_mut() {
        let Some(ligatures) = f.cut else { continue };
        let name = Path::new(&f.file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = dir.join(&name);
        match crate::font_subset::cut_to_file(Path::new(&f.file), &to, sources, ligatures) {
            Ok((line, warnings)) => {
                for w in warnings {
                    println!("cargo:warning={w}");
                }
                // (cargo shows a build script's own output with -vv only)
                println!("rdilc: {line}");
            }
            Err(e) => {
                eprintln!("rdilc: --subset-font: {e}");
                std::process::exit(1);
            }
        }
        f.file = crate::build_assets::absolute(&to);
    }
}

/// `dil_registry.rs`: the components of the files `opt.registry` names, in the order the
/// files and the components in them come, and every `global X reflect` of every module.
/// The file `path` imports whose module is `module`, from its `import "..."` lines, joined
/// onto `path`'s folder as the loader joins them. (Until R18 the module's name was put
/// beside `path`, and `import "lib/counter.dil"` was looked for as `counter.dil`.)
fn imported_path(path: &Path, module: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().filter_map(|l| l.trim_start().strip_prefix("import")).filter_map(|r| r.trim_start().strip_prefix('"')).filter_map(|r| r.split('"').next()).map(|imp| path.parent().unwrap_or(Path::new("")).join(imp)).find(|p| module_of(&stem_of(p)) == module)
}

/// Included beside `dil_app.rs` (its modules are siblings).
fn registry(out: &Path, opt: &Options, modules: &[String]) -> String {
    let mut comps = String::new();
    for f in &opt.registry {
        let path = Path::new(f);
        let m = module_of(&stem_of(path));
        let Ok(text) = std::fs::read_to_string(out.join(format!("{m}.rs"))) else { continue };
        for line in text.lines() {
            let Some(name) = line.strip_prefix("impl rdil_ui::Component for ").and_then(|r| r.strip_suffix(" {")) else { continue };
            comps.push_str(&format!("    rdil_ui::registry::Entry {{ name: \"{name}\", file: {:?}, make: rdil_ui::registry::make::<{m}::{name}> }},\n", f.replace('\\', "/")));
        }
    }
    let mut globals = String::new();
    for m in modules {
        let Ok(text) = std::fs::read_to_string(out.join(format!("{m}.rs"))) else { continue };
        for line in text.lines() {
            let Some(g) = line.strip_prefix("// dil-registry: global ") else { continue };
            globals.push_str(&format!("    rdil_ui::registry::GlobalEntry {{ name: \"{g}\", props: {m}::{g}::PROPS, get: {m}::{g}::dil_prop, set: {m}::{g}::dil_set_prop }},\n"));
        }
    }
    format!("// Generated by rdilc's build glue (rdilc::build::app, Options::registry). Do not edit.\n\n/// The components a screen can be picked from, by name or by file (DIL's registry()).\npub static DIL_REGISTRY: &[rdil_ui::registry::Entry] = &[\n{comps}];\n\n/// Every `global X reflect` (DIL's globals()).\npub static DIL_GLOBALS: &[rdil_ui::registry::GlobalEntry] = &[\n{globals}];\n")
}

/// Has cargo run the build script again when a file the app may have changes. One that is not
/// there is not named: cargo takes a missing file for a changed one, and built the crate (and
/// ran its tests' programs' build) again every time. Its folder is watched then, which is
/// what making the file changes.
pub(crate) fn watch_optional(dir: &Path, name: &str) {
    let file = dir.join(name);
    println!("cargo:rerun-if-changed={}", if file.exists() { file } else { dir.to_path_buf() }.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_names() {
        // DIL's dil_variant_segment / dil_variant_label
        assert_eq!(variant_segment("lite"), "lite");
        assert_eq!(variant_segment("my-beta"), "my_beta");
        assert_eq!(variant_segment("2x"), "v2x");
        assert_eq!(variant_label("my_beta.1"), "my-beta-1");
        let dir = std::env::temp_dir().join(format!("rdilc-variant-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("WindowsManifest.full.json"), "{}").unwrap();
        assert_eq!(variant_manifest(&dir, "WindowsManifest", None), ("WindowsManifest.json".into(), false));
        assert_eq!(variant_manifest(&dir, "WindowsManifest", Some("full")), ("WindowsManifest.full.json".into(), false));
        assert_eq!(variant_manifest(&dir, "WindowsManifest", Some("lite")), ("WindowsManifest.json".into(), true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
