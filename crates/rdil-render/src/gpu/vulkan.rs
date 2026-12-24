//! The graphics backend on Vulkan (DIL's dil_vulkan.cpp). `gl.rs`'s renderer, drawn the
//! Vulkan way: the same draw list, the same layers with their per-size pool and their
//! frame-to-frame cache, the same effects (blur on a halved copy, shadow, the variants) and
//! ShaderEffects -- only the shaders are SPIR-V rdilc made (`rdil_shaders::spirv` for the
//! built-ins, a screen's own registered by generated code), because there is no GLSL
//! compiler here.
//!
//! Every Vulkan call is `rdil_sys::vulkan::Gpu`'s, the checked layer (DECISIONS.md D22):
//! this file holds ids, never handles, and no `unsafe` but the one promise a windowed host
//! makes (`set_native_window`). What DIL keeps by hand to outlive the frame in flight --
//! its `dead` lists, the frame's descriptor sets, the upload stages -- the layer keeps:
//! anything freed here is destroyed there once no frame can still use it.
//!
//! One frame is recorded at a time, two are in flight: render() records into one command
//! buffer, frame_end() submits and presents. Texture pixels are queued and recorded at the
//! head of the next frame's command buffer, so a burst of new glyphs stalls nothing; only
//! an upload asked for while the frame is already recording runs synchronously.
//!
//! Coordinates: every pass is drawn with the item's top in row 0 of its target, which in
//! Vulkan (clip y down, image row 0 on top) is the projection GL uses for a layer.
//!
//! Two ways to a frame. Windowed: frame_begin() acquires a swapchain image and clears it,
//! render() draws into it, frame_end() presents. Headless: render_to_rgba() draws into an
//! image of its own and reads it back.

use super::shared::{self, BlurPass, Pass, Scissor};
use super::{Format, FrameStats};
use crate::draw::{
    BlendFactor, BlendMode, CachedLayerSlot, ClipRect, CustomEffect, DrawCmd, DrawList, DrawVert, EffectKind, EffectParams, HeldTarget, LayerPlan, Sampler, StencilMode, TextureId, VARIANT_COUNT, Variant, VariantParams, Vec2, backdrop_params, backdrop_region,
    blend_needs_shader, draw_shared, effect_mesh, f2i, match_layers_in, note_texture, porter_duff, run_before_render, scale_columns_dp, variant_shader,
};
use rdil_core::pod::bytes_of;
use rdil_shaders::spirv as sp;
use rdil_sys::vulkan::{BufId, BufUse, Compare, DeviceKind, Factor, FbId, Gpu, ImageId, ImageUse, ModuleId, Outcome, Pass as VkPass, PipeDesc, PipeId, SetId, Smp, StencilFace, StencilOp, StencilState, Upload};
use std::cell::RefCell;

pub use rdil_sys::vulkan::NativeWindow;

/// dynamic offsets are multiples of this (>= the device's limit)
const UBO_ALIGN: u32 = 256;
/// per frame (equal blocks are written once: ubo_block())
const UBO_BLOCKS: u32 = 8192;
/// the blocks a frame remembers having written, by their hash
const UBO_SEEN: usize = 128;
/// queued texture pixels past either of these are run without waiting for a frame: a burst
/// of pictures with no frame between them (a hidden window, a loader) held all its staging
/// memory until the next one
const UPLOAD_FLUSH_BYTES: u64 = 64 << 20;
const UPLOAD_FLUSH_COUNT: usize = 256;
/// effect passes' quads per frame
const FX_QUADS: u32 = 1024;
/// in flight at once
const FRAMES: u32 = 2;
const VERT: u64 = 20;

fn complain(what: &str, detail: &str) {
    rdil_core::log::error("rdil", &format!("vulkan: {what}: {detail}"));
}

/// An image rdil samples: a picture, the font atlas, or a layer's pixels.
#[derive(Clone, Copy, Default)]
struct Tex {
    img: Option<ImageId>,
    set: Option<SetId>,
    /// the same image with the Nearest and the Mipmap samplers, made the first time a
    /// command asks
    set_s: [Option<SetId>; 2],
    levels: u32,
    w: i32,
    h: i32,
    used: bool,
}

#[derive(Clone, Copy, Default)]
struct Target {
    t: Tex,
    /// none for a mip target, which is only copied and blitted into
    fb: Option<FbId>,
    /// a stencil, and the framebuffer that draws with it: made the first time a pass drawn
    /// into it asks (stencil-then-cover fills), and kept with it
    stencil: Option<ImageId>,
    fb_stencil: Option<FbId>,
    /// layer.mipmap's copy, with a mip chain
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
shared::pooled!(Target);

/// A uniform block this frame wrote already, and where.
#[derive(Clone, Copy)]
struct UboSeen {
    hash: u64,
    off: u32,
    bytes: u32,
    frame: u32,
    data: [u8; UBO_ALIGN as usize],
}

#[derive(Clone, Default)]
struct Pipe {
    frag: Option<ModuleId>,
    blend_on: Option<PipeId>,
    blend_off: Option<PipeId>,
    /// fixed-function blend modes, when first asked
    modes: Vec<Option<PipeId>>,
    tried: bool,
}

struct CustomShader {
    glsl: String,
    words: &'static [u32],
    pipe: Pipe,
}

/// A ShaderEffect with a vertex stage: the stage's module and the pipeline it makes with
/// the fragment's.
struct VsPipe {
    key: String,
    pipe: Option<PipeId>,
}

/// What the pass at depth 0 draws into.
#[derive(Clone, Copy)]
struct Screen {
    fb: FbId,
    /// what the pass leaves the image as (`Present` or `Xfer`), cleared or -- `XferLoad`,
    /// a partial retained frame -- loaded
    pass: VkPass,
    /// the image, for a blend mode that reads the backdrop, and the pass that goes on
    /// with what is there after the copy
    img: ImageId,
    pass_load: VkPass,
    w: i32,
    h: i32,
    clear: [f32; 4],
    /// the target kept last frame's pixels; only `damage` (x, y, w, h) is cleared and drawn
    partial: bool,
    damage: (i32, i32, i32, i32),
}

struct Ctx {
    gpu: Option<Gpu>,
    win: Option<NativeWindow>,

    /// a swapchain image keeps nothing to rely on, so partial redraw draws into this
    /// target, which does, and copies it whole to the image presented
    retain_on: bool,
    retain_valid: bool,
    retain: Option<(ImageId, FbId, i32, i32)>,
    present_partial: Option<(i32, i32, u32, u32)>,

    /// the copy a blend mode reads, grown
    backdrop: Option<(ImageId, i32, i32)>,
    backdrop_fresh: bool,
    /// the pipelines for a layer with a stencil, by fragment program (the main one's and
    /// each variant's drawn in one) and StencilMode: made when first asked
    stencil_pipes: Vec<(ModuleId, [Option<PipeId>; 6])>,
    vert: Option<ModuleId>,

    frame_open: bool,
    /// this frame's image holds a draw already: the next goes over it
    drawn: bool,
    /// frame_read_rgb() already submitted it: frame_end() only presents
    submitted: bool,
    clear: [f32; 4],

    /// a pair of vertex and index buffers a frame in flight; a half a frame of the
    /// uniform and effect-quad buffers
    vbuf: [Option<BufId>; 2],
    ibuf: [Option<BufId>; 2],
    fxbuf: Option<BufId>,
    ubo: Option<BufId>,
    ubo_cursor: u32,
    fx_cursor: u32,
    /// how far the frame's vertex and index buffers are filled, bytes: the commands run
    /// at the submit, so a second list goes after the first, never over it
    vtx_used: u64,
    idx_used: u64,
    ubo_end: u32,
    fx_end: u32,
    /// ubo_block()'s memory of the frame's blocks, and the frame it is of
    ubo_seen: Vec<UboSeen>,
    ubo_frame: u32,
    ubo_full_said: bool,

    /// id - 1
    texs: Vec<Tex>,
    free_ids: Vec<u32>,
    /// pixels on their way to textures: queued by upload(), recorded at the head of the
    /// next frame's command buffer
    uploads: Vec<Upload>,
    /// how much staging memory they hold
    upload_bytes: u64,
    white: Tex,

    /// by EffectKind (1..6) and the main program at 0
    pipes: [Pipe; 7],
    /// the shader variants, made when first asked
    variants: Vec<Pipe>,
    vs_pipes: Vec<VsPipe>,
    passthrough: Pipe,
    customs: Vec<CustomShader>,

    targets: Vec<Target>,
    cache: Vec<CachedLayerSlot>,
    /// the screen's, while an off-screen render has its own in `cache` (render_to_rgba)
    cache_aside: Vec<CachedLayerSlot>,

