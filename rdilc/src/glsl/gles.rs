//! GLSL re-emitted from the checked tree (dil_glsl_subset.cpp 3291..3822, dilc review pass 2,
//! 2026-10-18): is_builtin_function_name(), gl_prelude_name(), gles_float_lit(), GlesWriter
//! and glsl_to_gles(). The GL backend compiles this text rather than the shader as written,
//! so the GL path refuses exactly what the translators refuse.

use super::EffectIface;
use super::ast::*;
use super::parser_stmts::parse;
use crate::sema::cfmt::format_g_prec;
use std::collections::HashSet;

/// GLSL's built-in function names a shader's own function may lawfully take in the subset
/// (parse_call prefers the user function). These are renamed in the output.
pub fn is_builtin_function_name(n: &str) -> bool {
    const S: &[&str] = &[
        "radians",
        "degrees",
        "sin",
        "cos",
        "tan",
        "asin",
        "acos",
        "atan",
        "sinh",
        "cosh",
        "tanh",
        "asinh",
        "acosh",
        "atanh",
        "pow",
        "exp",
        "log",
        "exp2",
        "log2",
        "sqrt",
        "inversesqrt",
        "abs",
        "sign",
        "floor",
        "trunc",
        "round",
        "roundEven",
        "ceil",
        "fract",
        "mod",
        "modf",
        "min",
        "max",
        "clamp",
        "mix",
        "step",
        "smoothstep",
        "isnan",
        "isinf",
        "floatBitsToInt",
        "floatBitsToUint",
        "intBitsToFloat",
        "uintBitsToFloat",
        "fma",
        "frexp",
        "ldexp",
        "packSnorm2x16",
        "packUnorm2x16",
        "unpackSnorm2x16",
        "unpackUnorm2x16",
        "packHalf2x16",
        "unpackHalf2x16",
        "length",
        "distance",
        "dot",
        "cross",
        "normalize",
        "faceforward",
        "reflect",
        "refract",
        "matrixCompMult",
        "outerProduct",
        "transpose",
        "determinant",
        "inverse",
        "dFdx",
        "dFdy",
        "fwidth",
    ];
    S.contains(&n)
}

/// The names dil_gl.cpp's preludes declare around a ShaderEffect's text: a shader's own
/// variable or function of one of these names is renamed (dilc review 2026-10-19).
pub fn gl_prelude_name(n: &str) -> bool {
    const S: &[&str] = &["uTex", "uTex1", "uTex2", "uTex3", "uU", "vUV", "vCol", "fColor", "aPos", "aUV", "aCol", "dil_Matrix", "dil_Vertex", "dil_MultiTexCoord0", "uP", "uP0", "uP1", "uP2", "uP3"];
    S.contains(&n)
}

/// The shortest float literal that reads back as the same 32-bit value, with a `.` or
/// exponent so GLSL sees a float. NaN and infinity go through the bit-pattern built-ins.
pub fn gles_float_lit(v: f64) -> String {
    let f = v as f32;
    if f.is_nan() {
        return "uintBitsToFloat(0x7fc00000u)".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "uintBitsToFloat(0xff800000u)" } else { "uintBitsToFloat(0x7f800000u)" }.into();
    }
    let mut s = String::new();
    for prec in 6..=9 {
        s = format_g_prec(f as f64, prec);
        if s.parse::<f64>().map(|x| x as f32) == Ok(f) {
            break;
        }
    }
    if !s.contains(['.', 'e']) {
        s += ".0";
    }
    if f < 0.0 || (f == 0.0 && f.is_sign_negative()) { format!("({s})") } else { s }
}

/// "(a + b)" -> "a + b", for a statement or a condition.
fn strip(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() < 2 || b[0] != b'(' || b[b.len() - 1] != b')' {
        return s;
    }
    let mut d = 0;
    for (i, &c) in b.iter().enumerate() {
        if c == b'(' {
            d += 1;
        } else if c == b')' {
            d -= 1;
            if d == 0 && i + 1 != b.len() {
                return s;
            }
        }
    }
    &s[1..s.len() - 1]
}

