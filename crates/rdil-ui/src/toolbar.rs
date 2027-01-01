//! EditableToolBar's runtime (dil_toolbar.h, dil_toolbar_impl.h): a toolbar whose user puts
//! its buttons in an order of their own, deletes some, puts them back and adds dividers.
//!
//! A piece is one or more children of the bar's row with one key, written
//! `EditableToolBar.key: "copy"` (rdilc keeps every EditableToolBar.* of an element in a
//! [`ToolPieceAttached`], found by its item). The row is a HorizontalLayout whose children
//! the bar puts in the order (DIL's BoxLayout::order_fn) and of which it takes out, at the
//! width it has, what goes into ⋯ (fit_fn / aside). Nothing the screen wrote is built
//! again when the order changes.
//!
//! The dividers, the boxes drawn round the pieces while they are arranged and the backdrop
//! behind the pinned end items are the bar's own items, made here and kept in the row by
//! the order hook.
//!
//! The order is a list of keys, "div" for a divider. What is saved is the order and
//! `known`, every key it was made against: a key in `known` but not in the order was
//! deleted by the user; one in neither is new and goes in after its neighbour in the
//! default order. The default order is the written one, an EditableToolBarDivider written
//! among the children standing for a "div".
//!
//! The state is the tree's (a row's measure and arrange reach it), keyed by the control's
//! root (D42); the control hears of a change through a [`Fire`] (D59) at the top of the
//! next frame ([`run_told`]).

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Align, Color, Constraints, Ctx, Rect, SizeMode, UNBOUNDED};
use std::collections::{BTreeMap, HashSet};

/// What a child of the bar's row is to the bar (EditableToolBar.dil_role, written only by
/// the control's own .dil files).
pub const ROLE_PIECE: i32 = 0;
/// ⋯
pub const ROLE_MORE: i32 = 4;
/// the built-in ☰
pub const ROLE_MENU: i32 = 5;
/// EditableToolBarDivider: a default divider's place, never shown
pub const ROLE_MARKER: i32 = 6;

/// EditableToolBar.* of one element.
#[derive(Clone, Debug)]
pub struct ToolPieceAttached {
    pub item: ItemId,
    pub key: String,
    /// what triggered() says for it; empty: the key
    pub action: String,
    /// ⋯'s row and the menus; empty: its ToolTip.text, else the key
    pub text: String,
    /// The name of the piece this item is part of, in the menus that list pieces: a
    /// group's, written on any one of its items. Empty: a group is named by its items'
    /// words, joined.
    pub group_text: String,
    pub glyph: String,
    pub family: String,
    pub icon: String,
    pub deletable: bool,
    /// an end item: outside the order, at the right
    pub pinned: bool,
    /// ⋯'s row (with the item's own `enabled`)
    pub enabled: bool,
    /// may go into ⋯
    pub overflow: bool,
    pub role: i32,
}

impl ToolPieceAttached {
    fn new(item: ItemId) -> ToolPieceAttached {
        ToolPieceAttached { item, key: String::new(), action: String::new(), text: String::new(), group_text: String::new(), glyph: String::new(), family: String::new(), icon: String::new(), deletable: true, pinned: false, enabled: true, overflow: true, role: ROLE_PIECE }
    }
}

/// How the bar's own items look; lengths in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolBarLook {
    pub divider: Color,
    pub outline: Color,
    pub backdrop: Color,
    pub divider_height: f32,
    /// the handle round a divider while arranged
    pub divider_edit_width: f32,
    /// < 0: the row's height
    pub divider_edit_height: f32,
    pub outline_radius: f32,
}

impl Default for ToolBarLook {
    fn default() -> ToolBarLook {
        ToolBarLook { divider: Color::new(0), outline: Color::new(0), backdrop: Color::new(0), divider_height: 18.0, divider_edit_width: 10.0, divider_edit_height: -1.0, outline_radius: 4.0 }
    }
}

#[derive(Clone, Debug, Default)]
struct Classed {
    /// by key, written order
    pieces: BTreeMap<String, Vec<ItemId>>,
    ends: Vec<ItemId>,
    markers: Vec<ItemId>,
    loose: Vec<ItemId>,
    more: Option<ItemId>,
    menu: Option<ItemId>,
}

/// One bar.
#[derive(Clone, Debug)]
pub struct ToolBarState {
    owner: ItemId,
    /// the row the pieces are in
    row: Option<ItemId>,
    /// the control told at the top of the next frame when what it shows from here changed
    changed: Option<Fire>,
    /// told, not heard yet
    pending: bool,
    keys: Vec<String>,
    editing: bool,
    overflow: bool,
    look: ToolBarLook,
    /// the scale the own items were last sized at
    sized_scale: f32,
    sized_edit: bool,
    look_due: bool,
    /// The bar's own items: dividers (one per "div" of the order, more kept), outlines
    /// (one per piece), the backdrop.
    divs: Vec<ItemId>,
    outlines: Vec<ItemId>,
    backdrop: Option<ItemId>,
    /// The children in the order the screen wrote them (a refill hands them over in it),
    /// and what order() made of them last.
    written: Vec<ItemId>,
    last: Vec<ItemId>,
    cls: Classed,
    /// per piece of `keys`: its items (a divider's one, a group's several)
    placed: Vec<Vec<ItemId>>,
    content: Rect,
    defaults: Vec<String>,
    fixed: Vec<String>,
    cut: Vec<String>,
    edit_right: f32,
    /// the pieces whose middle is under the pinned end items: not a screen reader's
    covered: Vec<ItemId>,
    rtl: bool,
    /// the piece of the order drawn faint
    dragged: i32,
    faded: Vec<(ItemId, f32)>,
    /// DIL's BoxLayout::order_due and aside, kept with the bar rather than the row
    order_due: bool,
    /// Children the row does not lay out for now, whatever their `visible` says: `false`
    /// taken out (not laid out, painted, hit or tabbed to), `true` floated (drawn and hit
    /// where fit() puts it).
    aside: Vec<(ItemId, bool)>,
}

impl ToolBarState {
    fn new(owner: ItemId) -> ToolBarState {
        ToolBarState { owner, row: None, changed: None, pending: false, keys: Vec::new(), editing: false, overflow: true, look: ToolBarLook::default(), sized_scale: 0.0, sized_edit: false, look_due: true, divs: Vec::new(), outlines: Vec::new(), backdrop: None, written: Vec::new(), last: Vec::new(), cls: Classed::default(), placed: Vec::new(), content: Rect::default(), defaults: Vec::new(), fixed: Vec::new(), cut: Vec::new(), edit_right: -1.0, covered: Vec::new(), rtl: false, dragged: -1, faded: Vec::new(), order_due: false, aside: Vec::new() }
    }

    fn own(&self, it: ItemId) -> bool {
        self.backdrop == Some(it) || self.divs.contains(&it) || self.outlines.contains(&it)
    }

    fn aside_of(&self, it: ItemId) -> Option<bool> {
        self.aside.iter().find(|a| a.0 == it).map(|a| a.1)
    }

    fn tell(&mut self, t: &mut TreeWake) {
        if self.changed.is_none() || self.pending {
            return;
        }
        // never from inside a layout pass: at the top of the next frame
        self.pending = true;
        t.0 = true;
    }
}

