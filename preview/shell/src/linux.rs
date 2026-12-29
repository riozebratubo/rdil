//! The shell on Linux (D72): a Wayland or X11 window through rdil-host-linux's display
//! layer, with its OpenGL context, and the frame loop. The world is a shared object that
//! draws into that context (or, with --renderer vulkan, presents to the native window) and
//! gets the window's input as rdil_preview_abi::linux's structs.

use super::*;
use rdil_core::keys;
use rdil_host_linux::display::{self, ChildSpec, Display, Event, ImeContext, Presenter, WinId, WindowSpec};
use rdil_preview_abi as abi;
use rdil_preview_abi::linux as la;
use rdil_sys::linux::dl::Library;
use rdil_sys::linux::sys;
use rdil_ui::input::{InputKind, PointerDevice};
use std::cell::RefCell;
use std::ffi::{CString, c_void};
use std::os::unix::ffi::OsStrExt;
use std::sync::OnceLock;
use std::time::Duration;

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
    // last: the calls above point into it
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

// ---- what the world asks of the window ----

thread_local! {
    /// The window system's connection. Borrowed per call, and never across one into the
    /// world, whose calls come back here.
    static DISPLAY: RefCell<Option<Box<dyn Display>>> = const { RefCell::new(None) };
}

static WAKE: OnceLock<sys::WakeFd> = OnceLock::new();

fn with<R: Default>(f: impl FnOnce(&mut dyn Display) -> R) -> R {
    DISPLAY.with(|d| d.borrow_mut().as_mut().map(|d| f(d.as_mut()))).unwrap_or_default()
}

/// # Safety
/// `p` points at `len` bytes, or is null.
unsafe fn bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    // SAFETY: the caller's.
    if p.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } }
}

unsafe extern "C" fn set_title(text: *const u8, len: usize) {
    // SAFETY: the world's bytes, alive for the call.
    let t = String::from_utf8_lossy(unsafe { bytes(text, len) });
    with(|d| d.set_title(WinId::MAIN, &t));
}

unsafe extern "C" fn resize(w: i32, h: i32) {
    with(|d| {
        let scale = d.window(WinId::MAIN).map_or(1.0, |w| w.scale).max(0.1);
        d.resize(WinId::MAIN, (w as f32 / scale + 0.5) as i32, (h as f32 / scale + 0.5) as i32);
        d.show(WinId::MAIN);
    });
}

unsafe extern "C" fn clipboard_types(sink: la::SinkFn, ctx: *mut c_void) {
    for t in with(|d| d.clipboard_types()) {
        // SAFETY: the world's sink and its context, with bytes alive for the call.
        unsafe { sink(ctx, t.as_ptr(), t.len()) };
    }
}

unsafe extern "C" fn clipboard_read(mime: *const u8, len: usize, sink: la::SinkFn, ctx: *mut c_void) -> u32 {
    // SAFETY: the world's bytes, alive for the call.
    let mime = String::from_utf8_lossy(unsafe { bytes(mime, len) }).into_owned();
    let Some(data) = with(|d| d.clipboard_read(&mime)) else { return 0 };
    // SAFETY: the world's sink and its context, with bytes alive for the call.
    unsafe { sink(ctx, data.as_ptr(), data.len()) };
    1
}

unsafe extern "C" fn clipboard_put(items: *const la::ClipItem, count: usize) {
    // SAFETY: the world's list, alive for the call.
    let list = unsafe { clip_list(items, count) };
    with(|d| d.clipboard_put(list));
}

unsafe extern "C" fn wake() {
    if let Some(w) = WAKE.get() {
        w.wake();
    }
}

// ---- Window elements' windows ----

