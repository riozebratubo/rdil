//! run()'s lowerings around instances and their handlers (dil_sema.cpp 7726..8361):
//! instance_item_changed, function_refs, root_function_values, spinbox_validators,
//! handler_events, popup_xy_writes.

use super::lower::{bump_id_generation, declares_overlay, file_component, qualify_names};
use super::run::Sema;
use super::tables::kCommon;
use crate::ast::{Assignment, Block, ElemId, Expr, ExprKind, File, Handler, PropDecl, Stmt, StmtKind, Type, TypeKind};
use crate::diag::Loc;
use std::collections::BTreeSet;

fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

/// `a.b.c` as written: whether x is that chain of members on an Ident.
fn chain(x: &Expr, base: &str, m1: &str, m2: &str) -> bool {
    if x.kind != ExprKind::Member || x.text != m2 || x.a.len() != 1 {
        return false;
    }
    let mid = &x.a[0];
    if mid.kind != ExprKind::Member || mid.text != m1 || mid.a.len() != 1 {
        return false;
    }
    mid.a[0].kind == ExprKind::Ident && mid.a[0].text == base
}

/// Walks an expression with `rw`, which answers true when it has rewritten the node and
/// nothing below it is to be walked.
fn walk(x: &mut Expr, rw: &mut dyn FnMut(&mut Expr) -> bool) {
    if rw(x) {
        return;
    }
    if let Some(o) = &mut x.object {
        walk(o, rw);
    }
    for a in &mut x.a {
        walk(a, rw);
    }
    for p in &mut x.parts {
        if let Some(e) = &mut p.expr {
            walk(e, rw);
        }
    }
}

fn walk_block(b: &mut Block, rw: &mut dyn FnMut(&mut Expr) -> bool) {
    for s in b.iter_mut() {
        for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
            walk(x, rw);
        }
        walk_block(&mut s.body, rw);
        walk_block(&mut s.else_body, rw);
    }
}

/// Item's own properties an instance has a changed signal for (instance_item_changed).
const ITEM_PROPS: &[(&str, TypeKind)] = &[
    ("activeFocus", TypeKind::Bool),
    ("visible", TypeKind::Bool),
    ("enabled", TypeKind::Bool),
    ("width", TypeKind::Real),
    ("height", TypeKind::Real),
    ("x", TypeKind::Real),
    ("y", TypeKind::Real),
    // ...and the rest a built-in element is asked about the same way
    ("focus", TypeKind::Bool),
    ("opacity", TypeKind::Real),
    ("scale", TypeKind::Real),
    ("rotation", TypeKind::Real),
    ("z", TypeKind::Real),
    ("clip", TypeKind::Bool),
    ("implicitWidth", TypeKind::Real),
    ("implicitHeight", TypeKind::Real),
];

