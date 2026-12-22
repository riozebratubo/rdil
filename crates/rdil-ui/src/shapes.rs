//! Shape and ShapePath (dil_shape.h, dil_shape.cpp, dil_shape_ext.cpp), and the three
//! gradient items (dil_gradient_item.cpp).
//!
//! Shapes module, less what it does with a scene graph: a Shape is an item holding one
//! or more ShapePaths, and a ShapePath is a filled and stroked path built out of elements.
//! The geometry is rdil-render's `path` module. A path's coordinates are the Shape's own, in
//! px, with 0,0 at its top-left corner.
//!
//! In rdil a ShapePath and each of its elements are items of their own that are never laid
//! out ([`Kind::ShapePart`]), so that every number of theirs is reached by an [`ItemId`] --
//! by a binding, by an animation, and by [`Tree::wrote_px`]. A ShapePath written once is not
//! a child: it is on the Shape's `paths`, and its `layout_owner` is the Shape, which is how
//! `repaint()` on it reaches the Shape. A repeated block's ShapePaths are the Shape's
//! children, painted after those. An element's `layout_owner` is its ShapePath.
//!
//! A PathPercent or a PathAttribute is a PathView's: a Shape ignores them, so
//! none is added to a ShapePath.

use crate::container::Container;
use crate::item::{ItemId, Kind, Tree};
use crate::paint::{GradientDef, GradientStopDef};
use crate::values::{Color, Ctx, Rect, SizeMode, Vec2};
use rdil_core::Idx;
use rdil_render::draw::{Corners, DrawList, DrawRecording, Flush, GradientStop, LayerKey, Mat2D, sort_stops};
use rdil_render::gradient::{GradientSpec, begin_gradient, end_gradient};
/// What generated code names.
pub use rdil_render::gradient::{GradientKind, GradientSpread};
pub use rdil_render::path::{Cap, FillRule, Join};
use rdil_render::path::{
    Path, StrokeStyle, add_text_outline, dash_path, fill_path, fill_path_stencil, miter_from_pen, parse_svg_path, path_fill_contains, split_crossings, stroke_path,
};

const PI: f32 = std::f32::consts::PI;

/// A gradient radius or end nobody wrote.
pub const UNSET: f32 = -1.0e30;

