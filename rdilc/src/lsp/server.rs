//! The server (dilc's dil_lsp.cpp `Server`).
//!
//!   * a reader thread turns stdin into framed messages;
//!   * the main thread answers requests (completion, hover, definition, symbols) from its
//!     own lexer/parser reading of the sources -- which has to work on a file that is half
//!     typed, so completion looks at the text around the cursor rather than at a tree;
//!   * a worker thread runs `rdilc --check` on what changed, after a short quiet period,
//!     and publishes what it printed as diagnostics.

use super::config::{build_check_args, discover_config, same_app, AppConfig, ConfigCache, ConfigOverrides};
use super::json::{self, Json};
use super::proc::{env_ms, run_process};
use super::text::*;
use super::LspOptions;
use crate::ast::*;
use crate::diag::{Diags, Loc};
use crate::lexer::{lex, LexOptions};
use crate::parser::{parse, type_name, NEST_COMPILING};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, Read, Write};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The largest message body taken.
const MAX_BODY: usize = 256 << 20;

fn check_deadline_ms() -> u64 {
    env_ms("RDILC_LSP_CHECK_DEADLINE_MS", env_ms("DILC_LSP_CHECK_DEADLINE_MS", 30000))
}

fn wsym_budget_ms() -> u64 {
    env_ms("RDILC_LSP_WSYM_BUDGET_MS", env_ms("DILC_LSP_WSYM_BUDGET_MS", 2000))
}

// ---- what DIL knows by name, for completion and hover --------------------------------

struct Builtin {
    name: &'static str,
    detail: &'static str,
    members: &'static str,
}

const NAMESPACES: &[Builtin] = &[
    Builtin { name: "Math", detail: "namespace", members: "min max abs floor ceil round trunc sqrt pow sin cos atan2 PI" },
    Builtin { name: "Dil", detail: "namespace; Dil.platform: os isDesktop isMobile name version productType apiLevel deviceModel deviceManufacturer arch hostName machineId", members: "rgba hsla darker lighter tint alpha point size rect formatDate callLater btoa atob platform" },
    Builtin { name: "Toast", detail: "Toast.show(text[, Toast.Long])", members: "show Short Long" },
    Builtin { name: "SystemToast", detail: "SystemToast.show(text[, SystemToast.Long]): the system's own toast", members: "show Short Long" },
    Builtin { name: "Notification", detail: "system notifications", members: "show schedule scheduleIn cancel cancelAll requestPermission permitted lastTap tapCount" },
    Builtin { name: "Work", detail: "background work", members: "schedule schedulePeriodic cancel download systemDownload cancelDownload" },
    Builtin { name: "Screen", detail: "the display: width height dpi scale fontScale orientation ...", members: "" },
    Builtin { name: "Application", detail: "the app: state, active, ...", members: "" },
    Builtin { name: "Clipboard", detail: "text", members: "" },
    Builtin { name: "Platform", detail: "vibrate, setFullScreen, setKeepAwake, requestPermission ...", members: "" },
    Builtin { name: "Settings", detail: "persistent settings", members: "" },
    Builtin { name: "console", detail: "namespace", members: "log warn error info debug" },
    Builtin { name: "Date", detail: "Date.now() ...", members: "" },
    Builtin { name: "Calendar", detail: "calendar helpers", members: "" },
    Builtin { name: "String", detail: "String(x), String.fromCharCode, String.fromCodePoint", members: "" },
    Builtin { name: "Number", detail: "Number(x), Number.fromLocaleString", members: "" },
    Builtin { name: "Window", detail: "the window: visibility ...", members: "" },
    Builtin { name: "Material", detail: "attached: theme accent primary foreground background", members: "" },
    Builtin { name: "Layout", detail: "attached: fillWidth fillHeight alignment margins ...", members: "" },
    Builtin { name: "Component", detail: "attached", members: "onCompleted onDestruction" },
    Builtin { name: "Keys", detail: "Keys.onPressed ...", members: "" },
    Builtin { name: "Accessible", detail: "attached: name description role ...", members: "" },
    Builtin { name: "ToolTip", detail: "attached: text visible delay timeout", members: "" },
    Builtin { name: "Theme", detail: "the theme global", members: "" },
];

fn namespace_detail(b: &Builtin) -> String {
    if b.members.is_empty() { b.detail.to_string() } else { format!("{}: {}", b.detail, b.members) }
}

const STATEMENT_KEYWORDS: &[&str] = &["let", "var", "const", "if", "else", "for", "while", "switch", "case", "default", "return", "break", "continue", "true", "false", "null"];
const MEMBER_KEYWORDS: &[&str] = &[
    "id", "property", "readonly property", "required property", "persist property", "default property", "property alias", "property function",
    "function", "signal", "callback", "slot", "enum", "animate", "states", "for", "if", "Component.onCompleted", "Component.onDestruction",
];
const TOP_KEYWORDS: &[&str] = &["import", "enum", "struct", "global", "native", "native type", "native object", "native element", "native struct"];
const TYPE_NAMES: &[&str] = &["int", "real", "bool", "string", "color", "list", "map", "model", "table", "tree", "point", "size", "rect", "font", "image", "url", "var"];
const COMMON_HANDLERS: &[&str] = &[
    "onClicked", "onPressed", "onReleased", "onDoubleClicked", "onTextChanged", "onTextEdited", "onAccepted", "onEditingFinished", "onToggled",
    "onCheckedChanged", "onActivated", "onValueChanged", "onMoved", "onTriggered", "onOpened", "onClosed", "onAboutToShow", "onVisibleChanged",
    "onWidthChanged", "onHeightChanged", "onCurrentIndexChanged", "onCountChanged", "onFinished", "onStarted", "onStopped", "onBackPressed",
    "onSuspended", "onDrop", "onEntered", "onExited", "onPositionChanged",
];

// ---- state the threads share -----------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct Doc {
    path: String,
    text: Text,
    version: i32,
    /// the server's own count of changes, for a check's staleness
    edits: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct FileDiag {
    line: i32,
    col: i32,
    warning: bool,
    msg: String,
}

struct Sent {
    uri: String,
    diags: Vec<FileDiag>,
}

#[derive(Default)]
struct State {
    docs: BTreeMap<String, Doc>,
    roots: Vec<String>,
    overrides: ConfigOverrides,
    controls: String,
    pending: BTreeMap<String, Instant>,
    /// target -> file -> diags
    results: BTreeMap<String, BTreeMap<String, Vec<FileDiag>>>,
    uri_of: BTreeMap<String, String>,
    stop: bool,
}

