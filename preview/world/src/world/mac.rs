//! The preview's world on the Mac (R12, D73): the shell's window and OpenGL context, its
//! input as rdil_preview_abi::linux's structs (the Mac's shell speaks Linux's ABI), and
//! Window elements in windows this world makes itself -- AppKit is the process's, so its
//! own copy of rdil-sys opens them, their GL contexts sharing the shell's. The clipboard
//! is the pasteboard, which is the process's too. Popups stay drawn over the device, as in
//! the other previews.

use super::*;
use rdil_core::keys;
use rdil_host_macos::input::Pointer;
use rdil_host_macos::windows::{Natives, blocked};
use rdil_preview_abi::linux as abi;
use rdil_render::gpu;
use rdil_sys::macos::appkit::{self as ak, Event as AkEvent, Surface as AkSurface, ViewId};
use rdil_ui::ItemId;
use rdil_ui::desktop::Change;
use rdil_ui::screen::app::State as Life;

pub use rdil_host_macos::write_bmp;

/// Contacts of a trackpad's gestures, clear of the ids the scripted gestures use.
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
    /// Window elements in windows of their own
    natives: Natives,
    /// the editor the input method composes for
    ime_target: Option<ItemId>,
    /// the window last typed or pressed in (0: the shell's)
    typing: ViewId,
}

pub struct Surface {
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

    pub(super) fn surface(&self, _opt: &Options) -> Option<Surface> {
        if self.info.native == abi::NATIVE_COCOA && self.info.native_display != 0 {
            // SAFETY: the shell's main context, which outlives this world (the shell lets
            // the world go before it closes its window); the world's own windows' contexts
            // share its objects, so they draw with the textures made in it.
            unsafe { ak::set_gl_share(self.info.native_display as *mut core::ffi::c_void) };
        }
        match ak::load_gl() {
            Ok(g) => gpu::gl::set_gl(g),
            Err(e) => {
                println!("rdil-preview: OpenGL: {e}");
                return None;
            }
        }
        gpu::init().then_some(Surface { fb_h: self.info.fb_h })
    }
}

impl Surface {
    pub fn description(&self) -> String {
        "OpenGL".to_string()
    }

    pub fn resize(&mut self, _w: i32, _h: i32) {}

    pub fn begin(&mut self, w: i32, h: i32, r: f32, g: f32, b: f32) -> bool {
        self.fb_h = h;
        gpu::gl::gl_begin(w, h, r, g, b, 1.0)
    }

    pub fn render(&mut self, dl: &DrawList, w: i32, h: i32) {
        gpu::render(dl, w, h);
    }

    pub fn read(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
        gpu::gl::gl_read_rgb(self.fb_h, x, y, w, h)
    }

    /// The shell flushes after the call.
    pub fn present(&mut self) {}
}

impl Drop for Surface {
    fn drop(&mut self) {
        // everything the renderer made, out of the context that stays
        gpu::shutdown();
    }
}

/// The shell's calls, for drags out.
static SHELL: std::sync::OnceLock<&'static abi::Host> = std::sync::OnceLock::new();

/// An Automatic drag leaving the screen, through the shell's view (it has the press).
fn drag_out(_tree: &mut rdil_ui::item::Tree, out: &rdil_ui::drop::DragOut) -> bool {
    let Some(host) = SHELL.get() else { return false };
    let mut data: Vec<(String, Vec<u8>)> = out.data.iter().map(|(m, b)| (m.clone(), b.as_bytes().to_vec())).collect();
    if !out.urls.is_empty() {
        data.push(("text/uri-list".to_string(), out.urls.iter().map(|u| format!("{u}\r\n")).collect::<String>().into_bytes()));
    }
    let items: Vec<abi::ClipItem> = data.iter().map(|(m, d)| abi::ClipItem { mime: m.as_ptr(), mime_len: m.len(), data: d.as_ptr(), data_len: d.len() }).collect();
    // SAFETY: the shell's call; the list and what it points at are alive for it.
    !items.is_empty() && unsafe { (host.drag_out)(items.as_ptr(), items.len(), u32::from(out.supported & 2 != 0)) != 0 }
}

