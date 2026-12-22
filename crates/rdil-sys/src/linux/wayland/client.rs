//! The Wayland helper libraries (DIL's dil_dl_libs.h): libwayland-egl's window,
//! libwayland-cursor's themes and libdecor's window frames, each over the connection's
//! ids.

use super::{Connection, Id, WL_BUFFER, WL_SEAT, WL_SURFACE, XDG_SURFACE, XDG_TOPLEVEL};
use crate::linux::dl::library;
use crate::linux::egl;
use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr::null_mut;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::CString;

type Raw = *mut c_void;

// ---- the window EGL draws into ------------------------------------------------------------

library! {
    struct WaylandEgl = ["libwayland-egl.so.1"] {
        fn wl_egl_window_create(Raw, c_int, c_int) -> Raw;
        fn wl_egl_window_destroy(Raw);
        fn wl_egl_window_resize(Raw, c_int, c_int, c_int, c_int);
    }
}

/// A wl_surface's wl_egl_window and the EGL surface on it.
#[derive(Debug)]
pub struct EglWindow {
    lib: usize,
    window: Raw,
    surface: egl::Surface,
}

impl EglWindow {
    /// For `surface`, `w` x `h` px, drawn by `ctx` (a Wayland context of this
    /// connection). [`EglWindow::destroy`] before the wl_surface goes.
    pub fn new(conn: &Connection, ctx: &egl::Context, surface: Id, w: i32, h: i32) -> Option<EglWindow> {
        let lib = WaylandEgl::get()?;
        let s = conn.raw(surface);
        if s.is_null() {
            return None;
        }
        // SAFETY: a live wl_surface proxy.
        let window = unsafe { (lib.wl_egl_window_create)(s, w.max(1), h.max(1)) };
        if window.is_null() {
            return None;
        }
        // SAFETY: a live wl_egl_window, destroyed after the EGL surface (destroy()).
        let Some(es) = (unsafe { ctx.window_surface(window.addr()) }) else {
            // SAFETY: the window just made, used by nothing.
            unsafe { (lib.wl_egl_window_destroy)(window) };
            return None;
        };
        Some(EglWindow { lib: core::ptr::from_ref(lib).addr(), window, surface: es })
    }

    pub fn surface(&self) -> egl::Surface {
        self.surface
    }

    pub fn resize(&self, w: i32, h: i32) {
        if let Some(lib) = WaylandEgl::get() {
            // SAFETY: a live wl_egl_window.
            unsafe { (lib.wl_egl_window_resize)(self.window, w.max(1), h.max(1), 0, 0) };
        }
    }

    pub fn destroy(self, ctx: &egl::Context) {
        ctx.destroy_surface(self.surface);
        if let Some(lib) = WaylandEgl::get() {
            debug_assert_eq!(core::ptr::from_ref(lib).addr(), self.lib);
            // SAFETY: this value's own window, its EGL surface gone.
            unsafe { (lib.wl_egl_window_destroy)(self.window) };
        }
    }
}

// ---- cursor themes -------------------------------------------------------------------------

library! {
    struct WaylandCursor = ["libwayland-cursor.so.0"] {
        fn wl_cursor_theme_load(*const c_char, c_int, Raw) -> Raw;
        fn wl_cursor_theme_destroy(Raw);
        fn wl_cursor_theme_get_cursor(Raw, *const c_char) -> *const RawCursor;
        fn wl_cursor_image_get_buffer(*const RawCursorImage) -> Raw;
    }
}

#[repr(C)]
struct RawCursor {
    image_count: u32,
    images: *const *const RawCursorImage,
    name: *const c_char,
}

#[repr(C)]
struct RawCursorImage {
    width: u32,
    height: u32,
    hotspot_x: u32,
    hotspot_y: u32,
    delay: u32,
}

/// A cursor's first picture: a wl_buffer of the theme's, and where it points.
#[derive(Clone, Copy, Debug)]
pub struct CursorImage {
    pub buffer: Id,
    pub width: i32,
    pub height: i32,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
}

