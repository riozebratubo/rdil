//! Handles and creating while running (dil_emit.cpp's Create, HandleMethod, HandleProp and
//! Created), for rdil-ui's created.rs. A handle is `Option<ItemId>` (DECISIONS D42).
//!
//! So far: `Card.create(container, { }, index)` of a component written in this file, handles
//! in properties, locals and lists, `valid`, `destroy()`, properties and functions through
//! one, `as`, and a container's `count` and `children`. The signals of a created instance
//! reach nothing yet: connect() is refused.

use super::{Emitter, Ek, snake};
use crate::ast::{CompId, Element, Expr, ExprKind, HandlerKind, Stmt, Type, TypeKind};
use crate::sema::info::Info;
use std::fmt::Write as _;
use crate::sema::info::{Connection, Sender};

impl<'a> Emitter<'a> {
    /// Whether anything in the file creates, or reads what was created: this file's own
    /// components, not those it imports (each file decides for its own functions whether
    /// they take `up`).
    pub(super) fn creates(&self) -> bool {
        self.f.components.iter().filter(|c| !c.imported).any(|c| c.root.is_some_and(|r| self.any_target(self.el(r))))
    }

    /// ...the same asked of the file component `comp` came from, as that file answered it
    /// for its own functions: what a call into an instance of it passes (a call from a
    /// file that creates into one that does not passed an `up` its function did not take:
    /// StackView's `get()`, 2026-12-09).
    pub(super) fn creates_in_file_of(&self, comp: crate::ast::CompId) -> bool {
        let Some(of) = self.f.components.get(comp.idx()) else { return self.creates() };
        if !of.imported {
            return self.creates();
        }
        self.f.components.iter().filter(|c| c.imported && c.header == of.header).any(|c| c.root.is_some_and(|r| self.any_target(self.el(r))))
    }

    fn any_target(&self, e: &Element) -> bool {
        // (a Host makes the components its documents name into its owner's list, when the
        // build names any: dyn_components.rs)
        e.create_target || e.push_target || (e.kind == "Host" && e.instance_of.is_none() && !self.opt.dyn_components.is_empty()) || e.children.iter().any(|&k| self.any_target(self.el(k)))
    }

    fn has_targets(&self, info: &Info) -> bool {
        info.elements.iter().any(|&e| self.el(e).create_target || self.el(e).push_target) || self.has_host(info)
    }

    /// The component's own list and what it last saw of it: (struct fields, their values).
    pub(super) fn created_fields(&self, info: &Info) -> (String, String) {
        if !self.has_targets(info) {
            return (String::new(), String::new());
        }
        let (mut decl, mut init) = (String::from("    dil_created: rdil_ui::created::Created,\n"), String::from("            dil_created: Default::default(),\n"));
        for e in info.elements.iter().map(|&e| self.el(e)).filter(|e| e.created_slot >= 0) {
            let _ = writeln!(decl, "    dil_crev_{}: u32,", self.var(e));
            let _ = writeln!(init, "            dil_crev_{}: 0,", self.var(e));
        }
        (decl, init)
    }

    /// In sync(): what was created is brought up, and a container whose set changed is news.
    pub(super) fn created_sync(&self, info: &Info) -> String {
        if !self.has_targets(info) {
            return String::new();
        }
        let g = format!("{}_g", snake(&self.comp_of(info).name));
        self.made.set(true);
        let arms = "            self.dil_made(cx, c, dil_root, &mut Walk::Gone, &mut NoUp);\n";
        // (sync() has no `up`: what a destroyed one emits reaches its creator and below)
        let rows = self.inline_gone(info);
        let mut out = format!("        while let Some(dil_root) = self.dil_created.next_gone(&cx.tree) {{\n{rows}{arms}        }}\n");
        // the components a Host shows, made into the list (dyn_components.rs)
        out.push_str(&self.host_adopt(info));
        out.push_str("        {\n            let dil_hidden = self.st.hidden_in;\n            self.dil_created.sync(cx, c, dil_hidden);\n        }\n");
        for e in info.elements.iter().map(|&e| self.el(e)).filter(|e| e.created_slot >= 0) {
            let (v, it) = (self.var(e), self.item(e));
            let slot = self.slot_id(&info.slots[e.created_slot as usize], info);
            if let Some(b) = e.owning_repeat.map(|b| self.el(b)) {
                // one in a block: the copies' together, and what they say is every copy's
                let sum = self.every_copy_of(b, &format!("dil_r = dil_r.wrapping_add(self.dil_created.revision({it}));"));
                let _ = writeln!(out, "        {{\n            let mut dil_r = 0u32;\n            {sum}\n            if dil_r != self.dil_crev_{v} {{\n                self.dil_crev_{v} = dil_r;\n                self.dirty.or_sparse({g}::MASKS[{g}::{slot}]);\n            }}\n        }}");
                continue;
            }
            let _ = writeln!(out,"        {{\n            let dil_r = self.dil_created.revision({it});\n            if dil_r != self.dil_crev_{v} {{\n                self.dil_crev_{v} = dil_r;\n                self.dirty.or_sparse({g}::MASKS[{g}::{slot}]);\n            }}\n        }}");
        }
        out
    }

