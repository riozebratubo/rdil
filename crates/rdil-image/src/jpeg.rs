//! JPEG (dil_jpeg.cpp): baseline and progressive Huffman-coded, 8 bits a sample; grey,
//! YCbCr/RGB and CMYK/YCCK; shrunk while transforming to 1/2, 1/4 or 1/8 when a smaller
//! picture is asked for.
//!
//! The shape of it, in the order it runs:
//!   markers     DQT, DHT (the standard tables when a scan has none: Motion JPEG), SOF0/1/2, DRI, SOS, APP14 Adobe's colour transform flag;
//!               everything else is skipped by its length.
//!   the scan    MCU by MCU, each block a DC difference and a run-length list of AC
//!               coefficients, Huffman coded, on a bit reader that unstuffs 0xFF 0x00.
//!   each block  dequantised, inverse-transformed by the separable integer "islow" IDCT,
//!               written into its component's plane.
//!   the picture chroma upsampled to the luma's size, then YCbCr to RGB.
//!
//! A progressive file's scans add to a buffer of every coefficient of every block, which is
//! transformed once the last one is in. Every failure is an `Err` with a message (an empty
//! one where DIL's says nothing).

/// The most one decode may hold at once -- planes, coefficients and the picture -- which a
/// 60-megapixel photograph decoded whole stays inside.
const MAX_DECODE_BYTES: u64 = 512 << 20;

const FAST_BITS: u32 = 9;

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
    bad: bool,
}

impl Reader<'_> {
    fn has(&self, n: usize) -> bool {
        self.d.len() - self.p >= n
    }
    fn u8(&mut self) -> u8 {
        if self.p >= self.d.len() {
            self.bad = true;
            return 0;
        }
        self.p += 1;
        self.d[self.p - 1]
    }
    fn u16(&mut self) -> u16 {
        let (a, b) = (self.u8(), self.u8());
        ((a as u16) << 8) | b as u16
    }
}

struct Huff {
    /// -1 = miss; a table may hold 256 codes
    fast: [i16; 1 << FAST_BITS],
    values: [u8; 256],
    size: [u8; 257],
    code: [u16; 256],
    maxcode: [u32; 18],
    /// value index = code - mincode + valptr
    delta: [i32; 17],
    ready: bool,
}

impl Default for Huff {
    fn default() -> Self {
        Huff { fast: [-1; 1 << FAST_BITS], values: [0; 256], size: [0; 257], code: [0; 256], maxcode: [0; 18], delta: [0; 17], ready: false }
    }
}

impl Huff {
    fn build(&mut self, counts: &[u8; 16]) -> bool {
        let mut k = 0usize;
        for (i, &n) in counts.iter().enumerate() {
            for _ in 0..n {
                if k >= 256 {
                    return false;
                }
                self.size[k] = i as u8 + 1;
                k += 1;
            }
        }
        self.size[k] = 0;
        let total = k;

        let mut c = 0u32;
        let mut j = 1u32;
        k = 0;
        loop {
            while self.size[k] as u32 == j {
                if c > 0xFFFF {
                    return false;
                }
                self.code[k] = c as u16;
                k += 1;
                c += 1;
            }
            // More codes of j bits than j bits can spell is no prefix code (review
            // 2026-11-03b) -- stb_image's test.
            if c > (1 << j) {
                return false;
            }
            if k >= total {
                break;
            }
            // A code of j bits is followed by ones of j+1: shift and carry on.
            c <<= 1;
            j += 1;
            if j > 16 {
                return false;
            }
        }

        self.fast = [-1; 1 << FAST_BITS];
        c = 0;
        k = 0;
        for len in 1..=16u32 {
            self.delta[len as usize] = k as i32 - c as i32;
            if self.size[k] as u32 == len {
                while self.size[k] as u32 == len {
                    // Every longer bit pattern starting with this code lands on it, which
                    // is what makes the fast table a plain lookup.
                    if len <= FAST_BITS {
                        let lo = (self.code[k] as u32) << (FAST_BITS - len);
                        for m in 0..(1u32 << (FAST_BITS - len)) {
                            self.fast[(lo + m) as usize] = k as i16;
                        }
                    }
                    k += 1;
                }
                c = self.code[k - 1] as u32 + 1;
            }
            self.maxcode[len as usize] = c;
            c <<= 1;
        }
        self.maxcode[17] = 0xFFFF_FFFF;
        self.ready = true;
        true
    }
}

/// The bit reader over the entropy-coded segment: 0xFF 0x00 is a literal 0xFF, and any
/// other 0xFF is a marker, which ends the data as far as this is concerned -- past it the
/// reader feeds zeros.
#[derive(Default)]
struct Bits {
    buf: u32,
    count: i32,
    marker: bool,
    /// Bytes made up because the data ran out or a marker turned up. A valid scan needs a
    /// few at the very end; a truncated one needs them for every MCU it has left. Counted
    /// from the last restart.
    padded: i32,
}

impl Bits {
    fn reset(&mut self) {
        *self = Bits::default();
    }

    fn fill(&mut self, r: &mut Reader, need: i32) {
        while self.count < need {
            let mut b = 0u8;
            if self.marker || r.p >= r.d.len() {
                self.padded += 1;
            } else {
                b = r.d[r.p];
                r.p += 1;
                if b == 0xFF {
                    let next = if r.p < r.d.len() { r.d[r.p] } else { 0xD9 };
                    if next == 0x00 {
                        r.p += 1; // a stuffed zero: the 0xFF is data
                    } else {
                        self.marker = true;
                        r.p -= 1; // leave the 0xFF for the caller to read
                        b = 0;
                    }
                }
            }
            self.buf = (self.buf << 8) | b as u32;
            self.count += 8;
        }
    }

    fn peek(&mut self, r: &mut Reader, n: i32) -> u32 {
        self.fill(r, n);
        (self.buf >> (self.count - n)) & ((1u32 << n) - 1)
    }

    fn drop_bits(&mut self, n: i32) {
        self.count -= n;
    }

