//! The Wayland backend (DIL's dil_desktop_wayland.cpp): xdg-shell toplevels, the frame the
//! compositor draws (xdg-decoration), else libdecor's, else rdil's own title bar; EGL
//! windows paced by frame callbacks; fractional scale; the seat's pointer, keyboard, touch,
//! gestures and pen (input.rs); text-input-v3 (ime.rs); the clipboard and drag and drop
//! (data.rs).
//!
//! **xdg-foreign is not used** unless DIL_WL_EXPORT=1: GNOME 46's mutter takes the whole
//! session down when a client with an exported window goes away.

mod csd;
mod data;
mod ime;
mod input;
mod popup;

use crate::display::{ChildSpec, Display, Event, ImeContext, PopupSpec, Presenter, WinId, Window, WindowSpec};
use rdil_render::draw::{ClipRect, DrawList};
use rdil_sys::linux::egl;
use rdil_sys::linux::sys;
use rdil_sys::linux::wayland::*;
use std::os::fd::RawFd;

const SKIP_ENV: &str = "DIL_WL_SKIP";

/// What the compositor offers that rdil uses; [`Id::NONE`] for what it does not.
#[derive(Default)]
struct Globals {
    compositor: Id,
    shm: Id,
    wm_base: Id,
    seat: Id,
    viewporter: Id,
    fractional: Id,
    cursor_shapes: Id,
    decorations: Id,
    exporter: Id,
    gestures: Id,
    tablets: Id,
    text_input: Id,
    data: Id,
    activation: Id,
}

#[derive(Default)]
struct Output {
    id: Id,
    global: u32,
    name: String,
    make: String,
    model: String,
    x: i32,
    y: i32,
    mm_w: i32,
    mode_w: i32,
    mode_h: i32,
    /// the current mode's, mHz
    mode_mhz: i32,
    scale: i32,
}

/// One toplevel.
#[derive(Default)]
struct Surf {
    surface: Id,
    xdg_surface: Id,
    toplevel: Id,
    decoration: Id,
    frame: Option<Frame>,
    viewport: Id,
    fractional: Id,
    exported: Id,
    exported_handle: String,
    /// the frame callback a present asked for
    frame_cb: Id,
    frame_pending: bool,
    /// a frame was refused while one was pending
    deferred: bool,
    /// a frame was committed past the pending callback (can_draw_for_input)
    early: bool,
    /// the scale in 120ths
    scale120: u32,
    /// The integer buffer scale (no fractional-scale): what the window is drawn at, and
    /// what the surface was last told (0: never, which is 1). Told with the buffer drawn at
    /// it (begin_present), never before: a commit in between -- libdecor's, after a
    /// configure -- would pair the new scale with the old buffer, and a buffer whose size
    /// is no multiple of its scale is a protocol error (invalid_size) that ends the
    /// connection.
    buffer_scale: (i32, i32),
    entered: Vec<Id>,
    egl: Option<EglWindow>,
    /// what the last configure asked for, logical
    configure: (i32, i32),
    states: u32,
    floating: (i32, i32),
    min: (i32, i32),
    max: (i32, i32),
    /// the size it was asked for
    want: (i32, i32),
    configured: bool,
    /// rdil draws its title bar
    csd: bool,
    title: String,
    win: Window,
    /// a popup's (popup.rs): an xdg_popup of the window it was opened from
    popup: Option<popup::PopupRole>,
}

/// What gives a surface its role ([`Wayland::give_role`]).
struct Role {
    app_id: String,
    maximised: bool,
    server: bool,
    no_frame: bool,
    frameless: bool,
    owner: Option<WinId>,
}

pub(crate) struct Wayland {
    conn: Connection,
    g: Globals,
    registry: Id,
    outputs: Vec<Output>,
    /// by WinId
    surfs: Vec<Option<Surf>>,
    ctx: Option<egl::Context>,
    presenter: Presenter,
    decor: Option<Decor>,
    events: Vec<Event>,
    seat: input::Seat,
    data: data::Data,
    ime: ime::Ime,
    csd: csd::Csd,
    dead: bool,
    reading: bool,
    /// the last input's serial, for what the compositor wants one for
    input_serial: u32,
    hidden: bool,
    /// what the main window was made with, to make it one again (stay_hidden, show)
    main_role: Option<Role>,
    last_lifecycle: (bool, bool),
    /// the popups with an xdg_popup, bottom first: xdg-shell's popups are a stack
    popup_stack: Vec<WinId>,
    /// A Window asked forward while no window of the app had the keyboard -- the windows a
    /// session opens at the start, one of them the one used last: asked again once one has it
    /// (a compositor lets a window come forward only for a token made with the keyboard's own
    /// serial).
    raise_wanted: Option<WinId>,
    /// a token asked for to bring a window of ours forward, and which
    raise_token: Option<(Id, WinId)>,
    /// a token asked for a program about to be started, and it once it came
    launch: Option<(Id, Option<String>)>,
}

/// DIL_WL_SKIP=a,b: globals not to bind, to find which one a compositor misbehaves with.
fn skipped(interface: &str) -> bool {
    std::env::var(SKIP_ENV).is_ok_and(|v| v.split(',').any(|s| s == interface))
}

fn forced_scale120() -> Option<u32> {
    let s: f32 = std::env::var("DIL_FORCE_SCALE").ok()?.parse().ok()?;
    (0.5..=8.0).contains(&s).then_some((s * 120.0 + 0.5) as u32)
}

impl Wayland {
    pub fn open(spec: &WindowSpec) -> Option<Wayland> {
        let Some(conn) = Connection::connect() else {
            rdil_core::log::info("rdil", &format!("cannot connect to the Wayland display (WAYLAND_DISPLAY={})", std::env::var("WAYLAND_DISPLAY").unwrap_or_default()));
            return None;
        };
        let registry = conn.create(conn.display(), wl_display::req::GET_REGISTRY, &[Arg::NewId], &WL_REGISTRY, 1);
        let mut w = Wayland {
            conn,
            g: Globals::default(),
            registry,
            outputs: Vec::new(),
            surfs: Vec::new(),
            ctx: None,
            presenter: Presenter::Egl,
            decor: None,
            events: Vec::new(),
            seat: input::Seat::new(),
            data: data::Data::default(),
            ime: ime::Ime::default(),
            csd: csd::Csd::default(),
            dead: false,
            reading: false,
            input_serial: 0,
            hidden: spec.hidden,
            main_role: None,
            last_lifecycle: (false, false),
            popup_stack: Vec::new(),
            raise_wanted: None,
            raise_token: None,
            launch: None,
        };
        w.roundtrip();
        w.roundtrip(); // the globals' own events: outputs, seat capabilities
        if w.g.compositor.is_none() || w.g.wm_base.is_none() {
            rdil_core::log::error("rdil", &format!("the compositor offers no {}", if w.g.compositor.is_none() { "wl_compositor" } else { "xdg_wm_base" }));
            return None;
        }
        w.bind_seat_extras();
        let force = std::env::var("DIL_DECORATIONS").unwrap_or_default(); // "server" | "libdecor" | "none" (tests)
        let server = w.g.decorations.is_some() && (force.is_empty() || force == "server");
        if !server && (force.is_empty() || force == "libdecor") {
            w.decor = Decor::new(&w.conn);
        }
        if let Some(d) = &w.decor {
            d.set_default_size(spec.width, spec.height);
        }
        let child = ChildSpec { title: spec.title.clone(), width: spec.width, height: spec.height, ..ChildSpec::default() };
        let id = w.make_surface(&child, &spec.app_id, (spec.min_w, spec.min_h), spec.maximised, server, force == "none")?;
        debug_assert_eq!(id, WinId::MAIN);
        let s = w.surf(id)?;
        let kind = if s.frame.is_some() {
            "libdecor"
        } else if s.decoration.is_some() {
            "the compositor's (xdg-decoration)"
        } else if s.csd {
            "rdil's own"
        } else {
            "none"
        };
        rdil_core::log::info("rdil", &format!("window frame: {kind}"));
        w.activate_launcher_token();
        let ctx = match unsafe_context(&w.conn) {
            Ok(c) => c,
            Err(e) => {
                rdil_core::log::error("rdil", &e);
                return None;
            }
        };
        w.ctx = Some(ctx);
        if !w.make_egl_window(WinId::MAIN) {
            return None;
        }
        w.make_current(WinId::MAIN);
        w.export_main();
        if let Some(s) = w.surf(id) {
            let (frac, scale, lw, lh, fw, fh) = (s.fractional.is_some(), s.scale120, s.win.logical_w, s.win.logical_h, s.win.fb_w, s.win.fb_h);
            rdil_core::log::info("rdil", &format!("scale {} ({}), window {lw}x{lh} logical, {fw}x{fh} px", rdil_core::text::fixed(f64::from(scale) / 120.0, 2), if frac { "fractional" } else { "integer" }));
        }
        Some(w)
    }

