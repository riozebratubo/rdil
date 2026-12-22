//! The graphics backend on Metal (DIL's dil_metal.mm). `vulkan.rs`'s renderer, drawn the
//! Metal way: the same draw list, the same layers with their per-size pool and their
//! frame-to-frame cache, the same effects and ShaderEffects. The shaders are MSL source
//! rdilc wrote (`rdil_shaders::msl` for the built-ins, a screen's own registered by
//! generated code), compiled here by the device: no .metallib, no Metal toolchain to build
//! an app, and the OS caches what it compiled.
//!
//! **Unverified** (DECISIONS.md D23): written without a Mac, type-checked for Apple
//! targets only. It is first built, run and compared with DIL's on the Mac (R12).
//!
//! Every Metal call is `rdil_sys::metal::Gpu`'s, the checked layer: this file holds ids and
//! has no `unsafe` but the promise a host makes for its CAMetalLayer (`set_native_window`).
//!
//! One device and one queue for every window: the host points set_native_window() at the
//! main window's CAMetalLayer or a child's before each frame_begin(), and textures,
//! pipelines and layer targets are shared between them.
//!
//! Buffering: up to three command buffers in flight. Each frame (and each render_to_rgba)
//! takes the next slot, whose vertex and index buffers it writes after waiting for the
//! command buffer that last used them. Uniforms and the effect quads go in as bytes.
//! Textures are private to the GPU: pixels reach them by a blit from a staging buffer,
//! recorded in an upload command buffer that is committed just before the next frame's.
//!
//! Coordinates: every pass is drawn with the item's top in row 0 of its target. Metal's
//! clip y points up and a texture's row 0 is the top, so every projection here is GL's
//! unflipped one, the screen's and the layers' alike.

use super::{Format, FrameStats};
use crate::draw::{
    BLUR_REACH, BlendFactor, BlendMode, CachedLayerSlot, CustomEffect, DrawCmd, DrawList, DrawVert, EffectKind, EffectParams, HeldTarget, Sampler, StencilMode, TextureId, VARIANT_COUNT, Variant, VariantParams, Vec2, backdrop_params, backdrop_region,
    blend_needs_shader, draw_shared, effect_mesh, f2i, layer_keys, match_layers, note_texture, pass_levels, porter_duff, run_before_render, scale_columns_dp, variant_shader,
};
use rdil_core::pod::bytes_of;
use rdil_shaders::msl as ms;
use rdil_sys::metal::{BufId, Compare, Factor, FuncId, Gpu, PipeDesc, PipeId, Smp, StencilFace, StencilId, StencilOp, TexId, TexUse};
use std::cell::RefCell;

pub use rdil_sys::metal::Layer;

/// command buffers in flight
const SLOTS: usize = 3;
/// a layer's texture, as the other backends cap it
const MAX_TARGET: i32 = 4096;
/// every Mac GPU Metal runs on
const MAX_TEXTURE: i32 = 16384;
/// 112; a ShaderEffect's block is its first 80
const FRAG_BYTES: usize = ms::FRAG_UNIFORM_SIZE as usize;
const VERT_BYTES: usize = ms::VERT_UNIFORM_SIZE as usize;

fn complain(what: &str, detail: &str) {
    rdil_core::log::error("rdil", &format!("metal: {what}: {detail}"));
}

fn report(g: &mut Gpu, what: &str) {
    if let Some(f) = g.take_failure() {
        complain(what, &f);
    }
}

/// A texture rdil samples: a picture, the font atlas, or a layer's pixels.
#[derive(Clone, Copy, Default)]
struct Tex {
    tex: Option<TexId>,
    w: i32,
    h: i32,
    /// an R8 texture stored as RGBA8 (no texture swizzle on this GPU)
    r8_as_rgba: bool,
    used: bool,
}

#[derive(Clone, Copy, Default)]
struct Target {
    t: Tex,
    /// a stencil, made the first time a pass drawn into it asks for one, and kept with it
    stencil: Option<TexId>,
    mips: bool,
    busy: bool,
    held: bool,
    idle: i32,
}

impl HeldTarget for Target {
    fn set_held(&mut self, held: bool) {
        self.held = held;
    }
}

#[derive(Clone, Default)]
struct Pipe {
    frag: Option<FuncId>,
    blend_on: Option<PipeId>,
    blend_off: Option<PipeId>,
    modes: Vec<Option<PipeId>>,
    tried: bool,
}

struct CustomShader {
    glsl: String,
    msl: &'static str,
    pipe: Pipe,
}

/// The vertex and index buffers of one command buffer in flight.
#[derive(Clone, Copy, Default)]
struct Slot {
    vbuf: Option<BufId>,
    ibuf: Option<BufId>,
    vcur: usize,
    icur: usize,
}

/// What the pass at depth 0 draws into.
#[derive(Clone, Copy)]
struct Screen {
    tex: TexId,
    w: i32,
    h: i32,
    clear: [f32; 4],
    /// `tex` kept last frame's pixels; only `damage` (x, y, w, h) is cleared and drawn
    partial: bool,
    damage: (i32, i32, i32, i32),
}

struct Ctx {
    gpu: Option<Gpu>,
    vert: Option<FuncId>,
    /// where it presents, if anywhere: the layer of the next frame_begin()
    win: Option<Layer>,
    drawable: Option<TexId>,
    slots: [Slot; SLOTS],

    frame_open: bool,
    /// frame_read_rgb() already committed it: frame_end() only presents
    submitted: bool,
    /// the drawable has had its clearing pass
    screen_done: bool,
    clear: [f32; 4],

    /// a drawable keeps nothing between frames, so partial redraw draws into this, which
    /// does, and blits it whole to the drawable
    retain_on: bool,
    retain_valid: bool,
    retain: Option<(TexId, i32, i32)>,

    /// id - 1
    texs: Vec<Tex>,
    free_ids: Vec<u32>,
    white: Tex,

    /// by EffectKind and the main program at 0
    pipes: [Pipe; 7],
    variants: Vec<Pipe>,
    /// the copy a blend mode reads, grown
    backdrop: Option<(TexId, i32, i32)>,
    /// ShaderEffects with a vertex stage: the pipeline of the stage with the fragment, by
    /// both texts
    vs_pipes: Vec<(String, Option<PipeId>)>,
    passthrough: Pipe,
    customs: Vec<CustomShader>,

    targets: Vec<Target>,
    cache: Vec<CachedLayerSlot>,

    /// stencil-then-cover fills: the main program for a pass with a stencil, writing colour
    /// and not, and what each StencilMode does with it
    stencil_pipes: [Option<PipeId>; 2],
    stencil_states: [Option<StencilId>; 6],

    generation: i32,
    ready: bool,
    loss_requested: bool,
    stats: FrameStats,
}

impl Ctx {
    fn new(generation: i32) -> Ctx {
        Ctx {
            gpu: None,
            vert: None,
            win: None,
            drawable: None,
            slots: [Slot::default(); SLOTS],
            frame_open: false,
            submitted: false,
            screen_done: false,
            clear: [0.0; 4],
            retain_on: false,
            retain_valid: false,
            retain: None,
            texs: Vec::new(),
            free_ids: Vec::new(),
            white: Tex::default(),
            pipes: Default::default(),
            variants: Vec::new(),
            backdrop: None,
            vs_pipes: Vec::new(),
            passthrough: Pipe::default(),
            customs: Vec::new(),
            targets: Vec::new(),
            cache: Vec::new(),
            stencil_pipes: [None; 2],
            stencil_states: [None; 6],
            generation,
            ready: false,
            loss_requested: false,
            stats: FrameStats::default(),
        }
    }
}

