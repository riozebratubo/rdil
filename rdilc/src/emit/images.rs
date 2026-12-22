//! BorderImage and AnimatedImage (dil_emit.cpp's), which in rdil are Images with a border
//! or an animation of their own, and what any of the three reads back.

use super::Emitter;
use crate::ast::{Assignment, Element, Expr, TypeKind};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn images_create(&self, e: &Element) -> Option<String> {
        if e.instance_of.is_some() {
            return None;
        }
        Some(match e.kind.as_str() {
            "BorderImage" => "cx.tree.create_image(Image::border_image())",
            "AnimatedImage" => "cx.tree.create_image(Image::animated_image())",
            _ => return None,
        }
        .to_string())
    }

    pub(super) fn images_place(&self, e: &Element, field: &str) -> Option<String> {
        if e.instance_of.is_some() || super::NODE_FIELDS.contains(&field) || field.contains("->") || !matches!(e.kind.as_str(), "BorderImage" | "AnimatedImage") {
            return None;
        }
        let img = format!("cx.tree.img({})", self.item(e));
        let border = format!("{img}.border.as_mut().expect(\"a BorderImage\")");
        Some(match field {
            "border_l" => format!("{border}.left"),
            "border_t" => format!("{border}.top"),
            "border_r" => format!("{border}.right"),
            "border_b" => format!("{border}.bottom"),
            "h_tile" | "v_tile" => format!("{border}.{field}"),
            "playing" | "paused" => format!("{img}.animated.as_mut().expect(\"an AnimatedImage\").{field}"),
            _ => format!("{img}.{field}"),
        })
    }

    /// What an Image of any of the three says about itself.
    pub(super) fn images_read(&self, e: &Element, field: &str) -> Option<String> {
        if e.instance_of.is_some() || !matches!(e.kind.as_str(), "Image" | "BorderImage" | "AnimatedImage") {
            return None;
        }
        let it = self.item(e);
        Some(match field {
            "status()" => format!("(cx.tree.image_status({it}) as i32)"),
            "painted_width()" => format!("cx.tree.img({it}).painted_width()"),
            "painted_height()" => format!("cx.tree.img({it}).painted_height()"),
            "natural_width()" => format!("cx.tree.image_natural_size({it}).w"),
            "natural_height()" => format!("cx.tree.image_natural_size({it}).h"),
            "frame_count()" => format!("cx.tree.image_frame_count({it})"),
            "current_frame()" => format!("cx.tree.img({it}).animated.as_ref().map_or(0, |dil_a| dil_a.current_frame())"),
            _ => return None,
        })
    }

    /// A fillMode or a tile mode worked out while running, from its word: (place, value).
    pub(super) fn images_slot(&self, e: &Element, spec: &PropSpec, v: &Expr, k: super::Ek) -> Option<(String, String)> {
        let (ty, words, default): (&str, &[&str], &str) = match spec.sink {
            Sink::FillEnum => ("FillMode", &["PreserveAspectFit", "PreserveAspectCrop", "Tile", "TileVertically", "TileHorizontally", "Pad"], "Stretch"),
            Sink::TileEnum => ("rdil_ui::image::TileMode", &["Repeat", "Round"], "Stretch"),
            _ => return None,
        };
        // (a number standing for a word is not taken yet)
        if v.ty.kind != TypeKind::String {
            return None;
        }
        let arms: String = words.iter().map(|w| format!("\"{w}\" => {ty}::{w}, ")).collect();
        Some((self.place(e, spec.field), format!("{{ let dil_w = {}; match dil_w.as_str() {{ {arms}_ => {ty}::{default} }} }}", self.ex(v, k))))
    }

    /// A constant tile mode (dilc's tile_enum). True when it is dealt with here.
    pub(super) fn images_ctor(&self, o: &mut String, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        if spec.sink != Sink::TileEnum {
            return false;
        }
        // flush() writes a bound one
        if a.slot >= 0 && a.enum_expr {
            return true;
        }
        let word = if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() };
        let mode = match word {
            "Repeat" => "Repeat",
            "Round" => "Round",
            _ => "Stretch",
        };
        let _ = writeln!(o, "        {} = rdil_ui::image::TileMode::{mode};", self.place(e, spec.field));
        true
    }
}
