//! The preview's world (dil_preview.cpp's App and its loop): a phone simulated in the
//! shell's window -- the device's screen laid out in dp at the preset's density, scaled by
//! a zoom that never touches the layout -- with the panel beside it, the scripted run a
//! check plays, and the shots.
//!
//! One context: the previewed screen runs in the main input session, the panel in one of
//! its own (D69), so a drag on one never drains what was queued for the other.

use crate::bridge::{self, Cmd, Data};
use crate::preview_fonts::DeviceFont;
use crate::inspect;
use crate::options::{Gesture, Options};
use crate::presets::{self, PRESETS};
use crate::preview_panel::{BuildError, LogRow, PreviewPanel};
use rdil_ui::desktop::{Desktop, Insets, MouseState, PointerInput};
use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Vec2};
use rdil_ui::input::{InputEvent, InputKind, PointerDevice};
use rdil_ui::registry::{AnyComponent, Entry, GlobalEntry};
use rdil_ui::values::{Ctx, SessionId};
use rdil_ui::{Component, Cx, Rect};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

// The window, the graphics device and what only one system has: win.rs on Windows (the
// preview's messages with it), linux.rs on Linux, mac.rs on the Mac.
#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as sys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as sys;
pub use sys::Window;
use sys::Surface;

const PAD: f32 = 12.0;
/// What the device is cleared to around the layout, and the bands the system covers.
const DEVICE_BG: u32 = 0xFF12120F;
const BAND: u32 = 0x1AFFFFFF;
const OUTLINE: u32 = 0xFF69695A;
const PICK: u32 = 0xFFFFC878;

/// What a frame left for the shell.
pub enum Step {
    GoOn,
    Exit(i32),
}

pub struct World {
    pub window: Window,
    /// what only this system keeps
    sys: sys::State,
    opt: Options,
    pub cx: Cx,
    surface: Surface,
    fb_w: i32,
    fb_h: i32,
    registry: &'static [Entry],
    globals: &'static [GlobalEntry],
    entry: usize,
    screen: Option<Box<dyn AnyComponent>>,
    listener: Option<u32>,
    panel: Option<PreviewPanel>,
    build_error: Option<BuildError>,
    panel_session: SessionId,
    dl_device: DrawList,
    dl_panel: DrawList,
    dl_error: DrawList,
    desktop: Desktop,

    preset: usize,
    landscape: bool,
    zoom: f32,
    zoom_asked: f32,
    show_panel: bool,
    panel_w: f32,
    device: Rect,

    mouse: PointerInput,
    mouse_state: MouseState,
    panel_mouse: MouseState,
    mouse_down: bool,
    mouse_at: (f32, f32),
    /// 0 none, 1 the device, 2 the panel: where a press went, until it is let go
    captured: u8,
    key_f5: bool,
    key_f12: bool,
    key_escape: bool,
    escape_serial: u32,

    gestures: Vec<Gesture>,
    gesture_next: usize,
    gesture_frame: i32,
    gesture_start: f64,
    gestures_go: bool,
    tap_released: bool,
    key_serial: u32,
    key_accepted: bool,

    font: DeviceFont,
    font_px: i32,

    log: Rc<RefCell<Vec<String>>>,
    inspect: bool,
    picked: i32,
    pick_follows: bool,

    started: Instant,
    last_frame: f64,
    pacer: rdil_core::pacing::FramePacer,
    dt: f64,
    script_clock: f64,
    frame: i32,
    drawn: i64,
    refits: i32,
    settle: i32,
    set_delay: f64,
    frame_ms: Vec<f32>,
    frame_ms_last: f32,
    frame_ms_worst: f32,
    /// what the frame just drawn asked of the next (DIL's FrameWants): now, or at a time
    wants_next: bool,
    wants_at: f64,
    /// frames a host that listened would have drawn, and frames that asked for the next
    needed: i64,
    asked: i64,
    /// a character a frame: '.' idle, 'd' a deadline or input, 'n' asked for
    need_log: Vec<u8>,
    /// the preview changed something itself; input reached the screen this frame
    poked: bool,
    had_input: bool,
    last_device: Rect,

    pub build_failed: bool,
    pub build_log: String,
    pub building: bool,
    pub reload_note: String,
    pub watching: bool,
    pub watch_count: i32,
    pub requests: u32,
    reload_count: i32,
    reload_shot_wait: i32,
    title: String,
    /// --edit-layout: the layout editor's canvas, shown in the screen's place
    canvas: Option<Box<dyn AnyComponent>>,
    /// --layout: the screen it was last put into (set_component counts them), the files'
    /// times when last read, and when they were last looked at
    screen_serial: u32,
    layout_shown_in: u32,
    layout_at: (Option<std::time::SystemTime>, Option<std::time::SystemTime>),
    layout_checked: f64,
    layout_told_no_host: bool,
}

fn now_seconds(started: Instant) -> f64 {
    started.elapsed().as_secs_f64()
}