thread_local! {
    static M: RefCell<Ctx> = RefCell::new(Ctx::new(1));
    /// The shaders generated code registered (GLSL text -> MSL): they survive a rebuild.
    static REGISTRY: RefCell<Vec<(String, &'static str)>> = const { RefCell::new(Vec::new()) };
}

/// Bytes into a slot's buffer at a 256-byte boundary; a buffer too small is replaced by a
/// larger one (the command buffers already recorded keep the old one alive). The offset.
fn slot_write(g: &mut Gpu, buf: &mut Option<BufId>, cursor: &mut usize, data: &[u8]) -> Option<usize> {
    let mut at = (*cursor + 255) & !255;
    if buf.is_none_or(|b| at + data.len() > g.buffer_len(b)) {
        if let Some(old) = buf.take() {
            g.free_buffer(old);
        }
        *buf = g.create_buffer((data.len() * 2).max(1 << 20), true);
        at = 0;
    }
    let b = (*buf)?;
    g.write_buffer(b, at, data).then(|| {
        *cursor = at + data.len();
        at
    })
}

// ---- textures ----

fn make_texture(g: &mut Gpu, w: i32, h: i32, fmt: Format, target: bool, mips: bool) -> Option<Tex> {
    let mut t = Tex { w, h, ..Tex::default() };
    let usage = if target {
        if mips { TexUse::TargetMips } else { TexUse::Target }
    } else if fmt == Format::R8 && g.swizzle() {
        // one channel, read as white with that channel as the alpha -- premultiplied,
        // (r, r, r, r) -- so a glyph and a filled rectangle share a draw call
        TexUse::TextureR8
    } else {
        // RGBA8 pictures; and R8 where the GPU has no swizzle, stored as (a, a, a, a)
        t.r8_as_rgba = fmt == Format::R8;
        if mips { TexUse::TextureMips } else { TexUse::Texture }
    };
    t.tex = g.create_texture(w, h, usage);
    if t.tex.is_none() {
        complain("newTextureWithDescriptor", "failed");
        return None;
    }
    Some(t)
}

/// Pixels into a texture: a staging buffer and a blit in the pending upload command
/// buffer. Rows are padded to four bytes; no pixels uploads zeros (a private texture's
/// first contents are undefined).
#[allow(clippy::too_many_arguments)]
fn upload(g: &mut Gpu, t: &Tex, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> bool {
    let Some(tex) = t.tex else { return false };
    if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > t.w || y + h > t.h {
        return false;
    }
    let (wu, hu) = (w as usize, h as usize);
    let src_bpp = fmt.bytes();
    let dst_bpp = if fmt == Format::R8 && !t.r8_as_rgba { 1 } else { 4 };
    let row = (wu * dst_bpp + 3) & !3;
    let mut staged = vec![0u8; row * hu];
    if let Some(src) = pixels {
        if src.len() < wu * hu * src_bpp {
            return false;
        }
        for r in 0..hu {
            let s = &src[r * wu * src_bpp..(r + 1) * wu * src_bpp];
            let d = &mut staged[r * row..r * row + wu * dst_bpp];
            if src_bpp == dst_bpp {
                d.copy_from_slice(s);
            } else {
                // R8 into RGBA8: white at the byte's alpha, premultiplied
                for (i, &a) in s.iter().enumerate() {
                    d[i * 4..i * 4 + 4].fill(a);
                }
            }
        }
    }
    let Some(stage) = g.create_buffer(staged.len(), false) else { return false };
    let ok = g.write_buffer(stage, 0, &staged) && g.upload(stage, row, tex, x, y, w, h);
    g.free_buffer(stage); // (the upload's command buffer keeps it until it has run)
    ok
}

fn tex_of(c: &Ctx, id: TextureId) -> Option<Tex> {
    c.texs.get((id as usize).wrapping_sub(1)).copied().filter(|t| id != 0 && t.used)
}

// ---- pipelines ----

fn function(g: &mut Gpu, src: &str, entry: &str) -> Option<FuncId> {
    let f = g.compile(src, entry);
    if f.is_none() {
        report(g, entry);
    }
    f
}

/// A pipeline of `frag`: blending or not, with a fixed-function blend mode, a vertex stage
/// of its own, or for a pass with a stencil (`Some(false)` writes colour, `Some(true)`
/// only counts).
fn make_pipeline(c: &mut Ctx, frag: FuncId, blend: bool, mode: BlendMode, vert: Option<FuncId>, stencil: Option<bool>) -> Option<PipeId> {
    let vert = vert.or(c.vert)?;
    // premultiplied: ONE, ONE_MINUS_SRC_ALPHA
    let mut d = PipeDesc { vert, frag, blend, src_color: Factor::One, dst_color: Factor::OneMinusSrcAlpha, src_alpha: Factor::One, dst_alpha: Factor::OneMinusSrcAlpha, color_max: false, write_color: stencil != Some(true), stencil: stencil.is_some() };
    // layer.blendMode's fixed-function modes, as gl.rs's set_blend()
    match mode {
        BlendMode::Add => {
            d.dst_color = Factor::One;
            d.dst_alpha = Factor::One;
        }
        BlendMode::Multiply => d.src_color = Factor::DstColor,
        BlendMode::Screen => d.dst_color = Factor::OneMinusSrcColor,
        BlendMode::Lighten => {
            d.dst_color = Factor::One;
            d.color_max = true;
        }
        _ => {
            // the Porter-Duff modes: the same factors for alpha
            if let Some((s, dd)) = porter_duff(mode) {
                let f = |k: BlendFactor| match k {
                    BlendFactor::Zero => Factor::Zero,
                    BlendFactor::One => Factor::One,
                    BlendFactor::SrcAlpha => Factor::SrcAlpha,
                    BlendFactor::OneMinusSrcAlpha => Factor::OneMinusSrcAlpha,
                    BlendFactor::DstAlpha => Factor::DstAlpha,
                    BlendFactor::OneMinusDstAlpha => Factor::OneMinusDstAlpha,
                };
                (d.src_color, d.src_alpha) = (f(s), f(s));
                (d.dst_color, d.dst_alpha) = (f(dd), f(dd));
            }
        }
    }
    let g = c.gpu.as_mut()?;
    let p = g.create_pipeline(&d);
    if p.is_none() {
        report(g, "newRenderPipelineState");
    }
    p
}

fn build_pipe(c: &mut Ctx, src: &str, entry: &str, blend_too: bool) -> Pipe {
    let mut p = Pipe { tried: true, ..Pipe::default() };
    p.frag = c.gpu.as_mut().and_then(|g| function(g, src, entry));
    if let Some(frag) = p.frag {
        p.blend_off = make_pipeline(c, frag, false, BlendMode::Normal, None, None);
        if blend_too {
            p.blend_on = make_pipeline(c, frag, true, BlendMode::Normal, None, None);
        }
    }
    p
}

/// Which pipe a draw uses.
#[derive(Clone, Copy)]
enum Which {
    Effect(usize),
    Variant(usize),
    Custom(usize),
    Passthrough,
}

fn pipe_of(c: &Ctx, w: Which) -> &Pipe {
    match w {
        Which::Effect(i) => &c.pipes[i],
        Which::Variant(i) => &c.variants[i],
        Which::Custom(i) => &c.customs[i].pipe,
        Which::Passthrough => &c.passthrough,
    }
}

fn pipe_of_mut(c: &mut Ctx, w: Which) -> &mut Pipe {
    match w {
        Which::Effect(i) => &mut c.pipes[i],
        Which::Variant(i) => &mut c.variants[i],
        Which::Custom(i) => &mut c.customs[i].pipe,
        Which::Passthrough => &mut c.passthrough,
    }
}

/// The program for an effect kind, made the first time it is asked for. Index 0 is the
/// main program, made by init().
fn effect_pipe(c: &mut Ctx, k: EffectKind) -> Option<Which> {
    let i = k as usize;
    if i >= 7 {
        return None;
    }
    if !c.pipes[i].tried {
        let built = match k {
            EffectKind::None => build_pipe(c, ms::MSL_MAIN_FRAG, "dil_MainFrag", true),
            EffectKind::Blur => build_pipe(c, ms::MSL_BLUR_FRAG, "dil_BlurFrag", false),
            EffectKind::Shadow => build_pipe(c, ms::MSL_SHADOW_FRAG, "dil_ShadowFrag", false),
            _ => return None,
        };
        c.pipes[i] = built;
    }
    c.pipes[i].blend_off.map(|_| Which::Effect(i))
}

/// The blending pipeline of a pipe for a fixed-function blend mode; its own blend_on for Normal.
fn pipe_for(c: &mut Ctx, w: Which, m: BlendMode) -> Option<PipeId> {
    let p = pipe_of(c, w);
    let (on, frag) = (p.blend_on, p.frag);
    let Some(frag) = frag else { return on };
    if m == BlendMode::Normal || blend_needs_shader(m) {
        return on;
    }
    let i = m as usize;
    if pipe_of(c, w).modes.get(i).copied().flatten().is_none() {
        let made = make_pipeline(c, frag, true, m, None, None);
        let p = pipe_of_mut(c, w);
        if p.modes.len() <= i {
            p.modes.resize(i + 1, None);
        }
        p.modes[i] = made;
    }
    pipe_of(c, w).modes[i].or(on)
}

/// A shader variant's pipeline, from the MSL its feature registered; None when nothing did
/// (the command is drawn with the main shader) or it would not build.
fn variant_pipe(c: &mut Ctx, v: Variant) -> Option<Which> {
    let i = v as usize;
    if i == 0 || i >= VARIANT_COUNT {
        return None;
    }
    if c.variants.len() < VARIANT_COUNT {
        c.variants.resize(VARIANT_COUNT, Pipe::default());
    }
    if !c.variants[i].tried {
        let s = variant_shader(v)?;
        let (msl, entry) = (s.msl?, s.msl_entry?);
        c.variants[i] = build_pipe(c, msl, entry, true);
    }
    c.variants[i].blend_on.map(|_| Which::Variant(i))
}

/// A ShaderEffect's pipeline: its own MSL when rdilc embedded it (entry point dil_effect),
/// else the passthrough (the layer drawn as it is).
fn custom_pipe(c: &mut Ctx, glsl: Option<&str>) -> Option<Which> {
    let key = glsl.unwrap_or("");
    if let Some(i) = c.customs.iter().position(|s| s.glsl == key) {
        if !c.customs[i].pipe.tried {
            let msl = c.customs[i].msl;
            c.customs[i].pipe = build_pipe(c, msl, "dil_effect", false);
        }
        return c.customs[i].pipe.blend_off.map(|_| Which::Custom(i));
    }
    if !c.passthrough.tried {
        c.passthrough = build_pipe(c, ms::MSL_EFFECT_PASSTHROUGH_FRAG, "dil_EffectPassthroughFrag", false);
        complain("ShaderEffect", "no MSL for this shader (register_shader): drawing the layer unchanged");
    }
    c.passthrough.blend_off.map(|_| Which::Passthrough)
}

// ---- targets (the layers' textures) ----

fn take_target(c: &mut Ctx, mut w: i32, mut h: i32, mips: bool) -> i32 {
    if w <= 0 || h <= 0 {
        return -1;
    }
    w = w.min(MAX_TARGET);
    h = h.min(MAX_TARGET);
    for (i, t) in c.targets.iter_mut().enumerate() {
        if !t.busy && !t.held && t.t.w == w && t.t.h == h && t.mips == mips {
            t.busy = true;
            t.idle = 0;
            return i as i32;
        }
    }
    let Some(mut t) = c.gpu.as_mut().and_then(|g| make_texture(g, w, h, Format::Rgba8, true, mips)) else { return -1 };
    t.used = true;
    c.targets.push(Target { t, stencil: None, mips, busy: true, held: false, idle: 0 });
    c.targets.len() as i32 - 1
}

/// Target `ti`'s stencil, made the first time a pass needs one. False when it cannot be
/// had; the pass's stencil commands are then not drawn.
fn attach_stencil(c: &mut Ctx, ti: usize) -> bool {
    let t = c.targets[ti];
    if t.stencil.is_some() {
        return true;
    }
    c.targets[ti].stencil = c.gpu.as_mut().and_then(|g| g.create_texture(t.t.w, t.t.h, TexUse::Stencil));
    if c.targets[ti].stencil.is_none() {
        complain("layer stencil", "no texture");
    }
    c.targets[ti].stencil.is_some()
}

/// What StencilMode `m` does with the stencil: see gl.rs's set_stencil().
fn stencil_state(c: &mut Ctx, m: StencilMode) -> Option<StencilId> {
    let i = m as usize;
    if i >= 6 {
        return None;
    }
    if c.stencil_states[i].is_some() {
        return c.stencil_states[i];
    }
    let faces = (m != StencilMode::None).then(|| {
        let base = StencilFace { fail: StencilOp::Keep, pass: StencilOp::Keep, compare: Compare::Always, read_mask: 0xFF, write_mask: 0xFF };
        let (mut front, mut back) = (base, base);
        match m {
            StencilMode::FillNonZero => {
                // a layer's rows run the other way, which turns every triangle over and
                // leaves the count's being 0 or not as it was
                front.pass = StencilOp::IncrementWrap;
                back.pass = StencilOp::DecrementWrap;
            }
            StencilMode::FillEvenOdd => {
                for f in [&mut front, &mut back] {
                    f.pass = StencilOp::Invert;
                    f.write_mask = 0x01;
                }
            }
            StencilMode::Fringe => {
                for f in [&mut front, &mut back] {
                    f.compare = Compare::Equal;
                    f.write_mask = 0x00;
                }
            }
            StencilMode::CoverNonZero | StencilMode::CoverEvenOdd => {
                for f in [&mut front, &mut back] {
                    f.compare = Compare::NotEqual;
                    f.read_mask = if m == StencilMode::CoverNonZero { 0xFF } else { 0x01 };
                    f.pass = StencilOp::Zero;
                    f.fail = StencilOp::Zero;
                }
            }
            StencilMode::None => {}
        }
        (front, back)
    });
    c.stencil_states[i] = c.gpu.as_mut()?.create_stencil_state(faces);
    c.stencil_states[i]
}

/// The main program for a pass with a stencil: `counting`, it writes no colour.
fn stencil_pipe(c: &mut Ctx, counting: bool, frag: Option<FuncId>) -> Option<PipeId> {
    let i = counting as usize;
    if c.stencil_pipes[i].is_none()
        && let Some(frag) = frag
    {
        c.stencil_pipes[i] = make_pipeline(c, frag, true, BlendMode::Normal, None, Some(counting));
    }
    c.stencil_pipes[i]
}

fn trim_targets(c: &mut Ctx) {
    let Some(g) = c.gpu.as_mut() else { return };
    let mut remap = vec![-1i32; c.targets.len()];
    let mut kept = Vec::with_capacity(c.targets.len());
    for (i, t) in c.targets.iter_mut().enumerate() {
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
        // let go: a command buffer still in flight keeps the texture alive until it is done
        for tex in [t.t.tex, t.stencil].into_iter().flatten() {
            g.free_texture(tex);
        }
    }
    c.targets = kept;
    for cl in &mut c.cache {
        cl.target = if cl.target >= 0 { remap[cl.target as usize] } else { -1 };
    }
}

// ---- setup and teardown ----

/// Everything goes with the device (the layer's Drop waits for what it runs and lets go of
/// what it made); what a rebuild keeps is the generation and the window.
fn teardown(c: &mut Ctx) {
    let mut fresh = Ctx::new(c.generation);
    fresh.win = c.win;
    *c = fresh;
}

pub fn generation() -> i32 {
    M.with(|c| c.borrow().generation)
}

pub fn ready() -> bool {
    M.with(|c| c.borrow().ready)
}

/// What the last frame did with layers.
pub fn last_stats() -> FrameStats {
    M.with(|c| c.borrow().stats)
}

/// The CAMetalLayer the next frame_begin() draws into (the main window's, or a Window
/// element's or popup's own), set before each. None: headless.
///
/// # Safety
/// The layer is a live CAMetalLayer and stays so until another call of this or
/// `shutdown()`.
pub unsafe fn set_native_window(layer: Option<Layer>) {
    M.with(|c| c.borrow_mut().win = layer);
}

/// What a device removal does to the app: the next frame reports the device gone.
pub fn simulate_loss() {
    M.with(|c| c.borrow_mut().loss_requested = true);
}

/// A ShaderEffect's MSL (a fragment stage's entry point is `dil_effect`, a vertex stage's
/// `dil_EffectVert`), under the GLSL text it stands for: registered once.
pub fn register_shader(glsl: &str, msl: &'static str) {
    REGISTRY.with(|r| {
        let r = &mut *r.borrow_mut();
        if !r.iter().any(|e| e.0 == glsl) {
            r.push((glsl.to_string(), msl));
        }
    });
}

fn init_ctx(c: &mut Ctx) -> bool {
    if c.ready {
        return true;
    }
    let want = std::env::var("DIL_METAL_DEVICE").ok();
    // SAFETY: set_native_window()'s caller promised the layer is a live CAMetalLayer for as
    // long as the backend has it (UNSAFE_LEDGER.md #4).
    let Some(mut g) = (unsafe { Gpu::new(want.as_deref(), c.win) }) else {
        rdil_core::log::info("rdil", "metal: no device");
        return false;
    };
    c.customs = REGISTRY.with(|r| r.borrow().iter().map(|e| CustomShader { glsl: e.0.clone(), msl: e.1, pipe: Pipe::default() }).collect());
    // The shared vertex shader and the main program now, so that a GPU whose compiler
    // refuses them fails here and the host falls back to GL; the effects' programs are
    // made when first asked for.
    c.vert = function(&mut g, ms::MSL_MAIN_VERT, "dil_MainVert");
    let (name, kind) = (g.device_name(), g.device_kind());
    c.gpu = Some(g);
    if c.vert.is_none() || effect_pipe(c, EffectKind::None).is_none() {
        teardown(c);
        return false;
    }
    // something to sample when a command has no texture
    let white = c.gpu.as_mut().and_then(|g| {
        let t = make_texture(g, 1, 1, Format::Rgba8, false, false)?;
        upload(g, &t, 0, 0, 1, 1, Format::Rgba8, Some(&[0xFF; 4])).then_some(t)
    });
    let Some(mut white) = white else {
        teardown(c);
        return false;
    };
    white.used = true;
    c.white = white;
    if let Some(g) = c.gpu.as_mut() {
        g.flush_uploads();
    }
    rdil_core::log::info("rdil", &format!("Metal: {name} ({kind}{})", if c.win.is_some() { "" } else { ", headless" }));
    c.ready = true;
    true
}

/// Makes the device and what every frame needs. Safe to call again; false on a machine
/// with no Metal device (the host stays on GL).
pub fn init() -> bool {
    M.with(|c| init_ctx(&mut c.borrow_mut()))
}

pub fn shutdown() {
    M.with(|c| teardown(&mut c.borrow_mut()));
}

fn lost_ctx(c: &mut Ctx) {
    c.generation += 1;
    teardown(c);
}

/// The device is gone: everything is let go of, a new generation so whoever kept pixels
/// uploads them again, and not ready: the host's next frame_begin() builds it all again.
pub fn lost() {
    M.with(|c| lost_ctx(&mut c.borrow_mut()));
}

pub fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || w <= 0 || h <= 0 || w > MAX_TEXTURE || h > MAX_TEXTURE {
            return 0;
        }
        let Some(g) = c.gpu.as_mut() else { return 0 };
        let Some(mut t) = make_texture(g, w, h, fmt, false, false) else { return 0 };
        if !upload(g, &t, 0, 0, w, h, fmt, pixels) {
            if let Some(tex) = t.tex {
                g.free_texture(tex);
            }
            return 0;
        }
        t.used = true;
        if let Some(id) = c.free_ids.pop() {
            c.texs[id as usize - 1] = t;
            id
        } else {
            c.texs.push(t);
            c.texs.len() as TextureId
        }
    })
}

