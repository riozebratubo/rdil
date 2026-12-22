//! DIL's built-in shaders, in GLSL, for `rdilc --spirv-builtins <out>` and
//! `rdilc --msl-builtins <out>` (dil_builtin_shaders.cpp).
//!
//! The GL backend compiles the same programs from its own GLSL strings at run time. The
//! Vulkan and Metal backends have no GLSL compiler, so the compiler emits these as SPIR-V and
//! as MSL when the library is built. They are the GL shaders, line for line, in the subset the
//! front end accepts: every fragment shader declares the same loose uniforms, so one std140
//! block (set 0, binding 1) serves them all and the backend writes it once.
//!
//! The output is by the file's extension (DECISIONS.md D15): `.h` is dilc's C++ header, byte
//! for byte; `.rs` is the same words and sources as a Rust module, for rdil's backends.
//! Update DIL's dil_builtin_shaders.cpp and this file together.

use super::msl::{MslOut, MslStage, builtin_to_msl, effect_builtin_to_msl};
use super::spirv::{SpirvOut, SpirvStage, builtin_to_spirv, glsl_to_spirv};
use rdil_shaders::variant_glsl as v;

const VERTEX: &str = concat!(
    "uniform mat4 uProj;\n",
    "layout(location = 0) in vec2 aPos;\n",
    "layout(location = 1) in vec2 aUV;\n",
    "layout(location = 2) in vec4 aCol;\n",
    "out highp vec2 vUV;\n",
    "out lowp  vec4 vCol;\n",
    "void main()\n",
    "{\n",
    "    vUV = aUV;\n",
    "    vCol = aCol;\n",
    "    gl_Position = uProj * vec4(aPos, 0.0, 1.0);\n",
    "}\n",
);

/// What every fragment built-in declares (the GL backend's effect uniforms, plus uPremulSrc
/// from the main fragment shader).
const FRAGMENT_INTERFACE: &str = concat!(
    "uniform sampler2D uTex;\n",
    "uniform highp vec2  uStep;\n",
    "uniform highp float uRadius;\n",
    "uniform highp float uAmount;\n",
    "uniform lowp  vec4  uColor;\n",
    "uniform highp vec2  uOffset;\n",
    "uniform lowp float  uPremulSrc;\n",
    // A shader variant's 64 bytes: four vec4s, as the subset has no arrays.
    "uniform highp vec4  uP0;\n",
    "uniform highp vec4  uP1;\n",
    "uniform highp vec4  uP2;\n",
    "uniform highp vec4  uP3;\n",
    "in highp vec2 vUV;\n",
    "in lowp  vec4 vCol;\n",
    "out lowp vec4 fColor;\n",
    "lowp vec3 straight(lowp vec4 p) { return p.a > 0.0001 ? p.rgb / p.a : vec3(0.0); }\n",
);

const MAIN_FRAGMENT: &str = concat!("void main()\n", "{\n", "    fColor = vCol * texture(uTex, vUV);\n", "}\n",);

const BLUR: &str = concat!(
    "const int kMax = 24;\n",
    "void main()\n",
    "{\n",
    "    highp float r   = max(uRadius, 0.0);\n",
    "    highp float s   = max(r * 0.5, 0.5);\n",
    "    highp float inv = 1.0 / (2.0 * s * s);\n",
    "    highp vec4  sum  = texture(uTex, vUV);\n",
    "    highp float wsum = 1.0;\n",
    "    for (int i = 1; i <= kMax; ++i)\n",
    "    {\n",
    "        highp float d = float(i);\n",
    "        if (d > r * 1.5) break;\n",
    "        highp float w = exp(-d * d * inv);\n",
    "        sum  += (texture(uTex, vUV + uStep * d) + texture(uTex, vUV - uStep * d)) * w;\n",
    "        wsum += 2.0 * w;\n",
    "    }\n",
    "    fColor = vCol * (sum / wsum);\n",
    "}\n",
);

const SHADOW: &str = concat!(
    "void main()\n",
    "{\n",
    "    highp float a = texture(uTex, vUV - uOffset).a * uColor.a;\n",
    "    fColor = vCol * vec4(uColor.rgb * a, a);\n",
    "}\n",
);

