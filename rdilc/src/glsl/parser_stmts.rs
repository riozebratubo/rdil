//! The GLSL subset's statements, declarations and the whole-shader checks
//! (dil_glsl_subset.cpp 1743..2948, parse() at 3260): starts_type(), parse_decl_stmt(),
//! constant(), keep_from_folding(), exact_value(), parse_stmt(), parse_block(),
//! parse_function(), parse_global(), predeclare(), own_name(), check_defined(),
//! check_recursion(), impure(), check_conditional_calls(), falls_through(),
//! check_returns(), parse_unit(), parse().

use super::ast::*;
use super::parser::{DoLoop, Parser, R, TokK, coerce, fail, is_type_name};
use super::subset::check_subset;
use super::tokenize;
use crate::loader::source_bytes;
use std::collections::HashMap;

const BOOL: Type = Type::new(Base::Bool, 1);

fn stmt_node(k: Sk, line: i32) -> Stmt {
    Stmt { kind: k, line, ..Stmt::default() }
}

fn fits(b: Base, v: i64) -> bool {
    if b == Base::Int { (-2147483648..=2147483647).contains(&v) } else { (0..=4294967295).contains(&v) }
}

fn const_var(vars: &[Var], e: &Expr) -> bool {
    e.var.is_some_and(|v| {
        let v = &vars[v];
        v.is_const && matches!(v.storage, Storage::Local | Storage::Global)
    })
}

/// Whether `e` is a constant expression (GLSL ES 3.00 4.3.3): literals, const variables, and
/// operators, constructors, swizzles and built-in calls over them -- not a derivative, not a
/// sampling, not a call of the shader's own.
fn constant(vars: &[Var], e: &Expr) -> bool {
    match e.kind {
        Ek::Lit => return true,
        Ek::Var => return const_var(vars, e),
        Ek::Builtin => {
            if matches!(e.name.as_str(), "dFdx" | "dFdy" | "fwidth" | "modf") {
                return false;
            }
        }
        Ek::Unary | Ek::Binary | Ek::Logic | Ek::Cond | Ek::Ctor | Ek::Convert | Ek::Splat | Ek::Swizzle | Ek::Index => {}
        _ => return false,
    }
    e.args.iter().all(|a| constant(vars, a))
}

/// Whether `e` is made of constants alone, as far as a compiler that folds them can tell.
fn all_constants(vars: &[Var], e: &Expr) -> bool {
    match e.kind {
        Ek::Lit => true,
        // A uniform is read-only too, but no constant.
        Ek::Var => const_var(vars, e),
        Ek::Unary | Ek::Binary | Ek::Logic | Ek::Cond | Ek::Ctor | Ek::Builtin | Ek::Swizzle | Ek::Index | Ek::Convert | Ek::Splat => e.args.iter().all(|a| all_constants(vars, a)),
        _ => false,
    }
}

/// The value of an integer expression of literals as mathematics has it (no wrapping), when
/// every step of it fits its own type; None for anything else.
fn exact_value(e: &Expr) -> Option<i64> {
    if e.ty.n != 1 || (e.ty.base != Base::Int && e.ty.base != Base::UInt) {
        return None;
    }
    if e.kind == Ek::Lit {
        return fits(e.ty.base, e.i).then_some(e.i);
    }
    if e.kind == Ek::Unary && e.op == "-" {
        return exact_value(&e.args[0]).map(|x| -x);
    }
    // int(5u), uint(5): the same number when it fits both.
    if (e.kind == Ek::Convert || e.kind == Ek::Ctor) && e.args.len() == 1 {
        let v = exact_value(&e.args[0])?;
        return (fits(e.args[0].ty.base, v) && fits(e.ty.base, v)).then_some(v);
    }
    if e.kind == Ek::Binary && matches!(e.op.as_str(), "+" | "-" | "*" | "<<") {
        let x = exact_value(&e.args[0])?;
        let y = exact_value(&e.args[1])?;
        if !fits(e.args[0].ty.base, x) || !fits(e.args[1].ty.base, y) {
            return None;
        }
        return match e.op.as_str() {
            "+" => Some(x + y),
            "-" => Some(x - y),
            "*" => {
                // Both under 2^32 in size: a product in 64 bits only when one is small.
                let big = |v: i64| !(-2147483647..=2147483647).contains(&v);
                if big(x) && big(y) { None } else { Some(x * y) }
            }
            _ => {
                if !(0..=31).contains(&y) || x < 0 {
                    None
                } else {
                    Some(((x as u64) << y) as i64)
                }
            }
        };
    }
    None
}

// ---- walks over a body ----

/// Every Ek::Call under `e`, in order: (line, callee).
fn calls_in_expr(e: &Expr, out: &mut Vec<(i32, FuncId)>) {
    if e.kind == Ek::Call {
        out.push((e.line, e.func.expect("a callee")));
    }
    for a in &e.args {
        calls_in_expr(a, out);
    }
}

/// The parts of a statement, in the order dilc walks them: the body, the declared
/// variables' initialisers, expr, step, then_s, else_s, init.
fn walk_stmt<'s>(vars: &'s [Var], s: &'s Stmt, on_expr: &mut dyn FnMut(&'s Expr), on_stmt: &mut dyn FnMut(&'s Stmt)) {
    for c in &s.body {
        on_stmt(c);
    }
    for &v in &s.vars {
        if let Some(i) = &vars[v].init {
            on_expr(i);
        }
    }
    for e in [&s.expr, &s.step].into_iter().flatten() {
        on_expr(e);
    }
    for c in [&s.then_s, &s.else_s, &s.init].into_iter().flatten() {
        on_stmt(c);
    }
}

