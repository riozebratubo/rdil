//! VP8L, WebP's lossless codec (dil_webp.cpp's `Lossless`): Huffman-coded literals, LZ77
//! back-references over the 2-D picture, a colour cache, and four invertible transforms
//! (prediction, cross-colour, subtract-green, palette). Pixels come out as ARGB words.

use crate::webp_tables::CODE_TO_PLANE;

/// A canvas larger than this is refused rather than allocated (256 MB of RGBA).
pub(crate) const MAX_PIXELS: usize = 64 * 1024 * 1024;

/// Bits least significant first, through a 64-bit window. Past the end of the data it
/// feeds zeros and counts them, so reading past the end is noticed.
struct LBits<'a> {
    d: &'a [u8],
    p: usize,
    buf: u64,
    cnt: i32,
    phantom: usize,
}

impl<'a> LBits<'a> {
    fn new(d: &'a [u8]) -> LBits<'a> {
        let mut b = LBits { d, p: 0, buf: 0, cnt: 0, phantom: 0 };
        b.refill();
        b
    }

    fn refill(&mut self) {
        while self.cnt <= 56 {
            if self.p < self.d.len() {
                self.buf |= (self.d[self.p] as u64) << self.cnt;
                self.p += 1;
            } else {
                self.phantom += 1;
            }
            self.cnt += 8;
        }
    }

    /// At most 32 bits.
    fn read(&mut self, n: i32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.cnt < n {
            self.refill();
        }
        let mask = if n == 32 { u32::MAX as u64 } else { (1u64 << n) - 1 };
        let v = (self.buf & mask) as u32;
        self.buf >>= n;
        self.cnt -= n;
        v
    }

    fn peek(&mut self, n: i32) -> u32 {
        if self.cnt < n {
            self.refill();
        }
        (self.buf & ((1u64 << n) - 1)) as u32
    }

    fn skip(&mut self, n: i32) {
        self.buf >>= n;
        self.cnt -= n;
    }

    /// True once a bit the data did not have has been read.
    fn eos(&self) -> bool {
        // (as C++'s size_t compare: a count below zero is never reached)
        self.cnt >= 0 && self.phantom * 8 > self.cnt as usize
    }
}

/// One entry of a decoding table: `bits` to consume and the symbol, or -- in a root entry
/// that leads to a second-level table -- the total bits of that table's codes and how far
/// ahead it starts.
#[derive(Clone, Copy, Default)]
struct HCode {
    bits: u8,
    value: u16,
}

const ROOT_BITS: i32 = 8;
const MAX_CODE_LEN: usize = 15;

/// The code after `key` in bit-reversed order, `len` bits long: what walking a canonical
/// code looks like when its bits are read least significant first.
fn next_key(key: u32, len: usize) -> u32 {
    let mut step = 1u32 << (len - 1);
    while key & step != 0 {
        step >>= 1;
    }
    if step != 0 { (key & (step - 1)) + step } else { key }
}

fn replicate(table: &mut [HCode], at: usize, step: usize, mut end: usize, code: HCode) {
    loop {
        end -= step;
        table[at + end] = code;
        if end == 0 {
            break;
        }
    }
}

/// The bits a second-level table needs for the codes still to place, starting at `len`.
fn sub_table_bits(count: &[i32; MAX_CODE_LEN + 1], mut len: usize, root_bits: usize) -> usize {
    let mut left: i32 = 1 << (len - root_bits);
    while len < MAX_CODE_LEN {
        left -= count[len];
        if left <= 0 {
            break;
        }
        len += 1;
        left <<= 1;
    }
    len - root_bits
}

/// Appends the decoding table for `lengths` to `out`; Some(where it starts). A code has to
/// be complete -- every bit pattern decodes -- unless it has a single symbol, which then
/// takes no bits at all.
fn build_huffman(out: &mut Vec<HCode>, root_bits: usize, lengths: &[i32]) -> Option<usize> {
    let mut count = [0i32; MAX_CODE_LEN + 1];
    for &l in lengths {
        if l < 0 || l as usize > MAX_CODE_LEN {
            return None;
        }
        count[l as usize] += 1;
    }
    if count[0] as usize == lengths.len() {
        return None; // no symbol at all
    }
    let mut offset = [0i32; MAX_CODE_LEN + 2];
    for len in 1..=MAX_CODE_LEN {
        if count[len] > (1 << len) {
            return None;
        }
        offset[len + 1] = offset[len] + count[len];
    }
    let symbols = offset[MAX_CODE_LEN + 1] as usize;
    let mut sorted = vec![0u16; symbols];
    {
        let mut at = offset;
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                sorted[at[l as usize] as usize] = s as u16;
                at[l as usize] += 1;
            }
        }
    }
    let root_size = 1usize << root_bits;
    let start = out.len();
    if symbols == 1 {
        out.resize(start + root_size, HCode { bits: 0, value: sorted[0] });
        return Some(start);
    }

    // First pass: is it a complete code, and how big are its tables?
    let mut total = root_size;
    {
        let (mut num_open, mut num_nodes) = (1i32, 1i32);
        let mut cnt = count;
        for &c in cnt.iter().skip(1) {
            num_open <<= 1;
            num_nodes += num_open;
            num_open -= c;
            if num_open < 0 {
                return None;
            }
        }
        if num_nodes as usize != 2 * symbols - 1 {
            return None; // not complete
        }
        let (mut key, mut low) = (0u32, u32::MAX);
        let mask = root_size as u32 - 1;
        for len in 1..=root_bits {
            for _ in 0..cnt[len] {
                key = next_key(key, len);
            }
        }
        for len in root_bits + 1..=MAX_CODE_LEN {
            while cnt[len] > 0 {
                if key & mask != low {
                    total += 1 << sub_table_bits(&cnt, len, root_bits);
                    low = key & mask;
                }
                key = next_key(key, len);
                cnt[len] -= 1;
            }
        }
    }

    out.resize(start + total, HCode::default());
    let root = start;
    let mut table = root;
    let mut table_size = root_size;
    let mut sym = 0usize;
    let mut key = 0u32;
    let mut step = 2usize;
    for len in 1..=root_bits {
        while count[len] > 0 {
            replicate(out, table + key as usize, step, table_size, HCode { bits: len as u8, value: sorted[sym] });
            sym += 1;
            key = next_key(key, len);
            count[len] -= 1;
        }
        step <<= 1;
    }
    let mask = root_size as u32 - 1;
    let mut low = u32::MAX;
    step = 2;
    for len in root_bits + 1..=MAX_CODE_LEN {
        while count[len] > 0 {
            if key & mask != low {
                table += table_size;
                let table_bits = sub_table_bits(&count, len, root_bits);
                table_size = 1 << table_bits;
                low = key & mask;
                out[root + low as usize] = HCode { bits: (table_bits + root_bits) as u8, value: (table - root - low as usize) as u16 };
            }
            replicate(out, table + (key >> root_bits) as usize, step, table_size, HCode { bits: (len - root_bits) as u8, value: sorted[sym] });
            sym += 1;
            key = next_key(key, len);
            count[len] -= 1;
        }
        step <<= 1;
    }
    Some(start)
}

