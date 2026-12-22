//! PaintedItem and Painter: an element the app's Rust draws (dil_painted.h/.cpp, D80).
//!
//! A painted item and its painter: a type of the app's own, declared to rdilc
//! in a .dil file, that draws itself imperatively --
//!
//! ```text
//! // ui/graphs.dil
//! native element LogDrawer : PaintedItem class "LogDrawer" header "logdrawer.h" {
//!     property bool showRor: false
//!     function saveToImage(path: string)
//! }
//! ```
//!
//! rdilc writes `LogDrawerBase` (each property's storage, a getter, a setter that repaints
//! when the value changes) and the trait `LogDrawerItem` (paint() and the declared
//! functions, which the app writes); `header "logdrawer.h"` is the app's `logdrawer.rs`
//! beside the .dil, a module of the .dil's, which holds `LogDrawer`:
//!
//! ```text
//! #[derive(Default)]
//! pub struct LogDrawer { base: LogDrawerBase, ... }
//! impl LogDrawerItem for LogDrawer {
//!     fn base(&self) -> &LogDrawerBase { &self.base }
//!     fn base_mut(&mut self) -> &mut LogDrawerBase { &mut self.base }
//!     fn paint(&mut self, p: &mut Painter) { ... }
//!     fn save_to_image(&mut self, path: String) { ... }
//! }
//! ```
//!
//! The Painter works in dp, in the item's own coordinates -- (0, 0) its top left corner,
//! width() and height() its size -- and scales to device pixels as it draws. Its state is
//! A pen (colour, width, cap, join -- a width of 0 is a cosmetic one-pixel
//! line), a brush (a colour, or none), a font, opacity, a clip rectangle and a translation,
//! all saved and restored in a stack. Curves are flattened and stroked by rdil-render's
//! path module, anti-aliased as a Shape's are; text is drawn with the glyph atlas.

use crate::custom::CustomItem;
use crate::item::{ItemId, Tree};
use crate::values::{Color, Constraints, Ctx, Rect, Size};
use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Vec2};
use rdil_render::font::{self, Elide, Layout, Selected, Span, Style, Wrap};
use rdil_render::path::{Cap, FillRule, Join, Path, StrokeStyle, fill_path, stroke_path};
use std::any::Any;

// ---- PainterPath ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Move,
    Line,
    Quad,
    Cubic,
    Close,
    Ellipse,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    op: Op,
    v: [f32; 6],
}

/// A path, in dp: contours of lines and curves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PainterPath {
    ops: Vec<Step>,
    cur: Vec2,
}

impl PainterPath {
    pub fn new() -> PainterPath {
        PainterPath::default()
    }

    fn push(&mut self, op: Op, v: &[f32]) {
        let mut a = [0.0; 6];
        a[..v.len()].copy_from_slice(v);
        self.ops.push(Step { op, v: a });
    }

    /// Two in a row are one: the first began nothing.
    pub fn move_to(&mut self, x: f32, y: f32) {
        if self.ops.last().is_some_and(|s| s.op == Op::Move) {
            self.ops.pop();
        }
        self.push(Op::Move, &[x, y]);
        self.cur = Vec2::new(x, y);
    }

    /// Drawing on from a closed contour starts a new one where the pen is -- the closed
    /// one's start -- as the HTML canvas does.
    fn reopen(&mut self) {
        if self.ops.last().is_some_and(|s| matches!(s.op, Op::Close | Op::Ellipse)) {
            let (x, y) = (self.cur.x, self.cur.y);
            self.push(Op::Move, &[x, y]);
        }
    }

    /// A path starts a contour at the origin when nothing did.
    fn begin(&mut self) {
        if self.ops.is_empty() {
            self.move_to(0.0, 0.0);
        }
        self.reopen();
    }

    pub fn line_to(&mut self, x: f32, y: f32) {
        self.begin();
        self.push(Op::Line, &[x, y]);
        self.cur = Vec2::new(x, y);
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.begin();
        self.push(Op::Quad, &[cx, cy, x, y]);
        self.cur = Vec2::new(x, y);
    }

    pub fn cubic_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.begin();
        self.push(Op::Cubic, &[c1x, c1y, c2x, c2y, x, y]);
        self.cur = Vec2::new(x, y);
    }

    pub fn close_subpath(&mut self) {
        if self.ops.last().is_none_or(|s| s.op == Op::Close) {
            return;
        }
        self.push(Op::Close, &[]);
        // Back where the contour began.
        if let Some(m) = self.ops.iter().rev().find(|s| s.op == Op::Move) {
            self.cur = Vec2::new(m.v[0], m.v[1]);
        }
    }

    pub fn add_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.move_to(x, y);
        self.line_to(x + w, y);
        self.line_to(x + w, y + h);
        self.line_to(x, y + h);
        self.close_subpath();
    }

    pub fn add_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        self.push(Op::Ellipse, &[cx, cy, rx, ry]);
        self.cur = Vec2::new(cx + rx, cy);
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
}

