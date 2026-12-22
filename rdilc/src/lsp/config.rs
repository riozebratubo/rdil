//! The app a file belongs to, and the options its build compiles it with (dilc's
//! read_app_config / discover_config / build_check_args, for rdil's build files).
//!
//! DIL reads `dil_app()` in a CMakeLists.txt. An rdil app says the same things in three
//! places (DECISIONS.md D7): its `build.rs` calls `rdilc::build::app(&[files], &Options {
//! .. })` (or `screens`), its `Cargo.toml` has features named after DIL's keywords
//! (`accessibility`), and `[package.metadata.rdil]` holds the rest (`lint = true`). The
//! nearest `Cargo.toml` above the file whose `build.rs` calls rdilc's build is the app's.

use super::text::{ext_of, join_normal, parent_of, path_key};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Debug, Default)]
pub struct AppConfig {
    pub found: bool,
    /// the Cargo.toml it came from
    pub manifest: String,
    /// ...and its directory
    pub dir: String,
    pub style: String,
    pub controls: String,
    pub argb_colors: bool,
    pub regex: bool,
    /// `--module audio`, `tray`, `dynamic`...
    pub modules: Vec<String>,
    pub accessibility: bool,
    pub lint: bool,
    pub sqlite_system: bool,
    pub requests: Vec<String>,
    pub queries: Vec<String>,
    pub dil_files: Vec<String>,
    pub routes: Vec<String>,
    pub links: Vec<String>,
}

/// The editor's own choices (initializationOptions), over the app's.
#[derive(Clone, Debug, Default)]
pub struct ConfigOverrides {
    pub style: String,
    pub argb_colors: bool,
    pub regex: bool,
    pub requests: Vec<String>,
    pub queries: Vec<String>,
    pub set: bool,
}

/// A Rust literal in a build script: a string, a bool, or a list of strings.
#[derive(Debug)]
enum Lit {
    Str(String),
    Bool(bool),
    List(Vec<String>),
    Other,
}

struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl Scan<'_> {
    fn ws(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            if self.s[self.i..].starts_with(b"/*") {
                match find(self.s, self.i + 2, b"*/") {
                    Some(e) => self.i = e + 2,
                    None => self.i = self.s.len(),
                }
                continue;
            }
            break;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            return true;
        }
        false
    }
    fn word(&mut self) -> String {
        self.ws();
        let b = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[b..self.i]).into_owned()
    }
    fn string(&mut self) -> Option<String> {
        self.ws();
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = Vec::new();
        while self.i < self.s.len() && self.s[self.i] != b'"' {
            if self.s[self.i] == b'\\' && self.i + 1 < self.s.len() {
                self.i += 1;
            }
            out.push(self.s[self.i]);
            self.i += 1;
        }
        self.i += 1;
        // `"x".into()`, `"x".to_string()`, `String::from("x")` all read as "x"
        self.ws();
        while self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            self.word();
            if self.eat(b'(') {
                self.skip_to_close(b'(', b')');
            }
            self.ws();
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }
    /// After an opener: to just past its closer.
    fn skip_to_close(&mut self, open: u8, close: u8) {
        let mut depth = 1;
        while self.i < self.s.len() && depth > 0 {
            if self.s[self.i] == b'"' {
                self.string();
                continue;
            }
            if self.s[self.i] == open {
                depth += 1;
            } else if self.s[self.i] == close {
                depth -= 1;
            }
            self.i += 1;
        }
    }
    fn list(&mut self) -> Vec<String> {
        // `vec![..]`, `&[..]`, `[..]`
        let mut out = Vec::new();
        loop {
            self.ws();
            if self.eat(b']') {
                break;
            }
            match self.string() {
                Some(s) => out.push(s),
                None => {
                    // anything else: up to the next , or ]
                    while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b']') {
                        self.i += 1;
                    }
                }
            }
            self.eat(b',');
            if self.i >= self.s.len() {
                break;
            }
        }
        out
    }
    fn literal(&mut self) -> Lit {
        self.ws();
        if self.s.get(self.i) == Some(&b'"') {
            return self.string().map_or(Lit::Other, Lit::Str);
        }
        if self.eat(b'&') {
            self.ws();
        }
        if self.eat(b'[') {
            return Lit::List(self.list());
        }
        let w = self.word();
        match w.as_str() {
            "true" => Lit::Bool(true),
            "false" => Lit::Bool(false),
            "vec" if self.eat(b'!') && self.eat(b'[') => Lit::List(self.list()),
            "String" => {
                // String::from("x")
                while self.i < self.s.len() && self.s[self.i] != b'(' && self.s[self.i] != b',' {
                    self.i += 1;
                }
                if self.eat(b'(') {
                    let s = self.string();
                    self.skip_to_close(b'(', b')');
                    return s.map_or(Lit::Other, Lit::Str);
                }
                Lit::Other
            }
            _ => {
                // something computed: skip it to the next , at this depth
                let mut depth = 0;
                while self.i < self.s.len() {
                    match self.s[self.i] {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' if depth == 0 => break,
                        b')' | b']' | b'}' => depth -= 1,
                        b',' if depth == 0 => break,
                        b'"' => {
                            self.string();
                            continue;
                        }
                        _ => {}
                    }
                    self.i += 1;
                }
                Lit::Other
            }
        }
    }
}