impl World {
    /// The world up on the shell's window. Err: the exit code (a `--list`, a bad argument, no device).
    pub fn start(window: Window, args: &[String], handover: &str, registry: &'static [Entry], globals: &'static [GlobalEntry]) -> Result<World, i32> {
        let mut opt = match crate::options::parse(args) {
            Ok(o) => o,
            Err(why) => {
                if !why.is_empty() {
                    println!("{why}");
                }
                print!("{}", crate::options::USAGE);
                return Err(2);
            }
        };
        // the requests' log from the start: the screen's first requests are in it too
        bridge::hook_request_log();
        // a reload starts the screen and the device the old world showed
        let kept = Kept::read(handover);
        if let Some(k) = &kept {
            opt.want = k.component.clone();
        }
        if opt.list {
            println!("components compiled in:");
            for e in registry {
                println!("  {:<24} {}", e.name, e.file);
            }
            println!("device presets:");
            for (i, p) in PRESETS.iter().enumerate() {
                println!("  {i}  {:<24} {:4} x {:4} @ {:3} dpi   insets {}/{}/{}/{}", p.name, p.w, p.h, p.dpi, p.insets[0], p.insets[1], p.insets[2], p.insets[3]);
            }
            return Err(0);
        }
        if registry.is_empty() {
            println!("rdil-preview: no components were compiled in");
            return Err(1);
        }
        let entry = if opt.want.is_empty() {
            Some(0)
        } else {
            rdil_ui::registry::pick(registry, &opt.want).and_then(|e| registry.iter().position(|x| std::ptr::eq(x, e)))
        };
        let Some(entry) = entry else {
            println!("rdil-preview: no component called '{}'. Try --list.", opt.want);
            return Err(1);
        };
        let mut preset = 0;
        if !opt.device.is_empty() {
            match presets::find(&opt.device) {
                Some(i) => preset = i,
                None => {
                    println!("rdil-preview: no device preset '{}'. Try --list.", opt.device);
                    return Err(1);
                }
            }
        }

        let zoom_cli = opt.zoom.max(0.0);
        // The first start: a window big enough to hold the device beside the panel, within
        // the work area. A zoom asked for is kept even if it does not fit; the title says
        // so and --shot lowers it. (A reload keeps the window as it is.)
        if kept.is_none() {
            let (ww, wh) = window.work_area();
            let panel_w = if opt.panel { 340.0 } else { 0.0 };
            let p = &PRESETS[preset];
            let (dw, dh) = if opt.landscape { (p.h as f32, p.w as f32) } else { (p.w as f32, p.h as f32) };
            if opt.zoom <= 0.0 {
                let (aw, ah) = (ww - panel_w - PAD * 2.0 - 80.0, wh - PAD * 2.0 - 80.0);
                opt.zoom = if aw <= 0.0 || ah <= 0.0 { 0.25 } else { (aw / dw).min(ah / dh).min(1.0) };
            }
            let (mut cw, mut ch) = ((dw * opt.zoom + panel_w + PAD * 2.0) as i32, (dh * opt.zoom + PAD * 2.0) as i32);
            if cw > ww as i32 || ch > wh as i32 {
                println!("rdil-preview: zoom {:.3} does not fit the {}x{} work area; the window is clipped to it, and a --shot lowers the zoom to fit", opt.zoom, ww as i32, wh as i32);
            }
            cw = cw.min(ww as i32);
            ch = ch.min(wh as i32).max(400);
            window.place(cw, ch);
        }

        let Some(surface) = window.surface(&opt) else {
            println!("rdil-preview: cannot start a graphics device");
            return Err(1);
        };
        println!("rdil-preview: {}", surface.description());

        // the script's clock counts from the process's start, as DIL's does: --tap-delay
        // and --shot-delay mean the same in both (a reloaded world keeps counting)
        let started = Instant::now().checked_sub(std::time::Duration::from_secs_f64(window.uptime())).unwrap_or_else(Instant::now);
        let mut cx = if opt.frame_time > 0.0 { Cx::manual() } else { Cx::new() };
        rdil_core::PostHost::posted(&mut cx).set_wake(crate::wake_shell);
        crate::dil_init_modules(&mut cx);
        if !opt.settings.is_empty() {
            rdil_ui::settings::open(&mut cx, opt.settings.clone());
        }
        rdil_ui::screen::platform::set_os_override(&mut cx, opt.os);
        for d in crate::ASSET_ROOTS {
            rdil_ui::desktop::add_asset_root(d);
        }
        rdil_ui::pictures::set_asset_reader(Some(rdil_ui::desktop::read_asset));
        cx.tree.set_paint_caching(!opt.no_paint_cache);
        cx.tree.set_dynamic_paint_caching(!opt.no_dynamic_paint_cache);
        cx.tree.set_paint_check(opt.check_paint);
        cx.tree.set_incremental_layout(!opt.no_incremental_layout);
        cx.tree.set_layout_check(opt.check_layout);
        let sys = sys::install(&mut cx, &window);
        let panel_session = cx.tree.new_session();

        let mut desktop = Desktop::default();
        desktop.font_scale = opt.font_scale;
        desktop.dark = opt.dark;

        let font = DeviceFont { cli: opt.font.clone(), serial: opt.serial.clone(), may_pull: opt.font_pull, ..DeviceFont::default() };
        let (fb_w, fb_h) = window.client_size();
        let gestures = std::mem::take(&mut opt.gestures);
        let set_delay = opt.set_delay;
        let mut world = World {
            window,
            sys,
            cx,
            surface,
            fb_w,
            fb_h,
            registry,
            globals,
            entry,
            screen: None,
            listener: None,
            panel: None,
            build_error: None,
            panel_session,
            dl_device: DrawList::new(),
            dl_panel: DrawList::new(),
            dl_error: DrawList::new(),
            desktop,
            preset,
            landscape: opt.landscape,
            zoom: opt.zoom.max(0.0),
            zoom_asked: zoom_cli,
            show_panel: opt.panel,
            panel_w: 340.0,
            device: Rect::default(),
            mouse: PointerInput { all_buttons: true, wheel_mods: -1, log_buttons: opt.log_input, ..PointerInput::default() },
            mouse_state: MouseState::default(),
            panel_mouse: MouseState::default(),
            mouse_down: false,
            mouse_at: (0.0, 0.0),
            captured: 0,
            key_f5: false,
            key_f12: false,
            key_escape: false,
            escape_serial: 0,
            gestures,
            gesture_next: 0,
            gesture_frame: 0,
            gesture_start: 0.0,
            gestures_go: false,
            tap_released: false,
            key_serial: 0,
            key_accepted: false,
            font,
            font_px: 0,
            log: Rc::new(RefCell::new(Vec::new())),
            inspect: true,
            picked: -1,
            pick_follows: true,
            started,
            last_frame: 0.0,
            pacer: rdil_core::pacing::FramePacer::new(),
            dt: 0.0,
            script_clock: 0.0,
            frame: 0,
            drawn: 0,
            refits: 0,
            settle: 0,
            set_delay,
            frame_ms: Vec::new(),
            frame_ms_last: 0.0,
            frame_ms_worst: 0.0,
            wants_next: false,
            wants_at: f64::INFINITY,
            needed: 0,
            asked: 0,
            need_log: Vec::new(),
            poked: true,
            had_input: false,
            last_device: Rect::default(),
            build_failed: false,
            build_log: String::new(),
            building: false,
            reload_note: String::new(),
            watching: opt.watching,
            watch_count: 0,
            requests: 0,
            reload_count: 0,
            reload_shot_wait: -1,
            title: String::new(),
            canvas: None,
            screen_serial: 0,
            layout_shown_in: 0,
            layout_at: (None, None),
            layout_checked: -1.0,
            layout_told_no_host: false,
            opt,
        };
        if let Some(k) = &kept {
            world.preset = k.preset.min(PRESETS.len() - 1);
            world.landscape = k.landscape;
            world.zoom = k.zoom;
            world.show_panel = k.panel;
            world.inspect = k.inspect;
            world.watching = k.watching;
            world.reload_count = k.reloads + 1;
        }
        world.font.resolve(world.preset);
        if !world.opt.font.is_empty() && world.font.path.is_empty() {
            println!("rdil-preview: cannot read {}", world.opt.font);
        }
        world.set_component(entry);
        if let Some(k) = &kept {
            let c = world.device_ctx();
            world.reload_note = inspect::restore(&mut world.cx, &c, world.screen.as_mut(), globals, &k.values);
            println!("rdil-preview: reloaded: {}", world.reload_note);
            if !world.opt.shot_each_reload.is_empty() {
                world.reload_shot_wait = 4;
            }
        } else if world.set_delay <= 0.0 {
            world.apply_sets();
        }
        if !world.opt.edit_layout.is_empty() {
            world.start_editor()?;
        }
        let e = &registry[entry];
        println!("rdil-preview: {} from {}", e.name, e.file);
        Ok(world)
    }

    /// What the next world takes over: the screen, the device, the zoom, the values.
    pub fn stop(mut self) -> String {
        let k = Kept {
            component: self.registry[self.entry].name.to_string(),
            preset: self.preset,
            landscape: self.landscape,
            zoom: self.zoom,
            panel: self.show_panel,
            inspect: self.inspect,
            watching: self.watching,
            reloads: self.reload_count,
            values: inspect::snapshot(&self.cx, self.screen.as_deref(), self.globals),
        };
        self.close_windows();
        if let Some(mut s) = self.screen.take() {
            s.destroy(&mut self.cx);
        }
        if let Some(mut p) = self.panel.take() {
            Component::destroy(&mut p, &mut self.cx);
        }
        self.uninstall();
        bridge::forget_models();
        k.write()
    }

    fn device_w(&self) -> i32 {
        let p = &PRESETS[self.preset];
        if self.landscape { p.h } else { p.w }
    }

    fn device_h(&self) -> i32 {
        let p = &PRESETS[self.preset];
        if self.landscape { p.w } else { p.h }
    }

    fn fit_zoom(&self, avail_w: f32, avail_h: f32) -> f32 {
        if avail_w <= 0.0 || avail_h <= 0.0 {
            return 0.25;
        }
        let z = (avail_w / self.device_w() as f32).min(avail_h / self.device_h() as f32);
        if z > 0.0 { z } else { 0.25 }
    }

    fn panel_rect(&self) -> Rect {
        if !self.show_panel {
            return Rect::default();
        }
        Rect::new(self.fb_w as f32 - self.panel_w, 0.0, self.panel_w, self.fb_h as f32)
    }

    fn script_seconds(&self) -> f64 {
        if self.opt.frame_time > 0.0 { self.script_clock } else { now_seconds(self.started) }
    }

    fn device_ctx(&self) -> Ctx {
        Ctx { scale: self.desktop.scale(), dt: self.dt as f32, bounds: self.device, px: self.zoom.max(0.01), time: self.script_seconds(), session: SessionId::MAIN }
    }

