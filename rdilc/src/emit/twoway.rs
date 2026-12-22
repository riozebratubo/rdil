//! `<=>` (dil_emit.cpp's link_pushed, link_watch_of, any_twoway_first). Sema lowers the link
//! to a binding one way and a watch the other; what is emitted here is how the watch passes
//! over the value the binding itself gave, and how a linked property starts.

use super::{Ek, Emitter};
use crate::ast::{Assignment, Component, Element, Handler, TypeKind};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// A poll of an instance's property, which a binding of the link may also be giving.
    fn link_pushed(&self, s: &Slot) -> bool {
        s.is_poll && s.through_base.is_none() && s.poll_spec.is_none() && s.poll_prop.is_some_and(|p| crate::sema::members::prop_decl(self.f, p).ty.kind != TypeKind::List)
    }

    fn handler_of(&self, info: &Info, index: i32) -> Option<&'a Handler> {
        info.elements.iter().flat_map(|&id| self.el(id).handlers.iter()).find(|h| h.index == index)
    }

    /// Every (watch, type) a component keeps a pushed value for.
    pub(super) fn pushed(&self, info: &Info) -> Vec<(i32, String, &'a Element)> {
        let mut out = Vec::new();
        for s in info.slots.iter().filter(|s| self.link_pushed(s)) {
            let Some(p) = s.poll_prop else { continue };
            for &hi in &s.changed_handlers {
                if self.handler_of(info, hi).is_some_and(|h| h.link_watch)
                    && let Some(on) = s.elem
                {
                    out.push((hi, self.rust_type(&crate::sema::members::prop_decl(self.f, p).ty), self.el(on)));
                }
            }
        }
        out
    }

    /// The watch of the link `a` is one side of, on `e`.
    pub(super) fn link_watch_of(&self, info: &Info, e: &Element, a: &Assignment) -> Option<i32> {
        let ip = a.inst_prop.filter(|_| a.twoway)?;
        e.handlers
            .iter()
            .filter(|h| h.link_watch && h.inst_prop == Some(ip))
            .find(|h| info.slots.iter().any(|s| s.elem.is_some_and(|x| std::ptr::eq(self.el(x), e)) && self.link_pushed(s) && s.poll_prop == Some(ip) && s.changed_handlers.contains(&h.index)))
            .map(|h| h.index)
    }

    pub(super) fn twoway_fields(&self, o: &mut String, info: &Info, c: &Component) {
        for (hi, ty, _) in self.pushed(info).into_iter().filter(|x| x.2.owning_repeat.is_none()) {
            let _ = writeln!(o, "    /// what the link's binding last gave: its watch passes over exactly that\n    dil_pushed{hi}: Option<{ty}>,");
        }
        if c.props.iter().any(|p| p.twoway.is_some() && p.twoway_first) {
            let _ = writeln!(o, "    dil_linked: bool,");
        }
    }

    pub(super) fn twoway_inits(&self, o: &mut String, info: &Info, c: &Component) {
        for (hi, _, _) in self.pushed(info).into_iter().filter(|x| x.2.owning_repeat.is_none()) {
            let _ = writeln!(o, "            dil_pushed{hi}: None,");
        }
        if c.props.iter().any(|p| p.twoway.is_some() && p.twoway_first) {
            let _ = writeln!(o, "            dil_linked: false,");
        }
    }

    /// `property T p <=> <id>.w`: p starts as w is, before the first recompute gives w the
    /// value of p.
    pub(super) fn twoway_first(&self, info: &Info, c: &Component, g: &str) -> String {
        let mut out = String::new();
        for p in c.props.iter().filter(|p| p.twoway_first) {
            let Some(from) = p.twoway.as_deref() else { continue };
            let _ = writeln!(out, "            self.{} = {};", self.prop_field(&p.name), self.as_type(from, &p.ty, Ek::default()));
            if p.slot >= 0 {
                let _ = writeln!(out, "            self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[p.slot as usize], info));
            }
        }
        if out.is_empty() {
            return out;
        }
        format!("        if !self.dil_linked {{\n            self.dil_linked = true;\n{out}        }}\n")
    }

    /// The watch's call, skipped when what the poll read is what the binding gave.
    pub(super) fn link_watch_call(&self, s: &Slot, hi: i32, seen: &str) -> String {
        if !self.link_pushed(s) {
            return format!("                self.h{hi}(cx, c, up);\n");
        }
        format!("                if self.dil_pushed{hi}.take().as_ref() != Some(&self.{seen}) {{\n                    self.h{hi}(cx, c, up);\n                }}\n")
    }
}
