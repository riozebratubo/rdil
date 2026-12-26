//! The file loader (dilc's dil_loader.cpp): reading a .dil with everything it imports, the
//! controls a style ships, and a component based on another one.
//!
//! dilc reads a file as bytes and never asks whether they are UTF-8. rdilc reads into a
//! `String`, so a byte that is not part of valid UTF-8 is carried as a stand-in character
//! (U+10FF00 + the byte, in a private-use plane): a string holding one is what dilc would
//! call "not valid UTF-8" (its valid_utf8), and the byte comes back out unchanged.
//!
//! Paths are compared and printed as dilc's std::filesystem does: lexically normal, with
//! '/' (generic_string), case-insensitively on Windows.

use crate::ast::*;
use crate::diag::{Diags, Loc, register_loc_file};
use crate::inherit::inherit;
use crate::lexer::{LexOptions, Token, lex};
use crate::parser::{NEST_COMPILING, has_title, parse_into, wrap_titled_menu};
use crate::sema::element_tables::runtime_class;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component as PathPart, Path, PathBuf};
use std::sync::Mutex;

// ---- bytes and text ----

/// The first stand-in; the byte is `c - STANDIN`.
const STANDIN: u32 = 0x10FF00;

/// The source text of `bytes`: a UTF-8 BOM dropped (as dilc's loader does), each byte
/// that is not valid UTF-8 kept as its stand-in.
pub fn source_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match core::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                out.push_str(core::str::from_utf8(&rest[..good]).expect("valid up to here"));
                let bad = e.error_len().unwrap_or(rest.len() - good);
                for &b in &rest[good..good + bad] {
                    out.push(char::from_u32(STANDIN + b as u32).expect("a private-use character"));
                }
                rest = &rest[good + bad..];
            }
        }
    }
}

/// Whether `s` is text a file's bytes made without a stand-in: dilc's valid_utf8 on the
/// bytes it read.
pub fn valid_utf8_text(s: &str) -> bool {
    !s.chars().any(|c| (STANDIN..=STANDIN + 0xFF).contains(&(c as u32)))
}

/// The bytes `s` stands for: each stand-in back as its byte.
pub fn source_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let u = c as u32;
        if (STANDIN..=STANDIN + 0xFF).contains(&u) {
            out.push((u - STANDIN) as u8);
        } else {
            let mut b = [0; 4];
            out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
        }
    }
    out
}

// ---- paths, as std::filesystem spells them ----

/// `p` with "." and ".." taken out lexically (std::filesystem's lexically_normal).
pub fn lexically_normal(p: &Path) -> PathBuf {
    let mut out: Vec<PathPart> = Vec::new();
    for part in p.components() {
        match part {
            PathPart::CurDir => {}
            PathPart::ParentDir => match out.last() {
                Some(PathPart::Normal(_)) => {
                    out.pop();
                }
                Some(PathPart::RootDir) | Some(PathPart::Prefix(_)) => {}
                _ => out.push(part),
            },
            _ => out.push(part),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().collect()
}

/// The path with '/' between its parts (std::filesystem's generic_string).
pub fn generic_string(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Two spellings of one file, compared the way the filesystem does: Windows paths are
/// case-insensitive, and `Util.dil` imported beside `util.dil` is one file.
pub fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) { generic_string(a).eq_ignore_ascii_case(&generic_string(b)) } else { a == b }
}

/// std::filesystem's weakly_canonical: the existing part resolved, the rest normal.
fn weakly_canonical(p: &Path) -> PathBuf {
    let p = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().map(|d| d.join(p)).unwrap_or_else(|_| p.to_path_buf()) };
    let mut head = p.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(c) = std::fs::canonicalize(&head) {
            let mut c = PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\"));
            for t in tail.iter().rev() {
                c.push(t);
            }
            return lexically_normal(&c);
        }
        match (head.file_name().map(|f| f.to_os_string()), head.parent().map(Path::to_path_buf)) {
            (Some(f), Some(parent)) => {
                tail.push(f);
                head = parent;
            }
            _ => return lexically_normal(&p),
        }
    }
}

// ---- reading and writing ----

/// What the loader's run knows (dilc's globals): `--controls`, the style, the switches.
#[derive(Clone, Debug)]
pub struct Settings {
    /// where the controls DIL ships live
    pub controls: String,
    /// the style whose directory is searched first
    pub style: String,
    /// --no-app-font
    pub no_app_font: bool,
    /// --argb-colors
    pub argb_colors: bool,
    /// --em-font-sizes
    pub em_font_sizes: bool,
    /// --max-layout-passes (0: the default)
    pub max_layout_passes: i32,
    /// --accessibility: without it every `Accessible.*` is taken out as a file is parsed
    pub accessibility: bool,
    /// --no-tips: the shipped windows' shared `ToolTip { shared: true }` are taken out
    pub no_tips: bool,
    /// --image-formats webp,avif,heic
    pub image_formats: Vec<String>,
    /// how `native { }` bodies are lexed (--native-cxx: as dilc does)
    pub native: crate::lexer::NativeLang,
    /// opt-in element sets an app asked for (`--module audio`)
    pub modules: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            controls: String::new(),
            style: "material".into(),
            no_app_font: false,
            argb_colors: false,
            em_font_sizes: false,
            max_layout_passes: 0,
            accessibility: false,
            no_tips: false,
            image_formats: Vec::new(),
            native: crate::lexer::NativeLang::Rust,
            modules: Vec::new(),
        }
    }
}

static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

pub fn settings() -> Settings {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Settings::default).clone()
}

pub fn set_settings(s: Settings) {
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
}

/// --overlay: files whose contents an editor holds unsaved, read from a copy instead.
static OVERLAYS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

pub fn set_overlay(path: &Path, text: String) {
    OVERLAYS.lock().unwrap_or_else(|e| e.into_inner()).insert(overlay_key(path), text);
}

