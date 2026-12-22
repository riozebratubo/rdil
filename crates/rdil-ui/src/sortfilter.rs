//! SortFilterModel's mapping (dil_model.h's `SortFilter`, `drop_rows`, `reconcile_rows`):
//! which source rows show, in what order, and the notices each change of that makes.
//!
//! [`SortMap`] is the mapping: each method is one of DIL's, is handed the source ([`Rows`])
//! and writes into the proxy's [`ModelLog`]. As in DIL, a method for a source change
//! expects the source to hold what it did just after that one change.
//!
//! The proxy is a model of the context ([`add`]), read like any other. DIL's hears each
//! source change as it happens; here the owning component brings it up to date, with its
//! filter as a closure ([`Order`]) -- at the top of the frame, after each statement that
//! changes a model, and before it reads the proxy (D37). One pending change makes DIL's
//! notices; several are reconciled together.
//!
//! The key is a number the screen's compare understands: which field to compare by, -1 for
//! the source's own order. Ties keep the source's order.

use crate::cx::Cx;
use crate::model::{ModelEntry, ModelId, ModelLog, ModelOp, ModelOpKind};
use rdil_core::Idx;
use std::collections::HashMap;

/// The source, as the mapping asks about it.
pub trait Rows {
    fn count(&self) -> i32;
    /// Whether the filter lets source row `s` through.
    fn keeps(&mut self, _s: i32) -> bool {
        true
    }
    /// Source rows `a` and `b` by field `key`: negative, 0 or positive. `locale_aware` is
    /// sortLocaleAware's: strings by the active language's collation.
    fn compare(&mut self, a: i32, b: i32, key: i32, locale_aware: bool) -> i32;
}

/// Source rows `first..=last` removed from a map of source rows: gives the positions they
/// held, ascending, and the rest close up and renumber.
pub fn drop_rows(map: &mut Vec<i32>, first: i32, last: i32) -> Vec<i32> {
    let k = last - first + 1;
    let mut gone = Vec::new();
    let mut at = 0;
    map.retain_mut(|s| {
        let keep = *s < first || *s > last;
        if !keep {
            gone.push(at);
        } else if *s > last {
            *s -= k;
        }
        at += 1;
        keep
    });
    gone
}