/// An RGBA texture something else draws into: a video's frames (D92 stage 4). 0 when it
/// cannot be made.
pub fn create_target_texture(w: i32, h: i32) -> TextureId {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || w <= 0 || h <= 0 || w > MAX_TEXTURE || h > MAX_TEXTURE {
            return 0;
        }
        let Some(g) = c.gpu.as_mut() else { return 0 };
        let Some(mut t) = make_texture(g, w, h, Format::Rgba8, true, false) else { return 0 };
        t.used = true;
        if let Some(id) = c.free_ids.pop() {
            c.texs[id as usize - 1] = t;
            id
        } else {
            c.texs.push(t);
            c.texs.len() as TextureId
        }
    })
}

/// A VideoToolbox picture (a CVPixelBuffer) drawn into `tex`, one of
/// create_target_texture()'s, before the frame; `params` the video shader's constants
/// (rdil-sys's metal_video.rs). False when it cannot be: the caller decodes on the CPU.
///
/// # Safety
/// `pixel_buffer` is a live CVPixelBufferRef.
pub unsafe fn draw_pixel_buffer(tex: TextureId, pixel_buffer: *mut core::ffi::c_void, params: &[u8; rdil_sys::metal::VIDEO_PARAMS_BYTES]) -> bool {
    note_texture(tex); // a layer that drew it is stale
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return false };
        let (true, Some(g), Some(target)) = (c.ready, c.gpu.as_mut(), t.tex) else { return false };
        // SAFETY: the caller's promise, handed on.
        let ok = unsafe { g.draw_pixel_buffer(target, pixel_buffer, params) };
        report(g, "a video picture");
        ok
    })
}

