//! VP8, WebP's lossy codec (dil_webp.cpp's `Lossy`): a key frame of the VP8 video codec
//! (RFC 6386), 16x16 macroblocks, intra prediction, a 4x4 integer transform, a boolean
//! entropy coder and the in-loop deblocking filter over 4:2:0 YUV; then YUV to RGB as
//! libwebp does it ("fancy" chroma upsampling, 14-bit fixed point BT.601), and the alpha
//! plane of an ALPH chunk.

use crate::webp_lossless::MAX_PIXELS;
use crate::webp_tables::{AC_TABLE, B_MODES_PROBA, COEFFS_PROBA0, COEFFS_UPDATE_PROBA, DC_TABLE};

fn le16(p: &[u8]) -> u32 {
    p[0] as u32 | ((p[1] as u32) << 8)
}
fn le24(p: &[u8]) -> u32 {
    le16(p) | ((p[2] as u32) << 16)
}

/// RFC 6386's boolean entropy decoder.
#[derive(Clone, Copy, Default)]
struct BoolReader {
    p: usize,
    end: usize,
    value: u32,
    range: u32,
    count: i32,
    overrun: usize,
}

impl BoolReader {
    fn new(d: &[u8], start: usize, n: usize) -> BoolReader {
        let mut b = BoolReader { p: start, end: start + n, value: 0, range: 255, count: 0, overrun: 0 };
        b.value = (b.next_byte(d) as u32) << 8;
        b.value |= b.next_byte(d) as u32;
        b
    }

    fn next_byte(&mut self, d: &[u8]) -> u8 {
        if self.p < self.end {
            self.p += 1;
            return d[self.p - 1];
        }
        self.overrun += 1;
        0
    }

    fn bit(&mut self, d: &[u8], prob: u32) -> u32 {
        let split = 1 + (((self.range - 1) * prob) >> 8);
        let big = split << 8;
        let r;
        if self.value >= big {
            r = 1;
            self.range -= split;
            self.value -= big;
        } else {
            r = 0;
            self.range = split;
        }
        while self.range < 128 {
            self.value <<= 1;
            self.range <<= 1;
            self.count += 1;
            if self.count == 8 {
                self.count = 0;
                self.value |= self.next_byte(d) as u32;
            }
        }
        r
    }

    fn literal(&mut self, d: &[u8], mut bits: i32) -> i32 {
        let mut v = 0;
        while bits > 0 {
            bits -= 1;
            v |= (self.bit(d, 0x80) as i32) << bits;
        }
        v
    }

    fn signed_literal(&mut self, d: &[u8], bits: i32) -> i32 {
        let v = self.literal(d, bits);
        if self.bit(d, 0x80) != 0 { -v } else { v }
    }

    fn flag(&mut self, d: &[u8]) -> bool {
        self.bit(d, 0x80) != 0
    }

    /// A stream read far past its end is a file cut short, not one whose last byte happened
    /// to be needed early.
    fn truncated(&self) -> bool {
        self.overrun > 8
    }
}

const B_DC: u8 = 0;
const B_TM: u8 = 1;
const B_VE: u8 = 2;
const B_HE: u8 = 3;
const B_RD: u8 = 4;
const B_VR: u8 = 5;
const B_LD: u8 = 6;
const B_VL: u8 = 7;
const B_HD: u8 = 8;
const B_HU: u8 = 9;
const DC_NOTOP: u8 = 4;
const DC_NOLEFT: u8 = 5;
const DC_NOTOPLEFT: u8 = 6;

const BPS: isize = 32;
const Y_OFF: usize = (BPS + 8) as usize;
const U_OFF: usize = Y_OFF + (BPS * 16 + BPS) as usize;
const V_OFF: usize = U_OFF + 16;
const WS_SIZE: usize = (BPS * 17 + BPS * 9) as usize;

const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const CAT3: &[u32] = &[173, 148, 140];
const CAT4: &[u32] = &[176, 155, 140, 135];
const CAT5: &[u32] = &[180, 157, 141, 134, 130];
const CAT6: &[u32] = &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129];
const CAT3456: [&[u32]; 4] = [CAT3, CAT4, CAT5, CAT6];

fn clip8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}
fn sclip1(v: i32) -> i32 {
    v.clamp(-128, 127)
}
fn sclip2(v: i32) -> i32 {
    v.clamp(-16, 15)
}

/// `p` moved by `off` bytes.
fn at(p: usize, off: isize) -> usize {
    (p as isize + off) as usize
}

// ---------------------------------------------------------------------------
// Prediction (paragraph 12), in the 32-byte-stride work area libwebp uses, whose borders
// are exactly what the format says the edges of the picture read as.
// ---------------------------------------------------------------------------

fn avg3(a: i32, b: i32, c: i32) -> u8 {
    ((a + 2 * b + c + 2) >> 2) as u8
}
fn avg2(a: i32, b: i32) -> u8 {
    ((a + b + 1) >> 1) as u8
}

fn true_motion(ws: &mut [u8], dst: usize, size: usize) {
    let top = at(dst, -BPS);
    let tl = ws[top - 1] as i32;
    for y in 0..size {
        let row = dst + y * BPS as usize;
        let left = ws[row - 1] as i32;
        for x in 0..size {
            ws[row + x] = clip8(ws[top + x] as i32 + left - tl);
        }
    }
}

fn fill(ws: &mut [u8], dst: usize, size: usize, v: u8) {
    for j in 0..size {
        let r = dst + j * BPS as usize;
        ws[r..r + size].fill(v);
    }
}

fn copy_row_down(ws: &mut [u8], dst: usize, size: usize) {
    let top = at(dst, -BPS);
    for j in 0..size {
        ws.copy_within(top..top + size, dst + j * BPS as usize);
    }
}

fn fill_left(ws: &mut [u8], dst: usize, size: usize) {
    for j in 0..size {
        let r = dst + j * BPS as usize;
        let v = ws[r - 1];
        ws[r..r + size].fill(v);
    }
}

fn predict16(ws: &mut [u8], dst: usize, mode: u8) {
    let b = BPS as usize;
    let top = at(dst, -BPS);
    match mode {
        B_DC => {
            let mut dc = 16i32;
            for j in 0..16 {
                dc += ws[dst + j * b - 1] as i32 + ws[top + j] as i32;
            }
            fill(ws, dst, 16, (dc >> 5) as u8);
        }
        B_TM => true_motion(ws, dst, 16),
        B_VE => copy_row_down(ws, dst, 16),
        B_HE => fill_left(ws, dst, 16),
        DC_NOTOP => {
            let mut dc = 8i32;
            for j in 0..16 {
                dc += ws[dst + j * b - 1] as i32;
            }
            fill(ws, dst, 16, (dc >> 4) as u8);
        }
        DC_NOLEFT => {
            let mut dc = 8i32;
            for i in 0..16 {
                dc += ws[top + i] as i32;
            }
            fill(ws, dst, 16, (dc >> 4) as u8);
        }
        _ => fill(ws, dst, 16, 0x80), // DC_NOTOPLEFT
    }
}

