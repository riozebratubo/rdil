//! The tray on Linux (DIL's dil_tray_linux.cpp): a StatusNotifierItem and its dbusmenu, on
//! the session bus.
//!
//!   /StatusNotifierItem   org.kde.StatusNotifierItem: the icon (by name and as pixels), the
//!                         tooltip, Activate / SecondaryActivate / ContextMenu; NewIcon,
//!                         NewToolTip, NewTitle signals
//!   /MenuBar              com.canonical.dbusmenu: GetLayout, GetGroupProperties, Event
//!                         ("clicked"), AboutToShow; LayoutUpdated
//!
//! The item owns org.kde.StatusNotifierItem-<pid>-1 and registers it with
//! org.kde.StatusNotifierWatcher; hidden, it gives the name up, which every watcher takes as
//! the item going. A watcher that starts later (the panel restarted) is heard through
//! NameOwnerChanged and registered with again. Messages are org.freedesktop.Notifications,
//! whose ActionInvoked says a message was clicked.
//!
//! The connection is the tray's own, on a thread of its own (DIL's is the host's): the panel
//! asks for the menu whenever it likes, and is answered however busy the frame thread is.
//! The thread works on a copy of what the icon shows; what the person does waits in
//! [`Link::events`] for the next frame, which it asks for.

use super::{MenuItem, Reason, State};
use rdil_core::post::Poster;
use rdil_dbus::{Connection, Kind, Message, NAME_ALREADY_OWNER, NAME_PRIMARY_OWNER, NO_REPLY_EXPECTED, Value};
use rdil_sys::linux::sys::{WakeFd, wait};
use rdil_ui::Cx;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const INTROSPECTABLE: &str = "org.freedesktop.DBus.Introspectable";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";

enum Event {
    Activated(Reason),
    Triggered(String),
    MessageClicked,
}

struct Note {
    title: String,
    text: String,
    kind: i32,
}

/// Between the frame thread and the tray's.
struct Link {
    state: Mutex<State>,
    notes: Mutex<Vec<Note>>,
    events: Mutex<Vec<Event>>,
    /// something in `state` or `notes` is new
    wake: WakeFd,
    /// a panel with a tray is there
    watcher: AtomicBool,
}

static LINK: OnceLock<Option<Arc<Link>>> = OnceLock::new();
static POSTER: Mutex<Option<Poster<Cx>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Link {
    fn tell(&self, e: Event) {
        lock(&self.events).push(e);
        // an empty post: the frame it wakes runs pump()
        if let Some(p) = &*lock(&POSTER) {
            p.post(|_| {});
        }
    }
}

/// The bus and the thread, the first time they are wanted; None with no bus.
fn link() -> Option<&'static Arc<Link>> {
    LINK.get_or_init(|| start(Connection::session().ok()?)).as_ref()
}

fn start(mut bus: Connection) -> Option<Arc<Link>> {
    let link = Arc::new(Link { state: Mutex::default(), notes: Mutex::default(), events: Mutex::default(), wake: WakeFd::new()?, watcher: AtomicBool::new(false) });
    // is there a watcher now, and when does one come or go?
    bus.add_match(&format!("type='signal',sender='{0}',interface='{0}',member='NameOwnerChanged',arg0='{WATCHER}'", rdil_dbus::BUS));
    bus.add_match(&format!("type='signal',interface='{NOTIFICATIONS}',member='ActionInvoked'"));
    let there = bus.call(Message::call(rdil_dbus::BUS, rdil_dbus::BUS_PATH, rdil_dbus::BUS, "NameHasOwner", vec![Value::Str(WATCHER.into())]), 2000);
    link.watcher.store(there.is_ok_and(|r| !r.is_error() && r.body.first().and_then(Value::bool) == Some(true)), Ordering::Release);
    let l = link.clone();
    std::thread::Builder::new().name("rdil-tray".into()).spawn(move || Tray::new(bus, l).run()).ok()?;
    Some(link)
}

