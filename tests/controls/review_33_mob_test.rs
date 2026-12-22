//! Controls review 33 (2026-11-23): BottomSheet, LargeTopAppBar, AutocompleteField and
//! PullToRefresh fixes (DIL's tests/regress/controls-1123/mob33_dtest.cpp), against
//! screens/mob33-probe.dil. (DIL's autocomplete case also writes a picture to look at, its
//! result not checked: left out.)

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::mob33_probe::Mob33Probe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Mob33Probe;
type S = Screen<P>;

fn screen() -> S {
    rdil_test_controls::mob_font();
    let mut s: S = Screen::with(ScreenOptions { width: 1200.0, height: 800.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    s
}

fn drag(s: &mut S, x: f32, y0: f32, y1: f32) {
    s.press(0, x, y0);
    let steps = 20;
    for i in 1..=steps {
        s.advance(16);
        s.pointer_move(0, x, y0 + (y1 - y0) * i as f32 / steps as f32);
    }
    s.advance(300);
    s.release(0, x, y1);
    s.frames(3);
}

/// DIL's `call`: the function, then two frames.
fn call(s: &mut S, f: impl FnOnce(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    s.frames(2);
}

// Finding 3: the app scrolling the list moves neither the bar nor the list's landing place.
rdil_test!(Review33Mob, bar_leaves_app_scrolls_alone, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_list1_to(cx, c, up, 20));
    s.frames(3);
    println!("bar1 offset {:.1} list1 {:.1}", s.bar1_off(), s.list1_y());
    compare!(s.bar1_off() as f32, 0.0);
    compare!(s.list1_y() as f32, 960.0);
});

// Finding 9: a list that stops at its bounds still grows the bar back.
rdil_test!(Review33Mob, stop_at_bounds_list_grows_bar_back, {
    let mut s = screen();
    drag(&mut s, 450.0, 700.0, 300.0);
    s.advance(600);
    println!("after up: bar2 {:.1} / {:.1} list2 {:.1}", s.bar2_off(), s.bar2_range(), s.list2_y());
    verify!((s.bar2_off() - s.bar2_range()).abs() < 1.0);
    drag(&mut s, 450.0, 300.0, 750.0);
    s.advance(600);
    println!("after down: bar2 {:.1} list2 {:.1}", s.bar2_off(), s.list2_y());
    verify!(s.bar2_off() < 1.0);
    compare!(s.list2_y() as f32, 0.0);
});

// Finding 11: an enterAlways bar stays away while its list springs back from past its end.
rdil_test!(Review33Mob, enter_always_stays_away_at_the_end, {
    let mut s = screen();
    for _ in 0..4 {
        drag(&mut s, 750.0, 700.0, 150.0);
        s.advance(800);
    }
    println!("at the end: bar3 {:.1} / {:.1} list3 {:.1}", s.bar3_off(), s.bar3_range(), s.list3_y());
    verify!((s.bar3_off() - s.bar3_range()).abs() < 1.0);
    // Pulled past the end and let go: it springs back; the bar stays away.
    drag(&mut s, 750.0, 600.0, 300.0);
    s.advance(1500);
    println!("after the spring: bar3 {:.1} list3 {:.1}", s.bar3_off(), s.list3_y());
    verify!((s.bar3_off() - s.bar3_range()).abs() < 1.0);
});

// Finding 1: close() from code shuts a sheet that is not dismissible.
rdil_test!(Review33Mob, close_shuts_a_non_dismissible_sheet, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_a(cx, c, up));
    s.advance(500);
    verify!(s.a_h() > 100.0);
    call(&mut s, |k, cx, c, up| k.fn_close_a(cx, c, up));
    s.advance(500);
    compare!(s.a_h() as f32, 0.0);
    compare!(s.a_detent(), -1);
});

// Finding 3: the app scrolling a sheet's list leaves the sheet where it is.
rdil_test!(Review33Mob, sheet_leaves_app_scrolls_alone, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_a(cx, c, up));
    s.advance(500);
    let half = s.a_h() as f32;
    call(&mut s, |k, cx, c, up| k.fn_list_a_to(cx, c, up, 30));
    s.advance(300);
    println!("sheet {:.1} (half {half:.1}) list {:.1}", s.a_h(), s.a_list_y());
    compare!(s.a_h() as f32, half);
    compare!(s.a_list_y() as f32, 1440.0);
});