fn find(s: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    (from..s.len().saturating_sub(pat.len() - 1)).find(|&i| s[i..].starts_with(pat))
}

/// The files and Options a build script hands rdilc's `app()` or `screens()`.
fn read_build_rs(text: &str, dir: &str, cfg: &mut AppConfig) -> bool {
    let s = text.as_bytes();
    let mut at = None;
    for pat in [&b"build::app("[..], b"build::screens("] {
        if let Some(i) = find(s, 0, pat)
            && at.is_none_or(|a| i < a) {
                at = Some(i + pat.len());
            }
    }
    let Some(at) = at else { return false };
    let mut sc = Scan { s, i: at };
    if let Lit::List(files) = sc.literal() {
        cfg.dil_files = files.iter().map(|f| join_normal(dir, f)).collect();
    }
    sc.eat(b',');
    // `&rdilc::build::Options { ... }` or `&Options::default()`
    let rest = &s[sc.i..];
    let Some(open) = rest.iter().position(|&c| c == b'{' || c == b')') else { return true };
    if rest[open] != b'{' {
        return true;
    }
    sc.i += open + 1;
    loop {
        sc.ws();
        if sc.i >= s.len() || sc.eat(b'}') || s[sc.i..].starts_with(b"..") {
            break;
        }
        let field = sc.word();
        if field.is_empty() || !sc.eat(b':') {
            break;
        }
        let v = sc.literal();
        let abs = |v: &Vec<String>| v.iter().map(|f| join_normal(dir, f)).collect::<Vec<_>>();
        match (field.as_str(), v) {
            ("style", Lit::Str(x)) => cfg.style = x,
            ("controls", Lit::Str(x)) => cfg.controls = join_normal(dir, &x),
            ("regex", Lit::Bool(b)) => cfg.regex = b,
            ("accessibility", Lit::Bool(b)) => cfg.accessibility = b,
            ("sqlite_android", Lit::Bool(b)) => cfg.sqlite_system = b,
            ("modules", Lit::List(v)) => cfg.modules = v,
            ("requests", Lit::List(v)) => cfg.requests = abs(&v),
            ("queries", Lit::List(v)) => cfg.queries = abs(&v),
            ("routes", Lit::List(v)) => cfg.routes = abs(&v),
            ("links", Lit::List(v)) => cfg.links = v,
            _ => {}
        }
        sc.eat(b',');
    }
    true
}

/// What a Cargo.toml says that the check reads: the default features (`accessibility`)
/// and `[package.metadata.rdil]`'s `lint`.
fn read_cargo_toml(text: &str, cfg: &mut AppConfig) {
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if section == "features" && k == "default" && v.contains("\"accessibility\"") {
            cfg.accessibility = true;
        }
        if section == "package.metadata.rdil" && k == "lint" && v == "true" {
            cfg.lint = true;
        }
    }
}

pub fn read_app_config(manifest: &Path, default_style: &str) -> AppConfig {
    let mut cfg = AppConfig { style: default_style.to_string(), ..AppConfig::default() };
    let dir = manifest.parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let Ok(build) = std::fs::read_to_string(Path::new(&dir).join("build.rs")) else { return cfg };
    if !build.contains("rdilc") || !read_build_rs(&build, &dir, &mut cfg) {
        return cfg;
    }
    if let Ok(toml) = std::fs::read_to_string(manifest) {
        read_cargo_toml(&toml, &mut cfg);
    }
    if cfg.style.is_empty() {
        cfg.style = default_style.to_string();
    }
    cfg.found = true;
    cfg.manifest = manifest.to_string_lossy().replace('\\', "/");
    cfg.dir = dir;
    cfg
}

