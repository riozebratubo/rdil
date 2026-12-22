//! `visible:` on a popup instance (popup_visible_bindings, dil_sema.cpp 25073) and a
//! `Binding` on one of the component's own bound properties (own_prop_bindings, 18984),
//! with the helpers they share with the checker: is_popup, popup_call, plain_value,
//! alias_target, alias_bound.

use super::blocks::clone_expr;
use super::element_tables::{find_spec, runtime_class};
use super::elements::kind_of;
use super::lower::bump_id_generation;
use super::run::Sema;
use super::*;
use crate::ast::{CompId, ElemId, Expr, ExprKind, File, Handler, PropDecl, Stmt, StmtKind, Type, TypeKind};
use crate::diag::Loc;

/// `<id>.open()` / `<id>.close()` as a statement.
pub fn popup_call(id: &str, open: bool, loc: Loc) -> Stmt {
    let mut call = Expr::new(ExprKind::Call, loc);
    call.text = if open { "open" } else { "close" }.into();
    call.qual = id.into();
    let mut o = Expr::new(ExprKind::Ident, loc);
    o.text = id.into();
    call.object = Some(Box::new(o));
    let mut st = Stmt::new(StmtKind::Expr, loc);
    st.value = Some(Box::new(call));
    st
}

/// `if (flag) <id>.open() [else <id>.close()]`.
fn popup_pick(flag: &str, id: &str, loc: Loc, close_too: bool) -> Stmt {
    let mut pick = Stmt::new(StmtKind::If, loc);
    let mut c = Expr::new(ExprKind::Ident, loc);
    c.text = flag.into();
    pick.value = Some(Box::new(c));
    pick.body.push(popup_call(id, true, loc));
    if close_too {
        pick.else_body.push(popup_call(id, false, loc));
    }
    pick
}

/// A literal, maybe negated: what a property with no binding of its own starts as.
pub fn plain_value(x: &Expr) -> bool {
    let v = if x.kind == ExprKind::Unary && x.op == "-" && x.a.len() == 1 { &x.a[0] } else { x };
    v.kind == ExprKind::Number || v.kind == ExprKind::BoolLit || (v.kind == ExprKind::StringLit && v.op.is_empty())
}

/// The element an alias points at, by id: one of the component's own (not inside a
/// template, a block or an instance's tree), or None.
pub fn alias_target(f: &File, e: ElemId, id: &str) -> Option<ElemId> {
    if f.elem(e).has_id(id) {
        return Some(e);
    }
    f.elem(e).children.iter().find_map(|&ch| {
        let c = f.elem(ch);
        if c.kind != "Component" && !c.repeat && c.kind != "Repeater" && c.kind != "Instantiator" { alias_target(f, ch, id) } else { None }
    })
}

/// The target's own binding of `prop` (its index in props), when a Binding's
/// `when ? value :` can be put in front of it.
pub fn alias_bound(f: &File, t: ElemId, prop: &str, when: &Expr, value: &Expr) -> Option<usize> {
    let te = f.elem(t);
    let k = kind_of(f, te);
    if runtime_class(k).is_none() || te.instance_of.is_some() {
        return None;
    }
    let spec = find_spec(k, prop)?;
    if spec.sink != Sink::Field {
        return None;
    }
    let ai = te.props.iter().rposition(|x| x.name == prop)?;
    let a = te.props[ai].value.as_deref()?;
    if plain_value(a) {
        return None;
    }
    fn safe(te: &crate::ast::Element, k: &str, x: &Expr) -> bool {
        if x.kind == ExprKind::Ident && (x.text == "parent" || find_spec(k, &x.text).is_some() || te.local_props.contains_key(&x.text)) {
            return false;
        }
        if x.kind == ExprKind::Stmts {
            return false;
        }
        x.object.as_ref().is_none_or(|o| safe(te, k, o)) && x.a.iter().all(|y| safe(te, k, y)) && x.parts.iter().all(|p| p.expr.as_ref().is_none_or(|e| safe(te, k, e)))
    }
    (safe(te, k, when) && safe(te, k, value)).then_some(ai)
}