struct Shared {
    st: Mutex<State>,
    work: Condvar,
    out: Mutex<()>,
    /// what the client was last told, per path_key; held for the whole of publish_all()
    sent: Mutex<BTreeMap<String, Sent>>,
    kill_child: AtomicBool,
    cfg_cache: Mutex<ConfigCache>,
    rdilc: String,
    lint: bool,
    default_style: String,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, j: &Json) {
        let body = json::to_string(j);
        let _g = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = std::io::stdout().lock();
        let _ = write!(out, "Content-Length: {}\r\n\r\n", body.len());
        let _ = out.write_all(body.as_bytes());
        let _ = out.flush();
    }

    fn respond(&self, id: &Json, result: Json) {
        self.send(&Json::obj().set("jsonrpc", Json::s("2.0")).set("id", id.clone()).set("result", result));
    }

    fn respond_error(&self, id: &Json, code: i32, msg: &str) {
        let e = Json::obj().set("code", Json::n(code)).set("message", Json::s(msg));
        self.send(&Json::obj().set("jsonrpc", Json::s("2.0")).set("id", id.clone()).set("error", e));
    }

    fn notify(&self, method: &str, params: Json) {
        self.send(&Json::obj().set("jsonrpc", Json::s("2.0")).set("method", Json::s(method)).set("params", params));
    }

    fn log(&self, text: &str) {
        self.notify("window/logMessage", Json::obj().set("type", Json::n(4)).set("message", Json::s(text)));
    }

    fn config_for(&self, path: &str) -> AppConfig {
        let mut cc = self.cfg_cache.lock().unwrap_or_else(|e| e.into_inner());
        discover_config(path, &self.default_style, Some(&mut cc))
    }

    fn controls(&self) -> String {
        self.lock().controls.clone()
    }

    fn schedule(&self, key: &str, delay_ms: u64) {
        self.lock().pending.insert(key.to_string(), Instant::now() + Duration::from_millis(delay_ms));
        self.work.notify_all();
    }

    fn tmp_dir() -> String {
        let d = std::env::temp_dir().join(format!("rdilc-lsp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d.to_string_lossy().replace('\\', "/")
    }

    fn uri_note(&self, file: &str) {
        let k = path_key(file);
        let mut st = self.lock();
        st.uri_of.entry(k).or_insert_with(|| path_to_uri(&disk_spelling(file)));
    }

    /// Runs `rdilc --check` for one file and files what it prints under it.
    fn check(&self, key: &str) {
        let (path, edits, dirty, ov) = {
            let st = self.lock();
            let Some(d) = st.docs.get(key) else { return };
            // unsaved buffers are what an import should read, not the disk
            let dirty: Vec<(String, String)> =
                st.docs.values().filter(|d| read_text(&d.path).as_deref() != Some(d.text.s.as_str())).map(|d| (d.path.clone(), d.text.s.clone())).collect();
            (d.path.clone(), d.edits, dirty, st.overrides.clone())
        };
        let ext = ext_of(&path);
        if !matches!(ext.as_str(), ".dil" | ".req" | ".qry" | ".nav") {
            return;
        }
        let cfg = self.config_for(&path);
        let mut args = build_check_args(&self.rdilc, &self.controls(), self.lint, &path, &cfg, &ov);
        let tmp = Self::tmp_dir();
        for (n, (p, text)) in dirty.iter().enumerate() {
            let t = format!("{tmp}/{n}.txt");
            let _ = std::fs::write(&t, text);
            args.push("--overlay".into());
            args.push(p.clone());
            args.push(t);
        }
        let Some(ran) = run_process(&args, check_deadline_ms(), Some(&self.kill_child)) else {
            self.log(&format!("rdilc: could not run {}", self.rdilc));
            return;
        };
        if self.kill_child.load(Ordering::Relaxed) {
            return;
        }
        let mut byfile: BTreeMap<String, Vec<FileDiag>> = BTreeMap::new();
        let mut parsed_any = false;
        let mut last_key: Option<String> = None;
        for line in ran.output.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            match parse_diag_line(line) {
                Some((file, d)) => {
                    parsed_any = true;
                    let k = path_key(&file);
                    byfile.entry(k.clone()).or_default().push(d);
                    last_key = Some(k);
                    self.uri_note(&file);
                }
                None => {
                    // the lines after a message that are not one themselves belong to it
                    if let Some(k) = &last_key
                        && let Some(last) = byfile.get_mut(k).and_then(|v| v.last_mut())
                            && !trim(line).is_empty() && !line.starts_with("dilc: ") && !line.starts_with("rdilc: ") {
                                last.msg.push('\n');
                                last.msg.push_str(line);
                            }
                }
            }
        }
        let code = ran.code;
        let crashed = !ran.timed_out && if cfg!(windows) { (code as u32) >= 0xC000_0000 } else { code == -1 };
        let out_trimmed = trim(&ran.output).to_string();
        if ran.timed_out {
            byfile.entry(key.to_string()).or_default().push(FileDiag {
                line: 1,
                col: 1,
                warning: false,
                msg: format!(
                    "rdilc --check did not finish in {} s and was stopped; diagnostics here are incomplete (edit or save to try again)",
                    check_deadline_ms().div_ceil(1000)
                ),
            });
        } else if code != 0 && (crashed || out_trimmed.is_empty()) {
            let num = if crashed { format!("0x{:08X}", code as u32) } else { code.to_string() };
            {
                let st = self.lock();
                if let Some(prev) = st.results.get(key) {
                    for (f, list) in prev {
                        let v = byfile.entry(f.clone()).or_default();
                        for pd in list {
                            if !pd.msg.starts_with("rdilc --check ") {
                                v.push(pd.clone());
                            }
                        }
                    }
                }
            }
            let d = FileDiag {
                line: 1,
                col: 1,
                warning: false,
                msg: format!(
                    "rdilc --check {} (exit code {num}){}; the diagnostics shown are from the last check that finished (edit or save to try again)",
                    if crashed { "crashed" } else { "failed" },
                    if out_trimmed.is_empty() { " without a message" } else { "" }
                ),
            };
            byfile.entry(key.to_string()).or_default().insert(0, d);
        } else if !parsed_any && code != 0 && !ran.output.is_empty() {
            let mut msg = sub(&ran.output, 0, 400).trim_end().to_string();
            let nl = msg.find('\n');
            if let Some(at) = msg.find(": error: ")
                && nl.is_none_or(|n| at < n) {
                    msg = msg[at + 9..].to_string();
                }
            byfile.entry(key.to_string()).or_default().push(FileDiag { line: 1, col: 1, warning: false, msg });
        }
        byfile.entry(key.to_string()).or_default();
        {
            let mut st = self.lock();
            let gone = match st.docs.get(key) {
                None => true,
                Some(d) => d.edits != edits && st.pending.contains_key(key),
            };
            if gone {
                return;
            }
            st.results.insert(key.to_string(), byfile);
        }
        self.publish_all(key);
    }

    /// Everything the checks have found, one publishDiagnostics per file whose list
    /// changed, and always the file just checked.
    fn publish_all(&self, checked: &str) {
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        let mut merged: BTreeMap<String, Vec<FileDiag>> = BTreeMap::new();
        let mut uris: BTreeMap<String, String> = BTreeMap::new();
        let mut texts: BTreeMap<String, Text> = BTreeMap::new();
        let mut stale_uris = Vec::new();
        {
            let st = self.lock();
            for target in st.results.values() {
                for (f, list) in target {
                    let v = merged.entry(f.clone()).or_default();
                    for d in list {
                        if !v.iter().any(|e| e.line == d.line && e.col == d.col && e.msg == d.msg) {
                            v.push(d.clone());
                        }
                    }
                }
            }
            let uri_now = |k: &str| st.uri_of.get(k).cloned().unwrap_or_else(|| path_to_uri(k));
            let mut all: BTreeMap<String, String> = BTreeMap::new();
            for k in merged.keys() {
                all.insert(k.clone(), uri_now(k));
            }
            for k in sent.keys() {
                if !merged.contains_key(k) {
                    all.insert(k.clone(), uri_now(k));
                }
            }
            if !checked.is_empty() && !all.contains_key(checked) {
                all.insert(checked.to_string(), uri_now(checked));
            }
            for (k, uri) in &all {
                let now = merged.get(k).cloned().unwrap_or_default();
                let mut go = k == checked;
                match sent.get(k) {
                    None => go = go || !now.is_empty(),
                    Some(s) => {
                        go = go || s.uri != *uri || s.diags != now;
                        if s.uri != *uri && !s.diags.is_empty() {
                            stale_uris.push(s.uri.clone());
                        }
                    }
                }
                if !go {
                    continue;
                }
                uris.insert(k.clone(), uri.clone());
                if now.is_empty() {
                    sent.remove(k);
                } else {
                    sent.insert(k.clone(), Sent { uri: uri.clone(), diags: now });
                }
                if let Some(d) = st.docs.get(k) {
                    texts.insert(k.clone(), d.text.clone());
                }
            }
        }
        for k in uris.keys() {
            if !texts.contains_key(k) {
                texts.insert(k.clone(), Text::new(read_text(k).unwrap_or_default()));
            }
        }
        for u in stale_uris {
            self.notify("textDocument/publishDiagnostics", Json::obj().set("uri", Json::s(u)).set("diagnostics", Json::arr()));
        }
        for (k, uri) in &uris {
            let mut arr = Json::arr();
            if let Some(list) = merged.get(k) {
                let t = &texts[k];
                for d in list {
                    let from = t.offset_of(Loc::new(d.line, d.col));
                    let to = (from + 1).max(token_end(&t.s, from));
                    arr.add(
                        Json::obj()
                            .set("range", make_range(t, from, to.min(t.s.len())))
                            .set("severity", Json::n(if d.warning { 2 } else { 1 }))
                            .set("source", Json::s("rdilc"))
                            .set("message", Json::s(d.msg.clone())),
                    );
                }
            }
            self.notify("textDocument/publishDiagnostics", Json::obj().set("uri", Json::s(uri.clone())).set("diagnostics", arr));
        }
    }

    fn worker(&self) {
        loop {
            let key;
            {
                let mut st = self.lock();
                loop {
                    if st.stop {
                        return;
                    }
                    if st.pending.is_empty() {
                        st = self.work.wait(st).unwrap_or_else(|e| e.into_inner());
                        continue;
                    }
                    let (k, due) = st.pending.iter().min_by_key(|kv| *kv.1).map(|(k, d)| (k.clone(), *d)).expect("not empty");
                    let now = Instant::now();
                    if due <= now {
                        st.pending.remove(&k);
                        key = k;
                        break;
                    }
                    st = self.work.wait_timeout(st, due - now).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
            self.check(&key);
        }
    }
}

/// `path:line:col: error: message`, a Windows drive letter's colon included; or
/// `path: warning: message` with no position.
fn parse_diag_line(line: &str) -> Option<(String, FileDiag)> {
    let b = line.as_bytes();
    let digits = |from: usize| {
        let mut j = from;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        j
    };
    for i in 0..b.len() {
        if b[i] != b':' || i + 1 >= b.len() || !b[i + 1].is_ascii_digit() {
            continue;
        }
        let j = digits(i + 1);
        if j >= b.len() || b[j] != b':' {
            continue;
        }
        let ln: i32 = line[i + 1..j].parse().unwrap_or(0);
        let k = j + 1;
        let m = digits(k);
        if m == k || m + 1 >= b.len() || b[m] != b':' {
            continue;
        }
        let cl: i32 = line[k..m].parse().unwrap_or(0);
        let mut r = m + 1;
        while r < b.len() && b[r] == b' ' {
            r += 1;
        }
        let err = line[r..].starts_with("error:");
        let warn = line[r..].starts_with("warning:");
        if !err && !warn {
            continue;
        }
        r += if err { 6 } else { 8 };
        while r < b.len() && b[r] == b' ' {
            r += 1;
        }
        return Some((line[..i].to_string(), FileDiag { line: ln.max(1), col: cl.max(1), warning: warn, msg: line[r..].to_string() }));
    }
    for tag in [": warning: ", ": error: "] {
        let Some(at) = line.find(tag) else { continue };
        if at == 0 {
            continue;
        }
        let f = &line[..at];
        if !matches!(ext_of(f).as_str(), ".dil" | ".req" | ".qry" | ".nav") {
            continue;
        }
        return Some((f.to_string(), FileDiag { line: 1, col: 1, warning: tag.as_bytes()[2] == b'w', msg: line[at + tag.len()..].to_string() }));
    }
    None
}

// ---- the main thread's own --------------------------------------------------------------

struct Parsed {
    ast: Option<Rc<File>>,
    text: Text,
    stamp: i64,
    edits: u32,
    live: bool,
    clean: bool,
    imports: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct SymRef {
    path: String,
    line: i32,
    col: i32,
    detail: String,
    kind: String,
    container: String,
    ok: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum K {
    Element,
    Group,
    Function,
    Handler,
    Stmt,
    Decl,
    Foreign,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default)]
struct Frame {
    kind: K,
    elem: String,
    comp: String,
    open: usize,
}

struct CompHit {
    file: Rc<File>,
    idx: usize,
    path: String,
}

impl CompHit {
    fn comp(&self) -> &Component {
        &self.file.components[self.idx]
    }
}

#[derive(Default)]
struct GlobalHit {
    file: Option<Rc<File>>,
    path: String,
    g: Option<usize>,
    e: Option<usize>,
    s: Option<usize>,
    nt: Option<usize>,
    ne: Option<usize>,
}

impl GlobalHit {
    fn any(&self) -> bool {
        self.g.is_some() || self.e.is_some() || self.s.is_some() || self.nt.is_some() || self.ne.is_some()
    }
}

struct WsymEntry {
    name: String,
    container: String,
    kind: i32,
    l1: i32,
    c1: i32,
    l2: i32,
    c2: i32,
}

struct WsymFile {
    stamp: i64,
    uri: String,
    entries: Vec<WsymEntry>,
}

struct Server {
    sh: Arc<Shared>,
    parsed: BTreeMap<String, Parsed>,
    last_good: BTreeMap<String, Rc<File>>,
    last_clean: BTreeMap<String, Rc<File>>,
    control_files: BTreeMap<String, String>,
    control_style: String,
    schema: BTreeMap<String, BTreeSet<String>>,
    schema_loaded: bool,
    wsym_cursor: usize,
    wsym_index: BTreeMap<String, WsymFile>,
    shutdown: bool,
    initialized: bool,
    snippets: bool,
}

fn bs(s: &[u8], a: usize, b: usize) -> String {
    String::from_utf8_lossy(&s[a.min(s.len())..b.min(s.len()).max(a.min(s.len()))]).into_owned()
}

fn upper_first(s: &str) -> bool {
    s.as_bytes().first().is_some_and(|c| c.is_ascii_uppercase())
}

fn mtime_stamp(path: &str) -> Option<i64> {
    let m = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let d = m.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    Some(d.as_nanos() as i64)
}

fn prop_detail(p: &PropDecl) -> String {
    let mut s = String::new();
    if p.persist {
        s += "persist ";
    }
    if p.readonly {
        s += "readonly ";
    }
    if p.required {
        s += "required ";
    }
    if p.is_alias {
        s += "property alias ";
    } else {
        s += &format!("property {} ", type_name(&p.ty));
    }
    s += if p.dotted.is_empty() { &p.name } else { &p.dotted };
    if p.is_alias {
        s += &format!(": {}.{}", p.alias_obj, p.alias_prop);
    }
    s
}

fn func_detail(f: &FuncDecl) -> String {
    let ps: Vec<String> = f.params.iter().map(|p| if p.inferred { p.name.clone() } else { format!("{}: {}", p.name, type_name(&p.ty)) }).collect();
    let mut s = format!("function {}({})", f.name, ps.join(", "));
    if f.ret_declared {
        s += &format!(" -> {}", type_name(&f.ret));
    }
    s
}

fn signal_detail(c: &CallbackDecl) -> String {
    let ps: Vec<String> = c.params.iter().map(|p| if p.name.is_empty() { type_name(&p.ty) } else { format!("{}: {}", p.name, type_name(&p.ty)) }).collect();
    format!("signal {}({})", c.name, ps.join(", "))
}

fn enum_detail(e: &EnumDecl) -> String {
    let items: Vec<&str> = e.items.iter().map(|i| i.name.as_str()).collect();
    format!("enum {} {{ {} }}", e.name, items.join(", "))
}

fn struct_detail(st: &StructDecl) -> String {
    let fs: Vec<String> = st.fields.iter().map(|f| format!("{}: {}", f.name, type_name(&f.ty))).collect();
    format!("struct {} {{ {} }}", st.name, fs.join(", "))
}

fn sref(path: &str, l: Loc, kind: &str, detail: String, container: &str) -> SymRef {
    SymRef { path: path.to_string(), line: l.line, col: l.col, detail, kind: kind.to_string(), container: container.to_string(), ok: true }
}

fn builtin_ref(kind: &str, detail: String) -> SymRef {
    SymRef { ok: true, kind: kind.to_string(), detail, ..SymRef::default() }
}

fn find_id(f: &File, e: ElemId, id: &str) -> Option<ElemId> {
    if f.elem(e).id == id {
        return Some(e);
    }
    f.elem(e).children.iter().find_map(|&c| find_id(f, c, id))
}

fn collect_ids(f: &File, e: ElemId, out: &mut Vec<ElemId>) {
    if !f.elem(e).id.is_empty() {
        out.push(e);
    }
    for &c in &f.elem(e).children {
        collect_ids(f, c, out);
    }
}

/// The component around a line: the last one that starts at or above it.
fn component_at(f: &File, line: i32) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, c) in f.components.iter().enumerate() {
        if c.loc.line <= line && best.is_none_or(|b| c.loc.line >= f.components[b].loc.line) {
            best = Some(i);
        }
    }
    best
}

fn completion_item(label: &str, kind: i32, detail: &str) -> Json {
    let mut j = Json::obj().set("label", Json::s(label)).set("kind", Json::n(kind));
    if !detail.is_empty() {
        j.put("detail", Json::s(detail));
    }
    j
}

fn completion_insert(label: &str, kind: i32, insert: &str, snippet: bool) -> Json {
    let mut j = completion_item(label, kind, "").set("insertText", Json::s(insert));
    if snippet {
        j.put("insertTextFormat", Json::n(2));
    }
    j
}

fn finish_completion(out: BTreeMap<String, Json>, text: &Text, from: usize, to: usize) -> Json {
    let mut items = Json::arr();
    for (k, mut it) in out {
        let ins = it.find("insertText").map(|j| j.as_str().to_string()).unwrap_or_else(|| k.clone());
        it.put("textEdit", Json::obj().set("range", make_range(text, from, to)).set("newText", Json::s(ins)));
        it.put("filterText", Json::s(k));
        items.add(it);
    }
    Json::obj().set("isIncomplete", Json::Bool(false)).set("items", items)
}

/// Whether the word at `b` starts a member: only blanks before it on its line, or the
/// `{` / `;` of a one-line block.
fn member_start(t: &Text, line: i32, b: usize) -> bool {
    let s = t.bytes();
    let ls = t.starts[line as usize];
    let mut p = b;
    while p > ls && (s[p - 1] == b' ' || s[p - 1] == b'\t') {
        p -= 1;
    }
    if p == ls {
        return true;
    }
    (s[p - 1] == b'{' || s[p - 1] == b';') && in_string_or_comment(s, p - 1).is_none()
}

/// The `let` and parameter names visible before `off` in the body whose `{` is at `open`.
fn collect_locals(s: &[u8], open: usize, off: usize, out: &mut BTreeSet<String>) {
    let mut p = open;
    while p > 0 && s[p - 1].is_ascii_whitespace() {
        p -= 1;
    }
    while p > 0 && !matches!(s[p - 1], b')' | b';' | b'}' | b'{' | b'\n') {
        p -= 1;
    }
    if p > 0 && s[p - 1] == b')' {
        let mut q = p - 1;
        let mut depth = 1;
        while q > 0 && depth > 0 {
            q -= 1;
            if s[q] == b')' {
                depth += 1;
            }
            if s[q] == b'(' {
                depth -= 1;
            }
        }
        let params = bs(s, q + 1, p - 1);
        for item in params.split(',') {
            let ib = item.as_bytes();
            let mut a = 0;
            while a < ib.len() && ib[a].is_ascii_whitespace() {
                a += 1;
            }
            let mut b = a;
            while b < ib.len() && is_ident_char(ib[b]) {
                b += 1;
            }
            if b > a {
                out.insert(bs(ib, a, b));
            }
        }
    }
    let mut i = open + 1;
    while i < off && i < s.len() {
        let sk = skip_literal(s, i);
        if sk > i {
            i = sk;
            continue;
        }
        if is_ident_char(s[i]) && (i == 0 || !is_ident_char(s[i - 1])) {
            let mut e = i;
            while e < s.len() && is_ident_char(s[e]) {
                e += 1;
            }
            let w = &s[i..e];
            if w == b"let" || w == b"var" || w == b"const" || w == b"for" {
                let mut a = e;
                loop {
                    while a < s.len() && (s[a] == b' ' || s[a] == b'\t') {
                        a += 1;
                    }
                    let mut b = a;
                    while b < s.len() && is_ident_char(s[b]) {
                        b += 1;
                    }
                    if b == a {
                        break;
                    }
                    out.insert(bs(s, a, b));
                    a = b;
                    if w == b"for" {
                        break;
                    }
                    let mut depth = 0;
                    while a < s.len() && s[a] != b'\n' && s[a] != b';' {
                        if matches!(s[a], b'(' | b'[' | b'{') {
                            depth += 1;
                        }
                        if matches!(s[a], b')' | b']' | b'}') {
                            depth -= 1;
                        }
                        if s[a] == b',' && depth == 0 {
                            break;
                        }
                        a += 1;
                    }
                    if a < s.len() && s[a] == b',' {
                        a += 1;
                    } else {
                        break;
                    }
                }
            }
            i = e;
            continue;
        }
        i += 1;
    }
}

/// The dotted name under the cursor and the segment it is on.
fn name_at(s: &[u8], off: usize) -> Option<(Vec<String>, usize, usize)> {
    let (mut b, mut e) = (off.min(s.len()), off.min(s.len()));
    while b > 0 && is_ident_char(s[b - 1]) {
        b -= 1;
    }
    while e < s.len() && is_ident_char(s[e]) {
        e += 1;
    }
    if b == e {
        return None;
    }
    let mut left = Vec::new();
    let mut p = b;
    while p > 1 && s[p - 1] == b'.' {
        let q = p - 1;
        let mut r = q;
        while r > 0 && is_ident_char(s[r - 1]) {
            r -= 1;
        }
        if r == q {
            break;
        }
        left.push(bs(s, r, q));
        p = r;
    }
    left.reverse();
    left.push(bs(s, b, e));
    Some((left, b, e))
}

struct NavTok {
    at: usize,
    end: usize,
    text: String,
    name: bool,
}

fn nav_tokens(s: &[u8]) -> Vec<NavTok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let sk = skip_literal(s, i);
        if sk > i {
            if s[i] != b'/' {
                out.push(NavTok { at: i, end: sk, text: bs(s, i, sk), name: false });
            }
            i = sk;
            continue;
        }
        if s[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if is_ident_char(s[i]) {
            let mut e = i;
            while e < s.len() && is_ident_char(s[e]) {
                e += 1;
            }
            out.push(NavTok { at: i, end: e, text: bs(s, i, e), name: true });
            i = e;
            continue;
        }
        let n = if s[i..].starts_with(b"->") { 2 } else { 1 };
        out.push(NavTok { at: i, end: i + n, text: bs(s, i, i + n), name: false });
        i += n;
    }
    out
}

