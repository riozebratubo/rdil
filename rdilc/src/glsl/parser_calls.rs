//! The GLSL subset's calls (dil_glsl_subset.cpp 1274..1757): parse_call(), pick_overload(),
//! calls_function(), make_user_call(), take_first(), make_ctor(), builtin_node(), floaty(),
//! make_builtin().

use super::ast::*;
use super::gles::is_builtin_function_name;
use super::parser::{Parser, R, TokK, coerce, common_base, convert_base, fail, implicit_ok, is_type_name, node, splat};

const F: Type = Type::new(Base::Float, 1);

fn calls_function(e: &Expr, f: FuncId) -> bool {
    (e.kind == Ek::Call && e.func == Some(f)) || e.args.iter().any(|a| calls_function(a, f))
}

fn builtin_node(name: &str, ty: Type, args: Vec<Expr>, line: i32) -> Expr {
    let mut e = node(Ek::Builtin, ty, line);
    e.name = name.into();
    e.args = args;
    e
}

fn floaty(e: Expr, line: i32, func: &str) -> R<Expr> {
    if e.ty.mat4 || !e.ty.is_numeric() {
        return fail(line, format!("`{func}` takes numbers, not a {}", e.ty.name()));
    }
    Ok(convert_base(e, Base::Float))
}