    fn get(&mut self, r: &mut Reader, n: i32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(r, n);
        self.drop_bits(n);
        v
    }
}

/// A Huffman symbol, or None for bits that spell none.
fn decode_huff(b: &mut Bits, r: &mut Reader, h: &Huff) -> Option<i32> {
    let look = b.peek(r, FAST_BITS as i32);
    let hit = h.fast[look as usize];
    if hit >= 0 {
        b.drop_bits(h.size[hit as usize] as i32);
        return Some(h.values[hit as usize] as i32);
    }
    // Longer than the fast table: walk the lengths.
    let c = b.peek(r, 16);
    let mut len = FAST_BITS as usize + 1;
    while len <= 16 {
        if (c >> (16 - len)) < h.maxcode[len] {
            break;
        }
        len += 1;
    }
    if len > 16 {
        b.drop_bits(16);
        return None;
    }
    b.drop_bits(len as i32);
    let k = (c >> (16 - len)) as i32 + h.delta[len];
    if !(0..=255).contains(&k) {
        return None;
    }
    Some(h.values[k as usize] as i32)
}

/// The signed value a coefficient's `n` extra bits stand for.
fn extend(v: u32, n: i32) -> i32 {
    if n == 0 {
        return 0;
    }
    let s = 1i32 << (n - 1);
    if (v as i32) < s { v as i32 - (1 << n) + 1 } else { v as i32 }
}

/// The DC predictor plus the next difference; false when that leaves an int (refused, as
/// libjpeg-turbo refuses it: JERR_BAD_DCT_COEF).
fn add_dc(pred: &mut i32, diff: i32) -> bool {
    match pred.checked_add(diff) {
        Some(v) => {
            *pred = v;
            true
        }
        None => false,
    }
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31,
    39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

fn clamp_byte(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// The constants of the "islow" IDCT, scaled by 4096 (a float times 4096, plus a double
/// half, as DIL's JF() works it out).
const fn jf(x: f32) -> i64 {
    ((x * 4096.0) as f64 + 0.5) as i64
}

/// The 1-D inverse transform, in 64 bits: on every block a real encoder writes this is
/// what DIL's int pass gives, and on the ones a corrupt file hands over it is DIL's 64-bit
/// pass. Returns x0..x3 and t0..t3.
#[allow(clippy::too_many_arguments, clippy::excessive_precision)]
fn idct_1d(s0: i64, s1: i64, s2: i64, s3: i64, s4: i64, s5: i64, s6: i64, s7: i64) -> [i64; 8] {
    // The even part.
    let (mut p2, mut p3) = (s2, s6);
    let mut p1 = (p2 + p3) * jf(0.5411961);
    let mut t2 = p1 + p3 * jf(-1.847759065);
    let mut t3 = p1 + p2 * jf(0.765366865);
    p2 = s0;
    p3 = s4;
    let mut t0 = (p2 + p3) * 4096;
    let mut t1 = (p2 - p3) * 4096;
    let (x0, x3, x1, x2) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);

    // The odd part.
    t0 = s7;
    t1 = s5;
    t2 = s3;
    t3 = s1;
    p3 = t0 + t2;
    let mut p4 = t1 + t3;
    p1 = t0 + t3;
    p2 = t1 + t2;
    let p5 = (p3 + p4) * jf(1.175875602);
    t0 *= jf(0.298631336);
    t1 *= jf(2.053119869);
    t2 *= jf(3.072711026);
    t3 *= jf(1.501321110);
    p1 = p5 + p1 * jf(-0.899976223);
    p2 = p5 + p2 * jf(-2.562915447);
    p3 *= jf(-1.961570560);
    p4 *= jf(-0.390180644);
    t3 += p1 + p4;
    t2 += p2 + p3;
    t1 += p2 + p4;
    t0 += p1 + p3;
    [x0, x1, x2, x3, t0, t1, t2, t3]
}

/// One 8x8 block, dequantised coefficients in, eight-bit samples out.
fn idct_block(out: &mut [u8], out_stride: usize, data: &[i16; 64]) {
    let mut val = [0i64; 64];
    // Down the columns.
    for i in 0..8 {
        let d = |k: usize| data[i + k * 8] as i64;
        if (1..8).all(|k| d(k) == 0) {
            // Only the DC: every row of this column is the same.
            for j in 0..8 {
                val[i + j * 8] = d(0) * 4;
            }
            continue;
        }
        let [x0, x1, x2, x3, t0, t1, t2, t3] = idct_1d(d(0), d(1), d(2), d(3), d(4), d(5), d(6), d(7));
        // Rounded so that the row pass has 17 bits of headroom. (DIL's ints shift
        // arithmetically, as i64 does.)
        let (x0, x1, x2, x3) = (x0 + 512, x1 + 512, x2 + 512, x3 + 512);
        val[i] = (x0 + t3) >> 10;
        val[i + 56] = (x0 - t3) >> 10;
        val[i + 8] = (x1 + t2) >> 10;
        val[i + 48] = (x1 - t2) >> 10;
        val[i + 16] = (x2 + t1) >> 10;
        val[i + 40] = (x2 - t1) >> 10;
        val[i + 24] = (x3 + t0) >> 10;
        val[i + 32] = (x3 - t0) >> 10;
    }
    // DIL's columns are ints: a value past one wraps there (a damaged file's, undefined in
    // C++); kept as wide as it came out here, which only a damaged file can tell apart.

    // Across the rows, and out as bytes with the level shift put back.
    let bias = 65536 + (128i64 << 17);
    let put = |v: i64| (v >> 17).clamp(0, 255) as u8;
    for i in 0..8 {
        let v = &val[i * 8..i * 8 + 8];
        let [x0, x1, x2, x3, t0, t1, t2, t3] = idct_1d(v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]);
        let (x0, x1, x2, x3) = (x0 + bias, x1 + bias, x2 + bias, x3 + bias);
        let o = &mut out[i * out_stride..i * out_stride + 8];
        o[0] = put(x0 + t3);
        o[7] = put(x0 - t3);
        o[1] = put(x1 + t2);
        o[6] = put(x1 - t2);
        o[2] = put(x2 + t1);
        o[5] = put(x2 - t1);
        o[3] = put(x3 + t0);
        o[4] = put(x3 - t0);
    }
}

