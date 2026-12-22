//! Video pictures from MediaCodec to GL (D92 stage 4; DIL's dil_video_mediacodec.cpp): an
//! AImageReader whose window a decoder renders into, its images' AHardwareBuffers imported as
//! EGL images and bound to a GL_TEXTURE_EXTERNAL_OES texture. The reader's calls are API 26
//! (rdil's floor is 24): looked up at run time, and [`ImageReader::new`] is None before.

use core::ffi::{CStr, c_void};
use core::ptr::null_mut;

type AImageReader = c_void;
type AImage = c_void;
type ANativeWindow = c_void;
type AHardwareBuffer = c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct ACropRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

const RTLD_NOW: i32 = 2;
/// AIMAGE_FORMAT_PRIVATE: the decoder's own layout
const FORMAT_PRIVATE: i32 = 0x22;
const USAGE_GPU_SAMPLED_IMAGE: u64 = 1 << 8;
const MAX_IMAGES: i32 = 4;

const EGL_NATIVE_BUFFER_ANDROID: u32 = 0x3140;
const EGL_IMAGE_PRESERVED_KHR: i32 = 0x30D2;
const EGL_TRUE: i32 = 1;
const EGL_NONE: i32 = 0x3038;
const GL_TEXTURE_EXTERNAL_OES: u32 = 0x8D65;

unsafe extern "C" {
    fn dlopen(name: *const core::ffi::c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const core::ffi::c_char) -> *mut c_void;
}

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetProcAddress(name: *const core::ffi::c_char) -> *const c_void;
    fn eglGetCurrentDisplay() -> *mut c_void;
}

struct Api {
    new_with_usage: unsafe extern "C" fn(i32, i32, i32, u64, i32, *mut *mut AImageReader) -> i32,
    delete: unsafe extern "C" fn(*mut AImageReader),
    get_window: unsafe extern "C" fn(*mut AImageReader, *mut *mut ANativeWindow) -> i32,
    acquire_latest: unsafe extern "C" fn(*mut AImageReader, *mut *mut AImage) -> i32,
    image_delete: unsafe extern "C" fn(*mut AImage),
    hardware_buffer: unsafe extern "C" fn(*const AImage, *mut *mut AHardwareBuffer) -> i32,
    crop_rect: unsafe extern "C" fn(*const AImage, *mut ACropRect) -> i32,
    width: unsafe extern "C" fn(*const AImage, *mut i32) -> i32,
    height: unsafe extern "C" fn(*const AImage, *mut i32) -> i32,
    client_buffer: unsafe extern "C" fn(*const AHardwareBuffer) -> *mut c_void,
    create_image: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut c_void, *const i32) -> *mut c_void,
    destroy_image: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32,
    image_target: unsafe extern "C" fn(u32, *mut c_void),
}

// SAFETY: function pointers into the system's libraries, which any thread may call.
unsafe impl Send for Api {}
// SAFETY: as above.
unsafe impl Sync for Api {}

fn api() -> Option<&'static Api> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: the NDK's media library, loaded once and kept; each symbol is cast to the
        // signature its header gives it.
        unsafe {
            let lib = dlopen(c"libmediandk.so".as_ptr(), RTLD_NOW);
            if lib.is_null() {
                return None;
            }
            let sym = |n: &CStr| {
                let p = dlsym(lib, n.as_ptr());
                (!p.is_null()).then_some(p)
            };
            let egl = |n: &CStr| {
                let p = eglGetProcAddress(n.as_ptr());
                (!p.is_null()).then_some(p as *mut c_void)
            };
            Some(Api {
                new_with_usage: core::mem::transmute(sym(c"AImageReader_newWithUsage")?),
                delete: core::mem::transmute(sym(c"AImageReader_delete")?),
                get_window: core::mem::transmute(sym(c"AImageReader_getWindow")?),
                acquire_latest: core::mem::transmute(sym(c"AImageReader_acquireLatestImage")?),
                image_delete: core::mem::transmute(sym(c"AImage_delete")?),
                hardware_buffer: core::mem::transmute(sym(c"AImage_getHardwareBuffer")?),
                crop_rect: core::mem::transmute(sym(c"AImage_getCropRect")?),
                width: core::mem::transmute(sym(c"AImage_getWidth")?),
                height: core::mem::transmute(sym(c"AImage_getHeight")?),
                client_buffer: core::mem::transmute(egl(c"eglGetNativeClientBufferANDROID")?),
                create_image: core::mem::transmute(egl(c"eglCreateImageKHR")?),
                destroy_image: core::mem::transmute(egl(c"eglDestroyImageKHR")?),
                image_target: core::mem::transmute(egl(c"glEGLImageTargetTexture2DOES")?),
            })
        }
    })
    .as_ref()
}

