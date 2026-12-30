//! The software renderer (DIL's dil_soft.cpp): a draw list drawn on the CPU.
//!
//! What a build with the `soft` feature draws with, in place of a GPU backend: the targets
//! with no GPU to speak of, and anywhere a picture is wanted with no graphics context. It
//! draws items (draw/mod.rs, "Items") a row at a time: a rectangle is a span, a glyph a row
//! of its bitmap, a rounded rectangle and a polygon the coverage of each pixel worked out.
//! Layers are drawn into buffers of their own first, deepest first, and their effects run
//! over those: every built-in one. A ShaderEffect's own shader is GLSL and is not run: its
//! source is drawn as it is.
//!
//! A target need not hold the whole frame. One that holds some rows of it (a band) is drawn
//! alone: `frame_begin()`, `draw_band()` for each band, `frame_end()`.
//!
//! Everything is premultiplied, as on a GPU: a colour is 0xAABBGGRR with its channels
//! already scaled by its alpha, a texture's texels likewise, and a layer's buffer is those
//! four bytes a pixel. No `unsafe`: pixels are read and written through slices.

use super::{Format, FrameStats};
use crate::draw::*;
use std::cell::RefCell;

/// How a target's pixels are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// r, g, b, a in memory, premultiplied: a layer's own, and a picture read back
    Rgba8888,
    /// b, g, r, x in memory: a DRM dumb buffer's XRGB8888, a Windows DIB section
    Bgrx8888,
    /// one 16-bit word a pixel, low byte first: a small panel's
    Rgb565,
}

impl PixelFormat {
    pub fn bytes(self) -> usize {
        if self == PixelFormat::Rgb565 { 2 } else { 4 }
    }
}

/// Where a frame, or some rows of one, is drawn.
#[derive(Debug)]
pub struct Target<'a> {
    pub pixels: &'a mut [u8],
    /// pixels a row held
    pub width: i32,
    /// rows held
    pub height: i32,
    /// bytes from one row to the next
    pub stride: usize,
    pub format: PixelFormat,
    /// which row of the frame the first row held is
    pub y0: i32,
    /// ...and which column the first pixel of a row: a band may be part of the width
    pub x0: i32,
}

// ---- pixels ----

/// x * a / 255, rounded, exactly, for bytes.
#[inline]
fn mul8(x: u32, a: u32) -> u32 {
    let t = x * a + 128;
    (t + (t >> 8)) >> 8
}

/// All four channels of `c` by a / 255, two at a time.
#[inline]
fn scale_px(c: u32, a: u32) -> u32 {
    let mut rb = (c & 0x00FF_00FF) * a + 0x0080_0080;
    rb = ((rb + ((rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF;
    let mut ag = ((c >> 8) & 0x00FF_00FF) * a + 0x0080_0080;
    ag = (ag + ((ag >> 8) & 0x00FF_00FF)) & 0xFF00_FF00;
    rb | ag
}

/// Channel by channel, a * b / 255.
#[inline]
fn mul_px(a: u32, b: u32) -> u32 {
    if b == 0xFFFF_FFFF {
        return a;
    }
    mul8(a & 0xFF, b & 0xFF) | (mul8((a >> 8) & 0xFF, (b >> 8) & 0xFF) << 8) | (mul8((a >> 16) & 0xFF, (b >> 16) & 0xFF) << 16) | (mul8(a >> 24, b >> 24) << 24)
}

/// `s` over `d`, both premultiplied.
#[inline]
fn over(d: u32, s: u32) -> u32 {
    s.wrapping_add(scale_px(d, 255 - (s >> 24)))
}

/// Between two pixels, t of 256.
#[inline]
fn lerp_px(a: u32, b: u32, t: u32) -> u32 {
    let rb = (((a & 0x00FF_00FF) * (256 - t) + (b & 0x00FF_00FF) * t) >> 8) & 0x00FF_00FF;
    let ag = (((a >> 8) & 0x00FF_00FF) * (256 - t) + ((b >> 8) & 0x00FF_00FF) * t) & 0xFF00_FF00;
    rb | ag
}

#[inline]
fn q8(v: f32) -> u32 {
    if v <= 0.0 {
        0
    } else if v >= 1.0 {
        255
    } else {
        (v * 255.0 + 0.5) as u32
    }
}

#[inline]
fn pack4(r: f32, g: f32, b: f32, a: f32) -> u32 {
    q8(r) | (q8(g) << 8) | (q8(b) << 16) | (q8(a) << 24)
}

#[inline]
fn to565(c: u32) -> u16 {
    ((((c & 0xFF) >> 3) << 11) | ((((c >> 8) & 0xFF) >> 2) << 5) | (((c >> 16) & 0xFF) >> 3)) as u16
}

#[inline]
fn from565(p: u16) -> u32 {
    let (r, g, b) = (((p >> 11) & 0x1F) as u32, ((p >> 5) & 0x3F) as u32, (p & 0x1F) as u32);
    ((r << 3) | (r >> 2)) | (((g << 2) | (g >> 4)) << 8) | (((b << 3) | (b >> 2)) << 16) | 0xFF00_0000
}

#[inline]
fn swap_rb(c: u32) -> u32 {
    (c & 0xFF00_FF00) | ((c & 0xFF) << 16) | ((c >> 16) & 0xFF)
}

#[inline]
fn rd32(p: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]])
}
#[inline]
fn wr32(p: &mut [u8], i: usize, v: u32) {
    p[i..i + 4].copy_from_slice(&v.to_le_bytes());
}
#[inline]
fn rd16(p: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([p[i], p[i + 1]])
}
#[inline]
fn wr16(p: &mut [u8], i: usize, v: u16) {
    p[i..i + 2].copy_from_slice(&v.to_le_bytes());
}

/// Where a pass is drawn: a target, or a layer's buffer. Coordinates handed to the span
/// writers are the frame's columns and rows; `row0` and `col0` are the frame's row and
/// column the buffer's first pixel is (a band; 0 for a layer).
struct Dest<'a> {
    px: &'a mut [u8],
    stride: usize,
    fmt: PixelFormat,
    w: i32,
    h: i32,
    row0: i32,
    col0: i32,
    /// the list's coordinates of the buffer's corner
    ox: f32,
    oy: f32,
    /// w * h, for stencil-then-cover fills; a layer's only
    stencil: Option<&'a mut [u8]>,
    blend: BlendMode,
}

impl Dest<'_> {
    /// The byte a pixel begins at.
    #[inline]
    fn at(&self, x: i32, y: i32) -> usize {
        (y - self.row0) as usize * self.stride + (x - self.col0) as usize * self.fmt.bytes()
    }
}

/// A whole pixel's range.
#[derive(Clone, Copy, Default)]
struct Sc {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

/// Rows being put together, kept between calls so a frame allocates nothing once grown.
#[derive(Default)]
struct Scratch {
    row: Vec<u32>,
    row2: Vec<u32>,
    cov: Vec<u8>,
    accum: Vec<f32>,
}

fn load_row(d: &Dest, y: i32, x0: i32, out: &mut [u32]) {
    let at = d.at(x0, y);
    match d.fmt {
        PixelFormat::Rgba8888 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = rd32(d.px, at + i * 4);
            }
        }
        PixelFormat::Bgrx8888 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = swap_rb(rd32(d.px, at + i * 4)) | 0xFF00_0000;
            }
        }
        PixelFormat::Rgb565 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = from565(rd16(d.px, at + i * 2));
            }
        }
    }
}

fn store_row(d: &mut Dest, y: i32, x0: i32, inp: &[u32]) {
    let at = d.at(x0, y);
    match d.fmt {
        PixelFormat::Rgba8888 => {
            for (i, &v) in inp.iter().enumerate() {
                wr32(d.px, at + i * 4, v);
            }
        }
        PixelFormat::Bgrx8888 => {
            for (i, &v) in inp.iter().enumerate() {
                wr32(d.px, at + i * 4, swap_rb(v) | 0xFF00_0000);
            }
        }
        PixelFormat::Rgb565 => {
            for (i, &v) in inp.iter().enumerate() {
                wr16(d.px, at + i * 2, to565(v));
            }
        }
    }
}

// ---- blend modes ----
//
// Source-over is done in place by the span writers below. Every other mode reads the
// destination back, a row at a time, and works in floats: a layer drawn back with
// layer.blendMode, or a Canvas's composite operation, never most of a frame.

