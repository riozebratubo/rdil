//! Functions (dil_sema.cpp 26200..26637): params_pending(), infer_params(),
//! ensure_function(), close_lazy(), function(), native_function(), close_functions(),
//! close_function(), merge(), first_of_each(), dedupe(), handler_targets(), mark_written();
//! with mark_binding_calls() (27627).
//!
//! A function belongs to the component, not to an element, so `parent` is not in scope in
//! one. It may read anything a binding may; its reads go into its FnInfo rather than into a
//! slot, and a binding that calls it takes them on. A function that writes -- assigns
//! state, or emits a callback -- is for handlers only: a binding that changed state would
//! make the order bindings run in something a screen could observe.

use super::element_tables::{builtin_signal_ref, find_spec};
use super::elements::{find_assignment, kind_of};
use super::env::{Env, SlotAt};
use super::info::Slot;
use super::lookup::find_id;
use super::members::{comp_func, func_decl, func_decl_mut};
use super::run::Sema;
use super::{Sink, SignalSpec, SpecRef};
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;
use std::collections::HashSet;
use std::rc::Rc;

/// Where control goes after a statement: on to the next one; out of the function (a
/// return, or every branch returning); or out of a loop (break, continue).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Next,
    Exit,
    Jump,
}

/// Every assignment of an element property a handler or function makes (dilc's Written:
/// its statement is kept as where it is, which is all that is read of it).
#[derive(Clone, Debug)]
pub struct Written {
    pub stmt_loc: Option<Loc>,
    pub elem: ElemId,
    pub spec: SpecRef,
}

/// Whether any parameter was written without a type and has not been given one by a call
/// yet.
pub fn params_pending_of(fd: &FuncDecl) -> bool {
    fd.params.iter().any(|p| p.inferred && p.ty.kind == TypeKind::Unknown)
}

pub fn merge(into: &mut Slot, from: &Slot) {
    into.deps.extend_from_slice(&from.deps);
    into.geo_reads.extend_from_slice(&from.geo_reads);
    into.prop_reads.extend_from_slice(&from.prop_reads);
    into.implicit_reads.extend_from_slice(&from.implicit_reads);
    into.enabled_reads.extend_from_slice(&from.enabled_reads);
    into.shown_reads.extend_from_slice(&from.shown_reads);
    into.poll_reads.extend_from_slice(&from.poll_reads);
    into.through_reads.extend_from_slice(&from.through_reads);
}

/// One of each, in the order they were first read. Not sorted: polled_slots() numbers the
/// slots it makes in the order it meets the reads.
fn first_of_each<T, K: std::hash::Hash + Eq>(v: &mut Vec<T>, key: impl Fn(&T) -> K) {
    let mut seen = HashSet::new();
    v.retain(|x| seen.insert(key(x)));
}

/// Keeps a closed read set from growing with every path to a function that is called from
/// many places.
pub fn dedupe(s: &mut Slot) {
    s.deps.sort();
    s.deps.dedup();

    // A read that is also made for real is a real one, whichever came first.
    let real: Vec<(Option<ElemId>, u8, bool)> = s.geo_reads.iter().filter(|o| !o.watch_only).map(|o| (o.elem, o.what, o.of_parent)).collect();
    for r in &mut s.geo_reads {
        if r.watch_only && real.contains(&(r.elem, r.what, r.of_parent)) {
            r.watch_only = false;
        }
    }
    first_of_each(&mut s.geo_reads, |r| (r.elem, r.what));
    first_of_each(&mut s.prop_reads, |x| x.clone());
    first_of_each(&mut s.implicit_reads, |x| *x);
    first_of_each(&mut s.enabled_reads, |x| *x);
    first_of_each(&mut s.shown_reads, |x| *x);
    first_of_each(&mut s.poll_reads, |x| (x.0, x.1 as *const _ as usize));
}

static K_TARGET_MOVED: SignalSpec = SignalSpec { name: "targetMoved", field: "on_target_moved", ctx: "target_moved_ctx", params: &[] };