/// `map` made into `next`, each step said as it is taken. A row in both keeps its copy,
/// wherever it went: the longest run already in order stays, only the others move.
///
/// 1. the rows that left, one notice each, the last first;
/// 2. each row that is not staying, to the end (from the back);
/// 3. in `next`'s order: a staying row is next already, a moving one comes back from the
///    end, a new one is inserted.
///
/// Before any of it (review 2026-12-11 A1): the rows both lists begin and end with are
/// left out, so a change at one place -- a row appended, a run gone -- is one notice and
/// no map of every row; and a change that would take more steps than a follower keeps
/// apart ([`RECONCILE_MOST`]) is said as one reset, where each step moved the rest of the
/// list (most rows of a sorted list given new keys: n steps of n). True when it was said
/// as a reset.
pub fn reconcile_rows(log: &mut ModelLog, map: &mut Vec<i32>, next: &[i32]) -> bool {
    // What both begin with, and end with.
    let head = map.iter().zip(next).take_while(|(a, b)| a == b).count();
    let tail = map[head..].iter().rev().zip(next[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old_n, new_n) = (map.len() - head - tail, next.len() - head - tail); // what is between, in each
    if old_n == 0 && new_n == 0 {
        return false;
    }
    let off = head as i32;
    if old_n == 0 {
        map.splice(head..head, next[head..head + new_n].iter().copied());
        log.inserted(off, off + new_n as i32 - 1);
        return false;
    }
    if new_n == 0 {
        // One notice each, the last first, as step 1 below says them (a GroupModel's rows
        // are told each where it was).
        map.drain(head..head + old_n);
        for r in (0..old_n as i32).rev() {
            log.removed(off + r, off + r);
        }
        return false;
    }

    let nx = &next[head..head + new_n]; // next's middle
    // source row -> where next's middle has it
    let at_next: HashMap<i32, usize> = nx.iter().enumerate().map(|(j, &s)| (s, j)).collect();

    // The middle's rows that stay in the list, and where each one that left was.
    let mut gone = Vec::new();
    let mut mid: Vec<i32> = Vec::with_capacity(old_n);
    for (i, s) in map[head..head + old_n].iter().enumerate() {
        if at_next.contains_key(s) {
            mid.push(*s);
        } else {
            gone.push(i as i32);
        }
    }

    // Which rows stay: a longest increasing run of their places in next (patience
    // sorting).
    let n = mid.len();
    let mut stays = vec![false; n];
    let mut staying = 0;
    {
        let mut tail_at: Vec<usize> = Vec::new();
        let mut prev: Vec<Option<usize>> = vec![None; n];
        for i in 0..n {
            let key = at_next[&mid[i]];
            let lo = tail_at.partition_point(|&t| at_next[&mid[t]] < key);
            prev[i] = lo.checked_sub(1).map(|p| tail_at[p]);
            if lo == tail_at.len() {
                tail_at.push(i);
            } else {
                tail_at[lo] = i;
            }
        }
        let mut i = tail_at.last().copied();
        while let Some(k) = i {
            stays[k] = true;
            staying += 1;
            i = prev[k];
        }
    }

    // Too many steps to be worth taking one by one: the new order, at once.
    if gone.len() + 2 * (n - staying) + (new_n - n) > RECONCILE_MOST {
        map.clear();
        map.extend_from_slice(next);
        log.reset();
        return true;
    }

    // 1. Gone, the last first.
    for &r in gone.iter().rev() {
        log.removed(off + r, off + r);
    }

    // 2. The others to the end, from the back.
    let mut movers = 0;
    for i in (0..n).rev() {
        if !stays[i] {
            let v = mid.remove(i);
            mid.push(v);
            movers += 1;
            if i + 1 != n {
                log.moved(off + i as i32, off + i as i32, off + n as i32 - 1);
            }
        }
    }

    // 3. mid[0..j] is next's middle [0..j]; then the staying rows not reached yet, in
    // order, then the movers not placed yet.
    for (j, &want) in nx.iter().enumerate() {
        if mid.get(j) == Some(&want) {
            continue;
        }
        let found = if movers > 0 { (j..mid.len()).rev().find(|&t| mid[t] == want) } else { None };
        match found {
            Some(k) => {
                mid.remove(k);
                mid.insert(j, want);
                log.moved(off + k as i32, off + k as i32, off + j as i32);
                movers -= 1;
            }
            None => {
                mid.insert(j, want);
                log.inserted(off + j as i32, off + j as i32);
            }
        }
    }
    // (DIL keeps `map` in step with each notice, for a listener that reads the model from
    // it; here the notices go to a log read afterwards, so the middle goes in once.)
    map.splice(head..head + old_n, mid);
    false
}

/// The most steps [`reconcile_rows`] takes one by one: a follower folds a longer run into
/// a reset anyway (DIL's kReconcileMost, as ModelQueue's kFoldAt).
pub const RECONCILE_MOST: usize = 4096;

/// A stable merge sort by "goes before". Not `sort_by`: a NaN key makes the order less
/// than total, which std may panic on.
fn stable_sort(v: &mut Vec<i32>, before: &mut impl FnMut(i32, i32) -> bool) {
    if v.len() < 2 {
        return;
    }
    let mut right = v.split_off(v.len() / 2);
    stable_sort(v, before);
    stable_sort(&mut right, before);
    let left = std::mem::take(v);
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if before(right[j], left[i]) {
            v.push(right[j]);
            j += 1;
        } else {
            v.push(left[i]);
            i += 1;
        }
    }
    v.extend_from_slice(&left[i..]);
    v.extend_from_slice(&right[j..]);
}

/// The rows of another model, in an order of their own and without those the filter leaves
/// out. The source is never changed.
#[derive(Clone, Debug)]
pub struct SortMap {
    /// the source row of each row of this one
    map: Vec<i32>,
    key: i32,
    ascending: bool,
    locale_aware: bool,
    /// the language version the order was asked under
    epoch: u32,
}

impl Default for SortMap {
    fn default() -> SortMap {
        SortMap { map: Vec::new(), key: -1, ascending: true, locale_aware: false, epoch: 0 }
    }
}

impl SortMap {
    pub fn count(&self) -> i32 {
        self.map.len() as i32
    }

    /// -1 when there is no row `i`.
    pub fn map_to_source(&self, i: i32) -> i32 {
        usize::try_from(i).ok().and_then(|i| self.map.get(i)).copied().unwrap_or(-1)
    }

    /// -1 when source row `s` does not show.
    pub fn map_from_source(&self, s: i32) -> i32 {
        self.map.iter().position(|&x| x == s).map_or(-1, |i| i as i32)
    }

    /// Source row `a` goes before source row `b`.
    fn before(&self, rows: &mut impl Rows, a: i32, b: i32) -> bool {
        if self.key >= 0 {
            let c = rows.compare(a, b, self.key, self.locale_aware);
            if c != 0 {
                return if self.ascending { c < 0 } else { c > 0 };
            }
        }
        a < b
    }

    /// Where source row `s` goes: the first row it does not come after.
    fn place(&self, rows: &mut impl Rows, s: i32) -> usize {
        let (mut first, mut len) = (0, self.map.len());
        while len > 0 {
            let half = len / 2;
            if self.before(rows, self.map[first + half], s) {
                first += half + 1;
                len -= half + 1;
            } else {
                len = half;
            }
        }
        first
    }