/// What marks, on a [`Path`], that the element before ended a PathCurve.
const BY_CURVE: LayerKey = LayerKey(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeId(pub(crate) Idx<Shape>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartId(pub(crate) Idx<Part>);

// ---------------------------------------------------------------------------
// The elements a path is written with
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StepKind {
    /// PathMove
    Move,
    #[default]
    Line,
    Quad,
    Cubic,
    Arc,
    Svg,
    AngleArc,
    Rectangle,
    Polyline,
    Multiline,
    Curve,
    Text,
}

/// One element of a path. All of them are one struct rather than a type each: a step is a
/// value a binding writes into, and the compiler knows which fields each kind reads.
#[derive(Clone, Debug, PartialEq)]
pub struct PathStep {
    pub kind: StepKind,
    /// where it ends
    pub x: f32,
    pub y: f32,
    /// Quad
    pub control_x: f32,
    pub control_y: f32,
    /// Cubic
    pub control1_x: f32,
    pub control1_y: f32,
    pub control2_x: f32,
    pub control2_y: f32,
    // Arc, as PathArc has it: two radii, how far the ellipse is turned, whether the
    // long way round is meant, and which way it is swept.
    pub radius_x: f32,
    pub radius_y: f32,
    pub x_axis_rotation: f32,
    pub use_large_arc: bool,
    pub sweep_clockwise: bool,
    /// Svg
    pub svg: String,
    // PathAngleArc: a centre, the radii above, and the angles in degrees, clockwise from
    // three o'clock.
    pub center_x: f32,
    pub center_y: f32,
    pub start_angle: f32,
    pub sweep_angle: f32,
    pub move_to_start: bool,
    // PathRectangle: at (x, y); a corner radius below zero is "use `radius`".
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub top_left_radius: f32,
    pub top_right_radius: f32,
    pub bottom_left_radius: f32,
    pub bottom_right_radius: f32,
    pub bevel: bool,
    /// strokeAdjustment: the rectangle drawn in by half of it on every side.
    pub stroke_adjustment: f32,
    // PathPolyline and PathMultiline, in dp (a list is not scaled on its way in, as a
    // single length is).
    pub points: Vec<Vec2>,
    pub lines: Vec<Vec<Vec2>>,
    // PathText: the string at (x, y), the top of its box, in this font.
    pub text: String,
    pub font_family: String,
    /// px, scaled; 0 is the default size
    pub pixel_size: f32,
    pub font_weight: i32,
    pub font_bold: bool,
    pub font_italic: bool,
}

impl Default for PathStep {
    fn default() -> PathStep {
        PathStep {
            kind: StepKind::Line,
            x: 0.0,
            y: 0.0,
            control_x: 0.0,
            control_y: 0.0,
            control1_x: 0.0,
            control1_y: 0.0,
            control2_x: 0.0,
            control2_y: 0.0,
            radius_x: 0.0,
            radius_y: 0.0,
            x_axis_rotation: 0.0,
            use_large_arc: false,
            sweep_clockwise: true,
            svg: String::new(),
            center_x: 0.0,
            center_y: 0.0,
            start_angle: 0.0,
            sweep_angle: 0.0,
            move_to_start: true,
            width: 0.0,
            height: 0.0,
            radius: 0.0,
            top_left_radius: -1.0,
            top_right_radius: -1.0,
            bottom_left_radius: -1.0,
            bottom_right_radius: -1.0,
            bevel: false,
            stroke_adjustment: 0.0,
            points: Vec::new(),
            lines: Vec::new(),
            text: String::new(),
            font_family: String::new(),
            pixel_size: 0.0,
            font_weight: 400,
            font_bold: false,
            font_italic: false,
        }
    }
}

impl PathStep {
    pub fn new(kind: StepKind) -> PathStep {
        PathStep { kind, ..PathStep::default() }
    }
}

/// One element added to `out`, its points moved by `origin`. `scale` is device pixels per
/// dp, for the numbers inside an SVG string, which nothing scaled. `next` is the element
/// after it, which a PathCurve looks ahead to.
pub fn add_path_step(out: &mut Path, s: &PathStep, scale: f32, origin: Vec2, next: Option<&PathStep>) {
    // The anchor before this element, for a PathCurve after it, and whether this element was
    // one; a move starts afresh.
    let before = out.current();
    let at = |px: f32, py: f32| Vec2::new(origin.x + px, origin.y + py);
    let k = if scale > 0.0 { scale } else { 1.0 };
    match s.kind {
        StepKind::Move => out.move_to(at(s.x, s.y)),
        StepKind::Line => out.line_to(at(s.x, s.y)),
        StepKind::Quad => out.quad_to(at(s.control_x, s.control_y), at(s.x, s.y)),
        StepKind::Cubic => out.cubic_to(at(s.control1_x, s.control1_y), at(s.control2_x, s.control2_y), at(s.x, s.y)),
        // The radii are lengths and came through scaled, like the points; the rotation is an
        // angle and did not.
        StepKind::Arc => out.arc_to(at(s.x, s.y), s.radius_x, s.radius_y, s.x_axis_rotation, s.use_large_arc, s.sweep_clockwise),
        StepKind::Svg => step_svg(out, s, k, origin),
        StepKind::AngleArc => step_angle_arc(out, s, origin),
        StepKind::Rectangle => step_rectangle(out, s, origin),
        StepKind::Polyline => polyline(out, &s.points, k, origin),
        StepKind::Multiline => {
            for l in &s.lines {
                polyline(out, l, k, origin);
            }
        }
        StepKind::Curve => step_curve(out, s, next, origin),
        // pixel_size came through scaled, like every length.
        StepKind::Text => {
            let weight = if s.font_bold && s.font_weight < 700 { 700 } else { s.font_weight };
            add_text_outline(out, &s.font_family, s.pixel_size, weight, s.font_italic, s.text.as_bytes(), at(s.x, s.y), false);
        }
    }
    if s.kind == StepKind::Move {
        out.set_prev_anchor(out.current(), LayerKey::NONE);
    } else {
        out.set_prev_anchor(before, if s.kind == StepKind::Curve { BY_CURVE } else { LayerKey::NONE });
    }
}

/// Parsed in its own coordinates -- dp, since nothing scaled the string -- and then scaled
/// and moved into place.
fn step_svg(out: &mut Path, s: &PathStep, k: f32, origin: Vec2) {
    let mut local = Path::new();
    local.set_tolerance(out.tolerance() / k);
    // what parses before an error is drawn
    let _ = parse_svg_path(&s.svg, &mut local);
    for ci in 0..local.contour_count() {
        let p = local.contour(ci);
        let place = |v: Vec2| Vec2::new(origin.x + v.x * k, origin.y + v.y * k);
        for (i, &v) in p.iter().enumerate() {
            if i == 0 {
                out.move_to(place(v));
            } else {
                out.line_to(place(v));
            }
        }
        if local.contour_closed(ci) {
            out.close();
            // What is written after a string ending in "z" goes on from where that contour
            // began, in a contour of its own (as after closing a subpath).
            if ci == local.contour_count() - 1 && !p.is_empty() {
                out.move_to(place(p[0]));
            }
        }
    }
}

fn step_angle_arc(out: &mut Path, s: &PathStep, origin: Vec2) {
    let (rx, ry) = (s.radius_x.abs(), s.radius_y.abs());
    let c = Vec2::new(origin.x + s.center_x, origin.y + s.center_y);
    let a0 = s.start_angle * PI / 180.0;
    // More than a turn is one turn, as arcTo has it.
    #[allow(clippy::manual_clamp)] // (a NaN passes through, as in DIL)
    let sweep = if s.sweep_angle > 360.0 {
        360.0
    } else if s.sweep_angle < -360.0 {
        -360.0
    } else {
        s.sweep_angle
    };
    let da = sweep * PI / 180.0;

    let first = Vec2::new(c.x + a0.cos() * rx, c.y + a0.sin() * ry);
    // moveToStart false joins the arc to wherever the path was, with a line.
    if s.move_to_start || !out.has_current() {
        out.move_to(first);
    } else {
        out.line_to(first);
    }

    if da.abs() < 1e-6 {
        return;
    }
    let r = if rx > ry { rx } else { ry };
    let tol = out.tolerance();
    let mut step = if r > tol { 2.0 * (1.0 - tol / r).acos() } else { PI };
    if !(step > 0.0001) {
        step = 0.0001;
    }
    let n = ((da.abs() / step).ceil() as i32).clamp(1, 1024);
    for i in 1..=n {
        let t = a0 + da * (i as f32 / n as f32);
        out.line_to(Vec2::new(c.x + t.cos() * rx, c.y + t.sin() * ry));
    }
}

fn step_rectangle(out: &mut Path, s: &PathStep, origin: Vec2) {
    let (mut x, mut y, mut w, mut h) = (origin.x + s.x, origin.y + s.y, s.width, s.height);
    if w < 0.0 {
        x += w;
        w = -w;
    }
    if h < 0.0 {
        y += h;
        h = -h;
    }
    // strokeAdjustment: in by half of it, and nothing at all when that leaves no rectangle.
    let half = s.stroke_adjustment * 0.5;
    x += half;
    y += half;
    w -= 2.0 * half;
    h -= 2.0 * half;
    if !(w > 0.0) || !(h > 0.0) {
        return;
    }

    // Each corner its own radius, or `radius`; none more than half a side.
    let lim = if w < h { w } else { h } * 0.5;
    let pick = |own: f32| {
        let mut r = if own >= 0.0 { own } else { s.radius };
        r = if r < 0.0 { 0.0 } else { r };
        if r > lim { lim } else { r }
    };
    let (tl, tr) = (pick(s.top_left_radius), pick(s.top_right_radius));
    let (br, bl) = (pick(s.bottom_right_radius), pick(s.bottom_left_radius));

    // A corner from `from` (degrees) through a quarter turn, or cut straight across when
    // bevelled.
    let corner = |out: &mut Path, c: Vec2, r: f32, from: f32| {
        if s.bevel {
            let (a, b) = (from * PI / 180.0, (from + 90.0) * PI / 180.0);
            out.line_to(Vec2::new(c.x + a.cos() * r, c.y + a.sin() * r));
            out.line_to(Vec2::new(c.x + b.cos() * r, c.y + b.sin() * r));
            return;
        }
        out.arc_centre(c, r, from, from + 90.0);
    };

    out.move_to(Vec2::new(x + tl, y));
    if tr > 0.0 {
        corner(out, Vec2::new(x + w - tr, y + tr), tr, 270.0);
    } else {
        out.line_to(Vec2::new(x + w, y));
    }
    if br > 0.0 {
        corner(out, Vec2::new(x + w - br, y + h - br), br, 0.0);
    } else {
        out.line_to(Vec2::new(x + w, y + h));
    }
    if bl > 0.0 {
        corner(out, Vec2::new(x + bl, y + h - bl), bl, 90.0);
    } else {
        out.line_to(Vec2::new(x, y + h));
    }
    if tl > 0.0 {
        corner(out, Vec2::new(x + tl, y + tl), tl, 180.0);
    } else {
        out.line_to(Vec2::new(x, y));
    }
    out.close();
    // PathRectangle leaves the current point where its outline began.
    out.move_to(Vec2::new(x + tl, y));
}

fn polyline(out: &mut Path, pts: &[Vec2], k: f32, origin: Vec2) {
    if pts.len() < 2 {
        return;
    }
    out.move_to(Vec2::new(origin.x + pts[0].x * k, origin.y + pts[0].y * k));
    for p in &pts[1..] {
        out.line_to(Vec2::new(origin.x + p.x * k, origin.y + p.y * k));
    }
}

/// A Catmull-Rom spline through consecutive PathCurve points: each piece
/// runs from the current point to this one, its tangents taken from the points either side
/// -- the previous PathCurve's start, and the next PathCurve's end -- and becomes a cubic.
/// Where there is no PathCurve on one side, the end's own point stands in for it.
fn step_curve(out: &mut Path, s: &PathStep, next: Option<&PathStep>, origin: Vec2) {
    let p2 = Vec2::new(origin.x + s.x, origin.y + s.y);
    if !out.has_current() {
        out.move_to(p2);
        return;
    }
    let p1 = out.current();
    let p0 = if out.prev_anchor_by() == BY_CURVE { out.prev_anchor() } else { p1 };
    let p3 = match next {
        Some(n) if n.kind == StepKind::Curve => Vec2::new(origin.x + n.x, origin.y + n.y),
        _ => p2,
    };
    let c1 = Vec2::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
    let c2 = Vec2::new(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0);
    out.cubic_to(c1, c2, p2);
}

// ---------------------------------------------------------------------------
// Gradients
// ---------------------------------------------------------------------------

/// `fillGradient: LinearGradient { }` (or RadialGradient, ConicalGradient). Lengths are in
/// px from the Shape's top-left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeGradient {
    pub kind: GradientKind,
    pub spread: GradientSpread,
    // Linear
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    // Radial, Conical
    pub center_x: f32,
    pub center_y: f32,
    pub center_radius: f32,
    // Radial
    pub focal_x: f32,
    pub focal_y: f32,
    pub focal_radius: f32,
    /// Conical
    pub angle: f32,
    pub stops: Vec<GradientStopDef>,
}

/// Copies `stops` into `out` (at most [`GradientDef::MAX_STOPS`]), sorted: what every
/// gradient drawn through rdil-render's `gradient` starts from. Returns how many.
pub fn gradient_stops(stops: &[GradientStopDef], out: &mut [GradientStop; GradientDef::MAX_STOPS]) -> usize {
    let n = stops.len().min(GradientDef::MAX_STOPS);
    for (o, s) in out.iter_mut().zip(stops) {
        *o = GradientStop { at: s.at, col: s.color.u32() };
    }
    sort_stops(&mut out[..n]);
    n
}

fn shape_gradient_fill(dl: &mut DrawList, g: &ShapeGradient, p: &Path, rule: FillRule) {
    let mut buf = [GradientStop::default(); GradientDef::MAX_STOPS];
    let count = gradient_stops(&g.stops, &mut buf);
    if count == 0 {
        return;
    }
    let s = GradientSpec {
        kind: g.kind,
        spread: g.spread,
        p0: Vec2::new(g.x1, g.y1),
        p1: Vec2::new(g.x2, g.y2),
        center: Vec2::new(g.center_x, g.center_y),
        radius: g.center_radius,
        focal: Vec2::new(g.focal_x, g.focal_y),
        focal_radius: g.focal_radius,
        angle_deg: g.angle,
        stops: &buf[..count],
        ..GradientSpec::default()
    };
    let Some(mark) = begin_gradient(dl, &s) else {
        // No room for the ramp this frame: the first stop's colour, rather than nothing.
        fill_path(dl, p, buf[0].col, rule);
        return;
    };
    fill_path(dl, p, 0xFFFF_FFFF, rule);
    end_gradient(dl, &s, mark);
}

/// The three gradient items: a box filled with `gradient: Gradient {
/// }` along a line, round a centre or about it. One type; `kind` says which. Positions are
/// in dp in the item's own coordinates, scaled where it paints.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientItem {
    pub kind: GradientKind,
    pub gradient: Option<GradientDef>,
    /// LinearGradient: from `start` to `end`; `end` left [`UNSET`] is the bottom-left corner.
    pub start: Vec2,
    pub end: Vec2,
    /// RadialGradient and ConicalGradient: the centre's offset from the item's.
    pub horizontal_offset: f32,
    pub vertical_offset: f32,
    // RadialGradient's ellipse (an unset radius is the item's width or height), and its
    // turn; ConicalGradient's start angle (straight up at 0, clockwise).
    pub horizontal_radius: f32,
    pub vertical_radius: f32,
    pub angle: f32,
}

