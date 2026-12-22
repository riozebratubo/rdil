//! DelegateModel with `groups` (dil_model.h's `GroupModel`). Each row is in some of up to
//! 32 groups, one bit each: `items`, bit 0, holds every row; the rest are the
//! DelegateModelGroups written (and persistedItems), and a row joins those it is included
//! in by default when it arrives. As a model it is the rows of one group, `filterOnGroup`.
//!
//! The rows are kept in one order, which every group's rows follow: the source's to begin
//! with, and what a group's [`GroupMap::move_rows`] makes of it. Beside the source's rows
//! it can hold rows of its own, which a group's insert() puts there and resolve() swaps for
//! one of the source's. A row is named inside by its key: the source row for one of those,
//! and `-(k + 1)` for the kth of its own.
//!
//! [`GroupMap`] is the mapping; the proxy ([`add`]) is a model of the context, brought up
//! to date by the owning component as a SortFilterModel is (D37). What the watched groups
//! lost and gained waits in it for [`take_changes`] (DIL calls onChanged from inside).

use crate::cx::Cx;
use crate::model::{ModelEntry, ModelId, ModelLog, ModelOp, ModelOpKind};
use crate::sortfilter::reconcile_rows;
use rdil_core::Idx;
use std::any::Any;
use std::collections::HashSet;

/// No row; also what a row removed from the source is keyed as until it is dropped.
const NONE: i32 = i32::MIN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupsHow {
    Add,
    Remove,
    Set,
}

/// `count` rows at `index` of a group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroupChange {
    pub index: i32,
    pub count: i32,
}

/// What one watched group lost and gained.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupChanges {
    pub group: i32,
    pub removed: Vec<GroupChange>,
    pub inserted: Vec<GroupChange>,
}

#[derive(Clone, Debug, Default)]
pub struct GroupMap {
    /// per source row
    bits: Vec<u32>,
    /// per row of its own; 0 for one resolved (its place stays, so keys do not move)
    extra_bits: Vec<u32>,
    /// every row's key, in the one order
    order: Vec<i32>,
    /// the filter group's, in that order
    map: Vec<i32>,
    /// (group, removed, change), until taken
    pending: Vec<(i32, bool, GroupChange)>,
    defaults: u32,
    group: i32,
    /// moves when any membership changes, which a group's count follows
    revision: u32,
    /// the groups whose changes are kept
    pub watched: u32,
}

fn bit(bits: u32, g: i32) -> bool {
    (0..32).contains(&g) && (bits >> g) & 1 != 0
}

impl GroupMap {
    /// The groups a row arriving joins, besides `items`.
    pub fn set_defaults(&mut self, bits: u32) {
        self.defaults = bits;
    }

    pub fn set_filter_group(&mut self, log: &mut ModelLog, g: i32) {
        let g = if (0..32).contains(&g) { g } else { 0 };
        if g != self.group {
            self.group = g;
            self.rebuild(log);
        }
    }

