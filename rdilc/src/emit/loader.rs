//! Loader (dil_emit.cpp's `kind_of_loader` parts), for rdil-ui's loader.rs. What its
//! sourceComponent can make is, by sema's lowering, one condition block a Component; the
//! Loader is told after the copies change whether it holds one.

use super::Emitter;
use crate::ast::Element;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn is_loader(e: &Element) -> bool {
        e.instance_of.is_none() && e.kind == "Loader"
    }

    /// For block `b` of a Loader: what its resize notes before it changes the copies, and
    /// what it says to the Loader after.
    pub(super) fn loader_status(&self, b: &Element) -> (String, String) {
        let Some(holder) = b.parent.map(|p| self.el(p)).filter(|h| Self::is_loader(h)) else { return (String::new(), String::new()) };
        let mut shown = String::from("0");
        for x in holder.children.iter().map(|&k| self.el(k)).filter(|x| x.repeat && !x.children.is_empty()) {
            let _ = write!(shown, " + {}.len()", self.vec_path(x));
        }
        let it = self.item(holder);
        let before = format!("        let dil_made = {}.len() < n;\n", self.vec_path(b));
        let after = format!("            let dil_shown = {shown};\n            cx.tree.set_loaded({it}, dil_shown > 0, dil_made);\n");
        (before, after)
    }
}
