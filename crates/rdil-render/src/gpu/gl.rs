//! The graphics backend on OpenGL (DIL's dil_gl.cpp): GLES 3 on the device and desktop GL
//! 3.3 -- one shader pair, one vertex format, one set of calls. DIL's reference backend:
//! its golden pictures are this one's.
//!
//! The host makes a context current, loads the entry points (`rdil_sys::gl::Gl`) and
//! hands them over with [`set_gl`] before [`init`]. Nothing here names a window system.
//!
//! Rules kept from DIL: one program and one texture unit for ordinary drawing; every
//! colour premultiplied, blending ONE, ONE_MINUS_SRC_ALPHA; layers drawn deepest first
//! into pooled targets and kept between frames while their key holds; effects compiled on
//! first use; the host's GL state asked for and put back only when it says it draws into
//! the context too (`DrawShared::gl_keep_host_state`).

use super::{Format, FrameStats};
use crate::draw::{
    BLUR_REACH, BackdropRegion, BlendFactor, BlendMode, CachedLayerSlot, CustomEffect, DrawCmd, DrawList, EffectKind, EffectParams, HeldTarget, Sampler, StencilMode, TextureId, VARIANT_COUNT, Variant, VariantParams, Vec2, backdrop_params,
    backdrop_region, blend_needs_shader, draw_shared, effect_mesh, f2i, layer_keys, match_layers, note_texture, pass_levels, porter_duff, run_before_render, scale_columns_dp, set_draw_shared, variant_shader,
};
use rdil_core::pod::bytes_of;
use rdil_sys::gl::{self as gl, Gl};
use std::cell::RefCell;
use std::ffi::CStr;
use std::rc::Rc;

fn complain(what: &str, detail: &str) {
    rdil_core::log::error("rdil", &format!("{what}: {detail}"));
}

/// One compiled effect: the program and where its uniforms are.
#[derive(Clone, Copy)]
struct Program {
    prog: u32,
    u_proj: i32,
    u_tex: i32,
    u_step: i32,
    u_radius: i32,
    u_amount: i32,
    u_color: i32,
    u_offset: i32,
    /// the custom shader's eight numbers
    u_u: i32,
    /// a variant's uP[4]
    u_p: i32,
    /// a variant's second texture (the backdrop); a ShaderEffect's first own
    u_tex1: i32,
    u_tex2: i32,
    u_tex3: i32,
    /// a ShaderEffect's vertex stage's dil_Matrix
    u_mat: i32,
}

impl Default for Program {
    fn default() -> Program {
        Program { prog: 0, u_proj: -1, u_tex: -1, u_step: -1, u_radius: -1, u_amount: -1, u_color: -1, u_offset: -1, u_u: -1, u_p: -1, u_tex1: -1, u_tex2: -1, u_tex3: -1, u_mat: -1 }
    }
}

/// A texture a layer was drawn into. Kept between frames and handed out by size: a
/// screen's layers are the same size every frame, so after the first one this allocates
/// nothing.
#[derive(Clone, Copy, Default)]
struct Target {
    tex: u32,
    fbo: u32,
    /// a renderbuffer, attached the first time a pass needs one
    stencil: u32,
    w: i32,
    h: i32,
    /// taken by a pass this frame
    busy: bool,
    /// holds a cached layer between frames
    held: bool,
    /// frames since it was last either
    idle: i32,
}

impl HeldTarget for Target {
    fn set_held(&mut self, held: bool) {
        self.held = held;
    }
}

struct Backend {
    gl: Option<Rc<Gl>>,
    program: u32,
    u_proj: i32,
    u_tex: i32,
    vbo: u32,
    ibo: u32,
    vao: u32,
    /// what a command with no texture samples
    white: u32,
    /// the built-in effects, indexed by EffectKind
    effects: [Program; 7],
    /// ShaderEffects, keyed by their source; and those with a vertex stage of their own,
    /// keyed by both texts
    custom: Vec<(String, Program)>,
    custom_vs: Vec<(String, Program)>,
    /// the backdrop copy a blend mode reads: grown, never shrunk; the screen's is a
    /// texture of its own, made at each copy in whatever format the window has
    backdrop: u32,
    backdrop_w: i32,
    backdrop_h: i32,
    backdrop_screen: u32,
    /// sampler objects for Sampler::Nearest and Sampler::Mipmap, made on first ask
    samplers: [u32; 3],
    /// the shader variants, compiled the first time a command asks for one
    variants: [Program; VARIANT_COUNT],
    variant_tried: [bool; VARIANT_COUNT],
    targets: Vec<Target>,
    /// indexed by pass number
    cache: Vec<CachedLayerSlot>,
    /// the quad an effect pass is drawn with
    fx_vbo: u32,
    fx_vao: u32,
    generation: i32,
    ready: bool,
    stats: FrameStats,
}

impl Backend {
    fn new(gl: Option<Rc<Gl>>, generation: i32) -> Backend {
        Backend {
            gl,
            program: 0,
            u_proj: -1,
            u_tex: -1,
            vbo: 0,
            ibo: 0,
            vao: 0,
            white: 0,
            effects: [Program::default(); 7],
            custom: Vec::new(),
            custom_vs: Vec::new(),
            backdrop: 0,
            backdrop_w: 0,
            backdrop_h: 0,
            backdrop_screen: 0,
            samplers: [0; 3],
            variants: [Program::default(); VARIANT_COUNT],
            variant_tried: [false; VARIANT_COUNT],
            targets: Vec::new(),
            cache: Vec::new(),
            fx_vbo: 0,
            fx_vao: 0,
            generation,
            ready: false,
            stats: FrameStats::default(),
        }
    }
}

thread_local! {
    static BE: RefCell<Backend> = RefCell::new(Backend::new(None, 1));
}

const VERTEX_BODY: &str = "uniform mat4 uProj;\n\
layout(location = 0) in vec2 aPos;\n\
layout(location = 1) in vec2 aUV;\n\
layout(location = 2) in vec4 aCol;\n\
out highp vec2 vUV;\n\
out lowp  vec4 vCol;\n\
void main()\n\
{\n\
\x20   vUV = aUV;\n\
\x20   vCol = aCol;\n\
\x20   gl_Position = uProj * vec4(aPos, 0.0, 1.0);\n\
}\n";

// Every colour leaves the fragment shader premultiplied, and blending is ONE,
// ONE_MINUS_SRC_ALPHA. The vertex colour arrives premultiplied, and so does every texture
// -- a picture premultiplied as it is uploaded, the atlas read as (r, r, r, r), a layer as
// it was drawn.
const FRAGMENT_BODY: &str = "uniform sampler2D uTex;\n\
in highp vec2 vUV;\n\
in lowp  vec4 vCol;\n\
out lowp vec4 fColor;\n\
void main()\n\
{\n\
\x20   fColor = vCol * texture(uTex, vUV);\n\
}\n";

// The effects: each a fragment shader over a layer's texture, sharing the vertex shader
// above and the uniforms below. Input and output are premultiplied.
//   uTex the layer; uStep one step of a blur, as a fraction of the texture it reads;
//   uRadius how many steps the blur reaches; uAmount brightness, contrast, or how much of
//   the colorize hue; uColor the shadow's or the colorize's colour, straight; uOffset
//   where the shadow falls, as a fraction of the texture
const EFFECT_UNIFORMS: &str = "uniform sampler2D uTex;\n\
uniform highp vec2  uStep;\n\
uniform highp float uRadius;\n\
uniform highp float uAmount;\n\
uniform lowp  vec4  uColor;\n\
uniform highp vec2  uOffset;\n\
in highp vec2 vUV;\n\
in lowp  vec4 vCol;\n\
out lowp vec4 fColor;\n\
lowp vec3 straight(lowp vec4 p) { return p.a > 0.0001 ? p.rgb / p.a : vec3(0.0); }\n";

// A Gaussian along one axis, walked outwards from the centre in pairs and stopped at
// three sigma. Bounded, so it compiles everywhere; wide blurs run at half resolution.
const BLUR_BODY: &str = "const int kMax = 24;\n\
void main()\n\
{\n\
\x20   highp float r   = max(uRadius, 0.0);\n\
\x20   highp float s   = max(r * 0.5, 0.5);\n\
\x20   highp float inv = 1.0 / (2.0 * s * s);\n\
\x20   highp vec4  sum  = texture(uTex, vUV);\n\
\x20   highp float wsum = 1.0;\n\
\x20   for (int i = 1; i <= kMax; ++i)\n\
\x20   {\n\
\x20       highp float d = float(i);\n\
\x20       if (d > r * 1.5) break;\n\
\x20       highp float w = exp(-d * d * inv);\n\
\x20       sum  += (texture(uTex, vUV + uStep * d) + texture(uTex, vUV - uStep * d)) * w;\n\
\x20       wsum += 2.0 * w;\n\
\x20   }\n\
\x20   fColor = vCol * (sum / wsum);\n\
}\n";

// The shadow alone: the blurred alpha, shifted to where the shadow falls, in the shadow's
// colour. The layer itself is composited over it afterwards.
const SHADOW_BODY: &str = "void main()\n\
{\n\
\x20   highp float a = texture(uTex, vUV - uOffset).a * uColor.a;\n\
\x20   fColor = vCol * vec4(uColor.rgb * a, a);\n\
}\n";

// What a ShaderEffect's own source is wrapped in: `source` for the layer, `dil_TexCoord0`
// for the coordinate, `u0` to `u7` for its numbers (sixteen floats as four vec4s).
const CUSTOM_PRELUDE: &str = "uniform sampler2D uTex;\n\
uniform sampler2D uTex1;\n\
uniform sampler2D uTex2;\n\
uniform sampler2D uTex3;\n\
uniform highp vec4 uU[4];\n\
in highp vec2 vUV;\n\
in lowp  vec4 vCol;\n\
out lowp vec4 fColor;\n\
#define source uTex\n\
#define dil_TexCoord0 vUV\n\
#define dil_Opacity (1.0)\n\
#define u0 (uU[0].x)\n\
#define u1 (uU[0].y)\n\
#define u2 (uU[0].z)\n\
#define u3 (uU[0].w)\n\
#define u4 (uU[1].x)\n\
#define u5 (uU[1].y)\n\
#define u6 (uU[1].z)\n\
#define u7 (uU[1].w)\n";

