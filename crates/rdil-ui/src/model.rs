//! Models: the notices, and the queue a repeated block follows a model through
//! (dil_model.h, dil_model.cpp).
//!
//! A model says what changed after it has changed, with inclusive ranges: rows
//! `first..=last` inserted, removed, changed (and which fields), moved to `to` -- where the
//! first of them is once they have moved -- or everything reset. Nothing rebuilds anything
//! when told: the notice is written down, and the frame applies what was written at a
//! point where no handler is running. So a delegate's own button can remove its row: the
//! delegate goes away after its handler has returned.
//!
//! DIL registers each follower with the model by pointer, and the model calls it. Here the
//! model keeps a log of its notices ([`ModelLog`]) and a follower ([`ModelQueue`]) keeps its
//! place in it, reading what is new at the top of the frame (D34): the same notices, in
//! the same order, merged and folded by the same rules.

use crate::Cx;
use crate::generated::Wake;
use rdil_core::Idx;
use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

/// Every field of a row, for a change that does not say.
pub const ALL_FIELDS: u64 = !0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelOpKind {
    Insert,
    Remove,
    Move,
    Change,
    #[default]
    Reset,
}

/// One change, as a queue keeps it until the frame applies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelOp {
    pub kind: ModelOpKind,
    pub first: i32,
    pub last: i32,
    pub to: i32,
    pub fields: u64,
}

impl Default for ModelOp {
    fn default() -> ModelOp {
        ModelOp { kind: ModelOpKind::Reset, first: 0, last: -1, to: 0, fields: 0 }
    }
}

impl ModelOp {
    pub fn insert(first: i32, last: i32) -> ModelOp {
        ModelOp { kind: ModelOpKind::Insert, first, last, ..ModelOp::default() }
    }
    pub fn remove(first: i32, last: i32) -> ModelOp {
        ModelOp { kind: ModelOpKind::Remove, first, last, ..ModelOp::default() }
    }
    pub fn mv(first: i32, last: i32, to: i32) -> ModelOp {
        ModelOp { kind: ModelOpKind::Move, first, last, to, ..ModelOp::default() }
    }
    pub fn change(first: i32, last: i32, fields: u64) -> ModelOp {
        ModelOp { kind: ModelOpKind::Change, first, last, fields, ..ModelOp::default() }
    }
    pub fn reset() -> ModelOp {
        ModelOp::default()
    }
}

/// How many notices a log keeps for followers that have not read them yet. One further
/// behind than that starts again, as from a reset.
const KEEP: usize = 4096;

/// What a model has said (DIL's ModelBase): every notice, numbered from when the model was
/// made, and a revision that moves with each -- what reads a model outside a delegate, its
/// count in a binding, compares that once a frame.
#[derive(Clone, Debug, Default)]
pub struct ModelLog {
    revision: u32,
    /// the number of the first notice kept
    base: u64,
    ops: Vec<ModelOp>,
}

impl ModelLog {
    pub fn new() -> ModelLog {
        ModelLog::default()
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// The number the next notice will have: where a follower that has read everything is.
    pub fn end(&self) -> u64 {
        self.base + self.ops.len() as u64
    }

    /// The notices from number `from` on, or None when some of them are no longer kept.
    pub fn since(&self, from: u64) -> Option<&[ModelOp]> {
        if from < self.base {
            return None;
        }
        self.ops.get((from - self.base) as usize..)
    }

    fn say(&mut self, op: ModelOp) {
        self.revision = self.revision.wrapping_add(1);
        if self.ops.len() >= 2 * KEEP {
            self.ops.drain(..KEEP);
            self.base += KEEP as u64;
        }
        self.ops.push(op);
    }

    // After the change, with inclusive ranges. A range that is empty (last < first) says
    // nothing.
    pub fn inserted(&mut self, first: i32, last: i32) {
        if last >= first {
            self.say(ModelOp::insert(first, last));
        }
    }
    pub fn removed(&mut self, first: i32, last: i32) {
        if last >= first {
            self.say(ModelOp::remove(first, last));
        }
    }
    pub fn moved(&mut self, first: i32, last: i32, to: i32) {
        if last >= first && to != first {
            self.say(ModelOp::mv(first, last, to));
        }
    }
    pub fn changed(&mut self, first: i32, last: i32, fields: u64) {
        if last >= first && fields != 0 {
            self.say(ModelOp::change(first, last, fields));
        }
    }
    pub fn reset(&mut self) {
        self.say(ModelOp::reset());
    }
}

/// Past this many notices a frame, one reset replaces them all. Notices that merge count
/// once, so only a burst of scattered ones gets here.
const FOLD_AT: usize = 4096;

/// What a repeated block or a view follows its model through. It reads each notice the
/// model has logged, keeps it until the frame is ready for it, and marks its holder awake.
/// Following a different model -- or a model going away -- is written down as a reset.
///
/// A long run of notices is folded into one reset: past a point, starting again is cheaper
/// than replaying each one. A run of changes only is folded into one change over all their
/// rows instead: nothing moved, so a view keeps its selection and current row.
#[derive(Debug, Default)]
pub struct ModelQueue {
    /// which model, by whatever names it (0: none)
    following: u64,
    /// the number of the next notice of its log to read
    seen: u64,
    ops: Vec<ModelOp>,
    folded: u32,
    /// Its holder's: a notice marks it, so a component at rest reads the queue in its next
    /// recompute.
    wake: Option<Rc<Wake>>,
}

impl ModelQueue {
    pub fn new(wake: Rc<Wake>) -> ModelQueue {
        ModelQueue { wake: Some(wake), ..ModelQueue::default() }
    }

