//! The GLSL subset's parser and type checker (dil_glsl_subset.cpp 294..2948). It binds every
//! name and types every expression, writing each implicit conversion and each
//! scalar-to-vector widening out as a node, so the writers after it have no typing rules of
//! their own. The first error ends the parse: every function answers `R<_>`, dilc's throw of
//! Fail being an `Err` carried up by `?`.
//!
//! This file holds the parser's state, its tokens, scopes and names, and the expressions;
//! parser_calls.rs the calls and built-ins; parser_stmts.rs statements, functions, the
//! module and the whole-unit checks.

use super::ast::*;
use super::subset::fail_at;
use super::{T, Tk};
use crate::loader::source_text;
use std::collections::HashMap;

pub type R<T> = Result<T, String>;

pub fn fail<T>(line: i32, what: impl AsRef<str>) -> R<T> {
    Err(fail_at(line, what.as_ref()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TokK {
    Ident,
    Number,
    Punct,
    #[default]
    End,
}

#[derive(Clone, Debug, Default)]
pub struct Tok {
    pub kind: TokK,
    pub text: String,
    pub line: i32,
    /// byte range in the source text, [pos, end)
    pub pos: usize,
    pub end: usize,
}

pub fn is_type_name(w: &str, builtin: bool) -> Option<Type> {
    let t = |b, n| Some(Type::new(b, n));
    match w {
        "void" => t(Base::Void, 1),
        "float" => t(Base::Float, 1),
        "int" => t(Base::Int, 1),
        "uint" => t(Base::UInt, 1),
        "bool" => t(Base::Bool, 1),
        "vec2" => t(Base::Float, 2),
        "vec3" => t(Base::Float, 3),
        "vec4" => t(Base::Float, 4),
        "ivec2" => t(Base::Int, 2),
        "ivec3" => t(Base::Int, 3),
        "ivec4" => t(Base::Int, 4),
        "uvec2" => t(Base::UInt, 2),
        "uvec3" => t(Base::UInt, 3),
        "uvec4" => t(Base::UInt, 4),
        "bvec2" => t(Base::Bool, 2),
        "bvec3" => t(Base::Bool, 3),
        "bvec4" => t(Base::Bool, 4),
        "mat4" if builtin => Some(Type { base: Base::Float, n: 4, mat4: true }),
        "sampler2D" if builtin => t(Base::Sampler, 1),
        _ => None,
    }
}

pub fn common_base(a: Base, b: Base, line: i32, what: &str) -> R<Base> {
    let num = |x: Base| matches!(x, Base::Int | Base::UInt | Base::Float);
    if a == Base::Bool && b == Base::Bool {
        return Ok(Base::Bool);
    }
    if !num(a) || !num(b) {
        return fail(line, what);
    }
    Ok(if a == Base::Float || b == Base::Float {
        Base::Float
    } else if a == Base::UInt || b == Base::UInt {
        Base::UInt
    } else {
        Base::Int
    })
}

pub const MAX_NEST: i32 = 1000;
/// a + b + c + ..., a, b, c, ..., v.xyzw.xyzw...
pub const MAX_CHAIN: i32 = 5000;

pub fn chain_check(n: i32, line: i32) -> R<()> {
    if n > MAX_CHAIN {
        return fail(line, format!("one expression strings more than {MAX_CHAIN} operators together; split it"));
    }
    Ok(())
}

/// A do-while open around the statement being parsed.
#[derive(Clone, Copy, Debug, Default)]
pub struct DoLoop {
    /// a `break` of its own, or a `return` somewhere inside
    pub leaves: bool,
}

pub struct Parser<'o> {
    pub opt: Options<'o>,
    pub vertex: bool,
    pub t: Vec<Tok>,
    pub p: usize,
    pub sh: Shader,
    pub scopes: Vec<HashMap<String, VarId>>,
    pub callable: Vec<FuncId>,
    pub cur: Option<FuncId>,
    /// how many loops are open around the statement being parsed
    pub loop_depth: i32,
    /// How deep the parser is in what nests, and the most it goes (review 2026-11-16).
    pub nest: i32,
    /// The loops open around the statement being parsed, innermost last: None for a `for` /
    /// `while`, a do-while's own record (an index into `do_records`) otherwise.
    pub loops: Vec<Option<usize>>,
    pub do_records: Vec<DoLoop>,
    /// the do-whiles the HLSL rewrite must write as a `for`
    pub do_loops: Vec<DoLoopRange>,
    pub next_in: i32,
    pub next_out: i32,
    pub next_sampler: i32,
    pub next_uniform: i32,
    /// every whole-vector == / != (for the HLSL writer)
    pub vec_cmps: Vec<VecCompare>,
    /// what the HLSL writer needs to know about a token
    pub facts: Vec<TokenFact>,
    /// and what it writes around a range
    pub wraps: Vec<TokenWrap>,
    /// parse_args(): each argument's byte range
    pub arg_ranges: Vec<(usize, usize)>,
    /// the byte offset of the `}` parse_block() last closed
    pub block_end: usize,
}

/// GLSL's keywords and type names: `float if = u0;` reached GL and fxc as a syntax error
/// (dilc review 2026-10-19).
const GLSL_KEYWORDS: &[&str] = &[
    "if",
    "else",
    "for",
    "while",
    "do",
    "break",
    "continue",
    "return",
    "discard",
    "switch",
    "case",
    "default",
    "struct",
    "true",
    "false",
    "void",
    "bool",
    "int",
    "uint",
    "float",
    "vec2",
    "vec3",
    "vec4",
    "ivec2",
    "ivec3",
    "ivec4",
    "uvec2",
    "uvec3",
    "uvec4",
    "bvec2",
    "bvec3",
    "bvec4",
    "mat2",
    "mat3",
    "mat4",
    "mat2x2",
    "mat2x3",
    "mat2x4",
    "mat3x2",
    "mat3x3",
    "mat3x4",
    "mat4x2",
    "mat4x3",
    "mat4x4",
    "sampler2D",
    "sampler3D",
    "samplerCube",
    "sampler2DShadow",
    "samplerCubeShadow",
    "sampler2DArray",
    "sampler2DArrayShadow",
    "isampler2D",
    "isampler3D",
    "isamplerCube",
    "isampler2DArray",
    "usampler2D",
    "usampler3D",
    "usamplerCube",
    "usampler2DArray",
];

/// A name GLSL itself reserves. The Android backend compiles the ORIGINAL text with the
/// system's GL compiler, where `float in;` or `float half;` fails at app start (dilc review
/// 2026-10-18).
const GLSL_RESERVED: &[&str] = &[
    "in",
    "out",
    "inout",
    "attribute",
    "varying",
    "uniform",
    "const",
    "layout",
    "centroid",
    "flat",
    "smooth",
    "noperspective",
    "patch",
    "sample",
    "invariant",
    "precise",
    "precision",
    "lowp",
    "mediump",
    "highp",
    "coherent",
    "volatile",
    "restrict",
    "readonly",
    "writeonly",
    "shared",
    "subroutine",
    "asm",
    "class",
    "union",
    "enum",
    "typedef",
    "template",
    "this",
    "resource",
    "goto",
    "inline",
    "noinline",
    "public",
    "static",
    "extern",
    "external",
    "interface",
    "long",
    "short",
    "double",
    "half",
    "fixed",
    "unsigned",
    "superp",
    "input",
    "output",
    "filter",
    "sizeof",
    "cast",
    "namespace",
    "using",
    "common",
    "partition",
    "active",
];

fn assign_op(s: &str) -> bool {
    matches!(s, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=")
}

/// fxc works out an unsigned `/` or `%` of a number past 2^31 with the dividend sign-extended
/// to 64 bits, so the HLSL calls dil_udiv / dil_umod (review 2026-11-12e). The call's opening
/// text for `op`.
pub fn unsigned_division(op: &str) -> &'static str {
    if op == "/" { "dil_udiv(" } else { "dil_umod(" }
}

/// Whether `e` assigns, compound-assigns or in/decrements somewhere inside. Behind `&&` /
/// `||` and in the arms of `?:` such an operand is refused: Direct3D evaluates both sides
/// (dilc review pass 2, 2026-10-18).
pub fn has_side_effect(e: &Expr) -> bool {
    matches!(e.kind, Ek::Assign | Ek::IncDec) || (e.kind == Ek::Builtin && e.name == "modf") || e.args.iter().any(has_side_effect)
}

pub fn node(k: Ek, ty: Type, line: i32) -> Expr {
    Expr { kind: k, ty, line, ..Expr::default() }
}

/// `e` as a value of base `b`, same size.
pub fn convert_base(e: Expr, b: Base) -> Expr {
    if e.ty.base == b {
        return e;
    }
    let mut c = node(Ek::Convert, e.ty.with_base(b), e.line);
    c.args.push(e);
    c
}

pub fn splat(e: Expr, n: i32) -> Expr {
    if n == 1 || e.ty.n != 1 {
        return e;
    }
    let mut s = node(Ek::Splat, e.ty.with_n(n), e.line);
    s.args.push(e);
    s
}

pub fn implicit_ok(from: Base, to: Base) -> bool {
    from == to || (to == Base::Float && matches!(from, Base::Int | Base::UInt)) || (to == Base::UInt && from == Base::Int)
}

/// `e` where a value of type `want` is needed (an initialiser, an argument, a return value).
pub fn coerce(e: Expr, want: &Type, line: i32, what: &str) -> R<Expr> {
    if e.ty == *want {
        return Ok(e);
    }
    if e.ty.mat4 || want.mat4 || e.ty.n != want.n || !implicit_ok(e.ty.base, want.base) || e.ty.base == Base::Void || e.ty.base == Base::Sampler {
        return fail(line, format!("cannot use a {} as {what}: a {} is needed", e.ty.name(), want.name()));
    }
    Ok(convert_base(e, want.base))
}

impl<'o> Parser<'o> {
    pub fn new(opt: Options<'o>, vertex: bool) -> Self {
        Parser {
            opt,
            vertex,
            t: Vec::new(),
            p: 0,
            sh: Shader::default(),
            scopes: Vec::new(),
            callable: Vec::new(),
            cur: None,
            loop_depth: 0,
            nest: 0,
            loops: Vec::new(),
            do_records: Vec::new(),
            do_loops: Vec::new(),
            next_in: 0,
            next_out: 0,
            next_sampler: 0,
            next_uniform: 0,
            vec_cmps: Vec::new(),
            facts: Vec::new(),
            wraps: Vec::new(),
            arg_ranges: Vec::new(),
            block_end: 0,
        }
    }

    /// One level deeper in what nests; leave() is its pair.
    pub fn enter(&mut self, line: i32) -> R<()> {
        self.nest += 1;
        if self.nest > MAX_NEST {
            return fail(line, "the shader nests deeper than dilc and the compilers after it take; split the expression or the block into functions");
        }
        Ok(())
    }
    pub fn leave(&mut self) {
        self.nest -= 1;
    }

    // ---- tokens ----

    pub fn lex(&mut self, raw: &[Tk]) -> R<()> {
        const OPS3: [&str; 2] = ["<<=", ">>="];
        const OPS2: [&str; 18] = ["&&", "||", "==", "!=", "<=", ">=", "<<", ">>", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^="];
        let mut i = 0;
        while i < raw.len() {
            let r = &raw[i];
            if r.kind == T::Space || r.kind == T::Comment {
                i += 1;
                continue;
            }
            if r.kind == T::Preproc {
                // check_subset() has already refused anything else; a backstop for a caller
                // that skipped it.
                if r.text.starts_with(b"#version") || r.text.starts_with(b"#extension") {
                    i += 1;
                    continue;
                }
                return fail(
                    r.line,
                    format!("the preprocessor line `{}` is outside the ShaderEffect subset: nothing preprocesses the shader; write the value out", source_text(&r.text)),
                );
            }
            let mut k = Tok { line: r.line, pos: r.pos, end: r.pos + r.text.len(), text: source_text(&r.text), ..Tok::default() };
            match r.kind {
                T::Ident => k.kind = TokK::Ident,
                T::Number => k.kind = TokK::Number,
                _ => {
                    k.kind = TokK::Punct;
                    // Glue an operator the tokenizer saw as separate characters.
                    let adj = |j: usize| j < raw.len() && raw[j].kind == T::Punct;
                    if adj(i + 1) && adj(i + 2) {
                        let s3 = [r.text.as_slice(), &raw[i + 1].text, &raw[i + 2].text].concat();
                        if OPS3.iter().any(|o| o.as_bytes() == s3.as_slice()) {
                            k.text = source_text(&s3);
                            k.end = raw[i + 2].pos + raw[i + 2].text.len();
                            i += 2;
                        }
                    }
                    if k.text.len() == 1 && adj(i + 1) {
                        let s2 = [r.text.as_slice(), &raw[i + 1].text].concat();
                        if OPS2.iter().any(|o| o.as_bytes() == s2.as_slice()) {
                            k.text = source_text(&s2);
                            k.end = raw[i + 1].pos + raw[i + 1].text.len();
                            i += 1;
                        }
                    }
                }
            }
            self.t.push(k);
            i += 1;
        }
        let (line, end) = raw.last().map_or((1, 0), |l| (l.line, l.pos + l.text.len()));
        self.t.push(Tok { kind: TokK::End, text: String::new(), line, pos: end, end });
        Ok(())
    }

    pub fn peek(&self, k: usize) -> &Tok {
        &self.t[(self.p + k).min(self.t.len() - 1)]
    }
    pub fn eof(&self) -> bool {
        self.t[self.p].kind == TokK::End
    }
    pub fn is(&self, s: &str) -> bool {
        self.is_at(s, 0)
    }
    pub fn is_at(&self, s: &str, k: usize) -> bool {
        let x = self.peek(k);
        x.kind != TokK::End && x.kind != TokK::Number && x.text == s
    }
    pub fn accept(&mut self, s: &str) -> bool {
        if self.is(s) {
            self.p += 1;
            return true;
        }
        false
    }
    fn found(&self) -> String {
        if self.eof() { "end of the shader".into() } else { self.peek(0).text.clone() }
    }
    pub fn expect(&mut self, s: &str) -> R<()> {
        if !self.accept(s) {
            return fail(self.peek(0).line, format!("expected `{s}`, found `{}`", self.found()));
        }
        Ok(())
    }
    pub fn expect_ident(&mut self, what: &str) -> R<String> {
        if self.peek(0).kind != TokK::Ident {
            return fail(self.peek(0).line, format!("expected {what}, found `{}`", self.found()));
        }
        self.p += 1;
        Ok(self.t[self.p - 1].text.clone())
    }
    pub fn skip_precision(&mut self) {
        while self.is("lowp") || self.is("mediump") || self.is("highp") {
            self.p += 1;
        }
    }

    // ---- scopes ----

    pub fn new_var(&mut self, name: &str, ty: Type, st: Storage, line: i32) -> VarId {
        self.sh.vars.push(Var { name: name.into(), ty, storage: st, line, ..Var::default() });
        self.sh.vars.len() - 1
    }

    pub fn lookup(&self, name: &str) -> Option<VarId> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }

    pub fn declare(&mut self, v: VarId) -> R<()> {
        let (name, line) = (self.sh.vars[v].name.clone(), self.sh.vars[v].line);
        // The predeclared interface sits in the outermost scope. A shader's own `vec4
        // fColor;` would shadow it and the real output would stay black, so redeclaring one
        // of its names is refused outright, at any scope.
        if self.scopes.first().is_some_and(|s| s.contains_key(&name)) {
            return fail(
                line,
                if self.opt.builtin {
                    format!("`{name}` is predeclared and cannot be redeclared")
                } else {
                    format!("`{name}` is part of the ShaderEffect's interface (dil_TexCoord0, fColor, source, dil_Opacity, u0..u7) and cannot be redeclared; pick another name")
                },
            );
        }
        self.check_name(&name, line)?;
        // A global may not share its name with a function: GLSL keeps one namespace at
        // global scope (dilc review 2026-10-19).
        if self.scopes.len() == 2 && self.sh.funcs.iter().any(|f| f.name == name) {
            return fail(line, format!("`{name}` is already a function; a global variable cannot take its name"));
        }
        let depth = self.scopes.len();
        let top = self.scopes.last_mut().expect("a scope");
        if top.contains_key(&name) && depth > 1 {
            return fail(line, format!("`{name}` is already declared in this scope"));
        }
        top.insert(name, v);
        Ok(())
    }

    /// What no name of the shader's own may be: a word GLSL keeps for its own syntax, one it
    /// reserves, or dilc's dil_ prefix.
    pub fn check_name(&self, name: &str, line: i32) -> R<()> {
        if GLSL_KEYWORDS.contains(&name) {
            return fail(line, format!("`{name}` is a GLSL keyword and cannot name anything; pick another name"));
        }
        if GLSL_RESERVED.contains(&name) {
            return fail(line, format!("`{name}` is a word GLSL reserves, and the GL backend compiles this shader as written; pick another name"));
        }
        // dilc's own namespace: the HLSL prelude defines dil_mod, dil_tex and dil_shader_main
        // (dilc review pass 2, 2026-10-18).
        if !self.opt.builtin && !self.opt.own_names && name.starts_with("dil_") {
            return fail(line, format!("`{name}` starts with `dil_`, which dilc reserves for the helpers it writes around the shader; pick another name"));
        }
        Ok(())
    }

    pub fn is_lvalue(&self, e: &Expr) -> bool {
        match e.kind {
            Ek::Var => {
                let v = &self.sh.vars[e.var.expect("a var")];
                !v.is_const && matches!(v.storage, Storage::Local | Storage::Global | Storage::Output | Storage::Param)
            }
            Ek::Swizzle => {
                // No component twice.
                let c = &e.comps;
                (0..c.len()).all(|i| !c[i + 1..].contains(&c[i])) && self.is_lvalue(&e.args[0])
            }
            _ => false,
        }
    }

    // ---- expressions ----

    pub fn parse_expr(&mut self) -> R<Expr> {
        let mut e = self.parse_assign()?;
        let mut chain = 0;
        while self.is(",") {
            let line = self.peek(0).line;
            chain_check(chain, line)?;
            self.p += 1;
            let r = self.parse_assign()?;
            let mut c = node(Ek::Comma, r.ty, line);
            c.args.push(e);
            c.args.push(r);
            e = c;
            chain += 1;
        }
        Ok(e)
    }

    pub fn parse_assign(&mut self) -> R<Expr> {
        self.enter(self.peek(0).line)?;
        let r = self.parse_assign_in();
        self.leave();
        r
    }

    fn parse_assign_in(&mut self) -> R<Expr> {
        let from = self.p; // the first token of the left side
        let lhs = self.parse_cond()?;
        if self.peek(0).kind == TokK::Punct && assign_op(&self.peek(0).text) {
            let line = self.peek(0).line;
            let op = self.peek(0).text.clone();
            let op_at = self.p;
            self.p += 1;
            if !self.is_lvalue(&lhs) {
                return fail(line, format!("the left side of `{op}` cannot be assigned to"));
            }
            let rhs = self.parse_assign()?;
            let mut a = node(Ek::Assign, lhs.ty, line);
            let rhs = if op == "=" {
                a.op = "=".into();
                coerce(rhs, &lhs.ty, line, "the value of an assignment")?
            } else {
                let bop = &op[..op.len() - 1];
                a.op = bop.into();
                self.compound_rhs(bop, &lhs.ty, rhs, line)?
            };
            // `n /= d` on unsigneds is written `n = dil_udiv(n, d)`.
            if (op == "/=" || op == "%=") && lhs.ty.base == Base::UInt && self.p > op_at + 1 {
                self.facts.push(TokenFact { pos: self.t[op_at].pos, kind: FactKind::UDivAssign, name: unsigned_division(&op[..1]).into(), value: self.t[from].pos as i64, ..TokenFact::default() });
                self.wraps.push(TokenWrap { begin: self.t[op_at + 1].pos, end: self.t[self.p - 1].end, open: String::new(), close: ")".into() });
            }
            a.args.push(lhs);
            a.args.push(rhs);
            return Ok(a);
        }
        Ok(lhs)
    }

    /// The right side of `x op= y`, converted as `x op y` would, and checked to leave x's own
    /// type.
    fn compound_rhs(&self, bop: &str, lt: &Type, rhs: Expr, line: i32) -> R<Expr> {
        let shift = bop == "<<" || bop == ">>";
        if lt.mat4 || rhs.ty.mat4 {
            return fail(line, "matrix arithmetic assignments are not supported");
        }
        if !lt.is_numeric() {
            return fail(line, format!("`{bop}=` needs numbers, not a {}", lt.name()));
        }
        if (bop == "%" || shift || bop == "&" || bop == "|" || bop == "^") && (lt.base == Base::Float || rhs.ty.base == Base::Float) {
            return fail(line, format!("`{bop}=` is for integers"));
        }
        if rhs.ty.n != 1 && rhs.ty.n != lt.n {
            return fail(line, format!("cannot apply `{bop}=` to a {} and a {}", lt.name(), rhs.ty.name()));
        }
        if shift {
            return Ok(splat(rhs, lt.n));
        }
        if !implicit_ok(rhs.ty.base, lt.base) {
            return fail(line, format!("cannot apply `{bop}=` to a {} and a {}", lt.name(), rhs.ty.name()));
        }
        Ok(splat(convert_base(rhs, lt.base), lt.n))
    }
}
