//! A declared MenuBar (dil_menubar.h), as a host with a menu bar of its own shows it, and
//! what a desktop menu bar does between its menus in the window.
//!
//! The Mac puts an app's menus in the screen's menu bar, not in its window. So MenuBar,
//! MenuBarItem, MenuItem and MenuSeparator (controls/common) join this registry when they
//! are made and leave it when they go; a host that says [`set_native`] reads [`model`] --
//! the bar's names, each with its items, their text, enabled, checkable, checked and
//! submenus -- builds its own menus from it, and calls [`trigger`] when one is chosen. The
//! MenuBar then draws nothing in the window (it reads [`native`]). Every other host leaves
//! it false and nothing changes.
//!
//! Only items inside a MenuBarItem belong to the bar: a Menu opened from a button is the
//! screen's own.
//!
//! A control is its instance's root item (D42); the hooks are [`Fire`]s for its own
//! functions (D59); the registry is the context's (D31).

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::{ItemId, Tree};

/// A Menu is drawn as an overlay, its root parented to nothing: it joins with the item it
/// opens from, so the walk up from a MenuItem crosses to the MenuBarItem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bar,
    BarItem,
    Item,
    Separator,
    Menu,
}

/// What the registry asks of a control; any may be None (a bar's text is unused, a
/// separator has none).
#[derive(Clone, Copy, Debug, Default)]
pub struct Hooks {
    /// `() -> string`
    pub text: Option<Fire>,
    /// `() -> bool`
    pub checkable: Option<Fire>,
    /// `() -> bool`
    pub checked: Option<Fire>,
    /// `() -> bool`: a MenuItem that opens a nested Menu
    pub submenu: Option<Fire>,
    /// `()`: picked -- a MenuItem's triggered (and toggled)
    pub trigger: Option<Fire>,
    /// A Menu's, for the bar in the window: `(first_row: bool)` opens it, its first row
    /// highlighted when asked, as a desktop menu opened from the keyboard
    pub open: Option<Fire>,
    /// `()`
    pub close: Option<Fire>,
    /// `() -> bool`
    pub is_open: Option<Fire>,
    /// A MenuBarItem's: `()` gives it the keyboard
    pub focus: Option<Fire>,
    /// `() -> bool`
    pub has_focus: Option<Fire>,
    /// `(open: bool)`: its Menu has opened or closed, for its look
    pub menu_shown: Option<Fire>,
}

/// One menu or item as a host's own menu bar shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub title: String,
    pub enabled: bool,
    pub checkable: bool,
    pub checked: bool,
    pub separator: bool,
    /// the control, for [`trigger`]
    pub me: Option<ItemId>,
    pub children: Vec<Node>,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    kind: Kind,
    me: ItemId,
    hooks: Hooks,
    /// a Menu's: what it opens from
    opener: Option<ItemId>,
}

#[derive(Debug, Default)]
pub(crate) struct MenuBars {
    entries: Vec<Entry>,
    native: bool,
    version: u32,
    /// Keyboard on the bar (Alt / F10): what had the keyboard before, given back when it
    /// ends -- if it is still in the tree it was taken from.
    prev_focus: Option<ItemId>,
    prev_top: Option<ItemId>,
    keys_on: bool,
    /// a bar in the window listens for the Alt tap
    alt: bool,
}

fn ask(cx: &mut Cx, d: Dispatch<'_>, f: Option<Fire>) -> bool {
    f.is_some() && call(cx, d, f, Call::new()).ret_bool()
}

/// The item above `it`: its parent, or for a Menu's root, the item the Menu opens from.
fn up(cx: &Cx, it: ItemId) -> Option<ItemId> {
    if let Some(p) = cx.tree.get(it).and_then(|n| n.parent) {
        return Some(p);
    }
    cx.menubars.entries.iter().find(|e| e.kind == Kind::Menu && e.me == it).and_then(|e| e.opener)
}

