//! `rdilc --dyn-primitives`: the runtime primitives a data-built tree may name, and a setter
//! for each property a document can write (dilc's emit_dyn_primitives over kDynKinds),
//! written into rdil-ui's `dynamic_kinds.rs`.
//!
//! The setters are the emitter's own writes: main.rs analyzes a probe screen holding one
//! element of each kind, and each property's place comes from `place()` for that element,
//! with `cx.tree` and the element's item turned into the setter's target -- so a data-built
//! tree and a compiled one cannot disagree about where a property goes.

use super::Emitter;
use crate::ast::{Element, TypeKind};
use crate::sema::element_tables::{all_prop_names, element_spec};
use crate::sema::tail::enum_family;
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

/// (kind, holds children), dilc's kDynKinds.
pub const DYN_KINDS: &[(&str, bool)] = &[
    ("Item", true),
    ("Rectangle", true),
    ("Text", false),
    ("Image", false),
    ("Row", true),
    ("Column", true),
    ("Flow", true),
    ("Grid", true),
    ("RowLayout", true),
    ("ColumnLayout", true),
    ("HorizontalLayout", true),
    ("VerticalLayout", true),
    ("GridLayout", true),
    ("StackLayout", true),
];

/// The probe screen main.rs analyzes: one element of each kind, named after it.
pub fn probe_source() -> String {
    let mut s = String::from("// rdilc --dyn-primitives' probe: one element of each kind a document may name.\nDynProbe : Item {\n");
    for (k, _) in DYN_KINDS {
        let _ = writeln!(s, "    {k} {{ id: probe{k} }}");
    }
    s.push_str("}\n");
    s
}

/// RowLayout and ColumnLayout are HorizontalLayout and VerticalLayout by other names.
fn spec_kind(k: &str) -> &str {
    match k {
        "RowLayout" => "HorizontalLayout",
        "ColumnLayout" => "VerticalLayout",
        k => k,
    }
}

/// The attached group a field is in ("layout" for layout->fill_w), or "".
fn attached_slot(sp: &PropSpec) -> &str {
    sp.field.split_once("->").map_or("", |s| s.0)
}

/// What a document writes into a property, as rdil-ui's VType names it; None for one it
/// cannot write (anchors, Drag.*, Keys.*, handlers' wiring).
fn value_type(sp: &PropSpec) -> Option<&'static str> {
    if matches!(attached_slot(sp), "anchors" | "drag" | "keys") {
        return None;
    }
    match sp.sink {
        Sink::Field => match sp.ty {
            TypeKind::Real => Some("Real"),
            TypeKind::Int => Some("Int"),
            TypeKind::Bool => Some("Bool"),
            TypeKind::String => Some("String"),
            TypeKind::Color => Some("Color"),
            _ => None,
        },
        Sink::Size => Some("Size"),
        Sink::ImageSrc => Some("Image"),
        s if enum_family(s).is_some_and(|f| !f.names.is_empty()) => Some("Enum"),
        _ => None,
    }
}