/// A frame is wanted (said after the state is let go).
struct TreeWake(bool);

rdil_core::optional!(ToolBarState);

/// The tree's bars and pieces.
#[derive(Clone, Debug, Default)]
pub(crate) struct Toolbars {
    pieces: crate::side::ByItem<ToolPieceAttached>,
    bars: Vec<ToolBarState>,
    /// each bar's row, to its place in `bars`
    rows: crate::side::ByItem<usize>,
}

impl Toolbars {
    fn reindex(&mut self) {
        self.rows.clear();
        for (i, b) in self.bars.iter().enumerate() {
            if let Some(r) = b.row {
                self.rows.insert(r, i);
            }
        }
    }
}

// ---- small things ----------------------------------------------------------------------

fn has(v: &[String], k: &str) -> bool {
    v.iter().any(|x| x == k)
}

fn index_of(v: &[String], k: &str) -> i32 {
    v.iter().position(|x| x == k).map_or(-1, |i| i as i32)
}

pub fn is_div(k: &str) -> bool {
    k == "div"
}

// ---- the order --------------------------------------------------------------------------

/// The order to show: `order` with keys the bar does not have dropped, and the pieces of
/// `defaults` it never knew of put in after their neighbour (a piece in `fixed` -- not to
/// be deleted -- always comes back). Empty `order`: `defaults`.
pub fn merge(order: &[String], known: &[String], defaults: &[String], fixed: &[String]) -> Vec<String> {
    if order.is_empty() {
        return defaults.to_vec();
    }
    let avail: HashSet<&str> = defaults.iter().filter(|k| !is_div(k)).map(String::as_str).collect();
    let knew: HashSet<&str> = known.iter().map(String::as_str).collect();
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for k in order {
        if is_div(k) {
            out.push(k.clone());
        } else if avail.contains(k.as_str()) && seen.insert(k.clone()) {
            out.push(k.clone());
        }
    }
    // Pieces it never knew of (a later version's), and those that may not be deleted:
    // after the piece before them in the default order, or first.
    for (d, k) in defaults.iter().enumerate() {
        if is_div(k) || seen.contains(k) {
            continue;
        }
        if knew.contains(k.as_str()) && !has(fixed, k) {
            continue; // deleted
        }
        let mut at = 0usize;
        for p in (0..d).rev() {
            let i = if is_div(&defaults[p]) { -1 } else { index_of(&out, &defaults[p]) };
            if i >= 0 {
                at = i as usize + 1;
                break;
            }
        }
        out.insert(at, k.clone());
        seen.insert(k.clone());
    }
    out
}

/// Every key `defaults` has but "div": what an order made now is made against.
pub fn known_of(defaults: &[String]) -> Vec<String> {
    defaults.iter().filter(|k| !is_div(k)).cloned().collect()
}

pub fn moved(keys: &[String], from: i32, to: i32) -> Vec<String> {
    if from < 0 || from >= keys.len() as i32 {
        return keys.to_vec();
    }
    let mut out = keys.to_vec();
    let k = out.remove(from as usize);
    let to = to.clamp(0, out.len() as i32) as usize;
    out.insert(to, k);
    out
}

pub fn removed(keys: &[String], at: i32) -> Vec<String> {
    if at < 0 || at >= keys.len() as i32 {
        return keys.to_vec();
    }
    let mut out = keys.to_vec();
    out.remove(at as usize);
    out
}

/// `key` right after `at` (-1 or past the end: at the end). A piece already there is not
/// put in twice; a "div" is.
pub fn inserted(keys: &[String], at: i32, key: &str) -> Vec<String> {
    let mut out = keys.to_vec();
    if key.is_empty() || (!is_div(key) && has(&out, key)) {
        return out;
    }
    let pos = if at < 0 || at >= out.len() as i32 { out.len() } else { at as usize + 1 };
    out.insert(pos, key.to_string());
    out
}

/// `key` put in at `pos` (0: first; clamped to the end), the same rule.
pub fn inserted_at(keys: &[String], pos: i32, key: &str) -> Vec<String> {
    let mut out = keys.to_vec();
    if key.is_empty() || (!is_div(key) && has(&out, key)) {
        return out;
    }
    let pos = pos.clamp(0, out.len() as i32) as usize;
    out.insert(pos, key.to_string());
    out
}

/// The pieces of `defaults` not in `keys`, but those in `fixed`, in default order.
pub fn deleted(keys: &[String], defaults: &[String], fixed: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in defaults {
        if !is_div(k) && !has(fixed, k) && !has(keys, k) && !has(&out, k) {
            out.push(k.clone());
        }
    }
    out
}

pub fn count_divs(keys: &[String]) -> i32 {
    keys.iter().filter(|k| is_div(k)).count() as i32
}

// ---- EditableToolBar.* --------------------------------------------------------------------

impl Tree {
    /// Whether `it` is a bar's piece drawn under its pinned end items (the a11y walk's).
    pub(crate) fn toolbar_covers(&self, it: ItemId) -> bool {
        self.toolbars.bars.iter().any(|s| s.covered.contains(&it))
    }

    /// An element that writes EditableToolBar.*: it has its attached part from now on (DIL's
    /// ToolPieceAttached::attach, in the component's constructor).
    pub fn toolbar_piece_attach(&mut self, it: ItemId) {
        <ToolBarState as rdil_core::used::Optional>::used().set();
        self.toolbars.pieces.or_insert_with(it, || ToolPieceAttached::new(it));
    }

    /// The EditableToolBar.* of `it`.
    #[inline(always)]
    pub fn toolbar_piece(&self, it: ItemId) -> Option<&ToolPieceAttached> {
        if <ToolBarState as rdil_core::used::Optional>::used().on() { self.toolbar_piece_made(it) } else { None }
    }

    fn toolbar_piece_made(&self, it: ItemId) -> Option<&ToolPieceAttached> {
        self.toolbars.pieces.get(&it)
    }

    /// What rdilc writes for `EditableToolBar.<field>: value` (a string field).
    pub fn toolbar_piece_text(&mut self, it: ItemId, field: &str, v: &str) {
        let Some(p) = self.toolbars.pieces.get_mut(&it) else { return };
        let (place, order) = match field {
            "key" => (&mut p.key, true),
            "action" => (&mut p.action, false),
            "text" => (&mut p.text, false),
            "group_text" => (&mut p.group_text, false),
            "glyph" => (&mut p.glyph, false),
            "family" => (&mut p.family, false),
            _ => (&mut p.icon, false),
        };
        if place == v {
            return;
        }
        *place = v.to_string();
        self.toolbar_written(it, order);
    }

    /// ...a flag field.
    pub fn toolbar_piece_flag(&mut self, it: ItemId, field: &str, v: bool) {
        let Some(p) = self.toolbars.pieces.get_mut(&it) else { return };
        let (place, order) = match field {
            "deletable" => (&mut p.deletable, true),
            "pinned" => (&mut p.pinned, true),
            "enabled" => (&mut p.enabled, false),
            _ => (&mut p.overflow, true),
        };
        if *place == v {
            return;
        }
        *place = v;
        self.toolbar_written(it, order);
    }

