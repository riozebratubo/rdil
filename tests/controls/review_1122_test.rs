//! Controls review 27 (2026-11-22) fixes: DIL's
//! tests/regress/controls-1122/controls_1122_dtest.cpp against
//! screens/controls-1122-probe.dil. The table, the lists and the path view are reached by
//! id (DIL's driver walks the root's children for them).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1122_probe::Controls1122Probe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::tableview::{self, Select, SelectionBehavior, SelectionMode};
use rdil_ui::{Args, Cx, ItemId};

type P = Controls1122Probe;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() });
    s.advance(300);
    s
}

fn set_cur(s: &mut S, r: i32, c: i32) {
    s.call_with(|k, cx, ctx| k.fn_dil_p_set_cur(cx, ctx, &mut NoUp, r, c));
    s.frames(2);
}

fn colw(s: &mut S, c: i32) -> f32 {
    let mut w = 0.0;
    s.call_with(|k, cx, ctx| w = k.fn_colw(cx, ctx, &mut NoUp, c) as f32);
    w
}

/// Runs `f` on the table with the screen as the dispatcher of what it fires.
fn on_table<R: Default>(s: &mut S, t: ItemId, f: impl FnOnce(&mut Cx, rdil_ui::input::Dispatch<'_>, ItemId) -> R) -> R {
    let mut out = R::default();
    s.call_with(|k, cx, c| {
        let mut d = |cx: &mut Cx, fire, a: &mut Args| k.dil_fire_out(cx, c, fire, a, &mut NoUp);
        out = f(cx, &mut d, t);
    });
    out
}

fn select_how(n: i32) -> Select {
    match n {
        1 => Select::Toggle,
        2 => Select::Extend,
        3 => Select::ExtendAdd,
        _ => Select::Replace,
    }
}

// #1: hidden columns (0, 2, 4) and the hidden row (3) are stepped over.
rdil_test!(R27Table, keys_step_over_hidden_columns_and_rows, {
    let mut s = screen();
    set_cur(&mut s, 2, 1);
    expect_compare!(s.cur_col(), 1);
    for (key, mods, row, col) in [
        (Key_Right, 0, None, 3),
        (Key_Right, 0, None, 3), // 4 is hidden and the last: it stays
        (Key_Left, 0, None, 1),
        (Key_Left, 0, None, 1), // 0 is hidden: it stays
        (Key_End, 0, None, 3),
        (Key_Home, 0, None, 1),
        (Key_Down, 0, Some(4), 1), // row 3 is hidden
        (Key_Up, 0, Some(2), 1),
        (Key_End, ControlModifier, Some(5), 3),
        (Key_Home, ControlModifier, Some(0), 1),
    ] {
        s.key(key, mods, "");
        if let Some(r) = row {
            expect_compare!(s.cur_row(), r);
        }
        expect_compare!(s.cur_col(), col);
    }
    for i in 0..4 {
        s.key(if i % 2 == 1 { Key_PageUp } else { Key_PageDown }, 0, "");
        expect2!(s.cur_row() != 3, "a page never lands on the hidden row");
    }
});

rdil_test!(R27Table, the_first_key_lands_on_the_first_cell_that_shows, {
    let mut s = screen();
    set_cur(&mut s, -1, -1);
    s.key(Key_Down, 0, "");
    expect_compare!(s.cur_col(), 1);
});

// #2: mirrored, the columns still run left to right, and so do the keys.
rdil_test!(R27Table, mirrored_left_and_right_are_not_swapped, {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() });
    s.call_with(|k, cx, c| k.fn_flip(cx, c, &mut NoUp, true));
    s.advance(300);
    set_cur(&mut s, 0, 1);
    s.key(Key_Right, 0, "");
    expect_compare!(s.cur_col(), 3);
    s.key(Key_Left, 0, "");
    expect_compare!(s.cur_col(), 1);
});

// #6: a header's edges found by the binary search, column 0 hidden.
rdil_test!(R27Header, edges_are_found_past_hidden_columns, {
    let mut s = screen();
    expect_compare!(colw(&mut s, 1) as i32, 60);
    s.mouse_drag(60.0, 175.0, 90.0, 175.0, 8); // column 1's right edge
    s.advance(100);
    expect_compare!(colw(&mut s, 1) as i32, 90);
    s.mouse_drag(150.0, 175.0, 130.0, 175.0, 8); // column 3's, now at 150
    s.advance(100);
    expect_compare!(colw(&mut s, 3) as i32, 40);
    expect_compare!(colw(&mut s, 0) as i32, 0);
    s.mouse_drag(30.0, 175.0, 50.0, 175.0, 8); // inside column 1: no edge
    s.advance(100);
    expect_compare!(colw(&mut s, 1) as i32, 90);
});

