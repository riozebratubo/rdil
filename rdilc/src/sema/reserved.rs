//! Names the generated C++ uses as they are (dil_sema.cpp 16186..16655): reserved_reason(),
//! reserved(), reserved_beside(), check_reserved(), check_unique_decls(),
//! check_root_names(). (said_at() is in blocks.rs; written_name() and
//! check_written_names() in run.rs.)

use super::element_tables::runtime_class;
use super::elements::{dil_only_name, readable_name};
use super::lookup::in_template;
use super::run::Sema;
use crate::ast::*;
use crate::cxx_names::is_keyword;
use crate::diag::Loc;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Why `n` cannot be the name of a declaration of `kind`, or None.
/// `kind`: 'p' a component's property, 'b' a block's property, 'c' one declared on any other
/// child element, 'i' an id, 'r' the id of a component's root element, 'T' a type's own
/// name, or anything else (a field, a value: a C++ name of its own).
pub fn reserved_reason(n: &str, kind: u8) -> Option<&'static str> {
    if is_keyword(n) {
        return Some("a C++ keyword");
    }
    // NULL, errno, assert: the preprocessor's before they are C++'s. uint32_t, size_t: types
    // the generated code writes bare, which a member or a type of the name would hide (dilc
    // review 2027-01-01).
    if crate::cxx_names::is_c_macro(n) {
        return Some("a macro of the C headers every generated file includes");
    }
    if crate::cxx_names::is_std_typedef(n) {
        return Some("the name of a type the generated C++ uses, which it would hide");
    }
    if kind == b'r' {
        // `up` is free: the copy pointer is dil_up_ (dilc review 2026-10-21b)
        return matches!(n, "dirty" | "self").then_some("a member every generated class already has");
    }
    // The namespaces the generated C++ lives in and reads from: a type of one of these
    // names, declared inside namespace ui, shadows the namespace in every qualified name
    // after it (dilc review pass 2, 2026-10-18).
    if kind == b'T' && matches!(n, "std" | "dil" | "ui" | "req" | "qry") {
        return Some("the name of a namespace the generated C++ uses");
    }
    if !matches!(kind, b'p' | b'b' | b'c' | b'i') {
        return None;
    }
    // The root element's id is `root` more often than not, and that is exactly the root()
    // every component has: fine for the root itself ('r'), but an inner container or
    // instance called root would get an accessor that redeclares it.
    if matches!(n, "root" | "build" | "create" | "destroy" | "type_name" | "type_info" | "resolve") && (kind == b'p' || kind == b'i') {
        return Some("a member every generated component already has (dil::Component)");
    }
    if matches!(n, "dirty" | "self") {
        return Some("a member every generated class already has");
    }
    if kind == b'i' {
        // The private members of every generated class, which an id's accessor of the same
        // name would redeclare (or overload).
        return matches!(n, "update" | "layout" | "layout_begin" | "flush" | "geo_watch_checks" | "item" | "later").then_some("the name of a member every generated class has");
    }
    // What every generated class keeps beside its properties, each as `<name>_`.
    if matches!(n, "ctx" | "changed" | "broken" | "completed" | "later" | "layout_dirty" | "last_bounds" | "last_scale") {
        return Some("the name of state every generated class keeps (<name>_)");
    }
    // A copy of a repeated block: its index, the component it is in, and the copy around it.
    if kind == b'b' && (n == "i" || n == "o") {
        return Some("the name of a member every copy of a repeated block has");
    }
    // seen_language, geo_seen_3: what was last polled.
    if n.starts_with("seen_") || n.starts_with("geo_seen_") {
        return Some("the name dilc gives what it last polled (seen_<k>, geo_seen_<k>)");
    }
    // n2, h7, rep0: an element's, a handler's or a repeated block's generated member, and
    // what hangs off one (n2_layout, rep0_q).
    let b = n.as_bytes();
    let stem = if n.starts_with("rep") {
        3
    } else if !b.is_empty() && (b[0] == b'n' || b[0] == b'h') {
        1
    } else {
        0
    };
    if stem > 0 && b.len() > stem && b[stem].is_ascii_digit() {
        let mut i = stem;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == b.len() || b[i] == b'_' {
            return Some(if stem == 3 {
                "the name dilc gives a repeated block's members (rep<k>_, rep<k>_q)"
            } else if b[0] == b'n' {
                "the name dilc gives an element's member (n<k>_, n<k>_layout)"
            } else {
                "the name dilc gives a handler (h<k>_)"
            });
        }
    }
    None
}

