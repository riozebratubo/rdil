//! The font ops of draw_run.rs: rdil-render's `font` through the same ops as
//! tools/draw-parity/font_ops.inc runs DIL's dil_font.cpp through. Text and family names
//! come as hex ("-" is empty), a face as its number in the script's f_load order (0 none).

use super::{Args, Hash, Run};
use rdil_render::draw::draw_shared;
#[cfg(not(any(feature = "gl", feature = "d3d11", feature = "vulkan")))]
use rdil_render::draw::texture_version;
use rdil_render::font::{self, EditLine, Elide, FaceId, Fonts, Layout, Raster, Smoothing, Span, Style, Wrap};
use std::cell::RefCell;

pub struct FontRun {
    faces: Vec<FaceId>,
    st: Style,
    spans: Vec<Span>,
    text: Vec<u8>,
    cps: Vec<u32>,
    lay: Layout,
    edit: EditLine,
}

impl Default for FontRun {
    fn default() -> FontRun {
        FontRun { faces: vec![FaceId::NONE], st: Style::default(), spans: Vec::new(), text: Vec::new(), cps: Vec::new(), lay: Layout::default(), edit: EditLine::default() }
    }
}

thread_local! {
    /// What a script's resolver and fallback loader answer from (f_pool).
    static POOL: RefCell<Vec<FaceId>> = const { RefCell::new(Vec::new()) };
}

fn test_resolver(_: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId {
    POOL.with(|p| {
        let p = p.borrow();
        if p.is_empty() || (italic && weight > 600) {
            return FaceId::NONE;
        }
        p[(family.len() + (weight / 100) as usize) % p.len()]
    })
}

fn test_fallback(_: &mut Fonts, cp: u32) -> FaceId {
    POOL.with(|p| {
        let p = p.borrow();
        if p.is_empty() || cp & 3 == 0 {
            return FaceId::NONE;
        }
        p[cp as usize % p.len()]
    })
}

fn hex(a: &mut Args) -> Vec<u8> {
    let s = a.s();
    if s == "-" {
        return Vec::new();
    }
    let b = s.as_bytes();
    (0..b.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0)).collect()
}

fn hex_str(a: &mut Args) -> String {
    String::from_utf8_lossy(&hex(a)).into_owned()
}

fn rstr(r: &mut Hash, s: &[u8]) {
    r.i(s.len() as i32);
    r.bytes(s);
}

fn rlayout(r: &mut Hash, l: &Layout) {
    r.i(l.lines.len() as i32);
    for ln in &l.lines {
        r.u64(ln.from as u64);
        r.u64(ln.to as u64);
        r.u64(ln.from2 as u64);
        r.u64(ln.to2 as u64);
        r.f(ln.width);
        r.i(ln.ellipsis as i32);
        r.i(ln.hyphen as i32);
        r.i(ln.cx as i32);
        r.f(ln.top);
        r.f(ln.base);
        r.f(ln.h);
        r.i(ln.rtl as i32);
        r.u32(ln.g_from);
        r.u32(ln.g_to);
        r.u32(ln.c_from);
        r.u32(ln.c_to);
    }
    r.f(l.w);
    r.f(l.h);
    r.i(l.truncated as i32);
    // what the complex lines are made of
    r.i(l.glyphs.len() as i32);
    for g in &l.glyphs {
        r.u32(g.face.0);
        r.u32(g.gid);
        r.f(g.x);
        r.f(g.y);
        r.f(g.px);
        r.f(g.asc);
        r.f(g.below);
        r.u32(g.byte);
        r.i(g.bold as i32);
        r.i(g.slant as i32);
        r.i(g.blank as i32);
    }
    r.i(l.clusters.len() as i32);
    for c in &l.clusters {
        r.u32(c.byte_from);
        r.u32(c.byte_to);
        r.f(c.x0);
        r.f(c.x1);
        r.i(c.rtl as i32);
        r.i(c.level as i32);
    }
}

fn wrap_of(n: i64) -> Wrap {
    match n {
        1 => Wrap::Word,
        2 => Wrap::Anywhere,
        3 => Wrap::WordOrAny,
        _ => Wrap::None,
    }
}

