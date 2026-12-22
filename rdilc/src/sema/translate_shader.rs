//! A ShaderEffect's shaders for the backends without GLSL (dil_sema.cpp 5016..5200):
//! translate_shader_effect() (the fragment: HLSL, SPIR-V, MSL) and translate_shader_vertex(),
//! each behind the flag that wants it. The shared front end has already run
//! on every build (glsl_to_gles, component_shape.rs), so nothing goes unchecked.

use super::effects::effect_kind_info;
use super::run::Sema;
use crate::ast::*;
use crate::glsl::hlsl::{compile_hlsl, glsl_to_hlsl, hlsl_program, hlsl_vertex_program};
use crate::glsl::msl::{MslStage, builtin_to_msl, glsl_to_msl};
use crate::glsl::spirv::{SpirvStage, builtin_to_spirv, glsl_to_spirv};
use crate::glsl::{effect_vertex_builtin_text, effect_vertex_prefix_lines};
use std::path::Path;

/// The numbers of the files the dump directories get (dilc's dump_serial_ ...).
#[derive(Clone, Debug, Default)]
pub struct ShaderSerials {
    pub dump: i32,
    pub spirv: i32,
    pub msl: i32,
    pub vdump: i32,
    pub vspirv: i32,
    pub vmsl: i32,
}

/// `bytes` into `dir`/`name`, the directory made first; failures are dilc's: silent.
fn write_into(dir: &str, name: String, bytes: &[u8]) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(Path::new(dir).join(name), bytes);
}

fn words_bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn next(n: &mut i32) -> i32 {
    let v = *n;
    *n += 1;
    v
}

