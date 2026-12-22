//! rdbg's engine (DIL's dil/debugger/src/dildbg_engine.cpp, for rdil apps): what the Dbg
//! global's functions call.
//!
//! Everything runs on the frame thread: the functions are called from handlers, and the
//! engine's own callbacks -- a build's output, rdil-dap's messages, adb's answers -- are
//! posted there. The engine publishes what the screen shows by setting Dbg's properties
//! (`Dbg::set_*`), and that is the only way it talks to the screen.
//!
//! A run is: `cargo build -p <package> --profile rdbg` (the desktop), or build.ps1
//! -Debug (Android); then rdil-dap, which runs lldb-dap and speaks .dil lines, launched on
//! the program or attached to it (Android: DIL's recipe, lldb-server under run-as). The
//! live inspector and hot reload talk to the server a debug build runs (rdil_ui::inspect,
//! DIL's dil/debug/dil_inspect.cpp) through crate::inspect.

use crate::code_view::CodeLine;
use crate::dap::{obj, Client};
use crate::rdbg::{BreakRow, Dbg, FileNode, FrameRow, LogLine, ThreadRow, VarNode, WatchRow};
use rdil_json::Value;
use rdil_core::post::PostHost;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const IDLE: i32 = 0;
const BUILDING: i32 = 1;
const STARTING: i32 = 2;
const RUNNING: i32 = 3;
const STOPPED: i32 = 4;
const ENDED: i32 = 5;

#[derive(Clone, Debug)]
struct Bp {
    path: String,
    line: i32,
    verified: bool,
}

#[derive(Clone, Debug, Default)]
struct Frame {
    id: i64,
    name: String,
    path: String,
    line: i32,
    dil: bool,
}

#[derive(Clone, Debug, Default)]
struct VNode {
    name: String,
    value: String,
    ty: String,
    key: String,
    reference: i64,
    loaded: bool,
    children: Vec<VNode>,
}

#[derive(Default)]
struct Engine {
    rust: PathBuf,
    rdil_dap: String,
    lldb: String,
    adb: String,

    project: String,
    project_name: String,
    package: String,
    bin: String,
    target_dir: PathBuf,
    recent: Vec<String>,

    file_path: String,
    file_lines: Vec<String>,
    current_line: i32,
    selected_line: i32,
    reveal_serial: i32,
    stop_serial: i32,

    breakpoints: Vec<Bp>,
    changes: Vec<String>,

    platform: i32,
    devices: Vec<(String, String)>,
    device: i32,
    skip_build: bool,
    just_my_code: bool,

    state: i32,
    dap: Option<Client>,
    configured: bool,
    thread: i64,
    frames: Vec<Frame>,
    shown_frames: Vec<usize>,
    frame_index: i32,
    vars: Vec<VNode>,
    watches: Vec<(String, String, bool)>,
    console: Vec<LogLine>,
    output: Vec<LogLine>,
    console_serial: i32,
    output_serial: i32,

    build: Option<std::process::Child>,
    exe: String,
    apk: String,
    android_package: String,
    android_pid: i32,
    server: Option<std::process::Child>,
    logcat: Option<std::process::Child>,
    restart_pending: bool,
    /// the desktop app's process (lldb-dap's `process` event), 0 not yet
    app_pid: i64,
    /// --inspect-check / --reload-check: nothing is saved to rdbg's settings
    checking: bool,
}

thread_local! {
    static E: RefCell<Engine> = RefCell::new(Engine { just_my_code: true, frame_index: -1, ..Engine::default() });
}

fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> R {
    E.with(|e| f(&mut e.borrow_mut()))
}

// ---- publishing -------------------------------------------------------------------------

fn set_state(cx: &mut Cx, st: i32, status: &str) {
    // the app is up: the inspector's connection
    if st == RUNNING && !matches!(with(|e| e.state), RUNNING | STOPPED) {
        rdil_core::timer::after(cx, 0.0, insp_start);
    }
    with(|e| e.state = st);
    Dbg::set_state(cx, st);
    Dbg::set_status(cx, status.to_string());
}

fn status(cx: &mut Cx, s: &str) {
    Dbg::set_status(cx, s.to_string());
}

fn log_to(cx: &mut Cx, text: &str, kind: i32, console: bool) {
    let (list, serial) = with(|e| {
        let (list, serial) = if console { (&mut e.console, &mut e.console_serial) } else { (&mut e.output, &mut e.output_serial) };
        for l in text.split('\n') {
            let l = l.strip_suffix('\r').unwrap_or(l);
            if l.is_empty() {
                continue;
            }
            list.push(LogLine { text: l.to_string(), kind });
        }
        // a long session keeps its last lines
        if list.len() > 4000 {
            let cut = list.len() - 4000;
            list.drain(..cut);
        }
        *serial += 1;
        (list.clone(), *serial)
    });
    if console {
        Dbg::set_console(cx, list);
        Dbg::set_console_serial(cx, serial);
    } else {
        Dbg::set_output(cx, list);
        Dbg::set_output_serial(cx, serial);
    }
}

fn log_console(cx: &mut Cx, t: &str, kind: i32) {
    log_to(cx, t, kind, true);
}

fn log_output(cx: &mut Cx, t: &str, kind: i32) {
    log_to(cx, t, kind, false);
}

fn note(cx: &mut Cx, t: &str) {
    log_output(cx, t, 3);
}

fn key(p: &str) -> String {
    rdil_dap::dilmap::key(p)
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn publish_markers(cx: &mut Cx) {
    let (markers, hollow, rows) = with(|e| {
        let here = key(&e.file_path);
        let mut m = Vec::new();
        let mut h = Vec::new();
        for b in &e.breakpoints {
            if key(&b.path) == here {
                if b.verified || e.dap.is_none() {
                    m.push(b.line);
                } else {
                    h.push(b.line);
                }
            }
        }
        let mut rows: Vec<BreakRow> = e
            .breakpoints
            .iter()
            .map(|b| BreakRow {
                path: b.path.clone(),
                file: file_name(&b.path),
                line: b.line,
                verified: b.verified || e.dap.is_none(),
                text: std::fs::read_to_string(&b.path).ok().and_then(|t| t.lines().nth((b.line - 1).max(0) as usize).map(|l| l.trim().to_string())).unwrap_or_default(),
            })
            .collect();
        for c in &e.changes {
            rows.push(BreakRow { path: String::new(), file: c.clone(), line: 0, verified: e.dap.is_some(), text: "when it changes".into() });
        }
        (m, h, rows)
    });
    Dbg::set_markers(cx, markers);
    Dbg::set_hollow(cx, hollow);
    Dbg::set_breakpoints(cx, rows);
}

fn dark_theme(cx: &Cx) -> bool {
    rdil_ui::screen::metrics(cx).dark
}

fn publish_code(cx: &mut Cx, text: &str) {
    let dark = dark_theme(cx);
    let lines: Vec<CodeLine> = crate::highlight::lines(text, dark);
    with(|e| e.file_lines = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect());
    Dbg::set_lines(cx, lines);
}

fn reveal(cx: &mut Cx, line: i32) {
    let serial = with(|e| {
        e.reveal_serial += 1;
        e.reveal_serial
    });
    Dbg::set_reveal_line(cx, line);
    Dbg::set_reveal_serial(cx, serial);
}

fn publish_vars(cx: &mut Cx) {
    fn rows(v: &[VNode]) -> Vec<VarNode> {
        v.iter()
            .map(|n| VarNode { name: n.name.clone(), value: n.value.clone(), r#type: n.ty.clone(), key: n.key.clone(), r#ref: n.reference as i32, children: rows(&n.children) })
            .collect()
    }
    let v = with(|e| rows(&e.vars));
    Dbg::set_variables(cx, v);
}

fn publish_watches(cx: &mut Cx) {
    let w = with(|e| e.watches.iter().map(|(x, v, f)| WatchRow { expr: x.clone(), value: v.clone(), failed: *f }).collect());
    Dbg::set_watches(cx, w);
}

fn publish_frames(cx: &mut Cx) {
    let (rows, index) = with(|e| {
        let mine = e.just_my_code && e.frames.iter().any(|f| f.dil);
        e.shown_frames = (0..e.frames.len()).filter(|&i| !mine || e.frames[i].dil || i == 0).collect();
        let rows: Vec<FrameRow> = e
            .shown_frames
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let f = &e.frames[i];
                FrameRow { name: f.name.clone(), location: format!("{}:{}", file_name(&f.path), f.line), path: f.path.clone(), line: f.line, dil: f.dil, current: k == 0 }
            })
            .collect();
        (rows, e.frame_index)
    });
    Dbg::set_frames(cx, rows);
    Dbg::set_frame_index(cx, index);
}

fn clear_stop_views(cx: &mut Cx) {
    with(|e| {
        e.frames.clear();
        e.shown_frames.clear();
        e.vars.clear();
        e.frame_index = -1;
        e.current_line = 0;
        e.selected_line = 0;
    });
    Dbg::set_current_line(cx, 0);
    Dbg::set_selected_line(cx, 0);
    publish_frames(cx);
    publish_vars(cx);
    Dbg::set_threads(cx, Vec::new());
}

// ---- the project ------------------------------------------------------------------------

fn settings_key(p: &str) -> String {
    format!("rdbg.project.{}", key(p))
}

fn save_project(cx: &mut Cx) {
    if with(|e| e.checking) {
        return;
    }
    let (project, bps, changes, watches) = with(|e| {
        (e.project.clone(), e.breakpoints.iter().map(|b| format!("{}|{}", b.path, b.line)).collect::<Vec<_>>().join("\n"), e.changes.join("\n"), e.watches.iter().map(|w| w.0.clone()).collect::<Vec<_>>().join("\n"))
    });
    if project.is_empty() {
        return;
    }
    let k = settings_key(&project);
    rdil_ui::settings::set_string(cx, &format!("{k}.breakpoints"), &bps);
    rdil_ui::settings::set_string(cx, &format!("{k}.changes"), &changes);
    rdil_ui::settings::set_string(cx, &format!("{k}.watches"), &watches);
    let hot = insp(|i| i.hot);
    rdil_ui::settings::set_string(cx, &format!("{k}.hotReload"), if hot { "1" } else { "" });
}

fn save_recent(cx: &mut Cx) {
    let recent = with(|e| e.recent.clone());
    if with(|e| e.checking) {
        Dbg::set_recent(cx, recent);
        return;
    }
    rdil_ui::settings::set_string(cx, "rdbg.recent", &recent.join("\n"));
    rdil_ui::settings::set_string(cx, "rdbg.last", recent.first().map_or("", |s| s.as_str()));
    Dbg::set_recent(cx, recent);
}

/// The package and program a project builds, from its Cargo.toml.
fn read_package(dir: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    let mut section = String::new();
    let (mut pkg, mut bin) = (None, None);
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line.to_string();
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == "name" {
                let v = v.trim().trim_matches('"').to_string();
                if section == "[package]" && pkg.is_none() {
                    pkg = Some(v);
                } else if section == "[[bin]]" && bin.is_none() {
                    bin = Some(v);
                }
            }
    }
    let pkg = pkg?;
    Some((pkg.clone(), bin.unwrap_or(pkg)))
}

