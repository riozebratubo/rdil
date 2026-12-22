//! ScrollBar written as an element, and its parts (dil_sema.cpp 9241,
//! See the ScrollBar lowering.

use super::lower::bump_id_generation;
use crate::ast::{Assignment, ElemId, Element, Expr, ExprKind, File};
use std::collections::HashMap;

fn is_bar(k: &str) -> bool {
    k == "ScrollBar" || k == "ScrollIndicator"
}

fn walk(f: &File, e: ElemId, p: Option<ElemId>, parent_of: &mut HashMap<ElemId, Option<ElemId>>, all: &mut Vec<ElemId>) {
    parent_of.insert(e, p);
    all.push(e);
    for &ch in &f.elem(e).children {
        walk(f, ch, Some(e), parent_of, all);
    }
}

pub fn scroll_bar_elements(f: &mut File, ci: usize) {
    let Some(root) = f.components[ci].root else { return };
    let mut parent_of: HashMap<ElemId, Option<ElemId>> = HashMap::new();
    let mut all: Vec<ElemId> = Vec::new();
    walk(f, root, None, &mut parent_of, &mut all);
    let find = |f: &File, id: &str| all.iter().copied().find(|&e| f.elem(e).has_id(id));

    // parts, the writable `active`, and `size`
    for &b in &all {
        if !is_bar(&f.elem(b).kind) {
            continue;
        }
        let mut i = 0;
        while i < f.elem(b).props.len() {
            let a = &f.elem(b).props[i];
            if (a.name == "background" || a.name == "contentItem") && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::StructLit) {
                let mut a = f.elem_mut(b).props.remove(i);
                let mut v = a.value.take().expect("checked");
                let mut el = Element { loc: v.loc, kind: v.text.clone(), attached_as: "barpart".into(), bar_part: a.name.clone(), ..Element::default() };
                let vals = std::mem::take(&mut v.a);
                for (fi, fv) in vals.into_iter().enumerate() {
                    let fname = v.fields.get(fi).cloned().unwrap_or_default();
                    if fname == "id" && fv.kind == ExprKind::Ident {
                        el.id = fv.text.clone();
                        bump_id_generation();
                        bump_id_generation();
                        continue;
                    }
                    el.props.push(Assignment::new(fv.loc, &fname, Some(Box::new(fv))));
                }
                let id = f.add_element(el);
                f.elem_mut(b).children.push(id);
                continue;
            }
            if a.name == "active" {
                f.elem_mut(b).props[i].name = "dil_activeOverride".into();
            }
            if f.elem(b).props[i].name == "size" {
                f.elem_mut(b).props.remove(i);
                continue;
            }
            i += 1;
        }
        for ch in f.elem(b).children.clone() {
            let c = f.elem_mut(ch);
            if c.slot_name == "background" || c.slot_name == "contentItem" {
                c.bar_part = std::mem::take(&mut c.slot_name);
                c.attached_as = "barpart".into();
            }
        }
    }

    // `ScrollBar.vertical: bar`
    for &fl in &all {
        let mut i = 0;
        while i < f.elem(fl).props.len() {
            let a = &f.elem(fl).props[i];
            let v = a.name == "ScrollBar.vertical" || a.name == "ScrollIndicator.vertical";
            let h = a.name == "ScrollBar.horizontal" || a.name == "ScrollIndicator.horizontal";
            let b = if v || h { a.value.as_ref().filter(|x| x.kind == ExprKind::Ident).and_then(|x| find(f, &x.text)) } else { None };
            let Some(b) = b.filter(|&b| is_bar(&f.elem(b).kind)) else {
                i += 1;
                continue;
            };
            f.elem_mut(fl).props.remove(i);
            if parent_of.get(&b).copied().flatten() == Some(fl) {
                // inside what it scrolls: the attached bar, along the edge
                let be = f.elem_mut(b);
                be.attached_as = format!("{}{}", be.kind, if v { ".vertical" } else { ".horizontal" });
                be.props.retain(|p| !(p.name.starts_with("anchors.") || p.name == "orientation"));
                if !be.props.iter().any(|p| p.name == "padding") {
                    let mut x = Expr::new(ExprKind::Number, be.loc);
                    x.num = 0.0;
                    x.is_int = true;
                    let loc = be.loc;
                    be.props.push(Assignment::new(loc, "padding", Some(Box::new(x))));
                }
            } else {
                let be = f.elem_mut(b);
                be.bar_flick = Some(fl);
                be.bar_vertical = v;
            }
        }
    }

    // an attached bar moved out: `parent: flick.parent`, or `parent: <id>`
    for &fl in &all {
        let mut k = 0;
        while k < f.elem(fl).children.len() {
            let b = f.elem(fl).children[k];
            let be = f.elem(b);
            if !is_bar(&be.kind) || be.attached_as.is_empty() {
                k += 1;
                continue;
            }
            // the last `parent:` written
            let Some(pi) = be.props.iter().rposition(|a| a.name == "parent") else {
                k += 1;
                continue;
            };
            let Some(pv) = be.props[pi].value.as_ref() else {
                k += 1;
                continue;
            };
            let to = if pv.kind == ExprKind::Member && pv.text == "parent" && pv.a.len() == 1 && pv.a[0].kind == ExprKind::Ident {
                find(f, &pv.a[0].text).and_then(|of| parent_of.get(&of).copied().flatten())
            } else if pv.kind == ExprKind::Ident {
                find(f, &pv.text)
            } else {
                None
            };
            let Some(to) = to else {
                k += 1;
                continue;
            };
            let be = f.elem_mut(b);
            be.bar_flick = Some(fl);
            be.bar_vertical = be.attached_as.contains(".vertical");
            be.attached_as.clear();
            be.props.remove(pi);
            f.elem_mut(fl).children.remove(k);
            f.elem_mut(to).children.push(b);
            parent_of.insert(b, Some(to));
        }
    }
}
