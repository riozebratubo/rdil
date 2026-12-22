//! Values that name elements, and element methods (dil_sema.cpp 22790..23100):
//! regex_assignment(), text_link_at_method(), text_input_method(), effect_source(),
//! mask_source(), keynav_assignment(), keynav_target(), can_take_focus().

use super::did_you_mean::did_you_mean;
use super::element_tables::{is_native_object, takes_transform};
use super::elements::{element_name, kind_of, written_kind};
use super::env::Env;
use super::lookup::find_id;
use super::methods::param;
use super::read_element::in_binding;
use super::regexes::compile_regex;
use super::run::Sema;
use crate::ast::*;

/// Whether an element is an item that focus can be on.
pub fn can_take_focus(f: &File, e: &Element) -> bool {
    let k = kind_of(f, e);
    !e.pseudo && !e.is_handler && e.attached_as.is_empty() && !e.repeat && !matches!(k, "Timer" | "Shortcut" | "Request" | "Query") && !is_native_object(k)
}

impl Sema<'_> {
    /// `parent`, the component's root by its name or its id, or an element by id as `e` sees
    /// it.
    fn named_element(&self, f: &File, c: CompId, e: ElemId, n: &str) -> Option<ElemId> {
        let comp = &f.components[c.idx()];
        let root = comp.root.expect("a checked component's root");
        if n == "parent" {
            f.elem(e).parent
        } else if n == comp.name || f.elem(root).has_id(n) {
            Some(root)
        } else {
            find_id(f, self.info(), n, Some(e))
        }
    }

    /// `regularExpression: /[0-9]{3}/`, or a plain string literal: compiled now.
    pub fn regex_assignment(&mut self, f: &mut File, e: ElemId, k: usize) {
        let v = f.elem(e).props[k].value.as_deref().expect("checked");
        if v.kind != ExprKind::StringLit {
            // The braces note only for a string that has them: anything else (a name, a call)
            // is simply not written literally.
            let tail = if v.kind == ExprKind::Interp {
                " -- a string cannot hold one with braces, since those interpolate"
            } else {
                "; it is compiled with the screen, so it cannot be computed"
            };
            self.d.error(v.loc, format!("'regularExpression' takes a pattern written literally, as in /[0-9]+/{tail}"));
            return;
        }
        let flags = v.op.strip_prefix('/').unwrap_or("");
        let mut icase = false;
        for fl in flags.chars() {
            if fl == 'i' {
                icase = true;
            } else {
                self.d.error(v.loc, format!("the flag '{fl}' is not supported; a pattern takes i, and is always matched against the whole text"));
                return;
            }
        }
        match compile_regex(&v.text, icase) {
            Ok(code) => f.elem_mut(e).props[k].literal = code,
            Err(why) => {
                let m = format!("/{}/: {why}", v.text);
                self.d.error(v.loc, m);
            }
        }
    }

    /// Text's linkAt(x, y): the address of the markup or Markdown link drawn there, "" on
    /// none -- as elsewhere. It reads where the text was painted, so only a handler may ask.
    pub fn text_link_at_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        let params = [param("x", Type::of(TypeKind::Real)), param("y", Type::of(TypeKind::Real))];
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'X';
        self.check_args(f, e, env, Some(&params));
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot call '{}.linkAt()'; it reads where the text was painted, so call it from a handler", element_name(f.elem(on))));
        }
        e.ty = Type::of(TypeKind::String);
        e.ty.clone()
    }

    /// A TextInput's methods, by name, with their arguments.
    pub fn text_input_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        use TypeKind as K;
        const METHODS: [(&str, K, usize, K, K, &str, &str); 13] = [
            ("selectAll", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("select", K::Void, 2, K::Int, K::Int, "start", "end"),
            ("deselect", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("cut", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("copy", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("paste", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("insert", K::Void, 2, K::Int, K::String, "position", "text"),
            ("remove", K::Void, 2, K::Int, K::Int, "start", "end"),
            ("undo", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("redo", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("clear", K::Void, 0, K::Unknown, K::Unknown, "", ""),
            ("positionAt", K::Int, 1, K::Real, K::Unknown, "x", ""),
            // Returns a rect: the type is set below.
            ("positionToRectangle", K::Unknown, 1, K::Int, K::Unknown, "pos", ""),
        ];
        let Some(&(mname, ret, count, t1, t2, n1, n2)) = METHODS.iter().rev().find(|m| m.0 == e.text) else {
            self.d.error(
                e.loc,
                format!(
                    "a TextInput has no method '{}'; it has selectAll, select, deselect, cut, copy, paste, insert, remove, undo, redo, clear, positionAt, positionToRectangle and forceActiveFocus",
                    e.text
                ),
            );
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        };
        // A TextEdit's positionAt takes a y as well.
        let xy = f.elem(on).kind == "TextEdit" && mname == "positionAt";
        let count = if xy { 2 } else { count };
        let types = [t1, if xy { K::Real } else { t2 }];
        let names = [n1, if xy { "y" } else { n2 }];
        let params: Vec<Param> = (0..count).map(|i| param(names[i], Type::of(types[i]))).collect();
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'X';
        self.check_args(f, e, env, Some(&params));
        // A function may call one, as it may a Timer's start(): what makes it a write is
        // recorded below, so a binding still cannot reach it through the function either.
        // positionAt only reads, but what it reads is where layout put the text, which no
        // binding can depend on.
        let call = format!("{}.{}()", element_name(f.elem(on)), e.text);
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot call '{call}'; call it from a handler"));
        } else if env.fn_ >= 0 {
            self.wrote(env, &format!("calls '{call}'"));
        }
        e.ty = if mname == "positionToRectangle" { self.struct_named(f, "rect") } else { Type::of(ret) };
        e.ty.clone()
    }

    /// What a ShaderEffect samples: an Image's picture, or an item drawn into a
    /// layer of its own -- named directly, or through a ShaderEffectSource, which may hide it
    /// where it is.
    pub fn effect_source(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) {
        let a = &f.elem(e).props[k];
        let v = a.value.as_deref().expect("checked");
        if v.kind != ExprKind::Ident {
            self.d.error(v.loc, format!("'{}' is a sampler2D in the shader: give it an Image's, an item's or a ShaderEffectSource's id", a.name));
            return;
        }
        let (vt, vloc) = (v.text.clone(), v.loc);
        let Some(mut t) = self.named_element(f, c, e, &vt) else {
            let m = format!("no element with id '{vt}'{}", did_you_mean(&vt, &self.id_candidates(f)));
            self.d.error(vloc, m);
            return;
        };
        let mut hide = false;
        if f.elem(t).kind == "ShaderEffectSource" {
            let mut item = None;
            for sa in &f.elem(t).props {
                if sa.name == "sourceItem"
                    && let Some(sv) = sa.value.as_deref().filter(|sv| sv.kind == ExprKind::Ident)
                {
                    item = find_id(f, self.info(), &sv.text, Some(t));
                }
                if sa.name == "hideSource"
                    && let Some(sv) = sa.value.as_deref()
                {
                    // Taken literally or refused: a bound value was silently dropped before
                    // (dilc review 2026-10-18).
                    if sv.kind != ExprKind::BoolLit {
                        self.d.error(sa.loc, "'hideSource' is written literally, true or false; it is wiring, not a binding");
                    } else {
                        hide = sv.bval;
                    }
                }
            }
            let Some(item) = item else {
                self.d.error(vloc, format!("ShaderEffectSource '{vt}' names no sourceItem it can find"));
                return;
            };
            t = item;
        }
        let tx = f.elem(t);
        if tx.owning_repeat.is_some() && tx.owning_repeat != f.elem(e).owning_repeat {
            self.d.error(vloc, format!("'{vt}' is inside a repeated block, so there is no one of it to sample"));
            return;
        }
        if kind_of(f, tx) != "Image" {
            if !takes_transform(kind_of(f, tx)) {
                self.d.error(vloc, format!("'{vt}' is a {}, which draws nothing to sample", written_kind(tx)));
                return;
            }
            // Sampling the very item the effect is drawn into feeds the effect its own output
            // -- refused the way maskSource refuses it (dilc review 2026-10-18).
            let mut p = Some(e);
            while let Some(x) = p {
                if x == t {
                    self.d.error(vloc, format!("'{vt}' holds this effect, which would then sample itself"));
                    return;
                }
                p = f.elem(x).parent;
            }
            f.elem_mut(t).has_layer = true; // drawn into a texture of its own
        }
        let a = &mut f.elem_mut(e).props[k];
        a.ref_target = Some(t);
        a.hide_source = hide;
    }

    /// layer.maskSource, a MultiEffect's maskSource and its source: an item's
    /// id, written literally. A mask is drawn into a layer of its own; a source is drawn by
    /// the MultiEffect. Neither may be what holds the effect.
    pub fn mask_source(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) {
        let a = &f.elem(e).props[k];
        let v = a.value.as_deref().expect("checked");
        if v.kind != ExprKind::Ident {
            self.d.error(v.loc, format!("'{}' takes an item's id, written literally", a.name));
            return;
        }
        let (vt, vloc, aname) = (v.text.clone(), v.loc, a.name.clone());
        let Some(t) = self.named_element(f, c, e, &vt) else {
            let m = format!("no element with id '{vt}'{}", did_you_mean(&vt, &self.id_candidates(f)));
            self.d.error(vloc, m);
            return;
        };
        let tx = f.elem(t);
        if tx.owning_repeat.is_some() && tx.owning_repeat != f.elem(e).owning_repeat {
            self.d.error(vloc, format!("'{vt}' is inside a repeated block, so there is no one of it to use"));
            return;
        }
        if !takes_transform(kind_of(f, tx)) {
            self.d.error(vloc, format!("'{vt}' is a {}, which draws nothing", written_kind(tx)));
            return;
        }
        let mut p = Some(e);
        while let Some(x) = p {
            if x == t {
                self.d.error(vloc, format!("'{vt}' holds this effect, which would then draw itself"));
                return;
            }
            p = f.elem(x).parent;
        }
        if aname != "source" {
            // drawn into a texture of its own (a ShaderEffectSource's: where hideSource leaves
            // it out)
            f.elem_mut(t).has_layer = true;
        }
        f.elem_mut(e).props[k].ref_target = Some(t);
    }

    /// `KeyNavigation.right: next`: parent, the component's root, or any element with an id
    /// -- not only a sibling, as an anchor must be -- but not one inside a repeated block
    /// the element is not in, which has no one copy to name.
    pub fn keynav_assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) {
        let (v, name) = {
            let a = &f.elem(e).props[k];
            (a.value.as_deref().expect("checked").clone(), a.name.clone())
        };
        let t = self.keynav_target(f, c, e, &v, &name);
        f.elem_mut(e).props[k].ref_target = t;
        // The way back, as KeyNavigation sets it: the target's opposite key comes here
        // unless the target writes that key itself (which emit looks at, once every
        // assignment is known).
        let Some(t) = t else { return };
        let Some(spec) = f.elem(e).props[k].spec else { return };
        if f.elem(t).owning_repeat != f.elem(e).owning_repeat {
            return; // (itself too)
        }
        let back = match spec.field {
            "left" => "right",
            "right" => "left",
            "up" => "down",
            "down" => "up",
            "tab" => "backtab",
            "backtab" => "tab",
            _ => return,
        };
        let tx = f.elem_mut(t);
        tx.implied_nav.push((back.to_string(), e));
        tx.has_keynav = true;
    }

    pub fn keynav_target(&mut self, f: &File, c: CompId, e: ElemId, v: &Expr, name: &str) -> Option<ElemId> {
        if v.kind != ExprKind::Ident {
            self.d.error(v.loc, format!("'{name}' takes an element's id, or parent, written literally"));
            return None;
        }
        let Some(t) = self.named_element(f, c, e, &v.text) else {
            let m = format!("no element with id '{}'{}", v.text, did_you_mean(&v.text, &self.id_candidates(f)));
            self.d.error(v.loc, m);
            return None;
        };
        let tx = f.elem(t);
        if !can_take_focus(f, tx) {
            self.d.error(v.loc, format!("'{}' is a {}, which cannot take focus", v.text, written_kind(tx)));
            return None;
        }
        if tx.owning_repeat.is_some() && tx.owning_repeat != f.elem(e).owning_repeat {
            self.d.error(v.loc, format!("'{}' is inside a repeated block, so there is no one of it to move focus to", v.text));
            return None;
        }
        Some(t)
    }
}
