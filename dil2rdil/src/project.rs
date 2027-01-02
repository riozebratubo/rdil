//! A DIL app folder as dil2rdil reads it: its CMakeLists.txt's `project()` and
//! `dil_app(...)` (or `dil_android_app` / the platform variants -- the same words), its
//! manifests and its files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// dil_app()'s words without a value: DIL's opt-in keywords (each a Cargo feature of the
/// `rdil` facade, lower-cased, D7).
pub const FLAGS: &[&str] = &[
    "SQL", "PDFIUM", "FILE_PROVIDER", "RESULT_ACTIVITY", "REGEX", "REGEX_UNICODE", "NOTIFICATIONS", "BACKGROUND_WORK", "DOWNLOADS", "PUSH",
    "ALARMS", "DYNAMIC", "ACCESSIBILITY", "LINT", "BLUETOOTH", "SYSTEM_TOAST", "IMAGE_WEBP", "IMAGE_AVIF", "IMAGE_HEIC", "PROCESS",
    "MEDIA_LIBRARY", "SYSTEM_TRAY", "AUTOSTART", "SYSTEM_VOLUME", "SYSTEM_STATS", "NOW_PLAYING", "OCR", "KEEP_ALIVE", "FILE_TOOLS",
    "VIDEO", "OPENGL_FALLBACK", "CAMERA", "SHARE", "SHARE_IN", "DEMANGLER", "HYBRID_CRT", "KEY_DEBOUNCE", "NET", "ZIP", "XML", "DOC", "TASKBAR_PROGRESS",
    "WAV", "CRYPTO", "SECRET",
];

/// Words that take one value.
pub const ONE: &[&str] = &[
    "NAMESPACE", "STYLE", "MAX_LAYOUT_PASSES", "REQUEST_NAMESPACE", "QUERY_NAMESPACE", "COLORS", "FONT_SIZES", "VERSION_NAME",
    "VERSION_CODE", "PUSH_CONFIG", "SQLITE", "FONT", "TARGET_SDK", "GLYPH_SMOOTHING",
];

/// Words that take a list.
pub const LISTS: &[&str] = &[
    "SOURCES", "DIL", "REQUESTS", "QUERIES", "ROUTES", "ASSETS", "ICONS", "FONTS", "INCLUDES", "PREVIEW_HARNESS", "SHARED_LIBS",
    "EXTERNAL_SUBDIRS", "LIBS", "DEFINES", "TRANSLATIONS", "LOCALES", "TEXT", "HYPHENATION", "AUDIO", "LINKS",
];

#[derive(Default, Debug)]
pub struct App {
    pub dir: PathBuf,
    /// project(<name>)
    pub name: String,
    pub flags: Vec<String>,
    pub one: BTreeMap<String, String>,
    pub lists: BTreeMap<String, Vec<String>>,
    /// words dil2rdil did not know, kept for the report
    pub unknown: Vec<String>,
    /// the CMake lines outside dil_app() and project(), for the report
    pub other_cmake: Vec<String>,
    /// `set(DIL_APP_VARIANTS ..)`: the variants the app is built in
    pub variants: Vec<String>,
}

impl App {
    pub fn list(&self, w: &str) -> &[String] {
        self.lists.get(w).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn has(&self, w: &str) -> bool {
        self.flags.iter().any(|f| f == w)
    }

    /// A path dil_app() named, made relative to the app folder when it is inside it.
    pub fn rel(&self, p: &str) -> String {
        let p = p.replace("${CMAKE_CURRENT_SOURCE_DIR}/", "").replace("${CMAKE_CURRENT_LIST_DIR}/", "").replace('\\', "/");
        let dir = self.dir.to_string_lossy().replace('\\', "/");
        p.strip_prefix(&format!("{dir}/")).map(str::to_string).unwrap_or(p)
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        let p = Path::new(rel);
        if p.is_absolute() { p.to_path_buf() } else { self.dir.join(p) }
    }
}

/// One word of a call: whether it was quoted matters to a condition (a quoted word is a
/// value, a bare one may name a variable).
#[derive(Clone, Debug, Default)]
struct Arg {
    text: String,
    quoted: bool,
}

/// CMake's words of a call: quoted strings kept whole (an empty one too), comments dropped.
fn words(text: &str) -> Vec<Arg> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                quoted = false;
                out.push(Arg { text: std::mem::take(&mut cur), quoted: true });
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '#' => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                if !cur.is_empty() {
                    out.push(Arg { text: std::mem::take(&mut cur), quoted: false });
                }
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(Arg { text: std::mem::take(&mut cur), quoted: false });
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(Arg { text: cur, quoted: false });
    }
    out
}

