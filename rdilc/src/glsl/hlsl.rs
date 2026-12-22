//! dilc's GLSL -> HLSL translator for ShaderEffect (dil_hlsl.cpp).
//!
//! A `ShaderEffect { fragment { ... } }` body is GLSL ES. The Direct3D 11 backend has no
//! GLSL, so on a Windows build the body is translated to HLSL and fxc compiles it, checked
//! first by the shared front end (parser*.rs) so what is outside the subset is said in the
//! same words for every backend. The rewrite itself is token-based, on the source's bytes,
//! with the tree's facts (TokenFact, TokenWrap, VecCompare, DoLoopRange) telling it what
//! only a tree can see.

use super::EffectIface;
use super::ast::*;
use super::gles::is_builtin_function_name;
use super::parser_stmts::parse;
use super::{T, Tk, tokenize};
use crate::loader::{source_bytes, source_text};
use std::collections::{BTreeMap, HashSet};

/// GLSL's type names in HLSL.
fn rename(w: &[u8]) -> Option<&'static str> {
    Some(match w {
        b"vec2" => "float2",
        b"vec3" => "float3",
        b"vec4" => "float4",
        b"ivec2" => "int2",
        b"ivec3" => "int3",
        b"ivec4" => "int4",
        b"uvec2" => "uint2",
        b"uvec3" => "uint3",
        b"uvec4" => "uint4",
        b"bvec2" => "bool2",
        b"bvec3" => "bool3",
        b"bvec4" => "bool4",
        _ => return None,
    })
}

/// A call of a built-in, by what the tree resolved it to: the HLSL intrinsic or prelude
/// helper. Keyed by the CALL, not by the word (dilc review 2026-10-19).
fn hlsl_builtin(f: &TokenFact) -> String {
    // HLSL's sign() returns an int: the float overloads go through a helper.
    if f.name == "sign" && f.arg.base == Base::Float {
        return "dil_sign".into();
    }
    // normalize() of a float: valid GLSL, x / |x|.
    if f.name == "normalize" && f.arg.n == 1 {
        return "dil_normalize".into();
    }
    match f.name.as_str() {
        "mix" => "lerp",
        "fract" => "frac",
        "mod" => "dil_mod",
        "inversesqrt" => "rsqrt",
        "dFdx" => "ddx",
        "dFdy" => "ddy",
        // fxc's fma() needs SM 5 and doubles; mad() is the SM 4 spelling (dilc review
        // 2026-10-18).
        "fma" => "mad",
        // fxc folds round() of a constant with halves away from zero (review 2026-11-12e).
        "roundEven" => "dil_roundeven",
        // fxc loses a product of step()s made in a loop it unrolls (review 2026-11-12e).
        "step" => "dil_step",
        "floatBitsToInt" => "asint",
        "floatBitsToUint" => "asuint",
        "intBitsToFloat" | "uintBitsToFloat" => "asfloat",
        "asinh" => "dil_asinh",
        "acosh" => "dil_acosh",
        "atanh" => "dil_atanh",
        other => other,
    }
    .into()
}

/// HLSL's sized type names (float4, int2x3, min16float2, ...): an identifier spelled like
/// one is refused by fxc where GLSL takes it (X3005).
fn hlsl_sized_type(n: &[u8]) -> bool {
    const SCALARS: [&str; 12] = ["float", "half", "double", "int", "uint", "bool", "dword", "min16float", "min10float", "min16int", "min12int", "min16uint"];
    let d = |c: u8| (b'1'..=b'4').contains(&c);
    SCALARS.iter().any(|sc| {
        let k = sc.len();
        if n.len() <= k || &n[..k] != sc.as_bytes() {
            return false;
        }
        let rest = &n[k..];
        (rest.len() == 1 && d(rest[0])) || (rest.len() == 3 && d(rest[0]) && rest[1] == b'x' && d(rest[2]))
    })
}

/// Precision qualifiers mean nothing in HLSL.
fn dropped(w: &[u8]) -> bool {
    matches!(w, b"lowp" | b"mediump" | b"highp")
}

