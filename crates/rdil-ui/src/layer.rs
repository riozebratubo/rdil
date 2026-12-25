//! `layer.*`, ShaderEffect and MultiEffect (dil.h's LayerAttached, ShaderEffectDef,
//! dil_effects, dil_shader_effect): what an item asks a layer of its own for, and what that
//! layer's pixels go through on their way back.
//!
//! Here too: the drawing of a layer around an item (the layered part of Item::render), and
//! the items MultiEffect, ShaderEffectSource and RectangularShadow.
//!
//! DIL points `fx_ops` at the code for what the backend's one effect cannot do, so that an
//! app without it links none; here [`LayerAttached::needs_chain`] says the same from the
//! fields.

use crate::Cx;
use crate::input::Dispatch;
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Color, Constraints, Ctx, Rect, Size, SizeMode, Vec2};
use rdil_core::Idx;
use rdil_render::box_shadow::{RectShadowSpec, draw_gaussian_shadow, draw_rect_shadow};
use rdil_render::font;
use rdil_render::layer_fx::{use_blend_shader, use_color_matrix, use_inner_shadow, use_opacity_mask, use_round_clip};
use rdil_render::color_matrix;
/// What generated code names.
pub use rdil_render::draw::{BlendMode, EffectKind};
use rdil_render::draw::{BLUR_REACH, ClipRect, Corners, CustomEffect, DrawList, EffectParams, LayerBack, LayerKey, Mat2D, Sampler, TextureId, Variant, VariantParams, blend_needs_shader, fit_corners};

/// The most layers a nest has: a MultiEffect's blur, colour, mask and shadow, and one more
/// for what the item's own drawing back needs to itself.
pub const MAX_LEVELS: usize = 6;

/// A level of the item's nest as the draw list names it (DIL: a byte into the item).
pub fn item_key(id: ItemId, level: usize) -> LayerKey {
    LayerKey((id.0.to_bits() << 3) | level as u64)
}

/// The name of the picture an inner shadow is drawn over.
fn inner_shadow_key(id: ItemId) -> LayerKey {
    item_key(id, 7)
}

/// `mesh: GridMesh { resolution }`: the cells a vertex stage runs over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridMesh {
    pub resolution: Size,
}

impl Default for GridMesh {
    fn default() -> GridMesh {
        GridMesh { resolution: Size { w: 1.0, h: 1.0 } }
    }
}

/// What a `uniform sampler2D` reads: an Image's picture, or an item drawn into a layer of
/// its own for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectSource {
    #[default]
    None,
    Image(ItemId),
    Item(ItemId),
}

/// A value of more than one float written into a ShaderEffect's uniform block (DIL's
/// effect_put).
pub trait EffectUniform {
    fn put(&self, u: &mut [f32]);
}

fn put_all(u: &mut [f32], v: &[f32]) {
    for (to, from) in u.iter_mut().zip(v) {
        *to = *from;
    }
}

macro_rules! effect_uniform {
    ($($t:ty => $($f:ident),+;)+) => {$(
        impl EffectUniform for $t {
            fn put(&self, u: &mut [f32]) {
                put_all(u, &[$(self.$f),+]);
            }
        }
    )+};
}

effect_uniform! {
    crate::value_types::Vector2D => x, y;
    crate::value_types::Vector3D => x, y, z;
    crate::value_types::Vector4D => x, y, z, w;
    crate::value_types::Point => x, y;
    Size => w, h;
    Rect => x, y, w, h;
}

/// A colour goes as straight RGBA, 0 to 1.
impl EffectUniform for Color {
    fn put(&self, u: &mut [f32]) {
        put_all(u, &self.u32().to_le_bytes().map(|b| f32::from(b) / 255.0));
    }
}

/// A ShaderEffect's bytecode for the backends that cannot compile its GLSL, under that text.
pub use rdil_render::gpu::{register_effect_bytecode, register_effect_msl, register_effect_spirv};

/// A fragment shader of the screen's own, over whatever it is written inside. Writing one
/// turns the item's layer on.
#[derive(Clone, Debug, Default)]
pub struct ShaderEffect {
    pub fragment: String,
    /// `vertex { }`, empty without one
    pub vertex: String,
    /// u0..u7, or the shader's own uniforms as the compiler laid them out
    pub u: [f32; 16],
    pub src: [EffectSource; 3],
    pub mesh: Option<GridMesh>,
}

impl ShaderEffect {
    /// Hands the draw list its program, numbers, textures and vertex stage, and writes into
    /// `fx` what the layer is drawn back through. `dp` is device pixels per dp; `texture`
    /// gives an Image's picture as it is now.
    pub fn apply(&self, dl: &mut DrawList, dp: f32, mut texture: impl FnMut(ItemId) -> TextureId, fx: &mut EffectParams) {
        fx.kind = EffectKind::Custom;
        fx.program = dl.add_shader(&self.fragment);
        let mut ce = CustomEffect { u: self.u, dp, ..CustomEffect::default() };
        for (k, s) in self.src.iter().enumerate() {
            match *s {
                EffectSource::None => {}
                EffectSource::Image(it) => ce.tex[k] = texture(it),
                EffectSource::Item(it) => ce.key[k] = item_key(it, 0),
            }
        }
        if !self.vertex.is_empty() {
            ce.vertex = dl.add_shader(&self.vertex);
            if let Some(m) = &self.mesh {
                ce.mesh_w = ((m.resolution.w + 0.5) as i32).clamp(1, 256);
                ce.mesh_h = ((m.resolution.h + 0.5) as i32).clamp(1, 256);
            }
        }
        fx.custom = dl.add_custom(&ce) as i16;
    }
}

/// MultiEffect's properties, with their defaults. Lengths (blurMax and the shadow's offsets)
/// are px; colours are the draw list's.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiEffectDef {
    pub blur_enabled: bool,
    /// 0..1 of blur_max
    pub blur: f32,
    /// below 0: 32, in dp
    pub blur_max: f32,
    /// the radius times 1 + this
    pub blur_multiplier: f32,
    /// -1..1, as are contrast and saturation
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// 0..1
    pub colorization: f32,
    pub colorization_color: u32,
    pub mask_enabled: bool,
    pub mask_source: Option<ItemId>,
    pub mask_threshold_min: f32,
    pub mask_spread_at_min: f32,
    pub mask_threshold_max: f32,
    pub mask_spread_at_max: f32,
    pub mask_inverted: bool,
    pub shadow_enabled: bool,
    /// 0..1 of blur_max
    pub shadow_blur: f32,
    pub shadow_color: u32,
    pub shadow_horizontal_offset: f32,
    pub shadow_vertical_offset: f32,
    pub shadow_opacity: f32,
    /// accepted; the shadow is the item's size
    pub shadow_scale: f32,
    /// How far the layer reaches past the item: as far as the blur and the shadow do, or --
    /// false -- `padding_rect`'s left, top, right and bottom (x, y, w, h), in px.
    pub auto_padding: bool,
    pub padding_rect: Rect,
}

