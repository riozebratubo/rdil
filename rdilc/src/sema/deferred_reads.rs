//! Deferred reads (dil_sema.cpp 38719..39070): polled_slots(), resolve_reads(),
//! content_inputs(), repeat_counts(), subtree_geometry().
//!
//! A read of another element's declared property, or of its content size, names bindings
//! that may not have had a slot when the read was checked. Now every binding has one.

use super::assignment::instance_prop_at;
use super::element_tables::find_spec;
use super::elements::{find_assignment, is_size_input, kind_of};
use super::info::Slot;
use super::members::comp_prop;
use super::read_element::{kids, needs_group};
use super::run::Sema;
use super::{PropSpec, Sink, SpecRef};
use crate::ast::*;
use std::collections::HashMap;

const fn watch(name: &'static str, ty: TypeKind, field: &'static str) -> PropSpec {
    PropSpec { name, ty, length: false, geometry: false, sink: Sink::Poll, field, elem: TypeKind::Unknown, enum_type: None, native: None }
}

// Where the content is is not one of the element's properties to look up: it is read off
// the runtime object, each frame.
static WATCH_CONTENT_X: PropSpec = watch("contentX", TypeKind::Real, "content_x()");
static WATCH_CONTENT_Y: PropSpec = watch("contentY", TypeKind::Real, "content_y()");
static WATCH_OFFSET: PropSpec = watch("offset", TypeKind::Real, "offset()");
// `visible` and `enabled` as read back: inherited, so a tab whose page is not shown is
// not visible (effective_visible()). First polled as false, so an item shown from the first
// frame hears it become visible, as intended.
static WATCH_VISIBLE: PropSpec = watch("visible", TypeKind::Bool, "effective_visible()");
static WATCH_ENABLED: PropSpec = watch("enabled", TypeKind::Bool, "effective_enabled()");

/// A spec by identity, as dilc keys its maps by the pointer.
fn spec_key(s: SpecRef) -> usize {
    s as *const PropSpec as usize
}

/// A repeated block under `el` -- `if` or `for` -- is as much content as its count says.
/// kids() hands back the copies' elements, never the block, so its count is read off the
/// child list itself (2026-10-21).
fn repeat_counts(f: &File, el: ElemId, out: &mut Vec<i32>) {
    for &ch in &f.elem(el).children {
        let c = f.elem(ch);
        if c.repeat && !c.detached && c.attached_as.is_empty() && c.repeat_count_slot >= 0 {
            out.push(c.repeat_count_slot);
        }
    }
}

fn subtree_geometry(f: &File, el: ElemId, out: &mut Vec<i32>) {
    repeat_counts(f, el, out);
    let x = f.elem(el);
    out.extend(x.props.iter().filter(|a| a.slot >= 0 && a.geometry).map(|a| a.slot));
    out.extend(x.state_slots.iter().filter(|st| st.0.geometry).map(|st| st.1));
    for ch in kids(f, el) {
        subtree_geometry(f, ch, out);
    }
}

/// Everything that can change what `el` measures to with no constraints: its own content
/// properties and every geometry binding beneath it. Its own width and height do not count.
pub fn content_inputs(f: &File, el: ElemId, out: &mut Vec<i32>) {
    let x = f.elem(el);
    out.extend(x.props.iter().filter(|a| a.slot >= 0 && a.geometry && !is_size_input(&a.name)).map(|a| a.slot));
    out.extend(x.state_slots.iter().filter(|st| st.0.geometry && !is_size_input(st.0.name)).map(|st| st.1));
    // What is written inside an instance whose children go into a holder that fills it lies
    // over it and does not size it.
    if let Some(ic) = x.instance_of
        && let Some(dc) = f.components[ic.idx()].default_container
        && find_assignment(f.elem(dc), "anchors.fill").is_some()
    {
        return;
    }
    repeat_counts(f, el, out);
    for ch in kids(f, el) {
        subtree_geometry(f, ch, out);
    }
}

