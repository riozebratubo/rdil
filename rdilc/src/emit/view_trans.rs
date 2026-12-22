//! A positioner's and a view's transitions (dil_emit.cpp's view_role cases): each is made
//! once as an animation of the component and handed to the runtime's ViewTransitioner,
//! which plays it for every item on its way.

use super::Emitter;
use crate::ast::{ElemId, Element, Expr};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

/// The setup call of a positioner's transitions, by the positioner's index.
const SETUP: u32 = 0x5C00_0000;

impl<'a> Emitter<'a> {
    /// The positioner a transition, or an animation inside one, belongs to.
    fn view_owner(&self, e: &Element) -> Option<ElemId> {
        if e.view_role != 0 { e.parent } else { e.view_top.and_then(|t| self.el(t).parent) }
    }

    /// The positioners whose transitions read ViewTransition.*.
    fn view_setups(&self, info: &Info) -> Vec<ElemId> {
        let mut out: Vec<ElemId> = Vec::new();
        for &id in &info.elements {
            let e = self.el(id);
            if e.props.iter().any(|a| a.per_item)
                && let Some(p) = self.view_owner(e)
                && self.el(p).motion_slot >= 0
                && !out.contains(&p)
            {
                out.push(p);
            }
        }
        out
    }

    /// A transition, handed to its positioner.
    pub(super) fn view_register(&self, o: &mut String, info: &Info, e: &Element) {
        let Some(pos_id) = e.parent.filter(|_| e.view_role != 0) else { return };
        let pos = self.el(pos_id);
        if pos.motion_slot < 0 {
            return;
        }
        let kind = match e.view_role {
            b'a' => 0,
            b'm' => 1,
            b'p' => 2,
            b'r' => 3,
            b'd' => 4,
            b'A' => 5,
            b'R' => 6,
            _ => 7,
        };
        let setup = if self.view_setups(info).contains(&pos_id) { format!("\n            dil_t.setup = Some(Fire {{ owner: self.owner, index: {} }});", SETUP + pos.index as u32) } else { String::new() };
        let _ = writeln!(o, "        {{\n            let dil_t = cx.tree.view_transitioner({});\n            dil_t.trans[{kind}] = Some({});\n            dil_t.moves[{kind}] = {};{setup}\n        }}", self.item(pos), self.item(e), e.view_moves);
    }

    /// An animation moving one of the item's five.
    pub(super) fn view_props(&self, o: &mut String, e: &Element) {
        let it = self.item(e);
        let props: Vec<String> = e.anim_props.iter().map(|r| format!("rdil_ui::view_transition::prop({})", r.view)).collect();
        let given = |n: &str| e.props.iter().any(|a| a.name == n && a.value.is_some());
        let _ = writeln!(o, "        cx.tree.anp({it}).set_props(&[{}]);\n        cx.tree.anp({it}).set_has({}, {});", props.join(", "), given("from"), given("to"));
    }

    /// A PropertyAction in a transition setting one of the five.
    pub(super) fn view_set(&self, e: &Element, which: i32, value: String) -> String {
        match self.view_owner(e) {
            Some(p) => format!("cx.tree.view_transition_set({}, {which}, ({value}) as f32);", self.item(self.el(p))),
            None => self.todo("a transition's PropertyAction with no positioner"),
        }
    }

    /// What reads ViewTransition, set for one item before its transition is played.
    pub(super) fn view_setup_fns(&self, o: &mut String, info: &'a Info) {
        for pos_id in self.view_setups(info) {
            let pos = self.el(pos_id);
            let _ = writeln!(o, "\n    /// Its transitions' values that read ViewTransition, for one item.\n    #[allow(unused_variables, clippy::all)]\n    fn vts{}(&mut self, cx: &mut Cx, c: &Ctx, dil_vt: &rdil_ui::view_transition::ViewTransitionInfo) {{", pos.index);
            for &id in &info.elements {
                let e = self.el(id);
                if self.view_owner(e) != Some(pos_id) {
                    continue;
                }
                for (ai, _) in e.props.iter().enumerate().filter(|(_, a)| a.per_item) {
                    let s = Slot { index: -1, elem: Some(id), assign: Some((id, ai as _)), ..Slot::default() };
                    match self.slot_stmt(&s, info) {
                        Some(st) => {
                            let _ = writeln!(o, "        {}", st.plain());
                        }
                        None => {
                            self.todo("a transition's value read of ViewTransition");
                        }
                    }
                }
            }
            let _ = writeln!(o, "    }}");
        }
    }

    pub(super) fn view_setup_arms(&self, o: &mut String, info: &Info) {
        for p in self.view_setups(info) {
            let n = self.el(p).index;
            let _ = writeln!(o, "                {} => {{ if let Args::ViewTransition(dil_vt) = args {{ let dil_vt = (**dil_vt).clone(); self.vts{n}(cx, c, &dil_vt); }} }}", SETUP + n as u32);
        }
    }

    /// The top of a frame: items on their way move on. A view moves its own.
    pub(super) fn view_steps(&self, o: &mut String, info: &Info, g: &str) {
        for &id in &info.elements {
            let e = self.el(id);
            if e.motion_slot < 0 || e.owning_repeat.is_some() || matches!(e.kind.as_str(), "ListView" | "GridView" | "TableView" | "TreeView" | "PathView") {
                continue;
            }
            let it = self.item(e);
            let _ = writeln!(o, "        if cx.tree.view_transition_step({it}, c.dt) {{\n            self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n            cx.tree.relayout({it});\n            moved = true;\n        }}", self.slot_id(&info.slots[e.motion_slot as usize], info));
        }
    }

    /// ViewTransition.index / destination / targetIndexes.
    pub(super) fn view_info(&self, e: &Expr) -> String {
        match e.ref_what {
            b'i' => "dil_vt.index".to_string(),
            b'd' => "rdil_ui::value_types::Point { x: dil_vt.x, y: dil_vt.y }".to_string(),
            _ => "(*dil_vt.targets).clone()".to_string(),
        }
    }
}
