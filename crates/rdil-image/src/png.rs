//! PNG (dil_png.cpp): every PNG the specification describes -- grey at 1, 2, 4, 8 or 16
//! bits, a palette at 1 to 8, RGB, grey+alpha and RGBA at 8 or 16, Adam7 interlaced or not,
//! with tRNS. 16-bit samples are rounded to 8, round(v / 257). A file
//! that is not a PNG, or a damaged one, is refused by name rather than half-decoded.

use crate::inflate::inflate;

/// The most a decode may hold at once, as the JPEG decoder's.
const MAX_DECODE_BYTES: u64 = 512 << 20;

fn be32(p: &[u8]) -> u32 {
    u32::from_be_bytes([p[0], p[1], p[2], p[3]])
}

fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Undoes the per-scanline filter over `height` rows of `stride` bytes, each preceded by
/// its filter byte, leaving the rows packed at the front of `base`. In place: row y goes to
/// stride*y from (stride+1)*y+1, so each byte is written no later than it is read, and the
/// row above ends before it. `bpp` is the bytes a whole pixel takes, at least 1.
fn unfilter(base: &mut [u8], stride: usize, height: usize, bpp: usize) -> bool {
    for y in 0..height {
        let filter = base[(stride + 1) * y];
        let src = (stride + 1) * y + 1;
        let row = stride * y;
        // The row is moved into place first; each filter then adds to it in place.
        base.copy_within(src..src + stride, row);
        let has_prev = y > 0;
        let prev = row.wrapping_sub(stride);
        // On the first row there is no row above: Up is None, and Paeth is Sub.
        match filter {
            0 => {}
            1 => {
                for x in bpp..stride {
                    base[row + x] = base[row + x].wrapping_add(base[row + x - bpp]);
                }
            }
            2 => {
                if has_prev {
                    for x in 0..stride {
                        base[row + x] = base[row + x].wrapping_add(base[prev + x]);
                    }
                }
            }
            3 => {
                for x in 0..stride {
                    let a = if x >= bpp { base[row + x - bpp] as i32 } else { 0 };
                    let b = if has_prev { base[prev + x] as i32 } else { 0 };
                    base[row + x] = base[row + x].wrapping_add(((a + b) / 2) as u8);
                }
            }
            4 => {
                if !has_prev {
                    for x in bpp..stride {
                        base[row + x] = base[row + x].wrapping_add(base[row + x - bpp]);
                    }
                    continue;
                }
                for x in 0..bpp.min(stride) {
                    base[row + x] = base[row + x].wrapping_add(base[prev + x]); // paeth(0, b, 0) is b
                }
                for x in bpp..stride {
                    let p = paeth(base[row + x - bpp] as i32, base[prev + x] as i32, base[prev + x - bpp] as i32);
                    base[row + x] = base[row + x].wrapping_add(p as u8);
                }
            }
            _ => return false,
        }
    }
    true
}

/// Adam7's seven passes: where each starts and how far apart its pixels are.
#[derive(Clone, Copy)]
struct Pass {
    x0: i32,
    y0: i32,
    dx: i32,
    dy: i32,
}

const ADAM7: [Pass; 7] = [
    Pass { x0: 0, y0: 0, dx: 8, dy: 8 },
    Pass { x0: 4, y0: 0, dx: 8, dy: 8 },
    Pass { x0: 0, y0: 4, dx: 4, dy: 8 },
    Pass { x0: 2, y0: 0, dx: 4, dy: 4 },
    Pass { x0: 0, y0: 2, dx: 2, dy: 4 },
    Pass { x0: 1, y0: 0, dx: 2, dy: 2 },
    Pass { x0: 0, y0: 1, dx: 1, dy: 2 },
];

/// How a decoded row's samples become RGBA.
struct Format {
    colour: u8,
    depth: u32,
    chans: usize,
    /// tRNS on grey or RGB: the transparent sample values
    key: [i32; 3],
    /// palette: RGBA by index
    lut: Vec<[u8; 4]>,
    entries: usize,
}

impl Format {
    /// Row bytes for `w` pixels.
    fn row_bytes(&self, w: usize) -> usize {
        (w * self.chans * self.depth as usize).div_ceil(8)
    }