    generation: i32,
    ready: bool,
    loss_requested: bool,
    before_present: Option<fn()>,
    stats: FrameStats,
}

impl Ctx {
    fn new(generation: i32) -> Ctx {
        Ctx {
            gpu: None,
            win: None,
            retain_on: false,
            retain_valid: false,
            retain: None,
            present_partial: None,
            backdrop: None,
            backdrop_fresh: true,
            stencil_pipes: Vec::new(),
            vert: None,
            frame_open: false,
            drawn: false,
            submitted: false,
            clear: [0.0; 4],
            vbuf: [None; 2],
            ibuf: [None; 2],
            fxbuf: None,
            ubo: None,
            ubo_cursor: 0,
            fx_cursor: 0,
            vtx_used: 0,
            idx_used: 0,
            ubo_end: UBO_BLOCKS,
            fx_end: FX_QUADS,
            ubo_seen: Vec::new(),
            ubo_frame: 0,
            ubo_full_said: false,
            texs: Vec::new(),
            free_ids: Vec::new(),
            uploads: Vec::new(),
            upload_bytes: 0,
            white: Tex::default(),
            pipes: Default::default(),
            variants: Vec::new(),
            vs_pipes: Vec::new(),
            passthrough: Pipe::default(),
            customs: Vec::new(),
            targets: Vec::new(),
            cache: Vec::new(),
            cache_aside: Vec::new(),
            generation,
            ready: false,
            loss_requested: false,
            before_present: None,
            stats: FrameStats::default(),
        }
    }
}

thread_local! {
    static V: RefCell<Ctx> = RefCell::new(Ctx::new(1));
    /// The shaders generated code registered: they survive a rebuild of the device.
    static REGISTRY: RefCell<Vec<(String, &'static [u32])>> = const { RefCell::new(Vec::new()) };
}

/// Logs what the layer refused last, as DIL's ok() does for a VkResult.
fn report(g: &mut Gpu) {
    if let Some(f) = g.take_failure() {
        complain(f.what, &format!("VkResult {}", f.result));
    }
}

// ---- descriptors ----

/// The set for a texture: its image and the frame's uniform buffer, whose offsets are dynamic.
fn write_set(g: &mut Gpu, ubo: BufId, t: &mut Tex) -> bool {
    let (Some(img), Some(set)) = (t.img, g.alloc_set()) else {
        report(g);
        return false;
    };
    t.set = Some(set);
    g.fill_set(set, img, Smp::Linear, ubo, UBO_ALIGN as u64)
}

/// The set a command binds for `t` with `s`: its own, or one for the other sampler, made
/// when first asked.
fn set_for(g: &mut Gpu, ubo: BufId, t: &mut Tex, s: Sampler) -> Option<SetId> {
    if s == Sampler::Linear {
        return t.set;
    }
    let k = if s == Sampler::Nearest { 0 } else { 1 };
    if t.set_s[k].is_none() {
        let (Some(img), Some(set)) = (t.img, g.alloc_set()) else { return t.set };
        g.fill_set(set, img, if k == 0 { Smp::Nearest } else { Smp::Mipmap }, ubo, UBO_ALIGN as u64);
        t.set_s[k] = Some(set);
    }
    t.set_s[k]
}

// ---- pipelines ----

/// A pipeline of `frag`: blending or not, with a fixed-function blend mode, a vertex stage
/// of its own, or (for a layer with a stencil) what StencilMode `stencil` does with it.
fn make_pipeline(c: &mut Ctx, frag: ModuleId, blend: bool, mode: BlendMode, vert: Option<ModuleId>, stencil: Option<StencilMode>) -> Option<PipeId> {
    let vert = vert.or(c.vert)?;
    // premultiplied: ONE, ONE_MINUS_SRC_ALPHA
    let mut d = PipeDesc { vert, frag, blend, src_color: Factor::One, dst_color: Factor::OneMinusSrcAlpha, src_alpha: Factor::One, dst_alpha: Factor::OneMinusSrcAlpha, color_max: false, write_color: true, stencil: None };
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
    // A layer with a stencil: see gl.rs's set_stencil(). The counting writes no colour.
    if let Some(m) = stencil {
        let face = StencilFace { fail: StencilOp::Keep, pass: StencilOp::Keep, compare: Compare::Always, compare_mask: 0xFF, write_mask: 0xFF };
        let mut s = StencilState { test: m != StencilMode::None, front: face, back: face };
        match m {
            StencilMode::FillNonZero => {
                // a layer's rows run the other way, which turns every triangle over and
                // leaves the count's being 0 or not as it was
                s.front.pass = StencilOp::IncrementWrap;
                s.back.pass = StencilOp::DecrementWrap;
                d.write_color = false;
            }
            StencilMode::FillEvenOdd => {
                for f in [&mut s.front, &mut s.back] {
                    f.pass = StencilOp::Invert;
                    f.write_mask = 0x01;
                }
                d.write_color = false;
            }
            StencilMode::Fringe => {
                for f in [&mut s.front, &mut s.back] {
                    f.compare = Compare::Equal;
                    f.write_mask = 0x00;
                }
            }
            StencilMode::CoverNonZero | StencilMode::CoverEvenOdd => {
                for f in [&mut s.front, &mut s.back] {
                    f.compare = Compare::NotEqual;
                    f.compare_mask = if m == StencilMode::CoverNonZero { 0xFF } else { 0x01 };
                    f.pass = StencilOp::Zero;
                    f.fail = StencilOp::Zero;
                }
            }
            StencilMode::None => {}
        }
        d.stencil = Some(s);
    }
    let g = c.gpu.as_mut()?;
    let p = g.create_pipeline(&d);
    if p.is_none() {
        report(g);
    }
    p
}

fn build_pipe(c: &mut Ctx, words: &[u32], blend_too: bool) -> Pipe {
    let mut p = Pipe { tried: true, ..Pipe::default() };
    p.frag = c.gpu.as_mut().and_then(|g| {
        let m = g.create_module(words);
        if m.is_none() {
            report(g);
        }
        m
    });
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

/// The program for an effect kind, made the first time it is asked for (a screen with no
/// effect pays for none). Index 0 is the main program.
fn effect_pipe(c: &mut Ctx, k: EffectKind) -> Option<Which> {
    let i = k as usize;
    if i >= 7 {
        return None;
    }
    if !c.pipes[i].tried {
        let built = match k {
            EffectKind::None => build_pipe(c, sp::MAIN_FRAG, true),
            EffectKind::Blur => build_pipe(c, sp::BLUR_FRAG, false),
            EffectKind::Shadow => build_pipe(c, sp::SHADOW_FRAG, false),
            _ => return None,
        };
        c.pipes[i] = built;
    }
    c.pipes[i].blend_off.map(|_| Which::Effect(i))
}

/// A shader variant's pipeline, from the SPIR-V its feature registered; None when nothing
/// did (the command is drawn with the main shader) or it would not build.
fn variant_pipe(c: &mut Ctx, v: Variant) -> Option<Which> {
    let i = v as usize;
    if i == 0 || i >= VARIANT_COUNT {
        return None;
    }
    if c.variants.len() < VARIANT_COUNT {
        c.variants.resize(VARIANT_COUNT, Pipe::default());
    }
    if !c.variants[i].tried {
        let words = variant_shader(v)?.spirv?;
        c.variants[i] = build_pipe(c, words, true);
    }
    c.variants[i].blend_on.map(|_| Which::Variant(i))
}

/// A ShaderEffect's pipeline: its own SPIR-V when rdilc embedded it, else the passthrough
/// (the layer drawn as it is).
fn custom_pipe(c: &mut Ctx, glsl: Option<&str>) -> Option<Which> {
    let key = glsl.unwrap_or("");
    if let Some(i) = c.customs.iter().position(|s| s.glsl == key) {
        if !c.customs[i].pipe.tried {
            let words = c.customs[i].words;
            c.customs[i].pipe = build_pipe(c, words, false);
        }
        return c.customs[i].pipe.blend_off.map(|_| Which::Custom(i));
    }
    // Registered, and not in this device's list: register_shader() could not reach the
    // context as it was called (it was in use). Taken from the registry now, so no order
    // of registering and drawing leaves a shader missing until the device is made again.
    if let Some(words) = REGISTRY.with(|r| r.borrow().iter().find(|e| e.0 == key).map(|e| e.1)) {
        c.customs.push(CustomShader { glsl: key.to_string(), words, pipe: Pipe::default() });
        return custom_pipe(c, glsl);
    }
    if !c.passthrough.tried {
        c.passthrough = build_pipe(c, sp::EFFECT_PASSTHROUGH_FRAG, false);
        complain("ShaderEffect", "no SPIR-V for this shader (register_shader): drawing the layer unchanged");
    }
    c.passthrough.blend_off.map(|_| Which::Passthrough)
}

// ---- textures ----

fn tex_of(c: &Ctx, id: TextureId) -> Option<Tex> {
    c.texs.get((id as usize).wrapping_sub(1)).copied().filter(|t| id != 0 && t.used)
}

/// Lets go of a texture and what hangs off it: the layer destroys them once no frame in
/// flight can be using them, and its sets are rewritten for the next texture.
fn destroy_tex(g: &mut Gpu, t: &Tex, fb: Option<FbId>) {
    if let Some(fb) = fb {
        g.free_framebuffer(fb);
    }
    for s in [t.set, t.set_s[0], t.set_s[1]].into_iter().flatten() {
        g.free_set(s);
    }
    if let Some(img) = t.img {
        g.free_image(img);
    }
}

/// Every queued upload, run to completion now: for pixels asked for while the frame's
/// command buffer is taken (rare), and for a texture that must exist before the next
/// frame does.
fn flush_uploads_now(c: &mut Ctx) -> bool {
    if c.uploads.is_empty() {
        return true;
    }
    c.upload_bytes = 0;
    let Some(g) = c.gpu.as_mut() else { return false };
    let good = g.run_uploads_now(&c.uploads);
    if !good {
        report(g);
    }
    // Run and waited for: nothing reads the staged pixels any more, so they go now. Left
    // to the frame slot's list they went only as a frame began -- and a burst of pictures
    // with no frame between them (a hidden window, a loader) is what the thresholds are for.
    for u in c.uploads.drain(..) {
        if good { g.free_buffer_now(u.stage) } else { g.free_buffer(u.stage) }
    }
    good
}

/// Staged pixels into an image, queued: they reach the GPU at the head of the next frame
/// (or render_to_rgba), in order, with no wait on this side. Only an upload made while a
/// frame is already recording runs the synchronous way.
#[allow(clippy::too_many_arguments)]
fn upload(c: &mut Ctx, image: ImageId, x: i32, y: i32, w: i32, h: i32, r8: bool, pixels: Option<&[u8]>, fresh: bool) -> bool {
    let Some(g) = c.gpu.as_mut() else { return false };
    let bytes = w as u64 * h as u64 * if r8 { 1 } else { 4 };
    let Some(stage) = g.create_buffer(bytes, BufUse::Stage) else {
        report(g);
        return false;
    };
    let wrote = match pixels {
        Some(p) if p.len() as u64 >= bytes => g.write_buffer(stage, 0, &p[..bytes as usize]),
        Some(_) => false,
        None => g.zero_buffer(stage, 0, bytes),
    };
    if !wrote {
        g.free_buffer(stage);
        return false;
    }
    c.uploads.push(Upload { stage, image, x, y, w, h, fresh });
    c.upload_bytes += bytes;
    if c.frame_open || c.upload_bytes > UPLOAD_FLUSH_BYTES || c.uploads.len() > UPLOAD_FLUSH_COUNT {
        return flush_uploads_now(c);
    }
    true
}

/// Into the frame's command buffer, before anything draws -- called once the buffer is
/// final (the acquire retry in frame_begin() resets it, and commands recorded before that
/// would be lost).
fn record_pending_uploads(c: &mut Ctx) {
    c.upload_bytes = 0;
    let Some(g) = c.gpu.as_mut() else { return };
    for u in c.uploads.drain(..) {
        g.record_upload(&u);
        g.free_buffer(u.stage); // the frame owns it now; gone after its fence
    }
}

// ---- targets (the layers' textures) ----

fn take_target(c: &mut Ctx, w: i32, h: i32, mips: bool) -> i32 {
    let Some((w, h)) = shared::target_size(w, h) else { return -1 };
    let i = shared::pool_take(&mut c.targets, |t| t.t.w == w && t.t.h == h && t.mips == mips);
    if i >= 0 {
        return i;
    }
    let (Some(g), Some(ubo)) = (c.gpu.as_mut(), c.ubo) else { return -1 };
    let mut t = Target { mips, ..Target::default() };
    // (layer.mipmap's copy is only copied and blitted into, never drawn into)
    t.t.img = g.create_image(w, h, if mips { ImageUse::TargetMips } else { ImageUse::Target });
    let mut good = t.t.img.is_some() && write_set(g, ubo, &mut t.t);
    if good && !mips {
        t.fb = t.t.img.and_then(|img| g.create_framebuffer(VkPass::Layer, img, None));
        good = t.fb.is_some();
    }
    if !good {
        report(g);
        destroy_tex(g, &t.t, t.fb);
        return -1;
    }
    (t.t.w, t.t.h) = (w, h);
    t.t.levels = t.t.img.and_then(|i| g.image_size(i)).map_or(1, |s| s.2);
    t.t.used = true;
    t.busy = true;
    c.targets.push(t);
    c.targets.len() as i32 - 1
}

/// Target `ti`'s stencil and the framebuffer that draws into both. False when they cannot
/// be had; the pass's stencil commands are then not drawn.
fn attach_stencil(c: &mut Ctx, ti: usize) -> bool {
    let t = c.targets[ti];
    if t.fb_stencil.is_some() {
        return true;
    }
    let (Some(g), Some(img)) = (c.gpu.as_mut(), t.t.img) else { return false };
    if !g.stencil_pass() {
        report(g);
        return false;
    }
    let Some(stencil) = g.create_image(t.t.w, t.t.h, ImageUse::Stencil) else {
        report(g);
        return false;
    };
    let Some(fb) = g.create_framebuffer(VkPass::Stencil, img, Some(stencil)) else {
        report(g);
        g.free_image(stencil);
        return false;
    };
    c.targets[ti].stencil = Some(stencil);
    c.targets[ti].fb_stencil = Some(fb);
    true
}

/// Program `frag`'s pipeline for StencilMode `m` in the stencil pass: the main program's,
/// and a variant's when a command with one is drawn in a layer with a stencil.
fn stencil_pipe(c: &mut Ctx, m: StencilMode, frag: Option<ModuleId>) -> Option<PipeId> {
    let i = m as usize;
    let frag = frag.filter(|_| i < 6)?;
    let at = match c.stencil_pipes.iter().position(|e| e.0 == frag) {
        Some(at) => at,
        None => {
            c.stencil_pipes.push((frag, [None; 6]));
            c.stencil_pipes.len() - 1
        }
    };
    if c.stencil_pipes[at].1[i].is_none() {
        c.stencil_pipes[at].1[i] = make_pipeline(c, frag, true, BlendMode::Normal, None, Some(m));
    }
    c.stencil_pipes[at].1[i]
}

fn trim_targets(c: &mut Ctx) {
    let Some(g) = c.gpu.as_mut() else { return };
    shared::pool_trim(&mut c.targets, &mut c.cache, &mut c.cache_aside, |t| {
        // still maybe in the frame in flight: the layer lets go once it is done
        destroy_tex(g, &t.t, t.fb);
        if let Some(fb) = t.fb_stencil {
            g.free_framebuffer(fb);
        }
        if let Some(s) = t.stencil {
            g.free_image(s);
        }
    });
}

// ---- setup and teardown ----

fn free_retained(c: &mut Ctx) {
    if let (Some(g), Some((img, fb, _, _))) = (c.gpu.as_mut(), c.retain.take()) {
        g.free_framebuffer(fb);
        g.free_image(img);
    }
    c.retain = None;
    c.retain_valid = false;
}

fn ensure_retained(c: &mut Ctx, w: i32, h: i32) -> bool {
    if c.retain.is_some_and(|r| r.2 == w && r.3 == h) {
        return true;
    }
    free_retained(c);
    let Some(g) = c.gpu.as_mut() else { return false };
    let Some(img) = g.create_image(w, h, ImageUse::Screen) else {
        report(g);
        return false;
    };
    let Some(fb) = g.create_framebuffer(VkPass::Xfer, img, None) else {
        report(g);
        g.free_image(img);
        return false;
    };
    c.retain = Some((img, fb, w, h));
    true
}

/// Everything goes with the device (the layer's Drop waits for it and destroys what it
/// made); what a rebuild keeps is the generation, the window, the hook and whether the
/// frame is retained.
fn teardown(c: &mut Ctx) {
    let mut fresh = Ctx::new(c.generation);
    fresh.win = c.win;
    fresh.before_present = c.before_present;
    *c = fresh;
}

// ---- the public surface of the backend ----

pub fn generation() -> i32 {
    V.with(|c| c.borrow().generation)
}

pub fn ready() -> bool {
    V.with(|c| c.borrow().ready)
}

/// What the last frame did with layers.
pub fn last_stats() -> FrameStats {
    V.with(|c| c.borrow().stats)
}

/// The window the backend presents to, given before init(). None: headless.
///
/// # Safety
/// The window names live window-system objects (a connected display and one of its
/// surfaces or windows) that stay so until `shutdown()` or another call of this.
pub unsafe fn set_native_window(w: Option<NativeWindow>) {
    V.with(|c| c.borrow_mut().win = w);
}

/// Called between a frame's submit and its present.
pub fn set_before_present_hook(hook: Option<fn()>) {
    V.with(|c| c.borrow_mut().before_present = hook);
}

/// What a driver reset does to the app: the next frame reports the device gone.
pub fn simulate_loss() {
    V.with(|c| c.borrow_mut().loss_requested = true);
}

/// A ShaderEffect's SPIR-V (a fragment or a vertex stage), under the GLSL text it stands
/// for: generated code of an app that has one registers it once.
pub fn register_shader(glsl: &str, words: &'static [u32]) {
    REGISTRY.with(|r| {
        let r = &mut *r.borrow_mut();
        if !r.iter().any(|e| e.0 == glsl) {
            r.push((glsl.to_string(), words));
        }
    });
    // ...and into a device that is up already: a screen's generated code registers its
    // shaders when the screen is built, which is after the host made the renderer, and a
    // shader known only to the next device was drawn as the layer unchanged
    V.with(|c| {
        if let Ok(mut c) = c.try_borrow_mut()
            && c.ready
            && !c.customs.iter().any(|s| s.glsl == glsl)
        {
            c.customs.push(CustomShader { glsl: glsl.to_string(), words, pipe: Pipe::default() });
        }
    });
}

fn init_ctx(c: &mut Ctx) -> bool {
    if c.ready {
        return true;
    }
    let want = std::env::var("DIL_VULKAN_DEVICE").ok();
    let gpu = match c.win {
        // SAFETY: set_native_window()'s caller promised the window's objects are live for
        // as long as the backend has them (UNSAFE_LEDGER.md #3).
        Some(win) => unsafe { Gpu::new_windowed(want.as_deref(), win) },
        None => Gpu::new(want.as_deref()),
    };
    let Some(mut g) = gpu else {
        rdil_core::log::info("rdil", &format!("vulkan: no usable device{}", if want.as_deref().is_some_and(|w| !w.is_empty()) { " (DIL_VULKAN_DEVICE)" } else { "" }));
        return false;
    };
    c.customs = REGISTRY.with(|r| r.borrow().iter().map(|e| CustomShader { glsl: e.0.clone(), words: e.1, pipe: Pipe::default() }).collect());

    // The shared shader, and the buffers a frame is built in (host-visible, no staging): a
    // pair of vertex and index buffers per frame in flight, and a half per frame of the
    // uniform and effect-quad buffers.
    c.vert = g.create_module(sp::MAIN_VERT);
    for i in 0..2 {
        c.vbuf[i] = g.create_buffer(1 << 20, BufUse::Vertex);
        c.ibuf[i] = g.create_buffer(1 << 20, BufUse::Index);
    }
    c.fxbuf = g.create_buffer(FRAMES as u64 * FX_QUADS as u64 * 6 * VERT, BufUse::Vertex);
    c.ubo = g.create_buffer(FRAMES as u64 * UBO_BLOCKS as u64 * UBO_ALIGN as u64, BufUse::Uniform);
    let good = c.vert.is_some() && c.vbuf.iter().chain(&c.ibuf).all(|b| b.is_some()) && c.fxbuf.is_some();
    let Some(ubo) = c.ubo.filter(|_| good) else {
        report(&mut g);
        teardown(c);
        return false;
    };

    // something to sample when a command has no texture
    let mut white = Tex { img: g.create_image(1, 1, ImageUse::Texture), w: 1, h: 1, levels: 1, ..Tex::default() };
    let made = white.img.is_some() && write_set(&mut g, ubo, &mut white);
    let (kind, name) = (g.device_kind(), g.device_name());
    c.gpu = Some(g);
    if !made || !white.img.is_some_and(|img| upload(c, img, 0, 0, 1, 1, false, Some(&[0xFF; 4]), true)) {
        if let Some(g) = c.gpu.as_mut() {
            report(g);
        }
        teardown(c);
        return false;
    }
    white.used = true;
    c.white = white;

    let kind = match kind {
        DeviceKind::Discrete => "discrete",
        DeviceKind::Integrated => "integrated",
        DeviceKind::Software => "software",
        DeviceKind::Other => "other",
    };
    rdil_core::log::info("rdil", &format!("Vulkan: {name} ({kind})"));
    c.ready = true;
    true
}

/// Makes the device and what every frame needs. Safe to call again; false where there is
/// no Vulkan to use (the host stays on GL).
pub fn init() -> bool {
    V.with(|c| init_ctx(&mut c.borrow_mut()))
}

pub fn shutdown() {
    V.with(|c| teardown(&mut c.borrow_mut()));
}

/// The device is gone: everything is let go of (the calls may fail, which is fine), a new
/// generation so whoever kept pixels uploads them again, and not ready: the host's next
/// frame_begin() builds it all again.
pub fn lost() {
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        c.generation += 1;
        teardown(c);
    });
}

fn lost_ctx(c: &mut Ctx) {
    c.generation += 1;
    teardown(c);
}

pub fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId {
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || w <= 0 || h <= 0 {
            return 0;
        }
        let (Some(g), Some(ubo)) = (c.gpu.as_mut(), c.ubo) else { return 0 };
        let r8 = fmt == Format::R8;
        let mut t = Tex { img: g.create_image(w, h, if r8 { ImageUse::TextureR8 } else { ImageUse::Texture }), w, h, levels: 1, ..Tex::default() };
        let made = t.img.is_some() && write_set(g, ubo, &mut t);
        if !made || !t.img.is_some_and(|img| upload(c, img, 0, 0, w, h, r8, pixels, true)) {
            if let Some(g) = c.gpu.as_mut() {
                report(g);
                destroy_tex(g, &t, None);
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

pub fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]) {
    note_texture(tex); // a layer that drew it is stale
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return };
        if !c.ready || w <= 0 || h <= 0 {
            return;
        }
        if let Some(img) = t.img {
            upload(c, img, x, y, w, h, fmt == Format::R8, Some(pixels), false);
        }
    });
}