fn calls_in_stmt(vars: &[Var], s: &Stmt, out: &mut Vec<(i32, FuncId)>) {
    for p in parts(vars, s) {
        match p {
            Part::E(e) => calls_in_expr(e, out),
            Part::S(c) => calls_in_stmt(vars, c, out),
        }
    }
}

/// The parts of `s` in walk order, as one list.
enum Part<'s> {
    E(&'s Expr),
    S(&'s Stmt),
}

fn parts<'s>(vars: &'s [Var], s: &'s Stmt) -> Vec<Part<'s>> {
    let out = std::cell::RefCell::new(Vec::new());
    walk_stmt(vars, s, &mut |e| out.borrow_mut().push(Part::E(e)), &mut |c| out.borrow_mut().push(Part::S(c)));
    out.into_inner()
}

/// Whether calling a function does anything but compute its value (impure() and
/// effect_of()), memoised.
struct Purity<'a> {
    sh: &'a Shader,
    memo: HashMap<FuncId, String>,
}

fn written_base(lv: &Expr) -> Option<VarId> {
    let mut b = lv;
    while b.kind == Ek::Swizzle || b.kind == Ek::Index {
        b = &b.args[0];
    }
    if b.kind == Ek::Var { b.var } else { None }
}

impl Purity<'_> {
    fn global_storage(&self, v: Option<VarId>) -> bool {
        v.is_some_and(|v| matches!(self.sh.vars[v].storage, Storage::Global | Storage::Output))
    }

    fn effect_of_expr(&mut self, e: &Expr) -> String {
        if e.kind == Ek::Assign || e.kind == Ek::IncDec || (e.kind == Ek::Builtin && e.name == "modf") {
            let v = written_base(if e.kind == Ek::Builtin { &e.args[1] } else { &e.args[0] });
            if self.global_storage(v) {
                return format!("writes `{}`", self.sh.vars[v.expect("a var")].name);
            }
        }
        if e.kind == Ek::Call {
            let f = e.func.expect("a callee");
            let why = self.impure(f);
            let fd = &self.sh.funcs[f];
            if !why.is_empty() {
                return format!("calls `{}`, which {why}", fd.name);
            }
            for (i, a) in e.args.iter().enumerate() {
                let wb = written_base(a);
                if self.sh.vars[fd.params[i]].dir != ParamDir::In && self.global_storage(wb) {
                    return format!("writes `{}` through `{}`", self.sh.vars[wb.expect("a var")].name, fd.name);
                }
            }
        }
        for a in &e.args {
            let why = self.effect_of_expr(a);
            if !why.is_empty() {
                return why;
            }
        }
        String::new()
    }

    fn effect_of_stmt(&mut self, s: &Stmt) -> String {
        if s.kind == Sk::Discard {
            return "discards".into();
        }
        for p in parts(&self.sh.vars, s) {
            let why = match p {
                Part::E(e) => self.effect_of_expr(e),
                Part::S(c) => self.effect_of_stmt(c),
            };
            if !why.is_empty() {
                return why;
            }
        }
        String::new()
    }

    fn impure(&mut self, f: FuncId) -> String {
        if let Some(w) = self.memo.get(&f) {
            return w.clone();
        }
        self.memo.insert(f, String::new()); // recursion is refused before this runs
        let fd = &self.sh.funcs[f];
        let mut why = String::new();
        if let Some(&v) = fd.params.iter().find(|&&v| self.sh.vars[v].dir != ParamDir::In) {
            let v = &self.sh.vars[v];
            let d = if v.dir == ParamDir::Out { "out" } else { "inout" };
            why = format!("has the `{d}` parameter{}", if v.name.is_empty() { String::new() } else { format!(" `{}`", v.name) });
        }
        if why.is_empty()
            && let Some(b) = &fd.body
        {
            why = self.effect_of_stmt(b);
        }
        self.memo.insert(f, why.clone());
        why
    }

    /// The refusal of a side effect behind `?:`, `&&` and `||` for calls (dilc review
    /// 2026-10-19).
    fn check_conditional_calls_expr(&mut self, e: &Expr) -> R<()> {
        let refuse = |me: &mut Self, side: &Expr, place: &str| -> R<()> {
            let mut cs = Vec::new();
            calls_in_expr(side, &mut cs);
            for (_, f) in cs {
                let mut why = me.impure(f);
                let fd = &me.sh.funcs[f];
                if why.is_empty() && fd.params.iter().any(|&p| me.sh.vars[p].dir != ParamDir::In) {
                    why = "has an `out` parameter".into();
                }
                if !why.is_empty() {
                    return fail(
                        e.line,
                        format!(
                            "{place} calls `{}`, which {why}: Direct3D evaluates both arms of `?:` and both sides of `&&` and `||`, so the call would run even when it is not chosen; write an if/else statement",
                            fd.name
                        ),
                    );
                }
            }
            Ok(())
        };
        if e.kind == Ek::Cond {
            refuse(self, &e.args[1], "an arm of `?:`")?;
            refuse(self, &e.args[2], "an arm of `?:`")?;
        }
        if e.kind == Ek::Logic {
            refuse(self, &e.args[1], &format!("the right side of `{}`", e.op))?;
        }
        for a in &e.args {
            self.check_conditional_calls_expr(a)?;
        }
        Ok(())
    }

    fn check_conditional_calls_stmt(&mut self, s: &Stmt) -> R<()> {
        for p in parts(&self.sh.vars, s) {
            match p {
                Part::E(e) => self.check_conditional_calls_expr(e)?,
                Part::S(c) => self.check_conditional_calls_stmt(c)?,
            }
        }
        Ok(())
    }
}