    pub fn filter_group(&self) -> i32 {
        self.group
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn count(&self) -> i32 {
        self.map.len() as i32
    }

    /// The key of row `i` of the model.
    pub fn key(&self, i: i32) -> i32 {
        usize::try_from(i).ok().and_then(|i| self.map.get(i)).copied().unwrap_or(NONE)
    }

    pub fn map_to_source(&self, i: i32) -> i32 {
        self.key(i).max(-1)
    }

    pub fn map_from_source(&self, s: i32) -> i32 {
        self.map.iter().position(|&k| k == s).map_or(-1, |i| i as i32)
    }

    fn key_bits(&self, k: i32) -> u32 {
        if k == NONE {
            return 0;
        }
        let (list, at) = if k >= 0 { (&self.bits, k) } else { (&self.extra_bits, -k - 1) };
        list.get(at as usize).copied().unwrap_or(0)
    }

    fn key_in(&self, k: i32, g: i32) -> bool {
        bit(self.key_bits(k), g)
    }

    // ---- by source row

    pub fn is_in(&self, src: i32, g: i32) -> bool {
        src >= 0 && self.key_in(src, g)
    }

    pub fn set_in(&mut self, log: &mut ModelLog, src: i32, g: i32, on: bool) {
        if src >= 0 && (src as usize) < self.bits.len() {
            self.set_key_in(log, src, g, on, None);
        }
    }

    /// Where a source row is among group `g`'s rows, -1 when not in it.
    pub fn index_in(&self, src: i32, g: i32) -> i32 {
        self.key_index(src, g)
    }

    // ---- by group position

    pub fn group_count(&self, g: i32) -> i32 {
        self.order.iter().filter(|&&k| self.key_in(k, g)).count() as i32
    }

    /// The key of group `g`'s `i`th row.
    pub fn key_at(&self, g: i32, i: i32) -> i32 {
        if !(0..32).contains(&g) || i < 0 {
            return NONE;
        }
        self.order.iter().copied().filter(|&k| self.key_in(k, g)).nth(i as usize).unwrap_or(NONE)
    }

    /// The source row that is group `g`'s `i`th, -1 when there is none or it is one of
    /// the model's own.
    pub fn source_in(&self, g: i32, i: i32) -> i32 {
        self.key_at(g, i).max(-1)
    }

    pub fn groups_at(&self, g: i32, i: i32) -> u32 {
        self.key_bits(self.key_at(g, i))
    }

    pub fn unresolved_at(&self, g: i32, i: i32) -> bool {
        let k = self.key_at(g, i);
        k != NONE && k < 0
    }

    /// Where group `g`'s `i`th row is in group `h`, -1 when not in it.
    pub fn index_at_in(&self, g: i32, i: i32, h: i32) -> i32 {
        self.key_index(self.key_at(g, i), h)
    }

    fn key_index(&self, key: i32, g: i32) -> i32 {
        if !self.key_in(key, g) {
            return -1;
        }
        self.order.iter().position(|&k| k == key).map_or(-1, |_| self.members_before(key, g))
    }

    /// How many of group `g`'s rows come before key `k` in the order.
    fn members_before(&self, k: i32, g: i32) -> i32 {
        self.order.iter().take_while(|&&x| x != k).filter(|&&x| self.key_in(x, g)).count() as i32
    }

    /// Rows of group `g`, `n` of them from its `at`th, joining, leaving or being put in
    /// exactly the groups `mask` names. Nobody leaves `items`.
    pub fn change_groups(&mut self, log: &mut ModelLog, g: i32, at: i32, n: i32, mask: u32, how: GroupsHow) {
        if !(0..32).contains(&g) || n <= 0 || at < 0 {
            return;
        }
        // the rows, with where each is in the order: one walk
        let keys: Vec<(usize, i32)> = self.order.iter().copied().enumerate().filter(|&(_, k)| self.key_in(k, g)).skip(at as usize).take(n as usize).collect();
        // each group's rows before the one being changed, counted from where the last one
        // left off: where the row is in the group, and where it goes in when it joins
        let mut cur_at = [0usize; 32];
        let mut cur_n = [0i32; 32];
        for (p, k) in keys {
            for b in 1..32 {
                let named = bit(mask, b);
                let now = self.key_in(k, b);
                let on = match how {
                    GroupsHow::Add => now || named,
                    GroupsHow::Remove => now && !named,
                    GroupsHow::Set => named,
                };
                if on == now {
                    continue;
                }
                let u = b as usize;
                while cur_at[u] < p {
                    cur_n[u] += i32::from(self.key_in(self.order[cur_at[u]], b));
                    cur_at[u] += 1;
                }
                self.set_key_in(log, k, b, on, Some(cur_n[u]));
            }
        }
    }

    pub fn remove_from(&mut self, log: &mut ModelLog, g: i32, at: i32, n: i32) {
        if (0..32).contains(&g) {
            self.change_groups(log, g, at, n, 1 << g, GroupsHow::Remove);
        }
    }

    /// `n` of group `g`'s rows from `from` go to where the group's `to`th is once they
    /// are out (DelegateModelGroup.move()).
    pub fn move_rows(&mut self, log: &mut ModelLog, g: i32, from: i32, to: i32, n: i32) {
        let total = self.group_count(g);
        if !(0..32).contains(&g) || n <= 0 || from < 0 || from + n > total || to < 0 || to + n > total || to == from {
            return;
        }
        let moving: Vec<i32> = self.order.iter().copied().filter(|&k| self.key_in(k, g)).skip(from as usize).take(n as usize).collect();
        let going: HashSet<i32> = moving.iter().copied().collect();
        self.order.retain(|k| !going.contains(k));
        // before the group's `to`th row of those left; or after its last one
        let before = self.order.iter().enumerate().filter(|&(_, &k)| self.key_in(k, g)).nth(to as usize).map(|(p, _)| p);
        let at = before.unwrap_or_else(|| self.order.iter().rposition(|&k| self.key_in(k, g)).map_or(self.order.len(), |p| p + 1));
        self.order.splice(at..at, moving);
        if bit(self.watched, g) {
            self.pending.push((g, true, GroupChange { index: from, count: n }));
            self.pending.push((g, false, GroupChange { index: to, count: n }));
        }
        self.revision = self.revision.wrapping_add(1);
        self.refilter(log);
    }

    /// A row of its own at group `g`'s `index`, in `g`, `items` and the groups `mask`
    /// names. Its row is the caller's to keep, as the last of its own.
    pub fn insert(&mut self, log: &mut ModelLog, g: i32, index: i32, mask: u32) {
        if !(0..32).contains(&g) {
            return;
        }
        self.extra_bits.push(mask | (1 << g) | 1);
        let key = -(self.extra_bits.len() as i32);
        let k = self.key_at(g, index);
        let at = self.order.iter().position(|&x| x == k).unwrap_or(self.order.len());
        self.order.insert(at, key);
        self.joined(key);
        self.revision = self.revision.wrapping_add(1);
        self.refilter(log);
    }

    /// The unresolved row at group `g`'s `from` gives way to the source's row at its
    /// `to`: that row takes its place in the order, keeping its own groups.
    pub fn resolve(&mut self, log: &mut ModelLog, g: i32, from: i32, to: i32) {
        let (u, r) = (self.key_at(g, from), self.key_at(g, to));
        if u == NONE || u >= 0 || r == NONE || r < 0 {
            return;
        }
        self.left(u);
        self.left(r);
        rdil_core::vecmap::remove_all(&mut self.order, r);
        if let Some(p) = self.order.iter().position(|&k| k == u) {
            self.order[p] = r;
        }
        self.extra_bits[(-u - 1) as usize] = 0;
        self.joined(r);
        self.revision = self.revision.wrapping_add(1);
        self.refilter(log);
    }

    fn set_key_in(&mut self, log: &mut ModelLog, k: i32, g: i32, on: bool, rows_before: Option<i32>) {
        if k == NONE || !(1..32).contains(&g) || self.key_in(k, g) == on {
            return;
        }
        let watched = bit(self.watched, g);
        let told = watched || g == self.group;
        let before = if told { rows_before.unwrap_or_else(|| self.members_before(k, g)) } else { 0 };
        let (list, at) = if k >= 0 { (&mut self.bits, k) } else { (&mut self.extra_bits, -k - 1) };
        let Some(b) = list.get_mut(at as usize) else { return };
        *b = if on { *b | (1 << g) } else { *b & !(1 << g) };
        self.revision = self.revision.wrapping_add(1);
        if watched {
            self.pending.push((g, !on, GroupChange { index: before, count: 1 }));
        }
        if g != self.group {
            return;
        }
        let i = before as usize;
        if on {
            self.map.insert(i.min(self.map.len()), k);
            log.inserted(before, before);
        } else if i < self.map.len() {
            self.map.remove(i);
            log.removed(before, before);
        }
    }

    /// A row arrived in, or is about to leave, every group it is in.
    fn joined(&mut self, k: i32) {
        self.heard(k, false);
    }
    fn left(&mut self, k: i32) {
        self.heard(k, true);
    }
    fn heard(&mut self, k: i32, removed: bool) {
        for g in 0..32 {
            if bit(self.watched, g) && self.key_in(k, g) {
                let index = self.key_index(k, g);
                self.pending.push((g, removed, GroupChange { index, count: 1 }));
            }
        }
    }

    /// The filter group's rows again, said as removals, moves and inserts.
    fn refilter(&mut self, log: &mut ModelLog) {
        let now: Vec<i32> = self.order.iter().copied().filter(|&k| self.key_in(k, self.group)).collect();
        if now != self.map {
            reconcile_rows(log, &mut self.map, &now);
        }
    }

    /// The source's order again, rows of its own after it.
    fn restart_order(&mut self) {
        let keep: Vec<i32> = self.order.iter().copied().filter(|&k| k < 0 && self.key_bits(k) != 0).collect();
        self.order = (0..self.bits.len() as i32).collect();
        self.order.extend(keep);
    }

    fn rebuild(&mut self, log: &mut ModelLog) {
        self.map = self.order.iter().copied().filter(|&k| self.key_in(k, self.group)).collect();
        self.revision = self.revision.wrapping_add(1);
        log.reset();
    }

    /// Another source, or a reset one, of `count` rows.
    pub fn restart(&mut self, log: &mut ModelLog, count: i32) {
        self.bits = vec![self.defaults | 1; count.max(0) as usize];
        self.restart_order();
        self.rebuild(log);
    }

    fn source_inserted(&mut self, log: &mut ModelLog, first: i32, last: i32) {
        let k = last - first + 1;
        let at = (first.max(0) as usize).min(self.bits.len());
        self.bits.splice(at..at, std::iter::repeat_n(self.defaults | 1, k.max(0) as usize));
        for key in self.order.iter_mut().chain(self.map.iter_mut()) {
            if *key >= first {
                *key += k;
            }
        }
        // where the source has them: after the row before them
        let at = if first > 0 { self.order.iter().position(|&x| x == first - 1).map_or(0, |p| p + 1) } else { 0 };
        self.order.splice(at..at, first..=last);
        for s in first..=last {
            self.joined(s);
        }
        self.revision = self.revision.wrapping_add(1);
        self.refilter(log);
    }

    fn source_removed(&mut self, log: &mut ModelLog, first: i32, last: i32) {
        if first < 0 || last < first || last as usize >= self.bits.len() {
            return;
        }
        for s in (first..=last).rev() {
            self.left(s);
        }
        self.bits.drain(first as usize..=last as usize);
        let k = last - first + 1;
        self.order.retain(|&key| key < first || key > last);
        for key in &mut self.order {
            if *key > last {
                *key -= k;
            }
        }
        for key in &mut self.map {
            if *key >= first && *key <= last {
                *key = NONE;
            } else if *key > last {
                *key -= k;
            }
        }
        self.revision = self.revision.wrapping_add(1);
        self.refilter(log);
    }

    /// What the source said, a notice at a time: the groups are kept by row number, so
    /// each can be followed without reading the source. A reset starts again from the
    /// `count` rows it has now.
    pub fn source_ops(&mut self, log: &mut ModelLog, ops: &[ModelOp], count: i32) {
        if ops.iter().any(|o| o.kind == ModelOpKind::Reset) {
            self.restart(log, count);
            return;
        }
        for op in ops {
            let (first, last) = (op.first, op.last);
            match op.kind {
                ModelOpKind::Insert => self.source_inserted(log, first, last),
                ModelOpKind::Remove => self.source_removed(log, first, last),
                ModelOpKind::Move => {
                    if first < 0 || last < first || last as usize >= self.bits.len() {
                        continue;
                    }
                    let part: Vec<u32> = self.bits.drain(first as usize..=last as usize).collect();
                    let to = (op.to.max(0) as usize).min(self.bits.len());
                    self.bits.splice(to..to, part);
                    self.restart_order();
                    self.rebuild(log);
                }
                ModelOpKind::Change => {
                    for s in first..=last {
                        if let Some(i) = self.map.iter().position(|&k| k == s) {
                            log.changed(i as i32, i as i32, op.fields);
                        }
                    }
                }
                ModelOpKind::Reset => {}
            }
        }
    }

    /// What the watched groups lost and gained since the last take, a group at a time.
    pub fn take_changes(&mut self) -> Vec<GroupChanges> {
        let todo = std::mem::take(&mut self.pending);
        (0..32)
            .filter_map(|group| {
                let of = |removed: bool| todo.iter().filter(|p| p.0 == group && p.1 == removed).map(|p| p.2).collect::<Vec<_>>();
                let c = GroupChanges { group, removed: of(true), inserted: of(false) };
                (!c.removed.is_empty() || !c.inserted.is_empty()).then_some(c)
            })
            .collect()
    }
}

// ---- the proxy, a model of the context ----

/// What a proxy's entry in the context holds.
#[derive(Debug, Default)]
pub(crate) struct GroupProxy {
    pub(crate) source: Option<Idx<ModelEntry>>,
    /// the number of the next notice of the source's log to read
    seen: u64,
    pub(crate) map: GroupMap,
    /// a list property as the source: a copy of its rows (a `Vec<Row>`)
    pub(crate) list: Option<Box<dyn Any>>,
    /// the rows of its own (a `Vec<Row>`)
    pub(crate) extra: Option<Box<dyn Any>>,
}

/// A DelegateModel with no source yet. It goes with [`Cx::remove_model`].
pub fn add<Row: 'static>(cx: &mut Cx) -> ModelId<Row> {
    cx.add_group_proxy()
}

