//! Controls review 28 (2026-11-22) fixes: DIL's
//! tests/regress/controls-1122b/controls_1122b_dtest.cpp against
//! screens/controls-1122b-probe.dil; the Navigator cases (#6, #7) against
//! rdil_ui::navigator (R14f). The 200k-row timing is a benchmark, not a check, and is left
//! to DIL's.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, expect_near, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1122b_probe::Controls1122bProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::ItemId;

type P = Controls1122bProbe;
type S = Screen<P>;

const SPACING: f32 = 1.5;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() });
    s.advance(300);
    s
}

/// What the probe's delegate is: 20.3 + (index % 7) * 3.1, in px.
fn h_of(i: i32) -> f32 {
    (20.3 + f64::from(i % 7) * 3.1) as f32
}

// ---- #1 SwipeView: a sideways wheel turns whole pages ----------------------------
rdil_test!(R28Swipe, sideways_wheel_turns_whole_pages, {
    let mut s = screen();
    expect_compare!(s.swipe_index(), 0);
    for (dx, wait, want) in [(vec![1.0], 800, 1), (vec![0.4, 0.4], 400, 1), (vec![0.4], 800, 2), (vec![1.0], 800, 2), (vec![-1.0], 800, 1)] {
        for d in dx {
            s.wheel(150.0, 50.0, d, 0.0);
        }
        s.advance(wait);
        expect_compare!(s.swipe_index(), want);
        expect_near!(s.swipe_pos() as f32, want as f32, 0.001);
    }
});

rdil_test!(R28Swipe, plain_wheel_on_a_horizontal_view_moves_nothing, {
    let mut s = screen();
    s.wheel(150.0, 50.0, 0.0, -1.0);
    s.wheel(150.0, 50.0, 0.0, 1.0);
    s.advance(800);
    expect_compare!(s.swipe_index(), 0);
    expect_near!(s.swipe_pos() as f32, 0.0, 0.001);
});

// ---- #3 GridView: wrapping goes to the first or the last cell -----------------
rdil_test!(R28Grid, wrap_goes_to_first_or_last_cell, {
    let mut s = screen();
    for (from, key, to) in [(8, Key_Down, 0), (7, Key_Down, 0), (6, Key_Down, 9), (2, Key_Up, 9), (1, Key_Up, 9), (9, Key_Up, 6)] {
        s.call_with(|k, cx, c| k.fn_grid_to(cx, c, &mut NoUp, from));
        s.frames(2);
        expect_compare!(s.grid_index(), from);
        s.key(key, 0, "");
        s.frames(2);
        expect_compare!(s.grid_index(), to);
    }
});

// ---- #4 ListView: the starts worked out from the trees -------------------------------

/// The live rows: contiguous, each placed where its start says, and index_at finds each.
fn check_live_rows(s: &mut S, v: ItemId, rows: i32) -> i32 {
    let t = &s.cx().tree;
    let Some(lv) = t.list_view(v) else { return 0 };
    let (mut seen, mut prev, mut prev_y) = (0, -1, 0.0f32);
    for r in 0..rows {
        let Some(it) = lv.item_at_index(r) else { continue };
        seen += 1;
        expect_near!(lv.row_size(r), h_of(r), 0.001);
        let y = t.frame(it).y;
        if prev == r - 1 && prev >= 0 {
            expect_near!(lv.row_start(r) - lv.row_start(prev), h_of(prev) + SPACING, 0.02);
            expect_near!(y - prev_y, h_of(prev) + SPACING, 0.02);
        }
        let mid = lv.row_start(r) + h_of(r) * 0.5;
        expect_compare!(t.list_index_at(v, 5.0, mid), r);
        (prev, prev_y) = (r, y);
    }
    seen
}