fn lum3(c: &[f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

fn clip_color(c: &mut [f32; 3]) {
    let l = lum3(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0.0 {
        for v in c.iter_mut() {
            *v = l + (*v - l) * l / (l - n).max(0.00001);
        }
    }
    if x > 1.0 {
        for v in c.iter_mut() {
            *v = l + (*v - l) * (1.0 - l) / (x - l).max(0.00001);
        }
    }
}

fn set_lum(c: &[f32; 3], l: f32) -> [f32; 3] {
    let dl = l - lum3(c);
    let mut o = [c[0] + dl, c[1] + dl, c[2] + dl];
    clip_color(&mut o);
    o
}

fn sat3(c: &[f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: &[f32; 3], s: f32) -> [f32; 3] {
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let f = |v: f32| if x > n { (v - n) * s / (x - n) } else { 0.0 };
    [f(c[0]), f(c[1]), f(c[2])]
}

fn soft_light(s: f32, d: f32) -> f32 {
    let dd = if d <= 0.25 { ((16.0 * d - 12.0) * d + 4.0) * d } else { d.sqrt() };
    if s <= 0.5 { d - (1.0 - 2.0 * s) * d * (1.0 - d) } else { d + (2.0 * s - 1.0) * (dd - d) }
}
fn hard_light(s: f32, d: f32) -> f32 {
    if s <= 0.5 { 2.0 * s * d } else { 1.0 - 2.0 * (1.0 - s) * (1.0 - d) }
}
fn dodge(s: f32, d: f32) -> f32 {
    if d <= 0.0 {
        0.0
    } else if s < 1.0 {
        (d / (1.0 - s)).min(1.0)
    } else {
        1.0
    }
}
fn burn(s: f32, d: f32) -> f32 {
    if d >= 1.0 {
        1.0
    } else if s > 0.0 {
        1.0 - ((1.0 - d) / s).min(1.0)
    } else {
        0.0
    }
}

/// The W3C compositing spec's blend functions, on straight colour: `s` the source, `d`
/// the backdrop (rdil-shaders' blend shader).
fn blend_fn(m: BlendMode, s: &[f32; 3], d: &[f32; 3]) -> [f32; 3] {
    let each = |f: fn(f32, f32) -> f32| [f(s[0], d[0]), f(s[1], d[1]), f(s[2], d[2])];
    let b = match m {
        BlendMode::Darken => each(f32::min),
        BlendMode::Lighten => each(f32::max),
        BlendMode::Overlay => each(|s, d| hard_light(d, s)),
        BlendMode::SoftLight => each(soft_light),
        BlendMode::HardLight => each(hard_light),
        BlendMode::ColorDodge => each(dodge),
        BlendMode::ColorBurn => each(burn),
        BlendMode::Difference => each(|s, d| (s - d).abs()),
        BlendMode::Exclusion => each(|s, d| s + d - 2.0 * s * d),
        BlendMode::Hue => set_lum(&set_sat(s, sat3(d)), lum3(d)),
        BlendMode::Saturation => set_lum(&set_sat(d, sat3(s)), lum3(d)),
        BlendMode::Color => set_lum(s, lum3(d)),
        BlendMode::Luminosity => set_lum(d, lum3(s)),
        _ => *s,
    };
    [b[0].clamp(0.0, 1.0), b[1].clamp(0.0, 1.0), b[2].clamp(0.0, 1.0)]
}

fn factor(f: BlendFactor, sa: f32, da: f32) -> f32 {
    match f {
        BlendFactor::Zero => 0.0,
        BlendFactor::One => 1.0,
        BlendFactor::SrcAlpha => sa,
        BlendFactor::OneMinusSrcAlpha => 1.0 - sa,
        BlendFactor::DstAlpha => da,
        BlendFactor::OneMinusDstAlpha => 1.0 - da,
    }
}

fn blend_px(m: BlendMode, dst: u32, src: u32) -> u32 {
    let ch = |c: u32, i: u32| ((c >> (i * 8)) & 0xFF) as f32 / 255.0;
    let s = [ch(src, 0), ch(src, 1), ch(src, 2), ch(src, 3)];
    let d = [ch(dst, 0), ch(dst, 1), ch(dst, 2), ch(dst, 3)];
    let mut o = [0.0f32; 4];
    if m == BlendMode::Add {
        for i in 0..4 {
            o[i] = s[i] + d[i];
        }
    } else if m == BlendMode::Multiply {
        for i in 0..3 {
            o[i] = s[i] * d[i] + d[i] * (1.0 - s[3]);
        }
        o[3] = s[3] + d[3] * (1.0 - s[3]);
    } else if m == BlendMode::Screen {
        for i in 0..3 {
            o[i] = s[i] + d[i] * (1.0 - s[i]);
        }
        o[3] = s[3] + d[3] * (1.0 - s[3]);
    } else if let Some((fs, fd)) = porter_duff(m) {
        let (ks, kd) = (factor(fs, s[3], d[3]), factor(fd, s[3], d[3]));
        for i in 0..4 {
            o[i] = s[i] * ks + d[i] * kd;
        }
    } else {
        let un = |c: &[f32; 4], i: usize| if c[3] > 0.0001 { c[i] / c[3] } else { 0.0 };
        let sc = [un(&s, 0), un(&s, 1), un(&s, 2)];
        let dc = [un(&d, 0), un(&d, 1), un(&d, 2)];
        let b = blend_fn(m, &sc, &dc);
        for i in 0..3 {
            o[i] = (1.0 - d[3]) * s[i] + (1.0 - s[3]) * d[i] + s[3] * d[3] * b[i];
        }
        o[3] = s[3] + d[3] - s[3] * d[3];
    }
    pack4(o[0], o[1], o[2], o[3])
}

fn span_mode(d: &mut Dest, back: &mut Vec<u32>, y: i32, x0: i32, src: &[u32]) {
    let n = src.len();
    if back.len() < n {
        back.resize(n, 0);
    }
    load_row(d, y, x0, &mut back[..n]);
    for i in 0..n {
        back[i] = blend_px(d.blend, back[i], src[i]);
    }
    store_row(d, y, x0, &back[..n]);
}

// ---- the span writers ----

/// Source pixels over the row, from column x0.
fn span_pixels(d: &mut Dest, back: &mut Vec<u32>, y: i32, x0: i32, src: &[u32]) {
    if src.is_empty() {
        return;
    }
    if d.blend != BlendMode::Normal {
        span_mode(d, back, y, x0, src);
        return;
    }
    let at = d.at(x0, y);
    match d.fmt {
        PixelFormat::Rgba8888 => {
            for (i, &s) in src.iter().enumerate() {
                let a = s >> 24;
                if a == 255 {
                    wr32(d.px, at + i * 4, s);
                } else if s != 0 {
                    let o = rd32(d.px, at + i * 4);
                    wr32(d.px, at + i * 4, over(o, s));
                }
            }
        }
        PixelFormat::Bgrx8888 => {
            for (i, &s) in src.iter().enumerate() {
                let a = s >> 24;
                if a == 255 {
                    wr32(d.px, at + i * 4, swap_rb(s));
                } else if s != 0 {
                    let o = swap_rb(rd32(d.px, at + i * 4)) | 0xFF00_0000;
                    wr32(d.px, at + i * 4, swap_rb(over(o, s)) | 0xFF00_0000);
                }
            }
        }
        PixelFormat::Rgb565 => {
            for (i, &s) in src.iter().enumerate() {
                let a = s >> 24;
                if a == 255 {
                    wr16(d.px, at + i * 2, to565(s));
                } else if s != 0 {
                    let o = from565(rd16(d.px, at + i * 2));
                    wr16(d.px, at + i * 2, to565(over(o, s)));
                }
            }
        }
    }
}

/// One colour over columns x0..x1 of the row.
fn span_solid(d: &mut Dest, sx: &mut Scratch, y: i32, x0: i32, x1: i32, c: u32) {
    if x1 <= x0 {
        return;
    }
    let n = (x1 - x0) as usize;
    if d.blend != BlendMode::Normal {
        if sx.row.len() < n {
            sx.row.resize(n, 0);
        }
        sx.row[..n].fill(c);
        let Scratch { row, row2, .. } = sx;
        span_mode(d, row2, y, x0, &row[..n]);
        return;
    }
    if c == 0 {
        return;
    }
    let a = c >> 24;
    let at = d.at(x0, y);
    match d.fmt {
        PixelFormat::Rgba8888 => {
            for i in 0..n {
                let v = if a == 255 { c } else { over(rd32(d.px, at + i * 4), c) };
                wr32(d.px, at + i * 4, v);
            }
        }
        PixelFormat::Bgrx8888 => {
            let s = swap_rb(c);
            for i in 0..n {
                let v = if a == 255 { s } else { over(rd32(d.px, at + i * 4) | 0xFF00_0000, s) | 0xFF00_0000 };
                wr32(d.px, at + i * 4, v);
            }
        }
        PixelFormat::Rgb565 => {
            let s5 = to565(c);
            for i in 0..n {
                let v = if a == 255 { s5 } else { to565(over(from565(rd16(d.px, at + i * 2)), c)) };
                wr16(d.px, at + i * 2, v);
            }
        }
    }
}

/// One colour through a row of coverage (a glyph's, a polygon's).
fn span_cover(d: &mut Dest, row: &mut Vec<u32>, back: &mut Vec<u32>, y: i32, x0: i32, cov: &[u8], c: u32) {
    let n = cov.len();
    if n == 0 {
        return;
    }
    if d.blend != BlendMode::Normal {
        if row.len() < n {
            row.resize(n, 0);
        }
        for i in 0..n {
            row[i] = scale_px(c, cov[i] as u32);
        }
        span_mode(d, back, y, x0, &row[..n]);
        return;
    }
    let opaque = (c >> 24) == 255;
    let at = d.at(x0, y);
    match d.fmt {
        PixelFormat::Rgba8888 => {
            for (i, &k) in cov.iter().enumerate() {
                let k = k as u32;
                if k == 0 {
                    continue;
                }
                let v = if k == 255 && opaque { c } else { over(rd32(d.px, at + i * 4), scale_px(c, k)) };
                wr32(d.px, at + i * 4, v);
            }
        }
        PixelFormat::Bgrx8888 => {
            let s = swap_rb(c);
            for (i, &k) in cov.iter().enumerate() {
                let k = k as u32;
                if k == 0 {
                    continue;
                }
                let v = if k == 255 && opaque { s } else { over(rd32(d.px, at + i * 4) | 0xFF00_0000, scale_px(s, k)) | 0xFF00_0000 };
                wr32(d.px, at + i * 4, v);
            }
        }
        PixelFormat::Rgb565 => {
            let s5 = to565(c);
            for (i, &k) in cov.iter().enumerate() {
                let k = k as u32;
                if k == 0 {
                    continue;
                }
                let v = if k == 255 && opaque { s5 } else { to565(over(from565(rd16(d.px, at + i * 2)), scale_px(c, k))) };
                wr16(d.px, at + i * 2, v);
            }
        }
    }
}

// ---- textures ----

/// One level of a mipmap chain: premultiplied RGBA, half the level before each way.
#[derive(Default)]
struct Mip {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

/// Every level under `px` (w x h, RGBA), each the average of four texels of the one
/// before -- right for premultiplied pixels -- down to one texel.
fn build_mips(px: &[u8], w: i32, h: i32) -> Vec<Mip> {
    let mut out: Vec<Mip> = Vec::new();
    let (mut sw, mut sh) = (w, h);
    while sw > 1 || sh > 1 {
        let (mw, mh) = (if sw > 1 { sw / 2 } else { 1 }, if sh > 1 { sh / 2 } else { 1 });
        let mut m = Mip { w: mw, h: mh, px: vec![0u8; mw as usize * mh as usize * 4] };
        {
            let src: &[u8] = out.last().map_or(px, |l| &l.px);
            for y in 0..mh {
                let y0 = (y * 2).min(sh - 1);
                let y1 = (y * 2 + 1).min(sh - 1);
                for x in 0..mw {
                    let x0 = (x * 2).min(sw - 1);
                    let x1 = (x * 2 + 1).min(sw - 1);
                    let i = |xx: i32, yy: i32| (yy as usize * sw as usize + xx as usize) * 4;
                    let (a, b, c, d) = (i(x0, y0), i(x1, y0), i(x0, y1), i(x1, y1));
                    let o = (y as usize * mw as usize + x as usize) * 4;
                    for k in 0..4 {
                        m.px[o + k] = ((src[a + k] as u32 + src[b + k] as u32 + src[c + k] as u32 + src[d + k] as u32 + 2) >> 2) as u8;
                    }
                }
            }
        }
        sw = mw;
        sh = mh;
        out.push(m);
    }
    out
}

#[derive(Default)]
struct Texture {
    w: i32,
    h: i32,
    /// 1: R8, read as (r, r, r, r); 4: premultiplied RGBA; 0: no texture
    bpp: usize,
    /// its own copy, or the program's pixels where they lie (create_texture_view())
    px: std::borrow::Cow<'static, [u8]>,
    mips: Vec<Mip>,
}

/// What is sampled: a texture, or a layer's buffer. `sw`, `sh`: how many of its pixels uv
/// 0..1 spans -- its own size, but for a layer whose box is not a whole number of pixels.
#[derive(Clone, Copy)]
struct Image<'a> {
    px: &'a [u8],
    w: i32,
    h: i32,
    bpp: usize,
    sw: f32,
    sh: f32,
    mips: &'a [Mip],
}

impl Image<'_> {
    const NONE: Image<'static> = Image { px: &[], w: 0, h: 0, bpp: 4, sw: 0.0, sh: 0.0, mips: &[] };
    fn ok(&self) -> bool {
        !self.px.is_empty() && self.w > 0 && self.h > 0
    }
}

#[inline]
fn texel(im: &Image, x: i32, y: i32) -> u32 {
    let x = x.clamp(0, im.w - 1) as usize;
    let y = y.clamp(0, im.h - 1) as usize;
    if im.bpp == 1 {
        return im.px[y * im.w as usize + x] as u32 * 0x0101_0101;
    }
    rd32(im.px, (y * im.w as usize + x) * 4)
}

/// The texture at (u, v), filtered between texels and held at its edges.
fn sample(im: &Image, u: f32, v: f32, nearest: bool) -> u32 {
    if !im.ok() {
        return 0;
    }
    let (fx, fy) = (u * im.sw, v * im.sh);
    if nearest {
        return texel(im, fx.floor() as i32, fy.floor() as i32);
    }
    let (tx, ty) = (fx - 0.5, fy - 0.5);
    let (bx, by) = (tx.floor(), ty.floor());
    let (x, y) = (bx as i32, by as i32);
    let (wx, wy) = (((tx - bx) * 256.0) as u32, ((ty - by) * 256.0) as u32);
    let a = lerp_px(texel(im, x, y), texel(im, x + 1, y), wx);
    let b = lerp_px(texel(im, x, y + 1), texel(im, x + 1, y + 1), wx);
    lerp_px(a, b, wy)
}

/// Level `i` of a mipmapped image: itself, or one of the levels under it.
fn mip_level<'a>(im: &Image<'a>, i: usize) -> Image<'a> {
    if i == 0 {
        return *im;
    }
    let m = &im.mips[i - 1];
    Image { px: &m.px, w: m.w, h: m.h, bpp: 4, sw: im.sw * m.w as f32 / im.w as f32, sh: im.sh * m.h as f32 / im.h as f32, mips: &[] }
}

/// The texture drawn `footprint` texels a pixel: between the two levels whose texels are
/// nearest a pixel's size, as a GPU filters trilinearly.
fn sample_mip(im: &Image, u: f32, v: f32, footprint: f32) -> u32 {
    if im.mips.is_empty() || !(footprint > 1.0) {
        return sample(im, u, v, false);
    }
    let l = footprint.log2();
    let n = im.mips.len();
    let l0 = (l as usize).min(n);
    let a = sample(&mip_level(im, l0), u, v, false);
    if l0 >= n {
        return a;
    }
    lerp_px(a, sample(&mip_level(im, l0 + 1), u, v, false), ((l - l0 as f32) * 256.0) as u32)
}

// ---- what a pixel is coloured with ----
//
// The main shader and its variants (rdil-shaders), each the same sum on the CPU. `col` is
// what a vertex colour is to them: premultiplied.

struct Shader<'a> {
    variant: Variant,
    /// the variant's sixteen numbers
    p: Option<&'a [f32; 16]>,
    tex: Image<'a>,
    tex1: Image<'a>,
    nearest: bool,
    /// the atlas's white texel: the colour as it is
    solid: bool,
    /// Sampler::Mipmap, over a texture that has its levels
    mip: bool,
    // how far uv moves from one pixel to the next, across and down
    ux: f32,
    vx: f32,
    uy: f32,
    vy: f32,
}