pub type ConfigCache = BTreeMap<String, (Option<SystemTime>, Option<SystemTime>, AppConfig)>;

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The nearest Cargo.toml above `path` whose build.rs calls rdilc's build, read.
pub fn discover_config(path: &str, default_style: &str, cache: Option<&mut ConfigCache>) -> AppConfig {
    let mut local = ConfigCache::new();
    let cc = cache.unwrap_or(&mut local);
    let mut dir = Path::new(path).parent().map(Path::to_path_buf);
    let mut depth = 0;
    while let Some(d) = dir {
        if depth >= 12 || d.as_os_str().is_empty() {
            break;
        }
        let cm = d.join("Cargo.toml");
        if cm.exists() {
            let (mt, bt) = (mtime(&cm), mtime(&d.join("build.rs")));
            let k = cm.to_string_lossy().replace('\\', "/");
            let fresh = cc.get(&k).is_some_and(|e| e.0 == mt && e.1 == bt);
            if !fresh {
                cc.insert(k.clone(), (mt, bt, read_app_config(&cm, default_style)));
            }
            let c = &cc[&k].2;
            if c.found {
                return c.clone();
            }
        }
        dir = d.parent().map(Path::to_path_buf);
        depth += 1;
    }
    AppConfig { style: default_style.to_string(), ..AppConfig::default() }
}

/// The argument list for `rdilc --check` on one file, against the app's own options.
pub fn build_check_args(rdilc: &str, controls: &str, lint: bool, path: &str, cfg: &AppConfig, ov: &ConfigOverrides) -> Vec<String> {
    let ext = ext_of(path);
    let mut args = vec![rdilc.to_string(), "--check".to_string(), path.to_string()];
    let mut push = |a: &str, b: Option<&str>| {
        args.push(a.to_string());
        if let Some(b) = b {
            args.push(b.to_string());
        }
    };
    if ext == ".dil" && (lint || cfg.lint) {
        push("--lint", None);
    }
    if ext == ".dil" || ext == ".nav" {
        let ctl = if !cfg.controls.is_empty() { cfg.controls.clone() } else { controls.to_string() };
        if !ctl.is_empty() {
            push("--controls", Some(&ctl));
        }
        let style = if ov.set && !ov.style.is_empty() { &ov.style } else { &cfg.style };
        push("--style", Some(style));
        if cfg.regex || ov.regex {
            push("--regex", None);
        }
        for m in &cfg.modules {
            push("--module", Some(m));
        }
        if cfg.argb_colors || ov.argb_colors {
            push("--argb-colors", None);
        }
        // a file in no app is checked whole; an app's, as its build reads it
        if cfg.accessibility || !cfg.found {
            push("--accessibility", None);
        }
        if ext == ".dil" {
            for r in &cfg.routes {
                push("--routes", Some(r));
            }
        }
        for l in &cfg.links {
            push("--link", Some(l));
        }
        let reqs = if ov.set && !ov.requests.is_empty() { &ov.requests } else { &cfg.requests };
        for r in reqs {
            push("--requests", Some(r));
        }
        let qrys = if ov.set && !ov.queries.is_empty() { &ov.queries } else { &cfg.queries };
        for q in qrys {
            push("--queries", Some(q));
        }
        if !qrys.is_empty() && cfg.sqlite_system {
            push("--sqlite", Some("android"));
        }
    } else if ext == ".qry" {
        if cfg.sqlite_system {
            push("--sqlite", Some("android"));
        }
        let qrys = if ov.set && !ov.queries.is_empty() { &ov.queries } else { &cfg.queries };
        for q in qrys {
            if path_key(q) != path_key(path) {
                push("--with", Some(q));
            }
        }
    }
    args
}

/// The app's folder, for "same app" tests.
pub fn same_app(a: &AppConfig, b: &AppConfig) -> bool {
    a.found && b.found && a.manifest == b.manifest
}

pub fn dir_of(path: &str) -> String {
    parent_of(path)
}
