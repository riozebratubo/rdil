//! DrawList (dil_draw.cpp): primitives, clips, transforms, layers and recordings.
//!
//! With the `soft` feature the functions that write a mesh for what was asked are
//! `items.rs`'s instead (DIL's dil_draw_items.inc), which write the item down; the
//! helpers only those meshes use are then dead here.
#![cfg_attr(feature = "soft", allow(dead_code))]

use super::*;

#[cfg(feature = "soft")]
#[path = "items.rs"]
mod items;
use std::cell::RefCell;

#[inline]
fn col_clear(c: u32) -> u32 {
    c & 0x00FF_FFFF
}
#[inline]
fn invisible(c: u32) -> bool {
    (c & 0xFF00_0000) == 0
}

/// A straight colour with alpha `a` (0..255), premultiplied.
#[inline]
pub(crate) fn premul_a(c: u32, a: u32) -> u32 {
    if a >= 255 {
        return c | 0xFF00_0000;
    }
    if a == 0 {
        return 0;
    }
    mul255(c & 0xFF, a) | (mul255((c >> 8) & 0xFF, a) << 8) | (mul255((c >> 16) & 0xFF, a) << 16) | (a << 24)
}

/// All four channels of a premultiplied colour scaled by `k` (0..1).
#[inline]
fn scale_pm(c: u32, k: f32) -> u32 {
    let m = f2u(k * 255.0 + 0.5);
    if m >= 255 {
        return c;
    }
    mul255(c & 0xFF, m) | (mul255((c >> 8) & 0xFF, m) << 8) | (mul255((c >> 16) & 0xFF, m) << 16) | (mul255(c >> 24, m) << 24)
}

#[inline]
fn normalize2(x: &mut f32, y: &mut f32) {
    let d2 = *x * *x + *y * *y;
    if d2 > 0.0 {
        let inv = 1.0 / d2.sqrt();
        *x *= inv;
        *y *= inv;
    }
}

/// The averaged corner normal lengthened by its squared length, clamped.
#[inline]
fn fix_normal2(x: &mut f32, y: &mut f32) {
    let d2 = *x * *x + *y * *y;
    if d2 > 0.000001 {
        let mut inv = 1.0 / d2;
        if inv > 100.0 {
            inv = 100.0;
        }
        *x *= inv;
        *y *= inv;
    }
}

fn same_clip(a: &ClipRect, b: &ClipRect) -> bool {
    a.x0 == b.x0 && a.y0 == b.y0 && a.x1 == b.x1 && a.y1 == b.y1
}

/// The clip a recording is painted under.
const OPEN: f32 = 1.0e9;

fn open_clip(c: &ClipRect) -> bool {
    c.x0 <= -OPEN && c.y0 <= -OPEN && c.x1 >= OPEN && c.y1 >= OPEN
}

fn segments_for(radius: f32, mut err: f32) -> i32 {
    if err > radius {
        err = radius;
    }
    let want = (PI / (1.0 - err / radius).acos()).ceil();
    if !(want < 512.0) {
        return 512;
    }
    let raw = if want > 0.0 { f2i(want) } else { 0 };
    let n = ((raw + 1) / 2) * 2; // even, so opposite sides line up
    n.clamp(4, 512)
}

/// How far out an arc's inner points go, so the polygon has the arc's area.
fn arc_push(n: i32, step: f32) -> f32 {
    if n < 2 || !(step > 1e-4) {
        return 1.0;
    }
    let q = step / step.sin();
    if n == 2 {
        return q;
    }
    let m = (n - 2) as f32;
    (-1.0 + (1.0 + m * n as f32 * q).sqrt()) / m
}

/// The same for a closed circle of chords.
fn ring_push(step: f32) -> f32 {
    if step > 1e-4 { (step / step.sin()).sqrt() } else { 1.0 }
}

const SEG_TABLE: usize = 1024; // up to 128 px, by eighths

thread_local! {
    static SEGS: RefCell<(f32, Vec<i16>)> = RefCell::new((-1.0, vec![0; SEG_TABLE]));
}

/// The inside of a convex polygon as n - 2 triangles, corner i at `first + i * stride`:
/// every other corner cut off, then every other one of what is left.
fn convex_indices(idx: &mut Vec<DrawIdx>, ring: &mut Vec<DrawIdx>, first: DrawIdx, stride: DrawIdx, n: i32) {
    if n < 3 {
        return;
    }
    if n == 3 {
        idx.extend_from_slice(&[first, first.wrapping_add(stride), first.wrapping_add(stride.wrapping_mul(2))]);
        return;
    }
    ring.clear();
    ring.extend((0..n).map(|i| first.wrapping_add(stride.wrapping_mul(i as DrawIdx))));
    let r = ring;
    let mut m = n as usize;
    while m > 3 {
        let (mut kept, mut j) = (0usize, 0usize);
        while j + 2 < m {
            idx.extend_from_slice(&[r[j], r[j + 1], r[j + 2]]);
            r[kept] = r[j];
            kept += 1;
            j += 2;
        }
        if j + 2 == m {
            // an even count: the last corner, between the last kept and the first
            idx.extend_from_slice(&[r[j], r[j + 1], r[0]]);
        }
        r[kept] = r[j];
        kept += 1;
        m = kept;
    }
    if m == 3 {
        idx.extend_from_slice(&[r[0], r[1], r[2]]);
    }
}

/// The ring of quads between two closed rails of `n` vertices.
fn ring_indices(idx: &mut Vec<DrawIdx>, inn: DrawIdx, out: DrawIdx, stride: DrawIdx, n: i32) {
    let mut i0 = n - 1;
    for i1 in 0..n {
        let in0 = inn.wrapping_add(stride.wrapping_mul(i0 as DrawIdx));
        let out0 = out.wrapping_add(stride.wrapping_mul(i0 as DrawIdx));
        let in1 = inn.wrapping_add(stride.wrapping_mul(i1 as DrawIdx));
        let out1 = out.wrapping_add(stride.wrapping_mul(i1 as DrawIdx));
        idx.extend_from_slice(&[in1, in0, out0, out0, out1, in1]);
        i0 = i1;
    }
}

fn mix_col(a: u32, b: u32, t: f32) -> u32 {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let mut out = 0u32;
    for i in 0..4 {
        let ca = ((a >> (i * 8)) & 0xFF) as f32;
        let cb = ((b >> (i * 8)) & 0xFF) as f32;
        out |= f2u(ca + (cb - ca) * t + 0.5) << (i * 8);
    }
    out
}

/// Where a point falls along the axis, 0 at `from` and 1 at `to`.
fn along(p: Vec2, from: Vec2, to: Vec2) -> f32 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        return 0.0;
    }
    ((p.x - from.x) * dx + (p.y - from.y) * dy) / len2
}

fn pm(c: u32) -> u32 {
    premul_a(c, c >> 24)
}

/// Premultiplied, and between premultiplied stops.
fn gradient_colour(g: &Gradient, t: f32) -> u32 {
    let s = g.stops;
    if s.len() == 1 || t <= s[0].at {
        return pm(s[0].col);
    }
    for i in 1..s.len() {
        if t > s[i].at {
            continue;
        }
        let (lo, hi) = (s[i - 1].at, s[i].at);
        let k = if hi > lo { (t - lo) / (hi - lo) } else { 1.0 };
        return mix_col(pm(s[i - 1].col), pm(s[i].col), k);
    }
    pm(s[s.len() - 1].col)
}

/// The colour inside the band between stops i-1 and i, from those two alone.
fn band_colour(g: &Gradient, i: usize, t: f32) -> u32 {
    let (lo, hi) = (g.stops[i - 1].at, g.stops[i].at);
    let mut k = if hi > lo { (t - lo) / (hi - lo) } else { 1.0 };
    k = if k < 0.0 {
        0.0
    } else if k > 1.0 {
        1.0
    } else {
        k
    };
    mix_col(pm(g.stops[i - 1].col), pm(g.stops[i].col), k)
}

/// Sutherland-Hodgman against one half-plane.
fn clip_half(inp: &[Vec2], out: &mut Vec<Vec2>, from: Vec2, to: Vec2, edge: f32, below: bool) {
    out.clear();
    let n = inp.len();
    if n == 0 {
        return;
    }
    let inside = |p: Vec2| {
        let t = along(p, from, to);
        if below { t <= edge } else { t >= edge }
    };
    for i in 0..n {
        let (a, b) = (inp[i], inp[(i + 1) % n]);
        let (ia, ib) = (inside(a), inside(b));
        if ia {
            out.push(a);
        }
        if ia != ib {
            let (ta, tb) = (along(a, from, to), along(b, from, to));
            let k = if tb != ta { (edge - ta) / (tb - ta) } else { 0.0 };
            out.push(Vec2::new(a.x + (b.x - a.x) * k, a.y + (b.y - a.y) * k));
        }
    }
}

/// A thin hard-edged span `lo`..`hi` in device pixels put on whole pixels.
fn whole_rows(lo: &mut f32, hi: &mut f32, keep: i32, up: bool) {
    let t = *hi - *lo;
    if !(t < 4.5) || !(t >= 0.25) {
        return;
    }
    let n = 1.0f32.max((t + 0.5).floor());
    let first = if keep < 0 {
        if up { (*lo + 0.5).floor() } else { (*lo - 0.5).ceil() }
    } else if keep > 0 {
        (if up { (*hi + 0.5).floor() } else { (*hi - 0.5).ceil() }) - n
    } else {
        ((*lo + *hi) * 0.5 - n * 0.5 - 0.5).ceil() // the n rows nearest its middle
    };
    *lo = first;
    *hi = first + n;
}

/// Which edge of a thin plain rectangle it lines up with something by, along each axis:
/// -1 its low edge, 1 its high one, 0 neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flush {
    pub x: i8,
    pub y: i8,
}

/// A recording drawn so that it can be moved in place afterwards.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReplaySpan {
    pub v0: usize,
    pub c0: usize,
    pub ncmd: usize,
    pub around: ClipRect,
}