    fn collect(&self, rows: &mut impl Rows) -> Vec<i32> {
        let mut out: Vec<i32> = (0..rows.count()).filter(|&s| rows.keeps(s)).collect();
        stable_sort(&mut out, &mut |a, b| self.before(rows, a, b));
        out
    }

    /// Everything again: another source, a reset, or none (a source of no rows).
    pub fn start_again(&mut self, rows: &mut impl Rows, log: &mut ModelLog) {
        self.map = self.collect(rows);
        log.reset();
    }

    /// A new order starts the rows again; the same one does nothing.
    pub fn set_sort(&mut self, rows: &mut impl Rows, log: &mut ModelLog, key: i32, ascending: bool, locale_aware: bool, epoch: u32) {
        if key == self.key && ascending == self.ascending && locale_aware == self.locale_aware && epoch == self.epoch {
            return;
        }
        (self.key, self.ascending, self.locale_aware, self.epoch) = (key, ascending, locale_aware, epoch);
        self.start_again(rows, log);
    }

    /// What the filter reads changed: rows come and go, the rest stay put. Rows that come
    /// or go side by side do so in one notice.
    pub fn refilter(&mut self, rows: &mut impl Rows, log: &mut ModelLog) {
        let next = self.collect(rows);
        let (mut i, mut j) = (0, 0);
        while i < self.map.len() || j < next.len() {
            if self.comes(rows, &next, i, j) {
                let mut e = j + 1;
                while self.comes(rows, &next, i, e) {
                    e += 1;
                }
                self.map.splice(i..i, next[j..e].iter().copied());
                log.inserted(i as i32, (i + (e - j)) as i32 - 1);
                i += e - j;
                j = e;
            } else if self.goes(&next, i, j) {
                let mut e = i + 1;
                while e < self.map.len() && !self.comes(rows, &next, e, j) && self.goes(&next, e, j) {
                    e += 1;
                }
                self.map.drain(i..e);
                log.removed(i as i32, e as i32 - 1);
            } else {
                i += 1;
                j += 1;
            }
        }
    }

    /// `next[n]` is a row that comes in before `map[m]`.
    fn comes(&self, rows: &mut impl Rows, next: &[i32], m: usize, n: usize) -> bool {
        n < next.len() && (m >= self.map.len() || (self.map[m] != next[n] && self.before(rows, next[n], self.map[m])))
    }

    /// `map[m]` is a row that goes: it is not `next[n]`.
    fn goes(&self, next: &[i32], m: usize, n: usize) -> bool {
        m < self.map.len() && (n >= next.len() || self.map[m] != next[n])
    }

    pub fn source_inserted(&mut self, rows: &mut impl Rows, log: &mut ModelLog, first: i32, last: i32) {
        let k = last - first + 1;
        for s in &mut self.map {
            if *s >= first {
                *s += k;
            }
        }
        // Many at once: sorted among themselves and merged in, one pass, where each took a
        // search and moved the rows after it -- and past what a follower keeps apart, said
        // as one reset (review 2026-12-11 A2).
        if k > 64 {
            let mut fresh: Vec<i32> = (first..=last).filter(|&s| rows.keeps(s)).collect();
            if fresh.is_empty() {
                return;
            }
            stable_sort(&mut fresh, &mut |a, b| self.before(rows, a, b));
            let mut next = Vec::with_capacity(self.map.len() + fresh.len());
            let (mut i, mut j) = (0, 0);
            while i < self.map.len() && j < fresh.len() {
                if self.before(rows, fresh[j], self.map[i]) {
                    next.push(fresh[j]);
                    j += 1;
                } else {
                    next.push(self.map[i]);
                    i += 1;
                }
            }
            next.extend_from_slice(&self.map[i..]);
            next.extend_from_slice(&fresh[j..]);
            reconcile_rows(log, &mut self.map, &next);
            return;
        }
        for s in first..=last {
            if rows.keeps(s) {
                let at = self.place(rows, s);
                self.map.insert(at, s);
                log.inserted(at as i32, at as i32);
            }
        }
    }

