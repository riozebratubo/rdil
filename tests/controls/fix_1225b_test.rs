//! Controls review 2026-12-25, second pass (DIL's tests/regress/controls-1225b/fix_probe_dtest.cpp),
//! against screens/fix-1225b-probe.dil: what its fixes changed.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, expect_ge, expect_gt, expect_le, expect_lt, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_1225b_probe::Fix1225b;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Fix1225b;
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

// Eight tabs in 200 dp scroll, and each is as wide as its own label asks: the long one
// wider than the short one, none under the least width.
rdil_test!(Fix1225b, scrolling_tabs_are_as_wide_as_their_labels, {
    let s = screen();
    expect_gt!(s.tabs_wide(), s.tabs_view() + 100.0);
    expect_ge!(s.short_tab(), 55.5);
    expect_gt!(s.long_tab(), s.short_tab() + 40.0);
});

// Home and End go to the first and the last tab.
rdil_test!(Fix1225b, home_and_end_walk_a_tab_bar, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_many(cx, c, up));
    s.frames(2);
    s.key(Key_End, 0, "");
    s.frames(3);
    expect_compare!(s.many_index(), 7);
    s.key(Key_Home, 0, "");
    s.frames(3);
    expect_compare!(s.many_index(), 0);
});

// A window's own header is not inside its body; a page's bars are, and add no inset of
// their own.
rdil_test!(Fix1225b, bars_in_a_window_body_know_the_insets_are_kept, {
    let s = screen();
    expect!(!s.window_bar_clear());
    expect!(s.page_bar_clear());
    expect!(s.page_tabs_clear());
});

// A Dial that is not live says `moved` as it is turned, and sets its value only as the
// finger lets go.
rdil_test!(Fix1225b, a_dial_that_is_not_live_says_moved, {
    let mut s = screen();
    let r = s.rect("#dial");
    // The Dial is 0 at its bottom left: up the left side and over the top.
    s.press(1, r.x + r.w * 0.05, r.y + r.h * 0.5);
    s.pointer_move(1, r.x + r.w * 0.2, r.y + r.h * 0.2);
    s.pointer_move(1, r.x + r.w * 0.5, r.y + r.h * 0.05);
    s.frames(2);
    expect_gt!(s.dial_moves(), 0);
    expect_compare!(s.dial_value(), 0.0);
    s.release(1, r.x + r.w * 0.5, r.y + r.h * 0.05);
    s.frames(2);
    expect_gt!(s.dial_value(), 20.0);
});

// A SpinBox is as wide for 5 as for 12345: its range's ends say how wide.
rdil_test!(Fix1225b, a_spin_box_keeps_its_width, {
    let mut s = screen();
    let w = s.spin_width();
    s.call_with(|k, cx, c| k.fn_spin_to(cx, c, &mut NoUp, 12345));
    s.frames(4);
    expect_compare!(s.spin_width(), w);
});

// Page Down in the open list moves the highlight a screenful.
rdil_test!(Fix1225b, page_keys_walk_an_open_combo, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_combo(cx, c, up));
    s.frames(6);
    expect!(s.combo_open());
    let at = s.combo_lit();
    s.key(Key_PageDown, 0, "");
    s.frames(3);
    expect_gt!(s.combo_lit(), at + 1);
    let down = s.combo_lit();
    s.key(Key_PageUp, 0, "");
    s.frames(3);
    expect_lt!(s.combo_lit(), down);
});

// A menu row asks for its shortcut's room.
rdil_test!(Fix1225b, a_menu_row_keeps_room_for_its_shortcut, {
    let s = screen();
    expect_gt!(s.keyed_row(), s.plain_row() + 20.0);
});

// A sheet with a TabBar over its list follows the list, not the bar's row.
rdil_test!(Fix1225b, a_sheet_follows_its_list_past_a_tab_bar, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_sheet(cx, c, up));
    s.frames(40);
    expect!(s.sheet_has_list());
    expect_gt!(s.sheet_list_top(), 60.0);
});

// Lines that do not wrap run past the box, and the view scrolls to them: sideways as well
// as down, the caret brought into sight.
rdil_test!(Fix1225b, lines_that_do_not_wrap_scroll_sideways, {
    let mut s = screen();
    expect!(s.no_wrap_wide());
    expect!(!s.wrap_wide());
    call(&mut s, |k, cx, c, up| k.fn_read_caret(cx, c, up));
    expect_gt!(s.caret_left(), 250.0);
    call(&mut s, |k, cx, c, up| k.fn_caret_to_end(cx, c, up));
    s.frames(6);
    call(&mut s, |k, cx, c, up| k.fn_read_caret(cx, c, up));
    expect_le!(s.caret_left(), 200.0);
});

// Space held, and the focus taken away: the press is said over.
rdil_test!(Fix1225b, a_held_space_is_let_go_with_the_focus, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_hold(cx, c, up));
    s.frames(2);
    s.key_down(Key_Space, 0, "");
    s.frames(2);
    expect_compare!(s.holds(), 1);
    expect_compare!(s.lets(), 0);
    call(&mut s, |k, cx, c, up| k.fn_focus_other(cx, c, up));
    s.frames(3);
    expect_compare!(s.lets(), 1);
});

// The wheel steps a RangeSlider's handle, and says moved.
rdil_test!(Fix1225b, the_wheel_moves_a_range_slider, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_wheel_range(cx, c, up));
    s.frames(3);
    expect_compare!(s.range_first(), 3.0);
    expect_compare!(s.range_moves(), 1);
});

// A colour dialog with no buttons keeps the colour picked when it is shut by Escape.
rdil_test!(Fix1225b, a_live_colour_dialog_keeps_its_pick, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_live(cx, c, up));
    s.frames(6);
    expect!(s.live_open());
    call(&mut s, |k, cx, c, up| k.fn_pick_live(cx, c, up));
    s.frames(3);
    s.key(Key_Escape, 0, "");
    s.frames(30);
    expect!(!s.live_open());
    expect_compare!(s.picked().u32() & 0xFF_FFFF, rdil_ui::Color::rgba(0x11, 0x22, 0x33, 0xff).u32() & 0xFF_FFFF);
});

// A long toast stays longer than a word.
rdil_test!(Fix1225b, a_long_toast_stays_longer, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_measure_toasts(cx, c, up));
    expect_compare!(s.toast_short(), 2000);
    expect_gt!(s.toast_long(), 3000);
    expect_le!(s.toast_long(), 4000);
});

rdil_test_main!();