rdil_test!(R28List, jump_far_rows_contiguous_on_a_whole_pixel, {
    let mut s = screen();
    let Some(v) = s.find("#list").item() else {
        expect2!(false, "the list");
        return;
    };
    let rows = 3000;
    s.call_with(|k, cx, c| k.fn_list_at(cx, c, &mut NoUp, 2000));
    s.frames(4);
    let seen = check_live_rows(&mut s, v, rows);
    expect2!(seen > 5, format!("live rows seen: {seen}"));
    let t = &s.cx().tree;
    let Some(lv) = t.list_view(v) else { return };
    // The run that starts after the rows only counted starts on a whole pixel.
    let first = (1..rows).find(|&r| lv.item_at_index(r).is_some() && lv.item_at_index(r - 1).is_none());
    expect2!(first.is_some(), "a run of live rows after counted ones");
    if let Some(f) = first {
        expect_near!(lv.row_start(f), lv.row_start(f).round(), 0.001);
    }
    let start = lv.row_start(2000);
    // The row asked for is at the top.
    expect_near!(s.list_content_y() as f32, start, 0.01);
});

rdil_test!(R28List, scrolled_through_every_start_is_the_sum, {
    let mut s = screen();
    let Some(v) = s.find("#list").item() else {
        expect2!(false, "the list");
        return;
    };
    let rows = 3000;
    // Down the whole list a viewport at a time, so every row is measured.
    let mut y = 0.0f32;
    while y < 3000.0 * 32.0 {
        s.call_with(|k, cx, c| k.fn_list_y(cx, c, &mut NoUp, f64::from(y)));
        s.frames(2);
        check_live_rows(&mut s, v, rows);
        y += 250.0;
    }
    let Some(lv) = s.cx().tree.list_view(v) else { return };
    let (mut at, mut worst) = (0.0f64, 0.0f32);
    for r in 0..rows {
        worst = worst.max((lv.row_start(r) - at as f32).abs());
        at += f64::from(h_of(r)) + f64::from(SPACING);
    }
    expect2!(worst < 0.1, format!("the worst start is off by {worst}"));
    expect_near!(lv.row_start(rows), (at - f64::from(SPACING)) as f32, 0.1);
});

// ---- #5 TextMetrics: case and letter spacing -----------------------------------------
rdil_test!(R28Metrics, case_and_spacing_are_measured, {
    let s = screen();
    expect2!(s.plain_wide() > 1.0, "STRASSE measures");
    expect_near!(s.upper_wide() as f32, s.plain_wide() as f32, 0.01);
    // "straße" upper-cased is "STRASSE", a letter longer: measured as shown.
    expect2!(s.cased_wide() < s.plain_wide() - 1.0, format!("straße {} against STRASSE {}", s.cased_wide(), s.plain_wide()));
    // After every character, as Text's: seven of 2.
    expect_near!(s.spaced_wide() as f32, s.plain_wide() as f32 + 14.0, 0.05);
});

// ---- #6 a link's path is case-sensitive; #7 an int takes a plus sign ----

rdil_test!(R28Nav, link_path_is_case_sensitive, {
    use rdil_ui::navigator::strip_link;
    let pre = ["https://Example.com/App", "myapp:"];
    let rest = strip_link("HTTPS://example.COM/App/book/1", &pre);
    expect_compare!(rest, Some("book/1".to_string()));
    // another path: not this app's link (and a scheme, so not a bare path)
    expect2!(strip_link("https://example.com/app/book/1", &pre).is_none(), "another path");
    // a scheme is case-blind throughout
    expect_compare!(strip_link("MYAPP://book/2", &pre), Some("book/2".to_string()));
});

rdil_test!(R28Nav, int_takes_a_plus_sign, {
    use rdil_ui::navigator::parse;
    let mut v = 0i32;
    expect2!(parse("+5", &mut v), "+5");
    expect_compare!(v, 5);
    expect2!(parse("-7", &mut v), "-7");
    expect_compare!(v, -7);
    expect2!(!parse("+", &mut v), "+");
    expect2!(!parse("++5", &mut v), "++5");
    expect2!(!parse("+-5", &mut v), "+-5");
    expect2!(parse("+2147483647", &mut v), "max");
    expect_compare!(v, 2147483647);
});

rdil_test_main!();