fn grad_t(p: &[f32; 16], px: f32, py: f32) -> f32 {
    let mut t = px;
    if p[0] > 1.5 {
        let a = (-py).atan2(px) * 0.159_154_94 - p[3];
        t = a - a.floor();
    } else if p[0] > 0.5 {
        let (fx, fy, fr) = (p[4], p[5], p[6]);
        let (dx, dy) = (-fx, -fy);
        let (pdx, pdy) = (px - fx, py - fy);
        let dr = 1.0 - fr;
        let a = dx * dx + dy * dy - dr * dr;
        let b = pdx * dx + pdy * dy + fr * dr;
        let c = pdx * pdx + pdy * pdy - fr * fr;
        if a.abs() < 0.00001 {
            t = if b.abs() > 0.00001 { c / (2.0 * b) } else { -100000.0 };
        } else {
            let disc = b * b - a * c;
            if disc < 0.0 {
                t = -100000.0;
            } else {
                let s = disc.sqrt();
                let (t1, t2) = ((b + s) / a, (b - s) / a);
                t = t1.max(t2);
                if fr + t * dr < 0.0 {
                    t = t1.min(t2);
                }
            }
        }
        if t > -99999.0 && fr + t * dr < 0.0 {
            t = -100000.0;
        }
    }
    t
}

fn erf_approx(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * a);
    let y = ((((1.061_405_4 * t - 1.453_152_1) * t + 1.421_413_8) * t - 0.284_496_72) * t + 0.254_829_6) * t;
    let r = 1.0 - y * (-a * a).exp();
    if x < 0.0 { -r } else { r }
}
fn cdf(t: f32) -> f32 {
    (0.5 + 0.5 * 1.002_707_1 * erf_approx(t * 0.707_106_77)).clamp(0.0, 1.0)
}
fn inset_of(d: f32, r: f32) -> f32 {
    r - (r * r - d * d).max(0.0).sqrt()
}
#[inline]
fn clamp01(v: f32) -> f32 {
    if v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}
fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

/// The signed distance from (px, py) to a rounded rectangle about (cx, cy), half sizes
/// (hx, hy), radii r (tl, tr, br, bl): under 0 inside.
#[inline]
fn round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: &[f32]) -> f32 {
    let mut rad = if px < cx {
        if py < cy { r[0] } else { r[3] }
    } else if py < cy {
        r[1]
    } else {
        r[2]
    };
    let m = if hx < hy { hx } else { hy };
    rad = if rad < 0.0 {
        0.0
    } else if rad > m {
        m
    } else {
        rad
    };
    let (qx, qy) = ((px - cx).abs() - hx + rad, (py - cy).abs() - hy + rad);
    let (ax, ay) = (if qx > 0.0 { qx } else { 0.0 }, if qy > 0.0 { qy } else { 0.0 });
    let inn = if qx > qy { qx } else { qy };
    (ax * ax + ay * ay).sqrt() + (if inn < 0.0 { inn } else { 0.0 }) - rad
}

fn shade(s: &Shader, u: f32, v: f32, col: u32) -> u32 {
    if let Some(p) = s.p {
        match s.variant {
            Variant::Gradient => {
                let mut t = grad_t(p, u, v);
                if t < -99999.0 {
                    return 0;
                }
                if p[1] > 1.5 {
                    t -= t.floor();
                } else if p[1] > 0.5 {
                    let m = t - 2.0 * (t * 0.5).floor();
                    t = if m > 1.0 { 2.0 - m } else { m };
                }
                t = clamp01(t);
                return scale_px(sample(&s.tex, t * 0.996_093_75 + 0.001_953_125, p[2], false), col >> 24);
            }
            Variant::RoundClip => {
                let (px, py) = (u * p[8], v * p[9]);
                let d = round_box(px, py, (p[0] + p[2]) * 0.5, (p[1] + p[3]) * 0.5, (p[2] - p[0]) * 0.5, (p[3] - p[1]) * 0.5, &p[4..8]);
                let k = clamp01(0.5 - d / p[10].max(0.0001));
                if k <= 0.0 {
                    return 0;
                }
                return scale_px(sample(&s.tex, u, v, s.nearest), ((col >> 24) as f32 * k + 0.5) as u32);
            }
            Variant::ColorMatrix => {
                let t = sample(&s.tex, u, v, s.nearest);
                let pa = (t >> 24) as f32 / 255.0;
                if pa <= 0.0 {
                    return 0;
                }
                let c = [(t & 0xFF) as f32 / 255.0 / pa, ((t >> 8) & 0xFF) as f32 / 255.0 / pa, ((t >> 16) & 0xFF) as f32 / 255.0 / pa];
                let mut o = [0.0f32; 3];
                for i in 0..3 {
                    o[i] = clamp01(p[i * 4] * c[0] + p[i * 4 + 1] * c[1] + p[i * 4 + 2] * c[2] + p[i * 4 + 3]);
                    if p[12] != 1.0 {
                        o[i] = o[i].powf(p[12]);
                    }
                }
                return mul_px(pack4(o[0] * pa, o[1] * pa, o[2] * pa, pa), col);
            }
            Variant::OpacityMask => {
                let m = (sample(&s.tex1, u * p[10] + p[8], v * p[11] + p[9], false) >> 24) as f32 / 255.0;
                let mut k = m;
                if p[5] < 0.5 {
                    k = smooth(p[0], p[1], m) * smooth(p[2], p[3], 1.0 - m);
                    if p[4] > 0.5 {
                        k = 1.0 - k;
                    }
                }
                return scale_px(mul_px(sample(&s.tex, u, v, s.nearest), col), (clamp01(k) * 255.0 + 0.5) as u32);
            }
            Variant::InnerShadow => {
                let src = sample(&s.tex1, u, v, false);
                let b = (sample(&s.tex, u - p[4], v - p[5], false) >> 24) as f32 / 255.0;
                let ia = p[3] * (1.0 - b);
                let sa = (src >> 24) as f32 / 255.0;
                let ch = |i: u32| ((src >> (i * 8)) & 0xFF) as f32 / 255.0 * (1.0 - ia) + p[i as usize] * ia * sa;
                return mul_px(pack4(ch(0), ch(1), ch(2), sa), col);
            }
            Variant::Pattern => {
                if (p[0] <= 0.5 && !(0.0..=1.0).contains(&u)) || (p[1] <= 0.5 && !(0.0..=1.0).contains(&v)) {
                    return 0;
                }
                return scale_px(sample(&s.tex, u - u.floor(), v - v.floor(), s.nearest), col >> 24);
            }
            Variant::BoxShadow => {
                let (hx, hy) = (p[0], p[1]);
                let sg = p[2].max(0.0001);
                let y0 = (v - 3.0 * sg).max(-hy).min(hy);
                let y1 = (v + 3.0 * sg).max(-hy).min(hy);
                let st = (y1 - y0) / 12.0;
                let (mut y, mut a) = (y0 + st * 0.5, 0.0f32);
                for _ in 0..12 {
                    let hl = hx - inset_of((p[4] - hy - y).max(0.0), p[4]).max(inset_of((y - hy + p[7]).max(0.0), p[7]));
                    let hr = hx - inset_of((p[5] - hy - y).max(0.0), p[5]).max(inset_of((y - hy + p[6]).max(0.0), p[6]));
                    let cx = cdf((u + hl) / sg) - cdf((u - hr) / sg);
                    let t = (v - y) / sg;
                    a += cx * (-0.5 * t * t).exp() * st;
                    y += st;
                }
                a = a * 0.400_022_28 / sg;
                if p[3] > 0.0 {
                    let d = round_box(u, v, p[8], p[9], p[10], p[11], &p[12..16]);
                    a = (1.0 - a) * clamp01(0.5 - d / p[3].max(0.0001));
                }
                return scale_px(col, (clamp01(a) * 255.0 + 0.5) as u32);
            }
            Variant::SdfText => {
                let d = (sample(&s.tex, u, v, false) >> 24) as f32 / 255.0;
                let dx = (sample(&s.tex, u + s.ux, v + s.vx, false) >> 24) as f32 / 255.0 - d;
                let dy = (sample(&s.tex, u + s.uy, v + s.vy, false) >> 24) as f32 / 255.0 - d;
                let w = (dx * dx + dy * dy).sqrt().max(0.0001);
                return scale_px(col, (clamp01((d - p[0]) / w + 0.5) * 255.0 + 0.5) as u32);
            }
            _ => {}
        }
    }
    if s.solid {
        return col;
    }
    if s.mip {
        // how many texels a pixel covers, across or down, whichever is more
        let (ax, ay, bx, by) = (s.ux * s.tex.sw, s.vx * s.tex.sh, s.uy * s.tex.sw, s.vy * s.tex.sh);
        let (fa, fb) = (ax * ax + ay * ay, bx * bx + by * by);
        return mul_px(sample_mip(&s.tex, u, v, (if fa > fb { fa } else { fb }).sqrt()), col);
    }
    let t = sample(&s.tex, u, v, s.nearest);
    if s.tex.bpp == 1 { scale_px(col, t >> 24) } else { mul_px(t, col) }
}

