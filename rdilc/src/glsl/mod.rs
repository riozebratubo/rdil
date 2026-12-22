//! dilc's GLSL-subset front end (dil_glsl_subset.cpp): the tokenizer, a ShaderEffect's own
//! interface, the subset check (subset.rs), the typed tree (ast.rs), the
//! parser and checker (parser.rs) and the GLES rewrite (gles.rs). The HLSL, MSL and SPIR-V
//! writers come with R3 (DECISIONS D14).
//!
//! dilc works on the shader's bytes; so does this. Text comes in and goes out through the
//! loader's stand-ins (`source_bytes`, `source_text`), so a byte that is not UTF-8 survives.

pub mod ast;
pub mod subset;
pub mod parser;
pub mod parser_expr;
pub mod parser_calls;
pub mod parser_stmts;
pub mod gles;
pub mod hlsl;
pub mod msl;
pub mod spirv;
pub mod builtin_shaders;

use crate::loader::{source_bytes, source_text};

// ---- tokens ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum T {
    Ident,
    Number,
    Punct,
    Space,
    Comment,
    Preproc,
}

#[derive(Clone, Debug)]
pub struct Tk {
    pub kind: T,
    pub text: Vec<u8>,
    pub line: i32,
    /// byte offset of the token's first character
    pub pos: usize,
}

impl Tk {
    fn is(&self, s: &str) -> bool {
        self.text == s.as_bytes()
    }
}

/// Every byte of `s` ends up in exactly one token, so concatenating the texts gives `s`
/// back.
pub fn tokenize(s: &[u8]) -> Vec<Tk> {
    let mut out = Vec::new();
    let mut line = 1;
    let n = s.len();
    // a line ends at LF, CRLF or a lone CR, as the .dil around the shader does
    let line_end = |q: usize| s[q] == b'\n' || (s[q] == b'\r' && (q + 1 >= n || s[q + 1] != b'\n'));
    let end_of_line = |from: usize| {
        let mut j = from;
        while j < n && s[j] != b'\n' && s[j] != b'\r' {
            j += 1;
        }
        j
    };
    let mut push = |out: &mut Vec<Tk>, k: T, from: usize, to: usize| {
        out.push(Tk { kind: k, text: s[from..to].to_vec(), line, pos: from });
        for q in from..to {
            if line_end(q) {
                line += 1;
            }
        }
    };
    let mut i = 0;
    let mut line_start = true;
    while i < n {
        let c = s[i];
        if matches!(c, b'\n' | b' ' | b'\t' | b'\r') {
            let mut j = i;
            let mut nl = false;
            while j < n && matches!(s[j], b'\n' | b' ' | b'\t' | b'\r') {
                nl = nl || s[j] == b'\n' || s[j] == b'\r';
                j += 1;
            }
            push(&mut out, T::Space, i, j);
            if nl {
                line_start = true;
            }
            i = j;
            continue;
        }
        if c == b'/' && i + 1 < n && s[i + 1] == b'/' {
            let j = end_of_line(i);
            push(&mut out, T::Comment, i, j);
            i = j;
            continue;
        }
        if c == b'/' && i + 1 < n && s[i + 1] == b'*' {
            let j = s[i + 2..].windows(2).position(|w| w == b"*/").map_or(n, |p| i + 2 + p + 2);
            push(&mut out, T::Comment, i, j);
            i = j;
            continue;
        }
        if c == b'#' && line_start {
            let j = end_of_line(i);
            push(&mut out, T::Preproc, i, j);
            i = j;
            continue;
        }
        line_start = false;
        if c.is_ascii_alphabetic() || c == b'_' {
            let mut j = i;
            while j < n && (s[j].is_ascii_alphanumeric() || s[j] == b'_') {
                j += 1;
            }
            push(&mut out, T::Ident, i, j);
            i = j;
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && i + 1 < n && s[i + 1].is_ascii_digit()) {
            let mut j = i;
            let hex = s[i..].starts_with(b"0x");
            while j < n
                && (s[j].is_ascii_alphanumeric()
                    || s[j] == b'.'
                    || ((s[j] == b'+' || s[j] == b'-') && j > i && (s[j - 1] == b'e' || s[j - 1] == b'E') && !hex))
            {
                j += 1;
            }
            push(&mut out, T::Number, i, j);
            i = j;
            continue;
        }
        push(&mut out, T::Punct, i, i + 1);
        i += 1;
    }
    out
}

