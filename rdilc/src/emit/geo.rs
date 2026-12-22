//! What a binding that reads laid-out geometry depends on beyond its slots (dil_emit.cpp's
//! geo_watches, geo_seen_marks, geo_watch_checks): that the element was laid out at all,
//! and where. Compared once a frame, before anything recomputes, against what the readers
//! last saw.
//!
//! A copy's own too (dil_emit.cpp's geo_watches(info, scope), R18): what a copy's own
//! elements' geometry moves under the copy's own bindings -- a delegate's `width:
//! parent.width` on a column inside a row anchored to the delegate, which a resize of the
//! list moves (an app's profile rows, 2026-10-05). Each copy keeps what its readers last
//! saw in its row (`dil_geo<i>`) and compares it in poll_scroll, after the frame's layout.

use super::Emitter;
use crate::ast::{ElemId, Element};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

pub(super) struct GeoWatch {
    elem: ElemId,
    /// not the element's rect but that of what holds it now
    of_parent: bool,
    slots: Vec<i32>,
    pos: bool,
    size: bool,
}

impl<'a> Emitter<'a> {
    pub(super) fn geo_watches(&self, info: &Info) -> Vec<GeoWatch> {
        self.geo_watches_in(info, None)
    }

    /// The watches of a scope: the component's own (None), or a repeated block's copies'
    /// -- only the slots of the scope's own elements, reading the scope's own elements.
    pub(super) fn geo_watches_in(&self, info: &Info, scope: Option<ElemId>) -> Vec<GeoWatch> {
        let mut out: Vec<GeoWatch> = Vec::new();
        for sl in &info.slots {
            let by = sl.elem.and_then(|e| self.el(e).owning_repeat);
            if by != scope || (scope.is_some() && sl.elem.is_none()) {
                continue;
            }
            for r in &sl.geo_reads {
                let Some(elem) = r.elem else { continue };
                let e = self.el(elem);
                if e.owning_repeat != scope || e.pseudo || e.repeat || !matches!(r.what, b'x' | b'y' | b'w' | b'h') {
                    continue;
                }
                let at = out.iter().position(|w| w.elem == elem && w.of_parent == r.of_parent).unwrap_or_else(|| {
                    out.push(GeoWatch { elem, of_parent: r.of_parent, slots: Vec::new(), pos: false, size: false });
                    out.len() - 1
                });
                let w = &mut out[at];
                if !w.slots.contains(&sl.index) {
                    w.slots.push(sl.index);
                }
                if matches!(r.what, b'x' | b'y') {
                    w.pos = true;
                } else {
                    w.size = true;
                }
            }
        }
        out
    }

    /// The frame of what holds `e` now (DIL's parent_frame).
    pub(super) fn parent_frame(&self, e: &Element) -> String {
        // (the element a root in the overlay is written in stands for its parent)
        format!("cx.tree.parent_frame({})", self.item(e))
    }

    fn watched(&self, w: &GeoWatch) -> String {
        if w.of_parent { self.parent_frame(self.el(w.elem)) } else { format!("cx.tree.frame({})", self.item(self.el(w.elem))) }
    }

    pub(super) fn geo_fields(&self, o: &mut String, info: &Info) {
        for i in 0..self.geo_watches(info).len() {
            let _ = writeln!(o, "    /// the frame its readers last saw\n    dil_geo{i}: Rect,");
        }
    }

    pub(super) fn geo_inits(&self, o: &mut String, info: &Info) {
        for i in 0..self.geo_watches(info).len() {
            let _ = writeln!(o, "            dil_geo{i}: Default::default(),");
        }
    }

    /// What a slot notes as it runs: the frame each watch it belongs to has now. In a
    /// copy's (scope Some) the row's member is written `self.dil_cgeo<i>`, which the copy's
    /// recompute turns into its row's, as it does `self.dirty`.
    ///
    /// A watch has one "last saw" for all its readers, so the frame is noted only when
    /// every reader runs in this flush too. Otherwise a frame the watch has not seen is
    /// noted as unknown (NaN, never equal) and the next look marks every reader; the ones
    /// that did not run would keep the frame of before for good (DIL's geo_seen_marks: the
    /// calculator's settings sheet, 2026-12-13, 0 high after its overlay was shown).
    pub(super) fn geo_seen_marks(&self, info: &Info, s: &Slot, id: &str, g: &str, scope: Option<ElemId>) -> String {
        let mut out = String::new();
        let field = if scope.is_some() { "dil_cgeo" } else { "dil_geo" };
        for (i, w) in self.geo_watches_in(info, scope).iter().enumerate().filter(|(_, w)| w.slots.contains(&s.index)) {
            let f = self.watched(w);
            let sn = format!("self.{field}{i}");
            let size_of = Self::size_of_item(&f, w);
            if w.slots.len() == 1 {
                // its only reader
                if let Some(it) = &size_of {
                    let _ = writeln!(out, "                if self.dirty.test({g}::{id}) {{\n                    rdil_ui::generated::size_read(&cx.tree, {it}, true, &mut {sn});\n                }}");
                    continue;
                }
                let _ = writeln!(out, "                if self.dirty.test({g}::{id}) {{\n                    {sn} = {f};\n                }}");
                continue;
            }
            let all: Vec<String> =
                w.slots.iter().map(|&sj| format!("self.dirty.test({g}::{})", self.slot_id(&info.slots[sj as usize], info))).collect();
            if let Some(it) = &size_of {
                let _ = writeln!(out, "                if self.dirty.test({g}::{id}) {{\n                    rdil_ui::generated::size_read(&cx.tree, {it}, {}, &mut {sn});\n                }}", all.join(" && "));
                continue;
            }
            let mut moved = Vec::new();
            if w.pos {
                moved.push(format!("{f}.x != {sn}.x || {f}.y != {sn}.y"));
            }
            if w.size {
                moved.push(format!("{f}.w != {sn}.w || {f}.h != {sn}.h"));
            }
            let _ = writeln!(
                out,
                "                if self.dirty.test({g}::{id}) {{\n                    if {} {{\n                        {sn} = {f};\n                    }} else if {} {{\n                        {sn} = Rect::new(f32::NAN, f32::NAN, f32::NAN, f32::NAN);\n                    }}\n                }}",
                all.join(" && "),
                moved.join(" || ")
            );
        }
        out
    }

