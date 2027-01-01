//! run()'s element lowerings (dil_sema.cpp 8288..9412): settings_elements,
//! window_connections, window_closing, alias_identities, layout_fill_defaults, and the
//! rest as they are ported. Each says in its own words what way of writing it turns
//! into DIL's.

use super::run::Sema;
use crate::ast::{Assignment, Block, ElemId, Expr, ExprKind, File, Handler, PropDecl, Stmt, StmtKind, Type, TypeKind};
use crate::diag::Loc;

fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

fn bool_lit(loc: Loc, b: bool) -> Expr {
    let mut x = Expr::new(ExprKind::BoolLit, loc);
    x.bval = b;
    x
}

/// `base.name`.
fn member(loc: Loc, base: &str, name: &str) -> Expr {
    let mut read = Expr::new(ExprKind::Member, loc);
    read.text = name.into();
    read.a.push(ident(loc, base));
    read
}

/// `onFooChanged` for the property `foo`.
fn changed_handler_name(prop: &str) -> String {
    format!("on{}{}Changed", prop[..1].to_ascii_uppercase(), &prop[1..])
}

/// Every expression a component's pass rewrites in place, in dilc's order: its
/// properties' values, its functions' bodies, then the tree's values, handlers and (with
/// `states`) its states' `when`s and changes. `x` rewrites one expression and walks into
/// it as it sees fit.
fn rewrite_component(f: &mut File, ci: usize, states: bool, x: &mut dyn FnMut(&mut Expr)) {
    let mut props = std::mem::take(&mut f.components[ci].props);
    for pd in &mut props {
        if let Some(v) = &mut pd.init {
            x(v);
        }
    }
    f.components[ci].props = props;
    let mut funcs = std::mem::take(&mut f.components[ci].funcs);
    for func in &mut funcs {
        rewrite_block(&mut func.body.stmts, x);
    }
    f.components[ci].funcs = funcs;
    if let Some(r) = f.components[ci].root {
        rewrite_elem(f, r, states, x);
    }
}

fn rewrite_block(b: &mut Block, x: &mut dyn FnMut(&mut Expr)) {
    for st in b.iter_mut() {
        for e in [&mut st.target, &mut st.value, &mut st.end].into_iter().flatten() {
            x(e);
        }
        rewrite_block(&mut st.body, x);
        rewrite_block(&mut st.else_body, x);
    }
}

fn rewrite_elem(f: &mut File, e: ElemId, states: bool, x: &mut dyn FnMut(&mut Expr)) {
    let el = f.elem_mut(e);
    for a in &mut el.props {
        if let Some(v) = &mut a.value {
            x(v);
        }
    }
    for h in &mut el.handlers {
        rewrite_block(&mut h.body.stmts, x);
    }
    if states {
        for st in &mut el.states {
            if let Some(w) = &mut st.when {
                x(w);
            }
            for ch in &mut st.changes {
                if let Some(v) = &mut ch.value {
                    x(v);
                }
            }
        }
    }
    for ch in f.elem(e).children.clone() {
        rewrite_elem(f, ch, states, x);
    }
}

/// Walks into `x`'s object, operands and holes with `go`.
fn walk_into(x: &mut Expr, go: &mut dyn FnMut(&mut Expr)) {
    if let Some(o) = &mut x.object {
        go(o);
    }
    for a in &mut x.a {
        go(a);
    }
    for p in &mut x.parts {
        if let Some(e) = &mut p.expr {
            go(e);
        }
    }
}

// ---- layout_fill_defaults ----

/// A layout inside a layout whose child fills: the inner one fills too, as
/// Layout.fillWidth of a child propagates to a nested layout's implicit fill.
pub fn layout_fill_defaults(f: &mut File, ci: usize) {
    if let Some(r) = f.components[ci].root {
        fill_visit(f, r, None);
    }
}

fn fill_visit(f: &mut File, e: ElemId, parent: Option<ElemId>) {
    // parents are not linked yet at this point: the walk carries them
    for ch in f.elem(e).children.clone() {
        fill_visit(f, ch, Some(e));
    }
    let is_layout = |k: &str| matches!(k, "RowLayout" | "ColumnLayout" | "GridLayout" | "HorizontalLayout" | "VerticalLayout");
    let Some(parent) = parent else { return };
    if !is_layout(&f.elem(e).kind) || !is_layout(&f.elem(parent).kind) {
        return;
    }
    for n in ["Layout.fillWidth", "Layout.fillHeight"] {
        if f.elem(e).props.iter().any(|a| a.name == n) {
            continue;
        }
        let literal_true = |c: ElemId| f.elem(c).props.iter().any(|a| a.name == n && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::BoolLit && v.bval));
        if f.elem(e).children.iter().any(|&c| literal_true(c)) {
            let loc = f.elem(e).loc;
            f.elem_mut(e).props.push(Assignment::new(loc, n, Some(Box::new(bool_lit(loc, true)))));
        }
    }
}

