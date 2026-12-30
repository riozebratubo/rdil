//! Painting (dil.cpp): an item's render -- opacity, its transform, then what its kind
//! paints -- a Panel's box, the children in z order, and the paint caches.
//!
//! **Paint caches (P1).** Any subtree, not only a static one, is drawn from a recording
//! while what it draws has not changed. "Has not changed" is the item's paint stamp: every
//! write generated code makes to a property that is drawn calls `repaint` on the element,
//! and so do `relayout`, `rearrange` and a move inside what holds an item. Each walks to
//! the root, stamping as it goes, so a recording made at one stamp of its item holds while
//! the stamp does -- together with what the whole frame draws it under: the scale, the
//! opacity, the fonts and the atlas, its size and direction.
//!
//! What no generated write can see -- an editor's caret blinking, a picture landing -- its
//! item answers through `paint_sig`, and a recording keeps the signature of every such
//! item it holds ("watchers"). A watched item that has gone is one whose id no longer
//! answers, so a recording never asks an item that is not there.
//!
//! The compiler still marks the static subtrees, which start with a cache
//! ([`Tree::set_static_paint`]); any other container gets one once it has drawn the same
//! twice running, and lets go of it the first time it no longer holds. Recordings are
//! capped in size and in total. P2: a valid recording wholly outside the clip is not even
//! copied. The check ([`Tree::set_paint_check`]) paints every replay afresh as well and
//! compares: what a missing mark looks like.
//!
//! DIL keeps this state for the process; here it is the tree's, as the items are.
//!
//! Left for the stages that bring them: layers, effects and the box shadow (R7e),
//! perspective (R7e), fast frames (R7c), hit-testing (R7b).

use crate::input::Dispatch;
use crate::Cx;
use crate::container::Panel;
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Ctx, Rect, TransformOrigin, Vec2};
use rdil_render::draw::{ClipRect, Corners, DrawList, DrawRecording, DrawVert, Flush, Gradient, GradientStop, Mat2D, Run, Variant, sort_stops};
use rdil_render::font;

/// Matrix4x4, row by row. Only its affine part is drawn until perspective is here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix4x4 {
    pub m: [[f32; 4]; 4],
}

impl Default for Matrix4x4 {
    fn default() -> Matrix4x4 {
        Matrix4x4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] }
    }
}

/// One entry of `transform: [ ... ]`. Lengths are px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransformStep {
    /// Clockwise degrees about (ox, oy) from the item's corner, round `axis`. About z,
    /// the plane's own turn; any other axis is a turn out of the plane (perspective).
    Rotation { ox: f32, oy: f32, angle: f32, axis: [f32; 3] },
    Scale { ox: f32, oy: f32, sx: f32, sy: f32 },
    Translate { dx: f32, dy: f32 },
    Matrix4x4(Matrix4x4),
}

impl TransformStep {
    /// Changes nothing as it stands: a turn of 0 about any axis, a scale of 1, a move of
    /// 0, the identity matrix. An item whose every step is one is not drawn under a
    /// transform at all.
    pub fn identity(&self) -> bool {
        match *self {
            TransformStep::Rotation { angle, .. } => angle == 0.0,
            TransformStep::Scale { sx, sy, .. } => sx == 1.0 && sy == 1.0,
            TransformStep::Translate { dx, dy } => dx == 0.0 && dy == 0.0,
            TransformStep::Matrix4x4(m) => m == Matrix4x4::default(),
        }
    }
}

/// One colour at one place along a gradient: GradientStop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GradientStopDef {
    pub at: f32,
    pub color: crate::values::Color,
}

/// `gradient: Gradient { ... }`. `angle` is degrees clockwise from top-to-bottom, so 0
/// runs down, 90 runs to the right and 180 runs up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GradientDef {
    pub stops: Vec<GradientStopDef>,
    pub angle: f32,
}

impl GradientDef {
    /// The most a gradient may have: what keeps painting one from allocating.
    pub const MAX_STOPS: usize = 16;
}

/// A subtree's recording and what it was made from.
#[derive(Clone, Debug)]
pub struct PaintCache {
    rec: DrawRecording,
    /// the static key, with dynamic caching off
    key: Vec<f32>,
    valid: bool,
    /// painted something a recording cannot carry
    disabled: bool,
    /// ...and when to try recording again (the frame serial). Each refusal in a row waits
    /// twice as long.
    retry_at: u64,
    refusals: u8,
    // the item's paint stamp then, and what the whole frame drew it under
    stamp: u32,
    epoch: u32,
    font_gen: u32,
    atlas: u32,
    gfx: i32,
    scale: f32,
    px: f32,
    opacity: f32,
    w: f32,
    h: f32,
    /// the sub-pixel phase it was drawn at
    fx: f32,
    fy: f32,
    mirrored: bool,
    /// Items under it whose drawing has state of their own, each with its signature when
    /// recorded.
    watch: Vec<(ItemId, u64)>,
    /// The recording's extent relative to the item's corner, for culling (P2).
    bounds: ClipRect,
}

impl Default for PaintCache {
    fn default() -> PaintCache {
        PaintCache { rec: DrawRecording::default(), key: Vec::new(), valid: false, disabled: false, retry_at: 0, refusals: 0, stamp: 0, epoch: 0, font_gen: 0, atlas: 0, gfx: 0, scale: 0.0, px: 0.0, opacity: 0.0, w: 0.0, h: 0.0, fx: -1.0, fy: -1.0, mirrored: false, watch: Vec::new(), bounds: ClipRect::default() }
    }
}

/// Counted since the tree was made: subtrees drawn from a recording, and recordings made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintCacheCounters {
    pub replayed: u64,
    pub recorded: u64,
    /// replays skipped: wholly outside the clip (P2)
    pub culled: u64,
    /// Why recordings were made again: the item's stamp moved, what the frame draws it
    /// under changed, or a watched item's drawing state moved; and how often everything
    /// was thrown out at once.
    pub miss_stamp: u64,
    pub miss_context: u64,
    pub miss_watch: u64,
    pub epochs: u64,
    /// held by every recording now
    pub bytes: usize,
    /// the most watched-item entries one recording has kept
    pub watch_max: usize,
}

/// A replay that differed from painting afresh: a mark something should have made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaintMismatch {
    pub item: ItemId,
    pub vtx_cached: usize,
    pub vtx_fresh: usize,
}

/// The tree's paint-cache state (DIL's globals of dil.cpp).
#[derive(Debug)]
pub(crate) struct PaintState {
    epoch: u32,
    counters: PaintCacheCounters,
    caching: bool,
    dynamic: bool,
    check: bool,
    bad: Vec<PaintMismatch>,
    /// The recordings being made right now, innermost last: what a watched item painted
    /// while they record is added to the innermost, and each one hands its list on to the
    /// next out when it ends.
    recording: Vec<Vec<(ItemId, u64)>>,
    /// the host's frame count: when a refused cache is tried again
    frame_serial: u64,
    volatile: u64,
    /// the check's scratch recording, and the static key's
    fresh: DrawRecording,
    key: Vec<f32>,
}

impl Default for PaintState {
    fn default() -> PaintState {
        PaintState { epoch: 0, counters: PaintCacheCounters::default(), caching: true, dynamic: true, check: false, bad: Vec::new(), recording: Vec::new(), frame_serial: 0, volatile: 0, fresh: DrawRecording::default(), key: Vec::new() }
    }
}

/// a bigger subtree is painted
const MAX_RECORDING_VERTS: usize = 32768;
/// bytes, every recording together
const BUDGET: usize = 64 << 20;

/// Which children a pass draws: those under the panel (z < 0), those over it, or all.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZPass {
    All,
    Below,
    Above,
}

/// What a `paint_sig` is built with.
pub fn paint_mix(mut h: u64, v: u64) -> u64 {
    h ^= v.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_add(h << 6).wrapping_add(h >> 2);
    h.wrapping_mul(0xBF58_476D_1CE4_E5B9)
}

