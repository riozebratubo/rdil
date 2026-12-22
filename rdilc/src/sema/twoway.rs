//! `<=>`, the two-way binding, lowered onto what DIL already has (dil_sema.cpp 24440..,
//! twoway_links, row_target), and the component property lookup every name goes through
//! (prop_slot_of, find_prop at 29023).

use super::blocks::clone_expr;
use super::element_tables::{element_spec, runtime_class};
use super::lower::bump_id_generation;
use super::run::Sema;
use super::*;
use crate::ast::{Assignment, CompId, Component, ElemId, Expr, ExprKind, File, Handler, MemberRef, Owner, Stmt, StmtKind, TypeKind};
use crate::parser::type_name;
use std::collections::HashMap;

/// A component's property names, indexed (prop_slot_of()): built from the props vector at
/// `data` of `size` entries.
#[derive(Default)]
pub struct PropIndex {
    data: usize,
    size: usize,
    at: HashMap<String, usize>,
}

impl Sema<'_> {
    /// The index of the component property called `n` (its name, or a grouped one's dotted
    /// name), or None: the first, as a walk of the list finds it. Indexed per component once
    /// it has 16 or more (dilc review 2026-11-01: 16000 chained properties took 7 s).
    pub fn prop_slot_of(&mut self, ci: CompId, c: &Component, n: &str) -> Option<usize> {
        if c.props.len() < 16 {
            return c.props.iter().position(|p| p.name == n || (!p.dotted.is_empty() && p.dotted == n));
        }
        let x = self.prop_index.entry(ci).or_default();
        if x.data != c.props.as_ptr() as usize || x.size != c.props.len() {
            x.data = c.props.as_ptr() as usize;
            x.size = c.props.len();
            x.at.clear();
            for (i, p) in c.props.iter().enumerate().rev() {
                // backwards: the first wins
                x.at.insert(p.name.clone(), i);
                if !p.dotted.is_empty() {
                    x.at.insert(p.dotted.clone(), i);
                }
            }
        }
        let i = *x.at.get(n)?;
        let p = &c.props[i];
        if p.name == n || (!p.dotted.is_empty() && p.dotted == n) {
            return Some(i);
        }
        x.data = 0; // renamed in place since: built again
        self.prop_slot_of(ci, c, n)
    }

    /// The property of this component a two-way property is linked to, if that is what its
    /// `<=> q` or `<=> root.q` names.
    fn own_link(&mut self, f: &File, ci: usize, pi: usize) -> Option<usize> {
        let c = &f.components[ci];
        let o = c.props[pi].twoway.as_deref()?;
        let root = c.root?;
        if o.kind == ExprKind::Ident {
            return self.prop_slot_of(CompId(ci as u32), c, &o.text);
        }
        if o.kind == ExprKind::Member && o.a.len() == 1 && o.a[0].kind == ExprKind::Ident && f.elem(root).has_id(&o.a[0].text) {
            return self.prop_slot_of(CompId(ci as u32), c, &o.text);
        }
        None
    }

    /// `<=>`, the two-way binding: written on an element, `w <=> o` stays the binding
    /// `w: o`, gains a watch `on<W>Changed: { o = <id>.w }`, and a handler here assigning
    /// `<id>.w` writes o instead (assign()). `property T p <=> <id>.w` is the same link
    /// written from the other end.
    pub fn twoway_links(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };

        // the declared form first: it adds the element form's assignment
        for pi in 0..f.components[ci].props.len() {
            let Some(o) = f.components[ci].props[pi].twoway.clone() else { continue };
            let pname = f.components[ci].props[pi].name.clone();
            let own = self.own_link(f, ci, pi);
            if own == Some(pi) {
                self.d.error(o.loc, format!("'{pname}' is linked with <=> to itself"));
                f.components[ci].props[pi].twoway = None;
                continue;
            }
            // a <=> b, b <=> c, c <=> a: each would be written through the next for ever
            if let Some(own) = own {
                let mut ring = pname.clone();
                let mut at = Some(own);
                let mut hops = 0;
                while let Some(a) = at
                    && a != pi
                    && hops <= f.components[ci].props.len()
                {
                    ring += &format!(" <=> {}", f.components[ci].props[a].name);
                    at = if f.components[ci].props[a].twoway.is_some() { self.own_link(f, ci, a) } else { None };
                    hops += 1;
                }
                if at == Some(pi) {
                    self.d.error(o.loc, format!("these properties are linked with <=> in a ring: {ring} <=> {pname}; one of them has to be the end"));
                    // said once: the rest of the ring is dropped with it
                    for q in 0..f.components[ci].props.len() {
                        if f.components[ci].props[q].twoway.is_some() && self.own_link(f, ci, q).is_some() {
                            f.components[ci].props[q].twoway = None;
                        }
                    }
                    continue;
                }
            }
            if let Some(own) = own {
                let (op, p) = (&f.components[ci].props[own], &f.components[ci].props[pi]);
                if op.readonly || op.is_alias || !op.bind_native.is_empty() {
                    let why = if op.readonly {
                        "readonly"
                    } else if op.is_alias {
                        "an alias"
                    } else {
                        "bound to C++"
                    };
                    self.d.error(o.loc, format!("'{}' cannot be the other side of <=>: it is {why}, so nothing here can write it", op.name));
                    f.components[ci].props[pi].twoway = None;
                    continue;
                }
                // what is given to p is given to the other side as it is
                let loose = |k: TypeKind| matches!(k, TypeKind::Int | TypeKind::Real | TypeKind::Bool);
                let known = |k: TypeKind| k != TypeKind::Unknown && k != TypeKind::Named;
                if known(p.ty.kind) && known(op.ty.kind) && p.ty != op.ty && !(loose(p.ty.kind) && loose(op.ty.kind)) {
                    let msg = format!(
                        "'{}' is a {} and '{}' a {}; the two sides of <=> hold one value, so they are one type",
                        p.name,
                        type_name(&p.ty),
                        op.name,
                        type_name(&op.ty)
                    );
                    self.d.error(o.loc, msg);
                    f.components[ci].props[pi].twoway = None;
                    continue;
                }
                let pref = MemberRef { owner: Owner::Comp(CompId(ci as u32)), list: 0, index: pi as u32 };
                self.twoway_p.insert(pref, clone_expr(&o));
                let p = &mut f.components[ci].props[pi];
                p.init = Some(Box::new(clone_expr(&o)));
                p.linked = Some(MemberRef { owner: Owner::Comp(CompId(ci as u32)), list: 0, index: own as u32 });
                p.twoway = None;
                continue;
            }

            let el = if o.kind == ExprKind::Member && o.a.len() == 1 && o.a[0].kind == ExprKind::Ident { find_el(f, root, &o.a[0].text) } else { None };
            let Some(el) = el else {
                self.d.error(o.loc, "a two-way property is linked to a property of an element of this component, written <id>.<property>");
                continue;
            };
            let w = o.text.clone();
            // what the element already says for itself is the value the property starts
            // with: a constant moves over, anything else is one binding too many
            let mut had = false;
            if let Some(k) = f.elem(el).props.iter().position(|a| a.name == w) {
                had = true;
                let a = &f.elem(el).props[k];
                if a.twoway {
                    self.d.error(a.loc, format!("'{w}' is linked with <=> twice"));
                } else if !a.value.as_ref().is_some_and(|v| constant_expr(v)) {
                    self.d.error(a.loc, format!("'{w}' is linked to '{pname}' both ways, so its value comes from '{pname}'; this binding would be a second one"));
                } else {
                    let a = f.elem_mut(el).props.remove(k);
                    f.components[ci].props[pi].init = a.value;
                }
            }
            f.components[ci].props[pi].twoway_first = !had;
            let mut v = Expr::new(ExprKind::Ident, o.loc);
            v.text = pname.clone();
            let mut a = Assignment::new(o.loc, &w, Some(Box::new(v)));
            a.twoway = true;
            f.elem_mut(el).props.push(a);
        }

        let mut made = 0;
        // the blocks around an element, innermost first (dilc review 2026-10-19 S3-7)
        let mut blocks: Vec<ElemId> = Vec::new();
        self.twoway_walk(f, root, &mut blocks, &mut made);
    }

    fn twoway_walk(&mut self, f: &mut File, e: ElemId, blocks: &mut Vec<ElemId>, made: &mut i32) {
        let mut props = std::mem::take(&mut f.elem_mut(e).props);
        for a in &props {
            let Some(v) = a.value.as_deref().filter(|_| a.twoway) else { continue };
            let kind = f.elem(e).kind.clone();
            let layout = matches!(a.name.as_str(), "x" | "y" | "width" | "height");
            if layout && runtime_class(&kind).is_some() {
                self.d.error(
                    a.loc,
                    format!("'{}' is decided by the layout, so it cannot be linked both ways; bind it one way, or link implicitWidth/implicitHeight's inputs instead", a.name),
                );
                continue;
            }
            if !path_expr(v) {
                self.d.error(v.loc, "the other side of <=> is a property: a name, <id>.<name>, or a delegate's model.<role>");
                continue;
            }
            // a property DIL takes and ignores has nothing behind it to read back
            if f.elem(e).instance_of.is_none()
                && runtime_class(&kind).is_some()
                && element_spec(&kind, &a.name).is_some_and(|ps| ps.sink == Sink::Accepted)
            {
                self.d.error(a.loc, format!("'{}' is accepted on {kind} and ignored, so it cannot be linked with <=>", a.name));
                continue;
            }
            if f.elem(e).id.is_empty() {
                let el = f.elem_mut(e);
                el.id = format!("dilLinked{made}_");
                *made += 1;
                bump_id_generation();
                el.made_id = true;
            }
            // what writing the other side means: itself, or, for a row, the row in the list
            // the block follows
            let target = self.row_target(f, v, blocks, 0, true).unwrap_or_else(|| clone_expr(v));
            let mut h = Handler::new(a.loc, &format!("on{}{}Changed", a.name[..1].to_ascii_uppercase(), &a.name[1..]));
            let mut st = Stmt::new(StmtKind::Assign, a.loc);
            st.op = "=".into();
            st.target = Some(Box::new(clone_expr(&target)));
            let mut val = Expr::new(ExprKind::Member, a.loc);
            val.text = a.name.clone();
            let mut me = Expr::new(ExprKind::Ident, a.loc);
            me.text = f.elem(e).id.clone();
            val.a.push(me);
            st.value = Some(Box::new(val));
            h.body.stmts.push(st);
            h.link_watch = true;
            f.elem_mut(e).handlers.push(h);
            self.twoway_w.insert((e, a.name.clone()), target);
        }
        // (nothing above changes the props themselves)
        std::mem::swap(&mut f.elem_mut(e).props, &mut props);
        let repeat = f.elem(e).repeat;
        if repeat {
            blocks.insert(0, e);
        }
        for ch in f.elem(e).children.clone() {
            self.twoway_walk(f, ch, blocks, made);
        }
        if repeat {
            blocks.remove(0);
        }
    }

    /// Inside a repeated block, `model.done`, `<row>.done`, `modelData`, the row itself or
    /// a path below it, as the place in the list the row came from: `<model>[<index>].done`.
    /// `blocks` are the blocks around the place it is written, innermost first. None when
    /// `o` is not a row.
    pub fn row_target(&mut self, f: &mut File, o: &Expr, blocks: &[ElemId], from: usize, link: bool) -> Option<Expr> {
        let (root, depth) = path_root(o);
        if root.kind != ExprKind::Ident {
            return None;
        }
        let j = row_owner(f, blocks, from, &root.text)?;
        let block = blocks[j];
        let model = f.elem(block).repeat_model.as_deref().map(clone_expr)?;
        let repeat_element = f.elem(block).repeat_element;
        // `model.index` is the index, not part of the row
        if root.text == "model" && o.kind == ExprKind::Member && depth == 1 && o.text == "index" && repeat_element {
            return None;
        }
        // the index that names this block's row from where the write is
        let hidden = blocks[from..j].iter().any(|&b| f.elem(b).repeat_element || f.elem(b).repeat_var == "index");
        if f.elem(block).repeat_var.is_empty() && (!repeat_element || hidden) {
            let b = f.elem_mut(block);
            b.repeat_var = format!("dil_row_index{}", self.made_row_index);
            self.made_row_index += 1;
            b.repeat_var_made = true;
        }
        let mut idx = Expr::new(ExprKind::Ident, o.loc);
        let rv = &f.elem(block).repeat_var;
        idx.text = if rv.is_empty() { "index".into() } else { rv.clone() };

        // the block's own list, written through an outer block's row when that is what it is
        let list = self.row_target(f, &model, blocks, j + 1, link).unwrap_or(model);
        let mut at = Expr::new(ExprKind::Index, o.loc);
        if link {
            at.op = "<=>".into(); // so a model that is no list is refused as a link
        }
        at.a.push(list);
        at.a.push(idx);

        // what is written below the row, kept: `.done`, `.tags[0]`; `model.modelData`
        // is the row itself
        if depth == 0 {
            return Some(at);
        }
        let mut out = clone_expr(o);
        let cur = step(&out, depth - 1); // the step right above the root
        if root.text == "model" && repeat_element && cur.kind == ExprKind::Member && cur.text == "modelData" {
            if depth == 1 {
                return Some(at);
            }
            // replace the modelData step itself with the row
            step_mut(&mut out, depth - 2).a[0] = at;
            return Some(out);
        }
        step_mut(&mut out, depth - 1).a[0] = at;
        Some(out)
    }
}

