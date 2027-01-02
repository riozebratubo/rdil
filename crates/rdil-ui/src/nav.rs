//! The navigation containers' bookkeeping (dil_nav.h / .cpp): what TabBar and TabButton,
//! SwipeView, StackView, Menu and SplitView need that no single control can do by itself.
//!
//! Flat vectors keyed by the control, as checkgroup.rs is: a screen has a handful of
//! these, nothing is allocated per frame, and a control may say the same thing twice
//! without it counting twice. A control is its instance's root item (D42); what DIL calls
//! through a function pointer is a [`Fire`] for one of the control's own functions (D59);
//! the registries are the context's (D31).
//!
//! Ported so far: the tabs, the pager's watch and the menus. StackView and SplitView
//! follow.

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::{ItemId, Kind, Tree};
use crate::layouts::Axis;
use crate::values::{Ctx, SizeMode};
use std::collections::HashMap;

// ---- a row's children --------------------------------------------------------

/// The children of a container that take part in the layout, in order: a popup or a
/// timer written inside a page is not one of them.
pub(crate) fn kids_of(t: &Tree, row: ItemId) -> Vec<ItemId> {
    (0..t.child_count(row)).filter_map(|i| t.child_at(row, i)).filter(|&k| t.get(k).is_some_and(|n| !n.no_layout)).collect()
}

/// Where a button is among its row's children, counting only the ones that take part in
/// the layout, or -1.
fn index_in_row(t: &Tree, row: ItemId, item: ItemId) -> i32 {
    kids_of(t, row).iter().position(|&k| k == item).map_or(-1, |i| i as i32)
}

/// Every layout child's place in its row, from one walk of it.
fn places_in_row(t: &Tree, row: ItemId) -> HashMap<ItemId, i32> {
    kids_of(t, row).into_iter().enumerate().map(|(i, k)| (k, i as i32)).collect()
}

fn count_in_row(t: &Tree, row: ItemId) -> i32 {
    kids_of(t, row).len() as i32
}

fn parent_of(t: &Tree, it: ItemId) -> Option<ItemId> {
    t.get(it).and_then(|n| n.parent)
}

// ---- tabs --------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct TabButtonEntry {
    me: ItemId,
    /// the item it contributes, whose parent is its bar's row
    item: ItemId,
    /// `(checked: bool)`
    set_checked: Fire,
    /// What its bar says about itself (tab_bar_set_flag): a NavigationItem hears whether
    /// it stands in a bar or a rail. `(flag: int)`
    set_flag: Option<Fire>,
}

#[derive(Clone, Copy, Debug)]
struct TabBarEntry {
    me: ItemId,
    row: Option<ItemId>,
    /// `(index: int)`
    set_current: Fire,
    current: i32,
    flag: i32,
}

/// One that is watched for its children changing in number (a SwipeView's pages, a
/// TabBar's tabs).
#[derive(Clone, Copy, Debug)]
struct PagerEntry {
    owner: ItemId,
    row: ItemId,
    count: i32,
    /// `(count: int)`
    recount: Fire,
    /// A TabBar's: which of its tabs are shown counts as well, since its line is placed
    /// among the shown ones (tab_bar_slot).
    shown_too: bool,
    shown: u64,
}

/// The context's navigation registries.
#[derive(Debug, Default)]
pub(crate) struct Nav {
    /// in the order joined; one that leaves is replaced by the last (DIL's BySelf)
    tab_buttons: Vec<TabButtonEntry>,
    tab_button_at: HashMap<ItemId, usize>,
    tab_bars: Vec<TabBarEntry>,
    pagers: Vec<PagerEntry>,
    /// in the order joined; one that leaves is replaced by the last
    menu_items: Vec<MenuItemEntry>,
    menu_item_at: HashMap<ItemId, usize>,
    menus: Vec<MenuEntry>,
    menu_key_opening: bool,
    /// The menu whose row the pointer last came to rest on, anywhere: a menu whose hover
    /// delay runs out with the pointer gone on into one of its submenus does nothing
    /// (menu_hover_settle).
    menu_hover_last: Option<ItemId>,
    splits: Vec<SplitEntry>,
    /// in the order made: the newest is asked first for the back key
    stacks: Vec<StackEntry>,
    stack_hooks: Vec<StackPageHook>,
    /// who hears that a stack changed (a Navigator): its key and `()`
    stack_watchers: Vec<(ItemId, Fire)>,
}

impl Nav {
    fn button(&self, me: ItemId) -> Option<TabButtonEntry> {
        self.tab_button_at.get(&me).map(|&i| self.tab_buttons[i])
    }

    fn bar_index(&self, me: ItemId) -> Option<usize> {
        self.tab_bars.iter().rposition(|b| b.me == me)
    }
}

fn bar_of_button(cx: &Cx, b: &TabButtonEntry) -> Option<TabBarEntry> {
    let parent = parent_of(&cx.tree, b.item)?;
    cx.nav.tab_bars.iter().find(|bar| bar.row == Some(parent)).copied()
}

/// A TabButton says it is there: `item` is the item it contributes, whose parent is its
/// bar's row; `set_checked` is how its bar checks and unchecks it.
pub fn tab_button_join(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, item: ItemId, set_checked: Fire) {
    if let Some(&i) = cx.nav.tab_button_at.get(&me) {
        let b = &mut cx.nav.tab_buttons[i];
        (b.item, b.set_checked) = (item, set_checked);
        return;
    }
    let b = TabButtonEntry { me, item, set_checked, set_flag: None };
    cx.nav.tab_button_at.insert(me, cx.nav.tab_buttons.len());
    cx.nav.tab_buttons.push(b);

    // A bar that already knows which tab is current tells the new button where it stands,
    // since a button is built after the bar it is written in.
    if let Some(bar) = bar_of_button(cx, &b)
        && bar.current >= 0
        && let Some(parent) = parent_of(&cx.tree, b.item)
    {
        let on = index_in_row(&cx.tree, parent, b.item) == bar.current;
        call(cx, d, Some(b.set_checked), Call::new().flag(on));
    }
}

pub fn tab_button_leave(cx: &mut Cx, me: ItemId) {
    let Some(i) = cx.nav.tab_button_at.remove(&me) else { return };
    // the last one takes the place of the one that goes
    cx.nav.tab_buttons.swap_remove(i);
    if let Some(moved) = cx.nav.tab_buttons.get(i) {
        cx.nav.tab_button_at.insert(moved.me, i);
    }
}

/// How a button hears what its bar says about itself; told at once when the bar is known.
pub fn tab_button_flag_hook(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, set_flag: Fire) {
    let Some(&i) = cx.nav.tab_button_at.get(&me) else { return };
    cx.nav.tab_buttons[i].set_flag = Some(set_flag);
    let b = cx.nav.tab_buttons[i];
    if let Some(bar) = bar_of_button(cx, &b) {
        call(cx, d, Some(set_flag), Call::new().num(f64::from(bar.flag)));
    }
}

pub fn tab_bar_set_flag(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, flag: i32) {
    let Some(at) = cx.nav.bar_index(me) else { return };
    cx.nav.tab_bars[at].flag = flag;
    let Some(row) = cx.nav.tab_bars[at].row else { return };
    // By index: a button told may build or drop one.
    let mut i = 0;
    while i < cx.nav.tab_buttons.len() {
        let b = cx.nav.tab_buttons[i];
        if b.set_flag.is_some() && parent_of(&cx.tree, b.item) == Some(row) {
            call(cx, &mut *d, b.set_flag, Call::new().num(f64::from(flag)));
        }
        i += 1;
    }
}

/// A tab was clicked: its bar makes it the current one.
pub fn tab_button_clicked(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    let Some(b) = cx.nav.button(me) else { return };
    let Some(bar) = bar_of_button(cx, &b) else { return };
    let Some(parent) = parent_of(&cx.tree, b.item) else { return };
    let i = index_in_row(&cx.tree, parent, b.item);
    if i >= 0 {
        call(cx, d, Some(bar.set_current), Call::new().num(f64::from(i)));
    }
}

/// The button was tapped while it is its bar's current one already: the bar's set_current is
/// called with -1 - its index, for a bar that says so (a NavigationBar's `activated`; a TabBar
/// takes no notice).
pub fn tab_button_again(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    let Some(b) = cx.nav.button(me) else { return };
    let Some(bar) = bar_of_button(cx, &b) else { return };
    let Some(parent) = parent_of(&cx.tree, b.item) else { return };
    let i = index_in_row(&cx.tree, parent, b.item);
    if i >= 0 && i == bar.current {
        call(cx, d, Some(bar.set_current), Call::new().num(f64::from(-1 - i)));
    }
}

/// A TabBar says which row holds its tabs, and how a clicked tab sets its currentIndex.
pub fn tab_bar_join(cx: &mut Cx, me: ItemId, row: ItemId, set_current: Fire) {
    match cx.nav.tab_bars.iter_mut().find(|b| b.me == me) {
        Some(bar) => (bar.row, bar.set_current) = (Some(row), set_current),
        None => cx.nav.tab_bars.push(TabBarEntry { me, row: Some(row), set_current, current: -1, flag: 0 }),
    }
}

pub fn tab_bar_leave(cx: &mut Cx, me: ItemId) {
    if let Some(i) = cx.nav.tab_bars.iter().position(|b| b.me == me) {
        cx.nav.tab_bars.remove(i);
    }
}

/// The bar's currentIndex changed: every tab of its row hears whether it is the one.
pub fn tab_bar_current(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) {
    let Some(at) = cx.nav.bar_index(me) else { return };
    let Some(row) = cx.nav.tab_bars[at].row else { return };
    cx.nav.tab_bars[at].current = index;
    let places = places_in_row(&cx.tree, row);
    // By index: a button told may build or drop one.
    let mut i = 0;
    while i < cx.nav.tab_buttons.len() {
        let b = cx.nav.tab_buttons[i];
        if parent_of(&cx.tree, b.item) == Some(row) {
            let on = places.get(&b.item).is_some_and(|&p| p == index);
            call(cx, &mut *d, Some(b.set_checked), Call::new().flag(on));
        }
        i += 1;
    }
}

/// Whether a tab has a width of its own -- written by the screen (`width: 60` is Affine
/// with an offset; a share, Affine with a fraction) rather than left by tab_bar_spread,
/// which leaves every shared tab Affine at 0 and 0 with a stretch. TabBar keeps such
/// a tab (widthValid) and shares the rest.
fn tab_own_width(n: &crate::Node) -> bool {
    n.w_mode == SizeMode::Affine && (n.w_off != 0.0 || n.w_frac != 0.0)
}

fn tab_own_width_px(n: &crate::Node, bar_w_px: f32) -> f32 {
    n.w_frac * bar_w_px + n.w_off
}

/// Shares the row out among its tabs; says how many there are.
pub fn tab_bar_spread(t: &mut Tree, row: ItemId) -> i32 {
    let tabs = kids_of(t, row);
    for &it in &tabs {
        let Some(n) = t.get_mut(it) else { continue };
        // A tab with a width of its own keeps it (a written width): only its height is the
        // bar's. One with none gets an equal stretch: the row gives each the same share of
        // whatever room it has. Nothing here is in pixels, so a change of width or of scale
        // re-spreads them in the next layout without anyone asking.
        if tab_own_width(n) {
            n.stretch = 0.0;
        } else {
            (n.w_mode, n.w_frac, n.w_off) = (SizeMode::Affine, 0.0, 0.0);
            n.stretch = 1.0;
        }
        (n.h_mode, n.h_frac, n.h_off) = (SizeMode::Fill, 0.0, 0.0);
        t.relayout(it);
    }
    tabs.len() as i32
}

