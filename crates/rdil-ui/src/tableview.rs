//! TableView, and the header views that follow one (dil_table.h, dil_table.cpp).
//!
//! TableView: a Flickable of cells, a copy of the delegate for each cell in view,
//! placed in columns and rows. A column is as wide as its columnWidthProvider says, or
//! setColumnWidth set, or -- neither -- the widest implicit width of its cells loaded when
//! the column first came into view; a row likewise, by height. Those sizes stay until
//! forceLayout(), so scrolling never makes a column jump. Cells leaving the view go to a
//! pool and come back for the next ones: reuseItems true.
//!
//! A view with a syncView takes that view's column widths and horizontal position
//! (syncDirection Dil.Horizontal), its row heights and vertical position (Dil.Vertical), or
//! both; moving either moves both. HorizontalHeaderView and VerticalHeaderView are
//! TableViews with one row, or one column, synchronised to the table they head.
//!
//! As a ListView (listview.rs), it is a Flickable item with a [`TableView`] beside it in
//! the tree, and asks its screen through a [`Fire`] with [`Args::Table`]. What changes the
//! selection, the current cell or the edit takes the `Cx` and the dispatcher, since the
//! screen is told at once.
//!
//! A TreeView is a table too, over the rows treeproxy.rs keeps: it asks its screen about
//! a row's node (depth, children, open, close) through the same token.
//!
//! Everything in px.

use crate::Cx;
use crate::focus::KeyEvent;
use crate::input::{Args, Dispatch, Fire, Handler, HandlerId, HandlerKind, Hook, What, drag_threshold, grab_exclusive};
use crate::item::{ItemId, Tree};
use crate::model::{ModelOp, ModelOpKind};
use crate::values::{Constraints, Ctx, Rect, Size, Vec2};
use rdil_core::keys;
use std::cell::RefCell;

/// However many cells a placement works out, it makes no more than this many rows or
/// columns of them.
const MAX_SPAN: i32 = 512;
/// What an axis counts a size it has never measured as, in dp, before it has measured any.
const FALLBACK: f32 = 50.0;
/// A selection's end that is the whole row or the whole column.
const ALL: i32 = i32::MAX;
/// How near an edge a header's press has to be to take it, in dp.
const EDGE_SLOP: f32 = 6.0;

pub type CopyKey = crate::listview::CopyKey;

/// What a table asks, and tells, its screen. Fields named `out_*` are answers.
#[derive(Clone, Debug, PartialEq)]
pub enum TableCall {
    Count { out_rows: i32, out_columns: i32 },
    /// A copy for a cell, computed once, so it can be measured; its item not in any
    /// container.
    Make { row: i32, column: i32, out: Option<(CopyKey, ItemId)> },
    Drop { copy: CopyKey },
    /// A copy now shows another cell; a copy whose row changed.
    Index { copy: CopyKey, row: i32, column: i32 },
    Changed { copy: CopyKey, fields: u64 },
    Pooled { copy: CopyKey },
    Reused { copy: CopyKey, row: i32, column: i32 },
    /// columnWidthProvider and rowHeightProvider, in px: < 0 lets the cells' implicit sizes
    /// decide, 0 hides the column or row.
    ColumnWidth { column: i32, out_px: f32 },
    RowHeight { row: i32, out_px: f32 },
    /// The edit delegate of a cell being edited: asked to take focus (`take`) or whether
    /// it has it. 1 it has focus, 0 it has not, -1 the copy has no editor.
    EditorFocus { copy: CopyKey, take: bool, out: i32 },
    /// TableView.onCommit of that editor.
    EditorCommit { copy: CopyKey },
    CurrentChanged { row: i32, column: i32, was_row: i32, was_column: i32 },
    SelectionChanged,
    EditStarted { row: i32, column: i32 },
    EditFinished { row: i32, column: i32, committed: bool },
    /// Tapped twice, or Return with it current, and no edit began from it.
    Activated { row: i32, column: i32 },
    /// Every tap on a cell, after it was selected.
    CellTapped { row: i32, column: i32, was_selected: bool },
    /// A DelegateModel's persistedItems: whether the row's cells are kept when they leave.
    Persisted { row: i32, out_kept: bool },
    // A TreeView's, of the rows it shows a tree through (DIL's TreeHooks): what Left and
    // Right ask, and the node whose children are the top level.
    Depth { row: i32, out: i32 },
    HasChildren { row: i32, out: bool },
    Expanded { row: i32, out: bool },
    Open { row: i32 },
    Close { row: i32 },
    SetRoot { path: Vec<i32> },
}

/// Whom to ask, and which of the optional things are answered.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableDelegate {
    pub fire: Option<Fire>,
    pub pools: bool,
    pub column_width: bool,
    pub row_height: bool,
    /// the delegate names an editDelegate
    pub editor: bool,
    pub current_changed: bool,
    pub selection_changed: bool,
    pub edit_started: bool,
    pub edit_finished: bool,
    /// with no listener the Return keys are left alone
    pub activated: bool,
    pub cell_tapped: bool,
    /// a DelegateModel's: asked which rows' cells are kept
    pub persisted: bool,
    /// a TreeView's: the tree questions are answered
    pub tree: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionBehavior {
    Disabled,
    #[default]
    Cells,
    Rows,
    Columns,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    Single,
    Contiguous,
    #[default]
    Extended,
}

/// How a selection is changed: replaced by the cell, the cell toggled, or the range from
/// the anchor replaced by / added to the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Select {
    #[default]
    Replace,
    Toggle,
    Extend,
    ExtendAdd,
}

// What generated code turns numbers into.
impl SelectionBehavior {
    pub fn of(v: i32) -> SelectionBehavior {
        match v {
            0 => SelectionBehavior::Disabled,
            2 => SelectionBehavior::Rows,
            3 => SelectionBehavior::Columns,
            _ => SelectionBehavior::Cells,
        }
    }
}
impl SelectionMode {
    pub fn of(v: i32) -> SelectionMode {
        match v {
            0 => SelectionMode::Single,
            1 => SelectionMode::Contiguous,
            _ => SelectionMode::Extended,
        }
    }
}

/// editTriggers, as flags.
pub const SINGLE_TAPPED: i32 = 1;
pub const DOUBLE_TAPPED: i32 = 2;
pub const SELECTED_TAPPED: i32 = 4;
pub const EDIT_KEY_PRESSED: i32 = 8;
pub const ANY_KEY_PRESSED: i32 = 16;

/// TableView.PositionMode, as flags.
pub const ALIGN_LEFT: i32 = 0x1;
pub const ALIGN_RIGHT: i32 = 0x2;
pub const ALIGN_HCENTER: i32 = 0x4;
pub const ALIGN_TOP: i32 = 0x20;
pub const ALIGN_BOTTOM: i32 = 0x40;
pub const ALIGN_VCENTER: i32 = 0x80;
pub const ALIGN_CENTER: i32 = 0x84;
pub const VISIBLE: i32 = 0x1000;
pub const CONTAIN: i32 = 0x2000;

/// The settings generated bindings write.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableProps {
    pub column_spacing: f32,
    pub row_spacing: f32,
    pub reuse_items: bool,
    pub sync_view: Option<ItemId>,
    /// Dil.Horizontal (1), Dil.Vertical (2), or both
    pub sync_direction: i32,
    pub selection_behavior: SelectionBehavior,
    pub selection_mode: SelectionMode,
    pub edit_triggers: i32,
    /// a header's: dragging an edge resizes what it heads
    pub resizable_columns: bool,
    pub resizable_rows: bool,
}

impl Default for TableProps {
    fn default() -> TableProps {
        TableProps { column_spacing: 0.0, row_spacing: 0.0, reuse_items: true, sync_view: None, sync_direction: 3, selection_behavior: SelectionBehavior::Cells, selection_mode: SelectionMode::Extended, edit_triggers: DOUBLE_TAPPED | EDIT_KEY_PRESSED, resizable_columns: false, resizable_rows: false }
    }
}

/// Which view it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Table,
    /// along the top of a table, one cell per column
    HorizontalHeader,
    /// down its side, one per row
    VerticalHeader,
}

/// One axis: columns across, or rows down.
#[derive(Clone, Debug)]
struct Axis {
    /// resolved px; < 0 not yet
    size: Vec<f32>,
    /// set by setColumnWidth / setRowHeight; < 0 none
    fixed: Vec<f32>,
    /// the largest implicit size measured; < 0 none
    implicit: Vec<f32>,
    /// n + 1 entries
    start: Vec<f32>,
    known_sum: f64,
    known_n: i32,
    /// px per dp, for the size of what was never measured
    fallback_scale: f32,
    // `start` holds what rebuild() last made of these
    dirty: bool,
    built_spacing: f32,
    built_est: f32,
}

impl Default for Axis {
    fn default() -> Axis {
        Axis { size: Vec::new(), fixed: Vec::new(), implicit: Vec::new(), start: vec![0.0], known_sum: 0.0, known_n: 0, fallback_scale: 1.0, dirty: true, built_spacing: -1.0, built_est: -1.0 }
    }
}

impl Axis {
    fn resize(&mut self, n: i32) {
        self.dirty = true;
        let n = n.max(0) as usize;
        while self.size.len() > n {
            self.set(self.size.len() as i32 - 1, -1.0);
            self.size.pop();
        }
        self.size.resize(n, -1.0);
        self.fixed.resize(n, -1.0);
        self.implicit.resize(n, -1.0);
        self.start.resize(n + 1, 0.0);
    }

    fn insert(&mut self, at: i32, k: i32) {
        self.dirty = true;
        let at = at as usize;
        for v in [&mut self.size, &mut self.fixed, &mut self.implicit] {
            v.splice(at..at, std::iter::repeat_n(-1.0, k as usize));
        }
        self.start.resize(self.size.len() + 1, 0.0);
    }

    fn erase(&mut self, first: i32, last: i32) {
        self.dirty = true;
        for i in first..=last {
            self.set(i, -1.0);
        }
        for v in [&mut self.size, &mut self.fixed, &mut self.implicit] {
            v.drain(first as usize..=last as usize);
        }
        self.start.resize(self.size.len() + 1, 0.0);
    }

    fn estimate(&self) -> f32 {
        if self.known_n > 0 { (self.known_sum / self.known_n as f64) as f32 } else { FALLBACK * self.fallback_scale }
    }

    fn of(&self, i: i32) -> f32 {
        let s = self.size[i as usize];
        if s >= 0.0 { s } else { self.estimate() }
    }

    fn set(&mut self, i: i32, px: f32) {
        let s = &mut self.size[i as usize];
        if *s != px {
            self.dirty = true;
        }
        if *s >= 0.0 {
            self.known_sum -= *s as f64;
            self.known_n -= 1;
        }
        *s = px;
        if px >= 0.0 {
            self.known_sum += px as f64;
            self.known_n += 1;
        }
    }

    /// Every size, and what the cells said of it, to be worked out again.
    fn forget(&mut self) {
        for i in 0..self.size.len() {
            self.set(i as i32, -1.0);
        }
        self.implicit.fill(-1.0);
    }

    fn rebuild(&mut self, spacing: f32) {
        let n = self.size.len();
        let est = self.estimate();
        if !self.dirty && spacing == self.built_spacing && est == self.built_est && self.start.len() == n + 1 {
            return;
        }
        self.dirty = false;
        self.built_spacing = spacing;
        self.built_est = est;
        self.start.resize(n + 1, 0.0);
        let mut at = 0.0;
        for i in 0..n {
            self.start[i] = at;
            let s = if self.size[i] >= 0.0 { self.size[i] } else { est };
            if s > 0.0 {
                at += s + spacing;
            }
        }
        self.start[n] = if n > 0 { (at - spacing).max(0.0) } else { 0.0 };
    }