fn elide_of(n: i64) -> Elide {
    match n {
        1 => Elide::Left,
        2 => Elide::Right,
        3 => Elide::Middle,
        4 => Elide::MiddleStart,
        5 => Elide::MiddleEnd,
        _ => Elide::None,
    }
}

impl Run {
    fn face(&self, a: &mut Args) -> FaceId {
        let i = a.n() as usize;
        self.fo.faces.get(i).copied().unwrap_or(FaceId::NONE)
    }

    pub fn font_op(&mut self, name: &str, a: &mut Args) -> bool {
        match name {
            "f_fresh" => {
                font::set_em_sizes(false);
                font::set_kerning(true);
                font::set_resolver(None);
                font::set_fallback_loader(None);
                font::set_default(FaceId::NONE, 16.0);
                font::set_default_family("");
                font::set_style_family("");
                font::set_app_font("", 0.0);
                font::set_frame_scale(1.0);
                font::set_raster(Raster::Stb);
                font::set_smoothing(Smoothing::Classic);
                font::reset_atlas();
            }
            "f_load" => {
                let f = font::load_file(&hex_str(a));
                self.fo.faces.push(f);
                self.r.u32(f.0);
            }
            "f_load_mem" => {
                let path = hex_str(a);
                let keep = a.n() as usize;
                let mut bytes = std::fs::read(&path).unwrap_or_default();
                if keep > 0 && keep < bytes.len() {
                    bytes.truncate(keep);
                }
                let f = font::load_memory_copy(&bytes);
                self.fo.faces.push(f);
                self.r.u32(f.0);
            }
            "f_named" => {
                let (nm, path) = (hex_str(a), hex_str(a));
                let bytes = std::fs::read(&path).unwrap_or_default();
                self.r.u32(font::find_named(&nm).0);
                let f = font::load_named(&nm, &bytes);
                self.fo.faces.push(f);
                self.r.u32(f.0);
                self.r.u32(font::find_named(&nm).0);
            }
            "f_reg" => {
                let fam = hex_str(a);
                let (w, it) = (a.n() as i32, a.n() != 0);
                font::register_face(&fam, w, it, self.face(a));
                self.r.u32(font::generation());
            }
            "f_default" => {
                let f = self.face(a);
                font::set_default(f, a.f());
                self.r.u32(font::default_face().0);
                self.r.f(font::default_size());
            }
            "f_default_scale" => font::set_default_scale(a.f()),
            "f_default_family" => {
                font::set_default_family(&hex_str(a));
                rstr(&mut self.r, font::default_family().as_bytes());
            }
            "f_style_family" => {
                font::set_style_family(&hex_str(a));
                rstr(&mut self.r, font::style_family().as_bytes());
                rstr(&mut self.r, font::default_family().as_bytes());
            }
            "f_app" => {
                let fam = hex_str(a);
                font::set_app_font(&fam, a.f());
                rstr(&mut self.r, font::app_family().as_bytes());
                self.r.f(font::app_size());
            }
            "f_frame_scale" => {
                font::set_frame_scale(a.f());
                self.r.f(font::frame_scale());
            }
            "f_em" => {
                font::set_em_sizes(a.n() != 0);
                self.r.i(font::em_sizes() as i32);
            }
            "f_kerning" => {
                font::set_kerning(a.n() != 0);
                self.r.i(font::kerning() as i32);
            }
            "f_pool" => {
                let k = a.n();
                let pool: Vec<FaceId> = (0..k).map(|_| self.face(a)).collect();
                POOL.with(|p| *p.borrow_mut() = pool);
                let which = a.n();
                font::set_resolver(if which & 1 != 0 { Some(test_resolver) } else { None });
                font::set_fallback_loader(if which & 2 != 0 { Some(test_fallback) } else { None });
            }
            "f_select" => {
                let fam = hex_str(a);
                let (w, it) = (a.n() as i32, a.n() != 0);
                let s = font::select(if fam.is_empty() { None } else { Some(&fam) }, w, it);
                self.r.u32(s.face.0);
                self.r.i(s.fake_bold);
                self.r.i(s.fake_italic as i32);
                self.r.u32(font::face_for(Some(&fam), w, it).0);
                self.r.u32(font::generation());
            }
            "f_metrics" => {
                let fc = self.face(a);
                let px = a.f();
                let r = &mut self.r;
                r.f(font::ascent(fc, px));
                r.f(font::descent(fc, px));
                r.f(font::line_gap(fc, px));
                r.f(font::line_height(fc, px));
                for w in [400, 700, 250] {
                    let (under, thick) = font::decoration_metrics(fc, px, w);
                    r.f(under);
                    r.f(thick);
                }
                let (w, it) = font::face_style(fc);
                r.i(w);
                r.i(it as i32);
                r.f(font::style_px(px));
                r.f(font::style_em_px(px));
                r.f(font::default_size());
                r.f(font::size_px(px));
                r.f(font::size_px(0.0));
                r.f(font::text_px(px, true));
                r.f(font::text_px(0.0, true));
                r.f(font::text_px(0.0, false));
                r.f(font::embolden_by(px, 1));
                r.f(font::embolden_by(px, 2));
                r.f(font::line_offset(3, px));
                r.f(font::snap_down(px));
                let tf = font::text_family("", true);
                r.i(tf.is_some() as i32);
                if let Some(tf) = tf {
                    rstr(r, tf.as_bytes());
                }
            }
            "f_names" => {
                let fc = self.face(a);
                rstr(&mut self.r, font::family_name(fc).as_bytes());
                rstr(&mut self.r, font::typographic_family(fc).as_bytes());
            }
            "f_adv" => {
                let fc = self.face(a);
                let px = a.f();
                for _ in 0..a.n() {
                    let cp = a.n() as u32;
                    self.r.f(font::advance(fc, cp, px));
                    self.r.i(font::has_glyph(fc, cp) as i32);
                }
            }
            "f_kern" => {
                let fc = self.face(a);
                let px = a.f();
                for _ in 0..a.n() {
                    let (x, y) = (a.n() as u32, a.n() as u32);
                    self.r.f(font::kern(fc, x, y, px));
                }
            }
            "f_style" => {
                let mut st = Style { face: self.face(a), ..Style::default() };
                st.px = a.f();
                st.fake_bold = a.n() as i32;
                st.fake_italic = a.n() != 0;
                st.line_height = a.f();
                st.sdf = a.n() != 0;
                st.exact_x = a.n() != 0;
                st.tab_stops = a.n() != 0;
                st.letter_spacing = a.f();
                st.word_spacing = a.f();
                st.small_caps = a.n() != 0;
                st.space_extra = a.f();
                st.rtl_default = a.n() != 0;
                self.fo.st = st;
            }
            "f_hyph" => {
                self.fo.st.hyphenate = a.n() != 0;
                self.fo.st.lang = hex_str(a);
                self.fo.st.hyph_lang = hex_str(a);
            }
            "f_dir" => self.fo.st.dir = a.n() as u8,
            "f_spans" => {
                self.fo.spans.clear();
                for _ in 0..a.n() {
                    let (from, to) = (a.n() as usize, a.n() as usize);
                    let face = self.face(a);
                    let s = Span { from, to, face, px: a.f(), col: a.n() as u32, has_col: a.n() != 0, has_style: a.n() != 0, fake_bold: a.n() as i32, fake_italic: a.n() != 0, deco: a.n() as u8 };
                    self.fo.spans.push(s);
                }
            }
            "f_text" => self.fo.text = hex(a),
            "f_cps" => {
                let k = a.n();
                self.fo.cps = (0..k).map(|_| a.n() as u32).collect();
            }
            "f_layout" => {
                let ww = a.f();
                let (wrap, max_lines, el) = (wrap_of(a.n()), a.n() as i32, elide_of(a.n()));
                let fo = &mut self.fo;
                if a.n() != 0 {
                    font::lay_out_plain(&mut fo.lay, &fo.st, &fo.text, ww, wrap, max_lines, el);
                } else {
                    font::lay_out(&mut fo.lay, &fo.st, &fo.text, &fo.spans, ww, wrap, max_lines, el);
                }
                rlayout(&mut self.r, &fo.lay);
            }
            "f_draw" => {
                let at = a.v2();
                let (col, align, bw) = (a.n() as u32, a.n() as i32, a.f());
                let fo = &self.fo;
                font::draw(&mut self.dl, &fo.st, &fo.lay, &fo.text, &fo.spans, at, col, align, bw);
            }
            "f_hit" => {
                let at = a.v2();
                let (align, bw) = (a.n() as i32, a.f());
                let fo = &self.fo;
                for _ in 0..a.n() {
                    let p = a.v2();
                    self.r.u64(font::hit(&fo.st, &fo.lay, &fo.text, &fo.spans, at, align, bw, p) as u64);
                }
            }
            "f_lines" => {
                let (x, align, bw) = (a.f(), a.n() as i32, a.f());
                let fo = &self.fo;
                for i in 0..=fo.lay.lines.len() {
                    self.r.f(font::line_left(&fo.st, &fo.lay, &fo.text, i, x, align, bw));
                    self.r.f(font::justify_space(&fo.lay, &fo.text, i, align, bw));
                }
            }
            "f_measure" => {
                let fc = self.face(a);
                let (px, ww) = (a.f(), a.f());
                let m = font::measure(fc, px, &self.fo.text, ww);
                self.r.f(m.w);
                self.r.f(m.h);
                self.r.i(m.lines);
                self.r.u64(font::wrap_position(fc, px, &self.fo.text, ww) as u64);
            }
            "f_draw_text" => {
                let fc = self.face(a);
                let px = a.f();
                let at = a.v2();
                let col = a.n() as u32;
                font::draw_text(&mut self.dl, fc, px, at, col, &self.fo.text, a.f());
            }
            "f_draw_cps" => {
                let fc = self.face(a);
                let px = a.f();
                let at = a.v2();
                let col = a.n() as u32;
                let (from, to) = (a.n() as usize, a.n() as usize);
                font::draw_cps(&mut self.dl, fc, px, at, col, &self.fo.cps, from, to);
            }
            "f_draw_styled" => {
                let at = a.v2();
                let col = a.n() as u32;
                let (from, to) = (a.n() as usize, a.n() as usize);
                let fo = &self.fo;
                font::draw_styled_cps(&mut self.dl, &fo.st, at, col, &fo.cps, from, to);
                for &c in &fo.cps {
                    self.r.f(font::advance_styled(&fo.st, c));
                }
                for w in fo.cps.windows(2) {
                    self.r.f(font::kern_styled(&fo.st, w[0], w[1]));
                }
            }
            "f_gid" => {
                let fc = self.face(a);
                let px = a.f();
                let (gid, bold, slant) = (a.n() as i32, a.n() as i32, a.n() != 0);
                let at = a.v2();
                let col = a.n() as u32;
                let ok = font::with(|f| f.put_gid(&mut self.dl, fc, px, gid, bold, slant, at.x, at.y, col));
                self.r.i(ok as i32);
            }
            "f_deco" => {
                let fc = self.face(a);
                let px = a.f();
                let (bold, deco) = (a.n() as i32, a.n() as u8);
                let (x0, x1, base) = (a.f(), a.f(), a.f());
                font::draw_decoration(&mut self.dl, fc, px, bold, deco, x0, x1, base, a.n() as u32);
            }
            "f_edit" => {
                let (from, to) = (a.n() as usize, a.n() as usize);
                let fo = &mut self.fo;
                let r = &mut self.r;
                r.i(font::edit_complex(&fo.st, &fo.cps, from, to) as i32);
                font::edit_layout(&mut fo.edit, &fo.st, &fo.cps, from, to);
                r.i(fo.edit.cx as i32);
                r.i(fo.edit.rtl as i32);
                r.f(font::edit_width(&fo.edit));
                rlayout(r, &fo.edit.lay);
                rstr(r, &fo.edit.u8);
                for &b in &fo.edit.cp_byte {
                    r.u32(b);
                }
                for p in from..=to {
                    r.f(font::edit_caret_x(&fo.edit, p));
                }
                r.u64(font::edit_position_at(&fo.edit, a.f()) as u64);
                let (sa, sb) = (a.n() as usize, a.n() as usize);
                let sel = font::edit_selection(&fo.edit, sa, sb);
                r.i(sel.len() as i32);
                for s in &sel {
                    r.f(s.0);
                    r.f(s.1);
                }
                let at = a.v2();
                let col = a.n() as u32;
                font::edit_draw(&mut self.dl, &fo.st, &fo.edit, at, col, sa, sb, a.n() as u32);
            }
            "f_frame" => {
                font::frame_begin();
                let sh = draw_shared();
                self.r.u32(sh.white_tex);
                self.r.f(sh.white_uv.x);
                self.r.f(sh.white_uv.y);
            }
            "f_flush" => font::flush_uploads(),
            "f_reset" => {
                font::reset_atlas();
                self.r.u32(font::atlas_epoch());
            }
            "f_lost" => font::graphics_lost(),
            "f_sdf" => font::enable_sdf(),
            "f_raster" => {
                font::set_raster(match a.n() {
                    1 => Raster::DWrite,
                    2 => Raster::DWriteClearType,
                    _ => Raster::Stb,
                });
                self.r.i(font::raster() as i32);
            }
            "f_smoothing" => {
                font::set_smoothing(match a.n() {
                    1 => Smoothing::Unhinted,
                    2 => Smoothing::Gasp,
                    _ => Smoothing::Classic,
                });
                self.r.i(font::smoothing() as i32);
            }
            "p_text" => {
                let fam = hex_str(a);
                let px = a.f();
                let (w, it) = (a.n() as i32, a.n() != 0);
                let txt = hex(a);
                let at = a.v2();
                rdil_render::path::add_text_outline(&mut self.path, &fam, px, w, it, &txt, at, a.n() != 0);
            }
            "f_stats" => {
                let s = font::atlas_stats();
                let r = &mut self.r;
                r.i(s.pages);
                r.i(s.glyphs);
                r.i(s.faces);
                r.i(s.page_w);
                r.i(s.page_h);
                r.u32(font::atlas_epoch());
            }
            "f_pin" => {
                let (w, h, seed) = (a.n() as i32, a.n() as i32, a.n() as usize);
                let px: Vec<u8> = (0..(w.max(0) as usize) * (h.max(0) as usize)).map(|i| (i * 7 + seed) as u8).collect();
                let id = font::pinned_block(w, h, &px);
                self.r.i(id.is_some() as i32);
                self.r.i(id.unwrap_or(-1));
            }
            "f_pin_at" => {
                let b = font::pinned_block_at(a.n() as i32);
                self.r.i(b.is_some() as i32);
                if let Some(b) = b {
                    self.r.u32(b.tex);
                    self.r.f(b.u0);
                    self.r.f(b.v0);
                    self.r.f(b.du);
                    self.r.f(b.dv);
                }
            }
            #[cfg(any(feature = "gl", feature = "d3d11", feature = "vulkan"))]
            "tex_all" => {} // the textures are the GPU's: the pictures say
            #[cfg(not(any(feature = "gl", feature = "d3d11", feature = "vulkan")))]
            "tex_all" => {
                // the newest ten, as font_ops.inc
                let ids = rdil_render::gpu::texture_ids();
                for &t in &ids[ids.len().saturating_sub(10)..] {
                    let Some((w, h, fmt, px)) = rdil_render::gpu::texture_pixels(t) else {
                        continue;
                    };
                    self.r.u32(t);
                    self.r.i(w);
                    self.r.i(h);
                    self.r.i(if fmt == rdil_render::gpu::Format::R8 { 0 } else { 1 });
                    self.r.bytes(&px);
                    self.r.u32(texture_version(t));
                }
            }
            _ => return false,
        }
        true
    }
}