    pub fn toolbar_piece_dil_role(&mut self, it: ItemId, v: i32) {
        let Some(p) = self.toolbars.pieces.get_mut(&it) else { return };
        if p.role == v {
            return;
        }
        p.role = v;
        self.toolbar_written(it, true);
    }

    /// A write of a piece's place in the order (its key, whether it is pinned...): the row
    /// orders its children again. Its words: only the control is told.
    fn toolbar_written(&mut self, it: ItemId, order: bool) {
        let parent = self.get(it).and_then(|n| n.parent);
        let Some(&b) = parent.and_then(|p| self.toolbars.rows.get(&p)) else { return };
        if order {
            self.toolbar_reorder(b);
        }
        let mut wake = TreeWake(false);
        self.toolbars.bars[b].tell(&mut wake);
        if wake.0 {
            self.want_next_frame();
        }
    }

    fn toolbar_reorder(&mut self, b: usize) {
        self.toolbars.bars[b].order_due = true;
        if let Some(row) = self.toolbars.bars[b].row {
            self.relayout(row);
            // the change is native, so no binding of it asked for a layout
            self.request_layout();
        }
    }

    /// An item going away: its EditableToolBar.* goes, and no bar keeps pointing at it.
    #[inline(always)]
    pub(crate) fn toolbar_forget(&mut self, it: ItemId) {
        if <ToolBarState as rdil_core::used::Optional>::used().on() {
            self.toolbar_forget_made(it)
        }
    }

    fn toolbar_forget_made(&mut self, it: ItemId) {
        if self.toolbars.pieces.is_empty() && self.toolbars.bars.is_empty() {
            return;
        }
        self.toolbars.pieces.remove(&it);
        for s in &mut self.toolbars.bars {
            s.faded.retain(|f| f.0 != it);
            for v in [&mut s.written, &mut s.last, &mut s.cls.ends, &mut s.cls.markers, &mut s.cls.loose] {
                rdil_core::vecmap::remove_all(v, it);
            }
            for v in s.cls.pieces.values_mut() {
                rdil_core::vecmap::remove_all(v, it);
            }
            for v in &mut s.placed {
                rdil_core::vecmap::remove_all(v, it);
            }
            if s.cls.more == Some(it) {
                s.cls.more = None;
            }
            if s.cls.menu == Some(it) {
                s.cls.menu = None;
            }
            if s.row.is_some() {
                s.aside.retain(|a| a.0 != it);
                // ordered again before the row is next measured
                s.order_due = true;
            }
        }
    }

    // ---- the row's hooks (DIL's BoxLayout order_fn, fit_fn, aside) ----

    /// The bar whose row this is.
    #[inline(always)]
    pub(crate) fn toolbar_of_row(&self, row: ItemId) -> Option<usize> {
        if <ToolBarState as rdil_core::used::Optional>::used().on() { self.toolbar_of_row_made(row) } else { None }
    }

    fn toolbar_of_row_made(&self, row: ItemId) -> Option<usize> {
        if self.toolbars.rows.is_empty() { None } else { self.toolbars.rows.get(&row).copied() }
    }

    /// Before the row is measured or arranged: its children in the bar's order, when a
    /// change asked for it.
    #[inline(always)]
    pub(crate) fn toolbar_order_if_due(&mut self, row: ItemId) {
        if <ToolBarState as rdil_core::used::Optional>::used().on() {
            self.toolbar_order_if_due_made(row)
        }
    }

    fn toolbar_order_if_due_made(&mut self, row: ItemId) {
        if let Some(b) = self.toolbar_of_row(row)
            && self.toolbars.bars[b].order_due
        {
            self.toolbars.bars[b].order_due = false;
            self.toolbar_order(b);
        }
    }

    /// A child the row is to lay out: shown, and neither taken out nor floated.
    pub(crate) fn toolbar_placed(&self, row: ItemId, it: ItemId) -> bool {
        self.toolbar_of_row(row).is_none_or(|b| self.toolbars.bars[b].aside_of(it).is_none())
    }

    /// A child the row draws, hits and tabs to: not one taken out of it.
    pub(crate) fn toolbar_shows(&self, row: ItemId, it: ItemId) -> bool {
        self.toolbar_of_row(row).is_none_or(|b| self.toolbars.bars[b].aside_of(it) != Some(false))
    }

    /// A child was added to the row: ordered again before it is next laid out.
    pub(crate) fn toolbar_child_added(&mut self, row: ItemId) {
        if let Some(b) = self.toolbar_of_row(row) {
            self.toolbars.bars[b].order_due = true;
        }
    }

    // ---- one bar ----

    fn make_own(&mut self, divider: bool) -> ItemId {
        let it = self.create(Kind::Rectangle(Default::default()));
        let n = self.n(it);
        if divider {
            // A line, centred across; while arranged its Layout margins make it a handle.
            n.align = Align::Center;
            n.w_mode = SizeMode::Affine;
            n.h_mode = SizeMode::Affine;
            self.layout(it);
        } else {
            n.w_mode = SizeMode::Fill;
            n.h_mode = SizeMode::Fill;
        }
        it
    }

    /// The bar's own items, as many as the order needs, in the row.
    fn keep_own(&mut self, b: usize, kids: &mut Vec<ItemId>) {
        let Some(row) = self.toolbars.bars[b].row else { return };
        let want_divs = count_divs(&self.toolbars.bars[b].keys) as usize;
        while self.toolbars.bars[b].divs.len() < want_divs {
            let it = self.make_own(true);
            self.toolbars.bars[b].divs.push(it);
            self.toolbars.bars[b].look_due = true;
        }
        while self.toolbars.bars[b].outlines.len() < self.toolbars.bars[b].keys.len() {
            let it = self.make_own(false);
            self.toolbars.bars[b].outlines.push(it);
            self.toolbars.bars[b].look_due = true;
        }
        if self.toolbars.bars[b].backdrop.is_none() {
            let it = self.make_own(false);
            // A press on the backdrop behind the end items: taken, and nothing done.
            let mut tap = crate::tap::TapHandler::default();
            tap.accept_press = true;
            let h = self.attach_handler(it, crate::input::Handler::tap(tap));
            self.hnd(h).buttons = 1 | 2 | 4;
            self.toolbars.bars[b].backdrop = Some(it);
            self.toolbars.bars[b].look_due = true;
        }
        let s = &self.toolbars.bars[b];
        let own: Vec<ItemId> = s.divs.iter().chain(s.outlines.iter()).copied().chain(s.backdrop).collect();
        for it in own {
            if let Some(n) = self.get_mut(it) {
                n.parent = Some(row);
            }
            if !kids.contains(&it) {
                kids.push(it);
            }
        }
    }

    fn size_own(&mut self, b: usize, c: &Ctx) {
        let s = &self.toolbars.bars[b];
        if !s.look_due && c.scale == s.sized_scale && s.editing == s.sized_edit {
            return;
        }
        let (look, editing) = (s.look, s.editing);
        let (divs, outlines, backdrop) = (s.divs.clone(), s.outlines.clone(), s.backdrop);
        let sc = c.scale;
        let line = sc.round().max(1.0);
        let side = if editing { ((look.divider_edit_width * sc - line) * 0.5).max(0.0) } else { 0.0 };
        for it in divs {
            self.panel(it).color = look.divider;
            let n = self.n(it);
            n.w_off = line;
            n.h_off = look.divider_height * sc;
            let l = self.layout(it);
            l.left_margin = side;
            l.right_margin = side;
            self.relayout(it);
        }
        for it in outlines {
            let p = self.panel(it);
            p.color = Color::new(0);
            p.border = line;
            p.border_color = look.outline;
            p.radius = look.outline_radius * sc;
            self.repaint(it);
        }
        if let Some(it) = backdrop {
            self.panel(it).color = look.backdrop;
            self.repaint(it);
        }
        let s = &mut self.toolbars.bars[b];
        s.sized_scale = sc;
        s.sized_edit = editing;
        s.look_due = false;
    }

