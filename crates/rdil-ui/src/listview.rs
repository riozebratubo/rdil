//! ListView: a Flickable whose content is the rows of a model, with an element only for
//! the rows in view (dil_view.h, dil_view.cpp). GridView's and MasonryView's placing is
//! here too, as in DIL (a grid is a list of cells); their makers are in gridview.rs.
//!
//! A view does not know what its delegate is. It holds a [`Fire`] token ([`ViewDelegate`])
//! and asks the screen through it, with an [`Args::View`] saying what is asked: how many
//! rows there are, and to make, drop, re-point and tell a copy of the delegate block. The
//! copies are the component's (D33); the view knows each by the number `Make` answered
//! with, which must stay that copy's while it lives, and by its item.
//!
//! The view decides which rows have a copy -- those within cacheBuffer of what shows --
//! and where each one goes. A row's size along the view is measured the first time it has
//! a copy and remembered; rows never measured count as the average of those that were, so
//! the content's size is an estimate until every row has been seen. When a
//! row's measured size turns out different from that estimate, the row the view is showing
//! keeps its place on screen and the content moves around it.
//!
//! In rdil a view is a Flickable item (`Kind::Flickable`) with a [`ListView`] beside it in
//! the tree. The rows are made and placed inside its arrange, as in DIL (D35):
//! [`arrange_rows`], which is handed the `Cx` and the dispatcher.
//!
//! A view with transitions has a [`crate::view_transition::ViewTransitioner`] under its id.

use crate::Cx;
use crate::fling;
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Tree};
use crate::model::{ModelOp, ModelOpKind};
use crate::values::{Constraints, Ctx, Rect, Size, UNBOUNDED, Vec2};
use crate::view_transition as vt;
use rdil_core::keys;
use std::cell::RefCell;

/// However small a delegate measures, a row counts as this many px when working out how
/// many rows fill the viewport: an empty delegate cannot make a view create every row it
/// has.
const MIN_ROW: f32 = 1.0;
/// And a placement never makes more copies than this, whatever it works out.
const MAX_LIVE: i32 = 4096;

/// A copy of the delegate block (or of the section delegate), as the component names it.
pub type CopyKey = u64;

/// What a view asks its screen. Fields named `out_*` are answers.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewCall {
    /// How many rows the model has now.
    Count { out_rows: i32 },
    /// A copy for `row`, computed once, so it can be measured. Its item is not to be put
    /// in any container: the view does that. Left None when none could be made.
    Make { row: i32, out: Option<(CopyKey, ItemId)> },
    /// A copy that is no longer needed: destroyed.
    Drop { copy: CopyKey },
    /// A copy now shows `row` (its index moved).
    Index { copy: CopyKey, row: i32 },
    /// A copy whose row changed.
    Changed { copy: CopyKey, fields: u64 },
    /// reuseItems: a copy set aside for a later row, and taken back for one.
    Pooled { copy: CopyKey },
    Reused { copy: CopyKey, row: i32 },
    /// The label of the section `row` is in.
    Section { row: i32, out_text: String },
    /// A copy of the section delegate, made with a label.
    MakeSection { text: String, out: Option<(CopyKey, ItemId)> },
    DropSection { copy: CopyKey },
    SectionText { copy: CopyKey, text: String },
    /// ListView.onAdd and onRemove.
    Added { copy: CopyKey },
    Removing { copy: CopyKey },
    /// A DelegateModel's persistedItems: whether `row`'s copy is kept when it leaves the
    /// window.
    Persisted { row: i32, out_kept: bool },
    /// The content's end came within endReachedThreshold of the viewport's.
    EndReached,
    /// A PathView's: the copy's place on the path moved, so what it reads of PathView.* is
    /// computed again, now.
    Placed { copy: CopyKey },
}

/// What generated code gives a view for the copies of its delegate block: whom to ask, and
/// which of the optional things it answers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewDelegate {
    pub fire: Option<Fire>,
    /// `Pooled` and `Reused` are answered; without it a copy leaving is dropped.
    pub pools: bool,
    /// sections: `Section` and the section copies
    pub sections: bool,
    pub added: bool,
    pub removing: bool,
    pub persisted: bool,
    pub end_reached: bool,
    /// a PathView's delegate reads PathView.*: `Placed` is answered
    pub placed: bool,
}

// What generated code turns numbers into.
impl Range {
    pub fn of(v: i32) -> Range {
        match v {
            1 => Range::ApplyRange,
            2 => Range::StrictlyEnforceRange,
            _ => Range::NoHighlightRange,
        }
    }
}
impl Snap {
    pub fn of(v: i32) -> Snap {
        match v {
            1 => Snap::SnapToItem,
            2 => Snap::SnapOneItem,
            _ => Snap::NoSnap,
        }
    }
}
impl Place {
    pub fn of(v: i32) -> Place {
        match v {
            1 => Place::Overlay,
            2 => Place::PullBack,
            _ => Place::Inline,
        }
    }
}
impl Position {
    pub fn of(v: i32) -> Position {
        match v {
            1 => Position::Center,
            2 => Position::End,
            3 => Position::Visible,
            4 => Position::Contain,
            5 => Position::SnapPosition,
            _ => Position::Beginning,
        }
    }
}

impl ViewProps {
    // A GridView's own, kept in its shape.
    pub fn cell_width_mut(&mut self) -> &mut f32 {
        match &mut self.shape {
            Shape::Grid { cell_width, .. } => cell_width,
            _ => panic!("not a GridView"),
        }
    }
    pub fn cell_height_mut(&mut self) -> &mut f32 {
        match &mut self.shape {
            Shape::Grid { cell_height, .. } => cell_height,
            _ => panic!("not a GridView"),
        }
    }
    pub fn flow_mut(&mut self) -> &mut GridFlow {
        match &mut self.shape {
            Shape::Grid { flow, .. } => flow,
            _ => panic!("not a GridView"),
        }
    }
    // A MasonryView's own.
    pub fn columns_mut(&mut self) -> &mut i32 {
        match &mut self.shape {
            Shape::Masonry { columns, .. } => columns,
            _ => panic!("not a MasonryView"),
        }
    }
    pub fn column_spacing_mut(&mut self) -> &mut f32 {
        match &mut self.shape {
            Shape::Masonry { column_spacing, .. } => column_spacing,
            _ => panic!("not a MasonryView"),
        }
    }
}

/// highlightRangeMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    #[default]
    NoHighlightRange,
    /// a row made current is moved into [begin, end] of the viewport
    ApplyRange,
    /// the row at `begin` is always the current one, and a flick comes to rest with a row
    /// there
    StrictlyEnforceRange,
}

/// snapMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Snap {
    #[default]
    NoSnap,
    SnapToItem,
    SnapOneItem,
}

/// Where a header or footer goes (headerPositioning).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// scrolls with the rows
    #[default]
    Inline,
    /// stays at the viewport's edge
    Overlay,
    /// goes as the rows move on and comes back as they move back
    PullBack,
}

/// section.labelPositioning, as flags.
pub const INLINE_LABELS: i32 = 1;
pub const CURRENT_LABEL_AT_START: i32 = 2;
pub const NEXT_LABEL_AT_END: i32 = 4;

/// ListView.PositionMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Position {
    #[default]
    Beginning,
    Center,
    End,
    Visible,
    Contain,
    SnapPosition,
}

/// GridView's flow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridFlow {
    #[default]
    LeftToRight,
    TopToBottom,
}

/// What shape the rows are put in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    List,
    /// GridView: cells `cell_width` by `cell_height` px, 100 dp each when < 0
    Grid { cell_width: f32, cell_height: f32, flow: GridFlow },
    /// `columns` columns of equal width, `column_spacing` px apart
    Masonry { columns: i32, column_spacing: f32 },
}

/// The settings generated bindings write. One written since the last placement is found by
/// comparing the whole of it (DIL's place_key()).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewProps {
    /// orientation: false for ListView.Horizontal
    pub vertical: bool,
    /// layoutDirection: Dil.RightToLeft, turned over again when the view is mirrored
    pub right_to_left: bool,
    /// px between rows
    pub spacing: f32,
    /// px beyond each end of the viewport that keep copies
    pub cache_buffer: f32,
    pub reuse_items: bool,
    /// px; < 0: never
    pub end_reached_threshold: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    /// px along the view every row takes; < 0 when rows are measured
    pub fixed_size: f32,
    pub key_navigation_enabled: bool,
    pub key_navigation_wraps: bool,
    pub highlight: Option<ItemId>,
    pub highlight_follows_current_item: bool,
    /// dp a second
    pub highlight_move_velocity: f32,
    /// ms; < 0: by the velocity
    pub highlight_move_duration: i32,
    pub highlight_resize_velocity: f32,
    pub highlight_resize_duration: i32,
    pub highlight_range_mode: Range,
    /// px
    pub preferred_highlight_begin: f32,
    pub preferred_highlight_end: f32,
    pub snap_mode: Snap,
    pub header: Option<ItemId>,
    pub footer: Option<ItemId>,
    pub header_positioning: Place,
    pub footer_positioning: Place,
    pub section_labels: i32,
    pub shape: Shape,
}

impl Default for ViewProps {
    fn default() -> ViewProps {
        ViewProps {
            vertical: true,
            right_to_left: false,
            spacing: 0.0,
            cache_buffer: 320.0,
            reuse_items: false,
            end_reached_threshold: -1.0,
            margin_top: 0.0,
            margin_bottom: 0.0,
            margin_left: 0.0,
            margin_right: 0.0,
            fixed_size: -1.0,
            key_navigation_enabled: true,
            key_navigation_wraps: false,
            highlight: None,
            highlight_follows_current_item: true,
            highlight_move_velocity: 400.0,
            highlight_move_duration: -1,
            highlight_resize_velocity: 400.0,
            highlight_resize_duration: -1,
            highlight_range_mode: Range::NoHighlightRange,
            preferred_highlight_begin: 0.0,
            preferred_highlight_end: 0.0,
            snap_mode: Snap::NoSnap,
            header: None,
            footer: None,
            header_positioning: Place::Inline,
            footer_positioning: Place::Inline,
            section_labels: INLINE_LABELS,
            shape: Shape::List,
        }
    }
}

impl ViewProps {
    fn grid(&self) -> bool {
        matches!(self.shape, Shape::Grid { .. })
    }
    fn masonry(&self) -> bool {
        matches!(self.shape, Shape::Masonry { .. })
    }
    fn across(&self) -> bool {
        !self.vertical
    }
    fn margin_lead(&self) -> f32 {
        if self.vertical { self.margin_top } else { self.margin_left }
    }
    fn margin_tail(&self) -> f32 {
        if self.vertical { self.margin_bottom } else { self.margin_right }
    }
}

#[derive(Clone, Copy, Debug)]
struct Live {
    row: i32,
    copy: CopyKey,
    item: ItemId,
    /// where the last placement arranged it, if one did
    at: Option<Rect>,
}

/// A section's label, before its first row.
#[derive(Clone, Copy, Debug)]
struct Head {
    row: i32,
    copy: CopyKey,
    item: ItemId,
    size: f32,
}

/// A label held at one of the viewport's ends.
#[derive(Clone, Debug)]
struct Held {
    copy: CopyKey,
    item: ItemId,
    text: String,
}

/// Where a copy was before the rows changed, and which run it is due.
#[derive(Clone, Copy, Debug)]
struct Was {
    copy: CopyKey,
    /// content px along the view, and across it
    at: f32,
    cross: f32,
    kind: usize,
}

/// A copy whose row went, kept while `remove` plays or onRemove may delay it.
#[derive(Clone, Copy, Debug)]
struct Dying {
    copy: CopyKey,
    item: ItemId,
    /// content px along the view and across it
    at: f32,
    cross: f32,
    size: f32,
    delay: bool,
    /// onRemove has run
    told: bool,
    /// its remove transition has begun
    started: bool,
    // what a transition may animate, as it was when the row went: put back before the copy
    // is set aside for reuse
    opacity: f32,
    scale: f32,
    rotation: f32,
}

/// Fenwick trees over the sizes: the measured sizes and how many are measured.
#[derive(Clone, Debug, Default)]
struct Fenwick {
    sum: Vec<f64>,
    n: Vec<i32>,
    valid: bool,
}

impl Fenwick {
    fn build(&mut self, sizes: &[f32]) {
        let n = sizes.len();
        self.sum.clear();
        self.sum.resize(n + 1, 0.0);
        self.n.clear();
        self.n.resize(n + 1, 0);
        for i in 1..=n {
            let s = sizes[i - 1];
            if s >= 0.0 {
                self.sum[i] += s as f64;
                self.n[i] += 1;
            }
            let up = i + i.isolate_lowest_one();
            if up <= n {
                self.sum[up] += self.sum[i];
                self.n[up] += self.n[i];
            }
        }
        self.valid = true;
    }

    fn add(&mut self, row: usize, sum: f64, n: i32) {
        let mut i = row + 1;
        while i < self.sum.len() {
            self.sum[i] += sum;
            self.n[i] += n;
            i += i.isolate_lowest_one();
        }
    }

    /// rows [0, r)
    fn prefix(&self, r: usize) -> (f64, i32) {
        let (mut sum, mut n, mut i) = (0.0, 0, r);
        while i > 0 {
            sum += self.sum[i];
            n += self.n[i];
            i -= i.isolate_lowest_one();
        }
        (sum, n)
    }

    /// The row (0-based) that is the k-th (k >= 1) measured one, or the k-th not measured
    /// yet.
    fn kth(&self, mut k: i32, measured: bool) -> usize {
        let n = self.n.len() - 1;
        let mut step = 1;
        while step * 2 <= n {
            step *= 2;
        }
        let mut pos = 0;
        while step > 0 {
            let next = pos + step;
            if next <= n {
                let here = if measured { self.n[next] } else { next.isolate_lowest_one() as i32 - self.n[next] };
                if here < k {
                    pos = next;
                    k -= here;
                }
            }
            step /= 2;
        }
        pos
    }
}

/// What a grid's and a masonry's starts were last summed from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct StartsKey {
    rows: i32,
    cols: i32,
    lead: f32,
    spacing: f32,
    fixed: f32,
    est: f32,
    cell: f32,
    masonry: bool,
}