// ---- what the shared half calls ----

pub fn install(cx: &mut Cx) {
    *lock(&POSTER) = Some(rdil_core::PostHost::posted(cx).poster());
}

pub fn available() -> bool {
    link().is_some_and(|l| l.watcher.load(Ordering::Acquire))
}

pub fn update(s: &State) {
    // (a tray never shown opens no connection)
    if !s.visible && LINK.get().is_none() {
        return;
    }
    if let Some(l) = link() {
        *lock(&l.state) = s.clone();
        l.wake.wake();
    }
}

pub fn message(title: &str, text: &str, kind: i32) -> bool {
    let Some(l) = link() else { return false };
    lock(&l.notes).push(Note { title: title.into(), text: text.into(), kind });
    l.wake.wake();
    true
}

/// What the person did since the last frame, to the handlers.
pub fn pump() {
    let Some(Some(l)) = LINK.get() else { return };
    deliver(l);
}

fn deliver(l: &Link) {
    let events = std::mem::take(&mut *lock(&l.events));
    for e in events {
        match e {
            Event::Activated(r) => super::activated(r),
            Event::Triggered(id) => super::triggered(&id),
            Event::MessageClicked => super::message_clicked(),
        }
    }
}

// ---- the thread ----

struct Tray {
    bus: Connection,
    link: Arc<Link>,
    /// the icon as the panel was last told
    shown: State,
    /// the bus name: ours while the icon is up
    name: String,
    owned: bool,
    menu_revision: u32,
    /// the message by the icon: the call that shows it, and its id once answered
    note_serial: u32,
    note_id: u32,
    /// the app's own icon, for one that set none
    app_icon: OnceLock<Option<(Vec<u8>, i32, i32)>>,
}

impl Tray {
    fn new(bus: Connection, link: Arc<Link>) -> Tray {
        Tray { bus, link, shown: State::default(), name: format!("{ITEM}-{}-1", std::process::id()), owned: false, menu_revision: 1, note_serial: 0, note_id: 0, app_icon: OnceLock::new() }
    }

    fn run(mut self) {
        let mut ready = Vec::new();
        while self.bus.connected() {
            if !self.bus.has_queued() {
                wait(&[self.bus.fd(), self.link.wake.fd()], None, &mut ready);
            }
            self.link.wake.drain();
            let now = lock(&self.link.state).clone();
            self.sync(now);
            let notes = std::mem::take(&mut *lock(&self.link.notes));
            for n in notes {
                self.notify(&n);
            }
            for m in self.bus.dispatch() {
                self.heard(&m);
            }
        }
        self.link.watcher.store(false, Ordering::Release);
    }

    /// Tells the panel what changed.
    fn sync(&mut self, now: State) {
        if now.revision == self.shown.revision {
            return;
        }
        self.shown = now;
        if !self.shown.visible {
            if std::mem::take(&mut self.owned) {
                // the watcher sees the name go, and the icon with it
                self.bus.release_name(&self.name);
            }
            return;
        }
        if !self.owned {
            self.owned = matches!(self.bus.request_name(&self.name, 0), NAME_PRIMARY_OWNER | NAME_ALREADY_OWNER);
            self.register();
            return;
        }
        // What changed is not tracked finely: each signal is cheap and the panel re-reads
        // only what it is told.
        for what in ["NewIcon", "NewToolTip", "NewTitle"] {
            self.bus.send(Message::signal(ITEM_PATH, ITEM, what, Vec::new()));
        }
        self.menu_revision += 1;
        self.bus.send(Message::signal(MENU_PATH, MENU, "LayoutUpdated", vec![Value::U32(self.menu_revision), Value::I32(0)]));
    }

    fn register(&mut self) {
        if self.owned {
            let mut m = Message::call(WATCHER, WATCHER_PATH, WATCHER, "RegisterStatusNotifierItem", vec![Value::Str(self.name.clone())]);
            m.flags = NO_REPLY_EXPECTED;
            self.bus.send(m);
        }
    }

