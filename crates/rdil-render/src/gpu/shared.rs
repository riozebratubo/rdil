//! What every gpu backend does the same way (DIL's dil_backend_shared.h).
//!
//! OpenGL, Direct3D 11 and Vulkan each draw a DrawList with the same loop: the passes
//! deepest first, each command clipped to a scissor in its target's pixels, the layers'
//! effects run on the way back, the layers' textures kept in a pool between frames. The
//! parts of that with no graphics call in them were written out in every backend, and a
//! fix to one (the scissor's outward rounding, the blur's halving chain, a pool that
//! shrinks back) had to be made again in each. They are here once; a backend supplies only
//! what touches its API, as a [`Frame`].
//!
//! Nothing here is part of rdil's public API: the backends alone use it (`gl.rs`,
//! `d3d11.rs`, `vulkan.rs`). Metal keeps its own loop until it can be built and run.
#![allow(dead_code)] // a build with one backend uses a part of it

use super::FrameStats;
use crate::draw::{BLUR_REACH, CachedLayerSlot, ClipRect, DrawCmd, DrawList, DrawPass, EffectKind, EffectParams, HeldTarget, LayerPlan, StencilMode, Vec2, f2i, give_layer_plan, take_layer_plan};

// ---- the layers' targets: a pool handed out by size ----

/// No backend makes a layer texture past this on a side: a layer larger than this is a
/// mistake somewhere, and the memory is real.
pub const MAX_TARGET_SIDE: i32 = 4096;

/// A target nothing has held or used for this many frames is let go (a second at 60 Hz): a
/// pool that grew for an animation shrinks back once it stops, and a blur that changes now
/// and then does not make its scratch textures again every time.
pub const TARGET_IDLE_FRAMES: i32 = 60;

/// What the pool needs of a backend's target, which is otherwise its own (a texture and a
/// framebuffer, three COM pointers, an image and its views).
pub trait Pooled: HeldTarget {
    /// taken by a pass this frame; holds a cached layer between frames; frames since it
    /// was last either
    fn pool(&mut self) -> (&mut bool, &mut bool, &mut i32);
}

/// `impl Pooled` for a target with `busy`, `held` and `idle` fields.
macro_rules! pooled {
    ($t:ty) => {
        impl $crate::gpu::shared::Pooled for $t {
            fn pool(&mut self) -> (&mut bool, &mut bool, &mut i32) {
                (&mut self.busy, &mut self.held, &mut self.idle)
            }
        }
    };
}
pub(crate) use pooled;

/// The size a target of w x h is made at. None: there is nothing to make.
pub fn target_size(w: i32, h: i32) -> Option<(i32, i32)> {
    (w > 0 && h > 0).then(|| (w.min(MAX_TARGET_SIDE), h.min(MAX_TARGET_SIDE)))
}

/// A free target `same` says is the one wanted (its size, whether it has a mip chain),
/// taken; -1 when the backend has to make one. An index rather than a reference: taking
/// another can grow the vector and move everything.
pub fn pool_take<T: Pooled>(targets: &mut [T], same: impl Fn(&T) -> bool) -> i32 {
    for (i, t) in targets.iter_mut().enumerate() {
        let free = {
            let (busy, held, _) = t.pool();
            !*busy && !*held
        };
        if free && same(t) {
            let (busy, _, idle) = t.pool();
            *busy = true;
            *idle = 0;
            return i as i32;
        }
    }
    -1
}

/// The start of a frame: nothing is taken yet.
pub fn pool_release<T: Pooled>(targets: &mut [T]) {
    for t in targets {
        *t.pool().0 = false;
    }
}