fn read_symbol(tables: &[HCode], at: usize, br: &mut LBits<'_>) -> i32 {
    let mut val = br.peek(MAX_CODE_LEN as i32);
    let mut i = at + (val & ((1 << ROOT_BITS) - 1)) as usize;
    let nbits = tables[i].bits as i32 - ROOT_BITS;
    if nbits > 0 {
        br.skip(ROOT_BITS);
        val = br.peek(MAX_CODE_LEN as i32);
        i += tables[i].value as usize;
        i += (val & ((1 << nbits) - 1)) as usize;
    }
    br.skip(tables[i].bits as i32);
    tables[i].value as i32
}

const NUM_LITERAL: i32 = 256;
const NUM_LENGTH: i32 = 24;
const NUM_DISTANCE: i32 = 40;
const MAX_CACHE_BITS: i32 = 11;

const GREEN: usize = 0;
const RED: usize = 1;
const BLUE: usize = 2;
const ALPHA: usize = 3;
const DIST: usize = 4;

/// The five codes a stretch of the picture is coded with.
#[derive(Clone, Copy, Default)]
struct HGroup {
    tree: [usize; 5],
}

#[derive(Default)]
struct Transform {
    kind: u32,
    bits: i32,
    xsize: i32,
    ysize: i32,
    data: Vec<u32>,
}

