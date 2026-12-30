//! AT-SPI2, the accessibility protocol of the Linux desktops (what Orca, Accerciser and
//! dogtail read): an application's side of it, as messages in and messages out. No socket
//! here -- the host owns the connection to the accessibility bus, hands the calls that
//! arrive to [`Bridge::handle`], and sends what [`Bridge::publish`] answers -- so this
//! builds and is tested on every system.
//!
//! What is offered, over a flat list of [`Node`]s the host publishes after a frame:
//!
//!   org.a11y.atspi.Accessible    names, descriptions, roles, states, parents and children
//!   org.a11y.atspi.Application   on the root: the toolkit's name and version
//!   org.a11y.atspi.Component     where a node is, and which node is at a point
//!   org.a11y.atspi.Action        "click" for what takes a press; "increment" and
//!                                "decrement" for what is adjusted (a slider)
//!   org.freedesktop.DBus.Properties
//!
//! and the events a screen reader follows the app by: focus, checked, enabled, a name or a
//! description that changed, children added and removed, the window activated and
//! deactivated, and an announcement (a toast).
//!
//! Not offered: the Text, EditableText and Value interfaces (the tree holds neither an
//! editor's text nor a slider's number, as on the other systems: a slider's value is in
//! its description), a filled Cache (its GetItems answers with no items, so clients ask
//! object by object), and key
//! events forwarded to the registry (an Orca before 46 on X11 needs them for its own
//! commands inside the window; later ones grab their keys themselves).
//!
//! The tree is three levels of object paths under [`ROOT`]'s folder: `root` (the
//! application), `window` (its one frame) and a number for each node, which a node keeps
//! for as long as its `key` is in the published list.

use crate::{Kind, Message, Value};
use std::collections::HashMap;

/// The registry on the accessibility bus, and the object every application is a child of.
pub const REGISTRY: &str = "org.a11y.atspi.Registry";
pub const ROOT: &str = "/org/a11y/atspi/accessible/root";
pub const WINDOW: &str = "/org/a11y/atspi/accessible/window";
pub const NULL: &str = "/org/a11y/atspi/null";
/// Where a client asks for everything at once (org.a11y.atspi.Cache). Answered with
/// nothing, which sends it to the objects themselves.
pub const CACHE: &str = "/org/a11y/atspi/cache";

/// Where the session bus says the accessibility bus is: `GetAddress` on [`BUS_PATH`] of
/// [`BUS_NAME`], interface [`BUS_NAME`]; and whether anything reads it, `IsEnabled` and
/// `ScreenReaderEnabled` of [`STATUS`] there.
pub const BUS_NAME: &str = "org.a11y.Bus";
pub const BUS_PATH: &str = "/org/a11y/bus";
pub const STATUS: &str = "org.a11y.Status";

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const APPLICATION: &str = "org.a11y.atspi.Application";
const COMPONENT: &str = "org.a11y.atspi.Component";
const ACTION: &str = "org.a11y.atspi.Action";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const EVENT_OBJECT: &str = "org.a11y.atspi.Event.Object";
const EVENT_WINDOW: &str = "org.a11y.atspi.Event.Window";

/// AtspiRole's numbers, for the roles a host maps its own to.
pub mod role {
    pub const ALERT: u32 = 2;
    pub const CHECK_BOX: u32 = 7;
    pub const COMBO_BOX: u32 = 11;
    pub const DIALOG: u32 = 16;
    pub const FRAME: u32 = 23;
    pub const IMAGE: u32 = 27;
    pub const LABEL: u32 = 29;
    pub const LIST: u32 = 31;
    pub const LIST_ITEM: u32 = 32;
    pub const MENU_ITEM: u32 = 35;
    pub const PAGE_TAB: u32 = 37;
    pub const PANEL: u32 = 39;
    pub const PROGRESS_BAR: u32 = 42;
    pub const PUSH_BUTTON: u32 = 43;
    pub const RADIO_BUTTON: u32 = 44;
    pub const SLIDER: u32 = 51;
    pub const TOGGLE_BUTTON: u32 = 62;
    pub const APPLICATION: u32 = 75;
    pub const ENTRY: u32 = 79;
    pub const HEADING: u32 = 83;
    pub const LINK: u32 = 88;
    pub const NOTIFICATION: u32 = 101;
}

/// A role's name as AT-SPI spells it (atspi_role_get_name).
pub fn role_name(r: u32) -> &'static str {
    match r {
        role::ALERT => "alert",
        role::CHECK_BOX => "check box",
        role::COMBO_BOX => "combo box",
        role::DIALOG => "dialog",
        role::FRAME => "frame",
        role::IMAGE => "image",
        role::LABEL => "label",
        role::LIST => "list",
        role::LIST_ITEM => "list item",
        role::MENU_ITEM => "menu item",
        role::PAGE_TAB => "page tab",
        role::PANEL => "panel",
        role::PROGRESS_BAR => "progress bar",
        role::PUSH_BUTTON => "push button",
        role::RADIO_BUTTON => "radio button",
        role::SLIDER => "slider",
        role::TOGGLE_BUTTON => "toggle button",
        role::APPLICATION => "application",
        role::ENTRY => "entry",
        role::HEADING => "heading",
        role::LINK => "link",
        role::NOTIFICATION => "notification",
        _ => "unknown",
    }
}

/// AtspiStateType's bits (the state set is 64 bits, sent as two words).
mod state {
    pub const ACTIVE: u64 = 1 << 1;
    pub const CHECKED: u64 = 1 << 4;
    pub const EDITABLE: u64 = 1 << 7;
    pub const ENABLED: u64 = 1 << 8;
    pub const FOCUSABLE: u64 = 1 << 11;
    pub const FOCUSED: u64 = 1 << 12;
    pub const MODAL: u64 = 1 << 16;
    pub const SELECTABLE: u64 = 1 << 22;
    pub const SELECTED: u64 = 1 << 23;
    pub const SENSITIVE: u64 = 1 << 24;
    pub const SHOWING: u64 = 1 << 25;
    pub const VISIBLE: u64 = 1 << 30;
    pub const CHECKABLE: u64 = 1 << 41;
}

/// AtspiCoordType.
const COORD_SCREEN: u64 = 0;
const COORD_PARENT: u64 = 2;

/// One node of the published tree, parents before children.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// AtspiRole ([`role`])
    pub role: u32,
    pub name: String,
    pub description: String,
    /// its index in the same list; None for one the window holds
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub checkable: bool,
    pub checked: bool,
    pub enabled: bool,
    pub focused: bool,
    /// "click" is offered
    pub pressable: bool,
    /// "increment" and "decrement" are offered
    pub adjustable: bool,
    /// x, y, w, h in the window's pixels
    pub bounds: (f32, f32, f32, f32),
    /// what stays the same for as long as the node is the same thing (its item)
    pub key: u64,
}

