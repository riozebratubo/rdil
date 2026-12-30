//! The glyph atlas (dil_font.cpp's pages and rasterise_*): 1024 x 1024 pages, R8 for shapes
//! and RGBA for colour glyphs, each packed by `rect_pack`; a glyph is rasterised the first
//! time a size asks for it and uploaded with the next flush.

use super::{FaceId, Fonts, embolden_by, with};
use crate::draw::{TextureId, Vec2, f2i, f2u, quiet_texture_notes, set_draw_shared};
use crate::gpu;
mod baked;

use crate::rect_pack::{Context, Rect};
use crate::truetype;
use rdil_core::hash::FxHashMap as HashMap;

// (`small-atlas`: DIL's DIL_FONT_PAGE_SIZE at what dil_embedded_app() sets. A page is its
// pixels in memory, a megabyte at 1024; 64 KB at 256, which a panel's few sizes of text fit.)
pub(crate) const PAGE_W: i32 = if cfg!(feature = "small-atlas") { 256 } else { 1024 };
pub(crate) const PAGE_H: i32 = PAGE_W;
const MAX_PAGES: usize = 8;
const MAX_COLOR_PAGES: usize = 4;
/// horizontal; vertical oversampling is 1
const OVERSAMPLE: i32 = 2;
/// transparent pixels between packed glyphs
const GUTTER: i32 = 1;

pub(crate) const SDF_PX: f32 = 48.0;
const SDF_PAD: i32 = 6;
const SDF_SCALE: f32 = 128.0 / SDF_PAD as f32;

/// Where a glyph is: its page, its texels, and its box from the pen at the line's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rasterised {
    /// index into the pages, -1 none
    pub page: i32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// a space: measured, never drawn
    pub blank: bool,
    /// 0 a shape (R8), 1 a colour glyph (RGBA), 2 no colour form, 3 system-rasterised,
    /// 4 ClearType
    pub kind: u8,
}

impl Default for Rasterised {
    fn default() -> Rasterised {
        Rasterised { page: -1, u0: 0.0, v0: 0.0, u1: 0.0, v1: 0.0, x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0, blank: true, kind: 0 }
    }
}

pub(crate) struct Page {
    pub tex: TextureId,
    /// kept, so a lost context re-uploads
    pub pix: Vec<u8>,
    rp: Context,
    /// the frame a glyph on it was last drawn
    pub last_used: u64,
    /// RGBA, for colour glyphs; else R8
    pub color: bool,
    /// the rows written since the texture last had them: empty while y0 >= y1
    dirty_y0: i32,
    dirty_y1: i32,
    /// wiped since the texture last had its pixels: the upload moves its version
    wiped: bool,
    /// adopt_baked(): the page's pixels where the program carries them, and `pix` empty.
    /// Nothing is added to such a page (its packer is full); reset_atlas() makes it an
    /// ordinary one.
    baked: Option<&'static [u8]>,
}

impl Page {
    fn dirty(&mut self, y0: i32, y1: i32) {
        if self.dirty_y0 >= self.dirty_y1 {
            self.dirty_y0 = y0;
            self.dirty_y1 = y1;
            return;
        }
        self.dirty_y0 = self.dirty_y0.min(y0);
        self.dirty_y1 = self.dirty_y1.max(y1);
    }
    pub(crate) fn pixels(&self) -> &[u8] {
        self.baked.unwrap_or(&self.pix)
    }
    /// The page's texture: a copy of its pixels, or -- a baked page under the software
    /// renderer -- the pixels themselves.
    fn make_texture(&self) -> TextureId {
        #[cfg(feature = "soft")]
        if let Some(b) = self.baked {
            return gpu::soft::create_texture_view(PAGE_W, PAGE_H, self.format(), b);
        }
        gpu::create_texture(PAGE_W, PAGE_H, self.format(), Some(self.pixels()))
    }
    fn format(&self) -> gpu::Format {
        if self.color { gpu::Format::Rgba8 } else { gpu::Format::R8 }
    }
    fn pack(&mut self, r: &mut Rect) -> bool {
        self.rp.pack_rects(std::slice::from_mut(r));
        r.was_packed != 0
    }
}

/// A pinned block of page 0: where it is, and its pixels for reset_atlas().
struct Pinned {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    px: Vec<u8>,
}

/// Which of the glyph caches a glyph is remembered in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cache {
    /// by code point
    Glyphs,
    /// by glyph index, for what a shaper produced
    GGlyphs,
    /// ClearType glyphs, by code point
    LGlyphs,
}

