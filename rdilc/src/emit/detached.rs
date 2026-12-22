//! An Instantiator's blocks, whose copies are nobody's children (dil_emit.cpp's
//! dil_tick_detached_ and `active`), and a block's own handlers -- onItemAdded and
//! onItemRemoved, onObjectAdded and onObjectRemoved (block_events_run).
//!
//! So far: the handlers of any block outside a view; `active` over a number or a range.

use super::{Emitter, HandlerKind};
use crate::ast::{Element, Handler};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn is_detached(b: &Element) -> bool {
        b.detached && !b.in_view && !b.view_section && b.creatable.is_empty()
    }

    /// Whether `h` is the block `e`'s own: what it hears of its copies.
    pub(super) fn block_signal(e: &Element, h: &Handler) -> bool {
        e.repeat && h.kind == HandlerKind::Signal && matches!(h.name.as_str(), "onItemAdded" | "onObjectAdded" | "onItemRemoved" | "onObjectRemoved")
    }

    fn block_handler(b: &Element, added: bool) -> Option<&Handler> {
        b.handlers.iter().find(|h| Self::block_signal(b, h) && h.name.ends_with("Added") == added)
    }

    /// What is written of such a block; the rest is refused by name.
    pub(super) fn detached_gate(&self, b: &Element) {
        let hears = Self::block_handler(b, true).is_some() || Self::block_handler(b, false).is_some();
        if (hears || b.repeat_active.is_some()) && b.in_view {
            self.todo("a block's handlers or active in a view");
        }
    }

    /// The copies that came and went, until their handler runs.
    pub(super) fn block_event_members(&self, b: &Element, init: bool) -> String {
        let n = b.repeat_index;
        let mut o = String::new();
        for (added, name) in [(true, "added"), (false, "removed")] {
            if Self::block_handler(b, added).is_some() {
                let _ = if init { writeln!(o, "            rep{n}_{name}: Vec::new(),") } else { writeln!(o, "    rep{n}_{name}: Vec<i32>,") };
            }
        }
        o
    }

    /// In a block's resize, before a copy is dropped and after one is made: the number it
    /// had or has, kept for the handler.
    pub(super) fn block_event_queue(&self, b: &Element, vp: &str) -> (String, String) {
        let n = b.repeat_index;
        let sp = self.block_scope(b);
        // (the number is worked out first: the push borrows the scope the length is read of)
        let gone = Self::block_handler(b, false).map_or_else(String::new, |_| format!("            let dil_gone = from.wrapping_add({vp}.len() as i32 - 1);
            {sp}rep{n}_removed.push(dil_gone);
"));
        let came = Self::block_handler(b, true).map_or_else(String::new, |_| format!("            {sp}rep{n}_added.push(at);\n"));
        (gone, came)
    }

    /// The same for a block that follows a list: in rep<N>_apply, for the rows put in,
    /// the rows taken out, and all of them when it starts again.
    pub(super) fn apply_events(&self, b: &Element, vp: &str) -> (String, String, String) {
        let (n, sp) = (b.repeat_index, self.block_scope(b));
        let (added, removed) = (Self::block_handler(b, true).is_some(), Self::block_handler(b, false).is_some());
        let came = if added { format!("                        {sp}rep{n}_added.push(i);\n") } else { String::new() };
        let gone = if removed { format!("                    for dil_k in op.first..=op.last {{\n                        {sp}rep{n}_removed.push(dil_k);\n                    }}\n") } else { String::new() };
        let mut again = String::new();
        if removed {
            let _ = writeln!(again, "            for dil_k in (0..{vp}.len() as i32).rev() {{\n                {sp}rep{n}_removed.push(dil_k);\n            }}");
        }
        if added {
            let _ = writeln!(again, "            for dil_k in 0..rows {{\n                {sp}rep{n}_added.push(dil_k);\n            }}");
        }
        (came, gone, again)
    }

    /// What the generated build() runs after its recompute: removals first.
    pub(super) fn block_events(&self, blocks: &[&Element]) -> String {
        let mut o = String::new();
        for b in blocks {
            let n = b.repeat_index;
            for added in [false, true] {
                let Some(h) = Self::block_handler(b, added) else { continue };
                let name = if added { "added" } else { "removed" };
                // (onItemAdded and onObjectAdded are also handed what was made, if it is
                // still there)
                // (a block inside a block: every outer copy's, with its places)
                let sp = self.block_scope(b);
                let places = b.owning_repeat.map(|o| self.el(o)).map_or(String::new(), |o| format!("{}, k{}", self.outer_args(o), o.repeat_index));
                let item = match (added, b.children.first().map(|&k| self.el(k))) {
                    (true, Some(root)) if h.signal_of.is_some_and(|s| crate::sema::members::callback_decl(self.f, s).params.len() > 1) => {
                        self.copy_named(b, &format!("usize::try_from(dil_at).ok().and_then(|k| {sp}rep{n}.get(k)).map(|r| r.{})", self.view_root_field(root)))
                    }
                    _ => String::new(),
                };
                let (made, item) = if item.is_empty() { (String::new(), "") } else { (format!("                let dil_made = {item};\n"), ", dil_made") };
                let run = format!("        if !{sp}rep{n}_{name}.is_empty() {{\n            for dil_at in std::mem::take(&mut {sp}rep{n}_{name}) {{\n{made}                self.h{h}(cx, c, up{places}, dil_at{item});\n            }}\n            self.update(cx, c, up);\n        }}\n", h = h.index);
                if b.owning_repeat.is_some() {
                    o.push_str(&self.each_copy(b, "self.", &|_| run.clone()));
                } else {
                    o.push_str(&run);
                }
            }
        }
        o
    }

    /// Nobody's children, so nothing else ticks them.
    pub(super) fn detached_ticks(&self, blocks: &[&Element]) -> String {
        let mut o = String::new();
        for b in blocks.iter().filter(|b| Self::is_detached(b)) {
            let n = b.repeat_index;
            let Some(root) = b.children.first().map(|&k| self.el(k)) else { continue };
            let item = self.view_root_field(root);
            let sp = self.block_scope(b);
            let one = format!("        for k in 0..{sp}rep{n}.len() {{\n            let Some(dil_i) = {sp}rep{n}.get(k).map(|r| r.{item}) else {{ break }};\n            tick(cx, dil_i, c, &mut |cx, f, args| {{\n                self.dispatch(cx, c, f, args, &mut NoUp);\n            }});\n        }}\n");
            // one inside another block: every outer copy's
            if b.owning_repeat.is_some() {
                o.push_str(&self.each_copy(b, "self.", &|_| one.clone()));
            } else {
                o.push_str(&one);
            }
        }
        o
    }

    /// The condition of a switched block.
    pub(super) fn active_count_on(&self, b: &Element) -> String {
        b.repeat_active.as_deref().map_or("true".to_string(), |on| self.cond(on))
    }

    /// `active: x` of an Instantiator: no rows while it is off.
    pub(super) fn active_count(&self, b: &Element, count: String) -> String {
        match b.repeat_active.as_deref() {
            Some(on) => format!("if {} {{ {count} }} else {{ 0 }}", self.cond(on)),
            None => count,
        }
    }
}
