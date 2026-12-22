//! A component a data-built tree may name (DIL's dil_app DYNAMIC, dil_emit.cpp's
//! dyn_entry): when the build names it (`--dyn <Name>`), rdilc writes its entry for
//! rdil_ui::dynamic -- a setter for each property a document can write (int, real, bool,
//! string, color; not readonly, not bound), its callbacks without parameters, and how one
//! is made into a created list -- registered as the program starts (dil_module_init). The
//! component is compiled with reflection (`reflects`), which the dynamic module drives it
//! through.
//!
//! And the component a Host is written in makes the component nodes the Host shows into
//! its created list, at its sync (`host_adopt`), which drives them from then on.

use super::{Emitter, rust_str};
use crate::ast::TypeKind;
use crate::sema::info::Info;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn dyn_named(&self, name: &str) -> bool {
        self.opt.dyn_components.iter().any(|n| n == name)
    }

    /// The entry of this file's DYNAMIC components.
    pub(super) fn dyn_entries(&self, o: &mut String) {
        for info in self.infos {
            let Some(ci) = info.comp else { continue };
            let c = &self.f.components[ci.idx()];
            if c.imported || !self.dyn_named(&c.name) {
                continue;
            }
            self.dyn_entry(o, info);
        }
    }

    /// What dil_module_init registers.
    pub(super) fn dyn_inits(&self) -> String {
        let mut out = String::new();
        for info in self.infos {
            let Some(ci) = info.comp else { continue };
            let c = &self.f.components[ci.idx()];
            if !c.imported && self.dyn_named(&c.name) {
                let _ = writeln!(out, "    rdil_ui::dynamic::add_component(&dyn_{}::DEF);", c.name);
            }
        }
        out
    }

    fn dyn_entry(&self, o: &mut String, info: &Info) {
        let Some(ci) = info.comp else { return };
        let c = &self.f.components[ci.idx()];
        let vtype = |t: TypeKind| match t {
            TypeKind::Real => Some("Real"),
            TypeKind::Int => Some("Int"),
            TypeKind::Bool => Some("Bool"),
            TypeKind::String => Some("String"),
            TypeKind::Color => Some("Color"),
            _ => None,
        };
        let name = &c.name;
        let _ = writeln!(o, "\n// ---- {name} for data-built trees (DYNAMIC) ----\n#[allow(non_snake_case, dead_code)]\npub mod dyn_{name} {{\n    use rdil_ui::dynamic::{{PropDef, Target, VType, Value}};");
        let mut defs = Vec::new();
        for p in &c.props {
            let Some(vt) = vtype(p.ty.kind) else { continue };
            if p.hidden || p.readonly || p.is_default {
                continue;
            }
            // a property its own binding works out is not a document's to write
            if !p.is_alias && usize::try_from(p.slot).ok().and_then(|s| info.slots.get(s)).is_some_and(|s| s.derived) {
                continue;
            }
            let f: String = p.name.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect();
            let _ = writeln!(o, "    fn set_{f}(t: &mut Target, v: &Value, _: f32) {{\n        rdil_ui::dynamic::component_write(t, {}, v);\n    }}", rust_str(&p.name));
            defs.push(format!("        PropDef {{ name: {}, ty: VType::{vt}, length: false, geometry: false, set: set_{f}, enum_names: &[] }},", rust_str(&p.name)));
        }
        let sigs: Vec<String> = c.callbacks.iter().filter(|k| k.params.is_empty()).map(|k| rust_str(&k.name)).collect();
        let _ = writeln!(
            o,
            "    const PROPS: &[PropDef] = &[\n{}\n    ];\n\n    /// One made into `into` through the owner's created list.\n    fn make(cx: &mut rdil_ui::Cx, c: &rdil_ui::Ctx, created: &mut rdil_ui::created::Created, into: rdil_ui::ItemId) -> Option<(rdil_ui::ItemId, rdil_ui::reflect::CompRef)> {{\n        let h = super::{name}::create(cx, None);\n        let root = created.add(cx, c, h, into, -1)?;\n        Some((root, rdil_ui::reflect::CompRef::of(h)))\n    }}\n\n    pub static DEF: rdil_ui::dynamic::ComponentDef = rdil_ui::dynamic::ComponentDef {{ name: {}, make, props: PROPS, signals: &[{}] }};\n}}",
            defs.join("\n"),
            rust_str(name),
            sigs.join(", ")
        );
    }

    /// A Host written in this component: the component nodes it shows made into this
    /// component's created list, in sync().
    pub(super) fn host_adopt(&self, info: &Info) -> String {
        let mut out = String::new();
        if self.opt.dyn_components.is_empty() {
            return out;
        }
        for e in info.elements.iter().map(|&e| self.el(e)).filter(|e| e.kind == "Host" && e.instance_of.is_none()) {
            if e.owning_repeat.is_some() {
                self.todo("a Host in a repeated block");
                continue;
            }
            let _ = writeln!(out, "        rdil_ui::dynamic::adopt_components(cx, c, &mut self.dil_created, {});", self.item(e));
        }
        out
    }

    /// Whether a component writes a Host: it keeps a created list for the components the
    /// Host shows.
    pub(super) fn has_host(&self, info: &Info) -> bool {
        !self.opt.dyn_components.is_empty() && info.elements.iter().any(|&e| {
            let e = self.el(e);
            e.kind == "Host" && e.instance_of.is_none()
        })
    }
}