    /// The screen made afresh from the table, and listened to: what it emits goes to the
    /// panel's log.
    fn set_component(&mut self, entry: usize) {
        if let Some(mut s) = self.screen.take() {
            self.cx.tree.use_session(SessionId::MAIN);
            self.cx.tree.cancel_input(now_seconds(self.started));
            s.destroy(&mut self.cx);
        }
        self.entry = entry;
        let mut s = (self.registry[entry].make)(&mut self.cx);
        self.log.borrow_mut().clear();
        rdil_ui::generated::clear_index_errors();
        let log = self.log.clone();
        self.listener = s.reflect_mut().map(|r| {
            r.attach(Rc::new(move |name: &str, args: &[rdil_ui::reflect::Value]| {
                let parts: Vec<String> = args.iter().map(rdil_ui::reflect::value_text).collect();
                let mut l = log.borrow_mut();
                if l.len() > 400 {
                    l.drain(..200);
                }
                l.push(format!("{name}({})", parts.join(", ")));
            }))
        });
        self.screen = Some(s);
        self.screen_serial += 1;
        self.picked = -1;
    }

    /// --edit-layout: the editor started on its document, its canvas made (an app with the
    /// dynamic module only, as DIL's DYNAMIC).
    fn start_editor(&mut self) -> Result<(), i32> {
        #[cfg(rdil_dynamic)]
        {
            let mut canvas: Box<dyn AnyComponent> = Box::new(crate::layout_canvas::LayoutCanvas::new_root(&mut self.cx));
            let host = canvas.reflect_mut().and_then(|r| {
                let t = r.type_info();
                (0..t.elements.len()).find(|&i| t.elements[i].id == "host").and_then(|i| r.element_at(i))
            });
            if let Err(err) = crate::layout_editor::start(&self.opt.edit_layout, &self.opt.layout_data) {
                println!("dil-preview: --edit-layout: {err}");
                return Err(1);
            }
            crate::layout_editor::with(|e| e.host = host);
            self.canvas = Some(canvas);
            println!("dil-preview: editing {}", self.opt.edit_layout);
            if !self.opt.edit_do.is_empty() {
                crate::layout_editor::script(&self.opt.edit_do);
            }
            Ok(())
        }
        #[cfg(not(rdil_dynamic))]
        {
            println!("dil-preview: --edit-layout: a data layout needs an app with the dynamic module (rdilc --module dynamic): only its preview has the builder and the kinds a document names");
            Err(1)
        }
    }

    /// --layout: each frame, before the screen builds, a new screen (a reload, another
    /// component) gets the layout again, and so does a save of either file.
    fn poll_layout(&mut self) {
        if self.opt.layout.is_empty() || self.screen.is_none() {
            return;
        }
        let mtime = |p: &str| if p.is_empty() { None } else { std::fs::metadata(p).and_then(|m| m.modified()).ok() };
        let now = now_seconds(self.started);
        let mut changed = self.screen_serial != self.layout_shown_in;
        if now - self.layout_checked >= 0.25 {
            self.layout_checked = now;
            let at = (mtime(&self.opt.layout), mtime(&self.opt.layout_data));
            changed |= at != self.layout_at;
            self.layout_at = at;
        }
        if changed {
            self.apply_layout();
        }
    }

    fn apply_layout(&mut self) {
        use rdil_ui::dynamic as dy;
        self.layout_shown_in = self.screen_serial;
        let Some(root) = self.screen.as_ref().map(|s| s.root()) else { return };
        // the first Host in the screen, depth first
        let mut stack = vec![root];
        let mut host = None;
        while let Some(it) = stack.pop() {
            if self.cx.tree.is_host(it) {
                host = Some(it);
                break;
            }
            if let Some(n) = self.cx.tree.get(it) {
                stack.extend(n.kids().iter().rev().copied());
            }
        }
        let Some(host) = host else {
            if !self.layout_told_no_host {
                println!("dil-preview: --layout: this screen has no Host {{ }} to show it in");
            }
            self.layout_told_no_host = true;
            return;
        };
        self.layout_told_no_host = false;
        // --layout-data: an object whose members become the store's keys, an array member a list
        if !self.opt.layout_data.is_empty() {
            match std::fs::read(&self.opt.layout_data).map_err(|_| "cannot read it".to_string()).and_then(|t| rdil_json::parse_with(&t, rdil_json::Options::default()).map_err(|e| e.message.to_string())) {
                Ok(v) if v.is_object() => {
                    let st = dy::store();
                    let mut st = st.borrow_mut();
                    for (k, m) in v.members() {
                        if m.is_array() {
                            let l = st.list(k);
                            let n = l.count();
                            l.remove(0, n);
                            for r in m.elements() {
                                l.append(r.clone());
                            }
                        } else {
                            st.set(k, m.clone());
                        }
                    }
                }
                Ok(_) => println!("dil-preview: --layout-data {}: not an object", self.opt.layout_data),
                Err(e) => println!("dil-preview: --layout-data {}: {e}", self.opt.layout_data),
            }
        }
        let Ok(text) = std::fs::read(&self.opt.layout) else {
            println!("dil-preview: --layout {}: cannot read it", self.opt.layout);
            return;
        };
        let mut report = dy::BuildReport::default();
        let t0 = Instant::now();
        let tree = dy::build(&text, &mut report, Some(dy::store()), &dy::BuildLimits::default());
        let name = std::path::Path::new(&self.opt.layout).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        println!("dil-preview: layout {name}: {} ({:.1} ms)", report.summary(), t0.elapsed().as_secs_f64() * 1000.0);
        let Some(tree) = tree else { return }; // a document that does not parse leaves what was shown
        self.cx.tree.set_host_content(host, Some(tree));
        // a reload as --shot-each-reload / --exit-after-reloads count them
        self.reload_count += 1;
        if !self.opt.shot_each_reload.is_empty() {
            self.reload_shot_wait = 4;
        }
    }

    /// --set and --scroll, now.
    fn apply_sets(&mut self) {
        self.poked = true;
        let c = self.device_ctx();
        for kv in std::mem::take(&mut self.opt.sets) {
            let Some((name, value)) = kv.split_once('=') else {
                println!("rdil-preview: --set wants <prop>=<value>, not '{kv}'");
                continue;
            };
            let settable = self.screen.as_ref().and_then(|s| s.reflect()).and_then(|r| r.type_info().find_prop(name)).is_some_and(|p| p.settable);
            if !settable && name.contains('.') {
                inspect::set_global(&mut self.cx, self.globals, name, value);
                continue;
            }
            if inspect::set_property(&mut self.cx, &c, self.screen.as_mut(), name, value) {
                println!("rdil-preview: {name} = {value}");
            } else {
                println!("rdil-preview: no settable property called '{name}'");
            }
        }
        for kv in std::mem::take(&mut self.opt.scrolls) {
            let Some((id, dp)) = kv.split_once('=') else {
                println!("rdil-preview: --scroll wants <id>=<dp>, not '{kv}'");
                continue;
            };
            let it = self.screen.as_ref().and_then(|s| s.reflect()).and_then(|r| r.type_info().find_element(id).and_then(|i| r.element_at(i)));
            match it {
                Some(it) => self.cx.tree.set_scroll_offset(it, dp.parse::<f32>().unwrap_or(0.0) * self.desktop.scale()),
                None => println!("rdil-preview: no ScrollView with the id '{id}'"),
            }
        }
    }

    // ---- input ----

    fn push(&mut self, session: SessionId, kind: InputKind, id: i32, x: f32, y: f32, t: f64, device: PointerDevice) {
        if session == SessionId::MAIN {
            self.had_input = true;
        }
        self.cx.tree.use_session(session);
        self.cx.tree.push_input(InputEvent { kind, id, x, y, time: t, device, button: rdil_ui::input::LEFT_BUTTON, pressure: 1.0, ..InputEvent::default() });
        self.cx.tree.use_session(SessionId::MAIN);
    }

