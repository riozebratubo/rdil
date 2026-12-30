//! The draw list (DIL's dil_draw.h / dil_draw.cpp).
//!
//! Everything rdil paints goes through here: filled and stroked rectangles with rounded
//! corners, anti-aliased paths, textured quads for glyphs and pictures, and a clip stack.
//! What comes out is a vertex buffer, an index buffer and a list of commands, which the
//! GPU backends draw. Coordinates are framebuffer pixels, origin top left; colours are
//! packed 0xAABBGGRR, straight when handed in and premultiplied in a vertex.
//!
//! The arithmetic is DIL's statement for statement, in f32 where DIL is in float, so a
//! list is DIL's byte for byte (`tools/draw-parity`). DIL's process-wide state
//! (draw_shared(), the texture versions, the variant registry) is thread-local (D16), and
//! an item is named by a [`LayerKey`] where DIL takes its address.

mod damage;
mod list;

pub use damage::{CachedLayerSlot, DamageTracker, FrameDamage, HeldTarget, LayerPlan, give_layer_plan, layer_identity, layer_keys, match_layers, match_layers_in, solid_color_at, take_layer_plan};
pub use list::{DrawList, Flush, ReplaySpan};

use std::cell::{Cell, RefCell};

/// `(int) f` as x86's cvttss2si: toward zero, i32::MIN out of range or NaN.
#[inline]
pub(crate) fn f2i(f: f32) -> i32 {
    if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 { i32::MIN } else { f as i32 }
}

/// `(uint32_t) f` as MSVC's x64 code does it: a 64-bit cvttss2si, then the low 32 bits.
#[inline]
pub(crate) fn f2u(f: f32) -> u32 {
    let i: i64 = if f.is_nan() || f >= 9.223_372e18 || f < -9.223_372e18 { i64::MIN } else { f as i64 };
    i as u32
}

pub const PI: f32 = std::f32::consts::PI;

/// A position or offset in framebuffer pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Vec2 {
        Vec2 { x, y }
    }
}

impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, b: Vec2) -> Vec2 {
        Vec2::new(self.x + b.x, self.y + b.y)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, b: Vec2) -> Vec2 {
        Vec2::new(self.x - b.x, self.y - b.y)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, s: f32) -> Vec2 {
        Vec2::new(self.x * s, self.y * s)
    }
}

/// A 2D affine transform: x' = a x + c y + tx, y' = b x + d y + ty. `outer * inner`: the
/// right-hand one acts on the point first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat2D {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Default for Mat2D {
    fn default() -> Mat2D {
        Mat2D { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 }
    }
}