impl Default for MultiEffectDef {
    fn default() -> MultiEffectDef {
        MultiEffectDef {
            blur_enabled: false,
            blur: 0.0,
            blur_max: -1.0,
            blur_multiplier: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            colorization: 0.0,
            colorization_color: 0xFF00_00FF,
            mask_enabled: false,
            mask_source: None,
            mask_threshold_min: 0.0,
            mask_spread_at_min: 0.0,
            mask_threshold_max: 1.0,
            mask_spread_at_max: 0.0,
            mask_inverted: false,
            shadow_enabled: false,
            shadow_blur: 1.0,
            shadow_color: 0xFF00_0000,
            shadow_horizontal_offset: 0.0,
            shadow_vertical_offset: 0.0,
            shadow_opacity: 1.0,
            shadow_scale: 1.0,
            auto_padding: true,
            padding_rect: Rect::default(),
        }
    }
}

/// The narrowest a mask's ramp gets: less than any step of an 8-bit alpha.
const HAIR: f32 = 0.0001;

/// One threshold of a mask as the two edges of a ramp over its alpha (DIL's mask_ramp):
/// `spread` wide, starting `spread` under 0 at threshold 0 and at 1 at threshold 1.
fn mask_ramp(threshold: f32, spread: f32) -> [f32; 2] {
    let wide = spread.max(0.0);
    let from = threshold * (1.0 + wide) - wide;
    [from, from + wide.max(HAIR)]
}

impl MultiEffectDef {
    /// The radius, px, of the Gaussian that `amount` -- blur or shadowBlur -- comes to
    /// (DIL's multi_blur_radius). `scale` is px per dp.
    pub fn blur_radius(&self, amount: f32, scale: f32) -> f32 {
        let max = if self.blur_max < 0.0 { 32.0 } else { self.blur_max / scale };
        let x = amount * max;
        if !(x > 0.0) {
            return 0.0;
        }
        let d = x - 8.0;
        let radius = if d <= 0.0 { 0.4 * x } else { 3.2 + d * (0.259 + 0.0086 * d) };
        radius * (1.0 + self.blur_multiplier) * scale
    }

    fn own_blur(&self, scale: f32) -> f32 {
        if self.blur_enabled { self.blur_radius(self.blur, scale) } else { 0.0 }
    }

    fn colours(&self) -> bool {
        self.brightness != 0.0 || self.contrast != 0.0 || self.saturation != 0.0 || self.colorization != 0.0
    }

    /// The shadow as the backend's effect.
    pub fn shadow(&self, scale: f32) -> EffectParams {
        // (a NaN passes through, as in DIL)
        #[allow(clippy::manual_clamp)]
        let o = if self.shadow_opacity < 0.0 {
            0.0
        } else if self.shadow_opacity > 1.0 {
            1.0
        } else {
            self.shadow_opacity
        };
        let a = ((self.shadow_color >> 24) as f32 * o + 0.5) as u32;
        EffectParams {
            kind: EffectKind::Shadow,
            radius: self.blur_radius(self.shadow_blur, scale),
            offset_x: self.shadow_horizontal_offset,
            offset_y: self.shadow_vertical_offset,
            color: (self.shadow_color & 0x00FF_FFFF) | (a << 24),
            ..EffectParams::default()
        }
    }
}

/// What `layer.*` puts beside an item.
#[derive(Clone, Debug)]
pub struct LayerAttached {
    pub enabled: bool,
    /// What the layer's pixels go through on their way back; its lengths are px.
    pub effect: EffectParams,
    /// A ShaderEffect written inside the item.
    pub shader: Option<Box<ShaderEffect>>,
    /// layer.textureSize, px (0: the box's own)
    pub texture_size: Size,
    pub smooth: bool,
    pub mipmap: bool,
    /// layer.sourceRect, in the item's own dp (a width of 0: the item)
    pub source_rect: Rect,
    /// clipRadius: the item's children clipped round. Per corner, below zero means
    /// `clip_radius`. px.
    pub clip_radius: f32,
    pub clip_tl: f32,
    pub clip_tr: f32,
    pub clip_br: f32,
    pub clip_bl: f32,
    /// layer.blendMode
    pub blend: BlendMode,
    /// A ShaderEffect samples this item: drawn into a layer of its own, ahead of
    /// everything; `hide_source` leaves it out where it is.
    pub texture_source: bool,
    pub hide_source: bool,
    /// A visible ShaderEffectSource with hideSource draws this item; it is not drawn where
    /// it is.
    pub drawn_elsewhere: bool,
    /// layer.maskSource
    pub mask_source: Option<ItemId>,
    /// `layer.effect: MultiEffect { }`
    pub multi: Option<Box<MultiEffectDef>>,
    /// A Rectangle that writes Layer.Shadow (or a MultiEffect of only a shadow): drawn
    /// with no layer when it can be.
    pub box_shadow: bool,
}

impl Default for LayerAttached {
    fn default() -> LayerAttached {
        LayerAttached {
            enabled: false,
            effect: EffectParams::default(),
            shader: None,
            texture_size: Size::default(),
            smooth: true,
            mipmap: false,
            source_rect: Rect::default(),
            clip_radius: 0.0,
            clip_tl: -1.0,
            clip_tr: -1.0,
            clip_br: -1.0,
            clip_bl: -1.0,
            blend: BlendMode::Normal,
            texture_source: false,
            hide_source: false,
            drawn_elsewhere: false,
            mask_source: None,
            multi: None,
            box_shadow: false,
        }
    }
}

/// One layer of the nest: what the backend does to its texture, then the variant it is
/// drawn back through.
#[derive(Clone, Copy, Debug, Default)]
pub struct Level {
    pub fx: EffectParams,
    pub variant: Variant,
    pub vp: VariantParams,
    /// the layer the variant reads second
    pub tex1: LayerKey,
    /// a mask: stretched over the item's frame
    pub map_frame: bool,
    /// an inner shadow: its offset in pixels
    pub uv_offset: bool,
    /// tagged, for a level above to read
    pub tag: LayerKey,
}

/// The nest, innermost first.
#[derive(Clone, Debug, Default)]
pub struct Chain {
    levels: [Level; MAX_LEVELS],
    n: usize,
}

impl Chain {
    pub fn levels(&self) -> &[Level] {
        &self.levels[..self.n]
    }

    fn fresh(&mut self) -> Option<&mut Level> {
        if self.n == MAX_LEVELS {
            return None;
        }
        self.n += 1;
        Some(&mut self.levels[self.n - 1])
    }

    /// The last level when `fits` says it may take more, else a new one.
    fn last_or_fresh(&mut self, fits: impl FnOnce(&Level) -> bool) -> Option<&mut Level> {
        if self.n > 0 && fits(&self.levels[self.n - 1]) { Some(&mut self.levels[self.n - 1]) } else { self.fresh() }
    }

    /// A backend effect: on a level of its own unless the last one has none yet and nothing
    /// drawn back through it -- it runs before the variant.
    fn effect(&mut self, fx: EffectParams) {
        if let Some(l) = self.last_or_fresh(|l| l.fx.kind == EffectKind::None && l.variant == Variant::None) {
            l.fx = fx;
        }
    }

