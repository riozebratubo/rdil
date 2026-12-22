//! Animations of properties, and the element's own `animate` (dil_sema.cpp 21066..21445):
//! resolve_target(), animatable(), has_a_layer(), anim_for(), path_text(), inst_anim(),
//! animations_and_states(). (needs_group(), between them in dilc, is in read_element.rs.)

use super::assignment::instance_prop_at;
use super::declare::prop_candidates;
use super::did_you_mean::did_you_mean;
use super::element_tables::{find_spec, is_clip_radius, takes_transform};
use super::elements::{kind_of, placement_spec, written_kind};
use super::info::{AnimInfo, AnimRef};
use super::lookup::find_id;
use super::members::{comp_prop, prop_decl};
use super::read_element::needs_group;
use super::run::Sema;
use super::{Sink, SpecRef, same_field};
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;

pub fn path_text(path: &[String]) -> String {
    path.join(".")
}

/// What a property names: the element, its spec, or the component's property.
pub type Named = (Option<ElemId>, Option<SpecRef>, Option<PropRef>);

/// The line an animation declaration is written on.
pub fn anim_decl_loc(f: &File, r: AnimRef) -> Loc {
    match r {
        AnimRef::Own { elem, index } => f.elem(elem).animates[index as usize].loc,
        AnimRef::In { state, index } => f.elem(state.elem).states[state.index as usize].r#in[index as usize].loc,
        AnimRef::Out { state, index } => f.elem(state.elem).states[state.index as usize].out[index as usize].loc,
    }
}

