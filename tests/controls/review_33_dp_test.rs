//! Controls review 33 (2026-11-23): the DatePicker fixes (DIL's
//! tests/regress/controls-1123/dp33_dtest.cpp), against screens/dp33-probe.dil. (DIL's
//! narrow case also writes a picture to look at, its result not checked: left out.)

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::dp33_probe::Dp33Probe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Dp33Probe;
type S = Screen<P>;

fn screen() -> S {
    rdil_test_controls::mob_font();
    Screen::with(ScreenOptions { width: 1000.0, height: 760.0, scale: 1.0, ..Default::default() })
}

fn call(s: &mut S, f: impl FnOnce(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn key(s: &mut S, k: i32) {
    s.key(k, 0, "");
}

/// A day of `single`'s third week (always this month's), tapped.
fn tap_third_week(s: &mut S) {
    // The grid is the foot of `pages`: six rows of datePickerCellSize under the weekdays.
    let g = s.rect("#single/pages");
    let cell = s.cell() as f32;
    s.tap_at(g.x + g.w * (3.5 / 7.0), g.y + g.h - 6.0 * cell + 2.5 * cell);
    s.frames(2);
}

fn day_of(ymd: &str) -> i32 {
    ymd.get(8..).and_then(|d| d.parse().ok()).unwrap_or(0)
}

// Finding 7: a key is no pick, and shows no error; leaving the field takes it.
rdil_test!(Review33Dp, typing_takes_on_leave_only, {
    let mut s = screen();
    s.frames(2);
    // A valid prefix of what is being typed: not taken, no edit.
    call(&mut s, |k, cx, c, up| k.fn_single_typing(cx, c, up, "2026-12-2".into()));
    s.frames(1);
    compare!(s.single_text(), "2026-11-23");
    compare!(s.edits(), 0);
    compare!(s.single_error(), "");
    // Not a date yet: no error shown, but no whole answer either.
    call(&mut s, |k, cx, c, up| k.fn_single_typing(cx, c, up, "2026-1".into()));
    s.frames(1);
    compare!(s.single_error(), "");
    verify!(!s.single_valid());
    // Taken: now the date and one edit.
    call(&mut s, |k, cx, c, up| k.fn_single_commit(cx, c, up, "2026-12-25".into()));
    s.frames(1);
    compare!(s.single_text(), "2026-12-25");
    compare!(s.edits(), 1);
    verify!(s.single_valid());
});

// Finding 2: a typed start after the end is refused, and a mode switch does not make the
// crossed range whole.
rdil_test!(Review33Dp, range_ends_never_cross, {
    let mut s = screen();
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_span_type(cx, c, up, 1, "2026-11-20".into()));
    call(&mut s, |k, cx, c, up| k.fn_span_type(cx, c, up, 2, "2026-11-25".into()));
    s.frames(1);
    verify!(s.span_valid());
    call(&mut s, |k, cx, c, up| k.fn_span_type(cx, c, up, 1, "2026-11-30".into()));
    s.frames(1);
    compare!(s.start_text(), "2026-11-20"); // left as it was
    compare!(s.span_error(), "After the end"); // said for what it is (it said "Out of range")
    verify!(!s.span_valid());
    call(&mut s, |k, cx, c, up| k.fn_span_mode(cx, c, up, "calendar".into()));
    s.frames(1);
    verify!(s.span_valid());
    compare!(s.start_text(), "2026-11-20");
    compare!(s.end_text(), "2026-11-25");
    // The end before the start: refused too.
    call(&mut s, |k, cx, c, up| k.fn_span_mode(cx, c, up, "keyboard".into()));
    call(&mut s, |k, cx, c, up| k.fn_span_type(cx, c, up, 2, "2026-11-10".into()));
    s.frames(1);
    compare!(s.end_text(), "2026-11-25");
    compare!(s.span_error(), "Before the start");
});

// Finding 12: the month arrows take the keys' ring along.
rdil_test!(Review33Dp, arrows_move_the_ring_too, {
    let mut s = screen();
    s.frames(2);
    tap_third_week(&mut s);
    let picked = s.single_text().to_string();
    println!("tapped {picked}");
    verify!(picked.starts_with("2026-11-"));
    call(&mut s, |k, cx, c, up| k.fn_single_step(cx, c, up, 1));
    s.frames(1);
    compare!(s.single_month(), 11);
    key(&mut s, Key_Right);
    s.frames(1);
    compare!(s.single_text().to_string(), format!("2026-12-{:02}", day_of(&picked) + 1));
    compare!(s.single_month(), 11);
});

// Finding 6: the years take the keys.
rdil_test!(Review33Dp, years_by_keys, {
    let mut s = screen();
    s.frames(2);
    tap_third_week(&mut s);
    call(&mut s, |k, cx, c, up| k.fn_single_open_years(cx, c, up));
    s.frames(2);
    verify!(s.single_years());
    key(&mut s, Key_Right); // 2027
    key(&mut s, Key_Down); // 2031
    s.frames(1);
    key(&mut s, Key_Return);
    s.frames(2);
    verify!(!s.single_years());
    compare!(s.single_year(), 2031);
    // Escape from the years: back to the days, the year kept.
    call(&mut s, |k, cx, c, up| k.fn_single_open_years(cx, c, up));
    s.frames(2);
    key(&mut s, Key_PageDown); // 2047
    key(&mut s, Key_Escape);
    s.frames(2);
    verify!(!s.single_years());
    compare!(s.single_year(), 2031);
});

// Finding 5: in less than 7 * cellSize the days shrink and the time's boxes go compact;
// the time's row fits the picker.
rdil_test!(Review33Dp, narrow_picker_fits, {
    let mut s = screen();
    s.frames(3);
    println!("narrow: cellW {:.1} boxW {:.1} stacked {}", s.narrow_cell_w(), s.narrow_box_w(), s.narrow_stacked());
    verify!(s.narrow_stacked());
    verify!(s.narrow_cell_w() < 40.0);
    let pk = s.rect("#narrow");
    compare!(pk.w as i32, 260);
    let sp = s.rect("#narrow/spin");
    println!("narrow at {:.1}..{:.1}, spin {:.1}..{:.1}", pk.x, pk.x + pk.w, sp.x, sp.x + sp.w);
    verify!(sp.x + sp.w <= pk.x + pk.w + 0.5);
});

// Finding 13: a 12-hour picker types and reads AM/PM.
rdil_test!(Review33Dp, twelve_hour_typing, {
    let mut s = screen();
    s.frames(2);
    compare!(s.narrow_format(), "yyyy-MM-dd h:mm:ss AP");
    call(&mut s, |k, cx, c, up| k.fn_narrow_type(cx, c, up, "2026-11-24 1:05:09 pm".into()));
    s.frames(1);
    compare!(s.narrow_text(), "2026-11-24 13:05:09");
    call(&mut s, |k, cx, c, up| k.fn_narrow_type(cx, c, up, "2026-11-24 12:00:00 AM".into()));
    s.frames(1);
    compare!(s.narrow_text(), "2026-11-24 00:00:00");
});

// Finding 4: cancelled with bad text, the dialog reopens whole; text typed and not yet
// taken is taken by OK.
rdil_test!(Review33Dp, dialog_reopens_clean, {
    let mut s = screen();
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(20);
    verify!(s.dlg_open());
    s.tap("#dlg/picker/modeButton");
    s.frames(3);
    s.tap("#dlg/picker/field1");
    s.frames(2);
    s.key(Key_A, ControlModifier, "");
    s.type_text("2026-13-01");
    s.frames(2);
    verify!(!s.dlg_valid());
    call(&mut s, |k, cx, c, up| k.fn_reject_dialog(cx, c, up));
    s.frames(20);
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(20);
    verify!(s.dlg_valid());
    // In the app's mode again (calendar): the grid is there.
    verify!(s.rect("#dlg/picker/pages").w > 0.0);
    // Typed and still in its field, OK takes it.
    s.tap("#dlg/picker/modeButton");
    s.frames(3);
    s.tap("#dlg/picker/field1");
    s.frames(2);
    s.key(Key_A, ControlModifier, "");
    s.type_text("2026-12-05");
    s.frames(2);
    verify!(s.dlg_valid());
    call(&mut s, |k, cx, c, up| k.fn_accept_dialog(cx, c, up));
    s.frames(20);
    compare!(s.dlg_text(), "2026-12-05");
});

// The stacked SpinBox: narrow, + across its top, - across its foot.
rdil_test!(Review33Dp, stacked_spin_box, {
    let mut s = screen();
    s.frames(2);
    println!("stack {:.1} x {:.1}", s.stack_w(), s.stack_h());
    verify!(s.stack_w() < 90.0);
    let r = s.rect("#stack");
    s.tap_at(r.x + r.w * 0.5, r.y + 6.0);
    s.frames(2);
    compare!(s.stack_value(), 6);
    s.tap_at(r.x + r.w * 0.5, r.y + r.h - 6.0);
    s.tap_at(r.x + r.w * 0.5, r.y + r.h - 6.0);
    s.frames(2);
    compare!(s.stack_value(), 4);
});

rdil_test_main!();
