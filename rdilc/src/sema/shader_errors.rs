//! A shader translator's error where it belongs (dil_sema.cpp 5198..5232): shader_error(),
//! shader_error_at().

use super::run::Sema;
use crate::ast::*;
use crate::diag::Loc;

impl Sema<'_> {
    /// A shader translator's "line N: what" at the line of the FILE it is on (dilc review
    /// 2026-10-19): N counts the block's lines with the `fragment {` / `vertex {` line (or the
    /// string's first) as line 1. Anything else stays where the shader is written.
    pub fn shader_error(&mut self, f: &mut File, el: ElemId, k: usize, prefix: &str, error: &str) {
        let a = &f.elem(el).props[k];
        let at = a.value.as_deref().filter(|v| v.loc.line > 0).map_or(a.loc, |v| v.loc);
        let fallback = a.loc;
        self.shader_error_at(at, fallback, prefix, error);
    }

    pub fn shader_error_at(&mut self, mut at: Loc, fallback: Loc, prefix: &str, error: &str) {
        if let Some(rest) = error.strip_prefix("line ") {
            // (strtol: leading space and a sign are taken; digits, then a ':')
            let t = rest.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
            let (neg, t) = match t.as_bytes().first() {
                Some(b'-') => (true, &t[1..]),
                Some(b'+') => (false, &t[1..]),
                _ => (false, t),
            };
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && t.as_bytes().get(digits) == Some(&b':') {
                let ln: i64 = t[..digits].parse::<i64>().unwrap_or(i64::MAX) * if neg { -1 } else { 1 };
                if ln >= 1 {
                    let rest = &t[digits + 1..];
                    let rest = rest.strip_prefix(' ').unwrap_or(rest);
                    if ln > 1 {
                        at.line += (ln - 1) as i32;
                        at.col = 1;
                    }
                    self.d.error(at, format!("{prefix}{rest}"));
                    return;
                }
            }
        }
        self.d.error(fallback, format!("{prefix}{error}"));
    }

    /// The shader re-emitted as GLSL for the GL backend (dil_glsl_subset.cpp's
    /// glsl_to_gles, through the shared front end).
    pub fn glsl_to_gles(&self, src: &str, iface: Option<&crate::glsl::EffectIface>, vert: bool) -> Result<String, String> {
        crate::glsl::gles::glsl_to_gles(src, iface, vert)
    }
}