/// The draw list.
#[derive(Debug)]
pub struct DrawList {
    vtx: Vec<DrawVert>,
    idx: Vec<DrawIdx>,
    open_vtx: usize,
    open_idx: usize,
    bad: f32,
    open: bool,
    cmds: Vec<DrawCmd>,
    serial: u64,
    sealed: bool,
    clip_stack: Vec<ClipRect>,
    tex_stack: Vec<TextureId>,
    path: Vec<Vec2>,
    passes: Vec<DrawPass>,
    pass_stack: Vec<i32>,
    layer_xf_stack: Vec<Mat2D>,
    shaders: Vec<String>,
    vparams: Vec<VariantParams>,
    customs: Vec<CustomEffect>,
    cur_blend: BlendMode,
    blend_stack: Vec<BlendMode>,
    tags: Vec<(LayerKey, i32)>,
    cur_variant: Variant,
    cur_vparams: i16,
    cur_sampler: Sampler,
    cur_stencil: StencilMode,
    xf: Mat2D,
    xf_flat: bool,
    xf_scale: f32,
    alpha: f32,
    alpha_flat: bool,
    xf_stack: Vec<Mat2D>,
    alpha_stack: Vec<f32>,
    normals: Vec<Vec2>,
    grad_poly: Vec<Vec2>,
    grad_inner: Vec<Vec2>,
    grad_outer: Vec<Vec2>,
    grad_band: Vec<Vec2>,
    grad_scratch: Vec<Vec2>,
    ring: Vec<DrawIdx>,
    // Items (`soft`): the arrays commands are runs of, and whether a primitive of
    // vertices was opened and has not written its first (items.rs, open_cmd()).
    rects: Vec<ItemRect>,
    quads: Vec<ItemQuad>,
    shapes: Vec<ItemShape>,
    points: Vec<Vec2>,
    brushes: Vec<ItemBrush>,
    stops: Vec<GradientStop>,
    uvmaps: Vec<Mat2D>,
    mesh_pending: bool,
}

impl Default for DrawList {
    fn default() -> DrawList {
        DrawList {
            vtx: Vec::new(),
            idx: Vec::new(),
            open_vtx: 0,
            open_idx: 0,
            bad: 0.0,
            open: false,
            cmds: Vec::new(),
            serial: 0,
            sealed: false,
            clip_stack: Vec::new(),
            tex_stack: Vec::new(),
            path: Vec::new(),
            passes: Vec::new(),
            pass_stack: Vec::new(),
            layer_xf_stack: Vec::new(),
            shaders: Vec::new(),
            vparams: Vec::new(),
            customs: Vec::new(),
            cur_blend: BlendMode::Normal,
            blend_stack: Vec::new(),
            tags: Vec::new(),
            cur_variant: Variant::None,
            cur_vparams: -1,
            cur_sampler: Sampler::Linear,
            cur_stencil: StencilMode::None,
            xf: Mat2D::default(),
            xf_flat: true,
            xf_scale: 1.0,
            alpha: 1.0,
            alpha_flat: true,
            xf_stack: Vec::new(),
            alpha_stack: Vec::new(),
            normals: Vec::new(),
            grad_poly: Vec::new(),
            grad_inner: Vec::new(),
            grad_outer: Vec::new(),
            grad_band: Vec::new(),
            grad_scratch: Vec::new(),
            ring: Vec::new(),
            rects: Vec::new(),
            quads: Vec::new(),
            shapes: Vec::new(),
            points: Vec::new(),
            brushes: Vec::new(),
            stops: Vec::new(),
            uvmaps: Vec::new(),
            mesh_pending: false,
        }
    }
}

static LAYERED: rdil_core::used::Used = rdil_core::used::Used::new();

impl DrawList {
    pub fn new() -> DrawList {
        DrawList::default()
    }

    /// Starts a frame: empties the buffers and pushes `clip` as the outermost clip.
    pub fn begin(&mut self, r: ClipRect) {
        count_list_begin();
        self.serial += 1;
        self.sealed = false;
        self.vtx.clear();
        self.idx.clear();
        self.cmds.clear();
        self.clip_stack.clear();
        self.tex_stack.clear();
        self.path.clear();
        self.xf_stack.clear();
        self.alpha_stack.clear();
        self.passes.clear();
        self.pass_stack.clear();
        self.layer_xf_stack.clear();
        self.shaders.clear();
        self.vparams.clear();
        self.customs.clear();
        self.tags.clear();
        self.cur_variant = Variant::None;
        self.cur_vparams = -1;
        self.cur_sampler = Sampler::Linear;
        self.cur_blend = BlendMode::Normal;
        self.blend_stack.clear();
        self.xf = Mat2D::default();
        self.refresh_transform();
        self.alpha = 1.0;
        self.alpha_flat = true;
        self.rects.clear();
        self.quads.clear();
        self.shapes.clear();
        self.points.clear();
        self.brushes.clear();
        self.stops.clear();
        self.uvmaps.clear();
        self.mesh_pending = false;
        self.clip_stack.push(r);
        self.tex_stack.push(draw_shared().white_tex);
        // pass 0 is the screen
        self.passes.push(DrawPass { box_: r, ..DrawPass::default() });
        self.pass_stack.push(0);
        self.cmds.push(DrawCmd { clip: r, tex: *self.tex_stack.last().expect("pushed"), ..DrawCmd::default() });
    }

    // ---- clipping ----

    /// `intersect` false replaces the current rectangle rather than narrowing it.
    pub fn push_clip(&mut self, mut r: ClipRect, intersect: bool) {
        if !self.xf_flat {
            // a scissor cannot be turned: the bounding box of the turned rectangle
            let c0 = self.xf.map(Vec2::new(r.x0, r.y0));
            let c1 = self.xf.map(Vec2::new(r.x1, r.y0));
            let c2 = self.xf.map(Vec2::new(r.x1, r.y1));
            let c3 = self.xf.map(Vec2::new(r.x0, r.y1));
            r.x0 = c0.x.min(c1.x).min(c2.x.min(c3.x));
            r.y0 = c0.y.min(c1.y).min(c2.y.min(c3.y));
            r.x1 = c0.x.max(c1.x).max(c2.x.max(c3.x));
            r.y1 = c0.y.max(c1.y).max(c2.y.max(c3.y));
        }
        if intersect && let Some(p) = self.clip_stack.last() {
            if r.x0 < p.x0 {
                r.x0 = p.x0;
            }
            if r.y0 < p.y0 {
                r.y0 = p.y0;
            }
            if r.x1 > p.x1 {
                r.x1 = p.x1;
            }
            if r.y1 > p.y1 {
                r.y1 = p.y1;
            }
        }
        if r.x1 < r.x0 {
            r.x1 = r.x0;
        }
        if r.y1 < r.y0 {
            r.y1 = r.y0;
        }
        self.clip_stack.push(r);
    }

    pub fn pop_clip(&mut self) {
        if self.clip_stack.len() > 1 {
            self.clip_stack.pop();
        }
    }

    pub fn clip(&self) -> ClipRect {
        self.clip_stack.last().copied().unwrap_or_default()
    }

    // ---- transforms and opacity ----

    fn refresh_transform(&mut self) {
        self.xf_flat = self.xf.identity();
        self.xf_scale = self.xf.length_scale();
    }

    pub fn push_transform(&mut self, m: &Mat2D) {
        self.xf_stack.push(self.xf);
        self.xf = self.xf * *m;
        self.refresh_transform();
    }

    pub fn pop_transform(&mut self) {
        if let Some(x) = self.xf_stack.pop() {
            self.xf = x;
            self.refresh_transform();
        }
    }

    pub fn transform(&self) -> &Mat2D {
        &self.xf
    }

    pub fn push_opacity(&mut self, a: f32) {
        self.alpha_stack.push(self.alpha);
        self.alpha *= if a < 0.0 {
            0.0
        } else if a > 1.0 {
            1.0
        } else {
            a
        };
        self.alpha_flat = self.alpha >= 1.0;
    }

    pub fn pop_opacity(&mut self) {
        if let Some(a) = self.alpha_stack.pop() {
            self.alpha = a;
            self.alpha_flat = self.alpha >= 1.0;
        }
    }

    pub fn opacity(&self) -> f32 {
        self.alpha
    }

    // ---- textures, sampler, stencil ----

    pub fn push_texture(&mut self, t: TextureId) {
        self.tex_stack.push(t);
    }

    pub fn pop_texture(&mut self) {
        if self.tex_stack.len() > 1 {
            self.tex_stack.pop();
        }
    }

    pub fn set_sampler(&mut self, s: Sampler) {
        self.cur_sampler = s;
    }
    pub fn sampler(&self) -> Sampler {
        self.cur_sampler
    }
    pub fn set_stencil(&mut self, m: StencilMode) {
        self.cur_stencil = m;
    }
    pub fn stencil(&self) -> StencilMode {
        self.cur_stencil
    }
    pub fn need_stencil(&mut self, pass: i32) {
        if pass > 0 && (pass as usize) < self.passes.len() {
            self.passes[pass as usize].stencil = true;
        }
    }

    // ---- shader variants ----

    pub fn set_variant(&mut self, v: Variant, p: Option<&VariantParams>) {
        let Some(p) = p.filter(|_| v != Variant::None && self.vparams.len() < 32767) else {
            self.cur_variant = Variant::None;
            self.cur_vparams = -1;
            return;
        };
        // the same numbers as the last ones: the same entry
        if self.vparams.last().is_some_and(|l| l.same_bytes(p)) {
            self.cur_variant = v;
            self.cur_vparams = (self.vparams.len() - 1) as i16;
            return;
        }
        self.vparams.push(*p);
        self.cur_variant = v;
        self.cur_vparams = (self.vparams.len() - 1) as i16;
    }

    pub fn variant(&self) -> Variant {
        self.cur_variant
    }

    pub fn variant_params(&self) -> &[VariantParams] {
        &self.vparams
    }

