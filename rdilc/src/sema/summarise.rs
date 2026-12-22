//! What a parent needs in order to hold one of these without re-analysing it (dil_sema.cpp
//! 11919..12138): summarise() -- how many layout passes its own bindings need, which of its
//! properties can change its size, and whether it has anything to drive per frame; with
//! second_scroll_child().

use super::element_tables::is_pointer_handler;
use super::info::is_a11y_name_slot;
use super::members::comp_prop;
use super::run::Sema;
use super::Sink;
use crate::ast::*;

/// A repeated block stands for any number of children, so a ScrollView holding one is
/// holding as many as the count says. The child that makes it more than one, or None: what
/// the error points at (review 2026-11-08). What is written inside but is not laid out -- a
/// Connections or a Binding, a pointer handler, a scroll bar attached here -- is no child.
pub fn second_scroll_child(f: &File, e: ElemId) -> Option<ElemId> {
    let mut n = 0;
    for &ch in &f.elem(e).children {
        let c = f.elem(ch);
        if c.kind == "Connections" || c.kind == "Binding" || is_pointer_handler(&c.kind) || !c.attached_as.is_empty() || c.detached {
            continue;
        }
        n += if c.repeat { 2 } else { 1 };
        if n > 1 {
            return Some(ch);
        }
    }
    None
}