/// What a placement reads besides the rows and the position, as the last full placement
/// saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PlaceKey {
    props: ViewProps,
    delegate: ViewDelegate,
    cell_main: f32,
    cell_cross: f32,
    cross_gap: f32,
    mirrored: bool,
    pass_mirror: bool,
    pass_inherit: bool,
    rows: i32,
    current: i32,
    cols: i32,
}

/// A view's state beside its Flickable.
#[derive(Clone, Debug)]
pub struct ListView {
    pub props: ViewProps,
    pub delegate: ViewDelegate,
    /// How many rows, as bindings read `count`.
    rows: i32,

    // ---- a grid's and a masonry's cells ----
    cell_main: f32,
    cell_cross: f32,
    cross_gap: f32,
    cols: i32,
    /// per row: its column (masonry)
    col_of: Vec<i32>,
    /// px, the tallest row as `starts` last knew
    tallest: f32,
    /// the column width the sizes were measured at
    measured_cross: f32,

    live: Vec<Live>,
    pool: Vec<(CopyKey, ItemId)>,
    /// per row, px; < 0 never measured
    sizes: Vec<f32>,
    /// A grid's and a masonry's: rows + 1 entries. A list's starts are worked out when
    /// asked, from `fw`.
    starts: Vec<f32>,
    fw: RefCell<Fenwick>,
    starts_key: StartsKey,
    sizes_changed: bool,
    known_sum: f64,
    known_n: i32,
    counted: bool,
    /// the rows changed since the content was placed
    stale: bool,
    /// a copy's own content changed since
    copies_stale: bool,
    placed_vp: Rect,
    placed_layout_gen: u32,
    window_pos: f32,
    window_settled: bool,
    placed_head: f32,
    placed_foot: f32,
    head_at: Option<Rect>,
    foot_at: Option<Rect>,
    placed_key: Option<PlaceKey>,
    changed: bool,
    pending_row: i32,
    pending_mode: Position,
    pending_edge: i32,

    current: i32,
    /// the last write of currentIndex was -1, so none stays none when rows come
    current_cleared: bool,
    /// the current row changed: move the view to it
    track: bool,
    placed_once: bool,
    painted_once: bool,
    /// the current row was made current before the first placement
    opening: bool,
    lead: f32,
    tail: f32,
    hl_pos: f32,
    hl_size: f32,
    hl_placed: bool,
    pull_head: f32,
    pull_foot: f32,
    last_pos: f32,
    was_dragging: bool,
    drag_row: i32,

    heads: Vec<Head>,
    sticky: Option<Held>,
    next_label: Option<Held>,

    was: Vec<Was>,
    populated: bool,
    added_rows: Vec<i32>,
    to_announce: Vec<CopyKey>,
    dying: Vec<Dying>,
    /// The last two rows' section texts, within one placement (place_content() forgets
    /// them at its top): walking the rows, starts_section() asked the delegate for row r
    /// and for r - 1 afresh at every row, and a labelled row asked a third time (review
    /// 2026-12-11 A6).
    sec_row: [i32; 2],
    sec_text: [String; 2],

    near_end: bool,
    fire_end: bool,
    fired_rows: i32,
    reflect: bool,
}

impl ListView {
    pub fn new(props: ViewProps) -> ListView {
        ListView {
            props,
            delegate: ViewDelegate::default(),
            rows: 0,
            cell_main: 0.0,
            cell_cross: 0.0,
            cross_gap: 0.0,
            cols: 1,
            col_of: Vec::new(),
            tallest: 0.0,
            measured_cross: -1.0,
            live: Vec::new(),
            pool: Vec::new(),
            sizes: Vec::new(),
            starts: Vec::new(),
            fw: RefCell::new(Fenwick::default()),
            starts_key: StartsKey::default(),
            sizes_changed: true,
            known_sum: 0.0,
            known_n: 0,
            counted: false,
            stale: false,
            copies_stale: false,
            placed_vp: Rect::default(),
            placed_layout_gen: 0,
            window_pos: 0.0,
            window_settled: false,
            placed_head: 0.0,
            placed_foot: 0.0,
            head_at: None,
            foot_at: None,
            placed_key: None,
            changed: false,
            pending_row: -1,
            pending_mode: Position::Beginning,
            pending_edge: 0,
            current: -1,
            current_cleared: false,
            track: false,
            placed_once: false,
            painted_once: false,
            opening: false,
            lead: 0.0,
            tail: 0.0,
            hl_pos: 0.0,
            hl_size: -1.0,
            hl_placed: false,
            pull_head: 0.0,
            pull_foot: 0.0,
            last_pos: 0.0,
            was_dragging: false,
            drag_row: -1,
            heads: Vec::new(),
            sticky: None,
            next_label: None,
            was: Vec::new(),
            populated: false,
            added_rows: Vec::new(),
            to_announce: Vec::new(),
            dying: Vec::new(),
            sec_row: [-1, -1],
            sec_text: [String::new(), String::new()],
            near_end: false,
            fire_end: false,
            fired_rows: -1,
            reflect: false,
        }
    }

    // ---- what it reports ----

    pub fn count(&self) -> i32 {
        self.rows
    }
    /// currentIndex: -1 for none.
    pub fn current_index(&self) -> i32 {
        self.current
    }
    pub fn columns(&self) -> i32 {
        self.cols
    }
    /// px, a masonry's, as the last placement worked it out.
    pub fn column_width(&self) -> f32 {
        self.cell_cross
    }
    pub fn live_count(&self) -> i32 {
        self.live.len() as i32
    }
    pub fn pooled_count(&self) -> i32 {
        self.pool.len() as i32
    }
    pub fn dying_count(&self) -> i32 {
        self.dying.len() as i32
    }
    pub fn section_count(&self) -> i32 {
        (self.heads.len() + usize::from(self.sticky.is_some()) + usize::from(self.next_label.is_some())) as i32
    }
    /// The copy showing `row`, or None when the row has none now.
    pub fn copy_at(&self, row: i32) -> Option<CopyKey> {
        self.live_index(row).map(|at| self.live[at].copy)
    }
    pub fn item_at_index(&self, row: i32) -> Option<ItemId> {
        self.live_index(row).map(|at| self.live[at].item)
    }

    /// Takes effect on the rows the view makes current from now on.
    pub fn set_current_index(&mut self, mut row: i32) -> bool {
        self.current_cleared = row < 0;
        if row < -1 {
            row = -1;
        }
        if row >= self.rows && self.counted {
            row = self.rows - 1;
        }
        if row == self.current {
            return false;
        }
        self.current = row;
        self.track = true;
        self.opening = !self.placed_once;
        true
    }

    fn incremented(&self) -> Option<i32> {
        if self.rows <= 0 {
            return None;
        }
        let next = self.current + 1;
        Some(if next >= self.rows { if self.props.key_navigation_wraps { 0 } else { self.rows - 1 } } else { next })
    }

    fn decremented(&self) -> Option<i32> {
        // From the first row, or from no row at all, there is nowhere back to go unless
        // it wraps.
        if self.rows <= 0 || (self.current <= 0 && !self.props.key_navigation_wraps) {
            return None;
        }
        let next = self.current - 1;
        Some(if next < 0 { self.rows - 1 } else { next })
    }

    // ---- rows and their sizes ----

    fn estimate(&self) -> f32 {
        if self.props.fixed_size >= 0.0 {
            return self.props.fixed_size;
        }
        if self.known_n > 0 {
            return (self.known_sum / self.known_n as f64) as f32;
        }
        0.0
    }

    fn set_size(&mut self, row: i32, px: f32) {
        self.sizes_changed = true;
        let s = &mut self.sizes[row as usize];
        let (mut dsum, mut dn) = (0.0f64, 0);
        if *s >= 0.0 {
            self.known_sum -= *s as f64;
            self.known_n -= 1;
            dsum -= *s as f64;
            dn -= 1;
        }
        *s = px;
        if px >= 0.0 {
            self.known_sum += px as f64;
            self.known_n += 1;
            dsum += px as f64;
            dn += 1;
        }
        let fw = self.fw.get_mut();
        if fw.valid && (dsum != 0.0 || dn != 0) {
            fw.add(row as usize, dsum, dn);
        }
    }

    fn list_starts(&self) -> bool {
        matches!(self.props.shape, Shape::List)
    }

    /// Where a row starts along the view, in px, `rows` (the end) included. A list not of
    /// one fixed size: lead + the measured sizes before it + the average for each row
    /// before it not measured yet + the spacing; a run of measured rows after rows that
    /// are only counted starts on a whole pixel.
    pub fn row_start(&self, row: i32) -> f32 {
        if row < 0 || row > self.rows {
            return 0.0;
        }
        if !self.list_starts() {
            return self.starts.get(row as usize).copied().unwrap_or(0.0);
        }
        if self.rows <= 0 {
            return self.lead;
        }
        let (fixed, spacing) = (self.props.fixed_size, self.props.spacing);
        if fixed >= 0.0 {
            let at = self.lead + row as f32 * (fixed + spacing);
            return if row == self.rows { at - spacing } else { at };
        }
        {
            let mut fw = self.fw.borrow_mut();
            if !fw.valid || fw.sum.len() != self.sizes.len() + 1 {
                fw.build(&self.sizes);
            }
        }
        let fw = self.fw.borrow();
        let est = self.estimate() as f64;
        let raw = |r: i32| {
            let (sum, n) = fw.prefix((r as usize).min(self.sizes.len()));
            let unknown = r - n;
            (self.lead as f64 + sum + est * unknown as f64 + r as f64 * spacing as f64, unknown)
        };
        let (at, unknown) = raw(row);
        let mut shift = 0.0f64;
        if unknown > 0 {
            // The run's first measured row: just after the last row before it that is
            // only counted.
            let known_before = row - unknown;
            let mut first = None;
            if row < self.rows && self.sizes[row as usize] >= 0.0 {
                first = Some(fw.kth(unknown, false) + 1);
            } else if known_before > 0 {
                let last = fw.kth(known_before, true) as i32; // the last measured row before it
                let up = last - (known_before - 1); // counted rows before that one
                if up > 0 {
                    first = Some(fw.kth(up, false) + 1);
                }
            }
            if let Some(first) = first {
                let (b, _) = raw(first as i32);
                shift = (b as f32).round() as f64 - b;
            }
        }
        let out = at + shift;
        (if row == self.rows { out - spacing as f64 } else { out }) as f32
    }

    pub fn row_size(&self, row: i32) -> f32 {
        if row < 0 || row >= self.rows {
            return 0.0;
        }
        if self.props.fixed_size >= 0.0 {
            return self.props.fixed_size;
        }
        let s = self.sizes[row as usize];
        if s >= 0.0 { s } else { self.estimate() }
    }