    /// The mouse to the device or the panel: by region on a press, then stuck to that
    /// target until the release, as a real mouse-down captures a window.
    fn feed_input(&mut self, t: f64) {
        let prect = self.panel_rect();
        let inside = |r: Rect, p: (f32, f32)| r.w > 0.0 && p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h;
        for c in std::mem::take(&mut self.mouse.changes) {
            let p = (c.x, c.y);
            if c.down {
                if self.mouse_down {
                    continue;
                }
                self.captured = if inside(prect, p) {
                    2
                } else if inside(self.device, p) {
                    1
                } else {
                    0
                };
                if self.captured == 0 {
                    continue;
                }
                let s = if self.captured == 2 { self.panel_session } else { SessionId::MAIN };
                // the layout editor takes the device's mouse: selection, moves, resizing;
                // "try it" gives taps back to the document
                if self.captured == 1 && crate::layout_editor::takes_mouse() {
                    let scale = self.desktop.scale();
                    crate::layout_editor::press(&mut self.cx, p, scale);
                    self.poked = true;
                } else {
                    self.push(s, InputKind::Press, 0, p.0, p.1, t, PointerDevice::Mouse);
                }
                self.mouse_down = true;
                self.mouse_at = p;
                if self.opt.log_input {
                    println!("[input] f{:<6} press   {:.0},{:.0} -> {}", self.drawn, p.0, p.1, if self.captured == 2 { "panel" } else { "device" });
                }
            } else {
                if !self.mouse_down {
                    continue;
                }
                let s = if self.captured == 2 { self.panel_session } else { SessionId::MAIN };
                if self.captured == 1 && crate::layout_editor::takes_mouse() {
                    let scale = self.desktop.scale();
                    crate::layout_editor::release(&mut self.cx, p, scale);
                    self.poked = true;
                    self.mouse_down = false;
                    self.captured = 0;
                    continue;
                }
                // a palette kind pressed in the panel and let go over the device: dropped
                // there (the panel still hears its release, off itself)
                if self.captured == 2 && inside(self.device, p) && crate::layout_editor::drop_from_panel(&mut self.cx, p) {
                    self.poked = true;
                }
                if p != self.mouse_at {
                    self.push(s, InputKind::Move, 0, p.0, p.1, t, PointerDevice::Mouse);
                    self.mouse_at = p;
                }
                self.push(s, InputKind::Release, 0, p.0, p.1, t, PointerDevice::Mouse);
                if self.opt.log_input {
                    println!("[input] f{:<6} release {:.0},{:.0} -> {}", self.drawn, p.0, p.1, if self.captured == 2 { "panel" } else { "device" });
                }
                self.mouse_down = false;
                self.captured = 0;
            }
        }
        let m = (self.mouse.x, self.mouse.y);
        if self.mouse_down && self.mouse.valid && m != self.mouse_at && self.captured == 1 && crate::layout_editor::takes_mouse() {
            let scale = self.desktop.scale();
            crate::layout_editor::move_to(&mut self.cx, m, scale);
            self.mouse_at = m;
            self.poked = true;
        } else if self.mouse_down && self.mouse.valid && m != self.mouse_at {
            let s = if self.captured == 2 { self.panel_session } else { SessionId::MAIN };
            self.push(s, InputKind::Move, 0, m.0, m.1, t, PointerDevice::Mouse);
            self.mouse_at = m;
        } else if !self.mouse_down && self.mouse.valid {
            // hovering: whichever of the two is under it hears it
            let s = if inside(prect, m) { self.panel_session } else { SessionId::MAIN };
            self.cx.tree.use_session(s);
            self.cx.tree.hover(m.0, m.1, t);
            self.cx.tree.use_session(SessionId::MAIN);
        }
        if self.mouse.wheel_x != 0.0 || self.mouse.wheel_y != 0.0 {
            let s = if inside(self.device, m) {
                Some(SessionId::MAIN)
            } else if inside(prect, m) {
                Some(self.panel_session)
            } else {
                None
            };
            if let Some(s) = s {
                self.cx.tree.use_session(s);
                self.cx.tree.wheel(m.0, m.1, self.mouse.wheel_x, self.mouse.wheel_y, t);
                self.cx.tree.use_session(SessionId::MAIN);
            }
            self.mouse.wheel_x = 0.0;
            self.mouse.wheel_y = 0.0;
        }
        let _ = (&self.mouse_state, &self.panel_mouse);
        self.play_gesture(t);
    }

    /// --tap, --swipe and the rest, one after another, as touches with ids of their own.
    fn play_gesture(&mut self, t: f64) {
        if !self.gestures_go || self.gesture_next >= self.gestures.len() || self.device.w <= 0.0 {
            return;
        }
        let gs = self.gestures[self.gesture_next].clone();
        let id = 1 + self.gesture_next as i32;
        let (dx, dy, z) = (self.device.x, self.device.y, self.zoom);
        let at = |p: (f32, f32)| (dx + p.0 * z, dy + p.1 * z);
        self.gesture_frame += 1;
        let f = self.gesture_frame;
        if f < 1 {
            return; // resting between gestures
        }
        let touch = PointerDevice::Touch;
        match gs.kind {
            'p' => {
                if f == 1 {
                    self.gesture_start = t;
                }
                let u = if gs.ms > 0.0 { ((t - self.gesture_start) * 1000.0 / gs.ms as f64).min(1.0) } else { 1.0 };
                let span = gs.to.0 + (gs.to.1 - gs.to.0) * u as f32;
                let a = gs.deg * u as f32 * 0.017_453_292;
                let (hx, hy) = (a.cos() * span * 0.5, a.sin() * span * 0.5);
                let c = at(gs.from);
                let (p1, p2) = ((c.0 - hx * z, c.1 - hy * z), (c.0 + hx * z, c.1 + hy * z));
                if f == 1 {
                    self.push(SessionId::MAIN, InputKind::Press, id, p1.0, p1.1, t, touch);
                    self.push(SessionId::MAIN, InputKind::Press, id + 100, p2.0, p2.1, t, touch);
                    return;
                }
                self.push(SessionId::MAIN, InputKind::Move, id, p1.0, p1.1, t, touch);
                self.push(SessionId::MAIN, InputKind::Move, id + 100, p2.0, p2.1, t, touch);
                if u < 1.0 {
                    return;
                }
                self.push(SessionId::MAIN, InputKind::Release, id, p1.0, p1.1, t, touch);
                self.push(SessionId::MAIN, InputKind::Release, id + 100, p2.0, p2.1, t, touch);
                println!("rdil-preview: pinched at {:.0},{:.0} from {:.0} to {:.0} px, {:.0} deg, in {:.0} ms", gs.from.0, gs.from.1, gs.to.0, gs.to.1, gs.deg, gs.ms);
                self.gesture_next += 1;
                self.gesture_frame = -6;
            }
            'z' => {
                let st = self.script_seconds();
                if f == 1 {
                    self.gesture_start = st;
                }
                if (st - self.gesture_start) * 1000.0 < gs.ms as f64 {
                    return;
                }
                println!("rdil-preview: waited {:.0} ms", gs.ms);
                self.gesture_next += 1;
                self.gesture_frame = 0;
            }
            'k' => {
                // down two frames in and up two after, as a keyboard's key arrives
                if f == 2 {
                    self.cx.tree.use_session(SessionId::MAIN);
                    self.key_serial = self.cx.tree.key(true, gs.key, gs.mods, &gs.text, false);
                }
                if f == 3 {
                    let s = self.key_serial;
                    if let Some(r) = self.cx.tree.key_results().iter().find(|r| r.serial == s) {
                        self.key_accepted = r.accepted;
                    }
                }
                if f == 4 {
                    self.cx.tree.key(false, gs.key, gs.mods, "", false);
                }
                if f < 8 {
                    return;
                }
                println!("rdil-preview: key {}, {}", gs.name, if self.key_accepted { "accepted" } else { "not accepted" });
                self.gesture_next += 1;
                self.gesture_frame = 0;
            }
            'h' => {
                let p = at(gs.from);
                self.cx.tree.hover(p.0, p.1, t);
                if f < 6 {
                    return;
                }
                println!("rdil-preview: hovering {:.0},{:.0}", gs.from.0, gs.from.1);
                self.gesture_next += 1;
                self.gesture_frame = 0;
            }
            'w' => {
                let p = at(gs.from);
                if f == 2 {
                    self.cx.tree.wheel(p.0, p.1, 0.0, gs.ms, t);
                }
                if f < 6 {
                    return;
                }
                println!("rdil-preview: {:.0} notches at {:.0},{:.0}", gs.ms, gs.from.0, gs.from.1);
                self.gesture_next += 1;
                self.gesture_frame = 0;
            }
            't' => {
                // the press two frames in and the release four after -- or once 0.1 s has
                // passed, so an idle app's slow frames never make it a long press
                let p = at(gs.from);
                if f == 2 {
                    self.push(SessionId::MAIN, InputKind::Press, id, p.0, p.1, t, touch);
                    self.gesture_start = t;
                    self.tap_released = false;
                }
                if f > 2 && !self.tap_released && (f >= 6 || t - self.gesture_start >= 0.1) {
                    self.push(SessionId::MAIN, InputKind::Release, id, p.0, p.1, t, touch);
                    self.tap_released = true;
                }
                if f == 12 {
                    println!("rdil-preview: tapped {:.0},{:.0}", gs.from.0, gs.from.1);
                    self.gesture_next += 1;
                    self.gesture_frame = 0;
                }
            }
            _ => {
                // a swipe: down at `from`, a straight line to `to` over `ms`, up where it ends
                let (a, b) = (at(gs.from), at(gs.to));
                if f == 1 {
                    self.gesture_start = t;
                    self.push(SessionId::MAIN, InputKind::Press, id, a.0, a.1, t, touch);
                    return;
                }
                let u = if gs.ms > 0.0 { ((t - self.gesture_start) * 1000.0 / gs.ms as f64).min(1.0) as f32 } else { 1.0 };
                let p = (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u);
                self.push(SessionId::MAIN, InputKind::Move, id, p.0, p.1, t, touch);
                if u < 1.0 {
                    return;
                }
                self.push(SessionId::MAIN, InputKind::Release, id, p.0, p.1, t, touch);
                println!("rdil-preview: swiped {:.0},{:.0} to {:.0},{:.0} in {:.0} ms", gs.from.0, gs.from.1, gs.to.0, gs.to.1, gs.ms);
                self.gesture_next += 1;
                self.gesture_frame = -6;
            }
        }
    }