    /// A variant: on the last level unless it has one already.
    fn variant(&mut self, v: Variant, vp: VariantParams) -> Option<&mut Level> {
        let l = self.last_or_fresh(|l| l.variant == Variant::None)?;
        l.variant = v;
        l.vp = vp;
        Some(l)
    }

    /// The mask's variant: its alpha, through a ramp a threshold when a MultiEffect gives them,
    /// plain otherwise.
    fn mask(&mut self, mask: ItemId, m: Option<&MultiEffectDef>) {
        let mut vp = VariantParams::default();
        match m {
            Some(m) => {
                [vp.p[0], vp.p[1]] = mask_ramp(m.mask_threshold_min, m.mask_spread_at_min);
                // a hair lower than the lower one's, so that its 1 passes a full alpha too
                [vp.p[2], vp.p[3]] = mask_ramp(1.0 - m.mask_threshold_max, m.mask_spread_at_max).map(|edge| edge - HAIR);
                vp.p[4] = if m.mask_inverted { 1.0 } else { 0.0 };
            }
            None => vp.p[5] = 1.0,
        }
        if let Some(l) = self.variant(Variant::OpacityMask, vp) {
            l.tex1 = item_key(mask, 0);
            l.map_frame = true;
        }
    }
}

impl LayerAttached {
    /// Whether any of it asks for a layer of its own, layer.enabled or not.
    pub fn forces_layer(&self) -> bool {
        self.clip_radius > 0.0 || self.clip_tl > 0.0 || self.clip_tr > 0.0 || self.clip_br > 0.0 || self.clip_bl > 0.0 || self.blend != BlendMode::Normal || self.texture_source
    }

    /// Whether it takes layers nested inside each other: a MultiEffect, or an effect past
    /// the backend's one pass.
    pub fn needs_chain(&self) -> bool {
        self.multi.is_some() || !matches!(self.effect.kind, EffectKind::None | EffectKind::Blur | EffectKind::Shadow | EffectKind::Custom)
    }

    /// How far past the item's own bounds the effect reaches, px: a Gaussian is drawn to
    /// three sigma, and a shadow also falls wherever it is offset to. `scale` is px per dp.
    pub fn spread(&self, scale: f32) -> f32 {
        if let Some(m) = &self.multi {
            if !m.auto_padding {
                let p = m.padding_rect;
                return p.x.max(p.y).max(p.w.max(p.h));
            }
            let mut s = m.own_blur(scale) * BLUR_REACH;
            if m.shadow_enabled {
                s = s.max(m.blur_radius(m.shadow_blur, scale) * BLUR_REACH + m.shadow_horizontal_offset.abs().max(m.shadow_vertical_offset.abs()));
            }
            return s;
        }
        let fx = &self.effect;
        match fx.kind {
            EffectKind::Blur => fx.radius * BLUR_REACH,
            // An inner shadow reaches no further than the item, but its blur has to see the
            // transparent outside to darken the edge.
            EffectKind::Shadow | EffectKind::InnerShadow => fx.radius * BLUR_REACH + fx.offset_x.abs().max(fx.offset_y.abs()),
            _ => 0.0,
        }
    }

    /// The item whose layer the effect reads as its mask.
    pub fn mask(&self) -> Option<ItemId> {
        match &self.multi {
            Some(m) => m.mask_source.filter(|_| m.mask_enabled),
            None => self.mask_source.filter(|_| self.effect.kind == EffectKind::OpacityMask),
        }
    }

    /// The nest for item `id`, before the level its own drawing back may need
    /// ([`LayerAttached::finish_chain`]).
    pub fn chain(&self, id: ItemId, scale: f32) -> Chain {
        let mut ch = Chain::default();
        if let Some(m) = &self.multi {
            // The order: blur, then colour, then the mask, then the shadow under all of it.
            let br = m.own_blur(scale);
            if br > 0.0 {
                ch.effect(EffectParams { kind: EffectKind::Blur, radius: br, ..EffectParams::default() });
            }
            if m.colours() {
                ch.variant(Variant::ColorMatrix, color_matrix::multi(m.brightness, m.contrast, m.saturation, m.colorization, m.colorization_color).params());
            }
            if let Some(mask) = self.mask() {
                ch.mask(mask, Some(m));
            }
            if m.shadow_enabled {
                ch.effect(m.shadow(scale));
            }
            return ch;
        }
        let fx = self.effect;
        let matrix = match fx.kind {
            EffectKind::Colorize => Some(color_matrix::colorize(fx.color, fx.amount)),
            EffectKind::Brightness => Some(color_matrix::brightness(fx.amount)),
            EffectKind::Contrast => Some(color_matrix::contrast(fx.amount)),
            EffectKind::Saturation => Some(color_matrix::saturation(fx.amount)),
            EffectKind::Desaturate => Some(color_matrix::desaturate(fx.amount)),
            EffectKind::ColorOverlay => Some(color_matrix::overlay(fx.color)),
            EffectKind::Gamma => Some(color_matrix::gamma(fx.amount)),
            _ => None,
        };
        if let Some(m) = matrix {
            ch.variant(Variant::ColorMatrix, m.params());
            return ch;
        }
        match fx.kind {
            EffectKind::Blur | EffectKind::Shadow => ch.effect(fx),
            EffectKind::OpacityMask => {
                if let Some(mask) = self.mask_source {
                    ch.mask(mask, None);
                }
            }
            // The item as it is, tagged; then the same blurred, drawn back as the shadow
            // over the first.
            EffectKind::InnerShadow => {
                let tag = inner_shadow_key(id);
                if let Some(a) = ch.fresh() {
                    a.tag = tag;
                }
                if let Some(s) = ch.fresh() {
                    s.fx = EffectParams { kind: EffectKind::Blur, radius: fx.radius, ..EffectParams::default() };
                    s.vp.p[..4].copy_from_slice(&color_matrix::unpack(fx.color));
                    s.vp.p[4] = fx.offset_x;
                    s.vp.p[5] = fx.offset_y;
                    s.variant = Variant::InnerShadow;
                    s.tex1 = tag;
                    s.uv_offset = true;
                }
            }
            _ => {}
        }
        ch
    }

    /// The item's own drawing back -- a rounded clip, a blend mode that reads the backdrop
    /// -- is a variant or a shader of its own, so it gets a level to itself when the last one
    /// already draws back through one.
    pub fn finish_chain(ch: &mut Chain, back: &LayerBack) {
        if ch.n == 0 || (ch.levels[ch.n - 1].variant != Variant::None && (back.round_clip || blend_needs_shader(back.blend))) {
            ch.fresh();
        }
    }

    /// How the layer of an item at `frame` is drawn back.
    pub fn back(&self, frame: Rect) -> LayerBack {
        let over_frame = ClipRect::new(frame.x, frame.y, frame.x + frame.w, frame.y + frame.h);
        let mut back = LayerBack {
            sampler: if !self.smooth {
                Sampler::Nearest
            } else if self.mipmap {
                Sampler::Mipmap
            } else {
                Sampler::Linear
            },
            blend: self.blend,
            hide: self.texture_source && self.hide_source,
            ..LayerBack::default()
        };
        // layer.sourceRect: that part of the item, squeezed or stretched over its frame.
        if self.source_rect.w > 0.0 && self.source_rect.h > 0.0 {
            back.over = over_frame;
        }
        let corner = |own: f32| if own >= 0.0 { own } else { self.clip_radius };
        back.radii = Corners::new(corner(self.clip_tl), corner(self.clip_tr), corner(self.clip_br), corner(self.clip_bl));
        let r = back.radii;
        if r.tl > 0.0 || r.tr > 0.0 || r.br > 0.0 || r.bl > 0.0 {
            back.round_clip = true;
            back.clip = over_frame;
        }
        back
    }

