//! Controls review 28 (2026-11-22) #2: the Material-family StateLayer's ripple goes on
//! growing while it fades once the press ends -- DIL's
//! tests/regress/controls-1122b/ripple_1122b_dtest.cpp against
//! screens/ripple-1122b-probe.dil. Material, Material You and material2 only (the
//! others' StateLayer has no `grow`): `required-features` lists none, the suite checks.

use rdil_test::rdil_test_main;

#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
mod family {
    pub use rdil_test::screen::{Screen, ScreenOptions};
    pub use rdil_test::{expect2, expect_near, rdil_test};
    pub use rdil_test_controls::style::ripple_1122b_probe::Ripple1122bProbe;
    pub use rdil_ui::generated::NoUp;
    pub use rdil_ui::item::Kind;
    pub use rdil_ui::ItemId;

    pub type P = Ripple1122bProbe;
    pub type S = Screen<P>;
}
#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
use family::*;

#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
/// The square layer's wave: its widest Rectangle (out past the farthest corner) -- in the
/// layer or in the Ripple it holds (common/ripple.dil, from 2026-12-25e).
fn wave_of(s: &mut S) -> Option<ItemId> {
    let sq = s.find("#sq").item()?;
    let t = &s.cx().tree;
    let mut all = Vec::new();
    let mut at = vec![(sq, 0)];
    while let Some((id, depth)) = at.pop() {
        let Some(n) = t.get(id) else { continue };
        for &k in n.kids() {
            all.push(k);
            if depth < 4 {
                at.push((k, depth + 1));
            }
        }
    }
    all.into_iter().filter(|&k| matches!(t.get(k).map(|n| &n.kind), Some(Kind::Rectangle(_)))).max_by(|&a, &b| t.frame(a).w.total_cmp(&t.frame(b).w))
}

#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
fn press(s: &mut S, on: bool) {
    s.call_with(|k, cx, c| k.fn_press(cx, c, &mut NoUp, on));
}

#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
/// The wave's (width, scale, opacity).
fn wave(s: &mut S, w: ItemId) -> (f32, f32, f32) {
    let t = &s.cx().tree;
    t.get(w).map_or((0.0, 0.0, 0.0), |n| (t.frame(w).w, n.scale, n.opacity))
}

#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
rdil_test!(R28Ripple, a_quick_tap_grows_on_while_it_fades, {
    let mut s: S = Screen::with(ScreenOptions { width: 300.0, height: 200.0, scale: 1.0, ..Default::default() });
    s.advance(100);
    let Some(w) = wave_of(&mut s) else {
        expect2!(false, "the square layer has a wave");
        return;
    };
    expect2!(wave(&mut s, w).0 > 100.5, "the wave is wider than its layer");
    press(&mut s, true);
    s.advance(80);
    let (_, scale_at_lift, op) = wave(&mut s, w);
    let grow_at_lift = s.rd_grow() as f32;
    expect2!(scale_at_lift > 0.2 && scale_at_lift < 0.95, format!("80 ms in, the wave is part grown: {scale_at_lift}"));
    expect2!(op > 0.0, "and shows");
    expect2!(s.rd_fade() > 0.0, "the rounded layer fades in");
    press(&mut s, false);
    s.advance(60);
    // Still going out, not back.
    expect2!(wave(&mut s, w).1 > scale_at_lift, format!("the wave grows on after the lift: {} from {scale_at_lift}", wave(&mut s, w).1));
    expect2!(s.rd_grow() as f32 > grow_at_lift, "the rounded box grows on too");
    s.advance(600);
    let (_, sc, op) = wave(&mut s, w);
    expect_near!(sc, 1.0, 0.01);
    expect_near!(op, 0.0, 0.01);
    expect_near!(s.rd_grow() as f32, 1.0, 0.01);
    expect_near!(s.rd_fade() as f32, 0.0, 0.01);
    // The next press starts from nothing again (the first frame after an idle spell takes
    // a long step, so the bound is loose).
    press(&mut s, true);
    s.advance(16);
    expect2!(wave(&mut s, w).1 < 0.9, format!("a new press starts small: {}", wave(&mut s, w).1));
    expect2!((s.rd_grow() as f32) < 0.9, "and so does the rounded box");
    press(&mut s, false);
    s.advance(600);
});

rdil_test_main!();