    /// Follows the model named `id` (0: none), whose log is `log`. A model other than the
    /// one followed so far queues a reset and says so; the same one does nothing.
    pub fn follow(&mut self, id: u64, log: Option<&ModelLog>) -> bool {
        if id == self.following {
            return false;
        }
        self.following = id;
        self.seen = log.map_or(0, |l| l.end());
        self.push(ModelOp::reset());
        true
    }

    /// The model it follows is gone: it has no rows from now on.
    pub fn gone(&mut self) {
        if self.following != 0 {
            self.following = 0;
            self.push(ModelOp::reset());
        }
    }

    pub fn following(&self) -> u64 {
        self.following
    }

    /// Whether the model has said anything this queue has not read.
    pub fn behind(&self, log: &ModelLog) -> bool {
        self.following != 0 && self.seen != log.end()
    }

    /// Reads what the model has said since the last look.
    pub fn pull(&mut self, log: &ModelLog) {
        if self.following == 0 || self.seen == log.end() {
            return;
        }
        match log.since(self.seen) {
            Some(ops) => {
                for op in ops {
                    self.push(*op);
                }
            }
            // further behind than the log keeps: as from a reset
            None => self.push(ModelOp::reset()),
        }
        self.seen = log.end();
    }

    pub fn pending(&self) -> bool {
        !self.ops.is_empty()
    }

    /// Hands over what was queued and empties the queue.
    pub fn take(&mut self) -> Vec<ModelOp> {
        std::mem::take(&mut self.ops)
    }

    pub fn ops(&self) -> &[ModelOp] {
        &self.ops
    }

    pub fn clear(&mut self) {
        self.ops.clear();
    }

    /// For tests and the inspector: notices folded into a reset.
    pub fn folded(&self) -> u32 {
        self.folded
    }