/// The calls of a CMakeLists.txt: (name, its words).
fn calls(text: &str) -> Vec<(String, Vec<Arg>)> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // a comment line
        if b[i] == b'#' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let name = text[start..i].to_string();
            let mut j = i;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            if j < b.len() && b[j] == b'(' {
                let mut depth = 0;
                let mut k = j;
                let mut quoted = false;
                while k < b.len() {
                    match b[k] {
                        b'"' => quoted = !quoted,
                        b'#' if !quoted => {
                            while k < b.len() && b[k] != b'\n' {
                                k += 1;
                            }
                            continue;
                        }
                        b'(' if !quoted => depth += 1,
                        b')' if !quoted => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                let inner = &text[j + 1..k.min(b.len())];
                out.push((name, words(inner)));
                i = k + 1;
                continue;
            }
            continue;
        }
        i += 1;
    }
    out
}

/// A condition's answer: known either way, or not knowable here (a platform, a target, a
/// regex) -- where dil2rdil takes the branch, as it took every branch before R18.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tri {
    Yes,
    No,
    Maybe,
}

fn tri_not(a: Tri) -> Tri {
    match a {
        Tri::Yes => Tri::No,
        Tri::No => Tri::Yes,
        Tri::Maybe => Tri::Maybe,
    }
}

fn tri_and(a: Tri, b: Tri) -> Tri {
    if a == Tri::No || b == Tri::No {
        Tri::No
    } else if a == Tri::Yes && b == Tri::Yes {
        Tri::Yes
    } else {
        Tri::Maybe
    }
}

fn tri_or(a: Tri, b: Tri) -> Tri {
    if a == Tri::Yes || b == Tri::Yes {
        Tri::Yes
    } else if a == Tri::No && b == Tri::No {
        Tri::No
    } else {
        Tri::Maybe
    }
}

/// CMake's false constants (qt2dil_cmake.cpp's is_false_constant).
fn is_false_constant(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    v.is_empty() || ["0", "off", "no", "false", "n", "ignore", "notfound"].contains(&l.as_str()) || l.ends_with("-notfound")
}

/// ...and its true ones: a non-zero number too.
fn is_true_constant(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    ["1", "on", "yes", "true", "y"].contains(&l.as_str()) || v.parse::<f64>().is_ok_and(|d| d != 0.0)
}

/// What decides on the platform: unknown here, rdil's apps being built for every one.
fn is_platform_name(n: &str) -> bool {
    ["WIN32", "APPLE", "IOS", "MSVC", "MINGW", "LINUX", "CMAKE_SYSTEM_NAME", "ANDROID", "UNIX", "EMSCRIPTEN", "WASM"].contains(&n)
}

/// CMake as far as an app's CMakeLists.txt goes (qt2dil_cmake.cpp's reader, review
/// 2026-11-07, mirrored in R18): set, list, get_filename_component, and if / elseif / else
/// decided where they can be.
struct Eval {
    vars: BTreeMap<String, String>,
}

impl Eval {
    fn get(&self, name: &str) -> String {
        self.vars.get(name).cloned().unwrap_or_default()
    }

    /// `${NAME}` replaced by its value. A name not set stays as written: `${REPO}` and the
    /// like are the DIL tree's, which rdil does not have (and a condition reading one is
    /// not decided).
    fn expand(&self, w: &str) -> String {
        let mut s = w.to_string();
        let mut from = 0;
        for _ in 0..16 {
            let Some(at) = s[from..].find("${").map(|a| a + from) else { break };
            let Some(end) = s[at..].find('}').map(|e| e + at) else { break };
            let name = s[at + 2..end].to_string();
            match self.vars.get(&name) {
                Some(v) => {
                    let v = v.clone();
                    s.replace_range(at..=end, &v);
                    from = at + v.len();
                }
                None => from = end + 1,
            }
        }
        s
    }

