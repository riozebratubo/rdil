//! DirectWrite's glyphs: `font::set_raster()` on Windows (DIL's dil_font_dwrite.cpp).
//!
//! rdil's own glyphs are `truetype`'s, unhinted: smooth, and soft next to the system's text
//! at desktop sizes, where Win32 text has every stem on a whole pixel. This asks
//! DirectWrite for the same glyph of the same font bytes -- GDI-classic grid fitting, as
//! Win32 controls draw -- greyscale, or with ClearType's three subpixels. `atlas` packs
//! what comes back (rasterise_sys) and puts it on whole device pixels; the layout is the
//! outline's either way, so nothing moves.
//!
//! The COM calls are `rdil_sys::dwrite`'s. Elsewhere than Windows set_raster() leaves Stb
//! in force and set_smoothing() only remembers its mode.

use super::atlas::Raster;

/// Which faces DWrite / DWriteClearType draw smoothed up and down as well as across
/// (DirectWrite's NATURAL_SYMMETRIC, no grid fitting) instead of GDI-classic's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Smoothing {
    /// none: GDI-classic for every face (the default)
    #[default]
    Classic,
    /// TrueType faces with no hinting (no fpgm, prep or cvt): icon fonts mostly
    Unhinted,
    /// those, and every face at the sizes its 'gasp' table asks for symmetric smoothing at
    Gasp,
}

#[cfg(windows)]
mod imp {
    use super::super::atlas::{SysGlyph, SysRaster};
    use super::super::with;
    use super::{Raster, Smoothing};
    use crate::draw::f2i;
    use rdil_sys::dwrite::{Face, Factory, Glyph};
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// A face as DirectWrite has it, and what set_smoothing() reads off it once.
    struct FaceInfo {
        /// None for one DirectWrite refused
        face: Option<Face>,
        /// TrueType outlines with no font program, no pre-program and no control values:
        /// nothing for GDI-classic's grid fitting to fit with
        unhinted: bool,
        /// 'gasp': (largest ppem, flags) by size; empty when the face has none
        gasp: Vec<(u16, u16)>,
    }

    struct Dw {
        tried: bool,
        factory: Option<Factory>,
        lcd_level: f32,
        bgr: bool,
        lut_gray: [u8; 256],
        lut_lcd: [u8; 256],
        /// faces made, by (face id, synthetic bold)
        faces: HashMap<u64, FaceInfo>,
        smoothing: Smoothing,
    }

    thread_local! {
        static DW: RefCell<Dw> = RefCell::new(Dw { tried: false, factory: None, lcd_level: 1.0, bgr: false, lut_gray: [0; 256], lut_lcd: [0; 256], faces: HashMap::new(), smoothing: Smoothing::Classic });
    }

    /// DirectWrite's coverage is linear; Direct2D lifts it ("enhanced contrast") so dark
    /// text on a light ground is not thin and grey. The same curve as a table.
    fn make_lut(mut k: f32) -> [u8; 256] {
        if k < 0.0 {
            k = 0.0;
        }
        let mut lut = [0u8; 256];
        for (i, v) in lut.iter_mut().enumerate() {
            let a = i as f32 / 255.0;
            *v = f2i(a * (k + 1.0) / (a * k + 1.0) * 255.0 + 0.5) as u8;
        }
        lut
    }

    fn start(d: &mut Dw) -> bool {
        if d.tried {
            return d.factory.is_some();
        }
        d.tried = true;
        let Some(factory) = Factory::start() else {
            rdil_core::log::warning("rdil", "font: DirectWrite (IDWriteFactory5, Windows 10 1703) not available; glyphs stay stb's");
            return false;
        };
        let p = factory.params();
        d.lcd_level = p.lcd_level;
        d.bgr = p.bgr;
        d.lut_gray = make_lut(p.contrast_gray);
        d.lut_lcd = make_lut(p.contrast_lcd);
        d.factory = Some(factory);
        true
    }

