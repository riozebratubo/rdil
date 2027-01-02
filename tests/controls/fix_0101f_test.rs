//! The controls audit of 2027-01-01 (the ninth), carried from DIL, against
//! screens/fix-0101f-probe.dil: an accent written on a container or on a control is the
//! one they draw with; a Pane, Frame, GroupBox, ToolBar, Page and MenuBar are solid to a
//! press; a CheckDelegate and a SwipeDelegate take children; Space held says pressAndHold
//! as a finger does; ComboBox.step() says nothing; a navigation item tapped again says
//! activated; a DatePickerDialog opens and answers, and a picker built late has its days
//! once shown.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_0101f_probe::Fix0101fProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;

type S = Screen<Fix0101fProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 900.0, scale: 1.0, ..Default::default() });
    s.set_size(900.0, 900.0);
    s.frames(3);
    s
}

fn tap(s: &mut S, sel: &str, fx: f32, fy: f32) {
    let r = s.rect(sel);
    s.tap_at(r.x + r.w * fx, r.y + r.h * fy);
    s.advance(500); // never a double tap
}

rdil_test!(Fix0101f, an_accent_written_above_is_the_controls, {
    let mut s = screen();
    expect!(s.dots_tinted());
    expect!(s.tabs_tinted());
    expect!(s.high_tinted());
    expect!(s.own_tinted());
    expect!(!s.plain_tinted());
    expect!(!s.plain_high_tinted());
    // ...and follows it when it changes while running.
    s.call_with(|k, cx, c| k.fn_rebrand(cx, c, &mut NoUp));
    s.frames(3);
    expect!(s.dots_tinted());
    expect!(s.tabs_tinted());
    expect!(s.high_tinted());
    expect!(s.own_tinted());
    expect!(!s.plain_tinted());
});

rdil_test!(Fix0101f, containers_are_solid_to_a_press, {
    let mut s = screen();
    for id in ["#sPane", "#sFrame", "#sGroup", "#sBar", "#sPage", "#sMenuBar"] {
        tap(&mut s, id, 0.9, 0.8);
        expect_compare!(s.under_clicks(), 0);
    }
    // A Label is text: what is under it still hears.
    tap(&mut s, "#sLabel", 0.5, 0.5);
    expect_compare!(s.under_clicks(), 1);
});

rdil_test!(Fix0101f, check_and_swipe_rows_take_children, {
    let mut s = screen();
    tap(&mut s, "#cdBtn", 0.5, 0.5);
    expect_compare!(s.check_inner(), 1);
    expect!(!s.check_row_on());
    tap(&mut s, "#cdel", 0.1, 0.5);
    expect!(s.check_row_on());
    tap(&mut s, "#swBtn", 0.5, 0.5);
    expect_compare!(s.swipe_inner(), 1);
    expect_compare!(s.swipe_clicks(), 0);
    tap(&mut s, "#swr", 0.1, 0.5);
    expect_compare!(s.swipe_clicks(), 1);
});

rdil_test!(Fix0101f, space_held_is_a_hold, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_focus_hold(cx, c, &mut NoUp));
    s.frames(2);
    s.key_down(Key_Space, 0, "");
    s.advance(1500);
    s.key_up(Key_Space, 0, "");
    s.frames(3);
    expect_compare!(s.holds(), 1);
    expect_compare!(s.hold_clicks(), 0);
    // A short Space is still a click there...
    s.key(Key_Space, 0, "");
    s.frames(3);
    expect_compare!(s.hold_clicks(), 1);
    expect_compare!(s.holds(), 1);
    // ...and a long one where nobody listens for the hold.
    s.call_with(|k, cx, c| k.fn_focus_plain(cx, c, &mut NoUp));
    s.frames(2);
    s.key_down(Key_Space, 0, "");
    s.advance(1500);
    s.key_up(Key_Space, 0, "");
    s.frames(3);
    expect_compare!(s.plain_clicks(), 1);
});

rdil_test!(Fix0101f, a_combo_stepped_by_the_screen_says_nothing, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_combo_step(cx, c, &mut NoUp));
    s.frames(3);
    expect_compare!(s.combo_index(), 1);
    expect_compare!(s.combo_acts(), 0);
    s.call_with(|k, cx, c| k.fn_focus_combo(cx, c, &mut NoUp));
    s.frames(2);
    s.key(Key_Down, 0, "");
    s.frames(3);
    expect_compare!(s.combo_index(), 2);
    expect_compare!(s.combo_acts(), 1);
});

rdil_test!(Fix0101f, a_navigation_item_tapped_again_says_activated, {
    let mut s = screen();
    tap(&mut s, "#nav", 0.5, 0.5);
    expect_compare!(s.nav_index(), 1);
    expect_compare!(s.nav_acts(), 1);
    tap(&mut s, "#nav", 0.5, 0.5);
    expect_compare!(s.nav_index(), 1);
    expect_compare!(s.nav_acts(), 2);
    s.call_with(|k, cx, c| k.fn_nav_to(cx, c, &mut NoUp, 2));
    s.frames(3);
    expect_compare!(s.nav_index(), 2);
    expect_compare!(s.nav_acts(), 2);
});

rdil_test!(Fix0101f, the_date_dialog_opens_and_answers, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_date_open_it(cx, c, &mut NoUp));
    s.advance(600);
    expect!(s.date_open());
    s.call_with(|k, cx, c| k.fn_date_accept(cx, c, &mut NoUp));
    s.advance(600);
    expect!(!s.date_open());
    expect_compare!(s.date_accepts(), 1);
});

// A picker told to wait (as the dialog tells its own) has no month until it is first shown:
// a shut dialog built the whole calendar with the screen.
rdil_test!(Fix0101f, a_lazy_picker_builds_its_month_when_shown, {
    let mut s = screen();
    expect!(s.find_all("text:'Wed'").is_empty());
    s.call_with(|k, cx, c| k.fn_lazy_show(cx, c, &mut NoUp));
    s.frames(3);
    expect_compare!(s.find_all("text:'Wed'").len(), 1);
});

rdil_test_main!();
