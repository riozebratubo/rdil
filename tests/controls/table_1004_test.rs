//! TableView's current cell, selection, signals, alternating rows, editing and resizable
//! headers (2026-10-04): DIL's tests/regress/table-1004/table_1004_dtest.cpp against
//! screens/table-1004.dil. Each cell is a Text that says what it is ("S" selected, "C"
//! current, "E" editing, "A" alternate, "-" none), so counting Texts counts cells. The
//! editor checks find a cell's editor by its role, so the suite is the accessibility build's
//! (`--features a11y`), as DIL's driver needs -Accessibility.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::table_1004::Table1004;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Table1004;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 300.0, height: 400.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn run(s: &mut S, f: impl FnOnce(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// How many cells say `letter`.
fn cells(s: &mut S, letter: &str) -> usize {
    s.find_all(&format!("text:'{letter}'")).len()
}

fn tap(s: &mut S, row: i32, column: i32) {
    s.tap_at(column as f32 * 100.0 + 50.0, row as f32 * 30.0 + 15.0);
}

fn cell_sel(s: &mut S, r: i32, c: i32) -> bool {
    let mut on = false;
    run(s, |k, cx, ctx, up| on = k.fn_is_sel(cx, ctx, up, r, c));
    on
}

fn row_sel(s: &mut S, r: i32) -> bool {
    let mut on = false;
    run(s, |k, cx, ctx, up| on = k.fn_is_row_sel(cx, ctx, up, r));
    on
}

rdil_test!(Table1004, a_tap_selects_the_cell_and_makes_it_current, {
    let mut s = screen();
    expect_compare!(cells(&mut s, "S"), 0);
    expect_compare!(cells(&mut s, "-"), 10);
    tap(&mut s, 0, 0);
    expect_compare!(cells(&mut s, "S"), 1);
    expect_compare!(s.cur_n(), 1);
    expect_compare!(s.cur_row(), 0);
    expect_compare!(s.cur_col(), 0);
    expect_compare!(s.prev_row(), -1);
    expect_compare!(s.sel_n(), 1);
    expect_compare!(s.view_current(), 0); // what a binding reads
    expect_compare!(s.view_selected(), 1);
    tap(&mut s, 2, 1);
    expect_compare!(cells(&mut s, "S"), 1);
    expect_compare!(s.cur_row(), 2);
    expect_compare!(s.cur_col(), 1);
    expect_compare!(s.prev_row(), 0);
    expect_compare!(s.view_current(), 2);
});

rdil_test!(Table1004, behavior_says_whether_a_cell_a_row_or_a_column_is_selected, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_behave(cx, c, up, 2)); // SelectRows
    tap(&mut s, 1, 1);
    expect_compare!(cells(&mut s, "S"), 2);
    run(&mut s, |k, cx, c, up| k.fn_behave(cx, c, up, 3)); // SelectColumns
    tap(&mut s, 1, 1);
    expect_compare!(cells(&mut s, "S"), 5);
    run(&mut s, |k, cx, c, up| k.fn_behave(cx, c, up, 0)); // SelectionDisabled
    tap(&mut s, 3, 0);
    expect_compare!(s.cur_row(), 3); // the current cell still moves
    expect_compare!(cells(&mut s, "S"), 5); // and nothing new is selected
});