    /// What the source said since the last look, when the source now holds the result of
    /// all of it. One change is DIL's own step. Of several, only removals can be taken
    /// one by one; for the rest the rows are renumbered through them all, the whole order
    /// is reached by [`reconcile_rows`], and what changed is said after.
    pub fn source_ops(&mut self, rows: &mut impl Rows, log: &mut ModelLog, ops: &[ModelOp]) {
        if let [op] = ops {
            match op.kind {
                ModelOpKind::Insert => self.source_inserted(rows, log, op.first, op.last),
                ModelOpKind::Remove => self.source_removed(log, op.first, op.last),
                ModelOpKind::Move => self.source_moved(rows, log, op.first, op.last, op.to),
                ModelOpKind::Change => self.source_changed(rows, log, op.first, op.last, op.fields),
                ModelOpKind::Reset => self.start_again(rows, log),
            }
            return;
        }
        if ops.is_empty() {
            return;
        }
        if ops.iter().any(|o| o.kind == ModelOpKind::Reset) {
            self.start_again(rows, log);
            return;
        }
        // the source rows that changed, numbered as the source is at each step
        let mut changed: Vec<(i32, u64)> = Vec::new();
        for op in ops {
            let (first, last, k) = (op.first, op.last, op.last - op.first + 1);
            let renumber = |s: i32| match op.kind {
                ModelOpKind::Insert if s >= first => s + k,
                ModelOpKind::Remove if s > last => s - k,
                ModelOpKind::Move if s >= first && s <= last => op.to + (s - first),
                ModelOpKind::Move => {
                    let s = if s > last { s - k } else { s };
                    if s >= op.to { s + k } else { s }
                }
                _ => s,
            };
            match op.kind {
                ModelOpKind::Remove => {
                    self.source_removed(log, first, last);
                    changed.retain(|c| c.0 < first || c.0 > last);
                }
                ModelOpKind::Change => changed.extend((first..=last).map(|s| (s, op.fields))),
                _ => {
                    for s in &mut self.map {
                        *s = renumber(*s);
                    }
                }
            }
            for c in &mut changed {
                c.0 = renumber(c.0);
            }
        }
        // rows that were here before are told of their changes; new ones are new
        let here: Vec<i32> = self.map.clone();
        let next = self.collect(rows);
        if reconcile_rows(log, &mut self.map, &next) {
            return; // said as a reset: every row is read again
        }
        for (i, &s) in self.map.iter().enumerate() {
            let fields = changed.iter().filter(|c| c.0 == s).fold(0, |f, c| f | c.1);
            if fields != 0 && here.contains(&s) {
                log.changed(i as i32, i as i32, fields);
            }
        }
    }

    pub fn source_removed(&mut self, log: &mut ModelLog, first: i32, last: i32) {
        // The last first, rows that were side by side as one notice: a model cleared
        // under a filter was a notice a row (review 2026-12-11 A3).
        let gone = drop_rows(&mut self.map, first, last);
        let mut j = gone.len();
        while j > 0 {
            let mut b = j - 1;
            while b > 0 && gone[b - 1] == gone[b] - 1 {
                b -= 1;
            }
            log.removed(gone[b], gone[j - 1]);
            j = b;
        }
    }

    pub fn source_moved(&mut self, rows: &mut impl Rows, log: &mut ModelLog, first: i32, last: i32, to: i32) {
        let k = last - first + 1;
        for s in &mut self.map {
            if *s >= first && *s <= last {
                *s = to + (*s - first);
            } else {
                if *s > last {
                    *s -= k;
                }
                if *s >= to {
                    *s += k;
                }
            }
        }
        // Sorted by a key the order stands, but ties follow the source; in the source's
        // own order, everything follows it.
        let next = self.collect(rows);
        if next != self.map {
            self.map = next;
            log.reset();
        }
    }

    pub fn source_changed(&mut self, rows: &mut impl Rows, log: &mut ModelLog, first: i32, last: i32, fields: u64) {
        if last > first {
            // Several rows: the whole order again, reached by moves, so the copies stay.
            // (Placing them one at a time searches rows that still sit by their old keys.)
            let next = self.collect(rows);
            if reconcile_rows(log, &mut self.map, &next) {
                return; // said as a reset: every row is read again
            }
            // The changed rows where they are now, side by side as one notice.
            let within = |s: i32| s >= first && s <= last;
            let mut i = 0;
            while i < self.map.len() {
                if !within(self.map[i]) {
                    i += 1;
                    continue;
                }
                let mut e = i + 1;
                while e < self.map.len() && within(self.map[e]) {
                    e += 1;
                }
                log.changed(i as i32, e as i32 - 1, fields);
                i = e;
            }
            return;
        }
        if last < first {
            return;
        }
        let s = first;
        let at = self.map.iter().position(|&x| x == s);
        match (at, rows.keeps(s)) {
            (None, true) => {
                let to = self.place(rows, s);
                self.map.insert(to, s);
                log.inserted(to as i32, to as i32);
            }
            (Some(at), false) => {
                self.map.remove(at);
                log.removed(at as i32, at as i32);
            }
            (Some(at), true) => {
                // its key may have changed: where it sorts now
                self.map.remove(at);
                let to = self.place(rows, s);
                self.map.insert(to, s);
                log.moved(at as i32, at as i32, to as i32);
                log.changed(to as i32, to as i32, fields);
            }
            (None, false) => {}
        }
    }
}

// ---- the proxy, a model of the context ----