/// How glyphs are turned into pixels. Stb (the default, every platform): `truetype`'s
/// outlines, unhinted, 2x horizontal oversampling. On Windows two more (font/dwrite.rs):
/// DirectWrite's hinted glyphs, greyscale, each put on whole device pixels; and the same
/// with ClearType's three subpixels (Direct3D 11 only; elsewhere it falls back to
/// DWrite). Widths and positions are the same in all three; only the ink differs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Raster {
    #[default]
    Stb,
    DWrite,
    DWriteClearType,
}

/// One glyph from the system's rasteriser: coverage, a byte a pixel or three (R, G, B)
/// when ClearType, with its box relative to the pen on the baseline.
#[derive(Clone, Debug, Default)]
pub(crate) struct SysGlyph {
    pub px: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub left: i32,
    pub top: i32,
}

/// The system rasteriser behind set_raster(): reached only through these, so a program
/// that never calls set_raster() links none of it.
pub(crate) struct SysRaster {
    /// one glyph of a face's bytes (`face_index` within a collection; `bold` 0 none, 1 a
    /// medium, 2 a bold) at an em size in px; None when the system has nothing
    #[allow(clippy::type_complexity)]
    pub glyph: fn(face_id: u32, data: &'static [u8], face_index: i32, gi: i32, em_px: f32, bold: i32, lcd: bool) -> Option<SysGlyph>,
    /// ClearType can be drawn now: the backend has the blend it needs
    pub lcd_ok: fn() -> bool,
}

pub(crate) struct Atlas {
    pub pages: Vec<Page>,
    white_x: i32,
    white_y: i32,
    /// the graphics generation the pages were made in
    generation: i32,
    glyphs: HashMap<u64, Rasterised>,
    gglyphs: HashMap<u64, Rasterised>,
    /// colour glyphs, by glyph index
    cglyphs: HashMap<u64, Rasterised>,
    /// distance-field glyphs, one size each
    sglyphs: HashMap<u64, Rasterised>,
    /// ClearType glyphs
    lglyphs: HashMap<u64, Rasterised>,
    scratch: Vec<u8>,
    /// counted by frame_begin(): what a page's last_used is compared with
    pub frame: u64,
    /// moved by every wipe
    pub epoch: u32,
    pinned: Vec<Pinned>,
    /// enable_sdf(): distance-field glyphs are made
    pub sdf: bool,
    /// set_raster(): the system's rasteriser when not Stb
    pub sys: Option<&'static SysRaster>,
    pub raster: Raster,
}

impl Default for Atlas {
    fn default() -> Atlas {
        Atlas {
            pages: Vec::new(),
            white_x: 0,
            white_y: 0,
            generation: -1,
            glyphs: HashMap::default(),
            gglyphs: HashMap::default(),
            cglyphs: HashMap::default(),
            sglyphs: HashMap::default(),
            lglyphs: HashMap::default(),
            scratch: Vec::new(),
            frame: 1,
            epoch: 1,
            pinned: Vec::new(),
            sdf: false,
            sys: None,
            raster: Raster::Stb,
        }
    }
}

/// A block of the first page that is never wiped, as it is this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AtlasBlock {
    pub tex: TextureId,
    /// the block's first texel's corner
    pub u0: f32,
    pub v0: f32,
    /// one texel, in uv
    pub du: f32,
    pub dv: f32,
}

/// What the atlas is costing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtlasStats {
    pub pages: i32,
    pub glyphs: i32,
    pub faces: i32,
    pub page_w: i32,
    pub page_h: i32,
}

/// An eighth of a pixel: what a size is rasterised at.
pub(crate) fn size_bucket(px: f32) -> u32 {
    f2u(px * 8.0 + 0.5)
}

/// face (16) | thickened (2) | eighth-pixel size (25) | code point (21).
fn glyph_key(face: u32, bucket: u32, cp: u32, bold: i32) -> u64 {
    ((face as u64) << 48) | (((bold & 3) as u64) << 46) | (((bucket & 0x1FF_FFFF) as u64) << 21) | (cp & 0x1F_FFFF) as u64
}

impl Atlas {
    /// The white block every solid primitive samples, packed into an empty first page.
    fn pack_white(&mut self) {
        let p = &mut self.pages[0];
        let mut r = Rect { w: 4 + GUTTER, h: 4 + GUTTER, ..Rect::default() };
        p.pack(&mut r);
        for y in 0..4 {
            let at = ((r.y + y) * PAGE_W + r.x) as usize;
            p.pix[at..at + 4].fill(255);
        }
        self.white_x = r.x;
        self.white_y = r.y;
    }