pub fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]) {
    note_texture(tex); // a layer that drew it is stale
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return };
        if !c.ready || w <= 0 || h <= 0 {
            return;
        }
        if let Some(g) = c.gpu.as_mut() {
            upload(g, &t, x, y, w, h, fmt, Some(pixels));
        }
    });
}

/// Gives `tex` a full chain of mipmaps from what it holds now. RGBA8 pictures only: an R8
/// texture cannot be blitted into an RGBA8 copy.
pub fn make_mipmapped(tex: TextureId) -> bool {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return false };
        let (true, Some(g), Some(old)) = (c.ready, c.gpu.as_mut(), t.tex) else { return false };
        if t.r8_as_rgba || !g.texture_is_rgba(old) {
            return false;
        }
        if g.texture_size(old).is_some_and(|s| s.2 > 1) {
            return true;
        }
        // A texture of one level cannot grow more: a new one with the whole chain, level 0
        // copied across in the pending upload blits (after the pixels that are still on
        // their way), the rest made from it.
        let Some(n) = make_texture(g, t.w, t.h, Format::Rgba8, false, true) else { return false };
        let Some(new) = n.tex else { return false };
        if !g.upload_mip_copy(old, new) {
            g.free_texture(new);
            return false;
        }
        g.free_texture(old);
        c.texs[tex as usize - 1].tex = Some(new);
        true
    })
}

pub fn destroy_texture(tex: TextureId) {
    note_texture(tex); // a layer that drew it is stale
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return };
        let (true, Some(g)) = (c.ready, c.gpu.as_mut()) else { return };
        // the command buffers that sample it keep it until they are done
        if let Some(obj) = t.tex {
            g.free_texture(obj);
        }
        c.texs[tex as usize - 1] = Tex::default();
        c.free_ids.push(tex);
    });
}

// ---- drawing ----

/// y0 (row 0, the top) -> +1, y1 -> -1: GL's unflipped projection, which is Metal's for
/// every target.
fn ortho(x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 16] {
    let (l, r, t, b) = (x0, x1, y0, y1);
    [2.0 / (r - l), 0.0, 0.0, 0.0, 0.0, 2.0 / (t - b), 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, (r + l) / (l - r), (t + b) / (b - t), 0.0, 1.0]
}

type FragBlock = [u8; FRAG_BYTES];

/// The built-in fragment block (std140; the offsets come from the module rdilc wrote).
fn frag_block(fx: Option<&EffectParams>, w: i32, h: i32, step_x: f32, step_y: f32, premul: bool, vp: Option<&VariantParams>) -> FragBlock {
    let mut b = [0u8; FRAG_BYTES];
    let mut f1 = |off: u32, v: f32| b[off as usize..off as usize + 4].copy_from_slice(&v.to_ne_bytes());
    // a variant's 64 bytes: uP0..uP3 sit one after another in the block
    if let Some(vp) = vp {
        for (i, v) in vp.p.iter().enumerate() {
            f1(ms::FRAG_UNIFORM_U_P0 + 4 * i as u32, *v);
        }
    }
    f1(ms::FRAG_UNIFORM_U_STEP, step_x);
    f1(ms::FRAG_UNIFORM_U_STEP + 4, step_y);
    f1(ms::FRAG_UNIFORM_U_PREMUL_SRC, if premul { 1.0 } else { 0.0 });
    if let Some(fx) = fx {
        f1(ms::FRAG_UNIFORM_U_RADIUS, fx.radius);
        f1(ms::FRAG_UNIFORM_U_AMOUNT, fx.amount);
        for (i, shift) in [0u32, 8, 16, 24].into_iter().enumerate() {
            f1(ms::FRAG_UNIFORM_U_COLOR + 4 * i as u32, ((fx.color >> shift) & 0xFF) as f32 / 255.0);
        }
        f1(ms::FRAG_UNIFORM_U_OFFSET, if w > 0 { fx.offset_x / w as f32 } else { 0.0 });
        f1(ms::FRAG_UNIFORM_U_OFFSET + 4, if h > 0 { fx.offset_y / h as f32 } else { 0.0 });
    }
    b
}

/// A ShaderEffect's block: { float4 u[4]; float dil_Opacity; } (80 bytes).
fn custom_block(ce: Option<&CustomEffect>) -> FragBlock {
    let mut b = [0u8; FRAG_BYTES];
    if let Some(ce) = ce {
        b[..64].copy_from_slice(bytes_of(&ce.u[..]));
    }
    b[64..68].copy_from_slice(&1.0f32.to_ne_bytes());
    b
}

#[derive(Default)]
struct Recorder {
    /// a pass is open
    enc: bool,
    cur_pipe: Option<PipeId>,
}

/// A render pass into `tex`, cleared, with the viewport and the scissor over all of it;
/// and `stencil`, when there is one, cleared to 0 and not kept.
fn begin_pass(c: &mut Ctx, r: &mut Recorder, tex: Option<TexId>, clear: [f32; 4], stencil: Option<TexId>) {
    r.enc = match (c.gpu.as_mut(), tex) {
        (Some(g), Some(tex)) => g.begin_pass(tex, Some(clear), stencil),
        _ => false,
    };
    r.cur_pipe = None;
}

/// begin_pass(), loading what `tex` holds rather than clearing it.
fn reopen_pass(c: &mut Ctx, r: &mut Recorder, tex: Option<TexId>) {
    r.enc = match (c.gpu.as_mut(), tex) {
        (Some(g), Some(tex)) => g.begin_pass(tex, None, None),
        _ => false,
    };
    r.cur_pipe = None;
}

fn end_pass(c: &mut Ctx, r: &mut Recorder) {
    if let Some(g) = c.gpu.as_mut() {
        g.end_pass();
    }
    r.enc = false;
    r.cur_pipe = None;
}

fn use_pipe(c: &mut Ctx, r: &mut Recorder, p: Option<PipeId>) {
    if let (Some(p), Some(g)) = (p, c.gpu.as_mut())
        && r.cur_pipe != Some(p)
    {
        g.set_pipeline(p);
        r.cur_pipe = Some(p);
    }
}

fn smp_of(s: Sampler) -> Smp {
    match s {
        Sampler::Linear => Smp::Linear,
        Sampler::Nearest => Smp::Nearest,
        _ => Smp::Mipmap,
    }
}

fn quad(w: f32, h: f32, uv: bool, col: u32) -> [DrawVert; 6] {
    let v = |x: f32, y: f32, u: f32, vv: f32| DrawVert { pos: Vec2 { x, y }, uv: if uv { Vec2 { x: u, y: vv } } else { Vec2 { x: 0.0, y: 0.0 } }, col };
    [v(0.0, 0.0, 0.0, 0.0), v(w, 0.0, 1.0, 0.0), v(w, h, 1.0, 1.0), v(w, h, 1.0, 1.0), v(0.0, h, 0.0, 1.0), v(0.0, 0.0, 0.0, 0.0)]
}

/// An effect pass's quad: the whole of a target, in its own coordinates, sampling the
/// whole of another.
fn draw_fx_quad(g: &mut Gpu, w: i32, h: i32) {
    let q = quad(w as f32, h as f32, true, 0xFFFF_FFFF); // not tinted
    g.set_vertex_bytes(bytes_of(&q[..]), 0);
    g.draw(6);
}

