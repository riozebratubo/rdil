//! EGL, as rdil's Android host uses it (DIL's dil_app_android.cpp): the default display, an
//! OpenGL ES 3 context, window surfaces, and partial redraw's extensions (P14).
//!
//! The handles are plain values, as EGL's are: Android's EGL checks each one it is given
//! against what the display made, and answers an error for one that is gone.

use super::glue::Window;
use super::ndk::gles_symbol;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};

type Raw = *mut c_void;

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetDisplay(native: Raw) -> Raw;
    fn eglInitialize(d: Raw, major: *mut i32, minor: *mut i32) -> u32;
    fn eglTerminate(d: Raw) -> u32;
    fn eglChooseConfig(d: Raw, attrs: *const i32, configs: *mut Raw, size: i32, count: *mut i32) -> u32;
    fn eglGetConfigAttrib(d: Raw, c: Raw, attr: i32, value: *mut i32) -> u32;
    fn eglCreateWindowSurface(d: Raw, c: Raw, win: Raw, attrs: *const i32) -> Raw;
    fn eglCreatePbufferSurface(d: Raw, c: Raw, attrs: *const i32) -> Raw;
    fn eglDestroySurface(d: Raw, s: Raw) -> u32;
    fn eglCreateContext(d: Raw, c: Raw, share: Raw, attrs: *const i32) -> Raw;
    fn eglDestroyContext(d: Raw, c: Raw) -> u32;
    fn eglMakeCurrent(d: Raw, draw: Raw, read: Raw, c: Raw) -> u32;
    fn eglQuerySurface(d: Raw, s: Raw, attr: i32, value: *mut i32) -> u32;
    fn eglQueryString(d: Raw, name: i32) -> *const c_char;
    fn eglSwapBuffers(d: Raw, s: Raw) -> u32;
    fn eglSwapInterval(d: Raw, interval: i32) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglGetError() -> i32;
}

pub const CONTEXT_LOST: i32 = 0x300E;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface(Raw);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context(Raw);

/// The default display, initialised, and the config rdil draws with (GLES 3, RGB888, no
/// depth).
#[derive(Clone, Copy, Debug)]
pub struct Display {
    d: Raw,
    config: Raw,
    visual: i32,
}

/// A rectangle in GL's rows, which count from the bottom: x, y, width, height.
pub type GlRect = [i32; 4];

type Rects = unsafe extern "C" fn(Raw, Raw, *const i32, i32) -> u32;

/// What partial redraw has to work with, looked up once per display.
#[derive(Clone, Copy, Debug, Default)]
pub struct Damage {
    /// EGL_EXT_buffer_age
    pub age: bool,
    set: Option<Rects>,
    swap: Option<Rects>,
}

impl Damage {
    /// eglSetDamageRegionKHR
    pub fn can_set(&self) -> bool {
        self.set.is_some()
    }
    /// eglSwapBuffersWithDamageKHR or EXT
    pub fn can_swap(&self) -> bool {
        self.swap.is_some()
    }
}

/// The last call's error.
pub fn error() -> i32 {
    // SAFETY: no arguments.
    unsafe { eglGetError() }
}