    fn classify(&self, b: usize, kids: &[ItemId]) -> (Classed, Vec<String>, Vec<String>) {
        let s = &self.toolbars.bars[b];
        let mut cls = Classed::default();
        let (mut defaults, mut fixed) = (Vec::new(), Vec::new());
        for &it in kids {
            if s.own(it) {
                continue;
            }
            let p = self.toolbar_piece(it);
            let role = p.map_or(ROLE_PIECE, |p| p.role);
            if role == ROLE_MORE {
                cls.more = Some(it);
            } else if role == ROLE_MENU {
                cls.menu = Some(it);
            } else if role == ROLE_MARKER {
                cls.markers.push(it);
                defaults.push("div".to_string());
            } else if p.is_some_and(|p| p.pinned) {
                cls.ends.push(it);
            } else if let Some(p) = p.filter(|p| !p.key.is_empty()) {
                let v = cls.pieces.entry(p.key.clone()).or_default();
                if v.is_empty() {
                    defaults.push(p.key.clone());
                }
                v.push(it);
                if !p.deletable && !has(&fixed, &p.key) {
                    fixed.push(p.key.clone());
                }
            } else {
                cls.loose.push(it);
            }
        }
        (cls, defaults, fixed)
    }

    /// The order hook: the row's children in the bar's order.
    fn toolbar_order(&mut self, b: usize) {
        let Some(row) = self.toolbars.bars[b].row else { return };
        let mut kids: Vec<ItemId> = (0..self.child_count(row)).filter_map(|i| self.child_at(row, i)).collect();
        self.keep_own(b, &mut kids);

        // The written order. A refill hands every child over again in it; a child added
        // on its own comes at the end, and one removed is just gone. Anything else is
        // taken as written.
        {
            let s = &mut self.toolbars.bars[b];
            if kids != s.last {
                let now: HashSet<ItemId> = kids.iter().copied().collect();
                let before: HashSet<ItemId> = s.last.iter().copied().collect();
                let kept_last: Vec<ItemId> = s.last.iter().copied().filter(|it| now.contains(it)).collect();
                let (mut kept_kids, mut extra, mut tail) = (Vec::new(), Vec::new(), true);
                for &it in &kids {
                    if before.contains(&it) {
                        if !extra.is_empty() {
                            tail = false;
                        }
                        kept_kids.push(it);
                    } else {
                        extra.push(it);
                    }
                }
                if !s.last.is_empty() && tail && kept_kids == kept_last {
                    let mut w: Vec<ItemId> = s.written.iter().copied().filter(|it| now.contains(it)).collect();
                    w.extend(extra);
                    s.written = w;
                } else {
                    s.written = kids.clone();
                }
            }
        }

        let written = self.toolbars.bars[b].written.clone();
        let (cls, defaults, fixed) = self.classify(b, &written);
        let mut wake = TreeWake(false);
        {
            let s = &mut self.toolbars.bars[b];
            s.cls = cls;
            if defaults != s.defaults || fixed != s.fixed {
                s.defaults = defaults;
                s.fixed = fixed;
                s.tell(&mut wake);
            }
        }

        let mut out: Vec<ItemId> = Vec::with_capacity(kids.len());
        let mut used: HashSet<ItemId> = HashSet::new();
        let mut take = |it: Option<ItemId>, out: &mut Vec<ItemId>| {
            if let Some(it) = it
                && used.insert(it)
            {
                out.push(it);
            }
        };
        let s = &self.toolbars.bars[b];
        let mut placed: Vec<Vec<ItemId>> = vec![Vec::new(); s.keys.len()];
        let mut d = 0;
        for (i, k) in s.keys.iter().enumerate() {
            if is_div(k) {
                if d < s.divs.len() {
                    placed[i].push(s.divs[d]);
                    d += 1;
                }
            } else if let Some(v) = s.cls.pieces.get(k) {
                placed[i] = v.clone();
            }
            for &it in &placed[i] {
                take(Some(it), &mut out);
            }
        }
        for &it in &s.cls.loose {
            take(Some(it), &mut out);
        }
        // Over the pieces: the outlines.
        for &it in &s.outlines {
            take(Some(it), &mut out);
        }
        // What is not shown (deleted pieces, dividers to spare, markers): kept, taken out
        // of the row by fit().
        for &it in &s.divs {
            take(Some(it), &mut out);
        }
        for &it in &s.written {
            if s.own(it) {
                continue;
            }
            let p = self.toolbar_piece(it);
            let r = p.map_or(ROLE_PIECE, |p| p.role);
            if r == ROLE_MARKER || (r == ROLE_PIECE && p.is_some_and(|p| !p.pinned)) {
                take(Some(it), &mut out);
            }
        }
        take(s.backdrop, &mut out);
        take(s.cls.more, &mut out);
        for &it in &s.cls.ends {
            take(Some(it), &mut out);
        }
        take(s.cls.menu, &mut out);
        for &it in &kids {
            take(Some(it), &mut out); // none expected
        }
        let s = &mut self.toolbars.bars[b];
        s.placed = placed;
        s.last = out.clone();
        if let Some(k) = self.get_mut(row).and_then(|n| n.kids_mut()) {
            *k = out;
        }
        // The piece dragged, at its place in this order.
        self.toolbar_fade(b);
        if wake.0 {
            self.want_next_frame();
        }
    }

    fn toolbar_unfade(&mut self, b: usize) {
        for (it, o) in std::mem::take(&mut self.toolbars.bars[b].faded) {
            if let Some(n) = self.get_mut(it) {
                n.opacity = o;
            }
            self.repaint(it);
        }
    }

    fn toolbar_fade(&mut self, b: usize) {
        self.toolbar_unfade(b);
        let s = &self.toolbars.bars[b];
        if s.dragged < 0 || s.dragged as usize >= s.placed.len() {
            return;
        }
        for it in s.placed[s.dragged as usize].clone() {
            let o = self.get(it).map_or(1.0, |n| n.opacity);
            self.toolbars.bars[b].faded.push((it, o));
            if let Some(n) = self.get_mut(it) {
                n.opacity = o * 0.3;
            }
            self.repaint(it);
        }
    }

    fn side_margins(&self, it: ItemId) -> f32 {
        self.get(it).and_then(|n| n.layout.as_deref()).map_or(0.0, |l| l.margin(l.left_margin) + l.margin(l.right_margin))
    }

    fn left_margin(&self, it: ItemId) -> f32 {
        self.get(it).and_then(|n| n.layout.as_deref()).map_or(0.0, |l| l.margin(l.left_margin))
    }