    fn notify(&mut self, n: &Note) {
        let app = rdil_sys::identity::app_id();
        let hints = Value::dict(vec![("urgency", Value::Byte(if n.kind == 2 { 2 } else { 1 }))]);
        // no icon (kind 3) is an empty app_icon, the specification's "none"
        let icon = if n.kind == 3 { String::new() } else { app.clone() };
        let actions = Value::strings(&["default".to_string(), "Open".to_string()]);
        let args = vec![Value::Str(app), Value::U32(self.note_id), Value::Str(icon), Value::Str(n.title.clone()), Value::Str(n.text.clone()), actions, hints, Value::I32(-1)];
        self.note_serial = self.bus.send(Message::call(NOTIFICATIONS, "/org/freedesktop/Notifications", NOTIFICATIONS, "Notify", args));
    }

    fn heard(&mut self, m: &Message) {
        match m.kind {
            Kind::Call => {
                let reply = match self.called(m) {
                    Ok(body) => Message::reply_to(m, body),
                    Err((name, text)) => Message::error_to(m, name, &text),
                };
                if m.flags & NO_REPLY_EXPECTED == 0 {
                    self.bus.send(reply);
                }
            }
            Kind::Return if self.note_serial != 0 && m.reply_serial == self.note_serial => {
                self.note_serial = 0;
                self.note_id = m.body.first().and_then(Value::uint).unwrap_or(0) as u32;
            }
            Kind::Signal if m.member == "NameOwnerChanged" && m.interface == rdil_dbus::BUS => {
                if let [name, _, new, ..] = m.body.as_slice()
                    && name.str() == Some(WATCHER)
                {
                    let up = new.str().is_some_and(|n| !n.is_empty());
                    self.link.watcher.store(up, Ordering::Release);
                    if up {
                        self.register(); // the panel came back
                    }
                }
            }
            Kind::Signal if m.member == "ActionInvoked" && m.interface == NOTIFICATIONS => {
                if self.note_id != 0 && m.body.first().and_then(Value::uint) == Some(u64::from(self.note_id)) {
                    self.link.tell(Event::MessageClicked);
                }
            }
            _ => {}
        }
    }

    fn called(&mut self, m: &Message) -> Result<Vec<Value>, (&'static str, String)> {
        let item = match m.path.as_str() {
            ITEM_PATH => true,
            MENU_PATH => false,
            _ => return Err(("org.freedesktop.DBus.Error.UnknownObject", m.path.clone())),
        };
        match m.interface.as_str() {
            PROPERTIES => {
                let names: &[&str] = if item { &ITEM_PROPERTIES } else { &MENU_PROPERTIES };
                let of = |name: &str| if item { self.item_property(name) } else { menu_property(name) };
                match (m.member.as_str(), m.body.get(1).and_then(Value::str)) {
                    ("Get", Some(name)) => of(name).map(|v| vec![Value::variant(v)]).ok_or_else(|| ("org.freedesktop.DBus.Error.UnknownProperty", name.to_string())),
                    ("GetAll", _) => Ok(vec![Value::dict(names.iter().filter_map(|n| Some((*n, of(n)?))).collect())]),
                    _ => Err(("org.freedesktop.DBus.Error.PropertyReadOnly", "read only".into())),
                }
            }
            INTROSPECTABLE => Ok(vec![Value::Str(if item { ITEM_XML } else { MENU_XML }.into())]),
            _ if item => self.item_call(m),
            _ => self.menu_call(m),
        }
    }

    // ---- the item ----

