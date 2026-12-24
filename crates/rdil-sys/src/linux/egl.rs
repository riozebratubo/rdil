//! EGL on Linux (DIL's dil_egl.cpp), loaded at run time: one display, one config and one
//! context -- desktop OpenGL 3.3 core, or OpenGL ES 3 where that is all the driver offers
//! -- and any number of window surfaces on them, on Wayland (wl_egl_window), X11 (a
//! Window) or none at all (the headless test runs: Mesa's surfaceless platform, with
//! llvmpipe).

use super::dl::library;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};

type Raw = *mut c_void;

library! {
    pub struct Egl = ["libEGL.so.1", "libEGL.so"] {
        fn eglGetDisplay(Raw) -> Raw;
        fn eglInitialize(Raw, *mut i32, *mut i32) -> u32;
        fn eglTerminate(Raw) -> u32;
        fn eglBindAPI(u32) -> u32;
        fn eglChooseConfig(Raw, *const i32, *mut Raw, i32, *mut i32) -> u32;
        fn eglGetConfigAttrib(Raw, Raw, i32, *mut i32) -> u32;
        fn eglCreateWindowSurface(Raw, Raw, usize, *const i32) -> Raw;
        fn eglCreatePbufferSurface(Raw, Raw, *const i32) -> Raw;
        fn eglDestroySurface(Raw, Raw) -> u32;
        fn eglCreateContext(Raw, Raw, Raw, *const i32) -> Raw;
        fn eglDestroyContext(Raw, Raw) -> u32;
        fn eglMakeCurrent(Raw, Raw, Raw, Raw) -> u32;
        fn eglGetCurrentSurface(i32) -> Raw;
        fn eglQuerySurface(Raw, Raw, i32, *mut i32) -> u32;
        fn eglQueryString(Raw, i32) -> *const c_char;
        fn eglSwapBuffers(Raw, Raw) -> u32;
        fn eglSwapInterval(Raw, i32) -> u32;
        fn eglGetProcAddress(*const c_char) -> *const c_void;
        fn eglGetError() -> i32;
    }
    optional {
        fn eglGetPlatformDisplay(u32, Raw, *const isize) -> Raw;
        fn eglCreatePlatformWindowSurface(Raw, Raw, Raw, *const isize) -> Raw;
    }
}

/// The GL functions for the context current on this thread, made by whoever it was (the
/// preview's reload library draws into its shell's context).
pub fn load_current_gl() -> Result<crate::gl::Gl, &'static str> {
    let e = Egl::get().ok_or("no EGL")?;
    // SAFETY: eglGetProcAddress answers GL's functions for the current context
    // (EGL_KHR_get_all_proc_addresses); with none current, Gl::load finds them missing.
    unsafe { crate::gl::Gl::load(&mut |name| (e.eglGetProcAddress)(name.as_ptr())) }
}

/// One plane of a picture in a DMABUF.
#[derive(Clone, Copy, Debug)]
pub struct DmaPlane {
    pub fd: i32,
    pub offset: u32,
    pub pitch: u32,
    /// DRM's: the bytes of a pixel, as one is read
    pub fourcc: u32,
    pub w: i32,
    pub h: i32,
}

/// A DMABUF's plane as GL can sample it, on the display current when it was made.
#[derive(Debug)]
pub struct PlaneImage {
    display: Raw,
    image: Raw,
}

struct ImageFns {
    create: unsafe extern "C" fn(Raw, Raw, u32, Raw, *const i32) -> Raw,
    destroy: unsafe extern "C" fn(Raw, Raw) -> u32,
    /// OES_EGL_image's, for the context current then
    target: unsafe extern "C" fn(u32, Raw),
    display: unsafe extern "C" fn() -> Raw,
}

fn image_fns() -> Option<&'static ImageFns> {
    static F: std::sync::OnceLock<Option<ImageFns>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let e = Egl::get()?;
        let get = |name: &CStr| {
            // SAFETY: a NUL-terminated name.
            let p = unsafe { (e.eglGetProcAddress)(name.as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        // SAFETY: each entry point has the signature its extension gives it
        // (EGL_KHR_image_base, GL_OES_EGL_image) or, for the display, EGL 1.0.
        unsafe {
            Some(ImageFns {
                create: core::mem::transmute::<*const c_void, unsafe extern "C" fn(Raw, Raw, u32, Raw, *const i32) -> Raw>(get(c"eglCreateImageKHR")?),
                destroy: core::mem::transmute::<*const c_void, unsafe extern "C" fn(Raw, Raw) -> u32>(get(c"eglDestroyImageKHR")?),
                target: core::mem::transmute::<*const c_void, unsafe extern "C" fn(u32, Raw)>(get(c"glEGLImageTargetTexture2DOES")?),
                display: core::mem::transmute::<*const c_void, unsafe extern "C" fn() -> Raw>(get(c"eglGetCurrentDisplay")?),
            })
        }
    })
    .as_ref()
}