    /// Every vertex written since `from` gets `uv` = `m` of where it is in the coordinates
    /// being drawn in (the transform in force undone).
    pub fn remap_uv(&mut self, from: DrawIdx, m: &Mat2D) {
        let inv = if self.xf_flat {
            Mat2D::default()
        } else {
            match self.xf.invert() {
                Some(i) => i,
                None => return,
            }
        };
        let k = *m * inv;
        // The items drawn with the variant since it was set have no uv to rewrite: their
        // commands take the map itself, from a device pixel (-2: not numbers, drawn as nothing).
        #[cfg(feature = "soft")]
        {
            let numbers = (k.a + k.b + k.c + k.d + k.tx + k.ty) * 0.0 == 0.0;
            let mut at: i16 = -2;
            for i in (0..self.cmds.len()).rev() {
                let c = self.cmds[i];
                if c.variant != self.cur_variant || c.vparams != self.cur_vparams || c.uvmap != -1 {
                    break;
                }
                if c.kind == ItemKind::Mesh {
                    continue;
                }
                if numbers && at == -2 && self.uvmaps.len() < 32767 {
                    self.uvmaps.push(k);
                    at = (self.uvmaps.len() - 1) as i16;
                }
                self.cmds[i].uvmap = at;
            }
        }
        // a map that is not numbers: what it would colour folds onto a point
        if !((k.a + k.b + k.c + k.d + k.tx + k.ty) * 0.0 == 0.0) {
            let from = from as usize;
            if from < self.vtx.len() {
                let at = self.vtx[from].pos;
                for v in &mut self.vtx[from..] {
                    v.pos = at;
                    v.uv = Vec2::default();
                }
            }
            return;
        }
        for v in self.vtx.iter_mut().skip(from as usize) {
            v.uv = k.map(v.pos);
        }
    }

    // ---- writing vertices directly ----

    #[cfg(not(feature = "soft"))]
    pub fn prim_reserve(&mut self, idx_count: usize, vtx_count: usize) {
        self.idx.reserve(idx_count);
        self.vtx.reserve(vtx_count);
    }

    pub fn vtx_index(&self) -> DrawIdx {
        self.vtx.len() as DrawIdx
    }

    /// `col` straight: premultiplied, and faded by the opacity in force.
    pub fn prim_vtx(&mut self, mut pos: Vec2, uv: Vec2, col: u32) {
        #[cfg(feature = "soft")]
        if self.mesh_pending {
            self.mesh_open();
        }
        if !self.xf_flat {
            pos = self.xf.map(pos);
        }
        let mut a = (col >> 24) & 0xFF;
        if !self.alpha_flat {
            a = f2u(a as f32 * self.alpha + 0.5);
        }
        self.bad += (pos.x + pos.y + uv.x + uv.y) * 0.0; // NaN once any is not a number
        self.vtx.push(DrawVert { pos, uv, col: premul_a(col, a) });
    }

    /// `col` premultiplied already: only the opacity in force is applied.
    pub fn prim_vtx_pm(&mut self, mut pos: Vec2, uv: Vec2, mut col: u32) {
        #[cfg(feature = "soft")]
        if self.mesh_pending {
            self.mesh_open();
        }
        if !self.xf_flat {
            pos = self.xf.map(pos);
        }
        if !self.alpha_flat {
            col = scale_pm(col, self.alpha);
        }
        self.bad += (pos.x + pos.y + uv.x + uv.y) * 0.0;
        self.vtx.push(DrawVert { pos, uv, col });
    }

    pub fn prim_idx(&mut self, i: DrawIdx) {
        #[cfg(feature = "soft")]
        if self.mesh_pending {
            self.mesh_open();
        }
        self.idx.push(i);
    }

    #[cfg(not(feature = "soft"))]
    pub fn prim_rect_uv(&mut self, a: Vec2, b: Vec2, uv_a: Vec2, uv_b: Vec2, col: u32) {
        let i = self.vtx_index();
        self.prim_vtx(Vec2::new(a.x, a.y), Vec2::new(uv_a.x, uv_a.y), col);
        self.prim_vtx(Vec2::new(b.x, a.y), Vec2::new(uv_b.x, uv_a.y), col);
        self.prim_vtx(Vec2::new(b.x, b.y), Vec2::new(uv_b.x, uv_b.y), col);
        self.prim_vtx(Vec2::new(a.x, b.y), Vec2::new(uv_a.x, uv_b.y), col);
        self.idx.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }

    pub fn prim_quad_uv(&mut self, p: &[Vec2; 4], uv: &[Vec2; 4], col: u32) {
        let i = self.vtx_index();
        for k in 0..4 {
            self.prim_vtx(p[k], uv[k], col);
        }
        self.idx.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }

    /// A primitive written from outside (dil_path) is bracketed by these.
    pub fn prim_begin(&mut self) {
        self.open_cmd();
    }
    pub fn prim_end(&mut self) {
        self.close_cmd();
    }

    /// One device pixel in the coordinates being drawn in.
    pub fn fringe_px(&self) -> f32 {
        self.aa_size()
    }

    fn aa_size(&self) -> f32 {
        let s = draw_shared().fringe;
        if self.xf_scale > 0.0 { s / self.xf_scale } else { s }
    }

    pub fn transform_flat(&self) -> bool {
        self.xf_flat
    }

    pub fn transform_translation_only(&self) -> bool {
        self.xf.a == 1.0 && self.xf.b == 0.0 && self.xf.c == 0.0 && self.xf.d == 1.0
    }

    /// Makes the open command match the clip, texture and state in force.
    #[cfg(not(feature = "soft"))]
    fn open_cmd(&mut self) {
        self.open_vtx = self.vtx.len();
        self.open_idx = self.idx.len();
        self.open = true;
        self.bad = 0.0;
        let c = self.clip_stack.last().copied().unwrap_or_default();
        let t = self.tex_stack.last().copied().unwrap_or(0);
        let p = self.pass_stack.last().copied().unwrap_or(0);
        let fresh = DrawCmd { clip: c, tex: t, pass: p, variant: self.cur_variant, vparams: self.cur_vparams, sampler: self.cur_sampler, blend: self.cur_blend, stencil: self.cur_stencil, idx_offset: self.idx.len() as u32, ..DrawCmd::default() };
        if self.cmds.is_empty() || self.sealed {
            self.sealed = false;
            self.cmds.push(fresh);
            return;
        }
        let b = self.cmds.last_mut().expect("a command");
        if b.elem_count == 0 && b.tex_pass < 0 {
            // nothing written into it yet: it becomes the command wanted
            b.clip = c;
            b.tex = t;
            b.pass = p;
            b.variant = fresh.variant;
            b.vparams = fresh.vparams;
            b.sampler = fresh.sampler;
            b.blend = fresh.blend;
            b.stencil = fresh.stencil;
            b.idx_offset = fresh.idx_offset;
            return;
        }
        if b.tex_pass < 0 && !b.effect.any() && same_clip(&b.clip, &c) && b.tex == t && b.pass == p && b.variant == fresh.variant && b.vparams == fresh.vparams && b.sampler == fresh.sampler && b.blend == fresh.blend && b.stencil == fresh.stencil {
            return;
        }
        self.cmds.push(fresh);
    }

    /// Counts what the primitive wrote; one with a vertex not a number is left out whole.
    #[cfg(not(feature = "soft"))]
    fn close_cmd(&mut self) {
        if self.open && !(self.bad == 0.0) && self.open_vtx <= self.vtx.len() && self.open_idx <= self.idx.len() {
            self.vtx.truncate(self.open_vtx);
            self.idx.truncate(self.open_idx);
        }
        self.open = false;
        self.bad = 0.0;
        let n = self.idx.len() as u32;
        if let Some(b) = self.cmds.last_mut() {
            b.elem_count = n.wrapping_sub(b.idx_offset);
        }
    }

    fn circle_segments(&self, mut radius: f32) -> i32 {
        // the error that matters is the one on screen
        radius *= self.xf_scale;
        if radius <= 0.0 {
            return 3;
        }
        let err = draw_shared().circle_max_error;
        if !(radius * 8.0 < SEG_TABLE as f32) {
            return segments_for(radius, err);
        }
        let q = f2i(radius * 8.0);
        if q as f32 != radius * 8.0 {
            return segments_for(radius, err);
        }
        SEGS.with(|t| {
            let mut t = t.borrow_mut();
            if t.0 != err {
                t.1.iter_mut().for_each(|v| *v = 0);
                t.0 = err;
            }
            let n = &mut t.1[q as usize];
            if *n == 0 {
                *n = segments_for(radius, err) as i16;
            }
            *n as i32
        })
    }

    // ---- layers ----

    pub fn add_custom(&mut self, c: &CustomEffect) -> i32 {
        if self.customs.len() >= 32767 {
            return -1;
        }
        self.customs.push(*c);
        self.customs.len() as i32 - 1
    }

    pub fn customs(&self) -> &[CustomEffect] {
        &self.customs
    }

    pub fn tag_pass(&mut self, key: LayerKey, pass: i32) {
        if key.is_some() {
            self.tags.push((key, pass));
        }
    }

    pub fn pass_of(&self, key: LayerKey) -> i32 {
        self.tags.iter().find(|t| t.0 == key).map_or(-1, |t| t.1)
    }

    /// Starts a layer: everything until end_layer() goes into a texture of its own.
    /// Whether the app has opened a layer yet: with none there is one pass, the screen's, and
    /// the backends have no effect to run (rdil_core::used).
    #[inline(always)]
    pub fn layered() -> bool {
        LAYERED.on()
    }