    /// A command's words, expanded and split at `;` (a quoted word stays one, empty or not).
    fn args(&self, a: &[Arg]) -> Vec<String> {
        let mut out = Vec::new();
        for x in a {
            let v = self.expand(&x.text);
            if x.quoted {
                out.push(v);
            } else {
                out.extend(v.split(';').filter(|p| !p.is_empty()).map(str::to_string));
            }
        }
        out
    }

    // ---- conditions ----

    fn constant_or_var(&self, tok: &str) -> Tri {
        if is_platform_name(tok) || tok.contains("${") {
            return Tri::Maybe;
        }
        if is_true_constant(tok) {
            return Tri::Yes;
        }
        if is_false_constant(tok) {
            return Tri::No;
        }
        match self.vars.get(tok) {
            None => Tri::No,
            Some(v) if is_false_constant(v) => Tri::No,
            Some(_) => Tri::Yes,
        }
    }

    /// A bare word in a comparison is a variable's name when one is set, else itself.
    fn value_of(&self, tok: &str) -> String {
        self.vars.get(tok).cloned().unwrap_or_else(|| tok.to_string())
    }

    fn cond(&self, a: &[Arg]) -> Tri {
        if a.iter().any(|x| x.text.contains("$<")) {
            return Tri::Maybe;
        }
        // a quoted word or a ${X} is a value, already expanded; a bare word stays a name.
        // An empty value stays empty: `"${X}" STREQUAL ""` is not `"0" STREQUAL "0"`.
        let t: Vec<(String, bool)> = a.iter().map(|x| if x.quoted || x.text.contains("${") { (self.expand(&x.text), true) } else { (x.text.clone(), false) }).collect();
        let mut i = 0;
        self.or(&t, &mut i)
    }

    fn or(&self, t: &[(String, bool)], i: &mut usize) -> Tri {
        let mut v = self.and(t, i);
        while *i < t.len() && !t[*i].1 && t[*i].0 == "OR" {
            *i += 1;
            v = tri_or(v, self.and(t, i));
        }
        v
    }

    fn and(&self, t: &[(String, bool)], i: &mut usize) -> Tri {
        let mut v = self.not(t, i);
        while *i < t.len() && !t[*i].1 && t[*i].0 == "AND" {
            *i += 1;
            v = tri_and(v, self.not(t, i));
        }
        v
    }

    fn not(&self, t: &[(String, bool)], i: &mut usize) -> Tri {
        if *i < t.len() && !t[*i].1 && t[*i].0 == "NOT" {
            *i += 1;
            return tri_not(self.not(t, i));
        }
        self.unary(t, i)
    }

