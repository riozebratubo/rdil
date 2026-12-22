//! MSL from the checked GLSL front end (dil_msl.cpp), as spirv.rs builds SPIR-V from it:
//! every conversion and widening is already a node in the tree, so each node is written out
//! as one MSL expression, fully parenthesised.
//!
//! The shape of the output: MSL has no mutable program-scope variables, so what GLSL keeps
//! at module scope -- the inputs, the outputs and the shader's own globals -- is one
//! `Private` struct, made by the entry point and passed by reference (P) to every function,
//! with the uniform struct (U) and each texture + sampler. `out` and `inout` parameters are
//! `thread T&`, through a temporary where GLSL's copy-in/copy-out could tell. Every name the
//! shader chose is kept unless MSL or C++ reserves it, or it would shadow another one.

use super::EffectIface;
use super::ast::*;
use super::parser_stmts::parse;
use crate::sema::cfmt::format_g_prec;
use std::collections::{BTreeSet, HashMap};

/// A member of a built-in's uniform struct, at its std140 offset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MslUniform {
    pub name: String,
    pub offset: u32,
    pub size: u32,
}

/// A translated library.
#[derive(Clone, Debug, Default)]
pub struct MslOut {
    /// the complete MSL library
    pub source: String,
    /// builtin_to_msl(): the uniform struct's members
    pub uniforms: Vec<MslUniform>,
    /// ...and its size in bytes (80 for an effect)
    pub uniform_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MslStage {
    Vertex,
    Fragment,
}

type R<T> = Result<T, String>;

fn bail<T>(line: i32, what: impl AsRef<str>) -> R<T> {
    Err(format!("line {line}: {}", what.as_ref()))
}

/// Words C++ and MSL reserve, MSL's type names, and the metal:: functions a shader's own
/// name would hide or collide with.
const RESERVED: &[&str] = &[
    // C++
    "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "break", "case", "catch", "char", "char16_t", "char32_t", "class", "compl", "const",
    "constexpr", "const_cast", "continue", "decltype", "default", "delete", "do", "double", "dynamic_cast", "else", "enum", "explicit", "export", "extern", "false",
    "float", "for", "friend", "goto", "if", "inline", "int", "long", "mutable", "namespace", "new", "noexcept", "not", "not_eq", "nullptr", "operator", "or",
    "or_eq", "private", "protected", "public", "register", "reinterpret_cast", "return", "short", "signed", "sizeof", "static", "static_assert", "static_cast",
    "struct", "switch", "template", "this", "thread_local", "throw", "true", "try", "typedef", "typeid", "typename", "union", "unsigned", "using", "virtual",
    "void", "volatile", "wchar_t", "while", "xor", "xor_eq", "main", "std", "size_t", "ptrdiff_t", "NULL", "assert",
    // MSL
    "kernel", "vertex", "fragment", "compute", "device", "constant", "thread", "threadgroup", "threadgroup_imageblock", "ray_data", "object_data", "visible",
    "stitchable", "metal", "half", "bfloat", "uchar", "ushort", "uint", "ulong", "bool", "texture1d", "texture1d_array", "texture2d", "texture2d_array",
    "texture2d_ms", "texture3d", "texturecube", "texturecube_array", "depth2d", "depth2d_array", "depthcube", "sampler", "array", "array_ref", "vec", "matrix",
    "packed_vec", "uniform", "atomic", "access", "coord", "filter", "address", "mip_filter", "compare_func", "level", "bias", "gradient2d", "min_lod_clamp",
    "imageblock", "visible_function_table", "intersection_function_table", "acceleration_structure", "patch_control_point", "render_grid", "mesh", "object",
    "INFINITY", "NAN", "MAXFLOAT", "HUGE_VALF", "M_PI_F", "FLT_MAX", "FLT_MIN", "FLT_EPSILON",
    // metal:: functions (beyond GLSL's own names)
    "saturate", "fmod", "fmin", "fmax", "fmin3", "fmax3", "fmedian3", "min3", "max3", "median3", "fabs", "rsqrt", "atan2", "dfdx", "dfdy", "fwidth", "select",
    "all", "any", "sincos", "powr", "exp10", "log10", "copysign", "fdim", "frexp", "ldexp", "ilogb", "modf", "nextafter", "rint", "mad", "clz", "ctz", "popcount",
    "rotate", "extract_bits", "insert_bits", "reverse_bits", "absdiff", "addsat", "subsat", "hadd", "rhadd", "mulhi", "madhi", "madsat", "mul24", "mad24",
    "as_type", "discard_fragment", "distance_squared", "length_squared", "determinant", "transpose", "isordered", "isunordered", "isfinite", "isnormal",
    "signbit", "sinpi", "cospi", "tanpi", "asinpi", "acospi", "atanpi", "atan2pi", "asinh", "acosh", "atanh", "cbrt", "nan", "precise", "fast", "abs",
    "threadgroup_barrier", "simd_sum", "quad_sum", "sample", "read", "write", "gather", "get_width", "get_height", "pack_float_to_unorm4x8",
    // what the emitter itself declares
    "P", "U", "in", "DilEffectIn", "DilEffectU", "DilPrivate", "In", "Out", "Uniforms", "Private", "position", "source_smp",
];

/// Whether `n` would collide in MSL: reserved, dil_ or packed_, or one of MSL's sized types.
fn clashes(n: &str) -> bool {
    if RESERVED.contains(&n) || n.starts_with("dil_") || n.starts_with("packed_") {
        return true;
    }
    const SCALARS: [&str; 12] = ["float", "half", "bfloat", "int", "uint", "bool", "short", "ushort", "char", "uchar", "long", "ulong"];
    let d = |c: u8| (b'1'..=b'4').contains(&c);
    SCALARS.iter().any(|sc| {
        if !n.starts_with(sc) || n.len() <= sc.len() {
            return false;
        }
        let r = &n.as_bytes()[sc.len()..];
        (r.len() == 1 && d(r[0])) || (r.len() == 3 && d(r[0]) && r[1] == b'x' && d(r[2]))
    })
}

/// A name for `want` that is not reserved and not in `taken` (which gets it).
fn take(want: &str, taken: &mut BTreeSet<String>) -> String {
    let mut base = if want.is_empty() { "p".to_string() } else { want.to_string() };
    if clashes(&base) {
        base.push('_');
    }
    let mut n = base.clone();
    let mut k = 1;
    while taken.contains(&n) {
        n = format!("{base}{k}");
        k += 1;
    }
    taken.insert(n.clone());
    n
}

pub fn type_name(t: &Type) -> String {
    if t.mat4 {
        return "float4x4".into();
    }
    let b = match t.base {
        Base::Bool => "bool",
        Base::Int => "int",
        Base::UInt => "uint",
        Base::Float => "float",
        _ => "void",
    };
    if t.n == 1 { b.into() } else { format!("{b}{}", t.n) }
}

/// `t` with every component zero.
fn zero(t: &Type) -> String {
    let z = match t.base {
        Base::Float => "0.0",
        Base::UInt => "0u",
        Base::Bool => "false",
        _ => "0",
    };
    if t.mat4 || t.n > 1 { format!("{}({z})", type_name(t)) } else { z.into() }
}

fn float_lit(v: f64) -> String {
    let f = v as f32;
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "(-INFINITY)" } else { "INFINITY" }.into();
    }
    // The shortest form that reads back as the same float.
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