    /// A new page of the kind asked for: its index, or None at the limit.
    fn add_page(&mut self, color: bool) -> Option<usize> {
        let have = self.pages.iter().filter(|q| q.color == color).count();
        if have >= if color { MAX_COLOR_PAGES } else { MAX_PAGES } {
            return None;
        }
        self.pages.push(Page { tex: 0, pix: vec![0; (PAGE_W * PAGE_H) as usize * if color { 4 } else { 1 }], rp: Context::new(PAGE_W, PAGE_H, PAGE_W as usize), last_used: 0, color, dirty_y0: 0, dirty_y1: 0, wiped: false, baked: None });
        if self.pages.len() == 1 && !color {
            self.pack_white();
        }
        // straight away when there is a context; 0 if not, and sync_pages() picks it up
        let p = self.pages.last_mut().unwrap();
        p.tex = p.make_texture();
        Some(self.pages.len() - 1)
    }

    /// The atlas is full: the page drawn from longest ago -- never one drawn from in this
    /// frame, never the first -- is wiped and every glyph on it forgotten.
    fn evict_page(&mut self, color: bool) -> Option<usize> {
        let mut victim = 0;
        for i in 1..self.pages.len() {
            if self.pages[i].color != color || self.pages[i].last_used == self.frame {
                continue;
            }
            if victim == 0 || self.pages[i].last_used < self.pages[victim].last_used {
                victim = i;
            }
        }
        if victim == 0 {
            return None;
        }
        for cache in [&mut self.glyphs, &mut self.gglyphs, &mut self.cglyphs, &mut self.sglyphs, &mut self.lglyphs] {
            cache.retain(|_, g| g.page != victim as i32);
        }
        let p = &mut self.pages[victim];
        p.pix.fill(0);
        p.rp = Context::new(PAGE_W, PAGE_H, PAGE_W as usize);
        // cleared on the GPU as well, with the next flush
        p.dirty(0, PAGE_H);
        p.wiped = true;
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.epoch = 1;
        }
        Some(victim)
    }

    /// Makes sure every page has a texture, recreating them all after the graphics went.
    fn sync_pages(&mut self) {
        if gpu::generation() != self.generation {
            for p in &mut self.pages {
                p.tex = 0;
            }
            self.generation = gpu::generation();
        }
        if self.pages.is_empty() {
            self.add_page(false);
        }
        for p in &mut self.pages {
            if p.tex == 0 {
                p.tex = p.make_texture();
                if p.tex != 0 {
                    p.dirty_y0 = 0; // made from the pixels as they are now
                    p.dirty_y1 = 0;
                    p.wiped = false;
                }
            }
        }
    }

    /// A rectangle packed into a page that is not a colour page -- one that has room, a
    /// new one, or the one drawn from longest ago, wiped. `Err(true)`: no room this frame
    /// (nothing is remembered); `Err(false)`: it did not fit a fresh page either.
    fn place(&mut self, r: &mut Rect) -> Result<usize, bool> {
        for i in 0..self.pages.len() {
            if self.pages[i].color {
                continue;
            }
            if self.pages[i].pack(r) {
                return Ok(i);
            }
        }
        let p = self.add_page(false).or_else(|| self.evict_page(false)).ok_or(true)?;
        if !self.pages[p].pack(r) {
            return Err(false);
        }
        Ok(p)
    }

    /// A rectangle packed into a page of the kind asked for -- a new page, or the one
    /// drawn from longest ago wiped, when none has room. None: no room this frame.
    fn pack_rect(&mut self, r: &mut Rect, color: bool) -> Option<usize> {
        if self.pages.is_empty() {
            self.add_page(false);
        }
        for i in 0..self.pages.len() {
            if self.pages[i].color == color && self.pages[i].pack(r) {
                return Some(i);
            }
        }
        let p = self.add_page(color).or_else(|| self.evict_page(color))?;
        if self.pages[p].pack(r) { Some(p) } else { None }
    }

    fn cache(&mut self, c: Cache) -> &mut HashMap<u64, Rasterised> {
        match c {
            Cache::Glyphs => &mut self.glyphs,
            Cache::GGlyphs => &mut self.gglyphs,
            Cache::LGlyphs => &mut self.lglyphs,
        }
    }

    /// Hands the GPU every glyph rasterised since the last call: one upload per page that
    /// changed, of the rows that changed.
    pub(crate) fn flush_uploads(&mut self) {
        for p in &mut self.pages {
            if p.tex == 0 || p.dirty_y0 >= p.dirty_y1 {
                continue;
            }
            let (y0, h) = (p.dirty_y0, p.dirty_y1 - p.dirty_y0);
            let bpp = if p.color { 4 } else { 1 };
            // glyphs only added: no texel a glyph drawn before samples has changed
            quiet_texture_notes(!p.wiped);
            let from = (y0 * PAGE_W) as usize * bpp;
            gpu::update_texture(p.tex, 0, y0, PAGE_W, h, p.format(), &p.pix[from..from + (h * PAGE_W) as usize * bpp]);
            quiet_texture_notes(false);
            p.dirty_y0 = 0;
            p.dirty_y1 = 0;
            p.wiped = false;
        }
    }

    fn touch_page(&mut self, t: TextureId) {
        if t == 0 {
            return;
        }
        let frame = self.frame;
        if let Some(p) = self.pages.iter_mut().find(|p| p.tex == t) {
            p.last_used = frame;
        }
    }
}

