//! Elastic scrolling probe (2026-10-09): every view is pulled and thrown past its ends by a
//! finger and springs back; a mouse drag bounces, the wheel stops at the ends;
//! StopAtBounds / TextArea.bounce: false turn it off; a nested view at its end hands the
//! drag out -- DIL's tests/regress/elastic-1009/elastic_1009_dtest.cpp against
//! screens/elastic-1009.dil. The TextArea cases read the selection's magenta off pictures
//! (`--features grab`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::elastic_1009::ElasticProbe1009;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::{Ctx, Cx};

type P = ElasticProbe1009;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 840.0, height: 700.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn ev(s: &mut S, kind: InputKind, x: f32, y: f32, dev: PointerDevice) {
    s.input(kind, 0, x, y, dev, LEFT_BUTTON);
    s.frame();
}

/// Presses at x,y and drags by (dx, dy) in slow steps (no throw), leaving it held.
fn pull(s: &mut S, x: f32, y: f32, dx: f32, dy: f32, dev: PointerDevice) {
    ev(s, InputKind::Press, x, y, dev);
    for i in 1..=20 {
        let t = i as f32 / 20.0;
        ev(s, InputKind::Move, x + dx * t, y + dy * t, dev);
    }
}

const TOUCH: PointerDevice = PointerDevice::Touch;
const MOUSE: PointerDevice = PointerDevice::Mouse;

rdil_test!(Elastic, finger_pulls_a_scroll_view_past_its_start_and_it_springs_back, {
    let mut s = screen();
    let r = s.rect("#sva");
    pull(&mut s, r.x + 100.0, r.y + 40.0, 0.0, 120.0, TOUCH);
    let held = s.sva_offset();
    expect2!(held < -5.0, format!("pulled past the start under a finger: offset {held}"));
    ev(&mut s, InputKind::Release, r.x + 100.0, r.y + 160.0, TOUCH);
    s.advance(1500);
    expect2!(s.sva_offset().abs() < 0.5, format!("sprang back to the start: offset {}", s.sva_offset()));
});

// Held still past the start before it lifts: the first frame after the lift spans the whole
// wait, and it must still spring rather than snap back.
rdil_test!(Elastic, a_finger_held_still_before_lifting_still_springs_back, {
    for wait in [150, 400, 1000] {
        let mut s = screen();
        let r = s.rect("#sva");
        pull(&mut s, r.x + 100.0, r.y + 40.0, 0.0, 120.0, TOUCH);
        let held = s.sva_offset();
        expect2!(held < -20.0, format!("pulled past the start: offset {held}"));
        s.idle(wait);
        ev(&mut s, InputKind::Release, r.x + 100.0, r.y + 160.0, TOUCH);
        let after = s.sva_offset();
        expect2!(after < held * 0.5, format!("held {wait} ms: the frame after the lift is still well past the start, {after} of {held}"));
        s.advance(1500);
        expect2!(s.sva_offset().abs() < 0.5, format!("and it springs the rest of the way: {}", s.sva_offset()));
    }
});

rdil_test!(Elastic, a_throw_overshoots_the_end_and_springs_back, {
    let mut s = screen();
    let r = s.rect("#sva");
    call(&mut s, |k, cx, c, up| k.fn_near_sva_end(cx, c, up)); // 70 short of the end
    s.frames(3);
    s.swipe_at(r.x + 100.0, r.y + 180.0, 0.0, -120.0, 60);
    let mut most = 0.0f64;
    for _ in 0..90 {
        s.frames(1);
        most = most.max(s.sva_offset());
    }
    expect2!(most > 402.0, format!("thrown past the end (400): reached {most}"));
    s.advance(2000);
    expect2!((s.sva_offset() - 400.0).abs() < 0.5, format!("back at the end: {}", s.sva_offset()));
});

rdil_test!(Elastic, mouse_drag_bounces_the_wheel_does_not, {
    let mut s = screen();
    let r = s.rect("#sva");
    pull(&mut s, r.x + 100.0, r.y + 40.0, 0.0, 120.0, MOUSE);
    expect2!(s.sva_offset() < -5.0, format!("a mouse pulls past the start: offset {}", s.sva_offset()));
    ev(&mut s, InputKind::Release, r.x + 100.0, r.y + 160.0, MOUSE);
    s.advance(1500);
    expect2!(s.sva_offset().abs() < 0.5, format!("and it springs back: {}", s.sva_offset()));
    let mut least = 0.0f64;
    for _ in 0..5 {
        s.wheel(r.x + 100.0, r.y + 100.0, 0.0, 1.0); // up, towards the start
        least = least.min(s.sva_offset());
    }
    s.frames(10);
    expect2!(least >= 0.0 && s.sva_offset() >= 0.0, format!("the wheel does not go past the start: least {least}"));
});

