//! RectangularGlow (dil_glow.h / .cpp).
//!
//! A soft glow around a rounded rectangle: an item whose box is the shape the glow is cast
//! by, and which paints outside it.
//!
//! A glow is the item's rounded outline, `spread` of the way out to its reach, blurred by
//! a Gaussian over the rest: its contours run parallel to the outline and it is half
//! strength on the box's edge when there is no spread. Measured in the width of one corner
//! cell, that depends on two numbers only -- spread, and the corner radius as a share of
//! the reach -- so one small table per pair is every such glow there is. A glow is then
//! nine rectangles -- the four corners and four sides of the fade, and the flat middle --
//! each showing the part of the table it needs. They go into the draw list like any other
//! shape, so a screen's glows are recorded and replayed with the subtree they are in, and
//! cost no layer.
//!
//! The tables are the frame thread's, as the atlas they sit on is (D16).

use crate::values::{Color, Rect, Vec2};
use rdil_render::draw::{Corners, DrawList, Flush, TextureId};
use rdil_render::font;
use rdil_render::gpu::{self, Format};
use std::cell::RefCell;

/// Lengths are px once rdilc has scaled them.
#[derive(Clone, Debug, PartialEq)]
pub struct RectangularGlow {
    pub glow_radius: f32,
    /// below 0: the same as glow_radius
    pub corner_radius: f32,
    pub spread: f32,
    pub color: Color,
}

impl Default for RectangularGlow {
    fn default() -> RectangularGlow {
        RectangularGlow { glow_radius: 0.0, corner_radius: -1.0, spread: 0.0, color: Color::rgba(255, 255, 255, 255) }
    }
}

/// How finely the table samples the profile. A spread this fine-grained is steep at worst
/// by a few texels, which the sampler smooths to about a pixel.
const LUT_SIZE: usize = 64;

#[derive(Clone, Copy)]
struct Lut {
    /// the spread, in hundredths
    spread_q: i32,
    /// the corner over the reach, in 32nds
    corner_q: i32,
    /// On the atlas's first page when it had room (font::pinned_block), so a glow is drawn
    /// in the same command as the rectangles and the text round it; a texture of its own
    /// otherwise.
    pinned: i32,
    tex: TextureId,
    /// the graphics context it was made in
    generation: i32,
}

/// Where a table is this frame: its texture and the map from a position in it (0..1 along
/// each axis) to texture coordinates.
#[derive(Clone, Copy, Default)]
struct LutAt {
    tex: TextureId,
    u0: f32,
    v0: f32,
    du: f32,
    dv: f32,
}