/// Gives `tex` a full chain of mipmaps from what it holds now.
pub fn make_mipmapped(tex: TextureId) -> bool {
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return false };
        if !c.ready || t.levels > 1 {
            return t.levels > 1;
        }
        // its pixels have to be there first
        if !flush_uploads_now(c) {
            return false;
        }
        let (Some(g), Some(ubo), Some(old)) = (c.gpu.as_mut(), c.ubo, t.img) else { return false };
        let mut n = Tex { img: g.create_image(t.w, t.h, ImageUse::TextureMips), w: t.w, h: t.h, ..Tex::default() };
        // Sets of its own for the new view. The old ones are not rewritten: the frame
        // still in flight may have bound them. They go with the old image.
        let good = n.img.is_some_and(|img| g.run_mip_copy_now(old, img)) && write_set(g, ubo, &mut n);
        if !good {
            report(g);
            destroy_tex(g, &n, None);
            return false;
        }
        destroy_tex(g, &t, None);
        n.levels = n.img.and_then(|i| g.image_size(i)).map_or(1, |s| s.2);
        n.used = true;
        c.texs[tex as usize - 1] = n;
        true
    })
}

pub fn destroy_texture(tex: TextureId) {
    note_texture(tex); // a layer that drew it is stale
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        let Some(t) = tex_of(c, tex) else { return };
        let (true, Some(g)) = (c.ready, c.gpu.as_mut()) else { return };
        // pixels still queued for it would be recorded against a destroyed image: nothing
        // submitted references their stages yet, so they just go
        c.uploads.retain(|u| {
            if Some(u.image) == t.img {
                g.free_buffer(u.stage);
            }
            Some(u.image) != t.img
        });
        destroy_tex(g, &t, None);
        c.texs[tex as usize - 1] = Tex::default();
        c.free_ids.push(tex);
    });
}

