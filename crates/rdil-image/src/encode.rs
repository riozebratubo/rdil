//! Image encoders: PNG and baseline JPEG, rdil's own (DIL's dil_encode.h, dil_png_write.cpp
//! and dil_jpeg_write.cpp), the writing half of `png` and `jpeg`. Their output is DIL's
//! byte for byte.
//!
//! The pixels are straight (not premultiplied) RGBA, 8 bits a channel, rows top to bottom
//! with no padding. PNG keeps the alpha (colour type 6), picks a row filter per row by the
//! smallest sum of absolute differences, as libpng does by default, and deflates with
//! `deflate`. JPEG is baseline, 4:2:0, JFIF, the standard Annex K tables scaled by
//! `quality` (1..100) as the IJG library scales them, a separable float DCT; edges are
//! padded by repeating the last row and column; alpha is dropped over white, as a JPEG has
//! none.

use crate::deflate;

// ---- PNG ----

const CRC: [u32; 256] = {
    let mut v = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        v[i] = c;
        i += 1;
    }
    v
};

/// CRC-32 (IEEE), for the chunks.
fn crc32(p: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in p {
        c = CRC[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let at = out.len();
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let crc = crc32(&out[at..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn paeth(a: i32, b: i32, c: i32) -> u8 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        return a as u8;
    }
    (if pb <= pc { b } else { c }) as u8
}

/// A PNG of `w` x `h` straight RGBA pixels; empty for no pixels. `level` is deflate's (6 is
/// the usual).
pub fn encode_png(rgba: &[u8], w: i32, h: i32, level: i32) -> Vec<u8> {
    let mut out = Vec::new();
    if w <= 0 || h <= 0 || rgba.len() < w as usize * h as usize * 4 {
        return out;
    }
    let stride = w as usize * 4;
    // each row filtered five ways; the one with the smallest sum of absolute (signed)
    // bytes goes in, as libpng's default heuristic chooses
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    let mut cand = vec![vec![0u8; stride]; 5];
    for y in 0..h as usize {
        let row = &rgba[stride * y..stride * (y + 1)];
        let up = if y > 0 { Some(&rgba[stride * (y - 1)..stride * y]) } else { None };
        for x in 0..stride {
            let a = if x >= 4 { row[x - 4] as i32 } else { 0 };
            let b = up.map_or(0, |u| u[x] as i32);
            let c = if x >= 4 { up.map_or(0, |u| u[x - 4] as i32) } else { 0 };
            let v = row[x] as i32;
            cand[0][x] = v as u8;
            cand[1][x] = (v - a) as u8;
            cand[2][x] = (v - b) as u8;
            cand[3][x] = (v - ((a + b) >> 1)) as u8;
            cand[4][x] = (v - paeth(a, b, c) as i32) as u8;
        }
        let (mut best, mut best_sum) = (0, u64::MAX);
        for (f, c) in cand.iter().enumerate() {
            let sum: u64 = c.iter().map(|&v| (v as i8 as i32).unsigned_abs() as u64).sum();
            if sum < best_sum {
                best_sum = sum;
                best = f;
            }
        }
        raw.push(best as u8);
        raw.extend_from_slice(&cand[best]);
    }

    out.extend_from_slice(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n']);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    // bit depth 8, RGBA, deflate, adaptive filtering, not interlaced
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &deflate::zlib_compress(&raw, level));
    chunk(&mut out, b"IEND", &[]);
    out
}

// ---- JPEG ----

const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55,
    62, 63,
];
const LUMA_Q: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92,
    95, 98, 112, 100, 103, 99,
];
const CHROMA_Q: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99,
];
// Annex K.3: bits (counts per length 1..16) and values
pub(crate) const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
pub(crate) const DC_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
pub(crate) const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
pub(crate) const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
pub(crate) const AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16,
    0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
    0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];
pub(crate) const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
pub(crate) const AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34,
    0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
    0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

struct Huff {
    code: [u16; 256],
    len: [u8; 256],
}

fn make_huff(bits: &[u8; 16], vals: &[u8]) -> Huff {
    let mut h = Huff { code: [0; 256], len: [0; 256] };
    let mut code = 0u16;
    let mut k = 0;
    for l in 1..=16u8 {
        for _ in 0..bits[l as usize - 1] {
            h.code[vals[k] as usize] = code;
            code = code.wrapping_add(1);
            h.len[vals[k] as usize] = l;
            k += 1;
        }
        code = code.wrapping_shl(1);
    }
    h
}