    fn unary(&self, t: &[(String, bool)], i: &mut usize) -> Tri {
        let Some((tok, quoted)) = t.get(*i).cloned() else { return Tri::No };
        if !quoted {
            match tok.as_str() {
                "(" => {
                    *i += 1;
                    let v = self.or(t, i);
                    if t.get(*i).is_some_and(|x| x.0 == ")") {
                        *i += 1;
                    }
                    return v;
                }
                "DEFINED" => {
                    *i += 1;
                    let n = t.get(*i).map(|x| x.0.clone()).unwrap_or_default();
                    *i += 1;
                    return if self.vars.contains_key(&n) { Tri::Yes } else { Tri::No };
                }
                "EXISTS" | "IS_DIRECTORY" | "IS_ABSOLUTE" => {
                    *i += 1;
                    let p = PathBuf::from(t.get(*i).map(|x| self.expand(&x.0)).unwrap_or_default());
                    *i += 1;
                    if tok == "IS_ABSOLUTE" {
                        return if p.is_absolute() { Tri::Yes } else { Tri::No };
                    }
                    // Not decided here, unlike qt2dil's: what a file beside the app turns on
                    // (notifywork's google-services.json: push) is the app's whichever machine
                    // converts it, and the conversion keeps it (D84).
                    return Tri::Maybe;
                }
                "COMMAND" | "TARGET" | "POLICY" | "TEST" => {
                    *i += 2;
                    return Tri::Maybe;
                }
                _ => {}
            }
        }
        *i += 1;
        // an operand, maybe followed by a comparison
        const CMP: &[&str] = &[
            "STREQUAL", "EQUAL", "LESS", "GREATER", "LESS_EQUAL", "GREATER_EQUAL", "VERSION_LESS", "VERSION_GREATER", "VERSION_EQUAL", "VERSION_LESS_EQUAL", "VERSION_GREATER_EQUAL", "MATCHES", "IN_LIST", "STRLESS", "STRGREATER", "PATH_EQUAL",
        ];
        if let (Some((op, false)), Some((rhs, rq))) = (t.get(*i).cloned(), t.get(*i + 1).cloned())
            && CMP.contains(&op.as_str())
        {
            *i += 2;
            let a = if quoted { tok.clone() } else { self.value_of(&tok) };
            let b = if rq || op == "MATCHES" { rhs.clone() } else { self.value_of(&rhs) };
            if a.contains("${") || b.contains("${") {
                return Tri::Maybe;
            }
            let num = |s: &str| s.trim().parse::<f64>().unwrap_or(0.0);
            let yes = |b: bool| if b { Tri::Yes } else { Tri::No };
            return match op.as_str() {
                "STREQUAL" => yes(a == b),
                "EQUAL" => yes(num(&a) == num(&b)),
                "LESS" => yes(num(&a) < num(&b)),
                "GREATER" => yes(num(&a) > num(&b)),
                "LESS_EQUAL" => yes(num(&a) <= num(&b)),
                "GREATER_EQUAL" => yes(num(&a) >= num(&b)),
                "IN_LIST" => yes(self.get(&rhs).split(';').any(|e| e == a)),
                _ => Tri::Maybe,
            };
        }
        if quoted {
            // a value: "${X}" as X's own truth, an empty one false
            if tok.contains("${") {
                return Tri::Maybe;
            }
            return if is_true_constant(&tok) {
                Tri::Yes
            } else if is_false_constant(&tok) || tok.is_empty() {
                Tri::No
            } else {
                // a quoted string that is no constant is no variable either (CMP0054)
                Tri::No
            };
        }
        self.constant_or_var(&tok)
    }

    // ---- commands ----

    /// list(APPEND|PREPEND|GET|LENGTH|REMOVE_ITEM): what an app's CMakeLists.txt uses. False
    /// for any other (TRANSFORM, SORT, ...): the report says it was not carried over.
    fn list(&mut self, a: &[String]) -> bool {
        let (Some(op), Some(var)) = (a.first(), a.get(1)) else { return false };
        let mut items: Vec<String> = self.get(var).split(';').filter(|p| !p.is_empty()).map(str::to_string).collect();
        match op.as_str() {
            "APPEND" => {
                items.extend(a[2..].iter().cloned());
                self.vars.insert(var.clone(), items.join(";"));
            }
            "PREPEND" => {
                let mut v: Vec<String> = a[2..].to_vec();
                v.extend(items);
                self.vars.insert(var.clone(), v.join(";"));
            }
            "LENGTH" if a.len() > 2 => {
                self.vars.insert(a[2].clone(), items.len().to_string());
            }
            // list(GET <list> <index>... <out>): negative indexes count from the end; one out
            // of range gives nothing
            "GET" if a.len() > 3 => {
                let n = items.len() as i64;
                let got: Vec<String> = a[2..a.len() - 1]
                    .iter()
                    .filter_map(|x| x.parse::<i64>().ok())
                    .filter_map(|k| {
                        let k = if k < 0 { n + k } else { k };
                        (0..n).contains(&k).then(|| items[k as usize].clone())
                    })
                    .collect();
                self.vars.insert(a[a.len() - 1].clone(), got.join(";"));
            }
            "REMOVE_ITEM" => {
                items.retain(|x| !a[2..].contains(x));
                self.vars.insert(var.clone(), items.join(";"));
            }
            _ => return false,
        }
        true
    }

    /// get_filename_component(<var> <file> <mode>): NAME_WE and EXT cut at the FIRST dot of
    /// the name (CMake's rule; LAST_EXT and NAME_WLE at the last).
    fn filename_component(&mut self, a: &[String]) {
        let (Some(var), Some(file), Some(mode)) = (a.first(), a.get(1), a.get(2)) else { return };
        let f = file.replace('\\', "/");
        let (dir, name) = f.rsplit_once('/').map_or(("", f.as_str()), |(d, n)| (d, n));
        let first = name.find('.');
        let last = name.rfind('.');
        let v = match mode.as_str() {
            "NAME" => name.to_string(),
            "DIRECTORY" | "PATH" => dir.to_string(),
            "NAME_WE" => first.map_or(name, |d| &name[..d]).to_string(),
            "EXT" => first.map_or("", |d| &name[d..]).to_string(),
            "NAME_WLE" => last.map_or(name, |d| &name[..d]).to_string(),
            "LAST_EXT" => last.map_or("", |d| &name[d..]).to_string(),
            _ => return,
        };
        self.vars.insert(var.clone(), v);
    }
}

