//! The GLSL subset's expressions below assignment (dil_glsl_subset.cpp 816..1272):
//! parse_cond(), prec(), parse_binary(), make_binary(), parse_unary(), incdec(),
//! parse_postfix(), make_swizzle(), parse_number(), parse_primary(), parse_args().

use super::ast::*;
use super::parser::{Parser, R, TokK, Tok, chain_check, common_base, convert_base, fail, has_side_effect, is_type_name, node, splat, unsigned_division};

fn prec(s: &str) -> i32 {
    match s {
        "||" => 1,
        "&&" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "==" | "!=" => 7,
        "<" | ">" | "<=" | ">=" => 8,
        "<<" | ">>" => 9,
        "+" | "-" => 10,
        "*" | "/" | "%" => 11,
        _ => -1,
    }
}

const BOOL: Type = Type::new(Base::Bool, 1);

fn bin(op: &str, ty: Type, a: Expr, b: Expr, line: i32) -> Expr {
    let mut e = node(Ek::Binary, ty, line);
    e.op = op.into();
    e.args.push(a);
    e.args.push(b);
    e
}

/// strtoull's value of a GLSL integer's digits in `radix`, saturated past u64 (then "too
/// large"), or None when they are not all digits.
fn digits_value(s: &str, radix: u32) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let mut v: u64 = 0;
    for c in s.chars() {
        let d = c.to_digit(radix)? as u64;
        v = v.saturating_mul(radix as u64).saturating_add(d);
    }
    Some(v)
}

