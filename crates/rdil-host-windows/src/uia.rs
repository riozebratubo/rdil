//! UI Automation for the host's windows (DIL's dil_win32_uia.cpp, its host side): the
//! frame thread turns rdil-ui's accessibility tree into what the providers serve
//! (rdil_sys::uia) after each build, keeps each item's element id while it stays, and
//! hands the taps clients asked for back as the window's input.
//!
//! Patterns, as far as the tree carries data: Invoke for anything clickable, Toggle for
//! check boxes and switches, SelectionItem for radio buttons, Value for what shows a value
//! (a slider, a progress bar, a text field, a combo box), ExpandCollapse for a combo box.

use rdil_sys::uia::{self as u, Node};
use rdil_sys::win::Hwnd;
use rdil_ui::a11y::{A11yTree, Layer, Role};
use rdil_ui::{Cx, ItemId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// One window UIA describes, and the frame thread's own copies for it.
struct Window {
    hwnd: Hwnd,
    win: Arc<u::Win>,
    work: A11yTree,
    id_of: HashMap<ItemId, i32>,
    next_id: i32,
    last_focus: i32,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Window>> = const { RefCell::new(Vec::new()) };
}

/// A window UIA describes; again to retitle it.
pub fn attach(h: Hwnd, title: &str) {
    WINDOWS.with(|ws| {
        let mut ws = ws.borrow_mut();
        if let Some(w) = ws.iter().find(|w| w.hwnd == h) {
            w.win.set_title(title);
            return;
        }
        ws.push(Window { hwnd: h, win: u::Win::new(h, title), work: A11yTree::default(), id_of: HashMap::new(), next_id: 1, last_focus: -1 });
    });
}

/// The window is going.
pub fn detach(h: Hwnd) {
    let w = WINDOWS.with(|ws| {
        let mut ws = ws.borrow_mut();
        ws.iter().position(|w| w.hwnd == h).map(|i| ws.remove(i))
    });
    if let Some(w) = w {
        w.win.detach();
    }
}

/// WM_GETOBJECT: Some(result) when it was asked for the window's root.
pub fn on_getobject(h: Hwnd, wp: usize, lp: isize) -> Option<isize> {
    let win = WINDOWS.with(|ws| ws.borrow().iter().find(|w| w.hwnd == h).map(|w| w.win.clone()))?;
    win.on_getobject(wp, lp)
}

/// Whether any client has asked for any window's tree.
pub fn active() -> bool {
    WINDOWS.with(|ws| ws.borrow().iter().any(|w| w.win.asked()))
}

/// The taps clients asked of a window, client px.
pub fn take_taps(h: Hwnd) -> Vec<(f32, f32)> {
    WINDOWS.with(|ws| ws.borrow().iter().find(|w| w.hwnd == h).map(|w| w.win.take_taps()).unwrap_or_default())
}

/// The sliders a client moved to, to be given the keyboard.
pub fn take_focus_items(h: Hwnd) -> Vec<ItemId> {
    let ids = WINDOWS.with(|ws| ws.borrow().iter().find(|w| w.hwnd == h).map(|w| w.win.take_focus_items()).unwrap_or_default());
    let known: Vec<ItemId> = WINDOWS.with(|ws| ws.borrow().iter().find(|w| w.hwnd == h).map(|w| w.work.nodes.iter().map(|n| n.item).collect()).unwrap_or_default());
    ids.into_iter().filter_map(|i| known.iter().copied().find(|k| item_key(*k) == i)).collect()
}

pub fn node_count(h: Hwnd) -> usize {
    WINDOWS.with(|ws| ws.borrow().iter().find(|w| w.hwnd == h).map_or(0, |w| w.win.node_count()))
}

fn item_key(it: ItemId) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&it, &mut s);
    std::hash::Hasher::finish(&s)
}

fn control_type(r: Role) -> i32 {
    match r {
        Role::Button => u::CT_BUTTON,
        Role::CheckBox => u::CT_CHECKBOX,
        Role::RadioButton => u::CT_RADIOBUTTON,
        Role::Switch => u::CT_BUTTON, // toggled, as Windows' own switch is
        Role::StaticText => u::CT_TEXT,
        Role::EditableText => u::CT_EDIT,
        Role::Image => u::CT_IMAGE,
        Role::Slider => u::CT_SLIDER,
        Role::ProgressBar => u::CT_PROGRESSBAR,
        Role::ComboBox => u::CT_COMBOBOX,
        Role::Link => u::CT_HYPERLINK,
        Role::Header => u::CT_HEADER,
        Role::ListItem => u::CT_LISTITEM,
        Role::AlertMessage => u::CT_TEXT,
        Role::PageTab => u::CT_TABITEM,
        Role::MenuItem => u::CT_MENUITEM,
        Role::Dialog => u::CT_PANE, // a pane named by the dialog's title
        Role::List => u::CT_LIST,
        Role::None => u::CT_GROUP,
    }
}