    /// Sample `c` of pixel `x`, at the PNG's depth.
    fn sample(&self, row: &[u8], x: usize, c: usize) -> u32 {
        match self.depth {
            8 => row[x * self.chans + c] as u32,
            16 => {
                let s = 2 * (x * self.chans + c);
                ((row[s] as u32) << 8) | row[s + 1] as u32
            }
            d => {
                // 1, 2 or 4 bits, one channel (grey or palette), first pixel in the high bits
                let bit = x * d as usize;
                (row[bit >> 3] as u32 >> (8 - d - (bit & 7) as u32)) & ((1 << d) - 1)
            }
        }
    }

    /// A sample as 8 bits: a short one scaled up to fill them, a 16-bit one rounded to the
    /// nearest (round(v / 257)).
    fn eight(&self, v: u32) -> u8 {
        match self.depth {
            8 => v as u8,
            16 => ((v * 255 + 32767) / 65535) as u8,
            d => (v * 255 / ((1 << d) - 1)) as u8,
        }
    }

    /// Pixel `x` of `row` into `q`; false for a palette index past the palette.
    fn pixel(&self, row: &[u8], x: usize, q: &mut [u8]) -> bool {
        match self.colour {
            0 => {
                let g = self.sample(row, x, 0);
                let e = self.eight(g);
                q[..3].fill(e);
                q[3] = if g as i32 == self.key[0] { 0 } else { 255 };
            }
            2 => {
                let (r, g, b) = (self.sample(row, x, 0), self.sample(row, x, 1), self.sample(row, x, 2));
                q[0] = self.eight(r);
                q[1] = self.eight(g);
                q[2] = self.eight(b);
                q[3] = if r as i32 == self.key[0] && g as i32 == self.key[1] && b as i32 == self.key[2] { 0 } else { 255 };
            }
            3 => {
                let i = self.sample(row, x, 0) as usize;
                if i >= self.entries {
                    return false;
                }
                q[..4].copy_from_slice(&self.lut[i]);
            }
            4 => {
                let g = self.eight(self.sample(row, x, 0));
                q[..3].fill(g);
                q[3] = self.eight(self.sample(row, x, 1));
            }
            _ => {
                // 6
                for (c, o) in q[..4].iter_mut().enumerate() {
                    *o = self.eight(self.sample(row, x, c));
                }
            }
        }
        true
    }
}

/// A decoded picture: 8-bit RGBA, four bytes per pixel, top row first.
#[derive(Debug, Default)]
pub struct Decoded {
    pub rgba: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

/// Decodes a PNG into 8-bit RGBA, or says what was wrong, in words meant for whoever wrote
/// the .dil.
pub fn decode_png(data: &[u8]) -> Result<Decoded, String> {
    let size = data.len();
    if size < 8 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("not a PNG".into());
    }
    let (mut width, mut height, mut bit_depth, mut colour, mut interlace) = (0i32, 0i32, 0u32, 0u8, 0u8);
    let (mut have_header, mut have_end) = (false, false);
    let mut idat = Vec::new();
    let mut palette: &[u8] = &[]; // RGB triples
    let mut palette_a: &[u8] = &[]; // one alpha per palette entry

    let mut at = 8;
    while at + 8 <= size {
        let len = be32(&data[at..]) as usize;
        let ty = &data[at + 4..at + 8];
        // Subtracted rather than added, so a length near 4 GB cannot wrap round.
        if size - at < 12 || len > size - at - 12 {
            return Err("the file ends in the middle of a chunk".into());
        }
        let body = &data[at + 8..at + 8 + len];
        match ty {
            b"IHDR" => {
                if len < 13 {
                    return Err("its header is too short".into());
                }
                width = be32(body) as i32;
                height = be32(&body[4..]) as i32;
                bit_depth = body[8] as u32;
                colour = body[9];
                interlace = body[12];
                have_header = true;
                if width <= 0 || height <= 0 || width > 16384 || height > 16384 {
                    return Err("its size is not one an image can have".into());
                }
                if interlace != 0 && interlace != 1 {
                    return Err("its interlace method is not one PNG has".into());
                }
                if !matches!(colour, 0 | 2 | 3 | 4 | 6) {
                    return Err("its colour type is not one PNG has".into());
                }
                // What PNG allows: grey at 1, 2, 4, 8 or 16 bits, a palette at 1 to 8, and
                // the other three at 8 or 16.
                let depth_ok = match colour {
                    0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(bit_depth, 1 | 2 | 4 | 8),
                    _ => matches!(bit_depth, 8 | 16),
                };
                if !depth_ok {
                    return Err(format!("it is {bit_depth} bits per sample, which its colour type cannot be"));
                }
            }
            b"PLTE" => palette = body,
            b"tRNS" => palette_a = body,
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => {
                have_end = true;
                break;
            }
            _ => {}
        }
        at += 12 + len;
    }