impl Mat2D {
    pub fn identity(&self) -> bool {
        self.a == 1.0 && self.b == 0.0 && self.c == 0.0 && self.d == 1.0 && self.tx == 0.0 && self.ty == 0.0
    }
    /// No rotation and no skew.
    pub fn axis_aligned(&self) -> bool {
        self.b == 0.0 && self.c == 0.0
    }
    /// An upright rectangle comes out upright: the above, or turned by a quarter turn.
    pub fn keeps_rects(&self) -> bool {
        (self.b == 0.0 && self.c == 0.0) || (self.a == 0.0 && self.d == 0.0)
    }
    pub fn map(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.a * p.x + self.c * p.y + self.tx, self.b * p.x + self.d * p.y + self.ty)
    }
    /// How much it changes lengths, on average: the square root of the area it multiplies by.
    pub fn length_scale(&self) -> f32 {
        let det = (self.a * self.d - self.b * self.c).abs();
        if det > 0.0 { det.sqrt() } else { 1.0 }
    }
    pub fn translate(dx: f32, dy: f32) -> Mat2D {
        Mat2D { tx: dx, ty: dy, ..Mat2D::default() }
    }
    pub fn scaling(sx: f32, sy: f32) -> Mat2D {
        Mat2D { a: sx, d: sy, ..Mat2D::default() }
    }
    /// A quarter turn is exact (review 2026-11-15d), within 0.001 of a degree.
    pub fn rotation(degrees: f32) -> Mat2D {
        let r = degrees * (PI / 180.0);
        let (mut s, mut c) = (r.sin(), r.cos());
        let q = degrees / 90.0;
        let n = (q + 0.5).floor();
        if (q - n).abs() < 1.2e-5 && n.abs() < 1.0e6 {
            let k = (n as i64) & 3;
            s = match k {
                1 => 1.0,
                3 => -1.0,
                _ => 0.0,
            };
            c = match k {
                0 => 1.0,
                2 => -1.0,
                _ => 0.0,
            };
        }
        Mat2D { a: c, c: -s, b: s, d: c, tx: 0.0, ty: 0.0 }
    }
    /// `m` about the point `o`.
    pub fn around(o: Vec2, m: &Mat2D) -> Mat2D {
        Mat2D::translate(o.x, o.y) * *m * Mat2D::translate(-o.x, -o.y)
    }
    /// None when it collapses the plane to a line or a point.
    pub fn invert(&self) -> Option<Mat2D> {
        let m = self;
        let det = m.a * m.d - m.b * m.c;
        if det == 0.0 {
            return None;
        }
        let inv = 1.0 / det;
        Some(Mat2D { a: m.d * inv, b: -m.b * inv, c: -m.c * inv, d: m.a * inv, tx: (m.c * m.ty - m.d * m.tx) * inv, ty: (m.b * m.tx - m.a * m.ty) * inv })
    }
}

impl std::ops::Mul for Mat2D {
    type Output = Mat2D;
    fn mul(self, i: Mat2D) -> Mat2D {
        let o = self;
        Mat2D { a: o.a * i.a + o.c * i.b, b: o.b * i.a + o.d * i.b, c: o.a * i.c + o.c * i.d, d: o.b * i.c + o.d * i.d, tx: o.a * i.tx + o.c * i.ty + o.tx, ty: o.b * i.tx + o.d * i.ty + o.ty }
    }
}

/// A projective map, row-major.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    pub m: [f32; 9],
}

impl Default for Mat3 {
    fn default() -> Mat3 {
        Mat3 { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] }
    }
}

impl Mat3 {
    pub fn map(&self, p: Vec2) -> Vec2 {
        let m = &self.m;
        let w = m[6] * p.x + m[7] * p.y + m[8];
        let k = if w > 1e-6 || w < -1e-6 { 1.0 / w } else { 1e6 };
        Vec2::new((m[0] * p.x + m[1] * p.y + m[2]) * k, (m[3] * p.x + m[4] * p.y + m[5]) * k)
    }
    pub fn affine(&self) -> bool {
        self.m[6] == 0.0 && self.m[7] == 0.0 && self.m[8] == 1.0
    }
    pub fn of(a: &Mat2D) -> Mat3 {
        Mat3 { m: [a.a, a.c, a.tx, a.b, a.d, a.ty, 0.0, 0.0, 1.0] }
    }
}

/// The four corner radii, clockwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl Corners {
    pub const fn all(v: f32) -> Corners {
        Corners { tl: v, tr: v, br: v, bl: v }
    }
    pub const fn new(tl: f32, tr: f32, br: f32, bl: f32) -> Corners {
        Corners { tl, tr, br, bl }
    }
    pub fn any(&self) -> bool {
        self.tl > 0.0 || self.tr > 0.0 || self.br > 0.0 || self.bl > 0.0
    }
}

/// The radii a w x h rectangle is drawn with: none below 0, none past half the shorter
/// side, each on its own.
pub fn fit_corners(w: f32, h: f32, r: Corners) -> Corners {
    let mut m = (if w < h { w } else { h }) * 0.5;
    m = if m > 0.0 { m } else { 0.0 };
    let fit = |v: f32| {
        if v < 0.0 {
            0.0
        } else if v > m {
            m
        } else {
            v
        }
    };
    Corners::new(fit(r.tl), fit(r.tr), fit(r.br), fit(r.bl))
}

