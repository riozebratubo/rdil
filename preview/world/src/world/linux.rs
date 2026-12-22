//! The preview's world on Linux (D72): the shell's window and OpenGL context, or a Vulkan
//! swapchain of its own on the native window, and the shell's input as plain structs.

use super::*;
use rdil_core::keys;
use rdil_host_linux::clipboard::{Board, Clipboard, drag_data};
use rdil_host_linux::display::{self, ChildSpec, WinId};
use rdil_host_linux::session;
use rdil_host_linux::windows::{ChildBoard, Natives, blocked};
use rdil_preview_abi::linux as abi;
use rdil_render::gpu::{self, Api};
use rdil_sys::vulkan::NativeWindow;
use rdil_ui::ItemId;
use rdil_ui::desktop::Change;
use rdil_ui::screen::app::State as Life;
use std::ffi::c_void;

pub use rdil_host_linux::write_bmp;

/// Contacts of a real touch screen or pen, clear of the ids the scripted gestures use.
const TOUCH_IDS: i32 = 10_000;

/// The shell's window: its calls, and how it was at the last one.
#[derive(Clone, Copy)]
pub struct Window {
    pub host: &'static abi::Host,
    pub info: abi::Info,
}

pub struct State {
    /// where each finger went down
    touches: Vec<(i32, SessionId)>,
    /// Window elements in windows of their own (popups stay drawn over the device)
    natives: Natives,
    /// those windows, through the shell
    board: RefCell<ShellWindows>,
    /// the editor the input method composes for
    ime_target: Option<ItemId>,
    /// the window last typed or pressed in: where a composition's text goes
    typing: WinId,
}

/// The shell's windows of the world's, with what it last heard of each.
struct ShellWindows {
    host: &'static abi::Host,
    wins: Vec<(WinId, Box<display::Window>)>,
}

impl ShellWindows {
    #[allow(clippy::too_many_arguments)] // the C call's
    fn set(&self, id: WinId, what: u32, a: i32, b: i32, c: i32, d: i32, text: &str) {
        // SAFETY: the shell's call, with bytes alive for it.
        unsafe { (self.host.child_set)(id.0, what, a, b, c, d, text.as_ptr(), text.len()) };
    }

    fn cached(&mut self, id: WinId) -> Option<&mut display::Window> {
        self.wins.iter_mut().find(|w| w.0 == id).map(|w| &mut *w.1)
    }
}

impl ChildBoard for ShellWindows {
    fn create_child(&mut self, spec: &ChildSpec) -> Option<WinId> {
        let bit = |on: bool, f: u32| if on { f } else { 0 };
        let flags = bit(spec.frameless, abi::CHILD_FRAMELESS)
            | bit(spec.tool, abi::CHILD_TOOL)
            | bit(spec.dialog, abi::CHILD_DIALOG)
            | bit(spec.stay_on_top, abi::CHILD_ON_TOP)
            | bit(spec.independent, abi::CHILD_INDEPENDENT)
            | bit(spec.position.is_some(), abi::CHILD_PLACED);
        let (x, y) = spec.position.unwrap_or_default();
        let s = abi::ChildSpec { title: spec.title.as_ptr(), title_len: spec.title.len(), width: spec.width, height: spec.height, x, y, flags, owner: spec.owner.map_or(abi::NO_WINDOW, |o| o.0) };
        // SAFETY: the shell's call; the struct and its title are alive for it.
        let id = unsafe { (self.host.child_create)(&s) };
        if id == abi::NO_WINDOW {
            return None;
        }
        self.wins.push((WinId(id), Box::default()));
        Some(WinId(id))
    }

    fn destroy_child(&mut self, id: WinId) {
        self.wins.retain(|w| w.0 != id);
        // SAFETY: the shell's call.
        unsafe { (self.host.child_destroy)(id.0) };
    }