// #4, #5: selectionCount, isRowSelected and isColumnSelected against a cell by cell count,
// through random selections in every behaviour.
rdil_test!(R27Selection, counts_and_whole_lines_match_cell_by_cell, {
    let mut s = screen();
    let Some(t) = s.find("#table").item() else {
        expect2!(false, "the table");
        return;
    };
    let (nr, nc) = s.cx().tree.table_view(t).map_or((0, 0), |v| (v.rows(), v.columns()));
    expect_compare!(nr, 6);
    expect_compare!(nc, 5);
    let mut seed: u32 = 12345;
    let mut rnd = |n: i32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 8) % n as u32) as i32
    };
    let (mut mismatches, mut whole_rows, mut whole_cols) = (0, 0, 0);
    for trial in 0..30 {
        if let Some(v) = s.cx().tree.table_view_mut(t) {
            v.props.selection_behavior = SelectionBehavior::of(1 + trial % 3);
            v.props.selection_mode = SelectionMode::Extended;
        }
        on_table(&mut s, t, |cx, d, t| tableview::clear_selection(cx, d, t));
        for _ in 0..120 {
            let k = rnd(20);
            if k == 0 {
                let (r0, c0, r1, c1, add) = (rnd(nr), rnd(nc), rnd(nr), rnd(nc), rnd(2) == 0);
                on_table(&mut s, t, |cx, d, t| tableview::select_range(cx, d, t, r0, c0, r1, c1, add));
            } else {
                let (r, c, how) = (rnd(nr), rnd(nc), select_how(rnd(4)));
                on_table(&mut s, t, |cx, d, t| tableview::select_cell(cx, d, t, r, c, how));
            }
            let Some(v) = s.cx().tree.table_view(t) else { break };
            let count = (0..nr).flat_map(|r| (0..nc).map(move |c| (r, c))).filter(|&(r, c)| v.is_selected(r, c)).count() as i32;
            if count != v.selection_count() {
                mismatches += 1;
            }
            for r in 0..nr {
                let all = (0..nc).all(|c| v.is_selected(r, c));
                mismatches += i32::from(all != v.is_row_selected(r));
                whole_rows += i32::from(all);
            }
            for c in 0..nc {
                let all = (0..nr).all(|r| v.is_selected(r, c));
                mismatches += i32::from(all != v.is_column_selected(c));
                whole_cols += i32::from(all);
            }
        }
    }
    expect_compare!(mismatches, 0);
    expect2!(whole_rows > 0 && whole_cols > 0, "the random selections had whole rows and whole columns");
});

// #4: the kept count follows a change to the rows.
rdil_test!(R27Selection, the_kept_count_follows_new_rows, {
    let mut s = screen();
    let Some(t) = s.find("#table").item() else { return };
    on_table(&mut s, t, |cx, d, t| tableview::select_all(cx, d, t));
    expect_compare!(s.cx().tree.table_view(t).map_or(-1, |v| v.selection_count()), 30);
    s.call_with(|k, cx, c| k.fn_add_row(cx, c, &mut NoUp));
    s.advance(100);
    expect_compare!(s.cx().tree.table_view(t).map_or(-1, |v| v.rows()), 7);
    expect_compare!(s.cx().tree.table_view(t).map_or(-1, |v| v.selection_count()), 35);
    on_table(&mut s, t, |cx, d, t| tableview::select_cell(cx, d, t, 0, 1, Select::Toggle)); // one cell off
    expect_compare!(s.cx().tree.table_view(t).map_or(-1, |v| v.selection_count()), 34);
});

// #3: a mirrored list's vertical bar is on its left edge; a plain one's on the right.
rdil_test!(R27ScrollBar, a_mirrored_vertical_bar_is_on_the_left, {
    let mut s = screen();
    let (rtl, ltr) = (s.find("#rtlList").item(), s.find("#ltrList").item());
    let t = &s.cx().tree;
    let bar = |l: Option<ItemId>| l.and_then(|l| t.flickable(l)).and_then(|f| f.bar(true));
    let (rb, lb) = (bar(rtl), bar(ltr));
    expect2!(rb.is_some() && lb.is_some(), "both lists have a bar");
    let (Some(rb), Some(lb), Some(rtl), Some(ltr)) = (rb, lb, rtl, ltr) else { return };
    let (rbf, lbf, rf, lf) = (t.frame(rb), t.frame(lb), t.frame(rtl), t.frame(ltr));
    expect2!(rbf.w > 0.0, "the bar is laid out");
    expect2!(rbf.x < rf.x + 10.0, format!("mirrored: at the left edge (bar {rbf:?}, list {rf:?})"));
    expect2!(lbf.x + lbf.w > lf.x + lf.w - 10.0, format!("not mirrored: at the right edge (bar {lbf:?}, list {lf:?})"));
});

// #7: the rows wanted are found right placement after placement.
rdil_test!(R27PathView, placements_over_a_big_model_keep_only_what_shows, {
    let mut s = screen();
    let Some(pv) = s.find("#path").item() else {
        expect2!(false, "the path view");
        return;
    };
    let live = |s: &mut S| s.cx().tree.path_view(pv).map_or(-1, |v| v.live_count());
    let has = |s: &mut S, i: i32| s.cx().tree.path_view(pv).is_some_and(|v| v.item_at_index(i).is_some());
    let at_start = live(&mut s);
    expect2!(at_start > 0 && at_start <= 12, format!("a few copies ({at_start})"));
    expect2!(has(&mut s, 0), "row 0 shows");
    for i in [10000, 19990, 5, 12345] {
        s.call_with(|k, cx, c| k.fn_path_to(cx, c, &mut NoUp, i));
        s.advance(100);
        expect2!(has(&mut s, i), format!("the row brought to the start ({i}) has a copy"));
        expect2!(live(&mut s) <= 12, "and only a few copies are kept");
    }
    expect2!(!has(&mut s, 10000), "a row long gone has no copy");
});

rdil_test_main!();