impl Sema<'_> {
    pub fn reserved(&mut self, loc: Loc, n: &str, what: &str, kind: u8) {
        if let Some(why) = reserved_reason(n, kind) {
            self.d.error(loc, format!("'{n}' cannot be the name of {what}: it is {why}, and the generated C++ would not compile; call it something else"));
        }
    }

    /// A property whose name is one dilc makes from another declaration of the same
    /// component: `fn_go` beside a function go, `emit_tapped` beside a signal tapped,
    /// `taps_given` beside a property taps, `n_box` beside an element whose id is box.
    fn reserved_beside(&mut self, f: &File, ci: usize) {
        let c = &f.components[ci];
        let mut ids = Vec::new();
        fn walk(f: &File, e: ElemId, ids: &mut Vec<String>) {
            let x = f.elem(e);
            if !x.id.is_empty() {
                ids.push(x.id.clone());
            }
            for &ch in &x.children {
                walk(f, ch, ids);
            }
        }
        if let Some(r) = c.root {
            walk(f, r, &mut ids);
        }

        // The names each declaration makes, looked up rather than built again for every
        // property (dilc review 2026-11-01). The first declaration of a kind wins.
        let mut by_fn: HashMap<String, &str> = HashMap::new();
        let mut by_signal: HashMap<String, &str> = HashMap::new();
        for fun in &c.funcs {
            by_fn.entry(format!("fn_{}", fun.name)).or_insert(&fun.name);
        }
        for k in &c.callbacks {
            by_signal.entry(format!("{}_signal", k.name)).or_insert(&k.name); // its typed C++ accessor
        }
        for k in &c.callbacks {
            for pre in ["emit_", "on_", "own_"] {
                by_signal.entry(format!("{pre}{}", k.name)).or_insert(&k.name);
                if pre != "emit_" {
                    by_signal.entry(format!("{pre}{}_ctx", k.name)).or_insert(&k.name);
                }
            }
        }
        let mut given: HashMap<String, usize> = HashMap::new(); // q.name + "_given" / "_" -> q
        for (qi, q) in c.props.iter().enumerate() {
            given.entry(format!("{}_given", q.name)).or_insert(qi);
            // the member it is stored in: `x_`'s getter would be x_()
            given.entry(format!("{}_", q.name)).or_insert(qi);
        }
        let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();

        for (pi, p) in c.props.iter().enumerate() {
            if p.hidden || p.from_base {
                continue;
            }
            let n = &p.name;
            if *n == c.name {
                // Its getter would be `Name()` inside class Name: a constructor, to C++.
                self.d.error(
                    p.loc,
                    format!(
                        "'{n}' cannot be the name of a property of the component '{}': a property's getter has its name, and a member called as its class is called is the constructor; call it something else",
                        c.name
                    ),
                );
                continue;
            }
            // In the order the walks overwrote it: an element, then a property, then a
            // signal, then a function.
            let mut made = String::new();
            if let Some(rest) = n.strip_prefix("n_") {
                // n_<id>, or n_<id>_<anything>: every prefix that ends at a '_'.
                let rb = rest.as_bytes();
                let hit = (0..=rb.len()).any(|i| (i == rb.len() || rb[i] == b'_') && id_set.contains(&rest[..i]));
                if hit {
                    // The walk kept the last id in tree order that matched.
                    let mut last = "";
                    for id in &ids {
                        if *n == format!("n_{id}") || n.starts_with(&format!("n_{id}_")) {
                            last = id;
                        }
                    }
                    made = format!("the element '{last}'");
                }
            }
            if made.is_empty()
                && let Some(&q) = given.get(n.as_str())
                && q != pi
            {
                made = format!("the property '{}'", c.props[q].name);
            }
            if made.is_empty()
                && let Some(k) = by_signal.get(n.as_str())
            {
                made = format!("the signal '{k}'");
            }
            if made.is_empty()
                && let Some(fun) = by_fn.get(n.as_str())
            {
                made = format!("the function '{fun}'");
            }
            if !made.is_empty() {
                self.d.error(
                    p.loc,
                    format!("'{n}' cannot be the name of a property: it is the name dilc gives a member it makes for {made}, and the generated C++ would not compile; call it something else"),
                );
            }
        }
    }

    /// Every name this file declares that the generated C++ uses as it is.
    pub fn check_reserved(&mut self, f: &File) {
        for e in f.enums.iter().filter(|e| !e.imported && !e.builtin) {
            self.reserved(e.loc, &e.name, "an enum", b'T');
            for it in &e.items {
                self.reserved(it.loc, &it.name, "an enum value", b't');
            }
        }
        for s in f.structs.iter().filter(|s| !s.imported && !s.builtin) {
            self.reserved(s.loc, &s.name, "a struct", b'T');
            for fd in &s.fields {
                self.reserved(fd.loc, &fd.name, "a field", b't');
            }
        }
        for g in f.globals.iter().filter(|g| !g.imported) {
            self.reserved(g.loc, &g.name, "a global", b'T');
            for p in &g.props {
                self.reserved(p.loc, &p.name, "a property", b'g');
            }
            for fun in &g.funcs {
                self.reserved(fun.loc, &fun.name, "a global's function", b't');
            }
        }
        // The types the file knows by name: a property or an id spelled like one would hide
        // it inside the generated class.
        let mut type_names: BTreeSet<&str> = BTreeSet::new();
        type_names.extend(f.components.iter().map(|c| c.name.as_str()));
        type_names.extend(f.structs.iter().filter(|s| !s.builtin).map(|s| s.name.as_str()));
        type_names.extend(f.enums.iter().filter(|e| !e.builtin).map(|e| e.name.as_str()));
        type_names.extend(f.globals.iter().map(|g| g.name.as_str()));
        let type_named = |s: &mut Sema, loc: Loc, n: &str, what: &str| {
            if type_names.contains(n) {
                s.d.error(loc, format!("'{n}' cannot be the name of {what}: it is the name of a type this file knows, which the generated C++ would then hide; call it something else"));
            }
        };

        // `block`: inside a repeated block, where a property is a member of the copy's class.
        // `ctx`: the blocks' variables in scope.
        #[allow(clippy::too_many_arguments)]
        fn walk(s: &mut Sema, f: &File, e: ElemId, block: bool, comp_root: Option<ElemId>, ctx: &mut Vec<String>, type_named: &dyn Fn(&mut Sema, Loc, &str, &str)) {
            let x = f.elem(e);
            if !x.id.is_empty() && !x.made_id && !x.from_base {
                // The rule: an id starts with a lowercase letter or '_'. `console` (and the
                // capitalised namespaces) would be unreachable or would hijack them.
                let c0 = x.id.as_bytes()[0];
                if !(c0.is_ascii_lowercase() || c0 == b'_') {
                    s.d.error(
                        x.loc,
                        format!("'{}' cannot be an id: an id starts with a lowercase letter or '_'; call it {}{}", x.id, (c0 as char).to_ascii_lowercase(), &x.id[1..]),
                    );
                } else if x.id == "console" {
                    s.d.error(x.loc, "'console' is reserved and cannot be an id: it is the namespace of console.log()");
                } else {
                    type_named(s, x.loc, &x.id, "an id");
                }
                s.reserved(x.loc, &x.id, "an id", if Some(e) == comp_root { b'r' } else { b'i' });
                // Inside a repeated block the delegate's own names are in scope, and an id
                // spelled like one collides with the local the generated code declares
                // (dilc review pass 2, 2026-10-18).
                if block && (matches!(x.id.as_str(), "index" | "model" | "modelData") || ctx.contains(&x.id)) {
                    s.d.error(
                        x.loc,
                        format!("'{}' cannot be the id of an element inside a repeated block: that name is the delegate's, and the generated C++ would not compile; call it something else", x.id),
                    );
                }
            }
            if !x.from_base {
                for p in &x.block_props {
                    s.reserved(p.loc, &p.name, "a property", if block { b'b' } else { b'c' });
                    type_named(s, p.loc, &p.name, "a property");
                }
            }
            let had = ctx.len();
            if x.repeat {
                if !x.repeat_var.is_empty() {
                    ctx.push(x.repeat_var.clone());
                }
                if !x.repeat_row.is_empty() {
                    ctx.push(x.repeat_row.clone());
                }
            }
            for &ch in &x.children {
                walk(s, f, ch, block || x.repeat, comp_root, ctx, type_named);
            }
            ctx.truncate(had);
        }

        let mut ctx = Vec::new();
        for ci in 0..f.components.len() {
            let c = &f.components[ci];
            if c.imported {
                continue;
            }
            self.reserved(c.loc, &c.name, "a component", b'T');
            for p in c.props.iter().filter(|p| !p.hidden && !p.from_base) {
                // (hidden: dilc's own, made for a built-in watch)
                self.reserved(p.loc, &p.name, "a property", b'p');
                if p.name != c.name {
                    // reserved_beside() says why that one cannot be
                    type_named(self, p.loc, &p.name, "a property");
                }
            }
            for it in &c.consts {
                self.reserved(it.loc, &it.name, "a constant", b't');
            }
            if let Some(r) = c.root {
                walk(self, f, r, false, Some(r), &mut ctx, &type_named);
            }
            self.reserved_beside(f, ci);
        }
    }

    pub fn check_unique_decls(&mut self, f: &mut File, c: CompId) {
        let comp = &f.components[c.idx()];
        let mut seen: BTreeMap<String, Loc> = BTreeMap::new();
        let mut once = |s: &mut Sema, n: &str, loc: Loc, what: &str| {
            if seen.contains_key(n) {
                s.d.error(loc, format!("duplicate {what} '{n}'"));
            } else {
                seen.insert(n.to_string(), loc);
            }
        };
        for p in &comp.props {
            once(self, &p.name, p.loc, "property");
        }
        // A callback may share its name with a property, as Popup has both `opened`
        // and `opened()`: their C++ never meets.
        let props: BTreeSet<&str> = comp.props.iter().map(|p| p.name.as_str()).collect();
        for k in comp.callbacks.iter().filter(|k| !props.contains(k.name.as_str())) {
            once(self, &k.name, k.loc, "callback");
        }
        // A signal named like a property's change signal: the handler attaches to the
        // property's, and emitting the signal reaches nobody. which is refused the pair; so does
        // DIL (dilc review pass 2, 2026-10-18).
        for k in &comp.callbacks {
            if k.name.len() > 7
                && let Some(base) = k.name.strip_suffix("Changed")
                && props.contains(base)
            {
                let mut cap = k.name.clone();
                cap[..1].make_ascii_uppercase();
                self.d.error(k.loc, format!("signal '{}' is the change signal property '{base}' already has; on{cap} runs when the property changes, so rename one of them", k.name));
            }
        }
        for fun in &comp.funcs {
            once(self, &fun.name, fun.loc, "function");
        }
        drop(once);

        // A component inside this one is reached by an accessor named by its id, so that
        // cannot share a name with what the component declares. Any other element's id is a
        // local of native bodies only.
        for e in self.info().elements.clone() {
            let x = f.elem(e);
            if !x.id.is_empty()
                && !x.pseudo
                && x.owning_repeat.is_none()
                && !in_template(f, e)
                && runtime_class(&x.kind).is_none()
                && self.decl.components.contains_key(&x.kind)
                && seen.contains_key(&x.id)
            {
                self.d.error(x.loc, format!("id '{}' has the same name as the component's own '{}'; rename one of them", x.id, x.id));
            }
        }
        // (A property named type_name, or after any other member every generated class has,
        // is refused by check_reserved().)
    }

    /// The component is its root element, so the component's properties and the root
    /// element's share one namespace: `root.color` cannot mean two things.
    pub fn check_root_names(&mut self, f: &mut File, c: CompId) {
        let comp = &f.components[c.idx()];
        let Some(r) = comp.root else { return };
        let root = f.elem(r);
        for p in &comp.props {
            if readable_name(f, root, &p.name) && !dil_only_name(&p.name) {
                self.d.error(
                    p.loc,
                    format!("property '{}' has the same name as {}'s own '{}'; the component is its root element, so rename one of them", p.name, root.kind, p.name),
                );
            }
        }
    }
}