impl Sema<'_> {
    /// A made id for an element a rewrite names.
    fn scope_id(&mut self, f: &mut File, e: ElemId) -> String {
        if f.elem(e).id.is_empty() {
            self.scope_ids += 1;
            let el = f.elem_mut(e);
            el.id = format!("dilScope{}", self.scope_ids);
            bump_id_generation();
            el.made_id = true;
        }
        f.elem(e).id.clone()
    }

    /// `onActiveFocusChanged` (and visible, enabled, the geometry) on an instance of a
    /// component that declares no such property: Item's own. A hidden property bound to
    /// `<id>.<name>` stands for it, and the handler is that property's.
    pub fn instance_item_changed(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let mut made = 0;
        self.item_changed_visit(f, root, root, &mut made);
    }

    fn item_changed_visit(&mut self, f: &mut File, root: ElemId, e: ElemId, made: &mut i32) {
        let found = file_component(f, &f.elem(e).kind).map(|c| {
            (
                c.props.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                c.callbacks.iter().map(|k| k.name.clone()).collect::<Vec<_>>(),
                c.funcs.iter().map(|fd| fd.name.clone()).collect::<Vec<_>>(),
            )
        });
        if let Some((props, callbacks, funcs)) = found
            && e != root
        {
            let handlers = std::mem::take(&mut f.elem_mut(e).handlers);
            let mut kept = Vec::new();
            for mut h in handlers {
                let n = h.name.clone();
                let mut ip = None;
                if n.len() > 9 && n.starts_with("on") && n.ends_with("Changed") {
                    let mut m = n[2..n.len() - 7].to_string();
                    m[..1].make_ascii_lowercase();
                    let declared = props.contains(&m) || callbacks.contains(&m);
                    if !declared {
                        ip = ITEM_PROPS.iter().rfind(|it| it.0 == m);
                    }
                }
                let Some(&(iname, ity)) = ip else {
                    kept.push(h);
                    continue;
                };
                let eid = self.scope_id(f, e);
                *made += 1;
                let mut read = Expr::new(ExprKind::Member, h.loc);
                read.text = iname.into();
                read.a.push(ident(h.loc, &eid));
                let p = PropDecl { loc: h.loc, name: format!("dil_item{made}_{iname}"), ty: Type::of(ity), init: Some(Box::new(read)), ..PropDecl::new() };
                h.name = format!("on{}{}Changed", p.name[..1].to_ascii_uppercase(), &p.name[1..]);
                // what it named bare was the element's: its Item property, the
                // component's, the functions written on it
                let mut own: BTreeSet<String> = BTreeSet::from([iname.to_string()]);
                own.extend(kCommon.iter().filter(|s| !s.name.contains('.')).map(|s| s.name.to_string()));
                own.extend(props.iter().cloned());
                own.extend(funcs.iter().cloned());
                own.extend(f.elem(e).local_func_decls.iter().map(|fd| fd.name.clone()));
                qualify_names(&mut h.body.stmts, &own, &eid);
                // the property is the instance's own, and the handler stays on it
                f.elem_mut(e).block_props.push(p);
                kept.push(h);
            }
            f.elem_mut(e).handlers = kept;
        }
        for ch in f.elem(e).children.clone() {
            self.item_changed_visit(f, root, ch, made);
        }
    }

    /// `backButtonAction: toolbarBackAction` on an instance whose component has `property
    /// function backButtonAction(...)`: a function literal that calls the one named.
    pub fn function_refs(&mut self, f: &mut File, ci: usize) {
        for fd in &f.components[ci].funcs {
            if fd.nullable && (!fd.replaceable || fd.ret.kind != TypeKind::Void) {
                let msg = if fd.replaceable {
                    format!("'{}' starts as null, so it returns nothing: give it a body to return a value", fd.name)
                } else {
                    "only a `property function` can start as null".to_string()
                };
                self.d.error(fd.loc, msg);
            }
        }
        if let Some(r) = f.components[ci].root {
            let cname = f.components[ci].name.clone();
            function_refs_visit(f, &cname, r);
        }
    }

    /// `textFromValue: function(value, locale) { ... }` on the root of a component based on
    /// another: the `property function` it inherited, given this body.
    pub fn root_function_values(&mut self, f: &mut File, ci: usize) {
        if f.components[ci].ancestors.is_empty() {
            return;
        }
        let Some(root) = f.components[ci].root else { return };
        let mut i = 0;
        while i < f.elem(root).handlers.len() {
            let h = &f.elem(root).handlers[i];
            let fi = if h.function_value { f.components[ci].funcs.iter().rposition(|fd| fd.name == h.name && fd.replaceable) } else { None };
            let Some(fi) = fi else {
                i += 1;
                continue;
            };
            let nparams = f.components[ci].funcs[fi].params.len();
            if h.param_names.len() > nparams {
                let (loc, msg) = (h.loc, format!("'{}' takes {nparams} parameters, not {}", h.name, h.param_names.len()));
                self.d.error(loc, msg);
                i += 1;
                continue;
            }
            let h = f.elem_mut(root).handlers.remove(i);
            let fd = &mut f.components[ci].funcs[fi];
            for (k, n) in h.param_names.iter().enumerate() {
                fd.params[k].name = n.clone();
            }
            fd.body = h.body;
            fd.is_native = h.is_native;
            fd.native = h.native;
            fd.native_line = h.native_line;
        }
    }

    /// `validator: IntValidator { ... }` on a SpinBox: its bounds and decimals, given to the
    /// SpinBox.
    pub fn spinbox_validators(&mut self, f: &mut File, ci: usize) {
        if let Some(r) = f.components[ci].root {
            spin_visit(f, ci, r);
        }
    }

    /// Handler events.
    pub fn handler_events(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        events_visit(f, root);
        // `width: SwipeView.view.width` on a page's root: the SwipeView sizes its pages
        f.elem_mut(root).props.retain(|a| !((a.name == "width" || a.name == "height") && a.value.as_ref().is_some_and(|v| reads_swipe_view(v))));
        self.events_down(f, root, None, None);
    }

    fn events_down(&mut self, f: &mut File, e: ElemId, parent: Option<ElemId>, grand: Option<ElemId>) {
        // an Instantiator in a Menu -- or in a component based on one (in_menu: the
        // loader's nest_derived_menus) -- is a Repeater, and its insertItem()/removeItem() calls
        // have nothing left to do (review 2026-11-14d)
        if f.elem(e).kind == "Instantiator" && (f.elem(e).in_menu || parent.is_some_and(|p| f.elem(p).kind == "Menu")) {
            let el = f.elem_mut(e);
            el.kind = "Repeater".into();
            let mut i = 0;
            while i < el.handlers.len() {
                let h = &mut el.handlers[i];
                let added = h.name == "onObjectAdded";
                if !added && h.name != "onObjectRemoved" {
                    i += 1;
                    continue;
                }
                h.body.stmts.retain(|s| {
                    !(s.kind == StmtKind::Expr
                        && s.value.as_ref().is_some_and(|v| v.kind == ExprKind::Call && matches!(v.text.as_str(), "insertItem" | "addItem" | "removeItem" | "takeItem")))
                });
                if h.body.stmts.is_empty() {
                    el.handlers.remove(i);
                    continue;
                }
                h.name = if added { "onItemAdded" } else { "onItemRemoved" }.into();
                i += 1;
            }
        }
        // a page written inside the SwipeView: the view gives every page its own size
        let page = parent.is_some_and(|p| {
            let (el, pe) = (f.elem(e), f.elem(p));
            !el.repeat && !el.pseudo && (pe.kind == "SwipeView" || ((pe.repeat || pe.kind == "Repeater") && grand.is_some_and(|g| f.elem(g).kind == "SwipeView")))
        });
        if page {
            f.elem_mut(e).props.retain(|a| !((a.name == "width" || a.name == "height") && a.value.is_some()));
        }
        // the rewrites, on e's values and bodies taken out while they run
        let mut props = std::mem::take(&mut f.elem_mut(e).props);
        let mut handlers = std::mem::take(&mut f.elem_mut(e).handlers);
        let mut funcs = std::mem::take(&mut f.elem_mut(e).local_func_decls);
        {
            let mut rw = |x: &mut Expr| self.events_rw(f, x, parent, grand);
            for a in &mut props {
                if let Some(v) = &mut a.value {
                    walk(v, &mut rw);
                }
            }
            for h in &mut handlers {
                walk_block(&mut h.body.stmts, &mut rw);
            }
            for fd in &mut funcs {
                walk_block(&mut fd.body.stmts, &mut rw);
            }
        }
        let el = f.elem_mut(e);
        el.props = props;
        el.handlers = handlers;
        el.local_func_decls = funcs;
        for ch in f.elem(e).children.clone() {
            self.events_down(f, ch, Some(e), parent);
        }
    }

    fn events_rw(&mut self, f: &mut File, x: &mut Expr, parent: Option<ElemId>, grand: Option<ElemId>) -> bool {
        if chain(x, "SwipeView", "view", "width") || chain(x, "SwipeView", "view", "height") {
            x.a.clear();
            x.a.push(ident(x.loc, "parent"));
            return true;
        }
        // `parent.parent.click()`: the element two up, by its id
        if let Some(g) = grand
            && x.kind == ExprKind::Call
            && x.object.as_ref().is_some_and(|o| o.kind == ExprKind::Member && o.text == "parent" && o.a.len() == 1 && o.a[0].kind == ExprKind::Ident && o.a[0].text == "parent")
        {
            let at = x.object.as_ref().expect("checked").loc;
            let gid = self.scope_id(f, g);
            x.object = Some(Box::new(ident(at, &gid)));
            x.qual = gid;
            return false;
        }
        if let Some(p) = parent
            && x.kind == ExprKind::Call
            && x.object.as_ref().is_some_and(|o| o.kind == ExprKind::Ident && o.text == "parent")
            && f.elem(p).local_func_decls.iter().any(|fd| fd.name == x.text)
        {
            let pid = self.scope_id(f, p);
            if let Some(o) = &mut x.object {
                o.text = pid.clone();
            }
            x.qual = pid;
        }
        false
    }

    /// `menu.x = v` on a popup instance.
    pub fn popup_xy_writes(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let mut popups = BTreeSet::new();
        find_popups(f, root, &mut popups);
        if popups.is_empty() {
            return;
        }
        popup_visit(f, root, &popups);
        for fd in &mut f.components[ci].funcs {
            popup_block(&mut fd.body.stmts, &popups);
        }
    }
}