    fn push(&mut self, op: ModelOp) {
        if let Some(w) = &self.wake {
            w.mark();
        }
        if self.ops.last().is_some_and(|b| b.kind == ModelOpKind::Reset) {
            return; // whatever follows a reset is part of it
        }
        if op.kind != ModelOpKind::Reset
            && let Some(b) = self.ops.last_mut()
            && merge(b, &op)
        {
            return;
        }
        // Past the point, a burst of changes only -- rows drawn again, none come, gone or
        // moved -- is one change over all of them: the rows are where they were, so what
        // is selected and the current row stay.
        if op.kind == ModelOpKind::Change && self.ops.len() >= FOLD_AT {
            let mut all = op;
            let mut only_changes = true;
            for b in &self.ops {
                if b.kind != ModelOpKind::Change {
                    only_changes = false;
                    break;
                }
                all.first = all.first.min(b.first);
                all.last = all.last.max(b.last);
                all.fields |= b.fields;
            }
            if only_changes {
                self.folded += self.ops.len() as u32;
                self.ops.clear();
                self.ops.push(all);
                return;
            }
        }
        if op.kind == ModelOpKind::Reset || self.ops.len() >= FOLD_AT {
            if op.kind != ModelOpKind::Reset {
                self.folded += 1;
            }
            self.ops.clear();
            self.ops.push(ModelOp::reset());
            return;
        }
        self.ops.push(op);
    }
}

/// Whether `op`, coming right after `b`, can be written into `b`: the two say the same as
/// one notice would.
fn merge(b: &mut ModelOp, op: &ModelOp) -> bool {
    let k = op.last - op.first + 1;
    if b.kind != op.kind || k <= 0 {
        return false;
    }
    match op.kind {
        // Touching or overlapping rows: what a model editing row after row in a loop sends.
        ModelOpKind::Change => {
            if op.first <= b.last + 1 && op.last >= b.first - 1 {
                b.first = b.first.min(op.first);
                b.last = b.last.max(op.last);
                b.fields |= op.fields;
                return true;
            }
            false
        }
        // Rows inserted among, or right after, the rows `b` inserted: appending one at a
        // time, or inserting one at a time at the same place.
        ModelOpKind::Insert => {
            if op.first >= b.first && op.first <= b.last + 1 {
                b.last += k;
                return true;
            }
            false
        }
        // Rows removed where `b`'s removal closed up, or just before it -- removing one at
        // a time at the same index, or walking backwards. In the rows before `b`, that is
        // one run starting at op.first.
        ModelOpKind::Remove => {
            if op.first <= b.first && b.first <= op.last + 1 {
                let total = (b.last - b.first + 1) + k;
                b.first = op.first;
                b.last = op.first + total - 1;
                return true;
            }
            false
        }
        _ => false,
    }
}

/// What a block's copies are after a queued change: `op` applied to `v`, making with
/// `make(index)` and letting go with `drop(copy)`. False when the op does not fit the
/// vector, which means the notices were wrong and the caller should start again.
pub fn apply_op<T>(v: &mut Vec<T>, op: &ModelOp, mut make: impl FnMut(i32) -> T, mut drop: impl FnMut(T)) -> bool {
    let n = v.len() as i32;
    match op.kind {
        ModelOpKind::Insert => {
            if op.first < 0 || op.first > n || op.last < op.first {
                return false;
            }
            let k = op.last - op.first + 1;
            let made: Vec<T> = (0..k).map(|i| make(op.first + i)).collect();
            let at = op.first as usize;
            v.splice(at..at, made);
            true
        }
        ModelOpKind::Remove => {
            if op.first < 0 || op.last >= n || op.last < op.first {
                return false;
            }
            for x in v.drain(op.first as usize..=op.last as usize) {
                drop(x);
            }
            true
        }
        ModelOpKind::Move => {
            let k = op.last - op.first + 1;
            if op.first < 0 || op.last >= n || k <= 0 || op.to < 0 || op.to + k > n {
                return false;
            }
            let part: Vec<T> = v.drain(op.first as usize..=op.last as usize).collect();
            let to = op.to as usize;
            v.splice(to..to, part);
            true
        }
        _ => true,
    }
}

/// Row `i` of a list, or a default row when there is no row `i`: what a delegate reads in
/// the moment between a model shrinking and the frame that removes the delegate.
pub fn row_at<T: Clone + Default>(rows: &[T], i: i32) -> T {
    usize::try_from(i).ok().and_then(|i| rows.get(i)).cloned().unwrap_or_default()
}

// ---- the models themselves ----

/// Rows something else owns and can count: what a repeated block or a view shows. Native
/// code writes one of its own (rows out of a database, a file listing) or uses
/// [`VecModel`]; it is kept in the [`Cx`] and named by a [`ModelId`] (D34).
pub trait Model<Row>: 'static {
    fn count(&self) -> i32;
    /// `i` is in 0..count(): what asks checks before it does.
    fn row(&self, i: i32) -> &Row;
}

/// A model with its own type still reachable, for what changes it.
trait ModelDyn<Row>: Model<Row> {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn as_any(&self) -> &dyn Any;
}

impl<Row: 'static, M: Model<Row>> ModelDyn<Row> for M {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// One model in the context: its rows, behind its row type, and what it has said.
pub struct ModelEntry {
    pub(crate) log: ModelLog,
    /// a `Box<dyn ModelDyn<Row>>`; nothing for a proxy
    rows: Box<dyn Any>,
    /// a SortFilterModel's (sortfilter.rs): its rows are its source's
    pub(crate) proxy: Option<Box<crate::sortfilter::Proxy>>,
    /// a DelegateModel's (groupmodel.rs)
    pub(crate) group: Option<Box<crate::groupmodel::GroupProxy>>,
    /// a TreeView's rows (treeproxy.rs), which keep their own log
    pub(crate) tree: Option<Box<dyn crate::treeproxy::TreeEntry>>,
}