#[derive(Debug)]
pub struct CursorTheme {
    theme: Raw,
    buffers: RefCell<Vec<Id>>,
}

impl CursorTheme {
    /// The theme `name` (None: the default) with `size` px cursors, in `shm`'s buffers.
    pub fn load(conn: &Connection, name: Option<&str>, size: i32, shm: Id) -> Option<CursorTheme> {
        let lib = WaylandCursor::get()?;
        let name = name.filter(|n| !n.is_empty()).and_then(|n| CString::new(n).ok());
        let shm = conn.raw(shm);
        if shm.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated name or null, and the live wl_shm.
        let theme = unsafe { (lib.wl_cursor_theme_load)(name.as_ref().map_or(core::ptr::null(), |n| n.as_ptr()), size, shm) };
        (!theme.is_null()).then_some(CursorTheme { theme, buffers: RefCell::new(Vec::new()) })
    }

    pub fn image(&self, conn: &Connection, name: &str) -> Option<CursorImage> {
        let lib = WaylandCursor::get()?;
        let name = CString::new(name).ok()?;
        // SAFETY: the live theme and a NUL-terminated name; the answer and its images
        // are the theme's own, for its life.
        unsafe {
            let c = (lib.wl_cursor_theme_get_cursor)(self.theme, name.as_ptr());
            if c.is_null() || (*c).image_count < 1 {
                return None;
            }
            let img = *(*c).images;
            let buffer = (lib.wl_cursor_image_get_buffer)(img);
            let id = conn.adopt(buffer, &WL_BUFFER);
            if id.is_none() {
                return None;
            }
            self.buffers.borrow_mut().push(id);
            Some(CursorImage { buffer: id, width: (*img).width as i32, height: (*img).height as i32, hotspot_x: (*img).hotspot_x as i32, hotspot_y: (*img).hotspot_y as i32 })
        }
    }

    pub fn destroy(self, conn: &Connection) {
        for id in self.buffers.borrow().iter() {
            conn.forget(*id);
        }
        if let Some(lib) = WaylandCursor::get() {
            // SAFETY: this value's own theme; its buffers' ids are forgotten.
            unsafe { (lib.wl_cursor_theme_destroy)(self.theme) };
        }
    }
}

// ---- libdecor ------------------------------------------------------------------------------

#[repr(C)]
struct DecorInterface {
    error: unsafe extern "C" fn(Raw, c_int, *const c_char),
    reserved: [usize; 10],
}

#[repr(C)]
struct FrameInterface {
    configure: unsafe extern "C" fn(Raw, Raw, Raw),
    close: unsafe extern "C" fn(Raw, Raw),
    commit: unsafe extern "C" fn(Raw, Raw),
    dismiss_popup: unsafe extern "C" fn(Raw, *const c_char, Raw),
    bounds: unsafe extern "C" fn(Raw, c_int, c_int, Raw),
    reserved: [usize; 9],
}

library! {
    struct Libdecor = ["libdecor-0.so.0"] {
        fn libdecor_new(Raw, *const DecorInterface) -> Raw;
        fn libdecor_unref(Raw);
        fn libdecor_get_fd(Raw) -> c_int;
        fn libdecor_dispatch(Raw, c_int) -> c_int;
        fn libdecor_decorate(Raw, Raw, *const FrameInterface, Raw) -> Raw;
        fn libdecor_frame_unref(Raw);
        fn libdecor_frame_set_title(Raw, *const c_char);
        fn libdecor_frame_set_app_id(Raw, *const c_char);
        fn libdecor_frame_set_min_content_size(Raw, c_int, c_int);
        fn libdecor_frame_set_max_content_size(Raw, c_int, c_int);
        fn libdecor_frame_map(Raw);
        fn libdecor_frame_commit(Raw, Raw, Raw);
        fn libdecor_frame_set_maximized(Raw);
        fn libdecor_frame_unset_maximized(Raw);
        fn libdecor_frame_set_fullscreen(Raw, Raw);
        fn libdecor_frame_unset_fullscreen(Raw);
        fn libdecor_frame_set_minimized(Raw);
        fn libdecor_frame_set_parent(Raw, Raw);
        fn libdecor_frame_show_window_menu(Raw, Raw, u32, c_int, c_int);
        fn libdecor_frame_get_xdg_toplevel(Raw) -> Raw;
        fn libdecor_state_new(c_int, c_int) -> Raw;
        fn libdecor_state_free(Raw);
        fn libdecor_configuration_get_content_size(Raw, Raw, *mut c_int, *mut c_int) -> bool;
        fn libdecor_configuration_get_window_state(Raw, *mut c_int) -> bool;
    }
    optional {
        fn libdecor_frame_get_xdg_surface(Raw) -> Raw;
        fn libdecor_frame_translate_coordinate(Raw, c_int, c_int, *mut c_int, *mut c_int);
    }
}

