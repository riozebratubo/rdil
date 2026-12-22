//! self.me() (D77): a callback started in a native body writes its component in the next
//! frame, through the component's own native view -- the root screen (which the host owns,
//! not the store) and a component it holds; bindings over what it wrote follow in that
//! frame; a closure for a component that is gone is dropped.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-me-later/me_later

use rdil_test::screen::Screen;
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_me_later::app::run_parked;
use rdil_test_me_later::me_later::MeLater;
use rdil_ui::generated::NoUp;

rdil_test!(MeLaterSuite, root_written_later, {
    let mut s: Screen<MeLater> = Screen::new();
    s.frame();
    s.call_with(|k, cx, c| {
        let _ = k.fn_start(cx, c, &mut NoUp, 7);
    });
    // nothing yet: the callback has not run
    expect_compare!(s.parts().0.got(), 0);
    expect_compare!(run_parked(s.cx()), 1);
    // queued, not yet taken
    expect_compare!(rdil_ui::me::pending(s.cx()), 1);
    s.frame();
    expect_compare!(rdil_ui::me::pending(s.cx()), 0);
    expect_compare!(s.parts().0.got(), 7);
    expect_compare!(s.parts().0.said(), "got 7");
    expect_compare!(s.parts().0.twice(), 14);
});

rdil_test!(MeLaterSuite, held_component_written_later, {
    let mut s: Screen<MeLater> = Screen::new();
    s.frame();
    for _ in 0..3 {
        s.call_with(|k, cx, c| {
            let _ = k.fn_poke_kid(cx, c, &mut NoUp);
        });
    }
    expect_compare!(run_parked(s.cx()), 3);
    s.frame();
    // the holder polls a held component's properties: the frame the drain asked for
    expect_compare!(s.at_rest(), false);
    s.frame();
    expect_compare!(rdil_ui::me::pending(s.cx()), 0);
    expect_compare!(s.parts().0.kid_hits(), 3);
});

rdil_test!(MeLaterSuite, wants_a_frame, {
    let mut s: Screen<MeLater> = Screen::new();
    s.frame();
    s.settle(50);
    s.call_with(|k, cx, c| {
        let _ = k.fn_start(cx, c, &mut NoUp, 3);
    });
    run_parked(s.cx());
    // the queue asked for a frame: the screen is not at rest until it ran
    expect_compare!(s.at_rest(), false);
    s.frame();
    expect_compare!(s.parts().0.got(), 3);
});

rdil_test!(MeLaterSuite, stale_dropped, {
    let mut s: Screen<MeLater> = Screen::new();
    s.frame();
    // a closure for a component that is not there (an item nobody runs)
    let nobody = s.cx().tree.create(rdil_ui::item::Kind::Item(Default::default()));
    rdil_ui::me::push(s.cx(), nobody, Box::new(()));
    for _ in 0..(rdil_ui::me::STALE_FRAMES + 2) {
        s.frame();
    }
    // the next take drops it
    s.call_with(|k, cx, c| {
        let _ = k.fn_start(cx, c, &mut NoUp, 1);
    });
    run_parked(s.cx());
    s.frame();
    expect_compare!(rdil_ui::me::pending(s.cx()), 0);
});

rdil_test_main!();
