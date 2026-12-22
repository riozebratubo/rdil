//! HEIC's decoders on Linux, opened at run time (D92 stage 4; DIL's dil_heic_linux.cpp):
//!
//! - libheif (libheif.so.1), the system's: the whole file in, RGBA out, with its grids,
//!   rotations, mirrors, clean aperture, alpha and colour done by libheif;
//! - else libavcodec's HEVC decoder (the system's FFmpeg, any of its last five majors):
//!   one coded picture in, its YUV planes out. The HEIF container around it is
//!   rdil-image's own (heif.rs).
//!
//! Neither is there on every machine: each answers None when absent.

#![allow(non_upper_case_globals)]

use super::dl::library;
use core::ffi::{CStr, c_char, c_int, c_void};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HeifError {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

library! {
    pub struct Libheif = ["libheif.so.1"] {
        fn heif_context_alloc() -> *mut c_void;
        fn heif_context_free(*mut c_void);
        fn heif_context_read_from_memory_without_copy(*mut c_void, *const c_void, usize, *const c_void) -> HeifError;
        fn heif_context_get_primary_image_handle(*mut c_void, *mut *mut c_void) -> HeifError;
        fn heif_decode_image(*mut c_void, *mut *mut c_void, c_int, c_int, *const c_void) -> HeifError;
        fn heif_image_get_plane_readonly(*const c_void, c_int, *mut c_int) -> *const u8;
        fn heif_image_get_width(*const c_void, c_int) -> c_int;
        fn heif_image_get_height(*const c_void, c_int) -> c_int;
        fn heif_image_release(*const c_void);
        fn heif_image_handle_release(*const c_void);
    }
}

const heif_colorspace_RGB: c_int = 1;
const heif_chroma_interleaved_RGBA: c_int = 11;
const heif_channel_interleaved: c_int = 10;

fn heif_failed(e: HeifError, what: &str) -> Option<String> {
    if e.code == 0 {
        return None;
    }
    let msg = if e.message.is_null() {
        String::new()
    } else {
        // SAFETY: libheif's message, a static NUL-terminated string.
        unsafe { CStr::from_ptr(e.message) }.to_string_lossy().into_owned()
    };
    Some(format!("libheif could not {what} ({msg})"))
}

/// The file decoded by the system's libheif, as RGBA (width, height); None with no libheif.
pub fn libheif_decode(data: &[u8]) -> Option<Result<(Vec<u8>, i32, i32), String>> {
    let l = Libheif::get()?;
    // The context, the handle and the picture, each released however this ends.
    struct Held<'a> {
        l: &'a Libheif,
        ctx: *mut c_void,
        handle: *mut c_void,
        img: *mut c_void,
    }
    impl Drop for Held<'_> {
        fn drop(&mut self) {
            // SAFETY: each what libheif allocated here, released once.
            unsafe {
                if !self.img.is_null() {
                    (self.l.heif_image_release)(self.img);
                }
                if !self.handle.is_null() {
                    (self.l.heif_image_handle_release)(self.handle);
                }
                (self.l.heif_context_free)(self.ctx);
            }
        }
    }
    // SAFETY: a plain allocation, freed by Held.
    let ctx = unsafe { (l.heif_context_alloc)() };
    if ctx.is_null() {
        return Some(Err("libheif did not start".into()));
    }
    let mut h = Held { l, ctx, handle: core::ptr::null_mut(), img: core::ptr::null_mut() };
    // SAFETY: `data` outlives the context (Held drops at the end of this call); the
    // pointers written are Held's own fields.
    let r = (|| unsafe {
        if let Some(e) = heif_failed((l.heif_context_read_from_memory_without_copy)(h.ctx, data.as_ptr().cast(), data.len(), core::ptr::null()), "read the file") {
            return Err(e);
        }
        if let Some(e) = heif_failed((l.heif_context_get_primary_image_handle)(h.ctx, &mut h.handle), "find its picture") {
            return Err(e);
        }
        if let Some(e) = heif_failed((l.heif_decode_image)(h.handle, &mut h.img, heif_colorspace_RGB, heif_chroma_interleaved_RGBA, core::ptr::null()), "decode it") {
            return Err(e);
        }
        let (w, ht) = ((l.heif_image_get_width)(h.img, heif_channel_interleaved), (l.heif_image_get_height)(h.img, heif_channel_interleaved));
        let mut stride: c_int = 0;
        let p = (l.heif_image_get_plane_readonly)(h.img, heif_channel_interleaved, &mut stride);
        if p.is_null() || w <= 0 || ht <= 0 || (stride as usize) < w as usize * 4 {
            return Err("libheif gave no picture".to_string());
        }
        let (w, ht, stride) = (w as usize, ht as usize, stride as usize);
        let mut out = vec![0u8; w * ht * 4];
        for y in 0..ht {
            // the plane is `stride` x `ht` bytes, libheif's while `img` lives
            out[y * w * 4..(y + 1) * w * 4].copy_from_slice(core::slice::from_raw_parts(p.add(y * stride), w * 4));
        }
        Ok((out, w as i32, ht as i32))
    })();
    Some(r)
}

// ---- libavcodec ----

