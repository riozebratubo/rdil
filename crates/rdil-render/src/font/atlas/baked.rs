//! Glyphs made ahead of time, for a device short of memory (DIL's font::write_baked() and
//! adopt_baked(), and its file: dil/render/dil_font_baked.h).
//!
//! The first page of the atlas -- its pixels, and where each glyph on it is -- written out
//! by a run of the app somewhere with memory to spare, carried in the device's program and
//! drawn from where it lies: under the software renderer the page then costs no memory,
//! and its glyphs no time. A glyph the run never drew is made on the device as it always
//! was, on a page of its own.
//!
//! The file is DIL's, byte for byte, so that one written by either is read by both: a
//! header, a block a face (the numbers laying text out takes, which a DIL build with no
//! TrueType code reads in a font file's place), one entry a glyph, the page's pixels. All
//! little-endian.

use super::{Atlas, Cache, PAGE_H, PAGE_W, Page, Rasterised};
use crate::font::{FaceId, Fonts, be16};
use crate::rect_pack::{Context, Rect};

const MAGIC: u32 = 0x474C_4944; // "DILG"
const VERSION: u32 = 2;
const HEAD: usize = 40;
const FACE_HEAD: usize = 48;
const GLYPH: usize = 44;

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn get32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn getf(d: &[u8], at: usize) -> f32 {
    f32::from_bits(get32(d, at))
}

impl Fonts {
    /// The page as it is now, as a file's bytes. None when there is no page. `whole_sets`:
    /// first, every character each face has, at every size and weight the run drew any of
    /// it in -- so a number the run never showed is there too. For faces cut to what the
    /// app writes; a whole face's set would not fit a page.
    pub fn write_baked(&mut self, whole_sets: bool) -> Option<Vec<u8>> {
        if self.atlas.pages.is_empty() || self.atlas.pages[0].color {
            return None;
        }
        if whole_sets && self.atlas.pages[0].baked.is_none() {
            // face, weight and size of every glyph drawn: the key without its code point
            let mut sets: Vec<u64> = self.atlas.glyphs.iter().filter(|(_, g)| g.kind == 0).map(|(k, _)| k >> 21).collect();
            sets.sort_unstable();
            sets.dedup();
            for set in sets {
                let f = FaceId((set >> 27) as u32);
                if self.face(f).is_none() {
                    continue;
                }
                let (bucket, bold) = ((set & 0x1FF_FFFF) as u32, ((set >> 25) & 3) as i32);
                for cp in 0x21..0x3000u32 {
                    if self.f(f).info.find_glyph_index(cp as i32) != 0 {
                        self.rasterise(f, bucket, cp, bold);
                    }
                }
            }
        }
        let a = &self.atlas;
        let mut rows: Vec<(u64, Rasterised)> = a.glyphs.iter().filter(|(_, g)| (g.page == 0 || g.blank) && g.kind == 0).map(|(k, g)| (*k, *g)).collect();
        // (in the keys' order, so that the same run writes the same file)
        rows.sort_unstable_by_key(|r| r.0);
        let mut out = Vec::new();
        for v in [MAGIC, VERSION, PAGE_W as u32, PAGE_H as u32, a.white_x as u32, a.white_y as u32, self.faces.len() as u32, rows.len() as u32, 0, 0] {
            put32(&mut out, v);
        }
        for i in 0..self.faces.len() {
            let id = FaceId(i as u32 + 1);
            // what laying text out asks of the face: every character it has from the space
            // up to the CJK blocks, with its advance, and every pair among them that kerns
            let weight = self.registry.iter().find(|r| r.face == id).map_or_else(|| self.face_style(id).0, |r| r.weight);
            let mut cps: Vec<(u32, i32)> = Vec::new();
            for cp in (0x20..0x3000u32).chain([0xFFFD]) {
                let gi = self.f(id).info.find_glyph_index(cp as i32);
                if gi != 0 {
                    cps.push((cp, gi));
                }
            }
            let advs: Vec<u16> = cps.iter().map(|&(_, gi)| self.advance_unscaled(id, gi).clamp(0, 65535) as u16).collect();
            let mut pairs: Vec<(u16, u16, i16)> = Vec::new();
            if self.f(id).kern_src != 0 {
                for a in 0..cps.len() {
                    if !self.f(id).starts_pair(cps[a].1) {
                        continue;
                    }
                    for b in 0..cps.len() {
                        let k = self.f(id).kern_units(cps[a].1, cps[b].1);
                        if k != 0 {
                            pairs.push((a as u16 + 1, b as u16 + 1, k));
                        }
                    }
                }
            }
            let f = self.f(id);
            let upem = (1.0 / f.info.scale_for_mapping_em_to_pixels(1.0) + 0.5) as u32;
            let (mut has_post, mut under_pos, mut under_thick) = (0u32, 0i32, 0i32);
            if let Some((post, len)) = f.table_span(b"post")
                && len >= 12
            {
                has_post = 1;
                under_pos = (be16(f.data, post + 8) as u16 as i16) as i32;
                under_thick = (be16(f.data, post + 10) as u16 as i16) as i32;
            }
            let bytes = FACE_HEAD + cps.len() * 8 + pairs.len() * 8;
            for v in [bytes as u32, f.data.len() as u32, weight as u32, upem, f.asc_u as u32, f.desc_u as u32, f.gap_u as u32, under_pos as u32, under_thick as u32, has_post, cps.len() as u32, pairs.len() as u32] {
                put32(&mut out, v);
            }
            for (i, &(cp, _)) in cps.iter().enumerate() {
                put32(&mut out, cp);
                out.extend_from_slice(&advs[i].to_le_bytes());
                out.extend_from_slice(&[0, 0]);
            }
            for &(g1, g2, k) in &pairs {
                out.extend_from_slice(&g1.to_le_bytes());
                out.extend_from_slice(&g2.to_le_bytes());
                out.extend_from_slice(&k.to_le_bytes());
                out.extend_from_slice(&[0, 0]);
            }
        }
        for (k, g) in &rows {
            put32(&mut out, *k as u32);
            put32(&mut out, (*k >> 32) as u32);
            for v in [g.u0, g.v0, g.u1, g.v1, g.x0, g.y0, g.x1, g.y1] {
                put32(&mut out, v.to_bits());
            }
            put32(&mut out, g.blank as u32 | ((g.kind as u32) << 8));
        }
        out.extend_from_slice(self.atlas.pages[0].pixels());
        Some(out)
    }

