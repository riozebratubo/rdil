//! DatePicker / DateRangePicker / DatePickerDialog (2026-11-23): DIL's
//! tests/regress/datepicker-1123/datepicker_dtest.cpp, against
//! screens/datepicker-probe.dil. Its picture case only checks a picture is made
//! (`--features grab`); the pictures it writes are left out.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::datepicker_probe::DatePickerProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = DatePickerProbe;
type S = Screen<P>;

fn screen() -> S {
    rdil_test_controls::mob_font();
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 640.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn call(s: &mut S, f: impl FnOnce(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn key(s: &mut S, code: i32, mods: i32) {
    s.key(code, mods, "");
}

/// The centre of a day cell of the picker `id` (calendar mode, no time row under it): row
/// 0..5, column 0..6 of its six-week grid, which ends at the picker's foot.
fn cell_at(s: &mut S, id: &str, row: i32, col: i32) -> (f32, f32) {
    let r = s.rect(id);
    let (cw, ch) = (r.w / 7.0, s.cell() as f32);
    (r.x + cw * (col as f32 + 0.5), r.y + r.h - ch * (6 - row) as f32 + ch * 0.5)
}

rdil_test!(DatePicker, opens_on_the_picked_month, {
    let s = screen();
    compare!(s.single_text(), "2026-11-23");
    compare!(s.single_month(), 10);
    compare!(s.single_year(), 2026);
    verify!(s.single_valid());
});

rdil_test!(DatePicker, pick_inside_and_outside_the_limits, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_pick_single(cx, c, up, 2026, 11, 3));
    compare!(s.single_text(), "2026-12-03");
    compare!(s.single_month(), 11);
    compare!(s.edits(), 1);
    // After maximumDate (2027-02-10): left alone, no edit.
    call(&mut s, |k, cx, c, up| k.fn_pick_single(cx, c, up, 2027, 2, 1));
    compare!(s.single_text(), "2026-12-03");
    compare!(s.edits(), 1);
    // Before minimumDate (2026-10-05).
    call(&mut s, |k, cx, c, up| k.fn_pick_single(cx, c, up, 2026, 9, 1));
    compare!(s.single_text(), "2026-12-03");
});

rdil_test!(DatePicker, arrows_stop_at_the_limits_months, {
    let mut s = screen();
    verify!(s.single_back());
    call(&mut s, |k, cx, c, up| k.fn_step_single(cx, c, up, -1));
    compare!(s.single_month(), 9); // October holds minimumDate
    verify!(!s.single_back());
    call(&mut s, |k, cx, c, up| k.fn_step_single(cx, c, up, 4));
    compare!(s.single_month(), 1); // February 2027 holds maximumDate
    compare!(s.single_year(), 2027);
    verify!(!s.single_on());
    verify!(s.single_back());
});

rdil_test!(DatePicker, click_a_day_then_keys, {
    let mut s = screen();
    // November 2026 starts on a Sunday; with Sunday first the grid's first row is October
    // 25..31, so the 24th is row 4, column 2.
    let (x, y) = cell_at(&mut s, "#single", 4, 2);
    s.tap_at(x, y);
    compare!(s.single_text(), "2026-11-24");
    key(&mut s, Key_Right, 0);
    compare!(s.single_text(), "2026-11-25");
    key(&mut s, Key_Down, 0);
    compare!(s.single_text(), "2026-12-02");
    key(&mut s, Key_PageUp, 0);
    compare!(s.single_text(), "2026-11-02");
    key(&mut s, Key_End, 0);
    compare!(s.single_text(), "2026-11-30");
    key(&mut s, Key_Home, 0);
    compare!(s.single_text(), "2026-11-01");
    // Past minimumDate the keys stop at it.
    key(&mut s, Key_PageUp, ShiftModifier);
    compare!(s.single_text(), "2026-10-05");
});

rdil_test!(DatePicker, adjacent_day_turns_the_month, {
    let mut s = screen();
    // Row 0, column 6: October 31st, of the month before.
    let (x, y) = cell_at(&mut s, "#single", 0, 6);
    s.tap_at(x, y);
    compare!(s.single_text(), "2026-10-31");
    compare!(s.single_month(), 9);
});

rdil_test!(DatePicker, adjacent_days_can_be_kept_out, {
    let mut s = screen();
    let (x, y) = cell_at(&mut s, "#noAdj", 0, 6); // October 31st
    s.tap_at(x, y);
    compare!(s.no_adj_text(), "2026-11-23");
    compare!(s.no_adj_month(), 10);
    let (x, y) = cell_at(&mut s, "#noAdj", 4, 2); // November 24th
    s.tap_at(x, y);
    compare!(s.no_adj_text(), "2026-11-24");
});

rdil_test!(DatePicker, typed_dates, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_type_single(cx, c, up, "2026-12-01".into()));
    compare!(s.single_text(), "2026-12-01");
    compare!(s.single_error(), "");
    verify!(s.single_valid());
    call(&mut s, |k, cx, c, up| k.fn_type_single(cx, c, up, "tomorrow".into()));
    compare!(s.single_error(), "Not a date");
    verify!(!s.single_valid());
    compare!(s.single_text(), "2026-12-01");
    call(&mut s, |k, cx, c, up| k.fn_type_single(cx, c, up, "2030-01-01".into()));
    compare!(s.single_error(), "Out of range");
    call(&mut s, |k, cx, c, up| k.fn_type_single(cx, c, up, "2027-01-15".into()));
    compare!(s.single_error(), "");
    compare!(s.single_text(), "2027-01-15");
});

