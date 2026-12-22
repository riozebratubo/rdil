//! A SwipeDelegate inside an open Drawer (DIL's tests/apps-calculatortheme
//! drawer_swipe_dtest.cpp, found building samples/calculatortheme, 2026-10-06): a sideways
//! swipe on a row in the drawer moves the row and leaves the drawer out. And the
//! calculator's own screen driven at a phone's scale (app_drawer_swipe_dtest.cpp): keys by
//! their accessible names, the history Drawer's rows swiped and tapped.
//!
//! `persist` stays in memory here (no settings file is opened), shared by the cases of
//! this process, so each check reads only what its own steps did. Its tool bar's icons
//! (history.svg, tune.svg) come with the app's own Cargo metadata, not this crate's: the
//! two "no such image" lines are that, and nothing the cases look at.
//!
//!   cargo test -p rdil-test-apps-calculatortheme --test drawer_swipe_test

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, expect2, rdil_test, rdil_test_main};
use rdil_test_apps_calculatortheme::calculatortheme::CalculatorTheme;
use rdil_test_apps_calculatortheme::drawer_swipe_probe::DrawerSwipeProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::{Component, Rect};

/// A phone's; the drives below speak dp, find() answers in device px.
const SCALE: f32 = 2.8125;

fn cy(r: Rect) -> f32 {
    (r.y + r.h * 0.5) / SCALE
}

fn read<T: Component, V: Default>(s: &mut Screen<T>, f: impl FnOnce(&T) -> V) -> V {
    let mut v = V::default();
    s.between(|p, _, _| v = f(p));
    v
}

fn near(got: f32, want: f32, what: &str) {
    expect2!((got - want).abs() <= 0.01, format!("{what} (got {got}, want {want})"));
}

fn probe() -> Screen<DrawerSwipeProbe> {
    let mut s: Screen<DrawerSwipeProbe> = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: SCALE, ..Default::default() });
    expect2!(s.settle(600), "the screen settles");
    s
}

fn open_drawer(s: &mut Screen<DrawerSwipeProbe>) {
    s.between(|p, cx, c| p.fn_dr_open(cx, c, &mut NoUp));
    expect2!(s.settle(600), "the drawer settles");
}

// the control: a row on the screen, swiped left, opens
rdil_test!(DrawerSwipe, row_outside_a_drawer_swipes, {
    let mut s = probe();
    let r = s.rect("#outside");
    s.swipe_at(250.0, cy(r), -180.0, 0.0, 400);
    expect2!(s.settle(600), "the swipe settles");
    near(read(&mut s, |p| p.outside_pos()) as f32, -1.0, "the row outside opened");
});

// a row in the drawer's own layout, swiped left: it opens, and the drawer stays out
rdil_test!(DrawerSwipe, row_in_a_drawer_swipes, {
    let mut s = probe();
    open_drawer(&mut s);
    near(read(&mut s, |p| p.dr_pos()) as f32, 1.0, "the drawer is out");
    let r = s.rect("#inDrawer");
    s.swipe_at(250.0, cy(r), -180.0, 0.0, 400);
    expect2!(s.settle(600), "the swipe settles");
    near(read(&mut s, |p| p.in_drawer_pos()) as f32, -1.0, "the row in the drawer opened");
    near(read(&mut s, |p| p.dr_pos()) as f32, 1.0, "the drawer is still out");
});

// a row of a ListView in the drawer: the same, and a short swipe neither clicks the row
// nor shuts the drawer
rdil_test!(DrawerSwipe, list_row_in_a_drawer_swipes, {
    let mut s = probe();
    open_drawer(&mut s);
    let h = read(&mut s, |p| p.list_h());
    expect2!(h > 100.0, format!("the list has room (height {h})"));
    // the list sits right under the drawer's own row, and its rows are as tall: row 1 is
    // a row and a half below that one's bottom
    let own = s.rect("#inDrawer");
    let r = Rect { y: own.y + own.h * 2.0, ..own };
    s.swipe_at(250.0, cy(r), -60.0, 0.0, 300);
    expect2!(s.settle(600), "the short swipe settles");
    near(read(&mut s, |p| p.dr_pos()) as f32, 1.0, "a short swipe leaves the drawer out");
    compare!(read(&mut s, |p| p.row_clicks()), 0);
    s.swipe_at(250.0, cy(r), -180.0, 0.0, 400);
    expect2!(s.settle(600), "the swipe settles");
    near(read(&mut s, |p| p.dr_pos()) as f32, 1.0, "the drawer is still out");
    compare!(read(&mut s, |p| p.row_clicks()), 0);
    let pos = read(&mut s, |p| p.list_row1_pos());
    expect2!(pos < -0.99, format!("the list row opened (swipe.position {pos})"));
});