// ---- Pen ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    pub color: Color,
    /// dp; 0 draws one device pixel, whatever the scale
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    /// no pen
    pub none: bool,
}

impl Default for Pen {
    /// The default pen.
    fn default() -> Pen {
        Pen { color: Color::rgba(0, 0, 0, 255), width: 1.0, cap: Cap::Square, join: Join::Bevel, none: false }
    }
}

impl Pen {
    pub fn no_pen() -> Pen {
        Pen { none: true, ..Pen::default() }
    }
}

impl From<Color> for Pen {
    /// A pen of that colour, the rest the defaults.
    fn from(color: Color) -> Pen {
        Pen { color, ..Pen::default() }
    }
}

// Alignment flags, for draw_text_in().
pub const ALIGN_LEFT: i32 = 0x0001;
pub const ALIGN_RIGHT: i32 = 0x0002;
pub const ALIGN_HCENTER: i32 = 0x0004;
pub const ALIGN_TOP: i32 = 0x0020;
pub const ALIGN_BOTTOM: i32 = 0x0040;
pub const ALIGN_VCENTER: i32 = 0x0080;
pub const ALIGN_CENTER: i32 = ALIGN_HCENTER | ALIGN_VCENTER;

// ---- Painter ----

#[derive(Clone, Debug)]
struct State {
    pen: Pen,
    brush: Color,
    /// a painter starts with no brush
    no_brush: bool,
    opacity: f32,
    /// translate(), dp
    offset: Vec2,
    family: String,
    /// dp; 0 = the default size
    font_px: f32,
    weight: i32,
    italic: bool,
    /// clip rectangles this state pushed
    clips: i32,
}

impl Default for State {
    fn default() -> State {
        State { pen: Pen::default(), brush: Color::rgba(0, 0, 0, 255), no_brush: true, opacity: 1.0, offset: Vec2::default(), family: String::new(), font_px: 0.0, weight: 400, italic: false, clips: 0 }
    }
}

/// A painter, over a frame's draw list, in the item's own dp.
pub struct Painter<'a> {
    dl: &'a mut DrawList,
    frame: Rect,
    /// device px per dp
    s: f32,
    /// one device pixel, in draw-list units
    hair: f32,
    st: State,
    stack: Vec<State>,
}

impl<'a> Painter<'a> {
    /// The item's own box, as its texture is: a clip, popped when the
    /// painter goes.
    pub fn new(c: &Ctx, dl: &'a mut DrawList, frame: Rect) -> Painter<'a> {
        dl.push_clip(ClipRect::new(frame.x, frame.y, frame.x + frame.w, frame.y + frame.h), true);
        Painter { dl, frame, s: if c.scale > 0.0 { c.scale } else { 1.0 }, hair: if c.px > 0.0 { c.px } else { 1.0 }, st: State::default(), stack: Vec::new() }
    }

    /// dp
    pub fn width(&self) -> f32 {
        self.frame.w / self.s
    }

    /// dp
    pub fn height(&self) -> f32 {
        self.frame.h / self.s
    }

    // ---- the state ----

    pub fn set_pen(&mut self, p: impl Into<Pen>) {
        self.st.pen = p.into();
    }

    pub fn set_no_pen(&mut self) {
        self.st.pen.none = true;
    }

    pub fn set_brush(&mut self, c: Color) {
        self.st.brush = c;
        self.st.no_brush = false;
    }

    pub fn set_no_brush(&mut self) {
        self.st.no_brush = true;
    }

    /// A family of "" is the app's text face; a size of 0 the default size.
    pub fn set_font(&mut self, family: &str, pixel_size: f32) {
        self.set_font_full(family, pixel_size, 400, false);
    }

    pub fn set_font_full(&mut self, family: &str, pixel_size: f32, weight: i32, italic: bool) {
        self.st.family = family.to_string();
        self.st.font_px = pixel_size;
        self.st.weight = weight;
        self.st.italic = italic;
    }

    pub fn set_opacity(&mut self, o: f32) {
        self.st.opacity = o;
    }

    pub fn opacity(&self) -> f32 {
        self.st.opacity
    }

    pub fn save(&mut self) {
        self.stack.push(self.st.clone());
        self.st.clips = 0; // the clips this new state pushes, which restore() pops
    }

    pub fn restore(&mut self) {
        let Some(was) = self.stack.pop() else { return };
        for _ in 0..self.st.clips {
            self.dl.pop_clip();
        }
        self.st = was;
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.st.offset.x += dx;
        self.st.offset.y += dy;
    }

    pub fn set_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let (a, b) = (self.map(x, y), self.map(x + w, y + h));
        self.dl.push_clip(ClipRect::new(a.x, a.y, b.x, b.y), true);
        self.st.clips += 1;
    }

