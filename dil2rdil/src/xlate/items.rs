//! The app's C++ items: the model built from them, and each written as Rust -- a
//! function, a template's copies, a struct with its Default and methods, an enum, a
//! global (thread-local).

use super::names::{ident, snake, snake_plain};
use super::stmt::lit_escape;
use super::types::{CxxTypes, T};
use super::{AppFn, Comp, Global, Model, SourceCache, Xl};
use crate::ast::{NodeId, Tree, k};
use crate::index::Index;
use std::collections::{BTreeMap, BTreeSet};

/// Where the app's C++ is, to tell its declarations from DIL's and the library's.
pub struct AppSrc {
    /// the app folder (forward slashes)
    pub dir: String,
    /// the generated C++'s folder (forward slashes)
    pub gen_dir: String,
    /// the app's .dil files: (path, stem)
    pub dils: Vec<(String, String)>,
}

impl AppSrc {
    pub fn is_app_file(&self, f: &str) -> bool {
        f.starts_with(&format!("{}/", self.dir)) && !f.starts_with(&format!("{}/", self.gen_dir))
    }

    /// One of the app's .dil-generated headers: its stem.
    pub fn gen_stem(&self, f: &str) -> Option<String> {
        let name = f.strip_prefix(&format!("{}/", self.gen_dir))?;
        let stem = name.strip_suffix(".dil.h")?;
        self.dils.iter().any(|(_, s)| s == stem).then(|| stem.to_string())
    }

    pub fn dil_stem(&self, f: &str) -> Option<String> {
        self.dils.iter().find(|(p, _)| p == f).map(|(_, s)| s.clone())
    }
}

/// rdilc's module of a .dil (its stem, non-alphanumerics as `_`).
pub fn module_of(stem: &str) -> String {
    let m: String = stem.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    // (rdilc's: a .dil called req or qry is `req_dil` / `qry_dil`)
    if m == "req" || m == "qry" { format!("{m}_dil") } else { m }
}

/// Every top-level declaration with the namespaces it is in.
pub fn decls(tree: &Tree) -> Vec<(Vec<String>, NodeId)> {
    fn go(t: &Tree, id: NodeId, ns: &mut Vec<String>, out: &mut Vec<(Vec<String>, NodeId)>) {
        let n = t.n(id);
        if n.kind == k::NAMESPACE {
            ns.push(n.name.clone());
            for &c in &n.kids {
                go(t, c, ns, out);
            }
            ns.pop();
        } else if n.kind == k::LINKAGE {
            for &c in &n.kids {
                go(t, c, ns, out);
            }
        } else {
            out.push((ns.clone(), id));
        }
    }
    let mut out = Vec::new();
    for &id in &tree.top {
        go(tree, id, &mut Vec::new(), &mut out);
    }
    out
}

/// The Rust module path of a C++ namespace (`app::detail` -> `app::detail`; the global
/// namespace's items -> `cxx`; an anonymous namespace is its parent's).
pub fn module_path(ns: &[String]) -> String {
    let mut parts: Vec<String> = ns.iter().filter(|s| !s.is_empty()).map(|s| snake_plain(s).trim_start_matches("r#").to_string()).collect();
    // a namespace named as a .dil's module (`pulse` beside pulse.dil) is `pulse_cxx`
    if let Some(first) = parts.first_mut()
        && DIL_MODULES.with_borrow(|m| m.contains(first.as_str()))
    {
        first.push_str("_cxx");
    }
    if parts.is_empty() { "cxx".into() } else { parts.join("::") }
}