    // ---- the frame ----

    /// The device: its rectangle in the window, the metrics it reports, its screen built
    /// and drawn, the inspector's outline over it.
    fn draw_device(&mut self, t: f64) {
        let panel_w = if self.show_panel { self.panel_w } else { 0.0 };
        let avail_w = self.fb_w as f32 - panel_w - PAD * 2.0;
        let avail_h = self.fb_h as f32 - PAD * 2.0;
        if self.zoom <= 0.0 {
            self.zoom = self.fit_zoom(avail_w, avail_h).min(1.0);
        }
        let (w, h) = (self.device_w() as f32 * self.zoom, self.device_h() as f32 * self.zoom);
        self.device = Rect::new(PAD + ((avail_w - w) * 0.5).max(0.0), PAD + ((avail_h - h) * 0.5).max(0.0), w, h);
        let ins = presets::rotated_insets(PRESETS[self.preset].insets, self.landscape);
        self.desktop.set_density(PRESETS[self.preset].dpi);
        self.desktop.set_zoom(self.zoom);
        self.desktop.insets = Insets { left: ins[0], top: ins[1], right: ins[2], bottom: ins[3] };
        self.desktop.screen = self.device;
        self.desktop.push_screen(&mut self.cx, self.device);
        let safe = self.desktop.safe_area(&self.cx, self.device);

        // a right click pins what is under it, so the cursor can go to the panel without
        // the selection sliding away; a left click is a tap on the screen
        let m = (self.mouse.x, self.mouse.y);
        let on_device = self.mouse.valid && m.0 >= self.device.x && m.0 < self.device.x + w && m.1 >= self.device.y && m.1 < self.device.y + h;
        if self.inspect && on_device {
            if self.mouse.right_clicked {
                let hit = inspect::pick_element(&self.cx, self.screen.as_deref(), m);
                if hit >= 0 {
                    self.picked = hit;
                    self.pick_follows = false;
                }
            } else if self.pick_follows {
                self.picked = inspect::pick_element(&self.cx, self.screen.as_deref(), m);
            }
        }
        self.mouse.right_clicked = false;

        self.feed_input(t);

        let scale = self.desktop.scale();
        // everything inside build() measures and draws with the device's face, at the
        // size 16dp comes out at on this preset and this zoom
        let base_px = 16.0 * scale;
        let face = self.font.face;
        rdil_render::font::with(|f| {
            if face.is_some() {
                f.set_default(face, base_px);
            }
            f.set_default_scale(scale);
        });
        self.font_px = (base_px + 0.5) as i32;
        let c = Ctx { scale, dt: self.dt as f32, bounds: safe, px: self.zoom, time: self.script_seconds(), session: SessionId::MAIN };
        self.cx.set_scale(scale);
        let mut dl = std::mem::take(&mut self.dl_device);
        self.cx.begin_drawn_frame(scale, self.device, &mut dl);
        // the colour the app clears to, so the area outside the layout looks like the
        // phone, and the bands the system covers, so the safe area's cost shows
        let d = self.device;
        dl.add_rect_filled(Vec2::new(d.x, d.y), Vec2::new(d.x + d.w, d.y + d.h), DEVICE_BG, Corners::default(), Flush::default());
        if safe.y > d.y {
            dl.add_rect_filled(Vec2::new(d.x, d.y), Vec2::new(d.x + d.w, safe.y), BAND, Corners::default(), Flush::default());
        }
        if safe.y + safe.h < d.y + d.h {
            dl.add_rect_filled(Vec2::new(d.x, safe.y + safe.h), Vec2::new(d.x + d.w, d.y + d.h), BAND, Corners::default(), Flush::default());
        }
        if safe.x > d.x {
            dl.add_rect_filled(Vec2::new(d.x, safe.y), Vec2::new(safe.x, safe.y + safe.h), BAND, Corners::default(), Flush::default());
        }
        if safe.x + safe.w < d.x + d.w {
            dl.add_rect_filled(Vec2::new(safe.x + safe.w, safe.y), Vec2::new(d.x + d.w, safe.y + safe.h), BAND, Corners::default(), Flush::default());
        }
        // --edit-layout: the document being edited, in the screen's place
        if let Some(canvas) = self.canvas.as_mut() {
            crate::layout_editor::build_canvas(&mut self.cx);
            canvas.build(&mut self.cx, &c, &mut dl);
            // --edit-do: a command every other frame once the canvas has laid out, so each
            // one sees what the one before it built
            if self.drawn >= 4 && self.drawn % 2 == 0 {
                let (dx, dy, z) = (self.device.x, self.device.y, self.zoom);
                if crate::layout_editor::script_step(&mut self.cx, scale, &|x, y| (dx + x * z, dy + y * z)) {
                    self.poked = true;
                }
            }
        } else {
            self.poll_layout();
            if let Some(s) = self.screen.as_mut() {
                s.build(&mut self.cx, &c, &mut dl);
            }
        }
        self.cx.end_drawn_frame(self.script_seconds(), &dl);
        let now = self.script_seconds();
        let moved = self.device != self.last_device;
        let due = self.wants_next || self.wants_at <= now || self.had_input || self.poked || moved;
        self.last_device = self.device;
        self.poked = false;
        self.had_input = false;
        match self.cx.frame_wanted_in() {
            Some(ms) if ms <= 0.0 => (self.wants_next, self.wants_at) = (true, f64::INFINITY),
            Some(ms) => (self.wants_next, self.wants_at) = (false, now + ms / 1000.0),
            None => (self.wants_next, self.wants_at) = (false, f64::INFINITY),
        }
        if due {
            self.needed += 1;
        }
        if self.wants_next {
            self.asked += 1;
        }
        if self.need_log.len() < 100_000 {
            self.need_log.push(if self.wants_next {
                b'n'
            } else if due {
                b'd'
            } else {
                b'.'
            });
        }
        if self.canvas.is_some() {
            crate::layout_editor::draw_overlay(&mut self.cx, &mut dl, m, on_device);
        }
        // the picked element, outlined -- never in a shot, which is measured
        else if self.inspect && self.opt.shot.is_empty()
            && let Some((it, _, _)) = inspect::element(self.screen.as_deref(), self.picked)
            && let Some(n) = self.cx.tree.get(it)
        {
            let f = n.frame;
            dl.add_rect(Vec2::new(f.x, f.y), Vec2::new(f.x + f.w, f.y + f.h), PICK, Corners::default(), 1.0);
        }
        dl.add_rect(Vec2::new(d.x, d.y), Vec2::new(d.x + d.w, d.y + d.h), OUTLINE, Corners::default(), 1.0);
        self.surface.render(&dl, self.fb_w, self.fb_h);
        self.dl_device = dl;
        self.drawn += 1;
    }