/// The end of a frame: the targets idle too long go (`drop` lets go of what the backend
/// made for one), and the caches that name targets by index follow the ones that stay.
/// `aside` is the screen's cache while an off-screen render has its own in `cache`
/// ([`cache_set_aside`]); empty otherwise.
pub fn pool_trim<T: Pooled>(targets: &mut Vec<T>, cache: &mut [CachedLayerSlot], aside: &mut [CachedLayerSlot], mut drop: impl FnMut(&mut T)) {
    let mut remap = vec![-1i32; targets.len()];
    let mut kept = 0usize;
    for i in 0..targets.len() {
        let gone = {
            let (busy, held, idle) = targets[i].pool();
            if *held || *busy {
                *idle = 0;
            } else {
                *idle += 1;
            }
            *idle > TARGET_IDLE_FRAMES
        };
        if gone {
            drop(&mut targets[i]);
            continue;
        }
        remap[i] = kept as i32;
        targets.swap(kept, i);
        kept += 1;
    }
    targets.truncate(kept);
    for c in cache.iter_mut().chain(aside.iter_mut()) {
        c.target = if c.target >= 0 { remap[c.target as usize] } else { -1 };
    }
}

/// An off-screen render (render_to_rgba: a grab, a canvas) draws another list through the
/// same loop, and that loop ends by making the list's layers the backend's cache -- so the
/// screen's next frame found none of its own layers and drew every one again. Between this
/// and [`cache_restore`] the screen's cache is set aside, its targets still held.
pub fn cache_set_aside(cache: &mut Vec<CachedLayerSlot>, aside: &mut Vec<CachedLayerSlot>) {
    std::mem::swap(cache, aside);
    cache.clear();
}

/// ...and what the off-screen list cached is let go: the screen's cache is the backend's again.
pub fn cache_restore<T: Pooled>(targets: &mut [T], cache: &mut Vec<CachedLayerSlot>, aside: &mut Vec<CachedLayerSlot>) {
    for s in cache.iter() {
        if let Some(t) = targets.get_mut(s.target as usize).filter(|_| s.target >= 0) {
            t.set_held(false);
        }
    }
    std::mem::swap(cache, aside);
    aside.clear();
}

// ---- a command's scissor ----

/// Whole pixels of the target, rows counted from the top: [x0, x1) x [y0, y1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scissor {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Scissor {
    pub fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> i32 {
        self.y1 - self.y0
    }
}

/// How a pass's coordinates become its target's pixels: the screen's are its pixels
/// already; a layer's are moved to its box's corner and, when the layer has a texture size
/// of its own (layer.textureSize), scaled to fill it.
#[derive(Clone, Copy, Debug)]
pub struct PassSpace {
    /// the box's corner
    pub ox: f32,
    pub oy: f32,
    /// box pixels to target pixels
    pub kx: f32,
    pub ky: f32,
    /// the target's size
    pub tw: i32,
    pub th: i32,
}

impl PassSpace {
    /// The screen, w x h.
    pub fn screen(w: i32, h: i32) -> PassSpace {
        PassSpace { ox: 0.0, oy: 0.0, kx: 1.0, ky: 1.0, tw: w, th: h }
    }

    /// Layer `p`, drawn into a target of tw x th.
    pub fn layer(p: &DrawPass, tw: i32, th: i32) -> PassSpace {
        let (bw, bh) = (p.box_.x1 - p.box_.x0, p.box_.y1 - p.box_.y0);
        PassSpace { ox: p.box_.x0, oy: p.box_.y0, kx: if bw > 0.0 { tw as f32 / bw } else { 1.0 }, ky: if bh > 0.0 { th as f32 / bh } else { 1.0 }, tw, th }
    }

    /// A vertex of the pass, in its target's pixels (what backdrop_region() takes).
    pub fn to_target(&self, v: Vec2) -> Vec2 {
        Vec2 { x: (v.x - self.ox) * self.kx, y: (v.y - self.oy) * self.ky }
    }
}

/// The size layer `p` is drawn at: its own texture size when it has one, its box's otherwise.
pub fn layer_draw_size(p: &DrawPass) -> (i32, i32) {
    (if p.tex_w > 0 { p.tex_w } else { f2i(p.box_.x1 - p.box_.x0 + 0.5) }, if p.tex_h > 0 { p.tex_h } else { f2i(p.box_.y1 - p.box_.y0 + 0.5) })
}