const PRELUDE: &str = concat!(
    "#include <metal_stdlib>\n",
    "using namespace metal;\n",
    "#ifndef DIL_MSL_PRELUDE\n",
    "#define DIL_MSL_PRELUDE\n",
    "// GLSL's mod is x - y * floor(x / y); MSL's fmod truncates instead. Overloads,\n",
    "// not a template, so a literal argument converts.\n",
    "inline float  dil_mod(float x, float y)   { return x - y * floor(x / y); }\n",
    "inline float2 dil_mod(float2 x, float2 y) { return x - y * floor(x / y); }\n",
    "inline float3 dil_mod(float3 x, float3 y) { return x - y * floor(x / y); }\n",
    "inline float4 dil_mod(float4 x, float4 y) { return x - y * floor(x / y); }\n",
    "// sign() of an int (MSL's sign takes floats).\n",
    "inline int  dil_isign(int x)  { return int(x > 0) - int(x < 0); }\n",
    "inline int2 dil_isign(int2 x) { return int2(x > 0) - int2(x < 0); }\n",
    "inline int3 dil_isign(int3 x) { return int3(x > 0) - int3(x < 0); }\n",
    "inline int4 dil_isign(int4 x) { return int4(x > 0) - int4(x < 0); }\n",
    "// faceforward() of a float (MSL's takes vectors).\n",
    "inline float dil_faceforward(float n, float i, float nref) { return i * nref < 0.0 ? n : -n; }\n",
    "// normalize() of a float (MSL's takes vectors).\n",
    "inline float dil_normalize(float x) { return x / abs(x); }\n",
    "#endif\n",
);

fn swz(comps: &[i32]) -> String {
    comps.iter().map(|&c| b"xyzw"[c as usize] as char).collect()
}

fn pad(ind: usize) -> String {
    " ".repeat(ind * 4)
}

fn align_up(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// The emitter's state for one shader (dilc's Gen).
struct Gen<'s> {
    sh: &'s Shader,
    /// the ShaderEffect interface (not a built-in's)
    effect: bool,
    stage: MslStage,
    /// the entry point's name
    entry: String,
    /// the namespace around everything but the entry ("" for none)
    ns: String,
    t_in: String,
    t_out: String,
    t_u: String,
    t_p: String,
    /// the bare name: a local's, a member's, a sampler's
    names: HashMap<VarId, String>,
    fnames: HashMap<FuncId, String>,
    env_decl: Vec<String>,
    env_args: Vec<String>,
    uniforms: Vec<MslUniform>,
    usize: u32,
    /// the loose uniforms, in order
    loose: Vec<VarId>,
    samplers: Vec<VarId>,
    // The function being written.
    temps: Vec<String>,
    temp_serial: i32,
}