/// Works on the mapping and the proxy's log, and asks for a frame when it said anything.
fn with<Row, R: Default>(cx: &mut Cx, id: ModelId<Row>, f: impl FnOnce(&mut GroupMap, &mut ModelLog) -> R) -> R {
    let Some(e) = cx.model_entry_mut(id) else { return R::default() };
    let Some(p) = e.group.as_deref_mut() else { return R::default() };
    let was = e.log.end();
    let out = f(&mut p.map, &mut e.log);
    if e.log.end() != was {
        cx.tree.want_next_frame();
    }
    out
}

/// Brings it up to date with what its source has said.
pub fn update<Row: 'static>(cx: &mut Cx, id: ModelId<Row>) {
    let Some(p) = cx.model_entry(id).and_then(|e| e.group.as_deref()) else { return };
    let (source, seen) = (p.source, p.seen);
    let Some(source) = source else { return };
    let source = ModelId::<Row>::from_idx(source);
    let count = cx.model_count(Some(source));
    let (ops, end, gone) = match cx.model_log(Some(source)) {
        // further behind than the log keeps: as from a reset
        Some(l) => (l.since(seen).map_or_else(|| vec![ModelOp::reset()], <[ModelOp]>::to_vec), l.end(), false),
        None => (vec![ModelOp::reset()], 0, true),
    };
    if let Some(p) = cx.model_entry_mut(id).and_then(|e| e.group.as_deref_mut()) {
        p.seen = end;
        if gone {
            p.source = None;
        }
    }
    with(cx, id, |map, log| map.source_ops(log, &ops, count));
}

