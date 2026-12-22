//! What a handler watches (dil_sema.cpp "Handlers" section, 24425..): handler_subject,
//! the built-in watches (`onColorChanged` on a Rectangle), and a root's Connections inside
//! a repeated block (root_connections_in_blocks).

use super::element_tables::{find_spec, flick_kind, is_native_object, runtime_class};
use super::elements::{kind_of, written_kind};
use super::lower::bump_id_generation;
use super::run::Sema;
use super::*;
use crate::ast::{CompId, ElemId, Element, Expr, ExprKind, File, Handler, PropDecl};
use crate::diag::Loc;

/// `onTapsChanged` names the property `taps`; `onMoved` names the signal `moved`. Both are
/// spelled: `on`, then the name capitalised. "" when it is not one.
pub fn handler_subject(on: &str, suffix: &str) -> String {
    let tail = suffix.len();
    if on.len() < 3 + tail || !on.starts_with("on") {
        return String::new();
    }
    if tail > 0 && !on.ends_with(suffix) {
        return String::new();
    }
    let mut name = on[2..on.len() - tail].to_string();
    if !name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
        return String::new();
    }
    name[..1].make_ascii_lowercase();
    name
}

/// Whether a built-in element has a property of this name to watch: one of its own, or
/// the geometry every item has.
pub fn watchable_name(el: &Element, name: &str) -> bool {
    matches!(name, "x" | "y" | "width" | "height" | "implicitWidth" | "implicitHeight" | "visible" | "enabled") || find_spec(&el.kind, name).is_some()
}

/// What the runtime already reports by itself, and keeps its own poll.
pub fn element_watchable(f: &File, el: &Element, name: &str) -> bool {
    if el.instance_of.is_some() || el.conn_target.is_some() || el.pseudo {
        return false;
    }
    let k = kind_of(f, el);
    if flick_kind(k) && (name == "contentX" || name == "contentY") {
        return true;
    }
    if k == "ScrollView" && name == "offset" {
        return true;
    }
    find_spec(k, name).is_some_and(|s| matches!(s.sink, Sink::Poll | Sink::Focus | Sink::Accessor))
}

/// Whether an element is an item that focus can be on.
pub fn can_take_focus(f: &File, e: &Element) -> bool {
    let k = kind_of(f, e);
    !e.pseudo && !e.is_handler && e.attached_as.is_empty() && !e.repeat && !matches!(k, "Timer" | "Shortcut" | "Request" | "Query") && !is_native_object(k)
}

/// A hidden readonly property `name` bound to `<base>.<member>`.
fn watch_prop(loc: Loc, name: String, base: &str, member: &str) -> PropDecl {
    let mut read = Expr::new(ExprKind::Member, loc);
    read.text = member.into();
    let mut b = Expr::new(ExprKind::Ident, loc);
    b.text = base.into();
    read.a.push(b);
    PropDecl { loc, name, readonly: true, hidden: true, init: Some(Box::new(read)), ..PropDecl::new() }
}

