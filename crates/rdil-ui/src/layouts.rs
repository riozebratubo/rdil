//! The containers that place their children themselves (dil.cpp's BoxLayout and
//! GridLayout; dil_row.cpp, dil_flow.cpp, dil_grid.cpp and dil_stack.cpp): the layouts,
//! which share room out, its positioners, which only put one child after another, and
//! StackLayout, which shows one.
//!
//! A box layout's children may be laid out in an order an app gives ([`Tree::set_order_fn`],
//! DIL's BoxLayout::order_fn); an EditableToolBar orders, floats and takes out its row's
//! children itself (toolbar.rs: DIL's order_fn, aside and fit_fn).
//!
//! Left for the stages that need them: a positioner's hook (the `add` / `move` / `populate`
//! transitions, with animation).

use crate::Cx;
use crate::input::Dispatch;
use crate::view_transition::shown_rect;
use crate::container::Panel;
use crate::item::{AnchorLine, AnchorRef, AnchorTarget, ItemId, Node, Tree, UNSET_MARGIN};
use crate::values::{Align, Constraints, Ctx, Rect, Size, SizeMode, UNBOUNDED, bounded, fit};

/// What puts a box layout's children in the order an app wants (DIL's `order_fn` with its
/// `order_ctx`): handed the children, it orders them in place.
pub type OrderFn = std::rc::Rc<dyn Fn(&mut Vec<ItemId>)>;

pub(crate) struct RowOrder {
    pub(crate) row: ItemId,
    f: OrderFn,
    due: bool,
}

impl std::fmt::Debug for RowOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowOrder").field("row", &self.row).field("due", &self.due).finish_non_exhaustive()
    }
}

impl Tree {
    /// The order `row`'s children are laid out, painted, hit and tabbed through in, as the
    /// app wants it rather than as they were written (DIL's BoxLayout::order_fn; an app's
    /// bar). Run again before the next measure or arrange every time the children change
    /// -- a Repeater whose model changes builds them again in the written order -- and
    /// after [`Tree::reorder`]. None takes the hook away (the order stays as it is, as
    /// DIL's `order_fn = nullptr`).
    pub fn set_order_fn(&mut self, row: ItemId, f: Option<OrderFn>) {
        match f {
            Some(f) => match self.row_orders.iter_mut().find(|o| o.row == row) {
                Some(o) => o.f = f,
                None => self.row_orders.push(RowOrder { row, f, due: false }),
            },
            None => self.row_orders.retain(|o| o.row != row),
        }
    }

    /// What the app wants changed: ordered again before the next layout.
    pub fn reorder(&mut self, row: ItemId) {
        let Some(o) = self.row_orders.iter_mut().find(|o| o.row == row) else { return };
        o.due = true;
        self.relayout(row);
        // A component lays out only when something asked: the change is native, so no
        // binding of it did.
        self.request_layout();
    }

    /// A child was added: ordered again before the row is next laid out.
    pub(crate) fn row_order_child_added(&mut self, row: ItemId) {
        if let Some(o) = self.row_orders.iter_mut().find(|o| o.row == row) {
            o.due = true;
        }
    }