// ---- drawing ----

/// y0 -> -1 (row 0, the top), y1 -> +1: GL's flipped projection, which is Vulkan's natural one.
fn ortho(x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 16] {
    shared::ortho(x0, y0, x1, y1, true, 1.0)
}

/// A block in the frame's uniform buffer, and its dynamic offset. A block equal to one the
/// frame wrote already is that one: nearly every pass's fragment block is one of two, and
/// every effect pass over targets of one size has the same projection, so a frame of many
/// layers used a block a pass and more, and ran out.
fn ubo_block(c: &mut Ctx, data: &[u8]) -> u32 {
    let data = &data[..data.len().min(UBO_ALIGN as usize)];
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ data.len() as u64;
    let (words, rest) = data.as_chunks::<8>();
    for w in words {
        h = (h ^ u64::from_ne_bytes(*w)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    for &b in rest {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    if c.ubo_seen.is_empty() {
        c.ubo_seen = vec![UboSeen { hash: 0, off: 0, bytes: 0, frame: 0, data: [0; UBO_ALIGN as usize] }; UBO_SEEN];
    }
    let at = (h % UBO_SEEN as u64) as usize;
    let e = &c.ubo_seen[at];
    if e.frame == c.ubo_frame && e.hash == h && e.bytes as usize == data.len() && e.data[..data.len()] == *data {
        return e.off;
    }
    if c.ubo_cursor >= c.ubo_end {
        // past even that: not drawn right; the frame's first block is as good as any
        if !std::mem::replace(&mut c.ubo_full_said, true) {
            complain("uniform blocks", "a frame needs more than the backend keeps; some of it is drawn wrong");
        }
        return (c.ubo_end - UBO_BLOCKS) * UBO_ALIGN;
    }
    let off = c.ubo_cursor * UBO_ALIGN;
    c.ubo_cursor += 1;
    if let (Some(g), Some(ubo)) = (c.gpu.as_mut(), c.ubo) {
        g.write_buffer(ubo, off as u64, data);
    }
    let e = &mut c.ubo_seen[at];
    (e.hash, e.off, e.bytes, e.frame) = (h, off, data.len() as u32, c.ubo_frame);
    e.data[..data.len()].copy_from_slice(data);
    off
}

type FragBlock = [u8; UBO_ALIGN as usize];

/// The built-in fragment block (std140; the offsets come from the module rdilc wrote).
fn frag_block(fx: Option<&EffectParams>, w: i32, h: i32, step_x: f32, step_y: f32, premul: bool, vp: Option<&VariantParams>) -> FragBlock {
    let mut b = [0u8; UBO_ALIGN as usize];
    let mut f1 = |off: u32, v: f32| b[off as usize..off as usize + 4].copy_from_slice(&v.to_ne_bytes());
    // a variant's 64 bytes: uP0..uP3 sit one after another in the block
    if let Some(vp) = vp {
        for (i, v) in vp.p.iter().enumerate() {
            f1(sp::FRAG_UNIFORM_U_P0 + 4 * i as u32, *v);
        }
    }
    f1(sp::FRAG_UNIFORM_U_STEP, step_x);
    f1(sp::FRAG_UNIFORM_U_STEP + 4, step_y);
    f1(sp::FRAG_UNIFORM_U_PREMUL_SRC, if premul { 1.0 } else { 0.0 });
    if let Some(fx) = fx {
        f1(sp::FRAG_UNIFORM_U_RADIUS, fx.radius);
        f1(sp::FRAG_UNIFORM_U_AMOUNT, fx.amount);
        for (i, shift) in [0u32, 8, 16, 24].into_iter().enumerate() {
            f1(sp::FRAG_UNIFORM_U_COLOR + 4 * i as u32, ((fx.color >> shift) & 0xFF) as f32 / 255.0);
        }
        f1(sp::FRAG_UNIFORM_U_OFFSET, if w > 0 { fx.offset_x / w as f32 } else { 0.0 });
        f1(sp::FRAG_UNIFORM_U_OFFSET + 4, if h > 0 { fx.offset_y / h as f32 } else { 0.0 });
    }
    b
}

/// A ShaderEffect's block: { vec4 u[4]; float dil_Opacity; } (sixteen floats, then 1).
fn custom_block(ce: Option<&CustomEffect>) -> FragBlock {
    let mut b = [0u8; UBO_ALIGN as usize];
    if let Some(ce) = ce {
        b[..64].copy_from_slice(bytes_of(&ce.u[..]));
    }
    b[64..68].copy_from_slice(&1.0f32.to_ne_bytes());
    b
}

/// What is bound and set, so a run of commands on one pipeline, one texture and one
/// scissor sets each once. A pass begins with none of it known.
#[derive(Default)]
struct Recorder {
    cur_pipe: Option<PipeId>,
    cur_sc: Option<Scissor>,
    /// the set and its two dynamic offsets
    cur_set: Option<(SetId, u32, u32)>,
}

fn begin_pass(c: &mut Ctx, r: &mut Recorder, fb: FbId, pass: VkPass, clear: [f32; 4]) {
    if let Some(g) = c.gpu.as_mut() {
        g.begin_pass(fb, pass, clear);
    }
    *r = Recorder::default();
}

fn end_pass(c: &mut Ctx) {
    if let Some(g) = c.gpu.as_mut() {
        g.end_pass();
    }
}

fn use_pipe(c: &mut Ctx, r: &mut Recorder, p: Option<PipeId>) {
    if let (Some(p), Some(g)) = (p, c.gpu.as_mut())
        && r.cur_pipe != Some(p)
    {
        g.bind_pipeline(p);
        r.cur_pipe = Some(p);
    }
}

/// The scissor, set when it is not the one already set.
fn set_scissor(c: &mut Ctx, r: &mut Recorder, sc: Scissor) {
    if r.cur_sc == Some(sc) {
        return;
    }
    if let Some(g) = c.gpu.as_mut() {
        g.set_scissor(sc.x0, sc.y0, sc.w(), sc.h());
    }
    r.cur_sc = Some(sc);
}

/// Where a draw's texture is: so its other samplers' sets, made when first asked, are kept.
#[derive(Clone, Copy)]
enum TexAt {
    Target(usize),
    Texture(usize),
    White,
}

fn tex_at(c: &Ctx, at: TexAt) -> Tex {
    match at {
        TexAt::Target(i) => c.targets[i].t,
        TexAt::Texture(i) => c.texs[i],
        TexAt::White => c.white,
    }
}

/// A texture's set with its two dynamic offsets (the fragment block's, the vertex block's),
/// bound when it is not what is bound already.
fn bind_set(c: &mut Ctx, r: &mut Recorder, set: Option<SetId>, frag_off: u32, vert_off: u32) {
    let (Some(g), Some(ubo), Some(set)) = (c.gpu.as_mut(), c.ubo, set) else { return };
    if r.cur_set == Some((set, frag_off, vert_off)) {
        return;
    }
    g.bind_set(set, ubo, UBO_ALIGN as u64, [frag_off, vert_off]);
    r.cur_set = Some((set, frag_off, vert_off));
}

/// A set made for this one draw, bound: never taken for what is bound afterwards, since
/// it is let go of right after and its id may name another set by the next draw.
fn bind_frame_set(c: &mut Ctx, r: &mut Recorder, set: SetId, frag_off: u32, vert_off: u32) {
    if let (Some(g), Some(ubo)) = (c.gpu.as_mut(), c.ubo) {
        g.bind_set(set, ubo, UBO_ALIGN as u64, [frag_off, vert_off]);
    }
    r.cur_set = None;
}

fn bind_tex(c: &mut Ctx, r: &mut Recorder, at: TexAt, frag_off: u32, vert_off: u32, s: Sampler) {
    let mut t = tex_at(c, at);
    let (Some(g), Some(ubo)) = (c.gpu.as_mut(), c.ubo) else { return };
    let set = set_for(g, ubo, &mut t, s);
    match at {
        TexAt::Target(i) => c.targets[i].t = t,
        TexAt::Texture(i) => c.texs[i] = t,
        TexAt::White => c.white = t,
    }
    bind_set(c, r, set, frag_off, vert_off);
}

fn fx_vert(x: f32, y: f32, u: f32, v: f32) -> DrawVert {
    DrawVert { pos: Vec2 { x, y }, uv: Vec2 { x: u, y: v }, col: 0xFFFF_FFFF } // not tinted
}

/// An effect pass's quad: the whole of a target, in its own coordinates, sampling the
/// whole of another.
fn draw_fx_quad(c: &mut Ctx, w: i32, h: i32) {
    if c.fx_cursor >= c.fx_end {
        return;
    }
    let (w, h) = (w as f32, h as f32);
    let q = [fx_vert(0.0, 0.0, 0.0, 0.0), fx_vert(w, 0.0, 1.0, 0.0), fx_vert(w, h, 1.0, 1.0), fx_vert(w, h, 1.0, 1.0), fx_vert(0.0, h, 0.0, 1.0), fx_vert(0.0, 0.0, 0.0, 0.0)];
    let off = c.fx_cursor as u64 * 6 * VERT;
    c.fx_cursor += 1;
    if let (Some(g), Some(fxbuf)) = (c.gpu.as_mut(), c.fxbuf) {
        g.write_buffer(fxbuf, off, bytes_of(&q[..]));
        g.bind_vertex_buffer(fxbuf, off);
        g.draw(6);
    }
}

/// The rest of the target holds last frame; the damage is cleared, to be drawn again.
/// Inside a pass on `screen`.
fn clear_damage(c: &mut Ctx, screen: &Screen) {
    let (x, y, w, h) = screen.damage;
    if !screen.partial || w == 0 || h == 0 {
        return;
    }
    if let Some(g) = c.gpu.as_mut() {
        g.clear_rect(screen.clear, x, y, w, h);
    }
}

/// What a target, a pass, a draw call and an effect's pass are in Vulkan: the backend of
/// one draw list for `shared::draw_passes`.
struct VkFrame<'a> {
    c: &'a mut Ctx,
    dl: &'a DrawList,
    /// what the depth-0 pass goes into
    screen: &'a Screen,
    rec: Recorder,
    ubo: BufId,
    /// the list's vertices and indices in the frame's buffers
    vbuf: BufId,
    ibuf: BufId,
    vtx_at: u64,
    first_index: u32,
    // -- the pass being drawn --
    proj: [f32; 16],
    main: Which,
    main_on: Option<PipeId>,
    main_frag: Option<ModuleId>,
    /// its target; -1 for the screen
    cur_ti: i32,
    /// the main program's blocks: not premultiplied, premultiplied, the projection
    off_f0: u32,
    off_f1: u32,
    off_v: u32,
    // -- the effect being run: its pipelines --
    pr_off: Option<PipeId>,
    pr_frag: Option<ModuleId>,
    blur_off: Option<PipeId>,
}

const TRANSPARENT: [f32; 4] = [0.0; 4];

impl VkFrame<'_> {
    /// What every pass starts from: the main program over the list's own buffers.
    fn open(&mut self, ps: &Pass) -> bool {
        let c = &mut *self.c;
        let Some(main) = effect_pipe(c, EffectKind::None) else {
            end_pass(c);
            return false;
        };
        self.main = main;
        (self.main_on, self.main_frag) = (pipe_of(c, main).blend_on, pipe_of(c, main).frag);
        let first = if ps.stencil_ok { stencil_pipe(c, StencilMode::None, self.main_frag) } else { self.main_on };
        use_pipe(c, &mut self.rec, first);
        if let Some(g) = c.gpu.as_mut() {
            g.bind_vertex_buffer(self.vbuf, self.vtx_at);
            g.bind_index_buffer(self.ibuf);
        }
        self.off_f0 = ubo_block(c, &frag_block(None, 0, 0, 0.0, 0.0, false, None));
        self.off_f1 = ubo_block(c, &frag_block(None, 0, 0, 0.0, 0.0, true, None));
        self.off_v = ubo_block(c, bytes_of(&self.proj[..]));
        true
    }

    /// One pass of an effect into `ti`, left open: cleared, then the quad drawn with
    /// `pipe` reading `src`.
    fn fx_into(&mut self, ti: i32, pipe: Option<PipeId>, src: i32, fb: &FragBlock) {
        let c = &mut *self.c;
        let t = c.targets[ti as usize];
        let Some(tfb) = t.fb else { return };
        begin_pass(c, &mut self.rec, tfb, VkPass::Layer, TRANSPARENT);
        use_pipe(c, &mut self.rec, pipe);
        let (of, ov) = (ubo_block(c, fb), ubo_block(c, bytes_of(&ortho(0.0, 0.0, t.t.w as f32, t.t.h as f32)[..])));
        bind_tex(c, &mut self.rec, TexAt::Target(src as usize), of, ov, Sampler::Linear);
        draw_fx_quad(c, t.t.w, t.t.h);
    }
}

impl shared::Frame for VkFrame<'_> {
    fn stats(&mut self) -> &mut FrameStats {
        &mut self.c.stats
    }

    fn match_layers(&mut self, dl: &DrawList, plan: &mut LayerPlan) {
        match_layers_in(dl, plan, &mut self.c.cache, &mut self.c.targets);
    }

    fn take_target(&mut self, w: i32, h: i32) -> i32 {
        take_target(self.c, w, h, false)
    }

    fn begin_screen(&mut self, ps: &mut Pass) -> bool {
        let (c, screen) = (&mut *self.c, self.screen);
        self.cur_ti = -1;
        begin_pass(c, &mut self.rec, screen.fb, screen.pass, screen.clear);
        self.proj = ortho(0.0, 0.0, screen.w as f32, screen.h as f32);
        clear_damage(c, screen);
        self.open(ps)
    }

    fn begin_layer(&mut self, ps: &mut Pass, ti: i32) -> bool {
        let c = &mut *self.c;
        self.cur_ti = ti;
        // stencil-then-cover fills count in a stencil of the layer's own, from 0, through
        // the stencil pass and its pipelines
        ps.stencil_ok = ps.pass.stencil && effect_pipe(c, EffectKind::None).is_some() && attach_stencil(c, ti as usize);
        let t = c.targets[ti as usize];
        match (ps.stencil_ok, t.fb_stencil, t.fb) {
            (true, Some(fb), _) => begin_pass(c, &mut self.rec, fb, VkPass::Stencil, TRANSPARENT),
            (_, _, Some(fb)) => begin_pass(c, &mut self.rec, fb, VkPass::Layer, TRANSPARENT),
            _ => return false,
        }
        let bx = ps.pass.box_;
        self.proj = ortho(bx.x0, bx.y0, bx.x1, bx.y1);
        // the target's own size (a layer's is no more than 4096): what the pass's
        // coordinates are scaled to
        (ps.vw, ps.vh) = (t.t.w, t.t.h);
        self.open(ps)
    }

    fn screen_damage(&self) -> Option<ClipRect> {
        let (x, y, w, h) = self.screen.damage;
        self.screen.partial.then(|| ClipRect::new(x as f32, y as f32, (x + w) as f32, (y + h) as f32))
    }

    fn draw(&mut self, ps: &Pass, cmd: &DrawCmd, sc: Scissor, src: i32, made: &[i32]) {
        let (c, dl, screen, ubo) = (&mut *self.c, self.dl, self.screen, self.ubo);
        let rec = &mut self.rec;
        let (main_on, off_v) = (self.main_on, self.off_v);
        let first = self.first_index + cmd.idx_offset;
        let stencil_ok = ps.stencil_ok;
        let (tw, th) = (ps.space.tw, ps.space.th);
        set_scissor(c, rec, sc);

        // a layer being drawn back is an ordinary textured quad of its target, premultiplied
        let premul = src >= 0;
        let tx = if src >= 0 {
            TexAt::Target(src as usize)
        } else if tex_of(c, cmd.tex).is_some() {
            TexAt::Texture(cmd.tex as usize - 1)
        } else {
            TexAt::White
        };
        // A layer drawn back with a blend mode that reads the backdrop: the pass is ended,
        // the target under the quad copied, the pass re-opened loading what is there, and
        // the BlendShader writes the finished pixels, blending off.
        // (Not in a layer with a stencil: its pass cannot be ended and opened again with
        // the stencil kept, so there the layer is drawn back blended as any other.)
        let bpipe = if !stencil_ok && src >= 0 && blend_needs_shader(cmd.blend) { variant_pipe(c, Variant::BlendShader) } else { None };
        if let Some(bp) = bpipe.and_then(|b| pipe_of(c, b).blend_off) {
            let q = dl.indices()[cmd.idx_offset as usize] as usize;
            let vtx = dl.vertices();
            let corner = |i: usize| ps.space.to_target(vtx[i].pos);
            if let Some(br) = backdrop_region(corner(q), corner(q + 1), corner(q + 3), sc.x0, sc.y0, sc.x1, sc.y1, tw, th) {
                // what the pass draws into, for the copy to read and go on with
                let (pass_img, pass_fb, pass_kind, pass_load) = if self.cur_ti < 0 {
                    (Some(screen.img), Some(screen.fb), screen.pass, screen.pass_load)
                } else {
                    let t = c.targets[self.cur_ti as usize];
                    (t.t.img, t.fb, VkPass::Layer, VkPass::LayerLoad)
                };
                // the copy, grown to hold the region
                if c.backdrop.is_none_or(|b| b.1 < br.w || b.2 < br.h)
                    && let Some(g) = c.gpu.as_mut()
                {
                    if let Some((old, _, _)) = c.backdrop.take() {
                        g.free_image(old);
                    }
                    let (bw, bh) = ((br.w.max(1) + 63) & !63, (br.h.max(1) + 63) & !63);
                    c.backdrop = g.create_image(bw, bh, ImageUse::Backdrop).map(|img| (img, bw, bh));
                    c.backdrop_fresh = true;
                }
                let set = c.gpu.as_mut().and_then(|g| g.alloc_set());
                if let (Some((bimg, bw, bh)), Some(from), Some(fb), Some(set)) = (c.backdrop, pass_img, pass_fb, set) {
                    end_pass(c);
                    let fresh = c.backdrop_fresh;
                    if let Some(g) = c.gpu.as_mut() {
                        g.record_backdrop_copy(from, pass_kind, bimg, fresh, br.x, br.y, br.w, br.h);
                    }
                    c.backdrop_fresh = false;
                    begin_pass(c, rec, fb, pass_load, TRANSPARENT);
                    set_scissor(c, rec, sc);
                    let timg = tex_at(c, tx).img;
                    if let (Some(g), Some(timg)) = (c.gpu.as_mut(), timg) {
                        g.fill_set(set, timg, Smp::Linear, ubo, UBO_ALIGN as u64);
                        g.write_set_image(set, 3, bimg);
                    }
                    let bvp = backdrop_params(cmd.blend, corner(q), corner(q + 1), corner(q + 3), &br, bw, bh, false);
                    let off = ubo_block(c, &frag_block(None, 0, 0, 0.0, 0.0, true, Some(&bvp)));
                    use_pipe(c, rec, Some(bp));
                    bind_frame_set(c, rec, set, off, off_v);
                    if let Some(g) = c.gpu.as_mut() {
                        g.draw_indexed(cmd.elem_count, first);
                        g.free_set(set); // this frame's: rewritten once it is done
                    }
                    use_pipe(c, rec, main_on);
                    return;
                }
                if let (Some(g), Some(set)) = (c.gpu.as_mut(), set) {
                    g.free_set(set);
                }
            }
        }

        // a shader variant: its own pipeline and block for this one command
        let vpipe = if cmd.variant != Variant::None { variant_pipe(c, cmd.variant) } else { None };
        if let Some(vpipe) = vpipe {
            let vparams = if cmd.vparams >= 0 { dl.variant_params().get(cmd.vparams as usize) } else { None };
            let fv = frag_block(None, 0, 0, 0.0, 0.0, premul, vparams);
            // In a layer with a stencil the pass is the stencil pass: the variant's
            // program through a pipeline made for that pass and the command's stencil
            // mode. (Its own pipelines are the layer pass's, and binding one here was not
            // valid.)
            if stencil_ok {
                let vfrag = pipe_of(c, vpipe).frag;
                let Some(spipe) = stencil_pipe(c, cmd.stencil, vfrag) else { return };
                use_pipe(c, rec, Some(spipe));
            } else {
                let pid = pipe_for(c, vpipe, cmd.blend);
                use_pipe(c, rec, pid);
            }
            // its second texture: the layer tagged tex1 at binding 3 of a set of this
            // frame's; white where there is none
            let set1 = if cmd.tex1.is_some() { c.gpu.as_mut().and_then(|g| g.alloc_set()) } else { None };
            if let Some(set1) = set1 {
                let sp1 = dl.pass_of(cmd.tex1);
                let ti = if sp1 > 0 { made.get(sp1 as usize).copied().unwrap_or(-1) } else { -1 };
                let v1 = if ti >= 0 { c.targets[ti as usize].t.img } else { c.white.img };
                let timg = tex_at(c, tx).img;
                let smp = match cmd.sampler {
                    Sampler::Linear => Smp::Linear,
                    Sampler::Nearest => Smp::Nearest,
                    _ => Smp::Mipmap,
                };
                if let (Some(g), Some(timg), Some(v1)) = (c.gpu.as_mut(), timg, v1) {
                    g.fill_set(set1, timg, smp, ubo, UBO_ALIGN as u64);
                    g.write_set_image(set1, 3, v1);
                }
                let off = ubo_block(c, &fv);
                bind_frame_set(c, rec, set1, off, off_v);
            } else {
                let off = ubo_block(c, &fv);
                bind_tex(c, rec, tx, off, off_v, cmd.sampler);
            }
            if let Some(g) = c.gpu.as_mut() {
                g.draw_indexed(cmd.elem_count, first);
                if let Some(set1) = set1 {
                    g.free_set(set1);
                }
            }
            if !stencil_ok {
                use_pipe(c, rec, main_on);
            }
            return;
        }
        bind_tex(c, rec, tx, if premul { self.off_f1 } else { self.off_f0 }, off_v, cmd.sampler);
        // in a layer with a stencil, everything is the main program through the stencil
        // pass's pipelines: what the fill's three steps are drawn with
        if stencil_ok {
            let Some(spipe) = stencil_pipe(c, cmd.stencil, self.main_frag) else { return };
            use_pipe(c, rec, Some(spipe));
            if let Some(g) = c.gpu.as_mut() {
                g.draw_indexed(cmd.elem_count, first);
            }
            return;
        }
        // layer.blendMode: a pipeline with that blend state for this one command
        let blended = cmd.blend != BlendMode::Normal && !blend_needs_shader(cmd.blend);
        if blended {
            let pid = pipe_for(c, self.main, cmd.blend);
            use_pipe(c, rec, pid);
        }
        if let Some(g) = c.gpu.as_mut() {
            g.draw_indexed(cmd.elem_count, first);
        }
        if blended {
            use_pipe(c, rec, main_on);
        }
    }

    fn end_pass(&mut self, _ps: &Pass) {
        end_pass(self.c);
    }

    fn fx_begin(&mut self, fx: &EffectParams, si: i32) -> Option<(i32, i32)> {
        let c = &mut *self.c;
        let pr = if fx.kind == EffectKind::Custom { custom_pipe(c, self.dl.shader(fx.program)) } else { effect_pipe(c, fx.kind) }?;
        (self.pr_off, self.pr_frag) = (pipe_of(c, pr).blend_off, pipe_of(c, pr).frag);
        let t = &c.targets[si as usize].t;
        Some((t.w, t.h))
    }

    fn fx_blur_ready(&mut self) -> bool {
        let c = &mut *self.c;
        match effect_pipe(c, EffectKind::Blur) {
            Some(blur) => {
                self.blur_off = pipe_of(c, blur).blend_off;
                true
            }
            None => false,
        }
    }

    fn fx_blur_pass(&mut self, bp: &BlurPass) {
        self.fx_into(bp.to, self.blur_off, bp.from, &frag_block(Some(&bp.fx), bp.w, bp.h, bp.step_x, bp.step_y, false, None));
        end_pass(self.c);
    }

    fn fx_shadow(&mut self, fx: &EffectParams, out: i32, down: i32, si: i32, tw: i32, th: i32) {
        // the shadow from the blurred alpha, then the layer itself over it (premultiplied
        // onto premultiplied)
        self.fx_into(out, self.pr_off, down, &frag_block(Some(fx), tw, th, 0.0, 0.0, false, None));
        let c = &mut *self.c;
        if let Some(main) = effect_pipe(c, EffectKind::None) {
            let on = pipe_of(c, main).blend_on;
            use_pipe(c, &mut self.rec, on);
            let of = ubo_block(c, &frag_block(None, 0, 0, 0.0, 0.0, true, None));
            let ov = ubo_block(c, bytes_of(&ortho(0.0, 0.0, tw as f32, th as f32)[..]));
            bind_tex(c, &mut self.rec, TexAt::Target(si as usize), of, ov, Sampler::Linear);
            draw_fx_quad(c, tw, th);
        }
        end_pass(c);
    }

    fn fx_filter(&mut self, fx: &EffectParams, out: i32, si: i32, tw: i32, th: i32, made: &[i32]) {
        let (dl, ubo, pr_off, pr_frag) = (self.dl, self.ubo, self.pr_off, self.pr_frag);
        let ce = if fx.kind == EffectKind::Custom && fx.custom >= 0 { dl.customs().get(fx.custom as usize) } else { None };
        let fb = if fx.kind == EffectKind::Custom { custom_block(ce) } else { frag_block(Some(fx), tw, th, 0.0, 0.0, false, None) };
        let c = &mut *self.c;
        // a vertex stage over a mesh: its pipeline, made from its SPIR-V with the fragment's
        let mut vs_pipe = None;
        if let (Some(ce), Some(frag)) = (ce, pr_frag)
            && ce.vertex >= 0
            && let (Some(vtext), Some(ftext)) = (dl.shader(ce.vertex), dl.shader(fx.program))
        {
            let vkey = format!("{vtext}\u{1}{ftext}");
            match c.vs_pipes.iter().find(|p| p.key == vkey) {
                Some(p) => vs_pipe = p.pipe,
                None => {
                    let words = c.customs.iter().find(|s| s.glsl == vtext && !s.words.is_empty()).map(|s| s.words);
                    let vs = words.and_then(|w| c.gpu.as_mut().and_then(|g| g.create_module(w)));
                    vs_pipe = vs.and_then(|vs| make_pipeline(c, frag, false, BlendMode::Normal, Some(vs), None));
                    c.vs_pipes.push(VsPipe { key: vkey, pipe: vs_pipe });
                }
            }
        }
        let extras = vs_pipe.is_some() || ce.is_some_and(|ce| ce.tex.iter().any(|&t| t != 0) || ce.key.iter().any(|k| k.is_some()));
        let set = if extras { c.gpu.as_mut().and_then(|g| g.alloc_set()) } else { None };
        if let (Some(set), Some(ce)) = (set, ce) {
            // A ShaderEffect's own textures at bindings 3..5 of a set of this frame's: an
            // Image's picture, or the layer its item was drawn into; white where none.
            let mut views = [c.white.img; 3];
            for k in 0..3 {
                if let Some(t) = tex_of(c, ce.tex[k]) {
                    views[k] = t.img;
                } else if ce.key[k].is_some() {
                    let sp1 = dl.pass_of(ce.key[k]);
                    let ti = if sp1 > 0 { made.get(sp1 as usize).copied().unwrap_or(-1) } else { -1 };
                    if ti >= 0 {
                        views[k] = c.targets[ti as usize].t.img;
                    }
                }
            }
            let (src_img, t) = (c.targets[si as usize].t.img, c.targets[out as usize]);
            if let (Some(g), Some(src_img)) = (c.gpu.as_mut(), src_img) {
                g.fill_set(set, src_img, Smp::Linear, ubo, UBO_ALIGN as u64);
                for (k, v) in views.into_iter().enumerate() {
                    if let Some(v) = v {
                        g.write_set_image(set, 3 + k as u32, v);
                    }
                }
            }
            let (w, h) = (t.t.w, t.t.h);
            let mut m = ortho(0.0, 0.0, w as f32, h as f32);
            if let Some(tfb) = t.fb {
                begin_pass(c, &mut self.rec, tfb, VkPass::Layer, TRANSPARENT);
            }
            use_pipe(c, &mut self.rec, vs_pipe.or(pr_off));
            if vs_pipe.is_some() {
                // the vertex block: { mat4 dil_Matrix; vec4 dil_u0..3; float dil_Opacity; }
                // (144 bytes), and the mesh, in a buffer let go after the frame's fence
                let mut vb = [0u8; 144];
                scale_columns_dp(&mut m, ce.dp);
                vb[..64].copy_from_slice(bytes_of(&m[..]));
                vb[64..128].copy_from_slice(bytes_of(&ce.u[..]));
                vb[128..132].copy_from_slice(&1.0f32.to_ne_bytes());
                let (of, ov) = (ubo_block(c, &fb), ubo_block(c, &vb));
                bind_frame_set(c, &mut self.rec, set, of, ov);
                let mut mesh = Vec::new();
                effect_mesh(ce, w, h, &mut mesh);
                let dv: Vec<DrawVert> = mesh.as_chunks::<4>().0.iter().map(|q| fx_vert(q[0], q[1], q[2], q[3])).collect();
                if let Some(g) = c.gpu.as_mut()
                    && let Some(mb) = g.create_buffer(size_of_val(&dv[..]) as u64, BufUse::Vertex)
                {
                    g.write_buffer(mb, 0, bytes_of(&dv[..]));
                    g.bind_vertex_buffer(mb, 0);
                    g.draw(dv.len() as u32);
                    g.free_buffer(mb);
                }
            } else {
                let (of, ov) = (ubo_block(c, &fb), ubo_block(c, bytes_of(&m[..])));
                bind_frame_set(c, &mut self.rec, set, of, ov);
                draw_fx_quad(c, w, h);
            }
            if let Some(g) = c.gpu.as_mut() {
                g.free_set(set);
            }
        } else {
            self.fx_into(out, pr_off, si, &fb);
        }
        end_pass(self.c);
    }

    /// Every pass of an effect is a render pass of its own, ended as it is drawn.
    fn fx_end(&mut self) {}

    /// layer.mipmap: the finished texture copied into one with a mip chain, made by blits.
    /// Outside any render pass.
    fn mipmap(&mut self, ti: i32) -> i32 {
        let c = &mut *self.c;
        end_pass(c);
        let src = c.targets[ti as usize].t;
        let dst = take_target(c, src.w, src.h, true);
        if dst < 0 {
            return -1;
        }
        if let (Some(g), Some(from), Some(to)) = (c.gpu.as_mut(), src.img, c.targets[dst as usize].t.img) {
            g.record_mip_copy(from, to);
        }
        dst
    }

    fn keep(&mut self, pi: usize, key: u64, target: i32) {
        self.c.cache[pi].key = key;
        self.c.cache[pi].target = target;
        self.c.targets[target as usize].held = true;
    }

    fn trim(&mut self) {
        trim_targets(self.c);
    }
}

