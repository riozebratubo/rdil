//! The desktop's services over D-Bus (DIL's dil_platform_linux.cpp), through the host's one
//! session-bus connection:
//!
//! * org.freedesktop.portal.Settings: dark mode, accent colour, text scale, read at start
//!   and followed;
//! * org.freedesktop.portal.FileChooser: the Open, Save and folder dialogs;
//! * org.freedesktop.portal.OpenURI: Dil.openUrlExternally, xdg-open when no portal answers;
//! * org.freedesktop.portal.Inhibit: keep-awake;
//! * sharing a file: a copy saved through the FileChooser, then shown in the file manager
//!   (org.freedesktop.FileManager1), as the desktop has no share UI;
//! * com.canonical.Unity.LauncherEntry: the progress bar on the app's icon in the dock (the
//!   `taskbar_progress` feature);
//! * org.freedesktop.Application: single instance -- the app owns its id on the bus and a
//!   second launch hands its arguments over and exits.
//!
//! The runtime reaches it from inside a frame ([`with`]); the loop polls [`Services::fd`]
//! and acts on what [`Services::dispatch`] answers.

use rdil_dbus::{Connection, Kind, Message, NAME_ALREADY_OWNER, NAME_DO_NOT_QUEUE, NAME_PRIMARY_OWNER, Value};
use rdil_ui::pick::{FileFilter, FolderRequest, OpenRequest, PickResult, SaveRequest, with_default_suffix};
use std::cell::RefCell;
use std::time::{Duration, Instant};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
const APPLICATION: &str = "org.freedesktop.Application";
/// How long a method may take to answer.
const REPLY: Duration = Duration::from_secs(25);

/// What the desktop says about its look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// GNOME's enable-animations off
    pub reduce_motion: bool,
    /// GNOME's text-scaling-factor, 1.0 elsewhere
    pub text_scale: f32,
    /// packed 0xAABBGGRR, 0 when the desktop has none
    pub accent: u32,
    /// Light3, Light2, Light1, the accent, Dark1, Dark2, Dark3; 0 without an accent
    pub palette: [u32; 7],
}

/// The accent's seven shades, by mixing with white and black.
fn shades(accent: u32) -> [u32; 7] {
    if accent == 0 {
        return [0; 7];
    }
    let mix = |to: f64, t: f64| {
        let ch = |shift: u32| {
            let a = f64::from((accent >> shift) & 0xFF);
            (a + (to - a) * t + 0.5) as u32
        };
        0xFF00_0000 | ch(0) | (ch(8) << 8) | (ch(16) << 16)
    };
    [mix(255.0, 0.80), mix(255.0, 0.60), mix(255.0, 0.30), accent | 0xFF00_0000, mix(0.0, 0.20), mix(0.0, 0.40), mix(0.0, 0.60)]
}

/// "file:///a%20b" -> "/a b"; None for any other scheme or host.
fn path_of_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    Some(crate::options::path_of(&format!("file://{rest}"))).filter(|p| !p.is_empty())
}

fn base_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// The FileChooser's current_folder, ay: the path as bytes, its NUL with it. None for no
/// folder asked.
fn current_folder(start_dir: &str) -> Option<Value> {
    if start_dir.is_empty() {
        return None;
    }
    let mut bytes = start_dir.as_bytes().to_vec();
    bytes.push(0);
    Some(Value::Bytes(bytes))
}

/// The portals' filter list, a(sa(us)).
fn filters(list: &[FileFilter]) -> Value {
    let entry = |f: &FileFilter| {
        let mut patterns: Vec<Value> = f.patterns.iter().map(|p| Value::Struct(vec![Value::U32(0), Value::Str(p.clone())])).collect();
        if patterns.is_empty() {
            patterns.push(Value::Struct(vec![Value::U32(0), Value::Str("*".into())]));
        }
        let label = if f.label.is_empty() { f.patterns.first().cloned().unwrap_or_else(|| "All files".into()) } else { f.label.clone() };
        Value::Struct(vec![Value::Str(label), Value::Array("(us)".into(), patterns)])
    };
    Value::Array("(sa(us))".into(), list.iter().map(entry).collect())
}

