//! The shell on the Mac (R12, D73): an NSWindow with rdil's view and its OpenGL context
//! (rdil_sys::macos), the loop on AppKit's run loop paced by the display link, and the
//! world, a `.dylib` loaded under a new name each build, spoken to through the same C calls
//! as Linux's shell (rdil_preview_abi::linux). The world makes its Window elements' windows
//! itself (AppKit is the process's), their GL contexts sharing this one.

use super::*;
use rdil_core::keys;
use rdil_preview_abi as abi;
use rdil_preview_abi::linux as la;
use rdil_sys::macos::appkit::{self as ak, Event, ViewId, WindowSpec};
use rdil_sys::macos::dl::Library;
use rdil_sys::macos::{app as mac_app, pasteboard};
use std::cell::RefCell;
use std::ffi::{CString, c_void};
use std::os::unix::ffi::OsStrExt;

/// A loaded world: the library and its calls.
struct Loaded {
    start: la::StartFn,
    pointer: la::PointerFn,
    event: la::EventFn,
    frame: la::FrameFn,
    stop: abi::StopFn,
    note: abi::NoteFn,
    take_request: abi::TakeRequestFn,
    path: PathBuf,
    // last: the calls above point into it (macOS keeps an image with Objective-C classes
    // mapped after dlclose, so a world's windows' methods stay where they are)
    _lib: Library,
}

impl Loaded {
    fn load(path: &Path) -> Result<Loaded, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| "a path with a NUL".to_string())?;
        let lib = Library::open(&[&name]).ok_or_else(|| format!("cannot load {}", path.display()))?;
        let sym = |n: &core::ffi::CStr| lib.symbol(n).ok_or_else(|| format!("{} has no {}", path.display(), n.to_string_lossy()));
        // SAFETY: the world exports these names with the signatures rdil-preview-abi gives
        // them (both crates are built from the same source tree, and the handover carries
        // a version); the pointers are kept with the Library that owns them.
        unsafe {
            Ok(Loaded {
                start: std::mem::transmute::<*mut c_void, la::StartFn>(sym(c"rdil_world_start")?),
                pointer: std::mem::transmute::<*mut c_void, la::PointerFn>(sym(c"rdil_world_pointer")?),
                event: std::mem::transmute::<*mut c_void, la::EventFn>(sym(c"rdil_world_event")?),
                frame: std::mem::transmute::<*mut c_void, la::FrameFn>(sym(c"rdil_world_frame")?),
                stop: std::mem::transmute::<*mut c_void, abi::StopFn>(sym(c"rdil_world_stop")?),
                note: std::mem::transmute::<*mut c_void, abi::NoteFn>(sym(c"rdil_world_note")?),
                take_request: std::mem::transmute::<*mut c_void, abi::TakeRequestFn>(sym(c"rdil_world_take_request")?),
                path: path.to_path_buf(),
                _lib: lib,
            })
        }
    }

    fn note(&self, kind: u32, text: &str) {
        // SAFETY: the world's call, with bytes alive for it.
        unsafe { (self.note)(kind, text.as_ptr(), text.len()) };
    }
}

/// # Safety
/// `p` points at `len` bytes, or is null.
unsafe fn bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    // SAFETY: the caller's.
    if p.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } }
}

// ---- what the world asks of the window ----

unsafe extern "C" fn set_title(text: *const u8, len: usize) {
    // SAFETY: the world's bytes, alive for the call.
    let t = String::from_utf8_lossy(unsafe { bytes(text, len) });
    ak::set_title(ViewId::MAIN, &t);
}

unsafe extern "C" fn resize(w: i32, h: i32) {
    let scale = ak::state(ViewId::MAIN, |s| s.scale).unwrap_or(1.0).max(0.1);
    ak::resize(ViewId::MAIN, (w as f32 / scale + 0.5) as i32, (h as f32 / scale + 0.5) as i32);
    if !HIDDEN.get() {
        ak::show(ViewId::MAIN);
    }
}

unsafe extern "C" fn clipboard_types(sink: la::SinkFn, ctx: *mut c_void) {
    for t in pasteboard::types() {
        let m = rdil_host_macos::clipboard::mime_of(&t);
        // SAFETY: the world's sink and its context, with bytes alive for the call.
        unsafe { sink(ctx, m.as_ptr(), m.len()) };
    }
}

