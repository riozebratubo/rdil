//! HEIC, through the platform's own decoder (DIL's dil_heic.h and dil_heic_*.cpp).
//!
//! HEIC is HEVC inside HEIF, and HEVC is not something rdil carries a decoder for: every
//! platform that photographs in HEIC decodes it already, under its own licences. So the
//! file goes to the system and RGBA comes back:
//!
//! - Windows  WIC, when the HEIF Image Extensions and the HEVC Video Extensions from the
//!   Microsoft Store are installed (here)
//! - Android  ImageDecoder, Android 9 and later, through dil.DilHeic (a dex of its own in the
//!   library, build.rs)
//! - the Mac  ImageIO (rdil-sys macos/imageio.rs)
//! - Linux    the system's libheif when it is there, else rdil's own reading of the HEIF
//!   container over the system's libavcodec, a coded picture at a time (D92 stage 4)
//!
//! The picture comes back as it is meant to be seen: rotated and mirrored as the file
//! says, colour straight (not premultiplied). Stills only.
//!
//! Opt-in: compiled only under the `image-heic` feature (DIL's IMAGE_HEIC).

use crate::png::Decoded;

/// The picture, RGBA.
pub fn decode_heic(data: &[u8]) -> Result<Decoded, String> {
    imp::decode_heic(data)
}

#[cfg(windows)]
mod imp {
    //! What WIC gets wrong, measured against libheif (DIL's tests/media-image-formats):
    //! it turns YUV into RGB with BT.709's matrix whatever the file declares, so a file in
    //! BT.601 comes out with greens shifted -- undone here, the RGB taken back to YUV with
    //! BT.709 and brought forward again with the matrix the file declares. An alpha plane
    //! is not read, a clean aperture with half-pixel offsets is cropped a pixel off, and
    //! 4:2:0 chroma is upsampled its own way: those are left as Windows draws them.

    use crate::heif;
    use crate::png::Decoded;
    use rdil_sys::wic::{self, WicError};

    const NEEDS: &str = "a HEIC on Windows needs the HEIF Image Extensions and the HEVC Video Extensions from the Microsoft Store";

    /// Exif orientation (1-8) applied to `rgba`, which is `w` x `h`.
    fn orient(o: i32, rgba: &mut Vec<u8>, w: &mut usize, h: &mut usize) {
        if !(2..=8).contains(&o) {
            return;
        }
        let (sw, sh) = (*w, *h);
        let (nw, nh) = if o >= 5 { (sh, sw) } else { (sw, sh) };
        let mut out = vec![0u8; nw * nh * 4];
        for y in 0..sh {
            for x in 0..sw {
                let (dx, dy) = match o {
                    2 => (sw - 1 - x, y),          // mirrored left to right
                    3 => (sw - 1 - x, sh - 1 - y), // half a turn
                    4 => (x, sh - 1 - y),          // mirrored top to bottom
                    5 => (y, x),                   // transposed
                    6 => (sh - 1 - y, x),          // a quarter turn clockwise
                    7 => (sh - 1 - y, sw - 1 - x), // transversed
                    _ => (y, sw - 1 - x),          // a quarter turn anticlockwise
                };
                out[(dy * nw + dx) * 4..(dy * nw + dx) * 4 + 4].copy_from_slice(&rgba[(y * sw + x) * 4..(y * sw + x) * 4 + 4]);
            }
        }
        *rgba = out;
        *w = nw;
        *h = nh;
    }

    /// The matrix the file says its YUV is in: its colr nclx, or else its HEVC stream's
    /// VUI. -1 when it says nothing rdil can read -- or when the stream is deeper than 8
    /// bits, which WIC turns into RGB some other way again, not one a matrix accounts for.
    fn declared_matrix(data: &[u8]) -> i32 {
        let Ok(f) = heif::parse(data) else { return -1 };
        let Some(it) = f.item(f.primary) else { return -1 };
        let coded = if &it.ty == b"grid" && !it.tiles.is_empty() { f.item(it.tiles[0]) } else { Some(it) };
        let Some(coded) = coded else { return -1 };
        // hvcC's byte 17: the luma's bit depth less 8
        match coded.props.config {
            Some((at, len)) if len >= 23 && data[at + 17] & 7 == 0 => {}
            _ => return -1,
        }
        if it.props.has_nclx {
            return it.props.matrix;
        }
        if coded.props.has_nclx {
            return coded.props.matrix;
        }
        heif::hevc_colour(&coded.props, data).map_or(-1, |c| c.2)
    }