    pub(crate) fn row_order_if_due(&mut self, row: ItemId) {
        if self.row_orders.is_empty() {
            return;
        }
        let Some(o) = self.row_orders.iter_mut().find(|o| o.row == row && o.due) else { return };
        o.due = false;
        let f = o.f.clone();
        if let Some(kids) = self.nodes.get_mut(row.0).and_then(|n| n.kids_mut()) {
            f(kids);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Axis {
    #[default]
    Vertical,
    Horizontal,
}

fn main_of(a: Axis, s: Size) -> f32 {
    if a == Axis::Vertical { s.h } else { s.w }
}

fn cross_of(a: Axis, s: Size) -> f32 {
    if a == Axis::Vertical { s.w } else { s.h }
}

/// A layout child's size on one axis before any room is shared out: its
/// Layout.preferredWidth or preferredHeight when it gave one, else what it measured to --
/// within its minimum and maximum either way.
fn preferred(it: &Node, horizontal: bool, measured: f32) -> f32 {
    let mut p = measured;
    if let Some(l) = it.layout.as_deref() {
        let given = if horizontal { l.pref_w } else { l.pref_h };
        if given >= 0.0 {
            p = given;
        }
    }
    if horizontal { fit(p, it.min_w, it.max_w) } else { fit(p, it.min_h, it.max_h) }
}

/// Layout.* margins on one axis: both sides.
fn margins_of(it: &Node, horizontal: bool) -> f32 {
    match it.layout.as_deref() {
        Some(l) if horizontal => l.margin(l.left_margin) + l.margin(l.right_margin),
        Some(l) => l.margin(l.top_margin) + l.margin(l.bottom_margin),
        None => 0.0,
    }
}

/// ...and the one before the child.
fn margin_before(it: &Node, horizontal: bool) -> f32 {
    match it.layout.as_deref() {
        Some(l) if horizontal => l.margin(l.left_margin),
        Some(l) => l.margin(l.top_margin),
        None => 0.0,
    }
}

/// Layout.fillWidth or fillHeight as written: 1, 0, or -1 when it was not.
fn fill_of(it: &Node, horizontal: bool) -> i32 {
    it.layout.as_deref().map_or(-1, |l| (if horizontal { l.fill_w } else { l.fill_h }) as i32)
}

/// One implementation for both directions: VerticalLayout and HorizontalLayout differ only
/// by which axis is the main one.
#[derive(Clone, Debug)]
pub struct BoxLayout {
    pub panel: Panel,
    pub axis: Axis,
    pub spacing: f32,
    pub padding: f32,
    /// each falls back to `padding`
    pub left_padding: f32,
    pub right_padding: f32,
    pub top_padding: f32,
    pub bottom_padding: f32,
    /// Layouts clip nothing unless told to.
    pub clip: bool,
    /// layoutDirection: Dil.RightToLeft
    pub right_to_left: bool,
    pub children: Vec<ItemId>,
    /// A pager's row (a SwipeView's): every child is this long along the axis and fills
    /// across it, whatever it says for itself. Below 0, an ordinary row.
    pub page_len: f32,
}

impl BoxLayout {
    pub fn new(axis: Axis) -> BoxLayout {
        BoxLayout { panel: Panel::default(), axis, spacing: 0.0, padding: 0.0, left_padding: UNSET_MARGIN, right_padding: UNSET_MARGIN, top_padding: UNSET_MARGIN, bottom_padding: UNSET_MARGIN, clip: false, right_to_left: false, children: Vec::new(), page_len: -1.0 }
    }
    fn pads(&self) -> [f32; 4] {
        let p = |v: f32| if v > UNSET_MARGIN { v } else { self.padding };
        [p(self.left_padding), p(self.right_padding), p(self.top_padding), p(self.bottom_padding)]
    }
}

/// One shown child's size along the main axis while room is shared out.
#[derive(Clone, Copy)]
struct Share {
    size: f32,
    min: f32,
    max: f32,
    /// its share of room to spare: stretch, or 1 for fill
    weight: f32,
    /// gives room back when there is too little: fill
    shrinks: bool,
    /// wrote Layout.*, so layout rules share its excess
    attached: bool,
    /// reached its maximum
    full: bool,
    /// Layout.alignment along the line: keeps room past max
    cell: bool,
    /// Layout.*StretchFactor along the line; < 0 not given
    factor: i32,
    /// its Layout margins along the line
    margin: f32,
}

/// One thing on a line that has room to spare and a stretch factor on it: a layout's child,
/// or a grid's column or row. `size` is its preferred size and what it comes out as;
/// margins count as part of it.
#[derive(Clone, Copy, Default)]
struct StretchBox {
    size: f64,
    max: f64,
    /// none given: < 0
    factor: i32,
    /// it fills, or may
    grows: bool,
}

/// The room to spare on a line where something gives a factor above 0, shared as a CSS
/// flex line shares it: the boxes that have a factor and can grow aim at the factors'
/// proportions of what they hold together plus the spare room. One that would go below its
/// preferred size or above its maximum is fixed there, and the rest is shared again. The
/// others keep their preferred size. False, and nothing changed, when no box gives a factor.
fn share_stretch(boxes: &mut [StretchBox], slack: f64) -> bool {
    if !boxes.iter().any(|b| b.factor > 0) {
        return false;
    }
    let mut open: Vec<usize> = (0..boxes.len()).filter(|&i| boxes[i].factor > 0 && boxes[i].grows && boxes[i].max > boxes[i].size).collect();
    let mut room = slack + open.iter().map(|&i| boxes[i].size).sum::<f64>();

    while !open.is_empty() {
        let factors: f64 = open.iter().map(|&i| boxes[i].factor as f64).sum();
        let total = room;
        // a box's share of the room, as the factors have it and as its limits hold it
        let shares = |b: &StretchBox| {
            let aim = total * b.factor as f64 / factors;
            (aim, aim.max(b.size).min(b.max))
        };
        // by how much the limits push the shares up (> 0) or down (< 0)
        let pushed: f64 = open.iter().map(|&i| { let (aim, held) = shares(&boxes[i]); held - aim }).sum();

        // fix the boxes held on the side that pushed more; all of them when the two sides
        // cancel
        open.retain(|&i| {
            let (aim, held) = shares(&boxes[i]);
            let fix = if pushed > 1e-6 { held > aim } else if pushed < -1e-6 { held < aim } else { true };
            if fix {
                boxes[i].size = held;
                room -= held;
            }
            !fix
        });
    }
    true
}

/// Row-major grid with column and row spans (GridLayout).
///
/// Columns start at their content width and are scaled down together if that is too wide.
/// Leftover width goes to columns holding a child with stretch > 0, or is shared evenly
/// when there are none. Rows are sized to their content.
#[derive(Clone, Debug)]
pub struct GridLayout {
    pub panel: Panel,
    pub columns: i32,
    /// between columns
    pub spacing: f32,
    /// between rows; < 0 means "same as spacing"
    pub row_spacing: f32,
    pub padding: f32,
    pub clip: bool,
    pub right_to_left: bool,
    /// uniformCellSizes: every cell as big as the biggest
    pub uniform: bool,
    pub children: Vec<ItemId>,
    // resolved track geometry, shared between measure and arrange
    cols: Vec<Track>,
    rows: Vec<Track>,
    cells: Vec<Cell>,
    content_w: f32,
    content_h: f32,
}

impl Default for GridLayout {
    fn default() -> GridLayout {
        <GridLayout as rdil_core::used::Optional>::used().set();
        GridLayout { panel: Panel::default(), columns: 1, spacing: 0.0, row_spacing: -1.0, padding: 0.0, clip: false, right_to_left: false, uniform: false, children: Vec::new(), cols: Vec::new(), rows: Vec::new(), cells: Vec::new(), content_w: 0.0, content_h: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Track {
    pos: f32,
    size: f32,
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    col: i32,
    row: i32,
    span_c: i32,
    span_r: i32,
}

fn extent(t: &[Track], first: i32, span: i32, gap: f32) -> f32 {
    let (mut sum, mut n) = (0.0f32, 0);
    let mut i = first;
    while i < first + span && (i as usize) < t.len() {
        sum += t[i as usize].size;
        n += 1;
        i += 1;
    }
    if n > 1 { sum + gap * (n - 1) as f32 } else { sum }
}

/// What Row, Column, Flow and Grid share (DIL's `Positioner`): they put one child after
/// another and share out no room.
#[derive(Clone, Debug)]
pub struct Positioner {
    pub panel: Panel,
    pub spacing: f32,
    pub padding: f32,
    pub left_padding: f32,
    pub right_padding: f32,
    pub top_padding: f32,
    pub bottom_padding: f32,
    pub right_to_left: bool,
    pub clip: bool,
    pub children: Vec<ItemId>,
}

impl Default for Positioner {
    fn default() -> Positioner {
        Positioner { panel: Panel::default(), spacing: 0.0, padding: 0.0, left_padding: UNSET_MARGIN, right_padding: UNSET_MARGIN, top_padding: UNSET_MARGIN, bottom_padding: UNSET_MARGIN, right_to_left: false, clip: false, children: Vec::new() }
    }
}

impl Positioner {
    /// left, right, top, bottom
    fn pads(&self) -> [f32; 4] {
        let p = |v: f32| if v > UNSET_MARGIN { v } else { self.padding };
        [p(self.left_padding), p(self.right_padding), p(self.top_padding), p(self.bottom_padding)]
    }
}

fn inner(r: Rect, pads: [f32; 4]) -> Rect {
    let [l, rr, t, b] = pads;
    Rect { x: r.x + l, y: r.y + t, w: (r.w - l - rr).max(0.0), h: (r.h - t - b).max(0.0) }
}

fn align_in(a: Align, start: f32, extent: f32, size: f32) -> f32 {
    match a {
        Align::Center => start + (extent - size) * 0.5,
        Align::End => start + extent - size,
        _ => start,
    }
}

/// Whether a positioner gives a child a place: leave out one with no width or no
/// height. A side counts when it is more than 0, when it fills, or -- across the line --
/// when it is given at all.
fn positioned(it: &Node, s: Size, across_w: bool, across_h: bool) -> bool {
    let side = |v: f32, m: SizeMode, across: bool| v > 0.0 || m == SizeMode::Fill || (across && m != SizeMode::Content);
    side(s.w, it.w_mode, across_w) && side(s.h, it.h_mode, across_h)
}

/// Flow: one child after another, wrapping at the width (or, top to bottom, the height).
#[derive(Clone, Debug)]
pub struct Flow {
    pub pos: Positioner,
    /// flow: Flow.TopToBottom
    pub top_to_bottom: bool,
}

rdil_core::optional!(GridLayout, Grid, StackLayout, Flow);

impl Default for Flow {
    fn default() -> Flow {
        <Flow as rdil_core::used::Optional>::used().set();
        Flow { pos: Default::default(), top_to_bottom: Default::default() }
    }
}

/// Grid positioner: each child in its cell at its own size.
#[derive(Clone, Debug)]
pub struct Grid {
    pub pos: Positioner,
    /// < 0: not given
    pub columns: i32,
    pub rows: i32,
    /// < 0: spacing
    pub row_spacing: f32,
    pub column_spacing: f32,
    /// flow: Grid.TopToBottom
    pub top_to_bottom: bool,
    pub h_item_align: Align,
    pub v_item_align: Align,
    cols: Vec<Track>,
    row_tracks: Vec<Track>,
    shape_cols: i32,
    shape_rows: i32,
}

impl Default for Grid {
    fn default() -> Grid {
        <Grid as rdil_core::used::Optional>::used().set();
        Grid { pos: Positioner::default(), columns: -1, rows: -1, row_spacing: -1.0, column_spacing: -1.0, top_to_bottom: false, h_item_align: Align::Start, v_item_align: Align::Start, cols: Vec::new(), row_tracks: Vec::new(), shape_cols: 1, shape_rows: 1 }
    }
}

/// Shows one of its children at a time, as big as the largest of them.
#[derive(Clone, Debug)]
pub struct StackLayout {
    pub panel: Panel,
    /// Written through [`Tree::set_stack_index`], which arranges the stack again.
    pub current_index: i32,
    pub clip: bool,
    pub children: Vec<ItemId>,
}

impl Default for StackLayout {
    fn default() -> StackLayout {
        <StackLayout as rdil_core::used::Optional>::used().set();
        StackLayout { panel: Panel::default(), current_index: 0, clip: true, children: Vec::new() }
    }
}

impl Tree {
    fn node_copy<R>(&self, id: ItemId, f: impl FnOnce(&Node) -> R) -> Option<R> {
        self.nodes.get(id.0).map(f)
    }

    fn resolve_child_mirror(&mut self, child: ItemId, pass_mirror: bool, pass_inherit: bool) {
        if let Some(k) = self.nodes.get_mut(child.0) {
            k.resolve_mirror(pass_mirror, pass_inherit);
        }
    }

    fn laid_out(&self, id: ItemId) -> bool {
        self.nodes.get(id.0).is_some_and(|n| n.laid_out())
    }

    // ---- BoxLayout ----

    fn box_cfg(&self, id: ItemId) -> Option<BoxLayout> {
        match &self.nodes.get(id.0)?.kind {
            crate::item::Kind::VerticalLayout(b) | crate::item::Kind::HorizontalLayout(b) => Some(BoxLayout { children: Vec::new(), panel: Panel::default(), ..*b }),
            _ => None,
        }
    }

    /// A pager's pages at the pager's size: what a page's own binding wrote since is
    /// written over. The write marked the page, so it is measured again whatever it kept.
    fn hold_pages(&mut self, id: ItemId, vert: bool, page_len: f32) {
        for i in 0..self.child_count(id) {
            let Some(it) = self.child_at(id, i).and_then(|k| self.nodes.get_mut(k.0)) else { continue };
            if it.no_layout {
                continue;
            }
            let (along, across) = if vert { ((it.h_mode, it.h_frac, it.h_off), (it.w_mode, it.w_frac, it.w_off)) } else { ((it.w_mode, it.w_frac, it.w_off), (it.h_mode, it.h_frac, it.h_off)) };
            if along == (SizeMode::Affine, 0.0, page_len) && across == (SizeMode::Fill, 0.0, 0.0) {
                continue;
            }
            if vert {
                (it.h_mode, it.h_frac, it.h_off) = (SizeMode::Affine, 0.0, page_len);
                (it.w_mode, it.w_frac, it.w_off) = (SizeMode::Fill, 0.0, 0.0);
            } else {
                (it.w_mode, it.w_frac, it.w_off) = (SizeMode::Affine, 0.0, page_len);
                (it.h_mode, it.h_frac, it.h_off) = (SizeMode::Fill, 0.0, 0.0);
            }
        }
    }

    /// A column's implicit height at the width it was last given, as a wrapping Text's is.
    pub(crate) fn box_implicit_size(&mut self, id: ItemId, c: &Ctx) -> Size {
        let mut s = self.box_measure_content(id, c, Constraints::default());
        let frame_w = self.frame(id).w;
        if frame_w > 0.0 {
            s.h = self.box_measure_content(id, c, Constraints { max_w: frame_w, ..Constraints::default() }).h;
        }
        self.nodes.get(id.0).map_or(s, |n| n.implicit_bounded(s))
    }

    pub(crate) fn box_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let Some(cfg) = self.box_cfg(id) else { return Size::default() };
        let vert = cfg.axis == Axis::Vertical;
        // an EditableToolBar's row: its children in the bar's order first (toolbar.rs); an
        // app's own order (set_order_fn)
        self.toolbar_order_if_due(id);
        self.row_order_if_due(id);
        if cfg.page_len >= 0.0 {
            self.hold_pages(id, vert, cfg.page_len);
        }
        let [pl, pr, pt, pb] = cfg.pads();
        let (pad_w, pad_h) = (pl + pr, pt + pb);
        let (pad_main, pad_cross) = if vert { (pad_h, pad_w) } else { (pad_w, pad_h) };

        // the cross axis is narrowed by padding; the main axis is left free, since
        // measuring is about finding out how much the children actually want
        let child = if vert {
            Constraints { max_w: if bounded(con.max_w) { (con.max_w - pad_w).max(0.0) } else { UNBOUNDED }, max_h: UNBOUNDED, ..Constraints::default() }
        } else {
            Constraints { max_w: UNBOUNDED, max_h: if bounded(con.max_h) { (con.max_h - pad_h).max(0.0) } else { UNBOUNDED }, ..Constraints::default() }
        };

        let (mut total, mut widest, mut shown) = (0.0f32, 0.0f32, 0);
        let count = self.child_count(id);
        for i in 0..count {
            let Some(it) = self.child_at(id, i).filter(|&k| self.laid_out(k) && self.toolbar_placed(id, k)) else { continue };
            // Layout.* margins are room a child takes, and across the layout they also
            // narrow what it is measured against
            let mc = self.node_copy(it, |n| margins_of(n, vert)).unwrap_or(0.0);
            let mut mine = child;
            if vert && bounded(mine.max_w) {
                mine.max_w = (mine.max_w - mc).max(0.0);
            }
            if !vert && bounded(mine.max_h) {
                mine.max_h = (mine.max_h - mc).max(0.0);
            }
            let s = self.measure(it, c, mine);
            let Some(n) = self.nodes.get(it.0) else { continue };
            total += preferred(n, !vert, main_of(cfg.axis, s)) + margins_of(n, !vert);
            let cr = preferred(n, vert, cross_of(cfg.axis, s)) + mc;
            if cr > widest {
                widest = cr;
            }
            shown += 1;
        }
        if shown > 1 {
            total += cfg.spacing * (shown - 1) as f32;
        }

        // A row with less room than its children want: those that fill give some back, as
        // arrange() will make them, and each one that does is measured again at the width
        // it will really have. A column of wrapping text beside a picture is taller at
        // that width than at the one it asked for, and the row has to be as tall as that.
        if !vert && bounded(con.max_w) && shown > 0 {
            let slack = (con.max_w - pad_w) - total;
            if slack < 0.0 {
                let mut room = 0.0f32;
                for i in 0..count {
                    if let Some(n) = self.child_at(id, i).filter(|&k| self.toolbar_placed(id, k)).and_then(|k| self.nodes.get(k.0))
                        && n.laid_out()
                        && fill_of(n, true) == 1
                    {
                        room += (preferred(n, true, n.measured().w) - n.min_w).max(0.0);
                    }
                }
                if room > 0.0 {
                    let f = (-slack / room).min(1.0);
                    widest = 0.0;
                    for i in 0..count {
                        let Some(it) = self.child_at(id, i).filter(|&k| self.laid_out(k)) else { continue };
                        let Some(n) = self.nodes.get(it.0) else { continue };
                        let mc = margins_of(n, false);
                        let mut s = n.measured();
                        if fill_of(n, true) == 1 {
                            let want = preferred(n, true, s.w);
                            let w = want - (want - n.min_w).max(0.0) * f;
                            if w < s.w - 0.5 {
                                let mut mine = child;
                                mine.max_w = w.max(0.0);
                                if bounded(mine.max_h) {
                                    mine.max_h = (mine.max_h - mc).max(0.0);
                                }
                                s = self.measure(it, c, mine);
                            }
                        }
                        let cr = self.node_copy(it, |n| preferred(n, false, s.h)).unwrap_or(0.0) + mc;
                        if cr > widest {
                            widest = cr;
                        }
                    }
                    total -= room.min(-slack);
                }
            }
        }
        total += pad_main;
        widest += pad_cross;
        if vert { Size { w: widest, h: total } } else { Size { w: total, h: widest } }
    }

    pub(crate) fn box_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some(cfg) = cx.tree.box_cfg(id) else { return };
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let (mirrored, pass_mirror, pass_inherit) = (n.mirrored(), n.pass_mirror, n.pass_inherit);
        let vert = cfg.axis == Axis::Vertical;
        cx.tree.toolbar_order_if_due(id);
        cx.tree.row_order_if_due(id);
        if cfg.page_len >= 0.0 {
            cx.tree.hold_pages(id, vert, cfg.page_len);
        }
        let [pl, pr, pt, pb] = cfg.pads();
        let content = Rect { x: final_rect.x + pl, y: final_rect.y + pt, w: (final_rect.w - pl - pr).max(0.0), h: (final_rect.h - pt - pb).max(0.0) };
        // what the row leaves out or floats at this width (an EditableToolBar's)
        let toolbar = cx.tree.toolbar_of_row(id).is_some();
        if toolbar {
            crate::toolbar::fit_begin(&mut cx.tree, id, c, content);
        }
        let (main_avail, cross_avail) = if vert { (content.h, content.w) } else { (content.w, content.h) };
        // layoutDirection, turned over again when the layout is mirrored
        let rtl = cfg.right_to_left != mirrored;

        // Measure again: the cross extent on offer here is the one actually granted, which
        // may differ from what measure_content() guessed.
        let kids: Vec<ItemId> = (0..cx.tree.child_count(id)).filter_map(|i| cx.tree.child_at(id, i)).filter(|&k| cx.tree.laid_out(k) && cx.tree.toolbar_placed(id, k)).collect();
        let mut shares: Vec<Share> = Vec::with_capacity(kids.len());
        let mut used = 0.0f32;
        for &it in &kids {
            let mc = cx.tree.node_copy(it, |n| margins_of(n, vert)).unwrap_or(0.0);
            let slot = (cross_avail - mc).max(0.0);
            let child = if vert { Constraints { max_w: slot, max_h: UNBOUNDED, ..Constraints::default() } } else { Constraints { max_w: UNBOUNDED, max_h: slot, ..Constraints::default() } };
            let s = cx.tree.measure(it, c, child);
            let Some(n) = cx.tree.nodes.get(it.0) else { continue };
            // Layout.fillWidth: true shares room like a stretch of at least 1, and gives
            // room back when there is too little; false keeps the preferred size whatever
            // `stretch` says; unwritten, `stretch` alone decides.
            let fill = fill_of(n, !vert);
            let sh = Share {
                size: preferred(n, !vert, main_of(cfg.axis, s)),
                min: if vert { n.min_h } else { n.min_w },
                max: if vert { n.max_h } else { n.max_w },
                weight: if fill == 1 { n.stretch.max(1.0) } else if fill == 0 { 0.0 } else { n.stretch },
                shrinks: fill == 1,
                attached: n.layout.is_some(),
                full: false,
                cell: n.layout.as_deref().is_some_and(|l| l.along != Align::Stretch),
                factor: n.layout.as_deref().map_or(-1, |l| if vert { l.stretch_v } else { l.stretch_h }),
                margin: margins_of(n, !vert),
            };
            used += sh.size + sh.margin;
            shares.push(sh);
        }
        let shown = shares.len();
        if shown > 1 {
            used += cfg.spacing * (shown - 1) as f32;
        }
        let slack = main_avail - used;
        // what nothing took, which Layout.centerIn splits round the children
        let mut unused = 0.0f32;

        // Layout.horizontalStretchFactor / verticalStretchFactor: once a child gives one,
        // room to spare is shared by the factors -- share_stretch().
        let mut by_stretch = false;
        if slack > 0.0 && shares.iter().any(|sh| sh.factor > 0) {
            let mut boxes: Vec<StretchBox> = shares
                .iter()
                .map(|sh| StretchBox { size: sh.size as f64 + sh.margin as f64, grows: sh.weight > 0.0 && (sh.cell || sh.max > sh.size), max: if sh.cell { UNBOUNDED as f64 } else { sh.max as f64 + sh.margin as f64 }, factor: sh.factor })
                .collect();
            let before: f64 = boxes.iter().map(|b| b.size).sum();
            if share_stretch(&mut boxes, slack as f64) {
                let mut after = 0.0f64;
                for (sh, b) in shares.iter_mut().zip(&boxes) {
                    after += b.size;
                    sh.size = (b.size - sh.margin as f64) as f32;
                }
                unused = (slack - (after - before) as f32).max(0.0);
                by_stretch = true;
            }
        }

        if slack > 0.0 && !by_stretch {
            // Room to spare goes by weight. A child that reaches its maximum stops there,
            // and what it could not take goes round again to the others if it wrote
            // Layout.*; otherwise it goes unused, as it always did.
            let mut remaining = slack;
            unused = slack;
            let mut round = 0;
            while round <= shares.len() && remaining > 0.001 {
                round += 1;
                let total: f32 = shares.iter().filter(|sh| sh.weight > 0.0 && !sh.full).map(|sh| sh.weight).sum();
                if total <= 0.0 {
                    break;
                }
                let (mut spent, mut clamped) = (0.0f32, false);
                for sh in shares.iter_mut() {
                    if sh.weight <= 0.0 || sh.full {
                        continue;
                    }
                    let mut add = remaining * (sh.weight / total);
                    // a cell with Layout.alignment along the line keeps what it is given
                    if sh.size + add > sh.max && !sh.cell {
                        let fits = (sh.max - sh.size).max(0.0);
                        if !sh.attached {
                            spent += add - fits; // not shared again
                        }
                        add = fits;
                        sh.full = true;
                        clamped = true;
                    }
                    sh.size += add;
                    spent += add;
                }
                remaining -= spent;
                unused = remaining;
                if !clamped {
                    break;
                }
            }
        } else if slack < 0.0 {
            // Too little room: children that fill give some back, each in proportion to
            // how far it is above its minimum. Whatever is still over is clipped.
            let room: f32 = shares.iter().filter(|sh| sh.shrinks).map(|sh| (sh.size - sh.min).max(0.0)).sum();
            if room > 0.0 {
                let f = (-slack / room).min(1.0);
                for sh in shares.iter_mut().filter(|sh| sh.shrinks) {
                    sh.size -= (sh.size - sh.min).max(0.0) * f;
                }
            }
        }

        let mut cursor = if vert { content.y } else { content.x };
        // a child centred in the layout (Layout.centerIn) puts the children in the middle
        // of the room they leave rather than at its start
        if unused > 0.0 && kids.iter().any(|&it| cx.tree.nodes.get(it.0).and_then(|n| n.layout.as_deref()).is_some_and(|l| l.center)) {
            cursor += unused * 0.5;
        }

        for (k, &it) in kids.iter().enumerate() {
            let Some(sh) = shares.get(k).copied() else { break };
            let Some(n) = cx.tree.nodes.get(it.0) else { continue };
            let mut s = n.measured();
            let (min_w, max_w, min_h, max_h, align) = (n.min_w, n.max_w, n.min_h, n.max_h, n.align);
            let (m_cross, m_main, before_cross, before_main) = (margins_of(n, vert), margins_of(n, !vert), margin_before(n, vert), margin_before(n, !vert));
            let (fill, along) = (fill_of(n, vert), n.layout.as_deref().map_or(Align::Stretch, |l| l.along));

            let main_sz = if vert { fit(sh.size, min_h, max_h) } else { fit(sh.size, min_w, max_w) };
            // its cell along the line: wider than the child only for a share that kept
            // room past its maximum
            let cell = if sh.cell { sh.size.max(main_sz) } else { main_sz };
            // across: the whole slot inside the margins when it fills, and its preferred
            // size placed by its alignment when not
            let slot = (cross_avail - m_cross).max(0.0);
            // a row that gave a child less width than it asked for measures it again at
            // that width, so its height is that of the lines it now has
            if !vert && main_sz < s.w - 0.5 {
                s = cx.tree.measure(it, c, Constraints { max_w: main_sz, max_h: slot, ..Constraints::default() });
            }
            let fills = if fill >= 0 { fill == 1 } else { align == Align::Stretch };
            let mut cross_sz = if fills { slot } else { cx.tree.node_copy(it, |n| preferred(n, vert, cross_of(cfg.axis, s))).unwrap_or(0.0) };
            cross_sz = if vert { fit(cross_sz, min_w, max_w.min(slot)) } else { fit(cross_sz, min_h, max_h.min(slot)) };

            let mut cross_pos = (if vert { content.x } else { content.y }) + before_cross;
            if align == Align::Center {
                cross_pos += (slot - cross_sz) * 0.5;
            } else if align == Align::End {
                cross_pos += slot - cross_sz;
            }
            cursor += before_main;
            let mut main_pos = cursor;
            if cell > main_sz {
                if along == Align::Center {
                    main_pos += (cell - main_sz) * 0.5;
                } else if along == Align::End {
                    main_pos += cell - main_sz;
                }
            }
            let mut r = if vert { Rect { x: cross_pos, y: main_pos, w: cross_sz, h: main_sz } } else { Rect { x: main_pos, y: cross_pos, w: main_sz, h: cross_sz } };
            // right to left is the same layout turned over about the content's centre
            if rtl {
                r.x = 2.0 * content.x + content.w - r.x - r.w;
            }
            cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
            Tree::arrange_to(cx, it, c, r, &mut *d);
            cursor += cell + (m_main - before_main) + cfg.spacing;
        }
        if toolbar {
            crate::toolbar::fit_end(cx, id, c, content, d);
        }
    }

    // ---- GridLayout ----

    /// Places children row-major, sizes the columns, then the rows. Runs from measuring
    /// and again from arranging, because the width actually granted may differ from the
    /// width that was guessed.
    fn grid_layout_solve(&mut self, id: ItemId, c: &Ctx, avail_w: f32) {
        let Some(crate::item::Kind::GridLayout(g)) = self.nodes.get(id.0).map(|n| &n.kind) else { return };
        let (columns, spacing, row_spacing, padding, uniform) = (g.columns, g.spacing, g.row_spacing, g.padding, g.uniform);
        let children = g.children.clone();
        // no more columns, rows or rows spanned than a grid has any use for
        const MOST_TRACKS: i32 = 16384;
        let ncols = if columns > 0 { columns.min(MOST_TRACKS) } else { 1 };
        let (gap_x, gap_y) = (spacing, if row_spacing >= 0.0 { row_spacing } else { spacing });
        let nc = ncols as usize;

        // ---- placement ----
        //
        // `occupied` is row-major, ncols per row, and grows as rows are reached. It is what
        // lets a rowSpan from above push later children along.
        let mut occupied: Vec<bool> = Vec::new();
        // col -1 marks a child that takes no part, and is skipped everywhere below
        let mut cells = vec![Cell { col: -1, row: -1, span_c: 1, span_r: 1 }; children.len()];
        let mut nrows = 1i32;
        // Spans, clamped once here so measure and arrange cannot disagree. Then the
        // children in order, in GridLayout's placement order: one given Layout.row or
        // Layout.column takes that cell (the other of the two is 0) and moves the flow
        // there, so the children after it go on from it; the rest take the next cell,
        // row-major, whose whole span is still free.
        let (mut row, mut col) = (0i32, 0i32);
        for (i, &it) in children.iter().enumerate() {
            let Some(n) = self.nodes.get(it.0).filter(|n| n.laid_out()) else { continue };
            let cell = &mut cells[i];
            cell.span_c = n.column_span.clamp(1, ncols);
            cell.span_r = n.row_span.clamp(1, MOST_TRACKS);
            let mut given = false;
            if let Some(l) = n.layout.as_deref().filter(|l| l.row >= 0 || l.column >= 0) {
                row = if l.row > 0 { l.row.min(MOST_TRACKS) } else { 0 };
                let ci = l.column.max(0);
                // a column past the grid is not taken (it flows the child from the given
                // row instead)
                if ci < ncols {
                    col = if ci + cell.span_c > ncols { ncols - cell.span_c } else { ci };
                    given = true;
                }
            }
            if !given {
                // the next cell whose span is free, wrapping to a new row as needed
                loop {
                    let mut free = col + cell.span_c <= ncols;
                    for dr in 0..cell.span_r {
                        for k in 0..cell.span_c {
                            if !free {
                                break;
                            }
                            let at = (row + dr) as usize * nc + (col + k) as usize;
                            free = !occupied.get(at).copied().unwrap_or(false);
                        }
                    }
                    if free {
                        break;
                    }
                    col += 1;
                    if col >= ncols {
                        col = 0;
                        row += 1;
                    }
                }
            }
            cell.col = col;
            cell.row = row;
            for dr in 0..cell.span_r {
                for k in 0..cell.span_c {
                    let at = (row + dr) as usize * nc + (col + k) as usize;
                    if at >= occupied.len() {
                        occupied.resize(at + 1, false);
                    }
                    occupied[at] = true;
                }
            }
            nrows = nrows.max(row + cell.span_r);
        }

        // ---- columns ----
        //
        // Start from content width, a spanning child split evenly across its columns. Too
        // wide: scale every column down together. Room to spare: give it to columns
        // holding a child that stretches, or share it evenly when none do. An unbounded
        // width keeps the content widths as-is.
        let mut width = vec![0.0f32; nc];
        let mut share = vec![0.0f32; nc];
        // Layout.horizontalStretchFactor: a column's is the largest of its children's; the
        // most a column grows to is the largest of its growing children's maxima.
        let mut factor = vec![-1i32; nc];
        let mut most = vec![0.0f32; nc];
        for (i, &it) in children.iter().enumerate() {
            let cell = cells[i];
            if cell.col < 0 {
                continue;
            }
            let s = self.measure(it, c, Constraints::default());
            let Some(n) = self.nodes.get(it.0) else { continue };
            let per = (preferred(n, true, s.w) + margins_of(n, true)) / cell.span_c as f32;
            // Layout.fillWidth: true asks for room like a stretch of 1; false for none
            let fill = fill_of(n, true);
            let weight = if fill == 1 { n.stretch.max(1.0) } else if fill == 0 { 0.0 } else { n.stretch };
            let f = n.layout.as_deref().map_or(-1, |l| l.stretch_h);
            let top = if weight > 0.0 { (n.max_w + margins_of(n, true)) / cell.span_c as f32 } else { per };
            for k in 0..cell.span_c {
                let ci = (cell.col + k) as usize;
                width[ci] = width[ci].max(per);
                share[ci] = share[ci].max(weight);
                factor[ci] = factor[ci].max(f);
                most[ci] = most[ci].max(top);
            }
        }
        if bounded(avail_w) {
            let usable = (avail_w - padding * 2.0 - gap_x * (ncols - 1) as f32).max(0.0);
            let (mut natural, mut share_total) = (0.0f32, 0.0f32);
            for i in 0..nc {
                natural += width[i];
                share_total += share[i];
            }
            if natural > usable {
                let k = if natural > 0.0 { usable / natural } else { 0.0 };
                for v in &mut width {
                    *v *= k;
                }
            } else {
                let slack = usable - natural;
                let mut boxes: Vec<StretchBox> = (0..nc).map(|i| StretchBox { size: width[i] as f64, grows: share[i] > 0.0, max: (most[i] as f64).max(width[i] as f64), factor: factor[i] }).collect();
                if share_stretch(&mut boxes, slack as f64) {
                    for i in 0..nc {
                        width[i] = boxes[i].size as f32;
                    }
                } else {
                    for i in 0..nc {
                        width[i] += if share_total > 0.0 { slack * (share[i] / share_total) } else { slack / ncols as f32 };
                    }
                }
            }
        }
        // uniformCellSizes: every column as wide as the room shared out evenly, or as the
        // widest when the width is not bounded
        if uniform {
            let each = if bounded(avail_w) { (avail_w - padding * 2.0 - gap_x * (ncols - 1) as f32).max(0.0) / ncols as f32 } else { width.iter().fold(0.0f32, |a, &v| a.max(v)) };
            width.fill(each);
        }
        let mut cols = vec![Track::default(); nc];
        let mut at_x = padding;
        for i in 0..nc {
            cols[i] = Track { pos: at_x, size: width[i] };
            at_x += width[i] + gap_x;
        }
        let content_w = at_x - gap_x + padding;

        // ---- rows, now that every cell's width is known ----
        let mut rows = vec![Track::default(); nrows as usize];
        for (i, &it) in children.iter().enumerate() {
            let cell = cells[i];
            if cell.col < 0 {
                continue;
            }
            let mh = self.node_copy(it, |n| margins_of(n, true)).unwrap_or(0.0);
            let bx = Constraints { max_w: (extent(&cols, cell.col, cell.span_c, gap_x) - mh).max(0.0), max_h: UNBOUNDED, ..Constraints::default() };
            let s = self.measure(it, c, bx);
            let Some(n) = self.nodes.get(it.0) else { continue };
            let per = (preferred(n, false, s.h) + margins_of(n, false)) / cell.span_r as f32;
            for r in 0..cell.span_r {
                let t = &mut rows[(cell.row + r) as usize];
                t.size = t.size.max(per);
            }
        }
        if uniform {
            let tallest = rows.iter().fold(0.0f32, |a, t| a.max(t.size));
            for t in &mut rows {
                t.size = tallest;
            }
        }
        let mut at_y = padding;
        for t in &mut rows {
            t.pos = at_y;
            at_y += t.size + gap_y;
        }
        let content_h = at_y - gap_y + padding;
        if let Some(crate::item::Kind::GridLayout(g)) = self.nodes.get_mut(id.0).map(|n| &mut n.kind) {
            (g.cols, g.rows, g.cells, g.content_w, g.content_h) = (cols, rows, cells, content_w, content_h);
        }
    }

    #[inline(always)]
    pub(crate) fn grid_layout_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        if <GridLayout as rdil_core::used::Optional>::used().on() { self.grid_layout_measure_content_made(id, c, con) } else { Default::default() }
    }

    fn grid_layout_measure_content_made(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        self.grid_layout_solve(id, c, con.max_w);
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(crate::item::Kind::GridLayout(g)) => Size { w: g.content_w, h: g.content_h },
            _ => Size::default(),
        }
    }

    #[inline(always)]
    pub(crate) fn grid_layout_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        if <GridLayout as rdil_core::used::Optional>::used().on() {
            Tree::grid_layout_arrange_made(cx, id, c, final_rect, d)
        }
    }

    fn grid_layout_arrange_made(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let (mirrored, pass_mirror, pass_inherit) = (n.mirrored(), n.pass_mirror, n.pass_inherit);
        cx.tree.grid_layout_solve(id, c, final_rect.w);
        let Some(crate::item::Kind::GridLayout(g)) = cx.tree.nodes.get(id.0).map(|n| &n.kind) else { return };
        // right to left, the first column is the rightmost: the grid turned over
        let rtl = g.right_to_left != mirrored;
        let (gap_x, gap_y) = (g.spacing, if g.row_spacing >= 0.0 { g.row_spacing } else { g.spacing });
        let (children, cols, mut rows, cells, content_h) = (g.children.clone(), g.cols.clone(), g.rows.clone(), g.cells.clone(), g.content_h);

        // Height to spare goes to the rows holding a child that fills its height
        // GridLayout gives it. A grid with none keeps its rows as they are.
        let spare = final_rect.h - content_h;
        if spare > 0.0 {
            let mut grows = vec![false; rows.len()];
            let mut factor = vec![-1i32; rows.len()];
            let mut most = vec![0.0f32; rows.len()];
            let mut count = 0;
            for (i, &it) in children.iter().enumerate() {
                let Some(cell) = cells.get(i).copied().filter(|cell| cell.col >= 0) else { continue };
                let Some(n) = cx.tree.nodes.get(it.0).filter(|n| fill_of(n, false) == 1) else { continue };
                let f = n.layout.as_deref().map_or(-1, |l| l.stretch_v);
                let top = (n.max_h + margins_of(n, false)) / cell.span_r as f32;
                for r in 0..cell.span_r {
                    let ri = (cell.row + r) as usize;
                    factor[ri] = factor[ri].max(f);
                    most[ri] = most[ri].max(top);
                    if !grows[ri] {
                        grows[ri] = true;
                        count += 1;
                    }
                }
            }
            // Layout.verticalStretchFactor: shared by the factors; without one, evenly
            // among the rows that grow
            let mut boxes: Vec<StretchBox> = (0..rows.len()).map(|r| StretchBox { size: rows[r].size as f64, grows: grows[r], max: (most[r] as f64).max(rows[r].size as f64), factor: factor[r] }).collect();
            if count > 0 && share_stretch(&mut boxes, spare as f64) {
                let mut shift = 0.0f32;
                for r in 0..rows.len() {
                    rows[r].pos += shift;
                    let grew = boxes[r].size as f32 - rows[r].size;
                    rows[r].size += grew;
                    shift += grew;
                }
            } else if count > 0 {
                let per = spare / count as f32;
                let mut shift = 0.0f32;
                for r in 0..rows.len() {
                    rows[r].pos += shift;
                    if grows[r] {
                        rows[r].size += per;
                        shift += per;
                    }
                }
            }
        }

        for (i, &it) in children.iter().enumerate() {
            let Some(cell) = cells.get(i).copied().filter(|cell| cell.col >= 0) else { continue };
            let Some(n) = cx.tree.nodes.get(it.0) else { continue };
            // the cell inside the child's Layout.* margins
            let w = (extent(&cols, cell.col, cell.span_c, gap_x) - margins_of(n, true)).max(0.0);
            let h = (extent(&rows, cell.row, cell.span_r, gap_y) - margins_of(n, false)).max(0.0);
            let cell_x = final_rect.x + cols[cell.col as usize].pos + margin_before(n, true);
            let cy = final_rect.y + rows[cell.row as usize].pos + margin_before(n, false);
            // measured() is from solve()'s row pass, taken at this cell's width. A child
            // fills its cell's width by `alignment: stretch` and its height unless
            // Layout.alignment gave a vertical flag -- in both cases unless it wrote
            // Layout.fillWidth or fillHeight, which decide.
            let s = n.measured();
            let (fill_w, fill_h) = (fill_of(n, true), fill_of(n, false));
            let va = n.layout.as_deref().map_or(Align::Stretch, |l| l.v_align);
            let wide = if fill_w >= 0 { fill_w == 1 } else { n.align == Align::Stretch };
            let tall = if fill_h >= 0 { fill_h == 1 } else { va == Align::Stretch };
            let iw = if wide { w } else { preferred(n, true, s.w).min(w) };
            let ih = if tall { h } else { preferred(n, false, s.h).min(h) };
            let mut ix = cell_x;
            if n.align == Align::Center {
                ix += (w - iw) * 0.5;
            } else if n.align == Align::End {
                ix += w - iw;
            }
            let mut iy = cy;
            if va == Align::Center {
                iy += (h - ih) * 0.5;
            } else if va == Align::End {
                iy += h - ih;
            }
            if rtl {
                ix = 2.0 * final_rect.x + final_rect.w - ix - iw;
            }
            cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
            Tree::arrange_to(cx, it, c, Rect { x: ix, y: iy, w: iw, h: ih }, &mut *d);
        }
    }

    // ---- the positioners ----

    fn positioner_cfg(&self, id: ItemId) -> Option<(Positioner, bool)> {
        use crate::item::Kind;
        let strip = |p: &Positioner| Positioner { children: Vec::new(), panel: Panel::default(), ..*p };
        match &self.nodes.get(id.0)?.kind {
            Kind::Row(p) => Some((strip(p), true)),
            Kind::Column(p) => Some((strip(p), false)),
            Kind::Flow(f) => Some((strip(&f.pos), false)),
            Kind::Grid(g) => Some((strip(&g.pos), false)),
            _ => None,
        }
    }

    /// Along the line the children are measured with no limit -- a positioner does not
    /// share out room -- and across it against what the positioner was offered, so a
    /// child's `height: 100%` in a Row is the Row's height.
    pub(crate) fn line_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let Some((p, horiz)) = self.positioner_cfg(id) else { return Size::default() };
        let [pl, pr, pt, pb] = p.pads();
        let mut child = Constraints::default();
        if horiz {
            child.max_h = if bounded(con.max_h) { (con.max_h - pt - pb).max(0.0) } else { UNBOUNDED };
        } else {
            child.max_w = if bounded(con.max_w) { (con.max_w - pl - pr).max(0.0) } else { UNBOUNDED };
        }
        let (mut along, mut across, mut shown) = (0.0f32, 0.0f32, 0);
        for i in 0..self.child_count(id) {
            let Some(it) = self.child_at(id, i).filter(|&k| self.laid_out(k)) else { continue };
            let s = self.measure(it, c, child);
            if !self.node_copy(it, |n| positioned(n, s, !horiz, horiz)).unwrap_or(false) {
                continue;
            }
            along += if horiz { s.w } else { s.h };
            across = across.max(if horiz { s.h } else { s.w });
            shown += 1;
        }
        if shown > 1 {
            along += p.spacing * (shown - 1) as f32;
        }
        if horiz { Size { w: along + pl + pr, h: across + pt + pb } } else { Size { w: across + pl + pr, h: along + pt + pb } }
    }