    /// A failed build leaves the last good screen running underneath, with what the
    /// compiler said drawn over the top half of the device.
    fn draw_build_error(&mut self, t: f64) {
        if !self.build_failed {
            return;
        }
        if self.build_error.is_none() {
            self.build_error = Some(BuildError::new_root(&mut self.cx));
        }
        let r = Rect::new(self.device.x + 10.0, self.device.y + 10.0, self.device.w - 20.0, self.device.h * 0.5);
        let c = Ctx { scale: 1.0, dt: self.dt as f32, bounds: r, px: 1.0, time: t, session: self.panel_session };
        let mut dl = std::mem::take(&mut self.dl_error);
        dl.begin(ClipRect { x0: 0.0, y0: 0.0, x1: self.fb_w as f32, y1: self.fb_h as f32 });
        rdil_render::font::set_frame_scale(1.0);
        rdil_render::font::with(|f| {
            if self.font.face.is_some() {
                f.set_default(self.font.face, 16.0);
            }
        });
        let e = self.build_error.as_mut().expect("made above");
        e.set_message(&mut self.cx, &c, self.build_log.clone());
        Component::build(e, &mut self.cx, &c, &mut dl);
        rdil_render::font::flush_uploads();
        self.surface.render(&dl, self.fb_w, self.fb_h);
        self.dl_error = dl;
    }

    fn frames_readout(&self) -> String {
        let now = self.script_seconds();
        let line1 = if self.wants_next {
            "next frame: asked for".to_string()
        } else if self.wants_at.is_finite() {
            format!("next frame: in {:.0} ms", (self.wants_at - now) * 1000.0)
        } else {
            "next frame: not needed".to_string()
        };
        let last: Vec<u8> = self.need_log.iter().rev().take(60).copied().collect();
        let need = last.iter().filter(|&&c| c != b'.').count();
        let ask = last.iter().filter(|&&c| c == b'n').count();
        let n = self.frame_ms.len().max(1) as f32;
        let avg = self.frame_ms.iter().sum::<f32>() / n;
        let max = self.frame_ms.iter().copied().fold(0.0f32, f32::max);
        format!(
            "{line1}\nlast {}: {need} needed, {ask} asked for the next\nall: {} drawn, {} needed, {} asked\ndevice frame: {:.2} ms; last {} avg {avg:.2}, max {max:.2}; worst {:.2}",
            last.len(),
            self.drawn,
            self.needed,
            self.asked,
            self.frame_ms_last,
            self.frame_ms.len(),
            self.frame_ms_worst
        )
    }

    /// The panel's lists for this frame, worked out before it builds.
    fn panel_data(&mut self) -> Data {
        let screen = self.screen.as_deref();
        let root = screen.map(|s| s.root());
        let nodes = inspect::a11y_nodes(&mut self.cx, root);
        let screen = self.screen.as_deref();
        Data {
            properties: inspect::property_rows(screen),
            globals: inspect::global_rows(&self.cx, self.globals),
            picked_fields: inspect::picked_rows(&self.cx, screen, self.picked),
            log: self.log.borrow().iter().map(|t| LogRow { text: t.clone() }).collect(),
            errors: rdil_ui::generated::index_errors().into_iter().rev().map(|text| LogRow { text }).collect(),
            slots: Vec::new(),
            access: inspect::access_rows(&nodes),
        }
    }

    /// The panel, over the right edge, in a session of its own.
    fn draw_panel(&mut self, t: f64) {
        if !self.show_panel {
            return;
        }
        if self.panel.is_none() {
            self.panel = Some(PreviewPanel::new_root(&mut self.cx));
        }
        let data = self.panel_data();
        // "globals (n)" counts the globals, as DIL's does, not their properties
        let counts = (data.properties.len() as i32, self.globals.len() as i32, data.log.len() as i32, data.errors.len() as i32, data.access.len() as i32);
        bridge::set_data(data);
        let pr = self.panel_rect();
        let c = Ctx { scale: 1.0, dt: self.dt as f32, bounds: pr, px: 1.0, time: t, session: self.panel_session };
        let e = &self.registry[self.entry];
        let p = &PRESETS[self.preset];
        let dens = p.dpi as f32 / 160.0;
        let picked = inspect::picked_info(&self.cx, self.screen.as_deref(), self.picked);
        let font_readout = if self.font.fallback {
            format!("{} needs {}.", p.name, p.font)
        } else {
            format!("{}\n16dp is {} px at this zoom", self.font.path.rsplit(['/', '\\']).next().unwrap_or(""), self.font_px)
        };
        let reload_note = if self.building { "building...".to_string() } else { self.reload_note.clone() };
        let (dw, dh) = (self.device_w(), self.device_h());
        let fps = if self.dt > 0.0 { (1.0 / self.dt).round() } else { 0.0 };
        let frames = self.frames_readout();
        let scale = self.desktop.scale();
        let net = rdil_net::status::status(&mut self.cx);
        let cx = &mut self.cx;
        let pn = self.panel.as_mut().expect("made above");
        pn.set_component_name(cx, &c, e.name.to_string());
        pn.set_component_source(cx, &c, e.file.to_string());
        pn.set_preset_name(cx, &c, p.name.to_string());
        pn.set_zoom_value(cx, &c, self.zoom as f64);
        pn.set_device_readout(cx, &c, format!("{dw} x {dh} px  @ {} dpi", p.dpi));
        pn.set_dp_readout(cx, &c, format!("{:.1} x {:.1} dp", dw as f32 / dens, dh as f32 / dens));
        pn.set_scale_readout(cx, &c, format!("scale {scale:.4} px/dp   (device {dens:.4})"));
        pn.set_frames_readout(cx, &c, frames);
        pn.set_font_readout(cx, &c, font_readout);
        pn.set_font_fallback(cx, &c, self.font.fallback);
        pn.set_landscape_on(cx, &c, self.landscape);
        pn.set_watching_on(cx, &c, self.watching);
        pn.set_build_failed_on(cx, &c, self.build_failed);
        pn.set_reload_note(cx, &c, reload_note);
        pn.set_watch_count(cx, &c, self.watch_count);
        pn.set_fps(cx, &c, fps);
        pn.set_inspect_on(cx, &c, self.inspect);
        pn.set_follow_cursor_on(cx, &c, self.pick_follows);
        pn.set_picked_info(cx, &c, picked);
        pn.set_prop_count(cx, &c, counts.0);
        pn.set_global_count(cx, &c, counts.1);
        pn.set_log_count(cx, &c, counts.2);
        pn.set_error_count(cx, &c, counts.3);
        pn.set_slot_count(cx, &c, 0);
        pn.set_access_count(cx, &c, counts.4);
        pn.set_net_readout(cx, &c, net.summary());
        pn.set_net_simulated(cx, &c, net.simulated);
        pn.set_req_count(cx, &c, bridge::request_count());
        pn.set_req_line(cx, &c, bridge::request_line());
        let (busy, result, headers, body) = bridge::page(|p| (p.busy, p.result.clone(), p.headers.clone(), p.body.clone()));
        pn.set_req_busy(cx, &c, busy);
        pn.set_req_result(cx, &c, result);
        pn.set_req_headers(cx, &c, headers);
        pn.set_req_body(cx, &c, body);
        pn.set_req_log_count(cx, &c, bridge::request_log_count());
        {
            use crate::layout_editor as le;
            let (on, file, dirty, status, interact, key, nodes, errors, actions, undo, redo) = le::with(|e| (e.on, e.file.clone(), e.dirty, e.status.clone(), e.interact, e.key_file.clone(), e.node_paths.len() as i32, e.report.errors.len() as i32, e.actions.len() as i32, !e.undo.is_empty(), !e.redo.is_empty()));
            pn.set_editor_on(cx, &c, on);
            pn.set_editor_file(cx, &c, file);
            pn.set_editor_dirty(cx, &c, dirty);
            pn.set_editor_status(cx, &c, status);
            pn.set_editor_selected(cx, &c, le::selected_text());
            pn.set_editor_node_id(cx, &c, le::node_id());
            pn.set_editor_interact(cx, &c, interact);
            pn.set_editor_key_path(cx, &c, key);
            pn.set_editor_node_count(cx, &c, nodes);
            pn.set_editor_error_count(cx, &c, errors);
            pn.set_editor_action_count(cx, &c, actions);
            pn.set_editor_can_undo(cx, &c, undo);
            pn.set_editor_can_redo(cx, &c, redo);
        }
        let mut dl = std::mem::take(&mut self.dl_panel);
        dl.begin(ClipRect { x0: pr.x, y0: pr.y, x1: pr.x + pr.w, y1: pr.y + pr.h });
        rdil_render::font::set_frame_scale(1.0);
        let face = self.font.face;
        rdil_render::font::with(|f| {
            if face.is_some() {
                f.set_default(face, 16.0);
            }
        });
        self.cx.set_scale(1.0);
        Component::build(pn_again(&mut self.panel), &mut self.cx, &c, &mut dl);
        rdil_render::font::flush_uploads();
        self.cx.tree.use_session(SessionId::MAIN);
        self.surface.render(&dl, self.fb_w, self.fb_h);
        self.dl_panel = dl;
    }

