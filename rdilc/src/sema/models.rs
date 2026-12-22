//! Repeater and ListModel (dil_sema.cpp 12140..12550): model_of_block(), row_read(),
//! row_member(), list_model_value(), model_rev_deps(), model_count(), model_get(),
//! list_model_method(), list_model_shape(); with reads() (16834). row_slot() and
//! row_block() are in views.rs, find_block() in member.rs.

use super::declare::{find_field, struct_decl, struct_type};
use super::did_you_mean::did_you_mean;
use super::env::Env;
use super::info::Slot;
use super::members::comp_prop;
use super::methods::param;
use super::run::Sema;
use super::views::row_block;
use crate::ast::*;
use crate::parser::type_name;
use std::collections::BTreeSet;

/// Whether a slot recorded any read.
pub fn reads(s: &Slot) -> bool {
    !s.deps.is_empty()
        || !s.geo_reads.is_empty()
        || !s.prop_reads.is_empty()
        || !s.implicit_reads.is_empty()
        || !s.enabled_reads.is_empty()
        || !s.shown_reads.is_empty()
        || !s.poll_reads.is_empty()
        || !s.through_reads.is_empty()
}

/// The revisions behind a model value: each model<T> property and each ListModel it can
/// be.
pub fn model_rev_deps(f: &File, x: &Expr, env: &Env, out: &mut Vec<i32>) {
    if x.r#ref == Ref::Prop
        && x.prop_index >= 0
        && let Some(c) = env.comp
        && f.components[c.idx()].props[x.prop_index as usize].rev_slot >= 0
    {
        out.push(f.components[c.idx()].props[x.prop_index as usize].rev_slot);
    }
    if x.r#ref == Ref::ModelElem
        && let Some(e) = x.ref_elem
        && f.elem(e).list_rev_slot >= 0
    {
        out.push(f.elem(e).list_rev_slot);
    }
    for a in &x.a {
        model_rev_deps(f, a, env, out);
    }
}