impl Default for GradientItem {
    fn default() -> GradientItem {
        GradientItem {
            kind: GradientKind::Linear,
            gradient: None,
            start: Vec2::default(),
            end: Vec2::new(UNSET, UNSET),
            horizontal_offset: 0.0,
            vertical_offset: 0.0,
            horizontal_radius: UNSET,
            vertical_radius: UNSET,
            angle: 0.0,
        }
    }
}

fn gradient_item_paint(g: &GradientItem, frame: Rect, c: &Ctx, dl: &mut DrawList) {
    let Some(def) = &g.gradient else { return };
    if frame.w <= 0.0 || frame.h <= 0.0 {
        return;
    }
    let mut buf = [GradientStop::default(); GradientDef::MAX_STOPS];
    let count = gradient_stops(&def.stops, &mut buf);
    if count == 0 {
        return;
    }
    let mut s = GradientSpec { kind: g.kind, stops: &buf[..count], ..GradientSpec::default() };

    let k = c.scale;
    let tl = frame.tl();
    let mid = Vec2::new(frame.x + frame.w * 0.5 + g.horizontal_offset * k, frame.y + frame.h * 0.5 + g.vertical_offset * k);
    match g.kind {
        GradientKind::Linear => {
            s.p0 = Vec2::new(tl.x + g.start.x * k, tl.y + g.start.y * k);
            s.p1 = if g.end.x > -1e29 { Vec2::new(tl.x + g.end.x * k, tl.y + g.end.y * k) } else { Vec2::new(tl.x, tl.y + frame.h) };
            // The lineargradient shader works in the item's 0..1 coordinates, turned
            // by the angle the line has in pixels:
            //   t = l ((x - sx) dx / w + (y - sy) dy / h) / |d|,  l = 1 / |(dx / w, dy / h)|
            // The same t as a projection onto p0 -> p0 + (a, b) / (a^2 + b^2).
            let (dx, dy) = (s.p1.x - s.p0.x, s.p1.y - s.p0.y);
            let d = (dx * dx + dy * dy).sqrt();
            let n = ((dx / frame.w) * (dx / frame.w) + (dy / frame.h) * (dy / frame.h)).sqrt();
            if d > 0.0 && n > 0.0 {
                let (a, b) = (dx / (frame.w * n * d), dy / (frame.h * n * d));
                let q = a * a + b * b;
                if q > 0.0 {
                    s.p1 = Vec2::new(s.p0.x + a / q, s.p0.y + b / q);
                }
            }
        }
        // The ellipse as the scale of a unit circle, turned by `angle`.
        GradientKind::Radial => {
            s.center = mid;
            s.focal = mid;
            s.radius = 1.0;
            s.scale = Vec2::new(
                if g.horizontal_radius > -1e29 { g.horizontal_radius * k } else { frame.w },
                if g.vertical_radius > -1e29 { g.vertical_radius * k } else { frame.h },
            );
            s.angle_deg = g.angle;
        }
        // The shader: 0 at `angle` - 90 degrees, clockwise.
        GradientKind::Conical => {
            s.center = mid;
            s.angle_deg = g.angle - 90.0;
            s.clockwise = true;
        }
    }

    let Some(mark) = begin_gradient(dl, &s) else { return };
    dl.add_rect_filled(tl, frame.br(), 0xFFFF_FFFF, Corners::default(), Flush::default());
    end_gradient(dl, &s, mark);
}

