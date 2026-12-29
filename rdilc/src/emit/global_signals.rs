//! A `global`'s signals (DECISIONS D41). DIL keeps each signal's listeners in a static and
//! calls them at once, in the order they connected. rdil has no statics: an emit climbs
//! `up` to the root, which calls every listener down its own tree before the emit returns.
//!
//! Connect order is the order DIL's constructors make: a held component's listeners before
//! its holder's, held ones in the order written. So `dil_walk` visits what a component
//! holds and then runs its own handlers.
//!
//! The components on the way up are running, so they cannot be reached through their
//! handles: they go along in a `DilPath`, as D27 hands a signal's sender along.

use super::{Emitter, snake};
use crate::ast::{Element, Expr, HandlerKind};
use crate::sema::info::Info;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// A signal's id, from the names that declare it (FNV-1a): every file computes the
    /// same one.
    pub(super) fn signal_id(kind: char, owner: &str, signal: &str) -> u64 {
        format!("{kind}:{owner}.{signal}").bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
    }

    pub(super) fn global_id(global: &str, signal: &str) -> String {
        format!("{:#x}u64", Self::signal_id('G', global, signal))
    }

    /// The tuple a signal's arguments travel as.
    pub(super) fn args_type(&self, params: impl Iterator<Item = String>) -> String {
        format!("({})", params.map(|t| format!("{t},")).collect::<String>())
    }

    /// In `{name}Up`: the root's is the walk itself.
    pub(super) fn global_up_method(&self, o: &mut String, name: &str) {
        let _ = writeln!(o, "    fn dil_global(&mut self, cx: &mut Cx, c: &Ctx, e: &rdil_ui::signals::Signal, from: &mut {name}, mut below: rdil_ui::signals::Path<'_>) {{\n        from.dil_walk(cx, c, e, &mut NoUp, &mut below);\n    }}");
    }

    /// In `impl {held}Up for {name}With`: on up, this component joining the path.
    pub(super) fn global_up_forward(&self, o: &mut String, name: &str, held: &str) {
        let _ = writeln!(o, "    fn dil_global(&mut self, cx: &mut Cx, c: &Ctx, e: &rdil_ui::signals::Signal, from: &mut {held}, below: rdil_ui::signals::Path<'_>) {{\n        let dil_id = from.dil_me();\n        self.up.dil_global(cx, c, e, &mut *self.this, rdil_ui::signals::Path::through(from, dil_id, below));\n    }}");
        let _ = name;
    }

    /// The component's `dil_walk`: another file's holder calls it too.
    pub(super) fn global_walk(&self, o: &mut String, info: &Info, name: &str, handlers: &[(&'a Element, &'a crate::ast::Handler)]) {
        let _ = writeln!(o, "\n    #[allow(unused_variables, unused_mut, clippy::all)]\n    pub fn dil_walk(&mut self, cx: &mut Cx, c: &Ctx, e: &rdil_ui::signals::Signal, up: &mut dyn {name}Up, below: &mut rdil_ui::signals::Path<'_>) {{");
        o.push_str(Self::walk_sent());
        // (a copy connects when it is made, after the constructor: its own come last,
        // what it holds before what it hears)
        let mut copies = String::new();
        let held: Vec<&Element> = info.elements.iter().map(|&id| self.el(id)).filter(|e| e.instance_of.is_some()).collect();
        let direct: Vec<&Element> = held.iter().copied().filter(|e| e.owning_repeat.is_none()).collect();
        o.push_str(&self.walk_kids(&direct));
        for &e in held.iter().filter(|e| e.owning_repeat.is_some()) {
            copies.push_str(&self.each_copy(e, "self.", &|row| self.walk_kid(e, row)));
        }
        for (e, h) in handlers {
            let (HandlerKind::Signal, Some(g), Some(sig)) = (h.kind, h.signal_global, h.signal_of) else { continue };
            let decl = crate::sema::members::callback_decl(self.f, sig);
            let id = Self::global_id(&self.f.globals[g.idx()].name, &decl.name);
            let types = self.args_type(decl.params.iter().map(|p| self.rust_type(&p.ty)));
            let names: String = (0..decl.params.len()).map(|i| format!("a{i},")).collect();
            // (a Connections' function may name fewer; its handler takes them all)
            let args: String = (0..decl.params.len()).map(|i| format!(", a{i}.clone()")).collect();
            let places = e.owning_repeat.map(|b| self.el(b)).map_or(String::new(), |b| format!("{}, k{}", self.outer_args(b), b.repeat_index));
            // (the path stays lent while it runs: an emit from it reaches the running ones)
            let call = format!("        if let Some(({names})) = e.args::<{types}>({id}) {{\n            rdil_ui::signals::lend_path(cx, &mut *below, &mut |cx| {{\n                self.h{}(cx, c, up{places}{args});\n            }});\n        }}\n", h.index);
            if e.owning_repeat.is_some() {
                if let Some(b) = e.owning_repeat.map(|b| self.el(b)) {
                    copies.push_str(&self.each_hearing(b, None, "self.", &|_| call.clone()));
                }
            } else {
                o.push_str(&call);
            }
        }
        self.conn_walk(o, info, name);
        o.push_str(&copies);
        let _ = writeln!(o, "    }}");
    }

    /// In build(): what native code emitted since the last frame (D41).
    pub(super) fn global_queued(&self) -> String {
        "        while let Some(dil_e) = cx.take_global_emit::<rdil_ui::signals::Signal>() {\n            self.dil_walk(cx, c, &dil_e, &mut NoUp, &mut rdil_ui::signals::Path::Top);\n            rdil_ui::signals::hear_global(cx, dil_e);\n        }\n".to_string()
    }

    /// A global's native functions, and for each signal what native code emits it with.
    pub(super) fn global_functions(&self, o: &mut String, g: &crate::ast::GlobalDecl) {
        if g.funcs.is_empty() && g.signals.is_empty() {
            return;
        }
        let name = &g.name;
        let _ = writeln!(o, "\n#[allow(unused_variables, unused_mut, clippy::all)]\nimpl {name} {{");
        // (a controller's body-less ones are controller.rs's)
        for f in g.funcs.iter().filter(|f| !(g.controller && f.dispatched)) {
            if !f.is_native || f.dispatched || f.replaceable || f.params.iter().any(|p| p.by_ref) {
                self.todo("a dispatched, replaceable or keyed function of a global");
                continue;
            }
            let params: String = f.params.iter().map(|p| format!(", {}: {}", snake(&p.name), self.rust_type(&p.ty))).collect();
            let ret = if f.ret.kind == crate::ast::TypeKind::Void { String::new() } else { format!(" -> {}", self.rust_type(&f.ret)) };
            // (the body is the app's own Rust: the Cx is what it reaches the app by, D31.
            // One that says `reads(...)` writes nothing, and is called where the context
            // is only lent to read: a binding, a global's initial value.)
            let _ = writeln!(o, "    pub fn fn_{}(cx: &{}Cx{params}){ret} {{\n{}\n    }}", snake(&f.name).trim_start_matches("r#"), if f.has_reads && !f.bound { "" } else { "mut " }, f.native);
        }
        for s in &g.signals {
            let params: String = s.params.iter().enumerate().map(|(i, p)| format!(", a{i}: {}", self.rust_type(&p.ty))).collect();
            let args: Vec<String> = (0..s.params.len()).map(|i| format!("a{i}")).collect();
            // the revision moves before anyone hears, so a listener reading it sees the new one
            let bump = if self.notified(g, &s.name).is_empty() { String::new() } else { format!("{name}::dil_bump_{}(cx, &a0);\n        ", snake(&s.name).trim_start_matches("r#")) };
            let types = self.args_type(s.params.iter().map(|p| self.rust_type(&p.ty)));
            let _ = writeln!(o, "    /// Rust hearing `{}` beside the .dil's handlers (DIL's `{}_signal().connect()`), until the\n    /// connection is disconnected.\n    pub fn on_{}(cx: &mut Cx, f: impl FnMut(&mut Cx, &{types}) + 'static) -> rdil_ui::signals::Connection {{\n        rdil_ui::signals::listen(cx, rdil_ui::signals::ListenKey::Global({}), f)\n    }}", s.name, s.name, snake(&s.name).trim_start_matches("r#"), Self::global_id(name, &s.name));
            let _ = writeln!(o, "    /// from native code: heard at the top of the next frame\n    pub fn {}(cx: &mut Cx{params}) {{\n        {bump}cx.queue_global_emit(std::boxed::Box::new(rdil_ui::signals::Signal::new::<{}>({}, ({}))));\n    }}", snake(&s.name).trim_start_matches("r#"), self.args_type(s.params.iter().map(|p| self.rust_type(&p.ty))), Self::global_id(name, &s.name), args.iter().map(|a| format!("{a},")).collect::<String>());
        }
        let _ = writeln!(o, "}}");
    }

    /// `Clock.stamp(x)`: a global's function, from a handler or a binding.
    pub(super) fn global_call(&self, call: &Expr) -> String {
        let (Some(g), Some(fr)) = (call.global.map(|g| &self.f.globals[g.idx()]), call.func) else { return self.todo("a call of no global's function") };
        let f = crate::sema::members::func_decl(self.f, fr);
        let (lets, names) = self.call_args(call, &f.params);
        format!("{{ {lets}{}::fn_{}(cx{names}) }}", g.name, snake(&f.name).trim_start_matches("r#"))
    }

    /// `Brand.changed(x)`: up to the root, and down to every listener, now.
    pub(super) fn global_emit(&self, call: &Expr) -> String {
        if !self.cur_up.get() {
            return self.todo("a global's signal emitted from a binding");
        }
        let Some(g) = call.global.map(|g| &self.f.globals[g.idx()]) else { return self.todo("a signal of no global") };
        let Some(sig) = g.signals.iter().find(|s| s.name == call.text) else { return self.todo("a signal of no global") };
        let (lets, names) = self.call_args(call, &sig.params);
        let args = names.trim_start_matches(", ");
        // In the handler of an instance's signal that instance is running too: it is lent to
        // the store meanwhile (D65), so the walk reaches it through its handle.
        let below = "rdil_ui::signals::Path::Top".to_string();
        let bump = if self.notified(g, &sig.name).is_empty() { String::new() } else { format!("{}::dil_bump_{}(cx, &({}).clone()); ", g.name, snake(&sig.name).trim_start_matches("r#"), args.split(',').next().unwrap_or("0")) };
        let types = self.args_type(sig.params.iter().map(|p| self.rust_type(&p.ty)));
        let tuple: String = args.split(", ").filter(|a| !a.is_empty()).map(|a| format!("{a},")).collect();
        format!("{{ {lets}{bump}let dil_e = rdil_ui::signals::Signal::new::<{types}>({}, ({tuple})); up.dil_global(cx, c, &dil_e, self, {below}); rdil_ui::signals::hear_global(cx, dil_e); }}", Self::global_id(&g.name, &sig.name))
    }
}