// ---- alias_identities ----

/// `text: title` on the element `title` is an alias of: the property bound to itself,
/// which reads as no binding at all. Dropped, rather than reported as a cycle.
pub fn alias_identities(f: &mut File, ci: usize) {
    if let Some(r) = f.components[ci].root {
        alias_visit(f, ci, r);
    }
}

fn alias_visit(f: &mut File, ci: usize, e: ElemId) {
    if !f.elem(e).id.is_empty() {
        let id = f.elem(e).id.clone();
        let c = &f.components[ci];
        let same = |a: &Assignment| {
            a.value.as_ref().is_some_and(|v| v.kind == ExprKind::Ident)
                && c.props.iter().any(|p| p.is_alias && Some(&p.name) == a.value.as_ref().map(|v| &v.text) && p.alias_obj == id && p.alias_prop == a.name)
        };
        let keep: Vec<bool> = f.elem(e).props.iter().map(|a| !same(a)).collect();
        let mut k = keep.iter();
        f.elem_mut(e).props.retain(|_| *k.next().expect("one per prop"));
    }
    for ch in f.elem(e).children.clone() {
        alias_visit(f, ci, ch);
    }
}

// ---- window_closing ----

const ACCEPTED: &str = "dil_close_accepted";

/// `dil_close_accepted`, or its negation.
fn closing_result(negate: bool, at: Loc) -> Box<Expr> {
    let v = ident(at, ACCEPTED);
    if !negate {
        return Box::new(v);
    }
    let mut n = Expr::new(ExprKind::Unary, at);
    n.op = "!".into();
    n.a.push(v);
    Box::new(n)
}

fn closing_expr(x: &mut Expr, param: &str) {
    if x.kind == ExprKind::Member && x.text == "accepted" && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == param {
        *x = ident(x.loc, ACCEPTED);
        return;
    }
    walk_into(x, &mut |e| closing_expr(e, param));
}

fn closing_block(b: &mut Block, param: &str, negate: bool) {
    for st in b.iter_mut() {
        if st.kind == StmtKind::Return && st.value.is_none() {
            st.value = Some(closing_result(negate, st.loc));
        }
        for e in [&mut st.target, &mut st.value, &mut st.end].into_iter().flatten() {
            closing_expr(e, param);
        }
        closing_block(&mut st.body, param, negate);
        closing_block(&mut st.else_body, param, negate);
    }
}

/// `close.accepted = false` becomes the handler's answer: a local it returns.
fn lower_closing(h: &mut Handler, negate: bool) {
    if h.merged {
        // each answers for itself: the first to refuse is the answer
        for s in h.body.stmts.iter_mut().filter(|s| !s.is_native) {
            closing_body(&mut s.body, s.handler_params.first(), negate, s.loc);
        }
        let mut ret = Stmt::new(StmtKind::Return, h.loc);
        ret.value = Some(Box::new(bool_lit(h.loc, !negate)));
        h.body.stmts.push(ret);
    } else if !h.is_native {
        closing_body(&mut h.body.stmts, h.param_names.first(), negate, h.loc);
    }
    h.param_names.clear();
    h.has_param_list = false;
}

/// One handler's statements; `param` is what they call the close event.
fn closing_body(stmts: &mut Block, param: Option<&String>, negate: bool, at: Loc) {
    closing_block(stmts, param.map_or("close", |p| p.as_str()), negate);
    let mut let_ = Stmt::new(StmtKind::Let, at);
    let_.name = ACCEPTED.into();
    let_.value = Some(Box::new(bool_lit(at, true)));
    stmts.insert(0, let_);
    if stmts.last().is_some_and(|s| s.kind == StmtKind::Return) {
        return; // it ends with one of its own, which returns the answer now
    }
    let mut ret = Stmt::new(StmtKind::Return, at);
    ret.value = Some(closing_result(negate, at));
    stmts.push(ret);
}

/// onClosing.
pub fn window_closing(f: &mut File, ci: usize) {
    if let Some(r) = f.components[ci].root {
        closing_visit(f, ci, r);
    }
}