fn predict8(ws: &mut [u8], dst: usize, mode: u8) {
    let b = BPS as usize;
    let top = at(dst, -BPS);
    match mode {
        B_DC => {
            let mut dc = 8i32;
            for i in 0..8 {
                dc += ws[top + i] as i32 + ws[dst + i * b - 1] as i32;
            }
            fill(ws, dst, 8, (dc >> 4) as u8);
        }
        B_TM => true_motion(ws, dst, 8),
        B_VE => copy_row_down(ws, dst, 8),
        B_HE => fill_left(ws, dst, 8),
        DC_NOTOP => {
            let mut dc = 4i32;
            for i in 0..8 {
                dc += ws[dst + i * b - 1] as i32;
            }
            fill(ws, dst, 8, (dc >> 3) as u8);
        }
        DC_NOLEFT => {
            let mut dc = 4i32;
            for i in 0..8 {
                dc += ws[top + i] as i32;
            }
            fill(ws, dst, 8, (dc >> 3) as u8);
        }
        _ => fill(ws, dst, 8, 0x80),
    }
}

fn predict4(ws: &mut [u8], dst: usize, mode: u8) {
    let b = BPS as usize;
    let top = at(dst, -BPS);
    let t = |ws: &[u8], i: isize| ws[at(top, i)] as i32;
    let l = |ws: &[u8], row: isize| ws[at(dst, -1 + row * BPS)] as i32;
    let set = |ws: &mut [u8], x: usize, y: usize, v: u8| ws[dst + x + y * b] = v;
    match mode {
        B_DC => {
            let mut dc = 4u32;
            for i in 0..4 {
                dc += ws[top + i] as u32 + ws[dst + i * b - 1] as u32;
            }
            fill(ws, dst, 4, (dc >> 3) as u8);
        }
        B_TM => true_motion(ws, dst, 4),
        B_VE => {
            let vals = [avg3(t(ws, -1), t(ws, 0), t(ws, 1)), avg3(t(ws, 0), t(ws, 1), t(ws, 2)), avg3(t(ws, 1), t(ws, 2), t(ws, 3)), avg3(t(ws, 2), t(ws, 3), t(ws, 4))];
            for i in 0..4 {
                ws[dst + i * b..dst + i * b + 4].copy_from_slice(&vals);
            }
        }
        B_HE => {
            let (a, bb, c, d, e) = (l(ws, -1), l(ws, 0), l(ws, 1), l(ws, 2), l(ws, 3));
            for (i, v) in [avg3(a, bb, c), avg3(bb, c, d), avg3(c, d, e), avg3(d, e, e)].into_iter().enumerate() {
                ws[dst + i * b..dst + i * b + 4].fill(v);
            }
        }
        B_RD => {
            let (i, j, k, ll, x) = (l(ws, 0), l(ws, 1), l(ws, 2), l(ws, 3), l(ws, -1));
            let (a, bb, c, d) = (t(ws, 0), t(ws, 1), t(ws, 2), t(ws, 3));
            set(ws, 0, 3, avg3(j, k, ll));
            let v = avg3(i, j, k);
            set(ws, 1, 3, v);
            set(ws, 0, 2, v);
            let v = avg3(x, i, j);
            set(ws, 2, 3, v);
            set(ws, 1, 2, v);
            set(ws, 0, 1, v);
            let v = avg3(a, x, i);
            set(ws, 3, 3, v);
            set(ws, 2, 2, v);
            set(ws, 1, 1, v);
            set(ws, 0, 0, v);
            let v = avg3(bb, a, x);
            set(ws, 3, 2, v);
            set(ws, 2, 1, v);
            set(ws, 1, 0, v);
            let v = avg3(c, bb, a);
            set(ws, 3, 1, v);
            set(ws, 2, 0, v);
            set(ws, 3, 0, avg3(d, c, bb));
        }
        B_LD => {
            let (a, bb, c, d) = (t(ws, 0), t(ws, 1), t(ws, 2), t(ws, 3));
            let (e, f, g, h) = (t(ws, 4), t(ws, 5), t(ws, 6), t(ws, 7));
            set(ws, 0, 0, avg3(a, bb, c));
            let v = avg3(bb, c, d);
            set(ws, 1, 0, v);
            set(ws, 0, 1, v);
            let v = avg3(c, d, e);
            set(ws, 2, 0, v);
            set(ws, 1, 1, v);
            set(ws, 0, 2, v);
            let v = avg3(d, e, f);
            set(ws, 3, 0, v);
            set(ws, 2, 1, v);
            set(ws, 1, 2, v);
            set(ws, 0, 3, v);
            let v = avg3(e, f, g);
            set(ws, 3, 1, v);
            set(ws, 2, 2, v);
            set(ws, 1, 3, v);
            let v = avg3(f, g, h);
            set(ws, 3, 2, v);
            set(ws, 2, 3, v);
            set(ws, 3, 3, avg3(g, h, h));
        }
        B_VR => {
            let (i, j, k, x) = (l(ws, 0), l(ws, 1), l(ws, 2), l(ws, -1));
            let (a, bb, c, d) = (t(ws, 0), t(ws, 1), t(ws, 2), t(ws, 3));
            let v = avg2(x, a);
            set(ws, 0, 0, v);
            set(ws, 1, 2, v);
            let v = avg2(a, bb);
            set(ws, 1, 0, v);
            set(ws, 2, 2, v);
            let v = avg2(bb, c);
            set(ws, 2, 0, v);
            set(ws, 3, 2, v);
            set(ws, 3, 0, avg2(c, d));
            set(ws, 0, 3, avg3(k, j, i));
            set(ws, 0, 2, avg3(j, i, x));
            let v = avg3(i, x, a);
            set(ws, 0, 1, v);
            set(ws, 1, 3, v);
            let v = avg3(x, a, bb);
            set(ws, 1, 1, v);
            set(ws, 2, 3, v);
            let v = avg3(a, bb, c);
            set(ws, 2, 1, v);
            set(ws, 3, 3, v);
            set(ws, 3, 1, avg3(bb, c, d));
        }
        B_VL => {
            let (a, bb, c, d) = (t(ws, 0), t(ws, 1), t(ws, 2), t(ws, 3));
            let (e, f, g, h) = (t(ws, 4), t(ws, 5), t(ws, 6), t(ws, 7));
            set(ws, 0, 0, avg2(a, bb));
            let v = avg2(bb, c);
            set(ws, 1, 0, v);
            set(ws, 0, 2, v);
            let v = avg2(c, d);
            set(ws, 2, 0, v);
            set(ws, 1, 2, v);
            let v = avg2(d, e);
            set(ws, 3, 0, v);
            set(ws, 2, 2, v);
            set(ws, 0, 1, avg3(a, bb, c));
            let v = avg3(bb, c, d);
            set(ws, 1, 1, v);
            set(ws, 0, 3, v);
            let v = avg3(c, d, e);
            set(ws, 2, 1, v);
            set(ws, 1, 3, v);
            let v = avg3(d, e, f);
            set(ws, 3, 1, v);
            set(ws, 2, 3, v);
            set(ws, 3, 2, avg3(e, f, g));
            set(ws, 3, 3, avg3(f, g, h));
        }
        B_HU => {
            let (i, j, k, ll) = (l(ws, 0), l(ws, 1), l(ws, 2), l(ws, 3));
            set(ws, 0, 0, avg2(i, j));
            let v = avg2(j, k);
            set(ws, 2, 0, v);
            set(ws, 0, 1, v);
            let v = avg2(k, ll);
            set(ws, 2, 1, v);
            set(ws, 0, 2, v);
            set(ws, 1, 0, avg3(i, j, k));
            let v = avg3(j, k, ll);
            set(ws, 3, 0, v);
            set(ws, 1, 1, v);
            let v = avg3(k, ll, ll);
            set(ws, 3, 1, v);
            set(ws, 1, 2, v);
            for (x, y) in [(3, 2), (2, 2), (0, 3), (1, 3), (2, 3), (3, 3)] {
                set(ws, x, y, ll as u8);
            }
        }
        _ => {
            // B_HD
            let (i, j, k, ll, x) = (l(ws, 0), l(ws, 1), l(ws, 2), l(ws, 3), l(ws, -1));
            let (a, bb, c) = (t(ws, 0), t(ws, 1), t(ws, 2));
            let v = avg2(i, x);
            set(ws, 0, 0, v);
            set(ws, 2, 1, v);
            let v = avg2(j, i);
            set(ws, 0, 1, v);
            set(ws, 2, 2, v);
            let v = avg2(k, j);
            set(ws, 0, 2, v);
            set(ws, 2, 3, v);
            set(ws, 0, 3, avg2(ll, k));
            set(ws, 3, 0, avg3(a, bb, c));
            set(ws, 2, 0, avg3(x, a, bb));
            let v = avg3(i, x, a);
            set(ws, 1, 0, v);
            set(ws, 3, 1, v);
            let v = avg3(j, i, x);
            set(ws, 1, 1, v);
            set(ws, 3, 2, v);
            let v = avg3(k, j, i);
            set(ws, 1, 2, v);
            set(ws, 3, 3, v);
            set(ws, 1, 3, avg3(ll, k, j));
        }
    }
}

