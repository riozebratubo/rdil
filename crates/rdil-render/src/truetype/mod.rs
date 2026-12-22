//! stb_truetype 1.26 re-written in Rust (DECISIONS.md D16): the parts DIL's dil_font.cpp
//! uses -- font collections, the cmap, metrics, kerning (kern and GPOS), glyph outlines
//! (TrueType and CFF), the v2 anti-aliasing rasteriser with the prefilter, and SDF glyphs.
//!
//! The algorithms are stb's, statement for statement and in the same float order, so the
//! bitmaps are DIL's byte for byte (`tools/font-parity`). What differs is safety: stb reads
//! the file through raw pointers, and a read outside it is undefined; here every read is
//! checked, and one outside the file gives 0. A float-to-int conversion is the x86 one
//! (cvttss2si: out of range or NaN gives i32::MIN), as MSVC's DIL does it.

mod raster;
mod sdf;
mod shape;

pub use raster::{Bitmap, flatten_curves, rasterize};
pub use sdf::get_glyph_sdf;

/// A point of a glyph's outline: stb_vertex.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vertex {
    pub x: i16,
    pub y: i16,
    pub cx: i16,
    pub cy: i16,
    pub cx1: i16,
    pub cy1: i16,
    pub kind: u8,
}

pub const VMOVE: u8 = 1;
pub const VLINE: u8 = 2;
pub const VCURVE: u8 = 3;
pub const VCUBIC: u8 = 4;

pub const PLATFORM_ID_UNICODE: i32 = 0;
pub const PLATFORM_ID_MAC: i32 = 1;
pub const PLATFORM_ID_MICROSOFT: i32 = 3;
pub const MS_EID_UNICODE_BMP: i32 = 1;
pub const MS_EID_UNICODE_FULL: i32 = 10;
pub const MAC_EID_ROMAN: i32 = 0;
pub const MS_LANG_ENGLISH: i32 = 0x0409;
pub const MAC_LANG_ENGLISH: i32 = 0;

/// `(int) f` as x86's cvttss2si does it: toward zero, i32::MIN when out of range or NaN.
#[inline]
pub(crate) fn f2i(f: f32) -> i32 {
    if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 { i32::MIN } else { f as i32 }
}

/// `(int) d`, the same for a double.
#[inline]
pub(crate) fn d2i(d: f64) -> i32 {
    if d.is_nan() || d >= 2147483648.0 || d < -2147483648.0 { i32::MIN } else { d as i32 }
}

/// STBTT_ifloor / STBTT_iceil: `(int) floor((double) x)`.
#[inline]
pub(crate) fn ifloor(x: f32) -> i32 {
    d2i((x as f64).floor())
}
#[inline]
pub(crate) fn iceil(x: f32) -> i32 {
    d2i((x as f64).ceil())
}

// ---- reading the file: out of range reads 0 ----

#[inline]
pub(crate) fn byte(d: &[u8], at: i64) -> u8 {
    if at < 0 { 0 } else { d.get(at as usize).copied().unwrap_or(0) }
}
#[inline]
pub(crate) fn ushort(d: &[u8], at: i64) -> u16 {
    ((byte(d, at) as u16) << 8) | byte(d, at + 1) as u16
}
#[inline]
pub(crate) fn short(d: &[u8], at: i64) -> i16 {
    ushort(d, at) as i16
}
#[inline]
pub(crate) fn ulong(d: &[u8], at: i64) -> u32 {
    ((byte(d, at) as u32) << 24) | ((byte(d, at + 1) as u32) << 16) | ((byte(d, at + 2) as u32) << 8) | byte(d, at + 3) as u32
}
#[inline]
fn tag(d: &[u8], at: i64, t: &[u8; 4]) -> bool {
    (0..4).all(|k| byte(d, at + k as i64) == t[k])
}

/// A window of the file being read (stbtt__buf): `off` is where it starts in the file;
/// `size` may run past the file's end (stb's CFF is 512 MB), reads there give 0.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Buf {
    /// None: stb's NULL buffer
    off: Option<i64>,
    pub size: i32,
    pub cursor: i32,
}