/// Another source (the same one again does nothing more than [`update`]).
pub fn set_source<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, source: Option<ModelId<Row>>) {
    let source = source.filter(|&s| s != id);
    let end = cx.model_log(source).map_or(0, ModelLog::end);
    let count = cx.model_count(source);
    let Some(p) = cx.model_entry_mut(id).and_then(|e| e.group.as_deref_mut()) else { return };
    if p.source == source.map(ModelId::idx) {
        update(cx, id);
        return;
    }
    (p.source, p.seen) = (source.map(ModelId::idx), end);
    with(cx, id, |map, log| map.restart(log, count));
}

/// A list property as the source: its rows now, and the log generated code keeps beside
/// it. The proxy keeps a copy of the rows, made again when the log has moved.
pub fn update_list<Row: Clone + 'static>(cx: &mut Cx, id: ModelId<Row>, rows: &[Row], said: &ModelLog) {
    let Some(p) = cx.model_entry_mut(id).and_then(|e| e.group.as_deref_mut()) else { return };
    let ops = match said.since(p.seen).filter(|_| p.list.is_some()) {
        Some(ops) => ops.to_vec(),
        None => vec![ModelOp::reset()],
    };
    if ops.is_empty() {
        return;
    }
    (p.source, p.seen) = (None, said.end());
    p.list = Some(Box::new(rows.to_vec()));
    let count = rows.len() as i32;
    with(cx, id, |map, log| map.source_ops(log, &ops, count));
}