/// Q15 fixed point.
const fn q15(v: f64) -> i64 {
    (v * 32768.0 + if v < 0.0 { -0.5 } else { 0.5 }) as i64
}

/// A block at 1/2 or 1/4 size is each sample the average of the 2 x 2 or 4 x 4 samples of
/// the full inverse transform it stands for: a box filter, folded into one N x 8 matrix per
/// size (computed with Python's math module, to nine places).
const BOX4: [[i64; 8]; 4] = [
    [q15(0.353553391), q15(0.453063723), q15(0.326640741), q15(0.159094823), q15(0.0), q15(-0.106303762), q15(-0.135299025), q15(-0.090119978)],
    [q15(0.353553391), q15(0.187665139), q15(-0.326640741), q15(-0.384088878), q15(0.0), q15(0.256639984), q15(0.135299025), q15(-0.037328917)],
    [q15(0.353553391), q15(-0.187665139), q15(-0.326640741), q15(0.384088878), q15(0.0), q15(-0.256639984), q15(0.135299025), q15(0.037328917)],
    [q15(0.353553391), q15(-0.453063723), q15(0.326640741), q15(-0.159094823), q15(0.0), q15(0.106303762), q15(-0.135299025), q15(0.090119978)],
];
const BOX2: [[i64; 8]; 2] = [
    [q15(0.353553391), q15(0.320364431), q15(0.0), q15(-0.112497028), q15(0.0), q15(0.075168111), q15(0.0), q15(-0.063724447)],
    [q15(0.353553391), q15(-0.320364431), q15(0.0), q15(0.112497028), q15(0.0), q15(-0.075168111), q15(0.0), q15(0.063724447)],
];
// 1/8 is the mean of the whole block: DC / 8, and every other frequency sums to nothing.

/// One block at 1/2, 1/4 or 1/8 size (`shift` is 1, 2 or 3). Accumulated in 64 bits.
fn idct_block_scaled(out: &mut [u8], out_stride: usize, data: &[i16; 64], shift: i32) {
    if shift == 3 {
        out[0] = clamp_byte(((data[0] as i32 + 4) >> 3) + 128);
        return;
    }
    let n = 8usize >> shift;
    // How much of the block is not zero: a photograph's blocks are mostly empty past the
    // first few frequencies.
    let (mut rows, mut cols) = (0, 0);
    for v in 0..8 {
        for u in 0..8 {
            if data[v * 8 + u] != 0 {
                rows = rows.max(v + 1);
                cols = cols.max(u + 1);
            }
        }
    }
    let t: &[[i64; 8]] = if shift == 1 { &BOX4 } else { &BOX2 };

    // Across the rows that have anything in them.
    let mut tmp = [[0i64; 4]; 8];
    for v in 0..rows {
        for x in 0..n {
            tmp[v][x] = (0..cols).map(|u| t[x][u] * data[v * 8 + u] as i64).sum();
        }
    }
    // Down the columns. The two passes carry 2^30 between them.
    let half = 1i64 << 29;
    for y in 0..n {
        for x in 0..n {
            let s: i64 = (0..rows).map(|v| t[y][v] * tmp[v][x]).sum();
            out[y * out_stride + x] = (((s + half) >> 30) + 128).clamp(0, 255) as u8;
        }
    }
}

#[derive(Default)]
struct Component {
    id: i32,
    /// sampling factors
    h: i32,
    v: i32,
    quant: usize,
    dc_table: usize,
    ac_table: usize,
    dc_pred: i32,
    /// How this component's blocks are shrunk: luma by the frame's `shift`, a subsampled
    /// component by less, by the `up` that brings its samples back to the luma's density.
    shift: i32,
    up: i32,
    /// in 8x8 blocks, padded to whole MCUs
    w_blocks: i32,
    h_blocks: i32,
    /// w_blocks*n by h_blocks*n, n = 8 >> shift
    plane: Vec<u8>,
    stride: i32,
    /// A progressive frame's coefficients, 64 a block in natural order.
    coef: Vec<i16>,
}

struct Decoder<'a> {
    r: Reader<'a>,
    bits: Bits,
    quant: [[u16; 64]; 4],
    dc: [Box<Huff>; 4],
    ac: [Box<Huff>; 4],
    width: i32,
    height: i32,
    comp_count: usize,
    comp: [Component; 4],
    hmax: i32,
    vmax: i32,
    mcu_w: i32,
    mcu_h: i32,
    mcus_x: i32,
    mcus_y: i32,
    restart_interval: i32,
    adobe_transform: i32,
    /// an APP0 JFIF marker: YCbCr, whatever the components are called
    jfif: bool,
    progressive: bool,
    /// How far the picture is shrunk while it is transformed: 0 for whole, 1, 2 and 3 for
    /// blocks of 4, 2 and 1 samples a side.
    shift: i32,
    max_w: i32,
    max_h: i32,
    /// A progressive scan's run of blocks that are all zero from here on.
    eobrun: i32,
}

type R = Result<(), String>;

fn fail(what: &str) -> R {
    Err(what.to_string())
}

/// A failure DIL gives no words for.
fn quiet<T>() -> Result<T, String> {
    Err(String::new())
}

fn read_dqt(d: &mut Decoder, mut len: i32) -> R {
    while len > 0 {
        let pq_tq = d.r.u8();
        len -= 1;
        let prec = pq_tq >> 4;
        let id = (pq_tq & 15) as usize;
        if id > 3 {
            return fail("a quantisation table with an id past 3");
        }
        for &z in &ZIGZAG {
            d.quant[id][z] = if prec != 0 { d.r.u16() } else { d.r.u8() as u16 };
        }
        len -= if prec != 0 { 128 } else { 64 };
    }
    if d.r.bad { quiet() } else { Ok(()) }
}

