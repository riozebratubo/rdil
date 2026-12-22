//! PathView (dil_pathview.h, dil_pathview.cpp): a model's rows placed along a path, one
//! copy of the delegate each, centred on its point. A finger drags them along the path and
//! flicks them; with a highlight range enforced -- the default -- they come to rest with a
//! row at the range's start, and that row is the current one.
//!
//! Where the rows are is `offset`, in rows: with `shown` rows on the path (pathItemCount,
//! or all of them), row i sits at
//!
//! ```text
//! ((i + offset) mod count + begin * shown) mod count  /  shown
//! ```
//!
//! of the rows' share of the way along, where `begin` is preferredHighlightBegin when a
//! range or a snap is in force, and offset wraps at the row count. A row at 1 or beyond is
//! off the path: kept, when the cache holds it, not drawn.
//!
//! The path is the one a Shape draws -- the same PathStep elements -- with PathAttribute
//! and PathPercent marks written between them. An attribute is 0 at the path's start unless
//! written there, and moves linearly with distance between the marks that set it, back to
//! its start value by the end unless set again. A percent mark says what share of the rows
//! lies before that point; rows are spread evenly inside each stretch between such marks.
//! A copy reads an attribute as `PathView.<name>` and hears it change through
//! [`ViewCall::Placed`].
//!
//! Everything in px, from the view's top-left. In rdil it is an Item with a [`PathView`]
//! beside it in the tree, asking its screen as a ListView does (listview.rs).

use crate::Cx;
use crate::fling;
use crate::input::{Args, Dispatch, Handler, HandlerId, HandlerKind, Hook, What, drag_threshold, grab_exclusive};
use crate::item::{ItemId, Kind, Tree};
use crate::listview::{CopyKey, Range, Snap, ViewCall, ViewDelegate};
use crate::model::{ModelOp, ModelOpKind};
use crate::shapes::{PathStep, add_path_step};
use crate::values::{Constraints, Ctx, Rect, SizeMode, UNBOUNDED, Vec2};
use crate::Container;
use rdil_render::path::Path;

/// A placement never makes more copies than this, whatever the path shows.
const MOST_COPIES: i32 = 4096;
/// The longest step a motion takes on its first frame, in seconds: a finger held still asks
/// for no frames, so the frame its release arrives in has the whole hold for its dt.
const FIRST_STEP: f32 = 1.0 / 30.0;

/// Into [0, n). What rounding leaves a hair under n is 0.
fn wrapped(v: f32, n: f32) -> f32 {
    if !(n > 0.0) {
        return 0.0;
    }
    let w = v - (v / n).floor() * n;
    if w >= n - 1e-4 || w < 0.0 { 0.0 } else { w }
}

fn wrapped_row(row: i32, n: i32) -> i32 {
    row.rem_euclid(n)
}

/// At both ends.
fn eased(u: f32) -> f32 {
    if u < 0.5 { 2.0 * u * u } else { 1.0 - 2.0 * (1.0 - u) * (1.0 - u) }
}

fn distance(a: Vec2, b: Vec2) -> f32 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// A PathAttribute (`attribute` its number) or a PathPercent (`attribute` < 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathMark {
    pub attribute: i32,
    pub value: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathEntry {
    /// a path element, made by [`Tree::new_path_step`]
    Step(ItemId),
    Mark(PathMark),
}

/// `path: Path { startX; startY; PathLine { } PathAttribute { } ... }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewPath {
    pub start_x: f32,
    pub start_y: f32,
    /// how many names the PathAttributes use
    pub attribute_count: i32,
    pub entries: Vec<PathEntry>,
}

impl ViewPath {
    /// The `i`th mark written, for a binding of its value.
    pub fn mark_mut(&mut self, i: usize) -> &mut PathMark {
        self.entries
            .iter_mut()
            .filter_map(|e| match e {
                PathEntry::Mark(m) => Some(m),
                PathEntry::Step(_) => None,
            })
            .nth(i)
            .expect("a mark of the path")
    }
}

impl Movement {
    pub fn of(v: i32) -> Movement {
        match v {
            1 => Movement::Positive,
            2 => Movement::Negative,
            _ => Movement::Shortest,
        }
    }
}

/// Which way the rows go to reach the current one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Movement {
    #[default]
    Shortest,
    /// towards higher rows (offset falling)
    Positive,
    Negative,
}

/// The settings generated bindings write.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathProps {
    /// < 0: every row is on the path
    pub path_item_count: i32,
    /// rows kept beyond the path's ends
    pub cache_item_count: i32,
    pub highlight_range_mode: Range,
    /// shares of the path, 0..1
    pub preferred_highlight_begin: f32,
    pub preferred_highlight_end: f32,
    pub snap_mode: Snap,
    pub movement_direction: Movement,
    pub interactive: bool,
    /// px from the path a press may start a drag
    pub drag_margin: f32,
    /// accepted: the fling curve decides how far a throw goes
    pub flick_deceleration: f32,
    /// dp / s
    pub maximum_flick_velocity: f32,
    /// ms
    pub highlight_move_duration: i32,
    /// drawn under the rows
    pub highlight: Option<ItemId>,
}

impl Default for PathProps {
    fn default() -> PathProps {
        PathProps { path_item_count: -1, cache_item_count: 0, highlight_range_mode: Range::StrictlyEnforceRange, preferred_highlight_begin: 0.0, preferred_highlight_end: 0.0, snap_mode: Snap::NoSnap, movement_direction: Movement::Shortest, interactive: true, drag_margin: 0.0, flick_deceleration: 100.0, maximum_flick_velocity: 2500.0, highlight_move_duration: 300, highlight: None }
    }
}

/// PathView.PositionMode.
pub use crate::listview::Position;

/// One point of a piecewise linear curve: `y` at `x`, x never falling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Knot {
    x: f32,
    y: f32,
}

fn knot(x: f32, y: f32) -> Knot {
    Knot { x, y }
}

fn along(c: &[Knot], x: f32) -> f32 {
    let (Some(first), Some(last)) = (c.first(), c.last()) else { return 0.0 };
    if x <= first.x {
        return first.y;
    }
    for w in c.windows(2) {
        if x <= w[1].x {
            let span = w[1].x - w[0].x;
            return if span > 0.0 { w[0].y + (w[1].y - w[0].y) * (x - w[0].x) / span } else { w[1].y };
        }
    }
    last.y
}