/// The pasteboard, drags out, and Window elements as windows of this world's own.
pub(super) fn install(cx: &mut Cx, window: &Window) -> State {
    let _ = SHELL.set(window.host);
    rdil_ui::screen::clipboard::HOST.set(|| Box::new(rdil_host_macos::clipboard::Clipboard));
    cx.tree.set_drag_out_host(Some(drag_out));
    let natives = Natives::new(AkSurface::Gl);
    natives.install(cx, false);
    State { touches: Vec::new(), natives, ime_target: None, typing: ViewId::MAIN }
}

/// A drag over a window whose content root is `root`; whether it would be taken.
fn drag_over_root(tree: &mut rdil_ui::item::Tree, root: Option<ItemId>, x: f32, y: f32) -> bool {
    tree.external_drag_in(root);
    let at = rdil_ui::Vec2::new(x, y);
    if tree.external_drag_active() {
        tree.external_drag_move(at);
    } else {
        tree.external_drag_enter(at);
    }
    tree.external_drag_over(at)
}

impl World {
    pub(super) fn close_windows(&mut self) {
        self.sys.natives.destroy_all(&mut self.cx);
        // what the windows' views heard, gone with them
        let _ = ak::take_events();
    }

    pub(super) fn uninstall(&mut self) {
        self.cx.tree.set_drag_out_host(None);
        // SAFETY: the shell's call; null: no editor.
        unsafe { (self.window.host.set_ime)(std::ptr::null()) };
    }

    /// What this world's own windows (Window elements) heard since the last frame.
    fn own_windows_input(&mut self) {
        let t = self.script_seconds();
        for e in ak::take_events() {
            match e {
                AkEvent::Button { view, .. } | AkEvent::Move { view, .. } | AkEvent::Exit { view } | AkEvent::Wheel { view, .. } | AkEvent::DoubleClick { view, .. } | AkEvent::Touch { view, .. } => {
                    if matches!(e, AkEvent::Button { down: true, .. }) {
                        if blocked(&self.cx, &self.sys.natives, view) {
                            continue;
                        }
                        self.sys.typing = view;
                    }
                    let session = self.sys.natives.session_of(view);
                    let Some(w) = self.sys.natives.input(view) else { continue };
                    match rdil_host_macos::input::pointer(w, &e, t) {
                        Pointer::Side(back, down) => self.key_in(view, down, if back { keys::Key_Back } else { keys::Key_Forward }, 0, "", false),
                        Pointer::Touch(ev) => {
                            self.cx.tree.use_session(session);
                            self.cx.tree.push_input(ev);
                            self.cx.tree.use_session(SessionId::MAIN);
                        }
                        Pointer::Fed | Pointer::Not => {}
                    }
                    self.had_input = true;
                }
                AkEvent::Key { view, down, code, bare, text, flags, repeat } => {
                    let (mut k, keypad) = rdil_host_macos::keys::dil_key(code, &bare);
                    let mut mods = rdil_host_macos::keys::dil_mods(flags);
                    if k == 0 {
                        continue;
                    }
                    if keypad {
                        mods |= keys::KeypadModifier;
                    }
                    if k == keys::Key_Tab && mods & keys::ShiftModifier != 0 {
                        k = keys::Key_Backtab;
                    }
                    mods = keys::from_host(mods);
                    if rdil_host_macos::input::is_back_shortcut(k, mods) {
                        (k, mods) = (keys::Key_Back, 0);
                    }
                    self.key_in(view, down, k, mods, &text, repeat);
                }
                AkEvent::DragOver { view, x, y } => {
                    let root = self.content_root(view);
                    let accept = !blocked(&self.cx, &self.sys.natives, view) && drag_over_root(&mut self.cx.tree, root, x, y);
                    ak::set_drag_verdict(accept);
                    self.had_input = true;
                }
                AkEvent::DragExit { .. } => self.drag_leave(),
                AkEvent::Drop { view, x, y, files, text } => {
                    let root = self.content_root(view);
                    self.cx.tree.external_drag_in(root);
                    self.cx.tree.external_drag_drop(rdil_ui::Vec2::new(x, y), &files, &text);
                    self.had_input = true;
                }
                _ => {}
            }
        }
    }