// ---- a frame's state ----

/// A layer's buffer: premultiplied RGBA, its box's corner at its first pixel.
#[derive(Default)]
struct Surface {
    px: Vec<u8>,
    stencil: Vec<u8>,
    mips: Vec<Mip>,
    w: i32,
    h: i32,
    /// false: no room, or nothing to hold
    drawn: bool,
}

#[derive(Default)]
struct Frame {
    fb_w: i32,
    fb_h: i32,
    surf: Vec<Surface>,
    of_pass: Vec<Vec<i32>>,
    back_by: Vec<i32>,
    levels: Vec<i32>,
    bytes: usize,
    open: bool,
}

#[derive(Default)]
struct State {
    ready: bool,
    generation: i32,
    tex: Vec<Texture>,
    stats: FrameStats,
    frame: Frame,
    scratch: Scratch,
    budget: usize,
    peak: usize,
    said_room: bool,
    said_glsl: bool,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
}

/// What a command's drawing reads: the list, the textures, and the layers already drawn.
struct Cx<'a> {
    dl: &'a DrawList,
    tex: &'a [Texture],
    surf: &'a [Surface],
    of_pass: &'a [Vec<i32>],
    shared: DrawShared,
}

impl<'a> Cx<'a> {
    fn image_of(&self, t: TextureId) -> Image<'a> {
        match self.tex.get(t as usize) {
            Some(x) if t != 0 && x.bpp != 0 => Image { px: &x.px, w: x.w, h: x.h, bpp: x.bpp, sw: x.w as f32, sh: x.h as f32, mips: &x.mips },
            _ => Image::NONE,
        }
    }

    fn image_of_pass(&self, pass: i32) -> Image<'a> {
        if pass <= 0 {
            return Image::NONE;
        }
        match self.surf.get(pass as usize) {
            Some(s) if s.drawn => {
                let p = &self.dl.passes()[pass as usize];
                Image { px: &s.px, w: s.w, h: s.h, bpp: 4, sw: p.box_.x1 - p.box_.x0, sh: p.box_.y1 - p.box_.y0, mips: &s.mips }
            }
            _ => Image::NONE,
        }
    }

    fn shader_of(&self, c: &DrawCmd) -> Shader<'a> {
        let p = if c.variant != Variant::None && c.vparams >= 0 { self.dl.variant_params().get(c.vparams as usize).map(|v| &v.p) } else { None };
        let variant = if p.is_some() { c.variant } else { Variant::None };
        let tex = if c.tex_pass >= 0 { self.image_of_pass(c.tex_pass) } else { self.image_of(c.tex) };
        let tex1 = if c.tex1 != LayerKey::NONE { self.image_of_pass(self.dl.pass_of(c.tex1)) } else { Image::NONE };
        Shader { variant, p, tex, tex1, nearest: c.sampler == Sampler::Nearest, solid: false, mip: variant == Variant::None && c.sampler == Sampler::Mipmap && !tex.mips.is_empty(), ux: 0.0, vx: 0.0, uy: 0.0, vy: 0.0 }
    }

    /// The map items of the command read uv through (a gradient, a pattern), if any.
    fn uv_map(&self, c: &DrawCmd) -> Option<Mat2D> {
        if c.uvmap < 0 {
            return None;
        }
        self.dl.item_uvmaps().get(c.uvmap as usize).copied()
    }
}

/// The whole pixels of `d` a command may draw: its clip, rounded outward as a backend's
/// scissor is, inside the buffer and, for the screen on a partial frame, inside what the
/// frame redraws.
fn scissor(d: &Dest, clip: &ClipRect, screen: bool, ds: &DrawShared) -> Option<Sc> {
    let (mut fx0, mut fx1) = ((clip.x0 - d.ox).floor(), (clip.x1 - d.ox).ceil());
    let (mut fy0, mut fy1) = ((clip.y0 - d.oy).floor(), (clip.y1 - d.oy).ceil());
    if screen && ds.partial {
        fx0 = fx0.max(ds.damage.x0.floor());
        fx1 = fx1.min(ds.damage.x1.ceil());
        fy0 = fy0.max(ds.damage.y0.floor());
        fy1 = fy1.min(ds.damage.y1.ceil());
    }
    fx0 = fx0.max(d.col0 as f32);
    fy0 = fy0.max(d.row0 as f32);
    fx1 = fx1.min((d.col0 + d.w) as f32);
    fy1 = fy1.min((d.row0 + d.h) as f32);
    if !(fx1 > fx0 && fy1 > fy0) {
        return None;
    }
    Some(Sc { x0: fx0 as i32, y0: fy0 as i32, x1: fx1 as i32, y1: fy1 as i32 })
}

/// The first pixel whose centre is at or past `v`: where a hard edge starts.
#[inline]
fn edge(v: f32) -> i32 {
    let c = (v - 0.5).ceil();
    if c < -1.0e6 {
        -1_000_000
    } else if c > 1.0e6 {
        1_000_000
    } else {
        c as i32
    }
}

fn clip_box(sc: &Sc, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<(i32, i32, i32, i32)> {
    let (x0, y0, x1, y1) = (x0.max(sc.x0), y0.max(sc.y0), x1.min(sc.x1), y1.min(sc.y1));
    if x1 <= x0 || y1 <= y0 { None } else { Some((x0, y0, x1, y1)) }
}

// ---- rectangles ----

fn draw_rects(cx: &Cx, c: &DrawCmd, d: &mut Dest, sx: &mut Scratch, sc: &Sc) {
    let mapped = c.variant != Variant::None;
    let uv = cx.uv_map(c);
    if mapped && uv.is_none() {
        return; // a variant with no map: drawn as nothing
    }
    let sh = cx.shader_of(c);
    let rects = cx.dl.item_rects();
    let end = ((c.idx_offset + c.elem_count) as usize).min(rects.len());
    for r in &rects[(c.idx_offset as usize).min(end)..end] {
        let Some((x0, y0, x1, y1)) = clip_box(sc, edge(r.x0 - d.ox), edge(r.y0 - d.oy), edge(r.x1 - d.ox), edge(r.y1 - d.oy)) else { continue };
        let Some(uv) = uv.filter(|_| mapped) else {
            for y in y0..y1 {
                span_solid(d, sx, y, x0, x1, r.col);
            }
            continue;
        };
        let n = (x1 - x0) as usize;
        if sx.row.len() < n {
            sx.row.resize(n, 0);
        }
        for y in y0..y1 {
            let py = y as f32 + 0.5 + d.oy;
            for i in 0..n {
                let t = uv.map(Vec2::new((x0 + i as i32) as f32 + 0.5 + d.ox, py));
                sx.row[i] = shade(&sh, t.x, t.y, r.col);
            }
            let Scratch { row, row2, .. } = sx;
            span_pixels(d, row2, y, x0, &row[..n]);
        }
    }
}

// ---- glyphs and pictures ----

fn draw_quads(cx: &Cx, c: &DrawCmd, d: &mut Dest, sx: &mut Scratch, sc: &Sc) {
    if c.uvmap == -2 {
        return;
    }
    let mut sh = cx.shader_of(c);
    let uvm = cx.uv_map(c);
    let quads = cx.dl.item_quads();
    let end = ((c.idx_offset + c.elem_count) as usize).min(quads.len());
    for q in &quads[(c.idx_offset as usize).min(end)..end] {
        let (qx0, qy0) = (q.x0 - d.ox, q.y0 - d.oy);
        let Some((x0, y0, x1, y1)) = clip_box(sc, edge(qx0), edge(qy0), edge(q.x1 - d.ox), edge(q.y1 - d.oy)) else { continue };
        let n = (x1 - x0) as usize;
        let (du, dv) = ((q.u1 - q.u0) / (q.x1 - q.x0), (q.v1 - q.v0) / (q.y1 - q.y0));
        let u_at = q.u0 + (x0 as f32 + 0.5 - qx0) * du; // at the first pixel's centre

        // a glyph where its bitmap's texels are the pixels: the atlas's rows are the coverage
        if sh.variant == Variant::None && uvm.is_none() && sh.tex.ok() && sh.tex.bpp == 1 {
            let (tx, sxs, sys) = (u_at * sh.tex.sw - 0.5, du * sh.tex.sw, dv * sh.tex.sh);
            let rx = (tx + 0.5).floor();
            if (sxs - 1.0).abs() < 1e-3 && (sys - 1.0).abs() < 1e-3 && (tx - rx).abs() < 1e-2 {
                let ty = (q.v0 + (y0 as f32 + 0.5 - qy0) * dv) * sh.tex.sh - 0.5;
                let ry = (ty + 0.5).floor();
                let (ix, iy) = (rx as i32, ry as i32);
                if (ty - ry).abs() < 1e-2 && ix >= 0 && iy >= 0 && ix + n as i32 <= sh.tex.w && iy + (y1 - y0) <= sh.tex.h {
                    for y in y0..y1 {
                        let at = (iy + (y - y0)) as usize * sh.tex.w as usize + ix as usize;
                        let Scratch { row, row2, .. } = sx;
                        span_cover(d, row, row2, y, x0, &sh.tex.px[at..at + n], q.col);
                    }
                    continue;
                }
            }
        }

        if sx.row.len() < n {
            sx.row.resize(n, 0);
        }
        sh.ux = du;
        sh.vx = 0.0;
        sh.uy = 0.0;
        sh.vy = dv;
        for y in y0..y1 {
            let v = q.v0 + (y as f32 + 0.5 - qy0) * dv;
            if let Some(m) = uvm {
                let py = y as f32 + 0.5 + d.oy;
                for i in 0..n {
                    let t = m.map(Vec2::new((x0 + i as i32) as f32 + 0.5 + d.ox, py));
                    sx.row[i] = shade(&sh, t.x, t.y, q.col);
                }
            } else {
                let mut u = u_at;
                for i in 0..n {
                    sx.row[i] = shade(&sh, u, v, q.col);
                    u += du;
                }
            }
            let Scratch { row, row2, .. } = sx;
            span_pixels(d, row2, y, x0, &row[..n]);
        }
    }
}

// ---- shapes ----

/// A brush's colour at a pixel centre, in the list's coordinates.
fn brush_at(dl: &DrawList, br: &ItemBrush, x: f32, y: f32) -> u32 {
    let st = dl.item_stops();
    let (first, count) = (br.first as usize, br.count as usize);
    if count == 0 || first + count > st.len() {
        return 0;
    }
    let s = &st[first..first + count];
    let t = br.tx * x + br.ty * y + br.t0;
    if count == 1 || t <= s[0].at {
        return s[0].col;
    }
    for i in 1..count {
        if t > s[i].at {
            continue;
        }
        let (lo, hi) = (s[i - 1].at, s[i].at);
        let k = if hi > lo { (t - lo) / (hi - lo) } else { 1.0 };
        return lerp_px(s[i - 1].col, s[i].col, (clamp01(k) * 256.0) as u32);
    }
    s[count - 1].col
}

/// How a shape's fill is coloured past its one colour.
struct Fill<'a> {
    br: Option<&'a ItemBrush>,
    uvm: Option<Mat2D>,
    sh: Shader<'a>,
}