impl Fonts {
    /// The glyph with index `gi` of `f` at a size bucket, thickened by `bold`, from the
    /// cache or rasterised now. A default (page -1, blank) one when it has no ink, or no
    /// room this frame.
    pub(crate) fn rasterise_gi(&mut self, f: FaceId, bucket: u32, gi: i32, bold: i32, k: u64, cache: Cache) -> Rasterised {
        if self.atlas.sys.is_some() && self.atlas.raster != Raster::Stb {
            return self.rasterise_sys(f, bucket, gi, bold, k, false, cache);
        }
        if let Some(g) = self.atlas.cache(cache).get(&k) {
            return *g;
        }
        let px = bucket as f32 / 8.0;
        let scale = self.scale_for(f, px);
        let mut g = Rasterised::default();

        let (x0, y0, x1, y1) = self.f(f).info.glyph_bitmap_box_subpixel(gi, scale * OVERSAMPLE as f32, scale, 0.0, 0.0);

        // Thickening is a horizontal smear over the oversampled bitmap, so the box has to
        // be that much wider. A medium is one step, its neighbour's ink at `partial`.
        let partial = if bold == 1 {
            let v = px * 0.06 * OVERSAMPLE as f32;
            if v < 1.0 { v } else { 1.0 }
        } else {
            1.0
        };
        let smear = if bold == 1 {
            1
        } else if bold != 0 {
            f2i(embolden_by(px, bold) * OVERSAMPLE as f32 + 0.5)
        } else {
            0
        };
        let w = (x1 - x0) + OVERSAMPLE - 1 + smear;
        let h = y1 - y0;
        if w - smear <= 0 || h <= 0 {
            // a space, or anything else with no ink
            self.atlas.cache(cache).insert(k, g);
            return g;
        }
        let mut r = Rect { w: w + GUTTER, h: h + GUTTER, ..Rect::default() };
        // bigger than a page: noted as blank once
        if r.w > PAGE_W || r.h > PAGE_H {
            self.atlas.cache(cache).insert(k, g);
            return g;
        }
        let page = match self.atlas.place(&mut r) {
            Ok(p) => p,
            // everything is in use by this very frame: nothing drawn, nothing remembered
            Err(true) => return Rasterised::default(),
            Err(false) => {
                self.atlas.cache(cache).insert(k, g);
                return g;
            }
        };
        self.atlas.pages[page].last_used = self.atlas.frame;

        let (wu, hu) = (w as usize, h as usize);
        if self.atlas.scratch.len() < wu * hu {
            self.atlas.scratch.resize(wu * hu, 0);
        }
        let face = &self.faces[f.0 as usize - 1];
        let scratch = &mut self.atlas.scratch;
        scratch[..wu * hu].fill(0);
        let (sub_x, sub_y) = face.info.make_glyph_bitmap_subpixel_prefilter(&mut scratch[..wu * hu], w - smear, h, w, scale * OVERSAMPLE as f32, scale, 0.0, 0.0, OVERSAMPLE, 1, gi);

        if smear > 0 {
            // the darkest the glyph is anywhere within `smear` to the left
            for y in 0..hu {
                let row = &mut scratch[y * wu..(y + 1) * wu];
                for x in (0..w).rev() {
                    let mut v = row[x as usize] as i32;
                    let mut k2 = 1;
                    while k2 <= smear && x - k2 >= 0 {
                        let src = row[(x - k2) as usize];
                        let n = if k2 == smear && partial < 1.0 { f2i(src as f32 * partial + 0.5) } else { src as i32 };
                        if n > v {
                            v = n;
                        }
                        k2 += 1;
                    }
                    row[x as usize] = v as u8;
                }
            }
        }

        let p = &mut self.atlas.pages[page];
        for y in 0..hu {
            let at = ((r.y + y as i32) * PAGE_W + r.x) as usize;
            p.pix[at..at + wu].copy_from_slice(&scratch[y * wu..(y + 1) * wu]);
        }
        p.dirty(r.y, r.y + h);

        // glyph boxes are relative to the top of the line; the ascent is rounded first
        let recip = 1.0 / OVERSAMPLE as f32;
        let baseline = self.baseline(f, px);
        g.page = page as i32;
        g.blank = false;
        g.x0 = x0 as f32 * recip + sub_x;
        g.y0 = y0 as f32 + sub_y + baseline;
        g.x1 = (x0 + w) as f32 * recip + sub_x;
        g.y1 = (y0 + h) as f32 + sub_y + baseline;
        g.u0 = r.x as f32 / PAGE_W as f32;
        g.v0 = r.y as f32 / PAGE_H as f32;
        g.u1 = (r.x + w) as f32 / PAGE_W as f32;
        g.v1 = (r.y + h) as f32 / PAGE_H as f32;
        self.atlas.cache(cache).insert(k, g);
        g
    }

