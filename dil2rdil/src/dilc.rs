//! dilc over the app's .dil files and every control they reach, into a folder of
//! generated C++ that libclang then reads (D77): a native body sits in its component's
//! method with `#line`s back to its .dil, and every type it names is declared.

use crate::project::App;
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Gen {
    pub dir: PathBuf,
    /// (the app's .dil, its generated .cpp)
    pub units: Vec<(PathBuf, PathBuf)>,
    pub warnings: Vec<String>,
}

/// dilc: `--dilc`, `DILC`, or the repo's build/dilc/bin/dilc.exe.
pub fn find_dilc(repo: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("DILC") {
        return Some(PathBuf::from(p));
    }
    let exe = if cfg!(windows) { "dilc.exe" } else { "dilc" };
    [repo.join("build").join("dilc").join("bin").join(exe), repo.join("build").join("dilc").join(exe)].into_iter().find(|p| p.exists())
}

fn style(app: &App) -> String {
    app.one.get("STYLE").cloned().unwrap_or_else(|| "material".into())
}

/// dilc's words for this app, as dil_app() passes them.
pub fn dilc_args(app: &App, dil_root: &Path) -> Vec<String> {
    let mut a = vec!["--namespace".into(), app.one.get("NAMESPACE").cloned().unwrap_or_else(|| "ui".into())];
    a.push("--controls".into());
    a.push(dil_root.join("controls").to_string_lossy().into_owned());
    a.push("--style".into());
    a.push(style(app));
    if app.lists.contains_key("AUDIO") || app.has("AUDIO") {
        a.extend(["--module".into(), "audio".into()]);
    }
    if app.has("SYSTEM_TRAY") {
        a.extend(["--module".into(), "tray".into()]);
    }
    if app.lists.contains_key("LINKS") || app.has("SHARE_IN") {
        a.extend(["--module".into(), "inbound".into()]);
    }
    if app.has("DYNAMIC") {
        a.extend(["--module".into(), "dynamic".into()]);
    }
    if app.has("REGEX") || app.has("REGEX_UNICODE") {
        a.push("--regex".into());
    }
    if app.has("TASKBAR_PROGRESS") {
        a.extend(["--module".into(), "taskbar".into()]);
    }
    let images: Vec<&str> = [("IMAGE_WEBP", "webp"), ("IMAGE_AVIF", "avif"), ("IMAGE_HEIC", "heic")].iter().filter(|(k, _)| app.has(k)).map(|(_, v)| *v).collect();
    if !images.is_empty() {
        a.push("--image-formats".into());
        a.push(images.join(","));
    }
    for r in app.list("REQUESTS") {
        a.push("--requests".into());
        a.push(app.path(&app.rel(r)).to_string_lossy().into_owned());
    }
    for q in app.list("QUERIES") {
        a.push("--queries".into());
        a.push(app.path(&app.rel(q)).to_string_lossy().into_owned());
    }
    if app.one.get("SQLITE").is_some_and(|s| s.eq_ignore_ascii_case("system")) {
        a.extend(["--sqlite".into(), "android".into()]);
    }
    for r in app.list("ROUTES") {
        a.push("--routes".into());
        a.push(app.path(&app.rel(r)).to_string_lossy().into_owned());
    }
    a
}

fn run(dilc: &Path, file: &Path, out: &Path, args: &[String]) -> Result<(), String> {
    let o = Command::new(dilc).arg(file).arg("-o").arg(out).args(args).arg("--debug-lines").output().map_err(|e| format!("{}: {e}", dilc.display()))?;
    if !o.status.success() {
        return Err(format!("dilc {}: {}{}", file.display(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)));
    }
    Ok(())
}

/// The `#include "x.dil.h"` lines of a generated header.
fn includes(h: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(h).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("#include \""))
        .filter_map(|l| l.strip_suffix('"'))
        .filter(|l| l.ends_with(".dil.h") || l.ends_with(".req.h") || l.ends_with(".qry.h") || l.ends_with(".nav.h"))
        .map(str::to_string)
        .collect()
}

/// Where a control's .dil is: the style's folder first, then common, then the rest.
fn find_control(dil_root: &Path, style: &str, stem: &str) -> Option<PathBuf> {
    let ctl = dil_root.join("controls");
    let name = format!("{stem}.dil");
    // The style, the styles it stands on (controls/<style>/base.txt), then common.
    let mut chain = vec![style.to_string()];
    let mut i = 0;
    while i < chain.len() && chain.len() < 8 {
        let base = std::fs::read_to_string(ctl.join(&chain[i]).join("base.txt")).unwrap_or_default();
        let base = base.split_whitespace().next().unwrap_or("").to_string();
        if !base.is_empty() && !chain.contains(&base) {
            chain.push(base);
        }
        i += 1;
    }
    let mut dirs: Vec<PathBuf> = chain.iter().map(|s| ctl.join(s)).collect();
    dirs.push(ctl.join("common"));
    if let Ok(rd) = std::fs::read_dir(&ctl) {
        let mut rest: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
        rest.sort();
        dirs.extend(rest);
    }
    dirs.into_iter().map(|d| d.join(&name)).find(|p| p.exists())
}

pub fn generate(app: &App, dilc: &Path, dil_root: &Path, out: &Path) -> Result<Gen, String> {
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let args = dilc_args(app, dil_root);
    let mut g = Gen { dir: out.to_path_buf(), units: Vec::new(), warnings: Vec::new() };
    let mut done: BTreeSet<String> = BTreeSet::new();
    let mut todo: VecDeque<String> = VecDeque::new();
    // the app's own, then its .req/.qry/.nav (dilc writes their headers too)
    for f in app.list("REQUESTS").iter().chain(app.list("QUERIES")).chain(app.list("ROUTES")) {
        let p = app.path(&app.rel(f));
        let mut extra: Vec<String> = Vec::new();
        if f.ends_with(".nav") {
            extra.extend(["--namespace".into(), app.one.get("NAMESPACE").cloned().unwrap_or_else(|| "ui".into())]);
        }
        if let Err(e) = run(dilc, &p, out, &extra) {
            g.warnings.push(e);
        }
        done.insert(p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    }
    for f in app.list("DIL") {
        let p = app.path(&app.rel(f));
        run(dilc, &p, out, &args)?;
        let stem = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        done.insert(stem.trim_end_matches(".dil").to_string());
        let cpp = out.join(format!("{stem}.cpp"));
        todo.extend(includes(&out.join(format!("{stem}.h"))));
        g.units.push((p, cpp));
    }
    let st = style(app);
    while let Some(inc) = todo.pop_front() {
        let stem = inc.trim_end_matches(".dil.h").to_string();
        if !inc.ends_with(".dil.h") || !done.insert(stem.clone()) {
            continue;
        }
        let Some(src) = find_control(dil_root, &st, &stem) else {
            g.warnings.push(format!("no control {stem}.dil for {inc}"));
            continue;
        };
        if let Err(e) = run(dilc, &src, out, &args) {
            g.warnings.push(e);
            continue;
        }
        todo.extend(includes(&out.join(&inc)));
    }
    Ok(g)
}