/// libdecor_window_state's bits.
pub const DECOR_ACTIVE: i32 = 1 << 0;
pub const DECOR_MAXIMIZED: i32 = 1 << 1;
pub const DECOR_FULLSCREEN: i32 = 1 << 2;
pub const DECOR_SUSPENDED: i32 = 1 << 7;

/// What a frame said, from inside a libdecor_dispatch or a wl_display dispatch.
#[derive(Debug)]
pub enum DecorEvent {
    /// A new size and state. Answer with [`Decor::commit`]: it is only valid until the
    /// next dispatch.
    Configure { frame: usize, size: Option<(i32, i32)>, state: i32, configuration: usize },
    Close { frame: usize },
    Commit { frame: usize },
}

struct DecorShared {
    events: RefCell<VecDeque<DecorEvent>>,
}

unsafe extern "C" fn decor_error(_: Raw, _: c_int, message: *const c_char) {
    if !message.is_null() {
        // SAFETY: libdecor's NUL-terminated message.
        eprintln!("rdil: libdecor: {}", unsafe { CStr::from_ptr(message) }.to_string_lossy());
    }
}

unsafe extern "C" fn frame_configure(frame: Raw, configuration: Raw, data: Raw) {
    let Some(lib) = Libdecor::get() else { return };
    let (mut w, mut h, mut state) = (0, 0, 0);
    // SAFETY: libdecor's own live objects, and values of ours to write; `data` is the
    // DecorShared given to decorate(), which outlives its frames.
    unsafe {
        let has = (lib.libdecor_configuration_get_content_size)(configuration, frame, &mut w, &mut h);
        (lib.libdecor_configuration_get_window_state)(configuration, &mut state);
        let shared = &*data.cast::<DecorShared>();
        shared.events.borrow_mut().push_back(DecorEvent::Configure { frame: frame.addr(), size: (has && w > 0 && h > 0).then_some((w, h)), state, configuration: configuration.addr() });
        // The configuration dies when this returns: answered here with the size asked
        // for (or none, which the host then sets with resize()).
        let size = if has && w > 0 && h > 0 { (w, h) } else { *DEFAULT_SIZE.lock().unwrap_or_else(|p| p.into_inner()) };
        let st = (lib.libdecor_state_new)(size.0, size.1);
        (lib.libdecor_frame_commit)(frame, st, configuration);
        (lib.libdecor_state_free)(st);
    }
}

/// The content size a configure with none of its own gets.
static DEFAULT_SIZE: std::sync::Mutex<(i32, i32)> = std::sync::Mutex::new((640, 480));

unsafe extern "C" fn frame_close(frame: Raw, data: Raw) {
    // SAFETY: as in frame_configure().
    let shared = unsafe { &*data.cast::<DecorShared>() };
    shared.events.borrow_mut().push_back(DecorEvent::Close { frame: frame.addr() });
}

unsafe extern "C" fn frame_commit(frame: Raw, data: Raw) {
    // SAFETY: as in frame_configure().
    let shared = unsafe { &*data.cast::<DecorShared>() };
    shared.events.borrow_mut().push_back(DecorEvent::Commit { frame: frame.addr() });
}

unsafe extern "C" fn frame_dismiss(_: Raw, _: *const c_char, _: Raw) {}
unsafe extern "C" fn frame_bounds(_: Raw, _: c_int, _: c_int, _: Raw) {}

