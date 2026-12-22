//! Signal spies, `#a/b` ids through instances, types and what is built on them, `:nth`
//! (DIL's dil/test/proof/g1/g1_screen_test.cpp), against counter.dil.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/g1_screen

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_proof::counter::Counter;
use rdil_test_proof::install_font;
use rdil_ui::reflect::Value;

rdil_test!(G1Screen, a_spy_hears_the_screens_signal_with_its_arguments, {
    install_font();
    let mut s: Screen<Counter> = Screen::new();
    s.settle(2000);
    let spy = s.spy("bumped");
    verify!(spy.valid());
    compare!(spy.count(), 0);

    s.tap("#inc");
    compare!(s.count(), 1);
    compare!(spy.count(), 1);
    compare!(spy.value(0, 0), Some(Value::Int(1)));
    compare!(spy.value(0, 1), Some(Value::String("inc".to_string())));

    s.tap("#inc");
    compare!(spy.count(), 2);
    compare!(spy.take_first().len(), 2);
    compare!(spy.count(), 1);
    spy.clear();
    verify!(spy.is_empty());
});

rdil_test!(G1Screen, a_spy_on_an_instance_hears_only_that_instance, {
    install_font();
    let mut s: Screen<Counter> = Screen::new();
    s.settle(2000);
    let on_inc = s.spy_on("#inc", "pressed");
    let on_tall = s.spy_on("#tall", "pressed");
    verify!(on_inc.valid() && on_tall.valid());

    s.tap("#tall");
    compare!((on_inc.count(), on_tall.count()), (0, 1));
    compare!(s.count(), 0); // nothing handles the tall one's signal
    s.tap("#inc");
    compare!((on_inc.count(), on_tall.count()), (1, 1));
    compare!(s.count(), 1);
});

rdil_test!(G1Screen, ids_go_through_instances, {
    install_font();
    let mut s: Screen<Counter> = Screen::new();
    s.settle(2000);
    let caption = s.find("#inc/caption");
    verify!(caption.valid());
    compare!(caption.text_in(&mut s), "Inc".to_string());
    compare!(s.text("#tall/caption"), "Tall".to_string());
    verify!(!s.find("#inc/nothing").valid());
    verify!(!s.find("#nothing/caption").valid());
});

rdil_test!(G1Screen, a_type_matches_what_is_built_on_it, {
    install_font();
    let mut s: Screen<Counter> = Screen::new();
    s.settle(2000);
    // Tile, and TallTile, which is one
    compare!(s.find_all("Tile").len(), 2);
    compare!(s.find_all("TallTile").len(), 1);
    compare!(s.find("TallTile").item(), s.find("#tall").item());
    // a component's declared property, in a predicate
    compare!(s.find("Tile{text='Tall'}").item(), s.find("#tall").item());
    compare!(s.find_all("Tile{text='Inc'}").len(), 1);
    // the three labels of the column, and the captions inside the tiles
    compare!(s.find_all("Column > Text").len(), 3);
    compare!(s.find_all("Text").len(), 5);
    compare!(s.text("Column > Text:nth(1)"), "second".to_string());
    verify!(!s.find("Column > Text:nth(3)").valid());
    compare!(s.find_all("Counter Tile > Text").len(), 2);
});

rdil_test_main!();
