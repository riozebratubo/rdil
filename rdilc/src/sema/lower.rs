//! run()'s lowering passes: the rewrites that make the ways of saying a thing into
//! DIL's before anything is checked (dil_sema.cpp: element_states at 5233, and the passes
//! from 7307 on -- qualify_names, view_extras, material_state_changes, ...). In run()'s
//! order where it can be.

use super::element_tables::{find_spec, is_shader_effect, prop_names_of};
use super::elements::delegate_view_kind;
use super::run::Sema;
use crate::ast::{Assignment, Block, Component, ElemId, Element, Expr, ExprKind, File, PropDecl, StmtKind, Type, TypeKind};
use crate::diag::Loc;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    /// dilc's id_generation(): bumped whenever an id is given or changed, so a cache of the
    /// elements by id knows to be made again
    static ID_GENERATION: Cell<u32> = const { Cell::new(1) };
}

pub fn id_generation() -> u32 {
    ID_GENERATION.with(Cell::get)
}

pub fn bump_id_generation() {
    ID_GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
}

fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

/// `x` (a bare name) becomes `<id>.x`.
fn qualify_ident(x: &mut Expr, id: &str) {
    let base = ident(x.loc, id);
    x.kind = ExprKind::Member;
    x.a.clear();
    x.a.push(base);
}

/// A component of the file by name, at run level -- before any is checked.
pub fn file_component<'f>(f: &'f File, n: &str) -> Option<&'f Component> {
    f.components.iter().find(|c| c.name == n)
}

pub fn declares_overlay(f: &File, c: &Component) -> bool {
    if c.root_overlay {
        return true;
    }
    let Some(r) = c.root else { return false };
    f.elem(r).props.iter().any(|a| a.name == "overlay" && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::BoolLit && v.bval))
}

pub fn declares_default(c: &Component) -> bool {
    c.default_container.is_some() || c.props.iter().any(|p| p.is_default)
}

// ---- qualify_names ----

/// Bare names in `b` that are in `names` become `<id>.name` -- reads, assignments and
/// calls -- for code moved off the element they meant. A local declared with such a name
/// keeps it from there on.
pub fn qualify_names(b: &mut Block, names: &BTreeSet<String>, id: &str) {
    let mut q = Qualify { names, id, shadowed: BTreeSet::new() };
    q.block(b);
}

struct Qualify<'n> {
    names: &'n BTreeSet<String>,
    id: &'n str,
    shadowed: BTreeSet<String>,
}

impl Qualify<'_> {
    fn hit(&self, n: &str) -> bool {
        self.names.contains(n) && !self.shadowed.contains(n)
    }

    fn expr(&mut self, x: &mut Expr) {
        if x.kind == ExprKind::Ident && self.hit(&x.text) {
            qualify_ident(x, self.id);
            return;
        }
        let mut made = false;
        if x.kind == ExprKind::Call && x.object.is_none() && x.qual.is_empty() && self.hit(&x.text) {
            x.object = Some(Box::new(ident(x.loc, self.id)));
            x.qual = self.id.into();
            made = true;
        }
        // a call's own receiver too, not the one just made (dilc review 2026-11-04h)
        if !made && let Some(o) = &mut x.object {
            self.expr(o);
        }
        for a in &mut x.a {
            self.expr(a);
        }
        for p in &mut x.parts {
            if let Some(e) = &mut p.expr {
                self.expr(e);
            }
        }
        if x.kind == ExprKind::Stmts
            && let Some(b) = &x.block
        {
            self.block(&mut b.borrow_mut().stmts);
        }
    }

    /// A `let` shadows to the end of its own block, a `for` variable its body.
    fn block(&mut self, bl: &mut Block) {
        let had = self.shadowed.clone();
        for s in bl.iter_mut() {
            for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
                self.expr(x);
            }
            if s.kind == StmtKind::Let && self.names.contains(&s.name) {
                self.shadowed.insert(s.name.clone());
            }
            let outer = self.shadowed.clone();
            if s.kind == StmtKind::For && self.names.contains(&s.name) {
                self.shadowed.insert(s.name.clone());
            }
            self.block(&mut s.body);
            self.shadowed = outer;
            self.block(&mut s.else_body);
        }
        self.shadowed = had;
    }
}

// ---- element_states ----

struct Moved {
    elem: ElemId,
    group_id: String,
}

