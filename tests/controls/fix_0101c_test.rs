//! The controls audit of 2027-01-01 (the sixth), carried from DIL, against
//! screens/fix-0101c-probe.dil: `opened` written opens and closes, a list and a menu go
//! with what they hang from, a modal dialog ends a press in progress, a Dialog taller than
//! the screen is kept inside it, activated() is said for what a person chooses and not for
//! what the app writes, a TimePicker has seconds and keeps a pick inside its span, and a
//! toast's action is heard.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_0101c_probe::Fix0101c;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::*;

type S = Screen<Fix0101c>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 900.0, scale: 1.0, ..Default::default() });
    s.set_size(900.0, 900.0);
    s.frames(3);
    s
}

fn mouse(s: &mut S, kind: InputKind, x: f32, y: f32) {
    s.input(kind, 1, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
}

rdil_test!(Fix0101c, opened_written_opens_and_closes, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_dlg_set(cx, c, &mut NoUp, true));
    s.advance(500);
    expect!(s.dlg_open());
    expect_compare!(s.dlg_opens(), 1);
    s.call_with(|k, cx, c| k.fn_dlg_set(cx, c, &mut NoUp, false));
    s.advance(500);
    expect!(!s.dlg_open());
    expect_compare!(s.dlg_closes(), 1);

    s.call_with(|k, cx, c| k.fn_combo_set(cx, c, &mut NoUp, true));
    s.advance(400);
    expect!(s.combo_open());
    s.call_with(|k, cx, c| k.fn_combo_set(cx, c, &mut NoUp, false));
    s.advance(400);
    expect!(!s.combo_open());

    s.call_with(|k, cx, c| k.fn_menu_set(cx, c, &mut NoUp, true));
    s.advance(400);
    expect!(s.menu_open());
    s.call_with(|k, cx, c| k.fn_menu_set(cx, c, &mut NoUp, false));
    s.advance(400);
    expect!(!s.menu_open());

    s.call_with(|k, cx, c| k.fn_sheet_set(cx, c, &mut NoUp, true));
    s.advance(800);
    expect!(s.sheet_open());
    expect_compare!(s.sheet_shows(), 1);
    s.call_with(|k, cx, c| k.fn_sheet_set(cx, c, &mut NoUp, false));
    s.advance(800);
    expect!(!s.sheet_open());

    s.call_with(|k, cx, c| k.fn_drawer_set(cx, c, &mut NoUp, true));
    s.advance(800);
    expect!(s.drawer_open());
    s.call_with(|k, cx, c| k.fn_drawer_set(cx, c, &mut NoUp, false));
    s.advance(800);
    expect!(!s.drawer_open());
});

rdil_test!(Fix0101c, a_list_goes_with_its_box, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_combo_open_it(cx, c, &mut NoUp));
    s.advance(400);
    expect!(s.combo_open());
    s.call_with(|k, cx, c| k.fn_combo_visible(cx, c, &mut NoUp, false));
    s.advance(400);
    expect!(!s.combo_open());
    s.call_with(|k, cx, c| k.fn_combo_visible(cx, c, &mut NoUp, true));
    s.call_with(|k, cx, c| k.fn_combo_open_it(cx, c, &mut NoUp));
    s.advance(400);
    expect!(s.combo_open());
    s.call_with(|k, cx, c| k.fn_combo_enabled(cx, c, &mut NoUp, false));
    s.advance(400);
    expect!(!s.combo_open());
    s.call_with(|k, cx, c| k.fn_combo_enabled(cx, c, &mut NoUp, true));
    // ...and with the page it is on.
    s.call_with(|k, cx, c| k.fn_combo_open_it(cx, c, &mut NoUp));
    s.advance(400);
    s.call_with(|k, cx, c| k.fn_box(cx, c, &mut NoUp, false));
    s.advance(400);
    expect!(!s.combo_open());
});

