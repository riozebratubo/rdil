//! What is outside the ShaderEffect subset (dil_glsl_subset.cpp 118..268): check_subset().
//! The first construct outside the subset, as "line 4: `mat3` is outside the ShaderEffect
//! subset: ...". Walks the tokens the way the HLSL translator does (precision statements
//! skipped, `texture(source, ...)` checked as a call), so what it reports first is what the
//! translator reported first.

use super::ast::Options;
use super::{T, Tk};
use crate::loader::source_text;

const UNSUPPORTED: &[(&str, &str)] = &[
    ("mat2", "matrix types are not translated"),
    ("mat3", "matrix types are not translated"),
    ("mat4", "matrix types are not translated"),
    ("mat2x2", "matrix types are not translated"),
    ("mat3x3", "matrix types are not translated"),
    ("mat4x4", "matrix types are not translated"),
    ("mat2x3", "matrix types are not translated"),
    ("mat3x2", "matrix types are not translated"),
    ("mat2x4", "matrix types are not translated"),
    ("mat4x2", "matrix types are not translated"),
    ("mat3x4", "matrix types are not translated"),
    ("mat4x3", "matrix types are not translated"),
    ("sampler2D", "only `source` can be sampled"),
    ("sampler3D", "only `source` can be sampled"),
    ("samplerCube", "only `source` can be sampled"),
    ("uniform", "declare nothing of your own; the eight numbers are u0 to u7"),
    ("varying", "there are no varyings"),
    ("attribute", "there are no attributes"),
    ("layout", "there are no layout qualifiers"),
    ("gl_FragCoord", "the fragment position is not available; use dil_TexCoord0"),
    ("gl_PointCoord", "there are no points"),
    ("gl_FragDepth", "depth is not written"),
    ("textureSize", "only texture(source, coordinate) is translated"),
    ("texelFetch", "only texture(source, coordinate) is translated"),
    ("textureLod", "only texture(source, coordinate) is translated"),
    ("textureGrad", "only texture(source, coordinate) is translated"),
    ("textureOffset", "only texture(source, coordinate) is translated"),
    ("lessThan", "the vector comparison functions are not translated"),
    ("greaterThan", "the vector comparison functions are not translated"),
    ("lessThanEqual", "the vector comparison functions are not translated"),
    ("greaterThanEqual", "the vector comparison functions are not translated"),
    ("equal", "the vector comparison functions are not translated"),
    ("notEqual", "the vector comparison functions are not translated"),
    ("any", "any() and all() are not translated"),
    ("all", "any() and all() are not translated"),
    ("struct", "declare no types of your own"),
    ("switch", "write an if/else chain"),
    ("case", "write an if/else chain"),
    ("default", "write an if/else chain"),
];

/// What DIL's own shaders may say that a ShaderEffect may not.
fn builtin_allows(w: &[u8]) -> bool {
    matches!(w, b"mat4" | b"sampler2D" | b"uniform" | b"layout")
}

pub fn fail_at(line: i32, what: &str) -> String {
    format!("line {line}: {what}")
}

pub fn check_subset(tk: &[Tk], opt: &Options) -> Result<(), String> {
    let n = tk.len();
    let next_real = |mut from: usize| {
        while from < n && (tk[from].kind == T::Space || tk[from].kind == T::Comment) {
            from += 1;
        }
        from
    };
    let mut i = 0;
    while i < n {
        let t = &tk[i];
        match t.kind {
            T::Space | T::Comment | T::Number => {
                i += 1;
                continue;
            }
            T::Punct => {
                // `^^` is valid GLSL, but HLSL has no logical exclusive or, and one subset for
                // every backend leaves it out.
                if t.text == b"^" && i + 1 < n && tk[i + 1].kind == T::Punct && tk[i + 1].text == b"^" {
                    return Err(fail_at(t.line, "`^^` is outside the ShaderEffect subset: HLSL has no logical exclusive or; write `(a) != (b)`"));
                }
                i += 1;
                continue;
            }
            T::Preproc => {
                // The version and extension lines belong to GLSL only and are dropped;
                // everything else is refused, since dilc compiles the shader for every backend
                // itself and carries no preprocessor.
                if t.text.starts_with(b"#version") || t.text.starts_with(b"#extension") {
                    i += 1;
                    continue;
                }
                return Err(fail_at(
                    t.line,
                    &format!("the preprocessor line `{}` is outside the ShaderEffect subset: nothing preprocesses the shader; write the value out", source_text(&t.text)),
                ));
            }
            T::Ident => {}
        }

        let w = t.text.as_slice();
        if matches!(w, b"lowp" | b"mediump" | b"highp") {
            i += 1;
            continue;
        }
        if w == b"precision" {
            // `precision mediump float;` -- the whole statement goes.
            while i < n && !(tk[i].kind == T::Punct && tk[i].text == b";") {
                i += 1;
            }
            i += 1;
            continue;
        }
        let ws = source_text(w);
        if let Some(&(_, why)) = UNSUPPORTED.iter().find(|u| u.0.as_bytes() == w)
            && !why.is_empty()
            && !(opt.builtin && builtin_allows(w))
        {
            return Err(fail_at(t.line, &format!("`{ws}` is outside the ShaderEffect subset: {why}; see \"Layers and effects\" in dil/README.md")));
        }
        if w == b"gl_FragColor" {
            // GLSL ES 1.00's output; the 3.00 a ShaderEffect is written in has none.
            return Err(fail_at(t.line, "`gl_FragColor` is GLSL ES 1.00's; a ShaderEffect writes its colour to `fColor`"));
        }
        if w.starts_with(b"gl_") && !((opt.builtin || opt.vertex) && w == b"gl_Position") {
            return Err(fail_at(t.line, &format!("`{ws}` is outside the ShaderEffect subset")));
        }

        // texture(source, uv) / texture2D(source, uv)
        if w == b"texture" || w == b"texture2D" {
            // A ShaderEffect's vertex stage has nothing to sample (dilc review pass 2,
            // 2026-10-18).
            if opt.vertex && !opt.builtin {
                return Err(fail_at(t.line, "a ShaderEffect's vertex stage samples nothing; texture() belongs in the fragment stage"));
            }
            let open = next_real(i + 1);
            let arg = if open < n { next_real(open + 1) } else { n };
            let comma = if arg < n { next_real(arg + 1) } else { n };
            let mut name_ok = arg < n && if opt.builtin { tk[arg].kind == T::Ident } else { tk[arg].text == b"source" };
            if !name_ok
                && arg < n
                && let Some(iface) = opt.iface
            {
                name_ok = iface.samplers.iter().any(|s| tk[arg].text == s.name.as_bytes());
            }
            if open >= n || tk[open].text != b"(" || !name_ok || comma >= n || tk[comma].text != b"," {
                return Err(fail_at(t.line, "texture() may only sample `source` or a `uniform sampler2D` the shader declares, as texture(source, coordinate)"));
            }
            i = comma + 1; // skips `( source ,`
            continue;
        }
        i += 1;
    }
    Ok(())
}