    /// A glyph from the system's rasteriser: hinted, greyscale (kind 3, an R8 page) or
    /// ClearType (kind 4, an RGBA page). A default one when there is no room this frame; a
    /// blank one when the system had nothing (stb is not asked: the two would not match).
    #[allow(clippy::too_many_arguments)]
    fn rasterise_sys(&mut self, f: FaceId, bucket: u32, gi: i32, bold: i32, k: u64, lcd: bool, cache: Cache) -> Rasterised {
        if let Some(g) = self.atlas.cache(cache).get(&k) {
            return *g;
        }
        let Some(sys) = self.atlas.sys else {
            return Rasterised::default();
        };
        let px = bucket as f32 / 8.0;
        let scale = self.scale_for(f, px);
        let face = self.f(f);
        // the em in font units, from 'head' (unitsPerEm at 18)
        let upem = if face.info.head != 0 { truetype::ushort(face.data, face.info.head as i64 + 18) as i32 } else { 2048 };
        // which face of its file it is (a .ttc holds several)
        let fonts = truetype::get_number_of_fonts(face.data);
        let face_index = (0..fonts).find(|&i| truetype::get_font_offset_for_index(face.data, i) == face.info.fontstart).unwrap_or(0);
        let mut g = Rasterised::default();
        let sg = (sys.glyph)(face.id, face.data, face_index, gi, scale * upem as f32, bold, lcd).filter(|sg| sg.w > 0 && sg.h > 0);
        let Some(sg) = sg else {
            self.atlas.cache(cache).insert(k, g);
            return g;
        };
        let mut r = Rect { w: sg.w + GUTTER, h: sg.h + GUTTER, ..Rect::default() };
        if r.w > PAGE_W || r.h > PAGE_H {
            self.atlas.cache(cache).insert(k, g);
            return g;
        }
        let Some(page) = self.atlas.pack_rect(&mut r, lcd) else {
            return Rasterised::default();
        };
        let frame = self.atlas.frame;
        let p = &mut self.atlas.pages[page];
        p.last_used = frame;
        let w = sg.w as usize;
        for y in 0..sg.h as usize {
            let at = ((r.y + y as i32) * PAGE_W + r.x) as usize;
            if !lcd {
                p.pix[at..at + w].copy_from_slice(&sg.px[y * w..(y + 1) * w]);
                continue;
            }
            for x in 0..w {
                let s = &sg.px[(y * w + x) * 3..(y * w + x) * 3 + 3];
                p.pix[(at + x) * 4..(at + x) * 4 + 4].copy_from_slice(&[s[0], s[1], s[2], s[0].max(s[1]).max(s[2])]);
            }
        }
        p.dirty(r.y, r.y + sg.h);

        let baseline = self.baseline(f, px);
        g.page = page as i32;
        g.blank = false;
        g.kind = if lcd { 4 } else { 3 };
        g.x0 = sg.left as f32;
        g.x1 = (sg.left + sg.w) as f32;
        g.y0 = baseline + sg.top as f32;
        g.y1 = g.y0 + sg.h as f32;
        g.u0 = r.x as f32 / PAGE_W as f32;
        g.v0 = r.y as f32 / PAGE_H as f32;
        g.u1 = (r.x + sg.w) as f32 / PAGE_W as f32;
        g.v1 = (r.y + sg.h) as f32 / PAGE_H as f32;
        self.atlas.cache(cache).insert(k, g);
        g
    }

    /// The same glyph as ClearType (kind 4), for draw() under Variant::LcdText.
    pub(crate) fn rasterise_lcd(&mut self, f: FaceId, bucket: u32, cp: u32, bold: i32) -> Rasterised {
        let f = self.glyph_face(f, cp);
        let gi = self.glyph_index(f, cp);
        self.rasterise_sys(f, bucket, gi, bold, glyph_key(f.0, bucket, cp, bold), true, Cache::LGlyphs)
    }

    /// Installs the system rasteriser (or takes it away: None, back to stb), with the mode.
    #[cfg_attr(not(windows), allow(dead_code))] // no system rasteriser elsewhere yet
    pub(crate) fn set_sys_raster(&mut self, r: Option<&'static SysRaster>, mode: Raster) {
        let now = if r.is_some() { mode } else { Raster::Stb };
        let same = match (r, self.atlas.sys) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same && now == self.atlas.raster {
            return;
        }
        self.atlas.sys = r;
        self.atlas.raster = now;
        self.reset_atlas(); // every glyph drawn the other way
    }