impl Fill<'_> {
    fn flat(&self) -> bool {
        self.br.is_none() && self.uvm.is_none()
    }
    fn at(&self, dl: &DrawList, col: u32, x: f32, y: f32) -> u32 {
        if let Some(br) = self.br {
            brush_at(dl, br, x, y)
        } else if let Some(m) = self.uvm {
            let t = m.map(Vec2::new(x, y));
            shade(&self.sh, t.x, t.y, col)
        } else {
            col
        }
    }
}

/// A shape's fill, or None for a shape drawn through a variant that has no map.
fn fill_of<'a>(cx: &Cx<'a>, c: &DrawCmd, s: &ItemShape) -> Option<Fill<'a>> {
    let br = if s.brush >= 0 { cx.dl.item_brushes().get(s.brush as usize) } else { None };
    let uvm = cx.uv_map(c);
    if c.variant != Variant::None && uvm.is_none() {
        return None;
    }
    Some(Fill { br, uvm: uvm.filter(|_| c.variant != Variant::None), sh: cx.shader_of(c) })
}

/// A rounded rectangle and its border: each pixel's share of the box is its distance to
/// the outline, a pixel wide, and of the inside its distance to the outline a border's
/// width in.
fn draw_round_rect(cx: &Cx, c: &DrawCmd, s: &ItemShape, d: &mut Dest, sx: &mut Scratch, sc: &Sc) {
    let (bx0, by0, bx1, by1) = (s.x0 - d.ox, s.y0 - d.oy, s.x1 - d.ox, s.y1 - d.oy);
    let Some((x0, y0, x1, y1)) = clip_box(sc, bx0.floor() as i32, by0.floor() as i32, bx1.ceil() as i32, by1.ceil() as i32) else { return };
    let (ccx, ccy) = ((bx0 + bx1) * 0.5, (by0 + by1) * 0.5);
    let (hx, hy) = ((bx1 - bx0) * 0.5, (by1 - by0) * 0.5);
    let border = s.border > 0.0 && s.border_col != 0;
    let ri = [(s.r[0] - s.border).max(0.0), (s.r[1] - s.border).max(0.0), (s.r[2] - s.border).max(0.0), (s.r[3] - s.border).max(0.0)];
    let (ihx, ihy) = (hx - s.border, hy - s.border);
    let Some(fill) = fill_of(cx, c, s) else { return };
    let (ox, oy) = (d.ox, d.oy);

    // what a pixel is: the fill by its share of the inside, the border by what is left of
    // its share of the box
    let pixel = |x: i32, y: i32| -> u32 {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let co = clamp01(0.5 - round_box(px, py, ccx, ccy, hx, hy, &s.r));
        if co <= 0.0 {
            return 0;
        }
        let f = fill.at(cx.dl, s.col, px + ox, py + oy);
        if !border {
            return scale_px(f, (co * 255.0 + 0.5) as u32);
        }
        let ci = if ihx > 0.0 && ihy > 0.0 { clamp01(0.5 - round_box(px, py, ccx, ccy, ihx, ihy, &ri)) } else { 0.0 };
        let cb = if co > ci { co - ci } else { 0.0 };
        scale_px(f, (ci * 255.0 + 0.5) as u32).wrapping_add(scale_px(s.border_col, (cb * 255.0 + 0.5) as u32))
    };

    // past the corners and the border a row is one colour across its middle
    let lz = s.r[0].max(s.r[3]) + s.border + 1.0;
    let rz = s.r[1].max(s.r[2]) + s.border + 1.0;
    let mx0 = ((bx0 + lz).ceil() as i32).max(x0);
    let mx1 = ((bx1 - rz).floor() as i32).min(x1);
    let n = (x1 - x0) as usize;
    if sx.row.len() < n {
        sx.row.resize(n, 0);
    }
    for y in y0..y1 {
        if fill.flat() && mx1 > mx0 {
            for x in x0..mx0 {
                sx.row[(x - x0) as usize] = pixel(x, y);
            }
            {
                let Scratch { row, row2, .. } = sx;
                span_pixels(d, row2, y, x0, &row[..(mx0 - x0) as usize]);
            }
            span_solid(d, sx, y, mx0, mx1, pixel(mx0, y));
            for x in mx1..x1 {
                sx.row[(x - mx1) as usize] = pixel(x, y);
            }
            let Scratch { row, row2, .. } = sx;
            span_pixels(d, row2, y, mx1, &row[..(x1 - mx1) as usize]);
        } else {
            for x in x0..x1 {
                sx.row[(x - x0) as usize] = pixel(x, y);
            }
            let Scratch { row, row2, .. } = sx;
            span_pixels(d, row2, y, x0, &row[..n]);
        }
    }
}

/// One edge of a polygon into the rows it crosses: the signed area it leaves to its right
/// in each pixel, which summed along a row is how much of every pixel is inside. `a` is
/// w + 2 across, its rows the buffer's y0 onward.
fn accumulate_edge(a: &mut [f32], w: i32, h: i32, mut ax: f32, mut ay: f32, mut bx: f32, mut by: f32) {
    if ay == by {
        return;
    }
    let mut dir = 1.0f32;
    if ay > by {
        std::mem::swap(&mut ax, &mut bx);
        std::mem::swap(&mut ay, &mut by);
        dir = -1.0;
    }
    if by <= 0.0 || ay >= h as f32 {
        return;
    }
    let dxdy = (bx - ax) / (by - ay);
    let y_from = if ay < 0.0 { 0 } else { ay as i32 };
    let y_to = if by < h as f32 { by.ceil() as i32 } else { h };
    let fw = w as f32;
    for y in y_from..y_to {
        let line = &mut a[y as usize * (w + 2) as usize..(y as usize + 1) * (w + 2) as usize];
        let top = if y as f32 > ay { y as f32 } else { ay };
        let bot = if ((y + 1) as f32) < by { (y + 1) as f32 } else { by };
        let dy = bot - top;
        // each row from the edge itself, not from the row above: a band of the frame then
        // holds the pixels the whole frame would
        let x = ax + (top - ay) * dxdy;
        let xn = ax + (bot - ay) * dxdy;
        let dd = dy * dir;
        // held to the buffer: an edge left of it covers the whole row from its first
        // pixel, one right of it nothing that is kept
        let xa = x.max(0.0).min(fw);
        let xb = xn.max(0.0).min(fw);
        let (lo, hi) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let lof = lo.floor();
        let li = lof as usize;
        let hic = hi.ceil();
        let hi_i = hic as usize;
        if hi_i <= li + 1 {
            let xmf = 0.5 * (xa + xb) - lof;
            line[li] += dd - dd * xmf;
            line[li + 1] += dd * xmf;
        } else {
            let s = 1.0 / (hi - lo);
            let x0f = lo - lof;
            let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
            let x1f = hi - hic + 1.0;
            let am = 0.5 * s * x1f * x1f;
            line[li] += dd * a0;
            if hi_i == li + 2 {
                line[li + 1] += dd * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - x0f);
                line[li + 1] += dd * (a1 - a0);
                for v in &mut line[li + 2..hi_i - 1] {
                    *v += dd * s;
                }
                let a2 = a1 + (hi_i - li - 3) as f32 * s;
                line[hi_i - 1] += dd * (1.0 - a2 - am);
            }
            line[hi_i] += dd * am;
        }
    }
}

fn draw_poly(cx: &Cx, c: &DrawCmd, s: &ItemShape, d: &mut Dest, sx: &mut Scratch, sc: &Sc) {
    let pts = cx.dl.item_points();
    let (first, count) = (s.first as usize, s.count as usize);
    if count < 3 || first + count > pts.len() {
        return;
    }
    let Some((x0, y0, x1, y1)) = clip_box(sc, (s.x0 - d.ox).floor() as i32, (s.y0 - d.oy).floor() as i32, (s.x1 - d.ox).ceil() as i32, (s.y1 - d.oy).ceil() as i32) else { return };
    let (w, h) = (x1 - x0, y1 - y0);
    let wide = (w + 2) as usize;
    sx.accum.clear();
    sx.accum.resize(wide * h as usize, 0.0);
    let p = &pts[first..first + count];
    let (ox, oy) = (d.ox + x0 as f32, d.oy + y0 as f32);
    let mut j = count - 1;
    for i in 0..count {
        accumulate_edge(&mut sx.accum, w, h, p[j].x - ox, p[j].y - oy, p[i].x - ox, p[i].y - oy);
        j = i;
    }
    let Some(fill) = fill_of(cx, c, s) else { return };
    let n = w as usize;
    if sx.cov.len() < n {
        sx.cov.resize(n, 0);
    }
    if sx.row.len() < n {
        sx.row.resize(n, 0);
    }
    for y in 0..h {
        let mut acc = 0.0f32;
        let mut any = false;
        for x in 0..n {
            acc += sx.accum[y as usize * wide + x];
            let mut k = if acc < 0.0 { -acc } else { acc };
            if s.even_odd {
                // odd windings in, even out: a triangle wave over the count
                k -= 2.0 * (k * 0.5).floor();
                k = if k > 1.0 { 2.0 - k } else { k };
            }
            k = if k > 1.0 { 1.0 } else { k };
            let v = (k * 255.0 + 0.5) as u8;
            sx.cov[x] = v;
            any |= v != 0;
        }
        if !any {
            continue;
        }
        let Scratch { row, row2, cov, .. } = sx;
        if fill.flat() {
            span_cover(d, row, row2, y0 + y, x0, &cov[..n], s.col);
            continue;
        }
        let py = (y0 + y) as f32 + 0.5 + d.oy;
        for x in 0..n {
            let k = cov[x] as u32;
            row[x] = if k == 0 { 0 } else { scale_px(fill.at(cx.dl, s.col, (x0 + x as i32) as f32 + 0.5 + d.ox, py), k) };
        }
        span_pixels(d, row2, y0 + y, x0, &row[..n]);
    }
}