    /// the whole length
    fn end(&self) -> f32 {
        self.start[self.size.len()]
    }

    /// the entry a position falls in
    fn at(&self, pos: f32) -> i32 {
        let n = self.size.len();
        if n == 0 {
            return 0;
        }
        (self.start[..n].partition_point(|&s| s <= pos) as i32 - 1).clamp(0, n as i32 - 1)
    }

    /// the last entry starting before `end`
    fn before(&self, end: f32) -> i32 {
        let n = self.size.len();
        if n == 0 {
            return -1;
        }
        (self.start[..n].partition_point(|&s| s < end) as i32 - 1).clamp(0, n as i32 - 1)
    }
}

#[derive(Clone, Copy, Debug)]
struct Live {
    row: i32,
    column: i32,
    copy: CopyKey,
    item: ItemId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SelOp {
    // inclusive; ALL ends are the whole row or column
    r0: i32,
    r1: i32,
    c0: i32,
    c1: i32,
    add: bool,
}

impl SelOp {
    fn has(&self, row: i32, column: i32) -> bool {
        row >= self.r0 && row <= self.r1 && column >= self.c0 && column <= self.c1
    }
}

/// What a cached answer about the selection was worked out from.
type SelKey = (u32, usize, i32, i32);

/// The rows selected as sorted runs, and whether they answer for every cell.
type SelRuns = (SelKey, bool, Vec<(i32, i32)>);

#[derive(Clone, Debug, Default)]
struct SelCache {
    runs: Option<SelRuns>,
    count: Option<(SelKey, i32)>,
}

/// What the cells were last placed against, for touch_up().
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    vp: Rect,
    layout_gen: u32,
    rows: i32,
    columns: i32,
    column_spacing: f32,
    row_spacing: f32,
    mirror: bool,
    inherit: bool,
}

/// A table's state beside its Flickable.
#[derive(Clone, Debug)]
pub struct TableView {
    pub props: TableProps,
    pub delegate: TableDelegate,
    rows: i32,
    columns: i32,
    live: Vec<Live>,
    pool: Vec<(CopyKey, ItemId)>,
    cols_: Axis,
    rows_: Axis,
    counted: bool,
    stale: bool,
    remeasure: bool,
    /// the display scale the sizes are in the pixels of
    sizes_scale: f32,
    copies_stale: bool,
    placed: Option<Placed>,
    pending_row: i32,
    pending_column: i32,
    pending_mode: i32,
    layout_serial: u32,
    seen_sync: u32,
    /// a TreeView's rootPath: child indexes from the top; empty is the whole tree
    root_path: Vec<i32>,
    sel: Vec<SelOp>,
    cache: RefCell<SelCache>,
    alternating_rows: bool,
    cur_r: i32,
    cur_c: i32,
    /// where a Shift-extend starts from
    anc_r: i32,
    anc_c: i32,
    sel_rev: u32,
    model_serial: u32,
    /// select_rows_after_model() waits for the notices
    after: Option<(Vec<(i32, i32)>, i32)>,
    edit_r: i32,
    edit_c: i32,
    edit_focus_tries: i32,
    edit_had_focus: bool,
}

impl TableView {
    pub fn new(props: TableProps) -> TableView {
        TableView {
            props,
            delegate: TableDelegate::default(),
            rows: 0,
            columns: 0,
            live: Vec::new(),
            pool: Vec::new(),
            cols_: Axis::default(),
            rows_: Axis::default(),
            counted: false,
            stale: true,
            remeasure: false,
            sizes_scale: 0.0,
            copies_stale: false,
            placed: None,
            pending_row: -1,
            pending_column: -1,
            pending_mode: 0,
            layout_serial: 0,
            seen_sync: u32::MAX,
            root_path: Vec::new(),
            sel: Vec::new(),
            cache: RefCell::new(SelCache::default()),
            alternating_rows: false,
            cur_r: -1,
            cur_c: -1,
            anc_r: -1,
            anc_c: -1,
            sel_rev: 0,
            model_serial: 0,
            after: None,
            edit_r: -1,
            edit_c: -1,
            edit_focus_tries: 0,
            edit_had_focus: false,
        }
    }

    // ---- what it reports ----

    pub fn rows(&self) -> i32 {
        self.rows
    }
    pub fn columns(&self) -> i32 {
        self.columns
    }
    /// Different whenever sizes or the cells in view changed.
    pub fn layout_serial(&self) -> u32 {
        self.layout_serial
    }
    pub fn model_serial(&self) -> u32 {
        self.model_serial
    }
    /// Different whenever the current cell, the selection or the cell being edited changes.
    pub fn selection_revision(&self) -> i32 {
        self.sel_rev as i32
    }
    pub fn current_row(&self) -> i32 {
        self.cur_r
    }
    pub fn current_column(&self) -> i32 {
        self.cur_c
    }
    pub fn is_current(&self, row: i32, column: i32) -> bool {
        row == self.cur_r && column == self.cur_c
    }
    pub fn editing_row(&self) -> i32 {
        self.edit_r
    }
    pub fn editing_column(&self) -> i32 {
        self.edit_c
    }
    pub fn is_editing(&self, row: i32, column: i32) -> bool {
        row == self.edit_r && column == self.edit_c
    }
    pub fn root_path(&self) -> &[i32] {
        &self.root_path
    }
    pub fn alternating_rows(&self) -> bool {
        self.alternating_rows
    }
    pub fn live_count(&self) -> i32 {
        self.live.len() as i32
    }
    pub fn pooled_count(&self) -> i32 {
        self.pool.len() as i32
    }
    pub(crate) fn pools(&self, copy: CopyKey) -> bool {
        self.pool.iter().any(|p| p.0 == copy)
    }

    // ---- sizes, in px ----

    fn size_of(a: &Axis, i: i32) -> f32 {
        a.size.get(i as usize).copied().filter(|&s| s >= 0.0).unwrap_or(-1.0)
    }
    /// as laid out; -1 while it has not been
    pub fn column_width(&self, column: i32) -> f32 {
        Self::size_of(&self.cols_, column)
    }
    pub fn row_height(&self, row: i32) -> f32 {
        Self::size_of(&self.rows_, row)
    }
    pub fn explicit_column_width(&self, column: i32) -> f32 {
        self.cols_.fixed.get(column as usize).copied().unwrap_or(-1.0)
    }
    pub fn explicit_row_height(&self, row: i32) -> f32 {
        self.rows_.fixed.get(row as usize).copied().unwrap_or(-1.0)
    }
    pub fn implicit_column_width(&self, column: i32) -> f32 {
        self.cols_.implicit.get(column as usize).copied().unwrap_or(-1.0)
    }
    pub fn implicit_row_height(&self, row: i32) -> f32 {
        self.rows_.implicit.get(row as usize).copied().unwrap_or(-1.0)
    }
    pub fn is_column_loaded(&self, column: i32) -> bool {
        self.live.iter().any(|l| l.column == column)
    }
    pub fn is_row_loaded(&self, row: i32) -> bool {
        self.live.iter().any(|l| l.row == row)
    }

    // ---- cells ----

    fn live_index(&self, row: i32, column: i32) -> Option<usize> {
        self.live.binary_search_by_key(&(row, column), |l| (l.row, l.column)).ok()
    }
    pub fn copy_at(&self, row: i32, column: i32) -> Option<CopyKey> {
        self.live_index(row, column).map(|i| self.live[i].copy)
    }
    pub fn item_at_cell(&self, column: i32, row: i32) -> Option<ItemId> {
        self.live_index(row, column).map(|i| self.live[i].item)
    }

    // ---- the selection ----

    fn is_selected_slow(&self, row: i32, column: i32) -> bool {
        // The last range to say anything about the cell has the say.
        self.sel.iter().rev().find(|o| o.has(row, column)).is_some_and(|o| o.add)
    }

    fn sel_key(&self) -> SelKey {
        (self.sel_rev, self.sel.len(), self.rows, self.columns)
    }

    /// The runs of whole selected rows, worked out again if the selection changed since.
    /// True when they answer for every cell: every range takes whole rows.
    fn runs_fresh(&self) -> bool {
        let key = self.sel_key();
        if let Some((k, whole, _)) = &self.cache.borrow().runs
            && *k == key
        {
            return *whole;
        }
        let mut cuts = Vec::with_capacity(self.sel.len() * 2);
        let mut whole = true;
        for o in &self.sel {
            let (a, b) = (o.r0.max(0), o.r1.min(self.rows - 1));
            if a > b || o.c0.max(0) > o.c1.min(self.columns - 1) {
                continue;
            }
            if o.c0 > 0 || o.c1 < self.columns - 1 {
                whole = false;
                break;
            }
            cuts.push(a);
            cuts.push(b + 1);
        }
        let mut runs: Vec<(i32, i32)> = Vec::new();
        if whole {
            cuts.sort_unstable();
            cuts.dedup();
            // Between two cuts every row is selected alike: one of each stretch is asked.
            for w in cuts.windows(2) {
                if self.is_selected_slow(w[0], 0) {
                    push_run(&mut runs, w[0], w[1] - 1);
                }
            }
        }
        self.cache.borrow_mut().runs = Some((key, whole, runs));
        whole
    }

    fn runs(&self) -> Vec<(i32, i32)> {
        self.cache.borrow().runs.as_ref().map_or_else(Vec::new, |r| r.2.clone())
    }

    pub fn is_selected(&self, row: i32, column: i32) -> bool {
        if row < 0 || row >= self.rows || column < 0 || column >= self.columns {
            return false;
        }
        // A few ranges are quicker asked one by one.
        if self.sel.len() <= 8 || !self.runs_fresh() {
            return self.is_selected_slow(row, column);
        }
        let cache = self.cache.borrow();
        let Some((_, _, runs)) = &cache.runs else { return false };
        let i = runs.partition_point(|r| r.0 <= row);
        i > 0 && row <= runs[i - 1].1
    }

    /// Whether every cell of a row (or a column) is selected: one cell asked per stretch
    /// between the ranges' ends.
    fn line_selected(&self, column: bool, line: i32) -> bool {
        let n = if column { self.rows } else { self.columns };
        if n <= 0 || self.sel.is_empty() {
            return false;
        }
        let mut cuts = vec![0];
        for o in &self.sel {
            let (lo, hi) = if column { (o.c0, o.c1) } else { (o.r0, o.r1) };
            if line < lo || line > hi {
                continue;
            }
            let (a, b) = if column { (o.r0, o.r1) } else { (o.c0, o.c1) };
            let (a, b) = (a.max(0), b.min(n - 1));
            if a > b {
                continue;
            }
            cuts.push(a);
            cuts.push(b + 1);
        }
        cuts.sort_unstable();
        cuts.dedup();
        cuts.into_iter().take_while(|&a| a < n).all(|a| if column { self.is_selected(a, line) } else { self.is_selected(line, a) })
    }

    pub fn is_row_selected(&self, row: i32) -> bool {
        row >= 0 && row < self.rows && self.columns > 0 && self.line_selected(false, row)
    }
    pub fn is_column_selected(&self, column: i32) -> bool {
        column >= 0 && column < self.columns && self.rows > 0 && self.line_selected(true, column)
    }
    pub fn has_selection(&self) -> bool {
        self.selection_count() > 0
    }

    pub fn selection_count(&self) -> i32 {
        // A polled binding: kept until the selection or the table's size moves.
        let key = self.sel_key();
        if let Some((k, n)) = self.cache.borrow().count
            && k == key
        {
            return n;
        }
        let n = self.count_selected();
        self.cache.borrow_mut().count = Some((key, n));
        n
    }