/// The text, less comments (a space each) with strings as `""`, of `from..to`, one line.
fn header_of(s: &[u8], from: usize, to: usize) -> String {
    let mut h: Vec<u8> = Vec::new();
    let mut i = from;
    while i < to {
        let sk = skip_literal(s, i);
        if sk > i {
            if s[i] == b'/' {
                h.push(b' ');
            } else {
                h.extend_from_slice(b"\"\"");
            }
            i = sk;
            continue;
        }
        h.push(if s[i] == b'\n' || s[i] == b'\r' { b' ' } else { s[i] });
        i += 1;
    }
    trim(&String::from_utf8_lossy(&h)).to_string()
}

/// What the `{` at `open` starts, from the header before it.
fn classify(s: &[u8], seg_start: usize, open: usize, outer: &[Frame]) -> Frame {
    let mut f = Frame { open, ..Frame::default() };
    let header = header_of(s, seg_start, open);
    let hb = header.as_bytes();
    let word_at = |i: &mut usize| {
        let b = *i;
        while *i < hb.len() && is_ident_char(hb[*i]) {
            *i += 1;
        }
        bs(hb, b, *i)
    };
    let mut i = 0;
    let w1 = word_at(&mut i);
    if outer.last().is_some_and(|o| o.kind == K::Foreign) {
        f.kind = K::Foreign;
        return f;
    }
    if !w1.is_empty() {
        let mut j = i;
        while j < hb.len() && hb[j] == b' ' {
            j += 1;
        }
        let upper = upper_first(&w1);
        if j == hb.len() && (w1 == "native" || w1 == "fragment" || w1 == "vertex") {
            f.kind = K::Foreign;
            return f;
        }
        if j == hb.len() && upper {
            f.kind = K::Element;
            f.elem = w1.clone();
            if outer.is_empty() {
                f.comp = w1;
                f.elem = "Item".into();
            }
            return f;
        }
        if j == hb.len() && !upper && !matches!(w1.as_str(), "else" | "native" | "fragment" | "in" | "out") {
            f.kind = K::Group;
            f.elem = w1;
            return f;
        }
        if j < hb.len() && hb[j] == b':' && upper && outer.is_empty() {
            let mut k = j + 1;
            while k < hb.len() && hb[k] == b' ' {
                k += 1;
            }
            let base = word_at(&mut k);
            if !base.is_empty() && k == hb.len() {
                f.kind = K::Element;
                f.comp = w1;
                f.elem = base;
                return f;
            }
        }
        if upper && hb[j.min(hb.len())..].starts_with(b"on ") {
            f.kind = K::Element;
            f.elem = w1;
            return f;
        }
        if w1 == "function" || (w1 == "property" && header.contains("function")) {
            f.kind = K::Function;
            return f;
        }
        if matches!(w1.as_str(), "enum" | "struct" | "global" | "native") {
            f.kind = K::Decl;
            return f;
        }
        if matches!(w1.as_str(), "if" | "for" | "while" | "else" | "switch") {
            let in_body = outer.last().is_some_and(|o| matches!(o.kind, K::Function | K::Handler | K::Stmt));
            f.kind = if in_body { K::Stmt } else { K::Other };
            if !in_body
                && let Some(o) = outer.last() {
                    f.kind = o.kind;
                    f.elem = o.elem.clone();
                    f.comp = o.comp.clone();
                }
            return f;
        }
    }
    // `onClicked:`, `Component.onCompleted:`, `x:` -- a block after a colon
    if let Some(colon) = header.rfind(':') {
        if colon + 1 == header.len() {
            let name = trim(&header[..colon]);
            let last = name.rfind('.').map_or(name, |d| &name[d + 1..]);
            f.kind = if last.len() > 2 && last.starts_with("on") && last.as_bytes()[2].is_ascii_uppercase() { K::Handler } else { K::Stmt };
            return f;
        }
        // `x: Kind {` -- an element as a value
        let mut k = colon + 1;
        while k < hb.len() && hb[k] == b' ' {
            k += 1;
        }
        let kind = word_at(&mut k);
        if upper_first(&kind) {
            f.kind = K::Element;
            f.elem = kind;
            return f;
        }
    }
    if outer.last().is_some_and(|o| matches!(o.kind, K::Function | K::Handler | K::Stmt)) {
        f.kind = K::Stmt;
        return f;
    }
    f.kind = K::Other;
    f
}

/// The blocks that enclose `off`, outermost first.
fn frames_at(s: &[u8], off: usize) -> Vec<Frame> {
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0;
    let mut seg_start = 0;
    let mut line_start = 0;
    let mut line_code = false;
    let mut prev_line: Option<usize> = None;
    let mut pdepth = 0;
    let mut item_start: Option<usize> = None;
    macro_rules! reset {
        ($at:expr) => {{
            seg_start = $at;
            line_start = $at;
            line_code = false;
            prev_line = None;
            pdepth = 0;
            item_start = None;
        }};
    }
    while i < off && i < s.len() {
        let sk = skip_literal(s, i);
        if sk > i {
            if s[i] != b'/' {
                line_code = true;
            }
            i = sk;
            continue;
        }
        let c = s[i];
        match c {
            b'{' => {
                let mut h = if line_code { line_start } else { prev_line.unwrap_or(seg_start) };
                if h < seg_start {
                    h = seg_start;
                }
                if let Some(it) = item_start
                    && it > h {
                        h = it;
                    }
                let fr = classify(s, h, i, &stack);
                stack.push(fr);
                reset!(i + 1);
            }
            b',' => item_start = Some(i + 1),
            b'}' => {
                stack.pop();
                reset!(i + 1);
            }
            b';' => reset!(i + 1),
            b'(' | b'[' => {
                pdepth += 1;
                line_code = true;
                item_start = if c == b'[' { Some(i + 1) } else { None };
            }
            b')' | b']' => {
                pdepth = (pdepth - 1).max(0);
                line_code = true;
                item_start = None;
            }
            b'\n' => {
                if pdepth == 0 {
                    if line_code {
                        prev_line = Some(line_start);
                    }
                    line_start = i + 1;
                    line_code = false;
                }
            }
            c if !c.is_ascii_whitespace() => line_code = true,
            _ => {}
        }
        i += 1;
    }
    stack
}

struct Cursor {
    path: String,
    text: Text,
    off: usize,
    line: i32,
}

impl Server {
    // -- parsed sources ------------------------------------------------------------------