/// The window the nodes are in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub title: String,
    /// it has the keyboard
    pub active: bool,
    /// its content's size in pixels
    pub size: (f32, f32),
    /// where its content's top left corner is on the screen, in the units a client is
    /// answered in, when the window system says (X11 does, Wayland does not)
    pub origin: Option<(i32, i32)>,
    /// pixels per unit a client is answered in: 1 on X11, the output's scale on Wayland
    pub scale: f32,
}

/// What a client asked the app to do, for the host to perform in its next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// a press at a point of the window, in pixels
    Press { x: f32, y: f32 },
    /// a step of what is adjusted: +1 or -1
    Adjust { key: u64, dir: i32 },
    /// the keyboard's focus
    Focus { key: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Obj {
    Root,
    Window,
    Node(usize),
}

/// An application's AT-SPI objects.
#[derive(Debug)]
pub struct Bridge {
    app_name: String,
    toolkit: &'static str,
    version: String,
    /// our unique name on the accessibility bus
    bus: String,
    /// the desktop, as the registry's answer to Embed names it
    desktop: (String, String),
    /// what the registry numbered the application
    app_id: i32,
    nodes: Vec<Node>,
    /// each node's number in its object path
    ids: Vec<u32>,
    by_key: HashMap<u64, u32>,
    next_id: u32,
    window: Window,
    asked: bool,
    acts: Vec<Act>,
}

fn reference(bus: &str, path: &str) -> Value {
    Value::Struct(vec![Value::Str(bus.to_string()), Value::Path(path.to_string())])
}

fn node_path(id: u32) -> String {
    format!("/org/a11y/atspi/accessible/{id}")
}

fn unknown_method(call: &Message) -> Message {
    Message::error_to(call, "org.freedesktop.DBus.Error.UnknownMethod", &format!("{}.{}", call.interface, call.member))
}

fn unknown_property(call: &Message, name: &str) -> Message {
    Message::error_to(call, "org.freedesktop.DBus.Error.UnknownProperty", name)
}

fn arg_int(call: &Message, i: usize) -> i64 {
    call.body.get(i).and_then(Value::sint).or_else(|| call.body.get(i).and_then(Value::uint).map(|v| v as i64)).unwrap_or(0)
}

fn arg_uint(call: &Message, i: usize) -> u64 {
    call.body.get(i).and_then(Value::uint).or_else(|| call.body.get(i).and_then(Value::sint).map(|v| v as u64)).unwrap_or(0)
}

fn arg_str(call: &Message, i: usize) -> &str {
    call.body.get(i).and_then(Value::str).unwrap_or("")
}

impl Bridge {
    /// `app_name` is what a screen reader calls the application; `toolkit` and `version`
    /// what it is told drew it.
    pub fn new(app_name: &str, toolkit: &'static str, version: &str) -> Bridge {
        Bridge {
            app_name: app_name.to_string(),
            toolkit,
            version: version.to_string(),
            bus: String::new(),
            desktop: (REGISTRY.to_string(), ROOT.to_string()),
            app_id: -1,
            nodes: Vec::new(),
            ids: Vec::new(),
            by_key: HashMap::new(),
            next_id: 1,
            window: Window { scale: 1.0, ..Window::default() },
            asked: false,
            acts: Vec::new(),
        }
    }

    /// The call that makes the application a child of the desktop: to be sent on the
    /// accessibility bus once connected to it as `unique_name`, its answer given to
    /// [`Bridge::embedded`].
    pub fn embed(&mut self, unique_name: &str) -> Message {
        self.bus = unique_name.to_string();
        Message::call(REGISTRY, ROOT, "org.a11y.atspi.Socket", "Embed", vec![reference(unique_name, ROOT)])
    }

    /// The registry's answer to [`Bridge::embed`]: the desktop the application is under.
    pub fn embedded(&mut self, reply: &Message) {
        if reply.is_error() {
            return;
        }
        if let Some(Value::Struct(parts)) = reply.body.first()
            && let (Some(bus), Some(path)) = (parts.first().and_then(Value::str), parts.get(1).and_then(Value::str))
        {
            self.desktop = (bus.to_string(), path.to_string());
        }
    }

    /// Whether a client has asked anything of the tree yet: from then on it is worth
    /// publishing.
    pub fn asked(&self) -> bool {
        self.asked
    }

    /// What clients asked the app to do since the last call.
    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    fn me(&self, path: &str) -> Value {
        reference(&self.bus, path)
    }

    fn path_of(&self, o: Obj) -> String {
        match o {
            Obj::Root => ROOT.to_string(),
            Obj::Window => WINDOW.to_string(),
            Obj::Node(i) => node_path(self.ids[i]),
        }
    }

    fn resolve(&self, path: &str) -> Option<Obj> {
        match path {
            ROOT => Some(Obj::Root),
            WINDOW => Some(Obj::Window),
            _ => {
                let id: u32 = path.strip_prefix("/org/a11y/atspi/accessible/")?.parse().ok()?;
                self.ids.iter().position(|&x| x == id).map(Obj::Node)
            }
        }
    }

    /// The nodes the window itself holds.
    fn top(&self) -> Vec<usize> {
        (0..self.nodes.len()).filter(|&i| self.nodes[i].parent.is_none()).collect()
    }

    fn children(&self, o: Obj) -> Vec<Obj> {
        match o {
            Obj::Root => vec![Obj::Window],
            Obj::Window => self.top().into_iter().map(Obj::Node).collect(),
            Obj::Node(i) => self.nodes[i].children.iter().filter(|&&c| c < self.nodes.len()).map(|&c| Obj::Node(c)).collect(),
        }
    }

    fn parent(&self, o: Obj) -> Value {
        match o {
            Obj::Root => reference(&self.desktop.0, &self.desktop.1),
            Obj::Window => self.me(ROOT),
            Obj::Node(i) => match self.nodes[i].parent.filter(|&p| p < self.nodes.len()) {
                Some(p) => self.me(&node_path(self.ids[p])),
                None => self.me(WINDOW),
            },
        }
    }

    fn index_in_parent(&self, o: Obj) -> i32 {
        match o {
            Obj::Root => -1,
            Obj::Window => 0,
            Obj::Node(i) => {
                let sibs = match self.nodes[i].parent.filter(|&p| p < self.nodes.len()) {
                    Some(p) => self.nodes[p].children.clone(),
                    None => self.top(),
                };
                sibs.iter().position(|&s| s == i).map_or(-1, |k| k as i32)
            }
        }
    }

    fn role(&self, o: Obj) -> u32 {
        match o {
            Obj::Root => role::APPLICATION,
            Obj::Window => role::FRAME,
            Obj::Node(i) => self.nodes[i].role,
        }
    }

    fn name(&self, o: Obj) -> &str {
        match o {
            Obj::Root => &self.app_name,
            Obj::Window => &self.window.title,
            Obj::Node(i) => &self.nodes[i].name,
        }
    }

    fn description(&self, o: Obj) -> &str {
        match o {
            Obj::Node(i) => &self.nodes[i].description,
            _ => "",
        }
    }

    fn states(&self, o: Obj) -> u64 {
        match o {
            Obj::Root => 0,
            Obj::Window => state::ENABLED | state::SENSITIVE | state::SHOWING | state::VISIBLE | if self.window.active { state::ACTIVE } else { 0 },
            Obj::Node(i) => node_states(&self.nodes[i]),
        }
    }

    fn interfaces(&self, o: Obj) -> Vec<String> {
        let mut out = vec![ACCESSIBLE.to_string()];
        match o {
            Obj::Root => out.push(APPLICATION.to_string()),
            Obj::Window => out.push(COMPONENT.to_string()),
            Obj::Node(i) => {
                out.push(COMPONENT.to_string());
                if !actions(&self.nodes[i]).is_empty() {
                    out.push(ACTION.to_string());
                }
            }
        }
        out
    }

    /// x, y, w, h in the window's pixels.
    fn rect_px(&self, o: Obj) -> (f32, f32, f32, f32) {
        match o {
            Obj::Node(i) => self.nodes[i].bounds,
            _ => (0.0, 0.0, self.window.size.0, self.window.size.1),
        }
    }

    /// An object's extents as a client asked for them.
    fn extents(&self, o: Obj, coord: u64) -> (i32, i32, i32, i32) {
        let s = if self.window.scale > 0.0 { self.window.scale } else { 1.0 };
        let r = self.rect_px(o);
        let (mut x, mut y) = (r.0 / s, r.1 / s);
        if coord == COORD_PARENT {
            if let Obj::Node(i) = o
                && let Some(p) = self.nodes[i].parent.filter(|&p| p < self.nodes.len())
            {
                x -= self.nodes[p].bounds.0 / s;
                y -= self.nodes[p].bounds.1 / s;
            }
        } else if coord == COORD_SCREEN
            && let Some((ox, oy)) = self.window.origin
        {
            x += ox as f32;
            y += oy as f32;
        }
        (x.round() as i32, y.round() as i32, (r.2 / s).round() as i32, (r.3 / s).round() as i32)
    }

    /// A point a client gave, as the window's pixels.
    fn point_px(&self, x: i64, y: i64, coord: u64) -> (f32, f32) {
        let s = if self.window.scale > 0.0 { self.window.scale } else { 1.0 };
        let (mut x, mut y) = (x as f32, y as f32);
        if coord == COORD_SCREEN
            && let Some((ox, oy)) = self.window.origin
        {
            x -= ox as f32;
            y -= oy as f32;
        }
        (x * s, y * s)
    }

    fn holds(&self, o: Obj, p: (f32, f32)) -> bool {
        let r = self.rect_px(o);
        p.0 >= r.0 && p.0 < r.0 + r.2 && p.1 >= r.1 && p.1 < r.1 + r.3
    }

    // ---- calls ----

    /// Answers a method call to one of the objects: the return, or the error.
    pub fn handle(&mut self, call: &Message) -> Message {
        if call.kind != Kind::Call {
            return unknown_method(call);
        }
        if call.path == CACHE {
            // libatspi asks every application it meets for its cache, and warns when there
            // is no answer: an empty one, in the signature it expects
            return match call.member.as_str() {
                "GetItems" => Message::reply_to(call, vec![Value::Array("((so)(so)(so)iiassusau)".into(), Vec::new())]),
                _ => unknown_method(call),
            };
        }
        let Some(o) = self.resolve(&call.path) else {
            return Message::error_to(call, "org.freedesktop.DBus.Error.UnknownObject", &call.path);
        };
        // Something reads the tree once it asks past the application itself: the registry
        // numbers every application as it registers (Set Id), and a desktop may list their
        // names, without anything being read to anyone.
        if o != Obj::Root {
            self.asked = true;
        }
        match call.interface.as_str() {
            ACCESSIBLE => self.accessible(call, o),
            APPLICATION if o == Obj::Root => self.application(call),
            COMPONENT if o != Obj::Root => self.component(call, o),
            ACTION if matches!(o, Obj::Node(_)) => self.action(call, o),
            PROPERTIES => self.properties(call, o),
            "org.freedesktop.DBus.Introspectable" if call.member == "Introspect" => Message::reply_to(call, vec![Value::Str("<node/>".to_string())]),
            // a call that names no interface: by its member, as the bus allows
            "" => {
                for iface in [ACCESSIBLE, COMPONENT, ACTION, APPLICATION] {
                    let mut named = call.clone();
                    named.interface = iface.to_string();
                    let r = self.handle(&named);
                    if !r.is_error() {
                        return r;
                    }
                }
                unknown_method(call)
            }
            _ => unknown_method(call),
        }
    }

    fn accessible(&self, call: &Message, o: Obj) -> Message {
        let out = match call.member.as_str() {
            "GetChildAtIndex" => {
                let kids = self.children(o);
                let i = arg_int(call, 0);
                match usize::try_from(i).ok().and_then(|i| kids.get(i)) {
                    Some(&k) => self.me(&self.path_of(k)),
                    None => reference("", NULL),
                }
            }
            "GetChildren" => Value::Array("(so)".into(), self.children(o).into_iter().map(|k| self.me(&self.path_of(k))).collect()),
            "GetIndexInParent" => Value::I32(self.index_in_parent(o)),
            "GetRelationSet" => Value::Array("(ua(so))".into(), Vec::new()),
            "GetRole" => Value::U32(self.role(o)),
            "GetRoleName" | "GetLocalizedRoleName" => Value::Str(role_name(self.role(o)).to_string()),
            "GetState" => {
                let s = self.states(o);
                Value::Array("u".into(), vec![Value::U32(s as u32), Value::U32((s >> 32) as u32)])
            }
            "GetAttributes" => Value::Array("{ss}".into(), vec![Value::Entry(Box::new(Value::Str("toolkit".into())), Box::new(Value::Str(self.toolkit.to_string())))]),
            "GetApplication" => self.me(ROOT),
            "GetInterfaces" => Value::strings(&self.interfaces(o)),
            _ => return unknown_method(call),
        };
        Message::reply_to(call, vec![out])
    }

    fn application(&self, call: &Message) -> Message {
        match call.member.as_str() {
            "GetLocale" => Message::reply_to(call, vec![Value::Str("en_US.UTF-8".to_string())]),
            // deprecated, and still called by some: nothing to do
            "RegisterEventListener" | "DeregisterEventListener" => Message::reply_to(call, Vec::new()),
            _ => unknown_method(call),
        }
    }

    fn component(&mut self, call: &Message, o: Obj) -> Message {
        let out = match call.member.as_str() {
            "Contains" => {
                let p = self.point_px(arg_int(call, 0), arg_int(call, 1), arg_uint(call, 2));
                vec![Value::Bool(self.holds(o, p))]
            }
            "GetAccessibleAtPoint" => {
                let p = self.point_px(arg_int(call, 0), arg_int(call, 1), arg_uint(call, 2));
                // The deepest node that holds the point: later nodes are deeper, or drawn
                // above. Asked of a node, only what is inside it.
                let inside = |i: usize| match o {
                    Obj::Node(top) => {
                        let mut at = Some(i);
                        while let Some(k) = at {
                            if k == top {
                                return true;
                            }
                            at = self.nodes[k].parent.filter(|&p| p < self.nodes.len());
                        }
                        false
                    }
                    _ => true,
                };
                let hit = (0..self.nodes.len()).rev().find(|&i| inside(i) && self.holds(Obj::Node(i), p));
                vec![match hit {
                    Some(i) => self.me(&node_path(self.ids[i])),
                    None if self.holds(o, p) => self.me(&self.path_of(o)),
                    None => reference("", NULL),
                }]
            }
            "GetExtents" => {
                let (x, y, w, h) = self.extents(o, arg_uint(call, 0));
                vec![Value::Struct(vec![Value::I32(x), Value::I32(y), Value::I32(w), Value::I32(h)])]
            }
            "GetPosition" => {
                let (x, y, _, _) = self.extents(o, arg_uint(call, 0));
                vec![Value::I32(x), Value::I32(y)]
            }
            "GetSize" => {
                let (_, _, w, h) = self.extents(o, 1);
                vec![Value::I32(w), Value::I32(h)]
            }
            // ATSPI_LAYER_WIDGET, ATSPI_LAYER_WINDOW
            "GetLayer" => vec![Value::U32(if o == Obj::Window { 7 } else { 3 })],
            "GetMDIZOrder" => vec![Value::I16(0)],
            "GetAlpha" => vec![Value::F64(1.0)],
            "GrabFocus" => {
                let ok = match o {
                    Obj::Node(i) if self.nodes[i].enabled => {
                        self.acts.push(Act::Focus { key: self.nodes[i].key });
                        true
                    }
                    _ => false,
                };
                vec![Value::Bool(ok)]
            }
            "SetExtents" | "SetPosition" | "SetSize" | "ScrollTo" | "ScrollToPoint" => vec![Value::Bool(false)],
            _ => return unknown_method(call),
        };
        Message::reply_to(call, out)
    }

    fn action(&mut self, call: &Message, o: Obj) -> Message {
        let Obj::Node(i) = o else { return unknown_method(call) };
        let names = actions(&self.nodes[i]);
        if names.is_empty() {
            return unknown_method(call); // it has no Action interface (GetInterfaces)
        }
        let at = usize::try_from(arg_int(call, 0)).ok().filter(|&k| k < names.len());
        let out = match call.member.as_str() {
            "GetName" | "GetLocalizedName" => Value::Str(at.map_or("", |k| names[k]).to_string()),
            "GetDescription" | "GetKeyBinding" => Value::Str(String::new()),
            "GetActions" => Value::Array("(sss)".into(), names.iter().map(|n| Value::Struct(vec![Value::Str((*n).to_string()), Value::Str(String::new()), Value::Str(String::new())])).collect()),
            "DoAction" => {
                let n = &self.nodes[i];
                let ok = n.enabled && at.is_some();
                if ok {
                    self.acts.push(match at.map_or("", |k| names[k]) {
                        "increment" => Act::Adjust { key: n.key, dir: 1 },
                        "decrement" => Act::Adjust { key: n.key, dir: -1 },
                        _ => Act::Press { x: n.bounds.0 + n.bounds.2 * 0.5, y: n.bounds.1 + n.bounds.3 * 0.5 },
                    });
                }
                Value::Bool(ok)
            }
            _ => return unknown_method(call),
        };
        Message::reply_to(call, vec![out])
    }

    fn property(&self, o: Obj, iface: &str, name: &str) -> Option<Value> {
        Some(match (iface, name) {
            (ACCESSIBLE, "Name") => Value::Str(self.name(o).to_string()),
            (ACCESSIBLE, "Description") | (ACCESSIBLE, "HelpText") => Value::Str(self.description(o).to_string()),
            (ACCESSIBLE, "Parent") => self.parent(o),
            (ACCESSIBLE, "ChildCount") => Value::I32(self.children(o).len() as i32),
            (ACCESSIBLE, "Locale") => Value::Str("en_US.UTF-8".to_string()),
            (ACCESSIBLE, "AccessibleId") => Value::Str(String::new()),
            (APPLICATION, "ToolkitName") if o == Obj::Root => Value::Str(self.toolkit.to_string()),
            (APPLICATION, "Version") if o == Obj::Root => Value::Str(self.version.clone()),
            (APPLICATION, "AtspiVersion") if o == Obj::Root => Value::Str("2.1".to_string()),
            (APPLICATION, "Id") if o == Obj::Root => Value::I32(self.app_id),
            (ACTION, "NActions") => match o {
                Obj::Node(i) => Value::I32(actions(&self.nodes[i]).len() as i32),
                _ => return None,
            },
            _ => return None,
        })
    }

    fn properties(&mut self, call: &Message, o: Obj) -> Message {
        let iface = arg_str(call, 0).to_string();
        match call.member.as_str() {
            "Get" => {
                let name = arg_str(call, 1);
                match self.property(o, &iface, name) {
                    Some(v) => Message::reply_to(call, vec![Value::variant(v)]),
                    None => unknown_property(call, name),
                }
            }
            "GetAll" => {
                let names: &[&str] = match iface.as_str() {
                    ACCESSIBLE => &["Name", "Description", "Parent", "ChildCount", "Locale", "AccessibleId", "HelpText"],
                    APPLICATION => &["ToolkitName", "Version", "AtspiVersion", "Id"],
                    ACTION => &["NActions"],
                    _ => &[],
                };
                let all = names.iter().filter_map(|n| self.property(o, &iface, n).map(|v| (*n, v))).collect();
                Message::reply_to(call, vec![Value::dict(all)])
            }
            // the registry numbers the application
            "Set" if o == Obj::Root && iface == APPLICATION && arg_str(call, 1) == "Id" => {
                self.app_id = arg_int(call, 2) as i32;
                Message::reply_to(call, Vec::new())
            }
            "Set" => Message::error_to(call, "org.freedesktop.DBus.Error.PropertyReadOnly", arg_str(call, 1)),
            _ => unknown_method(call),
        }
    }

    // ---- events ----

    fn event(&self, path: &str, iface: &str, member: &str, detail: &str, d1: i32, any: Value) -> Message {
        let body = vec![Value::Str(detail.to_string()), Value::I32(d1), Value::I32(0), Value::variant(any), Value::Array("{sv}".into(), Vec::new())];
        Message::signal(path, iface, member, body)
    }

    fn state_changed(&self, path: &str, what: &str, on: bool) -> Message {
        self.event(path, EVENT_OBJECT, "StateChanged", what, i32::from(on), Value::I32(0))
    }

    /// The tree as it is after a frame: replaces what was published, and answers the
    /// events that say what changed, to be sent on the accessibility bus. `announce` is
    /// what a screen reader should say now without moving (a toast), empty for nothing.
    pub fn publish(&mut self, nodes: Vec<Node>, window: Window, announce: &str) -> Vec<Message> {
        let mut out = Vec::new();
        let old_nodes = std::mem::take(&mut self.nodes);
        let old_ids = std::mem::take(&mut self.ids);
        let old_window = std::mem::replace(&mut self.window, window);
        let old_keys: HashMap<u64, usize> = old_nodes.iter().enumerate().map(|(i, n)| (n.key, i)).collect();

        // each node its number: the one its key had, or the next
        let mut by_key = HashMap::with_capacity(nodes.len());
        let mut ids = Vec::with_capacity(nodes.len());
        for n in &nodes {
            let id = match self.by_key.get(&n.key) {
                // (a key met twice in one list: the second is another object)
                Some(&id) if !by_key.contains_key(&n.key) => id,
                _ => {
                    let id = self.next_id;
                    self.next_id = self.next_id.wrapping_add(1).max(1);
                    id
                }
            };
            by_key.insert(n.key, id);
            ids.push(id);
        }
        self.nodes = nodes;
        self.ids = ids;
        self.by_key = by_key;

        // children that went and came, parent by parent: the window's, then each node's
        let kids_of = |list: &[Node], ids: &[u32], parent: Option<usize>| -> Vec<u32> {
            match parent {
                None => (0..list.len()).filter(|&i| list[i].parent.is_none()).map(|i| ids[i]).collect(),
                Some(p) => list[p].children.iter().filter(|&&c| c < list.len()).map(|&c| ids[c]).collect(),
            }
        };
        let mut parents: Vec<(String, Vec<u32>, Vec<u32>)> = vec![(WINDOW.to_string(), kids_of(&old_nodes, &old_ids, None), kids_of(&self.nodes, &self.ids, None))];
        for (i, n) in self.nodes.iter().enumerate() {
            if let Some(&oi) = old_keys.get(&n.key).filter(|&&oi| old_ids[oi] == self.ids[i]) {
                parents.push((node_path(self.ids[i]), kids_of(&old_nodes, &old_ids, Some(oi)), kids_of(&self.nodes, &self.ids, Some(i))));
            }
        }
        for (path, was, now) in &parents {
            if was == now {
                continue;
            }
            for (k, id) in was.iter().enumerate().rev() {
                if !now.contains(id) {
                    out.push(self.event(path, EVENT_OBJECT, "ChildrenChanged", "remove", k as i32, self.me(&node_path(*id))));
                }
            }
            for (k, id) in now.iter().enumerate() {
                if !was.contains(id) {
                    out.push(self.event(path, EVENT_OBJECT, "ChildrenChanged", "add", k as i32, self.me(&node_path(*id))));
                }
            }
        }

        // what the nodes that stayed say differently
        let mut focus_lost = Vec::new();
        let mut focus_won = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let path = node_path(self.ids[i]);
            let Some(o) = old_keys.get(&n.key).map(|&oi| &old_nodes[oi]).filter(|_| old_ids.contains(&self.ids[i])) else {
                if n.focused {
                    focus_won.push(path);
                }
                continue;
            };
            if n.name != o.name {
                out.push(self.event(&path, EVENT_OBJECT, "PropertyChange", "accessible-name", 0, Value::Str(n.name.clone())));
            }
            if n.description != o.description {
                out.push(self.event(&path, EVENT_OBJECT, "PropertyChange", "accessible-description", 0, Value::Str(n.description.clone())));
            }
            if n.checked != o.checked {
                out.push(self.state_changed(&path, "checked", n.checked));
                if matches!(n.role, role::PAGE_TAB | role::LIST_ITEM) {
                    out.push(self.state_changed(&path, "selected", n.checked));
                }
            }
            if n.enabled != o.enabled {
                out.push(self.state_changed(&path, "enabled", n.enabled));
                out.push(self.state_changed(&path, "sensitive", n.enabled));
            }
            if n.focused != o.focused {
                if n.focused { focus_won.push(path) } else { focus_lost.push(path) }
            }
        }
        // the window before what is in it, a focus lost before the one won
        if self.window.title != old_window.title {
            out.push(self.event(WINDOW, EVENT_OBJECT, "PropertyChange", "accessible-name", 0, Value::Str(self.window.title.clone())));
        }
        if self.window.active != old_window.active {
            let member = if self.window.active { "Activate" } else { "Deactivate" };
            out.push(self.event(WINDOW, EVENT_WINDOW, member, "", 0, Value::Str(self.window.title.clone())));
            out.push(self.state_changed(WINDOW, "active", self.window.active));
        }
        for p in &focus_lost {
            out.push(self.state_changed(p, "focused", false));
        }
        for p in &focus_won {
            out.push(self.state_changed(p, "focused", true));
        }
        if !announce.is_empty() {
            // ATSPI_LIVE_ASSERTIVE
            out.push(self.event(WINDOW, EVENT_OBJECT, "Announcement", "", 2, Value::Str(announce.to_string())));
        }
        out
    }
}

