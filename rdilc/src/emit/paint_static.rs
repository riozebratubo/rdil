//! Static subtrees (dil_emit.cpp's mark_paint_caches).
//!
//! An element is static when nothing can change what it draws once it is built, except
//! where layout puts it: every property it has is a literal, or a length that follows only
//! the display scale, and nothing -- a handler, a state, an animation, a Binding, an alias,
//! native code naming it -- writes it afterwards. The kinds are the ones whose painting is
//! a function of their fields alone; a picture decodes on its own time, an editor has a
//! caret, a view scrolls and an instance is another component's business. The top of every
//! subtree that is static all the way down, and big enough to be worth it, starts with a
//! paint cache.

use crate::ast::{ElemId, Element, File};
use crate::sema::info::{Info, Slot};
use std::collections::{HashMap, HashSet};

fn paint_static_kind(e: &Element) -> bool {
    const KINDS: &[&str] = &["Item", "Rectangle", "Text", "Row", "Column", "Flow", "Grid", "ColumnLayout", "RowLayout", "VerticalLayout", "HorizontalLayout", "GridLayout"];
    if KINDS.contains(&e.kind.as_str()) {
        return e.attached_as.is_empty();
    }
    if e.kind == "Gradient" {
        return e.attached_as == "gradient";
    }
    e.kind == "GradientStop"
}

/// What only says where an element goes and how big it is -- or whether it is drawn, how
/// transparent, turned or scaled -- all of which the runtime keys a recording on, so a
/// binding to one of them moves the subtree without making it any less static.
fn placement_prop(n: &str) -> bool {
    const PLACE: &[&str] = &["x", "y", "z", "width", "height", "implicitWidth", "implicitHeight", "visible", "opacity", "rotation", "scale"];
    PLACE.contains(&n) || n.starts_with("anchors.") || n.starts_with("Layout.") || n.starts_with("LayoutMirroring")
}

/// Whether `id` appears in `text` as a whole identifier.
fn names_id(text: &str, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(at) = text[from..].find(id).map(|i| i + from) {
        let before = at > 0 && ident(b[at - 1]);
        let after = at + id.len() < b.len() && ident(b[at + id.len()]);
        if !before && !after {
            return true;
        }
        from = at + 1;
    }
    false
}

fn assign_name<'a>(f: &'a File, s: &Slot) -> Option<&'a str> {
    let (e, i) = s.assign?;
    Some(f.elem(e).props[i as usize].name.as_str())
}