/// The damage of a partial screen, cleared by an opaque quad of the clear colour. Inside a
/// pass on `screen` whose projection is the screen's.
fn clear_damage(c: &mut Ctx, rec: &mut Recorder, screen: &Screen) {
    if !rec.enc || !screen.partial || screen.damage.2 == 0 || screen.damage.3 == 0 {
        return;
    }
    let Some(main) = effect_pipe(c, EffectKind::None) else { return };
    let off = pipe_of(c, main).blend_off;
    let (x, y, w, h) = screen.damage;
    if let Some(g) = c.gpu.as_mut() {
        g.set_scissor(x, y, w, h);
    }
    use_pipe(c, rec, off);
    let ch = |v: f32| -> u32 { if v <= 0.0 { 0 } else if v >= 1.0 { 255 } else { f2i(v * 255.0 + 0.5) as u32 } };
    let col = ch(screen.clear[0]) | ch(screen.clear[1]) << 8 | ch(screen.clear[2]) << 16 | ch(screen.clear[3]) << 24;
    let q = quad(screen.w as f32, screen.h as f32, false, col);
    let white = c.white.tex;
    if let (Some(g), Some(white)) = (c.gpu.as_mut(), white) {
        g.set_fragment_bytes(&frag_block(None, 0, 0, 0.0, 0.0, false, None));
        g.set_fragment_texture(white, 0);
        g.set_vertex_bytes(bytes_of(&q[..]), 0);
        g.draw(6);
    }
}

