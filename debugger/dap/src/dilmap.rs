//! The `.dilmap` files rdilc writes beside each generated module (`--debug-lines`, D75):
//! which .rs lines each .dil line became, and the names rdilc made up, in DIL's terms.
//! DILdbg's dildbg_dilmap.cpp is the counterpart for DIL's (names only: DIL has #line).

use rdil_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A path as a key: absolute, forward slashes, lower case on Windows (a PDB spells the
/// generated file with backslashes, a client the .dil with a lower-case drive).
pub fn key(p: &str) -> String {
    let p = p.replace('\\', "/");
    let p = p.strip_prefix("//?/").unwrap_or(&p).to_string();
    if cfg!(windows) { p.to_lowercase() } else { p }
}

#[derive(Clone, Debug, Default)]
pub struct Local {
    pub rust: String,
    pub name: String,
    pub param: bool,
}

/// A function or a handler: `Kinds::fn_sum` is `sum`, `Kinds::h3` is `MouseArea.onClicked`.
#[derive(Clone, Debug, Default)]
pub struct Body {
    /// "Kinds::h3": the end of the frame's name
    pub rust: String,
    pub name: String,
    pub handler: bool,
    pub line: u32,
    pub locals: Vec<Local>,
    pub component: String,
}

#[derive(Clone, Debug, Default)]
pub struct Prop {
    pub name: String,
    pub rust: String,
    pub ty: String,
    pub line: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Component {
    pub name: String,
    pub line: u32,
    pub props: Vec<Prop>,
    /// element field -> its DIL name (`n_caption` -> `caption`)
    pub elements: Vec<(String, String, u32)>,
    pub bindings: Vec<(String, u32)>,
}

/// One generated module's map.
#[derive(Clone, Debug, Default)]
pub struct DilMap {
    pub file: PathBuf,
    pub source: String,
    pub rs: String,
    pub modified: Option<std::time::SystemTime>,
    /// .rs line -> .dil line
    pub rs_to_dil: BTreeMap<u32, u32>,
    /// .dil line -> its .rs lines, in order
    pub dil_to_rs: BTreeMap<u32, Vec<u32>>,
    pub bodies: Vec<Body>,
    pub components: Vec<Component>,
}

impl DilMap {
    pub fn read(path: &Path) -> Option<DilMap> {
        let text = std::fs::read_to_string(path).ok()?;
        let v = rdil_json::parse(&text).ok()?;
        if v.get("dilmap").to_int(0) != 1 || !v.has("rs") {
            return None;
        }
        let mut m = DilMap {
            file: path.to_path_buf(),
            source: v.get("source").to_str("").to_string(),
            rs: v.get("rs").to_str("").to_string(),
            modified: std::fs::metadata(path).and_then(|m| m.modified()).ok(),
            ..DilMap::default()
        };
        for pair in v.get("lines").elements() {
            let (r, d) = (pair.at(0).to_int(0) as u32, pair.at(1).to_int(0) as u32);
            if r > 0 && d > 0 {
                m.rs_to_dil.insert(r, d);
                m.dil_to_rs.entry(d).or_default().push(r);
            }
        }
        let locals = |b: &Value| -> Vec<Local> {
            b.get("locals").elements().iter().map(|l| Local { rust: l.get("rust").to_str("").into(), name: l.get("name").to_str("").into(), param: l.get("param").to_bool(false) }).collect()
        };
        for c in v.get("components").elements() {
            let cname = c.get("name").to_str("").to_string();
            for (list, handler) in [("functions", false), ("handlers", true)] {
                for b in c.get(list).elements() {
                    let name = b.get("name").to_str("").to_string();
                    m.bodies.push(Body {
                        rust: b.get("rust").to_str("").into(),
                        name: if handler { name } else { format!("{name}()") },
                        handler,
                        line: b.get("line").to_int(0) as u32,
                        locals: locals(b),
                        component: cname.clone(),
                    });
                }
            }
            m.components.push(Component {
                name: cname,
                line: c.get("line").to_int(0) as u32,
                props: c.get("properties").elements().iter().map(|p| Prop { name: p.get("name").to_str("").into(), rust: p.get("rust").to_str("").into(), ty: p.get("type").to_str("").into(), line: p.get("line").to_int(0) as u32 }).collect(),
                elements: c.get("elements").elements().iter().map(|e| (e.get("rust").to_str("").to_string(), e.get("name").to_str("").to_string(), e.get("line").to_int(0) as u32)).collect(),
                bindings: c.get("bindings").elements().iter().map(|b| (b.get("name").to_str("").to_string(), b.get("line").to_int(0) as u32)).collect(),
            });
        }
        Some(m)
    }

    /// The function or handler a frame is in, from its name (`debugger_lines::kinds::Kinds::h3`,
    /// any decoration around it).
    pub fn body_of(&self, frame_name: &str) -> Option<&Body> {
        let bare = bare_function_name(frame_name);
        self.bodies.iter().find(|b| bare == b.rust || bare.ends_with(&format!("::{}", b.rust)))
    }

    /// The .dil line a .rs line is.
    pub fn dil_line(&self, rs_line: u32) -> Option<u32> {
        self.rs_to_dil.get(&rs_line).copied()
    }

    /// Where a breakpoint on .dil line `line` goes: the first .rs line of that statement, or
    /// of the next one within three lines (a blank line or a closing brace was asked).
    pub fn rs_for(&self, line: u32) -> Option<(u32, u32)> {
        self.dil_to_rs.range(line..line + 3).next().and_then(|(d, rs)| rs.first().map(|r| (*d, *r)))
    }

    /// The binding written at a .dil line, if one is.
    pub fn binding_at(&self, line: u32) -> Option<(&str, &str)> {
        self.components.iter().find_map(|c| c.bindings.iter().find(|b| b.1 == line).map(|b| (c.name.as_str(), b.0.as_str())))
    }
}

/// "void __cdecl ui::Kinds::flush(...)" / "static int a::b::Kinds::fn_sum(struct ...)" ->
/// "a::b::Kinds::fn_sum": a frame's name without return type, calling convention and
/// parameters (dildbg's bare_function_name).
pub fn bare_function_name(frame_name: &str) -> String {
    let mut s = frame_name;
    // the parameters, then any generic arguments' tail
    if let Some(p) = s.find('(') {
        s = &s[..p];
    }
    let s = s.trim();
    // the last space-separated word is the name ("static int x::y" -> "x::y")
    let s = s.rsplit(' ').next().unwrap_or(s);
    // "module.dll!name" (Windows' form) and "exe`name" (LLDB's)
    let s = s.rsplit('!').next().unwrap_or(s);
    let s = s.rsplit('`').next().unwrap_or(s);
    s.trim_start_matches('*').to_string()
}

/// Every map rdilc wrote for a program: those under the dirs given, or, from the program's
/// path (`target/<profile>/app.exe`), those of `target/<profile>/build/*/*/out`. Two maps of
/// one .rs path keep the newer.
#[derive(Default)]
pub struct DilMaps {
    pub maps: Vec<DilMap>,
    by_rs: BTreeMap<String, usize>,
    by_dil: BTreeMap<String, Vec<usize>>,
}

impl DilMaps {
    pub fn load(dirs: &[PathBuf]) -> DilMaps {
        let mut files = Vec::new();
        for d in dirs {
            collect(d, &mut files, 0);
        }
        let mut all = DilMaps::default();
        for f in files {
            if let Some(m) = DilMap::read(&f) {
                all.add(m);
            }
        }
        all
    }

    /// The folders a program's maps are in: what `dilmaps` names, else beside its build.
    pub fn dirs_for_program(program: &str) -> Vec<PathBuf> {
        let p = Path::new(program);
        let Some(profile) = p.parent() else { return Vec::new() };
        let build = profile.join("build");
        if build.is_dir() {
            return vec![build];
        }
        // an example: target/<profile>/examples/x.exe
        if let Some(up) = profile.parent()
            && up.join("build").is_dir()
        {
            return vec![up.join("build")];
        }
        Vec::new()
    }

    pub fn add(&mut self, m: DilMap) {
        let rk = key(&m.rs);
        if let Some(&i) = self.by_rs.get(&rk) {
            if self.maps[i].modified >= m.modified {
                return;
            }
            let dk = key(&self.maps[i].source);
            if let Some(v) = self.by_dil.get_mut(&dk) {
                v.retain(|&x| x != i);
            }
            self.maps[i] = m;
            self.by_dil.entry(key(&self.maps[i].source)).or_default().push(i);
            return;
        }
        let i = self.maps.len();
        self.by_rs.insert(rk, i);
        self.by_dil.entry(key(&m.source)).or_default().push(i);
        self.maps.push(m);
    }

    pub fn is_empty(&self) -> bool {
        self.maps.is_empty()
    }

    /// The map of a generated .rs file.
    pub fn for_rs(&self, rs_path: &str) -> Option<&DilMap> {
        self.by_rs.get(&key(rs_path)).map(|&i| &self.maps[i])
    }

    /// The maps of a .dil (one per build that compiled it), newest first.
    pub fn for_dil(&self, dil_path: &str) -> Vec<&DilMap> {
        let mut v: Vec<&DilMap> = self.by_dil.get(&key(dil_path)).map(|v| v.iter().map(|&i| &self.maps[i]).collect()).unwrap_or_default();
        v.sort_by_key(|m| std::cmp::Reverse(m.modified));
        v
    }

    /// A frame's place in DIL terms: the .dil, its line, and the body it is in.
    pub fn place(&self, rs_path: &str, rs_line: u32) -> Option<(&DilMap, u32)> {
        let m = self.for_rs(rs_path)?;
        m.dil_line(rs_line).map(|d| (m, d))
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out, depth + 1);
        } else if p.extension().is_some_and(|x| x == "dilmap") {
            out.push(p);
        }
    }
}
