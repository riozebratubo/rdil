//! Fonts (DIL's dil_font.h / dil_font.cpp): faces, the family registry, metrics, the glyph
//! atlas, laying text out and drawing it.
//!
//! A face is a TTF/OTF read from a file or from bytes; glyphs are rasterised by `truetype`
//! (stb_truetype re-written) the first time a size asks for one and packed into an atlas page
//! by `rect_pack`. A face lives as long as the process, as DIL's do, so its bytes are
//! `'static` (leaked once when rdil owns them) and `FontInfo` borrows them. A face is named
//! by a [`FaceId`], DIL's `Face::id`, into this thread's [`Fonts`] (D16: the renderer's
//! process-wide state is thread-local; D17: handles, bytes leaked once).
//!
//! Everything is a method of [`Fonts`]; the free functions of DIL's API are the same calls
//! on this thread's. A resolver or a fallback loader is handed the `Fonts` it was called
//! from, since it loads faces while a call is under way.
//!
//! Text is bytes, as DIL's is (`const char*` ranges): UTF-8, a malformed byte read as
//! U+FFFD. Code points are `u32` for the same reason -- DIL's decoder lets a surrogate
//! through.

mod atlas;
mod cx;
mod draw;
mod dwrite;
mod edit;
mod layout;
#[cfg(feature = "text-emoji")]
mod textcolor;

pub use atlas::{AtlasBlock, AtlasStats, atlas_epoch, atlas_stats, enable_sdf, flush_uploads, frame_begin, graphics_lost, pinned_block, pinned_block_at, reset_atlas};
pub use atlas::{Raster, raster};
pub use atlas::{adopt_baked, baked_pages, write_baked};
pub use draw::*;
pub use dwrite::{Smoothing, set_raster, set_smoothing, smoothing};
pub use edit::*;
pub use layout::*;

use crate::truetype::{self, FontInfo};
use std::cell::RefCell;
use rdil_core::hash::FxHashMap as HashMap;

/// A face: 1-based, in load order (DIL's Face::id); `FaceId::NONE` is DIL's null.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub u32);

impl FaceId {
    pub const NONE: FaceId = FaceId(0);
    pub fn is_some(self) -> bool {
        self.0 != 0
    }
    pub fn is_none(self) -> bool {
        self.0 == 0
    }
}

pub const WEIGHT_THIN: i32 = 100;
pub const WEIGHT_LIGHT: i32 = 300;
pub const WEIGHT_NORMAL: i32 = 400;
pub const WEIGHT_MEDIUM: i32 = 500;
pub const WEIGHT_DEMI_BOLD: i32 = 600;
pub const WEIGHT_BOLD: i32 = 700;
pub const WEIGHT_EXTRA_BOLD: i32 = 800;
pub const WEIGHT_BLACK: i32 = 900;

const KERN_UNKNOWN: i16 = i16::MIN; // not asked yet
const KERN_ELSEWHERE: i16 = i16::MIN + 1; // both drawn from one fallback face
const MAX_PAIRS: usize = 1 << 16;

/// One TTF at one weight and slant.
pub(crate) struct Face {
    pub(crate) data: &'static [u8],
    pub(crate) info: FontInfo<'static>,
    pub(crate) asc_u: i32,
    pub(crate) desc_u: i32,
    pub(crate) gap_u: i32,
    pub(crate) id: u32,
    /// code point -> glyph index; glyph index -> unscaled advance
    gi: HashMap<u32, i32>,
    adv: HashMap<i32, i32>,
    ascii_gi: [i32; 128],
    ascii_adv: [i32; 128],
    scale_px: f32,
    scale: f32,
    scale_em: bool,
    /// pair kerning's source: 0 none, 1 GPOS, 2 kern
    pub(crate) kern_src: i32,
    /// (for the shaper)
    #[cfg_attr(not(feature = "text-shaping"), allow(dead_code))]
    pub(crate) gpos_pairs: bool,
    ascii_kern: Vec<i16>,
    lefts: Vec<u8>,
    pub(crate) pair_kern: HashMap<u64, i16>,
}

/// An entry of the family registry.
#[derive(Clone, Debug)]
struct Registered {
    family: String,
    weight: i32,
    italic: bool,
    face: FaceId,
    /// found by the host's resolver rather than registered by the app
    platform: bool,
}

/// Called once per (family, weight, italic) the registry has never been given.
pub type Resolver = fn(fonts: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId;
/// The last resort for a code point no loaded face has.
pub type FallbackLoader = fn(fonts: &mut Fonts, cp: u32) -> FaceId;

/// What a family, a weight and a slant came to, with the bold and slant made up when the
/// nearest face is not the one asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub face: FaceId,
    /// 0 none, 1 medium (500), 2 bold (600 and up)
    pub fake_bold: i32,
    pub fake_italic: bool,
}

/// This thread's fonts: DIL's `State`, and the globals beside it.
pub struct Fonts {
    pub(crate) faces: Vec<Face>,
    def: FaceId,
    def_px: f32,
    def_scale: f32,
    def_family: String,
    style_family: String,
    app_family: String,
    app_dp: f32,
    pub(crate) frame_scale: f32,
    registry: Vec<Registered>,
    resolver: Option<Resolver>,
    fallback: Option<FallbackLoader>,
    generation: u32,
    by_path: Vec<(String, FaceId)>,
    pub(crate) em_sizes: bool,
    pub(crate) kerning: bool,
    /// glyph_face()'s answers, and how many faces there were when they were made
    chosen: HashMap<u64, FaceId>,
    chosen_faces: usize,
    pub(crate) atlas: atlas::Atlas,
}

impl Default for Fonts {
    fn default() -> Fonts {
        Fonts {
            faces: Vec::new(),
            def: FaceId::NONE,
            def_px: 16.0,
            def_scale: 0.0,
            def_family: String::new(),
            style_family: String::new(),
            app_family: String::new(),
            app_dp: 0.0,
            frame_scale: 1.0,
            registry: Vec::new(),
            resolver: None,
            fallback: None,
            generation: 0,
            by_path: Vec::new(),
            em_sizes: false,
            kerning: true,
            chosen: HashMap::default(),
            chosen_faces: 0,
            atlas: atlas::Atlas::default(),
        }
    }
}

