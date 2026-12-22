//! When a bound write is marked only if the value changed. dilc decides by the shape of the
//! C++ it wrote (write_then_mark()): one plain `a.b = expr;` is tested with set_changed, one
//! `a.set_x(expr);` with same_value, and anything with a `;` inside (a lambda), or written
//! into an array element, is marked every time. The same is kept here, from the .dil.

use super::{Emitter, Ek, SlotStmt};
use crate::ast::{Element, Expr, Ref, TypeKind};
use crate::sema::info::{Info, Slot};
use crate::sema::{PropSpec, Sink};

impl Emitter<'_> {
    /// A statement dilc could not have split is written, and left to mark every time.
    pub(super) fn as_dilc_splits(&self, s: &Slot, st: SlotStmt) -> SlotStmt {
        let Some((ae, ai)) = s.assign else { return st };
        let a = &self.el(ae).props[ai as usize];
        let (Some(spec), Some(value)) = (a.spec, a.value.as_deref()) else { return st };
        // an array element (a shader's number), or a C++ expression with statements in it:
        // a string made of something else, an enum worked out from a number
        let unsplit = spec.field.contains('[')
            || Self::cxx_has_statements(value)
            || self.reads_display(value)
            || (spec.ty == TypeKind::String && value.ty.kind != TypeKind::String)
            || (a.enum_expr && value.ty.kind != TypeKind::String);
        if !unsplit {
            return st;
        }
        match st {
            SlotStmt::Write(..) | SlotStmt::Call(..) => SlotStmt::Whole(st.plain()),
            other => other,
        }
    }

    /// `display` of a model's rows is a lambda in dilc: the value put into a string.
    fn reads_display(&self, e: &Expr) -> bool {
        let here = e.r#ref == Ref::TableCell && e.ref_what == b'd' && e.ref_elem.is_some_and(|b| !matches!(self.el(b).model_kind, b'i' | b'r'));
        here || e.a.iter().any(|x| self.reads_display(x))
    }

    /// Whether the state override a slot writes is an element's own property: what else it
    /// can be (an instance's, the component's) marks in its own recompute.
    pub(super) fn override_marks(&self, s: &Slot, info: &Info) -> bool {
        usize::try_from(s.state_ov).ok().and_then(|i| info.overrides.get(i)).is_none_or(|ov| ov.elem.is_some() && ov.spec.is_some())
    }

    /// The setters dilc guards with their getters, which are calls here too: a Shortcut's
    /// sequences, an editor's text, an animation's running and paused.
    pub(super) fn guarded_call(&self, e: &Element, name: &str, spec: &PropSpec, v: &Expr, k: Ek) -> Option<SlotStmt> {
        if spec.sink != Sink::Accessor || e.instance_of.is_some() {
            return None;
        }
        let it = self.item(e);
        let (read, write) = if e.kind == "Shortcut" && name == "sequence" {
            (format!("cx.tree.sc({it}).sequence_text()"), format!("cx.tree.sc({it}).set_sequence_text(&dil_v)"))
        } else if e.kind == "Shortcut" && name == "sequences" {
            (format!("cx.tree.sc({it}).sequence_list()"), format!("cx.tree.sc({it}).set_sequence_list(&dil_v)"))
        } else if matches!(e.kind.as_str(), "TextInput" | "TextEdit") && spec.field == "text()" {
            (format!("cx.tree.text_input({it}).map_or(\"\", |dil_t| dil_t.text())"), format!("cx.tree.text_input_do({it}, |dil_t| dil_t.set_text(&dil_v))"))
        } else if Self::is_anim_elem(e) && matches!(spec.field, "running()" | "paused()") {
            let what = spec.field.trim_end_matches("()");
            (format!("cx.tree.anim_{what}({it})"), format!("cx.tree.anim_set_{what}({it}, dil_v)"))
        } else {
            return None;
        };
        Some(SlotStmt::Call(read, write, self.ex(v, k)))
    }
}