/// Keyed by the path as weakly_canonical spells it, so an import written `../a.dil` finds
/// the buffer opened as `D:/x/a.dil`.
pub fn overlay_key(p: &Path) -> String {
    let k = generic_string(&weakly_canonical(p));
    if cfg!(windows) { k.to_lowercase() } else { k }
}

/// A file's text: an overlay's, or the file's (a BOM dropped). None when it cannot be read.
pub fn read_file(p: &Path) -> Option<String> {
    {
        let ov = OVERLAYS.lock().unwrap_or_else(|e| e.into_inner());
        if !ov.is_empty()
            && let Some(t) = ov.get(&overlay_key(p))
        {
            return Some(t.clone());
        }
    }
    std::fs::read(p).ok().map(|b| source_text(&b))
}

/// Leaves the file alone when nothing changed; else writes beside it and renames over it,
/// so a stop half-way never leaves a cut-off file newer than its source.
pub fn write_if_changed(p: &Path, content: &str) -> bool {
    if read_file(p).is_some_and(|old| old == content) {
        return true;
    }
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut tmp = p.as_os_str().to_os_string();
    tmp.push(".dilc-tmp");
    let tmp = PathBuf::from(tmp);
    if std::fs::write(&tmp, content).is_ok() {
        if std::fs::rename(&tmp, p).is_ok() {
            return true;
        }
        let _ = std::fs::remove_file(&tmp);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
    if std::fs::write(p, content).is_err() {
        eprintln!("dilc: cannot write {}", p.display());
        return false;
    }
    true
}

// ---- Accessible.* and ToolTip.* taken out ----

/// The names Accessible has (sema's kAccessible; keep in step): a name it does not have
/// stays, so sema still refuses the typo in a build without accessibility.
fn known_accessible(n: &str) -> bool {
    n.get(11..).is_some_and(|rest| ["role", "name", "description", "checkable", "checked", "ignored"].contains(&rest))
}

/// What strip_element() saw first, for the warning.
#[derive(Default)]
struct First {
    loc: Loc,
    name: String,
    found: bool,
}

impl First {
    fn note(&mut self, loc: Loc, name: &str) {
        if !self.found {
            self.loc = loc;
            self.name = name.into();
            self.found = true;
        }
    }
}

/// Takes every `Accessible.*` out of an element and everything it holds.
fn strip_element(a: &mut Vec<Element>, e: ElemId, first: &mut First) {
    {
        let el = &mut a[e.idx()];
        let mut stripped = false;
        el.props.retain(|p| {
            if p.name.starts_with("Accessible.") && known_accessible(&p.name) {
                // the element DID name itself: the linter must not tell its author to
                // write what was written
                stripped = true;
                first.note(p.loc, &p.name);
                false
            } else {
                true
            }
        });
        // ...and its handlers (`Accessible.onPressAction:`)
        el.handlers.retain(|h| {
            if h.name.starts_with("Accessible.") {
                stripped = true;
                first.note(h.loc, &h.name);
                false
            } else {
                true
            }
        });
        // ...and wherever else an `Accessible.*` is named: a state's change, an animate's
        // target
        let names_accessible = |path: &[String]| {
            (0..path.len().saturating_sub(1)).find(|&k| path[k] == "Accessible").is_some_and(|k| known_accessible(&format!("Accessible.{}", path[k + 1])))
        };
        for st in &mut el.states {
            st.changes.retain(|c| {
                if names_accessible(&c.path) {
                    stripped = true;
                    first.note(c.loc, &c.path.join("."));
                    false
                } else {
                    true
                }
            });
            for anims in [&mut st.r#in, &mut st.out] {
                for an in anims.iter_mut() {
                    an.targets.retain(|t| {
                        if names_accessible(&t.path) {
                            stripped = true;
                            first.note(t.loc, &t.path.join("."));
                            false
                        } else {
                            true
                        }
                    });
                }
            }
        }
        el.animates.retain_mut(|an| {
            an.targets.retain(|t| {
                if names_accessible(&t.path) {
                    stripped = true;
                    first.note(t.loc, &t.path.join("."));
                    false
                } else {
                    true
                }
            });
            !an.targets.is_empty()
        });
        if stripped {
            el.stripped_accessible = true;
        }
    }
    // `Behavior on Accessible.x` and `Binding { property: "Accessible.x" }`
    let kids = a[e.idx()].children.clone();
    let mut keep = Vec::new();
    for ch in kids {
        let c = &a[ch.idx()];
        let mut drop = c.on_prop.starts_with("Accessible.") && known_accessible(&c.on_prop);
        if c.kind == "Binding" {
            for x in &c.props {
                if x.name == "property"
                    && let Some(v) = &x.value
                    && v.kind == ExprKind::StringLit
                    && v.text.starts_with("Accessible.")
                    && known_accessible(&v.text)
                {
                    drop = true;
                }
            }
        }
        if drop {
            let name = if c.kind == "Binding" { "Binding".to_string() } else { c.on_prop.clone() };
            first.note(c.loc, &name);
            a[e.idx()].stripped_accessible = true;
        } else {
            keep.push(ch);
        }
    }
    a[e.idx()].children = keep.clone();
    let mut kept = Vec::new();
    for ch in keep {
        strip_element(a, ch, first);
        // a PropertyChanges that changed only Accessible.* changes nothing now: gone with
        // them, under the same warning
        let c = &a[ch.idx()];
        let emptied = c.kind == "PropertyChanges"
            && c.stripped_accessible
            && c.handlers.is_empty()
            && c.props.iter().all(|x| matches!(x.name.as_str(), "target" | "restoreEntryValues" | "explicit"));
        if !emptied {
            kept.push(ch);
        }
    }
    a[e.idx()].children = kept;
}

/// Without --accessibility: the file's `Accessible.*` gone, before anything reads it. An
/// app's own file that wrote some is told once; a shipped control's never is.
fn strip_accessible(file: &File, a: &mut Vec<Element>, path: &Path, warn: bool) {
    if settings().accessibility {
        return;
    }
    let mut first = First::default();
    for c in &file.components {
        if let Some(r) = c.root {
            strip_element(a, r, &mut first);
        }
    }
    if first.found && warn {
        eprintln!(
            "{}:{}:{}: warning: '{}' and the file's other Accessible.* are left out: the app does not ask for accessibility (the `accessibility` feature, DIL's ACCESSIBILITY)",
            generic_string(path),
            first.loc.line,
            first.loc.col,
            first.name
        );
    }
}

// ---- the controls ----

/// The style's directory and those of the styles it stands on, nearest first:
/// controls/<style>/base.txt, when there is one, names the style whose art this one
/// uses wherever it has none of its own (materialp stands on material2, with a Theme
/// and a switch of its own). common/ comes after them all. (DIL's style_dirs().)
pub fn style_dirs(controls: &str, style: &str) -> Vec<String> {
    let mut d = vec![style.to_string()];
    let mut i = 0;
    // (a chain, each read once: a style naming itself, or two each other, ends it)
    while i < d.len() && d.len() < 8 {
        let base = std::fs::read_to_string(std::path::Path::new(controls).join(&d[i]).join("base.txt")).unwrap_or_default();
        let base = base.split_whitespace().next().unwrap_or("").to_string();
        if !base.is_empty() && !d.contains(&base) {
            d.push(base);
        }
        i += 1;
    }
    d
}

/// The directories a control is looked for in, in order.
fn control_dirs() -> Vec<String> {
    let s = settings();
    let mut d = style_dirs(&s.controls, &s.style);
    d.push("common".to_string());
    d.extend(s.modules.iter().cloned());
    d
}

/// Every file loaded into this run beside the one being compiled.
static LOADED_FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// What find_control() answered, per run, keyed by the switches that change the answer.
static CONTROL_MEMO: Mutex<(String, BTreeMap<String, PathBuf>)> = Mutex::new((String::new(), BTreeMap::new()));

/// A file's top-level names and imports, per run, for component_file().
#[derive(Clone, Default)]
struct FileIndex {
    ok: bool,
    components: Vec<String>,
    /// what each of `components` is based on
    bases: Vec<String>,
    imports: Vec<String>,
}

static FILE_INDEX: Mutex<BTreeMap<String, FileIndex>> = Mutex::new(BTreeMap::new());

/// Forgets what one run learnt about files.
pub fn forget_run_caches() {
    CONTROL_MEMO.lock().unwrap_or_else(|e| e.into_inner()).1.clear();
    FILE_INDEX.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Where the control or global called `kind` is declared, or an empty path.
pub fn find_control(kind: &str) -> PathBuf {
    let s = settings();
    if s.controls.is_empty() {
        return PathBuf::new();
    }
    let mut key = format!("{}|{}", s.controls, s.style);
    for m in &s.modules {
        key = format!("{key}|{m}");
    }
    {
        let mut memo = CONTROL_MEMO.lock().unwrap_or_else(|e| e.into_inner());
        if memo.0 != key {
            memo.1.clear();
            memo.0 = key;
        }
        if let Some(p) = memo.1.get(kind) {
            return p.clone();
        }
    }
    let mut out = PathBuf::new();
    for sub in control_dirs() {
        // spelled as load_file() spells every path
        let target = lexically_normal(&Path::new(&s.controls).join(&sub).join(control_file(kind)));
        if target.exists() {
            out = target;
            break;
        }
    }
    CONTROL_MEMO.lock().unwrap_or_else(|e| e.into_inner()).1.insert(kind.to_string(), out.clone());
    out
}

/// Every control the style ships, by the name a .dil writes: "spin_box.dil" -> "SpinBox".
pub fn control_names() -> Vec<String> {
    let s = settings();
    let mut out: Vec<String> = Vec::new();
    if s.controls.is_empty() {
        return out;
    }
    for sub in control_dirs() {
        let dir = Path::new(&s.controls).join(&sub);
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for f in rd.flatten() {
            let p = f.path();
            if p.extension().is_none_or(|e| e != "dil") || p.file_stem().is_some_and(|s| s == "theme") {
                continue;
            }
            let mut name = String::new();
            let mut up = true;
            for c in p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default().chars() {
                if c == '_' {
                    up = true;
                    continue;
                }
                name.push(if up { c.to_ascii_uppercase() } else { c });
                up = false;
            }
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}

/// "Button" -> "button.dil", "SpinBox" -> "spin_box.dil".
pub fn control_file(kind: &str) -> String {
    let mut out = String::new();
    for (i, c) in kind.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out + ".dil"
}

/// Every element kind written anywhere in a component.
fn collect_kinds(a: &[Element], e: ElemId, out: &mut Vec<String>) {
    let el = &a[e.idx()];
    if !out.contains(&el.kind) {
        out.push(el.kind.clone());
    }
    for &kid in &el.children {
        collect_kinds(a, kid, out);
    }
}

/// `label: CheckBox { ... }`: every capitalised literal name, nested ones too.
fn collect_literal_kinds_expr(x: &Expr, out: &mut Vec<String>) {
    if x.kind == ExprKind::StructLit && x.text.as_bytes().first().is_some_and(u8::is_ascii_uppercase) && !out.contains(&x.text) {
        out.push(x.text.clone());
    }
    for k in &x.a {
        collect_literal_kinds_expr(k, out);
    }
}

fn collect_literal_kinds(a: &[Element], e: ElemId, out: &mut Vec<String>) {
    for x in &a[e.idx()].props {
        if let Some(v) = &x.value {
            collect_literal_kinds_expr(v, out);
        }
    }
    for &kid in &a[e.idx()].children {
        collect_literal_kinds(a, kid, out);
    }
}

/// Every capitalised name an expression reads a member of or calls through.
fn collect_qualifiers_block(b: &Block, out: &mut Vec<String>) {
    for s in b {
        for x in [&s.target, &s.value, &s.end].into_iter().flatten() {
            collect_qualifiers_expr(x, out);
        }
        collect_qualifiers_block(&s.body, out);
        collect_qualifiers_block(&s.else_body, out);
    }
}

fn collect_qualifiers_expr(x: &Expr, out: &mut Vec<String>) {
    let mut add = |n: &str| {
        if n.as_bytes().first().is_some_and(u8::is_ascii_uppercase) && !out.iter().any(|o| o == n) {
            out.push(n.to_string());
        }
    };
    if x.kind == ExprKind::Member && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident {
        add(&x.a[0].text);
    }
    if x.kind == ExprKind::Call
        && let Some(o) = &x.object
        && o.kind == ExprKind::Ident
    {
        add(&o.text);
    }
    if let Some(o) = &x.object {
        collect_qualifiers_expr(o, out);
    }
    for k in &x.a {
        collect_qualifiers_expr(k, out);
    }
    for p in &x.parts {
        if let Some(e) = &p.expr {
            collect_qualifiers_expr(e, out);
        }
    }
    if let Some(b) = &x.block {
        collect_qualifiers_block(&b.borrow().stmts, out);
    }
}

fn collect_qualifiers_func(f: &FuncDecl, out: &mut Vec<String>) {
    for p in &f.params {
        if let Some(d) = &p.def {
            collect_qualifiers_expr(d, out);
        }
    }
    for r in &f.reads {
        collect_qualifiers_expr(r, out);
    }
    collect_qualifiers_block(&f.body.stmts, out);
}

fn collect_qualifiers_prop(p: &PropDecl, out: &mut Vec<String>) {
    for x in [&p.init, &p.twoway, &p.persist_by].into_iter().flatten() {
        collect_qualifiers_expr(x, out);
    }
}

fn collect_qualifiers_elem(a: &[Element], e: ElemId, out: &mut Vec<String>) {
    let el = &a[e.idx()];
    for list in [&el.props, &el.material] {
        for x in list {
            if let Some(v) = &x.value {
                collect_qualifiers_expr(v, out);
            }
        }
    }
    for h in &el.handlers {
        collect_qualifiers_block(&h.body.stmts, out);
    }
    for p in &el.block_props {
        collect_qualifiers_prop(p, out);
    }
    for f in &el.local_func_decls {
        collect_qualifiers_func(f, out);
    }
    for st in &el.states {
        if let Some(w) = &st.when {
            collect_qualifiers_expr(w, out);
        }
        for ch in &st.changes {
            if let Some(v) = &ch.value {
                collect_qualifiers_expr(v, out);
            }
        }
    }
    for x in [&el.repeat_from, &el.repeat_to, &el.repeat_model, &el.repeat_cond, &el.repeat_active].into_iter().flatten() {
        collect_qualifiers_expr(x, out);
    }
    for &kid in &el.children {
        collect_qualifiers_elem(a, kid, out);
    }
}

fn collect_qualifiers_file(f: &File, a: &[Element], out: &mut Vec<String>) {
    for c in &f.components {
        for p in &c.props {
            collect_qualifiers_prop(p, out);
        }
        for func in &c.funcs {
            collect_qualifiers_func(func, out);
        }
        if let Some(r) = c.root {
            collect_qualifiers_elem(a, r, out);
        }
    }
    for g in &f.globals {
        for p in &g.props {
            collect_qualifiers_prop(p, out);
        }
        for func in &g.funcs {
            collect_qualifiers_func(func, out);
        }
    }
}

/// Whether a file is one of the controls DIL ships (under --controls).
pub fn under_controls(p: &Path) -> bool {
    let s = settings();
    if s.controls.is_empty() {
        return false;
    }
    let file = weakly_canonical(p);
    let root = weakly_canonical(Path::new(&s.controls));
    let (f, r) = (generic_string(&file), generic_string(&root));
    let (f, r) = if cfg!(windows) { (f.to_lowercase(), r.to_lowercase()) } else { (f, r) };
    f.strip_prefix(&r).is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
}

/// `ToolTip { shared: true }`: a window's tip for the attached ToolTip.*.
fn is_shared_tip(e: &Element) -> bool {
    e.kind == "ToolTip"
        && e.props.iter().any(|x| x.name == "shared" && x.value.as_ref().is_some_and(|v| v.kind == ExprKind::BoolLit && v.bval))
}

fn strip_shared_tips(a: &mut Vec<Element>, e: ElemId) {
    let kids: Vec<ElemId> = a[e.idx()].children.clone();
    let mut kept = Vec::new();
    for c in kids {
        if is_shared_tip(&a[c.idx()]) {
            continue;
        }
        strip_shared_tips(a, c);
        kept.push(c);
    }
    a[e.idx()].children = kept;
}

/// The first `ToolTip.*` an element (or one under it) writes.
fn first_tip(a: &[Element], e: ElemId) -> Option<(Loc, String)> {
    let el = &a[e.idx()];
    if let Some(x) = el.props.iter().find(|x| x.name.starts_with("ToolTip.")) {
        return Some((x.loc, x.name.clone()));
    }
    el.children.iter().find_map(|&c| first_tip(a, c))
}

/// Without tips (--no-tips): the tips the shipped windows hold are left out. An app file
/// that writes one all the same is told how to get it.
fn strip_tips(file: &File, a: &mut Vec<Element>, path: &Path, warn: bool) {
    if !settings().no_tips {
        return;
    }
    if under_controls(path) {
        for c in &file.components {
            if let Some(r) = c.root {
                strip_shared_tips(a, r);
            }
        }
        return;
    }
    if !warn {
        return;
    }
    for c in &file.components {
        if let Some(r) = c.root
            && let Some((loc, name)) = first_tip(a, r)
        {
            eprintln!(
                "{}:{}:{}: warning: '{name}' shows nothing: the app was configured with no ToolTip.* in its files (dilc --no-tips); run CMake again",
                generic_string(path),
                loc.line,
                loc.col
            );
            return;
        }
    }
}

// ---- reading a file's declarations ----

/// A file's declarations alone: no imports followed, nothing checked. `fid`: the file id
/// to stamp (the compiled file itself is 0), or None for its own.
pub fn parse_only(path: &Path, out: &mut File, toks: &mut Vec<Token>, diags: &mut Diags, fid: Option<i32>, a: &mut Vec<Element>) -> bool {
    let Some(src) = read_file(path) else {
        eprintln!("dilc: cannot read {}", generic_string(path));
        return false;
    };
    let mut own = Diags::new(&generic_string(path));
    *toks = lex(&src, &mut own, LexOptions { native: settings().native, ..LexOptions::default() });
    // stamped with their own file before parsing, so the AST built from them still knows
    // where it was written
    let fid = fid.unwrap_or_else(|| register_loc_file(&generic_string(path)));
    for t in toks.iter_mut() {
        t.loc.file = fid;
    }
    *out = parse_into(toks, &mut own, under_controls(path), NEST_COMPILING, a);
    strip_accessible(out, a, path, false);
    strip_tips(out, a, path, false);
    if own.failed() {
        for it in own.items() {
            // named in the message, as it always was; the stamp comes off so the printer
            // does not name the file twice
            let loc = Loc { file: 0, ..it.loc };
            diags.error(loc, format!("{}:{}: {}", generic_string(path), it.loc.line, it.msg));
        }
        return false;
    }
    true
}

/// The file that declares a component called `name`, as seen from `path`: that file, what
/// it imports (transitively), or None.
fn component_file(name: &str, path: &Path, file: &File, seen: &mut Vec<PathBuf>, a: &mut Vec<Element>) -> PathBuf {
    if file.components.iter().any(|c| c.name == name) {
        return path.to_path_buf();
    }
    let imports: Vec<String> = file.imports.iter().map(|i| i.path.clone()).collect();
    component_in_imports(name, path, &imports, seen, a)
}

/// A file's key in FILE_INDEX, as same_path() compares.
fn index_key(p: &Path) -> String {
    if cfg!(windows) { generic_string(p).to_lowercase() } else { generic_string(p) }
}

/// The same search through `path`'s imports, read from the run's index.
fn component_in_imports(name: &str, path: &Path, imports: &[String], seen: &mut Vec<PathBuf>, a: &mut Vec<Element>) -> PathBuf {
    for imp in imports {
        let target = lexically_normal(&path.parent().unwrap_or(Path::new("")).join(imp));
        if seen.iter().any(|s| same_path(s, &target)) {
            continue;
        }
        seen.push(target.clone());
        let key = index_key(&target);
        let ix = {
            let known = FILE_INDEX.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
            match known {
                Some(ix) => ix,
                None => {
                    let mut theirs = File::default();
                    let mut toks = Vec::new();
                    let mut quiet = Diags::new(&key);
                    let ok = parse_only(&target, &mut theirs, &mut toks, &mut quiet, None, a);
                    let ix = FileIndex {
                        ok,
                        components: theirs.components.iter().map(|c| c.name.clone()).collect(),
                        bases: theirs.components.iter().map(|c| c.base.clone()).collect(),
                        imports: theirs.imports.iter().map(|i| i.path.clone()).collect(),
                    };
                    FILE_INDEX.lock().unwrap_or_else(|e| e.into_inner()).insert(key, ix.clone());
                    ix
                }
            }
        };
        if !ix.ok {
            continue;
        }
        if ix.components.iter().any(|c| c == name) {
            return target;
        }
        let found = component_in_imports(name, &target, &ix.imports, seen, a);
        if !found.as_os_str().is_empty() {
            return found;
        }
    }
    PathBuf::new()
}

/// Puts `native { }` blocks at the top of `file`'s, in their order, skipping any whose
/// text the file already holds. `File::native` is the same blocks as one text.
fn prepend_natives(file: &mut File, blocks: &[NativeBlock]) {
    let mut fresh: Vec<NativeBlock> = Vec::new();
    for b in blocks {
        if !file.natives.iter().any(|nb| nb.text == b.text) && !fresh.iter().any(|nb| nb.text == b.text) {
            fresh.push(b.clone());
        }
    }
    if fresh.is_empty() {
        return;
    }
    fresh.append(&mut file.natives);
    file.natives = fresh;
    file.native = file.natives.iter().map(|nb| nb.text.as_str()).collect::<Vec<_>>().join("\n");
}

/// "Menu" or "MenuBar" when that is what an element of `kind`, written in `file` at
/// `path`, is or is based on, through however many components; "" when it is neither.
fn menu_family(kind: &str, path: &Path, file: &File, a: &mut Vec<Element>) -> &'static str {
    fn menu(k: &str) -> Option<&'static str> {
        match k {
            "Menu" => Some("Menu"),
            "MenuBar" => Some("MenuBar"),
            _ => None,
        }
    }
    let mut kind = kind.to_string();
    // through this file's own components first; one whose bases are merged already says
    // them in `ancestors`
    for _ in 0..=16 {
        if let Some(m) = menu(&kind) {
            return m;
        }
        if kind.is_empty() || runtime_class(&kind).is_some() {
            return "";
        }
        let Some(own) = file.components.iter().rfind(|c| c.name == kind) else { break };
        if let Some(m) = own.ancestors.iter().find_map(|n| menu(n)) {
            return m;
        }
        if own.base == kind {
            return "";
        }
        kind = own.base.clone();
    }
    // then the files it imports, each name looked up from the file that says it
    let mut imports: Vec<String> = file.imports.iter().map(|i| i.path.clone()).collect();
    let mut from = path.to_path_buf();
    let index = |p: &Path| FILE_INDEX.lock().unwrap_or_else(|e| e.into_inner()).get(&index_key(p)).cloned();
    for depth in 0..=16 {
        if let Some(m) = menu(&kind) {
            return m;
        }
        if kind.is_empty() || runtime_class(&kind).is_some() {
            return "";
        }
        // in the file the last one was found in, else in what that imports
        let here = if depth > 0 { index(&from).filter(|ix| ix.components.contains(&kind)) } else { None };
        let ix = match here {
            Some(ix) => ix,
            None => {
                from = component_in_imports(&kind, &from, &imports, &mut Vec::new(), a);
                match index(&from) {
                    Some(ix) if !from.as_os_str().is_empty() => ix,
                    _ => return "",
                }
            }
        };
        let base = ix.components.iter().position(|c| *c == kind).map(|n| ix.bases[n].clone()).unwrap_or_default();
        if base == kind {
            return "";
        }
        kind = base;
        imports = ix.imports;
    }
    ""
}

/// What the parser does for elements written `Menu`, for components based on one, which
/// only the loader can tell: `BarMenu : Menu { }`, `PowerMenu : Menu { }`.
///   - A menu with a title in a menu is a submenu, and in a MenuBar an entry, whichever of
///     the two is a component. It had no entry: nothing showed it.
///   - An Instantiator in a menu is a Repeater (Element::in_menu). Its copies were nobody's
///     children, and the menu showed none of them.
/// Before the component's bases are merged in: its root is still written as what it is
/// based on.
fn nest_derived_menus(el: ElemId, path: &Path, file: &File, ids: &str, known: &mut BTreeMap<String, &'static str>, made: &mut i32, a: &mut Vec<Element>) {
    fn family(kind: &str, path: &Path, file: &File, known: &mut BTreeMap<String, &'static str>, a: &mut Vec<Element>) -> &'static str {
        if let Some(m) = known.get(kind).copied() {
            return m;
        }
        let m = menu_family(kind, path, file, a);
        known.insert(kind.to_string(), m);
        m
    }
    let el_kind = a[el.idx()].kind.clone();
    for ci in 0..a[el.idx()].children.len() {
        let child = a[el.idx()].children[ci];
        let c = &a[child.idx()];
        let plain = c.slot_name.is_empty() && c.attached_as.is_empty();
        let (kind, titled, unnamed) = (c.kind.clone(), has_title(c), c.id.is_empty());
        if plain && kind == "Instantiator" {
            a[child.idx()].in_menu = family(&el_kind, path, file, known, a) == "Menu";
        } else if plain && titled {
            let outer = family(&el_kind, path, file, known, a);
            if !outer.is_empty() && family(&kind, path, file, known, a) == "Menu" {
                // (`ids` names the component: a base's ids and its derived one's become
                // one tree, where no two may be the same)
                let mut id = String::new();
                if unnamed {
                    id = format!("{ids}{made}");
                    *made += 1;
                }
                let entry = wrap_titled_menu(a, child, outer == "MenuBar", &id);
                a[el.idx()].children[ci] = entry;
            }
        }
        nest_derived_menus(child, path, file, ids, known, made, a);
    }
}

/// Merges the component each component is based on into it, for every component whose base
/// is not an element DIL has built in. `bases` gets the files the merged bodies came from.
/// `chain` is the components being merged, outermost first.
#[allow(clippy::too_many_arguments)]
fn merge_bases(
    c: &mut Component,
    path: &Path,
    file: &mut File,
    own: &mut Diags,
    bases: &mut Vec<PathBuf>,
    depth: i32,
    chain: &mut Vec<String>,
    a: &mut Vec<Element>,
) -> bool {
    if chain.contains(&c.name) {
        let ring: String = chain.iter().map(|n| format!("{n} -> ")).collect();
        own.error(c.loc, format!("'{}' is based on itself: {ring}{}", c.name, c.name));
        return false;
    }
    if depth > 16 {
        own.error(c.loc, format!("'{}' is based on a chain of more than 16 components", c.name));
        return false;
    }
    if let Some(root) = c.root {
        let ids = format!("dil_submenu_{}_", c.name);
        nest_derived_menus(root, path, file, &ids, &mut BTreeMap::new(), &mut 0, a);
    }
    chain.push(c.name.clone());
    let r = merge_bases_in(c, path, file, own, bases, depth, chain, a);
    chain.pop();
    r
}

#[allow(clippy::too_many_arguments)]
fn merge_bases_in(
    c: &mut Component,
    path: &Path,
    file: &mut File,
    own: &mut Diags,
    bases: &mut Vec<PathBuf>,
    depth: i32,
    chain: &mut Vec<String>,
    a: &mut Vec<Element>,
) -> bool {
    while runtime_class(&c.base).is_none() {
        let mut seen = Vec::new();
        let mut src = component_file(&c.base, path, file, &mut seen, a);
        if src.as_os_str().is_empty() && c.base != c.name {
            src = find_control(&c.base);
        }
        if src.as_os_str().is_empty() {
            return true; // sema says what it is not
        }

        let mut bf = File::default();
        let mut toks = Vec::new();
        // a base declared in this same file is stamped as this file is
        let fid = if same_path(&src, path) { Some(c.loc.file) } else { None };
        if !parse_only(&src, &mut bf, &mut toks, own, fid, a) {
            return false;
        }
        let Some(bi) = bf.components.iter().rposition(|b| b.name == c.base) else {
            return true; // sema says what it is not
        };
        if src == path && bf.components[bi].name == c.name {
            // the only definition of c.base is c itself
            own.error(c.loc, format!("'{}' is based on itself", c.name));
            return false;
        }

        let blocks_before = bf.natives.len();
        // the base, out of its file while its own bases merge into it (its place keeps its
        // name, so a lookup still finds it)
        let base_name = bf.components[bi].name.clone();
        let mut base = std::mem::replace(&mut bf.components[bi], Component { name: base_name, ..Component::default() });
        if !merge_bases(&mut base, &src, &mut bf, own, bases, depth + 1, chain, a) {
            return false;
        }

        let mut structs: BTreeSet<String> = file.structs.iter().map(|s| s.name.clone()).collect();
        structs.extend(bf.structs.iter().map(|s| s.name.clone()));

        if !inherit(c, &mut base, &structs, own, a) {
            return false;
        }

        // what the base's own bases put on top of its file's natives is needed here; its
        // file's own are needed unless that is this file. Each block once.
        let added_blocks = bf.natives.len() - blocks_before;
        if src != path {
            if !bases.iter().any(|b| same_path(b, &src)) {
                bases.push(src.clone());
            }
            prepend_natives(file, &bf.natives);
        } else {
            prepend_natives(file, &bf.natives[..added_blocks]);
        }
    }
    true
}

/// Loads `path` and everything it imports, transitively, into one File: the importing
/// file's own declarations, with the imported ones marked. The elements of every file go
/// into `out.elements`, the compile's one arena.
pub fn load_file(path_as_written: &Path, out: &mut File, diags: &mut Diags, stack: &mut Vec<PathBuf>, imported: bool) -> bool {
    // one spelling for one file: `ui/../card.dil` is `card.dil`
    let path = lexically_normal(path_as_written);

    // what is loaded once is loaded once per compiled file
    if !imported {
        LOADED_FILES.lock().unwrap_or_else(|e| e.into_inner()).clear();
        forget_run_caches();
    }

    if stack.iter().any(|s| same_path(s, &path)) {
        let ring: String = stack.iter().map(|s| format!("{} -> ", generic_string(Path::new(s.file_name().unwrap_or_default())))).collect();
        eprintln!(
            "{}: error: import cycle: {ring}{}",
            generic_string(&path),
            generic_string(Path::new(path.file_name().unwrap_or_default()))
        );
        return false;
    }

    let Some(src) = read_file(&path) else {
        eprintln!("dilc: cannot read {}", generic_string(&path));
        return false;
    };

    let mut own = Diags::new(&generic_string(&path));
    let mut toks = lex(&src, &mut own, LexOptions { native: settings().native, ..LexOptions::default() });
    // an imported file's tokens carry their file, so an error sema finds in its
    // components is reported against this file
    if imported {
        let fid = register_loc_file(&generic_string(&path));
        for t in &mut toks {
            t.loc.file = fid;
        }
    }
    let mut file = parse_into(&toks, &mut own, under_controls(&path), NEST_COMPILING, &mut out.elements);
    strip_accessible(&file, &mut out.elements, &path, !imported && !under_controls(&path));
    // told for an imported file too: one dil_app was not given was not read
    strip_tips(&file, &mut out.elements, &path, !under_controls(&path));

    // `Name : Dialog { }`: what a component is based on is merged into it now
    let mut bases: Vec<PathBuf> = Vec::new();
    if !own.failed() {
        for i in 0..file.components.len() {
            let mut chain = Vec::new();
            let placeholder = Component { name: file.components[i].name.clone(), ..Component::default() };
            let mut c = std::mem::replace(&mut file.components[i], placeholder);
            let ok = merge_bases(&mut c, &path, &mut file, &mut own, &mut bases, 0, &mut chain, &mut out.elements);
            file.components[i] = c;
            if !ok {
                break;
            }
        }
    }

    if own.failed() {
        // the importing file's own errors are reported against it; an imported file's
        // say which file they came from
        for it in own.items() {
            if imported {
                let loc = Loc { file: 0, ..it.loc };
                diags.error(loc, format!("{}:{}: {}", generic_string(&path), it.loc.line, it.msg));
            } else {
                diags.error(it.loc, it.msg.clone());
            }
        }
        return false;
    }

    let header_of = |p: &Path| format!("{}.dil.h", p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let add_header = |out: &mut File, h: String| {
        if !out.headers.contains(&h) {
            out.headers.push(h);
        }
    };
    let loaded = |t: &Path| LOADED_FILES.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|s| same_path(s, t));
    let mark_loaded = |t: &Path| LOADED_FILES.lock().unwrap_or_else(|e| e.into_inner()).push(t.to_path_buf());

    stack.push(path.clone());
    for imp in file.imports.clone() {
        let target = lexically_normal(&path.parent().unwrap_or(Path::new("")).join(&imp.path));
        let header = header_of(Path::new(&imp.path));
        // two files can import the same one: what it declares lands here once
        let is_loaded = loaded(&target);
        // ...but two different files with one name would both be written as <stem>.dil.h
        if !is_loaded && !under_controls(&target) {
            let mut others: Vec<PathBuf> = stack.clone();
            others.extend(LOADED_FILES.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
            for other in others {
                let same_stem = same_path(Path::new(other.file_stem().unwrap_or_default()), Path::new(target.file_stem().unwrap_or_default()));
                if !same_path(&other, &target) && same_stem && !under_controls(&other) {
                    let loc = Loc { file: 0, ..imp.loc };
                    let pre = if imported { format!("{}:{}: ", generic_string(&path), imp.loc.line) } else { String::new() };
                    diags.error(loc, format!("{pre}{} and {} would both be {header}; rename one", generic_string(&other), generic_string(&target)));
                    return false;
                }
            }
        }
        if !is_loaded {
            mark_loaded(&target);
            if !load_file(&target, out, diags, stack, true) {
                return false;
            }
        }
        add_header(out, header);
    }

    // the files the merged components' bodies were written in
    for target in &bases {
        let header = header_of(target);
        if !loaded(target) {
            mark_loaded(target);
            if !load_file(target, out, diags, stack, true) {
                return false;
            }
        }
        add_header(out, header);
    }

    // controls this file uses and nobody has declared: after the explicit imports, before
    // this file's own components go into `out`
    if !settings().controls.is_empty() {
        let mut kinds: Vec<String> = Vec::new();
        for c in &file.components {
            if let Some(r) = c.root {
                collect_kinds(&out.elements, r, &mut kinds);
            }
        }
        // names written as elements: only a component or a native element declares one
        let element_kinds = kinds.clone();
        {
            let mut lits = Vec::new();
            for c in &file.components {
                if let Some(r) = c.root {
                    collect_literal_kinds(&out.elements, r, &mut lits);
                }
            }
            for k in lits {
                if !kinds.contains(&k) {
                    kinds.push(k);
                }
            }
        }
        // what the expressions read through -- holes included -- and then, for the names
        // outside an expression, the tokens
        {
            let mut quals = Vec::new();
            collect_qualifiers_file(&file, &out.elements, &mut quals);
            for q in quals {
                if !kinds.contains(&q) {
                    kinds.push(q);
                }
            }
        }
        for i in 0..toks.len().saturating_sub(1) {
            let t = &toks[i];
            if t.kind != crate::lexer::Tok::Ident || !t.text.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                continue;
            }
            if !toks[i + 1].is_punct(".") {
                continue;
            }
            if i > 0 && toks[i - 1].is_punct(".") {
                continue; // a member, as in `x.Theme.y`
            }
            if !kinds.contains(&t.text) {
                kinds.push(t.text.clone());
            }
        }

        let declared_in = |f: &File, name: &str| {
            f.components.iter().any(|c| c.name == name)
                || f.globals.iter().any(|g| g.name == name)
                || f.native_elements.iter().any(|n| n.name == name)
                || f.native_types.iter().any(|n| n.name == name)
                || f.enums.iter().any(|e| e.name == name)
                || f.structs.iter().any(|s| s.name == name)
        };
        let declared_as_element = |f: &File, name: &str| f.components.iter().any(|c| c.name == name) || f.native_elements.iter().any(|n| n.name == name);

        for kind in kinds {
            if runtime_class(&kind).is_some() {
                continue;
            }
            let as_element = element_kinds.contains(&kind);
            let declared = if as_element {
                declared_as_element(&file, &kind) || declared_as_element(out, &kind)
            } else {
                declared_in(&file, &kind) || declared_in(out, &kind)
            };
            if declared {
                continue;
            }
            let target = find_control(&kind);
            if target.as_os_str().is_empty() {
                continue; // not a control either; sema says what it is
            }
            let header = header_of(&target);
            if !loaded(&target) {
                mark_loaded(&target);
                if !load_file(&target, out, diags, stack, true) {
                    return false;
                }
            }
            add_header(out, header);
        }
    }
    stack.pop();

    let header = header_of(&path);
    for mut e in std::mem::take(&mut file.enums) {
        e.imported = imported;
        out.enums.push(e);
    }
    for mut s in std::mem::take(&mut file.structs) {
        s.imported = imported;
        out.structs.push(s);
    }
    for mut g in std::mem::take(&mut file.globals) {
        g.imported = imported;
        out.globals.push(g);
    }
    for mut n in std::mem::take(&mut file.native_types) {
        n.imported = imported;
        out.native_types.push(n);
    }
    for mut n in std::mem::take(&mut file.native_elements) {
        n.imported = imported;
        out.native_elements.push(n);
    }
    // two files declaring one component name both reach the generated code, which then
    // redefines it; said here, naming both. Duplicates inside one file are sema's to call.
    let mut twice = false;
    let declared_file = |c: &Component| generic_string(&Path::new(&c.dir).join(Path::new(&c.header).file_stem().unwrap_or_default()));
    let dir = generic_string(path.parent().unwrap_or(Path::new("")));
    for mut c in std::mem::take(&mut file.components) {
        c.imported = imported;
        c.header = header.clone();
        c.dir = dir.clone();
        if let Some(have) = out.components.iter().find(|h| h.name == c.name && !same_path(Path::new(&declared_file(h)), &path)) {
            diags.error(c.loc, format!("component '{}' is declared in {} and in {}", c.name, declared_file(have), generic_string(&path)));
            twice = true;
            out.components.push(c);
            break;
        }
        out.components.push(c);
    }
    if twice {
        return false;
    }

    // an imported file's `native { }` belongs to its own generated code, and so are the
    // Components it never uses
    if !imported {
        out.native = std::mem::take(&mut file.native);
        out.natives = std::mem::take(&mut file.natives);
        out.unused_components = std::mem::take(&mut file.unused_components);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins_round_trip() {
        let bytes = b"\xEF\xBB\xBFimport \"caf\xE9.dil\" // ok \xC3\xA9";
        let s = source_text(bytes);
        assert!(s.starts_with("import"));
        assert!(!valid_utf8_text(&s));
        assert_eq!(source_bytes(&s), &bytes[3..]);
        assert!(valid_utf8_text("caf\u{e9}"));
    }

    #[test]
    fn paths() {
        assert_eq!(generic_string(&lexically_normal(Path::new("ui/../card.dil"))), "card.dil");
        assert_eq!(generic_string(&lexically_normal(Path::new("a/./b/../c.dil"))), "a/c.dil");
        assert_eq!(control_file("SpinBox"), "spin_box.dil");
        assert!(known_accessible("Accessible.role") && !known_accessible("Accessible.rol"));
    }
}