// ---------------------------------------------------------------------------
// ShapePath
// ---------------------------------------------------------------------------

/// Painted by the Shape holding it, in the order the paths were written.
#[derive(Clone, Debug)]
pub struct ShapePath {
    /// Where the path starts, before the first element moves it.
    pub start_x: f32,
    pub start_y: f32,
    // Defaults: both white, and a hairline stroke.
    pub fill_color: Color,
    pub stroke_color: Color,
    pub stroke_width: f32,
    pub cap_style: Cap,
    pub join_style: Join,
    /// a pen's: miter_from_pen()
    pub miter_limit: f32,
    pub fill_rule: FillRule,
    /// strokeStyle: ShapePath.DashLine, and the pattern and offset in stroke widths.
    pub dashed: bool,
    pub dash_pattern: Vec<f32>,
    pub dash_offset: f32,
    /// fillGradient: drawn instead of fillColor when set.
    pub fill_gradient: Option<ShapeGradient>,
    steps: Vec<ItemId>,
    cache: PathCache,
}

impl Default for ShapePath {
    fn default() -> ShapePath {
        ShapePath {
            start_x: 0.0,
            start_y: 0.0,
            fill_color: Color::rgba(255, 255, 255, 255),
            stroke_color: Color::rgba(255, 255, 255, 255),
            stroke_width: 1.0,
            cap_style: Cap::Flat,
            join_style: Join::Miter,
            miter_limit: 2.0,
            fill_rule: FillRule::OddEven,
            dashed: false,
            dash_pattern: vec![4.0, 2.0],
            dash_offset: 0.0,
            fill_gradient: None,
            steps: Vec::new(),
            cache: PathCache::default(),
        }
    }
}

impl ShapePath {
    /// Its elements, in the order written.
    pub fn steps(&self) -> &[ItemId] {
        &self.steps
    }
}

/// What was worked out from a ShapePath, kept until what it was made from changes.
/// Compared field by field rather than through a dirty flag, because a binding writes
/// straight into the step.
#[derive(Clone, Debug, Default)]
struct PathCache {
    built: Vec<PathStep>,
    path: Path,
    /// 0: never built
    built_scale: f32,
    built_start_x: f32,
    built_start_y: f32,
    /// bumped on each rebuild
    built_gen: u32,
    split: Path,
    split_gen: u32,
    split_rule: Option<FillRule>,
    split_used: bool,
    dash: Path,
    dash_gen: u32,
    /// bumped on each re-dash
    dash_rev: u32,
    dash_pat_built: Vec<f32>,
    dash_off_built: f32,
    dash_w_built: f32,
    mesh: Mesh,
}