    /// A child's room in the row, margins and all, as the box layout's arrange works it out.
    fn toolbar_width_of(&mut self, c: &Ctx, it: ItemId, cross: f32) -> f32 {
        let s = self.measure(it, c, Constraints { max_w: UNBOUNDED, max_h: cross, ..Constraints::default() });
        let Some(n) = self.get(it) else { return 0.0 };
        let mut w = s.w;
        if let Some(l) = n.layout.as_deref()
            && l.pref_w >= 0.0
        {
            w = l.pref_w;
        }
        w = w.max(n.min_w);
        if n.max_w < w {
            w = n.max_w;
        }
        w + self.side_margins(it)
    }

    /// Placed across the row as the box layout places a child.
    fn toolbar_across(&mut self, c: &Ctx, it: ItemId, x: f32, w: f32, content: Rect) -> Rect {
        let s = self.measure(it, c, Constraints { max_w: w, max_h: content.h, ..Constraints::default() });
        let Some(n) = self.get(it) else { return Rect::new(x, content.y, w, content.h) };
        let (mut h, mut y) = (content.h, content.y);
        if n.align != Align::Stretch {
            h = s.h.max(n.min_h).min(content.h);
            if n.align == Align::Center {
                y += (content.h - h) * 0.5;
            } else if n.align == Align::End {
                y += content.h - h;
            }
        }
        Rect::new(x, y, w, h)
    }

    fn stretches(&self, it: ItemId) -> bool {
        self.get(it).is_some_and(|n| n.stretch > 0.0 || n.layout.as_deref().is_some_and(|l| l.fill_w == 1))
    }

    /// The least a child that stretches is shrunk to when the row is short of room,
    /// margins and all: what it leaves the pieces before any goes into ⋯.
    fn min_width_of(&self, it: ItemId) -> f32 {
        self.get(it).map_or(0.0, |n| n.min_w.max(0.0)) + self.side_margins(it)
    }

    fn row_shows(&self, b: usize, it: ItemId) -> bool {
        self.toolbars.bars[b].aside_of(it) != Some(false)
    }