/// Everything render() and render_to_rgba() share: records the draw list into the current
/// command buffer, the depth-0 pass going into `screen`. True when the screen got its pass.
fn draw_list(c: &mut Ctx, dl: &DrawList, screen: &Screen) -> bool {
    let mut rec = Recorder::default();
    let mut screen_done = false;
    let (fb_w, fb_h) = (screen.w, screen.h);
    c.stats = FrameStats::default();

    // the frame's vertices and indices, once, into this command buffer's slot
    let (vtx, idx) = (dl.vertices(), dl.indices());
    let Some(g) = c.gpu.as_mut() else { return false };
    let slot = &mut c.slots[g.slot() % SLOTS];
    if vtx.is_empty() || idx.is_empty() {
        return false;
    }
    let Some(voff) = slot_write(g, &mut slot.vbuf, &mut slot.vcur, bytes_of(vtx)) else { return false };
    let Some(ioff) = slot_write(g, &mut slot.ibuf, &mut slot.icur, bytes_of(idx)) else { return false };
    let (Some(vbuf), Some(ibuf)) = (slot.vbuf, slot.ibuf) else { return false };

    let passes = dl.passes();
    let cmds = dl.commands();
    let n = passes.len();
    for t in &mut c.targets {
        t.busy = false;
    }
    let mut made = vec![-1i32; n];
    let mut levels = Vec::new();
    pass_levels(passes, &mut levels);

    // -- which layers are the same as last frame (see gl.rs) --
    let mut of_pass: Vec<Vec<i32>> = vec![Vec::new(); n];
    let mut back_by = vec![-1i32; n];
    for (ci, cm) in cmds.iter().enumerate() {
        if cm.pass >= 0 && (cm.pass as usize) < n {
            of_pass[cm.pass as usize].push(ci as i32);
        }
        if cm.tex_pass > 0 && (cm.tex_pass as usize) < n {
            back_by[cm.tex_pass as usize] = ci as i32;
        }
    }
    let mut key = vec![0u64; n];
    let mut hit = vec![false; n];
    layer_keys(dl, &of_pass, &back_by, &mut key);
    match_layers(dl, &key, &mut c.cache, &mut c.targets, &mut hit, &mut made);

    let transparent = [0.0f32; 4];
    let draw_indexed = |c: &mut Ctx, cmd: &DrawCmd| {
        if let Some(g) = c.gpu.as_mut() {
            g.draw_indexed(cmd.elem_count as usize, ibuf, ioff + cmd.idx_offset as usize * 4);
        }
    };

    for &level in &levels {
        for pi in 0..n {
            let p = passes[pi];
            if p.depth != level {
                continue;
            }
            if hit[pi] {
                c.stats.layers_cached += 1;
                continue;
            }
            if pi > 0 {
                c.stats.layers_drawn += 1;
            }

            let proj;
            let (mut tw, mut th) = (fb_w, fb_h); // the target's size: the scissor may not leave it
            let (mut vw, mut vh) = (fb_w, fb_h);
            let mut stencil_ok = false; // this pass's target has a stencil
            let cur; // what the pass draws into
            if pi == 0 {
                if screen.partial {
                    reopen_pass(c, &mut rec, Some(screen.tex)); // the rest holds last frame
                } else {
                    begin_pass(c, &mut rec, Some(screen.tex), screen.clear, None);
                }
                screen_done = true;
                proj = ortho(0.0, 0.0, fb_w as f32, fb_h as f32);
                cur = Some(screen.tex);
            } else {
                // layer.textureSize: a texture of its own size, the box drawn scaled to fill it
                vw = if p.tex_w > 0 { p.tex_w } else { f2i(p.box_.x1 - p.box_.x0 + 0.5) };
                vh = if p.tex_h > 0 { p.tex_h } else { f2i(p.box_.y1 - p.box_.y0 + 0.5) };
                let ti = take_target(c, vw, vh, false);
                made[pi] = ti;
                if ti < 0 {
                    continue;
                }
                (tw, th) = (c.targets[ti as usize].t.w, c.targets[ti as usize].t.h);
                // stencil-then-cover fills count in a stencil of the layer's own, from 0,
                // through the pipelines made for one
                stencil_ok = p.stencil && attach_stencil(c, ti as usize);
                let t = c.targets[ti as usize];
                begin_pass(c, &mut rec, t.t.tex, transparent, if stencil_ok { t.stencil } else { None });
                proj = ortho(p.box_.x0, p.box_.y0, p.box_.x1, p.box_.y1);
                cur = t.t.tex;
            }
            if !rec.enc {
                continue;
            }

            let Some(main) = effect_pipe(c, EffectKind::None) else {
                end_pass(c, &mut rec);
                continue;
            };
            let (main_on, main_frag) = (pipe_of(c, main).blend_on, pipe_of(c, main).frag);
            let (f0, f1) = (frag_block(None, 0, 0, 0.0, 0.0, false, None), frag_block(None, 0, 0, 0.0, 0.0, true, None));
            if let Some(g) = c.gpu.as_mut() {
                g.set_vertex_bytes(&bytes_of(&proj[..])[..VERT_BYTES], 1);
            }
            if pi == 0 {
                clear_damage(c, &mut rec, screen);
            }
            let first = if stencil_ok { stencil_pipe(c, false, main_frag) } else { main_on };
            use_pipe(c, &mut rec, first);
            if let Some(g) = c.gpu.as_mut() {
                g.set_vertex_buffer(vbuf, voff);
            }
            let mut bound_premul: Option<bool> = None;
            let mut bound_sampler = Sampler::Linear; // begin_pass() set the Linear one
            let (ox, oy) = if pi == 0 { (0.0, 0.0) } else { (p.box_.x0, p.box_.y0) };
            // box pixels to target pixels: 1 unless the layer has a texture size of its own
            let kx = if pi == 0 { 1.0 } else { vw as f32 / (p.box_.x1 - p.box_.x0) };
            let ky = if pi == 0 { 1.0 } else { vh as f32 / (p.box_.y1 - p.box_.y0) };

            // this pass's commands only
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
                // whole pixels, rounded outward; rows count from the top for both
                let (fx0, fx1) = (((cmd.clip.x0 - ox) * kx).floor(), ((cmd.clip.x1 - ox) * kx).ceil());
                let (fy0, fy1) = (((cmd.clip.y0 - oy) * ky).floor(), ((cmd.clip.y1 - oy) * ky).ceil());
                let (mut x, mut y, mut w, mut h) = (f2i(fx0), f2i(fy0), f2i(fx1 - fx0), f2i(fy1 - fy0));
                if w <= 0 || h <= 0 {
                    continue;
                }
                // the scissor may not leave the target
                if x < 0 {
                    w = w.wrapping_add(x);
                    x = 0;
                }
                if y < 0 {
                    h = h.wrapping_add(y);
                    y = 0;
                }
                if x.wrapping_add(w) > tw {
                    w = tw.wrapping_sub(x);
                }
                if y.wrapping_add(h) > th {
                    h = th.wrapping_sub(y);
                }
                // the screen's commands only inside the damage
                if pi == 0 && screen.partial {
                    let (dx0, dy0) = (screen.damage.0, screen.damage.1);
                    let (dx1, dy1) = (dx0 + screen.damage.2, dy0 + screen.damage.3);
                    let (nx0, ny0) = (x.max(dx0), y.max(dy0));
                    let (nx1, ny1) = ((x + w).min(dx1), (y + h).min(dy1));
                    (x, y, w, h) = (nx0, ny0, nx1 - nx0, ny1 - ny0);
                }
                if w <= 0 || h <= 0 {
                    continue;
                }
                if let Some(g) = c.gpu.as_mut() {
                    g.set_scissor(x, y, w, h);
                }

                let (tx, premul);
                if cmd.tex_pass >= 0 {
                    let ti = made.get(cmd.tex_pass as usize).copied().unwrap_or(-1);
                    if ti < 0 {
                        continue;
                    }
                    tx = c.targets[ti as usize].t.tex;
                    premul = true;
                } else {
                    tx = tex_of(c, cmd.tex).map_or(c.white.tex, |t| t.tex);
                    premul = false;
                }
                let Some(tx) = tx else { continue };
                // how the texture is sampled
                if cmd.sampler != bound_sampler {
                    if let Some(g) = c.gpu.as_mut() {
                        g.set_sampler(smp_of(cmd.sampler));
                    }
                    bound_sampler = cmd.sampler;
                }

                // A layer drawn back with a blend mode that reads the backdrop: the
                // encoder is ended, the target under the quad blitted into the backdrop, a
                // new one opened loading what is there, and the BlendShader writes the
                // finished pixels, blending off.
                let bpipe = if cmd.tex_pass >= 0 && blend_needs_shader(cmd.blend) { variant_pipe(c, Variant::BlendShader) } else { None };
                if let Some(bp) = bpipe.and_then(|b| pipe_of(c, b).blend_off) {
                    let q = idx[cmd.idx_offset as usize] as usize;
                    let corner = |i: usize| {
                        let v = vtx[i].pos;
                        Vec2 { x: (v.x - ox) * kx, y: (v.y - oy) * ky }
                    };
                    if let (Some(cur), Some(br)) = (cur, backdrop_region(corner(q), corner(q + 1), corner(q + 3), x, y, x + w, y + h, tw, th)) {
                        // the copy, grown to hold the region
                        if c.backdrop.is_none_or(|b| b.1 < br.w || b.2 < br.h)
                            && let Some(g) = c.gpu.as_mut()
                        {
                            if let Some((old, _, _)) = c.backdrop.take() {
                                g.free_texture(old);
                            }
                            let (bw, bh) = ((br.w.max(1) + 63) & !63, (br.h.max(1) + 63) & !63);
                            c.backdrop = g.create_texture(bw, bh, TexUse::Backdrop).map(|t| (t, bw, bh));
                        }
                        if let Some((btex, bw, bh)) = c.backdrop {
                            end_pass(c, &mut rec);
                            if let Some(g) = c.gpu.as_mut() {
                                g.blit_copy(cur, br.x, br.y, br.w, br.h, btex);
                            }
                            reopen_pass(c, &mut rec, Some(cur));
                            if !rec.enc {
                                break;
                            }
                            let bvp = backdrop_params(cmd.blend, corner(q), corner(q + 1), corner(q + 3), &br, bw, bh, false);
                            use_pipe(c, &mut rec, Some(bp));
                            if let Some(g) = c.gpu.as_mut() {
                                g.set_vertex_buffer(vbuf, voff);
                                g.set_vertex_bytes(&bytes_of(&proj[..])[..VERT_BYTES], 1);
                                g.set_scissor(x, y, w, h);
                                g.set_fragment_bytes(&frag_block(None, 0, 0, 0.0, 0.0, true, Some(&bvp)));
                                g.set_fragment_texture(tx, 0);
                                g.set_fragment_texture(btex, 3);
                            }
                            draw_indexed(c, cmd);
                            use_pipe(c, &mut rec, main_on);
                            // the new encoder has none of the old one's state
                            bound_premul = None;
                            bound_sampler = Sampler::Linear;
                            continue;
                        }
                    }
                }

                // a shader variant: its own pipeline and block for this one command
                let vpipe = if cmd.variant != Variant::None { variant_pipe(c, cmd.variant) } else { None };
                if let Some(vpipe) = vpipe {
                    let vparams = if cmd.vparams >= 0 { dl.variant_params().get(cmd.vparams as usize) } else { None };
                    let fv = frag_block(None, 0, 0, 0.0, 0.0, premul, vparams);
                    let pid = pipe_for(c, vpipe, cmd.blend);
                    use_pipe(c, &mut rec, pid);
                    // its second texture: the layer tagged tex1 at texture 3; white where none
                    let t1 = if cmd.tex1.is_some() {
                        let sp1 = dl.pass_of(cmd.tex1);
                        let ti = if sp1 > 0 { made.get(sp1 as usize).copied().unwrap_or(-1) } else { -1 };
                        if ti >= 0 { c.targets[ti as usize].t.tex } else { c.white.tex }
                    } else {
                        None
                    };
                    if let Some(g) = c.gpu.as_mut() {
                        g.set_fragment_bytes(&fv);
                        g.set_fragment_texture(tx, 0);
                        if let Some(t1) = t1 {
                            g.set_fragment_texture(t1, 3);
                        }
                    }
                    bound_premul = None;
                    draw_indexed(c, cmd);
                    use_pipe(c, &mut rec, main_on);
                    continue;
                }
                if bound_premul != Some(premul) {
                    if let Some(g) = c.gpu.as_mut() {
                        g.set_fragment_bytes(if premul { &f1 } else { &f0 });
                    }
                    bound_premul = Some(premul);
                }
                if let Some(g) = c.gpu.as_mut() {
                    g.set_fragment_texture(tx, 0);
                }
                // in a pass with a stencil, the main program through the pipelines made
                // for one, and the command's stencil state
                if stencil_ok {
                    let counting = cmd.stencil == StencilMode::FillNonZero || cmd.stencil == StencilMode::FillEvenOdd;
                    let (Some(spipe), Some(ss)) = (stencil_pipe(c, counting, main_frag), stencil_state(c, cmd.stencil)) else { continue };
                    use_pipe(c, &mut rec, Some(spipe));
                    if let Some(g) = c.gpu.as_mut() {
                        g.set_stencil_state(ss);
                    }
                    draw_indexed(c, cmd);
                    continue;
                }
                // layer.blendMode: a pipeline with that blend state for this one command
                let blended = cmd.blend != BlendMode::Normal && !blend_needs_shader(cmd.blend);
                if blended {
                    let pid = pipe_for(c, main, cmd.blend);
                    use_pipe(c, &mut rec, pid);
                }
                draw_indexed(c, cmd);
                if blended {
                    use_pipe(c, &mut rec, main_on);
                }
            }
            end_pass(c, &mut rec);
        }

        // the effects on the layers just finished, before the level above draws them back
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
            if tp >= n || passes[tp].depth != level || hit[tp] {
                continue;
            }
            let si = made[tp];
            if si < 0 {
                continue;
            }

            let fx = cmd.effect;
            let pr = if fx.kind == EffectKind::Custom { custom_pipe(c, dl.shader(fx.program)) } else { effect_pipe(c, fx.kind) };
            let Some(pr) = pr else { continue };
            let (pr_off, pr_frag) = (pipe_of(c, pr).blend_off, pipe_of(c, pr).frag);
            let (tw, th) = (c.targets[si as usize].t.w, c.targets[si as usize].t.h);

            // One pass of an effect into `ti`: clear, then draw the quad with `pipe`
            // reading `src`; `extra`: a ShaderEffect's own textures and, with `vs`, its
            // vertex stage over its mesh. Leaves the pass open (the shadow draws the layer
            // over it); the caller ends it. False when no encoder was made.
            let into = |c: &mut Ctx, rec: &mut Recorder, made: &[i32], ti: i32, pipe: Option<PipeId>, src: Option<TexId>, fb: &FragBlock, extra: Option<&CustomEffect>, vs: bool| -> bool {
                let t = c.targets[ti as usize].t;
                let (w, h) = (t.w, t.h);
                let mut m = ortho(0.0, 0.0, w as f32, h as f32);
                begin_pass(c, rec, t.tex, transparent, None);
                if !rec.enc {
                    return false;
                }
                use_pipe(c, rec, pipe);
                let mut extras = [c.white.tex; 3];
                if let Some(ce) = extra {
                    for k in 0..3 {
                        if let Some(tt) = tex_of(c, ce.tex[k]) {
                            extras[k] = tt.tex;
                        } else if ce.key[k].is_some() {
                            let sp1 = dl.pass_of(ce.key[k]);
                            let tj = if sp1 > 0 { made.get(sp1 as usize).copied().unwrap_or(-1) } else { -1 };
                            if tj >= 0 {
                                extras[k] = c.targets[tj as usize].t.tex;
                            }
                        }
                    }
                }
                let Some(g) = c.gpu.as_mut() else { return false };
                g.set_vertex_bytes(&bytes_of(&m[..])[..VERT_BYTES], 1);
                g.set_fragment_bytes(fb);
                if let Some(src) = src {
                    g.set_fragment_texture(src, 0);
                }
                if extra.is_some() {
                    for (k, t) in extras.into_iter().enumerate() {
                        if let Some(t) = t {
                            g.set_fragment_texture(t, 3 + k);
                        }
                    }
                }
                if let (true, Some(ce)) = (vs, extra) {
                    // the vertex block, { float4x4 dil_Matrix; float4 dil_u0..3; float
                    // dil_Opacity; } (144 bytes) at buffer 1, and the mesh at buffer 0
                    let mut vb = [0u8; 144];
                    scale_columns_dp(&mut m, ce.dp);
                    vb[..64].copy_from_slice(bytes_of(&m[..]));
                    vb[64..128].copy_from_slice(bytes_of(&ce.u[..]));
                    vb[128..132].copy_from_slice(&1.0f32.to_ne_bytes());
                    g.set_vertex_bytes(&vb, 1);
                    let mut mesh = Vec::new();
                    effect_mesh(ce, w, h, &mut mesh);
                    let dv: Vec<DrawVert> = mesh.as_chunks::<4>().0.iter().map(|q| DrawVert { pos: Vec2 { x: q[0], y: q[1] }, uv: Vec2 { x: q[2], y: q[3] }, col: 0xFFFF_FFFF }).collect();
                    if let Some(mb) = g.create_buffer(size_of_val(&dv[..]), false) {
                        g.write_buffer(mb, 0, bytes_of(&dv[..]));
                        g.set_vertex_buffer(mb, 0);
                        g.draw(dv.len());
                        g.free_buffer(mb);
                    }
                    return true;
                }
                draw_fx_quad(g, w, h);
                true
            };
            let tex_at = |c: &Ctx, ti: i32| c.targets[ti as usize].t.tex;

            let result;
            if fx.kind == EffectKind::Blur || fx.kind == EffectKind::Shadow {
                let Some(blur) = effect_pipe(c, EffectKind::Blur) else { continue };
                let blur_off = pipe_of(c, blur).blend_off;
                // wider still: on a copy halved and halved again until the blur fits its taps
                let mut want = if fx.radius >= 8.0 { 2 } else { 1 };
                while want < 16 && fx.radius * BLUR_REACH / want as f32 > 24.0 {
                    want *= 2;
                }
                let (mut src, mut sw, mut sh, mut got) = (si, tw, th, 1);
                let mut drew = true;
                while got * 2 < want {
                    let (dw, dh) = ((sw + 1) / 2, (sh + 1) / 2);
                    let d = take_target(c, dw, dh, false);
                    if d < 0 {
                        break;
                    }
                    let copy = EffectParams { kind: EffectKind::Blur, ..EffectParams::default() };
                    let from = tex_at(c, src);
                    drew = into(c, &mut rec, &made, d, blur_off, from, &frag_block(Some(&copy), dw, dh, 0.0, 0.0, false, None), None, false) && drew;
                    end_pass(c, &mut rec);
                    (src, sw, sh) = (d, dw, dh);
                    got *= 2;
                }
                let half = want > 1;
                let bw = if half { (sw + 1) / 2 } else { sw };
                let bh = if half { (sh + 1) / 2 } else { sh };
                let k = (if half { got * 2 } else { 1 }) as f32;
                let across = take_target(c, bw, bh, false);
                let down = if across >= 0 { take_target(c, bw, bh, false) } else { -1 };
                if down < 0 {
                    continue;
                }
                let b1 = EffectParams { kind: EffectKind::Blur, radius: fx.radius / k, ..fx };
                let from = tex_at(c, src);
                drew = into(c, &mut rec, &made, across, blur_off, from, &frag_block(Some(&b1), bw, bh, (if half { 2.0 } else { 1.0 }) / sw as f32, 0.0, false, None), None, false) && drew;
                end_pass(c, &mut rec);
                let from = tex_at(c, across);
                drew = into(c, &mut rec, &made, down, blur_off, from, &frag_block(Some(&b1), bw, bh, 0.0, 1.0 / bh as f32, false, None), None, false) && drew;
                end_pass(c, &mut rec);

                if fx.kind == EffectKind::Blur {
                    result = if drew { down } else { si };
                } else {
                    let out = take_target(c, tw, th, false);
                    if out < 0 {
                        continue;
                    }
                    // the shadow from the blurred alpha, then the layer itself over it
                    // (premultiplied onto premultiplied)
                    let from = tex_at(c, down);
                    drew = into(c, &mut rec, &made, out, pr_off, from, &frag_block(Some(&fx), tw, th, 0.0, 0.0, false, None), None, false) && drew;
                    if drew && let Some(main) = effect_pipe(c, EffectKind::None) {
                        let on = pipe_of(c, main).blend_on;
                        use_pipe(c, &mut rec, on);
                        let layer = tex_at(c, si);
                        if let (Some(g), Some(layer)) = (c.gpu.as_mut(), layer) {
                            g.set_vertex_bytes(&bytes_of(&ortho(0.0, 0.0, tw as f32, th as f32)[..])[..VERT_BYTES], 1);
                            g.set_fragment_bytes(&frag_block(None, 0, 0, 0.0, 0.0, true, None));
                            g.set_fragment_texture(layer, 0);
                            draw_fx_quad(g, tw, th);
                        }
                    }
                    end_pass(c, &mut rec);
                    result = if drew { out } else { si };
                }
            } else {
                let out = take_target(c, tw, th, false);
                if out < 0 {
                    continue;
                }
                let ce = if fx.kind == EffectKind::Custom && fx.custom >= 0 { dl.customs().get(fx.custom as usize) } else { None };
                let fb = if fx.kind == EffectKind::Custom { custom_block(ce) } else { frag_block(Some(&fx), tw, th, 0.0, 0.0, false, None) };
                // a vertex stage over a mesh: its pipeline, from its MSL (entry
                // dil_EffectVert) with the fragment's function
                let mut vs_state = None;
                if let (Some(ce), Some(frag)) = (ce, pr_frag)
                    && ce.vertex >= 0
                    && let (Some(vtext), Some(ftext)) = (dl.shader(ce.vertex), dl.shader(fx.program))
                {
                    let vkey = format!("{vtext}\u{1}{ftext}");
                    match c.vs_pipes.iter().find(|p| p.0 == vkey) {
                        Some(p) => vs_state = p.1,
                        None => {
                            let msl = c.customs.iter().find(|s| s.glsl == vtext && !s.msl.is_empty()).map(|s| s.msl);
                            let vf = msl.and_then(|m| c.gpu.as_mut().and_then(|g| function(g, m, "dil_EffectVert")));
                            vs_state = vf.and_then(|vf| make_pipeline(c, frag, false, BlendMode::Normal, Some(vf), None));
                            c.vs_pipes.push((vkey, vs_state));
                        }
                    }
                }
                let from = tex_at(c, si);
                let drew = into(c, &mut rec, &made, out, vs_state.or(pr_off), from, &fb, ce, vs_state.is_some());
                end_pass(c, &mut rec);
                result = if drew { out } else { si };
            }
            made[tp] = result;
            c.stats.effect_passes += 1;
        }

        // layer.mipmap: the finished texture copied into one with a mip chain, which is
        // then made, before the level above draws it back. A blit of its own, between the
        // render passes.
        for pi in 1..n {
            if passes[pi].depth != level || !passes[pi].mipmap || hit[pi] || made[pi] < 0 {
                continue;
            }
            let src = c.targets[made[pi] as usize].t;
            let dst = take_target(c, src.w, src.h, true);
            if dst < 0 {
                continue;
            }
            end_pass(c, &mut rec);
            let to = c.targets[dst as usize].t.tex;
            if let (Some(g), Some(from), Some(to)) = (c.gpu.as_mut(), src.tex, to)
                && !g.blit_mip_copy(from, to)
            {
                continue;
            }
            made[pi] = dst;
        }
    }

    for pi in 1..n {
        if hit[pi] || made[pi] < 0 {
            continue;
        }
        c.cache[pi].key = key[pi];
        c.cache[pi].target = made[pi];
        c.targets[made[pi] as usize].held = true;
    }
    trim_targets(c);
    screen_done
}