/// What the fill and the stroke tessellated to, kept between frames.
#[derive(Clone, Debug, Default)]
struct Mesh {
    rec: DrawRecording,
    /// drew what a recording cannot carry
    disabled: bool,
    /// what `rec` was made from; None: nothing kept
    key: Option<MeshKey>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MeshKey {
    generation: u32,
    fill: u32,
    stroke: u32,
    dash_gen: u32,
    width: f32,
    miter: f32,
    opacity: f32,
    fringe: f32,
    cap: Cap,
    join: Join,
    rule: FillRule,
    dashed: bool,
}

/// The dashed runs of `p`. The pattern and offset are in stroke widths; a hairline (0)
/// counts as one pixel wide, as the reference has it.
fn shape_path_dash(pattern: &[f32], stroke_width: f32, dash_offset: f32, p: &Path, out: &mut Path) {
    let w = if stroke_width > 0.0 { stroke_width } else { 1.0 };
    let mut pat: Vec<f32> = pattern.iter().take(63).map(|v| v * w).collect();
    if pat.is_empty() {
        // An empty pattern is a solid line.
        out.clone_from(p);
        return;
    }
    // An odd one is made even with a gap of one width, as setDashPattern does, rather
    // than repeated twice over as the canvas's setLineDash() is.
    if pat.len() & 1 != 0 {
        pat.push(w);
    }
    dash_path(p, &pat, dash_offset * w, out);
}

impl PathCache {
    /// What the fill is drawn from: the flattened path, or -- when its contours cross -- the
    /// outline split_crossings() made of it. The rule is then OddEven.
    fn fill_outline(&mut self, fill_rule: FillRule) -> (&Path, FillRule) {
        // Worked out once per path: crossing contours are rare, and finding out that there
        // are none is most of the cost.
        if self.split_gen != self.built_gen || self.split_rule != Some(fill_rule) {
            self.split_gen = self.built_gen;
            self.split_rule = Some(fill_rule);
            self.split_used = split_crossings(&self.path, fill_rule, &mut self.split);
            if !self.split_used {
                self.split.clear();
            }
        }
        if self.split_used { (&self.split, FillRule::OddEven) } else { (&self.path, fill_rule) }
    }

    /// The dashed runs brought up to date with the path and the pattern.
    fn dash(&mut self, sp_pattern: &[f32], stroke_width: f32, dash_offset: f32) {
        if self.dash_gen != self.built_gen || self.dash_w_built != stroke_width || self.dash_off_built != dash_offset || self.dash_pat_built != sp_pattern {
            self.dash_gen = self.built_gen;
            self.dash_w_built = stroke_width;
            self.dash_off_built = dash_offset;
            self.dash_pat_built.clear();
            self.dash_pat_built.extend_from_slice(sp_pattern);
            shape_path_dash(sp_pattern, stroke_width, dash_offset, &self.path, &mut self.dash);
            // a new pattern or offset over the same path: the mesh too
            self.dash_rev = self.dash_rev.wrapping_add(1);
        }
    }
}

/// The fill and the stroke, in the Shape's own pixels (the caller has the translation to its
/// top-left pushed).
fn tessellate(dl: &mut DrawList, sp: &ShapePath, cache: &mut PathCache, stencil: bool) {
    // A gradient fill, when one is set, instead of the colour.
    if let Some(g) = &sp.fill_gradient {
        let (f, rule) = cache.fill_outline(sp.fill_rule);
        shape_gradient_fill(dl, g, f, rule);
    } else if sp.fill_color.opaque() && stencil {
        // By stencil and cover, the path as it is: the GPU sorts out crossings.
        fill_path_stencil(dl, &cache.path, sp.fill_color.u32(), sp.fill_rule);
    } else if sp.fill_color.opaque() {
        let (f, rule) = cache.fill_outline(sp.fill_rule);
        fill_path(dl, f, sp.fill_color.u32(), rule);
    }

    if sp.stroke_color.opaque() && sp.stroke_width > 0.0 {
        let s = StrokeStyle {
            width: sp.stroke_width, // a length: already in pixels
            cap: sp.cap_style,
            join: sp.join_style,
            miter_limit: miter_from_pen(sp.miter_limit),
            ..StrokeStyle::default()
        };
        let p = if sp.dashed {
            cache.dash(&sp.dash_pattern, sp.stroke_width, sp.dash_offset);
            &cache.dash
        } else {
            &cache.path
        };
        stroke_path(dl, p, sp.stroke_color.u32(), &s);
    }
}

fn paint_path(dl: &mut DrawList, sp: &ShapePath, cache: &mut PathCache, origin: Vec2, stencil: bool) {
    if cache.path.empty() {
        return;
    }
    dl.push_transform(&Mat2D::translate(origin.x, origin.y));

    // Kept as a recording while nothing it was made from moves: the path (its generation),
    // the colours, the stroke, the opacity in force and the width of a device pixel. Only
    // under a translation, which is all a recording carries; never a gradient fill, which is
    // a shader variant; nor a fill by stencil and cover, which is a layer.
    let can = !cache.mesh.disabled && sp.fill_gradient.is_none() && !(stencil && sp.fill_color.opaque()) && dl.transform_translation_only();
    if !can {
        tessellate(dl, sp, cache, stencil);
        dl.pop_transform();
        return;
    }
    let at = Vec2::new(dl.transform().tx, dl.transform().ty);
    if sp.dashed {
        cache.dash(&sp.dash_pattern, sp.stroke_width, sp.dash_offset); // brings the dash generation up to date
    }
    let key = MeshKey {
        generation: cache.built_gen,
        fill: sp.fill_color.u32(),
        stroke: sp.stroke_color.u32(),
        dash_gen: cache.dash_rev,
        width: sp.stroke_width,
        miter: sp.miter_limit,
        opacity: dl.opacity(),
        fringe: dl.fringe_px(),
        cap: sp.cap_style,
        join: sp.join_style,
        rule: sp.fill_rule,
        dashed: sp.dashed,
    };
    if cache.mesh.key != Some(key) {
        let mark = dl.record_begin();
        tessellate(dl, sp, cache, false);
        if !dl.record_end(&mark, at, &mut cache.mesh.rec) {
            cache.mesh.disabled = true;
            cache.mesh.key = None;
            tessellate(dl, sp, cache, false);
            dl.pop_transform();
            return;
        }
        cache.mesh.key = Some(key);
    }
    dl.replay(&cache.mesh.rec, at);
    dl.pop_transform();
}

// ---------------------------------------------------------------------------
// Shape, and the parts in the tree
// ---------------------------------------------------------------------------

/// A Shape: its children are the repeated ShapePaths, painted after `paths`.
#[derive(Clone, Debug)]
pub struct Shape {
    /// The ShapePaths written once, in order.
    paths: Vec<ItemId>,
    /// containsMode: Shape.FillContains: a tap on the box but outside every fill does not
    /// reach the handlers written inside the Shape.
    pub fill_contains: bool,
    /// preferredRendererType: Shape.CurveRenderer: every colour fill is drawn by stencil
    /// and cover.
    pub curve_renderer: bool,
    /// the scale the paths were last flattened at
    last_scale: f32,
}

impl Default for Shape {
    fn default() -> Shape {
        Shape { paths: Vec::new(), fill_contains: false, curve_renderer: false, last_scale: 1.0 }
    }
}

impl Shape {
    pub fn paths(&self) -> &[ItemId] {
        &self.paths
    }
}

/// What a [`Kind::ShapePart`] item is.
#[derive(Clone, Debug)]
pub enum Part {
    Path(Box<ShapePath>),
    Step(Box<PathStep>),
    Gradient(Box<GradientItem>),
}

impl Tree {
    /// A Shape. It has no natural size, so it fills what it is given.
    pub fn new_shape(&mut self) -> ItemId {
        let payload = ShapeId(self.shapes.insert(Shape::default()));
        let id = self.create(Kind::Shape(Container::default(), payload));
        if let Some(n) = self.get_mut(id) {
            n.w_mode = SizeMode::Fill;
            n.h_mode = SizeMode::Fill;
        }
        id
    }

