//! The preview's world on Windows: the shell's HWND, rdil-host-windows' surface, and the
//! window's messages.

use super::*;
use rdil_core::keys;
use rdil_host_windows::win32::{self, Chars, Cursors, KeyOptions};
use rdil_host_windows::windows::Natives;
use rdil_host_windows::{Api, SurfaceOptions};
use rdil_sys::win::{self as w, Hwnd, Msg};

pub use rdil_host_windows::write_bmp;

/// The shell's window.
#[derive(Clone, Copy)]
pub struct Window(pub Hwnd);

pub struct State {
    /// Window elements in windows of their own (popups stay drawn over the device)
    natives: Natives,
    cursors: Cursors,
    chars: Chars,
}

pub struct Surface(rdil_host_windows::Surface);

impl Window {
    pub fn work_area(&self) -> (f32, f32) {
        let work = w::work_area();
        (work.width() as f32, work.height() as f32)
    }

    /// The window made `cw` x `ch` inside, near the work area's corner, and shown.
    pub fn place(&self, cw: i32, ch: i32) {
        let work = w::work_area();
        let r = w::adjust_rect(w::Rect { left: 0, top: 0, right: cw, bottom: ch }, w::style(self.0), w::ex_style(self.0));
        w::set_window_pos(self.0, 0, work.left + 20, work.top + 20, r.width().min(work.width()), r.height().min(work.height()), w::SWP_NOZORDER | w::SWP_NOACTIVATE);
        w::show_window(self.0, w::SW_SHOW);
    }

    pub fn client_size(&self) -> (i32, i32) {
        w::client_rect(self.0).map_or((0, 0), |r| (r.width(), r.height()))
    }

    pub fn uptime(&self) -> f64 {
        w::process_uptime()
    }

    pub fn refresh_period(&self) -> Option<f64> {
        rdil_host_windows::composition_period()
    }

    pub fn set_title(&self, title: &str) {
        w::set_window_text(self.0, title);
    }

    pub(super) fn surface(&self, opt: &Options) -> Option<Surface> {
        let so = SurfaceOptions { api: if opt.gl { Api::OpenGl } else { Api::D3d11 }, warp: opt.warp, vsync: true };
        rdil_host_windows::Surface::create_main(self.0, &so).map(Surface)
    }
}

impl Surface {
    pub fn description(&self) -> String {
        self.0.description().to_string()
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        self.0.resize(w, h);
    }

    pub fn begin(&mut self, w: i32, h: i32, r: f32, g: f32, b: f32) -> bool {
        self.0.begin(w, h, r, g, b, false)
    }

    pub fn render(&mut self, dl: &DrawList, w: i32, h: i32) {
        self.0.render(dl, w, h);
    }

    pub fn read(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
        self.0.read(x, y, w, h)
    }

    pub fn present(&mut self) {
        self.0.present(None);
    }
}

/// The clipboard, drag and drop onto the device, and Window elements as windows of their
/// own, owned by the preview's.
pub(super) fn install(cx: &mut Cx, window: &Window) -> State {
    rdil_ui::screen::clipboard::HOST.set(|| Box::new(rdil_host_windows::clipboard::Clipboard));
    rdil_host_windows::drop::install(&mut cx.tree, window.0, None);
    let natives = Natives::new(window.0);
    natives.install_windows(cx);
    w::register_class(rdil_host_windows::windows::CLASS, crate::native_proc, w::ClassOptions { exe_icon: true, own_dc: true, double_clicks: false });
    State { natives, cursors: Cursors::default(), chars: Chars::default() }
}

impl World {
    pub(super) fn close_windows(&mut self) {
        self.sys.natives.destroy_all(&mut self.cx, &mut self.sys.cursors);
        w::unregister_class(rdil_host_windows::windows::CLASS);
    }

    pub(super) fn uninstall(&mut self) {
        rdil_host_windows::drop::remove(&mut self.cx.tree, self.window.0);
    }

    // ---- the window's messages ----

