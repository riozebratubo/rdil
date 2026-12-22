//! What the states change (dil_sema.cpp 21446..22240): state_target(), override_index(),
//! own_change(), lineage(), states_pass(), anchor_pass(), parent_pass(); and
//! anchor_cycles() (23569), which anchor_pass() and the anchors section share.

use super::anim_states::path_text;
use super::assignment::instance_prop_at;
use super::did_you_mean::did_you_mean;
use super::element_tables::{find_spec, is_clip_radius, root_has_accessible};
use super::elements::{element_name, is_free, kind_of, placement_spec, written_kind};
use super::env::Env;
use super::info::{AnchorOverride, AnimRef, ChangeRef, ParentOverride, Slot, StateOverride};
use super::members::{comp_prop, prop_decl};
use super::models::reads;
use super::read_element::needs_group;
use super::run::Sema;
use super::tail::{enum_family, spec_type};
use super::{Sink, SpecRef, same_field};
use crate::ast::*;
use crate::diag::Loc;
use std::collections::HashMap;

/// What a change names: the element, its spec, the component's property, or an instance's
/// declared one.
type Changed = (Option<ElemId>, Option<SpecRef>, Option<PropRef>, Option<PropRef>);

/// What a state extends, farthest first, then the state itself.
pub fn lineage(f: &File, st: StateRef) -> Vec<StateRef> {
    let mut out = Vec::new();
    let mut x = Some(st);
    while let Some(s) = x {
        out.push(s);
        x = f.elem(s.elem).states[s.index as usize].base;
    }
    out.reverse();
    out
}

fn state_decl(f: &File, s: StateRef) -> &StateDecl {
    &f.elem(s.elem).states[s.index as usize]
}

fn change(f: &File, r: ChangeRef) -> &StateChange {
    &state_decl(f, r.state).changes[r.index as usize]
}

fn change_mut(f: &mut File, r: ChangeRef) -> &mut StateChange {
    &mut f.elem_mut(r.state.elem).states[r.state.index as usize].changes[r.index as usize]
}