impl std::fmt::Debug for ModelEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelEntry").field("log", &self.log).finish()
    }
}

/// A model of the context, by its row type. What a `property model<Row>` holds (none:
/// `Option<ModelId<Row>>`), and what native code keeps to change the model through.
pub struct ModelId<Row> {
    idx: Idx<ModelEntry>,
    _row: PhantomData<fn() -> Row>,
}

impl<Row> Clone for ModelId<Row> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<Row> Copy for ModelId<Row> {}
impl<Row> PartialEq for ModelId<Row> {
    fn eq(&self, o: &Self) -> bool {
        self.idx == o.idx
    }
}
impl<Row> Eq for ModelId<Row> {}
impl<Row> std::fmt::Debug for ModelId<Row> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ModelId({:#x})", self.idx.to_bits())
    }
}

impl<Row> ModelId<Row> {
    pub(crate) fn idx(self) -> Idx<ModelEntry> {
        self.idx
    }

    pub(crate) fn from_idx(idx: Idx<ModelEntry>) -> ModelId<Row> {
        ModelId { idx, _row: PhantomData }
    }

    /// What a [`ModelQueue`] follows it as: never 0, which is "no model".
    pub fn name(self) -> u64 {
        self.idx.to_bits().wrapping_add(1)
    }
}

/// What a queue follows a model property's value as (0: none).
pub fn model_name<Row>(m: Option<ModelId<Row>>) -> u64 {
    m.map_or(0, |m| m.name())
}

impl Cx {
    /// Puts a model in the context's keeping and says what to call it by.
    pub fn add_model<Row: 'static, M: Model<Row>>(&mut self, m: M) -> ModelId<Row> {
        let rows: Box<dyn ModelDyn<Row>> = Box::new(m);
        ModelId { idx: self.models.insert(ModelEntry { log: ModelLog::new(), rows: Box::new(rows), proxy: None, group: None, tree: None }), _row: PhantomData }
    }

    /// A proxy's entry: no rows of its own.
    pub(crate) fn add_proxy<Row>(&mut self) -> ModelId<Row> {
        let proxy = Some(Box::default());
        ModelId { idx: self.models.insert(ModelEntry { log: ModelLog::new(), rows: Box::new(()), proxy, group: None, tree: None }), _row: PhantomData }
    }

    /// A DelegateModel's entry.
    pub(crate) fn add_group_proxy<Row>(&mut self) -> ModelId<Row> {
        let group = Some(Box::default());
        ModelId { idx: self.models.insert(ModelEntry { log: ModelLog::new(), rows: Box::new(()), proxy: None, group, tree: None }), _row: PhantomData }
    }

    /// A tree's rows' entry.
    pub(crate) fn add_tree_proxy<Row>(&mut self, tree: Box<dyn crate::treeproxy::TreeEntry>) -> ModelId<Row> {
        ModelId { idx: self.models.insert(ModelEntry { log: ModelLog::new(), rows: Box::new(()), proxy: None, group: None, tree: Some(tree) }), _row: PhantomData }
    }

    pub(crate) fn model_entry<Row>(&self, id: ModelId<Row>) -> Option<&ModelEntry> {
        self.models.get(id.idx)
    }

    pub(crate) fn model_entry_mut<Row>(&mut self, id: ModelId<Row>) -> Option<&mut ModelEntry> {
        self.models.get_mut(id.idx)
    }

    /// The model is gone: what followed it has no rows from now on.
    pub fn remove_model<Row>(&mut self, id: ModelId<Row>) {
        if self.models.remove(id.idx).is_some() {
            self.tree.want_next_frame();
        }
    }

    fn model_dyn<Row: 'static>(&self, id: ModelId<Row>) -> Option<&dyn ModelDyn<Row>> {
        self.models.get(id.idx)?.rows.downcast_ref::<Box<dyn ModelDyn<Row>>>().map(|b| &**b)
    }

    /// How many rows the model has; none when there is no model.
    pub fn model_count<Row: 'static>(&self, m: Option<ModelId<Row>>) -> i32 {
        let Some(id) = m else { return 0 };
        if let Some(g) = self.models.get(id.idx).and_then(|e| e.group.as_deref()) {
            return g.map.count();
        }
        if let Some(t) = self.models.get(id.idx).and_then(|e| e.tree.as_deref()) {
            return t.count();
        }
        match self.models.get(id.idx).and_then(|e| e.proxy.as_deref()) {
            Some(p) => p.map.count(),
            None => self.model_dyn(id).map_or(0, |m| m.count()),
        }
    }

    /// Row `i` where it is, through a proxy to its source's.
    pub fn model_row_ref<Row: 'static>(&self, m: Option<ModelId<Row>>, i: i32) -> Option<&Row> {
        let id = m?;
        if let Some(g) = self.models.get(id.idx).and_then(|e| e.group.as_deref()) {
            return crate::groupmodel::row(self, g, i);
        }
        if let Some(t) = self.models.get(id.idx).and_then(|e| e.tree.as_deref()) {
            return crate::treeproxy::row(self, t, i);
        }
        if let Some(p) = self.models.get(id.idx).and_then(|e| e.proxy.as_deref()) {
            let s = p.map.map_to_source(i);
            if let Some(list) = p.list.as_ref().and_then(|l| l.downcast_ref::<Vec<Row>>()) {
                return usize::try_from(s).ok().and_then(|s| list.get(s));
            }
            return self.model_row_ref(p.source.map(|idx| ModelId { idx, _row: PhantomData }), s);
        }
        let m = self.model_dyn(id)?;
        (i >= 0 && i < m.count()).then(|| m.row(i))
    }

    /// Row `i`, or a default row when there is no model or no row `i`: what a delegate
    /// reads in the moment between a model shrinking and the frame that removes it.
    pub fn model_row<Row: Clone + Default + 'static>(&self, m: Option<ModelId<Row>>, i: i32) -> Row {
        self.model_row_ref(m, i).cloned().unwrap_or_default()
    }

    /// What the model has said, for what follows it; None when it is gone.
    pub fn model_log<Row>(&self, m: Option<ModelId<Row>>) -> Option<&ModelLog> {
        self.models.get(m?.idx).map(|e| e.tree.as_deref().map_or(&e.log, |t| t.log()))
    }

    /// Moves with every notice: what reads a model outside a delegate compares it once a
    /// frame (0 for no model).
    pub fn model_revision<Row>(&self, m: Option<ModelId<Row>>) -> u32 {
        self.model_log(m).map_or(0, |l| l.revision())
    }

    /// Changes the model, as the type it was made as: `f` is handed the model and its log
    /// to say what it did (`m.append(row, log)`, or its own change and `log.inserted(..)`).
    /// A frame is asked for when it said anything. None when the model is gone or is of
    /// another type.
    pub fn with_model<Row: 'static, M: Model<Row>, R>(&mut self, id: ModelId<Row>, f: impl FnOnce(&mut M, &mut ModelLog) -> R) -> Option<R> {
        let e = self.models.get_mut(id.idx)?;
        let was = e.log.end();
        let rows = e.rows.downcast_mut::<Box<dyn ModelDyn<Row>>>()?;
        let m = rows.as_any_mut().downcast_mut::<M>()?;
        let r = f(m, &mut e.log);
        if e.log.end() != was {
            // nothing is waiting for a frame to see this unless one is asked for
            self.tree.want_next_frame();
        }
        Some(r)
    }
}