    /// A layer's box, where `flat` says the coordinates are the display's: cut to the
    /// display, and then out to whole pixels -- for all but a texture a ShaderEffect maps
    /// over the item, one of a size of its own, or a part of the item (`source`), each of
    /// which spans exactly what it says.
    pub fn fit_box(&self, mut b: ClipRect, display: Rect, flat: bool, source: bool) -> ClipRect {
        if !flat || self.texture_source || source {
            return b;
        }
        if b.x0 < display.x {
            b.x0 = display.x;
        }
        if b.y0 < display.y {
            b.y0 = display.y;
        }
        if b.x1 > display.x + display.w {
            b.x1 = display.x + display.w;
        }
        if b.y1 > display.y + display.h {
            b.y1 = display.y + display.h;
        }
        // On whole pixels: a layer half a pixel off is resampled between its texels.
        if self.shader.is_none() && self.texture_size.w <= 0.0 && self.texture_size.h <= 0.0 {
            b = ClipRect::new(b.x0.floor(), b.y0.floor(), b.x1.ceil(), b.y1.ceil());
        }
        b
    }
}

impl Tree {
    /// The item's `layer`, when it wrote any of it.
    #[inline(always)]
    pub fn layer(&self, id: ItemId) -> Option<&LayerAttached> {
        if <LayerAttached as rdil_core::used::Optional>::used().on() { self.layer_made(id) } else { None }
    }

    fn layer_made(&self, id: ItemId) -> Option<&LayerAttached> {
        self.get(id)?.layer.as_deref()
    }

    /// ...to write it, made the first time. The write is followed by `repaint(id)`.
    pub fn layer_mut(&mut self, id: ItemId) -> Option<&mut LayerAttached> {
        <LayerAttached as rdil_core::used::Optional>::used().set();
        Some(self.get_mut(id)?.layer.get_or_insert_with(Box::default))
    }
}

// ---------------------------------------------------------------------------
// The items: MultiEffect, ShaderEffectSource, RectangularShadow
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectId(pub(crate) Idx<EffectItem>);

/// The standalone MultiEffect: `source` stretched over its frame, through its layer's
/// [`LayerAttached::multi`]. A hidden source is drawn all the same.
#[derive(Clone, Debug, Default)]
pub struct MultiEffect {
    pub source: Option<ItemId>,
}

/// ShaderEffectSource as an item: `source` drawn into a layer -- its
/// `source_rect`, or the whole of it -- and that stretched over this item's frame.
#[derive(Clone, Debug)]
pub struct ShaderEffectSource {
    pub source: Option<ItemId>,
    /// dp, from the source's top-left; empty: all of it
    pub source_rect: Rect,
    pub hide_source: bool,
    pub smooth: bool,
    pub mipmap: bool,
    /// pixels; 0: as large as it is drawn
    pub texture_size: Size,
    /// drawing its source right now: two that show each other draw nothing inside
    painting: bool,
}

impl Default for ShaderEffectSource {
    fn default() -> ShaderEffectSource {
        ShaderEffectSource { source: None, source_rect: Rect::default(), hide_source: false, smooth: true, mipmap: false, texture_size: Size::default(), painting: false }
    }
}

/// Lengths are px. `blur` below 0 is the default, 10 dp; a corner below 0 is `radius`.
#[derive(Clone, Debug)]
pub struct RectangularShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub radius: f32,
    pub spread: f32,
    pub radius_tl: f32,
    pub radius_tr: f32,
    pub radius_br: f32,
    pub radius_bl: f32,
    pub color: Color,
    pub antialiasing: bool,
    /// CSS's `inset`: the shadow inside the box, cast by its edges.
    pub inset: bool,
}

impl Default for RectangularShadow {
    fn default() -> RectangularShadow {
        RectangularShadow { offset_x: 0.0, offset_y: 0.0, blur: -1.0, radius: 0.0, spread: 0.0, radius_tl: -1.0, radius_tr: -1.0, radius_br: -1.0, radius_bl: -1.0, color: Color::rgba(0, 0, 0, 255), antialiasing: true, inset: false }
    }
}

impl RectangularShadow {
    fn draw(&self, frame: Rect, scale: f32, dl: &mut DrawList) {
        if !self.color.opaque() || frame.w < 0.0 || frame.h < 0.0 {
            return;
        }
        let corner = |own: f32| if own >= 0.0 { own } else { self.radius };
        draw_rect_shadow(
            dl,
            &RectShadowSpec {
                a: frame.tl(),
                b: frame.br(),
                offset: Vec2::new(self.offset_x, self.offset_y),
                blur: if self.blur < 0.0 { 10.0 * scale } else { self.blur },
                spread: self.spread,
                radii: Corners::new(corner(self.radius_tl), corner(self.radius_tr), corner(self.radius_br), corner(self.radius_bl)),
                color: self.color.u32(),
                inset: self.inset,
            },
        );
    }
}

/// What a [`Kind::Effect`] item is.
#[derive(Clone, Debug)]
pub enum EffectItem {
    Multi(MultiEffect),
    Source(ShaderEffectSource),
    Shadow(RectangularShadow),
    Glow(crate::glow::RectangularGlow),
}

rdil_core::optional!(EffectItem, LayerAttached);

/// What the tree keeps for layers.
#[derive(Debug, Default)]
pub(crate) struct LayerWorld {
    items: rdil_core::used::Store<EffectItem>,
    /// how many layers being painted into are drawn back turned or scaled: inside one, the
    /// coordinates are not the display's
    bent: u32,
    /// above 0 while a ShaderEffectSource draws its source
    source_draws: u32,
}

impl Tree {
    fn new_effect(&mut self, e: EffectItem) -> ItemId {
        let payload = EffectId(self.layers.items.insert(e));
        self.create(Kind::Effect(payload))
    }

    pub fn new_multi_effect(&mut self) -> ItemId {
        let id = self.new_effect(EffectItem::Multi(MultiEffect::default()));
        if let Some(l) = self.layer_mut(id) {
            l.multi = Some(Box::default());
            l.enabled = true;
        }
        id
    }

    /// It has no size of its own.
    pub fn new_shader_effect_source(&mut self) -> ItemId {
        let id = self.new_effect(EffectItem::Source(ShaderEffectSource::default()));
        if let Some(n) = self.get_mut(id) {
            n.w_mode = SizeMode::Content;
            n.h_mode = SizeMode::Content;
        }
        id
    }

    pub fn new_rectangular_shadow(&mut self) -> ItemId {
        self.new_effect(EffectItem::Shadow(RectangularShadow::default()))
    }

