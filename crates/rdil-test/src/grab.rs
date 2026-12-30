//! Picture checks (DIL Test's layer 4, dil_test_grab).
//!
//! ```ignore
//! let shot = rdil_test::grab::grab_draw_list(&dl, 640, 480);
//! verify!(shot.matches("golden/counter_1.png", MatchOptions::default()));
//! ```
//!
//! [`grab_draw_list`] needs an offscreen GL context, made once per thread (a hidden
//! window's on Windows) and kept current for the rest of it: there is no second one to
//! switch to and nothing else in a test process draws. DIL's golden pictures are OpenGL's,
//! so that is the backend a grab draws with.
//!
//! [`Bitmap::matches`] compares a per-pixel colour distance (0..1, over the four
//! straight-alpha channels, so a fully transparent pixel always matches another) against
//! `tolerance`; up to `max_px` pixels beyond that still pass, to absorb GPU antialiasing
//! differences between runs and machines. `-update-goldens` writes the grab as the golden
//! instead of comparing, for when a change is intended; the result is reviewed like any
//! other file. On a mismatch, or a missing or wrongly-sized golden, "<golden
//! stem>.actual.png" (and, when there was something to diff against, "....diff.png": red
//! over a faded copy of the golden) are written beside the golden and their paths logged
//! (tag "rdil::test") -- the check that wraps `matches` only ever says which call failed;
//! this says why. A missing golden directory is made.

use rdil_core::log;
use rdil_render::draw::DrawList;
use std::cell::Cell;

/// How close a grab must be to its golden.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchOptions {
    /// 0..1 per pixel; 0 needs an exact match
    pub tolerance: f64,
    /// pixels allowed past `tolerance` before it fails
    pub max_px: i32,
}

impl Default for MatchOptions {
    fn default() -> MatchOptions {
        MatchOptions { tolerance: 0.02, max_px: 0 }
    }
}

/// A picture: straight alpha, 4 bytes a pixel, rows top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub rgba: Vec<u8>,
}

/// Straight-alpha, 4 channels, 0..1: a fully transparent pixel always matches another
/// regardless of its (meaningless) colour bytes.
fn pixel_distance(a: &[u8], b: &[u8]) -> f64 {
    if a[3] == 0 && b[3] == 0 {
        return 0.0;
    }
    let d: i32 = (0..4).map(|c| (a[c] as i32 - b[c] as i32).abs()).sum();
    d as f64 / (4.0 * 255.0)
}

fn strip_ext(path: &str) -> &str {
    let slash = path.rfind(['/', '\\']);
    match path.rfind('.') {
        Some(dot) if slash.is_none_or(|s| dot > s) => &path[..dot],
        _ => path,
    }
}

/// Writes a PNG, making the directory it goes in when missing: a suite's first
/// -update-goldens, or its first run with no golden/ yet.
fn write_png(path: &str, rgba: &[u8], w: i32, h: i32) -> bool {
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    rdil_image::encode::write_image_file(path, rgba, w, h, 90)
}

impl Bitmap {
    pub fn ok(&self) -> bool {
        self.w > 0 && self.h > 0 && !self.rgba.is_empty()
    }