/// The same for a bar that scrolls: each tab as wide as its own label asks (its implicit
/// width), `min_px` at least, where sharing the bar equally would leave every one of them
/// `min_px` and its label an ellipsis. The widths are given as the tabs' shares of the row
/// (their stretch), so the row, made as wide as what this answers -- all of them and the
/// spacing between, in pixels -- lays each out at its own. Says how many tabs there are too.
pub fn tab_bar_spread_own(t: &mut Tree, row: ItemId, spacing_px: f32, min_px: f32, bar_w_px: f32, c: &Ctx) -> (f32, i32) {
    let tabs = kids_of(t, row);
    let (mut total, mut shown) = (0.0f32, 0);
    for &it in &tabs {
        let own = t.get(it).is_some_and(tab_own_width);
        // What its label asks for, read before its width is the row's to give: the
        // implicit size is the tab's own, whatever it is given.
        let nat = if own { 0.0 } else { t.implicit_size(it, c).w };
        let Some(n) = t.get_mut(it) else { continue };
        let w = if own {
            n.stretch = 0.0;
            tab_own_width_px(n, bar_w_px)
        } else {
            let w = min_px.max(if nat > 0.0 { nat } else { 0.0 });
            (n.w_mode, n.w_frac, n.w_off) = (SizeMode::Affine, 0.0, 0.0);
            n.stretch = w.max(1.0);
            w
        };
        (n.h_mode, n.h_frac, n.h_off) = (SizeMode::Fill, 0.0, 0.0);
        if n.visible {
            total += w;
            shown += 1;
        }
        t.relayout(it);
    }
    if shown > 1 {
        total += spacing_px * (shown - 1) as f32;
    }
    (total, tabs.len() as i32)
}

/// Where the shown tab `slot` will be and how wide, in px from the row's start: the
/// arithmetic of the row's own layout, so the line is where the tab will be, not where it
/// was a pass ago.
pub fn tab_bar_slot_geom(t: &Tree, row: ItemId, slot: i32, bar_w_px: f32, spacing_px: f32) -> Option<(f32, f32)> {
    let tabs: Vec<&crate::Node> = kids_of(t, row).into_iter().filter_map(|k| t.get(k)).filter(|n| n.visible).collect();
    let n = tabs.len() as i32;
    if slot < 0 || slot >= n {
        return None;
    }
    // What the tabs with a width of their own take, and the rest shared out among the
    // others by their stretch -- equally (tab_bar_spread), or each its own label's width
    // in a bar that scrolls (tab_bar_spread_own).
    let weight = |it: &crate::Node| if it.stretch > 0.0 { it.stretch } else { 1.0 };
    let (mut fixed, mut shares) = (0.0f32, 0.0f32);
    for it in &tabs {
        if tab_own_width(it) {
            fixed += tab_own_width_px(it, bar_w_px);
        } else {
            shares += weight(it);
        }
    }
    let room = (bar_w_px - spacing_px * (n - 1) as f32 - fixed).max(0.0);
    let mut x = 0.0f32;
    for (i, it) in tabs.iter().enumerate() {
        let w = if tab_own_width(it) {
            tab_own_width_px(it, bar_w_px)
        } else if shares > 0.0 {
            room * weight(it) / shares
        } else {
            0.0
        };
        if i as i32 == slot {
            return Some((x, w));
        }
        x += w + spacing_px;
    }
    None
}

pub fn tab_bar_count(cx: &Cx, me: ItemId) -> i32 {
    cx.nav.tab_bars.iter().find(|b| b.me == me).and_then(|b| b.row).map_or(0, |row| count_in_row(&cx.tree, row))
}

/// How many of the row's tabs are shown.
pub fn tab_bar_shown(t: &Tree, row: ItemId) -> i32 {
    kids_of(t, row).into_iter().filter(|&k| t.get(k).is_some_and(|n| n.visible)).count() as i32
}

/// Which of the shown tabs the tab `index` is, or -1 when it is hidden or none.
pub fn tab_bar_slot(t: &Tree, row: ItemId, index: i32) -> i32 {
    let mut slot = 0;
    for (i, k) in kids_of(t, row).into_iter().enumerate() {
        let visible = t.get(k).is_some_and(|n| n.visible);
        if i as i32 == index {
            return if visible { slot } else { -1 };
        }
        if visible {
            slot += 1;
        }
    }
    -1
}

pub fn tab_bar_item(t: &Tree, row: ItemId, index: i32) -> Option<ItemId> {
    if index < 0 {
        return None;
    }
    kids_of(t, row).get(index as usize).copied()
}

// ---- SwipeView, and what watches a row -----------------------------------------

/// Makes every page of a pager the view's length along its axis, not a share of the row:
/// the row is as long as all of them together. Across, it fills the view. `length_px`
/// below 0 is the box's own. Says how many pages there are.
pub fn pager_size_pages(t: &mut Tree, view: ItemId, row: ItemId, length_px: f32, vertical: bool) -> i32 {
    let kids = kids_of(t, row);
    let frame = t.frame(view);
    let len = if length_px >= 0.0 {
        length_px
    } else if vertical {
        frame.h
    } else {
        frame.w
    };
    // ...and kept so by the row itself, whatever a page writes later
    if let Some(Kind::VerticalLayout(b) | Kind::HorizontalLayout(b)) = t.get_mut(row).map(|n| &mut n.kind) {
        b.page_len = len;
    }
    for &it in &kids {
        let Some(n) = t.get_mut(it) else { continue };
        if vertical {
            (n.h_mode, n.h_frac, n.h_off) = (SizeMode::Affine, 0.0, len);
            (n.w_mode, n.w_frac, n.w_off) = (SizeMode::Fill, 0.0, 0.0);
        } else {
            (n.w_mode, n.w_frac, n.w_off) = (SizeMode::Affine, 0.0, len);
            (n.h_mode, n.h_frac, n.h_off) = (SizeMode::Fill, 0.0, 0.0);
        }
        t.relayout(it);
    }
    kids.len() as i32
}

/// The row runs along the view's axis and is as long as its pages.
pub fn pager_axis(t: &mut Tree, row: ItemId, vertical: bool) {
    let want = if vertical { Axis::Vertical } else { Axis::Horizontal };
    let Some(n) = t.get_mut(row) else { return };
    let w_want = if vertical { SizeMode::Fill } else { SizeMode::Content };
    let same_axis = match &n.kind {
        Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => b.axis == want,
        _ => return,
    };
    if same_axis && n.w_mode == w_want {
        return;
    }
    if let Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) = &mut n.kind {
        b.axis = want;
    }
    n.w_mode = w_want;
    n.h_mode = if vertical { SizeMode::Content } else { SizeMode::Fill };
    (n.w_frac, n.h_frac, n.w_off, n.h_off) = (0.0, 0.0, 0.0, 0.0);
    t.relayout(row);
}

/// Which children of `row` are shown, one bit each (the first 64).
fn shown_mask(t: &Tree, row: ItemId) -> u64 {
    let mut m = 0u64;
    for (i, k) in kids_of(t, row).into_iter().enumerate() {
        if i < 64 && t.get(k).is_some_and(|n| n.visible) {
            m |= 1 << i;
        }
    }
    m
}

/// Once a frame: a pager whose pages changed in number since it last looked. The callback
/// may add or drop pagers (a page built or gone), so it is called on a copy of the entry
/// and the loop looks the list up again each time.
fn pager_poll(cx: &mut Cx, d: Dispatch<'_>) {
    let mut i = 0;
    while i < cx.nav.pagers.len() {
        let p = cx.nav.pagers[i];
        i += 1;
        if cx.tree.get(p.row).is_none() {
            continue;
        }
        let n = count_in_row(&cx.tree, p.row);
        // The same number of pages is not the same pages: a repeater whose list was
        // reassigned (a screen order reshuffled) drops every copy and makes new ones, at
        // the count it had. A page pager_size_pages() has sized is Affine along the view's
        // axis; a new one still has the default mode, so it is told by that rather than by
        // which item it is, which a pool may reuse.
        let shown = if p.shown_too { shown_mask(&cx.tree, p.row) } else { 0 };
        if n == p.count && shown == p.shown {
            let fresh = kids_of(&cx.tree, p.row).into_iter().filter_map(|k| cx.tree.get(k)).any(|k| k.w_mode != SizeMode::Affine && k.h_mode != SizeMode::Affine);
            if !fresh {
                continue;
            }
        }
        (cx.nav.pagers[i - 1].count, cx.nav.pagers[i - 1].shown) = (n, shown);
        call(cx, &mut *d, Some(p.recount), Call::new().num(f64::from(n)));
    }
}

/// A SwipeView's row is watched: `recount` hears how many pages there are when that
/// changes.
pub fn pager_watch(cx: &mut Cx, owner: ItemId, row: ItemId, recount: Fire) {
    let count = count_in_row(&cx.tree, row);
    match cx.nav.pagers.iter_mut().find(|p| p.owner == owner) {
        Some(p) => (p.row, p.count, p.recount) = (row, count, recount),
        None => cx.nav.pagers.push(PagerEntry { owner, row, count, recount, shown_too: false, shown: 0 }),
    }
    // Which pages keys may reach: those in view (item.rs KeysGate; a page swiped away kept
    // the focus, and the arrows stepped a slider on it; the Tab chain walked onto it too).
    pager_gate(cx, row, crate::item::KeysGate::InView);
}

fn pager_gate(cx: &mut Cx, row: ItemId, gate: crate::item::KeysGate) {
    if let Some(n) = cx.tree.get_mut(row) {
        n.keys_gate = gate;
    }
}

pub fn pager_forget(cx: &mut Cx, owner: ItemId) {
    if let Some(i) = cx.nav.pagers.iter().position(|p| p.owner == owner) {
        let row = cx.nav.pagers.remove(i).row;
        pager_gate(cx, row, crate::item::KeysGate::Off);
    }
}

/// A TabBar's row is watched exactly as a pager's is -- the same count, the same
/// all-new-children test (tab_bar_spread leaves every tab Affine, as pager_size_pages
/// leaves every page, so a fresh one still has its own mode) -- and which are shown too.
pub fn tab_bar_watch(cx: &mut Cx, owner: ItemId, row: ItemId, recount: Fire) {
    pager_watch(cx, owner, row, recount);
    // a TabBar's tabs are all in reach
    pager_gate(cx, row, crate::item::KeysGate::Off);
    let shown = shown_mask(&cx.tree, row);
    if let Some(p) = cx.nav.pagers.iter_mut().find(|p| p.owner == owner) {
        (p.shown_too, p.shown) = (true, shown);
    }
}

pub fn tab_bar_unwatch(cx: &mut Cx, owner: ItemId) {
    pager_forget(cx, owner);
}

// ---- Menu and MenuItem ---------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct MenuItemEntry {
    me: ItemId,
    /// the item it contributes: a child of its menu's column
    item: ItemId,
    /// `(on: bool)`
    set_highlighted: Fire,
    /// `()`: what a tap on the row does
    click: Fire,
    /// `() -> bool`: whether it opens a submenu
    submenu: Fire,
    /// `() -> string`: its label, `&` and all
    text: Fire,
    /// The row the menu's currentIndex names (menu_current): a row that goes while it is
    /// takes the highlight with it (menu_item_leave).
    lit: bool,
    /// menu_item_icon(): whether it draws an icon, and how it is told (`(on: bool)`) that
    /// some row of its menu does
    has_icon: bool,
    set_column: Option<Fire>,
}

#[derive(Clone, Copy, Debug)]
struct MenuEntry {
    me: ItemId,
    column: ItemId,
    /// `(index: int)`
    set_current: Fire,
    /// `(index: int)`: a submenu going back opens it again on that row; None for a menu
    /// that is nobody's submenu
    reopen: Option<Fire>,
    /// `() -> bool`: whether it cascades its submenus (Menu.cascade)
    cascades: Fire,
    /// `(index: int)`: the pointer came to rest on that row (menu_item_hovered)
    hovered: Fire,
}

