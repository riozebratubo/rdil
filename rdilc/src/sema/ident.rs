//! A bare name (dil_sema.cpp 29914..30428): ident(), arrow_captures(), enclosing_owner(),
//! scope_to(), chain_holds() (as chain_ptrs), component_prop(); and the candidate lists that read an Env
//! (6418.., callable_candidates and value_candidates).

use super::declare::{enum_type, handle_type};
use super::did_you_mean::did_you_mean;
use super::elements::{instance_prop, readable_name};
use super::env::Env;
use super::info::GeoRead;
use super::lookup::{find_id, in_template};
use super::lower::bump_id_generation;
use super::read_element::block_prop_owner;
use super::run::Sema;
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

/// dilc's chain_holds(chain, x), whether `x` is one of the values in a machine's `when`
/// chain, asked by address: these are the addresses of those values -- the chain itself and
/// each value of its ternaries -- for a caller to look `x`'s address up in. Only compared,
/// never read through.
pub fn chain_ptrs(chain: &Expr, out: &mut Vec<*const Expr>) {
    out.push(chain as *const Expr);
    for a in &chain.a {
        if a.kind == ExprKind::Ternary {
            chain_ptrs(a, out);
        } else {
            out.push(a as *const Expr);
        }
    }
}

impl Sema<'_> {
    /// Everything this component can call by a bare name.
    pub fn callable_candidates(f: &File, env: &Env) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(c) = env.comp {
            let c = &f.components[c.idx()];
            // (not dil_arrow..., the compiler's own name for an arrow)
            out.extend(c.funcs.iter().filter(|x| !x.name.starts_with("dil_arrow")).map(|x| x.name.clone()));
            out.extend(c.callbacks.iter().map(|k| k.name.clone()));
        }
        out
    }

    /// Every id in the component being checked that code in it could have named.
    pub fn id_candidates(&self, f: &File) -> Vec<String> {
        let Some(info) = self.current_info.as_ref() else { return Vec::new() };
        info.elements
            .iter()
            .filter(|&&e| {
                let el = f.elem(e);
                !el.id.is_empty() && !el.made_id && !in_template(f, e) // not dilScope1, dilViewBox1
            })
            .map(|&e| f.elem(e).id.clone())
            .collect()
    }

    /// Everything a bare name could have been where it stands: the locals and parameters
    /// around it, the component's own properties and functions, the ids in the tree, the
    /// file's globals, and -- in a component with states -- the names of its states.
    pub fn value_candidates(&self, f: &File, env: &Env) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(s) = env.scope {
            out.extend(self.scratch.scopes[s].iter().map(|l| l.0.clone()));
        }
        if let Some(ps) = &env.params {
            out.extend(ps.iter().map(|p| p.name.clone()));
        }
        if let Some(c) = env.comp {
            let c = &f.components[c.idx()];
            out.extend(c.props.iter().map(|p| if p.dotted.is_empty() { p.name.clone() } else { p.dotted.clone() }));
            // (not dil_arrow..., the compiler's own name for an arrow)
            out.extend(c.funcs.iter().filter(|x| !x.name.starts_with("dil_arrow")).map(|x| x.name.clone()));
            if !c.state_enum.is_empty()
                && let Some(&en) = self.decl.enums.get(&c.state_enum)
            {
                out.extend(f.enums[en.idx()].items.iter().map(|it| it.name.clone()));
            }
        }
        out.extend(self.id_candidates(f));
        out.extend(self.decl.globals.keys().cloned());
        out
    }

    /// The values of machine property `p`'s `when` chain, by address (dilc compares the
    /// pointers): taken when the init was moved out of the File to be checked
    /// (`checking_chains`, D14), else from the File.
    pub fn chain_values(&self, f: &File, p: PropRef) -> Vec<*const Expr> {
        if let Some((_, v)) = self.checking_chains.iter().rev().find(|(q, _)| *q == p) {
            return v.clone();
        }
        let mut out = Vec::new();
        if let Owner::Comp(c) = p.owner
            && let Some(init) = f.components[c.idx()].props.get(p.index as usize).and_then(|x| x.init.as_deref())
        {
            chain_ptrs(init, &mut out);
        }
        out
    }

    pub fn ident(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        // What a handler last assigned, which only the `state` sema builds reads.
        if e.r#ref == Ref::StateSet {
            if env.info
                && e.prop_index >= 0
                && let Some(m) = self.current_info.as_ref().and_then(|i| i.machines.get(e.prop_index as usize)).cloned()
            {
                if let Some(at) = env.slot
                    && m.set_slot >= 0
                {
                    self.slot_mut(at).deps.push(m.set_slot);
                }
                if let Some(p) = m.prop {
                    e.ty = self.prop_decl(f, p).ty.clone();
                    return e.ty.clone();
                }
            }
            e.ty = Type::default();
            return e.ty.clone();
        }

        // A state's name inside a `when` chain sema built, or one a string named: a value
        // of that machine's enum.
        if e.r#ref == Ref::EnumValue {
            if e.ty.kind == TypeKind::Enum {
                return e.ty.clone();
            }
            if env.info {
                let machines = self.current_info.as_ref().map(|i| i.machines.clone()).unwrap_or_default();
                for m in &machines {
                    let Some(&en) = self.decl.enums.get(&m.enum_name) else { continue };
                    let Some(p) = m.prop else { continue };
                    if self.chain_values(f, p).contains(&(e as *const Expr)) {
                        e.ty = enum_type(f, en);
                        return e.ty.clone();
                    }
                }
            }
            e.r#ref = Ref::None;
        }

        // Innermost first: a local, then a parameter...
        if let Some(sc) = env.scope {
            let found = self.scratch.scopes[sc].iter().rev().find(|l| l.0 == e.text).map(|l| l.1);
            if let Some(idx) = found {
                let b = env.body.expect("a scope without a body");
                let l = &mut self.scratch.bodies[b][idx as usize];
                let unread = l.inferred && l.ty.kind == TypeKind::Unknown;
                let name = l.name.clone();
                l.used = true;
                let t = l.ty.clone();
                if unread {
                    self.d.error(e.loc, format!("'{name}' is read before anything is assigned to it, so its type is not known yet; assign it first, or declare it with a value"));
                }
                e.r#ref = Ref::Local;
                e.local = idx;
                e.ty = t;
                return e.ty.clone();
            }
        }

        if let Some(ps) = env.params.clone()
            && let Some(i) = ps.iter().position(|p| p.name == e.text)
        {
            if let Some(fr) = env.func {
                self.func_decl_mut(f, fr).param_used[i] = true;
            }
            e.r#ref = Ref::Param;
            e.ty = ps[i].ty.clone();
            return e.ty.clone();
        }

        // A sibling property, inside a global's own binding.
        if let (Some(g), Some(_)) = (env.global_self, env.global_reads)
            && let Some(i) = f.globals[g.idx()].props.iter().position(|p| p.name == e.text)
        {
            self.note_global_read(env, g, i as i32);
            e.r#ref = Ref::Global;
            e.global = Some(g);
            e.prop_index = i as i32;
            e.ty = f.globals[g.idx()].props[i].ty.clone();
            return e.ty.clone();
        }

        // The loop variable of the repeated block this binding is inside, and of any block
        // enclosing that one. A property of the name declared on the element itself, or on
        // the element a block at or inside that repeat makes -- `property int index` on a
        // delegate -- wins over the index the repeat provides, innermost first
        // resolves it (dilc review pass 2, 2026-10-18); those reads fall through to the
        // blocks below. Inside that property's OWN init (env.self_prop) the name is still
        // the repeat's: that is what fills `required property int index`.
        let own_name = env.elem.is_some_and(|el| {
            f.elem(el).local_props.get(&e.text).is_some_and(|lp| !env.self_prop.is_some_and(|sp| *lp == self.prop_decl(f, sp).name))
        });
        if !own_name {
            let mut rep = env.elem.and_then(|x| f.elem(x).owning_repeat);
            while let Some(r) = rep {
                let re = f.elem(r);
                let mut declared = false;
                if let Some(&ch) = re.children.first() {
                    for (bi, bp) in f.elem(ch).block_props.iter().enumerate() {
                        let me = MemberRef { owner: Owner::Elem(ch), list: 0, index: bi as u32 };
                        declared = declared || (bp.name == e.text && env.self_prop != Some(me));
                    }
                }
                if declared {
                    break;
                }
                if re.repeat_var == e.text || (re.repeat_element && e.text == "index") {
                    e.r#ref = Ref::RepeatVar;
                    e.ref_elem = Some(r);
                    let slot = re.repeat_index_slot;
                    if let Some(at) = env.slot
                        && slot >= 0
                    {
                        self.slot_mut(at).deps.push(slot);
                    }
                    e.ty = Type::of(TypeKind::Int);
                    return e.ty.clone();
                }
                rep = re.owning_repeat;
            }
        }

        // `row`, `column` and `display` in a table's delegate; and in a TreeView's, where
        // its node is.
        if (e.text == "row" || e.text == "column" || e.text == "display")
            && let Some(blk) = self.table_block(f, env.elem)
        {
            return self.table_cell_read(f, e, blk, env);
        }
        if matches!(e.text.as_str(), "depth" | "expanded" | "hasChildren" | "isTreeNode")
            && let Some(blk) = self.table_block(f, env.elem)
            && f.elem(blk).parent.is_some_and(|p| f.elem(p).kind == "TreeView")
        {
            return self.tree_node_read(f, e, blk, env);
        }

        // `selected`, `current`, `editing` and `alternate`: a property or a local of the
        // component's own, with one of those names, is read first -- and one declared on
        // an enclosing element of the delegate too, as scoping finds it (dilc review
        // 2026-10-18).
        if matches!(e.text.as_str(), "selected" | "current" | "editing" | "alternate")
            && !env.comp.is_some_and(|c| self.find_prop(f, c, &e.text).is_some())
            && !env.elem.is_some_and(|el| f.elem(el).local_props.contains_key(&e.text))
            && block_prop_owner(f, env.elem, &e.text).is_none()
            && let Some(blk) = self.table_block(f, env.elem)
        {
            return self.table_state_read(f, e, blk, env);
        }

        // A property the element itself declared (lowered: local_props), which is found
        // before anything around it.
        if let Some(el) = env.elem
            && let Some(lp) = f.elem(el).local_props.get(&e.text).cloned()
        {
            if let Some(li) = f.elem(el).local_in {
                return self.block_prop_read(f, e, li, &lp, env);
            }
            e.text = lp.clone();
            if self.component_prop(f, e, env, &lp) {
                return e.ty.clone();
            }
        }

        // A property of the element a block around here makes -- except the one whose own
        // init is being checked (a required property is filled from the repeat's context,
        // never from itself).
        if let Some(at) = block_prop_owner(f, env.elem, &e.text) {
            let mut is_self = false;
            if let Some(sp) = env.self_prop {
                for (bi, bp) in f.elem(at).block_props.iter().enumerate() {
                    is_self = is_self || (sp == MemberRef { owner: Owner::Elem(at), list: 0, index: bi as u32 } && bp.name == e.text);
                }
            }
            if !is_self {
                let t = e.text.clone();
                return self.block_prop_read(f, e, at, &t, env);
            }
        }

        // Its row, as `c` or as `modelData`. `model` alone is only a name for what comes
        // after its dot.
        if let Some(rep) = super::views::row_block(f, env.elem, &e.text) {
            let re = f.elem(rep);
            if re.repeat_element && e.text == "model" && re.repeat_row != "model" {
                self.d.error(e.loc, "`model` is read through one of its roles, as in model.name, or as model.index or model.modelData");
                e.ty = Type::default();
                return e.ty.clone();
            }
            return self.row_read(f, e, rep, env);
        }

        if e.text == "content" || e.text == "fill" {
            self.d.error(e.loc, format!("'{}' is only valid as a width: or height: value", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }
        if e.text == "parent" {
            // `parent ? parent.width : 0`: whether something holds it. Inside an
            // element there always is; a component's root is held by whatever uses it,
            // which it learns while it runs.
            let root = env.comp.and_then(|c| f.components[c.idx()].root);
            if env.func.is_none()
                && let Some(root) = root
                && (env.elem.is_none() || (env.elem == Some(root) && f.elem(root).parent.is_none()))
            {
                e.r#ref = Ref::ParentGeom;
                e.ref_elem = Some(root);
                e.ref_what = b'p';
                if let Some(at) = env.slot {
                    let s = self.slot_mut(at);
                    s.geo_reads.push(GeoRead { elem: Some(root), what: b'w', of_parent: true, ..GeoRead::default() });
                    s.deps.push(0);
                }
                e.ty = Type::of(TypeKind::Bool);
                return e.ty.clone();
            }
            if let Some(el) = env.elem
                && f.elem(el).parent.is_some()
                && env.func.is_none()
            {
                e.kind = ExprKind::BoolLit;
                e.bval = true;
                e.ty = Type::of(TypeKind::Bool);
                return e.ty.clone();
            }
            self.d.error(e.loc, "'parent' is an element, not a value; read one of its properties, as in parent.width");
            e.ty = Type::default();
            return e.ty.clone();
        }

        // Innermost first: the element this binding is on...
        if let Some(el) = env.elem {
            let n = e.text.clone();
            if self.read_element(f, e, el, &n, env) {
                return e.ty.clone();
            }
        }

        // ...then the component, whose properties and root element share one namespace.
        if let Some(c) = env.comp {
            let n = e.text.clone();
            if self.component_prop(f, e, env, &n) {
                return e.ty.clone();
            }
            if let Some(root) = f.components[c.idx()].root
                && env.elem != Some(root)
                && self.read_element(f, e, root, &n, env)
            {
                return e.ty.clone();
            }
        }

        // A state's name, or `base`, in a component with states: a value of its state
        // enum, as `state == open` and `state = muted` write it.
        if let Some(c) = env.comp
            && !f.components[c.idx()].state_enum.is_empty()
            && let Some(&en) = self.decl.enums.get(&f.components[c.idx()].state_enum)
            && f.enums[en.idx()].items.iter().any(|it| it.name == e.text)
        {
            e.r#ref = Ref::EnumValue;
            e.ty = enum_type(f, en);
            return e.ty.clone();
        }

        // A ListModel by its id, as a value: a Repeater's model. A SortFilterModel too.
        if env.info
            && let Some(lm) = self.current_info.as_ref().and_then(|i| find_id(f, i, &e.text, env.elem))
        {
            let kind = f.elem(lm).kind.clone();
            if kind == "ListModel" {
                return self.list_model_value(f, e, lm, env);
            }
            if kind == "SortFilterModel" || kind == "DelegateModel" || kind == "TreeRows" {
                return self.sort_filter_value(f, e, lm, env);
            }
            // An instance written in the tree, as a handle to itself, which is how a
            // control is given the group it belongs to.
            if let Some(ic) = f.elem(lm).instance_of
                && f.elem(lm).owning_repeat.is_none()
            {
                e.r#ref = Ref::Handle;
                e.ref_what = b'i';
                e.ref_elem = Some(lm);
                e.ty = handle_type(&f.components[ic.idx()].name, Some(ic));
                return e.ty.clone();
            }
        }

        // JavaScript's Infinity and NaN, which are written as values.
        if e.text == "Infinity" || e.text == "NaN" {
            e.r#ref = Ref::Builtin;
            e.builtin = if e.text == "Infinity" { Builtin::Infinity } else { Builtin::NaN };
            e.ty = Type::of(TypeKind::Real);
            return e.ty.clone();
        }
        if e.text == "Math" || e.text == "Dil" {
            let ex = if e.text == "Math" { ".floor(x)" } else { ".rgba(1, 0, 0, 1)" };
            self.d.error(e.loc, format!("'{0}' is a set of builtins, not a value; call one, as in {0}{ex}", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }
        if let Some(g) = self.find_global(&e.text) {
            let g = &f.globals[g.idx()];
            let first = g.props.first().map_or("<property>", |p| p.name.as_str());
            self.d.error(e.loc, format!("'{0}' is a global, not a value; read one of its properties, as in {0}.{first}", g.name));
            e.ty = Type::default();
            return e.ty.clone();
        }

        // The delegate context: a role of the row, by its bare name.
        let mut rep = env.elem.and_then(|x| f.elem(x).owning_repeat);
        while let Some(r) = rep {
            let re = f.elem(r);
            if re.repeat_element
                && re.row_type.kind == TypeKind::Struct
                && let Some(st) = re.row_type.st
                && super::declare::struct_decl(f, st).fields.iter().any(|fd| fd.name == e.text)
            {
                let mut m = Expr::new(ExprKind::Ident, e.loc);
                m.text = "model".into();
                e.kind = ExprKind::Member;
                e.a.clear();
                e.a.push(m);
                return self.member(f, e, env);
            }
            rep = re.owning_repeat;
        }

        // Scoping, outwards: `checked` in a Connections written inside a Switch is
        // the Switch's.
        if let Some(owner) = self.enclosing_owner(f, env, &e.text) {
            self.scope_to(f, e, owner);
            return self.member(f, e, env);
        }

        // Said already where the arrow is written (arrow_captures()).
        if self.said_at(e.loc) {
            e.ty = Type::default();
            return e.ty.clone();
        }
        // An arrow given as a value is a function of the component: what the handler that
        // wrote it has in scope is not there (no closures).
        let in_arrow = env.func.is_some_and(|fr| self.func_decl(f, fr).name.starts_with("dil_arrow"));
        // The arrow itself, where no function is taken (`const sq = x => x * x`, a replace()'s
        // callback): it was "unknown name 'dil_arrow0_5_38'", the name the compiler gives it
        // (dilc review 2027-01-01).
        if e.text.starts_with("dil_arrow") {
            self.d.error(e.loc, "a function cannot be a value here: DIL passes no functions around. An arrow is taken by Dil.callLater(), a signal's connect() and a property function; anywhere else write a function of the component and call it by its name");
            e.ty = Type::default();
            return e.ty.clone();
        }
        let tail = if in_arrow {
            let cn = env.comp.map_or_else(|| "the component".to_string(), |c| f.components[c.idx()].name.clone());
            format!(
                "; an arrow given as a value runs later, as a function of {cn}, so it cannot read a handler's locals or parameters, nor a delegate's index, model or modelData"
            )
        } else {
            did_you_mean(&e.text, &self.value_candidates(f, env))
        };
        self.d.error(e.loc, format!("unknown name '{}'{tail}", e.text));
        e.ty = Type::default();
        e.ty.clone()
    }

    /// `() => take(n)` where a value goes (dil_parser.cpp's arrow_expr()): the arrow is a
    /// function of the component, which runs later and outside the place it is written, so
    /// it has no closure. A name its body reads that is a local or a parameter here, or a
    /// role of a repeated block around here (index, modelData, model, the block's
    /// variables), is refused (dilc review 2026-10-21, user's decision: refuse clearly).
    pub fn arrow_captures(&mut self, f: &File, at: &Expr, env: &Env) {
        let Some(ci) = env.comp else { return };
        let comp = &f.components[ci.idx()];
        let Some(fn_) = comp.funcs.iter().rev().find(|x| x.name == at.text) else { return };
        // What the place it is written has in scope that the component lacks.
        let mut here: BTreeMap<String, String> = BTreeMap::new(); // name -> what it is
        if let Some(s) = env.scope {
            for l in &self.scratch.scopes[s] {
                here.insert(l.0.clone(), "local".into());
            }
        }
        if let Some(ps) = &env.params {
            for p in ps.iter() {
                here.insert(p.name.clone(), "parameter".into());
            }
        }
        let mut r = env.elem.and_then(|x| f.elem(x).owning_repeat);
        while let Some(x) = r {
            let re = f.elem(x);
            if !re.repeat_var.is_empty() && !re.repeat_var_made {
                here.entry(re.repeat_var.clone()).or_insert_with(|| "block variable".into());
            }
            if !re.repeat_row.is_empty() {
                here.entry(re.repeat_row.clone()).or_insert_with(|| "block variable".into());
            }
            if re.repeat_element || re.in_view {
                for n in ["index", "model", "modelData"] {
                    here.entry(n.into()).or_insert_with(|| "delegate role".into());
                }
            }
            r = re.owning_repeat;
        }
        // ...and a property of the element it is written on, or of one around it, which an
        // unqualified name there reads (enclosing_owner()) and the component's function
        // would read on the root instead (dilc review 2026-10-21b #5). The root's own are
        // the component's: the same.
        let root = comp.root;
        let elem_owner = |n: &str| -> Option<ElemId> {
            let mut el = env.elem;
            while let Some(x) = el {
                if Some(x) == root {
                    break;
                }
                let xe = f.elem(x);
                // A `property` declared on it, lowered to a component property of another
                // name (local_props), whatever block it is in.
                if xe.local_props.contains_key(n) {
                    return Some(x);
                }
                if Some(x) != env.elem && (xe.owning_repeat != env.elem.and_then(|y| f.elem(y).owning_repeat) || xe.pseudo) {
                    break;
                }
                let has = if xe.instance_of.is_some() { instance_prop(f, xe, n).is_some() } else { readable_name(f, xe, n) };
                if has {
                    return Some(x);
                }
                el = xe.parent;
            }
            None
        };
        // The arrow's own names: its parameters, and the let and for variables of the
        // blocks around a read, as JavaScript scopes them (#6: a let in an inner block is
        // not the arrow's after that block).
        struct Walk<'w, 's, 'a> {
            sema: &'s mut Sema<'a>,
            f: &'w File,
            env: &'w Env,
            comp_name: String,
            here: BTreeMap<String, String>,
            own: Vec<BTreeSet<String>>,
            said: BTreeSet<String>,
            elem_owner: &'w dyn Fn(&str) -> Option<ElemId>,
        }
        impl Walk<'_, '_, '_> {
            fn is_own(&self, n: &str) -> bool {
                self.own.iter().any(|s| s.contains(n))
            }
            fn block(&mut self, b: &Block) {
                self.own.push(BTreeSet::new());
                for s in b {
                    self.expr(s.target.as_deref());
                    self.expr(s.value.as_deref());
                    self.expr(s.end.as_deref());
                    if s.kind == StmtKind::Let {
                        self.own.last_mut().expect("pushed").insert(s.name.clone());
                    }
                    if s.kind == StmtKind::For {
                        // the variable is the loop's
                        self.own.push(BTreeSet::from([s.name.clone()]));
                        self.block(&s.body);
                        self.own.pop();
                    } else {
                        self.block(&s.body);
                    }
                    self.block(&s.else_body);
                }
                self.own.pop();
            }
            fn expr(&mut self, x: Option<&Expr>) {
                let Some(x) = x else { return };
                if x.kind == ExprKind::Ident && !self.is_own(&x.text) && !self.said.contains(&x.text) && !self.sema.said_at(x.loc) {
                    let f = self.f;
                    let what = if let Some(w) = self.here.get(&x.text) {
                        w.clone()
                    } else if let Some(el) = (self.elem_owner)(&x.text) {
                        let e = f.elem(el);
                        format!("{}'s property", if e.id.is_empty() || e.made_id { &e.kind } else { &e.id })
                    } else if let Some(br) = block_prop_owner(f, self.env.elem, &x.text) {
                        // A `property` on the root of a block around it: each copy's own,
                        // which the handler reads (dilc review 2026-10-21c #2).
                        let e = f.elem(br);
                        format!("{}'s property (one per copy)", if e.id.is_empty() || e.made_id { &e.kind } else { &e.id })
                    } else {
                        String::new()
                    };
                    if !what.is_empty() {
                        self.said.insert(x.text.clone());
                        self.sema.d.error(
                            x.loc,
                            format!(
                                "an arrow given as a value runs later, as a function of {0}, so it cannot read the {what} '{1}' of the place it is written (DIL has no closures); keep the value in a property, or call a function of {0} with it now",
                                self.comp_name, x.text
                            ),
                        );
                    }
                }
                self.expr(x.object.as_deref());
                for y in &x.a {
                    self.expr(Some(y));
                }
                for p in &x.parts {
                    self.expr(p.expr.as_deref());
                }
                if let Some(b) = &x.block {
                    let stmts = b.borrow().stmts.clone();
                    self.block(&stmts);
                }
            }
        }
        let mut w = Walk {
            sema: self,
            f,
            env,
            comp_name: comp.name.clone(),
            here,
            own: vec![fn_.params.iter().map(|p| p.name.clone()).collect()],
            said: BTreeSet::new(),
            elem_owner: &elem_owner,
        };
        w.block(&fn_.body.stmts);
    }

    /// The innermost element around env.elem -- past env.elem itself, whose own names are
    /// asked first -- that has a property called `n`, within the same repeated block:
    /// where is found a name nothing nearer declares.
    pub fn enclosing_owner(&self, f: &File, env: &Env, n: &str) -> Option<ElemId> {
        let me = env.elem?;
        if n.is_empty() {
            return None;
        }
        let mut el = f.elem(me).parent;
        while let Some(x) = el {
            let xe = f.elem(x);
            if xe.owning_repeat != f.elem(me).owning_repeat || xe.pseudo {
                break;
            }
            let has = if xe.instance_of.is_some() { instance_prop(f, xe, n).is_some() } else { readable_name(f, xe, n) };
            if has {
                return Some(x);
            }
            el = xe.parent;
        }
        None
    }

    /// `n` becomes `<owner's id>.n`, the owner given an id of dilc's own when it has none.
    pub fn scope_to(&mut self, f: &mut File, e: &mut Expr, owner: ElemId) {
        if f.elem(owner).id.is_empty() {
            self.scope_ids += 1;
            let o = f.elem_mut(owner);
            o.id = format!("dilScope{}", self.scope_ids);
            bump_id_generation();
            o.made_id = true;
        }
        let mut obj = Expr::new(ExprKind::Ident, e.loc);
        obj.text = f.elem(owner).id.clone();
        e.kind = ExprKind::Member;
        e.a.clear();
        e.a.push(obj);
    }

    pub fn component_prop(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, name: &str) -> bool {
        let Some(c) = env.comp else { return false };
        // Not a loop: the first property of that name (prop_slot_of()).
        let Some(i) = self.find_prop(f, c, name) else { return false };
        let p = &f.components[c.idx()].props[i];
        // An alias reads straight through, so a binding on it depends on exactly what it
        // would have depended on written out in full.
        if p.is_alias {
            let (ae, ap) = (p.alias_elem, p.alias_prop.clone());
            return ae.is_some_and(|ae| self.read_element(f, e, ae, &ap, env));
        }
        e.r#ref = Ref::Prop;
        e.prop_index = i as i32;
        // A grouped property is written with a dot and is one flat property underneath,
        // which is what its storage is called.
        e.text = p.name.clone();
        let (slot, ty) = (p.slot, p.ty.clone());
        if let Some(at) = env.slot {
            self.slot_mut(at).deps.push(slot);
        }
        e.ty = ty;
        true
    }

    /// note_global_read(): a global property a global's binding reads, each once.
    pub fn note_global_read(&mut self, env: &Env, g: GlobalId, prop: i32) {
        let Some(r) = env.global_reads else { return };
        let v = &mut self.scratch.global_reads[r];
        if !v.iter().any(|x| x.0 == g && x.1 == prop) {
            v.push((g, prop));
        }
    }
}