/// A ShaderEffect that draws its layer as it is: what the Vulkan backend runs when an
/// effect's own SPIR-V is missing. Written as an effect body.
const EFFECT_PASSTHROUGH: &str = "void main() { fColor = texture(source, dil_TexCoord0); }\n";

/// The second texture of a variant that reads two (the backdrop copy, the mask), at binding
/// 3: 1 and 2 are the uniform blocks. Metal reads it as [[texture(3)]].
const TEX1: &str = "layout(binding = 3) uniform sampler2D uTex1;\n";

struct Source {
    name: &'static str,
    stage: SpirvStage,
    text: String,
    /// a ShaderEffect body, not a full built-in
    effect: bool,
}

fn sources() -> Vec<Source> {
    let fi = FRAGMENT_INTERFACE;
    let frag = |name, text: String| Source { name, stage: SpirvStage::Fragment, text, effect: false };
    vec![
        Source { name: "MainVert", stage: SpirvStage::Vertex, text: VERTEX.into(), effect: false },
        frag("MainFrag", format!("{fi}{MAIN_FRAGMENT}")),
        frag("BlurFrag", format!("{fi}{BLUR}")),
        frag("ShadowFrag", format!("{fi}{SHADOW}")),
        Source { name: "EffectPassthroughFrag", stage: SpirvStage::Fragment, text: EFFECT_PASSTHROUGH.into(), effect: true },
        // The shader variants, in the same interface: a backend registers one
        // only where the feature that draws with it is linked.
        frag("GradientFrag", format!("{fi}{}", v::GRADIENT)),
        frag("RoundClipFrag", format!("{fi}{}", v::ROUND_CLIP)),
        frag("BlendShaderFrag", format!("{fi}{TEX1}{}", v::BLEND_SHADER)),
        // A Canvas pattern.
        frag("PatternFrag", format!("{fi}{}", v::PATTERN)),
        // A box shadow worked out per pixel.
        frag("BoxShadowFrag", format!("{fi}{}", v::BOX_SHADOW)),
        // Distance-field glyphs.
        frag("SdfTextFrag", format!("{fi}{}", v::SDF_TEXT)),
        // The graphics work's effects.
        frag("ColorMatrixFrag", format!("{fi}{}", v::COLOR_MATRIX)),
        frag("OpacityMaskFrag", format!("{fi}{TEX1}{}", v::OPACITY_MASK)),
        frag("InnerShadowFrag", format!("{fi}{TEX1}{}", v::INNER_SHADOW)),
    ]
}

/// "MainVert" -> "MAIN_VERT", "uStep" -> "U_STEP": a name of the C++ header as a Rust const.
fn upper_snake(name: &str) -> String {
    let mut s = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            s.push('_');
        }
        s.push(c.to_ascii_uppercase());
    }
    s
}

fn is_rust(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".rs")
}

fn write(path: &str, out: &str) -> Result<(), String> {
    std::fs::write(path, crate::loader::source_bytes(out)).map_err(|_| format!("cannot write {path}"))
}

