//! Controls review 2026-12-25, third pass (DIL's tests/regress/controls-1225c/fix_probe_dtest.cpp),
//! against screens/fix-1225c-probe.dil: what its fixes changed.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, expect_gt, expect_lt, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_1225c_probe::Fix1225c;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Fix1225c;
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

// Enter still held from what opened a dialog repeats into it and answers nothing; a
// press of its own accepts.
rdil_test!(Fix1225c, a_repeating_enter_does_not_answer_a_dialog, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_ask(cx, c, up));
    s.frames(6);
    expect!(s.ask_open());
    s.call_with(|_, cx, _| {
        cx.tree.key(true, Key_Return, 0, "", true);
    });
    s.frames(3);
    expect!(s.ask_open());
    expect_compare!(s.accepts(), 0);
    s.key(Key_Return, 0, "");
    s.frames(3);
    expect_compare!(s.accepts(), 1);
    expect!(!s.ask_open());
});

// Space inside a word typed on a closed ComboBox is part of the word, and opens nothing.
rdil_test!(Fix1225c, a_space_in_a_typed_word_does_not_open_a_combo, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_combo(cx, c, up));
    s.frames(2);
    for (code, text) in [('N' as i32, "n"), ('E' as i32, "e"), ('W' as i32, "w"), (Key_Space, " "), ('Y' as i32, "y")] {
        s.key(code, 0, text);
        s.frames(1);
    }
    s.frames(2);
    expect_compare!(s.combo_index(), 2);
    expect!(!s.combo_open());
});

// Page Up is ten steps on a SpinBox, End and Home its two ends.
rdil_test!(Fix1225c, page_and_end_keys_step_a_spin_box, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_spin(cx, c, up));
    s.frames(2);
    s.key(Key_PageUp, 0, "");
    s.frames(2);
    expect_compare!(s.spin_value(), 60);
    s.key(Key_End, 0, "");
    s.frames(2);
    expect_compare!(s.spin_value(), 100);
    s.key(Key_Home, 0, "");
    s.frames(2);
    expect_compare!(s.spin_value(), 0);
});

// A Dial that wraps goes round under the keys too.
rdil_test!(Fix1225c, the_keys_take_a_wrapping_dial_round, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_dial(cx, c, up));
    s.frames(2);
    s.key(Key_Up, 0, "");
    s.frames(2);
    expect_compare!(s.dial_value(), 0.0);
    expect_compare!(s.wraps(), 1);
});

// A mouse's press on a Dial turns it there and then; a finger's tap turns nothing.
rdil_test!(Fix1225c, a_mouse_click_turns_a_dial_and_a_tap_does_not, {
    let mut s = screen();
    let r = s.rect("#plain");
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.08);
    s.tap_at(x, y);
    s.frames(2);
    expect_compare!(s.plain_dial(), 0.0);
    s.mouse_drag(x, y, x, y, 1);
    s.frames(2);
    expect_gt!(s.plain_dial(), 30.0);
});

// What begins with the text comes before what only holds it, and accents do not count.
rdil_test!(Fix1225c, suggestions_rank_and_fold, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_type_ac(cx, c, &mut NoUp, "an".to_string()));
    s.frames(2);
    expect_compare!(s.hits(), 3);
    expect_compare!(s.first_hit(), "Andorra");
    s.call_with(|k, cx, c| k.fn_type_ac(cx, c, &mut NoUp, "sao".to_string()));
    s.frames(2);
    expect_compare!(s.hits(), 1);
    expect_compare!(s.first_hit(), "São Paulo");
});

// A typed date takes another separator than the pattern's, and a year of two digits is
// the nearest one.
rdil_test!(Fix1225c, a_typed_date_is_read_kindly, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_parse(cx, c, &mut NoUp, "22-11-1999".to_string()));
    expect!(s.date_ok());
    expect_compare!(s.year_read(), 1999);
    s.call_with(|k, cx, c| k.fn_parse(cx, c, &mut NoUp, "1/2/85".to_string()));
    expect_compare!(s.year_read(), 1985);
    s.call_with(|k, cx, c| k.fn_parse(cx, c, &mut NoUp, "1/2/30".to_string()));
    expect_compare!(s.year_read(), 2030);
    s.call_with(|k, cx, c| k.fn_parse(cx, c, &mut NoUp, "31/02/2026".to_string()));
    expect!(!s.date_ok());
});

// A year picked goes on to its months, and a month picked back to the days.
rdil_test!(Fix1225c, a_year_goes_on_to_its_months, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_pick_year(cx, c, up));
    s.frames(3);
    expect!(s.months_up());
    call(&mut s, |k, cx, c, up| k.fn_pick_month(cx, c, up));
    s.frames(3);
    expect!(!s.months_up());
    expect_compare!(s.shown_month(), 2);
});

// A TimePickerDialog opens, and a rejected one puts its time back.
rdil_test!(Fix1225c, a_time_picker_dialog_puts_back_what_was_rejected, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_time(cx, c, up));
    s.frames(6);
    expect!(s.time_open());
    call(&mut s, |k, cx, c, up| k.fn_reject_time(cx, c, up));
    s.frames(6);
    expect!(!s.time_open());
    expect_compare!(s.time_hour(), 7);
});

// A long tip stays longer than a word; a word keeps the tip's own timeout.
rdil_test!(Fix1225c, a_long_tip_stays_to_be_read, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_measure_tips(cx, c, up));
    s.frames(2);
    expect_compare!(s.short_life(), 3000.0);
    expect_gt!(s.long_life(), 3000.0);
    expect_lt!(s.long_life(), 9000.5);
});

// One of a set in a menu is marked as a radio button, the other rows as check boxes.
rdil_test!(Fix1225c, an_exclusive_menu_row_is_a_radio, {
    let s = screen();
    expect!(s.radio_row());
    expect!(!s.check_row());
});

rdil_test_main!();