impl Sema<'_> {
    /// A popup: a component that is an overlay, with a bool `opened`, open() and close(),
    /// and no `visible` of its own (`visible` on one is whether it is up).
    pub fn is_popup(&mut self, f: &File, ki: usize) -> bool {
        let k = &f.components[ki];
        // a ComboBox opens and closes its list too, but its `visible` hides the box itself
        if k.name == "ComboBox" || k.ancestors.iter().any(|a| a == "ComboBox") {
            return false;
        }
        // only something that IS an overlay (dilc review 2026-10-18, the user's decision)
        const POPUPS: [&str; 9] = ["Popup", "Dialog", "Menu", "Drawer", "MessageDialog", "FileDialog", "FolderDialog", "ColorDialog", "ToolTip"];
        if !POPUPS.iter().any(|n| k.name == *n || k.ancestors.iter().any(|a| a == n)) {
            return false;
        }
        let cid = CompId(ki as u32);
        let opened = self.prop_slot_of(cid, k, "opened");
        opened.is_some_and(|i| k.props[i].ty.kind == TypeKind::Bool)
            && k.funcs.iter().any(|fd| fd.name == "open")
            && k.funcs.iter().any(|fd| fd.name == "close")
            && self.prop_slot_of(cid, k, "visible").is_none()
    }

    /// `visible: cond` on a popup instance: opens it while `cond` holds. The binding
    /// becomes a hidden property of the component bound to `cond`, watched -- open() when it
    /// turns true, close() when it turns false -- and opened at Component.onCompleted when
    /// it starts out true.
    pub fn popup_visible_bindings(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let (mut made, mut ids) = (0, 0);
        self.popup_walk(f, ci, root, root, false, None, &mut made, &mut ids);
    }

    #[allow(clippy::too_many_arguments)]
    fn popup_walk(&mut self, f: &mut File, ci: usize, root: ElemId, e: ElemId, in_block: bool, blk_root: Option<ElemId>, made: &mut i32, ids: &mut i32) {
        let kind = f.elem(e).kind.clone();
        let k = if e != root && runtime_class(&kind).is_none() { (0..f.components.len()).rev().find(|&i| f.components[i].name == kind && i != ci) } else { None };
        if let Some(k) = k
            && self.is_popup(f, k)
            && let Some(i) = f.elem(e).props.iter().position(|a| a.name == "visible" && a.value.is_some())
        {
            let loc = f.elem(e).props[i].loc;
            if f.elem(e).repeat || (in_block && blk_root.is_none()) {
                self.d.error(loc, "'visible:' on a popup inside a Component is not supported; call open() and close() instead");
            } else {
                if f.elem(e).id.is_empty() {
                    let el = f.elem_mut(e);
                    el.id = format!("dilPopup{ids}_");
                    *ids += 1;
                    bump_id_generation();
                    el.made_id = true;
                }
                let id = f.elem(e).id.clone();
                let v = f.elem_mut(e).props.remove(i).value.expect("checked");
                let hidden = |made: &mut i32, v: Box<Expr>| {
                    let p = PropDecl {
                        loc,
                        name: format!("dilPopupVisible{made}_"),
                        ty: Type::of(TypeKind::Bool),
                        readonly: true,
                        hidden: true,
                        init: Some(v),
                        ..PropDecl::new()
                    };
                    *made += 1;
                    p
                };
                if let Some(b) = blk_root {
                    // in a copy, per copy (dilc review 2026-10-19)
                    let p = hidden(made, v);
                    let flag = p.name.clone();
                    let mut ch = Handler::new(loc, &format!("onD{}Changed", &flag[1..]));
                    ch.body.stmts.push(popup_pick(&flag, &id, loc, true));
                    let be = f.elem_mut(b);
                    be.block_props.push(p);
                    be.handlers.push(ch);
                } else if v.kind == ExprKind::BoolLit {
                    if v.bval {
                        let mut h = Handler::new(loc, "Component.onCompleted");
                        h.body.stmts.push(popup_call(&id, true, loc));
                        f.elem_mut(root).handlers.push(h);
                    }
                } else {
                    let p = hidden(made, v);
                    let flag = p.name.clone();
                    f.components[ci].props.push(p);
                    // it follows the condition...
                    let mut ch = Handler::new(loc, &format!("onD{}Changed", &flag[1..]));
                    ch.body.stmts.push(popup_pick(&flag, &id, loc, true));
                    // ...and is up from the start when it starts out true
                    let mut done = Handler::new(loc, "Component.onCompleted");
                    done.body.stmts.push(popup_pick(&flag, &id, loc, false));
                    let r = f.elem_mut(root);
                    r.handlers.push(ch);
                    r.handlers.push(done);
                }
            }
        }
        // a template is compiled where it is used, as a copy in a block, walked there
        if kind == "Component" {
            return;
        }
        let repeat = f.elem(e).repeat;
        for ch in f.elem(e).children.clone() {
            let blk = if repeat { Some(ch) } else { blk_root };
            self.popup_walk(f, ci, root, ch, in_block || repeat, blk, made, ids);
        }
    }
}