fn read_dht(d: &mut Decoder, mut len: i32) -> R {
    while len > 0 {
        let tc_th = d.r.u8();
        len -= 1;
        let (cls, id) = (tc_th >> 4, (tc_th & 15) as usize);
        if cls > 1 || id > 3 {
            return fail("a Huffman table with an id past 3");
        }
        let mut counts = [0u8; 16];
        let mut total = 0usize;
        for c in &mut counts {
            *c = d.r.u8();
            total += *c as usize;
        }
        len -= 16;
        if total > 256 {
            return fail("a Huffman table with more than 256 codes");
        }
        let h = if cls != 0 { &mut d.ac[id] } else { &mut d.dc[id] };
        if !h.build(&counts) {
            return fail("a Huffman table that does not describe a code");
        }
        for v in &mut h.values[..total] {
            *v = d.r.u8();
        }
        len -= total as i32;
    }
    if d.r.bad { quiet() } else { Ok(()) }
}

/// The tables of the standard's Annex K, for a scan that comes with none: a webcam's
/// Motion JPEG frame leaves them out (libjpeg's std_huff_tables do the same).
fn standard_tables(d: &mut Decoder) {
    use crate::encode::{AC_CHROMA_BITS, AC_CHROMA_VALS, AC_LUMA_BITS, AC_LUMA_VALS, DC_CHROMA_BITS, DC_LUMA_BITS, DC_VALS};
    let set = |h: &mut Huff, bits: &[u8; 16], vals: &[u8]| {
        if h.build(bits) {
            h.values[..vals.len()].copy_from_slice(vals);
        }
    };
    set(&mut d.dc[0], &DC_LUMA_BITS, &DC_VALS);
    set(&mut d.dc[1], &DC_CHROMA_BITS, &DC_VALS);
    set(&mut d.ac[0], &AC_LUMA_BITS, &AC_LUMA_VALS);
    set(&mut d.ac[1], &AC_CHROMA_BITS, &AC_CHROMA_VALS);
}

fn read_sof(d: &mut Decoder, len: i32) -> R {
    if len < 6 {
        return fail("a truncated frame header");
    }
    if d.r.u8() != 8 {
        return fail("a JPEG that is not eight bits a sample");
    }
    d.height = d.r.u16() as i32;
    d.width = d.r.u16() as i32;
    d.comp_count = d.r.u8() as usize;
    if d.width <= 0 || d.height <= 0 {
        return fail("a JPEG with no size");
    }
    // One (grey), three (YCbCr/RGB) or four (CMYK/YCCK). Two names no colour space.
    if d.comp_count < 1 || d.comp_count > 4 || d.comp_count == 2 {
        return fail("a JPEG with an unusual number of components");
    }
    if len < 6 + d.comp_count as i32 * 3 {
        return fail("a truncated frame header");
    }
    for i in 0..d.comp_count {
        let id = d.r.u8() as i32;
        let hv = d.r.u8();
        let q = d.r.u8() as usize;
        let c = &mut d.comp[i];
        c.id = id;
        c.h = (hv >> 4) as i32;
        c.v = (hv & 15) as i32;
        c.quant = q;
        if c.h < 1 || c.h > 4 || c.v < 1 || c.v > 4 || c.quant > 3 {
            return fail("a component with sampling factors DIL does not handle");
        }
        d.hmax = d.hmax.max(c.h);
        d.vmax = d.vmax.max(c.v);
    }
    d.mcu_w = d.hmax * 8;
    d.mcu_h = d.vmax * 8;
    d.mcus_x = (d.width + d.mcu_w - 1) / d.mcu_w;
    d.mcus_y = (d.height + d.mcu_h - 1) / d.mcu_h;

    // How much to shrink by, in whole halvings. A size of 0 on an axis asks nothing of it.
    d.shift = 0;
    if d.max_w > 0 || d.max_h > 0 {
        while d.shift < 3 && (d.max_w <= 0 || (d.width >> (d.shift + 1)) >= d.max_w) && (d.max_h <= 0 || (d.height >> (d.shift + 1)) >= d.max_h) {
            d.shift += 1;
        }
    }

    // What the header's size will cost, before any of it is allocated: a few-byte file may
    // claim 65535 x 65535. Every plane, the coefficients and the RGBA, against one ceiling.
    {
        let step = 1u64 << d.shift;
        let out_w = (d.width as u64 + step - 1) >> d.shift;
        let out_h = (d.height as u64 + step - 1) >> d.shift;
        let mut total = out_w * out_h * 4;
        let mut blocks = 0u64;
        for c in &d.comp[..d.comp_count] {
            let nb = d.mcus_x as u64 * c.h as u64 * d.mcus_y as u64 * c.v as u64;
            blocks += nb;
            total += (nb * 64) >> (2 * d.shift); // the plane, near enough
            if d.progressive {
                total += nb * 64 * 2; // every coefficient
            }
        }
        if total > MAX_DECODE_BYTES {
            return fail("a JPEG too large to decode");
        }
        // A baseline block is at least two bits, so the data that is left bounds how many
        // there can be. (A progressive one is not bounded like this.)
        let left = (d.r.d.len() - d.r.p) as u64;
        if !d.progressive && blocks / 4 > left {
            return fail("a JPEG whose picture is larger than its data could hold");
        }
    }

    for i in 0..d.comp_count {
        let (shift, hmax, vmax, mcus_x, mcus_y, prog) = (d.shift, d.hmax, d.vmax, d.mcus_x, d.mcus_y, d.progressive);
        let c = &mut d.comp[i];
        // A block of this component covers `hmax / h` by `vmax / v` luma blocks, so shrunk
        // to the luma's size it holds that many times more samples, if both axes are
        // subsampled by the same whole factor. Never past a whole block.
        c.up = 1;
        while (8 >> shift) * c.up * 2 <= 8 && hmax % (c.h * c.up * 2) == 0 && vmax % (c.v * c.up * 2) == 0 {
            c.up *= 2;
        }
        c.shift = shift;
        let mut u = c.up;
        while u > 1 {
            c.shift -= 1;
            u >>= 1;
        }
        let px = 8 >> c.shift; // samples a block side comes to
        c.w_blocks = mcus_x * c.h;
        c.h_blocks = mcus_y * c.v;
        c.stride = c.w_blocks * px;
        let n = c.stride as usize * (c.h_blocks * px) as usize;
        if n == 0 || n > 1 << 30 {
            return fail("a JPEG too large to decode");
        }
        c.plane = vec![0; n];
        if prog {
            // Every coefficient of the picture, held until its last scan is in.
            let nc = c.w_blocks as usize * c.h_blocks as usize * 64;
            if nc > 1 << 28 {
                return fail("a progressive JPEG too large to decode");
            }
            c.coef = vec![0; nc];
        }
    }
    if d.r.bad { quiet() } else { Ok(()) }
}

