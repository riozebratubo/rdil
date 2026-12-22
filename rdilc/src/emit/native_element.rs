//! `native element X : PaintedItem class "X" header "x.h"` (D80; dil_emit.cpp's
//! native_element_class and its uses): an element the app's Rust draws.
//!
//! In the file that declares it, rdilc writes `XBase` (each property's storage, starting at
//! its literal), the trait `XItem` -- the getters and the setters that repaint, which it
//! writes, and paint() and the declared functions, which the app writes -- and `XNode`,
//! the payload rdil-ui's `Painted` holds (rdil_ui::painted). The header names the app's
//! file: `x.h` is `x.rs` beside the .dil, a module of the .dil's own, re-exported, which
//! holds the class.
//!
//! Where it is written, the element is a painted item (`cx.tree.new_painted`); its
//! properties are read and written through the app's type, a write that changed the value
//! repainting the item; its functions are called on the type, and the item repainted
//! after, as update() would.

use super::{Ek, Emitter, snake, snake_plain};
use crate::ast::{Element, Expr, ExprKind, NativeElementDecl, TypeKind};
use crate::sema::element_tables::native_kind;
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// An element of a `native element` (not a `native object`, which is native_object.rs's).
    pub(super) fn is_painted(e: &Element) -> bool {
        e.instance_of.is_none() && native_kind(&e.kind).is_some_and(|k| !k.decl.object)
    }

    /// `XNode<App>`: both names reach every file that imports the declaring one.
    fn painted_type(e: &Element) -> String {
        native_kind(&e.kind).map_or_else(String::new, |k| format!("{}Node<{}>", k.decl.name, k.decl.cls))
    }

    fn painted_at(&self, e: &Element) -> String {
        format!("cx.tree.painted::<{}>({})", Self::painted_type(e), self.item(e))
    }

    pub(super) fn painted_create(&self, e: &Element) -> Option<String> {
        let k = native_kind(&e.kind).filter(|_| Self::is_painted(e))?;
        Some(format!("cx.tree.new_painted({}Node(<{} as Default>::default()))", k.decl.name, k.decl.cls))
    }

    /// A write of one of its own properties, from a constructor, a binding or a handler.
    pub(super) fn painted_write(&self, e: &Element, spec: &PropSpec, v: &Expr, k: Ek) -> Option<String> {
        if !Self::is_painted(e) || spec.sink != Sink::Accessor {
            return None;
        }
        let n = snake(spec.name);
        let set = format!("set_{}", n.trim_start_matches("r#"));
        Some(format!("{{ let dil_v = {}; if {}.0.{set}(dil_v) {{ cx.tree.repaint({}); }} }}", self.ex(v, k), self.painted_at(e), self.item(e)))
    }

    /// A read of one of its own properties.
    pub(super) fn painted_read(&self, e: &Element, spec: &PropSpec) -> Option<String> {
        if !Self::is_painted(e) || !matches!(spec.sink, Sink::Accessor | Sink::Poll) {
            return None;
        }
        Some(format!("{}.0.{}()", self.painted_at(e), snake(spec.name)))
    }

    /// A declared function's method: its own name (`setValues` is `set_values`), unless a
    /// property's setter already has it.
    fn painted_fn_name(e: &Element, name: &str) -> String {
        native_kind(&e.kind).map_or_else(|| snake(name), |k| Self::decl_fn_name(&k.decl, name))
    }

    fn decl_fn_name(d: &NativeElementDecl, name: &str) -> String {
        let plain = snake_plain(name);
        let clash = d.props.iter().any(|p| format!("set_{}", snake(&p.name).trim_start_matches("r#")) == plain || snake(&p.name) == plain);
        if clash || matches!(plain.as_str(), "base" | "base_mut" | "paint" | "property_changed" | "update") { snake(name) } else { plain }
    }

    /// A property's start, from the literal sema checked (int, real, bool, string, color).
    fn painted_start(&self, p: &crate::ast::PropDecl) -> String {
        let Some(init) = &p.init else { return "Default::default()".to_string() };
        let neg = init.kind == ExprKind::Unary && init.op == "-" && init.a.len() == 1;
        let v: &Expr = if neg { &init.a[0] } else { init };
        let sign = if neg { "-" } else { "" };
        match p.ty.kind {
            TypeKind::Int => format!("{sign}{}", v.num as i64),
            TypeKind::Real => format!("{sign}{:?}f64", v.num),
            TypeKind::Bool if v.kind == ExprKind::BoolLit => (if v.bval { "true" } else { "false" }).to_string(),
            TypeKind::Bool => v.text.clone(),
            TypeKind::String => format!("{:?}.to_string()", v.text),
            TypeKind::Color => {
                let packed = crate::sema::tail::parse_color(&v.text, v.css_color)
                    .or_else(|| crate::sema::tail::parse_color_name(&v.text).map(|rgb| 0xFF00_0000 | (rgb & 0xFF) << 16 | (rgb & 0xFF00) | (rgb >> 16) & 0xFF))
                    .unwrap_or(0);
                format!("Color::new(0x{packed:08X})")
            }
            _ => self.ex(v, Ek::default()),
        }
    }

    /// One of its declared functions, and the repaint update() would ask for.
    pub(super) fn painted_call(&self, call: &Expr, e: &Element) -> String {
        // The item's own update(): the trait's, a repaint asked for
        if call.text == "update" && call.a.is_empty() {
            return format!("{{ {}.0.update(); cx.tree.repaint({}); }}", self.painted_at(e), self.item(e));
        }
        let args: Vec<String> = call.a.iter().map(|a| self.ex(a, Ek::default())).collect();
        let lets: String = args.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {a}; ")).collect();
        let pass: Vec<String> = (0..args.len()).map(|i| format!("dil_a{i}")).collect();
        format!("{{ {lets}let dil_r = {}.0.{}({}); cx.tree.repaint({}); dil_r }}", self.painted_at(e), Self::painted_fn_name(e, &call.text), pass.join(", "), self.item(e))
    }

    /// The declarations of this file: the base, the trait, the node, and the app's file.
    pub(super) fn painted_defs(&self, o: &mut String) {
        for d in self.f.native_elements.iter().filter(|d| !d.object && !d.imported && !d.name.is_empty()) {
            self.painted_decl(o, d);
        }
    }

    fn painted_decl(&self, o: &mut String, d: &NativeElementDecl) {
        let (name, base, item, node) = (&d.name, format!("{}Base", d.name), format!("{}Item", d.name), format!("{}Node", d.name));
        let mut fields = String::new();
        let mut inits = String::new();
        let mut members = String::new();
        for p in &d.props {
            let n = snake(&p.name);
            let plain = n.trim_start_matches("r#");
            let ty = self.rust_type(&p.ty);
            let start = self.painted_start(p);
            let _ = writeln!(fields, "    pub {n}: {ty},");
            let _ = writeln!(inits, "            {n}: {start},");
            // (a string or a native reference is handed out as a copy)
            let get = if matches!(p.ty.kind, TypeKind::String | TypeKind::Native | TypeKind::List | TypeKind::Struct) { format!("self.base().{n}.clone()") } else { format!("self.base().{n}") };
            let _ = writeln!(
                members,
                "    fn {n}(&self) -> {ty} {{\n        {get}\n    }}\n    /// Stores it, says so, and asks for a repaint, when the value changes: true then.\n    fn set_{plain}(&mut self, v: {ty}) -> bool {{\n        if self.base().{n} == v {{\n            return false;\n        }}\n        self.base_mut().{n} = v;\n        self.property_changed(\"{}\");\n        self.update();\n        true\n    }}",
                p.name
            );
        }
        // a signal: a slot in the base the listening components connect to, and the
        // emit_<signal>() the app calls
        for s in &d.signals {
            let n = snake(&s.name);
            let plain = n.trim_start_matches("r#");
            let types: Vec<String> = s.params.iter().map(|p| self.rust_type(&p.ty)).collect();
            let tuple = self.args_type(types.iter().cloned());
            let params: String = s.params.iter().enumerate().map(|(i, p)| format!(", {}: {}", snake(&p.name), types[i])).collect();
            let names: String = s.params.iter().map(|p| format!("{}, ", snake(&p.name))).collect();
            let _ = writeln!(fields, "    pub {plain}_signal: rdil_ui::painted::PaintedSignal<{tuple}>,");
            let _ = writeln!(inits, "            {plain}_signal: Default::default(),");
            let _ = writeln!(members, "    /// `signal {}`: heard by the components that listen, on their next look.\n    fn emit_{plain}(&self{params}) {{\n        self.base().{plain}_signal.emit(({names}));\n    }}", s.name);
        }
        for f in &d.funcs {
            let params: Vec<String> = f.params.iter().map(|p| format!("{}: {}", snake(&p.name), self.rust_type(&p.ty))).collect();
            let ret = if matches!(f.ret.kind, TypeKind::Void | TypeKind::Unknown) { String::new() } else { format!(" -> {}", self.rust_type(&f.ret)) };
            let _ = writeln!(members, "    /// `function {}`: the app's.\n    fn {}(&mut self{}){ret};", f.name, Self::decl_fn_name(d, &f.name), params.iter().map(|p| format!(", {p}")).collect::<String>());
        }
        let _ = writeln!(
            o,
            "\n/// `native element {name}`: the storage of its properties. The app's `{cls}` keeps\n/// one and hands it out through {item} (D80).\n#[derive(Clone, Debug)]\npub struct {base} {{\n    pub painted: rdil_ui::painted::PaintedBase,\n{fields}}}\n\nimpl Default for {base} {{\n    fn default() -> {base} {{\n        {base} {{\n            painted: Default::default(),\n{inits}        }}\n    }}\n}}\n\n/// `native element {name}`: what `class \"{cls}\"` does. rdilc writes the getters and the\n/// setters, which repaint when the value changes; the app writes base(), base_mut(),\n/// paint() and the declared functions.\n#[allow(dead_code)]\npub trait {item}: Default + 'static {{\n    fn base(&self) -> &{base};\n    fn base_mut(&mut self) -> &mut {base};\n    /// The app's drawing, in the item's own dp coordinates.\n    fn paint(&mut self, p: &mut rdil_ui::painted::Painter<'_>);\n    /// After a property changed, before the repaint it asks for.\n    fn property_changed(&mut self, _name: &str) {{}}\n    /// Asks for the item to be drawn again: a change made from the app's code.\n    fn update(&mut self) {{\n        self.base_mut().painted.update();\n    }}\n    /// What else the drawing follows (a model it draws, say): when it changes, the item\n    /// is drawn again, as DIL's update() from the model's signals did.\n    fn paint_key(&self) -> u64 {{\n        0\n    }}\n{members}}}\n\n/// The tree's payload for a {name}: the app's type, drawn through rdil_ui::painted.\npub struct {node}<T: {item}>(pub T);\n\nimpl<T: {item}> rdil_ui::painted::PaintedItem for {node}<T> {{\n    fn painted(&self) -> &rdil_ui::painted::PaintedBase {{\n        &self.0.base().painted\n    }}\n    fn painted_mut(&mut self) -> &mut rdil_ui::painted::PaintedBase {{\n        &mut self.0.base_mut().painted\n    }}\n    fn paint(&mut self, p: &mut rdil_ui::painted::Painter<'_>) {{\n        self.0.paint(p);\n    }}\n    fn paint_key(&self) -> u64 {{\n        self.0.paint_key()\n    }}\n}}",
            cls = d.cls
        );
        // the app's file: `header "x.h"` is x.rs beside the .dil
        let stem = std::path::Path::new(&d.header).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = std::path::Path::new(&self.opt.source_name).parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let file = dir.join(format!("{stem}.rs"));
        let file = std::fs::canonicalize(&file).unwrap_or(file);
        let shown = file.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
        let module: String = stem.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        let _ = writeln!(o, "\n/// `header \"{}\"`: the app's {stem}.rs, which holds `{}` (D80).\n#[path = \"{shown}\"]\npub mod {module};\n#[allow(unused_imports)]\npub use {module}::*;", d.header, d.cls);
    }
}