    fn item_call(&self, m: &Message) -> Result<Vec<Value>, (&'static str, String)> {
        let reason = match m.member.as_str() {
            "Activate" => Reason::Trigger,
            "SecondaryActivate" => Reason::MiddleClick,
            "ContextMenu" => Reason::Context, // the panel shows the dbusmenu itself
            "Scroll" => return Ok(Vec::new()),
            _ => return Err((UNKNOWN_METHOD, m.member.clone())),
        };
        self.link.tell(Event::Activated(reason));
        Ok(Vec::new())
    }

    fn title(&self) -> String {
        if self.shown.title.is_empty() { rdil_sys::identity::app_id() } else { self.shown.title.clone() }
    }

    fn icon(&self) -> Value {
        if !self.shown.rgba.is_empty() {
            return pixmaps(&self.shown.rgba, self.shown.w, self.shown.h);
        }
        self.app_icon.get_or_init(app_icon).as_ref().map_or_else(no_pixmaps, |(rgba, w, h)| pixmaps(rgba, *w, *h))
    }

    /// One property of the item; None for one it does not have.
    fn item_property(&self, name: &str) -> Option<Value> {
        let text = |s: &str| Value::Str(s.into());
        Some(match name {
            "Category" => text("ApplicationStatus"),
            "Id" => Value::Str(rdil_sys::identity::app_id()),
            "Title" => Value::Str(self.title()),
            "Status" => text("Active"),
            "WindowId" => Value::I32(0),
            "IconName" => Value::Str(if self.shown.rgba.is_empty() { rdil_sys::identity::app_id() } else { String::new() }),
            "IconThemePath" => Value::Str(exe_dir().map_or_else(String::new, |d| d.join("icons").to_string_lossy().into_owned())),
            "IconPixmap" => self.icon(),
            "OverlayIconName" | "AttentionIconName" | "AttentionMovieName" => text(""),
            "OverlayIconPixmap" | "AttentionIconPixmap" => no_pixmaps(),
            "ToolTip" => Value::Struct(vec![text(""), no_pixmaps(), Value::Str(self.title()), Value::Str(self.shown.tooltip.clone())]),
            "ItemIsMenu" => Value::Bool(false),
            "Menu" => Value::Path(MENU_PATH.into()),
            _ => return None,
        })
    }

    // ---- the menu ----

    fn menu_call(&self, m: &Message) -> Result<Vec<Value>, (&'static str, String)> {
        let menu = &self.shown.menu;
        let int = |v: Option<&Value>, or: i32| v.and_then(Value::sint).map_or(or, |v| v as i32);
        let ids = || Value::Array("i".into(), Vec::new());
        let event = |id: i32, what: Option<&str>| {
            if what == Some("clicked")
                && let Some(it) = item_of(menu, id).filter(|it| !it.separator && it.enabled)
            {
                self.link.tell(Event::Triggered(it.id.clone()));
            }
        };
        Ok(match m.member.as_str() {
            "GetLayout" => vec![Value::U32(self.menu_revision), node(menu, int(m.body.first(), 0), int(m.body.get(1), -1), &mut Vec::new())],
            "GetGroupProperties" => {
                let of = |id: &Value| id.sint().map(|id| Value::Struct(vec![Value::I32(id as i32), node_properties(menu, id as i32)]));
                vec![Value::Array("(ia{sv})".into(), m.body.first().map_or_else(Vec::new, |ids| ids.items().iter().filter_map(of).collect()))]
            }
            "GetProperty" => {
                let all = node_properties(menu, int(m.body.first(), 0));
                let one = m.body.get(1).and_then(Value::str).and_then(|name| all.get(name));
                vec![Value::variant(one.map_or_else(|| Value::Str(String::new()), |v| v.unwrap().clone()))]
            }
            "Event" => {
                event(int(m.body.first(), 0), m.body.get(1).and_then(Value::str));
                Vec::new()
            }
            "EventGroup" => {
                for e in m.body.first().map_or(&[][..], Value::items) {
                    if let [id, what, ..] = e.items() {
                        event(int(Some(id), 0), what.str());
                    }
                }
                vec![ids()]
            }
            "AboutToShow" => vec![Value::Bool(false)],
            "AboutToShowGroup" => vec![ids(), ids()],
            _ => return Err((UNKNOWN_METHOD, m.member.clone())),
        })
    }
}