/// States on any element: a StateGroup of their own beside
/// it, which is what DIL's states outside the root are.
pub fn element_states(f: &mut File, ci: usize) {
    let Some(root) = f.components[ci].root else { return };
    let mut moved: Vec<Moved> = Vec::new();
    let mut made = 0;
    states_visit(f, root, root, &mut moved, &mut made);
    if moved.is_empty() {
        return;
    }
    // `<id>.state` anywhere, and `state` inside the element itself, is the group's state
    let mut props = std::mem::take(&mut f.components[ci].props);
    for pd in &mut props {
        if let Some(x) = &mut pd.init {
            states_expr(f, x, None, &moved);
        }
    }
    f.components[ci].props = props;
    let mut funcs = std::mem::take(&mut f.components[ci].funcs);
    for func in &mut funcs {
        states_block(f, &mut func.body.stmts, None, &moved);
    }
    f.components[ci].funcs = funcs;
    states_elem(f, root, &moved);
}

fn states_visit(f: &mut File, root: ElemId, e: ElemId, moved: &mut Vec<Moved>, made: &mut i32) {
    // children first: a group is added beside each element that needs one
    let mut i = 0;
    while i < f.elem(e).children.len() {
        let ch = f.elem(e).children[i];
        states_visit(f, root, ch, moved, made);
        let c = f.elem(ch);
        if c.kind == "StateGroup" || !c.children.iter().any(|&g| f.elem(g).kind == "State" && f.elem(g).attached_as == "states") {
            i += 1;
            continue;
        }
        if f.elem(ch).id.is_empty() {
            *made += 1;
            let c = f.elem_mut(ch);
            c.id = format!("dil_stateful{made}");
            bump_id_generation();
            c.made_id = true;
        }
        let ch_id = f.elem(ch).id.clone();
        let mut grp = Element { loc: f.elem(ch).loc, kind: "StateGroup".into(), id: format!("{ch_id}_states"), made_id: true, ..Element::default() };
        bump_id_generation();
        // the states, then the element's `transitions:`, move to the group
        for (kind, slot) in [("State", "states"), ("Transition", "transitions")] {
            let kids = std::mem::take(&mut f.elem_mut(ch).children);
            let (go, stay): (Vec<ElemId>, Vec<ElemId>) = kids.into_iter().partition(|&k| f.elem(k).kind == kind && f.elem(k).attached_as == slot);
            grp.children.extend(go);
            f.elem_mut(ch).children = stay;
        }
        if let Some(k) = f.elem(ch).props.iter().position(|a| a.name == "state") {
            let a = f.elem_mut(ch).props.remove(k);
            grp.props.push(a);
        }
        // so does `onStateChanged`, which becomes the root's handler of `<group>_state`
        if ch != root
            && let Some(k) = f.elem(ch).handlers.iter().position(|h| h.name == "onStateChanged")
        {
            let mut h = f.elem_mut(ch).handlers.remove(k);
            let c = f.elem(ch);
            let mut own: BTreeSet<String> = prop_names_of(&c.kind).into_iter().filter(|n| n != "state" && !n.contains('.')).collect();
            own.extend(c.local_func_decls.iter().map(|fd| fd.name.clone()));
            qualify_names(&mut h.body.stmts, &own, &ch_id);
            qualify_names(&mut h.body.stmts, &BTreeSet::from(["state".to_string()]), &grp.id);
            let pn = format!("{}_state", grp.id);
            h.name = format!("on{}{}Changed", pn[..1].to_ascii_uppercase(), &pn[1..]);
            f.elem_mut(root).handlers.push(h);
        }
        moved.push(Moved { elem: ch, group_id: grp.id.clone() });
        let gid = f.add_element(grp);
        // a delegate, or a block's element, holds its group itself (dilc review 2026-10-19 I7)
        let el = f.elem(e);
        if el.repeat || f.elem(ch).attached_as == "delegate" || el.kind == "Repeater" || el.kind == "Instantiator" || delegate_view_kind(&el.kind) {
            f.elem_mut(ch).children.push(gid);
            i += 1;
            continue;
        }
        f.elem_mut(e).children.insert(i + 1, gid);
        i += 2; // past the group just added
    }
}

fn states_expr(f: &File, x: &mut Expr, inside: Option<&Moved>, moved: &[Moved]) {
    if x.kind == ExprKind::Member && x.text == "state" && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident {
        for m in moved {
            if f.elem(m.elem).has_id(&x.a[0].text) {
                x.a[0].text = m.group_id.clone();
            }
        }
    }
    if let Some(inside) = inside
        && x.kind == ExprKind::Ident
        && x.text == "state"
    {
        qualify_ident(x, &inside.group_id);
    }
    if let Some(o) = &mut x.object {
        states_expr(f, o, inside, moved);
    }
    for a in &mut x.a {
        states_expr(f, a, inside, moved);
    }
    for p in &mut x.parts {
        if let Some(e) = &mut p.expr {
            states_expr(f, e, inside, moved);
        }
    }
}

