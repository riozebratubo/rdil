//! PathView: DIL's tests/runtime-models-views/pathview_1112_probe_dtest.cpp, and a finger
//! and the model on one (pathview-runtime-test.cpp's checks).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::pathview_1112_probe::{PathView1112Apply, PathView1112Few, PathView1112Position};
use rdil_test_runtime_models_views::pathview_drag::PathViewDrag;
use rdil_ui::generated::NoUp;

fn screen<T: rdil_ui::generated::Component>(height: f32) -> Screen<T> {
    let mut s: Screen<T> = Screen::with(ScreenOptions { width: 400.0, height, scale: 1.0, ..Default::default() });
    s.settle(200);
    s.advance(100);
    s
}

macro_rules! call {
    ($s:expr, $f:ident $(, $a:expr)*) => {
        $s.call_with(|k, cx, c| {
            k.$f(cx, c, &mut NoUp $(, $a)*);
        })
    };
}

macro_rules! at {
    ($s:expr, $x:expr) => {{
        let mut row = -2;
        $s.call_with(|k, cx, c| row = k.fn_at(cx, c, &mut NoUp, $x));
        row
    }};
}

fn near(got: String, want: f32, what: &str) {
    let got: f32 = got.parse().expect("a number");
    expect2!((got - want).abs() <= 0.01, &format!("{what}: got {got}, want {want}"));
}

rdil_test!(PathView1112, apply_range_brings_the_current_row_into_the_range, {
    let mut s: Screen<PathView1112Apply> = screen(100.0);
    expect_compare!(at!(s, 200), 0);
    call!(s, fn_next);
    s.advance(400);
    expect_compare!(s.prop("#root", "current"), "1");
    near(s.prop("#root", "offset"), 7.0, "offset");
    expect_compare!(at!(s, 200), 1);
    call!(s, fn_pick, 6);
    s.advance(400);
    expect_compare!(s.prop("#root", "current"), "6");
    expect_compare!(at!(s, 200), 6);
});

rdil_test!(PathView1112, the_current_row_is_brought_onto_the_path, {
    let mut s: Screen<PathView1112Few> = screen(100.0);
    expect_compare!(at!(s, 105), 1);
    call!(s, fn_pick, 2);
    s.advance(100);
    near(s.prop("#root", "offset"), 0.0, "on the path already");
    call!(s, fn_pick, 7);
    s.advance(100);
    expect_compare!(s.prop("#root", "current"), "7");
    near(s.prop("#root", "offset"), 7.0, "brought on");
    expect_compare!(at!(s, 305), 6);
});

rdil_test!(PathView1112, snap_position_is_the_range_start, {
    let mut s: Screen<PathView1112Position> = screen(100.0);
    call!(s, fn_snap, 2);
    s.advance(100);
    near(s.prop("#root", "offset"), 4.0, "snap");
    expect_compare!(s.prop("#root", "current"), "2");
    call!(s, fn_begin, 2);
    s.advance(100);
    near(s.prop("#root", "offset"), 1.0, "begin");
    call!(s, fn_put, 0.5);
    s.advance(100);
    call!(s, fn_contain, 0);
    s.advance(100);
    near(s.prop("#root", "offset"), 0.5, "every row on the path");
    call!(s, fn_fewer);
    s.advance(100);
    call!(s, fn_put, 0.5);
    call!(s, fn_contain, 0);
    s.advance(100);
    near(s.prop("#root", "offset"), 0.5, "a row that shows");
    call!(s, fn_put, 2.0);
    call!(s, fn_contain, 0);
    s.advance(100);
    near(s.prop("#root", "offset"), 1.0, "the last place shown");
});

/// Along y = 100 from x0 to x1 in `steps` frames, then up.
fn drag(s: &mut Screen<PathViewDrag>, x0: f32, x1: f32, steps: u32) {
    s.press(1, x0, 100.0);
    s.frame();
    for i in 1..=steps {
        s.pointer_move(1, x0 + (x1 - x0) * i as f32 / steps as f32, 100.0);
        s.frame();
    }
    s.release(1, x1, 100.0);
    s.frame();
}

fn offset(s: &mut Screen<PathViewDrag>) -> f32 {
    s.prop("#root", "offset").parse().expect("a number")
}

rdil_test!(PathViewDrag, a_finger_drags_and_flicks_onto_rows, {
    // six rows on 400 px: 66.7 a row
    let mut s: Screen<PathViewDrag> = screen(200.0);
    drag(&mut s, 200.0, 67.0, 60);
    s.advance(800);
    near(s.prop("#root", "offset"), 4.0, "two rows on");
    expect_compare!(s.prop("#root", "current"), "2");

    drag(&mut s, 100.0, 120.0, 60);
    s.advance(800);
    let o = offset(&mut s);
    expect2!((o - o.round()).abs() < 0.01, &format!("part of a row settles: {o}"));

    drag(&mut s, 300.0, 150.0, 3);
    s.advance(3000);
    let o = offset(&mut s);
    expect2!((o - o.round()).abs() < 0.01, &format!("a flick ends on a row: {o}"));
});

rdil_test!(PathViewDrag, the_current_row_stays_when_the_model_changes, {
    let mut s: Screen<PathViewDrag> = screen(200.0);
    call!(s, fn_pick, 3);
    s.advance(500);
    call!(s, fn_add_front);
    s.advance(100);
    expect_compare!(s.prop("#root", "current"), "4");
    expect_compare!(at!(s, 0), 4);
    call!(s, fn_drop_at, 6);
    s.advance(100);
    expect_compare!(s.prop("#root", "current"), "4");
    expect_compare!(at!(s, 0), 4);
    call!(s, fn_drop_at, 4);
    s.advance(100);
    expect_compare!(s.prop("#root", "current"), "4");
    expect_compare!(at!(s, 0), 4);
    call!(s, fn_drop_at, 4);
    s.advance(100);
    expect_compare!(s.prop("#root", "current"), "3");
    expect_compare!(at!(s, 0), 3);
});

rdil_test_main!();