/// x * a / 255, rounded, exactly, for bytes.
#[inline]
pub(crate) fn mul255(x: u32, a: u32) -> u32 {
    let t = x.wrapping_mul(a).wrapping_add(128);
    (t + (t >> 8)) >> 8
}

/// `n` straight RGBA pixels premultiplied, `src` into `dst` (which may be the same: use
/// [`premultiply_rgba_in_place`]).
pub fn premultiply_rgba(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0.iter_mut()) {
        let a = s[3] as u32;
        if a == 255 {
            d[..3].copy_from_slice(&s[..3]);
        } else {
            for k in 0..3 {
                d[k] = mul255(s[k] as u32, a) as u8;
            }
        }
        d[3] = a as u8;
    }
}

pub fn premultiply_rgba_in_place(px: &mut [u8]) {
    for d in px.as_chunks_mut::<4>().0.iter_mut() {
        let a = d[3] as u32;
        if a != 255 {
            for k in 0..3 {
                d[k] = mul255(d[k] as u32, a) as u8;
            }
        }
    }
}

/// A clip rectangle as two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl ClipRect {
    pub const fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> ClipRect {
        ClipRect { x0, y0, x1, y1 }
    }
    pub fn empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    /// The rectangle in a frame `fb_h` rows high as EGL's damage calls and glScissor take
    /// it: x, y (rows counted from the bottom), width, height -- whole pixels, rounded
    /// outward. One conversion for every host that draws through GL.
    pub fn gl_rect(&self, fb_h: i32) -> [i32; 4] {
        let (x, y1) = (self.x0.floor() as i32, self.y1.ceil() as i32);
        [x, fb_h - y1, self.x1.ceil() as i32 - x, y1 - self.y0.floor() as i32]
    }
}

/// A texture as the backend knows it; 0 is none.
pub type TextureId = u32;
pub type DrawIdx = u32;

/// An item's name where DIL takes its address (D16): 0 is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerKey(pub u64);