    fn window(&mut self, id: WinId) -> Option<&mut display::Window> {
        let host = self.host;
        let w = self.cached(id)?;
        let mut s = abi::ChildState::default();
        // SAFETY: the shell's call, with a struct of ours to fill.
        if unsafe { (host.child_state)(id.0, &mut s) } == 0 {
            return None;
        }
        let is = |f: u32| s.flags & f != 0;
        (w.fb_w, w.fb_h, w.scale) = (s.fb_w, s.fb_h, s.scale);
        (w.logical_w, w.logical_h, w.x, w.y) = (s.logical_w, s.logical_h, s.x, s.y);
        (w.maximised, w.fullscreen, w.has_pos) = (is(abi::STATE_MAXIMISED), is(abi::STATE_FULLSCREEN), is(abi::STATE_HAS_POS));
        (w.active, w.suspended, w.configured) = (is(abi::STATE_ACTIVE), is(abi::STATE_SUSPENDED), is(abi::STATE_CONFIGURED));
        // (the shell tells it once; it stays until taken)
        w.close_requested |= is(abi::STATE_CLOSE);
        Some(w)
    }

    fn set_title(&mut self, id: WinId, title: &str) {
        self.set(id, abi::SET_TITLE, 0, 0, 0, 0, title);
    }
    fn move_to(&mut self, id: WinId, x: i32, y: i32) {
        self.set(id, abi::SET_MOVE, x, y, 0, 0, "");
    }
    fn resize(&mut self, id: WinId, w: i32, h: i32) {
        self.set(id, abi::SET_SIZE, w, h, 0, 0, "");
    }
    fn set_fullscreen(&mut self, id: WinId, on: bool) {
        self.set(id, abi::SET_FULLSCREEN, on.into(), 0, 0, 0, "");
    }
    fn set_maximised(&mut self, id: WinId, on: bool) {
        self.set(id, abi::SET_MAXIMISED, on.into(), 0, 0, 0, "");
    }
    fn minimise(&mut self, id: WinId) {
        self.set(id, abi::SET_MINIMISE, 0, 0, 0, 0, "");
    }
    fn hide(&mut self, id: WinId) {
        self.set(id, abi::SET_HIDE, 0, 0, 0, 0, "");
    }
    fn show(&mut self, id: WinId) {
        self.set(id, abi::SET_SHOW, 0, 0, 0, 0, "");
    }
    fn raise(&mut self, id: WinId, token: &str) {
        self.set(id, abi::SET_RAISE, 0, 0, 0, 0, token);
    }
    fn set_size_limits(&mut self, id: WinId, min: (i32, i32), max: (i32, i32)) {
        self.set(id, abi::SET_LIMITS, min.0, min.1, max.0, max.1, "");
    }
    fn show_cursor(&mut self, id: WinId, dil_shape: i32) {
        self.set(id, abi::SET_CURSOR, dil_shape, 0, 0, 0, "");
    }
    fn can_draw(&mut self, id: WinId) -> bool {
        // SAFETY: the shell's call.
        unsafe { (self.host.child_can_draw)(id.0) != 0 }
    }
    fn make_current(&mut self, id: WinId) -> bool {
        // SAFETY: the shell's call.
        unsafe { (self.host.child_make_current)(id.0) != 0 }
    }
    fn swap(&mut self, id: WinId) -> bool {
        // SAFETY: the shell's call.
        unsafe { (self.host.child_swap)(id.0) != 0 }
    }
    /// The main window's again: its frame is drawn and not yet shown.
    fn release_current(&mut self) {
        self.make_current(WinId::MAIN);
    }
}

/// # Safety
/// `ctx` is a `Vec<u8>`; `bytes` points at `len` bytes.
unsafe extern "C" fn keep_bytes(ctx: *mut c_void, bytes: *const u8, len: usize) {
    // SAFETY: the context this call was handed with, a Vec<u8> alive for it.
    let out = unsafe { &mut *ctx.cast::<Vec<u8>>() };
    if len > 0 {
        // SAFETY: the shell's bytes, alive for the call.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }
}

/// # Safety
/// `ctx` is a `Vec<String>`; `bytes` points at `len` bytes.
unsafe extern "C" fn keep_type(ctx: *mut c_void, bytes: *const u8, len: usize) {
    // SAFETY: the context this call was handed with, a Vec<String> alive for it.
    let out = unsafe { &mut *ctx.cast::<Vec<String>>() };
    if len > 0 {
        // SAFETY: the shell's bytes, alive for the call.
        out.push(String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(bytes, len) }).into_owned());
    }
}