// the calculator's way in: a tap on a ToolButton opens the drawer, then the row in it is
// swiped; the tap's press must not leave anything holding the next gesture
rdil_test!(DrawerSwipe, row_swipes_after_a_tap_opened_the_drawer, {
    let mut s = probe();
    s.tap("#opener");
    expect2!(s.settle(600), "the drawer settles");
    near(read(&mut s, |p| p.dr_pos()) as f32, 1.0, "the tap opened the drawer");
    let r = s.rect("#inDrawer");
    s.swipe_at(250.0, cy(r), -180.0, 0.0, 400);
    expect2!(s.settle(600), "the swipe settles");
    near(read(&mut s, |p| p.in_drawer_pos()) as f32, -1.0, "the row in the drawer opened");
    near(read(&mut s, |p| p.dr_pos()) as f32, 1.0, "the drawer is still out");
});

// ---- samples/calculatortheme's own screen ----

type App = Screen<CalculatorTheme>;

fn app() -> App {
    let mut s: App = Screen::with(ScreenOptions { width: 400.0, height: 890.0, scale: SCALE, ..Default::default() });
    expect2!(s.settle(600), "the screen settles");
    s
}

fn keys(s: &mut App, names: &[&str]) {
    for n in names {
        s.tap(&format!("name:'{n}'"));
        s.settle(600);
    }
}

fn open_history(s: &mut App) {
    s.tap("name:'History'");
    expect2!(s.settle(600), "the drawer settles");
}

/// The first history row's centre, in dp: under the drawer's title row (where Clear is).
fn first_row_y(s: &mut App) -> f32 {
    let r = s.rect("#clearHistory");
    (r.y + r.h) / SCALE + 28.0
}

rdil_test!(CalculatorTheme, keys_evaluate_and_remember, {
    let mut s = app();
    keys(&mut s, &["AC", "6", "×", "7", "="]);
    compare!(read(&mut s, |p| p.ans().to_string()), "42".to_string());
    expect2!(read(&mut s, |p| p.just_evaluated()), "= evaluated");
    let blob = read(&mut s, |p| p.history_blob().to_string());
    expect2!(blob.starts_with("6 * 7|42") || blob.contains("|42"), format!("the history leads with 6×7 ({blob})"));
});

rdil_test!(CalculatorTheme, a_row_swiped_aside_is_deleted, {
    let mut s = app();
    keys(&mut s, &["AC", "8", "+", "1", "="]);
    let before = read(&mut s, |p| p.history_blob().to_string());
    expect2!(before.contains("|9"), format!("8+1 was remembered ({before})"));
    open_history(&mut s);
    let y = first_row_y(&mut s);
    s.swipe_at(250.0, y, -200.0, 0.0, 400); // all the way aside: deleted
    expect2!(s.settle(600), "the swipe settles");
    let after = read(&mut s, |p| p.history_blob().to_string());
    expect2!(after.len() < before.len() && !after.contains("|9"), format!("the 8+1 row is gone ({before} -> {after})"));
});

rdil_test!(CalculatorTheme, a_row_tapped_comes_back_to_the_line, {
    let mut s = app();
    keys(&mut s, &["AC", "9", "×", "9", "="]);
    keys(&mut s, &["AC"]);
    compare!(read(&mut s, |p| p.line_text().to_string()), String::new());
    open_history(&mut s);
    let y = first_row_y(&mut s);
    s.tap_at(150.0, y);
    expect2!(s.settle(600), "the restore settles");
    compare!(read(&mut s, |p| p.line_text().to_string()), "9×9".to_string());
    expect2!(!read(&mut s, |p| p.just_evaluated()), "the expression is open to edit");
});

rdil_test_main!();
