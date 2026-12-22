//! Shape, ShapePath, the path elements, gradients and their stops (dil_emit.cpp's wiring of
//! `shapePath`, `pathStep`, `gradient` and `fillGradient`), for rdil-ui's shapes.rs.
//!
//! A ShapePath and each element of one are items. A gradient and its stops are values on
//! what they fill: their element's name is the owner's id, and their fields are reached
//! through it.

use super::Emitter;
use crate::ast::{Assignment, Element, Expr};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn is_path_step_elem(e: &Element) -> bool {
        e.instance_of.is_none() && crate::sema::element_tables::is_path_step(&e.kind)
    }

    fn is_shape_gradient(e: &Element) -> bool {
        e.attached_as == "fillGradient"
    }

    fn gradient_kind(kind: &str) -> &'static str {
        if kind.contains("Radial") {
            "Radial"
        } else if kind.contains("Conical") {
            "Conical"
        } else {
            "Linear"
        }
    }

    /// A LinearGradient, RadialGradient or ConicalGradient written as an item.
    fn is_gradient_item(e: &Element) -> bool {
        e.instance_of.is_none() && e.attached_as != "fillGradient" && matches!(e.kind.as_str(), "LinearGradient" | "RadialGradient" | "ConicalGradient")
    }

    /// What a value written inside an item is: no item of its own, named as the owner.
    pub(super) fn owner_alias(&self, e: &Element) -> String {
        e.parent.map(|p| self.el(p)).map_or_else(
            || self.todo(&format!("a {} that is in nothing", e.kind)),
            |p| if p.instance_of.is_some() { format!("{}_root", self.var(p)) } else { self.var(p) },
        )
    }

    pub(super) fn shapes_create(&self, e: &Element) -> Option<String> {
        if e.instance_of.is_some() {
            return None;
        }
        if Self::is_path_step_elem(e) {
            let kind = match e.kind.as_str() {
                "PathMove" => "Move",
                "PathLine" => "Line",
                "PathQuad" => "Quad",
                "PathCubic" => "Cubic",
                "PathArc" => "Arc",
                "PathSvg" => "Svg",
                "PathAngleArc" => "AngleArc",
                "PathRectangle" => "Rectangle",
                "PathPolyline" => "Polyline",
                "PathMultiline" => "Multiline",
                "PathCurve" => "Curve",
                _ => "Text",
            };
            return Some(format!("cx.tree.new_path_step(rdil_ui::shapes::StepKind::{kind})"));
        }
        if Self::is_shape_gradient(e) || e.attached_as == "gradient" || e.kind == "GradientStop" {
            return Some(self.owner_alias(e));
        }
        // a PathView's path and its marks are values in the view
        if e.attached_as == "path" || e.attached_as == "pathMark" && e.parent.is_some_and(|p| self.el(p).kind == "Path") {
            return Some(self.owner_alias(e));
        }
        // a PathPercent on a ShapePath is ignored
        if e.kind == "PathPercent" && e.parent.is_some_and(|p| self.el(p).kind == "ShapePath") {
            return Some(self.owner_alias(e));
        }
        Some(match e.kind.as_str() {
            "Shape" => "cx.tree.new_shape()".to_string(),
            "ShapePath" => "cx.tree.new_shape_path()".to_string(),
            "LinearGradient" | "RadialGradient" | "ConicalGradient" => format!("cx.tree.new_gradient_item(rdil_ui::shapes::GradientKind::{})", Self::gradient_kind(&e.kind)),
            _ => return None,
        })
    }

    /// The gradient `g` holds its stops in, as a place.
    fn gradient_of(&self, g: &Element) -> String {
        let it = self.item(g);
        if Self::is_shape_gradient(g) {
            return format!("cx.tree.shape_path_mut({it}).expect(\"a ShapePath\").fill_gradient.get_or_insert_with(Default::default)");
        }
        if g.parent.is_some_and(|p| Self::is_gradient_item(self.el(p))) {
            format!("cx.tree.gradient_item_mut({it}).expect(\"a gradient item\").gradient.get_or_insert_with(Default::default)")
        } else {
            format!("cx.tree.panel({it}).gradient.get_or_insert_with(Default::default)")
        }
    }

    /// Which of its gradient's stops `stop` is, in the order written.
    fn stop_index(&self, stop: &Element) -> usize {
        let Some(g) = stop.parent.map(|p| self.el(p)) else { return 0 };
        g.children.iter().map(|&k| self.el(k)).filter(|k| k.kind == "GradientStop").position(|k| k.index == stop.index).unwrap_or(0)
    }

    /// Puts each part where it belongs, in the order written, before any value is written.
    pub(super) fn shapes_wiring(&self, o: &mut String, e: &Element) {
        let Some(parent) = e.parent.map(|p| self.el(p)) else { return };
        match e.attached_as.as_str() {
            "shapePath" => {
                let _ = writeln!(o, "        cx.tree.add_shape_path({}, {});", self.item(parent), self.item(e));
            }
            "pathStep" => {
                if parent.kind == "Path" {
                    let _ = writeln!(o, "        cx.tree.pathv({}).path.entries.push(PathEntry::Step({}));", self.item(parent), self.item(e));
                } else {
                    let _ = writeln!(o, "        cx.tree.add_step({}, {});", self.item(parent), self.item(e));
                }
            }
            "fillGradient" => {
                let _ = writeln!(o, "        cx.tree.shape_path_mut({}).expect(\"a ShapePath\").fill_gradient = Some(rdil_ui::shapes::ShapeGradient {{ kind: rdil_ui::shapes::GradientKind::{}, ..Default::default() }});", self.item(e), Self::gradient_kind(&e.kind));
            }
            "gradient" => {
                let _ = writeln!(o, "        {};", self.gradient_of(e));
            }
            // a PathView's path: its elements and the marks between them, in the order
            // written
            "path" => {
                let _ = writeln!(o, "        cx.tree.pathv({}).path.attribute_count = {};", self.item(e), parent.path_attrs.len());
            }
            "pathMark" if parent.kind == "Path" => {
                let attribute = if e.kind == "PathAttribute" { e.path_attr } else { -1 };
                let _ = writeln!(o, "        cx.tree.pathv({}).path.entries.push(PathEntry::Mark(PathMark {{ attribute: {attribute}, value: 0.0 }}));", self.item(e));
            }
            _ => {}
        }
        if e.kind == "GradientStop" {
            let _ = writeln!(o, "        {}.stops.push(Default::default());", self.gradient_of(parent));
        }
    }

    pub(super) fn shapes_place(&self, e: &Element, field: &str) -> Option<String> {
        if e.instance_of.is_some() {
            return None;
        }
        let it = self.item(e);
        if e.kind == "GradientStop" {
            let g = e.parent.map(|p| self.el(p))?;
            return Some(format!("{}.stops[{}].{field}", self.gradient_of(g), self.stop_index(e)));
        }
        if Self::is_shape_gradient(e) || e.attached_as == "gradient" {
            return Some(format!("{}.{field}", self.gradient_of(e)));
        }
        if e.attached_as == "path" {
            return Some(format!("cx.tree.pathv({it}).path.{field}"));
        }
        if e.attached_as == "pathMark"
            && let Some(path) = e.parent.map(|p| self.el(p)).filter(|p| p.kind == "Path")
        {
            let at = path.children.iter().map(|&k| self.el(k)).filter(|k| k.attached_as == "pathMark").position(|k| k.index == e.index).unwrap_or(0);
            return Some(format!("cx.tree.pathv({it}).path.mark_mut({at}).{field}"));
        }
        if Self::is_path_step_elem(e) {
            return Some(format!("cx.tree.path_step_mut({it}).expect(\"a path element\").{field}"));
        }
        if e.kind == "ShapePath" {
            return Some(format!("cx.tree.shape_path_mut({it}).expect(\"a ShapePath\").{field}"));
        }
        // what every item has stays the node's
        if Self::is_gradient_item(e) && !super::NODE_FIELDS.contains(&field) && !field.contains("->") {
            return Some(format!("cx.tree.gradient_item_mut({it}).expect(\"a gradient item\").{field}"));
        }
        None
    }

    /// Whether a handler may write a property of this attached element.
    pub(super) fn shapes_writable(e: &Element) -> bool {
        matches!(e.attached_as.as_str(), "shapePath" | "pathStep" | "fillGradient" | "gradient" | "shaderEffect" | "transform") || e.kind == "GradientStop"
    }

    /// A constant written as the element is made. True when it is dealt with here.
    pub(super) fn shapes_ctor(&self, o: &mut String, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        let word = if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() };
        let line = match spec.sink {
            Sink::CapEnum => format!("{} = rdil_ui::shapes::Cap::{};", self.place(e, spec.field), match word { "Square" => "Square", "Round" => "Round", _ => "Flat" }),
            Sink::JoinEnum => format!("{} = rdil_ui::shapes::Join::{};", self.place(e, spec.field), match word { "Bevel" => "Bevel", "Round" => "Round", _ => "Miter" }),
            Sink::RuleEnum => format!("{} = rdil_ui::shapes::FillRule::{};", self.place(e, spec.field), if word == "Winding" { "Winding" } else { "OddEven" }),
            Sink::DashEnum => format!("{} = {};", self.place(e, "dashed"), word == "Dash"),
            Sink::SpreadEnum => format!("{} = rdil_ui::shapes::GradientSpread::{};", self.place(e, "spread"), match word { "Reflect" => "Reflect", "Repeat" => "Repeat", _ => "Pad" }),
            Sink::ContainsEnum => format!("cx.tree.shape_mut({}).expect(\"a Shape\").fill_contains = {};", self.item(e), word == "Fill"),
            Sink::RenderEnum if e.kind == "Shape" => format!("cx.tree.shape_mut({}).expect(\"a Shape\").curve_renderer = {};", self.item(e), a.literal == "CurveRenderer"),
            Sink::GradEnum => format!("{} = {}.0;", self.place(e, spec.field), a.literal),
            _ => return false,
        };
        let _ = writeln!(o, "        {line}");
        true
    }
}
