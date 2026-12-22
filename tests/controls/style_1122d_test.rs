//! Controls review 30 (2026-11-22) #2 (Fluent) and #3 (Cupertino): a row's start-side art
//! on the right-hand end when the row is mirrored -- DIL's
//! tests/regress/controls-1122d/style_1122d_dtest.cpp against screens/style-1122d-probe.dil.
//! Each case runs in its style (`--features fluent` / `cupertino`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::rdil_test_main;
#[allow(unused_imports)]
use rdil_test::{compare_near, rdil_test};
use rdil_test_controls::style::style_1122d_probe::Style1122dProbe;
use rdil_ui::item::Kind;
use rdil_ui::{ItemId, Rect, Tree};

type S = Screen<Style1122dProbe>;

#[allow(dead_code)]
fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 200.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    s
}

/// The first visible Rectangle under `it` that `pick` takes, depth first.
fn find(t: &Tree, it: ItemId, pick: &dyn Fn(Rect) -> bool) -> Option<ItemId> {
    for &k in t.get(it)?.kids() {
        let n = t.get(k)?;
        if n.visible && matches!(n.kind, Kind::Rectangle(_)) && pick(t.frame(k)) {
            return Some(k);
        }
        if let Some(f) = find(t, k, pick) {
            return Some(f);
        }
    }
    None
}

/// x of what `pick` finds in row `i` (the root's i-th child), from the row's left edge.
#[allow(dead_code)]
fn at_of(s: &mut S, i: usize, pick: &dyn Fn(Rect) -> bool) -> f32 {
    let root = s.root();
    let t = &s.cx().tree;
    let Some(r) = t.get(root).and_then(|n| n.kids().get(i).copied()) else { return -1000.0 };
    find(t, r, pick).map_or(-1000.0, |f| t.frame(f).x - t.frame(r).x)
}

// The accent pill, 3 dp wide, at the start of the inset patch (4 dp in): x 4 left to right,
// 200 - 4 - 3 = 193 right to left.
#[cfg(feature = "fluent")]
rdil_test!(R30Fluent, the_selected_pill_is_at_the_rows_start, {
    let mut s = screen();
    let pill = |r: Rect| r.w > 2.5 && r.w < 3.5;
    let (ltr, rtl) = (at_of(&mut s, 0, &pill), at_of(&mut s, 1, &pill));
    println!("  pill x: ltr {ltr:.1}, rtl {rtl:.1}");
    compare_near!(ltr, 4.0, 0.01);
    compare_near!(rtl, 193.0, 0.01);
});

// The hairline, half a dp tall: 16 dp in from the leading edge. iOS draws it
// (Theme.rowSeparators; macOS' lists draw none), so the screen is iOS's.
#[cfg(feature = "cupertino")]
rdil_test!(R30Cupertino, the_separator_is_inset_from_the_leading_edge, {
    let mut s: S = Screen::with_setup(ScreenOptions { width: 400.0, height: 200.0, scale: 1.0, ..Default::default() }, |cx| {
        rdil_ui::screen::platform::set_os_override(cx, Some("ios"));
    });
    s.frames(3);
    let line = |r: Rect| r.h > 0.25 && r.h < 0.75;
    let (ltr, rtl) = (at_of(&mut s, 0, &line), at_of(&mut s, 1, &line));
    println!("  hairline x: ltr {ltr:.1}, rtl {rtl:.1}");
    compare_near!(ltr, 16.0, 0.01);
    compare_near!(rtl, 0.0, 0.01);
});

rdil_test_main!();