fn states_block(f: &File, b: &mut Block, inside: Option<&Moved>, moved: &[Moved]) {
    for st in b.iter_mut() {
        for x in [&mut st.target, &mut st.value, &mut st.end].into_iter().flatten() {
            states_expr(f, x, inside, moved);
        }
        states_block(f, &mut st.body, inside, moved);
        states_block(f, &mut st.else_body, inside, moved);
    }
}

fn states_elem(f: &mut File, e: ElemId, moved: &[Moved]) {
    let inside = moved.iter().rfind(|m| m.elem == e);
    // taken out, rewritten, put back
    let mut props = std::mem::take(&mut f.elem_mut(e).props);
    for a in &mut props {
        if let Some(v) = &mut a.value {
            states_expr(f, v, inside, moved);
        }
    }
    f.elem_mut(e).props = props;
    let mut handlers = std::mem::take(&mut f.elem_mut(e).handlers);
    for h in &mut handlers {
        states_block(f, &mut h.body.stmts, inside, moved);
    }
    f.elem_mut(e).handlers = handlers;
    let mut states = std::mem::take(&mut f.elem_mut(e).states);
    for st in &mut states {
        if let Some(w) = &mut st.when {
            states_expr(f, w, None, moved);
        }
        for ch in &mut st.changes {
            if let Some(v) = &mut ch.value {
                states_expr(f, v, None, moved);
            }
        }
    }
    f.elem_mut(e).states = states;
    for ch in f.elem(e).children.clone() {
        states_elem(f, ch, moved);
    }
}

// ---- view_extras ----

/// What a view keeps when what is drawn inside it goes in a box with it.
const VIEW_KEEP: &[&str] = &[
    "Connections",
    "Binding",
    "Component",
    "Timer",
    "Request",
    "Query",
    "ListModel",
    "ScrollBar",
    "Menu",
    "Dialog",
    "MessageDialog",
    "Popup",
    "Drawer",
    "FileDialog",
    "FolderDialog",
    "ColorDialog",
    "Window",
    "SortFilterModel",
    "DelegateModel",
    // A handler written in a view goes on its content: a handler written in a view on its content, so it hears the wheel before
    // the view scrolls (Ctrl+wheel zoom)
    "WheelHandler",
];

/// The view's own names read through its id.
struct ViewQualify<'v> {
    vkind: &'v str,
    vid: &'v str,
}

impl ViewQualify<'_> {
    fn own(&self, n: &str) -> bool {
        find_spec(self.vkind, n).is_some() && find_spec("Item", n).is_none()
    }

    fn block(&self, bl: &mut Block, bare: bool) {
        for s in bl.iter_mut() {
            for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
                self.expr(x, bare);
            }
            self.block(&mut s.body, bare);
            self.block(&mut s.else_body, bare);
        }
    }

    fn expr(&self, x: &mut Expr, bare: bool) {
        if bare && x.kind == ExprKind::Ident && self.own(&x.text) {
            qualify_ident(x, self.vid);
            return;
        }
        if x.kind == ExprKind::Member && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == "parent" && self.own(&x.text) {
            x.a[0].text = self.vid.into();
            return;
        }
        // `parent.positionViewAtEnd()`: the view's own function (dilc review 2026-11-04h)
        if !bare && x.kind == ExprKind::Call && x.qual == "parent" && x.object.as_ref().is_some_and(|o| o.kind == ExprKind::Ident && o.text == "parent") {
            if let Some(o) = &mut x.object {
                o.text = self.vid.into();
            }
            x.qual = self.vid.into();
        } else if let Some(o) = &mut x.object {
            self.expr(o, bare);
        }
        for a in &mut x.a {
            self.expr(a, bare);
        }
        for p in &mut x.parts {
            if let Some(e) = &mut p.expr {
                self.expr(e, bare);
            }
        }
        if x.kind == ExprKind::Stmts
            && let Some(b) = &x.block
        {
            self.block(&mut b.borrow_mut().stmts, bare);
        }
    }
}

