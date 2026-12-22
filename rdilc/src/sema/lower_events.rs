//! run()'s lowerings of what a handler is handed (dil_sema.cpp 8362..8798): lift_timers,
//! drop_event_params (DragEvent on a DropArea) and mouse_event_params (a
//! MouseEvent on a MouseArea).

use super::lower::{declares_default, file_component};
use crate::ast::{Block, ElemId, Expr, ExprKind, File, Stmt, StmtKind, TypeKind};
use crate::diag::Loc;
use std::collections::BTreeSet;

fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

/// `base.name`.
fn member(loc: Loc, base: &str, name: &str) -> Expr {
    let mut m = Expr::new(ExprKind::Member, loc);
    m.text = name.into();
    m.a.push(ident(loc, base));
    m
}

/// `target = value`, target a bare name or an expression.
fn assign(at: Loc, target: Expr, value: Expr) -> Stmt {
    let mut st = Stmt::new(StmtKind::Assign, at);
    st.target = Some(Box::new(target));
    st.value = Some(Box::new(value));
    st
}

// ---- lift_timers ----

/// A Timer written inside an instance of a component with no default property: it is the
/// instance's sibling, the component taking no children.
pub fn lift_timers(f: &mut File, ci: usize) {
    if let Some(r) = f.components[ci].root {
        timers_visit(f, r);
    }
}

fn timers_visit(f: &mut File, e: ElemId) {
    let mut i = 0;
    while i < f.elem(e).children.len() {
        let k = f.elem(e).children[i];
        if file_component(f, &f.elem(k).kind).is_some_and(|kc| !declares_default(kc)) {
            let mut at = i + 1;
            let mut j = 0;
            while j < f.elem(k).children.len() {
                let t = f.elem(k).children[j];
                if f.elem(t).kind != "Timer" {
                    j += 1;
                    continue;
                }
                f.elem_mut(k).children.remove(j);
                f.elem_mut(e).children.insert(at, t);
                at += 1;
            }
        }
        let ch = f.elem(e).children[i];
        timers_visit(f, ch);
        i += 1;
    }
}

// ---- drop_event_params ----

fn is_p(x: Option<&Expr>, p: &str) -> bool {
    x.is_some_and(|x| x.kind == ExprKind::Ident && x.text == p)
}

/// P's members as the DropArea's own.
fn drop_expr(x: &mut Expr, p: &str) {
    if x.kind == ExprKind::Member && x.a.len() == 1 && is_p(x.a.first(), p) {
        let to = match x.text.as_str() {
            "x" => Some("x"),
            "y" => Some("y"),
            "action" => Some("dropAction"),
            "accepted" => Some("dropAccepted"),
            "supportedActions" => Some("supportedActions"),
            "proposedAction" => Some("proposedAction"),
            _ => None,
        };
        if let Some(to) = to {
            x.kind = ExprKind::Ident;
            x.text = to.into();
            x.a.clear();
            return;
        }
    }
    if let Some(o) = &mut x.object {
        drop_expr(o, p);
    }
    for a in &mut x.a {
        drop_expr(a, p);
    }
    for part in &mut x.parts {
        if let Some(e) = &mut part.expr {
            drop_expr(e, p);
        }
    }
}

fn drop_strip(b: &mut Block, p: &str) {
    let mut i = 0;
    while i < b.len() {
        let s = &mut b[i];
        // P.accept(a), P.accept(), P.acceptProposedAction(): assignments
        let accepts = s.kind == StmtKind::Expr
            && s.value.as_ref().is_some_and(|v| {
                v.kind == ExprKind::Call && (is_p(v.object.as_deref(), p) || (v.object.is_none() && v.qual == p)) && (v.text == "accept" || v.text == "acceptProposedAction")
            });
        if accepts {
            let at = s.loc;
            let v = s.value.as_mut().expect("checked");
            let mut action = if v.text == "acceptProposedAction" {
                Some(ident(at, "proposedAction"))
            } else if !v.a.is_empty() {
                Some(std::mem::replace(&mut v.a[0], Expr::new(ExprKind::Number, at)))
            } else {
                None
            };
            if let Some(a) = &mut action {
                drop_expr(a, p);
            }
            let mut with = Vec::new();
            if let Some(a) = action {
                with.push(assign(at, ident(at, "dropAction"), a));
            }
            let mut yes = Expr::new(ExprKind::BoolLit, at);
            yes.bval = true;
            with.push(assign(at, ident(at, "dropAccepted"), yes));
            b.remove(i);
            let n = with.len();
            for (k, st) in with.into_iter().enumerate() {
                b.insert(i + k, st);
            }
            i += n;
            continue;
        }
        for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
            drop_expr(x, p);
        }
        drop_strip(&mut s.body, p);
        drop_strip(&mut s.else_body, p);
        i += 1;
    }
}

