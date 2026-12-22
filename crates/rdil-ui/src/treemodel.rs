//! Trees, and the rows a TreeView shows of one (dil_tree.h, dil_tree.cpp).
//!
//! A tree's node is named by its path: the child indexes that lead to it from the top, so
//! `[]` is the top -- never shown -- `[2]` its third child and `[2, 0]` that one's first.
//! App code implements [`TreeModel`] for a tree it owns and says what changed
//! ([`TreeNotice`]), as a flat model does. It is kept in the [`Cx`] and named by a
//! [`TreeModelId`], in the shape of the row and table models (D34, D38). [`ListTree`] is a
//! list of structs whose children are a list of the same, as a tree.
//!
//! [`TreeRows`] is the tree as a TreeView shows it: the top level, and after each expanded
//! node its children, depth first. It turns each notice from the tree into the rows it
//! adds, removes or changes, said in its own [`ModelLog`], which a table follows as it
//! follows any model. Which nodes are expanded is the view's, not the tree's, and survives
//! the tree being started again. [`TreeChildren`] is the children of one node.
//!
//! A follower reads the log once a frame (D40). One notice is applied as DIL applies it.
//! With two or more the tree has moved past what the earlier ones describe: what is
//! expanded and the root are carried through each by path alone, and the rows are made
//! again, said as one reset.

use crate::Cx;
use crate::model::{ALL_FIELDS, ModelLog};
use rdil_core::Idx;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

pub type TreePath = Vec<i32>;

/// What native code writes for a tree of its own.
pub trait TreeModel<Row>: 'static {
    /// How many children a node has; the top's are the first level.
    fn child_count(&self, node: &[i32]) -> i32;
    /// A node that exists: what asks checks before it does.
    fn node(&self, path: &[i32]) -> &Row;
}

/// One change, said after it, with inclusive ranges of children.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeNotice {
    Inserted { parent: TreePath, first: i32, last: i32 },
    Removed { parent: TreePath, first: i32, last: i32 },
    /// Children first..=last of `from` went to be children of `to`, the first of them at
    /// index `child` -- both as the tree was before it moved, as a move of rows is said.
    /// They keep what a view knew of them.
    Moved { from: TreePath, first: i32, last: i32, to: TreePath, child: i32 },
    Changed { node: TreePath, fields: u64 },
    Reset,
}

/// What a tree model has said.
#[derive(Clone, Debug, Default)]
pub struct TreeLog {
    revision: u32,
    /// the number of the first notice kept
    base: u64,
    ops: Vec<TreeNotice>,
}

/// How many notices a log keeps for a follower that has not read them: one further behind
/// starts again, as from a reset.
const KEEP: usize = 4096;

impl TreeLog {
    /// Bumped by every notice, as a flat model's is.
    pub fn revision(&self) -> u32 {
        self.revision
    }
    /// The number the next notice will have: where a follower that has read everything is.
    pub fn end(&self) -> u64 {
        self.base + self.ops.len() as u64
    }
    /// The notices from number `from` on, or None when some of them are no longer kept.
    pub fn since(&self, from: u64) -> Option<&[TreeNotice]> {
        if from < self.base {
            return None;
        }
        self.ops.get((from - self.base) as usize..)
    }
    fn say(&mut self, n: TreeNotice) {
        self.revision = self.revision.wrapping_add(1);
        if self.ops.len() >= 2 * KEEP {
            self.ops.drain(..KEEP);
            self.base += KEEP as u64;
        }
        self.ops.push(n);
    }
    pub fn inserted(&mut self, parent: &[i32], first: i32, last: i32) {
        if last >= first {
            self.say(TreeNotice::Inserted { parent: parent.to_vec(), first, last });
        }
    }
    pub fn removed(&mut self, parent: &[i32], first: i32, last: i32) {
        if last >= first {
            self.say(TreeNotice::Removed { parent: parent.to_vec(), first, last });
        }
    }
    pub fn moved(&mut self, from: &[i32], first: i32, last: i32, to: &[i32], child: i32) {
        if last >= first {
            self.say(TreeNotice::Moved { from: from.to_vec(), first, last, to: to.to_vec(), child });
        }
    }
    pub fn changed(&mut self, node: &[i32], fields: u64) {
        if fields != 0 {
            self.say(TreeNotice::Changed { node: node.to_vec(), fields });
        }
    }
    pub fn reset(&mut self) {
        self.say(TreeNotice::Reset);
    }
}

// ---- a list of recursive structs ----

/// A DIL list of recursive structs as a tree. Anything that changes the list is a reset;
/// which nodes a view has expanded outlives it. (DIL's points at the property's vector;
/// this one holds it.)
#[derive(Clone, Debug)]
pub struct ListTree<Row> {
    top: Vec<Row>,
    children: fn(&Row) -> &[Row],
    none: Row,
}

impl<Row: Default> ListTree<Row> {
    pub fn new(top: Vec<Row>, children: fn(&Row) -> &[Row]) -> ListTree<Row> {
        ListTree { top, children, none: Row::default() }
    }