    /// The line `text` when this component creates, nothing otherwise.
    pub(super) fn when_creating(&self, info: &Info, text: &str) -> String {
        if self.has_targets(info) { text.to_string() } else { String::new() }
    }

    /// `impl Instance`, so that a component of this file can be created.
    pub(super) fn instance_impl(&self, o: &mut String, name: &str, handlers: &[(&'a Element, &'a crate::ast::Handler)]) {
        let calls: String = handlers.iter().filter(|(e, h)| h.kind == HandlerKind::Destruction && e.owning_repeat.is_none()).map(|(_, h)| format!("            self.h{}(cx, c, up);\n", h.index)).collect();
        // once, whichever comes first: this or dil_destroy (DIL's `dil_gone_ran_`)
        let mut gone = if calls.is_empty() { String::new() } else { format!("        if !std::mem::replace(&mut self.st.gone_ran, true) {{\n{calls}        }}\n") };
        // what it holds goes with it, out of the component store (its items go with the root's)
        let me = self.f.components.iter().find(|c| c.name == name).and_then(|c| c.root);
        if let Some(root) = me {
            self.teardown(self.el(root), &mut gone);
        }
        // a root in the overlay (a Window, a Popup): created into a container, it is not
        // one of its children (DIL's dil_in_overlay_)
        let overlay = if me.is_some_and(|r| self.el(r).overlay) { "\n    fn dil_in_overlay(&self) -> bool {\n        true\n    }" } else { "" };
        let _ = writeln!(
            o,
            "\n#[allow(unused_variables)]\nimpl {name} {{\n    /// Component.onDestruction, with what holds it.\n    pub fn dil_gone(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) {{\n{gone}    }}\n}}\n\n#[allow(unused_variables)]\nimpl rdil_ui::created::Instance for {name} {{\n    fn dil_destroyed(&mut self, cx: &mut Cx, c: &Ctx) {{\n        self.dil_gone(cx, c, &mut NoUp);\n    }}\n    fn dil_take_apart(&mut self, cx: &mut Cx) {{\n        self.dil_destroy(cx);\n    }}\n    fn dil_root(&self) -> ItemId {{\n        self.root()\n    }}\n    fn dil_sync(&mut self, cx: &mut Cx, c: &Ctx, hidden: bool) {{\n        self.sync_if(cx, c, hidden, &mut NoUp);\n    }}\n    fn dil_flush(&mut self, cx: &mut Cx, c: &Ctx, level: usize) -> bool {{\n        self.flush_if(cx, c, level, &mut NoUp)\n    }}\n    fn dil_poll(&mut self, cx: &mut Cx, c: &Ctx) -> bool {{\n        self.poll_scroll(cx, c, &mut NoUp)\n    }}\n    fn dil_waiting(&self, cx: &Cx) -> bool {{\n        self.awake(cx) && self.dil_pending(cx)\n    }}\n    fn dil_moved(&mut self, cx: &mut Cx) -> bool {{\n        self.geo_moved(cx)\n    }}\n    fn dil_changed(&mut self, cx: &mut Cx, c: &Ctx) {{\n        self.run_changed(cx, c, &mut NoUp);\n    }}\n    fn dil_step(&mut self, cx: &mut Cx, c: &Ctx) -> bool {{\n        self.step_anims(cx, c, &mut NoUp)\n    }}\n    fn dil_fire(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool {{\n        self.dispatch(cx, c, f, args, &mut NoUp)\n    }}{overlay}\n}}"
        );
    }

    fn teardown(&self, e: &Element, out: &mut String) {
        if e.repeat {
            return;
        }
        if e.instance_of.is_some() {
            let v = self.var(e);
            let _ = writeln!(out, "        rdil_ui::created::destroy_held(cx, c, self.{v});");
            return;
        }
        for &k in &e.children {
            self.teardown(self.el(k), out);
        }
    }

    /// Whether a handle of component `c` may name the component being written, which is
    /// running and so reached as `self`.
    fn may_be_self(&self, c: CompId) -> bool {
        self.f.components[c.idx()].name == *self.cur_name.borrow()
    }


    /// Every (sender component, signal) connected somewhere in the file.
    fn connected_signals(&self) -> Vec<(CompId, i32)> {
        let mut out: Vec<(CompId, i32)> = Vec::new();
        for cn in self.infos.iter().flat_map(|i| &i.connections) {
            if let Some(from) = cn.from
                && !out.contains(&(from, cn.signal))
            {
                out.push((from, cn.signal));
            }
        }
        out
    }

    pub(super) fn signal_key(&self, from: CompId, signal: i32) -> u32 {
        let c = &self.f.components[from.idx()];
        let id = Self::signal_id('C', &c.name, &c.callbacks[signal as usize].name);
        (id ^ (id >> 32)) as u32
    }

