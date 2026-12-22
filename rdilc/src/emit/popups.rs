//! What is drawn above the screen (dil_emit.cpp's overlay half).
//!
//! `Popup`, `Dialog`, `Menu` and `ToolTip` are not elements of the compiler's: they are
//! controls, whose root says `overlay: true` and whose open() and close() are native
//! bodies over the runtime's popup (rdil_ui::popup). So what is the emitter's here is that
//! an element in the overlay is not added to its parent, and the two calls a root makes so
//! that what is open is placed and painted.

use super::Emitter;
use crate::ast::Element;

impl Emitter<'_> {
    /// Whether a child is added to its parent at all: one in the overlay is drawn by a
    /// popup instead, wherever on the screen that puts it.
    pub(super) fn placed_by_parent(ch: &Element) -> bool {
        !ch.overlay
    }

    /// One in the overlay is not added, but it remembers where it was written: a menu
    /// written in a button opens under that button (dilc's `dil_overlay_parent_ = &...`).
    /// `e` is the element `child` is a child of.
    pub(super) fn overlay_parent_line(&self, o: &mut String, e: &Element, child: &Element) {
        use std::fmt::Write as _;
        if child.instance_of.is_none() {
            return;
        }
        let at = child.overlay_written_in.map_or(e, |w| self.el(w));
        let _ = writeln!(o, "        cx.tree.set_overlay_parent({}, Some({}));", self.item(child), self.item(at));
    }
}
