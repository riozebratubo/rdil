//! A TreeView's rows as a model of the context (DIL's `TreeRows` is a `Model<Row>`):
//! treemodel.rs's [`TreeRows`] over a tree model, or over a list of recursive structs
//! held here as a [`ListTree`]. Brought up to date by the owning component, as the other
//! proxies are (D37). Its log is the rows' own.

use crate::cx::Cx;
use crate::model::{ModelId, ModelLog};
use crate::treemodel::{KeyOf, ListTree, TreeLog, TreeModel, TreeModelId, TreeRows};
use std::any::Any;

/// What the model store asks of a tree's rows without knowing their type.
pub(crate) trait TreeEntry {
    fn log(&self) -> &ModelLog;
    fn count(&self) -> i32;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub(crate) struct TreeProxy<Row: 'static> {
    rows: TreeRows<Row>,
    source: Option<TreeModelId<Row>>,
    /// a list property as the source, and what it says
    list: Option<(ListTree<Row>, TreeLog)>,
    read: for<'a> fn(&'a TreeProxy<Row>, &'a Cx, i32) -> Option<&'a Row>,
}

impl<Row: 'static> TreeEntry for TreeProxy<Row> {
    fn log(&self) -> &ModelLog {
        &self.rows.log
    }
    fn count(&self) -> i32 {
        self.rows.count()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl<Row: Default + 'static> TreeProxy<Row> {
    fn source<'a>(&'a self, cx: &'a Cx) -> Option<(&'a dyn TreeModel<Row>, &'a TreeLog)> {
        match &self.list {
            Some((tree, said)) => Some((tree, said)),
            None => Some((cx.tree_model(self.source)?, cx.tree_model_log(self.source)?)),
        }
    }
}

/// Rows with no tree yet. They go with [`Cx::remove_model`].
pub fn add<Row: Default + 'static>(cx: &mut Cx) -> ModelId<Row> {
    cx.add_tree_proxy(Box::new(TreeProxy::<Row> { rows: TreeRows::default(), source: None, list: None, read: read_row::<Row> }))
}

/// Takes the rows out, so the context's tree can be read while `f` works on them; asks
/// for a frame when they said anything.
fn with<Row: Default + 'static, R: Default>(cx: &mut Cx, id: ModelId<Row>, f: impl FnOnce(&mut TreeProxy<Row>, &Cx) -> R) -> R {
    let Some(mut held) = cx.model_entry_mut(id).and_then(|e| e.tree.take()) else { return R::default() };
    let mut out = R::default();
    let mut spoke = false;
    if let Some(p) = held.as_any_mut().downcast_mut::<TreeProxy<Row>>() {
        let was = p.rows.log.end();
        out = f(p, cx);
        spoke = p.rows.log.end() != was;
    }
    if let Some(e) = cx.model_entry_mut(id) {
        e.tree = Some(held);
    }
    if spoke {
        cx.tree.want_next_frame();
    }
    out
}

/// What a method of the rows does, handed the tree.
fn on<Row: Default + 'static, R: Default>(cx: &mut Cx, id: ModelId<Row>, f: impl FnOnce(&mut TreeRows<Row>, &dyn TreeModel<Row>) -> R) -> R {
    update(cx, id);
    with(cx, id, |p, cx| {
        let TreeProxy { rows, source, list, .. } = p;
        match list {
            Some((tree, _)) => f(rows, tree),
            None => cx.tree_model(*source).map_or_else(R::default, |src| f(rows, src)),
        }
    })
}

/// Brings them up to date with what the tree has said.
pub fn update<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>) {
    with(cx, id, |p, cx| {
        let TreeProxy { rows, source, list, .. } = p;
        match list {
            Some((tree, said)) => rows.pull(tree, said),
            None => match (cx.tree_model(*source), cx.tree_model_log(*source)) {
                (Some(src), Some(said)) => rows.pull(src, said),
                _ => {
                    // the tree is gone
                    if source.take().is_some() {
                        rows.gone();
                    }
                }
            },
        }
    });
}

/// Another tree (the same one again does nothing more than [`update`]).
pub fn set_source<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>, tree: Option<TreeModelId<Row>>) {
    let same = cx.model_entry(id).and_then(|e| e.tree.as_deref()).and_then(|t| t.as_any().downcast_ref::<TreeProxy<Row>>()).is_some_and(|p| p.list.is_none() && p.source == tree);
    if same {
        update(cx, id);
        return;
    }
    with(cx, id, |p, cx| {
        (p.source, p.list) = (tree, None);
        match (cx.tree_model(tree), cx.tree_model_log(tree)) {
            (Some(src), Some(said)) => p.rows.set_source(src, said),
            _ => p.rows.gone(),
        }
    });
}