    /// A glow around a box somebody else sized: no size of its own (glow.rs).
    pub fn new_rectangular_glow(&mut self) -> ItemId {
        self.new_effect(EffectItem::Glow(crate::glow::RectangularGlow::default()))
    }

    pub fn rect_glow_mut(&mut self, id: ItemId) -> &mut crate::glow::RectangularGlow {
        match self.effect_item_mut(id) {
            Some(EffectItem::Glow(g)) => g,
            _ => panic!("a RectangularGlow"),
        }
    }

    #[inline(always)]
    pub fn effect_item(&self, id: ItemId) -> Option<&EffectItem> {
        if <EffectItem as rdil_core::used::Optional>::used().on() { self.effect_item_made(id) } else { None }
    }

    fn effect_item_made(&self, id: ItemId) -> Option<&EffectItem> {
        match self.get(id)?.kind {
            Kind::Effect(e) => self.layers.items.get(e.0),
            _ => None,
        }
    }

    /// To write its fields; the write is followed by `repaint(id)`.
    #[inline(always)]
    pub fn effect_item_mut(&mut self, id: ItemId) -> Option<&mut EffectItem> {
        if <EffectItem as rdil_core::used::Optional>::used().on() { self.effect_item_mut_made(id) } else { None }
    }

    fn effect_item_mut_made(&mut self, id: ItemId) -> Option<&mut EffectItem> {
        match self.get(id)?.kind {
            Kind::Effect(e) => self.layers.items.get_mut(e.0),
            _ => None,
        }
    }

    // ---- for generated code ----

    /// The ShaderEffect written in the item.
    pub fn shader_mut(&mut self, id: ItemId) -> &mut ShaderEffect {
        self.layer_mut(id).expect("an item").shader.get_or_insert_with(Default::default)
    }

    /// The MultiEffect on the item's layer (its own, for the MultiEffect item).
    pub fn multi_mut(&mut self, id: ItemId) -> &mut MultiEffectDef {
        self.layer_mut(id).expect("an item").multi.get_or_insert_with(Default::default)
    }

    pub fn shader_source_mut(&mut self, id: ItemId) -> &mut ShaderEffectSource {
        match self.effect_item_mut(id) {
            Some(EffectItem::Source(s)) => s,
            _ => panic!("a ShaderEffectSource"),
        }
    }

    pub fn rect_shadow_mut(&mut self, id: ItemId) -> &mut RectangularShadow {
        match self.effect_item_mut(id) {
            Some(EffectItem::Shadow(s)) => s,
            _ => panic!("a RectangularShadow"),
        }
    }

    /// MultiEffect.source and ShaderEffectSource.sourceItem.
    pub fn set_effect_source(&mut self, id: ItemId, source: ItemId) {
        match self.effect_item_mut(id) {
            Some(EffectItem::Multi(m)) => m.source = Some(source),
            Some(EffectItem::Source(s)) => s.source = Some(source),
            _ => {}
        }
    }

    pub(crate) fn effect_forget(&mut self, id: ItemId) {
        if let Some(Kind::Effect(e)) = self.get(id).map(|n| &n.kind) {
            let e = *e;
            self.layers.items.remove(e.0);
        }
    }

    /// Whether it may be moved by moving its frame: not what places another item.
    pub(crate) fn effect_shifts(&self, id: ItemId) -> bool {
        !matches!(self.effect_item(id), Some(EffectItem::Multi(_) | EffectItem::Source(_)))
    }

    /// A MultiEffect is as big as its source would like to be.
    pub(crate) fn effect_measure_content(&mut self, id: ItemId, c: &Ctx) -> Size {
        match self.effect_item(id) {
            Some(EffectItem::Multi(MultiEffect { source: Some(s) })) => {
                let s = *s;
                self.implicit_size(s, c)
            }
            _ => Size::default(),
        }
    }

    pub(crate) fn effect_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.get_mut(id) else { return };
        n.frame = r;
        match cx.tree.effect_item(id) {
            Some(EffectItem::Multi(MultiEffect { source: Some(s) })) => {
                let s = *s;
                // A hidden source has no frame of its own: it gets this one.
                Tree::lay_out_hidden(cx, s, c, r, d);
            }
            Some(EffectItem::Source(e)) => {
                let Some(s) = e.source else { return };
                let hide = e.hide_source;
                Tree::lay_out_hidden(cx, s, c, r, d);
                if let Some(l) = cx.tree.get_mut(s).and_then(|n| n.layer.as_mut()) {
                    l.drawn_elsewhere = hide;
                }
            }
            _ => {}
        }
    }

    /// An item that is not laid out -- `visible: false`, as a mask or a MultiEffect's source
    /// usually is -- placed into `r` so it can be drawn.
    fn lay_out_hidden(cx: &mut Cx, it: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        if cx.tree.get(it).is_none_or(|n| n.laid_out()) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let con = Constraints { min_w: r.w, max_w: r.w, min_h: r.h, max_h: r.h, ..Constraints::default() };
        // Shown while it is laid out: a container lays out nothing of itself while hidden.
        let was = cx.tree.show_for(it, true);
        cx.tree.measure(it, c, con);
        Tree::arrange_to(cx, it, c, r, d);
        cx.tree.show_for(it, was);
    }

    /// Sets `visible` with nothing marked; returns what it was.
    fn show_for(&mut self, it: ItemId, on: bool) -> bool {
        self.get_mut(it).map_or(on, |n| std::mem::replace(&mut n.visible, on))
    }

    /// `it` drawn as if it were shown, whether it is or not.
    fn render_shown(cx: &mut Cx, it: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let was = cx.tree.show_for(it, true);
        Tree::render(cx, it, c, dl, d);
        cx.tree.show_for(it, was);
    }

    pub(crate) fn effect_paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let frame = cx.tree.frame(id);
        match cx.tree.effect_item(id) {
            Some(EffectItem::Shadow(s)) => s.draw(frame, c.scale, dl),
            Some(EffectItem::Glow(g)) => {
                let (g, visible) = (g.clone(), cx.tree.get(id).is_some_and(|n| n.visible));
                g.paint(frame, visible, dl);
            }
            Some(EffectItem::Multi(MultiEffect { source: Some(source) })) => {
                let source = *source;
                let s = cx.tree.frame(source);
                if s.w <= 0.0 || s.h <= 0.0 {
                    return;
                }
                // The source stretched from where it is over this item's frame.
                let m = Mat2D::translate(frame.x, frame.y) * Mat2D::scaling(frame.w / s.w, frame.h / s.h) * Mat2D::translate(-s.x, -s.y);
                dl.push_transform(&m);
                Tree::render_shown(cx, source, c, dl, d);
                dl.pop_transform();
            }
            Some(EffectItem::Source(e)) => {
                let e = e.clone();
                Tree::source_paint(cx, id, &e, c, dl, d);
            }
            _ => {}
        }
    }

    fn source_paint(cx: &mut Cx, id: ItemId, e: &ShaderEffectSource, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let frame = cx.tree.frame(id);
        let Some(source) = e.source.filter(|&s| cx.tree.get(s).is_some()) else { return };
        if frame.w <= 0.0 || frame.h <= 0.0 || e.painting {
            return;
        }
        let s = cx.tree.frame(source);
        // The part shown, in the coordinates the source is drawn in.
        let r = e.source_rect;
        let part = if r.w > 0.0 && r.h > 0.0 { Rect::new(s.x + r.x * c.scale, s.y + r.y * c.scale, r.w * c.scale, r.h * c.scale) } else { s };
        if part.w <= 0.0 || part.h <= 0.0 {
            return;
        }
        if let Some(l) = cx.tree.get_mut(source).and_then(|n| n.layer.as_mut()) {
            l.drawn_elsewhere = e.hide_source;
        }
        // That part over this item's frame; the layer is the part, drawn at the size it
        // lands at unless textureSize says otherwise.
        let m = Mat2D::translate(frame.x, frame.y) * Mat2D::scaling(frame.w / part.w, frame.h / part.h) * Mat2D::translate(-part.x, -part.y);
        dl.push_transform(&m);
        let (mut tw, mut th) = ((e.texture_size.w + 0.5) as i32, (e.texture_size.h + 0.5) as i32);
        if tw <= 0 || th <= 0 {
            let k = dl.transform().length_scale();
            let k = if k > 0.0 { k } else { 1.0 };
            tw = ((part.w * k).ceil() as i32).max(1);
            th = ((part.h * k).ceil() as i32).max(1);
        }
        let b = ClipRect::new(part.x, part.y, part.x + part.w, part.y + part.h);
        let pass = dl.begin_layer(b, tw, th, e.smooth && e.mipmap, false, LayerKey::NONE);
        cx.tree.layers.source_draws += 1;
        cx.tree.set_source_painting(id, true);
        Tree::render_shown(cx, source, c, dl, d);
        cx.tree.set_source_painting(id, false);
        cx.tree.layers.source_draws -= 1;
        let sampler = if !e.smooth {
            Sampler::Nearest
        } else if e.mipmap {
            Sampler::Mipmap
        } else {
            Sampler::Linear
        };
        let back = LayerBack { sampler, ..LayerBack::default() };
        dl.end_layer(pass, &EffectParams::default(), 1.0, None, Some(&back));
        dl.pop_transform();
    }

    fn set_source_painting(&mut self, id: ItemId, on: bool) {
        if let Some(EffectItem::Source(e)) = self.effect_item_mut(id) {
            e.painting = on;
        }
    }
}

