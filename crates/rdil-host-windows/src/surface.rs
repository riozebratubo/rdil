//! What a window is drawn into (DIL's dil_win32_surface.cpp): Direct3D 11 by default, or
//! OpenGL (`--renderer gl`, and a build with the `gl` feature, DIL's OPENGL_FALLBACK).
//! The main window's surface owns the device or the context; another window's surface
//! draws with the same one.

use rdil_render::draw::{ClipRect, DrawList};
use rdil_render::gpu;
use rdil_sys::win::{self as w, Hwnd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    OpenGl,
    D3d11,
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceOptions {
    pub api: Api,
    /// Direct3D: the software rasteriser, for testing
    pub warp: bool,
    pub vsync: bool,
}

impl Default for SurfaceOptions {
    fn default() -> SurfaceOptions {
        SurfaceOptions { api: Api::D3d11, warp: false, vsync: true }
    }
}

/// Whether this build has the OpenGL renderer.
pub const HAS_GL: bool = cfg!(feature = "gl");

pub struct Surface {
    api: Api,
    hwnd: Hwnd,
    #[cfg_attr(not(feature = "gl"), allow(dead_code))]
    main: bool,
    #[cfg_attr(not(feature = "gl"), allow(dead_code))]
    transparent: bool,
    text: String,
    d3d: Option<gpu::d3d11::WindowId>,
    #[cfg(feature = "gl")]
    gl_dc: Option<rdil_sys::wglwin::WindowDc>,
    /// the main window's: the context every GL surface draws with
    #[cfg(feature = "gl")]
    gl_rc: Option<std::rc::Rc<rdil_sys::wglwin::WindowContext>>,
    /// whether the main window's swaps wait for the display (SurfaceOptions::vsync)
    #[cfg(feature = "gl")]
    gl_vsync: bool,
    /// the swap interval last set for this window, None for never
    #[cfg(feature = "gl")]
    gl_interval: Option<u32>,
}

#[cfg(feature = "gl")]
fn create_gl_main(hwnd: Hwnd, o: &SurfaceOptions) -> Option<Surface> {
    let dc = rdil_sys::wglwin::WindowDc::new(hwnd)?;
    let Some(rc) = rdil_sys::wglwin::WindowContext::new(&dc) else {
        rdil_core::log::error("rdil", "cannot create an OpenGL context");
        return None;
    };
    match rc.load_gl() {
        Ok(g) => gpu::gl::set_gl(g),
        Err(e) => {
            rdil_core::log::error("rdil", &format!("OpenGL: {e}"));
            return None;
        }
    }
    gpu::select(gpu::Api::OpenGl);
    if !gpu::init() {
        rdil_core::log::error("rdil", "rdil's renderer could not start; the window will be blank");
    }
    rc.set_vsync(o.vsync);
    Some(Surface { api: Api::OpenGl, hwnd, main: true, transparent: false, text: "OpenGL".into(), d3d: None, gl_dc: Some(dc), gl_rc: Some(std::rc::Rc::new(rc)), gl_vsync: o.vsync, gl_interval: Some(u32::from(o.vsync)) })
}

impl Surface {
    /// The main window's surface: Direct3D 11 if asked and it starts, else OpenGL where
    /// the build has it.
    pub fn create_main(hwnd: Hwnd, o: &SurfaceOptions) -> Option<Surface> {
        if o.api == Api::D3d11 {
            let (fw, fh) = w::client_rect(hwnd).map_or((1, 1), |r| (r.width().max(1), r.height().max(1)));
            #[cfg(feature = "gl")]
            gpu::select(gpu::Api::D3d11);
            if let Some((id, info)) = gpu::d3d11::create_main(hwnd, fw, fh, o.warp, o.vsync) {
                return Some(Surface {
                    api: Api::D3d11,
                    hwnd,
                    main: true,
                    transparent: false,
                    text: info.text,
                    d3d: Some(id),
                    #[cfg(feature = "gl")]
                    gl_dc: None,
                    #[cfg(feature = "gl")]
                    gl_rc: None,
                    #[cfg(feature = "gl")]
                    gl_vsync: o.vsync,
                    #[cfg(feature = "gl")]
                    gl_interval: None,
                });
            }
            rdil_core::log::warning("rdil", if HAS_GL { "Direct3D 11 could not start; falling back to OpenGL" } else { "Direct3D 11 could not start, and this app has no OpenGL fallback" });
        }
        #[cfg(feature = "gl")]
        {
            create_gl_main(hwnd, o)
        }
        #[cfg(not(feature = "gl"))]
        {
            None
        }
    }

    /// Another window drawn with the main one's device or context. `transparent`: its
    /// pixels' alpha is what the desktop sees through.
    pub fn create(main: &Surface, hwnd: Hwnd, transparent: bool) -> Option<Surface> {
        match main.api {
            Api::D3d11 => {
                let (fw, fh) = w::client_rect(hwnd).map_or((1, 1), |r| (r.width().max(1), r.height().max(1)));
                let id = gpu::d3d11::create_secondary(hwnd, fw, fh, transparent)?;
                Some(Surface {
                    api: Api::D3d11,
                    hwnd,
                    main: false,
                    transparent,
                    text: main.text.clone(),
                    d3d: Some(id),
                    #[cfg(feature = "gl")]
                    gl_dc: None,
                    #[cfg(feature = "gl")]
                    gl_rc: None,
                    #[cfg(feature = "gl")]
                    gl_vsync: false,
                    #[cfg(feature = "gl")]
                    gl_interval: None,
                })
            }
            Api::OpenGl => {
                #[cfg(feature = "gl")]
                {
                    let dc = rdil_sys::wglwin::WindowDc::new(hwnd);
                    if dc.is_none() {
                        rdil_core::log::warning("rdil", "a window has no pixel format; it will be blank");
                    }
                    // without it the corners show black; still usable
                    let transparent = transparent && rdil_sys::wglwin::see_through(hwnd);
                    Some(Surface { api: Api::OpenGl, hwnd, main: false, transparent, text: main.text.clone(), d3d: None, gl_dc: dc, gl_rc: main.gl_rc.clone(), gl_vsync: false, gl_interval: None })
                }
                #[cfg(not(feature = "gl"))]
                {
                    None
                }
            }
        }
    }

    /// The extended style a see-through window needs with this surface's API: a
    /// composition swap chain is all the window shows.
    pub fn transparent_ex_style(&self) -> u32 {
        if self.api == Api::D3d11 { w::WS_EX_NOREDIRECTIONBITMAP } else { 0 }
    }

    pub fn api(&self) -> Api {
        self.api
    }

    pub fn description(&self) -> String {
        if self.api == Api::D3d11 {
            let t = gpu::d3d11::device_text();
            if !t.is_empty() {
                return t;
            }
        }
        self.text.clone()
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        if let Some(id) = self.d3d {
            gpu::d3d11::resize(id, w, h);
        }
    }

    /// How old the buffer the next frame draws into is (0: unknown).
    pub fn buffer_age(&self) -> i32 {
        self.d3d.map_or(0, gpu::d3d11::buffer_age)
    }

    /// The frame begins: the target bound and cleared (all of it, or with `keep` only
    /// what the frame draws). False when it cannot be drawn into this frame.
    pub fn begin(&mut self, w: i32, h: i32, r: f32, g: f32, b: f32, keep: bool) -> bool {
        if w <= 0 || h <= 0 {
            return false;
        }
        match self.api {
            Api::D3d11 => {
                #[cfg(feature = "gl")]
                gpu::select(gpu::Api::D3d11);
                self.d3d.is_some_and(|id| gpu::d3d11::begin(id, w, h, r, g, b, keep))
            }
            Api::OpenGl => {
                #[cfg(feature = "gl")]
                {
                    let (Some(dc), Some(rc)) = (self.gl_dc.as_ref(), self.gl_rc.as_ref()) else { return false };
                    if !rc.make_current(dc) {
                        return false;
                    }
                    gpu::select(gpu::Api::OpenGl);
                    if self.transparent { gpu::gl::gl_begin(w, h, 0.0, 0.0, 0.0, 0.0) } else { gpu::gl::gl_begin(w, h, r, g, b, 1.0) }
                }
                #[cfg(not(feature = "gl"))]
                {
                    let _ = (r, g, b, keep);
                    false
                }
            }
        }
    }

    pub fn render(&mut self, dl: &DrawList, w: i32, h: i32) {
        gpu::render(dl, w, h);
    }

    pub fn present(&mut self, dirty: Option<&ClipRect>) -> bool {
        self.present_sync(dirty, None)
    }

    /// As [`Surface::present`], saying how many refreshes the frame is shown for at least:
    /// 1 waits for the display, 2 to 4 keep it up that many (frames that cannot keep up,
    /// shown evenly at a part of the rate: rdil_core::pacing::FrameDivisor), 0 does not
    /// wait. None is the surface's own way -- the main window's waits, another window's
    /// does not (the main one's frame paces the loop). In a frame the main window did not
    /// present, the host asks it of the first other window it presents: what moves only in
    /// a window of its own (a menu opening, a bar's clock) is then stepped by the display,
    /// not by a timer of the system's coarse tick.
    pub fn present_sync(&mut self, dirty: Option<&ClipRect>, sync: Option<u32>) -> bool {
        match self.api {
            Api::D3d11 => self.d3d.is_some_and(|id| gpu::d3d11::present_sync(id, dirty, sync)),
            Api::OpenGl => {
                #[cfg(feature = "gl")]
                {
                    let _ = dirty; // WGL has no partial present
                    // This window's swap interval (begin() left its context current). It
                    // is the window's, not the context's: another window's was left at the
                    // driver's default -- 1, mostly -- so each one open added a wait for
                    // the display to every frame.
                    let want = sync.map_or(u32::from(self.main && self.gl_vsync), |n| n.min(4));
                    if self.gl_interval != Some(want) {
                        if let Some(rc) = self.gl_rc.as_ref() {
                            rc.set_swap_interval(want);
                        }
                        self.gl_interval = Some(want);
                    }
                    self.gl_dc.as_ref().is_some_and(|dc| dc.swap())
                }
                #[cfg(not(feature = "gl"))]
                {
                    let _ = sync;
                    false
                }
            }
        }
    }

    /// The main surface's "the display can take a frame" handle (Direct3D 11, a swap chain
    /// made with a frame-latency waitable object), for the host to wait on with its
    /// messages before it builds a frame -- instead of the frame waiting inside present().
    /// None when there is none to wait on: no such swap chain, or a wait already came
    /// through and nothing was presented since. A wait that came through is told with
    /// [`Surface::frame_waited`].
    pub fn frame_handle(&self) -> Option<isize> {
        self.d3d.and_then(gpu::d3d11::frame_wait_handle)
    }

    /// Whether the last present showed nothing because nothing takes the window's frames
    /// (the screen locked, the display off; Direct3D 11): it did not wait for the display,
    /// so the host holds the next frame itself.
    pub fn occluded(&self) -> bool {
        self.d3d.is_some_and(gpu::d3d11::occluded)
    }

    pub fn frame_waited(&self) {
        if let Some(id) = self.d3d {
            gpu::d3d11::frame_waited(id);
        }
    }

    /// The displays changed (WM_DISPLAYCHANGE): a device drawing in software only because
    /// no hardware one could be made looks for the hardware again.
    pub fn displays_changed(&self) {
        if self.api == Api::D3d11 {
            gpu::d3d11::display_changed();
        }
    }

    /// The frame's pixels, w x h at (x, y), RGB rows top to bottom.
    pub fn read(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
        if w <= 0 || h <= 0 {
            return None;
        }
        match self.api {
            Api::D3d11 => self.d3d.and_then(|id| gpu::d3d11::read(id, x, y, w, h)),
            Api::OpenGl => {
                #[cfg(feature = "gl")]
                {
                    let fb_h = rdil_sys::win::client_rect(self.hwnd).map_or(h, |r| r.height());
                    gpu::gl::gl_read_rgb(fb_h, x, y, w, h)
                }
                #[cfg(not(feature = "gl"))]
                {
                    None
                }
            }
        }
    }

    pub fn simulate_device_loss(&self) {
        if self.api == Api::D3d11 {
            gpu::d3d11::simulate_loss();
        }
    }

    pub fn hwnd(&self) -> Hwnd {
        self.hwnd
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if let Some(id) = self.d3d.take() {
            gpu::d3d11::destroy(id);
        }
        #[cfg(feature = "gl")]
        if self.api == Api::OpenGl && self.main {
            gpu::shutdown();
            // the context the textures lived in goes with the window: the generation moves
            // on, so ids kept never pass for the new context's
            gpu::lost();
            rdil_render::font::graphics_lost();
        }
    }
}

/// DWM's refresh period, for the pacer (only the period: its vblank time goes stale when
/// DWM is not composing).
pub fn composition_period() -> Option<f64> {
    w::composition_timing().map(|(_, p)| p)
}

/// The refresh period, in seconds, of the monitor the window is on: what a frame's dt is
/// snapped to. DWM's own figure is the primary display's, so with two monitors of
/// different rates a window on the other one was snapped to the wrong period -- which is to
/// say not at all. None when neither the monitor nor DWM can say.
pub fn window_refresh_period(h: Hwnd) -> Option<f64> {
    thread_local! {
        /// (the monitor asked last, when, its Hz): asked again when the window is on
        /// another one and once a second (a mode set while it stays), not at every frame
        static SEEN: std::cell::Cell<(isize, f64, u32)> = const { std::cell::Cell::new((0, 0.0, 0)) };
    }
    let dwm = composition_period().filter(|p| *p > 0.0);
    let mon = w::monitor_handle_of_window(h);
    if mon == 0 {
        return dwm;
    }
    let now = w::now_seconds();
    let hz = SEEN.with(|s| {
        let (seen, at, hz) = s.get();
        if seen == mon && now - at <= 1.0 {
            return hz;
        }
        let hz = w::monitor_by_handle(mon).and_then(|m| w::monitor_refresh_hz(&m.device)).unwrap_or(0);
        s.set((mon, now, hz));
        hz
    });
    if hz <= 1 {
        return dwm;
    }
    // a whole number of Hz, where DWM has the exact figure (59.94): DWM's when it is this
    // monitor's rate, the monitor's when it is another's
    let hz = f64::from(hz);
    Some(match dwm {
        Some(p) if (1.0 / p - hz).abs() <= 1.0 => p,
        _ => 1.0 / hz,
    })
}