impl Buf {
    fn new(off: Option<i64>, size: i64) -> Buf {
        Buf { off, size: size as i32, cursor: 0 }
    }
    fn empty() -> Buf {
        Buf::new(None, 0)
    }
    fn at(&self, d: &[u8], i: i32) -> u8 {
        self.off.map_or(0, |o| byte(d, o + i as i64))
    }
    fn get8(&mut self, d: &[u8]) -> u8 {
        if self.cursor >= self.size {
            return 0;
        }
        let v = self.at(d, self.cursor);
        self.cursor += 1;
        v
    }
    fn peek8(&self, d: &[u8]) -> u8 {
        if self.cursor >= self.size { 0 } else { self.at(d, self.cursor) }
    }
    fn seek(&mut self, o: i32) {
        self.cursor = if o > self.size || o < 0 { self.size } else { o };
    }
    fn skip(&mut self, o: i32) {
        self.seek(self.cursor.wrapping_add(o));
    }
    fn get(&mut self, d: &[u8], n: i32) -> u32 {
        let mut v: u32 = 0;
        for _ in 0..n {
            v = (v << 8) | self.get8(d) as u32;
        }
        v
    }
    fn get16(&mut self, d: &[u8]) -> u32 {
        self.get(d, 2)
    }
    fn get32(&mut self, d: &[u8]) -> u32 {
        self.get(d, 4)
    }
    fn range(&self, o: i32, s: i32) -> Buf {
        if o < 0 || s < 0 || o > self.size || s > self.size - o {
            return Buf::empty();
        }
        Buf { off: Some(self.off.unwrap_or(0) + o as i64), size: s, cursor: 0 }
    }
    fn cff_get_index(&mut self, d: &[u8]) -> Buf {
        let start = self.cursor;
        let count = self.get16(d) as i32;
        if count != 0 {
            let offsize = self.get8(d) as i32;
            self.skip(offsize.wrapping_mul(count));
            let last = self.get(d, offsize) as i32;
            self.skip(last.wrapping_sub(1));
        }
        self.range(start, self.cursor - start)
    }
    fn cff_int(&mut self, d: &[u8]) -> u32 {
        let b0 = self.get8(d) as i32;
        if (32..=246).contains(&b0) {
            (b0 - 139) as u32
        } else if (247..=250).contains(&b0) {
            ((b0 - 247) * 256 + self.get8(d) as i32 + 108) as u32
        } else if (251..=254).contains(&b0) {
            (-(b0 - 251) * 256 - self.get8(d) as i32 - 108) as u32
        } else if b0 == 28 {
            self.get16(d)
        } else if b0 == 29 {
            self.get32(d)
        } else {
            0
        }
    }
    fn cff_skip_operand(&mut self, d: &[u8]) {
        let b0 = self.peek8(d);
        if b0 == 30 {
            self.skip(1);
            while self.cursor < self.size {
                let v = self.get8(d);
                if (v & 0xF) == 0xF || (v >> 4) == 0xF {
                    break;
                }
            }
        } else {
            self.cff_int(d);
        }
    }
    fn dict_get(&mut self, d: &[u8], key: i32) -> Buf {
        self.seek(0);
        while self.cursor < self.size {
            let start = self.cursor;
            while self.peek8(d) >= 28 {
                self.cff_skip_operand(d);
            }
            let end = self.cursor;
            let mut op = self.get8(d) as i32;
            if op == 12 {
                op = self.get8(d) as i32 | 0x100;
            }
            if op == key {
                return self.range(start, end - start);
            }
        }
        self.range(0, 0)
    }
    fn dict_get_ints(&mut self, d: &[u8], key: i32, out: &mut [u32]) {
        let mut operands = self.dict_get(d, key);
        let mut i = 0;
        while i < out.len() && operands.cursor < operands.size {
            out[i] = operands.cff_int(d);
            i += 1;
        }
    }
    fn cff_index_count(&mut self, d: &[u8]) -> i32 {
        self.seek(0);
        self.get16(d) as i32
    }
    fn cff_index_get(mut self, d: &[u8], i: i32) -> Buf {
        self.seek(0);
        let count = self.get16(d) as i32;
        let offsize = self.get8(d) as i32;
        self.skip(i.wrapping_mul(offsize));
        let start = self.get(d, offsize) as i32;
        let end = self.get(d, offsize) as i32;
        self.range(2 + (count + 1).wrapping_mul(offsize) + start, end.wrapping_sub(start))
    }
}