    fn parsed(&mut self, path: &str) -> Option<&Parsed> {
        let key = path_key(path);
        let live = {
            let st = self.sh.lock();
            st.docs.get(&key).map(|d| (d.version as i64, d.edits, d.text.s.clone()))
        };
        let (stamp, edits) = match &live {
            Some((v, e, _)) => (*v, *e),
            None => (mtime_stamp(path)?, 0),
        };
        if let Some(p) = self.parsed.get(&key)
            && p.stamp == stamp && p.edits == edits && p.live == live.is_some() {
                return self.parsed.get(&key);
            }
        let text = match live.as_ref() {
            Some(l) => l.2.clone(),
            None => read_text(path)?,
        };
        let mut p = Parsed { ast: None, text: Text::new(text.clone()), stamp, edits, live: live.is_some(), clean: false, imports: Vec::new() };
        if ext_of(path) == ".dil" {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut d = Diags::new(path);
                let toks = lex(&text, &mut d, LexOptions::default());
                let f = parse(&toks, &mut d, false, NEST_COMPILING);
                (f, !d.failed())
            }));
            match r {
                Ok((f, clean)) => {
                    p.ast = Some(Rc::new(f));
                    p.clean = clean;
                }
                Err(_) => p.ast = Some(Rc::new(File::default())),
            }
            let dir = parent_of(path);
            if let Some(f) = &p.ast {
                p.imports = f.imports.iter().map(|i| join_normal(&dir, &i.path)).collect();
            }
        }
        self.parsed.insert(key.clone(), p);
        self.parsed.get(&key)
    }

    /// The last parse that had something in it.
    fn ast_of(&mut self, path: &str) -> Option<Rc<File>> {
        let key = path_key(path);
        let (ast, clean) = {
            let p = self.parsed(path)?;
            (p.ast.clone()?, p.clean)
        };
        if clean {
            self.last_clean.insert(key.clone(), ast.clone());
        }
        let has = !ast.components.is_empty() || !ast.enums.is_empty() || !ast.structs.is_empty() || !ast.globals.is_empty() || !ast.native_types.is_empty() || !ast.native_elements.is_empty();
        if has {
            self.last_good.insert(key, ast.clone());
            return Some(ast);
        }
        Some(self.last_good.get(&key).cloned().unwrap_or(ast))
    }

    /// The last parse WITHOUT an error.
    fn clean_ast_of(&mut self, path: &str) -> Option<Rc<File>> {
        let f = self.ast_of(path);
        let clean = self.parsed.get(&path_key(path)).is_none_or(|p| p.clean);
        if clean {
            return f;
        }
        self.last_clean.get(&path_key(path)).cloned().or(f)
    }

    fn imports_of(&mut self, path: &str) -> Vec<String> {
        self.parsed(path).map(|p| p.imports.clone()).unwrap_or_default()
    }

    // -- the app's controls and schema ---------------------------------------------------

    fn load_schema(&mut self) {
        if self.schema_loaded {
            return;
        }
        self.schema_loaded = true;
        let mut out = String::new();
        crate::sema::element_tables::dump_schema(&mut out);
        for line in out.lines() {
            if let Some((k, p)) = line.split_once(' ') {
                self.schema.entry(k.to_string()).or_default().insert(p.to_string());
            }
        }
    }

    fn load_controls(&mut self, style: &str) {
        if self.control_style == style && !self.control_files.is_empty() {
            return;
        }
        self.control_style = style.to_string();
        self.control_files.clear();
        let controls = self.sh.controls();
        let mut subs = crate::loader::style_dirs(&controls, style);
        subs.push("common".to_string());
        for sub in &subs {
            let dir = std::path::Path::new(&controls).join(sub);
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for f in entries {
                if f.extension().is_none_or(|e| e != "dil") {
                    continue;
                }
                let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let mut name = String::new();
                let mut up = true;
                for c in stem.chars() {
                    if c == '_' {
                        up = true;
                        continue;
                    }
                    name.push(if up { c.to_ascii_uppercase() } else { c });
                    up = false;
                }
                self.control_files.entry(name).or_insert_with(|| f.to_string_lossy().replace('\\', "/"));
            }
        }
    }

    /// The style the editor works in: the initializationOptions override, else the app's.
    fn style_for(&self, path: &str) -> String {
        {
            let st = self.sh.lock();
            if st.overrides.set && !st.overrides.style.is_empty() {
                return st.overrides.style.clone();
            }
        }
        self.sh.config_for(path).style
    }

    // -- symbols -------------------------------------------------------------------------

    fn find_component(&mut self, name: &str, from: &str) -> Option<CompHit> {
        let mut seen = BTreeSet::new();
        if let Some(h) = self.find_component_in(name, from, &mut seen) {
            return Some(h);
        }
        let style = self.style_for(from);
        self.load_controls(&style);
        let file = self.control_files.get(name).cloned()?;
        let f = self.ast_of(&file)?;
        let idx = f.components.iter().position(|c| c.name == name)?;
        Some(CompHit { file: f, idx, path: file })
    }

    fn find_component_in(&mut self, name: &str, path: &str, seen: &mut BTreeSet<String>) -> Option<CompHit> {
        if !seen.insert(path_key(path)) {
            return None;
        }
        let f = self.ast_of(path)?;
        if let Some(idx) = f.components.iter().position(|c| c.name == name) {
            return Some(CompHit { file: f, idx, path: path.to_string() });
        }
        for imp in self.imports_of(path) {
            if let Some(h) = self.find_component_in(name, &imp, seen) {
                return Some(h);
            }
        }
        None
    }

    fn find_global_in(&mut self, name: &str, path: &str, seen: &mut BTreeSet<String>) -> GlobalHit {
        if !seen.insert(path_key(path)) {
            return GlobalHit::default();
        }
        let Some(f) = self.ast_of(path) else { return GlobalHit::default() };
        let mut h = GlobalHit { file: Some(f.clone()), path: path.to_string(), ..GlobalHit::default() };
        if let Some(i) = f.globals.iter().position(|g| g.name == name) {
            h.g = Some(i);
            return h;
        }
        if let Some(i) = f.enums.iter().position(|g| g.name == name) {
            h.e = Some(i);
            return h;
        }
        if let Some(i) = f.structs.iter().position(|g| g.name == name) {
            h.s = Some(i);
            return h;
        }
        if let Some(i) = f.native_types.iter().position(|g| g.name == name) {
            h.nt = Some(i);
            return h;
        }
        if let Some(i) = f.native_elements.iter().position(|g| g.name == name) {
            h.ne = Some(i);
            return h;
        }
        for imp in self.imports_of(path) {
            let r = self.find_global_in(name, &imp, seen);
            if r.any() {
                return r;
            }
        }
        GlobalHit::default()
    }

    fn find_global(&mut self, name: &str, path: &str) -> GlobalHit {
        let mut seen = BTreeSet::new();
        let h = self.find_global_in(name, path, &mut seen);
        if h.any() {
            return h;
        }
        // the Theme global lives in the style's theme.dil
        let style = self.style_for(path);
        let controls = self.sh.controls();
        let mut subs = crate::loader::style_dirs(&controls, &style);
        subs.push("common".to_string());
        for sub in &subs {
            let t = std::path::Path::new(&controls).join(sub).join("theme.dil");
            if t.exists() {
                let mut seen2 = BTreeSet::new();
                let g2 = self.find_global_in(name, &t.to_string_lossy().replace('\\', "/"), &mut seen2);
                if g2.g.is_some() || g2.e.is_some() || g2.s.is_some() {
                    return g2;
                }
            }
        }
        GlobalHit::default()
    }

    /// A property, function or signal of a component, following its base.
    fn find_member(&mut self, h: &CompHit, name: &str, depth: i32) -> SymRef {
        let c = h.comp();
        if let Some(p) = c.props.iter().find(|p| p.name == name || p.dotted == name) {
            return sref(&h.path, p.loc, "property", prop_detail(p), &c.name);
        }
        if let Some(f) = c.funcs.iter().find(|f| f.name == name) {
            return sref(&h.path, f.loc, "function", func_detail(f), &c.name);
        }
        if let Some(s) = c.callbacks.iter().find(|s| s.name == name) {
            return sref(&h.path, s.loc, "signal", signal_detail(s), &c.name);
        }
        if depth < 8 && !c.base.is_empty() {
            let base = c.base.clone();
            if let Some(b) = self.find_component(&base, &h.path)
                && !(Rc::ptr_eq(&b.file, &h.file) && b.idx == h.idx) {
                    return self.find_member(&b, name, depth + 1);
                }
        }
        SymRef::default()
    }

    fn resolve_global_member(h: &GlobalHit, member: &str) -> SymRef {
        let Some(f) = &h.file else { return SymRef::default() };
        if let Some(g) = h.g.map(|i| &f.globals[i]) {
            if let Some(p) = g.props.iter().find(|p| p.name == member || p.dotted == member) {
                return sref(&h.path, p.loc, "property", prop_detail(p), &g.name);
            }
            if let Some(x) = g.funcs.iter().find(|x| x.name == member) {
                return sref(&h.path, x.loc, "function", func_detail(x), &g.name);
            }
            if let Some(s) = g.signals.iter().find(|s| s.name == member) {
                return sref(&h.path, s.loc, "signal", signal_detail(s), &g.name);
            }
        }
        if let Some(e) = h.e.map(|i| &f.enums[i])
            && let Some(it) = e.items.iter().find(|it| it.name == member) {
                return sref(&h.path, it.loc, "enum member", format!("{}.{}", e.name, it.name), &e.name);
            }
        if let Some(s) = h.s.map(|i| &f.structs[i])
            && let Some(fd) = s.fields.iter().find(|fd| fd.name == member) {
                return sref(&h.path, fd.loc, "field", format!("{}: {}", fd.name, type_name(&fd.ty)), &s.name);
            }
        if let Some(n) = h.ne.map(|i| &f.native_elements[i]) {
            if let Some(p) = n.props.iter().find(|p| p.name == member) {
                return sref(&h.path, p.loc, "property", prop_detail(p), &n.name);
            }
            if let Some(x) = n.funcs.iter().find(|x| x.name == member) {
                return sref(&h.path, x.loc, "function", func_detail(x), &n.name);
            }
            if let Some(s) = n.signals.iter().find(|s| s.name == member) {
                return sref(&h.path, s.loc, "signal", signal_detail(s), &n.name);
            }
        }
        SymRef::default()
    }

    fn resolve_global(h: &GlobalHit) -> SymRef {
        let Some(f) = &h.file else { return SymRef::default() };
        if let Some(g) = h.g.map(|i| &f.globals[i]) {
            return sref(&h.path, g.loc, "global", format!("global {}", g.name), "");
        }
        if let Some(e) = h.e.map(|i| &f.enums[i]) {
            return sref(&h.path, e.loc, "enum", enum_detail(e), "");
        }
        if let Some(s) = h.s.map(|i| &f.structs[i]) {
            return sref(&h.path, s.loc, "struct", struct_detail(s), "");
        }
        if let Some(n) = h.nt.map(|i| &f.native_types[i]) {
            return sref(&h.path, n.loc, "native type", format!("native type {} class \"{}\"", n.name, n.cls), "");
        }
        if let Some(n) = h.ne.map(|i| &f.native_elements[i]) {
            return sref(&h.path, n.loc, "native element", format!("native {}{}", if n.object { "object " } else { "element " }, n.name), "");
        }
        SymRef::default()
    }

    /// The built-in kind a component (or a built-in kind) is: "" when none.
    fn schema_kind_of(&mut self, kind: &str, path: &str) -> String {
        self.load_schema();
        let mut k = kind.to_string();
        let mut from = path.to_string();
        for _ in 0..8 {
            if k.is_empty() {
                break;
            }
            if self.schema.contains_key(&k) {
                return k;
            }
            let Some(h) = self.find_component(&k, &from) else { break };
            if h.comp().base == k {
                break;
            }
            k = h.comp().base.clone();
            from = h.path.clone();
        }
        String::new()
    }

    /// What the names under the cursor refer to.
    fn resolve(&mut self, path: &str, line: i32, chain: &[String], enclosing_kind: &str) -> SymRef {
        if chain.is_empty() {
            return SymRef::default();
        }
        let Some(f) = self.ast_of(path) else { return SymRef::default() };
        let comp = component_at(&f, line);
        let first = &chain[0];

        if chain.len() == 1 && !enclosing_kind.is_empty() {
            if let Some(h) = self.find_component(enclosing_kind, path) {
                let r = self.find_member(&h, first, 0);
                if r.ok {
                    return r;
                }
                let fb = first.as_bytes();
                if fb.len() > 2 && first.starts_with("on") && fb[2].is_ascii_uppercase() {
                    let mut sig = first[2..].to_string();
                    sig.replace_range(0..1, &sig[0..1].to_ascii_lowercase());
                    if sig.len() > 7 && sig.ends_with("Changed") {
                        sig.truncate(sig.len() - 7);
                    }
                    let r = self.find_member(&h, &sig, 0);
                    if r.ok {
                        return r;
                    }
                }
            }
            let sk = self.schema_kind_of(enclosing_kind, path);
            if !sk.is_empty() {
                let mut prop = first.clone();
                let pb = prop.as_bytes();
                if pb.len() > 9 && prop.starts_with("on") && pb[2].is_ascii_uppercase() && prop.ends_with("Changed") {
                    prop = prop[2..prop.len() - 7].to_string();
                    prop.replace_range(0..1, &prop[0..1].to_ascii_lowercase());
                }
                if self.schema.get(&sk).is_some_and(|s| s.contains(&prop)) {
                    return builtin_ref("property", format!("{sk}.{prop}  (built-in)"));
                }
            }
        }

        if let Some(ci) = comp {
            let me = CompHit { file: f.clone(), idx: ci, path: path.to_string() };
            let r = self.find_member(&me, first, 0);
            if r.ok && chain.len() == 1 {
                return r;
            }
            if let Some(root) = f.components[ci].root
                && let Some(e) = find_id(&f, root, first) {
                    let ekind = f.elem(e).kind.clone();
                    if chain.len() == 1 {
                        return sref(path, f.elem(e).loc, "id", format!("id: {first}  ({ekind})"), &f.components[ci].name);
                    }
                    if e == root {
                        let m = self.find_member(&me, &chain[1], 0);
                        if m.ok {
                            return m;
                        }
                    }
                    if let Some(h) = self.find_component(&ekind, path) {
                        let m = self.find_member(&h, &chain[1], 0);
                        if m.ok {
                            return m;
                        }
                    }
                    self.load_schema();
                    if self.schema.get(&ekind).is_some_and(|s| s.contains(&chain[1])) {
                        return builtin_ref("property", format!("{ekind}.{}  (built-in)", chain[1]));
                    }
                }
        }

        let g = self.find_global(first, path);
        if g.any() {
            if chain.len() >= 2 {
                let m = Self::resolve_global_member(&g, &chain[1]);
                if m.ok {
                    return m;
                }
            }
            return Self::resolve_global(&g);
        }

        if let Some(h) = self.find_component(first, path) {
            if chain.len() >= 2 {
                let m = self.find_member(&h, &chain[1], 0);
                if m.ok {
                    return m;
                }
            }
            let c = h.comp();
            return sref(&h.path, c.loc, "component", format!("component {} : {}", c.name, c.base), "");
        }

        self.load_schema();
        if self.schema.contains_key(first) {
            return builtin_ref("element", format!("element {first}  (built-in)"));
        }
        if let Some(b) = NAMESPACES.iter().find(|b| b.name == first) {
            return builtin_ref("namespace", format!("{}  ({})", b.name, namespace_detail(b)));
        }
        SymRef::default()
    }

    // -- completion ------------------------------------------------------------------------

    /// The properties an element of `kind` takes.
    fn kind_members(&mut self, kind: &str, path: &str, out: &mut BTreeMap<String, Json>, depth: i32) {
        if depth > 8 || kind.is_empty() {
            return;
        }
        self.load_schema();
        if let Some(s) = self.schema.get(kind) {
            for n in s {
                out.entry(n.clone()).or_insert_with(|| completion_item(n, 10, kind));
            }
        }
        if let Some(h) = self.find_component(kind, path) {
            let c = h.comp();
            for p in &c.props {
                let n = if p.dotted.is_empty() { &p.name } else { &p.dotted };
                out.insert(n.clone(), completion_item(n, 10, &prop_detail(p)));
            }
            for f in &c.funcs {
                out.insert(f.name.clone(), completion_item(&f.name, 2, &func_detail(f)));
            }
            for cb in &c.callbacks {
                let mut on = format!("on{}", cb.name);
                if on.len() > 2 {
                    on.replace_range(2..3, &on[2..3].to_ascii_uppercase());
                }
                out.insert(on.clone(), completion_item(&on, 23, &signal_detail(cb)));
            }
            if c.base != kind {
                let (base, hp) = (c.base.clone(), h.path.clone());
                self.kind_members(&base, &hp, out, depth + 1);
            }
        }
    }

    fn import_completion(&mut self, text: &Text, path: &str, from: usize, off: usize, to: usize) -> Json {
        let s = text.bytes();
        let typed = bs(s, from, off);
        let slash = typed.rfind('/');
        let dir = slash.map_or(String::new(), |sl| typed[..=sl].to_string());
        let seg_from = from + slash.map_or(0, |sl| sl + 1);
        let mut seg_to = off;
        while seg_to < to && s[seg_to] != b'/' && s[seg_to] != b'"' {
            seg_to += 1;
        }
        let mut out = BTreeMap::new();
        let base = std::path::Path::new(&parent_of(path)).join(&dir);
        if let Ok(rd) = std::fs::read_dir(&base) {
            for (n, e) in rd.flatten().enumerate() {
                if n >= 2000 {
                    break;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if name.is_empty() || name.starts_with('.') {
                    continue;
                }
                if e.path().is_dir() {
                    if matches!(name.as_str(), "build" | "out" | "node_modules" | "target") {
                        continue;
                    }
                    out.insert(format!("{name}/"), completion_item(&format!("{name}/"), 19, "folder"));
                } else if ext_of(&name) == ".dil" && path_key(&e.path().to_string_lossy()) != path_key(path) {
                    out.insert(name.clone(), completion_item(&name, 17, "DIL file"));
                }
            }
        }
        if dir.is_empty() || dir == "./" || dir.ends_with("../") {
            out.insert("../".into(), completion_item("../", 19, "folder"));
        }
        finish_completion(out, text, seg_from, seg_to)
    }

    fn all_element_kinds(&mut self, path: &str, out: &mut BTreeMap<String, Json>) {
        self.load_schema();
        for k in self.schema.keys() {
            out.insert(k.clone(), completion_item(k, 7, "element"));
        }
        let style = self.style_for(path);
        self.load_controls(&style);
        for k in self.control_files.keys() {
            if k != "Theme" {
                out.insert(k.clone(), completion_item(k, 7, "control"));
            }
        }
        let mut seen = BTreeSet::new();
        let mut todo = vec![path.to_string()];
        while let Some(fp) = todo.pop() {
            if !seen.insert(path_key(&fp)) {
                continue;
            }
            let Some(f) = self.ast_of(&fp) else { continue };
            let fname = std::path::Path::new(&fp).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            for c in &f.components {
                out.insert(c.name.clone(), completion_item(&c.name, 7, &format!("component in {fname}")));
            }
            for n in &f.native_elements {
                out.insert(n.name.clone(), completion_item(&n.name, 7, "native element"));
            }
            let mut imps = self.imports_of(&fp);
            imps.reverse();
            todo.extend(imps);
        }
    }

    fn global_names(&mut self, path: &str, out: &mut BTreeMap<String, Json>) {
        let mut seen = BTreeSet::new();
        let mut walk = |me: &mut Self, start: String, seen: &mut BTreeSet<String>| {
            let mut todo = vec![start];
            while let Some(fp) = todo.pop() {
                if !seen.insert(path_key(&fp)) {
                    continue;
                }
                let Some(f) = me.ast_of(&fp) else { continue };
                for g in &f.globals {
                    out.insert(g.name.clone(), completion_item(&g.name, 9, "global"));
                }
                for e in &f.enums {
                    out.insert(e.name.clone(), completion_item(&e.name, 13, "enum"));
                }
                for s in &f.structs {
                    out.insert(s.name.clone(), completion_item(&s.name, 22, "struct"));
                }
                for n in &f.native_types {
                    out.insert(n.name.clone(), completion_item(&n.name, 7, "native type"));
                }
                for n in &f.native_elements {
                    out.insert(n.name.clone(), completion_item(&n.name, 7, if n.object { "native object" } else { "native element" }));
                }
                let mut imps = me.imports_of(&fp);
                imps.reverse();
                todo.extend(imps);
            }
        };
        walk(self, path.to_string(), &mut seen);
        let style = self.style_for(path);
        let controls = self.sh.controls();
        let theme = std::path::Path::new(&controls).join(&style).join("theme.dil");
        let t = if theme.exists() { theme } else { std::path::Path::new(&controls).join("common").join("theme.dil") };
        walk(self, t.to_string_lossy().replace('\\', "/"), &mut seen);
    }

    fn nav_completion(&mut self, text: &Text, path: &str, word: &str, dot: Option<usize>, wb: usize, out: &mut BTreeMap<String, Json>) {
        let toks = nav_tokens(text.bytes());
        let mut files = Vec::new();
        for k in 0..toks.len().saturating_sub(1) {
            if toks[k].name && toks[k].text == "import" && toks[k + 1].text.len() >= 2 && toks[k + 1].text.starts_with('"') {
                let rel = &toks[k + 1].text[1..toks[k + 1].text.len() - 1];
                let imp = join_normal(&parent_of(path), rel);
                if let Some(f) = self.ast_of(&imp) {
                    files.push(f);
                }
            }
        }
        if let Some(dot) = dot {
            let head = &word[..dot];
            for f in &files {
                for e in &f.enums {
                    if e.name == head {
                        for it in &e.items {
                            out.insert(it.name.clone(), completion_item(&it.name, 20, &e.name));
                        }
                    }
                }
            }
            return;
        }
        let prev = toks.iter().rfind(|t| t.end <= wb);
        if prev.is_some_and(|p| p.text == "over") {
            for k in 0..toks.len().saturating_sub(1) {
                if toks[k].text == "route" && toks[k + 1].name {
                    out.insert(toks[k + 1].text.clone(), completion_item(&toks[k + 1].text, 3, "route"));
                }
            }
            return;
        }
        for k in ["routes", "route", "import", "path", "popup", "over", "reload", "keep", "true", "false"] {
            out.insert(k.into(), completion_item(k, 14, ""));
        }
        for k in ["int", "real", "bool", "string", "color", "list<int>", "list<string>"] {
            out.insert(k.into(), completion_item(k, 25, ""));
        }
        for f in &files {
            for e in &f.enums {
                out.insert(e.name.clone(), completion_item(&e.name, 13, "enum"));
            }
            for st in &f.structs {
                if !st.builtin {
                    out.insert(st.name.clone(), completion_item(&st.name, 22, "struct"));
                }
            }
        }
    }

    /// An id's element kind: in this parse, the last clean one, or the text.
    fn find_elem_id(&mut self, name: &str, f: &Option<Rc<File>>, fclean: &Option<Rc<File>>, comp: Option<usize>, line: i32, s: &[u8]) -> String {
        if let (Some(f), Some(ci)) = (f, comp)
            && let Some(root) = f.components[ci].root
                && let Some(e) = find_id(f, root, name) {
                    return f.elem(e).kind.clone();
                }
        if let Some(fc) = fclean
            && f.as_ref().is_none_or(|f| !Rc::ptr_eq(f, fc))
                && let Some(cc) = component_at(fc, line + 1)
                    && let Some(root) = fc.components[cc].root
                        && let Some(e) = find_id(fc, root, name) {
                            return fc.elem(e).kind.clone();
                        }
        if name.is_empty() || !is_ident_char(name.as_bytes()[0]) {
            return String::new();
        }
        let nb = name.as_bytes();
        let mut from = 0;
        while let Some(rel) = find_bytes(&s[from..], nb) {
            let at = from + rel;
            from = at + 1;
            if (at > 0 && is_ident_char(s[at - 1])) || (at + nb.len() < s.len() && is_ident_char(s[at + nb.len()])) {
                continue;
            }
            let mut q = at;
            while q > 0 && (s[q - 1] == b' ' || s[q - 1] == b'\t') {
                q -= 1;
            }
            if q == 0 || s[q - 1] != b':' {
                continue;
            }
            q -= 1;
            while q > 0 && (s[q - 1] == b' ' || s[q - 1] == b'\t') {
                q -= 1;
            }
            if q < 2 || &s[q - 2..q] != b"id" || (q > 2 && is_ident_char(s[q - 3])) {
                continue;
            }
            if in_string_or_comment(s, at).is_some() {
                continue;
            }
            let fr = frames_at(s, at);
            if let Some(last) = fr.last()
                && last.kind == K::Element {
                    return if last.comp.is_empty() { last.elem.clone() } else { last.comp.clone() };
                }
        }
        String::new()
    }

    fn on_completion(&mut self, params: &Json) -> Json {
        let empty = Json::obj().set("isIncomplete", Json::Bool(false)).set("items", Json::arr());
        let uri = params.find("textDocument").map(|t| t.str("uri")).unwrap_or_default();
        let Some(pos) = params.find("position") else { return empty };
        let (path, text) = {
            let st = self.sh.lock();
            match st.docs.get(&path_key(&uri_to_path(&uri))) {
                Some(d) => (d.path.clone(), d.text.clone()),
                None => return empty,
            }
        };
        let line = text.clamp_line(pos.integer("line", 0));
        let ch = pos.integer("character", 0).max(0);
        let off = text.offset(line, ch);
        let s = text.bytes();
        let ext = ext_of(&path);
        let mut out: BTreeMap<String, Json> = BTreeMap::new();

        if ext == ".dil" || ext == ".nav" {
            let ls = text.starts[line as usize];
            let le = text.line_end(line as usize);
            let ln = bs(s, ls, le);
            if let Some(imp) = ln.find("import")
                && let Some(q1) = ln[imp..].find('"').map(|q| q + imp)
                    && trim(&ln[..imp]).is_empty() && trim(&ln[imp + 6..q1]).is_empty() && off > ls + q1 {
                        let q2 = ln[q1 + 1..].find('"').map(|q| q + q1 + 1);
                        if q2.is_none_or(|q2| off <= ls + q2) {
                            return self.import_completion(&text, &path, ls + q1 + 1, off, q2.map_or(le, |q2| ls + q2));
                        }
                    }
        }

        if let Some(in_comment) = in_string_or_comment(s, off) {
            let mut b = off;
            while b > text.starts[line as usize] && !matches!(s[b - 1], b'{' | b'}' | b'"') {
                b -= 1;
            }
            let hole = b > text.starts[line as usize] && s[b - 1] == b'{';
            if in_comment || !hole || ext != ".dil" {
                return empty;
            }
        }

        let mut wb = off;
        while wb > text.starts[line as usize] && (is_ident_char(s[wb - 1]) || s[wb - 1] == b'.') {
            wb -= 1;
        }
        let word = bs(s, wb, off);
        let dot = word.rfind('.');
        let seg_start = dot.map_or(wb, |d| wb + d + 1);
        let mut seg_end = off;
        while seg_end < s.len() && is_ident_char(s[seg_end]) {
            seg_end += 1;
        }

        if ext == ".nav" {
            self.nav_completion(&text, &path, &word, dot, wb, &mut out);
            return finish_completion(out, &text, seg_start, seg_end);
        }

        if ext == ".req" || ext == ".qry" {
            const REQ: &[&str] = &["id", "use request", "base", "url", "verb", "header", "param", "timeout", "retry", "redirects", "cookies", "proxy", "agent", "tls", "auth", "result", "discard", "body", "Service"];
            const QRY: &[&str] = &[
                "Database", "Migration", "id", "table", "query", "returns", "unchecked", "use", "property", "require", "source", "connection", "versions", "version", "sql", "entity",
                "map", "kind", "where", "set", "order", "limit", "offset", "instance", "instances", "conflict", "into", "native", "Baseline", "ensure column", "allow extra",
            ];
            for k in if ext == ".req" { REQ } else { QRY } {
                out.insert(k.to_string(), completion_item(k, 14, ""));
            }
            let mut i = 0;
            while i + 1 < s.len() {
                let sk = skip_literal(s, i);
                if sk > i {
                    i = sk;
                    continue;
                }
                if s[i].is_ascii_uppercase() && (i == 0 || !is_ident_char(s[i - 1])) {
                    let mut e = i;
                    while e < s.len() && is_ident_char(s[e]) {
                        e += 1;
                    }
                    let mut j = e;
                    while j < s.len() && (s[j] == b' ' || s[j] == b'\t') {
                        j += 1;
                    }
                    if j < s.len() && s[j] == b'{' {
                        let n = bs(s, i, e);
                        out.insert(n.clone(), completion_item(&n, 7, "block"));
                    }
                    i = e;
                    continue;
                }
                i += 1;
            }
            return finish_completion(out, &text, seg_start, seg_end);
        }

        let frames = frames_at(s, off);
        let top = frames.last().cloned();

        let mut before: Vec<u8> = s[text.starts[line as usize]..wb].to_vec();
        let mut b = 0;
        while b + 1 < before.len() {
            if before[b] == b'/' && before[b + 1] == b'*' {
                let Some(ce) = find_bytes(&before[b + 2..], b"*/").map(|x| x + b + 2) else { break };
                for c in &mut before[b..ce + 2] {
                    *c = b' ';
                }
                b = ce + 2;
            } else {
                b += 1;
            }
        }
        let mut btrim = trim(&String::from_utf8_lossy(&before)).to_string();
        if !btrim.is_empty() && member_start(&text, line, wb) {
            btrim.clear();
        }

        if frames.iter().any(|f| f.kind == K::Foreign) {
            return empty;
        }

        let f = self.ast_of(&path);
        let comp = f.as_ref().and_then(|f| component_at(f, line + 1));
        let fclean = self.clean_ast_of(&path);

        if let Some(dot) = dot {
            let left = word[..dot].to_string();
            let d2 = left.find('.');
            let head = d2.map_or(left.clone(), |d| left[..d].to_string());
            let root_id = |f: &Option<Rc<File>>| -> Option<String> {
                let f = f.as_ref()?;
                let root = f.components[comp?].root?;
                Some(f.elem(root).id.clone())
            };
            if d2.is_none() {
                let mut handled = false;
                if root_id(&f).as_deref() == Some(head.as_str()) {
                    let cname = f.as_ref().unwrap().components[comp.unwrap()].name.clone();
                    self.kind_members(&cname, &path, &mut out, 0);
                    handled = true;
                }
                if !handled {
                    let k = self.find_elem_id(&head, &f, &fclean, comp, line, s);
                    if !k.is_empty() {
                        self.kind_members(&k, &path, &mut out, 0);
                        handled = true;
                    }
                }
                if !handled && head == "parent" {
                    let mut ke = frames.len();
                    while ke > 0 && frames[ke - 1].kind != K::Element {
                        ke -= 1;
                    }
                    let mut kp = if ke > 0 { ke - 1 } else { 0 };
                    while kp > 0 && frames[kp - 1].kind != K::Element {
                        kp -= 1;
                    }
                    if ke > 0 && kp > 0 {
                        let pf = frames[kp - 1].clone();
                        self.kind_members(&pf.elem, &path, &mut out, 0);
                        if !pf.comp.is_empty() && pf.comp != pf.elem {
                            self.kind_members(&pf.comp, &path, &mut out, 0);
                        }
                    } else {
                        self.kind_members("Item", &path, &mut out, 0);
                    }
                    handled = true;
                }
                if !handled {
                    let g = self.find_global(&head, &path);
                    if let Some(gf) = &g.file {
                        if let Some(gg) = g.g.map(|i| &gf.globals[i]) {
                            for p in &gg.props {
                                out.insert(p.name.clone(), completion_item(&p.name, 10, &prop_detail(p)));
                            }
                            for x in &gg.funcs {
                                out.insert(x.name.clone(), completion_item(&x.name, 2, &func_detail(x)));
                            }
                            for c in &gg.signals {
                                out.insert(c.name.clone(), completion_item(&c.name, 23, &signal_detail(c)));
                            }
                            handled = true;
                        } else if let Some(e) = g.e.map(|i| &gf.enums[i]) {
                            for it in &e.items {
                                out.insert(it.name.clone(), completion_item(&it.name, 20, &e.name));
                            }
                            handled = true;
                        } else if let Some(st) = g.s.map(|i| &gf.structs[i]) {
                            for fd in &st.fields {
                                out.insert(fd.name.clone(), completion_item(&fd.name, 5, &type_name(&fd.ty)));
                            }
                            handled = true;
                        } else if let Some(ne) = g.ne.map(|i| &gf.native_elements[i]) {
                            for p in &ne.props {
                                out.insert(p.name.clone(), completion_item(&p.name, 10, &prop_detail(p)));
                            }
                            for x in &ne.funcs {
                                out.insert(x.name.clone(), completion_item(&x.name, 2, &func_detail(x)));
                            }
                            for it in &ne.consts {
                                out.insert(it.name.clone(), completion_item(&it.name, 20, &ne.name));
                            }
                            handled = true;
                        }
                    }
                }
                if !handled {
                    let nsb = NAMESPACES.iter().rfind(|b| b.name == head && !b.members.is_empty());
                    if let Some(nsb) = nsb {
                        for m in nsb.members.split_whitespace() {
                            out.insert(m.to_string(), completion_item(m, 2, &head));
                        }
                    } else {
                        self.load_schema();
                        let prefix = format!("{head}.");
                        for names in self.schema.values() {
                            for n in names {
                                if let Some(rest) = n.strip_prefix(&prefix)
                                    && !rest.contains('.') {
                                        out.insert(rest.to_string(), completion_item(rest, 10, &head));
                                    }
                            }
                        }
                    }
                }
            } else {
                self.load_schema();
                let mut kind = String::new();
                if root_id(&f).as_deref() == Some(head.as_str()) {
                    let cname = f.as_ref().unwrap().components[comp.unwrap()].name.clone();
                    kind = self.schema_kind_of(&cname, &path);
                } else {
                    let k = self.find_elem_id(&head, &f, &fclean, comp, line, s);
                    if !k.is_empty() {
                        kind = self.schema_kind_of(&k, &path);
                    }
                }
                let rest = match d2 {
                    Some(d) if !kind.is_empty() => left[d + 1..].to_string(),
                    _ => left.clone(),
                };
                let prefix = format!("{rest}.");
                let add = |names: &BTreeSet<String>, out: &mut BTreeMap<String, Json>| {
                    for n in names {
                        if let Some(next) = n.strip_prefix(&prefix) {
                            let next = next.split('.').next().unwrap_or("");
                            out.insert(next.to_string(), completion_item(next, 10, &left));
                        }
                    }
                };
                match self.schema.get(&kind) {
                    Some(names) if !kind.is_empty() => add(names, &mut out),
                    _ => {
                        for names in self.schema.values() {
                            add(names, &mut out);
                        }
                    }
                }
            }
            return finish_completion(out, &text, seg_start, seg_end);
        }

        let member_place = top.as_ref().is_some_and(|t| matches!(t.kind, K::Element | K::Group)) && btrim.is_empty();
        if member_place {
            let top = top.unwrap();
            if top.kind == K::Element {
                self.kind_members(&top.elem, &path, &mut out, 0);
                if !top.comp.is_empty() && top.comp != top.elem {
                    self.kind_members(&top.comp, &path, &mut out, 0);
                }
                for k in MEMBER_KEYWORDS {
                    out.insert(k.to_string(), completion_item(k, 14, ""));
                }
                for h in COMMON_HANDLERS {
                    out.entry(h.to_string()).or_insert_with(|| completion_item(h, 23, "handler"));
                }
                self.all_element_kinds(&path, &mut out);
                out.insert(
                    "Behavior on".into(),
                    if self.snippets { completion_insert("Behavior on", 14, "Behavior on ${1:x} {\n\t$0\n}", true) } else { completion_insert("Behavior on", 14, "Behavior on ", false) },
                );
            } else {
                self.load_schema();
                let prefix = format!("{}.", top.elem);
                for names in self.schema.values() {
                    for n in names {
                        if let Some(r) = n.strip_prefix(&prefix) {
                            out.insert(r.to_string(), completion_item(r, 10, &top.elem));
                        }
                    }
                }
            }
            return finish_completion(out, &text, seg_start, seg_end);
        }

        if top.is_none() {
            for k in TOP_KEYWORDS {
                out.insert(k.to_string(), completion_item(k, 14, ""));
            }
            self.all_element_kinds(&path, &mut out);
            return finish_completion(out, &text, seg_start, seg_end);
        }

        {
            let bt = btrim.as_str();
            if matches!(bt, "property" | "readonly property" | "required property" | "persist property" | "default property")
                || bt.contains("property list<")
                || bt.ends_with("->")
                || bt.starts_with("->")
            {
                for k in TYPE_NAMES {
                    out.insert(k.to_string(), completion_item(k, 25, ""));
                }
                self.global_names(&path, &mut out);
                return finish_completion(out, &text, seg_start, seg_end);
            }
        }

        for k in STATEMENT_KEYWORDS {
            out.insert(k.to_string(), completion_item(k, 14, ""));
        }
        for b in NAMESPACES {
            out.insert(b.name.to_string(), completion_item(b.name, 9, &namespace_detail(b)));
        }
        self.global_names(&path, &mut out);
        if let (Some(f), Some(ci)) = (&f, comp) {
            let cname = f.components[ci].name.clone();
            self.kind_members(&cname, &path, &mut out, 0);
            if let Some(root) = f.components[ci].root {
                let mut ids = Vec::new();
                collect_ids(f, root, &mut ids);
                for e in ids {
                    let el = f.elem(e);
                    out.insert(el.id.clone(), completion_item(&el.id, 6, &el.kind));
                }
            }
            for it in &f.components[ci].consts {
                out.insert(it.name.clone(), completion_item(&it.name, 20, &cname));
            }
            out.insert("parent".into(), completion_item("parent", 6, ""));
        }
        if let Some(fr) = frames.iter().rev().find(|f| matches!(f.kind, K::Function | K::Handler)) {
            let mut locals = BTreeSet::new();
            collect_locals(s, fr.open, off, &mut locals);
            for n in locals {
                out.insert(n.clone(), completion_item(&n, 6, "local"));
            }
        }
        finish_completion(out, &text, seg_start, seg_end)
    }

    // -- definition, hover -------------------------------------------------------------------

    fn location_json(&self, r: &SymRef) -> Json {
        let k = path_key(&r.path);
        let mut t = self.sh.lock().docs.get(&k).map(|d| d.text.clone()).unwrap_or_default();
        if t.s.is_empty() {
            t.set(read_text(&r.path).unwrap_or_default());
        }
        let from = t.offset_of(Loc::new(r.line, r.col));
        Json::obj().set("uri", Json::s(path_to_uri(&normal(std::path::Path::new(&r.path))))).set("range", make_range(&t, from, token_end(&t.s, from)))
    }

    fn cursor_of(&self, params: &Json) -> Option<Cursor> {
        let td = params.find("textDocument")?;
        let pos = params.find("position")?;
        let st = self.sh.lock();
        let d = st.docs.get(&path_key(&uri_to_path(&td.str("uri"))))?;
        let line = d.text.clamp_line(pos.integer("line", 0));
        let off = d.text.offset(line, pos.integer("character", 0).max(0));
        Some(Cursor { path: d.path.clone(), text: d.text.clone(), off, line })
    }

    fn import_target(c: &Cursor) -> Option<String> {
        let ls = c.text.starts[c.line as usize];
        let le = c.text.line_end(c.line as usize);
        let line = c.text.sub(ls, le);
        let imp = line.find("import")?;
        if !trim(&line[..imp]).is_empty() {
            return None;
        }
        let q1 = line[imp..].find('"')? + imp;
        let q2 = line[q1 + 1..].find('"')? + q1 + 1;
        Some(join_normal(&parent_of(&c.path), &line[q1 + 1..q2]))
    }

    fn resolve_at(&mut self, c: &Cursor, chain: &[String]) -> SymRef {
        self.parsed(&c.path);
        let frames = frames_at(c.text.bytes(), c.off);
        if frames.iter().any(|f| f.kind == K::Foreign) {
            return SymRef::default();
        }
        let mut enclosing = String::new();
        if let Some(last) = frames.last()
            && last.kind == K::Element {
                let s = c.text.bytes();
                let mut b = c.off;
                while b > c.text.starts[c.line as usize] && is_ident_char(s[b - 1]) {
                    b -= 1;
                }
                if chain.len() == 1 && member_start(&c.text, c.line, b) {
                    enclosing = last.elem.clone();
                }
            }
        self.resolve(&c.path, c.line + 1, chain, &enclosing)
    }

    fn on_definition(&mut self, params: &Json) -> Json {
        let Some(c) = self.cursor_of(params) else { return Json::Null };
        if let Some(imp) = Self::import_target(&c)
            && std::path::Path::new(&imp).exists() {
                return self.location_json(&SymRef { path: imp, line: 1, col: 1, ok: true, ..SymRef::default() });
            }
        let Some((chain, _, _)) = name_at(c.text.bytes(), c.off) else { return Json::Null };
        let r = self.resolve_at(&c, &chain);
        if !r.ok || r.path.is_empty() {
            return Json::Null;
        }
        self.location_json(&r)
    }

    fn on_hover(&mut self, params: &Json) -> Json {
        let Some(c) = self.cursor_of(params) else { return Json::Null };
        let Some((chain, b, e)) = name_at(c.text.bytes(), c.off) else { return Json::Null };
        let r = self.resolve_at(&c, &chain);
        if !r.ok {
            return Json::Null;
        }
        let mut md = format!("```dil\n{}\n```", r.detail);
        if !r.container.is_empty() {
            md += &format!("\n{} of `{}`", r.kind, r.container);
        } else if !r.kind.is_empty() {
            md += &format!("\n{}", r.kind);
        }
        Json::obj().set("contents", Json::obj().set("kind", Json::s("markdown")).set("value", Json::s(md))).set("range", make_range(&c.text, b, e))
    }

    // -- symbols -----------------------------------------------------------------------------

    fn symbol(t: &Text, name: &str, detail: &str, kind: i32, at: Loc, block: bool) -> Json {
        let s = t.bytes();
        let start = t.offset_of(at);
        let mut end = if block { match_brace(s, start) } else { Some(statement_end(s, start)) };
        if end.is_none_or(|e| e < start) {
            end = Some(statement_end(s, start));
        }
        let end = end.unwrap();
        let mut j = Json::obj().set("name", Json::s(if name.is_empty() { "?" } else { name }));
        if !detail.is_empty() {
            j.put("detail", Json::s(detail));
        }
        j.put("kind", Json::n(kind));
        j.put("range", make_range(t, start, end));
        let ns = find_bytes(&s[start.min(s.len())..], name.as_bytes()).map(|x| x + start).filter(|&n| n <= end).unwrap_or(start);
        j.put("selectionRange", make_range(t, ns, end.min(ns + name.len())));
        j
    }

    fn element_symbols(t: &Text, f: &File, e: ElemId, children: &mut Json, depth: i32) {
        if depth > 12 {
            return;
        }
        let el = f.elem(e);
        if !el.id.is_empty() {
            children.add(Self::symbol(t, &el.id, &el.kind, 13, el.loc, true));
        }
        for &c in &el.children {
            Self::element_symbols(t, f, c, children, depth + 1);
        }
    }

    fn document_symbols(&mut self, path: &str) -> Json {
        let mut out = Json::arr();
        let Some(f) = self.ast_of(path) else { return out };
        let Some(t) = self.parsed.get(&path_key(path)).map(|p| p.text.clone()) else { return out };
        for e in &f.enums {
            if e.imported {
                continue;
            }
            let mut ch = Json::arr();
            for it in &e.items {
                ch.add(Self::symbol(&t, &it.name, "", 22, it.loc, false));
            }
            out.add(Self::symbol(&t, &e.name, "", 10, e.loc, true).set("children", ch));
        }
        for st in &f.structs {
            if st.imported || st.builtin {
                continue;
            }
            let mut ch = Json::arr();
            for fd in &st.fields {
                ch.add(Self::symbol(&t, &fd.name, &type_name(&fd.ty), 8, fd.loc, false));
            }
            out.add(Self::symbol(&t, &st.name, "", 23, st.loc, true).set("children", ch));
        }
        for g in &f.globals {
            if g.imported {
                continue;
            }
            let mut ch = Json::arr();
            for p in &g.props {
                ch.add(Self::symbol(&t, if p.dotted.is_empty() { &p.name } else { &p.dotted }, &type_name(&p.ty), 7, p.loc, false));
            }
            for x in &g.funcs {
                ch.add(Self::symbol(&t, &x.name, &func_detail(x), 6, x.loc, true));
            }
            for c in &g.signals {
                ch.add(Self::symbol(&t, &c.name, &signal_detail(c), 24, c.loc, false));
            }
            out.add(Self::symbol(&t, &g.name, "global", 3, g.loc, true).set("children", ch));
        }
        for n in &f.native_types {
            if !n.imported {
                out.add(Self::symbol(&t, &n.name, "native type", 5, n.loc, false));
            }
        }
        for n in &f.native_elements {
            if n.imported {
                continue;
            }
            let mut ch = Json::arr();
            for p in &n.props {
                ch.add(Self::symbol(&t, &p.name, &type_name(&p.ty), 7, p.loc, false));
            }
            for x in &n.funcs {
                ch.add(Self::symbol(&t, &x.name, &func_detail(x), 6, x.loc, false));
            }
            for c in &n.signals {
                ch.add(Self::symbol(&t, &c.name, &signal_detail(c), 24, c.loc, false));
            }
            out.add(Self::symbol(&t, &n.name, if n.object { "native object" } else { "native element" }, 5, n.loc, true).set("children", ch));
        }
        for c in &f.components {
            if c.imported {
                continue;
            }
            let mut ch = Json::arr();
            for p in &c.props {
                ch.add(Self::symbol(&t, if p.dotted.is_empty() { &p.name } else { &p.dotted }, &if p.is_alias { "alias".to_string() } else { type_name(&p.ty) }, 7, p.loc, false));
            }
            for x in &c.funcs {
                ch.add(Self::symbol(&t, &x.name, &func_detail(x), 6, x.loc, true));
            }
            for cb in &c.callbacks {
                ch.add(Self::symbol(&t, &cb.name, &signal_detail(cb), 24, cb.loc, false));
            }
            if let Some(root) = c.root {
                for &e in &f.elem(root).children {
                    Self::element_symbols(&t, &f, e, &mut ch, 0);
                }
                if !f.elem(root).id.is_empty() {
                    ch.add(Self::symbol(&t, &f.elem(root).id, &c.base, 13, c.loc, true));
                }
            }
            out.add(Self::symbol(&t, &c.name, &format!(": {}", c.base), 5, c.loc, true).set("children", ch));
        }
        out
    }

    fn text_of(&self, path: &str) -> Text {
        if let Some(d) = self.sh.lock().docs.get(&path_key(path)) {
            return d.text.clone();
        }
        Text::new(read_text(path).unwrap_or_default())
    }

    /// Blocks of a .req or .qry: `Name {` at any depth.
    fn block_symbols(&self, path: &str) -> Json {
        let t = self.text_of(path);
        let s = t.bytes();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut names = Vec::new();
        let mut i = 0;
        while i < s.len() {
            let sk = skip_literal(s, i);
            if sk > i {
                i = sk;
                continue;
            }
            if s[i].is_ascii_alphabetic() && (i == 0 || !is_ident_char(s[i - 1])) {
                let mut e = i;
                while e < s.len() && is_ident_char(s[e]) {
                    e += 1;
                }
                let mut j = e;
                while j < s.len() && s[j] != b'\n' {
                    if s[j] == b' ' || s[j] == b'\t' || is_ident_char(s[j]) {
                        j += 1;
                    } else if s[j] == b'"' {
                        j = (j + 1).max(skip_literal(s, j));
                    } else {
                        break;
                    }
                }
                if j < s.len() && s[j] == b'{' && &s[i..e] != b"native"
                    && let Some(end) = match_brace(s, j) {
                        ranges.push((i, end));
                        names.push(bs(s, i, e));
                        i = j + 1;
                        continue;
                    }
                i = e;
                continue;
            }
            i += 1;
        }
        fn build(t: &Text, ranges: &[(usize, usize)], names: &[String], k: &mut usize, limit: usize) -> Json {
            let mut arr = Json::arr();
            while *k < ranges.len() && ranges[*k].0 < limit {
                let idx = *k;
                *k += 1;
                let mut sym = Json::obj()
                    .set("name", Json::s(names[idx].clone()))
                    .set("kind", Json::n(5))
                    .set("range", make_range(t, ranges[idx].0, ranges[idx].1))
                    .set("selectionRange", make_range(t, ranges[idx].0, ranges[idx].0 + names[idx].len()));
                let kids = build(t, ranges, names, k, ranges[idx].1);
                if !kids.items().is_empty() {
                    sym.put("children", kids);
                }
                arr.add(sym);
            }
            arr
        }
        let mut k = 0;
        build(&t, &ranges, &names, &mut k, s.len() + 1)
    }

    /// The outline of a .nav: the `routes` table, and under it each route.
    fn nav_symbols(&self, path: &str) -> Json {
        let t = self.text_of(path);
        let toks = nav_tokens(t.bytes());
        let mut routes = Json::arr();
        let (mut table_at, mut table_end) = (None, 0);
        let mut table_name = String::new();
        let starts_item = |k: usize| {
            toks[k].name
                && matches!(toks[k].text.as_str(), "route" | "routes" | "import")
                && (k == 0 || find_bytes(&t.bytes()[toks[k - 1].end..], b"\n").is_some_and(|n| n + toks[k - 1].end < toks[k].at) || toks[k - 1].text == ";")
        };
        let mut k = 0;
        while k < toks.len() {
            if !starts_item(k) {
                k += 1;
                continue;
            }
            let mut e = k + 1;
            while e < toks.len() && !starts_item(e) {
                e += 1;
            }
            let last = e - 1;
            if toks[k].text == "routes" && k + 1 < e && toks[k + 1].name {
                table_at = Some(toks[k].at);
                table_name = toks[k + 1].text.clone();
                table_end = toks[last].end;
            } else if toks[k].text == "route" && k + 1 < e && toks[k + 1].name {
                let mut detail = String::new();
                for tk in &toks[k + 2..=last] {
                    let w = tk.text.as_str();
                    if w == ";" {
                        continue;
                    }
                    let lastc = detail.chars().last();
                    let tight = matches!(w, "," | ")" | ":" | "<" | ">" | "." | "(") || (w == "}" && lastc == Some('{')) || matches!(lastc, Some('(' | '<' | '.' | ' '));
                    if !detail.is_empty() && !tight {
                        detail.push(' ');
                    }
                    detail += w;
                    if w == ":" {
                        detail.push(' ');
                    }
                }
                routes.add(
                    Json::obj()
                        .set("name", Json::s(toks[k + 1].text.clone()))
                        .set("detail", Json::s(detail))
                        .set("kind", Json::n(12))
                        .set("range", make_range(&t, toks[k].at, toks[last].end))
                        .set("selectionRange", make_range(&t, toks[k + 1].at, toks[k + 1].end)),
                );
            }
            k = last + 1;
        }
        let Some(table_at) = table_at else { return routes };
        let end = toks.last().map_or(table_end, |l| table_end.max(l.end));
        let name_at = find_bytes(&t.bytes()[table_at..], table_name.as_bytes()).map_or(table_at, |x| x + table_at);
        Json::arr().push(
            Json::obj()
                .set("name", Json::s(table_name.clone()))
                .set("detail", Json::s("routes"))
                .set("kind", Json::n(2))
                .set("range", make_range(&t, table_at, end))
                .set("selectionRange", make_range(&t, name_at, name_at + table_name.len()))
                .set("children", routes),
        )
    }

    fn on_document_symbol(&mut self, params: &Json) -> Json {
        let Some(td) = params.find("textDocument") else { return Json::arr() };
        let path = uri_to_path(&td.str("uri"));
        match ext_of(&path).as_str() {
            ".dil" => self.document_symbols(&path),
            ".req" | ".qry" => self.block_symbols(&path),
            ".nav" => self.nav_symbols(&path),
            _ => Json::arr(),
        }
    }

    fn scan_dil_files(dir: &std::path::Path, out: &mut Vec<String>, depth: i32) {
        if depth > 8 || out.len() > 3000 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.is_empty() {
                continue;
            }
            let p = e.path();
            if p.is_dir() {
                if matches!(name.as_str(), "build" | "out" | ".git" | "node_modules" | "third_party" | "target") || name.starts_with('.') {
                    continue;
                }
                Self::scan_dil_files(&p, out, depth + 1);
            } else if p.extension().is_some_and(|x| x == "dil") {
                out.push(p.to_string_lossy().replace('\\', "/"));
            }
        }
    }

    fn wsym_file(&mut self, path: &str) -> bool {
        let key = path_key(path);
        let open = self.sh.lock().docs.get(&key).map(|d| ((d.version as i64) << 20) ^ d.edits as i64 ^ (1i64 << 62));
        let stamp = match open {
            Some(s) => s,
            None => match mtime_stamp(path) {
                Some(s) => s,
                None => return false,
            },
        };
        if self.wsym_index.get(&key).is_some_and(|w| w.stamp == stamp) {
            return true;
        }
        let (f, text) = if open.is_some() {
            let f = self.ast_of(path);
            let t = self.parsed.get(&key).map(|p| p.text.clone()).unwrap_or_default();
            (f, t)
        } else {
            let Some(src) = read_text(path) else { return false };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut d = Diags::new(path);
                let toks = lex(&src, &mut d, LexOptions::default());
                parse(&toks, &mut d, false, NEST_COMPILING)
            }));
            (r.ok().map(Rc::new), Text::new(src))
        };
        let mut wf = WsymFile { stamp, uri: path_to_uri(&normal(std::path::Path::new(path))), entries: Vec::new() };
        if let Some(f) = f {
            let mut add = |name: &str, kind: i32, l: Loc, container: &str| {
                let from = text.offset_of(l);
                let (l1, c1) = text.position(from);
                let (l2, c2) = text.position(token_end(&text.s, from));
                wf.entries.push(WsymEntry { name: name.to_string(), container: container.to_string(), kind, l1, c1, l2, c2 });
            };
            for c in &f.components {
                if c.imported {
                    continue;
                }
                add(&c.name, 5, c.loc, "");
                for x in &c.funcs {
                    add(&x.name, 6, x.loc, &c.name);
                }
                for p in &c.props {
                    add(&p.name, 7, p.loc, &c.name);
                }
                for cb in &c.callbacks {
                    add(&cb.name, 24, cb.loc, &c.name);
                }
            }
            for e in f.enums.iter().filter(|e| !e.imported) {
                add(&e.name, 10, e.loc, "");
            }
            for st in f.structs.iter().filter(|s| !s.imported && !s.builtin) {
                add(&st.name, 23, st.loc, "");
            }
            for g in f.globals.iter().filter(|g| !g.imported) {
                add(&g.name, 3, g.loc, "");
            }
        }
        self.wsym_index.insert(key, wf);
        true
    }

    fn on_workspace_symbol(&mut self, params: &Json) -> Json {
        let q = params.str("query").to_lowercase();
        let mut out = Json::arr();
        let roots = self.sh.lock().roots.clone();
        let mut files = Vec::new();
        for r in &roots {
            Self::scan_dil_files(std::path::Path::new(r), &mut files, 0);
        }
        let mut count = 0;
        let t0 = Instant::now();
        let budget = Duration::from_millis(wsym_budget_ms());
        let n = files.len();
        if self.wsym_cursor >= n {
            self.wsym_cursor = 0;
        }
        let mut idx = self.wsym_cursor;
        let mut visited = 0;
        while visited < n {
            if count >= 300 || (visited > 0 && t0.elapsed() > budget) {
                break;
            }
            if self.wsym_file(&files[idx]) {
                let wf = &self.wsym_index[&path_key(&files[idx])];
                for e in &wf.entries {
                    if count >= 300 {
                        break;
                    }
                    if !q.is_empty() && !e.name.to_lowercase().contains(&q) {
                        continue;
                    }
                    let range = Json::obj()
                        .set("start", Json::obj().set("line", Json::n(e.l1)).set("character", Json::n(e.c1)))
                        .set("end", Json::obj().set("line", Json::n(e.l2)).set("character", Json::n(e.c2)));
                    let mut sym = Json::obj().set("name", Json::s(e.name.clone())).set("kind", Json::n(e.kind)).set("location", Json::obj().set("uri", Json::s(wf.uri.clone())).set("range", range));
                    if !e.container.is_empty() {
                        sym.put("containerName", Json::s(e.container.clone()));
                    }
                    out.add(sym);
                    count += 1;
                }
            }
            visited += 1;
            idx = (idx + 1) % n.max(1);
        }
        self.wsym_cursor = idx;
        out
    }

    // -- dispatch ----------------------------------------------------------------------------

    fn open_doc(&mut self, td: &Json) {
        let uri = td.str("uri");
        let path = uri_to_path(&uri);
        let d = Doc { path: path.clone(), text: Text::new(td.str("text")), version: td.integer("version", 0), edits: 0 };
        {
            let mut st = self.sh.lock();
            st.uri_of.insert(path_key(&path), uri);
            st.docs.insert(path_key(&path), d);
        }
        self.parsed.remove(&path_key(&path));
    }

    /// Whether `key` is among what the .dil at `path` imports, at any depth.
    fn imports_file(&mut self, path: &str, key: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut todo = vec![path.to_string()];
        while let Some(p) = todo.pop() {
            if !seen.insert(path_key(&p)) || seen.len() > 2000 {
                continue;
            }
            for imp in self.imports_of(&p) {
                if path_key(&imp) == key {
                    return true;
                }
                todo.push(imp);
            }
        }
        false
    }

    /// A change may reach other open files: only those are checked again.
    fn schedule_others(&mut self, changed: &str, delay_ms: u64) {
        let (docs, changed_path, ov) = {
            let st = self.sh.lock();
            let docs: Vec<(String, String)> = st.docs.iter().filter(|(k, _)| *k != changed).map(|(k, d)| (k.clone(), d.path.clone())).collect();
            let cp = st.docs.get(changed).map_or(changed.to_string(), |d| d.path.clone());
            (docs, cp, st.overrides.clone())
        };
        if docs.is_empty() {
            return;
        }
        let cext = ext_of(&changed_path);
        let controls_key = path_key(&self.sh.controls());
        let is_control = !controls_key.is_empty() && changed.starts_with(&format!("{controls_key}/"));
        let known = matches!(cext.as_str(), ".dil" | ".req" | ".qry" | ".nav");
        let ccfg = self.sh.config_for(&changed_path);
        let lists = |files: &[String]| files.iter().any(|f| path_key(f) == changed);
        for (k, p) in docs {
            let ext = ext_of(&p);
            let mut hit = !known;
            if !hit && ext == ".dil" {
                hit = is_control || (cext == ".dil" && self.imports_file(&p, changed));
                if !hit {
                    let cfg = self.sh.config_for(&p);
                    hit = (cext == ".req" && lists(if ov.set && !ov.requests.is_empty() { &ov.requests } else { &cfg.requests }))
                        || (cext == ".qry" && lists(if ov.set && !ov.queries.is_empty() { &ov.queries } else { &cfg.queries }))
                        || (cext == ".nav" && lists(&cfg.routes))
                        || (cext == ".dil" && !cfg.routes.is_empty() && same_app(&cfg, &ccfg));
                }
            } else if !hit && ext == ".qry" && cext == ".qry" {
                let cfg = self.sh.config_for(&p);
                hit = lists(if ov.set && !ov.queries.is_empty() { &ov.queries } else { &cfg.queries });
            } else if !hit && ext == ".nav" && cext == ".dil" {
                let cfg = self.sh.config_for(&p);
                hit = if cfg.found { same_app(&cfg, &ccfg) } else { path_key(&parent_of(&p)) == path_key(&parent_of(&changed_path)) };
            }
            if hit {
                self.sh.schedule(&k, delay_ms);
            }
        }
    }

    fn handle(&mut self, msg: &Json) {
        let method = msg.str("method");
        let id = msg.find("id").cloned();
        let none = Json::obj();
        let pr = msg.find("params").unwrap_or(&none);
        if method != "exit" && !self.shutdown && !self.initialized && method != "initialize" {
            if let Some(id) = &id {
                self.sh.respond_error(id, -32002, "rdilc --lsp: the server is not initialized yet");
            }
            return;
        }
        if method != "exit" && self.shutdown {
            if let Some(id) = &id {
                self.sh.respond_error(id, -32600, "rdilc --lsp: the server is shutting down");
            }
            return;
        }
        match method.as_str() {
            "initialize" => {
                self.initialized = true;
                self.snippets = pr
                    .find("capabilities")
                    .and_then(|c| c.find("textDocument"))
                    .and_then(|t| t.find("completion"))
                    .and_then(|c| c.find("completionItem"))
                    .is_some_and(|ci| ci.flag("snippetSupport"));
                {
                    let mut st = self.sh.lock();
                    if let Some(io) = pr.find("initializationOptions").filter(|io| io.is_obj()) {
                        st.overrides.set = true;
                        st.overrides.style = io.str("style");
                        st.overrides.argb_colors = io.flag("argbColors");
                        st.overrides.regex = io.flag("regex");
                        if let Some(a) = io.find("requests") {
                            st.overrides.requests = a.items().iter().map(|v| v.as_str().to_string()).collect();
                        }
                        if let Some(a) = io.find("queries") {
                            st.overrides.queries = a.items().iter().map(|v| v.as_str().to_string()).collect();
                        }
                        let ctl = io.str("controls");
                        if !ctl.is_empty() {
                            st.controls = ctl;
                        }
                    }
                    if let Some(wf) = pr.find("workspaceFolders") {
                        for f in wf.items() {
                            st.roots.push(uri_to_path(&f.str("uri")));
                        }
                    }
                    if st.roots.is_empty() && !pr.str("rootUri").is_empty() {
                        st.roots.push(uri_to_path(&pr.str("rootUri")));
                    }
                }
                let sync = Json::obj().set("openClose", Json::Bool(true)).set("change", Json::n(1)).set("save", Json::obj().set("includeText", Json::Bool(false)));
                let caps = Json::obj()
                    .set("textDocumentSync", sync)
                    .set("completionProvider", Json::obj().set("triggerCharacters", Json::arr().push(Json::s(".")).push(Json::s(":"))).set("resolveProvider", Json::Bool(false)))
                    .set("hoverProvider", Json::Bool(true))
                    .set("definitionProvider", Json::Bool(true))
                    .set("documentSymbolProvider", Json::Bool(true))
                    .set("workspaceSymbolProvider", Json::Bool(true))
                    .set("documentFormattingProvider", Json::Bool(true));
                let info = Json::obj().set("name", Json::s("rdilc")).set("version", Json::s("1.0"));
                if let Some(id) = &id {
                    self.sh.respond(id, Json::obj().set("capabilities", caps).set("serverInfo", info));
                }
            }
            "initialized" | "$/cancelRequest" | "workspace/didChangeConfiguration" | "workspace/didChangeWatchedFiles" => {}
            "shutdown" => {
                self.shutdown = true;
                if let Some(id) = &id {
                    self.sh.respond(id, Json::Null);
                }
            }
            "exit" => {
                self.sh.lock().stop = true;
                self.sh.kill_child.store(true, Ordering::Relaxed);
                self.sh.work.notify_all();
            }
            "textDocument/didOpen" => {
                if let Some(td) = pr.find("textDocument") {
                    self.open_doc(td);
                    let key = path_key(&uri_to_path(&td.str("uri")));
                    self.sh.schedule(&key, 0);
                    let dirty = {
                        let st = self.sh.lock();
                        st.docs.get(&key).is_some_and(|d| read_text(&d.path).as_deref() != Some(d.text.s.as_str()))
                    };
                    if dirty {
                        self.schedule_others(&key, 900);
                    }
                }
            }
            "textDocument/didChange" => {
                let (Some(td), Some(ch)) = (pr.find("textDocument"), pr.find("contentChanges")) else { return };
                if ch.items().is_empty() {
                    return;
                }
                let key = path_key(&uri_to_path(&td.str("uri")));
                {
                    let mut st = self.sh.lock();
                    if let Some(d) = st.docs.get_mut(&key) {
                        for change in ch.items() {
                            let Some(range) = change.find("range") else {
                                d.text.set(change.str("text"));
                                continue;
                            };
                            let at = |p: Option<&Json>| p.map_or((0, 0), |p| (p.integer("line", 0), p.integer("character", 0).max(0)));
                            let (sl, sc) = at(range.find("start"));
                            let (el, ec) = at(range.find("end"));
                            let mut from = d.text.offset(sl, sc);
                            let mut to = d.text.offset(el, ec);
                            if to < from {
                                std::mem::swap(&mut from, &mut to);
                            }
                            let mut spliced = d.text.s.clone();
                            let (from, to) = (sub(&spliced, 0, from).len(), sub(&spliced, 0, to).len());
                            spliced.replace_range(from..to, &change.str("text"));
                            d.text.set(spliced);
                        }
                        d.edits += 1;
                        d.version = td.integer("version", 0);
                    }
                }
                self.sh.schedule(&key, 350);
                self.schedule_others(&key, 900);
            }
            "textDocument/didSave" => {
                if let Some(td) = pr.find("textDocument") {
                    let key = path_key(&uri_to_path(&td.str("uri")));
                    self.sh.schedule(&key, 0);
                    self.schedule_others(&key, 300);
                }
            }
            "textDocument/didClose" => {
                if let Some(td) = pr.find("textDocument") {
                    let key = path_key(&uri_to_path(&td.str("uri")));
                    {
                        let mut st = self.sh.lock();
                        st.docs.remove(&key);
                        st.results.remove(&key);
                        st.pending.remove(&key);
                    }
                    self.parsed.remove(&key);
                    self.sh.publish_all(&key);
                    self.schedule_others(&key, 300);
                }
            }
            _ => {
                let Some(id) = id else { return };
                let r = match method.as_str() {
                    "textDocument/completion" => self.on_completion(pr),
                    "textDocument/hover" => self.on_hover(pr),
                    "textDocument/definition" => self.on_definition(pr),
                    "textDocument/documentSymbol" => self.on_document_symbol(pr),
                    "textDocument/formatting" => self.on_formatting(pr),
                    "workspace/symbol" => self.on_workspace_symbol(pr),
                    _ => {
                        self.sh.respond_error(&id, -32601, &format!("method not found: {method}"));
                        return;
                    }
                };
                self.sh.respond(&id, r);
            }
        }
    }

    fn on_formatting(&self, pr: &Json) -> Json {
        let mut edits = Json::arr();
        let (text, path) = {
            let st = self.sh.lock();
            match pr.find("textDocument").and_then(|td| st.docs.get(&path_key(&uri_to_path(&td.str("uri"))))) {
                Some(d) => (d.text.s.clone(), d.path.clone()),
                None => (String::new(), String::new()),
            }
        };
        let ext = ext_of(&path);
        if !path.is_empty() && matches!(ext.as_str(), ".dil" | ".req" | ".qry" | ".nav") {
            use crate::format::{format_kind_of, format_options_for, format_text};
            let mut err = String::new();
            let opt = format_options_for(&path, crate::lexer::NativeLang::Rust);
            let formatted = String::from_utf8_lossy(&format_text(text.as_bytes(), format_kind_of(&path), &opt, &mut err)).into_owned();
            if formatted != text {
                let t = Text::new(text.clone());
                edits.add(Json::obj().set("range", make_range(&t, 0, text.len())).set("newText", Json::s(formatted)));
            }
        }
        edits
    }
}