unsafe extern "C" fn clipboard_read(mime: *const u8, len: usize, sink: la::SinkFn, ctx: *mut c_void) -> u32 {
    // SAFETY: the world's bytes, alive for the call.
    let mime = String::from_utf8_lossy(unsafe { bytes(mime, len) }).into_owned();
    let Some(data) = rdil_host_macos::clipboard::uti_of(&mime).and_then(|u| pasteboard::read(&u)) else { return 0 };
    // SAFETY: the world's sink and its context, with bytes alive for the call.
    unsafe { sink(ctx, data.as_ptr(), data.len()) };
    1
}

/// # Safety
/// `items` is `count` items whose bytes are alive, or null.
unsafe fn clip_list(items: *const la::ClipItem, count: usize) -> Vec<(String, Vec<u8>)> {
    // SAFETY: the caller's.
    let items = if items.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(items, count) } };
    items
        .iter()
        // SAFETY: each item's bytes, alive for the call.
        .map(|i| unsafe { (String::from_utf8_lossy(bytes(i.mime, i.mime_len)).into_owned(), bytes(i.data, i.data_len).to_vec()) })
        .collect()
}

/// MIME-typed items as UTI-typed ones; a text/uri-list's lines as URLs.
fn by_uti(list: Vec<(String, Vec<u8>)>) -> (Vec<(String, Vec<u8>)>, Vec<String>) {
    let mut items = Vec::new();
    let mut urls = Vec::new();
    for (mime, data) in list {
        if mime == "text/uri-list" {
            urls.extend(String::from_utf8_lossy(&data).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string));
        } else if let Some(u) = rdil_host_macos::clipboard::uti_of(&mime)
            && !items.iter().any(|x: &(String, Vec<u8>)| x.0 == u)
        {
            items.push((u, data));
        }
    }
    (items, urls)
}

unsafe extern "C" fn clipboard_put(items: *const la::ClipItem, count: usize) {
    // SAFETY: the world's list, alive for the call.
    let (items, urls) = by_uti(unsafe { clip_list(items, count) });
    let files: Vec<String> = urls.iter().filter_map(|u| u.strip_prefix("file://").map(str::to_string)).collect();
    pasteboard::write(&items, &files);
}

unsafe extern "C" fn wake() {
    ak::request();
}

// The world makes its Window elements' windows itself: these answer for the main one.
unsafe extern "C" fn child_create(_spec: *const la::ChildSpec) -> u32 {
    la::NO_WINDOW
}

unsafe extern "C" fn child_destroy(_win: u32) {}

unsafe extern "C" fn child_set(win: u32, what: u32, a: i32, b: i32, _c: i32, _d: i32, text: *const u8, len: usize) {
    if win != 0 {
        return;
    }
    let v = ViewId::MAIN;
    match what {
        la::SET_TITLE => {
            // SAFETY: the world's bytes, alive for the call.
            ak::set_title(v, &String::from_utf8_lossy(unsafe { bytes(text, len) }));
        }
        la::SET_SIZE => ak::resize(v, a, b),
        la::SET_FULLSCREEN => ak::set_fullscreen(v, a != 0),
        la::SET_MAXIMISED => ak::set_zoomed(v, a != 0),
        la::SET_MINIMISE => ak::miniaturize(v),
        la::SET_SHOW => ak::show(v),
        la::SET_CURSOR if ak::state(v, |s| s.pointer_inside).unwrap_or(false) => ak::set_cursor(a),
        _ => {}
    }
}

unsafe extern "C" fn child_state(win: u32, out: *mut la::ChildState) -> u32 {
    if win != 0 {
        return 0;
    }
    let Some(s) = ak::state(ViewId::MAIN, |s| s.clone()) else { return 0 };
    let bit = |on: bool, f: u32| if on { f } else { 0 };
    let flags = bit(s.maximised, la::STATE_MAXIMISED) | bit(s.fullscreen, la::STATE_FULLSCREEN) | bit(s.active, la::STATE_ACTIVE) | bit(s.suspended, la::STATE_SUSPENDED) | bit(s.configured, la::STATE_CONFIGURED);
    // SAFETY: the world's struct, alive for the call.
    unsafe { out.write(la::ChildState { fb_w: s.fb_w, fb_h: s.fb_h, logical_w: s.logical_w, logical_h: s.logical_h, scale: s.scale, x: s.x, y: s.y, flags }) };
    1
}