thread_local! {
    /// The app's .dil modules (rdilc's), which a C++ namespace must not be named as.
    static DIL_MODULES: std::cell::RefCell<BTreeSet<String>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

/// The .dil modules [`module_path`] keeps clear of.
pub fn set_dil_modules(mut m: BTreeSet<String>) {
    // (rdilc's re-exports of the .req and .qry modules)
    m.insert("req".into());
    m.insert("qry".into());
    DIL_MODULES.with_borrow_mut(|x| *x = m);
}

/// (C++ name, Rust path or module) pairs.
pub type Names = Vec<(String, String)>;

/// The generated types (classes and structs of the app's .dil files) and the app's own
/// types, for [`CxxTypes`].
pub fn type_names(tree: &Tree, src: &AppSrc, ui_ns: &str) -> (Names, Names) {
    let mut ui = Vec::new();
    let mut app = Vec::new();
    for (ns, id) in decls(tree) {
        let n = tree.n(id);
        if !matches!(n.kind, k::CLASS | k::STRUCT | k::ENUM) || n.name.is_empty() {
            continue;
        }
        if let Some(stem) = src.gen_stem(&n.file) {
            if ns.first().map(String::as_str) == Some(ui_ns) && ns.len() == 1 {
                ui.push((n.name.clone(), module_of(&stem)));
            }
        } else if src.is_app_file(&n.file) {
            let m = module_path(&ns);
            let q = if ns.is_empty() { n.name.clone() } else { format!("{}::{}", ns.join("::"), n.name) };
            app.push((q, format!("crate::{m}::{}", n.name)));
        } else if let Some(stem) = src.dil_stem(&n.pfile) {
            // a type a .dil's `native { }` block declares
            let q = if ns.is_empty() { n.name.clone() } else { format!("{}::{}", ns.join("::"), n.name) };
            app.push((q, format!("crate::{}::{}", module_of(&stem), n.name)));
        }
    }
    (ui, app)
}

/// Whether a template is over the screen: its first type parameter is what a parameter
/// is a reference to.
fn screen_template(tree: &Tree, id: NodeId) -> bool {
    let kids = tree.kids(id);
    let tp: Vec<String> = kids.iter().filter(|&&c| tree.n(c).kind == k::TEMPLATE_TYPE_PARM).map(|&c| tree.n(c).name.clone()).collect();
    if tp.len() != 1 {
        return false;
    }
    kids.iter().any(|&c| {
        let n = tree.n(c);
        n.kind == k::PARM && (n.ty.trim_end_matches('&').trim() == tp[0] || n.ty.trim_end_matches('*').trim() == tp[0])
    })
}

pub fn build_model(tree: &Tree, types: &CxxTypes<'_>, src: &AppSrc, ui_ns: &str) -> Model {
    let mut m = Model::default();
    let all = decls(tree);
    // the components' native views, from their generated classes
    for (ns, id) in &all {
        let n = tree.n(*id);
        let Some(stem) = src.gen_stem(&n.file) else { continue };
        if n.kind == k::STRUCT && ns.len() == 1 && ns[0] == ui_ns && n.is_def {
            // a struct the .dil declares: rdilc's fields are snake_case
            let path = format!("crate::{}::{}", module_of(&stem), n.name);
            let mut fields = BTreeMap::new();
            for &f in tree.kids(*id) {
                let fnode = tree.n(f);
                if fnode.kind == k::FIELD {
                    fields.insert(fnode.name.clone(), (snake(&fnode.name).trim_start_matches("r#").to_string(), types.of(&fnode.ty, &fnode.cty)));
                }
            }
            m.ui_structs.insert(path, fields);
            continue;
        }
        if n.kind != k::CLASS || ns.len() != 1 || ns[0] != ui_ns {
            continue;
        }
        let mut c = Comp { module: module_of(&stem), ..Comp::default() };
        for &mid in tree.kids(*id) {
            let mn = tree.n(mid);
            if mn.kind != k::METHOD {
                continue;
            }
            let ret = types.of(&mn.ret, &mn.ret_c);
            let ps: Vec<T> = tree.kids(mid).iter().filter(|&&p| tree.n(p).kind == k::PARM).map(|&p| types.of(&tree.n(p).ty, &tree.n(p).cty)).collect();
            c.methods.entry(mn.name.clone()).or_insert((ret, ps));
        }
        m.comps.insert(n.name.clone(), c);
    }
    for (ns, id) in &all {
        let n = tree.n(*id);
        let in_dil = src.dil_stem(&n.pfile);
        if !src.is_app_file(&n.file) && in_dil.is_none() {
            continue;
        }
        let module = match &in_dil {
            Some(stem) if !src.is_app_file(&n.file) => module_of(stem),
            _ => module_path(ns),
        };
        let qual = if ns.is_empty() { n.name.clone() } else { format!("{}::{}", ns.join("::"), n.name) };
        match n.kind {
            k::FUNCTION => {
                if n.name == "dil_main" {
                    continue;
                }
                if add_accessor(&mut m, tree, types, *id, &module, &n.name, &qual) {
                    continue;
                }
                let f = fn_sig(tree, types, *id, &module, None, None);
                if let Some(f) = f {
                    m.fns.entry(n.usr.clone()).or_insert_with(|| f.clone());
                    m.fns.entry(qual.clone()).or_insert(f);
                }
            }
            k::FUNCTION_TEMPLATE if screen_template(tree, *id) => {
                m.templates.insert(qual.clone(), *id);
            }
            k::VAR => {
                let ty = types.of(&n.ty, &n.cty);
                if !ty.known() {
                    continue;
                }
                let constant = n.ty.starts_with("const ") || n.ty.contains("constexpr");
                // (a constant char array is a string literal: &str)
                let ty = if constant && ty == T::String && n.ty.contains('[') { T::Str } else { ty };
                let upper = if constant { n.name.to_uppercase() } else { snake_plain(&n.name).trim_start_matches("r#").to_uppercase() };
                let g = Global { path: format!("crate::{module}::{upper}"), ty, constant, init: None };
                m.globals.entry(n.usr.clone()).or_insert_with(|| g.clone());
                m.globals.entry(qual.clone()).or_insert(g);
            }
            k::STRUCT | k::CLASS if !n.name.is_empty() => {
                let path = format!("crate::{module}::{}", n.name);
                let mut fields = BTreeMap::new();
                for &f in tree.kids(*id) {
                    let fnode = tree.n(f);
                    if fnode.kind == k::FIELD {
                        fields.insert(fnode.name.clone(), types.of(&fnode.ty, &fnode.cty));
                    }
                }
                // methods: their signatures (bodies are written with the struct), when the
                // struct itself is written
                let written = n.is_def && fields.values().all(|t| t.known() && !matches!(t, T::Ref(_) | T::RefMut(_)));
                for &mid in tree.kids(*id).iter().filter(|_| written) {
                    if tree.n(mid).kind == k::METHOD
                        && let Some(f) = fn_sig(tree, types, mid, &module, Some(&path), None)
                    {
                        m.fns.entry(tree.n(mid).usr.clone()).or_insert_with(|| f.clone());
                        m.fns.entry(format!("{qual}::{}", tree.n(mid).name)).or_insert(f);
                    }
                }
                if n.is_def && fields.values().all(|t| t.known() && !matches!(t, T::Ref(_) | T::RefMut(_))) {
                    m.structs.insert(qual.clone(), (path, fields));
                }
            }
            k::ENUM if !n.name.is_empty() => {
                m.enums.insert(qual.clone(), format!("crate::{module}::{}", n.name));
            }
            k::METHOD if n.is_static && add_accessor(&mut m, tree, types, *id, &module, &n.qual.trim_start_matches("::").rsplitn(3, "::").take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("_"), &n.qual.trim_start_matches("::").to_string()) => {}
            k::METHOD => {
                // a method defined outside its class (`void State::reset() { }`)
                if let Some((path, _)) = n.qual.rsplit_once("::").and_then(|(cls, _)| m.structs.get(cls.trim_start_matches("::")).cloned())
                    && let Some(f) = fn_sig(tree, types, *id, &module, Some(&path), None)
                {
                    m.fns.entry(n.usr.clone()).or_insert(f);
                }
            }
            _ => {}
        }
    }
    // the structs that can derive Clone: every field's type clones (a struct of the app's
    // counted once the others are known)
    for _ in 0..4 {
        let known: Vec<(String, bool)> = m
            .structs
            .values()
            .map(|(p, fields)| {
                let ok = fields.values().all(|t| match t {
                    T::Named(q) if q.starts_with("crate::") => m.clone_structs.contains(q) || m.enums.values().any(|e| e == q),
                    T::Named(q) => types.index.has_trait(q, "Clone"),
                    T::Vec(x) | T::Opt(x) | T::Boxed(x) => match &**x {
                        T::Named(q) if q.starts_with("crate::") => m.clone_structs.contains(q) || m.enums.values().any(|e| e == q),
                        T::Named(q) => types.index.has_trait(q, "Clone"),
                        x => x.known(),
                    },
                    t => t.known() && !matches!(t, T::Ref(_) | T::RefMut(_) | T::Fn(..)),
                });
                (p.clone(), ok)
            })
            .collect();
        for (p, ok) in known {
            if ok {
                m.clone_structs.insert(p);
            }
        }
    }
    // the templates' copies: one for each component whose native code (or another copy)
    // calls it
    let mut want: BTreeSet<(String, String)> = BTreeSet::new();
    for node in &tree.nodes {
        if let Some(r) = &node.refd
            && !r.template.is_empty()
            && m.templates.contains_key(r.template.trim_start_matches("::"))
            && let Some(c) = first_ui_type(&r.cty, ui_ns)
        {
            want.insert((r.template.trim_start_matches("::").to_string(), c));
        }
    }
    // a template calls another with its screen: the other is made for the same component
    loop {
        let mut more = Vec::new();
        for (t, c) in &want {
            let Some(&tid) = m.templates.get(t) else { continue };
            tree.walk(tid, &mut |x| {
                let xn = tree.n(x);
                let name = match &xn.refd {
                    Some(r) if r.kind == k::FUNCTION_TEMPLATE || r.kind == k::OVERLOADED_REF => r.name.clone(),
                    None if xn.kind == k::OVERLOADED_REF || xn.kind == k::DECL_REF => xn.name.clone(),
                    _ => return,
                };
                for q in m.templates.keys() {
                    if q.rsplit("::").next() == Some(name.as_str()) {
                        more.push((q.clone(), c.clone()));
                    }
                }
            });
        }
        let before = want.len();
        want.extend(more);
        if want.len() == before {
            break;
        }
    }
    let comps_of = |t: &str| want.iter().filter(|(x, _)| x == t).count();
    for (t, c) in &want {
        let base = t.rsplit("::").next().unwrap_or(t);
        let name = if comps_of(t) > 1 { format!("{}_{}", snake_plain(base).trim_start_matches("r#"), snake_plain(c).trim_start_matches("r#")) } else { snake_plain(base).trim_start_matches("r#").to_string() };
        m.insts.insert((t.clone(), c.clone()), name.clone());
        let tid = m.templates[t];
        let module = t.rsplit_once("::").map(|x| module_path(&x.0.split("::").map(str::to_string).collect::<Vec<_>>())).unwrap_or_else(|| "cxx".into());
        if let Some(mut f) = fn_sig(tree, types, tid, &module, None, Some((c, m.comps.get(c).map(|x| x.module.clone()).unwrap_or_default()))) {
            f.path = format!("crate::{module}::{name}");
            m.fns.insert(format!("{t}<{c}>"), f);
        }
    }
    m
}

/// An accessor (a function with no parameters handing out a static of its own) put in
/// the model: true when `id` is one.
fn add_accessor(m: &mut Model, tree: &Tree, types: &CxxTypes<'_>, id: NodeId, module: &str, name: &str, qual: &str) -> bool {
    let Some((ty, var, lazy)) = accessor_static(tree, types, id) else { return false };
    let base = snake_plain(name).trim_start_matches("r#").to_string();
    let upper = base.to_uppercase();
    let init = lazy.then(|| format!("crate::{module}::{base}_init"));
    let g = Global { path: format!("crate::{module}::{upper}"), ty, constant: false, init };
    let usr = tree.n(id).usr.clone();
    m.accessors.entry(usr).or_insert_with(|| (g.clone(), var));
    m.accessors.entry(qual.to_string()).or_insert((g, var));
    true
}

/// `T& f() { [..] static T s; [..] return s; }` (no parameters): the static's type, its
/// node, and whether other statements run before it is handed out (a lazy start). The
/// static's initial value may not read the function's locals.
pub fn accessor_static(tree: &Tree, types: &CxxTypes<'_>, id: NodeId) -> Option<(T, NodeId, bool)> {
    let n = tree.n(id);
    if !n.is_def || !n.ret.trim_end().ends_with('&') || tree.kids(id).iter().any(|&c| tree.n(c).kind == k::PARM) {
        return None;
    }
    let body = tree.kids(id).iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND)?;
    let stmts = tree.kids(body);
    let last = *stmts.last()?;
    if tree.n(last).kind != k::RETURN {
        return None;
    }
    let r = tree.real_kids(last).first().map(|&e| tree.bare(e))?;
    let rusr = tree.n(r).refd.as_ref().map(|x| x.usr.clone())?;
    // the returned static, declared alone in its statement
    let mut found = None;
    for &st in &stmts[..stmts.len() - 1] {
        if tree.n(st).kind != k::DECL_STMT {
            continue;
        }
        let vars: Vec<NodeId> = tree.kids(st).iter().copied().filter(|&v| tree.n(v).kind == k::VAR).collect();
        if vars.iter().any(|&v| tree.n(v).usr == rusr) {
            if vars.len() != 1 || tree.n(vars[0]).storage != 3 {
                return None;
            }
            found = Some(vars[0]);
        }
    }
    let var = found?;
    // its initial value reads nothing of the function's
    let mut reads_local = false;
    if let Some(i) = tree.init_of(var) {
        tree.walk(i, &mut |x| {
            if let Some(r) = &tree.n(x).refd
                && matches!(r.kind, k::VAR | k::PARM)
                && r.qual.starts_with(&format!("{}::", n.qual.trim_start_matches("::")))
            {
                reads_local = true;
            }
        });
    }
    if reads_local {
        return None;
    }
    let vn = tree.n(var);
    let ty = types.of(&vn.ty, &vn.cty);
    (ty.known() && !matches!(ty, T::ModelRows(_) | T::Ref(_) | T::RefMut(_))).then_some((ty, var, stmts.len() > 2))
}