/// Everything render() and render_to_rgba() share: records the draw list into the current
/// command buffer, the depth-0 pass going into `screen`. The order of a frame is
/// shared::draw_passes(); what a target, a pass and a draw call are in Vulkan is VkFrame.
fn draw_list(c: &mut Ctx, dl: &DrawList, screen: &Screen) {
    c.stats = FrameStats::default();
    let Some(slot) = c.gpu.as_ref().map(|g| g.slot()) else { return };
    let Some(ubo) = c.ubo else { return };

    // the frame's vertices and indices, once
    let (vtx, idx) = (dl.vertices(), dl.indices());
    let (vb, ib) = (size_of_val(vtx) as u64, size_of_val(idx) as u64);
    {
        let Some(g) = c.gpu.as_mut() else { return };
        // a larger frame than the buffers hold: new ones (the old go once nothing uses them)
        for (buf, used, need, usage) in [(&mut c.vbuf[slot], &mut c.vtx_used, vb, BufUse::Vertex), (&mut c.ibuf[slot], &mut c.idx_used, ib, BufUse::Index)] {
            if buf.is_none_or(|b| *used + need > g.buffer_size(b)) {
                if let Some(old) = buf.take() {
                    g.free_buffer(old);
                }
                *buf = g.create_buffer((need * 2).max(1 << 20), usage);
                *used = 0;
            }
        }
    }
    let (Some(vbuf), Some(ibuf)) = (c.vbuf[slot], c.ibuf[slot]) else { return };
    let (vtx_at, idx_at) = (c.vtx_used, c.idx_used);
    if let Some(g) = c.gpu.as_mut() {
        g.write_buffer(vbuf, vtx_at, bytes_of(vtx));
        g.write_buffer(ibuf, idx_at, bytes_of(idx));
    }
    c.vtx_used += vb;
    c.idx_used += ib;

    shared::pool_release(&mut c.targets);
    let mut frame = VkFrame {
        c,
        dl,
        screen,
        rec: Recorder::default(),
        ubo,
        vbuf,
        ibuf,
        vtx_at,
        // (indices are 32-bit: where this list's begin, counted in them)
        first_index: (idx_at / 4) as u32,
        proj: [0.0; 16],
        main: Which::Effect(0),
        main_on: None,
        main_frag: None,
        cur_ti: -1,
        off_f0: 0,
        off_f1: 0,
        off_v: 0,
        pr_off: None,
        pr_frag: None,
        blur_off: None,
    };
    shared::draw_passes(dl, screen.w, screen.h, &mut frame);
}