fn subsample(size: u32, bits: i32) -> u32 {
    (size + (1 << bits) - 1) >> bits
}

fn add_pixels(a: u32, b: u32) -> u32 {
    let ag = (a & 0xFF00FF00).wrapping_add(b & 0xFF00FF00);
    let rb = (a & 0x00FF00FF).wrapping_add(b & 0x00FF00FF);
    (ag & 0xFF00FF00) | (rb & 0x00FF00FF)
}

fn average2(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xFEFEFEFE) >> 1) + (a & b)
}

fn clip255(a: u32) -> u32 {
    if a < 256 { a } else { !a >> 24 }
}

fn sub3(a: i32, b: i32, c: i32) -> i32 {
    (b - c).abs() - (a - c).abs()
}

fn select(a: u32, b: u32, c: u32) -> u32 {
    let ch = |v: u32, s: u32| ((v >> s) & 0xff) as i32;
    let pa_minus_pb = sub3(ch(a, 24), ch(b, 24), ch(c, 24)) + sub3(ch(a, 16), ch(b, 16), ch(c, 16)) + sub3(ch(a, 8), ch(b, 8), ch(c, 8)) + sub3(ch(a, 0), ch(b, 0), ch(c, 0));
    if pa_minus_pb <= 0 { a } else { b }
}

fn add_subtract_full(c0: u32, c1: u32, c2: u32) -> u32 {
    let mut out = 0;
    for s in (0..32).step_by(8) {
        let v = ((c0 >> s) & 0xff) as i32 + ((c1 >> s) & 0xff) as i32 - ((c2 >> s) & 0xff) as i32;
        out |= clip255(v as u32) << s;
    }
    out
}

fn add_subtract_half(c0: u32, c1: u32, c2: u32) -> u32 {
    let ave = average2(c0, c1);
    let mut out = 0;
    for s in (0..32).step_by(8) {
        let (a, b) = (((ave >> s) & 0xff) as i32, ((c2 >> s) & 0xff) as i32);
        out |= clip255((a + (a - b) / 2) as u32) << s;
    }
    out
}

/// The predictor of `mode` for the pixel at `i` of `d` (`w` wide): its left neighbour is
/// d[i - 1], its upper neighbours d[i - w - 1], d[i - w] and d[i - w + 1] (for the last
/// column that last one is the row's own first pixel, as in libwebp).
fn predict(mode: u32, d: &[u32], i: usize, w: usize) -> u32 {
    let left = d[i - 1];
    let t = i - w;
    match mode {
        1 => left,
        2 => d[t],
        3 => d[t + 1],
        4 => d[t - 1],
        5 => average2(average2(left, d[t + 1]), d[t]),
        6 => average2(left, d[t - 1]),
        7 => average2(left, d[t]),
        8 => average2(d[t - 1], d[t]),
        9 => average2(d[t], d[t + 1]),
        10 => average2(average2(left, d[t - 1]), average2(d[t], d[t + 1])),
        11 => select(d[t], left, d[t - 1]),
        12 => add_subtract_full(left, d[t], d[t - 1]),
        13 => add_subtract_half(left, d[t], d[t - 1]),
        _ => 0xFF000000, // 0, and 14 and 15, which the format leaves to mean black
    }
}

fn color_delta(pred: i8, color: i8) -> i32 {
    (pred as i32 * color as i32) >> 5
}