/// Rows in a vector this model owns, changed only through it, so every change is
/// announced: a ListModel that a handler changes, and what app code can use instead of
/// writing a Model of its own. Each change is handed the model's log to say what it did
/// ([`Cx::with_model`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VecModel<Row> {
    rows: Vec<Row>,
}

impl<Row: 'static> Model<Row> for VecModel<Row> {
    fn count(&self) -> i32 {
        self.rows.len() as i32
    }
    fn row(&self, i: i32) -> &Row {
        &self.rows[i as usize]
    }
}

impl<Row> VecModel<Row> {
    pub fn new() -> VecModel<Row> {
        VecModel { rows: Vec::new() }
    }
    pub fn from_rows(rows: Vec<Row>) -> VecModel<Row> {
        VecModel { rows }
    }
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
    fn len(&self) -> i32 {
        self.rows.len() as i32
    }

    pub fn append(&mut self, r: Row, log: &mut ModelLog) {
        self.rows.push(r);
        log.inserted(self.len() - 1, self.len() - 1);
    }

    /// At `at`, clamped to the ends.
    pub fn insert(&mut self, at: i32, r: Row, log: &mut ModelLog) {
        let at = at.clamp(0, self.len());
        self.rows.insert(at as usize, r);
        log.inserted(at, at);
    }

