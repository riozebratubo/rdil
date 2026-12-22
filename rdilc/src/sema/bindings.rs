//! Anchors in containers that place their children, and the Binding element (dil_sema.cpp
//! 18586..19244): layout_anchor_pass(), binding_element(). (plain_value, alias_target,
//! alias_bound and own_prop_bindings, between them in dilc, are in lower_popups.rs.)

use super::blocks::clone_expr;
use super::did_you_mean::did_you_mean;
use super::element_tables::find_spec;
use super::elements::{find_assignment, is_free, is_layout, kind_of, parent_kind_for};
use super::env::Env;
use super::lookup::find_id;
use super::members::comp_prop;
use super::run::Sema;
use super::{Sink, same_field};
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;

fn ident(loc: Loc, text: &str) -> Box<Expr> {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    Box::new(x)
}

/// `<base>.<text>`
fn member(loc: Loc, base: Box<Expr>, text: &str) -> Box<Expr> {
    let mut m = Expr::new(ExprKind::Member, loc);
    m.text = text.into();
    m.a.push(*base);
    Box::new(m)
}

fn bool_true(loc: Loc) -> Box<Expr> {
    let mut b = Expr::new(ExprKind::BoolLit, loc);
    b.bval = true;
    Box::new(b)
}

impl Sema<'_> {
    /// Anchors written on a child of something that places its children itself, the way
    /// code writes them: a ToolBar's or a Pane's content, a
    /// button's contentItem, a child of a Row. Each becomes what that container does with a
    /// child:
    ///   anchors.fill: parent        in a layout: Layout.fillWidth and fillHeight; in a
    ///                               StackLayout (a slot's holder) nothing, it fills already
    ///   anchors.centerIn: parent    centred: Layout.alignment in a layout, alignment in a
    ///                               Row, a Column or a Flow
    ///   anchors.verticalCenter: parent.verticalCenter, and top/bottom, across a row;
    ///   horizontalCenter, left and right across a column: the same alignment
    /// Anything else -- an anchor along the axis the container places, a margin, an anchor
    /// to a sibling -- is left for assignment() to refuse.
    pub fn layout_anchor_pass(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let Some(parent) = f.elem(e).parent else { continue };
            if f.elem(e).repeat || f.elem(e).pseudo {
                continue;
            }
            let pk = parent_kind_for(f, parent, f.elem(e)).to_string();
            if is_free(&pk) {
                continue;
            }
            let layout = is_layout(&pk);
            let stack = pk == "StackLayout";
            let row = pk == "HorizontalLayout" || pk == "Row" || pk == "Flow";
            let column = pk == "VerticalLayout" || pk == "Column";
            let grid = pk == "GridLayout";
            let position = pk == "Row" || pk == "Column" || pk == "Flow";
            if !layout && !stack && !position {
                continue;
            }
            // Anything to do? Nothing is moved unless something is translated.
            if !f.elem(e).props.iter().any(|a| a.name.starts_with("anchors.")) {
                continue;
            }

            // What the value names: `parent`, or `parent.<edge>`.
            let names_parent = |a: &Assignment, edge: Option<&str>| {
                let Some(v) = a.value.as_deref() else { return false };
                match edge {
                    None => v.kind == ExprKind::Ident && v.text == "parent",
                    Some(edge) => v.kind == ExprKind::Member && v.text == edge && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text == "parent",
                }
            };
            // ...or a sibling's centre across the container's axis, which is the container's
            // own centre line when that sibling is what makes the row as tall (the column as
            // wide) as it is -- the usual case: a label centred on the SpinBox beside it.
            let siblings: Vec<String> = f.elem(parent).children.iter().filter(|&&s| s != e).map(|&s| f.elem(s).id.clone()).collect();
            let names_sibling = |a: &Assignment, edge: &str| {
                let Some(v) = a.value.as_deref() else { return false };
                v.kind == ExprKind::Member && v.text == edge && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && siblings.contains(&v.a[0].text)
            };

            let mut align: Vec<&str> = Vec::new(); // Dil.Align* flags, joined with |
            let (mut fill, mut took) = (false, false);
            let mut at = Loc::default();
            let mut kept = Vec::new();
            for a in std::mem::take(&mut f.elem_mut(e).props) {
                let n = a.name.as_str();
                let mut taken = true;
                if n == "anchors.fill" && names_parent(&a, None) && (layout || stack) {
                    fill = layout;
                } else if n == "anchors.centerIn" && names_parent(&a, None) && !stack {
                    align.push("AlignCenter");
                } else if !stack
                    && (row || grid)
                    && ((n == "anchors.verticalCenter" && (names_parent(&a, Some("verticalCenter")) || names_sibling(&a, "verticalCenter")))
                        || (n == "anchors.top" && names_parent(&a, Some("top")))
                        || (n == "anchors.bottom" && names_parent(&a, Some("bottom"))))
                {
                    align.push(match n {
                        "anchors.top" => "AlignTop",
                        "anchors.bottom" => "AlignBottom",
                        _ => "AlignVCenter",
                    });
                } else if !stack
                    && (column || grid)
                    && ((n == "anchors.horizontalCenter" && (names_parent(&a, Some("horizontalCenter")) || names_sibling(&a, "horizontalCenter")))
                        || (n == "anchors.left" && names_parent(&a, Some("left")))
                        || (n == "anchors.right" && names_parent(&a, Some("right"))))
                {
                    align.push(match n {
                        "anchors.left" => "AlignLeft",
                        "anchors.right" => "AlignRight",
                        _ => "AlignHCenter",
                    });
                } else {
                    taken = false;
                }
                if taken {
                    at = a.loc;
                    took = true;
                } else {
                    kept.push(a);
                }
            }
            // `kept` holds every assignment not translated; it is what the element has
            // from here on either way.
            f.elem_mut(e).props = kept;
            if !took {
                continue;
            }

            // Both edges across the axis is as wide (as tall) as the container, which
            // positioners allow: a fill, not two alignments at once.
            let mut both = |a: &str, b: &str| {
                if !align.contains(&a) || !align.contains(&b) {
                    return false;
                }
                align.retain(|x| *x != a && *x != b);
                true
            };
            let mut fill_w = both("AlignLeft", "AlignRight");
            let mut fill_h = both("AlignTop", "AlignBottom");

            // In a Row or a Column, the margins that go with what was translated: the child's
            // own offset across the line -- a Row child's y, topMargin with `top`,
            // -bottomMargin with `bottom`, the offset with its centre; a Column child's x the
            // same way -- and a fill across is the parent's size less both.
            if position && (row || column) {
                let (mut m_top, mut m_bottom, mut m_left, mut m_right, mut m_all, mut off_v, mut off_h) = (None, None, None, None, None, None, None);
                let mut rest = Vec::new();
                for mut a in std::mem::take(&mut f.elem_mut(e).props) {
                    let to = match a.name.as_str() {
                        "anchors.topMargin" => Some(&mut m_top),
                        "anchors.bottomMargin" => Some(&mut m_bottom),
                        "anchors.leftMargin" => Some(&mut m_left),
                        "anchors.rightMargin" => Some(&mut m_right),
                        "anchors.margins" => Some(&mut m_all),
                        "anchors.verticalCenterOffset" if row => Some(&mut off_v),
                        "anchors.horizontalCenterOffset" if column => Some(&mut off_h),
                        _ => None,
                    };
                    if let Some(to) = to
                        && a.value.is_some()
                    {
                        *to = a.value.take();
                        continue;
                    }
                    rest.push(a);
                }
                f.elem_mut(e).props = rest;

                let margin = |own: &Option<Box<Expr>>| own.as_deref().or(m_all.as_deref()).map(|x| Box::new(clone_expr(x)));
                let has_flag = |fl: &str| align.contains(&fl);
                let put = |f: &mut File, name: &str, v: Option<Box<Expr>>| {
                    let Some(v) = v else { return };
                    if f.elem(e).props.iter().any(|a| a.name == name) {
                        return;
                    }
                    f.elem_mut(e).props.push(Assignment::new(at, name, Some(v)));
                };
                let negate = |v: Option<Box<Expr>>| {
                    v.map(|v| {
                        let mut n = Expr::new(ExprKind::Unary, at);
                        n.op = "-".into();
                        n.a.push(*v);
                        Box::new(n)
                    })
                };
                // parent.<size> less whichever margins there are.
                let less = |size: &str, a: Option<Box<Expr>>, b: Option<Box<Expr>>| {
                    let mut v = member(at, ident(at, "parent"), size);
                    for m in [a, b].into_iter().flatten() {
                        let mut s = Expr::new(ExprKind::Binary, at);
                        s.op = "-".into();
                        s.a.push(*v);
                        s.a.push(*m);
                        v = Box::new(s);
                    }
                    Some(v)
                };
                if row {
                    if fill_h {
                        if margin(&m_top).is_some() || margin(&m_bottom).is_some() {
                            put(f, "height", less("height", margin(&m_top), margin(&m_bottom)));
                            put(f, "y", margin(&m_top));
                            fill_h = false; // the size is written
                        }
                    } else if has_flag("AlignTop") {
                        put(f, "y", margin(&m_top));
                    } else if has_flag("AlignBottom") {
                        put(f, "y", negate(margin(&m_bottom)));
                    } else if has_flag("AlignVCenter") && off_v.is_some() {
                        put(f, "y", off_v.take());
                    }
                }
                if column {
                    if fill_w {
                        if margin(&m_left).is_some() || margin(&m_right).is_some() {
                            put(f, "width", less("width", margin(&m_left), margin(&m_right)));
                            put(f, "x", margin(&m_left));
                            fill_w = false;
                        }
                    } else if has_flag("AlignLeft") {
                        put(f, "x", margin(&m_left));
                    } else if has_flag("AlignRight") {
                        put(f, "x", negate(margin(&m_right)));
                    } else if has_flag("AlignHCenter") && off_h.is_some() {
                        put(f, "x", off_h.take());
                    }
                }
            }

            let push = |f: &mut File, name: &str, v: Box<Expr>| f.elem_mut(e).props.push(Assignment::new(at, name, Some(v)));
            // In a layout that is a fill; in a positioner, which has no Layout.*, it is the
            // parent's size, which is what the two anchors come to.
            if fill || (fill_w && layout) {
                push(f, "Layout.fillWidth", bool_true(at));
            }
            if fill || (fill_h && layout) {
                push(f, "Layout.fillHeight", bool_true(at));
            }
            if fill_w && !layout {
                push(f, "width", member(at, ident(at, "parent"), "width"));
            }
            if fill_h && !layout {
                push(f, "height", member(at, ident(at, "parent"), "height"));
            }
            // Centred along a layout's axis as well as across it: the room its children
            // leave is split round them (BoxLayout::arrange).
            if layout && !grid && align.contains(&"AlignCenter") {
                push(f, "Layout.centerIn", bool_true(at));
            }
            if !align.is_empty() {
                let mut v: Option<Box<Expr>> = None;
                for fl in &align {
                    let m = member(at, ident(at, "Dil"), fl);
                    v = Some(match v {
                        None => m,
                        Some(prev) => {
                            let mut b = Expr::new(ExprKind::Binary, at);
                            b.op = "|".into();
                            b.a.push(*prev);
                            b.a.push(*m);
                            Box::new(b)
                        }
                    });
                }
                push(f, if layout { "Layout.alignment" } else { "alignment" }, v.expect("one flag at least"));
            }
        }
    }

    /// `Binding { on: band.color; value: ...; when: ... }`. While `when` is true the target
    /// takes `value`; when it goes false it goes back to what it says on the element. Both
    /// are compiled in, so the restore is exact and immediate. A component property with a
    /// binding of its own was rewritten by own_prop_bindings(); one with no binding is
    /// written while `when` holds, its value before given back after.
    pub fn binding_element(&mut self, f: &mut File, c: CompId, e: ElemId) {
        let ci = c.idx();
        let (mut on, mut value, mut when) = (None, None, None);
        for (i, a) in f.elem(e).props.iter().enumerate() {
            match a.name.as_str() {
                "on" => on = Some(i),
                "value" => value = Some(i),
                "when" => when = Some(i),
                _ => self.d.error(a.loc, "'Binding' takes `on`, `value` and `when'"),
            }
        }
        if let Some(h) = f.elem(e).handlers.first() {
            self.d.error(h.loc, "'Binding' takes no handlers");
        }
        let x = f.elem(e);
        let has = |i: Option<usize>| i.is_some_and(|i| x.props[i].value.is_some());
        let (Some(on), Some(value), Some(when)) = (on, value, when) else {
            self.d.error(x.loc, "'Binding' needs `on:`, `value:` and `when:`");
            return;
        };
        if !has(Some(on)) || !has(Some(value)) || !has(Some(when)) {
            self.d.error(x.loc, "'Binding' needs `on:`, `value:` and `when:`");
            return;
        }

        let t = x.props[on].value.as_deref().expect("checked");
        // `band.color`, or a grouped property, `label.font.pixelSize`: the id, and the
        // property's name as its table spells it.
        let mut pname = String::new();
        let mut idx = t;
        while idx.kind == ExprKind::Member && idx.a.len() == 1 {
            pname = if pname.is_empty() { idx.text.clone() } else { format!("{}.{pname}", idx.text) };
            idx = &idx.a[0];
        }
        let tloc = t.loc;
        if t.kind != ExprKind::Member || idx.kind != ExprKind::Ident {
            self.d.error(tloc, "`on:` names an element's property to write, as in on: band.color");
            return;
        }
        let idname = idx.text.clone();

        // The element as the Binding sees it: its own copy's first, then the copies around
        // it, then the component's.
        let Some(el) = find_id(f, self.info(), &idname, Some(e)) else {
            let m = format!("no element with id '{idname}'{}", did_you_mean(&idname, &self.id_candidates(f)));
            self.d.error(tloc, m);
            return;
        };
        // The component's own property or alias, through its root's id: its setter while
        // `when` holds, and the value it had before given back when `when` stops.
        if f.components[ci].root == Some(el)
            && !pname.contains('.')
            && let Some(pi) = self.find_prop(f, c, &pname)
        {
            let cname = f.components[ci].name.clone();
            if f.elem(e).owning_repeat.is_some() {
                self.d.error(
                    tloc,
                    format!("a Binding inside a repeated block is one per copy, and '{pname}' is {cname}'s own, one for them all; write the Binding outside the block"),
                );
                return;
            }
            let p = &f.components[ci].props[pi];
            if p.readonly || p.is_state || p.is_default || !p.bind_native.is_empty() || p.hidden {
                let why = if p.readonly {
                    "it is readonly"
                } else if p.is_state {
                    "the states decide it"
                } else if p.is_default {
                    "it is where children go"
                } else {
                    "it is bound to C++"
                };
                self.d.error(tloc, format!("'{pname}' cannot be written by a Binding: {why}"));
                return;
            }
            let want = p.ty.clone();
            f.elem_mut(e).bind_prop = Some(comp_prop(c, pi));
            let root = f.components[ci].root;
            let sink = self.scratch.sink();
            let mut env = Env { comp: Some(c), info: true, elem: root, slot: Some(sink), ..Env::default() };
            self.bind_value_when(f, e, value, when, &mut env, &want);
            let mut tmp = self.scratch.take_sink(sink);
            let info = self.info_mut();
            tmp.index = info.slots.len() as i32;
            tmp.elem = Some(e);
            tmp.is_bind = true;
            let index = tmp.index;
            info.slots.push(tmp);
            f.elem_mut(e).bind_slot = index;
            return;
        }
        // One per copy on one side and not on the other (dilc review 2026-10-19 S2-2): a
        // Binding inside the same copy works.
        if f.elem(el).owning_repeat != f.elem(e).owning_repeat {
            let m = if f.elem(el).owning_repeat.is_some() {
                format!("'{idname}' is inside a repeated block, one per copy, so a Binding outside that block cannot name it; write the Binding inside the block, beside it")
            } else {
                format!("a Binding inside a repeated block is one per copy, and '{idname}' is outside it, one for them all; bind '{idname}.{pname}' where it is written instead")
            };
            self.d.error(tloc, m);
            return;
        }
        if let Some(ic) = f.elem(el).instance_of {
            self.d.error(tloc, format!("'Binding' writes an element's property; set a property of {} from a handler instead", f.components[ic.idx()].name));
            return;
        }

        let spec = find_spec(kind_of(f, f.elem(el)), &pname);
        let refused = |s: &super::PropSpec| {
            matches!(
                s.sink,
                Sink::AlignEnum
                    | Sink::AxisEnum
                    | Sink::OriginEnum
                    | Sink::Size
                    | Sink::ItemRef
                    | Sink::Sequence
                    | Sink::Poll
                    | Sink::EchoEnum
                    | Sink::ImhFlags
                    | Sink::NotationEnum
                    | Sink::Regex
                    | Sink::WrapEnum
            )
        };
        let spec = match spec {
            Some(s) if !refused(s) => s,
            Some(_) => {
                self.d.error(tloc, format!("'{pname}' cannot be written by a Binding"));
                return;
            }
            None => {
                let m = format!("'{idname}' has no property '{pname}'{}", did_you_mean(&pname, &self.element_prop_candidates(f, el)));
                self.d.error(tloc, m);
                return;
            }
        };
        // An Accessible.* written only here needs the attached object too.
        if pname.starts_with("Accessible.") {
            f.elem_mut(el).has_accessible = true;
        }

        // Its own value under either spelling: `border.color` and `borderColor` are one field
        // (dilc review 2026-11-04h).
        let elx = f.elem(el);
        let rest = find_assignment(elx, &pname).or_else(|| elx.props.iter().find(|x| x.spec.is_some_and(|s| same_field(s, spec))));
        let Some(rest) = rest.filter(|r| r.value.is_some()) else {
            self.d.error(f.elem(e).loc, format!("give '{idname}.{pname}' a value of its own: that is what `when` going false goes back to"));
            return;
        };
        let rest_slot = rest.slot;
        {
            let x = f.elem_mut(e);
            x.bind_elem = Some(el);
            x.bind_spec = Some(spec);
        }

        // Its own slot: what `when` and `value` read, plus the slot it overrides, so it is
        // re-applied whenever that recomputes and lands after it in the order.
        let sink = self.scratch.sink();
        let mut env = Env { comp: Some(c), info: true, elem: Some(el), slot: Some(sink), length: spec.length, ..Env::default() };
        self.bind_value_when(f, e, value, when, &mut env, &Type::of(spec.ty));
        if spec.length {
            self.slot_mut(sink).deps.push(0);
        }
        if rest_slot >= 0 {
            self.slot_mut(sink).deps.push(rest_slot);
        }
        let mut tmp = self.scratch.take_sink(sink);
        let info = self.info_mut();
        tmp.index = info.slots.len() as i32;
        tmp.elem = Some(e);
        tmp.is_bind = true;
        tmp.geometry = spec.geometry;
        let index = tmp.index;
        info.slots.push(tmp);
        f.elem_mut(e).bind_slot = index;
    }

    /// A Binding's `value` checked against `want`, and its `when` as a bool, reading into
    /// env's slot.
    fn bind_value_when(&mut self, f: &mut File, e: ElemId, value: usize, when: usize, env: &mut Env, want: &Type) {
        let mut v = f.elem_mut(e).props[value].value.take().expect("checked");
        let got = self.check_assign(f, &mut v, env, want);
        self.require_assignable(f, &got, want, v.loc, "'value'");
        self.reject_percent(&v);
        f.elem_mut(e).props[value].value = Some(v);

        let mut cond = env.clone();
        cond.length = false;
        let mut w = f.elem_mut(e).props[when].value.take().expect("checked");
        let b = Type::of(TypeKind::Bool);
        let ct = self.check(f, &mut w, &mut cond, b.clone());
        if ct != b && ct.kind != TypeKind::Unknown {
            self.d.error(w.loc, format!("'when' must be a bool, not {}", type_name(&ct)));
        }
        self.reject_percent(&w);
        f.elem_mut(e).props[when].value = Some(w);
    }
}