impl LayerKey {
    pub const NONE: LayerKey = LayerKey(0);
    pub fn is_some(self) -> bool {
        self.0 != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct DrawVert {
    pub pos: Vec2,
    pub uv: Vec2,
    pub col: u32,
}

// The one vertex format, as the backends upload it: twenty bytes, nothing between.
const _: () = assert!(core::mem::size_of::<Vec2>() == 8 && core::mem::size_of::<DrawVert>() == 20 && core::mem::align_of::<DrawVert>() == 4);
// SAFETY: #[repr(C)], two f32, no padding (asserted above).
unsafe impl rdil_core::pod::Pod for Vec2 {}
// SAFETY: #[repr(C)], four f32 and a u32, no padding (asserted above).
unsafe impl rdil_core::pod::Pod for DrawVert {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum EffectKind {
    #[default]
    None,
    Blur,
    Shadow,
    Colorize,
    Brightness,
    Contrast,
    Custom,
    Saturation,
    Desaturate,
    ColorOverlay,
    Gamma,
    OpacityMask,
    InnerShadow,
}

/// How far a blur of `radius` reaches, as a multiple of it.
pub const BLUR_REACH: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectParams {
    pub kind: EffectKind,
    pub radius: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub color: u32,
    pub amount: f32,
    pub program: i32,
    pub custom: i16,
}

impl Default for EffectParams {
    fn default() -> EffectParams {
        EffectParams { kind: EffectKind::None, radius: 0.0, offset_x: 0.0, offset_y: 0.0, color: 0xFF00_0000, amount: 0.0, program: -1, custom: -1 }
    }
}

impl EffectParams {
    pub fn any(&self) -> bool {
        self.kind != EffectKind::None
    }
}

/// What a ShaderEffect reads past its layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CustomEffect {
    pub u: [f32; 16],
    pub tex: [TextureId; 3],
    pub key: [LayerKey; 3],
    pub vertex: i32,
    pub mesh_w: i32,
    pub mesh_h: i32,
    pub dp: f32,
}

impl Default for CustomEffect {
    fn default() -> CustomEffect {
        CustomEffect { u: [0.0; 16], tex: [0; 3], key: [LayerKey::NONE; 3], vertex: -1, mesh_w: 1, mesh_h: 1, dp: 1.0 }
    }
}

/// The grid a vertex stage runs over: x, y in dp, then u, v; six vertices a
/// cell.
pub fn effect_mesh(ce: &CustomEffect, w: i32, h: i32, out: &mut Vec<f32>) {
    let mw = if ce.mesh_w < 1 { 1 } else { ce.mesh_w };
    let mh = if ce.mesh_h < 1 { 1 } else { ce.mesh_h };
    let k = if ce.dp > 0.0 { 1.0 / ce.dp } else { 1.0 };
    let (ww, hh) = (w as f32 * k, h as f32 * k);
    out.clear();
    out.reserve(mw as usize * mh as usize * 24);
    let mut put = |i: i32, j: i32| {
        let (u, v) = (i as f32 / mw as f32, j as f32 / mh as f32);
        out.extend_from_slice(&[u * ww, v * hh, u, v]);
    };
    for j in 0..mh {
        for i in 0..mw {
            put(i, j);
            put(i + 1, j);
            put(i + 1, j + 1);
            put(i + 1, j + 1);
            put(i, j + 1);
            put(i, j);
        }
    }
}

/// `m`, a column-major 4x4 to clip space from target pixels, made to take dp.
pub fn scale_columns_dp(m: &mut [f32; 16], dp: f32) {
    for k in 0..4 {
        m[k] *= dp;
        m[4 + k] *= dp;
    }
}

/// A command's shader when it is not the main one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Variant {
    #[default]
    None,
    Gradient,
    RoundClip,
    BlendShader,
    ColorMatrix,
    OpacityMask,
    InnerShadow,
    Pattern,
    BoxShadow,
    SdfText,
    LcdText,
}

pub const VARIANT_COUNT: usize = 11;

/// A variant a recording may keep.
pub fn variant_replays(v: Variant) -> bool {
    matches!(v, Variant::BoxShadow | Variant::SdfText | Variant::LcdText)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VariantParams {
    pub p: [f32; 16],
}

impl VariantParams {
    /// The bytes, as DIL's memcmp and hashes read them.
    pub(crate) fn same_bytes(&self, o: &VariantParams) -> bool {
        self.p.iter().zip(&o.p).all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

/// A variant's shaders for every backend, registered by the feature that draws with it.
#[derive(Clone, Copy, Debug, Default)]
pub struct VariantShader {
    pub glsl: Option<&'static str>,
    pub d3d11: Option<&'static [u8]>,
    pub spirv: Option<&'static [u32]>,
    pub msl: Option<&'static str>,
    pub msl_entry: Option<&'static str>,
}

thread_local! {
    static VARIANTS: Cell<[Option<&'static VariantShader>; VARIANT_COUNT]> = const { Cell::new([None; VARIANT_COUNT]) };
}

pub fn register_variant_shader(v: Variant, s: Option<&'static VariantShader>) {
    let i = v as usize;
    if i > 0 && i < VARIANT_COUNT {
        VARIANTS.with(|t| {
            let mut a = t.get();
            a[i] = s;
            t.set(a);
        });
    }
}

pub fn variant_shader(v: Variant) -> Option<&'static VariantShader> {
    let i = v as usize;
    if i > 0 && i < VARIANT_COUNT { VARIANTS.with(|t| t.get()[i]) } else { None }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Sampler {
    #[default]
    Linear,
    Nearest,
    Mipmap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
    Darken,
    Lighten,
    Overlay,
    SoftLight,
    HardLight,
    ColorDodge,
    ColorBurn,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    SourceIn,
    SourceOut,
    SourceAtop,
    DestinationOver,
    DestinationIn,
    DestinationOut,
    DestinationAtop,
    Xor,
    Copy,
    Clear,
    Destination,
}

pub fn blend_needs_shader(m: BlendMode) -> bool {
    m == BlendMode::Darken || m == BlendMode::Lighten || (m >= BlendMode::Overlay && m <= BlendMode::Luminosity)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendFactor {
    Zero,
    One,
    SrcAlpha,
    OneMinusSrcAlpha,
    DstAlpha,
    OneMinusDstAlpha,
}

/// A Porter-Duff mode's (source, destination) factors, premultiplied; None for any other.
pub fn porter_duff(m: BlendMode) -> Option<(BlendFactor, BlendFactor)> {
    use BlendFactor as F;
    Some(match m {
        BlendMode::SourceIn => (F::DstAlpha, F::Zero),
        BlendMode::SourceOut => (F::OneMinusDstAlpha, F::Zero),
        BlendMode::SourceAtop => (F::DstAlpha, F::OneMinusSrcAlpha),
        BlendMode::DestinationOver => (F::OneMinusDstAlpha, F::One),
        BlendMode::DestinationIn => (F::Zero, F::SrcAlpha),
        BlendMode::DestinationOut => (F::Zero, F::OneMinusSrcAlpha),
        BlendMode::DestinationAtop => (F::OneMinusDstAlpha, F::SrcAlpha),
        BlendMode::Xor => (F::OneMinusDstAlpha, F::OneMinusSrcAlpha),
        BlendMode::Copy => (F::One, F::Zero),
        BlendMode::Clear => (F::Zero, F::Zero),
        BlendMode::Destination => (F::Zero, F::One),
        _ => return None,
    })
}

/// The region of the target under a quad, for a blend that reads the backdrop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackdropRegion {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[allow(clippy::too_many_arguments)]
pub fn backdrop_region(p0: Vec2, p1: Vec2, p3: Vec2, sx0: i32, sy0: i32, sx1: i32, sy1: i32, tw: i32, th: i32) -> Option<BackdropRegion> {
    let p2 = Vec2::new(p1.x + p3.x - p0.x, p1.y + p3.y - p0.y);
    let x0 = p0.x.min(p1.x).min(p2.x.min(p3.x));
    let y0 = p0.y.min(p1.y).min(p2.y.min(p3.y));
    let x1 = p0.x.max(p1.x).max(p2.x.max(p3.x));
    let y1 = p0.y.max(p1.y).max(p2.y.max(p3.y));
    let (mut ix0, mut iy0, mut ix1, mut iy1) = (f2i(x0.floor()), f2i(y0.floor()), f2i(x1.ceil()), f2i(y1.ceil()));
    ix0 = ix0.max(sx0).max(0);
    iy0 = iy0.max(sy0).max(0);
    ix1 = ix1.min(sx1).min(tw);
    iy1 = iy1.min(sy1).min(th);
    if ix1 <= ix0 || iy1 <= iy0 {
        return None;
    }
    Some(BackdropRegion { x: ix0, y: iy0, w: ix1 - ix0, h: iy1 - iy0 })
}

#[allow(clippy::too_many_arguments)]
pub fn backdrop_params(m: BlendMode, p0: Vec2, p1: Vec2, p3: Vec2, r: &BackdropRegion, cw: i32, ch: i32, flip: bool) -> VariantParams {
    let (kx, ky) = (1.0 / cw as f32, 1.0 / ch as f32);
    let ex = Vec2::new(p1.x - p0.x, p1.y - p0.y);
    let ey = Vec2::new(p3.x - p0.x, p3.y - p0.y);
    let mut vp = VariantParams::default();
    vp.p[0] = m as i32 as f32;
    vp.p[4] = ex.x * kx;
    vp.p[5] = ey.x * kx;
    vp.p[8] = (p0.x - r.x as f32) * kx;
    if !flip {
        vp.p[6] = ex.y * ky;
        vp.p[7] = ey.y * ky;
        vp.p[9] = (p0.y - r.y as f32) * ky;
    } else {
        vp.p[6] = -ex.y * ky;
        vp.p[7] = -ey.y * ky;
        vp.p[9] = ((r.y + r.h) as f32 - p0.y) * ky;
    }
    vp
}

/// What a command does with the stencil (stencil-then-cover fills).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum StencilMode {
    #[default]
    None,
    FillNonZero,
    FillEvenOdd,
    Fringe,
    CoverNonZero,
    CoverEvenOdd,
}

/// A function that draws a layer back as a grid of cells under a projection.
pub type GridFn = fn(dl: &mut DrawList, m: &Mat3, box_: ClipRect, tint: u32);

/// How a layer is drawn back into the pass above it.
#[derive(Clone, Copy, Debug, Default)]
pub struct LayerBack {
    pub sampler: Sampler,
    pub hide: bool,
    pub round_clip: bool,
    pub clip: ClipRect,
    pub radii: Corners,
    pub blend: BlendMode,
    pub variant: Variant,
    pub vp: VariantParams,
    pub tex1: LayerKey,
    pub map_frame: bool,
    pub proj: Option<Mat3>,
    pub grid: Option<GridFn>,
    pub uv_offset: bool,
    pub over: ClipRect,
}

/// A run of indices sharing a clip, a texture and a pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawCmd {
    pub clip: ClipRect,
    pub tex: TextureId,
    pub idx_offset: u32,
    pub elem_count: u32,
    pub pass: i32,
    pub tex_pass: i32,
    pub effect: EffectParams,
    pub variant: Variant,
    pub vparams: i16,
    pub sampler: Sampler,
    pub blend: BlendMode,
    pub tex1: LayerKey,
    pub stencil: StencilMode,
    /// What the run is of: `idx_offset` and `elem_count` are then the first item and how
    /// many, in the list's array of that kind (indices for Mesh, which is all a build
    /// without the `soft` feature ever makes).
    pub kind: ItemKind,
    /// Items drawn through a variant that reads uv: the map from a device pixel to it
    /// (`DrawList::item_uvmaps()`), -1 for none, -2 for one that is not numbers.
    pub uvmap: i16,
}

impl Default for DrawCmd {
    fn default() -> DrawCmd {
        DrawCmd {
            clip: ClipRect::default(),
            tex: 0,
            idx_offset: 0,
            elem_count: 0,
            pass: 0,
            tex_pass: -1,
            effect: EffectParams::default(),
            variant: Variant::None,
            vparams: -1,
            sampler: Sampler::Linear,
            blend: BlendMode::Normal,
            tex1: LayerKey::NONE,
            stencil: StencilMode::None,
            kind: ItemKind::Mesh,
            uvmap: -1,
        }
    }
}

/// A subtree drawn into a texture of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawPass {
    pub box_: ClipRect,
    pub depth: i32,
    pub scratch: i32,
    pub tex_w: i32,
    pub tex_h: i32,
    pub back_box: ClipRect,
    pub mipmap: bool,
    pub id: LayerKey,
    pub stencil: bool,
}

/// The depths `passes` are at, each once, deepest first.
pub fn pass_levels(passes: &[DrawPass], out: &mut Vec<i32>) {
    out.clear();
    for p in passes {
        let mut at = 0;
        while at < out.len() && out[at] > p.depth {
            at += 1;
        }
        if at == out.len() || out[at] != p.depth {
            out.insert(at, p.depth);
        }
    }
}

/// One colour at one place along a gradient's axis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GradientStop {
    pub at: f32,
    pub col: u32,
}

/// A linear gradient: `angle` degrees clockwise from top-to-bottom.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gradient<'s> {
    pub stops: &'s [GradientStop],
    pub angle: f32,
}

impl Gradient<'_> {
    pub fn any(&self) -> bool {
        !self.stops.is_empty()
    }
    pub(crate) fn count(&self) -> usize {
        self.stops.len()
    }
}

