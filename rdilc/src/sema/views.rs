//! What a view's delegate reads (dil_sema.cpp 31049..31460): view_transition(),
//! delegate_view(), path_view_block(), view_path(), path_place_slot(), path_view_name(),
//! view_current(), view_section_read(), testcase_inner_read(); with row_slot() and
//! row_block() (12213), id_path() and find_in_tree() (28491).

use super::elements::{delegate_view_kind, instance_prop, view_kind};
use super::element_tables::is_path_step;
use super::env::Env;
use super::info::Slot;
use super::lookup::find_id;
use super::read_element::in_binding;
use super::run::Sema;
use super::tail::holds_children;
use crate::ast::*;

/// `a`, `a.b.c`: the names, outermost first. False for anything else.
pub fn id_path(x: &Expr, out: &mut Vec<String>) -> bool {
    if x.kind == ExprKind::Ident && x.qual.is_empty() {
        out.push(x.text.clone());
        return true;
    }
    if x.kind == ExprKind::Member && x.a.len() == 1 && id_path(&x.a[0], out) {
        out.push(x.text.clone());
        return true;
    }
    false
}

/// The element with that id anywhere in `e`'s tree. A Component { } template is no element
/// of the tree: its content is copied where it is used, and the copy is the one to find.
pub fn find_in_tree(f: &File, e: ElemId, id: &str) -> Option<ElemId> {
    if f.elem(e).has_id(id) {
        return Some(e);
    }
    f.elem(e).children.iter().filter(|&&ch| f.elem(ch).kind != "Component").find_map(|&ch| find_in_tree(f, ch, id))
}

/// The ListView or GridView a delegate is in, from the element a read is on: its block.
/// None in a PathView's delegate, whose names are its own.
pub fn delegate_view(f: &File, at: Option<ElemId>) -> Option<ElemId> {
    let mut r = at.and_then(|x| f.elem(x).owning_repeat);
    while let Some(x) = r {
        let re = f.elem(x);
        if re.in_view {
            return re.parent.filter(|&p| view_kind(&f.elem(p).kind)).map(|_| x);
        }
        r = re.owning_repeat;
    }
    None
}

/// The PathView a delegate is in: its block.
pub fn path_view_block(f: &File, at: Option<ElemId>) -> Option<ElemId> {
    let mut r = at.and_then(|x| f.elem(x).owning_repeat);
    while let Some(x) = r {
        let re = f.elem(x);
        if re.in_view {
            return re.parent.filter(|&p| f.elem(p).kind == "PathView").map(|_| x);
        }
        r = re.owning_repeat;
    }
    None
}

/// The block enclosing `at` whose row `name` names -- `c` in `for c[i] in m`, or
/// `modelData` and `model` in a Repeater's delegate -- or None.
pub fn row_block(f: &File, at: Option<ElemId>, name: &str) -> Option<ElemId> {
    let mut r = at.and_then(|x| f.elem(x).owning_repeat);
    while let Some(x) = r {
        let re = f.elem(x);
        if !re.repeat_row.is_empty() && re.repeat_row == name {
            return Some(x);
        }
        if re.repeat_element && (name == "modelData" || name == "model") {
            return Some(x);
        }
        r = re.owning_repeat;
    }
    None
}