fn origin_of(f: Rect, o: TransformOrigin) -> Vec2 {
    let (mut x, mut y) = (f.x, f.y);
    match o {
        TransformOrigin::TopLeft => {}
        TransformOrigin::Top => x += f.w * 0.5,
        TransformOrigin::TopRight => x += f.w,
        TransformOrigin::Left => y += f.h * 0.5,
        TransformOrigin::Center => {
            x += f.w * 0.5;
            y += f.h * 0.5;
        }
        TransformOrigin::Right => {
            x += f.w;
            y += f.h * 0.5;
        }
        TransformOrigin::BottomLeft => y += f.h,
        TransformOrigin::Bottom => {
            x += f.w * 0.5;
            y += f.h;
        }
        TransformOrigin::BottomRight => {
            x += f.w;
            y += f.h;
        }
    }
    Vec2::new(x, y)
}

fn clip_of(r: Rect) -> ClipRect {
    ClipRect { x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h }
}

/// A small rounded rectangle -- a CheckBox's box, a Switch's thumb, a PageIndicator's dot
/// -- on whole device pixels: its size rounded and its middle kept, under a plain
/// translation. At 125% an 18 dp box is 22.5 px with a 2.5 px border, and its edges fell
/// between pixels, anti-aliased one way on one box and the other way on the next. Large
/// ones are left as they are, as they move by fractions; so is anything scaled or turned.
fn snap_panel(c: &Ctx, dl: &DrawList, bx: &mut Rect, r: &mut Corners) -> bool {
    let m = dl.transform();
    if !r.any() || m.a != 1.0 || m.d != 1.0 || m.b != 0.0 || m.c != 0.0 {
        return false;
    }
    let most = 48.0 * if c.scale > 0.0 { c.scale } else { 1.0 };
    if bx.w > most && bx.h > most {
        return false;
    }
    let (w, h) = (bx.w.round().max(1.0), bx.h.round().max(1.0));
    let x = (bx.x + m.tx + (bx.w - w) * 0.5).round() - m.tx;
    let y = (bx.y + m.ty + (bx.h - h) * 0.5).round() - m.ty;
    if x == bx.x && y == bx.y && w == bx.w && h == bx.h {
        return false;
    }
    // the corners grow or shrink with the box: a circle stays one
    let k = w.min(h) / bx.w.min(bx.h);
    *r = Corners::new(r.tl * k, r.tr * k, r.br * k, r.bl * k);
    *bx = Rect { x, y, w, h };
    true
}

fn z_of(z: f32) -> f32 {
    if z.is_nan() { 0.0 } else { z } // NaN: as if unwritten
}

pub(crate) fn extent(r: &DrawRecording) -> ClipRect {
    if cfg!(feature = "soft") {
        return extent_items(r);
    }
    let Some(first) = r.vtx.first() else { return ClipRect::default() };
    let mut b = ClipRect { x0: first.pos.x, y0: first.pos.y, x1: first.pos.x, y1: first.pos.y };
    for v in &r.vtx {
        b.x0 = if v.pos.x < b.x0 { v.pos.x } else { b.x0 };
        b.y0 = if v.pos.y < b.y0 { v.pos.y } else { b.y0 };
        b.x1 = if v.pos.x > b.x1 { v.pos.x } else { b.x1 };
        b.y1 = if v.pos.y > b.y1 { v.pos.y } else { b.y1 };
    }
    b
}

/// The software renderer's recording holds items, each with a box of its own, and
/// vertices only for what is still a mesh: measured by its vertices alone it is empty,
/// and what holds it is culled as off the screen.
fn extent_items(r: &DrawRecording) -> ClipRect {
    let mut b: Option<ClipRect> = None;
    let mut add = |x0: f32, y0: f32, x1: f32, y1: f32| {
        b = Some(match b {
            None => ClipRect { x0, y0, x1, y1 },
            Some(o) => ClipRect { x0: if x0 < o.x0 { x0 } else { o.x0 }, y0: if y0 < o.y0 { y0 } else { o.y0 }, x1: if x1 > o.x1 { x1 } else { o.x1 }, y1: if y1 > o.y1 { y1 } else { o.y1 } },
        });
    };
    for v in &r.vtx {
        add(v.pos.x, v.pos.y, v.pos.x, v.pos.y);
    }
    for s in &r.rects {
        add(s.x0, s.y0, s.x1, s.y1);
    }
    for q in &r.quads {
        add(q.x0, q.y0, q.x1, q.y1);
    }
    for s in &r.shapes {
        add(s.x0, s.y0, s.x1, s.y1);
    }
    b.unwrap_or_default()
}

/// Item for item, positions to a 256th of a pixel as the vertices' are.
fn same_items(a: &DrawRecording, b: &DrawRecording) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() <= 1.0 / 256.0;
    a.rects.len() == b.rects.len()
        && a.quads.len() == b.quads.len()
        && a.shapes.len() == b.shapes.len()
        && a.points.len() == b.points.len()
        && a.brushes.len() == b.brushes.len()
        && a.stops == b.stops
        && a.rects.iter().zip(&b.rects).all(|(x, y)| near(x.x0, y.x0) && near(x.y0, y.y0) && near(x.x1, y.x1) && near(x.y1, y.y1) && x.col == y.col)
        && a.quads.iter().zip(&b.quads).all(|(x, y)| near(x.x0, y.x0) && near(x.y0, y.y0) && near(x.x1, y.x1) && near(x.y1, y.y1) && x.u0 == y.u0 && x.v0 == y.v0 && x.u1 == y.u1 && x.v1 == y.v1 && x.col == y.col)
        && a.shapes.iter().zip(&b.shapes).all(|(x, y)| {
            x.kind == y.kind && x.even_odd == y.even_odd && x.col == y.col && (x.brush < 0) == (y.brush < 0) && near(x.x0, y.x0) && near(x.y0, y.y0) && near(x.x1, y.x1) && near(x.y1, y.y1) && x.r == y.r && x.border == y.border && x.border_col == y.border_col && x.count == y.count
        })
        && a.points.iter().zip(&b.points).all(|(x, y)| near(x.x, y.x) && near(x.y, y.y))
}

fn vert_differs(x: &DrawVert, y: &DrawVert) -> bool {
    // Positions to a 256th of a pixel: kept relative to a corner that moved by whole
    // pixels, a coordinate a few thousand pixels out rounds its last bits differently.
    (x.pos.x - y.pos.x).abs() > 1.0 / 256.0 || (x.pos.y - y.pos.y).abs() > 1.0 / 256.0 || x.uv.x != y.uv.x || x.uv.y != y.uv.y || x.col != y.col
}