fn under(cx: &Cx, it: ItemId, ancestor: ItemId) -> bool {
    let mut p = up(cx, it);
    // (bounded: an opener pointing back into its own menu cannot hang a frame)
    for _ in 0..4096 {
        match p {
            Some(x) if x == ancestor => return true,
            Some(x) => p = up(cx, x),
            None => return false,
        }
    }
    false
}

/// The nearest of `owners` (BarItems and submenu Items) above entry `e`, or None.
fn owner_of(cx: &Cx, e: &Entry, owners: &[usize]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for &o in owners {
        let c = cx.menubars.entries[o];
        if c.me == e.me || !under(cx, e.me, c.me) {
            continue;
        }
        // A nearer owner is under the one found before.
        if best.is_none_or(|b| under(cx, c.me, cx.menubars.entries[b].me)) {
            best = Some(o);
        }
    }
    best
}

fn text_of(cx: &mut Cx, d: Dispatch<'_>, e: &Entry) -> String {
    match e.hooks.text {
        Some(f) => call(cx, d, Some(f), Call::new()).ret_text,
        None => String::new(),
    }
}

fn fill(cx: &mut Cx, d: Dispatch<'_>, owner: usize, owners: &[usize], out: &mut Node) {
    for i in 0..cx.menubars.entries.len() {
        let Some(&e) = cx.menubars.entries.get(i) else { break };
        if !matches!(e.kind, Kind::Item | Kind::Separator) || owner_of(cx, &e, owners) != Some(owner) {
            continue;
        }
        let mut n = Node { me: Some(e.me), enabled: true, ..Node::default() };
        if e.kind == Kind::Separator {
            n.separator = true;
        } else {
            n.title = text_of(cx, &mut *d, &e);
            n.enabled = cx.tree.effective_enabled(e.me);
            n.checkable = ask(cx, &mut *d, e.hooks.checkable);
            n.checked = n.checkable && ask(cx, &mut *d, e.hooks.checked);
            if ask(cx, &mut *d, e.hooks.submenu) {
                fill(cx, &mut *d, i, owners, &mut n);
            }
        }
        if !cx.tree.get(e.me).is_some_and(|r| r.visible) && !n.separator {
            continue;
        }
        out.children.push(n);
    }
}

/// A control of a menu bar says it is there. `opener` is a Menu's: what it opens from.
pub fn join(cx: &mut Cx, kind: Kind, me: ItemId, hooks: Hooks, opener: Option<ItemId>) {
    let e = Entry { kind, me, hooks, opener };
    match cx.menubars.entries.iter_mut().find(|x| x.me == me) {
        Some(found) => *found = e,
        None => {
            cx.menubars.entries.push(e);
            cx.menubars.version = cx.menubars.version.wrapping_add(1);
        }
    }
}

pub fn leave(cx: &mut Cx, me: ItemId) {
    let n = cx.menubars.entries.len();
    cx.menubars.entries.retain(|e| e.me != me);
    if cx.menubars.entries.len() != n {
        cx.menubars.version = cx.menubars.version.wrapping_add(1);
    }
}

/// The host shows the bar natively; MenuBar hides itself.
pub fn set_native(cx: &mut Cx, on: bool) {
    cx.menubars.native = on;
}

pub fn native(cx: &Cx) -> bool {
    cx.menubars.native
}