    /// Several rows at `at` (clamped to the ends), as one notice: the rows after them move
    /// once, not once for each row put in.
    pub fn insert_many(&mut self, at: i32, rows: Vec<Row>, log: &mut ModelLog) {
        if rows.is_empty() {
            return;
        }
        let (at, n) = (at.clamp(0, self.len()), rows.len() as i32);
        self.rows.splice(at as usize..at as usize, rows);
        log.inserted(at, at + n - 1);
    }

    /// `n` rows from `at`; what is out of range is left alone.
    pub fn remove(&mut self, at: i32, n: i32, log: &mut ModelLog) {
        if at < 0 || n <= 0 || at >= self.len() {
            return;
        }
        let n = n.min(self.len() - at);
        self.rows.drain(at as usize..(at + n) as usize);
        log.removed(at, at + n - 1);
    }

    /// `n` rows from `from` to `to`, where the first of them ends up.
    pub fn move_rows(&mut self, from: i32, to: i32, n: i32, log: &mut ModelLog) {
        if n <= 0 || from < 0 || to < 0 || from + n > self.len() || to + n > self.len() || from == to {
            return;
        }
        let part: Vec<Row> = self.rows.drain(from as usize..(from + n) as usize).collect();
        self.rows.splice(to as usize..to as usize, part);
        log.moved(from, from + n - 1, to);
    }

    /// Row `i` replaced; `fields` says which fields may differ.
    pub fn set(&mut self, i: i32, r: Row, fields: u64, log: &mut ModelLog) {
        if i < 0 || i >= self.len() {
            return;
        }
        self.rows[i as usize] = r;
        log.changed(i, i, fields);
    }

    /// Row `i` to change in place; say `changed` once it has.
    pub fn edit(&mut self, i: i32) -> Option<&mut Row> {
        usize::try_from(i).ok().and_then(|i| self.rows.get_mut(i))
    }

    pub fn clear(&mut self, log: &mut ModelLog) {
        if self.rows.is_empty() {
            return;
        }
        let n = self.len();
        self.rows.clear();
        log.removed(0, n - 1);
    }

    /// Everything replaced at once.
    pub fn assign(&mut self, rows: Vec<Row>, log: &mut ModelLog) {
        self.rows = rows;
        log.reset();
    }
}

/// Where an app function keeps its model (D78): `thread_local! { static M: AppModelSlot<Row> }`.
pub type AppModelSlot<Row> = std::cell::Cell<Option<ModelId<Row>>>;

/// An app's own list model, reached from its code (D78): what DIL's `static
/// dil::VecModel<T> m; return m;` handed out. The rows are a [`VecModel`] in the context
/// (D34), made the first time the app asks; [`Rows::id`] is what a `property model<T> x
/// bind "app::rows()"` holds, and it is what a .req's or .qry's `into model` fills
/// ([`crate::merge::ReqModel`]). It derefs to [`Rows`], which does the work, as the guard a
/// hand-written model function gives does (the generated merge writes `&mut *m_`).
pub struct AppRows<'a, Row: 'static> {
    rows: Rows<'a, Row>,
}

impl<'a, Row: 'static> std::ops::Deref for AppRows<'a, Row> {
    type Target = Rows<'a, Row>;
    fn deref(&self) -> &Rows<'a, Row> {
        &self.rows
    }
}

impl<'a, Row: 'static> std::ops::DerefMut for AppRows<'a, Row> {
    fn deref_mut(&mut self) -> &mut Rows<'a, Row> {
        &mut self.rows
    }
}

/// The rows of an [`AppRows`].
pub struct Rows<'a, Row: 'static> {
    cx: &'a mut Cx,
    id: ModelId<Row>,
}

/// The model `slot` keeps, made in `cx` the first time (or again when `cx` no longer has
/// it: a test's new context).
pub fn app_model<'a, Row: 'static>(cx: &'a mut Cx, slot: &'static std::thread::LocalKey<AppModelSlot<Row>>) -> AppRows<'a, Row> {
    let id = match slot.with(|s| s.get()) {
        // (its own: a new context may have another model in that place)
        Some(id) if cx.model_dyn(id).is_some_and(|m| m.as_any().is::<VecModel<Row>>()) => id,
        _ => {
            let id = cx.add_model(VecModel::<Row>::new());
            slot.with(|s| s.set(Some(id)));
            id
        }
    };
    AppRows { rows: Rows { cx, id } }
}

impl<Row: 'static> Rows<'_, Row> {
    /// What a model property is given (DIL's `dil::Model<T>*`).
    pub fn id(&self) -> Option<ModelId<Row>> {
        Some(self.id)
    }