/// The x where a curve whose y never falls reaches `y`.
fn inverse(c: &[Knot], y: f32) -> f32 {
    let (Some(first), Some(last)) = (c.first(), c.last()) else { return 0.0 };
    if y <= first.y {
        return first.x;
    }
    for w in c.windows(2) {
        if y <= w[1].y {
            let span = w[1].y - w[0].y;
            return if span > 0.0 { w[0].x + (w[1].x - w[0].x) * (y - w[0].y) / span } else { w[1].x };
        }
    }
    last.x
}

/// The path, flattened, in px from the view's corner, what its marks say, and what it was
/// built from.
#[derive(Clone, Debug, Default)]
struct Built {
    pts: Vec<Vec2>,
    /// how far along each point is
    lens: Vec<f32>,
    /// per attribute: value over length
    values: Vec<Vec<Knot>>,
    /// share of the rows -> length
    spread: Vec<Knot>,
    length: f32,
    closed: bool,
    once: bool,
    scale: f32,
    path: ViewPath,
    steps: Vec<PathStep>,
}

impl Built {
    /// The points of every contour in order, and how far along each is: a contour that
    /// closes comes back to its first point, and the jump to the next one adds nothing.
    fn measure(&mut self, flat: &Path) -> f32 {
        self.pts.clear();
        self.lens.clear();
        let mut len = 0.0;
        for ci in 0..flat.contour_count() {
            let p = flat.contour(ci);
            let n = p.len();
            let m = n + usize::from(flat.contour_closed(ci) && n > 1);
            for i in 0..m {
                let q = p[i % n];
                if i > 0 {
                    len += distance(self.pts[self.pts.len() - 1], q);
                }
                self.pts.push(q);
                self.lens.push(len);
            }
        }
        len
    }

    fn point_at_length(&self, len: f32) -> Vec2 {
        if self.pts.is_empty() {
            return Vec2::default();
        }
        let i = self.lens.partition_point(|&l| l < len);
        if i == 0 {
            return self.pts[0];
        }
        if i >= self.pts.len() {
            return self.pts[self.pts.len() - 1];
        }
        let span = self.lens[i] - self.lens[i - 1];
        let u = if span > 0.0 { (len - self.lens[i - 1]) / span } else { 1.0 };
        let (a, b) = (self.pts[i - 1], self.pts[i]);
        Vec2::new(a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u)
    }

    /// The share of the rows at the path's point nearest `p`, and how far off it is.
    fn nearest(&self, p: Vec2) -> (f32, f32) {
        let (mut best, mut at) = (UNBOUNDED, 0.0);
        for i in 1..self.pts.len() {
            let span = self.lens[i] - self.lens[i - 1];
            if !(span > 0.0) {
                continue;
            }
            let a = self.pts[i - 1];
            let (dx, dy) = (self.pts[i].x - a.x, self.pts[i].y - a.y);
            let u = (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let d = distance(p, Vec2::new(a.x + dx * u, a.y + dy * u));
            if d < best {
                (best, at) = (d, self.lens[i - 1] + span * u);
            }
        }
        (inverse(&self.spread, at), best)
    }

    /// px of path for a whole share of the rows, about `percent`.
    fn px_per_share(&self, percent: f32) -> f32 {
        for w in self.spread.windows(2) {
            if percent <= w[1].x && w[1].x > w[0].x {
                let k = (w[1].y - w[0].y) / (w[1].x - w[0].x);
                return if k > 0.0 { k } else { self.length };
            }
        }
        self.length
    }

    /// Which way the path goes there, a unit long.
    fn tangent(&self, percent: f32) -> Vec2 {
        let len = along(&self.spread, percent);
        let a = self.point_at_length((len - 1.0).max(0.0));
        let b = self.point_at_length((len + 1.0).min(self.length));
        let d = distance(a, b);
        if d > 0.0 { Vec2::new((b.x - a.x) / d, (b.y - a.y) / d) } else { Vec2::new(1.0, 0.0) }
    }
}

/// A row's copy, and where it was when last placed.
#[derive(Clone, Copy, Debug)]
struct Live {
    row: i32,
    copy: CopyKey,
    item: ItemId,
    /// share of the rows; < 0: not placed yet
    at: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Moving {
    #[default]
    Still,
    Glide,
    Throw,
}

/// Motion the view makes on its own: eased to a place, or thrown.
#[derive(Clone, Copy, Debug, Default)]
struct Motion {
    kind: Moving,
    /// offset at the start
    from: f32,
    /// rows to go; the offset wraps as it goes
    by: f32,
    t: f32,
    /// s
    dur: f32,
    /// the frame clock at t = 0, once stepped
    clock: f64,
    clocked: bool,
}

/// What a placement depends on: the same again, and only copies whose own content changed
/// are arranged.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Basis {
    frame: Rect,
    offset: f32,
    highlight: f32,
    rows: i32,
    current: i32,
    props: PathProps,
    layout_gen: u32,
    mirror: bool,
    inherit: bool,
}

#[derive(Clone, Debug)]
pub struct PathView {
    pub path: ViewPath,
    pub props: PathProps,
    pub delegate: ViewDelegate,
    rows: i32,
    built: Built,
    /// sorted by row
    live: Vec<Live>,
    offset: f32,
    current: i32,
    /// written while there were no rows to take it
    pending_current: Option<i32>,
    offset_written: bool,
    counted: bool,
    stale: bool,
    copies_stale: bool,
    /// every copy hears `Placed` at the next placement
    retell: bool,
    placed_once: bool,
    dragging: bool,
    /// gliding to the current row, which stays it
    to_current: bool,
    motion: Motion,
    /// a position asked for before the rows were counted
    wanted_position: Option<(i32, Position)>,
    // The highlight, in shares of the rows: where it is, and the move to the current row
    // when no range is enforced.
    hl_at: f32,
    hl_from: f32,
    hl_t: f32,
    hl_row: i32,
    placed: Basis,
}

impl PathView {
    pub fn new() -> PathView {
        PathView { path: ViewPath::default(), props: PathProps::default(), delegate: ViewDelegate::default(), rows: 0, built: Built::default(), live: Vec::new(), offset: 0.0, current: -1, pending_current: None, offset_written: false, counted: false, stale: true, copies_stale: false, retell: false, placed_once: false, dragging: false, to_current: false, motion: Motion::default(), wanted_position: None, hl_at: 0.0, hl_from: 0.0, hl_t: 1.0, hl_row: -1, placed: Basis::default() }
    }

    pub fn count(&self) -> i32 {
        self.rows
    }
    pub fn offset(&self) -> f32 {
        self.offset
    }
    pub fn current_index(&self) -> i32 {
        self.current
    }
    pub fn moving(&self) -> bool {
        self.dragging || self.motion.kind != Moving::Still
    }
    pub fn flicking(&self) -> bool {
        self.motion.kind == Moving::Throw
    }
    pub fn dragging(&self) -> bool {
        self.dragging
    }
    /// As the path was last built.
    pub fn path_closed(&self) -> bool {
        self.built.closed
    }
    pub fn path_length(&self) -> f32 {
        self.built.length
    }
    pub fn live_count(&self) -> i32 {
        self.live.len() as i32
    }