unsafe extern "C" fn child_can_draw(win: u32) -> u32 {
    (win == 0).into()
}

unsafe extern "C" fn child_make_current(win: u32) -> u32 {
    (win == 0 && ak::gl_make_current(ViewId::MAIN)).into()
}

unsafe extern "C" fn child_swap(win: u32) -> u32 {
    if win == 0 {
        ak::gl_flush(ViewId::MAIN);
    }
    (win == 0).into()
}

unsafe extern "C" fn drag_accept(accept: u32) {
    ak::set_drag_verdict(accept != 0);
}

unsafe extern "C" fn drag_out(items: *const la::ClipItem, count: usize, _allow_move: u32) -> u32 {
    // SAFETY: the world's list, alive for the call.
    let (items, urls) = by_uti(unsafe { clip_list(items, count) });
    ak::drag_out(&items, &urls).into()
}

unsafe extern "C" fn set_ime(ime: *const la::Ime) {
    // SAFETY: null, or the world's struct, alive for the call.
    let state = unsafe { ime.as_ref() }.map(|i| {
        // SAFETY: the world's bytes, alive for the call.
        let text = String::from_utf8_lossy(unsafe { bytes(i.text, i.len) }).into_owned();
        // byte offsets -> code points
        let cp = |b: usize| text.get(..b.min(text.len())).map_or(0, |s| s.chars().count()) as i32;
        let (cursor, anchor) = (cp(i.cursor), cp(i.anchor));
        ak::ImeState { sel_start: anchor.min(cursor), sel_end: anchor.max(cursor), cursor, caret: (i.caret_x, i.caret_y, i.caret_w, i.caret_h), text: if i.password != 0 { String::new() } else { text.clone() }, ..ak::ImeState::default() }
    });
    ak::set_ime(state);
}

static HOST: la::Host = la::Host { set_title, resize, clipboard_types, clipboard_read, clipboard_put, wake, child_create, child_destroy, child_set, child_state, child_can_draw, child_make_current, child_swap, drag_accept, drag_out, set_ime };

// ---- the loop ----

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    static HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static EXIT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// The main window's pointer since the last call to the world.
#[derive(Default)]
struct Mouse {
    x: f32,
    y: f32,
    valid: bool,
    wheel: (f32, f32),
    changes: Vec<la::Change>,
    left: bool,
    cancel: bool,
}

struct Shell {
    args: Vec<u8>,
    world: Option<Loaded>,
    builder: Builder,
    started: Instant,
    mouse: Mouse,
    last_tick: u64,
}

impl Shell {
    fn info(&self) -> la::Info {
        let (fb_w, fb_h, scale) = ak::state(ViewId::MAIN, |s| (s.fb_w, s.fb_h, s.scale)).unwrap_or((0, 0, 1.0));
        // what DIL's Mac preview fits the device into: the main display less 120 points for
        // the menu bar and the Dock, in pixels
        let screens = ak::screens();
        let (area_w, area_h) = screens.first().map_or((0, 0), |s| ((s.frame.2 * s.scale) as i32, ((s.frame.3 - 120.0) * s.scale) as i32));
        la::Info { fb_w, fb_h, scale, refresh_hz: ak::refresh_hz(ViewId::MAIN), area_w, area_h, uptime: self.started.elapsed().as_secs_f64(), native: la::NATIVE_COCOA, native_display: ak::gl_context(ViewId::MAIN) as usize, native_window: ak::native(ViewId::MAIN).1 as u64 }
    }

    fn start(&mut self, path: &Path, handover: Option<&abi::Handover>) -> Result<(), i32> {
        let l = Loaded::load(path).map_err(|e| {
            println!("rdil-preview: {e}");
            1
        })?;
        ak::gl_make_current(ViewId::MAIN);
        let h = handover.map_or(std::ptr::null(), |h| h as *const abi::Handover);
        let info = self.info();
        // SAFETY: the world's call; the table lives for the process, the rest for the call.
        let rc = unsafe { (l.start)(&HOST, &info, self.args.as_ptr(), self.args.len(), h) };
        if rc != abi::STARTED {
            return Err(rc);
        }
        l.note(abi::NOTE_WATCHING, &self.builder.watch.len().to_string());
        l.note(abi::NOTE_WATCH_ON, if self.builder.watching { "1" } else { "0" });
        self.world = Some(l);
        Ok(())
    }