fn decode_block(d: &mut Decoder, ci: usize, out: &mut [i16; 64]) -> R {
    *out = [0; 64];
    let c = &mut d.comp[ci];
    let (hdc, hac) = (&d.dc[c.dc_table], &d.ac[c.ac_table]);
    if !hdc.ready || !hac.ready {
        return fail("a scan using a Huffman table that was never given");
    }
    let t = match decode_huff(&mut d.bits, &mut d.r, hdc) {
        Some(t) if t <= 15 => t,
        _ => return fail("a broken DC code"),
    };
    let diff = extend(d.bits.get(&mut d.r, t), t);
    if !add_dc(&mut c.dc_pred, diff) {
        return fail("a DC coefficient out of range");
    }
    let q = &d.quant[c.quant];
    out[0] = (c.dc_pred as i64 * q[0] as i64) as i16;

    let mut k = 1;
    while k < 64 {
        let Some(rs) = decode_huff(&mut d.bits, &mut d.r, hac) else { return fail("a broken AC code") };
        let (s, run) = (rs & 15, rs >> 4);
        if s == 0 {
            if run != 15 {
                break; // end of block
            }
            k += 16; // sixteen zeros
            continue;
        }
        k += run as usize;
        if k > 63 {
            return fail("an AC coefficient past the end of a block");
        }
        let z = ZIGZAG[k];
        out[z] = extend(d.bits.get(&mut d.r, s), s).wrapping_mul(q[z] as i32) as i16;
        k += 1;
    }
    Ok(())
}

/// One block's samples into its component's plane, whole or shrunk.
fn put_block(c: &mut Component, bx: i32, by: i32, block: &[i16; 64]) {
    let px = 8 >> c.shift;
    let at = (by * px) as usize * c.stride as usize + (bx * px) as usize;
    let stride = c.stride as usize;
    if c.shift == 0 {
        idct_block(&mut c.plane[at..], stride, block);
    } else {
        idct_block_scaled(&mut c.plane[at..], stride, block, c.shift);
    }
}

// ---- Progressive scans ----
//
// Each reads one block of one scan into the coefficient buffer: `al` is the bit position
// the scan's values are for; `ss` and `se` the band of zig-zag positions the scan covers.

fn decode_dc_first(d: &mut Decoder, ci: usize, blk: usize, al: i32) -> R {
    let c = &mut d.comp[ci];
    let hdc = &d.dc[c.dc_table];
    if !hdc.ready {
        return fail("a scan using a Huffman table that was never given");
    }
    let t = match decode_huff(&mut d.bits, &mut d.r, hdc) {
        Some(t) if t <= 15 => t,
        _ => return fail("a broken DC code"),
    };
    let diff = extend(d.bits.get(&mut d.r, t), t);
    if !add_dc(&mut c.dc_pred, diff) {
        return fail("a DC coefficient out of range");
    }
    c.coef[blk] = (c.dc_pred as i64 * (1i64 << al)) as i16;
    Ok(())
}

fn decode_ac_first(d: &mut Decoder, ci: usize, blk: usize, ss: i32, se: i32, al: i32) -> R {
    // Inside a run of blocks that have nothing more to say in this band.
    if d.eobrun > 0 {
        d.eobrun -= 1;
        return Ok(());
    }
    let c = &mut d.comp[ci];
    let hac = &d.ac[c.ac_table];
    if !hac.ready {
        return fail("a scan using a Huffman table that was never given");
    }
    let mut k = ss;
    while k <= se {
        let Some(rs) = decode_huff(&mut d.bits, &mut d.r, hac) else { return fail("a broken AC code") };
        let (s, r) = (rs & 15, rs >> 4);
        if s == 0 {
            if r < 15 {
                // End of band, for this block and the 2^r - 1 (plus r more bits' worth)
                // after it.
                d.eobrun = (1 << r) - 1;
                if r != 0 {
                    d.eobrun += d.bits.get(&mut d.r, r) as i32;
                }
                break;
            }
            k += 16; // sixteen zeros
            continue;
        }
        k += r;
        if k > 63 {
            return fail("an AC coefficient past the end of a block");
        }
        c.coef[blk + ZIGZAG[k as usize]] = extend(d.bits.get(&mut d.r, s), s).wrapping_mul(1 << al) as i16;
        k += 1;
    }
    Ok(())
}

/// The correction bit for a coefficient a refinement scan meets that is already nonzero:
/// one more bit of its magnitude, in the direction of its sign.
fn refine_one(b: &mut Bits, r: &mut Reader, coef: &mut i16, p1: i32, m1: i32) {
    if b.get(r, 1) != 0 && (*coef as i32 & p1) == 0 {
        *coef = if *coef >= 0 { (*coef as i32 + p1) as i16 } else { (*coef as i32 + m1) as i16 };
    }
}