    fn count_selected(&self) -> i32 {
        if self.sel.is_empty() || self.rows <= 0 || self.columns <= 0 {
            return 0;
        }
        if self.runs_fresh() {
            let k: i64 = self.runs().iter().map(|r| (r.1 - r.0 + 1) as i64).sum();
            return (k * self.columns as i64).min(i32::MAX as i64) as i32;
        }
        // The ops in order, kept as disjoint selected rectangles: an add cuts itself out
        // of what is there and then lands whole, a remove only cuts.
        let mut rects: Vec<SelOp> = Vec::new();
        let mut next = Vec::new();
        for o in &self.sel {
            let op = SelOp { r0: o.r0.max(0), r1: o.r1.min(self.rows - 1), c0: o.c0.max(0), c1: o.c1.min(self.columns - 1), add: o.add };
            if op.r0 > op.r1 || op.c0 > op.c1 {
                continue;
            }
            next.clear();
            for &x in &rects {
                if x.r0 > op.r1 || x.r1 < op.r0 || x.c0 > op.c1 || x.c1 < op.c0 {
                    next.push(x);
                    continue;
                }
                if x.r0 < op.r0 {
                    next.push(SelOp { r1: op.r0 - 1, ..x });
                }
                if x.r1 > op.r1 {
                    next.push(SelOp { r0: op.r1 + 1, ..x });
                }
                let (r0, r1) = (x.r0.max(op.r0), x.r1.min(op.r1));
                if x.c0 < op.c0 {
                    next.push(SelOp { r0, r1, c1: op.c0 - 1, ..x });
                }
                if x.c1 > op.c1 {
                    next.push(SelOp { r0, r1, c0: op.c1 + 1, ..x });
                }
            }
            std::mem::swap(&mut rects, &mut next);
            if o.add {
                rects.push(op);
            }
        }
        let n: i64 = rects.iter().map(|x| (x.r1 - x.r0 + 1) as i64 * (x.c1 - x.c0 + 1) as i64).sum();
        n.min(i32::MAX as i64) as i32
    }

    /// The rows wholly selected, as runs [first, last] in order.
    pub fn selected_row_ranges(&self) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        if self.rows <= 0 || self.columns <= 0 || self.sel.is_empty() {
            return out;
        }
        if self.runs_fresh() {
            return self.runs();
        }
        let mut cuts = Vec::with_capacity(self.sel.len() * 2);
        let mut whole = true;
        for o in &self.sel {
            let (a, b) = (o.r0.max(0), o.r1.min(self.rows - 1));
            if a > b {
                continue;
            }
            cuts.push(a);
            cuts.push(b + 1);
            whole = whole && o.c0 <= 0 && o.c1 >= self.columns - 1;
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let selected = if whole { self.is_selected(w[0], 0) } else { self.is_row_selected(w[0]) };
            if selected {
                push_run(&mut out, w[0], w[1] - 1);
            }
        }
        out
    }

    /// What a cell stands for, by what is selected: itself, its row, or its column.
    fn sel_ranges_for(&self, row: i32, column: i32) -> SelOp {
        let (r0, r1, c0, c1) = match self.props.selection_behavior {
            SelectionBehavior::Rows => (row, row, 0, ALL),
            SelectionBehavior::Columns => (0, ALL, column, column),
            _ => (row, row, column, column),
        };
        SelOp { r0, r1, c0, c1, add: true }
    }

    /// The cell under a point, px from the view's top-left, scrolled by (`h`, `v`).
    fn cell_under(&self, px: f32, py: f32, h: f32, v: f32) -> Option<(i32, i32)> {
        if self.rows <= 0 || self.columns <= 0 {
            return None;
        }
        let (cx, cy) = (px + h, py + v);
        if cx < 0.0 || cy < 0.0 || cx >= self.cols_.end() || cy >= self.rows_.end() {
            return None;
        }
        let (c, r) = (self.cols_.at(cx), self.rows_.at(cy));
        // In the spacing after a cell is in no cell.
        if cx >= self.cols_.start[c as usize] + self.cols_.of(c) || cy >= self.rows_.start[r as usize] + self.rows_.of(r) {
            return None;
        }
        Some((c, r))
    }

    fn editable(&self, row: i32, column: i32) -> bool {
        row >= 0 && row < self.rows && column >= 0 && column < self.columns && self.delegate.editor
    }

    pub(crate) fn placement_stale(&self) -> bool {
        self.stale || self.copies_stale
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending_row >= 0 || self.pending_column >= 0
    }
}

fn push_run(runs: &mut Vec<(i32, i32)>, a: i32, b: i32) {
    match runs.last_mut() {
        Some(last) if last.1 + 1 == a => last.1 = b,
        _ => runs.push((a, b)),
    }
}

// ---- the tree's side ----

/// The state of a table's own pointer handlers.
#[derive(Clone, Copy, Debug)]
pub enum TableHand {
    /// A press that lifts without having travelled: the cell under it is selected, and
    /// edited if editTriggers says so. It takes nothing, so a delegate's own MouseArea
    /// wins the tap and a flick still scrolls.
    Tap { point: i32, last_time: f64, last: Vec2 },
    /// A header's edge, dragged: the column (or row) before it is resized.
    Edge { horizontal: bool, point: i32, index: i32, start: f32, from: f32 },
}

impl Tree {
    /// A TableView, or one of the header views.
    pub fn create_table_view(&mut self, kind: TableKind) -> ItemId {
        let id = self.create_flickable(crate::flick::Flickable::default());
        let mut props = TableProps::default();
        let mut h = Handler::tap(crate::tap::TapHandler::default());
        crate::input::making::<TableHand>();
        match kind {
            TableKind::Table => {
                h.what = What::Table(TableHand::Tap { point: -1, last_time: -1.0e9, last: Vec2::default() });
            }
            TableKind::HorizontalHeader | TableKind::VerticalHeader => {
                let horizontal = kind == TableKind::HorizontalHeader;
                props.sync_direction = if horizontal { 1 } else { 2 };
                h.what = What::Table(TableHand::Edge { horizontal, point: -1, index: -1, start: 0.0, from: 0.0 });
                (h.kind, h.item_like) = (HandlerKind::Drag, true);
                // The header scrolls too; this one keeps what it grabbed.
                h.grab_permissions = crate::input::CAN_TAKE_OVER_FROM_ANYTHING;
            }
        }
        self.attach_handler(id, h);
        self.tables.insert(id, TableView::new(props));
        id
    }

    pub fn table_view(&self, id: ItemId) -> Option<&TableView> {
        self.tables.get(&id)
    }

    /// The table, to write its `props` and `delegate`.
    pub fn table_view_mut(&mut self, id: ItemId) -> Option<&mut TableView> {
        self.tables.get_mut(&id)
    }

    /// setColumnWidth (`column` true) or setRowHeight; < 0 takes it back.
    pub fn table_set_size(&mut self, id: ItemId, column: bool, i: i32, px: f32) {
        let Some(t) = self.tables.get_mut(&id) else { return };
        let a = if column { &mut t.cols_ } else { &mut t.rows_ };
        if i < 0 || i as usize >= a.size.len() {
            return;
        }
        a.fixed[i as usize] = if px < 0.0 { -1.0 } else { px };
        a.set(i, -1.0);
        t.stale = true;
        self.want_next_frame();
    }

    /// clearColumnWidths() / clearRowHeights().
    pub fn table_clear_sizes(&mut self, id: ItemId, column: bool) {
        let n = self.tables.get(&id).map_or(0, |t| if column { t.columns } else { t.rows });
        for i in 0..n {
            self.table_set_size(id, column, i, -1.0);
        }
    }

    /// Asks the providers again and measures the cells in view again.
    pub fn table_force_layout(&mut self, id: ItemId) {
        let Some(t) = self.tables.get_mut(&id) else { return };
        t.cols_.forget();
        t.rows_.forget();
        t.remeasure = true;
        t.stale = true;
        t.layout_serial += 1;
        // none of the cells keeps what it measured to
        let kids = self.get(id).map_or_else(Vec::new, |n| n.kids().to_vec());
        for k in kids {
            self.relayout(k);
        }
        self.request_layout();
    }

    /// A cell's own content changed: the cells are placed again in the next tick.
    pub fn table_copies_changed(&mut self, id: ItemId) {
        if let Some(t) = self.tables.get_mut(&id) {
            t.copies_stale = true;
            self.want_next_frame();
        }
    }

    pub fn table_position_view_at_cell(&mut self, id: ItemId, column: i32, row: i32, mode: i32) {
        if let Some(t) = self.tables.get_mut(&id) {
            (t.pending_column, t.pending_row, t.pending_mode) = (column, row, mode);
            t.stale = true;
            self.want_next_frame();
        }
    }

    pub fn table_position_view_at_row(&mut self, id: ItemId, row: i32, mode: i32) {
        self.table_position_view_at_cell(id, -1, row, mode & !(ALIGN_LEFT | ALIGN_RIGHT | ALIGN_HCENTER));
    }

    pub fn table_position_view_at_column(&mut self, id: ItemId, column: i32, mode: i32) {
        self.table_position_view_at_cell(id, column, -1, mode & !(ALIGN_TOP | ALIGN_BOTTOM | ALIGN_VCENTER));
    }

    pub fn table_set_alternating_rows(&mut self, id: ItemId, on: bool) {
        if let Some(t) = self.tables.get_mut(&id)
            && t.alternating_rows != on
        {
            t.alternating_rows = on;
            t.sel_rev += 1;
            self.want_next_frame();
        }
    }

    /// The cell (column, row) under a point, px from the view's top-left.
    pub fn table_cell_at_position(&self, id: ItemId, x: f32, y: f32) -> Option<(i32, i32)> {
        let (t, f) = (self.tables.get(&id)?, self.flickable(id)?);
        t.cell_under(x, y, f.h.pos, f.v.pos)
    }

    /// Once the notices just sent are taken, the selection is these whole rows and the
    /// current row `current_row` (-1 none, -2 left as the notices leave it).
    pub fn table_select_rows_after_model(&mut self, id: ItemId, runs: Vec<(i32, i32)>, current_row: i32) {
        if let Some(t) = self.tables.get_mut(&id) {
            t.after = Some((runs, current_row));
            self.want_next_frame();
        }
    }

    pub fn table_forget_select_after_model(&mut self, id: ItemId) {
        if let Some(t) = self.tables.get_mut(&id) {
            t.after = None;
        }
    }
}

// ---- what calls the screen ----

fn table(cx: &mut Cx, id: ItemId) -> &mut TableView {
    cx.tree.tables.get_mut(&id).expect("a table is alive while it is being used")
}

fn ask(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, call: TableCall) -> TableCall {
    let Some(fire) = table(cx, id).delegate.fire else { return call };
    let mut args = Args::Table(Box::new(call));
    d(cx, fire, &mut args);
    match args {
        Args::Table(c) => *c,
        _ => unreachable!("a table's question comes back as one"),
    }
}

fn obtain(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32, column: i32, c: &Ctx) {
    let t = table(cx, id);
    let pooled = if t.delegate.pools { t.pool.pop() } else { None };
    let (copy, item) = match pooled {
        Some((copy, item)) => {
            cx.tree.anim_snap_begin(); // its controls take the new row's look at once
            ask(cx, d, id, TableCall::Reused { copy, row, column });
            cx.tree.anim_snap_end();
            (copy, item)
        }
        None => match ask(cx, d, id, TableCall::Make { row, column, out: None }) {
            TableCall::Make { out: Some(made), .. } => made,
            _ => return,
        },
    };
    let t = table(cx, id);
    let at = t.live.partition_point(|l| (l.row, l.column) < (row, column));
    t.live.insert(at, Live { row, column, copy, item });
    // What it would like to be: its column and row are at least that, if they are sized by
    // their cells.
    note_implicit(cx, id, c, row, column, item);
}