/// DIL's built-in shaders as SPIR-V 1.0: dilc's header for `.h`, a Rust module for `.rs`.
pub fn write_builtin_header(path: &str) -> Result<(), String> {
    let rust = is_rust(path);
    let mut out = String::new();
    if rust {
        out += "// Generated by `rdilc --spirv-builtins`: DIL's built-in shaders as SPIR-V 1.0\n\
                // (rdilc/src/glsl/builtin_shaders.rs holds the GLSL). Do not edit.\n\
                //\n\
                // Interface: the vertex shader reads locations 0..2 (aPos, aUV, aCol), writes\n\
                // vUV (0) and vCol (1), and takes `uProj` from a uniform block at set 0,\n\
                // binding 2. Every fragment shader samples a combined image sampler at set 0,\n\
                // binding 0 and takes its numbers from one std140 block at set 0, binding 1 (the\n\
                // offsets below); the ShaderEffect passthrough has the effect interface instead\n\
                // (a ShaderEffect's own SPIR-V does too): binding 1 is\n\
                // { vec4 u[4]; float dil_Opacity; } at offsets 0 and 64.\n\n";
    } else {
        out += "// Generated by `dilc --spirv-builtins`: DIL's built-in shaders as SPIR-V 1.0\n\
                // (dil/compiler/dil_builtin_shaders.cpp holds the GLSL). Do not edit.\n\
                //\n\
                // Interface (see dil_spirv.h): the vertex shader reads locations 0..2\n\
                // (aPos, aUV, aCol), writes vUV (0) and vCol (1), and takes `uProj` from a\n\
                // uniform block at set 0, binding 2. Every fragment shader samples a combined\n\
                // image sampler at set 0, binding 0 and takes its numbers from one std140 block\n\
                // at set 0, binding 1 (the offsets below); the ShaderEffect passthrough has the\n\
                // effect interface instead (a ShaderEffect's own SPIR-V does too): binding 1 is\n\
                // { vec4 u[4]; float dil_Opacity; } at offsets 0 and 64.\n\
                #pragma once\n\n#include <cstdint>\n\nnamespace dil {\nnamespace gpu {\nnamespace spirv {\n\n";
    }
    let mut frag_layout = SpirvOut::default();
    for s in sources() {
        let r = if s.effect { glsl_to_spirv(&s.text, None) } else { builtin_to_spirv(&s.text, s.stage, 0) };
        let r = r.map_err(|e| format!("the built-in shader {}: {e}", s.name))?;
        if s.name == "MainFrag" {
            frag_layout = r.clone();
        } else if !s.effect && s.stage == SpirvStage::Fragment && r.uniforms.len() != frag_layout.uniforms.len() {
            return Err(format!("the built-in shader {} does not share the fragment uniform block", s.name));
        }
        out += &if rust { format!("pub const {}: &[u32] = &[", upper_snake(s.name)) } else { format!("inline constexpr uint32_t k{}[] = {{", s.name) };
        for (i, w) in r.words.iter().enumerate() {
            out += &format!("{}0x{w:08x},", if i % 8 == 0 { "\n    " } else { " " });
        }
        out += if rust { "\n];\n\n" } else { "\n};\n\n" };
    }
    out += "// The fragment built-ins' uniform block (std140, set 0, binding 1).\n";
    if rust {
        out += &format!("pub const FRAG_UNIFORM_SIZE: u32 = {};\n", frag_layout.uniform_size);
        for u in &frag_layout.uniforms {
            out += &format!("pub const FRAG_UNIFORM_{}: u32 = {};   // {} bytes\n", upper_snake(&u.name), u.offset, u.size);
        }
    } else {
        out += &format!("inline constexpr uint32_t kFragUniformSize = {};\n", frag_layout.uniform_size);
        for u in &frag_layout.uniforms {
            out += &format!("inline constexpr uint32_t kFragUniform_{} = {};   // {} bytes\n", u.name, u.offset, u.size);
        }
        out += "\n} // namespace spirv\n} // namespace gpu\n} // namespace dil\n";
    }
    write(path, &out)
}

/// `text` as a string literal, one source line per piece (C++: no raw strings, as MSVC
/// limits the length of one literal, not of adjacent ones; Rust: pieces of a concat!).
fn string_pieces(text: &str, indent: &str, rust: bool) -> String {
    let mut out = String::new();
    let mut line = String::new();
    let sep = if rust { "," } else { "" };
    for c in text.chars() {
        if c == '\\' || c == '"' {
            line.push('\\');
        }
        if c == '\n' {
            out += &format!("{indent}\"{line}\\n\"{sep}\n");
            line.clear();
            continue;
        }
        line.push(c);
    }
    if !line.is_empty() {
        out += &format!("{indent}\"{line}\"{sep}\n");
    }
    out
}

