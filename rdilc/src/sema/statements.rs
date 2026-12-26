//! Statements, first half (dil_sema.cpp 26638..27615): block(), stmt(), breaks_out(),
//! condition(), let(), warn_cut(), declare(), for_range(), expr_may_write(),
//! body_may_write(), temp_rooted(), list_root(), changes(), describe_path(),
//! is_path_target(), lvalue_path(), ret(), global_assignment(); with path_root() (24750) and
//! writes_anything() (26184). The rest of the section (assign() and what it calls) is in
//! assign.rs.

use super::blocks::clone_expr;
use super::check::as_condition;
use super::declare::{global_prop_candidates, holds_model, struct_decl};
use super::did_you_mean::did_you_mean;
use super::element_tables::is_platform_ns;
use super::env::Env;
use super::functions::Flow;
use super::lookup::find_id;
use super::members::{block_prop, comp_prop, prop_decl};
use super::read_element::sees_block_element;
use super::run::Sema;
use crate::ast::*;
use crate::parser::type_name;

pub fn path_root(e: &Expr) -> &Expr {
    let mut cur = e;
    while (cur.kind == ExprKind::Member || cur.kind == ExprKind::Index) && !cur.a.is_empty() {
        cur = &cur.a[0];
    }
    cur
}

pub fn writes_anything(b: &Block) -> bool {
    // Target::None is a read; Target::Local touches nothing the screen can see. Everything
    // else writes, list methods included.
    b.iter().any(|s| (s.tgt != Target::None && s.tgt != Target::Local) || writes_anything(&s.body) || writes_anything(&s.else_body))
}

/// A `break` that leaves this loop, rather than one nested inside it.
pub fn breaks_out(b: &Block) -> bool {
    b.iter().any(|s| {
        s.kind == StmtKind::Break || (s.kind == StmtKind::Block && breaks_out(&s.body)) || (s.kind == StmtKind::If && (breaks_out(&s.body) || breaks_out(&s.else_body)))
    })
}

/// A `continue` or a `break` anywhere in the body, outside nested loops: a do-while's test
/// may end the loop then.
fn jumps(b: &Block) -> bool {
    b.iter().any(|x| {
        x.kind == StmtKind::Break || x.kind == StmtKind::Continue || ((x.kind == StmtKind::Block || x.kind == StmtKind::If) && (jumps(&x.body) || jumps(&x.else_body)))
    })
}

/// Whether statements may change state: assign anything but a local, or call anything but
/// a builtin -- a function, a list or model method, an instance's or a global's function, a
/// callback (dilc review 2026-10-19).
pub fn expr_may_write(e: Option<&Expr>) -> bool {
    let Some(e) = e else { return false };
    if e.kind == ExprKind::Call && e.callee != Callee::None && e.callee != Callee::Builtin {
        return true;
    }
    expr_may_write(e.object.as_deref())
        || e.a.iter().any(|x| expr_may_write(Some(x)))
        || e.parts.iter().any(|p| expr_may_write(p.expr.as_deref()))
        || e.block.as_ref().is_some_and(|b| body_may_write(&b.borrow().stmts))
}

pub fn body_may_write(b: &Block) -> bool {
    if writes_anything(b) {
        return true;
    }
    b.iter().any(|s| {
        expr_may_write(s.value.as_deref()) || expr_may_write(s.end.as_deref()) || expr_may_write(s.target.as_deref()) || body_may_write(&s.body) || body_may_write(&s.else_body)
    })
}

/// A list reached through a step from a value nothing holds -- `f()[0]`, `(c ? f() :
/// g()).items`: a reference into it dies with the statement.
pub fn temp_rooted(e: &Expr) -> bool {
    let mut cur = e;
    let mut steps = false;
    while (cur.kind == ExprKind::Member && cur.r#ref == Ref::Field) || cur.kind == ExprKind::Index {
        cur = &cur.a[0];
        steps = true;
    }
    steps && matches!(cur.kind, ExprKind::Call | ExprKind::Ternary | ExprKind::ListLit | ExprKind::StructLit | ExprKind::Binary)
}

/// What a list expression is part of, after it has been checked: a local, or a component
/// property. Neither, for a list a call returns.
pub fn list_root(e: &Expr, env: &Env) -> (i32, Option<PropRef>) {
    let mut cur = e;
    while (cur.kind == ExprKind::Member && cur.r#ref == Ref::Field) || cur.kind == ExprKind::Index {
        cur = &cur.a[0];
    }
    if cur.r#ref == Ref::Local {
        (cur.local, None)
    } else if cur.r#ref == Ref::Prop && cur.prop_index >= 0 {
        (-1, env.comp.map(|c| comp_prop(c, cur.prop_index as usize)))
    } else {
        (-1, None)
    }
}

/// Whether any statement in `b`, at any depth, changes the local or the property: assigns
/// it, assigns part of it, or calls a list method on it.
pub fn changes(b: &Block, local: i32, prop: Option<PropRef>) -> bool {
    b.iter().any(|s| {
        let hits = (local >= 0 && s.local == local && (s.tgt == Target::Local || s.tgt == Target::Path)) || (prop.is_some() && s.prop == prop && (s.tgt == Target::Prop || s.tgt == Target::Path));
        hits || changes(&s.body, local, prop) || changes(&s.else_body, local, prop)
    })
}