/// strip(), for where a comma means something else: kept whole when taking the parentheses
/// off would leave a comma at the top.
fn strip_value(s: &str) -> &str {
    let inner = strip(s);
    if inner.len() == s.len() {
        return s;
    }
    let mut d = 0;
    for c in inner.bytes() {
        match c {
            b'(' | b'[' => d += 1,
            b')' | b']' => d -= 1,
            b',' if d == 0 => return s,
            _ => {}
        }
    }
    inner
}

fn pad(ind: usize) -> String {
    " ".repeat(ind * 4)
}

fn swz(comps: &[i32]) -> String {
    comps.iter().map(|&c| b"xyzw"[c as usize] as char).collect()
}

/// A name of the shader's own, as written: renamed when a GL prelude declares it.
fn own(n: &str) -> String {
    if gl_prelude_name(n) { format!("dil_{n}") } else { n.into() }
}

fn lit(e: &Expr) -> String {
    match e.ty.base {
        Base::Float => gles_float_lit(e.f),
        Base::Int => {
            let v = e.i as i32 as i64;
            if v == -2147483648 {
                "(-2147483647 - 1)".into()
            } else if v < 0 {
                format!("({v})")
            } else {
                v.to_string()
            }
        }
        Base::UInt => format!("{}u", e.i as u32),
        _ => if e.i != 0 { "true" } else { "false" }.into(),
    }
}

struct GlesWriter<'s> {
    sh: &'s Shader,
    fnames: Vec<String>,
    /// emitted as compile-time const
    const_vars: HashSet<VarId>,
    /// module-scope initialisers moved into main()
    hoisted: Vec<String>,
}