// ---- a ShaderEffect's own interface ----

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectUniform {
    pub name: String,
    /// float, vec2, vec3, vec4
    pub n: i32,
    /// in floats, into the block's 16
    pub offset: i32,
    pub line: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectSampler {
    pub name: String,
    /// 1..3
    pub slot: i32,
    pub line: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectIface {
    pub uniforms: Vec<EffectUniform>,
    pub samplers: Vec<EffectSampler>,
    /// u0..u7 are read
    pub uses_u: bool,
}

/// Reads a ShaderEffect fragment's `uniform` declarations and lays them out. Ok(stripped):
/// the text without them (blank in their place, so line numbers hold). Err("line 3: ...")
/// when a declaration is not one DIL takes or the block overflows.
pub fn effect_interface(glsl: &str, out: &mut EffectIface) -> Result<String, String> {
    *out = EffectIface::default();
    effect_interface_impl(glsl, out, false)
}

/// A ShaderEffect's vertex stage: into the same layout as the fragment's.
pub fn effect_interface_vertex(glsl: &str, f: &mut EffectIface) -> Result<String, String> {
    effect_interface_impl(glsl, f, true)
}

fn floats_of(ty: &[u8]) -> i32 {
    match ty {
        b"float" => 1,
        b"vec2" => 2,
        b"vec3" => 3,
        b"vec4" => 4,
        _ => 0,
    }
}

fn effect_interface_impl(glsl: &str, out: &mut EffectIface, vertex: bool) -> Result<String, String> {
    let mut tk = tokenize(&source_bytes(glsl));
    let n = tk.len();
    let next_real = |tk: &[Tk], mut from: usize| {
        while from < n && (tk[from].kind == T::Space || tk[from].kind == T::Comment) {
            from += 1;
        }
        from
    };
    // [from, to]: kept only as line breaks
    let blank = |tk: &mut [Tk], from: usize, to: usize| {
        for t in tk.iter_mut().take(to.min(n - 1) + 1).skip(from) {
            t.text.retain(|&c| c == b'\n');
            t.kind = T::Space;
        }
    };
    let fail = |line: i32, why: String| Err(format!("line {line}: {why}"));
    let text = |t: &Tk| source_text(&t.text);

    let mut depth = 0;
    let mut start = true; // at depth 0, where a declaration may begin
    let mut taken = [false; 16];
    // what the other stage laid out already: kept where it is
    for u in &out.uniforms {
        for q in u.offset..(u.offset + u.n).min(16) {
            taken[q as usize] = true;
        }
    }
    let mut i = 0;
    while i < n {
        let t = tk[i].clone();
        if matches!(t.kind, T::Space | T::Comment | T::Preproc) {
            i += 1;
            continue;
        }
        if t.kind == T::Ident && t.text.len() == 2 && t.text[0] == b'u' && (b'0'..=b'7').contains(&t.text[1]) {
            out.uses_u = true;
        }
        if t.kind == T::Punct {
            if t.is("{") {
                depth += 1;
            } else if t.is("}") {
                depth -= 1;
            }
            start = depth == 0 && (t.is(";") || t.is("}"));
            i += 1;
            continue;
        }
        // `in` / `out`: GLSL 3's spelling of the predeclared names, taken out like `varying`
        if depth == 0 && start && t.kind == T::Ident && (t.is("in") || t.is("out")) {
            let mut j = next_real(&tk, i + 1);
            if j < n && (tk[j].is("lowp") || tk[j].is("mediump") || tk[j].is("highp")) {
                j = next_real(&tk, j + 1);
            }
            let nm = if j < n { next_real(&tk, j + 1) } else { n };
            let semi = if nm < n { next_real(&tk, nm + 1) } else { n };
            let in_q = t.is("in");
            let mut predeclared = false;
            if nm < n && semi < n && tk[semi].is(";") {
                let (ty, nmv) = (&tk[j], &tk[nm]);
                predeclared = if vertex {
                    (in_q && nmv.is("dil_Vertex") && ty.is("vec4"))
                        || (in_q && nmv.is("dil_MultiTexCoord0") && ty.is("vec2"))
                        || (!in_q && nmv.is("dil_TexCoord0") && ty.is("vec2"))
                } else {
                    (in_q && nmv.is("dil_TexCoord0") && ty.is("vec2")) || (!in_q && nmv.is("fColor") && ty.is("vec4"))
                };
            }
            if predeclared {
                blank(&mut tk, i, semi);
                i = semi + 1;
                start = true;
                continue;
            }
        }
        if depth != 0 || !start || t.kind != T::Ident || !(t.is("uniform") || t.is("varying") || t.is("attribute")) {
            start = false;
            i += 1;
            continue;
        }
        // `uniform [precision] type name ;`
        let uniform = t.is("uniform");
        let mut j = next_real(&tk, i + 1);
        if j < n && (tk[j].is("lowp") || tk[j].is("mediump") || tk[j].is("highp")) {
            j = next_real(&tk, j + 1);
        }
        let ty = j;
        let nm = if ty < n { next_real(&tk, ty + 1) } else { n };
        let semi = if nm < n { next_real(&tk, nm + 1) } else { n };
        if ty >= n || nm >= n || semi >= n || tk[nm].kind != T::Ident || !tk[semi].is(";") {
            return fail(t.line, "declare one name a line, as `uniform float time;`".into());
        }
        let ty_b = tk[ty].text.clone();
        let name = text(&tk[nm]);
        let is_ty = |s: &str| ty_b == s.as_bytes();

        // Names which DIL predeclares: taken out, nothing to lay out
        if (name == "source" && is_ty("sampler2D"))
            || (name == "dil_Opacity" && is_ty("float"))
            || name == "dil_TexCoord0"
            || (name == "dil_Matrix" && is_ty("mat4"))
            || name == "dil_Vertex"
            || name == "dil_MultiTexCoord0"
        {
            blank(&mut tk, i, semi);
            i = semi + 1;
            start = true;
            continue;
        }
        if !uniform {
            return fail(t.line, format!("`{}` declares nothing of a ShaderEffect's own; dil_TexCoord0 is predeclared", text(&t)));
        }
        // the other stage's already: one uniform, of one type
        let mut known = false;
        for u in &out.uniforms {
            if u.name == name {
                if floats_of(&ty_b) != u.n {
                    return fail(t.line, format!("`{name}` is declared in both stages, as two types"));
                }
                known = true;
            }
        }
        if known {
            blank(&mut tk, i, semi);
            i = semi + 1;
            start = true;
            continue;
        }
        if is_ty("sampler2D") && vertex {
            return fail(t.line, "a ShaderEffect's vertex stage samples nothing".into());
        }
        if is_ty("sampler2D") {
            if out.samplers.len() == 3 {
                return fail(t.line, "a ShaderEffect samples at most three textures past `source`".into());
            }
            let slot = out.samplers.len() as i32 + 1;
            out.samplers.push(EffectSampler { name, slot, line: t.line });
        } else {
            let k = floats_of(&ty_b);
            if k == 0 {
                return fail(t.line, format!("a ShaderEffect's uniform is a float, vec2, vec3, vec4 or sampler2D, not {}", source_text(&ty_b)));
            }
            let align = match k {
                1 => 1,
                2 => 2,
                _ => 4,
            };
            let mut at = -1;
            let mut o = 0;
            while o + k <= 16 && at < 0 {
                if (o..o + k).all(|q| !taken[q as usize]) {
                    at = o;
                }
                o += align;
            }
            if at < 0 {
                return fail(t.line, format!("a ShaderEffect's numbers fit in 64 bytes (sixteen floats); `{name}` does not"));
            }
            for q in at..at + k {
                taken[q as usize] = true;
            }
            out.uniforms.push(EffectUniform { name, n: k, offset: at, line: t.line });
        }
        blank(&mut tk, i, semi);
        i = semi + 1;
        start = true;
    }
    if out.uses_u && !out.uniforms.is_empty() {
        return fail(
            out.uniforms[0].line,
            "a ShaderEffect reads either u0..u7 or uniforms of its own, not both: they share the same 64 bytes".into(),
        );
    }
    let bytes: Vec<u8> = tk.iter().flat_map(|t| t.text.iter().copied()).collect();
    Ok(source_text(&bytes))
}

/// What effect_vertex_builtin_text() puts before the shader's own text.
const VERTEX_BUILTIN_PREFIX: &str = "uniform mat4 dil_Matrix;\n\
uniform highp vec4 dil_u0;\n\
uniform highp vec4 dil_u1;\n\
uniform highp vec4 dil_u2;\n\
uniform highp vec4 dil_u3;\n\
uniform highp float dil_Opacity;\n\
layout(location = 0) in vec2 aPos;\n\
layout(location = 1) in vec2 aUV;\n\
layout(location = 2) in vec4 aCol;\n\
layout(location = 0) out highp vec2 dil_TexCoord0;\n\
layout(location = 1) out lowp vec4 dil_vCol;\n\
highp vec4 dil_Vertex;\n\
highp vec2 dil_MultiTexCoord0;\n";

/// How many lines effect_vertex_builtin_text() puts before the shader's own text.
pub fn effect_vertex_prefix_lines(_: &EffectIface) -> i32 {
    VERTEX_BUILTIN_PREFIX.matches('\n').count() as i32
}

const COMP: &[u8; 4] = b"xyzw";

/// The vertex stage as a built-in vertex shader: the shader's names onto the uniform block,
/// main() renamed, the text otherwise unchanged.
pub fn effect_vertex_builtin_text(f: &EffectIface, stripped: &str) -> String {
    let tk = tokenize(&source_bytes(stripped));
    let mut body: Vec<u8> = Vec::new();
    let mut after_dot = false; // the previous real token is `.`: a swizzle, never a name
    for t in &tk {
        if t.kind == T::Space || t.kind == T::Comment {
            body.extend_from_slice(&t.text);
            continue;
        }
        let sel = after_dot;
        after_dot = t.kind == T::Punct && t.is(".");
        if t.kind != T::Ident || sel {
            body.extend_from_slice(&t.text);
            continue;
        }
        if t.is("main") {
            body.extend_from_slice(b"dil_user_main");
            continue;
        }
        // the wrapper's own inputs: a shader's name spelled like one is moved out of the way
        if t.is("aPos") || t.is("aUV") || t.is("aCol") {
            body.extend_from_slice(b"dil_");
            body.extend_from_slice(&t.text);
            continue;
        }
        if t.text.len() == 2 && t.text[0] == b'u' && (b'0'..=b'7').contains(&t.text[1]) {
            let i = (t.text[1] - b'0') as usize;
            body.extend_from_slice(format!("(dil_u{}.{})", i / 4, COMP[i % 4] as char).as_bytes());
            continue;
        }
        match f.uniforms.iter().find(|u| t.text == u.name.as_bytes()) {
            Some(u) => {
                let comps: String = (0..u.n).map(|k| COMP[(u.offset % 4 + k) as usize] as char).collect();
                body.extend_from_slice(format!("(dil_u{}.{comps})", u.offset / 4).as_bytes());
            }
            None => body.extend_from_slice(&t.text),
        }
    }
    let mut out = VERTEX_BUILTIN_PREFIX.as_bytes().to_vec();
    out.extend_from_slice(&body);
    out.extend_from_slice(
        b"\nvoid main()\n{\n    dil_Vertex = vec4(aPos, 0.0, 1.0);\n    dil_MultiTexCoord0 = aUV;\n    dil_vCol = aCol;\n    dil_user_main();\n}\n",
    );
    source_text(&out)
}

/// What the GL backend compiles and what every backend's translation is registered under:
/// `stripped` after a #define per name onto the block and the texture units.
pub fn effect_gl_text(f: &EffectIface, stripped: &str) -> String {
    if f.uniforms.is_empty() && f.samplers.is_empty() {
        return stripped.to_string();
    }
    let mut o = String::new();
    for u in &f.uniforms {
        let comps: String = (0..u.n).map(|k| COMP[((u.offset % 4) + k) as usize] as char).collect();
        o.push_str(&format!("#define {} (uU[{}].{comps})\n", u.name, u.offset / 4));
    }
    for s in &f.samplers {
        o.push_str(&format!("#define {} uTex{}\n", s.name, s.slot));
    }
    o + stripped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_trip() {
        let s = b"#version 300\nuniform float t; // c\r\nvoid main() { x = 1.5e-3; }";
        let tk = tokenize(s);
        let back: Vec<u8> = tk.iter().flat_map(|t| t.text.clone()).collect();
        assert_eq!(back, s);
        assert_eq!(tk[0].kind, T::Preproc);
    }

    #[test]
    fn interface_layout() {
        let mut f = EffectIface::default();
        let s = effect_interface("uniform float time;\nuniform vec3 tint;\nuniform sampler2D map;\nvoid main() {}", &mut f).unwrap();
        assert_eq!(f.uniforms.len(), 2);
        assert_eq!((f.uniforms[1].offset, f.uniforms[1].n), (4, 3));
        assert_eq!(f.samplers[0].slot, 1);
        assert!(s.starts_with("\n\n\nvoid main()"));
        let gl = effect_gl_text(&f, &s);
        assert!(gl.starts_with("#define time (uU[0].x)\n#define tint (uU[1].xyz)\n#define map uTex1\n"));
        let mut g = EffectIface::default();
        assert_eq!(effect_interface("uniform mat3 m;", &mut g), Err("line 1: a ShaderEffect's uniform is a float, vec2, vec3, vec4 or sampler2D, not mat3".into()));
    }
}