fn list_files(dir: &Path, depth: u32) -> Vec<FileNode> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| (!e.path().is_dir(), e.file_name().to_ascii_lowercase()));
    for e in entries {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            if depth > 6 || matches!(name.as_str(), "target" | "out" | "build" | "node_modules") {
                continue;
            }
            let kids = list_files(&p, depth + 1);
            if !kids.is_empty() {
                out.push(FileNode { name, path: p.to_string_lossy().replace('\\', "/"), is_dir: true, children: kids });
            }
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("dil" | "req" | "qry" | "nav" | "rs")) {
            out.push(FileNode { name, path: p.to_string_lossy().replace('\\', "/"), is_dir: false, children: Vec::new() });
        }
    }
    out
}

/// The target folder cargo builds the project into.
/// For an app outside rdil's workspace (it names rdil by version, D76): the cargo arguments
/// that build it against the rdil its Manifest.json asks for, as build.ps1's, and the target
/// folder that config builds into. Empty arguments for a member of the workspace.
fn rdil_use(dir: &Path) -> Result<(Vec<String>, Option<PathBuf>), String> {
    let place = rdil_install::Place::new(None, None)?;
    let u = rdil_install::use_app(&place, dir, false, None)?;
    if u.member {
        return Ok((Vec::new(), None));
    }
    // (plain paths: a C compiler cannot open a \\?\ one)
    let target = rdil_install::slash(&u.target);
    let mut a = vec!["--manifest-path".to_string(), rdil_install::slash(&u.manifest), "--target-dir".to_string(), target.clone()];
    if let Some(c) = &u.config {
        a.push("--config".to_string());
        a.push(rdil_install::slash(c));
    }
    Ok((a, Some(PathBuf::from(target))))
}

fn target_dir(dir: &Path) -> PathBuf {
    if let Ok((_, Some(t))) = rdil_use(dir) {
        return t;
    }
    let out = Command::new("cargo").args(["metadata", "--format-version", "1", "--no-deps"]).current_dir(dir).stderr(Stdio::null()).output();
    if let Ok(out) = out
        && let Ok(v) = rdil_json::parse(&String::from_utf8_lossy(&out.stdout)) {
            let t = v.get("target_directory").to_str("");
            if !t.is_empty() {
                return PathBuf::from(t);
            }
        }
    dir.join("target")
}

fn open_project_now(cx: &mut Cx, path: &str) {
    let dir = PathBuf::from(path);
    let Some((pkg, bin)) = read_package(&dir) else {
        status(cx, &format!("{path} has no Cargo.toml with a package: an rdil project is a crate whose build.rs calls rdilc's build"));
        return;
    };
    save_project(cx);
    let path = dir.to_string_lossy().replace('\\', "/");
    let target = target_dir(&dir);
    let files = list_files(&dir, 0);
    with(|e| {
        e.project = path.clone();
        e.project_name = file_name(&path);
        e.package = pkg.clone();
        e.bin = bin;
        e.target_dir = target;
        e.recent.retain(|r| key(r) != key(&path));
        e.recent.insert(0, path.clone());
        e.recent.truncate(10);
        e.breakpoints.clear();
        e.changes.clear();
        e.watches.clear();
    });
    let k = settings_key(&path);
    let bps = rdil_ui::settings::get_string(cx, &format!("{k}.breakpoints"), "");
    let changes = rdil_ui::settings::get_string(cx, &format!("{k}.changes"), "");
    let watches = rdil_ui::settings::get_string(cx, &format!("{k}.watches"), "");
    // Reload on save, turned on after the project is open
    let hot = rdil_ui::settings::get_string(cx, &format!("{k}.hotReload"), "") == "1";
    rdil_core::timer::after(cx, 0.0, move |cx| set_hot_reload(cx, hot));
    with(|e| {
        for l in bps.lines() {
            if let Some((p, n)) = l.rsplit_once('|')
                && let Ok(n) = n.parse() {
                    e.breakpoints.push(Bp { path: p.to_string(), line: n, verified: false });
                }
        }
        e.changes = changes.lines().filter(|l| !l.is_empty()).map(String::from).collect();
        e.watches = watches.lines().filter(|l| !l.is_empty()).map(|w| (w.to_string(), String::new(), true)).collect();
    });
    Dbg::set_project(cx, path.clone());
    Dbg::set_project_name(cx, file_name(&path));
    Dbg::set_files(cx, files);
    save_recent(cx);
    publish_markers(cx);
    publish_watches(cx);
    // the first .dil, so there is something to look at
    let first = first_dil(&dir);
    if let Some(f) = first {
        open_file(cx, f, 0);
    }
    set_state(cx, IDLE, &format!("{} ({pkg}): Run builds it with debug info and starts it under the debugger.", file_name(&path)));
}

fn first_dil(dir: &Path) -> Option<String> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "dil")).collect();
    v.sort();
    v.first().map(|p| p.to_string_lossy().replace('\\', "/"))
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

fn find_tools() {
    let rust = rdil_dap::rust_dir(&exe_dir()).or_else(|| std::env::current_dir().ok().and_then(|d| rdil_dap::rust_dir(&d))).unwrap_or_default();
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let mut dap = String::new();
    for c in [exe_dir().join(format!("rdil-dap{exe}")), rust.join("target").join("debug").join(format!("rdil-dap{exe}")), rust.join("target").join("release").join(format!("rdil-dap{exe}"))] {
        if c.exists() {
            dap = c.to_string_lossy().into_owned();
            break;
        }
    }
    if dap.is_empty() {
        dap = std::env::var("RDBG_DAP").unwrap_or_default();
    }
    let lldb = rdil_dap::find_lldb_dap().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let sdk = std::env::var("ANDROID_SDK_ROOT").or_else(|_| std::env::var("ANDROID_HOME")).unwrap_or_else(|_| std::env::var("LOCALAPPDATA").map(|l| format!("{l}/Android/Sdk")).unwrap_or_default());
    let adb = Path::new(&sdk).join("platform-tools").join(format!("adb{exe}"));
    with(|e| {
        e.rust = rust;
        e.rdil_dap = dap;
        e.lldb = lldb;
        e.adb = if adb.exists() { adb.to_string_lossy().into_owned() } else { String::new() };
    });
}

// ---- the public functions (what Dbg's functions call) ---------------------------------

pub fn start(cx: &mut Cx) {
    find_tools();
    let (lldb, dap) = with(|e| (e.lldb.clone(), e.rdil_dap.clone()));
    Dbg::set_lldb(cx, lldb.clone());
    Dbg::set_host_name(cx, (if cfg!(windows) { "Windows" } else if cfg!(target_os = "macos") { "macOS" } else { "Linux" }).to_string());
    let recent: Vec<String> = rdil_ui::settings::get_string(cx, "rdbg.recent", "").lines().filter(|l| !l.is_empty()).map(String::from).collect();
    with(|e| e.recent = recent.clone());
    Dbg::set_recent(cx, recent);
    let jmc = rdil_ui::settings::get_bool(cx, "rdbg.justMyCode", true);
    with(|e| e.just_my_code = jmc);
    Dbg::set_just_my_code(cx, jmc);
    insp_wire();
    if inspect_check(cx) || reload_check(cx) {
        return;
    }
    // a project named on the command line, else the last one
    let arg = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let last = rdil_ui::settings::get_string(cx, "rdbg.last", "");
    if let Some(p) = arg.or((!last.is_empty()).then_some(last)) {
        open_project_now(cx, &p);
    } else if lldb.is_empty() {
        status(cx, "Open a project to begin. (No lldb-dap found: run tools/dil-debugger/fetch_llvm.sh in the repository.)");
    } else if dap.is_empty() {
        status(cx, "Open a project to begin. (No rdil-dap found: cargo build -p rdil-dap in rdil's folder.)");
    }
    for a in std::env::args() {
        if let Some(l) = a.strip_prefix("--break=")
            && let Some((f, n)) = l.rsplit_once(':') {
                open_file(cx, f.to_string(), 0);
                if let Ok(n) = n.parse() {
                    toggle_breakpoint(cx, n);
                }
            }
    }
    if std::env::args().any(|a| a == "--run") {
        run(cx);
    }
}

pub fn open_project(cx: &mut Cx, path: String) {
    if !path.is_empty() {
        open_project_now(cx, &path);
    }
}

pub fn open_file(cx: &mut Cx, path: String, reveal_line: i32) {
    let Ok(text) = std::fs::read(&path) else {
        status(cx, &format!("cannot read {path}"));
        return;
    };
    let text = String::from_utf8_lossy(&text).into_owned();
    let path = path.replace('\\', "/");
    with(|e| e.file_path = path.clone());
    Dbg::set_file_path(cx, path.clone());
    Dbg::set_file_name(cx, file_name(&path));
    publish_code(cx, &text);
    // the arrow and the selected frame's line, in this file only
    let (cur, sel) = with(|e| {
        let here = key(&path);
        let top = e.shown_frames.first().map(|&i| &e.frames[i]);
        let cur = top.filter(|f| key(&f.path) == here).map_or(0, |f| f.line);
        let sel = (e.frame_index > 0).then(|| e.shown_frames.get(e.frame_index as usize).map(|&i| &e.frames[i])).flatten().filter(|f| key(&f.path) == here).map_or(0, |f| f.line);
        (cur, sel)
    });
    Dbg::set_current_line(cx, cur);
    Dbg::set_selected_line(cx, sel);
    publish_markers(cx);
    if reveal_line > 0 {
        reveal(cx, reveal_line);
    }
}