    fn edit<R>(&mut self, f: impl FnOnce(&mut VecModel<Row>, &mut ModelLog) -> R) -> Option<R> {
        self.cx.with_model::<Row, VecModel<Row>, R>(self.id, f)
    }

    pub fn count(&self) -> i32 {
        self.cx.model_count(Some(self.id))
    }

    pub fn size(&self) -> i32 {
        self.count()
    }

    pub fn row(&self, i: i32) -> Option<&Row> {
        self.cx.model_row_ref(Some(self.id), i)
    }

    /// The rows become `rows`: one notice, the views make theirs again.
    pub fn assign(&mut self, rows: Vec<Row>) {
        self.edit(|m, log| m.assign(rows, log));
    }

    pub fn clear(&mut self) {
        self.edit(|m, log| m.clear(log));
    }

    /// The rows as they are now (a copy: DIL's `rows()` handed out a reference).
    pub fn rows(&self) -> Vec<Row>
    where
        Row: Clone,
    {
        (0..self.count()).filter_map(|i| self.row(i).cloned()).collect()
    }

    pub fn append(&mut self, r: Row) {
        self.edit(|m, log| m.append(r, log));
    }

    pub fn push_back(&mut self, r: Row) {
        self.append(r);
    }

    pub fn insert(&mut self, at: i32, r: Row) {
        self.edit(|m, log| m.insert(at, r, log));
    }

    pub fn remove(&mut self, at: i32, n: i32) {
        self.edit(|m, log| m.remove(at, n, log));
    }

    /// `n` rows from `from` to `to`, where the first of them ends up (DIL's VecModel
    /// `move_rows`, and a hand-written model's `moved(first, last, to)`).
    pub fn move_rows(&mut self, from: i32, to: i32, n: i32) {
        self.edit(|m, log| m.move_rows(from, to, n, log));
    }

    /// Row `i` replaced (every field said to have changed).
    pub fn set(&mut self, i: i32, r: Row) {
        self.edit(|m, log| m.set(i, r, u64::MAX, log));
    }

    /// Row `i` changed in place, then said to have changed in `fields` (the row struct's
    /// `F_<field>` flags): DIL's `edit(i)` and `changed(i, i, fields)` in one. None when there
    /// is no row `i`.
    pub fn edit_row<R>(&mut self, i: i32, fields: u64, f: impl FnOnce(&mut Row) -> R) -> Option<R> {
        self.edit(|m, log| {
            let r = m.edit(i).map(f);
            if r.is_some() {
                log.changed(i, i, fields);
            }
            r
        })
        .flatten()
    }

    /// Rows `first..=last` said to have changed in `fields` (DIL's `changed()`), for a
    /// change made through [`edit_row`](Self::edit_row)'s or another way.
    pub fn changed(&mut self, first: i32, last: i32, fields: u64) {
        self.edit(|_, log| log.changed(first, last, fields));
    }
}

impl<Row: 'static> crate::merge::MergeTarget<Row> for Rows<'_, Row> {
    fn count(&self) -> usize {
        Rows::count(self).max(0) as usize
    }
    fn row(&self, i: usize) -> &Row {
        Rows::row(self, i as i32).expect("a row the merge counted")
    }
    fn insert(&mut self, at: usize, row: Row) {
        Rows::insert(self, at as i32, row);
    }
    fn move_row(&mut self, from: usize, to: usize) {
        self.edit(|m, log| m.move_rows(from as i32, to as i32, 1, log));
    }
    fn set(&mut self, at: usize, row: Row) {
        Rows::set(self, at as i32, row);
    }
    fn remove(&mut self, at: usize, n: usize) {
        Rows::remove(self, at as i32, n as i32);
    }
}