/// MSB first, with 0xFF stuffed by 0x00, as JPEG entropy data is.
#[derive(Default)]
struct BitWriter {
    acc: u32,
    cnt: u32,
}

impl BitWriter {
    fn put(&mut self, out: &mut Vec<u8>, v: u32, n: u32) {
        self.acc = (self.acc << n) | (v & ((1u32 << n) - 1));
        self.cnt += n;
        while self.cnt >= 8 {
            let b = (self.acc >> (self.cnt - 8)) as u8;
            out.push(b);
            if b == 0xFF {
                out.push(0);
            }
            self.cnt -= 8;
        }
        self.acc &= (1u32 << self.cnt) - 1;
    }
    fn flush(&mut self, out: &mut Vec<u8>) {
        if self.cnt > 0 {
            self.put(out, 0x7F, 7); // pad with ones
        }
        self.acc = 0;
        self.cnt = 0;
    }
}

/// cos((2x + 1) u pi / 16) times the DCT's scale for u: [u][x].
fn dct_table() -> [[f32; 8]; 8] {
    let mut c = [[0.0f32; 8]; 8];
    for (u, row) in c.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            *v = ((if u == 0 { 0.125f64.sqrt() } else { 0.5 }) * (((2 * x + 1) * u) as f64 * std::f64::consts::PI / 16.0).cos()) as f32;
        }
    }
    c
}

/// 8x8, in place, rows then columns.
fn fdct(t: &[[f32; 8]; 8], d: &mut [f32; 64]) {
    for pass in 0..2 {
        for i in 0..8 {
            let (base, s) = if pass == 0 { (i * 8, 1) } else { (i, 8) };
            let mut v = [0.0f32; 8];
            for (k, x) in v.iter_mut().enumerate() {
                *x = d[base + k * s];
            }
            for u in 0..8 {
                let mut sum = 0.0f32;
                for x in 0..8 {
                    sum += v[x] * t[u][x];
                }
                d[base + u * s] = sum;
            }
        }
    }
}

fn category(v: i32) -> u32 {
    let mut v = v.unsigned_abs();
    let mut n = 0;
    while v != 0 {
        n += 1;
        v >>= 1;
    }
    n
}

fn bits_of(v: i32, n: u32) -> u32 {
    (if v < 0 { v + (1 << n) - 1 } else { v }) as u32
}

#[allow(clippy::too_many_arguments)]
fn encode_block(bw: &mut BitWriter, out: &mut Vec<u8>, t: &[[f32; 8]; 8], blk: &mut [f32; 64], q: &[u8; 64], dc_prev: &mut i32, dc: &Huff, ac: &Huff) {
    fdct(t, blk);
    let mut coef = [0i32; 64];
    for i in 0..64 {
        let v = blk[ZIGZAG[i] as usize] / q[i] as f32;
        // Baseline JPEG's coefficients are 10 bits and a sign; at quality 100 (q = 1) the
        // DCT's extremes can round to 1024, whose category has no Huffman code.
        coef[i] = (v.round() as i32).clamp(-1023, 1023);
    }
    let diff = coef[0] - *dc_prev;
    *dc_prev = coef[0];
    let dcat = category(diff);
    bw.put(out, dc.code[dcat as usize] as u32, dc.len[dcat as usize] as u32);
    if dcat != 0 {
        bw.put(out, bits_of(diff, dcat), dcat);
    }
    let mut run = 0;
    for &c in &coef[1..] {
        if c == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            bw.put(out, ac.code[0xF0] as u32, ac.len[0xF0] as u32);
            run -= 16;
        }
        let cat = category(c);
        let sym = ((run << 4) | cat) as usize;
        bw.put(out, ac.code[sym] as u32, ac.len[sym] as u32);
        bw.put(out, bits_of(c, cat), cat);
        run = 0;
    }
    if run > 0 {
        bw.put(out, ac.code[0] as u32, ac.len[0] as u32); // end of block
    }
}

fn marker(o: &mut Vec<u8>, m: u8) {
    o.extend_from_slice(&[0xFF, m]);
}

fn be16(o: &mut Vec<u8>, v: i32) {
    o.extend_from_slice(&[(v >> 8) as u8, v as u8]);
}