pub(crate) struct Lossless<'a> {
    br: LBits<'a>,
    transforms: Vec<Transform>,
    seen: u32,
}

/// A whole VP8L stream (header included) into ARGB: (pixels, width, height, has alpha).
pub(crate) fn decode(data: &[u8]) -> Result<(Vec<u32>, i32, i32, bool), String> {
    let mut l = Lossless { br: LBits::new(data), transforms: Vec::new(), seen: 0 };
    if data.len() < 5 || l.br.read(8) != 0x2F {
        return Err("a lossless WebP without its signature".into());
    }
    let w = l.br.read(14) as i32 + 1;
    let h = l.br.read(14) as i32 + 1;
    let has_alpha = l.br.read(1) != 0;
    if l.br.read(3) != 0 {
        return Err("a lossless WebP of a version DIL does not know".into());
    }
    let argb = l.image(w, h)?;
    Ok((argb, w, h, has_alpha))
}

/// A headerless stream of a known size: what an ALPH chunk holds.
pub(crate) fn decode_headless(data: &[u8], w: i32, h: i32) -> Result<Vec<u32>, String> {
    let mut l = Lossless { br: LBits::new(data), transforms: Vec::new(), seen: 0 };
    l.image(w, h)
}

impl Lossless<'_> {
    fn image(&mut self, w: i32, h: i32) -> Result<Vec<u32>, String> {
        if w as usize * h as usize > MAX_PIXELS {
            return Err("a WebP too large to decode".into());
        }
        self.transforms.clear();
        self.seen = 0;
        let mut xsize = w;
        let mut argb = Vec::new();
        if !self.stream(&mut xsize, h, true, &mut argb) {
            return Err("lossless WebP data that does not decode".into());
        }
        // Undone in the reverse of the order they were read.
        for t in self.transforms.iter().rev() {
            undo(t, &mut argb);
        }
        Ok(argb)
    }

    fn read_transform(&mut self, xsize: &mut i32, ysize: i32) -> bool {
        let mut t = Transform { kind: self.br.read(2), xsize: *xsize, ysize, ..Transform::default() };
        if self.seen & (1 << t.kind) != 0 {
            return false; // each kind at most once
        }
        self.seen |= 1 << t.kind;
        match t.kind {
            // predictor, cross-colour
            0 | 1 => {
                t.bits = self.br.read(3) as i32 + 2;
                let mut sx = subsample(*xsize as u32, t.bits) as i32;
                let sy = subsample(ysize as u32, t.bits) as i32;
                if !self.stream(&mut sx, sy, false, &mut t.data) {
                    return false;
                }
            }
            // colour indexing
            3 => {
                let n = self.br.read(8) as i32 + 1;
                t.bits = if n > 16 {
                    0
                } else if n > 4 {
                    1
                } else if n > 2 {
                    2
                } else {
                    3
                };
                *xsize = subsample(*xsize as u32, t.bits) as i32;
                let mut nx = n;
                let mut pal = Vec::new();
                if !self.stream(&mut nx, 1, false, &mut pal) {
                    return false;
                }
                // Each entry is coded as the difference from the one before; the table is
                // then filled out to every index the packing can name.
                let full = 1usize << (8 >> t.bits);
                t.data = vec![0u32; full];
                t.data[0] = pal[0];
                let mut i = 1;
                while i < n as usize && i < full {
                    t.data[i] = add_pixels(pal[i], t.data[i - 1]);
                    i += 1;
                }
            }
            _ => {} // subtract green: nothing more
        }
        self.transforms.push(t);
        true
    }

    fn read_code(&mut self, alphabet: i32, tables: &mut Vec<HCode>, lengths: &mut Vec<i32>) -> Option<usize> {
        lengths.clear();
        lengths.resize(alphabet as usize, 0);
        if self.br.read(1) != 0 {
            // A simple code: one or two symbols, written out.
            let n = self.br.read(1) + 1;
            let first_bits = if self.br.read(1) != 0 { 8 } else { 1 };
            let mut s = self.br.read(first_bits) as i32;
            if s >= alphabet {
                return None;
            }
            lengths[s as usize] = 1;
            if n == 2 {
                s = self.br.read(8) as i32;
                if s >= alphabet {
                    return None;
                }
                lengths[s as usize] = 1;
            }
        } else {
            // The code lengths, themselves Huffman coded.
            const ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
            let mut cl = [0i32; 19];
            let num = self.br.read(4) as usize + 4;
            for &o in ORDER.iter().take(num) {
                cl[o] = self.br.read(3) as i32;
            }
            let mut lt = Vec::new();
            let lstart = build_huffman(&mut lt, 7, &cl)?;
            let mut max_symbol = alphabet;
            if self.br.read(1) != 0 {
                let nbits = 2 + 2 * self.br.read(3) as i32;
                max_symbol = 2 + self.br.read(nbits) as i32;
                if max_symbol > alphabet {
                    return None;
                }
            }
            let mut prev = 8;
            let mut s = 0i32;
            while s < alphabet {
                if max_symbol == 0 {
                    break;
                }
                max_symbol -= 1;
                let e = lt[lstart + self.br.peek(7) as usize];
                self.br.skip(e.bits as i32);
                let len = e.value as i32;
                if len < 16 {
                    lengths[s as usize] = len;
                    s += 1;
                    if len != 0 {
                        prev = len;
                    }
                } else {
                    const EXTRA: [i32; 3] = [2, 3, 7];
                    const OFFSET: [i32; 3] = [3, 3, 11];
                    let slot = (len - 16) as usize;
                    let mut repeat = self.br.read(EXTRA[slot]) as i32 + OFFSET[slot];
                    if s + repeat > alphabet {
                        return None;
                    }
                    let v = if len == 16 { prev } else { 0 };
                    while repeat > 0 {
                        lengths[s as usize] = v;
                        s += 1;
                        repeat -= 1;
                    }
                }
            }
        }
        if self.br.eos() {
            return None;
        }
        build_huffman(tables, ROOT_BITS as usize, lengths)
    }

    /// One entropy-coded image: `xsize` comes back narrower if the level-0 image carries a
    /// palette that packs pixels.
    fn stream(&mut self, xsize: &mut i32, ysize: i32, level0: bool, out: &mut Vec<u32>) -> bool {
        if level0 {
            while self.br.read(1) != 0 {
                if !self.read_transform(xsize, ysize) {
                    return false;
                }
            }
        }
        let mut cache_bits = 0;
        if self.br.read(1) != 0 {
            cache_bits = self.br.read(4) as i32;
            if !(1..=MAX_CACHE_BITS).contains(&cache_bits) {
                return false;
            }
        }

        // Which codes code which part of the picture.
        let mut meta_bits = 0;
        let mut meta_w = 0usize;
        let mut meta: Vec<u32> = Vec::new();
        let mut groups = 1usize;
        let mut mapping: Vec<i32> = Vec::new();
        if level0 && self.br.read(1) != 0 {
            meta_bits = self.br.read(3) as i32 + 2;
            meta_w = subsample(*xsize as u32, meta_bits) as usize;
            let mut mw = meta_w as i32;
            if !self.stream(&mut mw, subsample(ysize as u32, meta_bits) as i32, false, &mut meta) {
                return false;
            }
            let mut max_group = 1usize;
            for m in meta.iter_mut() {
                *m = (*m >> 8) & 0xFFFF;
                max_group = max_group.max(*m as usize + 1);
            }
            groups = max_group;
            // A file may name groups it never uses; theirs are read and checked but not
            // kept, so a hostile count costs no memory.
            if max_group > 1000 || max_group > *xsize as usize * ysize as usize {
                mapping = vec![-1; max_group];
                let mut used = 0;
                for m in meta.iter_mut() {
                    let g = &mut mapping[*m as usize];
                    if *g < 0 {
                        *g = used;
                        used += 1;
                    }
                    *m = *g as u32;
                }
                groups = used as usize;
            }
        }
        if self.br.eos() {
            return false;
        }

        let code_count = if mapping.is_empty() { groups } else { mapping.len() };
        let mut hgroups = vec![HGroup::default(); groups];
        let mut tables: Vec<HCode> = Vec::new();
        let mut scratch: Vec<HCode> = Vec::new();
        let mut lengths: Vec<i32> = Vec::new();
        const ALPHABET: [i32; 5] = [NUM_LITERAL + NUM_LENGTH, NUM_LITERAL, NUM_LITERAL, NUM_LITERAL, NUM_DISTANCE];
        for i in 0..code_count {
            let keep = mapping.is_empty() || mapping[i] >= 0;
            let gi = if mapping.is_empty() { i } else { mapping[i].max(0) as usize };
            for (j, &a) in ALPHABET.iter().enumerate() {
                let mut alphabet = a;
                if j == 0 && cache_bits > 0 {
                    alphabet += 1 << cache_bits;
                }
                let at = self.read_code(alphabet, if keep { &mut tables } else { &mut scratch }, &mut lengths);
                let Some(at) = at else { return false };
                if keep {
                    hgroups[gi].tree[j] = at;
                } else {
                    scratch.clear();
                }
            }
        }

        let mut cache = vec![0u32; if cache_bits > 0 { 1 << cache_bits } else { 0 }];
        let cache_shift = 32 - cache_bits;
        let (w, h) = (*xsize as usize, ysize as usize);
        out.clear();
        out.resize(w * h, 0);
        let total = out.len();
        let mut pos = 0usize;
        let (mut col, mut row) = (0usize, 0usize);
        let len_limit = NUM_LITERAL + NUM_LENGTH;
        let cache_limit = len_limit + if cache_bits > 0 { 1 << cache_bits } else { 0 };
        let group_at = |x: usize, y: usize| -> HGroup { if meta_bits == 0 { hgroups[0] } else { hgroups[meta[(y >> meta_bits) * meta_w + (x >> meta_bits)] as usize] } };
        let remember = |cache: &mut Vec<u32>, px: u32| {
            if cache_bits > 0 {
                cache[(px.wrapping_mul(0x1E35A7BD) >> cache_shift) as usize] = px;
            }
        };

        while pos < total {
            let g = group_at(col, row);
            let code = read_symbol(&tables, g.tree[GREEN], &mut self.br);
            if self.br.eos() {
                return false;
            }
            if code < NUM_LITERAL {
                let red = read_symbol(&tables, g.tree[RED], &mut self.br);
                let blue = read_symbol(&tables, g.tree[BLUE], &mut self.br);
                let alpha = read_symbol(&tables, g.tree[ALPHA], &mut self.br);
                if self.br.eos() {
                    return false;
                }
                let px = ((alpha as u32) << 24) | ((red as u32) << 16) | ((code as u32) << 8) | blue as u32;
                out[pos] = px;
                pos += 1;
                remember(&mut cache, px);
                col += 1;
                if col >= w {
                    col = 0;
                    row += 1;
                }
            } else if code < len_limit {
                let length = self.prefix_value(code - NUM_LITERAL) as usize;
                let dist_symbol = read_symbol(&tables, g.tree[DIST], &mut self.br);
                let dist_code = self.prefix_value(dist_symbol);
                let dist = plane_distance(w as i32, dist_code);
                if self.br.eos() {
                    return false;
                }
                if pos < dist || total - pos < length {
                    return false;
                }
                for _ in 0..length {
                    out[pos] = out[pos - dist];
                    remember(&mut cache, out[pos]);
                    pos += 1;
                }
                col += length;
                while col >= w {
                    col -= w;
                    row += 1;
                }
            } else if code < cache_limit {
                let px = cache[(code - len_limit) as usize];
                out[pos] = px;
                pos += 1;
                remember(&mut cache, px);
                col += 1;
                if col >= w {
                    col = 0;
                    row += 1;
                }
            } else {
                return false;
            }
        }
        !self.br.eos()
    }

    /// Lengths and distances share one prefix coding: a symbol, and for the larger ones some
    /// extra bits.
    fn prefix_value(&mut self, symbol: i32) -> i32 {
        if symbol < 4 {
            return symbol + 1;
        }
        let extra = (symbol - 2) >> 1;
        let offset = (2 + (symbol & 1)) << extra;
        offset + self.br.read(extra) as i32 + 1
    }
}

