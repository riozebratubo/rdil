//! C++ to Rust (D77). The model of the app's C++ ([`Model`]: its functions, templates,
//! structs, enums and globals, and the components' native views), then the translator
//! ([`Xl`]) over one function at a time.
//!
//! The rule that keeps the output compiling: what is emitted is only what dil2rdil knows
//! the Rust of. A statement it cannot translate becomes `rdil::todo_cxx!` with the C++
//! above it in a comment; a function whose signature it cannot translate is left out
//! (commented), and a call to it is then a statement it cannot translate.

pub mod expr;
pub mod items;
pub mod names;
pub mod stmt;
pub mod types;

use crate::ast::{NodeId, Tree, k};
use crate::index::Index;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use types::{CxxTypes, T};

pub type R<X> = Result<X, String>;

/// A component of the app's .dil files, as its generated C++ class shows it.
#[derive(Default, Debug, Clone)]
pub struct Comp {
    /// its generated Rust module (the .dil's stem)
    pub module: String,
    /// C++ method name -> (its result, its parameters)
    pub methods: BTreeMap<String, (T, Vec<T>)>,
}

/// One of the app's functions, as Rust will have it.
#[derive(Debug, Clone)]
pub struct AppFn {
    /// the path a call names (`crate::app::begin`)
    pub path: String,
    pub params: Vec<T>,
    pub ret: T,
    /// the node of its definition
    pub def: Option<NodeId>,
    /// C++ qualified name
    pub qual: String,
    /// a method: of which struct, and its receiver ("&self" / "&mut self" / "" static)
    pub of: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Global {
    /// `crate::app::STATE`
    pub path: String,
    pub ty: T,
    /// a constant: read by path, no borrow
    pub constant: bool,
    /// an accessor's lazy start (`crate::app::book_init`), called before each borrow
    pub init: Option<String>,
}

/// A template over the screen, made once for each component that calls it.
#[derive(Debug, Clone)]
pub struct Inst {
    pub template: String,
    pub comp: String,
    pub name: String,
}

#[derive(Default)]
pub struct Model {
    pub comps: BTreeMap<String, Comp>,
    /// C++ qualified name (and USR) -> the app's function
    pub fns: HashMap<String, AppFn>,
    /// qualified template name -> its node
    pub templates: BTreeMap<String, NodeId>,
    /// (template, component) -> Rust name in the template's module
    pub insts: BTreeMap<(String, String), String>,
    /// USR / qualified name -> global
    pub globals: HashMap<String, Global>,
    /// qualified C++ struct name -> (Rust path, fields: name -> type)
    pub structs: BTreeMap<String, (String, BTreeMap<String, T>)>,
    /// qualified C++ enum -> Rust path
    pub enums: BTreeMap<String, String>,
    /// components whose native views a translated body asked `me()` of
    pub needs_me: BTreeSet<String>,
    /// the app's structs that derive Clone (every field clones)
    pub clone_structs: BTreeSet<String>,
    /// the .dil's own structs (rdilc writes them): Rust path -> C++ field -> (Rust field, type)
    pub ui_structs: BTreeMap<String, BTreeMap<String, (String, T)>>,
    /// functions that only hand out a static of theirs (`T& db() { static T s; return s; }`):
    /// USR / qualified name -> (the thread-local it becomes, the static's node)
    pub accessors: HashMap<String, (Global, NodeId)>,
}

/// What a failure says when an rdil call wants the context and the function has none:
/// such a function is given a `cx` parameter on the next pass.
pub const NO_CX: &str = "an rdil call that wants the context, where there is none";

impl Model {
    /// Gives the function `key` a leading context parameter. False when it has one.
    pub fn give_cx(&mut self, key: &str) -> bool {
        let Some(f) = self.fns.get(key) else { return false };
        if f.params.first() == Some(&T::Cx) {
            return false;
        }
        let (usr_like, qual) = (key.to_string(), f.qual.clone());
        for k in [usr_like, qual] {
            if let Some(f) = self.fns.get_mut(&k)
                && f.params.first() != Some(&T::Cx)
            {
                f.params.insert(0, T::Cx);
            }
        }
        // the same function under its other key
        let q = self.fns.get(key).map(|f| f.qual.clone()).unwrap_or_default();
        for f in self.fns.values_mut() {
            if f.qual == q && f.params.first() != Some(&T::Cx) && f.of.is_none() {
                f.params.insert(0, T::Cx);
            }
        }
        true
    }
}

/// A variable in scope.
#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub ty: T,
}