library! {
    /// avutil's functions too, through avcodec's handle: dlsym searches what a library
    /// loaded with it, so the two are the pair the system built together.
    pub struct Avcodec = ["libavcodec.so.62", "libavcodec.so.61", "libavcodec.so.60", "libavcodec.so.59", "libavcodec.so.58"] {
        fn avcodec_find_decoder(c_int) -> *const c_void;
        fn avcodec_alloc_context3(*const c_void) -> *mut c_void;
        fn avcodec_open2(*mut c_void, *const c_void, *mut c_void) -> c_int;
        fn avcodec_send_packet(*mut c_void, *const c_void) -> c_int;
        fn avcodec_receive_frame(*mut c_void, *mut c_void) -> c_int;
        fn avcodec_free_context(*mut *mut c_void);
        fn av_packet_alloc() -> *mut c_void;
        fn av_packet_free(*mut *mut c_void);
        fn av_new_packet(*mut c_void, c_int) -> c_int;
        fn av_frame_alloc() -> *mut c_void;
        fn av_frame_free(*mut *mut c_void);
        fn av_get_pix_fmt_name(c_int) -> *const c_char;
    }
}

const AV_CODEC_ID_HEVC: c_int = 173;

/// The start of AVPacket and AVFrame, the same since FFmpeg 4: what is read and written
/// of them here.
#[repr(C)]
struct PacketHead {
    buf: *mut c_void,
    pts: i64,
    dts: i64,
    data: *mut u8,
    size: c_int,
}

#[repr(C)]
struct FrameHead {
    data: [*mut u8; 8],
    linesize: [c_int; 8],
    extended_data: *mut *mut u8,
    width: c_int,
    height: c_int,
    nb_samples: c_int,
    format: c_int,
}

/// One decoded picture: its planes (Y, then U and V unless grey), each `strides[i]` bytes
/// a row, and its pixel format's FFmpeg name ("yuv420p", "yuv420p10le", "gray", ...).
pub struct YuvPicture {
    pub planes: Vec<Vec<u8>>,
    pub strides: Vec<usize>,
    pub width: i32,
    pub height: i32,
    pub format: String,
}

/// One HEVC picture, in Annex B (start codes, its parameter sets first), decoded by the
/// system's libavcodec; None with no libavcodec.
pub fn hevc_decode(annex_b: &[u8]) -> Option<Result<YuvPicture, String>> {
    let a = Avcodec::get()?;
    struct Held<'a> {
        a: &'a Avcodec,
        ctx: *mut c_void,
        pkt: *mut c_void,
        frame: *mut c_void,
    }
    impl Drop for Held<'_> {
        fn drop(&mut self) {
            // SAFETY: each what avcodec allocated here (or null, which the free functions
            // take), freed once.
            unsafe {
                (self.a.av_frame_free)(&mut self.frame);
                (self.a.av_packet_free)(&mut self.pkt);
                (self.a.avcodec_free_context)(&mut self.ctx);
            }
        }
    }
    // SAFETY: the calls of avcodec's decoding API in its order; every pointer is checked
    // before use, and freed by Held.
    let r = (|| unsafe {
        let codec = (a.avcodec_find_decoder)(AV_CODEC_ID_HEVC);
        if codec.is_null() {
            return Err("this FFmpeg has no HEVC decoder".to_string());
        }
        let h = Held { a, ctx: (a.avcodec_alloc_context3)(codec), pkt: (a.av_packet_alloc)(), frame: (a.av_frame_alloc)() };
        if h.ctx.is_null() || h.pkt.is_null() || h.frame.is_null() || (a.avcodec_open2)(h.ctx, codec, core::ptr::null_mut()) < 0 {
            return Err("the HEVC decoder did not start".to_string());
        }
        if (a.av_new_packet)(h.pkt, annex_b.len() as c_int) < 0 {
            return Err("the HEVC decoder did not start".to_string());
        }
        let pkt = &*(h.pkt as *const PacketHead);
        core::ptr::copy_nonoverlapping(annex_b.as_ptr(), pkt.data, annex_b.len());
        if (a.avcodec_send_packet)(h.ctx, h.pkt) < 0 {
            return Err("HEVC data the decoder would not take".to_string());
        }
        (a.avcodec_send_packet)(h.ctx, core::ptr::null()); // the end: what it holds comes out
        if (a.avcodec_receive_frame)(h.ctx, h.frame) < 0 {
            return Err("HEVC data that does not decode".to_string());
        }
        let f = &*(h.frame as *const FrameHead);
        let name = (a.av_get_pix_fmt_name)(f.format);
        let format = if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().into_owned() };
        let grey = format.starts_with("gray");
        let sy = i32::from(format.starts_with("yuv420") || format.starts_with("yuvj420"));
        if f.width <= 0 || f.height <= 0 || !(grey || format.starts_with("yuv")) {
            return Err(format!("HEVC in a pixel format DIL does not read ({format})"));
        }
        let mut pic = YuvPicture { planes: Vec::new(), strides: Vec::new(), width: f.width, height: f.height, format };
        for i in 0..if grey { 1 } else { 3 } {
            let rows = if i == 0 { f.height } else { (f.height + sy) >> sy } as usize;
            let stride = f.linesize[i];
            if f.data[i].is_null() || stride <= 0 {
                return Err("the HEVC decoder gave no picture".to_string());
            }
            // a plane of `rows` rows of `stride` bytes, the frame's while it lives
            pic.planes.push(core::slice::from_raw_parts(f.data[i], rows * stride as usize).to_vec());
            pic.strides.push(stride as usize);
        }
        Ok(pic)
    })();
    Some(r)
}

#[cfg(test)]
mod tests {
    #[test]
    fn heads_are_ffmpegs() {
        assert_eq!(core::mem::offset_of!(super::PacketHead, data), 24);
        assert_eq!(core::mem::offset_of!(super::PacketHead, size), 32);
        assert_eq!(core::mem::offset_of!(super::FrameHead, linesize), 64);
        assert_eq!(core::mem::offset_of!(super::FrameHead, width), 104);
        assert_eq!(core::mem::offset_of!(super::FrameHead, format), 116);
    }
}