fn function_refs_visit(f: &mut File, cname: &str, e: ElemId) {
    let kind = f.elem(e).kind.clone();
    let has_comp = kind != cname && file_component(f, &kind).is_some();
    let replaceable = |f: &File, name: &str| file_component(f, &kind).and_then(|c| c.funcs.iter().rfind(|fd| fd.name == name && fd.replaceable)).map(|fd| (fd.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), fd.ret.kind == TypeKind::Void));
    if has_comp {
        let mut i = 0;
        while i < f.elem(e).props.len() {
            let a = &f.elem(e).props[i];
            let fnd = replaceable(f, &a.name);
            let ok = fnd.is_some() && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::Ident && v.text != "null");
            let Some((params, void)) = fnd.filter(|_| ok) else {
                i += 1;
                continue;
            };
            let a = f.elem_mut(e).props.remove(i);
            let v = a.value.expect("checked");
            let mut h = Handler::new(a.loc, &a.name);
            h.function_value = true;
            h.has_param_list = true;
            let mut call = Expr::new(ExprKind::Call, v.loc);
            call.text = v.text.clone();
            for pn in &params {
                h.param_names.push(pn.clone());
                call.a.push(ident(v.loc, pn));
            }
            let mut st = Stmt::new(if void { StmtKind::Expr } else { StmtKind::Return }, a.loc);
            st.value = Some(Box::new(call));
            h.body.stmts.push(st);
            f.elem_mut(e).handlers.push(h);
        }
    }
    for ch in f.elem(e).children.clone() {
        function_refs_visit(f, cname, ch);
    }
}