// What a variant's body is compiled after: the main shader's interface and the variant's
// 64 bytes of parameters, named uP0 to uP3.
const VARIANT_PRELUDE: &str = "uniform sampler2D uTex;\n\
uniform highp vec4 uP[4];\n\
#define uP0 uP[0]\n\
#define uP1 uP[1]\n\
#define uP2 uP[2]\n\
#define uP3 uP[3]\n\
uniform sampler2D uTex1;\n\
in highp vec2 vUV;\n\
in lowp  vec4 vCol;\n\
out lowp vec4 fColor;\n";

// What a ShaderEffect's vertex stage is compiled inside: the vertex as the main program
// takes it, dil_Vertex and dil_MultiTexCoord0 filled in before the stage's own main() --
// renamed, and run from ours.
const CUSTOM_VERTEX_PRELUDE: &str = "uniform highp mat4 dil_Matrix;\n\
uniform highp vec4 uU[4];\n\
layout(location = 0) in vec2 aPos;\n\
layout(location = 1) in vec2 aUV;\n\
layout(location = 2) in vec4 aCol;\n\
out highp vec2 vUV;\n\
out lowp  vec4 vCol;\n\
#define dil_TexCoord0 vUV\n\
#define dil_Opacity (1.0)\n\
#define u0 (uU[0].x)\n\
#define u1 (uU[0].y)\n\
#define u2 (uU[0].z)\n\
#define u3 (uU[0].w)\n\
#define u4 (uU[1].x)\n\
#define u5 (uU[1].y)\n\
#define u6 (uU[1].z)\n\
#define u7 (uU[1].w)\n\
highp vec4 dil_Vertex;\n\
highp vec2 dil_MultiTexCoord0;\n\
#define main dil_user_main\n";
const CUSTOM_VERTEX_TAIL: &str = "\n#undef main\n\
void main()\n\
{\n\
\x20   dil_Vertex = vec4(aPos, 0.0, 1.0);\n\
\x20   dil_MultiTexCoord0 = aUV;\n\
\x20   vUV = vec2(0.0);\n\
\x20   vCol = aCol;\n\
\x20   dil_user_main();\n\
}\n";

fn preamble(g: &Gl) -> &'static str {
    if g.gles() { "#version 300 es\nprecision highp float;\n" } else { "#version 330 core\n" }
}

fn compile(g: &Gl, kind: u32, body: &str) -> u32 {
    let sh = g.create_shader(kind);
    g.shader_source(sh, &[preamble(g), body]);
    g.compile_shader(sh);
    if g.get_shader(sh, gl::COMPILE_STATUS) == 0 {
        complain(if kind == gl::VERTEX_SHADER { "vertex shader" } else { "fragment shader" }, &g.get_shader_info_log(sh));
        g.delete_shader(sh);
        return 0;
    }
    sh
}

/// Links a vertex shader (the shared one, or `vertex_body`) with a fragment body and
/// finds the uniforms. A failure is reported once and gives None, which the renderer
/// reads as "draw it without the effect" rather than "draw nothing".
fn build_program(g: &Gl, fragment_body: &str, what: &str, vertex_body: Option<&str>) -> Option<Program> {
    let vs = compile(g, gl::VERTEX_SHADER, vertex_body.unwrap_or(VERTEX_BODY));
    let fs = if vs != 0 { compile(g, gl::FRAGMENT_SHADER, fragment_body) } else { 0 };
    if vs == 0 || fs == 0 {
        if vs != 0 {
            g.delete_shader(vs);
        }
        if fs != 0 {
            g.delete_shader(fs);
        }
        return None;
    }
    let p = g.create_program();
    g.attach_shader(p, vs);
    g.attach_shader(p, fs);
    g.link_program(p);
    g.delete_shader(vs);
    g.delete_shader(fs);
    if g.get_program(p, gl::LINK_STATUS) == 0 {
        complain(what, &g.get_program_info_log(p));
        g.delete_program(p);
        return None;
    }
    let u = |name: &CStr| g.get_uniform_location(p, name);
    Some(Program {
        prog: p,
        u_proj: u(c"uProj"),
        u_tex: u(c"uTex"),
        u_step: u(c"uStep"),
        u_radius: u(c"uRadius"),
        u_amount: u(c"uAmount"),
        u_color: u(c"uColor"),
        u_offset: u(c"uOffset"),
        u_u: u(c"uU"),
        u_p: u(c"uP"),
        u_tex1: u(c"uTex1"),
        u_tex2: u(c"uTex2"),
        u_tex3: u(c"uTex3"),
        u_mat: u(c"dil_Matrix"),
    })
}

/// The built-in effects, compiled the first time one is asked for rather than at startup.
fn effect_program(g: &Gl, b: &mut Backend, k: EffectKind) -> Option<Program> {
    let i = k as usize;
    if i == 0 || i >= 7 {
        return None;
    }
    if b.effects[i].prog != 0 {
        return Some(b.effects[i]);
    }
    if b.effects[i].u_proj == -2 {
        return None; // tried, and it would not compile: not again this context
    }
    let (body, what) = match k {
        EffectKind::Blur => (BLUR_BODY, "blur"),
        EffectKind::Shadow => (SHADOW_BODY, "shadow"),
        _ => return None, // Custom goes through custom_program()
    };
    match build_program(g, &format!("{EFFECT_UNIFORMS}{body}"), what, None) {
        Some(p) => {
            b.effects[i] = p;
            Some(p)
        }
        None => {
            b.effects[i].prog = 0;
            b.effects[i].u_proj = -2;
            None
        }
    }
}

/// A ShaderEffect's program with its own vertex stage.
fn custom_vs_program(g: &Gl, b: &mut Backend, vertex: Option<&str>, fragment: Option<&str>) -> Option<Program> {
    let (vertex, fragment) = (vertex.filter(|s| !s.is_empty())?, fragment.filter(|s| !s.is_empty())?);
    let key = format!("{vertex}\u{1}{fragment}");
    if let Some(e) = b.custom_vs.iter().find(|e| e.0 == key) {
        return (e.1.prog != 0).then_some(e.1);
    }
    let vs = format!("{CUSTOM_VERTEX_PRELUDE}{vertex}{CUSTOM_VERTEX_TAIL}");
    let fs = format!("{CUSTOM_PRELUDE}{fragment}");
    let p = build_program(g, &fs, "ShaderEffect vertex", Some(&vs));
    b.custom_vs.push((key, p.unwrap_or_default()));
    p
}

fn custom_program(g: &Gl, b: &mut Backend, source: Option<&str>) -> Option<Program> {
    let source = source.filter(|s| !s.is_empty())?;
    if let Some(e) = b.custom.iter().find(|e| e.0 == source) {
        return (e.1.prog != 0).then_some(e.1);
    }
    let p = build_program(g, &format!("{CUSTOM_PRELUDE}{source}"), "ShaderEffect", None);
    b.custom.push((source.to_string(), p.unwrap_or_default()));
    p
}

/// A shader variant's program, or None when nothing registered one (the command is then
/// drawn with the main shader) or it would not compile.
fn variant_program(g: &Gl, b: &mut Backend, v: Variant) -> Option<Program> {
    let i = v as usize;
    if i == 0 || i >= VARIANT_COUNT {
        return None;
    }
    if b.variants[i].prog != 0 {
        return Some(b.variants[i]);
    }
    if b.variant_tried[i] {
        return None;
    }
    let body = variant_shader(v)?.glsl?;
    b.variant_tried[i] = true;
    let p = build_program(g, &format!("{VARIANT_PRELUDE}{body}"), "shader variant", None)?;
    b.variants[i] = p;
    Some(p)
}

/// A fixed-function blend mode as GL's blend state, for one command; Normal puts back the
/// premultiplied source-over everything else uses.
fn set_blend(g: &Gl, m: BlendMode) {
    match m {
        BlendMode::Add => {
            g.blend_equation(gl::FUNC_ADD);
            g.blend_func_separate(gl::ONE, gl::ONE, gl::ONE, gl::ONE);
        }
        BlendMode::Multiply => {
            // S*D + D*(1 - Sa): exact over an opaque backdrop
            g.blend_equation(gl::FUNC_ADD);
            g.blend_func_separate(gl::DST_COLOR, gl::ONE_MINUS_SRC_ALPHA, gl::ONE, gl::ONE_MINUS_SRC_ALPHA);
        }
        BlendMode::Screen => {
            g.blend_equation(gl::FUNC_ADD);
            g.blend_func_separate(gl::ONE, gl::ONE_MINUS_SRC_COLOR, gl::ONE, gl::ONE_MINUS_SRC_ALPHA);
        }
        BlendMode::Lighten => {
            g.blend_equation_separate(gl::MAX, gl::FUNC_ADD);
            g.blend_func_separate(gl::ONE, gl::ONE, gl::ONE, gl::ONE_MINUS_SRC_ALPHA);
        }
        _ => {
            // the Porter-Duff modes, or source-over
            g.blend_equation(gl::FUNC_ADD);
            if let Some((s, d)) = porter_duff(m) {
                let f = |k: BlendFactor| match k {
                    BlendFactor::Zero => gl::ZERO,
                    BlendFactor::One => gl::ONE,
                    BlendFactor::SrcAlpha => gl::SRC_ALPHA,
                    BlendFactor::OneMinusSrcAlpha => gl::ONE_MINUS_SRC_ALPHA,
                    BlendFactor::DstAlpha => gl::DST_ALPHA,
                    _ => gl::ONE_MINUS_DST_ALPHA,
                };
                g.blend_func_separate(f(s), f(d), f(s), f(d));
            } else {
                g.blend_func_separate(gl::ONE, gl::ONE_MINUS_SRC_ALPHA, gl::ONE, gl::ONE_MINUS_SRC_ALPHA);
            }
        }
    }
}