    /// What is in force (Stb where the system's rasteriser is missing).
    pub fn raster(&self) -> Raster {
        self.atlas.raster
    }

    pub(crate) fn rasterise(&mut self, f: FaceId, bucket: u32, cp: u32, bold: i32) -> Rasterised {
        let f = self.glyph_face(f, cp);
        let gi = self.glyph_index(f, cp);
        self.rasterise_gi(f, bucket, gi, bold, glyph_key(f.0, bucket, cp, bold), Cache::Glyphs)
    }

    /// A colour glyph of a face that has colour tables: painted to a bitmap and packed
    /// into an RGBA page. kind 2 when this glyph has no colour form (it is drawn as a
    /// shape then); None when there is no room this frame.
    #[cfg(feature = "text-emoji")]
    pub(crate) fn rasterise_colour(&mut self, f: FaceId, bucket: u32, gid: i32) -> Option<Rasterised> {
        let k = glyph_key(f.0, bucket, gid as u32, 0);
        if let Some(g) = self.atlas.cglyphs.get(&k) {
            return Some(*g);
        }
        let px = bucket as f32 / 8.0;
        let mut g = Rasterised::default();
        let no_colour = |a: &mut Atlas, mut g: Rasterised| {
            g.kind = 2;
            a.cglyphs.insert(k, g);
            Some(g)
        };
        let Some(bm) = self.colour_render(f, gid, px) else {
            return no_colour(&mut self.atlas, g);
        };
        let mut r = Rect { w: bm.w + GUTTER, h: bm.h + GUTTER, ..Rect::default() };
        if r.w > PAGE_W || r.h > PAGE_H {
            return no_colour(&mut self.atlas, g);
        }
        let a = &mut self.atlas;
        if a.pages.is_empty() {
            a.add_page(false);
        }
        let mut page = None;
        for i in 0..a.pages.len() {
            if a.pages[i].color && a.pages[i].pack(&mut r) {
                page = Some(i);
                break;
            }
        }
        let page = match page {
            Some(p) => p,
            None => {
                let p = a.add_page(true).or_else(|| a.evict_page(true))?;
                if !a.pages[p].pack(&mut r) {
                    return no_colour(a, g);
                }
                p
            }
        };
        let frame = a.frame;
        let p = &mut a.pages[page];
        p.last_used = frame;
        // premultiplied on the page, as every texture is sampled
        let w = bm.w as usize;
        for y in 0..bm.h as usize {
            let at = ((r.y + y as i32) * PAGE_W + r.x) as usize * 4;
            crate::draw::premultiply_rgba(&bm.rgba[y * w * 4..(y + 1) * w * 4], &mut p.pix[at..at + w * 4]);
        }
        p.dirty(r.y, r.y + bm.h);

        let baseline = self.baseline(f, px);
        g.page = page as i32;
        g.blank = false;
        g.kind = 1;
        g.x0 = bm.left;
        g.y0 = baseline + bm.top;
        g.x1 = bm.left + bm.w as f32;
        g.y1 = g.y0 + bm.h as f32;
        g.u0 = r.x as f32 / PAGE_W as f32;
        g.v0 = r.y as f32 / PAGE_H as f32;
        g.u1 = (r.x + bm.w) as f32 / PAGE_W as f32;
        g.v1 = (r.y + bm.h) as f32 / PAGE_H as f32;
        self.atlas.cglyphs.insert(k, g);
        Some(g)
    }

    /// A glyph by its index (what a shaper produced), in the cache of its own.
    pub(crate) fn rasterise_gid(&mut self, f: FaceId, bucket: u32, gid: i32, bold: i32) -> Rasterised {
        self.rasterise_gi(f, bucket, gid, bold, glyph_key(f.0, bucket, gid as u32, bold), Cache::GGlyphs)
    }