    pub fn begin_layer(&mut self, mut box_: ClipRect, mut tex_w: i32, mut tex_h: i32, mipmap: bool, detached: bool, name: LayerKey) -> i32 {
        LAYERED.set();
        if box_.x1 <= box_.x0 {
            box_.x1 = box_.x0 + 1.0;
        }
        if box_.y1 <= box_.y0 {
            box_.y1 = box_.y0 + 1.0;
        }
        // no backend makes a layer texture past 4096 a side
        if tex_w <= 0 || tex_h <= 0 {
            let (bw, bh) = (box_.x1 - box_.x0, box_.y1 - box_.y0);
            if bw > 4096.0 || bh > 4096.0 {
                tex_w = if bw > 4096.0 { 4096 } else { f2i(bw.ceil()) };
                tex_h = if bh > 4096.0 { 4096 } else { f2i(bh.ceil()) };
            }
        }
        let depth = self.pass_stack.last().map_or(0, |&p| self.passes[p as usize].depth) + 1 + if detached { 1000 } else { 0 };
        let both = tex_w > 0 && tex_h > 0;
        let mut p = DrawPass { box_, depth, tex_w: if both { tex_w.min(4096) } else { 0 }, tex_h: if both { tex_h.min(4096) } else { 0 }, mipmap, id: name, ..DrawPass::default() };
        let (mut kx, mut ky) = (1.0f32, 1.0f32);
        if p.tex_w > 0 {
            kx = p.tex_w as f32 / (box_.x1 - box_.x0);
            ky = p.tex_h as f32 / (box_.y1 - box_.y0);
            p.back_box = box_;
            p.box_ = ClipRect::new(box_.x0 * kx, box_.y0 * ky, box_.x0 * kx + p.tex_w as f32, box_.y0 * ky + p.tex_h as f32);
            box_ = p.box_;
        }
        let scaled = p.tex_w > 0;
        self.passes.push(p);
        let id = self.passes.len() as i32 - 1;
        self.pass_stack.push(id);
        // untransformed, clipped to the layer, fully opaque
        self.layer_xf_stack.push(self.xf);
        self.xf = if scaled { Mat2D::scaling(kx, ky) } else { Mat2D::default() };
        self.refresh_transform();
        self.clip_stack.push(box_);
        self.alpha_stack.push(self.alpha);
        self.alpha = 1.0;
        self.alpha_flat = true;
        // the next primitive opens a command in the new pass
        self.close_cmd();
        let tex = self.tex_stack.last().copied().unwrap_or(0);
        self.cmds.push(DrawCmd { clip: box_, tex, pass: id, idx_offset: self.idx.len() as u32, ..DrawCmd::default() });
        id
    }

    pub fn end_layer(&mut self, pass: i32, fx: &EffectParams, alpha: f32, own: Option<&Mat2D>, back: Option<&LayerBack>) {
        if pass <= 0 || pass as usize >= self.passes.len() {
            return;
        }
        if self.pass_stack.last() != Some(&pass) {
            return; // nesting the caller got wrong
        }
        self.close_cmd();
        self.pass_stack.pop();
        self.clip_stack.pop();
        self.alpha = self.alpha_stack.pop().unwrap_or(1.0);
        self.alpha_flat = self.alpha >= 1.0;
        self.xf = self.layer_xf_stack.pop().unwrap_or_default();
        self.refresh_transform();
        let pi = pass as usize;
        self.passes[pi].scratch = if fx.kind == EffectKind::Blur || fx.kind == EffectKind::Shadow { 1 } else { 0 };
        // grown to a multiple of 32 so the backend reuses textures
        let over = back.is_some_and(|b| !b.over.empty());
        if fx.kind != EffectKind::Custom && self.passes[pi].tex_w <= 0 && self.passes[pi].depth < 1000 && !over {
            let bx = &mut self.passes[pi].box_;
            let (w, h) = (bx.x1 - bx.x0, bx.y1 - bx.y0);
            bx.x1 = bx.x0 + (w / 32.0).ceil() * 32.0;
            bx.y1 = bx.y0 + (h / 32.0).ceil() * 32.0;
        }
        let b = if over {
            back.expect("over").over
        } else if self.passes[pi].tex_w > 0 {
            self.passes[pi].back_box
        } else {
            self.passes[pi].box_
        };
        // a blend that reads the backdrop, under a projection, a rounded clip or a variant:
        // drawn back plainly into one more layer, which is what is blended
        if let Some(bk) = back
            && !bk.hide
            && blend_needs_shader(bk.blend)
            && (bk.proj.is_some() || bk.round_clip || bk.variant != Variant::None)
        {
            let mut c = [Vec2::new(b.x0, b.y0), Vec2::new(b.x1, b.y0), Vec2::new(b.x1, b.y1), Vec2::new(b.x0, b.y1)];
            for p in c.iter_mut() {
                *p = if let Some(pr) = &bk.proj {
                    pr.map(*p)
                } else if let Some(o) = own {
                    o.map(*p)
                } else {
                    *p
                };
            }
            let mut wb = ClipRect::new(c[0].x, c[0].y, c[0].x, c[0].y);
            for p in &c {
                wb.x0 = wb.x0.min(p.x);
                wb.y0 = wb.y0.min(p.y);
                wb.x1 = wb.x1.max(p.x);
                wb.y1 = wb.y1.max(p.y);
            }
            let wb = ClipRect::new(wb.x0.floor(), wb.y0.floor(), wb.x1.ceil(), wb.y1.ceil());
            for p in self.passes.iter_mut().skip(pi) {
                p.depth += 1;
            }
            let wrap = self.begin_layer(wb, 0, 0, false, false, LayerKey::NONE);
            let mut inner = *bk;
            inner.blend = BlendMode::Normal;
            self.draw_back(pass, fx, 1.0, own, Some(&inner), b);
            let outer = LayerBack { blend: bk.blend, ..LayerBack::default() };
            self.end_layer(wrap, &EffectParams::default(), alpha, None, Some(&outer));
            return;
        }
        self.draw_back(pass, fx, alpha, own, back, b);
    }