thread_local! {
    static STATE: RefCell<Fonts> = RefCell::new(Fonts::default());
}

/// This thread's fonts, for the length of `f`. Not re-entrant: a resolver or a fallback
/// loader uses the `Fonts` it is given.
pub fn with<R>(f: impl FnOnce(&mut Fonts) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// The code point at `s` and the bytes it took (never 0): a malformed byte is one U+FFFD.
///
/// On a Mac a letter and the combining marks after it are read as the one letter they make
/// where Unicode has it: its volumes (HFS+, FAT, a share) hand names over taken apart ("c" +
/// U+0327 for a c with a cedilla), and this path, which places no mark by the font's own tables, drew each
/// mark over the letter after it. The bytes are the letter's and its marks'.
pub(crate) fn utf8_next(t: &[u8], s: usize, end: usize) -> (u32, usize) {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let (mut cp, mut n) = utf8_raw(t, s, end);
    #[cfg(target_os = "macos")]
    // (U+0300..U+036F begin with the byte CC or CD)
    while end - (s + n) >= 2 && matches!(t[s + n], 0xCC | 0xCD) && cp >= 0x41 {
        let (mark, m) = utf8_raw(t, s + n, end);
        let Some(one) = rdil_text::normalize::compose_mark(cp, mark) else { break };
        cp = one;
        n += m;
    }
    (cp, n)
}

fn utf8_raw(t: &[u8], s: usize, end: usize) -> (u32, usize) {
    let c = t[s] as u32;
    if c < 0x80 {
        return (c, 1);
    }
    let (n, mut cp) = if c & 0xE0 == 0xC0 {
        (2, c & 0x1F)
    } else if c & 0xF0 == 0xE0 {
        (3, c & 0x0F)
    } else if c & 0xF8 == 0xF0 {
        (4, c & 0x07)
    } else {
        return (0xFFFD, 1);
    };
    if end - s < n {
        return (0xFFFD, 1);
    }
    for i in 1..n {
        let k = t[s + i] as u32;
        if k & 0xC0 != 0x80 {
            return (0xFFFD, 1);
        }
        cp = (cp << 6) | (k & 0x3F);
    }
    (cp, n)
}

/// Whether the tables stb walks without a bounds check of its own lie inside the file (a
/// font cut short is refused). `off` is the font's own start.
fn tables_inside(d: &[u8], off: usize) -> bool {
    let n = d.len();
    let u16_ = |at: usize| -> u32 { if at + 2 <= n { ((d[at] as u32) << 8) | d[at + 1] as u32 } else { 0 } };
    let u32_ = |at: usize| -> u32 { (u16_(at) << 16) | u16_(at + 2) };
    if off > n || n - off < 12 {
        return false;
    }
    let tables = u16_(off + 4);
    if off as u64 + 12 + 16 * tables as u64 > n as u64 {
        return false;
    }
    #[derive(Clone, Copy, Default)]
    struct Span {
        at: u32,
        len: u32,
        has: bool,
    }
    let mut t = [Span::default(); 7];
    const TAGS: [&[u8; 4]; 7] = [b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"loca", b"glyf"];
    for i in 0..tables as usize {
        let rec = off + 12 + 16 * i;
        let (at, len) = (u32_(rec + 8), u32_(rec + 12));
        if at as u64 + len as u64 > n as u64 {
            return false;
        }
        if let Some(k) = TAGS.iter().position(|tag| d[rec..rec + 4] == **tag) {
            t[k] = Span { at, len, has: true };
        }
    }
    let [cmap, head, hhea, hmtx, maxp, loca, glyf] = t;
    if !cmap.has || cmap.len < 4 || !head.has || head.len < 54 || !hhea.has || hhea.len < 36 || !hmtx.has || (maxp.has && maxp.len < 6) {
        return false;
    }
    let glyphs = if maxp.has { u16_(maxp.at as usize + 4) } else { 0xFFFF };
    let longs = u16_(hhea.at as usize + 34);
    if longs == 0 || longs as u64 * 4 > hmtx.len as u64 || (maxp.has && glyphs > longs && longs as u64 * 4 + 2 * (glyphs - longs) as u64 > hmtx.len as u64) {
        return false;
    }
    let subs = u16_(cmap.at as usize + 2);
    if 4 + 8 * subs as u64 > cmap.len as u64 {
        return false;
    }
    for i in 0..subs as usize {
        let sub = u32_(cmap.at as usize + 4 + 8 * i + 4) as u64;
        if sub + 4 > cmap.len as u64 {
            return false;
        }
        let at = cmap.at as usize + sub as usize;
        let len = cmap.len as u64;
        let need: u64 = match u16_(at) {
            0 => 6 + 256,
            4 => {
                if sub + 14 <= len {
                    16 + 4 * u16_(at + 6) as u64
                } else {
                    14
                }
            }
            6 => {
                if sub + 10 <= len {
                    10 + 2 * u16_(at + 8) as u64
                } else {
                    10
                }
            }
            12 | 13 => {
                if sub + 16 <= len {
                    16 + 12 * u32_(at + 12) as u64
                } else {
                    16
                }
            }
            _ => 4,
        };
        if sub + need > len {
            return false;
        }
    }
    if loca.has && glyf.has && maxp.has {
        let longs_ = u16_(head.at as usize + 50) != 0;
        let want = (glyphs as u64 + 1) * if longs_ { 4 } else { 2 };
        if want > loca.len as u64 {
            return false;
        }
        for g in 0..=glyphs as usize {
            let at = if longs_ { u32_(loca.at as usize + 4 * g) } else { u16_(loca.at as usize + 2 * g) * 2 };
            if at > glyf.len {
                return false;
            }
        }
    }
    true
}

/// Which table a face's pair kerning comes from: 1 GPOS (a pair lookup stb reads), 2 a
/// horizontal kern table, 0 none; and whether GPOS has pairs of any kind HarfBuzz applies.
fn kern_source(data: &[u8], info: &FontInfo) -> (i32, bool) {
    let n = data.len();
    let u16_ = |at: usize| -> u32 { if at + 2 <= n { ((data[at] as u32) << 8) | data[at + 1] as u32 } else { 0 } };
    let u32_ = |at: usize| -> usize { ((u16_(at) as usize) << 16) | u16_(at + 2) as usize };
    let g = info.gpos as usize;
    let (mut stb_reads, mut gpos_pairs) = (false, false);
    if g != 0 && u16_(g) == 1 && u16_(g + 2) <= 1 && u16_(g + 8) != 0 {
        let list = g + u16_(g + 8) as usize;
        let count = u16_(list);
        for i in 0..count as usize {
            let lookup = list + u16_(list + 2 + 2 * i) as usize;
            let ty = u16_(lookup);
            if ty == 2 {
                gpos_pairs = true;
                stb_reads |= u16_(g + 2) == 0;
            } else if ty == 9 && u16_(lookup + 4) != 0 {
                let ext = lookup + u16_(lookup + 6) as usize;
                gpos_pairs |= u16_(ext) == 1 && u16_(ext + 2) == 2 && u32_(ext + 4) != 0;
            }
        }
    }
    if stb_reads {
        return (1, gpos_pairs);
    }
    let k = info.kern as usize;
    if k != 0 && u16_(k) == 0 && u16_(k + 2) >= 1 && u16_(k + 8) == 1 && u16_(k + 10) > 0 {
        return (2, gpos_pairs);
    }
    (0, gpos_pairs)
}

fn be16(d: &[u8], at: usize) -> u32 {
    ((d[at] as u32) << 8) | d[at + 1] as u32
}

impl Face {
    /// Where the table `tag` starts in the file and how long it says it is.
    fn table_span(&self, tag: &[u8; 4]) -> Option<(usize, usize)> {
        let (d, n) = (self.data, self.data.len());
        let start = self.info.fontstart as usize;
        if start > n || n - start < 12 {
            return None;
        }
        let tables = be16(d, start + 4) as usize;
        for i in 0..tables {
            let rec = start + 12 + 16 * i;
            if rec + 16 > n {
                return None;
            }
            if d[rec..rec + 4] != *tag {
                continue;
            }
            let at = ((be16(d, rec + 8) << 16) | be16(d, rec + 10)) as u64;
            let len = ((be16(d, rec + 12) << 16) | be16(d, rec + 14)) as u64;
            return if at + len <= n as u64 { Some((at as usize, len as usize)) } else { None };
        }
        None
    }

    /// A string of the name table: Microsoft/Unicode first, then Macintosh/Roman.
    fn name_string(&self, id: i32) -> String {
        if let Some(s) = self.info.font_name_string(3, 1, 0x0409, id).filter(|s| !s.is_empty()) {
            let mut out = Vec::new();
            let mut i = 0;
            while i + 1 < s.len() {
                let cp = ((s[i] as u32) << 8) | s[i + 1] as u32;
                if cp < 0x80 {
                    out.push(cp as u8);
                } else if cp < 0x800 {
                    out.push((0xC0 | (cp >> 6)) as u8);
                    out.push((0x80 | (cp & 0x3F)) as u8);
                } else {
                    out.push((0xE0 | (cp >> 12)) as u8);
                    out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
                    out.push((0x80 | (cp & 0x3F)) as u8);
                }
                i += 2;
            }
            return String::from_utf8_lossy(&out).into_owned();
        }
        match self.info.font_name_string(1, 0, 0, id) {
            Some(s) if !s.is_empty() => String::from_utf8_lossy(s).into_owned(),
            _ => String::new(),
        }
    }

    pub(crate) fn kern_units(&self, g1: i32, g2: i32) -> i16 {
        let k = match self.kern_src {
            1 => self.info.glyph_gpos_info_advance(g1, g2),
            2 => self.info.glyph_kern_info_advance(g1, g2),
            _ => 0,
        };
        k.clamp(-32766, 32767) as i16 // above the two markers
    }

    /// Whether any of the face's pairs starts with glyph `g` (a set made on first use).
    fn starts_pair(&mut self, g: i32) -> bool {
        if self.lefts.is_empty() {
            let (d, n) = (self.data, self.data.len());
            let u16_ = |at: usize| -> u32 { if at + 2 <= n { ((d[at] as u32) << 8) | d[at + 1] as u32 } else { 0 } };
            let glyphs = self.info.num_glyphs as u32;
            let mut lefts = vec![0u8; (glyphs / 8 + 1) as usize];
            let mut mark = |from: u32, to: u32| {
                let mut i = from;
                while i <= to && i < glyphs {
                    lefts[(i >> 3) as usize] |= 1 << (i & 7);
                    i += 1;
                }
            };
            if self.kern_src == 1 {
                let gpos = self.info.gpos as usize;
                let list = gpos + u16_(gpos + 8) as usize;
                let count = u16_(list) as usize;
                for i in 0..count {
                    let lookup = list + u16_(list + 2 + 2 * i) as usize;
                    if u16_(lookup) != 2 {
                        continue;
                    }
                    let subs = u16_(lookup + 4) as usize;
                    for s in 0..subs {
                        let cov = lookup + u16_(lookup + 6 + 2 * s) as usize;
                        let at = cov + u16_(cov + 2) as usize;
                        let (format, items) = (u16_(at), u16_(at + 2) as usize);
                        for j in 0..items {
                            if format == 1 {
                                mark(u16_(at + 4 + 2 * j), u16_(at + 4 + 2 * j));
                            } else if format == 2 {
                                mark(u16_(at + 4 + 6 * j), u16_(at + 6 + 6 * j));
                            }
                        }
                    }
                }
            } else if self.kern_src == 2 {
                let k = self.info.kern as usize;
                let pairs = u16_(k + 10) as usize;
                for i in 0..pairs {
                    let left = u16_(k + 18 + 6 * i);
                    mark(left, left);
                }
            }
            self.lefts = lefts;
        }
        g >= 0 && ((g >> 3) as usize) < self.lefts.len() && (self.lefts[(g >> 3) as usize] >> (g & 7)) & 1 != 0
    }
}

/// The extra width a thickened glyph takes: level 1 is a medium, 2 a bold.
pub fn embolden_by(px: f32, level: i32) -> f32 {
    px * if level == 1 { 0.008 } else { 0.04 }
}

/// Where the top of line `i` is from the top of the first, for lines `lh` apart.
pub fn line_offset(i: usize, lh: f32) -> f32 {
    (i as f32 * lh + 0.5).floor()
}

/// The whole pixel a run starts on: rounded down, with a hair's tolerance for a float
/// that came out just under.
pub fn snap_down(v: f32) -> f32 {
    (v + 1.0 / 64.0).floor()
}

impl Fonts {
    pub(crate) fn face(&self, id: FaceId) -> Option<&Face> {
        if id.0 == 0 { None } else { self.faces.get(id.0 as usize - 1) }
    }
    fn face_mut(&mut self, id: FaceId) -> Option<&mut Face> {
        if id.0 == 0 { None } else { self.faces.get_mut(id.0 as usize - 1) }
    }
    /// A face that is known to be one (the callers checked).
    pub(crate) fn f(&mut self, id: FaceId) -> &mut Face {
        &mut self.faces[id.0 as usize - 1]
    }

    /// How a size becomes a scale: the pixel height of the line (DIL's), or the em.
    pub(crate) fn scale_for(&mut self, id: FaceId, px: f32) -> f32 {
        let em = self.em_sizes;
        let Some(f) = self.face_mut(id) else {
            return 0.0;
        };
        if px != f.scale_px || em != f.scale_em {
            f.scale = if em { f.info.scale_for_mapping_em_to_pixels(px) } else { f.info.scale_for_pixel_height(px) };
            f.scale_px = px;
            f.scale_em = em;
        }
        f.scale
    }

    pub(crate) fn glyph_index(&mut self, id: FaceId, cp: u32) -> i32 {
        let f = self.f(id);
        if cp < 0x80 {
            if f.ascii_gi[cp as usize] >= 0 {
                return f.ascii_gi[cp as usize];
            }
        } else if let Some(g) = f.gi.get(&cp) {
            return *g;
        }
        let mut g = f.info.find_glyph_index(cp as i32);
        if g == 0 {
            // the fallback order DIL's screens were measured with
            g = f.info.find_glyph_index(0xFFFD);
            if g == 0 {
                g = f.info.find_glyph_index(0x3F);
            }
        }
        if cp < 0x80 {
            f.ascii_gi[cp as usize] = g;
        } else {
            f.gi.insert(cp, g);
        }
        g
    }

    /// The face a code point is drawn from: `f` when it has the glyph, otherwise the first
    /// other loaded face that does, then what the fallback loader finds, else `f`.
    pub(crate) fn glyph_face(&mut self, f: FaceId, cp: u32) -> FaceId {
        if f.is_none() || cp < 0x80 {
            return f;
        }
        if self.faces.len() != self.chosen_faces {
            self.chosen_faces = self.faces.len();
            self.chosen.clear();
        }
        let key = ((f.0 as u64) << 32) | cp as u64;
        if let Some(u) = self.chosen.get(&key) {
            return *u;
        }
        let mut use_ = f;
        let has = |fonts: &Fonts, id: FaceId| fonts.face(id).is_some_and(|x| x.info.find_glyph_index(cp as i32) != 0);
        if !has(self, f)
            && let Some(other) = self.faces.iter().find(|o| o.id != f.0 && o.info.find_glyph_index(cp as i32) != 0)
        {
            use_ = FaceId(other.id);
        }
        if use_ == f
            && !has(self, f)
            && let Some(fb) = self.fallback
        {
            let loaded = fb(self, cp);
            if has(self, loaded) {
                use_ = loaded;
            }
        }
        // (as DIL's: a face the loader added is noticed, and this forgotten, at the next ask)
        self.chosen.insert(key, use_);
        use_
    }

    pub(crate) fn advance_unscaled(&mut self, id: FaceId, gi: i32) -> i32 {
        let f = self.f(id);
        if let Some(a) = f.adv.get(&gi) {
            return *a;
        }
        let (adv, _lsb) = f.info.glyph_h_metrics(gi);
        f.adv.insert(gi, adv);
        adv
    }

    // ---- loading ----

    fn make_face(&mut self, data: &'static [u8]) -> FaceId {
        let collection = data.len() >= 4 && &data[..4] == b"ttcf";
        let off = if data.len() < 12 || (collection && data.len() < 16) { -1 } else { truetype::get_font_offset_for_index(data, 0) };
        if off < 0 || !tables_inside(data, off as usize) {
            return FaceId::NONE;
        }
        let Some(info) = FontInfo::new(data, off) else {
            return FaceId::NONE;
        };
        let (asc_u, desc_u, gap_u) = info.font_v_metrics();
        let (kern_src, gpos_pairs) = kern_source(data, &info);
        // a pair past ASCII remembers which face draws it, and this one may now
        for f in self.faces.iter_mut() {
            f.pair_kern.clear();
        }
        let id = self.faces.len() as u32 + 1;
        self.faces.push(Face {
            data,
            info,
            asc_u,
            desc_u,
            gap_u,
            id,
            gi: HashMap::default(),
            adv: HashMap::default(),
            ascii_gi: [-1; 128],
            ascii_adv: [-1; 128],
            scale_px: -1.0,
            scale: 0.0,
            scale_em: false,
            kern_src,
            gpos_pairs,
            ascii_kern: Vec::new(),
            lefts: Vec::new(),
            pair_kern: HashMap::default(),
        });
        FaceId(id)
    }

    /// A face from bytes that live as long as the process (an embedded font).
    pub fn load_memory(&mut self, data: &'static [u8]) -> FaceId {
        if data.len() < 4 { FaceId::NONE } else { self.make_face(data) }
    }

    /// A face from bytes, copied: kept for the rest of the process, as every face is.
    pub fn load_memory_copy(&mut self, data: &[u8]) -> FaceId {
        if data.len() < 4 {
            return FaceId::NONE;
        }
        self.make_face(Box::leak(data.to_vec().into_boxed_slice()))
    }

    /// A face read from a file: one face per file, however often it is asked for.
    pub fn load_file(&mut self, path: &str) -> FaceId {
        if path.is_empty() {
            return FaceId::NONE;
        }
        if let Some((_, f)) = self.by_path.iter().find(|(p, _)| p == path) {
            return *f;
        }
        let Ok(bytes) = std::fs::read(path) else {
            return FaceId::NONE;
        };
        if bytes.is_empty() {
            return FaceId::NONE;
        }
        let f = self.make_face(Box::leak(bytes.into_boxed_slice()));
        self.by_path.push((path.to_string(), f));
        f
    }

    /// A face loaded under `name` earlier, without loading.
    pub fn find_named(&self, name: &str) -> FaceId {
        if name.is_empty() {
            return FaceId::NONE;
        }
        self.by_path.iter().find(|(p, _)| p == name).map_or(FaceId::NONE, |(_, f)| *f)
    }

    /// A face loaded (and copied) from bytes, remembered under `name`.
    pub fn load_named(&mut self, name: &str, data: &[u8]) -> FaceId {
        let known = self.find_named(name);
        if known.is_some() {
            return known;
        }
        let f = self.load_memory_copy(data);
        if f.is_some() && !name.is_empty() {
            self.by_path.push((name.to_string(), f));
        }
        f
    }

    /// The same with bytes that live as long as the process: kept where they are.
    pub fn load_named_static(&mut self, name: &str, data: &'static [u8]) -> FaceId {
        let known = self.find_named(name);
        if known.is_some() {
            return known;
        }
        let f = self.load_memory(data);
        if f.is_some() && !name.is_empty() {
            self.by_path.push((name.to_string(), f));
        }
        f
    }

    /// The first of `paths` that loads.
    pub fn load_first(&mut self, paths: &[&str]) -> FaceId {
        for p in paths {
            let f = self.load_file(p);
            if f.is_some() {
                return f;
            }
        }
        FaceId::NONE
    }

    /// What text is drawn with when nothing names a face, and at what size.
    pub fn set_default(&mut self, f: FaceId, px: f32) {
        let want = if px > 0.0 { px } else { 16.0 };
        if self.def == f && self.def_px == want {
            return;
        }
        self.generation += 1;
        self.def = f;
        self.def_px = want;
        self.def_scale = 0.0;
    }

    pub fn set_default_scale(&mut self, scale: f32) {
        self.def_scale = if scale > 0.0 { scale } else { 0.0 };
    }

    // ---- families ----

    /// Moves whenever the registry or the default changes: what a cached face lookup keys on.
    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn register_face(&mut self, family: &str, weight: i32, italic: bool, f: FaceId) {
        self.generation += 1;
        if family.is_empty() || f.is_none() {
            return;
        }
        if let Some(r) = self.registry.iter_mut().find(|r| r.family == family && r.weight == weight && r.italic == italic) {
            r.face = f;
            return;
        }
        self.registry.push(Registered { family: family.to_string(), weight, italic, face: f, platform: false });
    }

    pub fn select(&mut self, family: Option<&str>, weight: i32, italic: bool) -> Selected {
        let mut sel = Selected { face: self.face_for(family, weight, italic), ..Selected::default() };
        if sel.face.is_none() {
            return sel;
        }
        // Whether there is a face of its own for this: ask for the plainer one and see
        // whether the same file comes back; never for a face already as heavy as asked.
        let (face_weight, _) = self.face_style(sel.face);
        if weight >= WEIGHT_MEDIUM - 50 && face_weight < weight - 50 && self.face_for(family, WEIGHT_NORMAL, italic) == sel.face {
            sel.fake_bold = if weight >= WEIGHT_DEMI_BOLD { 2 } else { 1 };
        }
        if italic {
            sel.fake_italic = self.face_for(family, weight, false) == sel.face;
        }
        sel
    }

    /// The face for exactly this, or the nearest: the same family at the closest weight,
    /// then upright, then what the resolver finds, then the default family, then the
    /// default face.
    pub fn face_for(&mut self, family: Option<&str>, mut weight: i32, italic: bool) -> FaceId {
        if weight <= 0 {
            weight = WEIGHT_NORMAL;
        }
        let family = match family.filter(|f| !f.is_empty()) {
            Some(f) => f.to_string(),
            None => self.default_family().to_string(),
        };
        if family.is_empty() {
            return self.def;
        }
        let (mut best, mut best_dist, mut best_either, mut either_dist, mut seen_family) = (FaceId::NONE, 1 << 20, FaceId::NONE, 1 << 20, false);
        for r in &self.registry {
            // a remembered miss is not a face to pick
            if r.family != family || r.face.is_none() {
                continue;
            }
            seen_family = true;
            let d = (r.weight - weight).abs();
            if r.italic == italic && d < best_dist {
                best = r.face;
                best_dist = d;
            }
            if d < either_dist {
                best_either = r.face;
                either_dist = d;
            }
        }
        if best.is_some() && best_dist == 0 {
            return best;
        }
        // a family the app brought itself is matched within itself
        if self.registry.iter().any(|r| r.family == family && r.face.is_some() && !r.platform) {
            return if best.is_some() { best } else { best_either };
        }
        // asked once per combination, remembered whatever it answers
        if let Some(res) = self.resolver {
            let asked = self.registry.iter().any(|r| r.family == family && r.weight == weight && r.italic == italic);
            if !asked {
                let found = res(self, &family, weight, italic);
                self.registry.push(Registered { family: family.clone(), weight, italic, face: found, platform: true });
                self.generation += 1;
                if found.is_some() {
                    return found;
                }
            }
        }
        if best.is_some() {
            return best;
        }
        if best_either.is_some() {
            return best_either;
        }
        if !seen_family && !self.def_family.is_empty() && self.def_family != family {
            let d = self.def_family.clone();
            return self.face_for(Some(&d), weight, italic);
        }
        self.def
    }

    pub fn set_fallback_loader(&mut self, f: Option<FallbackLoader>) {
        self.fallback = f;
        self.generation += 1;
    }

    pub fn set_resolver(&mut self, r: Option<Resolver>) {
        self.resolver = r;
        self.generation += 1;
    }

    pub fn set_default_family(&mut self, family: &str) {
        self.def_family = family.to_string();
        self.generation += 1;
    }

    /// The style's family once the app registered it itself, else the host's.
    pub fn default_family(&self) -> &str {
        if !self.style_family.is_empty() && self.registry.iter().any(|r| !r.platform && r.face.is_some() && r.family == self.style_family) {
            return &self.style_family;
        }
        &self.def_family
    }

    pub fn set_style_family(&mut self, family: &str) {
        self.style_family = family.to_string();
        self.generation += 1;
    }

    pub fn style_family(&self) -> &str {
        &self.style_family
    }

    pub fn default_face(&self) -> FaceId {
        self.def
    }

    /// The default size at the scale of the frame being built.
    pub fn default_size(&self) -> f32 {
        if self.def_scale > 0.0 && self.frame_scale > 0.0 && self.frame_scale != self.def_scale {
            return self.def_px * (self.frame_scale / self.def_scale);
        }
        self.def_px
    }

    /// `pixel_size`, or the default size when it is 0.
    pub fn size_px(&self, pixel_size: f32) -> f32 {
        if pixel_size > 0.0 { pixel_size } else { self.default_size() }
    }

    /// The application font (setFont).
    pub fn set_app_font(&mut self, family: &str, size_dp: f32) {
        self.app_family = family.to_string();
        self.app_dp = if size_dp > 0.0 { size_dp } else { 0.0 };
        self.generation += 1;
    }

    pub fn app_family(&self) -> &str {
        &self.app_family
    }

    pub fn app_size(&self) -> f32 {
        self.app_dp
    }

    /// `family` when it names one, else the app's when `app` and one is set, else None.
    pub fn text_family<'a>(&'a self, family: &'a str, app: bool) -> Option<&'a str> {
        if !family.is_empty() {
            return Some(family);
        }
        if app && !self.app_family.is_empty() { Some(&self.app_family) } else { None }
    }

    /// `pixel_size`, else the app's size in px when `app`, else the default size.
    pub fn text_px(&self, pixel_size: f32, app: bool) -> f32 {
        if pixel_size > 0.0 {
            return pixel_size;
        }
        if app && self.app_dp > 0.0 { self.app_dp * self.frame_scale } else { self.default_size() }
    }

    /// The dp-to-px scale of the frame being built. No new generation (see DIL).
    pub fn set_frame_scale(&mut self, scale: f32) {
        if scale <= 0.0 || scale == self.frame_scale {
            return;
        }
        self.frame_scale = scale;
    }

    pub fn frame_scale(&self) -> f32 {
        self.frame_scale
    }

    // ---- metrics ----

    pub fn ascent(&mut self, f: FaceId, px: f32) -> f32 {
        let Some(asc) = self.face(f).map(|f| f.asc_u) else {
            return px * 0.8;
        };
        let s = self.scale_for(f, px);
        // truncated away from zero, which every DIL baseline was measured against
        (asc as f32 * s + if asc > 0 { 1.0 } else { -1.0 }).trunc()
    }

    /// `floorf(ascent + 0.5f)`: the baseline every glyph box and line box is made from.
    pub(crate) fn baseline(&mut self, f: FaceId, px: f32) -> f32 {
        (self.ascent(f, px) + 0.5).floor()
    }

    pub fn descent(&mut self, f: FaceId, px: f32) -> f32 {
        let Some(d) = self.face(f).map(|f| f.desc_u) else {
            return -px * 0.2;
        };
        let s = self.scale_for(f, px);
        (d as f32 * s + if d > 0 { 1.0 } else { -1.0 }).trunc()
    }

    pub fn line_gap(&mut self, f: FaceId, px: f32) -> f32 {
        let Some(g) = self.face(f).map(|f| f.gap_u) else {
            return 0.0;
        };
        g as f32 * self.scale_for(f, px)
    }

    pub fn line_height(&mut self, f: FaceId, px: f32) -> f32 {
        if !self.em_sizes || self.face(f).is_none() {
            return px;
        }
        self.ascent(f, px) - self.descent(f, px) + self.line_gap(f, px)
    }

    /// Sizes are the em (font.pixelSize) rather than the line's pixel height.
    pub fn set_em_sizes(&mut self, on: bool) {
        self.em_sizes = on;
    }
    pub fn em_sizes(&self) -> bool {
        self.em_sizes
    }
    /// Pair kerning on (the default) or off.
    pub fn set_kerning(&mut self, on: bool) {
        self.kerning = on;
    }
    pub fn kerning(&self) -> bool {
        self.kerning
    }

    /// A style's text size written as the line's height, as the size to draw it at.
    pub fn style_px(&mut self, px: f32) -> f32 {
        let f = if self.em_sizes { self.face_for(None, WEIGHT_NORMAL, false) } else { FaceId::NONE };
        match self.face(f) {
            None => px,
            Some(f) => px * f.info.scale_for_pixel_height(1.0) / f.info.scale_for_mapping_em_to_pixels(1.0),
        }
    }

    /// ...and for a style whose type sizes are the em.
    pub fn style_em_px(&mut self, em: f32) -> f32 {
        let f = if self.em_sizes { FaceId::NONE } else { self.face_for(None, WEIGHT_NORMAL, false) };
        match self.face(f) {
            None => em,
            Some(f) => em * f.info.scale_for_mapping_em_to_pixels(1.0) / f.info.scale_for_pixel_height(1.0),
        }
    }

    /// The family a face's own name table gives (name id 1).
    pub fn family_name(&self, f: FaceId) -> String {
        self.face(f).map_or(String::new(), |f| f.name_string(1))
    }

    /// The typographic family (name id 16), else id 1.
    pub fn typographic_family(&self, f: FaceId) -> String {
        let Some(f) = self.face(f) else {
            return String::new();
        };
        let n = f.name_string(16);
        if n.is_empty() { f.name_string(1) } else { n }
    }

    /// A face's weight (100..900) and slant: OS/2's, else head's macStyle.
    pub fn face_style(&self, f: FaceId) -> (i32, bool) {
        let (mut w, mut it) = (WEIGHT_NORMAL, false);
        if let Some(f) = self.face(f) {
            let d = f.data;
            if let Some((at, len)) = f.table_span(b"OS/2") {
                if len >= 6 {
                    let wc = be16(d, at + 4);
                    if (1..=1000).contains(&wc) {
                        w = wc as i32;
                    }
                }
                if len >= 64 {
                    let sel = be16(d, at + 62);
                    it = sel & 0x0001 != 0 || sel & 0x0200 != 0;
                }
            } else if let Some((at, len)) = f.table_span(b"head")
                && len >= 46
            {
                let mac = be16(d, at + 44);
                if mac & 1 != 0 {
                    w = WEIGHT_BOLD;
                }
                it = mac & 2 != 0;
            }
        }
        (w, it)
    }

    /// Where an underline goes: `(under, thick)`, its top below the
    /// baseline and its thickness.
    pub fn decoration_metrics(&mut self, f: FaceId, px: f32, weight: i32) -> (f32, f32) {
        if let Some((post, len)) = self.face(f).and_then(|f| f.table_span(b"post"))
            && len >= 12
        {
            let s = self.scale_for(f, px);
            let d = self.f(f).data;
            let pos = (be16(d, post + 8) as u16 as i16) as f32 * s;
            let th = (be16(d, post + 10) as u16 as i16) as f32 * s;
            if th > 0.0 {
                return (-pos - th * 0.5, if th < 1.0 { 1.0 } else { th });
            }
        }
        // no post table: a line a little under the baseline, thicker with the size and
        // the weight
        let th = px * (0.035 + 0.00005 * weight as f32);
        (px * 0.1, if th < 1.0 { 1.0 } else { th })
    }

    /// Whether the face itself has a glyph for the code point.
    pub fn has_glyph(&self, f: FaceId, cp: u32) -> bool {
        self.face(f).is_some_and(|f| f.info.find_glyph_index(cp as i32) != 0)
    }

    pub fn advance(&mut self, f: FaceId, mut cp: u32, px: f32) -> f32 {
        if self.face(f).is_none() {
            return px * 0.5;
        }
        if cp == 9 {
            cp = 0x20; // drawn as a blank (Style::tab_stops)
        }
        if cp < 0x80 {
            if self.f(f).ascii_adv[cp as usize] < 0 {
                let gi = self.glyph_index(f, cp);
                let a = self.advance_unscaled(f, gi);
                self.f(f).ascii_adv[cp as usize] = a;
            }
            let a = self.f(f).ascii_adv[cp as usize];
            return a as f32 * self.scale_for(f, px);
        }
        let f = self.glyph_face(f, cp);
        let s = self.scale_for(f, px);
        let gi = self.glyph_index(f, cp);
        self.advance_unscaled(f, gi) as f32 * s
    }

    /// What `b` moves by after `a` in the face at that size: pair kerning, in pixels.
    pub fn kern(&mut self, f: FaceId, a: u32, b: u32, px: f32) -> f32 {
        if self.face(f).is_none() || !self.kerning || a < 0x20 || b < 0x20 || a == 0x7F || b == 0x7F || a == 0xAD || b == 0xAD {
            return 0.0;
        }
        if a < 0x80 && b < 0x80 {
            if self.f(f).kern_src == 0 {
                return 0.0;
            }
            if self.f(f).ascii_kern.is_empty() {
                self.f(f).ascii_kern = vec![KERN_UNKNOWN; 95 * 95];
            }
            let at = ((a - 0x20) * 95 + (b - 0x20)) as usize;
            let mut k = self.f(f).ascii_kern[at];
            if k == KERN_UNKNOWN {
                let (ga, gb) = (self.glyph_index(f, a), self.glyph_index(f, b));
                k = self.f(f).kern_units(ga, gb);
                self.f(f).ascii_kern[at] = k;
            }
            return if k != 0 { k as f32 * self.scale_for(f, px) } else { 0.0 };
        }
        // a face with no pairs kerns nothing, whatever a fallback draws for it
        if self.f(f).kern_src == 0 {
            return 0.0;
        }
        let key = ((a as u64) << 32) | b as u64;
        let known = self.f(f).pair_kern.get(&key).copied();
        let k = match known {
            Some(k) => k,
            None => {
                let fa = self.glyph_face(f, a);
                // nothing starts with it (an ideograph): 0, and not remembered
                if self.f(fa).kern_src == 0 {
                    return 0.0;
                }
                let ga = self.glyph_index(fa, a);
                if !self.f(fa).starts_pair(ga) {
                    return 0.0;
                }
                if self.f(f).pair_kern.len() >= MAX_PAIRS {
                    self.f(f).pair_kern.clear();
                }
                let mut k = 0;
                if fa == self.glyph_face(f, b) && self.f(fa).kern_src != 0 {
                    k = if fa == f {
                        let gb = self.glyph_index(f, b);
                        self.f(f).kern_units(ga, gb)
                    } else {
                        KERN_ELSEWHERE
                    };
                }
                self.f(f).pair_kern.insert(key, k);
                k
            }
        };
        if k == KERN_ELSEWHERE {
            // both from one fallback face: its pairs, in its units
            let fa = self.glyph_face(f, a);
            let (ga, gb) = (self.glyph_index(fa, a), self.glyph_index(fa, b));
            return self.f(fa).kern_units(ga, gb) as f32 * self.scale_for(fa, px);
        }
        if k != 0 { k as f32 * self.scale_for(f, px) } else { 0.0 }
    }

    /// pair_kern()'s quick answer: a printable ASCII pair already asked for.
    pub(crate) fn ascii_kern_known(&self, f: FaceId, a: u32, b: u32) -> Option<i16> {
        let f = self.face(f)?;
        if a.wrapping_sub(0x20) < 95 && b.wrapping_sub(0x20) < 95 && !f.ascii_kern.is_empty() {
            let k = f.ascii_kern[((a - 0x20) * 95 + (b - 0x20)) as usize];
            if k != KERN_UNKNOWN {
                return Some(k);
            }
        }
        None
    }
}

/// The distance-field text variant's shader (dil_text_sdf.cpp).
static SDF_TEXT: crate::draw::VariantShader = crate::draw::VariantShader { glsl: Some(rdil_shaders::variant_glsl::SDF_TEXT), d3d11: crate::gpu::d3d11_code!(PS_SDFTEXT), spirv: crate::gpu::spirv_code!(SDF_TEXT_FRAG), msl: crate::gpu::msl_code!(MSL_SDF_TEXT_FRAG, "dil_SdfTextFrag").0, msl_entry: crate::gpu::msl_code!(MSL_SDF_TEXT_FRAG, "dil_SdfTextFrag").1 };

/// Distance-field text on (DIL's use_sdf_text()): registers the variant's shader and makes
/// `Style::sdf` draw distance-field glyphs. What an app with a `renderType:
/// Text.DilRendering` Text calls once.
pub fn use_sdf_text() {
    crate::draw::register_variant_shader(crate::draw::Variant::SdfText, Some(&SDF_TEXT));
    enable_sdf();
}

// ---- DIL's free functions, on this thread's fonts ----

pub fn load_memory(data: &'static [u8]) -> FaceId {
    with(|s| s.load_memory(data))
}
pub fn load_memory_copy(data: &[u8]) -> FaceId {
    with(|s| s.load_memory_copy(data))
}
pub fn load_file(path: &str) -> FaceId {
    with(|s| s.load_file(path))
}
pub fn find_named(name: &str) -> FaceId {
    with(|s| s.find_named(name))
}
pub fn load_named(name: &str, data: &[u8]) -> FaceId {
    with(|s| s.load_named(name, data))
}
pub fn load_named_static(name: &str, data: &'static [u8]) -> FaceId {
    with(|s| s.load_named_static(name, data))
}
pub fn load_first(paths: &[&str]) -> FaceId {
    with(|s| s.load_first(paths))
}
pub fn set_default(f: FaceId, px: f32) {
    with(|s| s.set_default(f, px));
}
pub fn set_default_scale(scale: f32) {
    with(|s| s.set_default_scale(scale));
}
pub fn generation() -> u32 {
    with(|s| s.generation())
}
pub fn register_face(family: &str, weight: i32, italic: bool, f: FaceId) {
    with(|s| s.register_face(family, weight, italic, f));
}
pub fn select(family: Option<&str>, weight: i32, italic: bool) -> Selected {
    with(|s| s.select(family, weight, italic))
}
pub fn face_for(family: Option<&str>, weight: i32, italic: bool) -> FaceId {
    with(|s| s.face_for(family, weight, italic))
}
pub fn set_fallback_loader(f: Option<FallbackLoader>) {
    with(|s| s.set_fallback_loader(f));
}
pub fn set_resolver(r: Option<Resolver>) {
    with(|s| s.set_resolver(r));
}
pub fn set_default_family(family: &str) {
    with(|s| s.set_default_family(family));
}
pub fn default_family() -> String {
    with(|s| s.default_family().to_string())
}
pub fn set_style_family(family: &str) {
    with(|s| s.set_style_family(family));
}
pub fn style_family() -> String {
    with(|s| s.style_family().to_string())
}
pub fn default_face() -> FaceId {
    with(|s| s.default_face())
}
pub fn default_size() -> f32 {
    with(|s| s.default_size())
}
pub fn size_px(pixel_size: f32) -> f32 {
    with(|s| s.size_px(pixel_size))
}
pub fn set_app_font(family: &str, size_dp: f32) {
    with(|s| s.set_app_font(family, size_dp));
}
pub fn app_family() -> String {
    with(|s| s.app_family().to_string())
}
pub fn app_size() -> f32 {
    with(|s| s.app_size())
}
pub fn text_family(family: &str, app: bool) -> Option<String> {
    with(|s| s.text_family(family, app).map(str::to_string))
}
pub fn text_px(pixel_size: f32, app: bool) -> f32 {
    with(|s| s.text_px(pixel_size, app))
}
pub fn set_frame_scale(scale: f32) {
    with(|s| s.set_frame_scale(scale));
}
pub fn frame_scale() -> f32 {
    with(|s| s.frame_scale())
}
pub fn ascent(f: FaceId, px: f32) -> f32 {
    with(|s| s.ascent(f, px))
}
pub fn descent(f: FaceId, px: f32) -> f32 {
    with(|s| s.descent(f, px))
}
pub fn line_gap(f: FaceId, px: f32) -> f32 {
    with(|s| s.line_gap(f, px))
}
pub fn line_height(f: FaceId, px: f32) -> f32 {
    with(|s| s.line_height(f, px))
}
pub fn set_em_sizes(on: bool) {
    with(|s| s.set_em_sizes(on));
}
pub fn em_sizes() -> bool {
    with(|s| s.em_sizes())
}
pub fn set_kerning(on: bool) {
    with(|s| s.set_kerning(on));
}
pub fn kerning() -> bool {
    with(|s| s.kerning())
}
pub fn style_px(px: f32) -> f32 {
    with(|s| s.style_px(px))
}
pub fn style_em_px(em: f32) -> f32 {
    with(|s| s.style_em_px(em))
}
pub fn family_name(f: FaceId) -> String {
    with(|s| s.family_name(f))
}
pub fn typographic_family(f: FaceId) -> String {
    with(|s| s.typographic_family(f))
}
pub fn face_style(f: FaceId) -> (i32, bool) {
    with(|s| s.face_style(f))
}
pub fn decoration_metrics(f: FaceId, px: f32, weight: i32) -> (f32, f32) {
    with(|s| s.decoration_metrics(f, px, weight))
}
pub fn has_glyph(f: FaceId, cp: u32) -> bool {
    with(|s| s.has_glyph(f, cp))
}
pub fn advance(f: FaceId, cp: u32, px: f32) -> f32 {
    with(|s| s.advance(f, cp, px))
}
pub fn kern(f: FaceId, a: u32, b: u32, px: f32) -> f32 {
    with(|s| s.kern(f, a, b, px))
}
