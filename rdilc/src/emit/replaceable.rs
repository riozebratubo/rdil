//! `property function` (dil_emit.cpp's dil_over_<fn>_): a function the holder of an
//! instance may give another body. DIL keeps a pointer to it in the instance; here, as a
//! signal does (D27), the call asks what holds the component, which answers when it gave
//! this instance one.

use super::{Emitter, snake};
use crate::ast::{CompId, Component, Element, FuncDecl, Handler, HandlerKind, TypeKind};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn over_name(fd: &FuncDecl) -> String {
        snake(&fd.name).trim_start_matches("r#").to_string()
    }

    /// What the function answers, as Rust: "()" for none.
    fn over_ret(&self, fd: &FuncDecl) -> String {
        if matches!(fd.ret.kind, TypeKind::Void | TypeKind::Unknown) { "()".to_string() } else { self.rust_type(&fd.ret) }
    }

    fn over_params(&self, fd: &FuncDecl) -> String {
        fd.params.iter().enumerate().map(|(i, p)| format!(", a{i}: {}", self.rust_type(&p.ty))).collect()
    }

    /// In `{name}Up`.
    pub(super) fn override_up_methods(&self, o: &mut String, c: &Component) {
        let name = &c.name;
        for fd in c.funcs.iter().filter(|f| f.replaceable) {
            let _ = writeln!(o, "    fn over_{}(&mut self, cx: &mut Cx, c: &Ctx, from: &mut {name}{}) -> Option<{}> {{\n        None\n    }}", Self::over_name(fd), self.over_params(fd), self.over_ret(fd));
            // `f != null`: whether the holder gave this instance a body
            let _ = writeln!(o, "    fn has_over_{}(&self, from: &{name}) -> bool {{\n        let _ = from;\n        false\n    }}", Self::over_name(fd));
        }
    }

    /// In `impl {held}Up for {holder}With`: the bodies given to instances of that type.
    pub(super) fn override_up_forward(&self, o: &mut String, ci: CompId, handlers: &[(&'a Element, &'a Handler)]) {
        let held = &self.f.components[ci.idx()];
        for fd in held.funcs.iter().filter(|f| f.replaceable) {
            let given: Vec<&(&Element, &Handler)> = handlers
                .iter()
                .filter(|(e, h)| e.instance_of == Some(ci) && h.kind == HandlerKind::FuncOverride && h.func_of.is_some_and(|r| crate::sema::members::func_decl(self.f, r).name == fd.name))
                .collect();
            if given.is_empty() {
                continue;
            }
            // (a body given to the copies of a view's block answers for them all)
            let mine: Vec<String> = given.iter().filter(|(e, _)| e.owning_repeat.is_none()).map(|(e, _)| format!("from.owner() == self.this.{}_owner", self.var(e))).collect();
            let any_copy = given.iter().any(|(e, _)| e.owning_repeat.is_some());
            let test = if any_copy { "true".to_string() } else { mine.join(" || ") };
            let _ = writeln!(o, "    fn has_over_{}(&self, from: &{}) -> bool {{\n        let _ = from;\n        {test}\n    }}", Self::over_name(fd), held.name);
            let args: String = (0..fd.params.len()).map(|i| format!(", a{i}.clone()")).collect();
            let _ = writeln!(o, "    fn over_{}(&mut self, cx: &mut Cx, c: &Ctx, from: &mut {}{}) -> Option<{}> {{", Self::over_name(fd), held.name, self.over_params(fd), self.over_ret(fd));
            for (e, h) in given {
                if let Some(b) = e.owning_repeat.map(|b| self.el(b)) {
                    // a copy's: the one holding who asked
                    let (v, places) = (self.var(e), format!("{}, k{}", self.outer_args(b), b.repeat_index));
                    o.push_str(&self.each_copy(e, "self.this.", &|p| format!("        if from.owner() == {p}{v}_owner {{\n            let dil_h = {p}{v};\n            return Some(dil_h.lend(cx, from, |cx| self.this.h{}(cx, c, &mut *self.up{places}{args})));\n        }}\n", h.index)));
                    continue;
                }
                // (the instance that asked is lent to the store while its body runs, D65)
                let _ = writeln!(o, "        if from.owner() == self.this.{0}_owner {{\n            let dil_h = self.this.{0};\n            return Some(dil_h.lend(cx, from, |cx| self.this.h{1}(cx, c, &mut *self.up{args})));\n        }}", self.var(e), h.index);
            }
            let _ = writeln!(o, "        None\n    }}");
        }
    }

    /// At the top of a replaceable function: the holder's body, when it gave one.
    pub(super) fn override_ask(&self, fd: &FuncDecl) -> String {
        if !fd.replaceable {
            return String::new();
        }
        let args: String = fd.params.iter().map(|p| format!(", p_{}.clone()", snake(&p.name).trim_start_matches("r#"))).collect();
        format!("        if let Some(dil_r) = up.over_{}(cx, c, self{args}) {{\n            return dil_r;\n        }}\n", Self::over_name(fd))
    }

    /// The parameters and the answer of the handler that is a given body.
    pub(super) fn override_signature(&self, e: &Element, h: &Handler) -> (String, Option<crate::ast::Type>) {
        // (the instance that asked is lent to the store while this runs, D65: no `from`)
        let _ = e;
        let mut params = String::new();
        let Some(fd) = h.func_of.map(|r| crate::sema::members::func_decl(self.f, r)) else { return (params, None) };
        for (i, p) in fd.params.iter().enumerate() {
            let own = h.param_names.get(i).unwrap_or(&p.name);
            let _ = write!(params, ", mut p_{}: {}", snake(own).trim_start_matches("r#"), self.rust_type(&p.ty));
        }
        (params, (!matches!(fd.ret.kind, TypeKind::Void | TypeKind::Unknown)).then(|| fd.ret.clone()))
    }
}