// ---- reachability ----

fn loops_forever(s: &Stmt) -> bool {
    s.expr.as_ref().is_none_or(|c| c.kind == Ek::Lit && c.i != 0)
}

/// A statement that `pred` matches somewhere in `s`, not looking into nested loops.
fn in_loop_body(s: &Stmt, k: Sk) -> bool {
    if s.kind == k {
        return true;
    }
    if matches!(s.kind, Sk::For | Sk::While | Sk::DoWhile) {
        return false;
    }
    s.body.iter().any(|c| in_loop_body(c, k)) || [&s.then_s, &s.else_s].into_iter().flatten().any(|c| in_loop_body(c, k))
}

/// a `break` that leaves the loop whose body is `s`
fn breaks_out(s: &Stmt) -> bool {
    in_loop_body(s, Sk::Break)
}

fn continues(s: &Stmt) -> bool {
    in_loop_body(s, Sk::Continue)
}

/// Whether control can reach the end of `s`. `discard_ends`: whether `discard` ends the path,
/// as GLSL says; fxc does not think so.
fn falls_through(s: &Stmt, discard_ends: bool) -> bool {
    let body = || s.then_s.as_deref().expect("a body");
    match s.kind {
        Sk::Return | Sk::Break | Sk::Continue => false,
        Sk::Discard => !discard_ends,
        Sk::Block => s.body.iter().all(|c| falls_through(c, discard_ends)),
        Sk::If => match &s.else_s {
            None => true,
            Some(e) => falls_through(body(), discard_ends) || falls_through(e, discard_ends),
        },
        Sk::For | Sk::While => !loops_forever(s) || breaks_out(body()),
        Sk::DoWhile => breaks_out(body()) || (!loops_forever(s) && (falls_through(body(), discard_ends) || continues(body()))),
        _ => true,
    }
}

fn hlsl_type(t: &Type) -> String {
    let s = match t.base {
        Base::Void => "void",
        Base::Bool => "bool",
        Base::Int => "int",
        Base::UInt => "uint",
        Base::Float | Base::Sampler => "float",
    };
    if t.n == 1 { s.into() } else { format!("{s}{}", t.n) }
}

/// C's atoi: the leading digits' value, 0 when there are none.
fn atoi(s: &str) -> i32 {
    let mut v: i64 = 0;
    for c in s.bytes().take_while(u8::is_ascii_digit) {
        v = (v * 10 + (c - b'0') as i64).min(i64::from(i32::MAX) + 1);
    }
    v as i32
}