/// What a proxy's entry in the context holds.
#[derive(Debug, Default)]
pub(crate) struct Proxy {
    pub(crate) source: Option<Idx<ModelEntry>>,
    /// the number of the next notice of the source's log to read
    seen: u64,
    pub(crate) map: SortMap,
    /// a list property as the source: a copy of its rows (a `Vec<Row>`), as of the last
    /// [`update_list`]
    pub(crate) list: Option<Box<dyn std::any::Any>>,
}

/// What the screen gives to order and filter by.
pub struct Order<'a, Row> {
    /// the filter: whether source row `i`, which holds this, shows
    pub keep: &'a mut dyn FnMut(&Cx, i32, &Row) -> bool,
    /// rows by field `key`, strings by the language's collation when `locale_aware`:
    /// negative, 0 or positive
    pub compare: fn(&Row, &Row, key: i32, locale_aware: bool) -> i32,
}

struct Source<'a, 'b, Row> {
    cx: &'a Cx,
    id: Option<ModelId<Row>>,
    list: Option<&'a [Row]>,
    order: &'a mut Order<'b, Row>,
}

fn row_of<'a, Row: 'static>(cx: &'a Cx, id: Option<ModelId<Row>>, list: Option<&'a [Row]>, s: i32) -> Option<&'a Row> {
    match list {
        Some(l) => usize::try_from(s).ok().and_then(|s| l.get(s)),
        None => cx.model_row_ref(id, s),
    }
}

impl<Row: 'static> Rows for Source<'_, '_, Row> {
    fn count(&self) -> i32 {
        self.list.map_or_else(|| self.cx.model_count(self.id), |l| l.len() as i32)
    }
    fn keeps(&mut self, s: i32) -> bool {
        row_of(self.cx, self.id, self.list, s).is_none_or(|r| (self.order.keep)(self.cx, s, r))
    }
    fn compare(&mut self, a: i32, b: i32, key: i32, locale_aware: bool) -> i32 {
        match (row_of(self.cx, self.id, self.list, a), row_of(self.cx, self.id, self.list, b)) {
            (Some(a), Some(b)) => (self.order.compare)(a, b, key, locale_aware),
            _ => 0,
        }
    }
}

/// Takes the proxy's mapping out, so the context can be read while `f` works on it, and
/// puts it back; asks for a frame when `f` said anything. `list_ops` is what a list source
/// said ([`update_list`]); a model source is read from its log.
fn with_proxy<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, order: &mut Order<'_, Row>, list_ops: Vec<ModelOp>, f: impl FnOnce(&mut SortMap, &mut Source<'_, '_, Row>, &mut ModelLog, &[ModelOp])) {
    let Some(e) = cx.model_entry_mut(id) else { return };
    let Some(p) = e.proxy.as_deref_mut() else { return };
    let (source, seen) = (p.source, p.seen);
    let mut map = p.map.clone();
    let list = p.list.take();
    let mut log = std::mem::take(&mut e.log);
    let was = log.end();

    let source_id = source.map(ModelId::<Row>::from_idx);
    let said = cx.model_log(source_id);
    // a source that is gone, or further behind than its log keeps: as from a reset
    let (ops, end) = match said {
        Some(l) => (l.since(seen).map_or_else(|| vec![ModelOp::reset()], <[ModelOp]>::to_vec), l.end()),
        None if source.is_some() => (vec![ModelOp::reset()], 0),
        None if list.is_some() => (list_ops, seen),
        None => (Vec::new(), 0),
    };
    let source = source.filter(|_| said.is_some());
    let rows = list.as_ref().and_then(|l| l.downcast_ref::<Vec<Row>>()).map(Vec::as_slice);
    f(&mut map, &mut Source { cx, id: source_id, list: rows, order }, &mut log, &ops);

    let spoke = log.end() != was;
    if let Some(e) = cx.model_entry_mut(id) {
        e.log = log;
        if let Some(p) = e.proxy.as_deref_mut() {
            (p.source, p.seen, p.map, p.list) = (source, end, map, list);
        }
    }
    if spoke {
        cx.tree.want_next_frame();
    }
}

/// A SortFilterModel with no source yet. It goes with [`Cx::remove_model`].
pub fn add<Row: 'static>(cx: &mut Cx) -> ModelId<Row> {
    cx.add_proxy()
}

/// Brings it up to date with what its source has said.
pub fn update<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, order: &mut Order<'_, Row>) {
    with_proxy(cx, id, order, Vec::new(), |map, rows, log, ops| map.source_ops(rows, log, ops));
}

