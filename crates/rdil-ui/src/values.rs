//! The value types of the runtime (dil.h's "Values"): what a binding's result is, and what
//! the box model is worked out in.

pub use rdil_render::draw::Vec2;

/// Stands in for "no upper bound". A large finite number rather than infinity so that
/// arithmetic on it stays finite and never produces a NaN that would silently poison a
/// whole layout.
pub const UNBOUNDED: f32 = 1.0e30;

pub fn bounded(v: f32) -> bool {
    v < UNBOUNDED
}

pub fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// `clampf` with the guarantee that a minimum always beats a conflicting maximum, which is
/// what every layout system means by "at least this big".
pub fn fit(v: f32, lo: f32, mut hi: f32) -> f32 {
    if hi < lo {
        hi = lo;
    }
    clampf(v, lo, hi)
}

/// `frac * available + off`: what a width or a height written as a length, a percentage or
/// both resolves to.
pub fn affine(frac: f32, off: f32, avail: f32) -> f32 {
    (if bounded(avail) { frac * avail } else { 0.0 }) + off
}

/// Packed the way the vertex format wants it: 0xAABBGGRR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub v: u32,
}

impl Color {
    pub const fn new(packed: u32) -> Color {
        Color { v: packed }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { v: (a as u32) << 24 | (b as u32) << 16 | (g as u32) << 8 | r as u32 }
    }
    pub fn u32(self) -> u32 {
        self.v
    }
    /// Whether anything of it shows (DIL's name: a colour with any alpha).
    pub fn opaque(self) -> bool {
        self.v & 0xFF00_0000 != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn tl(self) -> Vec2 {
        Vec2 { x: self.x, y: self.y }
    }
    pub fn br(self) -> Vec2 {
        Vec2 { x: self.x + self.w, y: self.y + self.h }
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn deflate(self, p: f32) -> Rect {
        let (nw, nh) = (self.w - 2.0 * p, self.h - 2.0 * p);
        Rect { x: self.x + p, y: self.y + p, w: if nw > 0.0 { nw } else { 0.0 }, h: if nh > 0.0 { nh } else { 0.0 } }
    }
    pub fn contains(self, pt: Vec2) -> bool {
        pt.x >= self.x && pt.x < self.x + self.w && pt.y >= self.y && pt.y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

/// What an item is measured against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraints {
    pub min_w: f32,
    pub max_w: f32,
    pub min_h: f32,
    pub max_h: f32,
    /// The max is the parent's size, for percentages and `fill` to resolve against, rather
    /// than a limit. An Item hands its children this: it puts each one where it says at
    /// its own size, so a child written wider than its parent is that wide. A
    /// layout hands down a real limit.
    pub reference: bool,
}

impl Default for Constraints {
    fn default() -> Constraints {
        Constraints { min_w: 0.0, max_w: UNBOUNDED, min_h: 0.0, max_h: UNBOUNDED, reference: false }
    }
}

/// How an item decides its extent on one axis.
///
/// - `Fill`: take the whole available extent (falls back to content if free)
/// - `Content`: shrink-wrap whatever is inside
/// - `Affine`: frac * available + off -- a plain `height: 40` is frac 0, a `width: 50%` is
///   off 0, and `width: 100% - 40` is both
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SizeMode {
    #[default]
    Fill,
    Content,
    Affine,
}

/// Cross-axis placement inside a layout, and glyph placement inside a Text. `Implicit` is
/// a Text's alignment when none was written: it follows the direction of the text, where
/// an explicit `Start` is mirrored with the layout. `Justify` only a Text's lines take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Align {
    Start,
    Center,
    End,
    #[default]
    Stretch,
    Implicit,
    Justify,
}

/// The point an item's `rotation` and `scale` turn and grow about, one of nine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TransformOrigin {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

/// The per-frame context (the part layout reads; the draw list and the frame's input come
/// with painting and input).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctx {
    /// density / 160; a bare DIL number is scaled by this
    pub scale: f32,
    /// seconds since the last frame, for inertia
    pub dt: f32,
    /// the area the root is laid out into
    pub bounds: Rect,
    /// Surface pixels per device pixel, which is what a `px` length means. 1 on a device;
    /// in the desktop preview it is the zoom.
    pub px: f32,
    /// seconds from some fixed point, on the same clock as dt
    pub time: f64,
    /// The input session these frames run with (DIL's Ctx::session, D69): a window of its
    /// own has one, and build() drains its queue. 0 is the screen's own.
    pub session: SessionId,
}

/// A window's input session (DIL's input::Session): its queue, its key results, the
/// modifiers held, where its pointer hovers, its cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u32);

impl SessionId {
    /// the screen's own
    pub const MAIN: SessionId = SessionId(0);
}

impl Default for Ctx {
    fn default() -> Ctx {
        Ctx { scale: 1.0, dt: 0.0, bounds: Rect::default(), px: 1.0, time: 0.0, session: SessionId::MAIN }
    }
}