// Finding 9: a sheet's list that stops at its bounds lowers the sheet.
rdil_test!(Review33Mob, stop_at_bounds_list_lowers_sheet, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_b_full(cx, c, up));
    s.advance(600);
    let full = s.b_h();
    drag(&mut s, 600.0, 300.0, 650.0);
    s.advance(600);
    println!("sheet B {full:.1} -> {:.1}, list {:.1}", s.b_h(), s.b_list_y());
    verify!(s.b_h() < full - 50.0);
    compare!(s.b_list_y() as f32, 0.0);
});

// Finding 16: a list that comes while the sheet is up is found; one that goes is let go of.
rdil_test!(Review33Mob, sheet_list_comes_and_goes, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_c(cx, c, up));
    s.advance(500);
    verify!(!s.c_has_list());
    call(&mut s, |k, cx, c, up| k.fn_sheet_list(cx, c, up, true));
    s.advance(600);
    verify!(s.c_has_list());
    call(&mut s, |k, cx, c, up| k.fn_sheet_list(cx, c, up, false));
    s.advance(100);
    verify!(!s.c_has_list());
    call(&mut s, |k, cx, c, up| k.fn_sheet_list(cx, c, up, true));
    s.advance(600);
    verify!(s.c_has_list());
    // The new list hands its drag over: up raises the sheet.
    let half = s.c_h();
    drag(&mut s, 600.0, 700.0, 300.0);
    s.advance(600);
    verify!(s.c_h() > half + 100.0);
});

// Finding 14: thousands of matches, a handful of rows made; narrowing looks among the last
// matches and finds the same as a full pass.
rdil_test!(Review33Mob, autocomplete_rows_virtual, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_ac(cx, c, up));
    s.type_text("1");
    // One letter: the list opens at once (it waited for a second one).
    s.frames(3);
    let (want1, want12) = (0..5000).map(|i| format!("city {i}")).fold((0, 0), |(a, b), t| (a + i32::from(t.contains('1')), b + i32::from(t.contains("12"))));
    compare!(s.ac_count(), want1);
    verify!(s.ac_open());
    let rows = s.find_all("ItemDelegate").len();
    println!("matches {}, delegates made {rows}", s.ac_count());
    verify!(rows < 40);
    // Narrowed: looked for among the last matches, the same as a full pass.
    s.type_text("2");
    s.frames(3);
    compare!(s.ac_count(), want12);
    // "City" lowered once: an upper-case search finds the same.
    s.key(Key_A, ControlModifier, "");
    s.type_text("CITY 49");
    s.frames(3);
    compare!(s.ac_count(), 111); // 49, 490..499, 4900..4999
    // The rows are live: Down lights the first, a tap on the second takes it.
    s.key(Key_Down, 0, "");
    s.frames(2);
    compare!(s.ac_lit(), 0);
    let f = s.rect("#ac");
    // The popup: 4 dp under the field, its padding, then rows of rowHeight.
    s.tap_at(f.x + 60.0, f.y + f.h + 4.0 + s.ac_pad() as f32 + s.ac_row_h() as f32 * 1.5);
    s.frames(3);
    println!("tapped row: '{}'", s.ac_text());
    compare!(s.ac_text(), "City 490");
    verify!(!s.ac_open());
});

// Finding 13: Up with no list goes on to what is around.
rdil_test!(Review33Mob, autocomplete_up_passes_on_when_shut, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_ac(cx, c, up));
    s.key(Key_Up, 0, "");
    s.frames(2);
    compare!(s.ups(), 1);
});

// Finding 16: a PullToRefresh finds a list that comes later.
rdil_test!(Review33Mob, pull_finds_a_later_list, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_pull_list(cx, c, up, true));
    s.advance(600);
    drag(&mut s, 1050.0, 150.0, 450.0);
    s.advance(800);
    compare!(s.refreshes(), 1);
});

rdil_test_main!();