    /// The signal an emit with connected functions walks as, and its arguments' types:
    /// (receiver, function, sender, the signal's own).
    fn conn_signal(&self, from: CompId, signal: i32) -> (String, String) {
        let c = &self.f.components[from.idx()];
        let cb = &c.callbacks[signal as usize];
        let id = format!("{:#x}u64", Self::signal_id('K', &c.name, &cb.name));
        let types = self.args_type(["u32".to_string(), "u32".to_string(), "Option<ItemId>".to_string()].into_iter().chain(cb.params.iter().map(|p| self.rust_type(&p.ty))));
        (id, types)
    }

    /// In `emit_<signal>`, after the holder's own handlers: every connected function, now.
    /// Written for every signal: another file may connect to it.
    pub(super) fn conn_emit(&self, comp: &str, signal: &str, params: usize) -> String {
        let found = self.f.components.iter().enumerate().find(|(_, c)| c.name == comp).and_then(|(i, c)| c.callbacks.iter().position(|cb| cb.name == signal).map(|s| (i, s)));
        let Some((from, s)) = found else { return String::new() };
        let Some(from) = self.comp_id(from) else { return String::new() };
        let (id, types) = self.conn_signal(from, s as i32);
        let args: String = (0..params).map(|i| format!("a{i}.clone(),")).collect();
        if params == 0 {
            return format!("        rdil_ui::signals::tell_connected(cx, self.root(), {}, {id}, &mut |cx, dil_e| up.dil_global(cx, c, dil_e, self, rdil_ui::signals::Path::Top));\n", self.signal_key(from, s as i32));
        }
        format!(
            "        for (dil_to, dil_fn) in cx.tree.connected(self.root(), {}) {{\n            let dil_e = rdil_ui::signals::Signal::new::<{types}>({id}, (dil_to, dil_fn, Some(self.root()),{args}));\n            up.dil_global(cx, c, &dil_e, self, rdil_ui::signals::Path::Top);\n        }}\n",
            self.signal_key(from, s as i32)
        )
    }

    /// In dil_walk: the created ones, then this component's connected functions.
    pub(super) fn conn_walk(&self, o: &mut String, info: &Info, name: &str) {
        if self.has_targets(info) {
            for k in self.f.components.iter() {
                let held = &k.name;
                let _ = writeln!(
                    o,
                    "        if let rdil_ui::signals::Path::At(k, _, rest) = &mut *below\n            && let Some(k) = k.downcast_mut::<{held}>()\n            && self.dil_created.holds_root(&cx.tree, k.root())\n        {{\n            k.dil_walk(cx, c, e, &mut {name}With {{ this: self, up }}, &mut **rest);\n        }}"
                );
            }
            o.push_str(&self.ask_made("Heard(e)", None));
        }
        for (from, signal) in self.connected_signals() {
            let mine: Vec<&Connection> = info.connections.iter().filter(|cn| cn.from == Some(from) && cn.signal == signal).collect();
            if mine.is_empty() {
                continue;
            }
            let params = self.f.components[from.idx()].callbacks[signal as usize].params.len();
            let names: String = (0..params).map(|i| format!("a{i},")).collect();
            let arms = self.conn_arms(&mine, params, name);
            let (id, types) = self.conn_signal(from, signal);
            let _ = writeln!(
                o,
                "        if let Some((dil_to, dil_fn, dil_from,{names})) = e.args::<{types}>({id})\n            && *dil_to == self.owner\n        {{\n            // the sender, running below, lent to the store meanwhile (D66): a function\n            // taking it first reads it through its handle\n            rdil_ui::signals::lend_head(cx, &mut *below, &mut |cx| match *dil_fn {{\n{arms}                _ => {{}}\n            }});\n        }}"
            );
        }
        // a global's signal: what this one connected to it, as it is told
        let mut told = Vec::new();
        for cn in info.connections.iter().filter(|cn| cn.sender == Sender::ViaGlobal) {
            let Some(g) = cn.global.filter(|&g| !told.contains(&(g.idx(), cn.signal))) else { continue };
            told.push((g.idx(), cn.signal));
            let mine: Vec<&Connection> = info.connections.iter().filter(|x| x.sender == Sender::ViaGlobal && x.global == Some(g) && x.signal == cn.signal).collect();
            let global = &self.f.globals[g.idx()];
            let sig = &global.signals[cn.signal as usize];
            let names: String = (0..sig.params.len()).map(|i| format!("a{i},")).collect();
            let types = self.args_type(sig.params.iter().map(|p| self.rust_type(&p.ty)));
            let arms = self.conn_arms(&mine, sig.params.len(), name);
            let _ = writeln!(
                o,
                "        if let Some(({names})) = e.args::<{types}>({}) {{\n            for dil_fn in cx.tree.global_connected({}, self.owner) {{\n                match dil_fn {{\n{arms}                    _ => {{}}\n                }}\n            }}\n        }}",
                Self::global_id(&global.name, &sig.name),
                self.global_key(g.idx(), cn.signal)
            );
        }
    }

    fn global_key(&self, global: usize, signal: i32) -> u32 {
        let g = &self.f.globals[global];
        let id = Self::signal_id('G', &g.name, &g.signals[signal as usize].name);
        (id ^ (id >> 32)) as u32
    }