impl Nav {
    fn menu(&self, me: ItemId) -> Option<MenuEntry> {
        self.menus.iter().rfind(|m| m.me == me).copied()
    }
}

fn menu_of_item(cx: &Cx, e: &MenuItemEntry) -> Option<MenuEntry> {
    let parent = parent_of(&cx.tree, e.item)?;
    cx.nav.menus.iter().find(|m| m.column == parent).copied()
}

/// A MenuItem says it is there: `item` is the row it contributes to its menu's column.
pub fn menu_item_join(cx: &mut Cx, me: ItemId, item: ItemId, set_highlighted: Fire, click: Fire, submenu: Fire, text: Fire) {
    if let Some(&i) = cx.nav.menu_item_at.get(&me) {
        let e = &mut cx.nav.menu_items[i];
        (e.item, e.set_highlighted, e.click, e.submenu, e.text) = (item, set_highlighted, click, submenu, text);
        return;
    }
    cx.nav.menu_item_at.insert(me, cx.nav.menu_items.len());
    cx.nav.menu_items.push(MenuItemEntry { me, item, set_highlighted, click, submenu, text, lit: false, has_icon: false, set_column: None });
}

/// The row says whether it draws an icon before its text, and every row of the same menu is
/// told (`set_column`) whether any of them does: those with none then keep the icon's room,
/// so the rows' texts start in one line -- "Copy" with an icon stood further in than "Paste"
/// without (controls audit 2026-12-31). Said again whenever the row's icon comes or goes.
pub fn menu_item_icon(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, has: bool, set_column: Fire) {
    let Some(&i) = cx.nav.menu_item_at.get(&me) else { return };
    let e = &mut cx.nav.menu_items[i];
    (e.has_icon, e.set_column) = (has, Some(set_column));
    let item = e.item;
    let Some(column) = parent_of(&cx.tree, item) else { return };
    // The rows of one menu are the registered ones under its column. Told from a copy: a
    // setter may lay rows out, never add or drop one.
    let rows: Vec<MenuItemEntry> = cx.nav.menu_items.iter().filter(|o| parent_of(&cx.tree, o.item) == Some(column)).copied().collect();
    let any = rows.iter().any(|o| o.has_icon);
    for o in rows {
        if o.set_column.is_some() {
            call(cx, &mut *d, o.set_column, Call::new().flag(any));
        }
    }
}

pub fn menu_item_leave(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    // The highlighted row going (its Instantiator's list got shorter): the menu is on no
    // row, as a list view is once its current item is removed. Its currentIndex kept
    // naming the row, which no longer existed: Return did nothing and a screen reading
    // currentIndex was told of a row past the end (review 2026-11-23d).
    let Some(i) = cx.nav.menu_item_at.remove(&me) else { return };
    let e = cx.nav.menu_items[i];
    let m = if e.lit { menu_of_item(cx, &e) } else { None };
    cx.nav.menu_items.swap_remove(i);
    if let Some(moved) = cx.nav.menu_items.get(i) {
        cx.nav.menu_item_at.insert(moved.me, i);
    }
    if let Some(m) = m {
        call(cx, d, Some(m.set_current), Call::new().num(-1.0));
    }
}

/// The pointer is over a row: its menu's current row, and the menu hears where it rests.
pub fn menu_item_hovered(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) -> bool {
    let Some(e) = cx.nav.menu_item_at.get(&me).map(|&i| cx.nav.menu_items[i]) else { return false };
    let Some(m) = menu_of_item(cx, &e) else { return false };
    let Some(parent) = parent_of(&cx.tree, e.item) else { return false };
    let i = index_in_row(&cx.tree, parent, e.item);
    if i >= 0 {
        cx.nav.menu_hover_last = Some(m.me);
        // (copied out: set_current may build or drop rows, and a menu with them)
        call(cx, &mut *d, Some(m.set_current), Call::new().num(f64::from(i)));
        call(cx, d, Some(m.hovered), Call::new().num(f64::from(i)));
    }
    true
}

/// A Menu says which column holds its rows and how it is told things.
pub fn menu_join(cx: &mut Cx, me: ItemId, column: ItemId, set_current: Fire, reopen: Option<Fire>, cascades: Fire, hovered: Fire) {
    let m = MenuEntry { me, column, set_current, reopen, cascades, hovered };
    match cx.nav.menus.iter_mut().find(|x| x.me == me) {
        Some(found) => *found = m,
        None => cx.nav.menus.push(m),
    }
}

pub fn menu_leave(cx: &mut Cx, me: ItemId) {
    if cx.nav.menu_hover_last == Some(me) {
        cx.nav.menu_hover_last = None;
    }
    if let Some(i) = cx.nav.menus.iter().position(|m| m.me == me) {
        cx.nav.menus.remove(i);
    }
}

/// The menu's currentIndex changed: every row hears whether it is the one.
pub fn menu_current(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) {
    let Some(m) = cx.nav.menu(me) else { return };
    let places = places_in_row(&cx.tree, m.column);
    // By index: a row told may build or drop one.
    let mut i = 0;
    while i < cx.nav.menu_items.len() {
        let e = cx.nav.menu_items[i];
        if parent_of(&cx.tree, e.item) == Some(m.column) {
            let lit = places.get(&e.item).is_some_and(|&p| p == index);
            cx.nav.menu_items[i].lit = lit;
            call(cx, &mut *d, Some(e.set_highlighted), Call::new().flag(lit));
        }
        i += 1;
    }
}

/// The next row the arrows may land on from `index`, going `by` (1 down, -1 up; from -1,
/// the first or the last): a registered MenuItem (a separator is not), shown and enabled.
/// -1 when there is none.
pub fn menu_step(cx: &Cx, me: ItemId, index: i32, by: i32) -> i32 {
    let Some(m) = cx.nav.menu(me) else { return -1 };
    if by == 0 {
        return -1;
    }
    // The column's layout children, in order: what the index counts.
    let rows = kids_of(&cx.tree, m.column);
    let n = rows.len() as i32;
    // The rows that are MenuItems, looked up rather than looked for.
    let items: std::collections::HashSet<ItemId> = cx.nav.menu_items.iter().filter(|e| parent_of(&cx.tree, e.item) == Some(m.column)).map(|e| e.item).collect();
    let mut i = index;
    for _ in 0..n {
        i = if i < 0 {
            if by > 0 { 0 } else { n - 1 }
        } else {
            ((i + by) % n + n) % n
        };
        let row = rows[i as usize];
        if cx.tree.get(row).is_some_and(|r| r.visible && r.enabled) && items.contains(&row) {
            return i;
        }
    }
    -1
}

/// The entry of the row `index` of a menu's column.
fn menu_row(cx: &Cx, m: &MenuEntry, index: i32) -> Option<MenuItemEntry> {
    if index < 0 {
        return None;
    }
    cx.nav.menu_items.iter().find(|e| parent_of(&cx.tree, e.item) == Some(m.column) && index_in_row(&cx.tree, m.column, e.item) == index).copied()
}

/// What a tap on the row `index` does.
pub fn menu_trigger(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) {
    let Some(m) = cx.nav.menu(me) else { return };
    if let Some(e) = menu_row(cx, &m, index) {
        call(cx, d, Some(e.click), Call::new());
    }
}

/// Whether the row `index` opens a submenu.
pub fn menu_row_submenu(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) -> bool {
    let Some(m) = cx.nav.menu(me) else { return false };
    match menu_row(cx, &m, index) {
        Some(e) => call(cx, d, Some(e.submenu), Call::new()).ret_bool(),
        None => false,
    }
}

/// The label of the row `index`, its `&` and all: what a typed letter is looked for in. ""
/// for a row that cannot be picked (a separator, one that is disabled or hidden) and past
/// the end.
pub fn menu_row_text(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) -> String {
    let Some(m) = cx.nav.menu(me) else { return String::new() };
    match menu_row(cx, &m, index) {
        Some(e) if cx.tree.get(e.item).is_some_and(|r| r.visible && r.enabled) => call(cx, d, Some(e.text), Call::new()).ret_text,
        _ => String::new(),
    }
}

/// A pick from the keyboard: a submenu it opens starts on its first row.
pub fn menu_key_trigger(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) {
    // Set only for the length of the pick: the click runs the row's onTriggered, which
    // opens its submenu there and then.
    cx.nav.menu_key_opening = true;
    menu_trigger(cx, d, me, index);
    cx.nav.menu_key_opening = false;
}

pub fn menu_key_opening(cx: &Cx) -> bool {
    cx.nav.menu_key_opening
}

/// The menu whose row `opener` is (or is inside), and that row.
fn menu_of_opener(cx: &Cx, opener: Option<ItemId>) -> Option<(MenuEntry, ItemId)> {
    let mut at = opener;
    while let Some(it) = at {
        let parent = parent_of(&cx.tree, it);
        if let Some(m) = parent.and_then(|p| cx.nav.menus.iter().find(|m| m.column == p)) {
            return Some((*m, it));
        }
        at = parent;
    }
    None
}

/// Whether `opener` is a row of a menu that can be gone back to (a submenu's opener).
pub fn menu_in_menu(cx: &Cx, opener: Option<ItemId>) -> bool {
    let mut at = opener;
    while let Some(it) = at {
        let parent = parent_of(&cx.tree, it);
        if parent.is_some_and(|p| cx.nav.menus.iter().any(|m| m.column == p && m.reopen.is_some())) {
            return true;
        }
        at = parent;
    }
    false
}

/// Whether the menu `opener` is a row of cascades its submenus: 1 yes, 0 no, -1 when it is
/// no menu's row.
pub fn menu_cascades(cx: &mut Cx, d: Dispatch<'_>, opener: Option<ItemId>) -> i32 {
    match menu_of_opener(cx, opener) {
        Some((m, _)) => i32::from(call(cx, d, Some(m.cascades), Call::new()).ret_bool()),
        None => -1,
    }
}

/// The cascaded submenus of the other rows of `opener`'s menu close.
pub fn menu_close_sibling_cascades(cx: &mut Cx, d: Dispatch<'_>, opener: Option<ItemId>) {
    let Some((m, row)) = menu_of_opener(cx, opener) else { return };
    // The column's rows as they are now: a closing runs handlers.
    let others: Vec<ItemId> = (0..cx.tree.child_count(m.column)).filter_map(|i| cx.tree.child_at(m.column, i)).filter(|&k| k != row).collect();
    for r in others {
        crate::popup::close_cascades_in(cx, &mut *d, r);
    }
}

/// The hover delay of a menu ran out with the pointer on its row `index`: the other rows'
/// submenus close, and that row opens its own, as its click would.
pub fn menu_hover_settle(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, index: i32) {
    // The pointer went on into another menu since this delay started -- the submenu it
    // was making for, across this menu's other rows.
    if cx.nav.menu_hover_last != Some(me) {
        return;
    }
    let Some(m) = cx.nav.menu(me) else { return };
    if !call(cx, &mut *d, Some(m.cascades), Call::new()).ret_bool() {
        return;
    }
    let column = m.column;
    let (mut rested, mut others) = (None, Vec::new());
    for (i, it) in kids_of(&cx.tree, column).into_iter().enumerate() {
        if index >= 0 && i as i32 == index {
            rested = Some(it);
        } else {
            others.push(it);
        }
    }
    // Another row's submenu goes, as a desktop's does when the pointer rests on a row of
    // the menu it came from.
    for r in others {
        crate::popup::close_cascades_in(cx, &mut *d, r);
    }
    let Some(rested) = rested else { return };
    if !cx.tree.get(rested).is_some_and(|r| r.visible && r.enabled) || crate::popup::cascade_open_in(cx, rested) {
        return;
    }
    // The row rested on opens its submenu, as its click would.
    let mut i = 0;
    while i < cx.nav.menu_items.len() {
        let e = cx.nav.menu_items[i];
        i += 1;
        if e.item == rested && call(cx, &mut *d, Some(e.submenu), Call::new()).ret_bool() {
            call(cx, d, Some(e.click), Call::new());
            return;
        }
    }
}