/// The same for a list property as the source: its rows now, and the log generated code
/// keeps beside it. The proxy keeps a copy of the rows, made again when the log has moved.
pub fn update_list<Row: Clone + 'static>(cx: &mut Cx, id: ModelId<Row>, rows: &[Row], said: &ModelLog, order: &mut Order<'_, Row>) {
    let Some(p) = cx.model_entry_mut(id).and_then(|e| e.proxy.as_deref_mut()) else { return };
    let first = p.list.is_none();
    let ops = match said.since(p.seen).filter(|_| !first) {
        Some(ops) => ops.to_vec(),
        None => vec![ModelOp::reset()],
    };
    if ops.is_empty() {
        return;
    }
    (p.source, p.seen) = (None, said.end());
    p.list = Some(Box::new(rows.to_vec()));
    with_proxy(cx, id, order, ops, |map, rows, log, ops| map.source_ops(rows, log, ops));
}

/// Another source (the same one again does nothing more than [`update`]).
pub fn set_source<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, source: Option<ModelId<Row>>, order: &mut Order<'_, Row>) {
    let source = source.filter(|&s| s != id);
    let end = cx.model_log(source).map_or(0, ModelLog::end);
    let Some(p) = cx.model_entry_mut(id).and_then(|e| e.proxy.as_deref_mut()) else { return };
    if p.source == source.map(ModelId::idx) {
        update(cx, id, order);
        return;
    }
    (p.source, p.seen, p.list) = (source.map(ModelId::idx), end, None);
    with_proxy(cx, id, order, Vec::new(), |map, rows, log, _| map.start_again(rows, log));
}

/// `sortBy`, `ascending`, `sortLocaleAware` and the language version it is asked under.
pub fn set_sort<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, key: i32, ascending: bool, locale_aware: bool, epoch: u32, order: &mut Order<'_, Row>) {
    with_proxy(cx, id, order, Vec::new(), |map, rows, log, ops| {
        map.source_ops(rows, log, ops);
        map.set_sort(rows, log, key, ascending, locale_aware, epoch);
    });
}

/// What the filter reads changed.
pub fn refilter<Row: 'static>(cx: &mut Cx, id: ModelId<Row>, order: &mut Order<'_, Row>) {
    with_proxy(cx, id, order, Vec::new(), |map, rows, log, ops| {
        map.source_ops(rows, log, ops);
        map.refilter(rows, log);
    });
}

/// The source row of row `i`, or -1.
pub fn map_to_source<Row>(cx: &Cx, id: ModelId<Row>, i: i32) -> i32 {
    cx.model_entry(id).and_then(|e| e.proxy.as_deref()).map_or(-1, |p| p.map.map_to_source(i))
}

