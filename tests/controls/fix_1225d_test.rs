//! Controls review 2026-12-25, fourth pass (DIL's tests/regress/controls-1225d/fix_probe_dtest.cpp),
//! against screens/fix-1225d-probe.dil: what its fixes changed.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_1225d_probe::Fix1225d;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Fix1225d;
type S = Screen<P>;

fn screen() -> S {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0);
    }
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 700.0, scale: 1.0, ..Default::default() });
    s.frames(6);
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// Enter on a button in a dialog's content clicks that button; it went past it to the
// dialog's OK.
rdil_test!(Fix1225d, enter_clicks_the_focused_button_in_a_dialog, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_form(cx, c, up));
    s.frames(20);
    call(&mut s, |k, cx, c, up| k.fn_focus_browse(cx, c, up));
    s.frames(2);
    s.key(Key_Return, 0, "");
    s.frames(3);
    expect_compare!(s.browses(), 1);
    expect_compare!(s.accepts(), 0);
    expect!(s.form_open());
});

// Escape with a field's suggestions up in a dialog shuts the suggestions, and only the
// next one the dialog.
rdil_test!(Fix1225d, escape_shuts_the_suggestions_before_the_dialog, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_form(cx, c, up));
    s.frames(20);
    call(&mut s, |k, cx, c, up| k.fn_focus_ac(cx, c, up));
    s.frames(2);
    s.key('J' as i32, 0, "j");
    s.frames(20);
    expect!(s.list_open());
    s.key(Key_Escape, 0, "");
    s.frames(20);
    expect!(!s.list_open());
    expect!(s.form_open());
    s.key(Key_Escape, 0, "");
    s.frames(20);
    expect!(!s.form_open());
});

// A dialog that does not close on Escape counts it (dil_backs), for what it holds to go
// a step back: a DatePickerDialog's page of years.
rdil_test!(Fix1225d, a_dialog_that_keeps_escape_says_so, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_held(cx, c, up));
    s.frames(20);
    expect_compare!(s.backs(), 0);
    s.key(Key_Escape, 0, "");
    s.frames(3);
    expect_compare!(s.backs(), 1);
    expect!(s.held_open());
});

// Escape on a pushed page is a Shortcut's first, and pops the page only when nothing
// wanted it.
rdil_test!(Fix1225d, escape_is_the_pages_before_it_pops_it, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_push_second(cx, c, up));
    s.frames(3);
    expect_compare!(s.depth(), 2);
    call(&mut s, |k, cx, c, up| k.fn_arm(cx, c, up));
    s.frames(2);
    s.key(Key_Escape, 0, "");
    s.frames(3);
    expect_compare!(s.escapes(), 1);
    expect_compare!(s.depth(), 2);
    s.key(Key_Escape, 0, "");
    s.frames(40);
    expect_compare!(s.escapes(), 1);
    expect_compare!(s.depth(), 1);
});

// A ComboBox with no rows opens nothing.
rdil_test!(Fix1225d, an_empty_combo_box_does_not_open, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_none(cx, c, up));
    s.frames(6);
    expect!(!s.combo_open());
});

// A BottomSheet says opened() once it has come to rest, not as it sets off.
rdil_test!(Fix1225d, a_sheet_says_opened_when_it_is_up, {
    let mut s = screen();
    // (the first showing has no slide: the sheet learns its room as it is laid out)
    call(&mut s, |k, cx, c, up| k.fn_open_sheet(cx, c, up));
    s.frames(60);
    expect_compare!(s.sheet_opens(), 1);
    call(&mut s, |k, cx, c, up| k.fn_close_sheet(cx, c, up));
    s.frames(60);
    call(&mut s, |k, cx, c, up| k.fn_open_sheet(cx, c, up));
    s.frames(2);
    expect_compare!(s.sheet_opens(), 1);
    s.frames(60);
    expect_compare!(s.sheet_opens(), 2);
});

// A key that would leave the page of months moves nothing; a date typed with the
// separator its language ends it with is a date.
rdil_test!(Fix1225d, the_months_keys_stay_on_the_page_and_a_trailing_dot_is_read, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_month_down_from(cx, c, &mut NoUp, 9));
    s.frames(2);
    expect_compare!(s.month_at(), 9);
    s.call_with(|k, cx, c| k.fn_month_up_from(cx, c, &mut NoUp, 2));
    s.frames(2);
    expect_compare!(s.month_at(), 2);
    s.call_with(|k, cx, c| k.fn_month_down_from(cx, c, &mut NoUp, 5));
    s.frames(2);
    expect_compare!(s.month_at(), 8);
    s.call_with(|k, cx, c| k.fn_parse(cx, c, &mut NoUp, "1999. 11. 22.".to_string()));
    s.frames(2);
    expect!(s.date_ok());
});

rdil_test_main!();