    fn live_index(&self, row: i32) -> Option<usize> {
        self.live.binary_search_by_key(&row, |l| l.row).ok()
    }
    pub fn copy_at(&self, row: i32) -> Option<CopyKey> {
        self.live_index(row).map(|i| self.live[i].copy)
    }
    pub fn item_at_index(&self, row: i32) -> Option<ItemId> {
        self.live_index(row).map(|i| self.live[i].item)
    }

    /// What the copy of `row` reads: an attribute where it is on the path, 0 off it.
    pub fn attribute(&self, row: i32, k: i32) -> f32 {
        if self.on_path(row) { self.attribute_at(k, self.slot(row) / self.shown() as f32) } else { 0.0 }
    }

    pub fn on_path(&self, row: i32) -> bool {
        row >= 0 && row < self.rows && self.shown() > 0 && self.slot(row) < self.shown() as f32
    }

    // ---- the path ----

    /// The point where `percent` (0..1) of the rows lies before.
    pub fn point_at(&self, percent: f32) -> Vec2 {
        self.built.point_at_length(along(&self.built.spread, percent))
    }

    pub fn attribute_at(&self, k: i32, percent: f32) -> f32 {
        let Some(curve) = usize::try_from(k).ok().and_then(|k| self.built.values.get(k)) else { return 0.0 };
        along(curve, along(&self.built.spread, percent))
    }

    // ---- where the rows are ----

    fn shown(&self) -> i32 {
        if self.props.path_item_count < 0 { self.rows } else { self.props.path_item_count.min(self.rows) }
    }

    fn have_range(&self) -> bool {
        let p = &self.props;
        p.preferred_highlight_begin <= p.preferred_highlight_end && (p.highlight_range_mode != Range::NoHighlightRange || p.snap_mode != Snap::NoSnap)
    }

    fn strict(&self) -> bool {
        self.props.highlight_range_mode == Range::StrictlyEnforceRange && self.have_range()
    }

    fn rests_on_rows(&self) -> bool {
        self.strict() || self.props.snap_mode != Snap::NoSnap
    }

    fn begin_share(&self) -> f32 {
        if self.have_range() { self.props.preferred_highlight_begin } else { 0.0 }
    }

    /// How many rows' places along from the path's start `row` is, in [0, rows).
    fn slot(&self, row: i32) -> f32 {
        let n = self.rows as f32;
        wrapped(wrapped(row as f32 + self.offset, n) + self.begin_share() * self.shown() as f32, n)
    }

    fn row_at_start(&self) -> i32 {
        if self.rows > 0 { wrapped_row((self.rows as f32 - self.offset + 0.5).floor() as i32, self.rows) } else { -1 }
    }

    /// True when it moved.
    fn put_offset(&mut self, v: f32) -> bool {
        let was = self.offset;
        self.offset = wrapped(v, self.rows as f32);
        if self.strict() && !self.to_current {
            self.current = self.row_at_start();
        }
        let moved = self.offset != was;
        self.stale |= moved;
        moved
    }

    fn stop_motion(&mut self) {
        self.motion.kind = Moving::Still;
        self.to_current = false;
    }

    fn set_offset(&mut self, v: f32) -> bool {
        self.stop_motion();
        if !self.counted {
            (self.offset, self.offset_written) = (v, true);
            return false;
        }
        self.put_offset(v)
    }

    /// Eases the offset to `offset`, the way movement_direction says; `tie` picks a way
    /// when the two are as long. At once when there is nothing to see of it.
    fn glide_to(&mut self, offset: f32, tie: i32) {
        let n = self.rows as f32;
        let mut by = wrapped(offset - self.offset, n);
        if by > 0.0 {
            let way = self.props.movement_direction;
            if way == Movement::Positive || (way == Movement::Shortest && (by > n * 0.5 || (by == n * 0.5 && tie < 0))) {
                by -= n;
            }
        }
        let px = if self.shown() > 0 { by.abs() / self.shown() as f32 * self.built.length } else { 0.0 };
        if self.props.highlight_move_duration <= 0 || px < 0.5 {
            self.motion.kind = Moving::Still;
            self.put_offset(offset);
            self.to_current = false;
            return;
        }
        self.motion = Motion { kind: Moving::Glide, from: self.offset, by, dur: self.props.highlight_move_duration as f32 * 0.001, ..Motion::default() };
    }

    /// No range is enforced and the current row changed from `was`: brought back into the
    /// preferred range (ApplyRange), or onto the path when not every row is on it. A row
    /// that went forward stops at the far end of that, one that went back, or the long way
    /// round, at the near end.
    fn bring_in(&mut self, was: i32) {
        let p = self.props;
        let shown = self.shown();
        let (low, high) = if p.highlight_range_mode == Range::ApplyRange && self.have_range() {
            (p.preferred_highlight_begin, p.preferred_highlight_end)
        } else if p.highlight_range_mode == Range::NoHighlightRange && shown < self.rows {
            (0.0, 1.0)
        } else {
            return;
        };
        if shown <= 0 || self.current < 0 {
            return;
        }
        let at = self.slot(self.current) / shown as f32;
        if at >= low - 1e-4 && at <= high + 1e-4 {
            return;
        }
        let forward = was >= 0 && wrapped_row(self.current - was, self.rows) <= self.rows / 2;
        let to = if forward { high } else { low };
        self.glide_to((to - self.begin_share()) * shown as f32 - self.current as f32, -1);
    }

    /// True when a frame is wanted.
    fn set_current_index(&mut self, row: i32) -> bool {
        if !self.counted || self.rows <= 0 {
            self.pending_current = Some(row);
            if !self.counted {
                self.current = row;
            }
            return false;
        }
        let row = wrapped_row(row, self.rows);
        if row == self.current {
            return false;
        }
        let was = self.current;
        self.stop_motion();
        self.current = row;
        self.stale = true;
        if self.strict() {
            self.to_current = true;
            // two rows are as far either way: the way the index went
            self.glide_to(-row as f32, if wrapped_row(row - was, self.rows) == 1 { -1 } else { 1 });
        } else {
            self.bring_in(was);
        }
        true
    }