fn closing_visit(f: &mut File, ci: usize, e: ElemId) {
    let c = &f.components[ci];
    let is_root = c.root == Some(e);
    let window_base = is_root && c.name != "Window" && c.ancestors.iter().any(|a| a == "Window");
    let app_base = c.ancestors.iter().any(|a| a == "ApplicationWindow");
    let el = f.elem_mut(e);
    let kind = el.kind.clone();
    for h in &mut el.handlers {
        if h.name != "onClosing" {
            continue;
        }
        // a Window, or the root of a component built on one (`DocWin : Window`)
        if kind == "Window" || window_base {
            lower_closing(h, false);
            h.name = "dil_closing".into();
            h.function_value = true;
        } else if is_root && (kind == "ApplicationWindow" || app_base) {
            // the app's window: asked when the user closes it (the host, through
            // app_window), and -- with no onBackPressed of its own on the root -- at Back
            // too, as a phone closes one
            lower_closing(h, true);
            h.name = "onAppClosing".into();
            h.app_closing = true;
        }
    }
    for ch in f.elem(e).children.clone() {
        closing_visit(f, ci, ch);
    }
}

// ---- window_connections ----

/// What an element value has, read through it (dil_window.h): name, what, type.
pub struct ThroughMember {
    pub name: &'static str,
    pub what: u8,
    pub ty: TypeKind,
}

const fn tm(name: &'static str, what: u8, ty: TypeKind) -> ThroughMember {
    ThroughMember { name, what, ty }
}

static THROUGH_WINDOW: &[ThroughMember] = &[
    tm("x", b'x', TypeKind::Int),
    tm("y", b'y', TypeKind::Int),
    tm("width", b'w', TypeKind::Int),
    tm("height", b'h', TypeKind::Int),
    tm("visibility", b'V', TypeKind::Int),
    tm("visible", b'v', TypeKind::Bool),
    tm("title", b't', TypeKind::String),
];

static THROUGH_ELEMENT: &[ThroughMember] = &[
    tm("x", b'x', TypeKind::Real),
    tm("y", b'y', TypeKind::Real),
    tm("width", b'w', TypeKind::Real),
    tm("height", b'h', TypeKind::Real),
    tm("visible", b'v', TypeKind::Bool),
    tm("opacity", b'o', TypeKind::Real),
    // a Flickable's (ListView, GridView, ScrollView...): 0 on anything else
    tm("contentY", b'C', TypeKind::Real),
    tm("contentHeight", b'K', TypeKind::Real),
    tm("dragging", b'd', TypeKind::Bool),
    tm("moving", b'm', TypeKind::Bool),
    tm("atYBeginning", b'b', TypeKind::Bool),
    tm("pullDistance", b'P', TypeKind::Real),
    tm("refreshCount", b'Q', TypeKind::Int),
    tm("refreshing", b'R', TypeKind::Bool),
];

pub fn through_member(window: bool, n: &str) -> Option<&'static ThroughMember> {
    (if window { THROUGH_WINDOW } else { THROUGH_ELEMENT }).iter().find(|m| m.name == n)
}

/// ApplicationWindow's visibility names, which are the Window global's.
const VISIBILITY: [&str; 6] = ["Hidden", "AutomaticVisibility", "Windowed", "Minimized", "Maximized", "FullScreen"];

fn visibility_expr(x: &mut Expr) {
    if x.kind == ExprKind::Member && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == "ApplicationWindow" && VISIBILITY.contains(&x.text.as_str()) {
        x.a[0].text = "Window".into();
    }
    walk_into(x, &mut visibility_expr);
}