/// Starts a recording: waits for the frame before last, and opens the command buffer.
fn begin_recording(c: &mut Ctx) -> bool {
    let Some(g) = c.gpu.as_mut() else { return false };
    if !g.begin_recording() {
        report(g);
        return false;
    }
    let slot = g.slot() as u32;
    c.ubo_cursor = slot * UBO_BLOCKS;
    c.ubo_end = c.ubo_cursor + UBO_BLOCKS;
    c.ubo_frame = c.ubo_frame.wrapping_add(1); // what the last frame wrote is not this one's
    c.fx_cursor = slot * FX_QUADS;
    c.vtx_used = 0;
    c.idx_used = 0;
    c.fx_end = c.fx_cursor + FX_QUADS;
    true
}

/// Begins a windowed frame: the swapchain made (again) when it does not fit, an image
/// acquired, the queued uploads recorded. False when there is nothing to draw into this time.
pub fn frame_begin(w: i32, h: i32, r: f32, g_: f32, b: f32, a: f32) -> bool {
    // The atlas's pending rows first, while no frame is open: queued, they go into the head
    // of this frame's command buffer with every other upload. Left to render(), they came
    // with the frame already recording, and each was a submit and a wait of its own.
    run_before_render();
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready && !init_ctx(c) {
            return false;
        }
        if !c.gpu.as_ref().is_some_and(|g| g.has_surface()) {
            return false; // not a windowed Vulkan: the host should not have asked
        }
        if c.loss_requested {
            c.loss_requested = false;
            rdil_core::log::info("rdil", "vulkan: simulating a lost device");
            lost_ctx(c); // (the layer lets what the device runs finish first)
            return false; // the next call builds it all again
        }
        let Some(g) = c.gpu.as_mut() else { return false };
        if !g.swap_fits(w, h) {
            let made = g.make_swapchain(w, h);
            if !made {
                report(g);
                return false;
            }
        }
        if !begin_recording(c) {
            lost_ctx(c);
            return false;
        }
        // the previous submit has finished: its acquire semaphore is free to be waited on again
        for attempt in 0..2 {
            let Some(g) = c.gpu.as_mut() else { return false };
            match g.acquire() {
                Outcome::Done | Outcome::Suboptimal => break,
                Outcome::OutOfDate if attempt == 0 => {
                    g.abandon_recording();
                    if !g.make_swapchain(w, h) || !begin_recording(c) {
                        return false;
                    }
                }
                Outcome::Lost => {
                    lost_ctx(c);
                    return false;
                }
                _ => {
                    g.abandon_recording();
                    return false; // a timeout or a window that is going: skip this frame
                }
            }
        }
        // the frame's command buffer is final: the queued texture uploads go in first, so
        // everything it draws sees them
        record_pending_uploads(c);
        c.clear = [r, g_, b, a];
        c.frame_open = true;
        c.submitted = false;
        c.drawn = false;
        true
    })
}

