//! The attached ToolTip's shared hosts (rdil_ui::tip), one a window (DIL's
//! tests/runtime-tips/tips_test.cpp, 2026-11-17): each window's tip registers with an item
//! of its window, and an item's tip goes to the host of its own window, else the one
//! registered last.
//!
//! DIL stood windows in with a window_of hook over plain items. Here the probe's two real
//! Window elements are the windows; their own shared tips are dropped and two stand-in
//! hosts, A in window one and B in window two, registered in their place -- what is checked
//! is which host is asked to show and to hide.

use rdil_test::screen::Screen;
use rdil_test::{compare, expect2, rdil_test, rdil_test_main};
use rdil_test_runtime_tips::tips_probe::TipsProbe;
use rdil_ui::call::CALL_BASE;
use rdil_ui::input::{Args, Dispatch, Fire};
use rdil_ui::tip::{tip_host, tip_host_drop, tip_host_owners, tip_hide, tip_show, tip_text, tip_visible, TIP_WORDS_ONLY};
use rdil_ui::{Cx, ItemId};

const A: u32 = 9001;
const B: u32 = 9002;

struct Setup {
    s: Screen<TipsProbe>,
    a_host: ItemId,
    b_host: ItemId,
    a_item: ItemId,
    b_item: ItemId,
}

fn setup() -> Setup {
    let mut s: Screen<TipsProbe> = Screen::with(Default::default());
    s.frames(2);
    // the windows' own tips go: the stand-ins are the only hosts
    for owner in tip_host_owners(s.cx()) {
        tip_host_drop(s.cx(), owner);
    }
    let (mut a_item, mut b_item) = (None, None);
    s.call_with(|p, _, _| (a_item, b_item) = (Some(p.in_one()), Some(p.in_two())));
    let (a_item, b_item) = (a_item.unwrap(), b_item.unwrap());
    let cx = s.cx();
    let (a_host, b_host) = (cx.tree.create(rdil_ui::item::Kind::Item(Default::default())), cx.tree.create(rdil_ui::item::Kind::Item(Default::default())));
    tip_host(cx, a_host, Some(a_item), Fire { owner: A, index: CALL_BASE }, Fire { owner: A, index: CALL_BASE + 1 });
    tip_host(cx, b_host, Some(b_item), Fire { owner: B, index: CALL_BASE }, Fire { owner: B, index: CALL_BASE + 1 });
    Setup { s, a_host, b_host, a_item, b_item }
}

/// What each host was asked, by `f`: "A show:<text>", "A words:<text>", "B hide".
fn said(cx: &mut Cx, f: impl FnOnce(&mut Cx, Dispatch<'_>)) -> Vec<String> {
    let mut out = Vec::new();
    f(cx, &mut |_cx, fr, args| {
        let who = if fr.owner == A { "A" } else if fr.owner == B { "B" } else { "?" };
        if let Args::Call(a) = args {
            out.push(if fr.index == CALL_BASE {
                format!("{who} {}:{}", if a.n[0] as f32 == TIP_WORDS_ONLY { "words" } else { "show" }, a.text)
            } else {
                format!("{who} hide")
            });
        }
    });
    out
}

rdil_test!(Tips, item_shown_by_its_own_windows_tip, {
    let mut t = setup();
    let (a, b) = (t.a_item, t.b_item);
    let cx = t.s.cx();
    said(cx, |cx, d| tip_text(cx, d, a, "A tip"));
    compare!(said(cx, |cx, d| tip_visible(cx, d, a, true)), vec!["A show:A tip".to_string()]); // not B, registered last
    said(cx, |cx, d| tip_text(cx, d, b, "B tip"));
    compare!(said(cx, |cx, d| tip_visible(cx, d, b, true)), vec!["A hide".to_string(), "B show:B tip".to_string()]); // moving to B's item takes A's down
    compare!(said(cx, |cx, d| tip_visible(cx, d, b, false)), vec!["B hide".to_string()]);
});

rdil_test!(Tips, closing_one_window_keeps_the_others_tip, {
    let mut t = setup();
    let (a, b, b_host) = (t.a_item, t.b_item, t.b_host);
    let cx = t.s.cx();
    tip_host_drop(cx, b_host); // B made its tip last: dropping it leaves A's
    said(cx, |cx, d| tip_text(cx, d, a, "still"));
    compare!(said(cx, |cx, d| tip_visible(cx, d, a, true)), vec!["A show:still".to_string()]);
    compare!(said(cx, |cx, d| tip_visible(cx, d, a, false)), vec!["A hide".to_string()]);
    // An item of a window with no tip of its own: the one registered last.
    said(cx, |cx, d| tip_text(cx, d, b, "orphan"));
    compare!(said(cx, |cx, d| tip_visible(cx, d, b, true)), vec!["A show:orphan".to_string()]);
});

rdil_test!(Tips, an_item_of_no_window_goes_to_the_last_registered, {
    // DIL's one_window_app_unchanged: an item no Window holds is the app's own window's,
    // and with no host there the last registered shows it.
    let mut t = setup();
    let cx = t.s.cx();
    let loose = cx.tree.create(rdil_ui::item::Kind::Item(Default::default()));
    compare!(said(cx, |cx, d| tip_show(cx, d, loose, "now", -1.0)), vec!["B show:now".to_string()]);
    compare!(said(cx, |cx, d| tip_hide(cx, d, loose)), vec!["B hide".to_string()]);
});

rdil_test!(Tips, new_words_are_not_a_new_showing, {
    let mut t = setup();
    let a = t.a_item;
    let cx = t.s.cx();
    said(cx, |cx, d| tip_text(cx, d, a, "45%"));
    compare!(said(cx, |cx, d| tip_visible(cx, d, a, true)), vec!["A show:45%".to_string()]);
    compare!(said(cx, |cx, d| tip_text(cx, d, a, "46%")), vec!["A words:46%".to_string()]); // only words, nothing else
    compare!(said(cx, |cx, d| tip_visible(cx, d, a, false)), vec!["A hide".to_string()]);
    compare!(said(cx, |cx, d| tip_text(cx, d, a, "47%")), Vec::<String>::new()); // down: asks nothing
});

rdil_test!(Tips, windows_with_tips_build, {
    let mut s: Screen<TipsProbe> = Screen::with(Default::default());
    s.frames(2);
    expect2!(true, "a screen with two Windows holding ToolTip.* builds and lays out");
});

rdil_test!(Tips, an_item_going_takes_its_tip_down, {
    // DIL's destroyed_attached_hides_its_tip: what an item wrote goes with it (tip_gone,
    // what the component that wrote ToolTip.* calls as it is taken apart).
    let mut t = setup();
    let (a, _) = (t.a_item, t.a_host);
    let cx = t.s.cx();
    said(cx, |cx, d| tip_text(cx, d, a, "bye"));
    compare!(said(cx, |cx, d| tip_visible(cx, d, a, true)), vec!["A show:bye".to_string()]);
    compare!(said(cx, |cx, d| rdil_ui::tip::tip_forget(cx, d, a)), vec!["A hide".to_string()]);
});

rdil_test_main!();
