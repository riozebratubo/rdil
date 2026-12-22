//! Canvas -- Context2D (dil_canvas.h, dil_canvas.cpp, and dil_painted's PainterPath),
//! retained: what a context draws stays drawn until it is cleared, and onPaint
//! runs when the Canvas first shows, when it changes size, and when `request_paint` asks --
//! not every frame.
//!
//! What a context draws is kept as a list of operations, each with the state it was drawn
//! under, and each one's triangles recorded the first time they are made, so a Canvas that
//! is not repainted costs a copy a frame. The Canvas draws into a layer of its own.
//! Coordinates are the Canvas's own dp.
//!
//! A context is a value ([`CanvasContext`]) whose fields mirror the Canvas's own state:
//! every call writes them to the Canvas first and reads back what it changed, so the state
//! carries from one onPaint to the next. Every call takes the tree, where DIL's context
//! holds a pointer to its Canvas.
//!
//! onPaint, onPainted, onImageLoaded and a requestAnimationFrame callback are [`Fire`]
//! tokens (D27). [`run_paint`] is where onPaint runs, as the Canvas is painted (D36).

use crate::Cx;
use crate::container::Container;
use crate::image::Image;
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Kind, Tree};
use crate::paint::ZPass;
use crate::pictures::ImageStatus;
use crate::values::{Color, Ctx, Vec2};
use rdil_core::Idx;
use rdil_render::box_shadow::draw_gaussian_shadow;
use rdil_render::draw::{
    BLUR_REACH, BlendMode, ClipRect, Corners, DrawIdx, DrawList, DrawRecording, EffectKind, EffectParams, GradientStop, LayerBack, LayerKey, Mat2D, Sampler, TextureId, Variant,
    VariantParams, blend_needs_shader, premultiply_rgba,
};
use rdil_render::font::{self, Elide, Layout, Selected, Span, Style, Wrap};
use rdil_render::gpu;
use rdil_render::gradient::{GradientKind, GradientSpec, begin_gradient, end_gradient};
use rdil_render::layer_fx::{use_blend_shader, use_opacity_mask, use_pattern};
use rdil_render::path::{Cap, FillRule, Join, Path, StrokeStyle, add_text_outline, dash_path, fill_path, fill_path_stencil, miter_from_pen, path_fill_contains, split_crossings, stroke_overlaps, stroke_path};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const PI: f32 = std::f32::consts::PI;
const TAU: f32 = std::f32::consts::TAU;
const DEG: f32 = 57.295_78;

/// renderTarget: Canvas.FramebufferObject: a colour fill of more points than this is drawn
/// by stencil and cover.
const STENCIL_POINTS: usize = 64;
const MAX_IMAGE_SIDE: f32 = 16384.0;
const MAX_IMAGE_PIXELS: usize = 16 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasId(pub(crate) Idx<Canvas>);

// ---------------------------------------------------------------------------
// PainterPath (dil_painted)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathOp {
    Move(Vec2),
    Line(Vec2),
    Quad(Vec2, Vec2),
    Cubic(Vec2, Vec2, Vec2),
    Close,
}

/// A path: contours of lines and curves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PainterPath {
    ops: Vec<PathOp>,
    cur: Vec2,
}

impl PainterPath {
    pub fn move_to(&mut self, p: Vec2) {
        // Two in a row are one: the first began nothing.
        match self.ops.last_mut() {
            Some(last @ PathOp::Move(_)) => *last = PathOp::Move(p),
            _ => self.ops.push(PathOp::Move(p)),
        }
        self.cur = p;
    }
    /// Drawing on from a closed contour starts a new one where the pen is.
    fn reopen(&mut self) {
        // A path starts a contour at the origin when nothing did.
        if self.ops.is_empty() {
            self.move_to(Vec2::default());
        }
        if self.ops.last() == Some(&PathOp::Close) {
            self.ops.push(PathOp::Move(self.cur));
        }
    }
    pub fn line_to(&mut self, p: Vec2) {
        self.reopen();
        self.ops.push(PathOp::Line(p));
        self.cur = p;
    }
    pub fn quad_to(&mut self, c: Vec2, p: Vec2) {
        self.reopen();
        self.ops.push(PathOp::Quad(c, p));
        self.cur = p;
    }
    pub fn cubic_to(&mut self, c1: Vec2, c2: Vec2, p: Vec2) {
        self.reopen();
        self.ops.push(PathOp::Cubic(c1, c2, p));
        self.cur = p;
    }
    pub fn close_subpath(&mut self) {
        if matches!(self.ops.last(), None | Some(PathOp::Close)) {
            return;
        }
        self.ops.push(PathOp::Close);
        // Back where the contour began.
        if let Some(start) = self.ops.iter().rev().find_map(|op| match op {
            PathOp::Move(p) => Some(*p),
            _ => None,
        }) {
            self.cur = start;
        }
    }
    /// Four corners, closed.
    fn quad(&mut self, p: [Vec2; 4]) {
        self.move_to(p[0]);
        self.line_to(p[1]);
        self.line_to(p[2]);
        self.line_to(p[3]);
        self.close_subpath();
    }
    pub fn current_position(&self) -> Vec2 {
        self.cur
    }
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
    pub fn clear(&mut self) {
        self.ops.clear();
        self.cur = Vec2::default();
    }
    pub fn steps(&self) -> &[PathOp] {
        &self.ops
    }
}

/// A path in canvas dp into a flattened one, through `m`.
fn build_path(pp: &PainterPath, m: &Mat2D, out: &mut Path) {
    out.clear();
    for op in &pp.ops {
        match *op {
            PathOp::Move(p) => out.move_to(m.map(p)),
            PathOp::Line(p) => out.line_to(m.map(p)),
            PathOp::Quad(c, p) => out.quad_to(m.map(c), m.map(p)),
            PathOp::Cubic(c1, c2, p) => out.cubic_to(m.map(c1), m.map(c2), m.map(p)),
            PathOp::Close => out.close(),
        }
    }
}

// ---------------------------------------------------------------------------
// Colours, fonts and words
// ---------------------------------------------------------------------------

/// Where the alpha of an eight-digit hex colour is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HexOrder {
    ArgbFirst,
    Css,
}

const NAMED: &str = "aliceblue F0F8FF antiquewhite FAEBD7 aqua 00FFFF aquamarine 7FFFD4 azure F0FFFF beige F5F5DC bisque FFE4C4 black 000000 \
blanchedalmond FFEBCD blue 0000FF blueviolet 8A2BE2 brown A52A2A burlywood DEB887 cadetblue 5F9EA0 chartreuse 7FFF00 chocolate D2691E \
coral FF7F50 cornflowerblue 6495ED cornsilk FFF8DC crimson DC143C cyan 00FFFF darkblue 00008B darkcyan 008B8B darkgoldenrod B8860B \
darkgray A9A9A9 darkgreen 006400 darkgrey A9A9A9 darkkhaki BDB76B darkmagenta 8B008B darkolivegreen 556B2F darkorange FF8C00 \
darkorchid 9932CC darkred 8B0000 darksalmon E9967A darkseagreen 8FBC8F darkslateblue 483D8B darkslategray 2F4F4F darkslategrey 2F4F4F \
darkturquoise 00CED1 darkviolet 9400D3 deeppink FF1493 deepskyblue 00BFFF dimgray 696969 dimgrey 696969 dodgerblue 1E90FF firebrick B22222 \
floralwhite FFFAF0 forestgreen 228B22 fuchsia FF00FF gainsboro DCDCDC ghostwhite F8F8FF gold FFD700 goldenrod DAA520 gray 808080 \
green 008000 greenyellow ADFF2F grey 808080 honeydew F0FFF0 hotpink FF69B4 indianred CD5C5C indigo 4B0082 ivory FFFFF0 khaki F0E68C \
lavender E6E6FA lavenderblush FFF0F5 lawngreen 7CFC00 lemonchiffon FFFACD lightblue ADD8E6 lightcoral F08080 lightcyan E0FFFF \
lightgoldenrodyellow FAFAD2 lightgray D3D3D3 lightgreen 90EE90 lightgrey D3D3D3 lightpink FFB6C1 lightsalmon FFA07A lightseagreen 20B2AA \
lightskyblue 87CEFA lightslategray 778899 lightslategrey 778899 lightsteelblue B0C4DE lightyellow FFFFE0 lime 00FF00 limegreen 32CD32 \
linen FAF0E6 magenta FF00FF maroon 800000 mediumaquamarine 66CDAA mediumblue 0000CD mediumorchid BA55D3 mediumpurple 9370DB \
mediumseagreen 3CB371 mediumslateblue 7B68EE mediumspringgreen 00FA9A mediumturquoise 48D1CC mediumvioletred C71585 midnightblue 191970 \
mintcream F5FFFA mistyrose FFE4E1 moccasin FFE4B5 navajowhite FFDEAD navy 000080 oldlace FDF5E6 olive 808000 olivedrab 6B8E23 orange FFA500 \
orangered FF4500 orchid DA70D6 palegoldenrod EEE8AA palegreen 98FB98 paleturquoise AFEEEE palevioletred DB7093 papayawhip FFEFD5 \
peachpuff FFDAB9 peru CD853F pink FFC0CB plum DDA0DD powderblue B0E0E6 purple 800080 red FF0000 rosybrown BC8F8F royalblue 4169E1 \
saddlebrown 8B4513 salmon FA8072 sandybrown F4A460 seagreen 2E8B57 seashell FFF5EE sienna A0522D silver C0C0C0 skyblue 87CEEB \
slateblue 6A5ACD slategray 708090 slategrey 708090 snow FFFAFA springgreen 00FF7F steelblue 4682B4 tan D2B48C teal 008080 thistle D8BFD8 \
tomato FF6347 turquoise 40E0D0 violet EE82EE wheat F5DEB3 white FFFFFF whitesmoke F5F5F5 yellow FFFF00 yellowgreen 9ACD32";

/// A colour name -- "steelblue", in lower case -- as 0xRRGGBB (dil_color.h's
/// color_by_name). None when it is none.
pub fn color_by_name(low: &str) -> Option<u32> {
    let mut words = NAMED.split_ascii_whitespace();
    while let (Some(name), Some(hex)) = (words.next(), words.next()) {
        if name == low {
            return u32::from_str_radix(hex, 16).ok();
        }
    }
    None
}

