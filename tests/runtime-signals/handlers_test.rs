//! Several handlers of one event, a base's and its derived's (handlers_probe.dil): the order
//! they run in, and what a `return` in one of them does to the rest. DIL's
//! tests/runtime-signals/handlers_test.cpp.

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main};
use rdil_test_runtime_signals::handlers_probe::{HandlersProbe, TRAIL};
use rdil_ui::generated::NoUp;

type S = Screen<HandlersProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(Default::default());
    s.frame();
    said();
    s
}

fn said() -> String {
    TRAIL.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

fn pick(s: &mut S, which: i32, why: &str) {
    let why = why.to_string();
    s.call_with(move |p, cx, c| p.fn_pick(cx, c, &mut NoUp, which, why));
}

rdil_test!(Handlers, each_runs_after_one_that_returned, {
    let mut s = screen();
    pick(&mut s, 2, "x");
    compare!(said(), "first2x second2x second-end third2x last2x ".to_string());
    pick(&mut s, 1, "y");
    compare!(said(), "first-left second1y third1y last1y ".to_string());
});

rdil_test!(Handlers, keys_share_accepted, {
    let mut s = screen();
    s.key(rdil_ui::keys::Key_0, 0, "");
    s.frame();
    compare!(said(), "key-first key-first-end key-third ".to_string());
    s.key(rdil_ui::keys::Key_A, 0, "");
    s.frame();
    compare!(said(), "key-first key-third-taken ".to_string());
});

rdil_test!(Handlers, the_first_to_take_back_is_the_answer, {
    let mut s = screen();
    let want = ["back-first back-second back-last ", "back-first ", "back-first back-second ", "back-first back-second back-last "];
    for (at, want) in want.iter().enumerate() {
        s.call_with(move |p, cx, c| p.set_stop_at(cx, c, at as i32));
        said();
        compare!(s.back(), at != 0);
        // (Back is a key first: the handlers of Keys hear it, and leave it)
        compare!(said(), format!("key-first key-first-end key-third {want}"));
    }
});

rdil_test!(Handlers, destruction_runs_the_derived_first, {
    let mut s = screen();
    // (what a host calls as the app quits, and what holds a component calls as it goes)
    s.call_with(|p, cx, c| p.dil_gone(cx, c, &mut NoUp));
    compare!(said(), "gone-last gone-second gone-first ".to_string());
});

rdil_test_main!();