/// `Binding { on: root.title; when: w; value: v }` on a property of the component that has
/// a binding of its own (user's answer, 2026-10-20): the property bound to
/// `w ? v : <its binding>`, and the Binding goes.
pub fn own_prop_bindings(f: &mut File, ci: usize) {
    if let Some(r) = f.components[ci].root {
        own_binding_walk(f, ci, r, r);
    }
}

fn own_binding_walk(f: &mut File, ci: usize, root: ElemId, e: ElemId) {
    // a template or a block is one per copy: binding_element() says so
    let el = f.elem(e);
    if el.kind == "Component" || el.repeat || el.kind == "Repeater" || el.kind == "Instantiator" {
        return;
    }
    let mut i = 0;
    while i < f.elem(e).children.len() {
        let b = f.elem(e).children[i];
        let be = f.elem(b);
        if be.kind == "Binding" && be.children.is_empty() && be.handlers.is_empty() && be.attached_as.is_empty() {
            let (mut on, mut val, mut when, mut other) = (None, None, None, false);
            for (k, a) in be.props.iter().enumerate() {
                match a.name.as_str() {
                    "on" => on = Some(k),
                    "value" => val = Some(k),
                    "when" => when = Some(k),
                    _ => other = true,
                }
            }
            let get = |k: Option<usize>| k.and_then(|k| be.props[k].value.as_deref());
            let shaped = !other
                && get(val).is_some()
                && get(when).is_some()
                && get(on).is_some_and(|o| o.kind == ExprKind::Member && o.a.len() == 1 && o.a[0].kind == ExprKind::Ident && f.elem(root).has_id(&o.a[0].text));
            enum Bound {
                Prop(usize),
                Elem(ElemId, usize),
            }
            let mut bound = None;
            if shaped {
                let on_text = &get(on).expect("checked").text;
                let c = &f.components[ci];
                // the last one so named that has a binding of its own
                if let Some(p) = c.props.iter().rposition(|pd| &pd.name == on_text && !pd.is_alias && !pd.readonly && !pd.hidden && pd.init.as_ref().is_some_and(|x| !plain_value(x))) {
                    bound = Some(Bound::Prop(p));
                } else {
                    // an alias whose target is an element's property with a binding of its own
                    for pd in c.props.iter().filter(|pd| &pd.name == on_text && pd.is_alias && !pd.readonly) {
                        if let Some(t) = alias_target(f, root, &pd.alias_obj)
                            && let Some(ai) = alias_bound(f, t, &pd.alias_prop, get(when).expect("checked"), get(val).expect("checked"))
                        {
                            bound = Some(Bound::Elem(t, ai));
                        }
                    }
                }
            }
            if let Some(bound) = bound {
                let (w, v) = (clone_expr(get(when).expect("checked")), clone_expr(get(val).expect("checked")));
                let slot = match bound {
                    Bound::Prop(p) => &mut f.components[ci].props[p].init,
                    Bound::Elem(t, ai) => &mut f.elem_mut(t).props[ai].value,
                };
                let old = slot.take().expect("bound");
                let mut t = Expr::new(ExprKind::Ternary, old.loc);
                t.a.push(w);
                t.a.push(v);
                t.a.push(*old);
                *slot = Some(Box::new(t));
                f.elem_mut(e).children.remove(i);
                continue;
            }
        }
        own_binding_walk(f, ci, root, b);
        i += 1;
    }
}