fn draw_shapes(cx: &Cx, c: &DrawCmd, d: &mut Dest, sx: &mut Scratch, sc: &Sc) {
    if c.uvmap == -2 {
        return;
    }
    let shapes = cx.dl.item_shapes();
    let end = ((c.idx_offset + c.elem_count) as usize).min(shapes.len());
    for s in &shapes[(c.idx_offset as usize).min(end)..end] {
        if s.kind == ShapeKind::RoundRect {
            draw_round_rect(cx, c, s, d, sx, sc);
        } else {
            draw_poly(cx, c, s, d, sx, sc);
        }
    }
}

// ---- meshes ----

#[inline]
fn orient(ax: i64, ay: i64, bx: i64, by: i64, cx: i64, cy: i64) -> i64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

/// One triangle, as a GPU fills it: a pixel whose centre is inside, an edge shared by two
/// triangles drawn once (the top-left rule, in 1/256 pixels).
fn draw_triangle(d: &mut Dest, sx: &mut Scratch, sc: &Sc, sh: &Shader, va: &DrawVert, vb: &DrawVert, vc: &DrawVert, stencil: StencilMode) {
    let fix = |v: f32| -> i64 {
        let t = v * 256.0;
        if t < -1.0e9 {
            -1_000_000_000
        } else if t > 1.0e9 {
            1_000_000_000
        } else {
            (t + if t < 0.0 { -0.5 } else { 0.5 }) as i64
        }
    };
    let (a, mut b, mut c) = (va, vb, vc);
    let (ax, ay) = (fix(a.pos.x - d.ox), fix(a.pos.y - d.oy));
    let (mut bx, mut by) = (fix(b.pos.x - d.ox), fix(b.pos.y - d.oy));
    let (mut cx, mut cy) = (fix(c.pos.x - d.ox), fix(c.pos.y - d.oy));
    let mut area = orient(ax, ay, bx, by, cx, cy);
    if area == 0 {
        return;
    }
    let front = area > 0;
    if !front {
        std::mem::swap(&mut b, &mut c);
        std::mem::swap(&mut bx, &mut cx);
        std::mem::swap(&mut by, &mut cy);
        area = -area;
    }
    let (minx, maxx) = (ax.min(bx).min(cx), ax.max(bx).max(cx));
    let (miny, maxy) = (ay.min(by).min(cy), ay.max(by).max(cy));
    let Some((x0, y0, x1, y1)) = clip_box(sc, ((minx + 127) >> 8) as i32, ((miny + 127) >> 8) as i32, ((maxx + 128) >> 8) as i32 + 1, ((maxy + 128) >> 8) as i32 + 1) else { return };

    // an edge that is the top or the left of the triangle owns the pixels on it
    let bias = |x0: i64, y0: i64, x1: i64, y1: i64| -> i64 {
        let (dx, dy) = (x1 - x0, y1 - y0);
        if dy < 0 || (dy == 0 && dx > 0) { 0 } else { -1 }
    };
    let (b0, b1, b2) = (bias(bx, by, cx, cy), bias(cx, cy, ax, ay), bias(ax, ay, bx, by));
    let inv = 1.0 / area as f64;
    let ch = |c: u32, i: u32| ((c >> (i * 8)) & 0xFF) as f32;
    let ca = [ch(a.col, 0), ch(a.col, 1), ch(a.col, 2), ch(a.col, 3)];
    let cb = [ch(b.col, 0), ch(b.col, 1), ch(b.col, 2), ch(b.col, 3)];
    let cc = [ch(c.col, 0), ch(c.col, 1), ch(c.col, 2), ch(c.col, 3)];
    let one_col = a.col == b.col && b.col == c.col;
    let n = (x1 - x0) as usize;
    if sx.row.len() < n {
        sx.row.resize(n, 0);
    }
    let (s0, s1, s2) = (-(cy - by) * 256, -(ay - cy) * 256, -(by - ay) * 256);
    for y in y0..y1 {
        let py = ((y as i64) << 8) + 128;
        let px = ((x0 as i64) << 8) + 128;
        let mut w0 = orient(bx, by, cx, cy, px, py);
        let mut w1 = orient(cx, cy, ax, ay, px, py);
        let mut w2 = orient(ax, ay, bx, by, px, py);
        let (mut first, mut last) = (-1i32, -1i32);
        for x in x0..x1 {
            let (e0, e1, e2) = (w0, w1, w2);
            w0 += s0;
            w1 += s1;
            w2 += s2;
            if ((e0 + b0) | (e1 + b1) | (e2 + b2)) < 0 {
                if first >= 0 {
                    break; // convex: past the far edge
                }
                continue;
            }
            if first < 0 {
                first = x;
            }
            last = x;
            let slot = (x - x0) as usize;
            if stencil == StencilMode::FillNonZero || stencil == StencilMode::FillEvenOdd {
                if let Some(st) = d.stencil.as_deref_mut() {
                    let v = &mut st[(y - d.row0) as usize * d.w as usize + x as usize];
                    *v = if stencil == StencilMode::FillEvenOdd { *v ^ 1 } else { v.wrapping_add(if front { 1 } else { 255 }) };
                }
                sx.row[slot] = 0;
                continue;
            }
            if stencil != StencilMode::None
                && let Some(st) = d.stencil.as_deref_mut()
            {
                let v = &mut st[(y - d.row0) as usize * d.w as usize + x as usize];
                let pass = match stencil {
                    StencilMode::Fringe => *v == 0,
                    StencilMode::CoverNonZero => {
                        let p = *v != 0;
                        *v = 0;
                        p
                    }
                    _ => {
                        let p = (*v & 1) != 0;
                        *v &= !1;
                        p
                    }
                };
                if !pass {
                    sx.row[slot] = 0;
                    continue;
                }
            }
            let (l0, l1) = ((e0 as f64 * inv) as f32, (e1 as f64 * inv) as f32);
            let l2 = 1.0 - l0 - l1;
            let col = if one_col {
                a.col
            } else {
                let m = |i: usize| (ca[i] * l0 + cb[i] * l1 + cc[i] * l2 + 0.5) as u32;
                m(0) | (m(1) << 8) | (m(2) << 16) | (m(3) << 24)
            };
            sx.row[slot] = if sh.solid { col } else { shade(sh, a.uv.x * l0 + b.uv.x * l1 + c.uv.x * l2, a.uv.y * l0 + b.uv.y * l1 + c.uv.y * l2, col) };
        }
        if first >= 0 {
            let Scratch { row, row2, .. } = sx;
            span_pixels(d, row2, y, first, &row[(first - x0) as usize..=(last - x0) as usize]);
        }
    }
}

/// A layer drawn back as it lies: its buffer's pixels are the destination's, moved by
/// whole pixels, at one opacity. Most layers are this.
fn blit_layer(cx: &Cx, c: &DrawCmd, d: &mut Dest, sx: &mut Scratch, sc: &Sc) -> bool {
    if c.tex_pass <= 0 || c.elem_count != 6 || c.variant != Variant::None || c.stencil != StencilMode::None {
        return false;
    }
    let Some(s) = cx.surf.get(c.tex_pass as usize).filter(|s| s.drawn) else { return false };
    let p = &cx.dl.passes()[c.tex_pass as usize];
    let (idx, vtx) = (cx.dl.indices(), cx.dl.vertices());
    let o = c.idx_offset as usize;
    if o + 6 > idx.len() {
        return false;
    }
    let get = |k: usize| vtx.get(idx[o + k] as usize);
    let (Some(v0), Some(v1), Some(v2), Some(v3)) = (get(0), get(1), get(2), get(4)) else { return false };
    let (bw, bh) = (p.box_.x1 - p.box_.x0, p.box_.y1 - p.box_.y0);
    // the quad draw_back() writes: its corners in order, uv the unit square
    if v0.uv.x != 0.0 || v0.uv.y != 0.0 || v2.uv.x != 1.0 || v2.uv.y != 1.0 || v1.uv.x != 1.0 || v1.uv.y != 0.0 || v3.uv.x != 0.0 || v3.uv.y != 1.0 {
        return false;
    }
    if v1.pos.y != v0.pos.y || v3.pos.x != v0.pos.x || v2.pos.x != v1.pos.x || v2.pos.y != v3.pos.y {
        return false;
    }
    if ((v2.pos.x - v0.pos.x) - bw).abs() > 1e-3 || ((v2.pos.y - v0.pos.y) - bh).abs() > 1e-3 {
        return false;
    }
    let (fx, fy) = (v0.pos.x - d.ox, v0.pos.y - d.oy);
    let (rx, ry) = ((fx + 0.5).floor(), (fy + 0.5).floor());
    if (fx - rx).abs() > 1e-3 || (fy - ry).abs() > 1e-3 {
        return false;
    }
    let (dx, dy) = (rx as i32, ry as i32);
    let tint = v0.col;
    let Some((x0, y0, x1, y1)) = clip_box(sc, dx, dy, dx + s.w, dy + s.h) else { return true };
    let n = (x1 - x0) as usize;
    if sx.row.len() < n {
        sx.row.resize(n, 0);
    }
    for y in y0..y1 {
        let at = ((y - dy) as usize * s.w as usize + (x0 - dx) as usize) * 4;
        for i in 0..n {
            sx.row[i] = mul_px(rd32(&s.px, at + i * 4), tint);
        }
        let Scratch { row, row2, .. } = sx;
        span_pixels(d, row2, y, x0, &row[..n]);
    }
    true
}