static DECOR_INTERFACE: DecorInterface = DecorInterface { error: decor_error, reserved: [0; 10] };
static FRAME_INTERFACE: FrameInterface = FrameInterface { configure: frame_configure, close: frame_close, commit: frame_commit, dismiss_popup: frame_dismiss, bounds: frame_bounds, reserved: [0; 9] };

/// libdecor's context for a connection: it draws a window's frame where the compositor
/// draws none (GNOME).
#[derive(Debug)]
pub struct Decor {
    context: Raw,
    shared: Box<DecorShared>,
}

impl core::fmt::Debug for DecorShared {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DecorShared")
    }
}

/// A window's frame.
#[derive(Debug)]
pub struct Frame {
    frame: Raw,
    toplevel: Id,
    xdg_surface: Id,
}

impl Frame {
    /// What [`DecorEvent`]s name it by.
    pub fn key(&self) -> usize {
        self.frame.addr()
    }

    /// The frame's xdg_toplevel (NONE until it is mapped).
    pub fn toplevel(&self) -> Id {
        self.toplevel
    }

    pub fn xdg_surface(&self) -> Id {
        self.xdg_surface
    }
}

impl Decor {
    pub fn new(conn: &Connection) -> Option<Decor> {
        let lib = Libdecor::get()?;
        // SAFETY: the live display and a static interface.
        let context = unsafe { (lib.libdecor_new)(conn.display_ptr(), &DECOR_INTERFACE) };
        (!context.is_null()).then(|| Decor { context, shared: Box::new(DecorShared { events: RefCell::new(VecDeque::new()) }) })
    }