impl PlaneImage {
    /// None without EGL_EXT_image_dma_buf_import, or when the driver refuses the plane. The
    /// descriptor stays the caller's, and may be closed after.
    pub fn import(p: &DmaPlane) -> Option<PlaneImage> {
        const LINUX_DMA_BUF: u32 = 0x3270;
        let f = image_fns()?;
        // width, height, fourcc, plane 0's descriptor, offset and pitch
        let attributes = [0x3057, p.w, 0x3056, p.h, 0x3271, p.fourcc as i32, 0x3272, p.fd, 0x3273, p.offset as i32, 0x3274, p.pitch as i32, NONE];
        // SAFETY: the display current here, no context and no buffer (what LINUX_DMA_BUF
        // asks), a list ending in EGL_NONE. A bad plane is refused.
        unsafe {
            let display = (f.display)();
            let image = (f.create)(display, null_mut(), LINUX_DMA_BUF, null_mut(), attributes.as_ptr());
            (!image.is_null()).then_some(PlaneImage { display, image })
        }
    }

    /// The texture bound to GL_TEXTURE_2D is this picture from now on, for as long as it is
    /// kept, even past this value.
    pub fn bind_to_texture(&self) {
        const TEXTURE_2D: u32 = 0x0DE1;
        if let Some(f) = image_fns() {
            // SAFETY: a live image, on the current context's display.
            unsafe { (f.target)(TEXTURE_2D, self.image) };
        }
    }
}

impl Drop for PlaneImage {
    fn drop(&mut self) {
        if let Some(f) = image_fns() {
            // SAFETY: the image this holds, once.
            unsafe { (f.destroy)(self.display, self.image) };
        }
    }
}

const NONE: i32 = 0x3038;
const SURFACE_TYPE: i32 = 0x3033;
const PBUFFER_BIT: i32 = 0x1;
const WINDOW_BIT: i32 = 0x4;
const RENDERABLE_TYPE: i32 = 0x3040;
const OPENGL_BIT: i32 = 0x8;
const OPENGL_ES3_BIT: i32 = 0x40;
const ALPHA_SIZE: i32 = 0x3021;
const BLUE_SIZE: i32 = 0x3022;
const GREEN_SIZE: i32 = 0x3023;
const RED_SIZE: i32 = 0x3024;
const NATIVE_VISUAL_ID: i32 = 0x302E;
const VENDOR: i32 = 0x3053;
const EXTENSIONS: i32 = 0x3055;
const HEIGHT: i32 = 0x3056;
const WIDTH: i32 = 0x3057;
const DRAW: i32 = 0x3059;
const READ: i32 = 0x305A;
const OPENGL_ES_API: u32 = 0x30A0;
const OPENGL_API: u32 = 0x30A2;
const CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const CONTEXT_PROFILE_MASK: i32 = 0x30FD;
const CORE_PROFILE_BIT: i32 = 0x1;
const BUFFER_AGE: i32 = 0x313D;
const CONTEXT_LOST: i32 = 0x300E;
const PLATFORM_WAYLAND: u32 = 0x31D8;
const PLATFORM_X11: u32 = 0x31D5;
const PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;

/// Whose display the context is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Wayland,
    X11,
    Surfaceless,
}

/// A window surface or a pbuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface(Raw);

/// A rectangle in GL's rows, which count from the bottom: x, y, width, height.
pub type GlRect = [i32; 4];

type Rects = unsafe extern "C" fn(Raw, Raw, *const i32, i32) -> u32;

/// The display, its config and the one context.
pub struct Context {
    e: &'static Egl,
    display: Raw,
    config: Raw,
    context: Raw,
    gles: bool,
    platform: Platform,
    surfaceless_ctx: bool,
    visual: i32,
    buffer_age: bool,
    set_damage_region: Option<Rects>,
    swap_with_damage: Option<Rects>,
}