    pub fn set(&mut self, top: Vec<Row>, log: &mut TreeLog) {
        self.top = top;
        log.reset();
    }

    /// The list a node's children are in.
    fn list_of(&self, path: &[i32]) -> Option<&[Row]> {
        let mut v: &[Row] = &self.top;
        for &i in path {
            v = (self.children)(v.get(usize::try_from(i).ok()?)?);
        }
        Some(v)
    }
}

impl<Row: Default + 'static> TreeModel<Row> for ListTree<Row> {
    fn child_count(&self, node: &[i32]) -> i32 {
        self.list_of(node).map_or(0, |v| v.len() as i32)
    }

    fn node(&self, path: &[i32]) -> &Row {
        let Some((&last, parent)) = path.split_last() else { return &self.none };
        self.list_of(parent).and_then(|v| v.get(usize::try_from(last).ok()?)).unwrap_or(&self.none)
    }
}

// ---- the store ----

trait TreeDyn<Row>: TreeModel<Row> {
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<Row: 'static, M: TreeModel<Row>> TreeDyn<Row> for M {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct TreeModelEntry {
    log: TreeLog,
    /// a `Box<dyn TreeDyn<Row>>`
    nodes: Box<dyn Any>,
}

impl std::fmt::Debug for TreeModelEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TreeModelEntry").field("log", &self.log).finish()
    }
}

/// A tree model of the context, by its row type.
pub struct TreeModelId<Row> {
    idx: Idx<TreeModelEntry>,
    _row: PhantomData<fn() -> Row>,
}

impl<Row> Clone for TreeModelId<Row> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<Row> Copy for TreeModelId<Row> {}
impl<Row> PartialEq for TreeModelId<Row> {
    fn eq(&self, o: &Self) -> bool {
        self.idx == o.idx
    }
}
impl<Row> Eq for TreeModelId<Row> {}
impl<Row> std::fmt::Debug for TreeModelId<Row> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TreeModelId({:#x})", self.idx.to_bits())
    }
}

impl Cx {
    pub fn add_tree_model<Row: 'static, M: TreeModel<Row>>(&mut self, m: M) -> TreeModelId<Row> {
        let nodes: Box<dyn TreeDyn<Row>> = Box::new(m);
        TreeModelId { idx: self.tree_models.insert(TreeModelEntry { log: TreeLog::default(), nodes: Box::new(nodes) }), _row: PhantomData }
    }

    pub fn remove_tree_model<Row>(&mut self, id: TreeModelId<Row>) {
        if self.tree_models.remove(id.idx).is_some() {
            self.tree.want_next_frame();
        }
    }

    /// The model, to ask; None when there is none.
    pub fn tree_model<Row: 'static>(&self, m: Option<TreeModelId<Row>>) -> Option<&dyn TreeModel<Row>> {
        let b = self.tree_models.get(m?.idx)?.nodes.downcast_ref::<Box<dyn TreeDyn<Row>>>()?;
        Some(&**b as &dyn TreeModel<Row>)
    }

    pub fn tree_model_revision<Row>(&self, m: Option<TreeModelId<Row>>) -> u32 {
        self.tree_model_log(m).map_or(0, TreeLog::revision)
    }

    pub fn tree_model_log<Row>(&self, m: Option<TreeModelId<Row>>) -> Option<&TreeLog> {
        self.tree_models.get(m?.idx).map(|e| &e.log)
    }

    /// Changes the model, as the type it was made as: `f` is handed the model and its log
    /// to say what it did. A frame is asked for when it said anything. None when the model
    /// is gone or is of another type.
    pub fn with_tree_model<Row: 'static, M: TreeModel<Row>, R>(&mut self, id: TreeModelId<Row>, f: impl FnOnce(&mut M, &mut TreeLog) -> R) -> Option<R> {
        let e = self.tree_models.get_mut(id.idx)?;
        let was = e.log.end();
        let nodes = e.nodes.downcast_mut::<Box<dyn TreeDyn<Row>>>()?;
        let m = nodes.as_any_mut().downcast_mut::<M>()?;
        let r = f(m, &mut e.log);
        if e.log.end() != was {
            self.tree.want_next_frame();
        }
        Some(r)
    }
}

// ---- the rows of a tree ----

/// `p` is under `parent`.
fn under(p: &[i32], parent: &[i32]) -> bool {
    p.len() > parent.len() && p.starts_with(parent)
}

/// A node among children first..=last of `parent`, or under one.
fn among(p: &[i32], parent: &[i32], first: i32, last: i32) -> bool {
    under(p, parent) && p[parent.len()] >= first && p[parent.len()] <= last
}

fn child_of(parent: &[i32], i: i32) -> TreePath {
    let mut p = parent.to_vec();
    p.push(i);
    p
}

/// What names a node apart from where it is.
pub type KeyOf<Row> = fn(&dyn TreeModel<Row>, &[i32]) -> String;