/// A picker asked for, awaiting its Response.
enum Pick {
    Open(OpenRequest),
    Save(SaveRequest),
    Folder,
}

enum What {
    Url(String),
    Pick(u32, Pick),
    /// the copy saved, to be shown
    Share(SaveRequest),
    Inhibit,
}

struct Pending {
    /// the method call's, 0 once it answered
    serial: u32,
    /// the Request object its Response comes from; empty for a plain call
    request: String,
    what: What,
    deadline: Instant,
}

/// What the loop is told.
#[derive(Debug)]
pub enum Notice {
    Theme(Theme),
    /// a second launch: the files it was given and its activation token
    Activate { paths: Vec<String>, token: String },
    Picked(u32, PickResult),
}

pub struct Services {
    bus: Connection,
    app_id: String,
    /// the .desktop file's name without its extension (the app's id unless the manifest says)
    pub desktop_id: String,
    /// "wayland:<handle>" or "x11:<xid>": what the portals take as parent_window
    pub parent: String,
    theme: Theme,
    next_token: u32,
    pending: Vec<Pending>,
    inhibit: String,
    inhibit_wanted: bool,
    /// the object that answers org.freedesktop.Application, once the name is ours
    object: String,
    /// what the app's icon in the dock shows, once anything was asked of it
    #[cfg(feature = "taskbar_progress")]
    launcher: Option<rdil_ui::taskbar::State>,
}

#[cfg(feature = "taskbar_progress")]
mod launcher {
    //! com.canonical.Unity.LauncherEntry (DIL's dil_taskbar_progress_linux.cpp): a signal,
    //! Update(s app_uri, a{sv} properties), that any dock listening matches to the app by its
    //! .desktop file. KDE Plasma's task manager, Ubuntu Dock (Dash to Dock), Dash to Panel,
    //! Plank and Latte listen; stock GNOME Shell does not, and nothing says whether anyone is
    //! there, so every change is sent. The same properties answer Query() on the object, for
    //! a dock started after the bar went up.
    use rdil_dbus::Value;
    use rdil_ui::taskbar::{Mode, State};

    pub const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

    /// An object path of the app's own: libunity hashes the URI into one; any will do, so it
    /// is the id with what a path may not hold turned into '_'.
    pub fn path(desktop_id: &str) -> String {
        format!("/com/canonical/unity/launcherentry/{}", desktop_id.replace(|c: char| !c.is_ascii_alphanumeric(), "_"))
    }

    pub fn said(desktop_id: &str, s: State) -> Vec<Value> {
        let up = s.mode != Mode::None;
        let known = up && s.mode != Mode::Indeterminate;
        let properties = vec![("progress", Value::F64(if known { s.value / 100.0 } else { 0.0 })), ("progress-visible", Value::Bool(up)), ("urgent", Value::Bool(s.mode == Mode::Error))];
        vec![Value::Str(format!("application://{desktop_id}.desktop")), Value::dict(properties)]
    }
}

