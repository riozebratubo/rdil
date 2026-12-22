//! Levels, passes and the dependency graph (dil_sema.cpp 39955..40488): build_graph(),
//! instance_edges(), reach_of(), instance_cycles(), measures_instance(), holds_later(),
//! levels(), report_cycle(), chain(), slot_loc(), written_local(), slot_name().

use super::assign::block_label;
use super::elements::{element_name, find_assignment};
use super::info::{Info, MeasureWatch, Slot, is_a11y_name_slot};
use super::members::prop_decl;
use super::read_element::{holds_instance, kids};
use super::run::Sema;
use super::transitions::ov_name;
use crate::ast::*;
use crate::diag::Loc;
use std::collections::{HashMap, HashSet};

/// One step of a depth-first walk: the slot, and which of its edges is next.
struct Frame {
    slot: i32,
    next: usize,
}

fn measures_instance(f: &File, s: &Slot) -> bool {
    s.implicit_reads.iter().any(|&el| holds_instance(f, el))
}

/// Whether what `el` measures to is decided by classes flushed after the one that holds it:
/// an instance, or the copies of a `for` or an `if`, anywhere beneath it.
pub fn holds_later(f: &File, el: ElemId) -> bool {
    let x = f.elem(el);
    if x.instance_of.is_some() {
        return true;
    }
    if x.children.iter().any(|&ch| {
        let c = f.elem(ch);
        c.repeat && !c.detached && c.attached_as.is_empty()
    }) {
        return true;
    }
    kids(f, el).into_iter().any(|ch| holds_later(f, ch))
}

pub fn slot_loc(f: &File, info: &Info, slot: i32) -> Loc {
    let s = &info.slots[slot as usize];
    if let Some(p) = s.prop {
        return prop_decl(f, p).loc;
    }
    if let Some((e, i)) = s.assign {
        return f.elem(e).props[i as usize].loc;
    }
    if let Some(e) = s.elem {
        return f.elem(e).loc;
    }
    f.components[info.comp.expect("a component").idx()].loc
}

/// A property written on a child element, by the name it was written under.
fn written_local(f: &File, p: &PropDecl) -> String {
    if let Some(se) = p.scope_elem
        && let Some((w, _)) = f.elem(se).local_props.iter().find(|lp| *lp.1 == p.name)
    {
        return w.clone();
    }
    p.name.clone()
}

pub fn slot_name(f: &File, info: &Info, slot: i32) -> String {
    let s = &info.slots[slot as usize];
    let el = || f.elem(s.elem.expect("a slot's element"));
    let en = || element_name(el());
    if s.is_scale {
        return "display scale".into();
    }
    if s.is_bounds {
        return "window bounds".into();
    }
    if s.is_scroll {
        return format!("{}.offset", en());
    }
    if s.is_enabled {
        return format!("{}.enabled", en());
    }
    if s.is_shown {
        return format!("{}.visible", en());
    }
    if s.is_poll {
        let what = match (s.poll_spec, s.poll_prop) {
            (Some(sp), _) => sp.name.to_string(),
            (None, Some(pp)) => prop_decl(f, pp).name.clone(),
            (None, None) => String::new(),
        };
        return format!("{}.{what}", en());
    }
    if s.is_bind {
        let b = el();
        return format!("Binding on {}.{}", element_name(f.elem(b.bind_elem.expect("a Binding's target"))), b.bind_spec.expect("a Binding's spec").name);
    }
    if s.is_count {
        return format!("the count of {}", block_label(f, s.elem.expect("a block")));
    }
    if s.is_index {
        let b = el();
        return if b.repeat_var.is_empty() || b.repeat_var_made { format!("the index of {}", block_label(f, s.elem.expect("a block"))) } else { b.repeat_var.clone() };
    }
    if s.is_row {
        return format!("the row of {}", block_label(f, s.elem.expect("a block")));
    }
    if s.is_block_prop {
        let of = el().owning_repeat.map_or_else(|| "a block".to_string(), |r| block_label(f, r));
        return format!("{} of each copy of {of}", written_local(f, prop_decl(f, s.prop.expect("a block's property"))));
    }
    if s.is_model_rev {
        return format!("the rows of {}", s.prop.map_or_else(en, |p| prop_decl(f, p).name.clone()));
    }
    if s.is_created {
        return format!("what was created into {}", en());
    }
    if s.sf_what != 0 {
        let what = match s.sf_what {
            b'm' => "the model of ",
            b'p' => "the sizes of ",
            b's' => "the order of ",
            b'g' => "the group shown by ",
            b'r' => "the groups of ",
            _ => "the filter of ",
        };
        return format!("{what}{}", en());
    }
    if s.is_state_set {
        return "the assigned state".into();
    }
    if s.state_ov >= 0 {
        return format!("the states' {}", ov_name(f, &info.overrides[s.state_ov as usize]));
    }
    if s.anchor_ov >= 0 {
        return format!("the states' anchors of {}", en());
    }
    if s.parent_ov >= 0 {
        return format!("the states' parent of {}", en());
    }
    if s.is_motion {
        return format!("the transitions of {}", en());
    }
    // A property written on a child element is stored under a made name (n_box_k): say it
    // as it was written, on its element.
    if let Some(p) = s.prop {
        let pd = prop_decl(f, p);
        if let Some(se) = pd.scope_elem
            && let Some((w, _)) = f.elem(se).local_props.iter().find(|lp| *lp.1 == pd.name)
        {
            return format!("{}.{w}", element_name(f.elem(se)));
        }
        return pd.name.clone();
    }
    if let Some((e, i)) = s.assign {
        return format!("{}.{}", en(), f.elem(e).props[i as usize].name);
    }
    "<slot>".into()
}