fn isfont(d: &[u8]) -> bool {
    tag(d, 0, b"1\0\0\0") || tag(d, 0, b"typ1") || tag(d, 0, b"OTTO") || tag(d, 0, b"\0\x01\0\0") || tag(d, 0, b"true")
}

/// The offset of a table of the font at `fontstart`, or 0.
pub fn find_table(d: &[u8], fontstart: u32, t: &[u8; 4]) -> u32 {
    let num_tables = ushort(d, fontstart as i64 + 4) as i32;
    let tabledir = fontstart.wrapping_add(12);
    for i in 0..num_tables {
        let loc = tabledir.wrapping_add(16 * i as u32) as i64;
        if tag(d, loc, t) {
            return ulong(d, loc + 8);
        }
    }
    0
}

/// stbtt_GetFontOffsetForIndex: where font `index` of a file or collection starts, or -1.
pub fn get_font_offset_for_index(d: &[u8], index: i32) -> i32 {
    if isfont(d) {
        return if index == 0 { 0 } else { -1 };
    }
    if tag(d, 0, b"ttcf") && (ulong(d, 4) == 0x0001_0000 || ulong(d, 4) == 0x0002_0000) {
        let n = ulong(d, 8) as i32;
        if index >= n {
            return -1;
        }
        return ulong(d, 12 + index as i64 * 4) as i32;
    }
    -1
}

/// stbtt_GetNumberOfFonts.
pub fn get_number_of_fonts(d: &[u8]) -> i32 {
    if isfont(d) {
        return 1;
    }
    if tag(d, 0, b"ttcf") && (ulong(d, 4) == 0x0001_0000 || ulong(d, 4) == 0x0002_0000) {
        return ulong(d, 8) as i32;
    }
    0
}

/// One font of a file: stbtt_fontinfo.
#[derive(Clone, Debug)]
pub struct FontInfo<'a> {
    pub data: &'a [u8],
    pub fontstart: i32,
    pub num_glyphs: i32,
    pub loca: u32,
    pub head: u32,
    pub glyf: u32,
    pub hhea: u32,
    pub hmtx: u32,
    pub kern: u32,
    pub gpos: u32,
    pub svg: i32,
    pub index_map: u32,
    pub index_to_loc_format: i32,
    pub(crate) cff: Buf,
    pub(crate) charstrings: Buf,
    pub(crate) gsubrs: Buf,
    pub(crate) subrs: Buf,
    pub(crate) fontdicts: Buf,
    pub(crate) fdselect: Buf,
}

fn get_subrs(d: &[u8], mut cff: Buf, mut fontdict: Buf) -> Buf {
    let mut subrsoff = [0u32];
    let mut private_loc = [0u32; 2];
    fontdict.dict_get_ints(d, 18, &mut private_loc);
    if private_loc[1] == 0 || private_loc[0] == 0 {
        return Buf::empty();
    }
    let mut pdict = cff.range(private_loc[1] as i32, private_loc[0] as i32);
    pdict.dict_get_ints(d, 19, &mut subrsoff);
    if subrsoff[0] == 0 {
        return Buf::empty();
    }
    cff.seek(private_loc[1].wrapping_add(subrsoff[0]) as i32);
    cff.cff_get_index(d)
}