pub fn describe_path(e: &Expr) -> String {
    match e.kind {
        ExprKind::Ident => e.text.clone(),
        ExprKind::Member => format!("{}.{}", describe_path(&e.a[0]), e.text),
        ExprKind::Index => format!("{}[...]", describe_path(&e.a[0])),
        ExprKind::Call => format!("{}(...)", e.text),
        _ => "...".into(),
    }
}

/// The expression `d` steps down `e`'s first operands (dilc walks them with a pointer).
pub fn at_depth(e: &mut Expr, d: usize) -> &mut Expr {
    let mut x = e;
    for _ in 0..d {
        x = &mut x.a[0];
    }
    x
}

impl Sema<'_> {
    fn scope_len(&self, env: &Env) -> usize {
        env.scope.map_or(0, |s| self.scratch.scopes[s].len())
    }

    fn scope_truncate(&mut self, env: &Env, mark: usize) {
        if let Some(s) = env.scope {
            self.scratch.scopes[s].truncate(mark);
        }
    }

    pub fn locals_mut(&mut self, env: &Env) -> &mut Vec<Local> {
        &mut self.scratch.bodies[env.body.expect("statements without a body")]
    }

    pub fn block(&mut self, f: &mut File, b: &mut Block, env: &mut Env) -> Flow {
        let mark = self.scope_len(env);
        let mut flow = Flow::Next;
        for s in b.iter_mut() {
            if flow != Flow::Next {
                self.d.error(s.loc, "unreachable: nothing after a return, break or continue in the same block runs");
                break;
            }
            flow = self.stmt(f, s, env);
        }
        self.scope_truncate(env, mark);
        flow
    }

    pub fn stmt(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) -> Flow {
        match s.kind {
            StmtKind::Block => {
                if s.name == "benchmark" && !env.comp.is_some_and(|c| f.components[c.idx()].base == "TestCase") {
                    self.d.error(s.loc, "'benchmark { }' belongs in a function of a TestCase");
                }
                let mut body = std::mem::take(&mut s.body);
                let flow = self.block(f, &mut body, env);
                s.body = body;
                // (a merged handler's `return` leaves it, and the next one runs)
                if !s.handler_part {
                    return flow;
                }
                // (in a function -- a Window's dil_closing -- its native code may do anything)
                if s.is_native && env.fn_ >= 0 {
                    let i = &mut self.fns[env.fn_ as usize];
                    i.reads.deps.push(0);
                    i.writes = "runs native C++ with no reads(...)".into();
                }
                Flow::Next
            }
            StmtKind::Let => {
                self.let_(f, s, env);
                Flow::Next
            }
            StmtKind::Assign => {
                self.assign(f, s, env);
                Flow::Next
            }
            StmtKind::Expr => self.expr_stmt(f, s, env),
            StmtKind::If => {
                let what = if self.fncheck.next_if_ternary { "?:" } else { "if" };
                self.fncheck.next_if_ternary = false;
                if let Some(v) = s.value.as_deref_mut() {
                    self.condition(f, v, env, what);
                }
                let mut body = std::mem::take(&mut s.body);
                let a = self.block(f, &mut body, env);
                s.body = body;
                if s.else_body.is_empty() {
                    return Flow::Next;
                }
                let mut eb = std::mem::take(&mut s.else_body);
                let b = self.block(f, &mut eb, env);
                s.else_body = eb;
                if a == Flow::Next || b == Flow::Next {
                    return Flow::Next;
                }
                if a == Flow::Exit && b == Flow::Exit { Flow::Exit } else { Flow::Jump }
            }
            StmtKind::While => {
                if let Some(v) = s.value.as_deref_mut() {
                    self.condition(f, v, env, "while");
                }
                env.loops += 1;
                let mut body = std::mem::take(&mut s.body);
                self.block(f, &mut body, env);
                s.body = body;
                env.loops -= 1;
                // `while true` that nothing breaks out of never falls through: what follows
                // it is unreachable, and a function needs no return after it.
                let forever = s.value.as_deref().is_some_and(|v| v.kind == ExprKind::BoolLit && v.bval);
                if forever && !breaks_out(&s.body) { Flow::Exit } else { Flow::Next }
            }
            // `do { } while (c)`: the body runs once before the test, so a body that always
            // returns makes what follows unreachable; the test sees none of the body's
            // locals, as in JavaScript.
            StmtKind::DoWhile => {
                env.loops += 1;
                let mut body = std::mem::take(&mut s.body);
                let fl = self.block(f, &mut body, env);
                s.body = body;
                env.loops -= 1;
                if let Some(v) = s.value.as_deref_mut() {
                    self.condition(f, v, env, "do-while");
                }
                // A `continue` goes to the test, which may end the loop.
                if jumps(&s.body) {
                    return Flow::Next;
                }
                let forever = s.value.as_deref().is_some_and(|v| v.kind == ExprKind::BoolLit && v.bval);
                if fl == Flow::Exit || forever { Flow::Exit } else { Flow::Next }
            }
            StmtKind::For => {
                self.for_range(f, s, env);
                Flow::Next
            }
            StmtKind::Return => {
                self.ret(f, s, env);
                Flow::Exit
            }
            StmtKind::Break | StmtKind::Continue => {
                if env.loops == 0 {
                    let w = if s.kind == StmtKind::Break { "break" } else { "continue" };
                    self.d.error(s.loc, format!("'{w}' is only allowed inside a for or while loop"));
                }
                Flow::Jump
            }
        }
    }

    /// stmt()'s StmtKind::Expr: a call standing alone.
    fn expr_stmt(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) -> Flow {
        let Some(mut v) = s.value.take() else {
            return Flow::Next; // a parse error, already reported
        };
        if v.kind != ExprKind::Call && !(v.kind == ExprKind::Stmts && v.inline_fn) {
            self.d.error(s.loc, "this does nothing on its own; a statement assigns, calls, declares with let, or is an if, for, while, return, break or continue");
            s.value = Some(v);
            return Flow::Next;
        }
        self.call(f, &mut v, env);
        self.reject_percent(&v);
        // A list method changes the list it is called on: a local, or a property, which
        // makes this a write.
        if v.callee == Callee::ElementMethod {
            s.value = Some(v);
            return Flow::Next; // it changes the element, not any value here
        }
        if v.callee == Callee::ListMethod && v.object.is_some() {
            // `row.tags.append(x)` in a delegate: the list in the row's place (dilc review
            // 2026-10-19 S2-5).
            if self.row_place(f, &mut v.object, env) {
                let Some(obj) = v.object.as_deref() else {
                    s.value = Some(v);
                    return Flow::Next; // row_place() has said why
                };
                let r = path_root(obj);
                let lm = if r.kind == ExprKind::Ident { self.current_info.as_ref().and_then(|i| find_id(f, i, &r.text, env.elem)) } else { None };
                if let Some(lm) = lm
                    && f.elem(lm).kind == "ListModel"
                {
                    // `model.tags.append(x)` on a ListModel's row: the role read, changed and
                    // given back -- { let l = lm.get(i).tags; l.append(x); lm.setProperty(i,
                    // "tags", l) } (dilc review 2026-10-19, fix rep).
                    if obj.kind != ExprKind::Member || obj.a[0].kind != ExprKind::Index || obj.a[0].a[0].kind != ExprKind::Ident {
                        self.d.error(v.loc, "a ListModel's row is changed one role at a time; a list deeper in it cannot be changed in place");
                        s.value = Some(v);
                        return Flow::Next;
                    }
                    let loc = s.loc;
                    let role = obj.text.clone();
                    let lmid = obj.a[0].a[0].text.clone();
                    let index = clone_expr(&obj.a[0].a[1]);
                    let tmp = format!("dil_lm_list{}_", self.made_row_index);
                    self.made_row_index += 1;
                    let ident = |n: &str| {
                        let mut x = Expr::new(ExprKind::Ident, loc);
                        x.text = n.into();
                        x
                    };
                    let call_on = |on: &str, func: &str| {
                        let mut x = Expr::new(ExprKind::Call, loc);
                        x.text = func.into();
                        x.qual = on.into();
                        x.object = Some(Box::new(ident(on)));
                        x
                    };
                    // let tmp = lm.get(i).role
                    let mut get = call_on(&lmid, "get");
                    get.a.push(clone_expr(&index));
                    let mut rd = Expr::new(ExprKind::Member, loc);
                    rd.text = role.clone();
                    rd.a.push(get);
                    let mut let_ = Stmt::new(StmtKind::Let, loc);
                    let_.name = tmp.clone();
                    let_.value = Some(Box::new(rd));
                    // tmp.<method>(args)
                    let mut change = Stmt::new(StmtKind::Expr, loc);
                    let mut cv = call_on(&tmp, &v.text);
                    for a in &v.a {
                        cv.a.push(clone_expr(a));
                    }
                    change.value = Some(Box::new(cv));
                    // lm.setProperty(i, "role", tmp)
                    let mut put = Stmt::new(StmtKind::Expr, loc);
                    let mut pv = call_on(&lmid, "setProperty");
                    pv.a.push(index);
                    let mut name = Expr::new(ExprKind::StringLit, loc);
                    name.text = role;
                    pv.a.push(name);
                    pv.a.push(ident(&tmp));
                    put.value = Some(Box::new(pv));
                    s.kind = StmtKind::Block;
                    s.value = None;
                    s.body = vec![let_, change, put];
                    return self.stmt(f, s, env);
                }
                let mut obj = v.object.take().expect("checked");
                self.lvalue_path(f, &mut obj, env, s, false);
                v.object = Some(obj);
                s.value = Some(v);
                return Flow::Next;
            }
            let mut obj = v.object.take().expect("checked");
            self.lvalue_path(f, &mut obj, env, s, true);
            v.object = Some(obj);
        }
        s.value = Some(v);
        Flow::Next
    }

    pub fn condition(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, what: &str) {
        let t = self.check(f, e, env, Type::of(TypeKind::Bool));
        if !as_condition(f, e, &t) {
            self.d.error(e.loc, format!("the condition of '{what}' must be a bool, not {}", type_name(&t)));
        }
        self.reject_percent(e);
    }

    pub fn let_(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) {
        let mut decl = std::mem::take(&mut s.decl);
        self.resolve(f, &mut decl, s.loc);
        s.decl = decl;
        let mut t = s.decl.clone();
        if let Some(v) = s.value.as_deref_mut() {
            let got = self.check_assign(f, v, env, &s.decl);
            self.reject_percent(v);
            if s.decl.kind != TypeKind::Unknown {
                let what = format!("'{}'", s.name);
                self.require_assignable(f, &got, &s.decl, v.loc, &what);
            } else {
                t = got;
            }
        }
        if holds_model(&t) {
            self.d.error(s.loc, "a let cannot hold a model; read the property where it is needed");
            t = Type::default();
        }
        self.declare(s, env, t, false);
        let (is_const, inferred, guessed) = (s.is_const, s.value.is_none() && s.decl.kind == TypeKind::Unknown, s.decl.kind == TypeKind::Unknown);
        let l = &mut self.locals_mut(env)[s.local as usize];
        l.is_const = is_const;
        // `var x;`: typed by its first assignment.
        if inferred {
            l.inferred = true;
        }
        l.guessed = guessed;
    }

    /// JavaScript's `var total = 0`, then `total += price * 0.5`: the local is an int,
    /// because its first value was one, and every real given to it afterwards is cut down
    /// to a whole number -- where the source it came from kept the fraction. Nothing is wrong
    /// by DIL's rules, so the build goes on; the warning says how to keep the fraction, once
    /// for each local.
    pub fn warn_cut(&mut self, s: &Stmt, env: &Env, local: usize) {
        let l = &self.scratch.bodies[env.body.expect("a body")][local];
        let Some(v) = s.value.as_deref() else { return };
        if !l.guessed || l.warned || l.ty.kind != TypeKind::Int {
            return;
        }
        if v.kind != ExprKind::Unary || v.op != "int" || v.a.is_empty() || v.a[0].ty.kind != TypeKind::Real {
            return;
        }
        if v.a[0].kind == ExprKind::Unary && v.a[0].op == "strnum" {
            return; // a string read as a number: nothing was a real before this
        }
        let name = l.name.clone();
        self.locals_mut(env)[local].warned = true;
        self.d.warn(
            s.loc,
            format!("'{name}' is an int, as its first value was, so the real given to it here is cut down to a whole number; declare it `let {name}: real` to keep the fraction, or round what goes in to say this is meant"),
        );
    }

    /// After the initialiser is checked, so `let x = x + 1` reads an outer x.
    pub fn declare(&mut self, s: &mut Stmt, env: &Env, t: Type, readonly: bool) {
        let locals = self.locals_mut(env);
        s.local = locals.len() as i32;
        locals.push(Local { name: s.name.clone(), ty: t, readonly, ..Local::default() });
        let sc = env.scope.expect("statements without a scope");
        self.scratch.scopes[sc].push((s.name.clone(), s.local));
    }

    pub fn for_range(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) {
        let mut var = Type::of(TypeKind::Int);
        let (mut local, mut prop) = (-1, None); // what a list being iterated is part of
        if s.end.is_none() {
            // for x in xs
            let v = s.value.as_deref_mut().expect("a for's list");
            let lt = self.check(f, v, env, Type::default());
            self.reject_percent(v);
            if lt.kind == TypeKind::List
                && let Some(el) = lt.elem.as_deref()
            {
                var = el.clone();
                (local, prop) = list_root(v, env);
            } else if lt.kind == TypeKind::Map
                && let Some(k) = lt.key.as_deref()
            {
                // `for k in m`: a map's keys, as `for (var k in obj)`
                // -- there is no `for k, v in m` form.
                var = k.clone();
                (local, prop) = list_root(v, env);
            } else {
                if lt.kind != TypeKind::Unknown {
                    self.d.error(v.loc, format!("for ... in needs a list, a map, or a range such as 0..n, not {}", type_name(&lt)));
                }
                var = Type::default();
            }
        } else {
            for x in [s.value.as_deref_mut(), s.end.as_deref_mut()].into_iter().flatten() {
                let t = self.check(f, x, env, Type::of(TypeKind::Int));
                self.reject_percent(x);
                if t.kind != TypeKind::Int && t.kind != TypeKind::Unknown {
                    self.d.error(x.loc, format!("a range runs over ints, not {}", type_name(&t)));
                }
            }
        }

        let mark = self.scope_len(env);
        self.declare(s, env, var, true);
        env.loops += 1;
        let mut body = std::mem::take(&mut s.body);
        self.block(f, &mut body, env);
        s.body = body;
        env.loops -= 1;
        self.scope_truncate(env, mark);

        if s.end.is_none() {
            // Iterated over a copy whenever the body may change anything: a global's list,
            // an instance's, a model row's field or a property is reached by other routes
            // too, such as a call (dilc review 2026-10-19 E1-5). A read-only body walks the
            // list in place -- unless it is part of a temporary, `f()[0]`, which dies before
            // the loop starts (E1-4).
            let v = s.value.as_deref().expect("a for's list");
            s.copy = body_may_write(&s.body) || temp_rooted(v);
            if (local >= 0 || prop.is_some()) && changes(&s.body, local, prop) {
                self.d.error(s.loc, format!("'{}' is changed while a for loop iterates it; change a copy, or apply the changes after the loop", describe_path(v)));
            }
        }
    }

    /// Part of a value -- p.a, xs[i], root.p.items[0] -- rather than a whole local, property
    /// or element property.
    pub fn is_path_target(&mut self, f: &File, t: &Expr, env: &Env) -> bool {
        if t.kind == ExprKind::Index {
            return true;
        }
        if t.kind != ExprKind::Member {
            return false;
        }
        let base = &t.a[0];
        if base.kind != ExprKind::Ident || self.is_local_or_param(env, &base.text) {
            return true;
        }
        let q = &base.text;
        if let Some(c) = env.comp
            && self.find_prop(f, c, q).is_none()
            && self.find_prop(f, c, &format!("{q}.{}", t.text)).is_some()
        {
            return false; // a grouped property, not a path into a value
        }
        let here = self.current_info.as_ref().and_then(|i| find_id(f, i, q, env.elem)).is_some();
        !(q == "parent" || Sema::is_component_name(f, env, q) || here || self.find_global(q).is_some())
    }

    /// Walks an assignment's target, or a list method's list, down to what it is part of: a
    /// local, or a component property. Fills s.local or s.prop, and s.path from there, and
    /// returns the type of what is written. `checked` says the indexes on the way were
    /// checked already, as a method's list has been.
    pub fn lvalue_path(&mut self, f: &mut File, t: &mut Expr, env: &mut Env, s: &mut Stmt, checked: bool) -> Type {
        // Screen.width = 3. The platform's facts belong to the host; say so rather than the
        // generic "only a local or a property" below.
        if t.kind == ExprKind::Member
            && t.a[0].kind == ExprKind::Ident
            && is_platform_ns(&t.a[0].text)
            && !self.is_local_or_param(env, &t.a[0].text)
            && self.current_info.as_ref().filter(|_| env.info).and_then(|i| find_id(f, i, &t.a[0].text, env.elem)).is_none()
        {
            let tail = if t.a[0].text == "Clipboard" { "; write it with Clipboard.setText()" } else { "" };
            self.d.error(t.loc, format!("'{}.{}' is read-only: the platform sets it{tail}", t.a[0].text, t.text));
            return Type::default();
        }

        // The steps, from the target inwards, are the first `n` levels of t's a[0] chain;
        // `cur` is level n.
        let mut n = 0usize;
        loop {
            let cur = at_depth(t, n);
            // root.p: a qualified component property is where a path starts.
            let qualified = cur.kind == ExprKind::Member && cur.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &cur.a[0].text) && Sema::is_component_name(f, env, &cur.a[0].text);
            if qualified || (cur.kind != ExprKind::Member && cur.kind != ExprKind::Index) {
                break;
            }
            n += 1;
        }

        let mut prop: Option<PropRef> = None;
        let mut local = -1;
        let mut refp: Option<String> = None; // a by-reference parameter (a MouseEvent)
        {
            let cur = at_depth(t, n);
            let (ck, ctext, cloc) = (cur.kind, cur.text.clone(), cur.loc);
            if ck == ExprKind::Ident {
                if let Some(sc) = env.scope
                    && let Some(l) = self.scratch.scopes[sc].iter().rev().find(|l| l.0 == ctext)
                {
                    local = l.1;
                }
                if local < 0
                    && let Some(ps) = env.params.clone()
                    && let Some(p) = ps.iter().find(|p| p.name == ctext)
                {
                    // A MouseEvent is the caller's, by reference: its fields may be written
                    // (the usual mouse.accepted = false).
                    if p.by_ref && n > 0 {
                        refp = Some(p.name.clone());
                    } else {
                        self.d.error(cloc, format!("'{ctext}' is a parameter and cannot be changed; copy it into a let"));
                        return Type::default();
                    }
                }
                if local < 0 && refp.is_none() {
                    let c = env.comp.expect("a component");
                    prop = self.find_prop(f, c, &ctext).map(|i| comp_prop(c, i));
                }
            } else if ck == ExprKind::Member {
                let c = env.comp.expect("a component");
                prop = self.find_prop(f, c, &ctext).map(|i| comp_prop(c, i));
            }
        }

        // A property of the element a repeated block makes, part of it written in a copy:
        // `tags.append(x)`, `p.n = 5`, `cell.hits[0] = 1` (dilc review 2026-10-19 S2-12).
        // The bare name is the nearest block's that declares it, as a read finds it;
        // `cell.hits` names the element.
        let mut block_root: Option<ElemId> = None;
        let cur_ident = at_depth(t, n).kind == ExprKind::Ident;
        if local < 0
            && refp.is_none()
            && cur_ident
            && let Some(me) = env.elem
        {
            let ctext = at_depth(t, n).text.clone();
            let mut r = f.elem(me).owning_repeat;
            while let Some(x) = r
                && block_root.is_none()
            {
                if let Some(&root) = f.elem(x).children.first()
                    && let Some(i) = f.elem(root).block_props.iter().position(|bp| bp.name == ctext)
                {
                    block_root = Some(root);
                    prop = Some(block_prop(root, i));
                }
                r = f.elem(x).owning_repeat;
            }
            if block_root.is_none() && prop.is_none() && n > 0 && at_depth(t, n - 1).kind == ExprKind::Member && env.info {
                let field = at_depth(t, n - 1).text.clone();
                if let Some(el) = self.current_info.as_ref().and_then(|i| find_id(f, i, &ctext, env.elem))
                    && f.elem(el).repeat_owner.is_some()
                    && sees_block_element(f, env, el)
                    && let Some(i) = f.elem(el).block_props.iter().position(|bp| bp.name == field)
                {
                    block_root = Some(el);
                    prop = Some(block_prop(el, i));
                    n -= 1;
                }
            }
            if block_root.is_some()
                && let Some(p) = prop
                && prop_decl(f, p).derived
            {
                let name = prop_decl(f, p).name.clone();
                self.d.error(at_depth(t, n).loc, format!("'{name}' is computed from other values, so no part of it can be changed"));
                return Type::default();
            }
        }

        // A global's property or an instance's, part of it written: `Reg.items[0] = v`,
        // `panel.tags.append(x)`, a row of `for t in Reg.items` (dilc review 2026-10-19, fix
        // rep). Written through a copy and the setter, which tells whoever watches it.
        let mut via_global: Option<GlobalId> = None;
        let mut via_inst: Option<ElemId> = None;
        if local < 0 && prop.is_none() && block_root.is_none() && at_depth(t, n).kind == ExprKind::Ident && n > 0 && at_depth(t, n - 1).kind == ExprKind::Member {
            let ctext = at_depth(t, n).text.clone();
            if !self.is_local_or_param(env, &ctext) {
                let (field, sloc) = (at_depth(t, n - 1).text.clone(), at_depth(t, n - 1).loc);
                let el = if env.info { self.current_info.as_ref().and_then(|i| find_id(f, i, &ctext, env.elem)) } else { None };
                if let Some(el) = el
                    && let Some(ic) = f.elem(el).instance_of
                    && sees_block_element(f, env, el)
                {
                    if let Some(pi) = f.components[ic.idx()].props.iter().position(|p| p.name == field || (!p.dotted.is_empty() && p.dotted == field)) {
                        let ip = &f.components[ic.idx()].props[pi];
                        if ip.readonly || (ip.derived && !ip.givable && ip.linked.is_none()) {
                            let why = if ip.readonly { "readonly".to_string() } else { format!("computed inside {}", f.components[ic.idx()].name) };
                            self.d.error(sloc, format!("'{ctext}.{field}' is {why}, so no part of it can be changed here"));
                            return Type::default();
                        }
                        via_inst = Some(el);
                        let pr = comp_prop(ic, pi);
                        prop = Some(pr);
                        if !f.elem(el).inst_written.contains(&pr) {
                            f.elem_mut(el).inst_written.push(pr);
                        }
                    }
                } else if el.is_none()
                    && let Some(g) = self.find_global(&ctext)
                {
                    // the last of that name, as dilc's loop leaves it
                    for (gi, gp) in f.globals[g.idx()].props.iter().enumerate() {
                        if gp.name != field {
                            continue;
                        }
                        if gp.derived || gp.readonly {
                            let why = if gp.readonly { "readonly" } else { "computed from other values" };
                            self.d.error(sloc, format!("'{ctext}.{field}' is {why}, so no part of it can be changed"));
                            return Type::default();
                        }
                        via_global = Some(g);
                        prop = Some(MemberRef { owner: Owner::Global(g), list: 0, index: gi as u32 });
                    }
                }
                if prop.is_some() {
                    n -= 1;
                }
            }
        }

        let cloc = at_depth(t, n).loc;
        let mut ty;
        if local >= 0 {
            let l = &mut self.locals_mut(env)[local as usize];
            if l.readonly {
                let m = format!("'{}' is a loop variable and cannot be changed", l.name);
                self.d.error(cloc, m);
                return Type::default();
            }
            if l.inferred && l.ty.kind == TypeKind::Unknown {
                let m = format!("'{}' has no value yet, so there is nothing of it to change; assign it whole first", l.name);
                self.d.error(cloc, m);
                return Type::default();
            }
            l.used = true;
            ty = l.ty.clone();
        } else if let Some(name) = &refp {
            ty = env.params.as_ref().and_then(|ps| ps.iter().find(|p| p.name == *name)).map(|p| p.ty.clone()).unwrap_or_default();
        } else if let Some(p) = prop {
            let pd = prop_decl(f, p);
            if !pd.bind_native.is_empty() {
                let m = format!("'{}' is bound to C++ and cannot be changed here", pd.name);
                self.d.error(cloc, m);
                return Type::default();
            }
            if via_global.is_none() && via_inst.is_none() {
                self.assigned.push((s.loc, p)); // a property of this component's
            }
            ty = prop_decl(f, p).ty.clone();
        } else {
            self.d.error(cloc, "only a local or a component property, or a part of one, can be changed here");
            return Type::default();
        }

        let mut path = Vec::new();
        for d in (0..n).rev() {
            let kind = at_depth(t, d).kind;
            if kind == ExprKind::Member {
                let (stext, sloc) = (at_depth(t, d).text.clone(), at_depth(t, d).loc);
                let fd = match (ty.kind, ty.st) {
                    (TypeKind::Struct, Some(st)) => struct_decl(f, st).fields.iter().position(|x| x.name == stext).map(|i| FieldRef { st, index: i as u32 }),
                    _ => None,
                };
                let Some(fr) = fd else {
                    if ty.kind == TypeKind::List && stext == "length" {
                        self.d.error(sloc, "a list's length cannot be assigned; use append, removeAt or clear");
                    } else if ty.kind != TypeKind::Unknown {
                        self.d.error(sloc, format!("a {} has no field '{stext}'", type_name(&ty)));
                    }
                    return Type::default();
                };
                let step = at_depth(t, d);
                step.r#ref = Ref::Field;
                step.field = Some(fr);
                path.push(PathStep { field: Some(fr), index: None, is_map: false });
                ty = struct_decl(f, fr.st).fields[fr.index as usize].ty.clone();
            } else if ty.kind == TypeKind::Map {
                // `m[k] = v`: insert-or-assign, like
                // std::unordered_map::operator[] -- no out-of-range concept, unlike a list's
                // index (dil_emit.cpp's path_write()).
                if !checked {
                    let mut sub = env.clone();
                    sub.length = false;
                    let want_key = ty.key.as_deref().cloned().unwrap_or_default();
                    let step = at_depth(t, d);
                    let ix = self.check(f, &mut step.a[1], &mut sub, want_key.clone());
                    self.reject_percent(&step.a[1]);
                    if want_key.kind != TypeKind::Unknown && ix.kind != want_key.kind && ix.kind != TypeKind::Unknown {
                        self.d.error(step.a[1].loc, format!("a {}'s key is {}, not {}", type_name(&ty), type_name(&want_key), type_name(&ix)));
                    }
                }
                let step = at_depth(t, d);
                // (the checked node, with what its names resolved to: clone_expr drops that)
                path.push(PathStep { field: None, index: Some(Box::new(step.a[1].clone())), is_map: true });
                ty = ty.elem.as_deref().cloned().unwrap_or_default();
            } else {
                let Some(el) = ty.elem.as_deref().filter(|_| ty.kind == TypeKind::List).cloned() else {
                    let step = at_depth(t, d);
                    // A row that `<=>` writes back (row_target()).
                    if step.op == "<=>" && ty.kind != TypeKind::Unknown {
                        self.d.error(
                            step.loc,
                            format!(
                                "a row of a {} cannot be linked with <=>: only a list<T> the component holds is written back. Bind it one way and watch the delegate's property to tell whoever owns the rows",
                                type_name(&ty)
                            ),
                        );
                    } else if ty.kind != TypeKind::Unknown {
                        self.d.error(step.loc, format!("only a list or a map can be indexed, not {}", type_name(&ty)));
                    }
                    return Type::default();
                };
                if !checked {
                    let mut sub = env.clone();
                    sub.length = false;
                    let step = at_depth(t, d);
                    let ix = self.check(f, &mut step.a[1], &mut sub, Type::of(TypeKind::Int));
                    self.reject_percent(&step.a[1]);
                    if ix.kind != TypeKind::Int && ix.kind != TypeKind::Unknown {
                        let tip = if ix.kind == TypeKind::Real { "; write Math.floor(...) around it" } else { "" };
                        self.d.error(step.a[1].loc, format!("an index is an int, not {}{tip}", type_name(&ix)));
                    }
                }
                let step = at_depth(t, d);
                // (the checked node, with what its names resolved to: clone_expr drops that)
                path.push(PathStep { field: None, index: Some(Box::new(step.a[1].clone())), is_map: false });
                ty = el;
            }
            at_depth(t, d).ty = ty.clone();
        }

        s.tgt = Target::Path;
        s.local = local;
        s.path_param = refp;
        s.prop = prop;
        s.elem = block_root.or(via_inst); // prop is that element's (block or instance)
        s.global = via_global; // ...or that global's
        s.path = path;
        t.ty = ty.clone();
        if let Some(p) = prop {
            let w = format!("changes '{}'", prop_decl(f, p).name);
            self.wrote(env, &w);
        }
        ty
    }

    pub fn ret(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) {
        if let Some(br) = env.block_ret.clone() {
            if br.kind == TypeKind::Void {
                if s.value.is_some() {
                    self.d.error(s.loc, "this function returns nothing; declare it with -> <type> to return a value");
                }
                return;
            }
            let Some(v) = s.value.as_deref_mut() else {
                self.d.error(s.loc, format!("a binding written as a block returns its value: return {}", type_name(&br)));
                return;
            };
            let got = self.check_assign(f, v, env, &br);
            self.reject_percent(v);
            self.require_assignable(f, &got, &br, v.loc, "the binding");
            return;
        }
        if env.func.is_none()
            && let Some(of) = env.override_of
        {
            // A function given to an instance's `property function` (S3-9).
            let (oname, oret) = (self.func_decl(f, of).name.clone(), self.func_decl(f, of).ret.clone());
            if oret.kind == TypeKind::Void {
                if s.value.is_some() {
                    self.d.error(s.loc, format!("'{oname}' returns nothing, so the function given to it cannot return a value"));
                }
                return;
            }
            let Some(v) = s.value.as_deref_mut() else {
                self.d.error(s.loc, format!("'{oname}' returns a {}, so the function given to it has to return one here", type_name(&oret)));
                return;
            };
            let got = self.check_assign(f, v, env, &oret);
            self.reject_percent(v);
            self.require_assignable(f, &got, &oret, v.loc, &format!("'{oname}'"));
            return;
        }
        let Some(fr) = env.func else {
            // onBackPressed answers whether it took the key.
            if env.handler_ret.kind != TypeKind::Void {
                let hr = env.handler_ret.clone();
                let Some(v) = s.value.as_deref_mut() else {
                    self.d.error(s.loc, "onBackPressed must say whether it took the key: return true or return false");
                    return;
                };
                let got = self.check_assign(f, v, env, &hr);
                self.reject_percent(v);
                self.require_assignable(f, &got, &hr, v.loc, "onBackPressed");
                return;
            }
            if s.value.is_some() {
                self.d.error(s.loc, "a handler cannot return a value");
            }
            return;
        };
        let fd = self.func_decl(f, fr);
        let (fname, ret_declared, is_native, ret_state, fret) = (fd.name.clone(), fd.ret_declared, fd.is_native, fd.ret_state, fd.ret.clone());

        // No `-> type`, a function may omit it: what it returns is what its returns say,
        // and they have to agree.
        if !ret_declared && !is_native {
            let Some(v) = s.value.as_deref_mut() else {
                if ret_state == 1 {
                    self.d.error(s.loc, format!("'{fname}' returns a {} elsewhere, so it cannot return nothing here", type_name(&fret)));
                } else {
                    self.func_decl_mut(f, fr).ret_state = 2;
                }
                return;
            };
            if ret_state == 2 {
                self.d.error(s.loc, format!("'{fname}' returns nothing elsewhere, so it cannot return a value here"));
                return;
            }
            // As it is written first, not as the earlier returns would have it: `return 0`
            // and then `return x * 0.5` make a real, whichever comes first.
            let mut got;
            // `() => refresh()`: an arrow (the parser's `=>` return) whose body calls
            // something that returns nothing runs it and returns nothing, as JavaScript's
            // does (dilc review 2026-10-19).
            if s.name == "=>" && v.kind == ExprKind::Call && ret_state != 1 {
                got = self.call(f, v, env);
                if got.kind == TypeKind::Void {
                    s.kind = StmtKind::Expr;
                    self.func_decl_mut(f, fr).ret_state = 2;
                    return;
                }
            } else {
                let want = if ret_state == 1 { fret.clone() } else { Type::default() };
                got = self.check(f, v, env, want);
            }
            let v = s.value.as_deref_mut().expect("checked");
            self.reject_percent(v);
            if got.kind == TypeKind::Unknown {
                return;
            }
            if got.kind == TypeKind::Void {
                self.d.error(v.loc, format!("'{fname}' returns the result of something that returns nothing"));
                return;
            }
            if ret_state == 1 {
                if fret.kind == TypeKind::Int && got.kind == TypeKind::Real {
                    self.func_decl_mut(f, fr).ret = Type::of(TypeKind::Real); // the ints returned so far are reals as they are
                    return;
                }
                // Anything else is given to the type so far, by conversion.
                got = self.converted(f, v, &got, &fret);
                let what = format!("the returns of '{fname}'");
                let u = self.unify(fret, got, v.loc, &what);
                self.func_decl_mut(f, fr).ret = u;
            } else {
                let fd = self.func_decl_mut(f, fr);
                fd.ret = got;
                fd.ret_state = 1;
            }
            return;
        }

        if fret.kind == TypeKind::Void {
            if s.value.is_some() {
                self.d.error(s.loc, format!("'{fname}' returns nothing; declare it with -> <type> to return a value"));
            }
            return;
        }
        let Some(v) = s.value.as_deref_mut() else {
            self.d.error(s.loc, format!("'{fname}' must return a {}", type_name(&fret)));
            return;
        };
        let got = self.check_assign(f, v, env, &fret);
        self.reject_percent(v);
        self.require_assignable(f, &got, &fret, v.loc, &format!("'{fname}'"));
    }

    /// A handler setting a global property, as C++ does with its setter.
    pub fn global_assignment(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env, g: GlobalId, name: &str, loc: crate::diag::Loc) {
        let gd = &f.globals[g.idx()];
        let gname = gd.name.clone();
        if let Some(pi) = gd.props.iter().position(|p| p.name == name) {
            let p = &gd.props[pi];
            if p.derived {
                self.d.error(loc, format!("'{gname}.{name}' is computed from other global properties, so it cannot be assigned"));
                return;
            }
            if p.readonly {
                self.d.error(loc, format!("'{gname}.{name}' is readonly; the app's C++ sets it ({gname}::set_{name}())"));
                return;
            }
            let pty = p.ty.clone();
            s.tgt = Target::Global;
            s.global = Some(g);
            s.prop = Some(MemberRef { owner: Owner::Global(g), list: 0, index: pi as u32 });
            self.wrote(env, &format!("assigns '{gname}.{name}'"));
            let v = s.value.as_deref_mut().expect("an assignment's value");
            let got = self.check_assign(f, v, env, &pty);
            self.reject_percent(v);
            self.require_assignable(f, &got, &pty, v.loc, &format!("'{gname}.{name}'"));
            return;
        }
        let m = format!("global '{gname}' has no property '{name}'{}", did_you_mean(name, &global_prop_candidates(gd)));
        self.d.error(loc, m);
    }
}