/// What a group's get(i) gives: an item object -- its row, the names of the groups it
/// is in, whether it is one of the model's own, and for each group whether it is in it and
/// where.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DelegateItem<Row> {
    pub model: Row,
    pub groups: Vec<String>,
    pub is_unresolved: bool,
    bits: u32,
    index: [i32; 32],
}

impl<Row> DelegateItem<Row> {
    pub fn in_group(&self, b: i32) -> bool {
        bit(self.bits, b)
    }
    pub fn index_in(&self, b: i32) -> i32 {
        usize::try_from(b).ok().and_then(|b| self.index.get(b)).copied().unwrap_or(-1)
    }
}

/// Group `g`'s `i`th row as that object; `names` gives the groups' names by bit.
pub fn item_info<Row: Clone + Default + 'static>(cx: &Cx, id: ModelId<Row>, g: i32, i: i32, names: &[(i32, &str)]) -> DelegateItem<Row> {
    let model = group_row(cx, id, g, i);
    let Some(map) = groups(cx, id) else { return DelegateItem { model, ..DelegateItem::default() } };
    let k = map.key_at(g, i);
    let bits = map.key_bits(k);
    // Where it is in each group: one walk of the order counting every group's rows
    // before it (key_index() a group walked it 32 times; review 2026-12-11 A4).
    let mut before = [0; 32];
    for &x in map.order.iter().take_while(|&&x| x != k) {
        let mut xb = map.key_bits(x);
        let mut b = 0;
        while xb != 0 {
            before[b] += (xb & 1) as i32;
            xb >>= 1;
            b += 1;
        }
    }
    let mut index = [-1; 32];
    for (b, at) in index.iter_mut().enumerate() {
        if bit(bits, b as i32) {
            *at = before[b];
        }
    }
    let groups = names.iter().filter(|n| bit(bits, n.0)).map(|n| n.1.to_string()).collect();
    DelegateItem { model, groups, is_unresolved: k != NONE && k < 0, bits, index }
}