rdil_test!(Elastic, stop_at_bounds_turns_it_off, {
    let mut s = screen();
    let r = s.rect("#svs");
    pull(&mut s, r.x + 100.0, r.y + 40.0, 0.0, 120.0, TOUCH);
    expect2!(s.svs_offset() >= 0.0, format!("a stiff view is not pulled past its start: {}", s.svs_offset()));
    ev(&mut s, InputKind::Release, r.x + 100.0, r.y + 160.0, TOUCH);
});

#[cfg(feature = "grab")]
fn magenta_top(b: &rdil_test::grab::Bitmap, r: rdil_ui::Rect) -> i32 {
    for y in (r.y as i32).max(0)..((r.y + r.h) as i32).min(b.h) {
        for x in (r.x as i32).max(0)..((r.x + r.w) as i32).min(b.w) {
            let i = ((y * b.w + x) * 4) as usize;
            if b.rgba[i] > 200 && b.rgba[i + 1] < 80 && b.rgba[i + 2] > 200 {
                return y;
            }
        }
    }
    -1
}

// A TextArea's own text is elastic too; bounce: false stops it.
#[cfg(feature = "grab")]
rdil_test!(Elastic, a_text_area_bounces_unless_told_not_to, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_fill(cx, c, up));
    s.frames(5);
    for id in ["#tae", "#tas"] {
        let elastic = id == "#tae";
        let r = s.rect(id);
        let rest = magenta_top(&s.grab(), r);
        pull(&mut s, r.x + 150.0, r.y + 30.0, 0.0, 80.0, TOUCH);
        let held = magenta_top(&s.grab(), r);
        ev(&mut s, InputKind::Release, r.x + 150.0, r.y + 110.0, TOUCH);
        s.advance(1500);
        let after = magenta_top(&s.grab(), r);
        if elastic {
            expect2!(held > rest + 4, format!("{id}: the text is pulled down past its start: top {rest} -> {held}"));
        } else {
            expect2!(held == rest, format!("{id}: bounce: false keeps the text at its start: top {rest} -> {held}"));
        }
        expect2!(after == rest, format!("{id}: back at rest afterwards: {after} (was {rest})"));
    }
});

// A TextArea in a scrolling page, at its start, dragged down: the page scrolls back.
#[cfg(feature = "grab")]
rdil_test!(Elastic, a_nested_area_at_its_end_hands_the_drag_to_the_page, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_fill(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_scroll_page(cx, c, up));
    s.frames(5);
    expect2!((s.page_offset() - 150.0).abs() < 0.5, format!("the page starts scrolled: {}", s.page_offset()));
    let r = s.rect("#tan");
    let rest = magenta_top(&s.grab(), r);
    pull(&mut s, r.x + 150.0, r.y + 30.0, 0.0, 60.0, TOUCH);
    let r2 = s.rect("#tan");
    let held = magenta_top(&s.grab(), r2);
    expect2!(s.page_offset() < 130.0, format!("the page took the drag: offset {}", s.page_offset()));
    expect2!(held - r2.y as i32 == rest - r.y as i32, format!("the area's text did not bounce inside it: top {} -> {}", rest - r.y as i32, held - r2.y as i32));
    ev(&mut s, InputKind::Release, r.x + 150.0, r.y + 90.0, TOUCH);
});

// A zoomed graph on a SwipeView page, at its left end and dragged further, bounces -- it
// keeps the drag, and the page does not turn.
rdil_test!(Elastic, an_elastic_view_on_a_swipe_page_bounces_and_keeps_the_page, {
    let mut s = screen();
    let r = s.rect("#zoomed");
    for (dev, what) in [(TOUCH, "finger"), (MOUSE, "mouse")] {
        pull(&mut s, r.x + 100.0, r.y + 100.0, 150.0, 0.0, dev);
        expect2!(s.zoomed_x() < -5.0, format!("{what}: pulled past its left end: contentX {}", s.zoomed_x()));
        ev(&mut s, InputKind::Release, r.x + 250.0, r.y + 100.0, dev);
        s.advance(1500);
        expect2!(s.swz_page() == 0, format!("{what}: the page did not turn: {}", s.swz_page()));
        expect2!(s.zoomed_x().abs() < 0.5, format!("{what}: sprang back: {}", s.zoomed_x()));
    }
});

rdil_test_main!();
