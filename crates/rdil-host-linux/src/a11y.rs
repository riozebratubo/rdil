//! Orca for the main window (ACCESSIBILITY; DIL's dil_a11y_atspi.cpp): rdil-ui's
//! accessibility tree as AT-SPI2 objects on the desktop's accessibility bus, which is what
//! Orca, Accerciser and dogtail read. `rdil_dbus::atspi` holds the objects; this is the
//! connection and the host's side: after each frame, once something reads the tree, it is
//! rebuilt and published with what changed, and the presses a client asked for come back as
//! taps, its increments as the slider's own keys.
//!
//! Nothing is walked until something reads: the desktop says a screen reader runs
//! (org.a11y.Status), or a client has asked one of our objects anything. With no
//! accessibility bus (a bare window manager, a container without one) there is no bridge,
//! and one line in the log.

use rdil_dbus::atspi::{self, Act, Bridge, Node, Window, role};
use rdil_dbus::{Connection, Kind, Message, Value};
use rdil_ui::a11y::{A11yTree, Role};
use rdil_ui::{Ctx, Cx, ItemId};
use std::collections::HashMap;
use std::os::fd::RawFd;

/// The role Orca is told (DIL's atspi_role).
pub fn atspi_role(r: Role) -> u32 {
    match r {
        Role::Button => role::PUSH_BUTTON,
        Role::CheckBox => role::CHECK_BOX,
        Role::RadioButton => role::RADIO_BUTTON,
        Role::Switch => role::TOGGLE_BUTTON,
        Role::StaticText => role::LABEL,
        Role::EditableText => role::ENTRY,
        Role::Image => role::IMAGE,
        Role::Slider => role::SLIDER,
        Role::ProgressBar => role::PROGRESS_BAR,
        Role::ComboBox => role::COMBO_BOX,
        Role::Link => role::LINK,
        Role::Header => role::HEADING,
        Role::ListItem => role::LIST_ITEM,
        Role::AlertMessage => role::NOTIFICATION,
        Role::PageTab => role::PAGE_TAB,
        Role::MenuItem => role::MENU_ITEM,
        Role::Dialog => role::DIALOG,
        Role::List => role::LIST,
        Role::None => role::PANEL,
    }
}

fn item_key(it: ItemId) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&it, &mut s);
    std::hash::Hasher::finish(&s)
}

/// The main window's tree as the accessibility bus last had it.
pub struct Ax {
    conn: Option<Connection>,
    bridge: Bridge,
    tree: A11yTree,
    items: HashMap<u64, ItemId>,
    /// the desktop said something reads (a screen reader was running as the app started)
    enabled: bool,
    window: Window,
    published: bool,
}