impl Parser<'_> {
    pub fn parse_call(&mut self, w: &str, line: i32, pos: usize) -> R<Expr> {
        if let Some(ctor) = is_type_name(w, self.opt.builtin) {
            if ctor.is_void() || ctor.base == Base::Sampler {
                return fail(line, format!("`{w}` cannot be constructed"));
            }
            let a = self.parse_args()?;
            let ranges = std::mem::take(&mut self.arg_ranges);
            return self.make_ctor(&ctor, a, line, &ranges);
        }
        // A variable hides a function of its name, built-in or the shader's own, for as long as
        // it is in scope (dilc review 2026-10-19).
        if self.lookup(w).is_some() && w != "texture" && w != "texture2D" {
            return fail(line, format!("`{w}` is a variable here, not a function: a variable of the name hides the function for as long as it is in scope; rename the variable"));
        }
        if w == "texture" || w == "texture2D" {
            if self.vertex && !self.opt.builtin {
                return fail(line, "a ShaderEffect's vertex stage samples nothing; texture() belongs in the fragment stage");
            }
            self.expect("(")?;
            if self.peek(0).kind != TokK::Ident {
                return fail(line, "texture() may only sample `source`, as texture(source, coordinate)");
            }
            let sname = self.t[self.p].text.clone();
            self.p += 1;
            let sv = self.lookup(&sname).filter(|&v| self.sh.vars[v].storage == Storage::Sampler);
            let Some(sv) = sv else {
                return fail(line, "texture() may only sample `source`, as texture(source, coordinate)");
            };
            self.expect(",")?;
            let uv = self.parse_assign()?;
            if self.accept(",") {
                return fail(line, "texture() takes a sampler and a coordinate only");
            }
            self.expect(")")?;
            let uv = coerce(uv, &Type::new(Base::Float, 2), line, "a texture coordinate")?;
            let mut e = node(Ek::Texture, Type::new(Base::Float, 4), line);
            e.var = Some(sv);
            e.args.push(uv);
            return Ok(e);
        }
        let a = self.parse_args()?;

        // The shader's own functions first; when none of them takes these arguments, the
        // built-in of the name (GLSL 3.30: a shader's overload adds to the built-in's, it does
        // not hide them -- dilc review 2026-10-19).
        let cands: Vec<FuncId> = self.callable.iter().copied().filter(|&f| self.sh.funcs[f].name == w).collect();
        if !cands.is_empty() && (self.pick_overload(&cands, &a).is_some() || !is_builtin_function_name(w)) {
            let e = self.make_user_call(&cands, a, line, w)?;
            self.facts.push(TokenFact { pos, kind: FactKind::UserFn, func: e.func, ..TokenFact::default() });
            return Ok(e);
        }
        let e = self.make_builtin(w, a, line)?;
        let arg = e.args.first().map(|x| x.ty).unwrap_or_default();
        self.facts.push(TokenFact { pos, kind: FactKind::Builtin, name: e.name.clone(), arg, ..TokenFact::default() });
        Ok(e)
    }

    /// The overload of `cands` a call with `a` picks: an exact match, else the first that
    /// converts; None when none does.
    pub fn pick_overload(&self, cands: &[FuncId], a: &[Expr]) -> Option<FuncId> {
        for pass in 0..2 {
            for &f in cands {
                let fd = &self.sh.funcs[f];
                if fd.params.len() != a.len() {
                    continue;
                }
                let ok = fd.params.iter().zip(a).all(|(&pv, x)| {
                    let pvar = &self.sh.vars[pv];
                    let (pt, at) = (&pvar.ty, &x.ty);
                    if at == pt {
                        return true;
                    }
                    if pass == 0 || pvar.dir != ParamDir::In {
                        return false;
                    }
                    !at.mat4 && !pt.mat4 && at.n == pt.n && implicit_ok(at.base, pt.base) && at.base != Base::Void
                });
                if ok {
                    return Some(f);
                }
            }
        }
        None
    }

    fn make_user_call(&self, cands: &[FuncId], mut a: Vec<Expr>, line: i32, w: &str) -> R<Expr> {
        let Some(pick) = self.pick_overload(cands, &a) else {
            let sig = a.iter().map(|x| x.ty.name()).collect::<Vec<_>>().join(", ");
            return fail(line, format!("no overload of `{w}` takes ({sig})"));
        };
        let fd = &self.sh.funcs[pick];
        // fxc dies on a call of a function written inside an argument of another call of the
        // same function, after one of its `out` parameters (review 2026-11-12e).
        let mut after_out = false;
        for (i, x) in a.iter().enumerate() {
            if after_out && calls_function(x, pick) {
                return fail(
                    line,
                    format!("`{w}` is called inside an argument of `{w}` itself, after its `out` parameter: Direct3D's compiler fails on that; put the inner call in a variable first"),
                );
            }
            if self.sh.vars[fd.params[i]].dir == ParamDir::Out {
                after_out = true;
            }
        }
        let mut e = node(Ek::Call, fd.ret, line);
        e.func = Some(pick);
        for (i, x) in a.drain(..).enumerate() {
            let pv = &self.sh.vars[fd.params[i]];
            if pv.dir != ParamDir::In && !self.is_lvalue(&x) {
                let d = if pv.dir == ParamDir::Out { "`out`" } else { "`inout`" };
                return fail(line, format!("argument {} of `{w}` is an {d} parameter and needs a variable", i + 1));
            }
            let x = if pv.dir == ParamDir::In { coerce(x, &pv.ty, line, "an argument")? } else { x };
            e.args.push(x);
        }
        Ok(e)
    }

    /// The first `k` components of the argument `x` whose source range is `r`, for a
    /// constructor that consumes it only in part: a Swizzle in the tree, and `(x).xy` in the
    /// HLSL rewrite.
    fn take_first(&mut self, x: Expr, k: usize, r: Option<(usize, usize)>, line: i32) -> R<Expr> {
        let comps = &"xyzw"[..k];
        if let Some((b, e)) = r {
            self.wraps.push(TokenWrap { begin: b, end: e, open: "(".into(), close: format!(").{comps}") });
        }
        self.make_swizzle(x, comps, line)
    }

    pub fn make_ctor(&mut self, ty: &Type, mut a: Vec<Expr>, line: i32, ranges: &[(usize, usize)]) -> R<Expr> {
        if ty.mat4 {
            return fail(line, "mat4 cannot be constructed here");
        }
        if a.is_empty() {
            return fail(line, format!("{}() needs arguments", ty.name()));
        }
        let mut total = 0;
        for x in &a {
            if x.ty.mat4 || x.ty.base == Base::Sampler || x.ty.is_void() {
                return fail(line, format!("cannot make a {} from a {}", ty.name(), x.ty.name()));
            }
            total += x.ty.n;
        }
        let range = |i: usize| ranges.get(i).copied();
        if ty.is_scalar() {
            if a.len() != 1 {
                return fail(line, format!("{}() takes one argument", ty.name()));
            }
            // float(v) is v's first component (GLSL ES 3.00 5.4.1).
            if a[0].ty.n != 1 {
                let x = a.remove(0);
                let x = self.take_first(x, 1, range(0), line)?;
                a.insert(0, x);
            }
        } else if a.len() == 1 {
            if a[0].ty.n != 1 && a[0].ty.n < ty.n {
                return fail(line, format!("cannot make a {} from a {}", ty.name(), a[0].ty.name()));
            }
        } else {
            // Arguments are consumed left to right, and only one that is not used at all is an
            // error (5.4.2): vec3(v2, v2) takes v2.x last.
            let before_last = total - a.last().expect("several").ty.n;
            if total < ty.n || before_last >= ty.n {
                let tail = if before_last >= ty.n { " (an argument would be left unused)" } else { "" };
                return fail(line, format!("{}() needs {} components, got {total}{tail}", ty.name(), ty.n));
            }
            if total > ty.n {
                let last = a.pop().expect("several");
                let li = a.len();
                let x = self.take_first(last, (ty.n - before_last) as usize, range(li), line)?;
                a.push(x);
            }
        }
        let mut e = node(Ek::Ctor, *ty, line);
        e.args = a;
        Ok(e)
    }

    fn make_builtin(&self, w: &str, mut a: Vec<Expr>, line: i32) -> R<Expr> {
        const F1: [&str; 29] = [
            "floor",
            "ceil",
            "fract",
            "sqrt",
            "inversesqrt",
            "exp",
            "log",
            "exp2",
            "log2",
            "sin",
            "cos",
            "tan",
            "asin",
            "acos",
            "sinh",
            "cosh",
            "tanh",
            "radians",
            "degrees",
            "trunc",
            "round",
            "normalize",
            "dFdx",
            "dFdy",
            // dilc review 2026-10-19
            "roundEven",
            "asinh",
            "acosh",
            "atanh",
            "fwidth",
        ];
        let arity = |k: usize, a: &Vec<Expr>| -> R<()> {
            if a.len() != k {
                let s = if k == 1 { "" } else { "s" };
                return fail(line, format!("`{w}` takes {k} argument{s}, got {}", a.len()));
            }
            Ok(())
        };
        let take = |a: &mut Vec<Expr>| a.remove(0);

        if F1.contains(&w) || (w == "atan" && a.len() == 1) {
            // A derivative exists only in a fragment stage (dilc review 2026-10-18).
            if self.vertex && matches!(w, "dFdx" | "dFdy" | "fwidth") {
                return fail(line, format!("`{w}` is a fragment stage's: a vertex has no neighbours to take a derivative across"));
            }
            arity(1, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let rt = x.ty;
            return Ok(builtin_node(w, rt, vec![x], line));
        }
        // The bit casts (dilc review 2026-10-19).
        if w == "floatBitsToInt" || w == "floatBitsToUint" {
            arity(1, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let rt = x.ty.with_base(if w == "floatBitsToInt" { Base::Int } else { Base::UInt });
            return Ok(builtin_node(w, rt, vec![x], line));
        }
        if w == "intBitsToFloat" || w == "uintBitsToFloat" {
            arity(1, &a)?;
            let want = if w == "intBitsToFloat" { Base::Int } else { Base::UInt };
            let t0 = a[0].ty;
            if t0.mat4 || !(t0.base == want || (want == Base::UInt && t0.base == Base::Int)) {
                let what = if want == Base::Int { "an int" } else { "a uint" };
                return fail(line, format!("`{w}` takes {what} or a vector of them, not a {}", t0.name()));
            }
            let x = convert_base(take(&mut a), want);
            let rt = x.ty.with_base(Base::Float);
            return Ok(builtin_node(w, rt, vec![x], line));
        }
        // modf(x, out i): the fraction, the whole part written to `i`.
        if w == "modf" {
            arity(2, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let i = take(&mut a);
            if !self.is_lvalue(&i) || i.ty != x.ty {
                return fail(line, format!("the second argument of `modf` is an `out {}`: it needs a variable of that type", x.ty.name()));
            }
            let rt = x.ty;
            return Ok(builtin_node(w, rt, vec![x, i], line));
        }
        if w == "abs" || w == "sign" {
            arity(1, &a)?;
            let t0 = a[0].ty;
            if t0.mat4 || !t0.is_numeric() || t0.base == Base::UInt {
                return fail(line, format!("`{w}` takes a float or an int, not a {}", t0.name()));
            }
            return Ok(builtin_node(w, t0, vec![take(&mut a)], line));
        }
        if w == "length" {
            arity(1, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            return Ok(builtin_node(w, F, vec![x], line));
        }
        if w == "isnan" || w == "isinf" {
            arity(1, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let rt = x.ty.with_base(Base::Bool);
            return Ok(builtin_node(w, rt, vec![x], line));
        }
        if matches!(w, "pow" | "atan" | "distance" | "reflect" | "dot" | "cross") {
            arity(2, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let y = floaty(take(&mut a), line, w)?;
            if x.ty != y.ty {
                return fail(line, format!("`{w}` takes two arguments of one type, got a {} and a {}", x.ty.name(), y.ty.name()));
            }
            if w == "cross" && x.ty.n != 3 {
                return fail(line, "`cross` takes vec3s");
            }
            if w == "reflect" && x.ty.n == 1 {
                return fail(line, "`reflect` takes vectors");
            }
            let nm = if w == "atan" { "atan2" } else { w };
            let rt = if w == "distance" || w == "dot" { F } else { x.ty };
            return Ok(builtin_node(nm, rt, vec![x, y], line));
        }
        if w == "step" {
            arity(2, &a)?;
            let e = floaty(take(&mut a), line, w)?;
            let x = floaty(take(&mut a), line, w)?;
            let rt = x.ty;
            if e.ty.n != 1 && e.ty.n != rt.n {
                return fail(line, "`step` takes a float or a matching vector as its edge");
            }
            return Ok(builtin_node(w, rt, vec![splat(e, rt.n), x], line));
        }
        if w == "mod" {
            arity(2, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let y = floaty(take(&mut a), line, w)?;
            let rt = x.ty;
            if y.ty.n != 1 && y.ty.n != rt.n {
                return fail(line, "`mod` takes a float or a matching vector as its divisor");
            }
            return Ok(builtin_node(w, rt, vec![x, splat(y, rt.n)], line));
        }
        if w == "min" || w == "max" {
            arity(2, &a)?;
            if a[0].ty.mat4 || a[1].ty.mat4 || !a[0].ty.is_numeric() || !a[1].ty.is_numeric() {
                return fail(line, format!("`{w}` takes numbers"));
            }
            let cb = common_base(a[0].ty.base, a[1].ty.base, line, &format!("bad `{w}`"))?;
            let n = a[0].ty.n;
            if a[1].ty.n != 1 && a[1].ty.n != n {
                return fail(line, format!("`{w}` takes a number or a matching vector as its second argument"));
            }
            let x = convert_base(take(&mut a), cb);
            let y = splat(convert_base(take(&mut a), cb), n);
            let rt = x.ty;
            return Ok(builtin_node(w, rt, vec![x, y], line));
        }
        if w == "clamp" {
            arity(3, &a)?;
            if a.iter().any(|x| x.ty.mat4 || !x.ty.is_numeric()) {
                return fail(line, "`clamp` takes numbers");
            }
            let cb = common_base(a[0].ty.base, a[1].ty.base, line, "bad `clamp`")?;
            let cb = common_base(cb, a[2].ty.base, line, "bad `clamp`")?;
            let n = a[0].ty.n;
            if a[1..].iter().any(|x| x.ty.n != 1 && x.ty.n != n) {
                return fail(line, "`clamp` takes numbers or matching vectors as its limits");
            }
            let x = convert_base(take(&mut a), cb);
            let lo = splat(convert_base(take(&mut a), cb), n);
            let hi = splat(convert_base(take(&mut a), cb), n);
            let rt = x.ty;
            return Ok(builtin_node(w, rt, vec![x, lo, hi], line));
        }
        if w == "mix" {
            arity(3, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let y = floaty(take(&mut a), line, w)?;
            if a[0].ty.base == Base::Bool {
                return fail(line, "`mix` with a bool selector is not translated");
            }
            let k = floaty(take(&mut a), line, w)?;
            if x.ty != y.ty || (k.ty.n != 1 && k.ty.n != x.ty.n) {
                return fail(line, "`mix` takes two values of one type and a float or a matching vector");
            }
            let rt = x.ty;
            return Ok(builtin_node(w, rt, vec![x, y, splat(k, rt.n)], line));
        }
        if w == "smoothstep" {
            arity(3, &a)?;
            let e0 = floaty(take(&mut a), line, w)?;
            let e1 = floaty(take(&mut a), line, w)?;
            let x = floaty(take(&mut a), line, w)?;
            let rt = x.ty;
            if (e0.ty.n != 1 && e0.ty.n != rt.n) || (e1.ty.n != 1 && e1.ty.n != rt.n) {
                return fail(line, "`smoothstep` takes floats or matching vectors as its edges");
            }
            return Ok(builtin_node(w, rt, vec![splat(e0, rt.n), splat(e1, rt.n), x], line));
        }
        if w == "fma" || w == "faceforward" {
            arity(3, &a)?;
            let x = floaty(take(&mut a), line, w)?;
            let y = floaty(take(&mut a), line, w)?;
            let z = floaty(take(&mut a), line, w)?;
            if x.ty != y.ty || x.ty != z.ty {
                return fail(line, format!("`{w}` takes three arguments of one type"));
            }
            let rt = x.ty;
            return Ok(builtin_node(w, rt, vec![x, y, z], line));
        }
        if w == "refract" {
            arity(3, &a)?;
            let i = floaty(take(&mut a), line, w)?;
            let n = floaty(take(&mut a), line, w)?;
            let e = floaty(take(&mut a), line, w)?;
            if i.ty != n.ty || e.ty != F || i.ty.n == 1 {
                return fail(line, "`refract` takes two vectors and a float");
            }
            let rt = i.ty;
            return Ok(builtin_node(w, rt, vec![i, n, e], line));
        }
        fail(line, format!("`{w}` is not a function of the ShaderEffect subset (and not one of the shader's own, which must be written before they are called)"))
    }
}
