//! `layer.*`, clipRadius, MultiEffect, ShaderEffectSource and RectangularShadow
//! (dil_emit.cpp's wiring of a LayerAttached), for rdil-ui's layer.rs.
//!
//! A `layer.effect: MultiEffect { }` is a value on the item it is written on: its element's
//! name is that item's id.

use super::{Emitter, Ek};
use crate::ast::{Assignment, Element, Expr};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn is_layer_multi(e: &Element) -> bool {
        e.attached_as == "layer.effect" && e.kind == "LayerMultiEffect"
    }

    pub(super) fn is_shader(e: &Element) -> bool {
        e.kind == "ShaderEffect" || e.kind.starts_with("ShaderEffect#")
    }

    pub(super) fn layers_create(&self, e: &Element) -> Option<String> {
        if e.instance_of.is_some() {
            return None;
        }
        // values on what they are written in: no items of their own
        if Self::is_layer_multi(e) || Self::is_shader(e) || e.attached_as == "mesh" {
            return Some(self.owner_alias(e));
        }
        Some(match e.kind.as_str() {
            "MultiEffect" => "cx.tree.new_multi_effect()".to_string(),
            "ShaderEffectSource" if e.attached_as.is_empty() => "cx.tree.new_shader_effect_source()".to_string(),
            "RectangularShadow" => "cx.tree.new_rectangular_shadow()".to_string(),
            "RectangularGlow" => "cx.tree.new_rectangular_glow()".to_string(),
            "Canvas" => "cx.tree.new_canvas()".to_string(),
            "Loader" => "cx.tree.new_loader()".to_string(),
            "Host" => "cx.tree.new_host()".to_string(),
            _ => return None,
        })
    }

    pub(super) fn layers_wiring(&self, o: &mut String, e: &Element) {
        if Self::is_shader(e) {
            let _ = writeln!(o, "        cx.tree.layer_mut({}).expect(\"an item\").shader = Some(Default::default());", self.item(e));
            return;
        }
        if e.attached_as == "mesh" {
            let _ = writeln!(o, "        cx.tree.shader_mut({}).mesh = Some(Default::default());", self.item(e));
            return;
        }
        if !Self::is_layer_multi(e) {
            return;
        }
        let Some(parent) = e.parent.map(|p| self.el(p)) else { return };
        let it = self.item(e);
        let _ = writeln!(o, "        cx.tree.layer_mut({it}).expect(\"an item\").multi = Some(Default::default());");
        // A Rectangle's MultiEffect that casts a shadow: drawn per pixel, without the layer,
        // whenever it can be.
        if e.props.iter().any(|a| a.name == "shadowEnabled") && self.item_kind(parent) == "Rectangle" {
            let _ = writeln!(o, "        cx.tree.layer_mut({it}).expect(\"an item\").box_shadow = true;");
        }
    }

    pub(super) fn layers_place(&self, e: &Element, field: &str) -> Option<String> {
        let it = self.item(e);
        // layer.* and clipRadius are any item's
        if let Some(f) = field.strip_prefix("layer->") {
            return Some(format!("cx.tree.layer_mut({it}).expect(\"an item\").{f}"));
        }
        if e.instance_of.is_some() {
            return None;
        }
        // (a ShaderEffect's uniforms are named as the shader names them)
        if Self::is_shader(e) {
            return Some(format!("cx.tree.shader_mut({it}).{field}"));
        }
        if e.attached_as == "mesh" {
            return Some(format!("cx.tree.shader_mut({it}).mesh.get_or_insert_with(Default::default).{field}"));
        }
        if super::NODE_FIELDS.contains(&field) || field.contains("->") {
            return None;
        }
        if Self::is_layer_multi(e) || e.kind == "MultiEffect" {
            let f = field.trim_start_matches("MultiEffectDef::");
            return Some(format!("cx.tree.multi_mut({it}).{f}"));
        }
        Some(match e.kind.as_str() {
            "ShaderEffectSource" if e.attached_as.is_empty() => format!("cx.tree.shader_source_mut({it}).{field}"),
            "RectangularShadow" => format!("cx.tree.rect_shadow_mut({it}).{field}"),
            "RectangularGlow" => format!("cx.tree.rect_glow_mut({it}).{field}"),
            // (what it draws cut at its edges: any container's)
            "Canvas" | "Loader" | "Host" if field == "clip" => format!("cx.tree.ctr({it}).clip"),
            "Canvas" if field == "available()" => format!("cx.tree.cnv({it}).{field}"),
            "Loader" if field == "status()" => format!("cx.tree.ldr({it}).{field}"),
            _ => return None,
        })
    }

    /// A constant written as the element is made. True when it is dealt with here.
    pub(super) fn layers_ctor(&self, o: &mut String, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        let word = if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() };
        let it = self.item(e);
        match spec.sink {
            Sink::EffectSource => {
                let Some(target) = a.ref_target else { return true };
                let te = self.el(target);
                let t = self.item(te);
                if te.instance_of.is_none() && te.kind == "Image" {
                    let _ = writeln!(o, "        {} = rdil_ui::layer::EffectSource::Image({t});", self.place(e, spec.field));
                } else {
                    // the item is drawn into a layer of its own for it
                    let _ = writeln!(o, "        {} = rdil_ui::layer::EffectSource::Item({t});", self.place(e, spec.field));
                    let _ = writeln!(o, "        cx.tree.layer_mut({t}).expect(\"an item\").texture_source = true;");
                    if a.hide_source {
                        let _ = writeln!(o, "        cx.tree.layer_mut({t}).expect(\"an item\").hide_source = true;");
                    }
                }
            }
            Sink::EffectValue => {
                if !self.recomputed(a) {
                    let _ = writeln!(o, "        {};", self.effect_put(e, spec, v, Ek::default()));
                }
            }
            // the shader's text, with what each backend needs of it
            Sink::Field if Self::is_shader(e) && matches!(spec.field, "fragment" | "vertex") => {
                let place = self.place(e, spec.field);
                let text = self.ex(v, Ek::default());
                let _ = writeln!(o, "        {place} = {text};");
                if !a.hlsl_bytecode.is_empty() {
                    let code = a.hlsl_bytecode.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
                    let _ = writeln!(o, "        {{ static DIL_HLSL: &[u8] = &[{code}]; rdil_ui::layer::register_effect_bytecode(&{place}, DIL_HLSL); }}");
                }
                if !a.spirv_words.is_empty() {
                    let words = a.spirv_words.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
                    let _ = writeln!(o, "        {{ static DIL_SPIRV: &[u32] = &[{words}]; rdil_ui::layer::register_effect_spirv(&{place}, DIL_SPIRV); }}");
                }
                if !a.msl_source.is_empty() {
                    let _ = writeln!(o, "        rdil_ui::layer::register_effect_msl(&{place}, {});", super::rust_str(&a.msl_source));
                }
            }
            Sink::MaskSource => {
                let Some(target) = a.ref_target else { return true };
                let t = self.item(self.el(target));
                if spec.field == "source" {
                    let _ = writeln!(o, "        cx.tree.set_effect_source({it}, {t});");
                } else {
                    // a mask is drawn into a layer of its own, which is what is read
                    let _ = writeln!(o, "        {} = Some({t});", self.place(e, spec.field));
                    let _ = writeln!(o, "        cx.tree.layer_mut({t}).expect(\"an item\").texture_source = true;");
                }
            }
            Sink::BlendEnum => {
                let _ = writeln!(o, "        cx.tree.layer_mut({it}).expect(\"an item\").blend = rdil_ui::layer::BlendMode::{word};");
            }
            Sink::FxEnum => {
                let _ = writeln!(o, "        {} = rdil_ui::layer::EffectKind::{word};", self.place(e, spec.field));
                // A Rectangle's shadow is drawn per pixel whenever nothing else needs the
                // layer.
                if word == "Shadow" && self.item_kind(e) == "Rectangle" {
                    let _ = writeln!(o, "        cx.tree.layer_mut({it}).expect(\"an item\").box_shadow = true;");
                }
            }
            Sink::FxColor => {
                if !self.recomputed(a) {
                    let _ = writeln!(o, "        {} = ({}).u32();", self.place(e, spec.field), self.ex(v, Ek::default()));
                }
            }
            Sink::RenderEnum if e.kind == "Canvas" => {
                let _ = writeln!(o, "        cx.tree.cnv({it}).framebuffer_object = {};", a.literal == "FramebufferObject");
            }
            _ => return false,
        }
        true
    }

    /// A uniform of two to four floats: where its numbers go in the block.
    fn effect_put(&self, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> String {
        let at: usize = spec.field.trim_start_matches("u[").trim_end_matches(']').parse().unwrap_or(0);
        format!("{{ let dil_v = {}; rdil_ui::layer::EffectUniform::put(&dil_v, &mut cx.tree.shader_mut({}).u[{at}..]) }}", self.ex(v, k), self.item(e))
    }

    /// A bound uniform of more than one float, as a whole statement.
    pub(super) fn layers_put(&self, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<String> {
        (spec.sink == Sink::EffectValue).then(|| format!("{};", self.effect_put(e, spec, v, k)))
    }

    /// A bound colour, kept as the draw list's 32 bits: (place, value).
    pub(super) fn layers_slot(&self, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<(String, String)> {
        (spec.sink == Sink::FxColor).then(|| (self.place(e, spec.field), format!("({}).u32()", self.ex(v, k))))
    }
}
