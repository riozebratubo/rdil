//! The desktop's own picture reader (gdk-pixbuf), for what rdil does not draw itself: an SVG.
//! Loaded the first time a picture is wanted.

use super::dl::library;
use core::ffi::{c_char, c_int, c_uint, c_void};
use std::ffi::{CString, OsStr};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::sync::{Mutex, OnceLock};

library! {
    struct Pixbuf = ["libgdk_pixbuf-2.0.so.0"] {
        fn gdk_pixbuf_new_from_file_at_scale(*const c_char, c_int, c_int, c_int, *mut *mut c_void) -> *mut c_void;
        fn gdk_pixbuf_get_width(*const c_void) -> c_int;
        fn gdk_pixbuf_get_height(*const c_void) -> c_int;
        fn gdk_pixbuf_get_rowstride(*const c_void) -> c_int;
        fn gdk_pixbuf_get_n_channels(*const c_void) -> c_int;
        fn gdk_pixbuf_read_pixels(*const c_void) -> *const u8;
        fn g_object_unref(*mut c_void);
    }
}

/// Straight RGBA, its width and height.
pub type Picture = (Vec<u8>, i32, i32);

/// Whether there is such a reader. Looked for in the folders most systems keep their libraries
/// in; a system that keeps them elsewhere has it loaded to find out.
pub fn present() -> bool {
    static HAVE: OnceLock<bool> = OnceLock::new();
    *HAVE.get_or_init(|| {
        let usual = ["/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/usr/lib64", "/usr/lib", "/lib64", "/lib"];
        usual.iter().any(|d| std::path::Path::new(d).join("libgdk_pixbuf-2.0.so.0").is_file()) || Pixbuf::get().is_some()
    })
}

/// The picture in `file` fitted into `want` pixels a side.
pub fn load_scaled(file: &OsStr, want: i32) -> Option<Picture> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner()); // one picture at a time through it
    let p = Pixbuf::get()?;
    let path = CString::new(file.as_bytes()).ok()?;
    // SAFETY: the library's own functions as its header declares them, on the object just made
    // and let go of here; the pixels are `h` rows of `stride` bytes, the last one of w * n.
    unsafe {
        let pb = (p.gdk_pixbuf_new_from_file_at_scale)(path.as_ptr(), want, want, 1, std::ptr::null_mut());
        if pb.is_null() {
            return None;
        }
        let (w, h) = ((p.gdk_pixbuf_get_width)(pb), (p.gdk_pixbuf_get_height)(pb));
        let (stride, n) = ((p.gdk_pixbuf_get_rowstride)(pb) as usize, (p.gdk_pixbuf_get_n_channels)(pb) as usize);
        let px = (p.gdk_pixbuf_read_pixels)(pb);
        let mut rgba = Vec::new();
        if !px.is_null() && w > 0 && h > 0 && (n == 3 || n == 4) {
            rgba.reserve(w as usize * h as usize * 4);
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts(px.add(y * stride), w as usize * n);
                for c in row.chunks_exact(n) {
                    rgba.extend([c[0], c[1], c[2], if n == 4 { c[3] } else { 255 }]);
                }
            }
        }
        (p.g_object_unref)(pb);
        (!rgba.is_empty()).then_some((rgba, w, h))
    }
}

/// The same of a picture that is bytes: through a file in memory only, since the reader takes a
/// file.
pub fn draw(bytes: &[u8], want: i32) -> Option<Picture> {
    unsafe extern "C" {
        fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    }
    const MFD_CLOEXEC: c_uint = 1;
    // SAFETY: a NUL-terminated name; the descriptor is this function's alone.
    let mut f = unsafe {
        let fd = memfd_create(c"rdil-picture".as_ptr(), MFD_CLOEXEC);
        if fd < 0 {
            return None;
        }
        std::fs::File::from_raw_fd(fd)
    };
    f.write_all(bytes).ok()?;
    load_scaled(OsStr::new(&format!("/proc/self/fd/{}", f.as_raw_fd())), want)
}