/// Back from a submenu: the menu `opener` is a row of opens again, on that row. Says
/// whether there was one.
pub fn menu_back(cx: &mut Cx, d: Dispatch<'_>, opener: Option<ItemId>) -> bool {
    // The row is a child of its menu's column; `opener` is the row or something inside it.
    let mut at = opener;
    while let Some(it) = at {
        let parent = parent_of(&cx.tree, it);
        if let Some(m) = parent.and_then(|p| cx.nav.menus.iter().find(|m| m.column == p && m.reopen.is_some()).copied()) {
            let i = index_in_row(&cx.tree, m.column, it);
            call(cx, d, m.reopen, Call::new().num(f64::from(i)));
            return true;
        }
        at = parent;
    }
    false
}

// ---- StackView ------------------------------------------------------------------

/// StackView attached signals on a page -- `StackView.onActivated`,
/// `onDeactivated` and `onRemoved` -- which rdilc wires to the item the page is on the
/// stack as ([`stack_page_hook`]). They fire as push, pop and replace change the stack
/// (at the call, not after the slide: a page's work should not wait for an animation),
/// from the handler that moved it, so inside the frame.
pub const STACK_ACTIVATED: i32 = 0;
/// it stopped being the top page
pub const STACK_DEACTIVATED: i32 = 1;
/// it left the stack (popped or replaced)
pub const STACK_REMOVED: i32 = 2;

/// What pushEnter, pushExit, popEnter and popExit say: one property of the page,
/// animated from `from` to `to` over `ms` (dp for x and y, 0..1 for opacity, a factor for
/// scale, degrees for rotation). prop 0 is a role nobody wrote.
#[derive(Clone, Copy, Debug)]
struct Move {
    /// 0 none, 1 opacity, 2 x, 3 y, 4 scale, 5 rotation
    prop: u8,
    easing: i32,
    from: f32,
    to: f32,
    ms: f32,
}

impl Default for Move {
    fn default() -> Move {
        Move { prop: 0, easing: 0, from: 0.0, to: 1.0, ms: 250.0 }
    }
}