impl Sema<'_> {
    pub fn build_graph(&mut self, f: &mut File) {
        let mut info = self.current_info.take().expect("no component is being checked");
        self.build_graph_in(f, &mut info);
        self.current_info = Some(info);
    }

    fn build_graph_in(&mut self, f: &File, info: &mut Info) {
        let n = info.slots.len();
        info.words = n.div_ceil(64) as i32;

        // A Binding on the component's own property or alias writes it from its own slot:
        // whatever reads the property comes after that slot, so it reads the Binding's value
        // in the same pass.
        for &e in &info.elements {
            let x = f.elem(e);
            let Some(bp) = x.bind_prop.filter(|_| x.bind_slot >= 0) else { continue };
            let p = prop_decl(f, bp);
            let mut target = if p.is_alias { -1 } else { p.slot };
            if p.is_alias
                && let (Some(ae), Some(asp)) = (p.alias_elem, p.alias_spec)
                && let Some(a) = find_assignment(f.elem(ae), asp.name)
            {
                target = a.slot;
            }
            if target < 0 {
                continue;
            }
            for s in &mut info.slots {
                if s.index != x.bind_slot && s.index != target && s.deps.contains(&target) {
                    s.deps.push(x.bind_slot);
                }
            }
        }
        for s in &mut info.slots {
            s.deps.sort_unstable();
            s.deps.dedup();
            s.geo_deps.sort_unstable();
            s.geo_deps.dedup();
        }

        // A cycle of one (resolve_reads()).
        let mut own = false;
        for s in &info.slots {
            if !s.self_read {
                continue;
            }
            let nm = slot_name(f, info, s.index);
            let inst = s.assign.is_some() && s.elem.is_some_and(|e| f.elem(e).instance_of.is_some());
            let tail = if inst { " (a bare name in an instance's binding is the instance's own property; name the outer one through its id)" } else { "" };
            self.d.error(slot_loc(f, info, s.index), format!("binding cycle: {nm} -> {nm}{tail}"));
            own = true;
        }
        if own || !self.levels(f, info) {
            return;
        }
        // A binding cycle THROUGH an instance, which the walk above cannot see (dilc review
        // pass 2, 2026-10-18).
        if !self.instance_cycles(f, info) {
            return;
        }

        // A geometry binding at level N is laid out by pass N + 1; any other binding at level
        // N only needs pass N to have run.
        let (mut passes, mut worst) = (1, -1);
        for s in &info.slots {
            let need = if s.geometry && !s.is_scale && !s.is_bounds { s.level + 1 } else { s.level };
            if need > passes {
                passes = need;
                worst = s.index;
            }
        }
        // An instance lays out inside this one, so its own chains have to fit in this
        // component's passes.
        for &e in &info.elements {
            if let Some(ic) = f.elem(e).instance_of
                && f.components[ic.idx()].passes > passes
            {
                passes = f.components[ic.idx()].passes;
                worst = -1;
            }
        }
        info.passes = passes;
        if passes > self.opt.max_layout_passes {
            let why = if worst >= 0 { format!(": {}", self.chain(f, info, worst)) } else { ", because a component it holds does".into() };
            let at = if worst >= 0 { slot_loc(f, info, worst) } else { f.components[info.comp.expect("a component").idx()].loc };
            self.d.error(at, format!("needs {passes} layout passes (limit {}){why}. Break the chain, or raise max_layout_passes in build.rs's Options (DIL's MAX_LAYOUT_PASSES)", self.opt.max_layout_passes));
            return;
        }

        // dep -> dependents, over both kinds of edge.
        let mut fwd: Vec<Vec<i32>> = vec![Vec::new(); n];
        for s in &info.slots {
            for &d in s.deps.iter().chain(&s.geo_deps) {
                fwd[d as usize].push(s.index);
            }
        }
        // Transitive closure at compile time: a slot's mask is itself and the masks of what
        // reads it. levels() put every slot after what it reads, so walking that order
        // backwards finds each reader's mask complete (dilc review 2026-10-29).
        let words = info.words as usize;
        info.masks = vec![vec![0u64; words]; n];
        for k in (0..info.order.len()).rev() {
            let i = info.order[k] as usize;
            let mut m = std::mem::take(&mut info.masks[i]);
            m[i >> 6] |= 1u64 << (i & 63);
            for &nx in &fwd[i] {
                if nx as usize == i {
                    continue;
                }
                for (w, r) in m.iter_mut().zip(&info.masks[nx as usize]) {
                    *w |= r;
                }
            }
            info.masks[i] = m;
        }

        let bit = |i: i32| (i as usize >> 6, 1u64 << (i & 63));
        info.layout_mask = vec![0; words];
        for s in &info.slots {
            if s.geometry {
                let (w, b) = bit(s.index);
                info.layout_mask[w] |= b;
            }
        }
        // What reads a size, and everything that reads those in turn (2026-11-11).
        info.geom_read_mask = vec![0; words];
        for s in &info.slots {
            if !s.geo_reads.is_empty() || !s.implicit_reads.is_empty() {
                for (w, m) in info.geom_read_mask.iter_mut().zip(&info.masks[s.index as usize]) {
                    *w |= m;
                }
            }
        }
        // What is measured across a class boundary, and by which slots.
        info.measure_watch.clear();
        let mut at: HashMap<ElemId, usize> = HashMap::new();
        for s in &info.slots {
            for &el in &s.implicit_reads {
                if !holds_later(f, el) {
                    continue;
                }
                let i = *at.entry(el).or_insert_with(|| {
                    info.measure_watch.push(MeasureWatch { elem: Some(el), readers: Vec::new() });
                    info.measure_watch.len() - 1
                });
                let r = &mut info.measure_watch[i].readers;
                if !r.contains(&s.index) {
                    r.push(s.index);
                }
            }
        }
        info.a11y_name_mask = vec![0; words];
        info.any_a11y_name = false;
        for s in &info.slots {
            if is_a11y_name_slot(f, s) {
                let (w, b) = bit(s.index);
                info.a11y_name_mask[w] |= b;
                info.any_a11y_name = true;
            }
        }
        info.level_masks = vec![vec![0; words]; passes as usize + 1];
        for s in &info.slots {
            let (w, b) = bit(s.index);
            info.level_masks[s.level as usize][w] |= b;
        }
    }

    /// The dependencies a poll of an instance's property has across the instance boundary:
    /// the assignments here that feed the instance properties its value is computed from.
    /// Not part of the real graph: only the cycle check and the reach summaries read them
    /// (dilc review pass 2, 2026-10-18).
    pub fn instance_edges(&mut self, f: &File, s: &Slot, out: &mut Vec<i32>) {
        let (Some(pp), Some(e)) = (s.poll_prop.filter(|_| s.is_poll), s.elem) else { return };
        let Some(ic) = f.elem(e).instance_of else { return };
        let Some(reads) = self.reach_of(ic, pp) else { return };
        for a in &f.elem(e).props {
            if a.slot >= 0 && a.inst_prop.is_some_and(|ip| reads.contains(&ip)) {
                out.push(a.slot);
            }
        }
    }

    /// Every property of `comp` that `p`'s value is computed from, through others: the
    /// closure of summarise()'s direct reads, worked out the first time a holder polls `p`.
    /// None when it reads none.
    fn reach_of(&mut self, comp: CompId, p: PropRef) -> Option<HashSet<PropRef>> {
        if let Some(all) = self.reach_memo.get(&p) {
            return (!all.is_empty()).then(|| all.clone());
        }
        let mut all = HashSet::new();
        if let Some(c) = self.inst_reads.get(&comp) {
            let mut stack = vec![p];
            while let Some(cur) = stack.pop() {
                let Some(direct) = c.get(&cur) else { continue };
                for &q in direct {
                    if q != p && all.insert(q) {
                        stack.push(q);
                    }
                }
            }
        }
        let some = (!all.is_empty()).then(|| all.clone());
        self.reach_memo.insert(p, all);
        some
    }

    /// The walk of levels() again, over deps plus the instance-boundary edges, reporting the
    /// first cycle. geo_deps stay out: what layout resolves over its passes is not a binding
    /// loop.
    fn instance_cycles(&mut self, f: &File, info: &Info) -> bool {
        let n = info.slots.len();
        let mut extra: Vec<Vec<i32>> = vec![Vec::new(); n];
        let mut any = false;
        for s in &info.slots {
            let mut out = Vec::new();
            self.instance_edges(f, s, &mut out);
            any = any || !out.is_empty();
            extra[s.index as usize] = out;
        }
        if !any {
            return true;
        }
        let mut state = vec![0u8; n]; // 0 untouched, 1 on the stack, 2 done
        for root in 0..n {
            if state[root] != 0 {
                continue;
            }
            let mut stack = vec![Frame { slot: root as i32, next: 0 }];
            state[root] = 1;
            while let Some(top) = stack.last_mut() {
                let cur = top.slot as usize;
                let s = &info.slots[cur];
                let nd = s.deps.len();
                if top.next < nd + extra[cur].len() {
                    let k = top.next;
                    top.next += 1;
                    let d = if k < nd { s.deps[k] } else { extra[cur][k - nd] };
                    if state[d as usize] == 1 {
                        let i = stack.iter().position(|fr| fr.slot == d).unwrap_or(stack.len());
                        let mut path = String::new();
                        for fr in &stack[i..] {
                            path += &format!("{} -> ", slot_name(f, info, fr.slot));
                        }
                        path += &slot_name(f, info, d);
                        self.d.error(slot_loc(f, info, d), format!("binding cycle: {path}"));
                        return false;
                    }
                    if state[d as usize] == 0 {
                        state[d as usize] = 1;
                        stack.push(Frame { slot: d, next: 0 });
                    }
                    continue;
                }
                state[cur] = 2;
                stack.pop();
            }
        }
        true
    }

    /// Levels, a topological order and cycle detection in one depth-first walk. A slot's
    /// level is how many layout passes must have run before it can be evaluated: at least
    /// its dependencies' levels, and one more than the geometry bindings behind any layout
    /// result it reads.
    fn levels(&mut self, f: &File, info: &mut Info) -> bool {
        let n = info.slots.len();
        let mut state = vec![0u8; n];
        self.via = vec![-1; n];
        info.order.clear();
        info.order.reserve(n);
        for root in 0..n {
            if state[root] != 0 {
                continue;
            }
            let mut stack = vec![Frame { slot: root as i32, next: 0 }];
            state[root] = 1;
            while let Some(top) = stack.last_mut() {
                let cur = top.slot as usize;
                let s = &info.slots[cur];
                let nd = s.deps.len();
                if top.next < nd + s.geo_deps.len() {
                    let k = top.next;
                    top.next += 1;
                    let d = if k < nd { s.deps[k] } else { s.geo_deps[k - nd] };
                    if state[d as usize] == 1 {
                        self.report_cycle(f, info, &stack, d);
                        return false;
                    }
                    if state[d as usize] == 0 {
                        state[d as usize] = 1;
                        stack.push(Frame { slot: d, next: 0 });
                    }
                    continue;
                }
                let mut level = if s.geo_reads.is_empty() && !measures_instance(f, s) { 0 } else { 1 };
                for &d in &s.deps {
                    if info.slots[d as usize].level > level {
                        level = info.slots[d as usize].level;
                        self.via[cur] = d;
                    }
                }
                for &d in &s.geo_deps {
                    if info.slots[d as usize].level + 1 > level {
                        level = info.slots[d as usize].level + 1;
                        self.via[cur] = d;
                    }
                }
                info.slots[cur].level = level;
                state[cur] = 2;
                info.order.push(cur as i32);
                stack.pop();
            }
        }
        true
    }

    fn report_cycle(&mut self, f: &File, info: &Info, stack: &[Frame], back_to: i32) {
        let i = stack.iter().position(|fr| fr.slot == back_to).unwrap_or(stack.len());
        let mut path = String::new();
        let mut through_layout = false;
        for fr in &stack[i..] {
            let s = &info.slots[fr.slot as usize];
            let geo = fr.next > s.deps.len(); // the edge taken was a layout read
            through_layout = through_layout || geo;
            path += &format!("{}{}", slot_name(f, info, fr.slot), if geo { " -> (layout) -> " } else { " -> " });
        }
        path += &slot_name(f, info, back_to);
        let what = if through_layout { "layout cycle: " } else { "binding cycle: " };
        self.d.error(slot_loc(f, info, back_to), format!("{what}{path}"));
    }

    fn chain(&self, f: &File, info: &Info, slot: i32) -> String {
        let mut seq = Vec::new();
        let mut s = slot;
        while s >= 0 && seq.len() < 64 {
            let sl = &info.slots[s as usize];
            if !sl.is_scale && !sl.is_bounds {
                seq.push(s);
            }
            s = self.via[s as usize];
        }
        seq.reverse();
        seq.iter().map(|&s| slot_name(f, info, s)).collect::<Vec<_>>().join(" -> ")
    }
}