    fn toolbar_box_of(&self, b: usize, at: i32) -> Option<Rect> {
        let s = &self.toolbars.bars[b];
        if at < 0 || at as usize >= s.placed.len() || s.row.is_none() {
            return None;
        }
        let (mut any, mut div) = (false, false);
        let (mut x0, mut y0, mut x1, mut y1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for &it in &s.placed[at as usize] {
            let Some(n) = self.get(it) else { continue };
            if !n.laid_out() || !self.row_shows(b, it) || n.frame.w <= 0.0 {
                continue;
            }
            div = div || s.own(it);
            let f = n.frame;
            // With its Layout margins: a divider's handle is its line and them.
            let l = self.left_margin(it);
            let (a, bb) = (f.x - l, f.x + f.w + (self.side_margins(it) - l));
            if !any {
                (x0, y0, x1, y1) = (a, f.y, bb, f.y + f.h);
                any = true;
            } else {
                x0 = x0.min(a);
                y0 = y0.min(f.y);
                x1 = x1.max(bb);
                y1 = y1.max(f.y + f.h);
            }
        }
        if !any {
            return None;
        }
        // A divider is as tall as the row while arranged, or as asked.
        if div && s.editing {
            let h = if s.look.divider_edit_height >= 0.0 && s.sized_scale > 0.0 { s.content.h.min(s.look.divider_edit_height * s.sized_scale) } else { s.content.h };
            y0 = s.content.y + (s.content.h - h) * 0.5;
            y1 = y0 + h;
        }
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// The fit hook, phase 0 (the start of the row's arrange: `content` is the room inside the
/// padding): what the row leaves out or floats at this width. In the tree alone.
pub(crate) fn fit_begin(t: &mut Tree, row: ItemId, c: &Ctx, content: Rect) {
    let Some(b) = t.toolbar_of_row(row) else { return };
    let (spacing, rtl_written, mirrored) = match t.get(row).map(|n| (&n.kind, n.mirrored())) {
        Some((Kind::VerticalLayout(x) | Kind::HorizontalLayout(x), m)) => (x.spacing, x.right_to_left, m),
        _ => return,
    };
    let gap = spacing;
    {
        let s = &mut t.toolbars.bars[b];
        s.content = content;
        s.rtl = rtl_written != mirrored;
    }
    // The children changed since order() last saw them without it being asked again.
    let kids: Vec<ItemId> = (0..t.child_count(row)).filter_map(|i| t.child_at(row, i)).collect();
    if kids != t.toolbars.bars[b].last {
        t.toolbar_order(b);
    }
    t.size_own(b, c);

    let mut aside: Vec<(ItemId, bool)> = Vec::new();
    let s = t.toolbars.bars[b].clone();
    let in_order: HashSet<ItemId> = s.placed.iter().flatten().copied().collect();
    for &it in &s.cls.markers {
        aside.push((it, false));
    }
    for &it in &s.divs {
        if !in_order.contains(&it) {
            aside.push((it, false));
        }
    }
    for v in s.cls.pieces.values() {
        for &it in v {
            if !in_order.contains(&it) {
                aside.push((it, false));
            }
        }
    }
    // The end items (pinned, then ☰), as the row puts them.
    let mut ends = s.cls.ends.clone();
    ends.extend(s.cls.menu);

    // Each piece's room (with the spacing after it), the ends', ⋯'s. A piece that
    // stretches counts at its least: the row shrinks it before anything need go into ⋯.
    let n = s.placed.len();
    let mut w = vec![0.0f32; n];
    let (mut cuttable, mut div) = (vec![false; n], vec![false; n]);
    for i in 0..n {
        div[i] = is_div(&s.keys[i]);
        let mut can = !div[i];
        for &it in &s.placed[i] {
            if !t.get(it).is_some_and(|k| k.laid_out()) {
                continue;
            }
            let st = t.stretches(it);
            w[i] += (if st { t.min_width_of(it) } else { t.toolbar_width_of(c, it, content.h) }) + gap;
            if st || t.toolbar_piece(it).is_some_and(|p| !p.overflow) {
                can = false;
            }
        }
        cuttable[i] = can;
    }
    let laid = |t: &Tree, it: ItemId| t.get(it).is_some_and(|k| k.laid_out());
    let mut ends_w = 0.0f32;
    for &it in ends.iter().chain(s.cls.loose.iter()) {
        if laid(t, it) {
            ends_w += t.toolbar_width_of(c, it, content.h) + gap;
        }
    }
    let more_w = match s.cls.more {
        Some(m) if laid(t, m) => t.toolbar_width_of(c, m, content.h) + gap,
        _ => 0.0,
    };
    let room = content.w + gap;

    let shown: Vec<bool> = w.iter().map(|&x| x > 0.0).collect();
    let mut cut = vec![false; n];
    let (mut on, mut after) = (vec![false; n], vec![false; n]);
    // A divider only between two pieces shown, never two together (not while arranged:
    // there every one is a piece to move or delete).
    let rule = |cut: &[bool], on: &mut [bool], after: &mut [bool]| {
        let mut later = false;
        for i in (0..n).rev() {
            after[i] = later;
            if shown[i] && !cut[i] && !div[i] {
                later = true;
            }
        }
        let (mut sum, mut last) = (0.0f32, -1i32);
        for i in 0..n {
            on[i] = shown[i] && !cut[i];
            if !on[i] {
                continue;
            }
            if div[i] && !s.editing && (last < 0 || div[last as usize] || !after[i]) {
                on[i] = false;
                continue;
            }
            last = i as i32;
            sum += w[i];
        }
        sum
    };
    let mut sum = rule(&cut, &mut on, &mut after);
    let mut more = false;
    if !s.editing && s.overflow && sum + ends_w > room {
        more = true;
        let mut i = n;
        while i > 0 && sum + ends_w + more_w > room {
            i -= 1;
            if on[i] && cuttable[i] {
                cut[i] = true;
                sum = rule(&cut, &mut on, &mut after);
            }
        }
    }

    // ⋯'s rows: each item cut, by its action -- once each.
    let mut cut_list: Vec<String> = Vec::new();
    for i in 0..n {
        if on[i] {
            continue;
        }
        for &it in &s.placed[i] {
            aside.push((it, false));
        }
        if !cut[i] {
            continue;
        }
        for &it in &s.placed[i] {
            if !laid(t, it) {
                continue;
            }
            let a = t.toolbar_piece(it).filter(|p| !p.action.is_empty()).map_or(s.keys[i].clone(), |p| p.action.clone());
            if !has(&cut_list, &a) {
                cut_list.push(a);
            }
        }
    }
    let more_shown = more && !cut_list.is_empty();
    if !more_shown && let Some(m) = s.cls.more {
        aside.push((m, false));
    }
    let mut wake = TreeWake(false);
    if cut_list != s.cut {
        let st = &mut t.toolbars.bars[b];
        st.cut = cut_list;
        st.tell(&mut wake);
    }

    // Still too long (arranged, overflow off, or nothing left to cut): the end items pinned
    // at the end over the pieces, a backdrop behind them, and what is past them cut at the
    // bar's edge.
    let overfull = sum + ends_w + if more_shown { more_w } else { 0.0 } > room;
    let mut block = more_shown && s.cls.more.is_some_and(|m| laid(t, m));
    for &it in &ends {
        block = block || laid(t, it);
    }
    if overfull && block {
        if more_shown && let Some(m) = s.cls.more {
            aside.push((m, true));
        }
        for &it in &ends {
            aside.push((it, true));
        }
        if let Some(bd) = s.backdrop {
            aside.push((bd, true));
        }
    } else if let Some(bd) = s.backdrop {
        aside.push((bd, false));
    }
    if let Some(Kind::VerticalLayout(x) | Kind::HorizontalLayout(x)) = t.get_mut(row).map(|n| &mut n.kind) {
        x.clip = overfull;
    }

    // Arranged: every outline over its piece.
    for (i, &o) in s.outlines.iter().enumerate() {
        aside.push((o, s.editing && i < n && on[i]));
    }
    t.toolbars.bars[b].aside = aside;
    if wake.0 {
        t.want_next_frame();
    }
}

/// The fit hook, phase 1 (the end of the row's arrange): the end items (⋯ when shown, the
/// pinned ones, ☰) at the end of the row, whether the row laid them out after the pieces
/// or they were floated over them; what was floated, placed.
pub(crate) fn fit_end(cx: &mut Cx, row: ItemId, c: &Ctx, content: Rect, d: Dispatch<'_>) {
    let Some(b) = cx.tree.toolbar_of_row(row) else { return };
    let s = cx.tree.toolbars.bars[b].clone();
    let gap = match cx.tree.get(row).map(|n| &n.kind) {
        Some(Kind::VerticalLayout(x) | Kind::HorizontalLayout(x)) => x.spacing,
        _ => return,
    };
    let laid_shown = |t: &Tree, it: ItemId| t.get(it).is_some_and(|k| k.laid_out()) && t.row_shows(b, it);
    let mut block: Vec<ItemId> = Vec::new();
    if let Some(m) = s.cls.more.filter(|&m| laid_shown(&cx.tree, m)) {
        block.push(m);
    }
    for &it in s.cls.ends.iter().chain(s.cls.menu.iter()) {
        if laid_shown(&cx.tree, it) {
            block.push(it);
        }
    }
    // The edge of the end items nearest the pieces.
    let mut edge = if s.rtl { content.x } else { content.x + content.w };
    if !s.rtl {
        let mut x = content.x + content.w;
        for &it in block.iter().rev() {
            let wd = cx.tree.toolbar_width_of(c, it, content.h);
            // laid out by the row: only moved right, never over the pieces
            let at = if s.aside_of(it).is_some() { x - wd } else { cx.tree.frame(it).x.max(x - wd) };
            let r = cx.tree.toolbar_across(c, it, at, wd, content);
            Tree::arrange_to(cx, it, c, r, &mut *d);
            x = at - gap;
        }
        if !block.is_empty() {
            edge = x + gap;
        }
    } else {
        // mirrored: ☰ leftmost, ⋯ nearest the pieces
        let mut x = content.x;
        for &it in block.iter().rev() {
            let wd = cx.tree.toolbar_width_of(c, it, content.h);
            let at = if s.aside_of(it).is_some() { x } else { cx.tree.frame(it).x.min(x) };
            let r = cx.tree.toolbar_across(c, it, at, wd, content);
            Tree::arrange_to(cx, it, c, r, &mut *d);
            x = at + wd + gap;
        }
        if !block.is_empty() {
            edge = x - gap;
        }
    }
    let place = |cx: &mut Cx, it: ItemId, r: Rect, d: Dispatch<'_>| {
        cx.tree.measure(it, c, Constraints { max_w: r.w, max_h: r.h, ..Constraints::default() });
        Tree::arrange_to(cx, it, c, r, d);
    };
    if let Some(bd) = s.backdrop.filter(|&bd| s.aside_of(bd) == Some(true)) {
        let f = cx.tree.frame(row);
        let r = if s.rtl { Rect::new(f.x, f.y, (edge + gap - f.x).max(0.0), f.h) } else { Rect::new(edge - gap, f.y, (f.x + f.w - (edge - gap)).max(0.0), f.h) };
        place(cx, bd, r, &mut *d);
    }
    // A piece whose middle is under the end items is not a screen reader's: its box was told
    // whole, and the tap a reader makes in the middle of it pressed the end item drawn over
    // it (controls audit 2027-01-01g).
    {
        let over = s.backdrop.is_some_and(|bd| s.aside_of(bd) == Some(true));
        let mut covered = Vec::new();
        if over {
            for &it in s.placed.iter().flatten() {
                let f = cx.tree.frame(it);
                let mid = f.x + f.w * 0.5;
                if if s.rtl { mid < edge + gap } else { mid > edge - gap } {
                    covered.push(it);
                }
            }
        }
        if covered != s.covered {
            cx.tree.toolbars.bars[b].covered = covered;
        }
    }
    let mut wake = TreeWake(false);
    if !s.editing {
        if s.edit_right != -1.0 {
            let st = &mut cx.tree.toolbars.bars[b];
            st.edit_right = -1.0;
            st.tell(&mut wake);
        }
    } else {
        for (i, &o) in s.outlines.iter().enumerate() {
            if s.aside_of(o) == Some(true)
                && let Some(r) = cx.tree.toolbar_box_of(b, i as i32)
            {
                place(cx, o, r, &mut *d);
            }
        }
        if edge != s.edit_right {
            let st = &mut cx.tree.toolbars.bars[b];
            st.edit_right = edge;
            st.tell(&mut wake);
        }
    }
    if wake.0 {
        cx.tree.want_next_frame();
    }
}

// ---- what the control calls ----------------------------------------------------------------

fn bar_ix(t: &mut Tree, owner: ItemId) -> usize {
    if let Some(i) = t.toolbars.bars.iter().position(|s| s.owner == owner) {
        return i;
    }
    <ToolBarState as rdil_core::used::Optional>::used().set();
    t.toolbars.bars.push(ToolBarState::new(owner));
    t.toolbars.bars.len() - 1
}

fn bar(t: &Tree, owner: ItemId) -> Option<&ToolBarState> {
    t.toolbars.bars.iter().find(|s| s.owner == owner)
}

/// The row the pieces are in; the control (`owner`) is told at the top of the next frame
/// through `changed` when what it shows from here changed. What the written order is is
/// worked out now: the first frame shows the bar, not an empty one waiting a frame for it.
pub fn attach(cx: &mut Cx, owner: ItemId, row: ItemId, changed: Fire) {
    let t = &mut cx.tree;
    let b = bar_ix(t, owner);
    (t.toolbars.bars[b].row, t.toolbars.bars[b].changed) = (Some(row), Some(changed));
    t.toolbars.reindex();
    t.toolbars.bars[b].order_due = false;
    t.toolbar_order(b);
}

/// The control is going.
pub fn drop_bar(cx: &mut Cx, owner: ItemId) {
    let t = &mut cx.tree;
    let Some(b) = t.toolbars.bars.iter().position(|s| s.owner == owner) else { return };
    t.toolbar_unfade(b);
    let s = t.toolbars.bars.remove(b);
    if let Some(row) = s.row {
        let own: Vec<ItemId> = s.divs.iter().chain(s.outlines.iter()).copied().chain(s.backdrop).collect();
        if let Some(k) = t.get_mut(row).and_then(|n| n.kids_mut()) {
            k.retain(|it| !own.contains(it));
        }
        t.relayout(row);
        for it in own {
            t.destroy(it);
        }
    }
    t.toolbars.reindex();
}

/// From the control: the order shown, whether it is being arranged, whether ⋯ is used at
/// all, how the bar's own items look.
pub fn set_keys(cx: &mut Cx, owner: ItemId, keys: &[String]) {
    let t = &mut cx.tree;
    let b = bar_ix(t, owner);
    if t.toolbars.bars[b].keys == keys {
        return;
    }
    // A move while a piece is dragged: it stays the dragged one at its new place, faded
    // again by order() once the row has it.
    t.toolbar_unfade(b);
    let s = &mut t.toolbars.bars[b];
    if !s.editing {
        s.dragged = -1;
    }
    s.keys = keys.to_vec();
    t.toolbar_reorder(b);
}

pub fn set_editing(cx: &mut Cx, owner: ItemId, on: bool) {
    let t = &mut cx.tree;
    let b = bar_ix(t, owner);
    if t.toolbars.bars[b].editing == on {
        return;
    }
    t.toolbars.bars[b].editing = on;
    if !on {
        set_dragged(cx, owner, -1);
    }
    cx.tree.toolbar_reorder(b);
}

pub fn set_overflow(cx: &mut Cx, owner: ItemId, on: bool) {
    let t = &mut cx.tree;
    let b = bar_ix(t, owner);
    if t.toolbars.bars[b].overflow == on {
        return;
    }
    t.toolbars.bars[b].overflow = on;
    t.toolbar_reorder(b);
}

pub fn set_look(cx: &mut Cx, owner: ItemId, look: ToolBarLook) {
    let t = &mut cx.tree;
    let b = bar_ix(t, owner);
    if t.toolbars.bars[b].look == look {
        return;
    }
    (t.toolbars.bars[b].look, t.toolbars.bars[b].look_due) = (look, true);
    t.toolbar_reorder(b);
}

/// Piece `at` (of the order) drawn faint while it is dragged; -1: none. Kept through a
/// change of the order: faded once the row has it.
pub fn set_dragged(cx: &mut Cx, owner: ItemId, at: i32) {
    let t = &mut cx.tree;
    let b = bar_ix(t, owner);
    t.toolbars.bars[b].dragged = at.max(-1);
    // The order changed and the row has not had it yet (a move during the drag): placed
    // still says where the pieces were, so the piece at `at` there is another one.
    if at < 0 || t.toolbars.bars[b].order_due {
        t.toolbar_unfade(b);
        return;
    }
    t.toolbar_fade(b);
}

/// The written order.
pub fn defaults(cx: &Cx, owner: ItemId) -> Vec<String> {
    bar(&cx.tree, owner).map_or_else(Vec::new, |s| s.defaults.clone())
}

/// Keys not deletable.
pub fn fixed(cx: &Cx, owner: ItemId) -> Vec<String> {
    bar(&cx.tree, owner).map_or_else(Vec::new, |s| s.fixed.clone())
}

/// ⋯'s rows: actions.
pub fn cut(cx: &Cx, owner: ItemId) -> Vec<String> {
    bar(&cx.tree, owner).map_or_else(Vec::new, |s| s.cut.clone())
}

/// px of the window, while arranged: the edge of the end items nearest the pieces; < 0:
/// none.
pub fn edit_right(cx: &Cx, owner: ItemId) -> f32 {
    bar(&cx.tree, owner).map_or(-1.0, |s| s.edit_right)
}

/// The row the pieces are in (DIL's `ToolBarState::row()`): None before the bar attached.
pub fn row(cx: &Cx, owner: ItemId) -> Option<ItemId> {
    bar(&cx.tree, owner).and_then(|s| s.row)
}

/// The row runs right to left.
pub fn rtl(cx: &Cx, owner: ItemId) -> bool {
    bar(&cx.tree, owner).is_some_and(|s| s.rtl)
}

/// An item's words in a menu: its EditableToolBar.text, its tip, else empty.
fn words_of(cx: &Cx, p: Option<&ToolPieceAttached>) -> String {
    let Some(p) = p else { return String::new() };
    if !p.text.is_empty() {
        return p.text.clone();
    }
    crate::tip::tip_of(cx, p.item).text
}

/// By action (an item that gives one) and by key (the first item of the piece, one that
/// gives no action of its own first).
fn find<'a>(t: &'a Tree, s: &ToolBarState, k: &str) -> Option<&'a ToolPieceAttached> {
    let mut by_key: Option<&ToolPieceAttached> = None;
    for v in s.cls.pieces.values() {
        for &it in v {
            let Some(p) = t.toolbar_piece(it) else { continue };
            if !p.action.is_empty() && p.action == k {
                return Some(p);
            }
            if p.key == k && (by_key.is_none() || (by_key.is_some_and(|f| !f.action.is_empty()) && p.action.is_empty())) {
                by_key = Some(p);
            }
        }
    }
    // an item with no action of its own is asked for by its key
    by_key
}

