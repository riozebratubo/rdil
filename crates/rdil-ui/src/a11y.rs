//! The accessibility tree (dil_a11y.cpp): `Accessible.*` attached properties, walked into a
//! flat list a platform bridge can hand to TalkBack, Narrator or an inspector, without
//! knowing a single DIL type.
//!
//! Only an item that writes `Accessible.*` has an [`Accessible`] at all: they are kept
//! beside the tree, by item. The switch a host has is [`Tree::set_names_wanted`].
//!
//! Hosts (R9): keep an [`A11yTree`], call [`A11yTree::rebuild`] after a frame, hand the
//! nodes on when it answers true, and call [`adjust_item`] for a screen reader's adjust.
//! The open overlay layers come in as [`Layer`]s from whoever owns the overlays.
//!
//! DIL keeps what the last tree's layers were in a map keyed by the caller's vector, and
//! the names switch in process statics; here the first is in [`A11yTree`] and the second in
//! the [`Tree`].

use crate::Cx;
use crate::input::Dispatch;
use crate::item::{ItemId, Tree};
use crate::values::{Ctx, Rect, Vec2};
use rdil_core::keys;
use rdil_text::i18n;

/// `Accessible.role`'s values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    None,
    Button,
    CheckBox,
    RadioButton,
    Switch,
    StaticText,
    EditableText,
    Image,
    Slider,
    ProgressBar,
    ComboBox,
    Link,
    Header,
    ListItem,
    /// a message the app puts up on its own: said when it appears or its text changes
    AlertMessage,
    /// one of a set of tabs or destinations (a TabButton, a NavigationItem); added at
    /// the end with the three after it, so the numbers a host reads still mean what
    /// they did (controls review 2026-12-25c: tabs and menu rows read as plain
    /// buttons, and a dialog was not said to be one)
    PageTab,
    /// a row of a menu
    MenuItem,
    /// a dialog: its name is its title
    Dialog,
    /// a list of things one of which is current (a CodeView's lines)
    List,
}

impl Role {
    /// The role's own name, as `Accessible.<Role>` spells it in a .dil.
    pub fn name(self) -> &'static str {
        match self {
            Role::None => "None",
            Role::Button => "Button",
            Role::CheckBox => "CheckBox",
            Role::RadioButton => "RadioButton",
            Role::Switch => "Switch",
            Role::StaticText => "StaticText",
            Role::EditableText => "EditableText",
            Role::Image => "Image",
            Role::Slider => "Slider",
            Role::ProgressBar => "ProgressBar",
            Role::ComboBox => "ComboBox",
            Role::Link => "Link",
            Role::Header => "Header",
            Role::ListItem => "ListItem",
            Role::AlertMessage => "AlertMessage",
            Role::PageTab => "PageTab",
            Role::MenuItem => "MenuItem",
            Role::Dialog => "Dialog",
            Role::List => "List",
        }
    }

    /// The Android class name TalkBack expects for a role.
    pub fn android_class_name(self) -> &'static str {
        match self {
            // (Android has no class for a tab or a menu's row: a button is what its own are)
            Role::Button | Role::PageTab | Role::MenuItem => "android.widget.Button",
            Role::Dialog => "android.app.Dialog",
            Role::List => "android.widget.ListView",
            Role::CheckBox => "android.widget.CheckBox",
            Role::RadioButton => "android.widget.RadioButton",
            Role::Switch => "android.widget.Switch",
            Role::EditableText => "android.widget.EditText",
            Role::Image => "android.widget.ImageView",
            Role::Slider => "android.widget.SeekBar",
            Role::ProgressBar => "android.widget.ProgressBar",
            Role::ComboBox => "android.widget.Spinner",
            Role::StaticText | Role::Link | Role::Header | Role::ListItem | Role::AlertMessage => "android.widget.TextView",
            Role::None => "android.view.View",
        }
    }

    fn actionable(self) -> bool {
        matches!(self, Role::Button | Role::CheckBox | Role::RadioButton | Role::Switch | Role::ComboBox | Role::Link | Role::PageTab | Role::MenuItem)
    }
}

/// What an element with `Accessible.*` on it carries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Accessible {
    pub role: Role,
    pub name: String,
    pub description: String,
    pub checkable: bool,
    pub checked: bool,
    /// removes this item, and everything under it, from the tree
    pub ignored: bool,
}

/// One node of the flattened tree, parents before children.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// index into the same list, or None for a root
    pub parent: Option<usize>,
    pub role: Role,
    pub name: String,
    pub description: String,
    pub checkable: bool,
    pub checked: bool,
    pub enabled: bool,
    /// it takes a tap
    pub clickable: bool,
    /// a Slider: a screen reader's adjust steps it, through the keys it already takes
    pub adjustable: bool,
    /// keys reach it
    pub focused: bool,
    /// screen pixels
    pub bounds: Rect,
    pub children: Vec<usize>,
    /// where it came from
    pub item: ItemId,
    /// for a node in an overlay layer, the layer
    pub layer: Option<u64>,
}