    fn stop(&mut self, keep: bool) -> Option<Box<abi::Handover>> {
        let l = self.world.take()?;
        let mut h = keep.then(|| Box::new(abi::Handover::empty()));
        let p = h.as_mut().map_or(std::ptr::null_mut(), |b| &mut **b as *mut abi::Handover);
        ak::gl_make_current(ViewId::MAIN);
        // SAFETY: the world's call; the handover is ours and alive for it.
        unsafe { (l.stop)(p) };
        let path = l.path.clone();
        drop(l);
        let _ = std::fs::remove_file(&path);
        h
    }

    /// What AppKit heard, to the world (the main window's pointer kept for `pointer`).
    fn forward(&mut self) {
        let events = ak::take_events();
        let Some(l) = &self.world else { return };
        let none = la::Event { kind: 0, key: 0, mods: 0, down: 0, repeat: 0, text: std::ptr::null(), len: 0, x: 0.0, y: 0.0, id: 0, pen: 0, pressure: 1.0, win: 0, items: std::ptr::null(), count: 0 };
        // SAFETY: the world's call, with a struct (and what it points at) alive for it.
        let send = |e: la::Event| unsafe { (l.event)(&e) };
        let key = |down: bool, k: i32, mods: i32, text: &str, repeat: bool| send(la::Event { kind: la::EVENT_KEY, key: k, mods, down: down.into(), repeat: repeat.into(), text: text.as_ptr(), len: text.len(), ..none });
        let m = &mut self.mouse;
        let at = |m: &mut Mouse, x: f32, y: f32| (m.x, m.y, m.valid) = (x, y, true);
        for e in events {
            match e {
                Event::Button { down, button, x, y, flags, .. } => {
                    let b = match button {
                        0 => rdil_ui::input::LEFT_BUTTON,
                        1 => rdil_ui::input::RIGHT_BUTTON,
                        2 => rdil_ui::input::MIDDLE_BUTTON,
                        3 | 4 => {
                            key(down, if button == 3 { keys::Key_Back } else { keys::Key_Forward }, 0, "", false);
                            continue;
                        }
                        _ => continue,
                    };
                    m.changes.push(la::Change { x, y, down: down.into(), button: b.into(), mods: keys::from_host(rdil_host_macos::keys::dil_mods(flags)) });
                    at(m, x, y);
                }
                Event::Move { x, y, .. } => at(m, x, y),
                Event::Exit { .. } => m.left = true,
                Event::Wheel { x, y, dx, dy, .. } => {
                    at(m, x, y);
                    m.wheel.0 += dx;
                    m.wheel.1 += dy;
                }
                Event::DoubleClick { x, y, .. } => {
                    for _ in 0..2 {
                        m.changes.push(la::Change { x, y, down: 1, button: rdil_ui::input::LEFT_BUTTON.into(), mods: -1 });
                        m.changes.push(la::Change { x, y, down: 0, button: rdil_ui::input::LEFT_BUTTON.into(), mods: -1 });
                    }
                }
                Event::Touch { id, phase, x, y, .. } => {
                    let down = match phase {
                        0 => la::TOUCH_PRESS,
                        1 => la::TOUCH_MOVE,
                        _ => la::TOUCH_RELEASE,
                    };
                    send(la::Event { kind: la::EVENT_TOUCH, down, x, y, id, ..none });
                }
                Event::SwipeBack { .. } => {
                    key(true, keys::Key_Back, 0, "", false);
                    key(false, keys::Key_Back, 0, "", false);
                }
                Event::Key { down, code, bare, text, flags, repeat, .. } => {
                    let (mut k, keypad) = rdil_host_macos::keys::dil_key(code, &bare);
                    let mut mods = rdil_host_macos::keys::dil_mods(flags);
                    send(la::Event { kind: la::EVENT_MODIFIERS, mods: keys::from_host(mods), ..none });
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
                    key(down, k, mods, &text, repeat);
                }
                Event::ImeCommit(text) => send(la::Event { kind: la::EVENT_IME, down: 1, text: text.as_ptr(), len: text.len(), ..none }),
                Event::ImePreedit(text) => send(la::Event { kind: la::EVENT_IME, down: 0, text: text.as_ptr(), len: text.len(), ..none }),
                Event::Edit(c) => {
                    let (k, mods) = rdil_host_macos::input::edit_key(c);
                    key(true, k, mods, "", false);
                    key(false, k, mods, "", false);
                }
                Event::DragOver { x, y, .. } => {
                    let types = "text/uri-list\ntext/plain";
                    send(la::Event { kind: la::EVENT_DRAG_OVER, x, y, text: types.as_ptr(), len: types.len(), ..none });
                }
                Event::DragExit { .. } => send(la::Event { kind: la::EVENT_DRAG_LEAVE, ..none }),
                Event::Drop { x, y, files, text, .. } => {
                    let list: String = files.iter().map(|f| format!("file://{f}\r\n")).collect();
                    let mut data: Vec<(&str, &[u8])> = Vec::new();
                    if !files.is_empty() {
                        data.push(("text/uri-list", list.as_bytes()));
                    } else {
                        data.push(("text/plain", text.as_bytes()));
                    }
                    let items: Vec<la::ClipItem> = data.iter().map(|(t, d)| la::ClipItem { mime: t.as_ptr(), mime_len: t.len(), data: d.as_ptr(), data_len: d.len() }).collect();
                    send(la::Event { kind: la::EVENT_DROP, x, y, items: items.as_ptr(), count: items.len(), ..none });
                }
                Event::DragOutEnded { taken } => {
                    m.cancel = true;
                    send(la::Event { kind: la::EVENT_DRAG_ENDED, down: taken.into(), ..none });
                }
                Event::AppActive(on) => send(la::Event { kind: la::EVENT_ACTIVE, down: on.into(), ..none }),
                Event::AppHidden(on) => send(la::Event { kind: la::EVENT_ACTIVE, down: (!on).into(), repeat: on.into(), ..none }),
                _ => {}
            }
        }
    }