/// A reader a decoder renders into: its window is the decoder's output.
pub struct ImageReader {
    raw: *mut AImageReader,
    window: *mut ANativeWindow,
}

// SAFETY: an AImageReader may be used from any thread; it is used by one at a time here
// (the frame thread), and made on another (the device's maker).
unsafe impl Send for ImageReader {}

impl ImageReader {
    /// One for GL sampling; None before Android 8 or when refused.
    pub fn new() -> Option<ImageReader> {
        let a = api()?;
        let mut raw = null_mut();
        let mut window = null_mut();
        // SAFETY: the reader's calls with out-pointers to locals; the size is a hint (the
        // decoder's buffers have their own).
        unsafe {
            if (a.new_with_usage)(16, 16, FORMAT_PRIVATE, USAGE_GPU_SAMPLED_IMAGE, MAX_IMAGES, &mut raw) != 0 || raw.is_null() {
                return None;
            }
            if (a.get_window)(raw, &mut window) != 0 || window.is_null() {
                (a.delete)(raw);
                return None;
            }
        }
        Some(ImageReader { raw, window })
    }

    /// The ANativeWindow* the decoder renders into: the reader's for as long as it lives.
    pub fn window(&self) -> *mut c_void {
        self.window
    }

    /// The latest image, waiting up to `ms` for one.
    pub fn latest(&self, ms: u64) -> Option<Image> {
        let a = api()?;
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            let mut img = null_mut();
            // SAFETY: a live reader; the image is the caller's to delete (Image's Drop).
            if unsafe { (a.acquire_latest)(self.raw, &mut img) } == 0 && !img.is_null() {
                return Some(Image(img));
            }
            if std::time::Instant::now() >= until {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

impl Drop for ImageReader {
    fn drop(&mut self) {
        if let Some(a) = api() {
            // SAFETY: the reader made in new(), once; its window goes with it.
            unsafe { (a.delete)(self.raw) };
        }
    }
}

/// One picture of the reader's, given back when it goes.
pub struct Image(*mut AImage);

// SAFETY: an AImage moves between threads whole; one owner.
unsafe impl Send for Image {}

impl Image {
    /// (width, height) of its buffer, and the picture's part of it: x0, y0, x1, y1 in [0, 1].
    pub fn size_and_crop(&self) -> ((i32, i32), [f32; 4]) {
        let Some(a) = api() else { return ((0, 0), [0.0, 0.0, 1.0, 1.0]) };
        let (mut w, mut h, mut c) = (0, 0, ACropRect::default());
        // SAFETY: a live image; out-pointers to locals.
        unsafe {
            (a.width)(self.0, &mut w);
            (a.height)(self.0, &mut h);
            (a.crop_rect)(self.0, &mut c);
        }
        let crop = if c.right > c.left && c.bottom > c.top && w > 0 && h > 0 { [c.left as f32 / w as f32, c.top as f32 / h as f32, c.right as f32 / w as f32, c.bottom as f32 / h as f32] } else { [0.0, 0.0, 1.0, 1.0] };
        ((w, h), crop)
    }

    /// Its buffer as an EGL image of the current display: bound to an external texture by
    /// [`ExternalImage::bind`]. None when it cannot be.
    pub fn import(&self) -> Option<ExternalImage> {
        let a = api()?;
        let mut hb = null_mut();
        // SAFETY: a live image and the current display; the attributes end with EGL_NONE.
        unsafe {
            if (a.hardware_buffer)(self.0, &mut hb) != 0 || hb.is_null() {
                return None;
            }
            let dpy = eglGetCurrentDisplay();
            let attrs = [EGL_IMAGE_PRESERVED_KHR, EGL_TRUE, EGL_NONE];
            let img = (a.create_image)(dpy, null_mut(), EGL_NATIVE_BUFFER_ANDROID, (a.client_buffer)(hb), attrs.as_ptr());
            (!img.is_null()).then_some(ExternalImage { dpy, img })
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        if let Some(a) = api() {
            // SAFETY: the image acquired in latest(), once.
            unsafe { (a.image_delete)(self.0) };
        }
    }
}

/// An EGL image over a picture's buffer; destroyed when it goes (a texture it was bound to
/// keeps what it was given).
pub struct ExternalImage {
    dpy: *mut c_void,
    img: *mut c_void,
}

impl ExternalImage {
    /// Onto the GL_TEXTURE_EXTERNAL_OES texture bound now, in the current context.
    pub fn bind(&self) {
        if let Some(a) = api() {
            // SAFETY: a live image of the current display.
            unsafe { (a.image_target)(GL_TEXTURE_EXTERNAL_OES, self.img) };
        }
    }
}

impl Drop for ExternalImage {
    fn drop(&mut self) {
        if let Some(a) = api() {
            // SAFETY: the image made in import(), once.
            unsafe { (a.destroy_image)(self.dpy, self.img) };
        }
    }
}