/// Names HLSL reserves that GLSL lets a shader use for its own things.
const HLSL_RESERVED: &[&str] = &[
    "sample",
    "half",
    "linear",
    "centroid",
    "point",
    "line",
    "triangle",
    "vector",
    "matrix",
    "sampler",
    "string",
    "interface",
    "shared",
    "groupshared",
    "precise",
    "register",
    "packoffset",
    "row_major",
    "column_major",
    "dword",
    "snorm",
    "unorm",
    "volatile",
    "typedef",
    "technique",
    "pass",
    "export",
    "extern",
    "namespace",
    "class",
    "template",
    "this",
    "new",
    "delete",
    "cbuffer",
    "tbuffer",
    "buffer",
    "inline",
    "target",
    "nointerpolation",
    "noperspective",
    "texture",
    "Texture2D",
    "SamplerState",
    "float2x2",
    "float3x3",
    "float4x4",
    "asm",
    "compile",
    "decl",
    "double",
    "auto",
    "frac",
    "lerp",
    "rsqrt",
    "saturate",
    "ddx",
    "ddy",
    "fmod",
    "atan2",
    "mul",
    "transpose",
    "determinant",
    "static",
    // fxc refuses these as names too (hlsl_keyword_sweep.py, dilc review 2026-10-19)
    "AppendStructuredBuffer",
    "asm_fragment",
    "BlendState",
    "Buffer",
    "ByteAddressBuffer",
    "compile_fragment",
    "CompileShader",
    "ComputeShader",
    "ConsumeStructuredBuffer",
    "DepthStencilState",
    "DepthStencilView",
    "DomainShader",
    "fxgroup",
    "GeometryShader",
    "HullShader",
    "InputPatch",
    "lineadj",
    "LineStream",
    "NULL",
    "OutputPatch",
    "pixelfragment",
    "PixelShader",
    "PointStream",
    "RasterizerState",
    "RenderTargetView",
    "RWBuffer",
    "RWByteAddressBuffer",
    "RWStructuredBuffer",
    "RWTexture1D",
    "RWTexture1DArray",
    "RWTexture2D",
    "RWTexture2DArray",
    "RWTexture3D",
    "SamplerComparisonState",
    "stateblock",
    "stateblock_state",
    "StructuredBuffer",
    "technique10",
    "technique11",
    "Texture1D",
    "Texture1DArray",
    "Texture2DArray",
    "Texture2DMS",
    "Texture2DMSArray",
    "Texture3D",
    "TextureCube",
    "TextureCubeArray",
    "triangleadj",
    "TriangleStream",
    "vertexfragment",
    "VertexShader",
    "catch",
    "const_cast",
    "dynamic_cast",
    "explicit",
    "friend",
    "mutable",
    "operator",
    "private",
    "protected",
    "reinterpret_cast",
    "signed",
    "sizeof",
    "static_cast",
    "throw",
    "try",
    "typename",
    "virtual",
    "min16float",
    "min10float",
    "min16int",
    "min12int",
    "min16uint",
    // the intrinsics a translated call becomes: a variable of the name would hide them
    "mad",
    "round",
    "asint",
    "asuint",
    "asfloat",
    "all",
    "any",
    "clip",
    "fwidth",
    "modf",
    // what the preludes declare (dilc review 2026-10-19)
    "uProj",
    "uFlags",
    "uEffect",
    "uColor",
    "uOffset",
    "uU",
    "uTex",
    "uTex1",
    "uTex2",
    "uTex3",
    "uSamp",
    "Frame",
    "EffectVS",
    "VSIn",
    "VSOut",
    "ps_custom",
    "vs_custom",
];

/// Whether a name of the shader's own must be renamed on its way to fxc. Case-insensitive
/// for the words fxc reads in any casing.
fn hlsl_needs_rename(w: &[u8]) -> bool {
    if HLSL_RESERVED.iter().any(|r| r.as_bytes() == w) || hlsl_sized_type(w) {
        return true;
    }
    let lw = w.to_ascii_lowercase();
    const ANY_CASE: [&str; 10] = ["pixelshader", "vertexshader", "computeshader", "geometryshader", "hullshader", "domainshader", "stateblock", "technique", "pass", "compile"];
    ANY_CASE.iter().any(|a| a.as_bytes() == lw.as_slice())
}

fn is_type_word(w: &[u8]) -> bool {
    matches!(
        w,
        b"float"
            | b"int"
            | b"uint"
            | b"bool"
            | b"void"
            | b"vec2"
            | b"vec3"
            | b"vec4"
            | b"ivec2"
            | b"ivec3"
            | b"ivec4"
            | b"uvec2"
            | b"uvec3"
            | b"uvec4"
            | b"bvec2"
            | b"bvec3"
            | b"bvec4"
            | b"const"
    )
}

/// `do B while (c);` at `r` in `source`, written as
///   for (bool dil_fN = true; ; dil_fN = false) { if (!dil_fN) { if (!(c)) break; } B }
/// -- the same passes in the same order. The condition moves up without its line ends,
/// and leaves them behind, so the lines stay where they were.
fn lower_do_while(source: &[u8], r: &DoLoopRange, n: i32) -> Vec<u8> {
    let name = format!("dil_f{n}");
    let mut cond: Vec<u8> = Vec::new();
    let mut left: Vec<u8> = Vec::new();
    for t in tokenize(&source[r.cond_begin..r.cond_end]) {
        if t.kind == T::Comment || t.kind == T::Space {
            left.extend(t.text.iter().filter(|&&c| c == b'\n' || c == b'\r'));
            cond.push(b' ');
        } else {
            cond.extend_from_slice(&t.text);
        }
    }
    let mut out = source[..r.do_pos].to_vec();
    out.extend_from_slice(format!("for (bool {name} = true; ; {name} = false) {{ if (!{name}) {{ if (!").as_bytes());
    out.extend_from_slice(&cond);
    out.extend_from_slice(b") break; } ");
    out.extend_from_slice(&source[r.do_pos + 2..r.while_pos]);
    out.extend_from_slice(b" }");
    out.extend_from_slice(&left);
    out.extend_from_slice(&source[r.semi_pos + 1..]);
    out
}