fn decode_ac_refine(d: &mut Decoder, ci: usize, blk: usize, ss: i32, se: i32, al: i32) -> R {
    let (p1, m1) = (1i32 << al, -(1i32 << al));
    let mut k = ss;
    let c = &mut d.comp[ci];
    if d.eobrun == 0 {
        let hac = &d.ac[c.ac_table];
        if !hac.ready {
            return fail("a scan using a Huffman table that was never given");
        }
        while k <= se {
            let Some(rs) = decode_huff(&mut d.bits, &mut d.r, hac) else { return fail("a broken AC code") };
            let mut r = rs >> 4;
            let mut s = rs & 15;
            if s != 0 {
                if s != 1 {
                    return fail("a refinement scan that adds more than one bit");
                }
                s = if d.bits.get(&mut d.r, 1) != 0 { p1 } else { m1 };
            } else if r != 15 {
                d.eobrun = 1 << r;
                if r != 0 {
                    d.eobrun += d.bits.get(&mut d.r, r) as i32;
                }
                break; // the rest of the band is corrections only
            }
            // On to the coefficient this code is for: past the ones that are already
            // nonzero, each of which has a correction bit here, and past `r` still zero.
            loop {
                let cf = &mut c.coef[blk + ZIGZAG[k as usize]];
                if *cf != 0 {
                    refine_one(&mut d.bits, &mut d.r, cf, p1, m1);
                } else {
                    r -= 1;
                    if r < 0 {
                        break;
                    }
                }
                k += 1;
                if k > se {
                    break;
                }
            }
            if s != 0 && k <= se {
                c.coef[blk + ZIGZAG[k as usize]] = s as i16;
            }
            k += 1;
        }
    }
    if d.eobrun > 0 {
        while k <= se {
            let cf = &mut c.coef[blk + ZIGZAG[k as usize]];
            if *cf != 0 {
                refine_one(&mut d.bits, &mut d.r, cf, p1, m1);
            }
            k += 1;
        }
        d.eobrun -= 1;
    }
    Ok(())
}

/// The last scan is in: every block is dequantised and transformed as a baseline block is,
/// and the coefficients let go.
fn finish_progressive(d: &mut Decoder) {
    let mut block = [0i16; 64];
    for i in 0..d.comp_count {
        let q = d.quant[d.comp[i].quant];
        let c = &mut d.comp[i];
        let coef = std::mem::take(&mut c.coef);
        for by in 0..c.h_blocks {
            for bx in 0..c.w_blocks {
                let src = &coef[(by as usize * c.w_blocks as usize + bx as usize) * 64..][..64];
                for k in 0..64 {
                    block[k] = (src[k] as i32).wrapping_mul(q[k] as i32) as i16;
                }
                put_block(c, bx, by, &block);
            }
        }
    }
}

fn read_scan(d: &mut Decoder, len: i32) -> R {
    if len < 1 {
        return fail("a truncated scan header");
    }
    let n = d.r.u8() as usize;
    if n < 1 || n > d.comp_count {
        return fail("a scan naming an unusual number of components");
    }
    let mut in_scan = [0usize; 4];
    for slot in in_scan.iter_mut().take(n) {
        let id = d.r.u8() as i32;
        let tt = d.r.u8();
        let Some(j) = (0..d.comp_count).rev().find(|&j| d.comp[j].id == id) else {
            return fail("a scan naming a component the frame does not have");
        };
        let c = &mut d.comp[j];
        c.dc_table = (tt >> 4) as usize;
        c.ac_table = (tt & 15) as usize;
        if c.dc_table > 3 || c.ac_table > 3 {
            return fail("a scan naming a Huffman table past 3");
        }
        *slot = j;
    }
    // Spectral selection and successive approximation: what a progressive scan is made of.
    let ss = d.r.u8() as i32;
    let se = d.r.u8() as i32;
    let ahl = d.r.u8();
    let (ah, al) = ((ahl >> 4) as i32, (ahl & 15) as i32);
    if d.r.bad {
        return fail("a truncated scan header");
    }
    if d.progressive {
        // A DC scan may cover several components; an AC scan exactly one.
        if if ss == 0 { se != 0 } else { se < ss || se > 63 || n != 1 } {
            return fail("a progressive scan covering a band of coefficients DIL does not handle");
        }
        if al > 13 || ah > 13 {
            return fail("a progressive scan refining past the thirteenth bit");
        }
    }

    for c in &mut d.comp[..d.comp_count] {
        c.dc_pred = 0;
    }
    d.bits.reset();
    d.eobrun = 0;

    let mut block = [0i16; 64];
    let mut since_restart = 0;

    // One block of this scan: read, and either written into the coefficient buffer for
    // later (progressive) or transformed at once (baseline).
    let mut scan_block = |d: &mut Decoder, ci: usize, bx: i32, by: i32| -> R {
        if !d.progressive {
            decode_block(d, ci, &mut block)?;
            put_block(&mut d.comp[ci], bx, by, &block);
            return Ok(());
        }
        let blk = (by as usize * d.comp[ci].w_blocks as usize + bx as usize) * 64;
        if ss == 0 {
            if ah == 0 {
                return decode_dc_first(d, ci, blk, al);
            }
            if d.bits.get(&mut d.r, 1) != 0 {
                // a DC refinement is one bit a block
                d.comp[ci].coef[blk] |= (1i32 << al) as i16;
            }
            return Ok(());
        }
        if ah == 0 { decode_ac_first(d, ci, blk, ss, se, al) } else { decode_ac_refine(d, ci, blk, ss, se, al) }
    };

    // A scan with one component is not interleaved: it runs over that component's own
    // blocks rather than over MCUs.
    let interleaved = n > 1;
    let (mut units_x, mut units_y) = (d.mcus_x, d.mcus_y);
    if !interleaved {
        let c = &d.comp[in_scan[0]];
        let cw = (d.width * c.h + d.hmax - 1) / d.hmax;
        let ch = (d.height * c.v + d.vmax - 1) / d.vmax;
        units_x = (cw + 7) / 8;
        units_y = (ch + 7) / 8;
    }

    for my in 0..units_y {
        for mx in 0..units_x {
            if interleaved {
                for &ci in &in_scan[..n] {
                    let (ch, cv) = (d.comp[ci].h, d.comp[ci].v);
                    for by in 0..cv {
                        for bx in 0..ch {
                            scan_block(d, ci, mx * ch + bx, my * cv + by)?;
                        }
                    }
                }
            } else {
                scan_block(d, in_scan[0], mx, my)?;
            }

            // Four bytes is more than the bit buffer can be short by at the end of a valid
            // scan; past that the data really has run out.
            if d.bits.padded > 4 {
                return fail("a JPEG that ends before its picture does");
            }

            if d.restart_interval != 0 {
                since_restart += 1;
                if since_restart == d.restart_interval {
                    since_restart = 0;
                    // The bit reader stops at the marker; step over it and start the
                    // predictors again.
                    d.bits.reset();
                    let r = &mut d.r;
                    while r.p + 1 < r.d.len() && r.d[r.p] != 0xFF {
                        r.p += 1;
                    }
                    if r.p + 1 < r.d.len() && r.d[r.p] == 0xFF && (0xD0..=0xD7).contains(&r.d[r.p + 1]) {
                        r.p += 2;
                    }
                    for c in &mut d.comp[..d.comp_count] {
                        c.dc_pred = 0;
                    }
                    d.eobrun = 0;
                }
            }
        }
    }
    Ok(())
}