    /// At rest between two places: onto the nearest, when rows rest on places.
    fn settle(&mut self) {
        if !self.rests_on_rows() || self.rows <= 0 {
            return;
        }
        let to = (self.offset + 0.5).floor();
        if (to - self.offset).abs() > 1e-4 {
            self.glide_to(to, 1);
        }
    }

    /// Thrown along the path at `speed` px/s, forwards or back. As far as Android's fling
    /// curve carries it; slowing evenly, so it can end exactly on a row.
    fn throw_by(&mut self, c: &Ctx, speed: f32, percent: f32) {
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let way: f32 = if speed < 0.0 { -1.0 } else { 1.0 };
        let px_a_row = self.built.px_per_share(percent) / self.shown().max(1) as f32;
        if !(px_a_row > 0.0) {
            return;
        }
        let fast = speed.abs();
        let next = if way > 0.0 { (self.offset + 1e-3).floor() + 1.0 } else { (self.offset - 1e-3).ceil() - 1.0 };
        let mut to = self.offset + way * fling::distance(fast, dp) / px_a_row;
        if self.props.snap_mode == Snap::SnapOneItem {
            to = next;
        } else if self.rests_on_rows() {
            to = (to + 0.5).floor();
            if way * (to - next) < 0.0 {
                to = next;
            }
        }
        let by = to - self.offset;
        // leaving at the finger's speed, unless that would crawl on for longer than a
        // fling lasts
        let dur = (2.0 * by.abs() * px_a_row / fast).min(fling::duration(fast, dp).max(0.25));
        self.motion = Motion { kind: Moving::Throw, from: self.offset, by, dur, ..Motion::default() };
    }

    /// True when a frame is wanted.
    fn step_motion(&mut self, c: &Ctx) -> bool {
        if self.motion.kind == Moving::Still {
            return false;
        }
        let m = &mut self.motion;
        if !m.clocked {
            m.t = c.dt.min(FIRST_STEP);
            (m.clock, m.clocked) = (c.time - m.t as f64, true);
        } else if c.time > m.clock + m.t as f64 {
            m.t = (c.time - m.clock) as f32;
        } else {
            m.t += c.dt; // a clock that does not move
            m.clock = c.time - m.t as f64;
        }
        let u = if m.dur > 0.0 { (m.t / m.dur).min(1.0) } else { 1.0 };
        let part = if m.kind == Moving::Glide { eased(u) } else { 1.0 - (1.0 - u) * (1.0 - u) };
        let to = m.from + m.by * part;
        self.put_offset(to);
        if u >= 1.0 {
            self.stop_motion();
            if self.strict() {
                self.current = self.row_at_start();
            }
            return false;
        }
        true
    }

    /// True when a frame is wanted.
    fn position_view_at_index(&mut self, row: i32, mode: Position) -> bool {
        if !self.counted {
            self.wanted_position = Some((row, mode));
            return false;
        }
        let shown = self.shown();
        if row < 0 || row >= self.rows || shown <= 0 {
            return false;
        }
        self.stop_motion();
        // the offset that puts `row` at the k-th of the places shown
        let lead = (self.begin_share() * shown as f32).floor();
        let at_place = |k: i32| k as f32 - lead - row as f32;
        let to = match mode {
            Position::Beginning => at_place(0),
            Position::Center => at_place(shown / 2),
            Position::End => at_place(shown - 1),
            Position::SnapPosition => -row as f32,
            Position::Visible | Position::Contain => {
                if shown >= self.rows || self.slot(row) < shown as f32 {
                    return false;
                }
                let n = self.rows as f32;
                let short_way = |offset: f32| {
                    let by = wrapped(offset - self.offset, n);
                    by.min(n - by)
                };
                let (first, last) = (at_place(0), at_place(shown - 1));
                if short_way(first) <= short_way(last) { first } else { last }
            }
        };
        self.put_offset(to)
    }

    pub(crate) fn placement_stale(&self) -> bool {
        self.stale || self.copies_stale
    }

    /// The rows counted again, every copy already dropped.
    fn recount(&mut self, now: i32) {
        let first = !self.counted;
        self.stop_motion();
        self.counted = true;
        self.rows = now.max(0);
        self.stale = true;
        self.retell = true;
        if self.rows == 0 {
            (self.current, self.offset) = (-1, 0.0);
            return;
        }
        let written = self.pending_current.take();
        self.current = if let Some(row) = written {
            wrapped_row(row, self.rows)
        } else if self.current < 0 {
            0
        } else {
            self.current.min(self.rows - 1)
        };
        if self.strict() && !(first && self.offset_written) {
            self.offset = wrapped(-self.current as f32, self.rows as f32);
        } else {
            self.offset = wrapped(self.offset, self.rows as f32);
        }
        if self.strict() {
            self.current = self.row_at_start();
        } else if written.is_some() && self.shown() > 0 {
            self.bring_in(0);
            if self.motion.kind == Moving::Glide {
                let to = self.motion.from + self.motion.by;
                self.stop_motion();
                self.offset = wrapped(to, self.rows as f32);
            }
        }
        if let Some((row, mode)) = self.wanted_position.take()
            && first
        {
            self.position_view_at_index(row, mode);
        }
    }

    /// Where the offset is after the model changed: a motion under way goes on from there.
    fn move_by_model(&mut self, offset: f32) {
        self.motion.from += offset - self.offset;
        self.offset = offset;
    }
}

impl Default for PathView {
    fn default() -> PathView {
        PathView::new()
    }
}

// ---- the tree's side ----

/// The finger.
#[derive(Clone, Copy, Debug)]
pub struct PathGrip {
    point: i32,
    /// the press, from the view's corner
    start: Vec2,
    /// where on the path the finger was
    last: f32,
}

impl Tree {
    pub fn create_path_view(&mut self) -> ItemId {
        let id = self.create(Kind::Item(Container::default()));
        if let Some(n) = self.get_mut(id) {
            n.h_mode = SizeMode::Fill;
        }
        let mut h = Handler::tap(crate::tap::TapHandler::default());
        (h.kind, h.filters, h.item_like) = (HandlerKind::Flick, true, true);
        crate::input::making::<PathGrip>();
        h.what = What::Path(PathGrip { point: -1, start: Vec2::default(), last: 0.0 });
        self.attach_handler(id, h);
        self.paths.insert(id, PathView::new());
        self.watch_placement(id); // a finger turns the path between layouts
        id
    }

    pub fn path_view(&self, id: ItemId) -> Option<&PathView> {
        self.paths.get(&id)
    }

    /// The view, to write its `path`, `props` and `delegate`.
    pub fn path_view_mut(&mut self, id: ItemId) -> Option<&mut PathView> {
        self.paths.get_mut(&id)
    }