/// A piece's or an action's words, for the menus and the ghost.
pub fn text_of(cx: &Cx, owner: ItemId, k: &str) -> String {
    let Some(s) = bar(&cx.tree, owner) else { return k.to_string() };
    let p = find(&cx.tree, s, k);
    // An action of an item's own (a ⋯ row, a model's button): that item's words.
    let own_action = p.is_some_and(|p| p.action == k);
    if !own_action && let Some(g) = s.cls.pieces.get(k) {
        // A piece by its key: its group text, a group's items' words joined.
        let mut parts: Vec<String> = Vec::new();
        for &it in g {
            let q = cx.tree.toolbar_piece(it);
            if let Some(q) = q.filter(|q| !q.group_text.is_empty()) {
                return q.group_text.clone();
            }
            let t = words_of(cx, q);
            if !t.is_empty() && !has(&parts, &t) {
                parts.push(t);
            }
        }
        if g.len() > 1 && !parts.is_empty() {
            return parts.join(", ");
        }
    }
    let t = words_of(cx, p);
    if t.is_empty() { k.to_string() } else { t }
}

pub fn glyph_of(cx: &Cx, owner: ItemId, k: &str) -> String {
    bar(&cx.tree, owner).and_then(|s| find(&cx.tree, s, k)).map_or_else(String::new, |p| p.glyph.clone())
}