impl Sema<'_> {
    /// `Connections { target: root }` inside a repeated block (dilc review 2026-10-19 I7):
    /// its handlers go on the copy's element. Outside any block, a change of a built-in
    /// property of the root is the root's own handler.
    pub fn root_connections_in_blocks(&mut self, f: &mut File, ci: usize) {
        let Some(root) = f.components[ci].root else { return };
        let rid = f.elem(root).id.clone();
        let mut made = 0;
        self.root_conn_walk(f, ci, root, root, None, &rid, &mut made);
    }

    /// A built-in property of the root element (`width`), which Connections hears as
    /// it hears a declared one (dilc review 2026-10-21).
    fn root_builtin(f: &File, root: ElemId, n: &str) -> bool {
        let r = f.elem(root);
        !n.is_empty() && r.instance_of.is_none() && runtime_class(kind_of(f, r)).is_some() && find_spec(kind_of(f, r), n).is_some()
    }

    #[allow(clippy::too_many_arguments)]
    fn root_conn_walk(&mut self, f: &mut File, ci: usize, root: ElemId, e: ElemId, blk_root: Option<ElemId>, rid: &str, made: &mut i32) {
        let el = f.elem(e);
        if el.kind == "Component" {
            return;
        }
        let targets_root = el.kind == "Connections"
            && !rid.is_empty()
            && el.props.iter().rfind(|a| a.name == "target").and_then(|a| a.value.as_ref()).is_some_and(|v| v.kind == ExprKind::Ident && v.text == rid);
        let cid = CompId(ci as u32);
        // outside any block, a change of a built-in property of the root: the root's own
        if blk_root.is_none() && e != root && targets_root {
            let mut keep = Vec::new();
            for mut h in std::mem::take(&mut f.elem_mut(e).handlers) {
                let chg = handler_subject(&h.name, "Changed");
                if self.prop_slot_of(cid, &f.components[ci], &chg).is_none() && Self::root_builtin(f, root, &chg) {
                    h.from_derived = true; // beside one written on the root itself
                    f.elem_mut(root).handlers.push(h);
                    continue;
                }
                keep.push(h);
            }
            f.elem_mut(e).handlers = keep;
        }
        if let Some(blk) = blk_root
            && targets_root
        {
            let mut keep: Vec<Handler> = Vec::new();
            for mut h in std::mem::take(&mut f.elem_mut(e).handlers) {
                let sig = handler_subject(&h.name, "");
                let chg = handler_subject(&h.name, "Changed");
                if !sig.is_empty() && f.components[ci].callbacks.iter().any(|k| k.name == sig) {
                    h.watch_prop = "@own".into();
                    f.elem_mut(blk).handlers.push(h);
                    continue;
                }
                if !chg.is_empty() && (self.prop_slot_of(cid, &f.components[ci], &chg).is_some() || Self::root_builtin(f, root, &chg)) {
                    let p = watch_prop(h.loc, format!("dilRootWatch{made}_"), rid, &chg);
                    *made += 1;
                    h.watch_prop = p.name.clone();
                    let b = f.elem_mut(blk);
                    b.block_props.push(p);
                    b.handlers.push(h);
                    continue;
                }
                keep.push(h);
            }
            f.elem_mut(e).handlers = keep;
        }
        let repeat = f.elem(e).repeat;
        for ch in f.elem(e).children.clone() {
            self.root_conn_walk(f, ci, root, ch, if repeat { Some(ch) } else { blk_root }, rid, made);
        }
    }

    /// `onColorChanged` on a Rectangle, `onWidthChanged` on any element: a property of a
    /// built-in element the runtime does not report by itself becomes a hidden readonly
    /// property of the component bound to `<element>.<property>`, with the handler hung on
    /// it. Run twice: in the pre-pass, and again once slot_values() has made the elements
    /// written as slot values; numbering goes on, and a handler taken is left alone.
    pub fn builtin_watches(&mut self, f: &mut File, ci: usize) {
        let mut made = f.components[ci].props.iter().filter(|p| p.hidden && p.name.starts_with("dilWatch")).count() as i32;
        fn count(f: &File, e: ElemId, made: &mut i32) {
            *made += f.elem(e).block_props.iter().filter(|p| p.hidden && p.name.starts_with("dilWatch")).count() as i32;
            for &ch in &f.elem(e).children {
                count(f, ch, made);
            }
        }
        let Some(root) = f.components[ci].root else { return };
        count(f, root, &mut made);
        self.watch_walk(f, ci, root, root, false, None, &mut made);
    }

    #[allow(clippy::too_many_arguments)]
    fn watch_walk(&mut self, f: &mut File, ci: usize, root: ElemId, e: ElemId, in_block: bool, blk_root: Option<ElemId>, made: &mut i32) {
        let builtin = runtime_class(&f.elem(e).kind).is_some();
        let cid = CompId(ci as u32);
        let mut handlers = std::mem::take(&mut f.elem_mut(e).handlers);
        for h in &mut handlers {
            if !h.watch_prop.is_empty() {
                continue;
            }
            // Drag.onActiveChanged watches `Drag.active`
            let name = if h.name == "Drag.onActiveChanged" { "Drag.active".to_string() } else { handler_subject(&h.name, "Changed") };
            let el = f.elem(e);
            if name.is_empty() || !builtin || !watchable_name(el, &name) || element_watchable(f, el, &name) {
                continue;
            }
            // on a root, a property the component declares is the one meant
            if e == root && self.prop_slot_of(cid, &f.components[ci], &name).is_some() {
                continue;
            }
            // only an item is dragged (S3-12)
            if name == "Drag.active" && !el.repeat && !can_take_focus(f, el) {
                self.d.error(
                    h.loc,
                    format!(
                        "a {} is not an item, so nothing drags it; Drag.onActiveChanged belongs on the item a DragHandler or a MouseArea's drag moves",
                        written_kind(el)
                    ),
                );
                h.watch_prop = "-".into();
                continue;
            }
            if el.repeat || (in_block && blk_root.is_none()) {
                self.d.error(
                    h.loc,
                    format!(
                        "'{}' on a built-in element inside a repeated block, a delegate or a Component is not supported; give that block's own element a property bound to '{name}' and watch it there",
                        h.name
                    ),
                );
                h.watch_prop = "-".into();
                continue;
            }
            if f.elem(e).id.is_empty() {
                let em = f.elem_mut(e);
                em.id = format!("dilWatched{made}_");
                bump_id_generation();
                em.made_id = true;
            }
            let eid = f.elem(e).id.clone();
            let p = watch_prop(h.loc, format!("dilWatch{made}_"), &eid, &name);
            *made += 1;
            h.watch_prop = p.name.clone();
            // in a copy, the hidden property is the copy's own (dilc review 2026-10-19)
            match blk_root {
                Some(b) => f.elem_mut(b).block_props.push(p),
                None => f.components[ci].props.push(p),
            }
        }
        f.elem_mut(e).handlers = handlers;
        // a template is compiled where it is used, as a copy in a block, walked there
        if f.elem(e).kind == "Component" {
            return;
        }
        let repeat = f.elem(e).repeat;
        for ch in f.elem(e).children.clone() {
            let blk = if repeat { Some(ch) } else { blk_root };
            self.watch_walk(f, ci, root, ch, in_block || repeat, blk, made);
        }
    }
}
