//! What rdil offers, read from its sources: the public functions, structs (with their
//! public fields and derives), enums and methods of each crate, by module path. rdil
//! mirrors DIL's names (`dil::net::get` is `rdil_net::get`), so dil2rdil maps a DIL call
//! by finding its Rust twin here, and takes the twin's signature to know where the
//! context goes and what a callback receives. A DIL name with no twin is not guessed at.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Sig {
    /// `self`, `&self`, `&mut self`, or "" for none
    pub recv: String,
    /// (name, type) after the receiver
    pub params: Vec<(String, String)>,
    /// "" for ()
    pub ret: String,
    pub generics: String,
}

#[derive(Clone, Debug, Default)]
pub struct Struct {
    pub fields: BTreeMap<String, String>,
    pub derives: Vec<String>,
    pub is_enum: bool,
    pub variants: Vec<String>,
}

#[derive(Default, Debug)]
pub struct Index {
    /// "rdil_net::get" -> its signature (functions at module level; several when a name
    /// is defined more than once, as a platform's twin)
    pub fns: BTreeMap<String, Vec<Sig>>,
    /// "rdil_net::Response" -> its fields
    pub types: BTreeMap<String, Struct>,
    /// "rdil_net::Response::summary" -> its signature
    pub methods: BTreeMap<String, Vec<Sig>>,
    /// a re-exported name -> where it is defined ("rdil_net::Response" -> "rdil_net::core::Response")
    pub alias: BTreeMap<String, String>,
    /// "rdil_net::Response" -> the traits implemented for it ("Clone", "Default")
    pub impls: BTreeMap<String, Vec<String>>,
    /// pub consts: "rdil_net::X" -> type
    pub consts: BTreeMap<String, String>,
    /// modules that are not public (an item there is reached by a re-export only)
    pub private_mods: std::collections::BTreeSet<String>,
}