/// The copy for a row's first cell, made now if it has none (DelegateModel.create()).
/// None before the table has been laid out, or beyond its rows.
pub fn keep_copy(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx, row: i32) -> Option<CopyKey> {
    let t = cx.tree.tables.get(&id)?;
    if row < 0 || row >= t.rows || t.columns <= 0 || row as usize >= t.rows_.implicit.len() || t.cols_.implicit.is_empty() {
        return None;
    }
    if let Some(at) = t.live_index(row, 0) {
        return Some(t.live[at].copy);
    }
    obtain(cx, d, id, row, 0, c);
    let t = table(cx, id);
    t.stale = true; // placed with the others in the next tick
    let made = t.live_index(row, 0).map(|at| t.live[at].copy);
    cx.tree.want_next_frame();
    made
}

fn note_implicit(cx: &mut Cx, id: ItemId, c: &Ctx, row: i32, column: i32, item: ItemId) {
    let s = cx.tree.measure(item, c, Constraints::default());
    let t = table(cx, id);
    let w = &mut t.cols_.implicit[column as usize];
    *w = w.max(s.w);
    let h = &mut t.rows_.implicit[row as usize];
    *h = h.max(s.h);
}

fn release(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: usize, may_pool: bool) {
    let l = table(cx, id).live.remove(at);
    let mut had = false;
    if let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
        let n = kids.len();
        rdil_core::vecmap::remove_all(kids, l.item);
        had = kids.len() != n;
    }
    if had {
        cx.tree.repaint(id);
    }
    let t = table(cx, id);
    if may_pool && t.props.reuse_items && t.delegate.pools {
        ask(cx, d, id, TableCall::Pooled { copy: l.copy });
        table(cx, id).pool.push((l.copy, l.item));
    } else {
        ask(cx, d, id, TableCall::Drop { copy: l.copy });
    }
}

/// A provider's answer, < 0 when there is none.
fn provided(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, column: bool, i: i32) -> f32 {
    let t = table(cx, id);
    if column && t.delegate.column_width {
        return match ask(cx, d, id, TableCall::ColumnWidth { column: i, out_px: -1.0 }) {
            TableCall::ColumnWidth { out_px, .. } => out_px,
            _ => -1.0,
        };
    }
    if !column && t.delegate.row_height {
        return match ask(cx, d, id, TableCall::RowHeight { row: i, out_px: -1.0 }) {
            TableCall::RowHeight { out_px, .. } => out_px,
            _ => -1.0,
        };
    }
    -1.0
}

fn axis(t: &mut TableView, column: bool) -> &mut Axis {
    if column { &mut t.cols_ } else { &mut t.rows_ }
}

/// The size a rule gives: the synchronised view's, setColumnWidth's, or the provider's.
/// False when the cells have to say.
fn size_from_rules(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, column: bool, i: i32) -> bool {
    let t = table(cx, id);
    let (sync, direction) = (t.props.sync_view, t.props.sync_direction);
    let from = sync.filter(|&o| direction & if column { 1 } else { 2 } != 0 && cx.tree.tables.contains_key(&o));
    // (the check above borrowed the tree: this table is asked for again below)
    let t = table(cx, id);
    let value = if let Some(o) = from {
        let other = table(cx, o);
        let a = axis(other, column);
        let size = a.size.get(i as usize).copied().unwrap_or(-1.0);
        let fixed = a.fixed.get(i as usize).copied().unwrap_or(-1.0);
        // Not sized there yet: what the other view's own rules give it, before this
        // view's cells.
        if size >= 0.0 {
            size
        } else if fixed >= 0.0 {
            fixed
        } else {
            provided(cx, d, o, column, i)
        }
    } else {
        let fixed = axis(t, column).fixed[i as usize];
        if fixed >= 0.0 { fixed } else { provided(cx, d, id, column, i) }
    };
    if value < 0.0 {
        return false;
    }
    axis(table(cx, id), column).set(i, value);
    true
}

fn size_from_cells(t: &mut TableView, column: bool, i: i32) {
    let a = axis(t, column);
    let implicit = a.implicit[i as usize];
    let px = if implicit >= 0.0 { implicit } else { a.estimate() };
    a.set(i, px);
}

// ---- the model ----

fn restart_rows(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    while !table(cx, id).live.is_empty() {
        let last = table(cx, id).live.len() - 1;
        release(cx, d, id, last, true);
    }
    let t = table(cx, id);
    t.rows = now.max(0);
    t.rows_ = Axis { fallback_scale: t.rows_.fallback_scale, ..Axis::default() };
    t.rows_.resize(t.rows);
    // ...and the columns are sized by the new rows' cells, not the old ones'.
    t.cols_.forget();
    t.counted = true;
    t.stale = true;
    t.layout_serial += 1;
    // What the rows were is gone, and so is what pointed at them.
    sel_clear_all(cx, d, id);
}

/// What happened to the rows, in order; `now` is how many there are after.
pub fn model_ops(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ops: &[ModelOp], now: i32) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    t.model_serial += 1;
    take_model_ops(cx, d, id, ops, now);
    // What the app asked to be selected once its notices were taken.
    if let Some((runs, current)) = table(cx, id).after.take() {
        select_row_ranges(cx, d, id, &runs);
        if current >= -1 {
            let column = if current < 0 { -1 } else { table(cx, id).cur_c.max(0) };
            set_current_cell(cx, d, id, current, column);
        }
    }
}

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

fn take_model_ops(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ops: &[ModelOp], now: i32) {
    if !table(cx, id).counted {
        table(cx, id).stale = true; // the first placement counts everything
        return;
    }
    let mut rows_changed = false;
    for op in ops {
        let k = op.last - op.first + 1;
        rows_changed = rows_changed || op.kind != ModelOpKind::Change;
        let rows = table(cx, id).rows;
        // the copies told of their new row
        let mut told = Vec::new();
        match op.kind {
            ModelOpKind::Insert => {
                if op.first < 0 || op.first > rows || k <= 0 {
                    return restart_rows(cx, d, id, now);
                }
                let t = table(cx, id);
                for l in &mut t.live {
                    if l.row >= op.first {
                        l.row += k;
                        told.push((l.copy, l.row, l.column));
                    }
                }
                t.rows_.insert(op.first, k);
                t.rows += k;
                for (copy, row, column) in told {
                    ask(cx, d, id, TableCall::Index { copy, row, column });
                }
                sel_rows_inserted(table(cx, id), op.first, k);
            }
            ModelOpKind::Remove => {
                if op.first < 0 || op.last >= rows || k <= 0 {
                    return restart_rows(cx, d, id, now);
                }
                let mut at = table(cx, id).live.len();
                while at > 0 {
                    at -= 1;
                    let l = &mut table(cx, id).live[at];
                    if l.row >= op.first && l.row <= op.last {
                        release(cx, d, id, at, true);
                    } else if l.row > op.last {
                        l.row -= k;
                        let (copy, row, column) = (l.copy, l.row, l.column);
                        ask(cx, d, id, TableCall::Index { copy, row, column });
                    }
                }
                let t = table(cx, id);
                t.rows_.erase(op.first, op.last);
                t.rows -= k;
                sel_rows_removed(cx, d, id, op.first, op.last);
            }
            ModelOpKind::Move => {
                if op.first < 0 || op.last >= rows || k <= 0 || op.to < 0 || op.to + k > rows {
                    return restart_rows(cx, d, id, now);
                }
                let t = table(cx, id);
                for l in &mut t.live {
                    let r = moved(l.row, op);
                    if r != l.row {
                        l.row = r;
                        told.push((l.copy, r, l.column));
                    }
                }
                t.live.sort_by_key(|l| (l.row, l.column));
                for v in [&mut t.rows_.size, &mut t.rows_.fixed, &mut t.rows_.implicit] {
                    let part: Vec<f32> = v.drain(op.first as usize..=op.last as usize).collect();
                    let to = op.to as usize;
                    v.splice(to..to, part);
                }
                t.rows_.dirty = true;
                for (copy, row, column) in told {
                    ask(cx, d, id, TableCall::Index { copy, row, column });
                }
                // Where rows went is not worth following through a selection's ranges: it
                // is let go, and the current cell goes with its row.
                let t = table(cx, id);
                let (wr, wc) = (t.cur_r, t.cur_c);
                let had = !t.sel.is_empty();
                t.sel.clear();
                t.anc_r = -1;
                t.anc_c = -1;
                if t.cur_r >= 0 {
                    t.cur_r = moved(t.cur_r, op);
                }
                if t.edit_r >= 0 {
                    t.edit_r = moved(t.edit_r, op);
                }
                let current_moved = t.cur_r != wr;
                if had {
                    selection_changed(cx, d, id);
                }
                if current_moved {
                    current_changed(cx, d, id, wr, wc);
                }
            }
            ModelOpKind::Change => {
                let copies: Vec<CopyKey> = table(cx, id).live.iter().filter(|l| l.row >= op.first && l.row <= op.last).map(|l| l.copy).collect();
                for copy in copies {
                    ask(cx, d, id, TableCall::Changed { copy, fields: op.fields });
                }
            }
            ModelOpKind::Reset => return restart_rows(cx, d, id, now),
        }
    }
    if table(cx, id).rows != now {
        restart_rows(cx, d, id, now);
    }
    let t = table(cx, id);
    // Rows came, went or moved: the columns their cells size are sized again by the cells
    // on show.
    if rows_changed {
        t.cols_.forget();
        t.remeasure = true;
    }
    t.stale = true;
    t.layout_serial += 1;
    cx.tree.want_next_frame();
}

pub fn set_rows(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    let now = now.max(0);
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if !t.counted {
        t.stale = true;
        return;
    }
    let rows = t.rows;
    if now > rows {
        model_ops(cx, d, id, &[ModelOp::insert(rows, now - 1)], now);
    } else if now < rows {
        model_ops(cx, d, id, &[ModelOp::remove(now, rows - 1)], now);
    }
}

pub fn set_columns(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    let now = now.max(0);
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if !t.counted {
        t.stale = true;
        return;
    }
    if now == t.columns {
        return;
    }
    let mut at = t.live.len();
    while at > 0 {
        at -= 1;
        if table(cx, id).live[at].column >= now {
            release(cx, d, id, at, true);
        }
    }
    let t = table(cx, id);
    t.cols_.resize(now);
    t.columns = now;
    // Columns it has no longer.
    if t.cur_c >= now {
        set_current_cell(cx, d, id, -1, -1);
    }
    let t = table(cx, id);
    if t.anc_c >= now {
        t.anc_r = -1;
        t.anc_c = -1;
    }
    if t.edit_c >= now {
        finish_edit(cx, d, id, false);
    }
    let t = table(cx, id);
    t.stale = true;
    t.layout_serial += 1;
    cx.tree.want_next_frame();
}

// ---- placing ----

/// Where the content goes along one axis so entry `i` shows as `mode` says.
fn target_along(a: &Axis, i: i32, extent: f32, mode: i32, horizontal: bool, now: f32) -> f32 {
    let (start, size) = (a.start[i as usize], a.of(i));
    let (lead, tail, mid) = if horizontal { (ALIGN_LEFT, ALIGN_RIGHT, ALIGN_HCENTER) } else { (ALIGN_TOP, ALIGN_BOTTOM, ALIGN_VCENTER) };
    if mode & lead != 0 {
        return start;
    }
    if mode & tail != 0 {
        return start + size - extent;
    }
    if mode & mid != 0 {
        return start + size * 0.5 - extent * 0.5;
    }
    if mode & (VISIBLE | CONTAIN) != 0 {
        let shows = start < now + extent && start + size > now;
        if mode & VISIBLE != 0 && shows {
            return now;
        }
        if start < now {
            return start;
        }
        if start + size > now + extent {
            return start + size - extent;
        }
    }
    now
}