fn answer_for(pick: Pick, code: u32, results: &Value) -> PickResult {
    let mut r = PickResult::default();
    if code != 0 {
        if code == 2 {
            r.error = results.get("error").and_then(Value::str).map_or_else(|| "the file dialog failed".into(), str::to_string);
        }
        return r;
    }
    let uris: Vec<String> = results.get("uris").map_or_else(Vec::new, |u| u.items().iter().filter_map(|v| v.str().and_then(path_of_uri)).collect());
    let Some(first) = uris.first().cloned() else {
        r.error = "the portal returned no local file".into();
        return r;
    };
    // (onto itself is done already: copying would empty it first)
    let copy = |from: &str, to: &str| std::fs::canonicalize(from).is_ok_and(|f| std::fs::canonicalize(to).is_ok_and(|t| t == f)) || std::fs::copy(from, to).is_ok();
    match pick {
        Pick::Open(q) if q.multiple => {
            // every file, as they are: dest_path is for one
            r.ok = true;
            r.name = base_name(&first);
            r.path = first;
            r.paths = uris;
        }
        Pick::Open(q) => {
            r.name = base_name(&first);
            if q.dest_path.is_empty() {
                (r.ok, r.path) = (true, first);
            } else if copy(&first, &q.dest_path) {
                (r.ok, r.path) = (true, q.dest_path);
            } else {
                r.error = format!("cannot copy to {}", q.dest_path);
            }
        }
        Pick::Save(q) => {
            let mut path = first;
            // The portal has no defaultSuffix: the dialog's rule after the fact, with the
            // filter left chosen (current_filter: its label, then patterns).
            if !q.default_suffix.is_empty() {
                let label = results.get("current_filter").and_then(|c| c.items().first()).and_then(Value::str);
                let chosen = label.and_then(|l| q.filters.iter().find(|f| f.label == l));
                path = with_default_suffix(&path, &q.default_suffix, chosen);
            }
            r.name = base_name(&path);
            if q.source_path.is_empty() || copy(&q.source_path, &path) {
                (r.ok, r.path) = (true, path);
            } else {
                r.error = format!("cannot write {path}");
            }
        }
        Pick::Folder => (r.ok, r.name, r.path) = (true, base_name(&first), first),
    }
    r
}

impl Services {
    /// The session bus, and the theme as it is now. None (said once) where there is no bus:
    /// the app then has no portals.
    pub fn connect(app_id: &str) -> Option<Services> {
        Services::connect_to(app_id, None)
    }

