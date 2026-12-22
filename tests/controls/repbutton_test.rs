//! A Button repeated by `for` gets the width of its text, as one outside a `for` does
//! (2026-10-14): DIL's tests/regress/repeat-button-1014/repbutton_dtest.cpp against
//! screens/repbutton.dil. DIL's driver reads the generated copies' private members; here
//! the Buttons are found by their text.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, compare_near, rdil_test, rdil_test_main};
use rdil_test_controls::style::repbutton::RepButton;
use rdil_ui::Rect;

type S = Screen<RepButton>;

fn screen() -> S {
    Screen::with(ScreenOptions { width: 400.0, height: 500.0, scale: 1.0, dt: 0.016, ..Default::default() })
}

/// The frames of every Button reading "newpost", in tree order: the plain one first.
fn newposts(s: &mut S) -> Vec<Rect> {
    let found = s.find_all("Button{text='newpost'}");
    let t = &s.cx().tree;
    found.iter().map(|f| f.rect(t)).collect()
}

rdil_test!(RepeatButton, fits_its_text_like_a_plain_one, {
    let mut s = screen();
    s.frames(6);
    let b = newposts(&mut s);
    compare!(b.len(), 2);
    if b.len() == 2 {
        compare_near!(b[1].w, b[0].w, 0.5);
    }
});

rdil_test!(RepeatButton, fits_its_text_when_the_list_comes_later, {
    let mut s = screen();
    s.frames(3);
    let names: Vec<String> = ["common", "users", "posts", "newpost"].iter().map(|n| n.to_string()).collect();
    s.call_with(|k, cx, c| k.set_late(cx, c, names.into()));
    s.frames(3);
    let b = newposts(&mut s);
    compare!(b.len(), 3);
    if b.len() == 3 {
        compare_near!(b[2].w, b[0].w, 0.5);
    }
});

rdil_test_main!();