// ---- the app's own icon ----

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(PathBuf::from)
}

/// The PNG the build put beside the program (out/<app>-linux-<arch>/icons/...), or the one
/// --install-desktop copied to the user's icon theme.
fn app_icon() -> Option<(Vec<u8>, i32, i32)> {
    let env = |v: &str| std::env::var_os(v).filter(|v| !v.is_empty()).map(PathBuf::from);
    let data = env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")));
    let dir = exe_dir();
    let bases: Vec<PathBuf> = [dir.clone(), dir.map(|d| d.join("../share")), data].into_iter().flatten().collect();
    let id = rdil_sys::identity::app_id();
    let files = [64, 48, 128, 96, 256, 32].into_iter().flat_map(|n| bases.iter().map(move |b| (n, b)));
    files.map(|(n, b)| b.join(format!("icons/hicolor/{n}x{n}/apps/{id}.png"))).find_map(|p| rdil_ui::pictures::decode_image_bytes(&std::fs::read(p).ok()?, 256, 256).ok())
}

fn no_pixmaps() -> Value {
    Value::Array("(iiay)".into(), Vec::new())
}

/// a(iiay): ARGB32 in network byte order, as the specification asks.
fn pixmaps(rgba: &[u8], w: i32, h: i32) -> Value {
    if w <= 0 || h <= 0 || rgba.len() != w as usize * h as usize * 4 {
        return no_pixmaps();
    }
    let argb = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [a, r, g, b]).collect();
    Value::Array("(iiay)".into(), vec![Value::Struct(vec![Value::I32(w), Value::I32(h), Value::Bytes(argb)])])
}

// ---- the menu: ids are the items' index + 1; 0 is the root ----

fn item_of(menu: &[MenuItem], id: i32) -> Option<&MenuItem> {
    menu.get(usize::try_from(id).ok()?.checked_sub(1)?)
}

fn node_properties(menu: &[MenuItem], id: i32) -> Value {
    let text = |s: &str| Value::Str(s.into());
    if id == 0 {
        return Value::dict(vec![("children-display", text("submenu"))]);
    }
    let Some(it) = item_of(menu, id) else { return Value::dict(Vec::new()) };
    if it.separator {
        return Value::dict(vec![("type", text("separator"))]);
    }
    let mut p = vec![("label", text(&it.text)), ("enabled", Value::Bool(it.enabled)), ("visible", Value::Bool(true))];
    if it.checkable {
        p.extend([("toggle-type", text("checkmark")), ("toggle-state", Value::I32(i32::from(it.checked)))]);
    }
    if !it.id.is_empty() && menu.iter().any(|c| c.parent == it.id) {
        p.push(("children-display", text("submenu")));
    }
    Value::dict(p)
}

/// A menu nests only so deep, and an item whose id is already a submenu above it opens none:
/// an item listed as its own parent (or a ring of them) would otherwise recurse for as long
/// as a panel asks with depth -1, and two items sharing such an id doubled the layout at
/// every level (2^16 nodes).
const MAX_LEVELS: usize = 16;

/// `above`: the ids of the submenus this one is in.
fn node<'a>(menu: &'a [MenuItem], id: i32, depth: i32, above: &mut Vec<&'a str>) -> Value {
    let mut children = Vec::new();
    let parent = item_of(menu, id).map_or("", |it| &it.id);
    let opens = if id == 0 { true } else { !parent.is_empty() && !above.contains(&parent) };
    if depth != 0 && above.len() < MAX_LEVELS && opens {
        above.push(parent);
        for (i, _) in menu.iter().enumerate().filter(|(_, it)| it.parent == parent) {
            children.push(Value::variant(node(menu, i as i32 + 1, if depth < 0 { -1 } else { depth - 1 }, above)));
        }
        above.pop();
    }
    Value::Struct(vec![Value::I32(id), node_properties(menu, id), Value::Array("v".into(), children)])
}

