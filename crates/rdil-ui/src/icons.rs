//! Vector icons (dil_vicon.h / .cpp): an SVG the compiler turned into static data, drawn
//! at the size it is shown at with the machinery a Shape uses.
//!
//! The data is what rdilc writes. The app hands its icons to the context when it starts
//! ([`register`], D39); an Image whose source names one draws it with [`paint_icon`],
//! keeping [`Built`] between frames.

use crate::item::Tree;
use crate::values::{Rect, Vec2};
use rdil_render::draw::{ClipRect, DrawList, EffectParams, LayerKey, Mat2D};
use rdil_render::path::{Cap, FillRule, Join, Path, StrokeStyle, fill_path, split_crossings, stroke_path};

/// The operations of a compiled path. A point is two floats in `pts`, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorOp {
    /// one point
    Move,
    /// one point
    Line,
    /// two controls, then the end
    Cubic,
    Close,
}

/// One shape of an icon.
#[derive(Debug)]
pub struct VectorPath {
    pub ops: &'static [VectorOp],
    pub pts: &'static [f32],
    /// 0xAABBGGRR; alpha 0 is not filled
    pub fill: u32,
    /// likewise
    pub stroke: u32,
    /// in the icon's units
    pub stroke_width: f32,
    pub miter_limit: f32,
    pub cap: Cap,
    pub join: Join,
    pub even_odd: bool,
}

/// A whole icon.
#[derive(Debug)]
pub struct VectorIcon {
    /// the path it was compiled from: what a source is looked up by
    pub name: &'static str,
    /// the viewBox
    pub vb_x: f32,
    pub vb_y: f32,
    pub vb_w: f32,
    pub vb_h: f32,
    /// its size in dp when nothing else says
    pub width: f32,
    pub height: f32,
    pub paths: &'static [VectorPath],
}

rdil_core::optional!(VectorIcon);