    /// A distance-field glyph: one picture at SDF_PX whatever size it is drawn at, its box
    /// from the pen on the baseline.
    pub(crate) fn rasterise_sdf(&mut self, f: FaceId, cp: u32, bold: i32) -> Rasterised {
        let f = self.glyph_face(f, cp);
        let k = glyph_key(f.0, 0, cp, bold);
        if let Some(g) = self.atlas.sglyphs.get(&k) {
            return *g;
        }
        let mut g = Rasterised::default();
        let scale = self.scale_for(f, SDF_PX);
        let gi = self.glyph_index(f, cp);
        let made = truetype::get_glyph_sdf(&self.f(f).info, scale, gi, SDF_PAD, 128, SDF_SCALE);
        let Some((bm, w, h, xoff, yoff)) = made.filter(|m| m.1 > 0 && m.2 > 0 && m.1 + GUTTER <= PAGE_W && m.2 + GUTTER <= PAGE_H) else {
            self.atlas.sglyphs.insert(k, g); // no ink: a space
            return g;
        };
        let mut r = Rect { w: w + GUTTER, h: h + GUTTER, ..Rect::default() };
        // no room this frame: nothing drawn, and asked again next frame
        let Ok(page) = self.atlas.place(&mut r) else {
            return Rasterised::default();
        };
        let frame = self.atlas.frame;
        let p = &mut self.atlas.pages[page];
        p.last_used = frame;

        // a face with no bold of its own is thickened by moving its outline out
        let grow = if bold != 0 { f2i(embolden_by(SDF_PX, bold) * 0.5 * SDF_SCALE + 0.5) } else { 0 };
        for y in 0..h as usize {
            let at = ((r.y + y as i32) * PAGE_W + r.x) as usize;
            for x in 0..w as usize {
                let v = bm[y * w as usize + x] as i32 + grow;
                p.pix[at + x] = if v > 255 { 255 } else { v as u8 };
            }
        }
        p.dirty(r.y, r.y + h);

        g.page = page as i32;
        g.blank = false;
        g.x0 = xoff as f32;
        g.y0 = yoff as f32;
        g.x1 = (xoff + w) as f32;
        g.y1 = (yoff + h) as f32;
        g.u0 = r.x as f32 / PAGE_W as f32;
        g.v0 = r.y as f32 / PAGE_H as f32;
        g.u1 = (r.x + w) as f32 / PAGE_W as f32;
        g.v1 = (r.y + h) as f32 / PAGE_H as f32;
        self.atlas.sglyphs.insert(k, g);
        g
    }

    /// Distance-field glyphs on (DIL's use_sdf_text(), dil_text_sdf.cpp): `Style::sdf`
    /// draws them from now on.
    pub fn enable_sdf(&mut self) {
        self.atlas.sdf = true;
    }

    /// Moves whenever a page is wiped to make room.
    pub fn atlas_epoch(&self) -> u32 {
        self.atlas.epoch
    }

    pub fn flush_uploads(&mut self) {
        self.atlas.flush_uploads();
    }

    /// A block of the first page that is never wiped: w x h one-channel pixels, copied.
    /// Its id, or None when the page has no room left.
    pub fn pinned_block(&mut self, w: i32, h: i32, pixels: &[u8]) -> Option<i32> {
        let a = &mut self.atlas;
        if w <= 0 || h <= 0 || pixels.len() < (w * h) as usize {
            return None;
        }
        if a.pages.is_empty() {
            a.add_page(false);
        }
        if a.pages.is_empty() || a.pages[0].color {
            return None;
        }
        let p = &mut a.pages[0];
        let mut r = Rect { w: w + GUTTER, h: h + GUTTER, ..Rect::default() };
        if !p.pack(&mut r) {
            return None;
        }
        for y in 0..h {
            let at = ((r.y + y) * PAGE_W + r.x) as usize;
            p.pix[at..at + w as usize].copy_from_slice(&pixels[(y * w) as usize..((y + 1) * w) as usize]);
        }
        p.dirty(r.y, r.y + h);
        a.pinned.push(Pinned { x: r.x, y: r.y, w, h, px: pixels[..(w * h) as usize].to_vec() });
        Some(a.pinned.len() as i32 - 1)
    }

    /// The block's coordinates this frame.
    pub fn pinned_block_at(&mut self, id: i32) -> Option<AtlasBlock> {
        let a = &mut self.atlas;
        if id < 0 || id as usize >= a.pinned.len() || a.pages.is_empty() || a.pages[0].tex == 0 {
            return None;
        }
        let b = &a.pinned[id as usize];
        if b.x < 0 || b.y < 0 {
            return None; // reset_atlas() found it no room
        }
        a.pages[0].last_used = a.frame;
        Some(AtlasBlock { tex: a.pages[0].tex, u0: b.x as f32 / PAGE_W as f32, v0: b.y as f32 / PAGE_H as f32, du: 1.0 / PAGE_W as f32, dv: 1.0 / PAGE_H as f32 })
    }

    /// Called once at the top of a frame: makes sure a page exists, publishes its white
    /// pixel to draw_shared(), and hands the GPU whatever was rasterised since.
    pub fn frame_begin(&mut self) {
        let a = &mut self.atlas;
        a.frame += 1;
        a.sync_pages();
        a.flush_uploads();
        let white = a.pages.first().map(|p| (p.tex, Vec2 { x: (a.white_x as f32 + 2.0) / PAGE_W as f32, y: (a.white_y as f32 + 2.0) / PAGE_H as f32 }));
        set_draw_shared(|sh| {
            // every backend hands over what was rasterised before it draws
            sh.before_render = Some(flush_uploads);
            sh.touch_texture = Some(touch_page);
            if let Some((tex, uv)) = white {
                sh.white_tex = tex;
                sh.white_uv = uv;
            }
        });
    }

