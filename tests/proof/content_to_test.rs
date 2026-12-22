//! contentY moved by an animation, a Behavior and an alias, against content_to.dil.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/content_to

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main};
use rdil_test_proof::content_to::ContentToProbe;

rdil_test!(ContentTo, what_moves_it, {
    let mut s: Screen<ContentToProbe> = Screen::with(ScreenOptions { width: 300.0, height: 800.0, scale: 1.0, ..Default::default() });
    s.settle(2000);
    let at = |s: &mut Screen<ContentToProbe>, what: &str| {
        let it = s.find(what).item();
        let y = it.and_then(|i| s.cx().tree.flickable(i)).map_or(-1.0, |f| f.content_y());
        let y: f32 = y;
        y.round()
    };
    compare!(at(&mut s, "#byAnim"), 0.0);
    s.tap_at(250.0, 20.0);
    s.settle(2000);
    compare!(at(&mut s, "#byAnim"), 300.0);
    s.tap_at(250.0, 130.0);
    s.settle(2000);
    compare!(at(&mut s, "#byBehavior"), 250.0);
    s.tap_at(250.0, 240.0);
    s.settle(2000);
    compare!(at(&mut s, "#byAlias"), 120.0);
});

rdil_test_main!();