/// The tree as a TreeView shows it. Held by the component showing it. Every method that
/// reads the tree is handed it (`src`), and says what it did to `log`.
#[derive(Debug)]
pub struct TreeRows<Row: 'static> {
    /// the node each row shows, in path order
    rows: Vec<TreePath>,
    /// expanded nodes
    open: BTreeSet<TreePath>,
    /// the node the top level is the children of
    root: TreePath,
    /// expandKey: lets what is expanded outlive the tree being replaced. Set before the
    /// rows are used.
    pub key_of: Option<KeyOf<Row>>,
    /// each open node's keys from the top, beside its path
    keyed: BTreeMap<TreePath, Vec<String>>,
    /// the number of the next notice of the tree's log to read
    seen: u64,
    pub log: ModelLog,
}

impl<Row: 'static> Default for TreeRows<Row> {
    fn default() -> TreeRows<Row> {
        TreeRows { rows: Vec::new(), open: BTreeSet::new(), root: Vec::new(), key_of: None, keyed: BTreeMap::new(), seen: 0, log: ModelLog::new() }
    }
}

impl<Row: 'static> TreeRows<Row> {
    pub fn count(&self) -> i32 {
        self.rows.len() as i32
    }

    fn valid(&self, row: i32) -> bool {
        row >= 0 && row < self.count()
    }

    /// 0 at the top level; -1 for no row.
    pub fn depth(&self, row: i32) -> i32 {
        if self.valid(row) { (self.rows[row as usize].len() - self.root.len()) as i32 - 1 } else { -1 }
    }

    pub fn has_children(&self, src: &dyn TreeModel<Row>, row: i32) -> bool {
        self.valid(row) && src.child_count(&self.rows[row as usize]) > 0
    }

    pub fn is_expanded(&self, row: i32) -> bool {
        self.valid(row) && self.open.contains(&self.rows[row as usize])
    }

    /// The row showing a node, or -1 when it does not show. The rows are in path order.
    pub fn row_of(&self, path: &[i32]) -> i32 {
        self.rows.binary_search_by(|p| p.as_slice().cmp(path)).map_or(-1, |i| i as i32)
    }

    pub fn path_of(&self, row: i32) -> &[i32] {
        if self.valid(row) { &self.rows[row as usize] } else { &[] }
    }

    pub fn root(&self) -> &[i32] {
        &self.root
    }

    /// The node a row shows (DIL's `row(i)`).
    pub fn row<'a>(&self, src: &'a dyn TreeModel<Row>, i: i32) -> &'a Row {
        src.node(self.path_of(i))
    }

    /// The rows [lo, hi) of the children first..=last of `parent` and everything under.
    fn block_rows(&self, parent: &[i32], first: i32, last: i32) -> (usize, usize) {
        let (a, b) = (child_of(parent, first), child_of(parent, last + 1));
        let lo = self.rows.partition_point(|p| *p < a);
        (lo, lo + self.rows[lo..].partition_point(|p| *p < b))
    }

    /// A node's children, and theirs where they are expanded, depth first.
    fn visible_under(&self, src: &dyn TreeModel<Row>, node: &[i32], out: &mut Vec<TreePath>) {
        for i in 0..src.child_count(node) {
            let path = child_of(node, i);
            out.push(path.clone());
            if self.open.contains(&path) {
                self.visible_under(src, &path, out);
            }
        }
    }

    /// The row after a row's visible descendants.
    fn subtree_end(&self, row: i32) -> i32 {
        let d = self.rows[row as usize].len();
        let mut r = row + 1;
        while r < self.count() && self.rows[r as usize].len() > d {
            r += 1;
        }
        r
    }

    /// Another tree, or the first: its keys are its own. `said` is its log.
    pub fn set_source(&mut self, src: &dyn TreeModel<Row>, said: &TreeLog) {
        self.seen = said.end();
        self.keyed.clear();
        self.keep_keys(src);
        self.rebuild(src);
    }

    fn rebuild(&mut self, src: &dyn TreeModel<Row>) {
        let mut rows = Vec::new();
        self.visible_under(src, &self.root, &mut rows);
        self.rows = rows;
        self.log.reset();
    }

    /// The tree is gone.
    pub fn gone(&mut self) {
        self.rows.clear();
        self.log.reset();
    }

    /// Opens `path` and, `levels` deep (< 0: all), what is under it.
    fn open_below(&mut self, src: &dyn TreeModel<Row>, path: &[i32], levels: i32, opened: &mut Vec<TreePath>) {
        if levels == 0 {
            return;
        }
        let n = src.child_count(path);
        if n == 0 {
            return;
        }
        if self.open.insert(path.to_vec()) {
            opened.push(path.to_vec());
        }
        if levels == 1 {
            return;
        }
        for i in 0..n {
            self.open_below(src, &child_of(path, i), if levels < 0 { -1 } else { levels - 1 }, opened);
        }
    }

    /// The rows [lo, hi) are what shows under `node`; after open_below() more do. Brings
    /// them in, one splice and one notice per run of new rows.
    fn show_opened(&mut self, src: &dyn TreeModel<Row>, node: &[i32], lo: usize, hi: usize, opened: &[TreePath]) {
        let mut want = Vec::new();
        self.visible_under(src, node, &mut want);
        // What shows already is a part of what should, in the same order.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let have = hi - lo;
        let (mut kept, mut k) = (0, 0);
        while k < want.len() {
            if kept < have && self.rows[lo + kept] == want[k] {
                kept += 1;
                k += 1;
                continue;
            }
            let from = k;
            while k < want.len() && !(kept < have && self.rows[lo + kept] == want[k]) {
                k += 1;
            }
            runs.push((from, k));
        }

        // Many runs are one splice and a reset instead.
        if runs.len() > 64 {
            self.rows.splice(lo..hi, want);
            self.log.reset();
            return;
        }
        // Their `expanded` changed: for rows that showed already, before the rows under
        // them come; for rows that come with them, after.
        let (mut showed, mut came) = (Vec::new(), Vec::new());
        for p in opened {
            let r = self.row_of(p);
            if r >= 0 {
                showed.push(r);
            } else {
                came.push(p);
            }
        }
        self.say_changed(showed);
        for &(from, to) in &runs {
            let at = lo + from;
            self.rows.splice(at..at, want[from..to].iter().cloned());
            self.log.inserted(at as i32, (at + to - from) as i32 - 1);
        }
        let later = came.into_iter().map(|p| self.row_of(p)).filter(|&r| r >= 0).collect();
        self.say_changed(later);
    }

    /// In runs of rows next to each other.
    fn say_changed(&mut self, mut rows: Vec<i32>) {
        rows.sort_unstable();
        let mut i = 0;
        while i < rows.len() {
            let mut j = i + 1;
            while j < rows.len() && rows[j] == rows[j - 1] + 1 {
                j += 1;
            }
            self.log.changed(rows[i], rows[j - 1], ALL_FIELDS);
            i = j;
        }
    }

    fn expand_at(&mut self, src: &dyn TreeModel<Row>, row: i32, levels: i32) {
        if !self.valid(row) || levels == 0 {
            return;
        }
        let path = self.rows[row as usize].clone();
        let mut opened = Vec::new();
        self.open_below(src, &path, levels, &mut opened);
        if !opened.is_empty() {
            let end = self.subtree_end(row);
            self.show_opened(src, &path, row as usize + 1, end as usize, &opened);
        }
    }

    fn collapse_at(&mut self, row: i32, recursively: bool) {
        if !self.valid(row) {
            return;
        }
        let path = self.rows[row as usize].clone();
        if recursively {
            // everything under a node comes right after it in path order
            let gone: Vec<TreePath> = self.open.range(path.clone()..).skip_while(|p| **p == path).take_while(|p| under(p, &path)).cloned().collect();
            for p in gone {
                self.open.remove(&p);
            }
        }
        if !self.open.remove(&path) {
            return;
        }
        let end = self.subtree_end(row);
        self.log.changed(row, row, ALL_FIELDS);
        if end > row + 1 {
            self.rows.drain(row as usize + 1..end as usize);
            self.log.removed(row + 1, end - 1);
        }
    }

    /// Opens a row's node, a level or `levels` of them below it (-1: all); row -1 is every
    /// top-level node. True when something opened: the view's `expanded`.
    pub fn expand_row(&mut self, src: &dyn TreeModel<Row>, row: i32, levels: i32) -> bool {
        let (was_open, was_rows) = (self.open.len(), self.count());
        if row >= 0 {
            if row >= self.count() {
                return false;
            }
            self.expand_at(src, row, levels);
        } else if levels != 0 {
            let mut opened = Vec::new();
            let mut r = 0;
            while r < self.count() {
                let p = self.rows[r as usize].clone();
                self.open_below(src, &p, levels, &mut opened);
                r = self.subtree_end(r);
            }
            if !opened.is_empty() {
                let (root, n) = (self.root.clone(), self.rows.len());
                self.show_opened(src, &root, 0, n, &opened);
            }
        }
        if self.open.len() == was_open && self.count() == was_rows {
            return false;
        }
        self.keep_keys(src);
        true
    }

    /// True when something closed: the view's `collapsed`.
    pub fn collapse_row(&mut self, src: &dyn TreeModel<Row>, row: i32, recursively: bool) -> bool {
        let was_open = self.open.len();
        if row >= 0 {
            if row >= self.count() {
                return false;
            }
            self.collapse_at(row, recursively);
        } else {
            let mut r = 0;
            while r < self.count() {
                self.collapse_at(r, recursively);
                r = self.subtree_end(r);
            }
        }
        if self.open.len() == was_open {
            return false;
        }
        self.keep_keys(src);
        true
    }

    /// Opens every node above `path`, so the node shows. True when something opened.
    pub fn expand_to(&mut self, src: &dyn TreeModel<Row>, path: &[i32]) -> bool {
        let mut opened = false;
        for k in 1..path.len() {
            let r = self.row_of(&path[..k]);
            if r < 0 {
                break; // not under the root, or a path that leads nowhere
            }
            if !self.is_expanded(r) {
                opened |= self.expand_row(src, r, 1);
            }
        }
        opened
    }

    /// rootIndex.
    pub fn set_root(&mut self, src: &dyn TreeModel<Row>, path: &[i32]) {
        if self.root != path {
            self.root = path.to_vec();
            self.rebuild(src);
        }
    }

    // ---- expandKey ----

    fn keys_of(&self, src: &dyn TreeModel<Row>, path: &[i32]) -> Vec<String> {
        (1..=path.len()).map(|k| self.key_of.map_or_else(String::new, |f| f(src, &path[..k]))).collect()
    }

    /// `keyed` in step with `open`.
    fn keep_keys(&mut self, src: &dyn TreeModel<Row>) {
        if self.key_of.is_none() {
            return;
        }
        let open = &self.open;
        self.keyed.retain(|p, _| open.contains(p));
        let new: Vec<TreePath> = self.open.iter().filter(|p| !self.keyed.contains_key(*p)).cloned().collect();
        for p in new {
            let keys = self.keys_of(src, &p);
            self.keyed.insert(p, keys);
        }
    }

    /// The node's keys again, and those of every open node under it.
    fn rekey_under(&mut self, src: &dyn TreeModel<Row>, node: &[i32]) {
        if self.key_of.is_none() {
            return;
        }
        let at: Vec<TreePath> = self.keyed.range(node.to_vec()..).map(|(p, _)| p).take_while(|p| p.starts_with(node)).cloned().collect();
        for p in at {
            let keys = self.keys_of(src, &p);
            self.keyed.insert(p, keys);
        }
    }

    /// A new tree: the nodes whose keys from the top were open are open again.
    fn reopen_by_keys(&mut self, src: &dyn TreeModel<Row>) {
        let Some(key_of) = self.key_of else { return };
        let open_keys: BTreeSet<Vec<String>> = self.keyed.values().cloned().collect();
        let prefixes: BTreeSet<Vec<String>> = open_keys.iter().flat_map(|k| (1..=k.len()).map(|n| k[..n].to_vec())).collect();
        let mut now = BTreeSet::new();
        let mut todo: Vec<(TreePath, Vec<String>)> = vec![(Vec::new(), Vec::new())];
        while let Some((node, keys)) = todo.pop() {
            for i in 0..src.child_count(&node) {
                let child = child_of(&node, i);
                let mut ck = keys.clone();
                ck.push(key_of(src, &child));
                if !prefixes.contains(&ck) {
                    continue;
                }
                if open_keys.contains(&ck) {
                    now.insert(child.clone());
                }
                todo.push((child, ck));
            }
        }
        self.open = now;
    }

    // ---- what the tree said ----

    /// What the tree said since the last look, applied.
    pub fn pull(&mut self, src: &dyn TreeModel<Row>, said: &TreeLog) {
        let from = std::mem::replace(&mut self.seen, said.end());
        match said.since(from) {
            Some([]) => {}
            Some([one]) => self.apply(src, one),
            Some(many) => self.reconcile(src, many),
            None => self.apply(src, &TreeNotice::Reset),
        }
    }

    /// Several at once: what is expanded and the root go where each takes them, by path,
    /// and the rows are made again from the tree as it is now.
    fn reconcile(&mut self, src: &dyn TreeModel<Row>, notices: &[TreeNotice]) {
        self.rows.clear(); // (shift() moves them too: nothing to move)
        let mut replaced = false;
        for n in notices {
            match n {
                TreeNotice::Inserted { parent, first, last } => self.shift(parent, *first, last - first + 1),
                TreeNotice::Removed { parent, first, last } => {
                    if among(&self.root, parent, *first, *last) {
                        self.root.clear();
                    }
                    self.open.retain(|p| !among(p, parent, *first, *last));
                    self.keyed.retain(|p, _| !among(p, parent, *first, *last));
                    self.shift(parent, last + 1, -(last - first + 1));
                }
                TreeNotice::Moved { from, first, last, to, child } => {
                    let m = Move::new(from, *first, *last, to, *child);
                    self.root = m.remap(&self.root);
                    self.open = self.open.iter().map(|p| m.remap(p)).collect();
                    self.keyed = std::mem::take(&mut self.keyed).into_iter().map(|(p, k)| (m.remap(&p), k)).collect();
                }
                TreeNotice::Changed { .. } => {}
                TreeNotice::Reset => replaced = true,
            }
        }
        if replaced && !self.keyed.is_empty() {
            self.reopen_by_keys(src);
        }
        self.keyed.clear();
        self.keep_keys(src);
        self.rebuild(src);
    }

    /// One notice, applied with the tree as it is just after that change.
    pub fn apply(&mut self, src: &dyn TreeModel<Row>, notice: &TreeNotice) {
        match notice {
            TreeNotice::Inserted { parent, first, last } => self.tree_inserted(src, parent, *first, *last),
            TreeNotice::Removed { parent, first, last } => self.tree_removed(src, parent, *first, *last),
            TreeNotice::Moved { from, first, last, to, child } => self.tree_moved(src, from, *first, *last, to, *child),
            TreeNotice::Changed { node, fields } => {
                // a node renamed may have a new key, and so may every open one under it
                self.rekey_under(src, node);
                let r = self.row_of(node);
                if r >= 0 {
                    self.log.changed(r, r, *fields);
                }
            }
            TreeNotice::Reset => {
                // what was open stays open where the same keys lead
                if self.key_of.is_some() && !self.keyed.is_empty() {
                    self.reopen_by_keys(src);
                    self.keyed.clear();
                    self.keep_keys(src);
                }
                self.rebuild(src);
            }
        }
    }

    /// Every node after child `from` of `parent`, with its descendants, moves along by
    /// `by`: in the rows, in what is expanded, in the keys and the root.
    fn shift(&mut self, parent: &[i32], from: i32, by: i32) {
        let d = parent.len();
        let moved = |p: &mut TreePath| {
            if under(p, parent) && p[d] >= from {
                p[d] += by;
            }
        };
        self.rows.iter_mut().for_each(moved);
        self.open = std::mem::take(&mut self.open)
            .into_iter()
            .map(|mut p| {
                moved(&mut p);
                p
            })
            .collect();
        // a node that moves along keeps its own keys
        self.keyed = std::mem::take(&mut self.keyed)
            .into_iter()
            .map(|(mut p, k)| {
                moved(&mut p);
                (p, k)
            })
            .collect();
        moved(&mut self.root);
    }

    fn tree_inserted(&mut self, src: &dyn TreeModel<Row>, parent: &[i32], first: i32, last: i32) {
        let k = last - first + 1;
        self.shift(parent, first, k);
        let top = parent == self.root;
        let prow = if top { -1 } else { self.row_of(parent) };
        if !(top || (prow >= 0 && self.open.contains(parent))) {
            if prow >= 0 {
                self.log.changed(prow, prow, ALL_FIELDS); // it may have children now
            }
            self.keep_keys(src);
            return;
        }
        // Where child `first` goes: after the previous child's rows, or right after the
        // parent.
        let mut at = prow + 1;
        if first > 0 {
            let r = self.row_of(&child_of(parent, first - 1));
            if r >= 0 {
                at = self.subtree_end(r);
            }
        }
        self.rows.splice(at as usize..at as usize, (first..=last).map(|i| child_of(parent, i)));
        self.log.inserted(at, at + k - 1);
        if prow >= 0 && src.child_count(parent) == k {
            self.log.changed(prow, prow, ALL_FIELDS); // it had none before
        }
        self.keep_keys(src);
    }

    fn tree_removed(&mut self, src: &dyn TreeModel<Row>, parent: &[i32], first: i32, last: i32) {
        let k = last - first + 1;
        // The node the view is rooted at, or one above it, is among them.
        let root_gone = among(&self.root, parent, first, last);
        let (lo, hi) = self.block_rows(parent, first, last);
        self.open.retain(|p| !among(p, parent, first, last));
        // their keys too, before shift() moves the siblings after them onto their paths
        self.keyed.retain(|p, _| !among(p, parent, first, last));
        if root_gone {
            self.root.clear();
            self.shift(parent, last + 1, -k);
            self.rebuild(src);
            self.keep_keys(src);
            return;
        }
        self.rows.drain(lo..hi);
        self.shift(parent, last + 1, -k);
        if hi > lo {
            self.log.removed(lo as i32, hi as i32 - 1);
        }
        let prow = if parent == self.root { -1 } else { self.row_of(parent) };
        if prow >= 0 {
            self.log.changed(prow, prow, ALL_FIELDS);
        }
        self.keep_keys(src);
    }

    fn tree_moved(&mut self, src: &dyn TreeModel<Row>, from: &[i32], first: i32, last: i32, to: &[i32], child: i32) {
        let m = Move::new(from, first, last, to, child);
        let root = m.remap(&self.root);
        let open: BTreeSet<TreePath> = self.open.iter().map(|p| m.remap(p)).collect();
        self.keyed = std::mem::take(&mut self.keyed).into_iter().map(|(p, k)| (m.remap(&p), k)).collect();

        if m.moves(&self.root) {
            // the whole view moved with its root: only the paths change
            for p in &mut self.rows {
                *p = m.remap(p);
            }
            self.open = open;
            self.root = root;
            self.rekey_block(src, &m);
            self.keep_keys(src);
            return;
        }

        // The block's rows go out of the rows; the rest are where they are now.
        let (lo, hi) = self.block_rows(from, first, last);
        if hi > lo {
            self.rows.drain(lo..hi);
            self.log.removed(lo as i32, hi as i32 - 1);
        }
        for p in &mut self.rows {
            *p = m.remap(p);
        }
        self.open = open;
        self.root = root;

        // The old parent's row: it may have no children now.
        let old_parent = m.take_out(from);
        let frow = if old_parent == self.root { -1 } else { self.row_of(&old_parent) };
        if frow >= 0 {
            self.log.changed(frow, frow, ALL_FIELDS);
        }

        // The block's rows, back under its new parent -- if that shows.
        let top = m.dest == self.root;
        let prow = if top { -1 } else { self.row_of(&m.dest) };
        if top || (prow >= 0 && self.open.contains(&m.dest)) {
            let mut at = prow + 1;
            if m.dest_at > 0 {
                let r = self.row_of(&child_of(&m.dest, m.dest_at - 1));
                if r >= 0 {
                    at = self.subtree_end(r);
                }
            }
            let mut add = Vec::new();
            for i in 0..m.count() {
                let p = child_of(&m.dest, m.dest_at + i);
                let open = self.open.contains(&p);
                add.push(p.clone());
                if open {
                    self.visible_under(src, &p, &mut add);
                }
            }
            let n = add.len() as i32;
            self.rows.splice(at as usize..at as usize, add);
            self.log.inserted(at, at + n - 1);
        }
        if prow >= 0 {
            self.log.changed(prow, prow, ALL_FIELDS);
        }
        self.rekey_block(src, &m);
        self.keep_keys(src);
    }

    /// The moved nodes have a new parent: their keys from the top are asked again.
    fn rekey_block(&mut self, src: &dyn TreeModel<Row>, m: &Move) {
        for i in 0..m.count() {
            self.rekey_under(src, &child_of(&m.dest, m.dest_at + i));
        }
    }
}