impl<'a> FontInfo<'a> {
    /// stbtt_InitFont: None where stb returns 0.
    pub fn new(data: &'a [u8], fontstart: i32) -> Option<FontInfo<'a>> {
        let d = data;
        let fs = fontstart as u32;
        let cmap = find_table(d, fs, b"cmap");
        let mut info = FontInfo {
            data,
            fontstart,
            num_glyphs: 0,
            loca: find_table(d, fs, b"loca"),
            head: find_table(d, fs, b"head"),
            glyf: find_table(d, fs, b"glyf"),
            hhea: find_table(d, fs, b"hhea"),
            hmtx: find_table(d, fs, b"hmtx"),
            kern: find_table(d, fs, b"kern"),
            gpos: find_table(d, fs, b"GPOS"),
            svg: -1,
            index_map: 0,
            index_to_loc_format: 0,
            cff: Buf::empty(),
            charstrings: Buf::empty(),
            gsubrs: Buf::empty(),
            subrs: Buf::empty(),
            fontdicts: Buf::empty(),
            fdselect: Buf::empty(),
        };
        if cmap == 0 || info.head == 0 || info.hhea == 0 || info.hmtx == 0 {
            return None;
        }
        if info.glyf != 0 {
            if info.loca == 0 {
                return None;
            }
        } else {
            // CFF / Type 2 fonts (OTF)
            let (mut cstype, mut charstrings, mut fdarrayoff, mut fdselectoff) = ([2u32], [0u32], [0u32], [0u32]);
            let cff = find_table(d, fs, b"CFF ");
            if cff == 0 {
                return None;
            }
            info.cff = Buf::new(Some(cff as i64), 512 * 1024 * 1024);
            let mut b = info.cff;
            // the header
            b.skip(2);
            let hdr = b.get8(d) as i32;
            b.seek(hdr);
            b.cff_get_index(d); // name INDEX
            let topdictidx = b.cff_get_index(d);
            let mut topdict = topdictidx.cff_index_get(d, 0);
            b.cff_get_index(d); // string INDEX
            info.gsubrs = b.cff_get_index(d);
            topdict.dict_get_ints(d, 17, &mut charstrings);
            topdict.dict_get_ints(d, 0x100 | 6, &mut cstype);
            topdict.dict_get_ints(d, 0x100 | 36, &mut fdarrayoff);
            topdict.dict_get_ints(d, 0x100 | 37, &mut fdselectoff);
            info.subrs = get_subrs(d, b, topdict);
            // only Type 2 charstrings
            if cstype[0] != 2 || charstrings[0] == 0 {
                return None;
            }
            if fdarrayoff[0] != 0 {
                // a CID font
                if fdselectoff[0] == 0 {
                    return None;
                }
                b.seek(fdarrayoff[0] as i32);
                info.fontdicts = b.cff_get_index(d);
                info.fdselect = b.range(fdselectoff[0] as i32, b.size.wrapping_sub(fdselectoff[0] as i32));
            }
            b.seek(charstrings[0] as i32);
            info.charstrings = b.cff_get_index(d);
        }
        let t = find_table(d, fs, b"maxp");
        info.num_glyphs = if t != 0 { ushort(d, t as i64 + 4) as i32 } else { 0xffff };
        // the first cmap encoding we understand, found now
        let num_tables = ushort(d, cmap as i64 + 2) as i32;
        for i in 0..num_tables {
            let rec = cmap as i64 + 4 + 8 * i as i64;
            match ushort(d, rec) as i32 {
                PLATFORM_ID_MICROSOFT => {
                    let e = ushort(d, rec + 2) as i32;
                    if e == MS_EID_UNICODE_BMP || e == MS_EID_UNICODE_FULL {
                        info.index_map = cmap.wrapping_add(ulong(d, rec + 4));
                    }
                }
                PLATFORM_ID_UNICODE => info.index_map = cmap.wrapping_add(ulong(d, rec + 4)),
                _ => {}
            }
        }
        if info.index_map == 0 {
            return None;
        }
        info.index_to_loc_format = ushort(d, info.head as i64 + 50) as i32;
        Some(info)
    }

    /// The CFF table's window size: 0 for a TrueType (glyf) font.
    pub fn cff_size(&self) -> i32 {
        self.cff.size
    }

    /// stbtt_FindGlyphIndex: 0 when the font has no glyph for the code point.
    pub fn find_glyph_index(&self, cp: i32) -> i32 {
        let d = self.data;
        let im = self.index_map as i64;
        let format = ushort(d, im);
        match format {
            0 => {
                let bytes = ushort(d, im + 2) as i32;
                if cp < bytes - 6 { byte(d, im + 6 + cp as i64) as i32 } else { 0 }
            }
            6 => {
                let first = ushort(d, im + 6) as u32;
                let count = ushort(d, im + 8) as u32;
                if (cp as u32) >= first && (cp as u32) < first.wrapping_add(count) { ushort(d, im + 10 + (cp as u32).wrapping_sub(first) as i64 * 2) as i32 } else { 0 }
            }
            4 => {
                let segcount = (ushort(d, im + 6) >> 1) as i64;
                let mut search_range = ushort(d, im + 8) >> 1;
                let mut entry_selector = ushort(d, im + 10);
                let range_shift = (ushort(d, im + 12) >> 1) as i64;
                let end_count = im + 14;
                let mut search = end_count;
                if cp > 0xffff {
                    return 0;
                }
                if cp >= ushort(d, search + range_shift * 2) as i32 {
                    search += range_shift * 2;
                }
                search -= 2;
                while entry_selector != 0 {
                    search_range >>= 1;
                    let end = ushort(d, search + search_range as i64 * 2) as i32;
                    if cp > end {
                        search += search_range as i64 * 2;
                    }
                    entry_selector -= 1;
                }
                search += 2;
                let item = (((search - end_count) as u32) >> 1) as u16 as i64;
                let start = ushort(d, im + 14 + segcount * 2 + 2 + 2 * item) as i32;
                let last = ushort(d, end_count + 2 * item) as i32;
                if cp < start || cp > last {
                    return 0;
                }
                let offset = ushort(d, im + 14 + segcount * 6 + 2 + 2 * item) as i64;
                if offset == 0 {
                    return (cp + short(d, im + 14 + segcount * 4 + 2 + 2 * item) as i32) as u16 as i32;
                }
                ushort(d, offset + (cp - start) as i64 * 2 + im + 14 + segcount * 6 + 2 + 2 * item) as i32
            }
            12 | 13 => {
                let ngroups = ulong(d, im + 12);
                let (mut low, mut high) = (0i32, ngroups as i32);
                while low < high {
                    let mid = low + ((high - low) >> 1);
                    let at = im + 16 + mid as i64 * 12;
                    let start_char = ulong(d, at);
                    let end_char = ulong(d, at + 4);
                    if (cp as u32) < start_char {
                        high = mid;
                    } else if (cp as u32) > end_char {
                        low = mid + 1;
                    } else {
                        let start_glyph = ulong(d, at + 8);
                        return if format == 12 { start_glyph.wrapping_add(cp as u32).wrapping_sub(start_char) as i32 } else { start_glyph as i32 };
                    }
                }
                0
            }
            _ => 0,
        }
    }

    /// stbtt__GetGlyfOffset: where a TrueType glyph's data starts, or -1 (none, or empty).
    pub(crate) fn glyf_offset(&self, glyph: i32) -> i32 {
        if glyph >= self.num_glyphs || self.index_to_loc_format >= 2 {
            return -1;
        }
        let d = self.data;
        let loca = self.loca as i64;
        let (g1, g2) = if self.index_to_loc_format == 0 {
            (self.glyf.wrapping_add(ushort(d, loca + glyph as i64 * 2) as u32 * 2), self.glyf.wrapping_add(ushort(d, loca + glyph as i64 * 2 + 2) as u32 * 2))
        } else {
            (self.glyf.wrapping_add(ulong(d, loca + glyph as i64 * 4)), self.glyf.wrapping_add(ulong(d, loca + glyph as i64 * 4 + 4)))
        };
        if g1 == g2 { -1 } else { g1 as i32 }
    }

    /// stbtt_GetGlyphBox: the glyph's box in font units, or None (stb's 0).
    pub fn glyph_box(&self, glyph: i32) -> Option<(i32, i32, i32, i32)> {
        if self.cff.size != 0 {
            let (_, b) = self.glyph_info_t2(glyph);
            return Some(b);
        }
        let g = self.glyf_offset(glyph);
        if g < 0 {
            return None;
        }
        let (d, g) = (self.data, g as i64);
        Some((short(d, g + 2) as i32, short(d, g + 4) as i32, short(d, g + 6) as i32, short(d, g + 8) as i32))
    }

    /// stbtt_IsGlyphEmpty.
    pub fn is_glyph_empty(&self, glyph: i32) -> bool {
        if self.cff.size != 0 {
            return self.glyph_info_t2(glyph).0 == 0;
        }
        let g = self.glyf_offset(glyph);
        g < 0 || short(self.data, g as i64) == 0
    }

    /// stbtt_GetGlyphHMetrics: (advance width, left side bearing) in font units.
    pub fn glyph_h_metrics(&self, glyph: i32) -> (i32, i32) {
        let d = self.data;
        let n = ushort(d, self.hhea as i64 + 34) as i32;
        let hmtx = self.hmtx as i64;
        if glyph < n { (short(d, hmtx + 4 * glyph as i64) as i32, short(d, hmtx + 4 * glyph as i64 + 2) as i32) } else { (short(d, hmtx + 4 * (n as i64 - 1)) as i32, short(d, hmtx + 4 * n as i64 + 2 * (glyph - n) as i64) as i32) }
    }

    /// stbtt_GetFontVMetrics: (ascent, descent, line gap) in font units.
    pub fn font_v_metrics(&self) -> (i32, i32, i32) {
        let (d, h) = (self.data, self.hhea as i64);
        (short(d, h + 4) as i32, short(d, h + 6) as i32, short(d, h + 8) as i32)
    }

    /// stbtt_GetFontBoundingBox.
    pub fn font_bounding_box(&self) -> (i32, i32, i32, i32) {
        let (d, h) = (self.data, self.head as i64);
        (short(d, h + 36) as i32, short(d, h + 38) as i32, short(d, h + 40) as i32, short(d, h + 42) as i32)
    }

    /// stbtt_ScaleForPixelHeight.
    pub fn scale_for_pixel_height(&self, height: f32) -> f32 {
        let (d, h) = (self.data, self.hhea as i64);
        let fheight = short(d, h + 4) as i32 - short(d, h + 6) as i32;
        height / fheight as f32
    }

    /// stbtt_ScaleForMappingEmToPixels.
    pub fn scale_for_mapping_em_to_pixels(&self, pixels: f32) -> f32 {
        let units_per_em = ushort(self.data, self.head as i64 + 18) as i32;
        pixels / units_per_em as f32
    }

    /// The units per em (head), as the scale above reads it.
    pub fn units_per_em(&self) -> i32 {
        ushort(self.data, self.head as i64 + 18) as i32
    }

    /// stbtt_GetGlyphBitmapBoxSubpixel: the pixels a glyph touches at a scale and shift.
    pub fn glyph_bitmap_box_subpixel(&self, glyph: i32, scale_x: f32, scale_y: f32, shift_x: f32, shift_y: f32) -> (i32, i32, i32, i32) {
        match self.glyph_box(glyph) {
            None => (0, 0, 0, 0),
            Some((x0, y0, x1, y1)) => (ifloor(x0 as f32 * scale_x + shift_x), ifloor(-y1 as f32 * scale_y + shift_y), iceil(x1 as f32 * scale_x + shift_x), iceil(-y0 as f32 * scale_y + shift_y)),
        }
    }

    /// stbtt_GetFontNameString: the bytes of a name record, or None.
    pub fn font_name_string(&self, platform_id: i32, encoding_id: i32, language_id: i32, name_id: i32) -> Option<&'a [u8]> {
        let fc = self.data;
        let offset = self.fontstart as u32;
        let nm = find_table(fc, offset, b"name") as i64;
        if nm == 0 {
            return None;
        }
        let count = ushort(fc, nm + 2) as i32;
        let string_offset = nm + ushort(fc, nm + 4) as i64;
        for i in 0..count {
            let loc = nm + 6 + 12 * i as i64;
            if platform_id == ushort(fc, loc) as i32 && encoding_id == ushort(fc, loc + 2) as i32 && language_id == ushort(fc, loc + 4) as i32 && name_id == ushort(fc, loc + 6) as i32 {
                let len = ushort(fc, loc + 8) as usize;
                let at = (string_offset + ushort(fc, loc + 10) as i64) as usize;
                return Some(fc.get(at..at + len).unwrap_or(&[]));
            }
        }
        None
    }