/// The clipboard through the shell, which has the display.
struct ShellBoard(&'static abi::Host);

impl Board for ShellBoard {
    fn types(&mut self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        // SAFETY: the shell's call; the Vec outlives it.
        unsafe { (self.0.clipboard_types)(keep_type, (&raw mut out).cast()) };
        out
    }

    fn read(&mut self, mime: &str) -> Option<Vec<u8>> {
        let mut out: Vec<u8> = Vec::new();
        // SAFETY: the shell's call, with bytes alive for it; the Vec outlives it.
        let has = unsafe { (self.0.clipboard_read)(mime.as_ptr(), mime.len(), keep_bytes, (&raw mut out).cast()) };
        (has != 0).then_some(out)
    }

    fn put(&mut self, items: Vec<(String, Vec<u8>)>) {
        let list: Vec<abi::ClipItem> = items.iter().map(|(m, d)| abi::ClipItem { mime: m.as_ptr(), mime_len: m.len(), data: d.as_ptr(), data_len: d.len() }).collect();
        // SAFETY: the shell's call; the list and what it points at are alive for it.
        unsafe { (self.0.clipboard_put)(list.as_ptr(), list.len()) };
    }
}

pub struct Surface {
    vulkan: bool,
    fb_h: i32,
}

impl Window {
    pub fn work_area(&self) -> (f32, f32) {
        let i = &self.info;
        if i.area_w > 0 && i.area_h > 0 { (i.area_w as f32, i.area_h as f32) } else { (1920.0, 1080.0) }
    }

    pub fn place(&self, cw: i32, ch: i32) {
        // SAFETY: the shell's call.
        unsafe { (self.host.resize)(cw, ch) };
    }

    /// What was just asked for takes the compositor a moment: the next frame says.
    pub fn client_size(&self) -> (i32, i32) {
        (self.info.fb_w, self.info.fb_h)
    }

    pub fn uptime(&self) -> f64 {
        self.info.uptime
    }

    pub fn refresh_period(&self) -> Option<f64> {
        (self.info.refresh_hz > 1.0).then(|| 1.0 / f64::from(self.info.refresh_hz))
    }

    pub fn set_title(&self, title: &str) {
        // SAFETY: the shell's call, with bytes alive for it.
        unsafe { (self.host.set_title)(title.as_ptr(), title.len()) };
    }

    pub(super) fn surface(&self, opt: &Options) -> Option<Surface> {
        let native = match self.info.native {
            abi::NATIVE_WAYLAND => Some(NativeWindow::Wayland { display: self.info.native_display, surface: self.info.native_window as usize }),
            abi::NATIVE_XLIB => Some(NativeWindow::Xlib { display: self.info.native_display, window: self.info.native_window }),
            _ => None,
        };
        let vulkan = opt.vulkan;
        if vulkan {
            let Some(window) = native else {
                println!("rdil-preview: the shell has no window Vulkan can present to");
                return None;
            };
            gpu::select(Api::Vulkan);
            // SAFETY: the shell's own window, which outlives this world: stop() drops the
            // surface (and with it the swapchain) before the shell destroys it.
            unsafe { gpu::vulkan::set_native_window(Some(window)) };
        } else {
            match rdil_sys::linux::egl::load_current_gl() {
                Ok(g) => gpu::gl::set_gl(g),
                Err(e) => {
                    println!("rdil-preview: OpenGL: {e}");
                    return None;
                }
            }
            gpu::select(Api::OpenGl);
        }
        gpu::init().then_some(Surface { vulkan, fb_h: self.info.fb_h })
    }
}

impl Surface {
    pub fn description(&self) -> String {
        if self.vulkan { "Vulkan".to_string() } else { "OpenGL".to_string() }
    }

    pub fn resize(&mut self, _w: i32, _h: i32) {}

    pub fn begin(&mut self, w: i32, h: i32, r: f32, g: f32, b: f32) -> bool {
        self.fb_h = h;
        if self.vulkan { gpu::vulkan::frame_begin(w, h, r, g, b, 1.0) } else { gpu::gl::gl_begin(w, h, r, g, b, 1.0) }
    }

    pub fn render(&mut self, dl: &DrawList, w: i32, h: i32) {
        gpu::render(dl, w, h);
    }

    pub fn read(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
        if self.vulkan { gpu::vulkan::frame_read_rgb(self.fb_h, x, y, w, h) } else { gpu::gl::gl_read_rgb(self.fb_h, x, y, w, h) }
    }

    /// Vulkan presents here; the shell swaps OpenGL's buffers after the call.
    pub fn present(&mut self) {
        if self.vulkan {
            gpu::vulkan::frame_end();
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // everything the renderer made, out of the context that stays
        gpu::shutdown();
    }
}

/// The shell's calls, for the clipboard the runtime makes when it is first asked for.
static CLIP_HOST: std::sync::OnceLock<&'static abi::Host> = std::sync::OnceLock::new();

/// An Automatic drag leaving the screen, through the shell's display.
fn drag_out(_tree: &mut rdil_ui::item::Tree, out: &rdil_ui::drop::DragOut) -> bool {
    let Some(host) = CLIP_HOST.get() else { return false };
    let (data, allow_move) = drag_data(out);
    let items: Vec<abi::ClipItem> = data.iter().map(|(m, d)| abi::ClipItem { mime: m.as_ptr(), mime_len: m.len(), data: d.as_ptr(), data_len: d.len() }).collect();
    // SAFETY: the shell's call; the list and what it points at are alive for it.
    !items.is_empty() && unsafe { (host.drag_out)(items.as_ptr(), items.len(), allow_move.into()) != 0 }
}

/// The clipboard, drags out, and Window elements as windows of their own: all through the
/// shell, which has the display.
pub(super) fn install(cx: &mut Cx, window: &Window) -> State {
    let _ = CLIP_HOST.set(window.host);
    rdil_ui::screen::clipboard::HOST.set(|| match CLIP_HOST.get() {
        Some(host) => Box::new(Clipboard::over(Box::new(ShellBoard(host)))),
        None => unreachable!("set just above"),
    });
    cx.tree.set_drag_out_host(Some(drag_out));
    let mut natives = Natives::default();
    // Window elements are windows of their own only when GL presents, as the app's;
    // popups stay inside the preview's window, as DIL's preview keeps them
    if window.info.native == abi::NATIVE_NONE {
        natives.install(cx, None);
    }
    State { touches: Vec::new(), natives, board: RefCell::new(ShellWindows { host: window.host, wins: Vec::new() }), ime_target: None, typing: WinId::MAIN }
}

impl World {
    pub(super) fn close_windows(&mut self) {
        self.sys.natives.destroy_all(&mut self.cx, self.sys.board.get_mut());
    }

    pub(super) fn uninstall(&mut self) {
        self.cx.tree.set_drag_out_host(None);
        // SAFETY: the shell's call; null: no editor.
        unsafe { (self.window.host.set_ime)(std::ptr::null()) };
    }

    /// After the main window's frame: each Window element's own window, at the device's
    /// scale; then the pointer's shape and the input method, which follow the frame.
    pub(super) fn draw_windows(&mut self, _t: f64) {
        if let Some(screen) = self.screen.as_deref_mut()
            && self.sys.natives.any()
        {
            let bg = rdil_ui::screen::window_look(&self.cx).window;
            let scale = self.desktop.scale();
            self.sys.natives.draw(&mut self.cx, screen, &self.sys.board, self.dt as f32, bg, self.window.info.scale, scale);
            rdil_render::font::set_frame_scale(scale);
        }
        // the shape this frame's hover pass found, of the side the pointer is on
        let p = self.panel_rect();
        let on_panel = p.w > 0.0 && self.mouse.valid && self.mouse.x >= p.x;
        self.cx.tree.use_session(if on_panel { self.panel_session } else { SessionId::MAIN });
        let shape = self.cx.tree.cursor_shape();
        self.cx.tree.use_session(SessionId::MAIN);
        self.sys.board.get_mut().set(WinId::MAIN, abi::SET_CURSOR, shape, 0, 0, 0, "");
        let context = session::ime_context(&mut self.cx.tree, &mut self.sys.ime_target);
        let ime = context.as_ref().map(|c| abi::Ime { caret_x: c.caret.x, caret_y: c.caret.y, caret_w: c.caret.w, caret_h: c.caret.h, text: c.text.as_ptr(), len: c.text.len(), cursor: c.cursor, anchor: c.anchor, hints: c.hints, password: c.password.into() });
        // SAFETY: the shell's call; the struct and its text are alive for it.
        unsafe { (self.window.host.set_ime)(ime.as_ref().map_or(std::ptr::null(), std::ptr::from_ref)) };
    }

    fn is_blocked(&self, win: WinId) -> bool {
        blocked(&self.cx, &self.sys.natives, win)
    }

    fn content_root(&self, win: WinId) -> Option<ItemId> {
        self.sys.natives.window_of(win).and_then(|id| rdil_ui::window::state(&self.cx, id)).and_then(|s| s.root)
    }

    pub fn ime(&mut self, commit: bool, text: &str) {
        if let Some(id) = self.sys.ime_target {
            self.had_input = true;
            self.cx.tree.use_session(self.sys.natives.session_of(self.sys.typing));
            self.cx.tree.ime(id, commit, text);
        }
    }

    pub fn ime_delete(&mut self, before: usize, after: usize) {
        if let Some(id) = self.sys.ime_target {
            self.had_input = true;
            session::ime_delete(&mut self.cx.tree, id, before, after);
        }
    }

    /// A drag from another app (or one of ours) over a window.
    pub fn drag_over(&mut self, win: u32, x: f32, y: f32, mimes: &[String]) {
        let win = WinId(win);
        let root = self.content_root(win);
        let accept = !self.is_blocked(win) && session::drag_over(&mut self.cx.tree, root, x, y, mimes);
        self.had_input = true;
        // SAFETY: the shell's call.
        unsafe { (self.window.host.drag_accept)(accept.into()) };
    }

    pub fn drag_leave(&mut self) {
        self.cx.tree.external_drag_leave();
        self.had_input = true;
    }

    pub fn dropped(&mut self, win: u32, x: f32, y: f32, data: &[(String, Vec<u8>)]) {
        let root = self.content_root(WinId(win));
        session::drop(&mut self.cx.tree, root, x, y, data);
        self.had_input = true;
    }

    pub fn drag_ended(&mut self, taken: bool, moved: bool) {
        // CopyAction and MoveAction
        self.cx.tree.drag_out_ended_action(if !taken { 0 } else if moved { 2 } else { 1 });
        self.had_input = true;
    }

    /// The window as it is, before a frame.
    pub fn window_is(&mut self, info: abi::Info) {
        self.window.info = info;
        if (info.fb_w, info.fb_h) != (self.fb_w, self.fb_h) {
            self.fb_w = info.fb_w;
            self.fb_h = info.fb_h;
            self.surface.resize(info.fb_w, info.fb_h);
        }
    }

    /// The mouse over one window since the last call.
    #[allow(clippy::too_many_arguments)]
    pub fn pointer(&mut self, win: u32, flags: u32, at: (f32, f32), valid: bool, wheel: (f32, f32), changes: &[abi::Change]) {
        let win = WinId(win);
        let blocked = self.is_blocked(win);
        let changes = changes.iter().map(|c| Change { down: c.down != 0, x: c.x, y: c.y, button: c.button as u8, mods: c.mods }).filter(|c| !(blocked && c.down));
        if flags & abi::POINTER_LEFT != 0 {
            self.had_input = true;
        }
        if win == WinId::MAIN {
            // the platform took the pointer (a drag going out): what is held is let go
            if flags & abi::POINTER_CANCEL != 0 && std::mem::take(&mut self.mouse_down) {
                self.cx.tree.use_session(if self.captured == 2 { self.panel_session } else { SessionId::MAIN });
                self.cx.tree.cancel_input(self.script_seconds());
                self.cx.tree.use_session(SessionId::MAIN);
                self.captured = 0;
                self.mouse.changes.clear();
            }
            (self.mouse.x, self.mouse.y, self.mouse.valid) = (at.0, at.1, valid && flags & abi::POINTER_LEFT == 0);
            self.mouse.wheel_x += wheel.0;
            self.mouse.wheel_y += wheel.1;
            self.mouse.changes.extend(changes);
            return;
        }
        let Some(w) = self.sys.board.get_mut().cached(win) else { return };
        (w.input.x, w.input.y, w.input.valid) = (at.0, at.1, valid);
        w.input.wheel_x += wheel.0;
        w.input.wheel_y += wheel.1;
        w.input.changes.extend(changes);
        w.pointer_left |= flags & abi::POINTER_LEFT != 0;
        w.cancel |= flags & abi::POINTER_CANCEL != 0;
    }

    /// A key for the screen -- never F5 or F12, which are the preview's own. Escape goes
    /// to the screen too; the preview closes only if nothing accepted it. In a Window
    /// element's own window every key is its.
    pub fn key(&mut self, win: u32, down: bool, key: i32, mods: i32, text: &str, repeat: bool) {
        let win = WinId(win);
        self.sys.typing = win;
        // a key pressed in a window a modal one blocks is not sent (one let go still is,
        // so nothing stays held)
        let refused = down && self.is_blocked(win);
        if win != WinId::MAIN {
            if !refused {
                self.had_input = true;
                self.cx.tree.use_session(self.sys.natives.session_of(win));
                self.cx.tree.key(down, key, mods, text, repeat);
                self.cx.tree.use_session(SessionId::MAIN);
            }
            return;
        }
        if down && !repeat {
            self.key_f5 |= key == keys::Key_F5;
            self.key_f12 |= key == keys::Key_F12;
            self.key_escape |= key == keys::Key_Escape;
        }
        if key == keys::Key_F5 || key == keys::Key_F12 || self.screen.is_none() || refused {
            return;
        }
        self.had_input = true;
        self.cx.tree.use_session(SessionId::MAIN);
        self.cx.tree.key(down, key, mods, text, repeat);
        if key == keys::Key_Escape && down && !repeat {
            self.escape_serial = self.cx.tree.last_key_serial();
        }
    }

    pub fn modifiers(&mut self, mods: i32) {
        self.cx.tree.use_session(SessionId::MAIN);
        self.cx.tree.set_held_modifiers(mods);
    }

    /// A finger's or a pen's, to the panel or the device it went down on.
    pub fn touch(&mut self, e: &abi::Event) {
        let id = TOUCH_IDS + e.id;
        let kind = match e.down {
            abi::TOUCH_PRESS => InputKind::Press,
            abi::TOUCH_MOVE => InputKind::Move,
            abi::TOUCH_RELEASE => InputKind::Release,
            _ => InputKind::Cancel,
        };
        let at = if let Some(i) = self.sys.touches.iter().position(|t| t.0 == id) {
            let s = self.sys.touches[i].1;
            if matches!(kind, InputKind::Release | InputKind::Cancel) {
                self.sys.touches.remove(i);
            }
            s
        } else {
            let win = WinId(e.win);
            if kind == InputKind::Press {
                if self.is_blocked(win) {
                    return;
                }
                self.sys.typing = win;
            }
            let p = self.panel_rect();
            let s = if win != WinId::MAIN {
                self.sys.natives.session_of(win)
            } else if p.w > 0.0 && e.x >= p.x {
                self.panel_session
            } else {
                SessionId::MAIN
            };
            if kind == InputKind::Press {
                self.sys.touches.push((id, s));
            }
            s
        };
        let device = if e.pen != 0 { PointerDevice::Stylus } else { PointerDevice::Touch };
        let t = self.script_seconds();
        self.push(at, kind, id, e.x, e.y, t, device);
    }

    pub fn active(&mut self, active: bool, suspended: bool) {
        let st = if suspended { Life::Suspended } else if active { Life::Active } else { Life::Inactive };
        rdil_ui::desktop::set_lifecycle(&mut self.cx, st);
    }
}