/// The scissor `clip` comes to in a pass's target, inside the target and -- `damage`: the
/// screen's commands on a partial frame -- inside what the frame redraws. None: nothing of
/// the command is drawn.
///
/// Whole pixels, rounded outward: truncating the width lost up to a pixel at the far
/// edges, which is where a hairline drawn along a clipped item's edge sits.
pub fn cmd_scissor(clip: &ClipRect, s: &PassSpace, damage: Option<&ClipRect>) -> Option<Scissor> {
    let (mut fx0, mut fx1) = (((clip.x0 - s.ox) * s.kx).floor(), ((clip.x1 - s.ox) * s.kx).ceil());
    let (mut fy0, mut fy1) = (((clip.y0 - s.oy) * s.ky).floor(), ((clip.y1 - s.oy) * s.ky).ceil());
    if let Some(d) = damage {
        fx0 = fx0.max(d.x0.floor());
        fx1 = fx1.min(d.x1.ceil());
        fy0 = fy0.max(d.y0.floor());
        fy1 = fy1.min(d.y1.ceil());
    }
    // the scissor may not leave the target (Vulkan's must not; the others lose nothing by it)
    fx0 = fx0.max(0.0);
    fy0 = fy0.max(0.0);
    fx1 = fx1.min(s.tw as f32);
    fy1 = fy1.min(s.th as f32);
    (fx1 > fx0 && fy1 > fy0).then(|| Scissor { x0: f2i(fx0), y0: f2i(fy0), x1: f2i(fx1), y1: f2i(fy1) })
}

// ---- projection and read-back ----

/// The projection of [x0, x1] x [y0, y1] onto clip space, column-major. `flip_y`: y0 to
/// -1 -- the top row of a GL texture, and Vulkan's natural way up.
pub fn ortho(x0: f32, y0: f32, x1: f32, y1: f32, flip_y: bool, z: f32) -> [f32; 16] {
    let (l, r) = (x0, x1);
    let (t, b) = if flip_y { (y1, y0) } else { (y0, y1) };
    [2.0 / (r - l), 0.0, 0.0, 0.0, 0.0, 2.0 / (t - b), 0.0, 0.0, 0.0, 0.0, z, 0.0, (r + l) / (l - r), (t + b) / (b - t), 0.0, 1.0]
}