fn menu_property(name: &str) -> Option<Value> {
    Some(match name {
        "Version" => Value::U32(3),
        "TextDirection" => Value::Str("ltr".into()),
        "Status" => Value::Str("normal".into()),
        "IconThemePath" => Value::strings(&[]),
        _ => return None,
    })
}

const MENU_PROPERTIES: [&str; 4] = ["Version", "TextDirection", "Status", "IconThemePath"];
const ITEM_PROPERTIES: [&str; 16] = ["Category", "Id", "Title", "Status", "WindowId", "IconName", "IconThemePath", "IconPixmap", "OverlayIconName", "OverlayIconPixmap", "AttentionIconName", "AttentionIconPixmap", "AttentionMovieName", "ToolTip", "ItemIsMenu", "Menu"];

const ITEM_XML: &str = r#"<node><interface name="org.kde.StatusNotifierItem">
<method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="Scroll"><arg type="i" direction="in"/><arg type="s" direction="in"/></method>
<property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/>
<property name="Title" type="s" access="read"/><property name="Status" type="s" access="read"/>
<property name="WindowId" type="i" access="read"/><property name="IconName" type="s" access="read"/>
<property name="IconThemePath" type="s" access="read"/><property name="IconPixmap" type="a(iiay)" access="read"/>
<property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
<property name="ItemIsMenu" type="b" access="read"/><property name="Menu" type="o" access="read"/>
<signal name="NewIcon"/><signal name="NewToolTip"/><signal name="NewTitle"/>
<signal name="NewStatus"><arg type="s"/></signal>
</interface></node>"#;

const MENU_XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
<method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/>
<arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg type="ai" direction="in"/><arg type="as" direction="in"/>
<arg type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="Event"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/></method>
<method name="EventGroup"><arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/></method>
<method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/></method>
<property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="IconThemePath" type="as" access="read"/>
<signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
<signal name="ItemsPropertiesUpdated"><arg type="a(ia{sv})"/><arg type="a(ias)"/></signal>
</interface></node>"#;

#[cfg(test)]
mod tests {
    use super::*;
    use rdil_dbus::private_bus::PrivateBus;
    use std::time::{Duration, Instant};

    fn item(id: &str, text: &str, parent: &str) -> MenuItem {
        MenuItem { id: id.into(), text: text.into(), parent: parent.into(), ..MenuItem::default() }
    }

    fn children(n: &Value) -> Vec<&Value> {
        n.items()[2].items().iter().map(Value::unwrap).collect()
    }

    #[test]
    fn the_layout_nests_and_a_ring_ends() {
        let m = [item("file", "File", ""), item("open", "Open", "file"), item("me", "Me", "me"), item("me", "Me too", "")];
        let root = node(&m, 0, -1, &mut Vec::new());
        let top = children(&root);
        assert_eq!(top.len(), 2);
        assert_eq!(children(top[0])[0].items()[0].sint(), Some(2));
        // "me" opens once, and the one of that id inside it does not
        let me = children(top[1]);
        assert_eq!(me.len(), 1);
        assert!(children(me[0]).is_empty());
        assert!(children(children(&node(&m, 0, 1, &mut Vec::new()))[0]).is_empty(), "depth 1: the top level alone");
    }

    #[test]
    fn pixels_are_argb() {
        let v = pixmaps(&[1, 2, 3, 4], 1, 1);
        assert_eq!(v.items()[0].items()[2], Value::Bytes(vec![4, 1, 2, 3]));
        assert!(pixmaps(&[1, 2, 3], 1, 1).items().is_empty());
    }