fn node_states(n: &Node) -> u64 {
    let mut s = state::VISIBLE | state::SHOWING;
    if n.enabled {
        s |= state::ENABLED | state::SENSITIVE;
    }
    if n.pressable || n.adjustable || n.checkable || n.role == role::ENTRY {
        s |= state::FOCUSABLE;
    }
    if n.focused {
        s |= state::FOCUSED;
    }
    if n.checkable {
        s |= state::CHECKABLE;
    }
    if n.checked {
        s |= state::CHECKED;
    }
    if matches!(n.role, role::PAGE_TAB | role::LIST_ITEM) {
        s |= state::SELECTABLE;
        if n.checked {
            s |= state::SELECTED;
        }
    }
    if n.role == role::ENTRY {
        s |= state::EDITABLE;
    }
    if n.role == role::DIALOG {
        s |= state::MODAL;
    }
    s
}

/// The actions a node offers, in the order their numbers are.
fn actions(n: &Node) -> Vec<&'static str> {
    let mut a = Vec::new();
    if n.pressable || n.checkable {
        a.push("click");
    }
    if n.adjustable {
        a.push("increment");
        a.push("decrement");
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = ":1.42";

    fn call(path: &str, iface: &str, member: &str, body: Vec<Value>) -> Message {
        Message { serial: 7, sender: ":1.9".into(), ..Message::call(ME, path, iface, member, body) }
    }

    fn node(key: u64, role: u32, name: &str, parent: Option<usize>) -> Node {
        Node { role, name: name.into(), parent, enabled: true, key, ..Node::default() }
    }

    /// A panel holding a button and a check box, and a slider beside it.
    fn sample() -> Vec<Node> {
        let mut panel = node(10, role::PANEL, "Settings", None);
        panel.children = vec![1, 2];
        panel.bounds = (0.0, 0.0, 200.0, 100.0);
        let mut ok = node(11, role::PUSH_BUTTON, "OK", Some(0));
        ok.pressable = true;
        ok.bounds = (10.0, 10.0, 80.0, 40.0);
        let mut sound = node(12, role::CHECK_BOX, "Sound", Some(0));
        sound.checkable = true;
        sound.bounds = (100.0, 10.0, 80.0, 40.0);
        let mut vol = node(13, role::SLIDER, "Volume", None);
        vol.adjustable = true;
        vol.description = "40 %".into();
        vol.bounds = (0.0, 120.0, 200.0, 30.0);
        vec![panel, ok, sound, vol]
    }

    fn window() -> Window {
        Window { title: "Probe".into(), active: true, size: (200.0, 160.0), origin: Some((300, 200)), scale: 1.0 }
    }

    fn bridge() -> Bridge {
        let mut b = Bridge::new("probe", "rdil", "1.0");
        let embed = b.embed(ME);
        assert_eq!((embed.destination.as_str(), embed.path.as_str(), embed.member.as_str()), (REGISTRY, ROOT, "Embed"));
        assert_eq!(embed.body, vec![reference(ME, ROOT)]);
        b.embedded(&Message { kind: Kind::Return, body: vec![reference(":1.1", ROOT)], ..Message::default() });
        b.publish(sample(), window(), "");
        b
    }

    fn one(b: &mut Bridge, path: &str, iface: &str, member: &str, body: Vec<Value>) -> Value {
        let r = b.handle(&call(path, iface, member, body));
        assert!(!r.is_error(), "{member}: {}", r.error_text());
        assert_eq!((r.reply_serial, r.destination.as_str()), (7, ":1.9"));
        r.body.into_iter().next().unwrap_or(Value::Bool(false))
    }

    fn get(b: &mut Bridge, path: &str, iface: &str, name: &str) -> Value {
        one(b, path, PROPERTIES, "Get", vec![Value::Str(iface.into()), Value::Str(name.into())]).unwrap().clone()
    }

    fn path_in(v: &Value) -> String {
        match v {
            Value::Struct(p) => p.get(1).and_then(Value::str).unwrap_or("").to_string(),
            _ => String::new(),
        }
    }

    fn kids(b: &mut Bridge, path: &str) -> Vec<String> {
        one(b, path, ACCESSIBLE, "GetChildren", vec![]).items().iter().map(path_in).collect()
    }

    fn states(b: &mut Bridge, path: &str) -> u64 {
        let v = one(b, path, ACCESSIBLE, "GetState", vec![]);
        let w: Vec<u64> = v.items().iter().filter_map(Value::uint).collect();
        assert_eq!(w.len(), 2);
        w[0] | (w[1] << 32)
    }

    #[test]
    fn the_tree_is_root_window_nodes() {
        let mut b = bridge();
        // the application alone is asked by the registry and by lists of what runs: nothing
        // reads the tree until something asks past it
        assert!(!b.asked());
        assert_eq!(kids(&mut b, ROOT), vec![WINDOW.to_string()]);
        assert_eq!(get(&mut b, ROOT, ACCESSIBLE, "Name"), Value::Str("probe".into()));
        let items = b.handle(&call(CACHE, "org.a11y.atspi.Cache", "GetItems", vec![]));
        assert_eq!(items.body, vec![Value::Array("((so)(so)(so)iiassusau)".into(), Vec::new())]);
        assert!(!b.asked());
        let top = kids(&mut b, WINDOW);
        assert!(b.asked());
        assert_eq!(top.len(), 2);
        let inner = kids(&mut b, &top[0]);
        assert_eq!(inner.len(), 2);
        // a parent of each, and its place there
        assert_eq!(path_in(&get(&mut b, ROOT, ACCESSIBLE, "Parent")), ROOT); // the desktop's, on :1.1
        assert_eq!(get(&mut b, ROOT, ACCESSIBLE, "Parent"), reference(":1.1", ROOT));
        assert_eq!(get(&mut b, WINDOW, ACCESSIBLE, "Parent"), reference(ME, ROOT));
        assert_eq!(get(&mut b, &top[1], ACCESSIBLE, "Parent"), reference(ME, WINDOW));
        assert_eq!(get(&mut b, &inner[1], ACCESSIBLE, "Parent"), reference(ME, &top[0]));
        assert_eq!(one(&mut b, &inner[1], ACCESSIBLE, "GetIndexInParent", vec![]), Value::I32(1));
        assert_eq!(one(&mut b, &top[1], ACCESSIBLE, "GetIndexInParent", vec![]), Value::I32(1));
        assert_eq!(get(&mut b, &top[0], ACCESSIBLE, "ChildCount"), Value::I32(2));
        assert_eq!(one(&mut b, &top[0], ACCESSIBLE, "GetChildAtIndex", vec![Value::I32(0)]), reference(ME, &inner[0]));
        assert_eq!(one(&mut b, &top[0], ACCESSIBLE, "GetChildAtIndex", vec![Value::I32(9)]), reference("", NULL));
        assert_eq!(one(&mut b, &top[0], ACCESSIBLE, "GetApplication", vec![]), reference(ME, ROOT));
    }

    #[test]
    fn names_roles_and_states() {
        let mut b = bridge();
        let top = kids(&mut b, WINDOW);
        let inner = kids(&mut b, &top[0]);
        assert_eq!(get(&mut b, ROOT, ACCESSIBLE, "Name"), Value::Str("probe".into()));
        assert_eq!(get(&mut b, WINDOW, ACCESSIBLE, "Name"), Value::Str("Probe".into()));
        assert_eq!(get(&mut b, &inner[0], ACCESSIBLE, "Name"), Value::Str("OK".into()));
        assert_eq!(get(&mut b, &top[1], ACCESSIBLE, "Description"), Value::Str("40 %".into()));
        assert_eq!(one(&mut b, ROOT, ACCESSIBLE, "GetRole", vec![]), Value::U32(role::APPLICATION));
        assert_eq!(one(&mut b, WINDOW, ACCESSIBLE, "GetRole", vec![]), Value::U32(role::FRAME));
        assert_eq!(one(&mut b, &inner[0], ACCESSIBLE, "GetRoleName", vec![]), Value::Str("push button".into()));
        assert_eq!(states(&mut b, WINDOW) & state::ACTIVE, state::ACTIVE);
        let ok = states(&mut b, &inner[0]);
        assert_eq!(ok, state::VISIBLE | state::SHOWING | state::ENABLED | state::SENSITIVE | state::FOCUSABLE);
        let sound = states(&mut b, &inner[1]);
        assert_eq!(sound & (state::CHECKABLE | state::CHECKED), state::CHECKABLE);
        // the interfaces say what may be asked
        let ifaces = |b: &mut Bridge, p: &str| one(b, p, ACCESSIBLE, "GetInterfaces", vec![]).items().iter().filter_map(Value::str).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(ifaces(&mut b, ROOT), vec![ACCESSIBLE, APPLICATION]);
        assert_eq!(ifaces(&mut b, &top[0]), vec![ACCESSIBLE, COMPONENT]);
        assert_eq!(ifaces(&mut b, &inner[0]), vec![ACCESSIBLE, COMPONENT, ACTION]);
        // everything of an interface at once
        let all = one(&mut b, &inner[0], PROPERTIES, "GetAll", vec![Value::Str(ACCESSIBLE.into())]);
        assert_eq!(all.get("Name").map(Value::unwrap), Some(&Value::Str("OK".into())));
        assert_eq!(all.items().len(), 7);
        assert_eq!(get(&mut b, ROOT, APPLICATION, "ToolkitName"), Value::Str("rdil".into()));
    }

    #[test]
    fn the_registry_numbers_the_application() {
        let mut b = bridge();
        assert_eq!(get(&mut b, ROOT, APPLICATION, "Id"), Value::I32(-1));
        let set = vec![Value::Str(APPLICATION.into()), Value::Str("Id".into()), Value::variant(Value::I32(5))];
        assert!(!b.handle(&call(ROOT, PROPERTIES, "Set", set)).is_error());
        assert_eq!(get(&mut b, ROOT, APPLICATION, "Id"), Value::I32(5));
        let name = vec![Value::Str(ACCESSIBLE.into()), Value::Str("Name".into()), Value::variant(Value::Str("x".into()))];
        assert!(b.handle(&call(ROOT, PROPERTIES, "Set", name)).is_error());
    }

    #[test]
    fn places_and_points() {
        let mut b = bridge();
        let top = kids(&mut b, WINDOW);
        let inner = kids(&mut b, &top[0]);
        let ext = |b: &mut Bridge, p: &str, coord: u32| one(b, p, COMPONENT, "GetExtents", vec![Value::U32(coord)]).items().iter().filter_map(Value::sint).collect::<Vec<_>>();
        assert_eq!(ext(&mut b, &inner[1], 1), vec![100, 10, 80, 40]); // the window's
        assert_eq!(ext(&mut b, &inner[1], 0), vec![400, 210, 80, 40]); // the screen's
        assert_eq!(ext(&mut b, &top[1], 2), vec![0, 120, 200, 30]); // its parent's: the window
        assert_eq!(ext(&mut b, WINDOW, 0), vec![300, 200, 200, 160]);
        let r = b.handle(&call(&inner[1], COMPONENT, "GetPosition", vec![Value::U32(1)]));
        assert_eq!(r.body, vec![Value::I32(100), Value::I32(10)]);
        // the deepest node under a point; the window where there is none; nothing outside
        let at = |b: &mut Bridge, x: i32, y: i32| path_in(&one(b, WINDOW, COMPONENT, "GetAccessibleAtPoint", vec![Value::I32(x), Value::I32(y), Value::U32(1)]));
        assert_eq!(at(&mut b, 20, 20), inner[0]);
        assert_eq!(at(&mut b, 95, 60), top[0]);
        assert_eq!(at(&mut b, 100, 110), WINDOW);
        assert_eq!(at(&mut b, 500, 500), NULL);
        assert_eq!(one(&mut b, &inner[0], COMPONENT, "Contains", vec![Value::I32(320), Value::I32(220), Value::U32(0)]), Value::Bool(true));
    }

    #[test]
    fn a_scaled_window_answers_in_its_units() {
        let mut b = bridge();
        b.publish(sample(), Window { scale: 2.0, origin: None, ..window() }, "");
        let top = kids(&mut b, WINDOW);
        let v: Vec<i64> = one(&mut b, &top[1], COMPONENT, "GetExtents", vec![Value::U32(0)]).items().iter().filter_map(Value::sint).collect();
        assert_eq!(v, vec![0, 60, 100, 15]);
        assert_eq!(path_in(&one(&mut b, WINDOW, COMPONENT, "GetAccessibleAtPoint", vec![Value::I32(10), Value::I32(65), Value::U32(1)])), top[1]);
    }

    #[test]
    fn actions_come_back_to_the_host() {
        let mut b = bridge();
        let top = kids(&mut b, WINDOW);
        let inner = kids(&mut b, &top[0]);
        assert_eq!(get(&mut b, &inner[0], ACTION, "NActions"), Value::I32(1));
        assert_eq!(one(&mut b, &inner[0], ACTION, "GetName", vec![Value::I32(0)]), Value::Str("click".into()));
        assert_eq!(one(&mut b, &inner[0], ACTION, "DoAction", vec![Value::I32(0)]), Value::Bool(true));
        assert_eq!(one(&mut b, &inner[0], ACTION, "DoAction", vec![Value::I32(3)]), Value::Bool(false));
        assert_eq!(one(&mut b, &top[1], ACTION, "DoAction", vec![Value::I32(1)]), Value::Bool(true)); // decrement
        assert_eq!(one(&mut b, &inner[1], COMPONENT, "GrabFocus", vec![]), Value::Bool(true));
        assert_eq!(b.take_acts(), vec![Act::Press { x: 50.0, y: 30.0 }, Act::Adjust { key: 13, dir: -1 }, Act::Focus { key: 12 }]);
        assert!(b.take_acts().is_empty());
        // the panel takes no press, so it has no Action interface at all
        assert!(b.handle(&call(&top[0], ACTION, "DoAction", vec![Value::I32(0)])).is_error());
    }

    #[test]
    fn what_is_not_there_is_an_error() {
        let mut b = bridge();
        let r = b.handle(&call("/org/a11y/atspi/accessible/999", ACCESSIBLE, "GetRole", vec![]));
        assert_eq!(r.error_name, "org.freedesktop.DBus.Error.UnknownObject");
        assert_eq!(b.handle(&call(ROOT, ACCESSIBLE, "Fly", vec![])).error_name, "org.freedesktop.DBus.Error.UnknownMethod");
        assert!(b.handle(&call(ROOT, COMPONENT, "GetExtents", vec![Value::U32(0)])).is_error());
        assert!(b.handle(&call(WINDOW, PROPERTIES, "Get", vec![Value::Str(ACCESSIBLE.into()), Value::Str("Nope".into())])).is_error());
        // a call with arguments of the wrong kind answers, and does not panic
        assert!(!b.handle(&call(WINDOW, ACCESSIBLE, "GetChildAtIndex", vec![Value::Str("x".into())])).is_error());
        assert!(!b.handle(&call(WINDOW, COMPONENT, "GetAccessibleAtPoint", vec![])).is_error());
        // no interface named: found by the member
        assert!(!b.handle(&call(WINDOW, "", "GetRole", vec![])).is_error());
    }

    fn events(msgs: &[Message]) -> Vec<(String, String, String, i32)> {
        msgs.iter()
            .map(|m| {
                assert_eq!(m.kind, Kind::Signal);
                assert_eq!(m.body.len(), 5);
                (m.path.clone(), m.member.clone(), m.body[0].str().unwrap_or("").to_string(), m.body[1].sint().unwrap_or(0) as i32)
            })
            .collect()
    }

    #[test]
    fn a_frame_that_changes_nothing_says_nothing() {
        let mut b = bridge();
        assert!(b.publish(sample(), window(), "").is_empty());
    }

    #[test]
    fn what_changed_is_said() {
        let mut b = bridge();
        let top = kids(&mut b, WINDOW);
        let inner = kids(&mut b, &top[0]);
        let mut next = sample();
        next[1].focused = true;
        next[2].checked = true;
        next[3].description = "50 %".into();
        next[0].name = "Preferences".into();
        let ev = events(&b.publish(next.clone(), window(), ""));
        assert_eq!(
            ev,
            vec![
                (top[0].clone(), "PropertyChange".into(), "accessible-name".into(), 0),
                (inner[1].clone(), "StateChanged".into(), "checked".into(), 1),
                (top[1].clone(), "PropertyChange".into(), "accessible-description".into(), 0),
                (inner[0].clone(), "StateChanged".into(), "focused".into(), 1),
            ]
        );
        assert_eq!(states(&mut b, &inner[0]) & state::FOCUSED, state::FOCUSED);
        // focus moves: lost is said before won
        next[1].focused = false;
        next[2].focused = true;
        let ev = events(&b.publish(next, window(), ""));
        assert_eq!(ev, vec![(inner[0].clone(), "StateChanged".into(), "focused".into(), 0), (inner[1].clone(), "StateChanged".into(), "focused".into(), 1)]);
    }

    #[test]
    fn children_come_and_go_and_keep_their_paths() {
        let mut b = bridge();
        let top = kids(&mut b, WINDOW);
        let inner = kids(&mut b, &top[0]);
        // the slider goes, a link comes first, the panel loses its button
        let mut link = node(20, role::LINK, "Help", None);
        link.pressable = true;
        let mut panel = sample().remove(0);
        panel.parent = None;
        panel.children = vec![2];
        let mut sound = sample().remove(2);
        sound.parent = Some(1);
        let ev = events(&b.publish(vec![link, panel, sound], window(), ""));
        let now = kids(&mut b, WINDOW);
        assert_eq!(now.len(), 2);
        assert_eq!(now[1], top[0]); // the panel is who it was
        assert_eq!(kids(&mut b, &top[0]), vec![inner[1].clone()]); // and so is the check box
        assert!(!top.contains(&now[0]) && !inner.contains(&now[0])); // the link is new
        assert_eq!(
            ev,
            vec![
                (WINDOW.to_string(), "ChildrenChanged".into(), "remove".into(), 1),
                (WINDOW.to_string(), "ChildrenChanged".into(), "add".into(), 0),
                (top[0].clone(), "ChildrenChanged".into(), "remove".into(), 0),
            ]
        );
        // what went answers as gone
        assert!(b.handle(&call(&inner[0], ACCESSIBLE, "GetRole", vec![])).is_error());
    }

    #[test]
    fn the_window_and_announcements() {
        let mut b = bridge();
        let ev = events(&b.publish(sample(), Window { active: false, title: "Other".into(), ..window() }, "Saved"));
        assert_eq!(
            ev,
            vec![
                (WINDOW.to_string(), "PropertyChange".into(), "accessible-name".into(), 0),
                (WINDOW.to_string(), "Deactivate".into(), String::new(), 0),
                (WINDOW.to_string(), "StateChanged".into(), "active".into(), 0),
                (WINDOW.to_string(), "Announcement".into(), String::new(), 2),
            ]
        );
        assert_eq!(states(&mut b, WINDOW) & state::ACTIVE, 0);
    }

    #[test]
    fn every_reply_and_event_can_be_put_on_the_wire() {
        let mut b = bridge();
        let top = kids(&mut b, WINDOW);
        let mut msgs = vec![b.embed(ME)];
        for (iface, member, body) in [
            (ACCESSIBLE, "GetChildren", vec![]),
            (ACCESSIBLE, "GetState", vec![]),
            (ACCESSIBLE, "GetRelationSet", vec![]),
            (ACCESSIBLE, "GetAttributes", vec![]),
            (ACCESSIBLE, "GetInterfaces", vec![]),
            (COMPONENT, "GetExtents", vec![Value::U32(0)]),
            (COMPONENT, "GetPosition", vec![Value::U32(0)]),
            (COMPONENT, "GetMDIZOrder", vec![]),
            (COMPONENT, "GetAlpha", vec![]),
            (ACTION, "GetActions", vec![]),
            (PROPERTIES, "GetAll", vec![Value::Str(ACCESSIBLE.into())]),
            (ACCESSIBLE, "Nope", vec![]),
        ] {
            msgs.push(b.handle(&call(&top[1], iface, member, body)));
        }
        msgs.push(b.handle(&call(CACHE, "org.a11y.atspi.Cache", "GetItems", vec![])));
        let mut next = sample();
        next.remove(3);
        next[1].focused = true;
        msgs.extend(b.publish(next, Window { active: false, ..window() }, "Saved"));
        for mut m in msgs {
            m.serial = 1;
            let bytes = crate::encode(&m).unwrap_or_else(|| panic!("{}.{} does not encode", m.interface, m.member));
            let (back, used) = crate::decode(&bytes).ok().flatten().unwrap_or_else(|| panic!("{} does not decode", m.member));
            assert_eq!(used, bytes.len());
            assert_eq!(back.body, m.body, "{}", m.member);
        }
    }
}