impl<Row: 'static> crate::merge::ReqModel<Row> for Rows<'_, Row> {
    fn assign(&mut self, rows: Vec<Row>) {
        Rows::assign(self, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static ROWS: AppModelSlot<String> = const { std::cell::Cell::new(None) };
    }

    #[test]
    fn an_app_model_is_made_once_and_filled() {
        let mut cx = Cx::manual();
        let id = app_model(&mut cx, &ROWS).id();
        assert!(id.is_some());
        // the same model the next time, its rows there
        app_model(&mut cx, &ROWS).assign(vec!["a".into(), "b".into()]);
        assert_eq!(app_model(&mut cx, &ROWS).id(), id);
        assert_eq!(cx.model_count(id), 2);
        app_model(&mut cx, &ROWS).append("c".into());
        assert_eq!(app_model(&mut cx, &ROWS).rows(), ["a", "b", "c"]);
        // a .req's `into model ... key`: merged by key (the generated code writes `&mut *m_`)
        let mut m = app_model(&mut cx, &ROWS);
        crate::merge::merge_model(&mut *m, vec!["c".to_string(), "a".to_string()], |r| r.clone());
        assert_eq!(app_model(&mut cx, &ROWS).rows(), ["c", "a"]);
        app_model(&mut cx, &ROWS).clear();
        assert_eq!(cx.model_count(id), 0);
        // a new context: a model of its own
        let mut cx2 = Cx::manual();
        let _ = cx2.add_model(VecModel::from_rows(vec![1, 2]));
        let id2 = app_model(&mut cx2, &ROWS).id();
        app_model(&mut cx2, &ROWS).append("x".into());
        assert_eq!(cx2.model_count(id2), 1);
        assert_eq!(app_model(&mut cx2, &ROWS).rows(), ["x"]);
    }

    #[test]
    fn a_model_in_the_context_is_followed_by_its_log() {
        let mut cx = Cx::manual();
        let id = cx.add_model(VecModel::from_rows(vec![1, 2, 3]));
        let mut q = ModelQueue::default();
        q.follow(id.name(), cx.model_log(Some(id)));
        q.clear();
        cx.with_model(id, |m: &mut VecModel<i32>, log| {
            m.append(4, log);
            m.remove(0, 2, log);
        });
        if let Some(log) = cx.model_log(Some(id)) {
            q.pull(log);
        }
        assert_eq!(q.ops(), [ModelOp::insert(3, 3), ModelOp::remove(0, 1)]);
        assert_eq!((cx.model_count(Some(id)), cx.model_row(Some(id), 0), cx.model_row(Some(id), 9)), (2, 3, 0));
        cx.remove_model(id);
        assert_eq!(cx.model_count(Some(id)), 0);
        assert!(cx.model_log(Some(id)).is_none());
    }

    fn queue(log: &ModelLog) -> ModelQueue {
        let mut q = ModelQueue::default();
        q.follow(1, Some(log));
        q.clear();
        q
    }

    #[test]
    fn appends_merge_into_one_insert() {
        let mut log = ModelLog::new();
        let mut q = queue(&log);
        log.inserted(3, 3);
        log.inserted(4, 4);
        log.inserted(5, 6);
        q.pull(&log);
        assert_eq!(q.ops(), [ModelOp::insert(3, 6)]);
        assert!(!q.behind(&log));
    }

    #[test]
    fn removals_at_one_place_merge() {
        let mut log = ModelLog::new();
        let mut q = queue(&log);
        log.removed(2, 2);
        log.removed(2, 2);
        log.removed(1, 1);
        q.pull(&log);
        assert_eq!(q.ops(), [ModelOp::remove(1, 3)]);
    }

    #[test]
    fn what_follows_a_reset_is_part_of_it() {
        let mut log = ModelLog::new();
        let mut q = queue(&log);
        log.reset();
        log.inserted(0, 4);
        log.changed(1, 1, 2);
        q.pull(&log);
        assert_eq!(q.ops(), [ModelOp::reset()]);
    }

    #[test]
    fn a_follower_too_far_behind_starts_again() {
        let mut log = ModelLog::new();
        let mut q = queue(&log);
        for i in 0..(3 * KEEP as i32) {
            log.moved(i % 7, i % 7, (i % 7) + 1);
        }
        q.pull(&log);
        assert_eq!(q.ops(), [ModelOp::reset()]);
    }

    #[test]
    fn ops_apply_to_a_vector() {
        let mut v = vec![10, 11, 12, 13];
        assert!(apply_op(&mut v, &ModelOp::insert(1, 2), |i| 100 + i, |_| {}));
        assert_eq!(v, [10, 101, 102, 11, 12, 13]);
        let mut gone = Vec::new();
        assert!(apply_op(&mut v, &ModelOp::remove(0, 1), |_| 0, |x| gone.push(x)));
        assert_eq!((v.clone(), gone), (vec![102, 11, 12, 13], vec![10, 101]));
        assert!(apply_op(&mut v, &ModelOp::mv(0, 1, 2), |_| 0, |_| {}));
        assert_eq!(v, [12, 13, 102, 11]);
        assert!(!apply_op(&mut v, &ModelOp::remove(3, 4), |_| 0, |_| {}));
    }
}
