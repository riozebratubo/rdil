//! Handlers (dil_sema.cpp 25238..26180): handler_candidates(), handler(), block_handler(),
//! keys_event_fields(), keys_handler(), classify_handler(). (The other functions of dilc's
//! Handlers section are the pre-passes in watches.rs, twoway.rs and lower_popups.rs.)
//!
//! A handler stays in its element's `handlers` at index `k` while it is classified; its
//! body is taken out while it is checked. Where dilc points a handler's signal_of at a
//! declaration of its own making (own_decl), that declaration is registered for the run
//! (element_tables::register_signal) and signal_of names it.

use super::declare::{global_prop_candidates, prop_candidates};
use super::did_you_mean::did_you_mean;
use super::element_refs::can_take_focus;
use super::element_tables::{builtin_signal_ref, flick_kind, keys_signal_ref, register_signal, runtime_class, signals_of};
use super::elements::{kind_of, table_kind, view_kind, written_kind};
use super::env::Env;
use super::members::{block_prop, callback_decl, comp_func, comp_prop};
use super::read_element::copy_handle_type;
use super::run::Sema;
use super::functions::Flow;
use super::statements::writes_anything;
use super::builtins::group_changed_signals;
use super::tables::{kDragFinishedSignal, kKeySignals, kScriptSignal};
use super::watches::{element_watchable, handler_subject};
use crate::ast::*;
use crate::parser::type_name;
use std::rc::Rc;

/// `onPicked` for `picked`.
fn on_name(n: &str) -> String {
    let mut c = n.to_string();
    if let Some(first) = c.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    format!("on{c}")
}

fn callback_ref(owner: Owner, i: usize) -> CallbackRef {
    MemberRef { owner, list: 0, index: i as u32 }
}

/// `event.accepted` in a Keys handler written `(event) => { }`: the field by its own name,
/// which is how DIL has the key event in scope (S3-14).
fn keys_event_fields(e: &mut Expr, ev: &str) {
    if e.kind == ExprKind::Member
        && e.a.len() == 1
        && e.a[0].kind == ExprKind::Ident
        && e.a[0].text == ev
        && matches!(e.text.as_str(), "key" | "modifiers" | "text" | "isAutoRepeat" | "count" | "accepted")
    {
        e.kind = ExprKind::Ident;
        e.a.clear();
        return;
    }
    for x in &mut e.a {
        keys_event_fields(x, ev);
    }
    if let Some(o) = e.object.as_deref_mut() {
        keys_event_fields(o, ev);
    }
    for p in &mut e.parts {
        if let Some(x) = p.expr.as_deref_mut() {
            keys_event_fields(x, ev);
        }
    }
    if let Some(b) = &e.block {
        keys_event_fields_block(&mut b.borrow_mut().stmts, ev);
    }
}

fn keys_event_fields_block(b: &mut Block, ev: &str) {
    for s in b {
        for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
            keys_event_fields(x, ev);
        }
        keys_event_fields_block(&mut s.body, ev);
        keys_event_fields_block(&mut s.else_body, ev);
    }
}