/// The pages on one StackView's stack, bottom first, each as the item it contributes to
/// the view. Nothing here owns a page: every one of them belongs to the component that
/// wrote it (but `made`).
#[derive(Clone, Debug)]
struct StackEntry {
    owner: ItemId,
    pages: Vec<ItemId>,
    /// The view's box, which holds the pages written inside it and those another view's
    /// pages were moved into (stack_push).
    pane: Option<ItemId>,
    /// The page on its way out while a pop or a replace slides, which is no longer on the
    /// stack but still drawn.
    leaving: Option<ItemId>,
    /// Which way the last move went: 1 pushing (the new page comes in from the trailing
    /// edge), -1 popping (the old one leaves that way).
    dir: f32,
    /// stack_pop_to_quiet()'s new top, not yet told it is up (see there).
    quiet: Option<ItemId>,
    /// pushEnter, pushExit, popEnter and popExit, in that order. With none of the four
    /// written the move is the slide.
    moves: [Move; 4],
    custom: bool,
    /// Pages the stack made itself -- `push(SettingsPage, { ... })`, a page by its
    /// component's name -- each destroyed once it is off the stack and out of the
    /// picture: the page, and the handle of what was made.
    made: Vec<(ItemId, Option<ItemId>)>,
    /// The slide in fast frames (stack_fast_slide): how far it is, as the control's
    /// `slide` says (`() -> real`), its animation, and which way the box reads (mirrored)
    /// when the pages were last placed.
    slide: Option<Fire>,
    slide_anim: Option<crate::animation::AnimId>,
    mirrored: bool,
    /// How this view pops itself when the back key reaches it: `() -> bool`. A pop is a
    /// transition, not just a change to the list here.
    pop: Option<Fire>,
    /// What the view runs when another view took one of its pages: it reads its depth
    /// again and places what is left. `()`
    changed: Option<Fire>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct StackPageHook {
    page: ItemId,
    event: i32,
    f: Fire,
}

fn stack_find(cx: &Cx, owner: ItemId) -> Option<usize> {
    cx.nav.stacks.iter().position(|s| s.owner == owner)
}

/// The view's entry, made when it has none (DIL's stack_for).
fn stack_ix(cx: &mut Cx, owner: ItemId) -> usize {
    if let Some(i) = stack_find(cx, owner) {
        return i;
    }
    cx.nav.stacks.push(StackEntry { owner, pages: Vec::new(), pane: None, leaving: None, dir: 1.0, quiet: None, moves: [Move::default(); 4], custom: false, made: Vec::new(), slide: None, slide_anim: None, mirrored: false, pop: None, changed: None });
    cx.nav.stacks.len() - 1
}

/// Which page keys may reach: the top one only (item.rs KeysGate; DIL's keys_gate asks
/// the stack each time, this is written whenever the pages change).
fn stack_gate(cx: &mut Cx, i: usize) {
    let s = &cx.nav.stacks[i];
    if let Some(pane) = s.pane {
        let top = s.pages.last().copied();
        if let Some(n) = cx.tree.get_mut(pane) {
            n.keys_gate = crate::item::KeysGate::Top(top);
        }
    }
}

/// As big as the box, on both axes: what a container that shows one child at a time gives
/// that child, whatever the child says for itself.
fn fill_box(t: &mut Tree, it: ItemId) {
    let Some(n) = t.get_mut(it) else { return };
    (n.w_mode, n.h_mode) = (SizeMode::Fill, SizeMode::Fill);
    (n.w_frac, n.w_off, n.h_frac, n.h_off) = (0.0, 0.0, 0.0, 0.0);
    t.relayout(it);
}

/// Pages a stack made for a push by name that are off it and no longer sliding out: taken
/// out of the box and destroyed.
fn drop_made_pages(cx: &mut Cx) {
    for si in 0..cx.nav.stacks.len() {
        let mut i = cx.nav.stacks[si].made.len();
        while i > 0 {
            i -= 1;
            let s = &cx.nav.stacks[si];
            let (page, made) = s.made[i];
            if s.leaving == Some(page) || s.pages.contains(&page) {
                continue;
            }
            cx.tree.take_out(page);
            if cx.tree.valid_handle(made) {
                cx.tree.destroy_instance(made);
            }
            cx.nav.stacks[si].made.remove(i);
        }
    }
}

/// After any stack changed: what a Navigator hears. From a copy: a watcher may unwatch,
/// or a page it destroys take a view with it.
fn stacks_changed(cx: &mut Cx, d: Dispatch<'_>) {
    drop_made_pages(cx);
    if cx.nav.stack_watchers.is_empty() {
        return;
    }
    for (_, f) in cx.nav.stack_watchers.clone() {
        call(cx, &mut *d, Some(f), Call::new());
    }
}

/// What a Navigator needs of the stacks it manages: `f` after any stack changed -- a push,
/// a pop, a page taken by another view, a slide that finished taking a page out of the
/// picture, a view gone. One watcher per `ctx`; stack_unwatch() forgets it.
pub fn stack_watch(cx: &mut Cx, ctx: ItemId, f: Fire) {
    match cx.nav.stack_watchers.iter_mut().find(|w| w.0 == ctx) {
        Some(w) => w.1 = f,
        None => cx.nav.stack_watchers.push((ctx, f)),
    }
}

pub fn stack_unwatch(cx: &mut Cx, ctx: ItemId) {
    cx.nav.stack_watchers.retain(|w| w.0 != ctx);
}

/// A page created into the stack's box for a push by name: the stack owns it from now on,
/// and destroys it once it has been popped and has slid out.
pub fn stack_adopt(cx: &mut Cx, owner: ItemId, page: ItemId, made: Option<ItemId>) {
    let i = stack_ix(cx, owner);
    cx.nav.stacks[i].made.push((page, made));
}

pub fn stack_drop(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId) {
    let Some(i) = stack_find(cx, owner) else { return };
    let s = cx.nav.stacks.remove(i);
    if let Some(n) = s.pane.and_then(|p| cx.tree.get_mut(p)) {
        n.keys_gate = crate::item::KeysGate::Off;
    }
    stacks_changed(cx, d);
}

/// Wires one of a page's StackView handlers: `f` runs when `event` happens to `page`.
/// The component that wrote the handler unhooks it when it goes.
pub fn stack_page_hook(cx: &mut Cx, page: ItemId, event: i32, f: Fire) {
    let h = StackPageHook { page, event, f };
    match cx.nav.stack_hooks.iter_mut().find(|x| x.f == f) {
        Some(x) => *x = h,
        None => cx.nav.stack_hooks.push(h),
    }
}

pub fn stack_page_unhook(cx: &mut Cx, f: Fire) {
    cx.nav.stack_hooks.retain(|x| x.f != f);
}

/// Every hook for this page and event, from a copy: a handler may push or pop again, or a
/// page may go away with its hook.
fn stack_fire(cx: &mut Cx, d: Dispatch<'_>, page: Option<ItemId>, event: i32) {
    let Some(page) = page else { return };
    for h in cx.nav.stack_hooks.clone() {
        if h.page == page && h.event == event && cx.nav.stack_hooks.contains(&h) {
            call(cx, &mut *d, Some(h.f), Call::new());
        }
    }
}

/// A page written inside another StackView, pushed here: it comes off that view's stack --
/// what a script asks for with pop() before the push -- and its item moves into this view's
/// box (ParentChange's move_item), so it is laid out, drawn and tapped here from now on.
/// The view it left is told, so its depth and what it shows follow. Nothing is created or
/// destroyed.
fn take_from_other_stack(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, page: ItemId) {
    let here = stack_ix(cx, owner);
    let Some(pane) = cx.nav.stacks[here].pane else { return };
    if parent_of(&cx.tree, page) == Some(pane) {
        return;
    }
    let mut tell: Option<(ItemId, Option<Fire>)> = None;
    for ei in 0..cx.nav.stacks.len() {
        let e = &mut cx.nav.stacks[ei];
        if e.owner == owner {
            continue;
        }
        let Some(i) = e.pages.iter().position(|&p| p == page) else { continue };
        let other = e.owner;
        e.pages.remove(i);
        if e.leaving == Some(page) {
            e.leaving = None;
        }
        let was_top = !e.pages.is_empty() && i == e.pages.len();
        stack_gate(cx, ei);
        stack_fire(cx, &mut *d, Some(page), STACK_REMOVED);
        if was_top {
            let top = stack_find(cx, other).and_then(|k| cx.nav.stacks[k].pages.last().copied());
            stack_fire(cx, &mut *d, top, STACK_ACTIVATED);
        }
        tell = Some((other, stack_find(cx, other).and_then(|k| cx.nav.stacks[k].changed)));
        break;
    }
    cx.tree.move_item(page, pane, -1);
    if let Some((_, f)) = tell {
        call(cx, d, f, Call::new());
    }
}

fn stack_push_(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, page: Option<ItemId>) -> bool {
    let Some(page) = page else { return false };
    take_from_other_stack(cx, d, owner, page);
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    if s.pages.last() == Some(&page) {
        return false; // already on top: pushing it again would show it twice
    }
    // A page already further down comes up rather than appearing twice, which is the only
    // sane answer when the pages are a fixed set of elements.
    rdil_core::vecmap::remove_all(&mut s.pages, page);
    s.pages.push(page);
    s.leaving = None;
    s.dir = 1.0;
    stack_gate(cx, i);
    true
}

/// What the control's own functions do. Each says whether anything changed, so the
/// control only runs a transition when something moved.
///
/// A page written inside another StackView may be pushed (or replaced in) here: it comes
/// off that view's stack and its item moves into this view's box.
pub fn stack_push(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, page: Option<ItemId>) -> bool {
    // Which page stops being the top, so it can be told after the move.
    let i = stack_ix(cx, owner);
    let was = cx.nav.stacks[i].pages.last().copied();
    // stack_pop_to_quiet()'s top: never told it came up
    let quiet = was.is_some() && cx.nav.stacks[i].quiet == was;
    if !stack_push_(cx, &mut *d, owner, page) {
        return false;
    }
    let i = stack_ix(cx, owner);
    cx.nav.stacks[i].quiet = None;
    if !quiet {
        stack_fire(cx, &mut *d, was, STACK_DEACTIVATED);
    }
    stack_fire(cx, &mut *d, page, STACK_ACTIVATED);
    stacks_changed(cx, d);
    true
}

pub fn stack_pop(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId) -> bool {
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    if s.pages.len() < 2 {
        return false; // the first page is never popped
    }
    let gone = s.pages.pop();
    s.leaving = gone;
    s.dir = -1.0;
    let top = s.pages.last().copied();
    stack_gate(cx, i);
    stack_fire(cx, &mut *d, gone, STACK_DEACTIVATED);
    stack_fire(cx, &mut *d, gone, STACK_REMOVED);
    stack_fire(cx, &mut *d, top, STACK_ACTIVATED);
    stacks_changed(cx, d);
    true
}

pub fn stack_replace(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, page: Option<ItemId>) -> bool {
    let Some(page) = page else { return false };
    take_from_other_stack(cx, &mut *d, owner, page);
    let i = stack_ix(cx, owner);
    if cx.nav.stacks[i].pages.is_empty() {
        return stack_push(cx, d, owner, Some(page));
    }
    let s = &mut cx.nav.stacks[i];
    if s.pages.last() == Some(&page) {
        return false;
    }
    let gone = s.pages.pop();
    s.leaving = gone;
    rdil_core::vecmap::remove_all(&mut s.pages, page);
    s.pages.push(page);
    s.dir = 1.0;
    stack_gate(cx, i);
    stack_fire(cx, &mut *d, gone, STACK_DEACTIVATED);
    stack_fire(cx, &mut *d, gone, STACK_REMOVED);
    stack_fire(cx, &mut *d, Some(page), STACK_ACTIVATED);
    stacks_changed(cx, d);
    true
}

/// insertItem(index, item): `page` at `index` on the stack, bottom first --
/// the top when `index` is past it or negative -- taken off the stack if it was already on
/// it, and from another view if it was there. Only a page that lands on top is told it is
/// activated. No transition.
pub fn stack_insert(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, index: i32, page: Option<ItemId>) -> bool {
    let Some(page) = page else { return false };
    take_from_other_stack(cx, &mut *d, owner, page);
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    // The top before the page moves: re-inserting the top itself lower down makes the
    // page under it the top, and both are told.
    let was = s.pages.last().copied();
    rdil_core::vecmap::remove_all(&mut s.pages, page);
    let at = if index < 0 || index as usize > s.pages.len() { s.pages.len() } else { index as usize };
    s.pages.insert(at, page);
    s.leaving = None;
    s.dir = 1.0;
    let top = s.pages.last().copied();
    stack_gate(cx, i);
    if top != was {
        stack_fire(cx, &mut *d, was, STACK_DEACTIVATED);
        stack_fire(cx, &mut *d, top, STACK_ACTIVATED);
    }
    stacks_changed(cx, d);
    true
}

/// The initial page: the one given, or the first written inside when none was. Said once,
/// when the view is built; it never runs a transition.
pub fn stack_init(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, pane: ItemId, initial: Option<ItemId>) {
    let i = stack_ix(cx, owner);
    cx.nav.stacks[i].pane = Some(pane);
    stack_gate(cx, i);
    if !cx.nav.stacks[i].pages.is_empty() {
        return;
    }
    let Some(initial) = initial.or_else(|| kids_of(&cx.tree, pane).first().copied()) else { return };
    let s = &mut cx.nav.stacks[i];
    s.pages.push(initial);
    s.leaving = None;
    s.dir = 1.0;
    stack_gate(cx, i);
    stack_fire(cx, &mut *d, Some(initial), STACK_ACTIVATED);
    stacks_changed(cx, d);
}

/// Back and Escape pop the newest stack that has anywhere to go back to (DIL's
/// kBackRankStack: after a popup and a swiped row; swipe.rs take_back_key asks).
pub(crate) fn stack_pop_topmost(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    // By index, read again each time round: a pop may drop a stack.
    let mut i = cx.nav.stacks.len();
    while i > 0 {
        if i <= cx.nav.stacks.len()
            && let Some(pop) = cx.nav.stacks[i - 1].pop
            && call(cx, &mut *d, Some(pop), Call::new()).ret_bool()
        {
            return true;
        }
        i -= 1;
    }
    false
}

/// The back key: said once by each view, which hands over how it pops itself. The newest
/// view is asked first among several.
pub fn stack_hook_back(cx: &mut Cx, owner: ItemId, pop: Fire) {
    let i = stack_ix(cx, owner);
    cx.nav.stacks[i].pop = Some(pop);
}

/// The view it left runs what it said here when another view took one of its pages, so
/// its depth and its pages follow.
pub fn stack_hook_changed(cx: &mut Cx, owner: ItemId, changed: Fire) {
    let i = stack_ix(cx, owner);
    cx.nav.stacks[i].changed = Some(changed);
}

/// Where `page` is on the view's stack, bottom first, or -1.
pub fn stack_index_of(cx: &mut Cx, owner: ItemId, page: Option<ItemId>) -> i32 {
    let i = stack_ix(cx, owner);
    page.and_then(|p| cx.nav.stacks[i].pages.iter().position(|&x| x == p)).map_or(-1, |k| k as i32)
}

/// The page at `index`, bottom first (get()).
pub fn stack_at(cx: &Cx, owner: ItemId, index: i32) -> Option<ItemId> {
    let s = &cx.nav.stacks[stack_find(cx, owner)?];
    if index >= 0 { s.pages.get(index as usize).copied() } else { None }
}

/// clear(): every page off the stack, the first too, with no transition; each is
/// told it is deactivated (the top) and removed. Says whether there was anything to take
/// off.
pub fn stack_clear(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId) -> bool {
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    if s.pages.is_empty() {
        return false;
    }
    let gone = std::mem::take(&mut s.pages);
    s.leaving = None;
    s.dir = -1.0;
    stack_gate(cx, i);
    stack_fire(cx, &mut *d, gone.last().copied(), STACK_DEACTIVATED);
    for &g in gone.iter().rev() {
        stack_fire(cx, &mut *d, Some(g), STACK_REMOVED);
    }
    stacks_changed(cx, d);
    true
}

/// The pages above `index` off the stack, the top one to slide out; what stack_pop_to()
/// and its quiet form share. The pages that went, bottom first.
fn stack_cut(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, index: i32, quiet: bool) -> bool {
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    if index < 0 || index >= s.pages.len() as i32 - 1 {
        return false;
    }
    let gone = s.pages.split_off(index as usize + 1);
    s.leaving = gone.last().copied(); // the top slides out; those under it just go
    s.dir = -1.0;
    if quiet {
        s.quiet = s.pages.last().copied();
    }
    stack_gate(cx, i);
    stack_fire(cx, &mut *d, gone.last().copied(), STACK_DEACTIVATED);
    for &g in gone.iter().rev() {
        stack_fire(cx, &mut *d, Some(g), STACK_REMOVED);
    }
    true
}

/// popToIndex(index): the pages above `index` off the stack, the top one
/// sliding out as a pop does; `index` past the top or below 0 does nothing. Says whether
/// anything moved.
pub fn stack_pop_to(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, index: i32) -> bool {
    if !stack_cut(cx, &mut *d, owner, index, false) {
        return false;
    }
    // A Removed handler may have emptied this stack (its view went away).
    let top = stack_find(cx, owner).and_then(|i| cx.nav.stacks[i].pages.last().copied());
    stack_fire(cx, &mut *d, top, STACK_ACTIVATED);
    stacks_changed(cx, d);
    true
}

/// A Navigator's `reload`: the page off its stack and straight back on with the slide,
/// which must not tell the page beneath it that it came up and went down again inside one
/// call. Pops as stack_pop_to() does but does not fire Activated on the new top, and
/// remembers it; the next stack_push() on this stack does not fire Deactivated on it
/// either.
pub fn stack_pop_to_quiet(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, index: i32) -> bool {
    if !stack_cut(cx, &mut *d, owner, index, true) {
        return false;
    }
    stacks_changed(cx, d);
    true
}

/// Tells the remembered page it is the top after all when no push followed (the page went
/// to another stack), and forgets it.
pub fn stack_quiet_end(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId) {
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    let q = s.quiet.take();
    if q.is_some() && s.pages.last().copied() == q {
        stack_fire(cx, d, q, STACK_ACTIVATED);
    }
}

pub fn stack_top(cx: &Cx, owner: ItemId) -> Option<ItemId> {
    cx.nav.stacks[stack_find(cx, owner)?].pages.last().copied()
}

pub fn stack_depth(cx: &Cx, owner: ItemId) -> i32 {
    stack_find(cx, owner).map_or(0, |i| cx.nav.stacks[i].pages.len() as i32)
}

/// Whether the view has its box -- where pages are placed and created -- yet: a Navigator
/// holds a route until it has (DIL's `stack_for(s).box != nullptr`).
pub fn stack_built(cx: &Cx, owner: ItemId) -> bool {
    stack_find(cx, owner).is_some_and(|i| cx.nav.stacks[i].pane.is_some())
}

/// The view's box: what a page made for a route is created into.
pub fn stack_box(cx: &Cx, owner: ItemId) -> Option<ItemId> {
    cx.nav.stacks[stack_find(cx, owner)?].pane
}

/// The page sliding out of the view right now.
pub fn stack_leaving(cx: &Cx, owner: ItemId) -> Option<ItemId> {
    cx.nav.stacks[stack_find(cx, owner)?].leaving
}

/// Whether the view and everything holding it are shown.
pub fn stack_shown(cx: &Cx, owner: ItemId) -> bool {
    let Some(mut it) = stack_find(cx, owner).and_then(|i| cx.nav.stacks[i].pane) else { return false };
    loop {
        let Some(n) = cx.tree.get(it) else { return true };
        if !n.visible {
            return false;
        }
        match n.parent {
            Some(p) => it = p,
            None => return true,
        }
    }
}

/// What the back key does to this view -- its own pop, with the transition -- asked
/// directly. False when it had nothing to pop.
pub fn stack_back(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId) -> bool {
    let pop = stack_find(cx, owner).and_then(|i| cx.nav.stacks[i].pop);
    pop.is_some() && call(cx, d, pop, Call::new()).ret_bool()
}

/// Says one role's transition; the control does it for each of the four it was given.
/// `role` is 0 pushEnter, 1 pushExit, 2 popEnter, 3 popExit.
pub fn stack_move(cx: &mut Cx, owner: ItemId, role: i32, prop: i32, from: f32, to: f32, ms: f32, easing: i32) {
    if !(0..=3).contains(&role) {
        return;
    }
    let i = stack_ix(cx, owner);
    let s = &mut cx.nav.stacks[i];
    s.moves[role as usize] = Move { prop: prop as u8, easing, from, to, ms };
    s.custom = s.moves.iter().any(|m| m.prop != 0);
}

/// How long the move that was just started runs: the longest of the two roles it plays,
/// in ms, or 0 when the stack has no transitions of its own and the slide is used.
pub fn stack_move_ms(cx: &Cx, owner: ItemId) -> f32 {
    let Some(s) = stack_find(cx, owner).map(|i| &cx.nav.stacks[i]) else { return 0.0 };
    if !s.custom {
        return 0.0;
    }
    let (a, b) = if s.dir > 0.0 { (s.moves[0], s.moves[1]) } else { (s.moves[2], s.moves[3]) };
    let mut ms = 0.0f32;
    if a.prop != 0 && a.ms > ms {
        ms = a.ms;
    }
    if b.prop != 0 && b.ms > ms {
        ms = b.ms;
    }
    ms
}

/// One page's property at progress k (0..1) of its own role's duration; the end value
/// once the move is over, so a page that is shown again starts clean.
fn apply_move(t: &mut Tree, it: ItemId, m: &Move, elapsed_ms: f32, px: f32) {
    if m.prop == 0 {
        return;
    }
    let p = if m.ms <= 0.0 || elapsed_ms >= m.ms { 1.0 } else { elapsed_ms / m.ms };
    let v = m.from + (m.to - m.from) * crate::easing::ease(&crate::easing::EasingCurve::of(crate::easing::Easing::from_number(m.easing)), p);
    let Some(n) = t.get_mut(it) else { return };
    match m.prop {
        1 => n.opacity = v,
        2 => n.x = v * px,
        3 => n.y = v * px,
        4 => n.scale = v,
        5 => n.rotation = v,
        _ => {}
    }
}

/// What a role's property goes back to when the page is not part of a move: a finished
/// transition leaves nothing behind.
fn rest_move(t: &mut Tree, it: ItemId, m: &Move) {
    let Some(n) = t.get_mut(it) else { return };
    match m.prop {
        1 => n.opacity = 1.0,
        2 => n.x = 0.0,
        3 => n.y = 0.0,
        4 => n.scale = 1.0,
        5 => n.rotation = 0.0,
        _ => {}
    }
}

/// Places the pages inside `pane`: the top one, the one beneath it and the one leaving,
/// and nothing else. `k` is how far the transition has got, 0 to 1, and 1 puts the top
/// page exactly over the box. Every page is sized to the box, as StackView sizes its
/// items. `mirrored`: right to left, where the trailing edge the slide comes in from is
/// the left-hand one.
///
/// The pages' drawn fields before and after: the box is drawn anew only when a page was
/// shown, hidden, moved, faded, scaled or turned -- this runs on every layout pass and
/// writes them all every time.
pub fn stack_place(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, pane: ItemId, k: f32, total_ms: f32, mirrored: bool) {
    let seen = |t: &Tree, it: ItemId| t.get(it).map(|n| (n.visible, n.x, n.y, n.z, n.opacity, n.scale, n.rotation));
    let was: Vec<_> = kids_of(&cx.tree, pane).into_iter().map(|it| (it, seen(&cx.tree, it))).collect();
    stack_place_pages(cx, d, owner, pane, k, total_ms, mirrored);
    if was.iter().any(|&(it, s)| seen(&cx.tree, it) != s) {
        cx.tree.repaint(pane);
    }
}

/// The page the slide moves: coming in when pushing, going out when popping. Which page
/// does not depend on how far the slide is, so the targets are named right even before
/// the slide's first step has written it. None when the stack plays transitions of its
/// own.
fn sliding_page(s: &StackEntry) -> Option<ItemId> {
    if s.custom || s.pane.is_none() {
        return None;
    }
    if s.dir > 0.0 { s.pages.last().copied() } else { s.leaving }
}

/// The slide as a fast animation ("Fast frames"): `anim` (the control's slide animation)
/// moves the page coming in or going out by its x alone in the frames between, with what
/// it drew moved as it is; the frame that ends it places the pages as stack_place()
/// always has. `value` reads the control's `slide`. Not for a stack with transitions of
/// its own (custom).
pub fn stack_fast_slide(cx: &mut Cx, owner: ItemId, anim: crate::animation::AnimId, value: Fire) {
    let i = stack_ix(cx, owner);
    (cx.nav.stacks[i].slide, cx.nav.stacks[i].slide_anim) = (Some(value), Some(anim));
    cx.tree.anim_set_fast_native(anim, 8);
}

/// At the top of each full frame: every running slide names the page it moves now.
pub(crate) fn stack_fast_refresh(cx: &mut Cx) {
    for i in 0..cx.nav.stacks.len() {
        let s = &cx.nav.stacks[i];
        let (Some(anim), Some(_)) = (s.slide_anim, s.slide) else { continue };
        if !cx.tree.anim_running(anim) {
            continue;
        }
        let page = sliding_page(s);
        cx.tree.anim_fast_native_items(anim, page.as_slice());
    }
}

/// After a fast-frame step of `anim`: the page it names goes where the slide has got to.
pub(crate) fn stack_fast_apply(cx: &mut Cx, d: Dispatch<'_>, anim: crate::animation::AnimId) {
    let Some(i) = cx.nav.stacks.iter().position(|s| s.slide_anim == Some(anim)) else { return };
    let (owner, slide) = (cx.nav.stacks[i].owner, cx.nav.stacks[i].slide);
    let k = call(cx, d, slide, Call::new()).ret as f32;
    let Some(s) = stack_find(cx, owner).map(|i| &cx.nav.stacks[i]) else { return };
    let (Some(page), Some(pane)) = (sliding_page(s), s.pane) else { return };
    let w = if s.mirrored { -cx.tree.frame(pane).w } else { cx.tree.frame(pane).w };
    let x = if s.dir > 0.0 { (1.0 - k) * w } else { k * w };
    if let Some(n) = cx.tree.get_mut(page) {
        n.x = x; // no layout: a fast frame moves what it drew
    }
    cx.tree.fast_touch(page);
}

fn stack_place_pages(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId, pane: ItemId, k: f32, total_ms: f32, mirrored: bool) {
    let i = stack_ix(cx, owner);
    cx.nav.stacks[i].mirrored = mirrored;
    let px = crate::screen::metrics(cx).device_pixel_ratio;
    let t = &mut cx.tree;
    let s = &mut cx.nav.stacks[i];
    let w = if mirrored { -t.frame(pane).w } else { t.frame(pane).w };
    let moving = k < 1.0;

    let top = s.pages.last().copied();
    let under = if s.pages.len() >= 2 { Some(s.pages[s.pages.len() - 2]) } else { None };

    // Everything is out of the picture unless it is one of the two or three pages this
    // move is about. The box paints its pages in the order they were written, so the page
    // that must be in front is lifted with z: a page written before the one it is pushed
    // over was drawn under it for the whole slide, then cut in.
    for it in kids_of(t, pane) {
        if let Some(n) = t.get_mut(it) {
            n.visible = false;
            n.z = 0.0;
        }
        fill_box(t, it);
        if s.custom {
            for m in &s.moves {
                rest_move(t, it, m);
            }
        }
    }
    // one page shown where the box puts it
    let show = |t: &mut Tree, it: ItemId, x: f32, z: Option<f32>| {
        if let Some(n) = t.get_mut(it) {
            n.visible = true;
            (n.x, n.y) = (x, 0.0);
            if let Some(z) = z {
                n.z = z;
            }
        }
    };

    // The stack's own transitions (pushEnter and the rest): each page a move is
    // about is placed where the box puts it and one property runs.
    if s.custom && total_ms > 0.0 {
        let elapsed = k * total_ms;
        let push = s.dir > 0.0;
        let (enter, exit) = if push { (s.moves[0], s.moves[1]) } else { (s.moves[2], s.moves[3]) };
        let gone = if !moving {
            None
        } else if push {
            s.leaving.or(under)
        } else {
            s.leaving
        };
        if let Some(top) = top {
            show(t, top, 0.0, Some(if push { 1.0 } else { 0.0 }));
            if moving {
                apply_move(t, top, &enter, elapsed, px);
            }
        }
        if let Some(gone) = gone {
            show(t, gone, 0.0, Some(if push { 0.0 } else { 1.0 }));
            apply_move(t, gone, &exit, elapsed, px);
            // An exit that has finished before the entry has: gone.
            if exit.prop != 0 && elapsed >= exit.ms {
                t.n(gone).visible = false;
            }
        }
        if !moving && s.leaving.is_some() {
            s.leaving = None;
            stacks_changed(cx, d); // the page that went is out of the picture now
        }
        return;
    }

    if s.dir > 0.0 {
        // Pushing: the new page comes in from the trailing edge over the one it was
        // pushed onto, which stays where it is.
        if let Some(top) = top {
            show(t, top, if moving { (1.0 - k) * w } else { 0.0 }, Some(1.0));
        }
        if let Some(below) = if moving { s.leaving.or(under) } else { None } {
            show(t, below, 0.0, None);
        }
    } else {
        // Popping: the page that left slides out the same way, uncovering the one
        // beneath.
        if let Some(top) = top {
            show(t, top, 0.0, None);
        }
        if let Some(leaving) = s.leaving.filter(|_| moving) {
            show(t, leaving, k * w, Some(1.0));
        }
    }

    if !moving && s.leaving.is_some() {
        s.leaving = None;
        stacks_changed(cx, d); // the page that went is out of the picture now
    }

    // Where each page goes, and whether it shows, was written above; the box places them
    // again (fill_box() marked each for measuring).
    cx.tree.rearrange(pane);
}

// ---- the panes of a SplitView --------------------------------------------------

#[derive(Clone, Debug)]
struct SplitEntry {
    owner: ItemId,
    /// px along the axis, one per pane
    size: Vec<f32>,
    ready: bool,
    /// The handle being dragged, the pane on its other side (the next SHOWN one, which a
    /// hidden pane between is not), and the two panes' sizes when it was grabbed: what a
    /// drag's distance is measured from, so it can be applied fresh each move rather than
    /// piled on top of what the last move already did.
    grab_i: i32,
    grab_j: i32,
    grab_a: f32,
    grab_b: f32,
    /// What each pane asked for the last time the panes were placed -- its preferred
    /// size, least, most and whether it fills -- so a screen that writes one of them (a
    /// rail widened by a button, say) is noticed.
    asked: Vec<f32>,
    /// The box the panes are placed in and how the control places them again: what a
    /// frame task calls when it finds that a pane asked for something new.
    panes: Option<ItemId>,
    handles: Option<ItemId>,
    horizontal: bool,
    handle_px: f32,
    /// the display scale `size` is in the pixels of
    scale: f32,
    /// right to left: the first pane at the right (split_mirror)
    mirrored: bool,
    /// `()`
    replace: Option<Fire>,
}

fn split_entry(cx: &mut Cx, owner: ItemId) -> usize {
    if let Some(i) = cx.nav.splits.iter().position(|s| s.owner == owner) {
        return i;
    }
    cx.nav.splits.push(SplitEntry { owner, size: Vec::new(), ready: false, grab_i: -1, grab_j: -1, grab_a: 0.0, grab_b: 0.0, asked: Vec::new(), panes: None, handles: None, horizontal: true, handle_px: 0.0, scale: 0.0, mirrored: false, replace: None });
    cx.nav.splits.len() - 1
}

/// What a pane asks for along the axis, in px: what it wrote for `SplitView.preferredWidth`
/// (`preferredHeight`) -- the same number as `Layout.preferredWidth`, which is what a
/// SplitView's attached properties are -- and otherwise its implicitWidth or
/// implicitHeight, and otherwise none.
fn wants(t: &Tree, it: ItemId, horizontal: bool) -> f32 {
    let Some(n) = t.get(it) else { return -1.0 };
    if let Some(l) = &n.layout {
        let given = if horizontal { l.pref_w } else { l.pref_h };
        if given > 0.0 {
            return given;
        }
    }
    let p = if horizontal { n.implicit_w } else { n.implicit_h };
    if p > 0.0 { p } else { -1.0 }
}

fn least(t: &Tree, it: ItemId, horizontal: bool) -> f32 {
    let m = t.get(it).map_or(0.0, |n| if horizontal { n.min_w } else { n.min_h });
    if m > 0.0 { m } else { 0.0 }
}

fn most(t: &Tree, it: ItemId, horizontal: bool) -> f32 {
    let m = t.get(it).map_or(0.0, |n| if horizontal { n.max_w } else { n.max_h });
    if m > 0.0 { m } else { crate::values::UNBOUNDED }
}

fn shown(t: &Tree, it: ItemId) -> bool {
    t.get(it).is_some_and(|n| n.visible)
}

/// The pane that takes whatever the others leave -- the first with `SplitView.fillWidth:
/// true` (`fillHeight` down the other axis), or, as SplitView has it, the last one
/// shown when none says so -- or -1 when no pane is shown.
fn fill_pane(t: &Tree, panes: &[ItemId], horizontal: bool) -> i32 {
    for (i, &p) in panes.iter().enumerate() {
        if t.get(p).and_then(|n| n.layout.as_ref()).is_some_and(|l| (if horizontal { l.fill_w } else { l.fill_h }) == 1) {
            return i as i32;
        }
    }
    panes.iter().rposition(|&p| shown(t, p)).map_or(-1, |i| i as i32)
}

/// How many numbers ask_of() gives for each pane.
const ASK: usize = 5;

/// What the panes have asked for, as numbers to compare: five for each.
fn ask_of(t: &Tree, panes: &[ItemId], horizontal: bool) -> Vec<f32> {
    let fill = fill_pane(t, panes, horizontal);
    let mut out = Vec::with_capacity(panes.len() * ASK);
    for (i, &p) in panes.iter().enumerate() {
        let fills = i as i32 == fill;
        out.push(if fills { -1.0 } else { wants(t, p, horizontal) });
        out.push(least(t, p, horizontal));
        out.push(most(t, p, horizontal));
        out.push(if fills { 1.0 } else { 0.0 });
        out.push(if shown(t, p) { 1.0 } else { 0.0 });
    }
    out
}

/// `diff` px handed out over the shown panes other than `skip`, in proportion to their
/// sizes (evenly while they have none), each kept inside its least and most: a pane that
/// reaches its limit drops out and the others share what it could not take. What is left
/// when every pane is at a limit is returned.
fn split_share_out(t: &Tree, size: &mut [f32], panes: &[ItemId], is_shown: &[bool], skip: i32, horizontal: bool, mut diff: f32) -> f32 {
    let n = panes.len();
    let limits = |i: usize| {
        let lo = least(t, panes[i], horizontal);
        (lo, lo.max(most(t, panes[i], horizontal)))
    };
    let mut pass = 0;
    while pass <= n && !(-0.5..=0.5).contains(&diff) {
        pass += 1;
        let (mut weight, mut open) = (0.0f32, 0);
        for i in 0..n {
            if !is_shown[i] || i as i32 == skip {
                continue;
            }
            let (lo, hi) = limits(i);
            if if diff > 0.0 { size[i] < hi } else { size[i] > lo } {
                weight += size[i];
                open += 1;
            }
        }
        if open == 0 {
            break;
        }
        let mut given = 0.0f32;
        for i in 0..n {
            if !is_shown[i] || i as i32 == skip {
                continue;
            }
            let (lo, hi) = limits(i);
            if !(if diff > 0.0 { size[i] < hi } else { size[i] > lo }) {
                continue;
            }
            let w = if weight > 0.0 { size[i] / weight } else { 1.0 / open as f32 };
            let to = lo.max((size[i] + diff * w).min(hi));
            given += to - size[i];
            size[i] = to;
        }
        diff -= given;
    }
    diff
}

/// Once a frame, before the screen is built: has a pane asked for something new since the
/// panes were last placed? A handler that writes `rail.SplitView.preferredWidth` changes
/// nothing the control's own bindings watch, so this is how the control finds out.
fn split_poll(cx: &mut Cx, d: Dispatch<'_>) {
    let mut i = 0;
    while i < cx.nav.splits.len() {
        let s = &cx.nav.splits[i];
        i += 1;
        let (Some(panes), Some(replace), true) = (s.panes, s.replace, s.ready) else { continue };
        let (owner, handles, horizontal, handle_px, scale) = (s.owner, s.handles, s.horizontal, s.handle_px, s.scale);
        let ask = ask_of(&cx.tree, &kids_of(&cx.tree, panes), horizontal);
        if ask != cx.nav.splits[i - 1].asked {
            split_place(cx, owner, panes, handles, horizontal, handle_px, scale);
            call(cx, &mut *d, Some(replace), Call::new());
        }
    }
}

/// Said once by each view, with what it does to be laid out again. A pane that writes
/// something new for what it asks for -- `SplitView.preferredWidth`, its least or most,
/// whether it fills, or that it is shown -- is noticed once a frame, the panes are placed
/// again as split_place() last placed them, and `replace` is called for the view.
pub fn split_hook(cx: &mut Cx, owner: ItemId, replace: Fire) {
    let i = split_entry(cx, owner);
    cx.nav.splits[i].replace = Some(replace);
}

/// Right to left: a row's first pane is at the right-hand end of the box, the handles
/// between as before. Takes effect at the next split_place(); a drag's distance is the
/// control's to turn over (split_drag() counts toward the end).
pub fn split_mirror(cx: &mut Cx, owner: ItemId, mirrored: bool) {
    let i = split_entry(cx, owner);
    cx.nav.splits[i].mirrored = mirrored;
}

/// A new axis: the room is shared out again from scratch at the next split_place(), as on
/// the first; the hook split_hook() gave is kept.
pub fn split_reset(cx: &mut Cx, owner: ItemId) {
    if let Some(s) = cx.nav.splits.iter_mut().find(|s| s.owner == owner) {
        s.size.clear();
        s.asked.clear();
        s.ready = false;
        s.grab_i = -1;
        s.grab_j = -1;
    }
}

pub fn split_drop(cx: &mut Cx, owner: ItemId) {
    if let Some(i) = cx.nav.splits.iter().position(|s| s.owner == owner) {
        cx.nav.splits.remove(i);
    }
}

/// Places the panes of `pane_box` along one axis with `handle_px` between them, and puts
/// the elements inside `handles` -- one fewer than the panes -- in the gaps. The sizes are
/// kept between frames: a pane that was dragged keeps what it was dragged to, and what
/// nobody set is shared out from each pane's implicit size, or evenly.
///
/// Says how many panes there are, which is what the control's `count` is. `scale` is the
/// display's, which the sizes kept here are in the pixels of: when it changes they are
/// brought along (0, not followed).
pub fn split_place(cx: &mut Cx, owner: ItemId, pane_box: ItemId, handles: Option<ItemId>, horizontal: bool, handle_px: f32, scale: f32) -> i32 {
    let panes = kids_of(&cx.tree, pane_box);
    let n = panes.len();
    let at = split_entry(cx, owner);
    let t = &mut cx.tree;
    let s = &mut cx.nav.splits[at];
    s.panes = Some(pane_box);
    s.handles = handles;
    s.horizontal = horizontal;
    s.handle_px = handle_px;
    // The window on a monitor of another DPI: the sizes a drag left are the same share of
    // the box there, not the same pixels.
    if scale > 0.0 && s.scale != scale {
        if s.scale > 0.0 {
            let k = scale / s.scale;
            for v in &mut s.size {
                *v *= k;
            }
            s.grab_a *= k;
            s.grab_b *= k;
            // What each pane asked is in pixels too (the two flags after them are not):
            // at the new scale it asks the same, which is no pane asking for something
            // new -- that would put a dragged pane back to what it asks.
            for per in s.asked.chunks_exact_mut(ASK) {
                for v in &mut per[..3] {
                    if *v > 0.0 {
                        *v *= k;
                    }
                }
            }
        }
        s.scale = scale;
    }

    // A pane that is not shown takes no room, and there is no handle of its own: handle i
    // sits between pane i and the NEXT SHOWN pane, so two shown panes with a hidden one
    // between them still have a handle between them, as SplitView keeps one between
    // each pair of visible items.
    let is_shown: Vec<bool> = panes.iter().map(|&p| shown(t, p)).collect();
    let nshown = is_shown.iter().filter(|&&v| v).count();
    // Whether anything after pane i is shown: handle i is there exactly when pane i is
    // shown and something follows it to share a boundary with.
    let mut later = vec![false; n];
    let mut any = false;
    for i in (0..n).rev() {
        later[i] = any;
        any = any || is_shown[i];
    }
    let nhandles = (0..n.saturating_sub(1)).filter(|&i| is_shown[i] && later[i]).count();

    let frame = t.frame(pane_box);
    let room = (if horizontal { frame.w } else { frame.h }) - handle_px * nhandles as f32;
    if n == 0 || room <= 0.0 {
        return n as i32;
    }

    let fill = fill_pane(t, &panes, horizontal);
    let ask = ask_of(t, &panes, horizontal);
    let limits = |t: &Tree, i: usize| {
        let lo = least(t, panes[i], horizontal);
        (lo, lo.max(most(t, panes[i], horizontal)))
    };

    // First time, or a pane added or taken away: share the room out by what each pane
    // asks for, and evenly between the ones that ask for nothing.
    if !s.ready || s.size.len() != n {
        s.size = vec![0.0; n];
        let (mut taken, mut free_ones) = (0.0f32, 0);
        for i in 0..n {
            if !is_shown[i] {
                continue;
            }
            let w = ask[i * ASK];
            if w > 0.0 {
                s.size[i] = w;
                taken += w;
            } else {
                free_ones += 1;
            }
        }
        let rest = room - taken;
        let each = if free_ones > 0 && rest > 0.0 { rest / free_ones as f32 } else { 0.0 };
        for i in 0..n {
            if is_shown[i] && ask[i * ASK] <= 0.0 {
                s.size[i] = each;
            }
        }
        s.ready = true;
    } else if s.asked.len() == ask.len() {
        // A pane that asks for something new is given it, and the pane that fills takes
        // up the difference below. One that was hidden and is shown again starts over
        // from what it asks, or from an even share.
        for i in 0..n {
            if !is_shown[i] {
                continue;
            }
            let w = ask[i * ASK];
            // So does one that has just stopped being the pane that fills (the last
            // pane, filling while no pane says so, hidden and shown again): it held all
            // the room the hidden one gave up.
            let was_fill = s.asked[i * ASK + 3] > 0.5;
            if s.asked[i * ASK + 4] < 0.5 || (was_fill && fill != i as i32) {
                s.size[i] = if w > 0.0 {
                    w
                } else if fill == i as i32 {
                    0.0
                } else {
                    room / nshown as f32
                };
            } else if w > 0.0 && (w - s.asked[i * ASK]).abs() > 0.01 + 1.0e-4 * w {
                // (Not to the last bit: after a change of scale what was asked is the
                // old pixels times the ratio.)
                s.size[i] = w;
            }
        }
    }
    s.asked = ask;

    // Nothing is left outside what a pane will take.
    for i in 0..n {
        if !is_shown[i] {
            s.size[i] = 0.0;
            continue;
        }
        let (lo, hi) = limits(t, i);
        s.size[i] = lo.max(s.size[i].min(hi));
    }

    // Whatever the sizes are, they add up to the room there is: a resize moves the pane
    // that fills by all of it, or -- with none that fills -- every pane by its share, so
    // nothing is left over and nothing overflows.
    let mut total = 0.0f32;
    for i in 0..n {
        total += s.size[i];
    }
    if total <= 0.0 {
        for i in 0..n {
            if is_shown[i] {
                let (lo, hi) = limits(t, i);
                s.size[i] = lo.max((room / nshown as f32).min(hi));
            }
        }
    } else if total < room - 0.5 || total > room + 0.5 {
        let mut diff = room - total;
        if fill >= 0 && is_shown[fill as usize] {
            let f = fill as usize;
            let (lo, hi) = limits(t, f);
            let to = lo.max((s.size[f] + diff).min(hi));
            diff -= to - s.size[f];
            s.size[f] = to;
        }
        // The pane that fills is at its limit: the rest goes to the others, each inside
        // its own limits. What none can take is left over -- a gap, or panes past the
        // end -- rather than a pane outside what it said it would take
        // SplitView leaves it.
        if !(-0.5..=0.5).contains(&diff) {
            split_share_out(t, &mut s.size, &panes, &is_shown, fill, horizontal, diff);
        }
    }

    let bars = handles.map_or_else(Vec::new, |h| kids_of(t, h));
    // one item put at `at` along the axis, `len` px long, filling the other way
    let put = |t: &mut Tree, it: ItemId, at: f32, len: f32| {
        let p = t.n(it);
        if horizontal {
            (p.x, p.y) = (at, 0.0);
            (p.w_mode, p.w_frac, p.w_off) = (SizeMode::Affine, 0.0, len);
            p.h_mode = SizeMode::Fill;
        } else {
            (p.x, p.y) = (0.0, at);
            (p.h_mode, p.h_frac, p.h_off) = (SizeMode::Affine, 0.0, len);
            p.w_mode = SizeMode::Fill;
        }
    };
    // Right to left the panes of a row run from the box's right-hand edge (split_mirror):
    // each is placed as far from that edge as it would be from the left one.
    let flip = horizontal && s.mirrored;
    let box_w = frame.w;
    let mut at = 0.0f32;
    for i in 0..n {
        if is_shown[i] {
            put(t, panes[i], if flip { box_w - at - s.size[i] } else { at }, s.size[i]);
            at += s.size[i];
            // written here, not by a binding
            t.relayout(panes[i]);
        }
        // The handle after this pane, when there is one to put there.
        if i + 1 < n && i < bars.len() {
            let h = bars[i];
            let seen = is_shown[i] && later[i];
            t.n(h).visible = seen;
            if seen {
                put(t, h, if flip { box_w - at - handle_px } else { at }, handle_px);
                at += handle_px;
            }
            t.relayout(h);
        }
    }
    n as i32
}

/// Handle `i` is grabbed: what pane i and its partner are now is where a drag's distance
/// is measured from, so split_drag() below can set an absolute size on every move rather
/// than adding to whatever the last move already set. The partner is the next pane that
/// is SHOWN, not simply i + 1.
pub fn split_grab(cx: &mut Cx, owner: ItemId, pane_box: ItemId, i: i32) {
    let panes = kids_of(&cx.tree, pane_box);
    let at = split_entry(cx, owner);
    let s = &mut cx.nav.splits[at];
    s.grab_i = -1;
    s.grab_j = -1;
    if i < 0 || i as usize >= panes.len() || s.size.len() != panes.len() || !shown(&cx.tree, panes[i as usize]) {
        return;
    }
    // The pane on the handle's other side: the next SHOWN one. A hidden pane between
    // takes no room and gives none up.
    let Some(j) = (i as usize + 1..panes.len()).find(|&k| shown(&cx.tree, panes[k])) else { return };
    s.grab_i = i;
    s.grab_j = j as i32;
    s.grab_a = s.size[i as usize];
    s.grab_b = s.size[j];
}

/// Handle `i` has moved `d` px along the axis since it was grabbed: pane i takes the room
/// and its grabbed partner gives it up, neither past its minimum.
pub fn split_drag(cx: &mut Cx, owner: ItemId, pane_box: ItemId, i: i32, d: f32, horizontal: bool, _handle_px: f32) {
    let panes = kids_of(&cx.tree, pane_box);
    let at = split_entry(cx, owner);
    let t = &mut cx.tree;
    let s = &mut cx.nav.splits[at];
    let j = s.grab_j;
    if i < 0 || s.grab_i != i || j <= i || j as usize >= panes.len() || s.size.len() != panes.len() {
        return;
    }
    // From where the two panes were when the handle was grabbed, not from where this call
    // left them: `d` is the whole distance the finger has come since then, and adding it
    // again on every move would run away.
    let (pa, pb) = (panes[i as usize], panes[j as usize]);
    let (a_min, b_min) = (least(t, pa, horizontal), least(t, pb, horizontal));
    let total = s.grab_a + s.grab_b;
    let a = a_min.max(total - most(t, pb, horizontal)).max((s.grab_a + d).min((total - b_min).min(most(t, pa, horizontal))));
    s.size[i as usize] = a;
    s.size[j as usize] = total - a;

    // What the panes were dragged to is what they now ask for, as SplitView writes
    // it back to preferredWidth: a screen that reads it sees the size, and one that
    // writes the same number again it had before the drag is understood to mean it. A
    // pane that fills asks for nothing.
    let fill = fill_pane(t, &panes, horizontal);
    for k in [i, j] {
        if k != fill
            && let Some(l) = t.n(panes[k as usize]).layout.as_mut()
        {
            let pref = if horizontal { l.pref_w } else { l.pref_h };
            // what it said before the first move, for its binding to be told from a new
            // wish (LayoutAttached::bound_preferred)
            if s.scale > 0.0 {
                if l.drag_scale != s.scale || pref != l.drag_to {
                    l.drag_from = pref;
                }
                l.drag_to = s.size[k as usize];
                l.drag_scale = s.scale;
            }
            *(if horizontal { &mut l.pref_w } else { &mut l.pref_h }) = s.size[k as usize];
        }
    }
    s.asked = ask_of(t, &panes, horizontal);
}

/// What the navigation containers look at once a frame, before anything else in it (DIL's
/// frame-task hooks: pager_poll, split_poll). A generated root's build() calls it first,
/// with its dispatcher.
pub fn frame_tasks(cx: &mut Cx, d: Dispatch<'_>) {
    // a Navigator's popup route that closed is let go
    crate::navigator::frame(cx);
    // what was born and what went since the last delivery (D62)
    crate::flick::deliver_notes(cx, &mut *d);
    // an EditableToolBar told of a change hears it now (DIL's frame-task hook run_told)
    if crate::toolbar::any_told(cx) {
        crate::toolbar::run_told(cx, &mut *d);
    }
    // the calls a module queued for a component (a net answer given as a Fire, D74)
    if !cx.due_calls.is_empty() {
        for (f, a) in std::mem::take(&mut cx.due_calls) {
            crate::call::call(cx, &mut *d, Some(f), a);
        }
    }
    // what the platform's pickers answered since the last frame
    if !cx.picks.answers.is_empty() {
        crate::pick::deliver_callbacks(cx);
        crate::file_dialog::deliver(cx, &mut *d);
    }
    if !cx.nav.pagers.is_empty() {
        pager_poll(cx, &mut *d);
    }
    if !cx.nav.splits.is_empty() {
        split_poll(cx, d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::CALL_BASE;
    use crate::input::Args;

    fn item(cx: &mut Cx, parent: Option<ItemId>) -> ItemId {
        let it = cx.tree.create(Kind::Item(Default::default()));
        if let Some(p) = parent {
            cx.tree.add(p, it);
        }
        it
    }

    fn said(cx: &mut Cx, f: impl FnOnce(&mut Cx, Dispatch<'_>)) -> Vec<String> {
        let mut out = Vec::new();
        f(cx, &mut |_cx, fr, args| {
            if let Args::Call(a) = args {
                out.push(format!("{}.{}({})", fr.owner, fr.index - CALL_BASE, a.n[0]));
            }
        });
        out
    }

    #[test]
    fn a_bar_checks_the_current_tab_and_a_click_sets_it() {
        let mut cx = Cx::manual();
        let bar = item(&mut cx, None);
        let row = cx.tree.create(Kind::HorizontalLayout(crate::layouts::BoxLayout::new(Axis::Horizontal)));
        let (a, b) = (item(&mut cx, Some(row)), item(&mut cx, Some(row)));
        let fire = |n: u32| Fire { owner: n, index: CALL_BASE };
        tab_bar_join(&mut cx, bar, row, fire(9));
        assert_eq!(said(&mut cx, |cx, d| tab_button_join(cx, d, a, a, fire(1))), Vec::<String>::new()); // no current tab yet
        assert_eq!(said(&mut cx, |cx, d| tab_bar_current(cx, d, bar, 0)), ["1.0(1)"]);
        // a button built after the bar knew is told where it stands
        assert_eq!(said(&mut cx, |cx, d| tab_button_join(cx, d, b, b, fire(2))), ["2.0(0)"]);
        assert_eq!(said(&mut cx, |cx, d| tab_button_clicked(cx, d, b)), ["9.0(1)"]);
        assert_eq!(said(&mut cx, |cx, d| tab_bar_current(cx, d, bar, 1)), ["1.0(0)", "2.0(1)"]);
        assert_eq!((tab_bar_count(&cx, bar), tab_bar_shown(&cx.tree, row), tab_bar_slot(&cx.tree, row, 1)), (2, 2, 1));
        // the first leaves: the last takes its place in the registry
        tab_button_leave(&mut cx, a);
        assert_eq!(said(&mut cx, |cx, d| tab_bar_current(cx, d, bar, 0)), ["2.0(0)"]);
        tab_bar_leave(&mut cx, bar);
        assert_eq!(said(&mut cx, |cx, d| tab_button_clicked(cx, d, b)), Vec::<String>::new());
    }

    #[test]
    fn tabs_share_the_bar_and_a_watch_hears_a_new_one() {
        let mut cx = Cx::manual();
        let bar = item(&mut cx, None);
        let row = cx.tree.create(Kind::HorizontalLayout(crate::layouts::BoxLayout::new(Axis::Horizontal)));
        let (a, b) = (item(&mut cx, Some(row)), item(&mut cx, Some(row)));
        // one tab has a width of its own
        if let Some(n) = cx.tree.get_mut(a) {
            (n.w_mode, n.w_off) = (SizeMode::Affine, 60.0);
        }
        assert_eq!(tab_bar_spread(&mut cx.tree, row), 2);
        assert_eq!(cx.tree.get(b).map(|n| (n.w_mode, n.stretch)), Some((SizeMode::Affine, 1.0)));
        assert_eq!(tab_bar_slot_geom(&cx.tree, row, 1, 200.0, 10.0), Some((70.0, 130.0)));
        assert_eq!(tab_bar_slot_geom(&cx.tree, row, 2, 200.0, 10.0), None);
        tab_bar_watch(&mut cx, bar, row, Fire { owner: 9, index: CALL_BASE });
        assert_eq!(said(&mut cx, frame_tasks), Vec::<String>::new());
        let c = item(&mut cx, Some(row));
        assert_eq!(said(&mut cx, frame_tasks), ["9.0(3)"]);
        // hidden: the count is the same, which are shown is not
        if let Some(n) = cx.tree.get_mut(c) {
            (n.visible, n.w_mode) = (false, SizeMode::Affine);
        }
        assert_eq!(said(&mut cx, frame_tasks), ["9.0(3)"]);
        tab_bar_unwatch(&mut cx, bar);
        assert_eq!(said(&mut cx, frame_tasks), Vec::<String>::new());
    }
}