// ---- Putting the picture together ----

/// Where output pixel s along one axis takes a component's samples from: the two plane
/// samples either side of its centre, and the weight of the second (0 .. 2 * full).
#[derive(Clone, Copy, Default)]
struct Tap {
    a: i32,
    b: i32,
    t: i32,
}

/// `per` is how many plane samples the component has per `full` pixels on this axis. Box
/// centres: pixel s covers [s, s+1), and the plane's sample i covers
/// [i * full / per, (i + 1) * full / per).
fn make_taps(n: i32, per: i32, full: i32, samples: i32) -> Vec<Tap> {
    (0..n)
        .map(|s| {
            let f = (2 * s + 1) * per - full; // 2 * (centre in plane units)
            let i0 = if f >= 0 { f / (2 * full) } else { -1 };
            Tap { a: i0.clamp(0, samples - 1), b: (i0 + 1).clamp(0, samples - 1), t: f - i0 * 2 * full }
        })
        .collect()
}

/// One component over the picture, a row at a time, interpolating between the four plane
/// samples around each point where it is subsampled.
struct Upsampler<'a> {
    c: &'a Component,
    /// as dense as the luma: no interpolation
    whole: bool,
    hmax: i32,
    vmax: i32,
    /// the divisor as a shift, when it is a power of two
    shift: i32,
    div: i32,
    cols: Vec<Tap>,
    lines: Vec<Tap>,
}

impl<'a> Upsampler<'a> {
    fn start(comp: &'a Component, out_w: i32, out_h: i32, hmax: i32, vmax: i32) -> Self {
        let rows = (comp.plane.len() / comp.stride as usize) as i32;
        // A component shrunk by less than the luma (`up`) is sampled `up` times as densely.
        let (h, v) = (comp.h * comp.up, comp.v * comp.up);
        let whole = h == hmax && v == vmax;
        let (cols, lines) = if whole {
            (make_taps(out_w, 1, 1, comp.stride), make_taps(out_h, 1, 1, rows))
        } else {
            // Only the samples that cover the picture take part: past its edge the plane
            // holds what the MCU's padding decoded to.
            let cover_w = ((out_w as i64 * h as i64 + hmax as i64 - 1) / hmax as i64) as i32;
            let cover_h = ((out_h as i64 * v as i64 + vmax as i64 - 1) / vmax as i64) as i32;
            (make_taps(out_w, h, hmax, comp.stride.min(cover_w.max(1))), make_taps(out_h, v, vmax, rows.min(cover_h.max(1))))
        };
        let div = 4 * hmax * vmax;
        let shift = (0..8).rev().find(|&k| div == 1 << k).unwrap_or(-1);
        Upsampler { c: comp, whole, hmax, vmax, shift, div, cols, lines }
    }

    fn row(&self, y: usize, out: &mut [u8]) {
        let ly = self.lines[y];
        let stride = self.c.stride as usize;
        let ra = &self.c.plane[ly.a as usize * stride..];
        if self.whole {
            for (o, k) in out.iter_mut().zip(&self.cols) {
                *o = ra[k.a as usize];
            }
            return;
        }
        let rb = &self.c.plane[ly.b as usize * stride..];
        let (wy0, wy1) = (2 * self.vmax - ly.t, ly.t);
        let w2 = 2 * self.hmax;
        let bias = self.hmax * self.vmax * 2;
        for (o, k) in out.iter_mut().zip(&self.cols) {
            let (a, b) = (k.a as usize, k.b as usize);
            let top = ra[a] as i32 * (w2 - k.t) + ra[b] as i32 * k.t;
            let bot = rb[a] as i32 * (w2 - k.t) + rb[b] as i32 * k.t;
            let sum = top * wy0 + bot * wy1 + bias;
            *o = (if self.shift >= 0 { sum >> self.shift } else { sum / self.div }) as u8;
        }
    }
}

fn ycbcr_to_rgb(out: &mut [u8], y: i32, cb: i32, cr: i32) {
    let (cb1, cr1) = (cb - 128, cr - 128);
    let yf = y * 65536 + 32768;
    out[0] = clamp_byte((yf + cr1 * 91881) >> 16);
    out[1] = clamp_byte((yf - cb1 * 22554 - cr1 * 46802) >> 16);
    out[2] = clamp_byte((yf + cb1 * 116130) >> 16);
}

pub fn is_jpeg(data: &[u8]) -> bool {
    data.len() >= 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF
}