/// DragEvent on a DropArea: the event is the area itself while it hears the drag,
/// so P's members become the area's (and the handler's x and y).
pub fn drop_event_params(f: &mut File, ci: usize) {
    if let Some(r) = f.components[ci].root {
        drop_visit(f, r);
    }
}

fn drop_visit(f: &mut File, e: ElemId) {
    let el = f.elem_mut(e);
    if el.kind == "DropArea" && el.instance_of.is_none() {
        for h in &mut el.handlers {
            if !matches!(h.name.as_str(), "onEntered" | "onPositionChanged" | "onDropped") || h.param_names.len() != 1 {
                continue;
            }
            let p = h.param_names[0].clone();
            drop_strip(&mut h.body.stmts, &p);
            h.param_names.clear();
            h.has_param_list = false;
        }
    }
    for ch in f.elem(e).children.clone() {
        drop_visit(f, ch);
    }
}

// ---- mouse_event_params ----

const MOUSE_SIGNALS: [&str; 6] = ["onPressed", "onReleased", "onClicked", "onDoubleClicked", "onPressAndHold", "onPositionChanged"];

/// mouse_event_params()'s state across the walk.
#[derive(Default)]
struct Mouse {
    /// in a delegate
    values: bool,
    /// the handler hands P on whole to a real function
    any_whole: bool,
    /// the delegate's own functions, inlined at their calls
    inlined: BTreeSet<String>,
}

/// One statement's flags: it handed P on whole, ...to an inlined function.
#[derive(Default)]
struct Whole {
    whole: bool,
    inl_whole: bool,
}

impl Mouse {
    fn expr(&mut self, x: &mut Expr, p: &str, handler: bool, w: &mut Whole) {
        // a call of an inlined function takes values: P as one
        let inl_call = handler && self.values && x.kind == ExprKind::Call && self.inlined.contains(&x.text);
        if !handler && self.values && x.kind == ExprKind::Member && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == p && x.text == "accepted" {
            x.kind = ExprKind::Ident;
            x.a.clear();
            return;
        }
        if inl_call {
            for a in &mut x.a {
                if a.kind == ExprKind::Ident && a.text == p {
                    a.op = "dil_inl".into(); // marked for the branch below
                }
            }
        }
        if handler && x.kind == ExprKind::Ident && x.text == p && x.op == "dil_inl" {
            // the local P handed to an inlined function: brought level after the statement
            x.op.clear();
            w.inl_whole = true;
            self.any_whole = true;
            return;
        }
        if handler && x.kind == ExprKind::Member && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == p && matches!(x.text.as_str(), "x" | "y" | "button" | "accepted") {
            // `mouse.accepted` is the MouseArea's own `accepted`
            x.kind = ExprKind::Ident;
            x.a.clear();
            return;
        }
        if handler && x.kind == ExprKind::Ident && x.text == p {
            // handed on whole: the local P (the handler's first statement, added below)
            w.whole = true;
            self.any_whole = true;
            return;
        }
        if let Some(o) = &mut x.object {
            self.expr(o, p, handler, w);
        }
        for a in &mut x.a {
            self.expr(a, p, handler, w);
        }
        for part in &mut x.parts {
            if let Some(e) = &mut part.expr {
                self.expr(e, p, handler, w);
            }
        }
    }

    fn strip(&mut self, b: &mut Block, p: &str, handler: bool) {
        let mut w = Whole::default();
        let mut i = 0;
        while i < b.len() {
            if !handler && !self.values {
                i += 1;
                continue; // a function's P is the event itself
            }
            w.whole = false;
            w.inl_whole = false;
            let s = &mut b[i];
            for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
                self.expr(x, p, handler, &mut w);
            }
            self.strip(&mut s.body, p, handler);
            self.strip(&mut s.else_body, p, handler);
            let (loc, ret) = (s.loc, s.kind == StmtKind::Return);
            if w.inl_whole && !ret {
                // P.accepted = accepted: what the inlined function wrote
                b.insert(i + 1, assign(loc, member(loc, p, "accepted"), ident(loc, "accepted")));
                i += 1;
            }
            if w.whole && !ret {
                // accepted = P.accepted: what the function said
                b.insert(i + 1, assign(loc, ident(loc, "accepted"), member(loc, p, "accepted")));
                i += 1;
            }
            i += 1;
        }
    }
}