    fn surf(&mut self, id: WinId) -> Option<&mut Surf> {
        self.surfs.get_mut(id.0 as usize)?.as_mut()
    }

    fn surf_ref(&self, id: WinId) -> Option<&Surf> {
        self.surfs.get(id.0 as usize)?.as_ref()
    }

    fn ids(&self) -> impl Iterator<Item = (WinId, &Surf)> {
        self.surfs.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (WinId(i as u32), s)))
    }

    /// Which windows wait for the host to look at them, a bit each.
    fn flagged(&self) -> u64 {
        self.ids().filter(|(_, s)| s.win.wants_frame || s.win.resized || s.win.close_requested).fold(0, |m, (id, _)| m | (1 << id.0.min(63)))
    }

    /// The first window `f` answers for.
    fn find_surf(&self, f: impl Fn(&Surf) -> bool) -> Option<WinId> {
        self.ids().find(|(_, s)| f(s)).map(|(i, _)| i)
    }

    /// Which window a wl_surface is; None for one not ours (libdecor's borders).
    fn window_of_surface(&self, surface: Id) -> Option<WinId> {
        if surface.is_none() {
            return None;
        }
        self.ids().find(|(_, s)| s.surface == surface).map(|(i, _)| i)
    }

    fn roundtrip(&mut self) {
        if !self.conn.roundtrip() {
            self.lost();
        }
        self.handle_events();
    }

    fn lost(&mut self) {
        if !self.dead {
            self.dead = true;
            rdil_core::log::error("rdil", &format!("the Wayland connection is gone (error {})", self.conn.error()));
        }
        if let Some(s) = self.surf(WinId::MAIN) {
            s.win.close_requested = true;
        }
    }

    fn global(&mut self, name: u32, interface: &str, version: u32) {
        if skipped(interface) {
            return;
        }
        let r = self.registry;
        let bind = |c: &Connection, i: &'static Interface, want: u32| c.bind(r, name, i, version.min(want));
        match interface {
            "wl_compositor" => self.g.compositor = bind(&self.conn, &WL_COMPOSITOR, 6),
            "wl_shm" => self.g.shm = bind(&self.conn, &WL_SHM, 1),
            // 6: a window hidden behind others is told it is suspended
            "xdg_wm_base" => self.g.wm_base = bind(&self.conn, &XDG_WM_BASE, 6),
            "wl_seat" if self.g.seat.is_none() => self.g.seat = bind(&self.conn, &WL_SEAT, 8),
            "wl_output" => {
                let id = bind(&self.conn, &WL_OUTPUT, 4);
                self.outputs.push(Output { id, global: name, scale: 1, ..Output::default() });
            }
            "wp_viewporter" => self.g.viewporter = bind(&self.conn, &WP_VIEWPORTER, 1),
            "wp_fractional_scale_manager_v1" => self.g.fractional = bind(&self.conn, &WP_FRACTIONAL_SCALE_MANAGER_V1, 1),
            "wp_cursor_shape_manager_v1" => self.g.cursor_shapes = bind(&self.conn, &WP_CURSOR_SHAPE_MANAGER_V1, 1),
            "zxdg_decoration_manager_v1" => self.g.decorations = bind(&self.conn, &ZXDG_DECORATION_MANAGER_V1, 1),
            "zxdg_exporter_v2" if std::env::var("DIL_WL_EXPORT").is_ok_and(|v| v.starts_with('1')) => self.g.exporter = bind(&self.conn, &ZXDG_EXPORTER_V2, 1),
            "zwp_pointer_gestures_v1" => self.g.gestures = bind(&self.conn, &ZWP_POINTER_GESTURES_V1, 1),
            "zwp_tablet_manager_v2" => self.g.tablets = bind(&self.conn, &ZWP_TABLET_MANAGER_V2, 1),
            "zwp_text_input_manager_v3" => self.g.text_input = bind(&self.conn, &ZWP_TEXT_INPUT_MANAGER_V3, 1),
            "wl_data_device_manager" => self.g.data = bind(&self.conn, &WL_DATA_DEVICE_MANAGER, 3),
            "xdg_activation_v1" => self.g.activation = bind(&self.conn, &XDG_ACTIVATION_V1, 1),
            _ => {}
        }
    }

    // ---- making windows ----

    fn make_surface(&mut self, spec: &ChildSpec, app_id: &str, min: (i32, i32), maximised: bool, server: bool, no_frame: bool) -> Option<WinId> {
        let want = (spec.width.max(1), spec.height.max(1));
        let id = WinId(self.surfs.iter().position(Option::is_none).unwrap_or(self.surfs.len()) as u32);
        let c = &self.conn;
        let surface = c.create(self.g.compositor, wl_compositor::req::CREATE_SURFACE, &[Arg::NewId], &WL_SURFACE, c.version(self.g.compositor));
        // the scale before the first configure: the largest output's, until the
        // compositor says
        let scale = forced_scale120().unwrap_or_else(|| self.outputs.iter().map(|o| o.scale).max().unwrap_or(1).max(1) as u32 * 120);
        let mut s = Surf { surface, scale120: scale, configure: want, want, min, title: spec.title.clone(), ..Surf::default() };
        s.win.logical_w = want.0;
        s.win.logical_h = want.1;
        if self.g.fractional.is_some() && self.g.viewporter.is_some() {
            s.viewport = c.create(self.g.viewporter, wp_viewporter::req::GET_VIEWPORT, &[Arg::NewId, Arg::Object(surface)], &WP_VIEWPORT, 1);
            s.fractional = c.create(self.g.fractional, wp_fractional_scale_manager_v1::req::GET_FRACTIONAL_SCALE, &[Arg::NewId, Arg::Object(surface)], &WP_FRACTIONAL_SCALE_V1, 1);
        }
        let owner = if spec.independent { None } else { spec.owner.or((id != WinId::MAIN).then_some(WinId::MAIN)) };
        let role = Role { app_id: app_id.to_string(), maximised, server, no_frame, frameless: spec.frameless, owner };
        self.give_role(&mut s, &role)?;
        if id == WinId::MAIN {
            self.main_role = Some(role);
        }
        if id.0 as usize == self.surfs.len() {
            self.surfs.push(Some(s));
        } else {
            self.surfs[id.0 as usize] = Some(s);
        }
        self.await_configure(id);
        if !self.surf(id).is_some_and(|s| s.configured) {
            rdil_core::log::error("rdil", "the compositor never configured the window");
            self.destroy_surface(id);
            return None;
        }
        Some(id)
    }

    /// The surface made a window of the desktop's: libdecor's frame or an xdg_toplevel, which
    /// asks for its first configure. `s` is not in the list yet (or was taken out of it).
    fn give_role(&self, s: &mut Surf, r: &Role) -> Option<()> {
        let c = &self.conn;
        if let Some(decor) = self.decor.as_ref().filter(|_| !r.frameless) {
            let mut f = decor.decorate(c, s.surface)?;
            decor.set_title(&f, &s.title);
            decor.set_app_id(&f, &r.app_id);
            if s.min.0 > 0 && s.min.1 > 0 {
                decor.set_size_limits(&f, s.min, (0, 0));
            }
            if r.maximised {
                decor.set_maximised(&f, true);
            }
            if let Some(p) = r.owner.and_then(|o| self.surfs.get(o.0 as usize)?.as_ref()?.frame.as_ref()) {
                decor.set_parent(&f, Some(p));
            }
            decor.map(c, &mut f);
            s.frame = Some(f);
        } else {
            let version = c.version(self.g.wm_base);
            s.xdg_surface = c.create(self.g.wm_base, xdg_wm_base::req::GET_XDG_SURFACE, &[Arg::NewId, Arg::Object(s.surface)], &XDG_SURFACE, version);
            s.toplevel = c.create(s.xdg_surface, xdg_surface::req::GET_TOPLEVEL, &[Arg::NewId], &XDG_TOPLEVEL, version);
            c.request(s.toplevel, xdg_toplevel::req::SET_TITLE, &[Arg::Str(&s.title)]);
            c.request(s.toplevel, xdg_toplevel::req::SET_APP_ID, &[Arg::Str(&r.app_id)]);
            if s.min.0 > 0 && s.min.1 > 0 {
                c.request(s.toplevel, xdg_toplevel::req::SET_MIN_SIZE, &[Arg::Int(s.min.0), Arg::Int(s.min.1)]);
            }
            if r.maximised {
                c.request(s.toplevel, xdg_toplevel::req::SET_MAXIMIZED, &[]);
            }
            if let Some(p) = r.owner.and_then(|o| self.surfs.get(o.0 as usize)?.as_ref()) {
                let parent = p.frame.as_ref().map_or(p.toplevel, Frame::toplevel);
                if parent.is_some() {
                    c.request(s.toplevel, xdg_toplevel::req::SET_PARENT, &[Arg::Object(parent)]);
                }
            }
            if r.server && !r.frameless && self.g.decorations.is_some() {
                s.decoration = c.create(self.g.decorations, zxdg_decoration_manager_v1::req::GET_TOPLEVEL_DECORATION, &[Arg::NewId, Arg::Object(s.toplevel)], &ZXDG_TOPLEVEL_DECORATION_V1, 1);
                c.request(s.decoration, zxdg_toplevel_decoration_v1::req::SET_MODE, &[Arg::Uint(zxdg_toplevel_decoration_v1::mode::SERVER_SIDE)]);
            }
            s.csd = !r.frameless && !r.no_frame && s.decoration.is_none();
            c.request(s.surface, wl_surface::req::COMMIT, &[]); // asks for the first configure
        }
        Some(())
    }

    /// The first configure after [`Wayland::give_role`], waited for.
    fn await_configure(&mut self, id: WinId) {
        for _ in 0..50 {
            if self.surf(id).is_some_and(|s| s.configured) || self.dead {
                break;
            }
            self.roundtrip();
            if let Some(d) = &self.decor {
                d.dispatch();
            }
            self.handle_decor();
        }
    }

    /// A toplevel with no buffer is not on the screen, but it is a window to the compositor
    /// all the same: GNOME's dock showed a button for it, which brought nothing forward. A
    /// main window that is to stay hidden has none until show().
    fn drop_main_role(&mut self) {
        let Some(s) = self.surfs.get_mut(WinId::MAIN.0 as usize).and_then(Option::as_mut) else { return };
        let c = &self.conn;
        c.destroy(s.exported, Some(zxdg_exported_v2::req::DESTROY)); // before the toplevel it names
        c.destroy(s.decoration, Some(zxdg_toplevel_decoration_v1::req::DESTROY));
        match (s.frame.take(), self.decor.as_ref()) {
            (Some(f), Some(d)) => d.unframe(c, f),
            _ => {
                c.destroy(s.toplevel, Some(xdg_toplevel::req::DESTROY));
                c.destroy(s.xdg_surface, Some(xdg_surface::req::DESTROY));
            }
        }
        (s.exported, s.decoration, s.toplevel, s.xdg_surface) = (Id::NONE, Id::NONE, Id::NONE, Id::NONE);
        s.exported_handle.clear();
        self.roundtrip();
    }

    /// ...and has it again: what [`Wayland::drop_main_role`] took.
    fn restore_main_role(&mut self) {
        let at = WinId::MAIN.0 as usize;
        let Some(role) = self.main_role.take() else { return };
        let Some(mut s) = self.surfs.get_mut(at).and_then(Option::take) else { return };
        if s.frame.is_some() || s.toplevel.is_some() {
            self.surfs[at] = Some(s);
            self.main_role = Some(role);
            return;
        }
        s.configured = false;
        let given = self.give_role(&mut s, &role).is_some();
        self.surfs[at] = Some(s);
        self.main_role = Some(role);
        if given {
            self.await_configure(WinId::MAIN);
            self.export_main();
        }
        // (configured before: so it stays for the windows made meanwhile, whatever came of this)
        if let Some(s) = self.surf(WinId::MAIN) {
            s.configured = true;
        }
    }

    fn make_egl_window(&mut self, id: WinId) -> bool {
        let Some(ctx) = self.ctx.as_ref() else { return false };
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return false };
        s.egl = EglWindow::new(&self.conn, ctx, s.surface, s.win.fb_w, s.win.fb_h);
        if s.egl.is_none() {
            rdil_core::log::error("rdil", "cannot make an EGL window (libwayland-egl)");
        }
        s.egl.is_some()
    }

    /// The launcher's activation token (GNOME's shell, a file manager, a terminal that has
    /// one): given to the compositor for this window before its first frame, so it comes to
    /// the front however long the app took to start.
    fn activate_launcher_token(&mut self) {
        let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|v| std::env::var(v).ok().filter(|t| !t.is_empty()));
        if let Some(t) = token
            && self.g.activation.is_some()
        {
            self.raise(WinId::MAIN, &t);
            rdil_core::log::info("rdil", "window activated with the launcher's token");
        }
        // (the variables stay: removing them is unsound once threads run, and the host's
        // own children are started with them taken out)
    }

    /// A token asked for with the last input's serial, for the window with the keyboard.
    fn ask_token(&mut self) -> Id {
        let t = self.conn.create(self.g.activation, xdg_activation_v1::req::GET_ACTIVATION_TOKEN, &[Arg::NewId], &XDG_ACTIVATION_TOKEN_V1, 1);
        self.conn.request(t, xdg_activation_token_v1::req::SET_SERIAL, &[Arg::Uint(self.input_serial), Arg::Object(self.g.seat)]);
        if let Some(s) = self.surf_ref(self.seat.focus).map(|s| s.surface) {
            self.conn.request(t, xdg_activation_token_v1::req::SET_SURFACE, &[Arg::Object(s)]);
        }
        self.conn.request(t, xdg_activation_token_v1::req::COMMIT, &[]);
        t
    }

    fn drop_token(&mut self, t: Id) {
        self.conn.destroy(t, Some(xdg_activation_token_v1::req::DESTROY));
    }

    fn token_came(&mut self, id: Id, token: String) {
        if let Some(l) = self.launch.as_mut().filter(|l| l.0 == id) {
            l.1 = Some(token);
        } else if let Some((t, win)) = self.raise_token.take_if(|r| r.0 == id) {
            self.drop_token(t);
            self.raise(win, &token);
        }
    }

    /// A window of ours asked forward by the app itself: with a token of our own.
    fn raise_by_input(&mut self, id: WinId) {
        if self.popup_stack.contains(&id) || self.surf_ref(id).is_none() {
            return;
        }
        // No window of the app has the keyboard yet (the start): there is nothing to make a
        // token with that a compositor would honour. Asked again when one has it.
        if !self.seat.focused || self.input_serial == 0 || self.g.seat.is_none() {
            self.raise_wanted = Some(id);
            return;
        }
        self.raise_wanted = None;
        // asked again before the last answer: that one is not wanted now
        if let Some((old, _)) = self.raise_token.take() {
            self.drop_token(old);
        }
        let t = self.ask_token();
        self.raise_token = Some((t, id));
        self.conn.flush();
    }

    fn raise_wanted_now(&mut self) {
        if let Some(id) = self.raise_wanted.take() {
            self.raise_by_input(id);
        }
    }

    fn export_main(&mut self) {
        if self.g.exporter.is_none() {
            return;
        }
        let Some(surface) = self.surf_ref(WinId::MAIN).map(|s| s.surface) else { return };
        let e = self.conn.create(self.g.exporter, zxdg_exporter_v2::req::EXPORT_TOPLEVEL, &[Arg::NewId, Arg::Object(surface)], &ZXDG_EXPORTED_V2, 1);
        if let Some(s) = self.surf(WinId::MAIN) {
            s.exported = e;
        }
        self.roundtrip();
    }

    fn destroy_surface(&mut self, id: WinId) {
        // off the popups' stack first: those opened on top of it go before it does
        self.unstack_popup(id);
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::take) else { return };
        let c = &self.conn;
        if let (Some(w), Some(ctx)) = (s.egl, self.ctx.as_ref()) {
            w.destroy(ctx);
        }
        if let Some(p) = &s.popup {
            c.destroy(p.xdg_popup, Some(xdg_popup::req::DESTROY));
        }
        c.destroy(s.exported, Some(zxdg_exported_v2::req::DESTROY));
        c.destroy(s.decoration, Some(zxdg_toplevel_decoration_v1::req::DESTROY));
        match (s.frame, self.decor.as_ref()) {
            (Some(f), Some(d)) => d.unframe(c, f),
            _ => {
                c.destroy(s.toplevel, Some(xdg_toplevel::req::DESTROY));
                c.destroy(s.xdg_surface, Some(xdg_surface::req::DESTROY));
            }
        }
        c.destroy(s.fractional, Some(wp_fractional_scale_v1::req::DESTROY));
        c.destroy(s.viewport, Some(wp_viewport::req::DESTROY));
        c.destroy(s.frame_cb, None);
        c.destroy(s.surface, Some(wl_surface::req::DESTROY));
        self.seat.window_gone(id);
        self.data.window_gone(id);
    }

    // ---- size and scale ----

    fn update_geometry(&mut self, id: WinId) {
        let compositor = self.g.compositor;
        let conn = &self.conn;
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        let (lw, lh) = (s.win.logical_w.max(1), s.win.logical_h.max(1));
        let (fw, fh, scale);
        if s.viewport.is_some() {
            scale = s.scale120 as f32 / 120.0;
            // round half up, as the protocol says
            fw = (lw * s.scale120 as i32 + 60) / 120;
            fh = (lh * s.scale120 as i32 + 60) / 120;
            conn.request(s.surface, wl_surface::req::SET_BUFFER_SCALE, &[Arg::Int(1)]);
            conn.request(s.viewport, wp_viewport::req::SET_DESTINATION, &[Arg::Int(lw), Arg::Int(lh)]);
        } else {
            let k = s.scale120.div_ceil(120).max(1) as i32;
            scale = k as f32;
            fw = lw * k;
            fh = lh * k;
            // told with the first buffer of this size (begin_present)
            s.buffer_scale.0 = k;
        }
        if fw != s.win.fb_w || fh != s.win.fb_h || scale != s.win.scale {
            s.win.fb_w = fw;
            s.win.fb_h = fh;
            s.win.scale = scale;
            s.win.resized = true;
            s.win.wants_frame = true;
        }
        if let Some(w) = &s.egl {
            w.resize(fw, fh);
        }
        // a popup's window is see-through round its content, where its shadow is drawn
        if s.popup.is_some() {
            return;
        }
        // a window is opaque: the compositor need not blend it
        let r = conn.create(compositor, wl_compositor::req::CREATE_REGION, &[Arg::NewId], &WL_REGION, 1);
        conn.request(r, wl_region::req::ADD, &[Arg::Int(0), Arg::Int(0), Arg::Int(lw), Arg::Int(lh)]);
        conn.request(s.surface, wl_surface::req::SET_OPAQUE_REGION, &[Arg::Object(r)]);
        conn.destroy(r, Some(wl_region::req::DESTROY));
    }

    fn apply_size(&mut self, id: WinId, w: i32, h: i32) {
        if let Some(s) = self.surf(id) {
            s.win.logical_w = w.max(1);
            s.win.logical_h = h.max(1);
        }
        self.update_geometry(id);
    }

    fn set_scale120(&mut self, id: WinId, scale: u32) {
        let scale = forced_scale120().unwrap_or(scale);
        let Some(s) = self.surf(id) else { return };
        if scale == 0 || scale == s.scale120 {
            return;
        }
        s.scale120 = scale;
        if s.configured {
            self.update_geometry(id);
        }
    }

    /// With no fractional scale: the largest of the outputs the window is on.
    fn integer_scale_from_outputs(&mut self, id: WinId) {
        let Some(s) = self.surf_ref(id) else { return };
        if s.fractional.is_some() || s.entered.is_empty() {
            return;
        }
        let k = s.entered.iter().filter_map(|e| self.outputs.iter().find(|o| o.id == *e)).map(|o| o.scale).max().unwrap_or(1).max(1);
        self.set_scale120(id, k as u32 * 120);
    }

    fn clamp(s: &Surf, w: i32, h: i32) -> (i32, i32) {
        let mut w = w.max(s.min.0);
        let mut h = h.max(s.min.1);
        if s.max.0 > 0 {
            w = w.min(s.max.0.max(s.min.0));
        }
        if s.max.1 > 0 {
            h = h.min(s.max.1.max(s.min.1));
        }
        (w.max(1), h.max(1))
    }

    fn lifecycle(&mut self) {
        let active = self.ids().any(|(_, s)| s.win.active);
        let suspended = self.surf_ref(WinId::MAIN).is_some_and(|s| s.win.suspended);
        if (active, suspended) != self.last_lifecycle {
            self.last_lifecycle = (active, suspended);
            self.events.push(Event::Lifecycle { active, suspended });
        }
    }

    fn xdg_configure(&mut self, id: WinId, serial: u32) {
        let conn = &self.conn;
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        conn.request(s.xdg_surface, xdg_surface::req::ACK_CONFIGURE, &[Arg::Uint(serial)]);
        let has = |state: u32| s.states & (1 << state) != 0;
        let max = has(xdg_toplevel::state::MAXIMIZED);
        let full = has(xdg_toplevel::state::FULLSCREEN);
        s.win.maximised = max;
        s.win.fullscreen = full;
        s.win.suspended = has(xdg_toplevel::state::SUSPENDED);
        let (mut w, mut h) = s.configure;
        if w <= 0 || h <= 0 {
            // ours to choose: what it had, or what was asked the first time
            w = if s.floating.0 > 0 { s.floating.0 } else { s.want.0 };
            h = if s.floating.1 > 0 { s.floating.1 } else { s.want.1 };
            (w, h) = Self::clamp(s, w, h);
        } else if !max && !full {
            s.floating = (w, h);
        }
        s.configured = true;
        s.win.configured = true;
        s.win.wants_frame = true;
        self.apply_size(id, w, h);
        self.lifecycle();
    }

    fn handle_decor(&mut self) {
        while let Some(e) = self.decor.as_ref().and_then(Decor::next_event) {
            let key = match &e {
                DecorEvent::Configure { frame, .. } | DecorEvent::Close { frame } | DecorEvent::Commit { frame } => *frame,
            };
            let Some(id) = self.ids().find(|(_, s)| s.frame.as_ref().is_some_and(|f| f.key() == key)).map(|(i, _)| i) else {
                // the first configure can come before the window is listed
                continue;
            };
            match e {
                DecorEvent::Close { .. } => {
                    if let Some(s) = self.surf(id) {
                        s.win.close_requested = true;
                        s.win.wants_frame = true;
                    }
                }
                DecorEvent::Commit { .. } => {
                    let surface = self.surf_ref(id).map_or(Id::NONE, |s| s.surface);
                    self.conn.request(surface, wl_surface::req::COMMIT, &[]);
                }
                DecorEvent::Configure { size, state, .. } => self.decor_configure(id, size, state),
            }
        }
    }

    fn decor_configure(&mut self, id: WinId, size: Option<(i32, i32)>, state: i32) {
        let conn = &self.conn;
        let decor = self.decor.as_ref();
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        s.win.maximised = state & DECOR_MAXIMIZED != 0;
        s.win.fullscreen = state & DECOR_FULLSCREEN != 0;
        s.win.suspended = state & DECOR_SUSPENDED != 0;
        let (w, h) = match size {
            Some(z) => z,
            None => {
                let w = if s.floating.0 > 0 { s.floating.0 } else { s.want.0 };
                let h = if s.floating.1 > 0 { s.floating.1 } else { s.want.1 };
                let z = Self::clamp(s, w, h);
                if let (Some(d), Some(f)) = (decor, &s.frame) {
                    d.resize(f, z.0, z.1);
                }
                z
            }
        };
        if !s.win.maximised && !s.win.fullscreen && size.is_some() {
            s.floating = (w, h);
        }
        if let (Some(d), Some(f)) = (decor, &mut s.frame) {
            d.refresh(conn, f);
        }
        s.configured = true;
        s.win.configured = true;
        s.win.wants_frame = true;
        let surface = s.surface;
        self.apply_size(id, w, h);
        // libdecor's frame is made of synchronized subsurfaces of ours: what it set on
        // them applies only when this surface commits, after the viewport matches
        self.conn.request(surface, wl_surface::req::COMMIT, &[]);
        self.lifecycle();
    }

    // ---- events ----

    fn handle_events(&mut self) {
        while let Some(mut e) = self.conn.next_event() {
            self.handle(&mut e);
        }
    }

    fn handle(&mut self, e: &mut rdil_sys::linux::wayland::Event) {
        match e.interface.name() {
            "wl_registry" => match e.opcode {
                wl_registry::ev::GLOBAL => {
                    let (name, interface, version) = (e.uint(0), e.str(1).to_string(), e.uint(2));
                    self.global(name, &interface, version);
                }
                wl_registry::ev::GLOBAL_REMOVE => {
                    let name = e.uint(0);
                    if let Some(i) = self.outputs.iter().position(|o| o.global == name) {
                        let o = self.outputs.remove(i);
                        for s in self.surfs.iter_mut().flatten() {
                            s.entered.retain(|x| *x != o.id);
                        }
                        self.conn.release(o.id);
                        self.events.push(Event::Screens);
                    }
                }
                _ => {}
            },
            "xdg_wm_base" => {
                if e.opcode == xdg_wm_base::ev::PING {
                    self.conn.request(e.id, xdg_wm_base::req::PONG, &[Arg::Uint(e.uint(0))]);
                }
            }
            "xdg_surface" => {
                if e.opcode == xdg_surface::ev::CONFIGURE
                    && let Some(id) = self.find_surf(|s| s.xdg_surface == e.id && s.frame.is_none())
                {
                    if self.surf_ref(id).is_some_and(|s| s.popup.is_some()) {
                        self.popup_configure(id, e.uint(0));
                    } else {
                        self.xdg_configure(id, e.uint(0));
                    }
                }
            }
            "xdg_popup" => {
                // the compositor took it down (its parent went): what is open in windows
                // of their own closes
                if e.opcode == xdg_popup::ev::POPUP_DONE
                    && let Some(id) = self.find_surf(|s| s.popup.as_ref().is_some_and(|p| p.xdg_popup == e.id))
                {
                    self.on_popup_done(id);
                }
            }
            "xdg_toplevel" => {
                let Some(id) = self.find_surf(|s| s.toplevel == e.id && s.frame.is_none()) else { return };
                let Some(s) = self.surf(id) else { return };
                match e.opcode {
                    xdg_toplevel::ev::CONFIGURE => {
                        s.configure = (e.int(0), e.int(1));
                        // a state with no bit here (a later xdg-shell's) is skipped
                        s.states = e.array_u32(2).iter().filter(|&&v| v < 32).fold(0, |m, &v| m | (1 << v));
                    }
                    xdg_toplevel::ev::CLOSE => {
                        s.win.close_requested = true;
                        s.win.wants_frame = true;
                    }
                    _ => {}
                }
            }
            "zxdg_toplevel_decoration_v1" => {
                let server = e.uint(0) == zxdg_toplevel_decoration_v1::mode::SERVER_SIDE;
                if let Some(s) = self.surfs.iter_mut().flatten().find(|s| s.decoration == e.id) {
                    s.csd = !server; // the compositor wants the client to draw its frame
                    s.win.wants_frame = true;
                }
            }
            "zxdg_exported_v2" => {
                let handle = e.str(0).to_string();
                if let Some(s) = self.surfs.iter_mut().flatten().find(|s| s.exported == e.id) {
                    s.exported_handle = handle;
                }
            }
            "wp_fractional_scale_v1" => {
                let scale = e.uint(0);
                if let Some(id) = self.find_surf(|s| s.fractional == e.id) {
                    self.set_scale120(id, scale);
                }
            }
            "wl_surface" => {
                let output = e.object(0);
                let Some(id) = self.window_of_surface(e.id) else { return };
                let enter = e.opcode == wl_surface::ev::ENTER;
                if !enter && e.opcode != wl_surface::ev::LEAVE {
                    return;
                }
                // The compositor says it once per wl_output bound on the connection, and
                // libdecor binds its own: only ours name a screen.
                if !self.outputs.iter().any(|o| o.id == output) {
                    return;
                }
                if let Some(s) = self.surf(id) {
                    s.entered.retain(|x| *x != output);
                    if enter {
                        s.entered.push(output);
                    }
                }
                self.integer_scale_from_outputs(id);
                self.events.push(Event::Screens);
            }
            "xdg_activation_token_v1" => {
                if e.opcode == xdg_activation_token_v1::ev::DONE {
                    self.token_came(e.id, e.str(0).to_string());
                }
            }
            "wl_callback" => {
                if self.dnd_synced(e.id) {
                    return;
                }
                let main = WinId::MAIN.0 as usize;
                if let Some((i, s)) = self.surfs.iter_mut().enumerate().find_map(|(i, s)| s.as_mut().filter(|s| s.frame_cb == e.id).map(|s| (i, s))) {
                    s.frame_cb = Id::NONE;
                    s.frame_pending = false;
                    s.early = false;
                    // Not wants_frame for the main window: its frame is still due by its own
                    // reason (the host keeps dirty, next and at while it cannot draw), and
                    // wants_frame refuses a fast frame, so setting it here made every frame
                    // of a spinner a full one (DIL's, 2026-12-13). A Window element's
                    // window is drawn only when asked, so it still is.
                    if std::mem::take(&mut s.deferred) && i != main {
                        s.win.wants_frame = true;
                    }
                    self.conn.release(e.id);
                }
            }
            "wl_output" => self.output_event(e),
            "wl_seat" | "wl_pointer" | "wl_keyboard" | "wl_touch" | "zwp_pointer_gesture_pinch_v1" | "zwp_pointer_gesture_swipe_v1" | "zwp_tablet_seat_v2" | "zwp_tablet_tool_v2" => self.input_event(e),
            "zwp_text_input_v3" => self.ime_event(e),
            "wl_data_device" | "wl_data_offer" | "wl_data_source" => self.data_event(e),
            _ => {}
        }
    }

    fn output_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        let Some(o) = self.outputs.iter_mut().find(|o| o.id == e.id) else { return };
        match e.opcode {
            wl_output::ev::GEOMETRY => {
                o.x = e.int(0);
                o.y = e.int(1);
                o.mm_w = e.int(2);
                o.make = e.str(5).to_string();
                o.model = e.str(6).to_string();
            }
            wl_output::ev::MODE => {
                if e.uint(0) & wl_output::mode::CURRENT != 0 {
                    o.mode_w = e.int(1);
                    o.mode_h = e.int(2);
                    o.mode_mhz = e.int(3);
                }
            }
            wl_output::ev::SCALE => {
                o.scale = e.int(0).max(1);
                let ids: Vec<WinId> = self.ids().map(|(i, _)| i).collect();
                for id in ids {
                    self.integer_scale_from_outputs(id);
                }
            }
            wl_output::ev::NAME => o.name = e.str(0).to_string(),
            wl_output::ev::DONE => self.events.push(Event::Screens),
            _ => {}
        }
    }
}