/// The frame into the retained target -- only the damage when draw_shared().partial says
/// and the target holds last frame -- then copied whole to the swapchain image, which is
/// left as presenting wants it.
fn render_retained(c: &mut Ctx, dl: &DrawList) -> bool {
    let Some((w, h, can_dst)) = c.gpu.as_ref().map(|g| (g.swap_size().0, g.swap_size().1, g.swap_can_dst())) else { return false };
    if !c.retain_on || !can_dst || !ensure_retained(c, w, h) {
        return false;
    }
    let Some((img, fb, _, _)) = c.retain else { return false };
    let sh = draw_shared();
    let partial = sh.partial && c.retain_valid;
    let mut s = Screen { fb, pass: VkPass::Xfer, img, pass_load: VkPass::XferLoad, w, h, clear: c.clear, partial: false, damage: (0, 0, 0, 0) };
    if partial {
        // loaded, not cleared: what the last frame left it as, back to an attachment
        if let Some(g) = c.gpu.as_mut() {
            g.record_reopen_xfer(img);
        }
        s.pass = VkPass::XferLoad;
        s.partial = true;
        let (x0, y0) = (f2i(sh.damage.x0.floor()).max(0), f2i(sh.damage.y0.floor()).max(0));
        let (x1, y1) = (f2i(sh.damage.x1.ceil()).min(w), f2i(sh.damage.y1.ceil()).min(h));
        s.damage = (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
    }
    if dl.indices().is_empty() {
        let mut rec = Recorder::default();
        begin_pass(c, &mut rec, s.fb, s.pass, s.clear);
        clear_damage(c, &s); // nothing drawn is still a frame: the damage has gone
        end_pass(c);
    } else {
        draw_list(c, dl, &s);
    }
    // the whole of it to the image presented
    if let Some(g) = c.gpu.as_mut() {
        g.record_copy_to_swap(img);
    }
    c.retain_valid = true;
    c.present_partial = (partial && s.damage.2 > 0 && s.damage.3 > 0).then_some((s.damage.0, s.damage.1, s.damage.2 as u32, s.damage.3 as u32));
    true
}

/// Whether the frame is drawn into a target that keeps it (partial redraw needs one).
pub fn set_retained(on: bool) {
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        c.retain_on = on;
        if !on && c.ready {
            free_retained(c);
        }
    });
}