fn placed_now(cx: &Cx, id: ItemId) -> Option<Placed> {
    let n = cx.tree.get(id)?;
    let (mirror, inherit) = (n.pass_mirror, n.pass_inherit);
    let (t, f) = (cx.tree.tables.get(&id)?, cx.tree.flickable(id)?);
    Some(Placed { vp: f.viewport, layout_gen: cx.tree.layout_generation(), rows: t.rows, columns: t.columns, column_spacing: t.props.column_spacing, row_spacing: t.props.row_spacing, mirror, inherit })
}

/// The cell's rectangle: at whole pixels of scroll.
fn cell_rect(cx: &Cx, id: ItemId, row: i32, column: i32) -> Option<Rect> {
    let (t, f) = (cx.tree.tables.get(&id)?, cx.tree.flickable(id)?);
    Some(Rect { x: f.viewport.x + t.cols_.start[column as usize] - f.h.pos.round(), y: f.viewport.y + t.rows_.start[row as usize] - f.v.pos.round(), w: t.cols_.of(column), h: t.rows_.of(row) })
}

fn arrange_cell(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx, l: Live) {
    let Some(r) = cell_rect(cx, id, l.row, l.column) else { return };
    let Some((mirror, inherit)) = cx.tree.get(id).map(|n| (n.pass_mirror, n.pass_inherit)) else { return };
    cx.tree.measure(l.item, c, Constraints { max_w: r.w, max_h: r.h, ..Constraints::default() });
    if let Some(n) = cx.tree.get_mut(l.item) {
        n.resolve_mirror(mirror, inherit);
    }
    Tree::arrange_to(cx, l.item, c, r, d);
}

/// Placed again with nothing about the placement changed, only the cells whose content
/// changed are arranged again, in the rectangles they had.
fn touch_up(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) -> bool {
    // asked every time: a full placement clears it as well
    let own = cx.tree.get_mut(id).is_some_and(|n| n.take_relayout_self());
    let now = placed_now(cx, id);
    let incremental = cx.tree.incremental_layout();
    let Some(f) = cx.tree.flickable(id) else { return false };
    let Some(t) = cx.tree.tables.get(&id) else { return false };
    if own || t.stale || t.remeasure || !t.counted || t.has_pending() || t.placed.is_none() || !incremental || t.placed != now
        || f.h.pos != f.h.placed || f.v.pos != f.v.placed || f.content_width != f.placed_cw || f.content_height != f.placed_ch
    {
        return false;
    }
    for i in 0..table(cx, id).live.len() {
        let l = table(cx, id).live[i];
        if cx.tree.get(l.item).is_some_and(|n| n.layout_marked() && n.laid_out()) {
            arrange_cell(cx, &mut *d, id, c, l);
        }
    }
    table(cx, id).copies_stale = false;
    true
}

/// The table's arrange, once its viewport is set (DIL's TableView::place_content).
pub(crate) fn arrange_cells(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if touch_up(cx, &mut *d, id, c) {
        return;
    }
    table(cx, id).copies_stale = false;
    let children_before: Vec<ItemId> = cx.tree.get(id).map_or_else(Vec::new, |n| n.kids().to_vec());
    let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
    let t = table(cx, id);
    t.cols_.fallback_scale = dp;
    t.rows_.fallback_scale = dp;
    if !t.counted {
        t.counted = true;
        let (rows, columns) = match ask(cx, &mut *d, id, TableCall::Count { out_rows: 0, out_columns: 0 }) {
            TableCall::Count { out_rows, out_columns } => (out_rows.max(0), out_columns.max(0)),
            _ => (0, 0),
        };
        let t = table(cx, id);
        (t.rows, t.columns) = (rows, columns);
        t.rows_.resize(rows);
        t.cols_.resize(columns);
        t.layout_serial += 1;
    }
    let t = table(cx, id);
    t.stale = false;

    // The sizes are pixels. At another display scale the ones the app gave are brought
    // along and the measured ones measured again.
    if t.sizes_scale != dp {
        if t.sizes_scale > 0.0 {
            let k = dp / t.sizes_scale;
            for v in t.cols_.fixed.iter_mut().chain(t.rows_.fixed.iter_mut()) {
                if *v >= 0.0 {
                    *v *= k;
                }
            }
            t.cols_.forget();
            t.rows_.forget();
            t.remeasure = true;
        }
        t.sizes_scale = dp;
    }

    // Cells measured again after forceLayout().
    if t.remeasure {
        t.remeasure = false;
        for i in 0..table(cx, id).live.len() {
            let l = table(cx, id).live[i];
            note_implicit(cx, id, c, l.row, l.column, l.item);
        }
    }

    let Some(vp) = cx.tree.flickable(id).map(|f| f.viewport) else { return };
    let mut resized = false;
    for _pass in 0..8 {
        let t = table(cx, id);
        let (cs, rs) = (t.props.column_spacing, t.props.row_spacing);
        t.cols_.rebuild(cs);
        t.rows_.rebuild(rs);

        // A position asked for, against the sizes known so far.
        let Some((mut px, mut py)) = cx.tree.flickable(id).map(|f| (f.h.pos, f.v.pos)) else { return };
        let t = table(cx, id);
        if t.has_pending() {
            if t.pending_column >= 0 && t.pending_column < t.columns {
                px = target_along(&t.cols_, t.pending_column, vp.w, t.pending_mode, true, px);
            }
            if t.pending_row >= 0 && t.pending_row < t.rows {
                py = target_along(&t.rows_, t.pending_row, vp.h, t.pending_mode, false, py);
            }
            px = px.min(t.cols_.end() - vp.w).max(0.0);
            py = py.min(t.rows_.end() - vp.h).max(0.0);
            if let Some(f) = cx.tree.flickable_mut(id) {
                (f.h.pos, f.v.pos) = (px, py);
                // a fling left on took the table back from the cell
                f.h.halt();
                f.v.halt();
            }
        }

        let t = table(cx, id);
        let (columns, rows) = (t.columns, t.rows);
        let c0 = if columns > 0 { t.cols_.at(px.max(0.0)) } else { 0 };
        let mut c1 = if columns > 0 { t.cols_.before(px + vp.w) } else { -1 };
        let r0 = if rows > 0 { t.rows_.at(py.max(0.0)) } else { 0 };
        let mut r1 = if rows > 0 { t.rows_.before(py + vp.h) } else { -1 };
        c1 = c1.min(c0 + MAX_SPAN - 1);
        r1 = r1.min(r0 + MAX_SPAN - 1);
        if columns == 0 || rows == 0 {
            c1 = -1;
            r1 = -1;
        }

        // What left the view goes first, so the cells coming in can have it; so do the
        // cells of a column or a row that is hidden now.
        let mut i = table(cx, id).live.len();
        while i > 0 {
            i -= 1;
            let t = table(cx, id);
            let l = t.live[i];
            let outside = l.row < r0 || l.row > r1 || l.column < c0 || l.column > c1;
            let hidden = t.cols_.size[l.column as usize] == 0.0 || t.rows_.size[l.row as usize] == 0.0;
            // (a persisted row's cells stay when they leave the view)
            let kept = outside && !hidden && t.delegate.persisted && matches!(ask(cx, &mut *d, id, TableCall::Persisted { row: l.row, out_kept: false }), TableCall::Persisted { out_kept: true, .. });
            if hidden || (outside && !kept) {
                release(cx, &mut *d, id, i, true);
            }
        }

        let mut changed = false;
        for ci in c0..=c1 {
            if table(cx, id).cols_.size[ci as usize] < 0.0 && size_from_rules(cx, &mut *d, id, true, ci) {
                changed = true;
            }
        }
        for ri in r0..=r1 {
            if table(cx, id).rows_.size[ri as usize] < 0.0 && size_from_rules(cx, &mut *d, id, false, ri) {
                changed = true;
            }
        }
        if changed {
            resized = true;
            continue;
        }

        for ri in r0..=r1 {
            if table(cx, id).rows_.size[ri as usize] == 0.0 {
                continue; // hidden
            }
            for ci in c0..=c1 {
                let t = table(cx, id);
                if t.cols_.size[ci as usize] != 0.0 && t.live_index(ri, ci).is_none() {
                    obtain(cx, &mut *d, id, ri, ci, c);
                }
            }
        }
        let t = table(cx, id);
        for ci in c0..=c1 {
            if t.cols_.size[ci as usize] < 0.0 {
                size_from_cells(t, true, ci);
                changed = true;
            }
        }
        for ri in r0..=r1 {
            if t.rows_.size[ri as usize] < 0.0 {
                size_from_cells(t, false, ri);
                changed = true;
            }
        }
        if !changed {
            break;
        }
        resized = true;
    }
    let t = table(cx, id);
    t.pending_row = -1;
    t.pending_column = -1;
    if resized {
        t.layout_serial += 1;
        let (cs, rs) = (t.props.column_spacing, t.props.row_spacing);
        t.cols_.rebuild(cs);
        t.rows_.rebuild(rs);
    }

    if let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
        kids.clear();
    }
    for i in 0..table(cx, id).live.len() {
        let l = table(cx, id).live[i];
        if let Some(n) = cx.tree.get_mut(l.item) {
            n.parent = Some(id);
        }
        if let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
            kids.push(l.item);
        }
        if cx.tree.get(l.item).is_some_and(|n| n.laid_out()) {
            arrange_cell(cx, &mut *d, id, c, l);
        }
    }

    let t = table(cx, id);
    let size = Size { w: if t.columns > 0 { t.cols_.end() } else { 0.0 }, h: if t.rows > 0 { t.rows_.end() } else { 0.0 } };
    let mut bump = false;
    if let Some(f) = cx.tree.flickable_mut(id) {
        bump = f.content.w != size.w || f.content.h != size.h;
        f.content = size;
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
    let placed = placed_now(cx, id);
    table(cx, id).placed = placed;
    cx.tree.flick_note_placed(id);
    // cells made and let go: drawn anew
    if cx.tree.get(id).is_some_and(|n| n.kids() != children_before) {
        cx.tree.repaint(id);
    }
}

/// A synchronised view follows the other's sizes, and whichever of the two a finger or a
/// flick moves leads the other.
fn follow_sync(cx: &mut Cx, id: ItemId) {
    let Some(t) = cx.tree.tables.get(&id) else { return };
    let Some(o) = t.props.sync_view.filter(|&o| o != id) else { return };
    let direction = t.props.sync_direction;
    let Some(other) = cx.tree.tables.get(&o) else { return };
    let (cs, rs, serial) = (other.props.column_spacing, other.props.row_spacing, other.layout_serial);
    // the other's sizes, when it has laid out anew
    let sizes = (table(cx, id).seen_sync != serial).then(|| {
        let other = table(cx, o);
        (other.cols_.size.clone(), other.rows_.size.clone())
    });
    let t = table(cx, id);
    // Spacing follows along each axis synchronised.
    if direction & 1 != 0 && t.props.column_spacing != cs {
        t.props.column_spacing = cs;
        t.stale = true;
    }
    if direction & 2 != 0 && t.props.row_spacing != rs {
        t.props.row_spacing = rs;
        t.stale = true;
    }
    if let Some((cols, rows)) = sizes {
        t.seen_sync = serial;
        for (column, theirs) in [(true, cols), (false, rows)] {
            if direction & if column { 1 } else { 2 } == 0 {
                continue;
            }
            let mut stale = false;
            let a = axis(t, column);
            for i in 0..a.size.len().min(theirs.len()) {
                let b = theirs[i];
                // Laid out again with no size there: asked again.
                if (b >= 0.0 && a.size[i] != b) || (b < 0.0 && a.size[i] >= 0.0) {
                    a.set(i as i32, if b >= 0.0 { b } else { -1.0 });
                    stale = true;
                }
            }
            t.stale |= stale;
        }
    }
    for vertical in [false, true] {
        if direction & if vertical { 2 } else { 1 } == 0 {
            continue;
        }
        let (Some(a), Some(b)) = (cx.tree.flickable(id), cx.tree.flickable(o)) else { return };
        let (mut mine, mut theirs) = if vertical { (a.v, b.v) } else { (a.h, b.h) };
        let me = mine.dragging || mine.vel != 0.0 || mine.gliding || mine.flinging;
        let them = theirs.dragging || theirs.vel != 0.0 || theirs.gliding || theirs.flinging;
        if me && !them {
            theirs.pos = mine.pos;
        } else if mine.pos != theirs.pos {
            // Stopped whole: a fling left on pulled the two back and forth.
            mine.pos = theirs.pos;
            mine.halt();
        }
        for (view, m) in [(id, mine), (o, theirs)] {
            if let Some(f) = cx.tree.flickable_mut(view) {
                if vertical {
                    f.v = m;
                } else {
                    f.h = m;
                }
            }
        }
    }
}