impl Sema<'_> {
    /// What `path` names, seen from `on`: `width` and `border.width` on `on` itself, `glow`
    /// on the component, `band.color` on the element with that id. Reports and gives None
    /// when it names nothing.
    pub fn resolve_target(&mut self, f: &mut File, c: CompId, on: Option<ElemId>, path: &[String], loc: Loc) -> Option<Named> {
        let ci = c.idx();
        let whole = path_text(path);
        let mark = |f: &mut File, el: ElemId, n: &str| {
            if n.starts_with("anchors.") {
                f.elem_mut(el).has_anchors = true;
            }
            if n.starts_with("Layout.") {
                f.elem_mut(el).has_layout = true;
            }
        };
        if let Some(o) = on
            && let Some(ic) = f.elem(o).instance_of
        {
            // Where the instance is placed is its holder's business, not the component's --
            // anchors, x, opacity -- so a Behavior on one of those is written on the instance.
            if let Some(sp) = find_spec(kind_of(f, f.elem(o)), &whole).filter(|&sp| placement_spec(sp)) {
                mark(f, o, &whole);
                return Some((Some(o), Some(sp), None));
            }
            let n = &f.components[ic.idx()].name;
            self.d.error(loc, format!("this is a {n}; animate its properties inside {n}, where they are declared"));
            return None;
        }
        // Unqualified, or grouped: the element's own first...
        if let Some(o) = on.filter(|&o| !f.elem(o).pseudo)
            && let Some(sp) = find_spec(kind_of(f, f.elem(o)), &whole)
        {
            if self.effect_u_overwrite(f, o, &whole, loc) {
                return None;
            }
            mark(f, o, &whole);
            return Some((Some(o), Some(sp), None));
        }
        // ...then the component's: its own, or one declared on this element, which
        // lower_element_props() made the component's (n<k>_pos).
        if path.len() == 1 {
            if let Some(o) = on
                && let Some(lp) = f.elem(o).local_props.get(&whole).cloned()
                && let Some(pi) = self.find_prop(f, c, &lp)
            {
                return Some((None, None, Some(comp_prop(c, pi))));
            }
            if let Some(pi) = self.find_prop(f, c, &whole) {
                return Some((None, None, Some(comp_prop(c, pi))));
            }
            let m = format!("unknown property '{whole}'{}", did_you_mean(&whole, &prop_candidates(&f.components[ci])));
            self.d.error(loc, m);
            return None;
        }

        let mut target = find_id(f, self.info(), &path[0], None);
        if target.is_none() && path[0] == f.components[ci].name {
            target = f.components[ci].root;
        }
        let Some(target) = target else {
            let m = format!("no element with id '{}'{}", path[0], did_you_mean(&path[0], &self.id_candidates(f)));
            self.d.error(loc, m);
            return None;
        };
        let rest = path[1..].join(".");
        if let Some(ic) = f.elem(target).instance_of {
            let n = &f.components[ic.idx()].name;
            self.d.error(loc, format!("'{}' is a {n}; animate and change its properties inside {n}, where they are declared", path[0]));
            return None;
        }
        if let Some(sp) = find_spec(kind_of(f, f.elem(target)), &rest) {
            if self.effect_u_overwrite(f, target, &rest, loc) {
                return None;
            }
            mark(f, target, &rest);
            return Some((Some(target), Some(sp), None));
        }
        if f.components[ci].root == Some(target)
            && path.len() == 2
            && let Some(pi) = self.find_prop(f, c, &rest)
        {
            return Some((None, None, Some(comp_prop(c, pi))));
        }
        if path.len() == 2
            && let Some(lp) = f.elem(target).local_props.get(&rest).cloned()
            && let Some(pi) = self.find_prop(f, c, &lp)
        {
            return Some((None, None, Some(comp_prop(c, pi))));
        }
        let m = format!("'{}' has no property '{rest}'{}", path[0], did_you_mean(&rest, &self.element_prop_candidates(f, target)));
        self.d.error(loc, m);
        None
    }

    /// Only a real or a colour moves smoothly.
    pub fn animatable(&mut self, f: &File, loc: Loc, spec: Option<SpecRef>, prop: Option<PropRef>, name: &str) -> bool {
        if let Some(p) = prop {
            let p = prop_decl(f, p);
            if p.is_alias {
                self.d.error(loc, format!("'{name}' is an alias; animate what it points at"));
                return false;
            }
            if p.ty.kind != TypeKind::Real && p.ty.kind != TypeKind::Color {
                self.d.error(loc, format!("'{name}' is {}; DIL animates real and color properties", type_name(&p.ty)));
                return false;
            }
            return true;
        }
        let spec = spec.expect("a spec when there is no property");
        let sink_ok = spec.sink == Sink::Field || spec.sink == Sink::Size;
        let type_ok = spec.ty == TypeKind::Real || spec.ty == TypeKind::Color;
        if !sink_ok || !type_ok {
            self.d.error(loc, format!("'{name}' is {}; DIL animates real and color properties", type_name(&Type::of(spec.ty))));
            return false;
        }
        true
    }

    /// Whether `el` has the layer a layer.* or a clipRadius is kept in: what is not drawn (a
    /// Timer) has none, and a property line of it is refused (assignment()). An animation
    /// of one is refused the same way.
    pub fn has_a_layer(&mut self, f: &File, loc: Loc, el: Option<ElemId>, spec: Option<SpecRef>, shown: &str) -> bool {
        let (Some(el), Some(spec)) = (el, spec) else { return true };
        let x = f.elem(el);
        if spec.name.is_empty() || x.instance_of.is_some() || takes_transform(kind_of(f, x)) {
            return true;
        }
        if !spec.name.starts_with("layer.") && !is_clip_radius(spec.name) {
            return true;
        }
        self.d.error(loc, format!("'{shown}' belongs to an element that is drawn; a {} is not", written_kind(x)));
        false
    }

    /// The animation that moves this property, made on first mention.
    pub fn anim_for(&mut self, f: &mut File, el: Option<ElemId>, spec: Option<SpecRef>, prop: Option<PropRef>) -> i32 {
        for (i, a) in self.info().anims.iter().enumerate() {
            if a.inst.is_some() || a.prop != prop || a.elem != el {
                continue;
            }
            if prop.is_some() || same_field(a.spec.expect("an element's spec"), spec.expect("an element's spec")) {
                return i as i32;
            }
        }
        // What moves a property writes it.
        if let (Some(el), Some(spec)) = (el, spec)
            && !spec.name.is_empty()
        {
            needs_group(f, el, spec.name);
        }
        let var = match el {
            Some(el) => {
                let field: String = spec.expect("an element's spec").field.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' }).collect();
                format!("a_{}{field}_", f.elem(el).var)
            }
            None => format!("a_{}_", prop_decl(f, prop.expect("the component's property")).name),
        };
        let info = self.info_mut();
        info.anims.push(AnimInfo { elem: el, spec, prop, var, ..AnimInfo::default() });
        info.anims.len() as i32 - 1
    }

    /// `Slider { Behavior on value { ... } }`: an instance's declared property, animated by
    /// its holder through the instance's setter, (dilc review 2026-10-19).
    /// Answers the animation's index, -1 when it cannot be (said), or -2 when `name` is not
    /// one of the instance's properties.
    pub fn inst_anim(&mut self, f: &File, on: ElemId, name: &str, loc: Loc) -> i32 {
        let x = f.elem(on);
        let Some(ic) = x.instance_of else { return -2 };
        let Some(pi) = instance_prop_at(f, on, name) else { return -2 };
        let iname = &f.components[ic.idx()].name;
        let ip = &f.components[ic.idx()].props[pi];
        if ip.readonly || ip.derived || !ip.bind_native.is_empty() || ip.is_default || ip.is_state {
            let why = if ip.readonly {
                ": it is readonly"
            } else if ip.derived {
                ": it is computed inside it"
            } else {
                ""
            };
            self.d.error(loc, format!("'{name}' cannot be set from outside {iname}{why}, so there is nothing here to animate"));
            return -1;
        }
        if ip.ty.kind != TypeKind::Real && ip.ty.kind != TypeKind::Color {
            self.d.error(loc, format!("'{name}' is {}; DIL animates real and color properties", type_name(&ip.ty)));
            return -1;
        }
        if x.owning_repeat.is_some() {
            self.d.error(loc, format!("'{name}' is inside a repeated block, and there is one of it per copy; animate it inside {iname}"));
            return -1;
        }
        let r = comp_prop(ic, pi);
        if let Some(i) = self.info().anims.iter().position(|a| a.inst == Some(r) && a.elem == Some(on)) {
            return i as i32;
        }
        let var = format!("a_{}{}_", x.var, ip.name);
        let info = self.info_mut();
        info.anims.push(AnimInfo { elem: Some(on), inst: Some(r), var, ..AnimInfo::default() });
        info.anims.len() as i32 - 1
    }

    /// "'<name>' already has an animation, at line N", for the one that has it.
    fn already_animated(&mut self, f: &File, loc: Loc, name: &str, ai: usize) -> bool {
        let a = &self.info().anims[ai];
        let line = match (a.own, a.behavior) {
            (Some(own), _) => anim_decl_loc(f, own).line,
            (None, Some(b)) => f.elem(b).loc.line,
            (None, None) => return false,
        };
        self.d.error(loc, format!("'{name}' already has an animation, at line {line}"));
        true
    }

    pub fn animations_and_states(&mut self, f: &mut File, c: CompId) {
        // ---- each element's own `animate` ----
        for e in self.info().elements.clone() {
            for di in 0..f.elem(e).animates.len() {
                for ti in 0..f.elem(e).animates[di].targets.len() {
                    let (path, tloc) = {
                        let t = &f.elem(e).animates[di].targets[ti];
                        (t.path.clone(), t.loc)
                    };
                    let own = AnimRef::Own { elem: e, index: di as u32 };
                    if path.len() == 1 {
                        let ai = self.inst_anim(f, e, &path[0], tloc);
                        if ai != -2 {
                            if ai < 0 || self.already_animated(f, tloc, &path[0], ai as usize) {
                                continue;
                            }
                            let t = &mut f.elem_mut(e).animates[di].targets[ti];
                            t.elem = Some(e);
                            t.anim = ai;
                            self.info_mut().anims[ai as usize].own = Some(own);
                            continue;
                        }
                    }
                    let named = self.resolve_target(f, c, Some(e), &path, tloc);
                    let (el, spec, prop) = named.unwrap_or((None, None, None));
                    {
                        let t = &mut f.elem_mut(e).animates[di].targets[ti];
                        (t.elem, t.spec, t.prop) = (el, spec, prop);
                    }
                    if named.is_none() {
                        continue;
                    }
                    let name = path_text(&path);
                    if !self.animatable(f, tloc, spec, prop, &name) {
                        continue;
                    }
                    if let Some(el) = el
                        && el != e
                        && f.elem(el).owning_repeat.is_some()
                    {
                        self.d.error(tloc, format!("'{name}' is inside a repeated block, and there is one of it per copy; animate it from inside the block"));
                        continue;
                    }
                    if !self.has_a_layer(f, tloc, el, spec, &name) {
                        continue;
                    }
                    let ai = self.anim_for(f, el, spec, prop);
                    f.elem_mut(e).animates[di].targets[ti].anim = ai;
                    // A Behavior rewritten as `animate` says so by its own line.
                    if let Some(o) = self.info().anims[ai as usize].own {
                        let line = anim_decl_loc(f, o).line;
                        self.d.error(tloc, format!("'{name}' already has an animation, at line {line}"));
                        continue;
                    }
                    self.info_mut().anims[ai as usize].own = Some(own);
                }
            }
        }

        // ---- each Behavior moving its property through a tree ----
        for e in self.info().elements.clone() {
            let x = f.elem(e);
            if x.attached_as != "behavior" || x.pseudo || x.on_prop.is_empty() {
                continue;
            }
            let Some(parent) = x.parent else { continue };
            let (on_prop, on_loc) = (x.on_prop.clone(), x.on_loc);
            let path: Vec<String> = on_prop.split('.').map(str::to_string).collect();
            if path.len() == 1 {
                let ai = self.inst_anim(f, parent, &path[0], on_loc);
                if ai != -2 {
                    if ai < 0 || self.already_animated(f, on_loc, &on_prop, ai as usize) {
                        continue;
                    }
                    self.info_mut().anims[ai as usize].behavior = Some(e);
                    continue;
                }
            }
            let Some((el, spec, prop)) = self.resolve_target(f, c, Some(parent), &path, on_loc) else { continue };
            if !self.animatable(f, on_loc, spec, prop, &on_prop) || !self.has_a_layer(f, on_loc, el, spec, &on_prop) {
                continue;
            }
            let ai = self.anim_for(f, el, spec, prop) as usize;
            if self.already_animated(f, on_loc, &on_prop, ai) {
                continue;
            }
            self.info_mut().anims[ai].behavior = Some(e);
        }

        self.states_pass(f, c);
    }
}
