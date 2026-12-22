//! Text drawn with GDI into a BGRA picture, ClearType as on a screen: what OCR tests read
//! (an app's tst_ocr.cpp draws its pictures the same way).

use core::ffi::c_void;
use core::ptr::{null, null_mut};

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: *mut c_void) -> *mut c_void;
    fn DeleteDC(dc: *mut c_void) -> i32;
    fn CreateDIBSection(dc: *mut c_void, bi: *const c_void, usage: u32, bits: *mut *mut c_void, sec: *mut c_void, off: u32) -> *mut c_void;
    fn SelectObject(dc: *mut c_void, o: *mut c_void) -> *mut c_void;
    fn DeleteObject(o: *mut c_void) -> i32;
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn SetBkMode(dc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(dc: *mut c_void, color: u32) -> u32;
    fn CreateFontW(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32, out: u32, clip: u32, quality: u32, pitch: u32, face: *const u16) -> *mut c_void;
    fn TextOutW(dc: *mut c_void, x: i32, y: i32, s: *const u16, n: i32) -> i32;
    fn GdiFlush() -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseDC(hwnd: *mut c_void, dc: *mut c_void) -> i32;
    fn FillRect(dc: *mut c_void, r: *const [i32; 4], brush: *mut c_void) -> i32;
}

/// One piece of text: what, its font's height in px, where, the face and weight (400
/// normal, 600 semibold).
pub struct Text<'a> {
    pub s: &'a str,
    pub px: i32,
    pub x: i32,
    pub y: i32,
    pub font: &'a str,
    pub weight: i32,
}

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

/// A `w` x `h` BGRA picture of the texts: dark on white, or (`dark`) light on dark.
pub fn picture(w: i32, h: i32, texts: &[Text], dark: bool) -> Vec<u8> {
    #[repr(C)]
    struct Header {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bits: u16,
        compression: u32,
        image_size: u32,
        xppm: i32,
        yppm: i32,
        used: u32,
        important: u32,
    }
    let bi = Header { size: 40, width: w, height: -h, planes: 1, bits: 32, compression: 0, image_size: 0, xppm: 0, yppm: 0, used: 0, important: 0 };
    // SAFETY: a memory DC over a top-down 32-bit DIB of w x h; every object made here is
    // deleted here, and the bits are copied out before the bitmap goes.
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut bits: *mut c_void = null_mut();
        let bm = CreateDIBSection(screen, &bi as *const Header as *const c_void, 0, &mut bits, null_mut(), 0);
        let old = SelectObject(dc, bm);
        let bg = CreateSolidBrush(if dark { rgb(32, 32, 36) } else { rgb(255, 255, 255) });
        FillRect(dc, &[0, 0, w, h], bg);
        DeleteObject(bg);
        SetBkMode(dc, 1);
        SetTextColor(dc, if dark { rgb(235, 235, 235) } else { rgb(20, 20, 20) });
        for t in texts {
            let face: Vec<u16> = t.font.encode_utf16().chain([0]).collect();
            // DEFAULT_CHARSET 1, CLEARTYPE_QUALITY 5
            let f = CreateFontW(-t.px, 0, 0, 0, t.weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            let of = SelectObject(dc, f);
            let s: Vec<u16> = t.s.encode_utf16().collect();
            TextOutW(dc, t.x, t.y, if s.is_empty() { null() } else { s.as_ptr() }, s.len() as i32);
            SelectObject(dc, of);
            DeleteObject(f);
        }
        GdiFlush();
        let out = if bits.is_null() { vec![0u8; (w * h * 4) as usize] } else { core::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec() };
        SelectObject(dc, old);
        DeleteObject(bm);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        out
    }
}
