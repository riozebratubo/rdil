//! A component's functions the runtime is handed to call back (DECISIONS D59).
//!
//! dilc has nothing like it: a C++ native body gives the runtime a lambda over `void*`.
//! Here a native body writes `self.fire_<function>()`, which is a `Fire` naming the
//! function: the component's owner number and `rdil_ui::call::CALL_BASE` + its place
//! among the functions so named. The runtime calls it through the dispatcher it holds
//! (rdil_ui::call::call), with the arguments and the answer in a `Call`.
//!
//! What is written for it:
//!
//! - `dil_call`, which turns a `Call` into the function's own arguments and its answer
//!   back, and an arm in `dispatch()` that reaches it;
//! - `dil_fire_out`, what a native body's own dispatcher is (`self.with_dispatch` in
//!   native.rs): the component itself and what it holds through `dispatch()`, anything
//!   else by climbing to the root as a signal does (D50) and walking down from there;
//! - at the top of `dil_walk`, the owner of a fire sent that way runs it.
//!
//! Only functions a native body of the same component names are callable: nothing is
//! written for a component that hands the runtime nothing.

use super::{Emitter, snake};
use crate::ast::{FuncDecl, TypeKind};
use crate::sema::info::Info;
use std::fmt::Write as _;

impl Emitter<'_> {
    /// Every native text of the component: its functions' and its handlers'.
    fn native_text(&self, info: &Info) -> String {
        let Some(c) = info.comp.map(|c| &self.f.components[c.idx()]) else { return String::new() };
        let mut all = String::new();
        for f in c.funcs.iter().filter(|f| f.is_native) {
            all.push_str(&f.native);
            all.push('\n');
        }
        for &e in &info.elements {
            for h in self.el(e).handlers.iter().filter(|h| h.is_native) {
                all.push_str(&h.native);
                all.push('\n');
            }
        }
        all
    }

    /// Whether `text` names `word` as a whole identifier.
    fn names(text: &str, word: &str) -> bool {
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        text.match_indices(word).any(|(at, _)| !text[..at].chars().next_back().is_some_and(ident) && !text[at + word.len()..].chars().next().is_some_and(ident))
    }

    /// The functions a native body hands to the runtime, in the order declared: the k-th
    /// is `CALL_BASE + k`.
    pub(super) fn callable(&self, info: &Info) -> Vec<&FuncDecl> {
        let Some(c) = info.comp.map(|c| &self.f.components[c.idx()]) else { return Vec::new() };
        let text = self.native_text(info);
        if !text.contains("fire_") {
            return Vec::new();
        }
        c.funcs.iter().filter(|f| Self::names(&text, &format!("fire_{}", snake(&f.name).trim_start_matches("r#")))).collect()
    }

    /// Whether dispatch() has anything to match for calls.
    pub(super) fn has_calls(&self, info: &Info) -> bool {
        !self.callable(info).is_empty()
    }

    /// The arm of `dispatch()`'s own match.
    pub(super) fn call_arm(&self, info: &Info) -> String {
        if !self.has_calls(info) {
            return String::new();
        }
        // (fired with nothing -- a popup's on_dismiss, which the runtime fires as it does a
        // handler -- it is called with no arguments)
        "                dil_i if (rdil_ui::call::CALL_BASE..rdil_ui::call::CALL_END).contains(&dil_i) => {\n                    if let Args::Call(dil_a) = args {\n                        self.dil_call(cx, c, dil_i - rdil_ui::call::CALL_BASE, dil_a, up);\n                    } else {\n                        let mut dil_a = rdil_ui::call::Call::new();\n                        self.dil_call(cx, c, dil_i - rdil_ui::call::CALL_BASE, &mut dil_a, up);\n                    }\n                }\n".to_string()
    }

    /// `fire_<function>()` of the native view, one a callable function.
    pub(super) fn fire_accessors(&self, o: &mut String, info: &Info) {
        for (k, fd) in self.callable(info).iter().enumerate() {
            let n = snake(&fd.name);
            let n = n.trim_start_matches("r#");
            let _ = writeln!(o, "    /// `{}`, for the runtime to call back (D59).\n    pub fn fire_{n}(&self) -> Fire {{\n        Fire {{ owner: self.this.owner(), index: rdil_ui::call::CALL_BASE + {k} }}\n    }}", fd.name);
        }
    }

    /// `dil_call` and `dil_fire_out`, among the component's methods.
    pub(super) fn call_defs(&self, o: &mut String, info: &Info, name: &str) {
        let callable = self.callable(info);
        if !callable.is_empty() {
            let _ = writeln!(o, "\n    /// A function of this component the runtime was handed (D59): the call's arguments\n    /// as the function's own, and its answer back.\n    #[allow(unused_variables, unused_mut, clippy::all)]\n    fn dil_call(&mut self, cx: &mut Cx, c: &Ctx, which: u32, a: &mut rdil_ui::call::Call, up: &mut dyn {name}Up) {{\n        a.ran = true;\n        match which {{");
            for (k, fd) in callable.iter().enumerate() {
                let n = snake(&fd.name);
                let n = n.trim_start_matches("r#");
                let (mut args, mut num) = (String::new(), 0usize);
                for p in &fd.params {
                    let at = num.min(3);
                    match p.ty.kind {
                        TypeKind::Bool => {
                            let _ = write!(args, ", a.n[{at}] != 0.0");
                            num += 1;
                        }
                        TypeKind::Int => {
                            let _ = write!(args, ", a.n[{at}] as i32");
                            num += 1;
                        }
                        TypeKind::Real => {
                            let _ = write!(args, ", a.n[{at}]");
                            num += 1;
                        }
                        TypeKind::String => args.push_str(", a.text.clone()"),
                        TypeKind::Handle | TypeKind::Element => args.push_str(", a.item"),
                        _ => {
                            // (a hook's arguments are the runtime's: numbers, a handle, a text)
                            let _ = write!(args, ", {}", self.todo("a function the runtime calls with a parameter of this type"));
                        }
                    }
                }
                let up = if self.takes_up(fd) { ", up" } else { "" };
                let called = format!("self.fn_{n}(cx, c{up}{args})");
                let arm = match fd.ret.kind {
                    TypeKind::Void | TypeKind::Unknown => format!("{{ {called}; }}"),
                    TypeKind::Bool => format!("{{ a.ret = if {called} {{ 1.0 }} else {{ 0.0 }}; }}"),
                    TypeKind::Int => format!("{{ a.ret = f64::from({called}); }}"),
                    TypeKind::Real => format!("{{ a.ret = {called}; }}"),
                    TypeKind::String => format!("{{ a.ret_text = {called}; }}"),
                    _ => format!("{{ {}; }}", self.todo("a function the runtime calls that answers with this type")),
                };
                let _ = writeln!(o, "            {k} => {arm}");
            }
            let _ = writeln!(o, "            _ => {{ a.ran = false; }}\n        }}\n    }}");
        }
        // (what a native body's dispatcher is: every component has one, as every one has dil_walk)
        let _ = writeln!(
            o,
            "\n    /// A fire from inside this component, while it runs (D59): its own and what it\n    /// holds here; anything else from the root down, as a signal goes (D50).\n    pub fn dil_fire_out(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args, up: &mut dyn {name}Up) {{\n        if self.dispatch(cx, c, f, args, up) {{\n            return;\n        }}\n        let dil_sent = rdil_ui::signals::Signal::new(rdil_ui::call::SIGNAL, rdil_ui::call::Sent::new(f, std::mem::replace(args, Args::None)));\n        up.dil_global(cx, c, &dil_sent, self, rdil_ui::signals::Path::Top);\n        if let Some(dil_s) = dil_sent.into_args::<rdil_ui::call::Sent>() {{\n            let dil_done = dil_s.done();\n            *args = dil_s.into_args();\n            // taken apart with nothing above it: the fire waits for the frame (D67)\n            if !dil_done && cx.tree.tearing_down() {{\n                cx.tree.note_fire(f, std::mem::replace(args, Args::None));\n            }}\n        }}\n    }}"
        );
    }

    /// At the top of `dil_walk`: a fire sent from inside a running component is run by its
    /// owner, and looked at by nobody after.
    pub(super) fn walk_sent() -> &'static str {
        "        if let Some(dil_s) = e.args::<rdil_ui::call::Sent>(rdil_ui::call::SIGNAL) {\n            if dil_s.done() {\n                return;\n            }\n            if dil_s.f.owner == self.owner {\n                let mut dil_a = dil_s.take();\n                self.dispatch(cx, c, dil_s.f, &mut dil_a, up);\n                dil_s.give_back(dil_a);\n                return;\n            }\n        }\n"
    }
}