/// Where each node goes in a move: the moved ones to their new place, the others as the
/// block takes its places out of the old parent and into the new one.
struct Move<'a> {
    from: &'a [i32],
    first: i32,
    last: i32,
    /// the new parent, and the first one's index there, once they are out
    dest: TreePath,
    dest_at: i32,
}

impl<'a> Move<'a> {
    fn new(from: &'a [i32], first: i32, last: i32, to: &[i32], child: i32) -> Move<'a> {
        let mut m = Move { from, first, last, dest: Vec::new(), dest_at: 0 };
        m.dest = m.take_out(to);
        m.dest_at = if to == from && child > last { child - m.count() } else { child };
        m
    }

    fn count(&self) -> i32 {
        self.last - self.first + 1
    }

    fn moves(&self, p: &[i32]) -> bool {
        among(p, self.from, self.first, self.last)
    }

    fn take_out(&self, p: &[i32]) -> TreePath {
        let mut q = p.to_vec();
        let d = self.from.len();
        if under(p, self.from) && p[d] > self.last {
            q[d] -= self.count();
        }
        q
    }

    fn remap(&self, p: &[i32]) -> TreePath {
        let d = self.from.len();
        if self.moves(p) {
            let mut q = child_of(&self.dest, self.dest_at + (p[d] - self.first));
            q.extend_from_slice(&p[d + 1..]);
            return q;
        }
        let mut q = self.take_out(p);
        let dd = self.dest.len();
        if under(&q, &self.dest) && q[dd] >= self.dest_at {
            q[dd] += self.count();
        }
        q
    }
}

// ---- the children of one node ----

/// The children of one node of a tree, as a flat model -- what a DelegateModel's
/// `rootIndex` shows of a tree. The node is followed as a lasting index is: siblings coming
/// or going before it, or a move that takes it along, change its path and not what is
/// shown; the node itself going takes the view back to the top.
#[derive(Debug, Default)]
pub struct TreeChildren {
    root: TreePath,
    seen: u64,
    pub log: ModelLog,
}

impl TreeChildren {
    pub fn root(&self) -> &[i32] {
        &self.root
    }

