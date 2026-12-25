//! Controls review 2026-12-25 (DIL's tests/regress/controls-1225/fix_probe_dtest.cpp), against
//! screens/fix-probe.dil: what its fixes changed in how controls answer the keyboard and a
//! finger.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, expect_ge, expect_gt, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_probe::Fix1225;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Fix1225;
type S = Screen<P>;

fn screen() -> S {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0);
    }
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 700.0, scale: 1.0, ..Default::default() });
    s.frames(5);
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// Left and Right go from tab to tab, and from one navigation item to the next.
rdil_test!(Fix1225, arrows_walk_tabs_and_navigation_items, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_tab(cx, c, up));
    s.frames(2);
    s.key(Key_Right, 0, "");
    s.frames(3);
    expect_compare!(s.tab_index(), 1);
    s.key(Key_Right, 0, "");
    s.frames(3);
    expect_compare!(s.tab_index(), 2);
    s.key(Key_Left, 0, "");
    s.frames(3);
    expect_compare!(s.tab_index(), 1);

    call(&mut s, |k, cx, c, up| k.fn_focus_nav(cx, c, up));
    s.frames(2);
    s.key(Key_Right, 0, "");
    s.frames(3);
    expect_compare!(s.nav_index(), 1);
    s.key(Key_Left, 0, "");
    s.frames(3);
    expect_compare!(s.nav_index(), 0);
});

// 0..0.3 by 0.1 is four marks and 0..0.7 eight: the division comes out a hair under the
// whole number.
rdil_test!(Fix1225, step_marks_are_counted_whole, {
    let s = screen();
    expect_compare!(s.ticks(), 4);
    expect_compare!(s.range_ticks(), 8);
});

// A modal sheet has the keyboard: Space does not press the button under it.
rdil_test!(Fix1225, modal_sheet_takes_the_keys, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_under(cx, c, up));
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_open_sheet(cx, c, up));
    s.advance(600);
    expect!(s.sheet_open());
    s.key(Key_Space, 0, " ");
    s.frames(3);
    expect!(!s.under_clicked());
    s.key(Key_Escape, 0, "");
    s.advance(600);
    expect!(!s.sheet_open());
    // ...and the page has them again once it is shut.
    s.key(Key_Space, 0, " ");
    s.frames(3);
    expect!(s.under_clicked());
});

// What is typed within a second is one word: "ste" is Steel, not a row under E.
rdil_test!(Fix1225, combo_key_search_takes_a_word, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_combo(cx, c, up));
    s.frames(2);
    s.key('S' as i32, 0, "s");
    s.frames(2);
    expect_compare!(s.combo_index(), 0);
    s.key('T' as i32, 0, "t");
    s.frames(2);
    expect_compare!(s.combo_index(), 0);
    s.key('E' as i32, 0, "e");
    s.frames(2);
    expect_compare!(s.combo_index(), 2);
    // After a second the next letter starts over; the same letter again walks on.
    s.advance(1200);
    s.key('S' as i32, 0, "s");
    s.frames(2);
    expect_compare!(s.combo_index(), 0);
    s.key('S' as i32, 0, "s");
    s.frames(2);
    expect_compare!(s.combo_index(), 1);
    // A shortcut is no search.
    s.advance(1200);
    s.key('T' as i32, ControlModifier, "t");
    s.frames(2);
    expect_compare!(s.combo_index(), 1);
});

rdil_test!(Fix1225, tumbler_home_and_end, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_tumbler(cx, c, up));
    s.frames(2);
    s.key(Key_End, 0, "");
    s.advance(600);
    expect_compare!(s.tumbler_index(), 2);
    s.key(Key_Home, 0, "");
    s.advance(600);
    expect_compare!(s.tumbler_index(), 0);
});

rdil_test!(Fix1225, time_spinner_boxes_hold_their_number, {
    let s = screen();
    expect_ge!(s.spinner_box(), 140.0);
});

// Buttons wider together than the dialog go one under the other; a dialog with room keeps
// them in a row.
rdil_test!(Fix1225, dialog_buttons_stack_when_too_wide, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.advance(600);
    expect!(s.dlg_stacked());
    s.key(Key_Escape, 0, "");
    s.advance(600);
    call(&mut s, |k, cx, c, up| k.fn_open_wide(cx, c, up));
    s.advance(600);
    expect!(!s.wide_stacked());
});

// The button a menu was opened from has the keyboard again once it is shut.
rdil_test!(Fix1225, menu_gives_the_keyboard_back, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_menu_button(cx, c, up));
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.advance(600);
    expect!(s.menu_open());
    s.key(Key_Escape, 0, "");
    s.advance(600);
    expect!(!s.menu_open());
    s.key(Key_Space, 0, " ");
    s.frames(3);
    expect_compare!(s.menu_clicks(), 1);
});

// A press on a picker's strip picks nothing; letting go does.
rdil_test!(Fix1225, picker_strip_waits_for_the_release, {
    let mut s = screen();
    s.press(1, 620.0, 140.0);
    s.frames(2);
    expect!((s.hue() - 0.2).abs() < 0.001);
    s.release(1, 620.0, 140.0);
    s.frames(2);
    expect_gt!(s.hue(), 0.5);
});

rdil_test!(Fix1225, segmented_choice_follows_fewer_options, {
    let mut s = screen();
    expect_compare!(s.segment(), 2);
    call(&mut s, |k, cx, c, up| k.fn_fewer_segments(cx, c, up));
    s.frames(3);
    expect_compare!(s.segment(), 1);
});

// Eight tabs in 200 dp keep their least width and the row scrolls.
rdil_test!(Fix1225, many_tabs_scroll, {
    let s = screen();
    expect_gt!(s.tabs_wide(), s.tabs_view() + 100.0);
});

rdil_test_main!();
