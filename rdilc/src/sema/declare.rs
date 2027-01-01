//! "What was probably meant" and "Types declared in the file" (dil_sema.cpp 6304..7307):
//! the candidate lists did_you_mean() picks from, handle types, declare_types() and
//! resolve().
//!
//! The checker's first slice (DECISIONS.md D14, 2026-12-06). dilc's maps of pointers
//! (enums_, structs_, globals_, components_) are maps of ids here, on Sema; a value being
//! resolved is taken out of the File and put back.
//!
//! Not yet here, until check() is ported (slice 2): a global function's reads(...) and a
//! global property's initialiser, which declare_types() checks as expressions; and the
//! candidate lists that read an Env (callable_candidates, value_candidates).

use super::builtins::{BUILTIN_BASE, DM_ITEM_BASE, REGEX_BASE, builtin_structs};
use super::did_you_mean::did_you_mean;
use super::element_tables::{element_kinds, prop_names_of};
use super::elements::kind_of;
use super::env::Env;
use super::run::Sema;
use super::tables::{kQryFailureNames, kReqFailureNames};
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;
use std::collections::{BTreeMap, BTreeSet};

/// The checker's view of the file's declarations (dilc's Sema members of the same names).
#[derive(Default)]
pub struct Declared {
    pub enums: BTreeMap<String, EnumId>,
    /// `enum ClosePolicy { ... }` written inside a component: its values by the
    /// component's name, `Popup.CloseOnEscape`, each a whole-number constant.
    pub scope_consts: BTreeMap<String, BTreeMap<String, i64>>,
    /// the enums of state names
    pub state_enums: BTreeSet<String>,
    /// the file's, and the value types
    pub structs: BTreeMap<String, StructId>,
    pub globals: BTreeMap<String, GlobalId>,
    /// already checked, so instantiable
    pub components: BTreeMap<String, CompId>,
    /// including ones declared later
    pub all_components: BTreeSet<String>,
    /// the one being checked
    pub current_comp: Option<CompId>,
}

/// Whether anything in this file writes a `Request` (or `kind`). Asked before the elements
/// have been looked at, because the enum a Request's `failure` reads as has to be declared
/// with the file's own types.
pub fn holds_request(f: &File, kind: &str) -> bool {
    fn walk(f: &File, e: ElemId, kind: &str) -> bool {
        let el = f.elem(e);
        el.kind == kind || el.children.iter().any(|&ch| walk(f, ch, kind))
    }
    f.components.iter().any(|c| !c.imported && c.root.is_some_and(|r| walk(f, r, kind)))
}

pub fn item_handle(t: &Type) -> bool {
    t.kind == TypeKind::Handle && t.comp.is_none() && t.tmpl.is_none()
}

pub fn handle_type(name: &str, comp: Option<CompId>) -> Type {
    Type { kind: TypeKind::Handle, name: name.into(), comp, ..Type::default() }
}

/// The properties a handle reaches: a component's, or those declared on the element an
/// inline Component makes.
pub fn handle_props<'f>(f: &'f File, t: &Type) -> Option<&'f [PropDecl]> {
    if let Some(c) = t.comp {
        return Some(&f.components[c.idx()].props);
    }
    let blk = f.elem(t.tmpl?);
    blk.children.first().map(|&ch| f.elem(ch).block_props.as_slice())
}

pub fn holds_model(t: &Type) -> bool {
    if matches!(t.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) {
        return true;
    }
    t.kind == TypeKind::List && t.elem.as_ref().is_some_and(|e| holds_model(e))
}

pub fn enum_type(f: &File, id: EnumId) -> Type {
    Type { kind: TypeKind::Enum, name: f.enums[id.idx()].name.clone(), en: Some(id), ..Type::default() }
}

/// The declaration a struct id names: the file's, a regex's, or one of sema's value types.
pub fn struct_decl(f: &File, id: StructId) -> &StructDecl {
    if id.0 >= BUILTIN_BASE {
        return &builtin_structs()[(id.0 - BUILTIN_BASE) as usize];
    }
    if id.0 >= DM_ITEM_BASE {
        return &f.dm_item_structs[(id.0 - DM_ITEM_BASE) as usize];
    }
    if id.0 >= REGEX_BASE {
        return &f.regex_structs[(id.0 - REGEX_BASE) as usize];
    }
    &f.structs[id.idx()]
}

pub fn struct_type(f: &File, id: StructId) -> Type {
    Type { kind: TypeKind::Struct, name: struct_decl(f, id).name.clone(), st: Some(id), ..Type::default() }
}

pub fn find_field<'d>(d: &'d StructDecl, n: &str) -> Option<&'d FieldDecl> {
    d.fields.iter().find(|x| x.name == n)
}