impl Sema<'_> {
    /// What a block's model is, once its expression has been checked into the Env's slot:
    /// an int is a count; a component's list<T> property is followed exactly, since every
    /// statement that changes it is here to say how; any other list is copied and started
    /// again when it changes; a model value -- a model<T> property, a ListModel -- is
    /// followed through its notices.
    pub fn model_of_block(&mut self, f: &mut File, rep: ElemId, env: &mut Env) {
        let mut m = f.elem_mut(rep).repeat_model.take().expect("a block's model");
        let t = self.check(f, &mut m, env, Type::default());
        self.reject_percent(&m);
        let (mref, mpi, mref_elem, mloc) = (m.r#ref, m.prop_index, m.ref_elem, m.loc);
        f.elem_mut(rep).repeat_model = Some(m);

        if t.kind == TypeKind::Unknown {
            return;
        }
        if t.kind == TypeKind::Int {
            let r = f.elem_mut(rep);
            r.model_kind = b'i';
            r.row_type = Type::of(TypeKind::Int);
            return;
        }
        if t.kind == TypeKind::List
            && let Some(el) = t.elem.as_deref()
        {
            f.elem_mut(rep).row_type = el.clone();
            let p = match env.comp {
                Some(c) if mref == Ref::Prop && mpi >= 0 => Some((c, mpi as usize)),
                _ => None,
            };
            if let Some((c, pi)) = p
                && !f.components[c.idx()].props[pi].is_alias
            {
                let r = f.elem_mut(rep);
                r.model_kind = b'l';
                r.list_prop = Some(comp_prop(c, pi));
                f.components[c.idx()].props[pi].as_model = true;
                // The property's own writes say exactly what changed; the count is dirtied
                // when those are applied, not by every write.
                if let Some(at) = env.slot {
                    let s = self.slot_mut(at);
                    s.deps.clear();
                    s.geo_reads.clear();
                    s.prop_reads.clear();
                }
            } else {
                f.elem_mut(rep).model_kind = b'v';
            }
            return;
        }
        if t.kind == TypeKind::Model
            && let Some(el) = t.elem.as_deref()
        {
            let r = f.elem_mut(rep);
            r.model_kind = b'm';
            r.row_type = el.clone();
            if mref == Ref::ModelElem
                && let Some(re) = mref_elem
                && f.elem(re).kind == "DelegateModel"
            {
                f.elem_mut(rep).dm_model = Some(re);
            }
            return;
        }
        // A table<T> is followed as a model is, a row at a time, and each copy reads its
        // cell.
        if t.kind == TypeKind::Table
            && let Some(el) = t.elem.as_deref()
        {
            let r = f.elem(rep);
            if !r.in_view || r.parent.is_none_or(|p| f.elem(p).kind != "TableView") {
                self.d.error(mloc, format!("a {} is a TableView's model", type_name(&t)));
                return;
            }
            let r = f.elem_mut(rep);
            r.model_kind = b'm';
            r.row_type = el.clone();
            r.table_cells = true;
            return;
        }
        self.d.error(mloc, format!("a repeated block runs over a model: an int, a list, a ListModel or a model<T>, not {}", type_name(&t)));
    }

    /// A read of a block's row, whole: `c`, `modelData`. For an int model the row is the
    /// index.
    pub fn row_read(&mut self, f: &mut File, e: &mut Expr, rep: ElemId, env: &mut Env) -> Type {
        let mk = f.elem(rep).model_kind;
        if mk == b'i' || mk == b'r' {
            e.r#ref = Ref::RepeatVar;
            e.ref_elem = Some(rep);
            let ris = f.elem(rep).repeat_index_slot;
            if let Some(at) = env.slot
                && ris >= 0
            {
                self.slot_mut(at).deps.push(ris);
            }
            e.ty = Type::of(TypeKind::Int);
            return e.ty.clone();
        }
        e.r#ref = Ref::ModelRow;
        e.ref_elem = Some(rep);
        if let Some(at) = env.slot
            && env.info
        {
            let s = self.row_slot(f, rep, -1);
            self.slot_mut(at).deps.push(s);
        }
        e.ty = f.elem(rep).row_type.clone();
        e.ty.clone()
    }

    /// `c.name` or `model.name`: one field of the row, which a change to that field alone
    /// recomputes. `model.index` and `model.modelData` are the other two names.
    pub fn row_member(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> bool {
        let base = &e.a[0];
        if base.kind != ExprKind::Ident || self.is_local_or_param(env, &base.text) {
            return false;
        }
        let btext = base.text.clone();
        let Some(rep) = row_block(f, env.elem, &btext) else { return false };
        let counted_model = f.elem(rep).repeat_element && btext == "model" && f.elem(rep).repeat_row != "model";

        // `model.display` in a table's delegate.
        if counted_model && e.text == "display" && self.table_block(f, env.elem) == Some(rep) {
            self.table_cell_read(f, e, rep, env);
            return true;
        }

        if counted_model && e.text == "index" {
            e.r#ref = Ref::RepeatVar;
            e.ref_elem = Some(rep);
            let ris = f.elem(rep).repeat_index_slot;
            if let Some(at) = env.slot
                && ris >= 0
            {
                self.slot_mut(at).deps.push(ris);
            }
            e.ty = Type::of(TypeKind::Int);
            return true;
        }
        if counted_model && e.text == "modelData" {
            self.row_read(f, e, rep, env);
            return true;
        }

        let rt = f.elem(rep).row_type.clone();
        if rt.kind == TypeKind::Unknown {
            e.ty = Type::default(); // the model was already reported
            return true;
        }
        if rt.kind == TypeKind::Struct
            && let Some(st) = rt.st
        {
            if let Some(i) = struct_decl(f, st).fields.iter().position(|fd| fd.name == e.text) {
                let fty = struct_decl(f, st).fields[i].ty.clone();
                let b = &mut e.a[0];
                b.r#ref = Ref::ModelRow;
                b.ref_elem = Some(rep);
                b.ty = rt.clone();
                e.r#ref = Ref::Field;
                e.field = Some(FieldRef { st, index: i as u32 });
                if let Some(at) = env.slot
                    && env.info
                {
                    let s = self.row_slot(f, rep, i as i32);
                    self.slot_mut(at).deps.push(s);
                }
                e.ty = fty;
                return true;
            }
            self.d.error(e.loc, format!("a row of this model is a {}, which has no field '{}'", rt.name, e.text));
            e.ty = Type::default();
            return true;
        }
        if counted_model {
            self.d.error(e.loc, format!("this model's rows are single values, so `model` has index and modelData, not '{}'", e.text));
            e.ty = Type::default();
            return true;
        }
        false // a value's member, as `c.length` on a string row
    }

    /// A ListModel named as a value: what a Repeater's model or a count reads.
    pub fn list_model_value(&mut self, f: &mut File, e: &mut Expr, lm: ElemId, _env: &mut Env) -> Type {
        e.r#ref = Ref::ModelElem;
        e.ref_elem = Some(lm);
        e.ty = match f.elem(lm).row_struct {
            Some(st) => Type::model_of(struct_type(f, st)),
            None => Type::default(),
        };
        e.ty.clone()
    }

    /// `m.count`, with `m` checked already: as many rows as it has now.
    pub fn model_count(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        e.r#ref = Ref::ModelCount;
        let mut revs = Vec::new();
        model_rev_deps(f, &e.a[0], env, &mut revs);
        if revs.is_empty() && e.a[0].ty.kind == TypeKind::Model {
            self.d.error(e.loc, "a count is read from a model<T> property or a ListModel of this component, whose changes it can hear");
            e.ty = Type::default();
            return e.ty.clone();
        }
        if let Some(at) = env.slot {
            self.slot_mut(at).deps.extend(revs);
        }
        e.ty = Type::of(TypeKind::Int);
        e.ty.clone()
    }

    /// `m.get(i)`: row i, or a default row when there is none.
    pub fn model_get(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, row: &Type) -> Type {
        e.callee = Callee::ModelMethod;
        let ps = vec![param("index", Type::of(TypeKind::Int))];
        self.check_args(f, e, env, Some(&ps));
        let mut revs = Vec::new();
        model_rev_deps(f, e.object.as_deref().expect("a model"), env, &mut revs);
        if revs.is_empty() {
            self.d.error(e.loc, "get(i) reads a model<T> property or a ListModel of this component");
            e.ty = Type::default();
            return e.ty.clone();
        }
        if let Some(at) = env.slot {
            self.slot_mut(at).deps.extend(revs);
        }
        e.ty = row.clone();
        e.ty.clone()
    }

    /// A ListModel's methods: typed by its rows. Everything but get() changes it, so
    /// only a handler may call them.
    pub fn list_model_method(&mut self, f: &mut File, e: &mut Expr, lm: ElemId, env: &mut Env) -> Type {
        if let Some(mut o) = e.object.take() {
            self.list_model_value(f, &mut o, lm, env);
            e.object = Some(o);
        }
        e.ref_elem = Some(lm);
        let Some(st) = f.elem(lm).row_struct else {
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        };
        let row = struct_type(f, st);
        if e.text == "get" {
            return self.model_get(f, e, env, &row);
        }

        e.callee = Callee::ModelMethod;
        let int = || Type::of(TypeKind::Int);
        let mut ps = Vec::new();
        let m = e.text.clone();
        let lmid = f.elem(lm).id.clone();
        match m.as_str() {
            "append" => ps.push(param("row", row)),
            "insert" | "set" => ps.extend([param("index", int()), param("row", row)]),
            "remove" => {
                ps.push(param("index", int()));
                if e.a.len() > 1 {
                    ps.push(param("count", int()));
                }
            }
            "move" => {
                ps.extend([param("from", int()), param("to", int())]);
                if e.a.len() > 2 {
                    ps.push(param("count", int()));
                }
            }
            "setProperty" => {
                // (index, "role", value): the role is a name dilc reads now, and the value is
                // typed by it.
                ps.extend([param("index", int()), param("role", Type::of(TypeKind::String))]);
                let mut value = Type::default();
                if e.a.len() == 3 && e.a[1].kind == ExprKind::StringLit && e.a[1].op.is_empty() {
                    let role = e.a[1].text.clone();
                    match struct_decl(f, st).fields.iter().position(|fd| fd.name == role) {
                        Some(i) => {
                            e.field = Some(FieldRef { st, index: i as u32 });
                            value = struct_decl(f, st).fields[i].ty.clone();
                        }
                        None => self.d.error(e.a[1].loc, format!("'{lmid}' has no role '{role}'")),
                    }
                } else if e.a.len() == 3 {
                    self.d.error(e.a[1].loc, "setProperty names its role as a literal, as in setProperty(0, \"cost\", 3)");
                }
                ps.push(param("value", value));
            }
            "clear" => {}
            _ => {
                self.d.error(e.loc, format!("a ListModel has append, insert, remove, move, set, setProperty, clear and get; not '{m}'"));
                self.check_args(f, e, env, None);
                e.ty = Type::default();
                return e.ty.clone();
            }
        }
        self.check_args(f, e, env, Some(&ps));

        f.elem_mut(lm).list_mutated = true;
        if env.fn_ >= 0 {
            self.wrote(env, &format!("changes '{lmid}'"));
        } else if env.slot.is_some() {
            self.d.error(e.loc, format!("a binding cannot change '{lmid}'; do it from a handler"));
        }
        e.ty = Type::of(TypeKind::Void);
        e.ty.clone()
    }

    /// A ListModel as the component sees it: the struct its rows are, and the rows it starts
    /// with, each value checked against its role.
    pub fn list_model_shape(&mut self, f: &mut File, c: CompId, lm: ElemId) {
        let rsn = f.elem(lm).row_struct_name.clone();
        let rs = self.decl.structs.get(&rsn).copied();
        f.elem_mut(lm).row_struct = rs;

        let el = f.elem(lm);
        for a in &el.props {
            if a.name != "rowType" {
                self.d.error(a.loc, format!("a ListModel holds ListElements and may name its rows' struct (rowType); '{}' is not something it takes", a.name));
            }
        }
        if rs.is_none() && super::elements::find_assignment(el, "rowType").is_some() {
            self.d.error(el.loc, format!("rowType: '{rsn}' is not a struct of this file or of what it imports"));
        }
        for h in &el.handlers {
            self.d.error(h.loc, format!("a ListModel has no handler '{}'", h.name));
        }

        for ch in f.elem(lm).children.clone() {
            if f.elem(ch).kind != "ListElement" {
                self.d.error(f.elem(ch).loc, format!("a ListModel holds ListElements, not a {}", f.elem(ch).kind));
                continue;
            }
            let Some(st) = rs else { continue };
            for k in 0..f.elem(ch).props.len() {
                let a = &f.elem(ch).props[k];
                if a.value.is_none() {
                    continue;
                }
                let (aname, aloc) = (a.name.clone(), a.loc);
                let sd = struct_decl(f, st);
                let Some(fd) = find_field(sd, &aname).cloned() else {
                    // rowType's struct: a role it lacks would be dropped.
                    let names: Vec<String> = sd.fields.iter().map(|x| x.name.clone()).collect();
                    let m = format!("'{aname}' is not a field of {}{}", sd.name, did_you_mean(&aname, &names));
                    self.d.error(aloc, m);
                    continue;
                };
                // dTr("Apple") is a literal too: translated when the rows are
                // made. Checked with no slot, so it asks for no language slot (nothing follows
                // it), and reads nothing.
                let v = a.value.as_deref().expect("checked");
                let tr = v.kind == ExprKind::Call && v.object.is_none() && v.qual.is_empty() && matches!(v.text.as_str(), "dTr" | "dTranslate" | "DT_NOOP" | "DT_TRANSLATE_NOOP");
                let lits = tr && v.a.iter().all(|x| (x.kind == ExprKind::StringLit && x.op.is_empty()) || x.kind == ExprKind::Number);
                let mut env = Env { comp: Some(c), info: true, ..Env::default() };
                let tmp = if lits { None } else { Some(self.scratch.sink()) };
                env.slot = tmp;
                let mut v = f.elem_mut(ch).props[k].value.take().expect("checked");
                let got = self.check_assign(f, &mut v, &mut env, &fd.ty);
                self.require_assignable(f, &got, &fd.ty, v.loc, &format!("'{aname}'"));
                let vloc = v.loc;
                f.elem_mut(ch).props[k].value = Some(v);
                if let Some(t) = tmp
                    && reads(self.slot_ref(t))
                {
                    self.d.error(vloc, "a ListElement's values are literals");
                }
            }
            let mut given = BTreeSet::new();
            for a in &f.elem(ch).props {
                if !given.insert(a.name.clone()) {
                    self.d.error(a.loc, format!("'{}' is given twice in one ListElement", a.name));
                }
            }
        }
    }
}