/// The first element, in order, with this id.
fn find_el(f: &File, e: ElemId, id: &str) -> Option<ElemId> {
    if f.elem(e).has_id(id) {
        return Some(e);
    }
    f.elem(e).children.iter().find_map(|&ch| find_el(f, ch, id))
}

/// A name, or names joined with '.': what <=> links.
pub fn path_expr(e: &Expr) -> bool {
    e.kind == ExprKind::Ident || (e.kind == ExprKind::Member && e.a.len() == 1 && path_expr(&e.a[0]))
}

/// A literal, or one made of literals: what can move from an element to the two-way
/// property that now decides it.
pub fn constant_expr(e: &Expr) -> bool {
    match e.kind {
        ExprKind::Number | ExprKind::BoolLit | ExprKind::StringLit => true,
        ExprKind::Unary => constant_expr(&e.a[0]),
        _ => false,
    }
}

/// Which of `blocks` (innermost first, from `from` out) has the row `name` names; None
/// when none does.
fn row_owner(f: &File, blocks: &[ElemId], from: usize, name: &str) -> Option<usize> {
    (from..blocks.len()).find(|&i| {
        let b = f.elem(blocks[i]);
        (!b.repeat_row.is_empty() && b.repeat_row == name) || (b.repeat_element && (name == "modelData" || name == "model"))
    })
}

/// The name at the bottom of a path, and how many steps down it is: `row` in
/// row.tags[2].n, 4.
fn path_root(e: &Expr) -> (&Expr, usize) {
    let mut cur = e;
    let mut depth = 0;
    while (cur.kind == ExprKind::Member || cur.kind == ExprKind::Index) && !cur.a.is_empty() {
        cur = &cur.a[0];
        depth += 1;
    }
    (cur, depth)
}

fn step(e: &Expr, k: usize) -> &Expr {
    (0..k).fold(e, |x, _| &x.a[0])
}

fn step_mut(e: &mut Expr, k: usize) -> &mut Expr {
    let mut x = e;
    for _ in 0..k {
        x = &mut x.a[0];
    }
    x
}