/// The row showing source row `s`, or -1.
pub fn map_from_source<Row>(cx: &Cx, id: ModelId<Row>, s: i32) -> i32 {
    cx.model_entry(id).and_then(|e| e.proxy.as_deref()).map_or(-1, |p| p.map.map_from_source(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{VecModel, apply_op};

    /// Numbers, sorted by value, the filter keeping those under `below`.
    struct Numbers {
        v: Vec<i32>,
        below: i32,
    }
    impl Rows for Numbers {
        fn count(&self) -> i32 {
            self.v.len() as i32
        }
        fn keeps(&mut self, s: i32) -> bool {
            self.v[s as usize] < self.below
        }
        fn compare(&mut self, a: i32, b: i32, _key: i32, _aware: bool) -> i32 {
            self.v[a as usize].cmp(&self.v[b as usize]) as i32
        }
    }

    fn shown(m: &SortMap, r: &Numbers) -> Vec<i32> {
        (0..m.count()).map(|i| r.v[m.map_to_source(i) as usize]).collect()
    }

    fn said(log: &ModelLog, from: u64) -> Vec<ModelOp> {
        log.since(from).map(<[ModelOp]>::to_vec).unwrap_or_default()
    }

    fn sorted(v: Vec<i32>) -> (SortMap, Numbers, ModelLog) {
        let (mut m, mut r, mut log) = (SortMap::default(), Numbers { v, below: 100 }, ModelLog::new());
        m.set_sort(&mut r, &mut log, 0, true, false, 0);
        (m, r, log)
    }

    #[test]
    fn a_row_comes_where_it_sorts() {
        let (mut m, mut r, mut log) = sorted(vec![30, 10, 20]);
        assert_eq!((shown(&m, &r), said(&log, 0)), (vec![10, 20, 30], vec![ModelOp::reset()]));
        let at = log.end();
        r.v.insert(0, 15);
        m.source_inserted(&mut r, &mut log, 0, 0);
        assert_eq!((shown(&m, &r), said(&log, at)), (vec![10, 15, 20, 30], vec![ModelOp::insert(1, 1)]));
        assert_eq!((m.map_to_source(1), m.map_from_source(0), m.map_to_source(9), m.map_from_source(9)), (0, 1, -1, -1));
        let at = log.end();
        r.v.remove(2); // the 10
        m.source_removed(&mut log, 2, 2);
        assert_eq!((shown(&m, &r), said(&log, at)), (vec![15, 20, 30], vec![ModelOp::remove(0, 0)]));
    }

    #[test]
    fn a_changed_row_moves_comes_or_goes() {
        let (mut m, mut r, mut log) = sorted(vec![10, 20, 30]);
        let at = log.end();
        r.v[0] = 25;
        m.source_changed(&mut r, &mut log, 0, 0, 4);
        assert_eq!(said(&log, at), vec![ModelOp::mv(0, 0, 1), ModelOp::change(1, 1, 4)]);
        let at = log.end();
        r.v[0] = 500;
        m.source_changed(&mut r, &mut log, 0, 0, 4);
        assert_eq!((shown(&m, &r), said(&log, at)), (vec![20, 30], vec![ModelOp::remove(1, 1)]));
    }

    #[test]
    fn a_filter_adds_and_removes_in_runs() {
        let (mut m, mut r, mut log) = sorted(vec![1, 2, 3, 4, 5]);
        let at = log.end();
        r.below = 3;
        m.refilter(&mut r, &mut log);
        assert_eq!((shown(&m, &r), said(&log, at)), (vec![1, 2], vec![ModelOp::remove(2, 4)]));
        let at = log.end();
        r.below = 100;
        m.refilter(&mut r, &mut log);
        assert_eq!(said(&log, at), vec![ModelOp::insert(2, 4)]);
    }

    #[test]
    fn several_changes_are_reached_by_moves() {
        let (mut m, mut r, mut log) = sorted(vec![1, 2, 3, 4]);
        let at = log.end();
        let mut copies: Vec<i32> = (0..4).collect(); // each named by its source row
        r.v[0] = 9;
        r.v[1] = 2;
        m.source_changed(&mut r, &mut log, 0, 1, 1);
        assert_eq!(shown(&m, &r), vec![2, 3, 4, 9]);
        for op in said(&log, at) {
            assert!(apply_op(&mut copies, &op, |_| -1, |_| {}));
        }
        assert_eq!(copies, vec![1, 2, 3, 0]);
    }

    #[test]
    fn reconciling_says_what_a_follower_needs() {
        let mut log = ModelLog::new();
        let mut map = vec![0, 1, 2, 3, 4];
        let mut copies = map.clone();
        let next = [4, 0, 7, 2, 3];
        reconcile_rows(&mut log, &mut map, &next);
        assert_eq!(map, next);
        for op in said(&log, 0) {
            assert!(apply_op(&mut copies, &op, |i| next[i as usize], |_| {}));
        }
        assert_eq!(copies, next);
    }

    /// Review 2026-12-11 A1-A3 (DIL's SortFilterRuntime::many_rows_at_once).
    #[test]
    fn many_rows_at_once() {
        let (mut m, mut r, mut log) = sorted(Vec::new());
        let in_order = |m: &SortMap, r: &Numbers| shown(m, r).windows(2).all(|w| w[0] <= w[1]);

        // a bulk insert is merged in: in order, every row there, said as inserts
        let at = log.end();
        r.v = (0..300).map(|i| (i * 7919) % 90).collect();
        m.source_inserted(&mut r, &mut log, 0, 299);
        assert!(m.count() == 300 && in_order(&m, &r));
        assert!(!said(&log, at).contains(&ModelOp::reset()));

        // more at once than a follower keeps apart: one reset
        let at = log.end();
        let lots: Vec<i32> = (0..6000).map(|i| (i * 104_729) % 95).collect();
        r.v.splice(150..150, lots);
        m.source_inserted(&mut r, &mut log, 150, 6149);
        assert!(m.count() == 6300 && in_order(&m, &r));
        assert_eq!(said(&log, at), vec![ModelOp::reset()]);

        // every key changed: the new order, as one reset (it was a move a row)
        let at = log.end();
        for v in &mut r.v {
            *v = 99 - *v;
        }
        m.source_changed(&mut r, &mut log, 0, 6299, 2);
        assert!(m.count() == 6300 && in_order(&m, &r));
        assert_eq!(said(&log, at), vec![ModelOp::reset()]);

        // rows side by side leave as one notice
        let at = log.end();
        r.v.clear();
        m.source_removed(&mut log, 0, 6299);
        assert_eq!(said(&log, at), vec![ModelOp::remove(0, 6299)]);

        // a few rows whose keys changed still move one by one, and the changes of rows
        // side by side are one notice
        r.v = vec![1, 2, 3, 4];
        m.source_inserted(&mut r, &mut log, 0, 3);
        let at = log.end();
        r.v[0] = 9;
        r.v[1] = 8;
        m.source_changed(&mut r, &mut log, 0, 1, 2);
        assert_eq!(shown(&m, &r), vec![3, 4, 8, 9]);
        assert!(said(&log, at).contains(&ModelOp::change(2, 3, 2)));
    }

    /// A change at one place is one notice, and reaches the same rows.
    #[test]
    fn reconciling_leaves_out_what_both_begin_and_end_with() {
        let mut log = ModelLog::new();
        let mut map = vec![0, 1, 2, 3];
        assert!(!reconcile_rows(&mut log, &mut map, &[0, 1, 7, 8, 2, 3]));
        assert_eq!((map.clone(), said(&log, 0)), (vec![0, 1, 7, 8, 2, 3], vec![ModelOp::insert(2, 3)]));
        let at = log.end();
        assert!(!reconcile_rows(&mut log, &mut map, &[0, 1, 2, 3]));
        assert_eq!((map.clone(), said(&log, at)), (vec![0, 1, 2, 3], vec![ModelOp::remove(3, 3), ModelOp::remove(2, 2)]));
        // a change in the middle: the same rows, its notices from where the middle starts
        let at = log.end();
        let mut copies = map.clone();
        let next = [0, 2, 9, 1, 3];
        assert!(!reconcile_rows(&mut log, &mut map, &next));
        assert_eq!(map, next);
        for op in said(&log, at) {
            assert!(apply_op(&mut copies, &op, |i| next[i as usize], |_| {}));
        }
        assert_eq!(copies, next);
    }

    #[test]
    fn a_proxy_in_the_context_follows_its_source_when_asked() {
        let mut cx = Cx::manual();
        let src = cx.add_model(VecModel::from_rows(vec![30, 10, 20]));
        let proxy: ModelId<i32> = add(&mut cx);
        let mut keep = |_: &Cx, _: i32, r: &i32| *r < 100;
        let mut order = Order { keep: &mut keep, compare: |a: &i32, b: &i32, _, _| a.cmp(b) as i32 };
        set_source(&mut cx, proxy, Some(src), &mut order);
        set_sort(&mut cx, proxy, 0, true, false, 0, &mut order);
        let rows = |cx: &Cx| (0..cx.model_count(Some(proxy))).map(|i| cx.model_row(Some(proxy), i)).collect::<Vec<i32>>();
        assert_eq!((rows(&cx), map_to_source(&cx, proxy, 0), map_from_source(&cx, proxy, 0)), (vec![10, 20, 30], 1, 2));

        // several changes at once: two inserts, a removal, a changed row
        cx.with_model(src, |m: &mut VecModel<i32>, log| {
            m.append(500, log);
            m.insert(0, 5, log);
            m.remove(2, 1, log); // the 10
            m.set(1, 25, 1, log); // the 30
        });
        let mut copies = vec![10, 20, 30];
        let at = cx.model_log(Some(proxy)).map_or(0, ModelLog::end);
        update(&mut cx, proxy, &mut order);
        assert_eq!(rows(&cx), vec![5, 20, 25]);
        let ops = cx.model_log(Some(proxy)).map(|l| said(l, at)).unwrap_or_default();
        let now = rows(&cx);
        for op in &ops {
            assert!(apply_op(&mut copies, op, |i| now[i as usize], |_| {}));
        }
        assert_eq!(copies.len(), 3);
        assert!(ops.contains(&ModelOp::change(2, 2, 1)));

        cx.remove_model(src);
        update(&mut cx, proxy, &mut order);
        assert_eq!(cx.model_count(Some(proxy)), 0);
    }

    #[test]
    fn a_list_source_is_copied_when_its_log_moves() {
        let mut cx = Cx::manual();
        let proxy: ModelId<i32> = add(&mut cx);
        let mut keep = |_: &Cx, _: i32, r: &i32| *r < 100;
        let mut order = Order { keep: &mut keep, compare: |a: &i32, b: &i32, _, _| a.cmp(b) as i32 };
        set_sort(&mut cx, proxy, 0, true, false, 0, &mut order);
        let (mut list, mut said_by_list) = (vec![3, 1], ModelLog::new());
        update_list(&mut cx, proxy, &list, &said_by_list, &mut order);
        assert_eq!((cx.model_row(Some(proxy), 0), cx.model_row(Some(proxy), 1)), (1, 3));
        list.push(2);
        said_by_list.inserted(2, 2);
        update_list(&mut cx, proxy, &list, &said_by_list, &mut order);
        assert_eq!((cx.model_count(Some(proxy)), cx.model_row(Some(proxy), 1)), (3, 2));
    }

    #[test]
    fn the_sources_own_order_follows_its_moves() {
        let (mut m, mut r, mut log) = (SortMap::default(), Numbers { v: vec![5, 6, 7], below: 100 }, ModelLog::new());
        m.start_again(&mut r, &mut log);
        let at = log.end();
        r.v = vec![6, 7, 5];
        m.source_moved(&mut r, &mut log, 0, 0, 2);
        assert_eq!((shown(&m, &r), said(&log, at)), (vec![6, 7, 5], vec![ModelOp::reset()]));
    }
}