rdil_test!(DatePicker, years_page, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_single_years(cx, c, up));
    // 2030 is past maximumDate's year: not taken.
    call(&mut s, |k, cx, c, up| k.fn_single_pick_year(cx, c, up, 2030));
    compare!(s.single_year(), 2026);
    call(&mut s, |k, cx, c, up| k.fn_single_pick_year(cx, c, up, 2027));
    compare!(s.single_year(), 2027);
    compare!(s.single_month(), 1); // November 2027 is past the limit: its last month
});

rdil_test!(DatePicker, range_clicks, {
    let mut s = screen();
    verify!(!s.span_valid());
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 10));
    compare!(s.start_text(), "2026-11-10");
    compare!(s.end_text(), "");
    verify!(!s.span_valid());
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 20));
    compare!(s.end_text(), "2026-11-20");
    verify!(s.span_valid());
    compare!(s.range_edits(), 2);
    // A third click starts again.
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 15));
    compare!(s.start_text(), "2026-11-15");
    compare!(s.end_text(), "");
    // A day before the start starts from it.
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 2));
    compare!(s.start_text(), "2026-11-02");
    compare!(s.end_text(), "");
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 2));
    compare!(s.end_text(), "2026-11-02"); // one day is a range
});

rdil_test!(DatePicker, time_kept_across_days, {
    let mut s = screen();
    compare!(s.timed_text(), "2026-11-23 14:05:09");
    call(&mut s, |k, cx, c, up| k.fn_timed_pick(cx, c, up, 2026, 10, 30));
    compare!(s.timed_text(), "2026-11-30 14:05:09");
});

rdil_test!(DatePickerDialog, reject_puts_back_accept_keeps, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(20);
    verify!(s.dlg_open());
    call(&mut s, |k, cx, c, up| k.fn_dialog_pick(cx, c, up, 2026, 11, 24));
    compare!(s.dlg_text(), "2026-12-24");
    call(&mut s, |k, cx, c, up| k.fn_reject_dialog(cx, c, up));
    s.frames(20);
    compare!(s.dlg_text(), "2026-11-23");
    compare!(s.rejects(), 1);
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(20);
    call(&mut s, |k, cx, c, up| k.fn_dialog_pick(cx, c, up, 2026, 11, 24));
    call(&mut s, |k, cx, c, up| k.fn_accept_dialog(cx, c, up));
    s.frames(20);
    compare!(s.dlg_text(), "2026-12-24");
    compare!(s.accepts(), 1);
});

rdil_test!(DatePickerDialog, enter_accepts, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(20);
    key(&mut s, Key_Return, 0);
    s.frames(20);
    compare!(s.accepts(), 1);
    verify!(!s.dlg_open());
});

#[cfg(feature = "grab")]
rdil_test!(DatePicker, picture, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 10));
    call(&mut s, |k, cx, c, up| k.fn_pick_span(cx, c, up, 2026, 10, 18));
    s.frames(5);
    verify!(s.grab().ok());
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(30);
    verify!(s.grab().ok());
});

rdil_test_main!();