impl Parser<'_> {
    pub fn parse_cond(&mut self) -> R<Expr> {
        let c = self.parse_binary(0)?;
        if !self.is("?") {
            return Ok(c);
        }
        let line = self.peek(0).line;
        self.p += 1;
        let mut a = self.parse_expr()?;
        self.expect(":")?;
        let mut b = self.parse_assign()?;
        if has_side_effect(&a) || has_side_effect(&b) {
            return fail(
                line,
                "an arm of `?:` assigns or increments: Direct3D evaluates both arms of `?:` (and both sides of `&&` and `||`), so the side effect would run even when the other arm is chosen; write an if/else statement",
            );
        }
        if c.ty != BOOL {
            return fail(line, format!("the condition of `?:` must be a bool, not a {}", c.ty.name()));
        }
        if a.ty != b.ty {
            // int/float mixes widen to the wider.
            if a.ty.n == b.ty.n && !a.ty.mat4 && a.ty.is_numeric() && b.ty.is_numeric() {
                let cb = common_base(a.ty.base, b.ty.base, line, "bad `?:`")?;
                a = convert_base(a, cb);
                b = convert_base(b, cb);
            } else {
                return fail(line, format!("the two sides of `?:` are a {} and a {}", a.ty.name(), b.ty.name()));
            }
        }
        let mut e = node(Ek::Cond, a.ty, line);
        e.args.push(c);
        e.args.push(a);
        e.args.push(b);
        Ok(e)
    }

    pub fn parse_binary(&mut self, min_prec: i32) -> R<Expr> {
        let from = self.p; // the first token of lhs
        let mut lhs = self.parse_unary()?;
        let mut chain = 0;
        loop {
            if self.peek(0).kind != TokK::Punct {
                break;
            }
            chain_check(chain, self.peek(0).line)?;
            let op = self.peek(0).text.clone();
            let pr = prec(&op);
            if pr < 0 || pr < min_prec {
                break;
            }
            let line = self.peek(0).line;
            let op_at = self.p;
            self.p += 1;
            let rhs = self.parse_binary(pr + 1)?;
            let last = self.p - 1; // the last token of rhs
            lhs = self.make_binary(&op, lhs, rhs, line)?;
            if lhs.kind == Ek::Binary && matches!(op.as_str(), "+" | "-" | "*" | "<<") && op_at > from {
                self.keep_from_folding(&lhs, from, op_at - 1);
            }
            if lhs.kind == Ek::Binary && (op == "/" || op == "%") && lhs.ty.base == Base::UInt {
                self.wraps.push(TokenWrap { begin: self.t[from].pos, end: self.t[last].end, open: unsigned_division(&op).into(), close: ")".into() });
                self.facts.push(TokenFact { pos: self.t[op_at].pos, kind: FactKind::UDivComma, ..TokenFact::default() });
            }
            // A whole-vector == / != folds to ONE bool in GLSL; the HLSL writer wraps these
            // source ranges in all() / any() (review pass 2).
            if lhs.kind == Ek::Binary && (lhs.op == "==" || lhs.op == "!=") && lhs.args[0].ty.is_vector() {
                self.vec_cmps.push(VecCompare { begin: self.t[from].pos, end: self.t[last].end, eq: lhs.op == "==" });
            }
            chain += 1;
        }
        Ok(lhs)
    }

    pub fn make_binary(&self, op: &str, a: Expr, b: Expr, line: i32) -> R<Expr> {
        let bad = format!("cannot apply `{op}` to a {} and a {}", a.ty.name(), b.ty.name());
        if op == "&&" || op == "||" {
            if a.ty != BOOL || b.ty != BOOL {
                return fail(line, bad);
            }
            if has_side_effect(&b) {
                return fail(
                    line,
                    format!(
                        "the right side of `{op}` assigns or increments: Direct3D evaluates both sides of `&&`, `||` and `?:`, so the side effect would run even when the left side already decides; write it as its own statement"
                    ),
                );
            }
            let mut e = node(Ek::Logic, BOOL, line);
            e.op = op.into();
            e.args.push(a);
            e.args.push(b);
            return Ok(e);
        }
        if a.ty.mat4 || b.ty.mat4 {
            if op == "*" && a.ty.mat4 && b.ty == Type::new(Base::Float, 4) {
                let ty = b.ty;
                return Ok(bin("*", ty, a, b, line));
            }
            return fail(line, format!("{bad}; only mat4 * vec4 is supported"));
        }
        if a.ty.base == Base::Sampler || b.ty.base == Base::Sampler || a.ty.is_void() || b.ty.is_void() {
            return fail(line, bad);
        }
        if op == "<<" || op == ">>" {
            let int = |x: Base| x == Base::Int || x == Base::UInt;
            if !int(a.ty.base) || !int(b.ty.base) || (b.ty.n != 1 && b.ty.n != a.ty.n) {
                return fail(line, bad);
            }
            let at = a.ty;
            return Ok(bin(op, at, a, splat(b, at.n), line));
        }

        // Common type: the wider base, the larger size (a scalar spreads).
        let eq = op == "==" || op == "!=";
        if a.ty.base == Base::Bool || b.ty.base == Base::Bool {
            if !eq || a.ty != b.ty {
                return fail(line, bad);
            }
        } else if a.ty.n != b.ty.n && a.ty.n != 1 && b.ty.n != 1 {
            return fail(line, bad);
        }
        let cb = if a.ty.base == Base::Bool { Base::Bool } else { common_base(a.ty.base, b.ty.base, line, &bad)? };
        let n = a.ty.n.max(b.ty.n);
        let a = splat(convert_base(a, cb), n);
        let b = splat(convert_base(b, cb), n);
        let ct = a.ty;
        if matches!(op, "<" | ">" | "<=" | ">=") {
            if !ct.is_scalar() || ct.base == Base::Bool {
                return fail(line, format!("{bad}; comparisons take one number each"));
            }
            return Ok(bin(op, BOOL, a, b, line));
        }
        if eq {
            return Ok(bin(op, BOOL, a, b, line));
        }
        if matches!(op, "%" | "&" | "|" | "^") {
            if ct.base != Base::Int && ct.base != Base::UInt {
                return fail(line, format!("{bad}; `{op}` is for integers"));
            }
        } else if ct.base == Base::Bool {
            return fail(line, bad);
        }
        Ok(bin(op, ct, a, b, line))
    }

    pub fn parse_unary(&mut self) -> R<Expr> {
        self.enter(self.peek(0).line)?;
        let r = self.parse_unary_in();
        self.leave();
        r
    }

    fn parse_unary_in(&mut self) -> R<Expr> {
        let k = self.peek(0).clone();
        if k.kind == TokK::Punct {
            let line = k.line;
            if k.text == "++" || k.text == "--" {
                self.p += 1;
                let x = self.parse_unary()?;
                return self.incdec(&k.text, x, true, line);
            }
            if matches!(k.text.as_str(), "-" | "+" | "!" | "~") {
                let op = k.text.clone();
                self.p += 1;
                let first = self.p; // the operand's first token
                let x = self.parse_unary()?;
                if x.ty.mat4 || x.ty.base == Base::Sampler || x.ty.is_void() {
                    return fail(line, format!("cannot apply `{op}` to a {}", x.ty.name()));
                }
                if op == "!" && x.ty != BOOL {
                    return fail(line, format!("`!` needs a bool, not a {}", x.ty.name()));
                }
                if op == "~" && x.ty.base != Base::Int && x.ty.base != Base::UInt {
                    return fail(line, format!("`~` needs an integer, not a {}", x.ty.name()));
                }
                if (op == "-" || op == "+") && !x.ty.is_numeric() {
                    return fail(line, format!("`{op}` needs a number, not a {}", x.ty.name()));
                }
                if op == "+" {
                    return Ok(x);
                }
                let mut e = node(Ek::Unary, x.ty, line);
                e.op = op.clone();
                e.args.push(x);
                if op == "-" && self.p > first {
                    self.keep_from_folding(&e, first, self.p - 1);
                }
                return Ok(e);
            }
        }
        self.parse_postfix()
    }

    pub fn incdec(&self, op: &str, x: Expr, prefix: bool, line: i32) -> R<Expr> {
        if !self.is_lvalue(&x) || !x.ty.is_numeric() {
            return fail(line, format!("`{op}` needs a number variable"));
        }
        let mut e = node(Ek::IncDec, x.ty, line);
        e.op = op.into();
        e.prefix = prefix;
        e.args.push(x);
        Ok(e)
    }

    fn parse_postfix(&mut self) -> R<Expr> {
        let mut e = self.parse_primary()?;
        let mut chain = 0;
        loop {
            let line = self.peek(0).line;
            chain_check(chain, line)?;
            if self.is(".") {
                self.p += 1;
                let m = self.expect_ident("a member name")?;
                e = self.make_swizzle(e, &m, line)?;
            } else if self.is("[") {
                self.p += 1;
                let idx = self.parse_expr()?;
                self.expect("]")?;
                if !e.ty.is_vector() {
                    return fail(line, "only vectors can be indexed; arrays and matrices are outside the ShaderEffect subset");
                }
                if idx.ty.base != Base::Int && idx.ty.base != Base::UInt {
                    return fail(line, "an index must be an integer");
                }
                if idx.ty.n != 1 {
                    return fail(line, "an index must be a single integer");
                }
                // A constant index out of range is a compile-time error in GLSL (and fxc's
                // X3504): refused here, not at app start (dilc review 2026-10-19).
                let mut lit = &idx;
                let mut neg = false;
                while lit.kind == Ek::Convert {
                    lit = &lit.args[0];
                }
                if lit.kind == Ek::Unary && lit.op == "-" {
                    neg = true;
                    lit = &lit.args[0];
                }
                if lit.kind == Ek::Lit {
                    let mut k = if lit.ty.base == Base::UInt { lit.i as u32 as i64 } else { lit.i as i32 as i64 };
                    if neg {
                        k = -k;
                    }
                    if k < 0 || k >= e.ty.n as i64 {
                        return fail(line, format!("index {k} is out of range for a {} (0 to {})", e.ty.name(), e.ty.n - 1));
                    }
                }
                let mut x = node(Ek::Index, e.ty.with_n(1), line);
                x.args.push(e);
                x.args.push(idx);
                e = x;
            } else if self.is("++") || self.is("--") {
                let op = self.peek(0).text.clone();
                self.p += 1;
                e = self.incdec(&op, e, false, line)?;
            } else {
                break;
            }
            chain += 1;
        }
        Ok(e)
    }

    pub fn make_swizzle(&self, e: Expr, m: &str, line: i32) -> R<Expr> {
        if !e.ty.is_vector() {
            return fail(line, format!("`.{m}` needs a vector, not a {}", e.ty.name()));
        }
        if m.is_empty() || m.len() > 4 {
            return fail(line, format!("`.{m}` is not a swizzle"));
        }
        let first = m.as_bytes()[0];
        let Some(set) = ["xyzw", "rgba", "stpq"].into_iter().rev().find(|s| s.as_bytes().contains(&first)) else {
            return fail(line, format!("`.{m}` is not a swizzle"));
        };
        let mut comps = Vec::new();
        for c in m.bytes() {
            match set.as_bytes().iter().position(|&x| x == c) {
                Some(q) if (q as i32) < e.ty.n => comps.push(q as i32),
                _ => return fail(line, format!("`.{m}` is not a swizzle of a {}", e.ty.name())),
            }
        }
        // A swizzle of a swizzle is one swizzle.
        if e.kind == Ek::Swizzle {
            let composed: Vec<i32> = comps.iter().map(|&c| e.comps[c as usize]).collect();
            let inner = e.args.into_iter().next().expect("a swizzle's operand");
            let mut s = node(Ek::Swizzle, inner.ty.with_n(composed.len() as i32), line);
            s.comps = composed;
            s.args.push(inner);
            return Ok(s);
        }
        let mut s = node(Ek::Swizzle, e.ty.with_n(comps.len() as i32), line);
        s.comps = comps;
        s.args.push(e);
        Ok(s)
    }

    fn parse_number(&mut self, k: &Tok) -> R<Expr> {
        let mut s = k.text.as_str();
        let line = k.line;
        let b = s.as_bytes();
        let hex = b.len() > 1 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X');
        let is_float = !hex && (s.contains('.') || s.contains('e') || s.contains('E'));
        let not_number = || fail(line, format!("`{}` is not a number", k.text));
        if is_float {
            if s.ends_with('f') || s.ends_with('F') {
                s = &s[..s.len() - 1];
            }
            let Ok(v) = s.parse::<f64>() else { return not_number() };
            let mut e = node(Ek::Lit, Type::new(Base::Float, 1), line);
            e.f = v;
            return Ok(e);
        }
        let mut uns = false;
        if s.ends_with('u') || s.ends_with('U') {
            uns = true;
            s = &s[..s.len() - 1];
        }
        let v = if hex {
            digits_value(&s[2..], 16)
        } else if s.len() > 1 && s.starts_with('0') {
            digits_value(s, 8)
        } else {
            digits_value(s, 10)
        };
        let Some(v) = v else { return not_number() };
        if v > 0xFFFF_FFFF {
            return fail(line, format!("`{}` is too large for 32 bits", k.text));
        }
        let mut e = node(Ek::Lit, Type::new(if uns { Base::UInt } else { Base::Int }, 1), line);
        e.i = v as i64;
        // `0xFFFFFFFF` is an int in GLSL: the bit pattern, -1. fxc reads it as a uint, so the
        // HLSL rewrite writes the value out.
        if !uns && v > 0x7FFF_FFFF {
            self.facts.push(TokenFact { pos: k.pos, kind: FactKind::IntLit, value: v as u32 as i32 as i64, ..TokenFact::default() });
        }
        Ok(e)
    }

    fn parse_primary(&mut self) -> R<Expr> {
        let k = self.peek(0).clone();
        if k.kind == TokK::Number {
            self.p += 1;
            return self.parse_number(&k);
        }
        if k.kind == TokK::Punct && k.text == "(" {
            self.p += 1;
            let e = self.parse_expr()?;
            self.expect(")")?;
            return Ok(e);
        }
        if k.kind != TokK::Ident {
            let found = if self.eof() { "end of the shader".to_string() } else { k.text.clone() };
            return fail(k.line, format!("expected an expression, found `{found}`"));
        }
        self.p += 1;
        let w = k.text.as_str();
        if w == "true" || w == "false" {
            let mut e = node(Ek::Lit, BOOL, k.line);
            e.i = (w == "true") as i64;
            return Ok(e);
        }
        if self.is("(") {
            return self.parse_call(w, k.line, k.pos);
        }
        if is_type_name(w, self.opt.builtin).is_some() {
            return fail(k.line, format!("`{w}` is a type; write {w}(...) to make one"));
        }
        let Some(v) = self.lookup(w) else {
            if w == "source" {
                return fail(k.line, "`source` can only be sampled, as texture(source, coordinate)");
            }
            return fail(k.line, format!("`{w}` is not declared"));
        };
        if self.sh.vars[v].storage == Storage::Sampler {
            return fail(k.line, format!("`{w}` can only be sampled, as texture({w}, coordinate)"));
        }
        let mut e = node(Ek::Var, self.sh.vars[v].ty, k.line);
        e.var = Some(v);
        Ok(e)
    }

    pub fn parse_args(&mut self) -> R<Vec<Expr>> {
        let mut a = Vec::new();
        self.expect("(")?;
        let mut ranges = Vec::new();
        if !self.is(")") {
            loop {
                let from = self.peek(0).pos;
                a.push(self.parse_assign()?);
                ranges.push((from, self.t[self.p - 1].end));
                if !self.accept(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        self.arg_ranges = ranges;
        Ok(a)
    }
}
