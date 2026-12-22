//! Transitions (dil_sema.cpp 22160..22594): ov_moves(), ov_code(), ov_name(),
//! anim_for_ov(), state_list(), transition_pass(), anchor_animation(), parent_animation(),
//! script_action(), leaf_match().

use super::element_tables::{find_spec, is_property_anim};
use super::elements::{element_name, find_assignment, is_free, kind_of, written_kind};
use super::info::{AnimInfo, StateOverride};
use super::members::prop_decl;
use super::regexes::trimmed;
use super::run::Sema;
use super::states_element::holds_repeat;
use super::Sink;
use crate::ast::*;

/// Whether an override's property moves smoothly: a real or a colour.
fn ov_moves(f: &File, o: &StateOverride) -> bool {
    if let Some(p) = o.prop {
        let p = prop_decl(f, p);
        return !p.is_alias && matches!(p.ty.kind, TypeKind::Real | TypeKind::Color);
    }
    if let Some(i) = o.inst {
        return matches!(prop_decl(f, i).ty.kind, TypeKind::Real | TypeKind::Color);
    }
    let sp = o.spec.expect("a spec");
    (sp.sink == Sink::Field || sp.sink == Sink::Size) && matches!(sp.ty, TypeKind::Real | TypeKind::Color)
}

fn ov_code(f: &File, o: &StateOverride) -> u8 {
    let k = if let Some(p) = o.prop {
        prop_decl(f, p).ty.kind
    } else if let Some(i) = o.inst {
        prop_decl(f, i).ty.kind
    } else {
        let sp = o.spec.expect("a spec");
        if sp.sink == Sink::Size { TypeKind::Real } else { sp.ty }
    };
    match k {
        TypeKind::Real => b'r',
        TypeKind::Int => b'i',
        TypeKind::Color => b'c',
        _ => b's',
    }
}

pub fn ov_name(f: &File, o: &StateOverride) -> String {
    if let Some(p) = o.prop {
        return prop_decl(f, p).name.clone();
    }
    let what = match o.inst {
        Some(i) => prop_decl(f, i).name.clone(),
        None => o.spec.expect("a spec").name.to_string(),
    };
    format!("{}.{what}", element_name(f.elem(o.elem.expect("an element"))))
}

/// The Transition an animation in one is under.
fn transition_of(f: &File, e: ElemId) -> ElemId {
    let mut top = e;
    while f.elem(top).kind != "Transition" {
        top = f.elem(top).parent.expect("inside a Transition");
    }
    top
}