fn nearest_clamped(g: &Gl) {
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE);
}

/// Copies `r` (rows from the top of a target `th` tall) of the framebuffer being drawn
/// into, into the backdrop texture: `(the copy's width, its height, the texture)`.
/// `screen_alpha`: the screen is a target with an alpha channel of its own, whose alpha
/// the blend has to read; a window's own framebuffer is copied as RGB.
fn copy_backdrop(g: &Gl, b: &mut Backend, r: &BackdropRegion, screen: bool, screen_alpha: bool, th: i32) -> (i32, i32, u32) {
    if screen {
        // rows from the bottom; the copy is exactly the region
        if b.backdrop_screen == 0 {
            b.backdrop_screen = g.gen_texture();
            g.bind_texture(gl::TEXTURE_2D, b.backdrop_screen);
            nearest_clamped(g);
        }
        g.bind_texture(gl::TEXTURE_2D, b.backdrop_screen);
        g.copy_tex_image_2d(gl::TEXTURE_2D, 0, if screen_alpha { gl::RGBA } else { gl::RGB }, r.x, th - (r.y + r.h), r.w, r.h);
        return (r.w, r.h, b.backdrop_screen);
    }
    if b.backdrop == 0 || b.backdrop_w < r.w || b.backdrop_h < r.h {
        let w = (b.backdrop_w.max(r.w) + 63) & !63;
        let h = (b.backdrop_h.max(r.h) + 63) & !63;
        if b.backdrop == 0 {
            b.backdrop = g.gen_texture();
        }
        g.bind_texture(gl::TEXTURE_2D, b.backdrop);
        nearest_clamped(g);
        g.tex_image_2d(gl::TEXTURE_2D, 0, gl::RGBA, w, h, gl::RGBA, None);
        b.backdrop_w = w;
        b.backdrop_h = h;
    }
    g.bind_texture(gl::TEXTURE_2D, b.backdrop);
    // a layer's rows count from the top
    g.copy_tex_sub_image_2d(gl::TEXTURE_2D, 0, 0, 0, r.x, r.y, r.w, r.h);
    (b.backdrop_w, b.backdrop_h, b.backdrop)
}

/// The sampler object a command's Sampler binds to unit 0; 0 for Linear, which is every
/// texture's own filtering.
fn sampler_object(g: &Gl, b: &mut Backend, s: Sampler) -> u32 {
    let i = s as usize;
    if i == 0 || i > 2 {
        return 0;
    }
    if b.samplers[i] == 0 {
        let so = g.gen_sampler();
        let mip = s == Sampler::Mipmap;
        g.sampler_parameter(so, gl::TEXTURE_MIN_FILTER, if mip { gl::LINEAR_MIPMAP_LINEAR } else { gl::NEAREST });
        g.sampler_parameter(so, gl::TEXTURE_MAG_FILTER, if mip { gl::LINEAR } else { gl::NEAREST });
        g.sampler_parameter(so, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE);
        g.sampler_parameter(so, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE);
        b.samplers[i] = so;
    }
    b.samplers[i]
}

/// A texture to draw a pass into, as an index into the targets (taking another can move
/// them). -1 when there is none to be had.
fn take_target(g: &Gl, b: &mut Backend, mut w: i32, mut h: i32) -> i32 {
    if w <= 0 || h <= 0 {
        return -1;
    }
    // a layer larger than this is a mistake somewhere; the memory is real
    w = w.min(4096);
    h = h.min(4096);
    if let Some(i) = b.targets.iter().position(|t| !t.busy && !t.held && t.w == w && t.h == h) {
        b.targets[i].busy = true;
        b.targets[i].idle = 0;
        return i as i32;
    }
    let mut t = Target { w, h, ..Target::default() };
    t.tex = g.gen_texture();
    g.bind_texture(gl::TEXTURE_2D, t.tex);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE);
    g.tex_image_2d(gl::TEXTURE_2D, 0, gl::RGBA, w, h, gl::RGBA, None);

    t.fbo = g.gen_framebuffer();
    let prev_fbo = g.get_integer(gl::FRAMEBUFFER_BINDING);
    g.bind_framebuffer(gl::FRAMEBUFFER, t.fbo);
    g.framebuffer_texture_2d(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, t.tex, 0);
    let st = g.check_framebuffer_status(gl::FRAMEBUFFER);
    g.bind_framebuffer(gl::FRAMEBUFFER, prev_fbo as u32);
    if st != gl::FRAMEBUFFER_COMPLETE {
        complain("layer framebuffer", "incomplete");
        g.delete_texture(t.tex);
        g.delete_framebuffer(t.fbo);
        return -1;
    }
    t.busy = true;
    b.targets.push(t);
    b.targets.len() as i32 - 1
}

/// A stencil for a target, bound as its framebuffer is: made and attached the first time
/// a pass drawn into it asks for one, and kept with it. False when it cannot be had.
fn attach_stencil(g: &Gl, t: &mut Target) -> bool {
    if t.stencil != 0 {
        return true;
    }
    t.stencil = g.gen_renderbuffer();
    g.bind_renderbuffer(gl::RENDERBUFFER, t.stencil);
    g.renderbuffer_storage(gl::RENDERBUFFER, gl::DEPTH24_STENCIL8, t.w, t.h);
    g.bind_renderbuffer(gl::RENDERBUFFER, 0);
    g.framebuffer_renderbuffer(gl::FRAMEBUFFER, gl::DEPTH_STENCIL_ATTACHMENT, gl::RENDERBUFFER, t.stencil);
    if g.check_framebuffer_status(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE {
        return true;
    }
    complain("layer stencil", "incomplete");
    g.framebuffer_renderbuffer(gl::FRAMEBUFFER, gl::DEPTH_STENCIL_ATTACHMENT, gl::RENDERBUFFER, 0);
    g.delete_renderbuffer(t.stencil);
    t.stencil = 0;
    false
}

/// What a command does with the stencil: its test, what it writes, and whether it writes
/// colour. None puts everything back.
fn set_stencil(g: &Gl, m: StencilMode) {
    if m == StencilMode::None {
        g.disable(gl::STENCIL_TEST);
        g.color_mask(true, true, true, true);
        g.stencil_mask(0xFF);
        return;
    }
    g.enable(gl::STENCIL_TEST);
    match m {
        StencilMode::FillNonZero => {
            // which way a triangle faces is which way it winds; a layer is drawn upside
            // down, which turns every one over and leaves the count's being 0 or not
            g.color_mask(false, false, false, false);
            g.stencil_mask(0xFF);
            g.stencil_func(gl::ALWAYS, 0, 0xFF);
            g.stencil_op_separate(gl::FRONT, gl::KEEP, gl::KEEP, gl::INCR_WRAP);
            g.stencil_op_separate(gl::BACK, gl::KEEP, gl::KEEP, gl::DECR_WRAP);
        }
        StencilMode::FillEvenOdd => {
            g.color_mask(false, false, false, false);
            g.stencil_mask(0x01);
            g.stencil_func(gl::ALWAYS, 0, 0xFF);
            g.stencil_op(gl::KEEP, gl::KEEP, gl::INVERT);
        }
        StencilMode::Fringe => {
            g.color_mask(true, true, true, true);
            g.stencil_mask(0x00);
            g.stencil_func(gl::EQUAL, 0, 0xFF);
            g.stencil_op(gl::KEEP, gl::KEEP, gl::KEEP);
        }
        StencilMode::CoverNonZero | StencilMode::CoverEvenOdd => {
            g.color_mask(true, true, true, true);
            g.stencil_mask(0xFF);
            g.stencil_func(gl::NOTEQUAL, 0, if m == StencilMode::CoverNonZero { 0xFF } else { 0x01 });
            g.stencil_op(gl::ZERO, gl::ZERO, gl::ZERO);
        }
        _ => {}
    }
}

/// What set_stencil() and a layer's stencil clear change of a host's state, for render()
/// to put back when it keeps the host's state.
#[derive(Default)]
struct HostStencil {
    front: [i32; 7],
    back: [i32; 7],
    clear: i32,
    colour: [i32; 4],
}

impl HostStencil {
    fn save(g: &Gl) -> HostStencil {
        const F: [u32; 7] = [gl::STENCIL_FUNC, gl::STENCIL_REF, gl::STENCIL_VALUE_MASK, gl::STENCIL_FAIL, gl::STENCIL_PASS_DEPTH_FAIL, gl::STENCIL_PASS_DEPTH_PASS, gl::STENCIL_WRITEMASK];
        const B: [u32; 7] = [gl::STENCIL_BACK_FUNC, gl::STENCIL_BACK_REF, gl::STENCIL_BACK_VALUE_MASK, gl::STENCIL_BACK_FAIL, gl::STENCIL_BACK_PASS_DEPTH_FAIL, gl::STENCIL_BACK_PASS_DEPTH_PASS, gl::STENCIL_BACK_WRITEMASK];
        let mut s = HostStencil::default();
        for i in 0..7 {
            s.front[i] = g.get_integer(F[i]);
            s.back[i] = g.get_integer(B[i]);
        }
        s.clear = g.get_integer(gl::STENCIL_CLEAR_VALUE);
        s.colour = g.get_integer4(gl::COLOR_WRITEMASK);
        s
    }

    fn restore(&self, g: &Gl) {
        g.stencil_func_separate(gl::FRONT, self.front[0] as u32, self.front[1], self.front[2] as u32);
        g.stencil_func_separate(gl::BACK, self.back[0] as u32, self.back[1], self.back[2] as u32);
        g.stencil_op_separate(gl::FRONT, self.front[3] as u32, self.front[4] as u32, self.front[5] as u32);
        g.stencil_op_separate(gl::BACK, self.back[3] as u32, self.back[4] as u32, self.back[5] as u32);
        g.stencil_mask_separate(gl::FRONT, self.front[6] as u32);
        g.stencil_mask_separate(gl::BACK, self.back[6] as u32);
        g.clear_stencil(self.clear);
        g.color_mask(self.colour[0] != 0, self.colour[1] != 0, self.colour[2] != 0, self.colour[3] != 0);
    }
}

/// Drops the textures nothing has held or used for a second (sixty frames), at the end
/// of a frame: a pool that grew for an animation shrinks back once it stops.
fn trim_targets(g: &Gl, b: &mut Backend) {
    let mut remap = vec![-1i32; b.targets.len()];
    let mut kept = Vec::with_capacity(b.targets.len());
    for (i, t) in b.targets.iter_mut().enumerate() {
        if t.held || t.busy {
            t.idle = 0;
        } else {
            t.idle += 1;
        }
        if t.idle <= 60 {
            remap[i] = kept.len() as i32;
            kept.push(*t);
            continue;
        }
        if t.tex != 0 {
            g.delete_texture(t.tex);
        }
        if t.fbo != 0 {
            g.delete_framebuffer(t.fbo);
        }
        if t.stencil != 0 {
            g.delete_renderbuffer(t.stencil);
        }
    }
    b.targets = kept;
    for c in &mut b.cache {
        c.target = if c.target >= 0 { remap[c.target as usize] } else { -1 };
    }
}

/// The entry points of the context the host made current: handed over before init(), and
/// again whenever the context is a new one.
pub fn set_gl(g: Gl) {
    BE.with(|b| b.borrow_mut().gl = Some(Rc::new(g)));
}

pub fn generation() -> i32 {
    BE.with(|b| b.borrow().generation)
}

pub fn ready() -> bool {
    BE.with(|b| b.borrow().ready)
}

/// What the last render() did with layers.
pub fn last_stats() -> FrameStats {
    BE.with(|b| b.borrow().stats)
}

/// Creates the program and the buffers. Safe to call again; false means the context is
/// not usable and nothing will be drawn.
pub fn init() -> bool {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if b.ready {
            return true;
        }
        let Some(gl_rc) = b.gl.clone() else {
            return false;
        };
        let g = &*gl_rc;

        let vs = compile(g, gl::VERTEX_SHADER, VERTEX_BODY);
        let fs = if vs != 0 { compile(g, gl::FRAGMENT_SHADER, FRAGMENT_BODY) } else { 0 };
        if vs == 0 || fs == 0 {
            return false;
        }
        b.program = g.create_program();
        g.attach_shader(b.program, vs);
        g.attach_shader(b.program, fs);
        g.link_program(b.program);
        let ok = g.get_program(b.program, gl::LINK_STATUS) != 0;
        if !ok {
            complain("link", &g.get_program_info_log(b.program));
            g.delete_program(b.program);
            b.program = 0;
        }
        g.delete_shader(vs);
        g.delete_shader(fs);
        if !ok {
            return false;
        }
        b.u_proj = g.get_uniform_location(b.program, c"uProj");
        b.u_tex = g.get_uniform_location(b.program, c"uTex");

        b.vbo = g.gen_buffer();
        b.ibo = g.gen_buffer();
        b.vao = g.gen_vertex_array();
        // the quad an effect pass is drawn with: its own buffer, so binding it does not
        // disturb the frame's own vertices, which are uploaded once
        b.fx_vbo = g.gen_buffer();
        b.fx_vao = g.gen_vertex_array();

        // something to sample when a command has no texture, which happens only before a
        // font has been loaded
        b.white = g.gen_texture();
        let prev = g.get_integer(gl::TEXTURE_BINDING_2D);
        g.bind_texture(gl::TEXTURE_2D, b.white);
        g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST);
        g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST);
        // (four bytes: whatever the unpack alignment, one row of one RGBA pixel)
        let (align, row) = (g.get_integer(gl::UNPACK_ALIGNMENT), g.get_integer(gl::UNPACK_ROW_LENGTH));
        g.pixel_store(gl::UNPACK_ALIGNMENT, 1);
        g.pixel_store(gl::UNPACK_ROW_LENGTH, 0);
        g.tex_image_2d(gl::TEXTURE_2D, 0, gl::RGBA, 1, 1, gl::RGBA, Some(&[0xFF; 4]));
        g.pixel_store(gl::UNPACK_ALIGNMENT, align);
        g.pixel_store(gl::UNPACK_ROW_LENGTH, row);
        g.bind_texture(gl::TEXTURE_2D, prev as u32);

        b.ready = true;
        set_draw_shared(|s| s.screen_rows_up = true);
        true
    })
}