    fn key_in(&mut self, view: ViewId, down: bool, key: i32, mods: i32, text: &str, repeat: bool) {
        if down && blocked(&self.cx, &self.sys.natives, view) {
            return;
        }
        self.sys.typing = view;
        self.had_input = true;
        self.cx.tree.use_session(self.sys.natives.session_of(view));
        self.cx.tree.key(down, key, mods, text, repeat);
        self.cx.tree.use_session(SessionId::MAIN);
    }

    /// After the main window's frame: each Window element's own window, at the device's
    /// scale; then the pointer's shape and the input method, which follow the frame.
    pub(super) fn draw_windows(&mut self, _t: f64) {
        self.own_windows_input();
        if let Some(screen) = self.screen.as_deref_mut()
            && self.sys.natives.any()
        {
            let bg = rdil_ui::screen::window_look(&self.cx).window;
            let scale = self.desktop.scale();
            if self.sys.natives.draw(&mut self.cx, screen, self.dt as f32, bg, self.window.info.scale, scale, false) {
                self.had_input = true;
            }
            rdil_render::font::set_frame_scale(scale);
            // the shell's context again: its frame is drawn and not yet shown
            // SAFETY: the shell's call.
            unsafe { (self.window.host.child_make_current)(0) };
        }
        // the shape this frame's hover pass found, of the side the pointer is on
        let p = self.panel_rect();
        let on_panel = p.w > 0.0 && self.mouse.valid && self.mouse.x >= p.x;
        self.cx.tree.use_session(if on_panel { self.panel_session } else { SessionId::MAIN });
        let shape = self.cx.tree.cursor_shape();
        self.cx.tree.use_session(SessionId::MAIN);
        // SAFETY: the shell's call.
        unsafe { (self.window.host.child_set)(0, abi::SET_CURSOR, shape, 0, 0, 0, std::ptr::null(), 0) };
        // the editor with focus, for the input method
        for (id, n) in self.cx.tree.take_ime_notices() {
            match n {
                rdil_ui::textinput::ImeNotice::Show => self.sys.ime_target = Some(id),
                rdil_ui::textinput::ImeNotice::Hide => {
                    if self.sys.ime_target == Some(id) {
                        self.sys.ime_target = None;
                        self.cx.tree.ime(id, false, "");
                    }
                }
                rdil_ui::textinput::ImeNotice::Update { .. } => {}
            }
        }
        let context = self.sys.ime_target.and_then(|id| {
            let st = self.cx.tree.ime_state(id)?;
            let caret = self.cx.tree.ime_caret_rect(id);
            let byte = |cp: i32| st.text.char_indices().nth(cp.max(0) as usize).map_or(st.text.len(), |(i, _)| i);
            let password = st.echo_mode != rdil_ui::textinput::EchoMode::Normal;
            Some((caret, if password { String::new() } else { st.text.clone() }, byte(st.sel_end), byte(st.sel_start), st.input_method_hints, password))
        });
        let ime = context.as_ref().map(|(c, text, cursor, anchor, hints, password)| abi::Ime { caret_x: c.x, caret_y: c.y, caret_w: c.w, caret_h: c.h, text: text.as_ptr(), len: text.len(), cursor: *cursor, anchor: *anchor, hints: *hints, password: (*password).into() });
        // SAFETY: the shell's call; the struct and its text are alive for it.
        unsafe { (self.window.host.set_ime)(ime.as_ref().map_or(std::ptr::null(), std::ptr::from_ref)) };
    }

    fn content_root(&self, view: ViewId) -> Option<ItemId> {
        self.sys.natives.content_root(&self.cx, view)
    }