/// Whether an instance of `kind` is a SpinBox, or a component built on one.
fn spin_box(f: &File, kind: &str) -> bool {
    let mut k = kind.to_string();
    for _ in 0..32 {
        if k == "SpinBox" {
            return true;
        }
        let Some(comp) = file_component(f, &k) else { return false };
        let Some(r) = comp.root else { return false };
        if comp.name == "SpinBox" {
            return false;
        }
        k = f.elem(r).kind.clone();
    }
    false
}

/// On an instance, an assignment; on the root of a component based on SpinBox, whose
/// properties the component now declares, their value.
fn give(f: &mut File, ci: usize, e: ElemId, w: Assignment) {
    if f.components[ci].root == Some(e)
        && let Some(p) = f.components[ci].props.iter_mut().find(|p| p.name == w.name)
    {
        p.init = w.value;
        return;
    }
    f.elem_mut(e).props.push(w);
}

fn spin_visit(f: &mut File, ci: usize, e: ElemId) {
    let mut i = 0;
    while i < f.elem(e).children.len() {
        let v = f.elem(e).children[i];
        let c = &f.components[ci];
        let derived = c.root == Some(e) && c.ancestors.iter().any(|a| a == "SpinBox");
        let (ve, ee) = (f.elem(v), f.elem(e));
        if ve.attached_as == "validator" && ee.kind != "TextInput" && (ve.kind == "IntValidator" || ve.kind == "DoubleValidator") && (derived || spin_box(f, &ee.kind)) {
            let (mut decimals, mut bottom, mut top) = (false, false, false);
            let vloc = ve.loc;
            let int = ve.kind == "IntValidator";
            let props = std::mem::take(&mut f.elem_mut(v).props);
            let mut back = Vec::new();
            for mut a in props {
                if a.name != "bottom" && a.name != "top" && a.name != "decimals" {
                    back.push(a);
                    continue;
                }
                decimals = decimals || a.name == "decimals";
                bottom = bottom || a.name == "bottom";
                top = top || a.name == "top";
                let name = match a.name.as_str() {
                    "bottom" => "dil_validatorBottom",
                    "top" => "dil_validatorTop",
                    _ => "dil_validatorDecimals",
                };
                let w = Assignment::new(a.loc, name, a.value.take());
                give(f, ci, e, w);
                back.push(a);
            }
            f.elem_mut(v).props = back;
            // what the validator leaves out is its own default
            let number = |f: &mut File, name: &str, num: f64, is_int: bool| {
                let mut x = Expr::new(ExprKind::Number, vloc);
                x.num = num;
                x.is_int = is_int;
                give(f, ci, e, Assignment::new(vloc, name, Some(Box::new(x))));
            };
            if !decimals {
                number(f, "dil_validatorDecimals", if int { 0.0 } else { 1000.0 }, true);
            }
            if !bottom {
                number(f, "dil_validatorBottom", -1_000_000_000.0, false);
            }
            if !top {
                number(f, "dil_validatorTop", 1_000_000_000.0, false);
            }
            f.elem_mut(e).children.remove(i);
            continue;
        }
        spin_visit(f, ci, v);
        i += 1;
    }
}

