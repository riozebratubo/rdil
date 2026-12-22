//! `global X controller` (DECISIONS D51; dil_emit.cpp's controller_interface): the
//! functions written with no body are a trait the app implements and registers per
//! context, `X::set_controller(cx, Box<dyn XController>)`. With none registered a call
//! says so once and answers the type's default.

use super::{Emitter, snake};
use crate::ast::{FuncDecl, GlobalDecl, TypeKind};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn controller_params(&self, f: &FuncDecl) -> (String, String) {
        let params = f.params.iter().map(|p| format!(", {}: {}", snake(&p.name), self.rust_type(&p.ty))).collect();
        let args = f.params.iter().map(|p| format!(", {}", snake(&p.name))).collect();
        (params, args)
    }

    fn controller_ret(&self, f: &FuncDecl) -> String {
        if matches!(f.ret.kind, TypeKind::Void | TypeKind::Unknown) { String::new() } else { format!(" -> {}", self.rust_type(&f.ret)) }
    }

    /// The trait, and what the global keeps the registered one in.
    pub(super) fn controller_types(&self, o: &mut String, g: &GlobalDecl) {
        if !g.controller {
            return;
        }
        let name = &g.name;
        let _ = writeln!(o, "\n/// What {name}'s body-less functions go to: the app's, registered with\n/// `{name}::set_controller`.\npub trait {name}Controller {{");
        for f in g.funcs.iter().filter(|f| f.dispatched) {
            let (params, _) = self.controller_params(f);
            let _ = writeln!(o, "    fn {}(&self, cx: &mut Cx{params}){};", snake(&f.name), self.controller_ret(f));
        }
        let _ = writeln!(o, "}}\n\n#[derive(Clone, Default)]\npub struct {name}Registered(Option<Rc<dyn {name}Controller>>);\n\nimpl std::fmt::Debug for {name}Registered {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{\n        f.write_str(if self.0.is_some() {{ \"registered\" }} else {{ \"none\" }})\n    }}\n}}");
    }

    /// In the global's impl: registering, and each function's way to the registered one.
    pub(super) fn controller_methods(&self, o: &mut String, g: &GlobalDecl) {
        if !g.controller {
            return;
        }
        let name = &g.name;
        let _ = writeln!(o, "    pub fn set_controller(cx: &mut Cx, c: std::boxed::Box<dyn {name}Controller>) {{\n        cx.global::<{name}>().dil_controller.replace({name}Registered(Some(Rc::from(c))));\n    }}");
        for f in g.funcs.iter().filter(|f| f.dispatched) {
            let (params, args) = self.controller_params(f);
            let n = snake(&f.name);
            let plain = n.trim_start_matches("r#");
            let said = format!("dil: {name}.{}(): no controller registered ({name}::set_controller)", f.name);
            let default = if self.controller_ret(f).is_empty() { "" } else { "\n        Default::default()" };
            let _ = writeln!(o, "    pub fn fn_{plain}(cx: &mut Cx{params}){} {{\n        let dil_c = cx.global::<{name}>().dil_controller.borrow().0.clone();\n        if let Some(dil_c) = dil_c {{\n            return dil_c.{n}(cx{args});\n        }}\n        thread_local! {{\n            static SAID: std::cell::Cell<bool> = const {{ std::cell::Cell::new(false) }};\n        }}\n        if !SAID.with(|s| s.replace(true)) {{\n            eprintln!({});\n        }}{default}\n    }}", self.controller_ret(f), super::rust_str(&said));
        }
    }
}