/// The elements of `info` that start with a paint cache.
pub fn mark_paint_caches(f: &File, info: &Info) -> HashSet<ElemId> {
    let mut out = HashSet::new();
    let Some(comp) = info.comp.map(|c| &f.components[c.idx()]) else { return out };
    let Some(root) = comp.root else { return out };

    // written, animated or reached after construction; and placed by a binding that changes
    let mut moved: HashSet<ElemId> = HashSet::new();
    let mut moving: HashSet<ElemId> = HashSet::new();
    for s in &info.slots {
        let Some(el) = s.elem else { continue };
        let mut scale_only = s.assign.is_some() && !s.source && !s.breakable && s.geo_reads.is_empty() && s.geo_deps.is_empty() && !s.is_scroll && !s.is_enabled && !s.is_poll && !s.is_bind && !s.is_count && !s.is_index && !s.is_motion && !s.is_row && !s.is_block_prop && !s.is_model_rev && !s.is_created && s.sf_what == 0 && s.state_ov < 0 && s.anchor_ov < 0 && s.parent_ov < 0 && !s.is_language && !s.is_platform && !s.is_global && !s.is_keyed;
        for &d in &s.deps {
            if d < 0 || d as usize >= info.slots.len() || !info.slots[d as usize].is_scale {
                scale_only = false;
            }
        }
        let placing = assign_name(f, s).is_some_and(placement_prop) && !s.is_scroll && !s.is_enabled && !s.is_poll && !s.is_bind && !s.is_motion && s.state_ov < 0 && s.anchor_ov < 0 && s.parent_ov < 0;
        if placing {
            if !scale_only {
                moving.insert(el);
            }
            continue;
        }
        if !scale_only {
            moved.insert(el);
        }
    }
    moved.extend(info.overrides.iter().filter_map(|o| o.elem));
    moved.extend(info.anchor_ovs.iter().filter_map(|o| o.elem));
    for o in &info.parent_ovs {
        moved.extend(o.elem);
        moved.extend(o.parents.iter().map(|p| p.1));
    }
    moved.extend(info.trans.iter().filter_map(|t| t.elem));
    moved.extend(info.anims.iter().filter_map(|a| a.elem));
    moved.extend(comp.props.iter().filter_map(|p| p.alias_elem));

    let mut natives: Vec<&str> = comp.funcs.iter().filter(|fun| fun.is_native).map(|fun| fun.native.as_str()).collect();
    for &id in &info.elements {
        let e = f.elem(id);
        natives.extend(e.handlers.iter().filter(|h| h.is_native).map(|h| h.native.as_str()));
        moved.extend(e.anim_props.iter().filter_map(|r| r.elem));
        moved.extend(e.anim_items.iter().copied());
        moved.extend(e.trans_targets.iter().copied());
        moved.extend(e.via);
        moved.extend(e.bind_elem);
    }
    for &id in &info.elements {
        let e = f.elem(id);
        if !e.id.is_empty() && natives.iter().any(|n| names_id(n, &e.id) || e.id_aliases.iter().any(|a| names_id(n, a))) {
            moved.insert(id);
        }
    }

    let self_static = |id: ElemId, e: &Element| {
        !moved.contains(&id)
            && !e.pseudo
            && e.instance_of.is_none()
            && !e.repeat
            && paint_static_kind(e)
            && !e.has_layer
            && !e.has_shader
            && !e.is_handler
            && !e.has_drag
            && !e.has_transform
            && !e.has_keys
            && !e.has_keynav
            && !e.overlay
            && e.on_prop.is_empty()
            && e.handlers.is_empty()
            && e.animates.is_empty()
            && !e.has_states
            && e.states.is_empty()
            && e.anchor_alts.is_empty()
            && e.alt_parents.is_empty()
            && e.alt_children.is_empty()
            && e.state_slots.is_empty()
            && e.inst_state_slots.is_empty()
            && e.runtime_override.is_empty()
            && !e.create_target
            && e.object_index < 0
            && !e.in_view
            && !e.detached
            && e.machine < 0
            && e.view_role == 0
            && e.motion_slot < 0
            && e.image_path.is_empty()
    };

    // static all the way down, and how much is under it
    struct Walk {
        whole: HashMap<ElemId, bool>,
        items: HashMap<ElemId, i32>,
        text: HashMap<ElemId, bool>,
    }
    fn walk(f: &File, id: ElemId, w: &mut Walk, self_static: &dyn Fn(ElemId, &Element) -> bool, moving: &HashSet<ElemId>) -> bool {
        let e = f.elem(id);
        let mut ok = self_static(id, e);
        let mut n = if e.kind == "Gradient" || e.kind == "GradientStop" { 0 } else { 1 };
        let mut txt = e.kind == "Text";
        for &ch in &e.children {
            // a child that moves on its own is recorded on its own
            ok = walk(f, ch, w, self_static, moving) && !moving.contains(&ch) && ok;
            n += w.items.get(&ch).copied().unwrap_or(0);
            txt = txt || w.text.get(&ch).copied().unwrap_or(false);
        }
        w.whole.insert(id, ok);
        w.items.insert(id, n);
        w.text.insert(id, txt);
        ok
    }
    let mut w = Walk { whole: HashMap::new(), items: HashMap::new(), text: HashMap::new() };
    walk(f, root, &mut w, &self_static, &moving);

    // the topmost static element on each path, when there is text under it or enough to
    // paint that copying beats tessellating
    for &id in &info.elements {
        let whole = |x: ElemId| w.whole.get(&x).copied().unwrap_or(false);
        let e = f.elem(id);
        if whole(id) && !e.parent.is_some_and(whole) && (w.text.get(&id).copied().unwrap_or(false) || w.items.get(&id).copied().unwrap_or(0) >= 3) {
            out.insert(id);
        }
    }
    out
}