pub fn set_defaults<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, bits: u32) {
    with(cx, id, |map, _| map.set_defaults(bits));
}

pub fn set_watched<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, bits: u32) {
    with(cx, id, |map, _| map.watched = bits);
}

pub fn set_filter_group<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, g: i32) {
    update(cx, id);
    with(cx, id, |map, log| map.set_filter_group(log, g));
}

pub fn set_in<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, src: i32, g: i32, on: bool) {
    update(cx, id);
    with(cx, id, |map, log| map.set_in(log, src, g, on));
}

pub fn change_groups<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, g: i32, at: i32, n: i32, mask: u32, how: GroupsHow) {
    update(cx, id);
    with(cx, id, |map, log| map.change_groups(log, g, at, n, mask, how));
}

pub fn remove_from<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, g: i32, at: i32, n: i32) {
    update(cx, id);
    with(cx, id, |map, log| map.remove_from(log, g, at, n));
}

pub fn move_rows<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, g: i32, from: i32, to: i32, n: i32) {
    update(cx, id);
    with(cx, id, |map, log| map.move_rows(log, g, from, to, n));
}

/// A group's insert(): a row of the model's own.
pub fn insert<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, g: i32, index: i32, row: Row, mask: u32) {
    if !(0..32).contains(&g) {
        return;
    }
    update(cx, id);
    let Some(p) = cx.model_entry_mut(id).and_then(|e| e.group.as_deref_mut()) else { return };
    let extra = p.extra.get_or_insert_with(|| Box::new(Vec::<Row>::new()));
    let Some(rows) = extra.downcast_mut::<Vec<Row>>() else { return };
    rows.push(row);
    with(cx, id, |map, log| map.insert(log, g, index, mask));
}