    fn lib(&self) -> &'static Libdecor {
        Libdecor::get().expect("loaded when the context was made")
    }

    pub fn fd(&self) -> c_int {
        // SAFETY: the live context.
        unsafe { (self.lib().libdecor_get_fd)(self.context) }
    }

    pub fn dispatch(&self) {
        // SAFETY: the live context; callbacks only queue and answer.
        unsafe { (self.lib().libdecor_dispatch)(self.context, 0) };
    }

    pub fn next_event(&self) -> Option<DecorEvent> {
        self.shared.events.borrow_mut().pop_front()
    }

    /// The size a configure that names none is answered with.
    pub fn set_default_size(&self, w: i32, h: i32) {
        *DEFAULT_SIZE.lock().unwrap_or_else(|p| p.into_inner()) = (w.max(1), h.max(1));
    }

    /// A frame round `surface`.
    pub fn decorate(&self, conn: &Connection, surface: Id) -> Option<Frame> {
        let s = conn.raw(surface);
        if s.is_null() {
            return None;
        }
        let data = (&raw const *self.shared).cast_mut().cast::<c_void>();
        // SAFETY: a live surface, a static interface, and `data` outliving the frame.
        let frame = unsafe { (self.lib().libdecor_decorate)(self.context, s, &FRAME_INTERFACE, data) };
        (!frame.is_null()).then_some(Frame { frame, toplevel: Id::NONE, xdg_surface: Id::NONE })
    }

    pub fn map(&self, conn: &Connection, f: &mut Frame) {
        // SAFETY: a live frame.
        unsafe { (self.lib().libdecor_frame_map)(f.frame) };
        self.refresh(conn, f);
    }

    /// The frame's xdg objects, once libdecor has made them.
    pub fn refresh(&self, conn: &Connection, f: &mut Frame) {
        if f.toplevel.is_none() {
            // SAFETY: a live frame.
            let t = unsafe { (self.lib().libdecor_frame_get_xdg_toplevel)(f.frame) };
            f.toplevel = conn.adopt(t, &XDG_TOPLEVEL);
        }
        if f.xdg_surface.is_none()
            && let Some(get) = self.lib().libdecor_frame_get_xdg_surface
        {
            // SAFETY: a live frame.
            let s = unsafe { get(f.frame) };
            f.xdg_surface = conn.adopt(s, &XDG_SURFACE);
        }
    }

    /// A point of the content as the frame's window geometry has it (title bar and all):
    /// where a popup's positioner places it. The same point where libdecor cannot say.
    pub fn translate(&self, f: &Frame, x: i32, y: i32) -> (i32, i32) {
        let Some(tr) = self.lib().libdecor_frame_translate_coordinate else { return (x, y) };
        let (mut fx, mut fy) = (x, y);
        // SAFETY: a live frame and two ints libdecor writes.
        unsafe { tr(f.frame, x, y, &mut fx, &mut fy) };
        (fx, fy)
    }

    pub fn set_title(&self, f: &Frame, title: &str) {
        if let Ok(t) = CString::new(title) {
            // SAFETY: a live frame and a NUL-terminated string (copied).
            unsafe { (self.lib().libdecor_frame_set_title)(f.frame, t.as_ptr()) };
        }
    }

    pub fn set_app_id(&self, f: &Frame, id: &str) {
        if let Ok(t) = CString::new(id) {
            // SAFETY: as above.
            unsafe { (self.lib().libdecor_frame_set_app_id)(f.frame, t.as_ptr()) };
        }
    }

    /// Logical px; 0 for no limit.
    pub fn set_size_limits(&self, f: &Frame, min: (i32, i32), max: (i32, i32)) {
        // SAFETY: a live frame.
        unsafe {
            (self.lib().libdecor_frame_set_min_content_size)(f.frame, min.0, min.1);
            (self.lib().libdecor_frame_set_max_content_size)(f.frame, max.0, max.1);
        }
    }

    /// A size the client chose: committed to the frame.
    pub fn resize(&self, f: &Frame, w: i32, h: i32) {
        let l = self.lib();
        // SAFETY: a live frame; a state made and freed here, with no configuration.
        unsafe {
            let st = (l.libdecor_state_new)(w.max(1), h.max(1));
            (l.libdecor_frame_commit)(f.frame, st, null_mut());
            (l.libdecor_state_free)(st);
        }
    }

    pub fn set_maximised(&self, f: &Frame, on: bool) {
        let l = self.lib();
        // SAFETY: a live frame.
        unsafe { (if on { l.libdecor_frame_set_maximized } else { l.libdecor_frame_unset_maximized })(f.frame) };
    }

    pub fn set_fullscreen(&self, f: &Frame, on: bool) {
        let l = self.lib();
        // SAFETY: a live frame; no particular output.
        unsafe {
            if on {
                (l.libdecor_frame_set_fullscreen)(f.frame, null_mut());
            } else {
                (l.libdecor_frame_unset_fullscreen)(f.frame);
            }
        }
    }

    pub fn minimise(&self, f: &Frame) {
        // SAFETY: a live frame.
        unsafe { (self.lib().libdecor_frame_set_minimized)(f.frame) };
    }

    pub fn set_parent(&self, f: &Frame, parent: Option<&Frame>) {
        // SAFETY: live frames, or null for none.
        unsafe { (self.lib().libdecor_frame_set_parent)(f.frame, parent.map_or(null_mut(), |p| p.frame)) };
    }

    pub fn show_window_menu(&self, conn: &Connection, f: &Frame, seat: Id, serial: u32, x: i32, y: i32) {
        let s = conn.raw(seat);
        if !s.is_null() {
            // SAFETY: a live frame and seat.
            unsafe { (self.lib().libdecor_frame_show_window_menu)(f.frame, s, serial, x, y) };
        }
    }

    pub fn unframe(&self, conn: &Connection, f: Frame) {
        conn.forget(f.toplevel);
        conn.forget(f.xdg_surface);
        // SAFETY: this value's own frame.
        unsafe { (self.lib().libdecor_frame_unref)(f.frame) };
    }
}

impl Drop for Decor {
    fn drop(&mut self) {
        // SAFETY: the context new() made.
        unsafe { (self.lib().libdecor_unref)(self.context) };
    }
}

#[allow(dead_code)]
const _: (&super::Interface, &super::Interface) = (&WL_SEAT, &WL_SURFACE);