/// Stops by position, stable.
pub fn sort_stops(s: &mut [GradientStop]) {
    for i in 1..s.len() {
        let mut j = i;
        while j > 0 && s[j - 1].at > s[j].at {
            s.swap(j, j - 1);
            j -= 1;
        }
    }
}

/// What every draw list needs to know and none owns (DIL's draw_shared(), thread-local).
#[derive(Clone, Copy, Debug)]
pub struct DrawShared {
    pub white_tex: TextureId,
    pub white_uv: Vec2,
    pub fringe: f32,
    pub circle_max_error: f32,
    pub before_render: Option<fn()>,
    pub gl_keep_host_state: bool,
    pub touch_texture: Option<fn(TextureId)>,
    pub partial: bool,
    pub damage: ClipRect,
    pub clear: [f32; 4],
    pub partial_clear: bool,
    pub screen_rows_up: bool,
}

impl Default for DrawShared {
    fn default() -> DrawShared {
        DrawShared {
            white_tex: 0,
            white_uv: Vec2::default(),
            fringe: 1.0,
            circle_max_error: 0.15,
            before_render: None,
            gl_keep_host_state: true,
            touch_texture: None,
            partial: false,
            damage: ClipRect::default(),
            clear: [0.0, 0.0, 0.0, 1.0],
            partial_clear: true,
            screen_rows_up: false,
        }
    }
}