// ---------------------------------------------------------------------------
// The inverse transforms (paragraph 14)
// ---------------------------------------------------------------------------

fn mul1(a: i32) -> i32 {
    ((a * 20091) >> 16) + a
}
fn mul2(a: i32) -> i32 {
    (a * 35468) >> 16
}

/// Adds the 4x4 inverse DCT of `input` to the block at `dst` of `ws`.
fn transform(input: &[i16], ws: &mut [u8], dst: usize) {
    let mut c = [0i32; 16];
    for i in 0..4 {
        let x = |k: usize| input[i + k] as i32;
        let a = x(0) + x(8);
        let b = x(0) - x(8);
        let cc = mul2(x(4)) - mul1(x(12));
        let d = mul1(x(4)) + mul2(x(12));
        c[i * 4] = a + d;
        c[i * 4 + 1] = b + cc;
        c[i * 4 + 2] = b - cc;
        c[i * 4 + 3] = a - d;
    }
    for i in 0..4 {
        let t = |k: usize| c[i + k];
        let dc = t(0) + 4;
        let a = dc + t(8);
        let b = dc - t(8);
        let cc = mul2(t(4)) - mul1(t(12));
        let d = mul1(t(4)) + mul2(t(12));
        let row = dst + i * BPS as usize;
        ws[row] = clip8(ws[row] as i32 + ((a + d) >> 3));
        ws[row + 1] = clip8(ws[row + 1] as i32 + ((b + cc) >> 3));
        ws[row + 2] = clip8(ws[row + 2] as i32 + ((b - cc) >> 3));
        ws[row + 3] = clip8(ws[row + 3] as i32 + ((a - d) >> 3));
    }
}

/// The Walsh-Hadamard transform of a 16x16 block's second-order DC block, into the DC of
/// each of its sixteen 4x4 blocks.
fn transform_wht(input: &[i16; 16], out: &mut [i16]) {
    let mut tmp = [0i32; 16];
    for i in 0..4 {
        let x = |k: usize| input[k + i] as i32;
        let a0 = x(0) + x(12);
        let a1 = x(4) + x(8);
        let a2 = x(4) - x(8);
        let a3 = x(0) - x(12);
        tmp[i] = a0 + a1;
        tmp[8 + i] = a0 - a1;
        tmp[4 + i] = a3 + a2;
        tmp[12 + i] = a3 - a2;
    }
    for i in 0..4 {
        let dc = tmp[i * 4] + 3;
        let a0 = dc + tmp[3 + i * 4];
        let a1 = tmp[1 + i * 4] + tmp[2 + i * 4];
        let a2 = tmp[1 + i * 4] - tmp[2 + i * 4];
        let a3 = dc - tmp[3 + i * 4];
        let o = i * 64;
        out[o] = ((a0 + a1) >> 3) as i16;
        out[o + 16] = ((a3 + a2) >> 3) as i16;
        out[o + 32] = ((a0 - a1) >> 3) as i16;
        out[o + 48] = ((a3 - a2) >> 3) as i16;
    }
}

// ---------------------------------------------------------------------------
// The loop filter (paragraph 15), over a plane: `p` an index into it, `step` the distance
// across the edge
// ---------------------------------------------------------------------------

fn px(d: &[u8], p: usize, k: isize, step: isize) -> i32 {
    d[at(p, k * step)] as i32
}

fn filter2(d: &mut [u8], p: usize, step: isize) {
    let (p1, p0, q0, q1) = (px(d, p, -2, step), px(d, p, -1, step), px(d, p, 0, step), px(d, p, 1, step));
    let a = 3 * (q0 - p0) + sclip1(p1 - q1);
    let a1 = sclip2((a + 4) >> 3);
    let a2 = sclip2((a + 3) >> 3);
    d[at(p, -step)] = clip8(p0 + a2);
    d[p] = clip8(q0 - a1);
}

fn filter4(d: &mut [u8], p: usize, step: isize) {
    let (p1, p0, q0, q1) = (px(d, p, -2, step), px(d, p, -1, step), px(d, p, 0, step), px(d, p, 1, step));
    let a = 3 * (q0 - p0);
    let a1 = sclip2((a + 4) >> 3);
    let a2 = sclip2((a + 3) >> 3);
    let a3 = (a1 + 1) >> 1;
    d[at(p, -2 * step)] = clip8(p1 + a3);
    d[at(p, -step)] = clip8(p0 + a2);
    d[p] = clip8(q0 - a1);
    d[at(p, step)] = clip8(q1 - a3);
}

fn filter6(d: &mut [u8], p: usize, step: isize) {
    let (p2, p1, p0) = (px(d, p, -3, step), px(d, p, -2, step), px(d, p, -1, step));
    let (q0, q1, q2) = (px(d, p, 0, step), px(d, p, 1, step), px(d, p, 2, step));
    let a = sclip1(3 * (q0 - p0) + sclip1(p1 - q1));
    let a1 = (27 * a + 63) >> 7;
    let a2 = (18 * a + 63) >> 7;
    let a3 = (9 * a + 63) >> 7;
    d[at(p, -3 * step)] = clip8(p2 + a3);
    d[at(p, -2 * step)] = clip8(p1 + a2);
    d[at(p, -step)] = clip8(p0 + a1);
    d[p] = clip8(q0 - a1);
    d[at(p, step)] = clip8(q1 - a2);
    d[at(p, 2 * step)] = clip8(q2 - a3);
}

fn hev(d: &[u8], p: usize, step: isize, thresh: i32) -> bool {
    let (p1, p0, q0, q1) = (px(d, p, -2, step), px(d, p, -1, step), px(d, p, 0, step), px(d, p, 1, step));
    (p1 - p0).abs() > thresh || (q1 - q0).abs() > thresh
}