// ---------------------------------------------------------------------------
// The layered part of render()
// ---------------------------------------------------------------------------

/// The shaders a layer is about to be drawn back through (dilc registers them from the
/// screen's constructor; here the layer asks as it is drawn).
fn register_shaders(variant: Variant, back: &LayerBack) {
    match variant {
        Variant::ColorMatrix => use_color_matrix(),
        Variant::OpacityMask => use_opacity_mask(),
        Variant::InnerShadow => use_inner_shadow(),
        _ => {}
    }
    if back.round_clip {
        use_round_clip();
    }
    if blend_needs_shader(back.blend) {
        use_blend_shader();
    }
}

/// A layer begun around an item's drawing, to be ended by [`Tree::layer_end`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct OpenLayer {
    pass: i32,
    bent: bool,
}

impl Tree {
    /// Hidden where it is by a ShaderEffectSource that shows it (hideSource).
    #[inline(always)]
    pub(crate) fn drawn_elsewhere(&self, id: ItemId) -> bool {
        if <LayerAttached as rdil_core::used::Optional>::used().on() { self.drawn_elsewhere_made(id) } else { false }
    }

    fn drawn_elsewhere_made(&self, id: ItemId) -> bool {
        self.layers.source_draws == 0 && self.layer(id).is_some_and(|l| l.drawn_elsewhere)
    }

    /// Whether the item is drawn through a layer of its own this frame.
    #[inline(always)]
    pub(crate) fn wants_layer(&self, id: ItemId) -> bool {
        if <LayerAttached as rdil_core::used::Optional>::used().on() { self.wants_layer_made(id) } else { false }
    }

    fn wants_layer_made(&self, id: ItemId) -> bool {
        let frame = self.frame(id);
        frame.w > 0.0 && frame.h > 0.0 && self.layer(id).is_some_and(|l| l.enabled || l.shader.is_some() || l.forces_layer() || self.projective(id))
    }

    /// A layer's box for an item's paint() that opens one itself: in the display's
    /// coordinates, cut to it and out to whole pixels.
    pub(crate) fn fit_paint_layer_box(&self, dl: &DrawList, b: ClipRect) -> ClipRect {
        let d = self.display_rect();
        if !dl.transform_flat() || self.layers.bent != 0 || d.w <= 0.0 || d.h <= 0.0 {
            return b;
        }
        ClipRect::new(b.x0.max(d.x).floor(), b.y0.max(d.y).floor(), b.x1.min(d.x + d.w).ceil(), b.y1.min(d.y + d.h).ceil())
    }

    /// Opens the item's layer. None when the effect is more than the backend's one pass:
    /// then the whole of it -- layers, painting and drawing back -- has been done here.
    #[inline(always)]
    pub(crate) fn layer_begin(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) -> Option<OpenLayer> {
        if <LayerAttached as rdil_core::used::Optional>::used().on() { Tree::layer_begin_made(cx, id, c, dl, d) } else { None }
    }

    fn layer_begin_made(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) -> Option<OpenLayer> {
        let tree = &mut cx.tree;
        let frame = tree.frame(id);
        let transformed = tree.transformed(id);
        let (display, flat) = (tree.display_rect(), dl.transform_flat() && tree.layers.bent == 0 && !transformed && !tree.projective(id));
        let l = tree.layer(id)?;
        // The box the layer covers: the item's frame, grown by however far the effect
        // reaches past it.
        let pad = l.spread(font::frame_scale());
        let mut b = ClipRect::new(frame.x - pad, frame.y - pad, frame.x + frame.w + pad, frame.y + frame.h + pad);
        // layer.sourceRect: that part of the item goes into the texture instead. Drawn back
        // stretched over the frame, so it is never cut to the display.
        let sr = l.source_rect;
        let source = sr.w > 0.0 && sr.h > 0.0;
        if source {
            b = ClipRect::new(frame.x + sr.x * c.scale, frame.y + sr.y * c.scale, frame.x + (sr.x + sr.w) * c.scale, frame.y + (sr.y + sr.h) * c.scale);
        }
        let has_display = display.w > 0.0 && display.h > 0.0;
        let flat_box = flat && has_display;
        b = l.fit_box(b, display, flat_box, source);
        let (tw, th, mipmap, detached, chain) = ((l.texture_size.w + 0.5) as i32, (l.texture_size.h + 0.5) as i32, l.mipmap, l.texture_source, l.needs_chain());
        let bent = !flat;
        if bent {
            tree.layers.bent += 1;
        }
        if chain {
            Tree::layer_nest(cx, id, c, dl, b, flat_box, d);
            if bent {
                cx.tree.layers.bent -= 1;
            }
            return None;
        }
        let pass = dl.begin_layer(b, tw, th, mipmap, detached, item_key(id, 0));
        if detached {
            dl.tag_pass(item_key(id, 0), pass);
        }
        Some(OpenLayer { pass, bent })
    }