rdil_test!(Fix0101c, a_menu_goes_with_what_it_hangs_from, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_menu_set(cx, c, &mut NoUp, true));
    s.advance(400);
    expect!(s.menu_open());
    // Up and at rest: nothing polls while it is open.
    expect!(s.settle(2000));
    s.call_with(|k, cx, c| k.fn_menu_host_visible(cx, c, &mut NoUp, false));
    s.advance(400);
    expect!(!s.menu_open());
});

rdil_test!(Fix0101c, a_modal_dialog_ends_a_press, {
    let mut s = screen();
    let b = s.rect("#b1");
    let (x, y) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    mouse(&mut s, InputKind::Press, x, y);
    expect!(s.b_pressed());
    s.call_with(|k, cx, c| k.fn_dlg_open_it(cx, c, &mut NoUp));
    s.advance(500);
    expect!(!s.b_pressed());
    expect_compare!(s.cancels(), 1);
    mouse(&mut s, InputKind::Release, x, y);
    s.frames(3);
    expect_compare!(s.clicks(), 0);
    expect!(s.dlg_open());
});

rdil_test!(Fix0101c, a_tall_dialog_stays_on_the_screen, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_dlg_open_it(cx, c, &mut NoUp));
    s.advance(500);
    // 1400 dp of content in a 900 dp window: the card is no taller than the window.
    expect2!(s.dlg_h() <= 900.0, format!("{}", s.dlg_h()));
});

rdil_test!(Fix0101c, activated_is_the_users, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_tab_to(cx, c, &mut NoUp, 2));
    s.call_with(|k, cx, c| k.fn_tum_to(cx, c, &mut NoUp, 2));
    s.advance(600);
    expect_compare!(s.tab_index(), 2);
    expect_compare!(s.tab_acts(), 0);
    expect_compare!(s.tumbler_index(), 2);
    expect_compare!(s.tum_acts(), 0);
    let t = s.rect("#tabs");
    s.tap_at(t.x + 40.0, t.y + t.h * 0.5);
    s.advance(300);
    expect_compare!(s.tab_index(), 0);
    expect_compare!(s.tab_acts(), 1);
    s.call_with(|k, cx, c| k.fn_focus_tum(cx, c, &mut NoUp));
    s.key(Key_Down, 0, "");
    s.advance(600);
    expect_compare!(s.tumbler_index(), 3);
    expect_compare!(s.tum_acts(), 1);
});

rdil_test!(Fix0101c, a_time_picker_with_seconds_and_a_span, {
    let mut s = screen();
    expect_compare!(s.second(), 15);
    // The picker's own keys step what the dial shows.
    s.call_with(|k, cx, c| k.fn_clock_mode(cx, c, &mut NoUp, "second".to_string()));
    s.call_with(|k, cx, c| k.fn_focus_clock(cx, c, &mut NoUp));
    s.key(Key_Plus, 0, "+");
    expect_compare!(s.second(), 16);
    expect_compare!(s.minute(), 20);
    // 09:00 to 17:30: eight hours on from 10:20 is past the end, and comes back to it.
    s.call_with(|k, cx, c| k.fn_clock_mode(cx, c, &mut NoUp, "hour".to_string()));
    for _ in 0..8 {
        s.key(Key_Plus, 0, "+");
    }
    expect_compare!(s.hour(), 17);
    expect_compare!(s.minute(), 30);
    // ...and back from 09 stops at the start.
    for _ in 0..12 {
        s.key(Key_Minus, 0, "-");
    }
    expect_compare!(s.hour(), 9);
    expect_compare!(s.minute(), 0);
});

rdil_test!(Fix0101c, a_toasts_action_is_heard, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_toast(cx, c, &mut NoUp));
    s.advance(400);
    expect!(s.toast_busy());
    // The action is the word at the bubble's end: the bubble is at the bottom centre.
    let mut hit = false;
    for dx in [40.0_f32, 60.0, 80.0, 100.0, 20.0] {
        s.tap_at(450.0 + dx, 900.0 - 40.0);
        s.frames(3);
        if s.toast_acts() > 0 {
            hit = true;
            break;
        }
    }
    expect2!(hit, "no tap near the bubble's end reached the action".to_string());
    expect_compare!(s.toast_acts(), 1);
});

rdil_test_main!();