    /// The first row in [0, rows] whose start is past `v` (upper) or at or past it
    /// (lower).
    fn start_bound(&self, v: f32, upper: bool) -> i32 {
        let before = |s: f32| if upper { s <= v } else { s < v };
        if !self.list_starts() {
            let n = (self.rows as usize).min(self.starts.len());
            return self.starts[..n].partition_point(|&s| before(s)) as i32;
        }
        let (mut lo, mut hi) = (0, self.rows);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if before(self.row_start(mid)) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    fn cross_of(&self, row: i32) -> f32 {
        if self.props.masonry() {
            return match self.col_of.get(row as usize) {
                Some(&col) if row >= 0 => col as f32 * (self.cell_cross + self.cross_gap),
                _ => 0.0,
            };
        }
        if !self.props.grid() || self.cols <= 0 {
            return 0.0;
        }
        (row % self.cols) as f32 * self.cell_cross
    }

    fn rebuild_starts(&mut self) {
        // A list's starts are worked out when asked: nothing is summed here.
        if self.list_starts() {
            self.starts.clear();
            self.starts_key = StartsKey::default();
            self.sizes_changed = false;
            let fw = self.fw.get_mut();
            if self.props.fixed_size < 0.0 && (!fw.valid || fw.sum.len() != self.sizes.len() + 1) {
                fw.build(&self.sizes);
            }
            return;
        }
        let key = StartsKey { rows: self.rows, cols: self.cols, lead: self.lead, spacing: self.props.spacing, fixed: self.props.fixed_size, est: self.estimate(), cell: self.cell_main, masonry: self.props.masonry() };
        if !self.sizes_changed && key == self.starts_key && self.starts.len() == self.rows as usize + 1 {
            return;
        }
        self.sizes_changed = false;
        self.starts_key = key;
        let rows = self.rows as usize;
        self.starts.resize(rows + 1, 0.0);
        if self.props.masonry() {
            // Each row under the column that is shortest when its turn comes -- the
            // leftmost of equals -- so the starts never go down.
            let n = self.cols.max(1) as usize;
            let est = self.estimate();
            let mut ends = vec![self.lead; n];
            self.col_of.clear();
            self.col_of.resize(rows, 0);
            let mut tallest = 0.0f32;
            for r in 0..rows {
                let mut best = 0;
                for k in 1..n {
                    if ends[k] < ends[best] {
                        best = k;
                    }
                }
                self.starts[r] = ends[best];
                self.col_of[r] = best as i32;
                let sz = if self.sizes[r] >= 0.0 { self.sizes[r] } else { est };
                ends[best] += sz + self.props.spacing;
                tallest = tallest.max(sz);
            }
            let end = ends.iter().copied().fold(f32::MIN, f32::max);
            self.starts[rows] = if rows > 0 { end - self.props.spacing } else { self.lead };
            self.tallest = tallest;
            return;
        }
        // A line of cells starts where the line does.
        let n = self.cols.max(1) as usize;
        for r in 0..rows {
            self.starts[r] = self.lead + (r / n) as f32 * self.cell_main;
        }
        self.starts[rows] = self.lead + if rows > 0 { (rows - 1) / n + 1 } else { 0 } as f32 * self.cell_main;
    }

    fn content_end(&self) -> f32 {
        if !self.list_starts() && self.starts.is_empty() {
            return self.lead + self.tail;
        }
        self.row_start(self.rows) + self.tail
    }

    /// The last row starting before `end`.
    fn row_before(&self, end: f32) -> i32 {
        if self.rows <= 0 || end <= 0.0 {
            return 0;
        }
        (self.start_bound(end, false) - 1).clamp(0, self.rows - 1)
    }

    /// The last row starting at or before `pos`.
    fn row_at(&self, pos: f32) -> i32 {
        if self.rows <= 0 || pos <= 0.0 {
            return 0;
        }
        (self.start_bound(pos, true) - 1).clamp(0, self.rows - 1)
    }

    // ---- copies ----

    fn live_index(&self, row: i32) -> Option<usize> {
        self.live.binary_search_by_key(&row, |l| l.row).ok()
    }

    fn head_index(&self, row: i32) -> Option<usize> {
        self.heads.iter().position(|h| h.row == row)
    }

    fn content_pos(&self, row: i32) -> f32 {
        if row < 0 || row > self.rows {
            return 0.0;
        }
        self.row_start(row) + self.head_index(row).map_or(0.0, |h| self.heads[h].size)
    }

    fn follow_rows_changed(&mut self, op: &ModelOp) {
        if self.current < 0 {
            return;
        }
        let k = op.last - op.first + 1;
        match op.kind {
            ModelOpKind::Insert => {
                if self.current >= op.first {
                    self.current += k;
                }
            }
            ModelOpKind::Remove => {
                if self.current > op.last {
                    self.current -= k;
                } else if self.current >= op.first {
                    self.current = op.first.min(self.rows - k - 1);
                }
            }
            ModelOpKind::Move => self.current = moved(self.current, op),
            _ => {}
        }
    }

    /// Before a change moves rows: the rows inserted are remembered, for onAdd once they
    /// have copies.
    fn note_added(&mut self, op: &ModelOp, transitions: bool) {
        if !self.delegate.added && !transitions {
            return;
        }
        let k = op.last - op.first + 1;
        for r in &mut self.added_rows {
            *r = match op.kind {
                ModelOpKind::Insert if *r >= op.first => *r + k,
                ModelOpKind::Remove if *r > op.last => *r - k,
                ModelOpKind::Remove if *r >= op.first => -1,
                ModelOpKind::Move => moved(*r, op),
                _ => *r,
            };
        }
        self.added_rows.retain(|&r| r >= 0);
        if op.kind == ModelOpKind::Insert {
            self.added_rows.extend(op.first..=op.last);
        }
    }

    // ---- positioning ----

    fn pending_target(&self, extent: f32, now: f32) -> f32 {
        let r = self.pending_row.clamp(0, (self.rows - 1).max(0));
        let (start, size) = (self.row_start(r), self.row_size(r));
        let to = match self.pending_mode {
            Position::Center => start + size * 0.5 - extent * 0.5,
            Position::End => start + size - extent,
            Position::Visible => {
                if start + size > now && start < now + extent {
                    now // some of it shows already
                } else if start < now {
                    start
                } else {
                    start + size - extent
                }
            }
            Position::Contain => {
                if start < now {
                    start
                } else if start + size > now + extent {
                    start + size - extent
                } else {
                    now
                }
            }
            Position::Beginning | Position::SnapPosition => start,
        };
        let max = (self.content_end() - extent).max(0.0);
        if self.pending_edge < 0 {
            return 0.0;
        }
        if self.pending_edge > 0 {
            return max;
        }
        to.max(0.0).min(max)
    }

    /// Where along the viewport a row is placed when it is the one in view.
    fn range_begin(&self, extent: f32) -> f32 {
        if self.props.highlight_range_mode == Range::NoHighlightRange {
            return 0.0;
        }
        self.props.preferred_highlight_begin.max(0.0).min(extent)
    }

    /// The position that shows the current row as the range mode wants it.
    fn track_target(&self, extent: f32, now: f32) -> f32 {
        let r = self.current.min(self.rows - 1);
        let (start, size) = (self.row_start(r), self.row_size(r));
        let mut to = now;
        match self.props.highlight_range_mode {
            Range::StrictlyEnforceRange => to = start - self.range_begin(extent),
            Range::ApplyRange => {
                let b = self.range_begin(extent);
                let e = self.props.preferred_highlight_end.max(b + size);
                if start < now + b {
                    to = start - b;
                } else if start + size > now + e {
                    to = start + size - e;
                }
            }
            Range::NoHighlightRange => {
                // The first row brings the header and the margin before it into view with
                // it, and the last one the footer and the margin after.
                let line = if self.props.grid() && self.cols > 0 { self.cols } else { 1 };
                let (mut from, mut end) = (start, start + size);
                if r / line == 0 {
                    from = 0.0;
                } else if r / line == (self.rows - 1) / line {
                    end = self.content_end();
                }
                if from < now {
                    to = from;
                } else if end > now + extent {
                    to = end - extent;
                }
            }
        }
        let max = (self.content_end() - extent).max(0.0);
        to.max(0.0).min(max)
    }

    /// The row a position lines up best with.
    fn nearest_row(&self, pos: f32, extent: f32) -> i32 {
        if self.rows <= 0 {
            return -1;
        }
        let at = pos + self.range_begin(extent);
        let mut r = self.row_at(at);
        if r < self.rows - 1 && at > self.row_start(r) + (self.row_size(r) + self.props.spacing) * 0.5 {
            r += 1;
        }
        r
    }

    /// The rows measured so far are pixels of the old scale.
    pub(crate) fn scale_changed(&mut self, k: f32) {
        for v in &mut self.sizes {
            if *v > 0.0 {
                *v *= k;
            }
        }
        self.known_sum *= k as f64;
        self.tallest *= k;
        self.hl_pos *= k;
        if self.hl_size > 0.0 {
            self.hl_size *= k;
        }
        self.pull_head *= k;
        self.pull_foot *= k;
        self.last_pos *= k;
        self.window_pos *= k;
        if self.measured_cross > 0.0 {
            self.measured_cross *= k;
        }
        self.sizes_changed = true;
        self.fw.get_mut().valid = false;
    }

    pub(crate) fn placement_stale(&self) -> bool {
        let columns_changed = matches!(self.props.shape, Shape::Masonry { .. }) && self.placed_key.is_some_and(|k| k.props.shape != self.props.shape);
        self.stale || self.copies_stale || columns_changed
    }
}

/// Where row `r` is once the rows of a Move have moved.
fn moved(mut r: i32, op: &ModelOp) -> i32 {
    let k = op.last - op.first + 1;
    if r >= op.first && r <= op.last {
        return op.to + (r - op.first);
    }
    if r > op.last {
        r -= k;
    }
    if r >= op.to {
        r += k;
    }
    r
}

/// How far a throw of `v` px per second would carry, in px.
fn fling_ahead(v: f32, dp: f32, friction: f32) -> f32 {
    if v == 0.0 {
        return 0.0;
    }
    if friction > 0.0 {
        return v / friction;
    }
    if v.abs() < fling::MIN_VELOCITY * dp {
        return 0.0;
    }
    let d = fling::distance(v.abs(), dp);
    if v > 0.0 { d } else { -d }
}

/// ...and how long it would last, in seconds.
fn fling_secs(v: f32, dp: f32, friction: f32) -> f32 {
    if friction > 0.0 || v.abs() < fling::MIN_VELOCITY * dp {
        return 0.25;
    }
    fling::duration(v.abs(), dp).min(1.0)
}

// ---- the tree's side ----

impl Tree {
    /// A ListView (or, by `props.shape`, a GridView or a MasonryView).
    pub fn create_list_view(&mut self, props: ViewProps) -> ItemId {
        let id = self.create_flickable(crate::flick::Flickable::default());
        self.views.insert(id, ListView::new(props));
        id
    }

    pub fn list_view(&self, id: ItemId) -> Option<&ListView> {
        self.views.get(&id)
    }

    /// The view, to write its `props` and `delegate`. A write that moves rows is followed
    /// by [`Tree::relayout`], as for any other element.
    pub fn list_view_mut(&mut self, id: ItemId) -> Option<&mut ListView> {
        self.views.get_mut(&id)
    }

    pub fn list_set_current_index(&mut self, id: ItemId, row: i32) {
        if self.views.get_mut(&id).is_some_and(|v| v.set_current_index(row)) {
            // A place written before this is not a reason to stay there.
            if let Some(f) = self.flickable_mut(id) {
                f.content_written = false;
            }
            self.want_next_frame();
        }
    }

    pub fn list_increment_current_index(&mut self, id: ItemId) {
        if let Some(r) = self.views.get(&id).and_then(|v| v.incremented()) {
            self.list_set_current_index(id, r);
        }
    }

    pub fn list_decrement_current_index(&mut self, id: ItemId) {
        if let Some(r) = self.views.get(&id).and_then(|v| v.decremented()) {
            self.list_set_current_index(id, r);
        }
    }

    /// The arrow keys, when `id` is a view with the focus: true when the current row
    /// moved. At an end it cannot pass, the key is not taken.
    pub fn list_key_press(&mut self, id: ItemId, key: i32) -> bool {
        let Some(mirrored) = self.get(id).map(|n| n.mirrored()) else { return false };
        let Some(v) = self.views.get(&id) else { return false };
        if !v.props.key_navigation_enabled || v.rows <= 0 {
            return false;
        }
        let back_to_front = v.props.right_to_left != mirrored;
        let grid = v.props.grid();
        let line = if grid { v.cols } else { 1 };
        let sideways = if back_to_front { -1 } else { 1 };
        let mut step = 0;
        if v.props.across() {
            if key == keys::Key_Right {
                step = sideways * line;
            }
            if key == keys::Key_Left {
                step = -sideways * line;
            }
            if grid && key == keys::Key_Down {
                step = 1;
            }
            if grid && key == keys::Key_Up {
                step = -1;
            }
        } else {
            if key == keys::Key_Down {
                step = line;
            }
            if key == keys::Key_Up {
                step = -line;
            }
            if grid && key == keys::Key_Right {
                step = sideways;
            }
            if grid && key == keys::Key_Left {
                step = -sideways;
            }
        }
        if step == 0 {
            return false;
        }
        let (was, rows, wraps) = (v.current, v.rows, v.props.key_navigation_wraps);
        match step {
            1 => self.list_increment_current_index(id),
            -1 => self.list_decrement_current_index(id),
            _ => {
                // A line on or back. Off the grid, wrapping goes to the first cell going
                // on and the last going back.
                let to = was + step;
                if to >= 0 && to < rows {
                    self.list_set_current_index(id, to);
                } else if wraps {
                    self.list_set_current_index(id, if step > 0 { 0 } else { rows - 1 });
                }
            }
        }
        self.views.get(&id).is_some_and(|v| v.current != was)
    }

    /// positionViewAtIndex: takes effect when the content is next placed.
    pub fn list_position_view_at_index(&mut self, id: ItemId, row: i32, mode: Position) {
        let Some(v) = self.views.get_mut(&id) else { return };
        v.pending_row = row;
        v.pending_mode = mode;
        v.pending_edge = 0;
        v.track = false;
        v.stale = true;
        // Whatever moved the content stops, as cancelFlick().
        if let Some(f) = self.flickable_mut(id) {
            f.h.halt();
            f.v.halt();
        }
        self.want_next_frame();
    }

    /// The very start of the content, header included.
    pub fn list_position_view_at_beginning(&mut self, id: ItemId) {
        self.list_position_view_at_index(id, 0, Position::Beginning);
        if let Some(v) = self.views.get_mut(&id) {
            v.pending_edge = -1;
        }
    }

    pub fn list_position_view_at_end(&mut self, id: ItemId) {
        let Some(rows) = self.views.get(&id).map(|v| v.rows) else { return };
        self.list_position_view_at_index(id, rows - 1, Position::End);
        if let Some(v) = self.views.get_mut(&id) {
            v.pending_edge = 1;
        }
    }

    /// A copy's own content changed size or place: the rows are placed again in the next
    /// tick, without the screen being laid out.
    pub fn list_copies_changed(&mut self, id: ItemId) {
        if let Some(v) = self.views.get_mut(&id) {
            v.copies_stale = true;
            self.want_next_frame();
        }
    }

    /// ListView.delayRemove of a copy whose row went.
    pub fn list_set_delay_remove(&mut self, id: ItemId, copy: CopyKey, on: bool) {
        let Some(v) = self.views.get_mut(&id) else { return };
        if let Some(d) = v.dying.iter_mut().find(|d| d.copy == copy) {
            d.delay = on;
            self.want_next_frame();
        }
    }

    pub fn list_delay_remove(&self, id: ItemId, copy: CopyKey) -> bool {
        self.views.get(&id).is_some_and(|v| v.dying.iter().any(|d| d.copy == copy && d.delay))
    }

    /// The row under a point in the content, in px; -1 for none.
    pub fn list_index_at(&self, id: ItemId, mut px: f32, py: f32) -> i32 {
        let (Some(v), Some(n), Some(f)) = (self.views.get(&id), self.get(id), self.flickable(id)) else { return -1 };
        let across = v.props.across();
        if (v.props.right_to_left != n.mirrored()) && (across || !v.list_starts()) {
            px = if across { -px } else { f.viewport.w - px + 2.0 * f.h.pos };
        }
        let p = if across { px } else { py };
        let rows = v.rows;
        if rows <= 0 || p < 0.0 || (!v.list_starts() && rows as usize >= v.starts.len()) || p >= v.row_start(rows) {
            return -1;
        }
        // Over the header or the leading margin: no row.
        if p < v.row_start(0) {
            return -1;
        }
        let mut r = v.row_at(p);
        let q = if across { py } else { px };
        if v.props.masonry() {
            let w = v.cell_cross + v.cross_gap;
            let col = if w > 0.0 { (q / w).floor() as i32 } else { 0 };
            if col < 0 || col >= v.cols || q - col as f32 * w >= v.cell_cross {
                return -1;
            }
            let mut k = r;
            while k >= 0 && v.starts[k as usize] >= p - v.tallest - 0.5 {
                if v.col_of[k as usize] == col && p >= v.starts[k as usize] && p < v.starts[k as usize] + v.row_size(k) {
                    return k;
                }
                k -= 1;
            }
            return -1;
        }
        if v.props.grid() {
            let col = if v.cell_cross > 0.0 { (q / v.cell_cross).floor() as i32 } else { 0 };
            if col < 0 || col >= v.cols {
                return -1;
            }
            r = (r / v.cols) * v.cols + col;
            return if r < rows { r } else { -1 };
        }
        if p < v.row_start(r) + v.row_size(r) { r } else { -1 }
    }

    /// Takes `item` out of the view's children.
    fn view_unchild(&mut self, id: ItemId, item: ItemId) {
        let mut had = false;
        if let Some(kids) = self.get_mut(id).and_then(|n| n.kids_mut()) {
            let n = kids.len();
            rdil_core::vecmap::remove_all(kids, item);
            had = kids.len() != n;
        }
        if had {
            self.repaint(id);
        }
    }

