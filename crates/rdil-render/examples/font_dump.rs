//! rdil's side of the font parity check (tools/font-parity/run.ps1): the same lines as
//! font_dump.cpp prints with DIL's stb, from rdil-render's truetype and rect_pack. See
//! font_dump.cpp for what each line holds.

use rdil_render::rect_pack::{Context, Rect};
use rdil_render::truetype::*;
use std::io::{BufRead, Write};

struct Hash {
    h: u64,
    n: u64,
}

impl Hash {
    fn new() -> Hash {
        Hash { h: 1469598103934665603, n: 0 }
    }
    fn bytes(&mut self, b: &[u8]) {
        for &c in b {
            self.h ^= c as u64;
            self.h = self.h.wrapping_mul(1099511628211);
        }
        self.n += b.len() as u64;
    }
    fn i(&mut self, v: i32) {
        self.bytes(&v.to_le_bytes());
    }
    fn f(&mut self, v: f32) {
        self.bytes(&v.to_bits().to_le_bytes());
    }
    fn text(&self, tag: &str) -> String {
        format!("\t{tag} {}:{:016x}", self.n, self.h)
    }
}

fn sample(n: i32, most: i32) -> Vec<i32> {
    if n <= most { (0..n).collect() } else { (0..most).map(|i| (i as i64 * n as i64 / most as i64) as i32).collect() }
}