/// The converted pixels of a read-back: BGRA or RGBA bytes into RGB or RGBA, straight
/// alpha when `unpremultiply` (everything is drawn premultiplied).
pub fn unpack_px(src: &[u8], bgra: bool, out: &mut [u8], rgb: bool, unpremultiply: bool) {
    let step = if rgb { 3 } else { 4 };
    for (s, o) in src.as_chunks::<4>().0.iter().zip(out.chunks_exact_mut(step)) {
        let (mut r, mut g, mut b, a) = (s[if bgra { 2 } else { 0 }], s[1], s[if bgra { 0 } else { 2 }], s[3]);
        if unpremultiply {
            if a == 0 {
                (r, g, b) = (0, 0, 0);
            } else if a != 255 {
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

// ---- the frame, pass by pass ----

/// One pass while it is drawn: the screen (pass 0) or a layer into a target of its own. The
/// backend's begin_screen() / begin_layer() set `stencil_ok` and, for a layer, `vw` and
/// `vh` to the target's own size; `space` and `damage` are worked out after it, by
/// [`draw_passes`].
pub struct Pass<'a> {
    pub pi: usize,
    pub pass: &'a DrawPass,
    /// the target's size, pixels
    pub vw: i32,
    pub vh: i32,
    /// the target has a stencil for stencil-then-cover fills
    pub stencil_ok: bool,
    /// the pass's coordinates to the target's pixels
    pub space: PassSpace,
    /// all of the screen that is drawn on a partial frame, or None
    pub damage: Option<ClipRect>,
}

impl Pass<'_> {
    /// The pass that is the screen's: the only one, with no layer in the app.
    #[inline(always)]
    pub fn screen(&self) -> bool {
        !DrawList::layered() || self.pi == 0
    }
}

/// One pass of a blur: target `to` (w x h), cleared and drawn whole with the blur program
/// reading target `from`, with `fx` and the step between taps.
#[derive(Clone, Copy)]
pub struct BlurPass {
    pub to: i32,
    pub from: i32,
    pub w: i32,
    pub h: i32,
    pub fx: EffectParams,
    pub step_x: f32,
    pub step_y: f32,
}

/// What a target, a pass, a draw call and an effect's pass are in one graphics API. The
/// order they come in is [`draw_passes`]'s and [`run_effect`]'s.
///
/// Every target is named by its index: taking another can move the vector they live in,
/// so nothing holds a reference across one.
pub trait Frame {
    fn stats(&mut self) -> &mut FrameStats;
    /// Last frame's texture for every layer whose key holds (`match_layers_in` over the
    /// backend's cache and targets).
    fn match_layers(&mut self, dl: &DrawList, plan: &mut LayerPlan);
    /// A target from the pool, -1: no room.
    fn take_target(&mut self, w: i32, h: i32) -> i32;
    /// Pass 0 opened (false: nothing of it is drawn).
    fn begin_screen(&mut self, ps: &mut Pass) -> bool;
    /// A layer's pass opened into target `ti`.
    fn begin_layer(&mut self, ps: &mut Pass, ti: i32) -> bool;
    /// What a partial frame draws of the screen, or None.
    fn screen_damage(&self) -> Option<ClipRect>;
    /// One command; `src` is the target of the layer it draws back, -1 for its own
    /// texture. `made`: the target each pass is in, -1 for none.
    fn draw(&mut self, ps: &Pass, cmd: &DrawCmd, sc: Scissor, src: i32, made: &[i32]);
    fn end_pass(&mut self, ps: &Pass);

    /// An effect's program found (None: there is none), the state set that every pass of
    /// it wants, and the size of target `si`.
    fn fx_begin(&mut self, fx: &EffectParams, si: i32) -> Option<(i32, i32)>;
    /// The blur's own program is there.
    fn fx_blur_ready(&mut self) -> bool;
    fn fx_blur_pass(&mut self, bp: &BlurPass);
    /// The shadow from the blurred `down` into `out`, then layer `si` over it.
    #[allow(clippy::too_many_arguments)]
    fn fx_shadow(&mut self, fx: &EffectParams, out: i32, down: i32, si: i32, tw: i32, th: i32);
    /// Any other effect, a ShaderEffect included: `si` through it into `out`.
    #[allow(clippy::too_many_arguments)]
    fn fx_filter(&mut self, fx: &EffectParams, out: i32, si: i32, tw: i32, th: i32, made: &[i32]);
    /// The state fx_begin() set, put back.
    fn fx_end(&mut self);

    /// Target `ti`'s mipmaps made: the target that has them (`ti` itself, or another), -1
    /// when it could not be done.
    fn mipmap(&mut self, ti: i32) -> i32;
    /// Pass `pi`'s layer is in `target` under `key`, to be found again next frame.
    fn keep(&mut self, pi: usize, key: u64, target: i32);
    /// The pool trimmed ([`pool_trim`]).
    fn trim(&mut self);
}

/// The blur of `fx.radius` over target `si` (tw x th), every pass of it handed to the
/// backend. The target holding the result -- half size past a few pixels of radius; drawn
/// back, the linear filter scales it up smoothly -- or -1 when the two it needs could not
/// be had.
///
/// Wider than a few pixels, a blur is run at half resolution: a quarter of the pixels and
/// half the taps, and nothing a Gaussian that wide would show. Wider still, it runs on a
/// smaller copy: the layer halved, and halved again, each step a 2 x 2 average through the
/// linear filter (a blur of radius 0 is a copy), until the blur fits its 24 taps -- down to
/// a sixteenth. The first blur pass halves once more itself.
pub fn run_blur<B: Frame + ?Sized>(be: &mut B, fx: &EffectParams, si: i32, tw: i32, th: i32) -> i32 {
    let mut want = if fx.radius >= 8.0 { 2 } else { 1 }; // under it, a half-size copy is levels off
    while want < 16 && fx.radius * BLUR_REACH / want as f32 > 24.0 {
        want *= 2;
    }
    let (mut src, mut sw, mut sh, mut got) = (si, tw, th, 1);
    while got * 2 < want {
        let (dw, dh) = ((sw + 1) / 2, (sh + 1) / 2);
        let d = be.take_target(dw, dh);
        if d < 0 {
            break;
        }
        // radius 0: a copy
        be.fx_blur_pass(&BlurPass { to: d, from: src, w: dw, h: dh, fx: EffectParams { kind: EffectKind::Blur, ..EffectParams::default() }, step_x: 0.0, step_y: 0.0 });
        (src, sw, sh) = (d, dw, dh);
        got *= 2;
    }
    let half = want > 1;
    let (bw, bh) = if half { ((sw + 1) / 2, (sh + 1) / 2) } else { (sw, sh) };
    let k = (if half { got * 2 } else { 1 }) as f32;
    let across = be.take_target(bw, bh);
    let down = if across >= 0 { be.take_target(bw, bh) } else { -1 };
    if down < 0 {
        return -1;
    }
    let b1 = EffectParams { kind: EffectKind::Blur, radius: fx.radius / k, ..*fx };
    be.fx_blur_pass(&BlurPass { to: across, from: src, w: bw, h: bh, fx: b1, step_x: (if half { 2.0 } else { 1.0 }) / sw as f32, step_y: 0.0 });
    be.fx_blur_pass(&BlurPass { to: down, from: across, w: bw, h: bh, fx: b1, step_x: 0.0, step_y: 1.0 / bh as f32 });
    down
}

/// The effect a layer goes through before it is drawn back: `si` is the target it was
/// drawn into, the answer the one that holds it afterwards. None: it could not be done (no
/// program, no room), and the layer is drawn back as it was. Which passes an effect is
/// made of is here, once; what a pass is is the backend's.
pub fn run_effect<B: Frame + ?Sized>(be: &mut B, fx: &EffectParams, si: i32, made: &[i32]) -> Option<i32> {
    let (tw, th) = be.fx_begin(fx, si)?;
    let mut result = None;
    if fx.kind == EffectKind::Blur || fx.kind == EffectKind::Shadow {
        let down = if be.fx_blur_ready() { run_blur(be, fx, si, tw, th) } else { -1 };
        if down >= 0 && fx.kind == EffectKind::Blur {
            // drawn back as it is: the linear filter scales a half-size blur up
            result = Some(down);
        } else if down >= 0 {
            // the shadow, full size, from the blurred alpha; then the layer itself over
            // it, premultiplied onto premultiplied
            let out = be.take_target(tw, th);
            if out >= 0 {
                be.fx_shadow(fx, out, down, si, tw, th);
                result = Some(out);
            }
        }
    } else {
        let out = be.take_target(tw, th);
        if out >= 0 {
            be.fx_filter(fx, out, si, tw, th, made);
            result = Some(out);
        }
    }
    be.fx_end();
    result
}

/// Draws `dl`: every backend's frame, which used to be the same three hundred lines in
/// each of them with the graphics calls swapped. The order is here --
///
///   - last frame's texture for every layer whose key holds;
///   - level by level, deepest first, since a layer has to be drawn before the command
///     that draws it back, which is in the pass above it: each pass's commands, skipping
///     what cannot be drawn and with the scissor worked out; then the effects on the
///     layers just finished; then their mipmaps;
///   - what was drawn kept for the next frame, and the pool trimmed
///
/// -- and the backend `be` is what a target, a pass and a draw call are.
pub fn draw_passes<B: Frame + ?Sized>(dl: &DrawList, fb_w: i32, fb_h: i32, be: &mut B) {
    let passes = dl.passes();
    let cmds = dl.commands();
    // (without a layer in the app the rest of this is not in it: DrawList::layered)
    let n = if DrawList::layered() { passes.len() } else { passes.len().min(1) };
    // The frame's plan (draw::LayerPlan): which commands each pass holds, what draws each
    // back and every layer's key -- worked out once, by the damage tracker when it ran,
    // and kept between frames so a frame allocates nothing.
    let mut plan = take_layer_plan(dl);
    if DrawList::layered() {
        be.match_layers(dl, &mut plan);
    }
    let LayerPlan { of_pass, back_by, key, made, hit, levels, .. } = &mut plan;

    // the depths there are, deepest first: not every number down from the deepest, which
    // is past 1000 with a detached layer
    for &level in levels.iter() {
        for pi in 0..n {
            let p = &passes[pi];
            if p.depth != level {
                continue;
            }
            if hit[pi] {
                be.stats().layers_cached += 1;
                continue; // last frame's texture is this frame's
            }
            let mut ps = Pass { pi, pass: p, vw: fb_w, vh: fb_h, stencil_ok: false, space: PassSpace::screen(fb_w, fb_h), damage: None };
            if ps.screen() {
                if !be.begin_screen(&mut ps) {
                    continue;
                }
                ps.space = PassSpace::screen(ps.vw, ps.vh);
                ps.damage = be.screen_damage();
            } else {
                be.stats().layers_drawn += 1;
                // layer.textureSize: a texture of its own size, the box drawn scaled to fill it
                (ps.vw, ps.vh) = layer_draw_size(p);
                let ti = be.take_target(ps.vw, ps.vh);
                made[pi] = ti;
                if ti < 0 {
                    continue; // out of memory; the layer simply is not drawn
                }
                if !be.begin_layer(&mut ps, ti) {
                    continue;
                }
                ps.space = PassSpace::layer(p, ps.vw, ps.vh);
            }

            // this pass's commands only: every command for every pass was passes x
            // commands a frame
            for &ci in &of_pass[pi] {
                let cmd = &cmds[ci as usize];
                if cmd.elem_count == 0 || cmd.clip.empty() {
                    continue;
                }
                // a fill by stencil and cover where there is no stencil would cover its
                // whole box: not drawn at all instead
                if cmd.stencil != StencilMode::None && !ps.stencil_ok {
                    continue;
                }
                let Some(sc) = cmd_scissor(&cmd.clip, &ps.space, ps.damage.as_ref()) else { continue };
                // A layer being drawn back: whatever effect it carries has already turned
                // its texture into what is wanted, below; here it is an ordinary textured
                // quad. One that was never drawn (no room) is left out.
                let mut src = -1;
                if DrawList::layered() && cmd.tex_pass >= 0 {
                    src = made.get(cmd.tex_pass as usize).copied().unwrap_or(-1);
                    if src < 0 {
                        continue;
                    }
                }
                be.draw(&ps, cmd, sc, src, made);
            }
            be.end_pass(&ps);
        }

        if level == 0 {
            continue;
        }

        // The effects on the layers just finished, applied before the level above draws
        // them back: each layer's own command drawing it back (back_by), not every command
        // at every level.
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
            let Some(result) = run_effect(be, &cmd.effect, si, made) else { continue };
            made[tp] = result;
            be.stats().effect_passes += 1;
        }

        // layer.mipmap: the finished texture's mipmaps, before the level above draws it
        // back. A cached one has them already.
        for pi in 1..n {
            if passes[pi].depth != level || !passes[pi].mipmap || hit[pi] || made[pi] < 0 {
                continue;
            }
            let with = be.mipmap(made[pi]);
            if with >= 0 {
                made[pi] = with;
            }
        }
    }

    // -- keep what was drawn for next frame --
    for pi in 1..n {
        if hit[pi] || made[pi] < 0 {
            continue;
        }
        be.keep(pi, key[pi], made[pi]);
    }
    give_layer_plan(plan);
    be.trim();
}