    fn new_part(&mut self, part: Part) -> ItemId {
        let payload = PartId(self.parts.insert(part));
        self.create(Kind::ShapePart(payload))
    }

    /// A ShapePath, on no Shape yet: [`Tree::add_shape_path`] for one written once,
    /// [`Tree::add`] for a repeated block's.
    pub fn new_shape_path(&mut self) -> ItemId {
        let id = self.new_part(Part::Path(Box::default()));
        if let Some(n) = self.get_mut(id) {
            n.no_layout = true;
        }
        id
    }

    /// An element of a path, on no ShapePath yet ([`Tree::add_step`]).
    pub fn new_path_step(&mut self, kind: StepKind) -> ItemId {
        let id = self.new_part(Part::Step(Box::new(PathStep::new(kind))));
        if let Some(n) = self.get_mut(id) {
            n.no_layout = true;
        }
        id
    }

    /// A LinearGradient, RadialGradient or ConicalGradient item.
    pub fn new_gradient_item(&mut self, kind: GradientKind) -> ItemId {
        self.new_part(Part::Gradient(Box::new(GradientItem { kind, ..GradientItem::default() })))
    }

    pub fn add_shape_path(&mut self, shape: ItemId, path: ItemId) {
        let Some(s) = self.shape_id(shape) else { return };
        if self.shape_path(path).is_none() {
            return;
        }
        if let Some(s) = self.shapes.get_mut(s.0) {
            s.paths.push(path);
        }
        if let Some(n) = self.get_mut(path) {
            n.layout_owner = Some(shape);
        }
        self.repaint(shape);
    }

    /// A Shape's paths forgotten (a `for` of ShapePaths listing them again).
    pub fn clear_shape_paths(&mut self, shape: ItemId) {
        let Some(s) = self.shape_id(shape) else { return };
        if let Some(s) = self.shapes.get_mut(s.0) {
            s.paths.clear();
        }
        self.repaint(shape);
    }

    pub fn add_step(&mut self, path: ItemId, step: ItemId) {
        if self.path_step(step).is_none() {
            return;
        }
        let Some(sp) = self.shape_path_mut(path) else { return };
        sp.steps.push(step);
        if let Some(n) = self.get_mut(step) {
            n.layout_owner = Some(path);
        }
        self.repaint(path);
    }

    fn shape_id(&self, id: ItemId) -> Option<ShapeId> {
        match self.get(id)?.kind {
            Kind::Shape(_, s) => Some(s),
            _ => None,
        }
    }

    #[inline(always)]
    fn part(&self, id: ItemId) -> Option<&Part> {
        if <Part as rdil_core::used::Optional>::used().on() { self.part_made(id) } else { None }
    }

    fn part_made(&self, id: ItemId) -> Option<&Part> {
        match self.get(id)?.kind {
            Kind::ShapePart(p) => self.parts.get(p.0),
            _ => None,
        }
    }

    #[inline(always)]
    fn part_mut(&mut self, id: ItemId) -> Option<&mut Part> {
        if <Part as rdil_core::used::Optional>::used().on() { self.part_mut_made(id) } else { None }
    }

