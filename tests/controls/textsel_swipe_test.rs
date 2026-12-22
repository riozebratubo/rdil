//! Mouse selection probe (2026-10-09): a mouse dragged across an editor's text selects it,
//! and the SwipeView (or ScrollView) around it does not take the drag; a finger still
//! swipes the page -- DIL's tests/regress/textsel-swipe-1009/textsel_swipe_1009_dtest.cpp
//! against screens/textsel-swipe-1009.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::textsel_swipe_1009::TextSelSwipe1009;
use rdil_ui::generated::NoUp;

type S = Screen<TextSelSwipe1009>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 700.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

rdil_test!(TextSelSwipe, mouse_drag_selects_in_a_text_field_and_keeps_the_page, {
    let mut s = screen();
    let r = s.rect("#tf");
    let y = r.y + r.h * 0.6;
    s.mouse_drag(r.x + r.w - 30.0, y, r.x + 40.0, y, 12);
    s.frames(30); // (a focused editor blinks: settle() never ends)
    expect2!(s.page() == 0, format!("the page stays put: page {}", s.page()));
    expect2!(s.tf_sel() > 10, format!("the drag selected the field's text: {} chars", s.tf_sel()));
});

rdil_test!(TextSelSwipe, mouse_drag_selects_in_a_text_area_and_keeps_the_page, {
    let mut s = screen();
    let r = s.rect("#ta");
    let y = r.y + 30.0;
    s.mouse_drag(r.x + r.w - 30.0, y, r.x + 30.0, y, 12); // along the first line
    s.frames(30);
    expect2!(s.page() == 0, format!("the page stays put: page {}", s.page()));
    expect2!(s.ta_sel() > 10, format!("the drag selected the area's text: {} chars", s.ta_sel()));
});

rdil_test!(TextSelSwipe, mouse_drag_down_a_scroll_view_area_selects_not_scrolls, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_fill(cx, c, &mut NoUp));
    s.settle(2000);
    let r = s.rect("#sv");
    s.mouse_drag(r.x + 40.0, r.y + 30.0, r.x + 120.0, r.y + 100.0, 12);
    s.frames(30);
    // A view that took the drag would have moved with the pointer, 70 px.
    expect2!(s.sv_offset() < 20.0, format!("the view did not take the drag: offset {}", s.sv_offset()));
    expect2!(s.tsv_sel() > 10, format!("the drag selected the text: {} chars", s.tsv_sel()));
});

// A finger is still the page's: swiped across the field, the page turns.
rdil_test!(TextSelSwipe, finger_swipe_across_the_field_still_turns_the_page, {
    let mut s = screen();
    let r = s.rect("#tf");
    s.swipe_at(r.x + r.w - 30.0, r.y + r.h * 0.5, -300.0, 0.0, 250);
    s.settle(2000);
    expect2!(s.page() == 1, format!("the finger turned the page: page {}", s.page()));
});

rdil_test_main!();
