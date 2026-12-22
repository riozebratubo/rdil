//! Change handlers a poll runs (dilc's changed_calls): `on<Prop>Changed` on an instance
//! and on a built-in element's own, and a Flickable's started / ended edges. A watched
//! property of the component's own is run_changed()'s.

use super::Emitter;
use crate::ast::{Element, Handler, HandlerKind};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// Whether the handler is one a poll runs, written where that is emitted.
    pub(super) fn watched_poll(e: &Element, h: &Handler) -> bool {
        matches!(h.kind, HandlerKind::ElemChanged | HandlerKind::InstChanged) && h.param_names.is_empty() && !(e.owning_repeat.is_some() && e.pseudo)
    }

    /// Before the seen value is written: a handler runs for a change, not for the first
    /// look's re-read.
    pub(super) fn watch_differs(s: &Slot, seen: &str) -> String {
        if s.changed_handlers.is_empty() { String::new() } else { format!("            let dil_differs = dil_now != self.{seen};\n") }
    }

    /// The calls, once the new value is the one read.
    pub(super) fn watch_calls(&self, info: &Info, s: &Slot, seen: &str) -> String {
        if s.changed_handlers.is_empty() {
            return String::new();
        }
        let mut out = String::from("            if dil_differs {\n");
        for &hi in &s.changed_handlers {
            let h = info.elements.iter().flat_map(|&id| self.el(id).handlers.iter()).find(|h| h.index == hi);
            if h.is_some_and(|h| h.link_watch) {
                out.push_str(&self.link_watch_call(s, hi, seen));
                continue;
            }
            let edge = h.map_or(0, |h| h.edge);
            if edge == 0 || !s.is_poll {
                let _ = writeln!(out, "                self.h{hi}(cx, c, up);");
            } else {
                let not = if edge > 0 { "" } else { "!" };
                let _ = writeln!(out, "                if {not}self.{seen} {{\n                    self.h{hi}(cx, c, up);\n                }}");
            }
        }
        out.push_str("            }\n");
        out
    }
}