    fn path_wants(&mut self, id: ItemId, f: impl FnOnce(&mut PathView) -> bool) {
        if self.paths.get_mut(&id).is_some_and(f) {
            self.want_next_frame();
        }
    }

    pub fn path_set_offset(&mut self, id: ItemId, v: f32) {
        self.path_wants(id, |p| p.set_offset(v));
    }

    pub fn path_set_current_index(&mut self, id: ItemId, row: i32) {
        self.path_wants(id, |p| p.set_current_index(row));
    }

    pub fn path_increment_current_index(&mut self, id: ItemId) {
        self.path_wants(id, |p| p.rows > 0 && p.set_current_index(p.current + 1));
    }

    pub fn path_decrement_current_index(&mut self, id: ItemId) {
        self.path_wants(id, |p| p.rows > 0 && p.set_current_index(p.current - 1));
    }

    pub fn path_position_view_at_index(&mut self, id: ItemId, row: i32, mode: Position) {
        self.path_wants(id, |p| p.position_view_at_index(row, mode));
    }

    /// A copy's own content changed: placed again in the next tick.
    pub fn path_copies_changed(&mut self, id: ItemId) {
        self.path_wants(id, |p| {
            p.copies_stale = true;
            true
        });
    }

    /// The row whose copy is under a point, px from the view's top-left; -1.
    pub fn path_index_at(&self, id: ItemId, px: f32, py: f32) -> i32 {
        let Some(v) = self.paths.get(&id) else { return -1 };
        let frame = self.frame(id);
        let p = Vec2::new(frame.x + px, frame.y + py);
        let (mut row, mut top) = (-1, 0.0);
        for l in v.live.iter().filter(|l| l.at >= 0.0 && l.at < 1.0) {
            let Some(n) = self.get(l.item) else { continue };
            if n.frame.contains(p) && (row < 0 || n.z >= top) {
                (row, top) = (l.row, n.z);
            }
        }
        row
    }

    /// Rebuilt when anything the path was made from changed; says whether it was.
    fn path_view_build(&mut self, id: ItemId, c: &Ctx) -> bool {
        let Some(v) = self.paths.get(&id) else { return false };
        let steps: Vec<PathStep> = v.path.entries.iter().filter_map(|e| if let PathEntry::Step(s) = *e { self.path_step(s).cloned() } else { None }).collect();
        let b = &v.built;
        if b.once && b.scale == c.scale && b.path == v.path && b.steps == steps {
            return false;
        }
        let path = v.path.clone();
        let names = path.attribute_count.max(0) as usize;
        let mut b = Built { once: true, scale: c.scale, ..Built::default() };

        let mut flat = Path::default();
        flat.set_tolerance(0.25);
        flat.move_to(Vec2::new(path.start_x, path.start_y));

        // each mark stands where the elements written before it end
        let mut set: Vec<Vec<Knot>> = vec![Vec::new(); names];
        let mut percents: Vec<Knot> = Vec::new();
        let (mut here, mut step) = (0.0, 0);
        for e in &path.entries {
            match *e {
                PathEntry::Step(s) => {
                    if self.path_step(s).is_none() {
                        continue;
                    }
                    add_path_step(&mut flat, &steps[step], c.scale, Vec2::default(), steps.get(step + 1));
                    here = b.measure(&flat);
                    step += 1;
                }
                PathEntry::Mark(m) if m.attribute < 0 => percents.push(knot(m.value, here)),
                PathEntry::Mark(m) => {
                    if let Some(curve) = set.get_mut(m.attribute as usize) {
                        curve.push(knot(here, m.value));
                    }
                }
            }
        }
        b.length = b.measure(&flat);
        b.closed = b.length > 0.0 && distance(b.pts[0], b.pts[b.pts.len() - 1]) < 0.01;

        for marks in set {
            let written = marks.first().is_some_and(|k| k.x <= 0.0);
            let first = if written { marks[0].y } else { 0.0 };
            let mut curve = if written { Vec::new() } else { vec![knot(0.0, 0.0)] };
            curve.extend(marks);
            if curve.last().is_some_and(|k| k.x < b.length) {
                curve.push(knot(b.length, first));
            }
            b.values.push(curve);
        }

        let mut spread = vec![knot(0.0, 0.0)];
        let mut most = 0.0;
        for p in percents {
            most = p.x.max(most).min(1.0);
            spread.push(knot(most, p.y));
        }
        if most < 1.0 {
            spread.push(knot(1.0, b.length));
        }
        b.spread = spread;
        b.path = path;
        b.steps = steps;
        if let Some(v) = self.paths.get_mut(&id) {
            v.built = b;
        }
        true
    }