/// Where `cmds[at]` (an if or a foreach) ends.
fn block_end(cmds: &[(String, Vec<Arg>)], at: usize, end: usize) -> usize {
    let opens = |n: &str| matches!(n, "if" | "foreach" | "while" | "function" | "macro" | "block");
    let closes = |n: &str| matches!(n, "endif" | "endforeach" | "endwhile" | "endfunction" | "endmacro" | "endblock");
    let mut depth = 0;
    for (i, (n, _)) in cmds.iter().enumerate().take(end).skip(at) {
        let n = n.to_ascii_lowercase();
        if opens(&n) {
            depth += 1;
        } else if closes(&n) {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
    }
    end
}

/// What reading an app's CMakeLists.txt finds, from its text: the app (its dil_app() call
/// once one was seen) and CMake's variables at the end.
struct Reading {
    app: App,
    seen_app: bool,
    cm: PathBuf,
    ev: Eval,
}

impl Reading {
    fn new(dir: &Path, cm: PathBuf) -> Reading {
        let mut vars: BTreeMap<String, String> = BTreeMap::new();
        vars.insert("CMAKE_CURRENT_SOURCE_DIR".into(), dir.to_string_lossy().into_owned());
        vars.insert("CMAKE_CURRENT_LIST_DIR".into(), dir.to_string_lossy().into_owned());
        // what find-dil.cmake sets: the checkout at or above the app, or a dil/ beside one of those
        let found = dir.ancestors().flat_map(|d| [d.to_path_buf(), d.join("dil")]).find(|d| d.join("dil-use.cmake").is_file());
        if let Some(root) = std::env::var_os("DIL_ROOT").map(PathBuf::from).or(found) {
            vars.insert("DIL_DIR".into(), format!("{}/dil", root.to_string_lossy().replace('\\', "/")));
        }
        vars.insert("DIL_DEFAULT_STYLE".into(), "material".into());
        vars.insert("DIL_STYLES".into(), "material;materialyou;cupertino;fluent;simple;material2;materialp".into());
        vars.insert("DIL_APP_VARIANT".into(), String::new());
        Reading { app: App { dir: dir.to_path_buf(), ..App::default() }, seen_app: false, cm, ev: Eval { vars } }
    }

    fn run(&mut self, cmds: &[(String, Vec<Arg>)], b: usize, e: usize, in_loop: u32) -> Result<(), String> {
        let mut i = b;
        while i < e {
            let (name, raw) = &cmds[i];
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "if" => {
                    // the branches: split at elseif / else at this depth
                    let end = block_end(cmds, i, e);
                    let mut branches: Vec<(usize, usize, usize)> = Vec::new(); // (cond, body from, body to)
                    let (mut cur, mut depth) = (i, 0);
                    for (k, (n, _)) in cmds.iter().enumerate().take(end + 1).skip(i) {
                        let n = n.to_ascii_lowercase();
                        if matches!(n.as_str(), "if" | "foreach" | "while" | "function" | "macro" | "block") {
                            depth += 1;
                        } else if matches!(n.as_str(), "endif" | "endforeach" | "endwhile" | "endfunction" | "endmacro" | "endblock") {
                            depth -= 1;
                            if depth == 0 {
                                branches.push((cur, cur + 1, k));
                                break;
                            }
                        } else if depth == 1 && (n == "elseif" || n == "else") {
                            branches.push((cur, cur + 1, k));
                            cur = k;
                        }
                    }
                    let mut taken = false;
                    for (c, from, to) in branches {
                        let is_else = cmds[c].0.eq_ignore_ascii_case("else");
                        let t = if taken { Tri::No } else if is_else { Tri::Yes } else { self.ev.cond(&cmds[c].1) };
                        if t == Tri::Yes {
                            taken = true;
                        }
                        // an undecided branch is taken too, its sets in order (the last
                        // `set` of a name wins, which is an else's default)
                        if t != Tri::No {
                            self.run(cmds, from, to, in_loop)?;
                        }
                    }
                    i = end + 1;
                    continue;
                }
                // a loop's body is read once, for what it sets (dil_app() in one is refused)
                "foreach" | "while" => {
                    let end = block_end(cmds, i, e);
                    self.run(cmds, i + 1, end, in_loop + 1)?;
                    i = end + 1;
                    continue;
                }
                "function" | "macro" => {
                    self.app.other_cmake.push(format!("{name}({}) body skipped", raw.first().map_or("", |a| a.text.as_str())));
                    i = block_end(cmds, i, e) + 1;
                    continue;
                }
                _ => {}
            }
            let w = self.ev.args(raw);
            match lower.as_str() {
                "set" if !w.is_empty() => {
                    let value: Vec<String> = w[1..].iter().take_while(|x| *x != "CACHE" && *x != "PARENT_SCOPE").cloned().collect();
                    if w[0] == "DIL_APP_VARIANTS" {
                        self.app.variants = value.clone();
                    }
                    self.ev.vars.insert(w[0].clone(), value.join(";"));
                }
                "unset" if !w.is_empty() => {
                    self.ev.vars.remove(&w[0]);
                }
                "list" => {
                    if !self.ev.list(&w) {
                        self.app.other_cmake.push(format!("{name}({})", w.join(" ")));
                    }
                }
                "get_filename_component" => self.ev.filename_component(&w),
                "message" | "option" | "cmake_minimum_required" | "include" => {}
                // where DIL is (find-dil.cmake): nothing of the app's
                "find_file" if w.first().is_some_and(|v| v == "FIND_DIL") => {}
                // DIL's apps are one folder each: what another holds is not read (and a
                // folder that adds itself cannot loop)
                "add_subdirectory" => self.app.other_cmake.push(format!("{name}({})", w.join(" "))),
                _ if in_loop > 0 && lower.starts_with("dil_") && lower.ends_with("app") => {
                    return Err(format!("{}: dil_app() inside a foreach (one app per loop turn): convert each turn's app by hand", self.cm.display()));
                }
                "project" => self.app.name = w.first().cloned().unwrap_or_default(),
                "dil_app" | "dil_android_app" | "dil_windows_app" | "dil_linux_app" | "dil_macos_app" | "dil_ios_app" if !self.seen_app => {
                    self.seen_app = true;
                    let app = &mut self.app;
                    let mut list: Option<String> = None;
                    let mut it = w.into_iter().peekable();
                    while let Some(word) = it.next() {
                        if FLAGS.contains(&word.as_str()) {
                            // DYNAMIC is a flag that names components after it
                            list = (word == "DYNAMIC").then(|| word.clone());
                            app.flags.push(word);
                        } else if ONE.contains(&word.as_str()) {
                            if let Some(v) = it.next() {
                                app.one.insert(word, v);
                            }
                            list = None;
                        } else if LISTS.contains(&word.as_str()) {
                            app.lists.entry(word.clone()).or_default();
                            list = Some(word);
                        } else if let Some(l) = &list {
                            app.lists.entry(l.clone()).or_default().push(word);
                        } else {
                            app.unknown.push(word);
                        }
                    }
                }
                _ => self.app.other_cmake.push(format!("{name}({})", w.join(" "))),
            }
            i += 1;
        }
        Ok(())
    }
}