/// A pass that only clears `tex`: a frame with nothing drawn is still its clear colour.
fn clear_pass(c: &mut Ctx, tex: TexId, clear: [f32; 4]) {
    let mut rec = Recorder::default();
    begin_pass(c, &mut rec, Some(tex), clear, None);
    end_pass(c, &mut rec);
}

/// The frame's drawable had no pass yet (render() was not called, or drew no screen pass):
/// clear it.
fn ensure_screen(c: &mut Ctx) {
    if let (false, Some(d)) = (c.screen_done, c.drawable) {
        clear_pass(c, d, c.clear);
        c.screen_done = true;
    }
}

/// Drops an open frame without committing it: its drawable goes back to the layer unpresented.
fn abandon_frame(c: &mut Ctx) {
    if let Some(g) = c.gpu.as_mut() {
        g.abandon_recording();
    }
    c.drawable = None;
    c.frame_open = false;
    c.submitted = false;
}

fn device_gone(c: &Ctx) -> bool {
    c.gpu.as_ref().is_some_and(|g| g.device_gone())
}

/// Tests: what a device removal does to the app. The device is in fact fine: the layer
/// lets what it runs finish first.
fn simulated_loss(c: &mut Ctx) {
    c.loss_requested = false;
    rdil_core::log::info("rdil", "metal: simulating a lost device");
    abandon_frame(c);
    lost_ctx(c);
}