impl Display {
    /// Err says which step failed.
    pub fn open() -> Result<Display, &'static str> {
        // EGL_RENDERABLE_TYPE ES3, EGL_SURFACE_TYPE window, RGB 8, depth 0
        let attrs = [0x3040, 0x40, 0x3033, 0x4, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3025, 0, 0x3038];
        // SAFETY: the default display; the attribute list ends with EGL_NONE; each out
        // parameter is one value of the caller's.
        unsafe {
            let d = eglGetDisplay(null_mut());
            if d.is_null() || eglInitialize(d, null_mut(), null_mut()) == 0 {
                return Err("eglInitialize failed");
            }
            let (mut config, mut n, mut visual) = (null_mut(), 0, 0);
            if eglChooseConfig(d, attrs.as_ptr(), &mut config, 1, &mut n) == 0 || n < 1 {
                eglTerminate(d);
                return Err("no matching EGLConfig");
            }
            eglGetConfigAttrib(d, config, 0x302E, &mut visual); // EGL_NATIVE_VISUAL_ID
            Ok(Display { d, config, visual })
        }
    }

    /// The display's resources go with it: every context and surface not current.
    pub fn terminate(&self) {
        // SAFETY: the display.
        unsafe { eglTerminate(self.d) };
    }

    pub fn has(&self, name: &str) -> bool {
        // SAFETY: the display's own NUL-terminated list, EGL's for its life; or null.
        let ext = unsafe { eglQueryString(self.d, 0x3055) };
        // SAFETY: as above.
        !ext.is_null() && unsafe { CStr::from_ptr(ext) }.to_bytes().split(|b| *b == b' ').any(|e| e == name.as_bytes())
    }

    /// P14's extensions.
    pub fn damage(&self) -> Damage {
        // SAFETY: a non-null answer is the entry point of that name, and all three have
        // the same signature: (display, surface, rects, count).
        let f = |name: &CStr| unsafe {
            let p = eglGetProcAddress(name.as_ptr());
            (!p.is_null()).then(|| core::mem::transmute::<*const c_void, Rects>(p))
        };
        let partial = self.has("EGL_KHR_partial_update");
        Damage {
            // KHR_partial_update brings the same query
            age: self.has("EGL_EXT_buffer_age") || partial,
            set: if partial { f(c"eglSetDamageRegionKHR") } else { None },
            swap: if self.has("EGL_KHR_swap_buffers_with_damage") {
                f(c"eglSwapBuffersWithDamageKHR")
            } else if self.has("EGL_EXT_swap_buffers_with_damage") {
                f(c"eglSwapBuffersWithDamageEXT")
            } else {
                None
            },
        }
    }

    /// A surface for the window, whose buffers take the config's format.
    pub fn window_surface(&self, w: &Window<'_>) -> Option<Surface> {
        w.set_format(self.visual);
        // SAFETY: a live window, held by `w`.
        let s = unsafe { eglCreateWindowSurface(self.d, self.config, w.raw(), null()) };
        (!s.is_null()).then_some(Surface(s))
    }

    /// A 1 x 1 surface with no window.
    pub fn pbuffer(&self) -> Option<Surface> {
        let attrs = [0x3057, 1, 0x3056, 1, 0x3038];
        // SAFETY: a list ending with EGL_NONE.
        let s = unsafe { eglCreatePbufferSurface(self.d, self.config, attrs.as_ptr()) };
        (!s.is_null()).then_some(Surface(s))
    }

    pub fn destroy_surface(&self, s: Surface) {
        // SAFETY: EGL checks the handle.
        unsafe { eglDestroySurface(self.d, s.0) };
    }

    /// An OpenGL ES 3 context.
    pub fn context(&self) -> Option<Context> {
        let attrs = [0x3098, 3, 0x3038];
        // SAFETY: a list ending with EGL_NONE.
        let c = unsafe { eglCreateContext(self.d, self.config, null_mut(), attrs.as_ptr()) };
        (!c.is_null()).then_some(Context(c))
    }

    pub fn destroy_context(&self, c: Context) {
        // SAFETY: EGL checks the handle.
        unsafe { eglDestroyContext(self.d, c.0) };
    }

    /// The context made current on `s`, or on no surface at all (None: only where the
    /// display has EGL_KHR_surfaceless_context).
    pub fn make_current(&self, s: Option<Surface>, c: Context) -> bool {
        let s = s.map_or(null_mut(), |s| s.0);
        // SAFETY: EGL checks the handles.
        unsafe { eglMakeCurrent(self.d, s, s, c.0) != 0 }
    }

    pub fn release_current(&self) {
        // SAFETY: nothing is current after it.
        unsafe { eglMakeCurrent(self.d, null_mut(), null_mut(), null_mut()) };
    }

    /// The surface's size, px.
    pub fn size(&self, s: Surface) -> (i32, i32) {
        (self.query(s, 0x3057), self.query(s, 0x3056))
    }

    /// How many frames ago the buffer to be drawn was shown; 0: it holds nothing known.
    pub fn buffer_age(&self, s: Surface) -> i32 {
        self.query(s, 0x313D)
    }

    fn query(&self, s: Surface, attr: i32) -> i32 {
        let mut v = 0;
        // SAFETY: one value of ours to write.
        unsafe { eglQuerySurface(self.d, s.0, attr, &mut v) };
        v
    }

    pub fn swap_interval(&self, n: i32) {
        // SAFETY: the display.
        unsafe { eglSwapInterval(self.d, n) };
    }

    pub fn swap(&self, s: Surface) -> bool {
        // SAFETY: EGL checks the handle.
        unsafe { eglSwapBuffers(self.d, s.0) != 0 }
    }

    /// Before anything of the frame is drawn: what the driver may leave as it was.
    pub fn set_damage(&self, f: &Damage, s: Surface, r: GlRect) {
        if let Some(set) = f.set {
            // SAFETY: one rectangle of four values.
            unsafe { set(self.d, s.0, r.as_ptr(), 1) };
        }
    }

    /// Shows the frame, saying what changed in it.
    pub fn swap_with_damage(&self, f: &Damage, s: Surface, r: GlRect) -> bool {
        match f.swap {
            // SAFETY: one rectangle of four values.
            Some(swap) => unsafe { swap(self.d, s.0, r.as_ptr(), 1) != 0 },
            None => self.swap(s),
        }
    }

    /// The current context's GL: None with the entry point that is missing.
    pub fn load_gl(&self) -> Result<crate::gl::Gl, &'static str> {
        // SAFETY: the caller has just made the context current on this thread (a Gl is
        // only asked for then), and both lookups answer OpenGL ES's own functions, which
        // Android dispatches to the thread's current context.
        unsafe {
            crate::gl::Gl::load(&mut |name| {
                let p = eglGetProcAddress(name.as_ptr());
                if p.is_null() { gles_symbol(name) } else { p }
            })
        }
    }
}
