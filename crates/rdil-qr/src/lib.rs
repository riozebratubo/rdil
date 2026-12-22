//! rdil's QR codes (ISO/IEC 18004; DIL's dil/runtime/dil_qr): text in, the matrix of modules
//! out, and that matrix as RGBA for an Image. Byte mode (UTF-8 as it is), versions 1 to 40
//! picked by size, the four error-correction levels, Reed-Solomon over GF(256), and the mask
//! the standard's penalty rules prefer. Encoding only: reading a code is the phone camera
//! app's job.
//!
//! ```
//! use rdil_qr::{QUIET_ZONE, QrLevel, encode_qr};
//! let qr = encode_qr("an app's files?...", QrLevel::Medium).expect("it fits");
//! let (rgba, w, h) = qr.to_rgba(8, QUIET_ZONE); // 8 pixels a module, 4 modules of white around
//! assert_eq!(rgba.len(), w * h * 4);
//! ```
//!
//! The layout follows ISO/IEC 18004:2015; the tables are its Table 9 (error-correction
//! blocks). Pay for use: a crate of its own, linked only by an app that names it.

/// How much of the code may be lost and still read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum QrLevel {
    /// ~7%
    Low,
    /// ~15%
    #[default]
    Medium,
    /// ~25%
    Quartile,
    /// ~30%
    High,
}

const LEVELS: [QrLevel; 4] = [QrLevel::Low, QrLevel::Medium, QrLevel::Quartile, QrLevel::High];

/// The white a reader expects around a code, in modules: [`QrCode::to_rgba`]'s `border`.
pub const QUIET_ZONE: usize = 4;

/// A code: `size` modules a side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrCode {
    /// 1..40
    pub version: usize,
    /// modules a side: 17 + 4 * version
    pub size: usize,
    /// which of the eight masks was chosen
    pub mask: u8,
    /// size * size, row by row, true dark
    pub modules: Vec<bool>,
}

impl QrCode {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }

    /// Black on white, `scale` pixels a module, `border` modules of white around it:
    /// the pixels, their width and their height. Nothing at all for a scale of 0.
    pub fn to_rgba(&self, scale: usize, border: usize) -> (Vec<u8>, usize, usize) {
        let side = (self.size + 2 * border) * scale;
        let mut rgba = vec![255; side * side * 4];
        for y in 0..self.size {
            for x in (0..self.size).filter(|&x| self.dark(x, y)) {
                for py in 0..scale {
                    let at = (((y + border) * scale + py) * side + (x + border) * scale) * 4;
                    for p in rgba[at..at + scale * 4].as_chunks_mut::<4>().0 {
                        p[..3].fill(0);
                    }
                }
            }
        }
        (rgba, side, side)
    }
}