/// What dilc's `names.at()` threw on a missing key, caught as "internal".
fn internal_at<T>() -> R<T> {
    Err("internal: the MSL emitter failed (invalid map<K, T> key); please report it".into())
}

impl Gen<'_> {
    fn qual(&self, t: &str) -> String {
        if self.ns.is_empty() { t.into() } else { format!("{}::{t}", self.ns) }
    }

    fn name(&self, v: VarId) -> R<String> {
        self.names.get(&v).cloned().map_or_else(internal_at, Ok)
    }

    fn ref_(&self, v: VarId) -> R<String> {
        let var = &self.sh.vars[v];
        Ok(match var.storage {
            Storage::Local | Storage::Param => self.name(v)?,
            Storage::Global | Storage::Input | Storage::Output => format!("P.{}", self.name(v)?),
            Storage::Uniform => {
                // A vec3 is a packed_float3 in the struct (std140's place for it).
                if !var.ty.mat4 && var.ty.n == 3 {
                    format!("{}(U.{})", type_name(&var.ty), self.name(v)?)
                } else {
                    format!("U.{}", self.name(v)?)
                }
            }
            Storage::EffectU => {
                // n floats of one vec4 of the block, from the offset.
                let mut s = format!("U.u[{}].", var.index / 4);
                for k in 0..var.ty.n {
                    s.push(b"xyzw"[(var.index % 4 + k) as usize] as char);
                }
                s
            }
            Storage::EffectOpacity => "U.dil_Opacity".into(),
            Storage::Sampler => return bail(var.line, format!("internal: `{}` used as a value", var.name)),
        })
    }

    fn temp(&mut self, t: &Type, kind: &str) -> String {
        let n = format!("dil_{kind}{}", self.temp_serial);
        self.temp_serial += 1;
        self.temps.push(format!("{} {n};", type_name(t)));
        n
    }

    fn builtin(&mut self, e: &Expr) -> R<String> {
        let nm = e.name.as_str();
        // modf(x, out i): through a temporary, as call() passes an `out` argument (dilc
        // review 2026-10-19).
        if nm == "modf" {
            let x = self.rv(&e.args[0])?;
            let lv = self.rv(&e.args[1])?;
            let t = self.temp(&e.ty, "t");
            let r = self.temp(&e.ty, "r");
            return Ok(format!("({r} = modf({}, {t}), {lv} = {t}, {r})", strip_value(&x)));
        }
        let mut a = Vec::new();
        for x in &e.args {
            a.push(self.rv(x)?);
        }
        let at = e.args[0].ty;
        let list = a.join(", ");
        let renamed = match nm {
            "inversesqrt" => Some("rsqrt"),
            "dFdx" => Some("dfdx"),
            "dFdy" => Some("dfdy"),
            "mod" => Some("dil_mod"),
            // dilc review 2026-10-19
            "roundEven" => Some("rint"),
            _ => None,
        };
        if let Some(r) = renamed {
            return Ok(format!("{r}({list})"));
        }
        // The bit casts.
        if matches!(nm, "floatBitsToInt" | "floatBitsToUint" | "intBitsToFloat" | "uintBitsToFloat") {
            return Ok(format!("as_type<{}>({})", type_name(&e.ty), strip_value(&a[0])));
        }
        // normalize() of a float (MSL's takes vectors): x / |x|, as GLSL's.
        if nm == "normalize" && at.n == 1 {
            return Ok(format!("dil_normalize({})", a[0]));
        }
        if nm == "radians" {
            return Ok(format!("({} * 0.0174532925)", a[0]));
        }
        if nm == "degrees" {
            return Ok(format!("({} * 57.2957795)", a[0]));
        }
        if nm == "sign" && at.base != Base::Float {
            return Ok(format!("dil_isign({})", a[0]));
        }
        if at.n == 1 {
            // MSL's geometric functions take vectors.
            match nm {
                "length" => return Ok(format!("abs({})", a[0])),
                "distance" => return Ok(format!("abs({} - {})", a[0], a[1])),
                "dot" => return Ok(format!("({} * {})", a[0], a[1])),
                "faceforward" => return Ok(format!("dil_faceforward({list})")),
                _ => {}
            }
        }
        Ok(format!("{nm}({list})"))
    }

    fn ctor(&mut self, e: &Expr) -> R<String> {
        let t = &e.ty;
        let tn = type_name(t);
        if t.is_scalar() {
            return Ok(format!("{tn}({})", self.rv(&e.args[0])?));
        }
        if e.args.len() == 1 {
            let a = &e.args[0];
            let mut s = self.rv(a)?;
            if a.ty.n > t.n {
                // vec3(v4): the first components
                s += &format!(".{}", &"xyzw"[..t.n as usize]);
            } else if a.ty.n == 1 && a.ty.base != t.base {
                s = format!("{}({s})", type_name(&a.ty.with_base(t.base)));
            }
            return Ok(format!("{tn}({s})"));
        }
        let mut parts = Vec::new();
        for a in &e.args {
            let mut s = self.rv(a)?;
            if a.ty.base != t.base {
                s = format!("{}({s})", type_name(&a.ty.with_base(t.base)));
            }
            parts.push(s);
        }
        Ok(format!("{tn}({})", parts.join(", ")))
    }

    fn call(&mut self, e: &Expr) -> R<String> {
        let fid = e.func.expect("a callee");
        let f = &self.sh.funcs[fid];
        let (mut args, mut before, mut after) = (Vec::new(), Vec::new(), Vec::new());
        for (i, a) in e.args.iter().enumerate() {
            let pv = &self.sh.vars[f.params[i]];
            if pv.dir == ParamDir::In {
                args.push(self.rv(a)?);
                continue;
            }
            // A local or a parameter, passed once, can be the reference itself.
            let var_of = |x: &Expr| if x.kind == Ek::Var { x.var } else { None };
            let local = var_of(a).is_some_and(|v| matches!(self.sh.vars[v].storage, Storage::Local | Storage::Param));
            let direct = local && !e.args.iter().enumerate().any(|(j, b)| j != i && self.sh.vars[f.params[j]].dir != ParamDir::In && b.kind == Ek::Var && b.var == a.var);
            let lv = self.rv(a)?;
            if direct {
                args.push(lv);
                continue;
            }
            let pty = pv.ty;
            let pdir = pv.dir;
            let t = self.temp(&pty, "t");
            if pdir == ParamDir::InOut {
                before.push(format!("{t} = {lv}"));
            }
            after.push(format!("{lv} = {t}"));
            args.push(t);
        }
        let mut env = args;
        env.extend(self.env_args.iter().cloned());
        let fname = self.fnames.get(&fid).cloned().map_or_else(internal_at, Ok)?;
        let mut c = format!("{fname}({})", env.join(", "));
        if after.is_empty() {
            return Ok(c);
        }
        let mut seq = before;
        let mut result = String::new();
        let ret = self.sh.funcs[fid].ret;
        if !ret.is_void() {
            result = self.temp(&ret, "r");
            c = format!("{result} = {c}");
        }
        seq.push(c);
        seq.extend(after);
        if !result.is_empty() {
            seq.push(result);
        }
        Ok(format!("({})", seq.join(", ")))
    }

    fn rv(&mut self, e: &Expr) -> R<String> {
        Ok(match e.kind {
            Ek::Lit => match e.ty.base {
                Base::Float => float_lit(e.f),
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
            },
            Ek::Var => self.ref_(e.var.expect("a var"))?,
            Ek::Unary => format!("({}{})", e.op, self.rv(&e.args[0])?),
            Ek::Binary => {
                let (a, b) = (self.rv(&e.args[0])?, self.rv(&e.args[1])?);
                // GLSL compares whole vectors; MSL compares per component.
                if e.args[0].ty.is_vector() && (e.op == "==" || e.op == "!=") {
                    format!("{}{a} {} {b})", if e.op == "==" { "all(" } else { "any(" }, e.op)
                } else {
                    format!("({a} {} {b})", e.op)
                }
            }
            Ek::Logic => format!("({} {} {})", self.rv(&e.args[0])?, e.op, self.rv(&e.args[1])?),
            Ek::Assign => {
                let op = if e.op == "=" { "=".to_string() } else { format!("{}=", e.op) };
                format!("({} {op} {})", self.rv(&e.args[0])?, self.rv(&e.args[1])?)
            }
            Ek::Cond => format!("({} ? {} : {})", self.rv(&e.args[0])?, self.rv(&e.args[1])?, self.rv(&e.args[2])?),
            Ek::IncDec => {
                let x = self.rv(&e.args[0])?;
                if e.prefix { format!("({}{x})", e.op) } else { format!("({x}{})", e.op) }
            }
            Ek::Comma => format!("({}, {})", self.rv(&e.args[0])?, self.rv(&e.args[1])?),
            Ek::Call => self.call(e)?,
            Ek::Ctor => self.ctor(e)?,
            Ek::Builtin => self.builtin(e)?,
            Ek::Convert | Ek::Splat => format!("{}({})", type_name(&e.ty), self.rv(&e.args[0])?),
            Ek::Swizzle => {
                // v.zyx.x is v.x: one swizzle, which MSL can also assign through.
                let mut comps = e.comps.clone();
                let mut base = &e.args[0];
                while base.kind == Ek::Swizzle {
                    for c in comps.iter_mut() {
                        *c = base.comps[*c as usize];
                    }
                    base = &base.args[0];
                }
                let b = self.rv(base)?;
                if base.ty.n == 1 {
                    // a scalar's .x / .xx
                    if comps.len() == 1 { b } else { format!("{}({b})", type_name(&e.ty)) }
                } else {
                    format!("{b}.{}", swz(&comps))
                }
            }
            Ek::Index => {
                let (a, i) = (self.rv(&e.args[0])?, self.rv(&e.args[1])?);
                format!("{a}[{}]", strip_value(&i))
            }
            Ek::Texture => {
                let t = self.name(e.var.expect("a sampler"))?;
                // Explicit LOD 0, as the HLSL and SPIR-V emitters read it.
                let uv = self.rv(&e.args[0])?;
                format!("{t}.sample({t}_smp, {}, level(0.0))", strip_value(&uv))
            }
        })
    }

    // ---- statements ----

    fn decl(&mut self, v: VarId) -> R<String> {
        let var = &self.sh.vars[v];
        let mut s = format!("{}{} {}", if var.is_const { "const " } else { "" }, type_name(&var.ty), self.name(v)?);
        if let Some(i) = &var.init {
            let x = self.rv(i)?;
            s += &format!(" = {}", strip_value(&x));
        }
        Ok(s)
    }

    fn body(&mut self, s: &Stmt, ind: usize, o: &mut String) -> R<()> {
        if s.kind == Sk::Block {
            return self.stmt(s, ind, o);
        }
        *o += &format!("{}{{\n", pad(ind));
        self.stmt(s, ind + 1, o)?;
        *o += &format!("{}}}\n", pad(ind));
        Ok(())
    }

    fn cond(&mut self, e: &Option<Box<Expr>>) -> R<String> {
        Ok(strip(&self.rv(e.as_ref().expect("an expression"))?).to_string())
    }

    fn stmt(&mut self, s: &Stmt, ind: usize, o: &mut String) -> R<()> {
        let p = pad(ind);
        let then = || s.then_s.as_deref().expect("a body");
        match s.kind {
            Sk::Empty => {}
            Sk::Block => {
                *o += &format!("{p}{{\n");
                for c in &s.body {
                    self.stmt(c, ind + 1, o)?;
                }
                *o += &format!("{p}}}\n");
            }
            Sk::Decl => {
                for &v in &s.vars {
                    let d = self.decl(v)?;
                    *o += &format!("{p}{d};\n");
                }
            }
            Sk::Expr => {
                let x = self.cond(&s.expr)?;
                *o += &format!("{p}{x};\n");
            }
            Sk::If => {
                let c = self.cond(&s.expr)?;
                *o += &format!("{p}if ({c})\n");
                self.body(then(), ind, o)?;
                if let Some(e) = &s.else_s {
                    *o += &format!("{p}else\n");
                    self.body(e, ind, o)?;
                }
            }
            Sk::For => {
                let mut init = String::new();
                if let Some(i) = &s.init {
                    if i.kind == Sk::Decl {
                        for (k, &v) in i.vars.iter().enumerate() {
                            let d = self.decl(v)?;
                            // `int i = 0, j = 1`: the type is written once.
                            if k == 0 {
                                init += &d;
                            } else {
                                let skip = if self.sh.vars[v].is_const { 6 } else { 0 };
                                let sp = d[skip..].find(' ').map_or(d.len(), |x| x + skip);
                                init += ", ";
                                init += &d[(sp + 1).min(d.len())..];
                            }
                        }
                    } else if i.kind == Sk::Expr {
                        init = self.cond(&i.expr)?;
                    }
                }
                let c = if s.expr.is_some() { self.cond(&s.expr)? } else { String::new() };
                let st = if s.step.is_some() { self.cond(&s.step)? } else { String::new() };
                *o += &format!("{p}for ({init}; {c}; {st})\n");
                self.body(then(), ind, o)?;
            }
            Sk::While => {
                let c = self.cond(&s.expr)?;
                *o += &format!("{p}while ({c})\n");
                self.body(then(), ind, o)?;
            }
            Sk::DoWhile => {
                *o += &format!("{p}do\n");
                self.body(then(), ind, o)?;
                let c = self.cond(&s.expr)?;
                *o += &format!("{p}while ({c});\n");
            }
            Sk::Return => {
                if s.expr.is_some() {
                    let c = self.cond(&s.expr)?;
                    *o += &format!("{p}return {c};\n");
                } else {
                    *o += &format!("{p}return;\n");
                }
            }
            Sk::Break => *o += &format!("{p}break;\n"),
            Sk::Continue => *o += &format!("{p}continue;\n"),
            Sk::Discard => {
                if self.stage != MslStage::Fragment {
                    return bail(s.line, "`discard` is for fragment shaders");
                }
                *o += &format!("{p}discard_fragment();\n");
            }
        }
        Ok(())
    }

    // ---- functions ----

    fn signature(&self, f: FuncId) -> R<String> {
        let fd = &self.sh.funcs[f];
        let mut ps = Vec::new();
        for &v in &fd.params {
            let var = &self.sh.vars[v];
            let t = type_name(&var.ty);
            let n = if var.name.is_empty() { String::new() } else { format!(" {}", self.name(v)?) };
            ps.push(if var.dir == ParamDir::In { format!("{t}{n}") } else { format!("thread {t}&{n}") });
        }
        ps.extend(self.env_decl.iter().cloned());
        let fname = self.fnames.get(&f).cloned().map_or_else(internal_at, Ok)?;
        Ok(format!("{} {fname}({})", type_name(&fd.ret), ps.join(", ")))
    }

    /// The function's text, with the temporaries its calls needed at the top.
    fn function(&mut self, sig: &str, inner: &str) -> String {
        let mut o = format!("{sig}\n{{\n");
        for t in &self.temps {
            o += &format!("    {t}\n");
        }
        o += inner;
        o += "}\n";
        self.temps.clear();
        o
    }

    // ---- the library ----

    fn name_everything(&mut self) -> R<()> {
        let (mut members, mut umembers) = (BTreeSet::new(), BTreeSet::new());
        for &v in &self.sh.globals {
            let var = &self.sh.vars[v];
            match var.storage {
                Storage::Global | Storage::Input | Storage::Output => {
                    let n = take(&var.name, &mut members);
                    self.names.insert(v, n);
                }
                Storage::Uniform => {
                    if var.ty.base == Base::Bool {
                        return bail(var.line, "a `uniform` cannot be a bool");
                    }
                    let n = take(&var.name, &mut umembers);
                    self.names.insert(v, n);
                    self.loose.push(v);
                }
                Storage::Sampler => self.samplers.push(v),
                _ => {}
            }
        }
        // What every function receives after its own parameters.
        let mut env = BTreeSet::new();
        self.env_decl.push(format!("thread {}& P", self.t_p));
        self.env_args.push("P".into());
        if self.effect || !self.loose.is_empty() {
            self.env_decl.push(format!("constant {}& U", self.t_u));
            self.env_args.push("U".into());
        }
        for v in self.samplers.clone() {
            // The effect's `source` keeps its name; a built-in's sampler gets one whose
            // _smp is free too.
            let mut n = "source".to_string();
            let var = &self.sh.vars[v];
            if self.effect && var.binding == 0 {
                env.insert(n.clone());
            } else {
                n = take(&var.name, &mut env);
                while env.contains(&format!("{n}_smp")) || clashes(&format!("{n}_smp")) {
                    n = take(&var.name, &mut env);
                }
            }
            env.insert(format!("{n}_smp"));
            self.names.insert(v, n.clone());
            self.env_decl.push(format!("texture2d<float> {n}"));
            self.env_decl.push(format!("sampler {n}_smp"));
            self.env_args.push(n.clone());
            self.env_args.push(format!("{n}_smp"));
        }
        let mut fn_taken = env;
        fn_taken.insert("dil_run".into());
        for f in 0..self.sh.funcs.len() {
            let n = if Some(f) == self.sh.main { "dil_shader_main".to_string() } else { take(&self.sh.funcs[f].name, &mut fn_taken) };
            self.fnames.insert(f, n);
        }
        // Locals and parameters: unique within their function, and never one of the names
        // above.
        for f in &self.sh.funcs {
            let mut taken = fn_taken.clone();
            for &v in &f.params {
                if !self.sh.vars[v].name.is_empty() {
                    let n = take(&self.sh.vars[v].name, &mut taken);
                    self.names.insert(v, n);
                }
            }
            for &v in &f.locals {
                let n = take(&self.sh.vars[v].name, &mut taken);
                self.names.insert(v, n);
            }
        }
        Ok(())
    }

    fn uniform_struct(&mut self) -> R<String> {
        let mut o = format!("struct {}\n{{\n", self.t_u);
        if self.effect {
            self.usize = 80;
            return Ok(o + "    float4 u[4];          // u0..u7, or the shader's own\n    float  dil_Opacity;\n};\n");
        }
        // std140's offsets, written out.
        let mut off: u32 = 0;
        let mut pads = 0;
        let pad_to = |o: &mut String, off: &mut u32, pads: &mut i32, to: u32| {
            if to > *off {
                *o += &format!("    float dil_pad{}[{}];\n", *pads, (to - *off) / 4);
                *pads += 1;
            }
            *off = to;
        };
        for v in self.loose.clone() {
            let t = self.sh.vars[v].ty;
            let (mut al, mut size) = (4u32, 4u32);
            let mut tn = type_name(&t);
            if t.mat4 {
                al = 16;
                size = 64;
            } else if t.n == 2 {
                al = 8;
                size = 8;
            } else if t.n == 3 {
                al = 16;
                size = 12;
                tn = format!("packed_{tn}");
            } else if t.n == 4 {
                al = 16;
                size = 16;
            }
            let to = align_up(off, al);
            pad_to(&mut o, &mut off, &mut pads, to);
            o += &format!("    {tn} {};   // offset {off}\n", self.name(v)?);
            self.uniforms.push(MslUniform { name: self.sh.vars[v].name.clone(), offset: off, size });
            off += size;
        }
        self.usize = align_up(off, 16);
        pad_to(&mut o, &mut off, &mut pads, self.usize);
        Ok(o + "};\n")
    }

    fn flat(t: &Type) -> &'static str {
        if t.base == Base::Float { "" } else { " [[flat]]" }
    }

    fn run(&mut self) -> R<String> {
        self.t_in = if self.effect { "DilEffectIn" } else { "In" }.into();
        self.t_out = "Out".into();
        self.t_u = if self.effect { "DilEffectU" } else { "Uniforms" }.into();
        self.t_p = if self.effect { "DilPrivate" } else { "Private" }.into();
        self.name_everything()?;
        let sh = self.sh;
        let ins: Vec<VarId> = sh.globals.iter().copied().filter(|&v| sh.vars[v].storage == Storage::Input).collect();
        let outs: Vec<VarId> = sh.globals.iter().copied().filter(|&v| sh.vars[v].storage == Storage::Output).collect();
        let globals: Vec<VarId> = sh.globals.iter().copied().filter(|&v| sh.vars[v].storage == Storage::Global).collect();
        let vertex = self.stage == MslStage::Vertex;
        // A fragment shader with one output returns it; otherwise an Out struct.
        let out_struct = vertex || outs.len() != 1;

        let mut o = String::from(PRELUDE);
        o.push('\n');
        if !self.ns.is_empty() {
            o += &format!("namespace {} {{\n\n", self.ns);
        }
        // The stage interface.
        if self.effect {
            o += "struct DilEffectIn\n{\n    float4 position [[position]];\n    float2 dil_TexCoord0 [[user(locn0)]];\n};\n";
        } else if !ins.is_empty() {
            o += "struct In\n{\n";
            for &v in &ins {
                let var = &sh.vars[v];
                let at = if vertex { format!(" [[attribute({})]]", var.location) } else { format!(" [[user(locn{})]]{}", var.location, Self::flat(&var.ty)) };
                o += &format!("    {} {}{at};\n", type_name(&var.ty), self.name(v)?);
            }
            o += "};\n";
        }
        if out_struct {
            o += "struct Out\n{\n";
            for &v in &outs {
                let var = &sh.vars[v];
                // Interpolation qualifiers belong on the FRAGMENT's stage_in (dilc review
                // 2026-10-18).
                let at = if var.position {
                    " [[position]]".to_string()
                } else if vertex {
                    format!(" [[user(locn{})]]", var.location)
                } else {
                    format!(" [[color({})]]", var.location)
                };
                o += &format!("    {} {}{at};\n", type_name(&var.ty), self.name(v)?);
            }
            o += "};\n";
        }
        if self.effect || !self.loose.is_empty() {
            o += &self.uniform_struct()?;
        }
        // What GLSL keeps at module scope.
        o += &format!("struct {}\n{{\n", self.t_p);
        for &v in ins.iter().chain(&outs).chain(&globals) {
            o += &format!("    {} {};\n", type_name(&sh.vars[v].ty), self.name(v)?);
        }
        if ins.is_empty() && outs.is_empty() && globals.is_empty() {
            o += "    int dil_unused;\n";
        }
        o += "};\n\n";
        // The shader's functions, declared first.
        for (f, fd) in sh.funcs.iter().enumerate() {
            if fd.defined {
                o += &format!("{};\n", self.signature(f)?);
            }
        }
        o.push('\n');
        for (f, fd) in sh.funcs.iter().enumerate() {
            // A prototype nothing calls: nothing to write.
            if !fd.defined {
                continue;
            }
            let mut inner = String::new();
            for c in &fd.body.as_ref().expect("a defined body").body {
                self.stmt(c, 1, &mut inner)?;
            }
            let sig = self.signature(f)?;
            o += &self.function(&sig, &inner);
            o.push('\n');
        }
        // dil_run: the outputs zeroed, the globals initialised, main().
        {
            let mut inner = String::new();
            for &v in &outs {
                inner += &format!("    P.{} = {};\n", self.name(v)?, zero(&sh.vars[v].ty));
            }
            for &v in &globals {
                if let Some(i) = &sh.vars[v].init {
                    let x = self.rv(i)?;
                    inner += &format!("    P.{} = {};\n", self.name(v)?, strip_value(&x));
                }
            }
            inner += &format!("    dil_shader_main({});\n", self.env_args.join(", "));
            let sig = format!("void dil_run({})", self.env_decl.join(", "));
            o += &self.function(&sig, &inner);
        }
        if !self.ns.is_empty() {
            o += &format!("\n}} // namespace {}\n", self.ns);
        }
        // The entry point.
        let mut ps = Vec::new();
        if self.effect || !ins.is_empty() {
            ps.push(format!("{} in [[stage_in]]", self.qual(&self.t_in)));
        }
        if self.effect {
            ps.push("texture2d<float> source [[texture(0)]]".into());
            ps.push("sampler source_smp [[sampler(0)]]".into());
            ps.push(format!("constant {}& U [[buffer(0)]]", self.qual(&self.t_u)));
            // The shader's own samplers: slot k at 2 + k, as Vulkan's bindings.
            for &v in &self.samplers {
                let b = sh.vars[v].binding;
                if b != 0 {
                    let n = self.name(v)?;
                    ps.push(format!("texture2d<float> {n} [[texture({b})]]"));
                    ps.push(format!("sampler {n}_smp [[sampler({b})]]"));
                }
            }
        } else {
            if !self.loose.is_empty() {
                ps.push(format!("constant {}& U [[buffer({})]]", self.qual(&self.t_u), if vertex { "1" } else { "0" }));
            }
            for &v in &self.samplers {
                let b = sh.vars[v].binding;
                let n = self.name(v)?;
                ps.push(format!("texture2d<float> {n} [[texture({b})]]"));
                ps.push(format!("sampler {n}_smp [[sampler({b})]]"));
            }
        }
        let ret = if out_struct { self.qual(&self.t_out) } else { type_name(&sh.vars[outs[0]].ty) };
        o += &format!("\n{}{ret} {}({})\n{{\n", if vertex { "vertex " } else { "fragment " }, self.entry, ps.join(", "));
        o += &format!("    {} P;\n", self.qual(&self.t_p));
        for &v in &ins {
            let n = self.name(v)?;
            o += &format!("    P.{n} = in.{n};\n");
        }
        o += &format!("    {}({});\n", self.qual("dil_run"), self.env_args.join(", "));
        if out_struct {
            o += &format!("    {} dil_out;\n", self.qual(&self.t_out));
            for &v in &outs {
                let n = self.name(v)?;
                o += &format!("    dil_out.{n} = P.{n};\n");
            }
            o += "    return dil_out;\n";
        } else {
            o += &format!("    return P.{};\n", self.name(outs[0])?);
        }
        o += "}\n";
        Ok(o)
    }
}