/// Makes `icons` findable by name from this context's Images. One registered twice is
/// kept once.
pub fn register(cx: &mut crate::Cx, icons: &[&'static VectorIcon]) {
    <VectorIcon as rdil_core::used::Optional>::used().set();
    // Kept by name, a new one after those of its name (so the first registered is still
    // the one found): every Image whose source is a name or a path asks, and a comparison
    // with each icon registered was hundreds a file thumbnail (review 2026-12-11 A10).
    for &icon in icons {
        if !cx.tree.icons.iter().any(|&i| std::ptr::eq(i, icon)) {
            let at = cx.tree.icons.partition_point(|i| i.name <= icon.name);
            cx.tree.icons.insert(at, icon);
        }
    }
}

#[inline(always)]
pub fn find_vector_icon(icons: &[&'static VectorIcon], name: &str) -> Option<&'static VectorIcon> {
    if <VectorIcon as rdil_core::used::Optional>::used().on() { find_vector_icon_made(icons, name) } else { None }
}

fn find_vector_icon_made(icons: &[&'static VectorIcon], name: &str) -> Option<&'static VectorIcon> {
    // `icons` is in name order (register()): the first of that name.
    let at = icons.partition_point(|i| i.name < name);
    icons.get(at).copied().filter(|i| i.name == name)
}

/// One shape of an icon, built.
#[derive(Clone, Default)]
struct Shape {
    path: Path,
    /// a path whose contours cross: the outline made of it, filled odd-even
    split: Option<Path>,
}

/// An icon's paths at one size, at its own top-left: an icon that moves keeps them.
#[derive(Clone, Default)]
pub struct Built {
    icon: Option<&'static VectorIcon>,
    w: f32,
    h: f32,
    mirror: bool,
    shapes: Vec<Shape>,
}

impl std::fmt::Debug for Built {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Built").field("icon", &self.icon.map(|i| i.name)).field("w", &self.w).field("h", &self.h).finish_non_exhaustive()
    }
}

impl Built {
    /// Builds it again if the icon, the size or the mirroring is not what it holds.
    fn make(&mut self, icon: &'static VectorIcon, w: f32, h: f32, mirror: bool) {
        if self.icon.is_some_and(|i| std::ptr::eq(i, icon)) && self.mirror == mirror && self.w == w && self.h == h {
            return;
        }
        (self.icon, self.w, self.h, self.mirror) = (Some(icon), w, h, mirror);
        let sx = if icon.vb_w > 0.0 { w / icon.vb_w } else { 1.0 };
        let sy = if icon.vb_h > 0.0 { h / icon.vb_h } else { 1.0 };
        self.shapes = icon
            .paths
            .iter()
            .map(|vp| {
                let mut p = Path::default();
                let mut points = vp.pts.as_chunks::<2>().0.iter().map(|q| {
                    let x = (q[0] - icon.vb_x) * sx;
                    Vec2::new(if mirror { w - x } else { x }, (q[1] - icon.vb_y) * sy)
                });
                let mut at = || points.next().unwrap_or(Vec2::new(0.0, 0.0));
                for op in vp.ops {
                    match op {
                        VectorOp::Move => p.move_to(at()),
                        VectorOp::Line => p.line_to(at()),
                        VectorOp::Cubic => {
                            let (a, b, end) = (at(), at(), at());
                            p.cubic_to(a, b, end);
                        }
                        VectorOp::Close => p.close(),
                    }
                }
                // fill_path() works the rule out between whole contours, which is wrong
                // once they cross: split as a Shape does it, once per build
                let mut split = Path::default();
                let rule = if vp.even_odd { FillRule::OddEven } else { FillRule::Winding };
                let split = ((vp.fill >> 24) != 0 && !p.empty() && split_crossings(&p, rule, &mut split)).then_some(split);
                Shape { path: p, split }
            })
            .collect();
    }
}

/// A tint replaces the colour but keeps how opaque the shape was drawn.
fn tinted(own: u32, tint: u32) -> u32 {
    if tint == 0 {
        return own;
    }
    let a = ((own >> 24) * (tint >> 24) + 127) / 255;
    (tint & 0x00FF_FFFF) | (a << 24)
}

/// Draws `icon` with its viewBox on `full` (px), mirrored left to right when `mirror`.
/// `tint` replaces the icon's own colours, 0 keeps them.
#[inline(always)]
pub fn paint_icon(tree: &Tree, dl: &mut DrawList, icon: &'static VectorIcon, full: Rect, mirror: bool, tint: u32, built: &mut Built) {
    if <VectorIcon as rdil_core::used::Optional>::used().on() {
        paint_icon_made(tree, dl, icon, full, mirror, tint, built)
    }
}

fn paint_icon_made(tree: &Tree, dl: &mut DrawList, icon: &'static VectorIcon, full: Rect, mirror: bool, mut tint: u32, built: &mut Built) {
    if full.w <= 0.0 || full.h <= 0.0 {
        return;
    }
    built.make(icon, full.w, full.h, mirror);
    // a stroke's width is a length in the icon's units
    let k = if icon.vb_w > 0.0 { full.w / icon.vb_w } else { 1.0 };

    // Drawn translucent, the icon is faded as one picture: opaque into a layer, and the
    // layer drawn back once. Straight on, every place two strokes cross was faded twice.
    let tint_a = if tint != 0 { (tint >> 24) as f32 / 255.0 } else { 1.0 };
    let mut pass = None;
    if dl.opacity() * tint_a < 0.999 {
        let reach = icon.paths.iter().fold(1.0f32, |r, p| r.max(p.stroke_width * k * 0.5 + 1.0));
        let around = ClipRect::new(full.x - reach, full.y - reach, full.x + full.w + reach, full.y + full.h + reach);
        let b = tree.fit_paint_layer_box(dl, around);
        pass = Some(dl.begin_layer(b, 0, 0, false, false, LayerKey::NONE));
        if tint != 0 {
            tint |= 0xFF00_0000;
        }
    }

    dl.push_transform(&Mat2D::translate(full.x, full.y));
    for (vp, s) in icon.paths.iter().zip(&built.shapes) {
        if s.path.empty() {
            continue;
        }
        if (vp.fill >> 24) != 0 {
            let colour = tinted(vp.fill, tint);
            match &s.split {
                Some(split) => fill_path(dl, split, colour, FillRule::OddEven),
                None => fill_path(dl, &s.path, colour, if vp.even_odd { FillRule::OddEven } else { FillRule::Winding }),
            }
        }
        if (vp.stroke >> 24) != 0 && vp.stroke_width > 0.0 {
            let style = StrokeStyle { width: vp.stroke_width * k, cap: vp.cap, join: vp.join, miter_limit: vp.miter_limit, ..StrokeStyle::default() };
            stroke_path(dl, &s.path, tinted(vp.stroke, tint), &style);
        }
    }
    dl.pop_transform();

    if let Some(pass) = pass {
        dl.end_layer(pass, &EffectParams::default(), tint_a, None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static ICON: VectorIcon = VectorIcon {
        name: "a.svg",
        vb_x: 0.0,
        vb_y: 0.0,
        vb_w: 10.0,
        vb_h: 10.0,
        width: 10.0,
        height: 10.0,
        paths: &[VectorPath {
            ops: &[VectorOp::Move, VectorOp::Line, VectorOp::Cubic, VectorOp::Close],
            pts: &[0.0, 0.0, 10.0, 0.0, 10.0, 5.0, 5.0, 10.0, 0.0, 10.0],
            fill: 0xFF00_0000,
            stroke: 0,
            stroke_width: 0.0,
            miter_limit: 4.0,
            cap: Cap::Flat,
            join: Join::Miter,
            even_odd: false,
        }],
    };

    #[test]
    fn built_once_per_size_and_found_by_name() {
        <VectorIcon as rdil_core::used::Optional>::used().set(); // (register() does)
        assert!(find_vector_icon(&[&ICON], "a.svg").is_some());
        assert!(find_vector_icon(&[&ICON], "b.svg").is_none());
        let mut b = Built::default();
        b.make(&ICON, 20.0, 20.0, false);
        assert_eq!(b.shapes.len(), 1);
        assert!(!b.shapes[0].path.empty() && b.shapes[0].split.is_none());
    }

    #[test]
    fn a_tint_keeps_the_shapes_opacity() {
        assert_eq!(tinted(0x8011_2233, 0), 0x8011_2233);
        assert_eq!(tinted(0x8011_2233, 0xFF44_5566), 0x8044_5566);
    }
}