    /// dp -> device px
    fn map(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(self.frame.x + (x + self.st.offset.x) * self.s, self.frame.y + (y + self.st.offset.y) * self.s)
    }

    /// With the opacity folded in.
    fn col(&self, c: Color) -> u32 {
        if self.st.opacity >= 1.0 {
            return c.u32();
        }
        let o = self.st.opacity.max(0.0);
        let a = ((c.u32() >> 24) as f32 * o + 0.5) as u32;
        (c.u32() & 0x00FF_FFFF) | (a << 24)
    }

    // ---- fonts ----

    /// An app-written size, as a Text in the app's own files is sized.
    fn font_size_px(&self) -> f32 {
        if self.st.font_px > 0.0 { self.st.font_px * self.s } else { font::text_px(0.0, true) }
    }

    fn selected(&self) -> Selected {
        font::select(font::text_family(&self.st.family, true).as_deref(), self.st.weight, self.st.italic)
    }

    fn style(&self, sel: &Selected) -> Style {
        Style { face: sel.face, px: self.font_size_px(), fake_bold: sel.fake_bold, fake_italic: sel.fake_italic, ..Style::default() }
    }

    fn lay_out(st: &Style, text: &str) -> Layout {
        let mut lay = Layout::default();
        font::lay_out(&mut lay, st, text.as_bytes(), &[Span { from: 0, to: text.len(), ..Span::default() }], 0.0, Wrap::None, 0, Elide::None);
        lay
    }

    pub fn font_ascent(&self) -> f32 {
        (font::ascent(self.selected().face, self.font_size_px()) + 0.5).floor() / self.s
    }

    /// Positive.
    pub fn font_descent(&self) -> f32 {
        -font::descent(self.selected().face, self.font_size_px()) / self.s
    }

    pub fn font_height(&self) -> f32 {
        font::line_height(self.selected().face, self.font_size_px()) / self.s
    }

    pub fn text_width(&self, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        Self::lay_out(&self.style(&self.selected()), text).w / self.s
    }

    /// Text on a baseline at (x, y).
    pub fn draw_text(&mut self, x: f32, y: f32, text: &str) {
        if text.is_empty() || self.st.pen.none {
            return;
        }
        let sel = self.selected();
        if sel.face.is_none() {
            return;
        }
        let st = self.style(&sel);
        let lay = Self::lay_out(&st, text);
        // The glyphs sit at the line's top plus the rounded ascent, so the top is the
        // baseline less that.
        let base = self.map(x, y);
        let asc = (font::ascent(sel.face, st.px) + 0.5).floor();
        let one = [Span { from: 0, to: text.len(), ..Span::default() }];
        let col = self.col(self.st.pen.color);
        font::draw(self.dl, &st, &lay, text.as_bytes(), &one, Vec2::new(base.x, base.y - asc), col, 0, 0.0);
    }

    /// Text in a rectangle, placed by the alignment flags (ALIGN_*).
    pub fn draw_text_in(&mut self, x: f32, y: f32, w: f32, h: f32, flags: i32, text: &str) {
        if text.is_empty() {
            return;
        }
        let tw = self.text_width(text);
        let asc = self.font_ascent();
        let lh = asc + self.font_descent();
        let tx = if flags & ALIGN_RIGHT != 0 {
            x + w - tw
        } else if flags & ALIGN_HCENTER != 0 {
            x + (w - tw) * 0.5
        } else {
            x
        };
        let top = if flags & ALIGN_BOTTOM != 0 {
            y + h - lh
        } else if flags & ALIGN_VCENTER != 0 {
            y + (h - lh) * 0.5
        } else {
            y
        };
        self.draw_text(tx, top + asc, text);
    }

    // ---- shapes ----