/// The EGL context on the connection's display.
fn unsafe_context(conn: &Connection) -> Result<egl::Context, String> {
    // SAFETY: the connection's live wl_display; the context is dropped before it (the
    // field order of Wayland, and Drop below).
    unsafe { egl::Context::create(egl::Platform::Wayland, conn.display_ptr()) }
}

impl Display for Wayland {
    fn name(&self) -> &'static str {
        "wayland"
    }

    fn window(&mut self, id: WinId) -> Option<&mut Window> {
        self.surf(id).map(|s| &mut s.win)
    }

    fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn fds(&self) -> Vec<RawFd> {
        let mut v = vec![self.conn.fd()];
        if let Some(d) = &self.decor {
            let fd = d.fd();
            if fd >= 0 && fd != v[0] {
                v.push(fd);
            }
        }
        v
    }

    fn prepare(&mut self) -> bool {
        // a window flagged while reading what was queued (a frame callback, a configure):
        // the host has looked already, so it must not sleep
        let before = self.flagged();
        if self.dead {
            return true;
        }
        // libdecor reads the display itself (its GTK plugin): never while the read intent
        // is held, or its wl_display_read_events() waits for us and we wait in poll()
        if let Some(d) = &self.decor {
            d.dispatch();
        }
        self.handle_decor();
        self.handle_events();
        if !self.conn.prepare_read() {
            self.handle_events();
            return false;
        }
        self.reading = true;
        if !self.events.is_empty() {
            self.reading = false;
            self.conn.cancel_read();
            return false;
        }
        self.conn.flush();
        if self.conn.error() != 0 {
            self.reading = false;
            self.conn.cancel_read();
            self.lost();
            return false;
        }
        if self.flagged() & !before != 0 {
            self.reading = false;
            self.conn.cancel_read();
            return false;
        }
        true
    }

    fn dispatch(&mut self, readable: bool) {
        if self.dead {
            return;
        }
        if std::mem::take(&mut self.reading) {
            if readable {
                if !self.conn.read() {
                    self.lost();
                }
            } else {
                self.conn.cancel_read();
            }
        }
        self.conn.dispatch_pending();
        self.handle_events();
        if let Some(d) = &self.decor {
            d.dispatch();
        }
        self.handle_decor();
        self.finish_keyboard_leave();
        if self.conn.error() != 0 {
            self.lost();
        }
    }

    fn repeat_timeout_ms(&self) -> Option<u32> {
        self.seat.repeat_timeout_ms()
    }

    fn repeat_tick(&mut self) {
        self.seat_repeat_tick();
    }

    fn create_child(&mut self, spec: &ChildSpec) -> Option<WinId> {
        let server = self.g.decorations.is_some() && self.surf_ref(WinId::MAIN).is_some_and(|s| s.decoration.is_some());
        let app_id = self.data.app_id.clone();
        let id = self.make_surface(spec, &app_id, (0, 0), false, server, false)?;
        if !self.make_egl_window(id) {
            self.destroy_surface(id);
            return None;
        }
        Some(id)
    }

    fn destroy_child(&mut self, id: WinId) {
        if id != WinId::MAIN {
            self.destroy_surface(id);
            self.conn.flush();
        }
    }

    fn popups(&self) -> bool {
        self.can_make_popups()
    }

    fn create_popup(&mut self, spec: &PopupSpec) -> Option<WinId> {
        self.make_popup(spec)
    }

    fn place_popup(&mut self, id: WinId, spec: &PopupSpec) {
        self.place(id, spec);
    }

    fn work_area(&mut self, owner: WinId, at: Option<rdil_ui::Rect>) -> Option<rdil_ui::Rect> {
        self.popup_work_area(owner, at)
    }

    fn set_title(&mut self, id: WinId, title: &str) {
        let conn = &self.conn;
        let decor = self.decor.as_ref();
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        s.title = title.to_string();
        s.win.wants_frame |= s.csd;
        match (&s.frame, decor) {
            (Some(f), Some(d)) => d.set_title(f, title),
            _ => conn.request(s.toplevel, xdg_toplevel::req::SET_TITLE, &[Arg::Str(title)]),
        }
    }

    fn set_fullscreen(&mut self, id: WinId, on: bool) {
        let Some(s) = self.surfs.get(id.0 as usize).and_then(Option::as_ref) else { return };
        match (&s.frame, &self.decor) {
            (Some(f), Some(d)) => d.set_fullscreen(f, on),
            _ if on => self.conn.request(s.toplevel, xdg_toplevel::req::SET_FULLSCREEN, &[Arg::Object(Id::NONE)]),
            _ => self.conn.request(s.toplevel, xdg_toplevel::req::UNSET_FULLSCREEN, &[]),
        }
    }

    fn set_maximised(&mut self, id: WinId, on: bool) {
        let Some(s) = self.surfs.get(id.0 as usize).and_then(Option::as_ref) else { return };
        match (&s.frame, &self.decor) {
            (Some(f), Some(d)) => d.set_maximised(f, on),
            _ if on => self.conn.request(s.toplevel, xdg_toplevel::req::SET_MAXIMIZED, &[]),
            _ => self.conn.request(s.toplevel, xdg_toplevel::req::UNSET_MAXIMIZED, &[]),
        }
    }

    fn minimise(&mut self, id: WinId) {
        let Some(s) = self.surfs.get(id.0 as usize).and_then(Option::as_ref) else { return };
        match (&s.frame, &self.decor) {
            (Some(f), Some(d)) => d.minimise(f),
            _ => self.conn.request(s.toplevel, xdg_toplevel::req::SET_MINIMIZED, &[]),
        }
    }

    fn show(&mut self, id: WinId) {
        if id == WinId::MAIN {
            if self.hidden {
                self.restore_main_role();
            }
            self.hidden = false;
        }
        if let Some(s) = self.surf(id) {
            (s.win.wants_frame, s.win.uncovered) = (true, true);
        }
    }

    fn stay_hidden(&mut self) {
        if self.hidden {
            self.drop_main_role();
        }
    }

    fn hide(&mut self, id: WinId) {
        // Wayland has no hiding a toplevel short of destroying it
        self.minimise(id);
    }

    fn raise(&mut self, id: WinId, token: &str) {
        if self.g.activation.is_none() {
            return;
        }
        if token.is_empty() {
            self.raise_by_input(id);
            return;
        }
        let Some(surface) = self.surf_ref(id).map(|s| s.surface) else { return };
        self.conn.request(self.g.activation, xdg_activation_v1::req::ACTIVATE, &[Arg::Str(token), Arg::Object(surface)]);
        self.conn.flush();
    }

    fn set_size_limits(&mut self, id: WinId, min: (i32, i32), max: (i32, i32)) {
        let conn = &self.conn;
        let decor = self.decor.as_ref();
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        let min = (min.0.max(0), min.1.max(0));
        let max = (if max.0 > 0 { max.0.max(min.0) } else { 0 }, if max.1 > 0 { max.1.max(min.1) } else { 0 });
        s.min = min;
        s.max = max;
        match (&s.frame, decor) {
            (Some(f), Some(d)) => d.set_size_limits(f, min, max),
            _ => {
                conn.request(s.toplevel, xdg_toplevel::req::SET_MIN_SIZE, &[Arg::Int(min.0), Arg::Int(min.1)]);
                conn.request(s.toplevel, xdg_toplevel::req::SET_MAX_SIZE, &[Arg::Int(max.0), Arg::Int(max.1)]);
            }
        }
        s.win.wants_frame = true;
        if !s.configured || s.win.maximised || s.win.fullscreen {
            return;
        }
        // the compositor only stops the user's drags: a window outside is resized here
        let (w, h) = Self::clamp(s, s.win.logical_w, s.win.logical_h);
        if (w, h) != (s.win.logical_w, s.win.logical_h) {
            self.resize(id, w, h);
        }
    }

    fn resize(&mut self, id: WinId, w: i32, h: i32) {
        let decor = self.decor.as_ref();
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        if s.win.maximised || s.win.fullscreen {
            return;
        }
        s.floating = (w, h);
        s.win.wants_frame = true;
        if let (Some(f), Some(d)) = (&s.frame, decor) {
            d.resize(f, w, h);
        }
        self.apply_size(id, w, h);
    }

    fn show_cursor(&mut self, id: WinId, dil_shape: i32) {
        if let Some(s) = self.surf(id) {
            s.win.cursor = dil_shape;
        }
        self.update_cursor();
    }

    fn set_cursor_theme(&mut self, name: &str, size: i32) {
        self.seat.theme_name = name.to_string();
        self.seat.theme_size = size;
    }

    fn context(&self) -> Option<&egl::Context> {
        self.ctx.as_ref()
    }

    fn make_current(&mut self, id: WinId) -> bool {
        let Some(es) = self.surf_ref(id).and_then(|s| s.egl.as_ref()).map(EglWindow::surface) else { return false };
        self.ctx.as_ref().is_some_and(|c| {
            let ok = c.make_current(Some(es));
            // paced by frame callbacks; the interval is each surface's own
            if ok {
                c.swap_interval(0);
            }
            ok
        })
    }

    fn renew_context(&mut self) -> bool {
        // (the swap interval is each surface's own: make_current says it again)
        self.ctx.as_mut().is_some_and(egl::Context::renew) && self.make_current(WinId::MAIN)
    }

    fn shows(&self) -> bool {
        !self.hidden
    }

    fn can_draw(&mut self, id: WinId) -> bool {
        let hidden = self.hidden;
        let Some(s) = self.surf(id) else { return false };
        if !s.configured {
            return false;
        }
        // (a hidden main window is given no buffer and so no callback: nothing to wait for)
        if s.frame_pending && !(hidden && id == WinId::MAIN) {
            s.deferred = true;
            return false;
        }
        true
    }

    /// Input does not wait for the compositor's callback when one is pending -- but only once
    /// per callback, so input that comes faster than the display is drawn at most twice a
    /// refresh.
    fn can_draw_for_input(&mut self, id: WinId) -> bool {
        let hidden = self.hidden;
        let Some(s) = self.surf(id) else { return false };
        s.configured && (!s.frame_pending || !s.early || (hidden && id == WinId::MAIN))
    }

    fn begin_present(&mut self, id: WinId) {
        let conn = &self.conn;
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        // the buffer about to be committed was drawn at this scale (Surf::buffer_scale)
        if s.buffer_scale.0 != s.buffer_scale.1.max(1) && s.buffer_scale.0 > 0 && conn.version(s.surface) >= 3 {
            s.buffer_scale.1 = s.buffer_scale.0;
            conn.request(s.surface, wl_surface::req::SET_BUFFER_SCALE, &[Arg::Int(s.buffer_scale.0)]);
        }
        // drawn early, past a pending callback: that callback, still to come, paces the next
        // frame; a second one would let the one after it go early too
        if s.frame_pending && s.frame_cb != Id::NONE {
            s.early = true;
            return;
        }
        conn.destroy(s.frame_cb, None);
        s.frame_cb = conn.create(s.surface, wl_surface::req::FRAME, &[Arg::NewId], &WL_CALLBACK, 1);
        s.frame_pending = true;
    }

    fn swap(&mut self, id: WinId, changed: Option<ClipRect>) -> bool {
        // a hidden window is never given a buffer, so it is never shown
        if self.hidden && id == WinId::MAIN {
            return true;
        }
        self.begin_present(id);
        let Some(s) = self.surf_ref(id) else { return true };
        let fh = s.win.fb_h;
        let (Some(es), Some(c)) = (s.egl.as_ref().map(EglWindow::surface), self.ctx.as_ref()) else { return true };
        match changed {
            Some(r) => c.swap_with_damage(es, r.gl_rect(fh)),
            None => c.swap(es),
        }
    }

    fn buffer_age(&mut self, id: WinId) -> i32 {
        let Some(es) = self.surf_ref(id).and_then(|s| s.egl.as_ref()).map(EglWindow::surface) else { return 0 };
        self.ctx.as_ref().map_or(0, |c| c.buffer_age(es))
    }

    fn set_damage(&mut self, id: WinId, r: ClipRect) {
        let Some(s) = self.surf_ref(id) else { return };
        let fh = s.win.fb_h;
        if let (Some(es), Some(c)) = (s.egl.as_ref().map(EglWindow::surface), self.ctx.as_ref()) {
            c.set_damage(es, r.gl_rect(fh));
        }
    }

    fn set_presenter(&mut self, p: Presenter) {
        self.presenter = p;
        if p == Presenter::Own
            && let Some(ctx) = self.ctx.take()
        {
            // Vulkan presents to the wl_surface itself: no EGL window on it
            for s in self.surfs.iter_mut().flatten() {
                if let Some(w) = s.egl.take() {
                    w.destroy(&ctx);
                }
            }
        }
    }

    fn native_window(&mut self, id: WinId) -> Option<rdil_sys::vulkan::NativeWindow> {
        let surface = self.surf_ref(id)?.surface;
        let p = self.conn.proxy_ptr(surface);
        (!p.is_null()).then(|| rdil_sys::vulkan::NativeWindow::Wayland { display: self.conn.display_ptr().addr(), surface: p.addr() })
    }

    fn titlebar_height(&self) -> i32 {
        self.csd_height()
    }

    fn draw_titlebar(&mut self, dl: &mut DrawList, window_colour: u32) {
        self.csd_draw(dl, window_colour);
    }

    fn set_keep_awake(&mut self, _on: bool) {
        // the Inhibit portal's, which the host asks over D-Bus
    }

    fn clipboard_types(&mut self) -> Vec<String> {
        self.clip_types()
    }

    fn clipboard_read(&mut self, mime: &str) -> Option<Vec<u8>> {
        self.clip_read(mime)
    }

    fn clipboard_put(&mut self, items: Vec<(String, Vec<u8>)>) {
        self.clip_put(items);
    }

    fn portal_parent(&self) -> String {
        match self.surf_ref(WinId::MAIN) {
            Some(s) if !s.exported_handle.is_empty() => format!("wayland:{}", s.exported_handle),
            _ => String::new(),
        }
    }

    fn set_ime(&mut self, context: Option<&ImeContext>) {
        self.ime_set(context);
    }

    fn screens(&mut self) -> Vec<rdil_ui::screen::Info> {
        self.outputs
            .iter()
            .map(|o| {
                let k = o.scale.max(1) as f32;
                let (w, h) = (o.mode_w as f32 / k, o.mode_h as f32 / k);
                rdil_ui::screen::Info {
                    name: if o.name.is_empty() { format!("{} {}", o.make, o.model) } else { o.name.clone() },
                    manufacturer: o.make.clone(),
                    model: o.model.clone(),
                    x: o.x as f32,
                    y: o.y as f32,
                    width: w,
                    height: h,
                    // Wayland gives no work area: the whole screen
                    avail_x: o.x as f32,
                    avail_y: o.y as f32,
                    avail_width: w,
                    avail_height: h,
                    device_pixel_ratio: k,
                    pixel_density: if o.mm_w > 0 { o.mode_w as f32 / o.mm_w as f32 } else { 0.0 },
                    ..rdil_ui::screen::Info::default()
                }
            })
            .collect()
    }

    fn screen_of(&mut self, id: WinId) -> usize {
        let Some(s) = self.surf_ref(id) else { return 0 };
        s.entered.first().and_then(|e| self.outputs.iter().position(|o| o.id == *e)).unwrap_or(0)
    }

    fn refresh_hz(&mut self, id: WinId) -> f32 {
        let on = self.screen_of(id);
        self.outputs.get(on).map_or(0.0, |o| o.mode_mhz as f32 / 1000.0)
    }

    fn drag_accept(&mut self, accept: bool) {
        self.dnd_answer(i32::from(accept), false);
    }

    fn drag_answer(&mut self, action: i32, after_frame: bool) {
        self.dnd_answer(action, after_frame);
    }

    fn launch_token(&mut self) -> String {
        if self.g.activation.is_none() || self.g.seat.is_none() || self.input_serial == 0 {
            return String::new();
        }
        let t = self.ask_token();
        self.launch = Some((t, None));
        // the compositor answers a token request at once: two round trips at most
        for _ in 0..2 {
            self.roundtrip();
            if self.dead || self.launch.as_ref().is_none_or(|l| l.1.is_some()) {
                break;
            }
        }
        self.drop_token(t);
        self.launch.take().and_then(|l| l.1).unwrap_or_default()
    }

    fn drag_out(&mut self, data: Vec<(String, Vec<u8>)>, allow_move: bool) -> bool {
        self.start_drag(data, allow_move)
    }
}

/// Waits for `fd` while reading what another client writes (the clipboard, a drop).
fn read_pipe(mut r: std::io::PipeReader, limit: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    let start = std::time::Instant::now();
    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let left = 1500u128.saturating_sub(start.elapsed().as_millis()) as u32;
        // not for ever: a client that never answers
        if left == 0 || !sys::readable(r.as_raw_fd(), left) {
            break;
        }
        match r.read(&mut buf) {
            Ok(0) => return Some(out),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
        if out.len() > limit {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

impl Drop for Wayland {
    fn drop(&mut self) {
        let ids: Vec<WinId> = self.ids().map(|(i, _)| i).collect();
        for id in ids.into_iter().rev() {
            self.destroy_surface(id);
        }
        // the context (and libdecor) go before the connection
        self.ctx = None;
        self.decor = None;
        self.conn.flush();
    }
}