    /// [`Services::connect`] on the bus at `address` (tests: a private dbus-daemon), the
    /// session's when None.
    pub(crate) fn connect_to(app_id: &str, address: Option<&str>) -> Option<Services> {
        let bus = match address.map_or_else(Connection::session, Connection::open) {
            Ok(b) => b,
            Err(e) => {
                rdil_core::log::info("rdil", &format!("no D-Bus session bus ({e}): no portals; dark mode, file dialogs and keep-awake are the app's own"));
                return None;
            }
        };
        let mut s = Services { bus, app_id: app_id.to_string(), desktop_id: app_id.to_string(), parent: String::new(), theme: Theme { text_scale: 1.0, ..Theme::default() }, next_token: 1, pending: Vec::new(), inhibit: String::new(), inhibit_wanted: false, object: String::new(), #[cfg(feature = "taskbar_progress")] launcher: None };
        for (ns, key) in [("org.freedesktop.appearance", "color-scheme"), ("org.freedesktop.appearance", "accent-color"), ("org.gnome.desktop.interface", "text-scaling-factor"), ("org.gnome.desktop.interface", "enable-animations")] {
            if let Some(v) = s.read_setting(ns, key) {
                s.apply_setting(ns, key, &v);
            }
        }
        s.bus.add_match("type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged'");
        Some(s)
    }

    pub fn fd(&self) -> std::os::fd::RawFd {
        self.bus.fd()
    }

    pub fn connected(&self) -> bool {
        self.bus.connected()
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// The blocking read of one portal setting.
    pub fn read_setting(&mut self, ns: &str, key: &str) -> Option<Value> {
        let m = Message::call(PORTAL, PORTAL_PATH, "org.freedesktop.portal.Settings", "Read", vec![Value::Str(ns.into()), Value::Str(key.into())]);
        let reply = self.bus.call(m, 2000).ok()?;
        (!reply.is_error()).then(|| reply.body.first().map(|v| v.unwrap().clone())).flatten()
    }

    /// True when it changed the theme.
    fn apply_setting(&mut self, ns: &str, key: &str, v: &Value) -> bool {
        let mut t = self.theme;
        match (ns, key) {
            ("org.freedesktop.appearance", "color-scheme") => t.dark = v.uint() == Some(1),
            ("org.freedesktop.appearance", "accent-color") => {
                let rgb: Vec<f64> = v.unwrap().items().iter().filter_map(Value::real).collect();
                if rgb.len() != 3 {
                    return false;
                }
                let c = |x: f64| (x * 255.0 + 0.5) as u32;
                t.accent = if rgb.iter().all(|x| (0.0..=1.0).contains(x)) { 0xFF00_0000 | c(rgb[0]) | (c(rgb[1]) << 8) | (c(rgb[2]) << 16) } else { 0 };
                t.palette = shades(t.accent);
            }
            ("org.gnome.desktop.interface", "enable-animations") => t.reduce_motion = v.bool() == Some(false),
            ("org.gnome.desktop.interface", "text-scaling-factor") => {
                let f = v.real().unwrap_or(1.0);
                t.text_scale = if (0.5..=3.0).contains(&f) { f as f32 } else { 1.0 };
            }
            _ => return false,
        }
        let changed = t != self.theme;
        self.theme = t;
        changed
    }

    fn token(&mut self) -> String {
        self.next_token += 1;
        format!("dil{}", self.next_token)
    }

    /// A portal call answered on a Request object: the signal is awaited at the path the
    /// handle token fixes in advance, so it cannot be missed whatever order the reply and
    /// the signal arrive in.
    fn request(&mut self, interface: &str, member: &str, mut args: Vec<Value>, mut options: Vec<(&str, Value)>, what: What) -> bool {
        let token = self.token();
        let sender = self.bus.unique_name().trim_start_matches(':').replace('.', "_");
        let request = format!("{PORTAL_PATH}/request/{sender}/{token}");
        options.push(("handle_token", Value::Str(token)));
        args.push(Value::dict(options));
        self.bus.add_match(&format!("type='signal',interface='{REQUEST}',member='Response',path='{request}'"));
        let serial = self.bus.send(Message::call(PORTAL, PORTAL_PATH, interface, member, args));
        if serial == 0 {
            return false;
        }
        self.pending.push(Pending { serial, request, what, deadline: Instant::now() + REPLY });
        true
    }

    // ---- opening ----

    /// The OpenURI portal; xdg-open when it is not there or says no.
    pub fn open_url(&mut self, url: &str) -> bool {
        if url.is_empty() {
            return false;
        }
        let args = vec![Value::Str(self.parent.clone()), Value::Str(url.into())];
        self.request("org.freedesktop.portal.OpenURI", "OpenURI", args, Vec::new(), What::Url(url.into())) || crate::platform::open_url(url)
    }

    // ---- the pickers ----

    fn chooser(&mut self, member: &str, title: &str, options: Vec<(&str, Value)>, ticket: u32, pick: Pick) -> bool {
        let args = vec![Value::Str(self.parent.clone()), Value::Str(title.into())];
        self.request("org.freedesktop.portal.FileChooser", member, args, options, What::Pick(ticket, pick))
    }

    pub fn open_file(&mut self, q: &OpenRequest, ticket: u32) -> bool {
        let mut o = vec![("multiple", Value::Bool(q.multiple))];
        if !q.filters.is_empty() {
            o.push(("filters", filters(&q.filters)));
        }
        if let Some(at) = current_folder(&q.start_dir) {
            o.push(("current_folder", at));
        }
        let title = if q.title.is_empty() { "Open" } else { &q.title };
        self.chooser("OpenFile", title, o, ticket, Pick::Open(q.clone()))
    }

    pub fn save_file(&mut self, q: &SaveRequest, ticket: u32) -> bool {
        self.save(q, What::Pick(ticket, Pick::Save(q.clone())))
    }

    /// A file handed on: where the person says, then shown there. False with no portal.
    pub fn share_file(&mut self, path: &str, title: &str) -> bool {
        let q = SaveRequest { title: if title.is_empty() { "Share".into() } else { title.into() }, suggested_name: base_name(path), source_path: path.into(), ..SaveRequest::default() };
        self.save(&q, What::Share(q.clone()))
    }

    fn save(&mut self, q: &SaveRequest, what: What) -> bool {
        let mut o = Vec::new();
        // current_name is a name; a whole path suggested offers its last part
        if !q.suggested_name.is_empty() {
            o.push(("current_name", Value::Str(base_name(&q.suggested_name))));
        }
        if !q.filters.is_empty() {
            o.push(("filters", filters(&q.filters)));
        }
        if let Some(at) = current_folder(&q.start_dir) {
            o.push(("current_folder", at));
        }
        let title = if q.title.is_empty() { "Save" } else { &q.title };
        let args = vec![Value::Str(self.parent.clone()), Value::Str(title.into())];
        self.request("org.freedesktop.portal.FileChooser", "SaveFile", args, o, what)
    }

    pub fn pick_folder(&mut self, q: &FolderRequest, ticket: u32) -> bool {
        let mut o = vec![("multiple", Value::Bool(false)), ("directory", Value::Bool(true))];
        if let Some(at) = current_folder(&q.start_dir) {
            o.push(("current_folder", at));
        }
        if !q.accept_label.is_empty() {
            o.push(("accept_label", Value::Str(q.accept_label.clone())));
        }
        let title = if q.title.is_empty() { "Choose a folder" } else { &q.title };
        self.chooser("OpenFile", title, o, ticket, Pick::Folder)
    }

    // ---- keep awake ----

    pub fn set_keep_awake(&mut self, on: bool) {
        let was = std::mem::replace(&mut self.inhibit_wanted, on);
        if on && !was && self.inhibit.is_empty() && !self.pending.iter().any(|p| matches!(p.what, What::Inhibit)) {
            let token = self.token();
            // 4: suspend, 8: idle
            let o = Value::dict(vec![("reason", Value::Str("DIL app".into())), ("handle_token", Value::Str(token))]);
            let args = vec![Value::Str(self.parent.clone()), Value::U32(4 | 8), o];
            let serial = self.bus.send(Message::call(PORTAL, PORTAL_PATH, "org.freedesktop.portal.Inhibit", "Inhibit", args));
            if serial != 0 {
                self.pending.push(Pending { serial, request: String::new(), what: What::Inhibit, deadline: Instant::now() + REPLY });
            }
        } else if !on {
            self.release_inhibit();
        }
    }

    fn release_inhibit(&mut self) {
        if !self.inhibit.is_empty() {
            let path = std::mem::take(&mut self.inhibit);
            self.bus.send(Message::call(PORTAL, &path, REQUEST, "Close", Vec::new()));
        }
    }

    // ---- the dock ----

    #[cfg(feature = "taskbar_progress")]
    pub fn launcher_progress(&mut self, s: rdil_ui::taskbar::State) {
        self.launcher = Some(s);
        self.bus.send(Message::signal(&launcher::path(&self.desktop_id), launcher::INTERFACE, "Update", launcher::said(&self.desktop_id, s)));
    }

    // ---- single instance ----

    /// Owns the app's id on the bus. True: this is the first instance (and answers
    /// org.freedesktop.Application from now). False: another has it; `args` (paths or
    /// URIs, with the activation token of the environment) were handed to it and this
    /// process should end.
    pub fn acquire_single_instance(&mut self, args: &[String]) -> bool {
        let path = format!("/{}", self.app_id.replace('.', "/").replace('-', "_"));
        let r = self.bus.request_name(&self.app_id.clone(), NAME_DO_NOT_QUEUE);
        if r == 0 || r == NAME_PRIMARY_OWNER || r == NAME_ALREADY_OWNER {
            self.object = path;
            return true;
        }
        let uris: Vec<String> = args.iter().filter(|a| !a.is_empty()).map(|a| if a.contains("://") { a.clone() } else { crate::clipboard::uri_of(&std::fs::canonicalize(a).map_or_else(|_| a.clone(), |p| p.to_string_lossy().into_owned())) }).collect();
        let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|v| std::env::var(v).ok().filter(|t| !t.is_empty()));
        let data = Value::dict(token.map(|t| ("activation-token", Value::Str(t))).into_iter().collect());
        let m = if uris.is_empty() {
            Message::call(&self.app_id, &path, APPLICATION, "Activate", vec![data])
        } else {
            Message::call(&self.app_id, &path, APPLICATION, "Open", vec![Value::strings(&uris), data])
        };
        // if the owner could not take it (a dead one that never released), this launch is
        // the app after all
        !self.bus.call(m, 5000).is_ok_and(|reply| !reply.is_error())
    }

    /// A call to our org.freedesktop.Application object.
    fn called(&mut self, m: &Message, out: &mut Vec<Notice>) {
        let refused = |name: &str| Message::error_to(m, name, &m.member);
        #[cfg(feature = "taskbar_progress")]
        if let Some(s) = self.launcher.filter(|_| m.interface == launcher::INTERFACE && m.path == launcher::path(&self.desktop_id)) {
            self.bus.send(if m.member == "Query" { Message::reply_to(m, launcher::said(&self.desktop_id, s)) } else { refused("org.freedesktop.DBus.Error.UnknownMethod") });
            return;
        }
        if self.object.is_empty() || m.path != self.object {
            self.bus.send(refused("org.freedesktop.DBus.Error.UnknownObject"));
            return;
        }
        if m.interface != APPLICATION {
            self.bus.send(refused("org.freedesktop.DBus.Error.UnknownInterface"));
            return;
        }
        let (paths, data) = match (m.member.as_str(), m.body.as_slice()) {
            ("Open", [uris, data, ..]) => (uris.items().iter().filter_map(|u| u.str().and_then(path_of_uri)).collect(), data),
            ("Activate", [data, ..]) => (Vec::new(), data),
            ("ActivateAction", [_, _, data, ..]) => (Vec::new(), data),
            _ => {
                self.bus.send(refused("org.freedesktop.DBus.Error.UnknownMethod"));
                return;
            }
        };
        let token = data.get("activation-token").and_then(Value::str).unwrap_or("").to_string();
        self.bus.send(Message::reply_to(m, Vec::new()));
        out.push(Notice::Activate { paths, token });
    }

    // ---- the loop ----

    /// How long until a call gives up, None when none will.
    pub fn timeout_ms(&self) -> Option<u32> {
        self.pending.iter().filter(|p| p.serial != 0).map(|p| p.deadline.saturating_duration_since(Instant::now()).as_millis() as u32 + 1).min()
    }

    fn done(&mut self, p: Pending, code: u32, results: &Value, out: &mut Vec<Notice>) {
        if !p.request.is_empty() {
            self.bus.remove_match(&format!("type='signal',interface='{REQUEST}',member='Response',path='{}'", p.request));
        }
        match p.what {
            // 0 opened, 1 the person cancelled; 2 the portal could not
            What::Url(url) => {
                if code == 2 {
                    crate::platform::open_url(&url);
                }
            }
            What::Pick(ticket, pick) => out.push(Notice::Picked(ticket, answer_for(pick, code, results))),
            What::Share(q) => {
                let r = answer_for(Pick::Save(q), code, results);
                if r.ok {
                    let args = vec![Value::strings(&[crate::clipboard::uri_of(&r.path)]), Value::Str(String::new())];
                    let mut m = Message::call("org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1", "ShowItems", args);
                    m.flags = rdil_dbus::NO_REPLY_EXPECTED;
                    self.bus.send(m);
                } else if !r.error.is_empty() {
                    rdil_core::log::warning("platform", &format!("share: {}", r.error));
                }
            }
            What::Inhibit => {}
        }
    }

    /// A method's answer: what an Inhibit gives, or why a request will never get its
    /// Response.
    fn replied(&mut self, m: &Message, out: &mut Vec<Notice>) {
        let Some(i) = self.pending.iter().position(|p| p.serial == m.reply_serial) else { return };
        if matches!(self.pending[i].what, What::Inhibit) {
            self.pending.remove(i);
            if m.is_error() {
                rdil_core::log::info("platform", &format!("Inhibit portal: {}", m.error_text()));
            } else if let Some(handle) = m.body.first().and_then(Value::str) {
                self.inhibit = handle.to_string();
                // released while the call was on its way
                if !self.inhibit_wanted {
                    self.release_inhibit();
                }
            }
        } else if m.is_error() {
            let p = self.pending.remove(i);
            let results = Value::dict(vec![("error", Value::Str(m.error_text()))]);
            self.done(p, 2, &results, out);
        } else {
            self.pending[i].serial = 0; // the Response may take as long as the person does
        }
    }

    /// What arrived, acted on.
    pub fn dispatch(&mut self) -> Vec<Notice> {
        let mut out = Vec::new();
        for m in self.bus.dispatch() {
            match m.kind {
                Kind::Call => self.called(&m, &mut out),
                Kind::Return | Kind::Error => self.replied(&m, &mut out),
                Kind::Signal if m.interface == REQUEST && m.member == "Response" => {
                    if let (Some(i), [code, results, ..]) = (self.pending.iter().position(|p| p.request == m.path), m.body.as_slice()) {
                        let p = self.pending.remove(i);
                        self.done(p, code.uint().unwrap_or(2) as u32, results, &mut out);
                    }
                }
                Kind::Signal if m.interface == "org.freedesktop.portal.Settings" && m.member == "SettingChanged" => {
                    if let [ns, key, v, ..] = m.body.as_slice()
                        && let (Some(ns), Some(key)) = (ns.str(), key.str())
                        && self.apply_setting(ns, key, v.unwrap())
                    {
                        out.push(Notice::Theme(self.theme));
                    }
                }
                _ => {}
            }
        }
        let now = Instant::now();
        while let Some(i) = self.pending.iter().position(|p| p.serial != 0 && p.deadline <= now) {
            let p = self.pending.remove(i);
            let results = Value::dict(vec![("error", Value::Str("the portal did not answer".into()))]);
            self.done(p, 2, &results, &mut out);
        }
        out
    }
}

// ---- what the runtime reaches ----------------------------------------------------------

thread_local! {
    static SERVICES: RefCell<Option<Services>> = const { RefCell::new(None) };
}

pub fn install(s: Services) {
    SERVICES.with(|x| *x.borrow_mut() = Some(s));
}

/// `f` on the connected services; None with no bus (or from inside another use).
pub fn with<R>(f: impl FnOnce(&mut Services) -> R) -> Option<R> {
    SERVICES.with(|s| s.try_borrow_mut().ok()?.as_mut().filter(|s| s.connected()).map(f))
}

/// The pickers of the runtime, through the portal; the camera through V4L2 (CAMERA).
#[derive(Default)]
#[cfg_attr(not(all(feature = "camera", target_pointer_width = "64")), allow(dead_code))]
pub struct Picker {
    /// the app's files directory, which a photo's path is under
    pub files: String,
    /// what the camera's worker answers through
    pub poster: Option<rdil_core::Poster<rdil_ui::Cx>>,
}

/// One capture at a time.
#[cfg(all(feature = "camera", target_pointer_width = "64"))]
static CAPTURING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the camera gave, as RGBA: a Motion JPEG frame decoded.
#[cfg(all(feature = "camera", target_pointer_width = "64"))]
fn camera_rgba(f: rdil_sys::linux::camera::Frame) -> Result<(Vec<u8>, i32, i32), String> {
    if f.jpeg.is_empty() {
        return Ok((f.rgba, f.width, f.height));
    }
    let d = rdil_image::jpeg::decode_jpeg(&f.jpeg, 0, 0).map_err(|e| format!("the camera's picture could not be read ({e})"))?;
    Ok((d.rgba, d.width, d.height))
}

impl rdil_ui::pick::PickHost for Picker {
    /// The first camera, on a worker (it takes a second), written as the path's kind says
    /// (CAMERA; DIL's dil_platform_linux.cpp photo_hook).
    #[cfg(all(feature = "camera", target_pointer_width = "64"))]
    fn capture_photo(&mut self, path_under_files_dir: &str, ticket: u32) -> bool {
        use std::sync::atomic::Ordering;
        let Some(poster) = self.poster.clone() else { return false };
        if path_under_files_dir.is_empty() || path_under_files_dir.contains("..") || CAPTURING.swap(true, Ordering::AcqRel) {
            return false;
        }
        let full = format!("{}/{}", self.files, path_under_files_dir);
        std::thread::spawn(move || {
            let mut r = rdil_ui::pick::PickResult::default();
            match rdil_sys::linux::camera::capture_frame().and_then(|f| {
                for n in &f.notes {
                    rdil_core::log::info("rdil", n);
                }
                camera_rgba(f)
            }) {
                Ok((rgba, w, h)) => {
                    if let Some(dir) = std::path::Path::new(&full).parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if rdil_image::encode::write_image_file(&full, &rgba, w, h, 90) {
                        r.ok = true;
                        r.name = full.rsplit('/').next().unwrap_or(&full).to_string();
                        r.path = full;
                    } else {
                        r.error = "the picture could not be written".into();
                    }
                }
                Err(e) => r.error = e,
            }
            poster.post(move |cx| {
                CAPTURING.store(false, Ordering::Release);
                rdil_ui::pick::answer(cx, ticket, r);
            });
        });
        true
    }