/// DIL's built-in shaders as Metal Shading Language source: dilc's header for `.h`, a Rust
/// module for `.rs`.
pub fn write_msl_builtin_header(path: &str) -> Result<(), String> {
    let rust = is_rust(path);
    let mut out = String::new();
    out += if rust { "// Generated by `rdilc --msl-builtins`: DIL's built-in shaders as Metal Shading\n" } else { "// Generated by `dilc --msl-builtins`: DIL's built-in shaders as Metal Shading\n" };
    out += if rust {
        "// Language 2.1 source (rdilc/src/glsl/builtin_shaders.rs holds the GLSL). Do\n"
    } else {
        "// Language 2.1 source (dil/compiler/dil_builtin_shaders.cpp holds the GLSL). Do\n"
    };
    out += "// not edit.\n\
            //\n\
            // Each kMsl<Name> is a complete library whose entry point is dil_<Name>; the\n\
            // rest of it lives in namespace dil_<Name>_ns, so they may also be concatenated\n\
            // into one library. Interface (see dil_msl.h): the vertex shader reads\n\
            // [[attribute(0..2)]] (aPos, aUV, aCol; vertex buffer 0), writes vUV\n\
            // [[user(locn0)]] and vCol [[user(locn1)]], and takes `uProj` from a struct at\n\
            // [[buffer(1)]] (kVertUniform*). Every fragment shader samples [[texture(0)]] with\n\
            // [[sampler(0)]] and takes its numbers from one struct at [[buffer(0)]], laid out\n\
            // as SPIR-V's std140 block (the kFragUniform* offsets below). The ShaderEffect\n\
            // passthrough has the effect interface instead (a ShaderEffect's own MSL does\n\
            // too): DilEffectIn [[stage_in]], source [[texture(0)]] + [[sampler(0)]], and\n\
            // DilEffectU { float4 u[4]; float dil_Opacity; } at [[buffer(0)]], offsets 0, 64.\n";
    if !rust {
        out += "#pragma once\n\n#include <cstdint>\n\nnamespace dil {\nnamespace gpu {\nnamespace msl {\n\n";
    } else {
        // the comment by the Rust names
        out = out.replace("kMsl<Name>", "MSL_<NAME>").replace("(kVertUniform*)", "(VERT_UNIFORM_*)").replace("the kFragUniform* offsets", "the FRAG_UNIFORM_* offsets");
        out.push('\n');
    }
    let (mut frag_layout, mut vert_layout) = (MslOut::default(), MslOut::default());
    for s in sources() {
        let stage = if s.stage == SpirvStage::Vertex { MslStage::Vertex } else { MslStage::Fragment };
        let r = if s.effect { effect_builtin_to_msl(&s.text, s.name) } else { builtin_to_msl(&s.text, stage, s.name, 0) };
        let r = r.map_err(|e| format!("the built-in shader {}: {e}", s.name))?;
        if s.name == "MainFrag" {
            frag_layout = r.clone();
        } else if s.name == "MainVert" {
            vert_layout = r.clone();
        } else if !s.effect && stage == MslStage::Fragment && r.uniforms.len() != frag_layout.uniforms.len() {
            return Err(format!("the built-in shader {} does not share the fragment uniform struct", s.name));
        }
        out += &format!("// entry point: dil_{}\n", s.name);
        if rust {
            out += &format!("pub const MSL_{}: &str = concat!(\n{});\n\n", upper_snake(s.name), string_pieces(&r.source, "    ", true));
        } else {
            out += &format!("inline constexpr char kMsl{}[] =\n{}    ;\n\n", s.name, string_pieces(&r.source, "    ", false));
        }
    }
    let layout = |out: &mut String, what: &str, l: &MslOut| {
        if rust {
            *out += &format!("pub const {what}_UNIFORM_SIZE: u32 = {};\n", l.uniform_size);
            for u in &l.uniforms {
                *out += &format!("pub const {what}_UNIFORM_{}: u32 = {};   // {} bytes\n", upper_snake(&u.name), u.offset, u.size);
            }
        } else {
            let w = if what == "FRAG" { "Frag" } else { "Vert" };
            *out += &format!("inline constexpr uint32_t k{w}UniformSize = {};\n", l.uniform_size);
            for u in &l.uniforms {
                *out += &format!("inline constexpr uint32_t k{w}Uniform_{} = {};   // {} bytes\n", u.name, u.offset, u.size);
            }
        }
    };
    out += "// The fragment built-ins' uniform struct ([[buffer(0)]]; std140's offsets).\n";
    layout(&mut out, "FRAG", &frag_layout);
    out += "\n// The vertex shader's uniform struct ([[buffer(1)]]).\n";
    layout(&mut out, "VERT", &vert_layout);
    if !rust {
        out += "\n} // namespace msl\n} // namespace gpu\n} // namespace dil\n";
    }
    write(path, &out)
}