fn choose(e: &Egl, display: Raw, gles: bool, need_window: bool) -> Option<(Raw, i32)> {
    let attrs = [SURFACE_TYPE, if need_window { WINDOW_BIT } else { PBUFFER_BIT }, RENDERABLE_TYPE, if gles { OPENGL_ES3_BIT } else { OPENGL_BIT }, RED_SIZE, 8, GREEN_SIZE, 8, BLUE_SIZE, 8, ALPHA_SIZE, 8, NONE];
    let mut n = 0;
    let mut cfg = [null_mut(); 64];
    // SAFETY: a list ending in EGL_NONE; 64 configs to write and their count.
    if unsafe { (e.eglChooseConfig)(display, attrs.as_ptr(), cfg.as_mut_ptr(), 64, &mut n) } == 0 || n < 1 {
        return None;
    }
    let attr = |c: Raw, a: i32| {
        let mut v = 0;
        // SAFETY: one value of ours to write.
        unsafe { (e.eglGetConfigAttrib)(display, c, a, &mut v) };
        v
    };
    // The first with an exact 8888 layout: eglChooseConfig sorts by "at least", and a
    // 10-bit config would come first on a wide-gamut display.
    let found = cfg[..n.min(64) as usize].iter().copied().find(|&c| [RED_SIZE, GREEN_SIZE, BLUE_SIZE, ALPHA_SIZE].iter().all(|&a| attr(c, a) == 8)).unwrap_or(cfg[0]);
    Some((found, attr(found, NATIVE_VISUAL_ID)))
}

fn extensions(e: &Egl, display: Raw) -> Vec<u8> {
    // SAFETY: the display's own NUL-terminated list, EGL's for its life; or null.
    let p = unsafe { (e.eglQueryString)(display, EXTENSIONS) };
    // SAFETY: as above.
    if p.is_null() { Vec::new() } else { unsafe { CStr::from_ptr(p) }.to_bytes().to_vec() }
}

impl Context {
    /// `native_display` is the wl_display* or the X11 Display*; null for Surfaceless.
    /// Err says which step failed.
    ///
    /// # Safety
    /// `native_display` is a live connection of the platform named (or null where that is
    /// allowed), which outlives the context.
    pub unsafe fn create(platform: Platform, native_display: *mut c_void) -> Result<Context, String> {
        let e = Egl::get().ok_or("no EGL")?;
        let plat = match platform {
            Platform::Wayland => PLATFORM_WAYLAND,
            Platform::X11 => PLATFORM_X11,
            Platform::Surfaceless => PLATFORM_SURFACELESS_MESA,
        };
        let mut display: Raw = null_mut();
        // The platform display (EGL 1.5, or the EXT entry point), so Mesa knows what kind
        // of connection it is and does not guess from the pointer.
        if let Some(f) = e.eglGetPlatformDisplay {
            // SAFETY: the caller's connection, of that platform.
            display = unsafe { f(plat, native_display, null()) };
        }
        if display.is_null() {
            // SAFETY: a NUL-terminated name.
            let p = unsafe { (e.eglGetProcAddress)(c"eglGetPlatformDisplayEXT".as_ptr()) };
            if !p.is_null() {
                // SAFETY: the extension's entry point of that name.
                let f = unsafe { core::mem::transmute::<*const c_void, unsafe extern "C" fn(u32, Raw, *const i32) -> Raw>(p) };
                // SAFETY: as above.
                display = unsafe { f(plat, native_display, null()) };
            }
        }
        if display.is_null() && platform != Platform::Surfaceless {
            // SAFETY: the caller's connection.
            display = unsafe { (e.eglGetDisplay)(native_display) };
        }
        let error = || {
            // SAFETY: no arguments.
            unsafe { (e.eglGetError)() }
        };
        if display.is_null() {
            return Err(format!("EGL: no display (error 0x{:x})", error()));
        }
        let (mut major, mut minor) = (0, 0);
        // SAFETY: a display of EGL's and two values to write.
        if unsafe { (e.eglInitialize)(display, &mut major, &mut minor) } == 0 {
            return Err(format!("EGL: eglInitialize failed (error 0x{:x})", error()));
        }
        let ext = extensions(e, display);
        let has = |n: &str| ext.split(|b| *b == b' ').any(|x| x == n.as_bytes());
        let need_window = platform != Platform::Surfaceless;
        let mut me = Context { e, display, config: null_mut(), context: null_mut(), gles: false, platform, surfaceless_ctx: has("EGL_KHR_surfaceless_context"), visual: 0, buffer_age: false, set_damage_region: None, swap_with_damage: None };
        // Desktop OpenGL 3.3 core first.
        for gles in [false, true] {
            // SAFETY: an API of EGL's.
            if unsafe { (e.eglBindAPI)(if gles { OPENGL_ES_API } else { OPENGL_API }) } == 0 {
                continue;
            }
            let Some((config, visual)) = choose(e, display, gles, need_window) else { continue };
            let desktop = [CONTEXT_MAJOR_VERSION, 3, CONTEXT_MINOR_VERSION, 3, CONTEXT_PROFILE_MASK, CORE_PROFILE_BIT, NONE];
            let es3 = [CONTEXT_MAJOR_VERSION, 3, NONE];
            // SAFETY: a list ending in EGL_NONE.
            let c = unsafe { (e.eglCreateContext)(display, config, null_mut(), if gles { es3.as_ptr() } else { desktop.as_ptr() }) };
            if !c.is_null() {
                (me.config, me.context, me.gles, me.visual) = (config, c, gles, visual);
                break;
            }
        }
        if me.context.is_null() {
            return Err(format!("EGL: no OpenGL 3.3 or OpenGL ES 3 context (error 0x{:x})", error()));
        }
        let rects = |name: &CStr| {
            // SAFETY: a NUL-terminated name.
            let p = unsafe { (e.eglGetProcAddress)(name.as_ptr()) };
            // SAFETY: the three damage entry points share this signature.
            (!p.is_null()).then(|| unsafe { core::mem::transmute::<*const c_void, Rects>(p) })
        };
        let partial = has("EGL_KHR_partial_update");
        me.buffer_age = partial || has("EGL_EXT_buffer_age");
        if partial {
            me.set_damage_region = rects(c"eglSetDamageRegionKHR");
        }
        me.swap_with_damage = if has("EGL_KHR_swap_buffers_with_damage") {
            rects(c"eglSwapBuffersWithDamageKHR")
        } else if has("EGL_EXT_swap_buffers_with_damage") {
            rects(c"eglSwapBuffersWithDamageEXT")
        } else {
            None
        };
        Ok(me)
    }