/// A colour from a string, in the #argb or CSS order (dil_color.h): "#rgb",
/// "#rrggbb", eight hex digits, "transparent" and the SVG names.
pub fn color_from_string(s: &str, order: HexOrder) -> Option<Color> {
    let Some(h) = s.strip_prefix('#') else {
        let low = s.to_ascii_lowercase();
        if low == "transparent" {
            return Some(Color::rgba(0, 0, 0, 0));
        }
        let mut words = NAMED.split_ascii_whitespace();
        while let (Some(name), Some(hex)) = (words.next(), words.next()) {
            if name == low {
                let rgb = u32::from_str_radix(hex, 16).ok()?;
                return Some(Color::rgba((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255));
            }
        }
        return None;
    };
    let d: Vec<u8> = h.bytes().map(|c| (c as char).to_digit(16).map(|v| v as u8)).collect::<Option<_>>()?;
    let byte = |i: usize| d[i] * 16 + d[i + 1];
    match d.len() {
        3 => Some(Color::rgba(d[0] * 17, d[1] * 17, d[2] * 17, 255)),
        6 => Some(Color::rgba(byte(0), byte(2), byte(4), 255)),
        8 => Some(match order {
            HexOrder::ArgbFirst => Color::rgba(byte(2), byte(4), byte(6), byte(0)),
            HexOrder::Css => Color::rgba(byte(0), byte(2), byte(4), byte(6)),
        }),
        _ => None,
    }
}

/// strtof() over the front of `s`: the number and how many bytes it took.
fn leading_float(s: &str) -> Option<(f32, usize)> {
    let b = s.as_bytes();
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let sign = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let mut end = digits(sign);
    let mut any = end > sign;
    if b.get(end) == Some(&b'.') {
        let after = digits(end + 1);
        any = any || after > end + 1;
        end = after;
    }
    if !any {
        return None;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let from = end + 1 + usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        let after = digits(from);
        if after > from {
            end = after;
        }
    }
    rdil_sys::parse_f32(&s[..end]).map(|v| (v, end))
}

/// The numbers of `name(...)`, percentages on 0..255 (the alpha's on 0..1).
fn css_numbers(s: &str, name: &str, v: &mut [f32; 4]) -> Option<usize> {
    let mut rest = s.strip_prefix(name)?.strip_prefix('(')?;
    if !s.ends_with(')') {
        return None;
    }
    let mut n = 0;
    while !rest.is_empty() && !rest.starts_with(')') && n < 4 {
        let (value, used) = leading_float(rest)?;
        if !value.is_finite() {
            return None;
        }
        v[n] = value;
        rest = &rest[used..];
        if let Some(after) = rest.strip_prefix('%') {
            v[n] = v[n] / 100.0 * if n == 3 { 1.0 } else { 255.0 };
            rest = after;
        }
        n += 1;
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
    (n >= 3).then_some(n)
}

/// Context2D's colour spellings: rgb(), rgba(), hsl(), hsla(), and what a colour string reads.
pub fn parse_css_color(s0: &str) -> Option<Color> {
    let s: String = s0.chars().filter(|&c| c != ' ' && c != '\t').map(|c| c.to_ascii_lowercase()).collect();
    let mut v = [0.0, 0.0, 0.0, 1.0];
    let channel = |x: f32| x.clamp(0.0, 255.0) as u8;
    let alpha = |a: f32| (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    if let Some(n) = css_numbers(&s, "rgba", &mut v).or_else(|| css_numbers(&s, "rgb", &mut v)) {
        let a = if n > 3 { v[3] } else { 1.0 };
        return Some(Color::rgba(channel(v[0]), channel(v[1]), channel(v[2]), alpha(a)));
    }
    if let Some(n) = css_numbers(&s, "hsla", &mut v).or_else(|| css_numbers(&s, "hsl", &mut v)) {
        // The percentages came out on 0..255; hue in degrees.
        let h = ((v[0] % 360.0) + 360.0) % 360.0 / 60.0;
        let (sat, lig) = ((v[1] / 255.0).clamp(0.0, 1.0), (v[2] / 255.0).clamp(0.0, 1.0));
        let ch = (1.0 - (2.0 * lig - 1.0).abs()) * sat;
        let x = ch * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h {
            _ if h < 1.0 => (ch, x, 0.0),
            _ if h < 2.0 => (x, ch, 0.0),
            _ if h < 3.0 => (0.0, ch, x),
            _ if h < 4.0 => (0.0, x, ch),
            _ if h < 5.0 => (x, 0.0, ch),
            _ => (ch, 0.0, x),
        };
        let m = lig - ch * 0.5;
        let a = if n > 3 { v[3] } else { 1.0 };
        let out = |c: f32| ((c + m) * 255.0 + 0.5) as u8;
        return Some(Color::rgba(out(r), out(g), out(b), alpha(a)));
    }
    color_from_string(s0, HexOrder::ArgbFirst)
}

/// A CSS font as Context2D's `font` is written ("bold 16px Roboto").
#[derive(Clone, Debug, PartialEq)]
struct FontSpec {
    family: String,
    /// user units
    size: f32,
    weight: i32,
    italic: bool,
}

fn parse_font(f: &str) -> FontSpec {
    let mut out = FontSpec { family: String::new(), size: 10.0, weight: 400, italic: false };
    let b = f.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        let mut j = i;
        while j < b.len() && b[j] != b' ' {
            j += 1;
        }
        let w = &f[i..j];
        let Some(&first) = w.as_bytes().first() else { break };
        match w {
            "italic" | "oblique" => out.italic = true,
            "bold" | "bolder" => out.weight = 700,
            "normal" | "lighter" => {}
            _ if w.len() == 3 && w.bytes().all(|c| c.is_ascii_digit()) => out.weight = w.parse().unwrap_or(400),
            _ if first.is_ascii_digit() || first == b'.' => {
                out.size = leading_float(w).map_or(0.0, |v| v.0);
                if w.contains("pt") {
                    out.size *= 4.0 / 3.0;
                }
                // The rest is the family, quotes and all.
                // the first of the families, then its quotes
                let family = f.get(j + 1..).unwrap_or("").split(',').next().unwrap_or("").trim_matches([' ', '"', '\'']);
                if !matches!(family, "sans-serif" | "serif" | "monospace") {
                    out.family = family.to_string();
                }
                return out;
            }
            _ => {}
        }
        i = j;
    }
    out
}

fn composite_mode(op: &str) -> BlendMode {
    use BlendMode as B;
    let mode = match op {
        "source-in" => B::SourceIn,
        "source-out" => B::SourceOut,
        "source-atop" => B::SourceAtop,
        "destination-over" => B::DestinationOver,
        "destination-in" => B::DestinationIn,
        "destination-out" => B::DestinationOut,
        "destination-atop" => B::DestinationAtop,
        "xor" => B::Xor,
        "copy" => B::Copy,
        "clear" => B::Clear,
        "destination" => B::Destination,
        "lighter" | "plus" => B::Add,
        "multiply" => B::Multiply,
        "screen" => B::Screen,
        "overlay" => B::Overlay,
        "darken" => B::Darken,
        "lighten" => B::Lighten,
        "color-dodge" => B::ColorDodge,
        "color-burn" => B::ColorBurn,
        "hard-light" => B::HardLight,
        "soft-light" => B::SoftLight,
        "difference" => B::Difference,
        "exclusion" => B::Exclusion,
        "hue" => B::Hue,
        "saturation" => B::Saturation,
        "color" => B::Color,
        "luminosity" => B::Luminosity,
        _ => B::Normal,
    };
    // One that reads what is under it is drawn through the blend shader.
    if blend_needs_shader(mode) {
        use_blend_shader();
    }
    mode
}

// ---------------------------------------------------------------------------
// Styles and gradients
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct GradientData {
    kind: GradientKind,
    x0: f32,
    y0: f32,
    r0: f32,
    x1: f32,
    y1: f32,
    r1: f32,
    /// conical, degrees
    angle: f32,
    stops: Vec<GradientStop>,
}

/// A gradient a context made, to be a style. A handle: copies share the stops.
#[derive(Clone, Debug, Default)]
pub struct CanvasGradient(Option<Rc<RefCell<GradientData>>>);

/// What `addColorStop`, `fillStyle` and `strokeStyle` take as a colour.
pub trait ColorValue {
    /// None: not a colour, so nothing changes.
    fn color(&self) -> Option<Color>;
}

impl ColorValue for Color {
    fn color(&self) -> Option<Color> {
        Some(*self)
    }
}
impl ColorValue for str {
    fn color(&self) -> Option<Color> {
        parse_css_color(self)
    }
}
impl ColorValue for String {
    fn color(&self) -> Option<Color> {
        parse_css_color(self)
    }
}

impl CanvasGradient {
    pub fn add_color_stop(&self, offset: f32, c: &(impl ColorValue + ?Sized)) {
        let Some(d) = &self.0 else { return };
        // (a string that is no colour is a see-through stop)
        let s = GradientStop { at: offset.clamp(0.0, 1.0), col: c.color().unwrap_or(Color::rgba(0, 0, 0, 0)).u32() };
        // Sorted by offset; equal offsets keep the order they came in (a hard edge).
        let mut d = d.borrow_mut();
        let at = d.stops.partition_point(|k| !(s.at < k.at));
        d.stops.insert(at, s);
    }
}

/// A picture repeated (createPattern), to be a style.
#[derive(Clone, Debug, Default)]
pub struct CanvasPattern {
    source: String,
    image: Option<ItemId>,
    rep_x: bool,
    rep_y: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StyleKind {
    #[default]
    Color,
    Gradient,
    Pattern,
}

/// fillStyle and strokeStyle: a colour, a gradient or a pattern.
#[derive(Clone, Debug)]
pub struct CanvasStyle {
    pub kind: StyleKind,
    pub color: Color,
    pub gradient: CanvasGradient,
    pub pattern: CanvasPattern,
}

impl Default for CanvasStyle {
    fn default() -> CanvasStyle {
        CanvasStyle { kind: StyleKind::Color, color: Color::rgba(0, 0, 0, 255), gradient: CanvasGradient::default(), pattern: CanvasPattern::default() }
    }
}

impl CanvasStyle {
    /// A colour or its spelling; a string that is no colour leaves the style as it was.
    pub fn set(&mut self, v: &(impl ColorValue + ?Sized)) {
        if let Some(c) = v.color() {
            self.kind = StyleKind::Color;
            self.color = c;
        }
    }
    pub fn set_gradient(&mut self, g: &CanvasGradient) {
        self.kind = StyleKind::Gradient;
        self.gradient = g.clone();
    }
    pub fn set_pattern(&mut self, p: &CanvasPattern) {
        self.kind = StyleKind::Pattern;
        self.pattern = p.clone();
    }
    /// addColorStop on the gradient this style holds.
    pub fn add_color_stop(&self, offset: f32, c: &(impl ColorValue + ?Sized)) {
        if self.kind == StyleKind::Gradient {
            self.gradient.add_color_stop(offset, c);
        }
    }
    fn first_stop(&self) -> u32 {
        self.gradient.0.as_ref().and_then(|d| d.borrow().stops.first().map(|s| s.col)).unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// ImageData
// ---------------------------------------------------------------------------

/// getImageData's answer, and what putImageData takes: straight RGBA, a channel an int
/// 0..255, rows top to bottom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CanvasImageData {
    pub width: i32,
    pub height: i32,
    pub data: Vec<i32>,
}

/// An ImageData's size from the script's numbers, when it is one that can be held; a size
/// gone wrong is none.
fn image_data_size(w: f32, h: f32) -> Option<(i32, i32)> {
    if !((0.0..=MAX_IMAGE_SIDE).contains(&w) && (0.0..=MAX_IMAGE_SIDE).contains(&h)) {
        if !w.is_nan() && !h.is_nan() {
            eprintln!("dil: Canvas image data of {w} x {h} is too large to hold");
        }
        return None;
    }
    let (iw, ih) = (w as i32, h as i32);
    if iw as usize * ih as usize > MAX_IMAGE_PIXELS {
        eprintln!("dil: Canvas image data of {iw} x {ih} is too large to hold");
        return None;
    }
    Some((iw, ih))
}

/// The pixels an op holds, and their texture once it is drawn.
#[derive(Debug)]
struct Pixels {
    w: i32,
    h: i32,
    rgba: Vec<u8>,
    /// (texture, the graphics generation it was made in)
    tex: Cell<(TextureId, i32)>,
}

impl Drop for Pixels {
    fn drop(&mut self) {
        let (tex, generation) = self.tex.get();
        if tex != 0 && generation == gpu::generation() {
            gpu::destroy_texture(tex);
        }
    }
}

impl Pixels {
    /// None for a size no ImageData can have. `width` and `height` are fields a script may
    /// write, so they are held to what createImageData could have made.
    fn of(d: &CanvasImageData) -> Option<Rc<Pixels>> {
        let (w, h) = image_data_size(d.width as f32, d.height as f32).filter(|&(w, h)| w > 0 && h > 0)?;
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        for (o, &v) in rgba.iter_mut().zip(&d.data) {
            *o = v.clamp(0, 255) as u8;
        }
        Some(Rc::new(Pixels { w, h, rgba, tex: Cell::new((0, -1)) }))
    }

    /// Kept straight, as ImageData is; the texture premultiplied, as every one is.
    fn texture(&self) -> TextureId {
        let (tex, generation) = self.tex.get();
        if tex != 0 && generation == gpu::generation() {
            return tex;
        }
        let mut pm = vec![0u8; self.rgba.len()];
        premultiply_rgba(&self.rgba, &mut pm);
        let tex = gpu::create_texture(self.w, self.h, gpu::Format::Rgba8, Some(&pm));
        self.tex.set((tex, gpu::generation()));
        tex
    }
}

// ---------------------------------------------------------------------------
// The state, and the list
// ---------------------------------------------------------------------------

/// Context2D's state, as save() keeps it.
#[derive(Clone, Debug)]
pub struct CanvasState {
    pub stroke_style: CanvasStyle,
    pub fill_style: CanvasStyle,
    pub line_width: f32,
    pub line_cap: String,
    /// "" until written: an over-long miter is then cut off at a pen's limit, where a
    /// written "miter" is bevelled past SVG's ratio, so the two differ.
    pub line_join: String,
    pub miter_limit: f32,
    pub line_dash_offset: f32,
    pub global_alpha: f32,
    pub global_composite_operation: String,
    pub font: String,
    pub text_align: String,
    pub text_baseline: String,
    pub shadow_color: Color,
    pub shadow_blur: f32,
    pub shadow_offset_x: f32,
    pub shadow_offset_y: f32,
    /// Dil.WindingFill (1, the default) or Dil.OddEvenFill (0).
    pub fill_rule: i32,
    // Not fields: the transform, the dash pattern and the clip.
    xf: Mat2D,
    dash: Vec<f32>,
    clip: i32,
}

impl Default for CanvasState {
    fn default() -> CanvasState {
        CanvasState {
            stroke_style: CanvasStyle::default(),
            fill_style: CanvasStyle::default(),
            line_width: 1.0,
            line_cap: "butt".into(),
            line_join: String::new(),
            miter_limit: 10.0,
            line_dash_offset: 0.0,
            global_alpha: 1.0,
            global_composite_operation: "source-over".into(),
            font: "10px sans-serif".into(),
            text_align: "start".into(),
            text_baseline: "alphabetic".into(),
            shadow_color: Color::rgba(0, 0, 0, 0),
            shadow_blur: 0.0,
            shadow_offset_x: 0.0,
            shadow_offset_y: 0.0,
            fill_rule: 1,
            xf: Mat2D::default(),
            dash: Vec::new(),
            clip: -1,
        }
    }
}

impl CanvasState {
    /// ctx.fillRule as a FillRule; or the HTML canvas's word for one call, any other word
    /// leaving the state's.
    fn rule(&self, word: &str) -> FillRule {
        match word {
            "evenodd" => FillRule::OddEven,
            "nonzero" => FillRule::Winding,
            _ if self.fill_rule == 0 => FillRule::OddEven,
            _ => FillRule::Winding,
        }
    }
}

/// Text as it was asked for, drawn when the list is.
#[derive(Clone, Debug)]
struct TextDraw {
    text: String,
    font: FontSpec,
    align: String,
    baseline: String,
    max_width: f32,
}

/// Where a picture comes from.
#[derive(Clone, Debug)]
pub enum ImageSource {
    Url(String),
    /// an Image element
    Item(ItemId),
}

impl From<&str> for ImageSource {
    fn from(s: &str) -> ImageSource {
        ImageSource::Url(s.to_string())
    }
}
impl From<&String> for ImageSource {
    fn from(s: &String) -> ImageSource {
        ImageSource::Url(s.clone())
    }
}
impl From<ItemId> for ImageSource {
    fn from(it: ItemId) -> ImageSource {
        ImageSource::Item(it)
    }
}

#[derive(Clone, Debug)]
enum OpKind {
    Fill,
    Stroke,
    Clear,
    Text(TextDraw),
    /// a picture, from the source rect (None: all of it) at (dx, dy), at a size (None: the
    /// source's)
    Image { src: ImageSource, part: Option<[f32; 4]>, size: Option<[f32; 2]> },
    /// drawImage(imageData)
    Pixels(Rc<Pixels>),
    /// putImageData
    Put(Rc<Pixels>),
}

/// The triangles of an op, kept while they still hold.
#[derive(Clone, Debug, Default)]
struct OpCache {
    mesh: DrawRecording,
    uncacheable: bool,
    /// (scale, font generation, atlas epoch, graphics generation) of `mesh`
    key: Option<(f32, u32, u32, i32)>,
    // Stroke: whether the line may lie on itself, and the box it is drawn in from the
    // canvas's corner, worked out once for the scale `once_s`.
    once_s: Option<f32>,
    once: Option<ClipRect>,
}

/// One thing a context drew, with everything it was drawn under.
#[derive(Clone, Debug)]
struct Op {
    kind: OpKind,
    /// user space -> canvas dp, when it was drawn
    xf: Mat2D,
    alpha: f32,
    blend: BlendMode,
    clip: i32,
    style: CanvasStyle,
    /// Fill and Stroke: the path, already in canvas dp
    path: PainterPath,
    rule: FillRule,
    /// user units
    width: f32,
    cap: Cap,
    join: Join,
    miter: f32,
    svg_miter: bool,
    dash: Vec<f32>,
    dash_offset: f32,
    shadow: Color,
    shadow_blur: f32,
    shadow_x: f32,
    shadow_y: f32,
    /// Fill: the path is this rectangle alone, in canvas dp, its corners all `.2` round: its
    /// shadow needs no layer.
    box_: Option<(Vec2, Vec2, f32)>,
    dx: f32,
    dy: f32,
    cache: OpCache,
}

impl Op {
    /// The op every drawing call starts from: the state it is drawn under.
    fn from(st: &CanvasState, kind: OpKind) -> Op {
        Op {
            kind,
            xf: st.xf,
            alpha: st.global_alpha.clamp(0.0, 1.0),
            blend: composite_mode(&st.global_composite_operation),
            clip: st.clip,
            style: CanvasStyle::default(),
            path: PainterPath::default(),
            rule: FillRule::Winding,
            width: st.line_width,
            cap: match st.line_cap.as_str() {
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => Cap::Flat,
            },
            join: match st.line_join.as_str() {
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => Join::Miter,
            },
            miter: st.miter_limit,
            svg_miter: st.line_join == "miter",
            dash: st.dash.clone(),
            dash_offset: st.line_dash_offset,
            shadow: st.shadow_color,
            shadow_blur: st.shadow_blur,
            shadow_x: st.shadow_offset_x,
            shadow_y: st.shadow_offset_y,
            box_: None,
            dx: 0.0,
            dy: 0.0,
            cache: OpCache::default(),
        }
    }
}

/// A clip() path, intersected with the clip in force when it was set.
#[derive(Clone, Debug)]
struct Clip {
    path: PainterPath,
    rule: FillRule,
    parent: i32,
    /// what the draw list knows its mask by
    name: LayerKey,
}

/// A picture named by URL: an Image item of the Canvas's own, in no container.
#[derive(Clone, Debug)]
struct Picture {
    url: String,
    image: ItemId,
    announced: bool,
}

/// The current path while it is one rectangle and nothing else, in canvas dp. Holds while
/// the path still has `steps` steps.
#[derive(Clone, Copy, Debug, Default)]
struct BoxHint {
    steps: usize,
    a: Vec2,
    b: Vec2,
    r: f32,
}

/// The rectangle with corners `r` round under `xf`, when `xf` neither turns nor stretches
/// it, so it is still one.
fn box_hint(xf: &Mat2D, x: f32, y: f32, w: f32, h: f32, r: f32, steps: usize) -> BoxHint {
    let k = xf.a.abs();
    if xf.b != 0.0 || xf.c != 0.0 || k <= 0.0 || (k - xf.d.abs()).abs() > k * 1e-5 {
        return BoxHint::default();
    }
    let (p, q) = (xf.map(Vec2::new(x, y)), xf.map(Vec2::new(x + w, y + h)));
    let a = Vec2::new(p.x.min(q.x), p.y.min(q.y));
    let b = Vec2::new(p.x.max(q.x), p.y.max(q.y));
    if b.x <= a.x || b.y <= a.y {
        return BoxHint::default();
    }
    BoxHint { steps, a, b, r: r * k }
}

/// The corners of a rectangle under `m`.
fn corners(m: &Mat2D, x: f32, y: f32, w: f32, h: f32) -> [Vec2; 4] {
    [m.map(Vec2::new(x, y)), m.map(Vec2::new(x + w, y)), m.map(Vec2::new(x + w, y + h)), m.map(Vec2::new(x, y + h))]
}

/// An arc of the ellipse at (cx, cy) with radii rx, ry, from a0 to a1 radians (clockwise on
/// screen as they grow), as cubics of at most a quarter turn each, through `m` into `path`;
/// joined to what is there by a line, or started.
#[allow(clippy::too_many_arguments)]
fn add_arc(path: &mut PainterPath, m: &Mat2D, cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32) {
    let sweep = a1 - a0;
    let turns = (sweep.abs() / (PI * 0.5) - 1e-4).ceil();
    // a sweep is a turn at most; NaN is one
    let segs = if turns >= 1.0 { if turns < 8.0 { turns as i32 } else { 8 } } else { 1 };
    let step = sweep / segs as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let pt = |a: f32| m.map(Vec2::new(cx + rx * a.cos(), cy + ry * a.sin()));
    let p0 = pt(a0);
    if path.is_empty() {
        path.move_to(p0);
    } else {
        path.line_to(p0);
    }
    let mut a = a0;
    for _ in 0..segs {
        let b = a + step;
        let c1 = m.map(Vec2::new(cx + rx * (a.cos() - k * a.sin()), cy + ry * (a.sin() + k * a.cos())));
        let c2 = m.map(Vec2::new(cx + rx * (b.cos() + k * b.sin()), cy + ry * (b.sin() - k * b.cos())));
        path.cubic_to(c1, c2, pt(b));
        a = b;
    }
}

/// A Canvas: its context's state, what has been drawn, and its handlers.
#[derive(Debug)]
pub struct Canvas {
    pub on_paint: Option<Fire>,
    pub on_painted: Option<Fire>,
    pub on_image_loaded: Option<Fire>,
    /// renderTarget: Canvas.FramebufferObject: a colour fill of many points is drawn by
    /// stencil and cover.
    pub framebuffer_object: bool,
    state: CanvasState,
    stack: Vec<CanvasState>,
    /// the current path, in canvas dp
    path: PainterPath,
    box_hint: BoxHint,
    ops: Vec<Op>,
    clips: Vec<Clip>,
    pictures: Vec<Picture>,
    frames: Vec<(i32, Fire)>,
    next_frame_id: i32,
    dirty: bool,
    last_w: f32,
    last_h: f32,
    last_s: f32,
}

impl Default for Canvas {
    fn default() -> Canvas {
        Canvas {
            on_paint: None,
            on_painted: None,
            on_image_loaded: None,
            framebuffer_object: false,
            state: CanvasState::default(),
            stack: Vec::new(),
            path: PainterPath::default(),
            box_hint: BoxHint::default(),
            ops: Vec::new(),
            clips: Vec::new(),
            pictures: Vec::new(),
            frames: Vec::new(),
            next_frame_id: 1,
            dirty: true,
            last_w: -1.0,
            last_h: -1.0,
            last_s: 0.0,
        }
    }
}

impl Canvas {
    /// Its size in its own dp, as the last frame laid it out.
    pub fn width_dp(&self) -> f32 {
        self.last_w.max(0.0)
    }
    pub fn height_dp(&self) -> f32 {
        self.last_h.max(0.0)
    }
    /// How many ops and clips the canvas keeps (for tests).
    pub fn op_count(&self) -> usize {
        self.ops.len()
    }
    pub fn clip_count(&self) -> usize {
        self.clips.len()
    }

    fn clear_all(&mut self) {
        self.ops.clear();
        // The clips the state still names stay; any other goes with what it clipped.
        if self.state.clip < 0 && self.stack.is_empty() {
            self.clips.clear();
        }
    }

    /// A clear of the whole canvas under clip `k`: what was drawn only inside k's region --
    /// under k, or under a clip within it -- is gone.
    fn clear_within(&mut self, k: i32) {
        if k < 0 || k as usize >= self.clips.len() {
            return;
        }
        let clips = &self.clips;
        self.ops.retain(|op| {
            let mut c = op.clip;
            while c >= 0 && (c as usize) < clips.len() {
                if c == k {
                    return false;
                }
                c = clips[c as usize].parent;
            }
            true
        });
    }

    fn add_clip(&mut self, rule: FillRule, name: LayerKey) -> i32 {
        use_opacity_mask();
        // A clip already in force, written again, leaves the region as it is.
        let mut k = self.state.clip;
        while k >= 0 && (k as usize) < self.clips.len() {
            let c = &self.clips[k as usize];
            if c.rule == rule && c.path == self.path {
                return self.state.clip;
            }
            k = c.parent;
        }
        self.clips.push(Clip { path: self.path.clone(), rule, parent: self.state.clip, name });
        self.clips.len() as i32 - 1
    }
}

impl Canvas {
    /// Context2D can always be had.
    pub fn available(&self) -> bool {
        true
    }
}

/// measureText's answer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CanvasTextMetrics {
    pub width: f64,
}

rdil_core::optional!(Canvas);

/// What the tree keeps for its Canvases.
#[derive(Debug, Default)]
pub(crate) struct CanvasWorld {
    arena: rdil_core::used::Store<Canvas>,
    /// the Canvas whose onPaint is running
    painting: Option<ItemId>,
    /// the time of the first frame: what requestAnimationFrame counts from
    origin: Option<f64>,
    /// names handed to clips
    clip_names: u64,
}

impl CanvasWorld {
    pub(crate) fn frame_at(&mut self, time: f64) {
        // A clock that reads less than where it started has started over.
        if self.origin.is_none_or(|o| time < o) {
            self.origin = Some(time);
        }
    }
}

// ---------------------------------------------------------------------------
// The context
// ---------------------------------------------------------------------------

/// What getContext("2d") returns: the state's fields, read and written as the context's
/// own, and the calls.
#[derive(Clone, Debug, Default)]
pub struct CanvasContext {
    canvas: Option<ItemId>,
    state: CanvasState,
}

impl std::ops::Deref for CanvasContext {
    type Target = CanvasState;
    fn deref(&self) -> &CanvasState {
        &self.state
    }
}
impl std::ops::DerefMut for CanvasContext {
    fn deref_mut(&mut self) -> &mut CanvasState {
        &mut self.state
    }
}

impl CanvasContext {
    /// What every call starts with: the fields to the Canvas. None when the context belongs
    /// to none.
    fn push<'t>(&self, t: &'t mut Tree) -> Option<&'t mut Canvas> {
        let cv = t.canvas_mut(self.canvas?)?;
        cv.state.clone_from(&self.state);
        Some(cv)
    }

    fn pull(&mut self, t: &Tree) {
        if let Some(cv) = self.canvas.and_then(|id| t.canvas(id)) {
            self.state.clone_from(&cv.state);
        }
    }

    /// Changes the Canvas's state and reads it back.
    fn change(&mut self, t: &mut Tree, f: impl FnOnce(&mut Canvas)) {
        if let Some(cv) = self.push(t) {
            f(cv);
        }
        self.pull(t);
    }

    fn record(&self, t: &mut Tree, op: Op) {
        let Some(id) = self.canvas else { return };
        let Some(cv) = t.canvas_mut(id) else { return };
        cv.ops.push(op);
        t.canvas_changed(id);
    }

    // ---- the path ----

    pub fn begin_path(&self, t: &mut Tree) {
        if let Some(cv) = self.push(t) {
            cv.path.clear();
            cv.box_hint.steps = 0;
        }
    }

    pub fn close_path(&self, t: &mut Tree) {
        if let Some(cv) = self.push(t) {
            cv.path.close_subpath();
        }
    }

    pub fn move_to(&self, t: &mut Tree, x: f32, y: f32) {
        let p = self.xf.map(Vec2::new(x, y));
        if let Some(cv) = self.push(t) {
            cv.path.move_to(p);
        }
    }

    /// A lineTo with no current point is a moveTo.
    pub fn line_to(&self, t: &mut Tree, x: f32, y: f32) {
        let p = self.xf.map(Vec2::new(x, y));
        if let Some(cv) = self.push(t) {
            if cv.path.is_empty() {
                cv.path.move_to(p);
            } else {
                cv.path.line_to(p);
            }
        }
    }

    pub fn quadratic_curve_to(&self, t: &mut Tree, cx: f32, cy: f32, x: f32, y: f32) {
        let (c, p) = (self.xf.map(Vec2::new(cx, cy)), self.xf.map(Vec2::new(x, y)));
        if let Some(cv) = self.push(t) {
            if cv.path.is_empty() {
                cv.path.move_to(c);
            }
            cv.path.quad_to(c, p);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bezier_curve_to(&self, t: &mut Tree, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, p) = (self.xf.map(Vec2::new(x1, y1)), self.xf.map(Vec2::new(x2, y2)), self.xf.map(Vec2::new(x, y)));
        if let Some(cv) = self.push(t) {
            if cv.path.is_empty() {
                cv.path.move_to(a);
            }
            cv.path.cubic_to(a, b, p);
        }
    }

    /// As the HTML canvas sweeps: clockwise from a0 to a1, or the other way, a full turn at
    /// most.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&self, t: &mut Tree, x: f32, y: f32, r: f32, a0: f32, a1: f32, anticlockwise: bool) {
        let Some(cv) = self.push(t) else { return };
        if r < 0.0 {
            return;
        }
        let mut sweep = a1 - a0;
        if !anticlockwise {
            if sweep >= TAU {
                sweep = TAU;
            } else {
                sweep %= TAU;
                if sweep < 0.0 {
                    sweep += TAU;
                }
            }
        } else if sweep <= -TAU {
            sweep = -TAU;
        } else {
            sweep %= TAU;
            if sweep > 0.0 {
                sweep -= TAU;
            }
        }
        add_arc(&mut cv.path, &self.xf, x, y, r, r, a0, a0 + sweep);
    }

    pub fn arc_to(&self, t: &mut Tree, x1: f32, y1: f32, x2: f32, y2: f32, r: f32) {
        let Some(cv) = self.push(t) else { return };
        // The current point back in user space.
        let Some(inv) = invert2d(&self.xf).filter(|_| !cv.path.is_empty()) else {
            self.move_to(t, x1, y1);
            return;
        };
        let p0 = inv.map(cv.path.current_position());
        let (d0, d2) = (Vec2::new(p0.x - x1, p0.y - y1), Vec2::new(x2 - x1, y2 - y1));
        let (l0, l2) = ((d0.x * d0.x + d0.y * d0.y).sqrt(), (d2.x * d2.x + d2.y * d2.y).sqrt());
        let cross = d0.x * d2.y - d0.y * d2.x;
        if r <= 0.0 || l0 < 1e-6 || l2 < 1e-6 || cross.abs() < 1e-6 {
            self.line_to(t, x1, y1);
            return;
        }
        let cosv = (d0.x * d2.x + d0.y * d2.y) / (l0 * l2);
        let angle = cosv.clamp(-1.0, 1.0).acos();
        let along = r / (angle * 0.5).tan();
        let t0 = Vec2::new(x1 + d0.x / l0 * along, y1 + d0.y / l0 * along);
        let t2 = Vec2::new(x1 + d2.x / l2 * along, y1 + d2.y / l2 * along);
        // The centre: along the bisector, r / sin(angle / 2) from the corner.
        let bis = Vec2::new(d0.x / l0 + d2.x / l2, d0.y / l0 + d2.y / l2);
        let bl = (bis.x * bis.x + bis.y * bis.y).sqrt();
        let h = r / (angle * 0.5).sin();
        let c = Vec2::new(x1 + bis.x / bl * h, y1 + bis.y / bl * h);
        let a0 = (t0.y - c.y).atan2(t0.x - c.x);
        // The short way round.
        let mut sweep = (t2.y - c.y).atan2(t2.x - c.x) - a0;
        while sweep > PI {
            sweep -= TAU;
        }
        while sweep < -PI {
            sweep += TAU;
        }
        add_arc(&mut cv.path, &self.xf, c.x, c.y, r, r, a0, a0 + sweep);
    }

    pub fn rect(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32) {
        let Some(cv) = self.push(t) else { return };
        let first = cv.path.is_empty();
        cv.path.quad(corners(&self.xf, x, y, w, h));
        cv.box_hint = if first { box_hint(&self.xf, x, y, w, h, 0.0, cv.path.steps().len()) } else { BoxHint::default() };
    }

    #[allow(clippy::too_many_arguments)]
    pub fn rounded_rect(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32, xr: f32, yr: f32) {
        let Some(cv) = self.push(t) else { return };
        let xr = xr.max(0.0).min(w.abs() * 0.5);
        let yr = yr.max(0.0).min(h.abs() * 0.5);
        if xr <= 0.0 || yr <= 0.0 {
            self.rect(t, x, y, w, h);
            return;
        }
        let p = &mut cv.path;
        let m = &self.xf;
        let first = p.is_empty();
        // From the left side, where the top left corner begins, as
        // a rounded rectangle goes round.
        p.move_to(m.map(Vec2::new(x, y + yr)));
        add_arc(p, m, x + xr, y + yr, xr, yr, PI, PI * 1.5);
        add_arc(p, m, x + w - xr, y + yr, xr, yr, -PI * 0.5, 0.0);
        add_arc(p, m, x + w - xr, y + h - yr, xr, yr, 0.0, PI * 0.5);
        add_arc(p, m, x + xr, y + h - yr, xr, yr, PI * 0.5, PI);
        p.close_subpath();
        cv.box_hint = if first && xr == yr { box_hint(m, x, y, w, h, xr, cv.path.steps().len()) } else { BoxHint::default() };
    }

    /// The ellipse inside the rectangle, a contour of its own.
    pub fn ellipse(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32) {
        let Some(cv) = self.push(t) else { return };
        let (rx, ry) = (w * 0.5, h * 0.5);
        cv.path.move_to(self.xf.map(Vec2::new(x + w, y + ry)));
        add_arc(&mut cv.path, &self.xf, x + rx, y + ry, rx, ry, 0.0, TAU);
        cv.path.close_subpath();
    }

    /// The outlines of `s` into the path, the baseline at y.
    pub fn text(&self, t: &mut Tree, s: &str, x: f32, y: f32) {
        let Some(cv) = self.push(t) else { return };
        add_glyphs(&mut cv.path, &self.xf, &parse_font(&self.font), s, Vec2::new(x, y));
    }

    // ---- drawing ----

    pub fn fill(&self, t: &mut Tree) {
        self.fill_with(t, "");
    }

    pub fn fill_with(&self, t: &mut Tree, rule: &str) {
        let Some(cv) = self.push(t) else { return };
        if cv.path.is_empty() {
            return;
        }
        let mut op = Op::from(&self.state, OpKind::Fill);
        op.rule = self.rule(rule);
        op.style = self.fill_style.clone();
        op.path = cv.path.clone();
        let h = cv.box_hint;
        if h.steps > 0 && h.steps == cv.path.steps().len() {
            op.box_ = Some((h.a, h.b, h.r));
        }
        self.record(t, op);
    }

    pub fn stroke(&self, t: &mut Tree) {
        let Some(cv) = self.push(t) else { return };
        if cv.path.is_empty() {
            return;
        }
        let mut op = Op::from(&self.state, OpKind::Stroke);
        op.style = self.stroke_style.clone();
        op.path = cv.path.clone();
        self.record(t, op);
    }

    pub fn clip(&mut self, t: &mut Tree) {
        self.clip_with(t, "");
    }

    pub fn clip_with(&mut self, t: &mut Tree, rule: &str) {
        t.canvases.clip_names += 1;
        // (the top bit keeps these apart from the items' names)
        let name = LayerKey(1 << 63 | t.canvases.clip_names);
        let rule = self.rule(rule);
        self.change(t, |cv| cv.state.clip = cv.add_clip(rule, name));
    }

    pub fn is_point_in_path(&self, t: &mut Tree, x: f32, y: f32) -> bool {
        self.is_point_in_path_with(t, x, y, "")
    }

    /// The path was put through the transform as it was built, and the point is in the
    /// canvas's own coordinates: not transformed again.
    pub fn is_point_in_path_with(&self, t: &mut Tree, x: f32, y: f32, rule: &str) -> bool {
        let Some(cv) = self.push(t) else { return false };
        let mut p = Path::new();
        build_path(&cv.path, &Mat2D::default(), &mut p);
        !p.empty() && path_fill_contains(&p, Vec2::new(x, y), self.rule(rule))
    }

    pub fn fill_rect(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32) {
        if self.push(t).is_none() {
            return;
        }
        let mut op = Op::from(&self.state, OpKind::Fill);
        op.style = self.fill_style.clone();
        op.path.quad(corners(&self.xf, x, y, w, h));
        let hint = box_hint(&self.xf, x, y, w, h, 0.0, op.path.steps().len());
        if hint.steps > 0 {
            op.box_ = Some((hint.a, hint.b, 0.0));
        }
        self.record(t, op);
    }

    pub fn stroke_rect(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32) {
        if self.push(t).is_none() {
            return;
        }
        let mut op = Op::from(&self.state, OpKind::Stroke);
        op.style = self.stroke_style.clone();
        op.path.quad(corners(&self.xf, x, y, w, h));
        self.record(t, op);
    }

    pub fn clear_rect(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32) {
        let Some(cv) = self.push(t) else { return };
        // The whole Canvas, untransformed and unclipped: everything kept so far goes,
        // rather than a clear drawn over it.
        let identity = self.xf == Mat2D::default();
        let whole = identity && x <= 0.0 && y <= 0.0 && x + w >= cv.width_dp() && y + h >= cv.height_dp();
        if whole && cv.state.clip < 0 {
            cv.clear_all();
            if let Some(id) = self.canvas {
                t.canvas_changed(id);
            }
            return;
        }
        // Under a clip, what lay inside it goes, and the clear is kept for what was drawn
        // there under no clip or a wider one.
        if whole {
            cv.clear_within(cv.state.clip);
        }
        let mut op = Op::from(&self.state, OpKind::Clear);
        op.blend = BlendMode::DestinationOut; // drawn opaque: what it covers goes
        op.shadow = Color::rgba(0, 0, 0, 0);
        op.alpha = 1.0;
        op.path.quad(corners(&self.xf, x, y, w, h));
        self.record(t, op);
    }

    // ---- the state ----

    /// reset(): the state, the path, the clip, and what has been drawn.
    pub fn reset(&mut self, t: &mut Tree) {
        let Some(id) = self.canvas else { return };
        let Some(cv) = t.canvas_mut(id) else { return };
        cv.state = CanvasState::default();
        cv.stack.clear();
        cv.path.clear();
        cv.box_hint.steps = 0;
        cv.clear_all();
        t.canvas_changed(id);
        self.pull(t);
    }

    pub fn save(&self, t: &mut Tree) {
        if let Some(cv) = self.push(t) {
            cv.stack.push(cv.state.clone());
        }
    }

    pub fn restore(&mut self, t: &mut Tree) {
        self.change(t, |cv| {
            if let Some(s) = cv.stack.pop() {
                cv.state = s;
            }
        });
    }

    pub fn translate(&mut self, t: &mut Tree, x: f32, y: f32) {
        self.change(t, |cv| cv.state.xf = cv.state.xf * Mat2D::translate(x, y));
    }

    pub fn scale(&mut self, t: &mut Tree, x: f32, y: f32) {
        self.change(t, |cv| cv.state.xf = cv.state.xf * Mat2D::scaling(x, y));
    }

    pub fn rotate(&mut self, t: &mut Tree, radians: f32) {
        self.change(t, |cv| cv.state.xf = cv.state.xf * Mat2D::rotation(radians * DEG));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_transform(&mut self, t: &mut Tree, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        self.change(t, |cv| cv.state.xf = Mat2D { a, b, c, d, tx: e, ty: f });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transform(&mut self, t: &mut Tree, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        self.change(t, |cv| cv.state.xf = cv.state.xf * Mat2D { a, b, c, d, tx: e, ty: f });
    }

    pub fn reset_transform(&mut self, t: &mut Tree) {
        self.change(t, |cv| cv.state.xf = Mat2D::default());
    }

    // ---- dashes, gradients, patterns ----

    /// An odd count is the pattern twice, as the HTML canvas has it; a negative or
    /// non-finite length leaves it as it was.
    pub fn set_line_dash(&mut self, t: &mut Tree, d: &[f32]) {
        if self.push(t).is_none() || d.iter().any(|&v| !(0.0..=1e30).contains(&v)) {
            return;
        }
        let mut p = d.to_vec();
        if p.len() % 2 == 1 {
            p.extend_from_slice(d);
        }
        self.change(t, |cv| cv.state.dash = p);
    }

    pub fn get_line_dash(&self, t: &mut Tree) -> Vec<f64> {
        self.push(t);
        self.dash.iter().map(|&v| v as f64).collect()
    }

    fn gradient(kind: GradientKind, v: [f32; 6], angle: f32) -> CanvasGradient {
        let [x0, y0, r0, x1, y1, r1] = v;
        CanvasGradient(Some(Rc::new(RefCell::new(GradientData { kind, x0, y0, r0, x1, y1, r1, angle, stops: Vec::new() }))))
    }

    pub fn create_linear_gradient(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> CanvasGradient {
        Self::gradient(GradientKind::Linear, [x0, y0, 0.0, x1, y1, 0.0], 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_radial_gradient(&self, x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32) -> CanvasGradient {
        Self::gradient(GradientKind::Radial, [x0, y0, r0, x1, y1, r1], 0.0)
    }

    /// `angle` in radians.
    pub fn create_conical_gradient(&self, x: f32, y: f32, angle: f32) -> CanvasGradient {
        Self::gradient(GradientKind::Conical, [x, y, 0.0, 0.0, 0.0, 0.0], angle * DEG)
    }

    /// `repetition`: "repeat" (or ""), "repeat-x", "repeat-y" or "no-repeat".
    pub fn create_pattern(&self, t: &mut Tree, source: impl Into<ImageSource>, repetition: &str) -> CanvasPattern {
        use_pattern();
        let mut p = CanvasPattern {
            rep_x: matches!(repetition, "" | "repeat" | "repeat-x"),
            rep_y: matches!(repetition, "" | "repeat" | "repeat-y"),
            ..CanvasPattern::default()
        };
        match source.into() {
            ImageSource::Url(url) => {
                if let Some(id) = self.canvas {
                    t.canvas_picture(id, &url);
                }
                p.source = url;
            }
            ImageSource::Item(it) => p.image = t.image(it).map(|_| it),
        }
        p
    }

    // ---- pictures ----

    fn image_op(&self, t: &mut Tree, src: ImageSource, part: Option<[f32; 4]>, at: (f32, f32), size: Option<[f32; 2]>) {
        let Some(id) = self.canvas else { return };
        if self.push(t).is_none() {
            return;
        }
        if let ImageSource::Url(url) = &src {
            t.canvas_picture(id, url);
        }
        let mut op = Op::from(&self.state, OpKind::Image { src, part, size });
        (op.dx, op.dy) = at;
        self.record(t, op);
    }

    pub fn draw_image(&self, t: &mut Tree, src: impl Into<ImageSource>, dx: f32, dy: f32) {
        self.image_op(t, src.into(), None, (dx, dy), None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_image_sized(&self, t: &mut Tree, src: impl Into<ImageSource>, dx: f32, dy: f32, dw: f32, dh: f32) {
        self.image_op(t, src.into(), None, (dx, dy), Some([dw, dh]));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_image_part(&self, t: &mut Tree, src: impl Into<ImageSource>, sx: f32, sy: f32, sw: f32, sh: f32, dx: f32, dy: f32, dw: f32, dh: f32) {
        self.image_op(t, src.into(), Some([sx, sy, sw, sh]), (dx, dy), Some([dw, dh]));
    }

    /// drawImage(imageData, dx, dy)
    pub fn draw_image_data(&self, t: &mut Tree, d: &CanvasImageData, dx: f32, dy: f32) {
        if self.push(t).is_none() {
            return;
        }
        let Some(px) = Pixels::of(d) else { return };
        let mut op = Op::from(&self.state, OpKind::Pixels(px));
        (op.dx, op.dy) = (dx, dy);
        self.record(t, op);
    }

    // ---- text ----

    /// `max_width` <= 0: none.
    pub fn fill_text(&self, t: &mut Tree, s: &str, x: f32, y: f32, max_width: f32) {
        if self.push(t).is_none() || s.is_empty() {
            return;
        }
        let text = TextDraw { text: s.to_string(), font: parse_font(&self.font), align: self.text_align.clone(), baseline: self.text_baseline.clone(), max_width };
        let mut op = Op::from(&self.state, OpKind::Text(text));
        op.style = self.fill_style.clone();
        (op.dx, op.dy) = (x, y);
        self.record(t, op);
    }

    /// The outlines, stroked as a path is; the current path is left as it was.
    pub fn stroke_text(&self, t: &mut Tree, s: &str, x: f32, y: f32) {
        if self.push(t).is_none() || s.is_empty() {
            return;
        }
        let spec = parse_font(&self.font);
        let sel = select(&spec);
        let w = text_width(&spec, &sel, s, 1.0);
        let o = text_origin(&spec, &sel, &self.text_align, &self.text_baseline, x, y, w, 1.0);
        // text_origin() gives the top of the line; its baseline is an ascent down.
        let asc = if sel.face.is_some() { font::ascent(sel.face, spec.size) } else { spec.size * 0.8 };
        let mut op = Op::from(&self.state, OpKind::Stroke);
        op.style = self.stroke_style.clone();
        add_glyphs(&mut op.path, &self.xf, &spec, s, Vec2::new(o.x, o.y + asc));
        self.record(t, op);
    }

    /// measureText(s).width
    pub fn measure_text(&self, t: &mut Tree, s: &str) -> f32 {
        let k = self.push(t).map_or(0.0, |cv| cv.last_s);
        let spec = parse_font(&self.font);
        text_width(&spec, &select(&spec), s, if k > 0.0 { k } else { 1.0 })
    }

    // ---- pixels ----

    pub fn get_image_data(&self, t: &mut Tree, x: f32, y: f32, w: f32, h: f32) -> CanvasImageData {
        let Some(id) = self.canvas else { return CanvasImageData::default() };
        if self.push(t).is_none() {
            return CanvasImageData::default();
        }
        let size = image_data_size(w.ceil(), h.ceil()).filter(|_| x.abs() < 1e9 && y.abs() < 1e9);
        let Some((iw, ih)) = size else { return CanvasImageData::default() };
        t.canvas_pixels(id, x.floor() as i32, y.floor() as i32, iw, ih)
    }

    /// Untransformed, unclipped and unblended: the pixels replace what is there.
    pub fn put_image_data(&self, t: &mut Tree, d: &CanvasImageData, dx: f32, dy: f32) {
        if self.push(t).is_none() {
            return;
        }
        let Some(px) = Pixels::of(d) else { return };
        let mut op = Op::from(&CanvasState::default(), OpKind::Put(px));
        op.blend = BlendMode::Copy;
        (op.dx, op.dy) = (dx, dy);
        self.record(t, op);
    }

    pub fn create_image_data(&self, w: f32, h: f32) -> CanvasImageData {
        let Some((width, height)) = image_data_size(w.abs(), h.abs()) else { return CanvasImageData::default() };
        CanvasImageData { width, height, data: vec![0; width as usize * height as usize * 4] }
    }

    pub fn create_image_data_like(&self, like: &CanvasImageData) -> CanvasImageData {
        self.create_image_data(like.width as f32, like.height as f32)
    }
}

fn invert2d(m: &Mat2D) -> Option<Mat2D> {
    let d = m.a * m.d - m.b * m.c;
    if d.abs() < 1e-12 {
        return None;
    }
    let k = 1.0 / d;
    Some(Mat2D { a: m.d * k, b: -m.b * k, c: -m.c * k, d: m.a * k, tx: (m.c * m.ty - m.d * m.tx) * k, ty: (m.b * m.tx - m.a * m.ty) * k })
}

/// How much a transform scales lengths, on average.
fn xf_scale(m: &Mat2D) -> f32 {
    (m.a * m.d - m.b * m.c).abs().sqrt()
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

fn select(spec: &FontSpec) -> Selected {
    font::select(font::text_family(&spec.family, true).as_deref(), spec.weight, spec.italic)
}

fn style_of(spec: &FontSpec, sel: &Selected, k: f32) -> Style {
    Style { face: sel.face, px: spec.size * k, fake_bold: sel.fake_bold, fake_italic: sel.fake_italic, ..Style::default() }
}

fn lay_out_line(st: &Style, s: &str) -> Layout {
    let mut lay = Layout::default();
    font::lay_out(&mut lay, st, s.as_bytes(), &[Span { from: 0, to: s.len(), ..Span::default() }], 0.0, Wrap::None, 0, Elide::None);
    lay
}

fn text_width(spec: &FontSpec, sel: &Selected, s: &str, k: f32) -> f32 {
    if s.is_empty() || sel.face.is_none() {
        return 0.0;
    }
    lay_out_line(&style_of(spec, sel, k), s).w / k
}

/// Where the text's box starts, left and top, for textAlign and textBaseline.
#[allow(clippy::too_many_arguments)]
fn text_origin(spec: &FontSpec, sel: &Selected, align: &str, baseline: &str, x: f32, y: f32, w: f32, k: f32) -> Vec2 {
    let asc = if sel.face.is_some() { font::ascent(sel.face, spec.size * k) / k } else { spec.size * 0.8 };
    let desc = if sel.face.is_some() { -font::descent(sel.face, spec.size * k) / k } else { spec.size * 0.2 };
    let ox = match align {
        "end" | "right" => x - w,
        "center" => x - w * 0.5,
        _ => x,
    };
    let top = match baseline {
        "top" | "hanging" => y,
        "middle" => y - (asc + desc) * 0.5,
        "bottom" | "ideographic" => y - (asc + desc),
        _ => y - asc, // alphabetic
    };
    Vec2::new(ox, top)
}

/// The outlines of `s`, its baseline starting at `at`, through `m` into `path`.
fn add_glyphs(path: &mut PainterPath, m: &Mat2D, spec: &FontSpec, s: &str, at: Vec2) {
    let mut glyphs = Path::new();
    glyphs.set_tolerance(0.05);
    add_text_outline(&mut glyphs, &spec.family, spec.size, spec.weight, spec.italic, s.as_bytes(), at, true);
    for i in 0..glyphs.contour_count() {
        for (k, &p) in glyphs.contour(i).iter().enumerate() {
            let q = m.map(p);
            if k == 0 {
                path.move_to(q);
            } else {
                path.line_to(q);
            }
        }
        path.close_subpath();
    }
}

// ---------------------------------------------------------------------------
// Drawing the list
// ---------------------------------------------------------------------------

/// What drawing the list needs beside the tree.
struct Pass {
    id: ItemId,
    /// canvas dp -> where it is drawn
    px: Mat2D,
    origin: Vec2,
    s: f32,
    /// the box the layers open: whole pixels of the bitmap's own layer
    box_: ClipRect,
    /// drawn for the screen, so recordings may be used
    frame: bool,
    stencil: bool,
}

/// What fills or strokes a shape: the style's colour, or white under a gradient or a pattern
/// that colours it afterwards.
enum Styled {
    Colour,
    Gradient { stops: Vec<GradientStop>, spec: GradientSpec<'static>, mark: DrawIdx },
    Pattern { size: (f32, f32), mark: DrawIdx },
}

/// `m` is user space -> where it is drawn.
fn style_begin(t: &mut Tree, pass: &Pass, dl: &mut DrawList, style: &CanvasStyle, m: &Mat2D) -> (Styled, u32) {
    match style.kind {
        StyleKind::Color => (Styled::Colour, style.color.u32()),
        StyleKind::Gradient => {
            let Some(d) = &style.gradient.0 else { return (Styled::Colour, 0) };
            let d = d.borrow();
            let Some(first) = d.stops.first().map(|s| s.col) else { return (Styled::Colour, 0) };
            let k = xf_scale(m);
            let mut spec = GradientSpec { kind: d.kind, ..GradientSpec::default() };
            match d.kind {
                GradientKind::Linear => {
                    spec.p0 = m.map(Vec2::new(d.x0, d.y0));
                    spec.p1 = m.map(Vec2::new(d.x1, d.y1));
                }
                GradientKind::Radial => {
                    spec.center = m.map(Vec2::new(d.x1, d.y1));
                    spec.radius = d.r1 * k;
                    spec.focal = m.map(Vec2::new(d.x0, d.y0));
                    spec.focal_radius = d.r0 * k;
                }
                // A conical gradient's angle is counter-clockwise on screen; a turn of the
                // canvas, clockwise on screen, takes it back by as much.
                GradientKind::Conical => {
                    spec.center = m.map(Vec2::new(d.x0, d.y0));
                    spec.angle_deg = d.angle - m.b.atan2(m.a) * DEG;
                }
            }
            let stops = d.stops.clone();
            match begin_gradient(dl, &GradientSpec { stops: &stops, ..spec }) {
                Some(mark) => (Styled::Gradient { stops, spec, mark }, 0xFFFF_FFFF),
                None => (Styled::Colour, first),
            }
        }
        StyleKind::Pattern => {
            let p = &style.pattern;
            let src = match p.image {
                Some(it) => ImageSource::Item(it),
                None => ImageSource::Url(p.source.clone()),
            };
            let Some((tex, w, h)) = picture_texture(t, pass.id, &src) else { return (Styled::Colour, 0) };
            let mut vp = VariantParams::default();
            vp.p[0] = f32::from(u8::from(p.rep_x));
            vp.p[1] = f32::from(u8::from(p.rep_y));
            dl.push_texture(tex);
            dl.set_variant(Variant::Pattern, Some(&vp));
            (Styled::Pattern { size: (w, h), mark: dl.vtx_index() }, 0xFFFF_FFFF)
        }
    }
}

fn style_end(dl: &mut DrawList, s: Styled, m: &Mat2D) {
    match s {
        Styled::Colour => {}
        Styled::Gradient { stops, spec, mark } => end_gradient(dl, &GradientSpec { stops: &stops, ..spec }, mark),
        Styled::Pattern { size, mark } => {
            // Pattern space: user space over the picture's size.
            if let Some(inv) = invert2d(m) {
                dl.remap_uv(mark, &(Mat2D::scaling(1.0 / size.0, 1.0 / size.1) * inv));
            }
            dl.set_variant(Variant::None, None);
            dl.pop_texture();
        }
    }
}

/// The texture and pixel size of a picture an op names; None when it is not ready. An
/// element destroyed since draws nothing.
fn picture_texture(t: &mut Tree, canvas: ItemId, src: &ImageSource) -> Option<(TextureId, f32, f32)> {
    let image = match src {
        ImageSource::Item(it) => *it,
        ImageSource::Url(url) => t.canvas_picture(canvas, url)?,
    };
    t.image(image)?;
    let size = t.image_natural_size(image); // asks for it, if nothing has yet
    if t.image_status(image) != ImageStatus::Ready {
        return None;
    }
    let tex = t.image_ready_texture(image);
    (tex != 0 && size.w > 0.0 && size.h > 0.0).then_some((tex, size.w, size.h))
}

fn fill_shape(dl: &mut DrawList, p: &Path, col: u32, rule: FillRule) {
    let mut split = Path::new();
    if split_crossings(p, rule, &mut split) {
        fill_path(dl, &split, col, FillRule::OddEven);
    } else {
        fill_path(dl, p, col, rule);
    }
}

/// One op's triangles.
fn geometry(t: &mut Tree, pass: &Pass, dl: &mut DrawList, op: &Op) {
    let m = pass.px * op.xf; // user space -> where it is drawn
    match &op.kind {
        OpKind::Clear => {
            let mut p = Path::new();
            build_path(&op.path, &pass.px, &mut p);
            fill_shape(dl, &p, 0xFFFF_FFFF, FillRule::Winding);
        }
        OpKind::Fill => {
            let mut p = Path::new();
            build_path(&op.path, &pass.px, &mut p);
            // A path of many points, in a colour, under renderTarget:
            // Canvas.FramebufferObject: the GPU fills it as it is.
            let points: usize = (0..p.contour_count()).map(|i| p.contour_size(i)).sum();
            if pass.stencil && op.style.kind == StyleKind::Color && points > STENCIL_POINTS {
                if op.style.color.opaque() {
                    fill_path_stencil(dl, &p, op.style.color.u32(), op.rule);
                }
                return;
            }
            let (styled, col) = style_begin(t, pass, dl, &op.style, &m);
            if col >> 24 != 0 {
                fill_shape(dl, &p, col, op.rule);
            }
            style_end(dl, styled, &m);
        }
        OpKind::Stroke => stroke_geometry(t, pass, dl, op, &m),
        OpKind::Text(text) => {
            let sel = select(&text.font);
            let k = xf_scale(&op.xf) * pass.s;
            if sel.face.is_none() || !(k > 0.0) {
                return;
            }
            let st = style_of(&text.font, &sel, k);
            let lay = lay_out_line(&st, &text.text);
            let w = lay.w / k;
            let sx = if text.max_width > 0.0 && w > text.max_width { text.max_width / w } else { 1.0 };
            let o = text_origin(&text.font, &sel, &text.align, &text.baseline, op.dx, op.dy, w * sx, k);
            // Glyph pixels back into user space, then where they are drawn.
            dl.push_transform(&(m * Mat2D::translate(o.x, o.y) * Mat2D::scaling(sx / k, 1.0 / k)));
            let col = if op.style.kind == StyleKind::Gradient { op.style.first_stop() } else { op.style.color.u32() };
            let one = [Span { from: 0, to: text.text.len(), ..Span::default() }];
            font::draw(dl, &st, &lay, text.text.as_bytes(), &one, Vec2::default(), col, 0, 0.0);
            dl.pop_transform();
        }
        OpKind::Image { src, part, size } => {
            let Some((tex, iw, ih)) = picture_texture(t, pass.id, src) else { return };
            image_geometry(dl, op, &m, tex, (iw, ih), *part, *size);
        }
        OpKind::Pixels(px) => {
            let tex = px.texture();
            if tex != 0 {
                image_geometry(dl, op, &m, tex, (px.w as f32, px.h as f32), None, None);
            }
        }
        OpKind::Put(px) => {
            let tex = px.texture();
            if tex == 0 {
                return;
            }
            let a = pass.px.map(Vec2::new(op.dx, op.dy));
            let b = pass.px.map(Vec2::new(op.dx + px.w as f32, op.dy + px.h as f32));
            dl.add_image(tex, a, b, Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), 0xFFFF_FFFF);
        }
    }
}

fn image_geometry(dl: &mut DrawList, op: &Op, m: &Mat2D, tex: TextureId, (iw, ih): (f32, f32), part: Option<[f32; 4]>, size: Option<[f32; 2]>) {
    let src = part.unwrap_or_default();
    let sx = if part.is_some() && src[2] >= 0.0 { src[0] } else { 0.0 };
    let sy = if part.is_some() && src[3] >= 0.0 { src[1] } else { 0.0 };
    let sw = if part.is_some() && src[2] >= 0.0 { src[2] } else { iw };
    let sh = if part.is_some() && src[3] >= 0.0 { src[3] } else { ih };
    let dw = size.map(|v| v[0]).filter(|&v| v >= 0.0).unwrap_or(sw);
    let dh = size.map(|v| v[1]).filter(|&v| v >= 0.0).unwrap_or(sh);
    let p = corners(m, op.dx, op.dy, dw, dh);
    let uv = [Vec2::new(sx / iw, sy / ih), Vec2::new((sx + sw) / iw, sy / ih), Vec2::new((sx + sw) / iw, (sy + sh) / ih), Vec2::new(sx / iw, (sy + sh) / ih)];
    // The source rectangle is copied out and scaled unfiltered: a part of the picture,
    // or a picture drawn at another size, reads nothing past the rectangle.
    let cut = sx != 0.0 || sy != 0.0 || sw != iw || sh != ih;
    let fast = cut || dw != sw || dh != sh;
    let was = dl.sampler();
    if fast {
        dl.set_sampler(Sampler::Nearest);
    }
    dl.add_image_quad(tex, &p, &uv, 0xFFFF_FFFF);
    if fast {
        dl.set_sampler(was);
    }
}

fn stroke_geometry(t: &mut Tree, pass: &Pass, dl: &mut DrawList, op: &Op, m: &Mat2D) {
    if !(op.width > 0.0) {
        return;
    }
    // A stretch or a skew makes the line wider one way than the other, as a pen's
    // is: the path goes back to user space and is stroked there, under the transform. A
    // turn and one scale are stroked where they are drawn, the width scaled.
    let x = &op.xf;
    let (n0, n1) = (x.a * x.a + x.b * x.b, x.c * x.c + x.d * x.d);
    let e = 1e-3 * (n0 + n1);
    let user = if (x.a * x.c + x.b * x.d).abs() > e || (n0 - n1).abs() > e { invert2d(x) } else { None };
    let k = if user.is_some() { 1.0 } else { xf_scale(&op.xf) * pass.s };
    let mut p = Path::new();
    match &user {
        Some(inv) => {
            // Flattened finely enough for the most it is stretched.
            p.set_tolerance(p.tolerance() / (n0.max(n1).sqrt() * pass.s));
            build_path(&op.path, inv, &mut p);
        }
        None => build_path(&op.path, &pass.px, &mut p),
    }
    if !op.dash.is_empty() {
        // The pattern goes to the pen, which measures it and the offset in line widths.
        let unit = k * op.width;
        let pat: Vec<f32> = op.dash.iter().map(|v| v * unit).collect();
        if pat.iter().sum::<f32>() > 0.0 {
            let mut dashed = Path::new();
            dash_path(&p, &pat, op.dash_offset * unit, &mut dashed);
            p = dashed;
        }
    }
    let ss = StrokeStyle {
        width: op.width * k,
        cap: op.cap,
        join: op.join,
        // A written "miter" is SVG's: its ratio, bevelled past it. Unwritten, the limit
        // is a pen's, and an over-long miter is cut off.
        miter_limit: if op.svg_miter { op.miter } else { miter_from_pen(op.miter) },
        miter_clip: !op.svg_miter,
    };
    let (styled, col) = style_begin(t, pass, dl, &op.style, m);
    if col >> 24 != 0 {
        if user.is_some() {
            dl.push_transform(m);
        }
        stroke_path(dl, &p, col, &ss);
        if user.is_some() {
            dl.pop_transform();
        }
    }
    style_end(dl, styled, m);
}

/// An op, from its recording when it has one that still holds.
fn draw_cached(t: &mut Tree, pass: &Pass, dl: &mut DrawList, op: &mut Op) {
    let can = pass.frame && !op.cache.uncacheable && op.style.kind == StyleKind::Color && matches!(op.kind, OpKind::Fill | OpKind::Stroke | OpKind::Clear | OpKind::Text(_));
    if !can {
        geometry(t, pass, dl, op);
        return;
    }
    let key = (pass.s, font::generation(), font::atlas_epoch(), gpu::generation());
    if op.cache.key == Some(key) {
        dl.replay(&op.cache.mesh, pass.origin);
        return;
    }
    let mark = dl.record_begin();
    geometry(t, pass, dl, op);
    if dl.record_end(&mark, pass.origin, &mut op.cache.mesh) {
        op.cache.key = Some(key);
        dl.replay(&op.cache.mesh, pass.origin);
    } else {
        op.cache.uncacheable = true;
        geometry(t, pass, dl, op);
    }
}

/// A stroke is one shape, painted once. One that may lie on itself and is see-through (or
/// composited) is drawn opaque into a layer the size of its own box: where that is now.
fn painted_once(pass: &Pass, op: &mut Op) -> Option<ClipRect> {
    if !matches!(op.kind, OpKind::Stroke) || !(op.width > 0.0) {
        return None;
    }
    let a = if op.style.kind == StyleKind::Color { op.style.color.u32() >> 24 } else { 255 };
    if a == 0 || !(op.alpha > 0.0) || (a == 255 && !(op.alpha < 1.0) && op.blend == BlendMode::Normal) {
        return None;
    }
    if op.cache.once_s != Some(pass.s) {
        op.cache.once_s = Some(pass.s);
        op.cache.once = None;
        let mut p = Path::new();
        build_path(&op.path, &pass.px, &mut p);
        let x = &op.xf;
        let w = op.width * pass.s * (x.a * x.a + x.b * x.b).max(x.c * x.c + x.d * x.d).sqrt();
        if stroke_overlaps(&p, w) {
            let (lo, hi) = p.bounds();
            // What a join or a cap reaches past the line.
            let reach = w * 0.5 * if op.join == Join::Miter { op.miter.max(1.5) } else { 1.5 } + 2.0;
            op.cache.once = Some(ClipRect::new(lo.x - reach - pass.origin.x, lo.y - reach - pass.origin.y, hi.x + reach - pass.origin.x, hi.y + reach - pass.origin.y));
        }
    }
    let once = op.cache.once?;
    // On whole pixels and no more of it than the canvas shows.
    let b = &pass.box_;
    let o = pass.origin;
    let at = ClipRect::new(b.x0.max((o.x + once.x0).floor()), b.y0.max((o.y + once.y0).floor()), b.x1.min((o.x + once.x1).ceil()), b.y1.min((o.y + once.y1).ceil()));
    (!at.empty()).then_some(at)
}

/// An op with what it is drawn under: its alpha, its composite mode, its shadow.
fn draw_op(t: &mut Tree, pass: &Pass, dl: &mut DrawList, op: &mut Op) {
    let s = pass.s;
    let shadow = op.shadow.opaque() && (op.shadow_blur > 0.0 || op.shadow_x != 0.0 || op.shadow_y != 0.0) && !matches!(op.kind, OpKind::Clear | OpKind::Put(_));
    let shader_blend = blend_needs_shader(op.blend);
    // A rectangle's shadow, in a colour, over what is there: worked out per pixel.
    let box_shadow = match op.box_ {
        Some(b) if shadow && matches!(op.kind, OpKind::Fill) && op.style.kind == StyleKind::Color && op.blend == BlendMode::Normal => Some(b),
        _ => None,
    };
    if let Some((a, b, r)) = box_shadow {
        let k = (op.style.color.u32() >> 24) as f32 / 255.0 * op.alpha;
        let alpha = ((op.shadow.u32() >> 24) as f32 * k + 0.5) as u32;
        draw_gaussian_shadow(
            dl,
            pass.px.map(a),
            pass.px.map(b),
            Corners::all(r * s),
            op.shadow_blur * s,
            Vec2::new(op.shadow_x * s, op.shadow_y * s),
            (op.shadow.u32() & 0x00FF_FFFF) | (alpha << 24),
            false,
        );
    }
    let once = painted_once(pass, op);
    let bx = pass.box_;
    let mut layer = None;
    if (shadow && box_shadow.is_none()) || shader_blend {
        let pad = if shadow { (op.shadow_blur * BLUR_REACH + op.shadow_x.abs().max(op.shadow_y.abs())) * s } else { 0.0 };
        let around = ClipRect::new((bx.x0 - pad).floor(), (bx.y0 - pad).floor(), (bx.x1 + pad).ceil(), (bx.y1 + pad).ceil());
        layer = Some(dl.begin_layer(around, 0, 0, false, false, LayerKey::NONE));
    } else if op.blend != BlendMode::Normal && once.is_none() {
        dl.push_blend(op.blend);
    }
    if let Some(at) = once {
        let kept = op.style.color;
        let mut a = op.alpha;
        if op.style.kind == StyleKind::Color {
            a *= (kept.u32() >> 24) as f32 / 255.0;
            op.style.color = Color::new(kept.u32() | 0xFF00_0000);
        }
        let one = dl.begin_layer(at, 0, 0, false, false, LayerKey::NONE);
        draw_cached(t, pass, dl, op);
        op.style.color = kept;
        // Its mode, when no layer around it carries that already.
        let back = LayerBack { blend: if layer.is_some() { BlendMode::Normal } else { op.blend }, ..LayerBack::default() };
        dl.end_layer(one, &EffectParams::default(), a, None, Some(&back));
    } else {
        if op.alpha < 1.0 {
            dl.push_opacity(op.alpha);
        }
        draw_cached(t, pass, dl, op);
        if op.alpha < 1.0 {
            dl.pop_opacity();
        }
    }
    if let Some(layer) = layer {
        let mut fx = EffectParams::default();
        if shadow {
            fx.kind = EffectKind::Shadow;
            fx.radius = op.shadow_blur * s;
            fx.offset_x = op.shadow_x * s;
            fx.offset_y = op.shadow_y * s;
            fx.color = op.shadow.u32();
        }
        let back = LayerBack { blend: if shader_blend { op.blend } else { BlendMode::Normal }, ..LayerBack::default() };
        dl.end_layer(layer, &fx, 1.0, None, Some(&back));
    } else if op.blend != BlendMode::Normal && once.is_none() {
        dl.pop_blend();
    }
}

/// A layer drawn back through a clip's mask, with `blend`.
fn through_mask(dl: &mut DrawList, layer: i32, mask: LayerKey, box_: ClipRect, blend: BlendMode) {
    let mut back = LayerBack { variant: Variant::OpacityMask, tex1: mask, map_frame: true, clip: box_, blend, ..LayerBack::default() };
    back.vp.p[5] = 1.0;
    dl.end_layer(layer, &EffectParams::default(), 1.0, None, Some(&back));
}

/// The mask a clip is read through, drawn once, its parent's first.
fn draw_mask(pass: &Pass, dl: &mut DrawList, clips: &[Clip], made: &mut [bool], k: i32) {
    if k < 0 || k as usize >= clips.len() || made[k as usize] {
        return;
    }
    made[k as usize] = true;
    let cl = &clips[k as usize];
    draw_mask(pass, dl, clips, made, cl.parent);
    let m = dl.begin_layer(pass.box_, 0, 0, false, true, LayerKey::NONE);
    let mut p = Path::new();
    build_path(&cl.path, &pass.px, &mut p);
    if cl.parent >= 0 {
        let inner = dl.begin_layer(pass.box_, 0, 0, false, false, LayerKey::NONE);
        fill_shape(dl, &p, 0xFFFF_FFFF, cl.rule);
        through_mask(dl, inner, clips[cl.parent as usize].name, pass.box_, BlendMode::Normal);
    } else {
        fill_shape(dl, &p, 0xFFFF_FFFF, cl.rule);
    }
    dl.tag_pass(cl.name, m);
    let hide = LayerBack { hide: true, ..LayerBack::default() };
    dl.end_layer(m, &EffectParams::default(), 1.0, None, Some(&hide));
}

/// Only for a mode that leaves the canvas as it was where nothing is drawn, which is what a
/// mask's outside is.
fn keeps_where_empty(m: BlendMode) -> bool {
    use BlendMode as B;
    matches!(m, B::Add | B::Multiply | B::Screen | B::Lighten | B::SourceAtop | B::DestinationOver | B::DestinationOut | B::Xor | B::Destination)
}

/// Runs of ops under one clip, each run in a layer drawn back through its mask. An op whose
/// composite mode reads what is already there is drawn alone and composited onto the canvas
/// through the mask instead.
fn draw_list(t: &mut Tree, pass: &Pass, dl: &mut DrawList, ops: &mut [Op], clips: &[Clip]) {
    let mut made = vec![false; clips.len()];
    let mut i = 0;
    while i < ops.len() {
        let clip = ops[i].clip;
        let mut j = i;
        while j < ops.len() && ops[j].clip == clip {
            j += 1;
        }
        let name = (clip >= 0).then(|| clips.get(clip as usize).map(|c| c.name)).flatten();
        if name.is_some() {
            draw_mask(pass, dl, clips, &mut made, clip);
        }
        let mut group = None;
        for op in &mut ops[i..j] {
            if let Some(name) = name
                && keeps_where_empty(op.blend)
            {
                if let Some(g) = group.take() {
                    through_mask(dl, g, name, pass.box_, BlendMode::Normal);
                }
                let mode = op.blend;
                op.blend = BlendMode::Normal;
                let one = dl.begin_layer(pass.box_, 0, 0, false, false, LayerKey::NONE);
                draw_op(t, pass, dl, op);
                op.blend = mode;
                through_mask(dl, one, name, pass.box_, mode);
                continue;
            }
            if name.is_some() && group.is_none() {
                group = Some(dl.begin_layer(pass.box_, 0, 0, false, false, LayerKey::NONE));
            }
            draw_op(t, pass, dl, op);
        }
        if let (Some(g), Some(name)) = (group, name) {
            through_mask(dl, g, name, pass.box_, BlendMode::Normal);
        }
        i = j;
    }
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Canvas in the tree
// ---------------------------------------------------------------------------

impl Tree {
    /// A Canvas, in no container yet.
    pub fn new_canvas(&mut self) -> ItemId {
        let payload = CanvasId(self.canvases.arena.insert(Canvas::default()));
        self.create(Kind::Canvas(Container::default(), payload))
    }

    fn canvas_id(&self, id: ItemId) -> Option<CanvasId> {
        match self.get(id)?.kind {
            Kind::Canvas(_, c) => Some(c),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn canvas(&self, id: ItemId) -> Option<&Canvas> {
        if <Canvas as rdil_core::used::Optional>::used().on() { self.canvas_made(id) } else { None }
    }

    fn canvas_made(&self, id: ItemId) -> Option<&Canvas> {
        self.canvases.arena.get(self.canvas_id(id)?.0)
    }

    /// To set its handlers and `framebuffer_object`.
    #[inline(always)]
    pub fn canvas_mut(&mut self, id: ItemId) -> Option<&mut Canvas> {
        if <Canvas as rdil_core::used::Optional>::used().on() { self.canvas_mut_made(id) } else { None }
    }

    fn canvas_mut_made(&mut self, id: ItemId) -> Option<&mut Canvas> {
        let c = self.canvas_id(id)?;
        self.canvases.arena.get_mut(c.0)
    }

    /// The Canvas, for generated code.
    pub fn cnv(&mut self, id: ItemId) -> &mut Canvas {
        self.canvas_mut(id).expect("a Canvas")
    }

    /// The context as a method: canvas.getContext("2d").
    pub fn canvas_context(&mut self, id: ItemId) -> CanvasContext {
        let canvas = self.canvas(id).map(|_| id);
        let mut ctx = CanvasContext { canvas, state: CanvasState::default() };
        ctx.pull(self);
        ctx
    }

    /// getContext("2d") inside onPaint: the Canvas painting.
    pub fn painting_context(&mut self) -> CanvasContext {
        match self.canvases.painting {
            Some(id) => self.canvas_context(id),
            None => CanvasContext::default(),
        }
    }

    /// What was drawn changed: shown at the next frame, unless onPaint is drawing it now.
    fn canvas_changed(&mut self, id: ItemId) {
        // (no mark, as in DIL: a Canvas draws into a layer, which no recording carries, and a
        // mark from onPaint put off its holders' caches by a frame)
        if self.canvases.painting != Some(id) {
            self.want_next_frame();
        }
    }

    /// requestPaint(): onPaint again at the next frame.
    pub fn request_paint(&mut self, id: ItemId) {
        if let Some(cv) = self.canvas_mut(id) {
            cv.dirty = true;
            self.want_next_frame();
        }
    }

    /// The Image the Canvas keeps for a URL, loading it the first time.
    fn canvas_picture(&mut self, id: ItemId, url: &str) -> Option<ItemId> {
        if url.is_empty() {
            return None;
        }
        if let Some(p) = self.canvas(id)?.pictures.iter().find(|p| p.url == url) {
            return Some(p.image);
        }
        let image = self.create_image(Image::default());
        self.set_image_source(image, url);
        self.canvas_mut(id)?.pictures.push(Picture { url: url.to_string(), image, announced: false });
        self.want_next_frame();
        Some(image)
    }

    pub fn canvas_load_image(&mut self, id: ItemId, url: &str) {
        self.canvas_picture(id, url);
    }

    pub fn canvas_unload_image(&mut self, id: ItemId, url: &str) {
        let Some(cv) = self.canvas_mut(id) else { return };
        let Some(i) = cv.pictures.iter().position(|p| p.url == url) else { return };
        let p = cv.pictures.remove(i);
        self.destroy(p.image);
    }

    fn canvas_image_status(&mut self, id: ItemId, url: &str) -> ImageStatus {
        let image = self.canvas(id).and_then(|cv| cv.pictures.iter().find(|p| p.url == url)).map(|p| p.image);
        image.map_or(ImageStatus::Null, |i| self.image_status(i))
    }

    pub fn canvas_is_image_loaded(&mut self, id: ItemId, url: &str) -> bool {
        self.canvas_image_status(id, url) == ImageStatus::Ready
    }
    pub fn canvas_is_image_loading(&mut self, id: ItemId, url: &str) -> bool {
        self.canvas_image_status(id, url) == ImageStatus::Loading
    }
    pub fn canvas_is_image_error(&mut self, id: ItemId, url: &str) -> bool {
        self.canvas_image_status(id, url) == ImageStatus::Error
    }

    /// `f` is fired at the next frame with `Args::Frame(ms)`; the id cancels it.
    pub fn request_animation_frame(&mut self, id: ItemId, f: Fire) -> i32 {
        let Some(cv) = self.canvas_mut(id) else { return 0 };
        let n = cv.next_frame_id;
        cv.next_frame_id += 1;
        cv.frames.push((n, f));
        self.want_next_frame();
        n
    }

    pub fn cancel_animation_frame(&mut self, id: ItemId, request: i32) {
        if let Some(cv) = self.canvas_mut(id) {
            cv.frames.retain(|f| f.0 != request);
        }
    }

    /// The list drawn again, one pixel a dp, into a texture of its own and read back (slow,
    /// and synchronous, as Context2D's own is).
    fn canvas_pixels(&mut self, id: ItemId, x: i32, y: i32, w: i32, h: i32) -> CanvasImageData {
        if w <= 0 || h <= 0 {
            return CanvasImageData::default();
        }
        let mut d = CanvasImageData { width: w, height: h, data: vec![0; w as usize * h as usize * 4] };
        let mut dl = DrawList::new();
        dl.begin(ClipRect::new(0.0, 0.0, w as f32, h as f32));
        self.canvas_draw_ops(id, &mut dl, Vec2::new(-(x as f32), -(y as f32)), 1.0, false);
        let mut rgba = Vec::new();
        if !gpu::render_to_rgba(&dl, w, h, &mut rgba) || rgba.len() < d.data.len() {
            eprintln!("dil: Canvas pixels could not be read back now (inside a Vulkan or Metal frame?)");
            return d;
        }
        for (o, &v) in d.data.iter_mut().zip(&rgba) {
            *o = i32::from(v);
        }
        d
    }

    fn canvas_rgba(&mut self, id: ItemId) -> (Vec<u8>, i32, i32) {
        let Some(cv) = self.canvas(id) else { return (Vec::new(), 0, 0) };
        let (w, h) = (cv.width_dp().ceil() as i32, cv.height_dp().ceil() as i32);
        let d = self.canvas_pixels(id, 0, 0, w, h);
        (d.data.iter().map(|&v| v as u8).collect(), d.width, d.height)
    }

    /// toDataURL(): PNG, whatever is asked.
    pub fn canvas_to_data_url(&mut self, id: ItemId) -> String {
        let (rgba, w, h) = self.canvas_rgba(id);
        format!("data:image/png;base64,{}", base64(&rgba_png(&rgba, w, h)))
    }

    pub fn canvas_save(&mut self, id: ItemId, path: &str) -> bool {
        let (rgba, w, h) = self.canvas_rgba(id);
        w > 0 && rdil_image::encode::write_image_file(path, &rgba, w, h, 90)
    }

    fn canvas_draw_ops(&mut self, id: ItemId, dl: &mut DrawList, origin: Vec2, s: f32, frame: bool) {
        let Some(cv) = self.canvas_mut(id) else { return };
        let pass = Pass {
            id,
            px: Mat2D::translate(origin.x, origin.y) * Mat2D::scaling(s, s),
            origin,
            s,
            box_: ClipRect::new(origin.x.floor(), origin.y.floor(), (origin.x + cv.width_dp() * s).ceil(), (origin.y + cv.height_dp() * s).ceil()),
            frame,
            stencil: cv.framebuffer_object,
        };
        // taken out while it is drawn: drawing asks the tree for pictures
        let mut ops = std::mem::take(&mut cv.ops);
        let clips = std::mem::take(&mut cv.clips);
        draw_list(self, &pass, dl, &mut ops, &clips);
        if let Some(cv) = self.canvas_mut(id) {
            cv.ops = ops;
            cv.clips = clips;
        }
    }

    #[inline(always)]
    pub(crate) fn canvas_paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        if <Canvas as rdil_core::used::Optional>::used().on() {
            Tree::canvas_paint_made(cx, id, c, dl, d)
        }
    }

    fn canvas_paint_made(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let frame = cx.tree.frame(id);
        if frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        // onPaint, when it is due: here, as DIL's Canvas::paint has it (D36)
        run_paint(cx, id, c, &mut *d);
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        // What it holds with a negative z, under what it draws (paint order).
        let below = cx.tree.any_below(id);
        if below {
            Tree::paint_kids(cx, id, c, dl, ZPass::Below, &mut *d);
        }
        // On whole pixels, and no more of it than the display shows.
        let b = cx.tree.fit_paint_layer_box(dl, ClipRect::new(frame.x, frame.y, frame.x + frame.w, frame.y + frame.h));
        let pass = dl.begin_layer(b, 0, 0, false, false, LayerKey::NONE);
        cx.tree.canvas_draw_ops(id, dl, frame.tl(), s, true);
        dl.end_layer(pass, &EffectParams::default(), 1.0, None, None);
        // What is written inside it, over what it drew.
        Tree::paint_kids(cx, id, c, dl, if below { ZPass::Above } else { ZPass::All }, &mut *d);
    }

    /// Brings the Canvas to its frame's size -- a new size is a new, empty bitmap, painted
    /// again -- and says whether onPaint is due. If so, `painting` is this Canvas until
    /// [`Tree::canvas_end_paint`].
    fn canvas_begin_paint(&mut self, id: ItemId, c: &Ctx) -> Option<Option<ItemId>> {
        let frame = self.frame(id);
        if frame.w <= 0.0 || frame.h <= 0.0 {
            return None;
        }
        let cv = self.canvas_mut(id)?;
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        let (w, h) = (frame.w / s, frame.h / s);
        cv.last_s = s;
        if w != cv.last_w || h != cv.last_h {
            if cv.last_w >= 0.0 {
                cv.clear_all();
            }
            cv.dirty = true;
            cv.last_w = w;
            cv.last_h = h;
        }
        if !std::mem::take(&mut cv.dirty) {
            return None;
        }
        Some(self.canvases.painting.replace(id))
    }

    fn canvas_end_paint(&mut self, outer: Option<ItemId>) {
        self.canvases.painting = outer;
    }

    /// An item going away: its payload and the Images it kept.
    #[inline(always)]
    pub(crate) fn canvas_forget(&mut self, id: ItemId) {
        if <Canvas as rdil_core::used::Optional>::used().on() {
            self.canvas_forget_made(id)
        }
    }

    fn canvas_forget_made(&mut self, id: ItemId) {
        let Some(c) = self.canvas_id(id) else { return };
        let Some(cv) = self.canvases.arena.remove(c.0) else { return };
        for p in cv.pictures {
            self.destroy(p.image);
        }
    }
}

fn rgba_png(rgba: &[u8], w: i32, h: i32) -> Vec<u8> {
    rdil_image::encode::encode_png(rgba, w, h, 6)
}

/// onPaint, when it is due, then onPainted: from the Canvas's own paint (D36).
pub fn run_paint(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
    let Some(outer) = cx.tree.canvas_begin_paint(id, c) else { return };
    if let Some(f) = cx.tree.canvas(id).and_then(|cv| cv.on_paint) {
        d(cx, f, &mut Args::None);
    }
    cx.tree.canvas_end_paint(outer);
    if let Some(f) = cx.tree.canvas(id).and_then(|cv| cv.on_painted) {
        d(cx, f, &mut Args::None);
    }
}

/// The Canvas's part of the frame's tick, after its children's.
#[inline(always)]
pub(crate) fn tick(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
    if <Canvas as rdil_core::used::Optional>::used().on() {
        tick_made(cx, id, c, d)
    }
}

fn tick_made(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
    // requestAnimationFrame: this frame's callbacks, which may ask again.
    let run = cx.tree.canvas_mut(id).map(|cv| std::mem::take(&mut cv.frames)).unwrap_or_default();
    let ms = (c.time - cx.tree.canvases.origin.unwrap_or(c.time)) * 1000.0;
    for (_, f) in run {
        d(cx, f, &mut Args::Frame(ms));
    }
    // Pictures landing: onImageLoaded, and a frame to show what uses them. By index:
    // onImageLoaded may load or unload a picture.
    let mut i = 0;
    while let Some((image, announced)) = cx.tree.canvas(id).and_then(|cv| cv.pictures.get(i).map(|p| (p.image, p.announced))) {
        i += 1;
        if announced {
            continue;
        }
        let status = cx.tree.image_status(image);
        if matches!(status, ImageStatus::Ready | ImageStatus::Error) {
            if let Some(p) = cx.tree.canvas_mut(id).and_then(|cv| cv.pictures.get_mut(i - 1)) {
                p.announced = true;
            }
            if status == ImageStatus::Ready
                && let Some(f) = cx.tree.canvas(id).and_then(|cv| cv.on_image_loaded)
            {
                d(cx, f, &mut Args::None);
            }
            cx.tree.want_next_frame();
        } else {
            cx.tree.want_frame_at(c.time + 0.05);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Rect;

    fn canvas() -> (Tree, ItemId, CanvasContext) {
        let mut t = Tree::new();
        let id = t.new_canvas();
        let ctx = t.canvas_context(id);
        (t, id, ctx)
    }

    #[test]
    fn save_and_restore_carry_the_state_and_the_transform() {
        let (mut t, id, mut ctx) = canvas();
        ctx.line_width = 3.0;
        ctx.save(&mut t);
        ctx.line_width = 7.0;
        ctx.translate(&mut t, 10.0, 0.0);
        ctx.move_to(&mut t, 1.0, 1.0);
        assert_eq!(t.canvas(id).unwrap().path.steps(), [PathOp::Move(Vec2::new(11.0, 1.0))]);
        ctx.restore(&mut t);
        assert_eq!(ctx.line_width, 3.0);
        assert_eq!(ctx.xf, Mat2D::default());
        // a restore with nothing saved changes nothing
        ctx.restore(&mut t);
        assert_eq!(ctx.line_width, 3.0);
        // and the state carries to the next context
        assert_eq!(t.canvas_context(id).line_width, 3.0);
    }

    #[test]
    fn drawing_on_from_a_closed_contour_starts_where_it_began() {
        let mut p = PainterPath::default();
        p.move_to(Vec2::new(1.0, 2.0));
        p.line_to(Vec2::new(5.0, 2.0));
        p.close_subpath();
        p.line_to(Vec2::new(9.0, 9.0));
        assert_eq!(p.steps()[3], PathOp::Move(Vec2::new(1.0, 2.0)));
        assert_eq!(p.current_position(), Vec2::new(9.0, 9.0));
    }

    #[test]
    fn colours_in_context2d_spellings() {
        assert_eq!(parse_css_color("rgb(255, 0, 0)"), Some(Color::rgba(255, 0, 0, 255)));
        assert_eq!(parse_css_color("rgba(0,0,255,0.5)"), Some(Color::rgba(0, 0, 255, 128)));
        assert_eq!(parse_css_color("hsl(120, 100%, 50%)"), Some(Color::rgba(0, 255, 0, 255)));
        assert_eq!(parse_css_color("#80FF0000"), Some(Color::rgba(255, 0, 0, 128)));
        assert_eq!(parse_css_color("SteelBlue"), Some(Color::rgba(0x46, 0x82, 0xB4, 255)));
        assert_eq!(parse_css_color("rgb(nan,0,0)"), None);
        assert_eq!(parse_css_color("nonsense"), None);
        let mut s = CanvasStyle::default();
        s.set("red");
        s.set("nonsense");
        assert_eq!(s.color, Color::rgba(255, 0, 0, 255));
    }

    #[test]
    fn fonts() {
        let f = parse_font("italic bold 12pt \"Roboto Slab\", serif");
        assert_eq!(f, FontSpec { family: "Roboto Slab".into(), size: 16.0, weight: 700, italic: true });
        assert_eq!(parse_font("500 20px sans-serif"), FontSpec { family: String::new(), size: 20.0, weight: 500, italic: false });
    }

    #[test]
    fn an_odd_line_dash_is_doubled_and_a_bad_one_ignored() {
        let (mut t, _, mut ctx) = canvas();
        ctx.set_line_dash(&mut t, &[3.0]);
        assert_eq!(ctx.get_line_dash(&mut t), [3.0, 3.0]);
        ctx.set_line_dash(&mut t, &[1.0, -1.0]);
        assert_eq!(ctx.get_line_dash(&mut t), [3.0, 3.0]);
    }

    #[test]
    fn gradient_stops_sort_and_copies_share_them() {
        let (_, _, ctx) = canvas();
        let g = ctx.create_linear_gradient(0.0, 0.0, 1.0, 0.0);
        let mut s = CanvasStyle::default();
        s.set_gradient(&g);
        g.add_color_stop(1.0, "blue");
        s.add_color_stop(0.0, "red");
        g.add_color_stop(1.0, "white");
        let d = g.0.as_ref().unwrap().borrow();
        let ats: Vec<f32> = d.stops.iter().map(|s| s.at).collect();
        assert_eq!(ats, [0.0, 1.0, 1.0]);
        assert_eq!(d.stops[2].col, 0xFFFF_FFFF);
    }

    #[test]
    fn a_whole_clear_drops_the_list_and_a_part_is_kept() {
        let (mut t, id, ctx) = canvas();
        t.get_mut(id).unwrap().frame = Rect::new(0.0, 0.0, 100.0, 50.0);
        let c = Ctx::default();
        assert!(t.canvas_begin_paint(id, &c).is_some());
        t.canvas_end_paint(None);
        assert!(t.canvas_begin_paint(id, &c).is_none()); // not dirty any more
        ctx.fill_rect(&mut t, 0.0, 0.0, 10.0, 10.0);
        ctx.clear_rect(&mut t, 0.0, 0.0, 5.0, 5.0);
        assert_eq!(t.canvas(id).unwrap().op_count(), 2);
        ctx.clear_rect(&mut t, 0.0, 0.0, 100.0, 50.0);
        assert_eq!(t.canvas(id).unwrap().op_count(), 0);
        t.request_paint(id);
        assert!(t.canvas_begin_paint(id, &c).is_some());
    }

    #[test]
    fn a_clip_written_again_adds_no_link() {
        let (mut t, id, mut ctx) = canvas();
        ctx.rect(&mut t, 0.0, 0.0, 10.0, 10.0);
        ctx.clip(&mut t);
        ctx.clip(&mut t);
        assert_eq!(t.canvas(id).unwrap().clip_count(), 1);
    }

    #[test]
    fn an_anticlockwise_arc_goes_the_other_way() {
        let (mut t, id, ctx) = canvas();
        ctx.arc(&mut t, 0.0, 0.0, 10.0, 0.0, PI * 0.5, true);
        let path = &t.canvas(id).unwrap().path;
        // three quarters of a turn: a move and three cubics, ending at the bottom
        assert_eq!(path.steps().len(), 4);
        let end = path.current_position();
        assert!(end.x.abs() < 0.01 && (end.y - 10.0).abs() < 0.01, "{end:?}");
    }

    #[test]
    fn base64_of_bytes() {
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(&[0xFF, 0, 0x80, 1]), "/wCAAQ==");
    }
}