    /// What the panel asked for, done now that the frame is over.
    fn run_commands(&mut self) {
        let c = self.device_ctx();
        for cmd in bridge::take() {
            self.poked = true;
            match cmd {
                Cmd::SetProperty(n, v) => {
                    inspect::set_property(&mut self.cx, &c, self.screen.as_mut(), &n, &v);
                }
                Cmd::SetGlobal(n, v) => {
                    inspect::set_global(&mut self.cx, self.globals, &n, &v);
                }
                Cmd::SetPickedField(n, v) => {
                    inspect::set_picked_field(&mut self.cx, self.screen.as_deref(), self.picked, &n, &v);
                }
                Cmd::PrevComponent => self.set_component((self.entry + self.registry.len() - 1) % self.registry.len()),
                Cmd::NextComponent => self.set_component((self.entry + 1) % self.registry.len()),
                Cmd::PrevPreset => self.preset = (self.preset + PRESETS.len() - 1) % PRESETS.len(),
                Cmd::NextPreset => self.preset = (self.preset + 1) % PRESETS.len(),
                Cmd::ToggleLandscape => self.landscape = !self.landscape,
                Cmd::ZoomOut => {
                    self.zoom = (self.zoom - 0.05).max(0.05);
                    self.zoom_asked = 0.0;
                }
                Cmd::ZoomIn => {
                    self.zoom = (self.zoom + 0.05).min(2.0);
                    self.zoom_asked = 0.0;
                }
                Cmd::ZoomFit => {
                    let panel_w = if self.show_panel { self.panel_w } else { 0.0 };
                    self.zoom = self.fit_zoom(self.fb_w as f32 - panel_w - PAD * 2.0, self.fb_h as f32 - PAD * 2.0);
                    self.zoom_asked = 0.0;
                }
                Cmd::Zoom1to1 => {
                    self.zoom = 1.0;
                    self.zoom_asked = 0.0;
                }
                Cmd::PullFont => {
                    let p = self.preset;
                    if self.font.pull(p) {
                        self.font.resolve(p);
                    }
                }
                Cmd::ClearLog => self.log.borrow_mut().clear(),
                Cmd::ClearErrors => rdil_ui::generated::clear_index_errors(),
                Cmd::ToggleInspect => self.inspect = !self.inspect,
                Cmd::ToggleFollow => self.pick_follows = !self.pick_follows,
                Cmd::ToggleWatch => self.requests |= rdil_preview_abi::REQUEST_TOGGLE_WATCH,
                Cmd::ReloadNow => self.requests |= rdil_preview_abi::REQUEST_RELOAD,
                Cmd::Screenshot => {
                    self.shoot("rdil-preview.bmp", false);
                }
                Cmd::SimulateNet(None) => rdil_net::status::use_real_status(&mut self.cx),
                Cmd::SimulateNet(Some(r)) => rdil_net::status::simulate_status(&mut self.cx, r),
                Cmd::SendRequest => bridge::run_send(&mut self.cx),
                Cmd::CancelRequest => bridge::run_cancel(),
            }
        }
    }

    fn device_fits(&self) -> bool {
        let d = self.device;
        let (x, y, w, h) = ((d.x + 0.5) as i32, (d.y + 0.5) as i32, (d.w + 0.5) as i32, (d.h + 0.5) as i32);
        x >= 0 && y >= 0 && x + w <= self.fb_w && y + h <= self.fb_h
    }

    /// The device's screen (or the whole window) to a BMP.
    fn shoot(&mut self, path: &str, window: bool) -> bool {
        let (x, y, w, h) = if window {
            (0, 0, self.fb_w, self.fb_h)
        } else {
            let d = self.device;
            ((d.x + 0.5) as i32, (d.y + 0.5) as i32, (d.w + 0.5) as i32, (d.h + 0.5) as i32)
        };
        if !window && !self.device_fits() {
            println!("rdil-preview: the device does not fit in the window; lower the zoom or enlarge the window before taking a shot");
            return false;
        }
        let ok = self.surface.read(x, y, w, h).is_some_and(|rgb| sys::write_bmp(path, &rgb, w, h));
        if !ok {
            println!("rdil-preview: cannot write {path}");
            return false;
        }
        if window {
            println!("rdil-preview: wrote {path}  ({w} x {h} px, the whole window)");
        } else {
            println!("rdil-preview: wrote {path}  ({w} x {h} px, zoom {:.3}, scale {:.4} px/dp)", self.zoom, self.desktop.scale());
        }
        true
    }

    fn write_dump(&mut self, path: &str) {
        let mut out = String::new();
        let e = &self.registry[self.entry];
        out.push_str(&format!("component {} ({})\n", e.name, e.file));
        out.push_str(&format!("device {} {}x{} @{}dpi zoom {:.3}\n", PRESETS[self.preset].name, self.device_w(), self.device_h(), PRESETS[self.preset].dpi, self.zoom));
        out.push_str("properties:\n");
        for r in inspect::property_rows(self.screen.as_deref()) {
            out.push_str(&format!("  {} = {}{}\n", r.name, r.value, if r.editable { "" } else { "  (derived)" }));
        }
        out.push_str("globals:\n");
        for r in inspect::global_rows(&self.cx, self.globals) {
            out.push_str(&format!("  {} = {}\n", r.name, r.value));
        }
        out.push_str(&format!("frames: {}\n", self.frames_readout().replace('\n', "; ")));
        if let Some(m) = self.cx.tree.layout_mismatches().first() {
            out.push_str(&format!("layout mismatches: first {m:?}\n"));
        }
        if std::fs::write(path, out).is_err() {
            println!("rdil-preview: cannot write {path}");
        }
    }

