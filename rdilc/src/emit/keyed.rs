//! A global's `reads(key k) notify sig` functions (dil_emit.cpp's dil_key_rev_*): the
//! global keeps a revision per key, `sig` bumps it, and a component compares it once a
//! frame. A call whose key only its own copy or scope can say goes by every firing.

use super::{Ek, Emitter, snake};
use crate::ast::{FuncDecl, GlobalDecl};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn keyed_funcs(g: &GlobalDecl) -> impl Iterator<Item = &FuncDecl> {
        g.funcs.iter().filter(|f| f.key_reads && f.key_param >= 0)
    }

    fn keyed_name(f: &FuncDecl) -> String {
        snake(&f.name).trim_start_matches("r#").to_string()
    }

    fn key_type(&self, f: &FuncDecl) -> String {
        f.params.get(f.key_param as usize).map_or("i32".to_string(), |p| self.rust_type(&p.ty))
    }

    pub(super) fn keyed_global_fields(&self, o: &mut String, g: &GlobalDecl) {
        for f in Self::keyed_funcs(g) {
            let n = Self::keyed_name(f);
            let _ = writeln!(o, "    dil_krev_{n}: std::cell::RefCell<std::collections::HashMap<{}, u64>>,\n    dil_kctr_{n}: std::cell::Cell<u64>,", self.key_type(f));
        }
    }

    pub(super) fn keyed_global_inits(&self, o: &mut String, g: &GlobalDecl) {
        for f in Self::keyed_funcs(g) {
            let n = Self::keyed_name(f);
            let _ = writeln!(o, "            dil_krev_{n}: Default::default(),\n            dil_kctr_{n}: Default::default(),");
        }
    }

    /// In the global's impl: the revisions' readers, and for each signal what bumps them.
    pub(super) fn keyed_global_methods(&self, o: &mut String, g: &GlobalDecl) {
        let name = &g.name;
        for f in Self::keyed_funcs(g) {
            let (n, ty) = (Self::keyed_name(f), self.key_type(f));
            let _ = writeln!(o, "    pub fn dil_key_rev_{n}(cx: &Cx, k: {ty}) -> u64 {{\n        cx.global::<{name}>().dil_krev_{n}.borrow().get(&k).copied().unwrap_or(0)\n    }}\n    pub fn dil_key_rev_any_{n}(cx: &Cx) -> u64 {{\n        cx.global::<{name}>().dil_kctr_{n}.get()\n    }}");
        }
        for s in &g.signals {
            let bumps: Vec<&FuncDecl> = self.notified(g, &s.name);
            if bumps.is_empty() {
                continue;
            }
            let ty = s.params.first().map_or("i32".to_string(), |p| self.rust_type(&p.ty));
            let _ = writeln!(o, "    pub fn dil_bump_{}(cx: &Cx, k: &{ty}) {{\n        let g = cx.global::<{name}>();", snake(&s.name).trim_start_matches("r#"));
            for f in bumps {
                let n = Self::keyed_name(f);
                let _ = writeln!(o, "        let dil_c = g.dil_kctr_{n}.get() + 1;\n        g.dil_kctr_{n}.set(dil_c);\n        g.dil_krev_{n}.borrow_mut().insert(k.clone(), dil_c);");
            }
            let _ = writeln!(o, "    }}");
        }
    }

    /// The keyed functions `signal` is the notify of.
    pub(super) fn notified<'g>(&self, g: &'g GlobalDecl, signal: &str) -> Vec<&'g FuncDecl> {
        Self::keyed_funcs(g).filter(|f| f.notify_signal.is_some_and(|r| crate::sema::members::callback_decl(self.f, r).name == signal)).collect()
    }

    pub(super) fn keyed_fields(&self, o: &mut String, info: &Info) {
        for s in info.slots.iter().filter(|s| s.is_keyed) {
            let _ = writeln!(o, "    /// a keyed read's revision as last polled\n    seen_keyed{}: u64,", s.index);
        }
    }

    pub(super) fn keyed_inits(&self, o: &mut String, info: &Info) {
        for s in info.slots.iter().filter(|s| s.is_keyed) {
            let _ = writeln!(o, "            seen_keyed{}: 0,", s.index);
        }
    }

    fn keyed_rev(&self, s: &Slot) -> Option<String> {
        let g = &self.f.globals[s.keyed_global?.idx()];
        let f = crate::sema::members::func_decl(self.f, s.keyed_func?);
        let n = Self::keyed_name(f);
        Some(match s.keyed_key_expr.as_deref() {
            Some(key) => {
                let ty = &f.params.get(f.key_param as usize)?.ty;
                format!("{{ let dil_k = {}; {}::dil_key_rev_{n}(cx, dil_k) }}", self.as_type(key, ty, Ek::default()), g.name)
            }
            None => format!("{}::dil_key_rev_any_{n}(cx)", g.name),
        })
    }

    /// In bind_sync.
    pub(super) fn keyed_sync(&self, info: &Info, g: &str) -> String {
        let mut out = String::new();
        for s in info.slots.iter().filter(|s| s.is_keyed) {
            let Some(rev) = self.keyed_rev(s) else { continue };
            let _ = writeln!(out, "        {{\n            let dil_v = {rev};\n            if self.seen_keyed{0} != dil_v {{\n                self.seen_keyed{0} = dil_v;\n                self.dirty.or_sparse({g}::MASKS[{g}::{1}]);\n            }}\n        }}", s.index, self.slot_id(s, info));
        }
        out
    }
}
