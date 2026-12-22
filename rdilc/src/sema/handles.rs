//! Handles, and what is created while running (dil_sema.cpp 34745..35996).
//!
//! A handle names an instance created while running. Statements create through
//! Type.create(), read and write its properties, call its functions and destroy it;
//! bindings cannot read through one, since nothing would say when what it names changes,
//! and read a container's count and children instead, which are source slots polled once a
//! frame.

use super::blocks::{clone_expr, clone_stmt};
use super::declare::{handle_props, handle_type, item_handle, struct_decl};
use super::element_tables::find_spec;
use super::elements::{element_name, kind_of, written_kind};
use super::env::Env;
use super::functions::{Flow, params_pending_of};
use super::info::{Connection, Sender, Slot, ThroughRead};
use super::lookup::find_id;
use super::member::can_create_into;
use super::members::{block_prop, comp_func, comp_prop};
use super::methods::find_func;
use super::read_element::{in_binding, sees_block_element};
use super::run::Sema;
use crate::ast::*;
use crate::parser::type_name;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Whether the block `inner` is `outer` or inside it; None is the component.
pub fn inside_scope(f: &File, inner: Option<ElemId>, outer: Option<ElemId>) -> bool {
    let Some(outer) = outer else { return true };
    let mut r = inner;
    while let Some(x) = r {
        if x == outer {
            return true;
        }
        r = f.elem(x).owning_repeat;
    }
    false
}

pub fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// What an element value has, read through it
/// and dil_window.h.
#[derive(Clone, Copy, Debug)]
pub struct ThroughMember {
    pub name: &'static str,
    pub what: u8,
    pub ty: TypeKind,
}

pub fn through_member(window: bool, n: &str) -> Option<ThroughMember> {
    const fn m(name: &'static str, what: u8, ty: TypeKind) -> ThroughMember {
        ThroughMember { name, what, ty }
    }
    const WINDOW: &[ThroughMember] = &[
        m("x", b'x', TypeKind::Int),
        m("y", b'y', TypeKind::Int),
        m("width", b'w', TypeKind::Int),
        m("height", b'h', TypeKind::Int),
        m("visibility", b'V', TypeKind::Int),
        m("visible", b'v', TypeKind::Bool),
        m("title", b't', TypeKind::String),
    ];
    const ELEMENT: &[ThroughMember] = &[
        m("x", b'x', TypeKind::Real),
        m("y", b'y', TypeKind::Real),
        m("width", b'w', TypeKind::Real),
        m("height", b'h', TypeKind::Real),
        m("visible", b'v', TypeKind::Bool),
        m("opacity", b'o', TypeKind::Real),
        // A Flickable's (ListView, GridView, ScrollView...): 0 on anything else.
        m("contentY", b'C', TypeKind::Real),
        m("contentHeight", b'K', TypeKind::Real),
        m("dragging", b'd', TypeKind::Bool),
        m("moving", b'm', TypeKind::Bool),
        m("atYBeginning", b'b', TypeKind::Bool),
        m("pullDistance", b'P', TypeKind::Real),
        m("refreshCount", b'Q', TypeKind::Int),
        m("refreshing", b'R', TypeKind::Bool),
    ];
    (if window { WINDOW } else { ELEMENT }).iter().find(|x| x.name == n).copied()
}

fn unknown(e: &mut Expr) -> Type {
    e.ty = Type::default();
    e.ty.clone()
}

fn set(e: &mut Expr, t: Type) -> Type {
    e.ty = t;
    e.ty.clone()
}

/// One thing creations() saw, applied to the tree in the order seen.
enum Saw {
    /// `Card.create(box, ...)`: box may hold `made`
    Create(ElemId, String),
    /// `box.count`, `box.children`: read
    Read(ElemId),
    /// `x.parent = box`
    Parent(ElemId),
}

