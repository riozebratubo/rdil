//! Filling a path by stencil and cover (dil_path_stencil.cpp): a fan of each contour counted
//! into the stencil of a layer of its own, a ring along every edge where the count is 0, and
//! a rectangle over the shape where it is not -- linear in the points however it winds.

use super::*;
use crate::draw::{ClipRect, DrawIdx, DrawList, EffectParams, Flush, LayerKey, StencilMode, draw_shared, f2u};

/// `col` with its alpha times `k`.
fn fade(col: u32, k: f32) -> u32 {
    let a = f2u((col >> 24) as f32 * k + 0.5);
    (col & 0x00FF_FFFF) | (a << 24)
}

/// The points of contour `ci`, less a last one on top of the first.
fn points(p: &Path, ci: usize) -> &[Vec2] {
    let pts = p.contour(ci);
    let n = pts.len();
    if n > 3 && (pts[0].x - pts[n - 1].x).abs() < SAME_POINT && (pts[0].y - pts[n - 1].y).abs() < SAME_POINT { &pts[..n - 1] } else { pts }
}

/// Fills `p` as fill_path() does, but by stencil and cover on the GPU, in a layer of its own.
pub fn fill_path_stencil(dl: &mut DrawList, p: &Path, col: u32, rule: FillRule) {
    if (col >> 24) == 0 || p.empty() {
        return;
    }
    let (mut lo, mut hi) = (Vec2::new(1e30, 1e30), Vec2::new(-1e30, -1e30));
    for ci in 0..p.contour_count() {
        let pts = points(p, ci);
        if pts.len() < 3 {
            continue;
        }
        for q in pts {
            lo.x = lo.x.min(q.x);
            lo.y = lo.y.min(q.y);
            hi.x = hi.x.max(q.x);
            hi.y = hi.y.max(q.y);
        }
    }
    if hi.x <= lo.x || hi.y <= lo.y {
        return;
    }
    let f = dl.fringe_px();
    let mut box_ = ClipRect::new((lo.x - f).floor(), (lo.y - f).floor(), (hi.x + f).ceil(), (hi.y + f).ceil());
    if dl.transform_flat() {
        let c = dl.clip();
        box_.x0 = box_.x0.max(c.x0.floor());
        box_.y0 = box_.y0.max(c.y0.floor());
        box_.x1 = box_.x1.min(c.x1.ceil());
        box_.y1 = box_.y1.min(c.y1.ceil());
        if box_.empty() {
            return;
        }
    }
    let k = dl.transform().length_scale();
    let (mut tw, mut th) = (0, 0);
    if k > 1.001 || k < 0.999 {
        tw = f2i(((box_.x1 - box_.x0) * k).ceil()).max(1);
        th = f2i(((box_.y1 - box_.y0) * k).ceil()).max(1);
    }
    let pass = dl.begin_layer(box_, tw, th, false, false, LayerKey::NONE);
    dl.need_stencil(pass);
    let uv = draw_shared().white_uv;
    let white = 0xFFFF_FFFFu32;
    // ---- the count: a fan of each contour, no colour ----
    dl.set_stencil(if rule == FillRule::Winding { StencilMode::FillNonZero } else { StencilMode::FillEvenOdd });
    dl.prim_begin();
    for ci in 0..p.contour_count() {
        let pts = points(p, ci);
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let base = dl.vtx_index();
        for &q in pts {
            dl.prim_vtx(q, uv, white);
        }
        for i in 1..n - 1 {
            dl.prim_idx(base);
            dl.prim_idx(base + i as DrawIdx);
            dl.prim_idx(base + i as DrawIdx + 1);
        }
    }
    dl.prim_end();
    // ---- the edge: a ring along every contour, outside the count ----
    dl.set_stencil(StencilMode::Fringe);
    dl.prim_begin();
    let h = f * 0.5;
    let mid = fade(col, 0.5);
    let none = col & 0x00FF_FFFF;
    let normal = |from: Vec2, to: Vec2| {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let l = (dx * dx + dy * dy).sqrt();
        if l > 1e-12 { Vec2::new(-dy / l, dx / l) } else { Vec2::new(0.0, 0.0) }
    };
    for ci in 0..p.contour_count() {
        let pts = points(p, ci);
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let base = dl.vtx_index();
        for i in 0..n {
            let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let (n0, n1) = (normal(a, b), normal(b, c));
            let mut m = Vec2::new((n0.x + n1.x) * 0.5, (n0.y + n1.y) * 0.5);
            // a miter, no more than four times the width at a spike
            let d2 = m.x * m.x + m.y * m.y;
            let s = if d2 > 1e-6 { (1.0 / d2).min(4.0) } else { 1.0 };
            m = Vec2::new(m.x * s * h, m.y * s * h);
            dl.prim_vtx(Vec2::new(b.x + m.x, b.y + m.y), uv, none);
            dl.prim_vtx(b, uv, mid);
            dl.prim_vtx(Vec2::new(b.x - m.x, b.y - m.y), uv, none);
        }
        for i in 0..n {
            let (l0, l1) = (base + (i * 3) as DrawIdx, base + (((i + 1) % n) * 3) as DrawIdx);
            for v in [l0, l0 + 1, l1 + 1, l0, l1 + 1, l1, l0 + 1, l0 + 2, l1 + 2, l0 + 1, l1 + 2, l1 + 1] {
                dl.prim_idx(v);
            }
        }
    }
    dl.prim_end();
    // ---- the cover: the shape's box, where the count is not 0 ----
    dl.set_stencil(if rule == FillRule::Winding { StencilMode::CoverNonZero } else { StencilMode::CoverEvenOdd });
    dl.add_rect_filled(lo, hi, col, crate::draw::Corners::default(), Flush::default());
    dl.set_stencil(StencilMode::None);
    dl.end_layer(pass, &EffectParams::default(), 1.0, None, None);
}