/// An open overlay layer (a Popup, Menu, Drawer, ToolTip, a combo box's list), as a screen
/// reader is shown it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    /// names the layer from one rebuild to the next
    pub layer: u64,
    /// the tree it holds
    pub tree: ItemId,
    /// nothing under it can be reached while it is up
    pub modal: bool,
    /// what to add to its items' frames to put them in the opener's window
    pub shift: Vec2,
    /// the control it came from
    pub opener: Option<ItemId>,
}

/// What changed from one rebuild to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub opened: bool,
    pub closed: bool,
    /// where accessibility focus belongs now; None: leave it where it is
    pub focus: Option<usize>,
    pub pane: String,
    /// what to say now without moving the focus
    pub announce: String,
    /// nothing but where nodes are changed, by a whole pixel or more
    pub moved: bool,
}

/// The tree's side of accessibility.
#[derive(Debug)]
pub(crate) struct A11yState {
    attached: crate::side::ByItem<Accessible>,
    names_wanted: bool,
    names_generation: u32,
    announcement: String,
}

impl Default for A11yState {
    fn default() -> A11yState {
        A11yState { attached: Default::default(), names_wanted: true, names_generation: 0, announcement: String::new() }
    }
}

impl Tree {
    /// The element's `Accessible.*`, made the first time one is written.
    pub fn accessible_mut(&mut self, id: ItemId) -> Option<&mut Accessible> {
        self.get(id)?;
        Some(self.a11y.attached.or_insert_with(id, Accessible::default))
    }

    /// ...as generated code writes it (`Accessible.role: ...`): made when first written,
    /// as the element's Layout.* and Drag.* are.
    pub fn acc(&mut self, id: ItemId) -> &mut Accessible {
        self.a11y.attached.or_insert_with(id, Accessible::default)
    }

    pub fn accessible(&self, id: ItemId) -> Option<&Accessible> {
        self.a11y.attached.get(&id)
    }

    pub(crate) fn a11y_forget(&mut self, id: ItemId) {
        self.a11y.attached.remove(&id);
    }

    /// Whether anything reads what `Accessible.name` and `description` say: true unless the
    /// host says no screen reader is running. While false, generated code leaves those
    /// bindings unwritten.
    pub fn names_wanted(&self) -> bool {
        self.a11y.names_wanted
    }

    pub fn set_names_wanted(&mut self, on: bool) {
        if on && !self.a11y.names_wanted {
            self.a11y.names_generation = self.a11y.names_generation.wrapping_add(1); // worked out again
        }
        self.a11y.names_wanted = on;
    }

    pub fn names_generation(&self) -> u32 {
        self.a11y.names_generation
    }

    /// A text that is no node's -- a toast -- for the next rebuild to have said.
    pub fn post_announcement(&mut self, text: &str) {
        self.a11y.announcement = text.to_string();
    }
}

/// Whether `r` shows inside the clip at all. An item with no size of its own is never
/// ruled out by it.
fn inside(r: Rect, clip: Rect) -> bool {
    if r.w <= 0.0 || r.h <= 0.0 {
        return true;
    }
    r.x < clip.x + clip.w && r.x + r.w > clip.x && r.y < clip.y + clip.h && r.y + r.h > clip.y
}

fn meet(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    Rect { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0) }
}

const EVERYWHERE: Rect = Rect { x: -1e30, y: -1e30, w: 2e30, h: 2e30 };

/// What a walk hands down.
#[derive(Clone, Copy)]
struct Down {
    parent: Option<usize>,
    layer: Option<u64>,
    shift: Vec2,
    clip: Rect,
    /// scaled or turned: where it is on the screen is not where its frame says
    turned: bool,
}

