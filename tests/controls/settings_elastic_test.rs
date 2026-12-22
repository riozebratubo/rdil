//! An app's Settings page in landscape (2026-10-20): swiping it set off the elastic
//! spring erratically, and some swipes left the content past its start -- DIL's
//! tests/regress/settings-elastic-1020/settings_elastic_1020_dtest.cpp against
//! screens/settings-elastic-1020.dil. DIL runs it in material2, and so does this suite
//! (`--no-default-features --features material2,tolerant,grab`): in Material, on both
//! sides, the 3-step bounce rests with 2 px of the ScrollBar's edge (774..775, 142..143)
//! drawn differently cached and fresh. The bounce-drawing case compares pictures.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::settings_elastic_1020::SettingsElasticProbe;

type S = Screen<SettingsElasticProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 800.0, height: 380.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

#[derive(Default)]
struct Trace {
    lo: f64,
    hi: f64,
    h_lo: f64,
    h_hi: f64,
    text: String,
}

impl Trace {
    fn new() -> Trace {
        Trace { lo: 1e9, hi: -1e9, h_lo: 1e9, h_hi: -1e9, text: String::new() }
    }
    fn note(&mut self, s: &S) {
        let (y, h) = (s.content_y(), s.content_h());
        (self.lo, self.hi, self.h_lo, self.h_hi) = (self.lo.min(y), self.hi.max(y), self.h_lo.min(h), self.h_hi.max(h));
        self.text += &format!(" {y:.0}");
    }
}

/// A finger from (x, y0) to (x, y1) in `steps` moves, lifted at a continuing position; then
/// 2 s of frames, traced.
fn swipe(s: &mut S, x: f32, y0: f32, y1: f32, steps: i32) -> Trace {
    let mut t = Trace::new();
    s.press(0, x, y0);
    t.note(s);
    for i in 1..=steps {
        s.pointer_move(0, x, y0 + (y1 - y0) * i as f32 / steps as f32);
        t.note(s);
    }
    s.release(0, x, y1 + (y1 - y0) / steps as f32);
    t.text += " |";
    for _ in 0..120 {
        s.frame();
        t.note(s);
    }
    t
}

fn check_rest(s: &mut S, t: &Trace, what: &str) {
    let max = (s.content_h() - s.view_h()).max(0.0);
    let y = s.content_y();
    expect2!(t.h_lo == t.h_hi, format!("{what}: contentHeight changed during the swipe {}..{}", t.h_lo, t.h_hi));
    expect2!(y >= -0.5 && y <= max + 0.5, format!("{what}: rests inside its bounds: contentY {y} max {max} (trace{})", t.text));
    expect2!(!s.moving(), format!("{what}: comes to rest"));
}

// Throws towards both ends, from several places along the row: every one comes to rest
// inside the bounds with the content's height unchanged.
rdil_test!(SettingsElastic, swipes_come_to_rest_inside_the_bounds, {
    let mut s = screen();
    for x in [700.0, 300.0, 60.0] {
        for steps in [4, 8, 20] {
            let at = format!("x {x} steps {steps}");
            for (y0, y1, what) in [(330.0, 150.0, "up"), (330.0, 150.0, "up again"), (150.0, 330.0, "down"), (150.0, 330.0, "down again")] {
                let t = swipe(&mut s, x, y0, y1, steps);
                check_rest(&mut s, &t, &format!("{at} {what}"));
            }
        }
    }
});

// contentY follows the finger during the drag, not only after the lift.
rdil_test!(SettingsElastic, content_y_follows_the_finger_while_dragging, {
    let mut s = screen();
    s.press(0, 700.0, 330.0);
    s.pointer_move(0, 700.0, 300.0); // past the threshold: the drag starts here
    let mut last = s.content_y();
    for i in 1..=6 {
        s.pointer_move(0, 700.0, 300.0 - 20.0 * i as f32);
        let y = s.content_y();
        expect2!(y > last + 15.0, format!("move {i}: contentY {y} after {last}"));
        last = y;
    }
    s.release(0, 700.0, 160.0);
    s.settle(2000);
});

// A quick pull at the start, lifted while still pulling: it springs back and is never
// thrown further out (Android's canFling).
rdil_test!(SettingsElastic, a_quick_pull_at_the_start_is_not_thrown_further_out, {
    let mut s = screen();
    s.press(0, 700.0, 150.0);
    for i in 1..=4 {
        s.pointer_move(0, 700.0, 150.0 + 45.0 * i as f32);
    }
    let held = s.content_y();
    expect2!(held < -5.0, format!("pulled past the start: contentY {held}"));
    s.release(0, 700.0, 375.0);
    let mut lo = s.content_y();
    for _ in 0..90 {
        s.frame();
        lo = lo.min(s.content_y());
    }
    expect2!(lo >= held - 25.0, format!("not thrown further out: lowest {lo} held {held}"));
    expect2!(s.content_y().abs() < 0.5, format!("sprang back: contentY {}", s.content_y()));
});

// Thrown into an end, the rested screen is drawn where it rests: every replay paints what
// painting does, and the rested picture is the one drawn with no caches.
#[cfg(feature = "grab")]
rdil_test!(SettingsElastic, a_bounce_off_an_end_is_drawn_where_it_comes_to_rest, {
    let mut s = screen();
    s.cx().tree.set_paint_check(true);
    s.cx().tree.clear_paint_mismatches();
    for steps in [3, 4, 6] {
        for round in 0..2 {
            let at = format!("steps {steps} round {round}");
            swipe(&mut s, 700.0, 150.0, 330.0, steps); // back to the start
            swipe(&mut s, 700.0, 330.0, 150.0, steps); // and thrown into the end
            s.settle(2000);
            let bad = s.cx().tree.paint_mismatches().len();
            expect2!(bad == 0, format!("{at}: every replay draws what painting does: {bad} differ"));
            s.cx().tree.clear_paint_mismatches();
            // Again with the check off, and the screen it rests on compared with an uncached one.
            s.cx().tree.set_paint_check(false);
            swipe(&mut s, 700.0, 150.0, 330.0, steps);
            swipe(&mut s, 700.0, 330.0, 150.0, steps);
            s.settle(2000);
            let kept = s.grab();
            s.cx().tree.set_dynamic_paint_caching(false);
            s.frame();
            let fresh = s.grab();
            s.cx().tree.set_dynamic_paint_caching(true);
            s.frame();
            expect2!(kept.rgba == fresh.rgba, format!("{at}: the rested screen is the one drawn without caches"));
            s.cx().tree.set_paint_check(true);
        }
    }
    s.cx().tree.set_paint_check(false);
});

// Pulled past the start slowly and let go: it springs back to 0.
rdil_test!(SettingsElastic, pulled_past_the_start_springs_back, {
    let mut s = screen();
    s.press(0, 700.0, 150.0);
    for i in 1..=20 {
        s.pointer_move(0, 700.0, 150.0 + 6.0 * i as f32);
    }
    let held = s.content_y();
    expect2!(held < -5.0, format!("pulled past the start: contentY {held}"));
    s.idle(200);
    s.release(0, 700.0, 270.0);
    s.advance(1500);
    expect2!(s.content_y().abs() < 0.5, format!("sprang back: contentY {}", s.content_y()));
});

rdil_test_main!();