pub fn resolve<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, g: i32, from: i32, to: i32) {
    update(cx, id);
    with(cx, id, |map, log| map.resolve(log, g, from, to));
}

pub fn take_changes<Row: 'static>(cx: &mut Cx, id: ModelId<Row>) -> Vec<GroupChanges> {
    with(cx, id, |map, _| map.take_changes())
}

/// The mapping, to ask it about groups.
pub fn groups<Row>(cx: &Cx, id: ModelId<Row>) -> Option<&GroupMap> {
    cx.model_entry(id).and_then(|e| e.group.as_deref()).map(|p| &p.map)
}

/// The row a key names.
fn row_of_key<'a, Row: 'static>(cx: &'a Cx, p: &'a GroupProxy, k: i32) -> Option<&'a Row> {
    if k == NONE {
        None
    } else if k < 0 {
        p.extra.as_ref().and_then(|e| e.downcast_ref::<Vec<Row>>()).and_then(|v| v.get((-k - 1) as usize))
    } else if let Some(list) = p.list.as_ref().and_then(|l| l.downcast_ref::<Vec<Row>>()) {
        list.get(k as usize)
    } else {
        cx.model_row_ref(p.source.map(ModelId::<Row>::from_idx), k)
    }
}

/// Row `i` of the model (the filter group's).
pub(crate) fn row<'a, Row: 'static>(cx: &'a Cx, p: &'a GroupProxy, i: i32) -> Option<&'a Row> {
    row_of_key(cx, p, p.map.key(i))
}

/// Group `g`'s `i`th row, or a default one when it has none.
pub fn group_row<Row: Clone + Default + 'static>(cx: &Cx, id: ModelId<Row>, g: i32, i: i32) -> Row {
    cx.model_entry(id).and_then(|e| e.group.as_deref()).and_then(|p| row_of_key::<Row>(cx, p, p.map.key_at(g, i))).cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::VecModel;

    fn shown(cx: &Cx, id: ModelId<i32>) -> Vec<i32> {
        (0..cx.model_count(Some(id))).map(|i| cx.model_row(Some(id), i)).collect()
    }

    #[test]
    fn a_group_filters_follows_and_moves() {
        let mut cx = Cx::manual();
        let src = cx.add_model(VecModel::from_rows(vec![10, 20, 30]));
        let dm: ModelId<i32> = add(&mut cx);
        set_source(&mut cx, dm, Some(src));
        set_watched(&mut cx, dm, 1 << 1);
        assert_eq!(shown(&cx, dm), vec![10, 20, 30]);

        set_in(&mut cx, dm, 2, 1, true);
        set_filter_group(&mut cx, dm, 1);
        assert_eq!(shown(&cx, dm), vec![30]);
        let said = take_changes(&mut cx, dm);
        assert_eq!(said, vec![GroupChanges { group: 1, removed: vec![], inserted: vec![GroupChange { index: 0, count: 1 }] }]);

        cx.with_model(src, |m: &mut VecModel<i32>, log| m.insert(0, 5, log));
        update(&mut cx, dm);
        assert_eq!(shown(&cx, dm), vec![30]);
        assert_eq!(groups(&cx, dm).map(|m| (m.group_count(0), m.map_to_source(0))), Some((4, 3)));

        set_filter_group(&mut cx, dm, 0);
        move_rows(&mut cx, dm, 0, 0, 3, 1);
        assert_eq!(shown(&cx, dm), vec![10, 20, 30, 5]);

        insert(&mut cx, dm, 0, 1, 99, 0);
        assert_eq!(shown(&cx, dm), vec![10, 99, 20, 30, 5]);
        resolve(&mut cx, dm, 0, 1, 4);
        assert_eq!(shown(&cx, dm), vec![10, 5, 20, 30]);
    }
}