    fn path_basis(&self, id: ItemId) -> Basis {
        let Some(v) = self.paths.get(&id) else { return Basis::default() };
        let (frame, mirror, inherit) = self.get(id).map_or((Rect::default(), false, false), |n| (n.frame, n.pass_mirror, n.pass_inherit));
        Basis { frame, offset: v.offset, highlight: v.hl_at, rows: v.rows, current: v.current, props: v.props, layout_gen: self.layout_generation(), mirror, inherit }
    }
}

// ---- what calls the screen ----

fn pv(cx: &mut Cx, id: ItemId) -> &mut PathView {
    cx.tree.paths.get_mut(&id).expect("a PathView is alive while it is being placed")
}

fn ask(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, call: ViewCall) -> ViewCall {
    let Some(fire) = pv(cx, id).delegate.fire else { return call };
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

fn unchild(cx: &mut Cx, id: ItemId, item: ItemId) {
    let mut had = false;
    if let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
        let n = kids.len();
        rdil_core::vecmap::remove_all(kids, item);
        had = kids.len() != n;
    }
    if had {
        cx.tree.repaint(id);
    }
}

fn make_copy(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> Option<CopyKey> {
    let ViewCall::Make { out: Some((copy, item)), .. } = ask(cx, d, id, ViewCall::Make { row, out: None }) else { return None };
    let v = pv(cx, id);
    let at = v.live.partition_point(|l| l.row < row);
    v.live.insert(at, Live { row, copy, item, at: -1.0 });
    Some(copy)
}

/// The copy for `row`, made now if it has none (DelegateModel.create()). None beyond
/// the rows.
pub fn keep_copy(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, row: i32) -> Option<CopyKey> {
    let v = cx.tree.paths.get(&id)?;
    if row < 0 || row >= v.rows {
        return None;
    }
    if let Some(have) = v.copy_at(row) {
        return Some(have);
    }
    let copy = make_copy(cx, d, id, row);
    pv(cx, id).stale = true; // placed with the others in the next tick
    cx.tree.want_next_frame();
    copy
}

fn release(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: usize) {
    let l = pv(cx, id).live.remove(at);
    unchild(cx, id, l.item);
    ask(cx, d, id, ViewCall::Drop { copy: l.copy });
}

/// Every copy dropped and the rows counted again.
fn restart(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    while let Some(n) = cx.tree.paths.get(&id).map(|v| v.live.len()).filter(|&n| n > 0) {
        release(cx, &mut *d, id, n - 1);
    }
    pv(cx, id).recount(now);
    cx.tree.want_next_frame();
}

fn tell_changed(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, op: &ModelOp) {
    let told: Vec<CopyKey> = pv(cx, id).live.iter().filter(|l| l.row >= op.first && l.row <= op.last).map(|l| l.copy).collect();
    for copy in told {
        ask(cx, &mut *d, id, ViewCall::Changed { copy, fields: op.fields });
    }
}

/// Every copy's row through `after`, the screen told of those that moved.
fn renumber(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, after: impl Fn(i32) -> i32) {
    let mut told = Vec::new();
    let v = pv(cx, id);
    for l in &mut v.live {
        let row = after(l.row);
        if row != l.row {
            l.row = row;
            told.push((l.copy, row));
        }
    }
    v.live.sort_by_key(|l| l.row);
    for (copy, row) in told {
        ask(cx, &mut *d, id, ViewCall::Index { copy, row });
    }
}

/// What changed, in order, since the last time; `now` is how many rows the model has after
/// all of it. The current row stays current, and rows shown stay put where they can.
pub fn model_ops(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, ops: &[ModelOp], now: i32) {
    let Some(v) = cx.tree.paths.get(&id) else { return };
    if !v.counted || v.rows == 0 || now <= 0 {
        return restart(cx, d, id, now);
    }
    if ops.iter().all(|op| op.kind == ModelOpKind::Change) {
        for op in ops {
            tell_changed(cx, &mut *d, id, op);
        }
        pv(cx, id).copies_stale = true;
        cx.tree.want_next_frame();
        return;
    }

    // The row whose place is to stay: the current one, or, when it does not show, the one
    // at the path's start. `from_place` is how far from that start it is, the short way.
    let (mut count, mut current) = (v.rows, v.current);
    let mut anchor = if v.on_path(current) { current } else { v.row_at_start() };
    let mut from_place = wrapped(anchor as f32 + v.offset, count as f32);
    if from_place > count as f32 * 0.5 {
        from_place -= count as f32;
    }

    for op in ops {
        let k = op.last - op.first + 1;
        match op.kind {
            ModelOpKind::Insert => {
                if op.first < 0 || op.first > count || k <= 0 {
                    return restart(cx, d, id, now);
                }
                let after = |r: i32| if r >= op.first { r + k } else { r };
                renumber(cx, &mut *d, id, after);
                (anchor, current, count) = (after(anchor), after(current), count + k);
            }
            ModelOpKind::Remove => {
                if op.first < 0 || op.last >= count || k <= 0 {
                    return restart(cx, d, id, now);
                }
                for i in (0..pv(cx, id).live.len()).rev() {
                    let row = pv(cx, id).live[i].row;
                    if row >= op.first && row <= op.last {
                        release(cx, &mut *d, id, i);
                    }
                }
                renumber(cx, &mut *d, id, |r| if r > op.last { r - k } else { r });
                count -= k;
                // a removed row's place is the row's that takes its number
                let after = |r: i32| {
                    if r > op.last {
                        r - k
                    } else if r >= op.first {
                        op.first.min(count - 1).max(0)
                    } else {
                        r
                    }
                };
                (anchor, current) = (after(anchor), after(current));
            }
            ModelOpKind::Move => {
                if op.first < 0 || op.last >= count || k <= 0 || op.to < 0 || op.to + k > count {
                    return restart(cx, d, id, now);
                }
                let after = |mut r: i32| {
                    if r >= op.first && r <= op.last {
                        return op.to + (r - op.first);
                    }
                    if r > op.last {
                        r -= k;
                    }
                    if r >= op.to { r + k } else { r }
                };
                renumber(cx, &mut *d, id, after);
                (anchor, current) = (after(anchor), after(current));
            }
            ModelOpKind::Change => tell_changed(cx, &mut *d, id, op),
            ModelOpKind::Reset => return restart(cx, d, id, now),
        }
    }
    if count != now || count <= 0 {
        return restart(cx, d, id, now);
    }

    let v = pv(cx, id);
    v.rows = count;
    v.current = current;
    if v.strict() && v.motion.kind == Moving::Still && !v.dragging {
        v.move_by_model(wrapped(-current as f32, count as f32));
    } else {
        v.move_by_model(wrapped(from_place - anchor as f32, count as f32));
    }
    v.stale = true;
    v.retell = true;
    cx.tree.want_next_frame();
}

/// A count on its own, growing or shrinking at the end.
pub fn set_count(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, now: i32) {
    let now = now.max(0);
    let Some(v) = cx.tree.paths.get(&id) else { return };
    let (counted, rows) = (v.counted, v.rows);
    if !counted || rows == 0 || now == 0 {
        if !counted || now != rows {
            restart(cx, d, id, now);
        }
    } else if now > rows {
        model_ops(cx, d, id, &[ModelOp::insert(rows, now - 1)], now);
    } else if now < rows {
        model_ops(cx, d, id, &[ModelOp::remove(now, rows - 1)], now);
    }
}

// ---- placing ----

/// `item` at its own size, centred on the path at `percent`.
fn centre(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx, item: ItemId, percent: f32) {
    let Some((frame, mirror, inherit)) = cx.tree.get(id).map(|n| (n.frame, n.pass_mirror, n.pass_inherit)) else { return };
    if let Some(n) = cx.tree.get_mut(item) {
        n.resolve_mirror(mirror, inherit);
    }
    let s = cx.tree.measure(item, c, Constraints::default());
    let p = pv(cx, id).point_at(percent);
    Tree::arrange_to(cx, item, c, Rect { x: frame.x + p.x - s.w * 0.5, y: frame.y + p.y - s.h * 0.5, w: s.w, h: s.h }, d);
}

/// Placed again with nothing the placement depends on changed: only the copies whose
/// content changed are arranged, each on its own point, where a new size moves nothing
/// else. False when everything is wanted.
fn touch_up(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) -> bool {
    // asked every time: a full placement clears it as well
    let own = cx.tree.get_mut(id).is_some_and(|n| n.take_relayout_self());
    let v = pv(cx, id);
    if own || !v.placed_once || v.stale || v.retell || !cx.tree.incremental_layout() {
        return false;
    }
    if cx.tree.path_view_build(id, c) {
        pv(cx, id).retell = true; // place() finds it built already
        return false;
    }
    if cx.tree.path_basis(id) != pv(cx, id).placed {
        return false;
    }
    for i in 0..pv(cx, id).live.len() {
        let l = pv(cx, id).live[i];
        if l.at >= 0.0 && l.at < 1.0 && cx.tree.get(l.item).is_some_and(|n| n.layout_marked()) {
            centre(cx, &mut *d, id, c, l.item, l.at);
        }
    }
    pv(cx, id).copies_stale = false;
    true
}

fn place(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if !pv(cx, id).counted {
        let n = count_rows(cx, &mut *d, id);
        restart(cx, &mut *d, id, n);
    }
    if let Some(n) = cx.tree.get_mut(id) {
        n.take_relayout_self();
    }
    let path_changed = cx.tree.path_view_build(id, c);
    let before: Vec<ItemId> = cx.tree.get(id).map_or_else(Vec::new, |n| n.kids().to_vec());
    let v = pv(cx, id);
    v.stale = false;
    v.copies_stale = false;
    v.placed_once = true;
    let retell = v.retell || path_changed || v.current != v.placed.current;
    v.retell = false;

    // The rows wanted: those on the path, and the cache's, half before its start and half
    // past its end.
    let shown = v.shown();
    let mut wanted = Vec::new();
    if shown > 0 {
        let cache = v.props.cache_item_count.max(0);
        let before_start = (cache + 1) / 2;
        let shift = v.offset + v.begin_share() * shown as f32;
        let whole = (shift + 1e-4).floor();
        let part = shift - whole;
        let total = v.rows.min(shown + cache).min(MOST_COPIES) as usize;
        for j in -before_start..-before_start + v.rows {
            if wanted.len() >= total {
                break;
            }
            if j as f32 + part < (shown + cache - before_start) as f32 - 1e-4 {
                wanted.push(wrapped_row(j - whole as i32, v.rows));
            }
        }
        wanted.sort_unstable();
    }
    for i in (0..pv(cx, id).live.len()).rev() {
        let row = pv(cx, id).live[i].row;
        if wanted.binary_search(&row).is_ok() {
            continue;
        }
        let kept = pv(cx, id).delegate.persisted && matches!(ask(cx, &mut *d, id, ViewCall::Persisted { row, out_kept: false }), ViewCall::Persisted { out_kept: true, .. });
        if !kept {
            release(cx, &mut *d, id, i);
        }
    }
    for row in wanted {
        if pv(cx, id).live_index(row).is_none() {
            make_copy(cx, &mut *d, id, row);
        }
    }

    // The highlight: at the range's start when it is enforced, else on its way to the
    // current row.
    let v = pv(cx, id);
    if v.current != v.hl_row {
        v.hl_t = if v.hl_row < 0 || v.props.highlight_move_duration <= 0 { 1.0 } else { 0.0 };
        v.hl_from = v.hl_at;
        v.hl_row = v.current;
        if v.hl_t < 1.0 {
            cx.tree.want_next_frame();
        }
    }
    let v = pv(cx, id);
    let lit = v.props.highlight.filter(|_| v.current >= 0 && shown > 0);
    if lit.is_some() {
        v.hl_at = if v.strict() {
            v.begin_share()
        } else {
            let to = v.slot(v.current) / shown as f32;
            if v.hl_t >= 1.0 { to } else { v.hl_from + (to - v.hl_from) * eased(v.hl_t) }
        };
    }

    if let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
        kids.clear();
    }
    let adopt = |cx: &mut Cx, item: ItemId, shows: bool| {
        if let Some(n) = cx.tree.get_mut(item) {
            n.parent = Some(id);
        }
        if shows && let Some(kids) = cx.tree.get_mut(id).and_then(|n| n.kids_mut()) {
            kids.push(item);
        }
    };
    if let Some(h) = lit {
        adopt(cx, h, true);
        let at = pv(cx, id).hl_at;
        centre(cx, &mut *d, id, c, h, at);
    }
    for i in 0..pv(cx, id).live.len() {
        let v = pv(cx, id);
        let at = if shown > 0 { v.slot(v.live[i].row) / shown as f32 } else { 1.0 };
        let tell = retell || at != v.live[i].at;
        v.live[i].at = at;
        let (l, placed) = (v.live[i], v.delegate.placed);
        adopt(cx, l.item, at < 1.0);
        if tell && placed {
            ask(cx, &mut *d, id, ViewCall::Placed { copy: l.copy });
        }
        if at < 1.0 {
            centre(cx, &mut *d, id, c, l.item, at);
        }
    }
    if cx.tree.get(id).is_some_and(|n| n.kids() != &before[..]) {
        cx.tree.repaint(id);
    }
    let basis = cx.tree.path_basis(id);
    pv(cx, id).placed = basis;
}

fn place_or_touch_up(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if !touch_up(cx, &mut *d, id, c) {
        place(cx, d, id, c);
    }
}

/// PathView::arrange.
pub(crate) fn arrange(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx, final_rect: Rect) {
    if let Some(n) = cx.tree.get_mut(id) {
        n.frame = final_rect;
    }
    place_or_touch_up(cx, d, id, c);
}

/// The top of its paint: rows that changed after this frame's tick are placed first.
pub(crate) fn before_paint(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    let stale = cx.tree.paths.get(&id).is_some_and(|v| v.placed_once && v.placement_stale());
    if stale && cx.tree.get(id).is_some_and(|n| n.visible) {
        place_or_touch_up(cx, d, id, c);
    }
}

/// Its tick, before its children's.
pub(crate) fn tick(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    let Some(v) = cx.tree.paths.get(&id) else { return };
    if !v.counted && v.delegate.fire.is_some() {
        let n = count_rows(cx, &mut *d, id);
        restart(cx, &mut *d, id, n);
    }
    let v = pv(cx, id);
    let mut wants = v.step_motion(c);
    // An unenforced highlight's way to the current row (place() sets it off), no further in
    // a frame than at 30 Hz: the frame after an idle spell has the whole spell for its dt.
    if v.hl_t < 1.0 {
        v.hl_t = (v.hl_t + c.dt.min(FIRST_STEP) * 1000.0 / v.props.highlight_move_duration.max(1) as f32).min(1.0);
        if v.props.highlight.is_some() && !v.strict() {
            v.stale = true;
            wants = true;
        }
    }
    let replace = v.placed_once && v.placement_stale();
    if wants {
        cx.tree.want_next_frame();
    }
    if replace {
        place_or_touch_up(cx, d, id, c);
    }
}

// ---- the finger ----

fn grip(cx: &mut Cx, h: HandlerId) -> Option<&mut PathGrip> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Path(g) => Some(g),
        _ => None,
    }
}