impl Sema<'_> {
    /// The fragment (`frag`) or vertex stage of the ShaderEffect property `k` of `el`.
    pub fn translate_shader(&mut self, f: &mut File, el: ElemId, k: usize, kind: &str, frag: bool) {
        if frag {
            self.translate_shader_effect(f, el, k, kind);
        } else {
            self.translate_shader_vertex(f, el, k, kind);
        }
    }

    /// A ShaderEffect's `fragment { }` for Direct3D 11, SPIR-V and MSL.
    fn translate_shader_effect(&mut self, f: &mut File, el: ElemId, k: usize, kind: &str) {
        // Its own uniforms and samplers: the translators read the text without
        // their declarations and the layout effect_kind() made.
        let ki = effect_kind_info(kind);
        let iface = ki.map(|k| &k.iface);
        let a = &f.elem(el).props[k];
        let Some(value) = a.value.as_deref().filter(|v| v.kind == ExprKind::StringLit) else {
            self.d.error(a.loc, "on Windows a ShaderEffect's shader has to be written out as fragment { } (or a string literal): it is translated to HLSL when dilc runs");
            return;
        };
        let src = ki.map_or_else(|| value.text.clone(), |k| k.stripped.clone());
        let opt = self.opt;
        // HLSL only for a flag that wants it (dilc review 2026-10-19).
        let want_hlsl = !opt.hlsl_dump.is_empty() || !opt.hlsl_fxc.is_empty();
        let mut body = String::new();
        if want_hlsl {
            match glsl_to_hlsl(&src, iface, false) {
                Ok(b) => body = b,
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect: ", &e),
            }
        }
        if !opt.hlsl_dump.is_empty() {
            let n = next(&mut self.shader_serials.dump);
            write_into(&opt.hlsl_dump, format!("hlsl{n}.hlsl"), hlsl_program(&body).as_bytes());
        }
        if !opt.spirv_dir.is_empty() {
            match glsl_to_spirv(&src, iface) {
                Ok(sr) => {
                    let n = next(&mut self.shader_serials.spirv);
                    write_into(&opt.spirv_dir, format!("shader{n}.spv"), &words_bytes(&sr.words));
                }
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect: ", &e),
            }
        }
        if opt.spirv_embed {
            match glsl_to_spirv(&src, iface) {
                Ok(sr) => f.elem_mut(el).props[k].spirv_words = sr.words,
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect: ", &e),
            }
        }
        if !opt.msl_dir.is_empty() || opt.msl_embed {
            match glsl_to_msl(&src, iface) {
                Ok(mr) => {
                    if !opt.msl_dir.is_empty() {
                        let n = next(&mut self.shader_serials.msl);
                        write_into(&opt.msl_dir, format!("shader{n}.metal"), mr.source.as_bytes());
                    }
                    if opt.msl_embed {
                        f.elem_mut(el).props[k].msl_source = mr.source;
                    }
                }
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect: ", &e),
            }
        }
        if opt.hlsl_fxc.is_empty() {
            return; // checked, not compiled
        }
        match compile_hlsl(&opt.hlsl_fxc, &hlsl_program(&body), "ps_4_0", "ps_custom") {
            Ok(bytes) => f.elem_mut(el).props[k].hlsl_bytecode = bytes,
            Err(err) => {
                let loc = f.elem(el).props[k].loc;
                self.d.error(loc, format!("ShaderEffect: fxc refused the HLSL dilc made from this shader:\n{err}"));
            }
        }
    }

    /// A ShaderEffect's vertex stage: HLSL through the effect translator and
    /// fxc (vs_4_0); SPIR-V and MSL through the built-in translators, from the text rewritten
    /// as a built-in vertex shader.
    fn translate_shader_vertex(&mut self, f: &mut File, el: ElemId, k: usize, kind: &str) {
        let Some(ki) = effect_kind_info(kind) else { return };
        if f.elem(el).props[k].value.is_none() {
            return;
        }
        let opt = self.opt;
        let want_hlsl = !opt.hlsl_dump.is_empty() || !opt.hlsl_fxc.is_empty();
        let mut body = String::new();
        if want_hlsl {
            match glsl_to_hlsl(&ki.vstripped, Some(&ki.iface), true) {
                Ok(b) => body = b,
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect vertex: ", &e),
            }
        }
        // The vertex stage reaches the dump directories too (dilc review 2026-10-19), as
        // hlsl<N>.vert.hlsl, shader<N>.vert.spv, shader<N>.vert.metal.
        if !opt.hlsl_dump.is_empty() {
            let n = next(&mut self.shader_serials.vdump);
            write_into(&opt.hlsl_dump, format!("hlsl{n}.vert.hlsl"), hlsl_vertex_program(&body).as_bytes());
        }
        let built = effect_vertex_builtin_text(&ki.iface, &ki.vstripped);
        // "line N" in a translator's error is shifted back to the user's vertex text.
        let voff = effect_vertex_prefix_lines(&ki.iface);
        if opt.spirv_embed || !opt.spirv_dir.is_empty() {
            match builtin_to_spirv(&built, SpirvStage::Vertex, voff) {
                Ok(sr) => {
                    if !opt.spirv_dir.is_empty() {
                        let n = next(&mut self.shader_serials.vspirv);
                        write_into(&opt.spirv_dir, format!("shader{n}.vert.spv"), &words_bytes(&sr.words));
                    }
                    if opt.spirv_embed {
                        f.elem_mut(el).props[k].spirv_words = sr.words;
                    }
                }
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect vertex: ", &e),
            }
        }
        if opt.msl_embed || !opt.msl_dir.is_empty() {
            match builtin_to_msl(&built, MslStage::Vertex, "EffectVert", voff) {
                Ok(mr) => {
                    if !opt.msl_dir.is_empty() {
                        let n = next(&mut self.shader_serials.vmsl);
                        write_into(&opt.msl_dir, format!("shader{n}.vert.metal"), mr.source.as_bytes());
                    }
                    if opt.msl_embed {
                        f.elem_mut(el).props[k].msl_source = mr.source;
                    }
                }
                Err(e) => return self.shader_error(f, el, k, "ShaderEffect vertex: ", &e),
            }
        }
        if opt.hlsl_fxc.is_empty() {
            return;
        }
        match compile_hlsl(&opt.hlsl_fxc, &hlsl_vertex_program(&body), "vs_4_0", "vs_custom") {
            Ok(bytes) => f.elem_mut(el).props[k].hlsl_bytecode = bytes,
            Err(err) => {
                let loc = f.elem(el).props[k].loc;
                self.d.error(loc, format!("ShaderEffect vertex: fxc refused the HLSL dilc made from this shader:\n{err}"));
            }
        }
    }
}