thread_local! {
    /// The world's windows, whose input is forwarded beside the main one's.
    static CHILDREN: RefCell<Vec<WinId>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn child_create(spec: *const la::ChildSpec) -> u32 {
    // SAFETY: the world's spec, alive for the call.
    let s = unsafe { &*spec };
    // SAFETY: the world's bytes, alive for the call.
    let title = String::from_utf8_lossy(unsafe { bytes(s.title, s.title_len) }).into_owned();
    let is = |f: u32| s.flags & f != 0;
    let spec = ChildSpec {
        title,
        width: s.width,
        height: s.height,
        position: is(la::CHILD_PLACED).then_some((s.x, s.y)),
        frameless: is(la::CHILD_FRAMELESS),
        tool: is(la::CHILD_TOOL),
        dialog: is(la::CHILD_DIALOG),
        stay_on_top: is(la::CHILD_ON_TOP),
        owner: (s.owner != la::NO_WINDOW).then_some(WinId(s.owner)),
        independent: is(la::CHILD_INDEPENDENT),
    };
    let Some(id) = DISPLAY.with(|d| d.borrow_mut().as_mut().and_then(|d| d.create_child(&spec))) else { return la::NO_WINDOW };
    CHILDREN.with(|c| c.borrow_mut().push(id));
    id.0
}

unsafe extern "C" fn child_destroy(win: u32) {
    CHILDREN.with(|c| c.borrow_mut().retain(|w| w.0 != win));
    with(|d| d.destroy_child(WinId(win)));
}

unsafe extern "C" fn child_set(win: u32, what: u32, a: i32, b: i32, c: i32, e: i32, text: *const u8, len: usize) {
    // SAFETY: the world's bytes, alive for the call.
    let text = String::from_utf8_lossy(unsafe { bytes(text, len) }).into_owned();
    let id = WinId(win);
    with(|d| match what {
        la::SET_TITLE => d.set_title(id, &text),
        la::SET_MOVE => d.move_to(id, a, b),
        la::SET_SIZE => d.resize(id, a, b),
        la::SET_FULLSCREEN => d.set_fullscreen(id, a != 0),
        la::SET_MAXIMISED => d.set_maximised(id, a != 0),
        la::SET_MINIMISE => d.minimise(id),
        la::SET_HIDE => d.hide(id),
        la::SET_SHOW => d.show(id),
        la::SET_RAISE => d.raise(id, &text),
        la::SET_LIMITS => d.set_size_limits(id, (a, b), (c, e)),
        la::SET_CURSOR => d.show_cursor(id, a),
        _ => {}
    });
}

unsafe extern "C" fn child_state(win: u32, out: *mut la::ChildState) -> u32 {
    let state = DISPLAY.with(|d| {
        let mut d = d.borrow_mut();
        let w = d.as_mut()?.window(WinId(win))?;
        let bit = |on: bool, f: u32| if on { f } else { 0 };
        let flags = bit(w.maximised, la::STATE_MAXIMISED)
            | bit(w.fullscreen, la::STATE_FULLSCREEN)
            | bit(w.has_pos, la::STATE_HAS_POS)
            | bit(w.active, la::STATE_ACTIVE)
            | bit(w.suspended, la::STATE_SUSPENDED)
            | bit(w.configured, la::STATE_CONFIGURED)
            | bit(std::mem::take(&mut w.close_requested), la::STATE_CLOSE);
        (w.wants_frame, w.resized) = (false, false);
        Some(la::ChildState { fb_w: w.fb_w, fb_h: w.fb_h, logical_w: w.logical_w, logical_h: w.logical_h, scale: w.scale, x: w.x, y: w.y, flags })
    });
    let Some(state) = state else { return 0 };
    // SAFETY: the world's struct, alive for the call.
    unsafe { out.write(state) };
    1
}

unsafe extern "C" fn child_can_draw(win: u32) -> u32 {
    with(|d| d.can_draw(WinId(win))).into()
}

unsafe extern "C" fn child_make_current(win: u32) -> u32 {
    with(|d| d.make_current(WinId(win))).into()
}

unsafe extern "C" fn child_swap(win: u32) -> u32 {
    with(|d| d.swap(WinId(win), None)).into()
}

// ---- drag and drop, the input method ----

unsafe extern "C" fn drag_accept(accept: u32) {
    with(|d| d.drag_accept(accept != 0));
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

unsafe extern "C" fn drag_out(items: *const la::ClipItem, count: usize, allow_move: u32) -> u32 {
    // SAFETY: the world's list, alive for the call.
    let list = unsafe { clip_list(items, count) };
    with(|d| d.drag_out(list, allow_move != 0)).into()
}

unsafe extern "C" fn set_ime(ime: *const la::Ime) {
    // SAFETY: null, or the world's struct, alive for the call.
    let context = unsafe { ime.as_ref() }.map(|i| ImeContext {
        caret: rdil_ui::Rect::new(i.caret_x, i.caret_y, i.caret_w, i.caret_h),
        // SAFETY: the world's bytes, alive for the call.
        text: String::from_utf8_lossy(unsafe { bytes(i.text, i.len) }).into_owned(),
        cursor: i.cursor,
        anchor: i.anchor,
        hints: i.hints,
        password: i.password != 0,
    });
    with(|d| d.set_ime(context.as_ref()));
}

static HOST: la::Host = la::Host { set_title, resize, clipboard_types, clipboard_read, clipboard_put, wake, child_create, child_destroy, child_set, child_state, child_can_draw, child_make_current, child_swap, drag_accept, drag_out, set_ime };

// ---- the loop ----

struct Shell {
    args: Vec<u8>,
    world: Option<Loaded>,
    builder: Builder,
    vulkan: bool,
    started: Instant,
}

impl Shell {
    /// The window as it is now, for the world.
    fn info(&self) -> la::Info {
        let mut i = la::Info { fb_w: 0, fb_h: 0, scale: 1.0, refresh_hz: 0.0, area_w: 0, area_h: 0, uptime: self.started.elapsed().as_secs_f64(), native: la::NATIVE_NONE, native_display: 0, native_window: 0 };
        let vulkan = self.vulkan;
        with(|d| {
            if let Some(w) = d.window(WinId::MAIN) {
                (i.fb_w, i.fb_h, i.scale) = (w.fb_w, w.fb_h, w.scale);
            }
            i.refresh_hz = d.refresh_hz(WinId::MAIN);            let on = d.screen_of(WinId::MAIN);
            let screens = d.screens();
            if let Some(s) = screens.get(on).or_else(|| screens.first()) {
                (i.area_w, i.area_h) = ((s.avail_width * s.device_pixel_ratio) as i32, (s.avail_height * s.device_pixel_ratio) as i32);
            }
            if vulkan {
                use rdil_sys::vulkan::NativeWindow;
                match d.native_window(WinId::MAIN) {
                    Some(NativeWindow::Wayland { display, surface }) => (i.native, i.native_display, i.native_window) = (la::NATIVE_WAYLAND, display, surface as u64),
                    Some(NativeWindow::Xlib { display, window }) => (i.native, i.native_display, i.native_window) = (la::NATIVE_XLIB, display, window),
                    None => {}
                }
            }
        });
        i
    }

    /// OpenGL's context current on the window, for a call that draws or lets go.
    fn current(&self) -> bool {
        self.vulkan || with(|d| d.make_current(WinId::MAIN))
    }

    /// The world in `path` started; Err with the exit code it refused with.
    fn start(&mut self, path: &Path, handover: Option<&abi::Handover>) -> Result<(), i32> {
        let l = Loaded::load(path).map_err(|e| {
            println!("rdil-preview: {e}");
            1
        })?;
        if !self.current() {
            println!("rdil-preview: the window has no OpenGL context");
            return Err(1);
        }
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

    /// The world let go of; its handover when asked for.
    fn stop(&mut self, keep: bool) -> Option<Box<abi::Handover>> {
        let l = self.world.take()?;
        let mut h = keep.then(|| Box::new(abi::Handover::empty()));
        let p = h.as_mut().map_or(std::ptr::null_mut(), |b| &mut **b as *mut abi::Handover);
        // its renderer's objects go with it, out of this context
        let _ = self.current();
        // SAFETY: the world's call; the handover is ours and alive for it.
        unsafe { (l.stop)(p) };
        let path = l.path.clone();
        drop(l);
        let _ = std::fs::remove_file(&path);
        h
    }

    /// What the window system heard, to the world.
    fn forward(&self, events: Vec<Event>) {
        let Some(l) = &self.world else { return };
        let none = la::Event { kind: 0, key: 0, mods: 0, down: 0, repeat: 0, text: std::ptr::null(), len: 0, x: 0.0, y: 0.0, id: 0, pen: 0, pressure: 1.0, win: 0, items: std::ptr::null(), count: 0 };
        // SAFETY: the world's call, with a struct (and what it points at) alive for it.
        let send = |e: la::Event| unsafe { (l.event)(&e) };
        for e in events {
            match e {
                Event::Key { win, key, mods, text, down, repeat } => send(la::Event { kind: la::EVENT_KEY, key, mods, down: down.into(), repeat: repeat.into(), text: text.as_ptr(), len: text.len(), win: win.0, ..none }),
                Event::Back { win, down } => send(la::Event { kind: la::EVENT_KEY, key: keys::Key_Back, down: down.into(), win: win.0, ..none }),
                Event::Modifiers(mods) => send(la::Event { kind: la::EVENT_MODIFIERS, mods, ..none }),
                Event::Input { win, event } => {
                    let down = match event.kind {
                        InputKind::Press => la::TOUCH_PRESS,
                        InputKind::Move => la::TOUCH_MOVE,
                        InputKind::Release => la::TOUCH_RELEASE,
                        InputKind::Cancel => la::TOUCH_CANCEL,
                        _ => continue,
                    };
                    send(la::Event { kind: la::EVENT_TOUCH, down, x: event.x, y: event.y, id: event.id, pen: (event.device == PointerDevice::Stylus).into(), pressure: event.pressure, win: win.0, ..none });
                }
                Event::Lifecycle { active, suspended } => send(la::Event { kind: la::EVENT_ACTIVE, down: active.into(), repeat: suspended.into(), ..none }),
                Event::Ime { commit, text } => send(la::Event { kind: la::EVENT_IME, down: commit.into(), text: text.as_ptr(), len: text.len(), ..none }),
                Event::ImeDelete { before, after } => send(la::Event { kind: la::EVENT_IME_DELETE, key: before as i32, mods: after as i32, ..none }),
                Event::DragOver { win, x, y, mimes } => {
                    let list = mimes.join("\n");
                    send(la::Event { kind: la::EVENT_DRAG_OVER, x, y, text: list.as_ptr(), len: list.len(), win: win.0, ..none });
                }
                Event::DragLeave { win } => send(la::Event { kind: la::EVENT_DRAG_LEAVE, win: win.0, ..none }),
                Event::Drop { win, x, y, data } => {
                    let items: Vec<la::ClipItem> = data.iter().map(|(m, d)| la::ClipItem { mime: m.as_ptr(), mime_len: m.len(), data: d.as_ptr(), data_len: d.len() }).collect();
                    send(la::Event { kind: la::EVENT_DROP, x, y, win: win.0, items: items.as_ptr(), count: items.len(), ..none });
                }
                Event::DragOutEnded { taken, moved } => send(la::Event { kind: la::EVENT_DRAG_ENDED, down: taken.into(), repeat: moved.into(), ..none }),
                // the preview's popups stay inside its window: none of their own to close
                Event::Screens | Event::DismissPopups | Event::DragKeys { .. } | Event::DragCarries { .. } => {}
            }
        }
    }

    /// The mouse since the last call, to the world: the main window's, then each other's.
    fn pointer(&self) {
        let Some(l) = &self.world else { return };
        let mut wins = vec![WinId::MAIN];
        CHILDREN.with(|c| wins.extend(c.borrow().iter().copied()));
        for id in wins {
            let mut changes: Vec<la::Change> = Vec::new();
            let mut p = la::Pointer { win: id.0, flags: 0, x: 0.0, y: 0.0, valid: 0, wheel_x: 0.0, wheel_y: 0.0, changes: std::ptr::null(), count: 0 };
            with(|d| {
                if let Some(w) = d.window(id) {
                    if std::mem::take(&mut w.pointer_left) {
                        p.flags |= la::POINTER_LEFT;
                    }
                    if std::mem::take(&mut w.cancel) {
                        p.flags |= la::POINTER_CANCEL;
                    }
                    let m = &mut w.input;
                    (p.x, p.y, p.valid) = (m.x, m.y, m.valid.into());
                    (p.wheel_x, p.wheel_y) = (std::mem::take(&mut m.wheel_x), std::mem::take(&mut m.wheel_y));
                    changes.extend(m.changes.drain(..).map(|c| la::Change { x: c.x, y: c.y, down: c.down.into(), button: c.button.into(), mods: c.mods }));
                }
            });
            p.changes = changes.as_ptr();
            p.count = changes.len();
            // SAFETY: the world's call; the struct and the changes are alive for it.
            unsafe { (l.pointer)(&p) };
        }
    }

    /// One frame of the world's, shown. Some when the run ends with it.
    fn frame(&mut self) -> Option<i32> {
        if !self.current() {
            return None;
        }
        with(|d| d.begin_present(WinId::MAIN));
        let info = self.info();
        let l = self.world.as_ref()?;
        // SAFETY: the world's call; the struct is alive for it.
        let rc = unsafe { (l.frame)(&info) };
        if rc != abi::FRAME_GO_ON {
            return Some(rc);
        }
        // (Vulkan presented inside the call)
        if !self.vulkan && !with(|d| d.swap(WinId::MAIN, None)) {
            println!("rdil-preview: the graphics context was lost");
            return Some(1);
        }
        with(|d| {
            if let Some(w) = d.window(WinId::MAIN) {
                (w.wants_frame, w.resized) = (false, false);
            }
        });
        None
    }

    fn rebuild(&mut self) {
        if self.builder.rebuild()
            && let Some(l) = &self.world
        {
            l.note(abi::NOTE_BUILDING, "");
        }
    }

    /// The rebuild running: when it is over, the new world swapped in, or the old one told
    /// what failed.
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
                // under a name of its own: glibc keeps what it loaded from a path
                if let Some(old) = old {
                    let again = old.with_extension("again.so");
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

    /// Waits for the window system, a posted wake, or `timeout`; then handles what came.
    fn wait(timeout: Duration) {
        let ready_now = !with(|d| d.prepare());
        let mut fds = with(|d| d.fds());
        let n = fds.len();
        fds.extend(WAKE.get().map(sys::WakeFd::fd));
        let repeat = with(|d| d.repeat_timeout_ms());
        let ms = if ready_now { 0 } else { repeat.unwrap_or(u32::MAX).min(timeout.as_millis() as u32) };
        let mut ready = Vec::new();
        sys::wait(&fds, Some(ms), &mut ready);
        let readable = ready.iter().take(n).any(|&r| r);
        with(|d| {
            d.dispatch(readable);
            if d.repeat_timeout_ms() == Some(0) {
                d.repeat_tick();
            }
        });
        if let Some(w) = WAKE.get() {
            w.drain();
        }
    }

    /// Until the window is closed or the world says the run is over.
    fn run_loop(&mut self) -> i32 {
        let mut last = Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now);
        loop {
            // no faster than the display takes frames (X11 has no frame callbacks to
            // wait for); a little under its period, so a frame is never a period late
            let hz = with(|d| d.refresh_hz(WinId::MAIN));
            let frame = if hz > 1.0 { Duration::from_secs_f32(0.9 / hz) } else { Duration::from_millis(15) };
            let (open, drawable) = with(|d| {
                let can = d.can_draw(WinId::MAIN);
                d.window(WinId::MAIN).map_or((false, false), |w| (!w.close_requested, can && !w.suspended && w.fb_w > 0 && w.fb_h > 0))
            });
            if !open {
                return 0;
            }
            let until_next = frame.saturating_sub(last.elapsed());
            Shell::wait(if drawable { until_next } else { Duration::from_millis(50) });
            let events = with(|d| d.events());
            self.forward(events);
            self.pointer();
            let drawable = with(|d| d.can_draw(WinId::MAIN) && d.window(WinId::MAIN).is_some_and(|w| !w.suspended && w.fb_w > 0 && w.fb_h > 0));
            if drawable && last.elapsed() >= frame {
                last = Instant::now();
                if let Some(code) = self.frame() {
                    return code;
                }
            }
            self.requests();
            if self.builder.changed() {
                self.rebuild();
            }
            self.poll_build();
        }
    }
}

pub fn run() -> std::process::ExitCode {
    let started = Instant::now();
    let args = Args::read("librdil_preview_world.so");
    let vulkan = args.value("--renderer") == Some("vulkan");
    // --list and --help print and end: they need no window, but the world is what knows
    // small until the world says: one larger than the work area is maximised by the
    // window manager, and stays that way through the resize
    let spec = WindowSpec { title: "rdil-preview".to_string(), app_id: "rdil-preview".to_string(), width: 480, height: 360, ..WindowSpec::default() };
    let Some(mut d) = display::open(&spec, args.value("--backend").unwrap_or("")) else {
        println!("rdil-preview: no window could be opened: neither a Wayland nor an X11 display is usable");
        return std::process::ExitCode::from(1);
    };
    if vulkan {
        d.set_presenter(Presenter::Own);
    }
    DISPLAY.with(|x| *x.borrow_mut() = Some(d));
    if let Some(w) = sys::WakeFd::new() {
        let _ = WAKE.set(w);
    }
    // the compositor's first word on the window's size
    let asked = Instant::now();
    while !with(|d| d.window(WinId::MAIN).is_some_and(|w| w.configured)) && asked.elapsed() < Duration::from_secs(5) {
        Shell::wait(Duration::from_millis(20));
    }

    let builder = Builder::new(&args, None);
    let mut sh = Shell { args: args.packed(), world: None, builder, vulkan, started };
    let code = match sh.builder.copy_built() {
        Ok(first) => match sh.start(&first, None) {
            Ok(()) => {
                if !sh.builder.watch.is_empty() && sh.builder.watching {
                    println!("rdil-preview: watching {} file(s); save one to reload", sh.builder.watch.len());
                }
                sh.run_loop()
            }
            Err(rc) => {
                let _ = std::fs::remove_file(&first);
                rc
            }
        },
        Err(e) => {
            println!("rdil-preview: {e} (build it first: tools/preview.sh)");
            1
        }
    };
    sh.stop(false);
    sh.builder.end();
    DISPLAY.with(|x| *x.borrow_mut() = None);
    std::process::ExitCode::from(code.clamp(0, 255) as u8)
}