fn find_bytes(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.is_empty() {
        return Some(0);
    }
    h.windows(n.len()).position(|w| w == n)
}

// ---- the transport ------------------------------------------------------------------------

#[derive(Default)]
struct Inbox {
    bodies: VecDeque<Vec<u8>>,
    problems: VecDeque<String>,
    eof: bool,
}

fn reader(inbox: Arc<(Mutex<Inbox>, Condvar)>) {
    let stdin = std::io::stdin();
    let mut r = stdin.lock();
    let finish = |inbox: &Arc<(Mutex<Inbox>, Condvar)>| {
        inbox.0.lock().unwrap_or_else(|e| e.into_inner()).eof = true;
        inbox.1.notify_all();
    };
    loop {
        let (mut length, mut got, mut bad) = (0usize, false, false);
        loop {
            let mut line = Vec::new();
            match r.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return finish(&inbox),
                Ok(_) => {}
            }
            line.truncate(4096);
            while line.last().is_some_and(|&c| c == b'\n' || c == b'\r') {
                line.pop();
            }
            if line.is_empty() {
                break;
            }
            let l = String::from_utf8_lossy(&line).to_lowercase();
            if let Some(rest) = l.strip_prefix("content-length:") {
                match rest.trim_matches([' ', '\t']).parse::<usize>() {
                    Ok(v) if v <= MAX_BODY && rest.trim_start_matches([' ', '\t']).as_bytes().first().is_some_and(|c| c.is_ascii_digit()) => {
                        length = v;
                        got = true;
                    }
                    _ => bad = true,
                }
            }
        }
        if bad && !got {
            let mut ib = inbox.0.lock().unwrap_or_else(|e| e.into_inner());
            ib.problems.push_back(format!("rdilc --lsp: a message header with a Content-Length that is not a size up to {} MB was dropped", MAX_BODY >> 20));
            inbox.1.notify_all();
            continue;
        }
        if !got {
            continue;
        }
        let mut body = vec![0u8; length];
        if r.read_exact(&mut body).is_err() {
            return finish(&inbox);
        }
        inbox.0.lock().unwrap_or_else(|e| e.into_inner()).bodies.push_back(body);
        inbox.1.notify_all();
    }
}