    /// Just the region (x, y, w, h) in screen px covers, clamped to this bitmap: what a
    /// grab of one item is -- the whole screen grabbed once and cropped, so the golden
    /// shows exactly what a user would see there, including anything drawn over it.
    pub fn crop(&self, x: f32, y: f32, w: f32, h: f32) -> Bitmap {
        if !self.ok() {
            return Bitmap::default();
        }
        let x0 = (x.floor() as i32).max(0);
        let y0 = (y.floor() as i32).max(0);
        let x1 = ((x + w).ceil() as i32).min(self.w);
        let y1 = ((y + h).ceil() as i32).min(self.h);
        if x1 <= x0 || y1 <= y0 {
            return Bitmap::default();
        }
        let (ow, oh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut rgba = Vec::with_capacity(ow * oh * 4);
        for row in 0..oh {
            let at = ((row + y0 as usize) * self.w as usize + x0 as usize) * 4;
            rgba.extend_from_slice(&self.rgba[at..at + ow * 4]);
        }
        Bitmap { w: ow as i32, h: oh as i32, rgba }
    }

    /// Whether this is the golden at `golden_path`, within `opts`; with -update-goldens,
    /// writes it there instead.
    pub fn matches(&self, golden_path: &str, opts: MatchOptions) -> bool {
        if !self.ok() {
            log::error("rdil::test", &format!("matches({golden_path}): grab() produced nothing to compare"));
            return false;
        }
        let (w, h) = (self.w, self.h);
        if crate::update_goldens() {
            if !write_png(golden_path, &self.rgba, w, h) {
                log::error("rdil::test", &format!("matches({golden_path}): could not write the golden"));
                return false;
            }
            log::info("rdil::test", &format!("golden written: {golden_path}"));
            return true;
        }
        let stem = strip_ext(golden_path);
        let actual = format!("{stem}.actual.png");
        let Ok(file) = std::fs::read(golden_path) else {
            write_png(&actual, &self.rgba, w, h);
            log::error("rdil::test", &format!("matches({golden_path}): no golden there; wrote {actual} (-update-goldens to accept it)"));
            return false;
        };
        let golden = match rdil_image::png::decode_png(&file) {
            Ok(g) => g,
            Err(err) => {
                log::error("rdil::test", &format!("matches({golden_path}): does not decode as a PNG: {err}"));
                return false;
            }
        };
        if golden.width != w || golden.height != h {
            write_png(&actual, &self.rgba, w, h);
            log::error("rdil::test", &format!("matches({golden_path}): golden is {}x{}, the grab is {w}x{h}; wrote {actual}", golden.width, golden.height));
            return false;
        }
        let mut different = 0;
        let mut diff = vec![0u8; self.rgba.len()];
        for ((a, g), d) in self.rgba.as_chunks::<4>().0.iter().zip(golden.rgba.as_chunks::<4>().0).zip(diff.as_chunks_mut::<4>().0) {
            // a faded copy of the golden, with a bad pixel painted solid red, so the
            // shape of the mismatch reads at a glance
            if pixel_distance(a, g) > opts.tolerance {
                different += 1;
                d[..3].copy_from_slice(&[255, 0, 0]);
            } else {
                for c in 0..3 {
                    d[c] = g[c] / 4 + 96;
                }
            }
            d[3] = 255;
        }
        if different <= opts.max_px {
            return true;
        }
        let diffp = format!("{stem}.diff.png");
        write_png(&actual, &self.rgba, w, h);
        write_png(&diffp, &diff, w, h);
        log::error("rdil::test", &format!("matches({golden_path}): {different} px differ by more than {:.3} ({} allowed); wrote {actual} and {diffp}", opts.tolerance, opts.max_px));
        false
    }
}

thread_local! {
    /// None until tried; then whether the context is there.
    static CONTEXT: Cell<Option<bool>> = const { Cell::new(None) };
    /// The first try was the quiet one and failed: the first grab says so, once.
    static FAILED_QUIET: Cell<bool> = const { Cell::new(false) };
}

// The software renderer draws into memory: there is no context to make, on any system.
#[cfg(feature = "soft")]
fn make_context() -> bool {
    true
}

#[cfg(all(windows, not(feature = "soft")))]
fn make_context() -> bool {
    // A window never shown and its context, current on this thread for the rest of the
    // process: a test program draws nothing else, so it is never let go of.
    let Some(context) = rdil_sys::wgl::HiddenContext::new() else { return false };
    let Ok(gl) = context.load_gl() else { return false };
    rdil_render::gpu::gl::set_gl(gl);
    std::mem::forget(context);
    true
}

#[cfg(all(target_os = "android", not(feature = "soft")))]
fn make_context() -> bool {
    // an OpenGL ES context current on no window (or on a 1 x 1 pbuffer), for the rest of
    // the thread
    let Ok(d) = rdil_sys::android::egl::Display::open() else { return false };
    let Some(c) = d.context() else { return false };
    if !d.make_current(None, c) && !d.make_current(d.pbuffer(), c) {
        return false;
    }
    let Ok(gl) = d.load_gl() else { return false };
    rdil_render::gpu::gl::set_gl(gl);
    true
}

#[cfg(all(target_os = "linux", not(feature = "soft")))]
fn make_context() -> bool {
    use rdil_sys::linux::egl::{Context, Platform};
    // Mesa's surfaceless platform: no window system needed (DIL's headless runs)
    // SAFETY: the surfaceless platform takes no native display.
    let Ok(context) = (unsafe { Context::create(Platform::Surfaceless, core::ptr::null_mut()) }) else { return false };
    if !context.make_current(None) && !context.make_current(context.pbuffer(1, 1)) {
        return false;
    }
    let Ok(gl) = context.load_gl() else { return false };
    rdil_render::gpu::gl::set_gl(gl);
    std::mem::forget(context);
    true
}

#[cfg(all(not(any(windows, target_os = "android", target_os = "linux")), not(feature = "soft")))]
fn make_context() -> bool {
    // (the CGL and EAGL contexts come with their hosts: R12, R13)
    false
}

/// Made once, kept for the rest of the thread.
fn ensure_context(quiet: bool) -> bool {
    match CONTEXT.get() {
        None => {
            #[cfg(not(feature = "soft"))]
            let ok = make_context() && rdil_render::gpu::gl::init();
            #[cfg(feature = "soft")]
            let ok = make_context() && rdil_render::gpu::init();
            CONTEXT.set(Some(ok));
            if !ok {
                if quiet {
                    FAILED_QUIET.set(true);
                } else {
                    log::error("rdil::test", "grab(): the offscreen GL context could not be made ready");
                }
            }
            ok
        }
        Some(ok) => {
            if !ok && !quiet && FAILED_QUIET.replace(false) {
                log::error("rdil::test", "grab(): no offscreen graphics context on this machine; picture checks will all fail");
            }
            ok
        }
    }
}

/// Makes the offscreen context now, if it is not made yet, without logging anything when
/// there is none (the first [`grab_draw_list`] then says so). A screen calls it before its
/// first frame: a frame built before the context exists records its text against atlas
/// pages that have no texture yet, which is how the first picture of a process lost its
/// text.
pub fn prepare_grab_context() -> bool {
    ensure_context(true)
}

/// Renders `dl` (already built this frame, `w` x `h` screen px) offscreen and reads it
/// back. An empty (not ok) Bitmap if the context could not be made or the render failed --
/// logged once, not on every call.
pub fn grab_draw_list(dl: &DrawList, w: i32, h: i32) -> Bitmap {
    let mut bmp = Bitmap::default();
    if !ensure_context(false) {
        return bmp;
    }
    #[cfg(not(feature = "soft"))]
    let drawn = rdil_render::gpu::gl::render_to_rgba(dl, w, h, &mut bmp.rgba);
    #[cfg(feature = "soft")]
    let drawn = rdil_render::gpu::render_to_rgba(dl, w, h, &mut bmp.rgba);
    if !drawn {
        log::error("rdil::test", &format!("grab(): render_to_rgba({w}, {h}) failed"));
        bmp.rgba.clear();
        return bmp;
    }
    bmp.w = w;
    bmp.h = h;
    bmp
}