    /// A new context in place of one that was lost (EGL_CONTEXT_LOST), on the same display
    /// and config: the window surfaces made on them stay good. Nothing is current
    /// afterwards. False when none could be made.
    pub fn renew(&mut self) -> bool {
        let e = self.e;
        let desktop = [CONTEXT_MAJOR_VERSION, 3, CONTEXT_MINOR_VERSION, 3, CONTEXT_PROFILE_MASK, CORE_PROFILE_BIT, NONE];
        let es3 = [CONTEXT_MAJOR_VERSION, 3, NONE];
        // SAFETY: handles of this display's; the old context is not used again, and the
        // list ends in EGL_NONE.
        unsafe {
            (e.eglMakeCurrent)(self.display, null_mut(), null_mut(), null_mut());
            if !self.context.is_null() {
                (e.eglDestroyContext)(self.display, self.context);
            }
            self.context = null_mut();
            if (e.eglBindAPI)(if self.gles { OPENGL_ES_API } else { OPENGL_API }) == 0 {
                return false;
            }
            self.context = (e.eglCreateContext)(self.display, self.config, null_mut(), if self.gles { es3.as_ptr() } else { desktop.as_ptr() });
        }
        !self.context.is_null()
    }

    /// "EGL 1.5 (Mesa Project), OpenGL 3.3 core": for the log.
    pub fn describe(&self) -> String {
        // SAFETY: the display's own string, or null.
        let p = unsafe { (self.e.eglQueryString)(self.display, VENDOR) };
        // SAFETY: as above.
        let vendor = if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
        format!("EGL ({vendor}), {} context", if self.gles { "OpenGL ES 3" } else { "OpenGL 3.3 core" })
    }

    pub fn gles(&self) -> bool {
        self.gles
    }

    /// EGL_NATIVE_VISUAL_ID of the config: the X11 window needs it.
    pub fn native_visual(&self) -> u32 {
        self.visual as u32
    }

    /// A surface on a wl_egl_window* (Wayland) or an X11 Window (`native` is the XID).
    ///
    /// # Safety
    /// `native` names a live window of the context's platform, which outlives the surface.
    pub unsafe fn window_surface(&self, native: usize) -> Option<Surface> {
        let mut s: Raw = null_mut();
        if let Some(f) = self.e.eglCreatePlatformWindowSurface {
            // X11's platform entry point takes the Window by address, Wayland's the
            // wl_egl_window* itself.
            let mut xid = native as core::ffi::c_ulong;
            let arg = if self.platform == Platform::X11 { (&raw mut xid).cast::<c_void>() } else { native as Raw };
            // SAFETY: the caller's window.
            s = unsafe { f(self.display, self.config, arg, null()) };
        }
        if s.is_null() {
            // SAFETY: the caller's window.
            s = unsafe { (self.e.eglCreateWindowSurface)(self.display, self.config, native, null()) };
        }
        (!s.is_null()).then_some(Surface(s))
    }