    /// One pass: a frame of the device and the panel, then what follows it -- the shots,
    /// the preview's own keys, the title.
    pub fn frame(&mut self) -> Step {
        let t0 = now_seconds(self.started);
        // the face follows the preset, read again outside a frame
        if self.font.resolved_for != Some(self.preset) {
            self.font.resolve(self.preset);
        }
        self.font.load();
        let was = self.gestures_go;
        self.gestures_go = self.set_delay <= 0.0 && self.script_seconds() >= self.opt.tap_delay;
        if self.gestures_go && !was && !self.gestures.is_empty() {
            println!("rdil-preview: gestures start on frame {} ({} clock {:.3} s)", self.drawn, if self.opt.frame_time > 0.0 { "--frame-time" } else { "real" }, self.script_seconds());
        }
        // --frame-time locks the clock so an animation is caught at the same point on the
        // same frame; otherwise the paced interval since the last one
        if let Some(p) = self.window.refresh_period() {
            self.pacer.set_period(p);
        }
        let paced = self.pacer.step(t0, 0.0) as f64;
        self.dt = if self.opt.frame_time > 0.0 { self.opt.frame_time as f64 } else { paced.max(0.0) };
        if self.opt.frame_time > 0.0 {
            self.cx.advance(self.dt * 1000.0);
        }
        self.script_clock += self.dt;
        self.last_frame = t0;
        rdil_core::post::run_posted(&mut self.cx);
        rdil_core::frame::run_frame_tasks(&mut self.cx);
        rdil_core::timer::run_due_timers(&mut self.cx);

        if self.fb_w <= 0 || self.fb_h <= 0 || !self.surface.begin(self.fb_w, self.fb_h, 0.07, 0.07, 0.075) {
            std::thread::sleep(std::time::Duration::from_millis(10));
            return Step::GoOn;
        }
        let t = self.script_seconds();
        let d0 = now_seconds(self.started);
        self.draw_device(t);
        let ms = ((now_seconds(self.started) - d0) * 1000.0) as f32;
        self.frame_ms_last = ms;
        self.frame_ms_worst = self.frame_ms_worst.max(ms);
        if self.frame_ms.len() >= 240 {
            self.frame_ms.remove(0);
        }
        self.frame_ms.push(ms);
        self.draw_build_error(t);
        self.draw_panel(t);
        self.draw_windows(t);
        self.run_commands();
        if self.set_delay > 0.0 && self.script_seconds() >= self.set_delay {
            self.set_delay = 0.0;
            self.apply_sets();
        }
        let mut done: Option<i32> = None;
        // --shot-each-reload: the reloaded screen, a few frames after it came in
        if self.reload_shot_wait >= 0 {
            self.reload_shot_wait -= 1;
            if self.reload_shot_wait < 0 {
                let file = format!("{}.{}.bmp", self.opt.shot_each_reload, self.reload_count);
                let path = file.clone();
                self.shoot(&path, false);
                if self.opt.exit_after_reloads > 0 && self.reload_count >= self.opt.exit_after_reloads {
                    done = Some(0);
                }
            }
        }
        if std::mem::take(&mut self.key_f5) {
            self.requests |= rdil_preview_abi::REQUEST_RELOAD;
        }
        if std::mem::take(&mut self.key_f12) {
            self.shoot("rdil-preview.bmp", false);
        }
        // Escape closes the preview, but only once the screen had it and did not accept it
        if self.escape_serial != 0 {
            let s = self.escape_serial;
            if let Some(r) = self.cx.tree.key_results().iter().find(|r| r.serial == s) {
                if !r.accepted {
                    done = Some(0);
                }
                self.escape_serial = 0;
            }
        } else if self.screen.is_none() && self.key_escape {
            done = Some(0);
        }
        self.key_escape = false;

        let lowered = if self.zoom_asked > 0.0 && (self.zoom - self.zoom_asked).abs() > 0.0005 { format!(" (asked {:.2}, did not fit)", self.zoom_asked) } else { String::new() };
        let p = &PRESETS[self.preset];
        let title = format!(
            "rdil-preview - {} - {} {}x{} @{}dpi - zoom {:.2}{lowered}{}",
            self.registry[self.entry].name,
            p.name,
            self.device_w(),
            self.device_h(),
            p.dpi,
            self.zoom,
            if self.font.fallback { " - FONT FALLBACK, metrics differ from the device" } else { "" }
        );
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }

        // the shot: after --frames frames, or --shot-delay seconds; a device that does
        // not fit lowers the zoom, redraws and says so
        let mut shot_due = if self.opt.shot_delay > 0.0 {
            self.script_seconds() >= self.opt.shot_delay
        } else {
            self.frame += 1;
            self.frame >= self.opt.frames
        };
        if self.settle > 0 {
            self.settle -= 1;
            shot_due = false;
        }
        if !self.opt.shot.is_empty() && shot_due && done.is_none() {
            if !self.device_fits() && self.refits < 3 {
                let panel_w = if self.show_panel { self.panel_w } else { 0.0 };
                let z = self.fit_zoom(self.fb_w as f32 - panel_w - PAD * 2.0, self.fb_h as f32 - PAD * 2.0);
                println!("rdil-preview: zoom {:.3} does not fit the window; using {z:.3}", self.zoom);
                self.zoom = z;
                self.refits += 1;
                self.frame = self.opt.frames - 2;
                self.settle = 2;
                self.surface.present();
                return Step::GoOn;
            }
            let shot = self.opt.shot.clone();
            let ok = self.shoot(&shot, self.opt.shot_window);
            if !self.opt.dump_inspect.is_empty() {
                let p = self.opt.dump_inspect.clone();
                self.write_dump(&p);
            }
            if !self.opt.dump_a11y.is_empty() {
                let root = self.screen.as_ref().map(|s| s.root());
                let nodes = inspect::a11y_nodes(&mut self.cx, root);
                let dens = PRESETS[self.preset].dpi as f32 / 160.0 * self.zoom;
                let text = inspect::a11y_text(&nodes, (self.device.x, self.device.y), dens);
                if std::fs::write(&self.opt.dump_a11y, text).is_err() {
                    println!("rdil-preview: cannot write {}", self.opt.dump_a11y);
                }
            }
            done = Some(if ok { 0 } else { 1 });
        }
        self.surface.present();
        match done {
            Some(code) => Step::Exit(code),
            None => Step::GoOn,
        }
    }

    pub fn take_requests(&mut self) -> u32 {
        std::mem::take(&mut self.requests)
    }
}

/// The panel, made by draw_panel() before this is asked for.
fn pn_again(p: &mut Option<PreviewPanel>) -> &mut PreviewPanel {
    p.as_mut().expect("made in draw_panel")
}

/// What a reload carries to the next world.
struct Kept {
    component: String,
    preset: usize,
    landscape: bool,
    zoom: f32,
    panel: bool,
    inspect: bool,
    watching: bool,
    reloads: i32,
    /// inspect::snapshot()'s lines
    values: String,
}

impl Kept {
    fn write(&self) -> String {
        format!(
            "component\t{}\npreset\t{}\nlandscape\t{}\nzoom\t{}\npanel\t{}\ninspect\t{}\nwatching\t{}\nreloads\t{}\n--\n{}",
            self.component, self.preset, self.landscape as i32, self.zoom, self.panel as i32, self.inspect as i32, self.watching as i32, self.reloads, self.values
        )
    }

    fn read(text: &str) -> Option<Kept> {
        let (head, values) = text.split_once("--\n")?;
        let mut k = Kept { component: String::new(), preset: 0, landscape: false, zoom: 0.0, panel: true, inspect: true, watching: true, reloads: 0, values: values.to_string() };
        for l in head.lines() {
            let Some((key, v)) = l.split_once('\t') else { continue };
            match key {
                "component" => k.component = v.to_string(),
                "preset" => k.preset = v.parse().unwrap_or(0),
                "landscape" => k.landscape = v == "1",
                "zoom" => k.zoom = v.parse().unwrap_or(0.0),
                "panel" => k.panel = v == "1",
                "inspect" => k.inspect = v == "1",
                "watching" => k.watching = v == "1",
                "reloads" => k.reloads = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        Some(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_reads_back() {
        let k = Kept { component: "Main".into(), preset: 2, landscape: true, zoom: 0.5, panel: false, inspect: true, watching: false, reloads: 3, values: "prop\tn\tint\t4\n".into() };
        let r = Kept::read(&k.write()).unwrap();
        assert_eq!((r.component.as_str(), r.preset, r.landscape, r.zoom, r.panel, r.watching, r.reloads), ("Main", 2, true, 0.5, false, false, 3));
        assert_eq!(r.values, "prop\tn\tint\t4\n");
        assert!(Kept::read("").is_none());
    }
}