/// Something drawn written inside a ListView or a GridView: the view becomes an Item where
/// it was, taking what places it, holding the view (filling it) and those children.
pub fn view_extras(f: &mut File, ci: usize) {
    let Some(root) = f.components[ci].root else { return };
    let mut made = 0;
    view_visit(f, root, &mut made);
}

fn view_visit(f: &mut File, e: ElemId, made: &mut i32) {
    for i in 0..f.elem(e).children.len() {
        let v = f.elem(e).children[i];
        view_visit(f, v, made);
        let vk = f.elem(v).kind.clone();
        if vk != "ListView" && vk != "GridView" && vk != "MasonryView" {
            continue;
        }
        let mut extras: Vec<usize> = Vec::new();
        for (j, &k) in f.elem(v).children.iter().enumerate() {
            let k = f.elem(k);
            if k.repeat || !k.attached_as.is_empty() || !k.slot_name.is_empty() {
                continue;
            }
            // a ShaderEffect is the view's own effect, not a child
            let keep = VIEW_KEEP.contains(&k.kind.as_str()) || is_shader_effect(&k.kind) || file_component(f, &k.kind).is_some_and(|kc| declares_overlay(f, kc));
            if !keep {
                extras.push(j);
            }
        }
        if extras.is_empty() {
            continue;
        }
        *made += 1;
        let vloc = f.elem(v).loc;
        let mut bx = Element { loc: vloc, kind: "Item".into(), id: format!("dilViewBox{made}"), made_id: true, ..Element::default() };
        bump_id_generation();
        // the moved bindings and the children read the view's own names through its id
        if f.elem(v).id.is_empty() {
            let ve = f.elem_mut(v);
            ve.id = format!("dilView{made}");
            bump_id_generation();
            ve.made_id = true;
        }
        let vid = f.elem(v).id.clone();
        let q = ViewQualify { vkind: &vk, vid: &vid };
        // what places the view places the box; how it is painted and whether it takes
        // input go with it
        let props = std::mem::take(&mut f.elem_mut(v).props);
        let mut kept = Vec::new();
        for mut a in props {
            let n = a.name.as_str();
            let placing = n.starts_with("Layout.")
                || n.starts_with("anchors.")
                || matches!(
                    n,
                    "x" | "y" | "z" | "width" | "height" | "visible" | "implicitWidth" | "implicitHeight" | "opacity" | "scale" | "rotation" | "transformOrigin" | "enabled" | "clip" | "transform"
                );
            if placing {
                if let Some(x) = &mut a.value {
                    q.expr(x, true);
                }
                bx.props.push(a);
            } else {
                kept.push(a);
            }
        }
        kept.push(Assignment::new(vloc, "anchors.fill", Some(Box::new(ident(vloc, "parent")))));
        f.elem_mut(v).props = kept;
        let mut moved = Vec::new();
        for &j in extras.iter().rev() {
            moved.insert(0, f.elem_mut(v).children.remove(j));
        }
        bx.children.push(v);
        for m in moved {
            let me = f.elem_mut(m);
            for a in &mut me.props {
                if let Some(x) = &mut a.value {
                    q.expr(x, false);
                }
            }
            for h in &mut me.handlers {
                q.block(&mut h.body.stmts, false);
            }
            bx.children.push(m);
        }
        let bid = f.add_element(bx);
        f.elem_mut(e).children[i] = bid;
    }
}

// ---- material_state_changes ----