    fn to8(v: f32) -> u8 {
        let s = v * 255.0 + 0.5;
        if s <= 0.0 {
            0
        } else if s >= 255.0 {
            255
        } else if s.is_nan() {
            0
        } else {
            s as i32 as u8
        }
    }

    /// WIC's BT.709 undone, and `matrix`'s done in its place.
    fn rematrix(rgba: &mut [u8], matrix: i32) {
        let (kr, kb): (f32, f32) = match matrix {
            4 => (0.30, 0.11),
            5 | 6 | 2 => (0.299, 0.114), // unspecified is read as BT.601, as libheif reads it
            7 => (0.212, 0.087),
            9 | 10 => (0.2627, 0.0593),
            _ => return, // 1 is what WIC did; others are past correcting
        };
        let kg = 1.0 - kr - kb;
        for p in rgba.as_chunks_mut::<4>().0 {
            let (r, g, b) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let cb = (b - y) / 1.8556;
            let cr = (r - y) / 1.5748;
            let nr = y + 2.0 * (1.0 - kr) * cr;
            let nb = y + 2.0 * (1.0 - kb) * cb;
            let ng = (y - kr * nr - kb * nb) / kg;
            p[0] = to8(nr);
            p[1] = to8(ng);
            p[2] = to8(nb);
        }
    }

    pub fn decode_heic(data: &[u8]) -> Result<Decoded, String> {
        if data.is_empty() || data.len() > 0x7FFF_FFFF {
            return Err("an empty HEIC".into());
        }
        let pic = wic::decode_rgba(data, 64 << 20).map_err(|e| {
            match e {
                WicError::NoWic => "Windows Imaging Component is not there",
                WicError::NoStream => "WIC would not read the HEIC from memory",
                // the container read but the HEVC inside did not: the video codec is
                // what is missing
                WicError::NoCodec | WicError::NoPixels => NEEDS,
                WicError::NoDecoder => "WIC could not read the HEIC",
                WicError::NoFrame => "a HEIC with no picture WIC can find",
                WicError::BadSize => "a HEIC of a size DIL will not decode",
            }
            .to_string()
        })?;
        let mut rgba = pic.rgba;
        let (mut w, mut h) = (pic.width as usize, pic.height as usize);
        rematrix(&mut rgba, declared_matrix(data));
        orient(pic.orientation, &mut rgba, &mut w, &mut h);
        Ok(Decoded { rgba, width: w as i32, height: h as i32 })
    }
}

#[cfg(target_os = "android")]
mod imp {
    //! The bytes go to DilHeic.java, which hands back a Bitmap; its pixels are read through
    //! jnigraphics. Runs on whichever thread decodes -- usually a decode worker, which
    //! Env::here() attaches.

    use crate::png::Decoded;
    use rdil_sys::android::glue::activity;
    use rdil_sys::android::jni::{Env, Global, Val, take_thrown};
    use std::sync::OnceLock;

    static HEIC_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/heic.dex"));
    const DECODE: &std::ffi::CStr = c"([B)Landroid/graphics/Bitmap;";

