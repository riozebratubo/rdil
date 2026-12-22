//! rdilc's side of the GLSL-subset parity check (tools/image-parity/README.md, -Glsl):
//! the lines tools/image-parity/glsl_dump.cpp prints from dilc's front end, for every
//! shader text named on stdin. With `--full <file>` it prints F's text whole.

use rdilc::glsl::ast::{Options, Type};
use rdilc::glsl::gles::glsl_to_gles;
use rdilc::glsl::parser_stmts::parse;
use rdilc::glsl::{EffectIface, effect_interface, effect_interface_vertex};
use rdilc::loader::{source_bytes, source_text};
use std::fmt::Write as _;
use std::io::{BufRead, Write};

fn fnv(b: &[u8]) -> u64 {
    let mut h = 1469598103934665603u64;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r', '\t'], " ")
}

fn ok_text(s: &str) -> String {
    let b = source_bytes(s);
    format!("ok:{}:{:016x}", b.len(), fnv(&b))
}

/// The HLSL translator: the body and the whole program around it.
fn hlsl(text: &str, f: Option<&EffectIface>, vertex: bool) -> String {
    use rdilc::glsl::hlsl::{glsl_to_hlsl, hlsl_program, hlsl_vertex_program};
    match glsl_to_hlsl(text, f, vertex) {
        Ok(b) => format!("{}:{}", ok_text(&b), ok_text(&if vertex { hlsl_vertex_program(&b) } else { hlsl_program(&b) })),
        Err(e) => format!("err:{}", one_line(&e)),
    }
}

/// The MSL translator: the library, plus a built-in's uniform layout.
fn msl_text(r: Result<rdilc::glsl::msl::MslOut, String>) -> String {
    match r {
        Ok(m) => {
            let mut u = m.uniform_size.to_string();
            for x in &m.uniforms {
                u += &format!(";{},{},{}", x.name, x.offset, x.size);
            }
            format!("{}:{}", ok_text(&m.source), ok_text(&u))
        }
        Err(e) => format!("err:{}", one_line(&e)),
    }
}

/// The SPIR-V translator: the module's words (little-endian bytes), plus a built-in's block.
fn spirv_text(r: Result<rdilc::glsl::spirv::SpirvOut, String>) -> String {
    match r {
        Ok(m) => {
            let bytes: Vec<u8> = m.words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let mut u = m.uniform_size.to_string();
            for x in &m.uniforms {
                u += &format!(";{},{},{}", x.name, x.offset, x.size);
            }
            format!("{}:{}", ok_text(&rdilc::loader::source_text(&bytes)), ok_text(&u))
        }
        Err(e) => format!("err:{}", one_line(&e)),
    }
}

fn gles(text: &str, f: Option<&EffectIface>, vertex: bool) -> String {
    match glsl_to_gles(text, f, vertex) {
        Ok(s) => ok_text(&s),
        Err(e) => format!("err:{}", one_line(&e)),
    }
}

fn type_text(t: &Type) -> String {
    format!("{}.{}.{}", t.base as i32, t.n, t.mat4 as i32)
}

fn parsed(text: &str, o: &Options, vertex: bool) -> String {
    let r = parse(text, o, vertex);
    if !r.ok {
        return format!("err:{}", one_line(&r.error));
    }
    let mut s = String::new();
    for f in &r.facts {
        let fi = f.func.map_or(-1, |x| x as i64);
        let _ = write!(s, "{},{},{},{},{},{};", f.pos, f.kind as i32, fi, f.name, type_text(&f.arg), f.value);
    }
    s.push('|');
    for w in &r.wraps {
        let _ = write!(s, "{},{},{},{};", w.begin, w.end, w.open, w.close);
    }
    s.push('|');
    for v in &r.vec_compares {
        let _ = write!(s, "{},{},{};", v.begin, v.end, v.eq as i32);
    }
    s.push('|');
    for d in &r.do_loops {
        let _ = write!(s, "{},{},{},{},{};", d.do_pos, d.while_pos, d.cond_begin, d.cond_end, d.semi_pos);
    }
    let _ = write!(s, "|{},{},{}", r.shader.vars.len(), r.shader.funcs.len(), r.shader.globals.len());
    ok_text(&s)
}

fn main() {
    // the stack rdilc itself runs on (stack.rs): deep shaders recurse deep
    rdilc::stack::run_with_stack(rdilc::stack::COMPILER_STACK, dump);
}

fn dump() {
    let args: Vec<String> = std::env::args().collect();
    let mut out = std::io::BufWriter::new(std::io::stdout());
    if args.len() == 3 && args[1] == "--full" {
        let text = source_text(&std::fs::read(&args[2]).expect("the file"));
        let s = glsl_to_gles(&text, None, false).unwrap_or_else(|e| e);
        out.write_all(&source_bytes(&s)).unwrap();
        return;
    }
    for line in std::io::stdin().lock().lines() {
        let path = line.expect("stdin");
        let path = path.trim_end_matches('\r').trim_start_matches('\u{feff}');
        if path.is_empty() {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            writeln!(out, "{path}\tunreadable").unwrap();
            continue;
        };
        let text = source_text(&bytes);
        let mut l = path.to_string();
        l += &format!("\tF {}", gles(&text, None, false));
        l += &format!("\tV {}", gles(&text, None, true));
        l += &format!("\tH {}", hlsl(&text, None, false));
        l += &format!("\tHV {}", hlsl(&text, None, true));
        {
            use rdilc::glsl::msl::*;
            l += &format!("\tM {}", msl_text(glsl_to_msl(&text, None)));
            l += &format!("\tMB {}", msl_text(builtin_to_msl(&text, MslStage::Fragment, "x", 2)));
            l += &format!("\tMBV {}", msl_text(builtin_to_msl(&text, MslStage::Vertex, "x", 0)));
            l += &format!("\tME {}", msl_text(effect_builtin_to_msl(&text, "x")));
            use rdilc::glsl::spirv::*;
            l += &format!("\tS {}", spirv_text(glsl_to_spirv(&text, None)));
            l += &format!("\tSB {}", spirv_text(builtin_to_spirv(&text, SpirvStage::Fragment, 2)));
            l += &format!("\tSBV {}", spirv_text(builtin_to_spirv(&text, SpirvStage::Vertex, 0)));
        }
        let mut f = EffectIface::default();
        match effect_interface(&text, &mut f) {
            Err(e) => l += &format!("\tI err:{}\tHI -\tMI -\tSI -\tIV -", one_line(&e)),
            Ok(stripped) => {
                l += &format!("\tI {}", gles(&stripped, Some(&f), false));
                l += &format!("\tHI {}", hlsl(&stripped, Some(&f), false));
                l += &format!("\tMI {}", msl_text(rdilc::glsl::msl::glsl_to_msl(&stripped, Some(&f))));
                l += &format!("\tSI {}", spirv_text(rdilc::glsl::spirv::glsl_to_spirv(&stripped, Some(&f))));
                match effect_interface_vertex(&text, &mut f) {
                    Err(e) => l += &format!("\tIV err:{}", one_line(&e)),
                    Ok(vs) => l += &format!("\tIV {}", gles(&vs, Some(&f), true)),
                }
            }
        }
        l += &format!("\tP {}", parsed(&text, &Options::default(), false));
        let b = Options { builtin: true, ..Options::default() };
        l += &format!("\tB {}", parsed(&text, &b, false));
        l += &format!("\tBV {}", parsed(&text, &b, true));
        l.push('\n');
        out.write_all(&source_bytes(&l)).unwrap();
    }
}
