//! TreeView's current row, selection, expanded/collapsed signals, expandToPath, rootPath,
//! expandKey, and nodes moved in a tree<T> (2026-10-04): DIL's
//! tests/regress/tree-1004/tree_1004_dtest.cpp against screens/tree-1004.dil. The moved
//! tree is a native TreeModel registered with the context (`Cx::add_tree_model`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::tree_1004::Tree1004;
use rdil_test_controls::style::tree_1004::dil_types::File;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::treemodel::{TreeLog, TreeModel};
use rdil_ui::{Ctx, Cx, ItemId, Tree};

type P = Tree1004;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 300.0, height: 600.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn run(s: &mut S, f: impl FnOnce(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn text_of(t: &Tree, it: Option<ItemId>) -> String {
    let Some(it) = it else { return "(none)".into() };
    if let Some(x) = t.text(it) {
        return x.text.clone();
    }
    t.get(it).map_or("#".into(), |n| n.kids().iter().map(|&k| text_of(t, Some(k))).collect())
}

/// Column 0 of every row, as the view shows it.
fn names(s: &mut S, id: &str) -> String {
    let Some(v) = s.find(&format!("#{id}")).item() else { return "(no view)".into() };
    let t = &s.cx().tree;
    let Some(tv) = t.table_view(v) else { return "(not a table)".into() };
    (0..tv.rows()).map(|r| text_of(t, tv.item_at_cell(0, r))).collect::<Vec<_>>().join("|")
}

rdil_test!(Tree1004, expanded_and_collapsed_are_said_once_per_call, {
    let mut s = screen();
    expect_compare!(names(&mut s, "tree"), "+0a|+0b|.0c");
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up, 0));
    expect_compare!(names(&mut s, "tree"), "-0a|+1a1|.1a2|+0b|.0c");
    expect_compare!(s.exp_n(), 1);
    expect_compare!(s.exp_row(), 0);
    expect_compare!(s.exp_depth(), 1);
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up, 0)); // already open: no news
    expect_compare!(s.exp_n(), 1);
    run(&mut s, |k, cx, c, up| k.fn_close(cx, c, up, 0));
    expect_compare!(s.col_n(), 1);
    expect_compare!(s.col_row(), 0);
    expect2!(!s.col_rec(), "not recursively");
    run(&mut s, |k, cx, c, up| k.fn_all(cx, c, up));
    expect_compare!(s.exp_n(), 2);
    expect_compare!(s.exp_row(), -1);
    expect_compare!(s.exp_depth(), -1);
    expect_compare!(names(&mut s, "tree"), "-0a|-1a1|.2a1x|.1a2|-0b|.1b1|.0c");
    run(&mut s, |k, cx, c, up| k.fn_none(cx, c, up));
    expect_compare!(s.col_n(), 2);
    expect2!(s.col_rec(), "recursively");
    expect_compare!(names(&mut s, "tree"), "+0a|+0b|.0c");
});

rdil_test!(Tree1004, the_arrow_keys_open_close_and_climb, {
    let mut s = screen();
    s.tap_at(10.0, 10.0); // row 0, a
    expect_compare!(names(&mut s, "tree"), "S+0a|+0b|.0c");
    s.key(Key_Right, 0, ""); // opens it
    expect_compare!(names(&mut s, "tree"), "S-0a|+1a1|.1a2|+0b|.0c");
    expect_compare!(s.exp_n(), 1);
    s.key(Key_Right, 0, ""); // open already: the first child
    expect_compare!(names(&mut s, "tree"), "-0a|S+1a1|.1a2|+0b|.0c");
    s.key(Key_Left, 0, ""); // a1 is closed: its parent
    expect_compare!(names(&mut s, "tree"), "S-0a|+1a1|.1a2|+0b|.0c");
    s.key(Key_Left, 0, ""); // a is open: closes
    expect_compare!(names(&mut s, "tree"), "S+0a|+0b|.0c");
    expect_compare!(s.col_n(), 1);
});

// What is selected is a node: rows opened above it move it down.
rdil_test!(Tree1004, selection_stays_on_its_node_as_rows_open_above, {
    let mut s = screen();
    s.tap_at(10.0, 50.0); // row 2: c
    expect_compare!(names(&mut s, "tree"), "+0a|+0b|S.0c");
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up, 0));
    expect_compare!(names(&mut s, "tree"), "-0a|+1a1|.1a2|+0b|S.0c");
    run(&mut s, |k, cx, c, up| k.fn_close(cx, c, up, 0));
    expect_compare!(names(&mut s, "tree"), "+0a|+0b|S.0c");
});

rdil_test!(Tree1004, expand_to_path_opens_what_is_above_a_node, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_to_path(cx, c, up, 0, 1)); // a2, under a
    expect_compare!(names(&mut s, "tree"), "-0a|+1a1|.1a2|+0b|.0c");
    expect_compare!(s.exp_n(), 1);
    run(&mut s, |k, cx, c, up| k.fn_to_path(cx, c, up, 0, 1)); // shows already
    expect_compare!(s.exp_n(), 1);
});