    /// Draws the item's layer back.
    #[inline(always)]
    pub(crate) fn layer_end(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList, open: OpenLayer) {
        if <LayerAttached as rdil_core::used::Optional>::used().on() {
            self.layer_end_made(id, c, dl, open)
        }
    }

    fn layer_end_made(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList, open: OpenLayer) {
        let frame = self.frame(id);
        let opacity = self.get(id).map_or(1.0, |n| n.opacity);
        let proj = self.projective(id);
        let own = (!proj && self.transformed(id)).then(|| self.local_transform(id));
        // A ShaderEffect wins over `layer.effect`.
        let shader = self.get_mut(id).and_then(|n| n.layer.as_mut()).and_then(|l| l.shader.take_if(|s| !s.fragment.is_empty()));
        let (mut fx, mut back) = match self.layer(id) {
            Some(l) => (l.effect, l.back(frame)),
            None => (EffectParams::default(), LayerBack::default()),
        };
        if let Some(sh) = shader {
            sh.apply(dl, c.scale, |image| self.image_ready_texture(image), &mut fx);
            if let Some(l) = self.get_mut(id).and_then(|n| n.layer.as_mut()) {
                l.shader = Some(sh);
            }
        }
        // in perspective: through the projective map, as a grid
        if proj {
            back.proj = Some(self.local_projective(id));
            back.grid = Some(crate::perspective::grid);
        }
        register_shaders(Variant::None, &back);
        dl.end_layer(open.pass, &fx, opacity, own.as_ref(), Some(&back));
        if open.bent {
            self.layers.bent -= 1;
        }
    }

    /// Layers nested inside each other: the item painted into the innermost, and each drawn
    /// back into the next through what it does.
    fn layer_nest(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, mut b: ClipRect, flat: bool, d: Dispatch<'_>) {
        let frame = cx.tree.frame(id);
        let Some(l) = cx.tree.layer(id) else { return };
        let mut ch = l.chain(id, font::frame_scale());
        let back = l.back(frame);
        let mask = l.mask();
        let (tw, th, mipmap, detached) = ((l.texture_size.w + 0.5) as i32, (l.texture_size.h + 0.5) as i32, l.mipmap, l.texture_source);
        // A MultiEffect's padding: paddingRect, side by side, when it says so.
        let padded = l.multi.as_ref().filter(|m| !m.auto_padding).map(|m| m.padding_rect);
        if let Some(p) = padded {
            let source = l.source_rect.w > 0.0 && l.source_rect.h > 0.0;
            let around = ClipRect::new(frame.x - p.x, frame.y - p.y, frame.x + frame.w + p.w, frame.y + frame.h + p.h);
            b = l.fit_box(around, cx.tree.display_rect(), flat, source);
        }
        // A hidden mask, drawn into the detached layer a mask is read from -- tagged and not
        // drawn back -- since nothing else will draw it.
        if let Some(mask) = mask {
            Tree::draw_hidden_mask(cx, mask, c, dl, frame, &mut *d);
        }
        LayerAttached::finish_chain(&mut ch, &back);
        let levels = ch.levels();
        let n = levels.len();
        if n == 0 {
            return;
        }

        // Outermost first. The item's texture size is the innermost's, where it is painted;
        // a layer something samples, and its mipmaps, the outermost's.
        let mut pass = [0i32; MAX_LEVELS];
        for i in (0..n).rev() {
            let (outer, inner) = (i == n - 1, i == 0);
            pass[i] = dl.begin_layer(b, if inner { tw } else { 0 }, if inner { th } else { 0 }, outer && mipmap, outer && detached, item_key(id, i));
            if outer && detached {
                dl.tag_pass(item_key(id, 0), pass[i]);
            }
        }

        Tree::paint(cx, id, c, dl, d);

        let opacity = cx.tree.get(id).map_or(1.0, |n| n.opacity);
        let own = cx.tree.transformed(id).then(|| cx.tree.local_transform(id));
        let over_frame = ClipRect::new(frame.x, frame.y, frame.x + frame.w, frame.y + frame.h);
        for (i, lv) in levels.iter().enumerate() {
            let outer = i == n - 1;
            if lv.tag != LayerKey::NONE {
                dl.tag_pass(lv.tag, pass[i]);
            }
            let mut lb = if outer { back } else { LayerBack::default() };
            if lv.variant != Variant::None {
                lb.variant = lv.variant;
                lb.vp = lv.vp;
                lb.tex1 = lv.tex1;
                lb.map_frame = lv.map_frame;
                lb.uv_offset = lv.uv_offset;
                if lv.map_frame {
                    lb.clip = over_frame;
                }
            }
            register_shaders(lv.variant, &lb);
            if !outer {
                dl.end_layer(pass[i], &lv.fx, 1.0, None, Some(&lb));
            } else if padded.is_some() && own.is_none() {
                // Without auto padding the effect is paddingRect and no more, so a shadow
                // offset past it is cut at its edge.
                dl.push_clip(b, true);
                dl.end_layer(pass[i], &lv.fx, opacity, None, Some(&lb));
                dl.pop_clip();
            } else {
                dl.end_layer(pass[i], &lv.fx, opacity, own.as_ref(), Some(&lb));
            }
        }
    }

    fn draw_hidden_mask(cx: &mut Cx, mask: ItemId, c: &Ctx, dl: &mut DrawList, over: Rect, d: Dispatch<'_>) {
        if cx.tree.get(mask).is_none_or(|n| n.layer.is_none() || n.laid_out()) {
            return;
        }
        Tree::lay_out_hidden(cx, mask, c, over, &mut *d);
        // (not layer_mut(), which is what makes layers used: this runs because they are)
        let Some(l) = cx.tree.get_mut(mask).and_then(|n| n.layer.as_deref_mut()) else { return };
        let hide = std::mem::replace(&mut l.hide_source, true);
        Tree::render_shown(cx, mask, c, dl, d);
        if let Some(l) = cx.tree.get_mut(mask).and_then(|n| n.layer.as_deref_mut()) {
            l.hide_source = hide;
        }
    }

    // ---- a Rectangle's layer shadow with no layer (dil_rect_shadow.cpp) ----

    /// The layer's one effect, when it is a shadow and nothing else.
    fn shadow_of(l: &LayerAttached) -> Option<EffectParams> {
        if let Some(m) = &l.multi {
            let blurs = m.blur_enabled && m.blur > 0.0;
            if !m.shadow_enabled || blurs || m.colours() || m.mask_enabled || !m.auto_padding {
                return None;
            }
            return Some(m.shadow(font::frame_scale()));
        }
        (l.effect.kind == EffectKind::Shadow).then_some(l.effect)
    }