fn same_recording(a: &DrawRecording, b: &DrawRecording) -> bool {
    if a.vtx.len() != b.vtx.len() || a.idx != b.idx {
        return false;
    }
    if a.vtx.iter().zip(&b.vtx).any(|(x, y)| vert_differs(x, y)) {
        return false;
    }
    if cfg!(feature = "soft") && !same_items(a, b) {
        return false;
    }
    // Run by run, but one run cut in two with nothing changing between the halves is the
    // same drawing: a subtree replayed from its own recording starts a run where painting
    // it went on in the one before. Compared as the runs are once neighbours of one state
    // are joined.
    let same_state = |x: &Run, y: &Run| x.kind == y.kind && x.own_clip == y.own_clip && x.tex == y.tex && x.sampler == y.sampler && x.blend == y.blend && (!x.own_clip || (x.clip.x0 == y.clip.x0 && x.clip.y0 == y.clip.y0 && x.clip.x1 == y.clip.x1 && x.clip.y1 == y.clip.y1));
    let joins = |x: &Run, y: &Run| x.variant == Variant::None && y.variant == Variant::None && same_state(x, y);
    // the next joined run of `runs` from `i`: its first run and its whole count
    let next = |runs: &[Run], i: &mut usize| -> Option<(Run, u32)> {
        let first = *runs.get(*i)?;
        let mut left = first.count;
        *i += 1;
        while *i < runs.len() && joins(&first, &runs[*i]) {
            left += runs[*i].count;
            *i += 1;
        }
        Some((first, left))
    };
    let (mut i, mut j) = (0usize, 0usize);
    loop {
        match (next(&a.runs, &mut i), next(&b.runs, &mut j)) {
            (Some((ra, la)), Some((rb, lb))) => {
                if la != lb || !same_state(&ra, &rb) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

impl Tree {
    // ---- transforms ----
    //
    // Paint-only: an item's frame is what layout gave it, and these turn, grow and fade
    // what comes out of it. The order, which is the matrix read left to right: the
    // transform list, then scale, then rotation, all about transformOrigin -- so rotation
    // acts on a point first and the list last.

    /// Whether anything turns, grows or moves what the item draws.
    pub fn transformed(&self, id: ItemId) -> bool {
        self.nodes.get(id.0).is_some_and(|n| n.rotation != 0.0 || n.scale != 1.0 || n.transform.as_deref().is_some_and(|t| t.iter().any(|s| !s.identity())))
    }

    /// The item's own transform: the `transform` list, then scale and rotation.
    pub fn local_transform(&self, id: ItemId) -> Mat2D {
        let mut m = Mat2D::default();
        let Some(n) = self.nodes.get(id.0) else { return m };
        let frame = n.frame;
        if let Some(steps) = n.transform.as_deref() {
            // The first entry acts on a point first, so each later one is applied on top:
            // The matrix is translate(x, y) * T[n-1] * ... * T[0], and
            // `transform: [Rotation{}, Translate{}]` turns the item and then moves it
            // along the parent's axes.
            for s in steps {
                match *s {
                    // about z only; turned out of the plane is perspective's
                    TransformStep::Rotation { ox, oy, angle, axis } => {
                        if axis[0] == 0.0 && axis[1] == 0.0 {
                            m = Mat2D::around(Vec2::new(frame.x + ox, frame.y + oy), &Mat2D::rotation(if axis[2] < 0.0 { -angle } else { angle })) * m;
                        }
                    }
                    TransformStep::Scale { ox, oy, sx, sy } => m = Mat2D::around(Vec2::new(frame.x + ox, frame.y + oy), &Mat2D::scaling(sx, sy)) * m,
                    TransformStep::Translate { dx, dy } => m = Mat2D::translate(dx, dy) * m,
                    TransformStep::Matrix4x4(q) => {
                        // its affine part
                        let a = Mat2D { a: q.m[0][0], c: q.m[0][1], tx: q.m[0][3], b: q.m[1][0], d: q.m[1][1], ty: q.m[1][3] };
                        m = Mat2D::translate(frame.x, frame.y) * a * Mat2D::translate(-frame.x, -frame.y) * m;
                    }
                }
            }
        }
        // (one product at a time, as DIL multiplies them: m * (S * R) rounds differently)
        if n.scale != 1.0 || n.rotation != 0.0 {
            let o = origin_of(frame, n.transform_origin);
            if n.scale != 1.0 {
                m = m * Mat2D::around(o, &Mat2D::scaling(n.scale, n.scale));
            }
            if n.rotation != 0.0 {
                m = m * Mat2D::around(o, &Mat2D::rotation(n.rotation));
            }
        }
        m
    }

    /// `scale` and `rotation` alone, about transformOrigin.
    pub fn prop_transform(&self, id: ItemId) -> Mat2D {
        let mut m = Mat2D::default();
        let Some(n) = self.nodes.get(id.0) else { return m };
        if n.scale != 1.0 || n.rotation != 0.0 {
            let o = origin_of(n.frame, n.transform_origin);
            if n.scale != 1.0 {
                m = m * Mat2D::around(o, &Mat2D::scaling(n.scale, n.scale));
            }
            if n.rotation != 0.0 {
                m = m * Mat2D::around(o, &Mat2D::rotation(n.rotation));
            }
        }
        m
    }

    /// transformOrigin as a point, in px.
    pub fn origin_point(&self, id: ItemId) -> Vec2 {
        self.nodes.get(id.0).map_or(Vec2::default(), |n| origin_of(n.frame, n.transform_origin))
    }

    /// Everything that turns the item between it and the root.
    pub fn world_transform(&self, id: ItemId) -> Mat2D {
        let mut m = Mat2D::default();
        let mut at = Some(id);
        while let Some(it) = at {
            if self.transformed(it) {
                m = self.local_transform(it) * m;
            }
            at = self.nodes.get(it.0).and_then(|n| n.parent);
        }
        m
    }

    fn any_transformed(&self, id: ItemId) -> bool {
        let mut at = Some(id);
        while let Some(it) = at {
            if self.transformed(it) {
                return true;
            }
            at = self.nodes.get(it.0).and_then(|n| n.parent);
        }
        false
    }

    /// Where `r`, in the item's own px, is drawn: its bounding box through every transform
    /// above it.
    pub fn drawn(&self, id: ItemId, r: Rect) -> Rect {
        if !self.any_transformed(id) {
            return r;
        }
        let m = self.world_transform(id);
        let p = [m.map(Vec2::new(r.x, r.y)), m.map(Vec2::new(r.x + r.w, r.y)), m.map(Vec2::new(r.x, r.y + r.h)), m.map(Vec2::new(r.x + r.w, r.y + r.h))];
        let (mut lo, mut hi) = (p[0], p[0]);
        for q in p {
            lo.x = if q.x < lo.x { q.x } else { lo.x };
            lo.y = if q.y < lo.y { q.y } else { lo.y };
            hi.x = if q.x > hi.x { q.x } else { hi.x };
            hi.y = if q.y > hi.y { q.y } else { hi.y };
        }
        Rect { x: lo.x, y: lo.y, w: hi.x - lo.x, h: hi.y - lo.y }
    }

    /// A point of the item, in dp from its corner, as a point of the window (mapToGlobal).
    pub fn map_to_global(&self, id: ItemId, c: &Ctx, x: f32, y: f32) -> Vec2 {
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        let frame = self.frame(id);
        if !self.any_transformed(id) {
            return Vec2::new(x + (frame.x - c.bounds.x) / s, y + (frame.y - c.bounds.y) / s);
        }
        let p = self.world_transform(id).map(Vec2::new(frame.x + x * s, frame.y + y * s));
        Vec2::new((p.x - c.bounds.x) / s, (p.y - c.bounds.y) / s)
    }

    /// ...and a point of the window as a point of the item (mapFromGlobal).
    pub fn map_from_global(&self, id: ItemId, c: &Ctx, x: f32, y: f32) -> Vec2 {
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        let frame = self.frame(id);
        if !self.any_transformed(id) {
            return Vec2::new(x - (frame.x - c.bounds.x) / s, y - (frame.y - c.bounds.y) / s);
        }
        let p = self.to_local(id, Vec2::new(x * s + c.bounds.x, y * s + c.bounds.y));
        Vec2::new((p.x - frame.x) / s, (p.y - frame.y) / s)
    }

    /// A point of the display as the item sees it: every transform above it undone.
    pub fn to_local(&self, id: ItemId, p: Vec2) -> Vec2 {
        // the common case is that nothing in the chain is transformed at all, and then
        // there is nothing to undo
        if !self.any_transformed(id) {
            return p;
        }
        let mut chain = Vec::new();
        let mut at = Some(id);
        while let Some(it) = at {
            chain.push(it);
            at = self.nodes.get(it.0).and_then(|n| n.parent);
        }
        if !chain.iter().any(|&it| self.projective(it)) {
            return self.world_transform(id).invert().map_or(p, |inv| inv.map(p));
        }
        // in perspective: undone a level at a time, from the top
        chain.iter().rev().fold(p, |p, &it| {
            if !self.transformed(it) {
                p
            } else if self.projective(it) {
                self.unproject(it, p).unwrap_or(p)
            } else {
                self.local_transform(it).invert().map_or(p, |inv| inv.map(p))
            }
        })
    }

    // ---- the switches and what a host tells it ----

    /// The host's frame count, moved once a frame (DIL's frame_serial()).
    pub fn set_frame_serial(&mut self, n: u64) {
        self.paint.frame_serial = n;
    }

    pub fn frame_serial(&self) -> u64 {
        self.paint.frame_serial
    }

    /// Drops every recording, for whatever writes an item's fields from outside the
    /// component -- the preview's inspector. Recorded again the next time each is drawn.
    pub fn invalidate_paint_caches(&mut self) {
        self.paint.epoch = self.paint.epoch.wrapping_add(1);
    }

    /// Everything is drawn again (the scale, a font or the density changed).
    pub fn repaint_all(&mut self) {
        self.paint.epoch = self.paint.epoch.wrapping_add(1);
        self.paint.counters.epochs += 1;
    }

    /// Off paints every subtree the ordinary way, every frame: what a test compares the
    /// recordings against. On by default.
    pub fn set_paint_caching(&mut self, on: bool) {
        self.paint.caching = on;
    }

    /// Off: only the compiler's static subtrees, keyed by their layout -- the kill switch.
    pub fn set_dynamic_paint_caching(&mut self, on: bool) {
        self.paint.dynamic = on;
        self.paint.epoch = self.paint.epoch.wrapping_add(1);
    }

    pub fn dynamic_paint_caching(&self) -> bool {
        self.paint.dynamic
    }

    /// The safety net: every replay is painted afresh as well and compared; a difference
    /// is a missing mark, and the fresh drawing is the one used.
    pub fn set_paint_check(&mut self, on: bool) {
        self.paint.check = on;
    }

    pub fn paint_check(&self) -> bool {
        self.paint.check
    }

    pub fn paint_mismatches(&self) -> &[PaintMismatch] {
        &self.paint.bad
    }

    pub fn clear_paint_mismatches(&mut self) {
        self.paint.bad.clear();
    }

    pub fn paint_cache_counters(&self) -> PaintCacheCounters {
        self.paint.counters
    }

    /// Starts the counts again from zero; `bytes` is what is held now and stays.
    pub fn reset_paint_cache_counters(&mut self) {
        self.paint.counters = PaintCacheCounters { bytes: self.paint.counters.bytes, ..PaintCacheCounters::default() };
    }

    /// The top of a subtree the compiler proved static: it starts with a cache, and keeps
    /// it.
    pub fn set_static_paint(&mut self, id: ItemId) {
        if let Some(n) = self.nodes.get_mut(id.0)
            && n.paint_cache.is_none()
        {
            n.paint_cache = Some(Box::default());
            n.own_cache = false;
        }
    }

    /// Its drawing has state of its own that no write marks: it answers `paint_sig` with
    /// something that moves whenever that state does.
    pub fn watch_paint(&mut self, id: ItemId) {
        if let Some(n) = self.nodes.get_mut(id.0) {
            n.paint_watch = true;
        }
    }

    /// A drawing that may change on any frame with nothing to say so: never the same
    /// signature twice running.
    pub fn paint_sig_volatile(&mut self) -> u64 {
        self.paint.volatile += 1;
        paint_mix(self.paint.frame_serial, self.paint.volatile)
    }

    /// What a watched item's drawing depends on beyond what marks say: a picture landing
    /// or uploading. (An editor's caret comes with its kind.)
    fn paint_sig(&self, id: ItemId) -> u64 {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::Image(..)) => self.image_paint_sig(id),
            Some(Kind::ScrollBar(_)) => self.bar_paint_sig(id),
            Some(Kind::TextInput(_)) => self.edit_paint_sig(id),
            Some(Kind::Custom(..)) => self.custom_paint_sig(id),
            _ => 0,
        }
    }

    /// An item going away: what its cache held leaves the budget.
    pub(crate) fn paint_forget(&mut self, id: ItemId) {
        if let Some(pc) = self.nodes.get_mut(id.0).and_then(|n| n.paint_cache.take()) {
            self.paint.counters.bytes -= pc.rec.bytes();
        }
    }

    // ---- render ----

    /// Paints the item under its opacity and its transform. What a container calls for
    /// each child, and a host for the root.
    pub fn render(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        // Hidden where it is by a ShaderEffectSource that shows it (hideSource).
        if cx.tree.drawn_elsewhere(id) {
            return;
        }
        let Some(n) = cx.tree.nodes.get(id.0) else { return };
        // Nothing at all is drawn at opacity 0 -- not even the empty vertices a
        // faded veil would write, which cost a command of their own inside a clip.
        // (a layer a ShaderEffect samples is drawn whatever its own opacity)
        if n.opacity <= 0.0 && !n.layer.as_ref().is_some_and(|l| l.texture_source) {
            if n.fast_target {
                cx.tree.fast_note_hidden(id);
            }
            return;
        }
        // ...and nothing at a scale or rotation that is not a number (`scale: width /
        // natural` while natural is still 0): every vertex under it came out NaN, and so
        // did the clip rectangles its children pushed.
        if !(n.scale.is_finite() && n.rotation.is_finite()) {
            if n.fast_target {
                cx.tree.fast_note_hidden(id);
            }
            return;
        }
        let (opacity, has_cache, watch, fast_target, frame) = (n.opacity, n.paint_cache.is_some(), n.paint_watch, n.fast_target, n.frame);
        let mut layered = cx.tree.wants_layer(id);
        // A Rectangle whose layer would only cast a shadow: the shadow is worked out per
        // pixel under it, and there is no layer.
        let box_shadow = layered && !cx.tree.projective(id) && cx.tree.box_shadow_fits(id, dl);
        if box_shadow {
            layered = false;
        }
        // With a layer, opacity and the item's own transform apply to the finished picture.
        let fade = opacity < 1.0 && !layered;
        let turn = !layered && cx.tree.transformed(id);
        // Something a fast animation moves: where its drawing goes, for the fast frames
        // that follow (fast.rs).
        let mut fast_mark = if fast_target { cx.tree.fast_block_begin(id, dl, layered) } else { crate::fast::FastMark::default() };
        let mut open = None;
        if layered {
            // None: nested layers, which painted and drew back the whole of it
            let Some(o) = Tree::layer_begin(cx, id, c, dl, &mut *d) else { return };
            open = Some(o);
        }
        // A target a fast animation fades is drawn at its own opacity 1, and faded once
        // drawn (fast_block_end()).
        let fade_now = fade && !fast_mark.full_alpha;
        if fade_now {
            dl.push_opacity(opacity);
        }
        if turn {
            dl.push_transform(&cx.tree.local_transform(id));
        }
        if box_shadow {
            cx.tree.box_shadow_draw(id, dl);
        }
        if fast_mark.translate {
            // A target a fast animation translates (a page sliding): drawn through a
            // recording, which the fast frames that follow move in place.
            let origin = Vec2::new(frame.x + dl.transform().tx, frame.y + dl.transform().ty);
            cx.tree.fast_translate_begin(dl, &mut fast_mark, origin);
            if has_cache {
                Tree::paint_through_cache(cx, id, c, dl, &mut *d);
            } else {
                Tree::paint_plain(cx, id, c, dl, watch, &mut *d);
            }
            if !cx.tree.fast_translate_end(id, dl, &fast_mark) {
                // it drew what a recording cannot carry: drawn the ordinary way
                Tree::paint_plain(cx, id, c, dl, watch, &mut *d);
            }
        } else {
            // P1: a container whose drawing held still two renders running gets a cache of
            // its own, unless one is there already -- the compiler's, for a static subtree.
            if !has_cache && !layered {
                cx.tree.paint_cache_adopt(id);
            }
            if !layered && cx.tree.nodes.get(id.0).is_some_and(|n| n.paint_cache.is_some()) {
                Tree::paint_through_cache(cx, id, c, dl, &mut *d);
            } else {
                Tree::paint_plain(cx, id, c, dl, watch, &mut *d);
            }
        }
        if turn {
            dl.pop_transform();
        }
        if fade_now {
            dl.pop_opacity();
        }
        if let Some(o) = open {
            cx.tree.layer_end(id, c, dl, o);
        }
        if fast_mark.b.is_some() && !fast_mark.translate {
            cx.tree.fast_block_end(id, dl, &fast_mark);
        }
    }

    /// What the item's kind draws, at the opacity and under the transform in force.
    pub(crate) fn paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        // a positioner or a view with transitions paints its children as their runs show
        // them
        cx.tree.view_swap(id);
        Tree::paint_kind(cx, id, c, dl, &mut *d);
        cx.tree.view_swap(id);
    }

    fn paint_kind(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        // a PathView's rows that changed after the tick (DIL's PathView::paint)
        crate::pathview::before_paint(cx, &mut *d, id, c);
        let Some(n) = cx.tree.nodes.get(id.0) else { return };
        if !n.visible {
            return;
        }
        match &n.kind {
            Kind::StackLayout(s) => {
                let (clip, frame) = (s.clip, n.frame);
                cx.tree.paint_panel(id, c, dl);
                let Some(shown) = cx.tree.stack_current(id).filter(|&k| cx.tree.nodes.get(k.0).is_some_and(|k| k.laid_out())) else { return };
                if clip {
                    dl.push_clip(clip_of(frame), true);
                }
                Tree::render(cx, shown, c, dl, &mut *d);
                if clip {
                    dl.pop_clip();
                }
            }
            Kind::Text(_) => {
                cx.tree.text_link_ready(id);
                cx.tree.text_paint(id, c, dl);
            }
            Kind::Image(..) => Tree::image_paint(cx, id, c, dl, &mut *d),
            Kind::Flickable(..) => Tree::flick_paint(cx, id, c, dl, &mut *d),
            Kind::ScrollBar(_) => Tree::bar_paint(cx, id, c, dl, &mut *d),
            Kind::TextInput(_) => cx.tree.edit_paint(id, c, dl),
            Kind::Shape(..) => cx.tree.shape_paint(id, c, dl),
            Kind::Canvas(..) => Tree::canvas_paint(cx, id, c, dl, &mut *d),
            Kind::Custom(..) => Tree::custom_paint(cx, id, c, dl, &mut *d),
            Kind::ShapePart(_) => cx.tree.shape_part_paint(id, c, dl),
            Kind::Effect(_) => Tree::effect_paint(cx, id, c, dl, &mut *d),
            Kind::FontElem(_) => {}
            // behind the children (those with a negative z aside), and outside the clip
            _ => Tree::paint_panel_and(cx, id, c, dl, &mut *d),
        }
    }

    /// Whether the item cuts what its children draw at its edges.
    pub fn clips(&self, id: ItemId) -> bool {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _)) => k.clip,
            Some(Kind::VerticalLayout(b) | Kind::HorizontalLayout(b)) => b.clip,
            Some(Kind::GridLayout(g)) => g.clip,
            Some(Kind::Row(p) | Kind::Column(p)) => p.clip,
            Some(Kind::Flow(f)) => f.pos.clip,
            Some(Kind::Grid(g)) => g.pos.clip,
            Some(Kind::StackLayout(s)) => s.clip,
            Some(Kind::Text(_)) => self.text(id).is_some_and(|t| t.clip),
            Some(Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::Effect(_) | Kind::FontElem(_)) => false,
            Some(Kind::TextInput(_)) => self.text_input(id).is_some_and(|t| t.clip),
            None => false,
        }
    }

    pub(crate) fn panel_of(&self, id: ItemId) -> Option<&Panel> {
        Some(match &self.nodes.get(id.0)?.kind {
            Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _) => &k.panel,
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => &b.panel,
            Kind::GridLayout(g) => &g.panel,
            Kind::Row(p) | Kind::Column(p) => &p.panel,
            Kind::Flow(f) => &f.pos.panel,
            Kind::Grid(g) => &g.pos.panel,
            Kind::StackLayout(s) => &s.panel,
            Kind::Text(_) | Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::TextInput(_) | Kind::Effect(_) | Kind::FontElem(_) => return None,
        })
    }

    fn z_at(&self, id: ItemId, i: usize) -> f32 {
        self.child_at(id, i).and_then(|k| self.nodes.get(k.0)).map_or(0.0, |k| k.z)
    }

    /// The panel, with the children under it (z < 0) first and the rest after, each lot
    /// inside the clip when the item clips.
    fn paint_panel_and(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let count = cx.tree.child_count(id);
        let below = (0..count).any(|i| z_of(cx.tree.z_at(id, i)) < 0.0);
        let (clips, frame) = (cx.tree.clips(id), cx.tree.frame(id));
        if below {
            if clips {
                dl.push_clip(clip_of(frame), true);
            }
            Tree::paint_children(cx, id, c, dl, ZPass::Below, &mut *d);
            if clips {
                dl.pop_clip();
            }
        }
        // Outside the clip: the background is the box the clip is made of, so clipping it
        // to itself would shave its own border.
        cx.tree.paint_panel(id, c, dl);
        if count == 0 {
            return;
        }
        if clips {
            dl.push_clip(clip_of(frame), true);
        }
        Tree::paint_children(cx, id, c, dl, if below { ZPass::Above } else { ZPass::All }, &mut *d);
        if clips {
            dl.pop_clip();
        }
    }

    pub(crate) fn any_below(&self, id: ItemId) -> bool {
        (0..self.child_count(id)).any(|i| z_of(self.z_at(id, i)) < 0.0)
    }

    /// One pass of the children alone, inside the clip when the item clips.
    pub(crate) fn paint_kids(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, pass: ZPass, d: Dispatch<'_>) {
        if cx.tree.child_count(id) == 0 {
            return;
        }
        let (clips, frame) = (cx.tree.clips(id), cx.tree.frame(id));
        if clips {
            dl.push_clip(clip_of(frame), true);
        }
        Tree::paint_children(cx, id, c, dl, pass, &mut *d);
        if clips {
            dl.pop_clip();
        }
    }

    /// The children in paint order: lowest z first, equal z in the order they were added.
    /// A list with no z in it at all takes the plain loop.
    fn paint_children(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, pass: ZPass, d: Dispatch<'_>) {
        let count = cx.tree.child_count(id);
        let layered = (0..count).any(|i| cx.tree.z_at(id, i) != 0.0);
        if !layered {
            if pass == ZPass::Below {
                return;
            }
            // by index: what a child paints may not change the list, but nothing here
            // holds it either
            for i in 0..cx.tree.child_count(id) {
                if let Some(k) = cx.tree.child_at(id, i).filter(|&k| cx.tree.nodes.get(k.0).is_some_and(|n| n.laid_out()) && cx.tree.toolbar_shows(id, k)) {
                    Tree::render(cx, k, c, dl, &mut *d);
                }
            }
            return;
        }
        let mut order: Vec<(f32, ItemId)> = (0..count).filter_map(|i| cx.tree.child_at(id, i)).map(|k| (z_of(cx.tree.nodes.get(k.0).map_or(0.0, |n| n.z)), k)).collect();
        // one stable sort; kids already in order, as a screen that writes rising z's has
        // them, are left as they are
        if !order.windows(2).all(|w| w[0].0 <= w[1].0) {
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        for (z, k) in order {
            let in_pass = pass == ZPass::All || ((z < 0.0) == (pass == ZPass::Below));
            if in_pass && cx.tree.nodes.get(k.0).is_some_and(|n| n.laid_out()) && cx.tree.toolbar_shows(id, k) {
                Tree::render(cx, k, c, dl, &mut *d);
            }
        }
    }

    /// The item's box: its fill or gradient, and its border.
    pub(crate) fn paint_panel_of(&self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        self.paint_panel(id, c, dl);
    }

    fn paint_panel(&self, id: ItemId, c: &Ctx, dl: &mut DrawList) {
        let (Some(n), Some(p)) = (self.nodes.get(id.0), self.panel_of(id)) else { return };
        let frame = n.frame;
        if frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        let pick = |own: f32| if own >= 0.0 { own } else { p.radius };
        let mut r = Corners::new(pick(p.radius_tl), pick(p.radius_tr), pick(p.radius_br), pick(p.radius_bl));
        let mut bx = frame;
        if p.border_aligned {
            snap_panel(c, dl, &mut bx, &mut r);
        }
        let (tl, br) = (bx.tl(), bx.br());
        // border.pixelAligned, the default: the width in whole device pixels, so one of
        // 0.5 is a whole pixel and one under half is none at all.
        let bw = if p.border <= 0.0 {
            0.0
        } else if p.border_aligned {
            p.border.round()
        } else {
            p.border
        };
        let (color, border_color) = (p.color, p.border_color);
        let gradient = p.gradient.as_deref().filter(|g| !g.stops.is_empty());
        let has_gradient = gradient.is_some();
        // Square corners and a border of whole pixels, upright: four bars, their edges as
        // hard as a plain rectangle's are, as is rectangle that is not
        // antialiased.
        let square = bw > 0.0 && !r.any() && p.border_aligned && dl.transform().keeps_rects();
        let per_side = p.border_l >= 0.0 || p.border_t >= 0.0 || p.border_r >= 0.0 || p.border_b >= 0.0;
        // A border all one width, over a plain fill or none: one mesh, the fill stopping
        // where the border starts.
        if bw > 0.0 && border_color.opaque() && !has_gradient && !square && !per_side && dl.add_rect_bordered(tl, br, r, bw, if color.opaque() { color.u32() } else { 0 }, border_color.u32()) {
            return;
        }

        // The rectangle stops its fill at the border's inner edge, so a translucent border
        // shows what is behind the item, not the fill. An opaque border covers the fill,
        // and is drawn over the whole fill: no seam where the two anti-aliased edges meet.
        // Not under an opacity, which makes it translucent as it is drawn.
        let see_thru = border_color.opaque() && ((border_color.u32() >> 24) < 0xFF || dl.opacity() < 1.0) && (bw > 0.0 || per_side);
        let (mut fa, mut fb, mut fr) = (tl, br, r);
        if see_thru {
            let side = |own: f32| if per_side && own >= 0.0 { own } else { bw };
            let (il, it, ir, ib) = (side(p.border_l), side(p.border_t), side(p.border_r), side(p.border_b));
            fa = Vec2::new(fa.x + il, fa.y + it);
            fb = Vec2::new(fb.x - ir, fb.y - ib);
            let inside = |c: f32, by: f32| if c > 0.0 { (c - by).max(0.0) } else { 0.0 };
            fr = Corners::new(inside(r.tl, il.max(it)), inside(r.tr, ir.max(it)), inside(r.br, ir.max(ib)), inside(r.bl, il.max(ib)));
        } else if has_gradient && bw > 0.0 && !per_side && (border_color.u32() >> 24) == 0xFF {
            // A gradient under an opaque border, which add_rect_bordered() cannot fill:
            // stopped at the border's middle, so its anti-aliased edge is under the
            // border's opaque core.
            let by = (bw * 0.5).min(bx.w.min(bx.h) * 0.25);
            fa = Vec2::new(fa.x + by, fa.y + by);
            fb = Vec2::new(fb.x - by, fb.y - by);
            let less = |c: f32| if c > 0.0 { (c - by).max(0.0) } else { 0.0 };
            fr = Corners::new(less(r.tl), less(r.tr), less(r.br), less(r.bl));
        }
        let fill_room = fb.x > fa.x && fb.y > fa.y;

        if let Some(g) = gradient.filter(|_| fill_room) {
            // copied into a small run on the stack: the draw list wants them contiguous
            let mut buf = [GradientStop::default(); GradientDef::MAX_STOPS];
            let count = g.stops.len().min(GradientDef::MAX_STOPS);
            for (b, s) in buf.iter_mut().zip(&g.stops) {
                *b = GradientStop { at: s.at, col: s.color.u32() };
            }
            sort_stops(&mut buf[..count]);
            dl.add_rect_gradient_over(fa, fb, &Gradient { stops: &buf[..count], angle: g.angle }, fr, tl, br);
        } else if color.opaque() && fill_room && !has_gradient {
            // A line -- a separator, an underline -- says which of its edges it sits on:
            // the one it shares with what holds it, past any holder no bigger than itself
            // that way. Drawn in whole pixels, that is the edge it keeps.
            let mut flush = Flush::default();
            if !fr.any() && (bx.w < 4.5 || bx.h < 4.5) {
                let same = |p: f32, q: f32| (p - q).abs() < 0.01;
                let up_frame = |at: Option<ItemId>| at.and_then(|u| self.nodes.get(u.0)).map(|u| (u.frame, u.parent));
                if bx.h < 4.5 {
                    let mut up = up_frame(n.parent);
                    let mut k = 0;
                    while let Some((f, parent)) = up.filter(|(f, _)| k < 4 && same(f.y, bx.y) && same(f.y + f.h, bx.y + bx.h)) {
                        let _ = f;
                        up = up_frame(parent);
                        k += 1;
                    }
                    if let Some((f, _)) = up {
                        if same(f.y + f.h, bx.y + bx.h) {
                            flush.y = 1;
                        } else if same(f.y, bx.y) {
                            flush.y = -1;
                        }
                    }
                }
                if bx.w < 4.5 {
                    let mut up = up_frame(n.parent);
                    let mut k = 0;
                    while let Some((f, parent)) = up.filter(|(f, _)| k < 4 && same(f.x, bx.x) && same(f.x + f.w, bx.x + bx.w)) {
                        let _ = f;
                        up = up_frame(parent);
                        k += 1;
                    }
                    if let Some((f, _)) = up {
                        if same(f.x + f.w, bx.x + bx.w) {
                            flush.x = 1;
                        } else if same(f.x, bx.x) {
                            flush.x = -1;
                        }
                    }
                }
            }
            dl.add_rect_filled(fa, fb, color.u32(), fr, flush);
        }

        if !border_color.opaque() {
            return;
        }
        let bc = border_color.u32();
        let none = Corners::default();
        if !per_side && square && bw > 0.0 {
            // the four bars of one width, never past the middle of the box
            let w = bw.min(bx.w.min(bx.h) * 0.5);
            dl.add_rect_filled(tl, Vec2::new(br.x, tl.y + w), bc, none, Flush::default());
            dl.add_rect_filled(Vec2::new(tl.x, br.y - w), br, bc, none, Flush::default());
            dl.add_rect_filled(Vec2::new(tl.x, tl.y + w), Vec2::new(tl.x + w, br.y - w), bc, none, Flush::default());
            dl.add_rect_filled(Vec2::new(br.x - w, tl.y + w), Vec2::new(br.x, br.y - w), bc, none, Flush::default());
            return;
        }
        if !per_side {
            // over a gradient: the border alone, its inner edge fading into what the
            // gradient drew
            if bw > 0.0 && dl.add_rect_bordered(tl, br, r, bw, 0, bc) {
                return;
            }
            if bw > 0.0 {
                // A border under a fringe wide, which add_rect_bordered() leaves: DIL draws
                // the border entirely inside the item. add_rect strokes centred on a path
                // it insets half a pixel itself, so another (border - 1) / 2 here puts the
                // stroke's outer edge exactly on the frame. Kept off the middle so a
                // border thicker than the box still draws.
                let by = (0.5 * (bw - 1.0)).min((0.5 * (bx.w - 1.0)).min(0.5 * (bx.h - 1.0)));
                if by > 0.0 {
                    let less = |c: f32| if c > 0.0 { (c - by).max(0.0) } else { c };
                    let cr = Corners::new(less(r.tl), less(r.tr), less(r.br), less(r.bl));
                    dl.add_rect(Vec2::new(tl.x + by, tl.y + by), Vec2::new(br.x - by, br.y - by), bc, cr, bw);
                } else {
                    dl.add_rect(tl, br, bc, r, bw);
                }
            }
            return;
        }
        // Four bars, drawn inside the frame and meeting at the corners. The compiler keeps
        // this from being asked for on a rounded rectangle, where it would not follow the
        // curve.
        let side = |own: f32| if own >= 0.0 { own } else { bw.max(0.0) };
        let (l, t, rr, b) = (side(p.border_l), side(p.border_t), side(p.border_r), side(p.border_b));
        if t > 0.0 {
            dl.add_rect_filled(tl, Vec2::new(br.x, tl.y + t), bc, none, Flush::default());
        }
        if b > 0.0 {
            dl.add_rect_filled(Vec2::new(tl.x, br.y - b), br, bc, none, Flush::default());
        }
        if l > 0.0 {
            dl.add_rect_filled(Vec2::new(tl.x, tl.y + t), Vec2::new(tl.x + l, br.y - b), bc, none, Flush::default());
        }
        if rr > 0.0 {
            dl.add_rect_filled(Vec2::new(br.x - rr, tl.y + t), Vec2::new(br.x, br.y - b), bc, none, Flush::default());
        }
    }

    // ---- paint caches ----

    /// For a harness: whether the item holds a paint cache, its own or the compiler's.
    pub fn has_paint_cache(&self, id: ItemId) -> bool {
        self.nodes.get(id.0).is_some_and(|n| n.paint_cache.is_some())
    }

    /// A container that drew the same twice running is worth a cache.
    fn paint_cache_adopt(&mut self, id: ItemId) {
        if !self.paint.dynamic || !self.paint.caching {
            return;
        }
        let over_budget = self.paint.counters.bytes > BUDGET;
        let holds = self.fast_holds(id);
        let Some(n) = self.nodes.get_mut(id.0) else { return };
        if n.kids().is_empty() {
            return;
        }
        if holds {
            n.paint_clean = 0; // what it holds moves without marking it
            return;
        }
        if n.paint_stamp != n.paint_seen {
            n.paint_seen = n.paint_stamp;
            n.paint_clean = 0;
            return;
        }
        n.paint_clean = n.paint_clean.saturating_add(1);
        // Two frames the same; after caches that went unreplayed, twice as many each time,
        // up to 64 -- a list scrolling for seconds made one for every container around it
        // each third frame, copied and thrown away.
        let need = 2u32 << n.paint_drops.min(5);
        if (n.paint_clean as u32) < need || over_budget {
            return;
        }
        n.paint_cache = Some(Box::default());
        n.own_cache = true;
    }

    /// A cache of its own that no longer holds: dropped, and earned back by drawing the
    /// same twice running.
    fn paint_cache_drop(&mut self, id: ItemId) {
        let Some(n) = self.nodes.get_mut(id.0) else { return };
        if !n.own_cache {
            return;
        }
        n.paint_drops = n.paint_drops.saturating_add(1);
        n.own_cache = false;
        n.paint_clean = 0;
        n.paint_seen = n.paint_stamp;
        if let Some(pc) = n.paint_cache.take() {
            self.paint.counters.bytes -= pc.rec.bytes();
        }
    }

    /// Only into the innermost recording: a finished recording hands its whole list to the
    /// one around it, so every recording still ends up with each watched item under it
    /// once.
    fn note_watch(&mut self, id: ItemId) {
        let sig = self.paint_sig(id);
        if let Some(w) = self.paint.recording.last_mut() {
            w.push((id, sig));
        }
    }

    /// The recordings being made right now (fast.rs asks: a target drawn inside one is
    /// not a block of its own, and a translate block opens one).
    pub(crate) fn paint_recording_depth(&self) -> usize {
        self.paint.recording.len()
    }
    pub(crate) fn paint_recording_push(&mut self) {
        self.paint.recording.push(Vec::new());
    }
    pub(crate) fn paint_recording_pop(&mut self) -> Vec<(ItemId, u64)> {
        self.paint.recording.pop().unwrap_or_default()
    }

    pub(crate) fn note_watch_list(&mut self, list: &[(ItemId, u64)]) {
        if let Some(w) = self.paint.recording.last_mut() {
            w.extend_from_slice(list);
        }
    }

    fn watchers_hold(&self, watch: &[(ItemId, u64)]) -> bool {
        watch.iter().all(|&(it, sig)| self.nodes.get(it.0).is_some_and(|n| n.paint_watch) && self.paint_sig(it) == sig)
    }

    /// The layout of everything under `it`, relative to `origin`, as the static key holds
    /// it: whether each is drawn at all, where, how big, which way it reads, and how it is
    /// stacked, faded and turned.
    fn geometry_key(&self, it: ItemId, origin: Vec2, key: &mut Vec<f32>) {
        let count = self.child_count(it);
        key.push(count as f32);
        for i in 0..count {
            let Some((k, n)) = self.child_at(it, i).and_then(|k| Some((k, self.nodes.get(k.0)?))) else { continue };
            let drawn = n.laid_out() && self.shows(it, k);
            key.push(if drawn { 1.0 } else { 0.0 });
            if !drawn {
                continue;
            }
            key.extend_from_slice(&[n.frame.x - origin.x, n.frame.y - origin.y, n.frame.w, n.frame.h, if n.mirrored() { 1.0 } else { 0.0 }, n.z, n.opacity, n.rotation, n.scale]);
            self.geometry_key(k, origin, key);
        }
    }

    /// A recording could not be made or was too big: painted the ordinary way for a while
    /// -- a second, then twice that each time again, up to about a minute -- and then
    /// tried once more.
    fn refuse(pc: &mut PaintCache, frame_serial: u64) {
        pc.disabled = true;
        pc.retry_at = frame_serial + (60u64 << pc.refusals.min(6));
        pc.refusals = pc.refusals.saturating_add(1);
    }

    fn paint_plain(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, watch: bool, d: Dispatch<'_>) {
        if watch {
            cx.tree.note_watch(id);
        }
        Tree::paint(cx, id, c, dl, &mut *d);
    }

    fn paint_through_cache(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let frame_serial = cx.tree.paint.frame_serial;
        let caching = cx.tree.paint.caching;
        // Holding something a fast animation moves: painted, never recorded, so its
        // vertices are drawn where a fast frame looks for them.
        if cx.tree.fast_holds(id) {
            let watch = cx.tree.nodes.get(id.0).is_some_and(|n| n.paint_watch);
            Tree::paint_plain(cx, id, c, dl, watch, &mut *d);
            return;
        }
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        let (frame, stamp, mirrored, watch, own) = (n.frame, n.paint_stamp, n.mirrored(), n.paint_watch, n.own_cache);
        let Some(pc) = n.paint_cache.as_deref_mut() else { return };
        // Under a rotation or a scale a recording would have to be transformed, and then
        // it is no cheaper than painting.
        if pc.disabled && frame_serial >= pc.retry_at {
            pc.disabled = false; // tried again
        }
        if !caching || pc.disabled || !dl.transform_translation_only() {
            Tree::paint_plain(cx, id, c, dl, watch, &mut *d);
            return;
        }
        let corner = frame.tl();
        let origin = Vec2::new(corner.x + dl.transform().tx, corner.y + dl.transform().ty);
        let (font_gen, atlas, gfx) = (font::generation(), font::atlas_epoch(), rdil_render::gpu::generation());
        let epoch = cx.tree.paint.epoch;

        if cx.tree.paint.dynamic {
            // Text lands on whole pixels of where it is drawn: at another fraction of a
            // pixel the same subtree draws differently.
            let (fx, fy) = (origin.x - font::snap_down(origin.x), origin.y - font::snap_down(origin.y));
            let context = pc.valid && pc.stamp == stamp && pc.epoch == epoch && pc.fx == fx && pc.fy == fy && pc.font_gen == font_gen && pc.atlas == atlas && pc.gfx == gfx && pc.scale == c.scale && pc.px == c.px && pc.opacity == dl.opacity() && pc.w == frame.w && pc.h == frame.h && pc.mirrored == mirrored;
            let (valid, stamp_same, bounds) = (pc.valid, pc.stamp == stamp, pc.bounds);
            // (the watch list leaves the cache while the tree is asked about it)
            let watching = std::mem::take(&mut pc.watch);
            let watchers = cx.tree.watchers_hold(&watching);
            if context && watchers {
                if own && let Some(n) = cx.tree.nodes.get_mut(id.0) {
                    n.paint_drops = 0; // it was worth making
                }
                // what an enclosing recording holds of it, it holds of these
                cx.tree.note_watch_list(&watching);
                cx.tree.put_watch(id, watching);
                // P2: nothing of it inside the clip, nothing to copy. Not while an
                // enclosing recording is being made: that one holds its whole subtree,
                // whatever is culled now, so a replay of it is what painting it draws.
                let cl = dl.clip();
                if cx.tree.paint.recording.is_empty() && (bounds.x1 + origin.x <= cl.x0 || bounds.x0 + origin.x >= cl.x1 || bounds.y1 + origin.y <= cl.y0 || bounds.y0 + origin.y >= cl.y1) {
                    cx.tree.paint.counters.culled += 1;
                    return;
                }
                if cx.tree.paint.check {
                    // The check: drawn afresh as well; a difference is a mark something
                    // should have made, and the fresh drawing wins.
                    let mut fresh = std::mem::take(&mut cx.tree.paint.fresh);
                    cx.tree.paint.recording.push(Vec::new());
                    let m = dl.record_begin();
                    Tree::paint(cx, id, c, dl, &mut *d);
                    let ok = dl.record_end(&m, origin, &mut fresh);
                    cx.tree.paint.recording.pop();
                    if let Some(pc) = cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut())
                        && ok
                        && !same_recording(&fresh, &pc.rec)
                    {
                        if cx.tree.paint.bad.len() < 512 {
                            cx.tree.paint.bad.push(PaintMismatch { item: id, vtx_cached: pc.rec.vtx.len(), vtx_fresh: fresh.vtx.len() });
                        }
                        cx.tree.paint.counters.bytes -= pc.rec.bytes();
                        pc.rec = fresh.clone();
                        cx.tree.paint.counters.bytes += pc.rec.bytes();
                        pc.bounds = extent(&pc.rec);
                    }
                    cx.tree.paint.fresh = fresh;
                }
                if let Some(pc) = cx.tree.nodes.get(id.0).and_then(|n| n.paint_cache.as_deref()) {
                    dl.replay(&pc.rec, origin);
                }
                cx.tree.paint.counters.replayed += 1;
                return;
            }
            cx.tree.put_watch(id, watching);

            // why, for the counters
            if valid {
                if !stamp_same {
                    cx.tree.paint.counters.miss_stamp += 1;
                } else if !watchers {
                    cx.tree.paint.counters.miss_watch += 1;
                } else {
                    cx.tree.paint.counters.miss_context += 1;
                }
            }
            // A cache of the item's own that no longer holds: let go of it, and paint.
            // Recorded again only once it holds still.
            if valid && own {
                cx.tree.paint_cache_drop(id);
                Tree::paint_plain(cx, id, c, dl, watch, &mut *d);
                return;
            }

            // (`stamp`: a mark made while it paints is made again next frame)
            cx.tree.paint.recording.push(Vec::new());
            let mut rec = match cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
                Some(pc) => std::mem::take(&mut pc.rec),
                None => DrawRecording::default(),
            };
            cx.tree.paint.counters.bytes -= rec.bytes();
            let made = cx.tree.paint.counters.recorded;
            let mark = dl.record_begin();
            if watch {
                cx.tree.note_watch(id);
            }
            Tree::paint(cx, id, c, dl, &mut *d);
            // Not made this frame when a recording under it was: its copy would be of
            // those vertices again, and every level around a subtree that was recorded
            // copied the whole of it once more. Left as drawn, it is made the next time it
            // is drawn and holds, replaying what is under it: one level a frame. Nor when
            // it is too big to be worth a copy.
            let nested = cx.tree.paint.counters.recorded != made;
            let big = dl.vertex_count() - mark.vtx > MAX_RECORDING_VERTS;
            let ok = !nested && !big && dl.record_end(&mark, origin, &mut rec);
            if nested || big {
                dl.record_drop(&mark);
            }
            let watched = cx.tree.paint.recording.pop().unwrap_or_default();
            if nested && !big {
                if let Some(pc) = cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
                    pc.valid = false;
                    pc.rec = DrawRecording::default();
                }
                cx.tree.note_watch_list(&watched);
                return;
            }
            if !ok {
                // Something only a pass of its own can carry (a layer), or too much to be
                // worth a copy: painted the ordinary way from now on.
                if let Some(pc) = cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
                    Tree::refuse(pc, frame_serial);
                    pc.valid = false;
                    pc.rec = DrawRecording::default();
                }
                cx.tree.note_watch_list(&watched);
                if !big {
                    Tree::paint(cx, id, c, dl, &mut *d);
                }
                return;
            }
            cx.tree.paint.counters.bytes += rec.bytes();
            cx.tree.paint.counters.watch_max = cx.tree.paint.counters.watch_max.max(watched.len());
            cx.tree.note_watch_list(&watched);
            cx.tree.paint.counters.recorded += 1;
            dl.replay(&rec, origin);
            if let Some(pc) = cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
                pc.bounds = extent(&rec);
                pc.rec = rec;
                pc.refusals = 0;
                pc.valid = true;
                (pc.stamp, pc.epoch, pc.font_gen, pc.atlas, pc.gfx) = (stamp, epoch, font_gen, atlas, gfx);
                (pc.scale, pc.px, pc.opacity, pc.w, pc.h, pc.mirrored, pc.fx, pc.fy) = (c.scale, c.px, dl.opacity(), frame.w, frame.h, mirrored, fx, fy);
                pc.watch = watched;
            }
            return;
        }

        // the kill switch: static subtrees, keyed by their layout
        let mut key = std::mem::take(&mut cx.tree.paint.key);
        key.clear();
        // a wiped atlas page: the recording's glyph coordinates name other glyphs
        key.extend_from_slice(&[epoch as f32, font_gen as f32, atlas as f32, gfx as f32, c.scale, c.px, dl.opacity(), frame.w, frame.h, if mirrored { 1.0 } else { 0.0 }]);
        cx.tree.geometry_key(id, corner, &mut key);
        if let Some(pc) = cx.tree.nodes.get(id.0).and_then(|n| n.paint_cache.as_deref())
            && pc.valid
            && key == pc.key
        {
            dl.replay(&pc.rec, origin);
            cx.tree.paint.counters.replayed += 1;
            cx.tree.paint.key = key;
            return;
        }
        let mut rec = match cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
            Some(pc) => std::mem::take(&mut pc.rec),
            None => DrawRecording::default(),
        };
        cx.tree.paint.counters.bytes -= rec.bytes();
        let mark = dl.record_begin();
        Tree::paint(cx, id, c, dl, &mut *d);
        let ok = dl.record_end(&mark, origin, &mut rec);
        cx.tree.paint.counters.bytes += rec.bytes();
        if ok {
            cx.tree.paint.counters.recorded += 1;
            dl.replay(&rec, origin);
        }
        if let Some(pc) = cx.tree.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
            pc.rec = rec;
            if ok {
                pc.refusals = 0;
                pc.key.clone_from(&key);
                pc.valid = true;
            } else {
                // it drew something only a pass of its own can carry: painted the ordinary
                // way from now on
                Tree::refuse(pc, frame_serial);
                pc.valid = false;
            }
        }
        cx.tree.paint.key = key;
        if !ok {
            Tree::paint(cx, id, c, dl, &mut *d);
        }
    }

    fn put_watch(&mut self, id: ItemId, watch: Vec<(ItemId, u64)>) {
        if let Some(pc) = self.nodes.get_mut(id.0).and_then(|n| n.paint_cache.as_deref_mut()) {
            pc.watch = watch;
        }
    }
}
