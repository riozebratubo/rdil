//! DelegateModel (dil_sema.cpp 13998..14628): delegate_group(), group_named(),
//! groups_listed(), delegate_model(), delegate_item_type(), dm_view_block(), group_ref(),
//! resolve_dm(), group_deps(), group_member(), group_method(), dm_block(),
//! attached_group(), attached_listed(), delegate_attached(), sort_filter_value().

use super::blocks::num_lit;
use super::builtins::DM_ITEM_BASE;
use super::declare::struct_decl;
use super::env::Env;
use super::lookup::find_id;
use super::members::comp_prop;
use super::methods::param;
use super::read_element::copy_handle_type;
use super::run::Sema;
use crate::ast::*;
use crate::parser::type_name;

/// persistedItems: a group every DelegateModel has, on the last bit, whose rows'
/// delegates a view keeps when they leave it.
pub const PERSISTED_BIT: i32 = 31;

/// A group of `dm` by name: 0 for items, -1 for none.
pub fn group_named(f: &File, dm: ElemId, n: &str) -> i32 {
    match n {
        "items" => 0,
        "persistedItems" => PERSISTED_BIT,
        _ => f.elem(dm).dm_groups.iter().find(|&&g| f.elem(g).dm_name == n).map_or(-1, |&g| f.elem(g).dm_bit),
    }
}

pub fn groups_listed(f: &File, dm: ElemId) -> String {
    let mut s = "; it has items".to_string();
    for &g in &f.elem(dm).dm_groups {
        s += &format!(", {}", f.elem(g).dm_name);
    }
    s + " and persistedItems"
}

/// The block a view makes of a DelegateModel's rows, for create().
pub fn dm_view_block(f: &File, repeats: &[ElemId], dm: ElemId) -> Option<ElemId> {
    repeats.iter().copied().find(|&r| f.elem(r).dm_model == Some(dm))
}

/// The block around `at` whose model is a DelegateModel.
pub fn dm_block(f: &File, at: Option<ElemId>) -> Option<ElemId> {
    let mut r = at.and_then(|x| f.elem(x).owning_repeat);
    while let Some(x) = r {
        if f.elem(x).dm_model.is_some() {
            return Some(x);
        }
        r = f.elem(x).owning_repeat;
    }
    None
}

/// A group's name with its first letter upper-cased, as in inSelected.
fn cap(n: &str) -> String {
    let mut c = n.to_string();
    if let Some(first) = c.get_mut(0..1)
        && first.as_bytes()[0].is_ascii_lowercase()
    {
        first.make_ascii_uppercase();
    }
    c
}

/// Every group of `dm`, items and persistedItems included, with its bit.
fn all_groups(f: &File, dm: ElemId) -> Vec<(String, i32)> {
    let mut gs = vec![("items".to_string(), 0)];
    for &g in &f.elem(dm).dm_groups {
        gs.push((f.elem(g).dm_name.clone(), f.elem(g).dm_bit));
    }
    gs.push(("persistedItems".into(), PERSISTED_BIT));
    gs
}

/// `inSelected` or `selectedIndex`: which group, and 'i' or 'x'.
pub fn attached_group(f: &File, dm: ElemId, n: &str) -> Option<(i32, u8)> {
    for (name, bit) in all_groups(f, dm) {
        if n == format!("in{}", cap(&name)) {
            return Some((bit, b'i'));
        }
        if n == format!("{name}Index") {
            return Some((bit, b'x'));
        }
    }
    None
}

pub fn attached_listed(f: &File, dm: ElemId) -> String {
    let mut s = "inItems, itemsIndex, inPersistedItems, persistedItemsIndex".to_string();
    for &g in &f.elem(dm).dm_groups {
        let n = &f.elem(g).dm_name;
        s += &format!(", in{}, {n}Index", cap(n));
    }
    s
}