thread_local! {
    static SHARED: Cell<Option<DrawShared>> = const { Cell::new(None) };
    static LIST_BEGINS: Cell<u64> = const { Cell::new(0) };
    static TEX_VER: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static TEX_CLOCK: Cell<u32> = const { Cell::new(0) };
    static TEX_QUIET: Cell<bool> = const { Cell::new(false) };
}

/// This thread's shared draw state.
pub fn draw_shared() -> DrawShared {
    SHARED.with(|s| s.get().unwrap_or_default())
}

/// Changes this thread's shared draw state.
pub fn set_draw_shared(f: impl FnOnce(&mut DrawShared)) {
    SHARED.with(|s| {
        let mut v = s.get().unwrap_or_default();
        f(&mut v);
        s.set(Some(v));
    });
}

/// How many draw lists have been begun on this thread.
pub fn draw_list_begins() -> u64 {
    LIST_BEGINS.with(Cell::get)
}

pub(crate) fn count_list_begin() {
    LIST_BEGINS.with(|c| c.set(c.get() + 1));
}

/// What a backend calls at the top of render().
pub fn run_before_render() {
    if let Some(f) = draw_shared().before_render {
        f();
    }
}

// Items (the software renderer's build, DIL's dil_draw.h "Items"). With the `soft`
// feature the draw list keeps what it was asked for rather than the triangles a GPU
// wants: a command is a run of one kind of item, in device pixels, the transform in force
// applied and the colour premultiplied and faded. Only what is written a vertex at a time
// (prim_vtx) is still a mesh. Without the feature every command is a Mesh and the arrays
// below stay empty.

