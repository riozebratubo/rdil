//! The pointer's shape over text (2026-12-29): DIL's
//! tests/runtime-input/cursor_1229_probe_dtest.cpp against screens/cursor-1229-probe.dil.
//! What `Tree::cursor_shape()` answers after a hover is what a desktop host shows. Before,
//! only a MouseArea or a HoverHandler that wrote cursorShape named one, so the pointer
//! stayed an arrow over every field and every link.
//!
//!     cargo test -p rdil-test-controls --test cursor_test

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::cursor_1229_probe::Cursor1229;

type S = Screen<Cursor1229>;

// Dil.CursorShape's numbers.
const ARROW: i32 = 0;
const I_BEAM: i32 = 4;
const HAND: i32 = 13;
const FORBIDDEN: i32 = 14;

fn screen() -> S {
    rdil_test_controls::mob_font();
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 300.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn shape_at(s: &mut S, x: f32, y: f32) -> i32 {
    s.hover(x, y);
    s.frames(1);
    s.cx().tree.cursor_shape()
}

rdil_test!(Cursor, a_field_shows_the_i_beam, {
    let mut s = screen();
    expect_compare!(shape_at(&mut s, 40.0, 25.0), I_BEAM); // 0: the arrow
    expect_compare!(shape_at(&mut s, 40.0, 270.0), I_BEAM); // a TextEdit too
    expect_compare!(shape_at(&mut s, 5.0, 5.0), ARROW);
});

rdil_test!(Cursor, read_only_text_follows_select_by_mouse, {
    let mut s = screen();
    expect_compare!(shape_at(&mut s, 40.0, 65.0), ARROW); // neither edited nor selected
    expect_compare!(shape_at(&mut s, 40.0, 105.0), I_BEAM); // selected by a mouse
});

rdil_test!(Cursor, a_link_that_answers_shows_the_hand, {
    let mut s = screen();
    expect_compare!(shape_at(&mut s, 30.0, 145.0), HAND); // 0
    expect_compare!(shape_at(&mut s, 380.0, 145.0), ARROW); // the same Text, past its words
    // No onLinkActivated: a click does nothing there, and the pointer says so.
    expect_compare!(shape_at(&mut s, 30.0, 185.0), ARROW);
});

rdil_test!(Cursor, an_area_above_names_its_own, {
    let mut s = screen();
    expect_compare!(shape_at(&mut s, 40.0, 225.0), FORBIDDEN);
    expect_compare!(shape_at(&mut s, 300.0, 225.0), I_BEAM); // the field, right of the area
});

rdil_test!(Cursor, leaving_the_window_is_the_arrow, {
    let mut s = screen();
    expect_compare!(shape_at(&mut s, 40.0, 25.0), I_BEAM);
    let now = s.now();
    s.cx().tree.leave(now);
    s.frames(2);
    expect_compare!(s.cx().tree.cursor_shape(), ARROW);
});

rdil_test_main!();