impl Sema<'_> {
    pub fn second_scroll_child(&self, f: &File, e: ElemId) -> Option<ElemId> {
        second_scroll_child(f, e)
    }

    pub fn summarise(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        // Which of the component's own properties each property's binding transitively reads
        // -- through other properties, element bindings, and the instance edges of anything
        // held inside -- so that a parent instantiating this can walk a cycle across the
        // boundary (instance_cycles(); dilc review pass 2, 2026-10-18). Kept as each
        // property's DIRECT reads -- the walk stops at the next property, whose own entry goes
        // on from there -- and closed over on demand, for a property a holder polls
        // (reach_of()) (dilc review 2026-11-01: 16000 chained properties, 7 s).
        let mut reach = std::collections::BTreeMap::new();
        self.reach_memo.clear();
        let nslots = self.info().slots.len();
        let mut seen = vec![0i32; nslots]; // == stamp: seen by this property's walk
        let mut stamp = 0;
        for pi in 0..f.components[ci].props.len() {
            let pslot = f.components[ci].props[pi].slot;
            if pslot < 0 || pslot as usize >= nslots || !self.info().slots[pslot as usize].derived {
                continue;
            }
            stamp += 1;
            let mut stack = vec![pslot];
            seen[pslot as usize] = stamp;
            let mut out = Vec::new();
            while let Some(cur) = stack.pop() {
                let s = &self.info().slots[cur as usize];
                if cur != pslot
                    && s.is_prop
                    && let Some(p) = s.prop
                {
                    out.push(p);
                    if s.derived {
                        continue; // a direct read: its own entry goes on from there
                    }
                }
                let mut next = s.deps.clone();
                let s = s.clone();
                self.instance_edges(f, &s, &mut next);
                for d in next {
                    if seen[d as usize] != stamp {
                        seen[d as usize] = stamp;
                        stack.push(d);
                    }
                }
            }
            if !out.is_empty() {
                reach.insert(comp_prop(c, pi), out);
            }
        }
        self.inst_reads.insert(c, reach);

        let info = self.info();
        let elements = info.elements.clone();
        let comp_of = |e: ElemId| f.elem(e).instance_of.map(|ic| &f.components[ic.idx()]);
        let passes = info.passes;
        let mut has_later = !info.later.is_empty();
        let mut has_anim = !info.anims.is_empty();
        for &e in &elements {
            if comp_of(e).is_some_and(|ic| ic.has_anim) || f.elem(e).attached_as == "animation" {
                has_anim = true;
            }
        }
        // A component holding one that queues Dil.callLater() work runs that component's
        // queue, so it has later work too -- else a page holding such a component would never
        // pass the call down (only a component's own calls counted, one level deep).
        for &e in &elements {
            if comp_of(e).is_some_and(|ic| ic.has_later) {
                has_later = true;
            }
        }
        // And one that creates pieces while running runs theirs, whatever component they are
        // of (review 2026-11-15).
        for &e in &elements {
            if f.elem(e).create_target {
                has_later = true;
            }
        }
        // Whether an on<Property>Changed can be waiting in it or below it (dil_watch_due_(),
        // asked of everything a screen holds at the end of each frame): it has one, it holds
        // something that has, or it creates pieces while running, which may be of any
        // component.
        let mut has_watch = false;
        for &e in &elements {
            if f.elem(e).create_target || comp_of(e).is_some_and(|ic| ic.has_watch) {
                has_watch = true;
            }
            if f.elem(e).handlers.iter().any(|h| h.kind == HandlerKind::Changed || h.kind == HandlerKind::GlobalChanged) {
                has_watch = true;
            }
        }
        // Its sync polls nothing that can move while it is hidden but what the globals' epoch
        // and the scale say (CompSig::quiet_sync).
        let mut quiet_sync = info.repeats.is_empty();
        for p in &f.components[ci].props {
            if !p.bind_native.is_empty() || matches!(p.ty.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) {
                quiet_sync = false;
            }
        }
        if info.slots.iter().any(|s| s.is_keyed || s.is_created) {
            quiet_sync = false;
        }
        for &e in &elements {
            let el = f.elem(e);
            if (el.kind == "ListModel" && el.row_struct.is_some()) || matches!(el.kind.as_str(), "SortFilterModel" | "DelegateModel" | "TreeRows") {
                quiet_sync = false;
            }
            if comp_of(e).is_some_and(|ic| !ic.quiet_sync) {
                quiet_sync = false;
            }
            if el.handlers.iter().any(|h| h.kind == HandlerKind::Activated || h.kind == HandlerKind::Suspended) {
                quiet_sync = false;
            }
        }
        // Names something a screen reader reads, itself or through what it holds.
        let mut names_below = info.slots.iter().any(|s| is_a11y_name_slot(f, s));
        if elements.iter().any(|&e| comp_of(e).is_some_and(|ic| ic.names_below)) {
            names_below = true;
        }
        // Something to unlink while a holder has it parked (dilc review 2026-10-19, fix rep):
        // a global's signal heard anywhere in it, or an instance it holds that has.
        let mut has_park = false;
        for &e in &elements {
            if comp_of(e).is_some_and(|ic| ic.has_park) {
                has_park = true;
            }
            if f.elem(e).handlers.iter().any(|h| h.kind == HandlerKind::Signal && h.signal_global.is_some()) {
                has_park = true;
            }
        }
        let root = f.components[ci].root;
        let mut root_given: Vec<String> = Vec::new();
        for s in &info.slots {
            let Some((ae, ai)) = s.assign else { continue };
            if s.source || s.is_prop || s.elem.is_none() || s.elem != root || s.state_ov >= 0 {
                continue;
            }
            let a = &f.elem(ae).props[ai as usize];
            let Some(spec) = a.spec.filter(|_| a.inst_prop.is_none()) else { continue };
            if spec.sink != Sink::Size && spec.sink != Sink::Field {
                continue;
            }
            // No cap: the emitter keeps the bits in as many 32-bit words as they need (dilc
            // review 2026-11-04h).
            if !root_given.iter().any(|n| n == spec.name) {
                root_given.push(spec.name.into());
            }
        }
        let mut has_scroll = false;
        for s in &info.slots {
            let model_rev = s.is_model_rev && (s.prop.is_some() || s.elem.is_some_and(|e| matches!(f.elem(e).kind.as_str(), "SortFilterModel" | "DelegateModel" | "TreeRows")));
            has_scroll = has_scroll || s.is_scroll || s.is_enabled || s.is_shown || s.is_poll || model_rev;
        }
        // ...or something it holds does: a holder's own dil_poll_scroll_() is what reaches an
        // instance's.
        if elements.iter().any(|&e| comp_of(e).is_some_and(|ic| ic.has_scroll)) {
            has_scroll = true;
        }

        // Which bound properties an instance may give a value to, and which properties the
        // component changes itself.
        let mut changes = Vec::new();
        for pi in 0..f.components[ci].props.len() {
            let pr = comp_prop(c, pi);
            let p = &f.components[ci].props[pi];
            let ov = info.overrides.iter().any(|o| o.prop == Some(pr));
            let an = info.anims.iter().any(|a| a.prop == Some(pr));
            let inner = p.derived || p.is_state || self.assigned.iter().any(|w| w.1 == pr) || ov || an;
            let givable = p.derived && !p.readonly && !p.is_state && !p.is_alias && !p.is_default && p.bind_native.is_empty() && !p.as_model && !ov && !an;
            changes.push((inner, givable));
        }

        let mut geometry_props = Vec::new();
        if !info.masks.is_empty() {
            for p in &f.components[ci].props {
                if p.slot < 0 || p.slot as usize >= info.masks.len() {
                    continue;
                }
                let m = &info.masks[p.slot as usize];
                if m.iter().zip(&info.layout_mask).any(|(a, b)| a & b != 0) {
                    geometry_props.push(p.name.clone());
                }
            }
        }
        let masks_empty = info.masks.is_empty();

        let comp = &mut f.components[ci];
        comp.passes = passes;
        comp.has_later = has_later;
        comp.has_anim = has_anim;
        comp.has_watch = has_watch;
        comp.quiet_sync = quiet_sync;
        comp.names_below = names_below;
        comp.has_park = has_park;
        comp.root_given = root_given;
        comp.has_scroll = has_scroll;
        for (p, (inner, givable)) in comp.props.iter_mut().zip(changes) {
            p.inner_changes = inner;
            p.givable = givable;
        }
        if !masks_empty {
            comp.geometry_props.extend(geometry_props);
        }
    }
}