/// Begins a windowed frame: the layer's next drawable taken. False when there is nothing
/// to draw into this time.
pub fn frame_begin(_w: i32, _h: i32, r: f32, g_: f32, b: f32, a: f32) -> bool {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if c.frame_open {
            abandon_frame(c); // the host never ended the last one
        }
        if !c.ready && !init_ctx(c) {
            return false;
        }
        if c.loss_requested {
            simulated_loss(c);
            return false; // the next call builds it all again
        }
        if device_gone(c) {
            rdil_core::log::error("rdil", "metal: the device went away");
            lost_ctx(c);
            return false;
        }
        let Some(layer) = c.win else { return false }; // not a windowed Metal: the host should not have asked
        let Some(g) = c.gpu.as_mut() else { return false };
        if !g.begin_recording() {
            return false;
        }
        // SAFETY: set_native_window()'s caller promised the layer is live (UNSAFE_LEDGER.md
        // #4). The retained frame is blitted into the drawable, which a framebufferOnly
        // one refuses.
        c.drawable = unsafe { g.next_drawable(layer, c.retain_on) };
        if c.drawable.is_none() {
            g.abandon_recording();
            return false;
        }
        c.clear = [r, g_, b, a];
        c.frame_open = true;
        c.submitted = false;
        c.screen_done = false;
        true
    })
}

/// Draws one frame into the drawable frame_begin() took.
pub fn render(dl: &DrawList, fb_w: i32, fb_h: i32) {
    run_before_render(); // the atlas's pending rows
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || fb_w <= 0 || fb_h <= 0 || !c.frame_open || c.submitted {
            return;
        }
        let Some(tex) = c.drawable else { return };
        let Some((w, h, fb_only)) = c.gpu.as_ref().and_then(|g| g.texture_size(tex).map(|s| (s.0, s.1, g.drawable_framebuffer_only()))) else { return };
        // through the retained texture, the damage only when it holds last frame
        if c.retain_on && !fb_only {
            if !c.retain.is_some_and(|r| r.1 == w && r.2 == h)
                && let Some(g) = c.gpu.as_mut()
            {
                if let Some((old, _, _)) = c.retain.take() {
                    g.free_texture(old);
                }
                c.retain = g.create_texture(w, h, TexUse::Target).map(|t| (t, w, h));
                c.retain_valid = false;
            }
            if let Some((rt, _, _)) = c.retain {
                let sh = draw_shared();
                let mut s = Screen { tex: rt, w, h, clear: c.clear, partial: sh.partial && c.retain_valid, damage: (0, 0, 0, 0) };
                if s.partial {
                    let (x0, y0) = (f2i(sh.damage.x0.floor()).max(0), f2i(sh.damage.y0.floor()).max(0));
                    let (x1, y1) = (f2i(sh.damage.x1.ceil()).min(w), f2i(sh.damage.y1.ceil()).min(h));
                    s.damage = (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
                }
                if dl.indices().is_empty() {
                    if !s.partial {
                        clear_pass(c, rt, c.clear);
                    } else {
                        // nothing drawn is still a frame: what was in the damage has gone
                        let mut rec = Recorder::default();
                        reopen_pass(c, &mut rec, Some(rt));
                        if rec.enc {
                            if let Some(g) = c.gpu.as_mut() {
                                g.set_vertex_bytes(&bytes_of(&ortho(0.0, 0.0, w as f32, h as f32)[..])[..VERT_BYTES], 1);
                            }
                            clear_damage(c, &mut rec, &s);
                        }
                        end_pass(c, &mut rec);
                    }
                } else {
                    draw_list(c, dl, &s);
                }
                if let Some(g) = c.gpu.as_mut() {
                    g.blit_copy(rt, 0, 0, w, h, tex);
                }
                c.retain_valid = true;
                c.screen_done = true;
                return;
            }
        }
        if dl.indices().is_empty() {
            // nothing to draw: still clear the image, which is what the frame is
            clear_pass(c, tex, c.clear);
            c.screen_done = true;
            return;
        }
        let s = Screen { tex, w, h, clear: c.clear, partial: false, damage: (0, 0, 0, 0) };
        if draw_list(c, dl, &s) {
            c.screen_done = true;
        }
    });
}

/// Whether the frame is drawn into a texture that keeps it (partial redraw needs one).
pub fn set_retained(on: bool) {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        c.retain_on = on;
        if !on {
            if let (Some(g), Some((t, _, _))) = (c.gpu.as_mut(), c.retain.take()) {
                g.free_texture(t);
            }
            c.retain_valid = false;
        }
    });
}

/// 1 when the retained texture holds the frame drawn last, else 0.
pub fn retained_age() -> i32 {
    M.with(|c| {
        let c = c.borrow();
        (c.retain_on && c.retain_valid) as i32
    })
}

/// Shows the frame. False when the device was lost (everything is rebuilt by the next
/// frame_begin()).
pub fn frame_end() -> bool {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || !c.frame_open {
            return false;
        }
        if c.loss_requested {
            simulated_loss(c);
            return false;
        }
        if !c.submitted {
            ensure_screen(c);
            if let Some(g) = c.gpu.as_mut() {
                g.present_and_commit();
            }
        } else if let Some(g) = c.gpu.as_mut() {
            g.present_now(); // frame_read_rgb() committed it and waited: it is drawn
        }
        c.drawable = None;
        c.frame_open = false;
        c.submitted = false;
        if device_gone(c) {
            lost_ctx(c);
            return false;
        }
        true
    })
}

/// The converted pixels of a read-back: BGRA bytes into RGB (top row first) or straight RGBA.
fn unpack_px(src: &[u8], out: &mut [u8], rgb: bool, unpremultiply: bool) {
    let step = if rgb { 3 } else { 4 };
    for (s, o) in src.as_chunks::<4>().0.iter().zip(out.chunks_exact_mut(step)) {
        let (mut r, mut g, mut b, a) = (s[2], s[1], s[0], s[3]);
        if unpremultiply {
            if a == 0 {
                (r, g, b) = (0, 0, 0);
            } else {
                let un = |v: u8| ((v as i32 * 255 + a as i32 / 2) / a as i32).min(255) as u8;
                (r, g, b) = (un(r), un(g), un(b));
            }
        }
        o[0] = r;
        o[1] = g;
        o[2] = b;
        if !rgb {
            o[3] = a;
        }
    }
}

/// The finished frame, read back before it is presented: the copy is recorded after the
/// draw, the frame is committed and waited for, and frame_end() then only presents. Needs
/// drawables that can be read (the retained frame's, or a layer the host made so).
pub fn frame_read_rgb(_fb_h: i32, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || !c.frame_open || c.submitted || w <= 0 || h <= 0 {
            return None;
        }
        let tex = c.drawable?;
        let (sw, sh, _) = c.gpu.as_ref()?.texture_size(tex)?;
        if x < 0 || y < 0 || x + w > sw || y + h > sh {
            return None;
        }
        if c.gpu.as_ref()?.drawable_framebuffer_only() {
            complain("frame_read_rgb", "the layer's drawables are framebufferOnly");
            return None;
        }
        ensure_screen(c);
        let g = c.gpu.as_mut()?;
        let out = g.blit_out(tex, x, y, w, h)?;
        let done = g.commit_and_wait();
        c.submitted = true;
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let read = done && g.read_buffer(out, &mut px);
        g.free_buffer(out);
        if !read {
            return None;
        }
        let mut rgb = vec![0u8; w as usize * h as usize * 3];
        unpack_px(&px, &mut rgb, true, false);
        Some(rgb)
    })
}

/// Draws `dl` into a w x h texture of its own and reads it back: `rgba` gets w * h * 4
/// bytes, rows top to bottom, straight (not premultiplied) alpha. It needs only the
/// device, no layer.
pub fn render_to_rgba(dl: &DrawList, w: i32, h: i32, rgba: &mut Vec<u8>) -> bool {
    run_before_render(); // the atlas's pending rows
    rgba.clear();
    M.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || w <= 0 || h <= 0 || w > MAX_TEXTURE || h > MAX_TEXTURE {
            return false;
        }
        if c.frame_open {
            return false; // a windowed frame is being recorded: not now
        }
        // a texture of its own, drawn as the "screen" and copied to a buffer
        let Some(g) = c.gpu.as_mut() else { return false };
        let Some(tex) = make_texture(g, w, h, Format::Rgba8, true, false).and_then(|t| t.tex) else { return false };
        if !g.begin_recording() {
            g.free_texture(tex);
            return false;
        }
        let s = Screen { tex, w, h, clear: [0.0; 4], partial: false, damage: (0, 0, 0, 0) };
        let drawn = !dl.indices().is_empty() && draw_list(c, dl, &s);
        if !drawn {
            clear_pass(c, tex, s.clear);
        }
        let mut good = false;
        if let Some(g) = c.gpu.as_mut() {
            match g.blit_out(tex, 0, 0, w, h) {
                Some(out) => {
                    let mut px = vec![0u8; w as usize * h as usize * 4];
                    good = g.commit_and_wait() && g.read_buffer(out, &mut px);
                    if good {
                        rgba.resize(px.len(), 0);
                        unpack_px(&px, rgba, false, true);
                    }
                    g.free_buffer(out);
                }
                None => g.abandon_recording(),
            }
            g.free_texture(tex);
        }
        if device_gone(c) {
            lost_ctx(c);
        }
        good
    })
}
