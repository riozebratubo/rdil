//! Lowerings component() runs (dil_sema.cpp 14698..15184): view_sections(),
//! roles_wrap(), roles_pre_pass(), easing_index(), lower_edit_delegates(),
//! lower_edit_delegate_children(), lower_stack_transitions().

use super::blocks::clone_expr;
use super::declare::{find_field, struct_decl};
use super::elements::{instance_prop, view_kind};
use super::run::Sema;
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;

/// `ComboBox { model: xs; textRole: "name"; valueRole: "id" }`: this picks the fields at run
/// time; here the control only ever holds strings, and the fields are picked where the model
/// is written, when the row's type is known.
pub fn roles_wrap(model: Expr, field: &str, loc: Loc) -> Expr {
    let mut c = Expr::new(ExprKind::Call, loc);
    c.qual = "$roles".into();
    c.text = "project".into();
    let mut f = Expr::new(ExprKind::StringLit, loc);
    f.text = field.into();
    c.a.push(model);
    c.a.push(f);
    c
}

/// A StackView transition's easing, as the index the runtime's easing table takes.
pub fn easing_index(n: &str) -> i32 {
    if n == "Linear" {
        return 0;
    }
    const FAM: [&str; 10] = ["Quad", "Cubic", "Quart", "Quint", "Sine", "Expo", "Circ", "Elastic", "Back", "Bounce"];
    const DIR: [&str; 4] = ["In", "Out", "InOut", "OutIn"];
    for (fi, fam) in FAM.iter().enumerate() {
        for (di, dir) in DIR.iter().enumerate() {
            if n == format!("{dir}{fam}") {
                return 5 + fi as i32 * 4 + di as i32;
            }
        }
    }
    -1
}

fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