fn needs_filter(d: &[u8], p: usize, step: isize, t: i32) -> bool {
    let (p1, p0, q0, q1) = (px(d, p, -2, step), px(d, p, -1, step), px(d, p, 0, step), px(d, p, 1, step));
    4 * (p0 - q0).abs() + (p1 - q1).abs() <= t
}

fn needs_filter2(d: &[u8], p: usize, step: isize, t: i32, it: i32) -> bool {
    let (p3, p2, p1, p0) = (px(d, p, -4, step), px(d, p, -3, step), px(d, p, -2, step), px(d, p, -1, step));
    let (q0, q1, q2, q3) = (px(d, p, 0, step), px(d, p, 1, step), px(d, p, 2, step), px(d, p, 3, step));
    if 4 * (p0 - q0).abs() + (p1 - q1).abs() > t {
        return false;
    }
    (p3 - p2).abs() <= it && (p2 - p1).abs() <= it && (p1 - p0).abs() <= it && (q3 - q2).abs() <= it && (q2 - q1).abs() <= it && (q1 - q0).abs() <= it
}

fn simple_filter(d: &mut [u8], mut p: usize, hstride: isize, vstride: isize, thresh: i32) {
    let t2 = 2 * thresh + 1;
    for _ in 0..16 {
        if needs_filter(d, p, hstride, t2) {
            filter2(d, p, hstride);
        }
        p = at(p, vstride);
    }
}

/// Across a macroblock edge (six pixels touched) or an inner one (four).
#[allow(clippy::too_many_arguments)]
fn edge_filter(d: &mut [u8], mut p: usize, hstride: isize, vstride: isize, size: usize, thresh: i32, ithresh: i32, hev_t: i32, inner: bool) {
    let t2 = 2 * thresh + 1;
    for _ in 0..size {
        if needs_filter2(d, p, hstride, t2, ithresh) {
            if hev(d, p, hstride, hev_t) {
                filter2(d, p, hstride);
            } else if inner {
                filter4(d, p, hstride);
            } else {
                filter6(d, p, hstride);
            }
        }
        p = at(p, vstride);
    }
}

// ---------------------------------------------------------------------------
// The decoder
// ---------------------------------------------------------------------------

/// A decoded VP8 picture: its planes, macroblock-aligned.
#[derive(Default)]
pub(crate) struct Planes {
    pub width: i32,
    pub height: i32,
    pub y_stride: usize,
    pub uv_stride: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
struct Quant {
    y1: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
}

#[derive(Clone, Copy, Default)]
struct FInfo {
    limit: i32,
    ilevel: i32,
    hev: i32,
}

#[derive(Clone, Copy, Default)]
struct Top {
    y: [u8; 16],
    u: [u8; 8],
    v: [u8; 8],
}

/// Which of the neighbouring blocks had coefficients: the context the next block's first
/// token is read in.
#[derive(Clone, Copy, Default)]
struct Nz {
    y: [u8; 4],
    u: [u8; 2],
    v: [u8; 2],
    dc: u8,
}

struct Lossy<'a> {
    d: &'a [u8],
    width: i32,
    height: i32,
    mb_w: usize,
    mb_h: usize,
    use_segment: bool,
    update_map: bool,
    absolute_delta: bool,
    seg_quant: [i32; 4],
    seg_filter: [i32; 4],
    seg_probs: [u32; 3],
    simple: bool,
    level: i32,
    sharpness: i32,
    use_lf_delta: bool,
    ref_lf_delta: [i32; 4],
    mode_lf_delta: [i32; 4],
    filter_type: i32,
    br: BoolReader,
    parts: [BoolReader; 8],
    num_parts: usize,
    dqm: [Quant; 4],
    /// `[4][8][3][11]`, flat
    probs: [u8; 1056],
    use_skip: bool,
    skip_p: u32,
    fstr: [[FInfo; 2]; 4],
}

fn probs_at(t: usize, b: usize, c: usize) -> usize {
    ((t * 8 + b) * 3 + c) * 11
}

/// A VP8 stream into its planes.
pub(crate) fn decode(data: &[u8]) -> Result<Planes, String> {
    let mut l = Lossy {
        d: data,
        width: 0,
        height: 0,
        mb_w: 0,
        mb_h: 0,
        use_segment: false,
        update_map: false,
        absolute_delta: true,
        seg_quant: [0; 4],
        seg_filter: [0; 4],
        seg_probs: [255; 3],
        simple: false,
        level: 0,
        sharpness: 0,
        use_lf_delta: false,
        ref_lf_delta: [0; 4],
        mode_lf_delta: [0; 4],
        filter_type: 0,
        br: BoolReader::default(),
        parts: [BoolReader::default(); 8],
        num_parts: 1,
        dqm: [Quant::default(); 4],
        probs: [0; 1056],
        use_skip: false,
        skip_p: 0,
        fstr: [[FInfo::default(); 2]; 4],
    };
    l.headers()?;
    l.frame()
}