fn draw_mesh(cx: &Cx, c: &DrawCmd, d: &mut Dest, sx: &mut Scratch, sc: &Sc) {
    let (vtx, idx) = (cx.dl.vertices(), cx.dl.indices());
    let (from, to) = (c.idx_offset as usize, (c.idx_offset + c.elem_count) as usize);
    if to > idx.len() {
        return;
    }
    if c.tex_pass > 0 {
        if cx.surf.get(c.tex_pass as usize).is_some_and(|s| !s.drawn) {
            // no buffer for it (set_layer_budget()): its commands straight into this one,
            // where it is drawn back as it lies
            let p = &cx.dl.passes()[c.tex_pass as usize];
            if c.elem_count == 6
                && p.tex_w <= 0
                && let (Some(v0), Some(v2)) = (vtx.get(idx[from] as usize), vtx.get(idx[from + 2] as usize))
                && (v0.pos.x - p.box_.x0).abs() < 0.01
                && (v0.pos.y - p.box_.y0).abs() < 0.01
                && (v2.pos.x - p.box_.x1).abs() < 0.01
                && (v2.pos.y - p.box_.y1).abs() < 0.01
            {
                draw_pass(cx, c.tex_pass, d, sx, true);
            }
            return;
        }
        if blit_layer(cx, c, d, sx, sc) {
            return;
        }
    }
    let mut sh = cx.shader_of(c);
    // a fill samples the atlas's white texel -- the atlas, whose other texels are glyphs:
    // a triangle that reads only that texel is its colour alone
    let may_fill = sh.variant == Variant::None && c.tex_pass < 0 && c.tex == cx.shared.white_tex;
    let white = cx.shared.white_uv;
    let mut k = from;
    while k + 2 < to {
        let (Some(a), Some(b), Some(e)) = (vtx.get(idx[k] as usize), vtx.get(idx[k + 1] as usize), vtx.get(idx[k + 2] as usize)) else {
            k += 3;
            continue;
        };
        k += 3;
        sh.solid = may_fill && a.uv == white && b.uv == white && e.uv == white;
        if sh.variant == Variant::SdfText || sh.mip {
            // how uv moves a pixel across and down: the triangle's own map
            let (x1, y1, x2, y2) = (b.pos.x - a.pos.x, b.pos.y - a.pos.y, e.pos.x - a.pos.x, e.pos.y - a.pos.y);
            let det = x1 * y2 - x2 * y1;
            if det != 0.0 {
                let (u1, v1, u2, v2) = (b.uv.x - a.uv.x, b.uv.y - a.uv.y, e.uv.x - a.uv.x, e.uv.y - a.uv.y);
                sh.ux = (u1 * y2 - u2 * y1) / det;
                sh.vx = (v1 * y2 - v2 * y1) / det;
                sh.uy = (u2 * x1 - u1 * x2) / det;
                sh.vy = (v2 * x1 - v1 * x2) / det;
            }
        }
        draw_triangle(d, sx, sc, &sh, a, b, e, c.stencil);
    }
}

// ---- passes, layers and effects ----

/// The commands of `pass` into `d`. `inlined`: a layer with no buffer of its own, drawn
/// where it would have been drawn back.
fn draw_pass(cx: &Cx, pass: i32, d: &mut Dest, sx: &mut Scratch, inlined: bool) {
    let Some(list) = cx.of_pass.get(pass as usize) else { return };
    let cmds = cx.dl.commands();
    let was = d.blend;
    for &ci in list {
        let c = &cmds[ci as usize];
        if c.elem_count == 0 {
            continue;
        }
        let Some(sc) = scissor(d, &c.clip, pass == 0 || inlined, &cx.shared) else { continue };
        d.blend = c.blend;
        match c.kind {
            ItemKind::Rects => draw_rects(cx, c, d, sx, &sc),
            ItemKind::Quads => draw_quads(cx, c, d, sx, &sc),
            ItemKind::Shapes => draw_shapes(cx, c, d, sx, &sc),
            ItemKind::Mesh => draw_mesh(cx, c, d, sx, &sc),
        }
    }
    d.blend = was;
}

/// A Gaussian along one axis, as the GPU backends' blur shader: sigma half the radius,
/// out to three sigma.
fn blur_axis(px: &mut Vec<u8>, tmp: &mut Vec<u8>, w: i32, h: i32, radius: f32, across: bool) {
    let r = if radius > 0.0 { radius } else { 0.0 };
    let sg = (r * 0.5).max(0.5);
    let inv = 1.0 / (2.0 * sg * sg);
    let reach = (r * 1.5).floor() as i32;
    if reach < 1 {
        return;
    }
    let mut wt = vec![1.0f32; reach as usize + 1];
    let mut wsum = 1.0f32;
    for i in 1..=reach {
        wt[i as usize] = (-((i * i) as f32) * inv).exp();
        wsum += 2.0 * wt[i as usize];
    }
    tmp.clear();
    tmp.resize(px.len(), 0);
    let (len, lines) = if across { (w, h) } else { (h, w) };
    let step = if across { 1usize } else { w as usize };
    for l in 0..lines {
        let base = if across { l as usize * w as usize } else { l as usize };
        for i in 0..len {
            let mut acc = [0.0f32; 4];
            for t in -reach..=reach {
                let j = (i + t).clamp(0, len - 1) as usize;
                let at = (base + j * step) * 4;
                let wk = wt[t.unsigned_abs() as usize];
                for k in 0..4 {
                    acc[k] += px[at + k] as f32 * wk;
                }
            }
            let at = (base + i as usize * step) * 4;
            for k in 0..4 {
                tmp[at + k] = (acc[k] / wsum + 0.5) as u8;
            }
        }
    }
    std::mem::swap(px, tmp);
}