    /// A copy's row: what each of its watches' readers last saw.
    pub(super) fn copy_geo_fields(&self, o: &mut String, info: &Info, block: ElemId) {
        for i in 0..self.geo_watches_in(info, Some(block)).len() {
            let _ = writeln!(o, "    /// the frame its readers last saw (geo.rs)\n    dil_geo{i}: Rect,");
        }
    }

    pub(super) fn copy_geo_inits(&self, o: &mut String, info: &Info, block: ElemId) {
        for i in 0..self.geo_watches_in(info, Some(block)).len() {
            let _ = writeln!(o, "            dil_geo{i}: Default::default(),");
        }
    }

    /// In poll_scroll, after the frame's layout: each copy's watches, against its row (DIL's
    /// Rep::dil_poll_scroll_ geo_watch_checks, which say the copy moved).
    pub(super) fn copy_geo_checks(&self, o: &mut String, info: &Info, g: &str, blocks: &[ElemId]) {
        for &b in blocks {
            let ws = self.geo_watches_in(info, Some(b));
            let Some(first) = ws.first() else { continue };
            o.push_str(&self.each_copy(self.el(first.elem), "self.", &|p| {
                let mut out = String::new();
                for (i, w) in ws.iter().enumerate() {
                    let f = self.watched(w);
                    let mut cond = Vec::new();
                    if w.pos {
                        cond.push(format!("{f}.x != {p}dil_geo{i}.x || {f}.y != {p}dil_geo{i}.y"));
                    }
                    if w.size {
                        cond.push(format!("{f}.w != {p}dil_geo{i}.w || {f}.h != {p}dil_geo{i}.h"));
                    }
                    let _ = writeln!(out, "        if {} {{\n            {p}dil_geo{i} = {f};", cond.join(" || "));
                    for &si in &w.slots {
                        let _ = writeln!(out, "            {p}dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[si as usize], info));
                    }
                    out.push_str("            moved = true;\n        }\n");
                }
                out
            }));
        }
    }

    fn geo_cond(&self, i: usize, w: &GeoWatch) -> String {
        let f = self.watched(w);
        let mut cond = Vec::new();
        if w.pos {
            cond.push(format!("{f}.x != self.dil_geo{i}.x || {f}.y != self.dil_geo{i}.y"));
        }
        if w.size {
            cond.push(format!("{f}.w != self.dil_geo{i}.w || {f}.h != self.dil_geo{i}.h"));
        }
        cond.join(" || ")
    }

    /// Geometry the bindings read, as the last layout left it. Only what is read: a column
    /// scrolled in a Flickable moves, and what reads its height has nothing to recompute.
    pub(super) fn geo_watch_checks(&self, info: &Info, g: &str) -> String {
        let mut out = String::new();
        for (i, w) in self.geo_watches(info).iter().enumerate() {
            match Self::size_of_item(&self.watched(w), w) {
                Some(it) => { let _ = writeln!(out, "        if rdil_ui::generated::size_seen(&cx.tree, {it}, &mut self.dil_geo{i}) {{"); }
                None => { let _ = writeln!(out, "        if {} {{\n            self.dil_geo{i} = {};", self.geo_cond(i, w), self.watched(w)); }
            }
            for &si in &w.slots {
                let _ = writeln!(out, "            self.dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[si as usize], info));
            }
            out.push_str("        }\n");
        }
        out
    }

    fn size_of_item(watched: &str, w: &GeoWatch) -> Option<String> {
        if w.pos || !w.size { return None; }
        watched.strip_prefix("cx.tree.frame(")?.strip_suffix(')').map(str::to_string)
    }

    /// For geo_moved().
    pub(super) fn geo_watch_conds(&self, info: &Info) -> String {
        let mut out = String::new();
        for (i, w) in self.geo_watches(info).iter().enumerate() {
            let cond = Self::size_of_item(&self.watched(w), w).map_or_else(|| self.geo_cond(i, w), |it| format!("rdil_ui::generated::size_moved(&cx.tree, {it}, &self.dil_geo{i})"));
            let _ = writeln!(out, "        if {cond} {{\n            return true;\n        }}");
        }
        out
    }
}