/// Per level and version: the error-correction codewords in each block...
#[rustfmt::skip]
const ECC_PER_BLOCK: [[u8; 41]; 4] = [
    [0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28,
     28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26,
     26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [0, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30,
     28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [0, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28,
     30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
/// ...and how many blocks.
#[rustfmt::skip]
const BLOCKS: [[u8; 41]; 4] = [
    [0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8,
     8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16,
     17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [0, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20,
     23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [0, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25,
     25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

impl QrLevel {
    /// The level's two bits in the format information.
    fn format_bits(self) -> u32 {
        [1, 0, 3, 2][self as usize]
    }

    fn ecc_per_block(self, ver: usize) -> usize {
        ECC_PER_BLOCK[self as usize][ver] as usize
    }

    fn blocks(self, ver: usize) -> usize {
        BLOCKS[self as usize][ver] as usize
    }

    fn data_codewords(self, ver: usize) -> usize {
        raw_modules(ver) / 8 - self.ecc_per_block(ver) * self.blocks(ver)
    }

    /// Whether `len` bytes fit `ver` at this level.
    fn holds(self, ver: usize, len: usize) -> bool {
        4 + count_bits(ver) + len * 8 <= self.data_codewords(ver) * 8
    }
}

/// The length's own bits, in byte mode.
fn count_bits(ver: usize) -> usize {
    if ver <= 9 { 8 } else { 16 }
}

/// Every module that is not a function pattern, as bits.
fn raw_modules(ver: usize) -> usize {
    let mut n = (16 * ver + 128) * ver + 64;
    if ver >= 2 {
        let align = ver / 7 + 2;
        n -= (25 * align - 10) * align - 55;
        if ver >= 7 {
            n -= 36;
        }
    }
    n
}

fn alignment_positions(ver: usize) -> Vec<usize> {
    if ver == 1 {
        return Vec::new();
    }
    let n = ver / 7 + 2;
    let step = if ver == 32 { 26 } else { (ver * 4 + n * 2 + 1) / (n * 2 - 2) * 2 };
    let last = ver * 4 + 10;
    core::iter::once(6).chain((0..n - 1).rev().map(|back| last - back * step)).collect()
}

fn gf_mul(x: u8, y: u8) -> u8 {
    (0..8).rev().fold(0u8, |z, i| {
        let z = (z << 1) ^ ((z >> 7) * 0x1D);
        z ^ (((y >> i) & 1) * x)
    })
}

fn rs_divisor(degree: usize) -> Vec<u8> {
    let mut d = vec![0; degree];
    d[degree - 1] = 1;
    let mut root = 1;
    for _ in 0..degree {
        for j in 0..degree {
            d[j] = gf_mul(d[j], root) ^ d.get(j + 1).copied().unwrap_or(0);
        }
        root = gf_mul(root, 2);
    }
    d
}

fn rs_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut r = vec![0; divisor.len()];
    for b in data {
        let factor = b ^ r[0];
        r.rotate_left(1);
        r[divisor.len() - 1] = 0;
        for (r, d) in r.iter_mut().zip(divisor) {
            *r ^= gf_mul(*d, factor);
        }
    }
    r
}

/// Bits, most significant first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn push(&mut self, v: usize, n: usize) {
        self.0.extend((0..n).rev().map(|i| (v >> i) & 1 != 0));
    }

    fn bytes(&self) -> Vec<u8> {
        self.0.chunks(8).map(|c| c.iter().fold(0, |b, &bit| b << 1 | bit as u8)).collect()
    }
}

#[derive(Clone)]
struct Grid {
    size: usize,
    modules: Vec<bool>,
    /// whether each is a function pattern's
    function: Vec<bool>,
}

impl Grid {
    fn new(size: usize) -> Grid {
        Grid { size, modules: vec![false; size * size], function: vec![false; size * size] }
    }

    fn set_fn(&mut self, x: usize, y: usize, dark: bool) {
        self.modules[y * self.size + x] = dark;
        self.function[y * self.size + x] = true;
    }

    fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }

    /// Rings around a centre, as far as `reach`; those past the edge are left out.
    fn rings(&mut self, cx: usize, cy: usize, reach: isize, dark: impl Fn(usize) -> bool) {
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if let (Some(x), Some(y)) = (cx.checked_add_signed(dx), cy.checked_add_signed(dy))
                    && x < self.size
                    && y < self.size
                {
                    self.set_fn(x, y, dark(dx.unsigned_abs().max(dy.unsigned_abs())));
                }
            }
        }
    }

    fn draw_format(&mut self, level: QrLevel, mask: u8) {
        let data = level.format_bits() << 3 | mask as u32;
        let rem = (0..10).fold(data, |rem, _| (rem << 1) ^ ((rem >> 9) * 0x537));
        let bits = (data << 10 | rem) ^ 0x5412;
        let bit = |i: usize| (bits >> i) & 1 != 0;
        let s = self.size;
        for i in 0..=5 {
            self.set_fn(8, i, bit(i));
        }
        self.set_fn(8, 7, bit(6));
        self.set_fn(8, 8, bit(7));
        self.set_fn(7, 8, bit(8));
        for i in 9..15 {
            self.set_fn(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set_fn(s - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set_fn(8, s - 15 + i, bit(i));
        }
        self.set_fn(8, s - 8, true); // the dark module
    }

    fn draw_functions(&mut self, ver: usize, level: QrLevel) {
        let s = self.size;
        for i in 0..s {
            self.set_fn(6, i, i % 2 == 0);
            self.set_fn(i, 6, i % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (s - 4, 3), (3, s - 4)] {
            self.rings(cx, cy, 4, |d| d != 2 && d != 4);
        }
        let at = alignment_positions(ver);
        let last = at.len().saturating_sub(1);
        for (i, &x) in at.iter().enumerate() {
            for (j, &y) in at.iter().enumerate() {
                if !matches!((i, j), (0, 0)) && (i, j) != (0, last) && (i, j) != (last, 0) {
                    self.rings(x, y, 2, |d| d != 1); // (the finders are in the other three corners)
                }
            }
        }
        self.draw_format(level, 0); // reserved now, written for real once the mask is chosen
        if ver >= 7 {
            let rem = (0..12).fold(ver, |rem, _| (rem << 1) ^ ((rem >> 11) * 0x1F25));
            let bits = ver << 12 | rem;
            for i in 0..18 {
                let dark = (bits >> i) & 1 != 0;
                let (a, b) = (s - 11 + i % 3, i / 3);
                self.set_fn(a, b, dark);
                self.set_fn(b, a, dark);
            }
        }
    }

    fn draw_codewords(&mut self, data: &[u8]) {
        let s = self.size;
        let mut bits = data.iter().flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1 != 0));
        // column pairs from the right, stepping over the vertical timing pattern
        for right in (1..s).rev().step_by(2).map(|r| if r <= 6 { r - 1 } else { r }) {
            let upward = (right + 1) & 2 == 0;
            for vert in 0..s {
                let y = if upward { s - 1 - vert } else { vert };
                for x in [right, right - 1] {
                    let at = y * s + x;
                    if !self.function[at]
                        && let Some(bit) = bits.next()
                    {
                        self.modules[at] = bit;
                    }
                }
            }
        }
    }

    fn apply_mask(&mut self, mask: u8) {
        let s = self.size;
        for y in 0..s {
            for x in 0..s {
                let flip = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                self.modules[y * s + x] ^= flip && !self.function[y * s + x];
            }
        }
    }

    /// The standard's four penalty rules (lower reads better).
    fn penalty(&self) -> usize {
        let s = self.size;
        let mut p = 0;
        // Runs of five or more alike, and finder-like 1:1:3:1:1 with four light modules on a
        // side, along rows and columns.
        let mut line = Vec::with_capacity(s);
        for (pass, a) in [false, true].into_iter().flat_map(|pass| (0..s).map(move |a| (pass, a))) {
            line.clear();
            line.extend((0..s).map(|b| if pass { self.get(a, b) } else { self.get(b, a) }));
            p += line.chunk_by(|a, b| a == b).filter(|run| run.len() >= 5).map(|run| run.len() - 2).sum::<usize>();
            for (b, _) in line.windows(7).enumerate().filter(|(_, w)| *w == [true, false, true, true, true, false, true]) {
                let light = |from: usize, to: usize| line[from..to.min(s)].iter().all(|dark| !dark);
                if light(b.saturating_sub(4), b) || light(b + 7, b + 11) {
                    p += 40;
                }
            }
        }
        // 2x2 blocks alike.
        for y in 0..s - 1 {
            for x in 0..s - 1 {
                let c = self.get(x, y);
                if c == self.get(x + 1, y) && c == self.get(x, y + 1) && c == self.get(x + 1, y + 1) {
                    p += 3;
                }
            }
        }
        // Dark modules far from half.
        let dark = self.modules.iter().filter(|&&dark| dark).count();
        let total = s * s;
        p + ((dark * 20).abs_diff(total * 10).div_ceil(total) - 1) * 10
    }
}

/// The smallest version that holds `text` at `level` (raised to a better level while it
/// still fits in that version). None when it is longer than version 40 holds (2953 bytes at
/// Low).
pub fn encode_qr(text: &str, level: QrLevel) -> Option<QrCode> {
    let len = text.len();
    let ver = (1..=40).find(|&v| level.holds(v, len))?;
    // a better level while it still fits this version
    let level = LEVELS.into_iter().filter(|&l| l > level && l.holds(ver, len)).max().unwrap_or(level);

    // The bit stream: byte mode, the count, the bytes, a terminator, padding.
    let capacity = level.data_codewords(ver);
    let mut bits = Bits::default();
    bits.push(4, 4);
    bits.push(len, count_bits(ver));
    for b in text.bytes() {
        bits.push(b as usize, 8);
    }
    bits.push(0, (capacity * 8 - bits.0.len()).min(4));
    bits.push(0, bits.0.len().next_multiple_of(8) - bits.0.len());
    let mut data = bits.bytes();
    let pad = capacity - data.len();
    data.extend([0xEC, 0x11].into_iter().cycle().take(pad));

    // Split into blocks, each with its error correction, then interleaved: the data's
    // columns (the short blocks have one less), then the correction's.
    let (nblocks, ecc_len, raw) = (level.blocks(ver), level.ecc_per_block(ver), raw_modules(ver) / 8);
    let nshort = nblocks - raw % nblocks;
    let short_data = raw / nblocks - ecc_len;
    let divisor = rs_divisor(ecc_len);
    let mut rest = &data[..];
    let blocks: Vec<(&[u8], Vec<u8>)> = (0..nblocks)
        .map(|i| {
            let (block, after) = rest.split_at(short_data + (i >= nshort) as usize);
            rest = after;
            (block, rs_remainder(block, &divisor))
        })
        .collect();
    let mut all = Vec::with_capacity(raw);
    for i in 0..=short_data {
        all.extend(blocks.iter().filter_map(|b| b.0.get(i)));
    }
    for i in 0..ecc_len {
        all.extend(blocks.iter().map(|b| b.1[i]));
    }

    let size = 17 + 4 * ver;
    let mut grid = Grid::new(size);
    grid.draw_functions(ver, level);
    grid.draw_codewords(&all);
    let masked = |mask: u8| {
        let mut g = grid.clone();
        g.apply_mask(mask);
        g.draw_format(level, mask);
        g
    };
    let mask = (0..8).min_by_key(|&m| masked(m).penalty())?;
    Some(QrCode { version: ver, size, mask, modules: masked(mask).modules })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FNV as DIL's test has it, its own offset basis included.
    fn fnv(q: &QrCode) -> u64 {
        q.modules.iter().fold(1469598103934665603, |h, &m| (h ^ m as u64).wrapping_mul(1099511628211))
    }

    /// DIL's tests/media-encode/encode-test.cpp: matrices pinned to ones zxing-cpp read back
    /// as the text, at each level and across versions with and without the version block.
    #[test]
    fn dils_matrices() {
        let link = "sample://pair?h=192.168.0.10,10.0.0.5&p=47800&id=0123456789abcdef01234567&c=123456&n=LAPTOP";
        let long = "x".repeat(400) + "end";
        for (text, level, version, hash) in [
            ("HELLO", QrLevel::Low, 1, 0x0905b5a7d92a4de9), // raised to High: it still fits version 1
            (link, QrLevel::Low, 5, 0x28efca769a5006e1),
            (link, QrLevel::Medium, 6, 0x5c0fbbea6ff75550),
            (link, QrLevel::Quartile, 8, 0x05de5dcdfe4ab283),
            (link, QrLevel::High, 9, 0x606a198166b306ac),
            (&long, QrLevel::Medium, 15, 0xdfe3e6116364aa85),
        ] {
            let q = encode_qr(text, level).expect("it fits");
            assert_eq!((q.version, q.size), (version, 17 + 4 * version));
            assert_eq!(fnv(&q), hash, "version {version}");
        }
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        assert_eq!(encode_qr(&"q".repeat(1500), QrLevel::High), None);
        assert_eq!(encode_qr(&"q".repeat(2953), QrLevel::Low).map(|q| q.version), Some(40));
        assert_eq!(encode_qr(&"q".repeat(2954), QrLevel::Low), None);
        assert!(encode_qr("", QrLevel::Low).is_some());
    }

    /// Every version at every level: all its codewords have a place, and nothing is left.
    #[test]
    fn every_version_is_filled() {
        for ver in 1..=40 {
            let mut g = Grid::new(17 + 4 * ver);
            g.draw_functions(ver, QrLevel::Low);
            assert_eq!(g.function.iter().filter(|&&f| !f).count(), raw_modules(ver), "version {ver}");
            for level in LEVELS {
                let len = level.data_codewords(ver) - if ver <= 9 { 2 } else { 3 };
                assert_eq!(encode_qr(&"z".repeat(len), level).expect("it fits").version, ver);
            }
        }
    }

    #[test]
    fn pixels() {
        let (rgba, w, h) = encode_qr("HELLO", QrLevel::Medium).expect("it fits").to_rgba(3, QUIET_ZONE);
        assert_eq!((w, h, rgba.len()), ((21 + 8) * 3, (21 + 8) * 3, 87 * 87 * 4));
        assert_eq!(rgba[..4], [255; 4], "the quiet zone is white");
        assert_eq!(rgba[(4 * 3 * w + 4 * 3) * 4..][..4], [0, 0, 0, 255], "the finder's corner is dark");
        assert_eq!(encode_qr("HELLO", QrLevel::Medium).expect("it fits").to_rgba(0, QUIET_ZONE), (Vec::new(), 0, 0));
    }
}