impl Sema<'_> {
    /// A Connections on a Window or an element held in a property, and ApplicationWindow's
    /// visibility names.
    pub fn window_connections(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let mut made = 0;
        self.connections_visit(f, ci, root, root, &mut made);
        rewrite_component(f, ci, false, &mut visibility_expr);
    }

    fn connections_visit(&mut self, f: &mut File, ci: usize, root: ElemId, e: ElemId, made: &mut i32) {
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let k = f.elem(e).children[i];
            if f.elem(k).kind != "Connections" {
                self.connections_visit(f, ci, root, k, made);
                i += 1;
                continue;
            }
            // the last `target:` written
            let target = f.elem(k).props.iter().rfind(|a| a.name == "target").and_then(|a| a.value.as_ref()).filter(|v| v.kind == ExprKind::Ident).map(|v| v.text.clone());
            // held: a property of the component that is a Window or an element
            let held = target.as_ref().and_then(|t| {
                let p = f.components[ci].props.iter().find(|p| &p.name == t && !p.is_alias)?;
                let named_window = p.ty.kind == TypeKind::Named && p.ty.name == "Window";
                let elem = p.ty.kind == TypeKind::Element;
                (named_window || elem).then_some(named_window || (elem && p.ty.name == "Window"))
            });
            let (Some(target), Some(window)) = (target, held) else {
                i += 1;
                continue;
            };
            let handlers = std::mem::take(&mut f.elem_mut(k).handlers);
            let mut kept = Vec::new();
            for mut h in handlers {
                let n = h.name.clone();
                if n.len() < 10 || !n.starts_with("on") || !n.ends_with("Changed") {
                    kept.push(h);
                    continue;
                }
                let mut m = n[2..n.len() - 7].to_string();
                m[..1].make_ascii_lowercase();
                let Some(t) = through_member(window, &m) else {
                    let what = if window { "a Window" } else { "an element value" };
                    self.d.error(h.loc, format!("{what} has no '{m}' to watch"));
                    continue;
                };
                *made += 1;
                let p = PropDecl {
                    loc: h.loc,
                    name: format!("dil_conn{made}_{m}"),
                    ty: Type::of(t.ty),
                    init: Some(Box::new(member(h.loc, &target, &m))),
                    ..PropDecl::new()
                };
                h.name = changed_handler_name(&p.name);
                h.has_param_list = false;
                h.param_names.clear();
                f.components[ci].props.push(p);
                f.elem_mut(root).handlers.push(h);
            }
            let empty = kept.is_empty();
            f.elem_mut(k).handlers = kept;
            if empty {
                f.elem_mut(e).children.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// Settings: persist properties of the component.
    pub fn settings_elements(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let mut moved: Vec<(String, String, String)> = Vec::new(); // id, name, prop
        let mut made = 0;
        self.settings_visit(f, ci, root, &mut moved, &mut made);
        if moved.is_empty() {
            return;
        }
        // `<id>.<name>` is the component's property now
        fn expr(x: &mut Expr, moved: &[(String, String, String)]) {
            if x.kind == ExprKind::Member
                && x.a.len() == 1
                && x.a[0].kind == ExprKind::Ident
                && let Some(m) = moved.iter().find(|m| x.a[0].text == m.0 && x.text == m.1)
            {
                x.kind = ExprKind::Ident;
                x.text = m.2.clone();
                x.a.clear();
                return;
            }
            walk_into(x, &mut |e| expr(e, moved));
        }
        rewrite_component(f, ci, true, &mut |x| expr(x, &moved));
    }

    fn settings_visit(&mut self, f: &mut File, ci: usize, e: ElemId, moved: &mut Vec<(String, String, String)>, made: &mut i32) {
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let s = f.elem(e).children[i];
            if f.elem(s).kind != "Settings" {
                self.settings_visit(f, ci, s, moved, made);
                i += 1;
                continue;
            }
            let sid = if f.elem(s).id.is_empty() {
                *made += 1;
                format!("dilSettings{made}")
            } else {
                f.elem(s).id.clone()
            };
            let mut category = String::new();
            let mut cat_prop = String::new(); // a category that is not a literal
            let mut props = std::mem::take(&mut f.elem_mut(s).props);
            for a in &mut props {
                if a.name == "category" {
                    match a.value.take() {
                        Some(v) if v.kind == ExprKind::StringLit => {
                            category = v.text.clone();
                            a.value = Some(v);
                        }
                        Some(v) => {
                            let cp = PropDecl { loc: a.loc, name: format!("dil_{sid}_category"), ty: Type::of(TypeKind::String), init: Some(v), ..PropDecl::new() };
                            cat_prop = cp.name.clone();
                            f.components[ci].props.push(cp);
                        }
                        None => {}
                    }
                } else if a.name != "location" {
                    self.d.error(a.loc, format!("a Settings has category and location, and the properties it declares; '{}' is none of them", a.name));
                }
            }
            f.elem_mut(s).props = props;
            for mut p in std::mem::take(&mut f.elem_mut(s).block_props) {
                let hidden = format!("dil_{sid}_{}", p.name);
                moved.push((sid.clone(), p.name.clone(), hidden.clone()));
                p.persist_key = if category.is_empty() { p.name.clone() } else { format!("{category}/{}", p.name) };
                p.persist_cat = cat_prop.clone();
                p.name = hidden;
                p.persist = true;
                f.components[ci].props.push(p);
            }
            f.elem_mut(e).children.remove(i);
        }
    }
}