    #[cfg(all(feature = "camera", target_pointer_width = "64"))]
    fn can_capture_photo(&self) -> bool {
        true
    }

    fn open_file(&mut self, req: &OpenRequest, ticket: u32) -> bool {
        with(|s| s.open_file(req, ticket)).unwrap_or(false)
    }

    fn save_file(&mut self, req: &SaveRequest, ticket: u32) -> bool {
        with(|s| s.save_file(req, ticket)).unwrap_or(false)
    }

    fn pick_folder(&mut self, req: &FolderRequest, ticket: u32) -> bool {
        with(|s| s.pick_folder(req, ticket)).unwrap_or(false)
    }
}

#[cfg(test)]
#[path = "portal_mock_tests.rs"]
mod mock_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        assert_eq!(path_of_uri("file:///a%20b?x"), Some("/a b".to_string()));
        assert_eq!(path_of_uri("file://localhost/etc/hostname"), Some("/etc/hostname".to_string()));
        assert_eq!(path_of_uri("file://elsewhere/a"), None);
        assert_eq!(path_of_uri("https://example.com/"), None);
    }

    #[test]
    fn a_save_gets_its_default_suffix() {
        let q = SaveRequest { default_suffix: "txt".into(), ..SaveRequest::default() };
        let results = Value::dict(vec![("uris", Value::strings(&["file:///tmp/notes".to_string()]))]);
        let r = answer_for(Pick::Save(q), 0, &results);
        assert_eq!((r.ok, r.path.as_str(), r.name.as_str()), (true, "/tmp/notes.txt", "notes.txt"));
        assert!(!answer_for(Pick::Folder, 1, &results).ok);
    }

    #[test]
    fn accent_shades_run_light_to_dark() {
        let p = shades(0xFF80_4020);
        assert_eq!(p[3], 0xFF80_4020);
        assert!((p[0] & 0xFF) > (p[3] & 0xFF) && (p[6] & 0xFF) < (p[3] & 0xFF));
        assert_eq!(shades(0), [0; 7]);
    }
}