/// One property of the session bus's org.a11y.Status.
fn status(session: &mut Connection, name: &str) -> bool {
    let get = Message::call(atspi::BUS_NAME, atspi::BUS_PATH, "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(atspi::STATUS.into()), Value::Str(name.into())]);
    session.call(get, 1000).ok().filter(|r| !r.is_error()).and_then(|r| r.body.first().and_then(Value::bool)).unwrap_or(false)
}

impl Ax {
    /// Finds the accessibility bus through the session bus, connects to it and makes the
    /// application a child of the desktop. Without one: a bridge that does nothing.
    pub fn connect(app_name: &str) -> Ax {
        let mut ax = Ax {
            conn: None,
            bridge: Bridge::new(app_name, "rdil", env!("CARGO_PKG_VERSION")),
            tree: A11yTree::default(),
            items: HashMap::new(),
            enabled: false,
            window: Window::default(),
            published: false,
        };
        let found = (|| -> Result<(Connection, bool), String> {
            let mut session = Connection::session()?;
            let reply = session.call(Message::call(atspi::BUS_NAME, atspi::BUS_PATH, atspi::BUS_NAME, "GetAddress", Vec::new()), 2000)?;
            if reply.is_error() {
                return Err(reply.error_text());
            }
            let address = reply.body.first().and_then(Value::str).unwrap_or("").to_string();
            let enabled = status(&mut session, "ScreenReaderEnabled") || status(&mut session, "IsEnabled");
            Ok((Connection::open(&address)?, enabled))
        })();
        match found {
            Ok((mut conn, enabled)) => {
                let embed = ax.bridge.embed(&conn.unique_name().to_string());
                match conn.call(embed, 2000) {
                    Ok(r) => ax.bridge.embedded(&r),
                    Err(e) => rdil_core::log::info("rdil", &format!("accessibility: the registry did not answer ({e})")),
                }
                ax.enabled = enabled;
                ax.conn = Some(conn);
            }
            Err(e) => rdil_core::log::info("rdil", &format!("accessibility: no accessibility bus ({e}); screen readers will not see this app")),
        }
        ax
    }

    /// The accessibility bus's socket, for the loop's poll.
    pub fn fd(&self) -> Option<RawFd> {
        self.conn.as_ref().filter(|c| c.connected()).map(Connection::fd)
    }

    /// Whether something reads the tree.
    fn wanted(&self) -> bool {
        self.conn.is_some() && (self.enabled || self.bridge.asked())
    }

    /// Answers what clients asked since the last call. True when a frame is wanted: the
    /// first client has just asked (the tree is published from the next frame on), or one
    /// asked the app to do something.
    pub fn dispatch(&mut self) -> bool {
        let Some(conn) = self.conn.as_mut() else { return false };
        let was = self.bridge.asked();
        let mut acted = false;
        for m in conn.dispatch() {
            if m.kind != Kind::Call {
                continue;
            }
            let reply = self.bridge.handle(&m);
            acted |= matches!(m.member.as_str(), "DoAction" | "GrabFocus");
            if m.flags & rdil_dbus::NO_REPLY_EXPECTED == 0 {
                conn.send(reply);
            }
        }
        if !conn.connected() {
            rdil_core::log::info("rdil", "accessibility: the accessibility bus went away");
            self.conn = None;
            return false;
        }
        acted || (!was && self.bridge.asked())
    }

    /// After a frame of the main window whose content is `root`. Answers the taps a client
    /// asked for (window px), to be pressed in the next frame.
    pub fn frame(&mut self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent, c: &Ctx, root: ItemId, window: Window) -> Vec<(f32, f32)> {
        let asked = self.wanted();
        if asked != cx.tree.names_wanted() {
            cx.tree.set_names_wanted(asked);
            if asked {
                cx.tree.want_next_frame();
            }
        }
        if !asked {
            return Vec::new();
        }
        let layers = rdil_ui::popup::overlay::a11y_layers(cx, root);
        let mut taps = Vec::new();
        for act in self.bridge.take_acts() {
            match act {
                Act::Press { x, y } => taps.push((x, y)),
                // a client's increments and decrements: the slider's own keys
                Act::Adjust { key, dir } => {
                    if let Some(&item) = self.items.get(&key) {
                        screen.dispatch_with(cx, c, &mut |cx, d| {
                            rdil_ui::a11y::adjust_item(cx, d, c, root, &layers, item, dir);
                        });
                    }
                }
                Act::Focus { key } => {
                    if let Some(&item) = self.items.get(&key) {
                        cx.tree.force_active_focus(item);
                    }
                }
            }
            cx.tree.want_next_frame();
        }
        let (changed, change) = self.tree.rebuild(&mut cx.tree, root, &layers);
        if self.published && !changed && window == self.window && change.announce.is_empty() && change.focus.is_none() {
            return taps;
        }
        let nodes = &self.tree.nodes;
        let mut focus = nodes.iter().rposition(|n| n.focused);
        // a pane that opened takes the screen reader's focus unless the keyboard's is in
        // it; one that closed hands it back to its opener
        if let Some(cf) = change.focus
            && (change.closed || focus.is_none_or(|f| nodes[f].layer != nodes[cf].layer))
        {
            focus = Some(cf);
        }
        let fresh: Vec<Node> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| Node {
                role: atspi_role(n.role),
                name: n.name.clone(),
                description: n.description.clone(),
                parent: n.parent,
                children: n.children.clone(),
                checkable: n.checkable,
                checked: n.checked,
                enabled: n.enabled,
                focused: focus == Some(i),
                pressable: n.clickable || n.checkable,
                adjustable: n.adjustable,
                bounds: (n.bounds.x, n.bounds.y, n.bounds.w, n.bounds.h),
                key: item_key(n.item),
            })
            .collect();
        self.items = nodes.iter().map(|n| (item_key(n.item), n.item)).collect();
        self.window = window.clone();
        self.published = true;
        let events = self.bridge.publish(fresh, window, &change.announce);
        if let Some(conn) = self.conn.as_mut() {
            for e in events {
                conn.send(e);
            }
        }
        taps
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn roles() {
        use rdil_dbus::atspi::role;
        use rdil_ui::a11y::Role;
        assert_eq!(super::atspi_role(Role::Button), role::PUSH_BUTTON);
        assert_eq!(super::atspi_role(Role::EditableText), role::ENTRY);
        assert_eq!(super::atspi_role(Role::None), role::PANEL);
    }
}