/// A blur of `radius` over a w x h buffer. A wide one is run on a smaller copy, as the GPU
/// backends run theirs (shared.rs, run_blur()): halved from a radius of 8, and again until
/// the blur reaches no further than 24 pixels of the copy, down to a sixteenth. The copy is
/// the average of each block and comes back filtered between its pixels.
fn blur(px: &mut Vec<u8>, tmp: &mut Vec<u8>, w: i32, h: i32, radius: f32) {
    let mut k = if radius >= 8.0 { 2 } else { 1 };
    while k < 16 && radius * 1.5 / k as f32 > 24.0 {
        k *= 2;
    }
    if k == 1 {
        blur_axis(px, tmp, w, h, radius, true);
        blur_axis(px, tmp, w, h, radius, false);
        return;
    }
    let (sw, sh) = ((w + k - 1) / k, (h + k - 1) / k);
    let mut small = vec![0u8; sw as usize * sh as usize * 4];
    for y in 0..sh {
        for x in 0..sw {
            let (mut sum, mut n) = ([0u32; 4], 0u32);
            for yy in (y * k)..(y * k + k).min(h) {
                for xx in (x * k)..(x * k + k).min(w) {
                    let at = (yy as usize * w as usize + xx as usize) * 4;
                    for c in 0..4 {
                        sum[c] += px[at + c] as u32;
                    }
                    n += 1;
                }
            }
            let at = (y as usize * sw as usize + x as usize) * 4;
            for c in 0..4 {
                small[at + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    blur_axis(&mut small, tmp, sw, sh, radius / k as f32, true);
    blur_axis(&mut small, tmp, sw, sh, radius / k as f32, false);
    let im = Image { px: &small, w: sw, h: sh, bpp: 4, sw: w as f32 / k as f32, sh: h as f32 / k as f32, mips: &[] };
    for y in 0..h {
        for x in 0..w {
            let v = sample(&im, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, false);
            wr32(px, (y as usize * w as usize + x as usize) * 4, v);
        }
    }
}

/// What a layer's pixels go through before it is drawn back: a blur, or a shadow under
/// it. A ShaderEffect's shader is not run.
fn run_effect(s: &mut Surface, fx: &EffectParams, stats: &mut FrameStats, said_glsl: &mut bool) {
    if fx.kind == EffectKind::Custom {
        if !*said_glsl {
            *said_glsl = true;
            rdil_core::log::warning("rdil", "the software renderer runs no ShaderEffect: its source is drawn as it is");
        }
        return;
    }
    if fx.kind != EffectKind::Blur && fx.kind != EffectKind::Shadow {
        return;
    }
    stats.effect_passes += 1;
    let mut tmp = Vec::new();
    if fx.kind == EffectKind::Blur {
        blur(&mut s.px, &mut tmp, s.w, s.h, fx.radius);
        return;
    }
    // the shadow: the blurred alpha, moved, in the shadow's colour; then the layer over it
    let mut blurred = s.px.clone();
    blur(&mut blurred, &mut tmp, s.w, s.h, fx.radius);
    let ca = fx.color >> 24;
    let col = mul8(fx.color & 0xFF, ca) | (mul8((fx.color >> 8) & 0xFF, ca) << 8) | (mul8((fx.color >> 16) & 0xFF, ca) << 16) | (ca << 24);
    let im = Image { px: &blurred, w: s.w, h: s.h, bpp: 4, sw: s.w as f32, sh: s.h as f32, mips: &[] };
    let (ox, oy) = (fx.offset_x / s.w as f32, fx.offset_y / s.h as f32);
    for y in 0..s.h {
        for x in 0..s.w {
            let (u, v) = ((x as f32 + 0.5) / s.w as f32 - ox, (y as f32 + 0.5) / s.h as f32 - oy);
            let a = if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) { 0 } else { sample(&im, u, v, false) >> 24 };
            let at = (y as usize * s.w as usize + x as usize) * 4;
            let o = rd32(&s.px, at);
            wr32(&mut s.px, at, over(scale_px(col, a), o));
        }
    }
}

fn draw_layers(st: &mut State, dl: &DrawList) {
    let passes = dl.passes();
    let cmds = dl.commands();
    let shared = draw_shared();
    let levels = st.frame.levels.clone();
    for level in levels {
        if level == 0 {
            continue;
        }
        for pi in 1..passes.len() {
            let p = &passes[pi];
            if p.depth != level {
                continue;
            }
            let w = if p.tex_w > 0 { p.tex_w } else { (p.box_.x1 - p.box_.x0).ceil() as i32 };
            let h = if p.tex_h > 0 { p.tex_h } else { (p.box_.y1 - p.box_.y0).ceil() as i32 };
            if w <= 0 || h <= 0 || w > 8192 || h > 8192 {
                continue;
            }
            let area = w as usize * h as usize;
            let need = area * 4 + if p.stencil { area } else { 0 };
            if st.budget != 0 && st.frame.bytes + need > st.budget {
                if !st.said_room {
                    st.said_room = true;
                    rdil_core::log::warning("rdil", &format!("the software renderer: no room for a layer of {w} x {h} ({} of {} bytes in use); it is drawn without its effect, or not at all", st.frame.bytes, st.budget));
                }
                continue;
            }
            st.frame.bytes += need;
            // the layer's own buffer out of the list while it is drawn into: the others
            // are read from
            let mut px = std::mem::take(&mut st.frame.surf[pi].px);
            let mut stencil = std::mem::take(&mut st.frame.surf[pi].stencil);
            px.clear();
            px.resize(area * 4, 0);
            stencil.clear();
            if p.stencil {
                stencil.resize(area, 0);
            }
            {
                let cx = Cx { dl, tex: &st.tex, surf: &st.frame.surf, of_pass: &st.frame.of_pass, shared };
                let mut d = Dest { px: &mut px, stride: w as usize * 4, fmt: PixelFormat::Rgba8888, w, h, row0: 0, col0: 0, ox: p.box_.x0, oy: p.box_.y0, stencil: if p.stencil { Some(&mut stencil) } else { None }, blend: BlendMode::Normal };
                draw_pass(&cx, pi as i32, &mut d, &mut st.scratch, false);
            }
            st.stats.layers_drawn += 1;
            let s = &mut st.frame.surf[pi];
            s.px = px;
            s.stencil = stencil;
            s.w = w;
            s.h = h;
            s.drawn = true;
            if let Some(&ci) = st.frame.back_by.get(pi)
                && ci >= 0
            {
                run_effect(s, &cmds[ci as usize].effect, &mut st.stats, &mut st.said_glsl);
            }
            s.mips = if p.mipmap { build_mips(&s.px, s.w, s.h) } else { Vec::new() };
        }
    }
    st.peak = st.peak.max(st.frame.bytes);
}

// ---- frames ----

/// How many bytes the layers of one frame may take together; 0, the default, is no limit.
/// A layer there is no room for is drawn straight into what holds it where that comes to
/// the same pixels but for its effect and its opacity, and left out otherwise; either way
/// it is said once in the log.
pub fn set_layer_budget(bytes: usize) {
    ST.with(|s| s.borrow_mut().budget = bytes);
}

/// The most the layers of a frame have taken since the last call, in bytes.
pub fn layer_peak() -> usize {
    ST.with(|s| std::mem::take(&mut s.borrow_mut().peak))
}

/// `t` filled with a colour (straight 0xAABBGGRR), or only the part of it inside `part`,
/// which is in the frame's pixels.
pub fn clear(t: &mut Target, color: u32, part: Option<&ClipRect>) {
    if t.width <= 0 || t.height <= 0 {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (t.x0, t.y0, t.x0 + t.width, t.y0 + t.height);
    if let Some(p) = part {
        x0 = x0.max(p.x0.floor() as i32);
        y0 = y0.max(p.y0.floor() as i32);
        x1 = x1.min(p.x1.ceil() as i32);
        y1 = y1.min(p.y1.ceil() as i32);
    }
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    // written, not mixed: a clear colour's alpha is the target's own
    let a = color >> 24;
    let pm = mul8(color & 0xFF, a) | (mul8((color >> 8) & 0xFF, a) << 8) | (mul8((color >> 16) & 0xFF, a) << 16) | (a << 24);
    let row = vec![pm; (x1 - x0) as usize];
    let mut d = dest_of(t);
    for y in y0..y1 {
        store_row(&mut d, y, x0, &row);
    }
}

fn dest_of<'a>(t: &'a mut Target) -> Dest<'a> {
    Dest { px: t.pixels, stride: t.stride, fmt: t.format, w: t.width, h: t.height, row0: t.y0, col0: t.x0, ox: 0.0, oy: 0.0, stencil: None, blend: BlendMode::Normal }
}

/// A frame drawn band by band. frame_begin() draws the list's layers, which need buffers
/// of their own whatever the target holds; draw_band() draws the rows a target holds;
/// frame_end() lets the layers go. The same list must be handed to each.
pub fn frame_begin(dl: &DrawList, fb_w: i32, fb_h: i32) {
    run_before_render();
    ST.with(|s| {
        let st = &mut *s.borrow_mut();
        let f = &mut st.frame;
        f.fb_w = fb_w;
        f.fb_h = fb_h;
        f.open = true;
        f.bytes = 0;
        st.stats = FrameStats::default();
        let passes = dl.passes();
        if f.of_pass.len() < passes.len() {
            f.of_pass.resize_with(passes.len(), Vec::new);
        }
        for v in &mut f.of_pass {
            v.clear();
        }
        f.back_by.clear();
        f.back_by.resize(passes.len(), -1);
        for (ci, c) in dl.commands().iter().enumerate() {
            if c.pass >= 0 && (c.pass as usize) < passes.len() {
                f.of_pass[c.pass as usize].push(ci as i32);
            }
            if c.tex_pass > 0 && (c.tex_pass as usize) < passes.len() {
                f.back_by[c.tex_pass as usize] = ci as i32;
            }
        }
        if f.surf.len() < passes.len() {
            f.surf.resize_with(passes.len(), Surface::default);
        }
        for sf in &mut f.surf {
            sf.drawn = false;
        }
        pass_levels(passes, &mut f.levels);
        if passes.len() > 1 {
            draw_layers(st, dl);
        }
    });
}

pub fn draw_band(dl: &DrawList, t: &mut Target) {
    if t.width <= 0 || t.height <= 0 {
        return;
    }
    let shared = draw_shared();
    if shared.partial && shared.partial_clear {
        clear(t, pack4(shared.clear[0], shared.clear[1], shared.clear[2], shared.clear[3]), Some(&shared.damage));
    }
    ST.with(|s| {
        let st = &mut *s.borrow_mut();
        if !st.frame.open {
            return;
        }
        let cx = Cx { dl, tex: &st.tex, surf: &st.frame.surf, of_pass: &st.frame.of_pass, shared };
        let mut d = dest_of(t);
        draw_pass(&cx, 0, &mut d, &mut st.scratch, false);
    });
}

pub fn frame_end() {
    ST.with(|s| {
        let f = &mut s.borrow_mut().frame;
        f.open = false;
        // the buffers are kept for the next frame's layers; one whose pass is gone gives
        // its memory back
        for sf in &mut f.surf {
            if !sf.drawn {
                *sf = Surface::default();
            }
        }
    });
}

/// The three together, for a target holding the whole frame.
pub fn draw(dl: &DrawList, fb_w: i32, fb_h: i32, t: &mut Target) {
    frame_begin(dl, fb_w, fb_h);
    draw_band(dl, t);
    frame_end();
}

// ---- gpu's functions, for a build that draws with this ----

pub fn init() -> bool {
    ST.with(|s| {
        let st = &mut *s.borrow_mut();
        if !st.ready {
            st.ready = true;
            st.generation += 1;
            if st.tex.is_empty() {
                st.tex.push(Texture::default());
            }
        }
    });
    // a row's first pixel is its top one here, as on every backend but GL
    set_draw_shared(|d| d.screen_rows_up = false);
    true
}

pub fn shutdown() {
    ST.with(|s| {
        let st = &mut *s.borrow_mut();
        st.ready = false;
        st.tex.clear();
    });
}

/// Nothing is ever lost: the textures are this process's own memory.
pub fn lost() {}

pub fn generation() -> i32 {
    ST.with(|s| s.borrow().generation)
}

pub fn ready() -> bool {
    ST.with(|s| s.borrow().ready)
}

pub fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId {
    let id = ST.with(|s| {
        let st = &mut *s.borrow_mut();
        if !st.ready || w <= 0 || h <= 0 {
            return 0;
        }
        let bpp = fmt.bytes();
        let n = w as usize * h as usize * bpp;
        let mut px = vec![0u8; n];
        if let Some(p) = pixels {
            let k = n.min(p.len());
            px[..k].copy_from_slice(&p[..k]);
        }
        let t = Texture { w, h, bpp, px: px.into(), mips: Vec::new() };
        match (1..st.tex.len()).find(|&i| st.tex[i].bpp == 0) {
            Some(i) => {
                st.tex[i] = t;
                i as TextureId
            }
            None => {
                st.tex.push(t);
                (st.tex.len() - 1) as TextureId
            }
        }
    });
    if id != 0 {
        note_texture(id);
    }
    id
}

#[allow(clippy::too_many_arguments)]
pub fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]) {
    let done = ST.with(|s| {
        let st = &mut *s.borrow_mut();
        let Some(t) = st.tex.get_mut(tex as usize).filter(|_| tex != 0) else { return false };
        let bpp = fmt.bytes();
        if t.bpp != bpp || x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > t.w || y + h > t.h {
            return false;
        }
        let n = w as usize * bpp;
        for row in 0..h as usize {
            let src = row * n;
            let dst = ((y as usize + row) * t.w as usize + x as usize) * bpp;
            if src + n <= pixels.len() {
                t.px.to_mut()[dst..dst + n].copy_from_slice(&pixels[src..src + n]);
            }
        }
        true
    });
    if done {
        note_texture(tex);
    }
}

/// A texture that is the program's own pixels, not a copy of them: what a glyph page made
/// ahead of time is (font::adopt_baked()), so that it costs no memory. Written to -- which
/// nothing does to such a page -- it becomes a copy.
pub fn create_texture_view(w: i32, h: i32, fmt: Format, pixels: &'static [u8]) -> TextureId {
    ST.with(|s| {
        let st = &mut *s.borrow_mut();
        let bpp = fmt.bytes();
        if !st.ready || w <= 0 || h <= 0 || pixels.len() < w as usize * h as usize * bpp {
            return 0;
        }
        let t = Texture { w, h, bpp, px: std::borrow::Cow::Borrowed(pixels), mips: Vec::new() };
        match (1..st.tex.len()).find(|&i| st.tex[i].bpp == 0) {
            Some(i) => {
                st.tex[i] = t;
                i as TextureId
            }
            None => {
                st.tex.push(t);
                (st.tex.len() - 1) as TextureId
            }
        }
    })
}

pub fn destroy_texture(tex: TextureId) {
    ST.with(|s| {
        if let Some(t) = s.borrow_mut().tex.get_mut(tex as usize).filter(|_| tex != 0) {
            *t = Texture::default();
        }
    });
}

/// The levels under a picture, from what it holds now. Not for a glyph page.
pub fn make_mipmapped(tex: TextureId) -> bool {
    ST.with(|s| {
        let st = &mut *s.borrow_mut();
        let Some(t) = st.tex.get_mut(tex as usize).filter(|_| tex != 0) else { return false };
        if t.bpp != 4 || t.w <= 0 || t.h <= 0 {
            return false;
        }
        t.mips = build_mips(&t.px, t.w, t.h);
        true
    })
}

/// Draws nothing by itself: a host hands a target to [`draw`] (a slice of pixels cannot
/// be kept between calls). The uploads still go.
pub fn render(_dl: &DrawList, _fb_w: i32, _fb_h: i32) {
    run_before_render();
}

/// Draws the list into RGBA pixels, straight alpha, rows top to bottom.
pub fn render_to_rgba(dl: &DrawList, w: i32, h: i32, rgba: &mut Vec<u8>) -> bool {
    if w <= 0 || h <= 0 {
        return false;
    }
    rgba.clear();
    rgba.resize(w as usize * h as usize * 4, 0);
    // drawn whole, whatever part of the screen the list's own frame redraws
    let partial = draw_shared().partial;
    set_draw_shared(|d| d.partial = false);
    {
        let mut t = Target { pixels: rgba, width: w, height: h, stride: w as usize * 4, format: PixelFormat::Rgba8888, y0: 0, x0: 0 };
        draw(dl, w, h, &mut t);
    }
    set_draw_shared(|d| d.partial = partial);
    // straight alpha, as a picture file holds it
    for p in rgba.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        } else if a != 255 {
            for v in &mut p[..3] {
                *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    true
}

pub fn last_stats() -> FrameStats {
    ST.with(|s| s.borrow().stats)
}