// ---- the current cell and the selection ----

fn selection_changed(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let t = table(cx, id);
    t.sel_rev += 1;
    let tell = t.delegate.selection_changed;
    cx.tree.want_next_frame();
    if tell {
        ask(cx, d, id, TableCall::SelectionChanged);
    }
}

fn current_changed(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, was_row: i32, was_column: i32) {
    let t = table(cx, id);
    t.sel_rev += 1;
    let (tell, row, column) = (t.delegate.current_changed, t.cur_r, t.cur_c);
    cx.tree.want_next_frame();
    if tell {
        ask(cx, d, id, TableCall::CurrentChanged { row, column, was_row, was_column });
    }
}

/// The selection replaced by these whole rows; the current cell stays where it is.
pub fn select_row_ranges(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, runs: &[(i32, i32)]) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if t.props.selection_behavior == SelectionBehavior::Disabled || (t.sel.is_empty() && runs.is_empty()) {
        return;
    }
    t.sel.clear();
    for r in runs {
        let (a, b) = (r.0.max(0), r.1.min(t.rows - 1));
        if a <= b {
            t.sel.push(SelOp { r0: a, r1: b, c0: 0, c1: ALL, add: true });
        }
    }
    selection_changed(cx, d, id);
}

pub fn set_current_cell(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, mut row: i32, mut column: i32) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if row < 0 || row >= t.rows || column < 0 || column >= t.columns {
        row = -1;
        column = -1;
    }
    if row == t.cur_r && column == t.cur_c {
        return;
    }
    let (wr, wc) = (t.cur_r, t.cur_c);
    (t.cur_r, t.cur_c) = (row, column);
    current_changed(cx, d, id, wr, wc);
}

pub fn select_cell(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32, column: i32, mut how: Select) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if row < 0 || row >= t.rows || column < 0 || column >= t.columns {
        return;
    }
    if t.props.selection_behavior == SelectionBehavior::Disabled {
        return set_current_cell(cx, d, id, row, column);
    }
    // What the mode allows: one cell, a run of them, or any.
    match (t.props.selection_mode, how) {
        (SelectionMode::Single, _) | (SelectionMode::Contiguous, Select::Toggle) => how = Select::Replace,
        (SelectionMode::Contiguous, Select::ExtendAdd) => how = Select::Extend,
        _ => {}
    }
    let mut op = t.sel_ranges_for(row, column);
    match how {
        Select::Toggle => {
            op.add = !t.is_selected(row, column);
            t.sel.push(op);
            (t.anc_r, t.anc_c) = (row, column);
        }
        Select::Extend | Select::ExtendAdd => {
            let ar = if t.anc_r >= 0 { t.anc_r } else if t.cur_r >= 0 { t.cur_r } else { row };
            let ac = if t.anc_c >= 0 { t.anc_c } else if t.cur_c >= 0 { t.cur_c } else { column };
            let a = t.sel_ranges_for(ar, ac);
            op.r0 = op.r0.min(a.r0);
            op.r1 = op.r1.max(a.r1);
            op.c0 = op.c0.min(a.c0);
            op.c1 = op.c1.max(a.c1);
            if how == Select::Extend {
                t.sel.clear();
            }
            t.sel.push(op);
            if t.anc_r < 0 {
                (t.anc_r, t.anc_c) = (ar, ac);
            }
        }
        Select::Replace => {
            t.sel.clear();
            t.sel.push(op);
            (t.anc_r, t.anc_c) = (row, column);
        }
    }
    *t.cache.get_mut() = SelCache::default(); // a range was added
    // Many toggles are many ranges: whole rows are written again as their runs.
    if t.props.selection_behavior == SelectionBehavior::Rows && t.sel.len() > 64 {
        let runs = t.selected_row_ranges();
        if runs.len() < t.sel.len() {
            t.sel = runs.iter().map(|r| SelOp { r0: r.0, r1: r.1, c0: 0, c1: ALL, add: true }).collect();
        }
    }
    let (wr, wc) = (t.cur_r, t.cur_c);
    (t.cur_r, t.cur_c) = (row, column);
    selection_changed(cx, d, id);
    if wr != row || wc != column {
        current_changed(cx, d, id, wr, wc);
    }
}

pub fn select_range(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row0: i32, column0: i32, row1: i32, column1: i32, add: bool) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if t.props.selection_behavior == SelectionBehavior::Disabled || t.rows <= 0 || t.columns <= 0 {
        return;
    }
    let clamp = |v: i32, n: i32| v.min(n - 1).max(0);
    let (ra, rb) = (clamp(row0.min(row1), t.rows), clamp(row0.max(row1), t.rows));
    let (ca, cb) = (clamp(column0.min(column1), t.columns), clamp(column0.max(column1), t.columns));
    let (a, b) = (t.sel_ranges_for(ra, ca), t.sel_ranges_for(rb, cb));
    let op = SelOp { r0: a.r0.min(b.r0), r1: a.r1.max(b.r1), c0: a.c0.min(b.c0), c1: a.c1.max(b.c1), add: true };
    if !add {
        t.sel.clear();
    }
    t.sel.push(op);
    (t.anc_r, t.anc_c) = (ra, ca);
    selection_changed(cx, d, id);
}

pub fn clear_selection(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if !t.sel.is_empty() {
        t.sel.clear();
        selection_changed(cx, d, id);
    }
}

pub fn select_all(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if t.props.selection_behavior == SelectionBehavior::Disabled || t.rows <= 0 || t.columns <= 0 {
        return;
    }
    t.sel = vec![SelOp { r0: 0, r1: ALL, c0: 0, c1: ALL, add: true }];
    selection_changed(cx, d, id);
}

fn sel_clear_all(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let t = table(cx, id);
    let (wr, wc) = (t.cur_r, t.cur_c);
    let had = !t.sel.is_empty();
    t.sel.clear();
    t.cur_r = -1;
    t.cur_c = -1;
    t.anc_r = -1;
    t.anc_c = -1;
    if t.edit_r >= 0 {
        finish_edit(cx, d, id, false);
    }
    if had {
        selection_changed(cx, d, id);
    }
    if wr >= 0 || wc >= 0 {
        current_changed(cx, d, id, wr, wc);
    }
}

/// Rows came in: ranges and cells at or after them move down, and a range that has them
/// inside grows.
fn sel_rows_inserted(t: &mut TableView, first: i32, k: i32) {
    for o in &mut t.sel {
        if o.r1 == ALL {
            continue;
        }
        if o.r0 >= first {
            o.r0 += k;
            o.r1 += k;
        } else if o.r1 >= first {
            o.r1 += k;
        }
    }
    for r in [&mut t.cur_r, &mut t.anc_r, &mut t.edit_r] {
        if *r >= first {
            *r += k;
        }
    }
    t.sel_rev += 1;
}

fn sel_rows_removed(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, first: i32, last: i32) {
    let k = last - first + 1;
    let t = table(cx, id);
    t.sel.retain_mut(|o| {
        if o.r1 == ALL {
            return true;
        }
        o.r0 = if o.r0 > last { o.r0 - k } else if o.r0 >= first { first } else { o.r0 };
        o.r1 = if o.r1 > last { o.r1 - k } else if o.r1 >= first { first - 1 } else { o.r1 };
        o.r0 <= o.r1
    });
    if t.anc_r >= first {
        if t.anc_r <= last {
            t.anc_r = -1;
            t.anc_c = -1;
        } else {
            t.anc_r -= k;
        }
    }
    if t.edit_r >= first {
        if t.edit_r <= last {
            finish_edit(cx, d, id, false);
        } else {
            t.edit_r -= k;
        }
    }
    let t = table(cx, id);
    t.sel_rev += 1;
    if t.cur_r >= first {
        let (wr, wc) = (t.cur_r, t.cur_c);
        if t.cur_r <= last {
            // Its row went: the row before the ones removed is current, or the one after
            // them, or none is left.
            t.cur_r = if first > 0 { first - 1 } else if t.rows > 0 { 0 } else { -1 };
            if t.cur_r < 0 {
                t.cur_c = -1;
            }
            current_changed(cx, d, id, wr, wc);
        } else {
            t.cur_r -= k;
        }
    }
}

// ---- tapping and keys ----

/// A tap at `p`, in the table's own coordinates.
fn tapped(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, p: Vec2, second: bool) {
    let Some(vp) = cx.tree.flickable(id).map(|f| f.viewport) else { return };
    let cell = cx.tree.table_cell_at_position(id, p.x - vp.x, p.y - vp.y);
    // A tap anywhere but the cell being edited ends the edit.
    let t = table(cx, id);
    if t.edit_r >= 0 && !cell.is_some_and(|(c, r)| t.is_editing(r, c)) {
        commit_edit(cx, d, id);
    }
    let Some((column, row)) = cell else { return };
    if table(cx, id).is_editing(row, column) {
        return;
    }

    let mods = cx.tree.held_modifiers();
    let was_selected = table(cx, id).is_selected(row, column);
    let mut how = Select::Replace;
    if mods & keys::ShiftModifier != 0 {
        how = if mods & keys::ControlModifier != 0 { Select::ExtendAdd } else { Select::Extend };
    } else if mods & keys::ControlModifier != 0 {
        how = Select::Toggle;
    }
    select_cell(cx, d, id, row, column, how);

    // A table holds the keys once it has been tapped.
    cx.tree.force_active_focus(id);

    let triggers = table(cx, id).props.edit_triggers;
    if triggers & SINGLE_TAPPED != 0 || (triggers & DOUBLE_TAPPED != 0 && second) || (triggers & SELECTED_TAPPED != 0 && was_selected && how == Select::Replace) {
        edit(cx, d, id, row, column);
    }
    if table(cx, id).delegate.cell_tapped {
        ask(cx, d, id, TableCall::CellTapped { row, column, was_selected: was_selected && how == Select::Replace && !second });
    }
    // The second tap of two, on a cell that did not start an edit: activated.
    let t = table(cx, id);
    if second && t.edit_r < 0 && t.delegate.activated && how == Select::Replace {
        ask(cx, d, id, TableCall::Activated { row, column });
    }
}

/// Whether column (or row) `i` takes room -- sized to 0 it is hidden; not sized yet, its
/// rules are asked.
fn shown(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, column: bool, i: i32) -> bool {
    let t = table(cx, id);
    let n = if column { t.columns } else { t.rows };
    if i < 0 || i >= n {
        return false;
    }
    let a = axis(t, column);
    if i as usize >= a.size.len() {
        return true; // not counted yet: nothing hides it
    }
    if a.size[i as usize] < 0.0 && size_from_rules(cx, d, id, column, i) {
        table(cx, id).stale = true;
        cx.tree.want_next_frame();
    }
    axis(table(cx, id), column).size[i as usize] != 0.0
}

