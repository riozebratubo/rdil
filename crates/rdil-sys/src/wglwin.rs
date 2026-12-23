//! OpenGL in a window of the host's (DIL's dil_desktop_win32.cpp create_gl /
//! set_gl_pixel_format and dil_win32_surface.cpp's OpenGL path): the main window's
//! context, and the DCs of other windows drawn with the same context.

use crate::win::Hwnd;
use crate::win32::{GetProcAddress, HMODULE, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};

type RawHwnd = *mut c_void;
type Hdc = *mut c_void;
type Hglrc = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct PixelFormatDescriptor {
    size: u16,
    version: u16,
    flags: u32,
    pixel_type: u8,
    color_bits: u8,
    red_bits: u8,
    red_shift: u8,
    green_bits: u8,
    green_shift: u8,
    blue_bits: u8,
    blue_shift: u8,
    alpha_bits: u8,
    alpha_shift: u8,
    accum_bits: u8,
    accum_red_bits: u8,
    accum_green_bits: u8,
    accum_blue_bits: u8,
    accum_alpha_bits: u8,
    depth_bits: u8,
    stencil_bits: u8,
    aux_buffers: u8,
    layer_type: u8,
    reserved: u8,
    layer_mask: u32,
    visible_mask: u32,
    damage_mask: u32,
}

const PFD_DOUBLEBUFFER: u32 = 0x0000_0001;
const PFD_DRAW_TO_WINDOW: u32 = 0x0000_0004;
const PFD_SUPPORT_OPENGL: u32 = 0x0000_0020;

#[repr(C)]
struct BlurBehind {
    flags: u32,
    enable: i32,
    region: *mut c_void,
    transition_on_maximized: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(h: RawHwnd) -> Hdc;
    fn ReleaseDC(h: RawHwnd, dc: Hdc) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn ChoosePixelFormat(dc: Hdc, pfd: *const PixelFormatDescriptor) -> i32;
    fn SetPixelFormat(dc: Hdc, format: i32, pfd: *const PixelFormatDescriptor) -> i32;
    fn SwapBuffers(dc: Hdc) -> i32;
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> *mut c_void;
    fn DeleteObject(o: *mut c_void) -> i32;
}

#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglCreateContext(dc: Hdc) -> Hglrc;
    fn wglDeleteContext(rc: Hglrc) -> i32;
    fn wglMakeCurrent(dc: Hdc, rc: Hglrc) -> i32;
    fn wglGetProcAddress(name: *const c_char) -> *const c_void;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmEnableBlurBehindWindow(h: RawHwnd, bb: *const BlurBehind) -> i32;
}

/// 32-bit RGBA with 8 bits of alpha, double buffered: one format for every window the
/// context draws into (a see-through popup's corners are its alpha).
fn set_format(dc: Hdc) -> bool {
    let pfd = PixelFormatDescriptor { size: core::mem::size_of::<PixelFormatDescriptor>() as u16, version: 1, flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER, color_bits: 32, alpha_bits: 8, ..PixelFormatDescriptor::default() };
    // SAFETY: a live DC and a descriptor of its own size.
    unsafe {
        let pf = ChoosePixelFormat(dc, &pfd);
        pf != 0 && SetPixelFormat(dc, pf, &pfd) != 0
    }
}

/// A window's DC with the context's pixel format, released when dropped.
pub struct WindowDc {
    hwnd: RawHwnd,
    dc: Hdc,
}

impl WindowDc {
    /// None when the window has no DC or refuses the format.
    pub fn new(h: Hwnd) -> Option<WindowDc> {
        let hwnd = h.0 as RawHwnd;
        // SAFETY: the window's own DC, released in Drop.
        let dc = unsafe { GetDC(hwnd) };
        if dc.is_null() {
            return None;
        }
        let d = WindowDc { hwnd, dc };
        set_format(dc).then_some(d)
    }

    /// Shows the back buffer.
    pub fn swap(&self) -> bool {
        // SAFETY: the DC this holds.
        unsafe { SwapBuffers(self.dc) != 0 }
    }
}

impl Drop for WindowDc {
    fn drop(&mut self) {
        // SAFETY: released once, by the window that gave it.
        unsafe { ReleaseDC(self.hwnd, self.dc) };
    }
}

/// The main window's context, shared by every window's DC.
pub struct WindowContext {
    rc: Hglrc,
    opengl32: HMODULE,
}

impl WindowContext {
    /// A context for `dc`'s window, made current. None when there is no OpenGL.
    pub fn new(dc: &WindowDc) -> Option<WindowContext> {
        // SAFETY: the DC carries the format; the context is deleted in Drop.
        unsafe {
            let rc = wglCreateContext(dc.dc);
            if rc.is_null() {
                return None;
            }
            if wglMakeCurrent(dc.dc, rc) == 0 {
                wglDeleteContext(rc);
                return None;
            }
            let name: Vec<u16> = "opengl32.dll\0".encode_utf16().collect();
            let opengl32 = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            Some(WindowContext { rc, opengl32 })
        }
    }

    /// The context made current on `dc`'s window.
    pub fn make_current(&self, dc: &WindowDc) -> bool {
        // SAFETY: a DC with the context's format, and the context.
        unsafe { wglMakeCurrent(dc.dc, self.rc) != 0 }
    }

    /// The context's GL: good while the context is current on this thread.
    pub fn load_gl(&self) -> Result<crate::gl::Gl, &'static str> {
        // SAFETY: the context is current (new() made it so) and get_proc answers with its
        // functions.
        unsafe { crate::gl::Gl::load(&mut |name| self.get_proc(name)) }
    }

    pub fn get_proc(&self, name: &CStr) -> *const c_void {
        // SAFETY: a NUL-terminated name; both lookups answer a function or nothing.
        unsafe {
            let p = wglGetProcAddress(name.as_ptr());
            if matches!(p as isize, -1..=3) {
                if self.opengl32.is_null() {
                    return null();
                }
                return GetProcAddress(self.opengl32, name.as_ptr()) as *const c_void;
            }
            p
        }
    }

    /// wglSwapIntervalEXT, where the driver has it.
    pub fn set_vsync(&self, on: bool) {
        self.set_swap_interval(u32::from(on));
    }

    /// How many refreshes a swap of the current window waits for (0: none).
    pub fn set_swap_interval(&self, refreshes: u32) {
        type F = unsafe extern "system" fn(i32) -> i32;
        let p = self.get_proc(c"wglSwapIntervalEXT");
        if p.is_null() {
            return;
        }
        // SAFETY: wglSwapIntervalEXT's signature.
        unsafe { core::mem::transmute::<*const c_void, F>(p)(refreshes as i32) };
    }
}

impl Drop for WindowContext {
    fn drop(&mut self) {
        // SAFETY: let go once.
        unsafe {
            wglMakeCurrent(null_mut(), null_mut());
            wglDeleteContext(self.rc);
        }
    }
}

/// An OpenGL window whose framebuffer's alpha DWM honours: blur behind it, over a region
/// with nothing in it, so nothing is blurred and only the alpha stays.
pub fn see_through(h: Hwnd) -> bool {
    // SAFETY: an empty region made and deleted here; a struct of the shape DWM reads.
    unsafe {
        let none = CreateRectRgn(0, 0, -1, -1);
        let bb = BlurBehind { flags: 0x1 | 0x2, enable: 1, region: none, transition_on_maximized: 0 };
        let hr = DwmEnableBlurBehindWindow(h.0 as RawHwnd, &bb);
        DeleteObject(none);
        hr >= 0
    }
}