/// `SwipeView.view` anywhere in it.
fn reads_swipe_view(x: &Expr) -> bool {
    if x.kind == ExprKind::Member && x.text == "view" && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == "SwipeView" {
        return true;
    }
    x.object.as_ref().is_some_and(|o| reads_swipe_view(o)) || x.a.iter().any(reads_swipe_view)
}

/// A WheelHandler's event as its own values, a PinchHandler's scale signal by 
/// name, and `anchors.centerIn: Overlay.overlay` dropped.
fn events_visit(f: &mut File, e: ElemId) {
    let el = f.elem_mut(e);
    if el.kind == "WheelHandler" {
        for h in &mut el.handlers {
            let p = if h.name == "onWheel" && h.param_names.len() == 1 { h.param_names[0].clone() } else { String::new() };
            walk_block(&mut h.body.stmts, &mut |x: &mut Expr| {
                let at = x.loc;
                for axis in ["x", "y"] {
                    if !p.is_empty() && chain(x, &p, "angleDelta", axis) {
                        let mut m = Expr::new(ExprKind::Binary, at);
                        m.op = "*".into();
                        m.a.push(ident(at, if axis == "x" { "deltaX" } else { "deltaY" }));
                        let mut k = Expr::new(ExprKind::Number, at);
                        k.num = 120.0;
                        k.is_int = true;
                        m.a.push(k);
                        *x = m;
                        return true;
                    }
                    if chain(x, "point", "position", axis) {
                        *x = ident(at, axis);
                        return true;
                    }
                }
                false
            });
            if !p.is_empty() {
                h.param_names.clear();
                h.has_param_list = false;
            }
        }
    }
    if el.kind == "PinchHandler" {
        for h in &mut el.handlers {
            if h.name == "onScaleChanged" {
                h.name = "onActiveScaleChanged".into();
            }
        }
    }
    // `anchors.centerIn: Overlay.overlay`: where a popup centres itself
    el.props.retain(|a| {
        !(a.name == "anchors.centerIn"
            && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::Member && v.text == "overlay" && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text == "Overlay"))
    });
    for ch in f.elem(e).children.clone() {
        events_visit(f, ch);
    }
}

fn find_popups(f: &File, e: ElemId, popups: &mut BTreeSet<String>) {
    let el = f.elem(e);
    if !el.id.is_empty()
        && let Some(kc) = file_component(f, &el.kind)
        && declares_overlay(f, kc)
        && kc.props.iter().any(|p| p.name == "dil_popupX")
    {
        popups.insert(el.id.clone());
    }
    for &ch in &el.children {
        find_popups(f, ch, popups);
    }
}

fn popup_block(b: &mut Block, popups: &BTreeSet<String>) {
    for s in b.iter_mut() {
        popup_block(&mut s.body, popups);
        popup_block(&mut s.else_body, popups);
        let hit = s.kind == StmtKind::Assign
            && s.op == "="
            && s.target.as_ref().is_some_and(|t| t.kind == ExprKind::Member && t.a.len() == 1 && t.a[0].kind == ExprKind::Ident && popups.contains(&t.a[0].text) && (t.text == "x" || t.text == "y"));
        if !hit {
            continue;
        }
        let at = s.loc;
        let t = s.target.as_mut().expect("checked");
        t.text = if t.text == "x" { "dil_popupX" } else { "dil_popupY" }.into();
        let mut placed = Stmt::new(StmtKind::Assign, at);
        placed.op = "=".into();
        let mut pt = Expr::new(ExprKind::Member, at);
        pt.text = "dil_placed".into();
        pt.a.push(ident(at, &t.a[0].text));
        placed.target = Some(Box::new(pt));
        let mut yes = Expr::new(ExprKind::BoolLit, at);
        yes.bval = true;
        placed.value = Some(Box::new(yes));
        let mut blk = Stmt::new(StmtKind::Block, at);
        let orig = std::mem::replace(s, Stmt::new(StmtKind::Block, at));
        blk.body.push(orig);
        blk.body.push(placed);
        *s = blk;
    }
}

fn popup_visit(f: &mut File, e: ElemId, popups: &BTreeSet<String>) {
    let el = f.elem_mut(e);
    for h in &mut el.handlers {
        popup_block(&mut h.body.stmts, popups);
    }
    for fd in &mut el.local_func_decls {
        popup_block(&mut fd.body.stmts, popups);
    }
    for ch in f.elem(e).children.clone() {
        popup_visit(f, ch, popups);
    }
}