    /// Across the line, an anchor to the positioner itself says where a child goes, as
    /// Row and Column let one: these are the ones the compiler cannot turn into an
    /// alignment -- a component's root anchoring itself to whatever holds it.
    fn cross_align(&self, it: ItemId, this: ItemId, horiz: bool) -> Align {
        let Some(n) = self.nodes.get(it.0) else { return Align::Stretch };
        let Some(a) = n.anchors.as_deref() else { return n.align };
        let to_me = |r: &AnchorRef| matches!(r.item, AnchorTarget::Parent) || r.item == AnchorTarget::Item(this);
        if horiz {
            if to_me(&a.vcenter) {
                return Align::Center;
            }
            if to_me(&a.bottom) {
                return Align::End;
            }
            if to_me(&a.top) {
                return Align::Start;
            }
        } else {
            if to_me(&a.hcenter) {
                return Align::Center;
            }
            if to_me(&a.right) {
                return Align::End;
            }
            if to_me(&a.left) {
                return Align::Start;
            }
        }
        n.align
    }

    /// Where an item's baseline is, in screen px, as it was last placed: its own (a
    /// Text's), else the first one inside it, else its top.
    fn first_baseline(&self, it: ItemId) -> f32 {
        let frame = self.frame(it);
        if self.baseline(it) > 0.0 {
            return frame.y + self.baseline(it);
        }
        for i in 0..self.child_count(it) {
            let Some(ch) = self.child_at(it, i) else { continue };
            if self.nodes.get(ch.0).is_some_and(|n| n.visible) {
                let b = self.first_baseline(ch);
                if b > self.frame(ch).y {
                    return b;
                }
            }
        }
        frame.y
    }