pub fn toggle_breakpoint(cx: &mut Cx, line: i32) {
    let path = with(|e| e.file_path.clone());
    if path.is_empty() || line <= 0 {
        return;
    }
    with(|e| {
        let here = key(&path);
        if let Some(i) = e.breakpoints.iter().position(|b| key(&b.path) == here && b.line == line) {
            e.breakpoints.remove(i);
        } else {
            e.breakpoints.push(Bp { path: path.clone(), line, verified: false });
        }
    });
    save_project(cx);
    publish_markers(cx);
    send_breakpoints_for(cx, &path);
}

pub fn remove_breakpoint(cx: &mut Cx, index: i32) {
    let n = with(|e| e.breakpoints.len()) as i32;
    if index < n {
        let path = with(|e| e.breakpoints.remove(index as usize).path);
        save_project(cx);
        publish_markers(cx);
        send_breakpoints_for(cx, &path);
    } else if index - n < with(|e| e.changes.len()) as i32 {
        with(|e| e.changes.remove((index - n) as usize));
        save_project(cx);
        publish_markers(cx);
        send_function_breakpoints(cx);
    }
}

pub fn show_breakpoint(cx: &mut Cx, index: i32) {
    let b = with(|e| e.breakpoints.get(index as usize).cloned());
    if let Some(b) = b {
        open_file(cx, b.path, b.line);
    }
}

pub fn clear_breakpoints(cx: &mut Cx) {
    let files: Vec<String> = with(|e| {
        let mut f: Vec<String> = e.breakpoints.iter().map(|b| b.path.clone()).collect();
        f.dedup();
        e.breakpoints.clear();
        e.changes.clear();
        f
    });
    save_project(cx);
    publish_markers(cx);
    for f in files {
        send_breakpoints_for(cx, &f);
    }
    send_function_breakpoints(cx);
}

/// A breakpoint on a property's change: `Component.property`, on its setter.
pub fn break_on_change(cx: &mut Cx, what: String) {
    let what = what.trim().to_string();
    if !what.contains('.') {
        status(cx, "Name it as Component.property");
        return;
    }
    with(|e| {
        if !e.changes.contains(&what) {
            e.changes.push(what.clone());
        }
    });
    save_project(cx);
    publish_markers(cx);
    send_function_breakpoints(cx);
}

pub fn set_platform(cx: &mut Cx, p: i32) {
    with(|e| e.platform = p);
    Dbg::set_platform(cx, p);
    if p == 1 {
        refresh_devices(cx);
    }
}

pub fn set_device(cx: &mut Cx, i: i32) {
    with(|e| e.device = i);
    Dbg::set_device_index(cx, i);
}

pub fn refresh_devices(cx: &mut Cx) {
    let adb = with(|e| e.adb.clone());
    if adb.is_empty() {
        status(cx, "adb was not found (set ANDROID_HOME)");
        return;
    }
    let out = Command::new(&adb).args(["devices", "-l"]).stderr(Stdio::null()).output();
    let mut devs = Vec::new();
    if let Ok(out) = out {
        for l in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
            let mut w = l.split_whitespace();
            let (Some(serial), Some(state)) = (w.next(), w.next()) else { continue };
            if state != "device" {
                continue;
            }
            let model = l.split_whitespace().find_map(|x| x.strip_prefix("model:")).unwrap_or("").replace('_', " ");
            devs.push((serial.to_string(), format!("{model}  {serial}")));
        }
    }
    let labels: Vec<String> = devs.iter().map(|d| d.1.clone()).collect();
    with(|e| {
        e.devices = devs;
        if e.device as usize >= e.devices.len() {
            e.device = 0;
        }
    });
    Dbg::set_devices(cx, labels);
}

pub fn set_skip_build(cx: &mut Cx, on: bool) {
    with(|e| e.skip_build = on);
    Dbg::set_skip_build(cx, on);
}

pub fn set_just_my_code(cx: &mut Cx, on: bool) {
    with(|e| e.just_my_code = on);
    Dbg::set_just_my_code(cx, on);
    rdil_ui::settings::set_bool(cx, "rdbg.justMyCode", on);
    publish_frames(cx);
}

pub fn run(cx: &mut Cx) {
    let (project, state, skip) = with(|e| (e.project.clone(), e.state, e.skip_build));
    if project.is_empty() {
        status(cx, "Open a project first.");
        return;
    }
    if state != IDLE && state != ENDED {
        return;
    }
    with(|e| {
        e.output.clear();
        e.console.clear();
    });
    log_output(cx, "", 0);
    if skip {
        after_build(cx, false);
    } else {
        build_then(cx, false);
    }
}

pub fn attach(cx: &mut Cx) {
    let (project, state) = with(|e| (e.project.clone(), e.state));
    if project.is_empty() || (state != IDLE && state != ENDED) {
        return;
    }
    after_build(cx, true);
}

fn thread_args() -> Value {
    obj(&[("threadId", with(|e| e.thread).into())])
}

pub fn resume(cx: &mut Cx) {
    if with(|e| e.state) != STOPPED {
        return;
    }
    request(cx, "continue", thread_args(), |_, _| {});
    set_state(cx, RUNNING, "Running");
    clear_stop_views(cx);
}

pub fn pause(cx: &mut Cx) {
    if with(|e| e.state) == RUNNING {
        request(cx, "pause", thread_args(), |_, _| {});
    }
}

fn step(cx: &mut Cx, command: &str) {
    if with(|e| e.state) != STOPPED {
        return;
    }
    request(cx, command, thread_args(), |_, _| {});
    set_state(cx, RUNNING, "Stepping…");
}

pub fn step_over(cx: &mut Cx) {
    step(cx, "next");
}

pub fn step_in(cx: &mut Cx) {
    step(cx, "stepIn");
}

pub fn step_out(cx: &mut Cx) {
    step(cx, "stepOut");
}

pub fn stop(cx: &mut Cx) {
    let st = with(|e| e.state);
    if st == BUILDING {
        with(|e| {
            if let Some(b) = &mut e.build {
                let _ = b.kill();
            }
            e.build = None;
        });
        set_state(cx, ENDED, "The build was stopped.");
        return;
    }
    if with(|e| e.dap.is_some()) {
        let android = with(|e| e.platform == 1);
        request(cx, "disconnect", obj(&[("terminateDebuggee", (!android).into())]), |cx, _| end_session(cx, "Stopped."));
    } else {
        end_session(cx, "Stopped.");
    }
}

pub fn restart(cx: &mut Cx) {
    if with(|e| e.dap.is_none()) {
        return;
    }
    with(|e| e.restart_pending = true);
    stop(cx);
}

pub fn select_frame(cx: &mut Cx, index: i32) {
    load_frame(cx, index);
}

pub fn select_thread(cx: &mut Cx, id: i32) {
    with(|e| e.thread = id as i64);
    fetch_stop(cx);
}

pub fn expand_variable(cx: &mut Cx, key: String) {
    fetch_children(cx, key);
}

pub fn add_watch(cx: &mut Cx, expr: String) {
    with(|e| e.watches.push((expr, String::new(), true)));
    save_project(cx);
    refresh_watches(cx);
}

pub fn remove_watch(cx: &mut Cx, index: i32) {
    with(|e| {
        if (index as usize) < e.watches.len() {
            e.watches.remove(index as usize);
        }
    });
    save_project(cx);
    publish_watches(cx);
}

pub fn evaluate(cx: &mut Cx, expr: String) {
    log_console(cx, &format!("> {expr}"), 2);
    if with(|e| e.dap.is_none()) {
        log_console(cx, "no session", 1);
        return;
    }
    let frame = current_frame_id();
    let mut a = obj(&[("expression", expr.as_str().into()), ("context", "repl".into())]);
    if let Some(f) = frame {
        a.set("frameId", f.into());
    }
    request(cx, "evaluate", a, |cx, r| {
        if r.get("success").to_bool(false) {
            let v = r.get("body").get("result").to_str("").to_string();
            log_console(cx, &v, 0);
        } else {
            let m = r.get("message").to_str("").to_string();
            log_console(cx, &m, 1);
        }
    });
}

pub fn open_in_editor(cx: &mut Cx) {
    let (path, line) = with(|e| (e.file_path.clone(), if e.current_line > 0 { e.current_line } else { 1 }));
    if path.is_empty() {
        return;
    }
    if Command::new("zed").arg(format!("{path}:{line}")).spawn().is_err() {
        status(cx, "zed was not found on PATH");
    }
}

pub fn clear_output(cx: &mut Cx) {
    with(|e| e.output.clear());
    log_output(cx, "", 0);
}

// ---- the live inspector and hot reload (D88) -----------------------
//
// A debug build runs an inspector server (rdil_ui::inspect). Once the app is running rdbg
// connects to it -- 127.0.0.1 on the desktop, through `adb forward` to the app's abstract
// socket on a phone -- and the Inspector tab reads the element tree and properties, writes
// a property, picks an element by tapping it, and shows what the frame counted.
//
// Hot reload is a state-kept restart: every property the screen's components can be given
// is taken over the connection, the app is stopped, built again and started under the
// debugger, and the properties are given back once it answers. On save of a .dil (when
// "Reload on save" is on) or the Reload button.

#[derive(Default)]
struct Insp {
    connecting: bool,
    tries: i32,
    selected: String,
    hot: bool,
    reload_pending: bool,
    reload_state: Option<Value>,
    watch: Option<rdil_core::timer::TimerHandle>,
    /// .dil path -> its last write
    stamps: std::collections::BTreeMap<String, u128>,
}