/// What a command is a run of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ItemKind {
    /// indices into `vertices()`: triangles
    #[default]
    Mesh,
    /// `ItemRect`: upright, hard-edged, one colour
    Rects,
    /// `ItemQuad`: an upright rectangle of the command's texture
    Quads,
    /// `ItemShape`: anti-aliased, by coverage
    Shapes,
}

/// A pixel is drawn when its centre is inside, as a GPU fills a quad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub col: u32,
}

/// uv runs from (u0, v0) at the top-left corner to (u1, v1) at the bottom-right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemQuad {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub col: u32,
}

/// A linear gradient as the renderer reads it: t = tx * x + ty * y + t0 at a pixel,
/// between the premultiplied stops `first..first + count` of `DrawList::item_stops()`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemBrush {
    pub tx: f32,
    pub ty: f32,
    pub t0: f32,
    pub first: u32,
    pub count: u32,
}

/// Which shape an `ItemShape` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ShapeKind {
    /// the box x0..y1 with radii `r` (tl, tr, br, bl), and a border inside it
    #[default]
    RoundRect,
    /// the closed outline `first..first + count` of `DrawList::item_points()`
    Poly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemShape {
    pub kind: ShapeKind,
    /// Poly: filled where the outline winds an odd number of times
    pub even_odd: bool,
    /// an `ItemBrush` for the fill, or -1: `col`
    pub brush: i16,
    pub col: u32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub r: [f32; 4],
    pub border: f32,
    pub border_col: u32,
    pub first: u32,
    pub count: u32,
}