/// A screen point from the view's corner.
fn local(cx: &Cx, id: ItemId, screen: Vec2) -> Vec2 {
    let (p, frame) = (cx.tree.to_local(id, screen), cx.tree.frame(id));
    Vec2::new(p.x - frame.x, p.y - frame.y)
}

/// A drag under way keeps its finger.
pub(crate) fn approves_takeover(tree: &Tree, item: Option<ItemId>) -> bool {
    !item.and_then(|i| tree.paths.get(&i)).is_some_and(|v| v.dragging)
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(id) = cx.tree.handler(h).and_then(|x| x.parent) else { return };
    if grip(cx, h).is_none_or(|g| g.point >= 0) {
        return;
    }
    let Some(v) = cx.tree.paths.get(&id) else { return };
    if !v.props.interactive || v.rows <= 0 || !(v.built.length > 0.0) {
        return;
    }
    let at = local(cx, id, p.pos);
    let (share, off) = v.built.nearest(at);
    let caught = v.flicking();
    if !caught && cx.tree.path_index_at(id, at.x, at.y) < 0 && !(off <= v.props.drag_margin) {
        return;
    }
    if let Some(g) = grip(cx, h) {
        *g = PathGrip { point: p.id, start: at, last: share };
    }
    let v = pv(cx, id);
    v.stop_motion();
    if v.strict() {
        v.current = v.row_at_start();
    }
    // a press that catches a throw is the view's, not the row's under it
    if caught && grab_exclusive(cx, d, h, c, pi) {
        pv(cx, id).dragging = true;
    } else {
        cx.tree.input.points[pi].grab_passive(h);
    }
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(g) = grip(cx, h).map(|g| *g) else { return };
    if p.id != g.point {
        return;
    }
    let Some(id) = cx.tree.handler(h).and_then(|x| x.parent) else { return };
    if !cx.tree.paths.contains_key(&id) {
        return;
    }
    match hook {
        Hook::Move => {
            let at = local(cx, id, p.pos);
            if !pv(cx, id).dragging {
                let (dx, dy) = (at.x - g.start.x, at.y - g.start.y);
                if dx.hypot(dy) <= drag_threshold(c) {
                    return;
                }
                // mostly along the path, or it is someone else's: a list round it
                let b = &pv(cx, id).built;
                let way = b.tangent(b.nearest(g.start).0);
                if (dx * way.x + dy * way.y).abs() < (dx * way.y - dy * way.x).abs() {
                    return;
                }
                if !grab_exclusive(cx, d, h, c, pi) {
                    return;
                }
                let v = pv(cx, id);
                v.stop_motion();
                v.dragging = true;
                let share = v.built.nearest(at).0;
                if let Some(g) = grip(cx, h) {
                    g.last = share;
                }
                return;
            }
            if p.exclusive != Some(h) {
                return;
            }
            let v = pv(cx, id);
            let now = v.built.nearest(at).0;
            let mut by = now - g.last;
            if v.built.closed {
                by -= (by + 0.5).floor();
            }
            let moved = v.put_offset(v.offset + by * v.shown() as f32);
            if let Some(g) = grip(cx, h) {
                g.last = now;
            }
            if moved {
                cx.tree.want_next_frame();
            }
        }
        Hook::Release => {
            if let Some(g) = grip(cx, h) {
                g.point = -1;
            }
            let (a, b) = (local(cx, id, p.pos), local(cx, id, Vec2::new(p.pos.x + p.velocity.x, p.pos.y + p.velocity.y)));
            let v = pv(cx, id);
            if !v.dragging || p.exclusive != Some(h) {
                v.dragging = false;
                // a tap that made a row current has set the view going already
                if v.motion.kind == Moving::Still {
                    v.settle();
                }
            } else {
                v.dragging = false;
                let way = v.built.tangent(g.last);
                let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
                let most = v.props.maximum_flick_velocity * dp;
                let speed = ((b.x - a.x) * way.x + (b.y - a.y) * way.y).max(-most).min(most);
                if speed.abs() > fling::MIN_VELOCITY * dp {
                    v.throw_by(c, speed, g.last);
                } else {
                    v.settle();
                }
            }
            if pv(cx, id).moving() {
                cx.tree.want_next_frame();
            }
        }
        Hook::Cancel => {
            if let Some(g) = grip(cx, h) {
                g.point = -1;
            }
            let v = pv(cx, id);
            v.dragging = false;
            v.settle();
            if v.moving() {
                cx.tree.want_next_frame();
            }
        }
        Hook::Hold => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Fire;
    use crate::shapes::StepKind;

    #[test]
    fn rows_are_spread_along_the_path_and_read_its_attributes() {
        let mut cx = Cx::manual();
        let id = cx.tree.create_path_view();
        let line = cx.tree.new_path_step(StepKind::Line);
        cx.tree.path_step_mut(line).unwrap().x = 100.0;
        let v = cx.tree.path_view_mut(id).unwrap();
        v.path = ViewPath { start_x: 0.0, start_y: 0.0, attribute_count: 1, entries: vec![PathEntry::Step(line), PathEntry::Mark(PathMark { attribute: 0, value: 8.0 })] };
        v.delegate.fire = Some(Fire { owner: 1, index: 0 });
        let mut next = 0;
        let mut d = |cx: &mut Cx, _: Fire, a: &mut Args| {
            let Args::View(call) = a else { return };
            match &mut **call {
                ViewCall::Count { out_rows } => *out_rows = 4,
                ViewCall::Make { out, .. } => {
                    let item = cx.tree.create(Kind::Rectangle(Container::default()));
                    let n = cx.tree.n(item);
                    (n.w_mode, n.h_mode, n.w_off, n.h_off) = (SizeMode::Affine, SizeMode::Affine, 10.0, 10.0);
                    next += 1;
                    *out = Some((next, item));
                }
                _ => {}
            }
        };
        let c = Ctx::default();
        Tree::layout_root(&mut cx, id, &c, Rect { x: 0.0, y: 0.0, w: 200.0, h: 100.0 }, &mut d);
        let v = cx.tree.path_view(id).unwrap();
        assert_eq!((v.live_count(), v.path_length()), (4, 100.0));
        assert_eq!(cx.tree.frame(v.item_at_index(1).unwrap()).x, 20.0);
        assert_eq!(v.attribute(2, 0), 4.0);
        cx.tree.path_set_offset(id, 1.0);
        assert_eq!(cx.tree.path_view(id).unwrap().current_index(), 3);
    }
}