thread_local! {
    static INSP: RefCell<Insp> = RefCell::new(Insp::default());
}

fn insp<R>(f: impl FnOnce(&mut Insp) -> R) -> R {
    INSP.with(|i| f(&mut i.borrow_mut()))
}

fn insp_node(n: &Value) -> crate::rdbg::InspNode {
    let mut label = n.get("kind").to_str("").to_string();
    if n.has("id") {
        label += &format!("  #{}", n.get("id").to_str(""));
    }
    let t = n.get("text").to_str("");
    if !t.is_empty() {
        let t: String = if t.chars().count() > 40 { t.chars().take(37).collect::<String>() + "..." } else { t.to_string() };
        label += &format!("  \"{t}\"");
    }
    crate::rdbg::InspNode { label, node: n.get("node").to_str("").to_string(), visible: n.get("visible").to_bool(true), children: n.get("children").elements().iter().map(insp_node).collect() }
}

fn insp_publish_props(cx: &mut Cx, props: &Value) {
    let rows = props
        .elements()
        .iter()
        .map(|p| {
            let v = p.get("value");
            crate::rdbg::InspProp { name: p.get("name").to_str("").to_string(), r#type: p.get("type").to_str("").to_string(), value: if v.is_string() { v.str().to_string() } else { v.dump() }, editable: p.get("editable").to_bool(false), from: p.get("from").to_str("").to_string() }
        })
        .collect();
    Dbg::set_insp_props(cx, rows);
}

fn op(name: &str) -> Value {
    let mut r = rdil_json::object();
    r.set("op", name.into());
    r
}

fn insp_restore_if_pending(cx: &mut Cx) {
    let Some(state) = insp(|i| i.reload_state.take()) else { return };
    let mut req = op("restore");
    req.set("state", state);
    crate::inspect::request(
        cx,
        req,
        Some(Box::new(|cx, r| {
            let x = r.get("result");
            note(cx, &format!("hot reload: {} properties put back, {} renamed or retyped since (they start fresh)", x.get("restored").to_int(0), x.get("dropped").to_int(0)));
        })),
    );
}

fn insp_connected(cx: &mut Cx) {
    insp(|i| i.connecting = false);
    Dbg::set_insp_connected(cx, true);
    note(cx, "inspector connected");
    insp_restore_if_pending(cx);
    inspect_refresh(cx);
}

fn insp_connect_done(cx: &mut Cx, ok: bool) {
    if ok {
        insp_connected(cx);
        return;
    }
    let tries = insp(|i| {
        i.tries += 1;
        i.tries
    });
    if tries > 20 {
        insp(|i| i.connecting = false);
        note(cx, "no inspector answered (a build without -Debug has none)");
        return;
    }
    rdil_core::timer::after(cx, 500.0, insp_try_connect);
}

fn insp_try_connect(cx: &mut Cx) {
    let (state, platform, pid, package) = with(|e| (e.state, e.platform, e.app_pid, e.android_package.clone()));
    if state != RUNNING && state != STOPPED {
        insp(|i| i.connecting = false);
        return;
    }
    if crate::inspect::connected() {
        return;
    }
    if platform == 0 {
        // its own inspector, not another app's on the same ports
        crate::inspect::connect(cx, 47321, pid, insp_connect_done);
        return;
    }
    // a phone: the app's abstract socket, through a forward
    if package.is_empty() || serial().is_empty() {
        insp(|i| i.connecting = false);
        return;
    }
    let s = serial();
    let (code, _) = adb_sync(&["-s", &s, "forward", "tcp:47340", &format!("localabstract:dil-inspect-{package}")]);
    if code != 0 {
        insp_connect_done(cx, false);
        return;
    }
    crate::inspect::connect(cx, 47340, 0, insp_connect_done);
}

fn insp_start(cx: &mut Cx) {
    if insp(|i| i.connecting) || crate::inspect::connected() {
        return;
    }
    insp(|i| {
        i.connecting = true;
        i.tries = 0;
    });
    rdil_core::timer::after(cx, 600.0, insp_try_connect);
}

/// What the inspector shows of an app that is no longer connected: nothing.
fn insp_clear_view(cx: &mut Cx) {
    Dbg::set_insp_connected(cx, false);
    Dbg::set_insp_picking(cx, false);
    Dbg::set_insp_tree(cx, Vec::new());
    Dbg::set_insp_props(cx, Vec::new());
    Dbg::set_insp_selected(cx, String::new());
    Dbg::set_insp_counts(cx, String::new());
}

fn insp_stop(cx: &mut Cx) {
    crate::inspect::disconnect();
    insp(|i| i.connecting = false);
    insp_clear_view(cx);
}

/// Every .dil of the project, by its last write: what "Reload on save" compares.
fn insp_scan(dir: &Path, out: &mut std::collections::BTreeMap<String, u128>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if !matches!(name.as_str(), "build" | "out" | "target" | ".git" | "node_modules") {
                insp_scan(&p, out);
            }
            continue;
        }
        if p.extension().is_some_and(|x| x == "dil")
            && let Ok(t) = e.metadata().and_then(|m| m.modified())
        {
            out.insert(p.to_string_lossy().replace('\\', "/"), t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        }
    }
}

fn insp_watch_tick(cx: &mut Cx) {
    let (project, state) = with(|e| (e.project.clone(), e.state));
    if !insp(|i| i.hot) || project.is_empty() {
        return;
    }
    let mut now = std::collections::BTreeMap::new();
    insp_scan(Path::new(&project), &mut now);
    let changed = insp(|i| {
        let changed = !i.stamps.is_empty() && now != i.stamps;
        i.stamps = now;
        changed
    });
    if changed && (state == RUNNING || state == STOPPED) && !insp(|i| i.reload_pending) {
        reload_now(cx);
    }
}

pub fn inspect_refresh(cx: &mut Cx) {
    crate::inspect::request(
        cx,
        op("tree"),
        Some(Box::new(|cx, r| {
            if !r.get("ok").to_bool(false) {
                return;
            }
            Dbg::set_insp_tree(cx, vec![insp_node(r.get("root"))]);
            let sel = insp(|i| i.selected.clone());
            if !sel.is_empty() {
                inspect_select(cx, sel);
            }
        })),
    );
    inspect_counts(cx);
}

pub fn inspect_select(cx: &mut Cx, node: String) {
    insp(|i| i.selected = node.clone());
    Dbg::set_insp_selected(cx, node.clone());
    let mut hl = op("highlight");
    hl.set("node", node.as_str().into());
    crate::inspect::request(cx, hl, None);
    let mut req = op("props");
    req.set("node", node.as_str().into());
    crate::inspect::request(
        cx,
        req,
        Some(Box::new(|cx, r| {
            if r.get("ok").to_bool(false) {
                insp_publish_props(cx, r.get("props"));
            } else {
                Dbg::set_insp_props(cx, Vec::new());
                status(cx, &format!("Inspector: {}", r.get("error").to_str("")));
            }
        })),
    );
}

pub fn inspect_set(cx: &mut Cx, name: String, value: String) {
    let sel = insp(|i| i.selected.clone());
    if sel.is_empty() {
        return;
    }
    let mut req = op("set");
    req.set("node", sel.as_str().into());
    req.set("name", name.as_str().into());
    req.set("value", value.as_str().into());
    crate::inspect::request(
        cx,
        req,
        Some(Box::new(move |cx, r| {
            if !r.get("ok").to_bool(false) {
                status(cx, &format!("Inspector: {name}: {}", r.get("error").to_str("")));
            }
            let sel = insp(|i| i.selected.clone());
            inspect_select(cx, sel);
        })),
    );
}

pub fn inspect_pick(cx: &mut Cx, on: bool) {
    Dbg::set_insp_picking(cx, on);
    let mut req = op("pick");
    req.set("on", on.into());
    crate::inspect::request(cx, req, None);
    if on {
        status(cx, "Inspector: tap an element in the app");
    }
}

pub fn inspect_counts(cx: &mut Cx) {
    crate::inspect::request(
        cx,
        op("counts"),
        Some(Box::new(|cx, r| {
            if !r.get("ok").to_bool(false) {
                return;
            }
            let c = r.get("counts");
            let f = c.get("frame");
            // what rdil's frame counts (its paint cache), as the app names them
            let parts: Vec<String> = f.members().iter().map(|(k, v)| format!("{} {}", v.to_int(0), k.replace('_', " "))).collect();
            let mut text = format!("last frame: {}", if parts.is_empty() { "nothing counted".to_string() } else { parts.join(", ") });
            for comp in c.get("components").elements() {
                let path = comp.get("path").to_str("");
                text += &format!("\n{}{}", comp.get("name").to_str(""), if path.is_empty() { String::new() } else { format!("  ({path})") });
            }
            Dbg::set_insp_counts(cx, text);
        })),
    );
}

pub fn set_hot_reload(cx: &mut Cx, on: bool) {
    let project = with(|e| e.project.clone());
    Dbg::set_hot_reload(cx, on);
    let mut stamps = std::collections::BTreeMap::new();
    if on {
        insp_scan(Path::new(&project), &mut stamps);
    }
    let old = insp(|i| {
        i.hot = on;
        i.stamps = stamps;
        i.watch.take()
    });
    if let Some(h) = old {
        rdil_core::timer::TimerHost::timers(cx).cancel(h);
    }
    if on {
        let h = rdil_core::timer::every(cx, 1000.0, insp_watch_tick);
        insp(|i| i.watch = Some(h));
    }
    save_project(cx);
}

pub fn reload_now(cx: &mut Cx) {
    let state = with(|e| e.state);
    if state != RUNNING && state != STOPPED {
        run(cx);
        return;
    }
    if insp(|i| std::mem::replace(&mut i.reload_pending, true)) {
        return;
    }
    status(cx, "Hot reload: keeping the app's state…");
    fn go(cx: &mut Cx) {
        with(|e| e.restart_pending = false);
        stop(cx);
    }
    if !crate::inspect::connected() {
        note(cx, "hot reload: no inspector connection, so nothing is kept");
        go(cx);
        return;
    }
    crate::inspect::request(
        cx,
        op("snapshot"),
        Some(Box::new(|cx, r| {
            if r.get("ok").to_bool(false) {
                let state = r.get("state").clone();
                note(cx, &format!("hot reload: {} properties kept", state.size()));
                insp(|i| i.reload_state = Some(state));
            }
            go(cx);
        })),
    );
}