    pub fn set_root(&mut self, path: &[i32]) {
        if self.root != path {
            self.root = path.to_vec();
            self.log.reset();
        }
    }

    /// Another tree, whose log is `said`, or none.
    pub fn reset(&mut self, said: Option<&TreeLog>) {
        self.seen = said.map_or(0, |l| l.end());
        self.log.reset();
    }

    /// What the tree said since the last look: one notice as it is, several as one reset
    /// with the node followed through each.
    pub fn pull(&mut self, said: &TreeLog) {
        let from = std::mem::replace(&mut self.seen, said.end());
        match said.since(from) {
            Some([]) => {}
            Some([one]) => self.apply(one),
            Some(many) => {
                let rows = std::mem::take(&mut self.log);
                for n in many {
                    self.apply(n);
                }
                self.log = rows;
                self.log.reset();
            }
            None => self.log.reset(),
        }
    }

    pub fn count<Row: 'static>(&self, src: &dyn TreeModel<Row>) -> i32 {
        src.child_count(&self.root)
    }

    pub fn row<'a, Row: 'static>(&self, src: &'a dyn TreeModel<Row>, i: i32) -> &'a Row {
        src.node(&child_of(&self.root, i))
    }

    /// `p` is on the way to the root, whose children moving can move the root itself.
    fn above(&self, p: &[i32]) -> bool {
        under(&self.root, p)
    }

    pub fn apply(&mut self, notice: &TreeNotice) {
        match notice {
            TreeNotice::Inserted { parent, first, last } => {
                if *parent == self.root {
                    self.log.inserted(*first, *last);
                } else if self.above(parent) && self.root[parent.len()] >= *first {
                    self.root[parent.len()] += last - first + 1; // the same node, further along
                }
            }
            TreeNotice::Removed { parent, first, last } => {
                if *parent == self.root {
                    self.log.removed(*first, *last);
                    return;
                }
                if !self.above(parent) {
                    return;
                }
                let at = &mut self.root[parent.len()];
                if *at > *last {
                    *at -= last - first + 1; // the same node, nearer the front
                } else if *at >= *first {
                    self.root.clear(); // it went: the top
                    self.log.reset();
                }
            }
            TreeNotice::Moved { from, first, last, to, child } => {
                let now = Move::new(from, *first, *last, to, *child).remap(&self.root);
                let touches = *from == self.root || *to == self.root;
                self.root = now;
                if touches {
                    self.log.reset(); // rows left or came under it
                }
            }
            TreeNotice::Changed { node, fields } => {
                if node.len() == self.root.len() + 1 && node.starts_with(&self.root) {
                    let i = node[self.root.len()];
                    self.log.changed(i, i, *fields);
                }
            }
            TreeNotice::Reset => self.log.reset(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelOp, ModelQueue};

    #[derive(Clone, Debug, Default)]
    struct N {
        name: &'static str,
        kids: Vec<N>,
    }

    fn kids(n: &N) -> &[N] {
        &n.kids
    }

    fn n(name: &'static str, kids: Vec<N>) -> N {
        N { name, kids }
    }

    fn names(rows: &TreeRows<N>, src: &ListTree<N>) -> Vec<&'static str> {
        (0..rows.count()).map(|i| rows.row(src, i).name).collect()
    }

    #[test]
    fn rows_open_close_and_follow_the_tree() {
        let mut src = ListTree::new(vec![n("a", vec![n("a1", vec![n("a11", vec![])]), n("a2", vec![])]), n("b", vec![])], kids);
        let mut rows: TreeRows<N> = TreeRows::default();
        rows.set_source(&src, &TreeLog::default());
        assert_eq!(names(&rows, &src), ["a", "b"]);
        assert!(rows.expand_row(&src, 0, -1));
        assert_eq!(names(&rows, &src), ["a", "a1", "a11", "a2", "b"]);
        assert_eq!((rows.depth(2), rows.row_of(&[0, 1])), (2, 3));

        let mut q = ModelQueue::default();
        q.follow(1, Some(&rows.log));
        q.clear();
        src.top.insert(0, n("z", vec![]));
        rows.apply(&src, &TreeNotice::Inserted { parent: vec![], first: 0, last: 0 });
        q.pull(&rows.log);
        assert_eq!(q.ops(), [ModelOp::insert(0, 0)]);
        assert_eq!(names(&rows, &src), ["z", "a", "a1", "a11", "a2", "b"]);

        assert!(rows.collapse_row(&src, 1, false));
        assert_eq!(names(&rows, &src), ["z", "a", "b"]);
        assert!(rows.expand_row(&src, 1, 1));
        // a1 was left open
        assert_eq!(names(&rows, &src), ["z", "a", "a1", "a11", "a2", "b"]);
    }

    #[test]
    fn several_notices_are_one_reset_and_what_was_open_stays_open() {
        let mut src = ListTree::new(vec![n("a", vec![n("a1", vec![])]), n("b", vec![])], kids);
        let mut said = TreeLog::default();
        let mut rows: TreeRows<N> = TreeRows::default();
        rows.set_source(&src, &said);
        rows.expand_row(&src, 0, 1);
        let mut q = ModelQueue::default();
        q.follow(1, Some(&rows.log));
        q.clear();
        src.top.insert(0, n("y", vec![]));
        said.inserted(&[], 0, 0);
        src.top.insert(0, n("z", vec![]));
        said.inserted(&[], 0, 0);
        rows.pull(&src, &said);
        q.pull(&rows.log);
        assert_eq!(q.ops(), [ModelOp::reset()]);
        assert_eq!(names(&rows, &src), ["z", "y", "a", "a1", "b"]);
    }

    #[test]
    fn a_rooted_view_follows_its_node() {
        let mut kids_of = TreeChildren::default();
        kids_of.set_root(&[1]);
        kids_of.apply(&TreeNotice::Inserted { parent: vec![], first: 0, last: 1 });
        assert_eq!(kids_of.root(), [3]);
        kids_of.apply(&TreeNotice::Moved { from: vec![], first: 3, last: 3, to: vec![], child: 0 });
        assert_eq!(kids_of.root(), [0]);
        kids_of.apply(&TreeNotice::Removed { parent: vec![], first: 0, last: 0 });
        assert!(kids_of.root().is_empty());
    }
}