    fn read_face_facts(face: Option<Face>) -> FaceInfo {
        let mut fi = FaceInfo { face: None, unhinted: false, gasp: Vec::new() };
        if let Some(f) = &face {
            fi.unhinted = !f.is_cff() && f.table(b"fpgm").is_none() && f.table(b"prep").is_none() && f.table(b"cvt ").is_none();
            if let Some(g) = f.table(b"gasp").filter(|g| g.len() >= 4) {
                let n = ((g[2] as usize) << 8) | g[3] as usize;
                let mut i = 0;
                while i < n && 4 + i * 4 + 4 <= g.len() {
                    let r = &g[4 + i * 4..];
                    fi.gasp.push((((r[0] as u16) << 8) | r[1] as u16, ((r[2] as u16) << 8) | r[3] as u16));
                    i += 1;
                }
            }
        }
        fi.face = face;
        fi
    }

    /// Whether this face at this size is smoothed both ways rather than GDI-classic's.
    fn symmetric_for(smoothing: Smoothing, fi: &FaceInfo, em_px: f32) -> bool {
        // 'gasp' flag 8, GASP_SYMMETRIC_SMOOTHING: the font asks for smoothing up and down
        // as well as across at this size
        let gasp_symmetric = || {
            let ppem = f2i(em_px + 0.5);
            fi.gasp.iter().find(|r| ppem <= r.0 as i32).is_some_and(|r| r.1 & 0x0008 != 0)
        };
        match smoothing {
            Smoothing::Unhinted => fi.unhinted,
            Smoothing::Gasp => fi.unhinted || gasp_symmetric(),
            Smoothing::Classic => false,
        }
    }

    /// A medium (bold level 1): DirectWrite's bold simulation is a full bold, so the
    /// regular glyph instead, thickened as stb's medium is: each coverage spread one step
    /// to the right at `partial` strength -- a pixel greyscale, a subpixel for ClearType --
    /// and the box a pixel wider for what spills.
    fn smear_medium(g: &mut SysGlyph, lcd: bool, em_px: f32) {
        if g.w <= 0 || g.h <= 0 {
            return;
        }
        let bpp = if lcd { 3 } else { 1 };
        let nw = g.w as usize + 1;
        let v = em_px * 0.12;
        let partial = (if v < 1.0 { v } else { 1.0 }) * if lcd { 1.0 } else { 0.5 };
        let mut out = vec![0u8; nw * g.h as usize * bpp];
        let n = g.w as usize * bpp;
        for y in 0..g.h as usize {
            let src = &g.px[y * n..(y + 1) * n];
            let dst = &mut out[y * nw * bpp..(y + 1) * nw * bpp];
            for (i, d) in dst.iter_mut().enumerate() {
                let here = if i < n { src[i] as f32 } else { 0.0 };
                let prev = if i >= 1 && i - 1 < n { src[i - 1] as f32 * partial } else { 0.0 };
                let m = (if here < prev { prev } else { here }) + 0.5;
                *d = f2i(if m < 255.0 { m } else { 255.0 }) as u8;
            }
        }
        g.px = out;
        g.w = nw as i32;
    }