/// Translates one `fragment { ... }` (or vertex) body; `iface` is its own uniforms and
/// samplers. Ok: the body without the prelude; Err: "line 4: ...".
pub fn glsl_to_hlsl(source: &str, iface: Option<&EffectIface>, vertex: bool) -> Result<String, String> {
    to_hlsl(&source_bytes(source), iface, vertex, 0).map(|b| source_text(&b))
}

fn next_real(tk: &[Tk], mut from: usize) -> usize {
    while from < tk.len() && (tk[from].kind == T::Space || tk[from].kind == T::Comment) {
        from += 1;
    }
    from
}

fn is_punct(t: &Tk, p: &[u8]) -> bool {
    t.kind == T::Punct && t.text == p
}

/// The `)` (or `]`) matching the opener at `open`, or the last token.
fn match_close(tk: &[Tk], open: usize, o: &[u8], c: &[u8]) -> usize {
    let mut d = 0;
    for (q, t) in tk.iter().enumerate().skip(open) {
        if t.kind != T::Punct {
            continue;
        }
        if t.text == o {
            d += 1;
        } else if t.text == c {
            d -= 1;
            if d == 0 {
                return q;
            }
        }
    }
    tk.len() - 1
}

/// The last token of the operand that starts at `j`: a parenthesised group, a call or
/// constructor, or a name, with any .swizzle and [index] after.
fn operand_end(tk: &[Tk], j: usize) -> usize {
    let n = tk.len();
    let mut e = j;
    // A leading unary sign binds tighter than the product, so it is part of the operand
    // (dilc review 2026-10-18).
    while e < n && tk[e].kind == T::Punct && (tk[e].text == b"-" || tk[e].text == b"+" || tk[e].text == b"!") {
        e = next_real(tk, e + 1);
    }
    if e < n && tk[e].text == b"(" {
        e = match_close(tk, e, b"(", b")");
    } else {
        let nx = next_real(tk, e + 1);
        if nx < n && tk[nx].text == b"(" {
            e = match_close(tk, nx, b"(", b")");
        }
    }
    loop {
        let nx = next_real(tk, e + 1);
        if nx < n && tk[nx].text == b"." {
            let id = next_real(tk, nx + 1);
            if id < n && tk[id].kind == T::Ident {
                e = id;
                continue;
            }
        }
        if nx < n && tk[nx].text == b"[" {
            e = match_close(tk, nx, b"[", b"]");
            continue;
        }
        break;
    }
    e
}

/// The number of top-level commas in the parenthesised group at `open`, and where it
/// closes.
fn group_commas(tk: &[Tk], open: usize) -> (i32, usize) {
    let (mut d, mut commas) = (0, 0);
    let mut j = open;
    while j < tk.len() {
        if tk[j].kind == T::Punct {
            let x = tk[j].text.as_slice();
            if x == b"(" || x == b"[" {
                d += 1;
            } else if x == b")" || x == b"]" {
                d -= 1;
                if d == 0 {
                    break;
                }
            } else if x == b"," && d == 1 {
                commas += 1;
            }
        }
        j += 1;
    }
    (commas, j)
}