impl Sema<'_> {
    /// What a handler of `el` could have meant: its signals, the component's and the
    /// instance's properties' changes, and the handlers every element and root takes.
    pub fn handler_candidates(&self, f: &File, c: CompId, el: ElemId) -> Vec<String> {
        let x = f.elem(el);
        let mut out = Vec::new();
        if x.instance_of.is_none() && x.conn_target.is_none() && !x.pseudo {
            out.extend(signals_of(kind_of(f, x)).iter().map(|s| on_name(s.name)));
        }
        if let Some(ic) = x.instance_of {
            let ic = &f.components[ic.idx()];
            out.extend(ic.callbacks.iter().map(|k| on_name(&k.name)));
            out.extend(ic.props.iter().filter(|p| !p.is_default).map(|p| format!("{}Changed", on_name(&p.name))));
        }
        for p in &f.components[c.idx()].props {
            out.push(format!("{}Changed", on_name(if p.dotted.is_empty() { &p.name } else { &p.dotted })));
        }
        // A tap on the element's own box, which every item takes, and the three that belong
        // to a component's root.
        out.push("onClicked".into());
        for k in ["onActivated", "onSuspended", "onBackPressed", "Component.onCompleted", "Component.onDestruction"] {
            out.push(k.into());
        }
        out
    }

    pub fn handler(&mut self, f: &mut File, c: CompId, el: ElemId, k: usize) {
        let h = &f.elem(el).handlers[k];
        // A function literal given to an instance's replaceable function.
        if h.function_value {
            let (hname, hloc, pnames) = (h.name.clone(), h.loc, h.param_names.clone());
            let ic = f.elem(el).instance_of;
            let fi = ic.and_then(|ic| f.components[ic.idx()].funcs.iter().rposition(|x| x.name == hname && x.replaceable));
            let (Some(ic), Some(fi)) = (ic, fi) else {
                let m = match ic {
                    Some(ic) => format!("'{hname}' is given a function, and {} has no `property function {hname}` to take it", f.components[ic.idx()].name),
                    None => format!("'{hname}' is given a function, and only an instance of a component takes one"),
                };
                self.d.error(hloc, m);
                return;
            };
            let fd = &f.components[ic.idx()].funcs[fi];
            if pnames.len() > fd.params.len() {
                self.d.error(hloc, format!("'{hname}' names {} parameter(s), but it takes {}", pnames.len(), fd.params.len()));
                return;
            }
            let mut d = CallbackDecl { name: fd.name.clone(), params: fd.params.clone(), ..CallbackDecl::default() };
            for (i, n) in pnames.iter().enumerate() {
                d.params[i].name = n.clone();
            }
            let (ret, fr, fname, iname) = (fd.ret.clone(), comp_func(ic, fi), fd.name.clone(), f.components[ic.idx()].name.clone());
            let mut bound = fd.binding_calls.get();
            for an in &f.components[ic.idx()].ancestors {
                if let Some(&ac) = self.decl.components.get(an) {
                    bound = bound || f.components[ac.idx()].funcs.iter().any(|x| x.name == fname && x.binding_calls.get());
                }
            }
            let params = Rc::new(d.params.clone());
            let sig = register_signal(d.clone());
            let h = &mut f.elem_mut(el).handlers[k];
            h.kind = HandlerKind::FuncOverride;
            h.func_of = Some(fr);
            h.own_decl = Some(Rc::new(d));
            h.signal_of = Some(sig);
            // `(value) => value * 2`: a body that is one expression returns it.
            if ret.kind != TypeKind::Void && h.body.stmts.len() == 1 && h.body.stmts[0].kind == StmtKind::Expr && h.body.stmts[0].value.is_some() {
                h.body.stmts[0].kind = StmtKind::Return;
            }
            let scope = self.scratch.scope(Vec::new());
            let writes = self.scratch.string(String::new());
            let mut env = Env {
                comp: Some(c),
                info: true,
                elem: Some(el),
                scope: Some(scope),
                params: Some(params),
                handler_ret: ret.clone(),
                override_of: Some(fr),
                writes_out: Some(writes),
                ..Env::default()
            };
            let flow = self.handler_body(f, el, k, &mut env);
            // Native code: nothing here says what it returns or writes.
            let native = f.elem(el).handlers[k].is_native;
            if native {
                self.scratch.strings[writes] = "is native C++ with no reads(...)".into();
            }
            // As function() says it (S3-5): the lambda would fall off its end.
            if !native && ret.kind != TypeKind::Void && ret.kind != TypeKind::Unknown && flow != Flow::Exit {
                self.d.error(hloc, format!("the function given to '{hname}' does not return a {} on every path; end it with a return", type_name(&ret)));
            }
            // A pure `property function` may be called from the component's own bindings,
            // which would then write on every recompute (S3-4). Only when one of them does.
            let w = std::mem::take(&mut self.scratch.strings[writes]);
            if bound && !w.is_empty() {
                self.d.error(
                    hloc,
                    format!("the function given to '{hname}' {w}, but {iname} calls '{hname}' from a binding, which would then write each time it is worked out; give it a body that only computes"),
                );
            }
            return;
        }
        if !self.classify_handler(f, c, el, k) {
            return;
        }

        let h = &mut f.elem_mut(el).handlers[k];
        // `Keys.onPressed: (event) => { event.accepted = true }` (S3-14): the one
        // parameter is the key event, and `event.<field>` is the field DIL already has in
        // scope by name.
        if h.has_param_list && h.kind == HandlerKind::Keys {
            if h.param_names.len() > 1 {
                let loc = h.loc;
                self.d.error(
                    loc,
                    "a Keys handler takes one parameter, the key event, as in (event) => { event.accepted = true }; its fields key, modifiers, text, isAutoRepeat, count and accepted are also in scope by name",
                );
                return;
            }
            if let Some(ev) = h.param_names.first().cloned() {
                keys_event_fields_block(&mut h.body.stmts, &ev);
            }
            h.param_names.clear();
            h.has_param_list = false;
        }

        // `function onPicked(i, text) { }`: the names given to the signal's parameters, in
        // order -- a copy of its declaration under them.
        let h = &f.elem(el).handlers[k];
        if h.has_param_list {
            let have = h.signal_of.map_or(0, |s| callback_decl(f, s).params.len());
            if h.param_names.len() > have {
                let m = format!("'{}' names {} parameter(s), but what it handles passes {have}", h.name, h.param_names.len());
                self.d.error(h.loc, m);
                return; // its body under the signal's own names would only cascade (S3-16)
            }
            if let Some(sig) = h.signal_of.filter(|_| !h.param_names.is_empty()) {
                let mut d = callback_decl(f, sig).clone();
                let own: Vec<String> = d.params.iter().map(|p| crate::emit::snake(&p.name).trim_start_matches("r#").to_string()).collect();
                for (i, n) in h.param_names.iter().enumerate() {
                    d.params[i].name = n.clone();
                }
                let sig = register_signal(d.clone());
                let h = &mut f.elem_mut(el).handlers[k];
                h.own_decl = Some(Rc::new(d));
                h.signal_of = Some(sig);
                // a merged handler's native code that names none sees the signal's own
                for s in h.body.stmts.iter_mut().filter(|s| s.handler_part && s.is_native && s.handler_params.is_empty()) {
                    s.handler_params = own.clone();
                }
            }
        }

        let h = &f.elem(el).handlers[k];
        // Native code, which needs no reads(...): nothing reads what a handler does.
        if h.is_native {
            // Its body is given each block around it by the block's own names: one that is
            // C++'s own word cannot be declared there.
            let hloc = h.loc;
            let block_of = |e: &Element| e.owning_repeat.or(e.repeat_owner);
            let mut p = block_of(f.elem(el));
            while let Some(b) = p {
                let bx = f.elem(b);
                if bx.repeat {
                    for (n, made) in [(&bx.repeat_var, bx.repeat_var_made), (&bx.repeat_row, false)] {
                        if !n.is_empty() && !made && crate::cxx_names::is_keyword(n) {
                            self.d.error(hloc, format!("this native handler sees the block's '{n}' by that name, which is a C++ keyword; call it something else"));
                        }
                    }
                }
                p = block_of(bx);
            }
            return;
        }

        // Reads in a handler are evaluated when it runs, so they record nothing.
        let (kind, sig, hloc) = (h.kind, h.signal_of, h.loc);
        let scope = self.scratch.scope(Vec::new());
        let mut env = Env { comp: Some(c), info: true, elem: Some(el), scope: Some(scope), ..Env::default() };
        // A signal's handler sees the signal's parameters by name.
        if (kind == HandlerKind::Signal || kind == HandlerKind::Keys)
            && let Some(sig) = sig
        {
            env.params = Some(Rc::new(callback_decl(f, sig).params.clone()));
            env.keys_params = kind == HandlerKind::Keys && sig == keys_signal_ref();
        }
        if matches!(kind, HandlerKind::BackPressed | HandlerKind::AppClosing) {
            env.handler_ret = Type::of(TypeKind::Bool);
        }
        // onDestruction: what it writes through a call of the component's own functions,
        // too (S3-8). Emitting is allowed there, so a chain that ends in an emit does not
        // count, nor does an element's method called directly.
        let writes = (kind == HandlerKind::Destruction).then(|| self.scratch.string(String::new()));
        env.writes_out = writes;
        self.handler_body(f, el, k, &mut env);
        let w = writes.map(|i| std::mem::take(&mut self.scratch.strings[i])).unwrap_or_default();
        // Only a chain that ends in assigning a property: one that ends in a call of native
        // code or an emit is what the rule allows.
        let ends_in = w.rfind(", which ").map_or("", |i| &w[i + 8..]);
        let through_call = ends_in.starts_with("assigns '") || ends_in.starts_with("changes '");
        if kind == HandlerKind::Destruction {
            let writes_any = writes_anything(&f.elem(el).handlers[k].body.stmts);
            if through_call && !writes_any {
                self.d.error(
                    hloc,
                    format!(
                        "Component.onDestruction runs as the component is destroyed, when there is no frame to recompute in, so it cannot assign properties, and this one {w}; it can read, emit and call native C++"
                    ),
                );
            } else if writes_any {
                self.d.error(
                    hloc,
                    "Component.onDestruction runs as the component is destroyed, when there is no frame to recompute in, so it cannot assign properties; it can read, emit and call native C++",
                );
            }
        }
    }

    /// The handler's statements, checked with its body out of the File (D14).
    fn handler_body(&mut self, f: &mut File, el: ElemId, k: usize, env: &mut Env) -> Flow {
        let mut body = std::mem::take(&mut f.elem_mut(el).handlers[k].body);
        env.body = Some(self.scratch.body(std::mem::take(&mut body.locals)));
        let flow = self.block(f, &mut body.stmts, env);
        body.locals = std::mem::take(&mut self.scratch.bodies[env.body.expect("set")]);
        f.elem_mut(el).handlers[k].body = body;
        flow
    }

    /// A Repeater's onItemAdded and onItemRemoved, an Instantiator's onObjectAdded and
    /// onObjectRemoved: run where the block is written, after the recompute that made or
    /// removed the copy, with its index in scope. The copy itself is in scope as `item` or
    /// `object`, a handle.
    pub fn block_handler(&mut self, f: &mut File, c: CompId, rep: ElemId, k: usize) {
        thread_local! {
            static ADDED: std::cell::OnceCell<(CallbackDecl, CallbackRef)> = const { std::cell::OnceCell::new() };
        }
        let (decl, decl_ref) = ADDED.with(|a| {
            a.get_or_init(|| {
                let d = CallbackDecl { name: "added".into(), params: vec![Param { name: "index".into(), ty: Type::of(TypeKind::Int), ..Param::default() }], ..CallbackDecl::default() };
                let r = register_signal(d.clone());
                (d, r)
            })
            .clone()
        });
        let hname = f.elem(rep).handlers[k].name.clone();
        let mut params = decl.params.clone();
        {
            let h = &mut f.elem_mut(rep).handlers[k];
            h.kind = HandlerKind::Signal;
            h.signal_of = Some(decl_ref);
        }
        // What was added, as a handle -- typed when the block makes an instance of a
        // component.
        if (hname == "onItemAdded" || hname == "onObjectAdded") && !f.elem(rep).children.is_empty() {
            let mut d = decl.clone();
            d.params.push(Param { name: if hname == "onItemAdded" { "item" } else { "object" }.into(), ty: copy_handle_type(f, rep), ..Param::default() });
            params = d.params.clone();
            let sig = register_signal(d.clone());
            let h = &mut f.elem_mut(rep).handlers[k];
            h.own_decl = Some(Rc::new(d));
            h.signal_of = Some(sig);
        }
        if f.elem(rep).handlers[k].is_native {
            return;
        }
        let scope = self.scratch.scope(Vec::new());
        let mut env = Env { comp: Some(c), info: true, elem: f.elem(rep).parent, scope: Some(scope), params: Some(Rc::new(params)), ..Env::default() };
        self.handler_body(f, rep, k, &mut env);
    }

    /// Keys.onPressed, Keys.onReleased, and the handlers for one key, as
    /// Keys.onLeftPressed.
    fn keys_handler(&mut self, f: &mut File, el: ElemId, k: usize) -> bool {
        let x = f.elem(el);
        let h = &x.handlers[k];
        if !can_take_focus(f, x) {
            self.d.error(h.loc, format!("'{}' belongs on an item; a {} never has focus", h.name, written_kind(x)));
            return false;
        }
        let what = h.name[5..].to_string();
        let (hloc, hname) = (h.loc, h.name.clone());
        let x = f.elem_mut(el);
        let h = &mut x.handlers[k];
        h.kind = HandlerKind::Keys;
        h.signal_of = Some(keys_signal_ref());
        if matches!(what.as_str(), "onPressed" | "onReleased" | "onShortcutOverride") {
            h.rt_field = match what.as_str() {
                "onPressed" => "on_pressed",
                "onReleased" => "on_released",
                _ => "on_override",
            }
            .into();
            x.has_keys = true;
            return true;
        }
        if let Some(ks) = kKeySignals.iter().find(|ks| ks.handler == what) {
            h.key = ks.key;
            x.has_keys = true;
            return true;
        }
        self.d.error(
            hloc,
            format!(
                "'{hname}' is not a Keys handler; there are Keys.onPressed, Keys.onReleased, Keys.onShortcutOverride, and one for each of the named keys, as in Keys.onLeftPressed, Keys.onReturnPressed and Keys.onDigit5Pressed"
            ),
        );
        false
    }

    /// Which kind of `on...` block this is. Returns false when it is none of them, having
    /// said so.
    fn classify_handler(&mut self, f: &mut File, c: CompId, el: ElemId, k: usize) -> bool {
        let ci = c.idx();
        let root = f.components[ci].root;
        let is_root = root == Some(el);
        let x = f.elem(el);
        let h = &x.handlers[k];
        let (hname, hloc, from_derived, watch_prop) = (h.name.clone(), h.loc, h.from_derived, h.watch_prop.clone());
        let kind = kind_of(f, x).to_string();
        macro_rules! set {
            ($($field:ident = $v:expr),* $(,)?) => {{
                let h = &mut f.elem_mut(el).handlers[k];
                $( h.$field = $v; )*
            }};
        }

        // A Connections on a global: its signals, and on<Prop>Changed for its properties.
        if let Some(g) = x.conn_global {
            let gd = &f.globals[g.idx()];
            let sig = handler_subject(&hname, "");
            if let Some(i) = gd.signals.iter().position(|s| s.name == sig) {
                set!(kind = HandlerKind::Signal, signal_of = Some(callback_ref(Owner::Global(g), i)), signal_global = Some(g));
                return true;
            }
            let changed = handler_subject(&hname, "Changed");
            if !changed.is_empty()
                && let Some(i) = gd.props.iter().position(|p| p.name == changed)
            {
                set!(kind = HandlerKind::GlobalChanged, watched_global = Some(g), watched_global_prop = i as i32);
                return true;
            }
            let mut cands = global_prop_candidates(gd);
            cands.extend(gd.signals.iter().map(|s| s.name.clone()));
            let m = format!(
                "'{hname}' is neither a signal nor a property change of global '{}'; a Connections on a global takes on<Signal> for one of its signals and on<Prop>Changed for one of its properties{}",
                gd.name,
                did_you_mean(if changed.is_empty() { &sig } else { &changed }, &cands)
            );
            self.d.error(hloc, m);
            return false;
        }

        if hname.starts_with("Keys.") {
            return self.keys_handler(f, el, k);
        }

        // Drag.onDragFinished(dropAction), on the element that is dragged.
        if hname == "Drag.onDragFinished" {
            if x.instance_of.is_none() && !x.pseudo && !can_take_focus(f, x) {
                self.d.error(hloc, format!("a {} is not an item, so nothing drags it; Drag.onDragFinished belongs on the item that is dragged", written_kind(x)));
                return false;
            }
            f.elem_mut(el).has_drag = true;
            set!(
                kind = HandlerKind::Signal,
                signal_of = Some(builtin_signal_ref(&kDragFinishedSignal)),
                rt_field = kDragFinishedSignal.field.into(),
                rt_ctx = kDragFinishedSignal.ctx.into(),
            );
            return true;
        }
        // A StateChangeScript's: the component runs it as the state is entered.
        if hname == "script" && x.kind == "StateChangeScript" {
            set!(kind = HandlerKind::StateScript);
            return true;
        }
        // A ScriptAction's statements, which the parser only reads there.
        if hname == "script" {
            set!(kind = HandlerKind::Signal, signal_of = Some(builtin_signal_ref(&kScriptSignal)), rt_field = kScriptSignal.field.into(), rt_ctx = kScriptSignal.ctx.into());
            return true;
        }

        // A signal of the component itself, handled by a component based on it, or by the
        // component that declares it, on its own root, which takes `signal fired(); onFired:
        // ...` (dilc review 2026-10-28). Written on the root itself, a built-in signal of the
        // root's own kind keeps it (code review 2026-10-28).
        let plain = x.instance_of.is_none() && x.conn_target.is_none() && !x.pseudo;
        let want = handler_subject(&hname, "");
        let builtin_first = is_root && !from_derived && plain && signals_of(&kind).iter().any(|s| want == s.name);
        if is_root && !builtin_first {
            let sig = want.clone();
            if !sig.is_empty()
                && let Some(i) = f.components[ci].callbacks.iter().position(|cb| cb.name == sig)
            {
                set!(kind = HandlerKind::Signal, signal_of = Some(callback_ref(Owner::Comp(c), i)), own_signal = true);
                f.components[ci].callbacks[i].own_handled = true;
                return true;
            }
        }

        // A component that declares a `clicked` callback has said what clicking it means, so
        // `onClicked` on an instance of it is that signal rather than a tap on its root.
        let x = f.elem(el);
        let click_on = if x.instance_of.is_some() { Some(el) } else { x.conn_target };
        if hname == "onClicked"
            && let Some(co) = click_on
        {
            let ic = f.elem(co).instance_of.expect("an instance");
            if let Some(i) = f.components[ic.idx()].callbacks.iter().position(|cb| cb.name == "clicked") {
                set!(kind = HandlerKind::Signal, signal_of = Some(callback_ref(Owner::Comp(ic), i)));
                return true;
            }
        }

        // A built-in element with signals of its own -- a handler, a MouseArea -- before
        // anything else, so `onClicked` on a MouseArea is its own signal.
        if plain {
            let table = signals_of(&kind);
            if let Some(s) = table.iter().find(|s| want == s.name) {
                set!(kind = HandlerKind::Signal, signal_of = Some(builtin_signal_ref(s)), rt_field = s.field.into(), rt_ctx = s.ctx.into());
                return true;
            }
            let watch = handler_subject(&hname, "Changed");
            let flick_edge = flick_kind(&kind) && matches!(hname.as_str(), "onDragStarted" | "onDragEnded" | "onFlickStarted" | "onFlickEnded" | "onMovementStarted" | "onMovementEnded");
            // A Text's one signal (linkActivated) is beside what every item takes. A property
            // the element declares itself (or the component, on its root) has its
            // on<Name>Changed like any other element's (review 2026-11-13b).
            let mut own_prop = false;
            if !watch.is_empty() {
                own_prop = x.local_props.contains_key(&watch) || (is_root && self.find_prop(f, c, &watch).is_some()) || x.block_props.iter().any(|bp| bp.name == watch);
            }
            if !table.is_empty() && !want.is_empty() && !(!watch.is_empty() && element_watchable(f, x, &watch)) && !own_prop && kind != "Text" && !flick_edge && watch_prop.is_empty() {
                let n = table.len();
                let mut list = String::new();
                for (i, s) in table.iter().enumerate() {
                    if i > 0 {
                        list += if i + 1 == n { " and " } else { ", " };
                    }
                    list += &on_name(s.name);
                }
                self.d.error(hloc, format!("'{hname}' is not a signal of {}; it has {list}", written_kind(x)));
                return false;
            }
        }

        if hname == "onClicked" {
            if kind == "Timer" {
                self.d.error(hloc, "a Timer is not something to tap; it has onTriggered");
                return false;
            }
            if x.pseudo && x.conn_target.is_none() {
                self.d.error(hloc, format!("'{}' is not something to tap", x.kind));
                return false;
            }
            // A part of something else -- a gradient's stop, a path's step, a validator, a
            // transform, a layer's effect -- has no box of its own.
            if x.instance_of.is_none() && x.conn_target.is_none() {
                const PARTS: [&str; 13] = [
                    "dil::PathStep",
                    "dil::PathMark",
                    "dil::ViewPath",
                    "dil::MultiEffectDef",
                    "dil::ShaderEffectDef",
                    "dil::GridMeshDef",
                    "dil::GradientDef",
                    "dil::GradientStopDef",
                    "dil::ShapeGradient",
                    "dil::IntValidator",
                    "dil::DoubleValidator",
                    "dil::RegularExpressionValidator",
                    "dil::TransformStep",
                ];
                if let Some(cls) = runtime_class(&kind)
                    && PARTS.contains(&cls.as_str())
                {
                    let wk = written_kind(x);
                    let a = if wk.starts_with(['A', 'E', 'I', 'O', 'U']) { "an" } else { "a" };
                    self.d.error(hloc, format!("{a} {wk} is not something to tap; put 'onClicked' on the item it belongs to"));
                    return false;
                }
            }
            set!(kind = HandlerKind::Clicked);
            return true;
        }

        // A Timer's, unless it is an instance: a MenuItem has a `triggered` of its own.
        if hname == "onTriggered" && x.instance_of.is_none() {
            if x.kind != "Timer" {
                self.d.error(hloc, "'onTriggered' belongs to a Timer");
                return false;
            }
            set!(kind = HandlerKind::Triggered);
            return true;
        }

        // The delegate a view's handler is on: the element its block makes.
        let delegate_of = |pred: fn(&str) -> bool| {
            x.repeat_owner.is_some_and(|ro| {
                let r = f.elem(ro);
                r.in_view && r.parent.is_some_and(|p| pred(&f.elem(p).kind))
            })
        };
        // TableView.onPooled and onReused, on a table's delegate.
        if hname == "TableView.onPooled" || hname == "TableView.onReused" {
            if !delegate_of(table_kind) {
                self.d.error(hloc, format!("'{hname}' belongs on a TableView's delegate"));
                return false;
            }
            set!(kind = HandlerKind::ViewEvent, rt_field = hname[10..].to_string());
            return true;
        }
        // TableView.onCommit, on the edit delegate.
        if hname == "TableView.onCommit" {
            if !x.edit_delegate {
                self.d.error(hloc, "'TableView.onCommit' belongs on a TableView.editDelegate");
                return false;
            }
            set!(kind = HandlerKind::ViewEvent, rt_field = "onCommit".into());
            return true;
        }
        let view_q = hname.get(..9).unwrap_or(&hname);
        let view_s = hname.get(9..).unwrap_or("");
        if (view_q == "ListView." || view_q == "GridView.") && matches!(view_s, "onPooled" | "onReused" | "onAdd" | "onRemove") {
            if !delegate_of(view_kind) {
                self.d.error(hloc, format!("'{hname}' belongs on a ListView's delegate"));
                return false;
            }
            set!(kind = HandlerKind::ViewEvent, rt_field = view_s.to_string());
            return true;
        }

        // StackView attached signals, on a page.
        if let Some(what) = hname.strip_prefix("StackView.") {
            let ev = match what {
                "onActivated" | "onActivating" => "0",
                "onDeactivated" | "onDeactivating" => "1",
                "onRemoved" => "2",
                _ => {
                    self.d.error(hloc, format!("'{hname}' is not a StackView handler; there are StackView.onActivated, onActivating, onDeactivated, onDeactivating and onRemoved"));
                    return false;
                }
            };
            if x.owning_repeat.is_some() || x.repeat_owner.is_some() {
                self.d.error(hloc, format!("'{hname}' is on an element inside a repeated block, which is not a page a StackView holds"));
                return false;
            }
            set!(kind = HandlerKind::StackEvent, rt_field = ev.into());
            return true;
        }

        if let Some(what) = hname.strip_prefix("Component.") {
            if what != "onCompleted" && what != "onDestruction" {
                self.d.error(hloc, format!("'{hname}' is not a lifecycle handler; DIL has Component.onCompleted and Component.onDestruction"));
                return false;
            }
            // Any element's: each runs, in the order written.
            let copy = x.owning_repeat.is_some() || x.repeat;
            if copy && x.handlers[k].initial_item {
                self.d.error(
                    hloc,
                    "a StackView in a repeated block cannot start on a Component given as initialItem, since its copies come and go; write the first page inside the StackView, or push it from the block's onItemAdded",
                );
            } else if copy {
                self.d.error(hloc, format!("'{hname}' is on an element of a repeated block, whose copies come and go; the block's onItemAdded and onItemRemoved are where a copy's life shows"));
            }
            set!(kind = if what == "onCompleted" { HandlerKind::Completed } else { HandlerKind::Destruction });
            return true;
        }

        // A signal of the component this element is an instance of, or of the one a
        // Connections points at.
        if let Some(so) = click_on {
            let ic = f.elem(so).instance_of.expect("an instance");
            let icd = &f.components[ic.idx()];
            if let Some(i) = icd.callbacks.iter().position(|cb| cb.name == want) {
                set!(kind = HandlerKind::Signal, signal_of = Some(callback_ref(Owner::Comp(ic), i)));
                return true;
            }
            // `on<Prop>Changed` on the instance, as every property a signal of
            // its own.
            let ichanged = handler_subject(&hname, "Changed");
            if !ichanged.is_empty()
                && let Some(pi) = icd.props.iter().position(|p| p.name == ichanged && !p.is_default)
            {
                let p = &icd.props[pi];
                // An alias is watched the same way, through its getter. Not one onto geometry,
                // which is the layout's, not a value.
                if p.is_alias && p.alias_geom != 0 {
                    self.d.error(hloc, format!("'{ichanged}' is an alias of {}'s geometry, which the layout decides; watch it from a binding", icd.name));
                    return false;
                }
                set!(kind = HandlerKind::InstChanged, inst_prop = Some(comp_prop(ic, pi)));
                return true;
            }
            // A property written on the instance itself, where it is used
            // (lower_element_props()): the copy's when the instance is what a repeated block
            // makes or is inside one, else the component's.
            let x = f.elem(el);
            if so == el && !ichanged.is_empty() {
                if let Some(bi) = x.block_props.iter().position(|bp| bp.name == ichanged) {
                    set!(kind = HandlerKind::Changed, prop = Some(block_prop(el, bi)));
                    return true;
                }
                if let Some(lp) = x.local_props.get(&ichanged).cloned() {
                    if let Some(li) = x.local_in {
                        if let Some(bi) = f.elem(li).block_props.iter().position(|bp| bp.name == lp) {
                            set!(kind = HandlerKind::Changed, prop = Some(block_prop(li, bi)));
                            return true;
                        }
                    } else if let Some(pi) = self.find_prop(f, c, &lp) {
                        set!(kind = HandlerKind::Changed, prop = Some(comp_prop(c, pi)));
                        return true;
                    }
                }
            }
            let tail = if ichanged.is_empty() { String::new() } else { format!(", and it has no property '{ichanged}'") };
            self.d.error(hloc, format!("'{hname}' is not a signal of {}{tail}", f.components[ic.idx()].name));
            return false;
        }
        // A DelegateModelGroup's onChanged(removed, inserted): run through
        // its DelegateModel, which the emitter wires.
        if x.kind == "DelegateModelGroup" && hname == "onChanged" {
            let s = group_changed_signals()[0];
            set!(kind = HandlerKind::Signal, signal_of = Some(builtin_signal_ref(s)), rt_field = s.field.into(), rt_ctx = s.ctx.into());
            return true;
        }
        if x.pseudo {
            self.d.error(hloc, format!("'{}' has no handler '{hname}'", x.kind));
            return false;
        }

        // The platform's own three, on the root.
        let app_closing = hname == "onAppClosing" && f.elem(el).handlers[k].app_closing;
        if matches!(hname.as_str(), "onActivated" | "onSuspended" | "onBackPressed") || app_closing {
            if !is_root {
                self.d.error(hloc, format!("'{hname}' belongs to the component, so write it on its root element"));
                return false;
            }
            set!(kind = match hname.as_str() {
                "onActivated" => HandlerKind::Activated,
                "onSuspended" => HandlerKind::Suspended,
                "onAppClosing" => HandlerKind::AppClosing,
                _ => HandlerKind::BackPressed,
            });
            return true;
        }

        // A Flickable's signals for its content starting and stopping to move: a flag the
        // frame already polls, going one way or the other.
        if plain && flick_kind(&kind) {
            const EDGES: [(&str, &str, i32); 7] = [
                ("onDragStarted", "dragging", 1),
                ("onDragEnded", "dragging", -1),
                ("onFlickStarted", "flicking", 1),
                ("onFlickEnded", "flicking", -1),
                ("onMovementStarted", "moving", 1),
                ("onMovementEnded", "moving", -1),
                // Pull to refresh: whenever a pull asks for one.
                ("onRefresh", "refreshCount", 0),
            ];
            if let Some(&(_, flag, edge)) = EDGES.iter().find(|e| e.0 == hname) {
                set!(kind = HandlerKind::ElemChanged, watched = flag.into(), edge = edge);
                return true;
            }
        }

        // A built-in element's property, through the hidden property builtin_watches() bound
        // to it.
        if !watch_prop.is_empty() {
            if watch_prop == "-" {
                return false; // refused, and said so
            }
            // The component's own signal, heard in a copy through the component's fan of it
            // (root_connections_in_blocks()).
            if watch_prop == "@own" {
                let sig = want.clone();
                if let Some(i) = f.components[ci].callbacks.iter().position(|cb| cb.name == sig) {
                    set!(kind = HandlerKind::Signal, signal_of = Some(callback_ref(Owner::Comp(c), i)), own_signal = true);
                    return true;
                }
                return false;
            }
            let mut prop = self.find_prop(f, c, &watch_prop).map(|pi| comp_prop(c, pi));
            // In a copy, the copy's own (builtin_watches()).
            if prop.is_none()
                && let Some(r) = x.owning_repeat
                && let Some(&first) = f.elem(r).children.first()
                && let Some(bi) = f.elem(first).block_props.iter().position(|bp| bp.name == watch_prop)
            {
                prop = Some(block_prop(first, bi));
            }
            set!(kind = HandlerKind::Changed, prop = prop);
            return prop.is_some();
        }

        // A property of this component going from one value to another.
        let changed = handler_subject(&hname, "Changed");
        // A repeated block's element and a property it declares itself: each copy watches
        // its own, as for a delegate's onNChanged per delegate (dilc review 2026-10-19
        // I7).
        if !changed.is_empty()
            && let Some(bi) = x.block_props.iter().position(|bp| bp.name == changed)
        {
            set!(kind = HandlerKind::Changed, prop = Some(block_prop(el, bi)));
            return true;
        }
        // ...and a property declared on an element further inside the one the block makes,
        // which is kept with that one's (lower_element_props(): local_in).
        if !changed.is_empty()
            && let Some(li) = x.local_in
            && let Some(lp) = x.local_props.get(&changed)
            && let Some(bi) = f.elem(li).block_props.iter().position(|bp| bp.name == *lp)
        {
            set!(kind = HandlerKind::Changed, prop = Some(block_prop(li, bi)));
            return true;
        }
        if !changed.is_empty() {
            // A property the element itself declares (lowered to one of the component's:
            // local_props) is the element's to watch.
            let mut watched = None;
            let mut local = false;
            if x.local_in.is_none()
                && let Some(lp) = x.local_props.get(&changed).cloned()
            {
                watched = self.find_prop(f, c, &lp);
                local = watched.is_some();
            }
            if watched.is_none() {
                watched = self.find_prop(f, c, &changed);
            }
            // A dotted property is written with an underscore where the name has its dot, as
            // its accessor is: `onMaterial_themeChanged` watches `Material.theme`. Handler
            // names lower their first letter.
            if watched.is_none() {
                watched = f.components[ci].props.iter().position(|q| {
                    if q.dotted.is_empty() || q.name.is_empty() {
                        return false;
                    }
                    let mut u = q.name.clone();
                    u[..1].make_ascii_lowercase();
                    u == changed
                });
            }
            // On an element that is not the root, the property is the element's own when it
            // has such a one to watch.
            let x = f.elem(el);
            if watched.is_some() && !local && !is_root && element_watchable(f, x, &changed) {
                watched = None;
            }
            if let Some(pi) = watched {
                if f.components[ci].props[pi].is_alias {
                    self.d.error(hloc, format!("'{changed}' is an alias, which has no value of its own to change; watch what it points at, or give the component a property"));
                    return false;
                }
                if !is_root && !local {
                    self.d.error(hloc, format!("'{hname}' watches the component's property '{changed}', so write it on the root element"));
                    return false;
                }
                set!(kind = HandlerKind::Changed, prop = Some(comp_prop(c, pi)));
                return true;
            }
            // A built-in element's own: what the runtime keeps by itself and the frame already
            // polls, a handler's `active` or a Flickable's `contentY`.
            if element_watchable(f, x, &changed) {
                set!(kind = HandlerKind::ElemChanged, watched = changed);
                return true;
            }
        }

        if !changed.is_empty() {
            let m = format!("'{hname}' watches a property called '{changed}', and this component has none{}", did_you_mean(&changed, &prop_candidates(&f.components[ci])));
            self.d.error(hloc, m);
        } else {
            let near = did_you_mean(&hname, &self.handler_candidates(f, c, el));
            if !near.is_empty() {
                self.d.error(hloc, format!("unknown handler '{hname}'{near}"));
            } else {
                self.d.error(
                    hloc,
                    format!(
                        "unknown handler '{hname}'; DIL has onClicked, on<Property>Changed, a signal's on<Signal>, Component.onCompleted and onDestruction, and the platform's onActivated, onSuspended and onBackPressed"
                    ),
                );
            }
        }
        false
    }
}