    pub fn decode_heic(data: &[u8]) -> Result<Decoded, String> {
        static CLASS: OnceLock<Option<Global>> = OnceLock::new();
        if data.is_empty() || data.len() > 0x7FFF_FFFF {
            return Err("an empty HEIC".into());
        }
        let (Some(env), Some(a)) = (Env::here(), activity()) else { return Err("a HEIC needs the app running to decode it".into()) };
        if a.sdk < 28 {
            return Err("a HEIC needs Android 9 (API 28) or later".into());
        }
        let load = || {
            if HEIC_DEX.is_empty() {
                return None;
            }
            let cls = env.dex_class(&a.object, a.sdk, HEIC_DEX, "dil.DilHeic", "dil_heic.dex").filter(|c| env.has_static(c, c"decode", DECODE));
            let _ = take_thrown();
            env.global(&cls?)
        };
        let cls = CLASS.get_or_init(load).as_ref().ok_or("this build has no HEIC decoder (DilHeic.java: no JDK when it was built?)")?;
        let bytes = env.bytes(data).ok_or("no room to hand a HEIC to Android")?;
        let bmp = env.s_obj(cls, c"decode", DECODE, &[Val::L(&bytes)]);
        drop(bytes);
        let _ = take_thrown();
        let bmp = bmp.ok_or("Android could not decode the HEIC")?;
        let px = env.bitmap_rgba(&bmp);
        env.void(&bmp, c"recycle", c"()V", &[]);
        let _ = take_thrown();
        let (rgba, w, h) = px.ok_or("Android decoded the HEIC into something DIL cannot read")?;
        Ok(Decoded { rgba, width: w as i32, height: h as i32 })
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use crate::png::Decoded;

    pub fn decode_heic(data: &[u8]) -> Result<Decoded, String> {
        let (rgba, w, h) = rdil_sys::macos::imageio::decode_rgba(data, 64 << 20)?;
        Ok(Decoded { rgba, width: w as i32, height: h as i32 })
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod imp {
    //! The system's libheif when it is there: it reads the whole file. Else rdil's own
    //! reading of the container (heif.rs) over the system's libavcodec, a coded picture at
    //! a time: grids, alpha, premultiplied alpha, the clean aperture, rotation and
    //! mirroring; YUV to RGB through the matrix and range the file declares (its colr,
    //! else the HEVC stream's VUI, else BT.601), chroma taken from the nearest sample.

    use crate::heif::{self, File, Item, Props};
    use crate::png::Decoded;
    use rdil_sys::linux::heif::{self as sys, YuvPicture};

    const NONE: &str = "a HEIC on Linux needs libheif (libheif1) or FFmpeg's libavcodec installed";
    const MAX_PIXELS: u64 = 64 * 1024 * 1024;

    pub fn decode_heic(data: &[u8]) -> Result<Decoded, String> {
        if let Some(r) = sys::libheif_decode(data) {
            let (rgba, width, height) = r?;
            return Ok(Decoded { rgba, width, height });
        }
        let f = heif::parse(data)?;
        let it = f.item(f.primary).ok_or("a HEIC with no primary picture")?;
        let mut c = Canvas::default();
        decode_item(&f, it, data, false, &mut c)?;
        if let Some(a) = f.alpha_of(it.id) {
            decode_item(&f, a, data, true, &mut c)?;
            if it.prem_by == a.id {
                unpremultiply(&mut c.rgba);
            }
        }
        heif::apply_transforms(&it.props, &mut c.rgba, &mut c.w, &mut c.h);
        Ok(Decoded { rgba: c.rgba, width: c.w, height: c.h })
    }

    #[derive(Default)]
    struct Canvas {
        rgba: Vec<u8>,
        w: i32,
        h: i32,
    }

    /// A coded item as Annex B: hvcC's parameter sets, then the item's NAL units, each
    /// after a start code instead of its length.
    pub fn annex_b(props: &Props, bytes: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
        let bad = || "a HEIC picture whose HEVC does not read".to_string();
        let (at, len) = props.config.filter(|c| c.1 >= 23).ok_or_else(bad)?;
        let cfg = &data[at..at + len];
        let size = usize::from(cfg[21] & 3) + 1;
        let mut out = Vec::with_capacity(bytes.len() + len + 64);
        let mut p = 23;
        for _ in 0..cfg[22] {
            let count = usize::from(u16::from_be_bytes([*cfg.get(p + 1).ok_or_else(bad)?, *cfg.get(p + 2).ok_or_else(bad)?]));
            p += 3;
            for _ in 0..count {
                let n = usize::from(u16::from_be_bytes([*cfg.get(p).ok_or_else(bad)?, *cfg.get(p + 1).ok_or_else(bad)?]));
                let nal = cfg.get(p + 2..p + 2 + n).ok_or_else(bad)?;
                out.extend_from_slice(&[0, 0, 0, 1]);
                out.extend_from_slice(nal);
                p += 2 + n;
            }
        }
        let mut q = 0;
        while q + size <= bytes.len() {
            let n = bytes[q..q + size].iter().fold(0usize, |v, &b| v << 8 | usize::from(b));
            let nal = bytes.get(q + size..q + size + n).ok_or_else(bad)?;
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
            q += size + n;
        }
        Ok(out)
    }

    fn decode_coded(f: &File, it: &Item, data: &[u8]) -> Result<YuvPicture, String> {
        if &it.ty != b"hvc1" {
            let ty: Vec<u8> = it.ty.iter().copied().take_while(|&b| b != 0).collect();
            return Err(format!("a HEIC item of a kind DIL cannot decode ({})", String::from_utf8_lossy(&ty)));
        }
        let bytes = heif::item_bytes(f, it, data)?;
        sys::hevc_decode(&annex_b(&it.props, &bytes, data)?).ok_or(NONE)?
    }

    /// (matrix, full range): the grid's colr, the coded item's, its stream's VUI.
    fn colour(outer: &Props, coded: &Props, data: &[u8], pic: &YuvPicture) -> (i32, bool) {
        let (m, full) = if outer.has_nclx {
            (outer.matrix, outer.full_range)
        } else if coded.has_nclx {
            (coded.matrix, coded.full_range)
        } else if let Some(c) = heif::hevc_colour(coded, data) {
            (c.2, c.3)
        } else {
            (2, false)
        };
        (m, full || pic.format.starts_with("yuvj"))
    }

    fn depth(format: &str) -> u32 {
        ["p16", "p14", "p12", "p10", "p9"].iter().find(|s| format.contains(*s)).map_or(8, |s| s[1..].parse().unwrap_or(8))
    }

    /// One sample, 0..max.
    fn sample(pic: &YuvPicture, plane: usize, x: usize, y: usize, deep: bool) -> f32 {
        let row = &pic.planes[plane][y * pic.strides[plane]..];
        if deep { f32::from(u16::from_le_bytes([row[x * 2], row[x * 2 + 1]])) } else { f32::from(row[x]) }
    }

    fn to8(v: f32) -> u8 {
        (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
    }

    /// The picture's RGB into `out` (its size), or with `alpha` its luma as alpha.
    pub fn to_rgba(pic: &YuvPicture, matrix: i32, full: bool, alpha: bool, out: &mut [u8]) {
        let (w, h) = (pic.width as usize, pic.height as usize);
        let bpc = depth(&pic.format);
        let deep = bpc > 8;
        let maxv = ((1u32 << bpc) - 1) as f32;
        let s = (1u32 << (bpc - 8)) as f32;
        let (y_off, y_div) = if full { (0.0, maxv) } else { (16.0 * s, 219.0 * s) };
        let (c_off, c_div) = if full { ((maxv + 1.0) / 2.0, maxv) } else { (128.0 * s, 224.0 * s) };
        let grey = pic.planes.len() == 1;
        let sx = usize::from(pic.format.starts_with("yuv420") || pic.format.starts_with("yuvj420") || pic.format.starts_with("yuv422") || pic.format.starts_with("yuvj422"));
        let sy = usize::from(pic.format.starts_with("yuv420") || pic.format.starts_with("yuvj420"));
        let (kr, kb) = match matrix {
            1 => (0.2126, 0.0722),
            4 => (0.30, 0.11),
            7 => (0.212, 0.087),
            9 | 10 => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                let yy = (sample(pic, 0, x, y, deep) - y_off) / y_div;
                if alpha {
                    out[o + 3] = to8(yy);
                    continue;
                }
                if grey {
                    let g = to8(yy);
                    out[o..o + 3].copy_from_slice(&[g, g, g]);
                    continue;
                }
                let (cx, cy) = (x >> sx, y >> sy);
                let u = (sample(pic, 1, cx, cy, deep) - c_off) / c_div;
                let v = (sample(pic, 2, cx, cy, deep) - c_off) / c_div;
                let (r, g, b) = if matrix == 0 {
                    // identity: G, B, R in the planes
                    (v + 0.5, yy, u + 0.5)
                } else {
                    let r = yy + 2.0 * (1.0 - kr) * v;
                    let b = yy + 2.0 * (1.0 - kb) * u;
                    (r, (yy - kr * r - kb * b) / (1.0 - kr - kb), b)
                };
                out[o..o + 3].copy_from_slice(&[to8(r), to8(g), to8(b)]);
            }
        }
    }

    fn unpremultiply(rgba: &mut [u8]) {
        for p in rgba.chunks_exact_mut(4) {
            let a = u32::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }

    /// A picture item -- coded, or a grid of coded tiles -- into RGBA, or its alpha into
    /// an RGBA already the right size (avif.rs's decode_item, over libavcodec).
    fn decode_item(f: &File, it: &Item, data: &[u8], alpha: bool, c: &mut Canvas) -> Result<(), String> {
        if &it.ty != b"grid" {
            let pic = decode_coded(f, it, data)?;
            if alpha {
                if pic.width != c.w || pic.height != c.h {
                    return Err("a HEIC whose alpha is not the size of its picture".into());
                }
            } else {
                c.w = pic.width;
                c.h = pic.height;
                c.rgba = vec![255; c.w as usize * c.h as usize * 4];
            }
            let (m, full) = colour(&it.props, &it.props, data, &pic);
            to_rgba(&pic, m, full || alpha, alpha, &mut c.rgba);
            return Ok(());
        }
        let g = heif::item_bytes(f, it, data).ok().and_then(|b| heif::parse_grid(&b)).ok_or("a HEIC grid that does not read")?;
        if g.rows as usize * g.cols as usize != it.tiles.len() {
            return Err("a HEIC grid with the wrong number of tiles".into());
        }
        if u64::from(g.width) * u64::from(g.height) > MAX_PIXELS {
            return Err("a HEIC too large to decode".into());
        }
        if !alpha {
            c.w = g.width as i32;
            c.h = g.height as i32;
            c.rgba = vec![255; c.w as usize * c.h as usize * 4];
        }
        let (w, h) = (c.w as usize, c.h as usize);
        let (mut tw, mut th) = (0usize, 0usize);
        for (k, &tile_id) in it.tiles.iter().enumerate() {
            let t = f.item(tile_id).ok_or("a HEIC grid tile that is missing")?;
            let pic = decode_coded(f, t, data)?;
            if k == 0 {
                (tw, th) = (pic.width as usize, pic.height as usize);
            } else if pic.width as usize != tw || pic.height as usize != th {
                return Err("a HEIC grid whose tiles differ in size".into());
            }
            let mut tile = vec![255u8; tw * th * 4];
            let (m, full) = colour(&it.props, &t.props, data, &pic);
            to_rgba(&pic, m, full || alpha, alpha, &mut tile);
            let (col, row) = (k % g.cols as usize, k / g.cols as usize);
            for y in 0..th.min(h.saturating_sub(row * th)) {
                for x in 0..tw.min(w.saturating_sub(col * tw)) {
                    let (o, s) = (((row * th + y) * w + col * tw + x) * 4, (y * tw + x) * 4);
                    if alpha {
                        c.rgba[o + 3] = tile[s + 3];
                    } else {
                        c.rgba[o..o + 3].copy_from_slice(&tile[s..s + 3]);
                    }
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn pic(format: &str, planes: Vec<Vec<u8>>, w: i32, h: i32) -> YuvPicture {
            let strides = planes.iter().enumerate().map(|(i, p)| p.len() / if i == 0 { h as usize } else { ((h + 1) / 2) as usize }).collect();
            YuvPicture { planes, strides, width: w, height: h, format: format.into() }
        }

        #[test]
        fn limited_range_grey_and_red() {
            // 2x2 4:2:0: white, black on the first row; red's Y U V (82, 90, 240) under BT.601
            let p = pic("yuv420p", vec![vec![235, 16, 82, 82], vec![128], vec![128]], 2, 2);
            let mut out = vec![0u8; 16];
            to_rgba(&p, 6, false, false, &mut out);
            assert_eq!(&out[..3], &[255, 255, 255]);
            assert_eq!(&out[4..7], &[0, 0, 0]);
            let p = pic("yuv420p", vec![vec![82; 4], vec![90], vec![240]], 2, 2);
            to_rgba(&p, 6, false, false, &mut out);
            assert!(out[0] > 250 && out[1] < 5 && out[2] < 5, "{:?}", &out[..3]);
        }

        #[test]
        fn annex_b_from_hvcc_and_lengths() {
            // hvcC: 22 bytes, length size 4 (byte 21 = 3), one array of one 3-byte NAL
            let mut data = vec![0u8; 21];
            data.push(3);
            data.extend_from_slice(&[1, 0x20, 0, 1, 0, 3, 0x40, 0x01, 0x0c]);
            let props = Props { config: Some((0, data.len())), ..Props::default() };
            let item = [0, 0, 0, 2, 0x26, 0x01, 0, 0, 0, 1, 0xAA];
            let b = annex_b(&props, &item, &data).unwrap();
            assert_eq!(b, [0, 0, 0, 1, 0x40, 0x01, 0x0c, 0, 0, 0, 1, 0x26, 0x01, 0, 0, 0, 1, 0xAA]);
        }
    }
}

#[cfg(not(any(windows, target_os = "android", target_os = "macos", target_os = "linux")))]
mod imp {
    use crate::png::Decoded;

    pub fn decode_heic(_data: &[u8]) -> Result<Decoded, String> {
        Err("a HEIC is decoded by the platform, and this one has no decoder for it".into())
    }
}