/// Decodes a JPEG into 8-bit RGBA, shrunk by whole halvings (to at most 1/8) while it stays
/// at least `max_w` x `max_h` (0: no limit on that axis). Err("") for bytes that are not a
/// JPEG at all, as DIL's gives no words for that.
pub fn decode_jpeg(data: &[u8], max_w: i32, max_h: i32) -> Result<crate::png::Decoded, String> {
    if !is_jpeg(data) {
        return quiet();
    }
    let mut d = Decoder {
        r: Reader { d: data, p: 2, bad: false },
        bits: Bits::default(),
        quant: [[0; 64]; 4],
        dc: Default::default(),
        ac: Default::default(),
        width: 0,
        height: 0,
        comp_count: 0,
        comp: Default::default(),
        hmax: 1,
        vmax: 1,
        mcu_w: 8,
        mcu_h: 8,
        mcus_x: 0,
        mcus_y: 0,
        restart_interval: 0,
        adobe_transform: -1,
        jfif: false,
        progressive: false,
        shift: 0,
        max_w,
        max_h,
        eobrun: 0,
    };
    let (mut got_frame, mut got_scan) = (false, false);

    while !d.r.bad && d.r.has(2) {
        let mut m = d.r.u8();
        if m != 0xFF {
            continue; // skip fill bytes between segments
        }
        while d.r.has(1) {
            m = d.r.u8();
            if m != 0xFF {
                break; // (0xFF: fill)
            }
        }
        if m == 0xD9 {
            break; // EOI
        }
        if (0xD0..=0xD7).contains(&m) || m == 0x01 {
            continue; // a stray restart; TEM, no payload
        }
        if !d.r.has(2) {
            break;
        }
        let len = d.r.u16() as i32 - 2;
        if len < 0 {
            return Err("a segment with an impossible length".into());
        }
        let after = d.r.p + len as usize;
        if after > data.len() {
            return Err("a segment that runs past the end of the file".into());
        }
        match m {
            0xDB => read_dqt(&mut d, len)?,
            0xC4 => read_dht(&mut d, len)?,
            0xDD => d.restart_interval = d.r.u16() as i32,
            0xC0..=0xC2 => {
                // SOF0, SOF1: baseline; SOF2: progressive
                if got_frame {
                    return Err("a JPEG with more than one frame".into());
                }
                d.progressive = m == 0xC2;
                read_sof(&mut d, len)?;
                got_frame = true;
            }
            0xC9..=0xCB => return Err("an arithmetic-coded JPEG, which DIL does not decode".into()),
            0xC3 | 0xC5..=0xC7 | 0xCD..=0xCF => return Err("a JPEG in a mode DIL does not decode".into()),
            0xE0 => {
                // APP0, JFIF
                if len >= 5 && &data[d.r.p..d.r.p + 5] == b"JFIF\0" {
                    d.jfif = true;
                }
            }
            0xEE => {
                // APP14, Adobe
                if len >= 12 && &data[d.r.p..d.r.p + 5] == b"Adobe" {
                    d.adobe_transform = data[d.r.p + 11] as i32;
                }
            }
            0xDA => {
                if !got_frame {
                    return Err("a scan before the frame it belongs to".into());
                }
                if !d.dc.iter().chain(d.ac.iter()).any(|h| h.ready) {
                    standard_tables(&mut d);
                }
                read_scan(&mut d, len)?;
                got_scan = true;
            }
            _ => {}
        }
        if m == 0xDA {
            continue; // the scan read as far as its own marker; carry on from there
        }
        d.r.p = after;
    }

    if !got_frame {
        return Err("a JPEG with no frame in it".into());
    }
    if !got_scan {
        return Err("a JPEG with no scan in it".into());
    }
    if d.progressive {
        finish_progressive(&mut d);
    }

    // The planes are already at the size asked for, so the picture is the frame's size
    // divided by that, rounded up.
    let step = 1 << d.shift;
    let out_w = (d.width + step - 1) >> d.shift;
    let out_h = (d.height + step - 1) >> d.shift;
    if out_w <= 0 || out_h <= 0 {
        return Err("a JPEG that shrinks to nothing".into());
    }
    let ow = out_w as usize;
    let mut rgba = vec![255u8; ow * out_h as usize * 4];

    // Three components are YCbCr, unless Adobe's marker says they were not transformed (0),
    // or there is no marker at all and the components are called R, G and B. What libjpeg
    // decides by.
    let cc = d.comp_count;
    let rgb_planes = cc == 3
        && (d.adobe_transform == 0 || (d.adobe_transform < 0 && !d.jfif && d.comp[0].id == b'R' as i32 && d.comp[1].id == b'G' as i32 && d.comp[2].id == b'B' as i32));

    let up: Vec<Upsampler> = d.comp[..cc].iter().map(|c| Upsampler::start(c, out_w, out_h, d.hmax, d.vmax)).collect();
    let mut lines = vec![0u8; ow * cc];
    for y in 0..out_h as usize {
        for (i, u) in up.iter().enumerate() {
            u.row(y, &mut lines[i * ow..(i + 1) * ow]);
        }
        let line = |i: usize, x: usize| lines[i * ow + x] as i32;
        for x in 0..ow {
            let o = &mut rgba[(y * ow + x) * 4..][..4];
            let yy = line(0, x);
            if cc == 1 {
                o[..3].fill(yy as u8);
                continue;
            }
            let (cb, cr) = (line(1, x), line(2, x));
            if cc == 3 {
                if rgb_planes {
                    o[0] = yy as u8;
                    o[1] = cb as u8;
                    o[2] = cr as u8;
                } else {
                    ycbcr_to_rgb(o, yy, cb, cr);
                }
                continue;
            }
            // Four components: CMYK, or YCCK when Adobe says it transformed it.
            let k = line(3, x);
            let mut rgb = [yy as u8, cb as u8, cr as u8];
            if d.adobe_transform == 2 {
                ycbcr_to_rgb(&mut rgb, yy, cb, cr);
            }
            // Adobe writes CMYK inverted, which is the only way it is seen.
            for c in 0..3 {
                o[c] = (rgb[c] as i32 * k / 255) as u8;
            }
        }
    }
    Ok(crate::png::Decoded { rgba, width: out_w, height: out_h })
}