/// Depth-first, parents before children, only what is on the screen: not a page that is not
/// shown, nor what a clipping parent cuts off whole.
fn walk(t: &Tree, id: ItemId, mut down: Down, out: &mut Vec<Node>) {
    let Some(n) = t.get(id) else { return };
    if !n.laid_out() || !inside(n.frame, down.clip) {
        return;
    }
    if t.clips(id) {
        down.clip = meet(down.clip, n.frame);
    }
    down.turned = down.turned || t.transformed(id);

    if let Some(a) = t.accessible(id) {
        // (covered: an EditableToolBar's piece under its pinned end items, which a tap in
        // the middle of its box would press instead; controls audit 2027-01-01g)
        if a.ignored || t.toolbar_covers(id) {
            return;
        }
        // what of it shows: a host activates a node by a tap in the middle of its bounds
        let mut bounds = if n.frame.w > 0.0 && n.frame.h > 0.0 { meet(n.frame, down.clip) } else { n.frame };
        if down.turned {
            bounds = t.drawn(id, bounds);
        }
        bounds.x += down.shift.x;
        bounds.y += down.shift.y;
        let here = out.len();
        out.push(Node {
            parent: down.parent,
            role: a.role,
            name: a.name.clone(),
            // Said once: a box with no label is called by its value, which is its
            // description too (ComboBox).
            description: if a.description == a.name { String::new() } else { a.description.clone() },
            checkable: a.checkable,
            checked: a.checked,
            enabled: t.effective_enabled(id),
            clickable: a.checkable || a.role.actionable(),
            adjustable: a.role == Role::Slider,
            focused: t.active_focus(id),
            bounds,
            children: Vec::new(),
            item: id,
            layer: down.layer,
        });
        if let Some(p) = down.parent {
            out[p].children.push(here);
        }
        down.parent = Some(here);
    }

    for &k in n.kids() {
        if t.shows(id, k) {
            walk(t, k, down, out);
        }
    }
}

/// `root`'s live tree and what is open over it (`layers`, bottom up), topmost last. While a
/// modal layer is up, the page and every layer under it are left out.
pub fn tree(t: &Tree, root: ItemId, layers: &[Layer]) -> Vec<Node> {
    let mut out = Vec::new();
    // Nothing outside the window: a shut Drawer keeps its panel laid out just past the
    // edge, and a BottomSheet taller than a short window runs off its bottom. Their rows
    // were nodes no one could see, and a tap in the middle of one lands outside the window
    // (controls audit 2027-01-01g).
    let window = t.get(root).map(|n| n.frame).filter(|f| f.w > 0.0 && f.h > 0.0).unwrap_or(EVERYWHERE);
    let top = Down { parent: None, layer: None, shift: Vec2::default(), clip: window, turned: false };
    let modal = layers.iter().rposition(|l| l.modal);
    if modal.is_none() {
        walk(t, root, top, &mut out);
    }
    for l in &layers[modal.unwrap_or(0)..] {
        // A layer's frames are its own; `shift` takes them to the screen.
        let clip = Rect { x: window.x - l.shift.x, y: window.y - l.shift.y, ..window };
        walk(t, l.tree, Down { layer: Some(l.layer), shift: l.shift, clip, ..top }, &mut out);
    }
    out
}

/// The node standing for `it`, or for the nearest item holding it that has one.
fn node_of(t: &Tree, nodes: &[Node], mut it: Option<ItemId>) -> Option<usize> {
    while let Some(id) = it {
        if let Some(i) = nodes.iter().position(|n| n.item == id && n.layer.is_none()) {
            return Some(i);
        }
        it = t.get(id).and_then(|n| n.parent);
    }
    None
}

/// The tree a host keeps, and the layers it had.
#[derive(Debug, Default)]
pub struct A11yTree {
    pub nodes: Vec<Node>,
    layers: Vec<Layer>,
}

impl A11yTree {
    /// Rebuilds from `root`. True when the result differs from what was there -- or has
    /// only moved, by a whole pixel, or there is something to say. The nodes are replaced
    /// either way.
    pub fn rebuild(&mut self, t: &mut Tree, root: ItemId, layers: &[Layer]) -> (bool, Change) {
        let mut change = Change::default();
        let fresh = tree(t, root, layers);

        // The old top gone from the layers is a pane closed, focus back on what opened it
        // -- checked first, so what shows again under it is not taken for a pane opening.
        // A top that was not open before is a pane opened.
        let open_in = |v: &[Layer], l: u64| v.iter().any(|a| a.layer == l);
        let was_top = self.layers.last().filter(|w| !open_in(layers, w.layer));
        if let Some(was) = was_top {
            change.closed = true;
            change.focus = node_of(t, &fresh, was.opener);
        } else if let Some(top) = layers.last().filter(|l| !open_in(&self.layers, l.layer)) {
            change.opened = true;
            if let Some(i) = fresh.iter().position(|n| n.layer == Some(top.layer)) {
                change.focus = Some(i);
                change.pane.clone_from(&fresh[i].name);
            }
        }
        self.layers = layers.to_vec();

        // an alert that is new, or says something new
        let mut say = |s: &str| {
            if !change.announce.is_empty() {
                change.announce.push_str(". ");
            }
            change.announce.push_str(s);
        };
        for f in &fresh {
            if f.role == Role::AlertMessage && !f.name.is_empty() && !self.nodes.iter().any(|o| o.item == f.item && o.role == Role::AlertMessage && o.name == f.name) {
                say(&f.name);
            }
        }
        let toast = std::mem::take(&mut t.a11y.announcement);
        if !toast.is_empty() {
            say(&toast);
        }

        let old = &self.nodes;
        let same = fresh.len() == old.len()
            && fresh.iter().zip(old).all(|(a, b)| {
                a.parent == b.parent && a.role == b.role && a.name == b.name && a.description == b.description && a.checkable == b.checkable && a.checked == b.checked && a.enabled == b.enabled && a.clickable == b.clickable && a.adjustable == b.adjustable && a.children == b.children
            });
        // where they are counts too, to the pixel a host is handed
        if same {
            let px = |r: Rect| [r.x.round() as i64, r.y.round() as i64, (r.x + r.w).round() as i64, (r.y + r.h).round() as i64];
            change.moved = fresh.iter().zip(old).any(|(a, b)| px(a.bounds) != px(b.bounds));
        }
        self.nodes = fresh;
        (!same || change.moved || !change.announce.is_empty(), change)
    }
}