impl Sema<'_> {
    pub fn container_named(&self, f: &File, n: &str, env: &Env) -> Option<ElemId> {
        let c = env.comp?;
        if !env.info {
            return None;
        }
        let root = f.components[c.idx()].root;
        if let Some(r) = root
            && (n == f.components[c.idx()].name || f.elem(r).has_id(n))
        {
            return Some(r);
        }
        find_id(f, self.current_info.as_ref()?, n, env.elem)
    }

    /// What a container's children are, as handles: the one component DIL creates into it,
    /// or Item when that is none or more than one.
    pub fn created_elem_type(&self, f: &File, b: ElemId) -> Type {
        let x = f.elem(b);
        if x.created_mixed || x.created_type.is_empty() {
            return handle_type("Item", None);
        }
        let t = self.handle_named(f, &x.created_type, Some(b));
        if t.kind == TypeKind::Handle { t } else { handle_type("Item", None) }
    }

    /// Before anything is checked: every container DIL creates into, what it creates there,
    /// and a slot for each one whose count or children are read. Written against the tree,
    /// so it knows what a children read's type is before the statements that create are
    /// checked.
    pub fn creations(&mut self, f: &mut File, c: CompId) {
        let comp = &f.components[c.idx()];
        let root = comp.root;
        let info = self.current_info.as_ref().expect("an Info");
        let named = |n: &str, from: Option<ElemId>| -> Option<ElemId> {
            if let Some(r) = root
                && (n == comp.name || f.elem(r).has_id(n))
            {
                return Some(r);
            }
            // The commonest spelling, `parent.children.length` (S4-2).
            if n == "parent" {
                return from.and_then(|x| f.elem(x).parent);
            }
            find_id(f, info, n, from)
        };
        let mut saw: Vec<Saw> = Vec::new();

        struct Walk<'w, 's, F: Fn(&str, Option<ElemId>) -> Option<ElemId>> {
            sema: &'w Sema<'s>,
            f: &'w File,
            info: &'w super::info::Info,
            named: &'w F,
            saw: &'w mut Vec<Saw>,
        }
        impl<F: Fn(&str, Option<ElemId>) -> Option<ElemId>> Walk<'_, '_, F> {
            fn expr(&mut self, x: &Expr, from: Option<ElemId>) {
                let f = self.f;
                if x.kind == ExprKind::Call && x.text == "create" && x.object.as_deref().is_some_and(|o| o.kind == ExprKind::Ident) && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident {
                    let tmpl = find_id(f, self.info, &x.qual, from);
                    let made = match tmpl {
                        Some(t) if f.elem(t).kind == "Component" => {
                            // creatable_named() asks the Info being built, which is the one
                            // here
                            let found = self.info.repeats.iter().any(|&b| f.elem(b).creatable == x.qual);
                            if found { x.qual.clone() } else { String::new() }
                        }
                        None if self.sema.handle_component(f, &x.qual).is_some() => x.qual.clone(),
                        _ => String::new(),
                    };
                    if !made.is_empty()
                        && let Some(b) = (self.named)(&x.a[0].text, from)
                        && can_create_into(f.elem(b))
                    {
                        self.saw.push(Saw::Create(b, made));
                    }
                }
                if x.kind == ExprKind::Member
                    && (x.text == "count" || x.text == "children")
                    && !x.a.is_empty()
                    && x.a[0].kind == ExprKind::Ident
                    && let Some(b) = (self.named)(&x.a[0].text, from)
                    && can_create_into(f.elem(b))
                    && find_spec(kind_of(f, f.elem(b)), &x.text).is_none()
                {
                    self.saw.push(Saw::Read(b));
                }
                if let Some(o) = x.object.as_deref() {
                    self.expr(o, from);
                }
                for a in &x.a {
                    self.expr(a, from);
                }
                for p in &x.parts {
                    if let Some(px) = p.expr.as_deref() {
                        self.expr(px, from);
                    }
                }
            }
            fn block(&mut self, b: &Block, from: Option<ElemId>) {
                for st in b {
                    if st.kind == StmtKind::Assign
                        && let (Some(t), Some(v)) = (st.target.as_deref(), st.value.as_deref())
                        && t.kind == ExprKind::Member
                        && t.text == "parent"
                        && v.kind == ExprKind::Ident
                        && let Some(bx) = (self.named)(&v.text, from)
                        && can_create_into(self.f.elem(bx))
                    {
                        self.saw.push(Saw::Parent(bx));
                    }
                    for x in [st.target.as_deref(), st.value.as_deref(), st.end.as_deref()].into_iter().flatten() {
                        self.expr(x, from);
                    }
                    self.block(&st.body, from);
                    self.block(&st.else_body, from);
                }
            }
            fn elem(&mut self, e: ElemId) {
                let el = self.f.elem(e);
                for a in &el.props {
                    if let Some(v) = a.value.as_deref() {
                        self.expr(v, Some(e));
                    }
                }
                for h in &el.handlers {
                    self.block(&h.body.stmts, Some(e));
                }
                for p in &el.block_props {
                    if let Some(i) = p.init.as_deref() {
                        self.expr(i, Some(e));
                    }
                }
                for x in [el.repeat_from.as_deref(), el.repeat_to.as_deref(), el.repeat_model.as_deref(), el.repeat_cond.as_deref(), el.repeat_active.as_deref()].into_iter().flatten() {
                    self.expr(x, Some(e));
                }
                for st in &el.states {
                    if let Some(w) = st.when.as_deref() {
                        self.expr(w, Some(e));
                    }
                    for ch in &st.changes {
                        if let Some(v) = ch.value.as_deref() {
                            self.expr(v, Some(e));
                        }
                    }
                }
                for &ch in &el.children {
                    self.elem(ch);
                }
            }
        }

        {
            let mut w = Walk { sema: self, f, info, named: &named, saw: &mut saw };
            // A property declared on an inner element (lower_element_props()) is read from
            // that element: its `parent` is the element's (S4-2).
            let mut declared_on: BTreeMap<&str, ElemId> = BTreeMap::new();
            for &e in &info.elements {
                for v in f.elem(e).local_props.values() {
                    declared_on.insert(v.as_str(), e);
                }
            }
            for p in &comp.props {
                if let Some(i) = p.init.as_deref() {
                    w.expr(i, declared_on.get(p.name.as_str()).copied());
                }
            }
            for fd in &comp.funcs {
                w.block(&fd.body.stmts, None);
            }
            if let Some(r) = root {
                w.elem(r);
            }
        }

        let mut read: Vec<ElemId> = Vec::new();
        for s in saw {
            match s {
                Saw::Create(b, made) => {
                    let x = f.elem_mut(b);
                    x.create_target = true;
                    if x.created_type.is_empty() && !x.created_mixed {
                        x.created_type = made;
                    } else if x.created_type != made {
                        x.created_mixed = true;
                        x.created_type.clear();
                    }
                }
                Saw::Read(b) => {
                    f.elem_mut(b).create_target = true;
                    if !read.contains(&b) {
                        read.push(b);
                    }
                }
                Saw::Parent(b) => f.elem_mut(b).create_target = true,
            }
        }
        for b in read {
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, is_created: true, elem: Some(b), ..Slot::default() });
            f.elem_mut(b).created_slot = index;
        }
    }

    /// The properties a create gives values to: the component's, or those the inline
    /// Component's element declares; and where each of them is.
    fn create_props_of(f: &File, made: Option<CompId>, blk: Option<ElemId>) -> (Vec<PropDecl>, Vec<PropRef>) {
        if let Some(m) = made {
            let ps = f.components[m.idx()].props.clone();
            let refs = (0..ps.len()).map(|i| comp_prop(m, i)).collect();
            return (ps, refs);
        }
        let root = f.elem(blk.expect("a block")).children[0];
        let ps = f.elem(root).block_props.clone();
        let refs = (0..ps.len()).map(|i| block_prop(root, i)).collect();
        (ps, refs)
    }

    /// `{ title: "x" }` at e.a[at], given to what is created: each checked against the
    /// component's (or an inline Component's) properties, and every `required` one there.
    /// The index of the argument after them.
    #[allow(clippy::too_many_arguments)]
    pub fn create_props(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, made: Option<CompId>, blk: Option<ElemId>, ty: &str, what: &str, at: usize) -> usize {
        let (props, refs) = Sema::create_props_of(f, made, blk);
        let mut sub = env.clone();
        sub.length = false;
        let mut next = at;
        let mut given = BTreeSet::new();
        if e.a.len() > at && e.a[at].kind == ExprKind::StructLit {
            let lit = &mut e.a[at];
            if !lit.text.is_empty() {
                self.d.error(lit.loc, format!("the properties of '{what}' are written without a type, as in {{ title: \"x\" }}"));
            }
            for i in 0..lit.a.len().min(lit.fields.len()) {
                let n = lit.fields[i].clone();
                let Some(pi) = props.iter().rposition(|q| q.name == n) else {
                    self.d.error(lit.a[i].loc, format!("'{ty}' has no property '{n}'"));
                    continue;
                };
                let p = &props[pi];
                let aloc = lit.a[i].loc;
                if !given.insert(n.clone()) {
                    self.d.error(aloc, format!("'{n}' is given twice"));
                }
                if p.readonly {
                    self.d.error(aloc, format!("'{n}' is readonly: {ty} decides it"));
                } else if p.derived {
                    self.d.error(aloc, format!("'{n}' is computed inside {ty}, so it cannot be given a value"));
                } else if blk.is_some() || made == self.decl.current_comp {
                    self.given.push((aloc, refs[pi])); // not known yet
                } else if !p.bind_native.is_empty() {
                    self.d.error(aloc, format!("'{n}' is bound to C++ inside {ty}"));
                }
                let got = self.check_assign(f, &mut lit.a[i], &mut sub, &p.ty);
                self.reject_percent(&lit.a[i]);
                self.require_assignable(f, &got, &p.ty, aloc, &format!("'{n}'"));
            }
            next = at + 1;
        }
        for p in &props {
            if p.required && !given.contains(&p.name) {
                self.d.error(e.loc, format!("'{what}' has to give '{}', which {ty} requires", p.name));
            }
        }
        next
    }

    /// `stack.push(SettingsPage, { tab: 2 })`, `push("SettingsPage.dil", { ... })`,
    /// `push(detail)` with an inline Component's id -- and replace and pushImmediate the
    /// same: push of a Component or a URL, with what it names known
    /// here. A handle to it is what the call gives. 0 when the first argument is not a page
    /// by name (an element, which the control's own function takes); 1 done; 2 refused.
    pub fn stack_push_created(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, on: ElemId) -> i32 {
        let Some(ic) = f.elem(on).instance_of else { return 0 };
        if f.components[ic.idx()].name != "StackView" || e.a.is_empty() || !matches!(e.text.as_str(), "push" | "replace" | "pushImmediate") {
            return 0;
        }
        let a0 = &e.a[0];
        let mut name;
        let mut made = None;
        let mut blk = None;
        if a0.kind == ExprKind::Ident && !self.is_local_or_param(env, &a0.text) {
            let named = self.current_info.as_ref().filter(|_| env.info).and_then(|i| find_id(f, i, &a0.text, env.elem));
            match named {
                Some(n) if f.elem(n).kind == "Component" => blk = self.creatable_named(f, &a0.text, env.elem, true),
                None => made = self.handle_component(f, &a0.text),
                _ => {}
            }
            if blk.is_none() && made.is_none() {
                return 0;
            }
            name = a0.text.clone();
        } else if a0.kind == ExprKind::StringLit && a0.op.is_empty() {
            // "SettingsPage.dil", "ui/SettingsPage.dil": the component the file is named for.
            name = a0.text.clone();
            if let Some(slash) = name.rfind(['/', '\\']) {
                name = name[slash + 1..].to_string();
            }
            for ext in [".dil"] {
                if name.len() > ext.len() && name.ends_with(ext) {
                    name.truncate(name.len() - ext.len());
                    break;
                }
            }
            made = self.handle_component(f, &name);
            if made.is_none() {
                let m = format!("\"{}\" names no component this app has; push one by its name, as in {}.{}(SettingsPage, {{ ... }})", a0.text, f.elem(on).id, e.text);
                self.d.error(a0.loc, m);
                self.check_args(f, e, env, None);
                return 2;
            }
        } else {
            return 0;
        }

        let what = format!("{}.{}({name})", f.elem(on).id, e.text);
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot push; call {what} from a handler"));
            return 2;
        }
        if let Some(b) = blk
            && !inside_scope(f, env.elem.and_then(|x| f.elem(x).owning_repeat), f.elem(b).owning_repeat)
        {
            self.d.error(e.loc, format!("'{name}' is written inside a repeated block; push it from inside that block"));
            return 2;
        }
        e.callee = Callee::Create;
        e.ref_elem = Some(on);
        f.elem_mut(on).push_target = true;
        e.ref_what = match e.text.as_str() {
            "push" => b'P',
            "replace" => b'R',
            _ => b'I',
        };
        e.qual = name.clone();
        let next = self.create_props(f, e, env, made, blk, &name, &what, 1);
        if e.a.len() > next {
            self.d.error(e.a[next].loc, format!("'{what}' takes the page and then {{ properties }}; this is one argument too many"));
        }
        e.ty = match made {
            Some(m) => handle_type(&f.components[m.idx()].name, Some(m)),
            None => self.inline_handle(&name, blk.expect("checked")),
        };
        let w = format!("pushes onto '{}'", f.elem(on).id);
        self.wrote(env, &w);
        1
    }

    pub fn create_call(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, made: Option<CompId>, blk: Option<ElemId>) -> Type {
        let ht = match made {
            Some(m) => handle_type(&f.components[m.idx()].name, Some(m)),
            None => self.inline_handle(&e.qual, blk.expect("a block")),
        };
        let ty = made.map_or_else(|| e.qual.clone(), |m| f.components[m.idx()].name.clone());
        e.callee = Callee::Create;
        let what = format!("{ty}.create");
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot create; call {what}() from a handler"));
            return unknown(e);
        }
        if e.a.is_empty() || e.a.len() > 3 {
            self.d.error(e.loc, format!("'{what}' takes a container, then {{ properties }} and an index if wanted, as in {what}(board, {{ }}, 0)"));
            return unknown(e);
        }

        let ce = &e.a[0];
        let bx = if ce.kind == ExprKind::Ident && !self.is_local_or_param(env, &ce.text) { self.container_named(f, &ce.text, env) } else { None };
        let celoc = ce.loc;
        match bx {
            None => self.d.error(celoc, format!("the first argument of '{what}' is a container, named by its id")),
            Some(b) if !can_create_into(f.elem(b)) => self.d.error(
                celoc,
                format!(
                    "'{}' ({}) cannot hold created children; create into an Item, a Rectangle, a layout, a positioner or a Flickable",
                    element_name(f.elem(b)),
                    written_kind(f.elem(b))
                ),
            ),
            Some(b) if !sees_block_element(f, env, b) => self.d.error(
                celoc,
                format!("'{}' is inside a repeated block, and there is one of it per copy; create into it from inside that block", element_name(f.elem(b))),
            ),
            Some(b) if blk.is_some_and(|k| !inside_scope(f, f.elem(b).owning_repeat, f.elem(k).owning_repeat)) => self.d.error(
                celoc,
                format!(
                    "'{0}' is outside the block '{ty}' is written in, and what is created into it could outlive what '{ty}' reads; create into a container inside that block",
                    element_name(f.elem(b))
                ),
            ),
            Some(b) => {
                e.ref_elem = Some(b);
                f.elem_mut(b).create_target = true;
            }
        }
        if let Some(k) = blk
            && !inside_scope(f, env.elem.and_then(|x| f.elem(x).owning_repeat), f.elem(k).owning_repeat)
        {
            self.d.error(e.loc, format!("'{ty}' is written inside a repeated block; create it from inside that block"));
        }
        let mut next = self.create_props(f, e, env, made, blk, &ty, &what, 1);
        let mut sub = env.clone();
        sub.length = false;
        if e.a.len() > next {
            let got = self.check_assign(f, &mut e.a[next], &mut sub, &Type::of(TypeKind::Int));
            self.reject_percent(&e.a[next]);
            let at = e.a[next].loc;
            self.require_assignable(f, &got, &Type::of(TypeKind::Int), at, &format!("the index of '{what}'"));
            next += 1;
        }
        if e.a.len() > next {
            self.d.error(e.a[next].loc, format!("'{what}' takes a container, then {{ properties }} and an index; this is one argument too many"));
        }
        self.wrote(env, &format!("creates a {ty}"));
        set(e, ht)
    }

    /// `h.destroy()`, and a function through a handle.
    pub fn handle_method(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, ht: &Type) -> Type {
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot call through a handle; call '{}' from a handler", e.text));
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        e.callee = Callee::HandleMethod;
        if e.text == "destroy" {
            e.ref_what = b'd';
            self.check_args(f, e, env, Some(&[]));
            self.wrote(env, "destroys through a handle");
            return set(e, Type::of(TypeKind::Void));
        }
        let Some(hc) = ht.comp else {
            let m = if item_handle(ht) {
                format!("an Item handle has destroy(); cast it to call '{0}', as in (h as Card).{0}()", e.text)
            } else {
                format!("'{}' is an inline Component: it has properties, and destroy(), but no functions", ht.name)
            };
            self.d.error(e.loc, m);
            self.check_args(f, e, env, None);
            return unknown(e);
        };
        if let Some(fi) = find_func(&f.components[hc.idx()], &e.text) {
            e.ref_what = b'f';
            e.func = Some(comp_func(hc, fi));
            let ps = f.components[hc.idx()].funcs[fi].params.clone();
            self.check_args(f, e, env, Some(&ps));
            let fd = &f.components[hc.idx()].funcs[fi];
            let (w, ret) = (format!("calls '{}' through a handle", fd.name), fd.ret.clone());
            self.wrote(env, &w);
            return set(e, ret);
        }
        self.d.error(e.loc, format!("'{}' has no function '{}'", f.components[hc.idx()].name, e.text));
        self.check_args(f, e, env, None);
        unknown(e)
    }

    /// `x.sig.connect(f)` and disconnect: `x` a handle (as created), an element's id,
    /// the component itself (`root.picked`, or bare `picked`), or a global (`Hub.toast`).
    /// `f` a function of this component taking what the signal carries -- one form -- or
    /// the sender's handle first, then that; or another signal, emitted with what this one
    /// carries (the component's own, or a global's). The receiver is always this component:
    /// it going drops the connection, as the sender going does.
    pub fn connect_call(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        e.callee = Callee::Connect;
        e.ref_what = if e.text == "connect" { b'c' } else { b'x' };
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot {0}; {0} from a handler", e.text));
            return unknown(e);
        }
        let Some(c) = env.comp.filter(|_| env.info) else {
            self.d.error(e.loc, format!("'{}' is for a component's handlers and functions", e.text));
            return unknown(e);
        };
        let croot = f.components[c.idx()].root;
        let cname = f.components[c.idx()].name.clone();
        let mut sig = e.object.take().expect("a signal");
        let signame = sig.text.clone();
        let sloc = sig.loc;
        let has_sx = sig.kind == ExprKind::Member && !sig.a.is_empty();

        // Who sends it.
        let mut cn = Connection::default();
        let mut sender_type = Type::default(); // the handle a sender-first function takes
        let mut sigs: Option<Vec<CallbackDecl>> = None;
        let mut sender_name = String::new();
        let ident = has_sx && sig.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &sig.a[0].text);
        let sxtext = if has_sx { sig.a[0].text.clone() } else { String::new() };
        let found = if ident { self.current_info.as_ref().and_then(|i| find_id(f, i, &sxtext, env.elem)) } else { None };
        let result: Option<Type> = 'who: {
            if !has_sx || (ident && sxtext == cname) || (ident && found.is_some() && found == croot && croot.is_some()) {
                cn.sender = Sender::ViaSelf;
            } else if let Some(el) = found {
                let Some(ic) = f.elem(el).instance_of else {
                    let m = format!(
                        "'{sxtext}' is a {}, whose signals are heard with on{}: or a Connections, not connect()",
                        f.elem(el).kind,
                        upper_first(&signame)
                    );
                    self.d.error(sloc, m);
                    break 'who Some(Type::default());
                };
                // One per copy: named from inside its own copy (the copy's own handler), or
                // not at all.
                let own = f.elem(el).owning_repeat;
                let mut same_copy = own.is_none();
                let mut r = env.elem.and_then(|x| f.elem(x).owning_repeat);
                while let Some(x) = r
                    && !same_copy
                {
                    same_copy = Some(x) == own;
                    r = f.elem(x).owning_repeat;
                }
                if !same_copy {
                    let up = upper_first(&signame);
                    self.d.error(
                        sloc,
                        format!("'{sxtext}' is inside a repeated block, one per copy: connect to it from inside that block, hear its '{signame}' with on{up}: there, or connect through a handle"),
                    );
                    break 'who Some(Type::default());
                }
                cn.sender = Sender::ViaElement;
                cn.elem = Some(el);
                cn.from = Some(ic);
            } else if ident && let Some(g) = self.find_global(&sxtext) {
                cn.sender = Sender::ViaGlobal;
                cn.global = Some(g);
                sigs = Some(f.globals[g.idx()].signals.clone());
                sender_name = f.globals[g.idx()].name.clone();
            } else {
                let mut sub = env.clone();
                sub.length = false;
                let ht = self.check(f, &mut sig.a[0], &mut sub, Type::default());
                if ht.kind != TypeKind::Handle {
                    if ht.kind != TypeKind::Unknown {
                        self.d.error(
                            e.loc,
                            format!("'{0}' is a signal's, reached through a handle, an id, the component or a global, as in card.closed.{0}(onClosed)", e.text),
                        );
                    }
                    break 'who Some(Type::default());
                }
                let Some(hc) = ht.comp else {
                    let m = if item_handle(&ht) {
                        format!("an Item handle has no signals; cast it, as in (h as Card).{signame}.{}(f)", e.text)
                    } else {
                        format!("'{}' is an inline Component, which has no signals", ht.name)
                    };
                    self.d.error(e.loc, m);
                    break 'who Some(Type::default());
                };
                cn.sender = Sender::ViaHandle;
                cn.from = Some(hc);
                sender_type = ht;
            }
            None
        };
        e.object = Some(sig);
        if let Some(t) = result {
            e.ty = t;
            return e.ty.clone();
        }
        if cn.sender == Sender::ViaSelf {
            cn.from = Some(c);
        }
        if let Some(fc) = cn.from {
            sigs = Some(f.components[fc.idx()].callbacks.clone());
            sender_name = f.components[fc.idx()].name.clone();
            if sender_type.kind != TypeKind::Handle {
                sender_type = handle_type(&f.components[fc.idx()].name, Some(fc));
            }
        }

        let sigs = sigs.unwrap_or_default();
        if let Some(i) = sigs.iter().rposition(|k| k.name == signame) {
            cn.signal = i as i32;
        }
        if cn.signal < 0 {
            self.d.error(sloc, format!("'{sender_name}' has no signal '{signame}'"));
            return unknown(e);
        }
        let k = sigs[cn.signal as usize].clone();

        if e.a.len() != 1 {
            self.d.error(e.loc, format!("'{}' takes one function or signal", e.text));
            return unknown(e);
        }

        // Signal to signal: this component's own, or a global's.
        {
            let to = &e.a[0];
            let callbacks = f.components[c.idx()].callbacks.clone();
            let mut fwd: Option<CallbackDecl> = None;
            if to.kind == ExprKind::Ident && !self.is_local_or_param(env, &to.text) && find_func(&f.components[c.idx()], &to.text).is_none() {
                for (i, cb) in callbacks.iter().enumerate() {
                    if cb.name == to.text {
                        cn.fwd_own = i as i32;
                        fwd = Some(cb.clone());
                    }
                }
            }
            if to.kind == ExprKind::Member && !to.a.is_empty() && to.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &to.a[0].text) {
                if let Some(g) = self.find_global(&to.a[0].text) {
                    for (i, gs) in f.globals[g.idx()].signals.iter().enumerate() {
                        if gs.name == to.text {
                            cn.fwd_global = Some(g);
                            cn.fwd_global_sig = i as i32;
                            fwd = Some(gs.clone());
                        }
                    }
                }
                let at_root = croot.is_some() && self.current_info.as_ref().and_then(|i| find_id(f, i, &to.a[0].text, env.elem)) == croot;
                if fwd.is_none() && (to.a[0].text == cname || at_root) {
                    for (i, cb) in callbacks.iter().enumerate() {
                        if cb.name == to.text {
                            cn.fwd_own = i as i32;
                            fwd = Some(cb.clone());
                        }
                    }
                }
            }
            if let Some(fwd) = fwd {
                // The rule: the target takes the first arguments, of the same types.
                let ok = fwd.params.len() <= k.params.len() && fwd.params.iter().zip(&k.params).all(|(a, b)| a.ty == b.ty);
                let toloc = to.loc;
                if !ok {
                    self.d.error(toloc, format!("'{}' cannot be emitted with what '{}' carries: it has to take the first of its arguments, of the same types", fwd.name, k.name));
                    return unknown(e);
                }
                if cn.fwd_global.is_some() && cn.sender == Sender::ViaGlobal && cn.global == cn.fwd_global && cn.signal == cn.fwd_global_sig {
                    self.d.error(toloc, format!("'{}' connected to itself would emit itself forever", k.name));
                    return unknown(e);
                }
                if cn.fwd_own >= 0 && cn.sender == Sender::ViaSelf && cn.signal == cn.fwd_own {
                    self.d.error(toloc, format!("'{}' connected to itself would emit itself forever", k.name));
                    return unknown(e);
                }
                return self.connect_done(f, e, env, cn, &k);
            }
        }

        let mut form = "(".to_string();
        let mut first = format!("(sender: {sender_name}");
        for (i, p) in k.params.iter().enumerate() {
            let one = format!("{}: {}", if p.name.is_empty() { "x" } else { &p.name }, type_name(&p.ty));
            if i > 0 {
                form += ", ";
            }
            form += &one;
            first += &format!(", {one}");
        }
        form += ")";
        first += ")";
        let want = if cn.sender == Sender::ViaGlobal { form } else { format!("{form} or f{first}") };

        let fi = if e.a[0].kind == ExprKind::Ident { find_func(&f.components[c.idx()], &e.a[0].text) } else { None };
        if let Some(i) = fi
            && f.components[c.idx()].funcs[i].name.starts_with("dil_arrow")
        {
            let to = clone_expr(&e.a[0]);
            self.arrow_captures(f, &to, env); // `h.closed.connect(() => use(n))`
        }
        let Some(fi) = fi else {
            self.d.error(e.loc, format!("'{0}' takes a function of this component, f{want}, or a signal to emit, as in {sender_name}.{1}.{0}(f)", e.text, k.name));
            return unknown(e);
        };

        // Which form: by how many it takes. The plain one when it takes as many as the signal
        // carries; the sender first when one more (not a global's, which has no handle).
        let n = k.params.len();
        let np = f.components[c.idx()].funcs[fi].params.len();
        cn.with_sender = cn.sender != Sender::ViaGlobal && np == n + 1;
        let mut ok = np == n || cn.with_sender;
        let skip = usize::from(cn.with_sender);
        // `h.closed.connect((sender) => ...)`: an arrow's untyped parameters are what the
        // signal passes (dilc review 2026-10-19).
        if ok {
            let fd = &mut f.components[c.idx()].funcs[fi];
            for i in 0..fd.params.len() {
                if fd.params[i].inferred && fd.params[i].ty.kind == TypeKind::Unknown {
                    fd.params[i].ty = if i < skip { sender_type.clone() } else { k.params[i - skip].ty.clone() };
                    fd.params[i].inferred = false;
                }
            }
        }
        // Its types known now: checked now, as a call would have it (an arrow whose
        // parameters only the signal says).
        if ok && fi < self.fncheck.fn_state.len() && self.fncheck.fn_state[fi] == 0 && !params_pending_of(&f.components[c.idx()].funcs[fi]) {
            self.ensure_function(f, c, fi as i32);
            if self.fncheck.fns_ready {
                self.close_lazy(f, c, fi as i32);
            }
        }
        let fd = &f.components[c.idx()].funcs[fi];
        if ok && cn.with_sender {
            let ft = &fd.params[0].ty;
            ok = ft.kind == TypeKind::Handle && (ft.comp.is_none() || ft.comp == cn.from);
        }
        for i in 0..n {
            if !ok {
                break;
            }
            ok = fd.params[i + skip].ty == k.params[i].ty;
        }
        let toloc = e.a[0].loc;
        if !ok {
            self.d.error(toloc, format!("'{}' is not something '{}' can call: it takes what the signal carries, f{want}", fd.name, k.name));
            return unknown(e);
        }
        if fd.ret.kind != TypeKind::Void {
            self.d.error(toloc, format!("'{}' returns a value, which nothing would read; a function a signal calls returns nothing", fd.name));
        }
        cn.r#fn = Some(comp_func(c, fi));
        self.connect_done(f, e, env, cn, &k)
    }

    /// The connection, once per what it joins: its trampoline is declared on this component.
    fn connect_done(&mut self, f: &File, e: &mut Expr, env: &mut Env, cn: Connection, k: &CallbackDecl) -> Type {
        let cs = &mut self.current_info.as_mut().expect("an Info").connections;
        let at = match cs.iter().rposition(|x| x.same(&cn)) {
            Some(i) => i,
            None => {
                cs.push(cn.clone());
                cs.len() - 1
            }
        };
        e.prop_index = at as i32;
        e.func = cn.r#fn;
        e.ref_elem = cn.elem;
        e.qual = f.components[env.comp.expect("a component").idx()].name.clone();
        let w = format!("{}s to '{}'", e.text, k.name);
        self.wrote(env, &w);
        set(e, Type::of(TypeKind::Void))
    }

    pub fn through_read(&mut self, _f: &mut File, e: &mut Expr, env: &mut Env, bt: &Type) -> Type {
        let window = bt.name == "Window";
        let Some(m) = through_member(window, &e.text) else {
            let msg = if window {
                format!("a Window has x, y, width, height, visibility, visible and title; not '{}'", e.text)
            } else {
                format!(
                    "an element value has x, y, width, height, visible and opacity (and a Flickable's contentY, contentHeight, dragging, moving and atYBeginning); not '{}'",
                    e.text
                )
            };
            self.d.error(e.loc, msg);
            return unknown(e);
        };
        e.r#ref = Ref::Through;
        e.ref_what = m.what;
        e.through_window = window;
        if let Some(at) = env.slot {
            let b = &e.a[0];
            let key = match b.r#ref {
                Ref::Prop => format!("p:{}", b.text),
                Ref::ElemRef => format!("e:{}", b.text),
                _ => String::new(),
            };
            if key.is_empty() {
                self.d.error(e.loc, "a binding reads through an element held in a property of the component, or named by its id; read this one in a handler");
            } else {
                // (the base as checked, as DIL's pointer to it is: the poll reads it)
                let tr = ThroughRead { key, base: Some(Box::new(b.clone())), what: m.what, window, ..ThroughRead::default() };
                self.slot_mut(at).through_reads.push(tr);
            }
        }
        set(e, Type::of(m.ty))
    }

    pub fn through_write(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) {
        let mut sub = env.clone();
        sub.length = false;
        let t = s.target.as_deref_mut().expect("a target");
        let bt = self.check(f, &mut t.a[0], &mut sub, Type::default());
        let window = bt.name == "Window";
        if !window {
            self.d.error(t.loc, "an element value is read through, not written; a Window's x, y, width, height, visibility, visible and title are the ones to write");
            return;
        }
        let Some(m) = through_member(true, &t.text) else {
            self.d.error(t.loc, format!("a Window has x, y, width, height, visibility, visible and title; not '{}'", t.text));
            return;
        };
        t.r#ref = Ref::Through;
        t.ref_what = m.what;
        t.through_window = true;
        let what = format!("'{}'", t.text);
        s.tgt = Target::Through;
        self.wrote(env, "moves a window");
        let v = s.value.as_deref_mut().expect("a value");
        let got = self.check_assign(f, v, &mut sub, &Type::of(m.ty));
        self.reject_percent(v);
        let vloc = v.loc;
        self.require_assignable(f, &got, &Type::of(m.ty), vloc, &what);
    }

    /// A function written in a delegate, at a call: its parameters as locals given the
    /// arguments, then its body -- `env`
    /// is the call's (its arguments are checked there); `body_elem` the element the function
    /// is written on, where its body is checked.
    pub fn inline_call(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, fr: FuncRef, body_elem: Option<ElemId>) -> Type {
        let fd = self.func_decl(f, fr).clone();
        if e.a.len() != fd.params.len() {
            self.d.error(e.loc, format!("'{}' takes {} argument(s), got {}", fd.name, fd.params.len(), e.a.len()));
            return unknown(e);
        }
        let mut body = Body::default();
        for (p, a) in fd.params.iter().zip(std::mem::take(&mut e.a)) {
            let mut l = Stmt::new(StmtKind::Let, a.loc);
            l.name = p.name.clone();
            l.decl = p.ty.clone();
            l.value = Some(Box::new(a));
            body.stmts.push(l);
        }
        for s in &fd.body.stmts {
            body.stmts.push(clone_stmt(s));
        }
        let mut x = Expr::new(ExprKind::Stmts, e.loc);
        x.block = Some(Rc::new(std::cell::RefCell::new(body)));
        x.inline_fn = true;
        x.inline_params = fd.params.len() as i32;
        x.inline_body_elem = body_elem;
        *e = x;
        self.block_binding(f, e, env, &fd.ret)
    }

    /// A binding written as a block.
    pub fn block_binding(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: &Type) -> Type {
        let Some(blk) = e.block.clone() else { return unknown(e) };
        if want.kind == TypeKind::Unknown || (want.kind == TypeKind::Void && !e.inline_fn) {
            self.d.error(e.loc, "a binding written as a block needs a property of a known type to give its value to");
            return unknown(e);
        }
        // The body out of its cell while it is checked (D14).
        let mut body = std::mem::take(&mut *blk.borrow_mut());
        // `{ selected ? 1 : 0 }`: a block ending in a value gives it, as JavaScript's
        // completion value does.
        if !e.inline_fn
            && let Some(last) = body.stmts.last_mut()
            && last.kind == StmtKind::Expr
            && last.value.is_some()
        {
            last.kind = StmtKind::Return;
        }
        let sc = self.scratch.scope(Vec::new());
        let bi = self.scratch.body(std::mem::take(&mut body.locals));
        let mut sub = env.clone();
        sub.func = None;
        sub.body = Some(bi);
        sub.scope = Some(sc);
        sub.loops = 0;
        sub.block_ret = Some(want.clone());
        sub.handler_ret = Type::of(TypeKind::Void);
        let flow;
        // An inlined function's body on the element it is written on (inline_body_elem);
        // its arguments, the lets, where the call is.
        let mut body_sub = sub.clone();
        if e.inline_fn && e.inline_body_elem.is_some() {
            body_sub.elem = e.inline_body_elem;
        }
        let ip = e.inline_params.max(0) as usize;
        if e.inline_fn
            && let (Some(csc), Some(cbody)) = (env.scope, env.body)
            && e.inline_params > 0
            && ip <= body.stmts.len()
        {
            // The arguments are the caller's (`{ let q = 3; f(q) }`): the lets that take them
            // see the caller's locals -- the same locals, by index, so the generated code
            // names them as the caller does -- and the function's own body does not.
            let had = self.scratch.bodies[cbody].len();
            self.scratch.bodies[bi] = self.scratch.bodies[cbody].clone();
            self.scratch.scopes[sc] = self.scratch.scopes[csc].clone();
            let outer = self.scratch.scopes[sc].len();
            for s in body.stmts.iter_mut().take(ip) {
                self.stmt(f, s, &mut sub);
            }
            for i in 0..had {
                if self.scratch.bodies[bi][i].used {
                    self.scratch.bodies[cbody][i].used = true;
                }
            }
            self.scratch.scopes[sc].drain(..outer);
            let mut rest = body.stmts.split_off(ip);
            flow = self.block(f, &mut rest, &mut body_sub);
            body.stmts.extend(rest);
        } else if e.inline_fn && e.inline_body_elem.is_some() && body_sub.elem != sub.elem && e.inline_params > 0 && ip <= body.stmts.len() {
            // A binding's call (no caller locals): the lets one by one where the call is --
            // stmt(), not block(), so their locals stay in scope -- then the body on its own
            // element.
            for s in body.stmts.iter_mut().take(ip) {
                self.stmt(f, s, &mut sub);
            }
            let mut rest = body.stmts.split_off(ip);
            flow = self.block(f, &mut rest, &mut body_sub);
            body.stmts.extend(rest);
        } else {
            flow = self.block(f, &mut body.stmts, &mut body_sub);
        }
        body.locals = std::mem::take(&mut self.scratch.bodies[bi]);
        let done = |e: &mut Expr, body: Body| {
            *blk.borrow_mut() = body;
            e.block_info = if env.info { env.comp } else { None };
            e.ty = want.clone();
            e.ty.clone()
        };
        if e.inline_fn {
            return done(e, body); // a function's body: it may do anything a handler may
        }
        if flow != Flow::Exit {
            self.d.error(e.loc, "a binding written as a block must end by returning its value");
        }
        // It computes; only its own locals may change in it.
        fn writes(s: &mut Sema, b: &Block) {
            for st in b {
                if st.kind == StmtKind::Assign && st.tgt != Target::Local {
                    s.d.error(st.loc, "a binding written as a block computes a value; it cannot assign anything but its own locals");
                }
                if st.kind == StmtKind::Expr {
                    s.d.error(st.loc, "a binding written as a block computes a value; a call on its own does nothing for it");
                }
                writes(s, &st.body);
                writes(s, &st.else_body);
            }
        }
        writes(self, &body.stmts);
        done(e, body)
    }

    /// `h.valid`, and a property through a handle.
    pub fn handle_read(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, ht: &Type) -> Type {
        if in_binding(env) {
            self.d.error(
                e.loc,
                "a binding cannot read through a handle: nothing would say when what it names changes. Read it in a handler, or bind to a container's count or children",
            );
            return unknown(e);
        }
        e.r#ref = Ref::Handle;
        if e.text == "valid" {
            e.ref_what = b'v';
            self.wrote(env, "reads through a handle");
            return set(e, Type::of(TypeKind::Bool));
        }
        if item_handle(ht) {
            self.d.error(e.loc, format!("an Item handle has valid; cast it to read '{0}', as in (h as Card).{0}", e.text));
            return unknown(e);
        }
        if let Some((props, refs)) = self.handle_props_refs(f, ht)
            && let Some(i) = props.iter().position(|p| p.name == e.text && !p.is_default)
        {
            e.ref_what = b'p';
            e.handle_prop = Some(refs[i]);
            let w = format!("reads '{}' through a handle", props[i].name);
            self.wrote(env, &w);
            return set(e, props[i].ty.clone());
        }
        self.d.error(e.loc, format!("'{}' has no property '{}'", ht.name, e.text));
        unknown(e)
    }

    /// handle_props(), with where each property is.
    fn handle_props_refs(&self, f: &File, t: &Type) -> Option<(Vec<PropDecl>, Vec<PropRef>)> {
        let props = handle_props(f, t)?.to_vec();
        let refs = match (t.comp, t.tmpl) {
            (Some(c), _) => (0..props.len()).map(|i| comp_prop(c, i)).collect(),
            (None, Some(b)) => {
                let root = f.elem(b).children[0];
                (0..props.len()).map(|i| block_prop(root, i)).collect()
            }
            _ => return None,
        };
        Some((props, refs))
    }

    /// `h as Card`, and `h as Item`.
    pub fn as_cast(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        let mut sub = env.clone();
        sub.length = false;
        let from = self.check(f, &mut e.a[0], &mut sub, Type::default());
        let n = e.a[1].text.clone();
        let to = self.handle_named(f, &n, env.elem);
        if to.kind != TypeKind::Handle {
            self.d.error(e.a[1].loc, format!("'as' casts a handle to a component's type or to Item; '{n}' is neither"));
            return unknown(e);
        }
        if from.kind != TypeKind::Handle && from.kind != TypeKind::Unknown {
            self.d.error(e.loc, format!("'as' casts a handle, not a {}", type_name(&from)));
        }
        e.a[1].ty = to.clone();
        set(e, to)
    }

    /// `board.count` and `board.children`.
    pub fn created_read(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, b: ElemId) -> Type {
        if !sees_block_element(f, env, b) {
            self.d.error(e.loc, format!("'{}' is inside a repeated block, and there is one of it per copy; it can only be read from inside that block", element_name(f.elem(b))));
            return unknown(e);
        }
        e.r#ref = Ref::Created;
        e.ref_elem = Some(b);
        e.ref_what = if e.text == "count" { b'n' } else { b'c' };
        f.elem_mut(b).create_target = true;
        if let Some(at) = env.slot {
            let cs = f.elem(b).created_slot;
            if cs >= 0 {
                self.slot_mut(at).deps.push(cs);
            } else {
                self.d.error(e.loc, format!("dilc did not see this read of '{}' before checking; read it in a handler", e.text));
            }
        }
        if e.ref_what == b'n' {
            return set(e, Type::of(TypeKind::Int));
        }
        let t = Type::list_of(self.created_elem_type(f, b));
        set(e, t)
    }

    /// The type of an expression as far as it can be told without checking it: enough to
    /// see that an assignment writes through a handle.
    pub fn peek_type(&mut self, f: &mut File, x: &Expr, env: &mut Env) -> Type {
        match x.kind {
            ExprKind::Ident => {
                if let Some(sc) = env.scope
                    && let Some(l) = self.scratch.scopes[sc].iter().rev().find(|l| l.0 == x.text)
                {
                    return self.scratch.bodies[env.body.expect("a body")][l.1 as usize].ty.clone();
                }
                if let Some(p) = env.params.as_ref().and_then(|ps| ps.iter().find(|p| p.name == x.text)) {
                    return p.ty.clone();
                }
                if env.info && self.current_info.as_ref().and_then(|i| find_id(f, i, &x.text, env.elem)).is_some() {
                    return Type::default();
                }
                if let Some(c) = env.comp
                    && let Some(i) = self.find_prop(f, c, &x.text)
                {
                    return f.components[c.idx()].props[i].ty.clone();
                }
                Type::default()
            }
            ExprKind::Index => {
                let t = self.peek_type(f, &x.a[0], env);
                if t.kind == TypeKind::List { t.elem.as_deref().cloned().unwrap_or_default() } else { Type::default() }
            }
            ExprKind::Member => {
                if x.text == "children"
                    && x.a[0].kind == ExprKind::Ident
                    && !self.is_local_or_param(env, &x.a[0].text)
                    && let Some(b) = self.container_named(f, &x.a[0].text, env)
                    && can_create_into(f.elem(b))
                {
                    return Type::list_of(self.created_elem_type(f, b));
                }
                let t = self.peek_type(f, &x.a[0], env);
                if t.kind == TypeKind::Struct
                    && let Some(st) = t.st
                    && let Some(fd) = struct_decl(f, st).fields.iter().find(|fd| fd.name == x.text)
                {
                    return fd.ty.clone();
                }
                if let Some(props) = handle_props(f, &t)
                    && let Some(p) = props.iter().find(|p| p.name == x.text)
                {
                    return p.ty.clone();
                }
                Type::default()
            }
            ExprKind::Binary if x.op == "as" && x.a.len() == 2 => self.handle_named(f, &x.a[1].text, env.elem),
            _ => Type::default(),
        }
    }

    /// `card.title = v`, and `card.parent = board`.
    pub fn handle_write(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) {
        let mut sub = env.clone();
        sub.length = false;
        let t = s.target.as_deref_mut().expect("a target");
        let ht = self.check(f, &mut t.a[0], &mut sub, Type::default());
        if ht.kind != TypeKind::Handle {
            return;
        }
        let (tloc, ttext) = (t.loc, t.text.clone());

        if ttext == "parent" {
            let v = s.value.as_deref().expect("a value");
            let b = if v.kind == ExprKind::Ident && !self.is_local_or_param(env, &v.text) { self.container_named(f, &v.text, env) } else { None };
            let Some(b) = b else {
                self.d.error(v.loc, "an instance's parent is a container named by its id, as in card.parent = board");
                return;
            };
            if !can_create_into(f.elem(b)) {
                self.d.error(v.loc, format!("'{}' ({}) cannot hold created children", element_name(f.elem(b)), written_kind(f.elem(b))));
                return;
            }
            if !sees_block_element(f, env, b) {
                self.d.error(
                    v.loc,
                    format!("'{}' is inside a repeated block, and there is one of it per copy; move into it from inside that block", element_name(f.elem(b))),
                );
                return;
            }
            f.elem_mut(b).create_target = true;
            s.tgt = Target::HandleParent;
            s.elem = Some(b);
            let w = format!("moves an instance into '{}'", element_name(f.elem(b)));
            self.wrote(env, &w);
            return;
        }
        if ttext == "valid" {
            self.d.error(tloc, "'valid' says whether a handle names an instance, and cannot be assigned; destroy() the instance instead");
            return;
        }
        if item_handle(&ht) {
            self.d.error(tloc, format!("an Item handle cannot be written through; cast it, as in (h as Card).{ttext} = ..."));
            return;
        }
        let found = self.handle_props_refs(f, &ht).and_then(|(props, refs)| {
            let i = props.iter().rposition(|q| q.name == ttext && !q.is_default)?;
            Some((props[i].clone(), refs[i]))
        });
        let Some((p, pr)) = found else {
            self.d.error(tloc, format!("'{}' has no property '{ttext}'", ht.name));
            return;
        };
        if p.readonly || p.derived {
            let how = if p.derived { "computed inside " } else { "readonly in " };
            self.d.error(tloc, format!("'{ttext}' is {how}{}, so it cannot be assigned here", ht.name));
            return;
        }
        if !p.bind_native.is_empty() {
            self.d.error(tloc, format!("'{ttext}' is bound to C++ inside {} and cannot be assigned here", ht.name));
            return;
        }
        s.tgt = Target::HandleProp;
        s.prop = Some(pr);
        if ht.tmpl.is_some() || (ht.comp.is_some() && ht.comp == self.decl.current_comp) {
            self.given.push((tloc, pr)); // whether it is computed is not known yet
        }
        self.wrote(env, &format!("assigns '{ttext}' through a handle"));
        let v = s.value.as_deref_mut().expect("a value");
        let got = self.check_assign(f, v, &mut sub, &p.ty);
        self.reject_percent(v);
        let vloc = v.loc;
        self.require_assignable(f, &got, &p.ty, vloc, &format!("'{ttext}'"));
    }

    pub fn check_args(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, params: Option<&[Param]>) {
        // A call that stops short of parameters with defaults passes the defaults: a copy of
        // each literal is put into the call itself.
        if let Some(ps) = params
            && e.a.len() < ps.len()
            && ps[e.a.len()..].iter().all(|p| p.def.is_some())
        {
            for p in &ps[e.a.len()..] {
                let mut d = clone_expr(p.def.as_deref().expect("checked"));
                d.loc = e.loc;
                e.a.push(d);
            }
        }
        if let Some(ps) = params
            && ps.len() != e.a.len()
        {
            let mut least = ps.len();
            while least > 0 && ps[least - 1].def.is_some() {
                least -= 1;
            }
            let range = if least < ps.len() { format!("{least} to ") } else { String::new() };
            self.d.error(e.loc, format!("'{}' takes {range}{} argument(s), got {}", e.text, ps.len(), e.a.len()));
        }

        for i in 0..e.a.len() {
            let has = params.is_some_and(|ps| i < ps.len());
            let want = if has { params.expect("checked")[i].ty.clone() } else { Type::default() };
            let mut sub = env.clone();
            sub.length = false; // arguments are plain values, never lengths
            let got = self.check_assign(f, &mut e.a[i], &mut sub, &want);
            if has {
                let what = format!("argument {} of '{}'", i + 1, e.text);
                let at = e.a[i].loc;
                self.require_assignable(f, &got, &want, at, &what);
            }
            // A MouseEvent goes in by reference (an event object): only a value that lives
            // on is passed -- the handler's event, a local, or the caller's own MouseEvent
            // parameter.
            if has && params.expect("checked")[i].by_ref {
                let a = &e.a[i];
                let mut ok = a.kind == ExprKind::Ident && a.r#ref == Ref::Local;
                if a.kind == ExprKind::Ident
                    && a.r#ref == Ref::Param
                    && let Some(ps) = &env.params
                {
                    ok = ok || ps.iter().any(|p| p.name == a.text && p.by_ref);
                }
                if !ok {
                    self.d.error(
                        a.loc,
                        format!(
                            "argument {} of '{}' is a MouseEvent, which the function may change (mouse.accepted); pass the handler's event, a let or a MouseEvent parameter, not a value made here",
                            i + 1,
                            e.text
                        ),
                    );
                }
            }
        }
    }
}