impl Sema<'_> {
    /// One polled slot for each element property that is read but never written by a
    /// binding -- an effective `enabled`, and everything a pointer handler reports -- and the
    /// readers made to depend on it. Made here, after every binding has been checked.
    pub fn polled_slots(&mut self, f: &mut File) {
        let mut enabled_for: HashMap<ElemId, i32> = HashMap::new();
        let mut shown_for: HashMap<ElemId, i32> = HashMap::new();
        let mut poll_for: HashMap<(ElemId, usize), i32> = HashMap::new();
        let mut inst_poll_for: HashMap<(ElemId, PropRef), i32> = HashMap::new();
        let mut through_for: HashMap<String, i32> = HashMap::new();
        let root = self.info().comp.and_then(|c| f.components[c.idx()].root);
        let push = |s: &mut Sema, mut slot: Slot| -> i32 {
            let info = s.info_mut();
            slot.index = info.slots.len() as i32;
            info.slots.push(slot);
            info.slots.len() as i32 - 1
        };

        let n = self.info().slots.len();
        for i in 0..n {
            for el in self.info().slots[i].enabled_reads.clone() {
                let at = match enabled_for.get(&el) {
                    Some(&at) => at,
                    None => {
                        let at = push(self, Slot { is_enabled: true, elem: Some(el), ..Slot::new() });
                        enabled_for.insert(el, at);
                        at
                    }
                };
                self.info_mut().slots[i].deps.push(at);
            }
            for el in self.info().slots[i].shown_reads.clone() {
                let at = match shown_for.get(&el) {
                    Some(&at) => at,
                    None => {
                        let at = push(self, Slot { is_shown: true, elem: Some(el), ..Slot::new() });
                        shown_for.insert(el, at);
                        at
                    }
                };
                self.info_mut().slots[i].deps.push(at);
            }
            // An instance's property it may change itself, or one that no binding here gives
            // it -- which a handler here may then set. An alias is always one it may change
            // itself: a window onto an element inside the instance.
            for (el, pname) in self.info().slots[i].prop_reads.clone() {
                let Some(ic) = f.elem(el).instance_of else { continue };
                let Some(pi) = instance_prop_at(f, el, &pname) else { continue };
                let ip = &f.components[ic.idx()].props[pi];
                if ip.is_default {
                    continue;
                }
                let pr = comp_prop(ic, pi);
                let a = find_assignment(f.elem(el), &pname);
                let holder_writes = f.elem(el).inst_written.contains(&pr);
                if !ip.inner_changes && !ip.is_alias && !holder_writes && a.is_some_and(|a| a.slot >= 0) {
                    continue;
                }
                let at = match inst_poll_for.get(&(el, pr)) {
                    Some(&at) => at,
                    None => {
                        let at = push(self, Slot { is_poll: true, poll_prop: Some(pr), elem: Some(el), ..Slot::new() });
                        inst_poll_for.insert((el, pr), at);
                        at
                    }
                };
                self.info_mut().slots[i].deps.push(at);
            }
            for r in self.info().slots[i].through_reads.clone() {
                // A Window is polled by its revision: one poll for all it has.
                let key = format!("{}.{}{}", r.key, if r.window { 'W' } else { r.what as char }, r.getter);
                let at = match through_for.get(&key) {
                    Some(&at) => at,
                    None => {
                        let s = Slot {
                            is_poll: true,
                            through_base: r.base.clone(),
                            through_what: r.what,
                            through_window: r.window,
                            through_getter: r.getter.clone(),
                            through_type: r.ty.clone(),
                            elem: root,
                            ..Slot::new()
                        };
                        let at = push(self, s);
                        through_for.insert(key, at);
                        at
                    }
                };
                self.info_mut().slots[i].deps.push(at);
            }
            for (el, spec) in self.info().slots[i].poll_reads.clone() {
                let at = match poll_for.get(&(el, spec_key(spec))) {
                    Some(&at) => at,
                    None => {
                        let at = push(self, Slot { is_poll: true, poll_spec: Some(spec), elem: Some(el), ..Slot::new() });
                        poll_for.insert((el, spec_key(spec)), at);
                        at
                    }
                };
                self.info_mut().slots[i].deps.push(at);
            }
        }

        // `on<Prop>Changed` written on an instance. Nothing needs to read the property for
        // the handler to run, so the poll is made here, and the handlers hang off it in the
        // order they were written.
        let elements = self.info().elements.clone();
        for &e in &elements {
            if f.elem(e).instance_of.is_none() {
                continue;
            }
            for k in 0..f.elem(e).handlers.len() {
                let h = &f.elem(e).handlers[k];
                let Some(ip) = h.inst_prop.filter(|_| h.kind == HandlerKind::InstChanged) else { continue };
                let hi = h.index;
                let at = match inst_poll_for.get(&(e, ip)) {
                    Some(&at) => at,
                    None => {
                        let at = push(self, Slot { is_poll: true, poll_prop: Some(ip), elem: Some(e), ..Slot::new() });
                        inst_poll_for.insert((e, ip), at);
                        at
                    }
                };
                self.info_mut().slots[at as usize].changed_handlers.push(hi);
            }
        }

        // The same for a built-in element's own, each off a poll of its own.
        for &e in &elements {
            for k in 0..f.elem(e).handlers.len() {
                let h = &f.elem(e).handlers[k];
                if h.kind != HandlerKind::ElemChanged {
                    continue;
                }
                let hi = h.index;
                let spec: Option<SpecRef> = match h.watched.as_str() {
                    "contentX" => Some(&WATCH_CONTENT_X),
                    "contentY" => Some(&WATCH_CONTENT_Y),
                    "offset" => Some(&WATCH_OFFSET),
                    "visible" => Some(&WATCH_VISIBLE),
                    "enabled" => Some(&WATCH_ENABLED),
                    w => find_spec(kind_of(f, f.elem(e)), w),
                };
                let Some(spec) = spec else { continue };
                let key = (e, spec_key(spec));
                let at = match poll_for.get(&key) {
                    Some(&at) => at,
                    None => {
                        if !spec.name.is_empty() {
                            needs_group(f, e, spec.name); // what is watched is read
                        }
                        let at = push(self, Slot { is_poll: true, poll_spec: Some(spec), elem: Some(e), ..Slot::new() });
                        poll_for.insert(key, at);
                        at
                    }
                };
                self.info_mut().slots[at as usize].changed_handlers.push(hi);
            }
        }

        // `on<Prop>Changed` written on a Connections that points at a global: the same
        // global_slot every ordinary read of that property uses, so a binding reading it and a
        // handler watching it share one poll. One inside a block's copy is the copy's own
        // (dilc review 2026-10-22).
        for &e in &elements {
            if f.elem(e).owning_repeat.is_some() {
                continue;
            }
            for k in 0..f.elem(e).handlers.len() {
                let h = &f.elem(e).handlers[k];
                let Some(g) = h.watched_global.filter(|_| h.kind == HandlerKind::GlobalChanged) else { continue };
                let (gp, hi) = (h.watched_global_prop, h.index);
                let at = self.global_slot(g, gp);
                self.info_mut().slots[at as usize].changed_handlers.push(hi);
            }
        }
    }

    pub fn resolve_reads(&mut self, f: &mut File) {
        // The Binding slots, found once rather than per read (dilc review 2026-10-19).
        let binds: Vec<usize> = self.info().slots.iter().filter(|b| b.is_bind).map(|b| b.index as usize).collect();
        for si in 0..self.info().slots.len() {
            let s = &self.info().slots[si];
            let sidx = s.index;
            let mut deps: Vec<i32> = Vec::new();
            for (el, pname) in &s.prop_reads {
                let x = f.elem(*el);
                if let Some(a) = find_assignment(x, pname)
                    && a.slot >= 0
                {
                    deps.push(a.slot);
                }
                // An instance's property the states change.
                for is in &x.inst_state_slots {
                    if is.0 == *pname && is.1 != sidx {
                        deps.push(is.1);
                    }
                }
                // A state or a Binding can write the same property, and whatever reads it has
                // to hear about that too. Not a slot reading its own target.
                let Some(rs) = find_spec(kind_of(f, x), pname) else { continue };
                for st in &x.state_slots {
                    if st.0.field == rs.field && st.1 != sidx {
                        deps.push(st.1);
                    }
                }
                for &bi in &binds {
                    let b = &self.info().slots[bi];
                    let be = f.elem(b.elem.expect("a Binding's element"));
                    if b.index != sidx && be.bind_elem == Some(*el) && be.bind_spec.is_some_and(|bs| bs.field == rs.field) {
                        deps.push(b.index);
                    }
                }
            }
            for &el in &s.implicit_reads {
                content_inputs(f, el, &mut deps);
            }
            let s = &mut self.info_mut().slots[si];
            s.deps.extend(deps);

            // ...but one that reads the very property it gives does (review 2026-11-13c).
            if (s.is_prop || s.is_block_prop) && !s.is_bind && s.state_ov < 0 && s.deps.contains(&s.index) {
                s.self_read = true;
            }
            if let (Some((ae, ai)), Some(se)) = (s.assign, s.elem)
                && !s.is_bind
                && s.state_ov < 0
            {
                let an = f.elem(ae).props[ai as usize].name.clone();
                let mine = &f.elem(ae).props[ai as usize];
                for (el, pname) in &s.prop_reads {
                    if *el == se && find_assignment(f.elem(*el), pname).is_some_and(|a| std::ptr::eq(a, mine)) {
                        s.self_read = true;
                    }
                }
                let own = match an.as_str() {
                    "width" => b'w',
                    "height" => b'h',
                    "x" => b'x',
                    "y" => b'y',
                    _ => 0,
                };
                if own != 0 && s.geo_reads.iter().any(|g| g.elem == Some(se) && g.what == own && !g.of_parent) {
                    s.self_read = true;
                }
                // `visible: !visible` read what the item came out as, flipped it and was told
                // of the change: on and off, frame after frame.
                if an == "visible" && s.shown_reads.contains(&se) {
                    s.self_read = true;
                }
                if an == "enabled" && s.enabled_reads.contains(&se) {
                    s.self_read = true;
                }
                // What the user changes too, read as it stands: it grew every frame.
                if s.poll_reads.iter().any(|pr| pr.0 == se && an == pr.1.name) {
                    s.self_read = true;
                }
            }
            // A binding reading what it is part of -- `rightPadding: height` -- does not
            // depend on itself: nothing it gives changes what it read.
            let me = s.index;
            s.deps.retain(|&d| d != me);
        }
    }
}