/// The first 120 distance codes name a short 2-D offset rather than a distance along the
/// row.
fn plane_distance(xsize: i32, code: i32) -> usize {
    if code > 120 {
        return (code - 120) as usize;
    }
    let d = CODE_TO_PLANE[(code - 1) as usize] as i32;
    let (yo, xo) = (d >> 4, 8 - (d & 0xF));
    let dist = yo * xsize + xo;
    if dist >= 1 { dist as usize } else { 1 }
}

fn undo(t: &Transform, px: &mut Vec<u32>) {
    let (w, h) = (t.xsize as usize, t.ysize as usize);
    match t.kind {
        // predictor: modes per tile, the first row and column fixed
        0 => {
            let d = px.as_mut_slice();
            let tiles = subsample(w as u32, t.bits) as usize;
            d[0] = add_pixels(d[0], 0xFF000000);
            for x in 1..w {
                d[x] = add_pixels(d[x], d[x - 1]);
            }
            for y in 1..h {
                let r = y * w;
                let modes = (y >> t.bits) * tiles;
                d[r] = add_pixels(d[r], d[r - w]);
                for x in 1..w {
                    let mode = (t.data[modes + (x >> t.bits)] >> 8) & 0xF;
                    d[r + x] = add_pixels(d[r + x], predict(mode, d, r + x, w));
                }
            }
        }
        // cross-colour
        1 => {
            let tiles = subsample(w as u32, t.bits) as usize;
            for y in 0..h {
                let codes = (y >> t.bits) * tiles;
                for x in 0..w {
                    let cc = t.data[codes + (x >> t.bits)];
                    let (g2r, g2b, r2b) = ((cc & 0xff) as u8 as i8, ((cc >> 8) & 0xff) as u8 as i8, ((cc >> 16) & 0xff) as u8 as i8);
                    let argb = px[y * w + x];
                    let green = (argb >> 8) as u8 as i8;
                    let mut red = ((argb >> 16) & 0xff) as i32;
                    let mut blue = (argb & 0xff) as i32;
                    red += color_delta(g2r, green);
                    red &= 0xff;
                    blue += color_delta(g2b, green);
                    blue += color_delta(r2b, red as u8 as i8);
                    blue &= 0xff;
                    px[y * w + x] = (argb & 0xFF00FF00) | ((red as u32) << 16) | blue as u32;
                }
            }
        }
        // subtract green
        2 => {
            for p in px.iter_mut() {
                let green = (*p >> 8) & 0xff;
                let rb = (*p & 0x00FF00FF).wrapping_add((green << 16) | green);
                *p = (*p & 0xFF00FF00) | (rb & 0x00FF00FF);
            }
        }
        // colour indexing, unpacking bundled indices
        _ => {
            let packed_w = subsample(w as u32, t.bits) as usize;
            let mut out = vec![0u32; w * h];
            let bpp = 8 >> t.bits;
            let per = 1usize << t.bits;
            let m = (1u32 << bpp) - 1;
            for y in 0..h {
                let mut src = y * packed_w;
                let mut packed = 0u32;
                for x in 0..w {
                    if x & (per - 1) == 0 {
                        packed = (px[src] >> 8) & 0xff;
                        src += 1;
                    }
                    out[y * w + x] = t.data[(packed & m) as usize];
                    packed >>= bpp;
                }
            }
            *px = out;
        }
    }
}