/// Reads `text` as the CMakeLists.txt of `dir`.
fn read_text(dir: &Path, cm: PathBuf, text: &str) -> Result<Reading, String> {
    let mut r = Reading::new(dir, cm);
    let cmds = calls(text);
    r.run(&cmds, 0, cmds.len(), 0)?;
    Ok(r)
}

pub fn read(dir: &Path) -> Result<App, String> {
    let cm = dir.join("CMakeLists.txt");
    let text = std::fs::read_to_string(&cm).map_err(|e| format!("{}: {e}", cm.display()))?;
    let dir = &std::path::absolute(dir).map_err(|e| e.to_string())?;
    let dir = &PathBuf::from(crate::clang::norm(&dir.to_string_lossy()).replace("/./", "/"));
    let r = read_text(dir, cm, &text)?;
    if !r.seen_app {
        return Err(format!("{}: no dil_app() call", r.cm.display()));
    }
    let mut app = r.app;
    if app.name.is_empty() {
        app.name = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "app".into());
    }
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dil_app() {
        let text = "cmake_minimum_required(VERSION 3.22)\nproject(fetch CXX C)\n# a comment (with parens)\ninclude(${X}/dil/CMakeLists.txt)\n\
dil_app(\n    SOURCES  main.cpp\n             fetch_json.cpp\n    DIL      ${CMAKE_CURRENT_SOURCE_DIR}/fetch.dil\n    INCLUDES ${CMAKE_CURRENT_SOURCE_DIR}\n    SQL\n    STYLE fluent\n    LOCALES sv tr)\n";
        let c = calls(text);
        assert_eq!(c[1].0, "project");
        let d = c.iter().find(|x| x.0 == "dil_app").unwrap();
        assert_eq!(d.1[0].text, "SOURCES");
        assert!(d.1.iter().any(|a| a.text == "fluent"));
    }

    /// `RES` after reading `text` (DIL's tests/convert-compat/cmake-eval-test.cpp eval()).
    fn eval(text: &str) -> String {
        let r = read_text(Path::new("/nowhere"), PathBuf::from("CMakeLists.txt"), text).expect("read");
        r.ev.get("RES")
    }

    // DIL's tests/convert-compat/cmake-eval-test.cpp (qt2dil's reader against CMake's own
    // rules, review 2026-11-07), on dil2rdil's reader (D84).
    #[test]
    fn quoted_empty_operands_compare_as_empty_strings() {
        let r = eval(
            "set(ZERO \"0\")\nset(EMPTY \"\")\n\
             if(\"${ZERO}\" STREQUAL \"\")\n  list(APPEND RES zero_eq_empty)\nendif()\n\
             if(\"${EMPTY}\" STREQUAL \"0\")\n  list(APPEND RES empty_eq_zero)\nendif()\n\
             if(NOT \"${ZERO}\" STREQUAL \"\")\n  list(APPEND RES nonempty)\nendif()\n\
             if(\"${EMPTY}\" STREQUAL \"\")\n  list(APPEND RES both_empty)\nendif()\n\
             if(\"${EMPTY}\")\n  list(APPEND RES empty_true)\nendif()\n",
        );
        assert_eq!(r, "nonempty;both_empty");
    }

    #[test]
    fn name_we_and_ext_cut_at_the_first_dot() {
        let r = eval(
            "get_filename_component(NW \"a/foo.tar.gz\" NAME_WE)\nget_filename_component(EX \"a/foo.tar.gz\" EXT)\n\
             get_filename_component(NW2 \"a/foo\" NAME_WE)\nget_filename_component(EX2 \"a/foo\" EXT)\n\
             set(RES \"${NW}|${EX}|${NW2}|${EX2}\")\n",
        );
        assert_eq!(r, "foo|.tar.gz|foo|");
    }

    #[test]
    fn list_get_takes_negative_and_several_indexes() {
        let r = eval("set(L a;b;c)\nlist(GET L -1 LAST)\nlist(GET L 0 -2 TWO)\nlist(GET L 7 NONE)\nset(RES \"${LAST}|${TWO}|${NONE}\")\n");
        assert_eq!(r, "c|a;b|");
    }

    #[test]
    fn a_directory_that_adds_itself_ends() {
        assert_eq!(eval("project(L)\nadd_subdirectory(.)\nset(RES done)\n"), "done");
    }

    // what dil2rdil read before R18 still reads the same: an if it cannot decide takes
    // every branch, the last set winning; one it can decide takes its own
    #[test]
    fn undecided_branches_are_all_taken_decided_ones_only_theirs() {
        assert_eq!(eval("if(ANDROID)\n  set(RES a)\nelse()\n  set(RES b)\nendif()\n"), "b");
        assert_eq!(eval("if(DIL_APP_VARIANT STREQUAL \"pro\")\n  set(RES pro)\nelse()\n  set(RES free)\nendif()\n"), "free");
        assert_eq!(eval("set(X 1)\nif(X)\n  set(RES yes)\nelse()\n  set(RES no)\nendif()\n"), "yes");
    }
}
