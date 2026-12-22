//! A view over an ObjectModel (dil_emit.cpp's `delegate.make` for one): its rows are items
//! the component holds and never drops. They are made like any element and placed by
//! nothing until the view takes them.

use super::{Emitter, Info, views};
use crate::ast::Element;
use std::fmt::Write as _;

/// The tokens these views ask with, above the delegate blocks' own.
const OBJECT_VIEWS: u32 = views::VIEW_FIRE + 0x0080_0000;

impl<'a> Emitter<'a> {
    pub(super) fn object_views(&self, info: &Info) -> Vec<&'a Element> {
        info.elements.iter().map(|&el| self.el(el)).filter(|e| e.object_model.is_some()).collect()
    }

    /// The view told whom to ask. It counts for itself when it is first arranged.
    pub(super) fn object_wiring(&self, o: &mut String, e: &Element) {
        if e.object_model.is_none() {
            return;
        }
        if e.owning_repeat.is_some() {
            self.todo("a view over an ObjectModel in a repeated block");
            return;
        }
        let holder = if e.kind == "PathView" { "path_view_mut" } else { "list_view_mut" };
        let _ = writeln!(o, "        cx.tree.{holder}({}).expect(\"a view\").delegate.fire = Some(Fire {{ owner: self.owner, index: {} }});", self.item(e), OBJECT_VIEWS + e.index as u32);
    }

    pub(super) fn object_arms(&self, o: &mut String, info: &Info) {
        for e in self.object_views(info) {
            let Some(model) = e.object_model.map(|m| self.el(m)) else { continue };
            let rows: String = model.object_items.iter().enumerate().map(|(i, &k)| format!("{i} => Some(({i}, {})), ", self.item(self.el(k)))).collect();
            let _ = writeln!(
                o,
                "                {} => {{ if let Args::View(dil_call) = args {{ match &mut **dil_call {{ ViewCall::Count {{ out_rows }} => *out_rows = {}, ViewCall::Make {{ row, out }} => *out = match *row {{ {rows}_ => None }}, _ => {{}} }} }} }}",
                OBJECT_VIEWS + e.index as u32,
                model.object_items.len()
            );
        }
    }
}
