//! State machines (dil_sema.cpp 20660..21066): group_label(), declare_machines(),
//! machine_details(), state_literal(), state_assignment(), effect_u_overwrite().

use super::blocks::clone_expr;
use super::declare::enum_type;
use super::effects::effect_kind_info;
use super::elements::{element_name, find_assignment, kind_of};
use super::env::Env;
use super::info::StateMachine;
use super::lookup::find_id;
use super::members::{comp_prop, prop_decl};
use super::run::Sema;
use super::states::state_name_ok;
use crate::ast::*;
use std::collections::BTreeSet;

/// A StateGroup's label among the component's members, from its enum
/// `<Component>_<label>State`.
pub fn group_label(c: &Component, e: &Element) -> String {
    let en = &e.state_enum;
    en[c.name.len() + 1..en.len() - 5].to_string()
}

impl Sema<'_> {
    /// One machine for the component's own states and one for each StateGroup: an enum, a
    /// `state` property -- `<id>_state` for a group -- computed from every `when` and from
    /// what a handler last assigned.
    pub fn declare_machines(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        let root = f.components[ci].root;
        let elements = self.info().elements.clone();
        for &e in &elements {
            let x = f.elem(e);
            if Some(e) != root && x.has_states && x.kind != "StateGroup" {
                self.d.error(x.states_loc, "`states` belong to the component; write them on its root element, or in a StateGroup");
            }
        }
        let mut owners = Vec::new();
        if let Some(r) = root
            && f.elem(r).has_states
        {
            owners.push(r);
        }
        owners.extend(elements.iter().copied().filter(|&e| Some(e) != root && f.elem(e).kind == "StateGroup"));

        let mut made: Vec<PropDecl> = Vec::new();
        for owner in owners {
            let is_root = Some(owner) == root;
            let label = if is_root { String::new() } else { group_label(&f.components[ci], f.elem(owner)) };
            let pname = if is_root { "state".to_string() } else { format!("{label}_state") };
            let at = if is_root { f.elem(owner).states_loc } else { f.elem(owner).loc };
            let cname = f.components[ci].name.clone();

            if f.elem(owner).states.is_empty() {
                // A copy's group: collect_states() has said why it is empty.
                if f.elem(owner).owning_repeat.is_none() {
                    self.d.error(at, if is_root { "`states [ ]` holds no states" } else { "a StateGroup holds no states" });
                }
                continue;
            }

            let mut names = BTreeSet::new();
            for si in 0..f.elem(owner).states.len() {
                let (sname, sloc) = {
                    let st = &f.elem(owner).states[si];
                    (st.name.clone(), st.loc)
                };
                if sname.is_empty() {
                    continue; // element_state() said so
                }
                let mut clash = false;
                if is_root {
                    clash = self.find_prop(f, c, &sname).is_some() || find_id(f, self.info(), &sname, None).is_some();
                    let comp = &f.components[ci];
                    clash = clash || comp.funcs.iter().any(|x| x.name == sname) || comp.callbacks.iter().any(|k| k.name == sname);
                }
                if sname == "base" || sname == "state" {
                    self.d.error(
                        sloc,
                        format!("'{sname}' is taken: `base` is the state with no other active, and `state` is which one is; name this state something else"),
                    );
                } else if !state_name_ok(&sname) {
                    self.d.error(sloc, format!("'{sname}' cannot be a state's name: it has to be a name C++ can use, letters, digits and _, and not one of its own words"));
                } else if !names.insert(sname.clone()) {
                    self.d.error(sloc, format!("duplicate state '{sname}'"));
                } else if clash {
                    self.d.error(
                        sloc,
                        format!("state '{sname}' has the name of a property, function, callback or id of {cname}, so `{sname}` could mean either; rename one of them"),
                    );
                }
            }

            let comp = &f.components[ci];
            let taken = made.iter().any(|p| p.name == pname) || comp.funcs.iter().any(|x| x.name == pname) || comp.callbacks.iter().any(|k| k.name == pname);
            let taken = self.find_prop(f, c, &pname).is_some() || taken;
            if taken {
                let m = if is_root {
                    format!("a component with states has a `state` of its own; rename what {cname} calls 'state'")
                } else {
                    format!("this StateGroup's state is {cname}'s '{pname}', which is taken; rename what already has that name")
                };
                self.d.error(at, m);
                continue;
            }
            // A bad name was reported above, so nothing is written; the machine is declared
            // anyway, so every use of `state` is not "unknown name 'state'" as well (S3-10).

            let mi = self.info().machines.len() as i32;
            let x = f.elem_mut(owner);
            for (v, st) in x.states.iter_mut().enumerate() {
                st.value = v as i32 + 1;
            }

            // `state` is the first state whose `when` holds, and otherwise what a handler last
            // assigned. Built as the expression it is, so its dependencies are found the way
            // any binding's are.
            let mut acc = Expr::new(ExprKind::Ident, at);
            acc.text = "state".into();
            acc.r#ref = Ref::StateSet;
            acc.prop_index = mi;
            for st in x.states.iter_mut().rev() {
                if !st.has_when {
                    continue;
                }
                let Some(when) = st.when.take() else { continue };
                let mut value = Expr::new(ExprKind::Ident, st.loc);
                value.text = st.name.clone();
                value.r#ref = Ref::EnumValue;
                let mut pick = Expr::new(ExprKind::Ternary, when.loc);
                pick.a.push(*when);
                pick.a.push(value);
                pick.a.push(acc);
                acc = pick;
            }
            let p = PropDecl { loc: at, name: pname, ty: Type::named(&x.state_enum), readonly: true, is_state: true, init: Some(Box::new(acc)), ..PropDecl::default() };
            let m = StateMachine {
                owner: Some(owner),
                enum_name: x.state_enum.clone(),
                prefix: if is_root { "dil_state".to_string() } else { format!("dil_{label}_state") },
                prop_index: (f.components[ci].props.len() + made.len()) as i32,
                set_slot: -1,
                ..StateMachine::default()
            };
            f.elem_mut(owner).machine = mi;
            self.info_mut().machines.push(m);
            made.push(p);
        }

        // Pushed together, and only then pointed at.
        f.components[ci].props.extend(made);
        let info = self.info_mut();
        for m in &mut info.machines {
            m.prop = Some(comp_prop(c, m.prop_index as usize));
            if m.owner == root {
                info.state_prop = m.prop;
            }
        }
        for mi in 0..self.info().machines.len() {
            self.machine_details(f, mi);
        }

        // What only means something next to states.
        for &e in &elements {
            let x = f.elem(e);
            if x.kind == "Transition"
                && x.view_role == 0
                && let Some(p) = x.parent
                && f.elem(p).machine < 0
            {
                self.d.error(x.loc, format!("a Transition moves between states, and '{}' has none", element_name(f.elem(p))));
            }
            if x.kind != "ScriptAction" {
                continue;
            }
            let mut inside = false;
            let mut up = x.parent;
            while let Some(u) = up
                && f.elem(u).attached_as == "animation"
            {
                inside = inside || f.elem(u).kind == "Transition";
                up = f.elem(u).parent;
            }
            if let Some(sn) = find_assignment(x, "scriptName")
                && sn.value.is_some()
                && !inside
            {
                self.d.error(sn.loc, "'scriptName' runs a StateChangeScript from a Transition; this ScriptAction is not in one");
            }
        }
    }

    /// What `extend` names, `state: "open"` on the owner, and the owner's transitions.
    fn machine_details(&mut self, f: &mut File, mi: usize) {
        let owner = self.info().machines[mi].owner.expect("a machine's owner");
        let find_state = |f: &File, n: &str| f.elem(owner).states.iter().position(|st| st.name == n);

        for si in 0..f.elem(owner).states.len() {
            let st = &f.elem(owner).states[si];
            if st.extends.is_empty() {
                continue;
            }
            match find_state(f, &st.extends) {
                None => self.d.error(st.extends_loc, format!("'{}' extends '{}', which is not one of these states", st.name, st.extends)),
                Some(b) if b == si => self.d.error(st.extends_loc, format!("'{}' cannot extend itself", st.name)),
                Some(b) => f.elem_mut(owner).states[si].base = Some(StateRef { elem: owner, index: b as u32 }),
            }
        }
        for si in 0..f.elem(owner).states.len() {
            let mut seen = BTreeSet::new();
            let mut x = Some(si);
            while let Some(i) = x {
                if !seen.insert(i) {
                    let st = &f.elem(owner).states[si];
                    self.d.error(st.extends_loc, format!("'{}' extends round in a circle", st.name));
                    f.elem_mut(owner).states[si].base = None;
                    break;
                }
                x = f.elem(owner).states[i].base.map(|b| b.index as usize);
            }
        }

        // `state: "open"`: where the machine starts.
        let is_group = f.elem(owner).kind == "StateGroup";
        let mut i = 0;
        while i < f.elem(owner).props.len() {
            let a = &f.elem(owner).props[i];
            if a.name != "state" {
                if is_group {
                    self.d.error(a.loc, "a StateGroup has states, transitions and state");
                }
                i += 1;
                continue;
            }
            let name = match a.value.as_deref() {
                Some(v) if v.kind == ExprKind::StringLit => {
                    if v.text.is_empty() {
                        "base".to_string()
                    } else {
                        v.text.clone()
                    }
                }
                Some(v) if v.kind == ExprKind::Ident => v.text.clone(),
                _ => String::new(),
            };
            let st = find_state(f, &name);
            if name.is_empty() || (name != "base" && st.is_none()) {
                self.d.error(a.loc, "'state' starts the states in one of them, written as its name, as in state: \"open\"");
            } else if st.is_some_and(|s| f.elem(owner).states[s].has_when) {
                self.d.error(a.loc, format!("'{name}' is active while its `when` holds, so nothing starts in it"));
            } else {
                self.info_mut().machines[mi].initial.push(name);
            }
            if !is_group {
                f.elem_mut(owner).props.remove(i);
                continue;
            }
            i += 1;
        }

        let x = f.elem(owner);
        let transitions: Vec<ElemId> = x.children.iter().copied().filter(|&ch| f.elem(ch).kind == "Transition" && f.elem(ch).view_role == 0).collect();
        let scripts = x.states.iter().any(|st| !st.scripts.is_empty());
        let m = &mut self.info_mut().machines[mi];
        m.transitions.extend(transitions);
        m.scripts = m.scripts || scripts;
    }

    /// A string that names one of a machine's states, written: "open", and "" for
    /// the base state. Turned into that enum value. (dilc 20931)
    pub fn state_literal(&mut self, f: &File, lit: &mut Expr, en: &Type) -> bool {
        let Some(id) = en.en.filter(|_| lit.kind == ExprKind::StringLit && en.kind == TypeKind::Enum && self.decl.state_enums.contains(&en.name)) else {
            return false;
        };
        let name = if lit.text.is_empty() { "base".to_string() } else { lit.text.clone() };
        if f.enums[id.idx()].items.iter().any(|it| it.name == name) {
            lit.kind = ExprKind::Ident;
            lit.text = name;
            lit.r#ref = Ref::EnumValue;
            lit.ty = en.clone();
            return true;
        }
        self.d.error(lit.loc, format!("\"{}\" is not one of these states", lit.text));
        lit.ty = en.clone();
        true
    }

    /// `state = muted`, `state = "muted"`, and `g.state = "on"` for a StateGroup, in a
    /// handler or a function only handlers call. (dilc 20953)
    pub fn state_assignment(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env, mi: i32) {
        let m = &self.info().machines[mi as usize];
        let (owner, mprop, enum_name) = (m.owner.expect("a machine's owner"), m.prop.expect("a machine's property"), m.enum_name.clone());
        let pname = prop_decl(f, mprop).name.clone();
        let example = f.elem(owner).states.iter().find(|st| !st.has_when).map(|st| st.name.clone());

        // `state = open ? base : open`: the same as the if/else that assigns each by name,
        // which is what it becomes (nested ones included).
        let v = s.value.as_deref_mut().expect("an assignment's value");
        if v.kind == ExprKind::Ternary && v.a.len() == 3 && s.target.is_some() {
            let t = s.target.as_deref().expect("checked");
            // `state = c ? "x" : state`: an arm that is the machine's own state keeps it
            // -- an empty branch (S3-13).
            let is_self = |arm: &Expr| {
                if arm.kind == ExprKind::Ident {
                    return arm.text == pname || (t.kind == ExprKind::Ident && arm.text == t.text);
                }
                arm.kind == ExprKind::Member
                    && t.kind == ExprKind::Member
                    && arm.text == t.text
                    && arm.a.len() == 1
                    && t.a.len() == 1
                    && arm.a[0].kind == ExprKind::Ident
                    && t.a[0].kind == ExprKind::Ident
                    && arm.a[0].text == t.a[0].text
            };
            let branch = |value: Expr| -> Block {
                if is_self(&value) {
                    return Block::new();
                }
                let mut st = Stmt::new(StmtKind::Assign, s.loc);
                st.op = s.op.clone();
                st.target = Some(Box::new(clone_expr(t)));
                st.value = Some(Box::new(value));
                vec![st]
            };
            let mut arms = std::mem::take(&mut v.a).into_iter();
            let cond = arms.next().expect("three");
            let yes = branch(arms.next().expect("three"));
            let no = branch(arms.next().expect("three"));
            s.kind = StmtKind::If;
            s.target = None;
            s.value = Some(Box::new(cond));
            s.body = yes;
            s.else_body = no;
            self.fncheck.next_if_ternary = true;
            self.stmt(f, s, env);
            return;
        }
        if v.kind == ExprKind::StringLit {
            v.op.clear();
            v.kind = ExprKind::Ident;
            if v.text.is_empty() {
                v.text = "base".into();
            }
        }
        if v.kind != ExprKind::Ident {
            let ex = example.as_deref().unwrap_or("base");
            self.d.error(v.loc, format!("assign a state by name, as in {pname} = \"{ex}\": dilc has to see which state it is to know it has no `when`"));
            return;
        }
        if v.text != "base" {
            // (the last state of the name, as dilc's loop keeps it)
            let st = f.elem(owner).states.iter().rev().find(|x| x.name == v.text);
            let Some(st) = st else {
                let comp = env.comp.expect("a component");
                let who = if f.components[comp.idx()].root == Some(owner) { f.components[comp.idx()].name.clone() } else { "this StateGroup".to_string() };
                self.d.error(v.loc, format!("{who} has no state '{}'", v.text));
                return;
            };
            if st.has_when {
                self.d.error(
                    v.loc,
                    format!("'{}' is active while its `when` holds, so it cannot be assigned; assign a state that has no `when`, or change what this one's `when` reads", v.text),
                );
                return;
            }
        }
        let Some(&en) = self.decl.enums.get(&enum_name) else { return };
        v.r#ref = Ref::EnumValue;
        v.ty = enum_type(f, en);
        s.tgt = Target::State;
        s.prop = Some(mprop);
        s.local = mi;
        self.wrote(env, &format!("assigns '{pname}'"));
    }

    /// The graphics work's property rule, wherever the write happens (dilc review pass 2,
    /// 2026-10-18): a shader with uniforms of its own lays them out over the same u[] slots,
    /// so u0..u7 written from a handler, a state or an animation silently wrote over the
    /// uniforms. (dilc 21055)
    pub fn effect_u_overwrite(&mut self, f: &mut File, el: ElemId, name: &str, loc: crate::diag::Loc) -> bool {
        let b = name.as_bytes();
        if b.len() != 2 || b[0] != b'u' || !(b'0'..=b'7').contains(&b[1]) {
            return false;
        }
        let Some(ki) = effect_kind_info(kind_of(f, f.elem(el))) else { return false };
        let Some(first) = ki.iface.uniforms.first() else { return false };
        self.d.error(loc, format!("a ShaderEffect reads either u0..u7 or uniforms of its own, not both: this shader declares '{}'", first.name));
        true
    }
}