impl Sema<'_> {
    pub fn params_pending(&self, f: &File, fr: FuncRef) -> bool {
        params_pending_of(func_decl(f, fr))
    }

    /// Gives each untyped parameter the type of the argument this call passes for it. The
    /// arguments have been checked.
    pub fn infer_params(&mut self, f: &mut File, fr: FuncRef, e: &Expr) {
        let n = func_decl(f, fr).params.len();
        let fname = func_decl(f, fr).name.clone();
        if n != e.a.len() {
            self.d.error(e.loc, format!("'{fname}' takes {n} argument(s), got {}", e.a.len()));
            return;
        }
        for (i, a) in e.a.iter().enumerate() {
            let p = func_decl(f, fr).params[i].clone();
            let got = &a.ty;
            if !p.inferred || p.ty.kind != TypeKind::Unknown {
                let what = format!("argument {} of '{fname}'", i + 1);
                self.require_assignable(f, got, &p.ty, a.loc, &what);
                continue;
            }
            if got.kind == TypeKind::Unknown || got.kind == TypeKind::Void {
                self.d.error(a.loc, format!("the type of '{0}' cannot be told from this argument; write it after the parameter, as in {0}: int", p.name));
                continue;
            }
            func_decl_mut(f, fr).params[i].ty = got.clone();
        }
    }

    /// Checks a function once, whenever it is first needed: in declaration order, or
    /// earlier when a function declared before it calls it, or later when its parameter
    /// types come from a call in a handler or a binding. One that is being checked already
    /// is recursion, which close_functions() reports.
    pub fn ensure_function(&mut self, f: &mut File, c: CompId, index: i32) {
        let i = index as usize;
        if i >= self.fncheck.fn_state.len() || self.fncheck.fn_state[i] != 0 {
            return;
        }
        self.fncheck.fn_state[i] = 1;
        self.function(f, c, index);
        self.fncheck.fn_state[i] = 2;
    }

    /// Closes one function checked after close_functions() ran: what it reads and writes
    /// through every call it makes.
    pub fn close_lazy(&mut self, f: &mut File, c: CompId, index: i32) {
        let n = f.components[c.idx()].funcs.len();
        let mut state = vec![0u8; n];
        let mut path = Vec::new();
        self.close_function(f, c, index, &mut state, &mut path);
        self.settle_function(f, c, index as usize);
    }

    /// fn.writes and fn.uses_ctx from its closed FnInfo. Slot 0 is the display scale, which
    /// every length and every piece of geometry reads; generated code reaches it through
    /// the context.
    fn settle_function(&mut self, f: &mut File, c: CompId, i: usize) {
        let fi = &self.fns[i];
        let writes = !fi.all_writes.is_empty();
        let uses_ctx = writes || fi.all.deps.contains(&0);
        let fd = &mut f.components[c.idx()].funcs[i];
        fd.writes = writes;
        fd.uses_ctx = uses_ctx;
    }

    pub fn function(&mut self, f: &mut File, c: CompId, index: i32) {
        let i = index as usize;
        let fr = comp_func(c, i);
        {
            let fd = &mut f.components[c.idx()].funcs[i];
            fd.param_used = vec![false; fd.params.len()];
            fd.ret_state = 0;
        }
        let fd = &f.components[c.idx()].funcs[i];
        if fd.is_native {
            let (loc, params) = (fd.loc, fd.params.clone());
            for p in &params {
                if p.inferred {
                    self.d.error(loc, format!("a native function's parameters need their types, as in {}: int; C++ cannot work them out", p.name));
                }
                // Its body is C++ against the names as written: no renaming.
                if let Some(why) = crate::cxx_names::why_reserved(&p.name) {
                    self.d.error(loc, format!("a native function's parameter cannot be called '{}': it is {why}, and the body sees it by that name", p.name));
                }
            }
        }

        let fd = &f.components[c.idx()].funcs[i];
        let scope = self.scratch.scope(Vec::new());
        let mut env = Env {
            comp: Some(c),
            info: true,
            params: Some(Rc::new(fd.params.clone())),
            slot: Some(SlotAt::Fn(i)),
            func: Some(fr),
            fn_: index,
            scope: Some(scope),
            elem: fd.scope_elem, // a child's function reads its element first
            ..Env::default()
        };

        if fd.is_native {
            self.native_function(f, fr, &mut env);
            return;
        }
        if fd.has_reads {
            let (loc, name) = (fd.loc, fd.name.clone());
            self.d.error(loc, format!("reads(...) is only for native functions; dilc works out what '{name}' reads from its body"));
        }

        // The body out of the File while it is checked (D14): its statements here, its
        // locals where the Env says.
        let mut body = std::mem::take(&mut f.components[c.idx()].funcs[i].body);
        env.body = Some(self.scratch.body(std::mem::take(&mut body.locals)));
        let flow = self.block(f, &mut body.stmts, &mut env);
        body.locals = std::mem::take(&mut self.scratch.bodies[env.body.expect("set")]);
        f.components[c.idx()].funcs[i].body = body;

        // No `-> type`: the body said what it returns, or that it returns nothing.
        let fd = &mut f.components[c.idx()].funcs[i];
        if !fd.ret_declared && fd.ret_state != 1 {
            fd.ret = Type::of(TypeKind::Void);
        }
        if fd.ret.kind != TypeKind::Void && fd.ret.kind != TypeKind::Unknown && flow != Flow::Exit {
            let (loc, m) = (fd.loc, format!("'{}' does not return a {} on every path; end it with a return", fd.name, type_name(&fd.ret)));
            self.d.error(loc, m);
        }
    }

    /// A native body is code that dilc cannot see into. What it reads is what its
    /// reads(...) says; with no list it may do anything, so only a handler can call it. It
    /// always takes the frame context, which also makes a binding that calls it recompute in
    /// flush() rather than fold into the constructor.
    fn native_function(&mut self, f: &mut File, fr: FuncRef, env: &mut Env) {
        let fi = env.fn_ as usize;
        let n = func_decl(f, fr).params.len();
        func_decl_mut(f, fr).param_used = vec![true; n];

        let fd = func_decl(f, fr);
        let (loc, params) = (fd.loc, fd.params.clone());
        for p in &params {
            self.native_name(&p.name, loc, "a parameter of a native function");
            if self.current_info.as_ref().and_then(|info| find_id(f, info, &p.name, None)).is_some() {
                self.d.error(loc, format!("parameter '{}' has the name of an element, which a native body already sees by its id; rename one of them", p.name));
            }
        }

        self.fns[fi].reads.deps.push(0);
        if !func_decl(f, fr).has_reads {
            self.fns[fi].writes = "is native C++ with no reads(...)".into();
            return;
        }

        let mut reads = std::mem::take(&mut func_decl_mut(f, fr).reads);
        for r in &mut reads {
            let name = r.kind == ExprKind::Ident || (r.kind == ExprKind::Member && r.a[0].kind == ExprKind::Ident);
            if !name {
                self.d.error(r.loc, "reads(...) lists names, such as title or list.offset");
                continue;
            }
            let param = r.kind == ExprKind::Ident && params.iter().any(|p| p.name == r.text);
            if param {
                self.d.error(r.loc, format!("'{}' is a parameter, which a native function always reads; list only what it reads besides its parameters", r.text));
                continue;
            }
            self.check(f, r, env, Type::default());
        }
        func_decl_mut(f, fr).reads = reads;
    }

    /// Closes every function's reads and writes over the calls it makes, and rejects
    /// recursion, through which neither would have an end.
    pub fn close_functions(&mut self, f: &mut File, c: CompId) {
        let n = f.components[c.idx()].funcs.len();
        let mut state = vec![0u8; n]; // 0 untouched, 1 on the path, 2 done
        let mut path = Vec::new();
        for i in 0..n {
            if state[i] == 0 {
                self.close_function(f, c, i as i32, &mut state, &mut path);
            }
        }
        for i in 0..n {
            self.settle_function(f, c, i);
        }
    }

    fn close_function(&mut self, f: &File, c: CompId, i: i32, state: &mut Vec<u8>, path: &mut Vec<i32>) {
        let iu = i as usize;
        state[iu] = 1;
        path.push(i);

        {
            let fi = &mut self.fns[iu];
            fi.all = fi.reads.clone();
            fi.all_writes = fi.writes.clone();
            fi.all_assigns = fi.assigns.clone();
        }

        let funcs = &f.components[c.idx()].funcs;
        let calls = self.fns[iu].calls.clone();
        for k in calls {
            let ku = k as usize;
            if state[ku] == 1 {
                let from = path.iter().position(|&p| p == k).expect("on the path");
                let mut chain = String::new();
                for &p in &path[from..] {
                    chain += &format!("{} -> ", funcs[p as usize].name);
                }
                chain += &funcs[ku].name;
                self.d.error(funcs[iu].loc, format!("recursion: {chain}; a function cannot call itself, directly or through another"));
                continue;
            }
            if state[ku] == 0 {
                self.close_function(f, c, k, state, path);
            }
            let g = self.fns[ku].clone();
            let fi = &mut self.fns[iu];
            merge(&mut fi.all, &g.all);
            if fi.all_writes.is_empty() && !g.all_writes.is_empty() {
                fi.all_writes = format!("calls '{}', which {}", funcs[ku].name, g.all_writes);
            }
            if fi.all_assigns.is_empty() && !g.all_assigns.is_empty() {
                fi.all_assigns = format!("calls '{}', which {}", funcs[ku].name, g.all_assigns);
            }
        }
        dedupe(&mut self.fns[iu].all);

        path.pop();
        state[iu] = 2;
    }

    /// A binding calls function i of `c`, and so everything it calls (S3-4).
    pub fn mark_binding_calls(&mut self, f: &File, c: CompId, i: i32) {
        let funcs = &f.components[c.idx()].funcs;
        if i < 0 || i as usize >= funcs.len() || funcs[i as usize].binding_calls.get() {
            return;
        }
        funcs[i as usize].binding_calls.set(true);
        if (i as usize) < self.fns.len() {
            for k in self.fns[i as usize].calls.clone() {
                self.mark_binding_calls(f, c, k);
            }
        }
    }

    /// What a DragHandler or a PinchHandler moves -- its `target`, the item it is in unless
    /// it says otherwise, nothing for `null` -- and a MouseArea's `drag.target` (the third gaps round
    /// H4). The runtime writes the target's x and y (and a pinch's scale and rotation) as it
    /// moves, and then says so through the handler's on_target_moved: dilc listens with a
    /// handler of its own whose statements write each of those properties back to itself,
    /// which is what an assignment from a handler does in full. The properties count as
    /// written, so each has a slot to replace and to hear.
    pub fn handler_targets(&mut self, f: &mut File, c: CompId, hi: &mut i32) {
        let root = f.components[c.idx()].root.expect("a component's root");
        let cname = f.components[c.idx()].name.clone();
        let elements = self.current_info.as_ref().expect("an Info").elements.clone();
        for e in elements {
            let el = f.elem(e);
            if el.instance_of.is_some() || el.pseudo {
                continue;
            }
            let k = kind_of(f, el).to_string();
            let (drag, pinch, area) = (k == "DragHandler", k == "PinchHandler", k == "MouseArea");
            if !drag && !pinch && !area {
                continue;
            }
            let a = find_assignment(el, if area { "drag.target" } else { "target" });
            let t = if let Some(v) = a.and_then(|a| a.value.as_deref()) {
                if v.kind != ExprKind::Ident || v.text == "null" {
                    continue; // a target that is not an id is said where it is checked
                }
                // A handler's `parent` is the item it is in, as a MouseArea's is.
                let n = &v.text;
                if n == "parent" {
                    el.parent
                } else if *n == cname || f.elem(root).has_id(n) {
                    Some(root)
                } else {
                    find_id(f, self.current_info.as_ref().expect("an Info"), n, Some(e))
                }
            } else if drag || pinch {
                el.parent // default: the item it is in
            } else {
                None
            };
            let Some(t) = t else { continue };
            let tx = f.elem(t);
            if tx.pseudo || tx.is_handler || (tx.owning_repeat.is_some() && tx.owning_repeat != el.owning_repeat) {
                continue; // no item to move; the assignment's own check says why
            }
            let eloc = el.loc;
            f.elem_mut(e).move_target = Some(t);

            let mut h = Handler::new(eloc, "onTargetMoved");
            h.synthesized = true; // the linter's self-assign skips it
            h.kind = HandlerKind::Signal;
            h.signal_of = Some(builtin_signal_ref(&K_TARGET_MOVED));
            h.rt_field = K_TARGET_MOVED.field.into();
            h.rt_ctx = K_TARGET_MOVED.ctx.into();
            h.index = *hi;
            *hi += 1;
            let mut props = vec!["x", "y"];
            if pinch {
                props.extend(["scale", "rotation"]);
            }
            let tk = kind_of(f, f.elem(t)).to_string();
            for p in props {
                let Some(spec) = find_spec(&tk, p).filter(|s| s.sink == Sink::Field) else { continue };
                self.written.push(Written { stmt_loc: None, elem: t, spec });
                // The field itself, as the runtime just left it -- not the laid-out
                // geometry, which the next layout pass has yet to move.
                let raw = || {
                    let mut x = Expr::new(ExprKind::Member, eloc);
                    x.text = p.into();
                    x.r#ref = Ref::ElemProp;
                    x.ref_elem = Some(t);
                    x.ref_spec = Some(spec);
                    x.ty = Type::of(TypeKind::Real);
                    Box::new(x)
                };
                let mut s = Stmt::new(StmtKind::Assign, eloc);
                s.op = "=".into();
                s.tgt = Target::ElemProp;
                s.elem = Some(t);
                s.spec = Some(spec);
                s.target = Some(raw());
                s.value = Some(raw());
                h.body.stmts.push(s);
            }
            f.elem_mut(e).handlers.push(h);
        }
    }

    /// Marks every element property a handler or function assigns. One the .dil never
    /// sets gets an assignment with no value, so that it has a slot for whatever reads it
    /// to depend on. This runs before any element binding is checked, which is what makes
    /// growing `props` safe: nothing points into it.
    pub fn mark_written(&mut self, f: &mut File) {
        for w in self.written.clone() {
            // By what it writes, not by what it is called: `border.color` and `borderColor`
            // are two spellings of one field, and a second assignment for the same field
            // would fight the first. An anchor edge a handler chooses is written as its
            // AnchorPick, which the element's own `anchors.left:` becomes when it chooses
            // too (dilc review 2026-11-04h).
            let pick = w.spec.field.starts_with("anchors->pick");
            let k = kind_of(f, f.elem(w.elem)).to_string();
            let found = f.elem(w.elem).props.iter().position(|x| {
                let xs = find_spec(&k, &x.name);
                xs.is_some_and(|xs| std::ptr::eq(xs, w.spec)) || (pick && x.name == w.spec.name) || (!pick && xs.is_some_and(|xs| xs.sink == w.spec.sink && xs.field == w.spec.field))
            });
            let i = match found {
                Some(i) => i,
                None => {
                    // An alias has no statement behind it, so the element is the best place
                    // to point at.
                    let loc = w.stmt_loc.unwrap_or(f.elem(w.elem).loc);
                    let added = Assignment { loc, name: w.spec.name.into(), ..Assignment::default() };
                    let el = f.elem_mut(w.elem);
                    el.props.push(added);
                    el.props.len() - 1
                }
            };
            f.elem_mut(w.elem).props[i].written = true;
        }
    }
}
