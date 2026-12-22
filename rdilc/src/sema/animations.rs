//! Animation elements (dil_sema.cpp 19244..20160): behavior_shape(), behavior_type(),
//! animator_prop(), lower_animator(), behavior_as_animate(), animation_shape(),
//! view_targets(), anim_objects(), anim_names(), anim_ref(), animation_targets(),
//! action_value(), bezier_curve(), animation_method().

use super::affine::literal_number;
use super::assignment::instance_prop_at;
use super::cfmt::format_g_prec;
use super::did_you_mean::did_you_mean;
use super::element_tables::{find_spec, is_anim_group, is_animation, is_clip_radius, is_property_anim, takes_transform};
use super::elements::{element_name, instance_prop, kind_of, placement_spec, written_kind};
use super::env::Env;
use super::lookup::find_id;
use super::members::{comp_prop, prop_decl};
use super::read_element::needs_group;
use super::regexes::trimmed;
use super::run::Sema;
use super::tail::spec_type;
use super::Sink;
use crate::ast::*;
use crate::diag::Loc;

/// A value's kind as an animation moves it: 'r' real, 'i' int, 'c' colour, 's' else.
fn anim_type(k: TypeKind) -> u8 {
    match k {
        TypeKind::Real => b'r',
        TypeKind::Int => b'i',
        TypeKind::Color => b'c',
        _ => b's',
    }
}

/// Animator types: each moves one property of its target. Here each is a
/// RotationAnimation or a NumberAnimation of that property, and runs in fast frames when
/// it turns, scales or fades an item; XAnimator and YAnimator move what layout reads, so
/// they run as any animation does.
pub fn animator_prop(a: u8) -> &'static str {
    match a {
        b'r' => "rotation",
        b's' => "scale",
        b'o' => "opacity",
        b'x' => "x",
        _ => "y",
    }
}

/// The index of the first value-carrying assignment of `name` that a loop over all of them
/// would keep last (dilc's `if (a.name == n) p = &a;` over props with a value).
fn last_valued(e: &Element, name: &str) -> Option<usize> {
    e.props.iter().rposition(|a| a.value.is_some() && a.name == name)
}