impl Sema<'_> {
    /// A state's PropertyChanges setting an element's own Material.*: the element's
    /// attached value becomes a hidden property of the component, bound to what it
    /// inherits; its own Material.* reads read that, and the state changes that.
    pub fn material_state_changes(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let mut ids: BTreeMap<String, ElemId> = BTreeMap::new();
        index_ids(f, root, &mut ids);
        let mut hidden: BTreeMap<ElemId, BTreeMap<String, String>> = BTreeMap::new();
        self.material_visit(f, ci, root, &ids, &mut hidden);
        // the element's own reads of what it now holds
        for (el, m) in &hidden {
            for a in &mut f.elem_mut(*el).props {
                if let Some(x) = &mut a.value {
                    material_reads(x, m);
                }
            }
        }
    }

    fn hidden_for(&mut self, f: &mut File, ci: usize, t: ElemId, attr: &str, at: Loc, hidden: &mut BTreeMap<ElemId, BTreeMap<String, String>>) -> String {
        let m = hidden.entry(t).or_default();
        if !m.contains_key(attr) {
            let what = &attr[9..];
            let mut base = ident(at, "Material");
            base.loc = at;
            let mut read = Expr::new(ExprKind::Member, at);
            read.text = what.into();
            read.a.push(base);
            let p = PropDecl {
                loc: at,
                name: format!("dil_{}_Material_{what}", f.elem(t).id),
                ty: if what == "theme" || what == "elevation" { Type::of(TypeKind::Int) } else { Type::of(TypeKind::Color) },
                init: Some(Box::new(read)),
                ..PropDecl::new()
            };
            m.insert(attr.to_string(), p.name.clone());
            f.components[ci].props.push(p);
        }
        let root = f.components[ci].root.expect("checked");
        if f.elem(root).id.is_empty() {
            self.scope_ids += 1;
            let r = f.elem_mut(root);
            r.id = format!("dilScope{}", self.scope_ids);
            bump_id_generation();
            r.made_id = true;
        }
        m[attr].clone()
    }

    fn material_visit(&mut self, f: &mut File, ci: usize, e: ElemId, ids: &BTreeMap<String, ElemId>, hidden: &mut BTreeMap<ElemId, BTreeMap<String, String>>) {
        let root = f.components[ci].root.expect("checked");
        // DIL's own `states`: a change's path starts with its target
        for si in 0..f.elem(e).states.len() {
            for chi in 0..f.elem(e).states[si].changes.len() {
                let ch = &f.elem(e).states[si].changes[chi];
                if ch.path.len() < 2 || ch.value.is_none() {
                    continue;
                }
                let attr = ch.path[1..].join(".");
                if !attr.starts_with("Material.") {
                    continue;
                }
                let Some(&t) = ids.get(&ch.path[0]) else { continue };
                if t == root {
                    continue;
                }
                let loc = ch.loc;
                let prop = self.hidden_for(f, ci, t, &attr, loc, hidden);
                let rid = f.elem(root).id.clone();
                f.elem_mut(e).states[si].changes[chi].path = vec![rid, prop];
            }
        }
        // State { PropertyChanges { target: x; Material.foreground: ... } }: that
        // change goes to a PropertyChanges of its own, on the root
        if f.elem(e).kind == "State" {
            let mut added = Vec::new();
            for pc in f.elem(e).children.clone() {
                if f.elem(pc).kind != "PropertyChanges" {
                    continue;
                }
                let mut target = String::new();
                for a in &f.elem(pc).props {
                    if a.name == "target"
                        && let Some(v) = &a.value
                        && v.kind == ExprKind::Ident
                    {
                        target = v.text.clone();
                    }
                }
                let Some(&t) = ids.get(&target) else { continue };
                if t == root {
                    continue;
                }
                let props = std::mem::take(&mut f.elem_mut(pc).props);
                let mut kept = Vec::new();
                for mut a in props {
                    if !a.name.starts_with("Material.") || a.value.is_none() {
                        kept.push(a);
                        continue;
                    }
                    let prop = self.hidden_for(f, ci, t, &a.name.clone(), a.loc, hidden);
                    let rid = f.elem(root).id.clone();
                    let mut np = Element { loc: a.loc, kind: "PropertyChanges".into(), ..Element::default() };
                    np.props.push(Assignment::new(a.loc, "target", Some(Box::new(ident(a.loc, &rid)))));
                    a.name = prop;
                    np.props.push(a);
                    added.push(np);
                }
                f.elem_mut(pc).props = kept;
            }
            for np in added {
                let id = f.add_element(np);
                f.elem_mut(e).children.push(id);
            }
        }
        for ch in f.elem(e).children.clone() {
            self.material_visit(f, ci, ch, ids, hidden);
        }
    }
}

fn index_ids(f: &File, e: ElemId, ids: &mut BTreeMap<String, ElemId>) {
    let el = f.elem(e);
    if !el.id.is_empty() {
        ids.insert(el.id.clone(), e);
    }
    for &ch in &el.children {
        index_ids(f, ch, ids);
    }
}

fn material_reads(x: &mut Expr, m: &BTreeMap<String, String>) {
    if x.kind == ExprKind::Member
        && x.a.len() == 1
        && x.a[0].kind == ExprKind::Ident
        && x.a[0].text == "Material"
        && let Some(h) = m.get(&format!("Material.{}", x.text))
    {
        x.kind = ExprKind::Ident;
        x.text = h.clone();
        x.a.clear();
        return;
    }
    for a in &mut x.a {
        material_reads(a, m);
    }
    for p in &mut x.parts {
        if let Some(e) = &mut p.expr {
            material_reads(e, m);
        }
    }
}