/// The roles whose state is a value, read out by the Value pattern.
fn has_value(r: Role) -> bool {
    matches!(r, Role::Slider | Role::ProgressBar | Role::EditableText | Role::ComboBox)
}

/// Once a frame, after the window's tree is built: cheap until a client has asked for that
/// window, and then the snapshot is rebuilt, published when it changed, and the events
/// raised. `root` is what the window shows.
pub fn update(cx: &mut Cx, h: Hwnd, root: ItemId) {
    let asked = WINDOWS.with(|ws| ws.borrow().iter().any(|w| w.hwnd == h && w.win.asked()));
    if !asked {
        return;
    }
    let layers: Vec<Layer> = rdil_ui::popup::overlay::a11y_layers(cx, root);
    WINDOWS.with(|ws| {
        let mut ws = ws.borrow_mut();
        let Some(w) = ws.iter_mut().find(|w| w.hwnd == h) else { return };
        let same_before: Vec<ItemId> = w.work.nodes.iter().map(|n| n.item).collect();
        let (changed, change) = w.work.rebuild(&mut cx.tree, root, &layers);
        let nodes = &w.work.nodes;
        let mut focus = nodes.iter().rposition(|n| n.focused).map_or(-1, |i| i as i32);
        // a pane that opened takes focus unless the keyboard's is in it already; one that
        // closed gives it back to its opener
        if let Some(cf) = change.focus
            && (change.closed || focus < 0 || nodes[focus as usize].layer != nodes[cf].layer)
        {
            focus = cf as i32;
        }
        let same_items = same_before.len() == nodes.len() && same_before.iter().zip(nodes).all(|(a, b)| *a == b.item);
        if !changed && same_items && focus == w.last_focus {
            return;
        }
        // each item keeps its element id while it stays in the tree
        let mut id_of = HashMap::with_capacity(nodes.len());
        let mut ids = Vec::with_capacity(nodes.len());
        for n in nodes {
            let id = match w.id_of.get(&n.item) {
                Some(&id) => id,
                None => {
                    w.next_id += 1;
                    w.next_id - 1
                }
            };
            ids.push(id);
            id_of.insert(n.item, id);
        }
        w.id_of = id_of;
        // a combo box is open while a layer it opened is in the tree
        let expanded = |item: ItemId| layers.iter().any(|l| l.opener == Some(item));
        let fresh: Vec<Node> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let combo = n.role == Role::ComboBox;
                let toggle = n.checkable && matches!(n.role, Role::CheckBox | Role::Switch);
                let radio = n.role == Role::RadioButton;
                // a combo box with no label is called by its value: the name is the value
                let unlabelled = combo && n.description.is_empty();
                let value = if unlabelled { n.name.clone() } else { n.description.clone() };
                // what UIA names it: the name, or the description -- except where either
                // is the value
                let name = if unlabelled {
                    String::new()
                } else if n.name.is_empty() && !has_value(n.role) {
                    n.description.clone()
                } else {
                    n.name.clone()
                };
                Node {
                    parent: n.parent.map_or(-1, |p| p as i32),
                    children: n.children.iter().map(|&c| c as i32).collect(),
                    control_type: control_type(n.role),
                    localized_type: n.role.name().to_string(),
                    help: if !n.description.is_empty() && !has_value(n.role) { n.description.clone() } else { String::new() },
                    name,
                    value: has_value(n.role).then_some(value),
                    read_only: n.role != Role::EditableText || !n.enabled,
                    toggle: toggle.then_some(n.checked),
                    radio: radio.then_some(n.checked),
                    combo: combo.then(|| expanded(n.item)),
                    invoke: n.clickable && !toggle && !radio && !combo,
                    enabled: n.enabled,
                    focusable: n.clickable || n.adjustable || n.role == Role::EditableText,
                    focused: i as i32 == focus,
                    adjustable: n.adjustable,
                    x: n.bounds.x,
                    y: n.bounds.y,
                    w: n.bounds.w,
                    h: n.bounds.h,
                    item: item_key(n.item),
                }
            })
            .collect();
        let last = w.last_focus;
        w.win.publish(fresh, ids, focus, last, &change.announce);
        w.last_focus = focus;
    });
}