    // ---- kerning ----

    /// stbtt__GetGlyphKernInfoAdvance: the old kern table's pair, in font units.
    pub fn glyph_kern_info_advance(&self, glyph1: i32, glyph2: i32) -> i32 {
        if self.kern == 0 {
            return 0;
        }
        let (d, k) = (self.data, self.kern as i64);
        if ushort(d, k + 2) < 1 || ushort(d, k + 8) != 1 {
            return 0;
        }
        let mut l = 0i32;
        let mut r = ushort(d, k + 10) as i32 - 1;
        let needle = ((glyph1 as u32) << 16) | glyph2 as u32;
        while l <= r {
            let m = (l + r) >> 1;
            let straw = ulong(d, k + 18 + m as i64 * 6);
            if needle < straw {
                r = m - 1;
            } else if needle > straw {
                l = m + 1;
            } else {
                return short(d, k + 22 + m as i64 * 6) as i32;
            }
        }
        0
    }

    /// stbtt__GetGlyphGPOSInfoAdvance: GPOS's pair adjustment (formats 1 and 2, x advance
    /// only), in font units.
    pub fn glyph_gpos_info_advance(&self, glyph1: i32, glyph2: i32) -> i32 {
        if self.gpos == 0 {
            return 0;
        }
        let d = self.data;
        let data = self.gpos as i64;
        if ushort(d, data) != 1 || ushort(d, data + 2) != 0 {
            return 0;
        }
        let lookup_list = data + ushort(d, data + 8) as i64;
        let lookup_count = ushort(d, lookup_list) as i32;
        for i in 0..lookup_count {
            let lookup_table = lookup_list + ushort(d, lookup_list + 2 + 2 * i as i64) as i64;
            let lookup_type = ushort(d, lookup_table);
            let sub_table_count = ushort(d, lookup_table + 4) as i32;
            let sub_table_offsets = lookup_table + 6;
            if lookup_type != 2 {
                continue;
            }
            for sti in 0..sub_table_count {
                let table = lookup_table + ushort(d, sub_table_offsets + 2 * sti as i64) as i64;
                let pos_format = ushort(d, table);
                let coverage_offset = ushort(d, table + 2) as i64;
                let coverage_index = coverage_index(d, table + coverage_offset, glyph1);
                if coverage_index == -1 {
                    continue;
                }
                match pos_format {
                    1 => {
                        let vf1 = ushort(d, table + 4);
                        let vf2 = ushort(d, table + 6);
                        if vf1 == 4 && vf2 == 0 {
                            let pair_set_count = ushort(d, table + 8) as i32;
                            let pair_pos_offset = ushort(d, table + 10 + 2 * coverage_index as i64) as i64;
                            let pair_value_table = table + pair_pos_offset;
                            let pair_value_count = ushort(d, pair_value_table) as i32;
                            let pair_value_array = pair_value_table + 2;
                            if coverage_index >= pair_set_count {
                                return 0;
                            }
                            let needle = glyph2;
                            let (mut l, mut r) = (0i32, pair_value_count - 1);
                            while l <= r {
                                let m = (l + r) >> 1;
                                let pair_value = pair_value_array + 4 * m as i64;
                                let straw = ushort(d, pair_value) as i32;
                                if needle < straw {
                                    r = m - 1;
                                } else if needle > straw {
                                    l = m + 1;
                                } else {
                                    return short(d, pair_value + 2) as i32;
                                }
                            }
                        } else {
                            return 0;
                        }
                    }
                    2 => {
                        let vf1 = ushort(d, table + 4);
                        let vf2 = ushort(d, table + 6);
                        if vf1 == 4 && vf2 == 0 {
                            let cd1 = ushort(d, table + 8) as i64;
                            let cd2 = ushort(d, table + 10) as i64;
                            let c1 = glyph_class(d, table + cd1, glyph1);
                            let c2 = glyph_class(d, table + cd2, glyph2);
                            let class1_count = ushort(d, table + 12) as i32;
                            let class2_count = ushort(d, table + 14) as i32;
                            if c1 < 0 || c1 >= class1_count || c2 < 0 || c2 >= class2_count {
                                return 0;
                            }
                            let class2_records = table + 16 + 2 * (c1 as i64 * class2_count as i64);
                            return short(d, class2_records + 2 * c2 as i64) as i32;
                        } else {
                            return 0;
                        }
                    }
                    _ => return 0,
                }
            }
        }
        0
    }