rdil_test!(Table1004, ctrl_toggles_and_shift_extends, {
    let mut s = screen();
    tap(&mut s, 0, 0);
    s.key_down(Key_Control, ControlModifier, "");
    tap(&mut s, 2, 0);
    expect_compare!(cells(&mut s, "S"), 2);
    tap(&mut s, 2, 0); // a second Ctrl-tap takes it away
    expect_compare!(cells(&mut s, "S"), 1);
    s.key_up(Key_Control, 0, "");
    tap(&mut s, 0, 0);
    s.key_down(Key_Shift, ShiftModifier, "");
    tap(&mut s, 2, 1); // from the cell last selected
    expect_compare!(cells(&mut s, "S"), 6);
    s.key_up(Key_Shift, 0, "");
    // Ctrl and Shift together add the range to what was there.
    tap(&mut s, 4, 0);
    s.key_down(Key_Control, ControlModifier, "");
    s.key_down(Key_Shift, ControlModifier | ShiftModifier, "");
    tap(&mut s, 3, 1);
    expect_compare!(cells(&mut s, "S"), 4);
    s.key_up(Key_Shift, ControlModifier, "");
    s.key_up(Key_Control, 0, "");
    // One cell only.
    run(&mut s, |k, cx, c, up| k.fn_mode(cx, c, up, 0));
    tap(&mut s, 0, 0);
    s.key_down(Key_Control, ControlModifier, "");
    tap(&mut s, 1, 0);
    expect_compare!(cells(&mut s, "S"), 1);
    s.key_up(Key_Control, 0, "");
});

rdil_test!(Table1004, the_arrow_keys_move_and_extend, {
    let mut s = screen();
    tap(&mut s, 0, 0); // the table holds the keys once tapped
    s.key(Key_Down, 0, "");
    expect_compare!(s.cur_row(), 1);
    expect_compare!(cells(&mut s, "S"), 1);
    s.key(Key_Down, ShiftModifier, "");
    expect_compare!(s.cur_row(), 2);
    expect_compare!(cells(&mut s, "S"), 2);
    s.key(Key_Right, 0, "");
    expect_compare!(s.cur_col(), 1);
    expect_compare!(cells(&mut s, "S"), 1);
    s.key('A' as i32, ControlModifier, "");
    expect_compare!(cells(&mut s, "S"), 10);
    s.key(Key_Up, ControlModifier, ""); // moves the current cell, leaves the selection
    expect_compare!(s.cur_row(), 1);
    expect_compare!(cells(&mut s, "S"), 10);
    s.key(Key_End, ControlModifier, "");
    expect_compare!(s.cur_row(), 4);
    expect_compare!(s.cur_col(), 1);
    s.key(Key_Home, 0, "");
    expect_compare!(s.cur_col(), 0);
    // Past the edges it stays.
    s.key(Key_Left, 0, "");
    expect_compare!(s.cur_col(), 0);
    s.key(Key_Down, 0, "");
    expect_compare!(s.cur_row(), 4);
});

rdil_test!(Table1004, methods_select_and_report, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_pick(cx, c, up, 2, 1));
    expect_compare!(cells(&mut s, "S"), 1);
    expect2!(cell_sel(&mut s, 2, 1), "isSelected on the cell picked");
    expect2!(!cell_sel(&mut s, 2, 0), "isSelected on its neighbour");
    run(&mut s, |k, cx, c, up| k.fn_range(cx, c, up, 0, 0, 1, 1));
    expect_compare!(cells(&mut s, "S"), 4);
    expect2!(row_sel(&mut s, 0), "a row with every cell selected");
    expect2!(!row_sel(&mut s, 2), "a row with none");
    run(&mut s, |k, cx, c, up| k.fn_toggle(cx, c, up, 0, 0));
    expect_compare!(cells(&mut s, "S"), 3);
    run(&mut s, |k, cx, c, up| k.fn_wipe(cx, c, up));
    expect_compare!(cells(&mut s, "S"), 0);
    expect_compare!(s.view_selected(), 0);
    run(&mut s, |k, cx, c, up| k.fn_all(cx, c, up));
    expect_compare!(cells(&mut s, "S"), 10);
    expect_compare!(s.view_selected(), 10);
    run(&mut s, |k, cx, c, up| {
        k.fn_wipe(cx, c, up);
        k.fn_dil_p_set_cur(cx, c, up, 4, 1);
    });
    expect_compare!(cells(&mut s, "C"), 1);
    expect_compare!(s.cur_row(), 4);
});