fn ident(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

impl<'a> Emitter<'a> {
    fn probe_element(&self, kind: &str) -> Option<&'a Element> {
        let id = format!("probe{kind}");
        self.f.elements.iter().find(|e| e.id == id)
    }

    /// A place as the setter writes it: on `t.tree`, at `t.item`.
    fn dyn_target(&self, e: &Element, s: &str) -> Option<String> {
        let it = self.item(e);
        let s = s.replace(&it, "t.item").replace("cx.tree.", "t.tree.");
        (!s.contains("cx.") && !s.contains("self.") && !s.contains("todo!")).then_some(s)
    }

    /// The setter's statement for one property, or None when it is nothing a document writes.
    fn dyn_set(&self, e: &Element, sp: &PropSpec) -> Option<String> {
        let vt = value_type(sp)?;
        let scale = if sp.length { " * scale as f64" } else { "" };
        Some(match sp.sink {
            Sink::Field => {
                let place = self.dyn_target(e, &self.place(e, sp.field))?;
                match vt {
                    "Real" => format!("{place} = (v.num{scale}) as _;"),
                    "Int" => format!("{place} = v.num as _;"),
                    "Bool" => format!("{place} = dyn_bool(v.b);"),
                    "String" => format!("{place} = v.str.clone();"),
                    _ => format!("{place} = v.color;"),
                }
            }
            Sink::Size => {
                let n = self.dyn_target(e, &format!("cx.tree.n({})", self.item(e)))?;
                let f = sp.field;
                format!("match v.mode {{ 0 => {n}.{f}_mode = SizeMode::Fill, 1 => {n}.{f}_mode = SizeMode::Content, _ => {{ {n}.{f}_mode = SizeMode::Affine; {n}.{f}_frac = v.frac; {n}.{f}_off = v.off * scale; }} }}")
            }
            Sink::ImageSrc => self.dyn_target(e, &format!("cx.tree.set_image_source({}, &v.str)", self.item(e)))? + ";",
            s => {
                let fam = enum_family(s)?;
                let place = self.dyn_target(e, &self.place(e, sp.field))?;
                let mut arms = String::new();
                for w in fam.names.iter().skip(1) {
                    let _ = write!(arms, "\"{w}\" => {}, ", Self::enum_runtime_pub(s, w)?);
                }
                let first = Self::enum_runtime_pub(s, fam.names[0])?;
                format!("{place} = match v.str.rsplit('.').next().unwrap_or(\"\") {{ {arms}_ => {first} }};")
            }
        })
    }

    /// The table: rdil-ui's src/dynamic_kinds.rs.
    pub(super) fn dyn_primitives_table(&self) -> String {
        let mut o = String::from(
            "// Generated by rdilc --dyn-primitives (dilc's emit_dyn_primitives). Do not edit: run\n\
             // tools/dyn/gen-primitives.ps1.\n//\n\
             // The runtime primitives a data-built tree may name, and a setter for each property a\n\
             // document can write, from the property specifications rdilc checks a .dil against.\n\n\
             #![allow(clippy::all, unused_parens, non_snake_case, non_upper_case_globals)]\n\n\
             use crate::dynamic::{KindDef, PropDef, Target, VType, Value, dyn_bool};\n\
             use crate::generated::*;\n\
             use crate::item::Tree;\n\n",
        );
        // what every element takes -- Item's and Text's alike -- is a kind of its own,
        // "(common)", written once and chained to by each kind
        let common = |name: &str| match (element_spec("Item", name), element_spec("Text", name)) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            _ => false,
        };
        let mut kinds: Vec<(String, String, bool, bool)> = Vec::new(); // (name, tag, container, has props)
        let mut order: Vec<(&str, bool)> = vec![("(common)", false)];
        order.extend(DYN_KINDS.iter().copied());
        for (kind, container) in order {
            let is_common = kind == "(common)";
            let tag = if is_common { "common".to_string() } else { ident(kind) };
            let skind = if is_common { "Item" } else { spec_kind(kind) };
            let probe = if is_common { "Item" } else { kind };
            let Some(e) = self.probe_element(probe) else { continue };
            let mut rows = Vec::new();
            for name in all_prop_names() {
                let Some(sp) = element_spec(skind, name) else { continue };
                if common(name) != is_common {
                    continue;
                }
                let Some(code) = self.dyn_set(e, sp) else { continue };
                let vt = value_type(sp).unwrap_or("Real");
                let f = format!("set_{tag}_{}", ident(name));
                let _ = writeln!(o, "fn {f}(t: &mut Target, v: &Value, scale: f32) {{\n    let _ = (scale, &v);\n    {code}\n}}");
                let words = match enum_family(sp.sink).filter(|_| vt == "Enum") {
                    Some(fam) => format!("&[{}]", fam.names.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(", ")),
                    None => "&[]".to_string(),
                };
                rows.push(format!("    PropDef {{ name: \"{name}\", ty: VType::{vt}, length: {}, geometry: {}, set: {f}, enum_names: {words} }},", sp.length, sp.geometry));
            }
            if !rows.is_empty() {
                let _ = writeln!(o, "static PROPS_{tag}: &[PropDef] = &[\n{}\n];", rows.join("\n"));
            }
            if !is_common {
                // a document is the app's own content: its Text follows the app font
                let made = self.dyn_target(e, &self.create_pub(e)).unwrap_or_else(|| "todo!()".into());
                let make = made.replace("t.tree.", "tree.");
                let font = if kind == "Text" { "\n    if let Some(x) = tree.text_mut(id) {\n        x.app_font = true;\n    }" } else { "" };
                let _ = writeln!(o, "fn make_{tag}(tree: &mut Tree) -> ItemId {{\n    let id = {make};{font}\n    id\n}}");
            }
            kinds.push((kind.to_string(), tag, container, !rows.is_empty()));
        }
        o.push_str("\n/// The primitives, \"(common)\" first.\npub static KINDS: &[KindDef] = &[\n");
        for (name, tag, container, props) in &kinds {
            let is_common = name == "(common)";
            let props = if *props { format!("PROPS_{tag}") } else { "&[]".into() };
            let make = if is_common { "None".to_string() } else { format!("Some(make_{tag})") };
            let _ = writeln!(o, "    KindDef {{ name: \"{name}\", container: {container}, make: {make}, props: {props}, common_base: {} }},", !is_common);
        }
        o.push_str("];\n");
        o
    }
}

/// The table, for main.rs: the emitter over the analyzed probe.
pub fn dyn_primitives(f: &crate::ast::File, infos: &[crate::sema::info::Info]) -> Result<String, Vec<String>> {
    let opt = super::EmitOptions { dyn_components: Vec::new(), source_name: "dyn-primitives".into(), app_file: true, hooks: false, requests: None, queries: None, debug_lines: false, em_font_sizes: false };
    let e = super::Emitter::for_tables(f, infos, &opt);
    let out = e.dyn_primitives_table();
    let missing = e.missing.into_inner();
    if missing.is_empty() { Ok(out) } else { Err(missing) }
}