/// A list property as the tree: its rows now. Anything that changed it is a reset; what
/// is expanded outlives it.
pub fn set_list<Row: Clone + Default + 'static>(cx: &mut Cx, id: ModelId<Row>, top: &[Row], children: fn(&Row) -> &[Row]) {
    let top = top.to_vec();
    with(cx, id, |p, _| match &mut p.list {
        Some((tree, said)) => {
            tree.set(top, said);
            p.rows.pull(tree, said);
        }
        None => {
            let (tree, said) = (ListTree::new(top, children), TreeLog::default());
            p.rows.set_source(&tree, &said);
            (p.source, p.list) = (None, Some((tree, said)));
        }
    });
}

/// expandKey. Set before the rows are used.
pub fn set_key<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>, key_of: KeyOf<Row>) {
    with(cx, id, |p, _| p.rows.key_of = Some(key_of));
}

/// Opens a row (`levels` deep, -1 all; row -1 every top-level one). True when something
/// opened.
pub fn expand_row<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>, row: i32, levels: i32) -> bool {
    on(cx, id, |r, src| r.expand_row(src, row, levels))
}

pub fn collapse_row<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>, row: i32, recursively: bool) -> bool {
    on(cx, id, |r, src| r.collapse_row(src, row, recursively))
}

pub fn expand_to<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>, path: &[i32]) -> bool {
    on(cx, id, |r, src| r.expand_to(src, path))
}

/// The row a node shows on, -1 when it shows on none.
pub fn row_of<Row: 'static>(cx: &Cx, id: ModelId<Row>, path: &[i32]) -> i32 {
    rows(cx, id).map_or(-1, |r| r.row_of(path))
}

pub fn set_root<Row: Default + 'static>(cx: &mut Cx, id: ModelId<Row>, path: &[i32]) {
    on(cx, id, |r, src| r.set_root(src, path));
}

/// The rows, to ask them about a row.
pub fn rows<Row: 'static>(cx: &Cx, id: ModelId<Row>) -> Option<&TreeRows<Row>> {
    cx.model_entry(id)?.tree.as_deref()?.as_any().downcast_ref::<TreeProxy<Row>>().map(|p| &p.rows)
}

pub fn depth<Row: 'static>(cx: &Cx, id: ModelId<Row>, row: i32) -> i32 {
    rows(cx, id).map_or(0, |r| r.depth(row))
}

pub fn is_expanded<Row: 'static>(cx: &Cx, id: ModelId<Row>, row: i32) -> bool {
    rows(cx, id).is_some_and(|r| r.is_expanded(row))
}

pub fn has_children<Row: Default + 'static>(cx: &Cx, id: ModelId<Row>, row: i32) -> bool {
    let Some(p) = cx.model_entry(id).and_then(|e| e.tree.as_deref()).and_then(|t| t.as_any().downcast_ref::<TreeProxy<Row>>()) else { return false };
    p.source(cx).is_some_and(|(src, _)| row >= 0 && row < p.rows.count() && p.rows.has_children(src, row))
}

/// Row `i`, where the tree keeps it.
pub(crate) fn row<'a, Row: 'static>(cx: &'a Cx, t: &'a dyn TreeEntry, i: i32) -> Option<&'a Row> {
    let p = t.as_any().downcast_ref::<TreeProxy<Row>>()?;
    if i < 0 || i >= p.rows.count() {
        return None;
    }
    (p.read)(p, cx, i)
}

/// (reading a ListTree needs a Row with a default, which `add` has and the model store
/// does not)
fn read_row<'a, Row: Default + 'static>(p: &'a TreeProxy<Row>, cx: &'a Cx, i: i32) -> Option<&'a Row> {
    p.source(cx).map(|(src, _)| p.rows.row(src, i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Node {
        name: i32,
        under: Vec<Node>,
    }

    #[test]
    fn a_list_tree_is_followed_as_a_model() {
        let mut cx = Cx::manual();
        let id: ModelId<Node> = add(&mut cx);
        let top = vec![Node { name: 1, under: vec![Node { name: 2, under: Vec::new() }] }, Node { name: 3, under: Vec::new() }];
        set_list(&mut cx, id, &top, |n| &n.under);
        assert_eq!((cx.model_count(Some(id)), has_children(&cx, id, 0), depth(&cx, id, 0)), (2, true, 0));
        assert!(expand_row(&mut cx, id, 0, 1));
        let names: Vec<i32> = (0..cx.model_count(Some(id))).map(|i| cx.model_row_ref(Some(id), i).map_or(-1, |n| n.name)).collect();
        assert_eq!(names, vec![1, 2, 3]);
        assert!(collapse_row(&mut cx, id, 0, false));
        assert_eq!(cx.model_count(Some(id)), 2);
    }
}