pub fn family_of(cx: &Cx, owner: ItemId, k: &str) -> String {
    bar(&cx.tree, owner).and_then(|s| find(&cx.tree, s, k)).map_or_else(String::new, |p| p.family.clone())
}

pub fn icon_of(cx: &Cx, owner: ItemId, k: &str) -> String {
    bar(&cx.tree, owner).and_then(|s| find(&cx.tree, s, k)).map_or_else(String::new, |p| p.icon.clone())
}

pub fn enabled_of(cx: &Cx, owner: ItemId, a: &str) -> bool {
    bar(&cx.tree, owner).and_then(|s| find(&cx.tree, s, a)).is_some_and(|p| p.enabled && cx.tree.get(p.item).is_some_and(|n| n.enabled))
}

pub fn deletable(cx: &Cx, owner: ItemId, k: &str) -> bool {
    !k.is_empty() && bar(&cx.tree, owner).is_none_or(|s| !has(&s.fixed, k))
}

/// In px of the window: piece `at`'s box.
pub fn box_of(cx: &Cx, owner: ItemId, at: i32) -> Option<Rect> {
    let b = cx.tree.toolbars.bars.iter().position(|s| s.owner == owner)?;
    cx.tree.toolbar_box_of(b, at)
}

/// The piece of the order under x (-1: none).
pub fn piece_at(cx: &Cx, owner: ItemId, x: f32) -> i32 {
    let Some(b) = cx.tree.toolbars.bars.iter().position(|s| s.owner == owner) else { return -1 };
    (0..cx.tree.toolbars.bars[b].placed.len() as i32).find(|&at| cx.tree.toolbar_box_of(b, at).is_some_and(|r| x >= r.x && x < r.x + r.w)).unwrap_or(-1)
}

/// Where piece `drag` would go put down at x.
pub fn drop_index(cx: &Cx, owner: ItemId, x: f32, drag: i32) -> i32 {
    let Some(b) = cx.tree.toolbars.bars.iter().position(|s| s.owner == owner) else { return drag };
    let s = &cx.tree.toolbars.bars[b];
    if drag < 0 || drag as usize >= s.placed.len() {
        return drag;
    }
    // The other pieces shown, by where they are in the order without the dragged one, and
    // how many of them have their middle before x.
    let (mut others, mut before) = (Vec::new(), 0usize);
    for at in 0..s.placed.len() as i32 {
        if at == drag {
            continue;
        }
        let Some(r) = cx.tree.toolbar_box_of(b, at) else { continue };
        others.push(if at < drag { at } else { at - 1 });
        let mid = r.x + r.w * 0.5;
        if if s.rtl { mid > x } else { mid < x } {
            before += 1;
        }
    }
    match (others.first(), before) {
        (None, _) => drag,
        (Some(&first), 0) => first,
        _ => others[before - 1] + 1,
    }
}

/// Where something put in at x goes in the order: after the piece under it, else after the
/// last piece before x (0: before them all).
pub fn slot_at(cx: &Cx, owner: ItemId, x: f32) -> i32 {
    let Some(b) = cx.tree.toolbars.bars.iter().position(|s| s.owner == owner) else { return 0 };
    let s = &cx.tree.toolbars.bars[b];
    let mut best = 0;
    for at in 0..s.placed.len() as i32 {
        let Some(r) = cx.tree.toolbar_box_of(b, at) else { continue };
        if x >= r.x && x < r.x + r.w {
            return at + 1;
        }
        if if s.rtl { r.x >= x } else { r.x + r.w <= x } {
            best = at + 1;
        }
    }
    best
}

/// How many of the bar's dividers are shown (its tests).
pub fn dividers_shown(cx: &Cx, owner: ItemId) -> i32 {
    let Some(b) = cx.tree.toolbars.bars.iter().position(|s| s.owner == owner) else { return 0 };
    let s = &cx.tree.toolbars.bars[b];
    let Some(row) = s.row else { return 0 };
    s.divs.iter().filter(|&&d| (0..cx.tree.child_count(row)).any(|i| cx.tree.child_at(row, i) == Some(d)) && cx.tree.get(d).is_some_and(|n| n.laid_out()) && cx.tree.row_shows(b, d)).count() as i32
}

/// Every bar told of a change hears it now (the top of a frame: nav::frame_tasks).
pub(crate) fn run_told(cx: &mut Cx, d: Dispatch<'_>) {
    let told: Vec<(ItemId, Option<Fire>)> = cx.tree.toolbars.bars.iter_mut().filter(|s| s.pending).map(|s| {
        s.pending = false;
        (s.owner, s.changed)
    }).collect();
    for (_, f) in told {
        call(cx, &mut *d, f, Call::new());
    }
}

/// Whether any bar has something to tell.
pub(crate) fn any_told(cx: &Cx) -> bool {
    cx.tree.toolbars.bars.iter().any(|s| s.pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn an_order_merges_new_pieces_after_their_neighbours() {
        let defaults = v(&["cut", "copy", "div", "paste", "find"]);
        // saved before "find" existed, "copy" deleted since
        let order = v(&["paste", "div", "cut"]);
        let known = v(&["cut", "copy", "paste"]);
        assert_eq!(merge(&order, &known, &defaults, &[]), v(&["paste", "find", "div", "cut"]));
        // "copy" may not be deleted: it comes back after "cut"
        assert_eq!(merge(&order, &known, &defaults, &v(&["copy"])), v(&["paste", "find", "div", "cut", "copy"]));
        assert_eq!(merge(&[], &known, &defaults, &[]), defaults);
        assert_eq!(deleted(&order, &defaults, &[]), v(&["copy", "find"]));
        assert_eq!(moved(&v(&["a", "b", "c"]), 0, 2), v(&["b", "c", "a"]));
        assert_eq!(inserted(&v(&["a", "b"]), 0, "div"), v(&["a", "div", "b"]));
        assert_eq!(inserted(&v(&["a", "b"]), 0, "b"), v(&["a", "b"]));
        assert_eq!(inserted_at(&v(&["a", "b"]), 9, "c"), v(&["a", "b", "c"]));
        assert_eq!(count_divs(&v(&["div", "a", "div"])), 2);
    }
}