impl Sema<'_> {
    /// `Behavior on x { <one animation> }`.
    pub fn behavior_shape(&mut self, f: &mut File, e: ElemId) {
        let x = f.elem(e);
        if x.on_prop.is_empty() {
            self.d.error(x.loc, "a Behavior is written on a property, as in Behavior on x { NumberAnimation { duration: 200 } }");
        }
        if x.parent.is_none_or(|p| f.elem(p).attached_as == "animation" || f.elem(p).attached_as == "behavior") {
            self.d.error(x.loc, "a Behavior is written inside the element whose property it moves");
        }
        if x.owning_repeat.is_some() {
            self.d.error(x.loc, "a Behavior cannot be written inside a repeated block yet; use `animate`, which can");
        }
        let mut count = 0;
        for &ch in &x.children {
            let c = f.elem(ch);
            if c.repeat || !is_animation(&c.kind) {
                let what = if c.repeat { "repeated block".to_string() } else { c.kind.clone() };
                self.d.error(c.loc, format!("a Behavior holds one animation, not a {what}"));
                continue;
            }
            count += 1;
            if count == 2 {
                self.d.error(c.loc, "a Behavior holds one animation; put several in a SequentialAnimation or a ParallelAnimation");
            }
            if !c.on_prop.is_empty() {
                self.d.error(c.on_loc, "the animation in a Behavior moves the Behavior's property; it is not written `on` one of its own");
            }
        }
        if count == 0 && x.children.is_empty() {
            self.d.error(x.loc, "a Behavior holds the animation it moves the property with, as in Behavior on x { NumberAnimation { duration: 200 } }");
        }
    }

    /// The type of what a Behavior moves, 0 when it names nothing -- which
    /// animations_and_states() reports.
    pub fn behavior_type(&mut self, f: &File, c: CompId, beh: ElemId) -> u8 {
        let b = f.elem(beh);
        let Some(on) = b.parent else { return 0 };
        let onx = f.elem(on);
        let is_root = f.components[c.idx()].root == Some(on);
        let lowered = onx.local_props.get(&b.on_prop);
        if is_root || lowered.is_some() {
            let n = if is_root { b.on_prop.clone() } else { lowered.expect("checked").clone() };
            if let Some(pi) = self.find_prop(f, c, &n) {
                return anim_type(f.components[c.idx()].props[pi].ty.kind);
            }
        }
        // An instance's own declared property (inst_anim()).
        if onx.instance_of.is_some()
            && let Some(ip) = instance_prop(f, onx, &b.on_prop)
        {
            return anim_type(ip.ty.kind);
        }
        let Some(spec) = find_spec(kind_of(f, onx), &b.on_prop) else { return 0 };
        if spec.sink == Sink::Size {
            return b'r';
        }
        anim_type(spec.ty)
    }

    pub fn lower_animator(&mut self, f: &mut File, e: ElemId) {
        const ANIMATORS: [(&str, u8); 5] = [("RotationAnimator", b'r'), ("ScaleAnimator", b's'), ("OpacityAnimator", b'o'), ("XAnimator", b'x'), ("YAnimator", b'y')];
        let x = f.elem_mut(e);
        if let Some(&(_, which)) = ANIMATORS.iter().find(|a| a.0 == x.kind) {
            x.spelled = x.kind.clone();
            x.kind = if which == b'r' { "RotationAnimation" } else { "NumberAnimation" }.into();
            x.animator = which;
        }
    }

    /// A Behavior whose one animation is a plain NumberAnimation or ColorAnimation -- a
    /// constant duration and easing and nothing else, on it or on the Behavior -- is the
    /// element's own `animate`: it becomes one, so the two spellings are the same code.
    /// False, touching nothing, otherwise.
    pub fn behavior_as_animate(&mut self, f: &mut File, beh: ElemId) -> bool {
        let b = f.elem(beh);
        if !b.props.is_empty() || !b.handlers.is_empty() || b.children.len() != 1 || b.on_prop.is_empty() || b.parent.is_none() {
            return false;
        }
        let anim = b.children[0];
        let an = f.elem(anim);
        if !matches!(an.kind.as_str(), "NumberAnimation" | "ColorAnimation" | "PropertyAnimation") || !an.handlers.is_empty() || !an.id.is_empty() || !an.children.is_empty() {
            return false;
        }
        let mut d = AnimateDecl { loc: b.loc, has_duration: true, ms: 250.0, ..AnimateDecl::default() }; // default
        let mut bezier_type = false;
        for a in &an.props {
            let Some(v) = a.value.as_deref() else { return false };
            // (dilc's number(): literal_number, or a negated one)
            let number = || literal_number(v).or_else(|| (v.kind == ExprKind::Unary && v.op == "-").then(|| literal_number(&v.a[0]).map(|n| -n)).flatten());
            match a.name.as_str() {
                "duration" => {
                    let unit = matches!(v.unit, Unit::None | Unit::Ms | Unit::Sec);
                    if v.kind != ExprKind::Number || !unit || v.num < 0.0 {
                        return false;
                    }
                    d.ms = if v.unit == Unit::Sec { v.num * 1000.0 } else { v.num };
                }
                "easing.type" => {
                    if v.kind != ExprKind::Member || v.a.len() != 1 || v.a[0].kind != ExprKind::Ident || v.a[0].text != "Easing" || !easing_name_known(&v.text) {
                        return false;
                    }
                    d.easing = v.text.clone();
                    bezier_type = v.text == "Bezier";
                }
                "easing.amplitude" if number().is_some() => d.amplitude = number().expect("checked"),
                "easing.period" if number().is_some() => d.period = number().expect("checked"),
                "easing.overshoot" if number().is_some() => d.overshoot = number().expect("checked"),
                "easing.bezierCurve" if v.kind == ExprKind::ListLit => {
                    for x in &v.a {
                        match literal_number(x) {
                            Some(p) if x.unit == Unit::None => d.points.push(p),
                            _ if x.kind == ExprKind::Unary && x.op == "-" && x.a[0].unit == Unit::None && literal_number(&x.a[0]).is_some() => {
                                d.points.push(-literal_number(&x.a[0]).expect("checked"))
                            }
                            _ => return false,
                        }
                    }
                }
                _ => return false,
            }
        }
        // A bezier only with its type and a whole curve; anything odd goes the long way,
        // where the animation's own checks say what is wrong.
        if bezier_type == d.points.is_empty() {
            return false;
        }
        let n = d.points.len();
        if bezier_type && (n < 6 || n % 6 != 0 || d.points[n - 1] != 1.0 || d.points[n - 2] != 1.0) {
            return false;
        }
        let path = b.on_prop.split('.').map(str::to_string).collect();
        d.targets.push(AnimTarget { loc: b.on_loc, path, ..AnimTarget::default() });
        let parent = b.parent.expect("checked");
        f.elem_mut(parent).animates.push(d);
        f.elem_mut(beh).pseudo = true;
        f.elem_mut(anim).pseudo = true;
        true
    }

    /// The animation at the top of `e`'s tree of animations.
    fn anim_top(f: &File, e: ElemId) -> ElemId {
        let mut top = e;
        while let Some(p) = f.elem(top).parent
            && f.elem(p).attached_as == "animation"
        {
            top = p;
        }
        top
    }

    /// What an animation element may hold, and where one may be written.
    pub fn animation_shape(&mut self, f: &mut File, e: ElemId) {
        let x = f.elem(e);
        let group = is_anim_group(&x.kind);
        for &ch in &x.children {
            let c = f.elem(ch);
            if c.repeat {
                self.d.error(c.loc, "an animation holds no repeated block");
                continue;
            }
            if !group {
                self.d.error(c.loc, format!("a {} holds nothing; SequentialAnimation and ParallelAnimation hold animations", x.kind));
            } else if !is_animation(&c.kind) {
                self.d.error(c.loc, format!("a {} holds animations, not a {}", x.kind, c.kind));
            }
        }
        if x.owning_repeat.is_some() {
            self.d.error(x.loc, "an animation cannot be written inside a repeated block yet; write it outside the block and name its target by id");
        }
        if !x.on_prop.is_empty()
            && let Some(p) = x.parent
            && f.elem(p).attached_as == "animation"
        {
            self.d.error(x.on_loc, format!("only the animation at the top is written `on` a property; this {} moves what the {} holding it does", x.kind, f.elem(p).kind));
        }
        if !x.on_prop.is_empty() && x.parent.is_none() {
            self.d.error(x.on_loc, "a component cannot be an animation");
        }

        let top = Self::anim_top(f, e);
        let tx = f.elem(top);
        let view = tx.kind == "Transition" && tx.view_role != 0;
        if (x.kind == "AnchorAnimation" || x.kind == "ParentAnimation") && (top == e || tx.kind != "Transition" || view) {
            self.d.error(
                x.loc,
                if x.kind == "AnchorAnimation" {
                    "an AnchorAnimation belongs in a state's Transition, where it moves what an AnchorChanges changes"
                } else {
                    "a ParentAnimation belongs in a state's Transition, where it moves what a ParentChange moves"
                },
            );
        }
        if !view {
            return;
        }
        if top != e {
            const PLAYABLE: [&str; 7] = ["NumberAnimation", "PropertyAnimation", "RotationAnimation", "PauseAnimation", "PropertyAction", "SequentialAnimation", "ParallelAnimation"];
            let ok = x.kind == "AnchorAnimation" || x.kind == "ParentAnimation" || PLAYABLE.contains(&x.kind.as_str()); // (the first two: said above)
            if !ok {
                self.d.error(
                    x.loc,
                    format!(
                        "a positioner's transition is played again from its start for each item it moves, so it holds NumberAnimation, PropertyAnimation, RotationAnimation, PauseAnimation, PropertyAction, SequentialAnimation and ParallelAnimation; not a {}",
                        x.kind
                    ),
                );
            }
        } else {
            for a in &x.props {
                if a.name == "from" || a.name == "to" || a.name == "reversible" {
                    self.d.error(a.loc, format!("a positioner's transition answers every item it moves; it has no '{}'", a.name));
                }
            }
        }
        if let Some(h) = x.handlers.first() {
            self.d.error(h.loc, "a positioner's transition is played again for each item and each frame, so nothing in it has handlers");
        }
    }

    /// What an animation in a positioner's transition moves: one of the item's x, y,
    /// opacity, scale and rotation, for whichever item it is played for. The arguments are
    /// indices of `e`'s assignments.
    #[allow(clippy::too_many_arguments)]
    fn view_targets(&mut self, f: &mut File, e: ElemId, top: ElemId, target: Option<usize>, targets: Option<usize>, property: Option<usize>, properties: Option<usize>, value: Option<usize>) {
        let x = f.elem(e);
        if let Some(t) = target.or(targets) {
            self.d.error(x.props[t].loc, "an animation in a positioner's transition moves the item being placed; it names no target");
        }
        let mut names = Vec::new();
        for i in [property, properties].into_iter().flatten() {
            let v = x.props[i].value.as_deref().expect("valued").clone();
            self.anim_names(&v, &mut names);
        }
        let at = property.or(properties).map_or(x.loc, |i| x.props[i].value.as_deref().expect("valued").loc);
        if names.is_empty() && property.is_none() && properties.is_none() {
            if x.kind == "PropertyAction" {
                self.d.error(x.loc, "a PropertyAction in a positioner's transition names what it sets, as in property: \"opacity\"");
                return;
            }
            if x.animator != 0 {
                names.push(animator_prop(x.animator).to_string());
            } else if x.kind == "RotationAnimation" {
                names.push("rotation".into());
            } else {
                names.push("x".into());
                names.push("y".into());
            }
        }
        const WHICH: [&str; 5] = ["x", "y", "opacity", "scale", "rotation"];
        for n in names {
            let Some(w) = WHICH.iter().position(|&k| k == n) else {
                self.d.error(at, format!("a positioner's transition moves an item's x, y, opacity, scale and rotation, not '{n}'"));
                continue;
            };
            f.elem_mut(e).anim_props.push(AnimRef { loc: at, name: n, ty: b'r', view: w as i32, ..AnimRef::default() });
            f.elem_mut(top).view_moves |= 1u32 << w;
        }
        let x = f.elem_mut(e);
        if x.kind == "PropertyAnimation" {
            x.spelled = "PropertyAnimation".into();
            x.kind = "NumberAnimation".into();
        }
        if x.kind == "PropertyAction" && value.is_none() {
            let loc = x.loc;
            self.d.error(loc, "a PropertyAction needs a value, as in value: 0");
        }
    }

    /// `target: box` or `targets: [a, b]`: the element each id names.
    pub fn anim_objects(&mut self, f: &File, c: CompId, anim: ElemId, v: &Expr, out: &mut Vec<ElemId>) {
        let comp = &f.components[c.idx()];
        let mut one = |s: &mut Sema, x: &Expr| {
            let mut found = None;
            if x.kind == ExprKind::Ident {
                let root = comp.root;
                if x.text == "parent" {
                    found = f.elem(anim).parent;
                    while let Some(p) = found
                        && f.elem(p).attached_as == "animation"
                    {
                        found = f.elem(p).parent;
                    }
                } else if x.text == comp.name || root.is_some_and(|r| f.elem(r).has_id(&x.text)) {
                    found = root;
                } else {
                    found = find_id(f, s.info(), &x.text, None);
                }
            }
            match found {
                Some(el) => out.push(el),
                None => s.d.error(x.loc, "an animation's target is an element named by its id, as in target: box"),
            }
        };
        if v.kind == ExprKind::ListLit {
            for x in &v.a {
                one(self, x);
            }
        } else {
            one(self, v);
        }
    }

    /// `property: "x"` or `properties: "x, y"`.
    fn anim_names(&mut self, v: &Expr, out: &mut Vec<String>) {
        if v.kind != ExprKind::StringLit {
            self.d.error(v.loc, "an animation's property is a name written as a string, as in property: \"x\" or properties: \"x, y\"");
            return;
        }
        for part in v.text.split(',') {
            let name = trimmed(part);
            if name.is_empty() {
                self.d.error(v.loc, format!("an empty property name in \"{}\"", v.text));
            } else {
                out.push(name.to_string());
            }
        }
    }

    /// One property `anim` moves, on `on`. Reports and gives None when there is no such
    /// property, or it is not something an animation can write.
    fn anim_ref(&mut self, f: &mut File, c: CompId, anim: ElemId, on: ElemId, name: &str, loc: Loc) -> Option<AnimRef> {
        let mut r = AnimRef { loc, name: name.into(), ..AnimRef::default() };
        let onx = f.elem(on);
        let who = element_name(onx);
        let action = f.elem(anim).kind == "PropertyAction";

        if onx.pseudo || onx.is_handler || !onx.attached_as.is_empty() {
            self.d.error(loc, format!("'{who}' is a {}, which has nothing an animation can move", written_kind(onx)));
            return None;
        }
        if onx.owning_repeat.is_some() {
            self.d.error(loc, format!("'{who}' is inside a repeated block, and there is one of it per copy; an animation cannot name it yet"));
            return None;
        }

        // The component's own property, on its root -- or one declared on a child element,
        // which lower_element_props() made the component's.
        let is_root = f.components[c.idx()].root == Some(on);
        let lowered = onx.local_props.get(name).cloned();
        if (is_root || lowered.is_some())
            && let Some(pi) = self.find_prop(f, c, if is_root { name } else { lowered.as_deref().expect("checked") })
        {
            let p = &f.components[c.idx()].props[pi];
            if p.is_alias {
                self.d.error(loc, format!("'{name}' is an alias; animate what it points at"));
                return None;
            }
            r.prop = Some(comp_prop(c, pi));
            r.ty = anim_type(p.ty.kind);
            if p.is_state {
                self.d.error(loc, "'state' is decided by the states; an animation cannot write it");
                return None;
            }
            return Some(r);
        }

        // An instance's declared property, through its setter.
        if let Some(ic) = onx.instance_of
            && let Some(pi) = instance_prop_at(f, on, name)
        {
            let ip = &f.components[ic.idx()].props[pi];
            if ip.is_alias || ip.readonly || ip.derived {
                let why = if ip.readonly {
                    ": it is readonly"
                } else if ip.derived {
                    ": it is computed inside it"
                } else {
                    ": it is an alias"
                };
                self.d.error(loc, format!("'{who}.{name}' cannot be written from outside {}{why}", f.components[ic.idx()].name));
                return None;
            }
            r.elem = Some(on);
            r.inst = Some(comp_prop(ic, pi));
            r.ty = anim_type(ip.ty.kind);
            return Some(r);
        }

        let kind = kind_of(f, onx).to_string();
        let Some(spec) = find_spec(&kind, name) else {
            let m = format!("'{who}' ({}) has no property '{name}'{}", written_kind(onx), did_you_mean(name, &self.element_prop_candidates(f, on)));
            self.d.error(loc, m);
            return None;
        };
        if let Some(ic) = onx.instance_of
            && !placement_spec(spec)
        {
            self.d.error(loc, format!("'{name}' is part of how {} draws itself; give it a property and animate that", f.components[ic.idx()].name));
            return None;
        }
        let sink_ok = spec.sink == Sink::Field || spec.sink == Sink::Size || (action && spec.sink == Sink::Accessor);
        if !sink_ok || spec.ty == TypeKind::List || spec.ty == TypeKind::Unknown {
            let what = if action { "set by a PropertyAction" } else { "animated" };
            self.d.error(loc, format!("'{who}.{name}' cannot be {what}"));
            return None;
        }
        // As a property line of it is refused: what is not drawn has no layer.
        if onx.instance_of.is_none() && !takes_transform(&kind) && (name.starts_with("layer.") || is_clip_radius(name)) {
            self.d.error(loc, format!("'{name}' belongs to an element that is drawn; a {} is not", written_kind(onx)));
            return None;
        }
        needs_group(f, on, name); // what moves a property writes it
        r.elem = Some(on);
        r.spec = Some(spec);
        r.ty = if spec.sink == Sink::Size { b'r' } else { anim_type(spec.ty) };

        // Readers of the property need a slot to depend on, even where the .dil folds its
        // value into the constructor.
        let at = f.elem(on).props.iter().position(|x| find_spec(&kind, &x.name).is_some_and(|xs| xs.field == spec.field));
        let at = match at {
            Some(i) => i,
            None => {
                f.elem_mut(on).props.push(Assignment::new(loc, spec.name, None));
                f.elem(on).props.len() - 1
            }
        };
        f.elem_mut(on).props[at].animated = true;
        Some(r)
    }

    /// Resolves what every animation element moves.
    pub fn animation_targets(&mut self, f: &mut File, c: CompId) {
        let elements = self.info().elements.clone();
        for &e in &elements {
            if f.elem(e).attached_as == "behavior" {
                self.behavior_as_animate(f, e);
            }
        }
        for &e in &elements {
            if f.elem(e).attached_as != "animation" || f.elem(e).pseudo {
                continue;
            }
            let x = f.elem(e);
            let moves = is_property_anim(&x.kind) || x.kind == "PropertyAction";
            if !moves && !x.on_prop.is_empty() && !is_anim_group(&x.kind) {
                self.d.error(x.on_loc, format!("a {} moves nothing, so it is not written `on` a property", x.kind));
            }
            let target = last_valued(x, "target");
            let targets = last_valued(x, "targets");
            let property = last_valued(x, "property");
            let properties = last_valued(x, "properties");
            let to = last_valued(x, "to");
            let value = last_valued(x, "value");
            let bezier = last_valued(x, "easing.bezierCurve");
            let easing = last_valued(x, "easing.type");
            let val = |i: usize| f.elem(e).props[i].value.as_deref().expect("valued");
            if let Some(b) = bezier
                && !easing.is_some_and(|i| val(i).kind == ExprKind::Member && val(i).text == "Bezier")
            {
                self.d.error(x.props[b].loc, "'easing.bezierCurve' is only used by Easing.Bezier; write easing.type: Easing.Bezier beside it");
            }

            // An Animator moves its own property: written `on` it, or of a target.
            let own = if x.animator != 0 { animator_prop(x.animator) } else { "" };
            // "an OpacityAnimator", "a ScaleAnimator".
            let an = if x.animator != 0 { format!("{}{}", if x.animator == b'o' { "an " } else { "a " }, x.spelled) } else { String::new() };
            if x.animator != 0 {
                if !x.on_prop.is_empty() && x.on_prop != own {
                    self.d.error(x.on_loc, format!("{an} moves {own}; write it `on {own}`"));
                }
                if let Some(p) = property.or(properties) {
                    self.d.error(x.props[p].loc, format!("{an} moves the {own} of its target; it takes no property"));
                }
            }

            let top = Self::anim_top(f, e);
            // In a positioner's transition: one of the item's five.
            if f.elem(top).kind == "Transition" && f.elem(top).view_role != 0 {
                if top != e {
                    f.elem_mut(e).view_top = Some(top);
                }
                if !f.elem(e).on_prop.is_empty() {
                    self.d.error(f.elem(e).on_loc, "an animation in a positioner's transition moves the item being placed; it is not written `on` a property");
                }
                if moves {
                    self.view_targets(f, e, top, target, targets, property, properties, value);
                }
                continue;
            }
            // In a Transition: what it names is matched against what the states change once
            // that is known. Only a target, a property and a `to` (or a PropertyAction's
            // value) make it move what it names itself.
            if f.elem(top).kind == "Transition" && top != e {
                f.elem_mut(e).in_transition = true;
                if !f.elem(e).on_prop.is_empty() {
                    self.d.error(f.elem(e).on_loc, "an animation in a Transition moves what the state change changes; it is not written `on` a property");
                }
                if !moves {
                    continue;
                }
                let mut objs = Vec::new();
                for i in [target, targets].into_iter().flatten() {
                    let v = f.elem(e).props[i].value.as_deref().expect("valued").clone();
                    self.anim_objects(f, c, e, &v, &mut objs);
                }
                let mut names = Vec::new();
                for i in [property, properties].into_iter().flatten() {
                    let v = f.elem(e).props[i].value.as_deref().expect("valued").clone();
                    self.anim_names(&v, &mut names);
                }
                let animator = f.elem(e).animator;
                if animator != 0 && property.is_none() && properties.is_none() {
                    names.push(own.to_string());
                }
                let x = f.elem_mut(e);
                x.trans_targets.extend(objs);
                x.trans_names.extend(names);
                let whole = target.or(targets).is_some() && (property.or(properties).is_some() || animator != 0) && if x.kind == "PropertyAction" { value.is_some() } else { to.is_some() };
                if !whole {
                    if x.kind == "PropertyAction"
                        && let Some(v) = value
                    {
                        let loc = x.props[v].loc;
                        self.d.error(loc, "a PropertyAction with a value names its target and property, as in target: badge; property: \"visible\"");
                    }
                    continue;
                }
            }
            if !moves {
                continue;
            }

            // The value source this is part of, if any: the animation itself, or the group
            // at the top holding it.
            let mut source = None;
            let mut sx = Some(e);
            while let Some(s) = sx
                && f.elem(s).attached_as == "animation"
            {
                if !f.elem(s).on_prop.is_empty() {
                    source = Some(s);
                }
                sx = f.elem(s).parent;
            }
            // The Behavior whose tree this is part of, if any.
            let behavior = f.elem(top).parent.filter(|&p| f.elem(p).attached_as == "behavior");
            let x = f.elem(e);
            if let Some(b) = behavior
                && x.animator != 0
                && f.elem(b).on_prop != own
            {
                self.d.error(x.loc, format!("{an} moves {own}, in a Behavior on {own}"));
            }
            if let Some(b) = behavior
                && target.is_none()
                && targets.is_none()
                && property.is_none()
                && properties.is_none()
            {
                let bon = f.elem(b).on_prop.clone();
                let ty = self.behavior_type(f, c, b);
                let (eloc, kind) = (x.loc, x.kind.clone());
                f.elem_mut(e).anim_props.push(AnimRef { loc: eloc, name: bon.clone(), behavior: Some(b), ty, ..AnimRef::default() });
                if ty == b's' {
                    self.d.error(eloc, format!("'{bon}' is not a number or a colour, so it does not move smoothly"));
                } else if ty == b'c' && kind != "ColorAnimation" && kind != "PropertyAnimation" {
                    self.d.error(eloc, format!("'{bon}' is a colour; move it with a ColorAnimation"));
                } else if (ty == b'r' || ty == b'i') && kind == "ColorAnimation" {
                    self.d.error(eloc, format!("'{bon}' is a number; a ColorAnimation moves colours, and a NumberAnimation numbers"));
                }
                if kind == "PropertyAnimation" {
                    let x = f.elem_mut(e);
                    x.spelled = "PropertyAnimation".into();
                    x.kind = if ty == b'c' { "ColorAnimation" } else { "NumberAnimation" }.into();
                }
                continue;
            }

            let mut objs = Vec::new();
            let mut names = Vec::new();
            for i in [target, targets].into_iter().flatten() {
                let v = f.elem(e).props[i].value.as_deref().expect("valued").clone();
                self.anim_objects(f, c, e, &v, &mut objs);
            }
            for i in [property, properties].into_iter().flatten() {
                let v = f.elem(e).props[i].value.as_deref().expect("valued").clone();
                self.anim_names(&v, &mut names);
            }
            let x = f.elem(e);
            if x.animator != 0 && source.is_none() && property.is_none() && properties.is_none() {
                names.push(own.to_string());
            }

            let mut at = x.loc;
            if let Some(src) = source {
                if let Some(i) = target.or(targets).or(property).or(properties) {
                    self.d.error(x.props[i].loc, "an animation written `on` a property moves that property; it takes no target or property of its own");
                    continue;
                }
                let Some(on) = f.elem(src).parent.filter(|&p| f.elem(p).attached_as != "animation") else {
                    continue; // animation_shape() said so
                };
                objs.push(on);
                names.push(f.elem(src).on_prop.clone());
                at = f.elem(src).on_loc;
            } else if objs.is_empty() || names.is_empty() {
                let (kind, spelled, loc) = (&x.kind, &x.spelled, x.loc);
                if x.animator != 0 && target.is_none() && targets.is_none() {
                    self.d.error(loc, format!("{an} needs a target, as in target: box, or write it `on {own}`, as in {spelled} on {own} {{ }}"));
                } else if target.is_none() && targets.is_none() && property.is_none() && properties.is_none() {
                    self.d.error(
                        loc,
                        format!("a {kind} needs to know what it moves: a target and a property, as in target: box; property: \"x\", or write it `on` a property, as in {kind} on x {{ }}"),
                    );
                } else if objs.is_empty() && (target.is_some() || targets.is_some()) {
                    // anim_objects() said why
                } else if objs.is_empty() {
                    self.d.error(loc, format!("a {kind} with a property needs a target too, as in target: box"));
                } else if property.is_none() && properties.is_none() {
                    self.d.error(loc, format!("a {kind} with a target needs a property too, as in property: \"x\""));
                }
                continue;
            } else if let Some(i) = property.or(properties) {
                at = x.props[i].value.as_deref().expect("valued").loc;
            }

            let mut ok = true;
            for &on in &objs {
                for n in &names {
                    match self.anim_ref(f, c, e, on, n, at) {
                        Some(r) => f.elem_mut(e).anim_props.push(r),
                        None => ok = false,
                    }
                }
            }
            if !ok {
                continue;
            }

            // What kind of value each is, against what the animation moves.
            let x = f.elem(e);
            let kind = x.kind.clone();
            let (mut colours, mut numbers) = (false, false);
            for r in &x.anim_props {
                colours = colours || r.ty == b'c';
                numbers = numbers || r.ty == b'r' || r.ty == b'i';
                if kind == "PropertyAction" {
                    continue;
                }
                let what = &r.name;
                if r.ty == b's' {
                    self.d.error(r.loc, format!("'{what}' is not a number or a colour, so it does not move smoothly; set it with a PropertyAction"));
                } else if kind == "ColorAnimation" && r.ty != b'c' {
                    self.d.error(r.loc, format!("'{what}' is a number; a ColorAnimation moves colours, and a NumberAnimation numbers"));
                } else if matches!(kind.as_str(), "NumberAnimation" | "RotationAnimation" | "SpringAnimation" | "SmoothedAnimation") && r.ty == b'c' {
                    self.d.error(r.loc, format!("'{what}' is a colour; move it with a ColorAnimation"));
                }
            }
            if kind == "PropertyAnimation" {
                if colours && numbers {
                    self.d.error(x.loc, "a PropertyAnimation moves one kind of value; these properties are colours and numbers both");
                }
                let x = f.elem_mut(e);
                x.spelled = "PropertyAnimation".into();
                x.kind = if colours { "ColorAnimation" } else { "NumberAnimation" }.into();
            }
            let x = f.elem(e);
            if kind == "PropertyAction" {
                if value.is_none() {
                    self.d.error(x.loc, "a PropertyAction needs a value, as in value: 0");
                }
                let kind_of_ref = |r: &AnimRef| {
                    if let Some(s) = r.spec {
                        s.ty
                    } else if let Some(i) = r.inst {
                        prop_decl(f, i).ty.kind
                    } else {
                        prop_decl(f, r.prop.expect("one of the three")).ty.kind
                    }
                };
                let first = &x.anim_props[0];
                let same = x.anim_props.iter().all(|r| r.ty == first.ty && kind_of_ref(r) == kind_of_ref(first));
                if !same {
                    self.d.error(x.loc, "a PropertyAction sets one value; these properties have different types");
                }
            } else if to.is_none() {
                self.d.error(x.loc, format!("a {} needs a `to`, which is where it goes", x.kind));
            }
        }
    }

    /// A PropertyAction's value, of the type its property takes.
    pub fn action_value(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) {
        let Some(r) = f.elem(e).anim_props.first() else {
            return; // animation_targets() said why
        };
        let want = if r.view >= 0 {
            Type::of(TypeKind::Real)
        } else if let Some(p) = r.prop {
            prop_decl(f, p).ty.clone()
        } else if let Some(i) = r.inst {
            prop_decl(f, i).ty.clone()
        } else if let Some(s) = r.spec {
            if s.sink == Sink::Size { Type::of(TypeKind::Real) } else { spec_type(f, s) }
        } else {
            Type::default()
        };
        let scope = self.scratch.scope(Vec::new());
        let body = self.scratch.body(Vec::new());
        let mut env = Env { comp: Some(c), info: true, elem: Some(e), body: Some(body), scope: Some(scope), ..Env::default() };
        let mut v = f.elem_mut(e).props[k].value.take().expect("checked");
        let got = self.check_assign(f, &mut v, &mut env, &want);
        self.require_assignable(f, &got, &want, v.loc, "'value'");
        self.reject_percent(&v);
        f.elem_mut(e).props[k].value = Some(v);
    }

    /// easing.bezierCurve: [x1, y1, x2, y2, x, y, ...], each segment's two control points and
    /// its end, the last of which is (1, 1).
    pub fn bezier_curve(&mut self, f: &mut File, e: ElemId, k: usize) {
        let v = f.elem(e).props[k].value.as_deref().expect("checked");
        let mut nums = Vec::new();
        let mut ok = v.kind == ExprKind::ListLit;
        if ok {
            for x in &v.a {
                match literal_number(x) {
                    Some(n) if x.unit == Unit::None => nums.push(n),
                    _ if x.kind == ExprKind::Unary && x.op == "-" && x.a[0].unit == Unit::None && literal_number(&x.a[0]).is_some() => {
                        nums.push(-literal_number(&x.a[0]).expect("checked"))
                    }
                    _ => ok = false,
                }
            }
        }
        let n = nums.len();
        if !ok || n < 6 || n % 6 != 0 {
            self.d.error(
                v.loc,
                "'easing.bezierCurve' takes a literal list of numbers, six for each segment -- two control points and its end -- as in [0.25, 0.1, 0.25, 1, 1, 1]",
            );
            return;
        }
        if nums[n - 2] != 1.0 || nums[n - 1] != 1.0 {
            self.d.error(v.loc, "'easing.bezierCurve' ends at 1, 1: its last two numbers");
            return;
        }
        let lit = nums.iter().map(|&x| format_g_prec(x, 9)).collect::<Vec<_>>().join(",");
        f.elem_mut(e).props[k].literal += &lit;
    }

    /// pulse.start() and the rest, from a handler.
    pub fn animation_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        const METHODS: [&str; 6] = ["start", "stop", "restart", "pause", "resume", "complete"];
        let known = METHODS.contains(&e.text.as_str());
        self.check_args(f, e, env, None);
        let unknown = |s: &mut Sema, e: &mut Expr, m: String| {
            s.d.error(e.loc, m);
            e.ty = Type::default();
            e.ty.clone()
        };
        let onx = f.elem(on);
        if !known {
            return unknown(self, e, format!("a {} has no method '{}'; it has start, stop, restart, pause, resume and complete", written_kind(onx), e.text));
        }
        let parent = onx.parent.map(|p| f.elem(p));
        if let Some(p) = parent
            && p.attached_as == "animation"
        {
            return unknown(self, e, format!("'{}' runs inside its {}; start and stop the animation at the top", element_name(onx), p.kind));
        }
        if onx.kind == "Transition" && onx.view_role != 0 {
            return unknown(self, e, "a positioner's transition runs when the positioner moves an item, not when it is told".into());
        }
        if onx.kind == "Transition" {
            return unknown(self, e, "a Transition runs when a state change picks it, not when it is told".into());
        }
        if parent.is_some_and(|p| p.attached_as == "behavior") {
            return unknown(self, e, format!("'{}' is a Behavior's, which runs it whenever the property changes", element_name(onx)));
        }
        if !e.a.is_empty() {
            self.d.error(e.loc, format!("'{}' takes no arguments", e.text));
        }
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        if env.fn_ >= 0 {
            let w = format!("calls '{}.{}()'", element_name(f.elem(on)), e.text);
            self.wrote(env, &w);
        } else if env.slot.is_some() {
            self.d.error(e.loc, "a binding cannot start or stop an animation; do it from a handler, or bind its `running`");
        }
        e.ty = Type::of(TypeKind::Void);
        e.ty.clone()
    }
}