pub fn shutdown() {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !b.ready {
            return;
        }
        let Some(gl_rc) = b.gl.clone() else { return };
        let g = &*gl_rc;
        for buf in [b.vbo, b.ibo, b.fx_vbo] {
            if buf != 0 {
                g.delete_buffer(buf);
            }
        }
        for vao in [b.vao, b.fx_vao] {
            if vao != 0 {
                g.delete_vertex_array(vao);
            }
        }
        if b.program != 0 {
            g.delete_program(b.program);
        }
        // the layers' textures and framebuffers, and the effect programs
        for t in &b.targets {
            if t.tex != 0 {
                g.delete_texture(t.tex);
            }
            if t.fbo != 0 {
                g.delete_framebuffer(t.fbo);
            }
            if t.stencil != 0 {
                g.delete_renderbuffer(t.stencil);
            }
        }
        for p in b.effects.iter().chain(b.variants.iter()).chain(b.custom.iter().map(|e| &e.1)).chain(b.custom_vs.iter().map(|e| &e.1)) {
            if p.prog != 0 {
                g.delete_program(p.prog);
            }
        }
        for &s in &b.samplers {
            if s != 0 {
                g.delete_sampler(s);
            }
        }
        for tex in [b.white, b.backdrop, b.backdrop_screen] {
            if tex != 0 {
                g.delete_texture(tex);
            }
        }
        *b = Backend::new(Some(gl_rc), b.generation);
    });
}

/// The graphics context went away without warning: every name is forgotten without
/// calling GL, because there is no context to call it on. Whoever owns the pixels uploads
/// again.
pub fn lost() {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        *b = Backend::new(b.gl.clone(), b.generation + 1);
    });
}

// ---- textures ----

fn with_gl<R>(f: impl FnOnce(&Gl) -> R) -> Option<R> {
    let g = BE.with(|b| {
        let b = b.borrow();
        if b.ready { b.gl.clone() } else { None }
    })?;
    Some(f(&g))
}

/// `draw` with the functions and `tex`'s own name (gpu::draw_into_gl).
pub fn draw_into(tex: TextureId, draw: impl FnOnce(&Gl, u32) -> bool) -> bool {
    let ok = tex != 0 && with_gl(|g| draw(g, tex)).unwrap_or(false);
    if ok {
        note_texture(tex); // a layer that drew it is stale
    }
    ok
}

pub fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId {
    if w <= 0 || h <= 0 {
        return 0;
    }
    with_gl(|g| {
        let prev = g.get_integer(gl::TEXTURE_BINDING_2D);
        let id = g.gen_texture();
        g.bind_texture(gl::TEXTURE_2D, id);
        g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR);
        g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR);
        g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE);
        g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE);
        g.pixel_store(gl::UNPACK_ALIGNMENT, 1);
        g.pixel_store(gl::UNPACK_ROW_LENGTH, 0);
        if fmt == Format::R8 {
            g.tex_image_2d(gl::TEXTURE_2D, 0, gl::R8, w, h, gl::RED, pixels);
            // one channel, read as white with that channel as the alpha -- premultiplied,
            // (r, r, r, r) -- so a glyph and a filled rectangle can be in one draw call
            for swizzle in [gl::TEXTURE_SWIZZLE_R, gl::TEXTURE_SWIZZLE_G, gl::TEXTURE_SWIZZLE_B, gl::TEXTURE_SWIZZLE_A] {
                g.tex_parameter(gl::TEXTURE_2D, swizzle, gl::RED);
            }
        } else {
            g.tex_image_2d(gl::TEXTURE_2D, 0, gl::RGBA, w, h, gl::RGBA, pixels);
        }
        g.pixel_store(gl::UNPACK_ALIGNMENT, 4);
        g.bind_texture(gl::TEXTURE_2D, prev as u32);
        id
    })
    .unwrap_or(0)
}

pub fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]) {
    note_texture(tex); // a layer that drew it is stale
    if tex == 0 || w <= 0 || h <= 0 {
        return;
    }
    with_gl(|g| {
        let prev = g.get_integer(gl::TEXTURE_BINDING_2D);
        g.bind_texture(gl::TEXTURE_2D, tex);
        g.pixel_store(gl::UNPACK_ALIGNMENT, 1);
        g.pixel_store(gl::UNPACK_ROW_LENGTH, 0);
        g.tex_sub_image_2d(gl::TEXTURE_2D, 0, x, y, w, h, if fmt == Format::R8 { gl::RED } else { gl::RGBA }, pixels);
        g.pixel_store(gl::UNPACK_ALIGNMENT, 4);
        g.bind_texture(gl::TEXTURE_2D, prev as u32);
    });
}

/// Gives `tex` a full chain of mipmaps from what it holds now.
pub fn make_mipmapped(tex: TextureId) -> bool {
    if tex == 0 {
        return false;
    }
    with_gl(|g| {
        let prev = g.get_integer(gl::TEXTURE_BINDING_2D);
        g.bind_texture(gl::TEXTURE_2D, tex);
        g.generate_mipmap(gl::TEXTURE_2D);
        g.bind_texture(gl::TEXTURE_2D, prev as u32);
    })
    .is_some()
}