    /// A message of a Window element's own window.
    pub fn native_message(&mut self, m: &mut Msg) -> w::Reply {
        let h = m.hwnd();
        let Some(k) = self.sys.natives.find(h) else { return w::Reply::Default };
        let (msg, wp, lp) = (m.msg(), m.wp(), m.lp());
        let (mut dirty, mut sizing) = (false, None);
        let scale = self.desktop.scale();
        self.sys.natives.on_message(&mut self.cx, k, h, msg, wp, lp, Some(m), scale, 96, &mut self.sys.cursors, &mut dirty, &mut sizing)
    }

    pub fn message(&mut self, m: &Msg) -> Option<isize> {
        if win32::pointer_message(m, &mut self.mouse) {
            return Some(0);
        }
        let (msg, wp, lp) = (m.msg(), m.wp(), m.lp());
        match msg {
            w::WM_SIZE => {
                if wp != 1 {
                    // not minimised
                    self.fb_w = (lp & 0xFFFF) as i32;
                    self.fb_h = ((lp >> 16) & 0xFFFF) as i32;
                    self.surface.resize(self.fb_w, self.fb_h);
                }
                win32::size_lifecycle(&mut self.cx, self.window.0, wp);
                return Some(0);
            }
            w::WM_ACTIVATE => {
                win32::activate_lifecycle(&mut self.cx, wp, lp, None);
                return None;
            }
            w::WM_KEYDOWN | w::WM_SYSKEYDOWN => {
                let repeat = lp & (1 << 30) != 0;
                if !repeat && wp == w::VK_F5 {
                    self.key_f5 = true;
                }
                if !repeat && wp == w::VK_F12 {
                    self.key_f12 = true;
                }
                if !repeat && wp == w::VK_ESCAPE {
                    self.key_escape = true;
                }
                self.feed_key(m, msg, repeat);
                return None; // and on to DefWindowProc, so Alt+F4 still closes the window
            }
            w::WM_KEYUP | w::WM_SYSKEYUP => {
                self.feed_key(m, msg, false);
                return None;
            }
            w::WM_CHAR => {
                if self.screen.is_some() {
                    self.cx.tree.use_session(SessionId::MAIN);
                    win32::char_message(m, &mut self.sys.chars, &mut self.cx.tree);
                }
                return Some(0);
            }
            w::WM_SYSCOMMAND if wp & 0xFFF0 == w::SC_KEYMENU => return Some(0), // no Alt menu
            _ => {}
        }
        None
    }

    /// A key for the screen, as a phone's hardware keyboard sends it -- never F5 or F12,
    /// which are the preview's own. Escape goes to the screen too; the preview closes only
    /// if nothing accepted it.
    fn feed_key(&mut self, m: &Msg, msg: u32, repeat: bool) {
        if self.screen.is_none() {
            return;
        }
        self.cx.tree.use_session(SessionId::MAIN);
        let key = win32::key_message(m, &mut self.sys.chars, KeyOptions { skip_f5_f12: true, back_keys: false }, &mut self.cx.tree);
        let down = msg == w::WM_KEYDOWN || msg == w::WM_SYSKEYDOWN;
        if key == keys::Key_Escape && down && !repeat {
            self.escape_serial = self.cx.tree.last_key_serial();
        }
    }

    /// Each Window element's own window, in a frame of its own, at the device's scale.
    pub(super) fn draw_windows(&mut self, t: f64) {
        let any = self.sys.natives.any() || !self.sys.natives.shared.borrow().reqs_empty();
        let Some(screen) = self.screen.as_deref_mut() else { return };
        if !any {
            return;
        }
        self.sys.natives.take_requests(&mut self.cx, &mut self.sys.cursors);
        let bg = rdil_ui::screen::window_look(&self.cx).window;
        let scale = self.desktop.scale();
        self.sys.natives.draw(&mut self.cx, screen, self.window.0, &self.surface.0, scale, 96, t, self.dt as f32, bg, &mut self.sys.cursors, 0);
        rdil_render::font::set_frame_scale(scale);
    }
}