/// The first `ui::X` a spelled type names.
fn first_ui_type(cty: &str, ui_ns: &str) -> Option<String> {
    let pre = format!("{ui_ns}::");
    let at = cty.find(&pre)?;
    let name: String = cty[at + pre.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

/// A function's signature in Rust; None when a type has no Rust here.
fn fn_sig(tree: &Tree, types: &CxxTypes<'_>, id: NodeId, module: &str, of: Option<&str>, screen: Option<(&String, String)>) -> Option<AppFn> {
    let n = tree.n(id);
    let sub = |t: T, spelled: &str| -> T {
        let Some((c, m)) = &screen else { return t };
        let s = spelled.trim().trim_start_matches("const ").trim();
        let base = s.trim_end_matches('&').trim_end_matches('*').trim();
        if !base.is_empty() && !matches!(t, T::Unknown(_)) && !matches!(&t, T::Ref(x) | T::RefMut(x) if matches!(**x, T::Unknown(_))) {
            return t;
        }
        let tp: Vec<String> = tree.kids(id).iter().filter(|&&x| tree.n(x).kind == k::TEMPLATE_TYPE_PARM).map(|&x| tree.n(x).name.clone()).collect();
        if tp.iter().any(|p| p == base) {
            if s.ends_with('*') {
                return T::Me((*c).clone(), m.clone());
            }
            return T::View((*c).clone(), m.clone());
        }
        t
    };
    let mut params = Vec::new();
    for &p in tree.kids(id) {
        let pn = tree.n(p);
        if pn.kind != k::PARM {
            continue;
        }
        let t = sub(types.of(&pn.ty, &pn.cty), &pn.ty);
        if !t.known() {
            return None;
        }
        params.push(t);
    }
    let ret = types.of(&n.ret, &n.ret_c);
    // (a string given back is owned: a `const char*` or a `const std::string&` alike)
    let ret = match ret {
        T::Ref(x) if *x == T::String => T::String,
        T::Str => T::String,
        r => r,
    };
    if !ret.known() || matches!(ret, T::Ref(_) | T::RefMut(_)) {
        return None;
    }
    let name = snake_plain(&n.name).trim_start_matches("r#").to_string();
    let recv = if n.kind == k::METHOD && !n.is_static { if n.is_const { "&self" } else { "&mut self" } } else { "" };
    Some(AppFn {
        path: match of {
            Some(p) => format!("{p}::{}", ident(&name)),
            None => format!("crate::{module}::{}", ident(&name)),
        },
        params,
        ret,
        def: n.is_def.then_some(id),
        qual: n.qual.trim_start_matches("::").to_string(),
        of: of.map(|p| (p.to_string(), recv.to_string())),
    })
}

/// What one module's Rust is made of, and what was left out.
#[derive(Default)]
pub struct Written {
    pub text: String,
    /// (item, why) for the report
    pub left_out: Vec<(String, String)>,
    /// (function, statement failures)
    pub partial: Vec<(String, Vec<String>)>,
    pub done: Vec<String>,
    pub asked_me: BTreeSet<String>,
    /// functions (model keys) whose body wants a context they have not
    pub needs_cx: BTreeSet<String>,
}

pub struct Items<'a> {
    pub tree: &'a Tree,
    pub index: &'a Index,
    pub types: &'a CxxTypes<'a>,
    pub model: &'a Model,
    pub sources: &'a SourceCache,
    pub src: &'a AppSrc,
}

impl Items<'_> {
    fn xl(&self) -> Xl<'_> {
        Xl::new(self.tree, self.index, self.types, self.model, self.sources)
    }

    /// The C++ of a node as `// ` lines.
    fn commented(&self, id: NodeId, pad: &str) -> String {
        let x = self.xl();
        x.cxx_text(id).iter().map(|l| format!("{pad}// {}\n", l.trim_end())).collect()
    }

    /// Every item of the app's C++ that goes in `module` (`app`, `cxx`, or a .dil's
    /// module for what its `native { }` block declares).
    pub fn module(&self, module: &str, from_dil: Option<&str>) -> Written {
        let mut w = Written::default();
        let mut seen_fn: BTreeSet<String> = BTreeSet::new();
        for (ns, id) in decls(self.tree) {
            let n = self.tree.n(id);
            let ours = match from_dil {
                Some(dil) => n.pfile == dil && !self.src.is_app_file(&n.file) && self.src.gen_stem(&n.file).is_none() && module_path(&ns) == "cxx" || n.pfile == dil && !ns.iter().any(|s| s == "ui"),
                None => self.src.is_app_file(&n.file) && module_path(&ns) == module,
            };
            if !ours {
                continue;
            }
            // dilc's own helpers (`dil_dialog_kind`, `dil_dialog_order`) carry the .dil's
            // #line of the element they serve, but are no native block's: rdilc makes its own
            if from_dil.is_some() && n.name.starts_with("dil_") {
                continue;
            }
            match n.kind {
                k::FUNCTION if n.is_def && n.name != "dil_main" => {
                    if !seen_fn.insert(n.usr.clone()) {
                        continue;
                    }
                    self.function(id, &mut w, None);
                }
                k::FUNCTION_TEMPLATE if n.is_def => {
                    let q = n.qual.trim_start_matches("::").to_string();
                    let insts: Vec<(String, String)> = self.model.insts.iter().filter(|((t, _), _)| *t == q).map(|((_, c), name)| (c.clone(), name.clone())).collect();
                    if insts.is_empty() {
                        w.left_out.push((q.clone(), "a template no component calls (or not over the screen)".into()));
                        w.text.push_str(&format!("\n// dil2rdil: `{q}` is a template no screen calls; not translated.\n"));
                        w.text.push_str(&self.commented(id, ""));
                    }
                    for (c, _) in insts {
                        self.function(id, &mut w, Some(&c));
                    }
                }
                k::VAR => self.global(id, &mut w),
                k::STRUCT | k::CLASS if n.is_def && !n.name.is_empty() => self.structure(id, &ns, &mut w),
                k::ENUM if !n.name.is_empty() => self.enumeration(id, &mut w),
                k::METHOD if n.is_def && self.model.accessors.contains_key(&n.usr) => self.function(id, &mut w, None),
                k::METHOD if n.is_def => {
                    // defined out of its class (`void Store::add() { }`): an impl block of its own
                    let path = self.model.fns.get(&n.usr).and_then(|f| f.of.as_ref().map(|(p, _)| p.clone()));
                    match path {
                        Some(path) => {
                            let mut inner = Written::default();
                            self.method(id, &path, &mut inner);
                            w.text.push_str(&format!("\n/// C++: `{}`, defined outside its class (dil2rdil)\nimpl {path} {{{}}}\n", n.qual.trim_start_matches("::"), inner.text.replace("\npub fn ", "\n    pub fn ").replace("\n#[allow", "\n    #[allow").replace("\n/// ", "\n    /// ")));
                            w.done.extend(inner.done);
                            w.partial.extend(inner.partial);
                            w.left_out.extend(inner.left_out);
                        }
                        None => {
                            w.left_out.push((n.qual.clone(), "a method defined outside its class".into()));
                            w.text.push_str(&format!("\n// dil2rdil: `{}` is defined outside its class; not translated.\n", n.qual));
                            w.text.push_str(&self.commented(id, ""));
                        }
                    }
                }
                k::USING_DIRECTIVE | k::USING_DECL | k::TYPE_ALIAS | k::TYPEDEF | k::UNEXPOSED_ATTR => {}
                k::FUNCTION | k::STRUCT | k::CLASS => {} // declarations only
                _ => {}
            }
        }
        w
    }

    /// A function (or a template's copy for `screen`).
    pub fn function(&self, id: NodeId, w: &mut Written, screen: Option<&str>) {
        let n = self.tree.n(id).clone();
        let key = match screen {
            Some(c) => format!("{}<{c}>", n.qual.trim_start_matches("::")),
            None => n.usr.clone(),
        };
        if screen.is_none()
            && let Some((g, var)) = self.model.accessors.get(&n.usr).cloned()
        {
            // `T& db() { static T s; return s; }`: the static is a thread-local, and each
            // call borrows it for one expression (as a global is)
            let name = g.path.rsplit("::").next().unwrap_or("G").to_string();
            let mut x = self.xl();
            x.push_cx_none();
            let value = match self.tree.init_of(var) {
                Some(i) => match x.wanted(i, &g.ty) {
                    Ok(v) => v,
                    Err(e) => {
                        let place = format!("{}:{}", n.file.rsplit('/').next().unwrap_or(""), n.line);
                        w.partial.push((n.qual.clone(), vec![format!("{place}: its static's initial value: {}", super::stmt::short(&e))]));
                        format!("rdil::todo_cxx!(\"{place}: {}\")", lit_escape(&e))
                    }
                },
                None => g.ty.default_value(),
            };
            let fname = g.path.rsplit("::").next().unwrap_or("g").to_lowercase();
            let fname = ident(&fname);
            if let Some(init) = &g.init {
                // the statements before the static is handed out, run before each borrow
                let body = self.tree.kids(id).iter().copied().find(|&c| self.tree.n(c).kind == k::COMPOUND).unwrap_or(id);
                let stmts = self.tree.kids(body).to_vec();
                let var_usr = self.tree.n(var).usr.clone();
                let mut x = self.xl();
                x.push_cx_none();
                x.aliases.insert(var_usr.clone(), (fname.clone(), Global { init: None, ..g.clone() }));
                x.indent = 1;
                x.push_scope();
                let mut b = String::new();
                for &st in &stmts[..stmts.len().saturating_sub(1)] {
                    let declares_it = self.tree.n(st).kind == k::DECL_STMT && self.tree.kids(st).iter().any(|&v| self.tree.n(v).usr == var_usr);
                    if !declares_it {
                        x.stmt(st, &T::Unit, &mut b);
                    }
                }
                x.pop_scope();
                if !x.fails.is_empty() {
                    w.partial.push((format!("{} (its start)", n.qual), x.fails.clone()));
                }
                let iname = init.rsplit("::").next().unwrap_or("init");
                w.text.push_str(&format!("\n/// C++: the start of `{}` (dil2rdil): run before each borrow of {}\n#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]\npub fn {iname}() {{\n{b}}}\n", n.qual.trim_start_matches("::"), name));
            }
            w.text.push_str(&format!(
                "\n// C++: `{}`, which hands out a static of its own (dil2rdil): a thread-local, borrowed\n// for one expression at a time: `{}.with_borrow_mut(|{fname}| ..)`.\nthread_local! {{\n    pub static {name}: std::cell::RefCell<{}> = std::cell::RefCell::new({value});\n}}\n",
                n.qual.trim_start_matches("::"),
                g.path,
                g.ty.rust()
            ));
            w.done.push(n.qual.clone());
            return;
        }
        let Some(f) = self.model.fns.get(&key).or_else(|| self.model.fns.get(n.qual.trim_start_matches("::"))).cloned() else {
            w.left_out.push((n.qual.clone(), "its signature has a type dil2rdil has no Rust for".into()));
            w.text.push_str(&format!("\n// dil2rdil: `{}` not translated: its signature has a type with no Rust here.\n", n.qual));
            w.text.push_str(&self.commented(id, ""));
            return;
        };
        let mut x = self.xl();
        x.screen = screen.map(str::to_string);
        let name = f.path.rsplit("::").next().unwrap_or("f").to_string();
        let mut ps = Vec::new();
        let mut view: Option<String> = None;
        let parms: Vec<NodeId> = self.tree.kids(id).iter().copied().filter(|&p| self.tree.n(p).kind == k::PARM).collect();
        let mut fparams: &[T] = &f.params;
        if fparams.first() == Some(&T::Cx) {
            ps.push("cx: &mut rdil_ui::Cx".to_string());
            view = Some(String::new());
            fparams = &fparams[1..];
        }
        for (i, (&p, t)) in parms.iter().zip(fparams).enumerate() {
            let pn = self.tree.n(p);
            let pname = if pn.name.is_empty() { format!("_a{i}") } else { ident(&pn.name) };
            if matches!(t, T::View(..)) && view.is_none() {
                view = Some(pname.clone());
            }
            let decl_t = match t {
                T::Ref(x) if **x == T::String => T::Str,
                t => t.clone(),
            };
            // (C++ may change what it was given by value)
            let m = if matches!(decl_t, T::Ref(_) | T::RefMut(_) | T::View(..) | T::Cx) { "" } else { "mut " };
            ps.push(format!("{m}{pname}: {}", decl_t.rust()));
            x.declare(&x.decl_usr(p), &pname, decl_t);
        }
        match &view {
            Some(v) if v.is_empty() => x.push_cx("cx"),
            Some(v) => x.push_cx(&format!("{v}.cx()")),
            None => x.push_cx_none(),
        }
        let ret = if f.ret == T::Unit { String::new() } else { format!(" -> {}", f.ret.rust()) };
        let body = self.tree.kids(id).iter().copied().find(|&c| self.tree.n(c).kind == k::COMPOUND);
        let Some(body) = body else { return };
        x.indent = 1;
        let b = x.block_body(body, &f.ret);
        let what = format!("{}{}", n.qual.trim_start_matches("::"), screen.map(|c| format!(" for {c}")).unwrap_or_default());
        if x.fails.iter().any(|f| f.ends_with(super::NO_CX)) {
            w.needs_cx.insert(key.clone());
        }
        if x.fails.is_empty() {
            w.done.push(what);
        } else {
            w.partial.push((what, x.fails.clone()));
        }
        w.asked_me.extend(x.asked_me.iter().cloned());
        let doc = format!("/// C++: `{}`{} (dil2rdil)\n", n.qual.trim_start_matches("::"), screen.map(|c| format!(", for {c}")).unwrap_or_default());
        w.text.push_str(&format!("\n{doc}#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]\npub fn {name}({}){ret} {{\n{b}}}\n", ps.join(", ")));
    }

    fn global(&self, id: NodeId, w: &mut Written) {
        let n = self.tree.n(id).clone();
        if n.storage == 2 && !n.is_def {
            return; // `extern State state;`
        }
        let Some(g) = self.model.globals.get(&n.usr).cloned() else { return };
        let name = g.path.rsplit("::").next().unwrap_or("G").to_string();
        if let T::ModelRows(row) = &g.ty {
            // a model the app keeps at namespace scope (D78)
            w.text.push_str(&format!("\n// C++: the model `{}` (dil2rdil, D78)\nthread_local! {{\n    pub static {name}: rdil_ui::model::AppModelSlot<{}> = const {{ std::cell::Cell::new(None) }};\n}}\n", n.qual, row.rust()));
            w.done.push(n.qual.clone());
            return;
        }
        if !g.ty.known() {
            w.left_out.push((n.qual.clone(), format!("a global of the C++ type {}", n.cty)));
            w.text.push_str(&format!("\n// dil2rdil: the global `{}` not translated (its type).\n", n.qual));
            w.text.push_str(&self.commented(id, ""));
            return;
        }
        let mut x = self.xl();
        x.push_cx_none();
        let init = self.tree.init_of(id);
        let ty = match &g.ty {
            T::Str => T::Str,
            t => t.clone(),
        };
        let value = match init {
            Some(i) => match x.wanted(i, &ty) {
                Ok(v) => v,
                Err(e) if g.constant => {
                    // (a constant's value is worked out by the compiler: no stub can stand in)
                    w.left_out.push((n.qual.clone(), format!("its value: {}", super::stmt::short(&e))));
                    w.text.push_str(&format!("\n// dil2rdil: the constant `{}` not translated: {}\n", n.qual, super::stmt::short(&e)));
                    w.text.push_str(&self.commented(id, ""));
                    return;
                }
                Err(e) => {
                    // (a thread-local starts when first used: the stub panics then, in debug)
                    let place = format!("{}:{}", n.file.rsplit('/').next().unwrap_or(""), n.line);
                    w.partial.push((n.qual.clone(), vec![format!("{place}: its initial value: {}", super::stmt::short(&e))]));
                    w.text.push_str(&self.commented(id, ""));
                    format!("rdil::todo_cxx!(\"{place}: {}\")", lit_escape(&e))
                }
            },
            None => ty.default_value(),
        };
        if g.constant {
            let t = if ty == T::Str { "&str".to_string() } else { ty.rust() };
            w.text.push_str(&format!("\n/// C++: `{}` (dil2rdil)\npub const {name}: {t} = {value};\n", n.qual));
        } else {
            w.text.push_str(&format!(
                "\n// C++: the global `{}` (dil2rdil). Borrowed for one expression at a time:\n// `{}.with_borrow_mut(|{}| ..)`.\nthread_local! {{\n    pub static {name}: std::cell::RefCell<{}> = std::cell::RefCell::new({value});\n}}\n",
                n.qual,
                g.path,
                ident(&n.name),
                ty.rust()
            ));
        }
        w.done.push(n.qual.clone());
    }

    fn structure(&self, id: NodeId, ns: &[String], w: &mut Written) {
        let n = self.tree.n(id).clone();
        let qual = if ns.is_empty() { n.name.clone() } else { format!("{}::{}", ns.join("::"), n.name) };
        let Some((path, fields)) = self.model.structs.get(&qual).cloned() else { return };
        let mut x = self.xl();
        x.push_cx_none();
        let mut decl = String::new();
        let mut defaults = String::new();
        let mut bad = None;
        for &f in self.tree.kids(id) {
            let fnode = self.tree.n(f);
            if fnode.kind != k::FIELD {
                continue;
            }
            let t = fields.get(&fnode.name).cloned().unwrap_or(T::Unknown(fnode.cty.clone()));
            let t = if t == T::Str { T::String } else { t };
            if !t.known() || matches!(t, T::Ref(_) | T::RefMut(_)) {
                bad = Some(format!("the field `{}` of the C++ type `{}`", fnode.name, fnode.cty));
                break;
            }
            decl.push_str(&format!("    pub {}: {},\n", ident(&fnode.name), t.rust()));
            let init = self.tree.init_of(f);
            let v = match init {
                Some(i) => match x.wanted(i, &t) {
                    Ok(v) => v,
                    Err(e) => {
                        let place = format!("{}:{}", fnode.pfile.rsplit('/').next().unwrap_or(""), fnode.pline);
                        w.partial.push((format!("{qual}::{}", fnode.name), vec![format!("{place}: its initial value: {e}")]));
                        format!("rdil::todo_cxx!(\"{place}: {}\")", lit_escape(&e))
                    }
                },
                None => {
                    if let T::Named(p) = &t
                        && !p.starts_with("crate::")
                        && !self.index.has_trait(p, "Default")
                    {
                        bad = Some(format!("the field `{}`: {p} has no Default in rdil", fnode.name));
                        break;
                    }
                    t.default_value()
                }
            };
            defaults.push_str(&format!("            {}: {v},\n", ident(&fnode.name)));
        }
        if let Some(why) = bad {
            w.left_out.push((qual.clone(), why.clone()));
            w.text.push_str(&format!("\n// dil2rdil: the struct `{qual}` not translated: {}\n", lit_escape(&why)));
            w.text.push_str(&self.commented(id, ""));
            return;
        }
        let name = path.rsplit("::").next().unwrap_or("S").to_string();
        let derive = if self.model.clone_structs.contains(&path) { "#[derive(Clone)]\n" } else { "" };
        w.text.push_str(&format!("\n/// C++: `{qual}` (dil2rdil)\n{derive}pub struct {name} {{\n{decl}}}\n\n#[allow(unreachable_code)]\nimpl Default for {name} {{\n    fn default() -> Self {{\n        {name} {{\n{defaults}        }}\n    }}\n}}\n"));
        w.done.push(qual.clone());
        // its methods
        let methods: Vec<NodeId> = self.tree.kids(id).iter().copied().filter(|&c| self.tree.n(c).kind == k::METHOD && self.tree.n(c).is_def).collect();
        if !methods.is_empty() {
            let mut inner = Written::default();
            for mid in methods {
                self.method(mid, &path, &mut inner);
            }
            w.text.push_str(&format!("\nimpl {name} {{{}}}\n", inner.text.replace("\npub fn ", "\n    pub fn ").replace("\n#[allow", "\n    #[allow").replace("\n/// ", "\n    /// ")));
            w.done.extend(inner.done);
            w.partial.extend(inner.partial);
            w.left_out.extend(inner.left_out);
        }
    }

    fn method(&self, id: NodeId, path: &str, w: &mut Written) {
        let n = self.tree.n(id).clone();
        let Some(f) = self.model.fns.get(&n.usr).cloned() else {
            w.left_out.push((n.qual.clone(), "its signature".into()));
            w.text.push_str(&format!("\n// dil2rdil: `{}` not translated (its signature).\n", n.qual));
            return;
        };
        let mut x = self.xl();
        x.this_struct = Some(path.to_string());
        x.push_cx_none();
        let mut ps = Vec::new();
        if let Some((_, recv)) = &f.of
            && !recv.is_empty()
        {
            ps.push(recv.clone());
        }
        let parms: Vec<NodeId> = self.tree.kids(id).iter().copied().filter(|&p| self.tree.n(p).kind == k::PARM).collect();
        for (i, (&p, t)) in parms.iter().zip(&f.params).enumerate() {
            let pn = self.tree.n(p);
            let pname = if pn.name.is_empty() { format!("_a{i}") } else { ident(&pn.name) };
            ps.push(format!("{pname}: {}", t.rust()));
            x.declare(&x.decl_usr(p), &pname, t.clone());
        }
        let ret = if f.ret == T::Unit { String::new() } else { format!(" -> {}", f.ret.rust()) };
        let Some(body) = self.tree.kids(id).iter().copied().find(|&c| self.tree.n(c).kind == k::COMPOUND) else { return };
        x.indent = 2;
        let b = x.block_body(body, &f.ret);
        if x.fails.is_empty() {
            w.done.push(n.qual.clone());
        } else {
            w.partial.push((n.qual.clone(), x.fails.clone()));
        }
        let name = f.path.rsplit("::").next().unwrap_or("m").to_string();
        w.text.push_str(&format!("\n#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]\npub fn {name}({}){ret} {{\n{b}    }}\n", ps.join(", ")));
    }

    fn enumeration(&self, id: NodeId, w: &mut Written) {
        let n = self.tree.n(id).clone();
        let vs: Vec<String> = self.tree.kids(id).iter().filter(|&&c| self.tree.n(c).kind == k::ENUM_CONST).map(|&c| self.tree.n(c).name.clone()).collect();
        if vs.is_empty() {
            return;
        }
        let mut body = String::new();
        for (i, v) in vs.iter().enumerate() {
            if i == 0 {
                body.push_str("    #[default]\n");
            }
            body.push_str(&format!("    {v},\n"));
        }
        w.text.push_str(&format!("\n/// C++: `{}` (dil2rdil)\n#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]\npub enum {} {{\n{body}}}\n", n.qual.trim_start_matches("::"), n.name));
        w.done.push(n.qual.clone());
    }
}