    /// Flattened in device pixels, at the Shape's tolerance.
    fn build(&self, path: &PainterPath) -> Path {
        let mut out = Path::new();
        for st in &path.ops {
            let v = &st.v;
            match st.op {
                Op::Move => out.move_to(self.map(v[0], v[1])),
                Op::Line => out.line_to(self.map(v[0], v[1])),
                Op::Quad => out.quad_to(self.map(v[0], v[1]), self.map(v[2], v[3])),
                Op::Cubic => out.cubic_to(self.map(v[0], v[1]), self.map(v[2], v[3]), self.map(v[4], v[5])),
                Op::Close => out.close(),
                Op::Ellipse => {
                    // Four cubics, for an ellipse.
                    let k = 0.5522847498;
                    let (cx, cy, rx, ry) = (v[0], v[1], v[2], v[3]);
                    out.move_to(self.map(cx + rx, cy));
                    out.cubic_to(self.map(cx + rx, cy + ry * k), self.map(cx + rx * k, cy + ry), self.map(cx, cy + ry));
                    out.cubic_to(self.map(cx - rx * k, cy + ry), self.map(cx - rx, cy + ry * k), self.map(cx - rx, cy));
                    out.cubic_to(self.map(cx - rx, cy - ry * k), self.map(cx - rx * k, cy - ry), self.map(cx, cy - ry));
                    out.cubic_to(self.map(cx + rx * k, cy - ry), self.map(cx + rx, cy - ry * k), self.map(cx + rx, cy));
                    out.close();
                }
            }
        }
        out
    }

    fn stroke(&mut self, p: &Path, pen: &Pen) {
        if pen.none || p.empty() {
            return;
        }
        // A width of 0 is a cosmetic pen: one pixel, whatever the scale.
        let ss = StrokeStyle { width: if pen.width > 0.0 { pen.width * self.s } else { self.hair }, cap: pen.cap, join: pen.join, ..StrokeStyle::default() };
        let col = self.col(pen.color);
        stroke_path(self.dl, p, col, &ss);
    }

    /// Filled with the brush (when there is one), then stroked with the pen.
    pub fn draw_path(&mut self, path: &PainterPath) {
        let p = self.build(path);
        if !self.st.no_brush {
            let col = self.col(self.st.brush);
            fill_path(self.dl, &p, col, FillRule::OddEven); // a path's default
        }
        let pen = self.st.pen;
        self.stroke(&p, &pen);
    }

    pub fn fill_path(&mut self, path: &PainterPath, c: Color) {
        let p = self.build(path);
        let col = self.col(c);
        fill_path(self.dl, &p, col, FillRule::OddEven);
    }

    pub fn stroke_path(&mut self, path: &PainterPath, pen: &Pen) {
        let p = self.build(path);
        self.stroke(&p, pen);
    }

    pub fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        if self.st.pen.none {
            return;
        }
        let mut p = Path::new();
        p.move_to(self.map(x1, y1));
        p.line_to(self.map(x2, y2));
        let pen = self.st.pen;
        self.stroke(&p, &pen);
    }

    pub fn draw_polyline(&mut self, pts: &[Vec2]) {
        if self.st.pen.none || pts.len() < 2 {
            return;
        }
        let mut p = Path::new();
        p.move_to(self.map(pts[0].x, pts[0].y));
        for q in &pts[1..] {
            p.line_to(self.map(q.x, q.y));
        }
        let pen = self.st.pen;
        self.stroke(&p, &pen);
    }

    /// A rectangle of negative width or height is the same rectangle the other way round,
    /// whichever corner it was given from.
    fn normalize(x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
        let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
        (x, y, w, h)
    }

    pub fn draw_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let (x, y, w, h) = Self::normalize(x, y, w, h);
        let mut pp = PainterPath::new();
        pp.add_rect(x, y, w, h);
        self.draw_path(&pp);
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let (x, y, w, h) = Self::normalize(x, y, w, h);
        let (a, b, col) = (self.map(x, y), self.map(x + w, y + h), self.col(c));
        self.dl.add_rect_filled(a, b, col, Corners::default(), Flush::default());
    }

    pub fn draw_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        let mut pp = PainterPath::new();
        pp.add_ellipse(cx, cy, rx, ry);
        self.draw_path(&pp);
    }
}

impl Drop for Painter<'_> {
    /// Whatever save()s were never restored, and then the item's own clip.
    fn drop(&mut self) {
        while !self.stack.is_empty() {
            self.restore();
        }
        for _ in 0..self.st.clips {
            self.dl.pop_clip();
        }
        self.dl.pop_clip();
    }
}

// ---- the item ----

/// A painted element's signal (`signal imageSaved()` in its declaration): the closures
/// the components that listen handed it, called by the app's `emit_<signal>()`. `A` is the
/// tuple the signal carries. Cloning shares the closures.
pub struct PaintedSignal<A>(Vec<std::rc::Rc<dyn Fn(A)>>);

