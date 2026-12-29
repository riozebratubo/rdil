//! HEIC (and anything else ImageIO reads) to straight RGBA (DIL's dil_heic_apple.mm).
//!
//! The picture is asked for as a "thumbnail" as large as the picture itself: that is
//! ImageIO's way of handing back an image with its orientation (HEIF's irot/imir) applied.
//! It is drawn into an sRGB bitmap -- a Display P3 photo converted, as rdil draws
//! everything as sRGB -- which CoreGraphics only keeps premultiplied, so the colour is
//! divided back out after.

#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations)]

use super::cf::{CFDictionaryRef, CFIndex, CFStringRef, CFTypeRef, Cf, dict, dict_get, kCFBooleanTrue, number_i64, number_value_i32};
use core::ffi::c_void;
use core::ptr::null;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreateWithBytesNoCopy(alloc: *const c_void, bytes: *const u8, n: CFIndex, dealloc: *const c_void) -> CFTypeRef;
    static kCFAllocatorNull: *const c_void;
}

/// ImageIO, opened the first time a picture is: an app that never decodes HEIC does not
/// load it.
struct Io {
    _lib: super::dl::Library,
    source_with_data: unsafe extern "C" fn(CFTypeRef, CFDictionaryRef) -> CFTypeRef,
    count: unsafe extern "C" fn(CFTypeRef) -> usize,
    properties_at: unsafe extern "C" fn(CFTypeRef, usize, CFDictionaryRef) -> CFDictionaryRef,
    thumbnail_at: unsafe extern "C" fn(CFTypeRef, usize, CFDictionaryRef) -> CFTypeRef,
    pixel_width: CFStringRef,
    pixel_height: CFStringRef,
    from_image_always: CFStringRef,
    with_transform: CFStringRef,
    max_pixel_size: CFStringRef,
    cache_immediately: CFStringRef,
}

// SAFETY: function pointers and constant CFStrings of a library kept loaded for the process.
unsafe impl Send for Io {}
// SAFETY: as above.
unsafe impl Sync for Io {}

fn io() -> Option<&'static Io> {
    static I: std::sync::OnceLock<Option<Io>> = std::sync::OnceLock::new();
    I.get_or_init(|| {
        let lib = super::dl::Library::open(&[c"/System/Library/Frameworks/ImageIO.framework/ImageIO"])?;
        macro_rules! f {
            ($n:literal) => {
                // SAFETY: the function ImageIO exports under that name, of the declared type.
                unsafe { core::mem::transmute::<*mut c_void, _>(lib.symbol($n)?) }
            };
        }
        macro_rules! k {
            ($n:literal) => {
                // SAFETY: the address of a CFStringRef constant ImageIO exports.
                unsafe { *(lib.symbol($n)? as *const CFStringRef) }
            };
        }
        Some(Io {
            source_with_data: f!(c"CGImageSourceCreateWithData"),
            count: f!(c"CGImageSourceGetCount"),
            properties_at: f!(c"CGImageSourceCopyPropertiesAtIndex"),
            thumbnail_at: f!(c"CGImageSourceCreateThumbnailAtIndex"),
            pixel_width: k!(c"kCGImagePropertyPixelWidth"),
            pixel_height: k!(c"kCGImagePropertyPixelHeight"),
            from_image_always: k!(c"kCGImageSourceCreateThumbnailFromImageAlways"),
            with_transform: k!(c"kCGImageSourceCreateThumbnailWithTransform"),
            max_pixel_size: k!(c"kCGImageSourceThumbnailMaxPixelSize"),
            cache_immediately: k!(c"kCGImageSourceShouldCacheImmediately"),
            _lib: lib,
        })
    })
    .as_ref()
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(i: CFTypeRef) -> usize;
    fn CGImageGetHeight(i: CFTypeRef) -> usize;
    fn CGColorSpaceCreateWithName(name: CFStringRef) -> CFTypeRef;
    fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, cs: CFTypeRef, info: u32) -> CFTypeRef;
    fn CGContextSetInterpolationQuality(c: CFTypeRef, quality: i32);
    fn CGContextSetBlendMode(c: CFTypeRef, mode: i32);
    fn CGContextDrawImage(c: CFTypeRef, r: CGRect, i: CFTypeRef);
    static kCGColorSpaceSRGB: CFStringRef;
}