// Rows removed above move what is selected and the current cell with them.
rdil_test!(Table1004, rows_removed_take_the_selection_along, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_behave(cx, c, up, 2));
    tap(&mut s, 3, 0);
    expect_compare!(s.cur_row(), 3);
    run(&mut s, |k, cx, c, up| k.fn_drop_row(cx, c, up, 1));
    s.settle(2000);
    expect_compare!(s.view_current(), 2); // the same row, one higher
    expect2!(row_sel(&mut s, 2), "the selected row moved up with it");
    expect2!(!row_sel(&mut s, 3), "and left nothing where it was");
    run(&mut s, |k, cx, c, up| k.fn_drop_row(cx, c, up, 2));
    s.settle(2000);
    expect_compare!(s.view_selected(), 0);
    // The current row's own row went: the one before it is current.
    expect_compare!(s.view_current(), 1);
    expect_compare!(s.cur_row(), 1); // currentChanged said so
});

rdil_test!(Table1004, alternating_rows_say_which_are_alternate, {
    let mut s = screen();
    expect_compare!(cells(&mut s, "A"), 0);
    run(&mut s, |k, cx, c, up| k.fn_alternate(cx, c, up, true));
    expect_compare!(cells(&mut s, "A"), 4); // rows 1 and 3
    run(&mut s, |k, cx, c, up| k.fn_alternate(cx, c, up, false));
    expect_compare!(cells(&mut s, "A"), 0);
});

// ---- editing: the second table, `sheet`, from y 210 -------------------------------

fn tap_sheet(s: &mut S, row: i32, column: i32) {
    s.tap_at(column as f32 * 100.0 + 50.0, 210.0 + row as f32 * 30.0 + 15.0);
}

/// Whether a cell's editor is up: the text field is a visible EditableText.
fn editors(s: &mut S) -> usize {
    s.find_all("role:EditableText").len()
}

rdil_test!(Table1004, a_double_tap_edits_and_return_commits, {
    let mut s = screen();
    expect_compare!(editors(&mut s), 0);
    tap_sheet(&mut s, 1, 0);
    expect_compare!(s.start_n(), 0); // one tap selects
    tap_sheet(&mut s, 1, 0); // two edit
    s.advance(100);
    expect_compare!(s.start_n(), 1);
    expect_compare!(editors(&mut s), 1);
    s.type_text("x");
    s.key(Key_Return, 0, "");
    s.advance(100);
    expect_compare!(s.end_n(), 1);
    expect2!(s.last_committed(), "committed");
    expect_compare!(s.commit_row(), 1);
    expect2!(s.committed().contains('x'), format!("the text typed was the editor's: {}", s.committed()));
    expect_compare!(editors(&mut s), 0);
});

rdil_test!(Table1004, escape_gives_an_edit_up, {
    let mut s = screen();
    tap_sheet(&mut s, 0, 1);
    tap_sheet(&mut s, 0, 1);
    s.advance(100);
    expect_compare!(editors(&mut s), 1);
    s.type_text("9");
    s.key(Key_Escape, 0, "");
    s.advance(100);
    expect_compare!(s.end_n(), 1);
    expect2!(!s.last_committed(), "given up, not committed");
    expect_compare!(s.commit_row(), -9); // onCommit never ran
    expect_compare!(editors(&mut s), 0);
});

rdil_test!(Table1004, f2_and_triggers_decide_what_edits, {
    let mut s = screen();
    tap_sheet(&mut s, 2, 0);
    s.key(Key_F2, 0, ""); // the current cell, as EditKeyPressed says
    s.advance(100);
    expect_compare!(s.start_n(), 1);
    expect_compare!(editors(&mut s), 1);
    s.key(Key_Escape, 0, "");
    s.advance(100);
    // A tap on another cell ends an edit, committing it.
    s.key(Key_F2, 0, "");
    s.advance(100);
    expect_compare!(editors(&mut s), 1);
    tap_sheet(&mut s, 1, 1);
    s.advance(100);
    expect_compare!(editors(&mut s), 0);
    expect2!(s.last_committed(), "the tap elsewhere committed");
    // No triggers: nothing a person does edits.
    run(&mut s, |k, cx, c, up| k.fn_triggers(cx, c, up, 0));
    tap_sheet(&mut s, 0, 0);
    tap_sheet(&mut s, 0, 0);
    s.key(Key_F2, 0, "");
    s.advance(100);
    expect_compare!(editors(&mut s), 0);
    // SingleTapped: one tap does.
    run(&mut s, |k, cx, c, up| k.fn_triggers(cx, c, up, 1));
    tap_sheet(&mut s, 1, 0);
    s.advance(100);
    expect_compare!(editors(&mut s), 1);
});

