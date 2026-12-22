//! `global X reflect` (dil_emit.cpp's global_reflection_table): its properties by name, in
//! every build, shaped as a component's `Reflect`: `PROPS`, `dil_prop` and `dil_set_prop`.
//! The kinds `rdil_ui::reflect::Value` holds (D83: the .dil's enums and structs too); a list
//! is left out of the table.

use super::{Emitter, rust_str};
use crate::ast::{GlobalDecl, PropDecl};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn reflected_kind(&self, p: &PropDecl) -> Option<&'static str> {
        self.reflectable(&p.ty).then(|| Self::reflect_kind(&p.ty))
    }

    /// Whether the global gets its table: `global X reflect`, or any global in a --hooks
    /// build (DIL's DIL_PREVIEW table lists every global of the files the preview has).
    pub(super) fn reflects_global(&self, g: &GlobalDecl) -> bool {
        g.reflect || self.opt.hooks
    }

    /// In the global's impl.
    pub(super) fn global_reflection(&self, o: &mut String, g: &GlobalDecl) {
        if !self.reflects_global(g) {
            return;
        }
        let (mut table, mut gets, mut sets) = (String::new(), String::new(), String::new());
        for p in &g.props {
            let Some(kind) = self.reflected_kind(p) else { continue };
            let f = self.prop_field(&p.name);
            let name = rust_str(&p.name);
            let _ = writeln!(table, "        PropInfo {{ name: {name}, ty: ValueType::{kind}, readonly: {}, settable: {} }},", p.readonly || p.derived, !p.derived);
            let _ = writeln!(gets, "            {name} => Some(rdil_ui::reflect::Reflected::to_value(&Self::{f}(cx))),");
            if !p.derived {
                let n = f.trim_start_matches("r#");
                let _ = writeln!(sets, "            {name} => match <{} as rdil_ui::reflect::Reflected>::from_value(v) {{\n                Some(x) => {{\n                    Self::set_{n}(cx, x);\n                    true\n                }}\n                None => false,\n            }},", self.rust_type(&p.ty));
            }
        }
        let _ = writeln!(o, "    pub const PROPS: &'static [PropInfo] = &[\n{table}    ];\n");
        let _ = writeln!(o, "    /// A property's value, by the name the .dil gives it.\n    #[allow(unused_variables)]\n    pub fn dil_prop(cx: &Cx, name: &str) -> Option<Value> {{\n        match name {{\n{gets}            _ => None,\n        }}\n    }}\n");
        let _ = writeln!(o, "    /// Through the setter. False: no such property, a binding's, or another type's value.\n    #[allow(unused_variables)]\n    pub fn dil_set_prop(cx: &mut Cx, name: &str, v: &Value) -> bool {{\n        match name {{\n{sets}            _ => false,\n        }}\n    }}\n");
    }
}