/// The bar's menus (one Node per MenuBarItem, its items as children), read now. None when
/// no MenuBar exists.
pub fn model(cx: &mut Cx, d: Dispatch<'_>) -> Option<Vec<Node>> {
    let mut bar = false;
    let mut owners = Vec::new();
    for i in 0..cx.menubars.entries.len() {
        let e = cx.menubars.entries[i];
        bar = bar || e.kind == Kind::Bar;
        if e.kind == Kind::BarItem || (e.kind == Kind::Item && ask(cx, &mut *d, e.hooks.submenu)) {
            owners.push(i);
        }
    }
    if !bar {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..cx.menubars.entries.len() {
        let Some(&e) = cx.menubars.entries.get(i) else { break };
        if e.kind != Kind::BarItem {
            continue;
        }
        let mut n = Node { me: Some(e.me), title: text_of(cx, &mut *d, &e), enabled: cx.tree.effective_enabled(e.me), ..Node::default() };
        fill(cx, &mut *d, i, &owners, &mut n);
        out.push(n);
    }
    Some(out)
}

/// The item `me` was picked in the host's menu: its triggered(), as a click on it in the
/// window would.
pub fn trigger(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    if let Some(f) = cx.menubars.entries.iter().find(|e| e.me == me).and_then(|e| e.hooks.trigger) {
        call(cx, d, Some(f), Call::new());
    }
}

/// Moves whenever a control joins or leaves: a host rebuilds when it moved or the model
/// reads differently.
pub fn version(cx: &Cx) -> u32 {
    cx.menubars.version
}

// ---- the bar in the window: what a desktop menu bar does between its menus ----
//
// A MenuBarItem opens the Menu written inside it when clicked; while one of a bar's menus
// is open, the pointer resting on another item opens that one instead, and Left and Right
// (on a row with no submenu) go to the menu beside it, round the ends. Alt tapped alone, or
// F10, puts the keyboard on the bar's first item -- Left and Right move along the bar,
// Down, Return and Space open that item's menu, Escape or Alt again give the keyboard back
// to what had it.

fn index_of(cx: &Cx, me: ItemId) -> Option<usize> {
    cx.menubars.entries.iter().position(|e| e.me == me)
}

/// The Bar a BarItem is in.
fn bar_of(cx: &Cx, item: Option<usize>) -> Option<usize> {
    let item = cx.menubars.entries[item?].me;
    (0..cx.menubars.entries.len()).find(|&i| cx.menubars.entries[i].kind == Kind::Bar && under(cx, item, cx.menubars.entries[i].me))
}

/// A bar's items in the order they are drawn, left to right.
fn items_of(cx: &Cx, bar: Option<usize>) -> Vec<usize> {
    let mut out: Vec<usize> = (0..cx.menubars.entries.len()).filter(|&i| cx.menubars.entries[i].kind == Kind::BarItem && bar_of(cx, Some(i)) == bar).collect();
    // (stable, as DIL's: items at one x keep the order they joined in)
    out.sort_by(|&a, &b| cx.tree.frame(cx.menubars.entries[a].me).x.partial_cmp(&cx.tree.frame(cx.menubars.entries[b].me).x).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// The Menu written inside a BarItem (its first, in a submenu's absence).
fn menu_of(cx: &Cx, item: Option<usize>) -> Option<usize> {
    let r = cx.menubars.entries[item?].me;
    for i in 0..cx.menubars.entries.len() {
        let e = cx.menubars.entries[i];
        let Some(opener) = e.opener else { continue };
        if e.kind != Kind::Menu || e.hooks.open.is_none() || !(opener == r || under(cx, opener, r)) {
            continue;
        }
        // Not a submenu: one opened from a row of another Menu is under that menu too,
        // and the walk up crosses it to this same item.
        let nested = cx.menubars.entries.iter().enumerate().any(|(j, f)| j != i && f.kind == Kind::Menu && (opener == f.me || under(cx, opener, f.me)));
        if !nested {
            return Some(i);
        }
    }
    None
}

/// The BarItem whose Menu this is.
fn item_of_menu(cx: &Cx, menu: Option<usize>) -> Option<usize> {
    menu?;
    (0..cx.menubars.entries.len()).find(|&i| cx.menubars.entries[i].kind == Kind::BarItem && menu_of(cx, Some(i)) == menu)
}

fn menu_open(cx: &mut Cx, d: Dispatch<'_>, menu: Option<usize>) -> bool {
    let Some(e) = menu.and_then(|m| cx.menubars.entries.get(m).copied()) else { return false };
    ask(cx, d, e.hooks.is_open)
}

fn usable(cx: &Cx, item: usize) -> bool {
    let r = cx.menubars.entries[item].me;
    cx.tree.get(r).is_some() && cx.tree.effective_visible(r) && cx.tree.effective_enabled(r)
}

/// The neighbour `dir` (+1 right, -1 left) of `item` along its bar that can be used, round
/// the ends; `item` itself when it is the only one.
fn beside(cx: &Cx, item: Option<usize>, dir: i32) -> Option<usize> {
    let item = item?;
    let row = items_of(cx, bar_of(cx, Some(item)));
    let n = row.len() as i32;
    let at = row.iter().rposition(|&r| r == item)? as i32;
    (1..=n).map(|k| row[(((at + dir * k) % n + n) % n) as usize]).find(|&j| usable(cx, j))
}

fn top_of(t: &Tree, it: ItemId) -> ItemId {
    let mut at = it;
    while let Some(p) = t.get(at).and_then(|n| n.parent) {
        at = p;
    }
    at
}

fn contains(t: &Tree, tree: ItemId, it: ItemId) -> bool {
    tree == it || (0..t.child_count(tree)).filter_map(|i| t.child_at(tree, i)).any(|ch| contains(t, ch, it))
}

/// Clicked: its Menu opens under it (unless it is open already), and any other menu of the
/// same bar closes. Whether it has a menu.
pub fn open_item(cx: &mut Cx, d: Dispatch<'_>, item: ItemId, first_row: bool) -> bool {
    let item = index_of(cx, item);
    let Some(menu) = menu_of(cx, item) else { return false };
    for o in items_of(cx, bar_of(cx, item)) {
        let m = menu_of(cx, Some(o));
        if Some(o) != item && menu_open(cx, &mut *d, m) {
            let close = m.and_then(|m| cx.menubars.entries.get(m)).and_then(|e| e.hooks.close);
            call(cx, &mut *d, close, Call::new());
        }
    }
    if !menu_open(cx, &mut *d, Some(menu)) {
        let open = cx.menubars.entries.get(menu).and_then(|e| e.hooks.open);
        call(cx, d, open, Call::new().flag(first_row));
    }
    true
}

/// The pointer came onto `item`: while another menu of its bar is open, this item's opens
/// in its place (a desktop menu bar's hover).
pub fn hovered(cx: &mut Cx, d: Dispatch<'_>, item: ItemId) {
    let Some(at) = index_of(cx, item) else { return };
    if !usable(cx, at) {
        return;
    }
    let own = menu_of(cx, Some(at));
    if menu_open(cx, &mut *d, own) {
        return;
    }
    for o in items_of(cx, bar_of(cx, Some(at))) {
        let m = menu_of(cx, Some(o));
        if o != at && menu_open(cx, &mut *d, m) {
            open_item(cx, d, item, false);
            return;
        }
    }
}

/// Left or Right in an open Menu that left the key alone: when the menu is a bar's, the
/// menu beside it opens instead, its first row highlighted. `dir` is on screen: +1 the
/// menu to the right. Whether it moved.
pub fn step_menu(cx: &mut Cx, d: Dispatch<'_>, menu: ItemId, dir: i32) -> bool {
    let item = item_of_menu(cx, index_of(cx, menu));
    if item.is_none() {
        return false;
    }
    let Some(next) = beside(cx, item, dir) else { return false };
    if Some(next) == item || menu_of(cx, Some(next)).is_none() {
        return false;
    }
    let next = cx.menubars.entries[next].me;
    open_item(cx, d, next, true);
    true
}

/// Left or Right on a bar item that has the keyboard: the one beside it takes it.
pub fn step_focus(cx: &mut Cx, d: Dispatch<'_>, item: ItemId, dir: i32) {
    if let Some(next) = beside(cx, index_of(cx, item), dir) {
        let focus = cx.menubars.entries[next].hooks.focus;
        call(cx, d, focus, Call::new());
    }
}

/// The keyboard leaves the bar: back to what had it, when that is still there.
pub fn leave_keys(cx: &mut Cx) {
    if !cx.menubars.keys_on {
        return;
    }
    cx.menubars.keys_on = false;
    let (prev, top) = (cx.menubars.prev_focus.take(), cx.menubars.prev_top.take());
    if let (Some(prev), Some(top)) = (prev, top)
        && cx.tree.get(prev).is_some()
        && cx.tree.get(top).is_some()
        && contains(&cx.tree, top, prev)
        && cx.tree.effective_visible(prev)
        && cx.tree.effective_enabled(prev)
    {
        cx.tree.force_active_focus(prev);
    }
}

/// Whether the keyboard is on a bar (an item of one has it, or one of its menus is open
/// from it).
pub fn keys_on(cx: &Cx) -> bool {
    cx.menubars.keys_on
}

/// A Menu opened or closed: when it is a bar's, its item is told, and stays lit while the
/// menu is up (review 2026-12-22: nothing showed whose menu it was once the pointer had
/// moved into it).
pub fn menu_shown(cx: &mut Cx, d: Dispatch<'_>, menu: ItemId, open: bool) {
    let item = item_of_menu(cx, index_of(cx, menu));
    let shown = item.and_then(|i| cx.menubars.entries.get(i)).and_then(|e| e.hooks.menu_shown);
    if shown.is_some() {
        call(cx, d, shown, Call::new().flag(open));
    }
}

/// A bar's Menu closed: from the keyboard's bar mode, that ends it -- unless another menu
/// of the bar is open by now (Left/Right, or the pointer, moved to it: its handler may run
/// after the next menu opened).
pub fn menu_closed(cx: &mut Cx, d: Dispatch<'_>, menu: ItemId) {
    let item = item_of_menu(cx, index_of(cx, menu));
    if !cx.menubars.keys_on || item.is_none() {
        return;
    }
    for o in items_of(cx, bar_of(cx, item)) {
        let m = menu_of(cx, Some(o));
        if menu_open(cx, &mut *d, m) {
            return;
        }
    }
    leave_keys(cx);
}

/// Alt tapped, or F10: the keyboard goes to the first item that can be used of the first
/// bar in the window the key came to -- or, already there, back to what had it. `root` is
/// the tree that frame routes: a bar in another window is not this key's.
pub fn toggle_keys(cx: &mut Cx, d: Dispatch<'_>, root: ItemId) {
    if cx.menubars.native {
        return;
    }
    if cx.menubars.keys_on {
        for i in 0..cx.menubars.entries.len() {
            let Some(&e) = cx.menubars.entries.get(i) else { break };
            if e.kind == Kind::BarItem && ask(cx, &mut *d, e.hooks.has_focus) {
                leave_keys(cx);
                return;
            }
        }
        // The keyboard has wandered off (a click elsewhere): start again.
        cx.menubars.keys_on = false;
    }
    for b in 0..cx.menubars.entries.len() {
        let bar = cx.menubars.entries[b];
        // (in this frame's tree: with windows of their own, R9 asks the layer's too)
        if bar.kind != Kind::Bar || cx.tree.get(bar.me).is_none() || !cx.tree.effective_visible(bar.me) || top_of(&cx.tree, bar.me) != root {
            continue;
        }
        for it in items_of(cx, Some(b)) {
            let e = cx.menubars.entries[it];
            if usable(cx, it) && e.hooks.focus.is_some() {
                let top = top_of(&cx.tree, e.me);
                cx.menubars.prev_top = Some(top);
                cx.menubars.prev_focus = cx.tree.active_focus_item(top);
                cx.menubars.keys_on = true;
                call(cx, d, e.hooks.focus, Call::new());
                return;
            }
        }
    }
}

/// A bar in the window listens for the Alt tap (F10 is a Shortcut it holds).
pub fn listen_for_alt(cx: &mut Cx) {
    cx.menubars.alt = true;
}

/// Whether a bar asked to hear the Alt tap: what focus.rs asks before it calls
/// [`toggle_keys`].
pub(crate) fn listens_for_alt(cx: &Cx) -> bool {
    cx.menubars.alt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::CALL_BASE;
    use crate::input::Args;
    use crate::item::Kind as ItemKind;

    fn item(cx: &mut Cx, parent: Option<ItemId>) -> ItemId {
        let it = cx.tree.create(ItemKind::Item(Default::default()));
        if let Some(p) = parent {
            cx.tree.add(p, it);
        }
        it
    }

    #[test]
    fn a_bar_item_opens_its_menu_and_closes_its_neighbours() {
        let mut cx = Cx::manual();
        let root = item(&mut cx, None);
        let bar = item(&mut cx, Some(root));
        let (file, edit) = (item(&mut cx, Some(bar)), item(&mut cx, Some(bar)));
        // the menus are overlays: no parent, opened from their bar items
        let (file_menu, edit_menu) = (item(&mut cx, None), item(&mut cx, None));
        let row = item(&mut cx, Some(file_menu));
        let fire = |owner: u32, k: u32| Some(Fire { owner, index: CALL_BASE + k });
        join(&mut cx, Kind::Bar, bar, Hooks::default(), None);
        join(&mut cx, Kind::BarItem, file, Hooks { text: fire(1, 9), ..Hooks::default() }, None);
        join(&mut cx, Kind::BarItem, edit, Hooks::default(), None);
        join(&mut cx, Kind::Menu, file_menu, Hooks { open: fire(11, 0), close: fire(11, 1), is_open: fire(11, 2), ..Hooks::default() }, Some(file));
        join(&mut cx, Kind::Menu, edit_menu, Hooks { open: fire(12, 0), close: fire(12, 1), is_open: fire(12, 2), ..Hooks::default() }, Some(edit));
        join(&mut cx, Kind::Item, row, Hooks { text: fire(21, 9), trigger: fire(21, 3), ..Hooks::default() }, None);
        assert_eq!(version(&cx), 6);

        // which menus are open, and what was said to whom
        let mut open = [false, false];
        let mut said: Vec<String> = Vec::new();
        let mut d = |_cx: &mut Cx, f: Fire, args: &mut Args| {
            let Args::Call(a) = args else { return };
            let which = f.owner.saturating_sub(11).min(1) as usize;
            match (f.owner, f.index - CALL_BASE) {
                (11 | 12, 0) => {
                    open[which] = true;
                    said.push(format!("open {} {}", f.owner, a.n[0]));
                }
                (11 | 12, 1) => {
                    open[which] = false;
                    said.push(format!("close {}", f.owner));
                }
                (11 | 12, 2) => a.ret = f64::from(u8::from(open[which])),
                (1, 9) => a.ret_text = "File".to_string(),
                (21, 9) => a.ret_text = "New".to_string(),
                (21, 3) => said.push("new".to_string()),
                _ => {}
            }
        };
        assert!(open_item(&mut cx, &mut d, file, false));
        // the pointer on the other item while one is open: that one's opens instead
        hovered(&mut cx, &mut d, edit);
        // Right from the last menu goes round to the first, its first row highlighted
        assert!(step_menu(&mut cx, &mut d, edit_menu, 1));
        // what a host's own menu bar would show
        let m = model(&mut cx, &mut d).expect("a bar");
        assert_eq!((m.len(), m[0].title.as_str(), m[0].children.len(), m[0].children[0].title.as_str(), m[1].children.len()), (2, "File", 1, "New", 0));
        trigger(&mut cx, &mut d, row);
        assert_eq!(said, ["open 11 0", "close 11", "open 12 0", "close 12", "open 11 1", "new"]);
        leave(&mut cx, row);
        assert_eq!(version(&cx), 7);
    }
}