impl GlesWriter<'_> {
    /// Whether `e` is a constant expression to GLSL ES 3.00. Built-in calls are counted out --
    /// conservative, and hoisting is always valid.
    fn const_expr(&self, e: &Expr) -> bool {
        match e.kind {
            Ek::Lit => return true,
            Ek::Var => return e.var.is_some_and(|v| self.const_vars.contains(&v)),
            Ek::Unary | Ek::Binary | Ek::Logic | Ek::Cond | Ek::Ctor | Ek::Convert | Ek::Splat | Ek::Swizzle => {}
            _ => return false,
        }
        e.args.iter().all(|a| self.const_expr(a))
    }

    /// The interface by the names the preludes DECLARE (dilc review 2026-10-19).
    fn var_ref(&self, v: &Var) -> String {
        match v.storage {
            Storage::EffectOpacity => "dil_Opacity".into(),
            Storage::EffectU => {
                let mut s = format!("uU[{}].", v.index / 4);
                for k in 0..v.ty.n {
                    s.push(b"xyzw"[(v.index % 4 + k) as usize] as char);
                }
                s
            }
            Storage::Input | Storage::Output => {
                if v.name == "dil_TexCoord0" {
                    "vUV".into()
                } else {
                    v.name.clone()
                }
            }
            Storage::Sampler => {
                if v.binding == 0 {
                    "uTex".into()
                } else {
                    format!("uTex{}", v.binding - 2)
                }
            }
            Storage::Uniform => v.name.clone(),
            _ => own(&v.name),
        }
    }

    fn args(&self, e: &Expr) -> Vec<String> {
        e.args.iter().map(|x| self.rv(x)).collect()
    }

    fn rv(&self, e: &Expr) -> String {
        let a = |i: usize| self.rv(&e.args[i]);
        match e.kind {
            Ek::Lit => lit(e),
            Ek::Var => self.var_ref(&self.sh.vars[e.var.expect("a var")]),
            Ek::Unary => format!("({}{})", e.op, a(0)),
            Ek::Binary | Ek::Logic => format!("({} {} {})", a(0), e.op, a(1)),
            Ek::Assign => {
                let op = if e.op == "=" { "=".to_string() } else { format!("{}=", e.op) };
                format!("({} {op} {})", a(0), a(1))
            }
            Ek::Cond => format!("({} ? {} : {})", a(0), a(1), a(2)),
            Ek::IncDec => {
                if e.prefix {
                    format!("({}{})", e.op, a(0))
                } else {
                    format!("({}{})", a(0), e.op)
                }
            }
            Ek::Comma => format!("({}, {})", a(0), a(1)),
            Ek::Call => format!("{}({})", self.fnames[e.func.expect("a callee")], self.args(e).join(", ")),
            Ek::Ctor | Ek::Convert | Ek::Splat => {
                // An int literal under a float conversion reads better as its float form, as
                // its 32-bit value (dilc review 2026-10-19).
                let x = &e.args[0];
                if e.kind == Ek::Convert && e.ty.base == Base::Float && e.ty.n == 1 && x.kind == Ek::Lit && matches!(x.ty.base, Base::Int | Base::UInt) {
                    return gles_float_lit(if x.ty.base == Base::Int { x.i as i32 as f64 } else { x.i as u32 as f64 });
                }
                format!("{}({})", e.ty.name(), self.args(e).join(", "))
            }
            Ek::Builtin => {
                let v = self.args(e);
                match e.name.as_str() {
                    // the tree's name for two-argument atan
                    "atan2" => format!("atan({})", v.join(", ")),
                    // neither ES 3.00 nor 3.30 core has fma()
                    "fma" => format!("({} * {} + {})", v[0], v[1], v[2]),
                    _ => format!("{}({})", e.name, v.join(", ")),
                }
            }
            Ek::Swizzle => format!("{}.{}", a(0), swz(&e.comps)),
            Ek::Index => format!("{}[{}]", a(0), strip_value(&a(1))),
            Ek::Texture => format!("texture({}, {})", self.var_ref(&self.sh.vars[e.var.expect("a sampler")]), strip_value(&a(0))),
        }
    }

    /// `const` is kept only over a constant-expression initialiser.
    fn decl(&mut self, v: VarId) -> String {
        let var = &self.sh.vars[v];
        let keep_const = var.is_const && var.init.as_ref().is_some_and(|i| self.const_expr(i));
        if keep_const {
            self.const_vars.insert(v);
        }
        let mut s = format!("{}{} {}", if keep_const { "const " } else { "" }, var.ty.name(), own(&var.name));
        if let Some(i) = &var.init {
            s += " = ";
            s += strip_value(&self.rv(i));
        }
        s
    }

    fn body(&mut self, s: &Stmt, ind: usize, o: &mut String) {
        if s.kind == Sk::Block {
            self.stmt(s, ind, o);
            return;
        }
        *o += &pad(ind);
        *o += "{\n";
        self.stmt(s, ind + 1, o);
        *o += &pad(ind);
        *o += "}\n";
    }

    fn cond(&self, s: &Stmt) -> String {
        strip(&self.rv(s.expr.as_ref().expect("a condition"))).to_string()
    }

    fn stmt(&mut self, s: &Stmt, ind: usize, o: &mut String) {
        let p = pad(ind);
        let then = || s.then_s.as_deref().expect("a body");
        match s.kind {
            Sk::Empty => {}
            Sk::Block => {
                *o += &format!("{p}{{\n");
                for c in &s.body {
                    self.stmt(c, ind + 1, o);
                }
                *o += &format!("{p}}}\n");
            }
            Sk::Decl => {
                for &v in &s.vars {
                    let d = self.decl(v);
                    *o += &format!("{p}{d};\n");
                }
            }
            Sk::Expr => *o += &format!("{p}{};\n", self.cond(s)),
            Sk::If => {
                *o += &format!("{p}if ({})\n", self.cond(s));
                self.body(then(), ind, o);
                if let Some(e) = &s.else_s {
                    *o += &format!("{p}else\n");
                    self.body(e, ind, o);
                }
            }
            Sk::For => {
                let mut init = String::new();
                if let Some(i) = &s.init {
                    if i.kind == Sk::Decl {
                        for (k, &v) in i.vars.iter().enumerate() {
                            let d = self.decl(v);
                            // `int i = 0, j = 1`: the type is written once.
                            if k == 0 {
                                init += &d;
                            } else {
                                let skip = if d.starts_with("const ") { 6 } else { 0 };
                                let sp = d[skip..].find(' ').map_or(d.len(), |x| x + skip);
                                init += ", ";
                                init += &d[(sp + 1).min(d.len())..];
                            }
                        }
                    } else if i.kind == Sk::Expr {
                        init = self.cond(i);
                    }
                }
                let c = if s.expr.is_some() { self.cond(s) } else { String::new() };
                let st = s.step.as_ref().map_or(String::new(), |x| strip(&self.rv(x)).to_string());
                *o += &format!("{p}for ({init}; {c}; {st})\n");
                self.body(then(), ind, o);
            }
            Sk::While => {
                *o += &format!("{p}while ({})\n", self.cond(s));
                self.body(then(), ind, o);
            }
            Sk::DoWhile => {
                *o += &format!("{p}do\n");
                self.body(then(), ind, o);
                *o += &format!("{p}while ({});\n", self.cond(s));
            }
            Sk::Return => {
                if s.expr.is_some() {
                    *o += &format!("{p}return {};\n", self.cond(s));
                } else {
                    *o += &format!("{p}return;\n");
                }
            }
            Sk::Break => *o += &format!("{p}break;\n"),
            Sk::Continue => *o += &format!("{p}continue;\n"),
            Sk::Discard => *o += &format!("{p}discard;\n"),
        }
    }

    fn signature(&self, f: FuncId) -> String {
        let fd = &self.sh.funcs[f];
        let ps: Vec<String> = fd
            .params
            .iter()
            .map(|&v| {
                let v = &self.sh.vars[v];
                let mut s = match v.dir {
                    ParamDir::Out => "out ".to_string(),
                    ParamDir::InOut => "inout ".to_string(),
                    ParamDir::In => String::new(),
                };
                s += &v.ty.name();
                if !v.name.is_empty() {
                    s += " ";
                    s += &own(&v.name);
                }
                s
            })
            .collect();
        format!("{} {}({})", fd.ret.name(), self.fnames[f], ps.join(", "))
    }

    fn run(&mut self) -> String {
        let sh = self.sh;
        self.fnames = (0..sh.funcs.len())
            .map(|f| {
                let n = &sh.funcs[f].name;
                if Some(f) != sh.main && (is_builtin_function_name(n) || gl_prelude_name(n)) { format!("dil_{n}") } else { n.clone() }
            })
            .collect();
        let mut o = String::new();

        // The shader's own module-scope variables, in declaration order.
        for &v in &sh.globals {
            let var = &sh.vars[v];
            if var.storage != Storage::Global {
                continue;
            }
            if let Some(i) = &var.init
                && !self.const_expr(i)
            {
                // ES 3.00 wants a constant expression here; run it at the top of main().
                o += &format!("{} {};\n", var.ty.name(), own(&var.name));
                let h = format!("{} = {};", own(&var.name), strip_value(&self.rv(i)));
                self.hoisted.push(h);
                continue;
            }
            let d = self.decl(v);
            o += &format!("{d};\n");
        }

        // Prototypes first: a global initialiser hoisted into main() may call a function
        // whose definition follows main's.
        for f in 0..sh.funcs.len() {
            if Some(f) != sh.main {
                o += &format!("{};\n", self.signature(f));
            }
        }

        for f in 0..sh.funcs.len() {
            let fd = &sh.funcs[f];
            if !fd.defined {
                continue; // a prototype that is never called is fine as is
            }
            o += &format!("{}\n{{\n", self.signature(f));
            if Some(f) == sh.main {
                for h in &self.hoisted {
                    o += &format!("    {h}\n");
                }
            }
            for c in &fd.body.as_ref().expect("a defined body").body {
                self.stmt(c, 1, &mut o);
            }
            o += "}\n";
        }
        o
    }
}

/// The shader re-emitted as GLSL for the GL backend, through the shared front end first.
pub fn glsl_to_gles(glsl: &str, iface: Option<&EffectIface>, vertex: bool) -> Result<String, String> {
    let o = Options { iface, ..Options::default() };
    let checked = parse(glsl, &o, vertex);
    if !checked.ok {
        return Err(checked.error);
    }
    let mut w = GlesWriter { sh: &checked.shader, fnames: Vec::new(), const_vars: HashSet::new(), hoisted: Vec::new() };
    let source = w.run();
    // Debug hook: with DILC_GLES_DUMP=<dir> in the environment, every re-emitted shader is
    // also written there.
    if let Ok(dir) = std::env::var("DILC_GLES_DUMP") {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let n = SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = std::fs::write(format!("{dir}/gles_{n}{}", if vertex { ".vert" } else { ".frag" }), &source);
    }
    Ok(source)
}