    fn pointer(&mut self) {
        let Some(l) = &self.world else { return };
        let m = std::mem::take(&mut self.mouse);
        let mut flags = 0;
        if m.left {
            flags |= la::POINTER_LEFT;
        }
        if m.cancel {
            flags |= la::POINTER_CANCEL;
        }
        let p = la::Pointer { win: 0, flags, x: m.x, y: m.y, valid: m.valid.into(), wheel_x: m.wheel.0, wheel_y: m.wheel.1, changes: m.changes.as_ptr(), count: m.changes.len() };
        // SAFETY: the world's call; the struct and the changes are alive for it.
        unsafe { (l.pointer)(&p) };
        // the place is kept for the next call (wheel and changes are not)
        self.mouse = Mouse { x: m.x, y: m.y, valid: m.valid && !m.left, ..Mouse::default() };
    }

    fn frame(&mut self) -> Option<i32> {
        if !ak::gl_make_current(ViewId::MAIN) {
            return None;
        }
        let info = self.info();
        let l = self.world.as_ref()?;
        // SAFETY: the world's call; the struct is alive for it.
        let rc = unsafe { (l.frame)(&info) };
        if rc != abi::FRAME_GO_ON {
            return Some(rc);
        }
        // (the world drew its own windows, then made this context current again)
        ak::gl_make_current(ViewId::MAIN);
        ak::gl_flush(ViewId::MAIN);
        ak::state(ViewId::MAIN, |s| (s.wants_frame, s.resized) = (false, false));
        None
    }

    fn rebuild(&mut self) {
        if self.builder.rebuild()
            && let Some(l) = &self.world
        {
            l.note(abi::NOTE_BUILDING, "");
        }
    }

    fn poll_build(&mut self) {
        let (copy, started) = match self.builder.finished() {
            Some(Built::Ready(copy, started)) => (copy, started),
            Some(Built::Failed(text)) => {
                if let Some(l) = &self.world {
                    l.note(abi::NOTE_BUILD_FAILED, &text);
                }
                return;
            }
            None => return,
        };
        let old = self.world.as_ref().map(|l| l.path.clone());
        let handover = self.stop(true);
        match self.start(&copy, handover.as_deref()) {
            Ok(()) => println!("rdil-preview: reloaded in {:.1} s", started.elapsed().as_secs_f64()),
            Err(rc) => {
                println!("rdil-preview: the new build would not start ({rc}); the last one again");
                if let Some(old) = old {
                    let again = old.with_extension("again.dylib");
                    if std::fs::copy(&self.builder.built, &again).is_ok() {
                        let _ = self.start(&again, handover.as_deref());
                    }
                }
            }
        }
    }