impl Sema<'_> {
    /// The current Info's slots, which a slot is added to (dilc's `info.slots`).
    pub fn info_slots(&mut self) -> &mut Vec<Slot> {
        &mut self.current_info.as_mut().expect("no component is being checked").slots
    }

    /// The slot a copy's read of its row depends on: one per field read, and one for the
    /// whole row. Made when first read.
    pub fn row_slot(&mut self, f: &mut File, rep: ElemId, field: i32) -> i32 {
        if let Some(rs) = f.elem(rep).row_slots.iter().find(|rs| rs.0 == field) {
            return rs.1;
        }
        let slots = self.info_slots();
        let index = slots.len() as i32;
        slots.push(Slot { index, is_row: true, row_field: field, elem: Some(rep), ..Slot::default() });
        f.elem_mut(rep).row_slots.push((field, index));
        index
    }

    /// ViewTransition.*: what a positioner's transition knows about the item it is being
    /// played for. Read in its animations' properties, which are then set for each item
    /// rather than kept in a slot.
    pub fn view_transition(&mut self, f: &File, e: &mut Expr, env: &mut Env) -> Type {
        let ok = env.elem.is_some_and(|at| f.elem(at).view_role != 0 || f.elem(at).view_top.is_some()) && env.slot.is_some() && env.view_read.is_some();
        if !ok {
            self.d.error(e.loc, format!("ViewTransition.{} is read in the properties of the animations in a positioner's add, move or populate transition", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }
        e.r#ref = Ref::ViewTransition;
        match e.text.as_str() {
            "index" => {
                e.ref_what = b'i';
                e.ty = Type::of(TypeKind::Int);
            }
            "destination" => {
                e.ref_what = b'd';
                e.ty = self.struct_named(f, "point");
            }
            "targetIndexes" => {
                e.ref_what = b't';
                e.ty = Type::list_of(Type::of(TypeKind::Int));
            }
            "item" | "targetItems" => {
                self.d.error(e.loc, format!("ViewTransition.{} is an item, which a value in DIL cannot hold; ViewTransition.index and targetIndexes say which", e.text));
                e.ty = Type::default();
                return e.ty.clone();
            }
            _ => {
                self.d.error(e.loc, format!("ViewTransition has index, destination and targetIndexes, not '{}'", e.text));
                e.ty = Type::default();
                return e.ty.clone();
            }
        }
        let vr = env.view_read.expect("checked");
        self.scratch.flags[vr] = true;
        e.ty.clone()
    }

    /// A PathView's path: its elements marked for the path, its attributes and percents for
    /// the marks, and each attribute's name numbered on the view.
    pub fn view_path(&mut self, f: &mut File, pv: ElemId, path: ElemId) {
        const RESERVED: &[&str] = &[
            "isCurrentItem",
            "onPath",
            "view",
            "Beginning",
            "Center",
            "End",
            "Contain",
            "SnapPosition",
            "NoHighlightRange",
            "ApplyRange",
            "StrictlyEnforceRange",
            "NoSnap",
            "SnapToItem",
            "SnapOneItem",
            "Shortest",
            "Positive",
            "Negative",
        ];
        let mut steps = 0;
        let children = f.elem(path).children.clone();
        for ch in children {
            let c = f.elem(ch);
            if c.pseudo || c.repeat {
                continue;
            }
            if is_path_step(&c.kind) {
                f.elem_mut(ch).attached_as = "pathStep".into();
                steps += 1;
                continue;
            }
            if c.kind != "PathAttribute" && c.kind != "PathPercent" {
                self.d.error(
                    c.loc,
                    format!(
                        "a Path holds PathMove, PathLine, PathQuad, PathCubic, PathArc, PathSvg, PathAngleArc, PathRectangle, PathPolyline, PathMultiline, PathCurve, PathText, PathAttribute and PathPercent, not a {}",
                        c.kind
                    ),
                );
                continue;
            }
            f.elem_mut(ch).attached_as = "pathMark".into();
            if f.elem(ch).kind == "PathPercent" {
                continue;
            }

            // What the rows read it by: a literal name.
            let (mut name, mut named, mut literal) = (String::new(), false, false);
            if let Some(i) = f.elem(ch).props.iter().position(|a| a.name == "name") {
                named = true;
                let a = &f.elem(ch).props[i];
                match a.value.as_deref() {
                    Some(v) if v.kind == ExprKind::StringLit && v.op.is_empty() => {
                        name = v.text.clone();
                        literal = true;
                    }
                    _ => self.d.error(a.loc, "a PathAttribute's name is a literal, as in name: \"itemScale\""),
                }
                f.elem_mut(ch).props.remove(i);
            }
            let cloc = f.elem(ch).loc;
            if !named {
                self.d.error(cloc, "a PathAttribute needs a name, which a delegate reads it by, as in PathAttribute { name: \"itemScale\"; value: 1 }");
                continue;
            }
            if name.is_empty() && !literal {
                continue; // its error above
            }
            // An empty name is no name a delegate can read (review 2026-11-08).
            let b = name.as_bytes();
            let word = !b.is_empty() && !b[0].is_ascii_digit() && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_');
            if !word {
                self.d.error(cloc, format!("a PathAttribute's name is a name, as PathView.<name> reads it; not '{name}'"));
                continue;
            }
            if RESERVED.contains(&name.as_str()) {
                self.d.error(cloc, format!("'{name}' is one of PathView's own names; call the attribute something else"));
                continue;
            }
            let attrs = &mut f.elem_mut(pv).path_attrs;
            let at = match attrs.iter().rposition(|n| *n == name) {
                Some(i) => i,
                None => {
                    attrs.push(name);
                    attrs.len() - 1
                }
            };
            f.elem_mut(ch).path_attr = at as i32;
        }
        if steps == 0 {
            self.d.error(f.elem(path).loc, "a Path with no elements has nowhere to put the rows; give it a PathLine or another element");
        }
    }

    /// The slot a PathView's copy's reads of its place on the path depend on, made when
    /// first read: a row slot of its own kind, which the view's placed hook dirties.
    pub fn path_place_slot(&mut self, f: &mut File, blk: ElemId) -> i32 {
        if f.elem(blk).path_place_slot >= 0 {
            return f.elem(blk).path_place_slot;
        }
        let slots = self.info_slots();
        let index = slots.len() as i32;
        slots.push(Slot { index, is_row: true, row_field: -2, elem: Some(blk), ..Slot::default() });
        f.elem_mut(blk).path_place_slot = index;
        index
    }

    /// The view's currentIndex read for `blk`'s copy (isCurrentItem's dependence).
    fn current_index_probe(&mut self, f: &mut File, e: &Expr, blk: ElemId, env: &mut Env) {
        let mut probe = Expr::new(ExprKind::Member, e.loc);
        probe.text = "currentIndex".into();
        let view = f.elem(blk).parent.expect("a delegate's view");
        self.read_element(f, &mut probe, view, "currentIndex", env);
        let ris = f.elem(blk).repeat_index_slot;
        if let Some(at) = env.slot
            && ris >= 0
        {
            self.slot_mut(at).deps.push(ris);
        }
    }

    /// `PathView.X`: its constants anywhere; in its delegate isCurrentItem, onPath and the
    /// attributes its path names.
    pub fn path_view_name(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        const NAMES: &[(&str, i32)] = &[
            ("Beginning", 0),
            ("Center", 1),
            ("End", 2),
            ("Contain", 4),
            ("SnapPosition", 5),
            ("NoHighlightRange", 0),
            ("ApplyRange", 1),
            ("StrictlyEnforceRange", 2),
            ("NoSnap", 0),
            ("SnapToItem", 1),
            ("SnapOneItem", 2),
            ("Shortest", 0),
            ("Positive", 1),
            ("Negative", 2),
        ];
        if let Some(&(_, v)) = NAMES.iter().find(|n| n.0 == e.text) {
            e.kind = ExprKind::Number;
            e.num = v as f64;
            e.is_int = true;
            e.a.clear();
            e.ty = Type::of(TypeKind::Int);
            return e.ty.clone();
        }
        let Some(blk) = path_view_block(f, env.elem) else {
            self.d.error(
                e.loc,
                format!(
                    "'PathView.{}' is read in a PathView's delegate; elsewhere PathView names positions (Beginning, Center, End, Contain, SnapPosition), highlight ranges, snap modes and movement directions",
                    e.text
                ),
            );
            e.ty = Type::default();
            return e.ty.clone();
        };
        if e.text == "isCurrentItem" {
            // Depends on the copy's index and the view's currentIndex.
            self.current_index_probe(f, e, blk, env);
            e.kind = ExprKind::Ident;
            e.a.clear();
            e.r#ref = Ref::ViewCurrent;
            e.ref_elem = Some(blk);
            e.ty = Type::of(TypeKind::Bool);
            return e.ty.clone();
        }
        let view = f.elem(blk).parent.expect("a delegate's view");
        let (mut k, mut what) = (-1, 0u8);
        if e.text == "onPath" {
            what = b'o';
        } else if let Some(i) = f.elem(view).path_attrs.iter().rposition(|n| *n == e.text) {
            k = i as i32;
            what = b'a';
        }
        if what == 0 {
            let attrs = &f.elem(view).path_attrs;
            let names: String = attrs.iter().map(|n| format!(", {n}")).collect();
            let none = if attrs.is_empty() { " -- and the attributes its path names, which this one names none of --" } else { "" };
            self.d.error(e.loc, format!("a PathView's delegate reads isCurrentItem, onPath, view{names}{none}; not '{}'", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }
        if let Some(at) = env.slot
            && env.info
        {
            let s = self.path_place_slot(f, blk);
            self.slot_mut(at).deps.push(s);
        }
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::PathPlace;
        e.ref_elem = Some(blk);
        e.ref_what = what;
        e.group_bit = k;
        e.ty = Type::of(if what == b'o' { TypeKind::Bool } else { TypeKind::Real });
        e.ty.clone()
    }

    /// `ListView.isCurrentItem`: whether this copy's row is the view's current one.
    pub fn view_current(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        let Some(blk) = delegate_view(f, env.elem).filter(|&b| f.elem(b).parent.is_some()) else {
            self.d.error(e.loc, "'ListView.isCurrentItem' is read in a ListView's delegate");
            e.ty = Type::default();
            return e.ty.clone();
        };
        // Depends on the copy's index and the view's currentIndex.
        self.current_index_probe(f, e, blk, env);
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::ViewCurrent;
        e.ref_elem = Some(blk);
        e.ty = Type::of(TypeKind::Bool);
        e.ty.clone()
    }

    /// `ListView.section`, `previousSection`, `nextSection` in a delegate.
    pub fn view_section_read(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        let Some(blk) = delegate_view(f, env.elem).filter(|&b| f.elem(b).parent.is_some()) else {
            self.d.error(e.loc, format!("'ListView.{}' is read in a ListView's delegate", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        };
        let view = f.elem(blk).parent.expect("checked");
        if f.elem(view).section_role.is_empty() {
            self.d.error(e.loc, format!("'ListView.{}' needs the view to have sections: give it section.property", e.text));
            e.ty = Type::default();
            return e.ty.clone();
        }
        if let Some(at) = env.slot {
            let ris = f.elem(blk).repeat_index_slot;
            if ris >= 0 {
                self.slot_mut(at).deps.push(ris);
            }
            if env.info {
                let rs = self.row_slot(f, blk, -1);
                self.slot_mut(at).deps.push(rs);
            }
        }
        e.ref_what = match e.text.as_str() {
            "section" => b'c',
            "previousSection" => b'p',
            _ => b'n',
        };
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::ViewSection;
        e.ref_elem = Some(blk);
        e.ty = Type::of(TypeKind::String);
        e.ty.clone()
    }

    /// In a TestCase, `c.inc.text` and `sp.saveButton.enabled`: a property of an element
    /// with an id inside an instance the TestCase holds -- what tests read through an
    /// id inside a component. Only in its functions: a binding could not tell when it
    /// changed. Answers false when `e` is not that shape, for the ordinary check to have its
    /// say.
    pub fn testcase_inner_read(&mut self, f: &mut File, e: &mut Expr, env: &Env) -> bool {
        let Some(c) = env.comp else { return false };
        if f.components[c.idx()].base != "TestCase" || !env.info || e.a.is_empty() || e.a[0].kind != ExprKind::Member {
            return false;
        }
        let mut path = Vec::new();
        if !id_path(&e.a[0], &mut path) || path.len() < 2 || self.is_local_or_param(env, &path[0]) {
            return false;
        }
        let Some(el) = self.current_info.as_ref().and_then(|i| find_id(f, i, &path[0], env.elem)) else { return false };
        let elx = f.elem(el);
        if elx.instance_of.is_none() || elx.owning_repeat.is_some() || instance_prop(f, elx, &path[1]).is_some() {
            return false;
        }
        // Each step is found inside the component the path is in: through an instance,
        // that instance's component; through a plain element, the same component, below
        // that element (its children are that component's too). An instance's step is its
        // accessor.
        let mut hops: Vec<(String, bool)> = Vec::new();
        let mut tc = elx.instance_of;
        let mut inn: Option<ElemId> = None;
        for k in 1..path.len() {
            let Some(tcc) = tc.filter(|t| f.components[t.idx()].root.is_some()) else { return false };
            let tcomp = &f.components[tcc.idx()];
            let from = match inn {
                Some(i) if f.elem(i).instance_of.is_none() => i,
                _ => tcomp.root.expect("checked"),
            };
            inn = find_in_tree(f, from, &path[k]);
            let Some(i) = inn else {
                if k == 1 {
                    return false;
                }
                self.d.error(e.loc, format!("'{}' holds no element with the id '{}' inside {}", path[k - 1], path[k], tcomp.name));
                e.ty = Type::default();
                return true;
            };
            if f.elem(i).owning_repeat.is_some() {
                self.d.error(e.loc, format!("'{}' is inside a repeated block in {}, one per copy, so a TestCase cannot read it by its id", path[k], tcomp.name));
                e.ty = Type::default();
                return true;
            }
            hops.push((path[k].clone(), f.elem(i).instance_of.is_some()));
            if let Some(ic) = f.elem(i).instance_of {
                tc = Some(ic);
            }
        }
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot read inside an instance; read '{}' in a test function", e.text));
            return true;
        }
        let inn = inn.expect("a path of two or more");
        let name = e.text.clone();
        if f.elem(inn).instance_of.is_some()
            && let Some(ip) = instance_prop(f, f.elem(inn), &name)
            && !ip.is_default
        {
            e.r#ref = Ref::Inner;
            e.ref_elem = Some(el);
            (e.inner_path, e.inner_decl) = (hops, true);
            e.text = ip.name.clone();
            e.ty = ip.ty.clone();
            return true;
        }
        if name == "enabled" || name == "visible" || name == "opacity" {
            // A plain element is read through a const accessor its component gives it for
            // this (test_read); an instance through its root, which dil::Component hands
            // out const as dil_root_().
            let tcomp = &f.components[tc.expect("a component").idx()];
            let ix = f.elem(inn);
            if ix.instance_of.is_none() {
                let taken = tcomp.props.iter().any(|p| p.name == ix.id) || tcomp.funcs.iter().any(|x| x.name == ix.id);
                // A container has its accessor wherever its component was generated; any
                // other element gets one from this compile, so only from a component this
                // file generates.
                let leaf = !holds_children(&ix.kind) || ix.kind == "Loader" || delegate_view_kind(&ix.kind);
                if taken || ix.pseudo || ix.repeat || ix.parent.is_none() || (leaf && tcomp.imported) {
                    let why = if taken {
                        format!("{} has a property or a function of that name", tcomp.name)
                    } else if leaf && tcomp.imported {
                        format!("{0} is generated from another file; test it there, or read a property {0} declares", tcomp.name)
                    } else {
                        format!("it is no item of {}", tcomp.name)
                    };
                    self.d.error(e.loc, format!("'{}' cannot be read from a TestCase: {why}", path.last().expect("a path")));
                    e.ty = Type::default();
                    return true;
                }
                f.elem_mut(inn).test_read = true;
            }
            e.r#ref = Ref::Inner;
            e.ref_elem = Some(el);
            (e.inner_path, e.inner_decl) = (hops, false);
            e.ty = Type::of(if name == "opacity" { TypeKind::Real } else { TypeKind::Bool });
            return true;
        }
        self.d.error(
            e.loc,
            format!("a TestCase reads an inner element's declared properties, enabled, visible and opacity; '{}' has no '{name}' it can read", path.last().expect("a path")),
        );
        e.ty = Type::default();
        true
    }
}