    fn view_child(&mut self, id: ItemId, item: ItemId) {
        if let Some(n) = self.get_mut(item) {
            n.parent = Some(id);
        }
        if let Some(kids) = self.get_mut(id).and_then(|n| n.kids_mut()) {
            kids.push(item);
        }
    }

    fn view_resolve_mirror(&mut self, id: ItemId, item: ItemId) {
        let Some((m, i)) = self.get(id).map(|n| (n.pass_mirror, n.pass_inherit)) else { return };
        if let Some(n) = self.get_mut(item) {
            n.resolve_mirror(m, i);
        }
    }

    fn laid_out_item(&self, item: Option<ItemId>) -> Option<ItemId> {
        item.filter(|&i| self.get(i).is_some_and(|n| n.laid_out()))
    }

    fn measured_of(&self, item: ItemId) -> Size {
        self.get(item).map_or(Size::default(), |n| n.measured())
    }
}

// ---- what calls the screen ----

fn view(cx: &mut Cx, id: ItemId) -> &mut ListView {
    cx.tree.views.get_mut(&id).expect("a view is alive while it is being placed")
}

/// Asks the screen. The call comes back with its answers filled in.
fn ask(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, call: ViewCall) -> ViewCall {
    let Some(fire) = view(cx, id).delegate.fire else { return call };
    let mut args = Args::View(Box::new(call));
    d(cx, fire, &mut args);
    match args {
        Args::View(c) => *c,
        _ => unreachable!("a view's question comes back as one"),
    }
}

fn count_rows(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) -> i32 {
    match ask(cx, d, id, ViewCall::Count { out_rows: 0 }) {
        ViewCall::Count { out_rows } => out_rows,
        _ => 0,
    }
}

fn persisted(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> bool {
    view(cx, id).delegate.persisted && matches!(ask(cx, d, id, ViewCall::Persisted { row, out_kept: false }), ViewCall::Persisted { out_kept: true, .. })
}

impl Tree {
    /// Whether a view or a table has set this copy of its delegate aside, to show another row
    /// later: it shows nothing now, and hears no signal (DIL unlinks such a copy).
    pub fn copy_set_aside(&self, view: ItemId, copy: CopyKey) -> bool {
        self.views.get(&view).is_some_and(|v| v.pool.iter().any(|p| p.0 == copy)) || self.tables.get(&view).is_some_and(|t| t.pools(copy))
    }
}

/// The copy for `row`, made now if it has none: from the pool when the view reuses.
fn obtain(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> Option<(CopyKey, ItemId)> {
    let v = view(cx, id);
    if let Some(at) = v.live_index(row) {
        return Some((v.live[at].copy, v.live[at].item));
    }
    let pooled = if v.delegate.pools { v.pool.pop() } else { None };
    let (copy, item) = match pooled {
        Some((copy, item)) => {
            // Its controls take the new row's look at once: a Switch slid from the old
            // row's value as if it had been toggled.
            cx.tree.anim_snap_begin();
            ask(cx, d, id, ViewCall::Reused { copy, row });
            cx.tree.anim_snap_end();
            (copy, item)
        }
        None => match ask(cx, d, id, ViewCall::Make { row, out: None }) {
            ViewCall::Make { out: Some(made), .. } => made,
            _ => return None,
        },
    };
    let v = view(cx, id);
    let at = v.live.partition_point(|l| l.row < row);
    v.live.insert(at, Live { row, copy, item, at: None });
    Some((copy, item))
}

fn release(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: usize, may_pool: bool) {
    let l = view(cx, id).live.remove(at);
    cx.tree.view_unchild(id, l.item);
    let v = view(cx, id);
    if may_pool && v.props.reuse_items && v.delegate.pools {
        ask(cx, d, id, ViewCall::Pooled { copy: l.copy });
        view(cx, id).pool.push((l.copy, l.item));
    } else {
        ask(cx, d, id, ViewCall::Drop { copy: l.copy });
    }
}

/// Before a change moves rows: where each copy is, and which run it is due if its place
/// changes.
fn note_positions(cx: &mut Cx, id: ItemId, op: &ModelOp) {
    let transitions = cx.tree.transitioners.contains_key(&id);
    view(cx, id).note_added(op, transitions);
    if !transitions {
        return;
    }
    for i in 0..view(cx, id).live.len() {
        let l = view(cx, id).live[i];
        let moved_row = op.kind == ModelOpKind::Move && l.row >= op.first && l.row <= op.last;
        let mut kind = match op.kind {
            ModelOpKind::Insert => vt::ADD_DISPLACED,
            ModelOpKind::Remove => vt::REMOVE_DISPLACED,
            _ if moved_row => vt::MOVE,
            _ => vt::MOVE_DISPLACED,
        };
        if kind != vt::MOVE && !cx.tree.vt_has(id, kind) {
            kind = vt::DISPLACED;
        }
        let v = view(cx, id);
        // where it was before the first change still stands
        if let Some(w) = v.was.iter_mut().find(|w| w.copy == l.copy) {
            w.kind = kind;
        } else if l.row <= v.rows {
            let w = Was { copy: l.copy, at: v.content_pos(l.row), cross: v.cross_of(l.row), kind };
            v.was.push(w);
        }
    }
}

/// A copy whose row went: kept while `remove` plays or onRemove may delay it, and dropped
/// otherwise.
fn retire(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: usize) {
    if !cx.tree.vt_has(id, vt::REMOVE) && !view(cx, id).delegate.removing {
        release(cx, d, id, at, false);
        return;
    }
    let item = view(cx, id).live[at].item;
    let (opacity, scale, rotation) = cx.tree.get(item).map_or((1.0, 1.0, 0.0), |n| (n.opacity, n.scale, n.rotation));
    let v = view(cx, id);
    let l = v.live.remove(at);
    let dying = Dying { copy: l.copy, item: l.item, at: v.content_pos(l.row), cross: v.cross_of(l.row), size: v.row_size(l.row), delay: false, told: false, started: false, opacity, scale, rotation };
    v.dying.push(dying);
}

fn drop_label(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, copy: CopyKey, item: ItemId) {
    // Out of the children now: this frame may be painted before the content is placed
    // again.
    cx.tree.view_unchild(id, item);
    ask(cx, d, id, ViewCall::DropSection { copy });
}

fn drop_heads(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    for h in std::mem::take(&mut view(cx, id).heads) {
        drop_label(cx, d, id, h.copy, h.item);
    }
    let v = view(cx, id);
    for held in [v.sticky.take(), v.next_label.take()].into_iter().flatten() {
        drop_label(cx, d, id, held.copy, held.item);
    }
}

/// Labels go with their rows; the next placement decides whether each still starts a
/// section, and with which text.
fn shift_heads(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, op: &ModelOp) {
    let k = op.last - op.first + 1;
    if view(cx, id).heads.is_empty() || k <= 0 {
        return;
    }
    let mut i = view(cx, id).heads.len();
    while i > 0 {
        i -= 1;
        let h = &mut view(cx, id).heads[i];
        match op.kind {
            ModelOpKind::Insert if h.row >= op.first => h.row += k,
            ModelOpKind::Remove if h.row >= op.first && h.row <= op.last => {
                let h = view(cx, id).heads.remove(i);
                drop_label(cx, d, id, h.copy, h.item);
            }
            ModelOpKind::Remove if h.row > op.last => h.row -= k,
            ModelOpKind::Move => h.row = moved(h.row, op),
            _ => {}
        }
    }
}

fn restart(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    drop_heads(cx, d, id);
    while !view(cx, id).live.is_empty() {
        let last = view(cx, id).live.len() - 1;
        release(cx, d, id, last, true);
    }
    let v = view(cx, id);
    v.was.clear();
    v.added_rows.clear();
    v.to_announce.clear();
    v.populated = false;
    v.rows = now.max(0);
    v.changed = true;
    v.sizes.clear();
    v.sizes.resize(v.rows as usize, -1.0);
    v.sizes_changed = true;
    v.fw.get_mut().valid = false;
    v.known_sum = 0.0;
    v.known_n = 0;
    v.counted = true;
    v.stale = true;
    if v.current >= v.rows {
        v.current = v.rows - 1;
    }
    if v.current < 0 && v.rows > 0 && !v.current_cleared {
        v.current = 0;
    }
    v.rebuild_starts();
}

/// What changed, in order, since the last time; `now` is how many rows the model has after
/// all of it. Copies follow their rows: an inserted or removed row shifts the copies after
/// it, a moved one takes its copy along.
pub fn model_ops(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ops: &[ModelOp], now: i32) {
    let Some(v) = cx.tree.views.get(&id) else { return };
    if !v.counted {
        restart(cx, d, id, now);
        return;
    }
    // Rows whose data changed, and nothing else: their copies are told, and a copy that
    // comes out a different size sends the touch-up to a full placement.
    let only_changes = !ops.is_empty() && !v.props.masonry() && !v.delegate.sections && ops.iter().all(|o| o.kind == ModelOpKind::Change);
    for op in ops {
        let k = op.last - op.first + 1;
        if matches!(op.kind, ModelOpKind::Insert | ModelOpKind::Remove | ModelOpKind::Move) {
            note_positions(cx, id, op);
            view(cx, id).follow_rows_changed(op);
        }
        shift_heads(cx, d, id, op);
        let v = view(cx, id);
        match op.kind {
            ModelOpKind::Insert => {
                if op.first < 0 || op.first > v.rows || k <= 0 {
                    return restart(cx, d, id, now);
                }
                let mut told = Vec::new();
                for l in &mut v.live {
                    if l.row >= op.first {
                        l.row += k;
                        told.push((l.copy, l.row));
                    }
                }
                let at = op.first as usize;
                v.sizes.splice(at..at, std::iter::repeat_n(-1.0, k as usize));
                v.sizes_changed = true;
                v.fw.get_mut().valid = false;
                v.rows += k;
                for (copy, row) in told {
                    ask(cx, d, id, ViewCall::Index { copy, row });
                }
            }
            ModelOpKind::Remove => {
                if op.first < 0 || op.last >= v.rows || k <= 0 {
                    return restart(cx, d, id, now);
                }
                let mut at = v.live.len();
                while at > 0 {
                    at -= 1;
                    let l = &mut view(cx, id).live[at];
                    if l.row >= op.first && l.row <= op.last {
                        retire(cx, d, id, at);
                    } else if l.row > op.last {
                        l.row -= k;
                        let (copy, row) = (l.copy, l.row);
                        ask(cx, d, id, ViewCall::Index { copy, row });
                    }
                }
                let v = view(cx, id);
                v.fw.get_mut().valid = false; // before the sizes go: no tree is kept up for rows about to leave it
                for r in op.first..=op.last {
                    v.set_size(r, -1.0);
                }
                v.sizes.drain(op.first as usize..=op.last as usize);
                v.sizes_changed = true;
                v.fw.get_mut().valid = false;
                v.rows -= k;
            }
            ModelOpKind::Move => {
                if op.first < 0 || op.last >= v.rows || k <= 0 || op.to < 0 || op.to + k > v.rows {
                    return restart(cx, d, id, now);
                }
                let mut told = Vec::new();
                for l in &mut v.live {
                    let r = moved(l.row, op);
                    if r != l.row {
                        l.row = r;
                        told.push((l.copy, r));
                    }
                }
                v.live.sort_by_key(|l| l.row);
                let part: Vec<f32> = v.sizes.drain(op.first as usize..=op.last as usize).collect();
                let to = op.to as usize;
                v.sizes.splice(to..to, part);
                v.sizes_changed = true;
                v.fw.get_mut().valid = false;
                for (copy, row) in told {
                    ask(cx, d, id, ViewCall::Index { copy, row });
                }
            }
            ModelOpKind::Change => {
                let told: Vec<CopyKey> = v.live.iter().filter(|l| l.row >= op.first && l.row <= op.last).map(|l| l.copy).collect();
                // A masonry places every row after it by its height, so a row with no
                // copy is measured again.
                if v.props.masonry() {
                    for r in op.first.max(0)..=op.last.min(v.rows - 1) {
                        if v.live_index(r).is_none() && v.sizes[r as usize] >= 0.0 {
                            v.set_size(r, -1.0);
                        }
                    }
                }
                for copy in told {
                    ask(cx, d, id, ViewCall::Changed { copy, fields: op.fields });
                }
            }
            ModelOpKind::Reset => return restart(cx, d, id, now),
        }
    }
    let v = view(cx, id);
    if v.rows != now {
        return restart(cx, d, id, now);
    }
    if v.current < 0 && v.rows > 0 && !v.current_cleared {
        v.current = 0;
    }
    if only_changes {
        v.copies_stale = true;
    } else {
        v.rebuild_starts();
        v.stale = true;
        v.changed = true;
    }
    cx.tree.want_next_frame();
}

/// A count on its own -- `model: 20` -- growing or shrinking at the end.
pub fn set_count(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    let now = now.max(0);
    let Some(v) = cx.tree.views.get(&id) else { return };
    let (counted, rows) = (v.counted, v.rows);
    if !counted {
        restart(cx, d, id, now);
    } else if now > rows {
        model_ops(cx, d, id, &[ModelOp::insert(rows, now - 1)], now);
    } else if now < rows {
        model_ops(cx, d, id, &[ModelOp::remove(now, rows - 1)], now);
    }
}

/// The copy for `row`, made now if the row has none (DelegateModel.create()). None beyond
/// the rows.
pub fn keep_copy(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> Option<CopyKey> {
    let v = cx.tree.views.get(&id)?;
    if row < 0 || row >= v.rows {
        return None;
    }
    if let Some(have) = v.copy_at(row) {
        return Some(have);
    }
    let made = obtain(cx, d, id, row);
    view(cx, id).stale = true; // placed with the others in the next tick
    cx.tree.want_next_frame();
    made.map(|m| m.0)
}

/// Runs ListView.onAdd and onRemove for what the last recompute changed. True when any
/// ran.
pub fn run_events(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) -> bool {
    let Some(v) = cx.tree.views.get_mut(&id) else { return false };
    let mut ran = false;
    let now = std::mem::take(&mut v.to_announce);
    for copy in now {
        if view(cx, id).live.iter().any(|l| l.copy == copy) {
            ask(cx, d, id, ViewCall::Added { copy });
            ran = true;
        }
    }
    let mut i = 0;
    while let Some(dy) = view(cx, id).dying.get_mut(i) {
        i += 1;
        if !dy.told {
            dy.told = true;
            let copy = dy.copy;
            ask(cx, d, id, ViewCall::Removing { copy });
            ran = true;
        }
    }
    let v = view(cx, id);
    if ran || !v.dying.is_empty() {
        v.stale = true;
    }
    ran
}

// ---- placing the rows ----

/// What every placement works with.
#[derive(Clone, Copy)]
struct Pass {
    id: ItemId,
    vp: Rect,
    across: bool,
    extent: f32,
    cross: f32,
    /// a list's constraints (and the header's and footer's)
    con: Constraints,
    /// what a row's delegate is measured against
    row_con: Constraints,
    reflect: bool,
}

impl Pass {
    fn new(cx: &mut Cx, id: ItemId) -> Option<Pass> {
        let vp = cx.tree.flickable(id)?.viewport;
        let v = cx.tree.views.get(&id)?;
        let across = v.props.across();
        let (extent, cross) = if across { (vp.w, vp.h) } else { (vp.h, vp.w) };
        let con = Constraints { max_w: if across { UNBOUNDED } else { cross }, max_h: if across { cross } else { UNBOUNDED }, ..Constraints::default() };
        let mut cell = con;
        if v.props.grid() {
            cell.max_w = if across { v.cell_main } else { v.cell_cross };
            cell.max_h = if across { v.cell_cross } else { v.cell_main };
        }
        if v.props.masonry() {
            // the delegate is given the column's width, exactly
            cell.min_w = v.cell_cross;
            cell.max_w = v.cell_cross;
        }
        let row_con = if v.list_starts() { con } else { cell };
        Some(Pass { id, vp, across, extent, cross, con, row_con, reflect: v.reflect })
    }

    /// A rectangle `along` px along the view and `across` px over, `len` by `wide`.
    fn rect(&self, along: f32, over: f32, len: f32, wide: f32) -> Rect {
        if self.across { Rect { x: self.vp.x + along, y: self.vp.y + over, w: len, h: wide } } else { Rect { x: self.vp.x + over, y: self.vp.y + along, w: wide, h: len } }
    }

    fn main(&self, s: Size) -> f32 {
        if self.across { s.w } else { s.h }
    }
    fn wide(&self, s: Size) -> f32 {
        if self.across { s.h } else { s.w }
    }

    /// Right to left, every rectangle placed is turned over about the middle of the
    /// viewport.
    fn turned(&self, mut r: Rect) -> Rect {
        if self.reflect {
            r.x = 2.0 * self.vp.x + self.vp.w - r.x - r.w;
        }
        r
    }

    /// A row: in a GridView its cell is what is turned over, and the delegate keeps its
    /// place at the cell's left.
    fn turned_row(&self, v: &ListView, mut r: Rect) -> Rect {
        if self.reflect {
            let slot = match v.props.shape {
                Shape::Grid { .. } if self.across => v.cell_main,
                Shape::Grid { .. } => v.cell_cross,
                _ => r.w,
            };
            r.x = 2.0 * self.vp.x + self.vp.w - r.x - slot;
        }
        r
    }

    fn put(&self, cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, item: ItemId, r: Rect) {
        cx.tree.view_resolve_mirror(self.id, item);
        let r = self.turned(r);
        Tree::arrange_to(cx, item, c, r, d);
    }

    fn put_row(&self, cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, item: ItemId, r: Rect) {
        cx.tree.view_resolve_mirror(self.id, item);
        let r = self.turned_row(view(cx, self.id), r);
        Tree::arrange_to(cx, item, c, r, d);
    }
}

/// A GridView's and a MasonryView's cells, from the viewport.
fn size_cells(cx: &mut Cx, id: ItemId, c: &Ctx) {
    let Some(vp) = cx.tree.flickable(id).map(|f| f.viewport) else { return };
    let v = view(cx, id);
    match v.props.shape {
        Shape::List => {}
        Shape::Grid { cell_width, cell_height, flow } => {
            let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
            let cw = if cell_width >= 0.0 { cell_width } else { 100.0 * dp };
            let ch = if cell_height >= 0.0 { cell_height } else { 100.0 * dp };
            v.props.vertical = flow == GridFlow::LeftToRight;
            v.cell_main = if v.props.vertical { ch } else { cw };
            v.cell_cross = if v.props.vertical { cw } else { ch };
            v.props.fixed_size = v.cell_main;
            v.props.spacing = 0.0;
            let cross = if v.props.vertical { vp.w } else { vp.h };
            // how many fit, said as a float first
            let fit = if v.cell_cross > 0.0 { cross / v.cell_cross } else { 1.0 };
            v.cols = if fit >= 1.0 { fit.min(65536.0) as i32 } else { 1 };
        }
        Shape::Masonry { columns, column_spacing } => {
            v.props.vertical = true;
            v.cols = columns.clamp(1, 1024);
            v.cross_gap = column_spacing.max(0.0);
            let wide = vp.w - v.cross_gap * (v.cols - 1) as f32;
            v.cell_cross = if wide > 0.0 { wide / v.cols as f32 } else { 0.0 };
        }
    }
}

fn place_key(cx: &mut Cx, id: ItemId) -> Option<PlaceKey> {
    let (mirrored, pass_mirror, pass_inherit) = cx.tree.get(id).map(|n| (n.mirrored(), n.pass_mirror, n.pass_inherit))?;
    let v = cx.tree.views.get(&id)?;
    Some(PlaceKey { props: v.props, delegate: v.delegate, cell_main: v.cell_main, cell_cross: v.cell_cross, cross_gap: v.cross_gap, mirrored, pass_mirror, pass_inherit, rows: v.rows, current: v.current, cols: v.cols })
}

/// Placed again with nothing about the placement changed, the window is the one placed
/// last time: only what changed inside the copies is arranged again.
fn touch_up_ok(cx: &mut Cx, id: ItemId) -> bool {
    // asked every time: a full placement clears it as well
    let own = cx.tree.get_mut(id).is_some_and(|n| n.take_relayout_self());
    let (incremental, generation) = (cx.tree.incremental_layout(), cx.tree.layout_generation());
    let key = place_key(cx, id);
    let Some(f) = cx.tree.flickable(id) else { return false };
    let Some(v) = cx.tree.views.get(&id) else { return false };
    let pos = if v.props.across() { f.h.pos } else { f.v.pos };
    if own || !v.placed_once || !v.counted || v.stale || v.changed || v.pending_row >= 0 || v.track
        || !incremental || generation != v.placed_layout_gen || f.viewport != v.placed_vp
        || f.h.pos != f.h.placed || f.v.pos != f.v.placed || f.content_width != f.placed_cw
        || f.content_height != f.placed_ch || !v.dying.is_empty() || !v.was.is_empty() || !v.added_rows.is_empty()
        || !v.window_settled || pos != v.window_pos || key != v.placed_key
    {
        return false;
    }
    // A copy on its way somewhere is shown where its run has it, not where it was placed.
    if v.live.iter().any(|l| cx.tree.vt_running(id, l.item)) {
        return false;
    }
    // A section label that changed may change its row's size.
    let marked = |item: ItemId| cx.tree.get(item).is_some_and(|n| n.layout_marked());
    !v.heads.iter().any(|h| marked(h.item)) && ![&v.sticky, &v.next_label].into_iter().flatten().any(|h| marked(h.item))
}

/// A header or footer whose content changed, at the place it had: false when it measures a
/// different length, which moves the rows.
fn touch_up_end(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, item: Option<ItemId>, placed_len: f32, at: Option<Rect>) -> Option<Option<Rect>> {
    let Some(item) = item else { return Some(at) };
    let Some((marked, laid_out)) = cx.tree.get(item).map(|n| (n.layout_marked(), n.laid_out())) else { return Some(at) };
    if !marked {
        return Some(at);
    }
    let mut at = at.filter(|_| laid_out)?;
    let s = cx.tree.measure(item, c, p.con);
    if p.main(s) != placed_len {
        return None;
    }
    if p.across {
        at.h = s.h;
    } else {
        at.w = s.w;
    }
    p.put(cx, d, c, item, at);
    Some(Some(at))
}

/// False, part done, when a full placement is wanted after all.
fn touch_up(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass) -> bool {
    let id = p.id;
    for i in 0..view(cx, id).live.len() {
        let l = view(cx, id).live[i];
        let Some((marked, laid_out)) = cx.tree.get(l.item).map(|n| (n.layout_marked(), n.laid_out())) else { continue };
        if !marked {
            if l.at.is_none() && laid_out {
                return false;
            }
            continue;
        }
        let s = cx.tree.measure(l.item, c, p.row_con);
        let v = view(cx, id);
        let head = v.head_index(l.row).map_or(0.0, |h| v.heads[h].size);
        let main = head + if v.props.fixed_size >= 0.0 { v.props.fixed_size } else { p.main(s).max(0.0) };
        if v.sizes.get(l.row as usize) != Some(&main) {
            return false;
        }
        if !laid_out {
            continue;
        }
        let Some(mut r) = l.at else { return false };
        if p.across {
            r.h = s.h;
        } else if !v.props.masonry() {
            r.w = s.w;
        }
        v.live[i].at = Some(r);
        p.put_row(cx, &mut *d, c, l.item, r);
    }
    let v = view(cx, id);
    let (header, footer, head_len, foot_len, head_at, foot_at) = (v.props.header, v.props.footer, v.placed_head, v.placed_foot, v.head_at, v.foot_at);
    let Some(head_at) = touch_up_end(cx, &mut *d, c, p, header, head_len, head_at) else { return false };
    let Some(foot_at) = touch_up_end(cx, &mut *d, c, p, footer, foot_len, foot_at) else { return false };
    let v = view(cx, id);
    (v.head_at, v.foot_at) = (head_at, foot_at);
    // Where the highlight is: it moves on its own, in tick().
    if v.props.highlight.is_some() {
        let pos = axis_pos(cx, id).round();
        place_highlight(cx, d, c, p, pos);
    }
    view(cx, id).copies_stale = false;
    true
}

fn axis_pos(cx: &mut Cx, id: ItemId) -> f32 {
    let across = view(cx, id).props.across();
    cx.tree.flickable(id).map_or(0.0, |f| if across { f.h.pos } else { f.v.pos })
}

/// Measures the rows and arranges the copies (DIL's place_content).
fn place_content(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    size_cells(cx, id, c);
    // Right to left: placed turned over, and a horizontal list's content runs from the
    // right.
    let mirrored = cx.tree.get(id).is_some_and(|n| n.mirrored());
    let v = view(cx, id);
    v.reflect = (v.props.right_to_left != mirrored) && (v.props.across() || !v.list_starts());
    let flip = v.reflect && v.props.across();
    if let Some(f) = cx.tree.flickable_mut(id) {
        f.flip_x = flip;
    }
    let Some(p) = Pass::new(cx, id) else { return };
    if touch_up_ok(cx, id) && touch_up(cx, &mut *d, c, &p) {
        return;
    }
    let children_before: Vec<ItemId> = cx.tree.get(id).map_or_else(Vec::new, |n| n.kids().to_vec());
    if !view(cx, id).counted {
        let n = count_rows(cx, d, id);
        restart(cx, d, id, n);
    }
    let v = view(cx, id);
    v.stale = false;
    v.copies_stale = false;
    v.sec_row = [-1, -1]; // section texts are kept for this placement only
    if let Some(n) = cx.tree.get_mut(id) {
        n.take_relayout_self();
    }

    let v = view(cx, id);
    if v.props.masonry() && (v.measured_cross - v.cell_cross).abs() > 0.5 {
        // A new column width: every height is measured again.
        v.measured_cross = v.cell_cross;
        for r in 0..v.rows {
            if v.sizes[r as usize] >= 0.0 {
                v.set_size(r, -1.0);
            }
        }
    }

    // Before the first row: the header, and the highlight range's beginning when it is
    // enforced. After the last: the footer, and what lets the last row reach the range.
    let (header, footer) = (v.props.header, v.props.footer);
    let (mut lead, mut tail) = (v.props.margin_lead(), v.props.margin_tail());
    let (mut placed_head, mut placed_foot) = (0.0, 0.0);
    if let Some(h) = cx.tree.laid_out_item(header) {
        placed_head = p.main(cx.tree.measure(h, c, p.con));
        lead += placed_head;
    }
    if let Some(f) = cx.tree.laid_out_item(footer) {
        placed_foot = p.main(cx.tree.measure(f, c, p.con));
        tail += placed_foot;
    }
    let v = view(cx, id);
    (v.placed_head, v.placed_foot) = (placed_head, placed_foot);
    if v.props.highlight_range_mode == Range::StrictlyEnforceRange {
        let b = v.range_begin(p.extent);
        let last = if !v.list_starts() || v.rows <= 0 { v.estimate() } else { v.row_size(v.rows - 1) };
        lead += b;
        tail += (p.extent - b - last).max(0.0);
    }
    (v.lead, v.tail) = (lead, tail);
    v.rebuild_starts();

    // Rows went away and left the position past the end: back inside at once.
    if std::mem::take(&mut v.changed) {
        let max = (v.content_end() - p.extent).max(0.0);
        if let Some(f) = cx.tree.flickable_mut(id) {
            let m = if p.across { &mut f.h } else { &mut f.v };
            if !m.dragging && m.vel == 0.0 && !m.gliding && m.pos > max {
                m.pos = max;
            }
        }
    }

    // The row at the start of the viewport, and how far into it: where it is on screen
    // stays put while the rows around it are measured.
    let mut pos = axis_pos(cx, id);
    let v = view(cx, id);
    let mut anchor = v.row_at(pos);
    let mut into = if v.rows > 0 { pos - v.row_start(anchor) } else { 0.0 };
    let placing = v.pending_row >= 0 && v.rows > 0;

    // Nothing measured yet: one row first, for an estimate of the rest.
    if v.rows > 0 && v.props.fixed_size < 0.0 && v.known_n == 0 {
        let r = if placing { v.pending_row.min(v.rows - 1) } else { anchor };
        if let Some((_, item)) = obtain(cx, d, id, r) {
            let s = cx.tree.measure(item, c, p.row_con);
            let v = view(cx, id);
            v.set_size(r, p.main(s).max(0.0));
            v.rebuild_starts();
        }
    }

    view(cx, id).added_rows.sort_unstable(); // looked up by row below

    let (mut first, mut last) = (0, -1);
    // a pass that changed no row's size: the window is what another placement would make
    let mut settled = false;
    // ...and none left out for being unmeasured, to come in at the next placement
    let mut cut = false;
    for pass in 0..8 {
        let v = view(cx, id);
        if placing {
            pos = v.pending_target(p.extent, pos);
        } else if v.rows > 0 {
            // The anchor measured smaller than the estimate the position was taken
            // against: the viewport starts in a later row.
            while !v.props.masonry() && anchor < v.rows - 1 && into > 0.0 && into >= v.row_size(anchor) + v.props.spacing {
                into -= v.row_size(anchor) + v.props.spacing;
                anchor += 1;
            }
            pos = v.row_start(anchor) + into;
        }

        // A row starting exactly where the viewport and its cache end has no copy.
        let cache = v.props.cache_buffer;
        first = if v.rows > 0 { v.row_at(pos - cache - if v.props.masonry() { v.tallest } else { 0.0 }) } else { 0 };
        last = if v.rows > 0 { v.row_before(pos + p.extent + cache) } else { -1 };
        if v.props.grid() {
            first = (first / v.cols) * v.cols; // the whole line
        }
        if v.props.masonry() && first > 0 {
            let before = v.known_n;
            measure_ahead(cx, d, c, &p, first);
            let v = view(cx, id);
            if v.known_n != before {
                v.rebuild_starts();
                if pass < 7 {
                    continue;
                }
            }
        }
        let v = view(cx, id);
        if last - first + 1 > MAX_LIVE {
            last = first + MAX_LIVE - 1;
        }
        let est = v.estimate().max(MIN_ROW);
        if v.rows > 0 && v.props.fixed_size < 0.0 && v.known_n < v.rows {
            // The estimate says more rows than can fit: rows not measured yet are let in
            // a window's worth at a time.
            let budget = ((p.extent + 2.0 * cache) / est) as i32 + 1;
            let mut unknown = 0;
            let measured_to = last;
            for r in first..=measured_to {
                if v.sizes[r as usize] < 0.0 {
                    unknown += 1;
                    if unknown > budget {
                        last = r - 1;
                        cut = true;
                        break;
                    }
                }
            }
        }

        // What left the window goes first, so a view that reuses copies hands those to
        // the rows that came in.
        release_outside(cx, d, id, first, last);

        // Labels of sections out of the window go too.
        let mut i = view(cx, id).heads.len();
        while i > 0 {
            i -= 1;
            let h = view(cx, id).heads[i];
            if h.row < first || h.row > last {
                view(cx, id).heads.remove(i);
                drop_label(cx, d, id, h.copy, h.item);
            }
        }

        let mut changed = false;
        for r in first..=last {
            let Some((copy, item)) = obtain(cx, d, id, r) else { continue };
            let adds = cx.tree.vt_has(id, vt::ADD);
            let v = view(cx, id);
            // Sorted at the top of this placement: a search, not a walk of every row a
            // bulk insert added for each row of the window.
            if let Ok(at) = v.added_rows.binary_search(&r) {
                v.added_rows.remove(at);
                if v.delegate.added {
                    v.to_announce.push(copy);
                }
                if adds {
                    v.was.push(Was { copy, at: -1.0, cross: 0.0, kind: vt::ADD });
                }
            }
            let s = cx.tree.measure(item, c, p.row_con);
            let head = place_head(cx, d, c, &p, r);
            let v = view(cx, id);
            let main = head + if v.props.fixed_size >= 0.0 { v.props.fixed_size } else { p.main(s).max(0.0) };
            if v.sizes[r as usize] != main {
                v.set_size(r, main);
                changed = true;
            }
        }
        if !changed {
            settled = true;
            break;
        }
        view(cx, id).rebuild_starts();
    }
    let v = view(cx, id);
    // A row added out of the window is not one that was added in view: it plays no `add`
    // and says no onAdd when it is scrolled to later; both run only for the
    // items an insertion itself makes. Left on the list, such a row also kept every later
    // layout pass from the touch-up (touch_up_ok()) for good -- a log appended to under the
    // window placed all its rows again each pass (review 2026-12-11 B1). The rows a cut
    // window left for the next placement stay.
    if !v.added_rows.is_empty() {
        let (keep_from, keep_to) = if cut { (last + 1, last + MAX_LIVE) } else { (v.rows, v.rows) };
        v.added_rows.retain(|&r| r >= keep_from && r <= keep_to);
    }
    v.pending_row = -1;
    // Where the window was worked out, which may not be where the content ends up.
    v.window_pos = pos;
    v.window_settled = settled && !cut;

    // The current row changed: the view goes to it. The first time the content is placed,
    // at once; afterwards, gliding.
    let Some(f) = cx.tree.flickable_mut(id) else { return };
    // contentX or contentY written since the row was made current
    let written = std::mem::take(&mut f.content_written);
    let m = if p.across { &mut f.h } else { &mut f.v };
    m.pos = pos;
    let mut m = *m;
    let v = view(cx, id);
    // A finger that takes the content has it, and so does a place written.
    if m.dragging || (written && v.placed_once && !(v.opening && !v.painted_once)) {
        v.track = false;
    }
    let mut wants_frame = false;
    if v.track && v.current >= 0 && v.rows > 0 && !m.dragging {
        let to = v.track_target(p.extent, m.pos);
        let opening = !v.placed_once || (v.opening && !v.painted_once);
        if opening {
            // The row it opens on: at once, and again at the next placement until it has
            // been painted.
            if (m.pos - to).abs() >= 0.5 {
                v.stale = true;
            }
            m.pos = to;
            pos = to;
        } else if m.gliding {
            m.retarget(to);
        } else if (m.pos - to).abs() >= 0.5 {
            let dist = (to - m.pos).abs();
            let secs = if v.props.highlight_move_duration >= 0 { v.props.highlight_move_duration as f32 / 1000.0 } else { dist / (v.props.highlight_move_velocity * c.scale).max(1.0) };
            wants_frame = m.glide(to, secs.min(1.5));
        }
        if !opening && !m.gliding && (m.pos - to).abs() < 0.5 {
            v.track = false;
        }
    }

    // Strictly enforced, the row in the range is the current one while the content is
    // moved by a finger or a flick.
    if v.props.highlight_range_mode == Range::StrictlyEnforceRange && v.rows > 0 && (m.dragging || m.vel != 0.0) {
        let mut r = v.row_at(pos + v.range_begin(p.extent));
        if v.props.grid() {
            r = (v.rows - 1).min((r / v.cols) * v.cols + if v.current < 0 { 0 } else { v.current % v.cols });
        }
        v.current = r;
    }
    if let Some(f) = cx.tree.flickable_mut(id) {
        if p.across {
            f.h = m;
        } else {
            f.v = m;
        }
    }
    if wants_frame {
        cx.tree.want_next_frame();
    }

    // Copies beyond the cache go.
    release_outside(cx, d, id, first, last);

    let transitions = cx.tree.transitioners.contains_key(&id);
    let v = view(cx, id);
    let first_population = transitions && !v.populated && v.rows > 0;
    if v.rows > 0 {
        v.populated = true;
    }
    // Where things are put, at whole pixels of scroll: `pos` itself stays exact.
    let pos_px = pos.round();
    let (h_px, v_px) = cx.tree.flickable(id).map_or((0.0, 0.0), |f| (f.h.pos.round(), f.v.pos.round()));
    let scroll = if p.across { -v_px } else { -h_px };
    if let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
        kids.clear();
    }
    let v = view(cx, id);
    if let Some(hl) = v.props.highlight
        && v.current >= 0
        && v.current < v.rows
    {
        cx.tree.view_child(id, hl);
    }
    for i in 0..view(cx, id).live.len() {
        let v = view(cx, id);
        let l = v.live[i];
        v.live[i].at = None;
        let head = v.head_index(l.row).map(|h| v.heads[h]);
        let mut head_len = 0.0;
        if let Some(h) = head {
            head_len = h.size;
            let along = view(cx, id).row_start(l.row) - pos_px;
            let ls = cx.tree.measured_of(h.item);
            cx.tree.view_child(id, h.item);
            let r = p.rect(along, scroll, h.size, p.wide(ls));
            p.put(cx, &mut *d, c, h.item, r);
        }
        cx.tree.view_child(id, l.item);
        let Some((laid_out, s)) = cx.tree.get(l.item).map(|n| (n.laid_out(), n.measured())) else { continue };
        if !laid_out {
            continue;
        }
        let v = view(cx, id);
        let mut at = v.row_start(l.row) - pos_px + head_len;
        let len = v.row_size(l.row) - head_len;
        let place = v.cross_of(l.row);
        let mut over = scroll + place;
        if transitions {
            let dest = v.row_start(l.row) + head_len;
            let point = |along: f32, cross: f32| if p.across { Vec2 { x: along, y: cross } } else { Vec2 { x: cross, y: along } };
            let to = point(dest, place);
            // Due a run: it was somewhere else before the rows changed, it was just
            // inserted, or the rows are being shown for the first time.
            if let Some(wi) = v.was.iter().position(|w| w.copy == l.copy) {
                let w = v.was.remove(wi);
                let add = w.kind == vt::ADD;
                if add || w.at != dest || w.cross != place {
                    let from = if add { to } else { point(w.at, w.cross) };
                    cx.tree.vt_start(id, l.item, w.kind, l.row, from, to, c.scale);
                }
            }
            if first_population {
                cx.tree.vt_start(id, l.item, vt::POPULATE, l.row, to, to, c.scale);
            }
            if let Some(s) = vt::shown(cx, &mut *d, id, l.item, to) {
                at = if p.across { s.x } else { s.y } - pos_px;
                over = scroll + if p.across { s.y } else { s.x };
            }
        }
        let v = view(cx, id);
        let wide = if v.props.masonry() && !p.across { v.cell_cross } else { p.wide(s) };
        let r = p.rect(at, over, len, wide);
        v.live[i].at = Some(r);
        p.put_row(cx, &mut *d, c, l.item, r);
    }
    view(cx, id).was.clear();
    place_dying(cx, &mut *d, c, &p, pos_px);
    place_labels(cx, d, c, &p, pos_px);
    place_extras(cx, d, c, &p, pos_px);
    view(cx, id).placed_once = true;

    let v = view(cx, id);
    let total = v.content_end();
    let wide = if v.props.grid() { p.cross.max(v.cols as f32 * v.cell_cross) } else { p.cross };
    let key = place_key(cx, id);
    let generation = cx.tree.layout_generation();
    let mut bump = false;
    if let Some(f) = cx.tree.flickable_mut(id) {
        // what reads contentWidth or contentHeight hears it
        bump = (if p.across { f.content.w } else { f.content.h }) != total;
        f.content = if p.across { Size { w: total, h: wide } } else { Size { w: wide, h: total } };
        if f.content_width >= 0.0 {
            f.content.w = f.content_width;
        }
        if f.content_height >= 0.0 {
            f.content.h = f.content_height;
        }
        f.placed_cw = f.content_width;
        f.placed_ch = f.content_height;
    }
    if bump {
        cx.tree.flick_bump_serial(id);
    }
    let v = view(cx, id);
    v.placed_vp = p.vp;
    v.placed_layout_gen = generation;
    v.placed_key = key;
    cx.tree.flick_note_placed(id);
    // delegates made and let go: drawn anew
    if cx.tree.get(id).is_some_and(|n| n.kids() != children_before) {
        cx.tree.repaint(id);
    }
    check_end(cx, id, pos, p.extent);
}

fn release_outside(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, first: i32, last: i32) {
    let mut i = view(cx, id).live.len();
    while i > 0 {
        i -= 1;
        let row = view(cx, id).live[i].row;
        if (row < first || row > last) && !persisted(cx, d, id, row) {
            release(cx, d, id, i, true);
        }
    }
}

/// A section's first row carries its label, inline, before it: made or told, and measured.
/// Its length, 0 for a row with none.
fn place_head(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, r: i32) -> f32 {
    let id = p.id;
    let v = view(cx, id);
    let at = v.head_index(r);
    let labelled = v.props.section_labels & INLINE_LABELS != 0 && v.delegate.sections && starts_section(cx, d, id, r);
    if !labelled {
        if let Some(at) = at {
            let h = view(cx, id).heads.remove(at);
            drop_label(cx, d, id, h.copy, h.item);
        }
        return 0.0;
    }
    let text = section_kept(cx, d, id, r);
    let (copy, item) = match at {
        Some(at) => {
            let h = view(cx, id).heads[at];
            ask(cx, d, id, ViewCall::SectionText { copy: h.copy, text });
            (h.copy, h.item)
        }
        None => {
            let ViewCall::MakeSection { out: Some((copy, item)), .. } = ask(cx, d, id, ViewCall::MakeSection { text, out: None }) else { return 0.0 };
            view(cx, id).heads.push(Head { row: r, copy, item, size: 0.0 });
            (copy, item)
        }
    };
    let s = cx.tree.measure(item, c, p.con);
    let size = p.main(s);
    if let Some(h) = view(cx, id).heads.iter_mut().find(|h| h.copy == copy) {
        h.size = size;
    }
    size
}

/// The label of row `row`'s section; "" beyond the rows or without sections.
pub fn section_of(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> String {
    let Some(v) = cx.tree.views.get(&id) else { return String::new() };
    if !v.delegate.sections || row < 0 || row >= v.rows {
        return String::new();
    }
    match ask(cx, d, id, ViewCall::Section { row, out_text: String::new() }) {
        ViewCall::Section { out_text, .. } => out_text,
        _ => String::new(),
    }
}

/// Row `row`'s section text as this placement has it: asked of the delegate only when
/// it is not one of the two kept.
fn section_kept(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> String {
    let v = view(cx, id);
    if let Some(i) = v.sec_row.iter().position(|&r| r == row) {
        return v.sec_text[i].clone();
    }
    let text = section_of(cx, d, id, row);
    let v = view(cx, id);
    // Over the earlier row of the two: a walk goes on from the later one.
    let at = if v.sec_row[0] <= v.sec_row[1] { 0 } else { 1 };
    v.sec_row[at] = row;
    v.sec_text[at] = text.clone();
    text
}

fn starts_section(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> bool {
    if !view(cx, id).delegate.sections {
        return false;
    }
    if row == 0 {
        return true;
    }
    // Both rows in the two slots, each asked of the delegate only when it is in
    // neither: walking on, row r - 1 is the row the last call asked for.
    let v = view(cx, id);
    let mut a = v.sec_row.iter().position(|&r| r == row);
    let mut b = v.sec_row.iter().position(|&r| r == row - 1);
    if a.is_none() {
        let at = b.map_or(0, |b| 1 - b);
        let text = section_of(cx, d, id, row);
        let v = view(cx, id);
        v.sec_row[at] = row;
        v.sec_text[at] = text;
        a = Some(at);
    }
    let a = a.unwrap_or(0);
    if b.is_none() {
        let at = 1 - a;
        let text = section_of(cx, d, id, row - 1);
        let v = view(cx, id);
        v.sec_row[at] = row - 1;
        v.sec_text[at] = text;
        b = Some(at);
    }
    let v = view(cx, id);
    v.sec_text[a] != v.sec_text[b.unwrap_or(1 - a)]
}

/// A held label showing `text`: made the first time, told when it changes.
fn label_copy(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, held: Option<Held>, text: String) -> Option<Held> {
    match held {
        None => match ask(cx, d, id, ViewCall::MakeSection { text: text.clone(), out: None }) {
            ViewCall::MakeSection { out: Some((copy, item)), .. } => Some(Held { copy, item, text }),
            _ => None,
        },
        Some(mut h) => {
            if h.text != text {
                ask(cx, d, id, ViewCall::SectionText { copy: h.copy, text: text.clone() });
                h.text = text;
            }
            Some(h)
        }
    }
}

/// The labels held at the viewport's ends, over the rows.
fn place_labels(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, pos: f32) {
    let id = p.id;
    let v = view(cx, id);
    if !v.delegate.sections || v.rows <= 0 {
        return;
    }
    let (labels, rows) = (v.props.section_labels, v.rows);
    let put = |cx: &mut Cx, d: Dispatch<'_>, item: ItemId, at: f32, s: Size| {
        cx.tree.view_child(id, item);
        p.put(cx, d, c, item, p.rect(at, 0.0, p.main(s), p.wide(s)));
    };
    if labels & CURRENT_LABEL_AT_START != 0 {
        let top = view(cx, id).row_at(pos);
        let text = section_of(cx, d, id, top);
        let held = view(cx, id).sticky.take();
        let held = label_copy(cx, d, id, held, text);
        view(cx, id).sticky = held.clone();
        if let Some(h) = held {
            let s = cx.tree.measure(h.item, c, p.con);
            let size = p.main(s);
            let mut at = 0.0f32;
            // The next section's first row pushes it off as it arrives.
            let mut r = top + 1;
            while r < rows && view(cx, id).row_start(r) - pos < p.extent {
                if starts_section(cx, d, id, r) {
                    at = (view(cx, id).row_start(r) - pos - size).min(0.0);
                    break;
                }
                r += 1;
            }
            put(cx, &mut *d, h.item, at, s);
        }
    } else if let Some(h) = view(cx, id).sticky.take() {
        drop_label(cx, d, id, h.copy, h.item);
    }
    let mut next = None;
    if labels & NEXT_LABEL_AT_END != 0 {
        let bottom = view(cx, id).row_before(pos + p.extent);
        let mut r = bottom + 1;
        while r < rows && r < bottom + 512 {
            if starts_section(cx, d, id, r) {
                next = Some(r);
                break;
            }
            r += 1;
        }
    }
    match next {
        Some(next) => {
            let text = section_of(cx, d, id, next);
            let held = view(cx, id).next_label.take();
            let held = label_copy(cx, d, id, held, text);
            view(cx, id).next_label = held.clone();
            if let Some(h) = held {
                let s = cx.tree.measure(h.item, c, p.con);
                put(cx, &mut *d, h.item, p.extent - p.main(s), s);
            }
        }
        None => {
            if let Some(h) = view(cx, id).next_label.take() {
                drop_label(cx, d, id, h.copy, h.item);
            }
        }
    }
}

/// Copies whose rows went, where they were, until they may go.
fn place_dying(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, pos: f32) {
    let id = p.id;
    let point = |along: f32, cross: f32| if p.across { Vec2 { x: along, y: cross } } else { Vec2 { x: cross, y: along } };
    let mut i = view(cx, id).dying.len();
    while i > 0 {
        i -= 1;
        let mut dy = view(cx, id).dying[i];
        if dy.told && !dy.started && cx.tree.vt_has(id, vt::REMOVE) {
            dy.started = true;
            view(cx, id).dying[i].started = true;
            let here = point(dy.at, dy.cross);
            cx.tree.vt_start(id, dy.item, vt::REMOVE, -1, here, here, c.scale);
        }
        let playing = dy.started && cx.tree.vt_running(id, dy.item);
        // Gone once told, not delayed, and done playing.
        if dy.told && !dy.delay && !playing {
            cx.tree.vt_forget(id, dy.item);
            view(cx, id).dying.remove(i);
            cx.tree.view_unchild(id, dy.item);
            let v = view(cx, id);
            if v.props.reuse_items && v.delegate.pools {
                // Set aside for the next row, as it was before it went.
                cx.tree.repaint(id);
                if let Some(n) = cx.tree.get_mut(dy.item) {
                    (n.opacity, n.scale, n.rotation) = (dy.opacity, dy.scale, dy.rotation);
                }
                ask(cx, d, id, ViewCall::Pooled { copy: dy.copy });
                view(cx, id).pool.push((dy.copy, dy.item));
            } else {
                ask(cx, d, id, ViewCall::Drop { copy: dy.copy });
            }
            continue;
        }
        let mut at = point(dy.at, dy.cross);
        if let Some(s) = vt::shown(cx, &mut *d, id, dy.item, at) {
            at = s;
        }
        let size = cx.tree.measured_of(dy.item);
        cx.tree.view_child(id, dy.item);
        let scroll = cx.tree.flickable(id).map_or(0.0, |f| if p.across { -f.v.pos.round() } else { -f.h.pos.round() });
        let (along, cross) = if p.across { (at.x, at.y) } else { (at.y, at.x) };
        let r = p.rect(along - pos, cross + scroll, dy.size, p.wide(size));
        let r = p.turned_row(view(cx, id), r);
        Tree::arrange_to(cx, dy.item, c, r, &mut *d);
    }
}

fn check_end(cx: &mut Cx, id: ItemId, pos: f32, extent: f32) {
    let v = view(cx, id);
    if v.props.end_reached_threshold < 0.0 || !v.delegate.end_reached {
        return;
    }
    let near = v.content_end() - (pos + extent) <= v.props.end_reached_threshold;
    let fire = near && (!v.near_end || v.rows != v.fired_rows);
    v.near_end = near;
    if fire {
        v.fire_end = true;
        v.fired_rows = v.rows;
        cx.tree.want_next_frame();
    }
}

/// A masonry's rows above the window, measured at this width before any of them is placed,
/// so the columns they went to stay where they are. At most 256 a placement.
fn measure_ahead(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, upto: i32) {
    let id = p.id;
    let mut budget = 256;
    let mut r = 0;
    while r < upto && r < view(cx, id).rows && budget > 0 {
        let v = view(cx, id);
        if v.sizes[r as usize] < 0.0 && v.live_index(r).is_none()
            && let Some((_, item)) = obtain(cx, d, id, r)
        {
            budget -= 1;
            let s = cx.tree.measure(item, c, p.row_con);
            view(cx, id).set_size(r, p.main(s).max(0.0));
            if let Some(at) = view(cx, id).live_index(r)
                && !persisted(cx, d, id, r)
            {
                release(cx, d, id, at, true);
            }
        }
        r += 1;
    }
}

/// The highlight, at the current row or on its way there.
fn place_highlight(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, pos: f32) {
    let id = p.id;
    let v = view(cx, id);
    if v.current < 0 || v.current >= v.rows {
        return;
    }
    let (current, highlight) = (v.current, v.props.highlight);
    let Some(hl) = cx.tree.laid_out_item(highlight) else { return };
    let v = view(cx, id);
    if !v.hl_placed || !v.props.highlight_follows_current_item {
        v.hl_pos = v.row_start(current);
        v.hl_placed = true;
    }
    let s = cx.tree.measure(hl, c, p.con);
    let v = view(cx, id);
    let row = v.item_at_index(current);
    if v.hl_size < 0.0 || !v.props.highlight_follows_current_item {
        v.hl_size = v.row_size(current);
    }
    let (along, at, grid, cell_cross, place) = (v.hl_size, v.hl_pos - pos, v.props.grid(), v.cell_cross, v.cross_of(current));
    let wide = row.map_or_else(|| p.wide(s), |r| {
        let f = cx.tree.frame(r);
        if p.across { f.h } else { f.w }
    });
    let r = if grid { p.rect(at, place, along, cell_cross) } else { p.rect(at, 0.0, along, wide) };
    p.put(cx, d, c, hl, r);
}

/// The header, the footer and the highlight, at the position the rows were just placed at.
fn place_extras(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, p: &Pass, pos: f32) {
    let id = p.id;
    let v = view(cx, id);
    let moved_by = pos - v.last_pos;
    v.last_pos = pos;
    v.head_at = None;
    v.foot_at = None;
    place_highlight(cx, &mut *d, c, p, pos);

    let header = view(cx, id).props.header;
    if let Some(h) = cx.tree.laid_out_item(header) {
        let s = cx.tree.measured_of(h);
        let size = p.main(s);
        let v = view(cx, id);
        let mut at = v.props.margin_lead() - pos;
        match v.props.header_positioning {
            Place::Overlay => at = 0.0,
            Place::PullBack => {
                v.pull_head = (v.pull_head - moved_by).max(-size).min(0.0);
                at = at.max(v.pull_head);
            }
            Place::Inline => {}
        }
        let r = p.rect(at, 0.0, size, p.wide(s));
        v.head_at = Some(r);
        p.put(cx, &mut *d, c, h, r);
        cx.tree.view_child(id, h);
    }
    let footer = view(cx, id).props.footer;
    if let Some(f) = cx.tree.laid_out_item(footer) {
        let s = cx.tree.measured_of(f);
        let size = p.main(s);
        let v = view(cx, id);
        let end = (if v.rows > 0 { v.row_start(v.rows) } else { v.lead }) - pos;
        let mut at = end;
        match v.props.footer_positioning {
            Place::Overlay => at = p.extent - size,
            Place::PullBack => {
                v.pull_foot = (v.pull_foot + moved_by).min(size).max(0.0);
                at = end.min(p.extent - size + v.pull_foot);
            }
            Place::Inline => {}
        }
        let r = p.rect(at, 0.0, size, p.wide(s));
        v.foot_at = Some(r);
        p.put(cx, d, c, f, r);
        cx.tree.view_child(id, f);
    }
}

// ---- the frame ----

/// The view's arrange, once its viewport is set (DIL's ListView::place_content, called by
/// Flickable::arrange): makes the rows in the window and places them. The view's own frame
/// is left as it is.
pub fn arrange_rows(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if !cx.tree.views.contains_key(&id) {
        return;
    }
    let keep = cx.tree.frame(id);
    place_content(cx, d, id, c);
    if let Some(n) = cx.tree.get_mut(id) {
        n.frame = keep;
    }
}

/// Places the content again now, outside a layout pass (DIL's replace_now).
fn replace_now(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    // (the Flickable's: its place_content is arrange_rows for a view)
    Tree::flick_replace_now(cx, id, c, d);
}

/// The top of a view's paint (ListView::paint, TableView::paint): rows that changed after
/// this frame's tick -- a timer's handler, applied in the recompute after it -- are placed
/// now, so nothing is painted where it was. A current row made current from here on glides.
pub(crate) fn before_paint(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    let stale = match cx.tree.views.get_mut(&id) {
        Some(v) => {
            v.painted_once = true;
            v.stale || v.copies_stale
        }
        None => cx.tree.tables.get(&id).is_some_and(|t| t.placement_stale()),
    };
    if stale && cx.tree.get(id).is_some_and(|n| n.visible) && cx.tree.flickable(id).is_some_and(|f| f.viewport.w > 0.0 || f.viewport.h > 0.0) {
        Tree::flick_replace_now(cx, id, c, d);
    }
}

/// A step of the highlight towards `target`.
fn step_towards(at: f32, target: f32, velocity: f32, duration: i32, scale: f32, dt: f32) -> f32 {
    let dist = (target - at).abs();
    let mut step = velocity * if scale > 0.0 { scale } else { 1.0 } * dt;
    if duration >= 0 {
        step = if duration == 0 { dist } else { (dist * dt * 1000.0 / duration as f32 * 3.0).max(0.5) };
    }
    if step >= dist || dist < 0.5 {
        target
    } else if target > at {
        at + step
    } else {
        at - step
    }
}

/// A finger has just let go: where the content comes to rest, when the view snaps or
/// enforces its highlight range.
fn release_flick(cx: &mut Cx, c: &Ctx, id: ItemId) {
    let Some(v) = cx.tree.views.get(&id) else { return };
    let strict = v.props.highlight_range_mode == Range::StrictlyEnforceRange;
    if (v.props.snap_mode == Snap::NoSnap && !strict) || v.rows <= 0 {
        return;
    }
    let Some(f) = cx.tree.flickable(id) else { return };
    let across = v.props.across();
    let extent = if across { f.viewport.w } else { f.viewport.h };
    let per_dp = if c.scale > 0.0 { c.scale } else { 1.0 };
    let (m, friction) = (if across { f.h } else { f.v }, f.friction);
    let vel = m.vel;
    let mut r = if v.props.snap_mode == Snap::SnapOneItem {
        // In a grid the item is a line of cells.
        let fast = 100.0 * per_dp;
        let line = if v.props.grid() && v.cols > 0 { v.cols } else { 1 };
        let from = if v.drag_row >= 0 { v.drag_row } else { v.nearest_row(m.pos, extent) };
        let from = (from / line) * line;
        if vel > fast {
            from + line
        } else if vel < -fast {
            from - line
        } else {
            v.nearest_row(m.pos, extent)
        }
    } else {
        // Where the throw would have come to rest.
        v.nearest_row(m.pos + fling_ahead(vel, per_dp, friction), extent)
    };
    r = r.clamp(0, v.rows - 1);
    if v.props.grid() && v.cols > 0 {
        // the current cell keeps its column
        r = (v.rows - 1).min((r / v.cols) * v.cols + if v.current < 0 { 0 } else { v.current % v.cols });
    }
    let max = (v.content_end() - extent).max(0.0);
    let to = (v.row_start(r) - v.range_begin(extent)).max(0.0).min(max);
    let secs = fling_secs(vel, per_dp, friction);
    let mut want = false;
    if let Some(f) = cx.tree.flickable_mut(id) {
        want = if across { f.h.glide(to, secs) } else { f.v.glide(to, secs) };
    }
    if want {
        cx.tree.want_next_frame();
    }
    if strict {
        view(cx, id).current = r;
    }
}

/// The frame's tick of a view: what is its own, before its Flickable's.
pub(crate) fn tick(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    let Some(v) = cx.tree.views.get_mut(&id) else { return };
    if std::mem::take(&mut v.fire_end) {
        ask(cx, d, id, ViewCall::EndReached);
    }
    let Some(v) = cx.tree.views.get(&id) else { return };
    let Some(f) = cx.tree.flickable(id) else { return };
    let across = v.props.across();
    let m = if across { f.h } else { f.v };
    let extent = if across { f.viewport.w } else { f.viewport.h };
    let was = v.was_dragging;
    if m.dragging && !was {
        let row = v.nearest_row(m.pos, extent);
        view(cx, id).drag_row = row;
    }
    if !m.dragging && was {
        release_flick(cx, c, id);
    }
    view(cx, id).was_dragging = m.dragging;

    // Rows on their way, and copies waiting to go.
    let moving = cx.tree.view_transition_step(id, c.dt);

    // The rows changed, a position was asked for, the current row moved, or a transition is
    // playing, since the content was placed: placed again before the frame is drawn.
    let gliding = cx.tree.flickable(id).is_some_and(|f| if across { f.h.gliding } else { f.v.gliding });
    let visible = cx.tree.get(id).is_some_and(|n| n.visible);
    let sized = cx.tree.flickable(id).is_some_and(|f| f.viewport.w > 0.0 || f.viewport.h > 0.0);
    let v = view(cx, id);
    if visible && sized && (v.stale || v.copies_stale || v.pending_row >= 0 || (v.track && !gliding) || moving || !v.dying.is_empty()) {
        replace_now(cx, d, id, c);
    }

    // The highlight on its way to the current row, and its length on the way to that
    // row's. A step is at most a 30 Hz frame's.
    let dt = c.dt.min(1.0 / 30.0);
    let v = view(cx, id);
    if v.props.highlight.is_some() && v.props.highlight_follows_current_item && v.current >= 0 && v.current < v.rows {
        let target = v.row_start(v.current);
        if v.hl_placed && v.hl_pos != target {
            v.hl_pos = step_towards(v.hl_pos, target, v.props.highlight_move_velocity, v.props.highlight_move_duration, c.scale, dt);
            replace_now(cx, d, id, c);
            cx.tree.want_next_frame();
        }
        let v = view(cx, id);
        let target = v.row_size(v.current);
        if v.hl_size >= 0.0 && v.hl_size != target {
            v.hl_size = step_towards(v.hl_size, target, v.props.highlight_resize_velocity, v.props.highlight_resize_duration, c.scale, dt);
            replace_now(cx, d, id, c);
            cx.tree.want_next_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Kind;
    use crate::values::SizeMode;
    use crate::Container;

    /// A screen with a model of row heights: it makes a rectangle that tall for each row.
    #[derive(Default)]
    struct Screen {
        heights: Vec<f32>,
        /// (copy, row, item), alive or pooled
        copies: Vec<(CopyKey, i32, ItemId)>,
        next: CopyKey,
        made: usize,
        dropped: usize,
        reused: usize,
        sections_of: usize,
    }

    impl Screen {
        fn answer(&mut self, cx: &mut Cx, args: &mut Args) {
            let Args::View(call) = args else { panic!("not a view's question") };
            match &mut **call {
                ViewCall::Count { out_rows } => *out_rows = self.heights.len() as i32,
                ViewCall::Make { row, out } => {
                    let item = rect(cx, self.heights[*row as usize]);
                    self.next += 1;
                    self.made += 1;
                    self.copies.push((self.next, *row, item));
                    *out = Some((self.next, item));
                }
                ViewCall::Drop { copy } | ViewCall::DropSection { copy } => {
                    let at = self.copies.iter().position(|c| c.0 == *copy).expect("a copy alive");
                    let (_, _, item) = self.copies.remove(at);
                    cx.tree.destroy(item);
                    self.dropped += 1;
                }
                ViewCall::Index { copy, row } => self.copies.iter_mut().find(|c| c.0 == *copy).expect("a copy").1 = *row,
                ViewCall::Reused { copy, row } => {
                    self.reused += 1;
                    let c = self.copies.iter_mut().find(|c| c.0 == *copy).expect("a copy");
                    c.1 = *row;
                    cx.tree.n(c.2).h_off = self.heights[*row as usize];
                    cx.tree.relayout(c.2);
                }
                ViewCall::Section { row, out_text } => *out_text = format!("s{}", *row / self.sections_of as i32),
                ViewCall::MakeSection { out, .. } => {
                    let item = rect(cx, 10.0);
                    self.next += 1;
                    self.copies.push((self.next, -1, item));
                    *out = Some((self.next, item));
                }
                _ => {}
            }
        }
    }

    fn rect(cx: &mut Cx, h: f32) -> ItemId {
        let item = cx.tree.create(Kind::Rectangle(Container::default()));
        let n = cx.tree.n(item);
        n.h_mode = SizeMode::Affine;
        n.h_off = h;
        item
    }

    const FIRE: Fire = Fire { owner: 1, index: 0 };

    fn ctx() -> Ctx {
        Ctx { scale: 1.0, dt: 1.0 / 60.0, ..Ctx::default() }
    }

    fn setup(rows: usize, height: f32, props: ViewProps, delegate: ViewDelegate) -> (Cx, Screen, ItemId) {
        let mut cx = Cx::manual();
        let id = cx.tree.create_list_view(props);
        cx.tree.list_view_mut(id).unwrap().delegate = ViewDelegate { fire: Some(FIRE), ..delegate };
        let mut s = Screen { heights: vec![height; rows], sections_of: 5, ..Screen::default() };
        frame(&mut cx, &mut s, id);
        (cx, s, id)
    }

    fn frame(cx: &mut Cx, s: &mut Screen, id: ItemId) {
        let c = ctx();
        Tree::layout_root(cx, id, &c, Rect { x: 0.0, y: 0.0, w: 200.0, h: 300.0 }, &mut |cx, _, a| s.answer(cx, a));
    }

    fn tick_frame(cx: &mut Cx, s: &mut Screen, id: ItemId) {
        let c = ctx();
        crate::item::tick(cx, id, &c, &mut |cx, _, a| s.answer(cx, a));
        frame(cx, s, id);
    }

    fn rows_made(cx: &Cx, id: ItemId) -> Vec<i32> {
        cx.tree.list_view(id).unwrap().live.iter().map(|l| l.row).collect()
    }

    fn props() -> ViewProps {
        ViewProps { cache_buffer: 0.0, ..ViewProps::default() }
    }

    #[test]
    fn only_the_rows_in_view_are_made() {
        let (cx, s, id) = setup(1000, 50.0, props(), ViewDelegate::default());
        assert_eq!(rows_made(&cx, id), (0..6).collect::<Vec<_>>());
        assert_eq!(s.made, 6);
        assert_eq!(cx.tree.flickable(id).unwrap().content_size().h, 50_000.0);
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!(cx.tree.frame(v.item_at_index(2).unwrap()), Rect { x: 0.0, y: 100.0, w: 200.0, h: 50.0 });
        assert_eq!(cx.tree.list_index_at(id, 10.0, 120.0), 2);
    }

    #[test]
    fn scrolled_the_window_follows_and_a_pool_is_reused() {
        let delegate = ViewDelegate { pools: true, ..ViewDelegate::default() };
        let (mut cx, mut s, id) = setup(100, 50.0, ViewProps { reuse_items: true, ..props() }, delegate);
        cx.tree.set_content_y(id, 1000.0);
        tick_frame(&mut cx, &mut s, id);
        assert_eq!(rows_made(&cx, id), (20..26).collect::<Vec<_>>());
        assert_eq!((s.made, s.reused, s.dropped), (6, 6, 0));
    }

    #[test]
    fn positioned_at_a_far_row() {
        let (mut cx, mut s, id) = setup(100, 50.0, props(), ViewDelegate::default());
        cx.tree.list_position_view_at_end(id);
        tick_frame(&mut cx, &mut s, id);
        assert_eq!(rows_made(&cx, id), (94..100).collect::<Vec<_>>());
        assert_eq!(cx.tree.flickable(id).unwrap().content_y(), 4700.0);
    }

    #[test]
    fn model_ops_move_the_copies_with_their_rows() {
        let (mut cx, mut s, id) = setup(20, 50.0, props(), ViewDelegate::default());
        cx.tree.list_set_current_index(id, 3);
        tick_frame(&mut cx, &mut s, id);
        let third = cx.tree.list_view(id).unwrap().copy_at(3).unwrap();
        s.heights.insert(0, 50.0);
        model_ops(&mut cx, &mut |cx, _, a| s.answer(cx, a), id, &[ModelOp::insert(0, 0)], 21);
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!((v.current_index(), v.copy_at(4)), (4, Some(third)));
        s.heights.drain(0..3);
        model_ops(&mut cx, &mut |cx, _, a| s.answer(cx, a), id, &[ModelOp::remove(0, 2)], 18);
        frame(&mut cx, &mut s, id);
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!((v.current_index(), v.copy_at(1), v.count()), (1, Some(third), 18));
        assert!(s.copies.iter().all(|c| v.copy_at(c.1) == Some(c.0)));
        model_ops(&mut cx, &mut |cx, _, a| s.answer(cx, a), id, &[ModelOp::mv(1, 1, 3)], 18);
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!((v.current_index(), v.copy_at(3)), (3, Some(third)));
    }

    /// Review 2026-12-11 B1 (DIL's ViewRuntime::rows_added_out_of_view_are_not_added_later).
    #[test]
    fn rows_added_out_of_view_are_not_added_later() {
        let delegate = ViewDelegate { added: true, ..ViewDelegate::default() };
        let (mut cx, mut s, id) = setup(100, 50.0, props(), delegate);
        // five rows appended, far under the window
        s.heights.extend([50.0; 5]);
        model_ops(&mut cx, &mut |cx, _, a| s.answer(cx, a), id, &[ModelOp::insert(100, 104)], 105);
        tick_frame(&mut cx, &mut s, id);
        let v = cx.tree.list_view(id).unwrap();
        assert!(v.added_rows.is_empty() && v.to_announce.is_empty(), "nothing in view was added, and nothing waits to be");
        // scrolled to them: rows like any other
        cx.tree.list_position_view_at_end(id);
        tick_frame(&mut cx, &mut s, id);
        let v = cx.tree.list_view(id).unwrap();
        assert!(v.copy_at(104).is_some() && v.to_announce.is_empty());
        // one inserted in view is announced
        s.heights.insert(103, 50.0);
        model_ops(&mut cx, &mut |cx, _, a| s.answer(cx, a), id, &[ModelOp::insert(103, 103)], 106);
        replace_now(&mut cx, &mut |cx, _, a| s.answer(cx, a), id, &ctx());
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!((v.to_announce.len(), v.added_rows.len()), (1, 0));
    }

    #[test]
    fn rows_not_measured_count_as_the_average() {
        let (mut cx, mut s, id) = setup(100, 50.0, props(), ViewDelegate::default());
        // the rows further on are twice as tall: not known until they are seen
        for h in &mut s.heights[50..] {
            *h = 100.0;
        }
        assert_eq!(cx.tree.list_view(id).unwrap().row_start(60), 3000.0);
        cx.tree.list_position_view_at_index(id, 60, Position::Beginning);
        tick_frame(&mut cx, &mut s, id);
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!(v.row_size(60), 100.0);
        let at = cx.tree.frame(v.item_at_index(60).unwrap()).y;
        assert!(at.abs() <= 1.0, "row 60 is at the top: {at}");
    }

    #[test]
    fn a_label_before_each_section() {
        let delegate = ViewDelegate { sections: true, ..ViewDelegate::default() };
        let (cx, _s, id) = setup(100, 50.0, props(), delegate);
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!(v.heads.iter().map(|h| h.row).collect::<Vec<_>>(), vec![0, 5]);
        assert_eq!(v.row_size(0), 60.0);
        assert_eq!(cx.tree.frame(v.item_at_index(0).unwrap()).y, 10.0);
    }

    #[test]
    fn header_footer_and_highlight() {
        let mut cx = Cx::manual();
        let (header, footer, hl) = (rect(&mut cx, 20.0), rect(&mut cx, 30.0), rect(&mut cx, 1.0));
        let id = cx.tree.create_list_view(ViewProps { header: Some(header), footer: Some(footer), highlight: Some(hl), ..props() });
        cx.tree.list_view_mut(id).unwrap().delegate.fire = Some(FIRE);
        let mut s = Screen { heights: vec![50.0; 3], ..Screen::default() };
        frame(&mut cx, &mut s, id);
        assert_eq!(cx.tree.flickable(id).unwrap().content_size().h, 200.0);
        assert_eq!(cx.tree.frame(header).y, 0.0);
        assert_eq!(cx.tree.frame(footer).y, 170.0);
        assert_eq!((cx.tree.frame(hl).y, cx.tree.frame(hl).h), (20.0, 50.0));
        assert!(cx.tree.list_key_press(id, keys::Key_Down));
        for _ in 0..60 {
            tick_frame(&mut cx, &mut s, id);
        }
        assert_eq!(cx.tree.frame(hl).y, 70.0);
    }

    #[test]
    fn a_grid_of_cells() {
        let shape = Shape::Grid { cell_width: 100.0, cell_height: 50.0, flow: GridFlow::LeftToRight };
        let (cx, _s, id) = setup(100, 50.0, ViewProps { shape, ..props() }, ViewDelegate::default());
        assert_eq!(rows_made(&cx, id), (0..12).collect::<Vec<_>>());
        let v = cx.tree.list_view(id).unwrap();
        assert_eq!(v.columns(), 2);
        let f = cx.tree.frame(v.item_at_index(3).unwrap());
        assert_eq!((f.x, f.y), (100.0, 50.0));
    }
}