    fn requests(&mut self) {
        let Some(l) = &self.world else { return };
        // SAFETY: the world's call.
        let r = unsafe { (l.take_request)() };
        if r & abi::REQUEST_TOGGLE_WATCH != 0 {
            self.builder.watching = !self.builder.watching;
            l.note(abi::NOTE_WATCH_ON, if self.builder.watching { "1" } else { "0" });
        }
        if r & abi::REQUEST_RELOAD != 0 {
            self.rebuild();
        }
    }

    /// One turn of AppKit's loop; Some when the run is over.
    fn tick(&mut self) -> Option<i32> {
        self.forward();
        let close = ak::state(ViewId::MAIN, |s| std::mem::take(&mut s.close_requested)).unwrap_or(false);
        if close {
            return Some(0);
        }
        self.pointer();
        // a frame a display refresh, the link running throughout (the world draws its
        // animations, the panel's numbers and the builds' progress)
        ak::animate(true);
        let drawable = ak::state(ViewId::MAIN, |s| !s.suspended && s.fb_w > 0 && s.fb_h > 0).unwrap_or(false);
        let tick = ak::ticks();
        if drawable && (tick != self.last_tick || !ak::link_on()) {
            self.last_tick = tick;
            if let Some(code) = self.frame() {
                return Some(code);
            }
        }
        self.requests();
        if self.builder.changed() {
            self.rebuild();
        }
        self.poll_build();
        if !ak::link_on() {
            ak::wake_at(ak::now() + 0.016);
        }
        None
    }
}

fn tick() {
    let over = SHELL.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().and_then(Shell::tick)));
    if let Some(code) = over {
        EXIT.set(code);
        ak::stop();
    }
}

/// ⌘Q: the loop ends on its own (the world is let go of on the way out).
fn should_quit() -> bool {
    EXIT.set(0);
    ak::stop();
    false
}

pub fn run() -> std::process::ExitCode {
    let pool = ak::AutoreleasePool::new();
    let started = Instant::now();
    let args = Args::read("librdil_preview_world.dylib");
    // a shot or a list: no window on the screen, and out of the Dock
    let quiet = args.one_shot || args.list.iter().any(|a| a == "--hidden");
    HIDDEN.set(quiet);
    mac_app::start("rdil-preview", !quiet, should_quit);
    let spec = WindowSpec { title: "rdil-preview".to_string(), width: 480, height: 360, ..WindowSpec::default() };
    if ak::open_main(&spec).is_none() {
        println!("rdil-preview: no window could be opened");
        return std::process::ExitCode::from(1);
    }
    ak::gl_make_current(ViewId::MAIN);
    let builder = Builder::new(&args, None);
    let mut sh = Shell { args: args.packed(), world: None, builder, started, mouse: Mouse::default(), last_tick: u64::MAX };
    let first = match sh.builder.copy_built() {
        Ok(first) => first,
        Err(e) => {
            println!("rdil-preview: {e} (build it first: tools/preview.sh)");
            return std::process::ExitCode::from(1);
        }
    };
    if let Err(rc) = sh.start(&first, None) {
        let _ = std::fs::remove_file(&first);
        return std::process::ExitCode::from(rc.clamp(0, 255) as u8);
    }
    if !sh.builder.watch.is_empty() && sh.builder.watching {
        println!("rdil-preview: watching {} file(s); save one to reload", sh.builder.watch.len());
    }
    SHELL.with(|s| *s.borrow_mut() = Some(sh));
    ak::run(tick);
    if let Some(mut sh) = SHELL.with(|s| s.borrow_mut().take()) {
        sh.stop(false);
        sh.builder.end();
    }
    ak::destroy(ViewId::MAIN);
    drop(pool);
    std::process::ExitCode::from(EXIT.get().clamp(0, 255) as u8)
}
