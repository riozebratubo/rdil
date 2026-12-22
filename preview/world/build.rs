// The previewed app's .dil files and the preview's panel, compiled with the reflection the
// inspector reads (--hooks) and the registry a screen is picked from (DIL's
// dil_add_preview() and its nested ui_reload build).
//
// What to compile comes from the environment, which tools/preview.ps1 sets and the
// preview's shell passes on to every rebuild:
//
//   RDIL_PREVIEW_FILES          the app's .dil files, '|' between them (absolute paths)
//   RDIL_PREVIEW_STYLE          the controls' style (default material)
//   RDIL_PREVIEW_MODULES        opt-in element sets, '|' between them
//   RDIL_PREVIEW_ACCESSIBILITY  "1": Accessible.* kept (the app said ACCESSIBILITY)
//   RDIL_PREVIEW_REQUESTS       the app's .req files, '|' between them (DIL's REQUESTS)
//   RDIL_PREVIEW_QUERIES        the app's .qry files, '|' between them (DIL's QUERIES)
//   RDIL_PREVIEW_ROUTES         the app's .nav files, '|' between them (DIL's ROUTES)
//   RDIL_PREVIEW_RUST           the app's own Rust modules, `name=path` '|' between them: what
//                               its main.rs declares, which its native bodies call
//                               (crate::name), as DIL's preview links the app's C++
//   RDIL_PREVIEW_SQLITE_SYSTEM  "1": the app runs on Android's own SQLite (SQLITE system):
//                               its .qry files are checked against 3.22 (--sqlite android)
//
// With none of them, rdil's samples/blank.

use std::path::Path;

fn list(var: &str) -> Vec<String> {
    println!("cargo:rerun-if-env-changed={var}");
    std::env::var(var).unwrap_or_default().split('|').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=preview_panel.dil");
    let here = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it");
    let mut files = list("RDIL_PREVIEW_FILES");
    if files.is_empty() {
        files.push(Path::new(&here).join("../../samples/blank/blank.dil").to_string_lossy().replace('\\', "/"));
    }
    let style = list("RDIL_PREVIEW_STYLE").into_iter().next().unwrap_or_default();
    let modules = list("RDIL_PREVIEW_MODULES");
    let accessibility = list("RDIL_PREVIEW_ACCESSIBILITY").first().is_some_and(|v| v == "1");
    let requests = list("RDIL_PREVIEW_REQUESTS");
    let queries = list("RDIL_PREVIEW_QUERIES");
    let routes = list("RDIL_PREVIEW_ROUTES");
    let sqlite_android = list("RDIL_PREVIEW_SQLITE_SYSTEM").first().is_some_and(|v| v == "1");

    let panel = Path::new(&here).join("preview_panel.dil").to_string_lossy().replace('\\', "/");
    let mut all: Vec<&str> = files.iter().map(String::as_str).collect();
    all.push(&panel);
    // the layout editor's canvas (a Host): only for an app with the dynamic module, as
    // DIL's preview compiles layout_canvas.dil only for DYNAMIC
    println!("cargo:rerun-if-changed=layout_canvas.dil");
    println!("cargo::rustc-check-cfg=cfg(rdil_dynamic)");
    let canvas = Path::new(&here).join("layout_canvas.dil").to_string_lossy().replace('\\', "/");
    if modules.iter().any(|m| m == "dynamic") {
        all.push(&canvas);
        println!("cargo:rustc-cfg=rdil_dynamic");
    }
    rdilc::build::app(&all, &rdilc::build::Options { hooks: true, style, modules, accessibility, registry: files.clone(), requests, queries, routes, sqlite_android, ..Default::default() });

    // What the preview looks in for an Image's run-time source (each file's folder, as
    // DIL's DIL_PREVIEW_ASSETS), and which files it watches.
    let out = std::env::var("OUT_DIR").expect("cargo sets it");
    let mut dirs: Vec<String> = files.iter().filter_map(|f| Path::new(f).parent().map(|p| p.to_string_lossy().replace('\\', "/"))).collect();
    dirs.dedup();
    let text = format!(
        "/// The folders of the app's .dil files: where an Image's run-time source is looked for.\npub const ASSET_ROOTS: &[&str] = &{dirs:?};\n\n/// The app's .dil files, as the build was given them.\npub const APP_FILES: &[&str] = &{files:?};\n"
    );
    std::fs::write(Path::new(&out).join("preview_app.rs"), text).expect("OUT_DIR is writable");

    // The app's own modules, at the crate root where its native bodies look for them.
    let mut mods = String::new();
    for entry in list("RDIL_PREVIEW_RUST") {
        let Some((name, path)) = entry.split_once('=') else { continue };
        println!("cargo:rerun-if-changed={path}");
        mods.push_str(&format!("#[allow(dead_code, unused, clippy::all)]\n#[path = {path:?}]\npub mod {name};\n"));
    }
    std::fs::write(Path::new(&out).join("preview_rust.rs"), mods).expect("OUT_DIR is writable");
}