impl Default for ItemShape {
    fn default() -> ItemShape {
        ItemShape { kind: ShapeKind::RoundRect, even_odd: false, brush: -1, col: 0, x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0, r: [0.0; 4], border: 0.0, border_col: 0, first: 0, count: 0 }
    }
}

/// What a subtree painted, kept to be drawn again (DrawList::record_begin()).
#[derive(Clone, Debug, Default)]
pub struct DrawRecording {
    pub vtx: Vec<DrawVert>,
    pub idx: Vec<DrawIdx>,
    pub runs: Vec<Run>,
    pub vps: Vec<VariantParams>,
    // the items, as the list holds them, relative to the same corner
    pub rects: Vec<ItemRect>,
    pub quads: Vec<ItemQuad>,
    pub shapes: Vec<ItemShape>,
    pub points: Vec<Vec2>,
    pub brushes: Vec<ItemBrush>,
    pub stops: Vec<GradientStop>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub clip: ClipRect,
    pub own_clip: bool,
    pub tex: TextureId,
    pub count: u32,
    pub sampler: Sampler,
    pub blend: BlendMode,
    pub variant: Variant,
    /// its variant's parameters in the recording's `vps`, or -1
    pub vp: i16,
    /// what `count` is of
    pub kind: ItemKind,
}

impl Default for Run {
    fn default() -> Run {
        Run { clip: ClipRect::default(), own_clip: false, tex: 0, count: 0, sampler: Sampler::Linear, blend: BlendMode::Normal, variant: Variant::None, vp: -1, kind: ItemKind::Mesh }
    }
}

impl DrawRecording {
    pub fn bytes(&self) -> usize {
        self.vtx.capacity() * std::mem::size_of::<DrawVert>()
            + self.idx.capacity() * 4
            + self.runs.capacity() * std::mem::size_of::<Run>()
            + self.vps.capacity() * std::mem::size_of::<VariantParams>()
            + self.rects.capacity() * std::mem::size_of::<ItemRect>()
            + self.quads.capacity() * std::mem::size_of::<ItemQuad>()
            + self.shapes.capacity() * std::mem::size_of::<ItemShape>()
            + self.points.capacity() * std::mem::size_of::<Vec2>()
            + self.brushes.capacity() * std::mem::size_of::<ItemBrush>()
            + self.stops.capacity() * std::mem::size_of::<GradientStop>()
    }
}

/// Where a recording began.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecordMark {
    pub vtx: usize,
    pub idx: usize,
    pub cmds: usize,
    pub passes: usize,
    pub shaders: usize,
    pub vparams: usize,
    pub customs: usize,
    pub last: DrawCmd,
    pub sealed: bool,
    pub rects: usize,
    pub quads: usize,
    pub shapes: usize,
    pub points: usize,
    pub brushes: usize,
    pub stops: usize,
    pub uvmaps: usize,
}

/// A texture was made or rewritten: its version moves.
pub fn note_texture(t: TextureId) {
    if TEX_QUIET.with(Cell::get) || t == 0 || t >= (1 << 22) {
        return;
    }
    let clock = TEX_CLOCK.with(|c| {
        let mut v = c.get().wrapping_add(1);
        if v == 0 {
            v = 1;
        }
        c.set(v);
        v
    });
    TEX_VER.with(|v| {
        let mut v = v.borrow_mut();
        if v.len() <= t as usize {
            v.resize(t as usize + 1 + 64, 0);
        }
        v[t as usize] = clock;
    });
}

pub fn texture_version(t: TextureId) -> u32 {
    TEX_VER.with(|v| v.borrow().get(t as usize).copied().unwrap_or(0))
}

pub fn texture_clock() -> u32 {
    TEX_CLOCK.with(Cell::get)
}

pub fn quiet_texture_notes(on: bool) {
    TEX_QUIET.with(|q| q.set(on));
}
