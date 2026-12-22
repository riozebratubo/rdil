//! DIL's tests/guide-fixes/runtime probes (the 2026-10-19 guide-bug fixes' runtime
//! items), against the same .dil probes in runtime/:
//!
//! - a11y (item 5): a page a StackLayout or a SwipeView is not showing is out of the
//!   accessibility tree;
//! - checkdelegate (item 9): an elided CheckDelegate's box lines up with a short one's;
//! - tumbler (item 4): a non-wrapping Tumbler opened past its first row shows that row in
//!   its middle;
//! - winlimits (item 10): ApplicationWindow's size limits reach the app's window state
//!   (check-limits.ps1's real-window half is a hand check, in TEST_PARITY.md);
//! - populate: a populate that fades fades every row together. DIL read each row's alpha
//!   off a grabbed picture; here off the frame's draw list (rows()), with no GPU.
//!
//! Not ported: populate's guide_test.cpp, which only printed pixel rows and wrote pictures
//! (no checks); the TestCase (swipe/delegate_tap.test.dil) runs in dil_cases.rs.
//!
//!   cargo test -p rdil-test-guide-fixes --test runtime_test

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_guide_fixes::rt::elide_probe::ElideProbe;
use rdil_test_guide_fixes::rt::limits_probe::LimitsProbe;
use rdil_test_guide_fixes::rt::pages::A11yPages;
use rdil_test_guide_fixes::rt::populate::{PopFade, PopFlick, PopIndexed, PopMoved, PopStagger};
use rdil_test_guide_fixes::rt::tumbler_probe::TumblerProbe;
use rdil_ui::a11y::{self, Node};
use rdil_ui::popup::overlay::a11y_layers;
use rdil_ui::Component;

fn opts(width: f32, height: f32) -> ScreenOptions {
    ScreenOptions { width, height, scale: 1.0, ..Default::default() }
}

fn nodes<T: Component>(s: &mut Screen<T>) -> Vec<Node> {
    let root = s.root();
    let cx = s.cx();
    let layers = a11y_layers(cx, root);
    a11y::tree(&cx.tree, root, &layers)
}

fn has(nodes: &[Node], name: &str) -> bool {
    nodes.iter().any(|n| n.name == name)
}

rdil_test!(A11yPages, only_shown_pages, {
    let mut s: Screen<A11yPages> = Screen::with(opts(400.0, 600.0));
    verify!(s.settle(200));
    let n = nodes(&mut s);
    for x in &n {
        println!("  {:?}:{}", x.role, x.name);
    }
    verify!(has(&n, "Stack one"));
    verify!(!has(&n, "Stack two"));
    verify!(has(&n, "Swipe one"));
    verify!(!has(&n, "Swipe two"));

    s.between(|p, cx, c| p.set_page(cx, c, 1));
    s.frame();
    verify!(s.settle(200));
    let n = nodes(&mut s);
    verify!(!has(&n, "Stack one"));
    verify!(has(&n, "Stack two"));
});

rdil_test!(ElideProbe, boxes_line_up, {
    let mut s: Screen<ElideProbe> = Screen::with(opts(360.0, 400.0));
    verify!(s.settle(200));
    let a = s.rect("#shortRow CheckIndicator");
    let b = s.rect("#longRow CheckIndicator");
    let r = s.rect("#longRow");
    println!("short box x {:.1}..{:.1}, long box x {:.1}..{:.1}, row right {:.1}", a.x, a.x + a.w, b.x, b.x + b.w, r.x + r.w);
    verify!((a.x - b.x).abs() < 1.0);
});

rdil_test!(TumblerProbe, opens_on_current_row, {
    let mut s: Screen<TumblerProbe> = Screen::with(opts(400.0, 600.0));
    verify!(s.settle(200));
    let (mut ia, mut ib) = (0, 0);
    s.between(|p, _, _| (ia, ib) = (p.ia(), p.ib()));
    compare!(ia, 2);
    compare!(ib, 3);
    for (tumbler, row, label) in [("#a", "text:'30'", "nowrap 3 rows"), ("#b", "text:'a3'", "nowrap 5 rows"), ("#c", "text:'w3'", "wrap 3 rows")] {
        let (t, r) = (s.rect(tumbler), s.rect(row));
        let (mid_t, mid_r) = (t.y + t.h * 0.5, r.y + r.h * 0.5);
        println!("{label}: tumbler mid {mid_t:.1}, row mid {mid_r:.1}");
        verify!((mid_t - mid_r).abs() < 2.0);
    }
});