// edit() from a handler, and a row removed from under the editor.
rdil_test!(Table1004, edit_from_a_handler_and_a_removed_row, {
    let mut s = screen();
    let before = s.start_n();
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up, 1, 1));
    s.advance(100);
    expect_compare!(s.start_n(), before + 1);
    expect_compare!(editors(&mut s), 1);
    run(&mut s, |k, cx, c, up| k.fn_drop_row(cx, c, up, 1));
    s.advance(100);
    expect_compare!(editors(&mut s), 0);
    expect2!(!s.last_committed(), "a removed row's edit is given up");
});

// A header's column edge, dragged, resizes the column of the table it follows.
rdil_test!(Table1004, a_header_edge_resizes_its_column, {
    let mut s = screen();
    let widths = |s: &mut S| {
        let mut w = (0.0f32, 0.0f32, 0.0f32);
        run(s, |k, cx, c, up| w = (k.fn_colw(cx, c, up, 0) as f32, k.fn_hdrw(cx, c, up, 0) as f32, k.fn_colw(cx, c, up, 1) as f32));
        w
    };
    let (w0, h0, _) = widths(&mut s);
    expect2!(w0 == 100.0 && h0 == 100.0, format!("both start at 100 (got {w0}, {h0})"));
    s.swipe_at(100.0, 345.0, 40.0, 0.0, 250); // the edge between column 0 and column 1
    s.advance(100);
    let (w1, h1, w1b) = widths(&mut s);
    expect2!((w1 - 140.0).abs() < 1.0, format!("the table's column 0 is 140 (got {w1})"));
    expect2!((h1 - 140.0).abs() < 1.0, format!("and the header's (got {h1})"));
    expect2!(w1b == 100.0, "column 1 is as it was");
    // Away from an edge: a press in the middle of a title drags nothing.
    s.swipe_at(60.0, 345.0, 30.0, 0.0, 250);
    s.advance(100);
    let (w2, _, _) = widths(&mut s);
    expect2!((w2 - 140.0).abs() < 1.0, format!("unchanged (got {w2})"));
});

// More than eight ranges (review 2026-11-20): both ways of asking say the same.
rdil_test!(Table1004, many_toggles_answer_the_same_as_few, {
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_behave(cx, c, up, 2)); // SelectRows
    let mut want = [false; 5];
    for i in 0..12 {
        let r = i % 5;
        run(&mut s, |k, cx, c, up| k.fn_toggle(cx, c, up, r, 0));
        want[r as usize] = !want[r as usize];
    }
    s.frames(1);
    let mut n = 0;
    for r in 0..5 {
        expect_compare!(row_sel(&mut s, r), want[r as usize]);
        expect_compare!(cell_sel(&mut s, r, 1), want[r as usize]);
        n += if want[r as usize] { 2 } else { 0 };
    }
    expect_compare!(cells(&mut s, "S"), n);
    expect_compare!(cell_sel(&mut s, 5, 0), false); // past the rows
    // Cells, not rows: the same twelve toggles on column 1 only.
    run(&mut s, |k, cx, c, up| k.fn_wipe(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_behave(cx, c, up, 1)); // SelectCells
    let mut cell = [false; 5];
    for i in 0..12 {
        let r = i % 5;
        run(&mut s, |k, cx, c, up| k.fn_toggle(cx, c, up, r, 1));
        cell[r as usize] = !cell[r as usize];
    }
    s.frames(1);
    for r in 0..5 {
        expect_compare!(cell_sel(&mut s, r, 1), cell[r as usize]);
        expect_compare!(cell_sel(&mut s, r, 0), false);
        expect_compare!(row_sel(&mut s, r), false);
    }
});

rdil_test_main!();