/// A screen reader's adjust on a node's item, checked to be a slider still in the tree:
/// it takes focus, and is offered Plus for +1 (Minus for -1; the control alone), then Up
/// (Down), then Right (Left; swapped right to left). `dir` 0 only gives it the focus.
/// Whether it was done.
pub fn adjust_item(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, root: ItemId, layers: &[Layer], item: ItemId, dir: i32) -> bool {
    if !tree(&cx.tree, root, layers).iter().any(|n| n.item == item && n.adjustable && n.enabled) {
        return false;
    }
    cx.tree.force_active_focus(item);
    if dir == 0 {
        return true;
    }
    // what holds the focus now: the control itself, or the part it hands its focus to
    let from = cx.tree.active_focus_item(item).unwrap_or(item);
    let up = dir > 0;
    let rtl = i18n::is_rtl(&i18n::current_language());
    // Plus and Minus first: a control whose arrows do not mean "more" (a Tumbler) says
    // what a step is there
    crate::focus::offer_key(cx, d, c, item, item, if up { keys::Key_Plus } else { keys::Key_Minus })
        || crate::focus::offer_key(cx, d, c, from, item, if up { keys::Key_Up } else { keys::Key_Down })
        || crate::focus::offer_key(cx, d, c, from, item, if up != rtl { keys::Key_Right } else { keys::Key_Left })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Kind;

    fn item(t: &mut Tree, parent: Option<ItemId>, frame: Rect) -> ItemId {
        let id = t.create(Kind::Item(Default::default()));
        t.get_mut(id).unwrap().frame = frame;
        if let Some(p) = parent {
            t.get_mut(id).unwrap().parent = Some(p);
            t.get_mut(p).unwrap().kids_mut().unwrap().push(id);
        }
        id
    }

    fn named(t: &mut Tree, id: ItemId, role: Role, name: &str) {
        let a = t.accessible_mut(id).unwrap();
        a.role = role;
        a.name = name.to_string();
    }

    #[test]
    fn only_what_says_so_is_a_node_and_changes_are_told() {
        let mut t = Tree::new();
        let r = |x, y, w, h| Rect { x, y, w, h };
        let root = item(&mut t, None, r(0.0, 0.0, 100.0, 100.0));
        let wrap = item(&mut t, Some(root), r(0.0, 0.0, 100.0, 50.0));
        let button = item(&mut t, Some(wrap), r(10.0, 10.0, 20.0, 20.0));
        named(&mut t, button, Role::Button, "OK");
        let sheet = item(&mut t, None, r(0.0, 0.0, 100.0, 40.0));
        named(&mut t, sheet, Role::Header, "Sheet");

        let mut a = A11yTree::default();
        let (changed, _) = a.rebuild(&mut t, root, &[]);
        assert!(changed && a.nodes.len() == 1 && a.nodes[0].clickable);
        assert!(!a.rebuild(&mut t, root, &[]).0);

        let layer = Layer { layer: 1, tree: sheet, modal: true, shift: Vec2::default(), opener: Some(button) };
        let (_, change) = a.rebuild(&mut t, root, &[layer]);
        assert!(change.opened && change.focus == Some(0) && change.pane == "Sheet" && a.nodes.len() == 1);
        let (_, change) = a.rebuild(&mut t, root, &[]);
        assert!(change.closed && change.focus == Some(0));

        named(&mut t, button, Role::AlertMessage, "Saved");
        t.post_announcement("Done");
        assert_eq!(a.rebuild(&mut t, root, &[]).1.announce, "Saved. Done");
        t.get_mut(button).unwrap().frame.x = 12.0;
        let (changed, change) = a.rebuild(&mut t, root, &[]);
        assert!(changed && change.moved && change.announce.is_empty());
    }
}