pub fn destroy_texture(tex: TextureId) {
    note_texture(tex); // a layer that drew it is stale
    if tex != 0 {
        with_gl(|g| g.delete_texture(tex));
    }
}

// ---- what the host does around render() ----

/// The viewport and the clear before render(), on whatever framebuffer is current.
pub fn gl_begin(w: i32, h: i32, r: f32, g_: f32, b_: f32, a: f32) -> bool {
    let Some(g) = BE.with(|b| b.borrow().gl.clone()) else {
        return false;
    };
    g.viewport(0, 0, w, h);
    g.clear_color(r, g_, b_, a);
    g.clear(gl::COLOR_BUFFER_BIT);
    true
}

/// The same with only the rectangle (x, y, cw, ch -- GL's rows, from the bottom) cleared:
/// what a buffer that kept the last frame's pixels needs before a partial redraw.
#[allow(clippy::too_many_arguments)]
pub fn gl_begin_partial(w: i32, h: i32, r: f32, g_: f32, b_: f32, a: f32, x: i32, y: i32, cw: i32, ch: i32) -> bool {
    let Some(g) = BE.with(|b| b.borrow().gl.clone()) else {
        return false;
    };
    g.viewport(0, 0, w, h);
    g.enable(gl::SCISSOR_TEST);
    g.scissor(x, y, cw, ch);
    g.clear_color(r, g_, b_, a);
    g.clear(gl::COLOR_BUFFER_BIT);
    g.disable(gl::SCISSOR_TEST);
    true
}

/// The framebuffer's w x h at (x, y) from the top-left, as RGB rows top to bottom.
pub fn gl_read_rgb(fb_h: i32, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    let g = BE.with(|b| b.borrow().gl.clone())?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut bottom_up = vec![0u8; wu * hu * 3];
    let pack = g.get_integer(gl::PACK_ALIGNMENT); // the host's, put back afterwards
    g.pixel_store(gl::PACK_ALIGNMENT, 1);
    if g.gles() {
        // OpenGL ES only guarantees RGBA / UNSIGNED_BYTE: read that and drop the alpha
        let mut rgba = vec![0u8; wu * hu * 4];
        g.read_pixels(x, fb_h - y - h, w, h, gl::RGBA, &mut rgba);
        for i in 0..wu * hu {
            bottom_up[i * 3..i * 3 + 3].copy_from_slice(&rgba[i * 4..i * 4 + 3]);
        }
    } else {
        g.read_pixels(x, fb_h - y - h, w, h, gl::RGB, &mut bottom_up);
    }
    g.pixel_store(gl::PACK_ALIGNMENT, pack);
    let mut rgb = vec![0u8; bottom_up.len()];
    for r in 0..hu {
        rgb[r * wu * 3..(r + 1) * wu * 3].copy_from_slice(&bottom_up[(hu - 1 - r) * wu * 3..(hu - r) * wu * 3]);
    }
    Some(rgb)
}

// ---- drawing a frame ----

/// An orthographic projection over a rectangle of framebuffer pixels, with the origin at
/// its top-left corner.
fn ortho(x0: f32, y0: f32, x1: f32, y1: f32, flip_y: bool) -> [f32; 16] {
    let (l, r) = (x0, x1);
    let t = if flip_y { y1 } else { y0 };
    let b = if flip_y { y0 } else { y1 };
    [2.0 / (r - l), 0.0, 0.0, 0.0, 0.0, 2.0 / (t - b), 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, (r + l) / (l - r), (t + b) / (b - t), 0.0, 1.0]
}

/// The quad an effect pass is drawn with: the whole of a target, in its own coordinates,
/// sampling the whole of another.
fn draw_fx_quad(g: &Gl, b: &Backend, w: i32, h: i32) {
    let (w, h) = (w as f32, h as f32);
    let q: [f32; 24] = [0.0, 0.0, 0.0, 0.0, w, 0.0, 1.0, 0.0, w, h, 1.0, 1.0, w, h, 1.0, 1.0, 0.0, h, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    draw_fx_mesh(g, b, &q);
}

/// Vertices of (x, y, u, v), untinted: a disabled colour attribute reads as white.
fn draw_fx_mesh(g: &Gl, b: &Backend, mesh: &[f32]) {
    g.bind_vertex_array(b.fx_vao);
    g.bind_buffer(gl::ARRAY_BUFFER, b.fx_vbo);
    g.buffer_data(gl::ARRAY_BUFFER, bytes_of(mesh), gl::STREAM_DRAW);
    g.enable_vertex_attrib_array(0);
    g.enable_vertex_attrib_array(1);
    g.disable_vertex_attrib_array(2);
    g.vertex_attrib_pointer(0, 2, gl::FLOAT, false, 16, 0);
    g.vertex_attrib_pointer(1, 2, gl::FLOAT, false, 16, 8);
    g.vertex_attrib_4f(2, 1.0, 1.0, 1.0, 1.0);
    g.draw_arrays(gl::TRIANGLES, 0, (mesh.len() / 4) as i32);
}

#[allow(clippy::too_many_arguments)]
fn set_effect_uniforms(g: &Gl, pr: &Program, fx: &EffectParams, w: i32, h: i32, step_x: f32, step_y: f32, ce: Option<&CustomEffect>) {
    if pr.u_tex >= 0 {
        g.uniform_1i(pr.u_tex, 0);
    }
    if pr.u_tex1 >= 0 {
        g.uniform_1i(pr.u_tex1, 1);
    }
    if pr.u_tex2 >= 0 {
        g.uniform_1i(pr.u_tex2, 2);
    }
    if pr.u_tex3 >= 0 {
        g.uniform_1i(pr.u_tex3, 3);
    }
    if pr.u_step >= 0 {
        g.uniform_2f(pr.u_step, step_x, step_y);
    }
    if pr.u_radius >= 0 {
        g.uniform_1f(pr.u_radius, fx.radius);
    }
    if pr.u_amount >= 0 {
        g.uniform_1f(pr.u_amount, fx.amount);
    }
    if pr.u_color >= 0 {
        let c = |shift: u32| ((fx.color >> shift) & 0xFF) as f32 / 255.0;
        g.uniform_4f(pr.u_color, c(0), c(8), c(16), c(24));
    }
    if pr.u_offset >= 0 {
        g.uniform_2f(pr.u_offset, if w > 0 { fx.offset_x / w as f32 } else { 0.0 }, if h > 0 { fx.offset_y / h as f32 } else { 0.0 });
    }
    if pr.u_u >= 0 {
        g.uniform_4fv(pr.u_u, &ce.map_or([0.0; 16], |c| c.u));
    }
}

/// Draws `dl` into a w x h texture of its own instead of the current framebuffer, and
/// reads it back: `rgba` gets w * h * 4 bytes, rows top to bottom, straight (not
/// premultiplied) alpha.
pub fn render_to_rgba(dl: &DrawList, w: i32, h: i32, rgba: &mut Vec<u8>) -> bool {
    run_before_render(); // the atlas's pending rows
    rgba.clear();
    if w <= 0 || h <= 0 {
        return false;
    }
    let Some(g) = BE.with(|b| {
        let b = b.borrow();
        if b.ready { b.gl.clone() } else { None }
    }) else {
        return false;
    };
    let prev_fbo = g.get_integer(gl::FRAMEBUFFER_BINDING);
    let prev_tex = g.get_integer(gl::TEXTURE_BINDING_2D);
    let prev_viewport = g.get_integer4(gl::VIEWPORT);
    let max_size = g.get_integer(gl::MAX_TEXTURE_SIZE);
    if max_size > 0 && (w > max_size || h > max_size) {
        return false;
    }
    let tex = g.gen_texture();
    g.bind_texture(gl::TEXTURE_2D, tex);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST);
    g.tex_parameter(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST);
    g.tex_image_2d(gl::TEXTURE_2D, 0, gl::RGBA, w, h, gl::RGBA, None);
    let fbo = g.gen_framebuffer();
    g.bind_framebuffer(gl::FRAMEBUFFER, fbo);
    g.framebuffer_texture_2d(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, tex, 0);
    let ok = g.check_framebuffer_status(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
    if ok {
        g.viewport(0, 0, w, h);
        g.disable(gl::SCISSOR_TEST);
        g.clear_color(0.0, 0.0, 0.0, 0.0);
        g.clear(gl::COLOR_BUFFER_BIT);
        // this target is the "screen" render() draws to and restores
        render(dl, w, h);
        g.bind_framebuffer(gl::FRAMEBUFFER, fbo);
        let (wu, hu) = (w as usize, h as usize);
        let mut px = vec![0u8; wu * hu * 4];
        let pack = g.get_integer(gl::PACK_ALIGNMENT); // the host's, put back afterwards
        g.pixel_store(gl::PACK_ALIGNMENT, 1);
        g.read_pixels(0, 0, w, h, gl::RGBA, &mut px);
        g.pixel_store(gl::PACK_ALIGNMENT, pack);
        // GL's rows run bottom up, and everything is drawn premultiplied
        rgba.resize(px.len(), 0);
        let stride = wu * 4;
        for y in 0..hu {
            let src = &px[(hu - 1 - y) * stride..(hu - y) * stride];
            let dst = &mut rgba[y * stride..(y + 1) * stride];
            for x in 0..wu {
                let a = src[x * 4 + 3] as i32;
                if a == 0 {
                    dst[x * 4..x * 4 + 4].fill(0);
                    continue;
                }
                for c in 0..3 {
                    dst[x * 4 + c] = ((src[x * 4 + c] as i32 * 255 + a / 2) / a).min(255) as u8;
                }
                dst[x * 4 + 3] = a as u8;
            }
        }
    }
    g.bind_framebuffer(gl::FRAMEBUFFER, prev_fbo as u32);
    g.delete_framebuffer(fbo);
    g.delete_texture(tex);
    g.bind_texture(gl::TEXTURE_2D, prev_tex as u32);
    g.viewport(prev_viewport[0], prev_viewport[1], prev_viewport[2], prev_viewport[3]);
    ok
}

/// Draws one frame into whatever framebuffer is current. Saves and restores the GL state
/// it touches when the host says it draws into the context too.
pub fn render(dl: &DrawList, fb_w: i32, fb_h: i32) {
    run_before_render(); // the atlas's pending rows
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !b.ready || fb_w <= 0 || fb_h <= 0 {
            return;
        }
        let Some(gl_rc) = b.gl.clone() else { return };
        render_frame(&gl_rc, b, dl, fb_w, fb_h);
    });
}