    fn sys_glyph(face_id: u32, data: &'static [u8], face_index: i32, gi: i32, em_px: f32, bold: i32, lcd: bool) -> Option<SysGlyph> {
        DW.with(|d| {
            let d = &mut *d.borrow_mut();
            let factory = d.factory.as_ref()?;
            if em_px <= 0.0 || !(0..=0xFFFF).contains(&gi) {
                return None;
            }
            // only a bold takes DirectWrite's simulation; a medium is smeared below
            let sim = bold >= 2;
            let k = ((face_id as u64) << 1) | sim as u64;
            let fi = d.faces.entry(k).or_insert_with(|| {
                let face = factory.face(data, face_index as u32, sim);
                if face.is_none() {
                    rdil_core::log::warning("rdil", &format!("font: DirectWrite could not read face {face_id}; its glyphs are blank"));
                }
                read_face_facts(face)
            });
            let face = fi.face.as_ref()?;
            let sym = symmetric_for(d.smoothing, fi, em_px);
            let mut out = match factory.glyph(face, gi as u16, em_px, sym, lcd) {
                Glyph::Failed => return None,
                Glyph::Empty => return Some(SysGlyph::default()), // no ink: a space
                Glyph::Bitmap { px, w, h, left, top } => SysGlyph { px, w, h, left, top },
            };
            if !lcd {
                for v in &mut out.px {
                    *v = d.lut_gray[*v as usize];
                }
            } else {
                let level = if d.lcd_level < 0.0 {
                    0.0
                } else if d.lcd_level > 1.0 {
                    1.0
                } else {
                    d.lcd_level
                };
                for p in out.px.as_chunks_mut::<3>().0 {
                    if d.bgr {
                        p.swap(0, 2);
                    }
                    if level < 1.0 {
                        // the ClearType level: 0 greyscale, 1 the subpixels in full
                        let m = (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0;
                        for c in p.iter_mut() {
                            *c = f2i(m + (*c as f32 - m) * level + 0.5) as u8;
                        }
                    }
                    for c in p.iter_mut() {
                        *c = d.lut_lcd[*c as usize];
                    }
                }
            }
            if bold == 1 {
                smear_medium(&mut out, lcd, em_px);
            }
            Some(out)
        })
    }

    /// ClearType needs Direct3D 11's dual-source blend: only while that backend draws.
    fn lcd_ok() -> bool {
        crate::gpu::d3d11_selected()
    }

    /// Variant::LcdText's shader: Direct3D 11's only.
    static LCD_TEXT: crate::draw::VariantShader = crate::draw::VariantShader { glsl: None, d3d11: crate::gpu::d3d11_code!(PS_LCDTEXT), spirv: None, msl: None, msl_entry: None };

    static SYS: SysRaster = SysRaster { glyph: sys_glyph, lcd_ok };

    pub fn set_raster(mode: Raster) {
        let on = mode != Raster::Stb && DW.with(|d| start(&mut d.borrow_mut()));
        if on && mode == Raster::DWriteClearType && LCD_TEXT.d3d11.is_some() {
            crate::draw::register_variant_shader(crate::draw::Variant::LcdText, Some(&LCD_TEXT));
        }
        with(|f| f.set_sys_raster(if on { Some(&SYS) } else { None }, if on { mode } else { Raster::Stb }));
    }

    pub fn set_smoothing(mode: Smoothing) {
        let changed = DW.with(|d| {
            let d = &mut *d.borrow_mut();
            let changed = d.smoothing != mode;
            d.smoothing = mode;
            changed
        });
        if changed && with(|f| f.raster()) != Raster::Stb {
            with(|f| f.reset_atlas()); // every DirectWrite glyph drawn the new way
        }
    }

    pub fn smoothing() -> Smoothing {
        DW.with(|d| d.borrow().smoothing)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Raster, Smoothing};
    use std::cell::Cell;

    thread_local! {
        static SMOOTHING: Cell<Smoothing> = const { Cell::new(Smoothing::Classic) };
    }

    pub fn set_raster(_mode: Raster) {}
    pub fn set_smoothing(mode: Smoothing) {
        SMOOTHING.with(|s| s.set(mode));
    }
    pub fn smoothing() -> Smoothing {
        SMOOTHING.with(|s| s.get())
    }
}

/// How glyphs are turned into pixels from now on. Changing it wipes the atlas. Whether it
/// took: `raster()` says what is in force (Stb where DirectWrite is missing).
pub fn set_raster(mode: Raster) {
    imp::set_raster(mode);
}

/// Which faces are smoothed both ways. Widths and positions do not change; changing it
/// wipes the atlas. Stb ignores it.
pub fn set_smoothing(mode: Smoothing) {
    imp::set_smoothing(mode);
}

pub fn smoothing() -> Smoothing {
    imp::smoothing()
}