fn translate(glsl: &str, builtin: bool, stage: MslStage, entry: &str, ns: &str, iface: Option<&EffectIface>) -> R<MslOut> {
    let opt = Options { builtin, iface, ..Options::default() };
    let pr = parse(glsl, &opt, stage == MslStage::Vertex);
    if !pr.ok {
        return Err(pr.error);
    }
    let mut g = Gen {
        sh: &pr.shader,
        effect: !builtin,
        stage,
        entry: entry.into(),
        ns: ns.into(),
        t_in: String::new(),
        t_out: String::new(),
        t_u: String::new(),
        t_p: String::new(),
        names: HashMap::new(),
        fnames: HashMap::new(),
        env_decl: Vec::new(),
        env_args: Vec::new(),
        uniforms: Vec::new(),
        usize: 0,
        loose: Vec::new(),
        samplers: Vec::new(),
        temps: Vec::new(),
        temp_serial: 0,
    };
    let source = g.run()?;
    Ok(MslOut { source, uniforms: g.uniforms, uniform_size: g.usize })
}

/// "line N: ..." with N reduced by the wrapper lines the caller prepended (dilc review pass
/// 2, 2026-10-18).
fn shift_error_line(err: &mut String, offset: i32) {
    if offset <= 0 || !err.starts_with("line ") {
        return;
    }
    let digits: String = err[5..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(ln) = digits.parse::<i64>() else { return };
    let rest = &err[5 + digits.len()..];
    if !rest.starts_with(':') || ln <= offset as i64 {
        return;
    }
    *err = format!("line {}{rest}", ln - offset as i64);
}

/// A ShaderEffect fragment as an MSL library, entry `dil_effect`.
pub fn glsl_to_msl(glsl: &str, iface: Option<&EffectIface>) -> R<MslOut> {
    translate(glsl, false, MslStage::Fragment, "dil_effect", "", iface)
}

/// One of DIL's own built-in shaders, entry `dil_<name>` in namespace `dil_<name>_ns`.
pub fn builtin_to_msl(glsl: &str, stage: MslStage, name: &str, line_offset: i32) -> R<MslOut> {
    translate(glsl, true, stage, &format!("dil_{name}"), &format!("dil_{name}_ns"), None).map_err(|mut e| {
        shift_error_line(&mut e, line_offset);
        e
    })
}

/// A ShaderEffect fragment under a built-in's name.
pub fn effect_builtin_to_msl(glsl: &str, name: &str) -> R<MslOut> {
    translate(glsl, false, MslStage::Fragment, &format!("dil_{name}"), &format!("dil_{name}_ns"), None)
}