/// One translated function body's state.
pub struct Xl<'a> {
    pub tree: &'a Tree,
    pub index: &'a Index,
    pub types: &'a CxxTypes<'a>,
    pub model: &'a Model,
    /// USR -> variable
    scopes: Vec<HashMap<String, Var>>,
    /// how the context is reached here ("self.cx()", "cx", "screen.cx()"); none: no context
    cx: Vec<String>,
    /// the component the template being made is for (Screen = this)
    pub screen: Option<String>,
    /// globals the full expression being translated reads
    globals_used: Vec<(String, Global)>,
    /// components asked for `me()`
    pub asked_me: BTreeSet<String>,
    /// a native handler: its parameters are `p_<name>`
    pub handler: bool,
    /// the struct whose method this is (implicit `this` members)
    pub this_struct: Option<String>,
    /// instantiations met while translating: (template, component)
    pub wants_inst: BTreeSet<(String, String)>,
    pub indent: usize,
    /// a function's static locals (USR -> its thread-local)
    pub local_globals: HashMap<String, Global>,
    /// local references to an accessor's static (`T& m = db();`): USR -> (its name, global)
    pub aliases: HashMap<String, (String, Global)>,
    /// what each failed statement was, for the report
    pub fails: Vec<String>,
    /// source files' lines, for the C++ in comments
    sources: &'a SourceCache,
    tmp: usize,
}

/// Source files read once (the C++ kept in comments).
#[derive(Default)]
pub struct SourceCache {
    files: std::cell::RefCell<HashMap<String, std::rc::Rc<Vec<String>>>>,
}

impl SourceCache {
    pub fn lines(&self, file: &str, from: u32, to: u32) -> Vec<String> {
        let mut m = self.files.borrow_mut();
        let all = m.entry(file.to_string()).or_insert_with(|| std::rc::Rc::new(std::fs::read_to_string(file).unwrap_or_default().lines().map(str::to_string).collect())).clone();
        let (a, b) = (from.max(1) as usize, to.max(from) as usize);
        all.iter().skip(a - 1).take(b + 1 - a).cloned().collect()
    }
}