/// After a session ends: true when a hot reload is waiting, which then builds and starts
/// the app again (the state goes back once the inspector answers).
fn insp_end_session(cx: &mut Cx) -> bool {
    if !insp(|i| std::mem::take(&mut i.reload_pending)) {
        return false;
    }
    rdil_core::timer::after(cx, 0.0, |cx| {
        let skip = with(|e| std::mem::replace(&mut e.skip_build, false)); // a reload always builds
        run(cx);
        with(|e| e.skip_build = skip);
    });
    true
}

/// The picked element, and the connection's end (called from start()).
fn insp_wire() {
    crate::inspect::on_event(|cx, ev| {
        if ev.get("ev").to_str("") == "picked" {
            Dbg::set_insp_picking(cx, false);
            if !ev.get("node").is_null() {
                inspect_refresh(cx);
                inspect_select(cx, ev.get("node").to_str("").to_string());
            }
        }
    });
    crate::inspect::on_closed(|cx| {
        insp_clear_view(cx);
        note(cx, "inspector disconnected");
    });
}

// ---- building ---------------------------------------------------------------------------

/// A program's output, line by line, into App output; `done` with its exit code.
fn run_tool(cx: &mut Cx, mut cmd: Command, done: fn(&mut Cx, i32, bool), attach_only: bool) -> Option<std::process::Child> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            log_output(cx, &format!("{e}"), 1);
            done(cx, -1, attach_only);
            return None;
        }
    };
    let poster = cx.posted().poster();
    let (out, err) = (child.stdout.take(), child.stderr.take());
    if let Some(err) = err {
        let p = poster.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                p.post(move |cx| log_output(cx, &l, 0));
            }
        });
    }
    let pid = child.id();
    if let Some(out) = out {
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                poster.post(move |cx| log_output(cx, &l, 0));
            }
            poster.post(move |cx| {
                let code = with(|e| {
                    let c = e.build.as_mut().filter(|b| b.id() == pid).and_then(|b| b.wait().ok()).and_then(|s| s.code());
                    e.build = None;
                    c
                });
                done(cx, code.unwrap_or(-1), attach_only);
            });
        });
    }
    Some(child)
}

fn build_then(cx: &mut Cx, attach_only: bool) {
    let (project, pkg, platform, rust) = with(|e| (e.project.clone(), e.package.clone(), e.platform, e.rust.clone()));
    set_state(cx, BUILDING, &format!("Building {pkg} (debug)…"));
    let cmd = if platform == 0 {
        let mut c = Command::new("cargo");
        c.args(["build", "-p", &pkg, "--profile", "rdbg", "--color", "never"]).current_dir(&project);
        // an app outside the workspace: rdil patched in, as build.ps1 does (D76)
        match rdil_use(Path::new(&project)) {
            Ok((args, target)) => {
                c.args(&args);
                if let Some(t) = target {
                    with(|e| e.target_dir = t);
                }
            }
            Err(why) => {
                set_state(cx, ENDED, &format!("Which rdil {pkg} builds against: {why}"));
                return;
            }
        }
        // the live inspector's server in the app (rdil_ui::inspect)
        c.env("RDIL_INSPECT", "1");
        c
    } else {
        let mut c = Command::new("pwsh");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(rust.join("build.ps1")).args(["-Project", &project, "-Debug"]);
        c
    };
    let child = run_tool(cx, cmd, built, attach_only);
    with(|e| e.build = child);
}

fn built(cx: &mut Cx, code: i32, attach_only: bool) {
    if with(|e| e.state) != BUILDING {
        return;
    }
    if code != 0 {
        set_state(cx, ENDED, "The build failed: see App output.");
        return;
    }
    note(cx, "build done");
    after_build(cx, attach_only);
}

fn locate_outputs(cx: &mut Cx) -> bool {
    let (platform, target, bin, rust, project) = with(|e| (e.platform, e.target_dir.clone(), e.bin.clone(), e.rust.clone(), e.project.clone()));
    if platform == 0 {
        let exe = target.join("rdbg").join(format!("{bin}{}", if cfg!(windows) { ".exe" } else { "" }));
        if !exe.exists() {
            set_state(cx, ENDED, &format!("No debug build at {}: run without Skip build.", exe.display()));
            return false;
        }
        with(|e| e.exe = exe.to_string_lossy().into_owned());
        return true;
    }
    // build.ps1 -Debug: out/<app>-debug-symbols/debug-target.json, the newest for this project
    let mut best: Option<(std::time::SystemTime, Value)> = None;
    if let Ok(rd) = std::fs::read_dir(rust.join("out")) {
        for d in rd.flatten() {
            let j = d.path().join("debug-target.json");
            let Ok(t) = std::fs::read_to_string(&j) else { continue };
            let Ok(v) = rdil_json::parse(t.trim_start_matches('\u{feff}')) else { continue };
            if key(v.get("project").to_str("")) != key(&project) {
                continue;
            }
            let m = std::fs::metadata(&j).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().is_none_or(|b| m > b.0) {
                best = Some((m, v));
            }
        }
    }
    let Some((_, v)) = best else {
        set_state(cx, ENDED, "No Android debug build in rdil's out folder: run without Skip build.");
        return false;
    };
    with(|e| {
        e.android_package = v.get("package").to_str("").to_string();
        e.apk = v.get("apk").to_str("").to_string();
    });
    true
}

fn after_build(cx: &mut Cx, attach_only: bool) {
    if !locate_outputs(cx) {
        return;
    }
    if with(|e| e.platform) == 0 {
        launch_desktop(cx, attach_only);
    } else {
        android_steps(cx, !attach_only, !attach_only);
    }
}

// ---- the session ------------------------------------------------------------------------

fn request(cx: &mut Cx, command: &str, args: Value, then: impl FnOnce(&mut Cx, &Value) + 'static) {
    let sent = with(|e| match &mut e.dap {
        Some(d) => {
            d.request(command, args, then);
            true
        }
        None => false,
    });
    if !sent {
        let _ = cx;
    }
}

fn start_adapter(cx: &mut Cx) -> bool {
    let (dap, lldb) = with(|e| (e.rdil_dap.clone(), e.lldb.clone()));
    if dap.is_empty() {
        set_state(cx, ENDED, "No rdil-dap: cargo build -p rdil-dap in rdil's folder.");
        return false;
    }
    let mut args = Vec::new();
    if !lldb.is_empty() {
        args.push("--lldb-dap".to_string());
        args.push(lldb);
    }
    match Client::start(cx, &dap, &args, on_message, end_session_string) {
        Ok(c) => {
            with(|e| {
                e.dap = Some(c);
                e.configured = false;
                for b in &mut e.breakpoints {
                    b.verified = false;
                }
            });
            true
        }
        Err(err) => {
            set_state(cx, ENDED, &format!("rdil-dap would not start: {err}"));
            false
        }
    }
}

fn init_args() -> Value {
    obj(&[("clientID", "rdbg".into()), ("adapterID", "rdil".into()), ("linesStartAt1", true.into()), ("columnsStartAt1", true.into()), ("pathFormat", "path".into())])
}

/// The dilmap folders of a build: the generated modules of the program's crate.
fn dilmap_dirs(android: bool) -> Vec<Value> {
    with(|e| {
        let profile = if android { e.target_dir.join("aarch64-linux-android").join("debug") } else { e.target_dir.join("rdbg") };
        let build = profile.join("build").join(&e.package);
        let dir = if build.is_dir() { build } else { profile.join("build") };
        vec![dir.to_string_lossy().replace('\\', "/").as_str().into()]
    })
}