    /// Before the first frame and after every face is loaded, in the order they were when
    /// the page was written. False, with the reason logged and nothing changed, when it is
    /// not this build's page: another page size, other faces, a page already there.
    pub fn adopt_baked(&mut self, data: &'static [u8]) -> bool {
        let refuse = |why: &str| {
            rdil_core::log::error("rdil", &format!("baked glyphs: {why}; they are made here instead"));
            false
        };
        if data.len() < HEAD || get32(data, 0) != MAGIC || get32(data, 4) != VERSION {
            return refuse("not a file this build reads");
        }
        let (faces, glyphs) = (get32(data, 24) as usize, get32(data, 28) as usize);
        if get32(data, 8) != PAGE_W as u32 || get32(data, 12) != PAGE_H as u32 || !self.atlas.pages.is_empty() {
            return refuse("for another page size, or adopted too late");
        }
        if faces != self.faces.len() {
            return refuse("made from other fonts than the program's");
        }
        // the faces' blocks: every one inside the file, and made from the font this one is
        let mut at = HEAD;
        for f in &self.faces {
            if at + FACE_HEAD > data.len() {
                return refuse("cut short");
            }
            let bytes = get32(data, at) as usize;
            if bytes < FACE_HEAD || bytes % 4 != 0 || bytes > data.len() - at {
                return refuse("cut short");
            }
            if get32(data, at + 4) as usize != f.data.len() {
                return refuse("made from other fonts than the program's");
            }
            at += bytes;
        }
        let page_bytes = (PAGE_W * PAGE_H) as usize;
        if (data.len() - at) / GLYPH < glyphs || data.len() - at - glyphs * GLYPH < page_bytes {
            return refuse("cut short");
        }
        let pixels = &data[at + glyphs * GLYPH..][..page_bytes];
        // full, to everything that packs: nothing can be written to it
        let mut rp = Context::new(PAGE_W, PAGE_H, PAGE_W as usize);
        rp.pack_rects(std::slice::from_mut(&mut Rect { w: PAGE_W, h: PAGE_H, ..Rect::default() }));
        let mut page = Page { tex: 0, pix: Vec::new(), rp, last_used: 0, color: false, dirty_y0: 0, dirty_y1: 0, wiped: false, baked: Some(pixels) };
        page.tex = page.make_texture();
        let a: &mut Atlas = &mut self.atlas;
        a.pages.push(page);
        a.white_x = get32(data, 16) as i32;
        a.white_y = get32(data, 20) as i32;
        for i in 0..glyphs {
            let r = at + i * GLYPH;
            let key = get32(data, r) as u64 | ((get32(data, r + 4) as u64) << 32);
            let flags = get32(data, r + 40);
            let blank = flags & 1 != 0;
            let g = Rasterised { page: if blank { -1 } else { 0 }, u0: getf(data, r + 8), v0: getf(data, r + 12), u1: getf(data, r + 16), v1: getf(data, r + 20), x0: getf(data, r + 24), y0: getf(data, r + 28), x1: getf(data, r + 32), y1: getf(data, r + 36), blank, kind: (flags >> 8) as u8 };
            a.cache(Cache::Glyphs).insert(key, g);
        }
        true
    }

    /// How many of the atlas's pages are drawn from where they were adopted.
    pub fn baked_pages(&self) -> i32 {
        self.atlas.pages.iter().filter(|p| p.baked.is_some()).count() as i32
    }
}