/// A component's native body (a method of its generated class), translated: (its Rust,
/// the failures).
pub fn native_body(it: &Items<'_>, method: NodeId, comp: &str, ret: &T, handler: bool) -> (String, Vec<String>, BTreeSet<String>) {
    let tree = it.tree;
    let mut x = Xl::new(tree, it.index, it.types, it.model, it.sources);
    x.handler = handler;
    let module = it.model.comps.get(comp).map(|c| c.module.clone()).unwrap_or_default();
    // the method's parameters: the frame context (not reached) and the function's own
    for &p in tree.kids(method) {
        let pn = tree.n(p);
        if pn.kind != k::PARM || pn.name == "c" {
            continue;
        }
        let t = it.types.of(&pn.ty, &pn.cty);
        let t = match t {
            T::Ref(x) if *x == T::String => T::String,
            T::Ref(x) => *x,
            t => t,
        };
        let name = if handler { format!("p_{}", pn.name) } else { snake(&pn.name).trim_start_matches("r#").to_string() };
        let name = if handler { name } else { pn.name.clone() };
        x.declare(&x.decl_usr(p), &name, t);
    }
    let Some(body) = tree.kids(method).iter().copied().find(|&c| tree.n(c).kind == k::COMPOUND) else { return (String::new(), Vec::new(), BTreeSet::new()) };
    // `Fetch& self = *this;` and the elements' locals dilc writes first
    for &s in tree.kids(body) {
        let sn = tree.n(s);
        if sn.kind != k::DECL_STMT {
            continue;
        }
        for &v in tree.kids(s) {
            let vn = tree.n(v);
            if vn.kind == k::VAR && vn.name == "self" {
                x.declare(&vn.usr, "self", T::View(comp.to_string(), module.clone()));
            }
        }
    }
    // (a global's functions are static in rdil: no view, the context is `cx`)
    if tree.n(method).is_static {
        x.push_cx("cx");
    } else {
        x.push_cx("self.cx()");
    }
    x.indent = 2;
    // only the statements written in the .dil (dilc's own come first, at its lines)
    let dil_file = tree.kids(body).iter().map(|&s| tree.n(s).pfile.clone()).find(|f| f.ends_with(".dil")).unwrap_or_default();
    let mut out = String::new();
    x.push_scope();
    for &s in tree.kids(body) {
        if tree.n(s).pfile != dil_file {
            continue;
        }
        x.stmt(s, ret, &mut out);
    }
    x.pop_scope();
    (out, x.fails.clone(), x.asked_me.clone())
}