const ALPHA_PREMULTIPLIED_LAST: u32 = 1;
const BYTE_ORDER_32_BIG: u32 = 4 << 12;
const BLEND_COPY: i32 = 17;
const INTERPOLATION_HIGH: i32 = 3;

/// `image` (a CGImage; null: None) drawn into `most` pixels a side at most, its own shape kept,
/// as straight RGBA.
pub(crate) fn pixels_of(image: CFTypeRef, most: usize) -> Option<(Vec<u8>, i32, i32)> {
    if image.is_null() {
        return None;
    }
    let (iw, ih) = unsafe { (CGImageGetWidth(image), CGImageGetHeight(image)) };
    if iw == 0 || ih == 0 {
        return None;
    }
    let scale = (most as f64 / iw.max(ih) as f64).min(1.0);
    let of = |n: usize| ((n as f64 * scale + 0.5) as usize).max(1);
    let (w, h) = (of(iw), of(ih));
    Some((drawn(image, w, h)?, w as i32, h as i32))
}

/// ...into `w` by `h` pixels.
fn drawn(image: CFTypeRef, w: usize, h: usize) -> Option<Vec<u8>> {
    let mut rgba = vec![0u8; w * h * 4];
    let cs = Cf(unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) });
    let ctx = Cf(unsafe { CGBitmapContextCreate(rgba.as_mut_ptr().cast(), w, h, 8, w * 4, cs.0, ALPHA_PREMULTIPLIED_LAST | BYTE_ORDER_32_BIG) });
    if ctx.is_null() {
        return None;
    }
    unsafe {
        CGContextSetInterpolationQuality(ctx.0, INTERPOLATION_HIGH);
        CGContextSetBlendMode(ctx.0, BLEND_COPY);
        CGContextDrawImage(ctx.0, CGRect { x: 0.0, y: 0.0, w: w as f64, h: h as f64 }, image);
    }
    drop(ctx);
    // (drawn with its colours already multiplied by how solid each dot is: divided back)
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a == 0 || a == 255 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
    }
    Some(rgba)
}

fn number(d: CFDictionaryRef, key: CFStringRef) -> i32 {
    dict_get(d, key).and_then(number_value_i32).unwrap_or(0)
}

/// The picture's straight RGBA, width and height; or why not. `max_pixels` bounds w*h.
pub fn decode_rgba(data: &[u8], max_pixels: i64) -> Result<(Vec<u8>, usize, usize), &'static str> {
    if data.is_empty() {
        return Err("an empty HEIC");
    }
    let Some(io) = io() else { return Err("ImageIO is not there") };
    let bytes = Cf(unsafe { CFDataCreateWithBytesNoCopy(null(), data.as_ptr(), data.len() as CFIndex, kCFAllocatorNull) });
    let src = Cf(if bytes.is_null() { null() } else { unsafe { (io.source_with_data)(bytes.0, null()) } });
    if src.is_null() || unsafe { (io.count)(src.0) } < 1 {
        return Err("ImageIO could not read the HEIC");
    }
    let props = Cf(unsafe { (io.properties_at)(src.0, 0, null()) });
    let (pw, ph) = if props.is_null() { (0, 0) } else { (number(props.0, io.pixel_width), number(props.0, io.pixel_height)) };
    if pw <= 0 || ph <= 0 || i64::from(pw) * i64::from(ph) > max_pixels {
        return Err("a HEIC of a size DIL will not decode");
    }
    let largest = pw.max(ph);
    let max_size = number_i64(i64::from(largest));
    let yes = unsafe { kCFBooleanTrue };
    let opts = dict(&[(io.from_image_always, yes), (io.with_transform, yes), (io.max_pixel_size, max_size.0), (io.cache_immediately, yes)]);
    let img = Cf(unsafe { (io.thumbnail_at)(src.0, 0, opts.0) });
    if img.is_null() {
        return Err("ImageIO could not decode the HEIC");
    }
    let (w, h) = unsafe { (CGImageGetWidth(img.0), CGImageGetHeight(img.0)) };
    let rgba = drawn(img.0, w, h).ok_or("no room to draw the HEIC into")?;
    Ok((rgba, w, h))
}
