//! Controls review 2026-11-23c (DIL's tests/controls-core/review_1123c_probe_dtest.cpp):
//! views swapped under PullToRefresh / BottomSheet, AutocompleteField's highlight,
//! DatePicker's swipe, against screens/review-1123c-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::review_1123c_probe::Review1123cProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::{Key_Down, Key_Return};

type S = Screen<Review1123cProbe>;

fn screen() -> S {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 1000.0, height: 760.0, scale: 1.0, ..Default::default() })
}

// A PullToRefresh whose view is swapped (if / else) keeps a view.
rdil_test!(Ctl1123c, pull_to_refresh_view_swap, {
    let mut s = screen();
    s.frames(3);
    verify!(s.ptr_has());
    s.call_with(|k, cx, c| k.set_use_a(cx, c, false));
    println!("after swap: has target {}", s.ptr_has());
    verify!(s.ptr_has());
});

// An open BottomSheet whose list is swapped keeps a list.
rdil_test!(Ctl1123c, sheet_list_swap, {
    let mut s = screen();
    s.frames(2);
    s.call_with(|k, cx, c| k.fn_open_sheet(cx, c, &mut NoUp));
    s.frames(40);
    verify!(s.sheet_has());
    s.call_with(|k, cx, c| k.set_sheet_a(cx, c, false));
    println!("after swap: has list {}", s.sheet_has());
    verify!(s.sheet_has());
});

// The list opens under a resting mouse: nothing is chosen for the person.
rdil_test!(Ctl1123c, list_opens_under_resting_mouse, {
    let mut s = screen();
    s.frames(2);
    s.tap("#ac");
    s.frames(2);
    let f = s.rect("#ac");
    s.hover(f.x + 60.0, f.y + f.h + 70.0);
    s.frames(2);
    s.type_text("r");
    s.frames(5);
    verify!(s.auto_open());
    println!("opened under the mouse: highlighted {}", s.auto_hi());
    s.key(Key_Return, 0, "");
    s.frames(3);
    println!("Return: text '{}'", s.auto_text());
    compare!(s.auto_text(), "r");
});

// Typing on after walking the list: Return does not take another row.
rdil_test!(Ctl1123c, typing_resets_the_highlight, {
    let mut s = screen();
    s.frames(2);
    s.tap("#ac");
    s.frames(2);
    s.hover(5.0, 700.0);
    s.type_text("Row ");
    s.frames(3);
    for _ in 0..3 {
        s.key(Key_Down, 0, "");
        s.frames(2);
    }
    println!("walked to {}", s.auto_hi());
    s.type_text("1");
    s.frames(3);
    println!("typed 1: highlighted {}", s.auto_hi());
    s.key(Key_Return, 0, "");
    s.frames(3);
    println!("Return: text '{}'", s.auto_text());
    compare!(s.auto_text(), "Row 1");
});

// A swipe that ends on the day it began (cells wider than 48 dp): the month turns, and no
// day of the new month is picked.
rdil_test!(Ctl1123c, swipe_inside_a_wide_cell, {
    let mut s = screen();
    s.frames(3);
    let g = s.rect("#wide/pages");
    let cw = s.wide_cell_w() as f32;
    println!("cell {cw:.1}");
    let (x, y) = (g.x + 3.0 * cw + 4.0, g.y + g.h * 0.55);
    let before = s.wide_text().to_string();
    let m0 = s.wide_month();
    let m = PointerDevice::Mouse;
    s.input(InputKind::Press, 0, x, y, m, LEFT_BUTTON);
    s.frame();
    s.frames(1);
    for i in 1..=6 {
        s.input(InputKind::Move, 0, x + 9.0 * i as f32, y, m, LEFT_BUTTON);
        s.frame();
        s.frames(1);
    }
    s.input(InputKind::Release, 0, x + 54.0, y, m, LEFT_BUTTON);
    s.frame();
    s.frames(5);
    println!("month {m0} -> {}, date {before} -> {}", s.wide_month(), s.wide_text());
    compare!(s.wide_text().to_string(), before);
    compare!(s.wide_month(), m0 - 1);
});

rdil_test_main!();