fn to_hlsl(source: &[u8], iface: Option<&EffectIface>, vertex: bool, round: i32) -> Result<Vec<u8>, String> {
    let tk = tokenize(source);
    // What is outside the subset is the shared front end's to say -- the whole of it, so
    // what only a tree can see is refused here exactly as a Linux build refuses it.
    let o = Options { iface, own_names: round > 0, ..Options::default() };
    let checked = parse(&source_text(source), &o, vertex);
    if !checked.ok {
        return Err(checked.error);
    }
    // A do-while fxc would compile wrongly: one is written as a `for` and the text read
    // again, until none is left.
    if let Some(r) = checked.do_loops.first() {
        return to_hlsl(&lower_do_while(source, r, round + 1), iface, vertex, round + 1);
    }
    let mut facts: BTreeMap<usize, &TokenFact> = BTreeMap::new();
    // Where the left side of an unsigned `/=` or `%=` starts in the source, and where what
    // was written for it starts in `out`.
    let mut left_sides: BTreeMap<usize, usize> = BTreeMap::new();
    for f in &checked.facts {
        facts.insert(f.pos, f);
        if f.kind == FactKind::UDivAssign {
            left_sides.insert(f.value as usize, 0);
        }
    }
    // A shader's own function keeps its name unless HLSL needs another.
    let var_names: HashSet<&str> = checked.shader.vars.iter().map(|v| v.name.as_str()).collect();
    let fn_name = |f: Option<FuncId>| -> String {
        let f = f.expect("a function");
        if Some(f) == checked.shader.main {
            return "dil_shader_main".into();
        }
        let name = &checked.shader.funcs[f].name;
        let nb = source_bytes(name);
        if is_builtin_function_name(name) || var_names.contains(name.as_str()) || hlsl_needs_rename(&nb) || is_type_word(&nb) {
            return format!("dil_u_{name}");
        }
        name.clone()
    };

    let n = tk.len();
    let mut out: Vec<u8> = Vec::new();
    let mut depth = 0; // {} nesting
    let mut closers: Vec<bool> = Vec::new(); // per open '(': whether a wrapper paren closes with it
    let mut extra_next = false; // the next '(' opens the argument of a cast we wrapped
    let mut stmt_start = true; // at depth 0: the next word begins a declaration

    // `dil_Matrix * x` is mul(dil_Matrix, x): the closing parenthesis goes after the token
    // that ends x.
    let mut closes_after = vec![0i32; n + 1];
    // GLSL's whole-vector == / != gives ONE bool: wrapped as all(a == b) / any(a != b).
    let mut open_before: Vec<Vec<u8>> = vec![Vec::new(); n];
    let mut text_after: Vec<Vec<u8>> = vec![Vec::new(); n + 1];
    // The token that starts at byte `b`, and the one that ends at `e` (n when none).
    let starting_at = |b: usize| -> usize {
        let lo = tk.partition_point(|t| t.pos < b);
        if lo < n && tk[lo].pos == b { lo } else { n }
    };
    let ending_at = |e: usize| -> usize {
        let lo = tk.partition_point(|t| t.pos + t.text.len() < e);
        if lo < n && tk[lo].pos + tk[lo].text.len() == e { lo } else { n }
    };
    for c in &checked.vec_compares {
        let (b, e) = (starting_at(c.begin), ending_at(c.end));
        if b < n {
            open_before[b].extend_from_slice(if c.eq { b"all(" } else { b"any(" });
        }
        if e < n {
            closes_after[e] += 1;
        }
    }
    // Two ranges that start (or end) at one token nest: the wider opens first and closes
    // last.
    let mut by_open: Vec<&TokenWrap> = checked.wraps.iter().collect();
    let mut by_close: Vec<&TokenWrap> = checked.wraps.iter().collect();
    by_open.sort_by(|x, y| x.begin.cmp(&y.begin).then(y.end.cmp(&x.end)));
    by_close.sort_by(|x, y| x.end.cmp(&y.end).then(y.begin.cmp(&x.begin)));
    for w in by_open {
        let b = starting_at(w.begin);
        if b < n {
            open_before[b].extend_from_slice(&source_bytes(&w.open));
        }
    }
    for w in by_close {
        let e = ending_at(w.end);
        if e < n {
            text_after[e].extend_from_slice(&source_bytes(&w.close));
        }
    }
    // What is owed after the tokens before `upto`: a cursor, so nothing behind it needs a
    // second look (dilc review 2026-10-19).
    let mut flushed = 0usize;
    let mut paren_run_end = 0usize; // the token after the run of `(` being written
    let mut paren_run_left = 0i32; // how many of the run's `(` are still to come
    let flush_closes = |out: &mut Vec<u8>, flushed: &mut usize, closes_after: &mut [i32], text_after: &mut [Vec<u8>], upto: usize| {
        while *flushed < upto && *flushed < n {
            out.append(&mut text_after[*flushed]);
            while closes_after[*flushed] > 0 {
                out.push(b')');
                closes_after[*flushed] -= 1;
            }
            *flushed += 1;
        }
    };

    let mut i = 0;
    while i < n {
        flush_closes(&mut out, &mut flushed, &mut closes_after, &mut text_after, i);
        if !open_before[i].is_empty() {
            out.extend_from_slice(&open_before[i]);
        }
        let t = &tk[i];
        if let Some(m) = left_sides.get_mut(&t.pos) {
            *m = out.len();
        }
        if t.kind == T::Space || t.kind == T::Comment {
            out.extend_from_slice(&t.text);
            i += 1;
            continue;
        }
        if t.kind == T::Preproc {
            // Only #version and #extension reach here, and they belong to GLSL alone.
            i += 1;
            continue;
        }
        // `(dil_Matrix) * x` -- under ANY number of parentheses (dilc review pass 2,
        // 2026-10-18): the parens are dropped and mul() written. A run of `(` is scanned
        // once, from its first (dilc review 2026-10-19).
        if is_punct(t, b"(") {
            if i >= paren_run_end {
                let mut k = i;
                let mut count = 0;
                while k < n && is_punct(&tk[k], b"(") {
                    count += 1;
                    k = next_real(&tk, k + 1);
                }
                paren_run_end = k;
                paren_run_left = count;
            }
            let k = paren_run_end; // the token after the run
            let opens = paren_run_left; // the `(`s from this one to k
            paren_run_left -= 1;
            if k < n && tk[k].kind == T::Ident && tk[k].text == b"dil_Matrix" {
                let mut q = next_real(&tk, k + 1);
                let mut closed = 0;
                while closed < opens && q < n && is_punct(&tk[q], b")") {
                    closed += 1;
                    q = next_real(&tk, q + 1);
                }
                if closed == opens && q < n && is_punct(&tk[q], b"*") && next_real(&tk, q + 1) < n {
                    out.extend_from_slice(b"mul(dil_Matrix, ");
                    closes_after[operand_end(&tk, next_real(&tk, q + 1))] += 1;
                    i = q + 1; // the operand itself is emitted by the iterations that follow
                    continue;
                }
            }
        }
        // An int literal spelled past INT_MAX (0xFFFFFFFF): the value is written out.
        if t.kind == T::Number
            && let Some(f) = facts.get(&t.pos)
            && f.kind == FactKind::IntLit
        {
            let v = f.value;
            let s = if v == -2147483648 { "(-2147483647 - 1)".to_string() } else { format!("({v})") };
            out.extend_from_slice(s.as_bytes());
            i += 1;
            continue;
        }
        if t.kind == T::Number || t.kind == T::Punct {
            if t.kind == T::Punct {
                match t.text.as_slice() {
                    b"{" => {
                        depth += 1;
                        stmt_start = false;
                    }
                    b"}" => {
                        depth -= 1;
                        if depth == 0 {
                            stmt_start = true;
                        }
                    }
                    b"(" => {
                        closers.push(extra_next);
                        extra_next = false;
                    }
                    b")" => {
                        let extra = closers.pop().unwrap_or(false);
                        out.extend_from_slice(if extra { b"))" } else { b")" });
                        i += 1;
                        continue;
                    }
                    b";" if depth == 0 => stmt_start = true,
                    b"/" | b"%" => {
                        // An unsigned division goes through dil_udiv / dil_umod.
                        if let Some(f) = facts.get(&t.pos) {
                            if f.kind == FactKind::UDivComma {
                                out.push(b',');
                                i += 1;
                                continue;
                            }
                            if f.kind == FactKind::UDivAssign {
                                let from = left_sides.get(&(f.value as usize)).copied().unwrap_or(0);
                                let mut left = out[from..].to_vec();
                                while left.last().is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r')) {
                                    left.pop();
                                }
                                out.extend_from_slice(b"= ");
                                out.extend_from_slice(&source_bytes(&f.name));
                                out.extend_from_slice(&left);
                                out.extend_from_slice(b", ");
                                if i + 1 < n && is_punct(&tk[i + 1], b"=") {
                                    i += 1; // the `=` of `/=`
                                }
                                i += 1;
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
            }
            out.extend_from_slice(&t.text);
            i += 1;
            continue;
        }

        // An identifier.
        let w = t.text.as_slice();
        if dropped(w) {
            i += 1;
            continue;
        }
        // After `.`: a swizzle, never a name -- and HLSL has no s/t/p/q set: `.st` is `.xy`
        // (dilc review 2026-10-19).
        {
            let mut b = i;
            while b > 0 && (tk[b - 1].kind == T::Space || tk[b - 1].kind == T::Comment) {
                b -= 1;
            }
            if b > 0 && is_punct(&tk[b - 1], b".") {
                if w.iter().all(|c| b"stpq".contains(c)) {
                    out.extend(w.iter().map(|&c| b"xyzw"[b"stpq".iter().position(|&s| s == c).expect("stpq")]));
                } else {
                    out.extend_from_slice(w);
                }
                i += 1;
                continue;
            }
        }
        // What the tree resolved this name to.
        if let Some(f) = facts.get(&t.pos) {
            if f.kind == FactKind::UserFn {
                out.extend_from_slice(&source_bytes(&fn_name(f.func)));
                i += 1;
                continue;
            }
            if f.kind == FactKind::Builtin {
                out.extend_from_slice(hlsl_builtin(f).as_bytes());
                i += 1;
                continue;
            }
        }
        if w == b"dil_Matrix" {
            let star = next_real(&tk, i + 1);
            let opnd = if star < n { next_real(&tk, star + 1) } else { n };
            if star < n && tk[star].text == b"*" && opnd < n {
                out.extend_from_slice(b"mul(dil_Matrix, ");
                closes_after[operand_end(&tk, opnd)] += 1;
                i = star + 1;
                continue;
            }
        }
        if w == b"precision" {
            // `precision mediump float;` -- the whole statement goes.
            while i < n && !is_punct(&tk[i], b";") {
                i += 1;
            }
            i += 1;
            continue;
        }
        // The shader's own numbers: n floats of the block.
        if let Some(u) = iface.and_then(|f| f.uniforms.iter().find(|u| u.name.as_bytes() == w)) {
            let mut s = format!("(uU[{}].", u.offset / 4);
            for k in 0..u.n {
                s.push(b"xyzw"[(u.offset % 4 + k) as usize] as char);
            }
            s.push(')');
            out.extend_from_slice(s.as_bytes());
            i += 1;
            continue;
        }
        // texture(source, uv) / texture2D(source, uv)
        if w == b"texture" || w == b"texture2D" {
            let open = next_real(&tk, i + 1);
            let arg = if open < n { next_real(&tk, open + 1) } else { n };
            let comma = if arg < n { next_real(&tk, arg + 1) } else { n };
            // One of the shader's own samplers is dil_tex<slot>.
            let mut func = "dil_tex(".to_string();
            if let Some(f) = iface
                && arg < n
            {
                for s in &f.samplers {
                    if tk[arg].text == s.name.as_bytes() {
                        func = format!("dil_tex{}(", s.slot);
                    }
                }
            }
            out.extend_from_slice(func.as_bytes());
            i = comma + 1; // skips `( source ,`
            closers.push(false);
            continue;
        }
        // atan with two arguments is atan2.
        if w == b"atan" {
            let open = next_real(&tk, i + 1);
            if open < n && tk[open].text == b"(" {
                let (commas, _) = group_commas(&tk, open);
                out.extend_from_slice(if commas >= 1 { b"atan2" } else { b"atan" });
                i += 1;
                continue;
            }
        }
        // vec3(x), float(x): HLSL has no one-argument constructor, but a cast does the
        // same. Wrapped in parentheses so what follows binds as it did.
        if is_type_word(w) && w != b"void" && w != b"const" {
            let open = next_real(&tk, i + 1);
            if open < n && tk[open].text == b"(" {
                let (commas, j) = group_commas(&tk, open);
                let ty = rename(w).map_or_else(|| w.to_vec(), |r| r.as_bytes().to_vec());
                if commas == 0 && j > open + 1 {
                    out.extend_from_slice(b"((");
                    out.extend_from_slice(&ty);
                    out.push(b')');
                    extra_next = true;
                    i += 1;
                    continue;
                }
            }
        }
        // A global variable is a compile-time constant in GLSL; in HLSL it would be a
        // uniform read from the constant buffer, so it is made static.
        if depth == 0 && stmt_start && closers.is_empty() && is_type_word(w) && w != b"void" {
            let mut is_var = false;
            for x in &tk[i..] {
                if x.kind != T::Punct {
                    continue;
                }
                let p = x.text.as_slice();
                if p == b"(" || p == b"{" {
                    break;
                }
                if p == b";" || p == b"=" || p == b"[" {
                    is_var = true;
                    break;
                }
            }
            if is_var {
                out.extend_from_slice(b"static ");
            }
            stmt_start = false;
        } else if depth == 0 && stmt_start {
            stmt_start = false;
        }
        if let Some(r) = rename(w) {
            out.extend_from_slice(r.as_bytes());
            i += 1;
            continue;
        }
        // A name of the shader's own that HLSL keeps for itself: dil_r_ (the user cannot
        // start a name with dil_).
        if hlsl_needs_rename(w) {
            out.extend_from_slice(b"dil_r_");
        }
        out.extend_from_slice(w);
        i += 1;
    }
    flush_closes(&mut out, &mut flushed, &mut closes_after, &mut text_after, n);
    Ok(out)
}

// ---- the program around it ----

/// The helpers a translated built-in call may name, in both stages' preludes (dilc review
/// 2026-10-19). fxc drops what is not called.
const HELPERS: &str = concat!(
    "int   dil_keep_i1(int x)   { return x; }\n",
    "int2  dil_keep_i2(int2 x)  { return x; }\n",
    "int3  dil_keep_i3(int3 x)  { return x; }\n",
    "int4  dil_keep_i4(int4 x)  { return x; }\n",
    "uint  dil_keep_u1(uint x)  { return x; }\n",
    "uint2 dil_keep_u2(uint2 x) { return x; }\n",
    "uint3 dil_keep_u3(uint3 x) { return x; }\n",
    "uint4 dil_keep_u4(uint4 x) { return x; }\n",
    "uint  dil_udiv(uint a, uint b)   { uint  q = ((a >> 1) / b) << 1; uint  r = a - q * b; return r >= b ? q + 1u : q; }\n",
    "uint2 dil_udiv(uint2 a, uint2 b) { uint2 q = ((a >> 1) / b) << 1; uint2 r = a - q * b; return r >= b ? q + 1u : q; }\n",
    "uint3 dil_udiv(uint3 a, uint3 b) { uint3 q = ((a >> 1) / b) << 1; uint3 r = a - q * b; return r >= b ? q + 1u : q; }\n",
    "uint4 dil_udiv(uint4 a, uint4 b) { uint4 q = ((a >> 1) / b) << 1; uint4 r = a - q * b; return r >= b ? q + 1u : q; }\n",
    "uint  dil_umod(uint a, uint b)   { uint  q = ((a >> 1) / b) << 1; uint  r = a - q * b; return r >= b ? r - b : r; }\n",
    "uint2 dil_umod(uint2 a, uint2 b) { uint2 q = ((a >> 1) / b) << 1; uint2 r = a - q * b; return r >= b ? r - b : r; }\n",
    "uint3 dil_umod(uint3 a, uint3 b) { uint3 q = ((a >> 1) / b) << 1; uint3 r = a - q * b; return r >= b ? r - b : r; }\n",
    "uint4 dil_umod(uint4 a, uint4 b) { uint4 q = ((a >> 1) / b) << 1; uint4 r = a - q * b; return r >= b ? r - b : r; }\n",
    "float  dil_roundeven(float x)  { return frac(abs(x)) == 0.5 ? 2.0 * round(x * 0.5) : round(x); }\n",
    "float2 dil_roundeven(float2 x) { return frac(abs(x)) == 0.5 ? 2.0 * round(x * 0.5) : round(x); }\n",
    "float3 dil_roundeven(float3 x) { return frac(abs(x)) == 0.5 ? 2.0 * round(x * 0.5) : round(x); }\n",
    "float4 dil_roundeven(float4 x) { return frac(abs(x)) == 0.5 ? 2.0 * round(x * 0.5) : round(x); }\n",
    "float  dil_step(float e, float x)   { return 1.0 - (float)(x < e); }\n",
    "float2 dil_step(float2 e, float2 x) { return 1.0 - (float2)(x < e); }\n",
    "float3 dil_step(float3 e, float3 x) { return 1.0 - (float3)(x < e); }\n",
    "float4 dil_step(float4 e, float4 x) { return 1.0 - (float4)(x < e); }\n",
    "float  dil_sign(float x)  { return (float)sign(x); }\n",
    "float2 dil_sign(float2 x) { return (float2)sign(x); }\n",
    "float3 dil_sign(float3 x) { return (float3)sign(x); }\n",
    "float4 dil_sign(float4 x) { return (float4)sign(x); }\n",
    "float  dil_normalize(float x) { return x / abs(x); }\n",
    "float  dil_asinh(float x)  { return log(x + sqrt(x * x + 1.0)); }\n",
    "float2 dil_asinh(float2 x) { return log(x + sqrt(x * x + 1.0)); }\n",
    "float3 dil_asinh(float3 x) { return log(x + sqrt(x * x + 1.0)); }\n",
    "float4 dil_asinh(float4 x) { return log(x + sqrt(x * x + 1.0)); }\n",
    "float  dil_acosh(float x)  { return log(x + sqrt(x * x - 1.0)); }\n",
    "float2 dil_acosh(float2 x) { return log(x + sqrt(x * x - 1.0)); }\n",
    "float3 dil_acosh(float3 x) { return log(x + sqrt(x * x - 1.0)); }\n",
    "float4 dil_acosh(float4 x) { return log(x + sqrt(x * x - 1.0)); }\n",
    "float  dil_atanh(float x)  { return 0.5 * log((1.0 + x) / (1.0 - x)); }\n",
    "float2 dil_atanh(float2 x) { return 0.5 * log((1.0 + x) / (1.0 - x)); }\n",
    "float3 dil_atanh(float3 x) { return 0.5 * log((1.0 + x) / (1.0 - x)); }\n",
    "float4 dil_atanh(float4 x) { return 0.5 * log((1.0 + x) / (1.0 - x)); }\n",
);

const MOD_HELPERS: &str = concat!(
    "float  dil_mod(float x, float y)   { return x - y * floor(x / y); }\n",
    "float2 dil_mod(float2 x, float y)  { return x - y * floor(x / y); }\n",
    "float3 dil_mod(float3 x, float y)  { return x - y * floor(x / y); }\n",
    "float4 dil_mod(float4 x, float y)  { return x - y * floor(x / y); }\n",
    "float2 dil_mod(float2 x, float2 y) { return x - y * floor(x / y); }\n",
    "float3 dil_mod(float3 x, float3 y) { return x - y * floor(x / y); }\n",
    "float4 dil_mod(float4 x, float4 y) { return x - y * floor(x / y); }\n",
);

const FRAME: &str = concat!(
    "cbuffer Frame : register(b0)\n",
    "{\n",
    "    float4 uProj;\n",
    "    float4 uFlags;\n",
    "    float4 uEffect;\n",
    "    float4 uColor;\n",
    "    float4 uOffset;\n",
    "    float4 uU[4];\n",
    "};\n",
);

const U_DEFINES: &str = concat!(
    "#define u0 (uU[0].x)\n#define u1 (uU[0].y)\n#define u2 (uU[0].z)\n#define u3 (uU[0].w)\n",
    "#define u4 (uU[1].x)\n#define u5 (uU[1].y)\n#define u6 (uU[1].z)\n#define u7 (uU[1].w)\n",
);

/// The complete HLSL for a ShaderEffect: the prelude that declares what the Direct3D 11
/// backend binds (the registers of dil/render/dil_d3d11.hlsl), the body, and `ps_custom`.
pub fn hlsl_program(body: &str) -> String {
    let prelude = [
        FRAME,
        "Texture2D    uTex : register(t0);\n",
        "SamplerState uSamp : register(s0);\n",
        // dil_Opacity: the effect pass draws at full strength (dil_d3d11.cpp).
        "#define dil_Opacity (1.0)\n",
        "Texture2D    uTex1 : register(t1);\n",
        "Texture2D    uTex2 : register(t2);\n",
        "Texture2D    uTex3 : register(t3);\n",
        "float4 dil_tex1(float2 uv) { return uTex1.SampleLevel(uSamp, uv, 0); }\n",
        "float4 dil_tex2(float2 uv) { return uTex2.SampleLevel(uSamp, uv, 0); }\n",
        "float4 dil_tex3(float2 uv) { return uTex3.SampleLevel(uSamp, uv, 0); }\n",
        "struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; float4 col : COLOR0; };\n",
        "static float2 dil_TexCoord0;\n",
        "static float4 fColor;\n",
        U_DEFINES,
        // SampleLevel's explicit LOD 0 is on purpose: an effect's source has no mip chain.
        "float4 dil_tex(float2 uv) { return uTex.SampleLevel(uSamp, uv, 0); }\n",
        MOD_HELPERS,
    ]
    .concat();
    format!(
        "{prelude}{HELPERS}// ---- the shader ----\n{body}\n// ---- entry ----\nfloat4 ps_custom(VSOut i) : SV_Target\n{{\n    dil_TexCoord0 = i.uv;\n    fColor = float4(0.0, 0.0, 0.0, 0.0);\n    dil_shader_main();\n    return fColor;\n}}\n"
    )
}

/// A ShaderEffect's vertex stage as a complete HLSL program: dil_Matrix from a
/// second constant buffer (b1), and the entry point `vs_custom`.
pub fn hlsl_vertex_program(body: &str) -> String {
    let prelude = [
        FRAME,
        // GL's column-major dil_Matrix, which mul(dil_Matrix, v) reads as M * v.
        "cbuffer EffectVS : register(b1)\n",
        "{\n",
        "    float4x4 dil_Matrix;\n",
        "};\n",
        "#define dil_Opacity (1.0)\n",
        "struct VSIn  { float2 pos : POSITION; float2 uv : TEXCOORD0; float4 col : COLOR0; };\n",
        "struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; float4 col : COLOR0; };\n",
        "static float4 dil_Vertex;\n",
        "static float2 dil_MultiTexCoord0;\n",
        "static float2 dil_TexCoord0;\n",
        "static float4 gl_Position;\n",
        U_DEFINES,
        MOD_HELPERS,
    ]
    .concat();
    // dil_TexCoord0 zero, as the SPIR-V and MSL wrappers preset it (dilc review 2026-10-18).
    format!(
        "{prelude}{HELPERS}// ---- the shader ----\n{body}\n// ---- entry ----\nVSOut vs_custom(VSIn i)\n{{\n    dil_Vertex         = float4(i.pos, 0.0, 1.0);\n    dil_MultiTexCoord0 = i.uv;\n    dil_TexCoord0      = float2(0.0, 0.0);\n    gl_Position       = float4(0.0, 0.0, 0.0, 1.0);\n    dil_shader_main();\n    VSOut o;\n    o.pos = gl_Position;\n    o.uv  = dil_TexCoord0;\n    o.col = i.col;\n    return o;\n}}\n"
    )
}

/// Compiles `hlsl` to bytecode with the fxc at `fxc_path`: Ok(bytecode), or Err(fxc's own
/// message).
pub fn compile_hlsl(fxc_path: &str, hlsl: &str, profile: &str, entry: &str) -> Result<Vec<u8>, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join("dilc-hlsl");
    let _ = std::fs::create_dir_all(&dir);
    // Several compiler processes run at once, so a name is made of the process too.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let stem = format!("fx{}_{now}_{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed) + 1);
    let src = dir.join(format!("{stem}.hlsl"));
    let obj = dir.join(format!("{stem}.cso"));
    if std::fs::write(&src, source_bytes(hlsl)).is_err() {
        return Err(format!("cannot write {}", src.display()));
    }
    let run = std::process::Command::new(fxc_path).args(["/nologo", "/T", profile, "/E", entry, "/O3", "/Fo"]).arg(&obj).arg(&src).output();
    let _ = std::fs::remove_file(&src);
    let ok = run.as_ref().is_ok_and(|o| o.status.success()) && obj.exists();
    if !ok {
        let mut error = match &run {
            Ok(o) => String::from_utf8_lossy(&[o.stdout.as_slice(), o.stderr.as_slice()].concat()).into_owned(),
            Err(e) => e.to_string(),
        };
        // fxc can also just die -- no message, no bytecode (review 2026-11-12e).
        if error.trim().is_empty() {
            let rc = run.as_ref().ok().and_then(|o| o.status.code()).unwrap_or(-1);
            error = format!(
                "fxc ended without a message (exit code {rc}): the compiler itself failed on this shader. Code whose result is never used -- a loop that only fills a variable nothing reads -- is one known cause; take it out.\n"
            );
        }
        return Err(error);
    }
    let bytecode = std::fs::read(&obj).unwrap_or_default();
    let _ = std::fs::remove_file(&obj);
    if bytecode.is_empty() { Err(String::new()) } else { Ok(bytecode) }
}