/// A state's `in` (side 0) or `out` (side 1) animations.
fn side_decls(f: &File, st: StateRef, side: i32) -> &Vec<AnimateDecl> {
    let s = state_decl(f, st);
    if side == 1 { &s.out } else { &s.r#in }
}

fn side_target_mut(f: &mut File, st: StateRef, side: i32, di: usize, ti: usize) -> &mut AnimTarget {
    let s = &mut f.elem_mut(st.elem).states[st.index as usize];
    let d = if side == 1 { &mut s.out[di] } else { &mut s.r#in[di] };
    &mut d.targets[ti]
}

/// Appends what `tmp` read to `r`.
fn add_reads(r: &mut Slot, tmp: &Slot) {
    r.deps.extend_from_slice(&tmp.deps);
    r.geo_reads.extend(tmp.geo_reads.iter().cloned());
    r.prop_reads.extend(tmp.prop_reads.iter().cloned());
    r.implicit_reads.extend_from_slice(&tmp.implicit_reads);
    r.enabled_reads.extend_from_slice(&tmp.enabled_reads);
    // `other.visible` in a PropertyChanges value (S3-2).
    r.shown_reads.extend_from_slice(&tmp.shown_reads);
    r.poll_reads.extend(tmp.poll_reads.iter().cloned());
    r.through_reads.extend(tmp.through_reads.iter().cloned());
}

impl Sema<'_> {
    /// The property a change names: an element's, an instance's declared one, or the
    /// component's own. Reports and gives None when it names nothing a state can change.
    fn state_target(&mut self, f: &mut File, c: CompId, path: &[String], loc: Loc) -> Option<Changed> {
        let ci = c.idx();
        let name = path_text(path);
        let root = f.components[ci].root;
        let (mut el, mut spec, mut prop, mut inst) = (None, None, None, None);

        if path.len() == 1 {
            prop = self.find_prop(f, c, &name).map(|pi| comp_prop(c, pi));
            if prop.is_none() {
                let cname = &f.components[ci].name;
                self.d.error(loc, format!("a state names what it changes by id, as in band.width, or changes a property of {cname}; '{name}' is neither"));
                return None;
            }
        } else {
            let Some(t) = self.state_element(f, c, &path[0]) else {
                let m = format!("no element with id '{}'{}", path[0], did_you_mean(&path[0], &self.id_candidates(f)));
                self.d.error(loc, m);
                return None;
            };
            let rest = path[1..].join(".");
            if Some(t) == root && path.len() == 2 {
                prop = self.find_prop(f, c, &rest).map(|pi| comp_prop(c, pi));
            }
            if prop.is_none() {
                let tx = f.elem(t);
                if tx.pseudo || tx.is_handler || !tx.attached_as.is_empty() {
                    self.d.error(loc, format!("'{}' is a {}, which has nothing a state changes", path[0], written_kind(tx)));
                    return None;
                }
                if let Some(ic) = tx.instance_of {
                    let iname = &f.components[ic.idx()].name;
                    let ip = instance_prop_at(f, t, &rest);
                    let sp = if ip.is_some() { None } else { find_spec(kind_of(f, tx), &rest) };
                    if let Some(pi) = ip {
                        let p = &f.components[ic.idx()].props[pi];
                        if p.readonly || p.derived || !p.bind_native.is_empty() || p.is_default {
                            let why = if p.readonly {
                                ": it is readonly"
                            } else if p.derived {
                                ": it is computed inside it"
                            } else {
                                ""
                            };
                            self.d.error(loc, format!("'{name}' cannot be set from outside {iname}{why}"));
                            return None;
                        }
                        el = Some(t);
                        inst = Some(comp_prop(ic, pi));
                    } else if let Some(sp) = sp.filter(|&sp| placement_spec(sp)) {
                        el = Some(t);
                        spec = Some(sp);
                    } else {
                        self.d.error(loc, format!("'{}' ({iname}) has no property '{rest}' a state can change", path[0]));
                        return None;
                    }
                } else if let Some(sp) = find_spec(kind_of(f, tx), &rest) {
                    el = Some(t);
                    spec = Some(sp);
                } else {
                    self.d.error(loc, format!("'{}' has no property '{rest}'", path[0]));
                    return None;
                }
            }
        }

        if let Some(p) = prop {
            let p = prop_decl(f, p);
            if p.is_alias {
                self.d.error(loc, format!("'{}' is an alias; change what it points at", p.name));
            } else if p.is_state {
                self.d.error(loc, format!("'{}' is what the states decide; a state cannot change it", p.name));
            } else if !p.bind_native.is_empty() {
                self.d.error(loc, format!("'{}' is bound to C++; a state cannot change it", p.name));
            } else {
                return Some((el, spec, prop, inst));
            }
            return None;
        }
        let e = el.expect("an element when there is no property");
        if f.elem(e).owning_repeat.is_some() {
            self.d.error(loc, format!("'{name}' is inside a repeated block, and there is one of it per copy; a state changes one element"));
            return None;
        }
        if inst.is_some() {
            return Some((el, spec, prop, inst));
        }
        let sp = spec.expect("a spec");
        if sp.sink == Sink::Anchor {
            self.d.error(loc, format!("'{name}' cannot be changed by a state as a property: an anchor line changes with AnchorChanges"));
            return None;
        }
        // An enum with a family takes its word, written out or worked out while running,
        // through its mapper (dilc review 2026-10-21c #6).
        if f.elem(e).pseudo || (sp.sink != Sink::Field && sp.sink != Sink::Size && enum_family(sp.sink).is_none()) {
            self.d.error(loc, format!("'{name}' cannot be changed by a state"));
            return None;
        }
        let sn = sp.name;
        // A state that writes an Accessible.* needs the attached object as much as a
        // property line does (assignment() marks those).
        let accessible_root = f.elem(e).instance_of.and_then(|ic| f.components[ic.idx()].root).is_some_and(|r| root_has_accessible(f, f.elem(r), 0));
        if sn.starts_with("Accessible.") && !accessible_root {
            f.elem_mut(e).has_accessible = true;
        }
        if sn == "x" || sn == "y" {
            let p = f.elem(e).parent;
            let free = p.is_some_and(|p| f.elem(p).instance_of.is_none() && is_free(kind_of(f, f.elem(p))));
            if !free {
                let holder = p.map_or_else(|| "holder".to_string(), |p| written_kind(f.elem(p)));
                self.d.error(loc, format!("'{name}' places a child of an Item or a Rectangle, and '{}' is placed by its {holder}", element_name(f.elem(e))));
                return None;
            }
        }
        if sn.starts_with("layer.") || is_clip_radius(sn) {
            f.elem_mut(e).has_layer = true;
        }
        // anchors.*, Layout.* -- and Keys.*, Drag.*: a state changing Keys.enabled wrote
        // through a null pointer as the screen was made.
        needs_group(f, e, sn);
        Some((el, spec, prop, inst))
    }

    pub fn override_index(&self, el: Option<ElemId>, spec: Option<SpecRef>, prop: Option<PropRef>, inst: Option<PropRef>) -> i32 {
        self.info()
            .overrides
            .iter()
            .position(|o| {
                if prop.is_some() {
                    o.prop == prop
                } else if inst.is_some() {
                    o.inst == inst && o.elem == el
                } else {
                    o.spec.is_some() && o.elem == el && same_field(o.spec.expect("checked"), spec.expect("a spec"))
                }
            })
            .map_or(-1, |i| i as i32)
    }

    /// One of a state's own changes.
    fn own_change(&mut self, f: &mut File, c: CompId, mi: i32, st: StateRef, chr: ChangeRef, reads: &mut Vec<Slot>) {
        let (path, loc, keep, expl, restore) = {
            let ch = change(f, chr);
            (ch.path.clone(), ch.loc, ch.keep, ch.expl, ch.restore)
        };
        let name = path_text(&path);
        let Some((el, spec, prop, inst)) = self.state_target(f, c, &path, loc) else { return };

        let sink = self.scratch.sink();
        if keep == 0 {
            let root = f.components[c.idx()].root;
            let mut env = Env { comp: Some(c), info: true, elem: if prop.is_some() { root } else { el }, slot: Some(sink), ..Env::default() };
            let mut v = change_mut(f, chr).value.take().expect("a change's value");
            let ok = if spec.is_some_and(|sp| sp.sink == Sink::Size) {
                env.length = true;
                if v.kind == ExprKind::Ident && (v.text == "content" || v.text == "fill") {
                    v.r#ref = Ref::Keyword;
                } else {
                    let real = Type::of(TypeKind::Real);
                    let got = self.check_assign(f, &mut v, &mut env, &real);
                    self.require_assignable(f, &got, &real, v.loc, &format!("'{name}'"));
                    self.affine(&mut v);
                }
                true
            } else {
                let want = if let Some(p) = prop {
                    prop_decl(f, p).ty.clone()
                } else if let Some(i) = inst {
                    prop_decl(f, i).ty.clone()
                } else {
                    spec_type(f, spec.expect("a spec"))
                };
                env.length = spec.is_some_and(|s| s.length);
                // Before check_assign(), which writes a number out as text (dilc review
                // 2026-10-21d #1).
                if prop.is_none() && inst.is_none() && !self.enum_number(spec, &mut v, &name, true) {
                    false
                } else {
                    let got = self.check_assign(f, &mut v, &mut env, &want);
                    self.require_assignable(f, &got, &want, v.loc, &format!("'{name}'"));
                    self.reject_percent(&v);
                    true
                }
            };
            change_mut(f, chr).value = Some(v);
            if !ok {
                self.scratch.take_sink(sink);
                return;
            }
        }
        let tmp = self.scratch.take_sink(sink);

        let mut idx = self.override_index(el, spec, prop, inst);
        if idx < 0 {
            let info = self.info_mut();
            info.overrides.push(StateOverride { elem: el, spec, prop, inst, machine: mi, ..StateOverride::new() });
            reads.push(Slot::new());
            idx = info.overrides.len() as i32 - 1;
        }
        let o = &self.info().overrides[idx as usize];
        if o.machine != mi {
            self.d.error(loc, format!("'{name}' is changed by two sets of states; a property belongs to the states of one StateGroup, or to the component's own"));
            return;
        }
        if o.values.iter().any(|pv| pv.0 == st) {
            self.d.error(loc, format!("state '{}' changes '{name}' twice", state_decl(f, st).name));
            return;
        }
        let o = &mut self.info_mut().overrides[idx as usize];
        o.values.push((st, chr));
        if expl || keep != 0 {
            o.snapshot = true;
        }
        if !restore {
            o.leave_keep = true;
        }
        let ch = &mut f.elem_mut(st.elem).states[st.index as usize].changes[chr.index as usize];
        ch.elem = el;
        ch.spec = spec;
        ch.ov = idx;
        // A value worked out once, on entry, depends on nothing afterwards.
        if expl || keep != 0 {
            return;
        }
        add_reads(&mut reads[idx as usize], &tmp);
    }

    pub fn states_pass(&mut self, f: &mut File, c: CompId) {
        if self.info().machines.is_empty() {
            return;
        }
        let ci = c.idx();
        let root = f.components[ci].root;

        // ---- what each state changes: its own first... ----
        let mut ov_reads: Vec<Slot> = Vec::new();
        for mi in 0..self.info().machines.len() {
            let owner = self.info().machines[mi].owner.expect("a machine's owner");
            for si in 0..f.elem(owner).states.len() {
                let st = StateRef { elem: owner, index: si as u32 };
                for k in 0..f.elem(owner).states[si].changes.len() {
                    self.own_change(f, c, mi as i32, st, ChangeRef { state: st, index: k as u32 }, &mut ov_reads);
                }
            }
        }
        // ...then what it extends, nearest first, where it says nothing itself.
        for mi in 0..self.info().machines.len() {
            let owner = self.info().machines[mi].owner.expect("a machine's owner");
            for si in 0..f.elem(owner).states.len() {
                let st = StateRef { elem: owner, index: si as u32 };
                let mut b = state_decl(f, st).base;
                while let Some(bs) = b {
                    for (k, ch) in state_decl(f, bs).changes.iter().enumerate() {
                        if ch.ov < 0 {
                            continue;
                        }
                        let o = &mut self.info_mut().overrides[ch.ov as usize];
                        if o.values.iter().any(|pv| pv.0 == st) {
                            continue;
                        }
                        o.values.push((st, ChangeRef { state: bs, index: k as u32 }));
                        if ch.expl || ch.keep != 0 {
                            o.snapshot = true;
                        }
                        if !ch.restore {
                            o.leave_keep = true;
                        }
                    }
                    b = state_decl(f, bs).base;
                }
            }
        }

        // ---- DIL's `in { }` and `out { }` ----
        if let Some(r) = root
            && f.elem(r).machine >= 0
            && !f.elem(r).element_states
        {
            for si in 0..f.elem(r).states.len() {
                let st = StateRef { elem: r, index: si as u32 };
                for side in 0..2 {
                    for di in 0..side_decls(f, st, side).len() {
                        for ti in 0..side_decls(f, st, side)[di].targets.len() {
                            let (path, tloc) = {
                                let t = &side_decls(f, st, side)[di].targets[ti];
                                (t.path.clone(), t.loc)
                            };
                            let name = path_text(&path);
                            if path.len() < 2 && self.find_prop(f, c, &name).is_none() {
                                self.d.error(tloc, "a transition names what it animates by id, as in animate band.width { duration: 200ms }");
                                continue;
                            }
                            let named = self.resolve_target(f, c, None, &path, tloc);
                            let (el, spec, prop) = named.unwrap_or((None, None, None));
                            {
                                let t = side_target_mut(f, st, side, di, ti);
                                (t.elem, t.spec, t.prop) = (el, spec, prop);
                            }
                            if named.is_none() || !self.animatable(f, tloc, spec, prop, &name) {
                                continue;
                            }
                            if el.is_some_and(|el| f.elem(el).owning_repeat.is_some()) {
                                self.d.error(tloc, format!("'{name}' is inside a repeated block, and there is one of it per copy; a transition animates one element"));
                                continue;
                            }
                            let ai = self.anim_for(f, el, spec, prop);
                            side_target_mut(f, st, side, di, ti).anim = ai;
                            let a = &self.info().anims[ai as usize];
                            let list = if side == 1 { &a.outs } else { &a.ins };
                            if list.iter().any(|pa| pa.0 == st) {
                                let (which, sname) = (if side == 1 { "out" } else { "in" }, state_decl(f, st).name.clone());
                                self.d.error(tloc, format!("'{name}' is animated twice in {which} of state '{sname}'"));
                                continue;
                            }
                            let r = if side == 1 { AnimRef::Out { state: st, index: di as u32 } } else { AnimRef::In { state: st, index: di as u32 } };
                            let info = self.info_mut();
                            let a = &mut info.anims[ai as usize];
                            if side == 1 {
                                a.outs.push((st, r));
                            } else {
                                a.ins.push((st, r));
                            }
                            info.transitions = true;
                        }
                    }
                }
            }
        }

        // ---- one slot per property the states change ----
        for i in 0..self.info().overrides.len() {
            let o = self.info().overrides[i].clone();
            let mprop = self.info().machines[o.machine as usize].prop.expect("a machine's property");
            let mut s = Slot::new();
            s.index = self.info().slots.len() as i32;
            s.state_ov = i as i32;
            s.elem = o.elem;
            s.geometry = if let Some(sp) = o.spec {
                sp.geometry
            } else if let Some(ip) = o.inst {
                let ic = f.elem(o.elem.expect("an instance")).instance_of.expect("an instance");
                f.components[ic.idx()].affects_geometry(&prop_decl(f, ip).name)
            } else {
                false
            };
            if let Some(p) = o.prop {
                s.name = prop_decl(f, p).name.clone();
            }
            let r = std::mem::take(&mut ov_reads[i]);
            s.deps = r.deps;
            s.geo_reads = r.geo_reads;
            s.prop_reads = r.prop_reads;
            s.implicit_reads = r.implicit_reads;
            s.enabled_reads = r.enabled_reads;
            s.shown_reads = r.shown_reads;
            s.poll_reads = r.poll_reads;
            s.through_reads = r.through_reads;
            s.deps.push(prop_decl(f, mprop).slot);
            if o.spec.is_some_and(|sp| sp.length || sp.sink == Sink::Size) {
                s.deps.push(0);
            }

            let (own_slot, rest_bound);
            if let Some(sp) = o.spec {
                // Lands after the element's own binding, and goes back to it.
                let el = f.elem(o.elem.expect("an element"));
                let own = el.props.iter().rev().find(|a| a.spec.is_some_and(|x| same_field(x, sp)));
                own_slot = own.map_or(-1, |a| a.slot);
                if own_slot >= 0 {
                    s.deps.push(own_slot);
                }
                rest_bound = own.is_some_and(|a| a.value.is_some() && a.slot >= 0 && !self.info().slots[a.slot as usize].source);
            } else if let Some(p) = o.prop {
                // A property with a binding goes back to it; one without goes back to what it
                // was given, which its setter keeps up to date.
                let pd = prop_decl(f, p);
                let derived = pd.init.is_some() && reads(&self.info().slots[pd.slot as usize]);
                own_slot = if derived { pd.slot } else { -1 };
                if derived {
                    s.deps.push(pd.slot);
                }
                rest_bound = derived;
            } else {
                let el = f.elem(o.elem.expect("an element"));
                let own = el.props.iter().rev().find(|a| a.inst_prop == o.inst);
                own_slot = own.map_or(-1, |a| a.slot);
                if own_slot >= 0 {
                    s.deps.push(own_slot);
                }
                rest_bound = own.is_some_and(|a| a.value.is_some() && a.slot >= 0);
            }
            let index = s.index;
            {
                let ov = &mut self.info_mut().overrides[i];
                if own_slot >= 0 {
                    ov.own_slot = own_slot;
                }
                ov.rest_bound = rest_bound;
                if !rest_bound {
                    ov.rest_var = format!("dil_rest{i}_");
                }
                ov.slot = index;
            }
            if let Some(sp) = o.spec {
                f.elem_mut(o.elem.expect("an element")).state_slots.push((sp, index));
            }
            if let Some(ip) = o.inst {
                let n = prop_decl(f, ip).name.clone();
                f.elem_mut(o.elem.expect("an instance")).inst_state_slots.push((n, index));
            }
            self.info_mut().slots.push(s);
        }

        self.anchor_pass(f, c);
        self.parent_pass(f, c);
        self.transition_pass(f, c);

        // ---- which animations the overrides write through ----
        let info = self.info_mut();
        for i in 0..info.anims.len() {
            for k in 0..info.overrides.len() {
                let (a, o) = (&info.anims[i], &info.overrides[k]);
                let same = if a.inst.is_some() {
                    o.inst == a.inst && o.elem == a.elem
                } else if a.prop.is_some() {
                    o.prop == a.prop
                } else {
                    o.spec.is_some() && a.spec.is_some() && o.elem == a.elem && same_field(o.spec.expect("checked"), a.spec.expect("checked"))
                };
                if same {
                    info.anims[i].ov = k as i32;
                    info.overrides[k].anim = i as i32;
                }
            }
        }

        // ---- what each machine has to remember ----
        let transitions = info.transitions;
        for mi in 0..info.machines.len() {
            let held = info.overrides.iter().any(|o| o.machine == mi as i32 && (o.snapshot || o.leave_keep));
            let m = &mut info.machines[mi];
            m.track = (m.owner == root && transitions) || !m.trans.is_empty() || m.scripts || held;
        }
    }

    fn anchor_pass(&mut self, f: &mut File, _c: CompId) {
        // Which elements each machine's states anchor, and in which states -- their own
        // AnchorChanges, or what they extend.
        for mi in 0..self.info().machines.len() {
            let owner = self.info().machines[mi].owner.expect("a machine's owner");
            let mut targets: Vec<ElemId> = Vec::new();
            for st in &f.elem(owner).states {
                for ac in &st.anchors {
                    let t = ac.target.expect("an AnchorChanges' target");
                    if !targets.contains(&t) {
                        targets.push(t);
                    }
                }
            }
            for t in targets {
                if self.info().anchor_ovs.iter().any(|ao| ao.elem == Some(t)) {
                    self.d.error(f.elem(t).loc, format!("the anchors of '{}' are changed by two sets of states; they belong to one", element_name(f.elem(t))));
                    continue;
                }
                let mut ao = AnchorOverride { elem: Some(t), machine: mi as i32, ..AnchorOverride::new() };
                for si in 0..f.elem(owner).states.len() {
                    let st = StateRef { elem: owner, index: si as u32 };
                    let line = lineage(f, st);
                    let touches = line.iter().any(|&x| state_decl(f, x).anchors.iter().any(|ac| ac.target == Some(t)));
                    if !touches {
                        continue;
                    }
                    let mut edges: Vec<AnchorEdge> = f.elem(t).anchor.to_vec();
                    let mut at = state_decl(f, st).loc;
                    for &x in &line {
                        for ac in &state_decl(f, x).anchors {
                            if ac.target == Some(t) {
                                edges[ac.edge as usize] = AnchorEdge { target: ac.to, line: ac.line };
                                at = ac.loc;
                            }
                        }
                    }
                    let nh = edges[..3].iter().filter(|e| e.target.is_some()).count();
                    let tbv = edges[3].target.is_some() && edges[4].target.is_some() && edges[5].target.is_some();
                    let base_line = edges[6].target.is_some() && (edges[3].target.is_some() || edges[4].target.is_some() || edges[5].target.is_some());
                    let (sname, tname) = (state_decl(f, st).name.clone(), element_name(f.elem(t)));
                    if nh == 3 {
                        self.d.error(at, format!("in state '{sname}', '{tname}' would follow left, right and horizontalCenter at once; set one of them to undefined"));
                    } else if tbv {
                        self.d.error(at, format!("in state '{sname}', '{tname}' would follow top, bottom and verticalCenter at once; set one of them to undefined"));
                    } else if base_line {
                        self.d.error(at, format!("in state '{sname}', '{tname}' would follow a baseline and top, bottom or verticalCenter; set the others to undefined"));
                    }
                    ao.sets.push((st, edges.clone()));
                    f.elem_mut(t).anchor_alts.push(edges);
                }
                f.elem_mut(t).has_anchors = true;
                self.info_mut().anchor_ovs.push(ao);
            }
        }

        for k in 0..self.info().anchor_ovs.len() {
            let info = self.info();
            let ao = &info.anchor_ovs[k];
            let mprop = info.machines[ao.machine as usize].prop.expect("a machine's property");
            let mut s = Slot::new();
            s.index = info.slots.len() as i32;
            s.anchor_ov = k as i32;
            s.elem = ao.elem;
            s.geometry = true;
            s.deps.push(prop_decl(f, mprop).slot);
            let index = s.index;
            let info = self.info_mut();
            info.anchor_ovs[k].slot = index;
            info.slots.push(s);
        }

        // Following round in a circle is an error in any state, not only in none of them.
        for mi in 0..self.info().machines.len() {
            let owner = self.info().machines[mi].owner.expect("a machine's owner");
            for si in 0..f.elem(owner).states.len() {
                let st = StateRef { elem: owner, index: si as u32 };
                let sets: HashMap<ElemId, Vec<AnchorEdge>> = self
                    .info()
                    .anchor_ovs
                    .iter()
                    .filter_map(|ao| ao.sets.iter().find(|s| s.0 == st).map(|s| (ao.elem.expect("an element"), s.1.clone())))
                    .collect();
                if sets.is_empty() {
                    continue;
                }
                let edges = |f: &File, e: ElemId| sets.get(&e).cloned().unwrap_or_else(|| f.elem(e).anchor.to_vec());
                let where_ = format!(" in state '{}'", state_decl(f, st).name);
                self.anchor_cycles(f, &edges, &where_);
            }
        }
    }

    /// Anchors that follow round in a circle, where `edges` says what each element follows.
    pub fn anchor_cycles(&mut self, f: &File, edges: &dyn Fn(&File, ElemId) -> Vec<AnchorEdge>, where_: &str) {
        // 0 unseen, 1 on the path, 2 done
        let mut state: HashMap<ElemId, u8> = HashMap::new();
        let mut path: Vec<ElemId> = Vec::new();
        #[allow(clippy::too_many_arguments)]
        fn visit(s: &mut Sema, f: &File, e: ElemId, edges: &dyn Fn(&File, ElemId) -> Vec<AnchorEdge>, where_: &str, state: &mut HashMap<ElemId, u8>, path: &mut Vec<ElemId>) -> bool {
            state.insert(e, 1);
            path.push(e);
            for edge in edges(f, e).iter().take(7) {
                let Some(t) = edge.target else { continue };
                if Some(t) == f.elem(e).parent {
                    continue;
                }
                let ts = state.get(&t).copied().unwrap_or(0);
                if ts == 1 {
                    let i = path.iter().position(|&p| p == t).unwrap_or(path.len());
                    let mut chain = String::new();
                    for &p in &path[i..] {
                        chain += &format!("'{}' follows ", element_name(f.elem(p)));
                    }
                    chain += &format!("'{}'", element_name(f.elem(t)));
                    s.d.error(f.elem(t).loc, format!("anchor cycle{where_}: {chain}, so neither can be placed first"));
                    return false;
                }
                if ts == 0 && !visit(s, f, t, edges, where_, state, path) {
                    return false;
                }
            }
            path.pop();
            state.insert(e, 2);
            true
        }
        for e in self.info().elements.clone() {
            if state.get(&e).copied().unwrap_or(0) == 0 && !visit(self, f, e, edges, where_, &mut state, &mut path) {
                return;
            }
        }
    }

    fn parent_pass(&mut self, f: &mut File, _c: CompId) {
        for mi in 0..self.info().machines.len() {
            let owner = self.info().machines[mi].owner.expect("a machine's owner");
            let mut targets: Vec<ElemId> = Vec::new();
            for st in &f.elem(owner).states {
                let mut mine: Vec<ElemId> = Vec::new();
                for pc in &st.parents {
                    let t = pc.target.expect("a ParentChange's target");
                    if mine.contains(&t) {
                        self.d.error(pc.loc, format!("state '{}' moves '{}' twice", st.name, element_name(f.elem(t))));
                    }
                    mine.push(t);
                    if !targets.contains(&t) {
                        targets.push(t);
                    }
                }
            }

            for t in targets {
                let tx = f.elem(t);
                let twice = self.info().parent_ovs.iter().filter(|o| o.elem == Some(t)).count();
                for _ in 0..twice {
                    self.d.error(tx.loc, format!("'{}' is moved by two sets of states; it belongs to one", element_name(tx)));
                }
                // An anchored element follows its parent and siblings, which a new parent
                // would take away from it.
                let anchored_ever = !tx.anchor_alts.is_empty() || tx.anchor.iter().any(|ae| ae.target.is_some());
                if anchored_ever {
                    self.d.error(tx.loc, format!("'{}' is anchored, so a ParentChange cannot move it; place it with x and y", element_name(tx)));
                    continue;
                }
                // A sibling anchored to it would follow lines in the new parent's space (S3-6):
                // anchors follow the parent or a sibling.
                let names_t = |ae: &AnchorEdge| ae.target == Some(t);
                let follower = self.info().elements.iter().copied().find(|&o| {
                    let ox = f.elem(o);
                    if o == t || ox.parent == Some(t) {
                        return false;
                    }
                    (0..7).any(|k| names_t(&ox.anchor[k]) || ox.anchor_choices[k].iter().any(names_t)) || ox.anchor_alts.iter().any(|alt| alt.iter().any(names_t))
                });
                if let Some(fo) = follower {
                    let (fname, tname) = (element_name(f.elem(fo)), element_name(tx));
                    self.d.error(
                        tx.loc,
                        format!("'{fname}' is anchored to '{tname}', so a ParentChange cannot move it: anchors follow the parent or a sibling; place '{fname}' with x and y"),
                    );
                    continue;
                }

                let mut po = ParentOverride { elem: Some(t), machine: mi as i32, ..ParentOverride::new() };
                for si in 0..f.elem(owner).states.len() {
                    let st = StateRef { elem: owner, index: si as u32 };
                    let mut to = None;
                    for x in lineage(f, st) {
                        for pc in &state_decl(f, x).parents {
                            if pc.target == Some(t) {
                                to = pc.parent;
                            }
                        }
                    }
                    let Some(to) = to else { continue };
                    po.parents.push((st, to));
                    if Some(to) != f.elem(t).parent && !f.elem(t).alt_parents.contains(&to) {
                        f.elem_mut(t).alt_parents.push(to);
                        f.elem_mut(to).alt_children.push(t);
                    }
                }
                // Where it goes back to among its own parent's children.
                let p = f.elem(t).parent.expect("free_child checked");
                let mut at = 0;
                for &ch in &f.elem(p).children {
                    if ch == t {
                        break;
                    }
                    let cx = f.elem(ch);
                    if !cx.pseudo && !cx.is_handler && cx.attached_as.is_empty() && !cx.repeat {
                        at += 1;
                    }
                }
                f.elem_mut(t).home_index = at;
                self.info_mut().parent_ovs.push(po);
            }
        }

        for k in 0..self.info().parent_ovs.len() {
            let info = self.info();
            let po = &info.parent_ovs[k];
            let mprop = info.machines[po.machine as usize].prop.expect("a machine's property");
            let mut s = Slot::new();
            s.index = info.slots.len() as i32;
            s.parent_ov = k as i32;
            s.elem = po.elem;
            s.geometry = true;
            s.deps.push(prop_decl(f, mprop).slot);
            let index = s.index;
            let pelem = po.elem;
            // An x or a y the states give it is worked out once it has moved, so a follower
            // moving it is already in the new parent's terms.
            let xy: Vec<usize> = info
                .overrides
                .iter()
                .filter(|o| o.elem == pelem && o.inst.is_none() && o.slot >= 0 && o.spec.is_some_and(|sp| sp.name == "x" || sp.name == "y"))
                .map(|o| o.slot as usize)
                .collect();
            let info = self.info_mut();
            info.parent_ovs[k].slot = index;
            for sl in xy {
                info.slots[sl].deps.push(index);
            }
            info.slots.push(s);
        }
    }
}