    /// A surface with no window, where the config allows one.
    pub fn pbuffer(&self, w: i32, h: i32) -> Option<Surface> {
        let attrs = [WIDTH, w, HEIGHT, h, NONE];
        // SAFETY: a list ending in EGL_NONE.
        let s = unsafe { (self.e.eglCreatePbufferSurface)(self.display, self.config, attrs.as_ptr()) };
        (!s.is_null()).then_some(Surface(s))
    }

    /// Unbound only when it is the one bound: a popup's surface going in the middle of
    /// the main window's frame must leave the main one current.
    pub fn destroy_surface(&self, s: Surface) {
        // SAFETY: handles of this display's; EGL checks them.
        unsafe {
            if (self.e.eglGetCurrentSurface)(DRAW) == s.0 || (self.e.eglGetCurrentSurface)(READ) == s.0 {
                (self.e.eglMakeCurrent)(self.display, null_mut(), null_mut(), null_mut());
            }
            (self.e.eglDestroySurface)(self.display, s.0);
        }
    }

    /// The context made current on `s`, or on no surface at all (None: only where the
    /// display has EGL_KHR_surfaceless_context).
    pub fn make_current(&self, s: Option<Surface>) -> bool {
        if s.is_none() && !self.surfaceless_ctx {
            return false;
        }
        let s = s.map_or(null_mut(), |s| s.0);
        // SAFETY: handles of this display's.
        unsafe { (self.e.eglMakeCurrent)(self.display, s, s, self.context) != 0 }
    }

    /// The current context's GL. Call after [`Context::make_current`].
    pub fn load_gl(&self) -> Result<crate::gl::Gl, &'static str> {
        // SAFETY: the context is current on this thread (the caller's contract above is
        // checked by GL itself: a load with none current answers no functions), and
        // eglGetProcAddress answers its functions (EGL_KHR_get_all_proc_addresses, which
        // Mesa and the proprietary drivers have).
        unsafe { crate::gl::Gl::load(&mut |name| (self.e.eglGetProcAddress)(name.as_ptr())) }
    }

    /// Presents. False when the context was lost: the host rebuilds.
    pub fn swap(&self, s: Surface) -> bool {
        // SAFETY: handles of this display's.
        unsafe { (self.e.eglSwapBuffers)(self.display, s.0) != 0 || (self.e.eglGetError)() != CONTEXT_LOST }
    }

    /// How many frames ago the buffer about to be drawn was drawn; 0: unknown.
    pub fn buffer_age(&self, s: Surface) -> i32 {
        if !self.buffer_age {
            return 0;
        }
        let mut age = 0;
        // SAFETY: one value of ours to write.
        if unsafe { (self.e.eglQuerySurface)(self.display, s.0, BUFFER_AGE, &mut age) } == 0 {
            return 0;
        }
        age.max(0)
    }

    /// KHR_partial_update: what this frame may change, before anything is drawn.
    pub fn set_damage(&self, s: Surface, r: GlRect) {
        if let Some(f) = self.set_damage_region {
            // SAFETY: one rectangle of four values.
            unsafe { f(self.display, s.0, r.as_ptr(), 1) };
        }
    }

    /// Presents saying only `r` changed; a plain swap without the extension.
    pub fn swap_with_damage(&self, s: Surface, r: GlRect) -> bool {
        match self.swap_with_damage {
            // SAFETY: one rectangle of four values; handles of this display's.
            Some(f) => unsafe { f(self.display, s.0, r.as_ptr(), 1) != 0 || (self.e.eglGetError)() != CONTEXT_LOST },
            None => self.swap(s),
        }
    }

    pub fn swap_interval(&self, n: i32) {
        // SAFETY: the display.
        unsafe { (self.e.eglSwapInterval)(self.display, n) };
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: this value's own display and context.
        unsafe {
            (self.e.eglMakeCurrent)(self.display, null_mut(), null_mut(), null_mut());
            if !self.context.is_null() {
                (self.e.eglDestroyContext)(self.display, self.context);
            }
            (self.e.eglTerminate)(self.display);
        }
    }
}