impl Sema<'_> {
    fn anim_for_ov(&mut self, f: &mut File, oi: usize) -> i32 {
        let o = &self.info().overrides[oi];
        let (el, spec, prop, inst) = (o.elem, o.spec, o.prop, o.inst);
        let Some(inst) = inst else { return self.anim_for(f, el, spec, prop) };
        if let Some(i) = self.info().anims.iter().position(|a| a.inst == Some(inst) && a.elem == el) {
            return i as i32;
        }
        let var = format!("a_{}{}_", f.elem(el.expect("an instance")).var, prop_decl(f, inst).name);
        let info = self.info_mut();
        info.anims.push(AnimInfo { elem: el, inst: Some(inst), var, ..AnimInfo::default() });
        info.anims.len() as i32 - 1
    }

    /// "open", "*", "open, lit", "" for the base state: state values, or any.
    fn state_list(&mut self, f: &File, mi: usize, a: &Assignment, out: &mut Vec<i32>, any: &mut bool) {
        *any = false;
        let Some(v) = a.value.as_deref().filter(|v| v.kind == ExprKind::StringLit) else {
            self.d.error(a.loc, format!("a Transition's {} is a state's name as a string, \"*\" for any, or a list, as in {}: \"open, lit\"", a.name, a.name));
            return;
        };
        let owner = self.info().machines[mi].owner.expect("a machine's owner");
        for raw in v.text.split(',') {
            let n = trimmed(raw);
            if n == "*" {
                *any = true;
                continue;
            }
            if n.is_empty() || n == "base" {
                out.push(0);
                continue;
            }
            // (the last state of the name, as dilc's loop keeps it)
            match f.elem(owner).states.iter().rev().find(|st| st.name == n) {
                Some(st) if st.value >= 0 => out.push(st.value),
                _ => self.d.error(v.loc, format!("'{n}' is not one of these states")),
            }
        }
    }

    pub fn transition_pass(&mut self, f: &mut File, c: CompId) {
        for mi in 0..self.info().machines.len() {
            let m = &self.info().machines[mi];
            let owner = m.owner.expect("a machine's owner");
            let transitions = m.transitions.clone();
            if let Some(&first) = transitions.first()
                && !f.elem(owner).element_states
                && f.elem(owner).kind != "StateGroup"
            {
                self.d.error(
                    f.elem(first).loc,
                    "`transitions: [ ]` goes with `states: [ State { } ]`; DIL's `states [ ]` says how a state moves with in { } and out { }",
                );
            }
            for t in transitions {
                let mut ti = super::info::TransInfo { elem: Some(t), machine: mi as i32, from_any: true, to_any: true, ..Default::default() };
                for a in &f.elem(t).props {
                    if a.name == "from" {
                        self.state_list(f, mi, a, &mut ti.from, &mut ti.from_any);
                    } else if a.name == "to" {
                        self.state_list(f, mi, a, &mut ti.to, &mut ti.to_any);
                    }
                }
                let info = self.info_mut();
                let n = info.trans.len() as i32;
                info.machines[mi].trans.push(n);
                info.trans.push(ti);
            }
        }
        let elements = self.info().elements.clone();
        for &e in &elements {
            let x = f.elem(e);
            if x.attached_as != "animation" || x.pseudo || !x.in_transition {
                continue;
            }
            let top = transition_of(f, e);
            let Some(ti) = self.info().trans.iter().rposition(|t| t.elem == Some(top)) else { continue };
            if x.kind == "ScriptAction"
                && let Some(sn) = find_assignment(x, "scriptName")
                && sn.value.is_some()
            {
                let sn = sn.clone();
                self.script_action(f, e, &sn, ti);
                continue;
            }
            self.leaf_match(f, c, e, ti);
        }

        // AnchorAnimation and ParentAnimation: the items they take.
        for &e in &elements {
            let x = f.elem(e);
            if x.pseudo || !x.in_transition || (x.kind != "AnchorAnimation" && x.kind != "ParentAnimation") {
                continue;
            }
            let top = transition_of(f, e);
            let Some(ti) = self.info().trans.iter().rposition(|t| t.elem == Some(top)) else { continue };
            let mi = self.info().trans[ti].machine;
            let m = &self.info().machines[mi as usize];
            let li = m.trans.iter().position(|&k| k == ti as i32).unwrap_or(m.trans.len()) as i32;
            if x.kind == "AnchorAnimation" {
                self.anchor_animation(f, c, e, mi);
            } else {
                self.parent_animation(f, c, e, mi, li);
            }
        }

        // Every property a transition moves goes through a follower.
        for ti in 0..self.info().trans.len() {
            for oi in self.info().trans[ti].held.clone() {
                let ai = self.anim_for_ov(f, oi as usize) as usize;
                let a = &mut self.info_mut().anims[ai];
                if !a.held_by.contains(&(ti as i32)) {
                    a.held_by.push(ti as i32);
                }
            }
        }
    }

    fn anchor_animation(&mut self, f: &mut File, c: CompId, e: ElemId, mi: i32) {
        let moved: Vec<ElemId> = self.info().anchor_ovs.iter().filter(|ao| ao.machine == mi).filter_map(|ao| ao.elem).collect();
        if let Some(tv) = find_assignment(f.elem(e), "targets").and_then(|a| a.value.as_deref()).cloned() {
            let mut named = Vec::new();
            self.anim_objects(f, c, e, &tv, &mut named);
            for x in named {
                if !moved.contains(&x) {
                    self.d.error(tv.loc, format!("'{}' has no AnchorChanges in these states, so there is nothing to move on it", element_name(f.elem(x))));
                } else if !f.elem(e).anim_items.contains(&x) {
                    f.elem_mut(e).anim_items.push(x);
                }
            }
            return;
        }
        let empty = moved.is_empty();
        f.elem_mut(e).anim_items = moved;
        if empty {
            self.d.warn(f.elem(e).loc, "this AnchorAnimation moves nothing: no state here has an AnchorChanges");
        }
    }

    fn parent_animation(&mut self, f: &mut File, c: CompId, e: ElemId, mi: i32, li: i32) {
        let moved: Vec<ElemId> = self.info().parent_ovs.iter().filter(|po| po.machine == mi).filter_map(|po| po.elem).collect();
        let (mut via, mut via_at, mut named) = (None, f.elem(e).loc, false);
        for a in f.elem(e).props.clone() {
            let Some(v) = a.value.as_deref() else { continue };
            if a.name == "newParent" {
                self.d.error(a.loc, "'newParent' is for a ParentAnimation run on its own; in a Transition the ParentChange says where the item goes");
                continue;
            }
            if a.name != "target" && a.name != "via" {
                continue;
            }
            let mut objs = Vec::new();
            self.anim_objects(f, c, e, v, &mut objs);
            if objs.len() != 1 {
                if !objs.is_empty() {
                    self.d.error(v.loc, format!("'{}' is one element", a.name));
                }
                continue;
            }
            if a.name == "via" {
                via = Some(objs[0]);
                via_at = v.loc;
                continue;
            }
            named = true;
            if !moved.contains(&objs[0]) {
                self.d.error(v.loc, format!("'{}' has no ParentChange in these states, so there is nothing to move", element_name(f.elem(objs[0]))));
            } else {
                f.elem_mut(e).anim_items.push(objs[0]);
            }
        }
        if !named {
            f.elem_mut(e).anim_items = moved.clone();
        }
        if !named && moved.is_empty() {
            self.d.warn(f.elem(e).loc, "this ParentAnimation moves nothing: no state here has a ParentChange");
        }

        let Some(via) = via else { return };
        let vx = f.elem(via);
        if vx.pseudo || vx.is_handler || !vx.attached_as.is_empty() || vx.instance_of.is_some() || !is_free(kind_of(f, vx)) || vx.owning_repeat.is_some() || holds_repeat(f, via) {
            self.d.error(
                via_at,
                format!("'via' is an Item, a Rectangle, a MouseArea or a Flickable, which holds the item on its way; '{}' is a {}", element_name(vx), written_kind(vx)),
            );
            return;
        }
        for &it in &f.elem(e).anim_items {
            let mut up = Some(via);
            while let Some(u) = up {
                if u == it {
                    self.d.error(via_at, format!("'{}' is inside '{}', which cannot hold itself", element_name(vx), element_name(f.elem(it))));
                    return;
                }
                up = f.elem(u).parent;
            }
        }
        f.elem_mut(e).via = Some(via);
        let items = f.elem(e).anim_items.clone();
        for k in 0..self.info().parent_ovs.len() {
            let po = &self.info().parent_ovs[k];
            let Some(t) = po.elem.filter(|t| po.machine == mi && items.contains(t)) else { continue };
            self.info_mut().parent_ovs[k].routes.push((li, e));
            if Some(via) != f.elem(t).parent && !f.elem(t).alt_parents.contains(&via) {
                f.elem_mut(t).alt_parents.push(via);
                f.elem_mut(via).alt_children.push(t);
            }
        }
    }

    fn script_action(&mut self, f: &File, e: ElemId, sn: &Assignment, ti: usize) {
        let v = sn.value.as_deref().expect("checked");
        if v.kind != ExprKind::StringLit || v.text.is_empty() {
            self.d.error(sn.loc, "'scriptName' names a StateChangeScript, as in scriptName: \"log\"");
            return;
        }
        for h in &f.elem(e).handlers {
            if h.name == "script" {
                self.d.error(h.loc, "a ScriptAction runs its script or a StateChangeScript by name, not both");
            }
        }
        let mi = self.info().trans[ti].machine as usize;
        let owner = self.info().machines[mi].owner.expect("a machine's owner");
        let found = f.elem(owner).states.iter().any(|st| st.scripts.iter().any(|sc| sc.name == v.text));
        if !found {
            self.d.error(v.loc, format!("no state here has a StateChangeScript named '{}'", v.text));
        } else {
            let t = &mut self.info_mut().trans[ti];
            if !t.scripts.contains(&v.text) {
                t.scripts.push(v.text.clone());
            }
        }
    }

    /// Which of what the states change one animation in a Transition moves.
    fn leaf_match(&mut self, f: &mut File, c: CompId, e: ElemId, ti: usize) {
        let kind = f.elem(e).kind.clone();
        let action = kind == "PropertyAction";
        if !is_property_anim(&kind) && !action {
            return;
        }
        let t = self.info().trans[ti].clone();
        let answers = |f: &File, s: StateRef| {
            if t.from_any || t.to_any {
                return true;
            }
            let v = f.elem(s.elem).states[s.index as usize].value;
            t.from.contains(&v) || t.to.contains(&v)
        };
        let mut held = t.held.clone();
        let mut hold = |oi: i32| {
            if !held.contains(&oi) {
                held.push(oi);
            }
        };

        // It named its property and where it goes: a changed property is still moved
        // through its follower, towards that value.
        if !f.elem(e).anim_props.is_empty() {
            if action {
                return; // a value of its own, set where it runs
            }
            for ri in 0..f.elem(e).anim_props.len() {
                let r = &f.elem(e).anim_props[ri];
                let oi = self.override_index(r.elem, r.spec, r.prop, r.inst);
                if oi < 0 {
                    continue;
                }
                let o = &self.info().overrides[oi as usize];
                if o.machine != t.machine || !ov_moves(f, o) {
                    continue;
                }
                let r = &mut f.elem_mut(e).anim_props[ri];
                r.ov = oi;
                r.how = b'm';
                hold(oi);
            }
            self.info_mut().trans[ti].held = held;
            return;
        }

        let (mut colours, mut numbers, mut any) = (false, false, false);
        let root = f.components[c.idx()].root;
        let (names, targets) = (f.elem(e).trans_names.clone(), f.elem(e).trans_targets.clone());
        let mut deferred = t.deferred.clone();
        for oi in 0..self.info().overrides.len() {
            let o = &self.info().overrides[oi];
            if o.machine != t.machine || !o.values.iter().any(|pv| answers(f, pv.0)) {
                continue;
            }
            if !names.is_empty() {
                let named = names.iter().any(|n| {
                    if let Some(p) = o.prop {
                        *n == prop_decl(f, p).name
                    } else if let Some(i) = o.inst {
                        *n == prop_decl(f, i).name
                    } else {
                        find_spec(kind_of(f, f.elem(o.elem.expect("an element"))), n).is_some_and(|sp| sp.field == o.spec.expect("a spec").field)
                    }
                });
                if !named {
                    continue;
                }
            }
            if !targets.is_empty() {
                let on = if o.prop.is_some() { root } else { o.elem };
                if !on.is_some_and(|on| targets.contains(&on)) {
                    continue;
                }
            }
            let ty = ov_code(f, o);
            let mut r = AnimRef { loc: f.elem(e).loc, name: ov_name(f, o), elem: o.elem, spec: o.spec, prop: o.prop, inst: o.inst, ty, ov: oi as i32, ..AnimRef::default() };
            let moves = ov_moves(f, o);
            let spec_only = o.spec.is_some() && o.inst.is_none();
            if action {
                if moves {
                    r.how = b'j';
                } else if spec_only {
                    r.how = b'd';
                    self.info_mut().overrides[oi].deferred = true;
                    if !deferred.contains(&(oi as i32)) {
                        deferred.push(oi as i32);
                    }
                } else {
                    continue;
                }
            } else {
                if !moves {
                    continue;
                }
                if kind == "ColorAnimation" && ty != b'c' {
                    continue;
                }
                if kind != "ColorAnimation" && kind != "PropertyAnimation" && ty == b'c' {
                    continue;
                }
                r.how = b'm';
            }
            if r.how != b'd' {
                hold(oi as i32);
            }
            colours = colours || ty == b'c';
            numbers = numbers || ty != b'c';
            f.elem_mut(e).anim_props.push(r);
            any = true;
        }
        {
            let tr = &mut self.info_mut().trans[ti];
            tr.held = held;
            tr.deferred = deferred;
        }

        if kind == "PropertyAnimation" {
            let x = f.elem(e);
            let given = find_assignment(x, "from").is_some() || find_assignment(x, "to").is_some();
            if colours && numbers && given {
                self.d.error(x.loc, "this PropertyAnimation's from or to is one kind of value, and it moves colours and numbers both; give each kind its own animation");
            }
            let x = f.elem_mut(e);
            x.spelled = "PropertyAnimation".into();
            x.kind = if colours && !numbers { "ColorAnimation" } else { "NumberAnimation" }.into();
        }
        if !any {
            let x = f.elem(e);
            self.d.warn(x.loc, format!("this {} moves nothing: none of what it names is changed by the states its Transition answers", written_kind(x)));
        }
    }
}
