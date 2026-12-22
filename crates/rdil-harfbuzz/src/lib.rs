//! rdil's HarfBuzz: hand-written FFI over the vendored amalgamation (DECISIONS.md D19),
//! with a thin safe surface for what rdil's complex text asks of it -- a font from bytes
//! already in memory, one run shaped, a character's script, whether a face has a feature.
//!
//! Nothing here is `Send`: a font stays on the thread that made it, the thread whose text
//! it shapes.

use core::ffi::{c_char, c_int, c_uint, c_void};
use core::ptr::{null, null_mut};

pub mod paint;

pub mod ffi {
    //! The declarations, as hb.h and hb-ot.h have them.
    use super::*;

    pub type Blob = c_void;
    pub type Face = c_void;
    pub type Font = c_void;
    pub type Buffer = c_void;
    pub type UnicodeFuncs = c_void;
    pub type Language = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct GlyphInfo {
        pub codepoint: u32,
        pub mask: u32,
        pub cluster: u32,
        pub var1: u32,
        pub var2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct GlyphPosition {
        pub x_advance: i32,
        pub y_advance: i32,
        pub x_offset: i32,
        pub y_offset: i32,
        pub var: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Feature {
        pub tag: u32,
        pub value: u32,
        pub start: c_uint,
        pub end: c_uint,
    }

    pub const MEMORY_MODE_READONLY: c_int = 1;
    pub const DIRECTION_LTR: c_int = 4;
    pub const DIRECTION_RTL: c_int = 5;
    pub const BUFFER_CLUSTER_LEVEL_MONOTONE_GRAPHEMES: c_int = 0;

    unsafe extern "C" {
        pub fn hb_blob_create(data: *const c_char, length: c_uint, mode: c_int, user_data: *mut c_void, destroy: Option<unsafe extern "C" fn(*mut c_void)>) -> *mut Blob;
        pub fn hb_blob_destroy(blob: *mut Blob);
        pub fn hb_face_create(blob: *mut Blob, index: c_uint) -> *mut Face;
        pub fn hb_face_destroy(face: *mut Face);
        pub fn hb_face_get_upem(face: *const Face) -> c_uint;
        pub fn hb_font_create(face: *mut Face) -> *mut Font;
        pub fn hb_font_destroy(font: *mut Font);
        pub fn hb_font_set_scale(font: *mut Font, x_scale: c_int, y_scale: c_int);
        pub fn hb_unicode_funcs_get_default() -> *mut UnicodeFuncs;
        pub fn hb_unicode_script(ufuncs: *mut UnicodeFuncs, unicode: u32) -> u32;
        pub fn hb_ot_layout_table_get_feature_tags(face: *mut Face, table_tag: u32, start_offset: c_uint, feature_count: *mut c_uint, feature_tags: *mut u32) -> c_uint;
        pub fn hb_buffer_create() -> *mut Buffer;
        pub fn hb_buffer_destroy(buffer: *mut Buffer);
        pub fn hb_buffer_add_utf32(buffer: *mut Buffer, text: *const u32, text_length: c_int, item_offset: c_uint, item_length: c_int);
        pub fn hb_buffer_set_direction(buffer: *mut Buffer, direction: c_int);
        pub fn hb_buffer_set_script(buffer: *mut Buffer, script: u32);
        pub fn hb_buffer_set_language(buffer: *mut Buffer, language: Language);
        pub fn hb_buffer_set_cluster_level(buffer: *mut Buffer, cluster_level: c_int);
        pub fn hb_language_from_string(str: *const c_char, len: c_int) -> Language;
        pub fn hb_shape(font: *mut Font, buffer: *mut Buffer, features: *const Feature, num_features: c_uint);
        pub fn hb_buffer_get_glyph_infos(buffer: *mut Buffer, length: *mut c_uint) -> *mut GlyphInfo;
        pub fn hb_buffer_get_glyph_positions(buffer: *mut Buffer, length: *mut c_uint) -> *mut GlyphPosition;
    }
}

/// HB_TAG: four bytes as one number, the first the highest.
pub const fn tag(t: &[u8; 4]) -> u32 {
    ((t[0] as u32) << 24) | ((t[1] as u32) << 16) | ((t[2] as u32) << 8) | t[3] as u32
}

pub const SCRIPT_COMMON: u32 = tag(b"Zyyy");
pub const SCRIPT_INHERITED: u32 = tag(b"Zinh");
pub const SCRIPT_UNKNOWN: u32 = tag(b"Zzzz");
pub const TAG_GSUB: u32 = tag(b"GSUB");

/// A feature turned on or off over a whole run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feature {
    pub tag: u32,
    pub value: u32,
}

/// One glyph of a shaped run, in the order drawn; positions in the face's units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Glyph {
    pub gid: u32,
    /// index of the first character it stands for, in the text that was shaped
    pub cluster: u32,
    pub x_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

/// A face as HarfBuzz has it (face 0 of the file), scaled to the face's own units.
pub struct Font {
    blob: *mut ffi::Blob,
    face: *mut ffi::Face,
    font: *mut ffi::Font,
}

/// The script of a character (an hb_script_t: an ISO 15924 tag).
pub fn script_of(cp: u32) -> u32 {
    // SAFETY: the default Unicode functions are a process-lifetime singleton.
    unsafe { ffi::hb_unicode_script(ffi::hb_unicode_funcs_get_default(), cp) }
}

impl Font {
    /// The first face of a font file's bytes. The bytes are not copied: they have to live
    /// as long as the process, as rdil's faces do.
    pub fn new(data: &'static [u8]) -> Option<Font> {
        if data.is_empty() {
            return None;
        }
        // SAFETY: `data` is 'static, so the read-only blob over it never dangles; the
        // face and font are made from the objects just made.
        unsafe {
            let blob = ffi::hb_blob_create(data.as_ptr() as *const c_char, data.len() as c_uint, ffi::MEMORY_MODE_READONLY, null_mut(), None);
            let face = ffi::hb_face_create(blob, 0);
            let font = ffi::hb_font_create(face);
            let upem = ffi::hb_face_get_upem(face) as c_int;
            ffi::hb_font_set_scale(font, upem, upem);
            Some(Font { blob, face, font })
        }
    }

