//! rdil_test::Screen and its selector engine, against harness-selftest.dil (DIL's
//! dil/test/proof/harness_selftest_test.cpp).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/harness_selftest

use rdil_test::screen::Screen;
use rdil_test::{compare, compare_ge, compare_gt, rdil_test, rdil_test_main, verify};
use rdil_test_proof::harness_selftest::HarnessSelftest;
use rdil_test_proof::install_font;

rdil_test!(HarnessSelftest, id_type_text_selectors, {
    install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    s.settle(2000);

    let by_id = s.find("#incButton");
    verify!(by_id.valid());
    verify!(by_id.enabled(&s.cx().tree));
    compare_gt!(by_id.rect_in(&mut s).w, 0.0);

    let by_type = s.find("Rectangle");
    verify!(by_type.valid());
    compare!(by_type.item(), by_id.item());

    let by_text = s.find("text:'taps: 0'");
    verify!(by_text.valid());
    compare!(by_text.text_in(&mut s), "taps: 0".to_string());

    let nothing = s.find("text:'no such text'");
    verify!(!nothing.valid());

    compare!(s.find_all("Rectangle").len(), 1);
    // the root, the button and the label
    compare!(s.find_all("*").len(), 3);
    compare!(s.find_all("HarnessSelftest > Text").len(), 1);
    compare!(s.find_all("VerticalLayout Text{text='taps: 0'}").len(), 1);
    compare!(s.find_all("Rectangle{color=#3a7bd5}").len(), 1);
    compare!(s.find_all("*:nth(2)").len(), 1);
});

rdil_test!(HarnessSelftest, tap_by_selector_and_by_found, {
    install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    s.settle(2000);

    s.tap("#incButton");
    compare!(s.taps(), 1);
    compare!(s.text("#label"), "taps: 1".to_string());

    let btn = s.find("#incButton");
    s.tap_found(&btn);
    compare!(s.taps(), 2);
});

rdil_test!(HarnessSelftest, advance_moves_the_virtual_clock, {
    install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    let before = s.now();
    s.advance(100);
    compare_ge!(s.now() - before, 0.1 - 1e-6);
});

// A property written from Rust between frames asks for no frame of its own: settle() must
// still run one, or every binding reading it stays stale.
rdil_test!(HarnessSelftest, settle_after_a_write_recomputes, {
    install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    s.settle(2000);
    s.call_with(|k, cx, c| k.set_taps(cx, c, 5));
    verify!(s.settle(2000));
    compare!(s.text("#label"), "taps: 5".to_string());
});

rdil_test!(HarnessSelftest, properties_by_name, {
    install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    s.settle(2000);
    // a component's declared property, an element's own field (a length, in dp), one
    // every element has
    compare!(s.prop("HarnessSelftest", "taps"), "0".to_string());
    compare!(s.prop("#incButton", "color"), "#3a7bd5".to_string());
    compare!(s.prop("#root", "spacing"), "8".to_string());
    compare!(s.prop("#incButton", "visible"), "true".to_string());
    s.tap("#incButton");
    compare!(s.prop("HarnessSelftest", "taps"), "1".to_string());
});

rdil_test!(HarnessSelftest, a_long_press_is_not_a_tap_and_a_drag_away_is_not_either, {
    install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    s.settle(2000);
    // onClicked's handler clicks after a hold, as MouseArea does, unless onPressAndHold
    // took it
    s.long_press("#incButton", 900);
    compare!(s.taps(), 1);
    // dragged past the threshold, it is no tap
    s.swipe("#incButton", 0.0, 200.0, 250);
    compare!(s.taps(), 1);
});

rdil_test_main!();