    /// Forgets every glyph and wipes every page; the white block and the pinned blocks are
    /// packed again (their ids stay valid). Moves atlas_epoch().
    pub fn reset_atlas(&mut self) {
        let a = &mut self.atlas;
        a.glyphs.clear();
        a.gglyphs.clear();
        a.cglyphs.clear();
        a.sglyphs.clear();
        a.lglyphs.clear();
        for i in 0..a.pages.len() {
            let p = &mut a.pages[i];
            if p.baked.take().is_some() {
                // every glyph is to be made again, at another size perhaps: the page
                // becomes an ordinary one, in memory
                p.pix = vec![0; (PAGE_W * PAGE_H) as usize];
                gpu::destroy_texture(p.tex);
                p.tex = 0;
            }
            p.pix.fill(0);
            p.rp = Context::new(PAGE_W, PAGE_H, PAGE_W as usize);
            p.dirty(0, PAGE_H);
            p.wiped = true;
            if i != 0 || p.color {
                continue;
            }
            // page 0 as add_page() first made it, then every pinned block again, in order
            a.pack_white();
            let p = &mut a.pages[0];
            for b in &mut a.pinned {
                let mut q = Rect { w: b.w + GUTTER, h: b.h + GUTTER, ..Rect::default() };
                if !p.pack(&mut q) {
                    b.x = -1;
                    b.y = -1;
                    continue;
                }
                b.x = q.x;
                b.y = q.y;
                for y in 0..b.h {
                    let at = ((q.y + y) * PAGE_W + q.x) as usize;
                    p.pix[at..at + b.w as usize].copy_from_slice(&b.px[(y * b.w) as usize..((y + 1) * b.w) as usize]);
                }
            }
        }
        a.epoch = a.epoch.wrapping_add(1);
        if a.epoch == 0 {
            a.epoch = 1;
        }
    }

    /// The graphics context went away: every page has to be uploaded again.
    pub fn graphics_lost(&mut self) {
        for p in &mut self.atlas.pages {
            p.tex = 0;
        }
        self.atlas.generation = -1;
        set_draw_shared(|sh| sh.white_tex = 0);
    }

    pub fn atlas_stats(&self) -> AtlasStats {
        let a = &self.atlas;
        AtlasStats { pages: a.pages.len() as i32, glyphs: (a.glyphs.len() + a.gglyphs.len() + a.cglyphs.len()) as i32, faces: self.faces.len() as i32, page_w: PAGE_W, page_h: PAGE_H }
    }

    /// A page's texture and size, for the parity check and the inspector.
    pub fn atlas_page(&self, i: usize) -> Option<(TextureId, bool, &[u8])> {
        self.atlas.pages.get(i).map(|p| (p.tex, p.color, p.pixels()))
    }
}

fn touch_page(t: TextureId) {
    with(|s| s.atlas.touch_page(t));
}

// ---- DIL's free functions ----

pub fn frame_begin() {
    with(|s| s.frame_begin());
}
pub fn graphics_lost() {
    with(|s| s.graphics_lost());
}
pub fn atlas_epoch() -> u32 {
    with(|s| s.atlas_epoch())
}
pub fn reset_atlas() {
    with(|s| s.reset_atlas());
}
pub fn flush_uploads() {
    with(|s| s.flush_uploads());
}
pub fn pinned_block(w: i32, h: i32, pixels: &[u8]) -> Option<i32> {
    with(|s| s.pinned_block(w, h, pixels))
}
pub fn pinned_block_at(id: i32) -> Option<AtlasBlock> {
    with(|s| s.pinned_block_at(id))
}
/// [`Fonts::write_baked`], for the calling thread's fonts.
pub fn write_baked(whole_sets: bool) -> Option<Vec<u8>> {
    with(|f| f.write_baked(whole_sets))
}
/// [`Fonts::adopt_baked`], for the calling thread's fonts.
pub fn adopt_baked(data: &'static [u8]) -> bool {
    with(|f| f.adopt_baked(data))
}
/// [`Fonts::baked_pages`], for the calling thread's fonts.
pub fn baked_pages() -> i32 {
    with(|f| f.baked_pages())
}
pub fn atlas_stats() -> AtlasStats {
    with(|s| s.atlas_stats())
}
pub fn enable_sdf() {
    with(|s| s.enable_sdf());
}
pub fn raster() -> Raster {
    with(|s| s.raster())
}
