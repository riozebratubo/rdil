//! `transform: [ Translate, Scale, Rotation, Matrix4x4 ]` and `transformOrigin`
//! (dil_emit.cpp's `transform` wiring). A step is a value on the item it turns: its
//! element's name is that item's id, and its place in the list is its place among the
//! steps written.

use super::{Emitter, Ek};
use crate::ast::{Assignment, Element, Expr};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn is_step(e: &Element) -> bool {
        e.attached_as == "transform"
    }

    fn step_index(&self, e: &Element) -> usize {
        let Some(p) = e.parent.map(|p| self.el(p)) else { return 0 };
        p.children.iter().map(|&k| self.el(k)).filter(|k| Self::is_step(k)).position(|k| k.index == e.index).unwrap_or(0)
    }

    /// Each step as it is before anything is written to it, in the order written.
    pub(super) fn transforms_wiring(&self, o: &mut String, e: &Element) {
        if !Self::is_step(e) {
            return;
        }
        let step = match e.kind.as_str() {
            "Rotation" => "Rotation { ox: 0.0, oy: 0.0, angle: 0.0, axis: [0.0, 0.0, 1.0] }",
            "Scale" => "Scale { ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0 }",
            "Translate" => "Translate { dx: 0.0, dy: 0.0 }",
            _ => "Matrix4x4(Default::default())",
        };
        let _ = writeln!(o, "        cx.tree.n({}).transform.get_or_insert_with(Default::default).push(rdil_ui::TransformStep::{step});", self.item(e));
        // out of the plane it is drawn through a layer
        if e.kind == "Matrix4x4" || e.props.iter().any(|a| matches!(a.name.as_str(), "axis" | "axis.x" | "axis.y")) {
            let _ = writeln!(o, "        let _ = cx.tree.layer_mut({});", self.item(e));
        }
    }

    pub(super) fn transforms_place(&self, e: &Element, field: &str) -> Option<String> {
        if !Self::is_step(e) {
            return None;
        }
        // `axis.x` is the first of the axis's three
        let (field, at) = match field {
            "axis.x" => ("axis", "[0]"),
            "axis.y" => ("axis", "[1]"),
            "axis.z" => ("axis", "[2]"),
            other => (other, ""),
        };
        if field == "matrix" {
            let list = format!("cx.tree.n({}).transform.as_mut().expect(\"its steps\")[{}]", self.item(e), self.step_index(e));
            return Some(format!("(*match &mut {list} {{ rdil_ui::TransformStep::Matrix4x4(dil_m) => dil_m, _ => unreachable!() }})"));
        }
        let kind = e.kind.as_str();
        let list = format!("cx.tree.n({}).transform.as_mut().expect(\"its steps\")[{}]", self.item(e), self.step_index(e));
        Some(format!("(*match &mut {list} {{ rdil_ui::TransformStep::{kind} {{ {field}, .. }} => {field}, _ => unreachable!() }}){at}"))
    }

    /// A bound matrix, for coordinates in device pixels: (place, value).
    pub(super) fn transforms_slot(&self, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<(String, String)> {
        (spec.field == "matrix" && Self::is_step(e)).then(|| (self.place(e, spec.field), format!("({}) * c.scale", self.ex(v, k))))
    }

    /// A constant written as the element is made. True when it is dealt with here.
    pub(super) fn transforms_ctor(&self, o: &mut String, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        // a matrix's moves are lengths: flush() writes it, scaled
        if spec.field == "matrix" && Self::is_step(e) {
            if a.slot < 0 {
                self.todo("a Matrix4x4 step's matrix with no slot");
            }
            return true;
        }
        if spec.sink != Sink::OriginEnum {
            return false;
        }
        let word = if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() };
        let origin = match word {
            "topLeft" => "TopLeft",
            "top" => "Top",
            "topRight" => "TopRight",
            "left" => "Left",
            "right" => "Right",
            "bottomLeft" => "BottomLeft",
            "bottom" => "Bottom",
            "bottomRight" => "BottomRight",
            _ => "Center",
        };
        let _ = writeln!(o, "        {} = rdil_ui::TransformOrigin::{origin};", self.place(e, spec.field));
        true
    }
}