thread_local! {
    /// No glow is drawn while set (DIL's glows_off()): a popup in a window of its own that
    /// cannot be see-through, whose window casts the shadow instead.
    static GLOWS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn glows_off() -> bool {
    GLOWS_OFF.with(|g| g.get())
}

pub fn set_glows_off(on: bool) {
    GLOWS_OFF.with(|g| g.set(on));
}

thread_local! {
    static LUTS: RefCell<Vec<Lut>> = const { RefCell::new(Vec::new()) };
}


/// The width of a corner cell, in reaches: the quad's corner radius (the reach and the
/// corner), or the whole of the fade when that is wider.
fn cell_in_reaches(sp: f32, corner: f32) -> f32 {
    (1.0 + corner).max(2.0 * (1.0 - sp))
}

/// erf to 5e-4 (Abramowitz and Stegun 7.1.27), the same in DIL and rdil.
fn error_function(x: f32) -> f32 {
    let a = x.abs();
    let mut d = 1.0 + a * (0.278393 + a * (0.230389 + a * (0.000972 + a * 0.078108)));
    d *= d;
    let v = 1.0 - 1.0 / (d * d);
    if x < 0.0 { -v } else { v }
}

/// The table, for the spread `sp` and the corner radius `corner` as a share of the reach,
/// as bytes: the glow's alpha over one corner of its quad, texel (i, j) at i / (N - 1) of
/// the cell from the quad's left edge and j / (N - 1) from its top.
fn fill_lut(sp: f32, corner: f32) -> Vec<u8> {
    let cell = cell_in_reaches(sp, corner);
    let round = (1.0 + corner) / cell; // the quad's corner radius, in cells
    // how far inside the quad's outline the glow is at half strength; a texel and a half at
    // the least, which is a hard edge
    let half = ((1.0 - sp) / cell).max(1.5 / (LUT_SIZE - 1) as f32);
    let mut out = vec![0; LUT_SIZE * LUT_SIZE];
    for j in 0..LUT_SIZE {
        for i in 0..LUT_SIZE {
            let s = i as f32 / (LUT_SIZE - 1) as f32;
            let t = j as f32 / (LUT_SIZE - 1) as f32;
            let mut inside = s.min(t);
            if s < round && t < round {
                inside = round - (round - s).hypot(round - t);
            }
            // the Gaussian's integral, sigma half / 3.5: nothing left at the outline
            let z = 3.5 * (inside - half) / half;
            let u = 0.5 + 0.5 * error_function(z * std::f32::consts::FRAC_1_SQRT_2);
            out[j * LUT_SIZE + i] = (u.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    out
}

fn lut_at(l: &Lut) -> Option<LutAt> {
    if l.pinned >= 0 {
        let b = font::pinned_block_at(l.pinned)?;
        return Some(LutAt { tex: b.tex, u0: b.u0, v0: b.v0, du: b.du, dv: b.dv });
    }
    (l.tex != 0).then_some(LutAt { tex: l.tex, u0: 0.0, v0: 0.0, du: 1.0 / LUT_SIZE as f32, dv: 1.0 / LUT_SIZE as f32 })
}

fn lut_for(spread: f32, corner: f32) -> Option<LutAt> {
    let q = (spread * 100.0 + 0.5) as i32;
    let k = (corner * 32.0 + 0.5) as i32;
    let generation = gpu::generation();
    LUTS.with(|luts| {
        let mut luts = luts.borrow_mut();
        if let Some(l) = luts.iter_mut().find(|l| l.spread_q == q && l.corner_q == k) {
            // A block of the atlas is re-uploaded with its page; a texture of its own is
            // made again in a new context.
            if l.pinned < 0 && (l.tex == 0 || l.generation != generation) {
                l.tex = gpu::create_texture(LUT_SIZE as i32, LUT_SIZE as i32, Format::R8, Some(&fill_lut(q as f32 / 100.0, k as f32 / 32.0)));
                l.generation = generation;
            }
            return lut_at(l);
        }
        let px = fill_lut(q as f32 / 100.0, k as f32 / 32.0);
        let mut l = Lut { spread_q: q, corner_q: k, pinned: -1, tex: 0, generation: -1 };
        match font::pinned_block(LUT_SIZE as i32, LUT_SIZE as i32, &px) {
            Some(at) => l.pinned = at,
            None => {
                l.tex = gpu::create_texture(LUT_SIZE as i32, LUT_SIZE as i32, Format::R8, Some(&px));
                l.generation = generation;
            }
        }
        luts.push(l);
        lut_at(&l)
    })
}

/// The texture coordinate of the table's texel centre for a position `s` in 0..1 along it,
/// where the table is.
fn lut_u(t: &LutAt, s: f32) -> f32 {
    t.u0 + (s * (LUT_SIZE - 1) as f32 + 0.5) * t.du
}
fn lut_v(t: &LutAt, s: f32) -> f32 {
    t.v0 + (s * (LUT_SIZE - 1) as f32 + 0.5) * t.dv
}

/// One axis: where the cells begin and end, and the table position at each end.
struct Span {
    /// cell edges, from the axis's start
    at: [f32; 4],
    /// the table position at each edge; a cell reads s[i]..s[i+1]
    s: [f32; 4],
    cells: usize,
}

fn make_span(len: f32, fade: f32) -> Span {
    if fade * 2.0 < len {
        Span { cells: 3, at: [0.0, fade, len - fade, len], s: [0.0, 1.0, 1.0, 0.0] }
    } else {
        // The fades meet before either reaches full strength.
        let mid = len * 0.5 / fade;
        Span { cells: 2, at: [0.0, len * 0.5, len, len], s: [0.0, mid, 0.0, 0.0] }
    }
}

impl RectangularGlow {
    /// How far past the box its quad reaches: glowRadius and the corner radius, which is at
    /// most half the shorter side plus glowRadius.
    fn reach(&self, frame: Rect) -> f32 {
        let glow = self.glow_radius.max(0.0);
        let most = (frame.w.min(frame.h) * 0.5).max(0.0) + glow;
        let corner = if self.corner_radius < 0.0 { glow } else { self.corner_radius.min(most) };
        glow + corner
    }

    /// How far past its frame it paints (what a popup's own window leaves room for).
    pub fn paint_outset(&self, frame: Rect, visible: bool) -> f32 {
        if visible && self.color.opaque() { self.reach(frame) } else { 0.0 }
    }

    pub(crate) fn paint(&self, frame: Rect, visible: bool, dl: &mut DrawList) {
        if !visible || glows_off() || !self.color.opaque() || frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        let out = self.reach(frame);
        let color = self.color.u32();
        if !(out > 0.0) {
            dl.add_rect_filled(frame.tl(), frame.br(), color, Corners::default(), Flush::default());
            return;
        }
        let sp = (self.spread.clamp(0.0, 1.0) * 100.0 + 0.5) as i32 as f32 / 100.0;
        // the corner's share of the reach, on the table's grid
        let corner = ((out - self.glow_radius.max(0.0)) / out * 32.0 + 0.5) as i32 as f32 / 32.0;
        let Some(t) = lut_for(sp, corner) else { return };

        let cell = out * cell_in_reaches(sp, corner);
        let from = Vec2::new(frame.x - out, frame.y - out);
        let x = make_span(frame.w + 2.0 * out, cell);
        let y = make_span(frame.h + 2.0 * out, cell);
        for j in 0..y.cells {
            for i in 0..x.cells {
                dl.add_image(
                    t.tex,
                    Vec2::new(from.x + x.at[i], from.y + y.at[j]),
                    Vec2::new(from.x + x.at[i + 1], from.y + y.at[j + 1]),
                    Vec2::new(lut_u(&t, x.s[i]), lut_v(&t, y.s[j])),
                    Vec2::new(lut_u(&t, x.s[i + 1]), lut_v(&t, y.s[j + 1])),
                    color,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_and_the_spans() {
        let t = fill_lut(0.0, 0.5);
        assert_eq!((t[0], t[LUT_SIZE * LUT_SIZE - 1]), (0, 255)); // nothing at the edge, all of it inside
        let hard = fill_lut(1.0, 0.5); // spread 1: a hard edge
        assert_eq!((hard[0], hard[LUT_SIZE * LUT_SIZE - 1]), (0, 255));
        let wide = make_span(100.0, 10.0);
        assert_eq!((wide.cells, wide.at, wide.s), (3, [0.0, 10.0, 90.0, 100.0], [0.0, 1.0, 1.0, 0.0]));
        let tight = make_span(10.0, 20.0); // the fades meet half way up
        assert_eq!((tight.cells, tight.at[1], tight.s[1]), (2, 5.0, 0.25));
        // the corner defaults to the glow's reach, and never passes half the box and the reach
        let g = RectangularGlow { glow_radius: 8.0, ..Default::default() };
        let frame = Rect::new(0.0, 0.0, 120.0, 48.0);
        assert_eq!(g.paint_outset(frame, true), 16.0);
        assert_eq!(g.paint_outset(frame, false), 0.0);
        let big = RectangularGlow { glow_radius: 4.0, corner_radius: 500.0, ..Default::default() };
        assert_eq!(big.paint_outset(frame, true), 4.0 + 28.0);
    }
}
