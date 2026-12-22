//! docs/ACCESSIBILITY.md, "Testing it" (DIL's tests/guide-accessibility/a11yguide_dtest.cpp):
//! the guide's steps driven headless, the accessibility tree read with `a11y::tree` as every
//! platform bridge reads it, the overlay's layers (a Dialog's) with it. DIL's four cases
//! (step3_reads_in_order and the Favourite half of step3_tap_by_name added in R18), and
//! the guide's own step3_buttons_are_clickable.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify, verify2};
use rdil_ui::a11y::{self, Node, Role};
use rdil_ui::generated::NoUp;
use rdil_ui::popup::overlay::a11y_layers;

fn tree<T: rdil_ui::Component>(s: &mut Screen<T>) -> Vec<Node> {
    let root = s.root();
    let cx = s.cx();
    let layers = a11y_layers(cx, root);
    a11y::tree(&cx.tree, root, &layers)
}

fn find<'a>(nodes: &'a [Node], name: &str) -> Option<&'a Node> {
    nodes.iter().find(|n| n.name == name)
}

fn screen<T: rdil_ui::Component>(height: f32) -> Screen<T> {
    Screen::with(ScreenOptions { width: 400.0, height, ..ScreenOptions::default() })
}

// Step 1 is drawn by hand: a screen reader finds nothing at all.
rdil_test!(A11yGuide, step1_has_no_tree, {
    let mut s: Screen<step1_bare::Step1Bare> = screen(800.0);
    s.settle(2000);
    compare!(tree(&mut s).len(), 0);
});

// "Role:name" for every node, in reading order: what a swipe would visit.
fn reading(nodes: &[Node]) -> String {
    nodes.iter().map(|n| format!("{:?}:{}", n.role, n.name)).collect::<Vec<_>>().join(" | ")
}

// Step 3: every control named, title and artist one node, the rows say where they are.
rdil_test!(A11yGuide, step3_reads_in_order, {
    let mut s: Screen<step3_grouped::Step3Grouped> = screen(800.0);
    s.settle(2000);
    let nodes = tree(&mut s);
    println!("  {}", reading(&nodes));
    compare!(nodes.first().map(|n| n.name.as_str()), Some("Blue in Green, by Miles Davis"));
    verify!(find(&nodes, "Play").is_some());
    let Some(volume) = find(&nodes, "Volume") else { return verify!(false) };
    compare!(volume.description.as_str(), "60%");
    let fav = find(&nodes, "Favourite");
    verify!(fav.is_some_and(|f| f.checkable && !f.checked));
});

// The selectors find what a screen reader would: by name.
rdil_test!(A11yGuide, step3_tap_by_name, {
    let mut s: Screen<step3_grouped::Step3Grouped> = screen(800.0);
    s.settle(2000);
    s.tap("name:'Play'");
    s.settle(2000);
    verify!(s.playing());
    verify!(find(&tree(&mut s), "Pause").is_some()); // the name follows the action

    s.tap("name:'Favourite'");
    s.settle(2000);
    verify!(s.favourite());
    verify!(find(&tree(&mut s), "Favourite").is_some_and(|f| f.checked));

    s.tap("name:'Louder'");
    s.settle(2000);
    let nodes = tree(&mut s);
    let Some(volume) = find(&nodes, "Volume") else { return verify!(false) };
    compare!(volume.description.as_str(), "70%");
});

// Every Button can be clicked by a screen reader.
rdil_test!(A11yGuide, step3_buttons_are_clickable, {
    let mut s: Screen<step3_grouped::Step3Grouped> = screen(800.0);
    s.settle(2000);
    for n in tree(&mut s) {
        if n.role == Role::Button {
            verify2!(n.clickable, n.name);
        }
    }
});

// Step 7: the controls name themselves; the app named only the icon buttons and the
// slider. A modal Dialog hides the page while it is up.
rdil_test!(A11yGuide, step7_controls_and_dialog, {
    let mut s: Screen<step7_controls::Step7Controls> = screen(900.0);
    s.settle(2000);
    let page = tree(&mut s);
    println!("  {}", reading(&page));
    verify!(find(&page, "Previous track").is_some());
    verify!(find(&page, "Play").is_some());
    verify!(find(&page, "Volume").is_some_and(|v| v.role == Role::Slider));
    verify!(find(&page, "Favourite").is_some_and(|f| f.role == Role::CheckBox && f.checkable));
    verify!(find(&page, "Sleep timer: off").is_some());
    verify!(find(&page, "So What, by Miles Davis").is_some());

    s.tap("name:'Play'");
    s.settle(2000);
    verify!(s.playing());

    s.call_with(|k, cx, c| k.fn_open_sleep(cx, c, &mut NoUp));
    s.settle(2000);
    let open = tree(&mut s);
    verify!(find(&open, "Play").is_none()); // the page is out of reach
    verify!(find(&open, "30 minutes").is_some());
    verify!(find(&open, "OK").is_some());
});

rdil_test_main!();