/// A baseline JPEG of `w` x `h` straight RGBA pixels, over white; empty for no pixels or
/// a side past 65535. `quality` is 1..100.
pub fn encode_jpeg(rgba: &[u8], w: i32, h: i32, quality: i32) -> Vec<u8> {
    let mut out = Vec::new();
    if w <= 0 || h <= 0 || w > 65535 || h > 65535 || rgba.len() < w as usize * h as usize * 4 {
        return out;
    }
    let quality = quality.clamp(1, 100);
    let scale = if quality < 50 { 5000 / quality } else { 200 - quality * 2 };
    // scaled in natural order; the file, and encode_block, take them zigzagged
    let (mut ql, mut qc) = ([0u8; 64], [0u8; 64]);
    for i in 0..64 {
        let z = ZIGZAG[i] as usize;
        ql[i] = ((LUMA_Q[z] as i32 * scale + 50) / 100).clamp(1, 255) as u8;
        qc[i] = ((CHROMA_Q[z] as i32 * scale + 50) / 100).clamp(1, 255) as u8;
    }

    marker(&mut out, 0xD8); // SOI
    // APP0 JFIF 1.1, no density
    marker(&mut out, 0xE0);
    be16(&mut out, 16);
    out.extend_from_slice(b"JFIF\0");
    out.extend_from_slice(&[1, 1, 0]);
    be16(&mut out, 1);
    be16(&mut out, 1);
    out.extend_from_slice(&[0, 0]);
    // DQT: table 0 luma, 1 chroma
    marker(&mut out, 0xDB);
    be16(&mut out, 2 + 65 * 2);
    out.push(0);
    out.extend_from_slice(&ql);
    out.push(1);
    out.extend_from_slice(&qc);
    // SOF0
    marker(&mut out, 0xC0);
    be16(&mut out, 17);
    out.push(8);
    be16(&mut out, h);
    be16(&mut out, w);
    out.push(3);
    out.extend_from_slice(&[1, 0x22, 0]); // Y 2x2
    out.extend_from_slice(&[2, 0x11, 1]); // Cb
    out.extend_from_slice(&[3, 0x11, 1]); // Cr
    // DHT: DC0, AC0, DC1, AC1
    let mut dht = |cls_id: u8, bits: &[u8; 16], vals: &[u8]| {
        let n: usize = bits.iter().map(|&b| b as usize).sum();
        marker(&mut out, 0xC4);
        be16(&mut out, (3 + 16 + n) as i32);
        out.push(cls_id);
        out.extend_from_slice(bits);
        out.extend_from_slice(&vals[..n]);
    };
    dht(0x00, &DC_LUMA_BITS, &DC_VALS);
    dht(0x10, &AC_LUMA_BITS, &AC_LUMA_VALS);
    dht(0x01, &DC_CHROMA_BITS, &DC_VALS);
    dht(0x11, &AC_CHROMA_BITS, &AC_CHROMA_VALS);
    // SOS
    marker(&mut out, 0xDA);
    be16(&mut out, 12);
    out.extend_from_slice(&[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let (dcl, acl) = (make_huff(&DC_LUMA_BITS, &DC_VALS), make_huff(&AC_LUMA_BITS, &AC_LUMA_VALS));
    let (dcc, acc) = (make_huff(&DC_CHROMA_BITS, &DC_VALS), make_huff(&AC_CHROMA_BITS, &AC_CHROMA_VALS));
    let t = dct_table();

    // a pixel as Y, Cb, Cr, over white, edges repeated
    let ycc = |x: i32, y: i32| -> (f32, f32, f32) {
        let (x, y) = (x.min(w - 1) as usize, y.min(h - 1) as usize);
        let p = &rgba[(y * w as usize + x) * 4..];
        let a = p[3] as f32 / 255.0;
        let r = p[0] as f32 * a + 255.0 * (1.0 - a);
        let g = p[1] as f32 * a + 255.0 * (1.0 - a);
        let b = p[2] as f32 * a + 255.0 * (1.0 - a);
        (0.299 * r + 0.587 * g + 0.114 * b - 128.0, -0.168736 * r - 0.331264 * g + 0.5 * b, 0.5 * r - 0.418688 * g - 0.081312 * b)
    };

    let mut bw = BitWriter::default();
    let (mut dy, mut dcb, mut dcr) = (0, 0, 0);
    let mut my = 0;
    while my < h {
        let mut mx = 0;
        while mx < w {
            let mut yb = [[0.0f32; 64]; 4];
            let (mut cb, mut cr) = ([0.0f32; 64], [0.0f32; 64]);
            let (mut cbs, mut crs) = ([0.0f32; 256], [0.0f32; 256]);
            for yy in 0..16usize {
                for xx in 0..16usize {
                    let (y_, cb_, cr_) = ycc(mx + xx as i32, my + yy as i32);
                    yb[(yy / 8) * 2 + xx / 8][(yy % 8) * 8 + xx % 8] = y_;
                    cbs[yy * 16 + xx] = cb_;
                    crs[yy * 16 + xx] = cr_;
                }
            }
            for yy in 0..8 {
                for xx in 0..8 {
                    let i = (yy * 2) * 16 + xx * 2;
                    cb[yy * 8 + xx] = (cbs[i] + cbs[i + 1] + cbs[i + 16] + cbs[i + 17]) * 0.25;
                    cr[yy * 8 + xx] = (crs[i] + crs[i + 1] + crs[i + 16] + crs[i + 17]) * 0.25;
                }
            }
            for b in yb.iter_mut() {
                encode_block(&mut bw, &mut out, &t, b, &ql, &mut dy, &dcl, &acl);
            }
            encode_block(&mut bw, &mut out, &t, &mut cb, &qc, &mut dcb, &dcc, &acc);
            encode_block(&mut bw, &mut out, &t, &mut cr, &qc, &mut dcr, &dcc, &acc);
            mx += 16;
        }
        my += 16;
    }
    bw.flush(&mut out);
    marker(&mut out, 0xD9); // EOI
    out
}

/// Encoded by the file's extension (.png; .jpg or .jpeg) and written. False when the
/// extension is neither, or the file cannot be written.
pub fn write_image_file(path: &str, rgba: &[u8], w: i32, h: i32, jpeg_quality: i32) -> bool {
    let lower = path.to_ascii_lowercase();
    let bytes = if lower.ends_with(".png") {
        encode_png(rgba, w, h, 6)
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        encode_jpeg(rgba, w, h, jpeg_quality)
    } else {
        return false;
    };
    !bytes.is_empty() && std::fs::write(path, bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: i32, h: i32) -> Vec<u8> {
        let mut p = Vec::new();
        for y in 0..h {
            for x in 0..w {
                p.extend_from_slice(&[(x * 7) as u8, (y * 5) as u8, ((x ^ y) * 3) as u8, if (x + y) % 9 == 0 { 120 } else { 255 }]);
            }
        }
        p
    }

    #[test]
    fn png_reads_back() {
        for (w, h) in [(1, 1), (17, 5), (64, 64), (300, 2)] {
            let p = picture(w, h);
            for level in [0, 1, 6, 9] {
                let d = crate::png::decode_png(&encode_png(&p, w, h, level)).expect("its own PNG");
                assert_eq!((d.width, d.height), (w, h));
                assert_eq!(d.rgba, p);
            }
        }
    }

    #[test]
    fn deflate_reads_back() {
        let mut data = Vec::new();
        for i in 0..200_000u32 {
            data.push(((i / 7) ^ (i >> 5) ^ (i % 13)) as u8);
        }
        for level in [0, 1, 3, 6, 9] {
            let z = crate::deflate::compress(&data, level);
            let mut back = Vec::new();
            assert!(crate::inflate::inflate(&z, &mut back, data.len(), usize::MAX).is_some());
            assert_eq!(back, data);
        }
        // parts, each ended by a sync flush, read back as one stream
        let mut z = crate::deflate::compress_part(&data[..70_000], 6, false);
        z.extend(crate::deflate::compress_part(&data[70_000..], 6, true));
        let mut back = Vec::new();
        assert!(crate::inflate::inflate(&z, &mut back, data.len(), usize::MAX).is_some());
        assert_eq!(back, data);
    }

    #[test]
    fn jpeg_reads_back_close() {
        let (w, h) = (40, 24);
        let p: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 6) as u8, (i / w * 10) as u8, 128, 255]).collect();
        let d = crate::jpeg::decode_jpeg(&encode_jpeg(&p, w, h, 95), 0, 0).expect("its own JPEG");
        assert_eq!((d.width, d.height), (w, h));
        let worst = d.rgba.iter().zip(&p).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(worst <= 24, "worst channel difference {worst}");
    }
}