    /// stbtt_GetGlyphKernAdvance: GPOS when the font has it, else the kern table.
    pub fn glyph_kern_advance(&self, g1: i32, g2: i32) -> i32 {
        if self.gpos != 0 {
            self.glyph_gpos_info_advance(g1, g2)
        } else if self.kern != 0 {
            self.glyph_kern_info_advance(g1, g2)
        } else {
            0
        }
    }
}

fn coverage_index(d: &[u8], cov: i64, glyph: i32) -> i32 {
    match ushort(d, cov) {
        1 => {
            let glyph_count = ushort(d, cov + 2) as i32;
            let (mut l, mut r) = (0i32, glyph_count - 1);
            while l <= r {
                let m = (l + r) >> 1;
                let straw = ushort(d, cov + 4 + 2 * m as i64) as i32;
                if glyph < straw {
                    r = m - 1;
                } else if glyph > straw {
                    l = m + 1;
                } else {
                    return m;
                }
            }
            -1
        }
        2 => {
            let range_count = ushort(d, cov + 2) as i32;
            let (mut l, mut r) = (0i32, range_count - 1);
            while l <= r {
                let m = (l + r) >> 1;
                let rec = cov + 4 + 6 * m as i64;
                let start = ushort(d, rec) as i32;
                let end = ushort(d, rec + 2) as i32;
                if glyph < start {
                    r = m - 1;
                } else if glyph > end {
                    l = m + 1;
                } else {
                    return ushort(d, rec + 4) as i32 + glyph - start;
                }
            }
            -1
        }
        _ => -1,
    }
}

fn glyph_class(d: &[u8], cd: i64, glyph: i32) -> i32 {
    match ushort(d, cd) {
        1 => {
            let start = ushort(d, cd + 2) as i32;
            let count = ushort(d, cd + 4) as i32;
            if glyph >= start && glyph < start + count {
                return ushort(d, cd + 6 + 2 * (glyph - start) as i64) as i32;
            }
            0
        }
        2 => {
            let range_count = ushort(d, cd + 2) as i32;
            let (mut l, mut r) = (0i32, range_count - 1);
            while l <= r {
                let m = (l + r) >> 1;
                let rec = cd + 4 + 6 * m as i64;
                let start = ushort(d, rec) as i32;
                let end = ushort(d, rec + 2) as i32;
                if glyph < start {
                    r = m - 1;
                } else if glyph > end {
                    l = m + 1;
                } else {
                    return ushort(d, rec + 4) as i32;
                }
            }
            0
        }
        _ => -1,
    }
}