    /// The quad (or a projection's grid) drawing pass `pass` back over `b`.
    fn draw_back(&mut self, pass: i32, fx: &EffectParams, alpha: f32, own: Option<&Mat2D>, back: Option<&LayerBack>, b: ClipRect) {
        let a = if alpha < 0.0 {
            0.0
        } else if alpha > 1.0 {
            1.0
        } else {
            alpha
        };
        let tint = f2u(a * 255.0 + 0.5).wrapping_mul(0x0100_0000) | 0x00FF_FFFF;
        if let Some(o) = own {
            self.push_transform(o);
        }
        self.open_cmd();
        // the command itself, now: it is written to before any vertex
        #[cfg(feature = "soft")]
        self.mesh_open();
        {
            let cmd = self.cmds.last_mut().expect("a command");
            cmd.tex_pass = pass;
            cmd.effect = *fx;
            cmd.variant = Variant::None;
            cmd.vparams = -1;
            cmd.sampler = back.map_or(Sampler::Linear, |b| b.sampler);
            cmd.blend = back.map_or(BlendMode::Normal, |b| b.blend);
        }
        if let Some(bk) = back.filter(|bk| bk.round_clip && self.vparams.len() < 32767) {
            // clipRadius: the rounded-rectangle mask in the layer's own pixels
            let mut vp = VariantParams::default();
            vp.p[0] = bk.clip.x0 - b.x0;
            vp.p[1] = bk.clip.y0 - b.y0;
            vp.p[2] = bk.clip.x1 - b.x0;
            vp.p[3] = bk.clip.y1 - b.y0;
            vp.p[4] = bk.radii.tl;
            vp.p[5] = bk.radii.tr;
            vp.p[6] = bk.radii.br;
            vp.p[7] = bk.radii.bl;
            vp.p[8] = b.x1 - b.x0;
            vp.p[9] = b.y1 - b.y0;
            let k = self.xf_scale;
            vp.p[10] = if k > 1e-6 { 1.0 / k } else { 1.0 };
            self.vparams.push(vp);
            let n = (self.vparams.len() - 1) as i16;
            let cmd = self.cmds.last_mut().expect("a command");
            cmd.variant = Variant::RoundClip;
            cmd.vparams = n;
        } else if let Some(bk) = back.filter(|bk| bk.variant != Variant::None && self.vparams.len() < 32767) {
            // an effect done as it is drawn back
            let mut vp = bk.vp;
            if bk.map_frame {
                let (fw, fh) = (bk.clip.x1 - bk.clip.x0, bk.clip.y1 - bk.clip.y0);
                if fw > 0.0 && fh > 0.0 {
                    vp.p[8] = (b.x0 - bk.clip.x0) / fw;
                    vp.p[9] = (b.y0 - bk.clip.y0) / fh;
                    vp.p[10] = (b.x1 - b.x0) / fw;
                    vp.p[11] = (b.y1 - b.y0) / fh;
                }
            }
            if bk.uv_offset {
                vp.p[4] /= b.x1 - b.x0;
                vp.p[5] /= b.y1 - b.y0;
            }
            self.vparams.push(vp);
            let n = (self.vparams.len() - 1) as i16;
            let cmd = self.cmds.last_mut().expect("a command");
            cmd.variant = bk.variant;
            cmd.vparams = n;
            cmd.tex1 = bk.tex1;
        }
        match back {
            Some(bk) if bk.proj.is_some() && bk.grid.is_some() && !bk.hide => {
                let (pr, grid) = (bk.proj.expect("proj"), bk.grid.expect("grid"));
                grid(self, &pr, b, tint);
            }
            _ if !back.is_some_and(|bk| bk.hide) => {
                let base = self.vtx_index();
                self.prim_vtx(Vec2::new(b.x0, b.y0), Vec2::new(0.0, 0.0), tint);
                self.prim_vtx(Vec2::new(b.x1, b.y0), Vec2::new(1.0, 0.0), tint);
                self.prim_vtx(Vec2::new(b.x1, b.y1), Vec2::new(1.0, 1.0), tint);
                self.prim_vtx(Vec2::new(b.x0, b.y1), Vec2::new(0.0, 1.0), tint);
                self.idx.extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 3, base]);
            }
            _ => {}
        }
        self.close_cmd();
        if own.is_some() {
            self.pop_transform();
        }
        // anything after goes in a fresh command
        self.cmds.push(DrawCmd {
            clip: self.clip_stack.last().copied().unwrap_or_default(),
            tex: self.tex_stack.last().copied().unwrap_or(0),
            pass: self.pass_stack.last().copied().unwrap_or(0),
            blend: self.cur_blend,
            idx_offset: self.idx.len() as u32,
            ..DrawCmd::default()
        });
    }

    pub fn push_blend(&mut self, m: BlendMode) {
        self.blend_stack.push(self.cur_blend);
        self.cur_blend = m;
        self.close_cmd();
    }

    pub fn pop_blend(&mut self) {
        if let Some(b) = self.blend_stack.pop() {
            self.cur_blend = b;
            self.close_cmd();
        }
    }

    /// A ShaderEffect's fragment shader, kept for the frame: its index, or -1.
    pub fn add_shader(&mut self, src: &str) -> i32 {
        if src.is_empty() || self.shaders.len() >= 64 {
            return -1;
        }
        if let Some(i) = self.shaders.iter().position(|s| s == src) {
            return i as i32;
        }
        self.shaders.push(src.to_string());
        self.shaders.len() as i32 - 1
    }

    pub fn shader(&self, i: i32) -> Option<&str> {
        if i < 0 { None } else { self.shaders.get(i as usize).map(String::as_str) }
    }

    pub fn shader_count(&self) -> i32 {
        self.shaders.len() as i32
    }

    // ---- recording ----

    #[cfg(not(feature = "soft"))]
    pub fn record_begin(&mut self) -> RecordMark {
        self.close_cmd();
        let m = RecordMark {
            vtx: self.vtx.len(),
            idx: self.idx.len(),
            cmds: self.cmds.len(),
            passes: self.passes.len(),
            shaders: self.shaders.len(),
            vparams: self.vparams.len(),
            customs: self.customs.len(),
            last: *self.cmds.last().expect("a command"),
            sealed: self.sealed,
            ..RecordMark::default()
        };
        // straight onto the stack, not through push_clip()
        self.clip_stack.push(ClipRect::new(-OPEN, -OPEN, OPEN, OPEN));
        m
    }

    #[cfg(not(feature = "soft"))]
    pub fn record_end(&mut self, m: &RecordMark, origin: Vec2, out: &mut DrawRecording) -> bool {
        self.pop_clip();
        self.close_cmd();
        let mut ok = self.passes.len() == m.passes && self.shaders.len() == m.shaders && self.customs.len() == m.customs;
        out.vtx.clear();
        out.idx.clear();
        out.runs.clear();
        out.vps.clear();
        if ok {
            let mut k = m.cmds - 1;
            while k < self.cmds.len() && ok {
                let d = self.cmds[k];
                k += 1;
                let from = (d.idx_offset as usize).max(m.idx);
                let to = d.idx_offset as usize + d.elem_count as usize;
                if to <= from {
                    continue;
                }
                let kept_variant = d.variant != Variant::None && variant_replays(d.variant) && d.vparams >= 0 && (d.vparams as usize) < self.vparams.len() && out.vps.len() < 32767;
                if d.tex_pass >= 0 || d.effect.any() || d.pass != m.last.pass || (d.variant != Variant::None && !kept_variant) {
                    ok = false;
                    break;
                }
                let own_clip = !open_clip(&d.clip);
                let mut r = Run {
                    own_clip,
                    clip: if own_clip { ClipRect::new(d.clip.x0 - origin.x, d.clip.y0 - origin.y, d.clip.x1 - origin.x, d.clip.y1 - origin.y) } else { ClipRect::default() },
                    tex: d.tex,
                    sampler: d.sampler,
                    blend: d.blend,
                    count: (to - from) as u32,
                    ..Run::default()
                };
                if kept_variant {
                    r.variant = d.variant;
                    r.vp = out.vps.len() as i16;
                    out.vps.push(self.vparams[d.vparams as usize]);
                }
                out.runs.push(r);
                let first = m.vtx as DrawIdx;
                let ins = &self.idx[from..to];
                if ins.iter().any(|&i| i < first) {
                    ok = false; // shares a vertex written before
                    break;
                }
                out.idx.extend(ins.iter().map(|&i| i.wrapping_sub(first)));
            }
        }
        if ok {
            out.vtx.extend(self.vtx[m.vtx..].iter().map(|v| DrawVert { pos: Vec2::new(v.pos.x + -origin.x, v.pos.y + -origin.y), uv: v.uv, col: v.col }));
        } else {
            out.vtx.clear();
            out.idx.clear();
            out.runs.clear();
            out.vps.clear();
        }
        // as it was before the recording began
        self.vtx.truncate(m.vtx);
        self.idx.truncate(m.idx);
        self.cmds.truncate(m.cmds);
        *self.cmds.last_mut().expect("a command") = m.last;
        self.passes.truncate(m.passes);
        self.shaders.truncate(m.shaders);
        self.vparams.truncate(m.vparams);
        self.customs.truncate(m.customs);
        self.sealed = m.sealed;
        ok
    }

    /// Nothing kept, at no copy: what was painted stays, under the clip in force.
    #[cfg(not(feature = "soft"))]
    pub fn record_drop(&mut self, m: &RecordMark) {
        self.pop_clip();
        self.close_cmd();
        let around = self.clip();
        let mut k = m.cmds - 1;
        while k < self.cmds.len() {
            if self.cmds[k].pass != m.last.pass {
                k += 1;
                continue;
            }
            if k + 1 == m.cmds && (self.cmds[k].idx_offset as usize) < m.idx {
                let end = self.cmds[k].idx_offset + self.cmds[k].elem_count;
                if end as usize <= m.idx {
                    k += 1;
                    continue;
                }
                let was = self.cmds[k].clip;
                if was.x0.max(around.x0) == was.x0 && was.y0.max(around.y0) == was.y0 && was.x1.min(around.x1) == was.x1 && was.y1.min(around.y1) == was.y1 {
                    k += 1;
                    continue;
                }
                let mut tail = self.cmds[k];
                tail.idx_offset = m.idx as u32;
                tail.elem_count = end - m.idx as u32;
                self.cmds[k].elem_count = m.idx as u32 - self.cmds[k].idx_offset;
                self.cmds.insert(k + 1, tail);
                k += 1;
            }
            let d = &mut self.cmds[k];
            let c = ClipRect::new(d.clip.x0.max(around.x0), d.clip.y0.max(around.y0), d.clip.x1.min(around.x1), d.clip.y1.min(around.y1));
            d.clip = if c.empty() { ClipRect::default() } else { c };
            k += 1;
        }
    }

    fn append_moved(&mut self, from: &[DrawVert], origin: Vec2) {
        self.vtx.extend(from.iter().map(|v| DrawVert { pos: Vec2::new(v.pos.x + origin.x, v.pos.y + origin.y), uv: v.uv, col: v.col }));
    }

    #[cfg(not(feature = "soft"))]
    pub fn replay(&mut self, r: &DrawRecording, origin: Vec2) {
        if r.runs.is_empty() {
            return;
        }
        let base = self.vtx.len() as DrawIdx;
        self.append_moved(&r.vtx, origin);
        let around = self.clip();
        let mut at = 0usize;
        let touch = draw_shared().touch_texture;
        let mut touched: TextureId = 0;
        for run in &r.runs {
            if let Some(t) = touch
                && run.tex != touched
            {
                t(run.tex);
                touched = run.tex;
            }
            let mut c = around;
            if run.own_clip {
                c.x0 = c.x0.max(run.clip.x0 + origin.x);
                c.y0 = c.y0.max(run.clip.y0 + origin.y);
                c.x1 = c.x1.min(run.clip.x1 + origin.x);
                c.y1 = c.y1.min(run.clip.y1 + origin.y);
            }
            if !c.empty() {
                self.clip_stack.push(c);
                self.tex_stack.push(run.tex);
                let (was, was_blend) = (self.cur_sampler, self.cur_blend);
                self.cur_sampler = run.sampler;
                self.cur_blend = run.blend;
                let (was_variant, was_vparams) = (self.cur_variant, self.cur_vparams);
                if run.variant != Variant::None {
                    let vp = r.vps[run.vp as usize];
                    self.set_variant(run.variant, Some(&vp));
                }
                self.open_cmd();
                self.idx.extend(r.idx[at..at + run.count as usize].iter().map(|&i| i.wrapping_add(base)));
                self.close_cmd();
                self.cur_variant = was_variant;
                self.cur_vparams = was_vparams;
                self.cur_sampler = was;
                self.cur_blend = was_blend;
                self.tex_stack.pop();
                self.clip_stack.pop();
            }
            at += run.count as usize;
        }
    }

    #[cfg(not(feature = "soft"))]
    pub fn replay_fixed(&mut self, r: &DrawRecording, origin: Vec2) -> ReplaySpan {
        let mut s = ReplaySpan { around: self.clip(), ..ReplaySpan::default() };
        if !self.cmds.is_empty() {
            self.close_cmd();
        }
        s.v0 = self.vtx.len();
        s.c0 = self.cmds.len();
        let base = self.vtx.len() as DrawIdx;
        self.append_moved(&r.vtx, origin);
        let pass = self.pass_stack.last().copied().unwrap_or(0);
        let touch = draw_shared().touch_texture;
        let mut at = 0usize;
        for run in &r.runs {
            if let Some(t) = touch {
                t(run.tex);
            }
            let mut n = DrawCmd { clip: replay_clip(run, s.around, origin), tex: run.tex, pass, sampler: run.sampler, blend: run.blend, ..DrawCmd::default() };
            if run.variant != Variant::None && self.vparams.len() < 32767 {
                self.vparams.push(r.vps[run.vp as usize]);
                n.variant = run.variant;
                n.vparams = (self.vparams.len() - 1) as i16;
            }
            n.idx_offset = self.idx.len() as u32;
            self.idx.extend(r.idx[at..at + run.count as usize].iter().map(|&i| i.wrapping_add(base)));
            n.elem_count = run.count;
            self.cmds.push(n);
            at += run.count as usize;
        }
        s.ncmd = self.cmds.len() - s.c0;
        self.sealed = true;
        s
    }

    #[cfg(not(feature = "soft"))]
    pub fn move_replayed(&mut self, r: &DrawRecording, s: &ReplaySpan, origin: Vec2) {
        if s.v0 + r.vtx.len() > self.vtx.len() || s.c0 + s.ncmd > self.cmds.len() || s.ncmd != r.runs.len() {
            return;
        }
        for (i, v) in r.vtx.iter().enumerate() {
            self.vtx[s.v0 + i].pos = Vec2::new(v.pos.x + origin.x, v.pos.y + origin.y);
        }
        for k in 0..s.ncmd {
            self.cmds[s.c0 + k].clip = replay_clip(&r.runs[k], s.around, origin);
        }
    }

    // ---- what came out ----

    pub fn vertices(&self) -> &[DrawVert] {
        &self.vtx
    }
    pub fn indices(&self) -> &[DrawIdx] {
        &self.idx
    }
    pub fn commands(&self) -> &[DrawCmd] {
        &self.cmds
    }
    pub fn passes(&self) -> &[DrawPass] {
        &self.passes
    }
    // The items the commands are runs of (`DrawCmd::kind`), and what shapes point into.
    pub fn item_rects(&self) -> &[ItemRect] {
        &self.rects
    }
    pub fn item_quads(&self) -> &[ItemQuad] {
        &self.quads
    }
    pub fn item_shapes(&self) -> &[ItemShape] {
        &self.shapes
    }
    pub fn item_points(&self) -> &[Vec2] {
        &self.points
    }
    pub fn item_brushes(&self) -> &[ItemBrush] {
        &self.brushes
    }
    pub fn item_stops(&self) -> &[GradientStop] {
        &self.stops
    }
    pub fn item_uvmaps(&self) -> &[Mat2D] {
        &self.uvmaps
    }

    pub fn vertex_count(&self) -> usize {
        self.vtx.len()
    }
    /// Fast frames rewrite last frame's vertices in place.
    pub fn vertex_data(&mut self) -> &mut [DrawVert] {
        &mut self.vtx
    }
    pub fn serial(&self) -> u64 {
        self.serial
    }

    // ---- filled shapes ----

    /// The edge normals of a closed outline, into self.normals.
    fn edge_normals(&mut self, pts: &[Vec2]) {
        let n = pts.len();
        self.normals.resize(n, Vec2::default());
        let mut i0 = n - 1;
        for i1 in 0..n {
            let d = pts[i1] - pts[i0];
            let (mut nx, mut ny) = (d.y, -d.x);
            normalize2(&mut nx, &mut ny);
            self.normals[i0] = Vec2::new(nx, ny);
            i0 = i1;
        }
    }

    /// The averaged, lengthened normal at corner i1 (after i0), times `aa`.
    fn corner_normal(&self, i0: usize, i1: usize, aa: f32) -> (f32, f32) {
        let mut dx = (self.normals[i0].x + self.normals[i1].x) * 0.5;
        let mut dy = (self.normals[i0].y + self.normals[i1].y) * 0.5;
        fix_normal2(&mut dx, &mut dy);
        (dx * aa, dy * aa)
    }

    #[cfg(not(feature = "soft"))]
    pub fn add_convex_poly_filled(&mut self, pts: &[Vec2], col: u32) {
        let n = pts.len();
        if n < 3 || invisible(col) {
            return;
        }
        self.open_cmd();
        let aa = self.aa_size() * 0.5;
        let uv = draw_shared().white_uv;
        let colt = col_clear(col);
        self.edge_normals(pts);
        let base = self.vtx_index();
        convex_indices(&mut self.idx, &mut self.ring, base, 2, n as i32);
        // the ring: opaque half a pixel in, clear half a pixel out
        let mut i0 = n - 1;
        for i1 in 0..n {
            let (dx, dy) = self.corner_normal(i0, i1, aa);
            self.prim_vtx(Vec2::new(pts[i1].x - dx, pts[i1].y - dy), uv, col);
            self.prim_vtx(Vec2::new(pts[i1].x + dx, pts[i1].y + dy), uv, colt);
            i0 = i1;
        }
        ring_indices(&mut self.idx, base, base + 1, 2, n as i32);
        self.close_cmd();
    }

    /// Each vertex coloured by where it falls along `g`'s axis.
    #[cfg(not(feature = "soft"))]
    pub fn add_convex_poly_gradient(&mut self, pts: &[Vec2], g: &Gradient, from: Vec2, to: Vec2) {
        let n = pts.len();
        if n < 3 || !g.any() {
            return;
        }
        self.open_cmd();
        let aa = self.aa_size() * 0.5;
        let uv = draw_shared().white_uv;
        self.edge_normals(pts);
        let base = self.vtx_index();
        convex_indices(&mut self.idx, &mut self.ring, base, 2, n as i32);
        let mut i0 = n - 1;
        for i1 in 0..n {
            let (dx, dy) = self.corner_normal(i0, i1, aa);
            let col = gradient_colour(g, along(pts[i1], from, to));
            self.prim_vtx_pm(Vec2::new(pts[i1].x - dx, pts[i1].y - dy), uv, col);
            self.prim_vtx_pm(Vec2::new(pts[i1].x + dx, pts[i1].y + dy), uv, 0);
            i0 = i1;
        }
        ring_indices(&mut self.idx, base, base + 1, 2, n as i32);
        self.close_cmd();
    }

    /// The rectangle under a linear gradient, exact: a band per pair of stops.
    pub fn add_rect_gradient(&mut self, a: Vec2, b: Vec2, g: &Gradient, r: Corners) {
        self.add_rect_gradient_over(a, b, g, r, a, b);
    }

    /// ...with the gradient run over the box `ga`..`gb`.
    #[cfg(not(feature = "soft"))]
    pub fn add_rect_gradient_over(&mut self, a: Vec2, b: Vec2, g: &Gradient, r: Corners, ga: Vec2, gb: Vec2) {
        if !g.any() || b.x <= a.x || b.y <= a.y {
            return;
        }
        if g.count() == 1 {
            self.add_rect_filled(a, b, g.stops[0].col, r, Flush::default());
            return;
        }
        let rad = g.angle * (PI / 180.0);
        let dir = Vec2::new(rad.sin(), rad.cos());
        let mid = Vec2::new((ga.x + gb.x) * 0.5, (ga.y + gb.y) * 0.5);
        let half = dir.x.abs() * (gb.x - ga.x) * 0.5 + dir.y.abs() * (gb.y - ga.y) * 0.5;
        let from = Vec2::new(mid.x - dir.x * half, mid.y - dir.y * half);
        let to = Vec2::new(mid.x + dir.x * half, mid.y + dir.y * half);

        self.path_rect(a, b, r);
        let mut poly = std::mem::take(&mut self.grad_poly);
        std::mem::swap(&mut poly, &mut self.path);
        self.path.clear();
        if poly.len() < 3 {
            self.grad_poly = poly;
            return;
        }
        // a vertex a hair either side of where a side crosses a stop
        {
            let mut split = std::mem::take(&mut self.grad_scratch);
            split.clear();
            let m = poly.len();
            let hf = self.aa_size() * 0.5;
            let unit = |i: usize| {
                let mut d = poly[(i + 1) % m] - poly[i % m];
                normalize2(&mut d.x, &mut d.y);
                d
            };
            let fold = |a: Vec2, b: Vec2| {
                let c = a.x * b.x + a.y * b.y;
                let s = (a.x * b.y - a.y * b.x).abs();
                if c > -0.99 { hf * s / (1.0 + c) } else { hf * 200.0 }
            };
            for i in 0..m {
                let (p, q) = (poly[i], poly[(i + 1) % m]);
                let (tp, tq) = (along(p, from, to), along(q, from, to));
                let len = ((q.x - p.x) * (q.x - p.x) + (q.y - p.y) * (q.y - p.y)).sqrt();
                split.push(p);
                if !((tq - tp).abs() > 1e-6) || len < 0.05 {
                    continue;
                }
                let eps = 0.01 / len;
                let safe = (hf + 0.02) / len;
                let d = Vec2::new((q.x - p.x) / len, (q.y - p.y) / len);
                let (mut lo, mut hi) = (-1.0f32, -1.0f32);
                let mut fs = [0f32; 64];
                let mut nf = 0usize;
                for s in 0..g.count() {
                    if nf + 2 > 64 {
                        break;
                    }
                    let u = (g.stops[s].at - tp) / (tq - tp);
                    for e in [-eps, eps] {
                        let x = u + e;
                        if !(x > eps && x < 1.0 - eps) {
                            continue;
                        }
                        if x < safe {
                            if lo < 0.0 {
                                lo = (fold(unit(i + m - 1), d) + 0.02) / len;
                            }
                            if !(x > lo) {
                                continue;
                            }
                        }
                        if x > 1.0 - safe {
                            if hi < 0.0 {
                                hi = (fold(d, unit(i + 1)) + 0.02) / len;
                            }
                            if !(x < 1.0 - hi) {
                                continue;
                            }
                        }
                        fs[nf] = x;
                        nf += 1;
                    }
                }
                for x in 1..nf {
                    let mut y = x;
                    while y > 0 && fs[y - 1] > fs[y] {
                        fs.swap(y, y - 1);
                        y -= 1;
                    }
                }
                let mut last = 0.0f32;
                for &f in &fs[..nf] {
                    if f - last < eps * 0.5 {
                        continue; // at the same place as the one before
                    }
                    last = f;
                    split.push(Vec2::new(p.x + (q.x - p.x) * f, p.y + (q.y - p.y) * f));
                }
            }
            std::mem::swap(&mut poly, &mut split);
            self.grad_scratch = split;
        }
        let n = poly.len();
        let aa = self.aa_size() * 0.5;
        let uv = draw_shared().white_uv;
        self.edge_normals(&poly);
        let mut inner = std::mem::take(&mut self.grad_inner);
        let mut outer = std::mem::take(&mut self.grad_outer);
        inner.resize(n, Vec2::default());
        outer.resize(n, Vec2::default());
        let mut i0 = n - 1;
        for i1 in 0..n {
            let (dx, dy) = self.corner_normal(i0, i1, aa);
            inner[i1] = Vec2::new(poly[i1].x - dx, poly[i1].y - dy);
            outer[i1] = Vec2::new(poly[i1].x + dx, poly[i1].y + dy);
            i0 = i1;
        }
        // the interior band by band: linear across each, as barycentric interpolation is
        let mut band = std::mem::take(&mut self.grad_band);
        let mut scratch = std::mem::take(&mut self.grad_scratch);
        let fan = |dl: &mut DrawList, p: &[Vec2], stop: usize, flat_col: u32| {
            let m = p.len();
            if m < 3 {
                return;
            }
            dl.open_cmd();
            let base = dl.vtx_index();
            for &q in p {
                let c = if stop == 0 { pm(flat_col) } else { band_colour(g, stop, along(q, from, to)) };
                dl.prim_vtx_pm(q, uv, c);
            }
            convex_indices(&mut dl.idx, &mut dl.ring, base, 1, m as i32);
            dl.close_cmd();
        };
        for i in 1..g.count() {
            clip_half(&inner, &mut scratch, from, to, g.stops[i - 1].at, false);
            clip_half(&scratch, &mut band, from, to, g.stops[i].at, true);
            if g.stops[i].at > g.stops[i - 1].at {
                fan(self, &band, i, 0);
            }
        }
        if g.stops[0].at > 0.0 {
            clip_half(&inner, &mut band, from, to, g.stops[0].at, true);
            fan(self, &band, 0, g.stops[0].col);
        }
        let lst = g.stops[g.count() - 1];
        if lst.at < 1.0 {
            clip_half(&inner, &mut band, from, to, lst.at, false);
            fan(self, &band, 0, lst.col);
        }
        // one ring, so the shape has exactly one anti-aliased edge
        self.open_cmd();
        let base = self.vtx_index();
        for i in 0..n {
            let col = gradient_colour(g, along(poly[i], from, to));
            self.prim_vtx_pm(inner[i], uv, col);
            self.prim_vtx_pm(outer[i], uv, 0);
        }
        ring_indices(&mut self.idx, base, base + 1, 2, n as i32);
        self.close_cmd();
        self.grad_poly = poly;
        self.grad_inner = inner;
        self.grad_outer = outer;
        self.grad_band = band;
        self.grad_scratch = scratch;
    }

    #[cfg(not(feature = "soft"))]
    pub fn add_polyline(&mut self, pts: &[Vec2], mut col: u32, closed: bool, mut thickness: f32) {
        let n = pts.len();
        if n < 2 || invisible(col) {
            return;
        }
        let aa = self.aa_size();
        // thinner than the fringe: drawn at one pixel and faded
        if thickness < aa {
            let f = if thickness <= 0.0 { 0.0 } else { thickness / aa };
            let a = f2u(((col >> 24) & 0xFF) as f32 * f + 0.5);
            col = (col & 0x00FF_FFFF) | (a << 24);
            thickness = aa;
            if invisible(col) {
                return;
            }
        }
        self.open_cmd();
        let uv = draw_shared().white_uv;
        let colt = col_clear(col);
        let count = if closed { n } else { n - 1 };
        self.normals.resize(n, Vec2::default());
        for i0 in 0..count {
            let i1 = if i0 + 1 == n { 0 } else { i0 + 1 };
            let d = pts[i1] - pts[i0];
            let (mut nx, mut ny) = (d.y, -d.x);
            normalize2(&mut nx, &mut ny);
            self.normals[i0] = Vec2::new(nx, ny);
        }
        if !closed {
            self.normals[n - 1] = self.normals[n - 2];
        }
        let half_in = (thickness - aa) * 0.5;
        let half_out = half_in + aa;
        let base = self.vtx_index();
        for i in 0..n {
            let i_prev = if closed {
                if i == 0 { n - 1 } else { i - 1 }
            } else if i == 0 {
                0
            } else {
                i - 1
            };
            let mut dx = (self.normals[i_prev].x + self.normals[i].x) * 0.5;
            let mut dy = (self.normals[i_prev].y + self.normals[i].y) * 0.5;
            fix_normal2(&mut dx, &mut dy);
            let p = pts[i];
            self.prim_vtx(Vec2::new(p.x + dx * half_out, p.y + dy * half_out), uv, colt);
            self.prim_vtx(Vec2::new(p.x + dx * half_in, p.y + dy * half_in), uv, col);
            self.prim_vtx(Vec2::new(p.x - dx * half_in, p.y - dy * half_in), uv, col);
            self.prim_vtx(Vec2::new(p.x - dx * half_out, p.y - dy * half_out), uv, colt);
        }
        for s in 0..count {
            let a = base + (s * 4) as DrawIdx;
            let b = base + ((if s + 1 == n { 0 } else { s + 1 }) * 4) as DrawIdx;
            for (q0, q1) in [(0, 1), (1, 2), (2, 3)] {
                let (a0, a1, b0, b1) = (a + q0, a + q1, b + q0, b + q1);
                self.idx.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
            }
        }
        self.close_cmd();
    }

    // ---- paths ----

    pub fn path_clear(&mut self) {
        self.path.clear();
    }

    pub fn path_line_to(&mut self, p: Vec2) {
        self.path.push(p);
    }

    pub fn path_arc_to(&mut self, c: Vec2, radius: f32, a_min: f32, a_max: f32, mut segments: i32) {
        if radius <= 0.0 {
            self.path.push(c);
            return;
        }
        if segments <= 0 {
            // the circle's count, the arc's share of it, less a hair before rounding up
            let span = (a_max - a_min).abs();
            segments = f2i((self.circle_segments(radius) as f32 * span / (PI * 2.0) - 1e-3).ceil());
            if segments < 1 {
                segments = 1;
            }
        }
        let step = (a_max - a_min) / segments as f32;
        let (cd, sd) = (step.cos(), step.sin());
        let ri = radius * arc_push(segments, step.abs());
        let (mut cx, mut sy) = (a_min.cos(), a_min.sin());
        self.path.push(Vec2::new(c.x + cx * radius, c.y + sy * radius));
        for _ in 1..segments {
            let nx = cx * cd - sy * sd;
            sy = sy * cd + cx * sd;
            cx = nx;
            self.path.push(Vec2::new(c.x + cx * ri, c.y + sy * ri));
        }
        if segments > 0 {
            self.path.push(Vec2::new(c.x + a_max.cos() * radius, c.y + a_max.sin() * radius));
        }
    }

    pub fn path_rect(&mut self, a: Vec2, b: Vec2, r: Corners) {
        if !r.any() {
            self.path_line_to(a);
            self.path_line_to(Vec2::new(b.x, a.y));
            self.path_line_to(b);
            self.path_line_to(Vec2::new(a.x, b.y));
            return;
        }
        let r = fit_corners(b.x - a.x, b.y - a.y, r);
        let start = self.path.len();
        self.path_arc_to(Vec2::new(a.x + r.tl, a.y + r.tl), r.tl, PI, PI * 1.5, 0);
        self.path_arc_to(Vec2::new(b.x - r.tr, a.y + r.tr), r.tr, PI * 1.5, PI * 2.0, 0);
        self.path_arc_to(Vec2::new(b.x - r.br, b.y - r.br), r.br, 0.0, PI * 0.5, 0);
        self.path_arc_to(Vec2::new(a.x + r.bl, b.y - r.bl), r.bl, PI * 0.5, PI, 0);
        // drop repeated points, the closing one too
        let mut n = start;
        for i in start..self.path.len() {
            if n > start && (self.path[i].x - self.path[n - 1].x).abs() < 1e-3 && (self.path[i].y - self.path[n - 1].y).abs() < 1e-3 {
                continue;
            }
            self.path[n] = self.path[i];
            n += 1;
        }
        while n > start + 1 && (self.path[n - 1].x - self.path[start].x).abs() < 1e-3 && (self.path[n - 1].y - self.path[start].y).abs() < 1e-3 {
            n -= 1;
        }
        self.path.truncate(n);
    }

    pub fn path_bezier_quadratic_to(&mut self, c: Vec2, p: Vec2, mut segments: i32) {
        if self.path.is_empty() {
            self.path.push(c);
        }
        let p0 = *self.path.last().expect("a point");
        if segments <= 0 {
            segments = 16;
        }
        for i in 1..=segments {
            let t = i as f32 / segments as f32;
            let u = 1.0 - t;
            self.path.push(Vec2::new(u * u * p0.x + 2.0 * u * t * c.x + t * t * p.x, u * u * p0.y + 2.0 * u * t * c.y + t * t * p.y));
        }
    }

    pub fn path_bezier_cubic_to(&mut self, c0: Vec2, c1: Vec2, p: Vec2, mut segments: i32) {
        if self.path.is_empty() {
            self.path.push(c0);
        }
        let p0 = *self.path.last().expect("a point");
        if segments <= 0 {
            segments = 24;
        }
        for i in 1..=segments {
            let t = i as f32 / segments as f32;
            let u = 1.0 - t;
            let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.path.push(Vec2::new(w0 * p0.x + w1 * c0.x + w2 * c1.x + w3 * p.x, w0 * p0.y + w1 * c0.y + w2 * c1.y + w3 * p.y));
        }
    }

    pub fn path_fill_convex(&mut self, col: u32) {
        let p = std::mem::take(&mut self.path);
        self.add_convex_poly_filled(&p, col);
        self.path = p;
        self.path.clear();
    }

    pub fn path_stroke(&mut self, col: u32, closed: bool, thickness: f32) {
        let p = std::mem::take(&mut self.path);
        self.add_polyline(&p, col, closed, thickness);
        self.path = p;
        self.path.clear();
    }

    // ---- the primitives a screen is made of ----

    /// A plain rectangle has hard edges, and a thin one is drawn a whole number of pixels
    /// across (review 2026-11-15d); otherwise a rounded or turned one is a filled path.
    #[cfg(not(feature = "soft"))]
    pub fn add_rect_filled(&mut self, a: Vec2, b: Vec2, col: u32, r: Corners, flush: Flush) {
        if invisible(col) || b.x <= a.x || b.y <= a.y {
            return;
        }
        if !r.any() && self.xf.keeps_rects() {
            let (mut d0, mut d1) = if self.xf_flat { (a, b) } else { (self.xf.map(a), self.xf.map(b)) };
            let swapped = !self.xf_flat && self.xf.a == 0.0 && self.xf.d == 0.0;
            let (mut kx, mut ky) = if swapped { (flush.y as i32, flush.x as i32) } else { (flush.x as i32, flush.y as i32) };
            if d0.x > d1.x {
                std::mem::swap(&mut d0.x, &mut d1.x);
                kx = -kx;
            }
            if d0.y > d1.y {
                std::mem::swap(&mut d0.y, &mut d1.y);
                ky = -ky;
            }
            whole_rows(&mut d0.x, &mut d1.x, kx, false);
            let up = draw_shared().screen_rows_up && self.pass_stack.last().is_none_or(|&p| p == 0);
            whole_rows(&mut d0.y, &mut d1.y, ky, up);
            self.open_cmd();
            let uv = draw_shared().white_uv;
            let i = self.vtx_index();
            let mut al = (col >> 24) & 0xFF;
            if !self.alpha_flat {
                al = f2u(al as f32 * self.alpha + 0.5);
            }
            let pc = premul_a(col, al);
            self.bad += (d0.x + d0.y + d1.x + d1.y) * 0.0;
            for p in [Vec2::new(d0.x, d0.y), Vec2::new(d1.x, d0.y), Vec2::new(d1.x, d1.y), Vec2::new(d0.x, d1.y)] {
                self.vtx.push(DrawVert { pos: p, uv, col: pc });
            }
            self.idx.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
            self.close_cmd();
            return;
        }
        self.path_rect(a, b, r);
        self.path_fill_convex(col);
    }

    pub fn add_rect(&mut self, a: Vec2, b: Vec2, col: u32, r: Corners, thickness: f32) {
        if invisible(col) || thickness <= 0.0 || b.x <= a.x || b.y <= a.y {
            return;
        }
        let h = 0.5f32;
        let mut inner = r;
        for v in [&mut inner.tl, &mut inner.tr, &mut inner.br, &mut inner.bl] {
            if *v > 0.0 {
                *v -= h;
            }
        }
        self.path_rect(Vec2::new(a.x + h, a.y + h), Vec2::new(b.x - h, b.y - h), inner);
        self.path_stroke(col, true, thickness);
    }

    /// A rectangle and its border as one mesh (Rectangle); false, drawing nothing,
    /// for a border under one fringe wide.
    #[cfg(not(feature = "soft"))]
    pub fn add_rect_bordered(&mut self, a: Vec2, b: Vec2, r: Corners, bw: f32, fill: u32, col: u32) -> bool {
        if b.x <= a.x || b.y <= a.y {
            return true;
        }
        let aa = self.aa_size();
        if !(bw >= aa) {
            return false;
        }
        if invisible(col) {
            self.add_rect_filled(a, b, fill, r, Flush::default());
            return true;
        }
        let (w, h) = (b.x - a.x, b.y - a.y);
        if bw * 2.0 >= w || bw * 2.0 >= h {
            self.add_rect_filled(a, b, col, r, Flush::default());
            return true;
        }
        let r = fit_corners(w, h, r);
        let ai = Vec2::new(a.x + bw, a.y + bw);
        let bi = Vec2::new(b.x - bw, b.y - bw);
        let mut outer = std::mem::take(&mut self.grad_outer);
        let mut inner = std::mem::take(&mut self.grad_inner);
        let mut body_at = std::mem::take(&mut self.grad_band);
        let hf = aa * 0.5;
        self.normals.clear();
        outer.clear();
        inner.clear();
        body_at.clear();
        struct Corner {
            rad: f32,
            out_c: Vec2,
            in_c: Vec2,
            out_p: Vec2,
            in_p: Vec2,
            a0: f32,
            diag: Vec2,
        }
        let cs = [
            Corner { rad: r.tl, out_c: Vec2::new(a.x + r.tl, a.y + r.tl), in_c: Vec2::new(ai.x + (r.tl - bw).max(0.0), ai.y + (r.tl - bw).max(0.0)), out_p: a, in_p: ai, a0: PI, diag: Vec2::new(-1.0, -1.0) },
            Corner { rad: r.tr, out_c: Vec2::new(b.x - r.tr, a.y + r.tr), in_c: Vec2::new(bi.x - (r.tr - bw).max(0.0), ai.y + (r.tr - bw).max(0.0)), out_p: Vec2::new(b.x, a.y), in_p: Vec2::new(bi.x, ai.y), a0: PI * 1.5, diag: Vec2::new(1.0, -1.0) },
            Corner { rad: r.br, out_c: Vec2::new(b.x - r.br, b.y - r.br), in_c: Vec2::new(bi.x - (r.br - bw).max(0.0), bi.y - (r.br - bw).max(0.0)), out_p: b, in_p: bi, a0: 0.0, diag: Vec2::new(1.0, 1.0) },
            Corner { rad: r.bl, out_c: Vec2::new(a.x + r.bl, b.y - r.bl), in_c: Vec2::new(ai.x + (r.bl - bw).max(0.0), bi.y - (r.bl - bw).max(0.0)), out_p: Vec2::new(a.x, b.y), in_p: Vec2::new(ai.x, bi.y), a0: PI * 0.5, diag: Vec2::new(-1.0, 1.0) },
        ];
        for k in &cs {
            if k.rad <= 0.0 {
                outer.push(k.out_p);
                inner.push(k.in_p);
                self.normals.push(k.diag);
                body_at.push(Vec2::new(k.in_p.x - k.diag.x * hf, k.in_p.y - k.diag.y * hf));
                continue;
            }
            let ri = (k.rad - bw).max(0.0);
            let sharp_in = ri < hf;
            let mut segs = f2i((self.circle_segments(k.rad) as f32 * 0.25).ceil());
            if segs < 1 {
                segs = 1;
            }
            let push = arc_push(segs, PI * 0.5 / segs as f32);
            for j in 0..=segs {
                let t = k.a0 + PI * 0.5 * j as f32 / segs as f32;
                let nv = Vec2::new(t.cos(), t.sin());
                let m = if j == 0 || j == segs { 1.0 } else { push };
                outer.push(Vec2::new(k.out_c.x + nv.x * k.rad * m, k.out_c.y + nv.y * k.rad * m));
                let q = Vec2::new(k.in_c.x + nv.x * ri * m, k.in_c.y + nv.y * ri * m);
                inner.push(q);
                self.normals.push(nv);
                body_at.push(if sharp_in { Vec2::new(k.in_p.x - k.diag.x * hf, k.in_p.y - k.diag.y * hf) } else { Vec2::new(q.x - nv.x * hf, q.y - nv.y * hf) });
            }
        }
        // four rails, outside in: clear, the border, the border, the fill (or clear)
        self.open_cmd();
        let n = outer.len();
        let uv = draw_shared().white_uv;
        let colt = col_clear(col);
        let body = !invisible(fill);
        let base = self.vtx_index();
        for i in 0..n {
            let (o, q, d) = (outer[i], inner[i], self.normals[i]);
            self.prim_vtx(Vec2::new(o.x + d.x * hf, o.y + d.y * hf), uv, colt);
            self.prim_vtx(Vec2::new(o.x - d.x * hf, o.y - d.y * hf), uv, col);
            self.prim_vtx(Vec2::new(q.x + d.x * hf, q.y + d.y * hf), uv, col);
            self.prim_vtx(body_at[i], uv, if body { fill } else { colt });
        }
        let mut i0 = n - 1;
        for i1 in 0..n {
            let (p0, p1) = (base + (i0 * 4) as DrawIdx, base + (i1 * 4) as DrawIdx);
            for k in 0..3 {
                self.idx.extend_from_slice(&[p0 + k, p1 + k, p1 + k + 1, p0 + k, p1 + k + 1, p0 + k + 1]);
            }
            i0 = i1;
        }
        if body {
            convex_indices(&mut self.idx, &mut self.ring, base + 3, 4, n as i32);
        }
        self.close_cmd();
        self.grad_outer = outer;
        self.grad_inner = inner;
        self.grad_band = body_at;
        true
    }

    pub fn add_line(&mut self, a: Vec2, b: Vec2, col: u32, thickness: f32) {
        if invisible(col) {
            return;
        }
        self.path_line_to(Vec2::new(a.x + 0.5, a.y + 0.5));
        self.path_line_to(Vec2::new(b.x + 0.5, b.y + 0.5));
        self.path_stroke(col, false, thickness);
    }

    pub fn add_circle_filled(&mut self, centre: Vec2, radius: f32, col: u32, mut segments: i32) {
        if invisible(col) || radius <= 0.0 {
            return;
        }
        if segments <= 0 {
            segments = self.circle_segments(radius);
        }
        if segments < 3 {
            segments = 3;
        }
        let step = (PI * 2.0) / segments as f32;
        let rr = radius * ring_push(step);
        for i in 0..segments {
            let t = step * i as f32;
            self.path.push(Vec2::new(centre.x + t.cos() * rr, centre.y + t.sin() * rr));
        }
        self.path_fill_convex(col);
    }

    pub fn add_triangle_filled(&mut self, a: Vec2, b: Vec2, c: Vec2, col: u32) {
        if invisible(col) {
            return;
        }
        self.path_line_to(a);
        self.path_line_to(b);
        self.path_line_to(c);
        self.path_fill_convex(col);
    }

    pub fn add_image(&mut self, tex: TextureId, a: Vec2, b: Vec2, uv0: Vec2, uv1: Vec2, tint: u32) {
        if invisible(tint) || tex == 0 {
            return;
        }
        self.push_texture(tex);
        self.open_cmd();
        self.prim_rect_uv(a, b, uv0, uv1, tint);
        self.close_cmd();
        self.pop_texture();
    }

    pub fn add_image_quad(&mut self, tex: TextureId, p: &[Vec2; 4], uv: &[Vec2; 4], tint: u32) {
        if invisible(tint) || tex == 0 {
            return;
        }
        self.push_texture(tex);
        self.open_cmd();
        self.prim_quad_uv(p, uv, tint);
        self.close_cmd();
        self.pop_texture();
    }
}

/// A run's clip at `origin` inside `around`; an empty one as zeros.
fn replay_clip(run: &Run, around: ClipRect, origin: Vec2) -> ClipRect {
    let mut c = around;
    if run.own_clip {
        c.x0 = c.x0.max(run.clip.x0 + origin.x);
        c.y0 = c.y0.max(run.clip.y0 + origin.y);
        c.x1 = c.x1.min(run.clip.x1 + origin.x);
        c.y1 = c.y1.min(run.clip.y1 + origin.y);
    }
    if c.empty() { ClipRect::default() } else { c }
}