    /// A panel on a private bus: the icon registers, its menu is read and clicked, and it
    /// goes; a panel that starts again gets it back.
    #[test]
    fn a_panel_shows_it() {
        let Some(daemon) = PrivateBus::start() else {
            println!("no dbus-daemon here");
            return;
        };
        let connect = || Connection::open(&daemon.address).expect("the private bus");
        let until = |panel: &mut Connection, what: &str, kind: Kind| -> Message {
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end {
                for m in panel.dispatch() {
                    if m.kind == kind && m.member == what {
                        if m.kind == Kind::Call && m.flags & NO_REPLY_EXPECTED == 0 {
                            panel.send(Message::reply_to(&m, Vec::new()));
                        }
                        return m;
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("no {what} in five seconds");
        };
        let mut panel = connect();
        assert_eq!(panel.request_name(WATCHER, 0), NAME_PRIMARY_OWNER);
        let l = start(connect()).expect("the tray's thread");
        assert!(l.watcher.load(Ordering::Acquire));

        let show = |s: State| {
            *lock(&l.state) = s;
            l.wake.wake();
        };
        let state = State { visible: true, tooltip: "busy".into(), title: "App".into(), menu: vec![item("open", "Open", ""), item("quit", "Quit", "")], revision: 1, ..State::default() };
        show(state.clone());
        let name = until(&mut panel, "RegisterStatusNotifierItem", Kind::Call).body[0].str().expect("its name").to_string();
        let ask = |panel: &mut Connection, path: &str, interface: &str, member: &str, body: Vec<Value>| panel.call(Message::call(&name, path, interface, member, body), 2000).expect("an answer");
        let get = |panel: &mut Connection, prop: &str| ask(panel, ITEM_PATH, PROPERTIES, "Get", vec![Value::Str(ITEM.into()), Value::Str(prop.into())]);
        assert_eq!(get(&mut panel, "Title").body[0].str(), Some("App"));
        assert_eq!(get(&mut panel, "ToolTip").body[0].unwrap().items()[3].str(), Some("busy"));
        assert!(get(&mut panel, "Nothing").is_error());

        let layout = ask(&mut panel, MENU_PATH, MENU, "GetLayout", vec![Value::I32(0), Value::I32(-1), Value::strings(&[])]);
        let top = children(&layout.body[1]);
        assert_eq!(top[1].items()[1].get("label").and_then(Value::str), Some("Quit"));
        ask(&mut panel, MENU_PATH, MENU, "Event", vec![Value::I32(2), Value::Str("clicked".into()), Value::variant(Value::I32(0)), Value::U32(0)]);
        ask(&mut panel, ITEM_PATH, ITEM, "Activate", vec![Value::I32(0), Value::I32(0)]);
        assert!(matches!(lock(&l.events).as_slice(), [Event::Triggered(id), Event::Activated(Reason::Trigger)] if id == "quit"));

        // a change is signalled
        panel.add_match(&format!("type='signal',interface='{MENU}'"));
        show(State { menu: vec![item("open", "Open", "")], revision: 2, ..state.clone() });
        assert_eq!(until(&mut panel, "LayoutUpdated", Kind::Signal).body[0].uint(), Some(2));

        // the panel goes and comes back
        panel.release_name(WATCHER);
        drop(panel);
        let mut panel = connect();
        let end = Instant::now() + Duration::from_secs(5);
        while l.watcher.load(Ordering::Acquire) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!l.watcher.load(Ordering::Acquire));
        panel.request_name(WATCHER, 0);
        until(&mut panel, "RegisterStatusNotifierItem", Kind::Call);

        // hidden: the name goes
        panel.add_match(&format!("type='signal',interface='{}',member='NameOwnerChanged'", rdil_dbus::BUS));
        show(State { visible: false, revision: 3, ..state });
        loop {
            let m = until(&mut panel, "NameOwnerChanged", Kind::Signal);
            if m.body[0].str() == Some(&name) {
                assert_eq!(m.body[2].str(), Some(""));
                break;
            }
        }
    }
}