/// The pass that is the screen's: the only one, with no layer in the app.
#[inline(always)]
fn screen(pass: usize) -> bool {
    !DrawList::layered() || pass == 0
}

/// A layer drawn back.
#[inline(always)]
fn from_layer(c: &DrawCmd) -> bool {
    DrawList::layered() && c.tex_pass >= 0
}

fn render_frame(g: &Gl, b: &mut Backend, dl: &DrawList, fb_w: i32, fb_h: i32) {
    let sh = draw_shared();
    // the damage as GL's scissor takes it: whole pixels, rows from the bottom
    let damage = || {
        let (dx0, dx1) = (f2i(sh.damage.x0.floor()), f2i(sh.damage.x1.ceil()));
        let (dy0, dy1) = (f2i(sh.damage.y0.floor()), f2i(sh.damage.y1.ceil()));
        (dx0, fb_h - dy1, dx1 - dx0, dy1 - dy0)
    };
    if dl.indices().is_empty() {
        // nothing drawn is still a frame: what was in the damage has gone
        if sh.partial && sh.partial_clear && !sh.damage.empty() {
            let was_scissor = g.is_enabled(gl::SCISSOR_TEST);
            let (x, y, w, h) = damage();
            g.enable(gl::SCISSOR_TEST);
            g.scissor(x, y, w, h);
            g.clear_color(sh.clear[0], sh.clear[1], sh.clear[2], sh.clear[3]);
            g.clear(gl::COLOR_BUFFER_BIT);
            if !was_scissor {
                g.disable(gl::SCISSOR_TEST);
            }
        }
        return;
    }

    // -- what whoever drew before will expect to find again --
    // Only for a host that draws more into this context itself; one that owns it says so,
    // and then only the framebuffer is asked.
    let keep = sh.gl_keep_host_state;
    let cmds = dl.commands();
    let last_fbo = g.get_integer(gl::FRAMEBUFFER_BINDING);
    // whether the screen's target keeps alpha (copy_backdrop()): asked only of a
    // framebuffer object, and only in a frame that blends through a shader
    let mut screen_alpha = false;
    if last_fbo != 0 && cmds.iter().any(|c| c.pass == 0 && c.tex_pass >= 0 && blend_needs_shader(c.blend)) {
        screen_alpha = g.get_framebuffer_attachment_parameter(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::FRAMEBUFFER_ATTACHMENT_ALPHA_SIZE) > 0;
    }
    struct Host {
        program: i32,
        active: i32,
        /// unit 0's texture, then units 1..3's
        units: [i32; 4],
        array_buffer: i32,
        vao: i32,
        viewport: [i32; 4],
        scissor: [i32; 4],
        blend: [i32; 6],
        was: [bool; 5],
    }
    let host = keep.then(|| {
        let active = g.get_integer(gl::ACTIVE_TEXTURE);
        let program = g.get_integer(gl::CURRENT_PROGRAM);
        // each read on its unit: TEXTURE_BINDING_2D is the active unit's
        let mut units = [0; 4];
        for (u, slot) in units.iter_mut().enumerate() {
            g.active_texture(gl::TEXTURE0 + u as u32);
            *slot = g.get_integer(gl::TEXTURE_BINDING_2D);
        }
        g.active_texture(gl::TEXTURE0);
        Host {
            program,
            active,
            units,
            array_buffer: g.get_integer(gl::ARRAY_BUFFER_BINDING),
            vao: g.get_integer(gl::VERTEX_ARRAY_BINDING),
            viewport: g.get_integer4(gl::VIEWPORT),
            scissor: g.get_integer4(gl::SCISSOR_BOX),
            blend: [gl::BLEND_SRC_RGB, gl::BLEND_DST_RGB, gl::BLEND_SRC_ALPHA, gl::BLEND_DST_ALPHA, gl::BLEND_EQUATION_RGB, gl::BLEND_EQUATION_ALPHA].map(|p| g.get_integer(p)),
            was: [gl::BLEND, gl::CULL_FACE, gl::DEPTH_TEST, gl::STENCIL_TEST, gl::SCISSOR_TEST].map(|c| g.is_enabled(c)),
        }
    });
    // only a frame with a stencil-then-cover fill touches the stencil state
    let passes = dl.passes();
    let stencils = passes.iter().any(|p| p.stencil);
    let host_stencil = (keep && stencils).then(|| HostStencil::save(g));

    // -- state --
    g.enable(gl::BLEND);
    g.blend_equation(gl::FUNC_ADD);
    g.blend_func_separate(gl::ONE, gl::ONE_MINUS_SRC_ALPHA, gl::ONE, gl::ONE_MINUS_SRC_ALPHA); // premultiplied
    g.disable(gl::CULL_FACE);
    g.disable(gl::DEPTH_TEST);
    g.disable(gl::STENCIL_TEST);
    g.enable(gl::SCISSOR_TEST);

    g.use_program(b.program);
    g.uniform_1i(b.u_tex, 0);
    g.active_texture(gl::TEXTURE0);

    g.bind_vertex_array(b.vao);
    g.bind_buffer(gl::ARRAY_BUFFER, b.vbo);
    g.bind_buffer(gl::ELEMENT_ARRAY_BUFFER, b.ibo);
    g.enable_vertex_attrib_array(0);
    g.enable_vertex_attrib_array(1);
    g.enable_vertex_attrib_array(2);
    g.vertex_attrib_pointer(0, 2, gl::FLOAT, false, 20, 0);
    g.vertex_attrib_pointer(1, 2, gl::FLOAT, false, 20, 8);
    g.vertex_attrib_pointer(2, 4, gl::UNSIGNED_BYTE, true, 20, 16);
    g.buffer_data(gl::ARRAY_BUFFER, bytes_of(dl.vertices()), gl::STREAM_DRAW);
    g.buffer_data(gl::ELEMENT_ARRAY_BUFFER, bytes_of(dl.indices()), gl::STREAM_DRAW);

    // -- the passes --
    // A layer has to be drawn before the command that draws it back, and that command is
    // in the pass above it: deepest first does it.
    for t in &mut b.targets {
        t.busy = false;
    }
    b.stats = FrameStats::default();
    // (without a layer in the app the rest of this is not in it: DrawList::layered)
    let n = if DrawList::layered() { passes.len() } else { passes.len().min(1) };
    // which target each pass ended up in, as an index into the targets; -1 is "the
    // screen", or "there was no room"
    let mut made = vec![-1i32; n];
    let mut levels = Vec::new();
    pass_levels(passes, &mut levels);

    // -- which layers are the same as last frame --
    let (vtx, idx) = (dl.vertices(), dl.indices());
    let mut of_pass: Vec<Vec<i32>> = vec![Vec::new(); n];
    let mut back_by = vec![-1i32; n];
    for (ci, c) in cmds.iter().enumerate() {
        if c.pass >= 0 && (c.pass as usize) < n {
            of_pass[c.pass as usize].push(ci as i32);
        }
        if c.tex_pass > 0 && (c.tex_pass as usize) < n {
            back_by[c.tex_pass as usize] = ci as i32;
        }
    }
    let mut key = vec![0u64; n];
    let mut hit = vec![false; n];
    layer_keys(dl, &of_pass, &back_by, &mut key);
    // last frame's texture for every layer whose key holds, found by what drew it
    if DrawList::layered() {
        match_layers(dl, &key, &mut b.cache, &mut b.targets, &mut hit, &mut made);
    }

    for &level in &levels {
        for pi in 0..n {
            let p = passes[pi];
            if p.depth != level {
                continue;
            }
            if hit[pi] {
                b.stats.layers_cached += 1;
                continue; // last frame's texture is this frame's
            }
            if !screen(pi) {
                b.stats.layers_drawn += 1;
            }
            let (mut vw, mut vh) = (fb_w, fb_h);
            let proj;
            let mut stencil_ok = false; // this pass's target has a stencil

            if screen(pi) {
                g.bind_framebuffer(gl::FRAMEBUFFER, last_fbo as u32);
                proj = ortho(0.0, 0.0, fb_w as f32, fb_h as f32, false);
                // only the damage is drawn; the rest of the target is last frame's.
                // Cleared first, as the host would have cleared the whole of it.
                if sh.partial && sh.partial_clear {
                    let (x, y, w, h) = damage();
                    g.viewport(0, 0, fb_w, fb_h);
                    g.enable(gl::SCISSOR_TEST);
                    g.scissor(x, y, w, h);
                    g.clear_color(sh.clear[0], sh.clear[1], sh.clear[2], sh.clear[3]);
                    g.clear(gl::COLOR_BUFFER_BIT);
                }
            } else {
                // layer.textureSize: a texture of its own size, the box drawn scaled to
                // fill it
                vw = if p.tex_w > 0 { p.tex_w } else { f2i(p.box_.x1 - p.box_.x0 + 0.5) };
                vh = if p.tex_h > 0 { p.tex_h } else { f2i(p.box_.y1 - p.box_.y0 + 0.5) };
                let ti = take_target(g, b, vw, vh);
                made[pi] = ti;
                if ti < 0 {
                    continue; // out of memory; the layer simply is not drawn
                }
                let t = &mut b.targets[ti as usize];
                g.bind_framebuffer(gl::FRAMEBUFFER, t.fbo);
                // stencil-then-cover fills count in a stencil of the layer's own, from 0
                stencil_ok = p.stencil && attach_stencil(g, t);
                // into the texture with y the other way up: the item's top lands in row
                // 0, which is where v = 0 samples
                proj = ortho(p.box_.x0, p.box_.y0, p.box_.x1, p.box_.y1, true);
                g.viewport(0, 0, t.w, t.h);
                g.disable(gl::SCISSOR_TEST);
                g.clear_color(0.0, 0.0, 0.0, 0.0);
                if stencil_ok {
                    g.stencil_mask(0xFF);
                    g.clear_stencil(0);
                    g.clear(gl::COLOR_BUFFER_BIT | gl::STENCIL_BUFFER_BIT);
                } else {
                    g.clear(gl::COLOR_BUFFER_BIT);
                }
                g.enable(gl::SCISSOR_TEST);
            }

            g.viewport(0, 0, vw, vh);
            g.use_program(b.program);
            g.uniform_1i(b.u_tex, 0);
            g.uniform_matrix_4fv(b.u_proj, &proj);
            let mut bound_sampler = Sampler::Linear;
            // box pixels to target pixels: 1 unless the layer has a texture size of its own
            let kx = if screen(pi) { 1.0 } else { vw as f32 / (p.box_.x1 - p.box_.x0) };
            let ky = if screen(pi) { 1.0 } else { vh as f32 / (p.box_.y1 - p.box_.y0) };
            g.bind_vertex_array(b.vao);
            g.bind_buffer(gl::ARRAY_BUFFER, b.vbo);
            g.bind_buffer(gl::ELEMENT_ARRAY_BUFFER, b.ibo);
            g.enable_vertex_attrib_array(2);

            // bound already, so a run of commands on one texture and one scissor sets
            // neither again
            let mut bound_tex = 0u32;
            let mut last_sc = [-1i32; 4];
            let (ox, oy) = if screen(pi) { (0.0, 0.0) } else { (p.box_.x0, p.box_.y0) };

            for &ci in &of_pass[pi] {
                let cmd: &DrawCmd = &cmds[ci as usize];
                if cmd.elem_count == 0 || cmd.clip.empty() {
                    continue;
                }
                // a fill by stencil and cover where there is no stencil would cover its
                // whole box: not drawn at all instead
                if cmd.stencil != StencilMode::None && !stencil_ok {
                    continue;
                }
                // The scissor is in the target's pixels: whole pixels, rounded outward.
                // The screen counts its rows from the bottom; a layer's from the top.
                let mut fx0 = ((cmd.clip.x0 - ox) * kx).floor();
                let mut fx1 = ((cmd.clip.x1 - ox) * kx).ceil();
                let mut fy0 = if screen(pi) { (vh as f32 - (cmd.clip.y1 - oy)).floor() } else { ((cmd.clip.y0 - oy) * ky).floor() };
                let mut fy1 = if screen(pi) { (vh as f32 - (cmd.clip.y0 - oy)).ceil() } else { ((cmd.clip.y1 - oy) * ky).ceil() };
                // the screen's commands only inside the damage
                if screen(pi) && sh.partial {
                    fx0 = fx0.max(sh.damage.x0.floor());
                    fx1 = fx1.min(sh.damage.x1.ceil());
                    fy0 = fy0.max(vh as f32 - sh.damage.y1.ceil());
                    fy1 = fy1.min(vh as f32 - sh.damage.y0.floor());
                }
                let (x, y, w, h) = (f2i(fx0), f2i(fy0), f2i(fx1 - fx0), f2i(fy1 - fy0));
                if w <= 0 || h <= 0 {
                    continue;
                }
                if [x, y, w, h] != last_sc {
                    g.scissor(x, y, w, h);
                    last_sc = [x, y, w, h];
                }

                if from_layer(cmd) {
                    // a layer being drawn back: whatever effect it carries has already
                    // turned its texture into what is wanted; here it is a textured quad
                    let ti = made.get(cmd.tex_pass as usize).copied().unwrap_or(-1);
                    if ti < 0 {
                        continue;
                    }
                    if bound_tex != b.targets[ti as usize].tex {
                        bound_tex = b.targets[ti as usize].tex;
                        g.bind_texture(gl::TEXTURE_2D, bound_tex);
                    }
                } else {
                    let t = if cmd.tex != 0 { cmd.tex } else { b.white };
                    if bound_tex != t {
                        bound_tex = t;
                        g.bind_texture(gl::TEXTURE_2D, t);
                    }
                }

                // how the texture is sampled: a sampler object only while a command asks
                if cmd.sampler != bound_sampler {
                    let so = sampler_object(g, b, cmd.sampler);
                    g.bind_sampler(0, so);
                    bound_sampler = cmd.sampler;
                }
                let offset = cmd.idx_offset as usize * 4;

                // A layer drawn back with a blend mode that reads the backdrop: the
                // target under it copied, bound second, and the BlendShader drawing the
                // finished pixels, blending off.
                if from_layer(cmd) && blend_needs_shader(cmd.blend) {
                    let bp = variant_program(g, b, Variant::BlendShader);
                    let q = idx[cmd.idx_offset as usize] as usize;
                    // corners in the target's pixels, rows from the top
                    let corner = |i: usize| {
                        let v = vtx[i].pos;
                        Vec2 { x: (v.x - ox) * kx, y: (v.y - oy) * ky }
                    };
                    let sy_top = if screen(pi) { vh - (y + h) } else { y }; // the scissor, rows from the top
                    let region = bp.and_then(|_| backdrop_region(corner(q), corner(q + 1), corner(q + 3), x, sy_top, x + w, sy_top + h, vw, vh));
                    if let (Some(bp), Some(br)) = (bp, region) {
                        let (cw, ch, bt) = copy_backdrop(g, b, &br, screen(pi), screen_alpha, vh);
                        let bvp: VariantParams = backdrop_params(cmd.blend, corner(q), corner(q + 1), corner(q + 3), &br, cw, ch, screen(pi));
                        g.active_texture(gl::TEXTURE0 + 1);
                        g.bind_texture(gl::TEXTURE_2D, bt);
                        g.active_texture(gl::TEXTURE0);
                        g.use_program(bp.prog);
                        if bp.u_proj >= 0 {
                            g.uniform_matrix_4fv(bp.u_proj, &proj);
                        }
                        if bp.u_tex >= 0 {
                            g.uniform_1i(bp.u_tex, 0);
                        }
                        if bp.u_tex1 >= 0 {
                            g.uniform_1i(bp.u_tex1, 1);
                        }
                        if bp.u_p >= 0 {
                            g.uniform_4fv(bp.u_p, &bvp.p);
                        }
                        let layer = b.targets[made[cmd.tex_pass as usize] as usize].tex;
                        g.bind_texture(gl::TEXTURE_2D, layer);
                        g.disable(gl::BLEND);
                        g.draw_elements_u32(gl::TRIANGLES, cmd.elem_count as i32, offset);
                        g.enable(gl::BLEND);
                        g.use_program(b.program);
                        bound_tex = layer;
                        continue;
                    }
                    // no copy after all: whatever was bound on the way out, the layer is
                    // what this command samples
                    g.bind_texture(gl::TEXTURE_2D, bound_tex);
                }

                // a shader variant: its own program for this one command, with its
                // parameters, then back to the main one
                let vp = if cmd.variant != Variant::None { variant_program(g, b, cmd.variant) } else { None };
                if let Some(vp) = vp {
                    g.use_program(vp.prog);
                    if vp.u_proj >= 0 {
                        g.uniform_matrix_4fv(vp.u_proj, &proj);
                    }
                    if vp.u_tex >= 0 {
                        g.uniform_1i(vp.u_tex, 0);
                    }
                    if vp.u_p >= 0
                        && cmd.vparams >= 0
                        && let Some(params) = dl.variant_params().get(cmd.vparams as usize)
                    {
                        g.uniform_4fv(vp.u_p, &params.p);
                    }
                    // its second texture: the layer tagged tex1, on unit 1; white where
                    // there is none
                    if vp.u_tex1 >= 0 {
                        let mut t1 = b.white;
                        let sp = if cmd.tex1.is_some() { dl.pass_of(cmd.tex1) } else { -1 };
                        if sp > 0 && (sp as usize) < made.len() && made[sp as usize] >= 0 {
                            t1 = b.targets[made[sp as usize] as usize].tex;
                        }
                        g.uniform_1i(vp.u_tex1, 1);
                        g.active_texture(gl::TEXTURE0 + 1);
                        g.bind_texture(gl::TEXTURE_2D, t1);
                        g.active_texture(gl::TEXTURE0);
                    }
                }

                // layer.blendMode: a blend state for this one command
                let blended = cmd.blend != BlendMode::Normal && !blend_needs_shader(cmd.blend);
                if blended {
                    set_blend(g, cmd.blend);
                }
                if cmd.stencil != StencilMode::None {
                    set_stencil(g, cmd.stencil);
                }
                g.draw_elements_u32(gl::TRIANGLES, cmd.elem_count as i32, offset);
                if cmd.stencil != StencilMode::None {
                    set_stencil(g, StencilMode::None);
                }
                if blended {
                    set_blend(g, BlendMode::Normal);
                }
                if vp.is_some() {
                    g.use_program(b.program);
                }
            }
            if bound_sampler != Sampler::Linear {
                g.bind_sampler(0, 0);
            }
        }

        // The effects on the layers just finished, applied before the level above draws
        // them back.
        if level == 0 {
            continue;
        }
        for lp in 1..n {
            if passes[lp].depth != level || back_by[lp] < 0 {
                continue;
            }
            let cmd = &cmds[back_by[lp] as usize];
            if cmd.tex_pass < 0 || !cmd.effect.any() {
                continue;
            }
            let tp = cmd.tex_pass as usize;
            if tp >= n || passes[tp].depth != level {
                continue;
            }
            if hit[tp] {
                continue; // the cached texture already has its effect
            }
            let si = made[tp];
            if si < 0 {
                continue;
            }
            let fx = cmd.effect;
            let pr = if fx.kind == EffectKind::Custom { custom_program(g, b, dl.shader(fx.program)) } else { effect_program(g, b, fx.kind) };
            let Some(pr) = pr.filter(|p| p.prog != 0) else {
                continue;
            };
            let (tw, th) = (b.targets[si as usize].w, b.targets[si as usize].h);

            // each pass replaces its target, so nothing blends and nothing is scissored
            // until the effect is done
            g.disable(gl::SCISSOR_TEST);
            g.disable(gl::BLEND);
            g.clear_color(0.0, 0.0, 0.0, 0.0);
            let done = |g: &Gl| {
                g.enable(gl::BLEND);
                g.enable(gl::SCISSOR_TEST);
            };
            // flipped, like the layer pass: the quad's top, where v = 0 is sampled, is
            // written into row 0
            let into = |g: &Gl, t: &Target, prog: &Program| {
                g.bind_framebuffer(gl::FRAMEBUFFER, t.fbo);
                g.viewport(0, 0, t.w, t.h);
                g.clear(gl::COLOR_BUFFER_BIT);
                g.use_program(prog.prog);
                if prog.u_proj >= 0 {
                    g.uniform_matrix_4fv(prog.u_proj, &ortho(0.0, 0.0, t.w as f32, t.h as f32, true));
                }
            };

            let result;
            if fx.kind == EffectKind::Blur || fx.kind == EffectKind::Shadow {
                let Some(blur) = effect_program(g, b, EffectKind::Blur).filter(|p| p.prog != 0) else {
                    done(g);
                    continue;
                };
                // Wider than a few pixels, a blur is run at half resolution; wider still,
                // on a smaller copy: the layer halved, and halved again, each step a 2 x 2
                // average through the linear filter, until the blur fits its 24 taps --
                // down to a sixteenth. The first blur pass halves once more itself.
                let mut want = if fx.radius >= 8.0 { 2 } else { 1 };
                while want < 16 && fx.radius * BLUR_REACH / want as f32 > 24.0 {
                    want *= 2;
                }
                let (mut src, mut sw, mut shh, mut got) = (si, tw, th, 1);
                while got * 2 < want {
                    let (dw, dh) = ((sw + 1) / 2, (shh + 1) / 2);
                    let d = take_target(g, b, dw, dh);
                    if d < 0 {
                        break;
                    }
                    let copy = EffectParams { kind: EffectKind::Blur, ..EffectParams::default() };
                    into(g, &b.targets[d as usize], &blur);
                    g.bind_texture(gl::TEXTURE_2D, b.targets[src as usize].tex);
                    set_effect_uniforms(g, &blur, &copy, dw, dh, 0.0, 0.0, None);
                    draw_fx_quad(g, b, dw, dh);
                    src = d;
                    sw = dw;
                    shh = dh;
                    got *= 2;
                }
                let half = want > 1;
                let (bw, bh) = if half { ((sw + 1) / 2, (shh + 1) / 2) } else { (sw, shh) };
                let k = if half { got * 2 } else { 1 } as f32;

                let across = take_target(g, b, bw, bh);
                let down = if across >= 0 { take_target(g, b, bw, bh) } else { -1 };
                if down < 0 {
                    done(g);
                    continue;
                }
                let b1 = EffectParams { kind: EffectKind::Blur, radius: fx.radius / k, ..fx };

                into(g, &b.targets[across as usize], &blur);
                g.bind_texture(gl::TEXTURE_2D, b.targets[src as usize].tex);
                set_effect_uniforms(g, &blur, &b1, bw, bh, (if half { 2.0 } else { 1.0 }) / sw as f32, 0.0, None);
                draw_fx_quad(g, b, bw, bh);

                into(g, &b.targets[down as usize], &blur);
                g.bind_texture(gl::TEXTURE_2D, b.targets[across as usize].tex);
                set_effect_uniforms(g, &blur, &b1, bw, bh, 0.0, 1.0 / bh as f32, None);
                draw_fx_quad(g, b, bw, bh);

                if fx.kind == EffectKind::Blur {
                    // drawn back as it is: the linear filter scales a half-size blur up
                    result = down;
                } else {
                    // the shadow, full size, from the blurred alpha; then the layer
                    // itself over it, premultiplied onto premultiplied
                    let out = take_target(g, b, tw, th);
                    if out < 0 {
                        done(g);
                        continue;
                    }
                    into(g, &b.targets[out as usize], &pr);
                    g.bind_texture(gl::TEXTURE_2D, b.targets[down as usize].tex);
                    set_effect_uniforms(g, &pr, &fx, tw, th, 0.0, 0.0, None);
                    draw_fx_quad(g, b, tw, th);

                    g.enable(gl::BLEND);
                    g.use_program(b.program);
                    g.uniform_1i(b.u_tex, 0);
                    g.uniform_matrix_4fv(b.u_proj, &ortho(0.0, 0.0, tw as f32, th as f32, true));
                    g.bind_texture(gl::TEXTURE_2D, b.targets[si as usize].tex);
                    draw_fx_quad(g, b, tw, th);
                    g.disable(gl::BLEND);
                    result = out;
                }
            } else {
                let out = take_target(g, b, tw, th);
                if out < 0 {
                    done(g);
                    continue;
                }
                // a ShaderEffect's numbers and its own textures: an Image's picture, or
                // the layer its item was drawn into, on units 1..3; white where none
                let ce = if fx.kind == EffectKind::Custom && fx.custom >= 0 { dl.customs().get(fx.custom as usize) } else { None };
                // ...and its vertex stage over its mesh, when it has one that compiles:
                // drawn instead of the one quad
                let vpr = match ce {
                    Some(c) if c.vertex >= 0 => custom_vs_program(g, b, dl.shader(c.vertex), dl.shader(fx.program)),
                    _ => None,
                };
                let prog = vpr.unwrap_or(pr);
                into(g, &b.targets[out as usize], &prog);
                if let Some(ce) = ce {
                    for k in 0..3 {
                        let mut t = b.white;
                        if ce.tex[k] != 0 {
                            t = ce.tex[k];
                        } else if ce.key[k].is_some() {
                            let sp = dl.pass_of(ce.key[k]);
                            if sp > 0 && (sp as usize) < made.len() && made[sp as usize] >= 0 {
                                t = b.targets[made[sp as usize] as usize].tex;
                            }
                        }
                        g.active_texture(gl::TEXTURE0 + 1 + k as u32);
                        g.bind_texture(gl::TEXTURE_2D, t);
                    }
                }
                g.active_texture(gl::TEXTURE0);
                g.bind_texture(gl::TEXTURE_2D, b.targets[si as usize].tex);
                set_effect_uniforms(g, &prog, &fx, tw, th, 0.0, 0.0, ce);
                match (vpr, ce) {
                    (Some(vpr), Some(ce)) => {
                        let mut m = ortho(0.0, 0.0, tw as f32, th as f32, true);
                        scale_columns_dp(&mut m, ce.dp);
                        if vpr.u_mat >= 0 {
                            g.uniform_matrix_4fv(vpr.u_mat, &m);
                        }
                        let mut mesh = Vec::new();
                        effect_mesh(ce, tw, th, &mut mesh);
                        draw_fx_mesh(g, b, &mesh);
                    }
                    _ => draw_fx_quad(g, b, tw, th),
                }
                result = out;
            }

            made[tp] = result;
            b.stats.effect_passes += 1;
            done(g);
        }

        // layer.mipmap: the finished texture's mipmaps, before the level above draws it
        // back. A cached one has them already.
        for pi in 1..n {
            if passes[pi].depth != level || !passes[pi].mipmap || hit[pi] || made[pi] < 0 {
                continue;
            }
            g.bind_texture(gl::TEXTURE_2D, b.targets[made[pi] as usize].tex);
            g.generate_mipmap(gl::TEXTURE_2D);
        }
    }

    // -- keep what was drawn for next frame --
    for pi in 1..n {
        if hit[pi] || made[pi] < 0 {
            continue;
        }
        b.cache[pi].key = key[pi];
        b.cache[pi].target = made[pi];
        b.targets[made[pi] as usize].held = true;
    }
    trim_targets(g, b);

    // -- put it back --
    g.bind_framebuffer(gl::FRAMEBUFFER, last_fbo as u32);
    let Some(host) = host else {
        // what a host's next glClear relies on even when it keeps nothing else: no
        // scissor, the whole framebuffer
        g.disable(gl::SCISSOR_TEST);
        g.viewport(0, 0, fb_w, fb_h);
        return;
    };
    g.use_program(host.program as u32);
    for u in (0..4).rev() {
        g.active_texture(gl::TEXTURE0 + u as u32);
        g.bind_texture(gl::TEXTURE_2D, host.units[u] as u32);
    }
    g.active_texture(host.active as u32);
    g.bind_vertex_array(host.vao as u32);
    g.bind_buffer(gl::ARRAY_BUFFER, host.array_buffer as u32);
    g.blend_equation_separate(host.blend[4] as u32, host.blend[5] as u32);
    g.blend_func_separate(host.blend[0] as u32, host.blend[1] as u32, host.blend[2] as u32, host.blend[3] as u32);
    let set = |cap: u32, on: bool| if on { g.enable(cap) } else { g.disable(cap) };
    set(gl::BLEND, host.was[0]);
    set(gl::CULL_FACE, host.was[1]);
    set(gl::DEPTH_TEST, host.was[2]);
    set(gl::STENCIL_TEST, host.was[3]);
    if let Some(hs) = &host_stencil {
        hs.restore(g);
    }
    set(gl::SCISSOR_TEST, host.was[4]);
    g.viewport(host.viewport[0], host.viewport[1], host.viewport[2], host.viewport[3]);
    g.scissor(host.scissor[0], host.scissor[1], host.scissor[2], host.scissor[3]);
}