impl Lossy<'_> {
    fn headers(&mut self) -> Result<(), String> {
        let d = self.d;
        let mut size = d.len();
        if size < 10 {
            return Err("a lossy WebP cut short".into());
        }
        let bits = le24(d);
        let key = bits & 1 == 0;
        let profile = (bits >> 1) & 7;
        let show = (bits >> 4) & 1 != 0;
        let part0 = (bits >> 5) as usize;
        if !key {
            return Err("a lossy WebP that is not a key frame".into());
        }
        if profile > 3 || !show {
            return Err("a lossy WebP with a frame header DIL cannot read".into());
        }
        if d[3] != 0x9D || d[4] != 0x01 || d[5] != 0x2A {
            return Err("a lossy WebP without its start code".into());
        }
        self.width = (le16(&d[6..]) & 0x3FFF) as i32;
        self.height = (le16(&d[8..]) & 0x3FFF) as i32;
        if self.width <= 0 || self.height <= 0 {
            return Err("a lossy WebP with no size".into());
        }
        if self.width as usize * self.height as usize > MAX_PIXELS {
            return Err("a WebP too large to decode".into());
        }
        self.mb_w = (self.width as usize + 15) >> 4;
        self.mb_h = (self.height as usize + 15) >> 4;
        let mut buf = 10usize;
        size -= 10;
        if part0 > size {
            return Err("a lossy WebP whose first partition is cut short".into());
        }
        self.br = BoolReader::new(d, buf, part0);
        buf += part0;
        size -= part0;
        let mut br = self.br;

        br.flag(d); // colour space
        br.flag(d); // clamping type

        // Segments (paragraph 9.3).
        self.use_segment = br.flag(d);
        if self.use_segment {
            self.update_map = br.flag(d);
            if br.flag(d) {
                self.absolute_delta = br.flag(d);
                for s in 0..4 {
                    self.seg_quant[s] = if br.flag(d) { br.signed_literal(d, 7) } else { 0 };
                }
                for s in 0..4 {
                    self.seg_filter[s] = if br.flag(d) { br.signed_literal(d, 6) } else { 0 };
                }
            }
            if self.update_map {
                for s in 0..3 {
                    self.seg_probs[s] = if br.flag(d) { br.literal(d, 8) as u32 } else { 255 };
                }
            }
        } else {
            self.update_map = false;
        }

        // The loop filter (paragraph 9.4).
        self.simple = br.flag(d);
        self.level = br.literal(d, 6);
        self.sharpness = br.literal(d, 3);
        self.use_lf_delta = br.flag(d);
        if self.use_lf_delta && br.flag(d) {
            for i in 0..4 {
                if br.flag(d) {
                    self.ref_lf_delta[i] = br.signed_literal(d, 6);
                }
            }
            for i in 0..4 {
                if br.flag(d) {
                    self.mode_lf_delta[i] = br.signed_literal(d, 6);
                }
            }
        }
        self.filter_type = if self.level == 0 {
            0
        } else if self.simple {
            1
        } else {
            2
        };

        // The token partitions (paragraph 9.5).
        self.num_parts = 1 << br.literal(d, 2);
        {
            let last = self.num_parts - 1;
            if size < 3 * last {
                return Err("a lossy WebP whose partitions are cut short".into());
            }
            let mut sz = buf;
            let mut start = buf + last * 3;
            let mut left = size - last * 3;
            for p in 0..last {
                let psize = (le24(&d[sz..]) as usize).min(left);
                self.parts[p] = BoolReader::new(d, start, psize);
                start += psize;
                left -= psize;
                sz += 3;
            }
            self.parts[last] = BoolReader::new(d, start, left);
            if left == 0 {
                return Err("a lossy WebP with no picture data".into());
            }
        }

        // Quantisers (paragraph 9.6).
        {
            let base_q0 = br.literal(d, 7);
            let mut delta = || if br.flag(d) { br.signed_literal(d, 4) } else { 0 };
            let (dqy1_dc, dqy2_dc, dqy2_ac, dquv_dc, dquv_ac) = (delta(), delta(), delta(), delta(), delta());
            let clip = |v: i32, m: i32| v.clamp(0, m) as usize;
            for i in 0..4 {
                let q;
                if self.use_segment {
                    q = self.seg_quant[i] + if self.absolute_delta { 0 } else { base_q0 };
                } else if i > 0 {
                    self.dqm[i] = self.dqm[0];
                    continue;
                } else {
                    q = base_q0;
                }
                let m = &mut self.dqm[i];
                m.y1[0] = DC_TABLE[clip(q + dqy1_dc, 127)] as i32;
                m.y1[1] = AC_TABLE[clip(q, 127)] as i32;
                m.y2[0] = DC_TABLE[clip(q + dqy2_dc, 127)] as i32 * 2;
                m.y2[1] = ((AC_TABLE[clip(q + dqy2_ac, 127)] as i32 * 101581) >> 16).max(8);
                m.uv[0] = DC_TABLE[clip(q + dquv_dc, 117)] as i32;
                m.uv[1] = AC_TABLE[clip(q + dquv_ac, 127)] as i32;
            }
        }

        br.flag(d); // refresh the probabilities: a still has nothing to keep them for

        // Token probabilities (paragraph 13.4).
        for i in 0..1056 {
            self.probs[i] = if br.bit(d, COEFFS_UPDATE_PROBA[i] as u32) != 0 { br.literal(d, 8) as u8 } else { COEFFS_PROBA0[i] };
        }
        self.use_skip = br.flag(d);
        if self.use_skip {
            self.skip_p = br.literal(d, 8) as u32;
        }

        // Filter strengths per segment and per kind of macroblock.
        if self.filter_type > 0 {
            for s in 0..4 {
                let mut base = self.level;
                if self.use_segment {
                    base = self.seg_filter[s];
                    if !self.absolute_delta {
                        base += self.level;
                    }
                }
                for i4 in 0..=1 {
                    let f = &mut self.fstr[s][i4];
                    let mut level = base;
                    if self.use_lf_delta {
                        level += self.ref_lf_delta[0];
                        if i4 == 1 {
                            level += self.mode_lf_delta[0];
                        }
                    }
                    level = level.clamp(0, 63);
                    if level > 0 {
                        let mut ilevel = level;
                        if self.sharpness > 0 {
                            ilevel >>= if self.sharpness > 4 { 2 } else { 1 };
                            ilevel = ilevel.min(9 - self.sharpness);
                        }
                        ilevel = ilevel.max(1);
                        f.ilevel = ilevel;
                        f.limit = 2 * level + ilevel;
                        f.hev = if level >= 40 {
                            2
                        } else if level >= 15 {
                            1
                        } else {
                            0
                        };
                    } else {
                        f.limit = 0;
                    }
                }
            }
        }
        if br.truncated() {
            return Err("a lossy WebP whose header is cut short".into());
        }
        self.br = br;
        Ok(())
    }

    fn large_value(&self, br: &mut BoolReader, p: usize) -> i32 {
        let (d, pr) = (self.d, &self.probs);
        let v;
        if br.bit(d, pr[p + 3] as u32) == 0 {
            if br.bit(d, pr[p + 4] as u32) == 0 {
                v = 2;
            } else {
                v = 3 + br.bit(d, pr[p + 5] as u32) as i32;
            }
        } else if br.bit(d, pr[p + 6] as u32) == 0 {
            if br.bit(d, pr[p + 7] as u32) == 0 {
                v = 5 + br.bit(d, 159) as i32;
            } else {
                let mut x = 7 + 2 * br.bit(d, 165) as i32;
                x += br.bit(d, 145) as i32;
                v = x;
            }
        } else {
            let bit1 = br.bit(d, pr[p + 8] as u32) as usize;
            let bit0 = br.bit(d, pr[p + 9 + bit1] as u32) as usize;
            let cat = 2 * bit1 + bit0;
            let mut x = 0i32;
            for &t in CAT3456[cat] {
                x += x + br.bit(d, t) as i32;
            }
            v = x + 3 + (8 << cat);
        }
        v
    }

    /// One block's coefficients, from position `n` on. Returns one past the last
    /// coefficient that was not zero.
    fn coeffs(&self, br: &mut BoolReader, ty: usize, ctx: usize, dq: [i32; 2], mut n: usize, out: &mut [i16]) -> usize {
        let d = self.d;
        let mut p = probs_at(ty, BANDS[n], ctx);
        while n < 16 {
            if br.bit(d, self.probs[p] as u32) == 0 {
                return n;
            }
            while br.bit(d, self.probs[p + 1] as u32) == 0 {
                n += 1;
                if n == 16 {
                    return 16;
                }
                p = probs_at(ty, BANDS[n], 0);
            }
            let v;
            let nb = BANDS[n + 1];
            if br.bit(d, self.probs[p + 2] as u32) == 0 {
                v = 1;
                p = probs_at(ty, nb, 1);
            } else {
                v = self.large_value(br, p);
                p = probs_at(ty, nb, 2);
            }
            let s = if br.bit(d, 0x80) != 0 { -v } else { v };
            out[ZIGZAG[n]] = (s * dq[usize::from(n > 0)]) as i16;
            n += 1;
        }
        16
    }

    fn frame(&mut self) -> Result<Planes, String> {
        let d = self.d;
        let (mb_w, mb_h) = (self.mb_w, self.mb_h);
        let mut out = Planes { width: self.width, height: self.height, y_stride: mb_w * 16, uv_stride: mb_w * 8, ..Planes::default() };
        out.y = vec![0; out.y_stride * mb_h * 16];
        out.u = vec![0; out.uv_stride * mb_h * 8];
        out.v = vec![0; out.uv_stride * mb_h * 8];

        let mut intra_t = vec![B_DC; mb_w * 4];
        let mut top_nz = vec![Nz::default(); mb_w];
        let mut left_nz;
        let mut top = vec![Top::default(); mb_w];
        let mut finfo = vec![FInfo::default(); mb_w * mb_h];
        let mut finner = vec![0u8; mb_w * mb_h];

        let mut ws = [0u8; WS_SIZE];
        let (y_dst, u_dst, v_dst) = (Y_OFF, U_OFF, V_OFF);
        let b = BPS as usize;

        let mut imodes = [0u8; 16];
        let nz_code = |nz: usize, dc_nz: bool| -> i32 {
            if nz > 3 {
                3
            } else if nz > 1 {
                2
            } else {
                i32::from(dc_nz)
            }
        };

        for mb_y in 0..mb_h {
            let part = mb_y & (self.num_parts - 1);
            let mut tokens = self.parts[part];
            let mut intra_l = [B_DC; 4];
            left_nz = Nz::default();

            // The left edge of the row, and the top one for the first row.
            for j in 0..16 {
                ws[y_dst + j * b - 1] = 129;
            }
            for j in 0..8 {
                ws[u_dst + j * b - 1] = 129;
                ws[v_dst + j * b - 1] = 129;
            }
            if mb_y > 0 {
                for o in [y_dst, u_dst, v_dst] {
                    ws[o - b - 1] = 129;
                }
            } else {
                ws[y_dst - b - 1..y_dst - b - 1 + 21].fill(127);
                ws[u_dst - b - 1..u_dst - b - 1 + 9].fill(127);
                ws[v_dst - b - 1..v_dst - b - 1 + 9].fill(127);
            }

            for mb_x in 0..mb_w {
                let mut br = self.br;
                // Modes (paragraph 11), from the first partition.
                let mut segment = 0usize;
                if self.update_map {
                    segment = if br.bit(d, self.seg_probs[0]) == 0 { br.bit(d, self.seg_probs[1]) as usize } else { br.bit(d, self.seg_probs[2]) as usize + 2 };
                }
                let skip_flag = self.use_skip && br.bit(d, self.skip_p) != 0;
                let is_i4 = br.bit(d, 145) == 0;
                let tm = mb_x * 4;
                let mut ymode = 0u8;
                if !is_i4 {
                    ymode = if br.bit(d, 156) != 0 {
                        if br.bit(d, 128) != 0 { B_TM } else { B_HE }
                    } else if br.bit(d, 163) != 0 {
                        B_VE
                    } else {
                        B_DC
                    };
                    intra_t[tm..tm + 4].fill(ymode);
                    intra_l = [ymode; 4];
                } else {
                    for y in 0..4 {
                        let mut m = intra_l[y];
                        for x in 0..4 {
                            let prob = (intra_t[tm + x] as usize * 10 + m as usize) * 9;
                            let pb = |br: &mut BoolReader, k: usize| br.bit(d, B_MODES_PROBA[prob + k] as u32) != 0;
                            m = if !pb(&mut br, 0) {
                                B_DC
                            } else if !pb(&mut br, 1) {
                                B_TM
                            } else if !pb(&mut br, 2) {
                                B_VE
                            } else if !pb(&mut br, 3) {
                                if !pb(&mut br, 4) {
                                    B_HE
                                } else if !pb(&mut br, 5) {
                                    B_RD
                                } else {
                                    B_VR
                                }
                            } else if !pb(&mut br, 6) {
                                B_LD
                            } else if !pb(&mut br, 7) {
                                B_VL
                            } else if !pb(&mut br, 8) {
                                B_HD
                            } else {
                                B_HU
                            };
                            intra_t[tm + x] = m;
                            imodes[y * 4 + x] = m;
                        }
                        intra_l[y] = m;
                    }
                }
                let uvmode = if br.bit(d, 142) == 0 {
                    B_DC
                } else if br.bit(d, 114) == 0 {
                    B_VE
                } else if br.bit(d, 183) != 0 {
                    B_TM
                } else {
                    B_HE
                };
                self.br = br;

                // Residuals (paragraph 13), from this row's token partition.
                let tnz = &mut top_nz[mb_x];
                let mut no_coeffs = true;
                let mut coeffs_buf = [0i16; 384];
                let mut codes_y = [0i32; 16];
                let mut codes_u = [0i32; 4];
                let mut codes_v = [0i32; 4];
                if !skip_flag {
                    let q = self.dqm[segment];
                    let mut dst = 0usize;
                    let first;
                    let ac_type;
                    if !is_i4 {
                        let mut dc = [0i16; 16];
                        let ctx = (tnz.dc + left_nz.dc) as usize;
                        let nz = self.coeffs(&mut tokens, 1, ctx, q.y2, 0, &mut dc);
                        let f = u8::from(nz > 0);
                        tnz.dc = f;
                        left_nz.dc = f;
                        if nz > 1 {
                            transform_wht(&dc, &mut coeffs_buf);
                        } else {
                            let dc0 = ((dc[0] as i32 + 3) >> 3) as i16;
                            for i in (0..256).step_by(16) {
                                coeffs_buf[i] = dc0;
                            }
                        }
                        first = 1;
                        ac_type = 0;
                    } else {
                        first = 0;
                        ac_type = 3;
                    }
                    for y in 0..4 {
                        for x in 0..4 {
                            let ctx = (left_nz.y[y] + tnz.y[x]) as usize;
                            let nz = self.coeffs(&mut tokens, ac_type, ctx, q.y1, first, &mut coeffs_buf[dst..dst + 16]);
                            let f = u8::from(nz > first);
                            left_nz.y[y] = f;
                            tnz.y[x] = f;
                            codes_y[y * 4 + x] = nz_code(nz, coeffs_buf[dst] != 0);
                            if codes_y[y * 4 + x] != 0 {
                                no_coeffs = false;
                            }
                            dst += 16;
                        }
                    }
                    for ch in 0..2 {
                        for y in 0..2 {
                            for x in 0..2 {
                                let (tn, ln) = if ch == 0 { (tnz.u[x], left_nz.u[y]) } else { (tnz.v[x], left_nz.v[y]) };
                                let ctx = (ln + tn) as usize;
                                let nz = self.coeffs(&mut tokens, 2, ctx, q.uv, 0, &mut coeffs_buf[dst..dst + 16]);
                                let f = u8::from(nz > 0);
                                if ch == 0 {
                                    left_nz.u[y] = f;
                                    tnz.u[x] = f;
                                } else {
                                    left_nz.v[y] = f;
                                    tnz.v[x] = f;
                                }
                                let code = nz_code(nz, coeffs_buf[dst] != 0);
                                if ch == 0 {
                                    codes_u[y * 2 + x] = code;
                                } else {
                                    codes_v[y * 2 + x] = code;
                                }
                                if code != 0 {
                                    no_coeffs = false;
                                }
                                dst += 16;
                            }
                        }
                    }
                } else {
                    left_nz.y = [0; 4];
                    tnz.y = [0; 4];
                    left_nz.u = [0; 2];
                    tnz.u = [0; 2];
                    left_nz.v = [0; 2];
                    tnz.v = [0; 2];
                    if !is_i4 {
                        left_nz.dc = 0;
                        tnz.dc = 0;
                    }
                }
                if tokens.truncated() || self.br.truncated() {
                    return Err("a lossy WebP cut short".into());
                }

                if self.filter_type > 0 {
                    let i = mb_y * mb_w + mb_x;
                    finfo[i] = self.fstr[segment][usize::from(is_i4)];
                    finner[i] = u8::from(is_i4 || !(skip_flag || no_coeffs));
                }

                // Reconstruction (paragraph 12 and 14) in the work area.
                if mb_x > 0 {
                    for j in -1isize..16 {
                        let r = at(y_dst, j * BPS);
                        ws.copy_within(r + 12..r + 16, r - 4);
                    }
                    for j in -1isize..8 {
                        let r = at(u_dst, j * BPS);
                        ws.copy_within(r + 4..r + 8, r - 4);
                        let r = at(v_dst, j * BPS);
                        ws.copy_within(r + 4..r + 8, r - 4);
                    }
                }
                let ty = top[mb_x];
                if mb_y > 0 {
                    ws[y_dst - b..y_dst - b + 16].copy_from_slice(&ty.y);
                    ws[u_dst - b..u_dst - b + 8].copy_from_slice(&ty.u);
                    ws[v_dst - b..v_dst - b + 8].copy_from_slice(&ty.v);
                }
                if is_i4 {
                    let top_right = y_dst - b + 16;
                    if mb_y > 0 {
                        if mb_x + 1 >= mb_w {
                            ws[top_right..top_right + 4].fill(ty.y[15]);
                        } else {
                            ws[top_right..top_right + 4].copy_from_slice(&top[mb_x + 1].y[..4]);
                        }
                    }
                    for k in 1..=3 {
                        ws.copy_within(top_right..top_right + 4, top_right + k * 4 * b);
                    }
                    for n in 0..16 {
                        let dd = y_dst + (n & 3) * 4 + (n >> 2) * 4 * b;
                        predict4(&mut ws, dd, imodes[n]);
                        if codes_y[n] != 0 {
                            transform(&coeffs_buf[n * 16..n * 16 + 16], &mut ws, dd);
                        }
                    }
                } else {
                    predict16(&mut ws, y_dst, edge_mode(mb_x, mb_y, ymode));
                    for n in 0..16 {
                        if codes_y[n] != 0 {
                            transform(&coeffs_buf[n * 16..n * 16 + 16], &mut ws, y_dst + (n & 3) * 4 + (n >> 2) * 4 * b);
                        }
                    }
                }
                {
                    let m = edge_mode(mb_x, mb_y, uvmode);
                    predict8(&mut ws, u_dst, m);
                    predict8(&mut ws, v_dst, m);
                    for n in 0..4 {
                        let off = (n & 1) * 4 + (n >> 1) * 4 * b;
                        if codes_u[n] != 0 {
                            transform(&coeffs_buf[256 + n * 16..256 + n * 16 + 16], &mut ws, u_dst + off);
                        }
                        if codes_v[n] != 0 {
                            transform(&coeffs_buf[320 + n * 16..320 + n * 16 + 16], &mut ws, v_dst + off);
                        }
                    }
                }
                if mb_y + 1 < mb_h {
                    let t = &mut top[mb_x];
                    t.y.copy_from_slice(&ws[y_dst + 15 * b..y_dst + 15 * b + 16]);
                    t.u.copy_from_slice(&ws[u_dst + 7 * b..u_dst + 7 * b + 8]);
                    t.v.copy_from_slice(&ws[v_dst + 7 * b..v_dst + 7 * b + 8]);
                }

                let yo = mb_y * 16 * out.y_stride + mb_x * 16;
                let uo = mb_y * 8 * out.uv_stride + mb_x * 8;
                for j in 0..16 {
                    out.y[yo + j * out.y_stride..yo + j * out.y_stride + 16].copy_from_slice(&ws[y_dst + j * b..y_dst + j * b + 16]);
                }
                for j in 0..8 {
                    out.u[uo + j * out.uv_stride..uo + j * out.uv_stride + 8].copy_from_slice(&ws[u_dst + j * b..u_dst + j * b + 8]);
                    out.v[uo + j * out.uv_stride..uo + j * out.uv_stride + 8].copy_from_slice(&ws[v_dst + j * b..v_dst + j * b + 8]);
                }
            }
            self.parts[part] = tokens;
        }

        // The loop filter over the whole picture, macroblock by macroblock in the order
        // they were decoded: what the format specifies, and what libwebp's row-delayed
        // filtering amounts to.
        if self.filter_type > 0 {
            let (ys, uvs) = (out.y_stride as isize, out.uv_stride as isize);
            for mb_y in 0..mb_h {
                for mb_x in 0..mb_w {
                    let i = mb_y * mb_w + mb_x;
                    let f = finfo[i];
                    let inner = finner[i] != 0;
                    let limit = f.limit;
                    if limit == 0 {
                        continue;
                    }
                    let yp = mb_y * 16 * out.y_stride + mb_x * 16;
                    if self.filter_type == 1 {
                        if mb_x > 0 {
                            simple_filter(&mut out.y, yp, 1, ys, limit + 4);
                        }
                        if inner {
                            for k in 1..=3 {
                                simple_filter(&mut out.y, yp + 4 * k, 1, ys, limit);
                            }
                        }
                        if mb_y > 0 {
                            simple_filter(&mut out.y, yp, ys, 1, limit + 4);
                        }
                        if inner {
                            for k in 1..=3 {
                                simple_filter(&mut out.y, yp + 4 * k * out.y_stride, ys, 1, limit);
                            }
                        }
                    } else {
                        let up = mb_y * 8 * out.uv_stride + mb_x * 8;
                        let (il, ht) = (f.ilevel, f.hev);
                        if mb_x > 0 {
                            edge_filter(&mut out.y, yp, 1, ys, 16, limit + 4, il, ht, false);
                            edge_filter(&mut out.u, up, 1, uvs, 8, limit + 4, il, ht, false);
                            edge_filter(&mut out.v, up, 1, uvs, 8, limit + 4, il, ht, false);
                        }
                        if inner {
                            for k in 1..=3 {
                                edge_filter(&mut out.y, yp + 4 * k, 1, ys, 16, limit, il, ht, true);
                            }
                            edge_filter(&mut out.u, up + 4, 1, uvs, 8, limit, il, ht, true);
                            edge_filter(&mut out.v, up + 4, 1, uvs, 8, limit, il, ht, true);
                        }
                        if mb_y > 0 {
                            edge_filter(&mut out.y, yp, ys, 1, 16, limit + 4, il, ht, false);
                            edge_filter(&mut out.u, up, uvs, 1, 8, limit + 4, il, ht, false);
                            edge_filter(&mut out.v, up, uvs, 1, 8, limit + 4, il, ht, false);
                        }
                        if inner {
                            for k in 1..=3 {
                                edge_filter(&mut out.y, yp + 4 * k * out.y_stride, ys, 1, 16, limit, il, ht, true);
                            }
                            edge_filter(&mut out.u, up + 4 * out.uv_stride, uvs, 1, 8, limit, il, ht, true);
                            edge_filter(&mut out.v, up + 4 * out.uv_stride, uvs, 1, 8, limit, il, ht, true);
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

/// DC prediction at the picture's top or left edge uses only what is there.
fn edge_mode(mb_x: usize, mb_y: usize, mode: u8) -> u8 {
    if mode != B_DC {
        return mode;
    }
    if mb_x == 0 {
        return if mb_y == 0 { DC_NOTOPLEFT } else { DC_NOLEFT };
    }
    if mb_y == 0 { DC_NOTOP } else { B_DC }
}

// ---------------------------------------------------------------------------
// YUV to RGB, as libwebp does it: chroma upsampled by the "fancy" filter (each output
// sample 9:3:3:1 of its four nearest), then a 14-bit fixed-point BT.601.
// ---------------------------------------------------------------------------

fn mult_hi(v: i32, coeff: i32) -> i32 {
    (v * coeff) >> 8
}

fn yuv_clip(v: i32) -> u8 {
    if v & !16383 == 0 {
        (v >> 6) as u8
    } else if v < 0 {
        0
    } else {
        255
    }
}

fn yuv_to_rgba(y: i32, u: i32, v: i32, rgba: &mut [u8]) {
    rgba[0] = yuv_clip(mult_hi(y, 19077) + mult_hi(v, 26149) - 14234);
    rgba[1] = yuv_clip(mult_hi(y, 19077) - mult_hi(u, 6419) - mult_hi(v, 13320) + 8708);
    rgba[2] = yuv_clip(mult_hi(y, 19077) + mult_hi(u, 33050) - 17685);
}

/// One output row: `near` is the chroma row nearest it, `far` the other one (the same row
/// at the picture's top and bottom).
fn upsample_row(y: &[u8], nu: &[u8], nv: &[u8], fu: &[u8], fv: &[u8], len: usize, out: &mut [u8]) {
    // The first and, for an even width, the last pixel see only one column of chroma.
    {
        let u0 = (3 * nu[0] as i32 + fu[0] as i32 + 2) >> 2;
        let v0 = (3 * nv[0] as i32 + fv[0] as i32 + 2) >> 2;
        yuv_to_rgba(y[0] as i32, u0, v0, &mut out[0..4]);
    }
    let last_pair = (len - 1) >> 1;
    for x in 1..=last_pair {
        let (u_tl, u_t, u_l, u_c) = (nu[x - 1] as i32, nu[x] as i32, fu[x - 1] as i32, fu[x] as i32);
        let (v_tl, v_t, v_l, v_c) = (nv[x - 1] as i32, nv[x] as i32, fv[x - 1] as i32, fv[x] as i32);
        let u_avg = u_tl + u_t + u_l + u_c + 8;
        let v_avg = v_tl + v_t + v_l + v_c + 8;
        let u_d12 = (u_avg + 2 * (u_t + u_l)) >> 3;
        let u_d03 = (u_avg + 2 * (u_tl + u_c)) >> 3;
        let v_d12 = (v_avg + 2 * (v_t + v_l)) >> 3;
        let v_d03 = (v_avg + 2 * (v_tl + v_c)) >> 3;
        yuv_to_rgba(y[2 * x - 1] as i32, (u_d12 + u_tl) >> 1, (v_d12 + v_tl) >> 1, &mut out[(2 * x - 1) * 4..(2 * x - 1) * 4 + 4]);
        yuv_to_rgba(y[2 * x] as i32, (u_d03 + u_t) >> 1, (v_d03 + v_t) >> 1, &mut out[(2 * x) * 4..(2 * x) * 4 + 4]);
    }
    if len & 1 == 0 {
        let u0 = (3 * nu[last_pair] as i32 + fu[last_pair] as i32 + 2) >> 2;
        let v0 = (3 * nv[last_pair] as i32 + fv[last_pair] as i32 + 2) >> 2;
        yuv_to_rgba(y[len - 1] as i32, u0, v0, &mut out[(len - 1) * 4..len * 4]);
    }
}

/// The planes as RGBA (alpha left as it is), `stride` bytes a row.
pub(crate) fn planes_to_rgba(p: &Planes, out: &mut [u8], stride: usize) {
    let (w, h) = (p.width as usize, p.height as usize);
    let uvh = h.div_ceil(2);
    for r in 0..h {
        // Row 0 sees chroma row 0 alone; an odd row r leans on (r-1)/2 with (r+1)/2 beside
        // it; an even one on r/2 with r/2-1 beside it.
        let (near_row, far_row) = if r == 0 {
            (0, 0)
        } else if r & 1 == 1 {
            let n = (r - 1) / 2;
            let f = (r + 1) / 2;
            (n, if f >= uvh { n } else { f })
        } else {
            (r / 2, r / 2 - 1)
        };
        let (n, f) = (near_row * p.uv_stride, far_row * p.uv_stride);
        upsample_row(&p.y[r * p.y_stride..], &p.u[n..], &p.v[n..], &p.u[f..], &p.v[f..], w, &mut out[r * stride..]);
    }
}

// ---------------------------------------------------------------------------
// The alpha plane (ALPH)
// ---------------------------------------------------------------------------

fn unfilter_row(mut filter: u8, prev: Option<&[u8]>, input: &[u8], out: &mut [u8], width: usize) {
    if filter == 0 || (prev.is_none() && filter != 1) {
        if filter == 0 {
            out[..width].copy_from_slice(&input[..width]);
            return;
        }
        filter = 1; // the first row of a vertical or gradient filter is horizontal
    }
    if filter == 1 {
        let mut pred = prev.map_or(0, |p| p[0]);
        for i in 0..width {
            out[i] = pred.wrapping_add(input[i]);
            pred = out[i];
        }
    } else if filter == 2 {
        let prev = prev.unwrap_or(&[]);
        for i in 0..width {
            out[i] = prev[i].wrapping_add(input[i]);
        }
    } else {
        let prev = prev.unwrap_or(&[]);
        let (mut top, mut top_left, mut left) = (prev[0], prev[0], prev[0]);
        for i in 0..width {
            top = prev[i];
            left = input[i].wrapping_add((left as i32 + top as i32 - top_left as i32).clamp(0, 255) as u8);
            top_left = top;
            out[i] = left;
        }
        let _ = top;
    }
}

/// An ALPH chunk's plane, `w * h` bytes.
pub(crate) fn decode_alpha(data: &[u8], w: i32, h: i32) -> Result<Vec<u8>, String> {
    if data.len() <= 1 {
        return Err("an empty WebP alpha chunk".into());
    }
    let method = data[0] & 3;
    let filter = (data[0] >> 2) & 3;
    let pre = (data[0] >> 4) & 3;
    if method > 1 || pre > 1 || (data[0] >> 6) != 0 {
        return Err("a WebP alpha chunk DIL cannot read".into());
    }
    let (w, h) = (w as usize, h as usize);
    let mut alpha = vec![255u8; w * h];
    let raw: Vec<u8>;
    let src: &[u8] = if method == 0 {
        if data.len() - 1 < w * h {
            return Err("a WebP alpha chunk cut short".into());
        }
        &data[1..]
    } else {
        let argb = crate::webp_lossless::decode_headless(&data[1..], w as i32, h as i32)?;
        raw = argb.iter().map(|&v| (v >> 8) as u8).collect();
        &raw
    };
    for y in 0..h {
        let (done, rest) = alpha.split_at_mut(y * w);
        let prev = if y > 0 { Some(&done[(y - 1) * w..]) } else { None };
        unfilter_row(filter, prev, &src[y * w..], &mut rest[..w], w);
    }
    Ok(alpha)
}