/// The temp folders of servers that died without their clean exit: one no server has
/// written to for a day (a live one rewrites its overlays at every check; dilc asks the
/// system whether the pid runs, which rdilc does without a raw Win32 call).
fn sweep_stale_tmp_dirs() {
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
    let mine = format!("rdilc-lsp-{}", std::process::id());
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = n.strip_prefix("rdilc-lsp-") else { continue };
        if n == mine || pid.is_empty() || pid.len() > 10 || !pid.bytes().all(|c| c.is_ascii_digit()) || !e.path().is_dir() {
            continue;
        }
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

pub fn lsp_main(opt: &LspOptions) -> i32 {
    let rdilc = if !opt.child.is_empty() {
        opt.child.clone()
    } else {
        std::env::current_exe().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| opt.self_path.clone())
    };
    sweep_stale_tmp_dirs();
    let sh = Arc::new(Shared {
        st: Mutex::new(State { controls: opt.controls_dir.clone(), ..State::default() }),
        work: Condvar::new(),
        out: Mutex::new(()),
        sent: Mutex::new(BTreeMap::new()),
        kill_child: AtomicBool::new(false),
        cfg_cache: Mutex::new(ConfigCache::new()),
        rdilc,
        lint: opt.lint,
        default_style: opt.default_style.clone(),
    });
    let inbox = Arc::new((Mutex::new(Inbox::default()), Condvar::new()));
    {
        let ib = inbox.clone();
        std::thread::spawn(move || reader(ib));
    }
    let wk = {
        let sh = sh.clone();
        std::thread::spawn(move || sh.worker())
    };
    let mut server = Server {
        sh: sh.clone(),
        parsed: BTreeMap::new(),
        last_good: BTreeMap::new(),
        last_clean: BTreeMap::new(),
        control_files: BTreeMap::new(),
        control_style: String::new(),
        schema: BTreeMap::new(),
        schema_loaded: false,
        wsym_cursor: 0,
        wsym_index: BTreeMap::new(),
        shutdown: false,
        initialized: false,
        snippets: false,
    };
    loop {
        let (body, problems) = {
            let mut ib = inbox.0.lock().unwrap_or_else(|e| e.into_inner());
            while ib.bodies.is_empty() && ib.problems.is_empty() && !ib.eof {
                ib = inbox.1.wait(ib).unwrap_or_else(|e| e.into_inner());
            }
            let problems: Vec<String> = ib.problems.drain(..).collect();
            if ib.bodies.is_empty() && problems.is_empty() {
                break;
            }
            (ib.bodies.pop_front(), problems)
        };
        for p in &problems {
            sh.log(p);
        }
        let Some(body) = body else { continue };
        match json::parse(&body) {
            None => sh.respond_error(&Json::Null, -32700, "rdilc --lsp: the message is not JSON (or nests too deeply)"),
            Some(Json::Arr(batch)) => {
                if batch.is_empty() {
                    sh.respond_error(&Json::Null, -32600, "rdilc --lsp: an empty batch");
                }
                for m in &batch {
                    server.handle(m);
                }
            }
            Some(m) => server.handle(&m),
        }
        if sh.lock().stop {
            break;
        }
    }
    sh.lock().stop = true;
    sh.kill_child.store(true, Ordering::Relaxed);
    sh.work.notify_all();
    let _ = wk.join();
    let _ = std::fs::remove_dir_all(Shared::tmp_dir());
    if server.shutdown { 0 } else { 1 }
}