impl Parser<'_> {
    fn starts_type(&self) -> bool {
        let k = self.peek(0);
        if k.kind != TokK::Ident {
            return false;
        }
        if matches!(k.text.as_str(), "const" | "lowp" | "mediump" | "highp") {
            return true;
        }
        if is_type_name(&k.text, self.opt.builtin).is_none() {
            return false;
        }
        // `float(x)` is a constructor in an expression; a declaration names something.
        self.peek(1).kind == TokK::Ident
    }

    fn cur_func(&mut self) -> &mut Func {
        let f = self.cur.expect("inside a function");
        &mut self.sh.funcs[f]
    }

    fn parse_decl_stmt(&mut self) -> R<Stmt> {
        let line = self.peek(0).line;
        let mut is_const = false;
        loop {
            if self.accept("const") {
                is_const = true;
            } else if self.is("lowp") || self.is("mediump") || self.is("highp") {
                self.p += 1;
            } else {
                break;
            }
        }
        let tn = self.expect_ident("a type")?;
        let ty = match is_type_name(&tn, self.opt.builtin) {
            Some(t) if !t.is_void() && t.base != Base::Sampler => t,
            _ => return fail(line, format!("`{tn}` is not a type a variable can have")),
        };
        let mut s = stmt_node(Sk::Decl, line);
        loop {
            let nl = self.peek(0).line;
            let name = self.expect_ident("a variable name")?;
            if self.is("[") {
                return fail(nl, "arrays are outside the ShaderEffect subset");
            }
            let mut init = None;
            if self.accept("=") {
                let e = self.parse_assign()?;
                let e = coerce(e, &ty, nl, "an initialiser")?;
                if is_const {
                    self.require_constant(&e, &name, nl)?;
                }
                init = Some(Box::new(e));
            } else if is_const {
                return fail(nl, "a `const` needs an initialiser");
            }
            let v = self.new_var(&name, ty, Storage::Local, nl);
            self.sh.vars[v].is_const = is_const;
            self.sh.vars[v].init = init;
            self.declare(v)?;
            self.cur_func().locals.push(v);
            s.vars.push(v);
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(s)
    }

    /// GLSL's rule for `const`: the initialiser is a constant expression (dilc review
    /// 2026-10-19).
    fn require_constant(&self, init: &Expr, name: &str, line: i32) -> R<()> {
        if !constant(&self.sh.vars, init) {
            return fail(
                line,
                format!("`{name}` is `const`, so its initialiser must be a constant expression (numbers, other consts, operators and built-ins over them); drop `const` to compute it"),
            );
        }
        Ok(())
    }

    /// fxc folds integer constants in floating point and converts the result with a
    /// saturating cast, where GLSL wraps to the low 32 bits. One operand is therefore handed
    /// through dil_keep_i1() or one of its kin, a function that returns it (review
    /// 2026-11-12e). `made` is the operation, [first, last] the tokens of the operand.
    pub fn keep_from_folding(&mut self, made: &Expr, first: usize, last: usize) {
        if made.ty.base != Base::Int && made.ty.base != Base::UInt {
            return;
        }
        if !all_constants(&self.sh.vars, made) {
            return;
        }
        // Not what plainly fits (`-3`, `4 * 2`, `1 << 4`): nothing to go wrong there.
        if exact_value(made).is_some_and(|v| fits(made.ty.base, v)) {
            return;
        }
        // One function per type: a literal would fit an overload for int and one for uint alike.
        let ot = made.args[0].ty;
        let name = format!("{}{}", if ot.base == Base::Int { "dil_keep_i" } else { "dil_keep_u" }, ot.n);
        self.wraps.push(TokenWrap { begin: self.t[first].pos, end: self.t[last].end, open: format!("{name}("), close: ")".into() });
    }

    fn parse_cond_expr(&mut self, line: i32) -> R<Box<Expr>> {
        let c = self.parse_expr()?;
        if c.ty != BOOL {
            return fail(line, format!("a condition must be a bool, not a {}", c.ty.name()));
        }
        Ok(Box::new(c))
    }

    /// One loop level around `body`: `rec` is the do-while's record, None for for/while.
    fn in_loop(&mut self, rec: Option<usize>, body: impl FnOnce(&mut Self) -> R<Stmt>) -> R<Box<Stmt>> {
        self.loop_depth += 1;
        self.loops.push(rec);
        let s = body(self)?;
        self.loops.pop();
        self.loop_depth -= 1;
        Ok(Box::new(s))
    }

    fn parse_stmt(&mut self) -> R<Stmt> {
        let line = self.peek(0).line;
        self.enter(line)?;
        let r = self.parse_stmt_in(line);
        self.leave();
        r
    }

    fn parse_stmt_in(&mut self, line: i32) -> R<Stmt> {
        if self.is("{") {
            return self.parse_block(false);
        }
        if self.accept(";") {
            return Ok(stmt_node(Sk::Empty, line));
        }
        if self.peek(0).kind == TokK::Ident {
            let w = self.peek(0).text.clone();
            match w.as_str() {
                "if" => {
                    self.p += 1;
                    self.expect("(")?;
                    let mut s = stmt_node(Sk::If, line);
                    s.expr = Some(self.parse_cond_expr(line)?);
                    self.expect(")")?;
                    s.then_s = Some(Box::new(self.scoped_stmt()?));
                    if self.peek(0).kind == TokK::Ident && self.peek(0).text == "else" {
                        self.p += 1;
                        s.else_s = Some(Box::new(self.scoped_stmt()?));
                    }
                    return Ok(s);
                }
                "for" => {
                    self.p += 1;
                    self.expect("(")?;
                    self.scopes.push(HashMap::new());
                    let mut s = stmt_node(Sk::For, line);
                    if !self.accept(";") {
                        if self.starts_type() {
                            s.init = Some(Box::new(self.parse_decl_stmt()?));
                        } else {
                            let mut i = stmt_node(Sk::Expr, line);
                            i.expr = Some(Box::new(self.parse_expr()?));
                            self.expect(";")?;
                            s.init = Some(Box::new(i));
                        }
                    }
                    if !self.is(";") {
                        s.expr = Some(self.parse_cond_expr(line)?);
                    }
                    self.expect(";")?;
                    if !self.is(")") {
                        s.step = Some(Box::new(self.parse_expr()?));
                    }
                    self.expect(")")?;
                    s.then_s = Some(self.in_loop(None, |me| me.loop_body())?);
                    self.scopes.pop();
                    return Ok(s);
                }
                "while" => {
                    self.p += 1;
                    self.expect("(")?;
                    let mut s = stmt_node(Sk::While, line);
                    self.scopes.push(HashMap::new());
                    s.expr = Some(self.parse_cond_expr(line)?);
                    self.expect(")")?;
                    s.then_s = Some(self.in_loop(None, |me| me.loop_body())?);
                    self.scopes.pop();
                    return Ok(s);
                }
                "do" => {
                    let do_pos = self.peek(0).pos;
                    self.p += 1;
                    let mut s = stmt_node(Sk::DoWhile, line);
                    self.do_records.push(DoLoop::default());
                    let me_at = self.do_records.len() - 1;
                    s.then_s = Some(self.in_loop(Some(me_at), |me| me.scoped_stmt())?);
                    if !(self.peek(0).kind == TokK::Ident && self.peek(0).text == "while") {
                        return fail(self.peek(0).line, "expected `while` after the body of `do`");
                    }
                    // fxc runs the first pass of a do-while outside the loop it makes of the
                    // rest, and a `break` in that first pass only skips to the end of the body
                    // (review 2026-11-12e).
                    let mut r = DoLoopRange { do_pos, while_pos: self.peek(0).pos, ..DoLoopRange::default() };
                    self.p += 1;
                    r.cond_begin = self.peek(0).pos;
                    self.expect("(")?;
                    s.expr = Some(self.parse_cond_expr(line)?);
                    r.cond_end = self.peek(0).end;
                    self.expect(")")?;
                    r.semi_pos = self.peek(0).pos;
                    self.expect(";")?;
                    if self.do_records[me_at].leaves {
                        self.do_loops.push(r);
                    }
                    return Ok(s);
                }
                "return" => {
                    self.p += 1;
                    let mut s = stmt_node(Sk::Return, line);
                    let (fname, ret) = {
                        let f = self.cur_func();
                        (f.name.clone(), f.ret)
                    };
                    if !self.is(";") {
                        if ret.is_void() {
                            return fail(line, format!("`{fname}` returns void, so `return` takes no value"));
                        }
                        let e = self.parse_expr()?;
                        s.expr = Some(Box::new(coerce(e, &ret, line, "the return value")?));
                    } else if !ret.is_void() {
                        return fail(line, format!("`{fname}` must return a {}", ret.name()));
                    }
                    self.expect(";")?;
                    for d in self.loops.iter().flatten() {
                        self.do_records[*d].leaves = true;
                    }
                    return Ok(s);
                }
                "break" | "continue" | "discard" => {
                    // Outside a loop there is nowhere for `break` to go.
                    if self.loop_depth == 0 && w != "discard" {
                        return fail(line, format!("`{w}` is only allowed inside a loop"));
                    }
                    // `discard` exists only in a fragment stage (review pass 2).
                    if self.vertex && w == "discard" {
                        return fail(line, "`discard` is a fragment stage's: a vertex stage has no fragment to discard");
                    }
                    if w == "break"
                        && let Some(Some(d)) = self.loops.last()
                    {
                        self.do_records[*d].leaves = true;
                    }
                    self.p += 1;
                    self.expect(";")?;
                    let k = match w.as_str() {
                        "break" => Sk::Break,
                        "continue" => Sk::Continue,
                        _ => Sk::Discard,
                    };
                    return Ok(stmt_node(k, line));
                }
                "switch" | "case" | "default" | "struct" => {
                    return fail(line, format!("`{w}` is outside the ShaderEffect subset"));
                }
                "precision" => {
                    while !self.eof() && !self.is(";") {
                        self.p += 1;
                    }
                    self.expect(";")?;
                    return Ok(stmt_node(Sk::Empty, line));
                }
                _ => {}
            }
        }
        if self.starts_type() {
            return self.parse_decl_stmt();
        }
        let mut s = stmt_node(Sk::Expr, line);
        s.expr = Some(Box::new(self.parse_expr()?));
        self.expect(";")?;
        Ok(s)
    }

    fn scoped_stmt(&mut self) -> R<Stmt> {
        self.scopes.push(HashMap::new());
        let s = self.parse_stmt()?;
        self.scopes.pop();
        Ok(s)
    }

    /// The body of a `for` or `while`: the loop's own declarations and a compound body are
    /// ONE scope (dilc review 2026-10-19).
    fn loop_body(&mut self) -> R<Stmt> {
        if self.is("{") {
            return self.parse_block(true);
        }
        self.parse_stmt()
    }

    /// `same_scope`: the block's declarations go into the scope already open.
    fn parse_block(&mut self, same_scope: bool) -> R<Stmt> {
        let line = self.peek(0).line;
        self.expect("{")?;
        if !same_scope {
            self.scopes.push(HashMap::new());
        }
        let mut s = stmt_node(Sk::Block, line);
        while !self.is("}") {
            if self.eof() {
                return fail(self.peek(0).line, format!("the `{{` at line {line} is never closed"));
            }
            s.body.push(self.parse_stmt()?);
        }
        self.block_end = self.t[self.p].pos;
        self.p += 1;
        if !same_scope {
            self.scopes.pop();
        }
        Ok(s)
    }

    // ---- declarations ----

    fn expect_type(&mut self, what: &str) -> R<Type> {
        let line = self.peek(0).line;
        let tn = self.expect_ident(what)?;
        match is_type_name(&tn, self.opt.builtin) {
            Some(t) => Ok(t),
            None => fail(line, format!("`{tn}` is not a type of the ShaderEffect subset")),
        }
    }

    fn parse_function(&mut self, ret: Type, name: &str, line: i32, name_pos: usize) -> R<()> {
        // The dil_ namespace is dilc's (see declare()).
        if !self.opt.builtin && name.starts_with("dil_") {
            return fail(line, format!("`{name}` starts with `dil_`, which dilc reserves for the helpers it writes around the shader; pick another name"));
        }
        self.check_name(name, line)?;
        // One namespace at global scope (dilc review 2026-10-19).
        if self.scopes.first().is_some_and(|s| s.contains_key(name)) {
            return fail(line, format!("`{name}` is predeclared as a variable; a function cannot take its name"));
        }
        if self.scopes.get(1).is_some_and(|s| s.contains_key(name)) {
            return fail(line, format!("`{name}` is already a global variable; a function cannot take its name"));
        }
        self.expect("(")?;
        let mut params: Vec<VarId> = Vec::new();
        if self.is("void") && self.is_at(")", 1) {
            self.p += 1;
        } else if !self.is(")") {
            loop {
                let mut dir = ParamDir::In;
                let mut is_const = false;
                loop {
                    if self.accept("in") {
                        dir = ParamDir::In;
                    } else if self.accept("out") {
                        dir = ParamDir::Out;
                    } else if self.accept("inout") {
                        dir = ParamDir::InOut;
                    } else if self.accept("const") {
                        is_const = true;
                    } else if self.is("lowp") || self.is("mediump") || self.is("highp") {
                        self.p += 1;
                    } else {
                        break;
                    }
                }
                let pl = self.peek(0).line;
                let (type_pos, type_end) = (self.peek(0).pos, self.peek(0).end);
                let pt = self.expect_type("a parameter type")?;
                if pt.is_void() || pt.base == Base::Sampler {
                    return fail(pl, format!("a parameter cannot be a {}", pt.name()));
                }
                let pn = if self.peek(0).kind == TokK::Ident {
                    self.p += 1;
                    self.t[self.p - 1].text.clone()
                } else {
                    String::new()
                };
                // fxc refuses an unnamed parameter: the HLSL rewrite names it (dilc review
                // 2026-10-19).
                if pn.is_empty() {
                    self.wraps.push(TokenWrap { begin: type_pos, end: type_end, open: String::new(), close: format!(" dil_p{}", params.len()) });
                }
                if self.is("[") {
                    return fail(pl, "arrays are outside the ShaderEffect subset");
                }
                let v = self.new_var(&pn, pt, Storage::Param, pl);
                self.sh.vars[v].dir = dir;
                self.sh.vars[v].is_const = is_const && dir == ParamDir::In;
                params.push(v);
                if !self.accept(",") {
                    break;
                }
            }
        }
        self.expect(")")?;

        // A prototype, or a definition of one.
        let vars = &self.sh.vars;
        let found = self.sh.funcs.iter().position(|e| {
            e.name == name && e.params.len() == params.len() && e.params.iter().zip(&params).all(|(&a, &b)| vars[a].ty == vars[b].ty && vars[a].dir == vars[b].dir)
        });
        if let Some(f) = found {
            if self.sh.funcs[f].ret != ret {
                return fail(line, format!("`{name}` was declared with a different return type"));
            }
            if self.sh.funcs[f].defined && !self.is(";") {
                return fail(line, format!("`{name}` is defined twice"));
            }
        }
        let fresh = found.is_none();
        let proto = self.is(";");
        let f = match found {
            None => {
                self.sh.funcs.push(Func { name: name.into(), ret, line, params, ..Func::default() });
                self.sh.funcs.len() - 1
            }
            Some(f) => {
                // The definition's own names. Only the definition's (dilc review 2026-10-19).
                if !proto {
                    self.sh.funcs[f].params = params;
                }
                f
            }
        };
        self.facts.push(TokenFact { pos: name_pos, kind: FactKind::UserFn, func: Some(f), ..TokenFact::default() });

        if self.accept(";") {
            if fresh {
                self.callable.push(f);
            }
            return Ok(());
        }
        if !self.is("{") {
            return fail(self.peek(0).line, format!("expected `{{` or `;` after the parameters of `{name}`"));
        }
        self.cur = Some(f);
        self.scopes.push(HashMap::new());
        for v in self.sh.funcs[f].params.clone() {
            if !self.sh.vars[v].name.is_empty() {
                self.declare(v)?;
            }
        }
        // The parameters and the body are one scope (GLSL 4.2.2).
        let body = self.parse_block(true)?;
        let fd = &mut self.sh.funcs[f];
        fd.body = Some(Box::new(body));
        fd.defined = true;
        fd.body_end = self.block_end;
        self.scopes.pop();
        self.cur = None;
        if fresh {
            self.callable.push(f);
        }
        if name == "main" {
            if !ret.is_void() || !self.sh.funcs[f].params.is_empty() {
                return fail(line, "main must be `void main()`");
            }
            self.sh.main = Some(f);
        }
        Ok(())
    }

    fn parse_global(&mut self) -> R<()> {
        let line = self.peek(0).line;
        let (mut is_const, mut uniform, mut is_in, mut is_out) = (false, false, false, false);
        let (mut location, mut binding) = (-1, -1);
        loop {
            if self.accept("const") {
                is_const = true;
            } else if self.is("uniform") {
                self.p += 1;
                uniform = true;
            } else if self.is("in") && self.opt.builtin {
                self.p += 1;
                is_in = true;
            } else if self.is("out") && self.opt.builtin {
                self.p += 1;
                is_out = true;
            } else if self.is("layout") {
                self.p += 1;
                self.expect("(")?;
                loop {
                    let key = self.expect_ident("a layout qualifier")?;
                    let mut val = -1;
                    if self.accept("=") {
                        if self.peek(0).kind != TokK::Number {
                            return fail(self.peek(0).line, format!("expected a number after `{key} =`"));
                        }
                        val = atoi(&self.t[self.p].text);
                        self.p += 1;
                    }
                    match key.as_str() {
                        "location" => location = val,
                        "binding" => binding = val,
                        "set" => {}
                        _ => return fail(line, format!("the layout qualifier `{key}` is not supported")),
                    }
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(")")?;
            } else if self.is("lowp") || self.is("mediump") || self.is("highp") {
                self.p += 1;
            } else if self.is("in") || self.is("out") {
                let what = if self.vertex {
                    "the vertex stage reads dil_Vertex and dil_MultiTexCoord0 and writes dil_TexCoord0 and gl_Position"
                } else {
                    "the shader reads dil_TexCoord0 and writes fColor"
                };
                return fail(line, format!("`{}` declarations are outside the ShaderEffect subset: {what}", self.peek(0).text));
            } else {
                break;
            }
        }
        if self.is("struct") {
            return fail(line, "`struct` is outside the ShaderEffect subset");
        }
        let ty = self.expect_type("a type")?;
        let nl = self.peek(0).line;
        let name_pos = self.peek(0).pos;
        let name = self.expect_ident("a name")?;
        if self.is("(") {
            if is_const || uniform || is_in || is_out {
                return fail(line, "a function cannot be declared `const`, `uniform`, `in` or `out`");
            }
            return self.parse_function(ty, &name, nl, name_pos);
        }
        let mut nm = name;
        loop {
            if self.is("[") {
                return fail(nl, "arrays are outside the ShaderEffect subset");
            }
            if ty.is_void() {
                return fail(nl, "a variable cannot be void");
            }
            let v;
            if ty.base == Base::Sampler {
                if !uniform {
                    return fail(nl, "a sampler must be a `uniform`");
                }
                v = self.new_var(&nm, ty, Storage::Sampler, nl);
                let b = if binding >= 0 { binding } else { self.next_sampler };
                self.sh.vars[v].binding = b;
                self.next_sampler = b + 1;
            } else if uniform {
                v = self.new_var(&nm, ty, Storage::Uniform, nl);
                self.sh.vars[v].member = self.next_uniform;
                self.next_uniform += 1;
                self.sh.vars[v].is_const = true;
            } else if is_in {
                v = self.new_var(&nm, ty, Storage::Input, nl);
                let l = if location >= 0 { location } else { self.next_in };
                self.sh.vars[v].location = l;
                self.next_in = l + 1;
                self.sh.vars[v].is_const = true;
            } else if is_out {
                v = self.new_var(&nm, ty, Storage::Output, nl);
                let l = if location >= 0 { location } else { self.next_out };
                self.sh.vars[v].location = l;
                self.next_out = l + 1;
            } else {
                v = self.new_var(&nm, ty, Storage::Global, nl);
                self.sh.vars[v].is_const = is_const;
            }
            if self.accept("=") {
                if uniform || is_in || is_out {
                    return fail(nl, "a `uniform`, `in` or `out` cannot have an initialiser");
                }
                self.cur = None;
                let e = self.parse_assign()?;
                let e = coerce(e, &ty, nl, "an initialiser")?;
                if is_const {
                    self.require_constant(&e, &nm, nl)?;
                }
                self.sh.vars[v].init = Some(Box::new(e));
            } else if is_const {
                return fail(nl, "a `const` needs an initialiser");
            }
            self.declare(v)?;
            self.sh.globals.push(v);
            if !self.accept(",") {
                break;
            }
            nm = self.expect_ident("a name")?;
        }
        self.expect(";")?;
        Ok(())
    }

    /// A predeclared variable, straight into the outermost scope.
    fn predeclared(&mut self, name: &str, ty: Type, st: Storage, line: i32, set: impl FnOnce(&mut Var)) {
        let v = self.new_var(name, ty, st, line);
        set(&mut self.sh.vars[v]);
        self.scopes.last_mut().expect("a scope").insert(name.into(), v);
        self.sh.globals.push(v);
    }

    fn predeclare(&mut self) -> R<()> {
        self.scopes.push(HashMap::new()); // the predeclared names
        let v4 = Type::new(Base::Float, 4);
        let v2 = Type::new(Base::Float, 2);
        let f1 = Type::new(Base::Float, 1);
        let ro = |v: &mut Var| v.is_const = true;
        let effect_u = |me: &mut Self| {
            for i in 0..8 {
                me.predeclared(&format!("u{i}"), f1, Storage::EffectU, 0, |v| {
                    v.index = i;
                    v.is_const = true;
                });
            }
        };
        if self.opt.builtin {
            if self.vertex {
                self.predeclared("gl_Position", v4, Storage::Output, 0, |v| v.position = true);
            }
        } else if self.vertex {
            // A ShaderEffect's vertex stage.
            self.predeclared("dil_Vertex", v4, Storage::Input, 0, |v| {
                v.location = 0;
                v.is_const = true;
            });
            self.predeclared("dil_MultiTexCoord0", v2, Storage::Input, 0, |v| {
                v.location = 1;
                v.is_const = true;
            });
            self.predeclared("gl_Position", v4, Storage::Output, 0, |v| v.position = true);
            self.predeclared("dil_TexCoord0", v2, Storage::Output, 0, |v| v.location = 0);
            self.predeclared("dil_Matrix", Type { base: Base::Float, n: 4, mat4: true }, Storage::Uniform, 0, ro);
            self.predeclared("dil_Opacity", f1, Storage::EffectOpacity, 0, ro);
            effect_u(self);
            if let Some(iface) = self.opt.iface {
                for eu in &iface.uniforms {
                    self.own_name(&eu.name, eu.line)?;
                    self.predeclared(&eu.name, Type::new(Base::Float, eu.n), Storage::EffectU, eu.line, |v| {
                        v.index = eu.offset;
                        v.is_const = true;
                    });
                }
            }
        } else {
            self.predeclared("dil_TexCoord0", v2, Storage::Input, 0, |v| {
                v.location = 0;
                v.is_const = true;
            });
            self.predeclared("fColor", v4, Storage::Output, 0, |v| v.location = 0);
            self.predeclared("source", Type::new(Base::Sampler, 1), Storage::Sampler, 0, |v| v.binding = 0);
            self.predeclared("dil_Opacity", f1, Storage::EffectOpacity, 0, ro);
            effect_u(self);
            // Its own, laid out by effect_interface().
            if let Some(iface) = self.opt.iface {
                for eu in &iface.uniforms {
                    self.own_name(&eu.name, eu.line)?;
                    self.predeclared(&eu.name, Type::new(Base::Float, eu.n), Storage::EffectU, eu.line, |v| {
                        v.index = eu.offset;
                        v.is_const = true;
                    });
                }
                for es in &iface.samplers {
                    self.own_name(&es.name, es.line)?;
                    self.predeclared(&es.name, Type::new(Base::Sampler, 1), Storage::Sampler, es.line, |v| v.binding = 2 + es.slot);
                }
            }
        }
        self.scopes.push(HashMap::new()); // the shader's own globals
        Ok(())
    }

    /// A ShaderEffect's own uniform or sampler name: the checks declare() makes, which
    /// predeclare() bypassed (dilc review 2026-10-19).
    fn own_name(&self, name: &str, line: i32) -> R<()> {
        self.check_name(name, line)?;
        if name == "main" {
            return fail(line, "`main` is the shader's entry point; a uniform cannot take its name");
        }
        if self.scopes.last().is_some_and(|s| s.contains_key(name)) {
            return fail(
                line,
                format!("`{name}` is part of the ShaderEffect's interface (dil_TexCoord0, fColor, source, dil_Opacity, u0..u7) and cannot be redeclared; pick another name"),
            );
        }
        Ok(())
    }

    // ---- whole-shader checks (dilc review 2026-10-19) ----

    /// A call that is never resolved by a body.
    fn check_defined(&self) -> R<()> {
        let sh = &self.sh;
        let check = |cs: Vec<(i32, FuncId)>| -> R<()> {
            for (line, f) in cs {
                if !sh.funcs[f].defined {
                    return fail(line, format!("`{}` is called but never defined: a prototype needs a body somewhere in the shader", sh.funcs[f].name));
                }
            }
            Ok(())
        };
        for f in &sh.funcs {
            if let Some(b) = &f.body {
                let mut cs = Vec::new();
                calls_in_stmt(&sh.vars, b, &mut cs);
                check(cs)?;
            }
        }
        for &v in &sh.globals {
            if let Some(i) = &sh.vars[v].init {
                let mut cs = Vec::new();
                calls_in_expr(i, &mut cs);
                check(cs)?;
            }
        }
        Ok(())
    }

    /// GLSL forbids recursion, direct or not.
    fn check_recursion(&self) -> R<()> {
        let sh = &self.sh;
        let calls: Vec<Vec<(i32, FuncId)>> = sh
            .funcs
            .iter()
            .map(|f| {
                let mut cs = Vec::new();
                if let Some(b) = &f.body {
                    calls_in_stmt(&sh.vars, b, &mut cs);
                }
                cs
            })
            .collect();
        // 0 unseen, 1 on the path, 2 done
        fn visit(sh: &Shader, calls: &[Vec<(i32, FuncId)>], state: &mut [u8], path: &mut Vec<FuncId>, f: FuncId) -> R<()> {
            state[f] = 1;
            path.push(f);
            for &(line, g) in &calls[f] {
                if state[g] == 1 {
                    let at = path.iter().position(|&q| q == g).expect("on the path");
                    let mut chain: String = path[at..].iter().map(|&q| format!("`{}` -> ", sh.funcs[q].name)).collect();
                    chain += &format!("`{}`", sh.funcs[g].name);
                    return fail(line, format!("recursion ({chain}): GLSL forbids a function that calls itself, directly or through others"));
                }
                if state[g] == 0 {
                    visit(sh, calls, state, path, g)?;
                }
            }
            path.pop();
            state[f] = 2;
            Ok(())
        }
        let mut state = vec![0u8; sh.funcs.len()];
        let mut path = Vec::new();
        for f in 0..sh.funcs.len() {
            if state[f] == 0 {
                visit(sh, &calls, &mut state, &mut path, f)?;
            }
        }
        Ok(())
    }

    /// A function that returns a value on some paths only: one message for every backend
    /// (dilc review 2026-10-19). One whose end only a `discard` guards gets a `return` on
    /// Direct3D.
    fn check_returns(&mut self) -> R<()> {
        for f in &self.sh.funcs {
            let Some(b) = &f.body else { continue };
            if f.ret.is_void() {
                continue;
            }
            if falls_through(b, true) {
                return fail(f.line, format!("`{}` can reach its end without returning a {} (Direct3D refuses that); end every path with a return", f.name, f.ret.name()));
            }
            if falls_through(b, false) && f.body_end != 0 {
                self.wraps.push(TokenWrap { begin: f.body_end, end: f.body_end + 1, open: format!("return ({})0; ", hlsl_type(&f.ret)), close: String::new() });
            }
        }
        Ok(())
    }

    fn check_unit(&mut self) -> R<()> {
        self.check_defined()?;
        self.check_recursion()?;
        let mut pur = Purity { sh: &self.sh, memo: HashMap::new() };
        for f in &self.sh.funcs {
            if let Some(b) = &f.body {
                pur.check_conditional_calls_stmt(b)?;
            }
        }
        for &v in &self.sh.globals {
            if let Some(i) = &self.sh.vars[v].init {
                pur.check_conditional_calls_expr(i)?;
            }
        }
        self.check_returns()
    }

    pub fn parse_unit(&mut self) -> R<()> {
        self.predeclare()?;
        while !self.eof() {
            if self.accept("precision") {
                while !self.eof() && !self.is(";") {
                    self.p += 1;
                }
                self.expect(";")?;
                continue;
            }
            self.parse_global()?;
        }
        if self.sh.main.is_none() {
            return fail(1, "the shader has no `void main()`");
        }
        self.check_unit()
    }
}

/// Parses and checks `glsl` (dilc's parse()). On a failure `ok` is false and `error` holds
/// "line N: ...".
pub fn parse(glsl: &str, opt_in: &Options, vertex: bool) -> ParseResult {
    let mut r = ParseResult::default();
    let mut opt = *opt_in;
    opt.vertex = opt.vertex || (vertex && !opt.builtin);
    let raw = tokenize(&source_bytes(glsl));
    if let Err(e) = check_subset(&raw, &opt) {
        r.error = e;
        return r;
    }
    let mut ps = Parser::new(opt, vertex);
    ps.sh.builtin = opt.builtin;
    ps.sh.vertex = vertex;
    match ps.lex(&raw).and_then(|_| ps.parse_unit()) {
        Ok(()) => {
            r.ok = true;
            r.vec_compares = ps.vec_cmps;
            r.facts = ps.facts;
            r.wraps = ps.wraps;
            r.do_loops = ps.do_loops;
            r.shader = ps.sh;
        }
        Err(e) => {
            r.error = e;
            // dilc's tree is r.shader, filled as far as the parse went.
            r.shader = ps.sh;
        }
    }
    r
}