/// The properties this component declares, under the names a .dil writes.
pub fn prop_candidates(c: &Component) -> Vec<String> {
    c.props.iter().map(|p| if p.dotted.is_empty() { p.name.clone() } else { p.dotted.clone() }).collect()
}

/// A global's properties, for `Theme.spacng`.
pub fn global_prop_candidates(g: &GlobalDecl) -> Vec<String> {
    g.props.iter().map(|p| p.name.clone()).collect()
}

pub fn global_func_candidates(g: &GlobalDecl) -> Vec<String> {
    g.funcs.iter().map(|x| x.name.clone()).collect()
}

/// Whether following `from`'s inputs reaches `target`.
fn global_cycle(f: &File, from: GlobalId, prop: i32, target: GlobalId, tprop: i32, path: &mut Vec<(GlobalId, i32)>) -> bool {
    let inputs = &f.globals[from.idx()].inputs;
    if path.len() > 64 || prop as usize >= inputs.len() {
        return false;
    }
    for &inp in &inputs[prop as usize] {
        path.push(inp);
        if inp.0 == target && inp.1 == tprop {
            return true;
        }
        if global_cycle(f, inp.0, inp.1, target, tprop, path) {
            return true;
        }
        path.pop();
    }
    false
}

impl Sema<'_> {
    // ---- what was probably meant ----
    // Each of these gathers the names that would have been right where one was not found,
    // for did_you_mean() to pick the nearest from. They are only built when something has
    // already gone wrong, so their cost is a compile error's, not a compile's.

    /// Every element kind, plus every component this file can hold.
    pub fn element_candidates(&self) -> Vec<String> {
        // Not the kinds dilc makes for itself (a layer's MultiEffect, a fillGradient's) nor
        // TestCase, which is a base, not an element.
        const INTERNAL: &[&str] = &["LayerMultiEffect", "ShapeLinearGradient", "ShapeRadialGradient", "ShapeConicalGradient", "TestCase"];
        let mut out: Vec<String> = element_kinds().iter().filter(|k| !INTERNAL.contains(&k.name)).map(|k| k.name.to_string()).collect();
        out.extend(["Rotation", "Scale", "Translate", "Matrix4x4"].map(String::from));
        out.extend(self.decl.all_components.iter().cloned());
        out.extend(self.opt.control_names.iter().cloned());
        out
    }

    /// Every name that can stand where a type was written: the value types, the file's
    /// enums and structs, and a component, which is a handle's type.
    pub fn type_candidates(&self) -> Vec<String> {
        let mut out: Vec<String> = ["int", "real", "string", "bool", "color", "font", "image", "list", "var", "point", "size", "rect", "date", "model", "table", "tree", "Item"]
            .map(String::from)
            .into();
        out.extend(self.decl.enums.keys().cloned());
        out.extend(self.decl.structs.keys().cloned());
        out.extend(self.decl.all_components.iter().cloned());
        out
    }

    /// What could have been written on this element: the properties its kind takes, and --
    /// when it is an instance of a component, or the root of a repeated block -- the ones
    /// declared on it.
    pub fn element_prop_candidates(&self, f: &File, e: ElemId) -> Vec<String> {
        let el = f.elem(e);
        let mut out = prop_names_of(kind_of(f, el));
        if let Some(c) = el.instance_of {
            out.extend(prop_candidates(&f.components[c.idx()]));
        }
        out.extend(el.block_props.iter().map(|p| p.name.clone()));
        // A component and its root element share one namespace, so on the root the
        // component's own properties were just as likely meant.
        if let Some(c) = self.decl.current_comp
            && f.components[c.idx()].root == Some(e)
        {
            out.extend(prop_candidates(&f.components[c.idx()]));
        }
        out
    }

    /// The file's structs.
    pub fn struct_candidates(&self) -> Vec<String> {
        self.decl.structs.keys().cloned().collect()
    }

    /// The functions of the component being checked.
    pub fn fn_candidates(&self, f: &File) -> Vec<String> {
        self.decl.current_comp.map_or_else(Vec::new, |c| f.components[c.idx()].funcs.iter().map(|x| x.name.clone()).collect())
    }

    /// The block dilc made for an inline Component created while running, as code at
    /// `from` sees it -- the innermost first -- or, with `any`, wherever it is.
    pub fn creatable_named(&self, f: &File, n: &str, from: Option<ElemId>, any: bool) -> Option<ElemId> {
        let info = self.current_info.as_ref()?;
        let mut r = from.and_then(|x| f.elem(x).owning_repeat);
        loop {
            if let Some(&b) = info.repeats.iter().find(|&&b| f.elem(b).creatable == n && f.elem(b).owning_repeat == r) {
                return Some(b);
            }
            let Some(rr) = r else { break };
            r = f.elem(rr).owning_repeat;
        }
        if any {
            return info.repeats.iter().copied().find(|&b| f.elem(b).creatable == n);
        }
        None
    }

    pub fn inline_handle(&self, n: &str, blk: ElemId) -> Type {
        Type { kind: TypeKind::Handle, name: n.into(), tmpl: Some(blk), owner: self.decl.current_comp, ..Type::default() }
    }

    /// What a handle type's name names, as code at `from` sees it: Item, a component, or an
    /// inline Component created while running.
    pub fn handle_named(&self, f: &File, n: &str, from: Option<ElemId>) -> Type {
        if n == "Item" {
            return handle_type("Item", None);
        }
        if let Some(hc) = self.handle_component(f, n) {
            return handle_type(&f.components[hc.idx()].name, Some(hc));
        }
        if let Some(blk) = self.creatable_named(f, n, from, true) {
            return self.inline_handle(n, blk);
        }
        Type::default()
    }

    /// The component a handle type names -- one already checked, or the one being
    /// checked -- or None.
    pub fn handle_component(&self, f: &File, n: &str) -> Option<CompId> {
        if let Some(&c) = self.decl.components.get(n) {
            return Some(c);
        }
        self.decl.current_comp.filter(|c| f.components[c.idx()].name == n)
    }

    pub fn find_global(&self, n: &str) -> Option<GlobalId> {
        self.decl.globals.get(n).copied()
    }

    /// The enum dilc declares itself for a Request's or a Query's `failure`, first among
    /// the file's: unless the file (through an import) already has it.
    fn declare_failure_enum(&mut self, f: &mut File, name: &str, names: &[&str], what: &str) {
        let mut have = false;
        for e in &f.enums {
            if e.name == name {
                have = true;
                if !e.builtin {
                    self.d.error(e.loc, format!("'{name}' is DIL's own: it is the enum a {what}'s 'failure' reads as"));
                }
            }
        }
        if !have {
            let d = EnumDecl {
                name: name.into(),
                builtin: true,
                items: names.iter().enumerate().map(|(i, n)| EnumItem { name: (*n).into(), has_value: true, value: i as i64, ..EnumItem::default() }).collect(),
                ..EnumDecl::default()
            };
            f.enums.insert(0, d);
        }
    }

    /// The builtin types, and the names a type is written with: a struct or an enum of one
    /// of these names would replace it.
    fn taken(&mut self, n: &str, loc: Loc) -> bool {
        const PRIMITIVE: &[&str] = &["int", "real", "bool", "string", "color", "list", "var", "map", "model", "table", "tree", "Item", "Window", "regexp", "void", "function", "date"];
        if !PRIMITIVE.contains(&n) && !self.decl.enums.contains_key(n) && !self.decl.structs.contains_key(n) {
            return false;
        }
        self.d.error(loc, format!("'{n}' is already the name of a type"));
        true
    }

    pub fn declare_types(&mut self, f: &mut File) {
        self.decl.enums.clear();
        self.decl.structs.clear();
        self.decl.globals.clear();
        for (i, b) in builtin_structs().iter().enumerate() {
            self.decl.structs.insert(b.name.clone(), StructId(BUILTIN_BASE + i as u32));
        }

        // ReqFailure, when a Request is written: dil::net::req::Failure by another name,
        // so that a screen compares `failure == ReqFailure.Offline` rather than a number,
        // and interpolation prints the word. Declared first, so that a file declaring its
        // own ReqFailure is told the name is taken rather than quietly winning. An imported
        // .dil that holds a Request already declares it.
        if holds_request(f, "Request") {
            self.declare_failure_enum(f, "ReqFailure", kReqFailureNames, "Request");
        }
        // QryFailure, the same for a Query: dil::sql::qry::Failure by another name.
        if holds_request(f, "Query") {
            self.declare_failure_enum(f, "QryFailure", kQryFailureNames, "Query");
        }

        self.decl.state_enums.clear();
        fn walk(f: &File, e: ElemId, out: &mut BTreeSet<String>) {
            let el = f.elem(e);
            if !el.state_enum.is_empty() {
                out.insert(el.state_enum.clone());
            }
            for &ch in &el.children {
                walk(f, ch, out);
            }
        }
        for c in &f.components {
            if let Some(r) = c.root {
                walk(f, r, &mut self.decl.state_enums);
            }
        }

        for ei in 0..f.enums.len() {
            let (name, loc) = (f.enums[ei].name.clone(), f.enums[ei].loc);
            if self.taken(&name, loc) {
                continue;
            }
            self.decl.enums.insert(name.clone(), EnumId(ei as u32));
            if f.enums[ei].items.is_empty() {
                self.d.error(loc, format!("enum '{name}' has no values"));
            }

            // Each value is one more than the one before it, unless written.
            let mut next = 0i64;
            let mut by_value: BTreeMap<i64, String> = BTreeMap::new();
            let mut names = BTreeSet::new();
            for it in &mut f.enums[ei].items {
                if !it.has_value {
                    it.value = next;
                }
                next = it.value.wrapping_add(1);
                if !names.insert(it.name.clone()) {
                    self.d.error(it.loc, format!("'{name}' already has a value named '{}'", it.name));
                } else if it.value < i32::MIN as i64 || it.value > i32::MAX as i64 {
                    self.d.error(it.loc, format!("'{}' does not fit in an int", it.name));
                } else if let Some(other) = by_value.get(&it.value) {
                    self.d.error(it.loc, format!("'{}' has the same value as '{other}'; each value of an enum needs its own", it.name));
                } else {
                    by_value.insert(it.value, it.name.clone());
                }
            }
        }

        for (si, s) in f.structs.iter().enumerate() {
            let (name, loc) = (s.name.clone(), s.loc);
            if !self.taken(&name, loc) {
                self.decl.structs.insert(name, StructId(si as u32));
            }
        }

        for c in &f.components {
            if self.decl.enums.contains_key(&c.name) || self.decl.structs.contains_key(&c.name) {
                self.d.error(c.loc, format!("'{}' is the name of both a component and a type", c.name));
            }
        }

        // One file declaring a component twice: both reached the C++, which then defined
        // the class twice. (Two files with one name: the loader's.)
        {
            let mut first: BTreeMap<String, Loc> = BTreeMap::new();
            for c in &f.components {
                if c.name.is_empty() {
                    continue;
                }
                let key = format!("{}/{}|{}", c.dir, c.header, c.name);
                if let Some(at) = first.get(&key) {
                    self.d.mute(c.imported);
                    self.d.error(c.loc, format!("component '{}' is declared twice (the other is at line {})", c.name, at.line));
                    self.d.mute(false);
                } else {
                    first.insert(key, c.loc);
                }
            }
        }

        self.decl.scope_consts.clear();
        // StandardPaths.StandardLocation, by number.
        {
            const LOCATIONS: &[(&str, i64)] = &[
                ("DesktopLocation", 0),
                ("DocumentsLocation", 1),
                ("FontsLocation", 2),
                ("ApplicationsLocation", 3),
                ("MusicLocation", 4),
                ("MoviesLocation", 5),
                ("PicturesLocation", 6),
                ("TempLocation", 7),
                ("HomeLocation", 8),
                ("AppLocalDataLocation", 9),
                ("CacheLocation", 10),
                ("GenericDataLocation", 11),
                ("RuntimeLocation", 12),
                ("ConfigLocation", 13),
                ("DownloadLocation", 14),
                ("GenericCacheLocation", 15),
                ("GenericConfigLocation", 16),
                ("AppDataLocation", 17),
                ("AppConfigLocation", 18),
                ("PublicShareLocation", 19),
                ("TemplatesLocation", 20),
            ];
            let sp = self.decl.scope_consts.entry("StandardPaths".into()).or_default();
            for &(n, v) in LOCATIONS {
                sp.entry(n.into()).or_insert(v);
            }
        }
        // a component's constants, then a native element's: the same rules
        let consts: Vec<(&String, &Vec<EnumItem>, bool)> =
            f.components.iter().map(|c| (&c.name, &c.consts, c.imported)).chain(f.native_elements.iter().map(|n| (&n.name, &n.consts, n.imported))).collect();
        for (owner, items, imported) in consts {
            for it in items {
                if it.value < i32::MIN as i64 || it.value > i32::MAX as i64 {
                    self.d.error(it.loc, format!("'{}' does not fit in an int", it.name));
                    continue;
                }
                let m = self.decl.scope_consts.entry(owner.clone()).or_default();
                if m.contains_key(&it.name) {
                    if !imported {
                        self.d.error(it.loc, format!("'{owner}' already has a value named '{}'", it.name));
                    }
                } else {
                    m.insert(it.name.clone(), it.value);
                }
            }
        }

        for si in 0..f.structs.len() {
            let mut names = BTreeSet::new();
            for fi in 0..f.structs[si].fields.len() {
                let (fname, floc) = (f.structs[si].fields[fi].name.clone(), f.structs[si].fields[fi].loc);
                if !names.insert(fname.clone()) {
                    self.d.error(floc, format!("'{}' already has a field named '{fname}'", f.structs[si].name));
                }
                let mut t = std::mem::take(&mut f.structs[si].fields[fi].ty);
                self.resolve(f, &mut t, floc);
                if holds_model(&t) {
                    self.d.error(floc, "a struct cannot hold a model; give the component a model<T> property instead");
                }
                f.structs[si].fields[fi].ty = t;
            }
        }

        // A struct holding itself by value would be infinitely large. Inside a list it is
        // fine: a list keeps its elements elsewhere.
        for si in 0..f.structs.len() {
            let mut path = Vec::new();
            self.contains_itself(f, StructId(si as u32), StructId(si as u32), &mut path);
        }

        // Globals: one static instance each, read by name from any component.
        for gi in 0..f.globals.len() {
            let (gname, gloc) = (f.globals[gi].name.clone(), f.globals[gi].loc);
            if self.decl.enums.contains_key(&gname) || self.decl.structs.contains_key(&gname) || self.decl.globals.contains_key(&gname) {
                self.d.error(gloc, format!("'{gname}' is already declared"));
                continue;
            }
            if gname == "Math" || gname == "Dil" {
                self.d.error(gloc, format!("'{gname}' is reserved for DIL's builtins"));
            }
            // A component may share its name with a global when it has no constants of
            // its own, which would be read `Name.x` as the global's properties are: 
            // Window is a type written as an element and, as `Window.FullScreen`, what
            // names its visibility.
            for c in &f.components {
                if c.name == gname && !c.consts.is_empty() {
                    self.d.error(gloc, format!("'{gname}' is the name of both a component with constants and a global"));
                }
            }
            self.decl.globals.insert(gname.clone(), GlobalId(gi as u32));

            let mut names = BTreeSet::new();
            for pi in 0..f.globals[gi].props.len() {
                let p = &f.globals[gi].props[pi];
                let (pname, ploc, bound) = (p.name.clone(), p.loc, !p.bind_native.is_empty());
                if !names.insert(pname.clone()) {
                    self.d.error(ploc, format!("global '{gname}' already has a property '{pname}'"));
                }
                let mut t = std::mem::take(&mut f.globals[gi].props[pi].ty);
                self.resolve(f, &mut t, ploc);
                if holds_model(&t) {
                    self.d.error(ploc, "a global cannot hold a model; give a component a model<T> property");
                }
                f.globals[gi].props[pi].ty = t;
                if bound {
                    self.d.error(ploc, format!("a global's property cannot be bound to C++; set it with {gname}::set_{pname}() instead"));
                }
            }
        }

        // A global's function is always native: it bridges to the C++ service the global
        // wraps. reads(...) resolves against this global's own properties (bare names) or
        // another global's (dotted). Resolved before property initialisers are checked
        // below, since one may call a function and needs fn.global_inputs already filled in
        // to know what that makes it depend on.
        for gi in 0..f.globals.len() {
            let gname = f.globals[gi].name.clone();
            let mut names: BTreeSet<String> = f.globals[gi].props.iter().map(|p| p.name.clone()).collect();
            // A member called as its class is called is the constructor, to C++: `global
            // Style { property int Style }` was taken, and its getter `static int Style()`
            // did not compile (a component's property of its own name was refused already).
            {
                let g = &f.globals[gi];
                let own: Vec<(Loc, &str)> = g
                    .props
                    .iter()
                    .filter(|p| p.name == gname)
                    .map(|p| (p.loc, "property"))
                    .chain(g.signals.iter().filter(|s| s.name == gname).map(|s| (s.loc, "signal")))
                    .chain(g.funcs.iter().filter(|x| x.name == gname).map(|x| (x.loc, "function")))
                    .collect();
                for (at, what) in own {
                    self.d.error(
                        at,
                        format!(
                            "'{gname}' cannot be the name of a {what} of the global '{gname}': the generated C++ member has that name, and a member called as its class is called is the constructor; call it something else"
                        ),
                    );
                }
            }
            for fi in 0..f.globals[gi].funcs.len() {
                let (fname, floc) = (f.globals[gi].funcs[fi].name.clone(), f.globals[gi].funcs[fi].loc);
                if !names.insert(fname.clone()) {
                    self.d.error(floc, format!("global '{gname}' already has a property or function '{fname}'"));
                }
                for pi in 0..f.globals[gi].funcs[fi].params.len() {
                    let pm = &f.globals[gi].funcs[fi].params[pi];
                    if pm.inferred {
                        self.d.error(floc, format!("a global's function is C++, so its parameters need their types, as in {}: int", pm.name));
                    }
                    let mut t = std::mem::take(&mut f.globals[gi].funcs[fi].params[pi].ty);
                    self.resolve(f, &mut t, floc);
                    f.globals[gi].funcs[fi].params[pi].ty = t;
                }
                let mut t = std::mem::take(&mut f.globals[gi].funcs[fi].ret);
                self.resolve(f, &mut t, floc);
                f.globals[gi].funcs[fi].ret = t;

                if !f.globals[gi].funcs[fi].is_native {
                    self.d.error(floc, "a global's function must be native: it bridges to the C++ service the global wraps");
                    continue;
                }
                let pnames: Vec<String> = f.globals[gi].funcs[fi].params.iter().map(|p| p.name.clone()).collect();
                for p in &pnames {
                    self.native_name(p, floc, "a parameter of a global's function");
                    // As a component's native function says it (`function put(delete: int)
                    // native` went through: dilc review 2027-01-01).
                    if let Some(why) = crate::cxx_names::why_reserved(p) {
                        self.d.error(floc, format!("a native function's parameter cannot be called '{p}': it is {why}, and the body sees it by that name"));
                    }
                }
                let n = f.globals[gi].funcs[fi].params.len();
                f.globals[gi].funcs[fi].param_used = vec![true; n];

                // `reads(key id) notify paramChanged` (F4): a binding depends
                // on `notify`'s signal firing with the exact value this call's `key`
                // parameter has -- see "Keyed reactive reads" in docs/REFERENCE.md. Its own
                // resolution, not a named reads() list: mutually exclusive with fn.reads.
                if f.globals[gi].funcs[fi].key_reads {
                    self.key_reads(f, gi, fi);
                    continue;
                }

                if !f.globals[gi].funcs[fi].has_reads {
                    continue; // handler-only; enforced where it is called
                }
                self.global_fn_reads(f, gi, fi);
            }

            // A global's signals: one name space with its properties and functions, and
            // parameters of the types a component's take.
            for ki in 0..f.globals[gi].signals.len() {
                let (kname, kloc) = (f.globals[gi].signals[ki].name.clone(), f.globals[gi].signals[ki].loc);
                if !names.insert(kname.clone()) {
                    self.d.error(kloc, format!("global '{gname}' already has a property, function or signal '{kname}'"));
                }
                for pi in 0..f.globals[gi].signals[ki].params.len() {
                    let mut t = std::mem::take(&mut f.globals[gi].signals[ki].params[pi].ty);
                    self.resolve(f, &mut t, kloc);
                    if holds_model(&t) {
                        self.d.error(kloc, "a signal cannot carry a model");
                    }
                    f.globals[gi].signals[ki].params[pi].ty = t;
                }
                if kname.starts_with("set_") || (kname.len() > 8 && kname.ends_with("_version")) {
                    self.d.error(kloc, format!("'{kname}' would clash with the C++ a global's properties are given; name the signal something else"));
                }
            }
        }

        // A global's initialiser is a constant, evaluated once when the program starts --
        // or a binding over other global properties, which makes the property derived.
        for gi in 0..f.globals.len() {
            let n = f.globals[gi].props.len();
            f.globals[gi].inputs = vec![Vec::new(); n];
            f.globals[gi].platform_inputs = vec![Vec::new(); n];
            for pi in 0..n {
                if f.globals[gi].props[pi].init.is_some() {
                    self.global_initialiser(f, gi, pi);
                }
            }
        }

        // A derived global property is worked out from its inputs whenever it is read after
        // one of them changed, so the inputs cannot lead back to it.
        for gi in 0..f.globals.len() {
            for pi in 0..f.globals[gi].props.len() {
                let g = GlobalId(gi as u32);
                let mut path = Vec::new();
                if global_cycle(f, g, pi as i32, g, pi as i32, &mut path) {
                    let mut chain = format!("{}.{}", f.globals[gi].name, f.globals[gi].props[pi].name);
                    for (sg, sp) in &path {
                        let s = &f.globals[sg.idx()];
                        chain += &format!(" -> {}.{}", s.name, s.props[*sp as usize].name);
                    }
                    self.d.error(f.globals[gi].props[pi].loc, format!("global bindings form a cycle: {chain}"));
                    return;
                }
            }
        }
    }

    /// `reads(key id) notify paramChanged` on a global's function `fi`: its key parameter
    /// and the signal that says a key's value changed.
    fn key_reads(&mut self, f: &mut File, gi: usize, fi: usize) {
        let g = &f.globals[gi];
        let func = &g.funcs[fi];
        let (floc, kname, nname, fname) = (func.loc, func.key_param_name.clone(), func.notify_name.clone(), func.name.clone());
        let key_param = func.params.iter().rposition(|p| p.name == kname).map_or(-1, |i| i as i32);
        if key_param < 0 {
            self.d.error(floc, format!("'{kname}' in reads(key {kname}) is not a parameter of '{fname}'"));
        } else {
            // Kept to the types std::unordered_map<K, uint64_t> (the per-key revision
            // table, see field_flag() in dilc's emitter) hashes and compares safely: no
            // real (float equality), and no struct/color (no default std::hash) until one
            // is actually needed.
            let kk = func.params[key_param as usize].ty.kind;
            if !matches!(kk, TypeKind::Int | TypeKind::String | TypeKind::Bool) {
                self.d.error(floc, format!("'{kname}' in reads(key {kname}) has to be int, string or bool"));
            }
        }
        let notify = g.signals.iter().rposition(|k| k.name == nname);
        match notify {
            None => self.d.error(floc, format!("'{nname}' in notify {nname} is not a signal of '{}'", g.name)),
            Some(k) if g.signals[k].params.len() != 1 => {
                self.d.error(floc, format!("'{nname}' must take exactly one parameter, the key reads(key ...) compares against"))
            }
            Some(k) if key_param >= 0 && g.signals[k].params[0].ty != func.params[key_param as usize].ty => {
                self.d.error(floc, format!("'{nname}'s parameter has to be the same type as '{kname}'"))
            }
            _ => {}
        }
        let func = &mut f.globals[gi].funcs[fi];
        func.key_param = key_param;
        func.notify_signal = notify.map(|k| MemberRef { owner: Owner::Global(GlobalId(gi as u32)), list: 0, index: k as u32 });
    }

    /// A global function's `reads(...)`: names only, no parameter, and nothing but global
    /// properties. Each is checked as an expression, which fills fn.global_inputs.
    fn global_fn_reads(&mut self, f: &mut File, gi: usize, fi: usize) {
        let sink = self.scratch.sink();
        let reads_at = self.scratch.reads(f.globals[gi].funcs[fi].global_inputs.clone());
        let mut env = Env { slot: Some(sink), global_self: Some(GlobalId(gi as u32)), global_reads: Some(reads_at), ..Env::default() };
        let mut reads = std::mem::take(&mut f.globals[gi].funcs[fi].reads);
        for r in reads.iter_mut() {
            let name = r.kind == ExprKind::Ident || (r.kind == ExprKind::Member && r.a[0].kind == ExprKind::Ident);
            if !name {
                self.d.error(r.loc, "reads(...) lists names, such as revision or Theme.accent");
                continue;
            }
            let param = r.kind == ExprKind::Ident && f.globals[gi].funcs[fi].params.iter().any(|p| p.name == r.text);
            if param {
                self.d.error(r.loc, format!("'{}' is a parameter, which a native function always reads; list only what it reads besides its parameters", r.text));
                continue;
            }
            self.check(f, r, &mut env, Type::of(TypeKind::Unknown));
        }
        let func = &mut f.globals[gi].funcs[fi];
        func.reads = reads;
        func.global_inputs = std::mem::take(&mut self.scratch.global_reads[reads_at]);
        let floc = func.loc;
        let s = self.scratch.take_sink(sink);
        if !s.deps.is_empty() || !s.geo_reads.is_empty() || !s.prop_reads.is_empty() || !s.implicit_reads.is_empty() {
            self.d.error(floc, "a global's function can read only global properties");
        }
    }

    /// A global property's initialiser: a constant, evaluated once when the program starts
    /// -- or a binding over other global properties, which makes the property derived.
    fn global_initialiser(&mut self, f: &mut File, gi: usize, pi: usize) {
        let sink = self.scratch.sink();
        let inputs = self.scratch.reads(f.globals[gi].inputs[pi].clone());
        let platform = self.scratch.ints(f.globals[gi].platform_inputs[pi].clone());
        let mut env = Env { slot: Some(sink), global_self: Some(GlobalId(gi as u32)), global_reads: Some(inputs), platform_reads: Some(platform), ..Env::default() };
        let (want, name) = (f.globals[gi].props[pi].ty.clone(), f.globals[gi].props[pi].name.clone());
        let mut init = f.globals[gi].props[pi].init.take().expect("an initialiser");
        // check_constant: a value with nothing in scope
        let got = self.check(f, &mut init, &mut env, want.clone());
        self.require_assignable(f, &got, &want, init.loc, &format!("property '{name}'"));
        self.reject_percent(&init);
        let iloc = init.loc;
        f.globals[gi].props[pi].init = Some(init);
        let g = &mut f.globals[gi];
        g.inputs[pi] = std::mem::take(&mut self.scratch.global_reads[inputs]);
        g.platform_inputs[pi] = std::mem::take(&mut self.scratch.int_lists[platform]);
        let s = self.scratch.take_sink(sink);
        if !s.deps.is_empty() || !s.geo_reads.is_empty() || !s.prop_reads.is_empty() || !s.implicit_reads.is_empty() {
            self.d.error(iloc, format!("a global's binding can read only global properties; '{name}' reads something else"));
        }
        let g = &mut f.globals[gi];
        g.props[pi].derived = !g.inputs[pi].is_empty() || !g.platform_inputs[pi].is_empty();
    }

    fn contains_itself(&mut self, f: &File, start: StructId, s: StructId, path: &mut Vec<StructId>) -> bool {
        path.push(s);
        for fd in &struct_decl(f, s).fields {
            let Some(inner) = fd.ty.st.filter(|_| fd.ty.kind == TypeKind::Struct) else { continue };
            if inner == start {
                let mut chain = String::new();
                for &p in path.iter() {
                    chain += &format!("{} -> ", struct_decl(f, p).name);
                }
                let sd = struct_decl(f, start);
                self.d.error(sd.loc, format!("struct '{}' contains itself ({chain}{}); a struct can hold itself only inside a list", sd.name, sd.name));
                return true;
            }
            if !path.contains(&inner) && self.contains_itself(f, start, inner, path) {
                return true;
            }
        }
        path.pop();
        false
    }

    /// A type as the .dil wrote it, made concrete: a name becomes the enum or the struct it
    /// names, and a list resolves its element.
    pub fn resolve(&mut self, f: &File, t: &mut Type, loc: Loc) {
        fn inner(x: &Option<std::rc::Rc<Type>>) -> Type {
            x.as_deref().cloned().unwrap_or_default()
        }
        match t.kind {
            TypeKind::List => {
                let mut element = inner(&t.elem);
                self.resolve(f, &mut element, loc);
                *t = if element.kind == TypeKind::Unknown { Type::default() } else { Type::list_of(element) };
                return;
            }
            TypeKind::Map => {
                // map<K, V>: K is what the C++ map compares exactly --
                // int, string or bool, as docs/REFERENCE.md says; V is what a list could hold.
                let mut key = inner(&t.key);
                let mut value = inner(&t.elem);
                self.resolve(f, &mut key, loc);
                self.resolve(f, &mut value, loc);
                if !matches!(key.kind, TypeKind::Int | TypeKind::String | TypeKind::Bool | TypeKind::Unknown) {
                    self.d.error(loc, format!("a map's key is an int, a string or a bool, not a {}", type_name(&key)));
                    key = Type::default();
                }
                if matches!(value.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) {
                    self.d.error(loc, format!("a map's value is what a list can hold, not a {}", type_name(&value)));
                    value = Type::default();
                }
                *t = if key.kind == TypeKind::Unknown || value.kind == TypeKind::Unknown { Type::default() } else { Type::map_of(key, value) };
                return;
            }
            TypeKind::Tree => {
                let mut node = inner(&t.elem);
                self.resolve(f, &mut node, loc);
                if matches!(node.kind, TypeKind::List | TypeKind::Model | TypeKind::Table | TypeKind::Tree) {
                    self.d.error(loc, format!("a tree's node is a struct or a single value, not a {}", type_name(&node)));
                    node = Type::default();
                }
                *t = if node.kind == TypeKind::Unknown { Type::default() } else { Type::tree_of(node) };
                return;
            }
            TypeKind::Table => {
                let mut cell = inner(&t.elem);
                self.resolve(f, &mut cell, loc);
                if matches!(cell.kind, TypeKind::List | TypeKind::Model | TypeKind::Table) {
                    self.d.error(loc, format!("a table's cell is a struct or a single value, not a {}", type_name(&cell)));
                    cell = Type::default();
                }
                *t = if cell.kind == TypeKind::Unknown { Type::default() } else { Type::table_of(cell) };
                return;
            }
            TypeKind::Model => {
                let mut row = inner(&t.elem);
                self.resolve(f, &mut row, loc);
                if matches!(row.kind, TypeKind::List | TypeKind::Model) {
                    self.d.error(loc, format!("a model's row is a struct or a single value, not a {}", type_name(&row)));
                    row = Type::default();
                }
                *t = if row.kind == TypeKind::Unknown { Type::default() } else { Type::model_of(row) };
                return;
            }
            TypeKind::Named => {}
            _ => return,
        }
        if let Some(&en) = self.decl.enums.get(&t.name) {
            *t = enum_type(f, en);
            return;
        }
        if let Some(&st) = self.decl.structs.get(&t.name) {
            *t = struct_type(f, st);
            return;
        }
        if Sema::resolve_native(f, t) {
            return;
        }
        // Window as a value: an element, read through as its window.
        if t.name == "Window" {
            *t = Type { kind: TypeKind::Element, name: "Window".into(), ..Type::default() };
            return;
        }
        // A component's name, or Item, is the type of a handle to one.
        if t.name == "Item" {
            *t = handle_type("Item", None);
            return;
        }
        if let Some(hc) = self.handle_component(f, &t.name) {
            *t = handle_type(&f.components[hc.idx()].name, Some(hc));
            return;
        }
        if let Some(blk) = self.creatable_named(f, &t.name, None, true) {
            *t = self.inline_handle(&t.name, blk);
            return;
        }
        let m = format!("unknown type '{}'{}", t.name, did_you_mean(&t.name, &self.type_candidates()));
        self.d.error(loc, m);
        *t = Type::default();
    }

    /// A name a native body declares, where `self` and `c` are already taken.
    pub fn native_name(&mut self, name: &str, loc: Loc, what: &str) {
        if name == "self" || name == "c" {
            self.d.error(
                loc,
                format!("{what} cannot be named '{name}': in a native body '{name}' is {}", if name == "c" { "the frame context" } else { "the component" }),
            );
        }
    }
}