/// `rdilc --check-app [--all] [--lint] [--controls d] [--style s] <file|dir>...`: --check on
/// each against its app's options; --all (or a folder) takes every file the app lists.
pub fn check_app_main(given: &LspOptions, args: &[String]) -> i32 {
    let mut opt = given.clone();
    let mut all = false;
    let mut targets = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--all" {
            all = true;
        } else if a == "--lint" {
            opt.lint = true;
        } else if (a == "--controls" || a == "--style") && i + 1 < args.len() {
            i += 1;
            if a == "--controls" {
                opt.controls_dir = args[i].clone();
            } else {
                opt.default_style = args[i].clone();
            }
        } else if a.starts_with("--") {
            eprintln!("rdilc --check-app: unknown option {a}");
            return 2;
        } else {
            targets.push(a.clone());
        }
        i += 1;
    }
    if targets.is_empty() {
        eprintln!("usage: rdilc --check-app [--all] [--lint] [--controls <dir>] [--style <name>] <file|dir>...");
        return 2;
    }
    let me = std::env::current_exe().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let mut files: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |f: String, files: &mut Vec<String>| {
        if seen.insert(path_key(&f)) {
            files.push(f);
        }
    };
    for t in &targets {
        let p = std::path::Path::new(t);
        let dir = p.is_dir() || p.file_name().is_some_and(|n| n == "Cargo.toml");
        if !dir && !all {
            add(normal(p), &mut files);
            continue;
        }
        let base = if p.is_dir() { p.to_path_buf() } else { p.parent().map(|x| x.to_path_buf()).unwrap_or_default() };
        let cfg = discover_config(&format!("{}/x", normal(&base)), &opt.default_style, None);
        if !cfg.found {
            eprintln!("rdilc: no Cargo.toml whose build.rs calls rdilc's build at or above {t}");
            return 2;
        }
        for f in cfg.dil_files.iter().chain(&cfg.requests).chain(&cfg.queries).chain(&cfg.routes) {
            add(f.clone(), &mut files);
        }
    }
    let (mut bad, mut checked) = (0, 0);
    for f in &files {
        if !matches!(ext_of(f).as_str(), ".dil" | ".req" | ".qry" | ".nav") {
            continue;
        }
        checked += 1;
        let cfg = discover_config(f, &opt.default_style, None);
        let Some(ran) = run_process(&build_check_args(&me, &opt.controls_dir, opt.lint, f, &cfg, &ConfigOverrides::default()), 0, None) else {
            eprintln!("rdilc: could not run {me}");
            return 2;
        };
        if ran.code != 0 || !ran.output.is_empty() {
            print!("{}", ran.output);
        }
        if ran.code != 0 {
            bad += 1;
        }
    }
    println!("rdilc: checked {checked} file(s), {bad} with errors");
    if bad > 0 { 1 } else { 0 }
}