/// The first from `from` that shows, stepping by `dir`.
fn next_shown(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, column: bool, from: i32, dir: i32) -> Option<i32> {
    let n = if column { table(cx, id).columns } else { table(cx, id).rows };
    let mut i = from;
    while i >= 0 && i < n {
        if shown(cx, d, id, column, i) {
            return Some(i);
        }
        i += dir;
    }
    None
}

/// `by` along an axis from `at`: one step is to the next that shows that way (none: it
/// stays); a page goes as far, then on to one that shows, or back towards where it was.
fn step(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, column: bool, at: i32, by: i32) -> i32 {
    if by == 0 {
        return at;
    }
    let dir = if by > 0 { 1 } else { -1 };
    if by == dir {
        return next_shown(cx, d, id, column, at + dir, dir).unwrap_or(at);
    }
    let n = if column { table(cx, id).columns } else { table(cx, id).rows };
    let t = (at + by).min(n - 1).max(0);
    match next_shown(cx, d, id, column, t, dir) {
        Some(to) => to,
        None => next_shown(cx, d, id, column, t, -dir).unwrap_or(at),
    }
}

/// A TreeView's rootPath: the node whose children are the top level.
pub fn set_root_path(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, path: Vec<i32>) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    if t.root_path == path {
        return;
    }
    t.root_path.clone_from(&path);
    if t.delegate.tree {
        ask(cx, d, id, TableCall::SetRoot { path });
    }
}

/// The tree's rows are ready: they hear a rootPath written before they were.
pub fn install_tree(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let Some(t) = cx.tree.tables.get_mut(&id) else { return };
    t.delegate.tree = true;
    if !t.root_path.is_empty() {
        let path = t.root_path.clone();
        ask(cx, d, id, TableCall::SetRoot { path });
    }
}