    if !have_header {
        return Err("it has no header chunk".into());
    }
    if idat.is_empty() {
        return Err("it has no image data".into());
    }
    // IEND is mandatory, so its absence means the file was cut short.
    if !have_end {
        return Err("it stops before the end of the file".into());
    }
    // zlib: two header bytes, then the deflate stream.
    if idat.len() < 2 {
        return Err("its image data is too short".into());
    }

    let chans = match colour {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        _ => 4,
    };
    let mut f = Format { colour, depth: bit_depth, chans, key: [-1; 3], lut: Vec::new(), entries: 0 };
    let bpp = (chans * bit_depth as usize).div_ceil(8); // the filters' "byte to the left"

    // What the rows come to is known from the header -- per pass when it is interlaced, a
    // pass with no pixels having no rows at all -- so the stream is given that as room and
    // as its ceiling.
    struct Span {
        w: usize,
        h: usize,
        at: usize,
        p: Pass,
    }
    let mut spans = Vec::new();
    let mut exact = 0usize;
    let passes: &[Pass] = if interlace != 0 { &ADAM7 } else { &[Pass { x0: 0, y0: 0, dx: 1, dy: 1 }] };
    for &p in passes {
        let w = if width > p.x0 { ((width - p.x0 + p.dx - 1) / p.dx) as usize } else { 0 };
        let h = if height > p.y0 { ((height - p.y0 + p.dy - 1) / p.dy) as usize } else { 0 };
        if w == 0 || h == 0 {
            continue;
        }
        spans.push(Span { w, h, at: exact, p });
        exact += (f.row_bytes(w) + 1) * h;
    }

    // What decoding it would hold at once, under the ceiling the JPEG decoder keeps.
    let same = colour == 6 && bit_depth == 8 && interlace == 0;
    let rgba_bytes = width as u64 * height as u64 * 4;
    if exact as u64 + if same { 0 } else { rgba_bytes } > MAX_DECODE_BYTES {
        return Err("it is too large to decode".into());
    }

    let mut raw = Vec::new();
    if inflate(&idat[2..], &mut raw, exact, exact).is_none() || raw.len() < exact {
        return Err("its image data is damaged".into());
    }
    for sp in &spans {
        if !unfilter(&mut raw[sp.at..], f.row_bytes(sp.w), sp.h, bpp) {
            return Err("its rows do not decode".into());
        }
    }

    let pixels = width as usize * height as usize;
    // 8-bit RGBA, not interlaced: the rows are the answer already.
    if same {
        raw.truncate(pixels * 4);
        return Ok(Decoded { rgba: raw, width, height });
    }

    // tRNS on a grey or an RGB picture is not a table but one colour that is transparent:
    // a 16-bit value per channel, compared with the samples at the picture's own depth.
    if colour == 0 && palette_a.len() >= 2 {
        f.key[0] = ((palette_a[0] as i32) << 8) | palette_a[1] as i32;
    } else if colour == 2 && palette_a.len() >= 6 {
        for c in 0..3 {
            f.key[c] = ((palette_a[2 * c] as i32) << 8) | palette_a[2 * c + 1] as i32;
        }
    }
    if colour == 3 {
        f.entries = palette.len() / 3;
        f.lut = (0..256)
            .map(|k| {
                let c = |o: usize| if k < f.entries { palette[k * 3 + o] } else { 0 };
                [c(0), c(1), c(2), palette_a.get(k).copied().unwrap_or(255)] // 255 past what tRNS gives
            })
            .collect();
    }

    let mut out = vec![0u8; pixels * 4];
    for sp in &spans {
        let stride = f.row_bytes(sp.w);
        for y in 0..sp.h {
            let row = &raw[sp.at + stride * y..];
            let oy = sp.p.y0 as usize + y * sp.p.dy as usize;
            for x in 0..sp.w {
                let ox = sp.p.x0 as usize + x * sp.p.dx as usize;
                let q = (oy * width as usize + ox) * 4;
                if !f.pixel(row, x, &mut out[q..q + 4]) {
                    return Err("one of its pixels names a colour its palette does not have".into());
                }
            }
        }
    }
    Ok(Decoded { rgba: out, width, height })
}