impl Sema<'_> {
    /// Once the rows' types are known: a view's section.property names a field of them that
    /// reads as a label.
    pub fn view_sections(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            if !view_kind(&el.kind) || el.instance_of.is_some() || el.section_role.is_empty() {
                continue;
            }
            if el.kind == "GridView" || el.kind == "MasonryView" {
                self.d.error(el.section_loc, format!("a {} has no sections; a ListView does", el.kind));
                continue;
            }
            let Some(blk) = el.children.iter().rev().copied().find(|&ch| f.elem(ch).in_view) else { continue };
            let rt = &f.elem(blk).row_type;
            let fd = if rt.kind == TypeKind::Struct { rt.st.and_then(|st| find_field(struct_decl(f, st), &el.section_role)) } else { None };
            let Some(fd) = fd else {
                let tail = if rt.kind == TypeKind::Struct { "" } else { ", and these rows have no fields" };
                self.d.error(el.section_loc, format!("section.property names a field of the rows; '{}' is not one{tail}", el.section_role));
                continue;
            };
            if !matches!(fd.ty.kind, TypeKind::String | TypeKind::Enum | TypeKind::Int) {
                self.d.error(el.section_loc, format!("section.property's field is a label: a string, an enum or an int, not {}", type_name(&fd.ty)));
            }
        }
    }

    /// `model` becomes the text of every row's `textRole`, and `values` (a property the
    /// component declares beside `valueRole`) the text of its `valueRole`. A model that is
    /// already a list of strings is left as it is.
    pub fn roles_pre_pass(&mut self, f: &mut File, e: ElemId) {
        let el = f.elem(e);
        if instance_prop(f, el, "textRole").is_none() || instance_prop(f, el, "model").is_none() {
            return;
        }
        let (mut model, mut text, mut value) = (None, None, None);
        for (i, a) in el.props.iter().enumerate() {
            match a.name.as_str() {
                "model" => model = Some(i),
                "textRole" => text = Some(i),
                "valueRole" => value = Some(i),
                _ => {}
            }
        }
        let Some(mi) = model.filter(|&i| el.props[i].value.is_some()) else { return };

        let role = |s: &mut Sema, i: Option<usize>| -> String {
            let Some(a) = i.map(|i| &el.props[i]) else { return String::new() };
            let Some(v) = a.value.as_deref() else { return String::new() };
            if v.kind != ExprKind::StringLit {
                s.d.error(v.loc, format!("'{}' names a field of the model's rows, written as a string: it is picked at compile time", a.name));
                return String::new();
            }
            v.text.clone()
        };
        let trole = role(self, text);
        let vrole = role(self, value);

        let at = el.props[mi].loc;
        let mut vals = None;
        if !vrole.is_empty() && instance_prop(f, el, "values").is_some() {
            let mut v = roles_wrap(clone_expr(el.props[mi].value.as_deref().expect("checked")), &vrole, at);
            // What is wrong with the model itself is said once, for `model`.
            if !trole.is_empty() {
                v.op = "quiet".into();
            }
            vals = Some(v);
        }
        if !trole.is_empty() {
            let m = f.elem_mut(e).props[mi].value.take().expect("checked");
            f.elem_mut(e).props[mi].value = Some(Box::new(roles_wrap(*m, &trole, at)));
        }
        if let Some(v) = vals {
            f.elem_mut(e).props.push(Assignment { loc: at, name: "values".into(), value: Some(Box::new(v)), ..Assignment::default() });
        }
    }

    /// `TableView.editDelegate: TextField { }` in a table's delegate becomes an ordinary child
    /// of the delegate's root, last, so it is over the rest: it fills the cell, and shows
    /// while the cell is being edited -- where the table would put it. One written deeper
    /// inside the delegate -- in a Row of it -- goes up to the delegate's root first, so it
    /// fills the cell rather than whatever held it.
    pub fn lower_edit_delegates(&mut self, f: &mut File, root: ElemId) {
        fn find(f: &File, e: ElemId, droot: Option<ElemId>, moves: &mut Vec<(ElemId, ElemId, ElemId)>) {
            for &ch in &f.elem(e).children {
                let c = f.elem(ch);
                if c.attached_as == "TableView.editDelegate"
                    && let Some(d) = droot
                    && e != d
                {
                    moves.push((e, ch, d));
                }
                // A view's block: its first child is the delegate's root.
                let inner = if c.in_view && !c.children.is_empty() { Some(c.children[0]) } else { droot };
                find(f, ch, inner, moves);
            }
        }
        let mut moves = Vec::new();
        find(f, root, None, &mut moves);
        for (holder, ed, droot) in moves {
            if let Some(i) = f.elem(holder).children.iter().position(|&c| c == ed) {
                f.elem_mut(holder).children.remove(i);
                f.elem_mut(ed).parent = Some(droot);
                f.elem_mut(droot).children.push(ed);
            }
        }
        self.lower_edit_delegate_children(f, root);
    }

    fn lower_edit_delegate_children(&mut self, f: &mut File, e: ElemId) {
        for ch in f.elem(e).children.clone() {
            self.lower_edit_delegate_children(f, ch);
        }
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let ch = f.elem(e).children[i];
            if f.elem(ch).attached_as != "TableView.editDelegate" {
                i += 1;
                continue;
            }
            let c = f.elem_mut(ch);
            c.attached_as.clear();
            c.edit_delegate = true;
            let loc = c.loc;
            if !c.props.iter().any(|a| a.name == "anchors.fill") {
                c.props.push(Assignment { loc, name: "anchors.fill".into(), value: Some(Box::new(ident(loc, "parent"))), ..Assignment::default() });
            }
            if !c.props.iter().any(|a| a.name == "visible") {
                c.props.push(Assignment { loc, name: "visible".into(), value: Some(Box::new(ident(loc, "editing"))), ..Assignment::default() });
            }
            // Last, so it paints over what the delegate shows.
            let n = f.elem(e).children.len();
            if i + 1 != n {
                let moved = f.elem_mut(e).children.remove(i);
                f.elem_mut(e).children.push(moved);
                // dilc steps back one and goes on: the element now at i is looked at next
                continue;
            }
            i += 1;
        }
    }

    /// A StackView's `pushEnter`, `pushExit`, `popEnter` and `popExit`: each a Transition
    /// holding one NumberAnimation on the page that moves (implicit target). The
    /// animation is read here, into the properties StackView declares for the role
    /// (`pushEnter.property`, `.from`, `.to`, `.duration`, `.easing`), so what the runtime
    /// holds is five numbers and no animation object, and a stack that writes none has none
    /// of it.
    pub fn lower_stack_transitions(&mut self, f: &mut File, e: ElemId) {
        for ch in f.elem(e).children.clone() {
            self.lower_stack_transitions(f, ch);
        }
        if f.elem(e).kind != "StackView" {
            return;
        }

        let mut i = 0;
        while i < f.elem(e).children.len() {
            let t = f.elem(e).children[i];
            let role = f.elem(t).slot_name.clone(); // written `pushEnter: Transition { ... }`
            if f.elem(t).kind != "Transition" || !matches!(role.as_str(), "pushEnter" | "pushExit" | "popEnter" | "popExit") {
                i += 1;
                continue;
            }

            let mut anim = None;
            for &c in &f.elem(t).children {
                let cx = f.elem(c);
                if (cx.kind == "NumberAnimation" || cx.kind == "PropertyAnimation") && anim.is_none() {
                    anim = Some(c);
                } else {
                    self.d.error(cx.loc, format!("a StackView's '{role}' is one NumberAnimation on the page that moves; a {} is more than DIL plays", cx.kind));
                }
            }
            let Some(anim) = anim else {
                self.d.error(
                    f.elem(t).loc,
                    format!("'{role}' needs a NumberAnimation, as in `{role}: Transition {{ NumberAnimation {{ property: \"opacity\"; from: 0; to: 1 }} }}`"),
                );
                f.elem_mut(e).children.remove(i);
                continue;
            };

            let take = |f: &mut File, name: &str| -> Option<Box<Expr>> { f.elem_mut(anim).props.iter_mut().find(|a| a.name == name).and_then(|a| a.value.take()) };
            let aloc = f.elem(anim).loc;
            let mut puts: Vec<Assignment> = Vec::new();
            let mut put = |leaf: &str, v: Option<Box<Expr>>| {
                if let Some(v) = v {
                    puts.push(Assignment { loc: aloc, name: format!("{role}.{leaf}"), value: Some(v), ..Assignment::default() });
                }
            };

            let prop = take(f, "property");
            if !prop.as_deref().is_some_and(|p| p.kind == ExprKind::StringLit && matches!(p.text.as_str(), "opacity" | "x" | "y" | "scale" | "rotation")) {
                self.d.error(aloc, format!("a StackView's '{role}' animates `property: \"opacity\"`, \"x\", \"y\", \"scale\" or \"rotation\" of the page"));
            } else {
                put("property", prop);
                put("from", take(f, "from"));
                put("to", take(f, "to"));
                let mut dur = take(f, "duration");
                if let Some(d) = dur.as_deref_mut()
                    && d.kind == ExprKind::Number
                {
                    if d.unit == Unit::Sec {
                        d.num *= 1000.0;
                    }
                    d.unit = Unit::None;
                }
                put("duration", dur);
                let ease = take(f, "easing.type");
                if let Some(ease) = ease {
                    if !(ease.kind == ExprKind::Member && !ease.a.is_empty() && ease.a[0].kind == ExprKind::Ident && ease.a[0].text == "Easing") {
                        self.d.error(ease.loc, format!("a StackView's '{role}' takes its easing by name, as in easing.type: Easing.OutCubic"));
                    } else {
                        let idx = easing_index(&ease.text);
                        if idx < 0 {
                            self.d.error(ease.loc, format!("unknown easing '{}'", ease.text));
                        } else {
                            let mut n = Expr::new(ExprKind::Number, ease.loc);
                            n.num = idx as f64;
                            n.is_int = true;
                            put("easing", Some(Box::new(n)));
                        }
                    }
                }
                // Whatever else the animation was given went with it without a word: a
                // property misspelt (`too: 0`, so the page never moved), or one a StackView
                // does not play (review 2026-11-14d).
                for a in &f.elem(anim).props {
                    if a.value.is_some() {
                        self.d.error(a.loc, format!("a StackView's '{role}' plays property, from, to, duration and easing.type; '{}' is not one of them", a.name));
                    }
                }
                for h in &f.elem(anim).handlers {
                    self.d.error(h.loc, format!("a StackView's '{role}' is five numbers, not an animation that runs: '{}' has nothing to hear", h.name));
                }
            }
            f.elem_mut(e).props.extend(puts);
            f.elem_mut(e).children.remove(i);
        }
    }
}
