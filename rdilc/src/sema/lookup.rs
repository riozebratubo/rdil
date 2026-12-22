//! Finding a component's properties and an element by its id (dil_sema.cpp 29023..29254:
//! find_prop, with_id, find_id, id_here, element_ref, native_object_ref, in_template).

use super::element_tables::is_native_object;
use super::env::Env;
use super::info::Info;
use super::lower::id_generation;
use super::run::Sema;
use crate::ast::*;

/// Whether an element is inside a Component that is only a template.
pub fn in_template(f: &File, e: ElemId) -> bool {
    let mut p = f.elem(e).parent;
    while let Some(x) = p {
        if f.elem(x).kind == "Component" {
            return true;
        }
        p = f.elem(x).parent;
    }
    false
}

/// The elements that answer to `id`, in the component's order. Every name a binding or a
/// handler reads is looked up, and each look went through every element of the component:
/// with a few thousand elements, most of the analysis (review 2026-11-13e).
pub fn with_id(f: &File, info: &Info, id: &str) -> Vec<ElemId> {
    if info.by_id_size.get() != info.elements.len() || info.by_id_gen.get() != id_generation() {
        let mut by = info.by_id.borrow_mut();
        by.clear();
        for &e in &info.elements {
            let el = f.elem(e);
            if !el.id.is_empty() {
                by.entry(el.id.clone()).or_default().push(e);
            }
            for a in &el.id_aliases {
                if !a.is_empty() && *a != el.id {
                    let v = by.entry(a.clone()).or_default();
                    if v.last() != Some(&e) {
                        v.push(e);
                    }
                }
            }
        }
        info.by_id_size.set(info.elements.len());
        info.by_id_gen.set(id_generation());
    }
    info.by_id.borrow().get(id).cloned().unwrap_or_default()
}

/// The element with an id, as code at `from` sees it: the innermost block around `from`
/// first, then outwards to the component. Failing that, one in a block that is not around
/// `from`, for the caller to say why it cannot be used there.
pub fn find_id(f: &File, info: &Info, id: &str, from: Option<ElemId>) -> Option<ElemId> {
    if id.is_empty() {
        return None;
    }
    let named = with_id(f, info, id);
    if named.is_empty() {
        return None;
    }
    let mut r = from.and_then(|x| f.elem(x).owning_repeat);
    loop {
        for &e in &named {
            if f.elem(e).owning_repeat == r && f.elem(e).has_id(id) && !in_template(f, e) {
                return Some(e);
            }
        }
        let Some(rr) = r else { break };
        r = f.elem(rr).owning_repeat;
    }
    named.into_iter().find(|&e| f.elem(e).has_id(id) && !in_template(f, e))
}

impl Sema<'_> {
    /// `find_prop(c, n)`: the index of the component property `n` (prop_slot_of()).
    pub fn find_prop(&mut self, f: &File, c: CompId, n: &str) -> Option<usize> {
        self.prop_slot_of(c, &f.components[c.idx()], n)
    }

    /// find_id(*env.info, n, env.elem) when the Env has an Info.
    pub fn find_id_env(&self, f: &File, env: &Env, n: &str) -> Option<ElemId> {
        if !env.info {
            return None;
        }
        find_id(f, self.current_info.as_ref()?, n, env.elem)
    }

    /// Whether an element of the code's component has the id `n`. A global's initialiser
    /// has no component, and so no element (dilc review 2026-11-04h).
    pub fn id_here(&self, f: &File, env: &Env, n: &str) -> bool {
        self.find_id_env(f, env, n).is_some()
    }

    /// An element of this component as a value, which is how a navigation container is
    /// given a page: `stack.push(detail)`. It is worked out here, so what the generated
    /// code carries is the item's address and there is nothing to look up while running.
    pub fn element_ref(&mut self, f: &File, e: &mut Expr, env: &Env) -> Type {
        let Some(el) = self.find_id_env(f, env, &e.text) else {
            return Type::default(); // not an id at all: the ordinary reads have their say
        };
        if f.elem(el).owning_repeat.is_some() {
            self.d.error(e.loc, format!("'{}' is one element per copy of a repeated block, so it is not one element this can name", e.text));
            return Type::of(TypeKind::Element);
        }
        e.r#ref = Ref::ElemRef;
        e.ref_elem = Some(el);
        e.ty = Type::of(TypeKind::Element);
        e.ty.clone()
    }

    /// `model`, the id of a `native object` element, as a value: the object's pointer, of
    /// its native type. Unknown when the name is no such element.
    pub fn native_object_ref(&mut self, f: &File, e: &mut Expr, env: &Env) -> Type {
        let Some(el) = self.find_id_env(f, env, &e.text) else { return Type::default() };
        let x = f.elem(el);
        if x.instance_of.is_some() || !is_native_object(&x.kind) {
            return Type::default();
        }
        if x.owning_repeat.is_some() {
            self.d.error(e.loc, format!("'{}' is one object per copy of a repeated block, so it is not one object this can name", e.text));
            return Type::default();
        }
        if let Some(i) = f.native_types.iter().position(|d| d.object && d.name == x.kind) {
            let t = Type { kind: TypeKind::Native, name: f.native_types[i].name.clone(), nt: Some(NativeTypeId(i as u32)), ..Type::default() };
            e.r#ref = Ref::ElemRef;
            e.ref_elem = Some(el);
            e.ty = t.clone();
            return t;
        }
        Type::default()
    }
}