impl<A> Default for PaintedSignal<A> {
    fn default() -> Self {
        PaintedSignal(Vec::new())
    }
}

impl<A> Clone for PaintedSignal<A> {
    fn clone(&self) -> Self {
        PaintedSignal(self.0.clone())
    }
}

impl<A> std::fmt::Debug for PaintedSignal<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PaintedSignal({} listening)", self.0.len())
    }
}

impl<A> PartialEq for PaintedSignal<A> {
    fn eq(&self, o: &Self) -> bool {
        self.0.len() == o.0.len() && self.0.iter().zip(&o.0).all(|(a, b)| std::rc::Rc::ptr_eq(a, b))
    }
}

impl<A: Clone> PaintedSignal<A> {
    pub fn connect(&mut self, f: std::rc::Rc<dyn Fn(A)>) {
        self.0.push(f);
    }

    pub fn emit(&self, args: A) {
        for f in &self.0 {
            f(args.clone());
        }
    }
}

/// What every painted element has besides its own properties: its revision, which
/// update() moves, and fillColor.
#[derive(Clone, Debug, Default)]
pub struct PaintedBase {
    revision: u64,
    /// painted under paint(), transparent unless set
    pub fill_color: Color,
    /// the item it is in the tree, written by [`Tree::new_painted`] (D89): what the app's
    /// code names it by to [`crate::grab::grab_to_file`]
    item: Option<ItemId>,
}

impl PaintedBase {
    /// The item this element is, once it is in the tree (D89): DIL's `*this` in
    /// `dil::grab_to_file(*this, ...)`.
    pub fn item(&self) -> Option<ItemId> {
        self.item
    }

    /// Asks for the item to be drawn again: a change made from the app's code -- new data
    /// in, say. The setters rdilc writes call it on a change; a frame comes with the write
    /// that made it, or the next one the app asks for.
    pub fn update(&mut self) {
        self.revision += 1;
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// What a painted element's payload does: rdilc's `<Name>Node` implements it over the
/// app's type.
pub trait PaintedItem: 'static {
    fn painted(&self) -> &PaintedBase;
    fn painted_mut(&mut self) -> &mut PaintedBase;
    /// The app's drawing, in the item's own dp coordinates.
    fn paint(&mut self, p: &mut Painter<'_>);
    /// What else the drawing follows besides update(): a model's revision, say. Read every
    /// frame; a change draws the item again.
    fn paint_key(&self) -> u64 {
        0
    }
}

/// The tree's payload for a painted element: the app's type, drawn from its own state.
/// Watched for its paint (P1), and drawn again when update() says so -- the
/// rule, which calls paint() only after update() (or a new size) and shows its last
/// picture otherwise.
pub struct Painted<T: PaintedItem> {
    pub item: T,
}

impl<T: PaintedItem> Painted<T> {
    pub fn new(item: T) -> Painted<T> {
        Painted { item }
    }
}

impl<T: PaintedItem> CustomItem for Painted<T> {
    /// Its implicit size: nothing. A screen gives it one.
    fn measure(&mut self, _c: &Ctx, _con: Constraints) -> Size {
        Size::default()
    }

    fn paint(&mut self, c: &Ctx, dl: &mut DrawList, frame: Rect) {
        if frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        let fill = self.item.painted().fill_color;
        if fill.opaque() {
            dl.add_rect_filled(frame.tl(), frame.br(), fill.u32(), Corners::default(), Flush::default());
        }
        let mut p = Painter::new(c, dl, frame);
        self.item.paint(&mut p);
    }

    fn paint_sig(&self) -> Option<u64> {
        Some(crate::paint::paint_mix(crate::paint::paint_mix(0x9A1_B7ED, self.item.painted().revision()), self.item.paint_key()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Tree {
    /// A painted element, in no container yet.
    pub fn new_painted<T: PaintedItem>(&mut self, item: T) -> ItemId {
        let id = self.new_custom(Box::new(Painted::new(item)));
        // it knows itself from here on (D89)
        self.cst::<Painted<T>>(id).item.painted_mut().item = Some(id);
        id
    }

    /// The app's type of a painted element (rdilc's reads and writes of its properties go
    /// through it). Panics on an item that is not one of that type: generated code only
    /// asks of its own.
    pub fn painted<T: PaintedItem>(&mut self, id: ItemId) -> &mut T {
        &mut self.cst::<Painted<T>>(id).item
    }
}