rdil_test!(LimitsProbe, reach_the_window, {
    let mut s: Screen<LimitsProbe> = Screen::with(opts(400.0, 600.0));
    verify!(s.settle(200));
    let lim = |s: &mut Screen<LimitsProbe>, w: char| rdil_ui::window::read(s.cx(), None, w) as i32;
    println!("min {} x {}, max {} x {}", lim(&mut s, 'm'), lim(&mut s, 'n'), lim(&mut s, 'M'), lim(&mut s, 'N'));
    compare!(lim(&mut s, 'm'), 320);
    compare!(lim(&mut s, 'n'), 240);
    compare!(lim(&mut s, 'M'), 1600);
    compare!(lim(&mut s, 'N'), 0); // the 16777215: no maximum

    s.between(|p, cx, c| p.set_min_w(cx, c, 500.0));
    s.frame();
    verify!(s.settle(200));
    compare!(lim(&mut s, 'm'), 500);
});

/// The six rows' alpha as drawn, 0..255 (DIL's alpha at each row's middle, off a grabbed
/// picture): the strongest vertex alpha inside each row's rectangle in the frame's draw
/// list -- a populate's opacity is shown only while it paints, not kept on the item's node
/// (view_transition.rs), and the anti-aliased fringe is drawn at 0. The rows are the
/// Rectangles below the root, in order (PopFlick's each hold a Text, drawn alike).
fn rows<T: Component>(s: &mut Screen<T>) -> Vec<i32> {
    let found = s.find_all("Rectangle");
    let rects: Vec<_> = found.iter().map(|f| f.rect(&s.cx().tree)).take(6).collect();
    let verts = s.draw_list().vertices().to_vec();
    rects
        .iter()
        .map(|r| {
            let inside = |v: &&rdil_render::draw::DrawVert| v.pos.x >= r.x - 0.6 && v.pos.x <= r.x + r.w + 0.6 && v.pos.y >= r.y - 0.6 && v.pos.y <= r.y + r.h + 0.6;
            verts.iter().filter(inside).map(|v| (v.col >> 24) as i32).max().unwrap_or(-1)
        })
        .collect()
}

rdil_test!(PopulateProbe, fade_all_rows, {
    let mut s: Screen<PopFade> = Screen::with(opts(300.0, 600.0));
    s.frames(6); // ~100 ms of 400
    let a = rows(&mut s);
    println!("fade: {a:?}");
    compare!(a.len(), 6);
    for x in &a {
        verify!(*x > 5 && *x < 250);
    }
    verify!(a.iter().all(|x| x == &a[0])); // together: the same moment of one fade
});

rdil_test!(PopulateProbe, move_keeps_fading, {
    let mut s: Screen<PopMoved> = Screen::with(opts(300.0, 700.0));
    s.frames(3);
    s.between(|p, cx, c| p.set_first_height(cx, c, 80.0));
    s.frames(10); // the move (100 ms) is over; the fade (400 ms) is not
    let a = rows(&mut s);
    println!("moved: {a:?}");
    compare!(a.len(), 6);
    for x in &a {
        verify!(*x < 250);
    }
    verify!(s.settle(200));
});

rdil_test!(PopulateProbe, fade_indexed_durations, {
    let mut s: Screen<PopIndexed> = Screen::with(opts(300.0, 600.0));
    s.frames(3);
    let a = rows(&mut s);
    println!("indexed: {a:?}");
    compare!(a.len(), 6);
    for x in &a {
        verify!(*x < 250);
    }
});

rdil_test!(PopulateProbe, fade_in_flickable, {
    // (DIL's printed the rows frame by frame; the fade reaches them in the clipped
    // Flickable too: part way at first, all the way at the end)
    let mut s: Screen<PopFlick> = Screen::with(opts(300.0, 600.0));
    s.frames(6);
    let a = rows(&mut s);
    println!("flick early: {a:?}");
    compare!(a.len(), 6);
    verify!(a.iter().all(|x| *x < 250));
    verify!(s.settle(200));
    let a = rows(&mut s);
    println!("flick settled: {a:?}");
    verify!(a.iter().all(|x| *x > 250));
});

rdil_test!(PopulateProbe, stagger_waits_invisible, {
    let mut s: Screen<PopStagger> = Screen::with(opts(300.0, 600.0));
    s.frames(3); // ~50 ms: row 0 fading, the rest still waiting
    let a = rows(&mut s);
    println!("stagger: {a:?}");
    compare!(a.len(), 6);
    for x in &a[1..] {
        verify!(*x < 5);
    }
    verify!(s.settle(200));
    let a = rows(&mut s);
    println!("stagger settled: {a:?}");
    for x in &a {
        verify!(*x > 250);
    }
});

rdil_test_main!();