    /// What a connection calls, as a number: a function's own, or one told by where it
    /// forwards to, so that disconnect() finds it.
    fn conn_id(&self, cn: &Connection) -> Option<u32> {
        match (cn.r#fn, cn.fwd_global) {
            (Some(fr), _) => Some(fr.index),
            (None, Some(g)) => Some(0x2000_0000 | (self.global_key(g.idx(), cn.fwd_global_sig) >> 3)),
            (None, None) => (cn.fwd_own >= 0).then(|| 0x4000_0000 + cn.fwd_own as u32),
        }
    }

    /// The match arms running what is connected, the signal's arguments being `a0`...
    fn conn_arms(&self, mine: &[&Connection], params: usize, name: &str) -> String {
        let mut arms = String::new();
        let mut seen = Vec::new();
        let args: String = (0..params).map(|i| format!(", a{i}.clone()")).collect();
        for cn in mine {
            let Some(id) = self.conn_id(cn).filter(|id| !seen.contains(id)) else { continue };
            seen.push(id);
            let run = if let Some(fr) = cn.r#fn {
                let fd = crate::sema::members::func_decl(self.f, fr);
                let up = if self.takes_up(fd) { ", up" } else { "" };
                let sender = if cn.with_sender { ", *dil_from" } else { "" };
                // (a function may take fewer than the signal carries)
                let taken: String = (0..fd.params.len().saturating_sub(usize::from(cn.with_sender)).min(params)).map(|i| format!(", a{i}.clone()")).collect();
                format!("let _ = self.fn_{}(cx, c{up}{sender}{taken});", snake(&fd.name).trim_start_matches("r#"))
            } else if let Some(g) = cn.fwd_global {
                let global = &self.f.globals[g.idx()];
                let sig = &global.signals[cn.fwd_global_sig as usize];
                let given: Vec<String> = (0..sig.params.len()).map(|i| format!("a{i}.clone()")).collect();
                let types = self.args_type(sig.params.iter().map(|p| self.rust_type(&p.ty)));
                let tuple: String = given.iter().map(|a| format!("{a},")).collect();
                format!("let dil_f = rdil_ui::signals::Signal::new::<{types}>({}, ({tuple})); up.dil_global(cx, c, &dil_f, self, rdil_ui::signals::Path::Top);", Self::global_id(&global.name, &sig.name))
            } else {
                let Some(cb) = self.f.components.iter().find(|c| c.name == name).and_then(|c| c.callbacks.get(cn.fwd_own as usize)) else { continue };
                let given: String = args.split(", ").filter(|s| !s.is_empty()).take(cb.params.len()).map(|s| format!(", {s}")).collect();
                format!("self.emit_{}(cx, c, up{given});", snake(&cb.name).trim_start_matches("r#"))
            };
            let _ = writeln!(arms, "                {id} => {{ {run} }}");
        }
        arms
    }

    /// `sender.signal.connect(f)` and disconnect.
    pub(super) fn handle_connect(&self, e: &Expr) -> String {
        let Some(cn) = self.cur_info().and_then(|i| usize::try_from(e.prop_index).ok().and_then(|at| i.connections.get(at))) else {
            return self.todo("a connection with no entry");
        };
        let Some(id) = self.conn_id(cn) else { return self.todo("a connect to nothing") };
        if cn.sender == Sender::ViaGlobal {
            let Some(g) = cn.global else { return self.todo("a connect of no global") };
            let what = if e.ref_what == b'c' { "connect_global" } else { "disconnect_global" };
            return format!("cx.tree.{what}({}, self.owner, {id})", self.global_key(g.idx(), cn.signal));
        }
        let Some(from) = cn.from else { return self.todo("a connect of no component's signal") };
        let sender = match cn.sender {
            Sender::ViaSelf => "Some(self.root())".to_string(),
            Sender::ViaElement => match cn.elem.map(|el| self.el(el)) {
                // An instance written in the tree: named to the tree as it is connected, so
                // a function taking the sender first finds it by its root (found porting
                // DIL's tests/runtime-signals, R18: `sender.tag` read 0).
                Some(el) if el.instance_of.is_some() && cn.with_sender => {
                    let (at, v) = (self.scope_path(el), self.var(el));
                    format!("{{ let (dil_root, dil_h) = ({at}{v}_root, {at}{v}); cx.tree.name_instance(dil_root, dil_h); Some(dil_root) }}")
                }
                Some(el) => format!("Some({})", self.item(el)),
                None => return self.todo("a connect of no element"),
            },
            Sender::ViaHandle => match e.object.as_deref().and_then(|s| s.a.first()) {
                Some(h) => self.ex(h, Ek::default()),
                None => return self.todo("a connect through no handle"),
            },
            Sender::ViaGlobal => unreachable!("dealt with above"),
        };
        let what = if e.ref_what == b'c' { "connect_signal" } else { "disconnect_signal" };
        format!("{{ let dil_s = {sender}; cx.tree.{what}(dil_s, {}, self.owner, {id}) }}", self.signal_key(from, cn.signal))
    }

    /// What Dil.callLater queued in what was created.
    pub(super) fn created_later(&self, info: &Info) -> String {
        if !self.has_targets(info) {
            return String::new();
        }
        self.ask_made("Later", Some("dil_held = true;"))
    }

    /// What was created, driven by a part of the frame that can run handlers.
    pub(super) fn created_drive(&self, info: &Info, what: &str) -> String {
        if !self.has_targets(info) {
            return String::new();
        }
        match what {
            "dispatch" => self.ask_made("Fire(f, &mut *args)", Some("return true;")),
            "poll" => self.ask_made("Poll", Some("moved = true;")),
            "changed" => self.ask_made("Changed", None),
            _ => self.ask_made("Step", Some("moved = true;")),
        }
    }

    /// Whether the component needs its `With`: in a file that creates, any may hand itself
    /// and its chain to what it calls through a handle.
    pub(super) fn is_creator(&self, _: &Info) -> bool {
        self.creates()
    }

    /// In `{name}Up`: one way up for each component type, finding a running one by its root
    /// and handing it with its own `up`.
    pub(super) fn find_up_method(&self, o: &mut String) {
        if !self.creates() {
            return;
        }
        for t in self.f.components.iter().filter(|c| !c.imported) {
            let t = &t.name;
            let _ = writeln!(o, "    fn dil_find_{t}(&mut self, root: ItemId, f: &mut dyn FnMut(&mut {t}, &mut dyn {t}Up, &mut Cx), cx: &mut Cx) {{}}");
        }
    }

    /// In `impl {held}Up for {name}With`: this one, or on up.
    pub(super) fn find_up_forward(&self, o: &mut String, held: &str) {
        if !self.creates() || self.f.components.iter().any(|c| c.imported && c.name == held) {
            return;
        }
        let name = self.cur_name.borrow().clone();
        for t in self.f.components.iter().filter(|c| !c.imported) {
            let t = &t.name;
            let here = if *t == name { "        if self.this.root() == root {\n            f(&mut *self.this, &mut *self.up, cx);\n            return;\n        }\n" } else { "" };
            let _ = writeln!(o, "    fn dil_find_{t}(&mut self, root: ItemId, f: &mut dyn FnMut(&mut {t}, &mut dyn {t}Up, &mut Cx), cx: &mut Cx) {{\n{here}        self.up.dil_find_{t}(root, f, cx);\n    }}");
        }
    }

    /// `body`, which names the component `k`, its `up` as `dil_up` (and may use `cx`), run on
    /// the running ancestor a handle names, when there is one.
    fn on_ancestor(&self, name: &str, body: &str) -> String {
        format!("if let Some(dil_root) = dil_h {{ up.dil_find_{name}(dil_root, &mut |k, dil_up, cx| {{ {body} }}, cx); }}")
    }

    /// Whether a function takes `up`: one that writes, and in a file that creates any of
    /// them, which may read a running ancestor.
    pub(super) fn takes_up(&self, fd: &crate::ast::FuncDecl) -> bool {
        fd.writes || fd.replaceable || self.creates()
    }

    /// The `up` argument of a call on this component, from where the caller is.
    pub(super) fn own_up(&self, fd: &crate::ast::FuncDecl) -> &'static str {
        match (self.takes_up(fd), self.cur_up.get()) {
            (false, _) => "",
            (true, true) => ", up",
            (true, false) => ", &mut NoUp",
        }
    }

    /// The component of this file a handle type names.
    fn handled(&self, t: &Type) -> Option<CompId> {
        t.comp
    }

    pub(super) fn handle_rust_type(&self, t: &Type) -> Option<String> {
        (t.kind == TypeKind::Handle).then(|| "Option<ItemId>".to_string())
    }

    /// `Card.create(board, { title: t }, 0)`
    pub(super) fn handle_create(&self, e: &Expr) -> String {
        if e.ty.tmpl.is_some() && let Some(made) = self.inline_create(e) {
            return made;
        }
        if matches!(e.ref_what, b'P' | b'R' | b'I') {
            return self.stack_push_create(e);
        }
        let (Some(made), Some(into), 0) = (self.handled(&e.ty), e.ref_elem, e.ref_what) else {
            return self.todo("creating an inline Component, or pushing a page");
        };
        let name = &self.f.components[made.idx()].name;
        let k = Ek::default();
        let into = self.item(self.el(into));
        let props = &self.f.components[made.idx()].props;
        let (mut lets, mut sets) = (String::new(), String::new());
        let mut next = 1;
        if let Some(lit) = e.a.get(1).filter(|a| a.kind == ExprKind::StructLit) {
            for (i, (v, field)) in lit.a.iter().zip(&lit.fields).enumerate() {
                let Some(p) = props.iter().rfind(|p| &p.name == field) else { continue };
                let _ = write!(lets, "let dil_p{i} = {}; ", self.as_type(v, &p.ty, k));
                let _ = write!(sets, "k.set_{}(cx, c, dil_p{i}); ", snake(&p.name).trim_start_matches("r#"));
            }
            next = 2;
        }
        let index = e.a.get(next).map_or("-1".to_string(), |a| format!("(({}) as i32)", self.ex(a, k)));
        format!(
            "{{ {lets}let dil_at = {index}; let dil_new = {name}::create(cx, Some(self.st.wake.clone())); self.st.wake.mark(); dil_new.try_update(cx, |k, cx| {{ {sets}}}); self.dil_created.add(cx, c, dil_new, {into}, dil_at) }}"
        )
    }

    /// The page `dil_page` handed to the StackView's own push, replace or pushImmediate.
    pub(super) fn stack_call(&self, stack: &Element, what: u8) -> String {
        let f = match what {
            b'P' => "fn_push",
            b'R' => "fn_replace",
            _ => "fn_push_immediate",
        };
        let up = if self.cur_up.get() { format!(", {}", self.up_for_inst()) } else { ", &mut NoUp".to_string() };
        self.inst_do(stack, &format!("k.{f}(cx, c{up}, Some(dil_page))"))
    }

    /// `stack.push(BookPage, { bookId: 7 })`, and replace and pushImmediate (as DIL):
    /// the page made into the stack's box as anything created is, given its
    /// properties, adopted by the stack -- which destroys it once it is popped and out of the
    /// picture -- and handed to the control's own push, replace or pushImmediate. A handle
    /// to it is what the call gives; none when the stack has no box yet.
    fn stack_push_create(&self, e: &Expr) -> String {
        let (Some(made), Some(on)) = (self.handled(&e.ty), e.ref_elem) else {
            return self.todo("pushing an inline Component onto a StackView");
        };
        let name = &self.f.components[made.idx()].name;
        let k = Ek::default();
        let stack = self.el(on);
        let root = format!("{}{}_root", self.scope_path(stack), self.var(stack));
        let props = &self.f.components[made.idx()].props;
        let (mut lets, mut sets) = (String::new(), String::new());
        if let Some(lit) = e.a.get(1).filter(|a| a.kind == ExprKind::StructLit) {
            for (i, (v, field)) in lit.a.iter().zip(&lit.fields).enumerate() {
                let Some(p) = props.iter().rfind(|p| &p.name == field) else { continue };
                let _ = write!(lets, "let dil_p{i} = {}; ", self.as_type(v, &p.ty, k));
                let _ = write!(sets, "k.set_{}(cx, c, dil_p{i}); ", snake(&p.name).trim_start_matches("r#"));
            }
        }
        let call = self.stack_call(stack, e.ref_what);
        format!(
            "{{ {lets}let dil_stack = {root}; match rdil_ui::nav::stack_box(cx, dil_stack) {{ None => None, Some(dil_box) => {{ let dil_new = {name}::create(cx, Some(self.st.wake.clone())); self.st.wake.mark(); dil_new.try_update(cx, |k, cx| {{ {sets}}}); let dil_h = self.dil_created.add(cx, c, dil_new, dil_box, -1); if let Some(dil_page) = dil_h {{ rdil_ui::nav::stack_adopt(cx, dil_stack, dil_page, dil_h); let _ = {call}; }} dil_h }} }} }}"
        )
    }

    /// `found`, an `Option<ItemId>` naming a copy of block `b`, given out as a handle: when what
    /// the block repeats is a component, the copy's is named to the tree, for what is read and
    /// written through it.
    pub(super) fn copy_named(&self, b: &Element, found: &str) -> String {
        let root = b.children.iter().map(|&k| self.el(k)).find(|k| !k.pseudo && !k.is_handler && k.attached_as.is_empty()).filter(|r| r.instance_of.is_some());
        let Some(root) = root else { return found.to_string() };
        let v = self.var(root);
        format!(
            "{{ let dil_o: Option<ItemId> = {found}; if let Some(dil_r) = dil_o.and_then(|dil_o| {}.iter().find(|dil_r| dil_r.{v}_root == dil_o)) {{ cx.tree.name_instance(dil_r.{v}_root, dil_r.{v}); }} dil_o }}",
            self.vec_path(b)
        )
    }

    /// ...of the block a view shows.
    pub(super) fn view_copy_named(&self, view: &Element, found: &str) -> String {
        match view.children.iter().map(|&k| self.el(k)).find(|b| b.repeat && b.in_view && !b.view_section) {
            Some(b) => self.copy_named(b, found),
            None => found.to_string(),
        }
    }

    /// `h.valid`, and a property through a handle.
    pub(super) fn handle_read(&self, e: &Expr) -> String {
        // An instance written in the tree, as a handle to itself: named to the tree as it is
        // first asked for.
        if e.ref_what == b'i' {
            let Some(el) = e.ref_elem.map(|el| self.el(el)) else { return self.todo("a handle to nothing") };
            let (at, v) = (self.scope_path(el), self.var(el));
            return format!("{{ let (dil_root, dil_h) = ({at}{v}_root, {at}{v}); cx.tree.name_instance(dil_root, dil_h); Some(dil_root) }}");
        }
        let Some(of) = e.a.first() else { return self.todo("a read through no handle") };
        // (a Loader's `item` names the Loader, which is no value to work out)
        let h = if matches!(e.ref_what, b'v' | b'p') { self.ex(of, Ek::default()) } else { String::new() };
        match e.ref_what {
            b'v' => format!("{{ let dil_h = {h}; cx.tree.valid_handle(dil_h) }}"),
            b'p' => {
                if of.ty.tmpl.is_some() && let Some(read) = self.inline_read(&of.ty, &h, &e.text) {
                    return read;
                }
                let Some(c) = self.handled(&of.ty) else { return self.todo("a read through a handle of an inline or imported type") };
                let name = &self.f.components[c.idx()].name;
                let get = snake(&e.text);
                let read = match e.ty.kind {
                    TypeKind::String => format!("k.{get}().to_string()"),
                    TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::Color | TypeKind::Enum | TypeKind::Handle => format!("k.{get}()"),
                    TypeKind::List | TypeKind::Map | TypeKind::Struct => format!("k.{get}().clone()"),
                    _ => return self.todo("a read of this type through a handle"),
                };
                let stored = format!("cx.tree.instance::<{name}>(dil_h).and_then(|dil_k| dil_k.read(cx).map(|k| {read}))");
                let other = if self.cur_up.get() && self.creates() && !self.f.components[c.idx()].imported {
                    let found = self.on_ancestor(name, &format!("dil_out = Some({read});"));
                    format!("match {stored} {{ Some(dil_v) => dil_v, None => {{ let mut dil_out = None; {found} dil_out.unwrap_or_default() }} }}")
                } else {
                    format!("{stored}.unwrap_or_default()")
                };
                if self.may_be_self(c) {
                    return format!("{{ let dil_h = {h}; if dil_h == Some(self.root()) {{ let k = &*self; {read} }} else {{ {other} }} }}");
                }
                format!("{{ let dil_h = {h}; {other} }}")
            }
            // What a Loader shows: the copy of whichever of its blocks has one.
            b'l' => {
                let Some(loader) = e.ref_elem.map(|el| self.el(el)) else { return self.todo("the item of no Loader") };
                let mut out = String::from("None::<ItemId>");
                for b in loader.children.iter().map(|&k| self.el(k)).filter(|b| b.repeat && b.loader_choice) {
                    let Some(shown) = b.children.first().map(|&k| self.el(k)) else { continue };
                    // a component's item is its root, named to the tree for what is read
                    // through it
                    if shown.instance_of.is_some() {
                        let v = self.var(shown);
                        let _ = write!(out, ".or_else(|| {}.first().map(|r| (r.{v}_root, r.{v})).map(|(dil_root, dil_h)| {{ cx.tree.name_instance(dil_root, dil_h); dil_root }}))", self.vec_path(b));
                        continue;
                    }
                    let _ = write!(out, ".or_else(|| {}.first().map(|r| r.{}))", self.vec_path(b), self.var(shown));
                }
                out
            }
            // A view's current row.
            b'u' => {
                let Some(view) = e.ref_elem.map(|el| self.el(el)) else { return self.todo("the current item of no view") };
                let of = if view.kind == "PathView" { "path_view" } else { "list_view" };
                self.view_copy_named(view, &format!("cx.tree.{of}({}).and_then(|dil_v| dil_v.item_at_index(dil_v.current_index()))", self.item(view)))
            }
            _ => self.todo("a handle read of this kind"),
        }
    }

    /// `h.destroy()`, and a function through a handle.
    pub(super) fn handle_call(&self, e: &Expr) -> String {
        let Some(of) = e.object.as_deref() else { return self.todo("a call through no handle") };
        let h = self.ex(of, Ek::default());
        if e.ref_what == b'd' {
            return format!("{{ let dil_h = {h}; cx.tree.destroy_instance(dil_h) }}");
        }
        let (Some(c), Some(fr)) = (self.handled(&of.ty), e.func) else { return self.todo("a call through a handle of an inline or imported type") };
        let fd = crate::sema::members::func_decl(self.f, fr);
        let name = &self.f.components[c.idx()].name;
        let (lets, names) = self.call_args(e, &fd.params);
        let caller = self.cur_name.borrow().clone();
        // (another file's function takes `up` as that file wrote it: only when it writes)
        let away = self.f.components[c.idx()].imported;
        let takes = if away { fd.writes } else { self.takes_up(fd) };
        let chained = takes && !away && self.cur_up.get() && self.creates();
        let up = match (takes, chained) {
            (false, _) => String::new(),
            (true, true) => format!(", &mut {caller}With {{ this: self, up }}"),
            (true, false) => ", &mut NoUp".to_string(),
        };
        let fname = snake(&fd.name);
        let fname = fname.trim_start_matches("r#");
        let mut call = format!("cx.tree.instance::<{name}>(dil_h).and_then(|dil_k| dil_k.try_update(cx, |k, cx| k.fn_{fname}(cx, c{up}{names})))");
        if self.cur_up.get() && self.creates() && !away {
            // one that is running is further up, and is reached there with its own up
            let its = if self.takes_up(fd) { ", dil_up" } else { "" };
            let again: String = names.split(", ").filter(|n| !n.is_empty()).map(|n| format!(", {n}.clone()")).collect();
            let found = self.on_ancestor(name, &format!("dil_out = Some(k.fn_{fname}(cx, c{its}{again}));"));
            let stored = format!("cx.tree.instance::<{name}>(dil_h).filter(|dil_k| dil_k.read(cx).is_some())");
            call = format!("match {stored} {{ Some(dil_k) => dil_k.try_update(cx, |k, cx| k.fn_{fname}(cx, c{up}{names})), None => {{ let mut dil_out = None; {found} dil_out }} }}");
        }
        if self.may_be_self(c) {
            if fd.writes && !self.cur_up.get() {
                return self.todo("a function that writes, called through a handle from a binding");
            }
            let own_up = self.own_up(fd);
            let own = format!("self.fn_{}(cx, c{own_up}{names})", snake(&fd.name).trim_start_matches("r#"));
            let other = if e.ty.kind == TypeKind::Void { format!("let _ = {call};") } else { format!("{call}.unwrap_or_default()") };
            return format!("{{ {lets}let dil_h = {h}; if dil_h == Some(self.root()) {{ {own} }} else {{ {other} }} }}");
        }
        if e.ty.kind == TypeKind::Void { format!("{{ {lets}let dil_h = {h}; let _ = {call}; }}") } else { format!("{{ {lets}let dil_h = {h}; {call}.unwrap_or_default() }}") }
    }

    /// `card.title = v`
    pub(super) fn handle_assign(&self, o: &mut String, s: &Stmt, ind: &str) {
        let (Some(t), Some(v)) = (s.target.as_deref(), s.value.as_deref()) else { return };
        let Some(of) = t.a.first() else { return };
        if of.ty.tmpl.is_some() {
            let value = self.as_type(v, &t.ty, Ek::default());
            if let Some(st) = self.inline_assign(&of.ty, &self.ex(of, Ek::default()), &t.text, &value) {
                let _ = writeln!(o, "{ind}{st}");
                return;
            }
        }
        let Some(pr) = s.prop else { return };
        let Some(c) = self.handled(&of.ty) else {
            self.todo("a write through a handle of an inline or imported type");
            return;
        };
        let p = crate::sema::members::prop_decl(self.f, pr);
        let name = &self.f.components[c.idx()].name;
        let k = Ek::default();
        let set = snake(&p.name);
        let set = set.trim_start_matches("r#");
        let own = if self.may_be_self(c) { format!("if dil_h == Some(self.root()) {{ self.set_{set}(cx, c, dil_v); }} else ") } else { String::new() };
        let stored = format!("cx.tree.instance::<{name}>(dil_h).filter(|dil_k| dil_k.read(cx).is_some())");
        let else_up = if self.cur_up.get() && self.creates() && !self.f.components[c.idx()].imported { format!(" else {{ {} }}", self.on_ancestor(name, &format!("k.set_{set}(cx, c, dil_v.clone());"))) } else { String::new() };
        let _ = writeln!(
            o,
            "{ind}{{ let dil_v = {}; let dil_h = {}; {own}if let Some(dil_k) = {stored} {{ dil_k.try_update(cx, |k, cx| k.set_{set}(cx, c, dil_v.clone())); }}{else_up} }}",
            self.as_type(v, &p.ty, k),
            self.ex(of, k)
        );
    }

    /// `card.parent = board`
    pub(super) fn handle_move(&self, o: &mut String, s: &Stmt, ind: &str) {
        let (Some(of), Some(into)) = (s.target.as_deref().and_then(|t| t.a.first()), s.elem) else { return };
        let _ = writeln!(o, "{ind}{{ let dil_h = {}; self.dil_created.adopt(cx, dil_h, {}, -1); }}", self.ex(of, Ek::default()), self.item(self.el(into)));
    }

    /// `h as Card`: the same instance, or none when it is of another type.
    pub(super) fn handle_cast(&self, e: &Expr) -> Option<String> {
        if e.op != "as" || e.ty.kind != TypeKind::Handle {
            return None;
        }
        let h = self.ex(e.a.first()?, Ek::default());
        Some(match self.handled(&e.ty) {
            Some(c) => format!("{{ let dil_h = {h}; dil_h.filter(|_| cx.tree.instance::<{}>(dil_h).is_some()) }}", self.f.components[c.idx()].name),
            None => self.inline_cast(&e.ty, &h).unwrap_or(h),
        })
    }

    /// `board.count`, `board.children`
    pub(super) fn created_read(&self, e: &Expr) -> String {
        let Some(el) = e.ref_elem else { return self.todo("what was created into nothing") };
        let it = self.item(self.el(el));
        let what = if e.ref_what == b'n' { "count" } else { "children" };
        format!("self.dil_created.{what}(&cx.tree, {it})")
    }
}