/// 1 when the retained target holds the frame drawn last, else 0.
pub fn retained_age() -> i32 {
    V.with(|c| {
        let c = c.borrow();
        (c.retain_on && c.retain_valid && c.gpu.as_ref().is_some_and(|g| g.swap_can_dst())) as i32
    })
}

/// Draws into the swapchain image frame_begin() acquired; a second list of the same frame
/// goes over the first, as OpenGL's and Direct3D's do (not with retained drawing).
pub fn render(dl: &DrawList, fb_w: i32, fb_h: i32) {
    run_before_render(); // the atlas's pending rows
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || fb_w <= 0 || fb_h <= 0 || !c.frame_open {
            return;
        }
        c.present_partial = None;
        if render_retained(c, dl) {
            return;
        }
        let Some((img, fb, w, h)) = c.gpu.as_ref().and_then(|g| g.swap_target().map(|t| (t.0, t.1, g.swap_size().0, g.swap_size().1))) else { return };
        if dl.indices().is_empty() {
            // nothing to draw: still clear the image, which is what the frame is
            let mut rec = Recorder::default();
            if !std::mem::replace(&mut c.drawn, true) {
                begin_pass(c, &mut rec, fb, VkPass::Present, c.clear);
                end_pass(c);
            }
            return;
        }
        let mut s = Screen { fb, pass: VkPass::Present, img, pass_load: VkPass::PresentLoad, w, h, clear: c.clear, partial: false, damage: (0, 0, 0, 0) };
        if std::mem::replace(&mut c.drawn, true) && c.gpu.as_mut().is_some_and(|g| g.record_reopen_swap()) {
            s.pass = VkPass::PresentLoad;
        }
        draw_list(c, dl, &s);
    });
}

/// Shows the frame. False when it was not shown: the device lost (everything is rebuilt by
/// the next frame_begin()), or the swapchain no longer the surface's (the next
/// frame_begin() makes another, and the host draws the frame again rather than count this
/// one as on the screen).
pub fn frame_end() -> bool {
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || !c.frame_open {
            return false;
        }
        c.frame_open = false;
        if c.loss_requested {
            // what a driver reset does to the app: the submit reports the device gone
            c.loss_requested = false;
            if let Some(g) = c.gpu.as_mut() {
                g.abandon_recording();
            }
            rdil_core::log::info("rdil", "vulkan: simulating a lost device");
            lost_ctx(c);
            return false;
        }
        let Some(g) = c.gpu.as_mut() else { return false };
        if !c.submitted && g.submit(true) != Outcome::Done {
            report(g);
            lost_ctx(c);
            return false;
        }
        if let Some(hook) = c.before_present {
            hook();
        }
        let Some(g) = c.gpu.as_mut() else { return false };
        match g.present(c.present_partial) {
            Outcome::Lost => {
                lost_ctx(c);
                false
            }
            Outcome::Done | Outcome::Suboptimal => true,
            Outcome::OutOfDate | Outcome::Failed => false,
        }
    })
}

use shared::unpack_px;

/// The finished frame, read back before it is presented: the copy is recorded after the
/// draw, the frame is submitted and waited for, and frame_end() then only presents.
pub fn frame_read_rgb(_fb_h: i32, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || !c.frame_open || w <= 0 || h <= 0 {
            return None;
        }
        let g = c.gpu.as_mut()?;
        let (sw, sh) = g.swap_size();
        if x < 0 || y < 0 || x + w > sw || y + h > sh {
            return None;
        }
        let bytes = w as usize * h as usize * 4;
        let stage = g.create_buffer(bytes as u64, BufUse::ReadBack)?;
        g.end_pass();
        if !g.record_read_swap(stage, x, y, w, h) || g.submit(true) != Outcome::Done {
            report(g);
            g.free_buffer(stage);
            return None;
        }
        c.submitted = true;
        g.wait_frame();
        let mut px = vec![0u8; bytes];
        g.read_buffer(stage, &mut px);
        let mut rgb = vec![0u8; w as usize * h as usize * 3];
        unpack_px(&px, g.color_is_bgra(), &mut rgb, true, false);
        g.free_buffer(stage);
        Some(rgb)
    })
}

/// Draws `dl` into a w x h image of its own and reads it back: `rgba` gets w * h * 4
/// bytes, rows top to bottom, straight (not premultiplied) alpha.
pub fn render_to_rgba(dl: &DrawList, w: i32, h: i32, rgba: &mut Vec<u8>) -> bool {
    run_before_render(); // the atlas's pending rows
    rgba.clear();
    V.with(|c| {
        let c = &mut *c.borrow_mut();
        if !c.ready || w <= 0 || h <= 0 {
            return false;
        }
        let Some(g) = c.gpu.as_mut() else { return false };
        if w as u32 > g.max_image_dimension() || h as u32 > g.max_image_dimension() {
            return false;
        }
        if c.frame_open {
            return false; // a windowed frame is being recorded: not now
        }

        // an image of its own, drawn as the "screen" and copied to a buffer
        let bytes = w as usize * h as usize * 4;
        let img = g.create_image(w, h, ImageUse::Screen);
        let fb = img.and_then(|img| g.create_framebuffer(VkPass::Xfer, img, None));
        let out = fb.and_then(|_| g.create_buffer(bytes as u64, BufUse::ReadBack));
        let mut good = false;
        if let (Some(img), Some(fb), Some(out)) = (img, fb, out)
            && begin_recording(c)
        {
            record_pending_uploads(c);
            let s = Screen { fb, pass: VkPass::Xfer, img, pass_load: VkPass::XferLoad, w, h, clear: [0.0; 4], partial: false, damage: (0, 0, 0, 0) };
            if dl.indices().is_empty() {
                let mut rec = Recorder::default();
                begin_pass(c, &mut rec, fb, VkPass::Xfer, s.clear);
                end_pass(c);
            } else {
                // the real screen's cached layers are set aside meanwhile, so its next
                // frame finds them again rather than this list's
                shared::cache_set_aside(&mut c.cache, &mut c.cache_aside);
                draw_list(c, dl, &s);
                shared::cache_restore(&mut c.targets, &mut c.cache, &mut c.cache_aside);
            }
            if let Some(g) = c.gpu.as_mut() {
                g.end_pass();
                g.record_read_back(img, out, 0, 0, w, h);
                good = g.submit(false) == Outcome::Done;
                if good {
                    g.wait_frame();
                    let mut px = vec![0u8; bytes];
                    g.read_buffer(out, &mut px);
                    rgba.resize(bytes, 0);
                    unpack_px(&px, g.color_is_bgra(), rgba, false, true);
                } else {
                    report(g);
                    g.queue_wait_idle();
                }
            }
        }
        if let Some(g) = c.gpu.as_mut() {
            if !good {
                report(g);
            }
            if let Some(out) = out {
                g.free_buffer(out);
            }
            if let Some(fb) = fb {
                g.free_framebuffer(fb);
            }
            if let Some(img) = img {
                g.free_image(img);
            }
        }
        good
    })
}
