//! Controls review 33 (2026-11-23), finding 8: the mobile controls keep clear of the
//! system's bars in an edge-to-edge window (DIL's tests/regress/controls-1123/win33_dtest.cpp),
//! against screens/win33-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::win33_probe::Win33Probe;
use rdil_ui::generated::NoUp;
use rdil_ui::Rect;

type S = Screen<Win33Probe>;

fn rs(r: Rect) -> String {
    format!("({:.1}, {:.1}, {:.1} x {:.1})", r.x, r.y, r.w, r.h)
}

rdil_test!(Review33Win, bars_and_sheet_keep_clear, {
    rdil_test_controls::mob_font();
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 800.0, scale: 1.0, ..Default::default() });
    rdil_ui::screen::platform::set_edge_to_edge(s.cx(), true);
    rdil_ui::screen::set_insets(s.cx(), 0.0, 24.0, 0.0, 48.0);
    s.settle(2000);
    compare!(s.nav_safe() as f32, 48.0);
    compare!(s.bar_safe() as f32, 24.0);
    // The navigation bar's items stand above the 48 dp navigation bar.
    let item = s.rect("#navA");
    println!("nav item {}", rs(item));
    verify!(item.y + item.h <= 800.0 - 48.0 + 0.5);
    // The bar reaches the screen's foot (its colour under the system's bar).
    let nav = s.rect("#nav");
    verify!(nav.y + nav.h >= 800.0 - 0.5);
    // The top bar's own content starts under the 24 dp status bar.
    let bar = s.rect("#topBar");
    println!("top bar {}", rs(bar));
    verify!(bar.y <= 0.5);
    verify!((bar.h - s.bar_h() as f32).abs() < 0.5);
    let row = s.rect("#topBar/topRow");
    println!("top row {}", rs(row));
    verify!(row.y >= 24.0 - 0.5);
    // The sheet's peek stands 96 dp over the navigation bar; its room starts under the
    // status bar.
    s.call_with(|k, cx, c| k.fn_open_sheet(cx, c, &mut NoUp));
    s.advance(500);
    println!("sheet peek {:.1} max {:.1}", s.sheet_h(), s.sheet_max());
    compare!(s.sheet_h() as f32, 96.0 + 48.0);
    verify!(s.sheet_max() <= 800.0 - 24.0 + 0.5);
    s.call_with(|k, cx, c| k.fn_sheet_full(cx, c, &mut NoUp));
    s.advance(500);
    // Its content's foot is above the navigation bar.
    let fill = s.rect("#sheet/contentHolder");
    println!("sheet content {}", rs(fill));
    verify!(fill.y + fill.h <= 800.0 - 48.0 + 0.5);
    verify!(fill.y >= 24.0);
});

rdil_test_main!();