    /// The hb_font_t, for what else is built on HarfBuzz (the colour painter).
    pub fn raw(&self) -> *mut c_void {
        self.font
    }

    /// The hb_face_t.
    pub fn raw_face(&self) -> *mut c_void {
        self.face
    }

    /// Whether GSUB lists the feature (`smcp`: small capitals of the face's own).
    pub fn has_gsub_feature(&self, feature: u32) -> bool {
        let mut tags = [0u32; 64];
        let (mut start, mut count) = (0, 64);
        while count == 64 {
            count = 64;
            // SAFETY: `tags` has room for the 64 the count says.
            unsafe { ffi::hb_ot_layout_table_get_feature_tags(self.face, TAG_GSUB, start, &mut count, tags.as_mut_ptr()) };
            if tags[..count as usize].contains(&feature) {
                return true;
            }
            start += count;
        }
        false
    }

    /// Shapes `text` (code points) as one run: right to left or left to right, in `script`
    /// when it is one (not 0, not Common), in `lang` (a BCP 47 tag) when not empty. The
    /// glyphs come in the order drawn, their clusters as indexes into `text`
    /// (monotone, grouped by grapheme).
    pub fn shape(&self, text: &[u32], rtl: bool, script: u32, lang: &str, features: &[Feature]) -> Vec<Glyph> {
        let feats: Vec<ffi::Feature> = features.iter().map(|f| ffi::Feature { tag: f.tag, value: f.value, start: 0, end: c_uint::MAX }).collect();
        // SAFETY: the buffer is made, filled, shaped, read and destroyed here; `text`,
        // `lang` and `feats` live through the calls that read them, each with its length;
        // the info and position arrays are `count` long and read before the destroy.
        unsafe {
            let buf = ffi::hb_buffer_create();
            let n = text.len() as c_int;
            ffi::hb_buffer_add_utf32(buf, text.as_ptr(), n, 0, n);
            ffi::hb_buffer_set_direction(buf, if rtl { ffi::DIRECTION_RTL } else { ffi::DIRECTION_LTR });
            if script != 0 && script != SCRIPT_COMMON {
                ffi::hb_buffer_set_script(buf, script);
            }
            if !lang.is_empty() {
                ffi::hb_buffer_set_language(buf, ffi::hb_language_from_string(lang.as_ptr() as *const c_char, lang.len() as c_int));
            }
            ffi::hb_buffer_set_cluster_level(buf, ffi::BUFFER_CLUSTER_LEVEL_MONOTONE_GRAPHEMES);
            ffi::hb_shape(self.font, buf, if feats.is_empty() { null() } else { feats.as_ptr() }, feats.len() as c_uint);
            let mut count: c_uint = 0;
            let info = ffi::hb_buffer_get_glyph_infos(buf, &mut count);
            let pos = ffi::hb_buffer_get_glyph_positions(buf, &mut count);
            let mut out = Vec::with_capacity(count as usize);
            for i in 0..count as usize {
                let (gi, gp) = (*info.add(i), *pos.add(i));
                out.push(Glyph { gid: gi.codepoint, cluster: gi.cluster, x_advance: gp.x_advance, x_offset: gp.x_offset, y_offset: gp.y_offset });
            }
            ffi::hb_buffer_destroy(buf);
            out
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: the three were made by Font::new and are destroyed once, here.
        unsafe {
            ffi::hb_font_destroy(self.font);
            ffi::hb_face_destroy(self.face);
            ffi::hb_blob_destroy(self.blob);
        }
    }
}