    pub fn ime(&mut self, commit: bool, text: &str) {
        if let Some(id) = self.sys.ime_target {
            self.had_input = true;
            self.cx.tree.use_session(self.sys.natives.session_of(self.sys.typing));
            self.cx.tree.ime(id, commit, text);
            self.cx.tree.use_session(SessionId::MAIN);
        }
    }

    pub fn ime_delete(&mut self, _before: usize, _after: usize) {}

    /// A drag from another app (or one of ours) over the shell's window.
    pub fn drag_over(&mut self, _win: u32, x: f32, y: f32, _mimes: &[String]) {
        let accept = !blocked(&self.cx, &self.sys.natives, ViewId::MAIN) && drag_over_root(&mut self.cx.tree, None, x, y);
        self.had_input = true;
        // SAFETY: the shell's call.
        unsafe { (self.window.host.drag_accept)(accept.into()) };
    }

    pub fn drag_leave(&mut self) {
        self.cx.tree.external_drag_leave();
        self.had_input = true;
    }

    pub fn dropped(&mut self, _win: u32, x: f32, y: f32, data: &[(String, Vec<u8>)]) {
        let of = |m: &str| data.iter().find(|d| d.0 == m).map(|d| String::from_utf8_lossy(&d.1).into_owned());
        let files: Vec<String> = of("text/uri-list").map_or_else(Vec::new, |l| l.lines().filter_map(|u| u.trim().strip_prefix("file://").map(str::to_string)).collect());
        let text = if files.is_empty() { of("text/plain").unwrap_or_default() } else { String::new() };
        self.cx.tree.external_drag_in(None);
        self.cx.tree.external_drag_drop(rdil_ui::Vec2::new(x, y), &files, &text);
        self.had_input = true;
    }

    pub fn drag_ended(&mut self, taken: bool, moved: bool) {
        self.cx.tree.drag_out_ended_action(if !taken { 0 } else if moved { 2 } else { 1 });
        self.had_input = true;
    }

    pub fn window_is(&mut self, info: abi::Info) {
        self.window.info = info;
        if (info.fb_w, info.fb_h) != (self.fb_w, self.fb_h) {
            self.fb_w = info.fb_w;
            self.fb_h = info.fb_h;
            self.surface.resize(info.fb_w, info.fb_h);
        }
    }

    /// The mouse over the shell's window since the last call.
    #[allow(clippy::too_many_arguments)]
    pub fn pointer(&mut self, _win: u32, flags: u32, at: (f32, f32), valid: bool, wheel: (f32, f32), changes: &[abi::Change]) {
        let blocked = blocked(&self.cx, &self.sys.natives, ViewId::MAIN);
        let changes = changes.iter().map(|c| Change { down: c.down != 0, x: c.x, y: c.y, button: c.button as u8, mods: c.mods }).filter(|c| !(blocked && c.down));
        if flags & abi::POINTER_LEFT != 0 {
            self.had_input = true;
        }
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
    }

    /// A key for the screen -- never F5 or F12, which are the preview's own. Escape goes
    /// to the screen too; the preview closes only if nothing accepted it.
    pub fn key(&mut self, _win: u32, down: bool, key: i32, mods: i32, text: &str, repeat: bool) {
        self.sys.typing = ViewId::MAIN;
        let refused = down && blocked(&self.cx, &self.sys.natives, ViewId::MAIN);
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

    /// A trackpad's touch points, to the panel or the device they went down on.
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
            if kind == InputKind::Press && blocked(&self.cx, &self.sys.natives, ViewId::MAIN) {
                return;
            }
            let p = self.panel_rect();
            let s = if p.w > 0.0 && e.x >= p.x { self.panel_session } else { SessionId::MAIN };
            if kind == InputKind::Press {
                self.sys.touches.push((id, s));
            }
            s
        };
        let t = self.script_seconds();
        self.push(at, kind, id, e.x, e.y, t, PointerDevice::Touch);
    }

    pub fn active(&mut self, active: bool, suspended: bool) {
        let st = if suspended { Life::Suspended } else if active { Life::Active } else { Life::Inactive };
        rdil_ui::desktop::set_lifecycle(&mut self.cx, st);
    }
}