    fn part_mut_made(&mut self, id: ItemId) -> Option<&mut Part> {
        match self.get(id)?.kind {
            Kind::ShapePart(p) => self.parts.get_mut(p.0),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn shape(&self, id: ItemId) -> Option<&Shape> {
        if <Shape as rdil_core::used::Optional>::used().on() { self.shape_made(id) } else { None }
    }

    fn shape_made(&self, id: ItemId) -> Option<&Shape> {
        self.shapes.get(self.shape_id(id)?.0)
    }
    #[inline(always)]
    pub fn shape_mut(&mut self, id: ItemId) -> Option<&mut Shape> {
        if <Shape as rdil_core::used::Optional>::used().on() { self.shape_mut_made(id) } else { None }
    }

    fn shape_mut_made(&mut self, id: ItemId) -> Option<&mut Shape> {
        let s = self.shape_id(id)?;
        self.shapes.get_mut(s.0)
    }
    pub fn shape_path(&self, id: ItemId) -> Option<&ShapePath> {
        match self.part(id)? {
            Part::Path(p) => Some(p),
            _ => None,
        }
    }
    /// To write its fields; the write is followed by `repaint(id)`.
    pub fn shape_path_mut(&mut self, id: ItemId) -> Option<&mut ShapePath> {
        match self.part_mut(id)? {
            Part::Path(p) => Some(p),
            _ => None,
        }
    }
    pub fn path_step(&self, id: ItemId) -> Option<&PathStep> {
        match self.part(id)? {
            Part::Step(s) => Some(s),
            _ => None,
        }
    }
    /// To write its fields; the write is followed by `repaint(id)`.
    pub fn path_step_mut(&mut self, id: ItemId) -> Option<&mut PathStep> {
        match self.part_mut(id)? {
            Part::Step(s) => Some(s),
            _ => None,
        }
    }
    pub fn gradient_item(&self, id: ItemId) -> Option<&GradientItem> {
        match self.part(id)? {
            Part::Gradient(g) => Some(g),
            _ => None,
        }
    }
    pub fn gradient_item_mut(&mut self, id: ItemId) -> Option<&mut GradientItem> {
        match self.part_mut(id)? {
            Part::Gradient(g) => Some(g),
            _ => None,
        }
    }

    /// Rebuilds the ShapePath's flattened path if anything it was built from has changed.
    /// `scale` is device pixels per dp. The points are in the Shape's own pixels, its
    /// top-left at (0, 0): the Shape draws them under a translation, so moving it rebuilds
    /// nothing.
    pub fn flatten_shape_path(&mut self, id: ItemId, scale: f32) -> Option<&Path> {
        // A ShapePath is never laid out, so what a handler wrote on it or on its elements
        // is brought to the frame's scale here, where it is about to be read.
        self.rescale_if_written(id, scale);
        let count = self.shape_path(id)?.steps.len();
        for i in 0..count {
            let Some(&step) = self.shape_path(id).and_then(|sp| sp.steps.get(i)) else { break };
            self.rescale_if_written(step, scale);
        }

        let mut cache = std::mem::take(&mut self.shape_path_mut(id)?.cache);
        self.build_path(id, scale, &mut cache);
        let sp = self.shape_path_mut(id)?;
        sp.cache = cache;
        Some(&sp.cache.path)
    }

    pub(crate) fn rescale_if_written(&mut self, id: ItemId, scale: f32) {
        if self.get(id).is_some_and(|n| n.wrote_px) {
            self.rescale_wrote_px(id, scale);
        }
    }

    fn build_path(&self, id: ItemId, scale: f32, cache: &mut PathCache) {
        let Some(sp) = self.shape_path(id) else { return };
        let steps = || sp.steps.iter().filter_map(|&s| self.path_step(s));
        // Every coordinate already arrives in device pixels. `scale` is still wanted for
        // the numbers inside an SVG string, which are text and went through nothing.
        if cache.built_gen != 0
            && cache.built_scale == scale
            && cache.built_start_x == sp.start_x
            && cache.built_start_y == sp.start_y
            && cache.built.len() == sp.steps.len()
            && steps().eq(cache.built.iter())
        {
            return;
        }

        cache.built.clear();
        cache.built.extend(steps().cloned());
        cache.built_scale = scale;
        cache.built_start_x = sp.start_x;
        cache.built_start_y = sp.start_y;

        let path = &mut cache.path;
        path.clear();
        // A quarter of a device pixel: under what anyone can see, and it keeps the segment
        // counts down on a dense screen.
        path.set_tolerance(0.25);
        path.move_to(Vec2::new(sp.start_x, sp.start_y));
        for (i, s) in cache.built.iter().enumerate() {
            add_path_step(path, s, scale, Vec2::default(), cache.built.get(i + 1));
        }
        cache.built_gen = cache.built_gen.wrapping_add(1).max(1);

        // A path whose last point is where it started is a closed one, whatever else it
        // says: it is drawn that way and so does everything else.
        for ci in 0..path.contour_count() {
            let p = path.contour(ci);
            let n = p.len();
            if n >= 3 && (p[0].x - p[n - 1].x).abs() < 0.01 && (p[0].y - p[n - 1].y).abs() < 0.01 {
                path.close_contour(ci);
            }
        }
    }

    fn paint_shape_path(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList, origin: Vec2, stencil: bool) {
        if self.flatten_shape_path(id, c.scale).is_none() {
            return;
        }
        let Some(sp) = self.shape_path_mut(id) else { return };
        let mut cache = std::mem::take(&mut sp.cache);
        paint_path(dl, sp, &mut cache, origin, stencil);
        sp.cache = cache;
    }

    pub(crate) fn shape_paint(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        let frame = self.frame(id);
        let Some(s) = self.shape_mut(id) else { return };
        s.last_scale = c.scale;
        let (stencil, written) = (s.curve_renderer, s.paths.len());
        let origin = Vec2::new(frame.x, frame.y);
        for i in 0..written {
            let Some(&p) = self.shape(id).and_then(|s| s.paths.get(i)) else { break };
            self.paint_shape_path(p, c, dl, origin, stencil);
        }
        // The repeated ones, which a block put among the children.
        let mut i = 0;
        while let Some(k) = self.child_at(id, i) {
            i += 1;
            if self.get(k).is_some_and(|n| n.visible) {
                self.paint_shape_path(k, c, dl, origin, stencil);
            }
        }
    }

    /// A ShapePath and an element paint nothing of their own.
    pub(crate) fn shape_part_paint(&mut self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        let frame = self.frame(id);
        if let Some(g) = self.gradient_item(id) {
            gradient_item_paint(g, frame, c, dl);
        }
    }

    /// containsMode: whether `p` is on the Shape's box but outside every ShapePath's fill, so
    /// that the handlers written inside it do not hear of it.
    pub(crate) fn shape_misses(&self, id: ItemId, p: Vec2) -> bool {
        let Some(s) = self.shape(id) else { return false };
        let frame = self.frame(id);
        if !s.fill_contains || !frame.contains(p) {
            return false;
        }
        // The paths are in the Shape's own pixels, its top-left at (0, 0).
        let q = Vec2::new(p.x - frame.x, p.y - frame.y);
        // FillContains tests the fill whatever colour it is. Built here from the
        // elements as they are now: what was last drawn may be a write behind.
        let inside = |sp_id: ItemId| {
            let Some(sp) = self.shape_path(sp_id) else { return false };
            let mut cache = PathCache::default();
            self.build_path(sp_id, s.last_scale, &mut cache);
            path_fill_contains(&cache.path, q, sp.fill_rule)
        };
        let written = s.paths.iter().any(|&sp| inside(sp));
        let repeated = || self.get(id).is_some_and(|n| n.kids().iter().any(|&k| self.get(k).is_some_and(|n| n.visible) && inside(k)));
        !(written || repeated())
    }

    /// An item going away: its payload, and its place in the list that names it.
    pub(crate) fn shape_forget(&mut self, id: ItemId) {
        let Some(n) = self.get(id) else { return };
        let owner = n.layout_owner;
        match n.kind {
            Kind::Shape(_, s) => {
                self.shapes.remove(s.0);
            }
            Kind::ShapePart(p) => {
                match (self.parts.remove(p.0), owner) {
                    (Some(Part::Path(_)), Some(o)) => {
                        if let Some(s) = self.shape_mut(o) {
                            rdil_core::vecmap::remove_all(&mut s.paths, id);
                            self.repaint(o);
                        }
                    }
                    (Some(Part::Step(_)), Some(o)) => {
                        if let Some(sp) = self.shape_path_mut(o) {
                            rdil_core::vecmap::remove_all(&mut sp.steps, id);
                            self.repaint(o);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(path: &Path, i: usize) -> Vec<(f32, f32)> {
        path.contour(i).iter().map(|p| (p.x, p.y)).collect()
    }

    fn step(kind: StepKind, x: f32, y: f32) -> PathStep {
        PathStep { x, y, ..PathStep::new(kind) }
    }

    #[test]
    fn lines_close_when_they_end_where_they_began() {
        let mut t = Tree::new();
        let shape = t.new_shape();
        let sp = t.new_shape_path();
        t.add_shape_path(shape, sp);
        for (x, y) in [(10.0, 0.0), (10.0, 10.0), (0.0, 0.0)] {
            let s = t.new_path_step(StepKind::Line);
            t.add_step(sp, s);
            let st = t.path_step_mut(s).unwrap();
            (st.x, st.y) = (x, y);
        }
        let p = t.flatten_shape_path(sp, 1.0).unwrap();
        assert_eq!(p.contour_count(), 1);
        assert!(p.contour_closed(0));
        assert_eq!(pts(p, 0), [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 0.0)]);
    }

    #[test]
    fn a_write_into_a_step_rebuilds_the_path() {
        let mut t = Tree::new();
        let sp = t.new_shape_path();
        let s = t.new_path_step(StepKind::Line);
        t.add_step(sp, s);
        t.path_step_mut(s).unwrap().x = 5.0;
        assert_eq!(t.flatten_shape_path(sp, 1.0).unwrap().current().x, 5.0);
        t.path_step_mut(s).unwrap().x = 7.0;
        assert_eq!(t.flatten_shape_path(sp, 1.0).unwrap().current().x, 7.0);
        t.destroy(s);
        assert!(t.shape_path(sp).unwrap().steps().is_empty());
    }

    #[test]
    fn svg_is_scaled_and_goes_on_from_where_a_closed_contour_began() {
        let mut out = Path::new();
        let s = PathStep { svg: "M 1 1 L 3 1 L 3 3 Z".into(), ..PathStep::new(StepKind::Svg) };
        add_path_step(&mut out, &s, 2.0, Vec2::default(), None);
        add_path_step(&mut out, &step(StepKind::Line, 20.0, 20.0), 2.0, Vec2::default(), None);
        assert_eq!(out.contour_count(), 2);
        assert_eq!(pts(&out, 0), [(2.0, 2.0), (6.0, 2.0), (6.0, 6.0)]);
        assert_eq!(pts(&out, 1), [(2.0, 2.0), (20.0, 20.0)]);
    }

    #[test]
    fn a_square_path_rectangle_leaves_the_point_where_it_began() {
        let mut out = Path::new();
        let s = PathStep { width: 10.0, height: 4.0, ..step(StepKind::Rectangle, 1.0, 2.0) };
        add_path_step(&mut out, &s, 1.0, Vec2::default(), None);
        assert_eq!(pts(&out, 0), [(1.0, 2.0), (11.0, 2.0), (11.0, 6.0), (1.0, 6.0), (1.0, 2.0)]);
        assert!(out.contour_closed(0));
        assert_eq!((out.current().x, out.current().y), (1.0, 2.0));
    }

    #[test]
    fn an_angle_arc_of_more_than_a_turn_ends_where_it_began() {
        let mut out = Path::new();
        let s = PathStep { radius_x: 10.0, radius_y: 10.0, sweep_angle: 400.0, ..PathStep::new(StepKind::AngleArc) };
        add_path_step(&mut out, &s, 1.0, Vec2::default(), None);
        let end = out.current();
        assert!((end.x - 10.0).abs() < 0.01 && end.y.abs() < 0.01, "{end:?}");
    }

    #[test]
    fn an_odd_dash_pattern_gains_a_gap_of_one_width() {
        let mut line = Path::new();
        line.move_to(Vec2::new(0.0, 0.0));
        line.line_to(Vec2::new(16.0, 0.0));
        let mut out = Path::new();
        // [3] at width 2: 6 on, 2 off
        shape_path_dash(&[3.0], 2.0, 0.0, &line, &mut out);
        assert_eq!(out.contour_count(), 2);
        assert_eq!(pts(&out, 0), [(0.0, 0.0), (6.0, 0.0)]);
        assert_eq!(pts(&out, 1), [(8.0, 0.0), (14.0, 0.0)]);
        // an empty one is a solid line
        shape_path_dash(&[], 2.0, 0.0, &line, &mut out);
        assert_eq!(pts(&out, 0), [(0.0, 0.0), (16.0, 0.0)]);
    }

    #[test]
    fn fill_contains_asks_the_fill_not_the_box() {
        let mut t = Tree::new();
        let shape = t.new_shape();
        t.get_mut(shape).unwrap().frame = Rect::new(100.0, 100.0, 20.0, 20.0);
        t.shape_mut(shape).unwrap().fill_contains = true;
        let sp = t.new_shape_path();
        t.add_shape_path(shape, sp);
        let s = t.new_path_step(StepKind::Rectangle);
        t.add_step(sp, s);
        let st = t.path_step_mut(s).unwrap();
        (st.width, st.height) = (10.0, 10.0);
        assert!(!t.shape_misses(shape, Vec2::new(105.0, 105.0)));
        assert!(t.shape_misses(shape, Vec2::new(115.0, 115.0)));
        assert!(!t.shape_misses(shape, Vec2::new(0.0, 0.0))); // off the box: not this question
    }
}