fn face(data: &[u8], index: i32) -> String {
    let off = get_font_offset_for_index(data, index);
    let Some(info) = (if off < 0 { None } else { FontInfo::new(data, off) }) else {
        return "\tinit-failed".into();
    };
    let mut line = String::new();
    let [mut ih, mut c, mut m, mut s, mut k, mut b, mut p, mut d, mut r] = std::array::from_fn(|_| Hash::new());
    ih.i(off);
    ih.i(info.num_glyphs);
    for v in [info.loca, info.head, info.glyf, info.hhea, info.hmtx, info.kern, info.gpos, info.index_map] {
        ih.i(v as i32);
    }
    ih.i(info.index_to_loc_format);
    ih.i(info.cff_size());
    let (a, de, g) = info.font_v_metrics();
    ih.i(a);
    ih.i(de);
    ih.i(g);
    let (x0, y0, x1, y1) = info.font_bounding_box();
    for v in [x0, y0, x1, y1] {
        ih.i(v);
    }
    ih.f(info.scale_for_pixel_height(16.0));
    ih.f(info.scale_for_mapping_em_to_pixels(16.0));
    for nid in 0..7 {
        let plats = [[PLATFORM_ID_MICROSOFT, MS_EID_UNICODE_BMP, MS_LANG_ENGLISH], [PLATFORM_ID_MAC, MAC_EID_ROMAN, MAC_LANG_ENGLISH], [PLATFORM_ID_MICROSOFT, 0, MS_LANG_ENGLISH]];
        for pl in plats {
            match info.font_name_string(pl[0], pl[1], pl[2], nid) {
                Some(sv) => {
                    ih.i(sv.len() as i32);
                    ih.bytes(sv);
                }
                None => ih.i(-1),
            }
        }
    }
    line += &ih.text("I");

    for cp in 0..0x3000 {
        c.i(info.find_glyph_index(cp));
    }
    let mut cp = 0x3000;
    while cp <= 0x10FFFF {
        c.i(info.find_glyph_index(cp));
        cp += 97;
    }
    line += &c.text("C");

    let glyphs = sample(info.num_glyphs, 300);
    for &gi in &glyphs {
        let (adv, lsb) = info.glyph_h_metrics(gi);
        m.i(adv);
        m.i(lsb);
        let bx = info.glyph_box(gi);
        m.i(bx.is_some() as i32);
        let (bx0, by0, bx1, by1) = bx.unwrap_or((0, 0, 0, 0));
        for v in [bx0, by0, bx1, by1] {
            m.i(v);
        }
        m.i(info.is_glyph_empty(gi) as i32);
        let v = info.glyph_shape(gi);
        if std::env::var_os("FONT_DUMP_DETAIL").is_some() {
            let pts: String = v.iter().map(|q| format!(" {}:{},{},{},{}", q.kind, q.x, q.y, q.cx, q.cy)).collect();
            eprintln!("S {gi} {}{pts}", v.len());
        }
        s.i(v.len() as i32);
        for q in &v {
            for x in [q.x as i32, q.y as i32, q.cx as i32, q.cy as i32, q.cx1 as i32, q.cy1 as i32, q.kind as i32] {
                s.i(x);
            }
        }
    }
    line += &m.text("M");
    line += &s.text("S");

    let kg = sample(info.num_glyphs, 60);
    for &g1 in &kg {
        for &g2 in &kg {
            k.i(info.glyph_kern_advance(g1, g2));
            k.i(info.glyph_kern_info_advance(g1, g2));
            k.i(info.glyph_gpos_info_advance(g1, g2));
        }
    }
    for c1 in 'A' as i32..='z' as i32 {
        for c2 in 'A' as i32..='z' as i32 {
            k.i(info.glyph_kern_advance(info.find_glyph_index(c1), info.find_glyph_index(c2)));
        }
    }
    line += &k.text("K");

    let mut rp = Context::new(1024, 1024, 1024);
    for px in [11.0f32, 14.5, 20.0, 33.0] {
        let scale = info.scale_for_mapping_em_to_pixels(px);
        for &gi in &glyphs {
            let (bx0, by0, bx1, by1) = info.glyph_bitmap_box_subpixel(gi, scale * 2.0, scale, 0.0, 0.0);
            for v in [bx0, by0, bx1, by1] {
                b.i(v);
            }
            let (w, h) = (bx1 - bx0 + 1, by1 - by0);
            if w <= 1 || h <= 0 || w > 4096 || h > 4096 {
                continue;
            }
            let mut pxs = vec![0u8; (w * h) as usize];
            let (sx, sy) = info.make_glyph_bitmap_subpixel_prefilter(&mut pxs, w, h, w, scale * 2.0, scale, 0.0, 0.0, 2, 1, gi);
            b.f(sx);
            b.f(sy);
            b.bytes(&pxs);
            let mut rr = [Rect { id: gi, w: w + 1, h: h + 1, ..Rect::default() }];
            r.i(rp.pack_rects(&mut rr) as i32);
            r.i(rr[0].x);
            r.i(rr[0].y);
            r.i(rr[0].was_packed);
            if rr[0].was_packed == 0 {
                rp = Context::new(1024, 1024, 1024);
            }
        }
    }
    line += &b.text("B");
    line += &r.text("R");

    let ps = info.scale_for_mapping_em_to_pixels(17.0);
    for &gi in &glyphs {
        let (bm, w, h, xo, yo) = info.glyph_bitmap_subpixel(ps, ps, 0.3, 0.6, gi).unwrap_or_default();
        for v in [w, h, xo, yo] {
            p.i(v);
        }
        p.i(!bm.is_empty() as i32);
        p.bytes(&bm);
        if std::env::var_os("FONT_DUMP_DETAIL").is_some() {
            let mut one = Hash::new();
            one.bytes(&bm);
            eprintln!("P {gi} {w} {h} {xo} {yo} {}", &one.text("")[1..]);
        }
    }
    line += &p.text("P");

    let ss = info.scale_for_pixel_height(48.0);
    for gi in sample(info.num_glyphs, 24) {
        match get_glyph_sdf(&info, ss, gi, 6, 128, 128.0 / 6.0) {
            Some((sdf, w, h, xo, yo)) => {
                d.i(1);
                for v in [w, h, xo, yo] {
                    d.i(v);
                }
                d.bytes(&sdf);
            }
            None => d.i(0),
        }
    }
    line += &d.text("D");
    line
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for path in stdin.lock().lines() {
        let path = path.unwrap_or_default();
        let path = path.trim_end_matches('\r').trim_start_matches('\u{feff}').to_string();
        if path.is_empty() {
            continue;
        }
        let Ok(data) = std::fs::read(&path) else {
            let _ = writeln!(out, "{path}\tunreadable");
            continue;
        };
        let n = get_number_of_fonts(&data);
        let mut line = format!("{path}\tfonts {n}");
        for i in 0..n.min(4) {
            line += &format!("\n{path}#{i}{}", face(&data, i));
        }
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}