fn launch_desktop(cx: &mut Cx, attach_only: bool) {
    if !start_adapter(cx) {
        return;
    }
    let exe = with(|e| e.exe.clone());
    set_state(cx, STARTING, &format!("{} {} under the debugger…", if attach_only { "Attaching to" } else { "Starting" }, file_name(&exe)));
    request(cx, "initialize", init_args(), move |cx, r| {
        if !r.get("success").to_bool(false) {
            end_session(cx, &format!("lldb-dap refused to start: {}", r.get("message").to_str("")));
            return;
        }
        let exe = with(|e| e.exe.clone());
        let mut a = obj(&[("program", exe.as_str().into()), ("dilmaps", Value::Array(dilmap_dirs(false)))]);
        if !attach_only {
            a.set("cwd", Path::new(&exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default().as_str().into());
            a.set("stopOnEntry", false.into());
        }
        request(cx, if attach_only { "attach" } else { "launch" }, a, move |cx, r| {
            if !r.get("success").to_bool(false) {
                end_session(cx, &format!("{} failed: {}", if attach_only { "Attach" } else { "Launch" }, r.get("message").to_str("")));
            } else {
                let exe = with(|e| e.exe.clone());
                set_state(cx, RUNNING, &format!("Running {}", file_name(&exe)));
            }
        });
    });
}

fn configure(cx: &mut Cx) {
    let files: Vec<String> = with(|e| {
        e.configured = true;
        let mut f: Vec<String> = e.breakpoints.iter().map(|b| b.path.clone()).collect();
        f.sort();
        f.dedup();
        f
    });
    for f in files {
        send_breakpoints_for(cx, &f);
    }
    send_function_breakpoints(cx);
    request(cx, "configurationDone", rdil_json::object(), |_, _| {});
}

fn send_breakpoints_for(cx: &mut Cx, path: &str) {
    let (lines, live) = with(|e| (e.breakpoints.iter().filter(|b| key(&b.path) == key(path)).map(|b| b.line).collect::<Vec<_>>(), e.dap.is_some() && e.configured));
    if !live {
        return;
    }
    let bps: Vec<Value> = lines.iter().map(|l| obj(&[("line", (*l).into())])).collect();
    let path_owned = path.to_string();
    request(cx, "setBreakpoints", obj(&[("source", obj(&[("path", path.into())])), ("breakpoints", Value::Array(bps))]), move |cx, r| {
        let list = r.get("body").get("breakpoints").elements().to_vec();
        with(|e| {
            for (k, b) in e.breakpoints.iter_mut().filter(|b| key(&b.path) == key(&path_owned)).enumerate() {
                if let Some(a) = list.get(k) {
                    b.verified = a.get("verified").to_bool(false);
                    let moved = a.get("line").to_int(b.line as i64) as i32;
                    if moved > 0 {
                        b.line = moved;
                    }
                }
            }
        });
        publish_markers(cx);
    });
}

fn send_function_breakpoints(cx: &mut Cx) {
    let (changes, live) = with(|e| (e.changes.clone(), e.dap.is_some() && e.configured));
    if !live {
        return;
    }
    // `Kinds.taps` is the setter rdilc writes: `Kinds::set_taps`
    let names: Vec<Value> = changes
        .iter()
        .filter_map(|c| c.split_once('.'))
        .map(|(comp, prop)| obj(&[("name", format!("{comp}::set_{}", snake(prop)).as_str().into())]))
        .collect();
    request(cx, "setFunctionBreakpoints", obj(&[("breakpoints", Value::Array(names))]), |cx, _| publish_markers(cx));
}

/// rdilc's snake_case (D26) for a property's setter.
fn snake(s: &str) -> String {
    let mut out = String::new();
    let cs: Vec<char> = s.chars().collect();
    for (i, &c) in cs.iter().enumerate() {
        if c.is_uppercase() {
            let prev_lower = i > 0 && (cs[i - 1].is_lowercase() || cs[i - 1].is_ascii_digit());
            let next_lower = cs.get(i + 1).is_some_and(|n| n.is_lowercase());
            if i > 0 && (prev_lower || (next_lower && cs[i - 1].is_uppercase())) {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn on_message(cx: &mut Cx, m: Value) {
    let answer = with(|e| e.dap.as_mut().and_then(|d| d.take_answer(&m)));
    if let Some(a) = answer {
        a(cx, &m);
        return;
    }
    if m.get("type").to_str("") == "event" {
        on_event(cx, &m);
    }
}

fn on_event(cx: &mut Cx, ev: &Value) {
    let body = ev.get("body");
    match ev.get("event").to_str("") {
        "initialized" => configure(cx),
        "stopped" => {
            let t = body.get("threadId").to_int(0);
            let reason = body.get("reason").to_str("").to_string();
            with(|e| {
                e.thread = t;
                e.stop_serial += 1;
            });
            set_state(cx, STOPPED, &format!("Paused ({reason})"));
            fetch_stop(cx);
        }
        "continued" => {
            set_state(cx, RUNNING, "Running");
            clear_stop_views(cx);
        }
        "output" => {
            let cat = body.get("category").to_str("console").to_string();
            let text = body.get("output").to_str("").to_string();
            match cat.as_str() {
                "stdout" => log_output(cx, &text, 0),
                "stderr" => log_output(cx, &text, 1),
                _ => log_console(cx, &text, 3),
            }
        }
        "breakpoint" => {
            let b = body.get("breakpoint");
            let (path, line, verified) = (b.get("source").get("path").to_str("").to_string(), b.get("line").to_int(0) as i32, b.get("verified").to_bool(false));
            with(|e| {
                if let Some(x) = e.breakpoints.iter_mut().find(|x| key(&x.path) == key(&path) && x.line == line) {
                    x.verified = verified;
                }
            });
            publish_markers(cx);
        }
        "process" => {
            let pid = body.get("systemProcessId").to_int(0);
            with(|e| e.app_pid = pid);
            note(cx, &format!("process {pid} {}", body.get("name").to_str("")));
        }
        "exited" => note(cx, &format!("the app exited with {}", body.get("exitCode").to_int(0))),
        "terminated" => end_session(cx, "The session ended."),
        _ => {}
    }
}

fn fetch_stop(cx: &mut Cx) {
    request(cx, "threads", rdil_json::object(), |cx, r| {
        let current = with(|e| e.thread);
        let rows: Vec<ThreadRow> = r.get("body").get("threads").elements().iter().map(|t| ThreadRow { id: t.get("id").to_int(0) as i32, name: t.get("name").to_str("").to_string(), current: t.get("id").to_int(0) == current }).collect();
        Dbg::set_threads(cx, rows);
    });
    let a = obj(&[("threadId", with(|e| e.thread).into()), ("startFrame", 0.into()), ("levels", 60.into())]);
    request(cx, "stackTrace", a, |cx, r| {
        let frames: Vec<Frame> = r
            .get("body")
            .get("stackFrames")
            .elements()
            .iter()
            .map(|f| {
                let path = f.get("source").get("path").to_str("").to_string();
                Frame { id: f.get("id").to_int(0), name: f.get("name").to_str("").to_string(), dil: path.to_ascii_lowercase().ends_with(".dil"), path, line: f.get("line").to_int(0) as i32 }
            })
            .collect();
        with(|e| e.frames = frames);
        publish_frames(cx);
        load_frame(cx, 0);
    });
}

fn current_frame_id() -> Option<i64> {
    with(|e| e.shown_frames.get(e.frame_index.max(0) as usize).map(|&i| e.frames[i].id))
}

fn load_frame(cx: &mut Cx, shown: i32) {
    let f = with(|e| {
        e.frame_index = shown;
        e.shown_frames.get(shown as usize).map(|&i| e.frames[i].clone())
    });
    publish_frames(cx);
    let Some(f) = f else { return };
    if !f.path.is_empty() && Path::new(&f.path).exists() {
        let cur = if shown == 0 { f.line } else { 0 };
        with(|e| e.current_line = cur);
        open_file(cx, f.path.clone(), f.line);
    }
    let serial = with(|e| e.stop_serial);
    request(cx, "scopes", obj(&[("frameId", f.id.into())]), move |cx, r| {
        let scopes: Vec<VNode> = r
            .get("body")
            .get("scopes")
            .elements()
            .iter()
            .filter(|s| !s.get("name").to_str("").starts_with("Registers"))
            .map(|s| VNode { name: s.get("name").to_str("").to_string(), key: s.get("name").to_str("").to_string(), reference: s.get("variablesReference").to_int(0), ..VNode::default() })
            .collect();
        with(|e| e.vars = scopes);
        publish_vars(cx);
        // the locals open by themselves, once their rows are there to open on
        let first = with(|e| e.vars.first().map(|v| v.key.clone()));
        match first {
            Some(k) => fetch_children_then(cx, k, Some(serial)),
            None => Dbg::set_stop_serial(cx, serial),
        }
        refresh_watches(cx);
    });
}

fn find_node<'a>(v: &'a mut [VNode], key: &str) -> Option<&'a mut VNode> {
    for n in v {
        if n.key == key {
            return Some(n);
        }
        if key.starts_with(&format!("{}/", n.key)) {
            return find_node(&mut n.children, key);
        }
    }
    None
}

fn fetch_children(cx: &mut Cx, key: String) {
    fetch_children_then(cx, key, None);
}

/// A node's children; with `stop`, the stop serial is published once they are in (the
/// screen opens the locals on it).
fn fetch_children_then(cx: &mut Cx, key: String, stop: Option<i32>) {
    let reference = with(|e| find_node(&mut e.vars, &key).filter(|n| !n.loaded).map(|n| n.reference));
    let Some(reference) = reference.filter(|r| *r > 0) else {
        if let Some(s) = stop {
            Dbg::set_stop_serial(cx, s);
        }
        return;
    };
    request(cx, "variables", obj(&[("variablesReference", reference.into())]), move |cx, r| {
        let kids: Vec<VNode> = r
            .get("body")
            .get("variables")
            .elements()
            .iter()
            .map(|v| {
                let name = v.get("name").to_str("").to_string();
                VNode { key: format!("{key}/{name}"), value: v.get("value").to_str("").to_string(), ty: v.get("type").to_str("").to_string(), reference: v.get("variablesReference").to_int(0), name, ..VNode::default() }
            })
            .collect();
        with(|e| {
            if let Some(n) = find_node(&mut e.vars, &key) {
                n.children = kids;
                n.loaded = true;
            }
        });
        publish_vars(cx);
        if let Some(s) = stop {
            Dbg::set_stop_serial(cx, s);
        }
    });
}

fn refresh_watches(cx: &mut Cx) {
    let (list, frame) = (with(|e| e.watches.iter().map(|w| w.0.clone()).collect::<Vec<_>>()), current_frame_id());
    if with(|e| e.dap.is_none()) {
        publish_watches(cx);
        return;
    }
    for (i, expr) in list.into_iter().enumerate() {
        let mut a = obj(&[("expression", expr.as_str().into()), ("context", "watch".into())]);
        if let Some(f) = frame {
            a.set("frameId", f.into());
        }
        request(cx, "evaluate", a, move |cx, r| {
            let ok = r.get("success").to_bool(false);
            let v = if ok { r.get("body").get("result").to_str("").to_string() } else { r.get("message").to_str("").lines().next().unwrap_or("").to_string() };
            with(|e| {
                if let Some(w) = e.watches.get_mut(i) {
                    w.1 = v;
                    w.2 = !ok;
                }
            });
            publish_watches(cx);
        });
    }
}

fn end_session_string(cx: &mut Cx, why: String) {
    if with(|e| e.dap.is_some()) {
        end_session(cx, &why);
    }
}

fn end_session(cx: &mut Cx, why: &str) {
    let restart = with(|e| {
        e.dap = None;
        e.configured = false;
        for c in [&mut e.server, &mut e.logcat] {
            if let Some(p) = c {
                let _ = p.kill();
            }
            *c = None;
        }
        std::mem::take(&mut e.restart_pending)
    });
    clear_stop_views(cx);
    publish_markers(cx);
    publish_watches(cx);
    insp_stop(cx);
    with(|e| e.app_pid = 0);
    set_state(cx, ENDED, why);
    if insp_end_session(cx) {
        return; // a hot reload builds and starts it again
    }
    if restart {
        let skip = with(|e| e.skip_build);
        with(|e| e.skip_build = true);
        run(cx);
        with(|e| e.skip_build = skip);
    }
}

// ---- Android -------------------------------------------------------------------------

fn serial() -> String {
    with(|e| e.devices.get(e.device as usize).map(|d| d.0.clone()).unwrap_or_default())
}

fn adb_sync(args: &[&str]) -> (i32, String) {
    let (adb, s) = (with(|e| e.adb.clone()), serial());
    let mut c = Command::new(&adb);
    if !s.is_empty() {
        c.args(["-s", &s]);
    }
    c.args(args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    match c.output() {
        Ok(o) => (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
        Err(e) => (-1, e.to_string()),
    }
}

/// The NDK's lldb-server for arm64, newest NDK first.
fn ndk_lldb_server() -> Option<PathBuf> {
    let sdk = std::env::var("ANDROID_SDK_ROOT").or_else(|_| std::env::var("ANDROID_HOME")).ok().or_else(|| std::env::var("LOCALAPPDATA").ok().map(|l| format!("{l}/Android/Sdk")))?;
    let mut ndks: Vec<PathBuf> = std::fs::read_dir(Path::new(&sdk).join("ndk")).ok()?.flatten().map(|e| e.path()).collect();
    ndks.sort();
    for ndk in ndks.iter().rev() {
        let clang = ndk.join("toolchains").join("llvm").join("prebuilt").join(if cfg!(windows) { "windows-x86_64" } else { "linux-x86_64" }).join("lib").join("clang");
        let Ok(rd) = std::fs::read_dir(&clang) else { continue };
        for v in rd.flatten() {
            let p = v.path().join("lib").join("linux").join("aarch64").join("lldb-server");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

fn android_steps(cx: &mut Cx, install: bool, start_app: bool) {
    if with(|e| e.adb.is_empty()) {
        set_state(cx, ENDED, "adb was not found (set ANDROID_HOME)");
        return;
    }
    if serial().is_empty() {
        refresh_devices(cx);
        if serial().is_empty() {
            set_state(cx, ENDED, "No device: attach a phone with USB debugging on, then pick it.");
            return;
        }
    }
    let Some(server) = ndk_lldb_server() else {
        set_state(cx, ENDED, "The NDK's lldb-server was not found under the SDK's ndk folder.");
        return;
    };
    let (pkg, apk) = with(|e| (e.android_package.clone(), e.apk.clone()));
    set_state(cx, STARTING, if install { "Installing…" } else { "Attaching…" });
    let server = server.to_string_lossy().into_owned();
    let mut steps: Vec<Vec<String>> = Vec::new();
    if install {
        steps.push(vec!["install".into(), "-r".into(), apk]);
    }
    steps.push(vec!["push".into(), server, "/data/local/tmp/lldb-server".into()]);
    steps.push(vec!["shell".into(), format!("run-as {pkg} sh -c 'cp /data/local/tmp/lldb-server ./lldb-server && chmod 700 ./lldb-server'")]);
    if start_app {
        steps.push(vec!["shell".into(), "am".into(), "force-stop".into(), pkg.clone()]);
        steps.push(vec!["shell".into(), "setprop".into(), "debug.dil.wait".into(), pkg.clone()]);
        steps.push(vec!["shell".into(), "am".into(), "start".into(), "-a".into(), "android.intent.action.MAIN".into(), "-c".into(), "android.intent.category.LAUNCHER".into(), "-p".into(), pkg.clone()]);
    }
    let poster = cx.posted().poster();
    let (adb, s) = (with(|e| e.adb.clone()), serial());
    std::thread::spawn(move || {
        let run = |args: &[String]| {
            let mut c = Command::new(&adb);
            if !s.is_empty() {
                c.args(["-s", &s]);
            }
            c.args(args).stdin(Stdio::null());
            c.output().map(|o| (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))).unwrap_or((-1, String::new()))
        };
        for st in &steps {
            let (code, out) = run(st);
            let line = format!("adb {}", st.join(" "));
            let o = out.clone();
            poster.post(move |cx| {
                note(cx, &line);
                if !o.trim().is_empty() {
                    log_output(cx, &o, 0);
                }
            });
            // run-as's cp fails while an old lldb-server runs: the copy there is the same
            if code != 0 && st[0] != "shell" {
                let what = st[0].clone();
                poster.post(move |cx| end_session(cx, &format!("adb {what} failed ({code})")));
                return;
            }
        }
        // the app's pid, once it has started
        for _ in 0..30 {
            let (code, out) = run(&["shell".into(), "pidof".into(), pkg.clone()]);
            if let (0, Ok(pid)) = (code, out.split_whitespace().next().unwrap_or("").parse::<i32>()) {
                poster.post(move |cx| {
                    with(|e| e.android_pid = pid);
                    note(cx, &format!("pid {pid}"));
                    android_start_server_then_attach(cx);
                });
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        poster.post(|cx| end_session(cx, "The app did not start on the phone."));
    });
}

fn socket_name() -> String {
    format!("{}-rdbg/platform.sock", with(|e| e.android_package.clone()))
}

fn android_start_server_then_attach(cx: &mut Cx) {
    let (adb, s, pkg) = (with(|e| e.adb.clone()), serial(), with(|e| e.android_package.clone()));
    note(cx, &format!("lldb-server on the phone, as {pkg}"));
    let mut c = Command::new(&adb);
    if !s.is_empty() {
        c.args(["-s", &s]);
    }
    c.args(["shell", "run-as", &pkg, "./lldb-server", "platform", "--server", "--listen", &format!("unix-abstract:///{}", socket_name())]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    with(|e| e.server = c.spawn().ok());
    let poster = cx.posted().poster();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(800));
        poster.post(|cx| {
            if with(|e| e.state) == STARTING {
                android_attach_adapter(cx);
            }
        });
    });
}

fn android_attach_adapter(cx: &mut Cx) {
    // adb's folder first on the PATH: lldb's remote-android platform runs it
    let adb_dir = with(|e| Path::new(&e.adb).parent().map(|p| p.to_path_buf()).unwrap_or_default());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![adb_dir];
    paths.extend(std::env::split_paths(&path));
    if let Ok(p) = std::env::join_paths(paths) {
        set_env("PATH", &p.to_string_lossy());
    }
    let s = serial();
    if !s.is_empty() {
        set_env("ANDROID_SERIAL", &s);
    }
    if !start_adapter(cx) {
        return;
    }
    request(cx, "initialize", init_args(), |cx, r| {
        if !r.get("success").to_bool(false) {
            end_session(cx, &format!("lldb-dap refused to start: {}", r.get("message").to_str("")));
            return;
        }
        let (pid, apk) = with(|e| (e.android_pid, e.apk.clone()));
        let sym = Path::new(&apk).parent().map(|o| o.join(format!("{}-debug-symbols", Path::new(&apk).file_stem().map(|s| s.to_string_lossy().trim_end_matches("-debug").to_string()).unwrap_or_default())).join("arm64-v8a")).unwrap_or_default();
        let attach: Vec<Value> = vec![
            "platform select remote-android".into(),
            format!("platform connect unix-abstract-connect:///{}", socket_name()).as_str().into(),
            format!("settings append target.exec-search-paths \"{}\"", sym.to_string_lossy().replace('\\', "/")).as_str().into(),
            format!("attach {pid}").as_str().into(),
            "process handle -p true -s false -n false SIGSEGV SIGBUS SIGPWR SIGXCPU SIG33 SIG35".into(),
        ];
        let a = obj(&[("attachCommands", Value::Array(attach)), ("dilmaps", Value::Array(dilmap_dirs(true)))]);
        request(cx, "attach", a, |cx, r| {
            if !r.get("success").to_bool(false) {
                end_session(cx, &format!("Attach failed: {}", r.get("message").to_str("")));
                return;
            }
            let (pkg, pid) = with(|e| (e.android_package.clone(), e.android_pid));
            set_state(cx, RUNNING, &format!("Attached to {pkg} (pid {pid})"));
            // the app may go on now; and its log goes to App output
            adb_sync(&["shell", "setprop", "debug.dil.wait", "''"]);
            let (adb, s) = (with(|e| e.adb.clone()), serial());
            let mut c = Command::new(&adb);
            if !s.is_empty() {
                c.args(["-s", &s]);
            }
            c.args(["logcat", "-v", "brief", &format!("--pid={pid}")]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            if let Ok(mut child) = c.spawn() {
                if let Some(out) = child.stdout.take() {
                    let poster = cx.posted().poster();
                    std::thread::spawn(move || {
                        use std::io::BufRead;
                        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                            poster.post(move |cx| log_output(cx, &l, 0));
                        }
                    });
                }
                with(|e| e.logcat = Some(child));
            }
        });
    });
}

/// What the next adapter's environment adds to rdbg's own (Client::start reads it).
fn set_env(k: &str, v: &str) {
    ENV_OVERRIDES.with(|o| {
        let mut o = o.borrow_mut();
        o.retain(|(x, _)| x != k);
        o.push((k.to_string(), v.to_string()));
    });
}

thread_local! {
    /// Variables the next adapter is started with (Client::start reads them).
    pub static ENV_OVERRIDES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

// ---- rdbg --hidden --inspect-check=<pid> (D88) -------------------------------------------
//
// The Inspector tab's engine against a running debug app, with no hands on the desktop:
// connect by its pid, read the tree, select the root, write one of its declared properties
// and read it back (then put it back), Pick on and off, the counts. What the screen would
// show is read from Dbg's properties. PASS/FAIL lines on stdout, then "<n> failed", and the
// app quits (tools/inspect/rdbg_check.ps1 runs it and reads the last line).

#[derive(Default)]
struct Check {
    step: i32,
    waited: i32,
    fails: i32,
    prop: Option<(String, String, String)>,
}

thread_local! {
    static CHECK: RefCell<Check> = RefCell::new(Check::default());
}

fn check(what: &str, ok: bool, detail: &str) {
    println!("{} {what}{}", if ok { "PASS" } else { "FAIL" }, if detail.is_empty() { String::new() } else { format!(": {detail}") });
    if !ok {
        CHECK.with(|c| c.borrow_mut().fails += 1);
    }
}

fn check_tick(cx: &mut Cx) {
    let (step, waited) = CHECK.with(|c| {
        let mut c = c.borrow_mut();
        c.waited += 1;
        (c.step, c.waited)
    });
    let next = |s: i32| CHECK.with(|c| {
        let mut c = c.borrow_mut();
        c.step = s;
        c.waited = 0;
    });
    let timeout = waited > 50; // 10 s a step
    match step {
        0 => {
            let tree = Dbg::insp_tree(cx);
            if Dbg::insp_connected(cx) && !tree.is_empty() {
                check("connected, the tree read", true, &format!("root {}, {} children", tree[0].label, tree[0].children.len()));
                inspect_select(cx, tree[0].node.clone());
                next(1);
            } else if timeout {
                check("connected, the tree read", false, "no inspector answered");
                next(9);
            }
        }
        1 => {
            let props = Dbg::insp_props(cx);
            let root = Dbg::insp_tree(cx).first().map(|n| n.label.split_whitespace().next().unwrap_or("").to_string()).unwrap_or_default();
            if !props.is_empty() {
                check("the root's properties", true, &format!("{} rows", props.len()));
                let pick = props.iter().find(|p| p.editable && p.from == root && matches!(p.r#type.as_str(), "int" | "bool" | "string"));
                match pick {
                    Some(p) => {
                        let new = match p.r#type.as_str() {
                            "int" => "7".to_string(),
                            "bool" => (p.value != "true").to_string(),
                            _ => "inspected".to_string(),
                        };
                        CHECK.with(|c| c.borrow_mut().prop = Some((p.name.clone(), p.value.clone(), new.clone())));
                        inspect_set(cx, p.name.clone(), new);
                        next(2);
                    }
                    None => {
                        check("an editable declared property to write", false, "none");
                        next(4);
                    }
                }
            } else if timeout {
                check("the root's properties", false, "none arrived");
                next(9);
            }
        }
        2 => {
            let Some((name, old, new)) = CHECK.with(|c| c.borrow().prop.clone()) else { return };
            let now = Dbg::insp_props(cx).into_iter().find(|p| p.name == name).map(|p| p.value);
            if now.as_deref() == Some(new.as_str()) {
                check(&format!("set {name} = {new}, read back"), true, "");
                inspect_set(cx, name, old);
                next(3);
            } else if timeout {
                check(&format!("set {name} = {new}, read back"), false, &format!("{now:?}"));
                next(4);
            }
        }
        3 => {
            let Some((name, old, _)) = CHECK.with(|c| c.borrow().prop.clone()) else { return };
            let now = Dbg::insp_props(cx).into_iter().find(|p| p.name == name).map(|p| p.value);
            if now.as_deref() == Some(old.as_str()) {
                check(&format!("{name} put back"), true, &old);
                inspect_pick(cx, true);
                next(4);
            } else if timeout {
                check(&format!("{name} put back"), false, &format!("{now:?}"));
                next(4);
            }
        }
        4 => {
            check("Pick on", Dbg::insp_picking(cx), "");
            inspect_pick(cx, false);
            inspect_counts(cx);
            next(5);
        }
        5 => {
            let counts = Dbg::insp_counts(cx);
            if !counts.is_empty() {
                check("Pick off", !Dbg::insp_picking(cx), "");
                check("the counts", counts.starts_with("last frame:"), counts.lines().next().unwrap_or(""));
                next(9);
            } else if timeout {
                check("the counts", false, "none arrived");
                next(9);
            }
        }
        _ => {
            let fails = CHECK.with(|c| c.borrow().fails);
            println!("{fails} failed");
            crate::inspect::disconnect();
            rdil_ui::app_window::quit(cx);
        }
    }
}

/// `--inspect-check=<pid>`: true when it was asked for (the rest of start() is skipped).
pub fn inspect_check(cx: &mut Cx) -> bool {
    let Some(pid) = std::env::args().find_map(|a| a.strip_prefix("--inspect-check=").and_then(|p| p.parse::<i64>().ok())) else { return false };
    with(|e| {
        e.platform = 0;
        e.app_pid = pid;
        e.checking = true;
    });
    set_state(cx, RUNNING, &format!("checking the inspector of process {pid}"));
    rdil_core::timer::every(cx, 200.0, check_tick);
    true
}

// ---- rdbg --hidden --reload-check=<project folder> (D88) ---------------------------------
//
// Hot reload end to end: the project is built and started under lldb-dap, the inspector
// connects, one of the screen's declared properties is written, Reload takes the state,
// stops the app, builds it again and starts it, and the value must be back in the new
// process. PASS/FAIL lines, then the app is stopped and rdbg quits.

#[derive(Default)]
struct Reload {
    step: i32,
    waited: i32,
    fails: i32,
    first_pid: i64,
    prop: Option<(String, String)>,
}

thread_local! {
    static RELOAD: RefCell<Reload> = RefCell::new(Reload::default());
}

fn reload_ok(what: &str, ok: bool, detail: &str) {
    println!("{} {what}{}", if ok { "PASS" } else { "FAIL" }, if detail.is_empty() { String::new() } else { format!(": {detail}") });
    if !ok {
        // what the build or the app said last
        let tail: Vec<String> = with(|e| e.output.iter().rev().take(25).map(|l| l.text.clone()).collect());
        for l in tail.iter().rev() {
            println!("    | {l}");
        }
        RELOAD.with(|c| c.borrow_mut().fails += 1);
    }
}

fn reload_tick(cx: &mut Cx) {
    let (step, waited) = RELOAD.with(|c| {
        let mut c = c.borrow_mut();
        c.waited += 1;
        (c.step, c.waited)
    });
    let next = |s: i32| RELOAD.with(|c| {
        let mut c = c.borrow_mut();
        c.step = s;
        c.waited = 0;
    });
    // builds take a while: 4 minutes a step
    let timeout = waited > 1200;
    let root_name = |cx: &Cx| Dbg::insp_tree(cx).first().map(|n| n.label.split_whitespace().next().unwrap_or("").to_string()).unwrap_or_default();
    match step {
        0 => {
            if Dbg::insp_connected(cx) && !Dbg::insp_tree(cx).is_empty() {
                let pid = with(|e| e.app_pid);
                reload_ok("built, started under the debugger, inspector connected", true, &format!("process {pid}"));
                RELOAD.with(|c| c.borrow_mut().first_pid = pid);
                let root = Dbg::insp_tree(cx)[0].node.clone();
                inspect_select(cx, root);
                next(1);
            } else if timeout || with(|e| e.state) == ENDED {
                reload_ok("built, started under the debugger, inspector connected", false, &Dbg::status(cx));
                next(9);
            }
        }
        1 => {
            let props = Dbg::insp_props(cx);
            let root = root_name(cx);
            if props.is_empty() {
                if timeout {
                    reload_ok("the screen's properties", false, "none arrived");
                    next(9);
                }
                return;
            }
            let Some(p) = props.iter().find(|p| p.editable && p.from == root && matches!(p.r#type.as_str(), "int" | "bool" | "string")) else {
                reload_ok("an editable declared property", false, "none");
                next(9);
                return;
            };
            let new = match p.r#type.as_str() {
                "int" => "7".to_string(),
                "bool" => (p.value != "true").to_string(),
                _ => "kept across a reload".to_string(),
            };
            RELOAD.with(|c| c.borrow_mut().prop = Some((p.name.clone(), new.clone())));
            inspect_set(cx, p.name.clone(), new);
            next(2);
        }
        2 => {
            let Some((name, new)) = RELOAD.with(|c| c.borrow().prop.clone()) else { return };
            if Dbg::insp_props(cx).iter().any(|p| p.name == name && p.value == new) {
                reload_ok(&format!("set {name} = {new}"), true, "");
                reload_now(cx);
                next(3);
            } else if timeout {
                reload_ok(&format!("set {name} = {new}"), false, "");
                next(9);
            }
        }
        3 => {
            // the old process went, a new one is up and connected again
            let (pid, first) = (with(|e| e.app_pid), RELOAD.with(|c| c.borrow().first_pid));
            if Dbg::insp_connected(cx) && pid != 0 && pid != first && !Dbg::insp_tree(cx).is_empty() {
                reload_ok("stopped, built again, started again, connected", true, &format!("process {first} -> {pid}"));
                let root = Dbg::insp_tree(cx)[0].node.clone();
                inspect_select(cx, root);
                next(4);
            } else if timeout {
                reload_ok("stopped, built again, started again, connected", false, &Dbg::status(cx));
                next(9);
            }
        }
        4 => {
            let Some((name, new)) = RELOAD.with(|c| c.borrow().prop.clone()) else { return };
            let now = Dbg::insp_props(cx).into_iter().find(|p| p.name == name).map(|p| p.value);
            if now.as_deref() == Some(new.as_str()) {
                reload_ok(&format!("{name} is {new} in the new process"), true, "");
                next(9);
            } else if timeout || (waited > 50 && now.is_some()) {
                reload_ok(&format!("{name} is {new} in the new process"), false, &format!("{now:?}"));
                next(9);
            }
        }
        9 => {
            stop(cx);
            next(10);
        }
        _ => {
            if with(|e| e.state) != ENDED && !timeout && waited < 100 {
                return;
            }
            let fails = RELOAD.with(|c| c.borrow().fails);
            println!("{fails} failed");
            rdil_ui::app_window::quit(cx);
        }
    }
}

/// `--reload-check=<project>`: true when it was asked for (the rest of start() is skipped).
pub fn reload_check(cx: &mut Cx) -> bool {
    let Some(project) = std::env::args().find_map(|a| a.strip_prefix("--reload-check=").map(String::from)) else { return false };
    with(|e| {
        e.platform = 0;
        e.checking = true;
    });
    open_project_now(cx, &project);
    run(cx);
    rdil_core::timer::every(cx, 200.0, reload_tick);
    true
}