impl Sema<'_> {
    pub fn delegate_group(&mut self, f: &mut File, dm: ElemId, g: ElemId) {
        let gx = f.elem(g);
        let (mut name, mut incl) = (None, None);
        for (i, x) in gx.props.iter().enumerate() {
            match x.name.as_str() {
                "name" => name = Some(i),
                "includeByDefault" => incl = Some(i),
                _ => self.d.error(x.loc, format!("a DelegateModelGroup takes a name and includeByDefault; not '{}'", x.name)),
            }
        }
        for hd in &gx.handlers {
            if hd.name != "onChanged" {
                self.d.error(hd.loc, format!("a DelegateModelGroup has one handler, onChanged; not '{}'", hd.name));
            }
        }
        for &ch in &gx.children {
            self.d.error(f.elem(ch).loc, "a DelegateModelGroup holds no elements");
        }
        let nv = name.and_then(|i| gx.props[i].value.as_deref()).filter(|v| v.kind == ExprKind::StringLit && v.op.is_empty());
        let Some(nv) = nv else {
            let at = name.map_or(gx.loc, |i| gx.props[i].loc);
            self.d.error(at, "a DelegateModelGroup's name is a literal, as in name: \"selected\"");
            return;
        };
        let (n, nloc) = (nv.text.clone(), nv.loc);
        let b = n.as_bytes();
        let word = !b.is_empty() && !b[0].is_ascii_digit() && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_');
        if !word {
            self.d.error(nloc, format!("a group's name is a name, as DelegateModel.in<Name> reads it; not '{n}'"));
            return;
        }
        // The rule: a group's name starts with a lowercase letter, so "selected" and
        // "Selected" (or "Items") cannot both read as DelegateModel.inSelected (inItems).
        if !b[0].is_ascii_lowercase() {
            self.d.error(nloc, format!("a group's name starts with a lowercase letter; not '{n}'"));
            return;
        }
        if n == "items" || n == "persistedItems" {
            self.d.error(nloc, format!("'{n}' is DelegateModel's own; name the group something else"));
            return;
        }
        if group_named(f, dm, &n) >= 0 {
            self.d.error(nloc, format!("'{}' has two groups named '{n}'", f.elem(dm).id));
            return;
        }
        if f.elem(dm).dm_groups.len() >= 30 {
            self.d.error(gx.loc, "a DelegateModel has at most 30 groups besides items and persistedItems");
            return;
        }
        let bit = f.elem(dm).dm_groups.len() as i32 + 1;
        let iv = incl.and_then(|i| gx.props[i].value.as_deref()).map(|v| (v.kind, v.bval, v.loc));
        let gm = f.elem_mut(g);
        gm.dm_name = n;
        gm.dm_bit = bit;
        f.elem_mut(dm).dm_groups.push(g);
        if let Some((k, bval, vloc)) = iv {
            if k != ExprKind::BoolLit {
                self.d.error(vloc, "includeByDefault is a literal: true or false");
            } else if bval {
                f.elem_mut(dm).dm_defaults |= 1u32 << bit;
            }
        }
    }

    /// A DelegateModel's model and filterOnGroup, checked once, before anything reads it.
    /// Its groups were numbered with the elements.
    pub fn delegate_model(&mut self, f: &mut File, c: CompId, dm: ElemId) {
        let ci = c.idx();
        if f.elem(dm).sf_state == 2 {
            return;
        }
        if f.elem(dm).sf_state == 1 {
            self.d.error(f.elem(dm).loc, format!("'{}' is its own model", f.elem(dm).id));
            return;
        }
        f.elem_mut(dm).sf_state = 1;
        let (mut model, mut filter, mut root) = (None, None, None);
        for (i, x) in f.elem(dm).props.iter().enumerate() {
            match x.name.as_str() {
                "model" => model = Some(i),
                "filterOnGroup" => filter = Some(i),
                "rootIndex" => root = Some(i),
                "delegate" => self.d.error(x.loc, "'delegate' takes an element, as in delegate: Text { }, or the id of a Component written in this component"),
                _ => self.d.error(x.loc, format!("a DelegateModel takes model, delegate, groups, filterOnGroup and rootIndex; not '{}'", x.name)),
            }
        }
        for hd in &f.elem(dm).handlers {
            self.d.error(hd.loc, "a DelegateModel has no handlers");
        }

        let parent = f.elem(dm).parent;
        let mut env = Env { comp: Some(c), info: true, elem: parent, ..Env::default() };
        let id = f.elem(dm).id.clone();

        match model.filter(|&i| f.elem(dm).props[i].value.is_some()) {
            None => self.d.error(f.elem(dm).loc, "a DelegateModel needs a model: a model<T>, a ListModel, a list property or a SortFilterModel"),
            Some(mi) => {
                let sink = self.scratch.sink();
                env.slot = Some(sink);
                let mut v = f.elem_mut(dm).props[mi].value.take().expect("checked");
                let t = self.check(f, &mut v, &mut env, Type::default());
                let (vref, vpi, vloc) = (v.r#ref, v.prop_index, v.loc);
                f.elem_mut(dm).props[mi].value = Some(v);
                if t.kind == TypeKind::Model
                    && let Some(el) = t.elem.as_deref()
                {
                    f.elem_mut(dm).sf_row = el.clone();
                }
                // A tree: the children of rootIndex (the top's when it is not given).
                else if t.kind == TypeKind::Tree
                    && let Some(el) = t.elem.as_deref()
                {
                    let x = f.elem_mut(dm);
                    x.sf_row = el.clone();
                    x.dm_tree = true;
                } else if t.kind == TypeKind::List
                    && let Some(el) = t.elem.as_deref()
                    && vref == Ref::Prop
                    && vpi >= 0
                {
                    f.components[ci].props[vpi as usize].as_model = true;
                    let x = f.elem_mut(dm);
                    x.sf_list = Some(comp_prop(c, vpi as usize));
                    x.sf_row = el.clone();
                } else if t.kind != TypeKind::Unknown {
                    self.d.error(vloc, format!("a DelegateModel's model is a model<T>, a tree<T>, a ListModel, a list property or a SortFilterModel, not {}", type_name(&t)));
                }
                let deps = self.scratch.take_sink(sink).deps;
                let s0 = f.elem(dm).sf_slot[0] as usize;
                self.info_mut().slots[s0].deps = deps;
            }
        }

        if let Some(fi) = filter
            && let Some(mut v) = f.elem_mut(dm).props[fi].value.take()
        {
            let sink = self.scratch.sink();
            env.slot = Some(sink);
            let t = self.check(f, &mut v, &mut env, Type::of(TypeKind::String));
            self.require_assignable(f, &t, &Type::of(TypeKind::String), v.loc, "'filterOnGroup'");
            if v.kind == ExprKind::StringLit && v.op.is_empty() {
                let g = group_named(f, dm, &v.text);
                f.elem_mut(dm).dm_filter = g;
                if g < 0 {
                    let m = format!("'{id}' has no group '{}'{}", v.text, groups_listed(f, dm));
                    self.d.error(v.loc, m);
                    f.elem_mut(dm).dm_filter = 0;
                }
            } else {
                f.elem_mut(dm).dm_filter = -2;
            }
            f.elem_mut(dm).props[fi].value = Some(v);
            let deps = self.scratch.take_sink(sink).deps;
            let s1 = f.elem(dm).sf_slot[1] as usize;
            self.info_mut().slots[s1].deps = deps;
        }

        // rootIndex: a node's path, as modelIndex() gives one -- for a tree.
        if let Some(ri) = root
            && let Some(mut v) = f.elem_mut(dm).props[ri].value.take()
        {
            let sink = self.scratch.sink();
            env.slot = Some(sink);
            let want = Type::list_of(Type::of(TypeKind::Int));
            let t = self.check(f, &mut v, &mut env, want.clone());
            self.require_assignable(f, &t, &want, v.loc, "'rootIndex'");
            f.elem_mut(dm).props[ri].value = Some(v);
            if !f.elem(dm).dm_tree {
                let rloc = f.elem(dm).props[ri].loc;
                self.d.error(rloc, format!("rootIndex picks a node of a tree<T> model; '{id}' is not over one"));
            }
            let deps = self.scratch.take_sink(sink).deps;
            let rs = f.elem(dm).dm_root_slot;
            if rs >= 0 {
                self.info_mut().slots[rs as usize].deps = deps;
            }
        }
        f.elem_mut(dm).sf_state = 2;
    }

    /// What a DelegateModelGroup's get(i) gives: the item object as
    /// dil::DelegateItem<Row>, its fields named for this DelegateModel's groups. Made once
    /// per shape, kept for the emitter (File::dm_item_structs).
    pub fn delegate_item_type(&mut self, f: &mut File, dm: ElemId) -> Type {
        let cxx_of = |f: &File, t: &Type| -> String {
            match t.kind {
                TypeKind::Struct => t.st.map_or_else(|| t.name.clone(), |st| struct_decl(f, st).cxx.clone()),
                TypeKind::Int => "int".into(),
                TypeKind::Real => "double".into(),
                TypeKind::Bool => "bool".into(),
                TypeKind::String => "std::string".into(),
                TypeKind::Color => "dil::Color".into(),
                _ => "int".into(),
            }
        };
        let gs = all_groups(f, dm);
        let row = f.elem(dm).sf_row.clone();
        let mut shape = cxx_of(f, &row);
        for (n, b) in &gs {
            shape += &format!("|{n}={b}");
        }
        if let Some(&id) = self.dm_by_shape.get(&shape) {
            return super::declare::struct_type(f, id);
        }
        let mut sd = StructDecl { name: "DelegateItem".into(), cxx: format!("dil::DelegateItem<{}>", cxx_of(f, &row)), builtin: true, ..StructDecl::default() };
        let mut add = |n: String, ty: Type, cxx: String| sd.fields.push(FieldDecl { name: n, ty, cxx, ..FieldDecl::default() });
        add("model".into(), row, "model".into());
        add("groups".into(), Type::list_of(Type::of(TypeKind::String)), "groups".into());
        add("isUnresolved".into(), Type::of(TypeKind::Bool), "is_unresolved".into());
        for (n, b) in &gs {
            let mut c = n.clone();
            c[..1].make_ascii_uppercase();
            add(format!("in{c}"), Type::of(TypeKind::Bool), format!("in_group({b})"));
            add(format!("{n}Index"), Type::of(TypeKind::Int), format!("index_in({b})"));
        }
        let id = StructId(DM_ITEM_BASE + f.dm_item_structs.len() as u32);
        f.dm_item_structs.push(sd);
        self.dm_by_shape.insert(shape, id);
        super::declare::struct_type(f, id)
    }

    /// `selected`, a DelegateModelGroup's id, or `vm.items`: the DelegateModel and the
    /// group's bit, -1 for a group already reported.
    pub fn group_ref(&self, f: &File, x: &Expr, env: &Env) -> Option<(ElemId, i32)> {
        if !env.info {
            return None;
        }
        let info = self.current_info.as_ref()?;
        if x.kind == ExprKind::Ident && !self.is_local_or_param(env, &x.text) {
            let g = find_id(f, info, &x.text, env.elem)?;
            let gx = f.elem(g);
            let dm = gx.parent.filter(|&p| gx.kind == "DelegateModelGroup" && f.elem(p).kind == "DelegateModel")?;
            return Some((dm, gx.dm_bit));
        }
        if x.kind == ExprKind::Member && (x.text == "items" || x.text == "persistedItems") && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &x.a[0].text) {
            let m = find_id(f, info, &x.a[0].text, env.elem).filter(|&m| f.elem(m).kind == "DelegateModel")?;
            return Some((m, if x.text == "items" { 0 } else { PERSISTED_BIT }));
        }
        None
    }

    pub fn resolve_dm(&mut self, f: &mut File, dm: ElemId, env: &mut Env) {
        if let Some(c) = env.comp
            && env.info
        {
            self.delegate_model(f, c, dm);
        }
    }

    /// What a group's count and rows follow: the model's rows, and its groups.
    pub fn group_deps(&mut self, f: &mut File, dm: ElemId, env: &mut Env) {
        let Some(at) = env.slot else { return };
        let (rev, groups) = (f.elem(dm).list_rev_slot, f.elem(dm).sf_slot[2]);
        if rev >= 0 {
            self.slot_mut(at).deps.push(rev);
        }
        if groups >= 0 {
            self.slot_mut(at).deps.push(groups);
        }
    }

    /// `selected.count`.
    pub fn group_member(&mut self, f: &mut File, e: &mut Expr, dm: ElemId, bit: i32, env: &mut Env) -> Type {
        self.resolve_dm(f, dm, env);
        if e.text != "count" {
            self.d.error(e.loc, format!("a DelegateModelGroup has count, get(i), remove(i, n), addGroups, removeGroups and setGroups; not '{}'", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }
        if bit < 0 {
            e.ty = Type::default();
            return e.ty.clone();
        }
        e.r#ref = Ref::ModelCount;
        e.ref_what = b'g';
        e.ref_elem = Some(dm);
        e.group_bit = bit;
        self.group_deps(f, dm, env);
        e.ty = Type::of(TypeKind::Int);
        e.ty.clone()
    }

    /// `selected.get(i)`, `selected.remove(i, n)`, and adding, removing and setting the groups
    /// of a group's rows, named as literals.
    pub fn group_method(&mut self, f: &mut File, e: &mut Expr, dm: ElemId, bit: i32, env: &mut Env) -> Type {
        self.resolve_dm(f, dm, env);
        if bit < 0 {
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        }
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(dm);
        e.ref_what = b'G';
        e.group_bit = bit;
        let m = e.text.clone();
        let id = f.elem(dm).id.clone();
        let int = || Type::of(TypeKind::Int);
        let void = |e: &mut Expr| {
            e.ty = Type::of(TypeKind::Void);
            e.ty.clone()
        };
        // The item object: the row as `model`, its groups, where it is in each.
        if m == "get" {
            self.check_args(f, e, env, Some(&[param("index", int())]));
            self.group_deps(f, dm, env);
            e.ty = self.delegate_item_type(f, dm);
            return e.ty.clone();
        }
        let handler_only = |s: &mut Sema, e: &Expr, env: &Env| {
            if env.fn_ >= 0 {
                s.wrote(env, &format!("changes the groups of '{id}'"));
            } else if env.slot.is_some() {
                s.d.error(e.loc, format!("a binding cannot change '{id}'; do it from a handler"));
            }
        };
        let ints = |names: &[&str]| names.iter().map(|n| param(n, Type::of(TypeKind::Int))).collect::<Vec<_>>();
        // move(from, to[, count]) within the group.
        if m == "move" {
            if e.a.len() == 2 {
                e.a.push(num_lit(1.0, e.loc));
            }
            self.check_args(f, e, env, Some(&ints(&["from", "to", "count"])));
            handler_only(self, e, env);
            return void(e);
        }
        // resolve(from, to): the unresolved row at `from` gives way to the model's at `to`.
        if m == "resolve" {
            self.check_args(f, e, env, Some(&ints(&["from", "to"])));
            handler_only(self, e, env);
            return void(e);
        }
        // create(index): the delegate for the row, made now and kept, by putting
        // the row in persistedItems.
        if m == "create" {
            self.check_args(f, e, env, Some(&ints(&["index"])));
            handler_only(self, e, env);
            let blk = if env.info { dm_view_block(f, &self.info().repeats, dm) } else { None };
            let Some(blk) = blk else {
                self.d.error(e.loc, format!("create() makes the delegate of the view showing '{id}', and no ListView, GridView or Repeater shows it"));
                e.ty = Type::default();
                return e.ty.clone();
            };
            // A view inside a repeated block is one per copy: create() means the view of
            // the copy it is called from (D57).
            if let Some(outer) = f.elem(blk).owning_repeat {
                let mut at = env.elem.and_then(|x| f.elem(x).owning_repeat);
                while at.is_some_and(|a| a != outer) {
                    at = at.and_then(|a| f.elem(a).owning_repeat);
                }
                if at.is_none() {
                    self.d.error(e.loc, format!("'{id}' is shown by a view inside a repeated block, one view per copy; call create() from inside that block"));
                    e.ty = Type::default();
                    return e.ty.clone();
                }
            }
            e.ty = copy_handle_type(f, blk);
            return e.ty.clone();
        }
        // insert([index, ]row[, groups]): a row of the DelegateModel's own, unresolved, in
        // this group, items and the groups named.
        if m == "insert" {
            let mut mask = 0u32;
            if let Some(gs) = e.a.last() {
                let named = (gs.kind == ExprKind::StringLit && gs.op.is_empty()) || (gs.kind == ExprKind::ListLit && !gs.a.is_empty() && gs.a[0].kind == ExprKind::StringLit && gs.a[0].op.is_empty());
                if named && e.a.len() >= 2 {
                    let names: Vec<&Expr> = if gs.kind == ExprKind::ListLit { gs.a.iter().collect() } else { vec![gs] };
                    for x in names {
                        let b = if x.kind == ExprKind::StringLit { group_named(f, dm, &x.text) } else { -1 };
                        if b < 0 {
                            let m = format!("the groups are named as literals, of '{id}'{}", groups_listed(f, dm));
                            self.d.error(x.loc, m);
                        } else {
                            mask |= 1u32 << b;
                        }
                    }
                    e.a.pop();
                }
            }
            e.group_mask = mask;
            if e.a.len() == 1 {
                e.a.insert(0, num_lit(-1.0, e.loc)); // at the end
            }
            let row = f.elem(dm).sf_row.clone();
            self.check_args(f, e, env, Some(&[param("index", int()), param("row", row)]));
            handler_only(self, e, env);
            return void(e);
        }
        if !matches!(m.as_str(), "remove" | "addGroups" | "removeGroups" | "setGroups") {
            self.d.error(
                e.loc,
                format!(
                    "a DelegateModelGroup has count, get(i), remove(i, n), insert(i, row, groups), move(from, to, n), resolve(from, to), create(i), addGroups(i, n, groups), removeGroups(i, n, groups) and setGroups(i, n, groups); not '{m}'"
                ),
            );
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        }
        if m == "remove" {
            if bit == 0 {
                self.d.error(e.loc, "every row is in items; remove rows from the model itself");
            }
            e.group_mask = 1u32 << bit;
        } else {
            if e.a.len() < 2 || e.a.len() > 3 {
                self.d.error(e.loc, format!("'{m}' takes an index, a count and the groups, as in {m}(0, 1, \"selected\")"));
                self.check_args(f, e, env, None);
                e.ty = Type::default();
                return e.ty.clone();
            }
            let gs = e.a.last().expect("checked");
            let names: Vec<&Expr> = if gs.kind == ExprKind::ListLit { gs.a.iter().collect() } else { vec![gs] };
            let mut mask = 0u32;
            for x in names {
                if x.kind != ExprKind::StringLit || !x.op.is_empty() {
                    self.d.error(x.loc, "the groups are named as literals: \"selected\", or [\"selected\", \"shown\"]");
                    continue;
                }
                let b = group_named(f, dm, &x.text);
                if b < 0 {
                    let msg = format!("'{id}' has no group '{}'{}", x.text, groups_listed(f, dm));
                    self.d.error(x.loc, msg);
                } else if b == 0 && m == "removeGroups" {
                    self.d.error(x.loc, "every row is in items; it cannot be removed from it");
                } else {
                    mask |= 1u32 << b;
                }
            }
            e.group_mask = mask;
            e.a.pop();
        }
        if e.a.len() == 1 {
            e.a.push(num_lit(1.0, e.loc));
        }
        self.check_args(f, e, env, Some(&ints(&["index", "count"])));
        if env.fn_ >= 0 {
            self.wrote(env, &format!("changes the groups of '{id}'"));
        } else if env.slot.is_some() {
            self.d.error(e.loc, format!("a binding cannot change the groups of '{id}'; do it from a handler"));
        }
        void(e)
    }

    pub fn dm_block(&self, f: &File, at: Option<ElemId>) -> Option<ElemId> {
        dm_block(f, at)
    }

    /// (found, bit, what) of attached_group().
    pub fn attached_group(&self, f: &File, dm: ElemId, name: &str) -> (bool, i32, u8) {
        attached_group(f, dm, name).map_or((false, -1, 0), |(b, w)| (true, b, w))
    }

    /// `DelegateModel.inSelected`, `DelegateModel.selectedIndex`, in a delegate.
    pub fn delegate_attached(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        let Some(blk) = dm_block(f, env.elem) else {
            self.d.error(e.loc, format!("'DelegateModel.{}' is read in the delegate of a view whose model is a DelegateModel", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        };
        let dm = f.elem(blk).dm_model.expect("checked");
        self.resolve_dm(f, dm, env);
        let Some((bit, what)) = attached_group(f, dm, &e.text) else {
            let m = format!("a delegate of '{}' reads {}; not '{}'", f.elem(dm).id, attached_listed(f, dm), e.text);
            self.d.error(e.loc, m);
            e.ty = Type::default();
            return e.ty.clone();
        };
        let ris = f.elem(blk).repeat_index_slot;
        if let Some(at) = env.slot
            && ris >= 0
        {
            self.slot_mut(at).deps.push(ris);
        }
        self.group_deps(f, dm, env);
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::DelegateGroup;
        e.ref_elem = Some(blk);
        e.ref_what = what;
        e.group_bit = bit;
        e.ty = Type::of(if what == b'i' { TypeKind::Bool } else { TypeKind::Int });
        e.ty.clone()
    }

    /// A SortFilterModel or a DelegateModel by its id, as a value.
    pub fn sort_filter_value(&mut self, f: &mut File, e: &mut Expr, sf: ElemId, env: &mut Env) -> Type {
        if let Some(c) = env.comp
            && env.info
        {
            match f.elem(sf).kind.as_str() {
                "DelegateModel" => self.delegate_model(f, c, sf),
                "TreeRows" => self.tree_rows(f, c, sf),
                _ => self.sort_filter(f, c, sf),
            }
        }
        e.r#ref = Ref::ModelElem;
        e.ref_elem = Some(sf);
        let row = f.elem(sf).sf_row.clone();
        e.ty = if row.kind == TypeKind::Unknown { Type::default() } else { Type::model_of(row) };
        e.ty.clone()
    }
}