impl<'a> Xl<'a> {
    pub fn new(tree: &'a Tree, index: &'a Index, types: &'a CxxTypes<'a>, model: &'a Model, sources: &'a SourceCache) -> Xl<'a> {
        Xl {
            tree,
            index,
            types,
            model,
            scopes: vec![HashMap::new()],
            cx: Vec::new(),
            screen: None,
            globals_used: Vec::new(),
            asked_me: BTreeSet::new(),
            handler: false,
            this_struct: None,
            wants_inst: BTreeSet::new(),
            indent: 1,
            local_globals: HashMap::new(),
            aliases: HashMap::new(),
            fails: Vec::new(),
            sources,
            tmp: 0,
        }
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn declare(&mut self, usr: &str, name: &str, ty: T) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(usr.to_string(), Var { name: name.to_string(), ty });
        }
    }

    pub fn var(&self, usr: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(usr))
    }

    pub fn push_cx(&mut self, cx: &str) {
        self.cx.push(cx.to_string());
    }

    pub fn pop_cx(&mut self) {
        self.cx.pop();
    }

    pub fn cx(&self) -> Option<&str> {
        self.cx.last().map(String::as_str).filter(|c| *c != "\u{0}")
    }

    pub fn fresh(&mut self, base: &str) -> String {
        self.tmp += 1;
        format!("dil_{base}{}", self.tmp)
    }

    pub fn pad(&self) -> String {
        "    ".repeat(self.indent)
    }

    /// The C++ of a node, as written, for a comment.
    pub fn cxx_text(&self, id: NodeId) -> Vec<String> {
        let n = self.tree.n(id);
        let file = if n.pfile.is_empty() { &n.file } else { &n.pfile };
        let end = if n.pend >= n.pline { n.pend } else { n.pline };
        self.sources.lines(file, n.pline, end)
    }

    /// The type a node is (its C++ type, in the model).
    pub fn ty_of(&self, id: NodeId) -> T {
        let n = self.tree.n(id);
        let t = self.types.of(&n.ty, &n.cty);
        self.subst(t, &n.ty)
    }

    /// Screen (a template's parameter) is the component this copy is for.
    pub fn subst(&self, t: T, spelled: &str) -> T {
        if let (T::Unknown(s), Some(c)) = (&t, &self.screen) {
            let s = s.trim().trim_start_matches("const ").trim();
            let sp = spelled.trim().trim_start_matches("const ").trim_end_matches('&').trim();
            let is_screen = |x: &str| x == "Screen" || x == "S" || x == "Screen *" || x.starts_with("type-parameter-0-0");
            if is_screen(s) || is_screen(sp) {
                let m = self.model.comps.get(c).map(|c| c.module.clone()).unwrap_or_default();
                if s.ends_with('*') || sp.ends_with('*') {
                    return T::Me(c.clone(), m);
                }
                return T::View(c.clone(), m);
            }
        }
        if let (T::Ref(inner) | T::RefMut(inner), Some(_)) = (&t, &self.screen)
            && let T::Unknown(_) = **inner
        {
            let s = self.subst((**inner).clone(), spelled);
            if matches!(s, T::View(..)) {
                return s;
            }
        }
        t
    }

    /// Notes that a full expression reads a global.
    pub fn use_global(&mut self, name: &str, g: &Global) {
        if !self.globals_used.iter().any(|(n, _)| n == name) {
            self.globals_used.push((name.to_string(), g.clone()));
        }
    }

    /// Translates `f` as one full expression: what it reads of the app's globals is
    /// borrowed around it (`crate::app::STATE.with_borrow_mut(|state| ..)`).
    pub fn full<X>(&mut self, f: impl FnOnce(&mut Self) -> R<X>, wrap: impl FnOnce(&X) -> String) -> R<(X, String)> {
        let saved = std::mem::take(&mut self.globals_used);
        let r = f(self);
        let used = std::mem::replace(&mut self.globals_used, saved);
        let x = r?;
        let mut text = wrap(&x);
        for (name, g) in used.iter().rev() {
            text = match &g.init {
                Some(init) => format!("{{ {init}(); {}.with_borrow_mut(|{name}| {text}) }}", g.path),
                None => format!("{}.with_borrow_mut(|{name}| {text})", g.path),
            };
        }
        Ok((x, text))
    }

    /// A call to one of the app's accessors (`db()`): the name its static is borrowed
    /// under, and the global.
    pub fn accessor_call(&self, id: NodeId) -> Option<(String, Global)> {
        let b = self.tree.bare(id);
        let n = self.tree.n(b);
        if n.kind != k::CALL || self.tree.real_kids(b).len() > 1 {
            return None;
        }
        let callee = self.tree.real_kids(b).first().map(|&c| self.tree.bare(c));
        let r = callee.and_then(|c| self.tree.n(c).refd.clone()).or_else(|| n.refd.clone())?;
        let (g, _) = self.model.accessors.get(&r.usr).or_else(|| self.model.accessors.get(r.qual.trim_start_matches("::")))?;
        let name = g.path.rsplit("::").next().unwrap_or("g").to_lowercase();
        Some((names::ident(&name), g.clone()))
    }

    pub fn kind(&self, id: NodeId) -> i32 {
        self.tree.n(id).kind
    }

    /// The node's kids that are expressions or statements.
    pub fn parts(&self, id: NodeId) -> Vec<NodeId> {
        self.tree.real_kids(id)
    }

    pub fn is_stmt(&self, id: NodeId) -> bool {
        let kd = self.kind(id);
        (200..300).contains(&kd)
    }

    pub fn is_compound(&self, id: NodeId) -> bool {
        self.kind(id) == k::COMPOUND
    }
}