rdil_test!(Tree1004, root_path_shows_the_children_of_a_node, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_dil_p_set_root(cx, c, up, 0));
    s.settle(2000);
    expect_compare!(names(&mut s, "tree"), "+0a1|.0a2"); // depths from the new top
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up, 0));
    expect_compare!(names(&mut s, "tree"), "-0a1|.1a1x|.0a2");
    run(&mut s, |k, cx, c, up| k.fn_whole_tree(cx, c, up));
    s.settle(2000);
    expect_compare!(names(&mut s, "tree"), "+0a|+0b|.0c");
});

// The list is replaced, and a node whose key is the same is as open as it was.
rdil_test!(Tree1004, expand_key_follows_a_node_through_a_replaced_list, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_keyed(cx, c, up, 0)); // a
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up, 0));
    expect_compare!(names(&mut s, "keyed"), "-0a|+1a1|.1a2|+0b|.0c");
    run(&mut s, |k, cx, c, up| k.fn_reorder(cx, c, up));
    s.settle(2000);
    expect_compare!(names(&mut s, "keyed"), ".0c|+0b|-0a|+1a1|.1a2"); // a, open, in its new place
    expect_compare!(names(&mut s, "tree"), ".0c|+0b|+0a"); // by position: c, and it has no children
});

/// A native tree the test can move nodes in.
#[derive(Default)]
struct Files {
    top: Vec<N>,
}
#[derive(Default, Clone)]
struct N {
    f: File,
    kids: Vec<N>,
}

fn file(name: &str, kids: Vec<N>) -> N {
    N { f: File { name: name.into() }, kids }
}

impl Files {
    fn list(&self, p: &[i32]) -> &Vec<N> {
        p.iter().fold(&self.top, |v, &i| &v[i as usize].kids)
    }
    fn list_mut(&mut self, p: &[i32]) -> &mut Vec<N> {
        p.iter().fold(&mut self.top, |v, &i| &mut v[i as usize].kids)
    }
    /// As the moveRows: coordinates before the move.
    fn move_rows(&mut self, from: &[i32], first: i32, last: i32, to: &[i32], child: i32, log: &mut TreeLog) {
        let k = last - first + 1;
        let block: Vec<N> = self.list_mut(from).drain(first as usize..=last as usize).collect();
        let mut dest = to.to_vec();
        let d = from.len();
        if dest.len() > d && dest[..d] == *from && dest[d] > last {
            dest[d] -= k;
        }
        let at = if to == from && child > last { child - k } else { child };
        let dst = self.list_mut(&dest);
        for (j, n) in block.into_iter().enumerate() {
            dst.insert(at as usize + j, n);
        }
        log.moved(from, first, last, to, child);
    }
}

impl TreeModel<File> for Files {
    fn child_count(&self, node: &[i32]) -> i32 {
        self.list(node).len() as i32
    }
    fn node(&self, path: &[i32]) -> &File {
        let (last, parent) = path.split_last().expect("a node");
        &self.list(parent)[*last as usize].f
    }
}

rdil_test!(Tree1004, a_moved_node_stays_open_with_what_is_open_under_it, {
    let mut s: S = Screen::with(ScreenOptions { width: 300.0, height: 600.0, scale: 1.0, ..Default::default() });
    let files = Files { top: vec![file("x", vec![file("x1", vec![]), file("x2", vec![])]), file("y", vec![file("y1", vec![])]), file("z", vec![])] };
    let id = s.cx().add_tree_model(files);
    s.call_with(|k, cx, c| k.set_files(cx, c, Some(id)));
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_open_moving(cx, c, up, 0));
    run(&mut s, |k, cx, c, up| k.fn_open_moving(cx, c, up, 3)); // y, after x's rows
    expect_compare!(names(&mut s, "moving"), "-0x|.1x1|.1x2|-0y|.1y1|.0z");
    let mv = |s: &mut S, from: &[i32], first: i32, last: i32, to: &[i32], child: i32| {
        s.cx().with_tree_model::<File, Files, _>(id, |m, log| m.move_rows(from, first, last, to, child, log));
        s.frames(3);
    };
    // x goes after y, at the top level.
    mv(&mut s, &[], 0, 0, &[], 2);
    expect_compare!(names(&mut s, "moving"), "-0y|.1y1|-0x|.1x1|.1x2|.0z");
    // x1 goes under y, last.
    mv(&mut s, &[1], 0, 0, &[0], 1);
    expect_compare!(names(&mut s, "moving"), "-0y|.1y1|.1x1|-0x|.1x2|.0z");
    // y goes into z, which is closed: its rows leave the view, and z is a parent now.
    mv(&mut s, &[], 0, 0, &[2], 0);
    expect_compare!(names(&mut s, "moving"), "-0x|.1x2|+0z");
    // Open z: y is as open as it was.
    run(&mut s, |k, cx, c, up| k.fn_open_moving(cx, c, up, 2));
    expect_compare!(names(&mut s, "moving"), "-0x|.1x2|-0z|-1y|.2y1|.2x1");
});

rdil_test_main!();