    /// Whether the layer would draw nothing but the shadow and the Rectangle as it is, this
    /// frame: then the shadow is drawn per pixel instead.
    pub(crate) fn box_shadow_fits(&self, id: ItemId, dl: &DrawList) -> bool {
        let (Some(n), Some(l)) = (self.get(id), self.layer(id)) else { return false };
        if !l.box_shadow
            || n.opacity < 1.0
            || dl.opacity() < 1.0
            || l.shader.is_some()
            || l.forces_layer()
            || l.mipmap
            || !l.smooth
            || l.texture_size.w > 0.0
            || l.texture_size.h > 0.0
            || l.source_rect.w > 0.0
            || l.source_rect.h > 0.0
            || l.mask_source.is_some()
            || Tree::shadow_of(l).is_none()
        {
            return false;
        }
        let Some(p) = self.panel_of(id) else { return false };
        let fill = p.color.u32() >> 24;
        if fill == 0 || p.gradient.as_ref().is_some_and(|g| !g.stops.is_empty()) {
            return false;
        }
        let bordered = p.border > 0.0 || p.border_l > 0.0 || p.border_t > 0.0 || p.border_r > 0.0 || p.border_b > 0.0;
        if bordered && (p.border_color.u32() >> 24) != fill {
            return false;
        }
        // What it holds can only leave the outline as it is over an opaque fill, and only
        // inside it.
        if n.kids().is_empty() {
            return true;
        }
        let r = fit_corners(n.frame.w, n.frame.h, panel_corners(p));
        let mut budget = 64;
        fill == 0xFF && self.all_inside(id, n.frame, r, &mut budget, true)
    }

    /// Whether everything `id` holds stays inside the rounded rectangle and draws no further
    /// than its own frame, giving up past a screenful of items. `top` is the Rectangle
    /// itself, whose clip is its square frame.
    fn all_inside(&self, id: ItemId, b: Rect, r: Corners, budget: &mut i32, top: bool) -> bool {
        let clips = self.clips(id);
        let Some(n) = self.get(id) else { return true };
        if clips && !top {
            return true;
        }
        for &k in n.kids() {
            let Some(kid) = self.get(k) else { continue };
            if !kid.visible || kid.opacity <= 0.0 || !self.shows(id, k) {
                continue;
            }
            *budget -= 1;
            if *budget < 0 || self.transformed(k) || self.layer(k).is_some_and(|l| l.spread(font::frame_scale()) > 0.0) {
                return false;
            }
            let mut f = kid.frame;
            if top && clips {
                let (x0, y0) = (f.x.max(b.x), f.y.max(b.y));
                let (x1, y1) = ((f.x + f.w).min(b.x + b.w), (f.y + f.h).min(b.y + b.h));
                f = Rect::new(x0, y0, x1 - x0, y1 - y0);
            }
            if f.w > 0.0
                && f.h > 0.0
                && (f.x < b.x
                    || f.y < b.y
                    || f.x + f.w > b.x + b.w
                    || f.y + f.h > b.y + b.h
                    || ![(f.x, f.y), (f.x + f.w, f.y), (f.x + f.w, f.y + f.h), (f.x, f.y + f.h)].iter().all(|&(x, y)| in_rounded(b, r, x, y)))
            {
                return false;
            }
            if !self.all_inside(k, b, r, budget, false) {
                return false;
            }
        }
        true
    }

    /// The shadow, before the item paints.
    pub(crate) fn box_shadow_draw(&self, id: ItemId, dl: &mut DrawList) {
        let (Some(l), Some(p)) = (self.layer(id), self.panel_of(id)) else { return };
        let Some(fx) = Tree::shadow_of(l) else { return };
        let frame = self.frame(id);
        // The blurred picture's alpha is the fill's: the shadow is that much of its own
        // colour.
        let fill = p.color.u32() >> 24;
        let a = ((fx.color >> 24) as f32 * fill as f32 / 255.0 + 0.5) as u32;
        let color = (fx.color & 0x00FF_FFFF) | (a << 24);
        // An opaque fill is painted over the shadow next: what it hides is not drawn.
        draw_gaussian_shadow(dl, frame.tl(), frame.br(), panel_corners(p), fx.radius, Vec2::new(fx.offset_x, fx.offset_y), color, fill == 0xFF);
    }
}

fn panel_corners(p: &crate::Panel) -> Corners {
    let pick = |own: f32| if own < 0.0 { p.radius } else { own };
    Corners::new(pick(p.radius_tl), pick(p.radius_tr), pick(p.radius_br), pick(p.radius_bl))
}

/// Whether the point is inside the rounded rectangle, give or take half a pixel.
fn in_rounded(b: Rect, r: Corners, px: f32, py: f32) -> bool {
    // `dx`, `dy`: how far past a corner's arc centre, towards the corner.
    let past = |rad: f32, dx: f32, dy: f32| rad > 0.0 && dx > 0.0 && dy > 0.0 && dx * dx + dy * dy > (rad + 0.5) * (rad + 0.5);
    let (x0, y0, x1, y1) = (b.x, b.y, b.x + b.w, b.y + b.h);
    !past(r.tl, x0 + r.tl - px, y0 + r.tl - py) && !past(r.tr, px - (x1 - r.tr), y0 + r.tr - py) && !past(r.br, px - (x1 - r.br), py - (y1 - r.br)) && !past(r.bl, x0 + r.bl - px, py - (y1 - r.bl))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(kind: EffectKind) -> LayerAttached {
        LayerAttached { effect: EffectParams { kind, radius: 4.0, offset_x: 3.0, offset_y: -5.0, ..EffectParams::default() }, ..LayerAttached::default() }
    }

    #[test]
    fn spread_reaches_as_far_as_the_blur_and_the_offset() {
        assert_eq!(fx(EffectKind::Blur).spread(1.0), 4.0 * BLUR_REACH);
        assert_eq!(fx(EffectKind::Shadow).spread(1.0), 4.0 * BLUR_REACH + 5.0);
        assert_eq!(fx(EffectKind::Brightness).spread(1.0), 0.0);
    }

    #[test]
    fn a_multi_effect_nests_in_the_reference_order_and_shares_levels() {
        let multi = MultiEffectDef { blur_enabled: true, blur: 0.5, brightness: 0.2, shadow_enabled: true, ..MultiEffectDef::default() };
        let l = LayerAttached { multi: Some(Box::new(multi)), ..LayerAttached::default() };
        let ch = l.chain(ItemId(Default::default()), 1.0);
        let kinds: Vec<(EffectKind, Variant)> = ch.levels().iter().map(|l| (l.fx.kind, l.variant)).collect();
        // the colour is drawn back from the blur's level; the shadow takes its own
        assert_eq!(kinds, [(EffectKind::Blur, Variant::ColorMatrix), (EffectKind::Shadow, Variant::None)]);
    }

    #[test]
    fn clip_radius_forces_a_layer_and_rounds_the_way_back() {
        let l = LayerAttached { clip_radius: 8.0, clip_br: 0.0, ..LayerAttached::default() };
        assert!(l.forces_layer());
        let back = l.back(Rect::new(1.0, 2.0, 10.0, 10.0));
        assert!(back.round_clip);
        assert_eq!((back.radii.tl, back.radii.br), (8.0, 0.0));
        let mut ch = Chain::default();
        LayerAttached::finish_chain(&mut ch, &back);
        assert_eq!(ch.levels().len(), 1);
    }
}
