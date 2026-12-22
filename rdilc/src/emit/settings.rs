//! `persist property` (dil_emit.cpp's persist_load / persist_store), against
//! rdil_ui::settings.
//!
//! A component reads the store as it is made and looks at its persisted properties once a
//! frame, writing what moved: a setter, a handler, a state and an animation all move a
//! property, and one compare catches the lot. (A `global` cannot persist: the parser takes
//! no `persist` there.) Under a Settings whose category is worked out while running, the
//! loads wait for the first recompute, which says what the category is.
//!
//! Lists, structs and enums are kept as JSON text, through codecs written once for the
//! file (dil_emit.cpp's persist_defs). An enum goes by its name, so renumbering one keeps
//! what was saved.
//!
//! Not yet: a persisted alias.

use super::Emitter;
use crate::ast::{CompId, Component, ElemId, PropDecl, Type, TypeKind};
use std::fmt::Write as _;

const S: &str = "rdil_ui::settings";

impl Emitter<'_> {
    /// Whether `persist` on this property is written here; said by name when not.
    pub(super) fn persist_ok(&self, p: &PropDecl) {
        if !matches!(p.ty.kind, TypeKind::Bool | TypeKind::Int | TypeKind::Real | TypeKind::Color | TypeKind::String) && !Self::as_text(&p.ty) {
            self.todo("a persisted value of this type");
        }
    }

    fn as_text(t: &Type) -> bool {
        matches!(t.kind, TypeKind::List | TypeKind::Struct | TypeKind::Enum)
    }

    /// The codec's name for a type: `dil_pj_<this>`.
    fn mangle(t: &Type) -> String {
        match t.kind {
            TypeKind::Int => "i".to_string(),
            TypeKind::Real => "r".to_string(),
            TypeKind::Bool => "b".to_string(),
            TypeKind::Color => "c".to_string(),
            TypeKind::Enum => format!("e_{}", t.name.to_lowercase()),
            TypeKind::Struct => format!("t_{}", t.name.to_lowercase()),
            TypeKind::List => format!("l_{}", t.elem.as_deref().map_or("x".to_string(), Self::mangle)),
            _ => "s".to_string(),
        }
    }

    /// Every type a persisted list, struct or enum of this file reaches, once.
    fn reach(&self, t: &Type, out: &mut Vec<Type>, depth: u32) {
        if depth > 32 || out.iter().any(|h| Self::mangle(h) == Self::mangle(t)) {
            return;
        }
        out.push(t.clone());
        if let Some(el) = t.elem.as_deref() {
            self.reach(el, out, depth + 1);
        }
        if t.kind == TypeKind::Struct && let Some(id) = t.st {
            for f in &crate::sema::declare::struct_decl(self.f, id).fields {
                self.reach(&f.ty, out, depth + 1);
            }
        }
    }

    /// The file's codecs: a value to JSON and back.
    pub(super) fn persist_defs(&self, o: &mut String) {
        let mut types = Vec::new();
        for c in self.f.components.iter().filter(|c| !c.imported) {
            for p in c.props.iter().filter(|p| p.persist && Self::as_text(&p.ty)) {
                self.reach(&p.ty, &mut types, 0);
            }
        }
        for t in &types {
            let (m, ty) = (Self::mangle(t), self.rust_type(t));
            let (to, from) = match t.kind {
                TypeKind::Int => ("json::Value::Int(i64::from(*v))".to_string(), "*v = j.to_int(i64::from(*v)) as i32;".to_string()),
                TypeKind::Real => ("json::Value::Double(*v as f64)".to_string(), "*v = j.to_double(*v as f64) as _;".to_string()),
                TypeKind::Bool => ("json::Value::Bool(*v)".to_string(), "*v = j.to_bool(*v);".to_string()),
                TypeKind::Color => ("json::Value::Int(i64::from(v.u32()))".to_string(), "*v = Color::new(j.to_int(i64::from(v.u32())) as u32);".to_string()),
                TypeKind::Enum => {
                    let items: Vec<(String, String)> = t.en.map(|id| self.f.enums[id.idx()].items.iter().map(|i| (super::rust_str(&i.name), Self::enum_item(&i.name))).collect()).unwrap_or_default();
                    let names: String = items.iter().map(|(n, i)| format!("{ty}::{i} => {n}, ")).collect();
                    let back: String = items.iter().map(|(n, i)| format!("{n} => *v = {ty}::{i}, ")).collect();
                    (format!("json::Value::String(match *v {{ {names}}}.to_string())"), format!("match j.to_str(\"\") {{ {back}_ => {{}} }}"))
                }
                TypeKind::Struct => {
                    let (mut to, mut from) = ("let mut o = json::object();\n".to_string(), String::new());
                    if let Some(id) = t.st {
                        for f in &crate::sema::declare::struct_decl(self.f, id).fields {
                            let (fm, field, name) = (Self::mangle(&f.ty), self.field_name(&f.cxx), super::rust_str(&f.name));
                            let _ = writeln!(to, "    o.set({name}, dil_pj_{fm}(&v.{field}));");
                            let _ = writeln!(from, "    if j.has({name}) {{\n        dil_pj_{fm}_from(j.get({name}), &mut v.{field});\n    }}");
                        }
                    }
                    to.push_str("    o");
                    (to, from)
                }
                TypeKind::List => {
                    let em = t.elem.as_deref().map_or("s".to_string(), Self::mangle);
                    (
                        format!("json::Value::Array(v.iter().map(dil_pj_{em}).collect())"),
                        format!("v.clear();\n    for e in j.elements() {{\n        let mut x = Default::default();\n        dil_pj_{em}_from(e, &mut x);\n        v.push(x);\n    }}"),
                    )
                }
                _ => ("json::Value::String(v.clone())".to_string(), "*v = j.to_str(v).to_string();".to_string()),
            };
            let _ = writeln!(o, "\n#[allow(dead_code, clippy::all)]\nfn dil_pj_{m}(v: &{ty}) -> json::Value {{\n    {to}\n}}\n\n#[allow(dead_code, unused_variables, clippy::all)]\nfn dil_pj_{m}_from(j: &json::Value, v: &mut {ty}) {{\n    {from}\n}}");
        }
    }

    /// The key, as a `&str` expression.
    fn persist_key(&self, owner: &str, p: &PropDecl) -> String {
        if p.persist_cat.is_empty() {
            return super::rust_str(&if p.persist_key.is_empty() { format!("{owner}.{}", p.name) } else { p.persist_key.clone() });
        }
        let (cat, key) = (self.prop_field(&p.persist_cat), super::rust_str(&p.persist_key));
        format!("&(if self.{cat}.is_empty() {{ {key}.to_string() }} else {{ format!(\"{{}}/{{}}\", self.{cat}, {key}) }})")
    }

    fn late(p: &PropDecl) -> bool {
        // (an alias reads what it names through its getter, which wants the frame)
        p.persist && (!p.persist_cat.is_empty() || p.is_alias)
    }

    /// `lv` read from the store, left as it is when there is nothing there.
    fn persist_load(p: &PropDecl, key: &str, lv: &str) -> String {
        if Self::as_text(&p.ty) {
            let m = Self::mangle(&p.ty);
            return format!("{{ let dil_t = {S}::get_string(cx, {key}, \"\"); if !dil_t.is_empty() && let Ok(dil_j) = json::parse(&dil_t) {{ dil_pj_{m}_from(&dil_j, &mut {lv}); }} }}");
        }
        match p.ty.kind {
            TypeKind::Bool => format!("{lv} = {S}::get_bool(cx, {key}, {lv});"),
            TypeKind::Int => format!("{lv} = {S}::get_int(cx, {key}, {lv});"),
            TypeKind::Real => format!("{lv} = {S}::get_real(cx, {key}, {lv} as f64) as _;"),
            TypeKind::Color => format!("{lv} = Color::new({S}::get_color(cx, {key}, {lv}.u32()));"),
            _ => format!("{lv} = {S}::get_string(cx, {key}, &{lv});"),
        }
    }

    fn persist_store(p: &PropDecl, key: &str, v: &str) -> String {
        if Self::as_text(&p.ty) {
            return format!("{{ let dil_t = dil_pj_{}(&{v}).dump(); {S}::set_string(cx, {key}, &dil_t); }}", Self::mangle(&p.ty));
        }
        match p.ty.kind {
            TypeKind::Bool => format!("{S}::set_bool(cx, {key}, {v});"),
            TypeKind::Int => format!("{S}::set_int(cx, {key}, {v});"),
            TypeKind::Real => format!("{S}::set_real(cx, {key}, {v} as f64);"),
            TypeKind::Color => format!("{S}::set_color(cx, {key}, {v}.u32());"),
            _ => format!("{S}::set_string(cx, {key}, &{v});"),
        }
    }

    /// The component's fields (`init`: in its literal): each as last written.
    pub(super) fn persist_fields(&self, c: &Component, init: bool) -> String {
        let mut o = String::new();
        for p in c.props.iter().filter(|p| p.persist) {
            let f = self.prop_field(&p.name);
            let n = f.trim_start_matches("r#");
            let _ = if init { writeln!(o, "            dil_saved_{n}: Default::default(),") } else { writeln!(o, "    /// `persist`: as last written to the settings store\n    dil_saved_{n}: {},", self.rust_type(&p.ty)) };
        }
        if c.props.iter().any(Self::late) {
            o.push_str(if init { "            dil_settings_loaded: false,\n" } else { "    /// what is kept under a category has been read\n    dil_settings_loaded: bool,\n" });
        }
        o
    }

    /// In the first recompute (dilc's late_persist_loads): what is under a category,
    /// through the setters, so that what reads it is worked out again.
    pub(super) fn persist_late(&self, c: &Component) -> String {
        if !c.props.iter().any(Self::late) {
            return String::new();
        }
        let mut o = "        if !self.dil_settings_loaded && level == 0 {\n".to_string();
        for p in c.props.iter().filter(|p| Self::late(p)) {
            let f = self.prop_field(&p.name);
            let n = f.trim_start_matches("r#");
            let load = Self::persist_load(p, &self.persist_key(&c.name, p), "dil_v");
            let now = if p.is_alias { format!("self.{f}(cx, c)") } else { format!("self.{f}.clone()") };
            let _ = writeln!(o, "            let mut dil_v = {now};\n            {load}\n            self.set_{n}(cx, c, dil_v);\n            self.dil_saved_{n} = {now};");
        }
        o.push_str("            self.dil_settings_loaded = true;\n            need = true;\n        }\n");
        o
    }

    /// In the constructor.
    pub(super) fn persist_loads(&self, c: &Component) -> String {
        let mut o = String::new();
        for p in c.props.iter().filter(|p| p.persist && !Self::late(p)) {
            let f = self.prop_field(&p.name);
            let n = f.trim_start_matches("r#");
            let _ = writeln!(o, "        {}\n        self.dil_saved_{n} = self.{f}.clone();", Self::persist_load(p, &self.persist_key(&c.name, p), &format!("self.{f}")));
        }
        o
    }

    /// Once a frame: what moved is written.
    pub(super) fn persist_watch(&self, c: &Component) -> String {
        let mut o = String::new();
        for p in c.props.iter().filter(|p| p.persist) {
            let f = self.prop_field(&p.name);
            let n = f.trim_start_matches("r#");
            let loaded = if Self::late(p) { "self.dil_settings_loaded && " } else { "" };
            let (now, copy) = if p.is_alias { (format!("self.{f}(cx, c)"), format!("self.{f}(cx, c)")) } else { (format!("self.{f}"), format!("self.{f}.clone()")) };
            let _ = writeln!(o, "        if {loaded}self.dil_saved_{n} != {now} {{\n            self.dil_saved_{n} = {copy};\n            {}\n        }}", Self::persist_store(p, &self.persist_key(&c.name, p), &format!("self.dil_saved_{n}")));
        }
        o
    }

    /// Whether a component, or one it holds, persists anything: its holder then has it
    /// look each frame.
    pub(super) fn persists(&self, c: CompId) -> bool {
        fn walk(em: &Emitter<'_>, e: ElemId, depth: u32) -> bool {
            let el = em.el(e);
            el.children.iter().any(|&k| walk(em, k, depth))
                || (depth < 16
                    && el.instance_of.is_some_and(|ci| {
                        let held = &em.f.components[ci.idx()];
                        held.props.iter().any(|p| p.persist) || held.root.is_some_and(|r| walk(em, r, depth + 1))
                    }))
        }
        let comp = &self.f.components[c.idx()];
        comp.props.iter().any(|p| p.persist) || comp.root.is_some_and(|r| walk(self, r, 0))
    }
}