/// A write of `accepted` in the handler keeps the local event level with it.
fn keep_level(b: &mut Block, p: &str) {
    let mut i = 0;
    while i < b.len() {
        keep_level(&mut b[i].body, p);
        keep_level(&mut b[i].else_body, p);
        let s = &b[i];
        if s.kind == StmtKind::Assign && s.target.as_ref().is_some_and(|t| t.kind == ExprKind::Ident && t.text == "accepted") {
            let loc = s.loc;
            b.insert(i + 1, assign(loc, member(loc, p, "accepted"), ident(loc, "accepted")));
            i += 1;
        }
        i += 1;
    }
}

/// What makes a delegate: its functions are inlined (inline_call()).
fn delegate_maker(f: &File, e: ElemId) -> bool {
    let e = f.elem(e);
    e.repeat
        || e.attached_as == "delegate"
        || matches!(e.kind.as_str(), "Repeater" | "Instantiator" | "Component" | "ListView" | "GridView" | "PathView" | "TableView" | "TreeView" | "MasonryView" | "DelegateModel")
}

fn gather_inlined(f: &File, e: ElemId, out: &mut BTreeSet<String>) {
    out.extend(f.elem(e).local_func_decls.iter().map(|fd| fd.name.clone()));
    for &ch in &f.elem(e).children {
        gather_inlined(f, ch, out);
    }
}

/// `(mouse) => { ... }` on a MouseArea, and a function taking a MouseEvent.
pub fn mouse_event_params(f: &mut File, ci: usize) {
    let mut m = Mouse::default();
    if let Some(r) = f.components[ci].root {
        mouse_visit(f, r, false, &mut m);
    }
    for func in &mut f.components[ci].funcs {
        for pm in &mut func.params {
            if pm.ty.kind == TypeKind::Named && pm.ty.name == "MouseEvent" {
                pm.by_ref = true;
            }
        }
    }
}

fn mouse_visit(f: &mut File, e: ElemId, in_block: bool, m: &mut Mouse) {
    if !in_block && delegate_maker(f, e) && !f.elem(e).children.is_empty() {
        // entering a delegate: its own functions are the inlined ones
        m.inlined.clear();
        gather_inlined(f, e, &mut m.inlined);
    }
    let block = in_block || delegate_maker(f, e);
    m.values = in_block;
    let el = f.elem_mut(e);
    if el.kind == "MouseArea" {
        for h in &mut el.handlers {
            if !MOUSE_SIGNALS.contains(&h.name.as_str()) || h.param_names.len() != 1 {
                continue;
            }
            let p = h.param_names[0].clone();
            m.any_whole = false;
            m.strip(&mut h.body.stmts, &p, true);
            if m.any_whole {
                keep_level(&mut h.body.stmts, &p);
                // let P = MouseEvent { x: x, y: y, button: button, accepted: accepted }
                let at = h.loc;
                let mut v = Expr::new(ExprKind::StructLit, at);
                v.text = "MouseEvent".into();
                for fl in ["x", "y", "button", "accepted"] {
                    v.fields.push(fl.into());
                    v.a.push(ident(at, fl));
                }
                let mut let_ = Stmt::new(StmtKind::Let, at);
                let_.name = p.clone();
                let_.value = Some(Box::new(v));
                h.body.stmts.insert(0, let_);
            }
            h.param_names.clear();
            h.has_param_list = false;
        }
    }
    for fd in &mut el.local_func_decls {
        for pi in 0..fd.params.len() {
            let pm = &fd.params[pi];
            if pm.ty.kind == TypeKind::Named && pm.ty.name == "MouseEvent" {
                if in_block {
                    let name = pm.name.clone();
                    m.strip(&mut fd.body.stmts, &name, false); // inlined: P.accepted is the area's
                } else {
                    fd.params[pi].by_ref = true;
                }
            }
        }
    }
    for ch in f.elem(e).children.clone() {
        mouse_visit(f, ch, block, m);
    }
    m.values = in_block;
}