fn tree_depth(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> i32 {
    match ask(cx, d, id, TableCall::Depth { row, out: -1 }) {
        TableCall::Depth { out, .. } => out,
        _ => -1,
    }
}

/// A tree: Left closes the current row, or goes to its parent; Right opens it, or goes to
/// its first child. True when the key is used up; what there is no row to go to leaves it
/// to the columns.
fn tree_key(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, key: i32) -> bool {
    let rtl = cx.tree.get(id).is_some_and(|n| n.mirrored());
    let t = table(cx, id);
    let (r, column) = (t.cur_r, t.cur_c);
    let expanded = |cx: &mut Cx, d: Dispatch<'_>| matches!(ask(cx, d, id, TableCall::Expanded { row: r, out: false }), TableCall::Expanded { out: true, .. });
    let mut to = None;
    if (key == keys::Key_Right) != rtl {
        if matches!(ask(cx, d, id, TableCall::HasChildren { row: r, out: false }), TableCall::HasChildren { out: true, .. }) {
            if !expanded(cx, &mut *d) {
                ask(cx, d, id, TableCall::Open { row: r });
                return true;
            }
            // Its first child that shows (a row sized to 0 is hidden).
            if let Some(next) = next_shown(cx, d, id, false, r + 1, 1)
                && tree_depth(cx, d, id, next) > tree_depth(cx, d, id, r)
            {
                to = Some(next);
            }
        }
    } else {
        if expanded(cx, &mut *d) {
            ask(cx, d, id, TableCall::Close { row: r });
            return true;
        }
        let depth = tree_depth(cx, d, id, r);
        let mut p = r - 1;
        while depth > 0 && p >= 0 && to.is_none() {
            if tree_depth(cx, d, id, p) == depth - 1 {
                to = Some(p);
            }
            p -= 1;
        }
    }
    let Some(to) = to else { return false };
    select_cell(cx, d, id, to, column, Select::Replace);
    cx.tree.table_position_view_at_cell(id, column, to, CONTAIN);
    true
}

fn move_current(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ev: &KeyEvent) -> bool {
    let mods = ev.modifiers & !keys::KeypadModifier;
    if mods & (keys::AltModifier | keys::MetaModifier) != 0 {
        return false;
    }
    let shift = mods & keys::ShiftModifier != 0;
    let ctrl = mods & keys::ControlModifier != 0;
    let t = table(cx, id);
    if t.delegate.tree && t.cur_r >= 0 && !shift && !ctrl && (ev.key == keys::Key_Left || ev.key == keys::Key_Right) && tree_key(cx, d, id, ev.key) {
        return true;
    }
    let t = table(cx, id);
    let (rows, columns) = (t.rows, t.columns);

    // A page is the rows in view.
    let first = t.live.iter().map(|l| l.row).min().unwrap_or(rows);
    let last = t.live.iter().map(|l| l.row).max().unwrap_or(-1);
    let page = (last - first).max(1);

    let (mut dr, mut dc) = (0, 0);
    // Home and End go to an end
    let (mut home_r, mut home_c) = (-1, -1);
    let by_rows = t.props.selection_behavior == SelectionBehavior::Rows;
    match ev.key {
        // the columns run left to right whatever the direction
        k if k == keys::Key_Left => dc = -1,
        k if k == keys::Key_Right => dc = 1,
        k if k == keys::Key_Up => dr = -1,
        k if k == keys::Key_Down => dr = 1,
        k if k == keys::Key_PageUp => dr = -page,
        k if k == keys::Key_PageDown => dr = page,
        // where whole rows are selected, Home and End are the first and the last row
        k if k == keys::Key_Home => {
            home_c = 0;
            home_r = if ctrl || by_rows { 0 } else { -1 };
        }
        k if k == keys::Key_End => {
            home_c = columns - 1;
            home_r = if ctrl || by_rows { rows - 1 } else { -1 };
        }
        _ => return false,
    }
    if rows <= 0 || columns <= 0 {
        return false;
    }

    // Only rows and columns that show are gone to.
    let (Some(first_r), Some(first_c)) = (next_shown(cx, d, id, false, 0, 1), next_shown(cx, d, id, true, 0, 1)) else { return false };
    let last_r = next_shown(cx, d, id, false, rows - 1, -1).unwrap_or(first_r);
    let last_c = next_shown(cx, d, id, true, columns - 1, -1).unwrap_or(first_c);

    let t = table(cx, id);
    let (mut r, mut col) = (t.cur_r, t.cur_c);
    if r < 0 || col < 0 {
        // The first key lands on the first cell -- but a page key pages from it, and Home
        // and End go where they go.
        r = first_r;
        col = first_c;
        if home_r >= 0 {
            r = if home_r == 0 { first_r } else { last_r };
        } else if ev.key == keys::Key_PageUp || ev.key == keys::Key_PageDown {
            r = step(cx, d, id, false, first_r, dr);
        }
    } else if home_c >= 0 {
        col = if home_c == 0 { first_c } else { last_c };
        if home_r >= 0 {
            r = if home_r == 0 { first_r } else { last_r };
        }
    } else {
        r = step(cx, d, id, false, r, dr);
        col = step(cx, d, id, true, col, dc);
    }

    // Ctrl moves the current cell and leaves what is selected; Shift extends it.
    if ctrl && !shift {
        set_current_cell(cx, d, id, r, col);
    } else {
        select_cell(cx, d, id, r, col, if shift { Select::Extend } else { Select::Replace });
    }
    cx.tree.table_position_view_at_cell(id, col, r, CONTAIN);
    true
}

/// The keys a table hears while it has focus. False for an item that is no table.
pub fn key_press(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ev: &KeyEvent) -> bool {
    if !cx.tree.tables.contains_key(&id) {
        return false;
    }
    if move_current(cx, d, id, ev) {
        return true;
    }
    let mods = ev.modifiers & !keys::KeypadModifier;
    let none = mods & !keys::ShiftModifier == 0;
    let t = table(cx, id);
    let (cur_r, cur_c, triggers) = (t.cur_r, t.cur_c, t.props.edit_triggers);
    let selects = t.props.selection_behavior != SelectionBehavior::Disabled;
    if ev.key == 'A' as i32 && mods == keys::ControlModifier && t.props.selection_mode == SelectionMode::Extended && selects {
        select_all(cx, d, id);
        return true;
    }
    if cur_r < 0 {
        return false;
    }
    if ev.key == keys::Key_Space && selects && (none || mods == keys::ControlModifier) {
        select_cell(cx, d, id, cur_r, cur_c, if mods == keys::ControlModifier { Select::Toggle } else { Select::Replace });
        return true;
    }
    let enter = ev.key == keys::Key_Return || ev.key == keys::Key_Enter;
    let editable = table(cx, id).editable(cur_r, cur_c);
    if triggers & EDIT_KEY_PRESSED != 0 && none && (enter || ev.key == keys::Key_F2) && editable {
        edit(cx, d, id, cur_r, cur_c);
        return true;
    }
    if table(cx, id).delegate.activated && none && enter {
        ask(cx, d, id, TableCall::Activated { row: cur_r, column: cur_c });
        return true;
    }
    if triggers & ANY_KEY_PRESSED != 0 && none && ev.text.as_bytes().first().is_some_and(|&b| b >= 0x20 && b != 0x7f) && editable {
        edit(cx, d, id, cur_r, cur_c);
        return true;
    }
    false
}

/// The first look at a key an editor inside the table would otherwise take: Return commits
/// and Escape gives up an edit.
pub fn pre_key(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ev: &KeyEvent) -> bool {
    if !cx.tree.tables.get(&id).is_some_and(|t| t.edit_r >= 0) || ev.modifiers & !keys::KeypadModifier != 0 {
        return false;
    }
    if ev.key == keys::Key_Return || ev.key == keys::Key_Enter {
        commit_edit(cx, d, id);
        return true;
    }
    if ev.key == keys::Key_Escape {
        close_editor(cx, d, id);
        return true;
    }
    false
}

// ---- editing ----

pub fn edit(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32, column: i32) {
    let Some(t) = cx.tree.tables.get(&id) else { return };
    if !t.editable(row, column) || t.is_editing(row, column) {
        return;
    }
    if t.edit_r >= 0 {
        commit_edit(cx, d, id);
    }
    let t = table(cx, id);
    (t.edit_r, t.edit_c) = (row, column);
    t.edit_focus_tries = 24;
    t.edit_had_focus = false;
    set_current_cell(cx, d, id, row, column);
    table(cx, id).sel_rev += 1;
    cx.tree.table_position_view_at_cell(id, column, row, CONTAIN);
    if table(cx, id).delegate.edit_started {
        ask(cx, d, id, TableCall::EditStarted { row, column });
    }
}

fn finish_edit(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, committed: bool) {
    let t = table(cx, id);
    if t.edit_r < 0 {
        return;
    }
    let (row, column, had, tell) = (t.edit_r, t.edit_c, t.edit_had_focus, t.delegate.edit_finished);
    t.edit_r = -1;
    t.edit_c = -1;
    t.edit_had_focus = false;
    t.sel_rev += 1;
    cx.tree.want_next_frame();
    if tell {
        ask(cx, d, id, TableCall::EditFinished { row, column, committed });
    }
    // The keys go back to the table, so the arrows go on from where they were.
    if had {
        cx.tree.force_active_focus(id);
    }
}

/// Runs the editor's onCommit, then closes it.
pub fn commit_edit(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    let Some(t) = cx.tree.tables.get(&id) else { return };
    if t.edit_r < 0 {
        return;
    }
    if let Some(copy) = t.copy_at(t.edit_r, t.edit_c) {
        ask(cx, d, id, TableCall::EditorCommit { copy });
    }
    finish_edit(cx, d, id, true);
}

/// Closes it without.
pub fn close_editor(cx: &mut Cx, d: Dispatch<'_>, id: ItemId) {
    if cx.tree.tables.contains_key(&id) {
        finish_edit(cx, d, id, false);
    }
}

// ---- the frame ----

fn editor_focus(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, copy: CopyKey, take: bool) -> i32 {
    match ask(cx, d, id, TableCall::EditorFocus { copy, take, out: -1 }) {
        TableCall::EditorFocus { out, .. } => out,
        _ => -1,
    }
}

/// The frame's tick of a table: what is its own, before its Flickable's.
pub(crate) fn tick(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if !cx.tree.tables.contains_key(&id) {
        return;
    }
    follow_sync(cx, id);

    // A cell being edited shows its editor, which takes focus once it shows. An editor
    // that had focus and has lost it commits.
    let t = table(cx, id);
    if t.edit_r >= 0
        && t.delegate.editor
        && let Some(copy) = t.copy_at(t.edit_r, t.edit_c)
    {
        let (had, tries) = (t.edit_had_focus, t.edit_focus_tries);
        if !had {
            let f = editor_focus(cx, &mut *d, id, copy, tries > 0);
            if f == 1 {
                table(cx, id).edit_had_focus = true;
            } else if f < 0 {
                finish_edit(cx, &mut *d, id, false); // a cell with no editor to show
            } else if tries > 0 {
                table(cx, id).edit_focus_tries -= 1;
                cx.tree.want_next_frame();
            }
        } else if editor_focus(cx, &mut *d, id, copy, false) == 0 {
            commit_edit(cx, &mut *d, id);
        }
    }

    let visible = cx.tree.get(id).is_some_and(|n| n.visible);
    let sized = cx.tree.flickable(id).is_some_and(|f| f.viewport.w > 0.0 || f.viewport.h > 0.0);
    let t = table(cx, id);
    if visible && sized && (t.stale || t.copies_stale || t.has_pending()) {
        Tree::flick_replace_now(cx, id, c, d);
    }
}

// ---- the pointer ----

/// The column whose right edge, or the row whose bottom edge, the point is on.
fn edge_at(cx: &Cx, id: ItemId, c: &Ctx, horizontal: bool, at: Vec2) -> Option<i32> {
    let (t, f) = (cx.tree.tables.get(&id)?, cx.tree.flickable(id)?);
    let a = if horizontal { &t.cols_ } else { &t.rows_ };
    let count = if horizontal { t.columns } else { t.rows };
    let pos = if horizontal { at.x - f.viewport.x + f.h.pos } else { at.y - f.viewport.y + f.v.pos };
    let slop = EDGE_SLOP * if c.scale > 0.0 { c.scale } else { 1.0 };
    if count <= 0 || a.size.len() < count as usize || a.start.len() < count as usize + 1 {
        return None;
    }
    // The edges never go back, so the first within reach is found by a binary search.
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if a.start[mid as usize] + a.of(mid) < pos - slop {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    for k in lo..count {
        if a.size[k as usize] == 0.0 {
            continue;
        }
        let edge = a.start[k as usize] + a.of(k);
        if (pos - edge).abs() <= slop {
            return Some(k);
        }
        if edge > pos + slop {
            break;
        }
    }
    None
}

/// The resize arrows on a header's edge that can be dragged, and while one is.
pub(crate) fn cursor_at(cx: &Cx, c: &Ctx, h: &Handler, hand: &TableHand, at: Vec2) -> i32 {
    let (Some(id), &TableHand::Edge { horizontal, point, .. }) = (h.parent, hand) else { return -1 };
    let resizable = cx.tree.tables.get(&id).is_some_and(|t| if horizontal { t.props.resizable_columns } else { t.props.resizable_rows });
    if !resizable || (point < 0 && edge_at(cx, id, c, horizontal, cx.tree.to_local(id, at)).is_none()) {
        return -1;
    }
    if horizontal { 12 } else { 11 } // Dil.SplitHCursor, Dil.SplitVCursor
}

fn hand(cx: &mut Cx, h: HandlerId) -> Option<&mut TableHand> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Table(x) => Some(x),
        _ => None,
    }
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(id) = cx.tree.handler(h).and_then(|hd| hd.parent) else { return };
    let Some(&mut state) = hand(cx, h) else { return };
    match state {
        TableHand::Tap { point, .. } => {
            if point >= 0 {
                return;
            }
            if let Some(TableHand::Tap { point, .. }) = hand(cx, h) {
                *point = p.id;
            }
            cx.tree.input.points[pi].grab_passive(h);
        }
        TableHand::Edge { horizontal, point, .. } => {
            let resizable = cx.tree.tables.get(&id).is_some_and(|t| if horizontal { t.props.resizable_columns } else { t.props.resizable_rows });
            if point >= 0 || !resizable {
                return;
            }
            let at = cx.tree.to_local(id, p.pos);
            let Some(index) = edge_at(cx, id, c, horizontal, at) else { return };
            if !grab_exclusive(cx, d, h, c, pi) {
                return;
            }
            let start = axis(table(cx, id), horizontal).of(index);
            let from = if horizontal { p.pos.x } else { p.pos.y };
            if let Some(x) = hand(cx, h) {
                *x = TableHand::Edge { horizontal, point: p.id, index, start, from };
            }
            cx.tree.input.points[pi].accepted = true;
        }
    }
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(id) = cx.tree.handler(h).and_then(|hd| hd.parent) else { return };
    let Some(&mut state) = hand(cx, h) else { return };
    match state {
        TableHand::Tap { point, last_time, last } => {
            if p.id != point {
                return;
            }
            let (mut point, mut last_time, mut last) = (point, last_time, last);
            let mut tap = None;
            match hook {
                Hook::Move => {
                    if p.distance_from_press() > drag_threshold(c) {
                        point = -1;
                        cx.tree.input.points[pi].ungrab(h);
                    }
                }
                Hook::Release => {
                    point = -1;
                    if p.distance_from_press() <= drag_threshold(c) && cx.tree.handler_contains(h, p.pos) {
                        // Two taps close together, in one place: a double tap.
                        let slop = drag_threshold(c) * 2.0;
                        let (dx, dy) = (p.pos.x - last.x, p.pos.y - last.y);
                        let second = dx * dx + dy * dy <= slop * slop && c.time - last_time <= 0.4;
                        last_time = if second { -1.0e9 } else { c.time };
                        last = p.pos;
                        tap = Some(second);
                    }
                }
                Hook::Cancel => point = -1,
                Hook::Hold => {}
            }
            if let Some(x) = hand(cx, h) {
                *x = TableHand::Tap { point, last_time, last };
            }
            if let Some(second) = tap {
                let at = cx.tree.to_local(id, p.pos); // in the table's own coordinates
                tapped(cx, d, id, at, second);
            }
        }
        TableHand::Edge { horizontal, point, index, start, from } => {
            if p.id != point {
                return;
            }
            match hook {
                Hook::Move => {
                    // Sizes go to the table the header follows; a header with no table
                    // sets its own.
                    let to = cx.tree.tables.get(&id).and_then(|t| t.props.sync_view).unwrap_or(id);
                    let w = (start + if horizontal { p.pos.x } else { p.pos.y } - from).max(1.0);
                    cx.tree.table_set_size(to, horizontal, index, w);
                }
                Hook::Release | Hook::Cancel => {
                    if let Some(TableHand::Edge { point, .. }) = hand(cx, h) {
                        *point = -1;
                    }
                }
                Hook::Hold => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Kind;
    use crate::Container;

    /// A screen of `rows` x `columns` cells, each a 60 x 20 rectangle.
    struct Screen {
        rows: i32,
        columns: i32,
        next: CopyKey,
        made: usize,
        selected: usize,
    }

    impl Screen {
        fn answer(&mut self, cx: &mut Cx, args: &mut Args) {
            let Args::Table(call) = args else { panic!("not a table's question") };
            match &mut **call {
                TableCall::Count { out_rows, out_columns } => (*out_rows, *out_columns) = (self.rows, self.columns),
                TableCall::Make { out, .. } => {
                    let item = cx.tree.create(Kind::Rectangle(Container::default()));
                    let n = cx.tree.n(item);
                    (n.implicit_w, n.implicit_h) = (60.0, 20.0);
                    self.next += 1;
                    self.made += 1;
                    *out = Some((self.next, item));
                }
                TableCall::SelectionChanged => self.selected += 1,
                _ => {}
            }
        }
    }

    fn setup(rows: i32, columns: i32) -> (Cx, Screen, ItemId) {
        let mut cx = Cx::manual();
        let id = cx.tree.create_table_view(TableKind::Table);
        cx.tree.table_view_mut(id).unwrap().delegate = TableDelegate { fire: Some(Fire { owner: 1, index: 0 }), selection_changed: true, ..TableDelegate::default() };
        let mut s = Screen { rows, columns, next: 0, made: 0, selected: 0 };
        frame(&mut cx, &mut s, id);
        (cx, s, id)
    }

    fn frame(cx: &mut Cx, s: &mut Screen, id: ItemId) {
        let c = Ctx::default();
        Tree::layout_root(cx, id, &c, Rect { x: 0.0, y: 0.0, w: 200.0, h: 100.0 }, &mut |cx, _, a| s.answer(cx, a));
    }

    #[test]
    fn only_the_cells_in_view_are_made() {
        let (cx, s, id) = setup(1000, 50);
        let t = cx.tree.table_view(id).unwrap();
        // the first pass guesses 50 px a column and a row, then the cells say 60 x 20
        assert_eq!((t.column_width(0), t.row_height(0)), (60.0, 20.0));
        assert!(t.item_at_cell(3, 4).is_some() && t.item_at_cell(4, 0).is_none() && t.item_at_cell(0, 5).is_none());
        assert!(s.made < 40);
        assert_eq!(cx.tree.table_cell_at_position(id, 70.0, 30.0), Some((1, 1)));
    }

    #[test]
    fn ranges_are_selected_counted_and_follow_their_rows() {
        let (mut cx, mut s, id) = setup(100, 4);
        let mut d = |cx: &mut Cx, _: Fire, a: &mut Args| s.answer(cx, a);
        cx.tree.table_view_mut(id).unwrap().props.selection_behavior = SelectionBehavior::Rows;
        select_cell(&mut cx, &mut d, id, 2, 0, Select::Replace);
        select_cell(&mut cx, &mut d, id, 5, 0, Select::Extend);
        select_cell(&mut cx, &mut d, id, 3, 0, Select::Toggle);
        let t = cx.tree.table_view(id).unwrap();
        assert_eq!((t.selection_count(), t.selected_row_ranges()), (12, vec![(2, 2), (4, 5)]));
        assert!(t.is_row_selected(4) && !t.is_row_selected(3));
        model_ops(&mut cx, &mut d, id, &[ModelOp::remove(0, 1)], 98);
        let t = cx.tree.table_view(id).unwrap();
        assert_eq!((t.selected_row_ranges(), t.current_row()), (vec![(0, 0), (2, 3)], 1));
        assert!(s.selected >= 3);
    }

    #[test]
    fn a_width_set_hides_a_column() {
        let (mut cx, mut s, id) = setup(10, 5);
        cx.tree.table_set_size(id, true, 0, 0.0);
        // a width written marks the table stale: its tick places it again (no layout pass
        // reaches an item nothing marked)
        crate::item::tick(&mut cx, id, &Ctx::default(), &mut |cx, _, a| s.answer(cx, a));
        let t = cx.tree.table_view(id).unwrap();
        assert!(t.item_at_cell(0, 0).is_none());
        assert_eq!(cx.tree.frame(t.item_at_cell(1, 0).unwrap()).x, 0.0);
    }
}