/// Comments and string/char literals blanked (same length, so offsets hold).
fn blank(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
            continue;
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    continue;
                }
                if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                if b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        // raw strings r"..", r#".."#
        if b[i] == b'r' && (b.get(i + 1) == Some(&b'"') || b.get(i + 1) == Some(&b'#')) && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            let mut j = i + 1;
            let mut hashes = 0;
            while b.get(j) == Some(&b'#') {
                hashes += 1;
                j += 1;
            }
            if b.get(j) == Some(&b'"') {
                j += 1;
                while j < b.len() {
                    if b[j] == b'"' && (0..hashes).all(|h| b.get(j + 1 + h) == Some(&b'#')) {
                        j += 1 + hashes;
                        break;
                    }
                    j += 1;
                }
                for x in out.iter_mut().take(j.min(b.len())).skip(i + 1) {
                    if *x != b'\n' {
                        *x = b' ';
                    }
                }
                i = j;
                continue;
            }
        }
        if b[i] == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    out[i] = b' ';
                    i += 1;
                }
                if i < b.len() && b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        // a char literal (not a lifetime): 'x' or '\n'
        if b[i] == b'\'' {
            let lit = (b.get(i + 2) == Some(&b'\'')) || (b.get(i + 1) == Some(&b'\\'));
            if lit {
                let mut j = i + 1;
                while j < b.len() && b[j] != b'\'' {
                    if b[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                for x in out.iter_mut().take(j).skip(i + 1) {
                    *x = b' ';
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    // (ASCII only: rdil's names are, and byte offsets stay char boundaries)
    for x in out.iter_mut() {
        if *x >= 0x80 {
            *x = b' ';
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// From `at` (just past an opening bracket), the index of the matching close.
fn close(b: &[u8], mut at: usize, open: u8, shut: u8) -> usize {
    let mut depth = 1;
    while at < b.len() {
        if b[at] == open {
            depth += 1;
        } else if b[at] == shut {
            depth -= 1;
            if depth == 0 {
                return at;
            }
        }
        at += 1;
    }
    b.len()
}

/// Splits on commas at depth 0 of (), <>, [] -- but not the `>` of `->`.
pub fn split_top(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'<' => depth += 1,
            b'>' if i > 0 && b[i - 1] != b'-' => depth -= 1,
            b',' if depth == 0 => {
                out.push(s[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    let last = s[start..].trim();
    if !last.is_empty() {
        out.push(last.to_string());
    }
    out
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace("< ", "<").replace(" >", ">").replace("( ", "(").replace(" )", ")").replace(" ,", ",")
}

/// A `fn` at `at` (the `f` of `fn`): its name and signature, and where its body or `;` is.
fn parse_fn(text: &str, at: usize) -> Option<(String, Sig, usize)> {
    let b = text.as_bytes();
    let mut i = at + 2;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let ns = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    let name = text[ns..i].to_string();
    let mut generics = String::new();
    if b.get(i) == Some(&b'<') {
        let e = close(b, i + 1, b'<', b'>');
        generics = squash(&text[i + 1..e]);
        i = e + 1;
    }
    while i < b.len() && b[i] != b'(' {
        i += 1;
    }
    let pe = close(b, i + 1, b'(', b')');
    let params_text = &text[i + 1..pe];
    let mut j = pe + 1;
    // up to the body or the `;` (a where clause included)
    let mut depth = 0i32;
    while j < b.len() {
        match b[j] {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' if b[j - 1] != b'-' => depth -= 1,
            b')' | b']' => depth -= 1,
            b'{' | b';' if depth <= 0 => break,
            _ => {}
        }
        j += 1;
    }
    let tail = squash(&text[pe + 1..j]);
    let tail = tail.split(" where ").next().unwrap_or("").trim().to_string();
    let ret = tail.strip_prefix("->").map(|r| r.trim().to_string()).unwrap_or_default();
    let mut sig = Sig { ret, generics, ..Sig::default() };
    for (k, p) in split_top(params_text).into_iter().enumerate() {
        let p = squash(&p);
        if k == 0 && (p == "self" || p == "&self" || p == "&mut self" || p == "mut self" || p.starts_with("&'") && p.ends_with("self") || p.starts_with("self:")) {
            sig.recv = if p.contains("mut self") && p.starts_with('&') { "&mut self".into() } else if p.starts_with('&') { "&self".into() } else { "self".into() };
            continue;
        }
        if let Some((n, t)) = p.split_once(':') {
            sig.params.push((n.trim().trim_start_matches("mut ").to_string(), t.trim().to_string()));
        }
    }
    Some((name, sig, j))
}

struct Module {
    path: String,
    public: bool,
}

/// The crate's .rs files with their module paths (`rdil_net::cookies`), and whether
/// each module is public (declared `pub mod` all the way down).
fn modules(krate: &str, src: &Path) -> Vec<(PathBuf, Module)> {
    let mut out = Vec::new();
    let root = src.join("lib.rs");
    if root.exists() {
        walk_mod(krate, &root, krate.to_string(), true, &mut out);
    }
    out
}

fn walk_mod(krate: &str, file: &Path, path: String, public: bool, out: &mut Vec<(PathBuf, Module)>) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let text = blank(&text);
    out.push((file.to_path_buf(), Module { path: path.clone(), public }));
    let dir = if file.file_name().is_some_and(|n| n == "lib.rs" || n == "mod.rs") {
        file.parent().map(Path::to_path_buf).unwrap_or_default()
    } else {
        file.with_extension("")
    };
    // `[pub] mod x;` at depth 0
    let b = text.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'm' if depth == 0 && text[i..].starts_with("mod ") && (i == 0 || !b[i - 1].is_ascii_alphanumeric() && b[i - 1] != b'_') => {
                let line_start = text[..i].rfind('\n').map_or(0, |p| p + 1);
                let before = text[line_start..i].trim();
                let is_pub = before.ends_with("pub") || before.ends_with("pub(crate)") && false;
                let rest = &text[i + 4..];
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let after = rest[name.len()..].trim_start();
                if after.starts_with(';') && !name.is_empty() {
                    // `#[path = ..]` is not followed; cfg'd modules are all read
                    let f1 = dir.join(format!("{name}.rs"));
                    let f2 = dir.join(&name).join("mod.rs");
                    let f = if f1.exists() { f1 } else { f2 };
                    if f.exists() {
                        walk_mod(krate, &f, format!("{path}::{name}"), public && is_pub, out);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    let _ = krate;
}

/// The name an `impl` block is for: `impl<T> Foo<T>` -> Foo, `impl Clone for Foo` -> (Foo, Clone).
fn impl_target(head: &str) -> (String, Option<String>) {
    let h = squash(head);
    let h = h.strip_prefix("impl").unwrap_or(&h).trim();
    // drop impl's own generics
    let h = if h.starts_with('<') {
        let b = h.as_bytes();
        let e = close(b, 1, b'<', b'>');
        h[e + 1..].trim()
    } else {
        h
    };
    let (tr, ty) = match h.split_once(" for ") {
        Some((t, y)) => (Some(t.trim().to_string()), y.trim()),
        None => (None, h),
    };
    let base: String = ty.trim_start_matches('&').trim_start_matches("mut ").chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':').collect();
    let base = base.rsplit("::").next().unwrap_or("").to_string();
    let tr = tr.map(|t| t.split('<').next().unwrap_or("").rsplit("::").next().unwrap_or("").to_string());
    (base, tr)
}

impl Index {
    /// Reads the crates under `crates` (and rdil-ui's own tree).
    pub fn build(rust: &Path) -> Index {
        let mut ix = Index::default();
        let crates = rust.join("crates");
        let Ok(rd) = std::fs::read_dir(&crates) else { return ix };
        let mut dirs: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        dirs.sort();
        for d in dirs {
            let Some(name) = d.file_name().map(|n| n.to_string_lossy().replace('-', "_")) else { continue };
            if !name.starts_with("rdil") {
                continue;
            }
            for (file, m) in modules(&name, &d.join("src")) {
                let Ok(text) = std::fs::read_to_string(&file) else { continue };
                ix.read_file(&blank(&text), &m);
            }
        }
        ix.resolve_aliases();
        ix
    }

    fn read_file(&mut self, text: &str, m: &Module) {
        if !m.public {
            self.private_mods.insert(m.path.clone());
        }
        let b = text.as_bytes();
        let mut depth = 0i32;
        // (the depth an impl block opened at, its type)
        let mut impls: Vec<(i32, String)> = Vec::new();
        let mut i = 0;
        let word_at = |i: usize, w: &str| text[i..].starts_with(w) && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) && text[i + w.len()..].starts_with(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        while i < b.len() {
            match b[i] {
                b'{' => {
                    depth += 1;
                    i += 1;
                    continue;
                }
                b'}' => {
                    if impls.last().is_some_and(|(d, _)| *d == depth) {
                        impls.pop();
                    }
                    depth -= 1;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            // an inline module (`pub mod platform { .. }`): read as a module of its own
            if depth == 0 && word_at(i, "mod") {
                let rest = &text[i + 3..];
                let name: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let after_name = rest.trim_start()[name.len()..].trim_start();
                if !name.is_empty() && after_name.starts_with('{') {
                    let open = i + 3 + (rest.len() - after_name.len());
                    let close = close(b, open + 1, b'{', b'}');
                    let line_start = text[..i].rfind('\n').map_or(0, |p| p + 1);
                    let is_pub = text[line_start..i].trim().ends_with("pub");
                    let inner = Module { path: format!("{}::{name}", m.path), public: m.public && is_pub };
                    self.read_file(&text[open + 1..close.min(text.len())], &inner);
                    i = close + 1;
                    continue;
                }
            }
            if depth == 0 && word_at(i, "impl") {
                let open = text[i..].find('{').map(|p| p + i).unwrap_or(b.len());
                let (ty, tr) = impl_target(&text[i..open]);
                if let Some(tr) = tr {
                    self.impls.entry(format!("{}::{ty}", m.path)).or_default().push(tr);
                }
                impls.push((depth + 1, format!("{}::{ty}", m.path)));
                i = open;
                continue;
            }
            let is_pub = word_at(i, "pub");
            if is_pub {
                // pub [(crate)] [const|async|unsafe|extern ".."] fn / struct / enum / use / const / type
                let mut j = i + 3;
                if text[j..].starts_with('(') {
                    // pub(crate) and friends are not the crate's surface
                    i += 3;
                    continue;
                }
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                for q in ["const fn", "unsafe fn", "async fn"] {
                    if text[j..].starts_with(q) {
                        j += q.len() - 2;
                    }
                }
                if word_at(j, "fn") {
                    if let Some((name, sig, end)) = parse_fn(text, j) {
                        let in_impl = impls.last().filter(|(d, _)| *d == depth).map(|(_, t)| t.clone());
                        match in_impl {
                            Some(t) => self.methods.entry(format!("{t}::{name}")).or_default().push(sig),
                            None if depth == 0 => self.fns.entry(format!("{}::{name}", m.path)).or_default().push(sig),
                            None => {}
                        }
                        i = end;
                        continue;
                    }
                } else if depth == 0 && (word_at(j, "struct") || word_at(j, "enum")) {
                    let is_enum = word_at(j, "enum");
                    let k = j + if is_enum { 4 } else { 6 };
                    let rest = text[k..].trim_start();
                    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    let derives = derives_before(text, i);
                    let mut st = Struct { derives, is_enum, ..Struct::default() };
                    if let Some(open) = text[k..].find(['{', ';', '(']).map(|p| p + k)
                        && b[open] == b'{'
                    {
                        let e = close(b, open + 1, b'{', b'}');
                        for f in split_top(&text[open + 1..e]) {
                            let f = squash(&f);
                            let f = strip_attrs(&f);
                            if is_enum {
                                let v: String = f.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                                if !v.is_empty() {
                                    st.variants.push(v);
                                }
                            } else if let Some(rest) = f.strip_prefix("pub ")
                                && let Some((n, t)) = rest.split_once(':')
                            {
                                st.fields.insert(n.trim().to_string(), t.trim().to_string());
                            }
                        }
                    }
                    self.types.insert(format!("{}::{name}", m.path), st);
                } else if depth == 0 && word_at(j, "use") {
                    let end = text[j..].find(';').map(|p| p + j).unwrap_or(b.len());
                    self.read_use(&squash(&text[j + 3..end]), m);
                    i = end;
                    continue;
                } else if depth == 0 && (word_at(j, "const") || word_at(j, "static")) {
                    let k = j + if word_at(j, "const") { 5 } else { 6 };
                    let rest = text[k..].trim_start();
                    let end = rest.find(['=', ';']).unwrap_or(rest.len());
                    if let Some((n, t)) = rest[..end].split_once(':') {
                        self.consts.insert(format!("{}::{}", m.path, n.trim()), squash(t));
                    }
                } else if depth == 0 && word_at(j, "type") {
                    let rest = text[j + 4..].trim_start();
                    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if let Some(eq) = rest.find('=') {
                        let end = rest.find(';').unwrap_or(rest.len());
                        let target = squash(&rest[eq + 1..end]);
                        self.alias.insert(format!("{}::{name}", m.path), format!("type:{target}"));
                    }
                }
            }
            i += 1;
        }
    }

    fn read_use(&mut self, u: &str, m: &Module) {
        let krate = m.path.split("::").next().unwrap_or("").to_string();
        let abs = |p: &str| -> String {
            let p = p.trim();
            if let Some(r) = p.strip_prefix("crate::") {
                format!("{krate}::{r}")
            } else if let Some(r) = p.strip_prefix("self::") {
                format!("{}::{r}", m.path)
            } else if let Some(r) = p.strip_prefix("super::") {
                let parent = m.path.rsplit_once("::").map_or(krate.clone(), |x| x.0.to_string());
                format!("{parent}::{r}")
            } else if p.starts_with("rdil") {
                p.replace('-', "_")
            } else {
                format!("{}::{p}", m.path)
            }
        };
        // a::b::{C, D as E}, a::*, a::b
        if let Some(open) = u.find('{') {
            let base = u[..open].trim_end_matches("::").trim();
            let inner = u[open + 1..u.rfind('}').unwrap_or(u.len())].to_string();
            for part in split_top(&inner) {
                self.one_use(&abs(&format!("{base}::{}", part.trim())), m);
            }
        } else {
            self.one_use(&abs(u), m);
        }
    }

    fn one_use(&mut self, full: &str, m: &Module) {
        let (src, as_name) = match full.split_once(" as ") {
            Some((s, a)) => (s.trim().to_string(), a.trim().to_string()),
            None => (full.trim().to_string(), full.rsplit("::").next().unwrap_or("").trim().to_string()),
        };
        if as_name == "*" {
            let module = src.trim_end_matches("::*").to_string();
            self.alias.insert(format!("{}::*{}", m.path, self.alias.len()), format!("glob:{module}"));
        } else {
            self.alias.insert(format!("{}::{as_name}", m.path), src);
        }
    }

    /// Makes every re-exported name findable where it is re-exported.
    fn resolve_aliases(&mut self) {
        let aliases: Vec<(String, String)> = self.alias.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
        for _ in 0..3 {
            for (at, to) in &aliases {
                if let Some(module) = to.strip_prefix("glob:") {
                    let here = at.rsplit_once("::*").map(|x| x.0.to_string()).unwrap_or_default();
                    let pre = format!("{module}::");
                    let fns: Vec<(String, Vec<Sig>)> = self.fns.iter().filter(|(k, _)| k.starts_with(&pre) && !k[pre.len()..].contains("::")).map(|(k, v)| (format!("{here}::{}", &k[pre.len()..]), v.clone())).collect();
                    for (k, v) in fns {
                        self.fns.entry(k).or_insert(v);
                    }
                    let tys: Vec<(String, Struct)> = self.types.iter().filter(|(k, _)| k.starts_with(&pre) && !k[pre.len()..].contains("::")).map(|(k, v)| (format!("{here}::{}", &k[pre.len()..]), v.clone())).collect();
                    for (k, v) in tys {
                        self.copy_type(&format!("{pre}{}", k.rsplit("::").next().unwrap_or("")), &k, v);
                    }
                    continue;
                }
                if to.starts_with("type:") {
                    continue;
                }
                if let Some(f) = self.fns.get(to).cloned() {
                    self.fns.entry(at.clone()).or_insert(f);
                }
                if let Some(t) = self.types.get(to).cloned() {
                    self.copy_type(to, at, t);
                }
                // a module re-exported: its items under the new name
                let pre = format!("{to}::");
                let fns: Vec<(String, Vec<Sig>)> = self.fns.iter().filter(|(k, _)| k.starts_with(&pre)).map(|(k, v)| (format!("{at}::{}", &k[pre.len()..]), v.clone())).collect();
                for (k, v) in fns {
                    self.fns.entry(k).or_insert(v);
                }
            }
        }
    }

    fn copy_type(&mut self, from: &str, to: &str, t: Struct) {
        self.types.entry(to.to_string()).or_insert(t);
        let pre = format!("{from}::");
        let ms: Vec<(String, Vec<Sig>)> = self.methods.iter().filter(|(k, _)| k.starts_with(&pre)).map(|(k, v)| (format!("{to}::{}", &k[pre.len()..]), v.clone())).collect();
        for (k, v) in ms {
            self.methods.entry(k).or_insert(v);
        }
        if let Some(i) = self.impls.get(from).cloned() {
            self.impls.entry(to.to_string()).or_default().extend(i);
        }
    }

    pub fn has_trait(&self, ty: &str, tr: &str) -> bool {
        self.types.get(ty).is_some_and(|s| s.derives.iter().any(|d| d == tr)) || self.impls.get(ty).is_some_and(|v| v.iter().any(|d| d == tr))
    }

    pub fn method(&self, ty: &str, name: &str) -> Option<&Sig> {
        self.methods.get(&format!("{ty}::{name}")).and_then(|v| v.first())
    }

    /// Whether an item's path is reachable from outside its crate as written.
    pub fn is_public(&self, path: &str) -> bool {
        let module = path.rsplit_once("::").map_or("", |x| x.0);
        !self.private_mods.contains(module)
    }

    pub fn func(&self, path: &str) -> Option<&Sig> {
        self.fns.get(path).and_then(|v| v.first())
    }
}

fn strip_attrs(f: &str) -> String {
    let mut s = f.trim().to_string();
    while s.starts_with("#[") {
        let b = s.as_bytes();
        let e = close(b, 2, b'[', b']');
        s = s[(e + 1).min(s.len())..].trim().to_string();
    }
    s
}

/// The `#[derive(..)]` names right above an item starting at `at`.
fn derives_before(text: &str, at: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut head = &text[..at];
    for _ in 0..6 {
        let t = head.trim_end();
        if !t.ends_with(']') {
            break;
        }
        let Some(open) = t.rfind("#[") else { break };
        let attr = &t[open..];
        if let Some(r) = attr.strip_prefix("#[derive(") {
            for d in r.trim_end_matches(")]").split(',') {
                let d = d.trim().rsplit("::").next().unwrap_or("").to_string();
                if !d.is_empty() {
                    out.push(d);
                }
            }
        }
        head = &t[..open];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        let t = blank("pub fn get(cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {\n}\n");
        let at = t.find("fn").unwrap();
        let (n, s, _) = parse_fn(&t, at).unwrap();
        assert_eq!(n, "get");
        assert_eq!(s.params.len(), 3);
        assert_eq!(s.params[2].1, "impl FnOnce(&mut Cx, &Response) + 'static");
        assert_eq!(s.ret, "Handle");
        let t = blank("pub fn summary(&self) -> String { \"a{\".into() }");
        let (_, s, _) = parse_fn(&t, t.find("fn").unwrap()).unwrap();
        assert_eq!(s.recv, "&self");
    }

    #[test]
    fn reads_rdil_net() {
        let rust = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let ix = Index::build(&rust);
        assert!(ix.func("rdil_net::get").is_some(), "rdil_net::get");
        let r = ix.types.keys().find(|k| k.ends_with("::Response") && k.starts_with("rdil_net")).cloned().unwrap();
        assert!(ix.method(&r, "summary").is_some(), "{r}::summary");
    }
}