    /// One after another from the start of the line -- from the right edge, for a Row laid
    /// out right to left -- each placed across the line by its alignment.
    pub(crate) fn line_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some((p, horiz)) = cx.tree.positioner_cfg(id) else { return };
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let (mirrored, pass_mirror, pass_inherit) = (n.mirrored(), n.pass_mirror, n.pass_inherit);
        let inn = inner(final_rect, p.pads());
        let mut child = Constraints::default();
        if horiz {
            child.max_h = inn.h;
        } else {
            child.max_w = inn.w;
        }
        // layoutDirection, turned over again when mirrored. A Column has none, but
        // mirrored, its anchored children's alignment across it is turned over.
        let rtl = horiz && (p.right_to_left != mirrored);
        let mut cursor = if horiz { if rtl { inn.right() } else { inn.x } } else { inn.y };
        cx.tree.vt_scan(id, c);
        for i in 0..cx.tree.child_count(id) {
            let Some(it) = cx.tree.child_at(id, i).filter(|&k| cx.tree.laid_out(k)) else { continue };
            let s = cx.tree.measure(it, c, child);
            let Some(n) = cx.tree.nodes.get(it.0) else { continue };
            let (x, y) = (n.x, n.y);
            if !positioned(n, s, !horiz, horiz) {
                // where the next one goes, taking no room and no spacing
                cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
                Tree::arrange_to(cx, it, c, if horiz { Rect { x: if rtl { cursor - s.w } else { cursor }, y: inn.y, w: s.w, h: s.h } } else { Rect { x: inn.x, y: cursor, w: s.w, h: s.h } }, &mut *d);
                continue;
            }
            if horiz {
                let at_x = if rtl { cursor - s.w } else { cursor };
                cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
                // a child's own y moves it across the line, as a Row leaves it
                let mut at_y = align_in(cx.tree.cross_align(it, id, true), inn.y, inn.h, s.h) + y;
                // anchors.baseline on a sibling placed before it: its baseline on that
                // sibling's line
                let base = cx.tree.nodes.get(it.0).and_then(|n| n.anchors.as_deref()).map(|a| (a.baseline, a.baseline_offset));
                if let Some((AnchorRef { item: AnchorTarget::Item(sib), line }, offset)) = base
                    && sib != id
                    && cx.tree.nodes.get(sib.0).is_some_and(|sn| sn.parent == Some(id))
                {
                    let f = cx.tree.frame(sib);
                    let at = match line {
                        AnchorLine::Top => f.y,
                        AnchorLine::Bottom => f.y + f.h,
                        AnchorLine::VCenter => f.y + f.h * 0.5,
                        _ => cx.tree.first_baseline(sib),
                    };
                    at_y = at - cx.tree.baseline(it) + offset;
                }
                let r = shown_rect(cx, &mut *d, id, it, i as i32, Rect { x: at_x, y: at_y, w: s.w, h: s.h });
                Tree::arrange_to(cx, it, c, r, &mut *d);
                cursor = if rtl { cursor - s.w - p.spacing } else { cursor + s.w + p.spacing };
            } else {
                // ...and a child's own x, across a Column. Mirrored, what its anchors said
                // is turned over, as anchors mirror; a child with none stays where its
                // x says, a Column takes no part in mirroring and leaves it.
                let across = cx.tree.cross_align(it, id, false);
                let mut at_x = align_in(across, inn.x, inn.w, s.w) + x;
                if mirrored && across != Align::Stretch {
                    at_x = 2.0 * inn.x + inn.w - at_x - s.w;
                }
                cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
                let r = shown_rect(cx, &mut *d, id, it, i as i32, Rect { x: at_x, y: cursor, w: s.w, h: s.h });
                Tree::arrange_to(cx, it, c, r, &mut *d);
                cursor += s.h + p.spacing;
            }
        }
        cx.tree.vt_done(id);
    }

    /// Lays a Flow's children out against `wrap`; into `into`, when given, placing them.
    fn flow_lay(&mut self, id: ItemId, c: &Ctx, wrap: f32, into: Option<Rect>, placed: &mut Vec<(ItemId, Option<i32>, Rect)>) -> Size {
        let Some(crate::item::Kind::Flow(f)) = self.nodes.get(id.0).map(|n| &n.kind) else { return Size::default() };
        let (ltr, right_to_left, spacing) = (!f.top_to_bottom, f.pos.right_to_left, f.pos.spacing);
        let (mirrored, pass_mirror, pass_inherit) = self.node_copy(id, |n| (n.mirrored(), n.pass_mirror, n.pass_inherit)).unwrap_or((false, false, false));
        let rtl = right_to_left != mirrored; // mirrored turns it over again
        // what a child measures against: the extent lines wrap at, along the line, and no
        // limit across it
        let mut child = Constraints::default();
        if ltr {
            child.max_w = wrap;
        } else {
            child.max_h = wrap;
        }
        // where the next child starts along its line; where the current line starts across
        // the lines; how thick it is so far; the longest line
        let (mut along, mut line, mut thick, mut widest) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut fresh, mut any) = (true, false);
        for i in 0..self.child_count(id) {
            let Some(it) = self.child_at(id, i).filter(|&k| self.laid_out(k)) else { continue };
            let s = self.measure(it, c, child);
            let (len, side) = if ltr { (s.w, s.h) } else { (s.h, s.w) };
            let place = |into: Rect, along: f32, line: f32| {
                if ltr {
                    Rect { x: if rtl { into.right() - along - s.w } else { into.x + along }, y: into.y + line, w: s.w, h: s.h }
                } else {
                    Rect { x: if rtl { into.right() - line - s.w } else { into.x + line }, y: into.y + along, w: s.w, h: s.h }
                }
            };
            if !self.node_copy(it, |n| positioned(n, s, !ltr, ltr)).unwrap_or(false) {
                // where the next one goes, taking no room and no spacing
                if let Some(into) = into {
                    self.resolve_child_mirror(it, pass_mirror, pass_inherit);
                    placed.push((it, None, place(into, along, line)));
                }
                continue;
            }
            // a child that does not fit starts a new line, unless it is the first on its
            // line, which goes there however long it is
            if !fresh && bounded(wrap) && along + len > wrap {
                line += thick + spacing;
                along = 0.0;
                thick = 0.0;
            }
            if let Some(into) = into {
                self.resolve_child_mirror(it, pass_mirror, pass_inherit);
                placed.push((it, Some(i as i32), place(into, along, line)));
            }
            widest = widest.max(along + len);
            along += len + spacing;
            thick = thick.max(side);
            fresh = false;
            any = true;
        }
        let across = if any { line + thick } else { 0.0 };
        if ltr { Size { w: widest, h: across } } else { Size { w: across, h: widest } }
    }

    #[inline(always)]
    pub(crate) fn flow_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        if <Flow as rdil_core::used::Optional>::used().on() { self.flow_measure_content_made(id, c, con) } else { Default::default() }
    }

    fn flow_measure_content_made(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let Some(crate::item::Kind::Flow(f)) = self.nodes.get(id.0).map(|n| &n.kind) else { return Size::default() };
        let ([pl, pr, pt, pb], ttb) = (f.pos.pads(), f.top_to_bottom);
        let wrap = if ttb {
            if bounded(con.max_h) { (con.max_h - pt - pb).max(0.0) } else { UNBOUNDED }
        } else if bounded(con.max_w) {
            (con.max_w - pl - pr).max(0.0)
        } else {
            UNBOUNDED
        };
        let s = self.flow_lay(id, c, wrap, None, &mut Vec::new());
        Size { w: s.w + pl + pr, h: s.h + pt + pb }
    }

    /// Read with no width to measure against, a Flow never wraps, so it is measured again
    /// at the width it has (top to bottom: at its height, which says how wide the columns
    /// make it), as a wrapping Text's implicit height is.
    #[inline(always)]
    pub(crate) fn flow_implicit_size(&mut self, id: ItemId, c: &Ctx) -> Size {
        if <Flow as rdil_core::used::Optional>::used().on() { self.flow_implicit_size_made(id, c) } else { Default::default() }
    }

    fn flow_implicit_size_made(&mut self, id: ItemId, c: &Ctx) -> Size {
        let mut s = self.flow_measure_content(id, c, Constraints::default());
        let Some(n) = self.nodes.get(id.0) else { return s };
        let ttb = matches!(&n.kind, crate::item::Kind::Flow(f) if f.top_to_bottom);
        let frame = n.frame;
        if ttb {
            // the height it gives itself, when it does: known before the first layout
            let own = n.h_mode == SizeMode::Affine && n.h_frac == 0.0 && n.h_off > 0.0;
            let at_h = if own { n.h_off } else { frame.h };
            if at_h > 0.0 {
                s.w = self.flow_measure_content(id, c, Constraints { max_h: at_h, ..Constraints::default() }).w;
            }
        } else if frame.w > 0.0 {
            s.h = self.flow_measure_content(id, c, Constraints { max_w: frame.w, ..Constraints::default() }).h;
        }
        self.nodes.get(id.0).map_or(s, |n| n.implicit_bounded(s))
    }

    #[inline(always)]
    pub(crate) fn flow_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        if <Flow as rdil_core::used::Optional>::used().on() {
            Tree::flow_arrange_made(cx, id, c, final_rect, d)
        }
    }

    fn flow_arrange_made(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let crate::item::Kind::Flow(f) = &n.kind else { return };
        let (inn, ttb) = (inner(final_rect, f.pos.pads()), f.top_to_bottom);
        let mut placed = Vec::new();
        cx.tree.vt_scan(id, c);
        cx.tree.flow_lay(id, c, if ttb { inn.h } else { inn.w }, Some(inn), &mut placed);
        for (it, index, r) in placed {
            let r = match index {
                Some(i) => shown_rect(cx, &mut *d, id, it, i, r),
                None => r,
            };
            Tree::arrange_to(cx, it, c, r, &mut *d);
        }
        cx.tree.vt_done(id);
    }

    /// Whether `it` has a cell of the grid. Read after solve() has measured it.
    fn in_cell(&self, it: ItemId) -> bool {
        self.nodes.get(it.0).is_some_and(|n| n.laid_out() && positioned(n, n.measured(), false, false))
    }

    fn grid_solve(&mut self, id: ItemId, c: &Ctx) {
        let Some(crate::item::Kind::Grid(g)) = self.nodes.get(id.0).map(|n| &n.kind) else { return };
        let (columns, rows_given, ttb) = (g.columns, g.rows, g.top_to_bottom);
        let gap_x = if g.column_spacing >= 0.0 { g.column_spacing } else { g.pos.spacing };
        let gap_y = if g.row_spacing >= 0.0 { g.row_spacing } else { g.pos.spacing };
        let children = g.pos.children.clone();
        let mut n = 0i32;
        for &it in &children {
            if self.laid_out(it) {
                let s = self.measure(it, c, Constraints::default());
                if self.node_copy(it, |k| positioned(k, s, false, false)).unwrap_or(false) {
                    n += 1;
                }
            }
        }
        // The shape: columns if given, then enough rows for everything; else enough
        // columns for the rows given; else four columns.
        let mut cols = 4i32;
        let mut nrows;
        if columns > 0 {
            cols = columns;
            nrows = if n > 0 { (n - 1) / cols + 1 } else { 1 };
            if rows_given > nrows {
                nrows = rows_given;
            }
        } else if rows_given > 0 {
            nrows = rows_given;
            cols = if n > 0 { (n - 1) / nrows + 1 } else { 1 };
        } else {
            nrows = if n > 0 { (n - 1) / cols + 1 } else { 1 };
        }
        cols = cols.max(1);
        nrows = nrows.max(1);
        // Left to right, the columns fill before the next row starts; top to bottom, the
        // rows fill before the next column does. Only the tracks that hold something take
        // room.
        let cell_of = |k: i32| if ttb { (k / nrows, k % nrows) } else { (k % cols, k / cols) };
        let placed: Vec<ItemId> = children.iter().copied().filter(|&it| self.in_cell(it)).collect();
        let (mut used_c, mut used_r) = (0i32, 0i32);
        for k in 0..placed.len() as i32 {
            let (col, row) = cell_of(k);
            used_c = used_c.max(col + 1);
            used_r = used_r.max(row + 1);
        }
        let mut col_tracks = vec![Track::default(); used_c as usize];
        let mut row_tracks = vec![Track::default(); used_r as usize];
        for (k, &it) in placed.iter().enumerate() {
            let (col, row) = cell_of(k as i32);
            let s = self.node_copy(it, |n| n.measured()).unwrap_or_default();
            col_tracks[col as usize].size = col_tracks[col as usize].size.max(s.w);
            row_tracks[row as usize].size = row_tracks[row as usize].size.max(s.h);
        }
        let mut at = 0.0f32;
        for t in &mut col_tracks {
            t.pos = at;
            at += t.size + gap_x;
        }
        at = 0.0;
        for t in &mut row_tracks {
            t.pos = at;
            at += t.size + gap_y;
        }
        if let Some(crate::item::Kind::Grid(g)) = self.nodes.get_mut(id.0).map(|n| &mut n.kind) {
            (g.cols, g.row_tracks, g.shape_cols, g.shape_rows) = (col_tracks, row_tracks, cols, nrows);
        }
    }

    #[inline(always)]
    pub(crate) fn grid_measure_content(&mut self, id: ItemId, c: &Ctx) -> Size {
        if <Grid as rdil_core::used::Optional>::used().on() { self.grid_measure_content_made(id, c) } else { Default::default() }
    }

    fn grid_measure_content_made(&mut self, id: ItemId, c: &Ctx) -> Size {
        self.grid_solve(id, c);
        let Some(crate::item::Kind::Grid(g)) = self.nodes.get(id.0).map(|n| &n.kind) else { return Size::default() };
        let w = g.cols.last().map_or(0.0, |t| t.pos + t.size);
        let h = g.row_tracks.last().map_or(0.0, |t| t.pos + t.size);
        let [pl, pr, pt, pb] = g.pos.pads();
        Size { w: w + pl + pr, h: h + pt + pb }
    }

    /// Each child in its cell at its own size, placed inside the cell by the grid's item
    /// alignments. Right to left, the columns run from the right edge.
    #[inline(always)]
    pub(crate) fn grid_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        if <Grid as rdil_core::used::Optional>::used().on() {
            Tree::grid_arrange_made(cx, id, c, final_rect, d)
        }
    }

    fn grid_arrange_made(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let (mirrored, pass_mirror, pass_inherit) = (n.mirrored(), n.pass_mirror, n.pass_inherit);
        cx.tree.grid_solve(id, c);
        let Some(crate::item::Kind::Grid(g)) = cx.tree.nodes.get(id.0).map(|n| &n.kind) else { return };
        let inn = inner(final_rect, g.pos.pads());
        let (cols, nrows, ttb) = (g.shape_cols, g.shape_rows, g.top_to_bottom);
        let rtl = g.pos.right_to_left != mirrored; // mirrored turns it over again
        let (h_align, v_align) = (g.h_item_align, g.v_item_align);
        let (col_tracks, row_tracks, children) = (g.cols.clone(), g.row_tracks.clone(), g.pos.children.clone());
        let mut k = 0i32;
        cx.tree.vt_scan(id, c);
        for (index, &it) in children.iter().enumerate() {
            if !cx.tree.laid_out(it) {
                continue;
            }
            let s = cx.tree.node_copy(it, |n| n.measured()).unwrap_or_default();
            if !cx.tree.in_cell(it) {
                // at the corner, taking no cell
                cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
                Tree::arrange_to(cx, it, c, Rect { x: inn.x, y: inn.y, w: s.w, h: s.h }, &mut *d);
                continue;
            }
            let (col, row) = if ttb { (k / nrows, k % nrows) } else { (k % cols, k / cols) };
            let (ct, rt) = (col_tracks[col as usize], row_tracks[row as usize]);
            // right to left is the grid turned over, so the item alignment inside a cell
            // turns over with it, as effective alignment does
            let mut at_x = align_in(h_align, inn.x + ct.pos, ct.size, s.w);
            if rtl {
                at_x = 2.0 * inn.x + inn.w - at_x - s.w;
            }
            cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
            let r = shown_rect(cx, &mut *d, id, it, index as i32, Rect { x: at_x, y: align_in(v_align, inn.y + rt.pos, rt.size, s.h), w: s.w, h: s.h });
            Tree::arrange_to(cx, it, c, r, &mut *d);
            k += 1;
        }
        cx.tree.vt_done(id);
    }

    // ---- StackLayout ----

    /// The page a StackLayout shows. A Timer takes no part in layout, so it is not a page
    /// and does not count.
    #[inline(always)]
    pub fn stack_current(&self, id: ItemId) -> Option<ItemId> {
        if <StackLayout as rdil_core::used::Optional>::used().on() { self.stack_current_made(id) } else { None }
    }

    fn stack_current_made(&self, id: ItemId) -> Option<ItemId> {
        let Some(crate::item::Kind::StackLayout(s)) = self.nodes.get(id.0).map(|n| &n.kind) else { return None };
        if s.current_index < 0 {
            return None;
        }
        s.children.iter().copied().filter(|&k| self.nodes.get(k.0).is_some_and(|n| !n.no_layout)).nth(s.current_index as usize)
    }

    /// How many pages a StackLayout has.
    pub fn stack_count(&self, id: ItemId) -> i32 {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(crate::item::Kind::StackLayout(s)) => s.children.iter().filter(|&&k| self.nodes.get(k.0).is_some_and(|n| !n.no_layout)).count() as i32,
            _ => 0,
        }
    }

    /// Writes a StackLayout's currentIndex: a new one arranges the stack again and asks
    /// for a layout pass.
    pub fn set_stack_index(&mut self, id: ItemId, index: i32) {
        let Some(crate::item::Kind::StackLayout(s)) = self.nodes.get_mut(id.0).map(|n| &mut n.kind) else { return };
        if s.current_index != index {
            s.current_index = index;
            self.rearrange(id);
            self.request_layout();
        }
    }

    /// As big as the largest child, shown or not, so switching pages does not move
    /// whatever is around the stack.
    #[inline(always)]
    pub(crate) fn stack_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        if <StackLayout as rdil_core::used::Optional>::used().on() { self.stack_measure_content_made(id, c, con) } else { Default::default() }
    }

    fn stack_measure_content_made(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let child = Constraints { max_w: con.max_w, max_h: con.max_h, ..Constraints::default() };
        let (mut w, mut h) = (0.0f32, 0.0f32);
        for i in 0..self.child_count(id) {
            let Some(it) = self.child_at(id, i).filter(|&k| self.laid_out(k)) else { continue };
            let s = self.measure(it, c, child);
            w = w.max(s.w);
            h = h.max(s.h);
        }
        Size { w, h }
    }

    #[inline(always)]
    pub(crate) fn stack_implicit_size(&mut self, id: ItemId, c: &Ctx) -> Size {
        if <StackLayout as rdil_core::used::Optional>::used().on() { self.stack_implicit_size_made(id, c) } else { Default::default() }
    }

    fn stack_implicit_size_made(&mut self, id: ItemId, c: &Ctx) -> Size {
        let mut s = self.stack_measure_content(id, c, Constraints::default());
        let frame_w = self.frame(id).w;
        if frame_w > 0.0 {
            s.h = self.stack_measure_content(id, c, Constraints { max_w: frame_w, ..Constraints::default() }).h;
        }
        self.nodes.get(id.0).map_or(s, |n| n.implicit_bounded(s))
    }

    #[inline(always)]
    pub(crate) fn stack_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        if <StackLayout as rdil_core::used::Optional>::used().on() {
            Tree::stack_arrange_made(cx, id, c, final_rect, d)
        }
    }

    fn stack_arrange_made(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let (pass_mirror, pass_inherit) = (n.pass_mirror, n.pass_inherit);
        let child = Constraints { max_w: final_rect.w, max_h: final_rect.h, ..Constraints::default() };
        // only the page shown: another keeps its marks until it is shown, when writing
        // currentIndex brings the stack back here
        let shown = cx.tree.stack_current(id);
        for i in 0..cx.tree.child_count(id) {
            let Some(it) = cx.tree.child_at(id, i) else { continue };
            let Some(k) = cx.tree.nodes.get(it.0) else { continue };
            if !k.laid_out() || (Some(it) != shown && !k.no_layout) {
                continue;
            }
            cx.tree.measure(it, c, child);
            cx.tree.resolve_child_mirror(it, pass_mirror, pass_inherit);
            Tree::arrange_to(cx, it, c, final_rect, &mut *d);
        }
    }
}
